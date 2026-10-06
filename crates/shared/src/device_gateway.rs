//! HiveBase physical-device authority 与 VS kernel 之间的唯一语义契约。
//!
//! 本模块只定义跨层事实，不实现设备策略、handle table 或页表。这里的 grant 只有在
//! VS→HS 私有 gateway 的已认证调用上下文中才是权威事实；能够构造同值 Rust 结构并不
//! 等价于持有 lease，kernel 不得开放从 VU bytes 直接导入本结构的路径。

pub const DEVICE_PAGE_BYTES: u64 = 4096;
pub const DEVICE_WINDOW_LIMIT: usize = 4;
/// Native DeviceHandle contract selected by machine policy for an exact driver root.
///
/// These constants describe signed intent only. They do not let a VU select a physical device,
/// mint a lease or bypass the kernel/HiveBase activation transaction.
pub const DEVICE_INTERFACE_REVISION: u32 = 1;
pub const DEVICE_INTERFACE_ID: [u64; 2] = [
    u64::from_le_bytes(*b"SOSDEV1\0"),
    u64::from_le_bytes(*b"CORE\0\0\0\0"),
];
pub const DEVICE_RIGHT_MAP_MMIO: u64 = 1 << 0;
pub const DEVICE_RIGHT_BIND_DMA: u64 = 1 << 1;
pub const DEVICE_RIGHT_CONTROL: u64 = 1 << 2;
pub const DEVICE_KNOWN_RIGHTS: u64 =
    DEVICE_RIGHT_MAP_MMIO | DEVICE_RIGHT_BIND_DMA | DEVICE_RIGHT_CONTROL;
/// ScriptOS 私有 VS-kernel→HiveBase extension；它不属于 Native ABI/SBI 公共接口。
pub const DEVICE_GATEWAY_EXTENSION: u64 = 0x5344_5631; // "SDV1"
pub const DMA_CONTROL_PAGE_BYTES: usize = 4096;
pub const DMA_CONTROL_HEADER_BYTES: usize = 128;
pub const DMA_CONTROL_RECORD_BYTES: usize = 16;
pub const DMA_CONTROL_RECORD_LIMIT: usize = 16;
const DMA_CONTROL_MAGIC: [u8; 8] = *b"SOSDMAC1";
const DMA_CONTROL_REVISION: u32 = 1;

#[repr(u64)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceGatewayFunction {
    PrepareLease = 0,
    CommitLease = 1,
    AbortLease = 2,
    ReadLiveGrant = 3,
    ReadWindow = 4,
    BeginRevoke = 5,
    /// Resolve one machine-policy resource digest against the already Frozen D121 inventory.
    /// This is a read-only kernel→HiveBase query, not lease authority.
    ResolveResource = 6,
    /// Reserve one exact G-stage MMIO aperture without publishing a valid leaf.
    PrepareMmio = 7,
    /// Publish the already prepared aperture and complete its exact shootdown.
    CommitMmio = 8,
    /// Cancel one still-unpublished aperture reservation.
    AbortMmio = 9,
    /// Revoke the G-stage leaves for one live aperture and return an exact receipt.
    UnmapMmio = 10,
    /// Consume the exact unmap receipt after the VS mapping has already detached.
    ReleaseMmio = 11,
    PrepareDmaBacking = 12,
    CommitDmaBacking = 13,
    AbortDmaBacking = 14,
    UnpinDmaBacking = 15,
    ReleaseDmaBacking = 16,
    PrepareDmaBinding = 17,
    CommitDmaBinding = 18,
    AbortDmaBinding = 19,
    UnmapDmaBinding = 20,
    ReleaseDmaBinding = 21,
    ReadInterruptClaim = 22,
    CompleteInterruptClaim = 23,
    StopAndReleaseDevice = 24,
    QuiesceDevice = 25,
}

impl DeviceGatewayFunction {
    pub const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::PrepareLease),
            1 => Some(Self::CommitLease),
            2 => Some(Self::AbortLease),
            3 => Some(Self::ReadLiveGrant),
            4 => Some(Self::ReadWindow),
            5 => Some(Self::BeginRevoke),
            6 => Some(Self::ResolveResource),
            7 => Some(Self::PrepareMmio),
            8 => Some(Self::CommitMmio),
            9 => Some(Self::AbortMmio),
            10 => Some(Self::UnmapMmio),
            11 => Some(Self::ReleaseMmio),
            12 => Some(Self::PrepareDmaBacking),
            13 => Some(Self::CommitDmaBacking),
            14 => Some(Self::AbortDmaBacking),
            15 => Some(Self::UnpinDmaBacking),
            16 => Some(Self::ReleaseDmaBacking),
            17 => Some(Self::PrepareDmaBinding),
            18 => Some(Self::CommitDmaBinding),
            19 => Some(Self::AbortDmaBinding),
            20 => Some(Self::UnmapDmaBinding),
            21 => Some(Self::ReleaseDmaBinding),
            22 => Some(Self::ReadInterruptClaim),
            23 => Some(Self::CompleteInterruptClaim),
            24 => Some(Self::StopAndReleaseDevice),
            25 => Some(Self::QuiesceDevice),
            _ => None,
        }
    }
}

#[repr(u64)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceGatewayStatus {
    Success = 0,
    InvalidRequest = 1,
    Stale = 2,
    Busy = 3,
    Exhausted = 4,
    WrongState = 5,
    /// Exact retry proved that the named operation owns a terminal abort tombstone and no
    /// cross-layer resource remains live. This is stronger than a generic stale-operation error.
    TerminalAborted = 6,
    /// The exact Revoking lease remains retained because hardware reset/queue/interrupt
    /// readback has not established quiescence. Only QuiesceDevice/StopAndReleaseDevice may
    /// return this status, with a zero payload; it does not grant stop or resource release.
    ResetPending = 7,
}

impl DeviceGatewayStatus {
    pub const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            0 => Some(Self::Success),
            1 => Some(Self::InvalidRequest),
            2 => Some(Self::Stale),
            3 => Some(Self::Busy),
            4 => Some(Self::Exhausted),
            5 => Some(Self::WrongState),
            6 => Some(Self::TerminalAborted),
            7 => Some(Self::ResetPending),
            _ => None,
        }
    }
}

/// Phase of the single generation-local DMA backing control page. It is a transport snapshot,
/// not the authoritative HiveBase backing-ledger state.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaBackingControlPhase {
    Request = 1,
    Prepared = 2,
    Committed = 3,
    TerminalAborted = 4,
}

impl DmaBackingControlPhase {
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            1 => Some(Self::Request),
            2 => Some(Self::Prepared),
            3 => Some(Self::Committed),
            4 => Some(Self::TerminalAborted),
            _ => None,
        }
    }
}

/// One page in a private backing-pin request. The guest-physical address is resolved again by
/// HiveBase in the exact workspace G-stage authority; no host-physical address is represented.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaBackingControlRecord {
    gpa: u64,
    backing_operation: u64,
}

impl DmaBackingControlRecord {
    const EMPTY: Self = Self {
        gpa: 0,
        backing_operation: 0,
    };

    pub const fn new(gpa: u64, backing_operation: u64) -> Option<Self> {
        if !gpa.is_multiple_of(DEVICE_PAGE_BYTES)
            || gpa.checked_add(DEVICE_PAGE_BYTES).is_none()
            || backing_operation == 0
        {
            None
        } else {
            Some(Self {
                gpa,
                backing_operation,
            })
        }
    }

    pub const fn gpa(self) -> u64 {
        self.gpa
    }

    pub const fn backing_operation(self) -> u64 {
        self.backing_operation
    }
}

