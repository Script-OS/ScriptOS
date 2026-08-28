//! HiveBase physical-device 与 lease 的 bounded authority。
//!
//! 本模块不理解 kernel Process/AddressSpace，也不接受 workspace 自报。production gateway
//! 必须由 legacy `GuestContext` 或 formal record-embedded trap owner推导主体，再调用这里。
//! 设备实际寄存器区只保存在 private resource spec 中；跨层 grant 只公开 window ceiling。

#![allow(dead_code)]

use crate::boot_block::{
    activate_modern_virtio_block, boot_reservation_transport_error, BootBlockCompletion,
    BootBlockPoll, BootBlockQuiesceFact, BootBlockResourceFact, BootBlockTransportError,
    BootVirtqueueMemory, ReadyModernVirtioBlock, VolatileVirtioMmio,
};
use crate::boot_store::{
    AuthorizedBootControlFlush, AuthorizedBootControlWrite, AuthorizedBootRead,
};
use crate::platform::{
    InterruptProperty, InventoryFrozenReceipt, NodeId, PlatformInventory, RangeKind, ResourceKind,
    ResourceRange,
};
use core::cell::UnsafeCell;
use core::sync::atomic::{fence, Ordering};
use shared::boot_kernel::KernelDeviceApertureProfile;
use shared::device_gateway::{
    DeviceApertureId, DeviceClass, DeviceGatewayFunction, DeviceGatewayOperationId,
    DeviceGatewayStatus, DeviceInterruptClaimGrant, DeviceInterruptRouteId, DeviceLeaseId,
    DeviceMmioApertureGrant, DeviceMmioUnmapReceipt, DeviceWindowGrant, DmaBackingControlBlock,
    DmaBackingControlPhase, DmaBackingPinGrant, DmaBackingPinId, DmaBackingUnpinGrant,
    DmaDeviceAddress, DmaDeviceBindingGrant, DmaDeviceBindingId, DmaDeviceUnmapReceipt,
    DmaDirection, DmaIsolation, PhysicalDeviceId, PhysicalDeviceLeaseGrant,
    PhysicalDeviceReleasedGrant, PhysicalDeviceResolution, PhysicalDeviceStoppedGrant,
    PinnedDmaKind, WorkspaceResourceIdentity, DEVICE_PAGE_BYTES, DEVICE_WINDOW_LIMIT,
    DMA_CONTROL_PAGE_BYTES,
};
use shared::platform_resource::{
    canonical_platform_resource_digest as hash_platform_resource, PlatformInterruptDigestInput,
    PlatformResourceDigestInput, PlatformResourceDigestKind,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceAuthorityError {
    InvalidSpec,
    InvalidDevice,
    InvalidLease,
    StaleOperation,
    AlreadyLeased,
    WrongState,
    ResourceExhausted,
    GenerationRetired,
}

/// Preflight proof for the first legal resource operation of one frozen inventory generation.
/// It is HiveBase-private and can only be committed by the decision hart while no formal device
/// lease is active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PreparedGenerationOperationFloor {
    floor: u64,
    observed_high_watermark: u64,
}

impl PreparedGenerationOperationFloor {
    pub(crate) const fn floor(self) -> u64 {
        self.floor
    }
}

/// 平台发现阶段写入的私有 physical window。`host_page_start` 永不进入 grant。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceResourceWindow {
    pub index: u16,
    pub host_page_start: u64,
    pub page_count: u32,
    pub writable: bool,
}

impl DeviceResourceWindow {
    pub fn new(index: u16, host_page_start: u64, page_count: u32, writable: bool) -> Option<Self> {
        if page_count == 0
            || host_page_start % DEVICE_PAGE_BYTES != 0
            || (page_count as u64)
                .checked_mul(DEVICE_PAGE_BYTES)
                .and_then(|bytes| host_page_start.checked_add(bytes))
                .is_none()
        {
            None
        } else {
            Some(Self {
                index,
                host_page_start,
                page_count,
                writable,
            })
        }
    }

