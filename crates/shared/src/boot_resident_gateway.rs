//! Canonical private SoS↔HiveBase resident-operation page.
//!
//! This module is an authority-free codec. It deliberately contains no allocator, slot ledger,
//! address translation or receipt importer. A digest-verified page proves only canonical byte
//! integrity; HiveBase must additionally authenticate the stopped formal-kernel trap provenance,
//! and SoS must import a success response through its private typed adapter.

#[cfg(feature = "boot-handoff")]
use constant_time_eq::constant_time_eq_32;

use crate::boot_private_handoff::{
    BOOT_PRIVATE_HANDOFF_PAGE_BYTES, BOOT_PRIVATE_RESIDENT_PAGE_BYTES,
};
use crate::device_gateway::WorkspaceResourceIdentity;

pub const BOOT_RESIDENT_GATEWAY_MAGIC: [u8; 8] = *b"SOSBRG01";
pub const BOOT_RESIDENT_GATEWAY_VERSION: u16 = 1;
pub const BOOT_RESIDENT_GATEWAY_HEADER_BYTES: usize = 128;
pub const BOOT_RESIDENT_GATEWAY_BODY_BYTES: usize = 280;
pub const BOOT_RESIDENT_GATEWAY_PAGE_BYTES: usize = BOOT_PRIVATE_HANDOFF_PAGE_BYTES;
pub const BOOT_RESIDENT_GATEWAY_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootResidentGatewayPage v1\0";
pub const BOOT_RESIDENT_GATEWAY_RECEIPT_DOMAIN: &[u8] = b"ScriptOS BootResidentGatewayReceipt v1\0";
pub const BOOT_RESIDENT_GATEWAY_SCRATCH_DIGEST_DOMAIN: &[u8] =
    b"ScriptOS BootResidentGatewayScratch v1\0";
pub const BOOT_RESIDENT_GATEWAY_CONTENT_DIGEST_DOMAIN: &[u8] =
    b"ScriptOS BootResidentGatewayContent v1\0";

const CORRELATION_DIGEST_START: usize = 48;
const CORRELATION_DIGEST_END: usize = 80;
const MESSAGE_DIGEST_START: usize = 80;
const MESSAGE_DIGEST_END: usize = 112;
const BINDING_DIGEST_START: usize = 240;
const SOURCE_DIGEST_START: usize = 272;
const TRANSFER_DIGEST_START: usize = 304;
const CONTENT_DIGEST_START: usize = 336;
const RECEIPT_DIGEST_START: usize = 368;
const RESOURCE_WORKSPACE_START: usize = 400;
const CANONICAL_BYTES: usize = 408;

#[cfg(feature = "boot-handoff")]
const ZERO_CANONICAL_TAIL: [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES - CANONICAL_BYTES] =
    [0; BOOT_RESIDENT_GATEWAY_PAGE_BYTES - CANONICAL_BYTES];