/// Authority-free canonical view of the one private DMA control page. The enclosing owner
/// supplies exclusivity, release/acquire fences and authenticity; this type only rejects
/// non-canonical bytes and preserves exact retry identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaBackingControlBlock {
    phase: DmaBackingControlPhase,
    workspace: WorkspaceResourceIdentity,
    operation: DeviceGatewayOperationId,
    page_set_digest: [u8; 32],
    kind: PinnedDmaKind,
    allowed_direction: DmaDirection,
    record_count: usize,
    records: [DmaBackingControlRecord; DMA_CONTROL_RECORD_LIMIT],
    backing: Option<DmaBackingPinId>,
}

impl DmaBackingControlBlock {
    pub fn request(
        workspace: WorkspaceResourceIdentity,
        operation: DeviceGatewayOperationId,
        page_set_digest: [u8; 32],
        kind: PinnedDmaKind,
        allowed_direction: DmaDirection,
        records: &[DmaBackingControlRecord],
    ) -> Option<Self> {
        if records.is_empty()
            || records.len() > DMA_CONTROL_RECORD_LIMIT
            || digest_is_zero(&page_set_digest)
            || dma_control_records_duplicate(records)
        {
            return None;
        }
        let mut canonical = [DmaBackingControlRecord::EMPTY; DMA_CONTROL_RECORD_LIMIT];
        canonical[..records.len()].copy_from_slice(records);
        Some(Self {
            phase: DmaBackingControlPhase::Request,
            workspace,
            operation,
            page_set_digest,
            kind,
            allowed_direction,
            record_count: records.len(),
            records: canonical,
            backing: None,
        })
    }

    pub const fn phase(self) -> DmaBackingControlPhase {
        self.phase
    }

    pub const fn workspace(self) -> WorkspaceResourceIdentity {
        self.workspace
    }

    pub const fn operation(self) -> DeviceGatewayOperationId {
        self.operation
    }

    pub const fn page_set_digest(self) -> [u8; 32] {
        self.page_set_digest
    }

    pub const fn kind(self) -> PinnedDmaKind {
        self.kind
    }

    pub const fn allowed_direction(self) -> DmaDirection {
        self.allowed_direction
    }

    pub const fn record_count(self) -> usize {
        self.record_count
    }

    pub fn records(&self) -> &[DmaBackingControlRecord] {
        &self.records[..self.record_count]
    }

    pub const fn backing(self) -> Option<DmaBackingPinId> {
        self.backing
    }

    pub const fn prepared_response(self, backing: DmaBackingPinId) -> Option<Self> {
        if !matches!(self.phase, DmaBackingControlPhase::Request) || self.backing.is_some() {
            None
        } else {
            Some(Self {
                phase: DmaBackingControlPhase::Prepared,
                backing: Some(backing),
                ..self
            })
        }
    }

    pub const fn committed_response(self, backing: DmaBackingPinId) -> Option<Self> {
        if !matches!(
            self.phase,
            DmaBackingControlPhase::Request | DmaBackingControlPhase::Prepared
        ) || matches!(self.backing, Some(found) if found.packed() != backing.packed())
        {
            None
        } else {
            Some(Self {
                phase: DmaBackingControlPhase::Committed,
                backing: Some(backing),
                ..self
            })
        }
    }

    pub const fn terminal_aborted_response(self, backing: DmaBackingPinId) -> Option<Self> {
        if !matches!(
            self.phase,
            DmaBackingControlPhase::Request | DmaBackingControlPhase::Prepared
        ) || matches!(self.backing, Some(found) if found.packed() != backing.packed())
        {
            None
        } else {
            Some(Self {
                phase: DmaBackingControlPhase::TerminalAborted,
                backing: Some(backing),
                ..self
            })
        }
    }

    /// Compare the immutable request body while deliberately ignoring response phase/backing.
    /// Callers still have to validate the admitted phase separately.
    pub fn matches_request(&self, request: &Self) -> bool {
        matches!(request.phase, DmaBackingControlPhase::Request)
            && request.backing.is_none()
            && self.workspace == request.workspace
            && self.operation == request.operation
            && self.page_set_digest == request.page_set_digest
            && self.kind == request.kind
            && self.allowed_direction == request.allowed_direction
            && self.records() == request.records()
    }

    pub const fn committed_grant(self) -> Option<DmaBackingPinGrant> {
        if !matches!(self.phase, DmaBackingControlPhase::Committed) {
            return None;
        }
        let Some(backing) = self.backing else {
            return None;
        };
        DmaBackingPinGrant::new(
            backing,
            self.workspace,
            self.record_count as u16,
            self.page_set_digest,
            self.kind,
            self.allowed_direction,
            self.operation,
        )
    }

    pub fn encode_page(self, page: &mut [u8; DMA_CONTROL_PAGE_BYTES]) {
        page.fill(0);
        page[0..8].copy_from_slice(&DMA_CONTROL_MAGIC);
        page[8..12].copy_from_slice(&DMA_CONTROL_REVISION.to_le_bytes());
        page[12..14].copy_from_slice(&(DMA_CONTROL_HEADER_BYTES as u16).to_le_bytes());
        page[14..16].copy_from_slice(&(DMA_CONTROL_RECORD_BYTES as u16).to_le_bytes());
        page[16..18].copy_from_slice(&(DMA_CONTROL_PAGE_BYTES as u16).to_le_bytes());
        page[18..20].copy_from_slice(&(self.record_count as u16).to_le_bytes());
        page[20] = self.phase as u8;
        page[21] = self.kind as u8;
        page[22] = self.allowed_direction as u8;
        page[32..40].copy_from_slice(&self.workspace.packed().to_le_bytes());
        page[40..48].copy_from_slice(&self.operation.raw().to_le_bytes());
        page[48..80].copy_from_slice(&self.page_set_digest);
        if let Some(backing) = self.backing {
            page[80..88].copy_from_slice(&backing.packed().to_le_bytes());
        }
        for (index, record) in self.records().iter().copied().enumerate() {
            let offset = DMA_CONTROL_HEADER_BYTES + index * DMA_CONTROL_RECORD_BYTES;
            page[offset..offset + 8].copy_from_slice(&record.gpa.to_le_bytes());
            page[offset + 8..offset + 16].copy_from_slice(&record.backing_operation.to_le_bytes());
        }
    }

    pub fn decode_page(page: &[u8; DMA_CONTROL_PAGE_BYTES]) -> Option<Self> {
        if page[0..8] != DMA_CONTROL_MAGIC
            || read_u32(page, 8) != DMA_CONTROL_REVISION
            || read_u16(page, 12) as usize != DMA_CONTROL_HEADER_BYTES
            || read_u16(page, 14) as usize != DMA_CONTROL_RECORD_BYTES
            || read_u16(page, 16) as usize != DMA_CONTROL_PAGE_BYTES
            || page[23..32].iter().any(|byte| *byte != 0)
            || page[88..DMA_CONTROL_HEADER_BYTES]
                .iter()
                .any(|byte| *byte != 0)
        {
            return None;
        }
        let record_count = read_u16(page, 18) as usize;
        if record_count == 0 || record_count > DMA_CONTROL_RECORD_LIMIT {
            return None;
        }
        let phase = DmaBackingControlPhase::from_raw(page[20])?;
        let kind = PinnedDmaKind::from_raw(page[21])?;
        let allowed_direction = DmaDirection::from_raw(page[22])?;
        let workspace = WorkspaceResourceIdentity::from_packed(read_u64(page, 32))?;
        let operation = DeviceGatewayOperationId::new(read_u64(page, 40))?;
        let mut page_set_digest = [0u8; 32];
        page_set_digest.copy_from_slice(&page[48..80]);
        if digest_is_zero(&page_set_digest) {
            return None;
        }
        let backing = DmaBackingPinId::from_packed(read_u64(page, 80));
        if matches!(phase, DmaBackingControlPhase::Request) != backing.is_none() {
            return None;
        }
        let mut records = [DmaBackingControlRecord::EMPTY; DMA_CONTROL_RECORD_LIMIT];
        for (index, record) in records.iter_mut().enumerate().take(record_count) {
            let offset = DMA_CONTROL_HEADER_BYTES + index * DMA_CONTROL_RECORD_BYTES;
            *record =
                DmaBackingControlRecord::new(read_u64(page, offset), read_u64(page, offset + 8))?;
        }
        if dma_control_records_duplicate(&records[..record_count]) {
            return None;
        }
        let used_end = DMA_CONTROL_HEADER_BYTES + record_count * DMA_CONTROL_RECORD_BYTES;
        if page[used_end..].iter().any(|byte| *byte != 0) {
            return None;
        }
        Some(Self {
            phase,
            workspace,
            operation,
            page_set_digest,
            kind,
            allowed_direction,
            record_count,
            records,
            backing,
        })
    }
}