    const fn grant(self) -> DeviceWindowGrant {
        match DeviceWindowGrant::new(self.index, self.page_count, self.writable) {
            Some(grant) => grant,
            None => unreachable!(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlatformDeviceSpec {
    pub platform_node: u32,
    /// Stable D121 topology selector. It excludes mutable device config and stays HiveBase-private.
    pub resource_digest: [u8; 32],
    pub class: DeviceClass,
    pub isolation: DmaIsolation,
    pub resource_revision: u64,
    pub interface_revision: u32,
    pub interrupt_source: Option<u32>,
    /// Exact DTB byte resource retained alongside the page-granular mapping window.
    pub register_base: u64,
    pub register_bytes: u64,
    pub windows: [Option<DeviceResourceWindow>; DEVICE_WINDOW_LIMIT],
}

impl PlatformDeviceSpec {
    pub fn validate(self) -> Result<Self, DeviceAuthorityError> {
        if self.platform_node == 0
            || digest_is_zero(&self.resource_digest)
            || self.resource_revision == 0
            || self.interface_revision == 0
            || self.register_base == 0
            || self.register_bytes == 0
        {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        let register_end = self
            .register_base
            .checked_add(self.register_bytes)
            .ok_or(DeviceAuthorityError::InvalidSpec)?;
        let register_contained = self.windows.iter().flatten().any(|window| {
            let window_end = u64::from(window.page_count)
                .checked_mul(DEVICE_PAGE_BYTES)
                .and_then(|bytes| window.host_page_start.checked_add(bytes));
            window.host_page_start <= self.register_base
                && window_end.is_some_and(|end| register_end <= end)
        });
        if !register_contained {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        let mut i = 0;
        while i < self.windows.len() {
            if let Some(window) = self.windows[i] {
                let mut j = i + 1;
                while j < self.windows.len() {
                    if self.windows[j].is_some_and(|other| other.index == window.index) {
                        return Err(DeviceAuthorityError::InvalidSpec);
                    }
                    j += 1;
                }
            }
            i += 1;
        }
        Ok(self)
    }

    fn grants(self) -> [DeviceWindowGrant; DEVICE_WINDOW_LIMIT] {
        let mut out = [DeviceWindowGrant::unused(); DEVICE_WINDOW_LIMIT];
        let mut i = 0;
        while i < self.windows.len() {
            if let Some(window) = self.windows[i] {
                out[i] = window.grant();
            }
            i += 1;
        }
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BootstrapOwnerBinding {
    physical_device: PhysicalDeviceId,
    bootstrap_epoch: u64,
    queue_reservation_epoch: u64,
    resource_revision: u64,
    resource_digest: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BootstrapQuiescedBinding {
    owner: BootstrapOwnerBinding,
    transport: BootBlockQuiesceFact,
}

#[derive(Clone, Copy)]
enum PhysicalOwner {
    Unleased,
    BootstrapPrepared(BootstrapOwnerBinding),
    BootstrapOwned(BootstrapOwnerBinding),
    BootstrapQuiescing(BootstrapOwnerBinding),
    Quiesced(BootstrapQuiescedBinding),
    BootstrapSourceClosed(BootstrapQuiescedBinding),
    BootstrapQuarantined(BootstrapOwnerBinding),
    DriverLeased(DeviceLeaseId),
}

#[derive(Clone, Copy)]
struct PhysicalRecord {
    spec: PlatformDeviceSpec,
    owner: PhysicalOwner,
    last_operation: u64,
}

#[derive(Clone, Copy)]
enum PhysicalSlot {
    Vacant {
        next_generation: u32,
    },
    Live {
        generation: u32,
        record: PhysicalRecord,
    },
    Retired,
}

impl PhysicalSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LeaseBinding {
    physical_device: PhysicalDeviceId,
    workspace: WorkspaceResourceIdentity,
    lease_epoch: u64,
    interface_revision: u32,
    /// MMIO 与 device-domain DMA map/unmap operation 的单调 floor。只在同一 decision-hart gate
    /// 中、对应 operation 已成功保留后推进；释放 slot 后旧 lease generation
    /// 不能复活该 floor。
    last_gateway_operation: u64,
    /// Prepared/Live/Unmapped device-domain bindings all count as active. The exact binding
    /// ledger owns identities; this counter prevents lease stop/reuse from bypassing that ledger.
    active_dma_bindings: u32,
    /// Prepared/Live/Unmapped G-stage apertures remain lease uses until their terminal release.
    active_mmio_apertures: u32,
    interrupt: Option<InterruptLeaseState>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InterruptClaimPhase {
    Claimed,
    Delivered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingInterruptClaim {
    grant: DeviceInterruptClaimGrant,
    phase: InterruptClaimPhase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct InterruptLeaseState {
    route: DeviceInterruptRouteId,
    route_epoch: u64,
    last_claim_sequence: u64,
    pending: Option<PendingInterruptClaim>,
    last_completed: Option<DeviceInterruptClaimGrant>,
    quarantined: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedDmaDeviceLease {
    lease: DeviceLeaseId,
    lease_epoch: u64,
    workspace: WorkspaceResourceIdentity,
    isolation: DmaIsolation,
}

impl ResolvedDmaDeviceLease {
    pub const fn lease(self) -> DeviceLeaseId {
        self.lease
    }

    pub const fn lease_epoch(self) -> u64 {
        self.lease_epoch
    }

    pub const fn workspace(self) -> WorkspaceResourceIdentity {
        self.workspace
    }

    pub const fn isolation(self) -> DmaIsolation {
        self.isolation
    }
}

#[derive(Clone, Copy)]
enum LeaseSlot {
    Vacant {
        next_generation: u32,
    },
    Prepared {
        generation: u32,
        operation: DeviceGatewayOperationId,
        binding: LeaseBinding,
    },
    Live {
        generation: u32,
        acquire_operation: DeviceGatewayOperationId,
        binding: LeaseBinding,
    },
    Revoking {
        generation: u32,
        binding: LeaseBinding,
        revoke_operation: DeviceGatewayOperationId,
    },
    Revoked {
        generation: u32,
        binding: LeaseBinding,
        revoke_operation: DeviceGatewayOperationId,
    },
    /// Exact-idempotent terminal tombstone. The physical owner is already unleased, but the old
    /// tuple remains recoverable until a higher operation reuses this slot generation.
    Released {
        generation: u32,
        binding: LeaseBinding,
        revoke_operation: DeviceGatewayOperationId,
    },
    Retired,
}

impl LeaseSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreparedDeviceLease {
    pub lease: DeviceLeaseId,
    pub operation: DeviceGatewayOperationId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrepareLeaseOutcome {
    Prepared(PreparedDeviceLease),
    AlreadyCommitted(PhysicalDeviceLeaseGrant),
}

#[derive(Debug)]
#[must_use = "prepared bootstrap ownership must be activated or aborted"]
struct PreparedBootstrapOwnership {
    binding: BootstrapOwnerBinding,
}

#[derive(Debug)]
#[must_use = "a bootstrap quiesce transition must be committed or quarantined"]
struct BootstrapQuiesceTransition {
    binding: BootstrapOwnerBinding,
}

#[derive(Debug)]
#[must_use = "a preflighted quiesce commit must close queue backing or quarantine"]
struct PreparedBootstrapQuiesced {
    binding: BootstrapQuiescedBinding,
}

#[derive(Debug)]
#[must_use = "a preflighted source closure must commit after the source borrow closes"]
pub(crate) struct PreparedBootstrapSourceClosed {
    binding: BootstrapQuiescedBinding,
}

/// Exact physical-owner receipt minted only after the request journal, reset, QueueReady,
/// interrupt and DMA closure facts have all matched the BootstrapQuiescing owner.
#[derive(Debug)]
#[must_use = "a quiesced bootstrap device must feed source seal or formal driver handoff"]
pub(crate) struct BootstrapQuiescedReceipt {
    binding: BootstrapQuiescedBinding,
}

impl BootstrapQuiescedReceipt {
    pub(crate) const fn resource_digest(&self) -> [u8; 32] {
        self.binding.owner.resource_digest
    }

    pub(crate) const fn queue_reservation_epoch(&self) -> u64 {
        self.binding.transport.queue_reservation_epoch()
    }

    pub(crate) const fn last_retired_request_id(&self) -> u64 {
        self.binding.transport.last_retired_request_id()
    }
}

/// Live D124 bootstrap owner. Dropping this value resets the transport best-effort through the
/// inner adapter but intentionally leaves `PhysicalOwner::BootstrapOwned`; only an explicit,
/// successful closure may release the device for a formal driver lease.
#[must_use = "bootstrap device ownership must be explicitly closed before driver handoff"]
pub(crate) struct ProtectedBootBlockAdapter {
    binding: BootstrapOwnerBinding,
    adapter: Option<ReadyModernVirtioBlock<VolatileVirtioMmio>>,
    quiesce: Option<BootstrapQuiesceTransition>,
}

impl ProtectedBootBlockAdapter {
    pub(crate) fn resource_fact(&self) -> BootBlockResourceFact {
        self.adapter
            .as_ref()
            .expect("live bootstrap owner must retain its adapter")
            .resource_fact()
    }

    pub(crate) const fn bootstrap_epoch(&self) -> u64 {
        self.binding.bootstrap_epoch
    }

    pub(crate) const fn queue_reservation_epoch(&self) -> u64 {
        self.binding.queue_reservation_epoch
    }

    pub(crate) fn submit_boot_read(
        &mut self,
        authorized: &AuthorizedBootRead,
    ) -> Result<u64, BootBlockTransportError> {
        if self.quiesce.is_some() {
            return Err(BootBlockTransportError::QuiesceIncomplete);
        }
        self.adapter
            .as_mut()
            .ok_or(BootBlockTransportError::ResourceBusy)?
            .submit_authorized_read(authorized)
    }

    pub(crate) fn submit_boot_control_write(
        &mut self,
        authorized: &AuthorizedBootControlWrite<'_>,
    ) -> Result<u64, BootBlockTransportError> {
        if self.quiesce.is_some() {
            return Err(BootBlockTransportError::QuiesceIncomplete);
        }
        self.adapter
            .as_mut()
            .ok_or(BootBlockTransportError::ResourceBusy)?
            .submit_authorized_control_write(authorized)
    }

    pub(crate) fn submit_boot_control_flush(
        &mut self,
        authorized: &AuthorizedBootControlFlush,
    ) -> Result<u64, BootBlockTransportError> {
        if self.quiesce.is_some() {
            return Err(BootBlockTransportError::QuiesceIncomplete);
        }
        self.adapter
            .as_mut()
            .ok_or(BootBlockTransportError::ResourceBusy)?
            .submit_authorized_control_flush(authorized)
    }

    pub(crate) fn poll_boot_completion(
        &mut self,
        request_id: u64,
    ) -> Result<BootBlockPoll, BootBlockTransportError> {
        self.adapter
            .as_mut()
            .ok_or(BootBlockTransportError::ResourceBusy)?
            .poll_completion(request_id)
    }

    pub(crate) fn copy_boot_read(
        &self,
        request_id: u64,
        destination: &mut [u8],
    ) -> Result<(), BootBlockTransportError> {
        self.adapter
            .as_ref()
            .ok_or(BootBlockTransportError::ResourceBusy)?
            .copy_completed_read(request_id, destination)
    }

    pub(crate) fn retire_boot_completion(
        &mut self,
        request_id: u64,
    ) -> Result<BootBlockCompletion, BootBlockTransportError> {
        self.adapter
            .as_mut()
            .ok_or(BootBlockTransportError::ResourceBusy)?
            .retire_completion(request_id)
    }

    /// Publish BootstrapQuiescing before preventing new transport submissions. Existing work is
    /// retained in the journal and can only be polled/copied/retired through the methods below.
    pub(crate) fn begin_quiesce(&mut self) -> Result<(), BootBlockTransportError> {
        if self.quiesce.is_some() {
            return Ok(());
        }
        let transition = authority_mut()
            .and_then(|authority| authority.begin_bootstrap_quiesce(self.binding))
            .map_err(device_boot_error)?;
        let adapter = self
            .adapter
            .as_mut()
            .ok_or(BootBlockTransportError::ResourceBusy)?;
        if let Err(error) = adapter.begin_quiesce() {
            let _ = quarantine_live_bootstrap_owner(self.binding);
            return Err(error);
        }
        self.quiesce = Some(transition);
        Ok(())
    }

    pub(crate) fn finish_quiesce(
        &mut self,
    ) -> Result<BootstrapQuiescedReceipt, BootBlockTransportError> {
        let transition = self
            .quiesce
            .as_ref()
            .ok_or(BootBlockTransportError::QuiesceIncomplete)?;
        let transport = self
            .adapter
            .as_mut()
            .ok_or(BootBlockTransportError::ResourceBusy)?
            .prepare_quiesce_close()?;
        let prepared = authority_mut()
            .and_then(|authority| authority.preflight_bootstrap_quiesced(transition, transport))
            .map_err(device_boot_error)?;
        if let Err(error) = self
            .adapter
            .as_mut()
            .expect("quiesce preflight retained the exact adapter")
            .close_queue_after_quiesce()
        {
            let _ = quarantine_live_bootstrap_owner(self.binding);
            return Err(error);
        }
        let receipt = authority_mut()
            .expect("decision-hart quiesce preflight fixed authority access")
            .commit_bootstrap_quiesced(prepared);
        self.adapter = None;
        self.quiesce = None;
        Ok(receipt)
    }
}

impl Drop for ProtectedBootBlockAdapter {
    fn drop(&mut self) {
        let Some(adapter) = self.adapter.as_mut() else {
            return;
        };
        // Neither a successful best-effort reset nor object destruction is a D124 quiesce receipt.
        // Keep the exact physical owner fail-closed in quarantine until a future recovery authority
        // reconciles the reservation and DMA lifetime.
        let _ = adapter.reset_for_quarantine();
        let _ = quarantine_live_bootstrap_owner(self.binding);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceRevokeTicket {
    pub lease: DeviceLeaseId,
    pub operation: DeviceGatewayOperationId,
}

/// Trusted machine backend for the terminal half of one already claimed-and-masked interrupt.
/// Preflight must reject an unknown/still-asserted device reason; commit completes the exact
/// controller claim and cannot fail after the authority mutation gate has been entered.
pub(crate) trait DeviceInterruptCompletionBackend {
    fn preflight_complete(
        &self,
        interrupt_source: u32,
        claim: DeviceInterruptClaimGrant,
    ) -> Result<(), DeviceAuthorityError>;

    fn commit_complete(&mut self, interrupt_source: u32, claim: DeviceInterruptClaimGrant);
}

/// Trusted platform half of terminal Device teardown. `preflight_stop` may reserve controller or
/// queue state but cannot release the lease; after it succeeds `commit_stop` must quiesce/reset the
/// device, detach the route and consume any retained physical claim without failure.
pub(crate) trait DeviceHardwareStopBackend {
    type Prepared;

    fn preflight_stop(
        &mut self,
        spec: PlatformDeviceSpec,
        lease: DeviceLeaseId,
        lease_epoch: u64,
        route: Option<(DeviceInterruptRouteId, u64)>,
        pending: Option<DeviceInterruptClaimGrant>,
    ) -> Result<Self::Prepared, DeviceAuthorityError>;

    fn commit_stop(&mut self, prepared: Self::Prepared);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ResolvedMmioSource {
    lease: DeviceLeaseId,
    lease_epoch: u64,
    workspace: WorkspaceResourceIdentity,
    host_page_start: u64,
    page_count: u32,
    writable: bool,
}

/// G-stage backend 的最小事务接口。prepare 可以预留页表/ledger 资源但不得
/// 发布有效 PTE；成功后 commit/abort 必须不可失败。unmap 同样先全量
/// preflight，再在 commit 中清 PTE、执行 hfence.gvma，之后才返回 receipt。
pub trait GStageMmioBackend {
    fn prepare_map(
        &mut self,
        aperture: DeviceApertureId,
        workspace: WorkspaceResourceIdentity,
        gpa_base: u64,
        host_page_start: u64,
        page_count: u32,
        writable: bool,
    ) -> Result<(), DeviceAuthorityError>;
    fn commit_map(&mut self, aperture: DeviceApertureId);
    fn abort_map(&mut self, aperture: DeviceApertureId);
    fn preflight_unmap(&mut self, aperture: DeviceApertureId) -> Result<(), DeviceAuthorityError>;
    fn commit_unmap(&mut self, aperture: DeviceApertureId);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MmioApertureRecord {
    aperture: DeviceApertureId,
    lease: DeviceLeaseId,
    lease_epoch: u64,
    workspace: WorkspaceResourceIdentity,
    operation: DeviceGatewayOperationId,
    window_index: u16,
    window_offset: u64,
    host_page_start: u64,
    gpa_base: u64,
    page_count: u32,
    writable: bool,
}

impl MmioApertureRecord {
    fn grant(self) -> DeviceMmioApertureGrant {
        DeviceMmioApertureGrant::new(
            self.aperture,
            self.lease,
            self.lease_epoch,
            self.workspace,
            self.operation,
            self.gpa_base,
            self.page_count,
            self.writable,
        )
        .expect("validated aperture record must form a grant")
    }

    fn bytes(self) -> u64 {
        self.page_count as u64 * DEVICE_PAGE_BYTES
    }
}

#[derive(Clone, Copy)]
enum MmioApertureSlot {
    Vacant {
        next_generation: u32,
    },
    Prepared(MmioApertureRecord),
    Live(MmioApertureRecord),
    Unmapped {
        record: MmioApertureRecord,
        receipt: DeviceMmioUnmapReceipt,
    },
    /// 幂等 terminal tombstone；不再占 guest/host physical range，但保留到同一受信 caller
    /// 已开始更高 operation 时才允许 slot generation 推进。
    Aborted(MmioApertureRecord),
    Released {
        record: MmioApertureRecord,
        receipt: DeviceMmioUnmapReceipt,
    },
    Retired,
}

impl MmioApertureSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }

    const fn active_record(self) -> Option<MmioApertureRecord> {
        match self {
            Self::Prepared(record) | Self::Live(record) | Self::Unmapped { record, .. } => {
                Some(record)
            }
            Self::Vacant { .. } | Self::Aborted(_) | Self::Released { .. } | Self::Retired => None,
        }
    }

    const fn any_record(self) -> Option<MmioApertureRecord> {
        match self {
            Self::Prepared(record)
            | Self::Live(record)
            | Self::Unmapped { record, .. }
            | Self::Aborted(record)
            | Self::Released { record, .. } => Some(record),
            Self::Vacant { .. } | Self::Retired => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreparedMmioAperture {
    pub aperture: DeviceApertureId,
    pub operation: DeviceGatewayOperationId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrepareMmioApertureOutcome {
    Prepared(PreparedMmioAperture),
    AlreadyCommitted(DeviceMmioApertureGrant),
    TerminalAborted,
}

/// HiveBase 的 bounded MMIO aperture authority。guest-physical first-fit 只比较同一
/// WorkspaceResourceIdentity；不同 workspace 的 G-stage 地址空间可以安全复用
/// 同一 guest-physical 数值。host-physical address 只保存在 private record/backend，
/// grant 永不携带。
pub struct MmioApertureAuthority<const APERTURES: usize> {
    profile: KernelDeviceApertureProfile,
    slots: [MmioApertureSlot; APERTURES],
}

impl<const APERTURES: usize> MmioApertureAuthority<APERTURES> {
    pub const fn new(profile: KernelDeviceApertureProfile) -> Self {
        assert!(APERTURES <= u32::MAX as usize);
        Self {
            profile,
            slots: [MmioApertureSlot::fresh(); APERTURES],
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare<const DEVICES: usize, const LEASES: usize, B: GStageMmioBackend>(
        &mut self,
        devices: &mut PhysicalDeviceAuthority<DEVICES, LEASES>,
        backend: &mut B,
        lease: DeviceLeaseId,
        workspace: WorkspaceResourceIdentity,
        window_index: u16,
        window_offset: u64,
        length: u64,
        writable: bool,
        operation: DeviceGatewayOperationId,
    ) -> Result<PrepareMmioApertureOutcome, DeviceAuthorityError> {
        if let Some(existing) = self.slots.iter().find_map(|slot| match *slot {
            MmioApertureSlot::Prepared(record)
            | MmioApertureSlot::Live(record)
            | MmioApertureSlot::Aborted(record)
                if record.lease == lease && record.operation == operation =>
            {
                Some((*slot, record))
            }
            _ => None,
        }) {
            let (slot, record) = existing;
            let exact = record.workspace == workspace
                && record.window_index == window_index
                && record.window_offset == window_offset
                && record.bytes() == length
                && record.writable == writable;
            if !exact {
                return Err(DeviceAuthorityError::StaleOperation);
            }
            return match slot {
                MmioApertureSlot::Prepared(_) => {
                    Ok(PrepareMmioApertureOutcome::Prepared(PreparedMmioAperture {
                        aperture: record.aperture,
                        operation,
                    }))
                }
                MmioApertureSlot::Live(_) => {
                    Ok(PrepareMmioApertureOutcome::AlreadyCommitted(record.grant()))
                }
                MmioApertureSlot::Aborted(_) => Ok(PrepareMmioApertureOutcome::TerminalAborted),
                _ => unreachable!(),
            };
        }
        if operation.raw() <= devices.gateway_operation_floor(lease)? {
            return Err(DeviceAuthorityError::StaleOperation);
        }
        devices.preflight_mmio_aperture_capacity(lease)?;
        let source = devices.resolve_mmio_source(
            lease,
            workspace,
            window_index,
            window_offset,
            length,
            writable,
        )?;
        if self
            .slots
            .iter()
            .filter_map(|slot| slot.active_record())
            .any(|record| {
                record.lease == lease
                    && ranges_overlap_u64(
                        record.host_page_start,
                        record.bytes(),
                        source.host_page_start,
                        length,
                    )
            })
        {
            return Err(DeviceAuthorityError::AlreadyLeased);
        }
        let gpa_base = self.reserve_gpa(workspace, length)?;
        let (slot, generation) = self.reserve_slot()?;
        let aperture = DeviceApertureId::new(slot as u32, generation)
            .ok_or(DeviceAuthorityError::GenerationRetired)?;
        backend.prepare_map(
            aperture,
            workspace,
            gpa_base,
            source.host_page_start,
            source.page_count,
            writable,
        )?;
        let record = MmioApertureRecord {
            aperture,
            lease,
            lease_epoch: source.lease_epoch,
            workspace,
            operation,
            window_index,
            window_offset,
            host_page_start: source.host_page_start,
            gpa_base,
            page_count: source.page_count,
            writable,
        };
        devices.commit_mmio_aperture_operation(lease, operation);
        self.slots[slot] = MmioApertureSlot::Prepared(record);
        Ok(PrepareMmioApertureOutcome::Prepared(PreparedMmioAperture {
            aperture,
            operation,
        }))
    }

    pub fn commit<B: GStageMmioBackend>(
        &mut self,
        backend: &mut B,
        prepared: PreparedMmioAperture,
    ) -> Result<DeviceMmioApertureGrant, DeviceAuthorityError> {
        let slot = self.locate(prepared.aperture)?;
        match self.slots[slot] {
            MmioApertureSlot::Prepared(record) if record.operation == prepared.operation => {
                backend.commit_map(prepared.aperture);
                self.slots[slot] = MmioApertureSlot::Live(record);
                Ok(record.grant())
            }
            MmioApertureSlot::Live(record) if record.operation == prepared.operation => {
                Ok(record.grant())
            }
            _ => Err(DeviceAuthorityError::WrongState),
        }
    }

    pub fn abort<const DEVICES: usize, const LEASES: usize, B: GStageMmioBackend>(
        &mut self,
        devices: &mut PhysicalDeviceAuthority<DEVICES, LEASES>,
        backend: &mut B,
        prepared: PreparedMmioAperture,
    ) -> Result<(), DeviceAuthorityError> {
        let slot = self.locate(prepared.aperture)?;
        match self.slots[slot] {
            MmioApertureSlot::Prepared(record) if record.operation == prepared.operation => {
                backend.abort_map(prepared.aperture);
                devices.release_mmio_aperture(record.lease);
                self.slots[slot] = MmioApertureSlot::Aborted(record);
                Ok(())
            }
            MmioApertureSlot::Aborted(record) if record.operation == prepared.operation => Ok(()),
            _ => Err(DeviceAuthorityError::WrongState),
        }
    }

    pub fn unmap<const DEVICES: usize, const LEASES: usize, B: GStageMmioBackend>(
        &mut self,
        devices: &mut PhysicalDeviceAuthority<DEVICES, LEASES>,
        backend: &mut B,
        aperture: DeviceApertureId,
        operation: DeviceGatewayOperationId,
    ) -> Result<DeviceMmioUnmapReceipt, DeviceAuthorityError> {
        let slot = self.locate(aperture)?;
        match self.slots[slot] {
            MmioApertureSlot::Unmapped { record, receipt }
                if record.aperture == aperture && receipt.unmap_operation() == operation =>
            {
                return Ok(receipt);
            }
            MmioApertureSlot::Released { record, receipt }
                if record.aperture == aperture && receipt.unmap_operation() == operation =>
            {
                return Ok(receipt);
            }
            _ => {}
        }
        let record = match self.slots[slot] {
            MmioApertureSlot::Live(record) => record,
            _ => return Err(DeviceAuthorityError::WrongState),
        };
        if operation.raw() <= devices.gateway_operation_floor(record.lease)? {
            return Err(DeviceAuthorityError::StaleOperation);
        }
        let receipt = DeviceMmioUnmapReceipt::new(
            aperture,
            record.lease,
            record.lease_epoch,
            record.operation,
            operation,
        )
        .ok_or(DeviceAuthorityError::StaleOperation)?;
        backend.preflight_unmap(aperture)?;
        backend.commit_unmap(aperture);
        devices.commit_gateway_operation(record.lease, operation);
        self.slots[slot] = MmioApertureSlot::Unmapped { record, receipt };
        Ok(receipt)
    }

    /// kernel 已持有 VsDetached token 后确认消费 HS receipt。Released tombstone
    /// 让丢失回复的相同调用可幂等重试；只有更高 operation 开始时才可回收 slot。
    pub fn release<const DEVICES: usize, const LEASES: usize>(
        &mut self,
        devices: &mut PhysicalDeviceAuthority<DEVICES, LEASES>,
        receipt: DeviceMmioUnmapReceipt,
    ) -> Result<(), DeviceAuthorityError> {
        let slot = self.locate(receipt.aperture())?;
        match self.slots[slot] {
            MmioApertureSlot::Unmapped {
                record,
                receipt: found,
            } if found == receipt
                && record.lease == receipt.lease()
                && record.lease_epoch == receipt.lease_epoch() =>
            {
                devices.release_mmio_aperture(record.lease);
                self.slots[slot] = MmioApertureSlot::Released { record, receipt };
                Ok(())
            }
            MmioApertureSlot::Released { receipt: found, .. } if found == receipt => Ok(()),
            _ => Err(DeviceAuthorityError::WrongState),
        }
    }

    fn reserve_gpa(
        &self,
        workspace: WorkspaceResourceIdentity,
        length: u64,
    ) -> Result<u64, DeviceAuthorityError> {
        if length == 0 || length % DEVICE_PAGE_BYTES != 0 {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        let mut candidate = self.profile.start();
        // 每轮至少越过一个有界 active record；APERTURES+1 次足以证明
        // first-fit 或 exhaustion，不扫描整个 guest-physical 页数空间。
        for _ in 0..=APERTURES {
            let end = candidate
                .checked_add(length)
                .ok_or(DeviceAuthorityError::InvalidSpec)?;
            if end > self.profile.end() {
                return Err(DeviceAuthorityError::ResourceExhausted);
            }
            let mut next = candidate;
            for record in self.slots.iter().filter_map(|slot| slot.active_record()) {
                if record.workspace == workspace
                    && ranges_overlap_u64(candidate, length, record.gpa_base, record.bytes())
                {
                    next = next.max(
                        record
                            .gpa_base
                            .checked_add(record.bytes())
                            .ok_or(DeviceAuthorityError::InvalidSpec)?,
                    );
                }
            }
            if next == candidate {
                return Ok(candidate);
            }
            candidate = next;
        }
        Err(DeviceAuthorityError::ResourceExhausted)
    }

    fn reserve_slot(&self) -> Result<(usize, u32), DeviceAuthorityError> {
        if let Some((slot, generation)) =
            self.slots
                .iter()
                .enumerate()
                .find_map(|(slot, value)| match value {
                    MmioApertureSlot::Vacant { next_generation } => Some((slot, *next_generation)),
                    _ => None,
                })
        {
            return Ok((slot, generation));
        }
        self.slots
            .iter()
            .enumerate()
            .find_map(|(slot, value)| {
                let generation = match value {
                    MmioApertureSlot::Aborted(record)
                    | MmioApertureSlot::Released { record, .. } => {
                        record.aperture.generation().checked_add(1)?
                    }
                    _ => return None,
                };
                Some((slot, generation))
            })
            .ok_or(DeviceAuthorityError::ResourceExhausted)
    }

    fn locate(&self, aperture: DeviceApertureId) -> Result<usize, DeviceAuthorityError> {
        let slot = aperture.slot() as usize;
        let found = self
            .slots
            .get(slot)
            .and_then(|slot| slot.any_record())
            .map(|record| record.aperture);
        if found == Some(aperture) {
            Ok(slot)
        } else {
            Err(DeviceAuthorityError::InvalidLease)
        }
    }
}

pub const DMA_BACKING_PAGE_LIMIT: usize = 16;

/// VS kernel resident authority 已解析的单页 backing input。guest-physical address 只在
/// 私有 gateway/backend 内流动；backend 从 workspace+address 解析 host-physical extent
/// owner，调用者不能直接提供 host-physical address。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaBackingPage {
    gpa: u64,
    backing_operation: u64,
}

impl DmaBackingPage {
    pub const fn new(gpa: u64, backing_operation: u64) -> Option<Self> {
        if gpa % DEVICE_PAGE_BYTES != 0 || backing_operation == 0 {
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

/// physical immobility backend。prepare 必须从 exact
/// `(WorkspaceResourceIdentity, guest-physical address, backing_operation)` 重新解析 live
/// backing，预留 physical page/extent，并拒绝不同 resource workspace 最终解析到同一
/// host-physical page 的别名；authority 自身只能在一个 G-stage 地址空间内按
/// guest-physical address 判重。prepare 后不能允许迁移或
/// hot-unplug 先于 commit；commit/abort 在成功 prepare 后不可失败。unpin 先完整
/// preflight，再机械清 pin state。host-physical address 永不返回 authority/grant。
pub trait DmaBackingPinBackend {
    fn prepare_pin(
        &mut self,
        pin: DmaBackingPinId,
        workspace: WorkspaceResourceIdentity,
        pages: &[DmaBackingPage],
    ) -> Result<(), DeviceAuthorityError>;
    fn commit_pin(&mut self, pin: DmaBackingPinId);
    fn abort_pin(&mut self, pin: DmaBackingPinId);
    fn preflight_unpin(&self, pin: DmaBackingPinId) -> Result<(), DeviceAuthorityError>;
    fn commit_unpin(&mut self, pin: DmaBackingPinId);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DmaBackingRecord {
    pin: DmaBackingPinId,
    workspace: WorkspaceResourceIdentity,
    pin_operation: DeviceGatewayOperationId,
    page_count: usize,
    page_set_digest: [u8; 32],
    kind: PinnedDmaKind,
    allowed_direction: DmaDirection,
    device_binding: Option<DmaDeviceBindingId>,
    pages: [Option<DmaBackingPage>; DMA_BACKING_PAGE_LIMIT],
}

impl DmaBackingRecord {
    fn grant(self) -> DmaBackingPinGrant {
        DmaBackingPinGrant::new(
            self.pin,
            self.workspace,
            self.page_count as u16,
            self.page_set_digest,
            self.kind,
            self.allowed_direction,
            self.pin_operation,
        )
        .expect("validated DMA backing record must form a grant")
    }

    fn exact_pages(self, pages: &[DmaBackingPage]) -> bool {
        self.page_count == pages.len()
            && self.pages[..self.page_count]
                .iter()
                .copied()
                .eq(pages.iter().copied().map(Some))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedDmaDeviceBacking {
    backing: DmaBackingPinId,
    workspace: WorkspaceResourceIdentity,
    pin_operation: DeviceGatewayOperationId,
    backing_offset: u64,
    length: u64,
    kind: PinnedDmaKind,
    allowed_direction: DmaDirection,
    page_count: usize,
    pages: [Option<DmaBackingPage>; DMA_BACKING_PAGE_LIMIT],
}

impl ResolvedDmaDeviceBacking {
    pub const fn backing(self) -> DmaBackingPinId {
        self.backing
    }

    pub const fn workspace(self) -> WorkspaceResourceIdentity {
        self.workspace
    }

    pub const fn backing_offset(self) -> u64 {
        self.backing_offset
    }

    pub const fn pin_operation(self) -> DeviceGatewayOperationId {
        self.pin_operation
    }

    pub const fn length(self) -> u64 {
        self.length
    }

    pub const fn kind(self) -> PinnedDmaKind {
        self.kind
    }

    pub const fn allowed_direction(self) -> DmaDirection {
        self.allowed_direction
    }

    pub const fn page_count(self) -> usize {
        self.page_count
    }

    pub fn page(self, index: usize) -> Option<DmaBackingPage> {
        self.pages.get(index).copied().flatten()
    }
}

#[derive(Clone, Copy)]
enum DmaBackingSlot {
    Vacant {
        next_generation: u32,
    },
    Prepared(DmaBackingRecord),
    Live(DmaBackingRecord),
    Unpinned {
        record: DmaBackingRecord,
        grant: DmaBackingUnpinGrant,
    },
    Aborted(DmaBackingRecord),
    Released {
        record: DmaBackingRecord,
        grant: DmaBackingUnpinGrant,
    },
    Retired,
}

impl DmaBackingSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }

    const fn active_record(self) -> Option<DmaBackingRecord> {
        match self {
            Self::Prepared(record) | Self::Live(record) => Some(record),
            Self::Vacant { .. }
            | Self::Unpinned { .. }
            | Self::Aborted(_)
            | Self::Released { .. }
            | Self::Retired => None,
        }
    }

    const fn any_record(self) -> Option<DmaBackingRecord> {
        match self {
            Self::Prepared(record)
            | Self::Live(record)
            | Self::Unpinned { record, .. }
            | Self::Aborted(record)
            | Self::Released { record, .. } => Some(record),
            Self::Vacant { .. } | Self::Retired => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WorkspaceDmaOperationFloor {
    workspace: WorkspaceResourceIdentity,
    last_operation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreparedDmaBackingPin {
    pub pin: DmaBackingPinId,
    pub operation: DeviceGatewayOperationId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrepareDmaBackingOutcome {
    Prepared(PreparedDmaBackingPin),
    AlreadyCommitted(DmaBackingPinGrant),
    TerminalAborted(DmaBackingPinId),
}

/// HiveBase bounded physical backing-pin authority。operation floor 按 exact
/// WorkspaceResourceIdentity 保存，即使 pin slot 已释放也不能重放旧操作。
pub struct DmaBackingPinAuthority<const PINS: usize, const WORKSPACES: usize> {
    slots: [DmaBackingSlot; PINS],
    floors: [Option<WorkspaceDmaOperationFloor>; WORKSPACES],
}

impl<const PINS: usize, const WORKSPACES: usize> DmaBackingPinAuthority<PINS, WORKSPACES> {
    pub const fn new() -> Self {
        assert!(PINS <= u32::MAX as usize);
        Self {
            slots: [DmaBackingSlot::fresh(); PINS],
            floors: [None; WORKSPACES],
        }
    }

    pub fn prepare<B: DmaBackingPinBackend>(
        &mut self,
        backend: &mut B,
        workspace: WorkspaceResourceIdentity,
        pages: &[DmaBackingPage],
        page_set_digest: [u8; 32],
        kind: PinnedDmaKind,
        allowed_direction: DmaDirection,
        operation: DeviceGatewayOperationId,
    ) -> Result<PrepareDmaBackingOutcome, DeviceAuthorityError> {
        if pages.is_empty() || pages.len() > DMA_BACKING_PAGE_LIMIT {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        for (index, page) in pages.iter().copied().enumerate() {
            if pages[..index]
                .iter()
                .any(|previous| previous.gpa == page.gpa)
            {
                return Err(DeviceAuthorityError::InvalidSpec);
            }
        }
        if let Some(existing) = self.slots.iter().find_map(|slot| {
            slot.any_record()
                .filter(|record| record.workspace == workspace && record.pin_operation == operation)
                .map(|record| (*slot, record))
        }) {
            let (slot, record) = existing;
            if record.page_set_digest != page_set_digest
                || record.kind != kind
                || record.allowed_direction != allowed_direction
                || !record.exact_pages(pages)
            {
                return Err(DeviceAuthorityError::StaleOperation);
            }
            return match slot {
                DmaBackingSlot::Prepared(_) => {
                    Ok(PrepareDmaBackingOutcome::Prepared(PreparedDmaBackingPin {
                        pin: record.pin,
                        operation,
                    }))
                }
                DmaBackingSlot::Live(_) => {
                    Ok(PrepareDmaBackingOutcome::AlreadyCommitted(record.grant()))
                }
                DmaBackingSlot::Unpinned { .. }
                | DmaBackingSlot::Aborted(_)
                | DmaBackingSlot::Released { .. } => {
                    Ok(PrepareDmaBackingOutcome::TerminalAborted(record.pin))
                }
                DmaBackingSlot::Vacant { .. } | DmaBackingSlot::Retired => unreachable!(),
            };
        }
        let floor_slot = self.preflight_floor(workspace, operation)?;
        if self
            .slots
            .iter()
            .filter_map(|slot| slot.active_record())
            .any(|record| {
                record.workspace == workspace
                    && record.pages[..record.page_count]
                        .iter()
                        .flatten()
                        .any(|page| pages.iter().any(|candidate| candidate.gpa == page.gpa))
            })
        {
            return Err(DeviceAuthorityError::AlreadyLeased);
        }
        let (slot, generation) = self.reserve_dma_pin_slot()?;
        let pin = DmaBackingPinId::new(slot as u32, generation)
            .ok_or(DeviceAuthorityError::GenerationRetired)?;
        backend.prepare_pin(pin, workspace, pages)?;
        let mut stored = [None; DMA_BACKING_PAGE_LIMIT];
        for (index, page) in pages.iter().copied().enumerate() {
            stored[index] = Some(page);
        }
        let record = DmaBackingRecord {
            pin,
            workspace,
            pin_operation: operation,
            page_count: pages.len(),
            page_set_digest,
            kind,
            allowed_direction,
            device_binding: None,
            pages: stored,
        };
        self.commit_floor(floor_slot, workspace, operation);
        self.slots[slot] = DmaBackingSlot::Prepared(record);
        Ok(PrepareDmaBackingOutcome::Prepared(PreparedDmaBackingPin {
            pin,
            operation,
        }))
    }

    pub fn commit<B: DmaBackingPinBackend>(
        &mut self,
        backend: &mut B,
        prepared: PreparedDmaBackingPin,
    ) -> Result<DmaBackingPinGrant, DeviceAuthorityError> {
        let slot = self.locate_dma_pin(prepared.pin)?;
        match self.slots[slot] {
            DmaBackingSlot::Prepared(record) if record.pin_operation == prepared.operation => {
                backend.commit_pin(prepared.pin);
                self.slots[slot] = DmaBackingSlot::Live(record);
                Ok(record.grant())
            }
            DmaBackingSlot::Live(record) if record.pin_operation == prepared.operation => {
                Ok(record.grant())
            }
            _ => Err(DeviceAuthorityError::WrongState),
        }
    }

    pub fn abort<B: DmaBackingPinBackend>(
        &mut self,
        backend: &mut B,
        prepared: PreparedDmaBackingPin,
    ) -> Result<(), DeviceAuthorityError> {
        let slot = self.locate_dma_pin(prepared.pin)?;
        match self.slots[slot] {
            DmaBackingSlot::Prepared(record) if record.pin_operation == prepared.operation => {
                backend.abort_pin(prepared.pin);
                self.slots[slot] = DmaBackingSlot::Aborted(record);
                Ok(())
            }
            DmaBackingSlot::Aborted(record) if record.pin_operation == prepared.operation => Ok(()),
            _ => Err(DeviceAuthorityError::WrongState),
        }
    }

    fn resolve_device_binding(
        &self,
        backing: DmaBackingPinId,
        workspace: WorkspaceResourceIdentity,
        backing_offset: u64,
        length: u64,
        direction: DmaDirection,
    ) -> Result<ResolvedDmaDeviceBacking, DeviceAuthorityError> {
        if length == 0 || backing_offset % DEVICE_PAGE_BYTES != 0 || length % DEVICE_PAGE_BYTES != 0
        {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        let slot = self.locate_dma_pin(backing)?;
        let record = match self.slots[slot] {
            DmaBackingSlot::Live(record) if record.device_binding.is_none() => record,
            _ => return Err(DeviceAuthorityError::WrongState),
        };
        let end = backing_offset
            .checked_add(length)
            .ok_or(DeviceAuthorityError::InvalidSpec)?;
        let total = (record.page_count as u64)
            .checked_mul(DEVICE_PAGE_BYTES)
            .ok_or(DeviceAuthorityError::InvalidSpec)?;
        if record.workspace != workspace
            || end > total
            || !record.allowed_direction.allows(direction)
        {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        let first = usize::try_from(backing_offset / DEVICE_PAGE_BYTES)
            .map_err(|_| DeviceAuthorityError::InvalidSpec)?;
        let page_count = usize::try_from(length / DEVICE_PAGE_BYTES)
            .map_err(|_| DeviceAuthorityError::InvalidSpec)?;
        let last = first
            .checked_add(page_count)
            .filter(|last| *last <= record.page_count)
            .ok_or(DeviceAuthorityError::InvalidSpec)?;
        let mut pages = [None; DMA_BACKING_PAGE_LIMIT];
        pages[..page_count].copy_from_slice(&record.pages[first..last]);
        Ok(ResolvedDmaDeviceBacking {
            backing,
            workspace,
            pin_operation: record.pin_operation,
            backing_offset,
            length,
            kind: record.kind,
            allowed_direction: record.allowed_direction,
            page_count,
            pages,
        })
    }

    fn commit_device_binding(
        &mut self,
        source: ResolvedDmaDeviceBacking,
        binding: DmaDeviceBindingId,
    ) {
        let slot = self
            .locate_dma_pin(source.backing)
            .expect("binding preflight fixed exact backing generation");
        let DmaBackingSlot::Live(record) = &mut self.slots[slot] else {
            unreachable!("device binding requires a live backing pin")
        };
        assert_eq!(record.workspace, source.workspace);
        assert_eq!(record.pin_operation, source.pin_operation);
        assert_eq!(record.kind, source.kind);
        assert_eq!(record.allowed_direction, source.allowed_direction);
        assert!(record.device_binding.is_none());
        record.device_binding = Some(binding);
    }

    fn release_device_binding(&mut self, backing: DmaBackingPinId, binding: DmaDeviceBindingId) {
        let slot = self
            .locate_dma_pin(backing)
            .expect("binding release fixed exact backing generation");
        let DmaBackingSlot::Live(record) = &mut self.slots[slot] else {
            unreachable!("device binding release requires a live backing pin")
        };
        assert_eq!(record.device_binding, Some(binding));
        record.device_binding = None;
    }

    pub fn unpin<B: DmaBackingPinBackend>(
        &mut self,
        backend: &mut B,
        pin: DmaBackingPinId,
        operation: DeviceGatewayOperationId,
    ) -> Result<DmaBackingUnpinGrant, DeviceAuthorityError> {
        let slot = self.locate_dma_pin(pin)?;
        match self.slots[slot] {
            DmaBackingSlot::Unpinned { grant, .. } | DmaBackingSlot::Released { grant, .. }
                if grant.unpin_operation() == operation =>
            {
                return Ok(grant);
            }
            _ => {}
        }
        let record = match self.slots[slot] {
            DmaBackingSlot::Live(record) if record.device_binding.is_none() => record,
            _ => return Err(DeviceAuthorityError::WrongState),
        };
        let floor_slot = self.preflight_floor(record.workspace, operation)?;
        let grant = DmaBackingUnpinGrant::new(
            pin,
            record.workspace,
            record.page_set_digest,
            record.pin_operation,
            operation,
        )
        .ok_or(DeviceAuthorityError::StaleOperation)?;
        backend.preflight_unpin(pin)?;
        backend.commit_unpin(pin);
        self.commit_floor(floor_slot, record.workspace, operation);
        self.slots[slot] = DmaBackingSlot::Unpinned { record, grant };
        Ok(grant)
    }

    /// kernel 已消费 exact unpin grant 并释放 resident pin attachment 后，才允许
    /// terminal slot reuse。Released tombstone 保留幂等观察；更高 operation 可复用。
    pub fn release_unpinned(
        &mut self,
        grant: DmaBackingUnpinGrant,
    ) -> Result<(), DeviceAuthorityError> {
        let slot = self.locate_dma_pin(grant.backing())?;
        match self.slots[slot] {
            DmaBackingSlot::Unpinned {
                record,
                grant: found,
            } if found == grant && record.workspace == grant.workspace() => {
                self.slots[slot] = DmaBackingSlot::Released { record, grant };
                Ok(())
            }
            DmaBackingSlot::Released { grant: found, .. } if found == grant => Ok(()),
            _ => Err(DeviceAuthorityError::WrongState),
        }
    }

    /// Private gateway closure that reconstructs the exact unpin grant from the HS tombstone.
    /// The caller supplies only generational identities; workspace and digest remain authoritative
    /// in this ledger and therefore do not need a lossy register encoding.
    pub fn release_unpinned_by_identity(
        &mut self,
        backing: DmaBackingPinId,
        workspace: WorkspaceResourceIdentity,
        pin_operation: DeviceGatewayOperationId,
        unpin_operation: DeviceGatewayOperationId,
    ) -> Result<(), DeviceAuthorityError> {
        let slot = self.locate_dma_pin(backing)?;
        let grant = match self.slots[slot] {
            DmaBackingSlot::Unpinned { record, grant }
            | DmaBackingSlot::Released { record, grant }
                if record.workspace == workspace
                    && record.pin_operation == pin_operation
                    && grant.unpin_operation() == unpin_operation =>
            {
                grant
            }
            _ => return Err(DeviceAuthorityError::WrongState),
        };
        self.release_unpinned(grant)
    }

    fn preflight_floor(
        &self,
        workspace: WorkspaceResourceIdentity,
        operation: DeviceGatewayOperationId,
    ) -> Result<usize, DeviceAuthorityError> {
        if let Some((slot, floor)) =
            self.floors
                .iter()
                .enumerate()
                .find_map(|(slot, floor)| match floor {
                    Some(floor) if floor.workspace == workspace => Some((slot, *floor)),
                    _ => None,
                })
        {
            return if operation.raw() > floor.last_operation {
                Ok(slot)
            } else {
                Err(DeviceAuthorityError::StaleOperation)
            };
        }
        self.floors
            .iter()
            .position(Option::is_none)
            .ok_or(DeviceAuthorityError::ResourceExhausted)
    }

    fn commit_floor(
        &mut self,
        slot: usize,
        workspace: WorkspaceResourceIdentity,
        operation: DeviceGatewayOperationId,
    ) {
        debug_assert!(self.floors[slot].is_none_or(|floor| {
            floor.workspace == workspace && operation.raw() > floor.last_operation
        }));
        self.floors[slot] = Some(WorkspaceDmaOperationFloor {
            workspace,
            last_operation: operation.raw(),
        });
    }

    fn reserve_dma_pin_slot(&self) -> Result<(usize, u32), DeviceAuthorityError> {
        if let Some(result) = self
            .slots
            .iter()
            .enumerate()
            .find_map(|(slot, value)| match value {
                DmaBackingSlot::Vacant { next_generation } => Some((slot, *next_generation)),
                _ => None,
            })
        {
            return Ok(result);
        }
        self.slots
            .iter()
            .enumerate()
            .find_map(|(slot, value)| {
                let generation = match value {
                    DmaBackingSlot::Aborted(record) | DmaBackingSlot::Released { record, .. } => {
                        record.pin.generation().checked_add(1)?
                    }
                    _ => return None,
                };
                Some((slot, generation))
            })
            .ok_or(DeviceAuthorityError::ResourceExhausted)
    }

    fn locate_dma_pin(&self, pin: DmaBackingPinId) -> Result<usize, DeviceAuthorityError> {
        let slot = pin.slot() as usize;
        if self
            .slots
            .get(slot)
            .and_then(|slot| slot.any_record())
            .is_some_and(|record| record.pin == pin)
        {
            Ok(slot)
        } else {
            Err(DeviceAuthorityError::InvalidLease)
        }
    }
}

impl<const PINS: usize, const WORKSPACES: usize> Default
    for DmaBackingPinAuthority<PINS, WORKSPACES>
{
    fn default() -> Self {
        Self::new()
    }
}

/// Private IOMMU/no-IOMMU mapping mechanism. For `NoIommuBounce`, `prepare_binding` must reject
/// any source that is not an isolated, physically fixed and device-contiguous SYSTEM-driver bounce
/// window. The returned address is descriptor data scoped to `binding`, never mapping authority.
pub trait DmaDeviceBindingBackend {
    fn prepare_binding(
        &mut self,
        binding: DmaDeviceBindingId,
        lease: ResolvedDmaDeviceLease,
        backing: ResolvedDmaDeviceBacking,
        direction: DmaDirection,
    ) -> Result<DmaDeviceAddress, DeviceAuthorityError>;
    fn commit_binding(&mut self, binding: DmaDeviceBindingId);
    fn abort_binding(&mut self, binding: DmaDeviceBindingId);
    fn preflight_unmap(&self, binding: DmaDeviceBindingId) -> Result<(), DeviceAuthorityError>;
    fn commit_unmap(&mut self, binding: DmaDeviceBindingId);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DmaDeviceBindingRecord {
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

impl DmaDeviceBindingRecord {
    fn grant(self) -> DmaDeviceBindingGrant {
        DmaDeviceBindingGrant::new(
            self.binding,
            self.lease,
            self.lease_epoch,
            self.workspace,
            self.backing,
            self.backing_offset,
            self.length,
            self.direction,
            self.mapping_operation,
            self.device_address,
        )
        .expect("validated DMA device binding must form a shared grant")
    }

    #[allow(clippy::too_many_arguments)]
    fn matches(
        self,
        lease: DeviceLeaseId,
        workspace: WorkspaceResourceIdentity,
        backing: DmaBackingPinId,
        backing_offset: u64,
        length: u64,
        direction: DmaDirection,
        operation: DeviceGatewayOperationId,
    ) -> bool {
        self.lease == lease
            && self.workspace == workspace
            && self.backing == backing
            && self.backing_offset == backing_offset
            && self.length == length
            && self.direction == direction
            && self.mapping_operation == operation
    }
}

#[derive(Clone, Copy)]
enum DmaDeviceBindingSlot {
    Vacant {
        next_generation: u32,
    },
    Prepared(DmaDeviceBindingRecord),
    Live(DmaDeviceBindingRecord),
    Unmapped {
        record: DmaDeviceBindingRecord,
        receipt: DmaDeviceUnmapReceipt,
    },
    Aborted(DmaDeviceBindingRecord),
    Released {
        record: DmaDeviceBindingRecord,
        receipt: DmaDeviceUnmapReceipt,
    },
    Retired,
}

impl DmaDeviceBindingSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }

    const fn record(self) -> Option<DmaDeviceBindingRecord> {
        match self {
            Self::Prepared(record)
            | Self::Live(record)
            | Self::Unmapped { record, .. }
            | Self::Aborted(record)
            | Self::Released { record, .. } => Some(record),
            Self::Vacant { .. } | Self::Retired => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreparedDmaDeviceBinding {
    pub binding: DmaDeviceBindingId,
    pub operation: DeviceGatewayOperationId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrepareDmaDeviceBindingOutcome {
    Prepared(PreparedDmaDeviceBinding),
    AlreadyCommitted(DmaDeviceBindingGrant),
    TerminalAborted,
}

/// Bounded HS truth for one backing-pin subrange attached to one live physical Device lease.
pub struct DmaDeviceBindingAuthority<const BINDINGS: usize> {
    slots: [DmaDeviceBindingSlot; BINDINGS],
}

impl<const BINDINGS: usize> DmaDeviceBindingAuthority<BINDINGS> {
    pub const fn new() -> Self {
        assert!(BINDINGS <= u32::MAX as usize);
        Self {
            slots: [DmaDeviceBindingSlot::fresh(); BINDINGS],
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare<
        const DEVICES: usize,
        const LEASES: usize,
        const PINS: usize,
        const WORKSPACES: usize,
        B: DmaDeviceBindingBackend,
    >(
        &mut self,
        devices: &mut PhysicalDeviceAuthority<DEVICES, LEASES>,
        backings: &mut DmaBackingPinAuthority<PINS, WORKSPACES>,
        backend: &mut B,
        lease: DeviceLeaseId,
        workspace: WorkspaceResourceIdentity,
        backing: DmaBackingPinId,
        backing_offset: u64,
        length: u64,
        direction: DmaDirection,
        operation: DeviceGatewayOperationId,
    ) -> Result<PrepareDmaDeviceBindingOutcome, DeviceAuthorityError> {
        if let Some((state, record)) = self.slots.iter().copied().find_map(|state| {
            state
                .record()
                .filter(|record| record.mapping_operation == operation)
                .map(|record| (state, record))
        }) {
            if !record.matches(
                lease,
                workspace,
                backing,
                backing_offset,
                length,
                direction,
                operation,
            ) {
                return Err(DeviceAuthorityError::StaleOperation);
            }
            return match state {
                DmaDeviceBindingSlot::Prepared(_) => Ok(PrepareDmaDeviceBindingOutcome::Prepared(
                    PreparedDmaDeviceBinding {
                        binding: record.binding,
                        operation,
                    },
                )),
                DmaDeviceBindingSlot::Live(_) => Ok(
                    PrepareDmaDeviceBindingOutcome::AlreadyCommitted(record.grant()),
                ),
                DmaDeviceBindingSlot::Unmapped { .. }
                | DmaDeviceBindingSlot::Aborted(_)
                | DmaDeviceBindingSlot::Released { .. } => {
                    Ok(PrepareDmaDeviceBindingOutcome::TerminalAborted)
                }
                DmaDeviceBindingSlot::Vacant { .. } | DmaDeviceBindingSlot::Retired => {
                    unreachable!()
                }
            };
        }
        let lease_source = devices.resolve_dma_device_lease(lease, workspace)?;
        let backing_source = backings.resolve_device_binding(
            backing,
            workspace,
            backing_offset,
            length,
            direction,
        )?;
        if lease_source.isolation == DmaIsolation::NoIommuBounce
            && backing_source.kind != PinnedDmaKind::DriverPrivateBounce
        {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        if operation.raw() <= devices.gateway_operation_floor(lease)? {
            return Err(DeviceAuthorityError::StaleOperation);
        }
        devices.preflight_dma_binding_capacity(lease)?;
        let (slot, generation) = self.reserve_slot()?;
        let binding = DmaDeviceBindingId::new(slot as u32, generation)
            .ok_or(DeviceAuthorityError::GenerationRetired)?;
        let device_address =
            backend.prepare_binding(binding, lease_source, backing_source, direction)?;
        let record = DmaDeviceBindingRecord {
            binding,
            lease,
            lease_epoch: lease_source.lease_epoch,
            workspace,
            backing,
            backing_offset,
            length,
            direction,
            mapping_operation: operation,
            device_address,
        };
        devices.commit_dma_binding_operation(lease, operation);
        backings.commit_device_binding(backing_source, binding);
        self.slots[slot] = DmaDeviceBindingSlot::Prepared(record);
        Ok(PrepareDmaDeviceBindingOutcome::Prepared(
            PreparedDmaDeviceBinding { binding, operation },
        ))
    }

    pub fn commit<B: DmaDeviceBindingBackend>(
        &mut self,
        backend: &mut B,
        prepared: PreparedDmaDeviceBinding,
    ) -> Result<DmaDeviceBindingGrant, DeviceAuthorityError> {
        let slot = self.locate(prepared.binding)?;
        match self.slots[slot] {
            DmaDeviceBindingSlot::Prepared(record)
                if record.mapping_operation == prepared.operation =>
            {
                backend.commit_binding(prepared.binding);
                self.slots[slot] = DmaDeviceBindingSlot::Live(record);
                Ok(record.grant())
            }
            DmaDeviceBindingSlot::Live(record)
                if record.mapping_operation == prepared.operation =>
            {
                Ok(record.grant())
            }
            _ => Err(DeviceAuthorityError::WrongState),
        }
    }

    pub fn abort<
        const DEVICES: usize,
        const LEASES: usize,
        const PINS: usize,
        const WORKSPACES: usize,
        B: DmaDeviceBindingBackend,
    >(
        &mut self,
        devices: &mut PhysicalDeviceAuthority<DEVICES, LEASES>,
        backings: &mut DmaBackingPinAuthority<PINS, WORKSPACES>,
        backend: &mut B,
        prepared: PreparedDmaDeviceBinding,
    ) -> Result<(), DeviceAuthorityError> {
        let slot = self.locate(prepared.binding)?;
        match self.slots[slot] {
            DmaDeviceBindingSlot::Prepared(record)
                if record.mapping_operation == prepared.operation =>
            {
                backend.abort_binding(prepared.binding);
                devices.release_dma_binding(record.lease);
                backings.release_device_binding(record.backing, record.binding);
                self.slots[slot] = DmaDeviceBindingSlot::Aborted(record);
                Ok(())
            }
            DmaDeviceBindingSlot::Aborted(record)
                if record.mapping_operation == prepared.operation =>
            {
                Ok(())
            }
            _ => Err(DeviceAuthorityError::WrongState),
        }
    }

    pub fn unmap<const DEVICES: usize, const LEASES: usize, B: DmaDeviceBindingBackend>(
        &mut self,
        devices: &mut PhysicalDeviceAuthority<DEVICES, LEASES>,
        backend: &mut B,
        binding: DmaDeviceBindingId,
        operation: DeviceGatewayOperationId,
    ) -> Result<DmaDeviceUnmapReceipt, DeviceAuthorityError> {
        let slot = self.locate(binding)?;
        match self.slots[slot] {
            DmaDeviceBindingSlot::Unmapped { receipt, .. }
            | DmaDeviceBindingSlot::Released { receipt, .. }
                if receipt.unmap_operation() == operation =>
            {
                return Ok(receipt);
            }
            _ => {}
        }
        let record = match self.slots[slot] {
            DmaDeviceBindingSlot::Live(record) => record,
            _ => return Err(DeviceAuthorityError::WrongState),
        };
        if operation.raw() <= devices.gateway_operation_floor(record.lease)? {
            return Err(DeviceAuthorityError::StaleOperation);
        }
        backend.preflight_unmap(binding)?;
        let receipt = DmaDeviceUnmapReceipt::new(
            binding,
            record.lease,
            record.lease_epoch,
            record.backing,
            record.mapping_operation,
            operation,
        )
        .ok_or(DeviceAuthorityError::StaleOperation)?;
        backend.commit_unmap(binding);
        devices.commit_gateway_operation(record.lease, operation);
        self.slots[slot] = DmaDeviceBindingSlot::Unmapped { record, receipt };
        Ok(receipt)
    }

    pub fn release<
        const DEVICES: usize,
        const LEASES: usize,
        const PINS: usize,
        const WORKSPACES: usize,
    >(
        &mut self,
        devices: &mut PhysicalDeviceAuthority<DEVICES, LEASES>,
        backings: &mut DmaBackingPinAuthority<PINS, WORKSPACES>,
        receipt: DmaDeviceUnmapReceipt,
    ) -> Result<(), DeviceAuthorityError> {
        let slot = self.locate(receipt.binding())?;
        match self.slots[slot] {
            DmaDeviceBindingSlot::Unmapped {
                record,
                receipt: found,
            } if found == receipt => {
                devices.release_dma_binding(record.lease);
                backings.release_device_binding(record.backing, record.binding);
                self.slots[slot] = DmaDeviceBindingSlot::Released { record, receipt };
                Ok(())
            }
            DmaDeviceBindingSlot::Released { receipt: found, .. } if found == receipt => Ok(()),
            _ => Err(DeviceAuthorityError::WrongState),
        }
    }

    fn reserve_slot(&self) -> Result<(usize, u32), DeviceAuthorityError> {
        if let Some((slot, generation)) =
            self.slots
                .iter()
                .enumerate()
                .find_map(|(slot, state)| match state {
                    DmaDeviceBindingSlot::Vacant { next_generation } => {
                        Some((slot, *next_generation))
                    }
                    _ => None,
                })
        {
            return Ok((slot, generation));
        }
        self.slots
            .iter()
            .enumerate()
            .find_map(|(slot, state)| {
                let generation = match state {
                    DmaDeviceBindingSlot::Aborted(record)
                    | DmaDeviceBindingSlot::Released { record, .. } => {
                        record.binding.generation().checked_add(1)?
                    }
                    _ => return None,
                };
                Some((slot, generation))
            })
            .ok_or(DeviceAuthorityError::ResourceExhausted)
    }

    fn locate(&self, binding: DmaDeviceBindingId) -> Result<usize, DeviceAuthorityError> {
        let slot = binding.slot() as usize;
        if self
            .slots
            .get(slot)
            .and_then(|state| state.record())
            .is_some_and(|record| record.binding == binding)
        {
            Ok(slot)
        } else {
            Err(DeviceAuthorityError::InvalidLease)
        }
    }
}

impl<const BINDINGS: usize> Default for DmaDeviceBindingAuthority<BINDINGS> {
    fn default() -> Self {
        Self::new()
    }
}

fn ranges_overlap_u64(a_start: u64, a_len: u64, b_start: u64, b_len: u64) -> bool {
    let Some(a_end) = a_start.checked_add(a_len) else {
        return true;
    };
    let Some(b_end) = b_start.checked_add(b_len) else {
        return true;
    };
    a_start < b_end && b_start < a_end
}

pub struct PhysicalDeviceAuthority<const DEVICES: usize, const LEASES: usize> {
    devices: [PhysicalSlot; DEVICES],
    leases: [LeaseSlot; LEASES],
    next_lease_epoch: u64,
    next_interrupt_route_epoch: u64,
    next_bootstrap_epoch: u64,
    generation_operation_floor: Option<u64>,
}

impl<const DEVICES: usize, const LEASES: usize> PhysicalDeviceAuthority<DEVICES, LEASES> {
    pub const fn new() -> Self {
        assert!(DEVICES <= u32::MAX as usize);
        assert!(LEASES <= u32::MAX as usize);
        Self {
            devices: [PhysicalSlot::fresh(); DEVICES],
            leases: [LeaseSlot::fresh(); LEASES],
            next_lease_epoch: 1,
            next_interrupt_route_epoch: 1,
            next_bootstrap_epoch: 1,
            generation_operation_floor: None,
        }
    }

    fn operation_high_watermark(&self) -> Result<u64, DeviceAuthorityError> {
        let mut high = 0u64;
        for slot in &self.devices {
            if let PhysicalSlot::Live { record, .. } = slot {
                if !matches!(
                    record.owner,
                    PhysicalOwner::Unleased
                        | PhysicalOwner::Quiesced(_)
                        | PhysicalOwner::BootstrapSourceClosed(_)
                ) {
                    return Err(DeviceAuthorityError::AlreadyLeased);
                }
                high = high.max(record.last_operation);
            }
        }
        for slot in &self.leases {
            match slot {
                LeaseSlot::Vacant { .. } | LeaseSlot::Retired => {}
                LeaseSlot::Prepared { .. }
                | LeaseSlot::Live { .. }
                | LeaseSlot::Revoking { .. } => return Err(DeviceAuthorityError::AlreadyLeased),
                LeaseSlot::Revoked {
                    binding,
                    revoke_operation,
                    ..
                }
                | LeaseSlot::Released {
                    binding,
                    revoke_operation,
                    ..
                } => {
                    high = high
                        .max(binding.last_gateway_operation)
                        .max(revoke_operation.raw());
                }
            }
        }
        Ok(high)
    }

    fn candidate_generation_operation_floor(&self) -> Result<u64, DeviceAuthorityError> {
        if self.generation_operation_floor.is_some() {
            return Err(DeviceAuthorityError::WrongState);
        }
        self.operation_high_watermark()?
            .checked_add(1)
            .ok_or(DeviceAuthorityError::GenerationRetired)
    }

    fn admits_frozen_inventory(&self, receipt: InventoryFrozenReceipt) -> bool {
        self.generation_operation_floor == Some(receipt.resource_operation_floor())
    }

    /// Resolve one exact machine-policy digest only after the inventory generation is Frozen.
    /// The result is read-only and grants no ownership; duplicate digests fail closed.
    fn resolve_resource(
        &self,
        resource_digest: [u8; 32],
    ) -> Result<PhysicalDeviceResolution, DeviceAuthorityError> {
        if self.generation_operation_floor.is_none() || digest_is_zero(&resource_digest) {
            return Err(DeviceAuthorityError::WrongState);
        }
        let mut selected = None;
        for (slot, physical) in self.devices.iter().enumerate() {
            let PhysicalSlot::Live { generation, record } = *physical else {
                continue;
            };
            if record.spec.resource_digest != resource_digest {
                continue;
            }
            if selected.is_some() {
                return Err(DeviceAuthorityError::InvalidSpec);
            }
            let physical_device = PhysicalDeviceId::new(slot as u32, generation)
                .ok_or(DeviceAuthorityError::GenerationRetired)?;
            selected = PhysicalDeviceResolution::new(
                resource_digest,
                physical_device,
                record.spec.resource_revision,
                record.spec.class,
                record.spec.isolation,
                record.spec.interface_revision,
            );
        }
        selected.ok_or(DeviceAuthorityError::InvalidDevice)
    }

    fn preflight_generation_operation_floor(
        &self,
        floor: u64,
    ) -> Result<PreparedGenerationOperationFloor, DeviceAuthorityError> {
        if floor == 0 || self.generation_operation_floor.is_some() {
            return Err(DeviceAuthorityError::WrongState);
        }
        let observed_high_watermark = self.operation_high_watermark()?;
        if observed_high_watermark.checked_add(1) != Some(floor) {
            return Err(DeviceAuthorityError::StaleOperation);
        }
        Ok(PreparedGenerationOperationFloor {
            floor,
            observed_high_watermark,
        })
    }

    fn commit_generation_operation_floor(&mut self, prepared: PreparedGenerationOperationFloor) {
        assert!(self.generation_operation_floor.is_none());
        assert_eq!(
            self.operation_high_watermark()
                .expect("floor preflight proved all formal device leases closed"),
            prepared.observed_high_watermark,
            "no device authority mutation may interleave floor preflight/commit"
        );
        assert_eq!(
            prepared.observed_high_watermark.checked_add(1),
            Some(prepared.floor)
        );
        self.generation_operation_floor = Some(prepared.floor);
    }

    pub fn register(
        &mut self,
        spec: PlatformDeviceSpec,
    ) -> Result<PhysicalDeviceId, DeviceAuthorityError> {
        if self.generation_operation_floor.is_some() {
            return Err(DeviceAuthorityError::WrongState);
        }
        let spec = spec.validate()?;
        let slot = self
            .devices
            .iter()
            .position(|slot| matches!(slot, PhysicalSlot::Vacant { .. }))
            .ok_or(DeviceAuthorityError::ResourceExhausted)?;
        let generation = match self.devices[slot] {
            PhysicalSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!(),
        };
        self.devices[slot] = PhysicalSlot::Live {
            generation,
            record: PhysicalRecord {
                spec,
                owner: PhysicalOwner::Unleased,
                last_operation: 0,
            },
        };
        PhysicalDeviceId::new(slot as u32, generation)
            .ok_or(DeviceAuthorityError::GenerationRetired)
    }

    pub fn remove(&mut self, device: PhysicalDeviceId) -> Result<(), DeviceAuthorityError> {
        if self.generation_operation_floor.is_some() {
            return Err(DeviceAuthorityError::WrongState);
        }
        let slot = self.locate_device(device)?;
        let record = self.device_record(slot)?;
        if !matches!(record.owner, PhysicalOwner::Unleased) {
            return Err(DeviceAuthorityError::AlreadyLeased);
        }
        self.devices[slot] = match device.generation().checked_add(1) {
            Some(next_generation) => PhysicalSlot::Vacant { next_generation },
            None => PhysicalSlot::Retired,
        };
        Ok(())
    }

    fn prepare_bootstrap_by_digest(
        &mut self,
        resource_digest: [u8; 32],
        queue_reservation_epoch: u64,
    ) -> Result<PreparedBootstrapOwnership, DeviceAuthorityError> {
        if self.generation_operation_floor.is_some() {
            return Err(DeviceAuthorityError::WrongState);
        }
        if digest_is_zero(&resource_digest) || queue_reservation_epoch == 0 {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        let mut selected = None;
        for (slot, physical) in self.devices.iter().enumerate() {
            let PhysicalSlot::Live { generation, record } = *physical else {
                continue;
            };
            if record.spec.class != DeviceClass::Block
                || record.spec.resource_digest != resource_digest
            {
                continue;
            }
            if selected.is_some() {
                return Err(DeviceAuthorityError::InvalidSpec);
            }
            let physical_device = PhysicalDeviceId::new(slot as u32, generation)
                .ok_or(DeviceAuthorityError::GenerationRetired)?;
            selected = Some((slot, physical_device, record));
        }
        let (slot, physical_device, record) =
            selected.ok_or(DeviceAuthorityError::InvalidDevice)?;
        if !matches!(record.owner, PhysicalOwner::Unleased) {
            return Err(DeviceAuthorityError::AlreadyLeased);
        }
        let bootstrap_epoch = self.take_bootstrap_epoch()?;
        let binding = BootstrapOwnerBinding {
            physical_device,
            bootstrap_epoch,
            queue_reservation_epoch,
            resource_revision: record.spec.resource_revision,
            resource_digest,
        };
        self.device_record_mut(slot)?.owner = PhysicalOwner::BootstrapPrepared(binding);
        Ok(PreparedBootstrapOwnership { binding })
    }

    fn prepared_bootstrap_spec(
        &self,
        prepared: &PreparedBootstrapOwnership,
    ) -> Result<PlatformDeviceSpec, DeviceAuthorityError> {
        let slot = self.locate_device(prepared.binding.physical_device)?;
        let record = self.device_record(slot)?;
        match record.owner {
            PhysicalOwner::BootstrapPrepared(binding) if binding == prepared.binding => {
                Ok(record.spec)
            }
            _ => Err(DeviceAuthorityError::WrongState),
        }
    }

    fn commit_bootstrap_owned(
        &mut self,
        prepared: &PreparedBootstrapOwnership,
        resource: BootBlockResourceFact,
        queue_reservation_epoch: u64,
    ) -> Result<BootstrapOwnerBinding, DeviceAuthorityError> {
        let binding = prepared.binding;
        let slot = self.locate_device(binding.physical_device)?;
        let record = self.device_record_mut(slot)?;
        if !matches!(record.owner, PhysicalOwner::BootstrapPrepared(found) if found == binding)
            || resource.physical_device() != binding.physical_device
            || resource.resource_revision() != binding.resource_revision
            || resource.resource_digest() != binding.resource_digest
            || queue_reservation_epoch != binding.queue_reservation_epoch
        {
            return Err(DeviceAuthorityError::WrongState);
        }
        record.owner = PhysicalOwner::BootstrapOwned(binding);
        Ok(binding)
    }

    fn abort_prepared_bootstrap(
        &mut self,
        prepared: PreparedBootstrapOwnership,
    ) -> Result<(), DeviceAuthorityError> {
        let binding = prepared.binding;
        let slot = self.locate_device(binding.physical_device)?;
        let record = self.device_record_mut(slot)?;
        match record.owner {
            PhysicalOwner::BootstrapPrepared(found) if found == binding => {
                record.owner = PhysicalOwner::Unleased;
                Ok(())
            }
            _ => Err(DeviceAuthorityError::WrongState),
        }
    }

    fn quarantine_prepared_bootstrap(
        &mut self,
        prepared: PreparedBootstrapOwnership,
    ) -> Result<(), DeviceAuthorityError> {
        let binding = prepared.binding;
        let slot = self.locate_device(binding.physical_device)?;
        let record = self.device_record_mut(slot)?;
        match record.owner {
            PhysicalOwner::BootstrapPrepared(found) if found == binding => {
                record.owner = PhysicalOwner::BootstrapQuarantined(binding);
                Ok(())
            }
            _ => Err(DeviceAuthorityError::WrongState),
        }
    }

    fn begin_bootstrap_quiesce(
        &mut self,
        binding: BootstrapOwnerBinding,
    ) -> Result<BootstrapQuiesceTransition, DeviceAuthorityError> {
        let slot = self.locate_device(binding.physical_device)?;
        let record = self.device_record_mut(slot)?;
        match record.owner {
            PhysicalOwner::BootstrapOwned(found) if found == binding => {
                record.owner = PhysicalOwner::BootstrapQuiescing(binding);
                Ok(BootstrapQuiesceTransition { binding })
            }
            _ => Err(DeviceAuthorityError::WrongState),
        }
    }

    fn preflight_bootstrap_quiesced(
        &self,
        transition: &BootstrapQuiesceTransition,
        transport: BootBlockQuiesceFact,
    ) -> Result<PreparedBootstrapQuiesced, DeviceAuthorityError> {
        let binding = transition.binding;
        let slot = self.locate_device(binding.physical_device)?;
        let record = self.device_record(slot)?;
        let resource = transport.resource();
        if !matches!(record.owner, PhysicalOwner::BootstrapQuiescing(found) if found == binding)
            || resource.physical_device() != binding.physical_device
            || resource.resource_revision() != binding.resource_revision
            || resource.resource_digest() != binding.resource_digest
            || transport.queue_reservation_epoch() != binding.queue_reservation_epoch
        {
            return Err(DeviceAuthorityError::WrongState);
        }
        let quiesced = BootstrapQuiescedBinding {
            owner: binding,
            transport,
        };
        Ok(PreparedBootstrapQuiesced { binding: quiesced })
    }

    fn commit_bootstrap_quiesced(
        &mut self,
        prepared: PreparedBootstrapQuiesced,
    ) -> BootstrapQuiescedReceipt {
        let binding = prepared.binding;
        let slot = self
            .locate_device(binding.owner.physical_device)
            .expect("quiesce preflight fixed the exact physical-device generation");
        let record = self
            .device_record_mut(slot)
            .expect("quiesce preflight fixed the live physical-device slot");
        assert!(
            matches!(record.owner, PhysicalOwner::BootstrapQuiescing(found) if found == binding.owner),
            "no authority mutation may interleave the local quiesce preflight/commit"
        );
        record.owner = PhysicalOwner::Quiesced(binding);
        BootstrapQuiescedReceipt { binding }
    }

    fn preflight_bootstrap_source_closed(
        &self,
        receipt: &BootstrapQuiescedReceipt,
    ) -> Result<PreparedBootstrapSourceClosed, DeviceAuthorityError> {
        let binding = receipt.binding;
        let slot = self.locate_device(binding.owner.physical_device)?;
        let record = self.device_record(slot)?;
        if !matches!(record.owner, PhysicalOwner::Quiesced(found) if found == binding) {
            return Err(DeviceAuthorityError::WrongState);
        }
        Ok(PreparedBootstrapSourceClosed { binding })
    }

    fn commit_bootstrap_source_closed(&mut self, prepared: PreparedBootstrapSourceClosed) {
        let binding = prepared.binding;
        let slot = self
            .locate_device(binding.owner.physical_device)
            .expect("source-close preflight fixed the exact physical-device generation");
        let record = self
            .device_record_mut(slot)
            .expect("source-close preflight fixed the live physical-device slot");
        assert!(
            matches!(record.owner, PhysicalOwner::Quiesced(found) if found == binding),
            "no authority mutation may interleave source-close preflight/commit"
        );
        record.owner = PhysicalOwner::BootstrapSourceClosed(binding);
    }

    fn quarantine_live_bootstrap(
        &mut self,
        binding: BootstrapOwnerBinding,
    ) -> Result<(), DeviceAuthorityError> {
        let slot = self.locate_device(binding.physical_device)?;
        let record = self.device_record_mut(slot)?;
        match record.owner {
            PhysicalOwner::BootstrapOwned(found) if found == binding => {
                record.owner = PhysicalOwner::BootstrapQuarantined(binding);
                Ok(())
            }
            PhysicalOwner::BootstrapQuiescing(found) if found == binding => {
                record.owner = PhysicalOwner::BootstrapQuarantined(binding);
                Ok(())
            }
            PhysicalOwner::BootstrapQuarantined(found) if found == binding => Ok(()),
            _ => Err(DeviceAuthorityError::WrongState),
        }
    }

    pub fn prepare_lease(
        &mut self,
        device: PhysicalDeviceId,
        workspace: WorkspaceResourceIdentity,
        interface_revision: u32,
        operation: DeviceGatewayOperationId,
    ) -> Result<PrepareLeaseOutcome, DeviceAuthorityError> {
        let device_slot = self.locate_device(device)?;
        let record = self.device_record(device_slot)?;
        let has_interrupt = record.spec.interrupt_source.is_some();
        if interface_revision == 0 || interface_revision != record.spec.interface_revision {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        if let PhysicalOwner::DriverLeased(active) = record.owner {
            let lease_slot = self.locate_lease(active)?;
            return match self.leases[lease_slot] {
                LeaseSlot::Prepared {
                    operation: found,
                    binding,
                    ..
                } if found == operation
                    && binding.physical_device == device
                    && binding.workspace == workspace
                    && binding.interface_revision == interface_revision =>
                {
                    Ok(PrepareLeaseOutcome::Prepared(PreparedDeviceLease {
                        lease: active,
                        operation,
                    }))
                }
                LeaseSlot::Live {
                    acquire_operation,
                    binding,
                    ..
                } if acquire_operation == operation
                    && binding.physical_device == device
                    && binding.workspace == workspace
                    && binding.interface_revision == interface_revision =>
                {
                    Ok(PrepareLeaseOutcome::AlreadyCommitted(
                        self.grant(active, binding)?,
                    ))
                }
                _ => Err(DeviceAuthorityError::AlreadyLeased),
            };
        } else if !matches!(
            record.owner,
            PhysicalOwner::Unleased | PhysicalOwner::BootstrapSourceClosed(_)
        ) {
            return Err(DeviceAuthorityError::AlreadyLeased);
        }
        let generation_floor = self
            .generation_operation_floor
            .ok_or(DeviceAuthorityError::WrongState)?;
        if operation.raw() < generation_floor {
            return Err(DeviceAuthorityError::StaleOperation);
        }
        if operation.raw() <= record.last_operation {
            return Err(DeviceAuthorityError::StaleOperation);
        }
        let (lease_slot, generation) = self.reserve_lease_slot(operation)?;
        let lease_epoch = self.take_lease_epoch()?;
        let lease = DeviceLeaseId::new(lease_slot as u32, generation)
            .ok_or(DeviceAuthorityError::GenerationRetired)?;
        let interrupt = if has_interrupt {
            let route = DeviceInterruptRouteId::new(lease_slot as u32, generation)
                .ok_or(DeviceAuthorityError::GenerationRetired)?;
            Some(InterruptLeaseState {
                route,
                route_epoch: self.take_interrupt_route_epoch()?,
                last_claim_sequence: 0,
                pending: None,
                last_completed: None,
                quarantined: false,
            })
        } else {
            None
        };
        let binding = LeaseBinding {
            physical_device: device,
            workspace,
            lease_epoch,
            interface_revision,
            last_gateway_operation: 0,
            active_dma_bindings: 0,
            active_mmio_apertures: 0,
            interrupt,
        };
        self.leases[lease_slot] = LeaseSlot::Prepared {
            generation,
            operation,
            binding,
        };
        let record = self.device_record_mut(device_slot)?;
        record.owner = PhysicalOwner::DriverLeased(lease);
        record.last_operation = operation.raw();
        Ok(PrepareLeaseOutcome::Prepared(PreparedDeviceLease {
            lease,
            operation,
        }))
    }

    pub fn commit_lease(
        &mut self,
        prepared: PreparedDeviceLease,
    ) -> Result<PhysicalDeviceLeaseGrant, DeviceAuthorityError> {
        let slot = self.locate_lease(prepared.lease)?;
        match self.leases[slot] {
            LeaseSlot::Prepared {
                generation,
                operation,
                binding,
            } if operation == prepared.operation => {
                let grant = self.grant(prepared.lease, binding)?;
                self.leases[slot] = LeaseSlot::Live {
                    generation,
                    acquire_operation: operation,
                    binding,
                };
                Ok(grant)
            }
            LeaseSlot::Live {
                acquire_operation,
                binding,
                ..
            } if acquire_operation == prepared.operation => self.grant(prepared.lease, binding),
            _ => Err(DeviceAuthorityError::WrongState),
        }
    }

    pub fn abort_lease(
        &mut self,
        prepared: PreparedDeviceLease,
    ) -> Result<(), DeviceAuthorityError> {
        let slot = self.locate_lease(prepared.lease)?;
        let binding = match self.leases[slot] {
            LeaseSlot::Prepared {
                operation, binding, ..
            } if operation == prepared.operation => binding,
            // activation rollback：VS 已提交 lease、但尚未发布任何 G-stage/IOMMU
            // attachment 时，允许用同一 acquire operation 精确取消；下方双use计数
            // 证明MMIO aperture与DMA binding均为零。
            LeaseSlot::Live {
                acquire_operation,
                binding,
                ..
            } if acquire_operation == prepared.operation => binding,
            _ => return Err(DeviceAuthorityError::WrongState),
        };
        if binding.active_dma_bindings != 0
            || binding.active_mmio_apertures != 0
            || binding
                .interrupt
                .is_some_and(|interrupt| interrupt.pending.is_some())
        {
            return Err(DeviceAuthorityError::WrongState);
        }
        self.clear_active(binding.physical_device, prepared.lease)?;
        self.vacate_lease(slot, prepared.lease.generation());
        Ok(())
    }

    pub fn begin_revoke(
        &mut self,
        lease: DeviceLeaseId,
        operation: DeviceGatewayOperationId,
    ) -> Result<DeviceRevokeTicket, DeviceAuthorityError> {
        let slot = self.locate_lease(lease)?;
        let (generation, binding) = match self.leases[slot] {
            LeaseSlot::Live {
                generation,
                binding,
                ..
            } => (generation, binding),
            LeaseSlot::Revoking {
                revoke_operation, ..
            } if revoke_operation == operation => {
                return Ok(DeviceRevokeTicket { lease, operation });
            }
            _ => return Err(DeviceAuthorityError::WrongState),
        };
        let device_slot = self.locate_device(binding.physical_device)?;
        let record = self.device_record(device_slot)?;
        if operation.raw() <= record.last_operation {
            return Err(DeviceAuthorityError::StaleOperation);
        }
        self.device_record_mut(device_slot)?.last_operation = operation.raw();
        self.leases[slot] = LeaseSlot::Revoking {
            generation,
            binding,
            revoke_operation: operation,
        };
        Ok(DeviceRevokeTicket { lease, operation })
    }

    pub fn live_grant(
        &self,
        lease: DeviceLeaseId,
    ) -> Result<PhysicalDeviceLeaseGrant, DeviceAuthorityError> {
        let slot = self.locate_lease(lease)?;
        match self.leases[slot] {
            LeaseSlot::Live { binding, .. } => self.grant(lease, binding),
            _ => Err(DeviceAuthorityError::WrongState),
        }
    }

    /// Record one interrupt that the HS backend has already claimed and masked. The raw platform
    /// source never crosses the gateway; it is resolved to exactly one live lease here.
    pub(crate) fn record_external_interrupt(
        &mut self,
        interrupt_source: u32,
    ) -> Result<DeviceInterruptClaimGrant, DeviceAuthorityError> {
        let mut candidate = None;
        for (slot, lease) in self.leases.iter().copied().enumerate() {
            let LeaseSlot::Live { binding, .. } = lease else {
                continue;
            };
            if self.spec(binding.physical_device)?.interrupt_source == Some(interrupt_source) {
                if candidate.replace(slot).is_some() {
                    return Err(DeviceAuthorityError::InvalidSpec);
                }
            }
        }
        let slot = candidate.ok_or(DeviceAuthorityError::InvalidDevice)?;
        let (generation, binding) = match self.leases[slot] {
            LeaseSlot::Live {
                generation,
                binding,
                ..
            } => (generation, binding),
            _ => unreachable!("candidate scan retained one live interrupt lease"),
        };
        let mut state = binding.interrupt.ok_or(DeviceAuthorityError::InvalidSpec)?;
        if state.quarantined {
            return Err(DeviceAuthorityError::GenerationRetired);
        }
        if let Some(pending) = state.pending {
            return Ok(pending.grant);
        }
        let Some(claim_sequence) = state
            .last_claim_sequence
            .checked_add(1)
            .filter(|sequence| *sequence != u64::MAX)
        else {
            // The caller has already claimed and masked the source. Retain that fail-closed
            // physical state for the later reset/revoke composite instead of losing the claim.
            state.last_claim_sequence = u64::MAX;
            state.quarantined = true;
            match &mut self.leases[slot] {
                LeaseSlot::Live { binding: live, .. } => live.interrupt = Some(state),
                _ => unreachable!("same-gate exhaustion keeps lease live"),
            }
            return Err(DeviceAuthorityError::GenerationRetired);
        };
        let lease = DeviceLeaseId::new(slot as u32, generation)
            .ok_or(DeviceAuthorityError::GenerationRetired)?;
        let grant = DeviceInterruptClaimGrant::new(
            state.route,
            binding.physical_device,
            lease,
            binding.lease_epoch,
            state.route_epoch,
            claim_sequence,
        )
        .ok_or(DeviceAuthorityError::InvalidSpec)?;
        state.last_claim_sequence = claim_sequence;
        state.pending = Some(PendingInterruptClaim {
            grant,
            phase: InterruptClaimPhase::Claimed,
        });
        match &mut self.leases[slot] {
            LeaseSlot::Live { binding: live, .. } => live.interrupt = Some(state),
            _ => unreachable!("same-gate interrupt record keeps lease live"),
        }
        Ok(grant)
    }

    /// Return the one recoverable delivered claim before selecting another claimed route. A lost
    /// response therefore cannot advance either the physical controller or the route sequence.
    pub(crate) fn read_interrupt_claim(
        &mut self,
        workspace: WorkspaceResourceIdentity,
    ) -> Result<Option<DeviceInterruptClaimGrant>, DeviceAuthorityError> {
        let delivered = self.leases.iter().position(|slot| {
            matches!(slot,
            LeaseSlot::Live { binding, .. }
                if binding.workspace == workspace
                    && binding.interrupt.is_some_and(|state| {
                        state.pending.is_some_and(|pending| {
                            pending.phase == InterruptClaimPhase::Delivered
                        })
                    }))
        });
        let candidate = delivered.or_else(|| {
            self.leases.iter().position(|slot| {
                matches!(slot,
                LeaseSlot::Live { binding, .. }
                    if binding.workspace == workspace
                        && binding.interrupt.is_some_and(|state| {
                            state.pending.is_some_and(|pending| {
                                pending.phase == InterruptClaimPhase::Claimed
                            })
                        }))
            })
        });
        let Some(slot) = candidate else {
            return Ok(None);
        };
        let LeaseSlot::Live { binding, .. } = &mut self.leases[slot] else {
            unreachable!("claim selection retained one live lease")
        };
        let state = binding
            .interrupt
            .as_mut()
            .expect("claim selection retained an interrupt route");
        let pending = state
            .pending
            .as_mut()
            .expect("claim selection retained a pending claim");
        pending.phase = InterruptClaimPhase::Delivered;
        Ok(Some(pending.grant))
    }

    pub(crate) fn complete_interrupt_claim<B: DeviceInterruptCompletionBackend>(
        &mut self,
        workspace: WorkspaceResourceIdentity,
        backend: &mut B,
        claim: DeviceInterruptClaimGrant,
    ) -> Result<(), DeviceAuthorityError> {
        let slot = self.locate_lease(claim.lease())?;
        let binding = match self.leases[slot] {
            LeaseSlot::Live { binding, .. } => binding,
            _ => return Err(DeviceAuthorityError::WrongState),
        };
        let state = binding.interrupt.ok_or(DeviceAuthorityError::WrongState)?;
        if binding.workspace != workspace
            || binding.physical_device != claim.physical_device()
            || binding.lease_epoch != claim.lease_epoch()
            || state.route != claim.route()
            || state.route_epoch != claim.route_epoch()
        {
            return Err(DeviceAuthorityError::InvalidLease);
        }
        if state.last_completed == Some(claim) {
            return Ok(());
        }
        if !matches!(
            state.pending,
            Some(PendingInterruptClaim {
                grant,
                phase: InterruptClaimPhase::Delivered,
            }) if grant == claim
        ) {
            return Err(DeviceAuthorityError::WrongState);
        }
        let interrupt_source = self
            .spec(binding.physical_device)?
            .interrupt_source
            .ok_or(DeviceAuthorityError::InvalidSpec)?;
        backend.preflight_complete(interrupt_source, claim)?;
        backend.commit_complete(interrupt_source, claim);
        let LeaseSlot::Live { binding: live, .. } = &mut self.leases[slot] else {
            unreachable!("same-gate interrupt completion keeps lease live")
        };
        let state = live
            .interrupt
            .as_mut()
            .expect("completion preflight retained the route");
        state.pending = None;
        state.last_completed = Some(claim);
        Ok(())
    }

    /// Complete the one terminal physical-device transaction. Revoking is already durable in the
    /// authority before backend work begins. The backend commit is the linearization point for
    /// queue quiesce/reset, route detach and retained-claim consumption; the same gate then records
    /// the stopped fact and terminal Released tombstone.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn stop_and_release_device<B: DeviceHardwareStopBackend>(
        &mut self,
        workspace: WorkspaceResourceIdentity,
        physical_device: PhysicalDeviceId,
        lease: DeviceLeaseId,
        lease_epoch: u64,
        resource_revision: u64,
        operation: DeviceGatewayOperationId,
        backend: &mut B,
    ) -> Result<PhysicalDeviceReleasedGrant, DeviceAuthorityError> {
        let slot = self.locate_lease(lease)?;
        let (generation, binding, already_stopped) = match self.leases[slot] {
            LeaseSlot::Revoking {
                generation,
                binding,
                revoke_operation,
                ..
            } if revoke_operation == operation => (generation, binding, false),
            LeaseSlot::Revoked {
                generation,
                binding,
                revoke_operation,
                ..
            }
            | LeaseSlot::Released {
                generation,
                binding,
                revoke_operation,
                ..
            } if revoke_operation == operation => (generation, binding, true),
            _ => return Err(DeviceAuthorityError::WrongState),
        };
        let spec = self.spec(binding.physical_device)?;
        if binding.workspace != workspace
            || binding.physical_device != physical_device
            || binding.lease_epoch != lease_epoch
            || spec.resource_revision != resource_revision
            || binding.active_dma_bindings != 0
            || binding.active_mmio_apertures != 0
        {
            return Err(DeviceAuthorityError::InvalidLease);
        }
        let stopped = PhysicalDeviceStoppedGrant::new(
            physical_device,
            lease,
            lease_epoch,
            resource_revision,
            operation,
        )
        .ok_or(DeviceAuthorityError::InvalidSpec)?;
        if already_stopped {
            return self.release_stopped(stopped);
        }
        let device_slot = self.locate_device(physical_device)?;
        if !matches!(
            self.device_record(device_slot)?.owner,
            PhysicalOwner::DriverLeased(active) if active == lease
        ) {
            return Err(DeviceAuthorityError::InvalidLease);
        }

        let route = binding
            .interrupt
            .map(|interrupt| (interrupt.route, interrupt.route_epoch));
        let pending = binding
            .interrupt
            .and_then(|interrupt| interrupt.pending.map(|claim| claim.grant));
        let prepared = backend.preflight_stop(spec, lease, lease_epoch, route, pending)?;
        backend.commit_stop(prepared);
        let LeaseSlot::Revoking { binding: live, .. } = &mut self.leases[slot] else {
            unreachable!("same-gate stop preflight retained the Revoking lease")
        };
        live.interrupt = None;
        let binding = *live;
        self.device_record_mut(device_slot)
            .expect("stop preflight retained the exact physical record")
            .owner = PhysicalOwner::Unleased;
        self.leases[slot] = LeaseSlot::Released {
            generation,
            binding,
            revoke_operation: operation,
        };
        Ok(PhysicalDeviceReleasedGrant::new(stopped))
    }

    /// 只能由已经完成 interrupt detach、DMA quiesce 与平台 reset 的 composite 调用。
    #[cfg(test)]
    fn record_hardware_stopped(
        &mut self,
        ticket: DeviceRevokeTicket,
    ) -> Result<PhysicalDeviceStoppedGrant, DeviceAuthorityError> {
        let slot = self.locate_lease(ticket.lease)?;
        match self.leases[slot] {
            LeaseSlot::Revoking {
                generation,
                binding,
                revoke_operation,
            } if revoke_operation == ticket.operation
                && binding.active_dma_bindings == 0
                && binding.active_mmio_apertures == 0
                && binding.interrupt.is_none() =>
            {
                let spec = self.spec(binding.physical_device)?;
                let stopped = PhysicalDeviceStoppedGrant::new(
                    binding.physical_device,
                    ticket.lease,
                    binding.lease_epoch,
                    spec.resource_revision,
                    revoke_operation,
                )
                .ok_or(DeviceAuthorityError::InvalidSpec)?;
                self.leases[slot] = LeaseSlot::Revoked {
                    generation,
                    binding,
                    revoke_operation,
                };
                Ok(stopped)
            }
            LeaseSlot::Revoked {
                binding,
                revoke_operation,
                ..
            } if revoke_operation == ticket.operation
                && binding.active_dma_bindings == 0
                && binding.active_mmio_apertures == 0
                && binding.interrupt.is_none() =>
            {
                let spec = self.spec(binding.physical_device)?;
                PhysicalDeviceStoppedGrant::new(
                    binding.physical_device,
                    ticket.lease,
                    binding.lease_epoch,
                    spec.resource_revision,
                    revoke_operation,
                )
                .ok_or(DeviceAuthorityError::InvalidSpec)
            }
            _ => Err(DeviceAuthorityError::WrongState),
        }
    }

    fn release_stopped(
        &mut self,
        stopped: PhysicalDeviceStoppedGrant,
    ) -> Result<PhysicalDeviceReleasedGrant, DeviceAuthorityError> {
        let slot = self.locate_lease(stopped.lease())?;
        let (generation, binding, revoke_operation, already_released) = match self.leases[slot] {
            LeaseSlot::Revoked {
                generation,
                binding,
                revoke_operation,
            } if revoke_operation == stopped.revoke_operation()
                && binding.physical_device == stopped.physical_device()
                && binding.lease_epoch == stopped.lease_epoch() =>
            {
                (generation, binding, revoke_operation, false)
            }
            LeaseSlot::Released {
                generation,
                binding,
                revoke_operation,
            } if revoke_operation == stopped.revoke_operation()
                && binding.physical_device == stopped.physical_device()
                && binding.lease_epoch == stopped.lease_epoch() =>
            {
                (generation, binding, revoke_operation, true)
            }
            _ => return Err(DeviceAuthorityError::WrongState),
        };
        let spec = self.spec(binding.physical_device)?;
        if spec.resource_revision != stopped.resource_revision() {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        if binding.active_dma_bindings != 0
            || binding.active_mmio_apertures != 0
            || binding.interrupt.is_some()
        {
            return Err(DeviceAuthorityError::WrongState);
        }
        if !already_released {
            self.clear_active(binding.physical_device, stopped.lease())?;
            self.leases[slot] = LeaseSlot::Released {
                generation,
                binding,
                revoke_operation,
            };
        }
        Ok(PhysicalDeviceReleasedGrant::new(stopped))
    }

    fn grant(
        &self,
        lease: DeviceLeaseId,
        binding: LeaseBinding,
    ) -> Result<PhysicalDeviceLeaseGrant, DeviceAuthorityError> {
        let spec = self.spec(binding.physical_device)?;
        PhysicalDeviceLeaseGrant::new(
            binding.physical_device,
            lease,
            binding.lease_epoch,
            spec.resource_revision,
            spec.class,
            spec.isolation,
            binding.workspace,
            binding.interface_revision,
            spec.grants(),
        )
        .ok_or(DeviceAuthorityError::InvalidSpec)
    }

    fn spec(&self, device: PhysicalDeviceId) -> Result<PlatformDeviceSpec, DeviceAuthorityError> {
        let slot = self.locate_device(device)?;
        Ok(self.device_record(slot)?.spec)
    }

    /// 把公开 window ceiling 解析回 HiveBase 私有 host-physical source。调用者必须来自
    /// 当前 guest 的 exact workspace identity；physical address 只返回给同模块 aperture
    /// authority，绝不进入 gateway grant。
    fn resolve_mmio_source(
        &self,
        lease: DeviceLeaseId,
        workspace: WorkspaceResourceIdentity,
        window_index: u16,
        window_offset: u64,
        length: u64,
        writable: bool,
    ) -> Result<ResolvedMmioSource, DeviceAuthorityError> {
        let lease_slot = self.locate_lease(lease)?;
        let binding = match self.leases[lease_slot] {
            LeaseSlot::Live { binding, .. } => binding,
            _ => return Err(DeviceAuthorityError::WrongState),
        };
        if binding.workspace != workspace
            || length == 0
            || window_offset % DEVICE_PAGE_BYTES != 0
            || length % DEVICE_PAGE_BYTES != 0
        {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        let spec = self.spec(binding.physical_device)?;
        let window = spec
            .windows
            .iter()
            .flatten()
            .find(|window| window.index == window_index)
            .copied()
            .ok_or(DeviceAuthorityError::InvalidSpec)?;
        if writable && !window.writable {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        let window_bytes = (window.page_count as u64)
            .checked_mul(DEVICE_PAGE_BYTES)
            .ok_or(DeviceAuthorityError::InvalidSpec)?;
        let end = window_offset
            .checked_add(length)
            .ok_or(DeviceAuthorityError::InvalidSpec)?;
        if end > window_bytes {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        let host_page_start = window
            .host_page_start
            .checked_add(window_offset)
            .ok_or(DeviceAuthorityError::InvalidSpec)?;
        Ok(ResolvedMmioSource {
            lease,
            lease_epoch: binding.lease_epoch,
            workspace,
            host_page_start,
            page_count: u32::try_from(length / DEVICE_PAGE_BYTES)
                .map_err(|_| DeviceAuthorityError::InvalidSpec)?,
            writable,
        })
    }

    fn resolve_dma_device_lease(
        &self,
        lease: DeviceLeaseId,
        workspace: WorkspaceResourceIdentity,
    ) -> Result<ResolvedDmaDeviceLease, DeviceAuthorityError> {
        let slot = self.locate_lease(lease)?;
        let binding = match self.leases[slot] {
            LeaseSlot::Live { binding, .. } => binding,
            _ => return Err(DeviceAuthorityError::WrongState),
        };
        if binding.workspace != workspace {
            return Err(DeviceAuthorityError::InvalidLease);
        }
        Ok(ResolvedDmaDeviceLease {
            lease,
            lease_epoch: binding.lease_epoch,
            workspace,
            isolation: self.spec(binding.physical_device)?.isolation,
        })
    }

    fn gateway_operation_floor(&self, lease: DeviceLeaseId) -> Result<u64, DeviceAuthorityError> {
        let slot = self.locate_lease(lease)?;
        let binding = match self.leases[slot] {
            LeaseSlot::Live { binding, .. } | LeaseSlot::Revoking { binding, .. } => binding,
            _ => return Err(DeviceAuthorityError::WrongState),
        };
        let device_slot = self.locate_device(binding.physical_device)?;
        let device_high_watermark = self.device_record(device_slot)?.last_operation;
        let generation_floor = self
            .generation_operation_floor
            .ok_or(DeviceAuthorityError::WrongState)?;
        Ok(binding
            .last_gateway_operation
            .max(device_high_watermark)
            .max(generation_floor - 1))
    }

    fn commit_gateway_operation(
        &mut self,
        lease: DeviceLeaseId,
        operation: DeviceGatewayOperationId,
    ) {
        let slot = self
            .locate_lease(lease)
            .expect("aperture preflight fixed exact lease generation");
        let physical_device = match self.leases[slot] {
            LeaseSlot::Live { binding, .. } | LeaseSlot::Revoking { binding, .. } => {
                binding.physical_device
            }
            _ => unreachable!("aperture operation only commits against active lease"),
        };
        let device_slot = self
            .locate_device(physical_device)
            .expect("active lease fixed exact physical-device generation");
        let generation_floor = self
            .generation_operation_floor
            .expect("formal aperture operation requires an active generation floor");
        let record = self
            .device_record_mut(device_slot)
            .expect("active lease fixed one live physical record");
        assert!(operation.raw() >= generation_floor);
        assert!(operation.raw() > record.last_operation);
        record.last_operation = operation.raw();
        let binding = match &mut self.leases[slot] {
            LeaseSlot::Live { binding, .. } | LeaseSlot::Revoking { binding, .. } => binding,
            _ => unreachable!("aperture operation only commits against active lease"),
        };
        assert!(operation.raw() > binding.last_gateway_operation);
        binding.last_gateway_operation = operation.raw();
    }

    fn preflight_dma_binding_capacity(
        &self,
        lease: DeviceLeaseId,
    ) -> Result<(), DeviceAuthorityError> {
        let slot = self.locate_lease(lease)?;
        let binding = match self.leases[slot] {
            LeaseSlot::Live { binding, .. } => binding,
            _ => return Err(DeviceAuthorityError::WrongState),
        };
        binding
            .active_dma_bindings
            .checked_add(1)
            .map(|_| ())
            .ok_or(DeviceAuthorityError::ResourceExhausted)
    }

    fn preflight_mmio_aperture_capacity(
        &self,
        lease: DeviceLeaseId,
    ) -> Result<(), DeviceAuthorityError> {
        let slot = self.locate_lease(lease)?;
        let binding = match self.leases[slot] {
            LeaseSlot::Live { binding, .. } => binding,
            _ => return Err(DeviceAuthorityError::WrongState),
        };
        binding
            .active_mmio_apertures
            .checked_add(1)
            .map(|_| ())
            .ok_or(DeviceAuthorityError::ResourceExhausted)
    }

    fn commit_mmio_aperture_operation(
        &mut self,
        lease: DeviceLeaseId,
        operation: DeviceGatewayOperationId,
    ) {
        self.commit_gateway_operation(lease, operation);
        let slot = self
            .locate_lease(lease)
            .expect("MMIO aperture preflight fixed exact lease generation");
        let LeaseSlot::Live { binding, .. } = &mut self.leases[slot] else {
            unreachable!("new MMIO aperture requires live lease")
        };
        binding.active_mmio_apertures = binding
            .active_mmio_apertures
            .checked_add(1)
            .expect("MMIO aperture count overflow was preflighted");
    }

    fn release_mmio_aperture(&mut self, lease: DeviceLeaseId) {
        let slot = self
            .locate_lease(lease)
            .expect("MMIO aperture release fixed exact lease generation");
        let binding = match &mut self.leases[slot] {
            LeaseSlot::Live { binding, .. } | LeaseSlot::Revoking { binding, .. } => binding,
            _ => unreachable!("MMIO aperture release requires active lease"),
        };
        binding.active_mmio_apertures = binding
            .active_mmio_apertures
            .checked_sub(1)
            .expect("exact MMIO aperture release cannot underflow lease use count");
    }

    fn commit_dma_binding_operation(
        &mut self,
        lease: DeviceLeaseId,
        operation: DeviceGatewayOperationId,
    ) {
        self.commit_gateway_operation(lease, operation);
        let slot = self
            .locate_lease(lease)
            .expect("DMA binding preflight fixed exact lease generation");
        let LeaseSlot::Live { binding, .. } = &mut self.leases[slot] else {
            unreachable!("new DMA binding requires live lease")
        };
        binding.active_dma_bindings = binding
            .active_dma_bindings
            .checked_add(1)
            .expect("DMA binding count overflow was preflighted");
    }

    fn release_dma_binding(&mut self, lease: DeviceLeaseId) {
        let slot = self
            .locate_lease(lease)
            .expect("DMA binding release fixed exact lease generation");
        let binding = match &mut self.leases[slot] {
            LeaseSlot::Live { binding, .. } | LeaseSlot::Revoking { binding, .. } => binding,
            _ => unreachable!("DMA binding release requires active lease"),
        };
        binding.active_dma_bindings = binding
            .active_dma_bindings
            .checked_sub(1)
            .expect("exact DMA binding release cannot underflow lease use count");
    }

    fn clear_active(
        &mut self,
        device: PhysicalDeviceId,
        lease: DeviceLeaseId,
    ) -> Result<(), DeviceAuthorityError> {
        let slot = self.locate_device(device)?;
        let record = self.device_record_mut(slot)?;
        match record.owner {
            PhysicalOwner::DriverLeased(active) if active == lease => {
                record.owner = PhysicalOwner::Unleased;
                Ok(())
            }
            _ => Err(DeviceAuthorityError::InvalidLease),
        }
    }

    fn take_lease_epoch(&mut self) -> Result<u64, DeviceAuthorityError> {
        let current = self.next_lease_epoch;
        self.next_lease_epoch = current
            .checked_add(1)
            .ok_or(DeviceAuthorityError::GenerationRetired)?;
        Ok(current)
    }

    fn take_interrupt_route_epoch(&mut self) -> Result<u64, DeviceAuthorityError> {
        let current = self.next_interrupt_route_epoch;
        self.next_interrupt_route_epoch = current
            .checked_add(1)
            .ok_or(DeviceAuthorityError::GenerationRetired)?;
        Ok(current)
    }

    fn take_bootstrap_epoch(&mut self) -> Result<u64, DeviceAuthorityError> {
        let current = self.next_bootstrap_epoch;
        self.next_bootstrap_epoch = current
            .checked_add(1)
            .ok_or(DeviceAuthorityError::GenerationRetired)?;
        Ok(current)
    }

    fn reserve_lease_slot(
        &self,
        operation: DeviceGatewayOperationId,
    ) -> Result<(usize, u32), DeviceAuthorityError> {
        if let Some((slot, generation)) =
            self.leases
                .iter()
                .enumerate()
                .find_map(|(slot, value)| match value {
                    LeaseSlot::Vacant { next_generation } => Some((slot, *next_generation)),
                    _ => None,
                })
        {
            return Ok((slot, generation));
        }
        self.leases
            .iter()
            .enumerate()
            .find_map(|(slot, value)| match value {
                LeaseSlot::Released {
                    generation,
                    binding,
                    revoke_operation,
                } if operation.raw() > revoke_operation.raw()
                    && operation.raw() > binding.last_gateway_operation =>
                {
                    generation.checked_add(1).map(|next| (slot, next))
                }
                _ => None,
            })
            .ok_or(DeviceAuthorityError::ResourceExhausted)
    }

    fn vacate_lease(&mut self, slot: usize, generation: u32) {
        self.leases[slot] = match generation.checked_add(1) {
            Some(next_generation) => LeaseSlot::Vacant { next_generation },
            None => LeaseSlot::Retired,
        };
    }

    fn locate_device(&self, device: PhysicalDeviceId) -> Result<usize, DeviceAuthorityError> {
        let slot = device.slot() as usize;
        match self.devices.get(slot) {
            Some(PhysicalSlot::Live { generation, .. }) if *generation == device.generation() => {
                Ok(slot)
            }
            _ => Err(DeviceAuthorityError::InvalidDevice),
        }
    }

    fn locate_lease(&self, lease: DeviceLeaseId) -> Result<usize, DeviceAuthorityError> {
        let slot = lease.slot() as usize;
        let generation = match self.leases.get(slot) {
            Some(LeaseSlot::Prepared { generation, .. })
            | Some(LeaseSlot::Live { generation, .. })
            | Some(LeaseSlot::Revoking { generation, .. })
            | Some(LeaseSlot::Revoked { generation, .. })
            | Some(LeaseSlot::Released { generation, .. }) => *generation,
            _ => return Err(DeviceAuthorityError::InvalidLease),
        };
        if generation == lease.generation() {
            Ok(slot)
        } else {
            Err(DeviceAuthorityError::InvalidLease)
        }
    }

    fn device_record(&self, slot: usize) -> Result<PhysicalRecord, DeviceAuthorityError> {
        match self.devices[slot] {
            PhysicalSlot::Live { record, .. } => Ok(record),
            _ => Err(DeviceAuthorityError::InvalidDevice),
        }
    }

    fn device_record_mut(
        &mut self,
        slot: usize,
    ) -> Result<&mut PhysicalRecord, DeviceAuthorityError> {
        match &mut self.devices[slot] {
            PhysicalSlot::Live { record, .. } => Ok(record),
            _ => Err(DeviceAuthorityError::InvalidDevice),
        }
    }
}

const PLATFORM_DEVICE_LIMIT: usize = 16;
const PLATFORM_LEASE_LIMIT: usize = 16;
type PlatformAuthority = PhysicalDeviceAuthority<PLATFORM_DEVICE_LIMIT, PLATFORM_LEASE_LIMIT>;

struct PlatformAuthorityCell(UnsafeCell<PlatformAuthority>);

/// SAFETY：设备 authority 只允许 init/decision hart 访问。secondary hart 的 gateway
/// 调用在取得可变引用前即结构化拒绝；当前 guest 运行模型也只在 decision hart。
unsafe impl Sync for PlatformAuthorityCell {}

static PLATFORM_AUTHORITY: PlatformAuthorityCell =
    PlatformAuthorityCell(UnsafeCell::new(PlatformAuthority::new()));

struct DiscoveryState(UnsafeCell<bool>);

/// SAFETY：与 PlatformAuthorityCell 相同，仅 decision hart 启动路径访问。
unsafe impl Sync for DiscoveryState {}

static DISCOVERY_COMPLETE: DiscoveryState = DiscoveryState(UnsafeCell::new(false));

fn authority_mut() -> Result<&'static mut PlatformAuthority, DeviceAuthorityError> {
    if crate::context::this_hart() != crate::mp::init_hart_id() {
        return Err(DeviceAuthorityError::WrongState);
    }
    // SAFETY：上方 decision-hart gate + HiveBase trap/startup 顺序执行模型。
    Ok(unsafe { &mut *PLATFORM_AUTHORITY.0.get() })
}

pub(crate) fn candidate_resource_operation_floor() -> Result<u64, DeviceAuthorityError> {
    authority_mut()?.candidate_generation_operation_floor()
}

pub(crate) fn preflight_resource_operation_floor(
    floor: u64,
) -> Result<PreparedGenerationOperationFloor, DeviceAuthorityError> {
    authority_mut()?.preflight_generation_operation_floor(floor)
}

pub(crate) fn commit_resource_operation_floor(prepared: PreparedGenerationOperationFloor) {
    authority_mut()
        .expect("floor preflight and commit remain on the decision hart")
        .commit_generation_operation_floor(prepared);
}

pub fn register_platform_device(
    spec: PlatformDeviceSpec,
) -> Result<PhysicalDeviceId, DeviceAuthorityError> {
    authority_mut()?.register(spec)
}

/// Registers physical devices only from the already validated D121 inventory. The parser and
/// authority are deliberately separate: a malformed DTB can never leave a partially populated
/// physical-device arena.
pub fn adopt_inventory(inventory: &PlatformInventory) -> Result<(), DeviceAuthorityError> {
    if crate::context::this_hart() != crate::mp::init_hart_id() {
        return Err(DeviceAuthorityError::WrongState);
    }
    // SAFETY: decision-hart startup path calls this once after inventory publication.
    unsafe {
        if *DISCOVERY_COMPLETE.0.get() {
            return Err(DeviceAuthorityError::WrongState);
        }
    }
    let mut built = PlatformAuthority::new();
    for node in inventory.nodes() {
        if !node.enabled {
            continue;
        }
        let spec = match node.kind {
            ResourceKind::VirtioMmioTransport => describe_virtio_transport(inventory, node.id)?,
            ResourceKind::Uart => Some(describe_uart(inventory, node.id)?),
            _ => None,
        };
        if let Some(spec) = spec {
            built.register(spec)?;
        }
    }
    *authority_mut()? = built;
    unsafe { *DISCOVERY_COMPLETE.0.get() = true };
    Ok(())
}

/// The only D121/D123 -> D124 activation seam. Device ownership is published as
/// `BootstrapPrepared` before the first status write; no formal driver lease can race this path.
pub(crate) fn activate_protected_boot_block(
    resource_digest: [u8; 32],
) -> Result<ProtectedBootBlockAdapter, BootBlockTransportError> {
    let mut queue_reservation =
        crate::boot_reservation::prepare_queue().map_err(boot_reservation_transport_error)?;
    let queue_reservation_epoch = queue_reservation.epoch();
    let prepared = match authority_mut().and_then(|authority| {
        authority.prepare_bootstrap_by_digest(resource_digest, queue_reservation_epoch)
    }) {
        Ok(prepared) => prepared,
        Err(error) => {
            if queue_reservation.abort_unexposed().is_err() {
                let _ = queue_reservation.quarantine();
                return Err(BootBlockTransportError::ResourceBusy);
            }
            return Err(device_boot_error(error));
        }
    };
    let spec =
        match authority_mut().and_then(|authority| authority.prepared_bootstrap_spec(&prepared)) {
            Ok(spec) => spec,
            Err(error) => {
                if authority_mut()
                    .and_then(|authority| authority.abort_prepared_bootstrap(prepared))
                    .is_err()
                {
                    let _ = queue_reservation.quarantine();
                    return Err(BootBlockTransportError::ResourceBusy);
                }
                if queue_reservation.abort_unexposed().is_err() {
                    let _ = queue_reservation.quarantine();
                    return Err(BootBlockTransportError::ResourceBusy);
                }
                return Err(device_boot_error(error));
            }
        };
    // SAFETY: BootstrapPrepared is already visible in the sole device-owner record, the exact
    // DTB range remains HiveBase-private, and driver lease preparation rejects this owner state.
    let Some(registers) = (unsafe {
        VolatileVirtioMmio::from_exact_resource(spec.register_base, spec.register_bytes)
    }) else {
        if authority_mut()
            .and_then(|authority| authority.abort_prepared_bootstrap(prepared))
            .is_err()
        {
            let _ = queue_reservation.quarantine();
            return Err(BootBlockTransportError::ResourceBusy);
        }
        if queue_reservation.abort_unexposed().is_err() {
            let _ = queue_reservation.quarantine();
            return Err(BootBlockTransportError::ResourceBusy);
        }
        return Err(BootBlockTransportError::InvalidMmioResource);
    };
    let queue = BootVirtqueueMemory::from_boot_reservation(queue_reservation);
    match activate_modern_virtio_block(
        registers,
        spec.resource_digest,
        prepared.binding.physical_device,
        prepared.binding.resource_revision,
        queue,
    ) {
        Ok(mut adapter) => {
            let resource = adapter.resource_fact();
            let binding = match authority_mut().and_then(|authority| {
                authority.commit_bootstrap_owned(
                    &prepared,
                    resource,
                    adapter.queue_reservation_epoch(),
                )
            }) {
                Ok(binding) => binding,
                Err(_) => {
                    let reset = adapter.reset_before_owner_commit();
                    let queue_close = if reset.is_ok() {
                        adapter.close_queue_after_reset()
                    } else {
                        Err(BootBlockTransportError::DeviceResetFailed)
                    };
                    let closure = authority_mut().and_then(|authority| {
                        if reset.is_err() || queue_close.is_err() {
                            authority.quarantine_prepared_bootstrap(prepared)
                        } else {
                            authority.abort_prepared_bootstrap(prepared)
                        }
                    });
                    return Err(if closure.is_err() {
                        BootBlockTransportError::ResourceBusy
                    } else {
                        reset
                            .err()
                            .or_else(|| queue_close.err())
                            .unwrap_or(BootBlockTransportError::ResourceBusy)
                    });
                }
            };
            Ok(ProtectedBootBlockAdapter {
                binding,
                adapter: Some(adapter),
                quiesce: None,
            })
        }
        Err(error) => {
            let closure = authority_mut().and_then(|authority| {
                if matches!(
                    error,
                    BootBlockTransportError::DeviceResetFailed
                        | BootBlockTransportError::BootMemoryQuarantined
                ) {
                    authority.quarantine_prepared_bootstrap(prepared)
                } else {
                    authority.abort_prepared_bootstrap(prepared)
                }
            });
            if closure.is_err() {
                Err(BootBlockTransportError::ResourceBusy)
            } else {
                Err(error)
            }
        }
    }
}

fn quarantine_live_bootstrap_owner(
    binding: BootstrapOwnerBinding,
) -> Result<(), BootBlockTransportError> {
    authority_mut()
        .and_then(|authority| authority.quarantine_live_bootstrap(binding))
        .map_err(device_boot_error)
}

pub(crate) fn preflight_bootstrap_source_closed(
    receipt: &BootstrapQuiescedReceipt,
) -> Result<PreparedBootstrapSourceClosed, DeviceAuthorityError> {
    authority_mut()?.preflight_bootstrap_source_closed(receipt)
}

pub(crate) fn commit_bootstrap_source_closed(prepared: PreparedBootstrapSourceClosed) {
    authority_mut()
        .expect("source-close preflight fixed decision-hart device authority")
        .commit_bootstrap_source_closed(prepared);
}

fn device_boot_error(error: DeviceAuthorityError) -> BootBlockTransportError {
    match error {
        DeviceAuthorityError::AlreadyLeased | DeviceAuthorityError::WrongState => {
            BootBlockTransportError::ResourceBusy
        }
        _ => BootBlockTransportError::InvalidMmioResource,
    }
}

fn describe_virtio_transport(
    inventory: &PlatformInventory,
    node: NodeId,
) -> Result<Option<PlatformDeviceSpec>, DeviceAuthorityError> {
    let (window, resource) = single_mapping_window(inventory, node)?;
    let register_base = resource.base;
    let interrupt = exact_interrupt_property(inventory, node)?;
    // SAFETY：DTB 声明的 virtio-mmio resource 由 HiveBase 拥有；只读 identity
    // registers，不修改 device status/queue。
    let (magic, device_id) = unsafe {
        let base = register_base as usize as *const u32;
        (
            core::ptr::read_volatile(base),
            core::ptr::read_volatile(base.add(2)),
        )
    };
    // device_id=0 is an explicitly inventoried unpopulated transport. It is intentionally not a
    // PhysicalDevice and remains HiveBase-owned in the inventory.
    if magic == 0x7472_6976 && device_id == 0 {
        return Ok(None);
    }
    if magic != 0x7472_6976 || device_id == 0 {
        return Err(DeviceAuthorityError::InvalidSpec);
    }
    let class = match device_id {
        1 => DeviceClass::Network,
        2 => DeviceClass::Block,
        4 => DeviceClass::Entropy,
        _ => return Ok(None),
    };
    Ok(Some(PlatformDeviceSpec {
        platform_node: node.raw(),
        resource_digest: platform_resource_digest_from_inventory(
            inventory, node, resource, interrupt,
        )?,
        class,
        isolation: DmaIsolation::NoIommuBounce,
        resource_revision: 1,
        interface_revision: 1,
        interrupt_source: interrupt.map(|property| property.cells[0]),
        register_base,
        register_bytes: resource.bytes,
        windows: [Some(window), None, None, None],
    }))
}

fn describe_uart(
    inventory: &PlatformInventory,
    node: NodeId,
) -> Result<PlatformDeviceSpec, DeviceAuthorityError> {
    let (window, resource) = single_mapping_window(inventory, node)?;
    let interrupt = exact_interrupt_property(inventory, node)?;
    Ok(PlatformDeviceSpec {
        platform_node: node.raw(),
        resource_digest: platform_resource_digest_from_inventory(
            inventory, node, resource, interrupt,
        )?,
        class: DeviceClass::Uart,
        isolation: DmaIsolation::NoIommuBounce,
        resource_revision: 1,
        interface_revision: 1,
        interrupt_source: interrupt.map(|property| property.cells[0]),
        register_base: resource.base,
        register_bytes: resource.bytes,
        windows: [Some(window), None, None, None],
    })
}

fn single_mapping_window(
    inventory: &PlatformInventory,
    node: NodeId,
) -> Result<(DeviceResourceWindow, ResourceRange), DeviceAuthorityError> {
    let mut ranges = inventory
        .ranges()
        .iter()
        .filter(|range| range.node == node && range.kind == RangeKind::Mmio && range.enabled);
    let range = ranges.next().ok_or(DeviceAuthorityError::InvalidSpec)?;
    if ranges.next().is_some() {
        return Err(DeviceAuthorityError::InvalidSpec);
    }
    let end = range
        .base
        .checked_add(range.bytes)
        .ok_or(DeviceAuthorityError::InvalidSpec)?;
    let page_start = range.base & !(DEVICE_PAGE_BYTES - 1);
    let page_end = end
        .checked_add(DEVICE_PAGE_BYTES - 1)
        .map(|value| value & !(DEVICE_PAGE_BYTES - 1))
        .ok_or(DeviceAuthorityError::InvalidSpec)?;
    let pages = page_end
        .checked_sub(page_start)
        .map(|bytes| bytes / DEVICE_PAGE_BYTES)
        .and_then(|pages| u32::try_from(pages).ok())
        .ok_or(DeviceAuthorityError::InvalidSpec)?;
    DeviceResourceWindow::new(0, page_start, pages, true)
        .map(|window| (window, *range))
        .ok_or(DeviceAuthorityError::InvalidSpec)
}

fn exact_interrupt_property(
    inventory: &PlatformInventory,
    node: NodeId,
) -> Result<Option<InterruptProperty>, DeviceAuthorityError> {
    let mut properties = inventory
        .interrupts()
        .iter()
        .filter(|interrupt| interrupt.node == node);
    let Some(interrupt) = properties.next() else {
        return Ok(None);
    };
    if properties.next().is_some() || interrupt.extended || interrupt.cell_count != 1 {
        return Err(DeviceAuthorityError::InvalidSpec);
    }
    Ok(Some(*interrupt))
}

/// Collect and validate inventory facts for one D121 platform resource. Parser-local NodeId,
/// runtime PhysicalDeviceId and mutable device config are intentionally excluded. The shared
/// module owns the canonical hash byte order.
fn platform_resource_digest_from_inventory(
    inventory: &PlatformInventory,
    node: NodeId,
    resource: ResourceRange,
    interrupt: Option<InterruptProperty>,
) -> Result<[u8; 32], DeviceAuthorityError> {
    let resource_node = inventory
        .nodes()
        .iter()
        .find(|candidate| candidate.id == node)
        .ok_or(DeviceAuthorityError::InvalidSpec)?;
    let kind = match resource_node.kind {
        ResourceKind::Uart => PlatformResourceDigestKind::Uart,
        ResourceKind::VirtioMmioTransport => PlatformResourceDigestKind::VirtioMmioTransport,
        _ => return Err(DeviceAuthorityError::InvalidSpec),
    };
    let interrupt = match interrupt {
        Some(interrupt) => {
            let parent = inventory
                .nodes()
                .iter()
                .find(|candidate| candidate.phandle == interrupt.parent_phandle)
                .filter(|candidate| candidate.kind == ResourceKind::InterruptController)
                .ok_or(DeviceAuthorityError::InvalidSpec)?;
            let mut parent_ranges = inventory.ranges().iter().filter(|range| {
                range.node == parent.id && range.kind == RangeKind::Mmio && range.enabled
            });
            let parent_range = parent_ranges
                .next()
                .ok_or(DeviceAuthorityError::InvalidSpec)?;
            if parent_ranges.next().is_some() {
                return Err(DeviceAuthorityError::InvalidSpec);
            }
            Some(
                PlatformInterruptDigestInput::new(
                    parent.compatible_hash,
                    parent_range.base,
                    parent_range.bytes,
                    interrupt.extended,
                    interrupt.cell_count,
                    interrupt.cells,
                )
                .ok_or(DeviceAuthorityError::InvalidSpec)?,
            )
        }
        None => None,
    };
    let digest_input = PlatformResourceDigestInput::new(
        kind,
        resource_node.compatible_hash,
        resource.base,
        resource.bytes,
        interrupt,
    );
    if !digest_input.is_well_formed() {
        return Err(DeviceAuthorityError::InvalidSpec);
    }
    Ok(hash_platform_resource(digest_input))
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

fn status(error: DeviceAuthorityError) -> DeviceGatewayStatus {
    match error {
        DeviceAuthorityError::InvalidSpec | DeviceAuthorityError::InvalidDevice => {
            DeviceGatewayStatus::InvalidRequest
        }
        DeviceAuthorityError::InvalidLease
        | DeviceAuthorityError::StaleOperation
        | DeviceAuthorityError::GenerationRetired => DeviceGatewayStatus::Stale,
        DeviceAuthorityError::AlreadyLeased => DeviceGatewayStatus::Busy,
        DeviceAuthorityError::ResourceExhausted => DeviceGatewayStatus::Exhausted,
        DeviceAuthorityError::WrongState => DeviceGatewayStatus::WrongState,
    }
}

fn failure(error: DeviceAuthorityError) -> [u64; 8] {
    let mut out = [0; 8];
    out[0] = status(error) as u64;
    out
}

fn grant_words(grant: PhysicalDeviceLeaseGrant) -> [u64; 8] {
    [
        DeviceGatewayStatus::Success as u64,
        grant.lease().packed(),
        grant.lease_epoch(),
        grant.resource_revision(),
        grant.physical_device().packed(),
        grant.workspace().packed(),
        grant.class() as u64 | ((grant.isolation() as u64) << 16),
        grant.interface_revision() as u64,
    ]
}

fn resolution_words(resolution: PhysicalDeviceResolution) -> [u64; 8] {
    let digest = resolution.resource_digest();
    [
        DeviceGatewayStatus::Success as u64,
        resolution.physical_device().packed(),
        resolution.resource_revision(),
        resolution.class() as u64
            | ((resolution.isolation() as u64) << 16)
            | ((resolution.interface_revision() as u64) << 32),
        u64::from_le_bytes(digest[0..8].try_into().expect("fixed digest word")),
        u64::from_le_bytes(digest[8..16].try_into().expect("fixed digest word")),
        u64::from_le_bytes(digest[16..24].try_into().expect("fixed digest word")),
        u64::from_le_bytes(digest[24..32].try_into().expect("fixed digest word")),
    ]
}

fn mmio_grant_words(grant: DeviceMmioApertureGrant) -> [u64; 8] {
    [
        DeviceGatewayStatus::Success as u64,
        grant.aperture().packed(),
        grant.lease().packed(),
        grant.lease_epoch(),
        grant.workspace().packed(),
        grant.operation().raw(),
        grant.gpa_base(),
        grant.page_count() as u64 | ((grant.writable() as u64) << 32),
    ]
}

fn mmio_unmap_words(receipt: DeviceMmioUnmapReceipt) -> [u64; 8] {
    [
        DeviceGatewayStatus::Success as u64,
        receipt.aperture().packed(),
        receipt.lease().packed(),
        receipt.lease_epoch(),
        receipt.mapping_operation().raw(),
        receipt.unmap_operation().raw(),
        0,
        0,
    ]
}

/// VS-kernel→HS 私有 gateway 的唯一分发面。`args` 对应 guest a0..a5；workspace
/// 永远从当前 guest 反查，args 中不存在 workspace 字段。
pub fn gateway_dispatch(function: u64, args: [u64; 6]) -> [u64; 8] {
    let workspace = match crate::workspace::current_resource_identity() {
        Some(workspace) => workspace,
        None => return failure(DeviceAuthorityError::InvalidSpec),
    };
    gateway_dispatch_for_workspace(function, args, workspace)
}

fn gateway_dispatch_for_workspace(
    function: u64,
    args: [u64; 6],
    workspace: WorkspaceResourceIdentity,
) -> [u64; 8] {
    let frozen = match crate::platform::frozen_receipt() {
        Some(receipt) => receipt,
        None => return failure(DeviceAuthorityError::WrongState),
    };
    let function = match DeviceGatewayFunction::from_raw(function) {
        Some(function) => function,
        None => return failure(DeviceAuthorityError::InvalidSpec),
    };
    let authority = match authority_mut() {
        Ok(authority) => authority,
        Err(error) => return failure(error),
    };
    if !authority.admits_frozen_inventory(frozen) {
        return failure(DeviceAuthorityError::WrongState);
    }
    gateway_dispatch_base(function, args, workspace, authority)
}

fn gateway_dispatch_base<const DEVICES: usize, const LEASES: usize>(
    function: DeviceGatewayFunction,
    args: [u64; 6],
    workspace: WorkspaceResourceIdentity,
    authority: &mut PhysicalDeviceAuthority<DEVICES, LEASES>,
) -> [u64; 8] {
    match function {
        DeviceGatewayFunction::PrepareLease => {
            if args[1] == 0 || args[1] > u32::MAX as u64 || args[3..] != [0; 3] {
                return failure(DeviceAuthorityError::InvalidSpec);
            }
            let device = match PhysicalDeviceId::from_packed(args[0]) {
                Some(device) => device,
                None => return failure(DeviceAuthorityError::InvalidDevice),
            };
            let operation = match DeviceGatewayOperationId::new(args[2]) {
                Some(operation) => operation,
                None => return failure(DeviceAuthorityError::StaleOperation),
            };
            match authority.prepare_lease(device, workspace, args[1] as u32, operation) {
                Ok(PrepareLeaseOutcome::Prepared(prepared)) => {
                    let mut out = [0; 8];
                    out[0] = DeviceGatewayStatus::Success as u64;
                    out[1] = prepared.lease.packed();
                    out
                }
                Ok(PrepareLeaseOutcome::AlreadyCommitted(grant)) => grant_words(grant),
                Err(error) => failure(error),
            }
        }
        DeviceGatewayFunction::CommitLease => {
            if args[2..] != [0; 4] {
                return failure(DeviceAuthorityError::InvalidSpec);
            }
            let lease = match DeviceLeaseId::from_packed(args[0]) {
                Some(lease) => lease,
                None => return failure(DeviceAuthorityError::InvalidLease),
            };
            let operation = match DeviceGatewayOperationId::new(args[1]) {
                Some(operation) => operation,
                None => return failure(DeviceAuthorityError::StaleOperation),
            };
            match authority.commit_lease(PreparedDeviceLease { lease, operation }) {
                Ok(grant) => grant_words(grant),
                Err(error) => failure(error),
            }
        }
        DeviceGatewayFunction::AbortLease => {
            if args[2..] != [0; 4] {
                return failure(DeviceAuthorityError::InvalidSpec);
            }
            let lease = match DeviceLeaseId::from_packed(args[0]) {
                Some(lease) => lease,
                None => return failure(DeviceAuthorityError::InvalidLease),
            };
            let operation = match DeviceGatewayOperationId::new(args[1]) {
                Some(operation) => operation,
                None => return failure(DeviceAuthorityError::StaleOperation),
            };
            match authority.abort_lease(PreparedDeviceLease { lease, operation }) {
                Ok(()) => [0; 8],
                Err(error) => failure(error),
            }
        }
        DeviceGatewayFunction::ReadLiveGrant => {
            if args[1..] != [0; 5] {
                return failure(DeviceAuthorityError::InvalidSpec);
            }
            let lease = match DeviceLeaseId::from_packed(args[0]) {
                Some(lease) => lease,
                None => return failure(DeviceAuthorityError::InvalidLease),
            };
            match authority.live_grant(lease) {
                Ok(grant) => grant_words(grant),
                Err(error) => failure(error),
            }
        }
        DeviceGatewayFunction::ReadWindow => {
            if args[2..] != [0; 4] {
                return failure(DeviceAuthorityError::InvalidSpec);
            }
            let lease = match DeviceLeaseId::from_packed(args[0]) {
                Some(lease) => lease,
                None => return failure(DeviceAuthorityError::InvalidLease),
            };
            let ordinal = args[1] as usize;
            let grant = match authority.live_grant(lease) {
                Ok(grant) => grant,
                Err(error) => return failure(error),
            };
            let Some(window) = grant.windows().get(ordinal).copied() else {
                return failure(DeviceAuthorityError::InvalidSpec);
            };
            [
                DeviceGatewayStatus::Success as u64,
                window.index() as u64,
                window.page_count() as u64,
                window.writable() as u64,
                grant.lease_epoch(),
                0,
                0,
                0,
            ]
        }
        DeviceGatewayFunction::BeginRevoke => {
            if args[2..] != [0; 4] {
                return failure(DeviceAuthorityError::InvalidSpec);
            }
            let lease = match DeviceLeaseId::from_packed(args[0]) {
                Some(lease) => lease,
                None => return failure(DeviceAuthorityError::InvalidLease),
            };
            let operation = match DeviceGatewayOperationId::new(args[1]) {
                Some(operation) => operation,
                None => return failure(DeviceAuthorityError::StaleOperation),
            };
            match authority.begin_revoke(lease, operation) {
                Ok(ticket) => [
                    DeviceGatewayStatus::Success as u64,
                    ticket.lease.packed(),
                    ticket.operation.raw(),
                    0,
                    0,
                    0,
                    0,
                    0,
                ],
                Err(error) => failure(error),
            }
        }
        DeviceGatewayFunction::ResolveResource => {
            if args[4] != 0 || args[5] != 0 {
                return failure(DeviceAuthorityError::InvalidSpec);
            }
            let mut digest = [0u8; 32];
            for (index, word) in args[..4].iter().copied().enumerate() {
                digest[index * 8..index * 8 + 8].copy_from_slice(&word.to_le_bytes());
            }
            match authority.resolve_resource(digest) {
                Ok(resolution) => resolution_words(resolution),
                Err(error) => failure(error),
            }
        }
        DeviceGatewayFunction::PrepareMmio
        | DeviceGatewayFunction::CommitMmio
        | DeviceGatewayFunction::AbortMmio
        | DeviceGatewayFunction::UnmapMmio
        | DeviceGatewayFunction::ReleaseMmio
        | DeviceGatewayFunction::PrepareDmaBacking
        | DeviceGatewayFunction::CommitDmaBacking
        | DeviceGatewayFunction::AbortDmaBacking
        | DeviceGatewayFunction::UnpinDmaBacking
        | DeviceGatewayFunction::ReleaseDmaBacking
        | DeviceGatewayFunction::PrepareDmaBinding
        | DeviceGatewayFunction::CommitDmaBinding
        | DeviceGatewayFunction::AbortDmaBinding
        | DeviceGatewayFunction::UnmapDmaBinding
        | DeviceGatewayFunction::ReleaseDmaBinding
        | DeviceGatewayFunction::ReadInterruptClaim
        | DeviceGatewayFunction::CompleteInterruptClaim
        | DeviceGatewayFunction::StopAndReleaseDevice => failure(DeviceAuthorityError::WrongState),
    }
}

/// Formal raw-kernel Device gateway. The caller identity is supplied only by the stopped
/// record-embedded trap frame after the boot composite has verified workspace/root/hart
/// provenance. The register payload never contains a workspace selector or host address.
pub(crate) fn gateway_dispatch_formal<B: GStageMmioBackend, const APERTURES: usize>(
    function: u64,
    args: [u64; 6],
    workspace: WorkspaceResourceIdentity,
    apertures: &mut MmioApertureAuthority<APERTURES>,
    backend: &mut B,
) -> [u64; 8] {
    let function = match DeviceGatewayFunction::from_raw(function) {
        Some(function) => function,
        None => return failure(DeviceAuthorityError::InvalidSpec),
    };
    if !matches!(
        function,
        DeviceGatewayFunction::PrepareMmio
            | DeviceGatewayFunction::CommitMmio
            | DeviceGatewayFunction::AbortMmio
            | DeviceGatewayFunction::UnmapMmio
            | DeviceGatewayFunction::ReleaseMmio
    ) {
        return gateway_dispatch_for_workspace(function as u64, args, workspace);
    }
    let frozen = match crate::platform::frozen_receipt() {
        Some(receipt) => receipt,
        None => return failure(DeviceAuthorityError::WrongState),
    };
    let authority = match authority_mut() {
        Ok(authority) => authority,
        Err(error) => return failure(error),
    };
    if !authority.admits_frozen_inventory(frozen) {
        return failure(DeviceAuthorityError::WrongState);
    }
    gateway_dispatch_mmio(function, args, workspace, authority, apertures, backend)
}

/// Formal DMA half of the same private Device extension. The composite owner supplies all
/// generation-local ledgers and the pre-bound control page; this function obtains the sole frozen
/// physical-device authority and admits only functions 12..=21. No register can select a control
/// address, backing workspace or host-physical page.
#[allow(clippy::too_many_arguments)]
pub(crate) fn gateway_dispatch_formal_dma<
    const PINS: usize,
    const WORKSPACES: usize,
    const BINDINGS: usize,
    PB: DmaBackingPinBackend,
    DB: DmaDeviceBindingBackend,
    C: DmaControlPageBackend,
>(
    function: DeviceGatewayFunction,
    args: [u64; 6],
    workspace: WorkspaceResourceIdentity,
    backings: &mut DmaBackingPinAuthority<PINS, WORKSPACES>,
    pin_backend: &mut PB,
    bindings: &mut DmaDeviceBindingAuthority<BINDINGS>,
    binding_backend: &mut DB,
    control: &mut C,
) -> [u64; 8] {
    if !matches!(
        function,
        DeviceGatewayFunction::PrepareDmaBacking
            | DeviceGatewayFunction::CommitDmaBacking
            | DeviceGatewayFunction::AbortDmaBacking
            | DeviceGatewayFunction::UnpinDmaBacking
            | DeviceGatewayFunction::ReleaseDmaBacking
            | DeviceGatewayFunction::PrepareDmaBinding
            | DeviceGatewayFunction::CommitDmaBinding
            | DeviceGatewayFunction::AbortDmaBinding
            | DeviceGatewayFunction::UnmapDmaBinding
            | DeviceGatewayFunction::ReleaseDmaBinding
    ) {
        return failure(DeviceAuthorityError::InvalidSpec);
    }
    let frozen = match crate::platform::frozen_receipt() {
        Some(receipt) => receipt,
        None => return failure(DeviceAuthorityError::WrongState),
    };
    let devices = match authority_mut() {
        Ok(authority) => authority,
        Err(error) => return failure(error),
    };
    if !devices.admits_frozen_inventory(frozen) {
        return failure(DeviceAuthorityError::WrongState);
    }
    gateway_dispatch_dma(
        function,
        args,
        workspace,
        devices,
        backings,
        pin_backend,
        bindings,
        binding_backend,
        control,
    )
}

fn gateway_dispatch_mmio<
    B: GStageMmioBackend,
    const DEVICES: usize,
    const LEASES: usize,
    const APERTURES: usize,
>(
    function: DeviceGatewayFunction,
    args: [u64; 6],
    workspace: WorkspaceResourceIdentity,
    authority: &mut PhysicalDeviceAuthority<DEVICES, LEASES>,
    apertures: &mut MmioApertureAuthority<APERTURES>,
    backend: &mut B,
) -> [u64; 8] {
    match function {
        DeviceGatewayFunction::PrepareMmio => {
            if args[1] > u16::MAX as u64 || args[4] > 1 {
                return failure(DeviceAuthorityError::InvalidSpec);
            }
            let lease = match DeviceLeaseId::from_packed(args[0]) {
                Some(lease) => lease,
                None => return failure(DeviceAuthorityError::InvalidLease),
            };
            let operation = match DeviceGatewayOperationId::new(args[5]) {
                Some(operation) => operation,
                None => return failure(DeviceAuthorityError::StaleOperation),
            };
            match apertures.prepare(
                authority,
                backend,
                lease,
                workspace,
                args[1] as u16,
                args[2],
                args[3],
                args[4] == 1,
                operation,
            ) {
                Ok(PrepareMmioApertureOutcome::Prepared(prepared)) => [
                    DeviceGatewayStatus::Success as u64,
                    prepared.aperture.packed(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                ],
                Ok(PrepareMmioApertureOutcome::AlreadyCommitted(grant)) => mmio_grant_words(grant),
                Ok(PrepareMmioApertureOutcome::TerminalAborted) => {
                    let mut words = [0; 8];
                    words[0] = DeviceGatewayStatus::TerminalAborted as u64;
                    words
                }
                Err(error) => failure(error),
            }
        }
        DeviceGatewayFunction::CommitMmio | DeviceGatewayFunction::AbortMmio => {
            if args[2..] != [0; 4] {
                return failure(DeviceAuthorityError::InvalidSpec);
            }
            let aperture = match DeviceApertureId::from_packed(args[0]) {
                Some(aperture) => aperture,
                None => return failure(DeviceAuthorityError::InvalidLease),
            };
            let operation = match DeviceGatewayOperationId::new(args[1]) {
                Some(operation) => operation,
                None => return failure(DeviceAuthorityError::StaleOperation),
            };
            let prepared = PreparedMmioAperture {
                aperture,
                operation,
            };
            if function == DeviceGatewayFunction::CommitMmio {
                match apertures.commit(backend, prepared) {
                    Ok(grant) => mmio_grant_words(grant),
                    Err(error) => failure(error),
                }
            } else {
                match apertures.abort(authority, backend, prepared) {
                    Ok(()) => [0; 8],
                    Err(error) => failure(error),
                }
            }
        }
        DeviceGatewayFunction::UnmapMmio => {
            if args[2..] != [0; 4] {
                return failure(DeviceAuthorityError::InvalidSpec);
            }
            let aperture = match DeviceApertureId::from_packed(args[0]) {
                Some(aperture) => aperture,
                None => return failure(DeviceAuthorityError::InvalidLease),
            };
            let operation = match DeviceGatewayOperationId::new(args[1]) {
                Some(operation) => operation,
                None => return failure(DeviceAuthorityError::StaleOperation),
            };
            match apertures.unmap(authority, backend, aperture, operation) {
                Ok(receipt) => mmio_unmap_words(receipt),
                Err(error) => failure(error),
            }
        }
        DeviceGatewayFunction::ReleaseMmio => {
            if args[5] != 0 {
                return failure(DeviceAuthorityError::InvalidSpec);
            }
            let receipt = DeviceMmioUnmapReceipt::new(
                match DeviceApertureId::from_packed(args[0]) {
                    Some(aperture) => aperture,
                    None => return failure(DeviceAuthorityError::InvalidLease),
                },
                match DeviceLeaseId::from_packed(args[1]) {
                    Some(lease) => lease,
                    None => return failure(DeviceAuthorityError::InvalidLease),
                },
                args[2],
                match DeviceGatewayOperationId::new(args[3]) {
                    Some(operation) => operation,
                    None => return failure(DeviceAuthorityError::StaleOperation),
                },
                match DeviceGatewayOperationId::new(args[4]) {
                    Some(operation) => operation,
                    None => return failure(DeviceAuthorityError::StaleOperation),
                },
            );
            let Some(receipt) = receipt else {
                return failure(DeviceAuthorityError::InvalidSpec);
            };
            match apertures.release(authority, receipt) {
                Ok(()) => [0; 8],
                Err(error) => failure(error),
            }
        }
        DeviceGatewayFunction::PrepareLease
        | DeviceGatewayFunction::CommitLease
        | DeviceGatewayFunction::AbortLease
        | DeviceGatewayFunction::ReadLiveGrant
        | DeviceGatewayFunction::ReadWindow
        | DeviceGatewayFunction::BeginRevoke
        | DeviceGatewayFunction::ResolveResource
        | DeviceGatewayFunction::PrepareDmaBacking
        | DeviceGatewayFunction::CommitDmaBacking
        | DeviceGatewayFunction::AbortDmaBacking
        | DeviceGatewayFunction::UnpinDmaBacking
        | DeviceGatewayFunction::ReleaseDmaBacking
        | DeviceGatewayFunction::PrepareDmaBinding
        | DeviceGatewayFunction::CommitDmaBinding
        | DeviceGatewayFunction::AbortDmaBinding
        | DeviceGatewayFunction::UnmapDmaBinding
        | DeviceGatewayFunction::ReleaseDmaBinding
        | DeviceGatewayFunction::ReadInterruptClaim
        | DeviceGatewayFunction::CompleteInterruptClaim
        | DeviceGatewayFunction::StopAndReleaseDevice => {
            unreachable!("base gateway returned above")
        }
    }
}

/// Access to the one generation-bound DMA control page. The production implementation must be
/// owned by the formal boot composite; this trait deliberately has no address-taking method.
pub(crate) trait DmaControlPageBackend {
    fn read_page(
        &self,
        page: &mut [u8; DMA_CONTROL_PAGE_BYTES],
    ) -> Result<(), DeviceAuthorityError>;
    fn write_page(
        &mut self,
        page: &[u8; DMA_CONTROL_PAGE_BYTES],
    ) -> Result<(), DeviceAuthorityError>;
}

fn read_dma_control_block<C: DmaControlPageBackend>(
    control: &C,
    workspace: WorkspaceResourceIdentity,
) -> Result<DmaBackingControlBlock, DeviceAuthorityError> {
    fence(Ordering::Acquire);
    let mut page = [0u8; DMA_CONTROL_PAGE_BYTES];
    control.read_page(&mut page)?;
    let block =
        DmaBackingControlBlock::decode_page(&page).ok_or(DeviceAuthorityError::InvalidSpec)?;
    if block.workspace() != workspace {
        return Err(DeviceAuthorityError::InvalidSpec);
    }
    Ok(block)
}

fn write_dma_control_block<C: DmaControlPageBackend>(
    control: &mut C,
    block: DmaBackingControlBlock,
) -> Result<(), DeviceAuthorityError> {
    let mut page = [0u8; DMA_CONTROL_PAGE_BYTES];
    block.encode_page(&mut page);
    control.write_page(&page)?;
    fence(Ordering::Release);
    Ok(())
}

fn dma_backing_grant_matches_block(
    grant: DmaBackingPinGrant,
    block: &DmaBackingControlBlock,
) -> bool {
    grant.workspace() == block.workspace()
        && grant.page_count() as usize == block.record_count()
        && grant.page_set_digest() == block.page_set_digest()
        && grant.kind() == block.kind()
        && grant.allowed_direction() == block.allowed_direction()
        && grant.operation() == block.operation()
}

fn dma_binding_grant_words(grant: DmaDeviceBindingGrant) -> [u64; 8] {
    [
        DeviceGatewayStatus::Success as u64,
        grant.binding().packed(),
        grant.lease().packed(),
        grant.lease_epoch(),
        grant.backing().packed(),
        grant.mapping_operation().raw(),
        grant.device_address().raw(),
        0,
    ]
}

fn dma_binding_unmap_words(receipt: DmaDeviceUnmapReceipt) -> [u64; 8] {
    [
        DeviceGatewayStatus::Success as u64,
        receipt.binding().packed(),
        receipt.lease().packed(),
        receipt.lease_epoch(),
        receipt.backing().packed(),
        receipt.mapping_operation().raw(),
        receipt.unmap_operation().raw(),
        0,
    ]
}

/// Unreachable C3 mechanism seam for functions 12..=21. The formal owner does not call this yet;
/// host tests exercise the complete wire against the same bounded authorities that production
/// will move into the BootGeneration composite.
#[allow(clippy::too_many_arguments)]
pub(crate) fn gateway_dispatch_dma<
    const DEVICES: usize,
    const LEASES: usize,
    const PINS: usize,
    const WORKSPACES: usize,
    const BINDINGS: usize,
    PB: DmaBackingPinBackend,
    DB: DmaDeviceBindingBackend,
    C: DmaControlPageBackend,
>(
    function: DeviceGatewayFunction,
    args: [u64; 6],
    workspace: WorkspaceResourceIdentity,
    devices: &mut PhysicalDeviceAuthority<DEVICES, LEASES>,
    backings: &mut DmaBackingPinAuthority<PINS, WORKSPACES>,
    pin_backend: &mut PB,
    bindings: &mut DmaDeviceBindingAuthority<BINDINGS>,
    binding_backend: &mut DB,
    control: &mut C,
) -> [u64; 8] {
    match function {
        DeviceGatewayFunction::PrepareDmaBacking => {
            if args != [0; 6] {
                return failure(DeviceAuthorityError::InvalidSpec);
            }
            let request = match read_dma_control_block(control, workspace) {
                Ok(block) if block.phase() == DmaBackingControlPhase::Request => block,
                Ok(_) => return failure(DeviceAuthorityError::WrongState),
                Err(error) => return failure(error),
            };
            let records = request.records();
            let first = records[0];
            let first = match DmaBackingPage::new(first.gpa(), first.backing_operation()) {
                Some(page) => page,
                None => return failure(DeviceAuthorityError::InvalidSpec),
            };
            let mut pages = [first; DMA_BACKING_PAGE_LIMIT];
            for (slot, record) in pages.iter_mut().zip(records.iter().copied()) {
                *slot = match DmaBackingPage::new(record.gpa(), record.backing_operation()) {
                    Some(page) => page,
                    None => return failure(DeviceAuthorityError::InvalidSpec),
                };
            }
            let outcome = backings.prepare(
                pin_backend,
                workspace,
                &pages[..records.len()],
                request.page_set_digest(),
                request.kind(),
                request.allowed_direction(),
                request.operation(),
            );
            let (status, response) = match outcome {
                Ok(PrepareDmaBackingOutcome::Prepared(prepared)) => (
                    DeviceGatewayStatus::Success,
                    request.prepared_response(prepared.pin),
                ),
                Ok(PrepareDmaBackingOutcome::AlreadyCommitted(grant))
                    if dma_backing_grant_matches_block(grant, &request) =>
                {
                    (
                        DeviceGatewayStatus::Success,
                        request.committed_response(grant.backing()),
                    )
                }
                Ok(PrepareDmaBackingOutcome::TerminalAborted(backing)) => (
                    DeviceGatewayStatus::TerminalAborted,
                    request.terminal_aborted_response(backing),
                ),
                Ok(PrepareDmaBackingOutcome::AlreadyCommitted(_)) => {
                    return failure(DeviceAuthorityError::InvalidSpec)
                }
                Err(error) => return failure(error),
            };
            let Some(response) = response else {
                return failure(DeviceAuthorityError::InvalidSpec);
            };
            if let Err(error) = write_dma_control_block(control, response) {
                return failure(error);
            }
            let mut words = [0; 8];
            words[0] = status as u64;
            words
        }
        DeviceGatewayFunction::CommitDmaBacking | DeviceGatewayFunction::AbortDmaBacking => {
            if args[2..] != [0; 4] {
                return failure(DeviceAuthorityError::InvalidSpec);
            }
            let backing = match DmaBackingPinId::from_packed(args[0]) {
                Some(backing) => backing,
                None => return failure(DeviceAuthorityError::InvalidLease),
            };
            let operation = match DeviceGatewayOperationId::new(args[1]) {
                Some(operation) => operation,
                None => return failure(DeviceAuthorityError::StaleOperation),
            };
            let request = match read_dma_control_block(control, workspace) {
                Ok(block)
                    if block.phase() == DmaBackingControlPhase::Prepared
                        && block.backing() == Some(backing)
                        && block.operation() == operation =>
                {
                    block
                }
                Ok(_) => return failure(DeviceAuthorityError::WrongState),
                Err(error) => return failure(error),
            };
            let prepared = PreparedDmaBackingPin {
                pin: backing,
                operation,
            };
            let response = if function == DeviceGatewayFunction::CommitDmaBacking {
                let grant = match backings.commit(pin_backend, prepared) {
                    Ok(grant) if dma_backing_grant_matches_block(grant, &request) => grant,
                    Ok(_) => return failure(DeviceAuthorityError::InvalidSpec),
                    Err(error) => return failure(error),
                };
                request.committed_response(grant.backing())
            } else {
                if let Err(error) = backings.abort(pin_backend, prepared) {
                    return failure(error);
                }
                request.terminal_aborted_response(backing)
            };
            let Some(response) = response else {
                return failure(DeviceAuthorityError::InvalidSpec);
            };
            if let Err(error) = write_dma_control_block(control, response) {
                return failure(error);
            }
            [0; 8]
        }
        DeviceGatewayFunction::UnpinDmaBacking => {
            if args[3..] != [0; 3] {
                return failure(DeviceAuthorityError::InvalidSpec);
            }
            let backing = match DmaBackingPinId::from_packed(args[0]) {
                Some(backing) => backing,
                None => return failure(DeviceAuthorityError::InvalidLease),
            };
            let pin_operation = match DeviceGatewayOperationId::new(args[1]) {
                Some(operation) => operation,
                None => return failure(DeviceAuthorityError::StaleOperation),
            };
            let unpin_operation = match DeviceGatewayOperationId::new(args[2]) {
                Some(operation) => operation,
                None => return failure(DeviceAuthorityError::StaleOperation),
            };
            let grant = match backings.unpin(pin_backend, backing, unpin_operation) {
                Ok(grant)
                    if grant.workspace() == workspace && grant.pin_operation() == pin_operation =>
                {
                    grant
                }
                Ok(_) => return failure(DeviceAuthorityError::InvalidSpec),
                Err(error) => return failure(error),
            };
            let digest = grant.page_set_digest();
            [
                DeviceGatewayStatus::Success as u64,
                backing.packed(),
                pin_operation.raw(),
                unpin_operation.raw(),
                u64::from_le_bytes(digest[0..8].try_into().expect("fixed digest word")),
                u64::from_le_bytes(digest[8..16].try_into().expect("fixed digest word")),
                u64::from_le_bytes(digest[16..24].try_into().expect("fixed digest word")),
                u64::from_le_bytes(digest[24..32].try_into().expect("fixed digest word")),
            ]
        }
        DeviceGatewayFunction::ReleaseDmaBacking => {
            if args[3..] != [0; 3] {
                return failure(DeviceAuthorityError::InvalidSpec);
            }
            let backing = match DmaBackingPinId::from_packed(args[0]) {
                Some(backing) => backing,
                None => return failure(DeviceAuthorityError::InvalidLease),
            };
            let pin_operation = match DeviceGatewayOperationId::new(args[1]) {
                Some(operation) => operation,
                None => return failure(DeviceAuthorityError::StaleOperation),
            };
            let unpin_operation = match DeviceGatewayOperationId::new(args[2]) {
                Some(operation) => operation,
                None => return failure(DeviceAuthorityError::StaleOperation),
            };
            match backings.release_unpinned_by_identity(
                backing,
                workspace,
                pin_operation,
                unpin_operation,
            ) {
                Ok(()) => [0; 8],
                Err(error) => failure(error),
            }
        }
        DeviceGatewayFunction::PrepareDmaBinding => {
            let lease = match DeviceLeaseId::from_packed(args[0]) {
                Some(lease) => lease,
                None => return failure(DeviceAuthorityError::InvalidLease),
            };
            let backing = match DmaBackingPinId::from_packed(args[1]) {
                Some(backing) => backing,
                None => return failure(DeviceAuthorityError::InvalidLease),
            };
            let direction = match DmaDirection::from_raw(args[4] as u8) {
                Some(direction) if args[4] <= u8::MAX as u64 => direction,
                _ => return failure(DeviceAuthorityError::InvalidSpec),
            };
            let operation = match DeviceGatewayOperationId::new(args[5]) {
                Some(operation) => operation,
                None => return failure(DeviceAuthorityError::StaleOperation),
            };
            match bindings.prepare(
                devices,
                backings,
                binding_backend,
                lease,
                workspace,
                backing,
                args[2],
                args[3],
                direction,
                operation,
            ) {
                Ok(PrepareDmaDeviceBindingOutcome::Prepared(prepared)) => [
                    DeviceGatewayStatus::Success as u64,
                    prepared.binding.packed(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                ],
                Ok(PrepareDmaDeviceBindingOutcome::AlreadyCommitted(grant)) => {
                    dma_binding_grant_words(grant)
                }
                Ok(PrepareDmaDeviceBindingOutcome::TerminalAborted) => {
                    let mut words = [0; 8];
                    words[0] = DeviceGatewayStatus::TerminalAborted as u64;
                    words
                }
                Err(error) => failure(error),
            }
        }
        DeviceGatewayFunction::CommitDmaBinding | DeviceGatewayFunction::AbortDmaBinding => {
            if args[2..] != [0; 4] {
                return failure(DeviceAuthorityError::InvalidSpec);
            }
            let binding = match DmaDeviceBindingId::from_packed(args[0]) {
                Some(binding) => binding,
                None => return failure(DeviceAuthorityError::InvalidLease),
            };
            let operation = match DeviceGatewayOperationId::new(args[1]) {
                Some(operation) => operation,
                None => return failure(DeviceAuthorityError::StaleOperation),
            };
            let prepared = PreparedDmaDeviceBinding { binding, operation };
            if function == DeviceGatewayFunction::CommitDmaBinding {
                match bindings.commit(binding_backend, prepared) {
                    Ok(grant) => dma_binding_grant_words(grant),
                    Err(error) => failure(error),
                }
            } else {
                match bindings.abort(devices, backings, binding_backend, prepared) {
                    Ok(()) => [0; 8],
                    Err(error) => failure(error),
                }
            }
        }
        DeviceGatewayFunction::UnmapDmaBinding => {
            if args[2..] != [0; 4] {
                return failure(DeviceAuthorityError::InvalidSpec);
            }
            let binding = match DmaDeviceBindingId::from_packed(args[0]) {
                Some(binding) => binding,
                None => return failure(DeviceAuthorityError::InvalidLease),
            };
            let operation = match DeviceGatewayOperationId::new(args[1]) {
                Some(operation) => operation,
                None => return failure(DeviceAuthorityError::StaleOperation),
            };
            match bindings.unmap(devices, binding_backend, binding, operation) {
                Ok(receipt) => dma_binding_unmap_words(receipt),
                Err(error) => failure(error),
            }
        }
        DeviceGatewayFunction::ReleaseDmaBinding => {
            let receipt = DmaDeviceUnmapReceipt::new(
                match DmaDeviceBindingId::from_packed(args[0]) {
                    Some(binding) => binding,
                    None => return failure(DeviceAuthorityError::InvalidLease),
                },
                match DeviceLeaseId::from_packed(args[1]) {
                    Some(lease) => lease,
                    None => return failure(DeviceAuthorityError::InvalidLease),
                },
                args[2],
                match DmaBackingPinId::from_packed(args[3]) {
                    Some(backing) => backing,
                    None => return failure(DeviceAuthorityError::InvalidLease),
                },
                match DeviceGatewayOperationId::new(args[4]) {
                    Some(operation) => operation,
                    None => return failure(DeviceAuthorityError::StaleOperation),
                },
                match DeviceGatewayOperationId::new(args[5]) {
                    Some(operation) => operation,
                    None => return failure(DeviceAuthorityError::StaleOperation),
                },
            );
            let Some(receipt) = receipt else {
                return failure(DeviceAuthorityError::InvalidSpec);
            };
            match bindings.release(devices, backings, receipt) {
                Ok(()) => [0; 8],
                Err(error) => failure(error),
            }
        }
        DeviceGatewayFunction::PrepareLease
        | DeviceGatewayFunction::CommitLease
        | DeviceGatewayFunction::AbortLease
        | DeviceGatewayFunction::ReadLiveGrant
        | DeviceGatewayFunction::ReadWindow
        | DeviceGatewayFunction::BeginRevoke
        | DeviceGatewayFunction::ResolveResource
        | DeviceGatewayFunction::PrepareMmio
        | DeviceGatewayFunction::CommitMmio
        | DeviceGatewayFunction::AbortMmio
        | DeviceGatewayFunction::UnmapMmio
        | DeviceGatewayFunction::ReleaseMmio
        | DeviceGatewayFunction::ReadInterruptClaim
        | DeviceGatewayFunction::CompleteInterruptClaim
        | DeviceGatewayFunction::StopAndReleaseDevice => failure(DeviceAuthorityError::WrongState),
    }
}

/// Host-testable private interrupt seam for functions 22/23. Production formal dispatch keeps
/// both functions unreachable until the external-interrupt backend and BootGeneration owner move
/// into the same atomic cutover.
pub(crate) fn gateway_dispatch_interrupt<
    const DEVICES: usize,
    const LEASES: usize,
    B: DeviceInterruptCompletionBackend + DeviceHardwareStopBackend,
>(
    function: DeviceGatewayFunction,
    args: [u64; 6],
    workspace: WorkspaceResourceIdentity,
    devices: &mut PhysicalDeviceAuthority<DEVICES, LEASES>,
    backend: &mut B,
) -> [u64; 8] {
    match function {
        DeviceGatewayFunction::ReadInterruptClaim => {
            if args != [0; 6] {
                return failure(DeviceAuthorityError::InvalidSpec);
            }
            match devices.read_interrupt_claim(workspace) {
                Ok(Some(claim)) => [
                    DeviceGatewayStatus::Success as u64,
                    claim.route().packed(),
                    claim.physical_device().packed(),
                    claim.lease().packed(),
                    claim.lease_epoch(),
                    claim.route_epoch(),
                    claim.claim_sequence(),
                    0,
                ],
                Ok(None) => {
                    let mut words = [0; 8];
                    words[0] = DeviceGatewayStatus::Busy as u64;
                    words
                }
                Err(error) => failure(error),
            }
        }
        DeviceGatewayFunction::CompleteInterruptClaim => {
            let route = match DeviceInterruptRouteId::from_packed(args[0]) {
                Some(route) => route,
                None => return failure(DeviceAuthorityError::InvalidLease),
            };
            let physical_device = match PhysicalDeviceId::from_packed(args[1]) {
                Some(device) => device,
                None => return failure(DeviceAuthorityError::InvalidDevice),
            };
            let lease = match DeviceLeaseId::from_packed(args[2]) {
                Some(lease) => lease,
                None => return failure(DeviceAuthorityError::InvalidLease),
            };
            let claim = DeviceInterruptClaimGrant::new(
                route,
                physical_device,
                lease,
                args[3],
                args[4],
                args[5],
            );
            let Some(claim) = claim else {
                return failure(DeviceAuthorityError::InvalidSpec);
            };
            match devices.complete_interrupt_claim(workspace, backend, claim) {
                Ok(()) => [0; 8],
                Err(error) => failure(error),
            }
        }
        DeviceGatewayFunction::StopAndReleaseDevice => {
            if args[5] != 0 {
                return failure(DeviceAuthorityError::InvalidSpec);
            }
            let physical_device = match PhysicalDeviceId::from_packed(args[0]) {
                Some(device) => device,
                None => return failure(DeviceAuthorityError::InvalidDevice),
            };
            let lease = match DeviceLeaseId::from_packed(args[1]) {
                Some(lease) => lease,
                None => return failure(DeviceAuthorityError::InvalidLease),
            };
            let operation = match DeviceGatewayOperationId::new(args[4]) {
                Some(operation) => operation,
                None => return failure(DeviceAuthorityError::StaleOperation),
            };
            match devices.stop_and_release_device(
                workspace,
                physical_device,
                lease,
                args[2],
                args[3],
                operation,
                backend,
            ) {
                Ok(grant) => [
                    DeviceGatewayStatus::Success as u64,
                    grant.physical_device().packed(),
                    grant.lease().packed(),
                    grant.lease_epoch(),
                    grant.resource_revision(),
                    grant.revoke_operation().raw(),
                    0,
                    0,
                ],
                Err(error) => failure(error),
            }
        }
        _ => failure(DeviceAuthorityError::WrongState),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block_spec(digest: [u8; 32], register_base: u64) -> PlatformDeviceSpec {
        PlatformDeviceSpec {
            platform_node: 1,
            resource_digest: digest,
            class: DeviceClass::Block,
            isolation: DmaIsolation::NoIommuBounce,
            resource_revision: 1,
            interface_revision: 1,
            interrupt_source: Some(5),
            register_base,
            register_bytes: 0x200,
            windows: [
                DeviceResourceWindow::new(0, register_base, 1, true),
                None,
                None,
                None,
            ],
        }
    }

    fn workspace() -> WorkspaceResourceIdentity {
        WorkspaceResourceIdentity::new(0, 1).unwrap()
    }

    fn operation(raw: u64) -> DeviceGatewayOperationId {
        DeviceGatewayOperationId::new(raw).unwrap()
    }

    #[derive(Default)]
    struct TestDmaBackingBackend;

    struct TestDmaControlPage([u8; DMA_CONTROL_PAGE_BYTES]);

    impl Default for TestDmaControlPage {
        fn default() -> Self {
            Self([0; DMA_CONTROL_PAGE_BYTES])
        }
    }

    impl DmaControlPageBackend for TestDmaControlPage {
        fn read_page(
            &self,
            page: &mut [u8; DMA_CONTROL_PAGE_BYTES],
        ) -> Result<(), DeviceAuthorityError> {
            *page = self.0;
            Ok(())
        }

        fn write_page(
            &mut self,
            page: &[u8; DMA_CONTROL_PAGE_BYTES],
        ) -> Result<(), DeviceAuthorityError> {
            self.0 = *page;
            Ok(())
        }
    }

    impl DmaBackingPinBackend for TestDmaBackingBackend {
        fn prepare_pin(
            &mut self,
            _pin: DmaBackingPinId,
            _workspace: WorkspaceResourceIdentity,
            _pages: &[DmaBackingPage],
        ) -> Result<(), DeviceAuthorityError> {
            Ok(())
        }

        fn commit_pin(&mut self, _pin: DmaBackingPinId) {}
        fn abort_pin(&mut self, _pin: DmaBackingPinId) {}

        fn preflight_unpin(&self, _pin: DmaBackingPinId) -> Result<(), DeviceAuthorityError> {
            Ok(())
        }

        fn commit_unpin(&mut self, _pin: DmaBackingPinId) {}
    }

    #[derive(Default)]
    struct TestDmaDeviceBackend {
        prepared: Option<DmaDeviceBindingId>,
        live: Option<DmaDeviceBindingId>,
        unmapped: Option<DmaDeviceBindingId>,
    }

    #[derive(Default)]
    struct TestMmioBackend {
        prepared: Option<DeviceApertureId>,
        live: Option<DeviceApertureId>,
    }

    impl GStageMmioBackend for TestMmioBackend {
        fn prepare_map(
            &mut self,
            aperture: DeviceApertureId,
            _workspace: WorkspaceResourceIdentity,
            _gpa_base: u64,
            _host_page_start: u64,
            _page_count: u32,
            _writable: bool,
        ) -> Result<(), DeviceAuthorityError> {
            self.prepared = Some(aperture);
            Ok(())
        }

        fn commit_map(&mut self, aperture: DeviceApertureId) {
            assert_eq!(self.prepared.take(), Some(aperture));
            self.live = Some(aperture);
        }

        fn abort_map(&mut self, aperture: DeviceApertureId) {
            assert_eq!(self.prepared.take(), Some(aperture));
        }

        fn preflight_unmap(
            &mut self,
            aperture: DeviceApertureId,
        ) -> Result<(), DeviceAuthorityError> {
            if self.live == Some(aperture) {
                Ok(())
            } else {
                Err(DeviceAuthorityError::WrongState)
            }
        }

        fn commit_unmap(&mut self, aperture: DeviceApertureId) {
            assert_eq!(self.live.take(), Some(aperture));
        }
    }

    #[derive(Default)]
    struct TestInterruptBackend {
        completed: Option<(u32, DeviceInterruptClaimGrant)>,
        completions: u32,
        stops: u32,
        reject: bool,
    }

    impl DeviceInterruptCompletionBackend for TestInterruptBackend {
        fn preflight_complete(
            &self,
            _interrupt_source: u32,
            _claim: DeviceInterruptClaimGrant,
        ) -> Result<(), DeviceAuthorityError> {
            if self.reject {
                Err(DeviceAuthorityError::WrongState)
            } else {
                Ok(())
            }
        }

        fn commit_complete(&mut self, source: u32, claim: DeviceInterruptClaimGrant) {
            self.completed = Some((source, claim));
            self.completions += 1;
        }
    }

    impl DeviceHardwareStopBackend for TestInterruptBackend {
        type Prepared = (
            DeviceLeaseId,
            u64,
            Option<(DeviceInterruptRouteId, u64)>,
            Option<DeviceInterruptClaimGrant>,
        );

        fn preflight_stop(
            &mut self,
            spec: PlatformDeviceSpec,
            lease: DeviceLeaseId,
            lease_epoch: u64,
            route: Option<(DeviceInterruptRouteId, u64)>,
            pending: Option<DeviceInterruptClaimGrant>,
        ) -> Result<Self::Prepared, DeviceAuthorityError> {
            if self.reject || spec.interrupt_source != Some(5) {
                Err(DeviceAuthorityError::WrongState)
            } else {
                Ok((lease, lease_epoch, route, pending))
            }
        }

        fn commit_stop(&mut self, prepared: Self::Prepared) {
            assert_ne!(prepared.1, 0);
            self.stops += 1;
        }
    }

    impl DmaDeviceBindingBackend for TestDmaDeviceBackend {
        fn prepare_binding(
            &mut self,
            binding: DmaDeviceBindingId,
            lease: ResolvedDmaDeviceLease,
            backing: ResolvedDmaDeviceBacking,
            direction: DmaDirection,
        ) -> Result<DmaDeviceAddress, DeviceAuthorityError> {
            assert_eq!(lease.workspace(), workspace());
            assert_eq!(backing.workspace(), workspace());
            assert!(backing.allowed_direction().allows(direction));
            assert!(backing.page(0).is_some());
            self.prepared = Some(binding);
            Ok(DmaDeviceAddress::new(0x9000_0000).unwrap())
        }

        fn commit_binding(&mut self, binding: DmaDeviceBindingId) {
            assert_eq!(self.prepared.take(), Some(binding));
            self.live = Some(binding);
        }

        fn abort_binding(&mut self, binding: DmaDeviceBindingId) {
            assert_eq!(self.prepared.take(), Some(binding));
        }

        fn preflight_unmap(&self, binding: DmaDeviceBindingId) -> Result<(), DeviceAuthorityError> {
            if self.live == Some(binding) {
                Ok(())
            } else {
                Err(DeviceAuthorityError::WrongState)
            }
        }

        fn commit_unmap(&mut self, binding: DmaDeviceBindingId) {
            assert_eq!(self.live.take(), Some(binding));
            self.unmapped = Some(binding);
        }
    }

    fn live_test_device(
        isolation: DmaIsolation,
    ) -> (
        PhysicalDeviceAuthority<1, 1>,
        DeviceLeaseId,
        PhysicalDeviceId,
    ) {
        let mut spec = block_spec([0xD8; 32], 0x1000);
        spec.isolation = isolation;
        let mut devices = PhysicalDeviceAuthority::<1, 1>::new();
        let device = devices.register(spec).unwrap();
        let floor = devices.candidate_generation_operation_floor().unwrap();
        let prepared_floor = devices.preflight_generation_operation_floor(floor).unwrap();
        devices.commit_generation_operation_floor(prepared_floor);
        let prepared = match devices
            .prepare_lease(device, workspace(), 1, operation(floor))
            .unwrap()
        {
            PrepareLeaseOutcome::Prepared(prepared) => prepared,
            PrepareLeaseOutcome::AlreadyCommitted(_) => unreachable!(),
        };
        devices.commit_lease(prepared).unwrap();
        (devices, prepared.lease, device)
    }

    #[test]
    fn interrupt_gateway_recovers_lost_responses_and_completes_exactly_once() {
        let (mut devices, lease, physical) = live_test_device(DmaIsolation::NoIommuBounce);
        let mut backend = TestInterruptBackend::default();

        let claimed = devices.record_external_interrupt(5).unwrap();
        assert_eq!(claimed.physical_device(), physical);
        assert_eq!(claimed.lease(), lease);
        assert_eq!(claimed.claim_sequence(), 1);
        assert_eq!(devices.record_external_interrupt(5), Ok(claimed));

        let first = gateway_dispatch_interrupt(
            DeviceGatewayFunction::ReadInterruptClaim,
            [0; 6],
            workspace(),
            &mut devices,
            &mut backend,
        );
        let retry = gateway_dispatch_interrupt(
            DeviceGatewayFunction::ReadInterruptClaim,
            [0; 6],
            workspace(),
            &mut devices,
            &mut backend,
        );
        assert_eq!(first, retry);
        assert_eq!(first[0], DeviceGatewayStatus::Success as u64);
        assert_eq!(first[6], 1);
        assert_eq!(first[7], 0);

        let args: [u64; 6] = first[1..7].try_into().unwrap();
        assert_eq!(
            gateway_dispatch_interrupt(
                DeviceGatewayFunction::CompleteInterruptClaim,
                args,
                workspace(),
                &mut devices,
                &mut backend,
            ),
            [0; 8]
        );
        assert_eq!(backend.completed, Some((5, claimed)));
        assert_eq!(backend.completions, 1);
        assert_eq!(
            gateway_dispatch_interrupt(
                DeviceGatewayFunction::CompleteInterruptClaim,
                args,
                workspace(),
                &mut devices,
                &mut backend,
            ),
            [0; 8]
        );
        assert_eq!(backend.completions, 1);

        let next = devices.record_external_interrupt(5).unwrap();
        assert_eq!(next.claim_sequence(), 2);
    }

    #[test]
    fn interrupt_gateway_rejects_dirty_wire_and_stop_consumes_pending_claim_once() {
        let (mut devices, lease, physical) = live_test_device(DmaIsolation::NoIommuBounce);
        let mut backend = TestInterruptBackend::default();
        let claim = devices.record_external_interrupt(5).unwrap();
        assert_eq!(
            gateway_dispatch_interrupt(
                DeviceGatewayFunction::ReadInterruptClaim,
                [1, 0, 0, 0, 0, 0],
                workspace(),
                &mut devices,
                &mut backend,
            )[0],
            DeviceGatewayStatus::InvalidRequest as u64
        );
        let words = gateway_dispatch_interrupt(
            DeviceGatewayFunction::ReadInterruptClaim,
            [0; 6],
            workspace(),
            &mut devices,
            &mut backend,
        );
        let mut stale: [u64; 6] = words[1..7].try_into().unwrap();
        stale[5] = claim.claim_sequence() + 1;
        assert_ne!(
            gateway_dispatch_interrupt(
                DeviceGatewayFunction::CompleteInterruptClaim,
                stale,
                workspace(),
                &mut devices,
                &mut backend,
            )[0],
            DeviceGatewayStatus::Success as u64
        );
        assert_eq!(backend.completions, 0);

        let revoke = devices.begin_revoke(lease, operation(2)).unwrap();
        assert_eq!(revoke.lease, lease);
        let stop_args = [
            physical.packed(),
            lease.packed(),
            7,
            1,
            operation(2).raw(),
            0,
        ];
        backend.reject = true;
        assert_eq!(
            gateway_dispatch_interrupt(
                DeviceGatewayFunction::StopAndReleaseDevice,
                stop_args,
                workspace(),
                &mut devices,
                &mut backend,
            )[0],
            DeviceGatewayStatus::WrongState as u64
        );
        assert_eq!(backend.stops, 0);

        backend.reject = false;
        let released = gateway_dispatch_interrupt(
            DeviceGatewayFunction::StopAndReleaseDevice,
            stop_args,
            workspace(),
            &mut devices,
            &mut backend,
        );
        assert_eq!(
            released,
            [
                DeviceGatewayStatus::Success as u64,
                physical.packed(),
                lease.packed(),
                7,
                1,
                operation(2).raw(),
                0,
                0,
            ]
        );
        assert_eq!(backend.stops, 1);
        assert_eq!(
            gateway_dispatch_interrupt(
                DeviceGatewayFunction::StopAndReleaseDevice,
                stop_args,
                workspace(),
                &mut devices,
                &mut backend,
            ),
            released
        );
        assert_eq!(backend.stops, 1);
        assert_ne!(
            gateway_dispatch_interrupt(
                DeviceGatewayFunction::CompleteInterruptClaim,
                words[1..7].try_into().unwrap(),
                workspace(),
                &mut devices,
                &mut backend,
            )[0],
            DeviceGatewayStatus::Success as u64
        );
    }

    fn live_test_backing(
        kind: PinnedDmaKind,
    ) -> (
        DmaBackingPinAuthority<2, 1>,
        TestDmaBackingBackend,
        DmaBackingPinId,
    ) {
        let mut authority = DmaBackingPinAuthority::<2, 1>::new();
        let mut backend = TestDmaBackingBackend;
        let pages = [
            DmaBackingPage::new(0x2000_0000, 11).unwrap(),
            DmaBackingPage::new(0x2000_1000, 12).unwrap(),
        ];
        let prepared = match authority
            .prepare(
                &mut backend,
                workspace(),
                &pages,
                [0xA5; 32],
                kind,
                DmaDirection::Bidirectional,
                operation(2),
            )
            .unwrap()
        {
            PrepareDmaBackingOutcome::Prepared(prepared) => prepared,
            PrepareDmaBackingOutcome::AlreadyCommitted(_)
            | PrepareDmaBackingOutcome::TerminalAborted(_) => unreachable!(),
        };
        let grant = authority.commit(&mut backend, prepared).unwrap();
        (authority, backend, grant.backing())
    }

    #[test]
    fn no_iommu_dma_binding_requires_driver_private_bounce() {
        let (mut devices, lease, _) = live_test_device(DmaIsolation::NoIommuBounce);
        let (mut backings, _backing_backend, backing) =
            live_test_backing(PinnedDmaKind::TransferredBuffer);
        let mut bindings = DmaDeviceBindingAuthority::<1>::new();
        let mut backend = TestDmaDeviceBackend::default();
        assert_eq!(
            bindings.prepare(
                &mut devices,
                &mut backings,
                &mut backend,
                lease,
                workspace(),
                backing,
                0,
                DEVICE_PAGE_BYTES,
                DmaDirection::DeviceWrites,
                operation(3),
            ),
            Err(DeviceAuthorityError::InvalidSpec)
        );
        assert!(backend.prepared.is_none());
        assert_eq!(devices.gateway_operation_floor(lease), Ok(1));
    }

    #[test]
    fn private_dma_dispatcher_closes_backing_and_binding_with_exact_tombstones() {
        let (mut devices, lease, _) = live_test_device(DmaIsolation::NoIommuBounce);
        let mut backings = DmaBackingPinAuthority::<2, 1>::new();
        let mut pin_backend = TestDmaBackingBackend;
        let mut bindings = DmaDeviceBindingAuthority::<1>::new();
        let mut binding_backend = TestDmaDeviceBackend::default();
        let mut control = TestDmaControlPage::default();
        let request = DmaBackingControlBlock::request(
            workspace(),
            operation(2),
            [0xA5; 32],
            PinnedDmaKind::DriverPrivateBounce,
            DmaDirection::Bidirectional,
            &[
                shared::device_gateway::DmaBackingControlRecord::new(0x2000_0000, 11).unwrap(),
                shared::device_gateway::DmaBackingControlRecord::new(0x2000_1000, 12).unwrap(),
            ],
        )
        .unwrap();
        write_dma_control_block(&mut control, request).unwrap();
        let prepared = gateway_dispatch_dma(
            DeviceGatewayFunction::PrepareDmaBacking,
            [0; 6],
            workspace(),
            &mut devices,
            &mut backings,
            &mut pin_backend,
            &mut bindings,
            &mut binding_backend,
            &mut control,
        );
        assert_eq!(prepared, [0; 8]);
        let prepared = read_dma_control_block(&control, workspace()).unwrap();
        assert_eq!(prepared.phase(), DmaBackingControlPhase::Prepared);
        let backing = prepared.backing().unwrap();
        assert_eq!(
            gateway_dispatch_dma(
                DeviceGatewayFunction::CommitDmaBacking,
                [backing.packed(), operation(2).raw(), 0, 0, 0, 0],
                workspace(),
                &mut devices,
                &mut backings,
                &mut pin_backend,
                &mut bindings,
                &mut binding_backend,
                &mut control,
            ),
            [0; 8]
        );
        assert_eq!(
            read_dma_control_block(&control, workspace())
                .unwrap()
                .phase(),
            DmaBackingControlPhase::Committed
        );

        let prepared_binding = gateway_dispatch_dma(
            DeviceGatewayFunction::PrepareDmaBinding,
            [
                lease.packed(),
                backing.packed(),
                0,
                2 * DEVICE_PAGE_BYTES,
                DmaDirection::Bidirectional as u64,
                operation(3).raw(),
            ],
            workspace(),
            &mut devices,
            &mut backings,
            &mut pin_backend,
            &mut bindings,
            &mut binding_backend,
            &mut control,
        );
        assert_eq!(prepared_binding[0], DeviceGatewayStatus::Success as u64);
        assert_eq!(prepared_binding[2..], [0; 6]);
        let binding = DmaDeviceBindingId::from_packed(prepared_binding[1]).unwrap();
        let live = gateway_dispatch_dma(
            DeviceGatewayFunction::CommitDmaBinding,
            [binding.packed(), operation(3).raw(), 0, 0, 0, 0],
            workspace(),
            &mut devices,
            &mut backings,
            &mut pin_backend,
            &mut bindings,
            &mut binding_backend,
            &mut control,
        );
        assert_eq!(live[0], DeviceGatewayStatus::Success as u64);
        assert_eq!(live[1], binding.packed());
        assert_eq!(live[2], lease.packed());
        assert_eq!(live[4], backing.packed());
        assert_eq!(live[5], operation(3).raw());

        let unmapped = gateway_dispatch_dma(
            DeviceGatewayFunction::UnmapDmaBinding,
            [binding.packed(), operation(4).raw(), 0, 0, 0, 0],
            workspace(),
            &mut devices,
            &mut backings,
            &mut pin_backend,
            &mut bindings,
            &mut binding_backend,
            &mut control,
        );
        assert_eq!(unmapped[0], DeviceGatewayStatus::Success as u64);
        assert_eq!(
            gateway_dispatch_dma(
                DeviceGatewayFunction::ReleaseDmaBinding,
                unmapped[1..7].try_into().unwrap(),
                workspace(),
                &mut devices,
                &mut backings,
                &mut pin_backend,
                &mut bindings,
                &mut binding_backend,
                &mut control,
            ),
            [0; 8]
        );

        let unpinned = gateway_dispatch_dma(
            DeviceGatewayFunction::UnpinDmaBacking,
            [
                backing.packed(),
                operation(2).raw(),
                operation(5).raw(),
                0,
                0,
                0,
            ],
            workspace(),
            &mut devices,
            &mut backings,
            &mut pin_backend,
            &mut bindings,
            &mut binding_backend,
            &mut control,
        );
        assert_eq!(unpinned[0], DeviceGatewayStatus::Success as u64);
        assert_eq!(unpinned[4..8], [0xA5A5_A5A5_A5A5_A5A5; 4]);
        assert_eq!(
            gateway_dispatch_dma(
                DeviceGatewayFunction::ReleaseDmaBacking,
                [
                    backing.packed(),
                    operation(2).raw(),
                    operation(5).raw(),
                    0,
                    0,
                    0,
                ],
                workspace(),
                &mut devices,
                &mut backings,
                &mut pin_backend,
                &mut bindings,
                &mut binding_backend,
                &mut control,
            ),
            [0; 8]
        );

        write_dma_control_block(&mut control, request).unwrap();
        let terminal = gateway_dispatch_dma(
            DeviceGatewayFunction::PrepareDmaBacking,
            [0; 6],
            workspace(),
            &mut devices,
            &mut backings,
            &mut pin_backend,
            &mut bindings,
            &mut binding_backend,
            &mut control,
        );
        assert_eq!(terminal[0], DeviceGatewayStatus::TerminalAborted as u64);
        let terminal = read_dma_control_block(&control, workspace()).unwrap();
        assert_eq!(terminal.phase(), DmaBackingControlPhase::TerminalAborted);
        assert_eq!(terminal.backing(), Some(backing));
    }

    #[test]
    fn mmio_aperture_blocks_stop_until_terminal_release_and_lease_release_retries() {
        let (mut devices, lease, physical) = live_test_device(DmaIsolation::NoIommuBounce);
        let mut apertures = MmioApertureAuthority::<1>::new(
            KernelDeviceApertureProfile::new(0x2000_0000, 0x2001_0000).unwrap(),
        );
        let mut backend = TestMmioBackend::default();
        let prepared = match apertures
            .prepare(
                &mut devices,
                &mut backend,
                lease,
                workspace(),
                0,
                0,
                DEVICE_PAGE_BYTES,
                true,
                operation(2),
            )
            .unwrap()
        {
            PrepareMmioApertureOutcome::Prepared(prepared) => prepared,
            PrepareMmioApertureOutcome::AlreadyCommitted(_)
            | PrepareMmioApertureOutcome::TerminalAborted => unreachable!(),
        };
        let grant = apertures.commit(&mut backend, prepared).unwrap();
        let revoke = devices.begin_revoke(lease, operation(3)).unwrap();
        assert_eq!(
            devices.record_hardware_stopped(revoke),
            Err(DeviceAuthorityError::WrongState)
        );
        let unmapped = apertures
            .unmap(&mut devices, &mut backend, grant.aperture(), operation(4))
            .unwrap();
        assert_eq!(
            devices.record_hardware_stopped(revoke),
            Err(DeviceAuthorityError::WrongState)
        );
        apertures.release(&mut devices, unmapped).unwrap();
        let mut stop_backend = TestInterruptBackend::default();
        let released = devices
            .stop_and_release_device(
                workspace(),
                physical,
                lease,
                7,
                1,
                revoke.operation,
                &mut stop_backend,
            )
            .unwrap();
        assert_eq!(
            devices
                .stop_and_release_device(
                    workspace(),
                    physical,
                    lease,
                    7,
                    1,
                    revoke.operation,
                    &mut stop_backend,
                )
                .unwrap(),
            released
        );
        assert_eq!(stop_backend.stops, 1);

        let replacement = match devices
            .prepare_lease(physical, workspace(), 1, operation(5))
            .unwrap()
        {
            PrepareLeaseOutcome::Prepared(prepared) => prepared,
            PrepareLeaseOutcome::AlreadyCommitted(_) => unreachable!(),
        };
        assert_ne!(replacement.lease, lease);
    }

    #[test]
    fn formal_mmio_register_dispatch_is_canonical_and_exactly_retryable() {
        let (mut devices, lease, _) = live_test_device(DmaIsolation::NoIommuBounce);
        let mut apertures = MmioApertureAuthority::<1>::new(
            KernelDeviceApertureProfile::new(0x2000_0000, 0x2001_0000).unwrap(),
        );
        let mut backend = TestMmioBackend::default();
        let prepared_words = gateway_dispatch_mmio(
            DeviceGatewayFunction::PrepareMmio,
            [lease.packed(), 0, 0, DEVICE_PAGE_BYTES, 1, 2],
            workspace(),
            &mut devices,
            &mut apertures,
            &mut backend,
        );
        assert_eq!(prepared_words[0], DeviceGatewayStatus::Success as u64);
        let aperture = DeviceApertureId::from_packed(prepared_words[1]).unwrap();
        assert_eq!(&prepared_words[2..], &[0; 6]);

        let malformed = gateway_dispatch_mmio(
            DeviceGatewayFunction::CommitMmio,
            [aperture.packed(), 2, 1, 0, 0, 0],
            workspace(),
            &mut devices,
            &mut apertures,
            &mut backend,
        );
        assert_eq!(malformed[0], DeviceGatewayStatus::InvalidRequest as u64);
        assert_eq!(backend.prepared, Some(aperture));

        let grant = gateway_dispatch_mmio(
            DeviceGatewayFunction::CommitMmio,
            [aperture.packed(), 2, 0, 0, 0, 0],
            workspace(),
            &mut devices,
            &mut apertures,
            &mut backend,
        );
        assert_eq!(grant[0], DeviceGatewayStatus::Success as u64);
        assert_eq!(grant[1], aperture.packed());
        assert_eq!(grant[2], lease.packed());
        assert_eq!(grant[4], workspace().packed());
        assert_eq!(grant[5], 2);

        let receipt = gateway_dispatch_mmio(
            DeviceGatewayFunction::UnmapMmio,
            [aperture.packed(), 3, 0, 0, 0, 0],
            workspace(),
            &mut devices,
            &mut apertures,
            &mut backend,
        );
        assert_eq!(receipt[0], DeviceGatewayStatus::Success as u64);
        assert_eq!(receipt[4], 2);
        assert_eq!(receipt[5], 3);
        let released = gateway_dispatch_mmio(
            DeviceGatewayFunction::ReleaseMmio,
            [
                receipt[1], receipt[2], receipt[3], receipt[4], receipt[5], 0,
            ],
            workspace(),
            &mut devices,
            &mut apertures,
            &mut backend,
        );
        assert_eq!(released, [0; 8]);
    }

    #[test]
    fn formal_mmio_retry_distinguishes_exact_terminal_abort_from_generic_stale() {
        let (mut devices, lease, _) = live_test_device(DmaIsolation::NoIommuBounce);
        let mut apertures = MmioApertureAuthority::<1>::new(
            KernelDeviceApertureProfile::new(0x2000_0000, 0x2001_0000).unwrap(),
        );
        let mut backend = TestMmioBackend::default();
        let request = [lease.packed(), 0, 0, DEVICE_PAGE_BYTES, 1, 2];
        let prepared = gateway_dispatch_mmio(
            DeviceGatewayFunction::PrepareMmio,
            request,
            workspace(),
            &mut devices,
            &mut apertures,
            &mut backend,
        );
        let aperture = DeviceApertureId::from_packed(prepared[1]).unwrap();
        assert_eq!(
            gateway_dispatch_mmio(
                DeviceGatewayFunction::AbortMmio,
                [aperture.packed(), 2, 0, 0, 0, 0],
                workspace(),
                &mut devices,
                &mut apertures,
                &mut backend,
            ),
            [0; 8]
        );
        let terminal = gateway_dispatch_mmio(
            DeviceGatewayFunction::PrepareMmio,
            request,
            workspace(),
            &mut devices,
            &mut apertures,
            &mut backend,
        );
        assert_eq!(terminal[0], DeviceGatewayStatus::TerminalAborted as u64);
        assert_eq!(&terminal[1..], &[0; 7]);

        let drifted = gateway_dispatch_mmio(
            DeviceGatewayFunction::PrepareMmio,
            [lease.packed(), 0, 0, DEVICE_PAGE_BYTES, 0, 2],
            workspace(),
            &mut devices,
            &mut apertures,
            &mut backend,
        );
        assert_eq!(drifted[0], DeviceGatewayStatus::Stale as u64);
    }

    #[test]
    fn dma_binding_is_exact_idempotent_and_blocks_backing_unpin_until_release() {
        let (mut devices, lease, physical) = live_test_device(DmaIsolation::NoIommuBounce);
        let (mut backings, mut backing_backend, backing) =
            live_test_backing(PinnedDmaKind::DriverPrivateBounce);
        let mut bindings = DmaDeviceBindingAuthority::<1>::new();
        let mut backend = TestDmaDeviceBackend::default();
        let prepared = match bindings
            .prepare(
                &mut devices,
                &mut backings,
                &mut backend,
                lease,
                workspace(),
                backing,
                0,
                DEVICE_PAGE_BYTES,
                DmaDirection::DeviceWrites,
                operation(3),
            )
            .unwrap()
        {
            PrepareDmaDeviceBindingOutcome::Prepared(prepared) => prepared,
            _ => panic!("fresh binding must prepare"),
        };
        assert_eq!(
            backings.unpin(&mut backing_backend, backing, operation(4)),
            Err(DeviceAuthorityError::WrongState)
        );
        let grant = bindings.commit(&mut backend, prepared).unwrap();
        assert_eq!(grant.device_address().raw(), 0x9000_0000);
        assert_eq!(
            bindings
                .prepare(
                    &mut devices,
                    &mut backings,
                    &mut backend,
                    lease,
                    workspace(),
                    backing,
                    0,
                    DEVICE_PAGE_BYTES,
                    DmaDirection::DeviceWrites,
                    operation(3),
                )
                .unwrap(),
            PrepareDmaDeviceBindingOutcome::AlreadyCommitted(grant)
        );
        assert_eq!(
            bindings.prepare(
                &mut devices,
                &mut backings,
                &mut backend,
                lease,
                workspace(),
                backing,
                DEVICE_PAGE_BYTES,
                DEVICE_PAGE_BYTES,
                DmaDirection::DeviceWrites,
                operation(3),
            ),
            Err(DeviceAuthorityError::StaleOperation)
        );
        let revoke = devices.begin_revoke(lease, operation(4)).unwrap();
        assert_eq!(
            devices.record_hardware_stopped(revoke),
            Err(DeviceAuthorityError::WrongState)
        );
        let receipt = bindings
            .unmap(&mut devices, &mut backend, grant.binding(), operation(5))
            .unwrap();
        assert_eq!(
            bindings
                .unmap(&mut devices, &mut backend, grant.binding(), operation(5))
                .unwrap(),
            receipt
        );
        assert_eq!(
            backings.unpin(&mut backing_backend, backing, operation(6)),
            Err(DeviceAuthorityError::WrongState)
        );
        bindings
            .release(&mut devices, &mut backings, receipt)
            .unwrap();
        let mut stop_backend = TestInterruptBackend::default();
        devices
            .stop_and_release_device(
                workspace(),
                physical,
                lease,
                7,
                1,
                revoke.operation,
                &mut stop_backend,
            )
            .unwrap();
        bindings
            .release(&mut devices, &mut backings, receipt)
            .unwrap();
        let unpin = backings
            .unpin(&mut backing_backend, backing, operation(6))
            .unwrap();
        assert_eq!(unpin.backing(), backing);
    }

    #[test]
    fn bootstrap_owner_and_quiesced_source_block_generic_driver_handoff() {
        let mut authority = PhysicalDeviceAuthority::<2, 2>::new();
        let device = authority.register(block_spec([3; 32], 0x1000)).unwrap();
        let prepared = authority.prepare_bootstrap_by_digest([3; 32], 9).unwrap();
        assert_eq!(prepared.binding.physical_device, device);
        assert_eq!(prepared.binding.bootstrap_epoch, 1);
        assert_eq!(
            authority
                .prepare_lease(device, workspace(), 1, operation(1))
                .unwrap_err(),
            DeviceAuthorityError::AlreadyLeased
        );
        assert_eq!(
            authority.remove(device).unwrap_err(),
            DeviceAuthorityError::AlreadyLeased
        );

        let fact = BootBlockResourceFact::for_test([3; 32], 512, 20_000);
        let binding = authority
            .commit_bootstrap_owned(&prepared, fact, 9)
            .unwrap();
        assert_eq!(
            authority
                .prepare_lease(device, workspace(), 1, operation(1))
                .unwrap_err(),
            DeviceAuthorityError::AlreadyLeased
        );
        let quiescing = authority.begin_bootstrap_quiesce(binding).unwrap();
        assert_eq!(
            authority
                .prepare_lease(device, workspace(), 1, operation(1))
                .unwrap_err(),
            DeviceAuthorityError::AlreadyLeased
        );
        let quiesced = authority
            .preflight_bootstrap_quiesced(&quiescing, BootBlockQuiesceFact::for_test(fact, 9, 0))
            .unwrap();
        let receipt = authority.commit_bootstrap_quiesced(quiesced);
        assert_eq!(receipt.resource_digest(), [3; 32]);
        assert_eq!(receipt.queue_reservation_epoch(), 9);
        assert_eq!(receipt.last_retired_request_id(), 0);
        assert_eq!(
            authority
                .prepare_lease(device, workspace(), 1, operation(1))
                .unwrap_err(),
            DeviceAuthorityError::AlreadyLeased
        );
        let source_closed = authority
            .preflight_bootstrap_source_closed(&receipt)
            .unwrap();
        authority.commit_bootstrap_source_closed(source_closed);
        let floor = authority.candidate_generation_operation_floor().unwrap();
        let prepared_floor = authority
            .preflight_generation_operation_floor(floor)
            .unwrap();
        authority.commit_generation_operation_floor(prepared_floor);
        let driver = match authority
            .prepare_lease(device, workspace(), 1, operation(1))
            .unwrap()
        {
            PrepareLeaseOutcome::Prepared(driver) => driver,
            PrepareLeaseOutcome::AlreadyCommitted(_) => panic!("unexpected committed lease"),
        };
        authority.abort_lease(driver).unwrap();
        assert_eq!(
            authority
                .prepare_bootstrap_by_digest([3; 32], 10)
                .unwrap_err(),
            DeviceAuthorityError::WrongState
        );
    }

    #[test]
    fn duplicate_digest_wrong_fact_and_quarantine_fail_closed() {
        let mut duplicate = PhysicalDeviceAuthority::<2, 2>::new();
        duplicate.register(block_spec([4; 32], 0x1000)).unwrap();
        duplicate.register(block_spec([4; 32], 0x2000)).unwrap();
        assert_eq!(
            duplicate
                .prepare_bootstrap_by_digest([4; 32], 1)
                .unwrap_err(),
            DeviceAuthorityError::InvalidSpec
        );

        let mut authority = PhysicalDeviceAuthority::<1, 1>::new();
        let device = authority.register(block_spec([5; 32], 0x1000)).unwrap();
        let prepared = authority.prepare_bootstrap_by_digest([5; 32], 7).unwrap();
        assert_eq!(
            authority
                .commit_bootstrap_owned(
                    &prepared,
                    BootBlockResourceFact::for_test([6; 32], 512, 20_000),
                    7,
                )
                .unwrap_err(),
            DeviceAuthorityError::WrongState
        );
        authority.quarantine_prepared_bootstrap(prepared).unwrap();
        assert_eq!(
            authority
                .prepare_lease(device, workspace(), 1, operation(1))
                .unwrap_err(),
            DeviceAuthorityError::AlreadyLeased
        );
        assert_eq!(
            authority.remove(device).unwrap_err(),
            DeviceAuthorityError::AlreadyLeased
        );
    }

    #[test]
    fn generation_operation_floor_is_inclusive_monotonic_and_committed_once() {
        let mut authority = PhysicalDeviceAuthority::<1, 1>::new();
        let device = authority.register(block_spec([7; 32], 0x1000)).unwrap();
        let slot = authority.locate_device(device).unwrap();
        authority.device_record_mut(slot).unwrap().last_operation = 41;

        assert_eq!(authority.candidate_generation_operation_floor(), Ok(42));
        assert_eq!(
            authority.preflight_generation_operation_floor(41),
            Err(DeviceAuthorityError::StaleOperation)
        );
        let prepared = authority.preflight_generation_operation_floor(42).unwrap();
        assert_eq!(prepared.floor(), 42);
        authority.commit_generation_operation_floor(prepared);
        assert_eq!(
            authority.prepare_lease(device, workspace(), 1, operation(41)),
            Err(DeviceAuthorityError::StaleOperation)
        );
        let prepared_lease = match authority
            .prepare_lease(device, workspace(), 1, operation(42))
            .unwrap()
        {
            PrepareLeaseOutcome::Prepared(lease) => lease,
            PrepareLeaseOutcome::AlreadyCommitted(_) => panic!("unexpected committed lease"),
        };
        authority.commit_lease(prepared_lease).unwrap();
        assert_eq!(
            authority.gateway_operation_floor(prepared_lease.lease),
            Ok(42)
        );
        authority.commit_gateway_operation(prepared_lease.lease, operation(43));
        let slot = authority.locate_device(device).unwrap();
        assert_eq!(authority.device_record(slot).unwrap().last_operation, 43);
        assert_eq!(
            authority.begin_revoke(prepared_lease.lease, operation(43)),
            Err(DeviceAuthorityError::StaleOperation)
        );
        let revoke = authority
            .begin_revoke(prepared_lease.lease, operation(44))
            .unwrap();
        let mut stop_backend = TestInterruptBackend::default();
        authority
            .stop_and_release_device(
                workspace(),
                device,
                prepared_lease.lease,
                1,
                1,
                revoke.operation,
                &mut stop_backend,
            )
            .unwrap();
        assert_eq!(
            authority.remove(device),
            Err(DeviceAuthorityError::WrongState)
        );
        assert_eq!(
            authority.register(block_spec([8; 32], 0x2000)),
            Err(DeviceAuthorityError::WrongState)
        );
        assert_eq!(
            authority.candidate_generation_operation_floor(),
            Err(DeviceAuthorityError::WrongState)
        );
        assert_eq!(
            authority.preflight_generation_operation_floor(43),
            Err(DeviceAuthorityError::WrongState)
        );
    }

    #[test]
    fn frozen_resource_resolution_is_exact_read_only_and_unique() {
        let mut authority = PhysicalDeviceAuthority::<2, 1>::new();
        let device = authority.register(block_spec([0xD3; 32], 0x1000)).unwrap();
        assert_eq!(
            authority.resolve_resource([0xD3; 32]),
            Err(DeviceAuthorityError::WrongState)
        );
        let floor = authority.candidate_generation_operation_floor().unwrap();
        let prepared = authority
            .preflight_generation_operation_floor(floor)
            .unwrap();
        authority.commit_generation_operation_floor(prepared);
        let resolved = authority.resolve_resource([0xD3; 32]).unwrap();
        assert_eq!(resolved.physical_device(), device);
        assert_eq!(resolved.resource_digest(), [0xD3; 32]);
        assert_eq!(resolved.class(), DeviceClass::Block);
        assert_eq!(resolved.isolation(), DmaIsolation::NoIommuBounce);
        assert_eq!(resolved.interface_revision(), 1);
        assert_eq!(authority.operation_high_watermark(), Ok(0));

        let mut duplicate = PhysicalDeviceAuthority::<2, 1>::new();
        duplicate.register(block_spec([0xD4; 32], 0x1000)).unwrap();
        duplicate.register(block_spec([0xD4; 32], 0x2000)).unwrap();
        let floor = duplicate.candidate_generation_operation_floor().unwrap();
        let prepared = duplicate
            .preflight_generation_operation_floor(floor)
            .unwrap();
        duplicate.commit_generation_operation_floor(prepared);
        assert_eq!(
            duplicate.resolve_resource([0xD4; 32]),
            Err(DeviceAuthorityError::InvalidSpec)
        );
    }

    #[test]
    fn generation_operation_floor_never_wraps() {
        let mut authority = PhysicalDeviceAuthority::<1, 1>::new();
        let device = authority.register(block_spec([10; 32], 0x1000)).unwrap();
        let slot = authority.locate_device(device).unwrap();
        authority.device_record_mut(slot).unwrap().last_operation = u64::MAX;

        assert_eq!(
            authority.candidate_generation_operation_floor(),
            Err(DeviceAuthorityError::GenerationRetired)
        );
        assert_eq!(
            authority.preflight_generation_operation_floor(1),
            Err(DeviceAuthorityError::StaleOperation)
        );
    }

    #[test]
    fn live_bootstrap_quarantine_is_exact_idempotent_and_never_releases_driver() {
        let mut authority = PhysicalDeviceAuthority::<1, 1>::new();
        let device = authority.register(block_spec([8; 32], 0x1000)).unwrap();
        let prepared = authority.prepare_bootstrap_by_digest([8; 32], 11).unwrap();
        let binding = authority
            .commit_bootstrap_owned(
                &prepared,
                BootBlockResourceFact::for_test([8; 32], 512, 20_000),
                11,
            )
            .unwrap();
        authority.quarantine_live_bootstrap(binding).unwrap();
        authority.quarantine_live_bootstrap(binding).unwrap();
        assert_eq!(
            authority
                .prepare_lease(device, workspace(), 1, operation(1))
                .unwrap_err(),
            DeviceAuthorityError::AlreadyLeased
        );
        assert_eq!(
            authority.begin_bootstrap_quiesce(binding).unwrap_err(),
            DeviceAuthorityError::WrongState
        );
    }

    #[test]
    fn quiesce_fact_must_match_exact_device_resource_and_queue_epoch() {
        let mut authority = PhysicalDeviceAuthority::<1, 1>::new();
        let device = authority.register(block_spec([9; 32], 0x1000)).unwrap();
        let prepared = authority.prepare_bootstrap_by_digest([9; 32], 12).unwrap();
        let fact = BootBlockResourceFact::for_test([9; 32], 512, 20_000);
        let binding = authority
            .commit_bootstrap_owned(&prepared, fact, 12)
            .unwrap();
        let transition = authority.begin_bootstrap_quiesce(binding).unwrap();
        assert_eq!(
            authority
                .preflight_bootstrap_quiesced(
                    &transition,
                    BootBlockQuiesceFact::for_test(fact, 13, 0),
                )
                .unwrap_err(),
            DeviceAuthorityError::WrongState
        );
        authority.quarantine_live_bootstrap(binding).unwrap();
        assert_eq!(
            authority
                .prepare_lease(device, workspace(), 1, operation(1))
                .unwrap_err(),
            DeviceAuthorityError::AlreadyLeased
        );
    }
}