const _: () = {
    assert!(BOOT_RESIDENT_GATEWAY_HEADER_BYTES + BOOT_RESIDENT_GATEWAY_BODY_BYTES == 408);
    assert!(BOOT_RESIDENT_GATEWAY_PAGE_BYTES == 4096);
    assert!(BOOT_PRIVATE_RESIDENT_PAGE_BYTES == BOOT_RESIDENT_GATEWAY_PAGE_BYTES as u64);
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResidentGatewayOwner {
    HiveBase,
    SoS,
}

impl ResidentGatewayOwner {
    pub const fn from_raw(raw: u16) -> Option<Self> {
        match raw {
            1 => Some(Self::HiveBase),
            2 => Some(Self::SoS),
            _ => None,
        }
    }

    pub const fn raw(self) -> u16 {
        match self {
            Self::HiveBase => 1,
            Self::SoS => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResidentGatewayOperation {
    Acquire,
    Initialize,
    Seal,
    Scrub,
    AbortAcquire,
}

impl ResidentGatewayOperation {
    pub const fn from_raw(raw: u16) -> Option<Self> {
        match raw {
            1 => Some(Self::Acquire),
            2 => Some(Self::Initialize),
            3 => Some(Self::Seal),
            4 => Some(Self::Scrub),
            5 => Some(Self::AbortAcquire),
            _ => None,
        }
    }

    pub const fn raw(self) -> u16 {
        match self {
            Self::Acquire => 1,
            Self::Initialize => 2,
            Self::Seal => 3,
            Self::Scrub => 4,
            Self::AbortAcquire => 5,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResidentGatewayStatus {
    Request,
    Success,
    InvalidRequest,
    Stale,
    WrongState,
    Conflict,
    ResourceExhausted,
    Failed,
}

impl ResidentGatewayStatus {
    pub const fn from_raw(raw: u16) -> Option<Self> {
        match raw {
            0 => Some(Self::Request),
            1 => Some(Self::Success),
            2 => Some(Self::InvalidRequest),
            3 => Some(Self::Stale),
            4 => Some(Self::WrongState),
            5 => Some(Self::Conflict),
            6 => Some(Self::ResourceExhausted),
            7 => Some(Self::Failed),
            _ => None,
        }
    }

    pub const fn raw(self) -> u16 {
        match self {
            Self::Request => 0,
            Self::Success => 1,
            Self::InvalidRequest => 2,
            Self::Stale => 3,
            Self::WrongState => 4,
            Self::Conflict => 5,
            Self::ResourceExhausted => 6,
            Self::Failed => 7,
        }
    }

    const fn is_error(self) -> bool {
        matches!(
            self,
            Self::InvalidRequest
                | Self::Stale
                | Self::WrongState
                | Self::Conflict
                | Self::ResourceExhausted
                | Self::Failed
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResidentGatewayPageKind {
    Semantic,
    Transport,
}

impl ResidentGatewayPageKind {
    pub const fn from_raw(raw: u16) -> Option<Self> {
        match raw {
            1 => Some(Self::Semantic),
            2 => Some(Self::Transport),
            _ => None,
        }
    }

    pub const fn raw(self) -> u16 {
        match self {
            Self::Semantic => 1,
            Self::Transport => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResidentGatewayContentPolicy {
    None,
    ZeroPrivate,
    CopyPrivate,
    CopySealed,
    ImportBytes,
}

impl ResidentGatewayContentPolicy {
    pub const fn from_raw(raw: u16) -> Option<Self> {
        match raw {
            0 => Some(Self::None),
            1 => Some(Self::ZeroPrivate),
            2 => Some(Self::CopyPrivate),
            3 => Some(Self::CopySealed),
            4 => Some(Self::ImportBytes),
            _ => None,
        }
    }

    pub const fn raw(self) -> u16 {
        match self {
            Self::None => 0,
            Self::ZeroPrivate => 1,
            Self::CopyPrivate => 2,
            Self::CopySealed => 3,
            Self::ImportBytes => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootResidentGatewayError {
    Truncated,
    InvalidPageBytes,
    InvalidMagic,
    UnsupportedVersion(u16),
    InvalidHeaderBytes,
    InvalidBodyBytes,
    UnknownOwner(u16),
    UnknownOperation(u16),
    UnknownStatus(u16),
    UnknownPageKind(u16),
    UnknownContentPolicy(u16),
    NonZeroFlags,
    NonZeroReserved,
    ZeroIdentity,
    ZeroDigest,
    InvalidCombination,
    MessageDigestMismatch,
}

/// Authority-free construction input. Integer identities are selectors bound by the trusted
/// adapters; constructing this value never mints a resident page, backing operation or receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootResidentGatewayParts {
    pub owner: ResidentGatewayOwner,
    pub operation: ResidentGatewayOperation,
    pub status: ResidentGatewayStatus,
    pub page_kind: ResidentGatewayPageKind,
    pub content_policy: ResidentGatewayContentPolicy,
    pub operation_id: u64,
    /// Exact preceding backing operation consumed by Initialize/Scrub/AbortAcquire.
    pub target_operation: u64,
    /// Zero on requests; a response carries the request page's verified message digest.
    pub correlation_digest: [u8; 32],
    pub boot_generation: u64,
    pub source_lease_epoch: u64,
    /// SoS workspace identity for semantic pages. The HiveBase workspace is trap-derived.
    pub workspace: u64,
    pub resident_slot: u32,
    pub resident_generation: u32,
    pub root_index: u32,
    pub mapping_index: u32,
    /// Semantic object-page identity or transport-window page index.
    pub page_index: u32,
    pub address_space_slot: u32,
    pub address_space_generation: u32,
    pub source_bytes: u32,
    pub object_slot: u32,
    pub object_generation: u32,
    pub object_page_index: u64,
    /// Root-image source offset or import-stream byte offset.
    pub byte_offset: u64,
    pub page_count: u32,
    /// Acquire success result. This is guest-physical, never host-physical.
    pub gpa: u64,
    /// Initialize/Seal success result when a write aperture or immutable content was closed.
    pub seal_epoch: u64,
    pub failure_reason: u64,
    pub binding_digest: [u8; 32],
    pub source_digest: [u8; 32],
    pub transfer_digest: [u8; 32],
    pub content_digest: [u8; 32],
    pub receipt_digest: [u8; 32],
    /// Acquire(Semantic) success result: trap-authenticated HiveBase resource workspace.
    /// This is distinct from the SoS `workspace` request selector.
    pub resource_workspace: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootResidentGatewayPage {
    parts: BootResidentGatewayParts,
    message_digest: [u8; 32],
}

/// Authority-free proof that a success digest was derived from the complete canonical response
/// shape. The private field prevents trusted adapters from accidentally accepting caller-chosen
/// nonzero bytes as a prepared receipt; it still grants no resident authority by itself.
#[cfg(feature = "boot-handoff")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootResidentGatewayReceiptDigest([u8; 32]);

#[cfg(feature = "boot-handoff")]
impl BootResidentGatewayReceiptDigest {
    pub const fn bytes(self) -> [u8; 32] {
        self.0
    }
}

impl BootResidentGatewayPage {
    pub fn new(parts: BootResidentGatewayParts) -> Result<Self, BootResidentGatewayError> {
        validate_parts(&parts)?;
        Ok(Self {
            parts,
            message_digest: [0; 32],
        })
    }

    pub const fn parts(self) -> BootResidentGatewayParts {
        self.parts
    }

    pub const fn message_digest(self) -> [u8; 32] {
        self.message_digest
    }

    pub fn encode(
        self,
    ) -> Result<[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES], BootResidentGatewayError> {
        let mut bytes = [0u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES];
        self.encode_into(&mut bytes)?;
        Ok(bytes)
    }

    /// Encode directly into caller-owned page storage. This is the production boot path: it
    /// avoids stacking a second 4KiB temporary beside the private mailbox/scratch work page.
    pub fn encode_into(
        self,
        bytes: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), BootResidentGatewayError> {
        validate_parts(&self.parts)?;
        bytes.fill(0);
        encode_fields(&mut bytes[..CANONICAL_BYTES], &self.parts);
        #[cfg(feature = "boot-handoff")]
        {
            let digest = message_digest(bytes);
            bytes[MESSAGE_DIGEST_START..MESSAGE_DIGEST_END].copy_from_slice(&digest);
        }
        Ok(())
    }

    pub fn parse_canonical(bytes: &[u8]) -> Result<Self, BootResidentGatewayError> {
        if bytes.len() < BOOT_RESIDENT_GATEWAY_PAGE_BYTES {
            return Err(BootResidentGatewayError::Truncated);
        }
        if bytes.len() != BOOT_RESIDENT_GATEWAY_PAGE_BYTES {
            return Err(BootResidentGatewayError::InvalidPageBytes);
        }
        let parts = decode_fields(bytes)?;
        let mut digest = [0u8; 32];
        digest.copy_from_slice(&bytes[MESSAGE_DIGEST_START..MESSAGE_DIGEST_END]);
        Ok(Self {
            parts,
            message_digest: digest,
        })
    }

    #[cfg(feature = "boot-handoff")]
    pub fn parse_digest_verified(
        bytes: &[u8],
    ) -> Result<BootResidentGatewayDigestVerifiedView<'_>, BootResidentGatewayError> {
        let page = Self::parse_canonical(bytes)?;
        let expected = message_digest(bytes);
        if digest_is_zero(&page.message_digest)
            || !constant_time_eq_32(&expected, &page.message_digest)
        {
            return Err(BootResidentGatewayError::MessageDigestMismatch);
        }
        Ok(BootResidentGatewayDigestVerifiedView { page, bytes })
    }
}

#[cfg(feature = "boot-handoff")]
#[derive(Clone, Copy, Debug)]
pub struct BootResidentGatewayDigestVerifiedView<'a> {
    page: BootResidentGatewayPage,
    bytes: &'a [u8],
}

#[cfg(feature = "boot-handoff")]
impl<'a> BootResidentGatewayDigestVerifiedView<'a> {
    pub const fn page(self) -> BootResidentGatewayPage {
        self.page
    }

    pub fn bytes(self) -> &'a [u8] {
        self.bytes
    }
}

/// Authority-free derivation of the only canonical success-receipt digest. The trusted HiveBase
/// adapter still decides whether it may mint that response for the authenticated current owner.
#[cfg(feature = "boot-handoff")]
pub fn boot_resident_gateway_success_receipt_digest(
    parts: BootResidentGatewayParts,
) -> Option<BootResidentGatewayReceiptDigest> {
    let mut shaped = parts;
    shaped.receipt_digest = [1; 32];
    validate_parts_shape(&shaped).ok()?;
    if shaped.owner != ResidentGatewayOwner::HiveBase
        || shaped.status != ResidentGatewayStatus::Success
    {
        return None;
    }
    Some(BootResidentGatewayReceiptDigest(
        success_receipt_digest_unchecked(parts),
    ))
}

/// Digest the one canonical transport scratch page before the private doorbell is rung.
///
/// The source length is part of the digest and every byte after it must already be zero. This is
/// an integrity calculation only: it neither proves that the bytes came from the kernel-only
/// scratch mapping nor grants permission to initialize a resident page.
#[cfg(feature = "boot-handoff")]
pub fn boot_resident_gateway_scratch_digest(source_bytes: u32, page: &[u8]) -> Option<[u8; 32]> {
    let source_bytes = usize::try_from(source_bytes).ok()?;
    if page.len() != BOOT_RESIDENT_GATEWAY_PAGE_BYTES
        || source_bytes == 0
        || source_bytes > page.len()
        || page[source_bytes..].iter().any(|byte| *byte != 0)
    {
        return None;
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(BOOT_RESIDENT_GATEWAY_SCRATCH_DIGEST_DOMAIN);
    hasher.update(&(source_bytes as u32).to_le_bytes());
    Some(*hasher.update(page).finalize().as_bytes())
}

/// Bind the exact initialized 4KiB bytes to the complete canonical Initialize request.
///
/// HiveBase computes this only after it has authenticated the trap/session and completed the
/// backing write. Keeping the derivation in the authority-free codec lets the private SoS adapter
/// verify test vectors without turning equal bytes into a content receipt.
#[cfg(feature = "boot-handoff")]
pub fn boot_resident_gateway_content_digest(
    request: BootResidentGatewayParts,
    page: &[u8],
) -> Option<[u8; 32]> {
    if request.owner != ResidentGatewayOwner::SoS
        || request.status != ResidentGatewayStatus::Request
        || request.operation != ResidentGatewayOperation::Initialize
        || page.len() != BOOT_RESIDENT_GATEWAY_PAGE_BYTES
    {
        return None;
    }
    let request = BootResidentGatewayPage::new(request).ok()?.encode().ok()?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(BOOT_RESIDENT_GATEWAY_CONTENT_DIGEST_DOMAIN);
    hasher.update(&request);
    Some(*hasher.update(page).finalize().as_bytes())
}

fn validate_parts(parts: &BootResidentGatewayParts) -> Result<(), BootResidentGatewayError> {
    validate_parts_shape(parts)?;
    #[cfg(feature = "boot-handoff")]
    if parts.owner == ResidentGatewayOwner::HiveBase
        && parts.status == ResidentGatewayStatus::Success
        && parts.receipt_digest != success_receipt_digest_unchecked(*parts)
    {
        return Err(BootResidentGatewayError::InvalidCombination);
    }
    Ok(())
}

fn validate_parts_shape(parts: &BootResidentGatewayParts) -> Result<(), BootResidentGatewayError> {
    if parts.operation_id == 0 || parts.boot_generation == 0 || parts.source_lease_epoch == 0 {
        return Err(BootResidentGatewayError::ZeroIdentity);
    }

    match (parts.owner, parts.status) {
        (ResidentGatewayOwner::SoS, ResidentGatewayStatus::Request) => {
            if !digest_is_zero(&parts.correlation_digest)
                || parts.failure_reason != 0
                || !result_fields_are_zero(parts)
            {
                return Err(BootResidentGatewayError::InvalidCombination);
            }
        }
        (ResidentGatewayOwner::HiveBase, ResidentGatewayStatus::Success) => {
            if digest_is_zero(&parts.correlation_digest)
                || parts.failure_reason != 0
                || digest_is_zero(&parts.receipt_digest)
            {
                return Err(BootResidentGatewayError::InvalidCombination);
            }
        }
        (ResidentGatewayOwner::HiveBase, status) if status.is_error() => {
            if digest_is_zero(&parts.correlation_digest)
                || parts.failure_reason == 0
                || !result_fields_are_zero(parts)
            {
                return Err(BootResidentGatewayError::InvalidCombination);
            }
        }
        _ => return Err(BootResidentGatewayError::InvalidCombination),
    }

    match parts.operation {
        ResidentGatewayOperation::Acquire => validate_acquire(parts),
        ResidentGatewayOperation::Initialize => validate_initialize(parts),
        ResidentGatewayOperation::Seal => validate_seal(parts),
        ResidentGatewayOperation::Scrub | ResidentGatewayOperation::AbortAcquire => {
            validate_release(parts)
        }
    }
}

fn validate_acquire(parts: &BootResidentGatewayParts) -> Result<(), BootResidentGatewayError> {
    if parts.target_operation != 0
        || parts.content_policy != ResidentGatewayContentPolicy::None
        || parts.object_slot != 0
        || parts.object_generation != 0
        || parts.object_page_index != 0
        || parts.page_count != 0
        || !digest_is_zero(&parts.source_digest)
        || !digest_is_zero(&parts.transfer_digest)
        || parts.seal_epoch != 0
        || !digest_is_zero(&parts.content_digest)
    {
        return Err(BootResidentGatewayError::InvalidCombination);
    }
    validate_page_identity(parts)?;
    match parts.status {
        ResidentGatewayStatus::Success => {
            if parts.gpa == 0 || parts.gpa % BOOT_PRIVATE_RESIDENT_PAGE_BYTES != 0 {
                return Err(BootResidentGatewayError::InvalidCombination);
            }
            match parts.page_kind {
                ResidentGatewayPageKind::Semantic
                    if WorkspaceResourceIdentity::from_packed(parts.resource_workspace)
                        .is_none() =>
                {
                    return Err(BootResidentGatewayError::InvalidCombination);
                }
                ResidentGatewayPageKind::Transport if parts.resource_workspace != 0 => {
                    return Err(BootResidentGatewayError::InvalidCombination);
                }
                _ => {}
            }
        }
        _ if parts.gpa != 0 || parts.resource_workspace != 0 => {
            return Err(BootResidentGatewayError::InvalidCombination)
        }
        _ => {}
    }
    Ok(())
}

fn validate_initialize(parts: &BootResidentGatewayParts) -> Result<(), BootResidentGatewayError> {
    if parts.target_operation == 0
        || parts.gpa != 0
        || parts.resource_workspace != 0
        || parts.page_count != 0
    {
        return Err(BootResidentGatewayError::InvalidCombination);
    }
    validate_page_identity(parts)?;
    match (parts.page_kind, parts.content_policy) {
        (ResidentGatewayPageKind::Semantic, ResidentGatewayContentPolicy::ZeroPrivate) => {
            if parts.object_generation == 0
                || parts.source_bytes != 0
                || parts.byte_offset != 0
                || !digest_is_zero(&parts.source_digest)
                || !digest_is_zero(&parts.transfer_digest)
            {
                return Err(BootResidentGatewayError::InvalidCombination);
            }
        }
        (
            ResidentGatewayPageKind::Semantic,
            ResidentGatewayContentPolicy::CopyPrivate | ResidentGatewayContentPolicy::CopySealed,
        ) => {
            if parts.object_generation == 0
                || parts.source_bytes == 0
                || u64::from(parts.source_bytes) > BOOT_PRIVATE_RESIDENT_PAGE_BYTES
                || digest_is_zero(&parts.source_digest)
                || !digest_is_zero(&parts.transfer_digest)
            {
                return Err(BootResidentGatewayError::InvalidCombination);
            }
        }
        (ResidentGatewayPageKind::Transport, ResidentGatewayContentPolicy::ImportBytes) => {
            if parts.object_slot != 0
                || parts.object_generation != 0
                || parts.object_page_index != 0
                || parts.source_bytes == 0
                || u64::from(parts.source_bytes) > BOOT_PRIVATE_RESIDENT_PAGE_BYTES
                || parts.byte_offset % BOOT_PRIVATE_RESIDENT_PAGE_BYTES != 0
                || digest_is_zero(&parts.source_digest)
                || !digest_is_zero(&parts.transfer_digest)
            {
                return Err(BootResidentGatewayError::InvalidCombination);
            }
        }
        _ => return Err(BootResidentGatewayError::InvalidCombination),
    }

    match parts.status {
        ResidentGatewayStatus::Success => {
            if digest_is_zero(&parts.content_digest)
                || (matches!(
                    parts.content_policy,
                    ResidentGatewayContentPolicy::CopySealed
                        | ResidentGatewayContentPolicy::ImportBytes
                ) != (parts.seal_epoch != 0))
            {
                return Err(BootResidentGatewayError::InvalidCombination);
            }
        }
        _ if parts.seal_epoch != 0 || !digest_is_zero(&parts.content_digest) => {
            return Err(BootResidentGatewayError::InvalidCombination)
        }
        _ => {}
    }
    Ok(())
}

fn validate_seal(parts: &BootResidentGatewayParts) -> Result<(), BootResidentGatewayError> {
    if parts.page_kind != ResidentGatewayPageKind::Transport
        || parts.content_policy != ResidentGatewayContentPolicy::None
        || parts.target_operation != 0
        || !page_identity_fields_are_zero(parts)
        || parts.workspace != 0
        || parts.object_slot != 0
        || parts.object_generation != 0
        || parts.object_page_index != 0
        || parts.source_bytes != 0
        || parts.byte_offset != 0
        || parts.page_count == 0
        || digest_is_zero(&parts.binding_digest)
        || !digest_is_zero(&parts.source_digest)
        || digest_is_zero(&parts.transfer_digest)
        || parts.gpa != 0
        || parts.resource_workspace != 0
        || !digest_is_zero(&parts.content_digest)
    {
        return Err(BootResidentGatewayError::InvalidCombination);
    }
    match parts.status {
        ResidentGatewayStatus::Success if parts.seal_epoch == 0 => {
            Err(BootResidentGatewayError::InvalidCombination)
        }
        ResidentGatewayStatus::Success => Ok(()),
        _ if parts.seal_epoch != 0 => Err(BootResidentGatewayError::InvalidCombination),
        _ => Ok(()),
    }
}

fn validate_release(parts: &BootResidentGatewayParts) -> Result<(), BootResidentGatewayError> {
    if parts.target_operation == 0
        || parts.content_policy != ResidentGatewayContentPolicy::None
        || parts.object_slot != 0
        || parts.object_generation != 0
        || parts.object_page_index != 0
        || parts.source_bytes != 0
        || parts.byte_offset != 0
        || parts.page_count != 0
        || parts.gpa != 0
        || parts.resource_workspace != 0
        || parts.seal_epoch != 0
        || !digest_is_zero(&parts.source_digest)
        || !digest_is_zero(&parts.transfer_digest)
        || !digest_is_zero(&parts.content_digest)
    {
        return Err(BootResidentGatewayError::InvalidCombination);
    }
    validate_page_identity(parts)
}

fn validate_page_identity(
    parts: &BootResidentGatewayParts,
) -> Result<(), BootResidentGatewayError> {
    if parts.resident_generation == 0 {
        return Err(BootResidentGatewayError::ZeroIdentity);
    }
    let carries_source = matches!(
        parts.operation,
        ResidentGatewayOperation::Acquire | ResidentGatewayOperation::Initialize
    );
    match parts.page_kind {
        ResidentGatewayPageKind::Semantic => {
            if parts.workspace == 0
                || parts.address_space_slot != 0
                || parts.address_space_generation != 0
                || !digest_is_zero(&parts.binding_digest)
                || (parts.operation != ResidentGatewayOperation::Initialize
                    && (parts.source_bytes != 0 || parts.byte_offset != 0))
            {
                return Err(BootResidentGatewayError::InvalidCombination);
            }
        }
        ResidentGatewayPageKind::Transport => {
            if parts.workspace != 0
                || parts.root_index != 0
                || parts.mapping_index != 0
                || parts.address_space_generation == 0
                || digest_is_zero(&parts.binding_digest)
                || (carries_source
                    && (parts.source_bytes == 0
                        || u64::from(parts.source_bytes) > BOOT_PRIVATE_RESIDENT_PAGE_BYTES
                        || parts.byte_offset % BOOT_PRIVATE_RESIDENT_PAGE_BYTES != 0))
                || (!carries_source && (parts.source_bytes != 0 || parts.byte_offset != 0))
            {
                return Err(BootResidentGatewayError::InvalidCombination);
            }
        }
    }
    Ok(())
}

fn result_fields_are_zero(parts: &BootResidentGatewayParts) -> bool {
    parts.gpa == 0
        && parts.resource_workspace == 0
        && parts.seal_epoch == 0
        && digest_is_zero(&parts.content_digest)
        && digest_is_zero(&parts.receipt_digest)
}

fn page_identity_fields_are_zero(parts: &BootResidentGatewayParts) -> bool {
    parts.resident_slot == 0
        && parts.resident_generation == 0
        && parts.root_index == 0
        && parts.mapping_index == 0
        && parts.page_index == 0
        && parts.address_space_slot == 0
        && parts.address_space_generation == 0
}

fn decode_fields(bytes: &[u8]) -> Result<BootResidentGatewayParts, BootResidentGatewayError> {
    if bytes[0..8] != BOOT_RESIDENT_GATEWAY_MAGIC {
        return Err(BootResidentGatewayError::InvalidMagic);
    }
    let version = read_u16(bytes, 8);
    if version != BOOT_RESIDENT_GATEWAY_VERSION {
        return Err(BootResidentGatewayError::UnsupportedVersion(version));
    }
    if read_u16(bytes, 10) as usize != BOOT_RESIDENT_GATEWAY_HEADER_BYTES {
        return Err(BootResidentGatewayError::InvalidHeaderBytes);
    }
    if read_u32(bytes, 12) as usize != BOOT_RESIDENT_GATEWAY_PAGE_BYTES {
        return Err(BootResidentGatewayError::InvalidPageBytes);
    }
    let owner = ResidentGatewayOwner::from_raw(read_u16(bytes, 16))
        .ok_or(BootResidentGatewayError::UnknownOwner(read_u16(bytes, 16)))?;
    let operation = ResidentGatewayOperation::from_raw(read_u16(bytes, 18)).ok_or(
        BootResidentGatewayError::UnknownOperation(read_u16(bytes, 18)),
    )?;
    let status = ResidentGatewayStatus::from_raw(read_u16(bytes, 20))
        .ok_or(BootResidentGatewayError::UnknownStatus(read_u16(bytes, 20)))?;
    let page_kind = ResidentGatewayPageKind::from_raw(read_u16(bytes, 22)).ok_or(
        BootResidentGatewayError::UnknownPageKind(read_u16(bytes, 22)),
    )?;
    let content_policy = ResidentGatewayContentPolicy::from_raw(read_u16(bytes, 24)).ok_or(
        BootResidentGatewayError::UnknownContentPolicy(read_u16(bytes, 24)),
    )?;
    if read_u16(bytes, 26) != 0 {
        return Err(BootResidentGatewayError::NonZeroFlags);
    }
    if read_u32(bytes, 28) as usize != BOOT_RESIDENT_GATEWAY_BODY_BYTES {
        return Err(BootResidentGatewayError::InvalidBodyBytes);
    }
    if bytes[112..128].iter().any(|byte| *byte != 0)
        || read_u32(bytes, 212) != 0
        || bytes[CANONICAL_BYTES..].iter().any(|byte| *byte != 0)
    {
        return Err(BootResidentGatewayError::NonZeroReserved);
    }

    let parts = BootResidentGatewayParts {
        owner,
        operation,
        status,
        page_kind,
        content_policy,
        operation_id: read_u64(bytes, 32),
        target_operation: read_u64(bytes, 40),
        correlation_digest: digest_at(bytes, CORRELATION_DIGEST_START),
        boot_generation: read_u64(bytes, 128),
        source_lease_epoch: read_u64(bytes, 136),
        workspace: read_u64(bytes, 144),
        resident_slot: read_u32(bytes, 152),
        resident_generation: read_u32(bytes, 156),
        root_index: read_u32(bytes, 160),
        mapping_index: read_u32(bytes, 164),
        page_index: read_u32(bytes, 168),
        address_space_slot: read_u32(bytes, 172),
        address_space_generation: read_u32(bytes, 176),
        source_bytes: read_u32(bytes, 180),
        object_slot: read_u32(bytes, 184),
        object_generation: read_u32(bytes, 188),
        object_page_index: read_u64(bytes, 192),
        byte_offset: read_u64(bytes, 200),
        page_count: read_u32(bytes, 208),
        gpa: read_u64(bytes, 216),
        seal_epoch: read_u64(bytes, 224),
        failure_reason: read_u64(bytes, 232),
        binding_digest: digest_at(bytes, BINDING_DIGEST_START),
        source_digest: digest_at(bytes, SOURCE_DIGEST_START),
        transfer_digest: digest_at(bytes, TRANSFER_DIGEST_START),
        content_digest: digest_at(bytes, CONTENT_DIGEST_START),
        receipt_digest: digest_at(bytes, RECEIPT_DIGEST_START),
        resource_workspace: read_u64(bytes, RESOURCE_WORKSPACE_START),
    };
    validate_parts(&parts)?;
    Ok(parts)
}

fn encode_fields(bytes: &mut [u8], parts: &BootResidentGatewayParts) {
    assert!(bytes.len() >= CANONICAL_BYTES);
    bytes[0..8].copy_from_slice(&BOOT_RESIDENT_GATEWAY_MAGIC);
    put_u16(bytes, 8, BOOT_RESIDENT_GATEWAY_VERSION);
    put_u16(bytes, 10, BOOT_RESIDENT_GATEWAY_HEADER_BYTES as u16);
    put_u32(bytes, 12, BOOT_RESIDENT_GATEWAY_PAGE_BYTES as u32);
    put_u16(bytes, 16, parts.owner.raw());
    put_u16(bytes, 18, parts.operation.raw());
    put_u16(bytes, 20, parts.status.raw());
    put_u16(bytes, 22, parts.page_kind.raw());
    put_u16(bytes, 24, parts.content_policy.raw());
    put_u32(bytes, 28, BOOT_RESIDENT_GATEWAY_BODY_BYTES as u32);
    put_u64(bytes, 32, parts.operation_id);
    put_u64(bytes, 40, parts.target_operation);
    bytes[CORRELATION_DIGEST_START..CORRELATION_DIGEST_END]
        .copy_from_slice(&parts.correlation_digest);
    put_u64(bytes, 128, parts.boot_generation);
    put_u64(bytes, 136, parts.source_lease_epoch);
    put_u64(bytes, 144, parts.workspace);
    put_u32(bytes, 152, parts.resident_slot);
    put_u32(bytes, 156, parts.resident_generation);
    put_u32(bytes, 160, parts.root_index);
    put_u32(bytes, 164, parts.mapping_index);
    put_u32(bytes, 168, parts.page_index);
    put_u32(bytes, 172, parts.address_space_slot);
    put_u32(bytes, 176, parts.address_space_generation);
    put_u32(bytes, 180, parts.source_bytes);
    put_u32(bytes, 184, parts.object_slot);
    put_u32(bytes, 188, parts.object_generation);
    put_u64(bytes, 192, parts.object_page_index);
    put_u64(bytes, 200, parts.byte_offset);
    put_u32(bytes, 208, parts.page_count);
    put_u64(bytes, 216, parts.gpa);
    put_u64(bytes, 224, parts.seal_epoch);
    put_u64(bytes, 232, parts.failure_reason);
    bytes[BINDING_DIGEST_START..BINDING_DIGEST_START + 32].copy_from_slice(&parts.binding_digest);
    bytes[SOURCE_DIGEST_START..SOURCE_DIGEST_START + 32].copy_from_slice(&parts.source_digest);
    bytes[TRANSFER_DIGEST_START..TRANSFER_DIGEST_START + 32]
        .copy_from_slice(&parts.transfer_digest);
    bytes[CONTENT_DIGEST_START..CONTENT_DIGEST_START + 32].copy_from_slice(&parts.content_digest);
    bytes[RECEIPT_DIGEST_START..RECEIPT_DIGEST_START + 32].copy_from_slice(&parts.receipt_digest);
    put_u64(bytes, RESOURCE_WORKSPACE_START, parts.resource_workspace);
}

#[cfg(feature = "boot-handoff")]
#[inline(never)]
fn message_digest(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(BOOT_RESIDENT_GATEWAY_DIGEST_DOMAIN);
    hasher.update(&bytes[..MESSAGE_DIGEST_START]);
    hasher.update(&[0u8; 32]);
    hasher.update(&bytes[MESSAGE_DIGEST_END..]);
    *hasher.finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
fn success_receipt_digest_unchecked(mut parts: BootResidentGatewayParts) -> [u8; 32] {
    parts.receipt_digest = [0; 32];
    let mut bytes = [0u8; CANONICAL_BYTES];
    encode_fields(&mut bytes, &parts);
    let mut hasher = blake3::Hasher::new();
    hasher.update(BOOT_RESIDENT_GATEWAY_RECEIPT_DOMAIN);
    hasher.update(&bytes);
    hasher.update(&ZERO_CANONICAL_TAIL);
    *hasher.finalize().as_bytes()
}

const fn digest_is_zero(digest: &[u8; 32]) -> bool {
    let mut index = 0usize;
    while index < digest.len() {
        if digest[index] != 0 {
            return false;
        }
        index += 1;
    }
    true
}

fn digest_at(bytes: &[u8], offset: usize) -> [u8; 32] {
    let mut digest = [0u8; 32];
    digest.copy_from_slice(&bytes[offset..offset + 32]);
    digest
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ])
}

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest(value: u8) -> [u8; 32] {
        [value; 32]
    }

    fn semantic(operation: ResidentGatewayOperation) -> BootResidentGatewayParts {
        BootResidentGatewayParts {
            owner: ResidentGatewayOwner::SoS,
            operation,
            status: ResidentGatewayStatus::Request,
            page_kind: ResidentGatewayPageKind::Semantic,
            content_policy: ResidentGatewayContentPolicy::None,
            operation_id: 11,
            target_operation: 0,
            correlation_digest: [0; 32],
            boot_generation: 2,
            source_lease_epoch: 3,
            workspace: 4,
            resident_slot: 5,
            resident_generation: 6,
            root_index: 0,
            mapping_index: 0,
            page_index: 0,
            address_space_slot: 0,
            address_space_generation: 0,
            source_bytes: 0,
            object_slot: 0,
            object_generation: 0,
            object_page_index: 0,
            byte_offset: 0,
            page_count: 0,
            gpa: 0,
            seal_epoch: 0,
            failure_reason: 0,
            binding_digest: [0; 32],
            source_digest: [0; 32],
            transfer_digest: [0; 32],
            content_digest: [0; 32],
            receipt_digest: [0; 32],
            resource_workspace: 0,
        }
    }

    fn transport(operation: ResidentGatewayOperation) -> BootResidentGatewayParts {
        let mut parts = semantic(operation);
        parts.page_kind = ResidentGatewayPageKind::Transport;
        parts.workspace = 0;
        parts.address_space_slot = 7;
        parts.address_space_generation = 8;
        parts.source_bytes = 4096;
        parts.binding_digest = digest(1);
        parts
    }

    #[test]
    fn strict_request_shapes_roundtrip() {
        let acquire_semantic = semantic(ResidentGatewayOperation::Acquire);
        let acquire_transport = transport(ResidentGatewayOperation::Acquire);

        let mut initialize_zero = semantic(ResidentGatewayOperation::Initialize);
        initialize_zero.target_operation = 10;
        initialize_zero.content_policy = ResidentGatewayContentPolicy::ZeroPrivate;
        initialize_zero.object_slot = 9;
        initialize_zero.object_generation = 1;

        let mut initialize_copy = initialize_zero;
        initialize_copy.content_policy = ResidentGatewayContentPolicy::CopySealed;
        initialize_copy.source_bytes = 2048;
        initialize_copy.byte_offset = 8192;
        initialize_copy.source_digest = digest(2);

        let mut initialize_transport = transport(ResidentGatewayOperation::Initialize);
        initialize_transport.target_operation = 12;
        initialize_transport.content_policy = ResidentGatewayContentPolicy::ImportBytes;
        initialize_transport.source_digest = digest(3);

        let mut seal = transport(ResidentGatewayOperation::Seal);
        seal.resident_slot = 0;
        seal.resident_generation = 0;
        seal.page_index = 0;
        seal.address_space_slot = 0;
        seal.address_space_generation = 0;
        seal.source_bytes = 0;
        seal.page_count = 4;
        seal.transfer_digest = digest(4);

        let mut scrub = semantic(ResidentGatewayOperation::Scrub);
        scrub.target_operation = 13;

        let mut abort = acquire_transport;
        abort.operation = ResidentGatewayOperation::AbortAcquire;
        abort.target_operation = 14;
        abort.source_bytes = 0;

        for parts in [
            acquire_semantic,
            acquire_transport,
            initialize_zero,
            initialize_copy,
            initialize_transport,
            seal,
            scrub,
            abort,
        ] {
            let encoded = BootResidentGatewayPage::new(parts)
                .unwrap_or_else(|error| panic!("{parts:?}: {error:?}"))
                .encode()
                .unwrap();
            assert_eq!(
                BootResidentGatewayPage::parse_canonical(&encoded)
                    .unwrap()
                    .parts(),
                parts
            );
        }
    }

    #[test]
    fn unused_fields_and_reserved_bytes_are_rejected() {
        let mut invalid = semantic(ResidentGatewayOperation::Acquire);
        invalid.object_generation = 1;
        assert_eq!(
            BootResidentGatewayPage::new(invalid),
            Err(BootResidentGatewayError::InvalidCombination)
        );

        let encoded = BootResidentGatewayPage::new(semantic(ResidentGatewayOperation::Acquire))
            .unwrap()
            .encode()
            .unwrap();
        let mut reserved = encoded;
        reserved[500] = 1;
        assert_eq!(
            BootResidentGatewayPage::parse_canonical(&reserved),
            Err(BootResidentGatewayError::NonZeroReserved)
        );
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn request_digest_and_success_receipt_bind_complete_pages() {
        let request_bytes =
            BootResidentGatewayPage::new(semantic(ResidentGatewayOperation::Acquire))
                .unwrap()
                .encode()
                .unwrap();
        let request = BootResidentGatewayPage::parse_digest_verified(&request_bytes)
            .unwrap()
            .page();

        let mut response = request.parts();
        response.owner = ResidentGatewayOwner::HiveBase;
        response.status = ResidentGatewayStatus::Success;
        response.correlation_digest = request.message_digest();
        response.gpa = 0xC420_0000;
        response.resource_workspace = WorkspaceResourceIdentity::new(2, 3).unwrap().packed();
        response.receipt_digest = [1; 32];
        response.receipt_digest = boot_resident_gateway_success_receipt_digest(response)
            .unwrap()
            .bytes();
        let response_bytes = BootResidentGatewayPage::new(response)
            .unwrap()
            .encode()
            .unwrap();
        assert!(BootResidentGatewayPage::parse_digest_verified(&response_bytes).is_ok());
        assert!(response_bytes[CANONICAL_BYTES..]
            .iter()
            .all(|byte| *byte == 0));

        let mut reference_page = response_bytes;
        reference_page[MESSAGE_DIGEST_START..MESSAGE_DIGEST_END].fill(0);
        reference_page[RECEIPT_DIGEST_START..RECEIPT_DIGEST_START + 32].fill(0);
        let mut reference_hasher = blake3::Hasher::new();
        reference_hasher.update(BOOT_RESIDENT_GATEWAY_RECEIPT_DOMAIN);
        let reference_receipt = *reference_hasher
            .update(&reference_page)
            .finalize()
            .as_bytes();
        assert_eq!(response.receipt_digest, reference_receipt);

        let mut different_workspace = response;
        different_workspace.resource_workspace =
            WorkspaceResourceIdentity::new(2, 4).unwrap().packed();
        different_workspace.receipt_digest = [1; 32];
        different_workspace.receipt_digest =
            boot_resident_gateway_success_receipt_digest(different_workspace)
                .unwrap()
                .bytes();
        assert_ne!(different_workspace.receipt_digest, response.receipt_digest);

        let mut corrupted = response_bytes;
        corrupted[MESSAGE_DIGEST_START] ^= 1;
        assert!(matches!(
            BootResidentGatewayPage::parse_digest_verified(&corrupted),
            Err(BootResidentGatewayError::MessageDigestMismatch)
        ));
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn only_semantic_acquire_success_carries_resource_workspace() {
        let mut semantic_success = semantic(ResidentGatewayOperation::Acquire);
        semantic_success.owner = ResidentGatewayOwner::HiveBase;
        semantic_success.status = ResidentGatewayStatus::Success;
        semantic_success.correlation_digest = digest(9);
        semantic_success.gpa = 0xC420_0000;
        semantic_success.receipt_digest = digest(8);
        assert_eq!(
            BootResidentGatewayPage::new(semantic_success),
            Err(BootResidentGatewayError::InvalidCombination)
        );

        semantic_success.resource_workspace =
            WorkspaceResourceIdentity::new(0, 1).unwrap().packed();
        semantic_success.receipt_digest = [1; 32];
        semantic_success.receipt_digest =
            boot_resident_gateway_success_receipt_digest(semantic_success)
                .unwrap()
                .bytes();
        assert!(BootResidentGatewayPage::new(semantic_success).is_ok());

        let mut transport_success = transport(ResidentGatewayOperation::Acquire);
        transport_success.owner = ResidentGatewayOwner::HiveBase;
        transport_success.status = ResidentGatewayStatus::Success;
        transport_success.correlation_digest = digest(9);
        transport_success.gpa = 0xC420_0000;
        transport_success.resource_workspace = semantic_success.resource_workspace;
        transport_success.receipt_digest = digest(8);
        assert_eq!(
            BootResidentGatewayPage::new(transport_success),
            Err(BootResidentGatewayError::InvalidCombination)
        );
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn scratch_and_content_digests_bind_length_tail_and_request() {
        let mut bytes = [0u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES];
        bytes[..3].copy_from_slice(b"abc");
        let scratch = boot_resident_gateway_scratch_digest(3, &bytes).unwrap();
        assert_ne!(scratch, [0; 32]);
        assert_ne!(
            scratch,
            boot_resident_gateway_scratch_digest(4, &bytes).unwrap()
        );
        bytes[10] = 1;
        assert_eq!(boot_resident_gateway_scratch_digest(3, &bytes), None);
        bytes[10] = 0;

        let mut initialize = semantic(ResidentGatewayOperation::Initialize);
        initialize.target_operation = 10;
        initialize.content_policy = ResidentGatewayContentPolicy::ZeroPrivate;
        initialize.object_generation = 1;
        let content = boot_resident_gateway_content_digest(initialize, &bytes).unwrap();
        let mut different = initialize;
        different.operation_id += 1;
        assert_ne!(
            content,
            boot_resident_gateway_content_digest(different, &bytes).unwrap()
        );
        bytes[0] ^= 1;
        assert_ne!(
            content,
            boot_resident_gateway_content_digest(initialize, &bytes).unwrap()
        );
    }

    #[test]
    fn private_extension_functions_are_exact_and_disjoint() {
        use crate::boot_private_handoff::BootPrivateHandoffFunction;

        assert_eq!(
            BootPrivateHandoffFunction::from_raw(0),
            Some(BootPrivateHandoffFunction::Exchange)
        );
        assert_eq!(
            BootPrivateHandoffFunction::from_raw(1),
            Some(BootPrivateHandoffFunction::ResidentExchange)
        );
        assert_eq!(
            BootPrivateHandoffFunction::from_raw(3),
            if cfg!(feature = "c4-memory-import") {
                Some(BootPrivateHandoffFunction::LocalWorkspaceChannelBinding)
            } else {
                None
            }
        );
        assert_eq!(
            BootPrivateHandoffFunction::from_raw(4),
            if cfg!(feature = "c4-memory-import") {
                Some(BootPrivateHandoffFunction::LocalWorkspaceChannelSubmit)
            } else {
                None
            }
        );
    }
}