fn dma_control_records_duplicate(records: &[DmaBackingControlRecord]) -> bool {
    for left in 0..records.len() {
        for right in left + 1..records.len() {
            if records[left].gpa == records[right].gpa
                || records[left].backing_operation == records[right].backing_operation
            {
                return true;
            }
        }
    }
    false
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
    let mut encoded = [0u8; 8];
    encoded.copy_from_slice(&bytes[offset..offset + 8]);
    u64::from_le_bytes(encoded)
}

#[repr(u16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceClass {
    Block = 1,
    Network = 2,
    Entropy = 3,
    Uart = 4,
}

impl DeviceClass {
    pub const fn from_raw(raw: u16) -> Option<Self> {
        match raw {
            1 => Some(Self::Block),
            2 => Some(Self::Network),
            3 => Some(Self::Entropy),
            4 => Some(Self::Uart),
            _ => None,
        }
    }
}

#[repr(u16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaIsolation {
    IommuDomain = 1,
    NoIommuBounce = 2,
}

impl DmaIsolation {
    pub const fn from_raw(raw: u16) -> Option<Self> {
        match raw {
            1 => Some(Self::IommuDomain),
            2 => Some(Self::NoIommuBounce),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaDirection {
    DeviceReads = 1,
    DeviceWrites = 2,
    Bidirectional = 3,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinnedDmaKind {
    DriverPrivateBounce = 1,
    TransferredBuffer = 2,
}

impl PinnedDmaKind {
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            1 => Some(Self::DriverPrivateBounce),
            2 => Some(Self::TransferredBuffer),
            _ => None,
        }
    }
}

impl DmaDirection {
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            1 => Some(Self::DeviceReads),
            2 => Some(Self::DeviceWrites),
            3 => Some(Self::Bidirectional),
            _ => None,
        }
    }

    pub const fn allows(self, requested: Self) -> bool {
        matches!(
            (self, requested),
            (Self::Bidirectional, _)
                | (Self::DeviceReads, Self::DeviceReads)
                | (Self::DeviceWrites, Self::DeviceWrites)
        )
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhysicalDeviceId {
    slot: u32,
    generation: u32,
}

impl PhysicalDeviceId {
    pub const fn new(slot: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            None
        } else {
            Some(Self { slot, generation })
        }
    }

    pub const fn slot(self) -> u32 {
        self.slot
    }

    pub const fn generation(self) -> u32 {
        self.generation
    }

    pub const fn packed(self) -> u64 {
        ((self.generation as u64) << 32) | self.slot as u64
    }

    pub const fn from_packed(raw: u64) -> Option<Self> {
        Self::new(raw as u32, (raw >> 32) as u32)
    }
}

/// Exact read-only result of resolving one machine-policy digest in Frozen HiveBase inventory.
///
/// It deliberately contains no lease, workspace or address. A caller must still acquire a lease
/// through the ordinary gateway transaction and exact-match that grant against this result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhysicalDeviceResolution {
    resource_digest: [u8; 32],
    physical_device: PhysicalDeviceId,
    resource_revision: u64,
    class: DeviceClass,
    isolation: DmaIsolation,
    interface_revision: u32,
}

impl PhysicalDeviceResolution {
    pub const fn new(
        resource_digest: [u8; 32],
        physical_device: PhysicalDeviceId,
        resource_revision: u64,
        class: DeviceClass,
        isolation: DmaIsolation,
        interface_revision: u32,
    ) -> Option<Self> {
        if digest_is_zero(&resource_digest) || resource_revision == 0 || interface_revision == 0 {
            None
        } else {
            Some(Self {
                resource_digest,
                physical_device,
                resource_revision,
                class,
                isolation,
                interface_revision,
            })
        }
    }

    pub const fn resource_digest(self) -> [u8; 32] {
        self.resource_digest
    }

    pub const fn physical_device(self) -> PhysicalDeviceId {
        self.physical_device
    }

    pub const fn resource_revision(self) -> u64 {
        self.resource_revision
    }

    pub const fn class(self) -> DeviceClass {
        self.class
    }

    pub const fn isolation(self) -> DmaIsolation {
        self.isolation
    }

    pub const fn interface_revision(self) -> u32 {
        self.interface_revision
    }
}

const fn digest_is_zero(digest: &[u8; 32]) -> bool {
    let mut index = 0;
    while index < digest.len() {
        if digest[index] != 0 {
            return false;
        }
        index += 1;
    }
    true
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceLeaseId {
    slot: u32,
    generation: u32,
}

/// HiveBase 私有 G-stage MMIO aperture 的 generational identity。它只经
/// VS-kernel→HS gateway 流动，不是 Native ABI handle，VU 不能构造或观察。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceApertureId {
    slot: u32,
    generation: u32,
}

/// HiveBase physical backing pin 与 device-domain DMA binding 的 opaque
/// generational identities。它们只在 authenticated VS-kernel→HS gateway 中
/// 流动，不占 Native HandleType，也不向 VU 暴露 host-physical address。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaBackingPinId {
    slot: u32,
    generation: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaDeviceBindingId {
    slot: u32,
    generation: u32,
}

/// HiveBase-private interrupt-route identity. It names one generational route inside the
/// authenticated private gateway and is deliberately unrelated to a PLIC/IMSIC source number.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceInterruptRouteId {
    slot: u32,
    generation: u32,
}

macro_rules! impl_gateway_identity {
    ($identity:ident) => {
        impl $identity {
            pub const fn new(slot: u32, generation: u32) -> Option<Self> {
                if generation == 0 {
                    None
                } else {
                    Some(Self { slot, generation })
                }
            }

            pub const fn slot(self) -> u32 {
                self.slot
            }

            pub const fn generation(self) -> u32 {
                self.generation
            }

            pub const fn packed(self) -> u64 {
                ((self.generation as u64) << 32) | self.slot as u64
            }

            pub const fn from_packed(raw: u64) -> Option<Self> {
                Self::new(raw as u32, (raw >> 32) as u32)
            }
        }
    };
}

impl_gateway_identity!(DmaBackingPinId);
impl_gateway_identity!(DmaDeviceBindingId);
impl_gateway_identity!(DeviceInterruptRouteId);

/// Exact claimed-and-masked physical interrupt fact crossing the authenticated private gateway.
/// It is replay identity, not a VU-visible capability. `claim_sequence == u64::MAX` is reserved
/// for the kernel WaitSource terminal publication and is never a hardware claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceInterruptClaimGrant {
    route: DeviceInterruptRouteId,
    physical_device: PhysicalDeviceId,
    lease: DeviceLeaseId,
    lease_epoch: u64,
    route_epoch: u64,
    claim_sequence: u64,
}

