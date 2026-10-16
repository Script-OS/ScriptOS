//! Canonical SoS↔HiveBase v9 workspace-memory transaction page.
//!
//! This is an authority-free codec.  Parsing a digest-verified page does not grant a
//! capability; the kernel and the workspace owner must still authenticate its provenance.

#[cfg(feature = "boot-handoff")]
use constant_time_eq::constant_time_eq_32;

use crate::boot_resident_gateway::ResidentGatewayOwner;
pub use crate::boot_resident_gateway::ResidentGatewayStatus as WorkspaceMemoryStatus;
use crate::device_gateway::WorkspaceResourceIdentity;

pub const WORKSPACE_MEMORY_GATEWAY_MAGIC: [u8; 8] = *b"SOSWMG09";
pub const WORKSPACE_MEMORY_GATEWAY_VERSION: u16 = 9;
pub const WORKSPACE_MEMORY_GATEWAY_HEADER_BYTES: usize = 128;
pub const WORKSPACE_MEMORY_GATEWAY_BODY_BYTES: usize = 176;
pub const WORKSPACE_MEMORY_GATEWAY_CANONICAL_BYTES: usize = 304;
pub const WORKSPACE_MEMORY_GATEWAY_PAGE_BYTES: usize = 4096;
pub const WORKSPACE_MEMORY_GATEWAY_DIGEST_DOMAIN: &[u8] =
    b"ScriptOS WorkspaceMemoryGatewayPage v9\0";
pub const CACHE_PAGE_WRITE_DIGEST_DOMAIN: &[u8] = b"ScriptOS Cache Page Write v1\0";
pub const WORKSPACE_MEMORY_RESIDENT_BASE: u64 =
    crate::boot_private_handoff::BOOT_PRIVATE_RESIDENT_ARENA_BASE
        + crate::boot_private_handoff::BOOT_PRIVATE_RESIDENT_ARENA_BYTES;
pub const WORKSPACE_MEMORY_RESIDENT_EXTENTS: usize = 64;
pub const WORKSPACE_MEMORY_RESIDENT_BYTES: u64 =
    WORKSPACE_MEMORY_RESIDENT_EXTENTS as u64 * 2 * 1024 * 1024;

const CORRELATION: usize = 32;
const MESSAGE: usize = 64;
const BODY: usize = 128;
const PAGE_INDEX: usize = 240;
const GUEST_PHYSICAL_ADDRESS_OFFSET: usize = 248;
const LEASE_EPOCH: usize = 256;
const PAYLOAD_BYTES: usize = 264;
const PAYLOAD_DIGEST: usize = 272;
const MAX_PAGE: u64 = u64::MAX / 4096;
const _: () =
    assert!(WORKSPACE_MEMORY_GATEWAY_HEADER_BYTES + WORKSPACE_MEMORY_GATEWAY_BODY_BYTES == 304);