impl DeviceInterruptClaimGrant {
    pub const fn new(
        route: DeviceInterruptRouteId,
        physical_device: PhysicalDeviceId,
        lease: DeviceLeaseId,
        lease_epoch: u64,
        route_epoch: u64,
        claim_sequence: u64,
    ) -> Option<Self> {
        if lease_epoch == 0 || route_epoch == 0 || claim_sequence == 0 || claim_sequence == u64::MAX
        {
            None
        } else {
            Some(Self {
                route,
                physical_device,
                lease,
                lease_epoch,
                route_epoch,
                claim_sequence,
            })
        }
    }

    pub const fn route(self) -> DeviceInterruptRouteId {
        self.route
    }

    pub const fn physical_device(self) -> PhysicalDeviceId {
        self.physical_device
    }

    pub const fn lease(self) -> DeviceLeaseId {
        self.lease
    }

    pub const fn lease_epoch(self) -> u64 {
        self.lease_epoch
    }

    pub const fn route_epoch(self) -> u64 {
        self.route_epoch
    }

    pub const fn claim_sequence(self) -> u64 {
        self.claim_sequence
    }
}

/// HiveBase 已固定 exact resident backing set 的跨层事实。grant 只公开
/// workspace resource generation、页数、集合 digest 与 operation；guest/host physical page
/// list 均留在受信 gateway/authority 内部。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaBackingPinGrant {
    backing: DmaBackingPinId,
    workspace: WorkspaceResourceIdentity,
    page_count: u16,
    page_set_digest: [u8; 32],
    kind: PinnedDmaKind,
    allowed_direction: DmaDirection,
    operation: DeviceGatewayOperationId,
}

impl DmaBackingPinGrant {
    pub const fn new(
        backing: DmaBackingPinId,
        workspace: WorkspaceResourceIdentity,
        page_count: u16,
        page_set_digest: [u8; 32],
        kind: PinnedDmaKind,
        allowed_direction: DmaDirection,
        operation: DeviceGatewayOperationId,
    ) -> Option<Self> {
        if page_count == 0 {
            None
        } else {
            Some(Self {
                backing,
                workspace,
                page_count,
                page_set_digest,
                kind,
                allowed_direction,
                operation,
            })
        }
    }

    pub const fn backing(self) -> DmaBackingPinId {
        self.backing
    }

    pub const fn workspace(self) -> WorkspaceResourceIdentity {
        self.workspace
    }

    pub const fn page_count(self) -> u16 {
        self.page_count
    }

    pub const fn page_set_digest(self) -> [u8; 32] {
        self.page_set_digest
    }

    pub const fn kind(self) -> PinnedDmaKind {
        self.kind
    }

    pub const fn allowed_direction(self) -> DmaDirection {
        self.allowed_direction
    }

    pub const fn operation(self) -> DeviceGatewayOperationId {
        self.operation
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaBackingUnpinGrant {
    backing: DmaBackingPinId,
    workspace: WorkspaceResourceIdentity,
    page_set_digest: [u8; 32],
    pin_operation: DeviceGatewayOperationId,
    unpin_operation: DeviceGatewayOperationId,
}

impl DmaBackingUnpinGrant {
    pub const fn new(
        backing: DmaBackingPinId,
        workspace: WorkspaceResourceIdentity,
        page_set_digest: [u8; 32],
        pin_operation: DeviceGatewayOperationId,
        unpin_operation: DeviceGatewayOperationId,
    ) -> Option<Self> {
        if unpin_operation.raw() <= pin_operation.raw() {
            None
        } else {
            Some(Self {
                backing,
                workspace,
                page_set_digest,
                pin_operation,
                unpin_operation,
            })
        }
    }

    pub const fn backing(self) -> DmaBackingPinId {
        self.backing
    }

    pub const fn workspace(self) -> WorkspaceResourceIdentity {
        self.workspace
    }

    pub const fn page_set_digest(self) -> [u8; 32] {
        self.page_set_digest
    }

    pub const fn pin_operation(self) -> DeviceGatewayOperationId {
        self.pin_operation
    }

    pub const fn unpin_operation(self) -> DeviceGatewayOperationId {
        self.unpin_operation
    }
}

/// Device descriptors use this numeric value only while the exact DMA binding is live. It is not
/// a host-physical capability and cannot authorize mapping, pinning, or reuse in another binding.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaDeviceAddress(u64);

impl DmaDeviceAddress {
    pub const fn new(raw: u64) -> Option<Self> {
        if raw % DEVICE_PAGE_BYTES != 0 {
            None
        } else {
            Some(Self(raw))
        }
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// HiveBase committed one exact subrange of a physical backing pin into one Device lease/domain.
/// No resident or host-physical page list crosses this boundary; `device_address` is an execution value scoped to
/// this binding generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaDeviceBindingGrant {
    binding: DmaDeviceBindingId,
    lease: DeviceLeaseId,
    lease_epoch: u64,
    workspace: WorkspaceResourceIdentity,
    backing: DmaBackingPinId,
    backing_offset: u64,
    length: u64,
    direction: DmaDirection,
    mapping_operation: DeviceGatewayOperationId,
    device_address: DmaDeviceAddress,
}

impl DmaDeviceBindingGrant {
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        binding: DmaDeviceBindingId,
        lease: DeviceLeaseId,
        lease_epoch: u64,
        workspace: WorkspaceResourceIdentity,
        backing: DmaBackingPinId,
        backing_offset: u64,
        length: u64,
        direction: DmaDirection,
        mapping_operation: DeviceGatewayOperationId,
        device_address: DmaDeviceAddress,
    ) -> Option<Self> {
        if lease_epoch == 0
            || length == 0
            || backing_offset % DEVICE_PAGE_BYTES != 0
            || length % DEVICE_PAGE_BYTES != 0
            || backing_offset.checked_add(length).is_none()
            || device_address.raw().checked_add(length).is_none()
        {
            None
        } else {
            Some(Self {
                binding,
                lease,
                lease_epoch,
                workspace,
                backing,
                backing_offset,
                length,
                direction,
                mapping_operation,
                device_address,
            })
        }
    }

    pub const fn binding(self) -> DmaDeviceBindingId {
        self.binding
    }
    pub const fn lease(self) -> DeviceLeaseId {
        self.lease
    }
    pub const fn lease_epoch(self) -> u64 {
        self.lease_epoch
    }
    pub const fn workspace(self) -> WorkspaceResourceIdentity {
        self.workspace
    }
    pub const fn backing(self) -> DmaBackingPinId {
        self.backing
    }
    pub const fn backing_offset(self) -> u64 {
        self.backing_offset
    }
    pub const fn length(self) -> u64 {
        self.length
    }
    pub const fn direction(self) -> DmaDirection {
        self.direction
    }
    pub const fn mapping_operation(self) -> DeviceGatewayOperationId {
        self.mapping_operation
    }
    pub const fn device_address(self) -> DmaDeviceAddress {
        self.device_address
    }
}

/// Exact terminal hardware/IOMMU detach fact. HiveBase retains it as an idempotent tombstone until
/// the kernel confirms that Device attachment and pin-use publication were removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaDeviceUnmapReceipt {
    binding: DmaDeviceBindingId,
    lease: DeviceLeaseId,
    lease_epoch: u64,
    backing: DmaBackingPinId,
    mapping_operation: DeviceGatewayOperationId,
    unmap_operation: DeviceGatewayOperationId,
}

impl DmaDeviceUnmapReceipt {
    pub const fn new(
        binding: DmaDeviceBindingId,
        lease: DeviceLeaseId,
        lease_epoch: u64,
        backing: DmaBackingPinId,
        mapping_operation: DeviceGatewayOperationId,
        unmap_operation: DeviceGatewayOperationId,
    ) -> Option<Self> {
        if lease_epoch == 0 || unmap_operation.raw() <= mapping_operation.raw() {
            None
        } else {
            Some(Self {
                binding,
                lease,
                lease_epoch,
                backing,
                mapping_operation,
                unmap_operation,
            })
        }
    }

    pub const fn binding(self) -> DmaDeviceBindingId {
        self.binding
    }
    pub const fn lease(self) -> DeviceLeaseId {
        self.lease
    }
    pub const fn lease_epoch(self) -> u64 {
        self.lease_epoch
    }
    pub const fn backing(self) -> DmaBackingPinId {
        self.backing
    }
    pub const fn mapping_operation(self) -> DeviceGatewayOperationId {
        self.mapping_operation
    }
    pub const fn unmap_operation(self) -> DeviceGatewayOperationId {
        self.unmap_operation
    }
}

impl DeviceApertureId {
    pub const fn new(slot: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            None
        } else {
            Some(Self { slot, generation })
        }
    }

    pub const fn slot(self) -> u32 {
        self.slot
    }

    pub const fn generation(self) -> u32 {
        self.generation
    }

    pub const fn packed(self) -> u64 {
        ((self.generation as u64) << 32) | self.slot as u64
    }

    pub const fn from_packed(raw: u64) -> Option<Self> {
        Self::new(raw as u32, (raw >> 32) as u32)
    }
}

impl DeviceLeaseId {
    pub const fn new(slot: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            None
        } else {
            Some(Self { slot, generation })
        }
    }

    pub const fn slot(self) -> u32 {
        self.slot
    }

    pub const fn generation(self) -> u32 {
        self.generation
    }

    pub const fn packed(self) -> u64 {
        ((self.generation as u64) << 32) | self.slot as u64
    }

    pub const fn from_packed(raw: u64) -> Option<Self> {
        Self::new(raw as u32, (raw >> 32) as u32)
    }
}

/// HiveBase 资源账本中的 workspace 身份；它不是 OS `WorkspaceId`。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkspaceResourceIdentity {
    slot: u32,
    generation: u32,
}

impl WorkspaceResourceIdentity {
    pub const fn new(slot: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            None
        } else {
            Some(Self { slot, generation })
        }
    }

    pub const fn slot(self) -> u32 {
        self.slot
    }

    pub const fn generation(self) -> u32 {
        self.generation
    }

    pub const fn packed(self) -> u64 {
        ((self.generation as u64) << 32) | self.slot as u64
    }

    pub const fn from_packed(raw: u64) -> Option<Self> {
        Self::new(raw as u32, (raw >> 32) as u32)
    }
}

#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceGatewayOperationId(u64);

impl DeviceGatewayOperationId {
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

/// HiveBase 已提交的 G-stage MMIO aperture 事实。`gpa_base` 只供内核建立
/// device-only VS PTE；不会进入 VU descriptor、DeviceHandle 或持久化 grant。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceMmioApertureGrant {
    aperture: DeviceApertureId,
    lease: DeviceLeaseId,
    lease_epoch: u64,
    workspace: WorkspaceResourceIdentity,
    operation: DeviceGatewayOperationId,
    gpa_base: u64,
    page_count: u32,
    writable: bool,
}

impl DeviceMmioApertureGrant {
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        aperture: DeviceApertureId,
        lease: DeviceLeaseId,
        lease_epoch: u64,
        workspace: WorkspaceResourceIdentity,
        operation: DeviceGatewayOperationId,
        gpa_base: u64,
        page_count: u32,
        writable: bool,
    ) -> Option<Self> {
        let Some(bytes) = (page_count as u64).checked_mul(DEVICE_PAGE_BYTES) else {
            return None;
        };
        if lease_epoch == 0
            || page_count == 0
            || gpa_base == 0
            || gpa_base % DEVICE_PAGE_BYTES != 0
            || gpa_base.checked_add(bytes).is_none()
        {
            None
        } else {
            Some(Self {
                aperture,
                lease,
                lease_epoch,
                workspace,
                operation,
                gpa_base,
                page_count,
                writable,
            })
        }
    }

    pub const fn aperture(self) -> DeviceApertureId {
        self.aperture
    }
    pub const fn lease(self) -> DeviceLeaseId {
        self.lease
    }
    pub const fn lease_epoch(self) -> u64 {
        self.lease_epoch
    }
    pub const fn workspace(self) -> WorkspaceResourceIdentity {
        self.workspace
    }
    pub const fn operation(self) -> DeviceGatewayOperationId {
        self.operation
    }
    pub const fn gpa_base(self) -> u64 {
        self.gpa_base
    }
    pub const fn page_count(self) -> u32 {
        self.page_count
    }
    pub const fn writable(self) -> bool {
        self.writable
    }
}

/// `G-stage PTE clear + hfence.gvma` 的 exact receipt。内核只有消费该事实后
/// 才能删除 VsDetached record；receipt 不携带 host-physical address。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceMmioUnmapReceipt {
    aperture: DeviceApertureId,
    lease: DeviceLeaseId,
    lease_epoch: u64,
    mapping_operation: DeviceGatewayOperationId,
    unmap_operation: DeviceGatewayOperationId,
}

impl DeviceMmioUnmapReceipt {
    pub const fn new(
        aperture: DeviceApertureId,
        lease: DeviceLeaseId,
        lease_epoch: u64,
        mapping_operation: DeviceGatewayOperationId,
        unmap_operation: DeviceGatewayOperationId,
    ) -> Option<Self> {
        if lease_epoch == 0 || unmap_operation.raw() <= mapping_operation.raw() {
            None
        } else {
            Some(Self {
                aperture,
                lease,
                lease_epoch,
                mapping_operation,
                unmap_operation,
            })
        }
    }

    pub const fn aperture(self) -> DeviceApertureId {
        self.aperture
    }
    pub const fn lease(self) -> DeviceLeaseId {
        self.lease
    }
    pub const fn lease_epoch(self) -> u64 {
        self.lease_epoch
    }
    pub const fn mapping_operation(self) -> DeviceGatewayOperationId {
        self.mapping_operation
    }
    pub const fn unmap_operation(self) -> DeviceGatewayOperationId {
        self.unmap_operation
    }
}

/// 一个 physical resource window 的公开 ceiling。`page_count == 0` 表示固定数组中的
/// 未使用项；有效 window 的 index 在同一 resource 内必须唯一。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceWindowGrant {
    index: u16,
    flags: u16,
    page_count: u32,
}

impl DeviceWindowGrant {
    const WRITABLE: u16 = 1 << 0;
    const KNOWN_FLAGS: u16 = Self::WRITABLE;

    pub const fn unused() -> Self {
        Self {
            index: 0,
            flags: 0,
            page_count: 0,
        }
    }

    pub const fn new(index: u16, page_count: u32, writable: bool) -> Option<Self> {
        if page_count == 0 {
            return None;
        }
        Some(Self {
            index,
            flags: if writable { Self::WRITABLE } else { 0 },
            page_count,
        })
    }

    pub const fn from_raw(index: u16, flags: u16, page_count: u32) -> Option<Self> {
        if page_count == 0 {
            if index == 0 && flags == 0 {
                return Some(Self::unused());
            }
            return None;
        }
        if flags & !Self::KNOWN_FLAGS != 0 {
            return None;
        }
        Some(Self {
            index,
            flags,
            page_count,
        })
    }