const _: () = {
    assert!(WORKSPACE_MEMORY_RESIDENT_BASE % (2 * 1024 * 1024) == 0);
    assert!(
        WORKSPACE_MEMORY_RESIDENT_BASE >> 30
            == (WORKSPACE_MEMORY_RESIDENT_BASE + WORKSPACE_MEMORY_RESIDENT_BYTES - 1) >> 30
    );
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceMemoryAction {
    Prepare,
    Commit,
    Abort,
    Observe,
    Materialize,
    Release,
    Acknowledge,
    Seal,
    /// Copy a digest-bound scratch prefix into an exact materialized cache page and zero tail.
    Write,
    /// Snapshot one exact sealed cache page through the original private scratch page.
    Read,
    /// Initialize one exact committed private Preserve page before the kernel exposes a PTE.
    InitializePrivatePage,
    /// Retire only that page initialization intent, not the original Preserve operation.
    AcknowledgePrivatePage,
}
impl WorkspaceMemoryAction {
    pub const fn raw(self) -> u16 {
        match self {
            Self::Prepare => 1,
            Self::Commit => 2,
            Self::Abort => 3,
            Self::Observe => 4,
            Self::Materialize => 5,
            Self::Release => 6,
            Self::Acknowledge => 7,
            Self::Seal => 8,
            Self::Write => 9,
            Self::Read => 10,
            Self::InitializePrivatePage => 11,
            Self::AcknowledgePrivatePage => 12,
        }
    }
    fn from_raw(v: u16) -> Option<Self> {
        match v {
            1 => Some(Self::Prepare),
            2 => Some(Self::Commit),
            3 => Some(Self::Abort),
            4 => Some(Self::Observe),
            5 => Some(Self::Materialize),
            6 => Some(Self::Release),
            7 => Some(Self::Acknowledge),
            8 => Some(Self::Seal),
            9 => Some(Self::Write),
            10 => Some(Self::Read),
            11 => Some(Self::InitializePrivatePage),
            12 => Some(Self::AcknowledgePrivatePage),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryOperationState {
    Prepared,
    Committed,
    Aborted,
    Released,
    /// Transient acknowledgement of replay retirement, never a stored outcome or refund.
    Acknowledged,
    /// The original cache lease is still live; all of its G-stage writes are revoked.
    Sealed,
}
impl MemoryOperationState {
    fn raw(self) -> u16 {
        match self {
            Self::Prepared => 1,
            Self::Committed => 2,
            Self::Aborted => 3,
            Self::Released => 4,
            Self::Acknowledged => 5,
            Self::Sealed => 6,
        }
    }
    fn from_raw(v: u16) -> Option<Self> {
        match v {
            1 => Some(Self::Prepared),
            2 => Some(Self::Committed),
            3 => Some(Self::Aborted),
            4 => Some(Self::Released),
            5 => Some(Self::Acknowledged),
            6 => Some(Self::Sealed),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryObjectIdentity {
    pub slot: u32,
    pub generation: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MappingIdentity {
    pub id: u64,
    pub epoch: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageRange {
    pub base_page: u64,
    pub page_count: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryMethod {
    VirtualReserve {
        guard_low_pages: u64,
        guard_high_pages: u64,
    },
    PreserveCommit,
    Decommit,
    /// Whole-object clean cache residency. This owns resident capacity and exact physical
    /// leases without promising Preserve. Content/admission policy remains with the producer.
    CacheResident {
        execute: bool,
    },
}

impl MemoryMethod {
    pub const fn owns_backing(self) -> bool {
        matches!(self, Self::PreserveCommit | Self::CacheResident { .. })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryOperationRequest {
    pub operation_id: u64,
    pub machine_policy_epoch: u64,
    pub boot_generation: u64,
    pub logical_workspace_id: u64,
    pub logical_workspace_generation: u32,
    pub workspace: WorkspaceResourceIdentity,
    pub object: MemoryObjectIdentity,
    pub mapping: MappingIdentity,
    pub range: PageRange,
    pub method: MemoryMethod,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkspaceResidentPage {
    pub guest_physical_address: u64,
    pub lease_epoch: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkspaceMemoryPage {
    owner: ResidentGatewayOwner,
    action: WorkspaceMemoryAction,
    status: WorkspaceMemoryStatus,
    state: Option<MemoryOperationState>,
    request: MemoryOperationRequest,
    correlation: [u8; 32],
    message: [u8; 32],
    resident: Option<WorkspaceResidentPage>,
    page_index: u64,
    payload_bytes: u64,
    payload_digest: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceMemoryGatewayError {
    InvalidLength,
    InvalidMagic,
    InvalidVersion,
    NonZeroReserved,
    InvalidField,
    InvalidCombination,
    InvalidDigest,
}

impl WorkspaceMemoryPage {
    #[cfg(feature = "boot-handoff")]
    pub fn request(
        action: WorkspaceMemoryAction,
        request: MemoryOperationRequest,
    ) -> Result<Self, WorkspaceMemoryGatewayError> {
        if matches!(action, WorkspaceMemoryAction::Materialize) && !request.method.owns_backing()
            || matches!(action, WorkspaceMemoryAction::Release)
                && matches!(request.method, MemoryMethod::Decommit)
            || matches!(action, WorkspaceMemoryAction::Seal)
                && !matches!(request.method, MemoryMethod::CacheResident { .. })
        {
            return Err(WorkspaceMemoryGatewayError::InvalidCombination);
        }
        Self::request_inner(action, request, 0)
    }
    #[cfg(feature = "boot-handoff")]
    pub fn materialization_request(
        request: MemoryOperationRequest,
        page_index: u64,
    ) -> Result<Self, WorkspaceMemoryGatewayError> {
        Self::request_inner(WorkspaceMemoryAction::Materialize, request, page_index)
    }

    #[cfg(feature = "boot-handoff")]
    pub fn cache_write_request(
        request: MemoryOperationRequest,
        page_index: u64,
        resident: WorkspaceResidentPage,
        bytes: &[u8],
    ) -> Result<Self, WorkspaceMemoryGatewayError> {
        let mut page = Self {
            owner: ResidentGatewayOwner::SoS,
            action: WorkspaceMemoryAction::Write,
            status: WorkspaceMemoryStatus::Request,
            state: None,
            request,
            correlation: [0; 32],
            message: [0; 32],
            resident: Some(resident),
            page_index,
            payload_bytes: bytes.len() as u64,
            payload_digest: cache_page_write_digest(bytes),
        };
        page.validate_fields()?;
        let mut encoded = [0; WORKSPACE_MEMORY_GATEWAY_PAGE_BYTES];
        page.encode_fields(&mut encoded);
        page.message = digest(&encoded);
        Ok(page)
    }
    #[cfg(feature = "boot-handoff")]
    pub fn initialize_private_page_request(
        request: MemoryOperationRequest,
        page_index: u64,
        resident: WorkspaceResidentPage,
        bytes: &[u8],
    ) -> Result<Self, WorkspaceMemoryGatewayError> {
        Self::private_page_request(
            WorkspaceMemoryAction::InitializePrivatePage,
            request,
            page_index,
            resident,
            bytes.len() as u64,
            private_page_init_digest(bytes),
        )
    }

    #[cfg(feature = "boot-handoff")]
    pub fn acknowledge_private_page_request(
        request: MemoryOperationRequest,
        page_index: u64,
        resident: WorkspaceResidentPage,
        initialize_request_digest: [u8; 32],
    ) -> Result<Self, WorkspaceMemoryGatewayError> {
        Self::private_page_request(
            WorkspaceMemoryAction::AcknowledgePrivatePage,
            request,
            page_index,
            resident,
            0,
            initialize_request_digest,
        )
    }

    #[cfg(feature = "boot-handoff")]
    fn private_page_request(
        action: WorkspaceMemoryAction,
        request: MemoryOperationRequest,
        page_index: u64,
        resident: WorkspaceResidentPage,
        payload_bytes: u64,
        payload_digest: [u8; 32],
    ) -> Result<Self, WorkspaceMemoryGatewayError> {
        let mut page = Self {
            owner: ResidentGatewayOwner::SoS,
            action,
            status: WorkspaceMemoryStatus::Request,
            state: None,
            request,
            correlation: [0; 32],
            message: [0; 32],
            resident: Some(resident),
            page_index,
            payload_bytes,
            payload_digest,
        };
        page.validate_fields()?;
        let mut prefix = [0; WORKSPACE_MEMORY_GATEWAY_CANONICAL_BYTES];
        page.encode_fields(&mut prefix);
        let mut hash = blake3::Hasher::new();
        hash.update(WORKSPACE_MEMORY_GATEWAY_DIGEST_DOMAIN);
        hash.update(&prefix);
        let padding = WORKSPACE_MEMORY_GATEWAY_PAGE_BYTES - prefix.len();
        for _ in 0..padding / 64 {
            hash.update(&[0; 64]);
        }
        hash.update(&[0; 64][..padding % 64]);
        page.message = *hash.finalize().as_bytes();
        Ok(page)
    }

    #[cfg(feature = "boot-handoff")]
    pub fn cache_read_request(
        request: MemoryOperationRequest, page_index: u64, resident: WorkspaceResidentPage,
    ) -> Result<Self, WorkspaceMemoryGatewayError> {
        let mut page = Self {
            owner: ResidentGatewayOwner::SoS, action: WorkspaceMemoryAction::Read,
            status: WorkspaceMemoryStatus::Request, state: None, request,
            correlation: [0; 32], message: [0; 32], resident: Some(resident), page_index,
            payload_bytes: 0, payload_digest: [0; 32],
        };
        page.validate_fields()?;
        let mut encoded = [0; WORKSPACE_MEMORY_GATEWAY_CANONICAL_BYTES];
        page.encode_fields(&mut encoded);
        // Hash the canonical prefix and reserved zero tail without another 4KiB page.
        // MESSAGE is still zero here, exactly as in the original full-page digest.
        let mut hash = blake3::Hasher::new();
        hash.update(WORKSPACE_MEMORY_GATEWAY_DIGEST_DOMAIN);
        hash.update(&encoded);
        let padding = WORKSPACE_MEMORY_GATEWAY_PAGE_BYTES - encoded.len();
        for _ in 0..padding / 64 { hash.update(&[0; 64]); }
        hash.update(&[0; 64][..padding % 64]);
        page.message = *hash.finalize().as_bytes();
        Ok(page)
    }

    #[cfg(feature = "boot-handoff")]
    pub fn cache_read_response(
        request: Self, contents: &[u8; WORKSPACE_MEMORY_GATEWAY_PAGE_BYTES],
    ) -> Result<Self, WorkspaceMemoryGatewayError> {
        request.validate_fields()?;
        if request.action != WorkspaceMemoryAction::Read
            || request.owner != ResidentGatewayOwner::SoS || request.message == [0; 32]
        {
            return Err(WorkspaceMemoryGatewayError::InvalidCombination);
        }
        let page = Self {
            owner: ResidentGatewayOwner::HiveBase, status: WorkspaceMemoryStatus::Success,
            state: Some(MemoryOperationState::Sealed), correlation: request.message,
            message: [0; 32], payload_bytes: 4096,
            payload_digest: cache_page_read_digest(contents), ..request
        };
        page.validate_fields()?;
        Ok(page)
    }

    #[cfg(feature = "boot-handoff")]
    fn request_inner(
        action: WorkspaceMemoryAction,
        request: MemoryOperationRequest,
        page_index: u64,
    ) -> Result<Self, WorkspaceMemoryGatewayError> {
        let page = Self {
            owner: ResidentGatewayOwner::SoS,
            action,
            status: WorkspaceMemoryStatus::Request,
            state: None,
            request,
            correlation: [0; 32],
            message: [0; 32],
            resident: None,
            page_index,
            payload_bytes: 0,
            payload_digest: [0; 32],
        };
        page.validate_fields()?;
        let mut bytes = [0u8; WORKSPACE_MEMORY_GATEWAY_PAGE_BYTES];
        page.encode_fields(&mut bytes);
        let mut ready = page;
        ready.message = digest(&bytes);
        Ok(ready)
    }
    #[cfg(feature = "boot-handoff")]
    pub fn response(
        original_request_page: Self,
        status: WorkspaceMemoryStatus,
        state: Option<MemoryOperationState>,
    ) -> Result<Self, WorkspaceMemoryGatewayError> {
        if original_request_page.status != WorkspaceMemoryStatus::Request
            || original_request_page.state.is_some()
            || original_request_page.correlation != [0; 32]
            || original_request_page.message == [0; 32]
        {
            return Err(WorkspaceMemoryGatewayError::InvalidCombination);
        }
        let page = Self {
            owner: ResidentGatewayOwner::HiveBase,
            action: original_request_page.action,
            status,
            state,
            request: original_request_page.request,
            correlation: original_request_page.message,
            message: [0; 32],
            resident: if matches!(original_request_page.action, WorkspaceMemoryAction::Write | WorkspaceMemoryAction::Read
                | WorkspaceMemoryAction::InitializePrivatePage | WorkspaceMemoryAction::AcknowledgePrivatePage) {
                original_request_page.resident
            } else {
                None
            },
            page_index: original_request_page.page_index,
            payload_bytes: original_request_page.payload_bytes,
            payload_digest: original_request_page.payload_digest,
        };
        page.validate_fields()?;
        Ok(page)
    }
    pub const fn owner(self) -> ResidentGatewayOwner {
        self.owner
    }
    pub const fn action(self) -> WorkspaceMemoryAction {
        self.action
    }
    pub const fn status(self) -> WorkspaceMemoryStatus {
        self.status
    }
    pub const fn state(self) -> Option<MemoryOperationState> {
        self.state
    }
    pub const fn request_parts(self) -> MemoryOperationRequest {
        self.request
    }
    pub const fn correlation_digest(self) -> [u8; 32] {
        self.correlation
    }
    pub const fn message_digest(self) -> [u8; 32] {
        self.message
    }
    pub const fn resident(self) -> Option<WorkspaceResidentPage> {
        self.resident
    }
    pub const fn page_index(self) -> u64 {
        self.page_index
    }

    pub const fn payload_bytes(self) -> u64 {
        self.payload_bytes
    }

    pub const fn payload_digest(self) -> [u8; 32] {
        self.payload_digest
    }

    #[cfg(feature = "boot-handoff")]
    pub fn materialized_response(
        original_request_page: Self,
        resident: WorkspaceResidentPage,
        state: MemoryOperationState,
    ) -> Result<Self, WorkspaceMemoryGatewayError> {
        if !matches!(
            original_request_page.action,
            WorkspaceMemoryAction::Materialize
        ) {
            return Err(WorkspaceMemoryGatewayError::InvalidCombination);
        }
        if original_request_page.status != WorkspaceMemoryStatus::Request
            || original_request_page.state.is_some()
            || original_request_page.correlation != [0; 32]
            || original_request_page.message == [0; 32]
        {
            return Err(WorkspaceMemoryGatewayError::InvalidCombination);
        }
        let page = Self {
            owner: ResidentGatewayOwner::HiveBase,
            action: original_request_page.action,
            status: WorkspaceMemoryStatus::Success,
            state: Some(state),
            request: original_request_page.request,
            correlation: original_request_page.message,
            message: [0; 32],
            resident: Some(resident),
            page_index: original_request_page.page_index,
            payload_bytes: 0,
            payload_digest: [0; 32],
        };
        page.validate_fields()?;
        Ok(page)
    }

    #[cfg(feature = "boot-handoff")]
    pub fn encode(
        mut self,
    ) -> Result<[u8; WORKSPACE_MEMORY_GATEWAY_PAGE_BYTES], WorkspaceMemoryGatewayError> {
        self.validate_fields()?;
        let mut bytes = [0u8; WORKSPACE_MEMORY_GATEWAY_PAGE_BYTES];
        self.encode_fields(&mut bytes);
        self.message = digest(&bytes);
        bytes[MESSAGE..MESSAGE + 32].copy_from_slice(&self.message);
        Ok(bytes)
    }
    #[cfg(feature = "boot-handoff")]
    pub fn parse_digest_verified(bytes: &[u8]) -> Result<Self, WorkspaceMemoryGatewayError> {
        if bytes.len() != WORKSPACE_MEMORY_GATEWAY_PAGE_BYTES {
            return Err(WorkspaceMemoryGatewayError::InvalidLength);
        }
        if bytes[..8] != WORKSPACE_MEMORY_GATEWAY_MAGIC {
            return Err(WorkspaceMemoryGatewayError::InvalidMagic);
        }
        if get16(bytes, 8) != WORKSPACE_MEMORY_GATEWAY_VERSION {
            return Err(WorkspaceMemoryGatewayError::InvalidVersion);
        }
        if get16(bytes, 10) != WORKSPACE_MEMORY_GATEWAY_HEADER_BYTES as u16
            || get16(bytes, 12) != WORKSPACE_MEMORY_GATEWAY_BODY_BYTES as u16
            || get16(bytes, 14) != 0
            || bytes[24..32].iter().any(|&b| b != 0)
            || bytes[96..128].iter().any(|&b| b != 0)
            || !matches!(get16(bytes, 18), 9 | 10 | 11 | 12) && bytes[264..304].iter().any(|&b| b != 0)
            || bytes[304..].iter().any(|&b| b != 0)
        {
            return Err(WorkspaceMemoryGatewayError::NonZeroReserved);
        }
        let mut correlation = [0; 32];
        correlation.copy_from_slice(&bytes[CORRELATION..MESSAGE]);
        let mut message = [0; 32];
        message.copy_from_slice(&bytes[MESSAGE..96]);
        let expected = digest(bytes);
        if !constant_time_eq_32(&expected, &message) {
            return Err(WorkspaceMemoryGatewayError::InvalidDigest);
        }
        let page = Self {
            owner: ResidentGatewayOwner::from_raw(get16(bytes, 16))
                .ok_or(WorkspaceMemoryGatewayError::InvalidField)?,
            action: WorkspaceMemoryAction::from_raw(get16(bytes, 18))
                .ok_or(WorkspaceMemoryGatewayError::InvalidField)?,
            status: WorkspaceMemoryStatus::from_raw(get16(bytes, 20))
                .ok_or(WorkspaceMemoryGatewayError::InvalidField)?,
            state: match get16(bytes, 22) {
                0 => None,
                raw => Some(
                    MemoryOperationState::from_raw(raw)
                        .ok_or(WorkspaceMemoryGatewayError::InvalidField)?,
                ),
            },
            request: decode_request(bytes)?,
            correlation,
            message,
            resident: match (
                get64(bytes, GUEST_PHYSICAL_ADDRESS_OFFSET),
                get64(bytes, LEASE_EPOCH),
            ) {
                (0, 0) => None,
                (guest_physical_address, lease_epoch) => Some(WorkspaceResidentPage {
                    guest_physical_address,
                    lease_epoch,
                }),
            },
            page_index: get64(bytes, PAGE_INDEX),
            payload_bytes: get64(bytes, PAYLOAD_BYTES),
            payload_digest: bytes[PAYLOAD_DIGEST..PAYLOAD_DIGEST + 32].try_into().unwrap(),
        };
        if !matches!(
            page.action,
            WorkspaceMemoryAction::Materialize | WorkspaceMemoryAction::Write | WorkspaceMemoryAction::Read
                | WorkspaceMemoryAction::InitializePrivatePage | WorkspaceMemoryAction::AcknowledgePrivatePage
        ) && get64(bytes, PAGE_INDEX) != 0
        {
            return Err(WorkspaceMemoryGatewayError::InvalidField);
        }
        page.validate_fields()?;
        Ok(page)
    }
    fn encode_fields(&self, b: &mut [u8]) {
        b[..8].copy_from_slice(&WORKSPACE_MEMORY_GATEWAY_MAGIC);
        put16(b, 8, WORKSPACE_MEMORY_GATEWAY_VERSION);
        put16(b, 10, WORKSPACE_MEMORY_GATEWAY_HEADER_BYTES as u16);
        put16(b, 12, WORKSPACE_MEMORY_GATEWAY_BODY_BYTES as u16);
        put16(b, 14, 0);
        put16(b, 16, self.owner.raw());
        put16(b, 18, self.action.raw());
        put16(b, 20, self.status.raw());
        put16(b, 22, self.state.map_or(0, MemoryOperationState::raw));
        b[CORRELATION..MESSAGE].copy_from_slice(&self.correlation);
        encode_request(b, &self.request);
        put64(
            b,
            PAGE_INDEX,
            match self.action {
                WorkspaceMemoryAction::Materialize | WorkspaceMemoryAction::Write | WorkspaceMemoryAction::Read
                | WorkspaceMemoryAction::InitializePrivatePage | WorkspaceMemoryAction::AcknowledgePrivatePage => {
                    self.page_index
                }
                _ => 0,
            },
        );
        if let Some(resident) = self.resident {
            put64(
                b,
                GUEST_PHYSICAL_ADDRESS_OFFSET,
                resident.guest_physical_address,
            );
            put64(b, LEASE_EPOCH, resident.lease_epoch);
        }
        put64(b, PAYLOAD_BYTES, self.payload_bytes);
        b[PAYLOAD_DIGEST..PAYLOAD_DIGEST + 32].copy_from_slice(&self.payload_digest);
    }
    fn validate_fields(&self) -> Result<(), WorkspaceMemoryGatewayError> {
        let r = self.request;
        if r.operation_id == 0
            || r.machine_policy_epoch == 0
            || r.boot_generation == 0
            || r.logical_workspace_id == 0
            || r.logical_workspace_generation == 0
            || r.object.generation == 0
            || r.mapping.id == 0
            || r.mapping.epoch == 0
            || r.range.page_count == 0
            || WorkspaceResourceIdentity::from_packed(r.workspace.packed()).is_none()
        {
            return Err(WorkspaceMemoryGatewayError::InvalidField);
        }
        if r.range.base_page > u64::MAX / 4096
            || r.range.page_count > MAX_PAGE.saturating_sub(r.range.base_page)
            || r.range.page_count.checked_mul(4096).is_none()
        {
            return Err(WorkspaceMemoryGatewayError::InvalidField);
        }
        match r.method {
            MemoryMethod::VirtualReserve {
                guard_low_pages,
                guard_high_pages,
            } => {
                let total = r
                    .range
                    .page_count
                    .checked_add(guard_low_pages)
                    .and_then(|v| v.checked_add(guard_high_pages))
                    .ok_or(WorkspaceMemoryGatewayError::InvalidField)?;
                if total > MAX_PAGE {
                    return Err(WorkspaceMemoryGatewayError::InvalidField);
                }
            }
            MemoryMethod::PreserveCommit => {}
            MemoryMethod::Decommit => {}
            MemoryMethod::CacheResident { .. } => {
                if r.range.base_page != 0 {
                    return Err(WorkspaceMemoryGatewayError::InvalidField);
                }
            }
        }
        if matches!(self.action, WorkspaceMemoryAction::Materialize) && !r.method.owns_backing()
            || matches!(self.action, WorkspaceMemoryAction::Release)
                && matches!(r.method, MemoryMethod::Decommit)
            || matches!(self.action, WorkspaceMemoryAction::Seal)
                && !matches!(r.method, MemoryMethod::CacheResident { .. })
        {
            return Err(WorkspaceMemoryGatewayError::InvalidCombination);
        }
        match self.action {
            WorkspaceMemoryAction::InitializePrivatePage | WorkspaceMemoryAction::AcknowledgePrivatePage => {
                if r.method != MemoryMethod::PreserveCommit
                    || self.page_index < r.range.base_page
                    || self.page_index >= r.range.base_page + r.range.page_count
                    || self.resident.is_none() || self.payload_digest == [0; 32]
                    || match self.action {
                        WorkspaceMemoryAction::InitializePrivatePage => !(1..=4096).contains(&self.payload_bytes),
                        _ => self.payload_bytes != 0,
                    }
                { return Err(WorkspaceMemoryGatewayError::InvalidCombination); }
            }
            WorkspaceMemoryAction::Write => {
                if !matches!(r.method, MemoryMethod::CacheResident { .. })
                    || self.page_index >= r.range.page_count
                    || self.resident.is_none()
                    || self.payload_bytes == 0
                    || self.payload_bytes > 4096
                    || self.payload_digest == [0; 32]
                {
                    return Err(WorkspaceMemoryGatewayError::InvalidCombination);
                }
            }
            WorkspaceMemoryAction::Read => {
                let success = self.owner == ResidentGatewayOwner::HiveBase
                    && self.status == WorkspaceMemoryStatus::Success;
                if !matches!(r.method, MemoryMethod::CacheResident { .. })
                    || self.page_index >= r.range.page_count || self.resident.is_none()
                    || if success { self.payload_bytes != 4096 || self.payload_digest == [0; 32] }
                       else { self.payload_bytes != 0 || self.payload_digest != [0; 32] }
                {
                    return Err(WorkspaceMemoryGatewayError::InvalidCombination);
                }
            }
            WorkspaceMemoryAction::Materialize => {
                let end = r
                    .range
                    .base_page
                    .checked_add(r.range.page_count)
                    .ok_or(WorkspaceMemoryGatewayError::InvalidField)?;
                if !r.method.owns_backing()
                    || self.page_index < r.range.base_page
                    || self.page_index >= end
                {
                    return Err(WorkspaceMemoryGatewayError::InvalidCombination);
                }
            }
            _ if self.resident.is_some() || self.page_index != 0 => {
                return Err(WorkspaceMemoryGatewayError::InvalidCombination)
            }
            _ => {}
        }
        if !matches!(self.action, WorkspaceMemoryAction::Write | WorkspaceMemoryAction::Read
                | WorkspaceMemoryAction::InitializePrivatePage | WorkspaceMemoryAction::AcknowledgePrivatePage)
            && (self.payload_bytes != 0 || self.payload_digest != [0; 32])
        {
            return Err(WorkspaceMemoryGatewayError::InvalidCombination);
        }
        if let Some(resident) = self.resident {
            let end = WORKSPACE_MEMORY_RESIDENT_BASE
                .checked_add(WORKSPACE_MEMORY_RESIDENT_BYTES)
                .ok_or(WorkspaceMemoryGatewayError::InvalidField)?;
            if resident.guest_physical_address < WORKSPACE_MEMORY_RESIDENT_BASE
                || resident.guest_physical_address >= end
                || resident.guest_physical_address % 4096 != 0
                || resident.lease_epoch == 0
            {
                return Err(WorkspaceMemoryGatewayError::InvalidField);
            }
        }
        match (
            self.owner,
            self.status,
            self.state,
            self.correlation == [0; 32],
        ) {
            (ResidentGatewayOwner::SoS, WorkspaceMemoryStatus::Request, None, true)
                if self.resident.is_none() || matches!(self.action, WorkspaceMemoryAction::Write | WorkspaceMemoryAction::Read
                | WorkspaceMemoryAction::InitializePrivatePage | WorkspaceMemoryAction::AcknowledgePrivatePage) => {}
            (ResidentGatewayOwner::SoS, _, _, _) => {
                return Err(WorkspaceMemoryGatewayError::InvalidCombination)
            }
            (ResidentGatewayOwner::HiveBase, WorkspaceMemoryStatus::Request, _, _) => {
                return Err(WorkspaceMemoryGatewayError::InvalidCombination)
            }
            (ResidentGatewayOwner::HiveBase, WorkspaceMemoryStatus::Success, None, _) => {
                return Err(WorkspaceMemoryGatewayError::InvalidCombination)
            }
            (ResidentGatewayOwner::HiveBase, WorkspaceMemoryStatus::Success, s, false) => {
                if self.action == WorkspaceMemoryAction::Read
                    && s != Some(MemoryOperationState::Sealed)
                {
                    return Err(WorkspaceMemoryGatewayError::InvalidCombination);
                }
                if s == Some(MemoryOperationState::Sealed)
                    && !matches!(r.method, MemoryMethod::CacheResident { .. })
                {
                    return Err(WorkspaceMemoryGatewayError::InvalidCombination);
                }
                if s == Some(MemoryOperationState::Acknowledged)
                    && self.action != WorkspaceMemoryAction::Acknowledge
                {
                    return Err(WorkspaceMemoryGatewayError::InvalidCombination);
                }
                if self.action == WorkspaceMemoryAction::Acknowledge
                    && s != Some(MemoryOperationState::Acknowledged)
                {
                    return Err(WorkspaceMemoryGatewayError::InvalidCombination);
                }
                if self.action == WorkspaceMemoryAction::Acknowledge {
                    return Ok(());
                }
                if matches!(r.method, MemoryMethod::Decommit) {
                    match (self.action, s) {
                        (
                            WorkspaceMemoryAction::Prepare,
                            Some(
                                MemoryOperationState::Prepared
                                | MemoryOperationState::Committed
                                | MemoryOperationState::Aborted,
                            ),
                        )
                        | (WorkspaceMemoryAction::Commit, Some(MemoryOperationState::Committed))
                        | (WorkspaceMemoryAction::Abort, Some(MemoryOperationState::Aborted))
                        | (
                            WorkspaceMemoryAction::Observe,
                            Some(
                                MemoryOperationState::Prepared
                                | MemoryOperationState::Committed
                                | MemoryOperationState::Aborted,
                            ),
                        ) => {}
                        _ => return Err(WorkspaceMemoryGatewayError::InvalidCombination),
                    }
                } else {
                    match (self.action, s) {
                        (WorkspaceMemoryAction::Commit, Some(MemoryOperationState::Committed))
                        | (WorkspaceMemoryAction::Abort, Some(MemoryOperationState::Aborted))
                        | (
                            WorkspaceMemoryAction::Prepare,
                            Some(
                                MemoryOperationState::Prepared
                                | MemoryOperationState::Committed
                                | MemoryOperationState::Aborted,
                            ),
                        )
                        | (WorkspaceMemoryAction::Observe, _)
                        | (WorkspaceMemoryAction::Release, Some(MemoryOperationState::Released)) => {
                        }
                        (
                            WorkspaceMemoryAction::Prepare
                            | WorkspaceMemoryAction::Commit
                            | WorkspaceMemoryAction::Seal
                            | WorkspaceMemoryAction::Read,
                            Some(MemoryOperationState::Sealed),
                        ) if matches!(r.method, MemoryMethod::CacheResident { .. }) => {}
                        (
                            WorkspaceMemoryAction::Materialize,
                            Some(MemoryOperationState::Committed | MemoryOperationState::Sealed),
                        ) if self.resident.is_some() => {}
                        (WorkspaceMemoryAction::Write | WorkspaceMemoryAction::InitializePrivatePage
                            | WorkspaceMemoryAction::AcknowledgePrivatePage, Some(MemoryOperationState::Committed)) => {}
                        _ => return Err(WorkspaceMemoryGatewayError::InvalidCombination),
                    }
                }
            }
            (ResidentGatewayOwner::HiveBase, _, None, false)
                if self.resident.is_none() || matches!(self.action, WorkspaceMemoryAction::Write | WorkspaceMemoryAction::Read
                | WorkspaceMemoryAction::InitializePrivatePage | WorkspaceMemoryAction::AcknowledgePrivatePage) => {}
            (_, _, _, _) => return Err(WorkspaceMemoryGatewayError::InvalidCombination),
        }
        // CacheResident uses the low guard word solely for its executable ceiling.
        Ok(())
    }
}

fn encode_request(b: &mut [u8], r: &MemoryOperationRequest) {
    let w = [
        r.operation_id,
        r.machine_policy_epoch,
        r.boot_generation,
        r.logical_workspace_id,
        r.logical_workspace_generation as u64,
        r.workspace.packed(),
        ((r.object.generation as u64) << 32) | r.object.slot as u64,
        r.mapping.id,
        r.mapping.epoch,
        r.range.base_page,
        r.range.page_count,
        match r.method {
            MemoryMethod::VirtualReserve {
                guard_low_pages, ..
            } => guard_low_pages,
            MemoryMethod::PreserveCommit | MemoryMethod::Decommit => 0,
            MemoryMethod::CacheResident { execute } => u64::from(execute),
        },
        match r.method {
            MemoryMethod::VirtualReserve {
                guard_high_pages, ..
            } => guard_high_pages,
            MemoryMethod::PreserveCommit
            | MemoryMethod::Decommit
            | MemoryMethod::CacheResident { .. } => 0,
        },
        match r.method {
            MemoryMethod::VirtualReserve { .. } => 1,
            MemoryMethod::PreserveCommit => 2,
            MemoryMethod::Decommit => 3,
            MemoryMethod::CacheResident { .. } => 4,
        },
    ];
    for (i, v) in w.into_iter().enumerate() {
        put64(b, BODY + i * 8, v)
    }
}
fn decode_request(b: &[u8]) -> Result<MemoryOperationRequest, WorkspaceMemoryGatewayError> {
    let m = get64(b, BODY + 13 * 8);
    let logical_generation = get64(b, BODY + 32);
    if logical_generation >> 32 != 0 {
        return Err(WorkspaceMemoryGatewayError::InvalidField);
    }
    let method = match m {
        1 => MemoryMethod::VirtualReserve {
            guard_low_pages: get64(b, BODY + 11 * 8),
            guard_high_pages: get64(b, BODY + 12 * 8),
        },
        2 => {
            if get64(b, BODY + 11 * 8) != 0 || get64(b, BODY + 12 * 8) != 0 {
                return Err(WorkspaceMemoryGatewayError::InvalidField);
            }
            MemoryMethod::PreserveCommit
        }
        3 => {
            if get64(b, BODY + 11 * 8) != 0 || get64(b, BODY + 12 * 8) != 0 {
                return Err(WorkspaceMemoryGatewayError::InvalidField);
            }
            MemoryMethod::Decommit
        }
        4 => {
            let execute = get64(b, BODY + 11 * 8);
            if execute > 1 || get64(b, BODY + 12 * 8) != 0 {
                return Err(WorkspaceMemoryGatewayError::InvalidField);
            }
            MemoryMethod::CacheResident {
                execute: execute != 0,
            }
        }
        _ => return Err(WorkspaceMemoryGatewayError::InvalidField),
    };
    let o = get64(b, BODY + 6 * 8);
    Ok(MemoryOperationRequest {
        operation_id: get64(b, BODY),
        machine_policy_epoch: get64(b, BODY + 8),
        boot_generation: get64(b, BODY + 16),
        logical_workspace_id: get64(b, BODY + 24),
        logical_workspace_generation: logical_generation as u32,
        workspace: WorkspaceResourceIdentity::from_packed(get64(b, BODY + 40))
            .ok_or(WorkspaceMemoryGatewayError::InvalidField)?,
        object: MemoryObjectIdentity {
            slot: o as u32,
            generation: (o >> 32) as u32,
        },
        mapping: MappingIdentity {
            id: get64(b, BODY + 56),
            epoch: get64(b, BODY + 64),
        },
        range: PageRange {
            base_page: get64(b, BODY + 72),
            page_count: get64(b, BODY + 80),
        },
        method,
    })
}
#[cfg(feature = "boot-handoff")]
pub fn cache_page_read_digest(bytes: &[u8; WORKSPACE_MEMORY_GATEWAY_PAGE_BYTES]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(b"ScriptOS Cache Page Read v1\0");
    hash.update(bytes);
    *hash.finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
pub fn cache_page_write_digest(bytes: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(CACHE_PAGE_WRITE_DIGEST_DOMAIN);
    h.update(&(bytes.len() as u64).to_le_bytes());
    h.update(bytes);
    *h.finalize().as_bytes()
}

/// Final initialized private-page bytes, distinct from mutable cache construction.
#[cfg(feature = "boot-handoff")]
pub fn private_page_init_digest(bytes: &[u8]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(b"ScriptOS Private Page Initialize v1\0");
    hash.update(&(bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
    *hash.finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
fn digest(b: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(WORKSPACE_MEMORY_GATEWAY_DIGEST_DOMAIN);
    h.update(&b[..MESSAGE]);
    h.update(&[0; 32]);
    h.update(&b[96..]);
    *h.finalize().as_bytes()
}
fn get16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn get64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
fn put16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes())
}
fn put64(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 8].copy_from_slice(&v.to_le_bytes())
}

#[cfg(all(test, feature = "boot-handoff"))]
mod tests {
    use super::*;

    #[test]
    fn action_remains_one_byte_wire_selector() {
        assert_eq!(core::mem::size_of::<WorkspaceMemoryAction>(), 1);
    }

    fn request(method: MemoryMethod) -> MemoryOperationRequest {
        MemoryOperationRequest {
            operation_id: 7,
            machine_policy_epoch: 11,
            boot_generation: 13,
            logical_workspace_id: 17,
            logical_workspace_generation: 19,
            workspace: WorkspaceResourceIdentity::new(23, 29).unwrap(),
            object: MemoryObjectIdentity {
                slot: 31,
                generation: 37,
            },
            mapping: MappingIdentity { id: 41, epoch: 43 },
            range: PageRange {
                base_page: 1000,
                page_count: 4,
            },
            method,
        }
    }

    fn resigned(
        mut bytes: [u8; WORKSPACE_MEMORY_GATEWAY_PAGE_BYTES],
    ) -> [u8; WORKSPACE_MEMORY_GATEWAY_PAGE_BYTES] {
        bytes[MESSAGE..MESSAGE + 32].fill(0);
        let message = digest(&bytes);
        bytes[MESSAGE..MESSAGE + 32].copy_from_slice(&message);
        bytes
    }

    fn parsed(action: WorkspaceMemoryAction, method: MemoryMethod) -> WorkspaceMemoryPage {
        WorkspaceMemoryPage::parse_digest_verified(
            &WorkspaceMemoryPage::request(action, request(method))
                .unwrap()
                .encode()
                .unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn all_request_actions_and_response_states_round_trip() {
        for action in [
            WorkspaceMemoryAction::Prepare,
            WorkspaceMemoryAction::Commit,
            WorkspaceMemoryAction::Abort,
            WorkspaceMemoryAction::Observe,
            WorkspaceMemoryAction::Release,
            WorkspaceMemoryAction::Acknowledge,
        ] {
            let page = parsed(
                action,
                MemoryMethod::VirtualReserve {
                    guard_low_pages: 2,
                    guard_high_pages: 3,
                },
            );
            assert_eq!(page.action(), action);
            assert_eq!(page.status(), WorkspaceMemoryStatus::Request);
            assert_eq!(page.state(), None);
            let state = match action {
                WorkspaceMemoryAction::Commit => Some(MemoryOperationState::Committed),
                WorkspaceMemoryAction::Abort => Some(MemoryOperationState::Aborted),
                WorkspaceMemoryAction::Release => Some(MemoryOperationState::Released),
                WorkspaceMemoryAction::Acknowledge => Some(MemoryOperationState::Acknowledged),
                _ => Some(MemoryOperationState::Prepared),
            };
            let response =
                WorkspaceMemoryPage::response(page, WorkspaceMemoryStatus::Success, state).unwrap();
            let roundtrip =
                WorkspaceMemoryPage::parse_digest_verified(&response.encode().unwrap()).unwrap();
            assert_eq!(roundtrip.request_parts(), page.request_parts());
            assert_eq!(roundtrip.correlation_digest(), page.message_digest());
            assert_ne!(roundtrip.message_digest(), [0; 32]);
        }
        let preserve = parsed(WorkspaceMemoryAction::Prepare, MemoryMethod::PreserveCommit);
        assert_eq!(
            preserve.request_parts().method,
            MemoryMethod::PreserveCommit
        );
    }

    #[test]
    fn decommit_has_fixed_v9_wire_shape_and_full_request_identity() {
        let page = WorkspaceMemoryPage::request(
            WorkspaceMemoryAction::Prepare,
            request(MemoryMethod::Decommit),
        )
        .unwrap();
        let wire = page.encode().unwrap();
        assert_eq!(
            &wire[..24],
            b"SOSWMG09\x09\0\x80\0\xb0\0\0\0\x02\0\x01\0\0\0\0\0"
        );
        assert_eq!(get64(&wire, BODY), 7);
        assert_eq!(get64(&wire, BODY + 8), 11);
        assert_eq!(get64(&wire, BODY + 16), 13);
        assert_eq!(get64(&wire, BODY + 24), 17);
        assert_eq!(get64(&wire, BODY + 32), 19);
        assert_eq!(get64(&wire, BODY + 40), (29u64 << 32) | 23);
        assert_eq!(get64(&wire, BODY + 48), (37u64 << 32) | 31);
        assert_eq!(get64(&wire, BODY + 56), 41);
        assert_eq!(get64(&wire, BODY + 64), 43);
        assert_eq!(get64(&wire, BODY + 72), 1000);
        assert_eq!(get64(&wire, BODY + 80), 4);
        assert_eq!(get64(&wire, BODY + 88), 0);
        assert_eq!(get64(&wire, BODY + 96), 0);
        assert_eq!(get64(&wire, BODY + 104), 3);
        assert!(wire[272..].iter().all(|&byte| byte == 0));
        let decoded = WorkspaceMemoryPage::parse_digest_verified(&wire).unwrap();
        assert_eq!(decoded.request_parts(), request(MemoryMethod::Decommit));
        let mut bad_guard = wire;
        put64(&mut bad_guard, BODY + 88, 1);
        assert_eq!(
            WorkspaceMemoryPage::parse_digest_verified(&resigned(bad_guard)),
            Err(WorkspaceMemoryGatewayError::InvalidField)
        );
    }

    #[test]
    fn decommit_action_state_matrix_is_closed() {
        let base = parsed(WorkspaceMemoryAction::Prepare, MemoryMethod::Decommit);
        for action in [
            WorkspaceMemoryAction::Prepare,
            WorkspaceMemoryAction::Commit,
            WorkspaceMemoryAction::Abort,
            WorkspaceMemoryAction::Observe,
            WorkspaceMemoryAction::Materialize,
            WorkspaceMemoryAction::Release,
            WorkspaceMemoryAction::Acknowledge,
        ] {
            let allowed = !matches!(
                action,
                WorkspaceMemoryAction::Materialize | WorkspaceMemoryAction::Release
            );
            assert_eq!(
                WorkspaceMemoryPage::request(action, request(MemoryMethod::Decommit)).is_ok(),
                allowed
            );
            let mut wire = [0; WORKSPACE_MEMORY_GATEWAY_PAGE_BYTES];
            WorkspaceMemoryPage { action, ..base }.encode_fields(&mut wire);
            assert_eq!(
                WorkspaceMemoryPage::parse_digest_verified(&resigned(wire)).is_ok(),
                allowed
            );
            for state in [
                None,
                Some(MemoryOperationState::Prepared),
                Some(MemoryOperationState::Committed),
                Some(MemoryOperationState::Aborted),
                Some(MemoryOperationState::Released),
                Some(MemoryOperationState::Acknowledged),
            ] {
                let expected = match action {
                    WorkspaceMemoryAction::Prepare | WorkspaceMemoryAction::Observe => matches!(
                        state,
                        Some(
                            MemoryOperationState::Prepared
                                | MemoryOperationState::Committed
                                | MemoryOperationState::Aborted
                        )
                    ),
                    WorkspaceMemoryAction::Commit => state == Some(MemoryOperationState::Committed),
                    WorkspaceMemoryAction::Abort => state == Some(MemoryOperationState::Aborted),
                    WorkspaceMemoryAction::Materialize
                    | WorkspaceMemoryAction::Release
                    | WorkspaceMemoryAction::Seal
                    | WorkspaceMemoryAction::Write
                    | WorkspaceMemoryAction::Read
                    | WorkspaceMemoryAction::InitializePrivatePage
                    | WorkspaceMemoryAction::AcknowledgePrivatePage => false,
                    WorkspaceMemoryAction::Acknowledge => {
                        state == Some(MemoryOperationState::Acknowledged)
                    }
                };
                let response = WorkspaceMemoryPage {
                    owner: ResidentGatewayOwner::HiveBase,
                    action,
                    status: WorkspaceMemoryStatus::Success,
                    state,
                    correlation: base.message_digest(),
                    ..base
                };
                assert_eq!(response.encode().is_ok(), expected);
                response.encode_fields(&mut wire);
                assert_eq!(
                    WorkspaceMemoryPage::parse_digest_verified(&resigned(wire)).is_ok(),
                    expected,
                    "action={action:?} state={state:?}"
                );
            }
        }
    }

    #[test]
    fn old_v4_magic_is_rejected_after_v5_hard_cut() {
        let mut old = WorkspaceMemoryPage::request(
            WorkspaceMemoryAction::Prepare,
            request(MemoryMethod::PreserveCommit),
        )
        .unwrap()
        .encode()
        .unwrap();
        old[..8].copy_from_slice(b"SOSWMG04");
        assert_eq!(
            WorkspaceMemoryPage::parse_digest_verified(&old),
            Err(WorkspaceMemoryGatewayError::InvalidMagic)
        );
    }

    #[test]
    fn malformed_shape_digest_and_phase_are_rejected() {
        let page = WorkspaceMemoryPage::request(
            WorkspaceMemoryAction::Prepare,
            request(MemoryMethod::PreserveCommit),
        )
        .unwrap();
        assert!(WorkspaceMemoryPage::response(
            page,
            WorkspaceMemoryStatus::Success,
            Some(MemoryOperationState::Prepared)
        )
        .is_ok());
        let commit = WorkspaceMemoryPage::request(
            WorkspaceMemoryAction::Commit,
            request(MemoryMethod::PreserveCommit),
        )
        .unwrap();
        assert!(WorkspaceMemoryPage::response(
            commit,
            WorkspaceMemoryStatus::Success,
            Some(MemoryOperationState::Prepared)
        )
        .is_err());
        let bytes = page.encode().unwrap();
        assert!(WorkspaceMemoryPage::parse_digest_verified(&bytes[..255]).is_err());
        for (offset, value) in [(0, b'X'), (8, 1), (16, 0), (240, 1)] {
            let mut bad = bytes;
            bad[offset] = value;
            let expected = match offset {
                0 => WorkspaceMemoryGatewayError::InvalidMagic,
                8 => WorkspaceMemoryGatewayError::InvalidVersion,
                16 => WorkspaceMemoryGatewayError::InvalidField,
                240 => WorkspaceMemoryGatewayError::InvalidField,
                _ => WorkspaceMemoryGatewayError::NonZeroReserved,
            };
            assert_eq!(
                WorkspaceMemoryPage::parse_digest_verified(&resigned(bad)),
                Err(expected),
                "offset {offset}"
            );
        }
        let mut high = bytes;
        put64(&mut high, BODY + 4 * 8, 1u64 << 40);
        assert_eq!(
            WorkspaceMemoryPage::parse_digest_verified(&resigned(high)),
            Err(WorkspaceMemoryGatewayError::InvalidField)
        );
        assert!(WorkspaceMemoryPage::request(
            WorkspaceMemoryAction::Prepare,
            MemoryOperationRequest {
                range: PageRange {
                    base_page: u64::MAX / 4096,
                    page_count: 2
                },
                ..request(MemoryMethod::PreserveCommit)
            }
        )
        .is_err());
        let mut tampered = bytes;
        tampered[BODY + 72] ^= 1;
        assert_eq!(
            WorkspaceMemoryPage::parse_digest_verified(&tampered),
            Err(WorkspaceMemoryGatewayError::InvalidDigest)
        );
        for offset in 24..32 {
            let mut bad = bytes;
            bad[offset] = 1;
            assert_eq!(
                WorkspaceMemoryPage::parse_digest_verified(&resigned(bad)),
                Err(WorkspaceMemoryGatewayError::NonZeroReserved)
            );
        }
        for offset in 96..128 {
            let mut bad = bytes;
            bad[offset] = 1;
            assert_eq!(
                WorkspaceMemoryPage::parse_digest_verified(&resigned(bad)),
                Err(WorkspaceMemoryGatewayError::NonZeroReserved)
            );
        }
        for offset in 240..WORKSPACE_MEMORY_GATEWAY_PAGE_BYTES {
            let mut bad = bytes;
            bad[offset] = 1;
            assert_eq!(
                WorkspaceMemoryPage::parse_digest_verified(&resigned(bad)),
                Err(if offset < 248 {
                    WorkspaceMemoryGatewayError::InvalidField
                } else if offset < 264 {
                    WorkspaceMemoryGatewayError::InvalidCombination
                } else {
                    WorkspaceMemoryGatewayError::NonZeroReserved
                }),
                "offset {offset}"
            );
        }
    }

    #[test]
    fn materialize_response_carries_only_valid_resident_fact() {
        let request_page = WorkspaceMemoryPage::materialization_request(
            request(MemoryMethod::PreserveCommit),
            1001,
        )
        .unwrap();
        let wire = request_page.encode().unwrap();
        let parsed = WorkspaceMemoryPage::parse_digest_verified(&wire).unwrap();
        assert_eq!(parsed.action(), WorkspaceMemoryAction::Materialize);
        assert_eq!(parsed.page_index(), 1001);
        let resident = WorkspaceResidentPage {
            guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE + 4096,
            lease_epoch: 9,
        };
        let response = WorkspaceMemoryPage::materialized_response(
            parsed,
            resident,
            MemoryOperationState::Committed,
        )
        .unwrap();
        let roundtrip =
            WorkspaceMemoryPage::parse_digest_verified(&response.encode().unwrap()).unwrap();
        assert_eq!(roundtrip.state(), Some(MemoryOperationState::Committed));
        assert_eq!(roundtrip.resident(), Some(resident));
        let bad_error = WorkspaceMemoryPage {
            owner: ResidentGatewayOwner::HiveBase,
            action: parsed.action(),
            status: WorkspaceMemoryStatus::ResourceExhausted,
            state: None,
            request: parsed.request_parts(),
            correlation: parsed.message_digest(),
            message: [0; 32],
            resident: Some(resident),
            page_index: parsed.page_index(),
            payload_bytes: 0,
            payload_digest: [0; 32],
        };
        let mut bad_wire = [0u8; WORKSPACE_MEMORY_GATEWAY_PAGE_BYTES];
        bad_error.encode_fields(&mut bad_wire);
        assert_eq!(
            WorkspaceMemoryPage::parse_digest_verified(&resigned(bad_wire)),
            Err(WorkspaceMemoryGatewayError::InvalidCombination)
        );
        assert!(WorkspaceMemoryPage::response(
            parsed,
            WorkspaceMemoryStatus::Success,
            Some(MemoryOperationState::Committed),
        )
        .is_err());
        for resident in [
            WorkspaceResidentPage {
                guest_physical_address: 0,
                lease_epoch: 1,
            },
            WorkspaceResidentPage {
                guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE + 1,
                lease_epoch: 1,
            },
            WorkspaceResidentPage {
                guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE
                    + WORKSPACE_MEMORY_RESIDENT_BYTES,
                lease_epoch: 1,
            },
            WorkspaceResidentPage {
                guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE,
                lease_epoch: 0,
            },
        ] {
            assert!(WorkspaceMemoryPage::materialized_response(
                parsed,
                resident,
                MemoryOperationState::Committed
            )
            .is_err());
        }
        let outside = WorkspaceMemoryPage::materialization_request(
            request(MemoryMethod::VirtualReserve {
                guard_low_pages: 0,
                guard_high_pages: 0,
            }),
            1000,
        );
        assert!(outside.is_err());
    }

    #[test]
    fn release_and_observe_use_released_state_but_prepare_rejects_replay() {
        assert!(WorkspaceMemoryPage::request(
            WorkspaceMemoryAction::Release,
            request(MemoryMethod::PreserveCommit),
        )
        .is_ok());
        let release = parsed(
            WorkspaceMemoryAction::Release,
            MemoryMethod::VirtualReserve {
                guard_low_pages: 0,
                guard_high_pages: 0,
            },
        );
        let released = WorkspaceMemoryPage::response(
            release,
            WorkspaceMemoryStatus::Success,
            Some(MemoryOperationState::Released),
        )
        .unwrap();
        let roundtrip =
            WorkspaceMemoryPage::parse_digest_verified(&released.encode().unwrap()).unwrap();
        assert_eq!(roundtrip.action(), WorkspaceMemoryAction::Release);
        assert_eq!(roundtrip.state(), Some(MemoryOperationState::Released));

        let observe = parsed(WorkspaceMemoryAction::Observe, MemoryMethod::PreserveCommit);
        assert!(WorkspaceMemoryPage::response(
            observe,
            WorkspaceMemoryStatus::Success,
            Some(MemoryOperationState::Released),
        )
        .is_ok());

        let prepare = parsed(WorkspaceMemoryAction::Prepare, MemoryMethod::PreserveCommit);
        assert!(WorkspaceMemoryPage::response(
            prepare,
            WorkspaceMemoryStatus::Success,
            Some(MemoryOperationState::Released),
        )
        .is_err());
        let ack = parsed(WorkspaceMemoryAction::Acknowledge, MemoryMethod::Decommit);
        let acknowledged = WorkspaceMemoryPage::response(
            ack,
            WorkspaceMemoryStatus::Success,
            Some(MemoryOperationState::Acknowledged),
        )
        .unwrap();
        assert_eq!(
            WorkspaceMemoryPage::parse_digest_verified(&acknowledged.encode().unwrap())
                .unwrap()
                .state(),
            Some(MemoryOperationState::Acknowledged)
        );
        for method in [
            MemoryMethod::VirtualReserve {
                guard_low_pages: 0,
                guard_high_pages: 0,
            },
            MemoryMethod::PreserveCommit,
        ] {
            assert!(WorkspaceMemoryPage::response(
                parsed(WorkspaceMemoryAction::Acknowledge, method),
                WorkspaceMemoryStatus::Success,
                Some(MemoryOperationState::Acknowledged),
            )
            .is_ok());
        }
        let observe_ack = WorkspaceMemoryPage {
            action: WorkspaceMemoryAction::Observe,
            ..acknowledged
        };
        assert!(observe_ack.encode().is_err());
        let malformed = WorkspaceMemoryPage {
            page_index: 1,
            ..release
        };
        assert_eq!(
            malformed.encode(),
            Err(WorkspaceMemoryGatewayError::InvalidCombination)
        );
    }

    #[test]
    fn direct_request_response_and_full_request_identity_detect_drift() {
        let original = WorkspaceMemoryPage::request(
            WorkspaceMemoryAction::Observe,
            request(MemoryMethod::PreserveCommit),
        )
        .unwrap();
        let direct = WorkspaceMemoryPage::response(
            original,
            WorkspaceMemoryStatus::Success,
            Some(MemoryOperationState::Committed),
        )
        .unwrap();
        assert!(WorkspaceMemoryPage::parse_digest_verified(&direct.encode().unwrap()).is_ok());
        let sent = WorkspaceMemoryPage::parse_digest_verified(&original.encode().unwrap()).unwrap();
        let response = WorkspaceMemoryPage::response(
            sent,
            WorkspaceMemoryStatus::Success,
            Some(MemoryOperationState::Committed),
        )
        .unwrap();
        let mut drifted = response;
        drifted.request.range.base_page += 1;
        let wire = drifted.encode().unwrap();
        let received = WorkspaceMemoryPage::parse_digest_verified(&wire).unwrap();
        assert_ne!(received.request_parts(), sent.request_parts());
        assert_eq!(received.correlation_digest(), sent.message_digest());
    }

    #[test]
    fn owner_status_state_action_matrix_is_closed() {
        let base = request(MemoryMethod::VirtualReserve {
            guard_low_pages: 1,
            guard_high_pages: 1,
        });
        let actions = [
            WorkspaceMemoryAction::Prepare,
            WorkspaceMemoryAction::Commit,
            WorkspaceMemoryAction::Abort,
            WorkspaceMemoryAction::Observe,
            WorkspaceMemoryAction::Release,
            WorkspaceMemoryAction::Acknowledge,
        ];
        let statuses = [
            WorkspaceMemoryStatus::Request,
            WorkspaceMemoryStatus::Success,
            WorkspaceMemoryStatus::InvalidRequest,
            WorkspaceMemoryStatus::Stale,
            WorkspaceMemoryStatus::WrongState,
            WorkspaceMemoryStatus::Conflict,
            WorkspaceMemoryStatus::ResourceExhausted,
            WorkspaceMemoryStatus::Failed,
        ];
        let states = [
            None,
            Some(MemoryOperationState::Prepared),
            Some(MemoryOperationState::Committed),
            Some(MemoryOperationState::Aborted),
            Some(MemoryOperationState::Released),
            Some(MemoryOperationState::Acknowledged),
        ];
        let mut accepted = 0;
        for owner in [ResidentGatewayOwner::SoS, ResidentGatewayOwner::HiveBase] {
            for action in actions {
                for status in statuses {
                    for state in states {
                        let page = WorkspaceMemoryPage {
                            owner,
                            action,
                            status,
                            state,
                            request: base,
                            correlation: if owner == ResidentGatewayOwner::SoS {
                                [0; 32]
                            } else {
                                [1; 32]
                            },
                            message: [0; 32],
                            resident: None,
                            page_index: 0,
                            payload_bytes: 0,
                            payload_digest: [0; 32],
                        };
                        let mut wire = [0u8; WORKSPACE_MEMORY_GATEWAY_PAGE_BYTES];
                        page.encode_fields(&mut wire);
                        let result = WorkspaceMemoryPage::parse_digest_verified(&resigned(wire));
                        let expected = if owner == ResidentGatewayOwner::SoS {
                            status == WorkspaceMemoryStatus::Request && state.is_none()
                        } else if status == WorkspaceMemoryStatus::Request {
                            false
                        } else if status != WorkspaceMemoryStatus::Success {
                            state.is_none()
                        } else {
                            match action {
                                WorkspaceMemoryAction::Commit => {
                                    state == Some(MemoryOperationState::Committed)
                                }
                                WorkspaceMemoryAction::Abort => {
                                    state == Some(MemoryOperationState::Aborted)
                                }
                                WorkspaceMemoryAction::Prepare => matches!(
                                    state,
                                    Some(
                                        MemoryOperationState::Prepared
                                            | MemoryOperationState::Committed
                                            | MemoryOperationState::Aborted
                                    )
                                ),
                                WorkspaceMemoryAction::Observe => {
                                    state.is_some()
                                        && state != Some(MemoryOperationState::Acknowledged)
                                }
                                WorkspaceMemoryAction::Materialize
                                | WorkspaceMemoryAction::Seal
                                | WorkspaceMemoryAction::Write
                                | WorkspaceMemoryAction::Read
                                | WorkspaceMemoryAction::InitializePrivatePage
                                | WorkspaceMemoryAction::AcknowledgePrivatePage => false,
                                WorkspaceMemoryAction::Release => {
                                    state == Some(MemoryOperationState::Released)
                                }
                                WorkspaceMemoryAction::Acknowledge => {
                                    state == Some(MemoryOperationState::Acknowledged)
                                }
                            }
                        };
                        assert_eq!(
                            result.is_ok(),
                            expected,
                            "owner={owner:?} action={action:?} status={status:?} state={state:?}"
                        );
                        if expected {
                            accepted += 1;
                        }
                    }
                }
            }
        }
        // 6 request shapes + 36 error replies + 11 canonical success replies.
        assert_eq!(accepted, 53);
    }
    #[test]
    fn cache_read_v9_binds_sealed_full_page_and_has_no_request_or_error_payload() {
        let cache = MemoryOperationRequest { range: PageRange { base_page: 0, page_count: 2 },
            ..request(MemoryMethod::CacheResident { execute: false }) };
        let backing = WorkspaceResidentPage { guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE,
            lease_epoch: 7 };
        let read = WorkspaceMemoryPage::cache_read_request(cache, 1, backing).unwrap();
        let wire = read.encode().unwrap();
        assert_eq!(&wire[..8], b"SOSWMG09");
        assert_eq!(get16(&wire, 8), 9);
        assert_eq!(get16(&wire, 18), 10);
        assert_eq!(WorkspaceMemoryPage::parse_digest_verified(&wire), Ok(read));
        assert_eq!((read.payload_bytes(), read.payload_digest()), (0, [0; 32]));
        let bytes = [0x91; 4096];
        let reply = WorkspaceMemoryPage::cache_read_response(read, &bytes).unwrap();
        let reply = WorkspaceMemoryPage::parse_digest_verified(&reply.encode().unwrap()).unwrap();
        assert_eq!(reply.request_parts(), cache);
        assert_eq!(reply.resident(), Some(backing));
        assert_eq!(reply.page_index(), 1);
        assert_eq!(reply.correlation_digest(), read.message_digest());
        assert_eq!(reply.state(), Some(MemoryOperationState::Sealed));
        assert_eq!(reply.payload_bytes(), 4096);
        let mut digest = blake3::Hasher::new();
        digest.update(b"ScriptOS Cache Page Read v1\0");
        digest.update(&bytes);
        assert_eq!(reply.payload_digest(), *digest.finalize().as_bytes());
        assert_ne!(reply.payload_digest(), cache_page_write_digest(&bytes));
        for status in [WorkspaceMemoryStatus::InvalidRequest, WorkspaceMemoryStatus::Stale,
            WorkspaceMemoryStatus::WrongState, WorkspaceMemoryStatus::Conflict,
            WorkspaceMemoryStatus::ResourceExhausted, WorkspaceMemoryStatus::Failed] {
            let failure = WorkspaceMemoryPage::response(read, status, None).unwrap();
            let failure = WorkspaceMemoryPage::parse_digest_verified(&failure.encode().unwrap()).unwrap();
            assert_eq!(failure.resident(), Some(backing));
            assert_eq!(failure.request_parts(), cache);
            assert_eq!((failure.payload_bytes(), failure.payload_digest()), (0, [0; 32]));
        }
        assert!(WorkspaceMemoryPage::cache_read_request(cache, 2, backing).is_err());
        assert!(WorkspaceMemoryPage::cache_read_request(request(MemoryMethod::PreserveCommit), 0, backing).is_err());
        for case in 0..12 {
            let mut bad = if case < 5 { read } else { reply };
            match case {
                0 => bad.payload_bytes = 1,
                1 => bad.payload_digest = [1; 32],
                2 => bad.resident = None,
                3 => bad.resident.as_mut().unwrap().lease_epoch = 0,
                4 => bad.resident.as_mut().unwrap().guest_physical_address += 1,
                5 => bad.payload_bytes = 4095,
                6 => bad.payload_bytes = 4097,
                7 => bad.payload_digest = [0; 32],
                8 => bad.state = Some(MemoryOperationState::Committed),
                9 => bad.status = WorkspaceMemoryStatus::WrongState,
                10 => bad.correlation = [0; 32],
                11 => bad.owner = ResidentGatewayOwner::SoS,
                _ => unreachable!(),
            }
            let mut wire = [0; WORKSPACE_MEMORY_GATEWAY_PAGE_BYTES];
            bad.encode_fields(&mut wire);
            assert!(WorkspaceMemoryPage::parse_digest_verified(&resigned(wire)).is_err(), "case {case}");
        }
        let mut old = wire;
        old[..8].copy_from_slice(b"SOSWMG07");
        put16(&mut old, 8, 7);
        assert!(WorkspaceMemoryPage::parse_digest_verified(&resigned(old)).is_err());
    }

    #[test]
    fn cache_write_v9_binds_exact_page_lease_length_digest_and_reply() {
        let cache = MemoryOperationRequest {
            range: PageRange {
                base_page: 0,
                page_count: 2,
            },
            ..request(MemoryMethod::CacheResident { execute: false })
        };
        let backing = WorkspaceResidentPage {
            guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE,
            lease_epoch: 7,
        };
        let bytes = [0x91; 137];
        let write = WorkspaceMemoryPage::cache_write_request(cache, 1, backing, &bytes).unwrap();
        assert_eq!(
            WorkspaceMemoryPage::parse_digest_verified(&write.encode().unwrap()),
            Ok(write)
        );
        assert_eq!(write.payload_bytes(), 137);
        assert_eq!(write.payload_digest(), cache_page_write_digest(&bytes));
        let reply = WorkspaceMemoryPage::response(
            write,
            WorkspaceMemoryStatus::Success,
            Some(MemoryOperationState::Committed),
        )
        .unwrap();
        let reply = WorkspaceMemoryPage::parse_digest_verified(&reply.encode().unwrap()).unwrap();
        assert_eq!(reply.correlation_digest(), write.message_digest());
        assert_eq!(reply.resident(), Some(backing));
        assert_eq!(reply.payload_digest(), write.payload_digest());
        assert!(WorkspaceMemoryPage::response(
            write,
            WorkspaceMemoryStatus::Success,
            Some(MemoryOperationState::Sealed)
        )
        .is_err());
        assert!(WorkspaceMemoryPage::cache_write_request(cache, 2, backing, &bytes).is_err());
        assert!(WorkspaceMemoryPage::cache_write_request(cache, 0, backing, &[]).is_err());
        assert!(WorkspaceMemoryPage::cache_write_request(cache, 0, backing, &[0; 4097]).is_err());
        assert!(WorkspaceMemoryPage::cache_write_request(
            request(MemoryMethod::PreserveCommit),
            0,
            backing,
            &bytes
        )
        .is_err());
        let mut bad = write.encode().unwrap();
        bad[304] = 1;
        assert_eq!(
            WorkspaceMemoryPage::parse_digest_verified(&resigned(bad)),
            Err(WorkspaceMemoryGatewayError::NonZeroReserved)
        );
    }

    #[test]
    fn cache_residency_v9_binds_execute_and_sealed_replay() {
        for execute in [false, true] {
            let cache = MemoryOperationRequest {
                range: PageRange {
                    base_page: 0,
                    page_count: 3,
                },
                ..request(MemoryMethod::CacheResident { execute })
            };
            let seal = WorkspaceMemoryPage::request(WorkspaceMemoryAction::Seal, cache).unwrap();
            let wire = seal.encode().unwrap();
            assert_eq!(&wire[..8], b"SOSWMG09");
            assert_eq!(get16(&wire, 8), 9);
            assert_eq!(get16(&wire, 18), 8);
            assert_eq!(get64(&wire, BODY + 13 * 8), 4);
            assert_eq!(get64(&wire, BODY + 11 * 8), u64::from(execute));
            assert_eq!(get64(&wire, BODY + 12 * 8), 0);
            let parsed = WorkspaceMemoryPage::parse_digest_verified(&wire).unwrap();
            assert_eq!(parsed.request_parts(), cache);
            let sealed = WorkspaceMemoryPage::response(
                parsed,
                WorkspaceMemoryStatus::Success,
                Some(MemoryOperationState::Sealed),
            )
            .unwrap();
            assert_eq!(
                WorkspaceMemoryPage::parse_digest_verified(&sealed.encode().unwrap())
                    .unwrap()
                    .state(),
                Some(MemoryOperationState::Sealed)
            );
            let materialize = WorkspaceMemoryPage::materialization_request(cache, 2).unwrap();
            let resident = WorkspaceResidentPage {
                guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE,
                lease_epoch: 1,
            };
            let replay = WorkspaceMemoryPage::materialized_response(
                materialize,
                resident,
                MemoryOperationState::Sealed,
            )
            .unwrap();
            assert_eq!(
                WorkspaceMemoryPage::parse_digest_verified(&replay.encode().unwrap())
                    .unwrap()
                    .resident(),
                Some(resident)
            );
            let release =
                WorkspaceMemoryPage::request(WorkspaceMemoryAction::Release, cache).unwrap();
            assert!(WorkspaceMemoryPage::response(
                release,
                WorkspaceMemoryStatus::Success,
                Some(MemoryOperationState::Sealed)
            )
            .is_err());
            for (offset, value) in [(BODY + 11 * 8, 2), (BODY + 12 * 8, 1)] {
                let mut bad = wire;
                put64(&mut bad, offset, value);
                assert_eq!(
                    WorkspaceMemoryPage::parse_digest_verified(&resigned(bad)),
                    Err(WorkspaceMemoryGatewayError::InvalidField)
                );
            }
            let mut old = wire;
            old[..8].copy_from_slice(b"SOSWMG05");
            put16(&mut old, 8, 5);
            assert!(WorkspaceMemoryPage::parse_digest_verified(&resigned(old)).is_err());
            assert!(WorkspaceMemoryPage::request(
                WorkspaceMemoryAction::Seal,
                MemoryOperationRequest {
                    range: PageRange {
                        base_page: 1,
                        page_count: 3
                    },
                    ..cache
                }
            )
            .is_err());
        }
        for method in [
            MemoryMethod::PreserveCommit,
            MemoryMethod::Decommit,
            MemoryMethod::VirtualReserve {
                guard_low_pages: 0,
                guard_high_pages: 0,
            },
        ] {
            assert!(
                WorkspaceMemoryPage::request(WorkspaceMemoryAction::Seal, request(method)).is_err()
            );
            let observe =
                WorkspaceMemoryPage::request(WorkspaceMemoryAction::Observe, request(method))
                    .unwrap();
            assert!(WorkspaceMemoryPage::response(
                observe,
                WorkspaceMemoryStatus::Success,
                Some(MemoryOperationState::Sealed)
            )
            .is_err());
        }
    }
    #[test]
    fn private_page_v9_binds_absolute_page_lease_bytes_and_ack_nonce() {
        let req = request(MemoryMethod::PreserveCommit);
        let resident = WorkspaceResidentPage {
            guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE,
            lease_epoch: 9,
        };
        let init =
            WorkspaceMemoryPage::initialize_private_page_request(req, 1000, resident, &[0x6a; 137])
                .unwrap();
        assert_eq!(init.action().raw(), 11);
        let wire = init.encode().unwrap();
        assert_eq!(&wire[..8], b"SOSWMG09");
        assert_eq!(get16(&wire, 8), 9);
        let parsed = WorkspaceMemoryPage::parse_digest_verified(&wire).unwrap();
        assert_eq!(parsed, init);
        assert_eq!(
            parsed.payload_digest(),
            private_page_init_digest(&[0x6a; 137])
        );
        let ack = WorkspaceMemoryPage::acknowledge_private_page_request(
            req,
            1000,
            resident,
            init.message_digest(),
        )
        .unwrap();
        assert_eq!(ack.action().raw(), 12);
        assert_eq!(ack.payload_bytes(), 0);
        assert_eq!(ack.payload_digest(), init.message_digest());
        assert_ne!(ack.message_digest(), init.message_digest());
        for request in [init, ack] {
            let response = WorkspaceMemoryPage::response(
                request,
                WorkspaceMemoryStatus::Success,
                Some(MemoryOperationState::Committed),
            )
            .unwrap();
            let reply =
                WorkspaceMemoryPage::parse_digest_verified(&response.encode().unwrap()).unwrap();
            assert_eq!(reply.correlation_digest(), request.message_digest());
            assert_eq!(reply.resident(), Some(resident));
            assert_eq!(reply.payload_digest(), request.payload_digest());
            for state in [
                MemoryOperationState::Prepared,
                MemoryOperationState::Sealed,
                MemoryOperationState::Released,
                MemoryOperationState::Acknowledged,
            ] {
                assert!(WorkspaceMemoryPage::response(
                    request,
                    WorkspaceMemoryStatus::Success,
                    Some(state)
                )
                .is_err());
            }
            assert!(
                WorkspaceMemoryPage::response(request, WorkspaceMemoryStatus::Stale, None).is_ok()
            );
        }
    }

    #[test]
    fn private_page_v9_rejects_cache_generic_shapes_and_out_of_range_initialization() {
        let req = request(MemoryMethod::PreserveCommit);
        let resident = WorkspaceResidentPage {
            guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE,
            lease_epoch: 9,
        };
        for index in [0, 999, 1004] {
            assert!(WorkspaceMemoryPage::initialize_private_page_request(
                req,
                index,
                resident,
                &[1]
            )
            .is_err());
        }
        for bytes in [&[][..], &[0; 4097][..]] {
            assert!(WorkspaceMemoryPage::initialize_private_page_request(
                req, 1000, resident, bytes
            )
            .is_err());
        }
        for method in [
            MemoryMethod::CacheResident { execute: false },
            MemoryMethod::Decommit,
            MemoryMethod::VirtualReserve {
                guard_low_pages: 0,
                guard_high_pages: 0,
            },
        ] {
            let request = MemoryOperationRequest {
                method,
                range: PageRange {
                    base_page: 0,
                    page_count: 4,
                },
                ..req
            };
            assert!(WorkspaceMemoryPage::initialize_private_page_request(
                request,
                0,
                resident,
                &[1]
            )
            .is_err());
            assert!(WorkspaceMemoryPage::acknowledge_private_page_request(
                request, 0, resident, [1; 32]
            )
            .is_err());
        }
        for action in [
            WorkspaceMemoryAction::InitializePrivatePage,
            WorkspaceMemoryAction::AcknowledgePrivatePage,
        ] {
            assert!(WorkspaceMemoryPage::request(action, req).is_err());
        }
        assert!(WorkspaceMemoryPage::acknowledge_private_page_request(
            req, 1000, resident, [0; 32]
        )
        .is_err());
        assert!(WorkspaceMemoryPage::cache_write_request(req, 1000, resident, &[1]).is_err());
    }

    #[test]
    fn workspace_memory_v9_rejects_v8_magic_version_and_digest_domain() {
        let page = parsed(WorkspaceMemoryAction::Prepare, MemoryMethod::PreserveCommit);
        let wire = page.encode().unwrap();
        let mut old = wire;
        old[..8].copy_from_slice(b"SOSWMG08");
        assert_eq!(
            WorkspaceMemoryPage::parse_digest_verified(&old),
            Err(WorkspaceMemoryGatewayError::InvalidMagic)
        );
        old = wire;
        put16(&mut old, 8, 8);
        assert_eq!(
            WorkspaceMemoryPage::parse_digest_verified(&old),
            Err(WorkspaceMemoryGatewayError::InvalidVersion)
        );
        old = wire;
        let mut hash = blake3::Hasher::new();
        hash.update(b"ScriptOS WorkspaceMemoryGatewayPage v8\0");
        hash.update(&old[..MESSAGE]);
        hash.update(&[0; 32]);
        hash.update(&old[96..]);
        old[MESSAGE..96].copy_from_slice(hash.finalize().as_bytes());
        assert_eq!(
            WorkspaceMemoryPage::parse_digest_verified(&old),
            Err(WorkspaceMemoryGatewayError::InvalidDigest)
        );
    }

}