    pub const fn is_used(self) -> bool {
        self.page_count != 0
    }

    pub const fn index(self) -> u16 {
        self.index
    }

    pub const fn page_count(self) -> u32 {
        self.page_count
    }

    pub const fn writable(self) -> bool {
        self.flags & Self::WRITABLE != 0
    }

    pub const fn bytes(self) -> Option<u64> {
        (self.page_count as u64).checked_mul(DEVICE_PAGE_BYTES)
    }
}

/// HiveBase 已提交的 physical lease 事实。它刻意不含 Process、User、package、OS
/// WorkspaceId 或 AddressSpace；这些身份由 kernel 从 live lifecycle authority 取得。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhysicalDeviceLeaseGrant {
    physical_device: PhysicalDeviceId,
    lease: DeviceLeaseId,
    lease_epoch: u64,
    resource_revision: u64,
    class: DeviceClass,
    isolation: DmaIsolation,
    workspace: WorkspaceResourceIdentity,
    interface_revision: u32,
    windows: [DeviceWindowGrant; DEVICE_WINDOW_LIMIT],
}

impl PhysicalDeviceLeaseGrant {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        physical_device: PhysicalDeviceId,
        lease: DeviceLeaseId,
        lease_epoch: u64,
        resource_revision: u64,
        class: DeviceClass,
        isolation: DmaIsolation,
        workspace: WorkspaceResourceIdentity,
        interface_revision: u32,
        windows: [DeviceWindowGrant; DEVICE_WINDOW_LIMIT],
    ) -> Option<Self> {
        if lease_epoch == 0 || resource_revision == 0 || interface_revision == 0 {
            return None;
        }
        let mut i = 0;
        while i < windows.len() {
            let window = windows[i];
            if window.is_used() && window.bytes().is_none() {
                return None;
            }
            let mut j = i + 1;
            while window.is_used() && j < windows.len() {
                if windows[j].is_used() && window.index() == windows[j].index() {
                    return None;
                }
                j += 1;
            }
            i += 1;
        }
        Some(Self {
            physical_device,
            lease,
            lease_epoch,
            resource_revision,
            class,
            isolation,
            workspace,
            interface_revision,
            windows,
        })
    }

    pub const fn physical_device(self) -> PhysicalDeviceId {
        self.physical_device
    }

    pub const fn lease(self) -> DeviceLeaseId {
        self.lease
    }

    pub const fn lease_epoch(self) -> u64 {
        self.lease_epoch
    }

    pub const fn resource_revision(self) -> u64 {
        self.resource_revision
    }

    pub const fn class(self) -> DeviceClass {
        self.class
    }

    pub const fn isolation(self) -> DmaIsolation {
        self.isolation
    }

    pub const fn workspace(self) -> WorkspaceResourceIdentity {
        self.workspace
    }

    pub const fn interface_revision(self) -> u32 {
        self.interface_revision
    }

    pub const fn windows(self) -> [DeviceWindowGrant; DEVICE_WINDOW_LIMIT] {
        self.windows
    }
}

/// HiveBase 已完成 quiesce/reset 后产生的事实，表示 MMIO/DMA 计数已归零但尚未完成
/// terminal release；kernel只能把后续 [`PhysicalDeviceReleasedGrant`] 联结到本地Device
/// transaction。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhysicalDeviceStoppedGrant {
    physical_device: PhysicalDeviceId,
    lease: DeviceLeaseId,
    lease_epoch: u64,
    resource_revision: u64,
    revoke_operation: DeviceGatewayOperationId,
}

/// HiveBase 已完成硬件 quiesce 后产生的事实。它只证明硬件静止，attachments 与 physical
/// owner 仍可留存；它尚不证明 physical lease 已完成 terminal release。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhysicalDeviceQuiescedGrant {
    physical_device: PhysicalDeviceId,
    lease: DeviceLeaseId,
    lease_epoch: u64,
    resource_revision: u64,
    revoke_operation: DeviceGatewayOperationId,
}

impl PhysicalDeviceQuiescedGrant {
    pub const fn new(
        physical_device: PhysicalDeviceId,
        lease: DeviceLeaseId,
        lease_epoch: u64,
        resource_revision: u64,
        revoke_operation: DeviceGatewayOperationId,
    ) -> Option<Self> {
        if lease_epoch == 0 || resource_revision == 0 {
            None
        } else {
            Some(Self {
                physical_device,
                lease,
                lease_epoch,
                resource_revision,
                revoke_operation,
            })
        }
    }

    pub const fn physical_device(self) -> PhysicalDeviceId {
        self.physical_device
    }

    pub const fn lease(self) -> DeviceLeaseId {
        self.lease
    }

    pub const fn lease_epoch(self) -> u64 {
        self.lease_epoch
    }

    pub const fn resource_revision(self) -> u64 {
        self.resource_revision
    }

    pub const fn revoke_operation(self) -> DeviceGatewayOperationId {
        self.revoke_operation
    }
}

impl PhysicalDeviceStoppedGrant {
    pub const fn new(
        physical_device: PhysicalDeviceId,
        lease: DeviceLeaseId,
        lease_epoch: u64,
        resource_revision: u64,
        revoke_operation: DeviceGatewayOperationId,
    ) -> Option<Self> {
        if lease_epoch == 0 || resource_revision == 0 {
            None
        } else {
            Some(Self {
                physical_device,
                lease,
                lease_epoch,
                resource_revision,
                revoke_operation,
            })
        }
    }

    pub const fn physical_device(self) -> PhysicalDeviceId {
        self.physical_device
    }

    pub const fn lease(self) -> DeviceLeaseId {
        self.lease
    }

    pub const fn lease_epoch(self) -> u64 {
        self.lease_epoch
    }

    pub const fn resource_revision(self) -> u64 {
        self.resource_revision
    }

    pub const fn revoke_operation(self) -> DeviceGatewayOperationId {
        self.revoke_operation
    }
}

/// Exact terminal physical-lease release fact. Same-tuple retries return the same value from the
/// HiveBase Released tombstone; constructing equal bytes outside the authenticated private
/// gateway does not confer authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhysicalDeviceReleasedGrant {
    stopped: PhysicalDeviceStoppedGrant,
}

impl PhysicalDeviceReleasedGrant {
    pub const fn new(stopped: PhysicalDeviceStoppedGrant) -> Self {
        Self { stopped }
    }

    pub const fn stopped(self) -> PhysicalDeviceStoppedGrant {
        self.stopped
    }

    pub const fn physical_device(self) -> PhysicalDeviceId {
        self.stopped.physical_device()
    }

    pub const fn lease(self) -> DeviceLeaseId {
        self.stopped.lease()
    }

    pub const fn lease_epoch(self) -> u64 {
        self.stopped.lease_epoch()
    }

    pub const fn resource_revision(self) -> u64 {
        self.stopped.resource_revision()
    }

    pub const fn revoke_operation(self) -> DeviceGatewayOperationId {
        self.stopped.revoke_operation()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> (PhysicalDeviceId, DeviceLeaseId, WorkspaceResourceIdentity) {
        (
            PhysicalDeviceId::new(1, 2).unwrap(),
            DeviceLeaseId::new(3, 4).unwrap(),
            WorkspaceResourceIdentity::new(5, 6).unwrap(),
        )
    }

    #[test]
    fn private_gateway_function_numbers_are_append_only_and_exact() {
        let expected = [
            DeviceGatewayFunction::PrepareLease,
            DeviceGatewayFunction::CommitLease,
            DeviceGatewayFunction::AbortLease,
            DeviceGatewayFunction::ReadLiveGrant,
            DeviceGatewayFunction::ReadWindow,
            DeviceGatewayFunction::BeginRevoke,
            DeviceGatewayFunction::ResolveResource,
            DeviceGatewayFunction::PrepareMmio,
            DeviceGatewayFunction::CommitMmio,
            DeviceGatewayFunction::AbortMmio,
            DeviceGatewayFunction::UnmapMmio,
            DeviceGatewayFunction::ReleaseMmio,
            DeviceGatewayFunction::PrepareDmaBacking,
            DeviceGatewayFunction::CommitDmaBacking,
            DeviceGatewayFunction::AbortDmaBacking,
            DeviceGatewayFunction::UnpinDmaBacking,
            DeviceGatewayFunction::ReleaseDmaBacking,
            DeviceGatewayFunction::PrepareDmaBinding,
            DeviceGatewayFunction::CommitDmaBinding,
            DeviceGatewayFunction::AbortDmaBinding,
            DeviceGatewayFunction::UnmapDmaBinding,
            DeviceGatewayFunction::ReleaseDmaBinding,
            DeviceGatewayFunction::ReadInterruptClaim,
            DeviceGatewayFunction::CompleteInterruptClaim,
            DeviceGatewayFunction::StopAndReleaseDevice,
            DeviceGatewayFunction::QuiesceDevice,
        ];
        for (raw, function) in expected.into_iter().enumerate() {
            assert_eq!(DeviceGatewayFunction::from_raw(raw as u64), Some(function));
            assert_eq!(function as u64, raw as u64);
        }
        assert_eq!(DeviceGatewayFunction::from_raw(expected.len() as u64), None);
    }

    #[test]
    fn dma_control_page_round_trips_request_and_exact_responses() {
        let workspace = WorkspaceResourceIdentity::new(3, 4).unwrap();
        let operation = DeviceGatewayOperationId::new(17).unwrap();
        let records = [
            DmaBackingControlRecord::new(0x2000_0000, 31).unwrap(),
            DmaBackingControlRecord::new(0x2000_1000, 32).unwrap(),
        ];
        let request = DmaBackingControlBlock::request(
            workspace,
            operation,
            [0xA5; 32],
            PinnedDmaKind::DriverPrivateBounce,
            DmaDirection::Bidirectional,
            &records,
        )
        .unwrap();
        let mut page = [0xFF; DMA_CONTROL_PAGE_BYTES];
        request.encode_page(&mut page);
        assert_eq!(DmaBackingControlBlock::decode_page(&page), Some(request));
        assert!(
            page[DMA_CONTROL_HEADER_BYTES + 2 * DMA_CONTROL_RECORD_BYTES..]
                .iter()
                .all(|byte| *byte == 0)
        );

        let backing = DmaBackingPinId::new(5, 6).unwrap();
        let prepared = request.prepared_response(backing).unwrap();
        prepared.encode_page(&mut page);
        assert_eq!(DmaBackingControlBlock::decode_page(&page), Some(prepared));
        let committed = prepared.committed_response(backing).unwrap();
        committed.encode_page(&mut page);
        assert_eq!(DmaBackingControlBlock::decode_page(&page), Some(committed));
        assert_eq!(committed.backing(), Some(backing));

        let terminal = request.terminal_aborted_response(backing).unwrap();
        terminal.encode_page(&mut page);
        assert_eq!(DmaBackingControlBlock::decode_page(&page), Some(terminal));
        assert_eq!(terminal.backing(), Some(backing));
        assert!(terminal.matches_request(&request));
        assert_eq!(committed.committed_grant().unwrap().backing(), backing);
    }

    #[test]
    fn dma_control_page_rejects_aliases_hidden_tail_and_phase_drift() {
        let workspace = WorkspaceResourceIdentity::new(3, 4).unwrap();
        let operation = DeviceGatewayOperationId::new(17).unwrap();
        let first = DmaBackingControlRecord::new(0x2000_0000, 31).unwrap();
        assert!(DmaBackingControlBlock::request(
            workspace,
            operation,
            [0xA5; 32],
            PinnedDmaKind::DriverPrivateBounce,
            DmaDirection::DeviceReads,
            &[
                first,
                DmaBackingControlRecord::new(0x2000_0000, 32).unwrap()
            ],
        )
        .is_none());
        assert!(DmaBackingControlBlock::request(
            workspace,
            operation,
            [0xA5; 32],
            PinnedDmaKind::DriverPrivateBounce,
            DmaDirection::DeviceReads,
            &[
                first,
                DmaBackingControlRecord::new(0x2000_1000, 31).unwrap()
            ],
        )
        .is_none());
        assert!(DmaBackingControlBlock::request(
            workspace,
            operation,
            [0; 32],
            PinnedDmaKind::DriverPrivateBounce,
            DmaDirection::DeviceReads,
            &[first],
        )
        .is_none());

        let request = DmaBackingControlBlock::request(
            workspace,
            operation,
            [0xA5; 32],
            PinnedDmaKind::DriverPrivateBounce,
            DmaDirection::DeviceReads,
            &[first],
        )
        .unwrap();
        let mut page = [0; DMA_CONTROL_PAGE_BYTES];
        request.encode_page(&mut page);
        page[DMA_CONTROL_HEADER_BYTES + DMA_CONTROL_RECORD_BYTES] = 1;
        assert!(DmaBackingControlBlock::decode_page(&page).is_none());

        request.encode_page(&mut page);
        page[20] = DmaBackingControlPhase::Prepared as u8;
        assert!(DmaBackingControlBlock::decode_page(&page).is_none());
        request.encode_page(&mut page);
        page[20] = DmaBackingControlPhase::TerminalAborted as u8;
        assert!(DmaBackingControlBlock::decode_page(&page).is_none());
        request.encode_page(&mut page);
        page[23] = 1;
        assert!(DmaBackingControlBlock::decode_page(&page).is_none());
        request.encode_page(&mut page);
        page[18..20].copy_from_slice(&0u16.to_le_bytes());
        assert!(DmaBackingControlBlock::decode_page(&page).is_none());
    }

    #[test]
    fn grant_rejects_zero_epochs_and_duplicate_windows() {
        let (device, lease, workspace) = ids();
        let window = DeviceWindowGrant::new(7, 2, true).unwrap();
        assert!(PhysicalDeviceLeaseGrant::new(
            device,
            lease,
            0,
            1,
            DeviceClass::Block,
            DmaIsolation::NoIommuBounce,
            workspace,
            1,
            [
                window,
                DeviceWindowGrant::unused(),
                DeviceWindowGrant::unused(),
                DeviceWindowGrant::unused(),
            ],
        )
        .is_none());
        assert!(PhysicalDeviceLeaseGrant::new(
            device,
            lease,
            1,
            1,
            DeviceClass::Block,
            DmaIsolation::NoIommuBounce,
            workspace,
            1,
            [
                window,
                window,
                DeviceWindowGrant::unused(),
                DeviceWindowGrant::unused()
            ],
        )
        .is_none());
    }

    #[test]
    fn grant_contains_only_physical_and_workspace_resource_facts() {
        let (device, lease, workspace) = ids();
        let grant = PhysicalDeviceLeaseGrant::new(
            device,
            lease,
            9,
            10,
            DeviceClass::Entropy,
            DmaIsolation::IommuDomain,
            workspace,
            2,
            [
                DeviceWindowGrant::new(0, 1, false).unwrap(),
                DeviceWindowGrant::unused(),
                DeviceWindowGrant::unused(),
                DeviceWindowGrant::unused(),
            ],
        )
        .unwrap();
        assert_eq!(grant.physical_device(), device);
        assert_eq!(grant.lease(), lease);
        assert_eq!(grant.workspace(), workspace);
        assert_eq!(grant.windows()[0].bytes(), Some(DEVICE_PAGE_BYTES));
    }

    #[test]
    fn terminal_release_preserves_the_exact_stopped_tuple() {
        let (device, lease, _) = ids();
        let operation = DeviceGatewayOperationId::new(12).unwrap();
        let stopped = PhysicalDeviceStoppedGrant::new(device, lease, 9, 10, operation).unwrap();
        let released = PhysicalDeviceReleasedGrant::new(stopped);
        assert_eq!(released.stopped(), stopped);
        assert_eq!(released.physical_device(), device);
        assert_eq!(released.lease(), lease);
        assert_eq!(released.lease_epoch(), 9);
        assert_eq!(released.resource_revision(), 10);
        assert_eq!(released.revoke_operation(), operation);
    }

    #[test]
    fn quiesced_grant_rejects_zero_identity_versions_and_preserves_identity() {
        let (device, lease, _) = ids();
        let operation = DeviceGatewayOperationId::new(12).unwrap();
        assert!(PhysicalDeviceQuiescedGrant::new(device, lease, 0, 10, operation).is_none());
        assert!(PhysicalDeviceQuiescedGrant::new(device, lease, 9, 0, operation).is_none());
        let quiesced = PhysicalDeviceQuiescedGrant::new(device, lease, 9, 10, operation).unwrap();
        assert_eq!(quiesced.physical_device(), device);
        assert_eq!(quiesced.lease(), lease);
        assert_eq!(quiesced.lease_epoch(), 9);
        assert_eq!(quiesced.resource_revision(), 10);
        assert_eq!(quiesced.revoke_operation(), operation);
    }

    #[test]
    fn aperture_grant_is_private_gpa_fact_and_unmap_is_strictly_newer() {
        let (_, lease, workspace) = ids();
        let aperture = DeviceApertureId::new(7, 8).unwrap();
        let mapping = DeviceGatewayOperationId::new(20).unwrap();
        let grant = DeviceMmioApertureGrant::new(
            aperture,
            lease,
            9,
            workspace,
            mapping,
            0x3000_0000,
            2,
            true,
        )
        .unwrap();
        assert_eq!(grant.aperture(), aperture);
        assert_eq!(grant.gpa_base(), 0x3000_0000);
        assert_eq!(grant.page_count(), 2);
        assert!(grant.writable());
        assert!(
            DeviceMmioApertureGrant::new(aperture, lease, 9, workspace, mapping, 1, 2, true)
                .is_none()
        );

        assert!(DeviceMmioUnmapReceipt::new(aperture, lease, 9, mapping, mapping).is_none());
        let receipt = DeviceMmioUnmapReceipt::new(
            aperture,
            lease,
            9,
            mapping,
            DeviceGatewayOperationId::new(21).unwrap(),
        )
        .unwrap();
        assert_eq!(receipt.aperture(), aperture);
        assert_eq!(receipt.mapping_operation(), mapping);
    }

    #[test]
    fn dma_grants_bind_resource_generation_and_strict_unpin_operation() {
        let (_, lease, workspace) = ids();
        let backing = DmaBackingPinId::new(9, 10).unwrap();
        let binding = DmaDeviceBindingId::new(11, 12).unwrap();
        assert_eq!(
            DmaBackingPinId::from_packed(backing.packed()),
            Some(backing)
        );
        assert_eq!(
            DmaDeviceBindingId::from_packed(binding.packed()),
            Some(binding)
        );

        let pin_operation = DeviceGatewayOperationId::new(30).unwrap();
        let digest = [0xa5; 32];
        let pin = DmaBackingPinGrant::new(
            backing,
            workspace,
            2,
            digest,
            PinnedDmaKind::TransferredBuffer,
            DmaDirection::DeviceWrites,
            pin_operation,
        )
        .unwrap();
        assert_eq!(pin.backing(), backing);
        assert_eq!(pin.workspace(), workspace);
        assert_eq!(pin.page_count(), 2);
        assert_eq!(pin.page_set_digest(), digest);
        assert!(DmaBackingPinGrant::new(
            backing,
            workspace,
            0,
            digest,
            PinnedDmaKind::TransferredBuffer,
            DmaDirection::DeviceWrites,
            pin_operation,
        )
        .is_none());

        assert!(DmaBackingUnpinGrant::new(
            backing,
            workspace,
            digest,
            pin_operation,
            pin_operation,
        )
        .is_none());
        let unpin_operation = DeviceGatewayOperationId::new(31).unwrap();
        let unpin =
            DmaBackingUnpinGrant::new(backing, workspace, digest, pin_operation, unpin_operation)
                .unwrap();
        assert_eq!(unpin.backing(), backing);
        assert_eq!(unpin.workspace(), workspace);
        assert_eq!(unpin.pin_operation(), pin_operation);
        assert_eq!(unpin.unpin_operation(), unpin_operation);

        let device_address = DmaDeviceAddress::new(0x8000_0000).unwrap();
        assert!(DmaDeviceAddress::new(1).is_none());
        let mapped = DmaDeviceBindingGrant::new(
            binding,
            lease,
            9,
            workspace,
            backing,
            DEVICE_PAGE_BYTES,
            DEVICE_PAGE_BYTES,
            DmaDirection::DeviceWrites,
            pin_operation,
            device_address,
        )
        .unwrap();
        assert_eq!(mapped.binding(), binding);
        assert_eq!(mapped.backing_offset(), DEVICE_PAGE_BYTES);
        assert_eq!(mapped.device_address(), device_address);
        assert!(DmaDeviceBindingGrant::new(
            binding,
            lease,
            9,
            workspace,
            backing,
            1,
            DEVICE_PAGE_BYTES,
            DmaDirection::DeviceWrites,
            pin_operation,
            device_address,
        )
        .is_none());
        assert!(DmaDeviceUnmapReceipt::new(
            binding,
            lease,
            9,
            backing,
            pin_operation,
            pin_operation,
        )
        .is_none());
        let unmapped =
            DmaDeviceUnmapReceipt::new(binding, lease, 9, backing, pin_operation, unpin_operation)
                .unwrap();
        assert_eq!(unmapped.binding(), binding);
        assert_eq!(unmapped.backing(), backing);
        assert_eq!(unmapped.unmap_operation(), unpin_operation);
    }

    #[test]
    fn interrupt_claim_binds_the_exact_private_route_and_reserves_terminal_sequence() {
        let (device, lease, _) = ids();
        let route = DeviceInterruptRouteId::new(7, 8).unwrap();
        assert_eq!(
            DeviceInterruptRouteId::from_packed(route.packed()),
            Some(route)
        );

        let claim = DeviceInterruptClaimGrant::new(route, device, lease, 9, 10, 11).unwrap();
        assert_eq!(claim.route(), route);
        assert_eq!(claim.physical_device(), device);
        assert_eq!(claim.lease(), lease);
        assert_eq!(claim.lease_epoch(), 9);
        assert_eq!(claim.route_epoch(), 10);
        assert_eq!(claim.claim_sequence(), 11);

        assert!(DeviceInterruptClaimGrant::new(route, device, lease, 0, 10, 11).is_none());
        assert!(DeviceInterruptClaimGrant::new(route, device, lease, 9, 0, 11).is_none());
        assert!(DeviceInterruptClaimGrant::new(route, device, lease, 9, 10, 0).is_none());
        assert!(DeviceInterruptClaimGrant::new(route, device, lease, 9, 10, u64::MAX).is_none());
    }
}
