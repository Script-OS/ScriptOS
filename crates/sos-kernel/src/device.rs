//! DeviceHandle、MMIO/DMA attachment 与 driver revoke 的内核机械权威。
//!
//! 物理设备和 resource mapping 的最终权威仍在 HiveBase。本模块只接受受信 gateway
//! 已盖章的 [`DeviceLeaseReceipt`]，从不从 VU payload 解码 lease、物理/客户地址或 IOVA，也
//! pin receipt。当前切片已把 device-only VS PTE/HiveBase aperture 与
//! SYSTEM MM plan/ResidentPage/HiveBase backing pin/Device attachment 分别接成
//! host-testable composite；正式 4KiB G-stage 与私有 MMIO transport 已接入 formal owner，
//! IOMMU-or-bounce backend、production generation owner/trap 可达性仍待后续闭合。

use core::mem::MaybeUninit;

use crate::boot_generation_ledger::DeviceGatewayOperationAuthority;
use crate::capability::{HandleTableSnapshotId, ObjectAccess, ObjectRef};
use crate::fault::{
    PreparedResidentDmaPin, ResidentDmaBackingFact, ResidentPageAuthority,
    MAX_RESIDENT_DMA_PIN_PAGES,
};
use crate::lifecycle::{
    AddressSpaceId, BootGenerationId, ExitOperationId, LifecycleEpoch, MemoryObjectId, RootRoleId,
    SealedCaller, SecurityScopeId, StartFact, WorkspaceId,
};
use crate::wait::{PreparedReadinessBatch, PreparedWaitSource, WaitCore, WaitSourceId, WakeBatch};
use security::{GrantBounds, GrantCeiling, RevocationStamp, Rights};
pub use shared::device_gateway::{
    DeviceApertureId, DeviceClass, DeviceGatewayOperationId, DeviceInterruptClaimGrant,
    DeviceInterruptRouteId, DeviceLeaseId, DeviceMmioApertureGrant, DeviceMmioUnmapReceipt,
    DmaBackingPinGrant, DmaBackingPinId, DmaBackingUnpinGrant, DmaDeviceAddress,
    DmaDeviceBindingGrant, DmaDeviceBindingId, DmaDeviceUnmapReceipt, DmaDirection, DmaIsolation,
    PhysicalDeviceId, PhysicalDeviceLeaseGrant, PhysicalDeviceQuiescedGrant,
    PhysicalDeviceReleasedGrant, PhysicalDeviceResolution, PhysicalDeviceStoppedGrant,
    PinnedDmaKind, WorkspaceResourceIdentity,
};
use shared::device_gateway::{
    DEVICE_KNOWN_RIGHTS, DEVICE_PAGE_BYTES, DEVICE_RIGHT_BIND_DMA, DEVICE_RIGHT_CONTROL,
    DEVICE_RIGHT_MAP_MMIO, DEVICE_WINDOW_LIMIT,
};
use shared::kernel_abi::{
    DeviceBlockNamespaceObservation, DmaWindowProfileKey, HandleType, KernelStatus, RawHandle,
    VirtualLayoutReservationId, DEVICE_READY_INTERRUPT_PENDING, DEVICE_READY_MASK,
    DEVICE_READY_TERMINAL,
};
use shared::memory_security::MemorySecurityClass;

pub const DEVICE_PAGE_SIZE: u64 = DEVICE_PAGE_BYTES;
pub const MAX_DEVICE_WINDOWS: usize = DEVICE_WINDOW_LIMIT;

/// DeviceHandle interface revision 1 rights；只在 Device domain 解释。
pub const DEVICE_MAP_MMIO: Rights = Rights::from_bits(DEVICE_RIGHT_MAP_MMIO);
pub const DEVICE_BIND_DMA: Rights = Rights::from_bits(DEVICE_RIGHT_BIND_DMA);
pub const DEVICE_CONTROL: Rights = Rights::from_bits(DEVICE_RIGHT_CONTROL);

/// Authenticated boot/device-policy facts retained behind one unpublished Device ObjectRef.
/// The reservation contains no physical id or lease: those are resolved only after source close
/// and Frozen inventory. Binding the eventual HandleTable snapshot makes the object identity
/// stable across source closure without mutating the sealed table at StartCommit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootDeviceReservationSpec {
    pub(crate) boot_generation: BootGenerationId,
    pub(crate) bundle_digest: [u8; 32],
    pub(crate) boot_attempt: u64,
    pub(crate) physical_slot_generation: u64,
    pub(crate) trust_policy_epoch: u64,
    pub(crate) source_lease_epoch: u64,
    pub(crate) root_index: u32,
    pub(crate) root_role: RootRoleId,
    pub(crate) initial_handle_plan_digest: [u8; 32],
    pub(crate) handle_index: u32,
    pub(crate) symbolic_resource_key: u64,
    pub(crate) platform_resource_digest: [u8; 32],
    pub(crate) device_class: DeviceClass,
    pub(crate) isolation: DmaIsolation,
    pub(crate) interface_id: [u64; 2],
    pub(crate) interface_revision: u32,
    pub(crate) activation_policy_revision: u64,
    pub(crate) normal_block_start_lba: u64,
    pub(crate) logical_block_bytes: u32,
    pub(crate) driver: ObjectRef,
    pub(crate) driver_lifecycle_epoch: LifecycleEpoch,
    pub(crate) workspace: WorkspaceId,
    pub(crate) address_space: AddressSpaceId,
    pub(crate) grant_bounds: GrantBounds,
}

impl BootDeviceReservationSpec {
    fn is_well_formed(self) -> bool {
        let block_namespace_is_canonical = match self.device_class {
            DeviceClass::Block => {
                self.normal_block_start_lba != 0
                    && self.logical_block_bytes >= 512
                    && self.logical_block_bytes <= 4096
                    && self.logical_block_bytes.is_power_of_two()
            }
            _ => self.normal_block_start_lba == 0 && self.logical_block_bytes == 0,
        };
        self.boot_generation.raw() != 0
            && self.bundle_digest != [0; 32]
            && self.boot_attempt != 0
            && self.physical_slot_generation != 0
            && self.trust_policy_epoch != 0
            && self.source_lease_epoch != 0
            && self.root_role.raw() != 0
            && self.initial_handle_plan_digest != [0; 32]
            && self.symbolic_resource_key != 0
            && self.platform_resource_digest != [0; 32]
            && self.interface_id == shared::device_gateway::DEVICE_INTERFACE_ID
            && self.interface_revision == shared::device_gateway::DEVICE_INTERFACE_REVISION
            && self.activation_policy_revision != 0
            && block_namespace_is_canonical
            && self.driver.kind == HandleType::Process
            && self.driver.generation != 0
            && self.driver_lifecycle_epoch.raw() != 0
            && self.workspace.raw() != 0
            && self.address_space.generation != 0
            && self.grant_bounds.rights.bits() != 0
            && self.grant_bounds.rights.bits() & !DEVICE_KNOWN_RIGHTS == 0
            && self.grant_bounds.operation_budget_ceiling != 0
            && self.grant_bounds.delegation_depth == 0
            && self.grant_bounds.deadline.clock_epoch != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ReservedBootDevice {
    device: ObjectRef,
    grant: GrantCeiling,
}

impl ReservedBootDevice {
    pub(crate) const fn device(self) -> ObjectRef {
        self.device
    }

    pub(crate) const fn grant(self) -> GrantCeiling {
        self.grant
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BootDeviceReservation {
    spec: BootDeviceReservationSpec,
    initial_handle_table: Option<HandleTableSnapshotId>,
    activation_attempt: Option<BootDeviceActivationAttempt>,
    revocation: RevocationStamp,
}

/// Exact cross-layer facts retained from before the first mutating lease call until that attempt
/// either becomes Live or is proven terminally aborted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BootDeviceActivationAttempt {
    operation: DeviceGatewayOperationId,
    resolution: PhysicalDeviceResolution,
}

/// Effect-free proof that one exact reserved Device may consume the resolved physical resource.
#[must_use = "a prepared boot device activation must commit under the same device gate"]
pub(crate) struct PreparedBootDeviceActivation {
    slot: usize,
    generation: u32,
    reservation: BootDeviceReservation,
    resolution: PhysicalDeviceResolution,
}

/// Private StartCommit proof; the same Device/WaitCore gate spans preparation, lease activation
/// and commit. Only that activation may change the Device, and it cannot mutate WaitCore.
#[must_use]
pub(crate) struct PreparedBootDeviceWaitSource {
    device: ObjectRef,
    source: BootDeviceWaitSource,
}

enum BootDeviceWaitSource {
    New(PreparedWaitSource),
    Existing(WaitSourceId),
}

/// Device activation 需要同时固定的 Live StartCommit 主体。`SealedCaller` 负责
/// user/workspace/package/issuer，额外两项防止 Process slot 或 AddressSpace 复用后
/// 重放旧 policy permit。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceActivationPrincipal {
    pub caller: SealedCaller,
    pub lifecycle_epoch: LifecycleEpoch,
    pub address_space: AddressSpaceId,
}

/// SYSTEM resource-service policy adapter 盖章的短生命授权事实。它没有公开 wire
/// decoder；普通 VU 即使能构造相同字段，也不能进入 permit seal 路径。
#[derive(Debug, PartialEq, Eq)]
pub struct DeviceActivationPolicyReceipt {
    resource_service: DeviceActivationPrincipal,
    policy_revision: u64,
}

impl DeviceActivationPolicyReceipt {
    #[allow(dead_code)] // production resource-service Endpoint adapter 在 DEV-1 后续切片接线。
    pub(crate) const fn from_trusted_policy(
        resource_service: DeviceActivationPrincipal,
        policy_revision: u64,
    ) -> Option<Self> {
        if policy_revision == 0 {
            None
        } else {
            Some(Self {
                resource_service,
                policy_revision,
            })
        }
    }
}

/// 一次性 activation permit 的私有 generational identity。它不占 HandleType，
/// 不能放进 HandleTable，也不能经 Invocation attachment 传递。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceActivationPermitId {
    slot: u32,
    generation: u32,
}

impl DeviceActivationPermitId {
    const fn new(slot: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            None
        } else {
            Some(Self { slot, generation })
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceActivationOutcome {
    pub device: ObjectRef,
    pub handle: RawHandle,
    pub lease: DeviceLeaseId,
    pub lease_epoch: u64,
    pub policy_revision: u64,
    pub gateway_operation: DeviceGatewayOperationId,
}

#[derive(Clone, Copy)]
pub(crate) struct PreparedDeviceActivation {
    pub(crate) resource_service: DeviceActivationPrincipal,
    pub(crate) driver: DeviceActivationPrincipal,
    pub(crate) physical_device: PhysicalDeviceId,
    pub(crate) interface_revision: u32,
    pub(crate) grant: GrantCeiling,
    pub(crate) policy_revision: u64,
    pub(crate) gateway_operation: DeviceGatewayOperationId,
    pub(crate) resolution: Option<PhysicalDeviceResolution>,
}

#[derive(Clone, Copy)]
enum DeviceActivationPermitSlot {
    Vacant {
        next_generation: u32,
    },
    Prepared {
        generation: u32,
        activation: PreparedDeviceActivation,
    },
    Consumed {
        generation: u32,
        activation: PreparedDeviceActivation,
        outcome: DeviceActivationOutcome,
    },
    Aborted {
        generation: u32,
        activation: PreparedDeviceActivation,
    },
    Retired,
}

impl DeviceActivationPermitSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

/// Resource-service policy permit bounded authority. It owns permit generations only; the shared
/// BootGeneration operation namespace is deliberately separate.
pub struct DeviceActivationPermitArena<const N: usize> {
    slots: [DeviceActivationPermitSlot; N],
}

impl<const N: usize> DeviceActivationPermitArena<N> {
    pub(crate) const fn new() -> Self {
        assert!(N <= u32::MAX as usize);
        Self {
            slots: [DeviceActivationPermitSlot::fresh(); N],
        }
    }

    pub(crate) fn seal(
        &mut self,
        operations: &mut DeviceGatewayOperationAuthority,
        policy: DeviceActivationPolicyReceipt,
        driver: DeviceActivationPrincipal,
        physical_device: PhysicalDeviceId,
        interface_revision: u32,
        grant: GrantCeiling,
    ) -> Result<DeviceActivationPermitId, KernelStatus> {
        let rights = grant.bounds.rights.bits();
        if policy.resource_service.caller.process.kind != HandleType::Process
            || policy.resource_service.caller.process.generation == 0
            || policy.resource_service.address_space.generation == 0
            || driver.caller.process.kind != HandleType::Process
            || driver.caller.process.generation == 0
            || driver.address_space.generation == 0
            || interface_revision == 0
            || rights == 0
            || rights & !DEVICE_KNOWN_RIGHTS != 0
            || grant.bounds.delegation_depth != 0
            || grant.revocation.authority == 0
            || grant.revocation.epoch == 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let slot = self
            .slots
            .iter()
            .position(|slot| matches!(slot, DeviceActivationPermitSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let generation = match self.slots[slot] {
            DeviceActivationPermitSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!("selected activation permit slot must be vacant"),
        };
        let operation = operations.mint()?;
        self.slots[slot] = DeviceActivationPermitSlot::Prepared {
            generation,
            activation: PreparedDeviceActivation {
                resource_service: policy.resource_service,
                driver,
                physical_device,
                interface_revision,
                grant,
                policy_revision: policy.policy_revision,
                gateway_operation: operation,
                resolution: None,
            },
        };
        DeviceActivationPermitId::new(slot as u32, generation)
            .ok_or(KernelStatus::ResourceExhausted)
    }

    pub(crate) fn seal_resolved(
        &mut self, operations: &mut DeviceGatewayOperationAuthority,
        policy: DeviceActivationPolicyReceipt, driver: DeviceActivationPrincipal,
        resolution: PhysicalDeviceResolution, grant: GrantCeiling,
    ) -> Result<DeviceActivationPermitId, KernelStatus> {
        let permit = self.seal(operations, policy, driver, resolution.physical_device(),
            resolution.interface_revision(), grant)?;
        let DeviceActivationPermitSlot::Prepared { activation, .. } = &mut self.slots[permit.slot as usize]
            else { unreachable!("seal published the original Prepared permit") };
        activation.resolution = Some(resolution);
        Ok(permit)
    }

    pub(crate) fn for_driver(
        &self, process: ObjectRef, epoch: LifecycleEpoch,
    ) -> Option<DeviceActivationPermitId> {
        self.slots.iter().enumerate().find_map(|(slot, state)| {
            let (generation, activation) = match state {
                DeviceActivationPermitSlot::Prepared { generation, activation }
                | DeviceActivationPermitSlot::Consumed { generation, activation, .. }
                | DeviceActivationPermitSlot::Aborted { generation, activation } => (*generation, activation),
                _ => return None,
            };
            (activation.driver.caller.process == process && activation.driver.lifecycle_epoch == epoch)
                .then(|| DeviceActivationPermitId::new(slot as u32, generation).expect("retained generation"))
        })
    }

    pub(crate) fn unpublished(&self) -> Option<(DeviceActivationPermitId, PreparedDeviceActivation)> {
        self.slots.iter().enumerate().find_map(|(slot, state)| match state {
            DeviceActivationPermitSlot::Prepared { generation, activation }
            | DeviceActivationPermitSlot::Aborted { generation, activation } => Some((
                DeviceActivationPermitId::new(slot as u32, *generation).expect("retained generation"), *activation)),
            _ => None,
        })
    }

    pub(crate) fn aborted(&self, permit: DeviceActivationPermitId)
        -> Result<PreparedDeviceActivation, KernelStatus> {
        match self.slots.get(permit.slot as usize) {
            Some(DeviceActivationPermitSlot::Aborted { generation, activation })
                if *generation == permit.generation => Ok(*activation),
            _ => Err(KernelStatus::StalePermit),
        }
    }

    pub(crate) fn prepared(
        &self,
        permit: DeviceActivationPermitId,
        resource_service: ObjectRef,
    ) -> Result<PreparedDeviceActivation, KernelStatus> {
        let Some(slot) = self.slots.get(permit.slot as usize) else {
            return Err(KernelStatus::InvalidHandle);
        };
        match *slot {
            DeviceActivationPermitSlot::Vacant { next_generation: 1 } => {
                Err(KernelStatus::InvalidHandle)
            }
            DeviceActivationPermitSlot::Prepared {
                generation,
                activation,
            } if generation == permit.generation => {
                if activation.resource_service.caller.process != resource_service {
                    Err(KernelStatus::OperationDenied)
                } else {
                    Ok(activation)
                }
            }
            DeviceActivationPermitSlot::Consumed { generation, .. }
                if generation == permit.generation =>
            {
                Err(KernelStatus::AlreadyCompleted)
            }
            DeviceActivationPermitSlot::Aborted { generation, .. }
                if generation == permit.generation =>
            {
                Err(KernelStatus::StalePermit)
            }
            _ => Err(KernelStatus::StaleHandle),
        }
    }

    pub(crate) fn consumed(
        &self,
        permit: DeviceActivationPermitId,
    ) -> Result<DeviceActivationOutcome, KernelStatus> {
        match self.slots.get(permit.slot as usize) {
            Some(DeviceActivationPermitSlot::Consumed {
                generation,
                outcome,
                ..
            }) if *generation == permit.generation => Ok(*outcome),
            _ => Err(KernelStatus::StaleHandle),
        }
    }

    pub(crate) fn commit(
        &mut self,
        permit: DeviceActivationPermitId,
        outcome: DeviceActivationOutcome,
    ) {
        match self.slots[permit.slot as usize] {
            DeviceActivationPermitSlot::Prepared { generation, activation }
                if generation == permit.generation =>
            {
                self.slots[permit.slot as usize] = DeviceActivationPermitSlot::Consumed {
                    generation,
                    activation,
                    outcome,
                };
            }
            _ => unreachable!("activation commit requires the exact prepared permit"),
        }
    }

    pub(crate) fn abort(&mut self, permit: DeviceActivationPermitId) -> Result<(), KernelStatus> {
        let slot = permit.slot as usize;
        match self.slots.get(slot).copied() {
            Some(DeviceActivationPermitSlot::Prepared { generation, activation })
                if generation == permit.generation =>
            {
                self.slots[slot] = DeviceActivationPermitSlot::Aborted { generation, activation };
                Ok(())
            }
            Some(DeviceActivationPermitSlot::Aborted { generation, .. })
                if generation == permit.generation =>
            {
                Ok(())
            }
            Some(DeviceActivationPermitSlot::Consumed { generation, .. })
                if generation == permit.generation =>
            {
                Err(KernelStatus::AlreadyCompleted)
            }
            Some(_) => Err(KernelStatus::StaleHandle),
            None => Err(KernelStatus::InvalidHandle),
        }
    }

    /// 释放 terminal permit 的观察记录。Prepared 必须先显式 abort，避免静默丢弃
    /// 可能已经进入 gateway 的 operation identity。
    pub(crate) fn close(&mut self, permit: DeviceActivationPermitId) -> Result<(), KernelStatus> {
        let slot = permit.slot as usize;
        let generation = match self.slots.get(slot).copied() {
            Some(DeviceActivationPermitSlot::Consumed { generation, .. })
            | Some(DeviceActivationPermitSlot::Aborted { generation, .. })
                if generation == permit.generation =>
            {
                generation
            }
            Some(DeviceActivationPermitSlot::Prepared { generation, .. })
                if generation == permit.generation =>
            {
                return Err(KernelStatus::OperationDenied)
            }
            Some(_) => return Err(KernelStatus::StaleHandle),
            None => return Err(KernelStatus::InvalidHandle),
        };
        self.slots[slot] = if generation == u32::MAX {
            DeviceActivationPermitSlot::Retired
        } else {
            DeviceActivationPermitSlot::Vacant {
                next_generation: generation + 1,
            }
        };
        Ok(())
    }
}

impl<const N: usize> Default for DeviceActivationPermitArena<N> {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceWindowClaim {
    pub index: u16,
    pub bytes: u64,
    pub writable: bool,
}

impl DeviceWindowClaim {
    pub const fn new(index: u16, bytes: u64, writable: bool) -> Option<Self> {
        if bytes == 0 || bytes % DEVICE_PAGE_SIZE != 0 {
            None
        } else {
            Some(Self {
                index,
                bytes,
                writable,
            })
        }
    }
}

/// 受信 HiveBase/resource gateway 提交给内核的 lease 事实。
///
/// 构造入口是 `pub(crate)`：Native trap/CapInvoke 不存在把调用方字节解码为本类型的
/// 路径。未来跨特权层 wire 必须由 HiveBase authenticated gateway 先验证，再在内核
/// 内构造；公开字段或 serde decoder 都会破坏 D72。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceLeaseReceipt {
    physical_device: PhysicalDeviceId,
    lease: DeviceLeaseId,
    lease_epoch: u64,
    resource_revision: u64,
    class: DeviceClass,
    isolation: DmaIsolation,
    hivebase_workspace: WorkspaceResourceIdentity,
    driver: ObjectRef,
    driver_lifecycle_epoch: LifecycleEpoch,
    workspace: WorkspaceId,
    address_space: AddressSpaceId,
    interface_revision: u32,
    revocation: RevocationStamp,
    windows: [Option<DeviceWindowClaim>; MAX_DEVICE_WINDOWS],
}

impl DeviceLeaseReceipt {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_gateway_grant(
        grant: PhysicalDeviceLeaseGrant,
        driver: ObjectRef,
        driver_lifecycle_epoch: LifecycleEpoch,
        workspace: WorkspaceId,
        address_space: AddressSpaceId,
        interface_revision: u32,
        revocation: RevocationStamp,
    ) -> Option<Self> {
        if driver.kind as u16 != HandleType::Process as u16
            || driver.generation == 0
            || address_space.generation == 0
            || interface_revision == 0
            || interface_revision != grant.interface_revision()
            || revocation.authority == 0
            || revocation.epoch == 0
        {
            return None;
        }
        let grant_windows = grant.windows();
        let mut windows = [None; MAX_DEVICE_WINDOWS];
        let mut i = 0;
        while i < grant_windows.len() {
            let window = grant_windows[i];
            if window.is_used() {
                windows[i] =
                    DeviceWindowClaim::new(window.index(), window.bytes()?, window.writable());
            }
            i += 1;
        }
        Some(Self {
            physical_device: grant.physical_device(),
            lease: grant.lease(),
            lease_epoch: grant.lease_epoch(),
            resource_revision: grant.resource_revision(),
            class: grant.class(),
            isolation: grant.isolation(),
            hivebase_workspace: grant.workspace(),
            driver,
            driver_lifecycle_epoch,
            workspace,
            address_space,
            interface_revision,
            revocation,
            windows,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceBinding {
    pub physical_device: PhysicalDeviceId,
    pub lease: DeviceLeaseId,
    pub lease_epoch: u64,
    pub resource_revision: u64,
    pub class: DeviceClass,
    pub isolation: DmaIsolation,
    pub hivebase_workspace: WorkspaceResourceIdentity,
    pub driver: ObjectRef,
    pub driver_lifecycle_epoch: LifecycleEpoch,
    pub workspace: WorkspaceId,
    pub address_space: AddressSpaceId,
    pub interface_revision: u32,
}

impl DeviceBinding {
    const fn from_receipt(receipt: DeviceLeaseReceipt) -> Self {
        Self {
            physical_device: receipt.physical_device,
            lease: receipt.lease,
            lease_epoch: receipt.lease_epoch,
            resource_revision: receipt.resource_revision,
            class: receipt.class,
            isolation: receipt.isolation,
            hivebase_workspace: receipt.hivebase_workspace,
            driver: receipt.driver,
            driver_lifecycle_epoch: receipt.driver_lifecycle_epoch,
            workspace: receipt.workspace,
            address_space: receipt.address_space,
            interface_revision: receipt.interface_revision,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceMappingId(u64);

impl DeviceMappingId {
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

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceAttachmentKind {
    Mmio = 1,
    Dma = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceAttachmentId {
    pub slot: u32,
    pub generation: u32,
    pub kind: DeviceAttachmentKind,
}

impl DeviceAttachmentId {
    const fn new(slot: u32, generation: u32, kind: DeviceAttachmentKind) -> Option<Self> {
        if generation == 0 {
            None
        } else {
            Some(Self {
                slot,
                generation,
                kind,
            })
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceMmioRequest {
    pub address_space: AddressSpaceId,
    pub mapping: DeviceMappingId,
    pub layout_reservation: VirtualLayoutReservationId,
    pub window_index: u16,
    pub window_offset: u64,
    pub gva: u64,
    pub length: u64,
    pub writable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceMmioAttachment {
    pub id: DeviceAttachmentId,
    pub device: ObjectRef,
    pub lease_epoch: u64,
    pub address_space: AddressSpaceId,
    pub mapping: DeviceMappingId,
    pub layout_reservation: VirtualLayoutReservationId,
    pub window_index: u16,
    pub window_offset: u64,
    pub gva: u64,
    pub length: u64,
    pub writable: bool,
    /// HS aperture 只在受信四权威 composite 成功后绑定；Prepared 初始为 None。
    /// mapping operation 在第一次 gateway 调用前绑定；Live MMIO attachment
    /// 必须同时持有 aperture 与 mapping operation。unmap operation 在清除 VS PTE
    /// 前固化，以便 `VsDetached` 重试复用 exact identity。
    pub aperture: Option<DeviceApertureId>,
    pub mapping_operation: Option<DeviceGatewayOperationId>,
    pub unmap_operation: Option<DeviceGatewayOperationId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrepareDeviceMmioOutcome {
    Prepared {
        attachment: DeviceAttachmentId,
        saved_operation: Option<DeviceGatewayOperationId>,
    },
    AlreadyLive(DeviceMmioAttachment),
    TerminalReleased,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeviceMmioMappingState {
    Live(DeviceAttachmentId),
    Released,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaPinId {
    pub slot: u32,
    pub generation: u32,
}

impl DmaPinId {
    pub const fn new(slot: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            None
        } else {
            Some(Self { slot, generation })
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinnedDmaBufferReceipt {
    pin: DmaPinId,
    boot_generation: BootGenerationId,
    request_id: u64,
    profile_key: DmaWindowProfileKey,
    object: MemoryObjectId,
    custodian: ObjectRef,
    workspace: WorkspaceId,
    security_scope: SecurityScopeId,
    security_class: MemorySecurityClass,
    object_offset: u64,
    length: u64,
    kind: PinnedDmaKind,
    allowed_direction: DmaDirection,
}

impl PinnedDmaBufferReceipt {
    pub(crate) const fn custodian(self) -> ObjectRef {
        self.custodian
    }

    pub(crate) const fn boot_generation(self) -> BootGenerationId {
        self.boot_generation
    }

    pub(crate) const fn pin(self) -> DmaPinId {
        self.pin
    }

    pub(crate) const fn object(self) -> MemoryObjectId {
        self.object
    }

    pub(crate) const fn security_scope(self) -> SecurityScopeId {
        self.security_scope
    }

    pub(crate) const fn object_offset(self) -> u64 {
        self.object_offset
    }

    pub(crate) const fn kind(self) -> PinnedDmaKind {
        self.kind
    }

    pub(crate) fn matches_generation_profile(
        self,
        boot_generation: BootGenerationId,
        profile_key: DmaWindowProfileKey,
    ) -> bool {
        self.boot_generation == boot_generation && self.profile_key == profile_key
    }

    pub(crate) fn matches_device_custody(
        self,
        custodian: ObjectRef,
        workspace: WorkspaceId,
    ) -> bool {
        self.custodian == custodian && self.workspace == workspace
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) const fn from_mm_pin_authority(
        pin: DmaPinId,
        boot_generation: BootGenerationId,
        request_id: u64,
        profile_key: DmaWindowProfileKey,
        object: MemoryObjectId,
        custodian: ObjectRef,
        workspace: WorkspaceId,
        security_scope: SecurityScopeId,
        security_class: MemorySecurityClass,
        object_offset: u64,
        length: u64,
        kind: PinnedDmaKind,
        allowed_direction: DmaDirection,
    ) -> Option<Self> {
        if boot_generation.raw() == 0
            || request_id == 0
            || profile_key.raw() == 0
            || custodian.kind as u16 != HandleType::Process as u16
            || custodian.generation == 0
            || length == 0
            || object_offset % DEVICE_PAGE_SIZE != 0
            || length % DEVICE_PAGE_SIZE != 0
            || object_offset.checked_add(length).is_none()
        {
            return None;
        }
        Some(Self {
            pin,
            boot_generation,
            request_id,
            profile_key,
            object,
            custodian,
            workspace,
            security_scope,
            security_class,
            object_offset,
            length,
            kind,
            allowed_direction,
        })
    }
}

/// SYSTEM MM 的一次性 pin policy fact。字段私有且无 Native decoder；它固定
/// MemoryObject window 与策略，resident page identity 仍必须由 page authority
/// 自己解析，调用方不能在这里自报 page/guest-physical address。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmDmaPinPlan {
    boot_generation: BootGenerationId,
    request_id: u64,
    profile_key: DmaWindowProfileKey,
    hivebase_workspace: WorkspaceResourceIdentity,
    object: MemoryObjectId,
    custodian: ObjectRef,
    workspace: WorkspaceId,
    security_scope: SecurityScopeId,
    security_class: MemorySecurityClass,
    object_offset: u64,
    length: u64,
    kind: PinnedDmaKind,
    allowed_direction: DmaDirection,
}

impl MmDmaPinPlan {
    /// Consume the original MM-sealed policy and the exact live Device binding. Callers resolve
    /// that binding from `profile.device()` and validate its current lease/Process epoch first.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_system_mm(
        boot_generation: BootGenerationId,
        request_id: u64,
        profile: crate::memory_control::MemoryControlDmaProfileBinding,
        device: DeviceBinding,
        object: MemoryObjectId,
        custodian: ObjectRef,
        workspace: WorkspaceId,
        security_scope: SecurityScopeId,
        security_class: MemorySecurityClass,
        object_offset: u64,
        length: u64,
    ) -> Option<Self> {
        let policy = profile.profile();
        if security_class != profile.security_class()
            || length != u64::from(policy.page_count) * DEVICE_PAGE_SIZE
            || device.driver != custodian
            || device.workspace != workspace
            || (security_class == MemorySecurityClass::SystemSecret
                && device.class != DeviceClass::Block)
        {
            return None;
        }
        Self::from_parts(
            boot_generation,
            request_id,
            policy.profile_key,
            device.hivebase_workspace,
            object,
            custodian,
            workspace,
            security_scope,
            security_class,
            object_offset,
            length,
            policy.kind,
            policy.allowed_direction,
        )
    }

    /// Test fixtures without a boot materializer may construct only ordinary plans.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) const fn for_test(
        boot_generation: BootGenerationId,
        request_id: u64,
        profile_key: DmaWindowProfileKey,
        hivebase_workspace: WorkspaceResourceIdentity,
        object: MemoryObjectId,
        custodian: ObjectRef,
        workspace: WorkspaceId,
        security_scope: SecurityScopeId,
        security_class: MemorySecurityClass,
        object_offset: u64,
        length: u64,
        kind: PinnedDmaKind,
        allowed_direction: DmaDirection,
    ) -> Option<Self> {
        if security_class.raw() != MemorySecurityClass::Ordinary.raw() {
            return None;
        }
        Self::from_parts(
            boot_generation,
            request_id,
            profile_key,
            hivebase_workspace,
            object,
            custodian,
            workspace,
            security_scope,
            security_class,
            object_offset,
            length,
            kind,
            allowed_direction,
        )
    }

    #[allow(clippy::too_many_arguments)]
    const fn from_parts(
        boot_generation: BootGenerationId,
        request_id: u64,
        profile_key: DmaWindowProfileKey,
        hivebase_workspace: WorkspaceResourceIdentity,
        object: MemoryObjectId,
        custodian: ObjectRef,
        workspace: WorkspaceId,
        security_scope: SecurityScopeId,
        security_class: MemorySecurityClass,
        object_offset: u64,
        length: u64,
        kind: PinnedDmaKind,
        allowed_direction: DmaDirection,
    ) -> Option<Self> {
        if boot_generation.raw() == 0
            || request_id == 0
            || profile_key.raw() == 0
            || object.generation == 0
            || custodian.kind as u16 != HandleType::Process as u16
            || custodian.generation == 0
            || security_scope.raw() == 0
            || length == 0
            || object_offset % DEVICE_PAGE_SIZE != 0
            || length % DEVICE_PAGE_SIZE != 0
            || object_offset.checked_add(length).is_none()
            || length / DEVICE_PAGE_SIZE > MAX_RESIDENT_DMA_PIN_PAGES as u64
        {
            None
        } else {
            Some(Self {
                boot_generation,
                request_id,
                profile_key,
                hivebase_workspace,
                object,
                custodian,
                workspace,
                security_scope,
                security_class,
                object_offset,
                length,
                kind,
                allowed_direction,
            })
        }
    }

    pub(crate) const fn boot_generation(self) -> BootGenerationId {
        self.boot_generation
    }

    pub(crate) const fn object(self) -> MemoryObjectId {
        self.object
    }

    pub(crate) const fn object_offset(self) -> u64 {
        self.object_offset
    }

    pub(crate) const fn length(self) -> u64 {
        self.length
    }

    pub(crate) const fn workspace(self) -> WorkspaceId {
        self.workspace
    }

    pub(crate) const fn security_scope(self) -> SecurityScopeId {
        self.security_scope
    }

    pub(crate) const fn security_class(self) -> MemorySecurityClass {
        self.security_class
    }

    pub(crate) const fn kind(self) -> PinnedDmaKind {
        self.kind
    }
}

/// authenticated HS gateway 对 exact resident backing set 的提交事实。digest
/// 是跨层集合对账键，不是 capability authenticator；权威性来自私有 gateway
/// call context 与 kernel live pin transaction。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaBackingPinReceipt {
    backing: DmaBackingPinId,
    pin: DmaPinId,
    hivebase_workspace: WorkspaceResourceIdentity,
    page_count: u16,
    page_set_digest: [u8; 32],
    kind: PinnedDmaKind,
    allowed_direction: DmaDirection,
    operation: DeviceGatewayOperationId,
}

impl DmaBackingPinReceipt {
    pub(crate) const fn from_hivebase_grant(
        grant: DmaBackingPinGrant,
        pin: DmaPinId,
    ) -> Option<Self> {
        if pin.generation == 0 {
            None
        } else {
            Some(Self {
                backing: grant.backing(),
                pin,
                hivebase_workspace: grant.workspace(),
                page_count: grant.page_count(),
                page_set_digest: grant.page_set_digest(),
                kind: grant.kind(),
                allowed_direction: grant.allowed_direction(),
                operation: grant.operation(),
            })
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceDmaRequest {
    pub pin: PinnedDmaBufferReceipt,
    pub binding_key: u64,
    pub buffer_offset: u64,
    pub length: u64,
    pub direction: DmaDirection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceDmaAttachment {
    pub id: DeviceAttachmentId,
    pub device: ObjectRef,
    pub lease_epoch: u64,
    pub pin: DmaPinId,
    pub binding_key: u64,
    pub object: MemoryObjectId,
    pub security_scope: SecurityScopeId,
    pub object_offset: u64,
    pub length: u64,
    pub direction: DmaDirection,
    pub kind: PinnedDmaKind,
    pub backing: DmaBackingPinId,
    pub backing_offset: u64,
    pub dma_binding: Option<DmaDeviceBindingId>,
    pub device_address: Option<DmaDeviceAddress>,
    pub mapping_operation: Option<DeviceGatewayOperationId>,
    pub quiesce_sequence: Option<u64>,
    pub unmap_operation: Option<DeviceGatewayOperationId>,
}

fn dma_attachment_matches_prepared_use(
    found: DeviceDmaAttachment,
    binding: DeviceBinding,
    device: ObjectRef,
    prepared: &PreparedDmaPinUse,
    backing_offset: u64,
) -> bool {
    let receipt = prepared.receipt;
    let use_claim = prepared.use_claim;
    found.device == device
        && found.lease_epoch == binding.lease_epoch
        && found.pin == prepared.pin
        && found.binding_key == use_claim.binding_key
        && found.object == receipt.object
        && found.security_scope == receipt.security_scope
        && found.object_offset == use_claim.object_offset
        && found.length == use_claim.length
        && found.direction == use_claim.direction
        && found.kind == receipt.kind
        && found.backing == prepared.backing
        && found.backing_offset == backing_offset
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DmaPinUse {
    device: ObjectRef,
    binding_key: u64,
    object_offset: u64,
    length: u64,
    direction: DmaDirection,
}

#[derive(Clone, Copy)]
struct DmaPinRecord {
    receipt: PinnedDmaBufferReceipt,
    hivebase_workspace: WorkspaceResourceIdentity,
    backing: Option<DmaBackingPinId>,
    /// Persisted before the first HiveBase backing-pin call. `None` is a purely local reservation
    /// and may be aborted without reconciliation; `Some` is the exact recovery owner.
    pin_operation: Option<DeviceGatewayOperationId>,
    page_set_digest: [u8; 32],
    page_count: usize,
    pages: [Option<crate::vm::ResidentPageId>; MAX_RESIDENT_DMA_PIN_PAGES],
    prepared_use: Option<DmaPinUse>,
    attached_use: Option<(DmaPinUse, DeviceAttachmentId)>,
}

#[derive(Clone, Copy)]
enum DmaPinSlot {
    Vacant {
        next_generation: u32,
    },
    Prepared {
        generation: u32,
        record: DmaPinRecord,
    },
    Live {
        generation: u32,
        record: DmaPinRecord,
    },
    Revoking {
        generation: u32,
        record: DmaPinRecord,
        unpin_operation: DeviceGatewayOperationId,
    },
    BackingDetached {
        generation: u32,
        record: DmaPinRecord,
        grant: DmaBackingUnpinGrant,
    },
    Retired,
}

impl DmaPinSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

/// kernel logical pin prepare token：同时持有 resident authority 的 exact page
/// reservations。它不实现 Copy/Clone，必须显式 commit 或 abort。
pub(crate) struct PreparedDmaPinTransaction {
    pin: DmaPinId,
    resident: PreparedResidentDmaPin,
    hivebase_workspace: WorkspaceResourceIdentity,
    page_set_digest: [u8; 32],
    kind: PinnedDmaKind,
    allowed_direction: DmaDirection,
    operation: Option<DeviceGatewayOperationId>,
}

impl PreparedDmaPinTransaction {
    pub(crate) const fn pin(&self) -> DmaPinId {
        self.pin
    }

    pub(crate) const fn hivebase_workspace(&self) -> WorkspaceResourceIdentity {
        self.hivebase_workspace
    }

    pub(crate) const fn page_set_digest(&self) -> [u8; 32] {
        self.page_set_digest
    }

    pub(crate) const fn kind(&self) -> PinnedDmaKind {
        self.kind
    }

    pub(crate) const fn allowed_direction(&self) -> DmaDirection {
        self.allowed_direction
    }

    pub(crate) const fn saved_operation(&self) -> Option<DeviceGatewayOperationId> {
        self.operation
    }

    pub(crate) const fn page_count(&self) -> usize {
        self.resident.page_count()
    }

    pub(crate) fn backing_fact(&self, index: usize) -> Option<ResidentDmaBackingFact> {
        self.resident.backing_fact(index)
    }
}

/// Device authority 唯一接受的 pin-use 计划。receipt 字段已经由 live pin
/// authority 重解并核对，Device 不能直接从调用方 receipt 构造本类型。
pub(crate) struct PreparedDmaPinUse {
    pin: DmaPinId,
    receipt: PinnedDmaBufferReceipt,
    backing: DmaBackingPinId,
    use_claim: DmaPinUse,
    fresh: bool,
}

pub(crate) enum PrepareDmaPinUseOutcome {
    Prepared(PreparedDmaPinUse),
    AlreadyCommitted {
        attachment: DeviceAttachmentId,
        backing: DmaBackingPinId,
    },
}

impl PreparedDmaPinUse {
    pub(crate) const fn is_fresh(&self) -> bool {
        self.fresh
    }

    pub(crate) const fn transport_binding_parts(
        &self,
    ) -> (DmaBackingPinId, u64, u64, DmaDirection) {
        (
            self.backing,
            self.use_claim.object_offset - self.receipt.object_offset,
            self.use_claim.length,
            self.use_claim.direction,
        )
    }
}

/// Exact binding 的硬件静止前置事实。正式路径只从 Device slot 保存的 HS quiesce grant 派生；
/// completion_sequence 使用该 lease/revoke operation 的稳定非零编号，不额外铸造计数器，
/// 也不作为后续 unmap 的 operation。它不是 VU 可导入的 receipt。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaDeviceQuiesceReceipt {
    device: ObjectRef,
    lease: DeviceLeaseId,
    lease_epoch: u64,
    binding: DmaDeviceBindingId,
    pin: DmaPinId,
    completion_sequence: u64,
}

impl DmaDeviceQuiesceReceipt {
    #[cfg(test)]
    pub(crate) const fn from_trusted_device_service(
        device: ObjectRef,
        lease: DeviceLeaseId,
        lease_epoch: u64,
        binding: DmaDeviceBindingId,
        pin: DmaPinId,
        completion_sequence: u64,
    ) -> Option<Self> {
        if device.kind as u16 != HandleType::Device as u16
            || device.generation == 0
            || lease_epoch == 0
            || pin.generation == 0
            || completion_sequence == 0
        {
            None
        } else {
            Some(Self {
                device,
                lease,
                lease_epoch,
                binding,
                pin,
                completion_sequence,
            })
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DmaDeviceUnmapRequest {
    pub attachment: DeviceAttachmentId,
    pub device: ObjectRef,
    pub lease: DeviceLeaseId,
    pub lease_epoch: u64,
    pub pin: DmaPinId,
    pub backing: DmaBackingPinId,
    pub binding: DmaDeviceBindingId,
    pub mapping_operation: DeviceGatewayOperationId,
    pub unmap_operation: DeviceGatewayOperationId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DmaBackingUnpinRequest {
    backing: DmaBackingPinId,
    pin: DmaPinId,
    hivebase_workspace: WorkspaceResourceIdentity,
    page_set_digest: [u8; 32],
    pin_operation: DeviceGatewayOperationId,
    unpin_operation: DeviceGatewayOperationId,
}

impl DmaBackingUnpinRequest {
    pub(crate) const fn backing(&self) -> DmaBackingPinId {
        self.backing
    }

    pub(crate) const fn hivebase_workspace(&self) -> WorkspaceResourceIdentity {
        self.hivebase_workspace
    }

    pub(crate) const fn page_set_digest(&self) -> [u8; 32] {
        self.page_set_digest
    }

    pub(crate) const fn pin_operation(&self) -> DeviceGatewayOperationId {
        self.pin_operation
    }

    pub(crate) const fn unpin_operation(&self) -> DeviceGatewayOperationId {
        self.unpin_operation
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaBackingUnpinReceipt {
    grant: DmaBackingUnpinGrant,
}

impl DmaBackingUnpinReceipt {
    pub(crate) const fn from_hivebase(grant: DmaBackingUnpinGrant) -> Self {
        Self { grant }
    }
}

/// SYSTEM MM policy、ResidentPage identity 与 HiveBase backing pin 的 bounded
/// kernel projection。它不决定 quota/Buffer ownership，也不持有 host-physical address；Device
/// authority 必须通过本 ledger live-resolve，receipt 副本不能自证。
pub struct DmaPinAuthority<const PINS: usize> {
    slots: [DmaPinSlot; PINS],
}

impl<const PINS: usize> DmaPinAuthority<PINS> {
    pub const fn new() -> Self {
        assert!(PINS <= u32::MAX as usize);
        Self {
            slots: [DmaPinSlot::fresh(); PINS],
        }
    }

    pub(crate) fn init_in_place(out: &mut MaybeUninit<Self>) {
        assert!(PINS <= u32::MAX as usize);
        let this = out.as_mut_ptr();
        // SAFETY: each slot is initialized exactly once before publication.
        unsafe {
            let slots = core::ptr::addr_of_mut!((*this).slots).cast::<DmaPinSlot>();
            for index in 0..PINS {
                slots.add(index).write(DmaPinSlot::fresh());
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_pin<const RESIDENTS: usize, const RESIDENT_ATTACHMENTS: usize>(
        &mut self,
        plan: MmDmaPinPlan,
        resolved_pages: &[crate::vm::ResolvedResidentPage],
        resident: &mut ResidentPageAuthority<RESIDENTS, RESIDENT_ATTACHMENTS>,
    ) -> Result<PreparedDmaPinTransaction, KernelStatus> {
        let expected_pages = usize::try_from(plan.length / DEVICE_PAGE_SIZE)
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        if expected_pages == 0
            || expected_pages != resolved_pages.len()
            || expected_pages > MAX_RESIDENT_DMA_PIN_PAGES
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        for state in &self.slots {
            let DmaPinSlot::Prepared { record, .. } = state else {
                continue;
            };
            if !dma_pin_record_matches_plan(record, plan, resolved_pages) {
                continue;
            }
            let pin = record.receipt.pin;
            let prepared = resident.resume_prepared_dma_pin(pin, plan, resolved_pages)?;
            let (hivebase_workspace, page_set_digest, pages) =
                dma_pin_backing_facts(pin, plan, &prepared);
            if hivebase_workspace != plan.hivebase_workspace
                || hivebase_workspace != record.hivebase_workspace
                || page_set_digest != record.page_set_digest
                || pages != record.pages
            {
                return Err(KernelStatus::StalePermit);
            }
            return Ok(PreparedDmaPinTransaction {
                pin,
                resident: prepared,
                hivebase_workspace,
                page_set_digest,
                kind: plan.kind,
                allowed_direction: plan.allowed_direction,
                operation: record.pin_operation,
            });
        }
        let slot = self
            .slots
            .iter()
            .position(|slot| matches!(slot, DmaPinSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let generation = match self.slots[slot] {
            DmaPinSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!("selected DMA pin slot must be vacant"),
        };
        let pin = DmaPinId::new(slot as u32, generation).ok_or(KernelStatus::ResourceExhausted)?;
        let prepared = resident.prepare_dma_pin(pin, plan, resolved_pages)?;
        let (hivebase_workspace, page_set_digest, pages) =
            dma_pin_backing_facts(pin, plan, &prepared);
        if hivebase_workspace != plan.hivebase_workspace {
            resident.abort_dma_pin(prepared);
            return Err(KernelStatus::StalePermit);
        }
        let receipt = PinnedDmaBufferReceipt::from_mm_pin_authority(
            pin,
            plan.boot_generation,
            plan.request_id,
            plan.profile_key,
            plan.object,
            plan.custodian,
            plan.workspace,
            plan.security_scope,
            plan.security_class,
            plan.object_offset,
            plan.length,
            plan.kind,
            plan.allowed_direction,
        )
        .expect("SYSTEM MM pin plan was validated before resident reservation");
        self.slots[slot] = DmaPinSlot::Prepared {
            generation,
            record: DmaPinRecord {
                receipt,
                hivebase_workspace,
                backing: None,
                pin_operation: None,
                page_set_digest,
                page_count: expected_pages,
                pages,
                prepared_use: None,
                attached_use: None,
            },
        };
        Ok(PreparedDmaPinTransaction {
            pin,
            resident: prepared,
            hivebase_workspace,
            page_set_digest,
            kind: plan.kind,
            allowed_direction: plan.allowed_direction,
            operation: None,
        })
    }

    /// Bind the generation-wide operation before the first HiveBase effect. This mutates both the
    /// durable pin journal and its short-lived witness in one kernel gate; exact retries recover
    /// the same value from the journal instead of minting again.
    pub(crate) fn bind_prepared_pin_operation(
        &mut self,
        prepared: &mut PreparedDmaPinTransaction,
        operation: DeviceGatewayOperationId,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(prepared.pin)?;
        let DmaPinSlot::Prepared { record, .. } = &mut self.slots[slot] else {
            return Err(KernelStatus::AlreadyCompleted);
        };
        match (record.pin_operation, prepared.operation) {
            (None, None) if record.backing.is_none() => {
                record.pin_operation = Some(operation);
                prepared.operation = Some(operation);
                Ok(())
            }
            (Some(found), Some(witness)) if found == operation && witness == operation => Ok(()),
            _ => Err(KernelStatus::StalePermit),
        }
    }

    pub(crate) fn bind_prepared_backing(
        &mut self,
        pin: DmaPinId,
        backing: DmaBackingPinReceipt,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(pin)?;
        let DmaPinSlot::Prepared { record, .. } = &mut self.slots[slot] else {
            return Err(KernelStatus::AlreadyCompleted);
        };
        if backing.pin != pin
            || backing.hivebase_workspace != record.hivebase_workspace
            || backing.page_count as usize != record.page_count
            || backing.page_set_digest != record.page_set_digest
            || backing.kind != record.receipt.kind
            || backing.allowed_direction != record.receipt.allowed_direction
            || Some(backing.operation) != record.pin_operation
        {
            return Err(KernelStatus::StalePermit);
        }
        match record.backing {
            None => {
                record.backing = Some(backing.backing);
                Ok(())
            }
            Some(found) if found == backing.backing => Ok(()),
            Some(_) => Err(KernelStatus::StalePermit),
        }
    }

    pub(crate) fn commit_pin<const RESIDENTS: usize, const RESIDENT_ATTACHMENTS: usize>(
        &mut self,
        prepared: PreparedDmaPinTransaction,
        resident: &mut ResidentPageAuthority<RESIDENTS, RESIDENT_ATTACHMENTS>,
    ) -> Result<PinnedDmaBufferReceipt, KernelStatus> {
        let slot = self.locate(prepared.pin)?;
        let (generation, record) = match self.slots[slot] {
            DmaPinSlot::Prepared { generation, record } => (generation, record),
            DmaPinSlot::Live { .. } => return Err(KernelStatus::AlreadyCompleted),
            DmaPinSlot::Revoking { .. } | DmaPinSlot::BackingDetached { .. } => {
                return Err(KernelStatus::StalePermit)
            }
            DmaPinSlot::Vacant { .. } | DmaPinSlot::Retired => unreachable!(),
        };
        let _backing = record.backing.ok_or(KernelStatus::StalePermit)?;
        if record.pin_operation != prepared.operation || prepared.operation.is_none() {
            return Err(KernelStatus::StalePermit);
        }
        resident.commit_dma_pin(prepared.resident);
        self.slots[slot] = DmaPinSlot::Live { generation, record };
        Ok(record.receipt)
    }

    pub(crate) fn abort_local_pin<const RESIDENTS: usize, const RESIDENT_ATTACHMENTS: usize>(
        &mut self,
        prepared: PreparedDmaPinTransaction,
        resident: &mut ResidentPageAuthority<RESIDENTS, RESIDENT_ATTACHMENTS>,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(prepared.pin)?;
        let generation = match self.slots[slot] {
            DmaPinSlot::Prepared { generation, record }
                if record.pin_operation.is_none()
                    && prepared.operation.is_none()
                    && record.backing.is_none() =>
            {
                generation
            }
            DmaPinSlot::Prepared { .. } => return Err(KernelStatus::StalePermit),
            DmaPinSlot::Live { .. }
            | DmaPinSlot::Revoking { .. }
            | DmaPinSlot::BackingDetached { .. } => return Err(KernelStatus::AlreadyCompleted),
            DmaPinSlot::Vacant { .. } | DmaPinSlot::Retired => unreachable!(),
        };
        resident.abort_dma_pin(prepared.resident);
        self.vacate(slot, generation);
        Ok(())
    }

    /// Consume a trusted terminal HiveBase abort. Once an operation may have crossed the gateway,
    /// this is the only path allowed to release resident reservations and advance pin generation.
    pub(crate) fn abort_pin_terminal<const RESIDENTS: usize, const RESIDENT_ATTACHMENTS: usize>(
        &mut self,
        prepared: PreparedDmaPinTransaction,
        operation: DeviceGatewayOperationId,
        resident: &mut ResidentPageAuthority<RESIDENTS, RESIDENT_ATTACHMENTS>,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(prepared.pin)?;
        let generation = match self.slots[slot] {
            DmaPinSlot::Prepared { generation, record }
                if record.pin_operation == Some(operation)
                    && prepared.operation == Some(operation)
                    && record.backing.is_none() =>
            {
                generation
            }
            DmaPinSlot::Prepared { .. } => return Err(KernelStatus::StalePermit),
            DmaPinSlot::Live { .. }
            | DmaPinSlot::Revoking { .. }
            | DmaPinSlot::BackingDetached { .. } => return Err(KernelStatus::AlreadyCompleted),
            DmaPinSlot::Vacant { .. } | DmaPinSlot::Retired => unreachable!(),
        };
        resident.abort_dma_pin(prepared.resident);
        self.vacate(slot, generation);
        Ok(())
    }

    pub fn live_receipt(&self, pin: DmaPinId) -> Result<PinnedDmaBufferReceipt, KernelStatus> {
        let slot = self.locate(pin)?;
        match self.slots[slot] {
            DmaPinSlot::Live { record, .. } => Ok(record.receipt),
            DmaPinSlot::Prepared { .. }
            | DmaPinSlot::Revoking { .. }
            | DmaPinSlot::BackingDetached { .. } => Err(KernelStatus::StalePermit),
            DmaPinSlot::Vacant { .. } | DmaPinSlot::Retired => unreachable!(),
        }
    }

    /// Recover the unique already-published pin for an exact SYSTEM MM plan. This is the
    /// lost-success path for `PublishPinnedDmaWindow`; it never treats a receipt copy as
    /// authority and rejects an impossible duplicate live match.
    pub(crate) fn live_receipt_for_plan(
        &self,
        plan: MmDmaPinPlan,
        resolved_pages: &[crate::vm::ResolvedResidentPage],
    ) -> Result<Option<PinnedDmaBufferReceipt>, KernelStatus> {
        let mut found = None;
        for state in &self.slots {
            let DmaPinSlot::Live { record, .. } = state else {
                continue;
            };
            if !dma_pin_record_matches_plan(record, plan, resolved_pages) {
                continue;
            }
            if found.replace(record.receipt).is_some() {
                return Err(KernelStatus::OperationDenied);
            }
        }
        Ok(found)
    }

    pub(crate) fn preflight_device_use(
        &self,
        device: ObjectRef,
        request: DeviceDmaRequest,
    ) -> Result<PrepareDmaPinUseOutcome, KernelStatus> {
        let slot = self.locate(request.pin.pin)?;
        let DmaPinSlot::Live { record, .. } = &self.slots[slot] else {
            return Err(KernelStatus::StalePermit);
        };
        if request.pin != record.receipt
            || record.backing.is_none()
            || request.binding_key == 0
            || request.length == 0
            || request.buffer_offset % DEVICE_PAGE_SIZE != 0
            || request.length % DEVICE_PAGE_SIZE != 0
            || !record.receipt.allowed_direction.allows(request.direction)
            || request
                .buffer_offset
                .checked_add(request.length)
                .is_none_or(|end| end > record.receipt.length)
        {
            return Err(KernelStatus::OperationDenied);
        }
        let object_offset = record
            .receipt
            .object_offset
            .checked_add(request.buffer_offset)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let use_claim = DmaPinUse {
            device,
            binding_key: request.binding_key,
            object_offset,
            length: request.length,
            direction: request.direction,
        };
        if let Some((found, attachment)) = record.attached_use {
            return if found == use_claim {
                Ok(PrepareDmaPinUseOutcome::AlreadyCommitted {
                    attachment,
                    backing: record.backing.expect("Live pin must have a backing pin"),
                })
            } else if found.device == device && found.binding_key == request.binding_key {
                Err(KernelStatus::StalePermit)
            } else {
                Err(KernelStatus::OperationDenied)
            };
        }
        let fresh = match record.prepared_use {
            None => true,
            Some(found) if found == use_claim => false,
            Some(found) if found.device == device && found.binding_key == request.binding_key => {
                return Err(KernelStatus::StalePermit);
            }
            Some(_) => return Err(KernelStatus::OperationDenied),
        };
        Ok(PrepareDmaPinUseOutcome::Prepared(PreparedDmaPinUse {
            pin: request.pin.pin,
            receipt: record.receipt,
            backing: record.backing.expect("Live pin must have a backing pin"),
            use_claim,
            fresh,
        }))
    }

    pub(crate) fn prepare_device_use(
        &mut self,
        device: ObjectRef,
        request: DeviceDmaRequest,
    ) -> Result<PrepareDmaPinUseOutcome, KernelStatus> {
        let outcome = self.preflight_device_use(device, request)?;
        if let PrepareDmaPinUseOutcome::Prepared(prepared) = &outcome {
            if prepared.fresh {
                let slot = self.locate(prepared.pin)?;
                let DmaPinSlot::Live { record, .. } = &mut self.slots[slot] else {
                    return Err(KernelStatus::StalePermit);
                };
                if record.prepared_use.is_some() {
                    return Err(KernelStatus::StalePermit);
                }
                record.prepared_use = Some(prepared.use_claim);
            }
        }
        Ok(outcome)
    }

    pub(crate) fn abort_device_use(
        &mut self,
        prepared: PreparedDmaPinUse,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(prepared.pin)?;
        let DmaPinSlot::Live { record, .. } = &mut self.slots[slot] else {
            return Err(KernelStatus::StalePermit);
        };
        if record.prepared_use != Some(prepared.use_claim) || record.attached_use.is_some() {
            return Err(KernelStatus::StalePermit);
        }
        record.prepared_use = None;
        Ok(())
    }

    pub(crate) fn preflight_device_use_abort(
        &self,
        prepared: &PreparedDmaPinUse,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(prepared.pin)?;
        let DmaPinSlot::Live { record, .. } = self.slots[slot] else {
            return Err(KernelStatus::StalePermit);
        };
        if record.prepared_use == Some(prepared.use_claim) && record.attached_use.is_none() {
            Ok(())
        } else {
            Err(KernelStatus::StalePermit)
        }
    }

    pub(crate) fn commit_device_use_abort(&mut self, prepared: PreparedDmaPinUse) {
        self.abort_device_use(prepared)
            .expect("same-gate DMA pin-use abort preflight must remain exact");
    }

    pub(crate) fn commit_device_use(
        &mut self,
        prepared: PreparedDmaPinUse,
        attachment: DeviceAttachmentId,
    ) {
        let slot = self
            .locate(prepared.pin)
            .expect("pin-use commit fixed a live pin generation");
        let DmaPinSlot::Live { record, .. } = &mut self.slots[slot] else {
            unreachable!("pin-use commit requires live pin")
        };
        assert_eq!(record.receipt, prepared.receipt);
        assert_eq!(record.prepared_use, Some(prepared.use_claim));
        assert!(record.attached_use.is_none());
        record.prepared_use = None;
        record.attached_use = Some((prepared.use_claim, attachment));
    }

    pub(crate) fn detach_device_use(
        &mut self,
        pin: DmaPinId,
        attachment: DeviceAttachmentId,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(pin)?;
        let DmaPinSlot::Live { record, .. } = &mut self.slots[slot] else {
            return Err(KernelStatus::StalePermit);
        };
        match record.attached_use {
            Some((_, found)) if found == attachment => {
                record.attached_use = None;
                Ok(())
            }
            _ => Err(KernelStatus::StalePermit),
        }
    }

    pub(crate) fn preflight_device_use_detach(
        &self,
        pin: DmaPinId,
        attachment: DeviceAttachmentId,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(pin)?;
        let DmaPinSlot::Live { record, .. } = self.slots[slot] else {
            return Err(KernelStatus::StalePermit);
        };
        match record.attached_use {
            Some((_, found)) if found == attachment => Ok(()),
            _ => Err(KernelStatus::StalePermit),
        }
    }

    pub(crate) fn commit_device_use_detach(
        &mut self,
        pin: DmaPinId,
        attachment: DeviceAttachmentId,
    ) {
        self.detach_device_use(pin, attachment)
            .expect("same-gate DMA pin-use detach preflight must remain exact");
    }

    /// Enumerate original pin ownership even after its Device use has detached. The pin journal
    /// remains the recovery owner through backing release; no Device-to-pin shadow table exists.
    pub(crate) fn custodian_pin_to_reclaim(
        &self,
        generation: BootGenerationId,
        custodian: ObjectRef,
    ) -> Result<Option<DmaPinId>, KernelStatus> {
        let mut selected = None;
        for state in &self.slots {
            let (record, prepared) = match state {
                DmaPinSlot::Prepared { record, .. } => (record, true),
                DmaPinSlot::Live { record, .. }
                | DmaPinSlot::Revoking { record, .. }
                | DmaPinSlot::BackingDetached { record, .. } => (record, false),
                _ => continue,
            };
            if record.receipt.custodian != custodian {
                continue;
            }
            if record.receipt.boot_generation != generation || prepared {
                return Err(KernelStatus::StalePermit);
            }
            if selected.is_none() {
                selected = Some(record.receipt.pin);
            }
        }
        Ok(selected)
    }

    pub(crate) fn has_custodian_pin(&self, custodian: ObjectRef) -> bool {
        self.slots.iter().any(|state| match state {
            DmaPinSlot::Prepared { record, .. }
            | DmaPinSlot::Live { record, .. }
            | DmaPinSlot::Revoking { record, .. }
            | DmaPinSlot::BackingDetached { record, .. } => record.receipt.custodian == custodian,
            _ => false,
        })
    }

    pub(crate) fn preflight_custodian_unpin(
        &self,
        pin: DmaPinId,
        generation: BootGenerationId,
        custodian: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let record = match &self.slots[self.locate(pin)?] {
            DmaPinSlot::Live { record, .. }
            | DmaPinSlot::Revoking { record, .. }
            | DmaPinSlot::BackingDetached { record, .. } => record,
            _ => return Err(KernelStatus::StalePermit),
        };
        if record.receipt.boot_generation != generation || record.receipt.custodian != custodian {
            return Err(KernelStatus::StalePermit);
        }
        if record.prepared_use.is_some() || record.attached_use.is_some() {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(())
    }

    pub(crate) fn begin_unpin(
        &mut self,
        pin: DmaPinId,
        operations: &mut DeviceGatewayOperationAuthority,
    ) -> Result<DmaBackingUnpinRequest, KernelStatus> {
        let slot = self.locate(pin)?;
        let (generation, record, unpin_operation) = match self.slots[slot] {
            DmaPinSlot::Live { generation, record } => {
                if record.prepared_use.is_some() || record.attached_use.is_some() {
                    return Err(KernelStatus::OperationDenied);
                }
                let pin_operation = record.pin_operation.ok_or(KernelStatus::StalePermit)?;
                let unpin_operation = operations.mint()?;
                if unpin_operation.raw() <= pin_operation.raw() {
                    return Err(KernelStatus::StalePermit);
                }
                self.slots[slot] = DmaPinSlot::Revoking {
                    generation,
                    record,
                    unpin_operation,
                };
                (generation, record, unpin_operation)
            }
            DmaPinSlot::Revoking {
                generation,
                record,
                unpin_operation: found,
            } => (generation, record, found),
            DmaPinSlot::BackingDetached {
                generation,
                record,
                grant,
            } => (generation, record, grant.unpin_operation()),
            DmaPinSlot::Prepared { .. } => return Err(KernelStatus::StalePermit),
            DmaPinSlot::Vacant { .. } | DmaPinSlot::Retired => unreachable!(),
        };
        debug_assert_eq!(generation, pin.generation);
        Ok(DmaBackingUnpinRequest {
            backing: record.backing.expect("Live pin must have a backing pin"),
            pin,
            hivebase_workspace: record.hivebase_workspace,
            page_set_digest: record.page_set_digest,
            pin_operation: record
                .pin_operation
                .expect("published DMA pin must retain its mapping operation"),
            unpin_operation,
        })
    }

    pub(crate) fn finish_unpin<const RESIDENTS: usize, const RESIDENT_ATTACHMENTS: usize>(
        &mut self,
        receipt: DmaBackingUnpinReceipt,
        resident: &mut ResidentPageAuthority<RESIDENTS, RESIDENT_ATTACHMENTS>,
    ) -> Result<(), KernelStatus> {
        let grant = receipt.grant;
        let (slot, pin) = self
            .slots
            .iter()
            .enumerate()
            .find_map(|(slot, state)| match state {
                DmaPinSlot::Revoking { record, .. }
                | DmaPinSlot::BackingDetached { record, .. }
                    if record.backing == Some(grant.backing()) =>
                {
                    Some((slot, record.receipt.pin))
                }
                _ => None,
            })
            .ok_or(KernelStatus::StalePermit)?;
        let (generation, record, unpin_operation, already_detached) = match self.slots[slot] {
            DmaPinSlot::Revoking {
                generation,
                record,
                unpin_operation,
            } => (generation, record, unpin_operation, false),
            DmaPinSlot::BackingDetached {
                generation,
                record,
                grant: found,
            } => (generation, record, found.unpin_operation(), true),
            DmaPinSlot::Prepared { .. } | DmaPinSlot::Live { .. } => {
                return Err(KernelStatus::StalePermit)
            }
            DmaPinSlot::Vacant { .. } | DmaPinSlot::Retired => unreachable!(),
        };
        if grant.backing()
            != record
                .backing
                .expect("Revoking pin must have a backing pin")
            || grant.workspace() != record.hivebase_workspace
            || grant.page_set_digest() != record.page_set_digest
            || Some(grant.pin_operation()) != record.pin_operation
            || grant.unpin_operation() != unpin_operation
        {
            return Err(KernelStatus::StalePermit);
        }
        if already_detached {
            return Ok(());
        }
        let mut page_ids = [None; MAX_RESIDENT_DMA_PIN_PAGES];
        page_ids[..record.page_count].copy_from_slice(&record.pages[..record.page_count]);
        let mut dense = [crate::vm::ResidentPageId::new(0, 1).unwrap(); MAX_RESIDENT_DMA_PIN_PAGES];
        for (index, page) in page_ids[..record.page_count].iter().enumerate() {
            dense[index] = page.expect("Live pin stores a dense resident page set");
        }
        let prepared = resident.prepare_dma_unpin(pin, &dense[..record.page_count])?;
        resident.commit_dma_unpin(prepared);
        self.slots[slot] = DmaPinSlot::BackingDetached {
            generation,
            record,
            grant,
        };
        Ok(())
    }

    pub(crate) fn release_unpin(
        &mut self,
        grant: DmaBackingUnpinGrant,
    ) -> Result<(), KernelStatus> {
        let (slot, generation) = self
            .slots
            .iter()
            .enumerate()
            .find_map(|(slot, state)| match state {
                DmaPinSlot::BackingDetached {
                    generation,
                    grant: found,
                    ..
                } if *found == grant => Some((slot, *generation)),
                _ => None,
            })
            .ok_or(KernelStatus::StalePermit)?;
        self.vacate(slot, generation);
        Ok(())
    }

    fn locate(&self, pin: DmaPinId) -> Result<usize, KernelStatus> {
        let slot = pin.slot as usize;
        let generation = match self.slots.get(slot) {
            Some(DmaPinSlot::Prepared { generation, .. })
            | Some(DmaPinSlot::Live { generation, .. })
            | Some(DmaPinSlot::Revoking { generation, .. })
            | Some(DmaPinSlot::BackingDetached { generation, .. }) => *generation,
            Some(DmaPinSlot::Vacant { next_generation: 1 }) => {
                return Err(KernelStatus::InvalidHandle)
            }
            Some(DmaPinSlot::Vacant { .. } | DmaPinSlot::Retired) => {
                return Err(KernelStatus::StaleHandle)
            }
            None => return Err(KernelStatus::InvalidHandle),
        };
        if generation == pin.generation {
            Ok(slot)
        } else {
            Err(KernelStatus::StaleHandle)
        }
    }

    fn vacate(&mut self, slot: usize, generation: u32) {
        self.slots[slot] = match generation.checked_add(1) {
            Some(next_generation) => DmaPinSlot::Vacant { next_generation },
            None => DmaPinSlot::Retired,
        };
    }
}

fn dma_pin_record_matches_plan(
    record: &DmaPinRecord,
    plan: MmDmaPinPlan,
    resolved_pages: &[crate::vm::ResolvedResidentPage],
) -> bool {
    record.receipt.object == plan.object
        && record.receipt.boot_generation == plan.boot_generation
        && record.receipt.request_id == plan.request_id
        && record.receipt.profile_key == plan.profile_key
        && record.hivebase_workspace == plan.hivebase_workspace
        && record.receipt.custodian == plan.custodian
        && record.receipt.workspace == plan.workspace
        && record.receipt.security_scope == plan.security_scope
        && record.receipt.security_class == plan.security_class
        && record.receipt.object_offset == plan.object_offset
        && record.receipt.length == plan.length
        && record.receipt.kind == plan.kind
        && record.receipt.allowed_direction == plan.allowed_direction
        && record.page_count == resolved_pages.len()
        && record.pages[..record.page_count]
            .iter()
            .zip(resolved_pages)
            .all(|(found, resolved)| *found == Some(resolved.resident_id()))
}

fn dma_pin_backing_facts(
    pin: DmaPinId,
    plan: MmDmaPinPlan,
    prepared: &PreparedResidentDmaPin,
) -> (
    WorkspaceResourceIdentity,
    [u8; 32],
    [Option<crate::vm::ResidentPageId>; MAX_RESIDENT_DMA_PIN_PAGES],
) {
    let mut pages = [None; MAX_RESIDENT_DMA_PIN_PAGES];
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ScriptOS DMA resident page set v1\0");
    hasher.update(&pin.slot.to_le_bytes());
    hasher.update(&pin.generation.to_le_bytes());
    hasher.update(&plan.object.slot.to_le_bytes());
    hasher.update(&plan.object.generation.to_le_bytes());
    hasher.update(&plan.object_offset.to_le_bytes());
    hasher.update(&plan.length.to_le_bytes());
    let first_fact = prepared
        .backing_fact(0)
        .expect("non-empty resident pin has a first backing fact");
    let hivebase_workspace = first_fact.hivebase_workspace;
    hasher.update(&hivebase_workspace.packed().to_le_bytes());
    for (index, page) in pages.iter_mut().enumerate().take(prepared.page_count()) {
        let fact = prepared
            .backing_fact(index)
            .expect("resident pin witness contains a dense exact page set");
        assert_eq!(fact.hivebase_workspace, hivebase_workspace);
        let resident = fact.page.resident_id();
        *page = Some(resident);
        hasher.update(&resident.slot_for_authority().to_le_bytes());
        hasher.update(&resident.generation_for_authority().to_le_bytes());
        hasher.update(&fact.backing_operation.to_le_bytes());
    }
    (hivebase_workspace, *hasher.finalize().as_bytes(), pages)
}

impl<const PINS: usize> Default for DmaPinAuthority<PINS> {
    fn default() -> Self {
        Self::new()
    }
}

/// 真实 mapping/pin composite 成功后的 sealed commit receipt。字段私有，不能由 VU
/// descriptor 构造。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceAttachmentCommitReceipt {
    attachment: DeviceAttachmentId,
    device: ObjectRef,
    lease: DeviceLeaseId,
    lease_epoch: u64,
}

impl DeviceAttachmentCommitReceipt {
    pub(crate) const fn from_trusted_composite(
        attachment: DeviceAttachmentId,
        device: ObjectRef,
        lease: DeviceLeaseId,
        lease_epoch: u64,
    ) -> Self {
        Self {
            attachment,
            device,
            lease,
            lease_epoch,
        }
    }
}

/// 真实 unmap/quiesce composite 完成后的 sealed detach receipt。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceAttachmentDetachReceipt {
    attachment: DeviceAttachmentId,
    device: ObjectRef,
    lease: DeviceLeaseId,
    lease_epoch: u64,
    aperture: Option<DeviceApertureId>,
    dma_binding: Option<DmaDeviceBindingId>,
    mapping_operation: Option<DeviceGatewayOperationId>,
    unmap_operation: Option<DeviceGatewayOperationId>,
}

impl DeviceAttachmentDetachReceipt {
    pub(crate) const fn from_trusted_composite(
        attachment: DeviceAttachmentId,
        device: ObjectRef,
        lease: DeviceLeaseId,
        lease_epoch: u64,
    ) -> Self {
        Self {
            attachment,
            device,
            lease,
            lease_epoch,
            aperture: None,
            dma_binding: None,
            mapping_operation: None,
            unmap_operation: None,
        }
    }

    pub(crate) const fn from_trusted_mmio_composite(
        attachment: DeviceAttachmentId,
        device: ObjectRef,
        receipt: DeviceMmioUnmapReceipt,
    ) -> Self {
        Self {
            attachment,
            device,
            lease: receipt.lease(),
            lease_epoch: receipt.lease_epoch(),
            aperture: Some(receipt.aperture()),
            dma_binding: None,
            mapping_operation: Some(receipt.mapping_operation()),
            unmap_operation: Some(receipt.unmap_operation()),
        }
    }

    pub(crate) const fn from_trusted_dma_composite(
        attachment: DeviceAttachmentId,
        device: ObjectRef,
        lease: DeviceLeaseId,
        lease_epoch: u64,
        dma_binding: DmaDeviceBindingId,
        mapping_operation: DeviceGatewayOperationId,
        unmap_operation: DeviceGatewayOperationId,
    ) -> Self {
        Self {
            attachment,
            device,
            lease,
            lease_epoch,
            aperture: None,
            dma_binding: Some(dma_binding),
            mapping_operation: Some(mapping_operation),
            unmap_operation: Some(unmap_operation),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceReleasedReceipt {
    device: ObjectRef,
    physical_device: PhysicalDeviceId,
    lease: DeviceLeaseId,
    lease_epoch: u64,
    resource_revision: u64,
    revoke_operation: DeviceGatewayOperationId,
}

impl DeviceReleasedReceipt {
    pub(crate) const fn from_hivebase_grant(
        grant: PhysicalDeviceReleasedGrant,
        device: ObjectRef,
        revoke_operation: DeviceGatewayOperationId,
    ) -> Option<Self> {
        if grant.revoke_operation().raw() != revoke_operation.raw() {
            return None;
        }
        Some(Self {
            device,
            physical_device: grant.physical_device(),
            lease: grant.lease(),
            lease_epoch: grant.lease_epoch(),
            resource_revision: grant.resource_revision(),
            revoke_operation,
        })
    }
}

/// One exact Device/physical-lease revoke transaction. It is persisted in the Device slot before
/// the first HiveBase effect and is never shared with another Device owned by the same driver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DeviceRevokeRequest {
    pub(crate) device: ObjectRef,
    pub(crate) physical_device: PhysicalDeviceId,
    pub(crate) lease: DeviceLeaseId,
    pub(crate) lease_epoch: u64,
    pub(crate) resource_revision: u64,
    pub(crate) operation: DeviceGatewayOperationId,
}

/// Device authority 唯一能铸造的 D90 receipt；PM 不能构造或代签。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DriverDeviceReclaimReceipt {
    driver: ObjectRef,
    exit: ExitOperationId,
    device_count: u32,
}

impl DriverDeviceReclaimReceipt {
    pub(crate) const fn driver(self) -> ObjectRef {
        self.driver
    }

    pub(crate) const fn exit(self) -> ExitOperationId {
        self.exit
    }

    pub const fn device_count(self) -> u32 {
        self.device_count
    }
}

#[derive(Clone, Copy)]
struct DeviceRecord {
    binding: DeviceBinding,
    windows: [Option<DeviceWindowClaim>; MAX_DEVICE_WINDOWS],
    references: u32,
    revocation: RevocationStamp,
    /// Highest driver-chosen MMIO mapping key admitted for this Device generation. Keys are
    /// correlation identities, not authority, but strict monotonicity lets bounded Released
    /// tombstones be compacted without allowing an old key to create a new mapping.
    mmio_mapping_floor: u64,
    /// Highest DMA binding key admitted for this Device generation. The floor survives local
    /// abort, terminal detach and bounded attachment-slot reuse, just like the MMIO key floor.
    dma_binding_floor: u64,
    /// Retained only for a boot-reserved object so a crash after local Device publication but
    /// before Process StartCommit can resume against the same sealed table and operation facts.
    boot_reservation: Option<BootDeviceReservation>,
    /// Minimal runtime projection of the machine-approved normal block suffix. This survives
    /// BootDeviceReservation cleanup; it is not a lease and carries no physical device identity.
    block_namespace: Option<DeviceBlockNamespaceObservation>,
    interrupt: DeviceInterruptFacet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DeviceInterruptFacet {
    Unarmed,
    Armed {
        source: WaitSourceId,
        route: Option<(DeviceInterruptRouteId, u64)>,
        pending: Option<DeviceInterruptClaimGrant>,
    },
    /// Terminal has been published and all registrations are detached. Route/pending facts stay
    /// here until HiveBase proves reset+detach and terminal physical-lease release.
    Closing {
        source: WaitSourceId,
        route: Option<(DeviceInterruptRouteId, u64)>,
        pending: Option<DeviceInterruptClaimGrant>,
    },
}

#[derive(Debug)]
pub(crate) struct DeviceInterruptDelivery<const THREADS: usize> {
    pub(crate) device: ObjectRef,
    pub(crate) source: WaitSourceId,
    pub(crate) wakes: WakeBatch<THREADS>,
    pub(crate) already_published: bool,
}

/// Move-only proof that one private-HS interrupt claim can be published into the exact Device
/// and WaitSource pair.  Replay carries an empty readiness preview so both variants share one
/// fail-stop commit tail without adding a second journal or persistent marker.
#[must_use = "an interrupt publication must be committed under the same Device/Wait gate"]
pub(crate) struct PreparedDeviceInterruptPublication<const THREADS: usize> {
    slot: usize,
    device: ObjectRef,
    source: WaitSourceId,
    claim: DeviceInterruptClaimGrant,
    previous_route: Option<(DeviceInterruptRouteId, u64)>,
    already_published: bool,
    readiness: PreparedReadinessBatch<THREADS, 1>,
}

impl<const THREADS: usize> PreparedDeviceInterruptPublication<THREADS> {
    pub(crate) const fn claim(&self) -> DeviceInterruptClaimGrant {
        self.claim
    }

    pub(crate) const fn wait_preview(&self) -> &PreparedReadinessBatch<THREADS, 1> {
        &self.readiness
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct PreparedDeviceInterruptAck {
    device: ObjectRef,
    source: WaitSourceId,
    claim: DeviceInterruptClaimGrant,
}

#[derive(Clone, Copy)]
enum DeviceSlot {
    Vacant {
        next_generation: u32,
    },
    /// Unpublished boot producer object. Its ObjectRef and grant are already sealed into the
    /// BootStaged table snapshot, but no physical device or lease exists yet.
    BootReserved {
        generation: u32,
        reservation: BootDeviceReservation,
    },
    Live {
        generation: u32,
        record: DeviceRecord,
    },
    Revoking {
        generation: u32,
        record: DeviceRecord,
        exit: ExitOperationId,
        revoke_operation: DeviceGatewayOperationId,
        quiesced: Option<PhysicalDeviceQuiescedGrant>,
    },
    Revoked {
        generation: u32,
        record: DeviceRecord,
        exit: ExitOperationId,
        released: DeviceReleasedReceipt,
        receipt_consumed: bool,
    },
    Retired,
}

impl DeviceSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }

    // Boot and ordinary mint share this arena. Every reusable generation must also fit the
    // boot reservation's RawHandle-derived revocation domain, including after ordinary D90.
    const fn after_final_reclaim(generation: u32) -> Self {
        if generation >= RawHandle::GENERATION_MASK as u32 {
            Self::Retired
        } else {
            Self::Vacant {
                next_generation: generation + 1,
            }
        }
    }
}

#[derive(Clone, Copy)]
enum AttachmentSlot {
    Vacant { next_generation: u32 },
    PreparedMmio(DeviceMmioAttachment),
    LiveMmio(DeviceMmioAttachment),
    ReleasedMmio(DeviceMmioAttachment),
    PreparedDma(DeviceDmaAttachment),
    LiveDma(DeviceDmaAttachment),
    Retired,
}

impl AttachmentSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

pub trait DeviceObjectAccess: ObjectAccess {
    fn device_binding(&self, device: ObjectRef) -> Result<DeviceBinding, KernelStatus>;
}

/// D90 与 Device authority 的联合 receipt 消费门。preflight 只读且必须先完成；
/// commit 不可失败，把“lifecycle 已记录 receipt”和“Device object 允许最终复用”放在
/// 同一外层 authority gate。
pub trait DeviceReclaimAccess {
    fn preflight_driver_reclaim(
        &self,
        receipt: DriverDeviceReclaimReceipt,
    ) -> Result<(), KernelStatus>;

    fn commit_driver_reclaim(&mut self, receipt: DriverDeviceReclaimReceipt);
}

/// 独占 activation gate 内的无副作用 Device-slot plan。它不把 slot 变成
/// reservation；调用方必须在持有同一 `DeviceAuthority` mutation gate 时完成
/// HiveBase 往返并立刻 commit，不能跨调度点保存。
#[must_use = "a device mint plan must be committed inside the same activation gate"]
pub(crate) struct DeviceMintPlan {
    slot: usize,
    generation: u32,
    physical_device: PhysicalDeviceId,
}

pub struct DeviceAuthority<const DEVICES: usize, const ATTACHMENTS: usize> {
    devices: [DeviceSlot; DEVICES],
    attachments: [AttachmentSlot; ATTACHMENTS],
}

impl<const DEVICES: usize, const ATTACHMENTS: usize> DeviceAuthority<DEVICES, ATTACHMENTS> {
    pub const fn new() -> Self {
        assert!(DEVICES <= u32::MAX as usize);
        assert!(ATTACHMENTS <= u32::MAX as usize);
        Self {
            devices: [DeviceSlot::fresh(); DEVICES],
            attachments: [AttachmentSlot::fresh(); ATTACHMENTS],
        }
    }

    pub(crate) fn init_in_place(out: &mut MaybeUninit<Self>) {
        assert!(DEVICES <= u32::MAX as usize);
        assert!(ATTACHMENTS <= u32::MAX as usize);
        let this = out.as_mut_ptr();
        // SAFETY: every fixed-capacity slot is initialized exactly once before publication.
        unsafe {
            let devices = core::ptr::addr_of_mut!((*this).devices).cast::<DeviceSlot>();
            let attachments = core::ptr::addr_of_mut!((*this).attachments).cast::<AttachmentSlot>();
            for index in 0..DEVICES {
                devices.add(index).write(DeviceSlot::fresh());
            }
            for index in 0..ATTACHMENTS {
                attachments.add(index).write(AttachmentSlot::fresh());
            }
        }
    }

    /// Reserve the final Device ObjectRef before source closure without selecting or leasing a
    /// physical device. The returned grant uses this exact object generation as its revocation
    /// domain, so later activation changes only DeviceAuthority state, never the sealed table.
    pub(crate) fn reserve_boot_device(
        &mut self,
        spec: BootDeviceReservationSpec,
    ) -> Result<ReservedBootDevice, KernelStatus> {
        if !spec.is_well_formed()
            || self.devices.iter().any(|slot| {
                matches!(slot,
                    DeviceSlot::BootReserved { reservation, .. }
                        if reservation.spec.boot_generation == spec.boot_generation
                            && reservation.spec.platform_resource_digest
                                == spec.platform_resource_digest)
            })
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let slot = self
            .devices
            .iter()
            .position(|slot| matches!(slot, DeviceSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let generation = match self.devices[slot] {
            DeviceSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!(),
        };
        let device = ObjectRef::new(HandleType::Device, slot as u32, generation)
            .ok_or(KernelStatus::ResourceExhausted)?;
        let raw = RawHandle::new(device.slot, device.generation, device.kind)
            .ok_or(KernelStatus::ResourceExhausted)?;
        let revocation = RevocationStamp::new(raw.raw(), 1);
        self.devices[slot] = DeviceSlot::BootReserved {
            generation,
            reservation: BootDeviceReservation {
                spec,
                initial_handle_table: None,
                activation_attempt: None,
                revocation,
            },
        };
        Ok(ReservedBootDevice {
            device,
            grant: GrantCeiling::new(spec.grant_bounds, revocation),
        })
    }

    /// Persist the kernel-minted operation before the first mutating gateway call. Same-value
    /// retry is idempotent; a different operation cannot replace an unresolved attempt.
    pub(crate) fn bind_boot_activation_attempt(
        &mut self,
        device: ObjectRef,
        operation: DeviceGatewayOperationId,
        resolution: PhysicalDeviceResolution,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(device)?;
        match &mut self.devices[slot] {
            DeviceSlot::BootReserved { reservation, .. } => {
                let spec = reservation.spec;
                if reservation.initial_handle_table.is_none()
                    || resolution.resource_digest() != spec.platform_resource_digest
                    || resolution.class() != spec.device_class
                    || resolution.isolation() != spec.isolation
                    || resolution.interface_revision() != spec.interface_revision
                {
                    return Err(KernelStatus::StalePermit);
                }
                let attempt = BootDeviceActivationAttempt {
                    operation,
                    resolution,
                };
                match reservation.activation_attempt {
                    None => reservation.activation_attempt = Some(attempt),
                    Some(found) if found == attempt => {}
                    Some(_) => return Err(KernelStatus::StalePermit),
                }
                Ok(())
            }
            DeviceSlot::Live { .. } => Err(KernelStatus::AlreadyCompleted),
            DeviceSlot::Revoking { .. } | DeviceSlot::Revoked { .. } => {
                Err(KernelStatus::ProviderDead)
            }
            DeviceSlot::Vacant { .. } | DeviceSlot::Retired => unreachable!(),
        }
    }

    /// Clear an attempt only after the gateway composite proved that no live lease remains for
    /// this exact operation. Ambiguous/ProviderDead outcomes must never call this method.
    pub(crate) fn clear_aborted_boot_activation_operation(
        &mut self,
        device: ObjectRef,
        operation: DeviceGatewayOperationId,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(device)?;
        match &mut self.devices[slot] {
            DeviceSlot::BootReserved { reservation, .. }
                if reservation
                    .activation_attempt
                    .is_some_and(|attempt| attempt.operation == operation) =>
            {
                reservation.activation_attempt = None;
                Ok(())
            }
            DeviceSlot::BootReserved { .. } => Err(KernelStatus::StalePermit),
            DeviceSlot::Live { .. } => Err(KernelStatus::AlreadyCompleted),
            DeviceSlot::Revoking { .. } | DeviceSlot::Revoked { .. } => {
                Err(KernelStatus::ProviderDead)
            }
            DeviceSlot::Vacant { .. } | DeviceSlot::Retired => unreachable!(),
        }
    }

    /// Bind the exact post-staging table identity before it enters a root materialization receipt.
    /// Same-value retry is idempotent; rebinding to a different snapshot fails closed.
    pub(crate) fn bind_boot_initial_handle_table(
        &mut self,
        device: ObjectRef,
        initial_handle_table: HandleTableSnapshotId,
    ) -> Result<(), KernelStatus> {
        if initial_handle_table.bytes() == [0; 32] {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let slot = self.locate(device)?;
        match &mut self.devices[slot] {
            DeviceSlot::BootReserved { reservation, .. } => {
                match reservation.initial_handle_table {
                    None => reservation.initial_handle_table = Some(initial_handle_table),
                    Some(found) if found == initial_handle_table => {}
                    Some(_) => return Err(KernelStatus::StalePermit),
                }
                Ok(())
            }
            DeviceSlot::Live { .. } => Err(KernelStatus::AlreadyCompleted),
            DeviceSlot::Revoking { .. } | DeviceSlot::Revoked { .. } => {
                Err(KernelStatus::ProviderDead)
            }
            DeviceSlot::Vacant { .. } | DeviceSlot::Retired => unreachable!(),
        }
    }

    pub(crate) fn boot_reservation_spec(
        &self,
        device: ObjectRef,
    ) -> Result<BootDeviceReservationSpec, KernelStatus> {
        let slot = self.locate(device)?;
        match self.devices[slot] {
            DeviceSlot::BootReserved { reservation, .. } => Ok(reservation.spec),
            DeviceSlot::Live { record, .. } => record
                .boot_reservation
                .map(|reservation| reservation.spec)
                .ok_or(KernelStatus::AlreadyCompleted),
            DeviceSlot::Revoking { .. } | DeviceSlot::Revoked { .. } => {
                Err(KernelStatus::ProviderDead)
            }
            DeviceSlot::Vacant { .. } | DeviceSlot::Retired => unreachable!(),
        }
    }

    pub(crate) fn boot_activation_attempt(
        &self,
        device: ObjectRef,
    ) -> Result<Option<(DeviceGatewayOperationId, PhysicalDeviceResolution)>, KernelStatus> {
        let slot = self.locate(device)?;
        match self.devices[slot] {
            DeviceSlot::BootReserved { reservation, .. } => Ok(reservation
                .activation_attempt
                .map(|attempt| (attempt.operation, attempt.resolution))),
            DeviceSlot::Live { .. } => Err(KernelStatus::AlreadyCompleted),
            DeviceSlot::Revoking { .. } | DeviceSlot::Revoked { .. } => {
                Err(KernelStatus::ProviderDead)
            }
            DeviceSlot::Vacant { .. } | DeviceSlot::Retired => unreachable!(),
        }
    }

    pub(crate) fn preflight_unpublished_return(
        &self,
        device: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(device)?;
        match self.devices[slot] {
            DeviceSlot::BootReserved { reservation, .. }
                if reservation.activation_attempt.is_none() =>
            {
                Ok(())
            }
            DeviceSlot::BootReserved { .. }
            | DeviceSlot::Live { .. }
            | DeviceSlot::Revoking { .. }
            | DeviceSlot::Revoked { .. } => Err(KernelStatus::WrongState),
            DeviceSlot::Vacant { .. } | DeviceSlot::Retired => unreachable!(),
        }
    }

    /// Preflight the read-only Frozen-inventory resolution against every fact retained by the
    /// reservation. The physical id remains HiveBase-selected and cannot be supplied by disk.
    pub(crate) fn preflight_boot_activation(
        &self,
        device: ObjectRef,
    ) -> Result<PreparedBootDeviceActivation, KernelStatus> {
        let slot = self.locate(device)?;
        let (generation, reservation) = match self.devices[slot] {
            DeviceSlot::BootReserved {
                generation,
                reservation,
            } => (generation, reservation),
            DeviceSlot::Live { .. } => return Err(KernelStatus::AlreadyCompleted),
            DeviceSlot::Revoking { .. } | DeviceSlot::Revoked { .. } => {
                return Err(KernelStatus::ProviderDead)
            }
            DeviceSlot::Vacant { .. } | DeviceSlot::Retired => unreachable!(),
        };
        let Some(attempt) = reservation.activation_attempt else {
            return Err(KernelStatus::StalePermit);
        };
        let resolution = attempt.resolution;
        if reservation.initial_handle_table.is_none()
            || self.devices.iter().any(|slot| {
                matches!(slot,
                    DeviceSlot::Live { record, .. }
                    | DeviceSlot::Revoking { record, .. }
                    | DeviceSlot::Revoked { record, .. }
                        if record.binding.physical_device == resolution.physical_device())
            })
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(PreparedBootDeviceActivation {
            slot,
            generation,
            reservation,
            resolution,
        })
    }

    /// Infallible local half after an exact HiveBase lease grant has been obtained. The same
    /// Device ObjectRef becomes Live; the HandleTable and its source-closure snapshot do not move.
    pub(crate) fn commit_boot_activation(
        &mut self,
        prepared: PreparedBootDeviceActivation,
        receipt: DeviceLeaseReceipt,
    ) -> ObjectRef {
        let spec = prepared.reservation.spec;
        assert!(matches!(
            self.devices[prepared.slot],
            DeviceSlot::BootReserved { generation, reservation }
                if generation == prepared.generation && reservation == prepared.reservation
        ));
        assert_eq!(
            receipt.physical_device,
            prepared.resolution.physical_device()
        );
        assert_eq!(
            receipt.resource_revision,
            prepared.resolution.resource_revision()
        );
        assert_eq!(receipt.class, spec.device_class);
        assert_eq!(receipt.isolation, spec.isolation);
        assert_eq!(receipt.driver, spec.driver);
        assert_eq!(receipt.driver_lifecycle_epoch, spec.driver_lifecycle_epoch);
        assert_eq!(receipt.workspace, spec.workspace);
        assert_eq!(receipt.address_space, spec.address_space);
        assert_eq!(receipt.interface_revision, spec.interface_revision);
        assert_eq!(receipt.revocation, prepared.reservation.revocation);
        assert!(validate_window_claims(&receipt.windows).is_ok());
        self.devices[prepared.slot] = DeviceSlot::Live {
            generation: prepared.generation,
            record: DeviceRecord {
                binding: DeviceBinding::from_receipt(receipt),
                windows: receipt.windows,
                references: 1,
                revocation: prepared.reservation.revocation,
                mmio_mapping_floor: 0,
                dma_binding_floor: 0,
                boot_reservation: Some(prepared.reservation),
                block_namespace: DeviceBlockNamespaceObservation::new(
                    spec.normal_block_start_lba,
                    spec.logical_block_bytes,
                ),
                interrupt: DeviceInterruptFacet::Unarmed,
            },
        };
        ObjectRef::new(
            HandleType::Device,
            prepared.slot as u32,
            prepared.generation,
        )
        .expect("reserved Device generation remains representable")
    }

    /// Final local acknowledgement inside the same infallible BootServiceSet StartCommit that
    /// publishes the driver Process. Before this point the live lease is recoverable but its table
    /// reference cannot be released or retained; afterwards it is an ordinary driver-local Device
    /// governed by D90 reclaim.
    pub(crate) fn commit_boot_process_publication(
        &mut self,
        device: ObjectRef,
        fact: StartFact,
        initial_handle_table: HandleTableSnapshotId,
    ) {
        let slot = self
            .locate(device)
            .expect("boot Device StartCommit retains the exact object");
        match &mut self.devices[slot] {
            DeviceSlot::Live { record, .. } => {
                let reservation = record
                    .boot_reservation
                    .expect("only a boot-origin Device can join boot Process publication");
                assert_eq!(reservation.spec.driver, fact.process);
                assert_eq!(
                    reservation.spec.driver_lifecycle_epoch,
                    fact.lifecycle_epoch
                );
                assert_eq!(reservation.spec.workspace, fact.context.workspace.workspace);
                assert_eq!(reservation.spec.address_space, fact.address_space);
                assert_eq!(reservation.initial_handle_table, Some(initial_handle_table));
                record.boot_reservation = None;
            }
            _ => unreachable!("boot Device activation must be Live before Process publication"),
        }
    }

    pub(crate) fn boot_publication_pending(&self, device: ObjectRef) -> Result<bool, KernelStatus> {
        let slot = self.locate(device)?;
        match self.devices[slot] {
            DeviceSlot::BootReserved { .. } => Ok(false),
            DeviceSlot::Live { record, .. } => Ok(record.boot_reservation.is_some()),
            DeviceSlot::Revoking { .. } | DeviceSlot::Revoked { .. } => {
                Err(KernelStatus::ProviderDead)
            }
            DeviceSlot::Vacant { .. } | DeviceSlot::Retired => unreachable!(),
        }
    }

    /// Close every local identity assertion before the first physical lease mutation. This makes
    /// the later publication acknowledgement infallible even if a corrupted table tried to pair
    /// a valid reserved Device with a different BootRoot admission plan.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn preflight_boot_process_publication(
        &self,
        device: ObjectRef,
        boot_generation: BootGenerationId,
        root_index: u32,
        root_role: RootRoleId,
        driver: ObjectRef,
        driver_lifecycle_epoch: LifecycleEpoch,
        workspace: WorkspaceId,
        address_space: AddressSpaceId,
        initial_handle_table: HandleTableSnapshotId,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(device)?;
        let reservation = match self.devices[slot] {
            DeviceSlot::BootReserved { reservation, .. } => reservation,
            DeviceSlot::Live { record, .. } => record
                .boot_reservation
                .ok_or(KernelStatus::AlreadyCompleted)?,
            DeviceSlot::Revoking { .. } | DeviceSlot::Revoked { .. } => {
                return Err(KernelStatus::ProviderDead)
            }
            DeviceSlot::Vacant { .. } | DeviceSlot::Retired => unreachable!(),
        };
        if reservation.spec.boot_generation != boot_generation
            || reservation.spec.root_index != root_index
            || reservation.spec.root_role != root_role
            || reservation.spec.driver != driver
            || reservation.spec.driver_lifecycle_epoch != driver_lifecycle_epoch
            || reservation.spec.workspace != workspace
            || reservation.spec.address_space != address_space
            || reservation.initial_handle_table != Some(initial_handle_table)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    pub fn mint(&mut self, receipt: DeviceLeaseReceipt) -> Result<ObjectRef, KernelStatus> {
        validate_window_claims(&receipt.windows)?;
        let plan = self.prepare_mint(receipt.physical_device)?;
        if self.devices.iter().any(|slot| {
            matches!(slot,
                DeviceSlot::Live { record, .. }
                | DeviceSlot::Revoking { record, .. }
                | DeviceSlot::Revoked { record, .. }
                    if record.binding.lease == receipt.lease)
        }) {
            return Err(KernelStatus::AlreadyCompleted);
        }
        Ok(self.commit_prepared_mint(plan, receipt))
    }

    /// 在任何 HiveBase lease mutation 前固定一个可用本地 object slot，并拒绝
    /// 已有同 physical resource 的 Live/Revoking/Revoked binding。
    pub(crate) fn prepare_mint(
        &self,
        physical_device: PhysicalDeviceId,
    ) -> Result<DeviceMintPlan, KernelStatus> {
        if self.devices.iter().any(|slot| {
            matches!(slot,
                DeviceSlot::Live { record, .. }
                | DeviceSlot::Revoking { record, .. }
                | DeviceSlot::Revoked { record, .. }
                    if record.binding.physical_device == physical_device)
        }) {
            return Err(KernelStatus::AlreadyCompleted);
        }
        let slot = self
            .devices
            .iter()
            .position(|slot| matches!(slot, DeviceSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let generation = match self.devices[slot] {
            DeviceSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!(),
        };
        Ok(DeviceMintPlan {
            slot,
            generation,
            physical_device,
        })
    }

    /// [`Self::prepare_mint`] 后的不可失败本地发布半段。受信 gateway 已经保证
    /// grant/receipt 良构；exact slot、generation 与 physical id 在同一 gate 内
    /// 不得漂移。
    pub(crate) fn commit_prepared_mint(
        &mut self,
        plan: DeviceMintPlan,
        receipt: DeviceLeaseReceipt,
    ) -> ObjectRef {
        assert_eq!(receipt.physical_device, plan.physical_device);
        assert!(validate_window_claims(&receipt.windows).is_ok());
        assert!(matches!(
            self.devices[plan.slot],
            DeviceSlot::Vacant { next_generation } if next_generation == plan.generation
        ));
        assert!(!self.devices.iter().any(|slot| {
            matches!(slot,
                DeviceSlot::Live { record, .. }
                | DeviceSlot::Revoking { record, .. }
                | DeviceSlot::Revoked { record, .. }
                    if record.binding.lease == receipt.lease
                        || record.binding.physical_device == receipt.physical_device)
        }));
        self.devices[plan.slot] = DeviceSlot::Live {
            generation: plan.generation,
            record: DeviceRecord {
                binding: DeviceBinding::from_receipt(receipt),
                windows: receipt.windows,
                references: 1,
                revocation: receipt.revocation,
                mmio_mapping_floor: 0,
                dma_binding_floor: 0,
                boot_reservation: None,
                block_namespace: None,
                interrupt: DeviceInterruptFacet::Unarmed,
            },
        };
        ObjectRef::new(HandleType::Device, plan.slot as u32, plan.generation)
            .expect("preflighted Device generation must be representable")
    }

    pub fn binding(&self, device: ObjectRef) -> Result<DeviceBinding, KernelStatus> {
        Ok(self.record(self.locate(device)?)?.binding)
    }

    pub(crate) fn permits_mmio_layout(
        &self, device: ObjectRef, length: u64, writable: bool,
    ) -> Result<(), KernelStatus> {
        let record = self.record(self.locate_live(device)?)?;
        if length == 0 || !record.windows.iter().flatten()
            .any(|window| length <= window.bytes && (!writable || window.writable))
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(())
    }

    /// Return only the runtime machine-policy projection required to translate the normal block
    /// namespace. Boot provenance remains in the generation ledger and is not retained here.
    pub(crate) fn block_namespace(
        &self,
        device: ObjectRef,
    ) -> Result<DeviceBlockNamespaceObservation, KernelStatus> {
        self.record(self.locate(device)?)?
            .block_namespace
            .ok_or(KernelStatus::UnsupportedOperation)
    }

    /// Close local capacity and replay checks before the first HS call. Dropping the proof on a
    /// gateway error has no effect and leaves the exact activation attempt with its existing owner.
    pub(crate) fn preflight_boot_interrupt_wait_source<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
        device: ObjectRef,
    ) -> Result<PreparedBootDeviceWaitSource, KernelStatus> {
        let interrupt = match &self.devices[self.locate(device)?] {
            DeviceSlot::BootReserved { .. } => DeviceInterruptFacet::Unarmed,
            DeviceSlot::Live { record, .. } if record.boot_reservation.is_some() => {
                record.interrupt
            }
            DeviceSlot::Live { .. } => return Err(KernelStatus::AlreadyCompleted),
            DeviceSlot::Revoking { .. } | DeviceSlot::Revoked { .. } => {
                return Err(KernelStatus::ProviderDead);
            }
            DeviceSlot::Vacant { .. } | DeviceSlot::Retired => unreachable!(),
        };
        let source = match interrupt {
            DeviceInterruptFacet::Unarmed => {
                BootDeviceWaitSource::New(waits.preflight_create_source()?)
            }
            DeviceInterruptFacet::Armed {
                source,
                route: None,
                pending: None,
            } => {
                if waits.source_snapshot(source)? != (0, 0) {
                    return Err(KernelStatus::StalePermit);
                }
                waits.preflight_destroy_unregistered_source(source)?;
                BootDeviceWaitSource::Existing(source)
            }
            DeviceInterruptFacet::Armed { .. } | DeviceInterruptFacet::Closing { .. } => {
                return Err(KernelStatus::ProviderDead);
            }
        };
        Ok(PreparedBootDeviceWaitSource { device, source })
    }

    /// Infallible local tail after lease success. Native cannot observe the facet until the same
    /// StartCommit publishes its Process; no interrupt route is opened here.
    pub(crate) fn commit_boot_interrupt_wait_source<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
        prepared: PreparedBootDeviceWaitSource,
    ) -> WaitSourceId {
        let slot = self
            .locate_live(prepared.device)
            .expect("boot activation retains the exact Device generation");
        let DeviceSlot::Live { record, .. } = &mut self.devices[slot] else {
            unreachable!();
        };
        assert!(record.boot_reservation.is_some());
        match prepared.source {
            BootDeviceWaitSource::New(plan) => {
                assert_eq!(record.interrupt, DeviceInterruptFacet::Unarmed);
                let source = waits.commit_create_source(plan);
                record.interrupt = DeviceInterruptFacet::Armed {
                    source,
                    route: None,
                    pending: None,
                };
                source
            }
            BootDeviceWaitSource::Existing(source) => {
                assert_eq!(
                    record.interrupt,
                    DeviceInterruptFacet::Armed {
                        source,
                        route: None,
                        pending: None,
                    }
                );
                assert_eq!(waits.source_snapshot(source), Ok((0, 0)));
                source
            }
        }
    }

    /// Fixture setup for an already-live Device. Production boot uses the joint preflight/commit
    /// above so source capacity cannot fail after acquiring a physical lease.
    #[cfg(test)]
    pub(crate) fn arm_interrupt_wait_source<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
        device: ObjectRef,
    ) -> Result<WaitSourceId, KernelStatus> {
        let slot = self.locate_live(device)?;
        if !matches!(self.record(slot)?.interrupt, DeviceInterruptFacet::Unarmed) {
            return Err(KernelStatus::AlreadyCompleted);
        }
        let source = waits.create_source()?;
        let DeviceSlot::Live { record, .. } = &mut self.devices[slot] else {
            unreachable!("interrupt arm preflight fixed a live Device")
        };
        record.interrupt = DeviceInterruptFacet::Armed {
            source,
            route: None,
            pending: None,
        };
        Ok(source)
    }

    pub(crate) fn commit_new_interrupt_wait_source<
        const THREADS: usize, const SOURCES: usize, const REGISTRATIONS: usize,
    >(&mut self, waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
        device: ObjectRef, prepared: crate::wait::PreparedWaitSource) -> WaitSourceId {
        let slot = self.locate_live(device).expect("same newly minted Device");
        let DeviceSlot::Live { record, .. } = &mut self.devices[slot]
            else { unreachable!("same newly minted Device") };
        assert!(matches!(record.interrupt, DeviceInterruptFacet::Unarmed));
        let source = waits.commit_create_source(prepared);
        record.interrupt = DeviceInterruptFacet::Armed { source, route: None, pending: None };
        source
    }

    /// Typed-object resolver for the Device interrupt WaitSource. Production
    /// `ObjectAuthority::WaitObjectAccess` delegates Device to this method. Native Device
    /// trap/PLIC remain closed.
    pub(crate) fn interrupt_wait_source(
        &self,
        device: ObjectRef,
        granted_rights: Rights,
        interests: u32,
    ) -> Result<WaitSourceId, KernelStatus> {
        if interests == 0 || interests & !DEVICE_READY_MASK != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if interests & DEVICE_READY_INTERRUPT_PENDING != 0
            && !granted_rights.contains(DEVICE_CONTROL)
        {
            return Err(KernelStatus::OperationDenied);
        }
        if interests == DEVICE_READY_TERMINAL && granted_rights == Rights::NONE {
            return Err(KernelStatus::OperationDenied);
        }
        match self.record(self.locate(device)?)?.interrupt {
            DeviceInterruptFacet::Armed { source, .. } => Ok(source),
            DeviceInterruptFacet::Unarmed => Err(KernelStatus::UnsupportedOperation),
            DeviceInterruptFacet::Closing { .. } => Err(KernelStatus::ProviderDead),
        }
    }

    /// Irreversible Device-side prefix of lifecycle revoke. This closes new wait/ack/claim work
    /// before the exact revoke operation may reach HiveBase. A retry after Terminal publication
    /// is read-only and returns no duplicate wake.
    pub(crate) fn begin_interrupt_shutdown<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
        device: ObjectRef,
    ) -> Result<WakeBatch<THREADS>, KernelStatus> {
        let slot = self.locate_active(device)?;
        let interrupt = self.record(slot)?.interrupt;
        match interrupt {
            DeviceInterruptFacet::Unarmed => Ok(WakeBatch::new()),
            DeviceInterruptFacet::Closing { source, .. } => {
                waits.preflight_destroy_terminal_source(source, DEVICE_READY_TERMINAL)?;
                Ok(WakeBatch::new())
            }
            DeviceInterruptFacet::Armed {
                source,
                route,
                pending,
            } => {
                let wakes = waits.publish_terminal_readiness(source, DEVICE_READY_TERMINAL)?;
                let record = match &mut self.devices[slot] {
                    DeviceSlot::Live { record, .. } | DeviceSlot::Revoking { record, .. } => record,
                    _ => unreachable!("active Device remained live or revoking in one gate"),
                };
                record.interrupt = DeviceInterruptFacet::Closing {
                    source,
                    route,
                    pending,
                };
                Ok(wakes)
            }
        }
    }

    pub(crate) fn preflight_interrupt_shutdown<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
        device: ObjectRef,
    ) -> Result<PreparedReadinessBatch<THREADS, 1>, KernelStatus> {
        match self.record(self.locate_active(device)?)?.interrupt {
            DeviceInterruptFacet::Unarmed => waits.preflight_publish_readiness_batch(&[]),
            DeviceInterruptFacet::Armed { source, .. } => {
                waits.preflight_publish_readiness_batch(&[(source, DEVICE_READY_TERMINAL, true)])
            }
            DeviceInterruptFacet::Closing { source, .. } => {
                waits.preflight_destroy_terminal_source(source, DEVICE_READY_TERMINAL)?;
                waits.preflight_publish_readiness_batch(&[])
            }
        }
    }

    /// Preflight the local half that follows HiveBase terminal release. The source generation may
    /// not advance while any registration or nonterminal snapshot remains.
    pub(crate) fn preflight_interrupt_source_destroy<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
        device: ObjectRef,
    ) -> Result<Option<WaitSourceId>, KernelStatus> {
        match self.record(self.locate_active(device)?)?.interrupt {
            DeviceInterruptFacet::Unarmed => Ok(None),
            DeviceInterruptFacet::Armed { .. } => Err(KernelStatus::StalePermit),
            DeviceInterruptFacet::Closing { source, .. } => {
                waits.preflight_destroy_terminal_source(source, DEVICE_READY_TERMINAL)?;
                Ok(Some(source))
            }
        }
    }

    /// Commit after the exact Released grant. All fallible checks were completed before the HS
    /// effect, so a failure here is an internal same-gate invariant violation rather than a
    /// recoverable lifecycle result.
    pub(crate) fn commit_interrupt_source_destroy<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
        device: ObjectRef,
        source: Option<WaitSourceId>,
    ) {
        let slot = self
            .locate_active(device)
            .expect("terminal stop retained the exact active Device");
        match (
            self.record(slot)
                .expect("active Device has a record")
                .interrupt,
            source,
        ) {
            (DeviceInterruptFacet::Unarmed, None) => {}
            (DeviceInterruptFacet::Closing { source: found, .. }, Some(source))
                if found == source =>
            {
                waits
                    .preflight_destroy_terminal_source(source, DEVICE_READY_TERMINAL)
                    .expect("terminal-source preflight remains exact in one gate");
                let wakes = waits
                    .destroy_source(source)
                    .expect("preflighted terminal source destroy cannot fail");
                assert!(wakes.as_slice().is_empty());
                let record = match &mut self.devices[slot] {
                    DeviceSlot::Live { record, .. } | DeviceSlot::Revoking { record, .. } => record,
                    _ => unreachable!("active Device remained live or revoking in one gate"),
                };
                record.interrupt = DeviceInterruptFacet::Unarmed;
            }
            _ => panic!("terminal stop source must match the preflighted Device facet"),
        }
    }

    /// Read-only half of the joint Device/WaitCore publication.  The physical claim sequence
    /// becomes the WaitSource sequence; retries after local publication carry an empty readiness
    /// preview and therefore cannot wake a second time.
    pub(crate) fn preflight_interrupt_publication<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
        claim: DeviceInterruptClaimGrant,
    ) -> Result<PreparedDeviceInterruptPublication<THREADS>, KernelStatus> {
        let slot = self
            .devices
            .iter()
            .position(|slot| {
                matches!(slot,
                    DeviceSlot::Live { record, .. }
                        if record.binding.physical_device == claim.physical_device()
                            && record.binding.lease == claim.lease()
                            && record.binding.lease_epoch == claim.lease_epoch())
            })
            .ok_or(KernelStatus::StalePermit)?;
        let generation = match self.devices[slot] {
            DeviceSlot::Live { generation, .. } => generation,
            _ => unreachable!("claim lookup retained a live Device"),
        };
        let device = ObjectRef::new(HandleType::Device, slot as u32, generation)
            .ok_or(KernelStatus::StaleHandle)?;
        let (source, route, pending) = match self.record(slot)?.interrupt {
            DeviceInterruptFacet::Armed {
                source,
                route,
                pending,
            } => (source, route, pending),
            DeviceInterruptFacet::Unarmed | DeviceInterruptFacet::Closing { .. } => {
                return Err(KernelStatus::StalePermit)
            }
        };
        if route.is_some_and(|found| found != (claim.route(), claim.route_epoch())) {
            return Err(KernelStatus::StalePermit);
        }
        if let Some(found) = pending {
            if found != claim
                || waits.source_snapshot(source)?
                    != (claim.claim_sequence(), DEVICE_READY_INTERRUPT_PENDING)
            {
                return Err(KernelStatus::StalePermit);
            }
            return Ok(PreparedDeviceInterruptPublication {
                slot,
                device,
                source,
                claim,
                previous_route: route,
                already_published: true,
                readiness: waits.preflight_publish_readiness_batch::<1>(&[])?,
            });
        }
        let expected_previous = claim
            .claim_sequence()
            .checked_sub(1)
            .ok_or(KernelStatus::StalePermit)?;
        if waits.source_snapshot(source)? != (expected_previous, 0) {
            return Err(KernelStatus::StalePermit);
        }
        let readiness = waits.preflight_publish_readiness_batch::<1>(&[(
            source,
            DEVICE_READY_INTERRUPT_PENDING,
            false,
        )])?;
        Ok(PreparedDeviceInterruptPublication {
            slot,
            device,
            source,
            claim,
            previous_route: route,
            already_published: false,
            readiness,
        })
    }

    /// Infallible publication half. Every live identity and readiness transition is asserted
    /// before the Device fact is written; Device pending is installed before WaitCore makes the
    /// claim observable to a waiter.
    pub(crate) fn commit_interrupt_publication<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
        prepared: PreparedDeviceInterruptPublication<THREADS>,
    ) -> DeviceInterruptDelivery<THREADS> {
        let record = self
            .record(prepared.slot)
            .expect("prepared interrupt publication retained a Device record");
        let generation = match self.devices[prepared.slot] {
            DeviceSlot::Live { generation, .. } => generation,
            _ => panic!("prepared interrupt publication retained a live Device"),
        };
        assert_eq!(
            ObjectRef::new(HandleType::Device, prepared.slot as u32, generation),
            Some(prepared.device)
        );
        let DeviceInterruptFacet::Armed {
            source,
            route,
            pending,
        } = record.interrupt
        else {
            panic!("prepared interrupt publication retained an armed Device")
        };
        assert_eq!(source, prepared.source);
        assert_eq!(route, prepared.previous_route);
        if prepared.already_published {
            assert_eq!(pending, Some(prepared.claim));
            assert_eq!(
                waits
                    .source_snapshot(prepared.source)
                    .expect("prepared interrupt source remains live"),
                (
                    prepared.claim.claim_sequence(),
                    DEVICE_READY_INTERRUPT_PENDING
                )
            );
            let wakes = waits.commit_publish_readiness_batch(prepared.readiness);
            assert!(wakes.as_slice().is_empty());
            return DeviceInterruptDelivery {
                device: prepared.device,
                source: prepared.source,
                wakes,
                already_published: true,
            };
        }
        assert_eq!(pending, None);
        assert!(route.is_none_or(|found| {
            found == (prepared.claim.route(), prepared.claim.route_epoch())
        }));
        assert_eq!(
            waits
                .source_snapshot(prepared.source)
                .expect("prepared interrupt source remains live"),
            (
                prepared
                    .claim
                    .claim_sequence()
                    .checked_sub(1)
                    .expect("preflight rejected sequence zero"),
                0
            )
        );

        let DeviceSlot::Live { record, .. } = &mut self.devices[prepared.slot] else {
            unreachable!("prepared interrupt publication retained a live Device")
        };
        let DeviceInterruptFacet::Armed { route, pending, .. } = &mut record.interrupt else {
            unreachable!("prepared interrupt publication retained an armed Device")
        };
        if route.is_none() {
            *route = Some((prepared.claim.route(), prepared.claim.route_epoch()));
        }
        *pending = Some(prepared.claim);
        let wakes = waits.commit_publish_readiness_batch(prepared.readiness);
        DeviceInterruptDelivery {
            device: prepared.device,
            source: prepared.source,
            wakes,
            already_published: false,
        }
    }

    pub(crate) fn preflight_interrupt_ack<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
        device: ObjectRef,
        claim: DeviceInterruptClaimGrant,
    ) -> Result<PreparedDeviceInterruptAck, KernelStatus> {
        let record = self.record(self.locate_live(device)?)?;
        if record.binding.physical_device != claim.physical_device()
            || record.binding.lease != claim.lease()
            || record.binding.lease_epoch != claim.lease_epoch()
        {
            return Err(KernelStatus::StalePermit);
        }
        let DeviceInterruptFacet::Armed {
            source,
            route,
            pending,
        } = record.interrupt
        else {
            return Err(KernelStatus::StalePermit);
        };
        if route != Some((claim.route(), claim.route_epoch()))
            || pending != Some(claim)
            || waits.source_snapshot(source)?
                != (claim.claim_sequence(), DEVICE_READY_INTERRUPT_PENDING)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(PreparedDeviceInterruptAck {
            device,
            source,
            claim,
        })
    }

    pub(crate) fn pending_interrupt_claim(
        &self,
        device: ObjectRef,
        sequence: u64,
    ) -> Result<DeviceInterruptClaimGrant, KernelStatus> {
        let record = self.record(self.locate_live(device)?)?;
        match record.interrupt {
            DeviceInterruptFacet::Armed {
                pending: Some(claim),
                ..
            } if claim.claim_sequence() == sequence => Ok(claim),
            DeviceInterruptFacet::Armed { .. } => Err(KernelStatus::StalePermit),
            DeviceInterruptFacet::Unarmed => Err(KernelStatus::UnsupportedOperation),
            DeviceInterruptFacet::Closing { .. } => Err(KernelStatus::ProviderDead),
        }
    }

    pub(crate) fn commit_interrupt_ack<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
        prepared: PreparedDeviceInterruptAck,
    ) {
        let slot = self
            .locate_live(prepared.device)
            .expect("ack preflight retained a live Device");
        let record = self
            .record(slot)
            .expect("ack preflight retained a Device record");
        assert!(matches!(
            record.interrupt,
            DeviceInterruptFacet::Armed {
                pending: Some(found),
                ..
            } if found == prepared.claim
        ));
        assert_eq!(
            waits
                .source_snapshot(prepared.source)
                .expect("ack preflight retained a live WaitSource"),
            (
                prepared.claim.claim_sequence(),
                DEVICE_READY_INTERRUPT_PENDING
            )
        );
        waits
            .consume_readiness_exact(
                prepared.source,
                prepared.claim.claim_sequence(),
                DEVICE_READY_INTERRUPT_PENDING,
            )
            .expect("ack readiness consumption was preflighted");
        let DeviceSlot::Live { record, .. } = &mut self.devices[slot] else {
            unreachable!("ack preflight fixed a live Device")
        };
        let DeviceInterruptFacet::Armed { pending, .. } = &mut record.interrupt else {
            unreachable!("ack preflight fixed an armed interrupt facet")
        };
        assert_eq!(*pending, Some(prepared.claim));
        *pending = None;
    }

    /// Total read-only projection of the M1 interrupt level.  The machine artifact decides how
    /// that fact maps to interrupt-controller or CSR bits.
    pub(crate) fn has_pending_interrupt(&self) -> bool {
        let mut count = 0usize;
        for slot in &self.devices {
            let record = match slot {
                DeviceSlot::Live { record, .. }
                | DeviceSlot::Revoking { record, .. }
                | DeviceSlot::Revoked { record, .. } => record,
                DeviceSlot::Vacant { .. }
                | DeviceSlot::BootReserved { .. }
                | DeviceSlot::Retired => continue,
            };
            if matches!(
                record.interrupt,
                DeviceInterruptFacet::Armed {
                    pending: Some(_),
                    ..
                } | DeviceInterruptFacet::Closing {
                    pending: Some(_),
                    ..
                }
            ) {
                count = count.checked_add(1).expect("bounded Device count");
            }
        }
        assert!(
            count <= 1,
            "M1 admits at most one pending physical interrupt"
        );
        count != 0
    }

    pub fn reference_count(&self, device: ObjectRef) -> Result<u32, KernelStatus> {
        Ok(self.record(self.locate(device)?)?.references)
    }

    pub(crate) fn prepare_mmio(
        &mut self,
        device: ObjectRef,
        caller: SealedCaller,
        request: DeviceMmioRequest,
    ) -> Result<PrepareDeviceMmioOutcome, KernelStatus> {
        let device_slot = self.locate_live(device)?;
        let record = self.record(device_slot)?;
        if caller.process != record.binding.driver
            || caller.workspace.workspace != record.binding.workspace
            || request.address_space != record.binding.address_space
            || request.length == 0
            || request.gva % DEVICE_PAGE_SIZE != 0
            || request.window_offset % DEVICE_PAGE_SIZE != 0
            || request.length % DEVICE_PAGE_SIZE != 0
            || request.gva.checked_add(request.length).is_none()
        {
            return Err(KernelStatus::OperationDenied);
        }
        let claim = record
            .windows
            .iter()
            .flatten()
            .find(|claim| claim.index == request.window_index)
            .copied()
            .ok_or(KernelStatus::OperationDenied)?;
        if request.writable && !claim.writable
            || request
                .window_offset
                .checked_add(request.length)
                .is_none_or(|end| end > claim.bytes)
        {
            return Err(KernelStatus::OperationDenied);
        }
        for slot in &self.attachments {
            match slot {
                AttachmentSlot::PreparedMmio(found)
                    if mmio_attachment_matches_request(*found, device, request) =>
                {
                    return found.mapping_operation.map_or_else(
                        || Err(KernelStatus::StalePermit),
                        |operation| {
                            Ok(PrepareDeviceMmioOutcome::Prepared {
                                attachment: found.id,
                                saved_operation: Some(operation),
                            })
                        },
                    );
                }
                AttachmentSlot::LiveMmio(found)
                    if mmio_attachment_matches_request(*found, device, request) =>
                {
                    return Ok(PrepareDeviceMmioOutcome::AlreadyLive(*found));
                }
                AttachmentSlot::ReleasedMmio(found)
                    if mmio_attachment_matches_request(*found, device, request) =>
                {
                    return Ok(PrepareDeviceMmioOutcome::TerminalReleased);
                }
                AttachmentSlot::PreparedMmio(found) | AttachmentSlot::LiveMmio(found)
                    if found.device == device && found.mapping == request.mapping =>
                {
                    return Err(KernelStatus::StalePermit);
                }
                AttachmentSlot::PreparedMmio(found) | AttachmentSlot::LiveMmio(found)
                    if found.device == device
                        && (found.window_index == request.window_index
                            || (found.address_space == request.address_space
                                && ranges_overlap(
                                    found.gva,
                                    found.length,
                                    request.gva,
                                    request.length,
                                ))) =>
                {
                    return Err(KernelStatus::AlreadyCompleted);
                }
                AttachmentSlot::ReleasedMmio(found)
                    if found.device == device && found.mapping == request.mapping =>
                {
                    return Err(KernelStatus::StalePermit);
                }
                _ => {}
            }
        }
        if request.mapping.raw() <= record.mmio_mapping_floor {
            return Err(KernelStatus::StalePermit);
        }
        let (slot, generation) = self.reserve_attachment()?;
        let id = DeviceAttachmentId::new(slot as u32, generation, DeviceAttachmentKind::Mmio)
            .expect("prepared attachment generation must be non-zero");
        self.attachments[slot] = AttachmentSlot::PreparedMmio(DeviceMmioAttachment {
            id,
            device,
            lease_epoch: record.binding.lease_epoch,
            address_space: request.address_space,
            mapping: request.mapping,
            layout_reservation: request.layout_reservation,
            window_index: request.window_index,
            window_offset: request.window_offset,
            gva: request.gva,
            length: request.length,
            writable: request.writable,
            aperture: None,
            mapping_operation: None,
            unmap_operation: None,
        });
        let DeviceSlot::Live { record, .. } = &mut self.devices[device_slot] else {
            unreachable!("located live Device must remain live in the same mutation gate")
        };
        record.mmio_mapping_floor = request.mapping.raw();
        Ok(PrepareDeviceMmioOutcome::Prepared {
            attachment: id,
            saved_operation: None,
        })
    }

    pub(crate) fn mmio_mapping_state(
        &self,
        device: ObjectRef,
        mapping: DeviceMappingId,
    ) -> Result<DeviceMmioMappingState, KernelStatus> {
        let slot = self.locate(device)?;
        let record = self.record(slot)?;
        for attachment in &self.attachments {
            match attachment {
                AttachmentSlot::LiveMmio(found)
                    if found.device == device && found.mapping == mapping =>
                {
                    return Ok(DeviceMmioMappingState::Live(found.id));
                }
                AttachmentSlot::ReleasedMmio(found)
                    if found.device == device && found.mapping == mapping =>
                {
                    return Ok(DeviceMmioMappingState::Released);
                }
                AttachmentSlot::PreparedMmio(found)
                    if found.device == device && found.mapping == mapping =>
                {
                    return Err(KernelStatus::StalePermit);
                }
                _ => {}
            }
        }
        if mapping.raw() <= record.mmio_mapping_floor {
            Err(KernelStatus::StalePermit)
        } else {
            Err(KernelStatus::InvalidHandle)
        }
    }

    /// Persist the exact mapping operation before the first cross-layer effect. A retry may only
    /// present the same operation; the attachment remains unpublished until the aperture grant and
    /// VS mapping have both committed.
    pub(crate) fn bind_prepared_mmio_operation(
        &mut self,
        id: DeviceAttachmentId,
        operation: DeviceGatewayOperationId,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_attachment(id)?;
        let mut attachment = match self.attachments[slot] {
            AttachmentSlot::PreparedMmio(value) => value,
            AttachmentSlot::LiveMmio(_) | AttachmentSlot::ReleasedMmio(_) => {
                return Err(KernelStatus::AlreadyCompleted)
            }
            AttachmentSlot::PreparedDma(_) | AttachmentSlot::LiveDma(_) => {
                return Err(KernelStatus::WrongHandleType)
            }
            AttachmentSlot::Vacant { .. } | AttachmentSlot::Retired => unreachable!(),
        };
        match attachment.mapping_operation {
            None if attachment.aperture.is_none() && attachment.unmap_operation.is_none() => {
                attachment.mapping_operation = Some(operation);
                self.attachments[slot] = AttachmentSlot::PreparedMmio(attachment);
                Ok(())
            }
            Some(found) if found == operation => Ok(()),
            _ => Err(KernelStatus::StalePermit),
        }
    }

    /// HS G-stage commit 后、VS PTE 发布前，把 exact aperture fact 绑定到仍为
    /// Prepared 的 MMIO attachment。grant 的 workspace/lease/epoch/长度/属性
    /// 必须与 DeviceHandle 和原请求完全一致；host-physical address 从不进入本记录。
    pub(crate) fn bind_prepared_mmio_aperture(
        &mut self,
        id: DeviceAttachmentId,
        grant: DeviceMmioApertureGrant,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_attachment(id)?;
        let mut attachment = match self.attachments[slot] {
            AttachmentSlot::PreparedMmio(value) => value,
            AttachmentSlot::LiveMmio(_) | AttachmentSlot::ReleasedMmio(_) => {
                return Err(KernelStatus::AlreadyCompleted)
            }
            AttachmentSlot::PreparedDma(_) | AttachmentSlot::LiveDma(_) => {
                return Err(KernelStatus::WrongHandleType)
            }
            AttachmentSlot::Vacant { .. } | AttachmentSlot::Retired => unreachable!(),
        };
        let binding = self.record(self.locate_live(attachment.device)?)?.binding;
        let bytes = (grant.page_count() as u64)
            .checked_mul(DEVICE_PAGE_SIZE)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if grant.lease() != binding.lease
            || grant.lease_epoch() != binding.lease_epoch
            || grant.workspace() != binding.hivebase_workspace
            || bytes != attachment.length
            || grant.writable() != attachment.writable
            || self.attachments.iter().any(|found| match found {
                AttachmentSlot::PreparedMmio(found) | AttachmentSlot::LiveMmio(found) => {
                    found.id != id && found.aperture == Some(grant.aperture())
                }
                _ => false,
            })
        {
            return Err(KernelStatus::StalePermit);
        }
        match (attachment.aperture, attachment.mapping_operation) {
            (None, Some(operation)) if operation == grant.operation() => {
                attachment.aperture = Some(grant.aperture());
                self.attachments[slot] = AttachmentSlot::PreparedMmio(attachment);
                Ok(())
            }
            (Some(aperture), Some(operation))
                if aperture == grant.aperture() && operation == grant.operation() =>
            {
                Ok(())
            }
            _ => Err(KernelStatus::StalePermit),
        }
    }

    /// Persist the exact device-domain mapping operation before the first HS call. It remains the
    /// sole recovery identity until either a trusted terminal abort or local publication.
    pub(crate) fn bind_prepared_dma_operation(
        &mut self,
        id: DeviceAttachmentId,
        operation: DeviceGatewayOperationId,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_attachment(id)?;
        let mut attachment = match self.attachments[slot] {
            AttachmentSlot::PreparedDma(value) => value,
            AttachmentSlot::LiveDma(_) => return Err(KernelStatus::AlreadyCompleted),
            AttachmentSlot::PreparedMmio(_)
            | AttachmentSlot::LiveMmio(_)
            | AttachmentSlot::ReleasedMmio(_) => return Err(KernelStatus::WrongHandleType),
            AttachmentSlot::Vacant { .. } | AttachmentSlot::Retired => unreachable!(),
        };
        match attachment.mapping_operation {
            None if attachment.dma_binding.is_none()
                && attachment.device_address.is_none()
                && attachment.unmap_operation.is_none() =>
            {
                attachment.mapping_operation = Some(operation);
                self.attachments[slot] = AttachmentSlot::PreparedDma(attachment);
                Ok(())
            }
            Some(found) if found == operation => Ok(()),
            _ => Err(KernelStatus::StalePermit),
        }
    }

    /// Bind one authenticated HS grant to the exact unpublished local journal. The device-visible
    /// address is descriptor data scoped to this binding, never an address-space authority.
    pub(crate) fn bind_prepared_dma_grant(
        &mut self,
        id: DeviceAttachmentId,
        grant: DmaDeviceBindingGrant,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_attachment(id)?;
        let mut attachment = match self.attachments[slot] {
            AttachmentSlot::PreparedDma(value) => value,
            AttachmentSlot::LiveDma(_) => return Err(KernelStatus::AlreadyCompleted),
            AttachmentSlot::PreparedMmio(_)
            | AttachmentSlot::LiveMmio(_)
            | AttachmentSlot::ReleasedMmio(_) => return Err(KernelStatus::WrongHandleType),
            AttachmentSlot::Vacant { .. } | AttachmentSlot::Retired => unreachable!(),
        };
        let binding = self.record(self.locate_live(attachment.device)?)?.binding;
        if grant.lease() != binding.lease
            || grant.lease_epoch() != binding.lease_epoch
            || grant.workspace() != binding.hivebase_workspace
            || grant.backing() != attachment.backing
            || grant.backing_offset() != attachment.backing_offset
            || grant.length() != attachment.length
            || grant.direction() != attachment.direction
            || self.attachments.iter().any(|found| match found {
                AttachmentSlot::PreparedDma(found) | AttachmentSlot::LiveDma(found) => {
                    found.id != id && found.dma_binding == Some(grant.binding())
                }
                _ => false,
            })
        {
            return Err(KernelStatus::StalePermit);
        }
        match (
            attachment.dma_binding,
            attachment.device_address,
            attachment.mapping_operation,
        ) {
            (None, None, Some(operation)) if operation == grant.mapping_operation() => {
                attachment.dma_binding = Some(grant.binding());
                attachment.device_address = Some(grant.device_address());
                self.attachments[slot] = AttachmentSlot::PreparedDma(attachment);
                Ok(())
            }
            (Some(found), Some(address), Some(operation))
                if found == grant.binding()
                    && address == grant.device_address()
                    && operation == grant.mapping_operation() =>
            {
                Ok(())
            }
            _ => Err(KernelStatus::StalePermit),
        }
    }

    fn validate_dma_use_context(
        &self,
        device: ObjectRef,
        caller: SealedCaller,
        prepared: &PreparedDmaPinUse,
    ) -> Result<(DeviceBinding, u64), KernelStatus> {
        let device_slot = self.locate_live(device)?;
        let record = self.record(device_slot)?;
        let receipt = prepared.receipt;
        let use_claim = prepared.use_claim;
        if caller.process != record.binding.driver
            || caller.workspace.workspace != record.binding.workspace
            || use_claim.device != device
            || receipt.custodian != record.binding.driver
            || receipt.workspace != record.binding.workspace
            || use_claim.binding_key == 0
            || use_claim.length == 0
            || use_claim.object_offset % DEVICE_PAGE_SIZE != 0
            || use_claim.length % DEVICE_PAGE_SIZE != 0
            || !receipt.allowed_direction.allows(use_claim.direction)
            || use_claim
                .object_offset
                .checked_add(use_claim.length)
                .is_none_or(|end| {
                    receipt
                        .object_offset
                        .checked_add(receipt.length)
                        .is_none_or(|receipt_end| end > receipt_end)
                })
        {
            return Err(KernelStatus::OperationDenied);
        }
        if record.binding.isolation == DmaIsolation::NoIommuBounce
            && receipt.kind != PinnedDmaKind::DriverPrivateBounce
        {
            return Err(KernelStatus::OperationDenied);
        }
        let backing_offset = use_claim
            .object_offset
            .checked_sub(receipt.object_offset)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        Ok((record.binding, backing_offset))
    }

    pub(crate) fn preflight_dma_binding_recovery(
        &self,
        device: ObjectRef,
        caller: SealedCaller,
        prepared: &PreparedDmaPinUse,
    ) -> Result<(DeviceBinding, u64, DeviceGatewayOperationId), KernelStatus> {
        let (binding, backing_offset) = self.validate_dma_use_context(device, caller, prepared)?;
        let mut found = None;
        for slot in &self.attachments {
            match slot {
                AttachmentSlot::PreparedDma(attachment)
                    if dma_attachment_matches_prepared_use(
                        *attachment,
                        binding,
                        device,
                        prepared,
                        backing_offset,
                    ) && attachment.dma_binding.is_none()
                        && attachment.device_address.is_none()
                        && attachment.mapping_operation.is_some()
                        && attachment.quiesce_sequence.is_none()
                        && attachment.unmap_operation.is_none() =>
                {
                    if found
                        .replace((
                            attachment.id,
                            attachment
                                .mapping_operation
                                .expect("recovery shape requires a mapping operation"),
                        ))
                        .is_some()
                    {
                        return Err(KernelStatus::ProviderDead);
                    }
                }
                AttachmentSlot::PreparedDma(attachment) | AttachmentSlot::LiveDma(attachment)
                    if attachment.pin == prepared.pin =>
                {
                    return Err(KernelStatus::StalePermit);
                }
                _ => {}
            }
        }
        let (_, operation) = found.ok_or(KernelStatus::StalePermit)?;
        Ok((binding, backing_offset, operation))
    }

    pub(crate) fn prepare_dma(
        &mut self,
        device: ObjectRef,
        caller: SealedCaller,
        prepared: &PreparedDmaPinUse,
    ) -> Result<(DeviceAttachmentId, Option<DeviceGatewayOperationId>), KernelStatus> {
        let (binding, backing_offset) = self.validate_dma_use_context(device, caller, prepared)?;
        let receipt = prepared.receipt;
        let use_claim = prepared.use_claim;
        for slot in &self.attachments {
            match slot {
                AttachmentSlot::PreparedDma(found)
                    if dma_attachment_matches_prepared_use(
                        *found,
                        binding,
                        device,
                        prepared,
                        backing_offset,
                    ) =>
                {
                    return Ok((found.id, found.mapping_operation));
                }
                AttachmentSlot::PreparedDma(found) | AttachmentSlot::LiveDma(found)
                    if found.device == device && found.binding_key == use_claim.binding_key =>
                {
                    return Err(KernelStatus::StalePermit);
                }
                AttachmentSlot::PreparedDma(found) | AttachmentSlot::LiveDma(found)
                    if found.pin == prepared.pin =>
                {
                    return Err(KernelStatus::AlreadyCompleted);
                }
                _ => {}
            }
        }
        let device_slot = self.locate_live(device)?;
        if use_claim.binding_key <= self.record(device_slot)?.dma_binding_floor {
            return Err(KernelStatus::StalePermit);
        }
        let (slot, generation) = self.reserve_attachment()?;
        let id = DeviceAttachmentId::new(slot as u32, generation, DeviceAttachmentKind::Dma)
            .expect("prepared attachment generation must be non-zero");
        self.attachments[slot] = AttachmentSlot::PreparedDma(DeviceDmaAttachment {
            id,
            device,
            lease_epoch: binding.lease_epoch,
            pin: prepared.pin,
            binding_key: use_claim.binding_key,
            object: receipt.object,
            security_scope: receipt.security_scope,
            object_offset: use_claim.object_offset,
            length: use_claim.length,
            direction: use_claim.direction,
            kind: receipt.kind,
            backing: prepared.backing,
            backing_offset,
            dma_binding: None,
            device_address: None,
            mapping_operation: None,
            quiesce_sequence: None,
            unmap_operation: None,
        });
        let DeviceSlot::Live { record, .. } = &mut self.devices[device_slot] else {
            unreachable!("located live Device must remain live in the same mutation gate")
        };
        record.dma_binding_floor = use_claim.binding_key;
        Ok((id, None))
    }

    pub fn commit_attachment(
        &mut self,
        id: DeviceAttachmentId,
        receipt: DeviceAttachmentCommitReceipt,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_attachment(id)?;
        let attachment = match self.attachments[slot] {
            AttachmentSlot::PreparedMmio(value)
                if value.aperture.is_some()
                    && value.mapping_operation.is_some()
                    && value.unmap_operation.is_none() =>
            {
                EitherAttachment::Mmio(value)
            }
            AttachmentSlot::PreparedMmio(_) => return Err(KernelStatus::StalePermit),
            AttachmentSlot::PreparedDma(value)
                if value.dma_binding.is_some()
                    && value.device_address.is_some()
                    && value.mapping_operation.is_some()
                    && value.quiesce_sequence.is_none()
                    && value.unmap_operation.is_none() =>
            {
                EitherAttachment::Dma(value)
            }
            AttachmentSlot::PreparedDma(_) => return Err(KernelStatus::StalePermit),
            AttachmentSlot::LiveMmio(_)
            | AttachmentSlot::ReleasedMmio(_)
            | AttachmentSlot::LiveDma(_) => return Err(KernelStatus::AlreadyCompleted),
            AttachmentSlot::Vacant { .. } | AttachmentSlot::Retired => unreachable!(),
        };
        let device = attachment.device();
        let record = self.record(self.locate_live(device)?)?;
        if receipt.attachment != id
            || receipt.device != device
            || receipt.lease != record.binding.lease
            || receipt.lease_epoch != record.binding.lease_epoch
        {
            return Err(KernelStatus::StalePermit);
        }
        self.attachments[slot] = match attachment {
            EitherAttachment::Mmio(value) => AttachmentSlot::LiveMmio(value),
            EitherAttachment::Dma(value) => AttachmentSlot::LiveDma(value),
        };
        Ok(())
    }

    pub fn abort_attachment(&mut self, id: DeviceAttachmentId) -> Result<(), KernelStatus> {
        let slot = self.locate_attachment(id)?;
        match self.attachments[slot] {
            AttachmentSlot::PreparedMmio(value)
                if value.mapping_operation.is_none()
                    && value.aperture.is_none()
                    && value.unmap_operation.is_none() =>
            {
                self.vacate_attachment(slot, id.generation);
                Ok(())
            }
            AttachmentSlot::PreparedMmio(_) => Err(KernelStatus::StalePermit),
            AttachmentSlot::PreparedDma(value)
                if value.dma_binding.is_none()
                    && value.device_address.is_none()
                    && value.mapping_operation.is_none()
                    && value.quiesce_sequence.is_none()
                    && value.unmap_operation.is_none() =>
            {
                self.vacate_attachment(slot, id.generation);
                Ok(())
            }
            AttachmentSlot::PreparedDma(_) => Err(KernelStatus::StalePermit),
            AttachmentSlot::LiveMmio(_)
            | AttachmentSlot::ReleasedMmio(_)
            | AttachmentSlot::LiveDma(_) => Err(KernelStatus::AlreadyCompleted),
            AttachmentSlot::Vacant { .. } | AttachmentSlot::Retired => unreachable!(),
        }
    }

    /// Consume a trusted terminal HS abort for an unpublished MMIO attempt. A generic local abort
    /// cannot erase an operation once it may have crossed the gateway boundary.
    pub(crate) fn abort_prepared_mmio_terminal(
        &mut self,
        id: DeviceAttachmentId,
        operation: DeviceGatewayOperationId,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_attachment(id)?;
        match self.attachments[slot] {
            AttachmentSlot::PreparedMmio(value)
                if value.mapping_operation == Some(operation)
                    && value.aperture.is_none()
                    && value.unmap_operation.is_none() =>
            {
                self.vacate_attachment(slot, id.generation);
                Ok(())
            }
            AttachmentSlot::PreparedMmio(_) => Err(KernelStatus::StalePermit),
            AttachmentSlot::LiveMmio(_) | AttachmentSlot::ReleasedMmio(_) => {
                Err(KernelStatus::AlreadyCompleted)
            }
            AttachmentSlot::PreparedDma(_) | AttachmentSlot::LiveDma(_) => {
                Err(KernelStatus::WrongHandleType)
            }
            AttachmentSlot::Vacant { .. } | AttachmentSlot::Retired => unreachable!(),
        }
    }

    /// Consume only a trusted exact HS terminal abort. An uncertain or malformed result must keep
    /// this journal and its paired prepared pin-use intact for reconciliation.
    pub(crate) fn abort_prepared_dma_terminal(
        &mut self,
        id: DeviceAttachmentId,
        operation: DeviceGatewayOperationId,
    ) -> Result<(), KernelStatus> {
        self.preflight_prepared_dma_terminal(id, operation)?;
        let slot = self.locate_attachment(id)?;
        self.vacate_attachment(slot, id.generation);
        Ok(())
    }

    pub(crate) fn preflight_prepared_dma_terminal(
        &self,
        id: DeviceAttachmentId,
        operation: DeviceGatewayOperationId,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_attachment(id)?;
        match self.attachments[slot] {
            AttachmentSlot::PreparedDma(value)
                if value.mapping_operation == Some(operation)
                    && value.dma_binding.is_none()
                    && value.device_address.is_none()
                    && value.quiesce_sequence.is_none()
                    && value.unmap_operation.is_none() =>
            {
                Ok(())
            }
            AttachmentSlot::PreparedDma(_) => Err(KernelStatus::StalePermit),
            AttachmentSlot::LiveDma(_) => Err(KernelStatus::AlreadyCompleted),
            AttachmentSlot::PreparedMmio(_)
            | AttachmentSlot::LiveMmio(_)
            | AttachmentSlot::ReleasedMmio(_) => Err(KernelStatus::WrongHandleType),
            AttachmentSlot::Vacant { .. } | AttachmentSlot::Retired => unreachable!(),
        }
    }

    pub(crate) fn live_mmio_attachment(
        &self,
        id: DeviceAttachmentId,
    ) -> Result<DeviceMmioAttachment, KernelStatus> {
        let slot = self.locate_attachment(id)?;
        match self.attachments[slot] {
            AttachmentSlot::LiveMmio(value) => Ok(value),
            AttachmentSlot::PreparedMmio(_) => Err(KernelStatus::StalePermit),
            AttachmentSlot::ReleasedMmio(_) => Err(KernelStatus::AlreadyCompleted),
            AttachmentSlot::PreparedDma(_) | AttachmentSlot::LiveDma(_) => {
                Err(KernelStatus::WrongHandleType)
            }
            AttachmentSlot::Vacant { .. } | AttachmentSlot::Retired => unreachable!(),
        }
    }

    /// Persist or recover the one exact unmap operation before the VS-first detach begins. The
    /// operation remains attached while the AddressSpace is `VsDetached`, so transport/release
    /// retries cannot drift to a newly minted identity.
    pub(crate) fn prepare_mmio_unmap_operation(
        &mut self,
        id: DeviceAttachmentId,
        operations: &mut DeviceGatewayOperationAuthority,
    ) -> Result<DeviceGatewayOperationId, KernelStatus> {
        let slot = self.locate_attachment(id)?;
        let mut attachment = match self.attachments[slot] {
            AttachmentSlot::LiveMmio(value) => value,
            AttachmentSlot::PreparedMmio(_) => return Err(KernelStatus::StalePermit),
            AttachmentSlot::ReleasedMmio(_) => return Err(KernelStatus::AlreadyCompleted),
            AttachmentSlot::PreparedDma(_) | AttachmentSlot::LiveDma(_) => {
                return Err(KernelStatus::WrongHandleType)
            }
            AttachmentSlot::Vacant { .. } | AttachmentSlot::Retired => unreachable!(),
        };
        if let Some(operation) = attachment.unmap_operation {
            return Ok(operation);
        }
        let mapping = attachment
            .mapping_operation
            .ok_or(KernelStatus::StalePermit)?;
        let operation = operations.mint()?;
        if operation.raw() <= mapping.raw() {
            return Err(KernelStatus::StalePermit);
        }
        attachment.unmap_operation = Some(operation);
        self.attachments[slot] = AttachmentSlot::LiveMmio(attachment);
        Ok(operation)
    }

    #[cfg(test)]
    pub(crate) fn only_live_dma_attachment_for_test(
        &self,
        device: ObjectRef,
    ) -> Result<DeviceAttachmentId, KernelStatus> {
        let _ = self.locate_active(device)?;
        let mut found = None;
        for attachment in &self.attachments {
            let AttachmentSlot::LiveDma(value) = attachment else {
                continue;
            };
            if value.device != device {
                continue;
            }
            if found.replace(value.id).is_some() {
                return Err(KernelStatus::OperationDenied);
            }
        }
        found.ok_or(KernelStatus::StalePermit)
    }

    #[cfg(test)]
    pub(crate) fn set_prepared_dma_operation_for_test(
        &mut self,
        device: ObjectRef,
        operation: DeviceGatewayOperationId,
    ) -> Result<DeviceGatewayOperationId, KernelStatus> {
        let mut found = None;
        for slot in &mut self.attachments {
            let AttachmentSlot::PreparedDma(attachment) = slot else {
                continue;
            };
            if attachment.device != device {
                continue;
            }
            if found.is_some() {
                return Err(KernelStatus::OperationDenied);
            }
            let previous = attachment
                .mapping_operation
                .replace(operation)
                .ok_or(KernelStatus::StalePermit)?;
            found = Some(previous);
        }
        found.ok_or(KernelStatus::StalePermit)
    }

    #[cfg(test)]
    pub(crate) fn set_prepared_dma_visibility_for_test(
        &mut self,
        device: ObjectRef,
        prepared: bool,
    ) -> Result<(), KernelStatus> {
        let mut found = None;
        for (index, slot) in self.attachments.iter().enumerate() {
            let attachment = match slot {
                AttachmentSlot::PreparedDma(attachment) | AttachmentSlot::LiveDma(attachment)
                    if attachment.device == device =>
                {
                    *attachment
                }
                _ => continue,
            };
            if found.replace((index, attachment)).is_some() {
                return Err(KernelStatus::OperationDenied);
            }
        }
        let (index, attachment) = found.ok_or(KernelStatus::StalePermit)?;
        self.attachments[index] = if prepared {
            AttachmentSlot::PreparedDma(attachment)
        } else {
            AttachmentSlot::LiveDma(attachment)
        };
        Ok(())
    }

    pub(crate) fn live_dma_attachment(
        &self,
        id: DeviceAttachmentId,
    ) -> Result<DeviceDmaAttachment, KernelStatus> {
        let slot = self.locate_attachment(id)?;
        match self.attachments[slot] {
            AttachmentSlot::LiveDma(value) => Ok(value),
            AttachmentSlot::PreparedDma(_) => Err(KernelStatus::StalePermit),
            AttachmentSlot::PreparedMmio(_)
            | AttachmentSlot::LiveMmio(_)
            | AttachmentSlot::ReleasedMmio(_) => Err(KernelStatus::WrongHandleType),
            AttachmentSlot::Vacant { .. } | AttachmentSlot::Retired => unreachable!(),
        }
    }

    pub(crate) fn prepared_dma_attachment(
        &self,
        id: DeviceAttachmentId,
    ) -> Result<DeviceDmaAttachment, KernelStatus> {
        let slot = self.locate_attachment(id)?;
        match self.attachments[slot] {
            AttachmentSlot::PreparedDma(value) => Ok(value),
            AttachmentSlot::LiveDma(_) => Err(KernelStatus::AlreadyCompleted),
            AttachmentSlot::PreparedMmio(_)
            | AttachmentSlot::LiveMmio(_)
            | AttachmentSlot::ReleasedMmio(_) => Err(KernelStatus::WrongHandleType),
            AttachmentSlot::Vacant { .. } | AttachmentSlot::Retired => unreachable!(),
        }
    }

    /// Bind a typed device-side quiesce fact and persist/recover the exact HS unmap operation.
    /// Nothing is detached here; a failed gateway call leaves the live attachment as recovery
    /// owner and the pin remains non-unpinnable.
    pub(crate) fn prepare_dma_unmap(
        &mut self,
        id: DeviceAttachmentId,
        quiesce: DmaDeviceQuiesceReceipt,
        operations: &mut DeviceGatewayOperationAuthority,
    ) -> Result<DmaDeviceUnmapRequest, KernelStatus> {
        let slot = self.locate_attachment(id)?;
        let mut attachment = match self.attachments[slot] {
            AttachmentSlot::LiveDma(value) => value,
            AttachmentSlot::PreparedDma(_) => return Err(KernelStatus::StalePermit),
            AttachmentSlot::PreparedMmio(_)
            | AttachmentSlot::LiveMmio(_)
            | AttachmentSlot::ReleasedMmio(_) => return Err(KernelStatus::WrongHandleType),
            AttachmentSlot::Vacant { .. } | AttachmentSlot::Retired => unreachable!(),
        };
        let binding = self.record(self.locate_active(attachment.device)?)?.binding;
        let dma_binding = attachment.dma_binding.ok_or(KernelStatus::StalePermit)?;
        let mapping_operation = attachment
            .mapping_operation
            .ok_or(KernelStatus::StalePermit)?;
        if quiesce.device != attachment.device
            || quiesce.lease != binding.lease
            || quiesce.lease_epoch != binding.lease_epoch
            || quiesce.binding != dma_binding
            || quiesce.pin != attachment.pin
        {
            return Err(KernelStatus::StalePermit);
        }
        match attachment.quiesce_sequence {
            None => attachment.quiesce_sequence = Some(quiesce.completion_sequence),
            Some(found) if found == quiesce.completion_sequence => {}
            Some(_) => return Err(KernelStatus::StalePermit),
        }
        let unmap_operation = match attachment.unmap_operation {
            Some(operation) => operation,
            None => {
                let operation = operations.mint()?;
                if operation.raw() <= mapping_operation.raw() {
                    return Err(KernelStatus::StalePermit);
                }
                attachment.unmap_operation = Some(operation);
                operation
            }
        };
        self.attachments[slot] = AttachmentSlot::LiveDma(attachment);
        Ok(DmaDeviceUnmapRequest {
            attachment: id,
            device: attachment.device,
            lease: binding.lease,
            lease_epoch: binding.lease_epoch,
            pin: attachment.pin,
            backing: attachment.backing,
            binding: dma_binding,
            mapping_operation,
            unmap_operation,
        })
    }

    pub fn detach_attachment(
        &mut self,
        id: DeviceAttachmentId,
        receipt: DeviceAttachmentDetachReceipt,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_attachment(id)?;
        let attachment = match self.attachments[slot] {
            AttachmentSlot::LiveMmio(value) | AttachmentSlot::ReleasedMmio(value) => {
                EitherAttachment::Mmio(value)
            }
            AttachmentSlot::LiveDma(value) => EitherAttachment::Dma(value),
            AttachmentSlot::PreparedMmio(_) | AttachmentSlot::PreparedDma(_) => {
                return Err(KernelStatus::StalePermit)
            }
            AttachmentSlot::Vacant { .. } | AttachmentSlot::Retired => unreachable!(),
        };
        let device = attachment.device();
        let record = self.record(self.locate(device)?)?;
        if receipt.attachment != id
            || receipt.device != device
            || receipt.lease != record.binding.lease
            || receipt.lease_epoch != record.binding.lease_epoch
        {
            return Err(KernelStatus::StalePermit);
        }
        match attachment {
            EitherAttachment::Mmio(value)
                if receipt.aperture != value.aperture
                    || receipt.dma_binding.is_some()
                    || receipt.mapping_operation != value.mapping_operation
                    || receipt.unmap_operation != value.unmap_operation
                    || receipt
                        .unmap_operation
                        .zip(value.mapping_operation)
                        .is_none_or(|(unmap, mapping)| unmap.raw() <= mapping.raw()) =>
            {
                return Err(KernelStatus::StalePermit)
            }
            EitherAttachment::Dma(value)
                if receipt.aperture.is_some()
                    || receipt.dma_binding != value.dma_binding
                    || receipt.mapping_operation != value.mapping_operation
                    || receipt.unmap_operation != value.unmap_operation
                    || value.quiesce_sequence.is_none()
                    || receipt
                        .unmap_operation
                        .zip(value.mapping_operation)
                        .is_none_or(|(unmap, mapping)| unmap.raw() <= mapping.raw()) =>
            {
                return Err(KernelStatus::StalePermit)
            }
            _ => {}
        }
        match attachment {
            EitherAttachment::Mmio(value) => {
                self.attachments[slot] = AttachmentSlot::ReleasedMmio(value);
            }
            EitherAttachment::Dma(_) => self.vacate_attachment(slot, id.generation),
        }
        Ok(())
    }

    pub(crate) fn preflight_dma_detach(
        &self,
        request: DmaDeviceUnmapRequest,
        receipt: DeviceAttachmentDetachReceipt,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_attachment(request.attachment)?;
        let AttachmentSlot::LiveDma(value) = self.attachments[slot] else {
            return Err(KernelStatus::StalePermit);
        };
        let binding = self.record(self.locate_active(value.device)?)?.binding;
        if request.device != value.device
            || request.lease != binding.lease
            || request.lease_epoch != binding.lease_epoch
            || request.pin != value.pin
            || request.backing != value.backing
            || Some(request.binding) != value.dma_binding
            || Some(request.mapping_operation) != value.mapping_operation
            || Some(request.unmap_operation) != value.unmap_operation
            || value.quiesce_sequence.is_none()
            || receipt.attachment != request.attachment
            || receipt.device != request.device
            || receipt.lease != request.lease
            || receipt.lease_epoch != request.lease_epoch
            || receipt.aperture.is_some()
            || receipt.dma_binding != Some(request.binding)
            || receipt.mapping_operation != Some(request.mapping_operation)
            || receipt.unmap_operation != Some(request.unmap_operation)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    pub(crate) fn commit_dma_detach(
        &mut self,
        request: DmaDeviceUnmapRequest,
        receipt: DeviceAttachmentDetachReceipt,
    ) {
        self.detach_attachment(request.attachment, receipt)
            .expect("same-gate DMA detach preflight must remain exact");
    }

    pub(crate) fn begin_device_revoke(
        &mut self,
        device: ObjectRef,
        driver: ObjectRef,
        exit: ExitOperationId,
        operations: &mut DeviceGatewayOperationAuthority,
    ) -> Result<DeviceRevokeRequest, KernelStatus> {
        if let Some(request) = self.preflight_device_revoke_start(device, driver, exit)? {
            return Ok(request);
        }
        let slot = self.locate_live(device)?;
        if matches!(
            self.record(slot)?.interrupt,
            DeviceInterruptFacet::Armed { .. }
        ) {
            return Err(KernelStatus::StalePermit);
        }
        let operation = operations.mint()?;
        Ok(self.commit_device_revoke_start(device, driver, exit, operation))
    }

    /// Read-only first half used by the generation owner to complete every local failure check
    /// before Terminal is published. `Some` is the exact retry request already persisted in a
    /// Revoking slot; `None` means one new operation must be minted and committed.
    pub(crate) fn preflight_device_revoke_start(
        &self,
        device: ObjectRef,
        driver: ObjectRef,
        exit: ExitOperationId,
    ) -> Result<Option<DeviceRevokeRequest>, KernelStatus> {
        if driver.kind != HandleType::Process {
            return Err(KernelStatus::WrongHandleType);
        }
        let slot = self.locate(device)?;
        match self.devices[slot] {
            DeviceSlot::Revoking {
                record,
                exit: found,
                revoke_operation,
                ..
            } if record.binding.driver == driver && found == exit => {
                return Ok(Some(device_revoke_request(
                    device,
                    record.binding,
                    revoke_operation,
                )));
            }
            DeviceSlot::Revoking { .. } | DeviceSlot::Revoked { .. } => {
                return Err(KernelStatus::AlreadyCompleted)
            }
            DeviceSlot::BootReserved { .. } => return Err(KernelStatus::StalePermit),
            DeviceSlot::Live { record, .. } if record.binding.driver != driver => {
                return Err(KernelStatus::OperationDenied)
            }
            DeviceSlot::Live { .. } => {}
            DeviceSlot::Vacant { .. } | DeviceSlot::Retired => unreachable!(),
        }

        // Prepared map state belongs to its original composite. Revoke cannot erase even a local
        // reservation because PreparedDma has a paired pin-use in another authority.
        if self.attachments.iter().any(|attachment| match attachment {
            AttachmentSlot::PreparedMmio(value) => value.device == device,
            AttachmentSlot::PreparedDma(value) => value.device == device,
            _ => false,
        }) {
            return Err(KernelStatus::StalePermit);
        }
        self.record(slot)?
            .revocation
            .epoch
            .checked_add(1)
            .ok_or(KernelStatus::ResourceExhausted)?;
        Ok(None)
    }

    pub(crate) fn commit_device_revoke_start(
        &mut self,
        device: ObjectRef,
        driver: ObjectRef,
        exit: ExitOperationId,
        operation: DeviceGatewayOperationId,
    ) -> DeviceRevokeRequest {
        assert_eq!(
            self.preflight_device_revoke_start(device, driver, exit),
            Ok(None)
        );
        let slot = self
            .locate_live(device)
            .expect("revoke start preflight retained a live Device");
        let DeviceSlot::Live {
            generation,
            mut record,
        } = self.devices[slot]
        else {
            unreachable!("revoke preflight fixed one exact live Device")
        };
        assert!(!matches!(
            record.interrupt,
            DeviceInterruptFacet::Armed { .. }
        ));
        record.revocation.epoch = record
            .revocation
            .epoch
            .checked_add(1)
            .expect("revocation epoch capacity was preflighted");
        let request = device_revoke_request(device, record.binding, operation);
        self.devices[slot] = DeviceSlot::Revoking {
            generation,
            record,
            exit,
            revoke_operation: operation,
            quiesced: None,
        };
        request
    }

    pub(crate) fn record_device_quiesced(
        &mut self,
        device: ObjectRef,
        driver: ObjectRef,
        exit: ExitOperationId,
        grant: PhysicalDeviceQuiescedGrant,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(device)?;
        let DeviceSlot::Revoking {
            record,
            exit: found_exit,
            revoke_operation,
            quiesced,
            ..
        } = &mut self.devices[slot]
        else {
            return Err(KernelStatus::StalePermit);
        };
        if record.binding.driver != driver
            || *found_exit != exit
            || grant.physical_device() != record.binding.physical_device
            || grant.lease() != record.binding.lease
            || grant.lease_epoch() != record.binding.lease_epoch
            || grant.resource_revision() != record.binding.resource_revision
            || grant.revoke_operation() != *revoke_operation
        {
            return Err(KernelStatus::StalePermit);
        }
        match *quiesced {
            None => *quiesced = Some(grant),
            Some(found) if found == grant => {}
            Some(_) => return Err(KernelStatus::StalePermit),
        }
        Ok(())
    }

    pub(crate) fn device_is_quiesced(
        &self,
        device: ObjectRef,
        request: DeviceRevokeRequest,
    ) -> Result<bool, KernelStatus> {
        if request.device != device {
            return Err(KernelStatus::StalePermit);
        }
        let slot = self.locate(device)?;
        match self.devices[slot] {
            DeviceSlot::Revoking {
                record,
                revoke_operation,
                quiesced,
                ..
            } if record.binding.physical_device == request.physical_device
                && record.binding.lease == request.lease
                && record.binding.lease_epoch == request.lease_epoch
                && record.binding.resource_revision == request.resource_revision
                && revoke_operation == request.operation =>
            {
                Ok(quiesced.is_some())
            }
            DeviceSlot::Revoking { .. } => Err(KernelStatus::StalePermit),
            _ => Err(KernelStatus::StalePermit),
        }
    }

    pub(crate) fn driver_device_needing_quiesce(
        &self,
        driver: ObjectRef,
        exit: ExitOperationId,
    ) -> Result<Option<ObjectRef>, KernelStatus> {
        let mut candidate = None;
        for (slot_index, slot) in self.devices.iter().enumerate() {
            let generation = match slot {
                DeviceSlot::Live { generation, record }
                | DeviceSlot::Revoking {
                    generation, record, ..
                }
                | DeviceSlot::Revoked {
                    generation, record, ..
                } if record.binding.driver == driver => *generation,
                DeviceSlot::BootReserved { reservation, .. }
                    if reservation.spec.driver == driver =>
                {
                    return Err(KernelStatus::WrongState)
                }
                _ => continue,
            };
            match *slot {
                DeviceSlot::Live { .. } => {
                    if candidate.is_none() {
                        candidate = Some(ObjectRef {
                            kind: HandleType::Device,
                            slot: slot_index as u32,
                            generation,
                        });
                    }
                }
                DeviceSlot::Revoking {
                    exit: found_exit,
                    quiesced,
                    ..
                } => {
                    if found_exit != exit {
                        return Err(KernelStatus::AlreadyCompleted);
                    }
                    if quiesced.is_none() && candidate.is_none() {
                        candidate = Some(ObjectRef {
                            kind: HandleType::Device,
                            slot: slot_index as u32,
                            generation,
                        });
                    }
                }
                DeviceSlot::Revoked {
                    exit: found_exit, ..
                } => {
                    if found_exit != exit {
                        return Err(KernelStatus::AlreadyCompleted);
                    }
                }
                _ => unreachable!(),
            }
        }
        Ok(candidate)
    }

    pub(crate) fn driver_device_needing_release(
        &self,
        driver: ObjectRef,
        exit: ExitOperationId,
    ) -> Result<Option<ObjectRef>, KernelStatus> {
        let mut selected = None;
        for (index, state) in self.devices.iter().enumerate() {
            let DeviceSlot::Revoking {
                generation,
                record,
                exit: found_exit,
                revoke_operation,
                quiesced,
            } = state
            else {
                continue;
            };
            if record.binding.driver != driver {
                continue;
            }
            if *found_exit != exit {
                return Err(KernelStatus::AlreadyCompleted);
            }
            if quiesced.is_none() || self.device_has_attachments(record.binding.lease) {
                continue;
            }
            let device = ObjectRef::new(HandleType::Device, index as u32, *generation)
                .ok_or(KernelStatus::StalePermit)?;
            let request = device_revoke_request(device, record.binding, *revoke_operation);
            if !self.device_is_quiesced(device, request)? {
                return Err(KernelStatus::StalePermit);
            }
            if selected.is_none() {
                selected = Some(device);
            }
        }
        Ok(selected)
    }

    pub(crate) fn driver_attachment_needing_reclaim(
        &self,
        driver: ObjectRef,
        exit: ExitOperationId,
    ) -> Result<Option<DeviceAttachmentId>, KernelStatus> {
        let mut dma_candidate = None;
        let mut mmio_candidate = None;
        for slot in &self.attachments {
            let (id, device, prepared) = match slot {
                AttachmentSlot::PreparedDma(value) => (value.id, value.device, true),
                AttachmentSlot::LiveDma(value) => (value.id, value.device, false),
                AttachmentSlot::PreparedMmio(value) => (value.id, value.device, true),
                AttachmentSlot::LiveMmio(value) => (value.id, value.device, false),
                AttachmentSlot::ReleasedMmio(_) => continue,
                AttachmentSlot::Vacant { .. } | AttachmentSlot::Retired => continue,
            };
            let device_slot = self.locate(device)?;
            let DeviceSlot::Revoking {
                record,
                exit: found_exit,
                revoke_operation,
                quiesced,
                ..
            } = self.devices[device_slot]
            else {
                continue;
            };
            if record.binding.driver != driver {
                continue;
            }
            if found_exit != exit {
                return Err(KernelStatus::AlreadyCompleted);
            }
            let Some(grant) = quiesced else {
                continue;
            };
            if grant.physical_device() != record.binding.physical_device
                || grant.lease() != record.binding.lease
                || grant.lease_epoch() != record.binding.lease_epoch
                || grant.resource_revision() != record.binding.resource_revision
                || grant.revoke_operation() != revoke_operation
            {
                return Err(KernelStatus::StalePermit);
            }
            if prepared {
                return Err(KernelStatus::StalePermit);
            }
            match id.kind {
                DeviceAttachmentKind::Dma if dma_candidate.is_none() => dma_candidate = Some(id),
                DeviceAttachmentKind::Mmio if mmio_candidate.is_none() => mmio_candidate = Some(id),
                DeviceAttachmentKind::Dma | DeviceAttachmentKind::Mmio => {}
            }
        }
        Ok(dma_candidate.or(mmio_candidate))
    }

    pub(crate) fn quiesced_dma_attachment(
        &self,
        driver: ObjectRef,
        exit: ExitOperationId,
        id: DeviceAttachmentId,
    ) -> Result<DmaDeviceQuiesceReceipt, KernelStatus> {
        let slot = self.locate_attachment(id)?;
        let AttachmentSlot::LiveDma(attachment) = self.attachments[slot] else {
            return Err(KernelStatus::StalePermit);
        };
        let device_slot = self.locate(attachment.device)?;
        let DeviceSlot::Revoking {
            record,
            exit: found_exit,
            revoke_operation,
            quiesced: Some(grant),
            ..
        } = self.devices[device_slot]
        else {
            return Err(KernelStatus::StalePermit);
        };
        let dma_binding = attachment.dma_binding.ok_or(KernelStatus::StalePermit)?;
        if record.binding.driver != driver
            || found_exit != exit
            || grant.physical_device() != record.binding.physical_device
            || grant.lease() != record.binding.lease
            || grant.lease_epoch() != record.binding.lease_epoch
            || grant.resource_revision() != record.binding.resource_revision
            || grant.revoke_operation() != revoke_operation
            || attachment.lease_epoch != record.binding.lease_epoch
            || attachment.pin.generation == 0
            || attachment.device_address.is_none()
            || attachment.mapping_operation.is_none()
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(DmaDeviceQuiesceReceipt {
            device: attachment.device,
            lease: record.binding.lease,
            lease_epoch: record.binding.lease_epoch,
            binding: dma_binding,
            pin: attachment.pin,
            completion_sequence: grant.revoke_operation().raw(),
        })
    }

    pub(crate) fn record_device_released(
        &mut self,
        device: ObjectRef,
        receipt: DeviceReleasedReceipt,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(device)?;
        let (generation, record, exit, revoke_operation) = match self.devices[slot] {
            DeviceSlot::Revoking {
                generation,
                record,
                exit,
                revoke_operation,
                ..
            } => (generation, record, exit, revoke_operation),
            DeviceSlot::Revoked { released, .. } => {
                return if released == receipt {
                    Ok(())
                } else {
                    Err(KernelStatus::StalePermit)
                }
            }
            DeviceSlot::BootReserved { .. } | DeviceSlot::Live { .. } => {
                return Err(KernelStatus::StalePermit);
            }
            DeviceSlot::Vacant { .. } | DeviceSlot::Retired => unreachable!(),
        };
        if receipt.device != device
            || receipt.physical_device != record.binding.physical_device
            || receipt.lease != record.binding.lease
            || receipt.lease_epoch != record.binding.lease_epoch
            || receipt.resource_revision != record.binding.resource_revision
            || receipt.revoke_operation != revoke_operation
            || !matches!(record.interrupt, DeviceInterruptFacet::Unarmed)
            || self.device_has_attachments(record.binding.lease)
        {
            return Err(KernelStatus::StalePermit);
        }
        self.devices[slot] = DeviceSlot::Revoked {
            generation,
            record,
            exit,
            released: receipt,
            receipt_consumed: false,
        };
        Ok(())
    }

    /// Recovery getter and terminal-stop preflight. The gateway must not reset/release hardware
    /// while any kernel attachment still owns the lease.
    pub(crate) fn preflight_device_stop(
        &self,
        device: ObjectRef,
        driver: ObjectRef,
        exit: ExitOperationId,
    ) -> Result<DeviceRevokeRequest, KernelStatus> {
        let slot = self.locate(device)?;
        let (record, found_exit, operation) = match self.devices[slot] {
            DeviceSlot::Revoking {
                record,
                exit,
                revoke_operation,
                ..
            } => (record, exit, revoke_operation),
            DeviceSlot::Revoked { .. } => return Err(KernelStatus::AlreadyCompleted),
            DeviceSlot::BootReserved { .. } | DeviceSlot::Live { .. } => {
                return Err(KernelStatus::StalePermit)
            }
            DeviceSlot::Vacant { .. } | DeviceSlot::Retired => unreachable!(),
        };
        if record.binding.driver != driver
            || found_exit != exit
            || matches!(record.interrupt, DeviceInterruptFacet::Armed { .. })
            || self.device_has_attachments(record.binding.lease)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(device_revoke_request(device, record.binding, operation))
    }

    pub(crate) fn driver_has_device(&self, driver: ObjectRef) -> bool {
        self.devices.iter().any(|slot| match slot {
            DeviceSlot::Live { record, .. } | DeviceSlot::Revoking { record, .. }
                | DeviceSlot::Revoked { record, .. } => record.binding.driver == driver,
            DeviceSlot::BootReserved { reservation, .. } => reservation.spec.driver == driver,
            _ => false,
        })
    }

    pub fn finish_driver_revoke(
        &mut self,
        driver: ObjectRef,
        exit: ExitOperationId,
    ) -> Result<DriverDeviceReclaimReceipt, KernelStatus> {
        let mut count = 0u32;
        for slot in &self.devices {
            match slot {
                DeviceSlot::Revoked {
                    record,
                    exit: found_exit,
                    ..
                } if record.binding.driver == driver => {
                    if *found_exit != exit {
                        return Err(KernelStatus::AlreadyCompleted);
                    }
                    count = count
                        .checked_add(1)
                        .ok_or(KernelStatus::ResourceExhausted)?;
                }
                DeviceSlot::Live { record, .. } | DeviceSlot::Revoking { record, .. }
                    if record.binding.driver == driver =>
                {
                    return Err(KernelStatus::StalePermit)
                }
                _ => {}
            }
        }
        if count == 0 {
            return Err(KernelStatus::InvalidHandle);
        }
        Ok(DriverDeviceReclaimReceipt {
            driver,
            exit,
            device_count: count,
        })
    }

    fn device_has_attachments(&self, lease: DeviceLeaseId) -> bool {
        self.attachments.iter().any(|slot| {
            let device = match slot {
                AttachmentSlot::PreparedMmio(value) | AttachmentSlot::LiveMmio(value) => {
                    value.device
                }
                AttachmentSlot::PreparedDma(value) | AttachmentSlot::LiveDma(value) => value.device,
                AttachmentSlot::Vacant { .. }
                | AttachmentSlot::ReleasedMmio(_)
                | AttachmentSlot::Retired => return false,
            };
            self.binding(device)
                .is_ok_and(|binding| binding.lease == lease)
        })
    }

    fn reserve_attachment(&self) -> Result<(usize, u32), KernelStatus> {
        if let Some((slot, generation)) =
            self.attachments
                .iter()
                .enumerate()
                .find_map(|(slot, value)| match value {
                    AttachmentSlot::Vacant { next_generation } => Some((slot, *next_generation)),
                    _ => None,
                })
        {
            return Ok((slot, generation));
        }
        self.attachments
            .iter()
            .enumerate()
            .find_map(|(slot, value)| match value {
                AttachmentSlot::ReleasedMmio(record) => {
                    record.id.generation.checked_add(1).map(|next| (slot, next))
                }
                _ => None,
            })
            .ok_or(KernelStatus::ResourceExhausted)
    }

    fn locate(&self, device: ObjectRef) -> Result<usize, KernelStatus> {
        if device.kind != HandleType::Device {
            return Err(KernelStatus::WrongHandleType);
        }
        let slot = device.slot as usize;
        if slot >= DEVICES {
            return Err(KernelStatus::InvalidHandle);
        }
        match self.devices[slot] {
            DeviceSlot::BootReserved { generation, .. }
            | DeviceSlot::Live { generation, .. }
            | DeviceSlot::Revoking { generation, .. }
            | DeviceSlot::Revoked { generation, .. }
                if generation == device.generation =>
            {
                Ok(slot)
            }
            DeviceSlot::Vacant { next_generation: 1 } => Err(KernelStatus::InvalidHandle),
            DeviceSlot::BootReserved { .. }
            | DeviceSlot::Live { .. }
            | DeviceSlot::Revoking { .. }
            | DeviceSlot::Revoked { .. }
            | DeviceSlot::Vacant { .. }
            | DeviceSlot::Retired => Err(KernelStatus::StaleHandle),
        }
    }

    fn locate_live(&self, device: ObjectRef) -> Result<usize, KernelStatus> {
        let slot = self.locate(device)?;
        match self.devices[slot] {
            DeviceSlot::Live { .. } => Ok(slot),
            DeviceSlot::BootReserved { .. } => Err(KernelStatus::StalePermit),
            DeviceSlot::Revoking { .. } | DeviceSlot::Revoked { .. } => {
                Err(KernelStatus::ProviderDead)
            }
            DeviceSlot::Vacant { .. } | DeviceSlot::Retired => unreachable!(),
        }
    }

    /// Existing attachment teardown remains legal after revoke has closed creation. Revoked is
    /// excluded because terminal device publication requires the attachment ledger to be empty.
    fn locate_active(&self, device: ObjectRef) -> Result<usize, KernelStatus> {
        let slot = self.locate(device)?;
        match self.devices[slot] {
            DeviceSlot::Live { .. } | DeviceSlot::Revoking { .. } => Ok(slot),
            DeviceSlot::BootReserved { .. } => Err(KernelStatus::StalePermit),
            DeviceSlot::Revoked { .. } => Err(KernelStatus::ProviderDead),
            DeviceSlot::Vacant { .. } | DeviceSlot::Retired => unreachable!(),
        }
    }

    fn record(&self, slot: usize) -> Result<DeviceRecord, KernelStatus> {
        match self.devices[slot] {
            DeviceSlot::Live { record, .. }
            | DeviceSlot::Revoking { record, .. }
            | DeviceSlot::Revoked { record, .. } => Ok(record),
            DeviceSlot::BootReserved { .. } => Err(KernelStatus::StalePermit),
            DeviceSlot::Vacant { .. } | DeviceSlot::Retired => Err(KernelStatus::StaleHandle),
        }
    }

    fn locate_attachment(&self, id: DeviceAttachmentId) -> Result<usize, KernelStatus> {
        let slot = id.slot as usize;
        if slot >= ATTACHMENTS {
            return Err(KernelStatus::InvalidHandle);
        }
        let found = match self.attachments[slot] {
            AttachmentSlot::PreparedMmio(value)
            | AttachmentSlot::LiveMmio(value)
            | AttachmentSlot::ReleasedMmio(value) => value.id,
            AttachmentSlot::PreparedDma(value) | AttachmentSlot::LiveDma(value) => value.id,
            AttachmentSlot::Vacant { next_generation: 1 } => {
                return Err(KernelStatus::InvalidHandle)
            }
            AttachmentSlot::Vacant { .. } | AttachmentSlot::Retired => {
                return Err(KernelStatus::StaleHandle)
            }
        };
        if found != id {
            return Err(KernelStatus::StaleHandle);
        }
        Ok(slot)
    }

    fn vacate_attachment(&mut self, slot: usize, generation: u32) {
        self.attachments[slot] = if generation == u32::MAX {
            AttachmentSlot::Retired
        } else {
            AttachmentSlot::Vacant {
                next_generation: generation + 1,
            }
        };
    }

    fn release_reference(&mut self, device: ObjectRef) -> Result<(), KernelStatus> {
        let slot = self.locate(device)?;
        if let DeviceSlot::BootReserved { generation, .. } = self.devices[slot] {
            if matches!(
                self.devices[slot],
                DeviceSlot::BootReserved { reservation, .. }
                    if reservation.activation_attempt.is_some()
            ) {
                return Err(KernelStatus::StalePermit);
            }
            self.devices[slot] = DeviceSlot::after_final_reclaim(generation);
            return Ok(());
        }
        let (generation, references, revoked) = match &mut self.devices[slot] {
            DeviceSlot::Live {
                generation, record, ..
            } => {
                if record.boot_reservation.is_some() {
                    return Err(KernelStatus::StalePermit);
                }
                assert!(record.references != 0);
                record.references -= 1;
                (*generation, record.references, false)
            }
            DeviceSlot::Revoking {
                generation, record, ..
            } => {
                assert!(record.references != 0);
                record.references -= 1;
                (*generation, record.references, false)
            }
            DeviceSlot::Revoked {
                generation,
                record,
                receipt_consumed,
                ..
            } => {
                assert!(record.references != 0);
                record.references -= 1;
                (*generation, record.references, *receipt_consumed)
            }
            DeviceSlot::BootReserved { .. } | DeviceSlot::Vacant { .. } | DeviceSlot::Retired => {
                unreachable!()
            }
        };
        if references == 0 && revoked {
            self.devices[slot] = DeviceSlot::after_final_reclaim(generation);
        }
        Ok(())
    }
}

impl<const DEVICES: usize, const ATTACHMENTS: usize> Default
    for DeviceAuthority<DEVICES, ATTACHMENTS>
{
    fn default() -> Self {
        Self::new()
    }
}

impl<const DEVICES: usize, const ATTACHMENTS: usize> ObjectAccess
    for DeviceAuthority<DEVICES, ATTACHMENTS>
{
    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        let slot = self.locate(object)?;
        match self.devices[slot] {
            DeviceSlot::BootReserved { reservation, .. } => Ok(reservation.revocation),
            DeviceSlot::Live { record, .. } => Ok(record.revocation),
            DeviceSlot::Revoking { .. } | DeviceSlot::Revoked { .. } => {
                Err(KernelStatus::ProviderDead)
            }
            DeviceSlot::Vacant { .. } | DeviceSlot::Retired => unreachable!(),
        }
    }

    fn preflight_final_reference_release(
        &self,
        object: ObjectRef,
        count: u32,
    ) -> Result<(), KernelStatus> {
        if count == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let slot = self.locate(object)?;
        match self.devices[slot] {
            DeviceSlot::Revoked {
                record,
                receipt_consumed,
                ..
            } => {
                if !receipt_consumed {
                    Err(KernelStatus::WrongState)
                } else if record.references < count {
                    Err(KernelStatus::StalePermit)
                } else {
                    Ok(())
                }
            }
            DeviceSlot::BootReserved { .. }
            | DeviceSlot::Live { .. }
            | DeviceSlot::Revoking { .. } => Err(KernelStatus::WrongState),
            DeviceSlot::Vacant { .. } | DeviceSlot::Retired => unreachable!(),
        }
    }

    fn buffer_len(&self, _object: ObjectRef) -> Result<usize, KernelStatus> {
        Err(KernelStatus::WrongHandleType)
    }

    fn read_buffer_exact(
        &self,
        _object: ObjectRef,
        _output: &mut [u8],
    ) -> Result<(), KernelStatus> {
        Err(KernelStatus::WrongHandleType)
    }

    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        let slot = self.locate(object)?;
        match &mut self.devices[slot] {
            DeviceSlot::Live { record, .. } => {
                if record.boot_reservation.is_some() {
                    return Err(KernelStatus::OperationDenied);
                }
                record.references = record
                    .references
                    .checked_add(1)
                    .ok_or(KernelStatus::ResourceExhausted)?;
                Ok(())
            }
            DeviceSlot::BootReserved { .. } => Err(KernelStatus::OperationDenied),
            DeviceSlot::Revoking { .. } | DeviceSlot::Revoked { .. } => {
                Err(KernelStatus::ProviderDead)
            }
            DeviceSlot::Vacant { .. } | DeviceSlot::Retired => unreachable!(),
        }
    }

    fn release(&mut self, object: ObjectRef) {
        self.release_reference(object)
            .expect("ObjectAccess::release requires one exact live Device reference");
    }
}

impl<const DEVICES: usize, const ATTACHMENTS: usize> DeviceObjectAccess
    for DeviceAuthority<DEVICES, ATTACHMENTS>
{
    fn device_binding(&self, device: ObjectRef) -> Result<DeviceBinding, KernelStatus> {
        self.binding(device)
    }
}

impl<const DEVICES: usize, const ATTACHMENTS: usize> DeviceReclaimAccess
    for DeviceAuthority<DEVICES, ATTACHMENTS>
{
    fn preflight_driver_reclaim(
        &self,
        receipt: DriverDeviceReclaimReceipt,
    ) -> Result<(), KernelStatus> {
        let mut count = 0u32;
        for slot in &self.devices {
            match slot {
                DeviceSlot::Revoked {
                    record,
                    exit,
                    receipt_consumed,
                    ..
                } if record.binding.driver == receipt.driver => {
                    if *exit != receipt.exit || *receipt_consumed {
                        return Err(KernelStatus::StalePermit);
                    }
                    count = count
                        .checked_add(1)
                        .ok_or(KernelStatus::ResourceExhausted)?;
                }
                DeviceSlot::Live { record, .. } | DeviceSlot::Revoking { record, .. }
                    if record.binding.driver == receipt.driver =>
                {
                    return Err(KernelStatus::StalePermit)
                }
                _ => {}
            }
        }
        if count == 0 || count != receipt.device_count {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    fn commit_driver_reclaim(&mut self, receipt: DriverDeviceReclaimReceipt) {
        for slot in 0..DEVICES {
            let (generation, references, matches) = match self.devices[slot] {
                DeviceSlot::Revoked {
                    generation,
                    record,
                    exit,
                    receipt_consumed: false,
                    ..
                } => (
                    generation,
                    record.references,
                    record.binding.driver == receipt.driver && exit == receipt.exit,
                ),
                _ => continue,
            };
            if !matches {
                continue;
            }
            if references == 0 {
                self.devices[slot] = DeviceSlot::after_final_reclaim(generation);
            } else {
                match &mut self.devices[slot] {
                    DeviceSlot::Revoked {
                        receipt_consumed, ..
                    } => *receipt_consumed = true,
                    _ => unreachable!(),
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
enum EitherAttachment {
    Mmio(DeviceMmioAttachment),
    Dma(DeviceDmaAttachment),
}

impl EitherAttachment {
    const fn device(self) -> ObjectRef {
        match self {
            Self::Mmio(value) => value.device,
            Self::Dma(value) => value.device,
        }
    }
}

fn validate_window_claims(
    windows: &[Option<DeviceWindowClaim>; MAX_DEVICE_WINDOWS],
) -> Result<(), KernelStatus> {
    for (index, claim) in windows.iter().enumerate() {
        let Some(claim) = claim else { continue };
        if claim.bytes == 0 || claim.bytes % DEVICE_PAGE_SIZE != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if windows[..index]
            .iter()
            .flatten()
            .any(|seen| seen.index == claim.index)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
    }
    Ok(())
}

fn ranges_overlap(first: u64, first_len: u64, second: u64, second_len: u64) -> bool {
    let Some(first_end) = first.checked_add(first_len) else {
        return true;
    };
    let Some(second_end) = second.checked_add(second_len) else {
        return true;
    };
    first < second_end && second < first_end
}

fn mmio_attachment_matches_request(
    attachment: DeviceMmioAttachment,
    device: ObjectRef,
    request: DeviceMmioRequest,
) -> bool {
    attachment.device == device
        && attachment.address_space == request.address_space
        && attachment.mapping == request.mapping
        && attachment.layout_reservation == request.layout_reservation
        && attachment.window_index == request.window_index
        && attachment.window_offset == request.window_offset
        && attachment.gva == request.gva
        && attachment.length == request.length
        && attachment.writable == request.writable
}

fn device_revoke_request(
    device: ObjectRef,
    binding: DeviceBinding,
    operation: DeviceGatewayOperationId,
) -> DeviceRevokeRequest {
    DeviceRevokeRequest {
        device,
        physical_device: binding.physical_device,
        lease: binding.lease,
        lease_epoch: binding.lease_epoch,
        resource_revision: binding.resource_revision,
        operation,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::HandleTable;
    use crate::fault::{
        ResidentBackingReceipt, ResidentCapabilityKey, ResidentPageAuthority, ResidentPageSource,
        ScrubbedResidentReceipt,
    };
    use crate::lifecycle::{
        AssemblyRevision, ExecutionSubject, PackageInstanceId, PageShareMode, PermitIssuer,
        SealedCaller, UserId,
    };
    use crate::objects::ObjectAuthority;
    use security::{Deadline, GrantBounds};
    use shared::device_gateway::{
        DeviceGatewayOperationId, DeviceWindowGrant, WorkspaceResourceIdentity,
    };
    use shared::memory_security::MemorySecurityClass;

    type Devices = DeviceAuthority<3, 6>;

    fn process(slot: u32) -> ObjectRef {
        ObjectRef::new(HandleType::Process, slot, 1).unwrap()
    }

    fn receipt(driver: ObjectRef, isolation: DmaIsolation, lease_slot: u32) -> DeviceLeaseReceipt {
        let grant = PhysicalDeviceLeaseGrant::new(
            PhysicalDeviceId::new(lease_slot, 1).unwrap(),
            DeviceLeaseId::new(lease_slot, 1).unwrap(),
            7,
            11,
            DeviceClass::Block,
            isolation,
            WorkspaceResourceIdentity::new(9, 1).unwrap(),
            1,
            [
                DeviceWindowGrant::new(0, 2, true).unwrap(),
                DeviceWindowGrant::unused(),
                DeviceWindowGrant::unused(),
                DeviceWindowGrant::unused(),
            ],
        )
        .unwrap();
        DeviceLeaseReceipt::from_gateway_grant(
            grant,
            driver,
            LifecycleEpoch::new(5).unwrap(),
            WorkspaceId::new(9).unwrap(),
            AddressSpaceId::new(driver.slot, 3).unwrap(),
            1,
            RevocationStamp::new(80 + lease_slot as u64, 1),
        )
        .unwrap()
    }

    fn mmio_request(driver: ObjectRef) -> DeviceMmioRequest {
        DeviceMmioRequest {
            address_space: AddressSpaceId::new(driver.slot, 3).unwrap(),
            mapping: DeviceMappingId::new(40).unwrap(),
            layout_reservation: VirtualLayoutReservationId::new(0, 1).unwrap(),
            window_index: 0,
            window_offset: 0,
            gva: 0x5000_0000,
            length: DEVICE_PAGE_SIZE,
            writable: true,
        }
    }

    fn prepared_mmio(outcome: PrepareDeviceMmioOutcome) -> DeviceAttachmentId {
        match outcome {
            PrepareDeviceMmioOutcome::Prepared { attachment, .. } => attachment,
            PrepareDeviceMmioOutcome::AlreadyLive(_) => {
                panic!("fixture expected a fresh Prepared MMIO attachment")
            }
            PrepareDeviceMmioOutcome::TerminalReleased => {
                panic!("fixture reused a terminal MMIO mapping key")
            }
        }
    }

    fn released(
        binding: DeviceBinding,
        device: ObjectRef,
        operation: DeviceGatewayOperationId,
    ) -> DeviceReleasedReceipt {
        let grant = PhysicalDeviceStoppedGrant::new(
            binding.physical_device,
            binding.lease,
            binding.lease_epoch,
            binding.resource_revision,
            operation,
        )
        .unwrap();
        DeviceReleasedReceipt::from_hivebase_grant(
            PhysicalDeviceReleasedGrant::new(grant),
            device,
            operation,
        )
        .unwrap()
    }

    fn sealed(driver: ObjectRef) -> SealedCaller {
        SealedCaller {
            process: driver,
            subject: ExecutionSubject::User(UserId::new(8).unwrap()),
            workspace: crate::lifecycle::WorkspaceGeneration {
                workspace: WorkspaceId::new(9).unwrap(),
                generation: 1,
            },
            package_instance: PackageInstanceId::new(7).unwrap(),
            issuer: PermitIssuer::Assembler {
                assembly: AssemblyRevision::new(6).unwrap(),
            },
        }
    }

    fn activation_principal(process: ObjectRef) -> DeviceActivationPrincipal {
        DeviceActivationPrincipal {
            caller: sealed(process),
            lifecycle_epoch: LifecycleEpoch::new(3).unwrap(),
            address_space: AddressSpaceId::new(4, 2).unwrap(),
        }
    }

    fn activation_grant(rights: Rights, depth: u8) -> GrantCeiling {
        GrantCeiling::new(
            GrantBounds::new(rights, Deadline::new(100, 1), 8, depth),
            RevocationStamp::new(12, 3),
        )
    }

    fn boot_device_spec(driver: ObjectRef) -> BootDeviceReservationSpec {
        BootDeviceReservationSpec {
            boot_generation: BootGenerationId::new(7).unwrap(),
            bundle_digest: [0xB0; 32],
            boot_attempt: 3,
            physical_slot_generation: 4,
            trust_policy_epoch: 5,
            source_lease_epoch: 9,
            root_index: 2,
            root_role: RootRoleId::new(3).unwrap(),
            initial_handle_plan_digest: [0x31; 32],
            handle_index: 0,
            symbolic_resource_key: 0xD3,
            platform_resource_digest: [0xD4; 32],
            device_class: DeviceClass::Block,
            isolation: DmaIsolation::NoIommuBounce,
            interface_id: shared::device_gateway::DEVICE_INTERFACE_ID,
            interface_revision: shared::device_gateway::DEVICE_INTERFACE_REVISION,
            activation_policy_revision: 4,
            normal_block_start_lba: 64,
            logical_block_bytes: 512,
            driver,
            driver_lifecycle_epoch: LifecycleEpoch::new(5).unwrap(),
            workspace: WorkspaceId::new(9).unwrap(),
            address_space: AddressSpaceId::new(driver.slot, 3).unwrap(),
            grant_bounds: GrantBounds::new(
                Rights::from_bits(DEVICE_MAP_MMIO.bits() | DEVICE_BIND_DMA.bits()),
                Deadline::new(100, 1),
                8,
                0,
            ),
        }
    }

    #[test]
    fn boot_device_reservation_keeps_one_object_identity_across_source_closure() {
        let driver = process(2);
        let spec = boot_device_spec(driver);
        let mut devices = Devices::new();
        let reserved = devices.reserve_boot_device(spec).unwrap();
        let device = reserved.device();
        assert_eq!(
            devices.current_revocation(device),
            Ok(reserved.grant().revocation)
        );
        assert_eq!(devices.binding(device), Err(KernelStatus::StalePermit));

        let resolution = PhysicalDeviceResolution::new(
            spec.platform_resource_digest,
            PhysicalDeviceId::new(1, 3).unwrap(),
            11,
            spec.device_class,
            spec.isolation,
            spec.interface_revision,
        )
        .unwrap();
        assert!(matches!(
            devices.preflight_boot_activation(device),
            Err(KernelStatus::StalePermit)
        ));
        let table = HandleTable::<2>::new().snapshot_id();
        devices
            .bind_boot_initial_handle_table(device, table)
            .unwrap();
        assert_eq!(devices.preflight_unpublished_return(device), Ok(()));
        devices
            .bind_boot_initial_handle_table(device, table)
            .unwrap();
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(1).unwrap();
        let operation = operations.mint().unwrap();
        let wrong_class = PhysicalDeviceResolution::new(
            spec.platform_resource_digest,
            resolution.physical_device(),
            resolution.resource_revision(),
            DeviceClass::Entropy,
            spec.isolation,
            spec.interface_revision,
        )
        .unwrap();
        assert_eq!(
            devices.bind_boot_activation_attempt(device, operation, wrong_class),
            Err(KernelStatus::StalePermit)
        );
        devices
            .bind_boot_activation_attempt(device, operation, resolution)
            .unwrap();
        assert_eq!(
            devices.preflight_unpublished_return(device),
            Err(KernelStatus::WrongState)
        );
        devices
            .bind_boot_activation_attempt(device, operation, resolution)
            .unwrap();
        assert_eq!(
            devices.release_reference(device),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            devices.clear_aborted_boot_activation_operation(
                device,
                DeviceGatewayOperationId::new(operation.raw() + 1).unwrap(),
            ),
            Err(KernelStatus::StalePermit)
        );

        let prepared = devices.preflight_boot_activation(device).unwrap();
        assert_eq!(
            prepared.reservation.activation_attempt,
            Some(BootDeviceActivationAttempt {
                operation,
                resolution,
            })
        );
        assert_eq!(prepared.slot as u32, device.slot);
        assert_eq!(prepared.generation, device.generation);
        let grant = PhysicalDeviceLeaseGrant::new(
            resolution.physical_device(),
            DeviceLeaseId::new(4, 1).unwrap(),
            7,
            resolution.resource_revision(),
            resolution.class(),
            resolution.isolation(),
            WorkspaceResourceIdentity::new(9, 1).unwrap(),
            resolution.interface_revision(),
            [
                DeviceWindowGrant::new(0, 2, true).unwrap(),
                DeviceWindowGrant::unused(),
                DeviceWindowGrant::unused(),
                DeviceWindowGrant::unused(),
            ],
        )
        .unwrap();
        let receipt = DeviceLeaseReceipt::from_gateway_grant(
            grant,
            spec.driver,
            spec.driver_lifecycle_epoch,
            spec.workspace,
            spec.address_space,
            spec.interface_revision,
            reserved.grant().revocation,
        )
        .unwrap();
        assert_eq!(devices.commit_boot_activation(prepared, receipt), device);
        assert_eq!(
            devices.preflight_unpublished_return(device),
            Err(KernelStatus::WrongState)
        );
        let binding = devices.binding(device).unwrap();
        assert_eq!(binding.physical_device, resolution.physical_device());
        assert_eq!(binding.driver, driver);
        assert_eq!(
            devices.current_revocation(device),
            Ok(reserved.grant().revocation)
        );
        let mut waits = WaitCore::<1, 1, 1>::new();
        let plan = devices
            .preflight_boot_interrupt_wait_source(&waits, device)
            .unwrap();
        let source = devices.commit_boot_interrupt_wait_source(&mut waits, plan);
        waits.publish_readiness(source, 1).unwrap();
        assert!(matches!(
            devices.preflight_boot_interrupt_wait_source(&waits, device),
            Err(KernelStatus::StalePermit)
        ));
        // A retained facet must prove its exact source is still live. Slot reuse cannot turn an
        // old facet into a successful AlreadyCompleted replay.
        waits.destroy_source(source).unwrap();
        let replacement = waits.create_source().unwrap();
        assert_eq!(replacement.slot, source.slot);
        assert_ne!(replacement.generation, source.generation);
        assert!(matches!(
            devices.preflight_boot_interrupt_wait_source(&waits, device),
            Err(KernelStatus::StaleHandle)
        ));
    }

    #[test]
    fn unpublished_boot_device_release_advances_object_generation() {
        let driver = process(2);
        let spec = boot_device_spec(driver);
        let mut devices = Devices::new();
        let first = devices.reserve_boot_device(spec).unwrap().device();
        let table = HandleTable::<1>::new().snapshot_id();
        devices
            .bind_boot_initial_handle_table(first, table)
            .unwrap();
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(1).unwrap();
        let operation = operations.mint().unwrap();
        devices
            .bind_boot_activation_attempt(
                first,
                operation,
                PhysicalDeviceResolution::new(
                    spec.platform_resource_digest,
                    PhysicalDeviceId::new(1, 3).unwrap(),
                    11,
                    spec.device_class,
                    spec.isolation,
                    spec.interface_revision,
                )
                .unwrap(),
            )
            .unwrap();
        devices
            .clear_aborted_boot_activation_operation(first, operation)
            .unwrap();
        devices.release(first);
        let second = devices.reserve_boot_device(spec).unwrap().device();
        assert_eq!(second.slot, first.slot);
        assert_eq!(second.generation, first.generation + 1);
        assert_eq!(
            devices.current_revocation(first),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn activation_permit_is_exact_one_shot_and_recycles_by_generation() {
        let service = process(1);
        let driver = process(2);
        let policy =
            DeviceActivationPolicyReceipt::from_trusted_policy(activation_principal(service), 7)
                .unwrap();
        let physical = PhysicalDeviceId::new(3, 4).unwrap();
        let mut permits = DeviceActivationPermitArena::<1>::new();
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(41).unwrap();
        let permit = permits
            .seal(
                &mut operations,
                policy,
                activation_principal(driver),
                physical,
                1,
                activation_grant(DEVICE_CONTROL, 0),
            )
            .unwrap();
        let prepared = permits.prepared(permit, service).unwrap();
        assert_eq!(prepared.driver.caller.process, driver);
        assert_eq!(prepared.physical_device, physical);
        assert_eq!(prepared.gateway_operation.raw(), 41);
        assert!(matches!(
            permits.prepared(permit, process(9)),
            Err(KernelStatus::OperationDenied)
        ));

        let outcome = DeviceActivationOutcome {
            device: ObjectRef::new(HandleType::Device, 0, 1).unwrap(),
            handle: RawHandle::new(0, 1, HandleType::Device).unwrap(),
            lease: DeviceLeaseId::new(5, 6).unwrap(),
            lease_epoch: 9,
            policy_revision: 7,
            gateway_operation: prepared.gateway_operation,
        };
        permits.commit(permit, outcome);
        assert_eq!(permits.consumed(permit), Ok(outcome));
        assert!(matches!(
            permits.prepared(permit, service),
            Err(KernelStatus::AlreadyCompleted)
        ));
        permits.close(permit).unwrap();
        assert_eq!(permits.consumed(permit), Err(KernelStatus::StaleHandle));

        let next_policy =
            DeviceActivationPolicyReceipt::from_trusted_policy(activation_principal(service), 7)
                .unwrap();
        let next = permits
            .seal(
                &mut operations,
                next_policy,
                activation_principal(driver),
                physical,
                1,
                activation_grant(DEVICE_CONTROL, 0),
            )
            .unwrap();
        assert_ne!(next, permit);
        assert_eq!(
            permits
                .prepared(next, service)
                .unwrap()
                .gateway_operation
                .raw(),
            42
        );
        permits.abort(next).unwrap();
        permits.abort(next).unwrap();
        permits.close(next).unwrap();
    }

    #[test]
    fn activation_permit_rejects_unknown_rights_and_transferable_device_grants() {
        let service = process(1);
        let driver = process(2);
        let unknown_rights_policy =
            DeviceActivationPolicyReceipt::from_trusted_policy(activation_principal(service), 7)
                .unwrap();
        let physical = PhysicalDeviceId::new(3, 4).unwrap();
        let mut permits = DeviceActivationPermitArena::<2>::new();
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(9).unwrap();
        assert!(matches!(
            permits.seal(
                &mut operations,
                unknown_rights_policy,
                activation_principal(driver),
                physical,
                1,
                activation_grant(Rights::from_bits(1 << 63), 0),
            ),
            Err(KernelStatus::InvalidDescriptor)
        ));
        let transferable_policy =
            DeviceActivationPolicyReceipt::from_trusted_policy(activation_principal(service), 7)
                .unwrap();
        assert!(matches!(
            permits.seal(
                &mut operations,
                transferable_policy,
                activation_principal(driver),
                physical,
                1,
                activation_grant(DEVICE_MAP_MMIO, 1),
            ),
            Err(KernelStatus::InvalidDescriptor)
        ));
        let valid_policy =
            DeviceActivationPolicyReceipt::from_trusted_policy(activation_principal(service), 7)
                .unwrap();
        let permit = permits
            .seal(
                &mut operations,
                valid_policy,
                activation_principal(driver),
                physical,
                1,
                activation_grant(DEVICE_CONTROL, 0),
            )
            .unwrap();
        assert_eq!(
            permits
                .prepared(permit, service)
                .unwrap()
                .gateway_operation
                .raw(),
            9
        );
    }

    #[test]
    fn device_gateway_operation_namespace_never_wraps() {
        assert!(DeviceGatewayOperationAuthority::from_floor_for_test(0).is_none());
        let mut operations =
            DeviceGatewayOperationAuthority::from_floor_for_test(u64::MAX).unwrap();
        assert_eq!(operations.mint().unwrap().raw(), u64::MAX);
        assert_eq!(operations.mint(), Err(KernelStatus::ResourceExhausted));
    }

    fn pin(driver: ObjectRef, kind: PinnedDmaKind) -> PinnedDmaBufferReceipt {
        PinnedDmaBufferReceipt::from_mm_pin_authority(
            DmaPinId::new(2, 4).unwrap(),
            BootGenerationId::new(1).unwrap(),
            1,
            DmaWindowProfileKey::new(1).unwrap(),
            MemoryObjectId {
                slot: 8,
                generation: 2,
            },
            driver,
            WorkspaceId::new(9).unwrap(),
            SecurityScopeId::new(10).unwrap(),
            MemorySecurityClass::Ordinary,
            0,
            DEVICE_PAGE_SIZE * 2,
            kind,
            DmaDirection::Bidirectional,
        )
        .unwrap()
    }

    fn pin_use(device: ObjectRef, request: DeviceDmaRequest) -> PreparedDmaPinUse {
        PreparedDmaPinUse {
            pin: request.pin.pin,
            receipt: request.pin,
            backing: DmaBackingPinId::new(request.pin.pin.slot, request.pin.pin.generation)
                .unwrap(),
            use_claim: DmaPinUse {
                device,
                binding_key: request.binding_key,
                object_offset: request
                    .pin
                    .object_offset
                    .checked_add(request.buffer_offset)
                    .unwrap(),
                length: request.length,
                direction: request.direction,
            },
            fresh: true,
        }
    }

    fn resident_dma_pages(
        share: PageShareMode,
    ) -> (
        ResidentPageAuthority<4, 2>,
        MemoryObjectId,
        [crate::vm::ResolvedResidentPage; 2],
    ) {
        let object = MemoryObjectId {
            slot: 20,
            generation: 3,
        };
        let workspace = WorkspaceId::new(9).unwrap();
        let scope = SecurityScopeId::new(10).unwrap();
        let mut authority = ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let mut resolved = [crate::vm::ResolvedResidentPage::for_test(1); 2];
        for (index, output) in resolved.iter_mut().enumerate() {
            let receipt = ResidentBackingReceipt::from_hivebase(
                workspace,
                WorkspaceResourceIdentity::new(9, 1).unwrap(),
                0x2000_0000 + index as u64 * DEVICE_PAGE_SIZE,
                ResidentPageSource::OwnedInitialized,
                100 + index as u64,
            )
            .unwrap();
            *output = authority
                .register_backing(
                    receipt,
                    object,
                    index as u64,
                    share,
                    MemorySecurityClass::Ordinary,
                    scope,
                )
                .unwrap()
                .0;
        }
        (authority, object, resolved)
    }

    fn pin_plan(
        driver: ObjectRef,
        object: MemoryObjectId,
        kind: PinnedDmaKind,
        direction: DmaDirection,
    ) -> MmDmaPinPlan {
        pin_plan_with_identity(driver, object, kind, direction, 1, 1)
    }

    fn pin_plan_with_identity(
        driver: ObjectRef,
        object: MemoryObjectId,
        kind: PinnedDmaKind,
        direction: DmaDirection,
        request_id: u64,
        profile_key: u64,
    ) -> MmDmaPinPlan {
        MmDmaPinPlan::for_test(
            BootGenerationId::new(1).unwrap(),
            request_id,
            DmaWindowProfileKey::new(profile_key).unwrap(),
            WorkspaceResourceIdentity::new(9, 1).unwrap(),
            object,
            driver,
            WorkspaceId::new(9).unwrap(),
            SecurityScopeId::new(10).unwrap(),
            MemorySecurityClass::Ordinary,
            0,
            2 * DEVICE_PAGE_SIZE,
            kind,
            direction,
        )
        .unwrap()
    }

    #[test]
    fn dma_pin_resume_identity_binds_security_class() {
        let driver = process(1);
        let plan = pin_plan(
            driver,
            MemoryObjectId {
                slot: 8,
                generation: 2,
            },
            PinnedDmaKind::DriverPrivateBounce,
            DmaDirection::Bidirectional,
        );
        let receipt = pin(driver, PinnedDmaKind::DriverPrivateBounce);
        let record = DmaPinRecord {
            receipt,
            hivebase_workspace: WorkspaceResourceIdentity::new(9, 1).unwrap(),
            backing: None,
            pin_operation: None,
            page_set_digest: [0; 32],
            page_count: 0,
            pages: [None; MAX_RESIDENT_DMA_PIN_PAGES],
            prepared_use: None,
            attached_use: None,
        };
        assert!(dma_pin_record_matches_plan(&record, plan, &[]));

        let mut drifted = record;
        drifted.receipt.security_class = MemorySecurityClass::SystemSecret;
        assert!(!dma_pin_record_matches_plan(&drifted, plan, &[]));
    }

    #[derive(Default)]
    struct FakeDmaBackingGateway {
        prepared: Option<DmaBackingPinGrant>,
        live: Option<DmaBackingPinGrant>,
        unpinned: Option<DmaBackingUnpinGrant>,
        malformed_page_count: bool,
        fail_prepare_once: bool,
        fail_commit_once: bool,
        terminal_aborted: bool,
        fail_release_once: bool,
        last_pin_operation: Option<DeviceGatewayOperationId>,
        last_unpin_operation: Option<DeviceGatewayOperationId>,
        quarantined: Option<DmaBackingPinId>,
    }

    impl crate::device_gateway::DmaBackingPinGateway for FakeDmaBackingGateway {
        type Prepared = DmaBackingPinId;

        fn prepare(
            &mut self,
            request: &crate::device_gateway::DmaBackingPinGatewayRequest,
        ) -> Result<crate::device_gateway::PreparedDmaBackingOutcome<Self::Prepared>, KernelStatus>
        {
            for index in 0..request.page_count() {
                assert!(request.page(index).is_some());
            }
            match self.last_pin_operation {
                None => self.last_pin_operation = Some(request.operation()),
                Some(found) => assert_eq!(found, request.operation()),
            }
            if self.fail_prepare_once {
                self.fail_prepare_once = false;
                return Err(KernelStatus::ProviderDead);
            }
            if self.terminal_aborted {
                return Ok(crate::device_gateway::PreparedDmaBackingOutcome::TerminalAborted);
            }
            if let Some(grant) = self.live {
                if grant.workspace() == request.workspace()
                    && grant.operation() == request.operation()
                    && grant.page_count() as usize == request.page_count()
                    && grant.page_set_digest() == request.page_set_digest()
                {
                    return Ok(
                        crate::device_gateway::PreparedDmaBackingOutcome::AlreadyCommitted(grant),
                    );
                }
            }
            let backing = DmaBackingPinId::new(4, 1).unwrap();
            let grant = DmaBackingPinGrant::new(
                backing,
                request.workspace(),
                request.page_count() as u16,
                request.page_set_digest(),
                request.kind(),
                request.allowed_direction(),
                request.operation(),
            )
            .unwrap();
            self.prepared = Some(grant);
            Ok(crate::device_gateway::PreparedDmaBackingOutcome::Prepared(
                backing,
            ))
        }

        fn commit(&mut self, prepared: Self::Prepared) -> Result<DmaBackingPinGrant, KernelStatus> {
            let grant = self.prepared.take().ok_or(KernelStatus::StalePermit)?;
            if grant.backing() != prepared {
                return Err(KernelStatus::StalePermit);
            }
            if self.fail_commit_once {
                self.fail_commit_once = false;
                self.live = Some(grant);
                return Err(KernelStatus::ProviderDead);
            }
            let grant = if self.malformed_page_count {
                DmaBackingPinGrant::new(
                    grant.backing(),
                    grant.workspace(),
                    1,
                    grant.page_set_digest(),
                    grant.kind(),
                    grant.allowed_direction(),
                    grant.operation(),
                )
                .unwrap()
            } else {
                grant
            };
            self.live = Some(grant);
            Ok(grant)
        }

        fn abort(&mut self, prepared: Self::Prepared) -> Result<(), KernelStatus> {
            if self
                .prepared
                .is_some_and(|grant| grant.backing() == prepared)
            {
                self.prepared = None;
                Ok(())
            } else {
                Err(KernelStatus::StalePermit)
            }
        }

        fn quarantine(&mut self, backing: DmaBackingPinId) {
            self.quarantined = Some(backing);
        }

        fn unpin(
            &mut self,
            request: DmaBackingUnpinRequest,
        ) -> Result<DmaBackingUnpinGrant, KernelStatus> {
            match self.last_unpin_operation {
                None => self.last_unpin_operation = Some(request.unpin_operation()),
                Some(found) => assert_eq!(found, request.unpin_operation()),
            }
            if let Some(grant) = self.unpinned {
                if grant.backing() == request.backing()
                    && grant.unpin_operation() == request.unpin_operation()
                {
                    return Ok(grant);
                }
            }
            let live = self.live.ok_or(KernelStatus::StalePermit)?;
            if live.backing() != request.backing()
                || live.workspace() != request.hivebase_workspace()
                || live.page_set_digest() != request.page_set_digest()
                || live.operation() != request.pin_operation()
            {
                return Err(KernelStatus::StalePermit);
            }
            let grant = DmaBackingUnpinGrant::new(
                live.backing(),
                live.workspace(),
                live.page_set_digest(),
                live.operation(),
                request.unpin_operation(),
            )
            .unwrap();
            self.unpinned = Some(grant);
            Ok(grant)
        }

        fn release(&mut self, grant: DmaBackingUnpinGrant) -> Result<(), KernelStatus> {
            if self.fail_release_once {
                self.fail_release_once = false;
                return Err(KernelStatus::ProviderDead);
            }
            if self.unpinned == Some(grant) {
                self.unpinned = None;
                self.live = None;
                Ok(())
            } else {
                Err(KernelStatus::StalePermit)
            }
        }
    }

    #[derive(Clone, Copy)]
    struct FakePreparedDmaDevice(DmaDeviceBindingId);

    struct FakeDmaDeviceGateway {
        lease: DeviceLeaseId,
        workspace: WorkspaceResourceIdentity,
        prepared: Option<DmaDeviceBindingGrant>,
        live: Option<DmaDeviceBindingGrant>,
        unmapped: Option<DmaDeviceUnmapReceipt>,
        last_mapping_operation: Option<DeviceGatewayOperationId>,
        last_unmap_operation: Option<DeviceGatewayOperationId>,
        commit_effect_then_error_once: bool,
        fail_release_once: bool,
        quarantined: Option<DmaDeviceBindingId>,
    }

    impl FakeDmaDeviceGateway {
        fn new(binding: DeviceBinding) -> Self {
            Self {
                lease: binding.lease,
                workspace: binding.hivebase_workspace,
                prepared: None,
                live: None,
                unmapped: None,
                last_mapping_operation: None,
                last_unmap_operation: None,
                commit_effect_then_error_once: false,
                fail_release_once: false,
                quarantined: None,
            }
        }
    }

    impl crate::device_gateway::DmaDeviceBindingGateway for FakeDmaDeviceGateway {
        type Prepared = FakePreparedDmaDevice;

        fn prepare(
            &mut self,
            lease: DeviceLeaseId,
            workspace: WorkspaceResourceIdentity,
            backing: DmaBackingPinId,
            backing_offset: u64,
            length: u64,
            direction: DmaDirection,
            _binding_key: u64,
            operation: DeviceGatewayOperationId,
        ) -> Result<
            crate::device_gateway::PreparedDmaDeviceBindingOutcome<Self::Prepared>,
            KernelStatus,
        > {
            assert_eq!(lease, self.lease);
            assert_eq!(workspace, self.workspace);
            match self.last_mapping_operation {
                None => self.last_mapping_operation = Some(operation),
                Some(found) => assert_eq!(found, operation),
            }
            if let Some(grant) = self.live {
                if grant.lease() == lease
                    && grant.workspace() == workspace
                    && grant.backing() == backing
                    && grant.backing_offset() == backing_offset
                    && grant.length() == length
                    && grant.direction() == direction
                    && grant.mapping_operation() == operation
                {
                    return Ok(
                        crate::device_gateway::PreparedDmaDeviceBindingOutcome::AlreadyCommitted(
                            grant,
                        ),
                    );
                }
            }
            if self
                .unmapped
                .is_some_and(|receipt| receipt.mapping_operation() == operation)
            {
                return Ok(crate::device_gateway::PreparedDmaDeviceBindingOutcome::TerminalAborted);
            }
            let binding = DmaDeviceBindingId::new(7, 1).unwrap();
            let grant = DmaDeviceBindingGrant::new(
                binding,
                lease,
                7,
                workspace,
                backing,
                backing_offset,
                length,
                direction,
                operation,
                DmaDeviceAddress::new(0xA000_0000).unwrap(),
            )
            .unwrap();
            self.prepared = Some(grant);
            Ok(
                crate::device_gateway::PreparedDmaDeviceBindingOutcome::Prepared(
                    FakePreparedDmaDevice(binding),
                ),
            )
        }

        fn commit(
            &mut self,
            prepared: Self::Prepared,
        ) -> Result<DmaDeviceBindingGrant, KernelStatus> {
            let grant = self.prepared.take().ok_or(KernelStatus::StalePermit)?;
            if grant.binding() != prepared.0 {
                return Err(KernelStatus::StalePermit);
            }
            self.live = Some(grant);
            if self.commit_effect_then_error_once {
                self.commit_effect_then_error_once = false;
                Err(KernelStatus::ProviderDead)
            } else {
                Ok(grant)
            }
        }

        fn abort(&mut self, prepared: Self::Prepared) -> Result<(), KernelStatus> {
            if self
                .prepared
                .is_some_and(|grant| grant.binding() == prepared.0)
            {
                self.prepared = None;
                Ok(())
            } else {
                Err(KernelStatus::StalePermit)
            }
        }

        fn quarantine(&mut self, binding: DmaDeviceBindingId) {
            self.quarantined = Some(binding);
        }

        fn unmap(
            &mut self,
            binding: DmaDeviceBindingId,
            operation: DeviceGatewayOperationId,
        ) -> Result<DmaDeviceUnmapReceipt, KernelStatus> {
            match self.last_unmap_operation {
                None => self.last_unmap_operation = Some(operation),
                Some(found) => assert_eq!(found, operation),
            }
            if let Some(receipt) = self.unmapped {
                if receipt.binding() == binding && receipt.unmap_operation() == operation {
                    return Ok(receipt);
                }
            }
            let grant = self.live.ok_or(KernelStatus::StalePermit)?;
            if grant.binding() != binding {
                return Err(KernelStatus::StalePermit);
            }
            let receipt = DmaDeviceUnmapReceipt::new(
                binding,
                grant.lease(),
                grant.lease_epoch(),
                grant.backing(),
                grant.mapping_operation(),
                operation,
            )
            .unwrap();
            self.unmapped = Some(receipt);
            Ok(receipt)
        }

        fn release(&mut self, receipt: DmaDeviceUnmapReceipt) -> Result<(), KernelStatus> {
            if self.fail_release_once {
                self.fail_release_once = false;
                return Err(KernelStatus::ProviderDead);
            }
            if self.unmapped != Some(receipt) {
                return Err(KernelStatus::StalePermit);
            }
            self.live = None;
            Ok(())
        }
    }

    fn commit(devices: &mut Devices, device: ObjectRef, id: DeviceAttachmentId) {
        let binding = devices.binding(device).unwrap();
        if id.kind == DeviceAttachmentKind::Mmio {
            let operation = DeviceGatewayOperationId::new(50).unwrap();
            devices.bind_prepared_mmio_operation(id, operation).unwrap();
            let grant = DeviceMmioApertureGrant::new(
                DeviceApertureId::new(id.slot, id.generation).unwrap(),
                binding.lease,
                binding.lease_epoch,
                binding.hivebase_workspace,
                operation,
                0x3000_0000,
                1,
                true,
            )
            .unwrap();
            devices.bind_prepared_mmio_aperture(id, grant).unwrap();
        }
        devices
            .commit_attachment(
                id,
                DeviceAttachmentCommitReceipt::from_trusted_composite(
                    id,
                    device,
                    binding.lease,
                    binding.lease_epoch,
                ),
            )
            .unwrap();
    }

    fn detach(devices: &mut Devices, device: ObjectRef, id: DeviceAttachmentId) {
        let binding = devices.binding(device).unwrap();
        let receipt = if id.kind == DeviceAttachmentKind::Mmio {
            let attachment = devices.live_mmio_attachment(id).unwrap();
            let mapping = attachment.mapping_operation.unwrap();
            let mut operations =
                DeviceGatewayOperationAuthority::from_floor_for_test(mapping.raw() + 1).unwrap();
            let unmap = devices
                .prepare_mmio_unmap_operation(id, &mut operations)
                .unwrap();
            let hs_receipt = DeviceMmioUnmapReceipt::new(
                attachment.aperture.unwrap(),
                binding.lease,
                binding.lease_epoch,
                mapping,
                unmap,
            )
            .unwrap();
            DeviceAttachmentDetachReceipt::from_trusted_mmio_composite(id, device, hs_receipt)
        } else {
            DeviceAttachmentDetachReceipt::from_trusted_composite(
                id,
                device,
                binding.lease,
                binding.lease_epoch,
            )
        };
        devices.detach_attachment(id, receipt).unwrap();
    }

    #[test]
    fn mmio_requires_exact_driver_as_window_and_commit_receipt() {
        let driver = process(1);
        let mut devices = Devices::new();
        let device = devices
            .mint(receipt(driver, DmaIsolation::NoIommuBounce, 1))
            .unwrap();
        assert_eq!(devices.permits_mmio_layout(device, DEVICE_PAGE_SIZE, true), Ok(()));
        assert_eq!(devices.permits_mmio_layout(device, DEVICE_PAGE_SIZE * 3, true),
            Err(KernelStatus::OperationDenied));
        assert_eq!(devices.permits_mmio_layout(device, 0, false),
            Err(KernelStatus::OperationDenied));
        let id = devices
            .prepare_mmio(device, sealed(driver), mmio_request(driver))
            .map(prepared_mmio)
            .unwrap();

        let mut duplicate = mmio_request(driver);
        duplicate.gva += DEVICE_PAGE_SIZE;
        assert_eq!(
            devices.prepare_mmio(device, sealed(driver), duplicate),
            Err(KernelStatus::StalePermit)
        );
        let binding = devices.binding(device).unwrap();
        let wrong = DeviceAttachmentCommitReceipt::from_trusted_composite(
            id,
            device,
            DeviceLeaseId::new(99, 1).unwrap(),
            binding.lease_epoch,
        );
        assert_eq!(
            devices.commit_attachment(id, wrong),
            Err(KernelStatus::StalePermit)
        );
        commit(&mut devices, device, id);
        assert_eq!(
            devices.commit_attachment(
                id,
                DeviceAttachmentCommitReceipt::from_trusted_composite(
                    id,
                    device,
                    binding.lease,
                    binding.lease_epoch,
                )
            ),
            Err(KernelStatus::AlreadyCompleted)
        );
    }

    #[test]
    fn cross_driver_and_window_escape_are_denied_without_reservation() {
        let driver = process(1);
        let mut devices = Devices::new();
        let device = devices
            .mint(receipt(driver, DmaIsolation::NoIommuBounce, 1))
            .unwrap();
        let mut request = mmio_request(process(2));
        request.address_space = AddressSpaceId::new(driver.slot, 3).unwrap();
        assert_eq!(
            devices.prepare_mmio(device, sealed(process(2)), request),
            Err(KernelStatus::OperationDenied)
        );
        let mut escape = mmio_request(driver);
        escape.window_offset = DEVICE_PAGE_SIZE * 2;
        assert_eq!(
            devices.prepare_mmio(device, sealed(driver), escape),
            Err(KernelStatus::OperationDenied)
        );
        assert!(devices
            .prepare_mmio(device, sealed(driver), mmio_request(driver))
            .is_ok());
    }

    #[test]
    fn no_iommu_accepts_only_driver_private_bounce() {
        let driver = process(1);
        let mut devices = Devices::new();
        let device = devices
            .mint(receipt(driver, DmaIsolation::NoIommuBounce, 1))
            .unwrap();
        let transferred = DeviceDmaRequest {
            pin: pin(driver, PinnedDmaKind::TransferredBuffer),
            binding_key: 1,
            buffer_offset: 0,
            length: DEVICE_PAGE_SIZE,
            direction: DmaDirection::DeviceWrites,
        };
        assert_eq!(
            devices.prepare_dma(device, sealed(driver), &pin_use(device, transferred)),
            Err(KernelStatus::OperationDenied)
        );
        let bounce = DeviceDmaRequest {
            pin: pin(driver, PinnedDmaKind::DriverPrivateBounce),
            ..transferred
        };
        assert!(devices
            .prepare_dma(device, sealed(driver), &pin_use(device, bounce))
            .is_ok());
    }

    #[test]
    fn iommu_still_requires_exact_custodian_and_range() {
        let driver = process(1);
        let mut devices = Devices::new();
        let device = devices
            .mint(receipt(driver, DmaIsolation::IommuDomain, 1))
            .unwrap();
        let mut request = DeviceDmaRequest {
            pin: pin(driver, PinnedDmaKind::TransferredBuffer),
            binding_key: 1,
            buffer_offset: 0,
            length: DEVICE_PAGE_SIZE,
            direction: DmaDirection::Bidirectional,
        };
        request.pin.custodian = process(2);
        assert_eq!(
            devices.prepare_dma(device, sealed(driver), &pin_use(device, request)),
            Err(KernelStatus::OperationDenied)
        );
        request.pin = pin(driver, PinnedDmaKind::TransferredBuffer);
        request.length = DEVICE_PAGE_SIZE * 3;
        assert_eq!(
            devices.prepare_dma(device, sealed(driver), &pin_use(device, request)),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn dma_binding_keys_are_monotone_within_one_device_generation() {
        let driver = process(1);
        let mut devices = Devices::new();
        let device = devices
            .mint(receipt(driver, DmaIsolation::IommuDomain, 1))
            .unwrap();
        let mut first = DeviceDmaRequest {
            pin: pin(driver, PinnedDmaKind::TransferredBuffer),
            binding_key: 55,
            buffer_offset: 0,
            length: DEVICE_PAGE_SIZE,
            direction: DmaDirection::DeviceWrites,
        };
        let (first_id, operation) = devices
            .prepare_dma(device, sealed(driver), &pin_use(device, first))
            .unwrap();
        assert_eq!(operation, None);
        assert_eq!(
            devices.prepare_dma(
                device,
                sealed(driver),
                &pin_use(
                    device,
                    DeviceDmaRequest {
                        binding_key: 0,
                        ..first
                    }
                )
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            devices.prepare_dma(device, sealed(driver), &pin_use(device, first)),
            Ok((first_id, None))
        );

        let mut second = first;
        second.pin.pin = DmaPinId::new(3, 4).unwrap();
        let mut drift = first;
        drift.buffer_offset = DEVICE_PAGE_SIZE;
        for request in [
            second,
            drift,
            DeviceDmaRequest {
                binding_key: 54,
                ..second
            },
        ] {
            assert_eq!(
                devices.prepare_dma(device, sealed(driver), &pin_use(device, request)),
                Err(KernelStatus::StalePermit)
            );
        }
        second.binding_key = 56;
        let (second_id, _) = devices
            .prepare_dma(device, sealed(driver), &pin_use(device, second))
            .unwrap();
        let mapping_operation = DeviceGatewayOperationId::new(10).unwrap();
        devices
            .bind_prepared_dma_operation(second_id, mapping_operation)
            .unwrap();
        devices
            .abort_prepared_dma_terminal(second_id, mapping_operation)
            .unwrap();
        assert_eq!(
            devices.prepare_dma(device, sealed(driver), &pin_use(device, second)),
            Err(KernelStatus::StalePermit)
        );
        second.binding_key = u64::MAX;
        let (max_id, _) = devices
            .prepare_dma(device, sealed(driver), &pin_use(device, second))
            .unwrap();
        devices.abort_attachment(max_id).unwrap();
        second.binding_key = u64::MAX - 1;
        assert_eq!(
            devices.prepare_dma(device, sealed(driver), &pin_use(device, second)),
            Err(KernelStatus::StalePermit)
        );
        // Exact Prepared replay remains available even after a later key raised the floor.
        assert_eq!(
            devices.prepare_dma(device, sealed(driver), &pin_use(device, first)),
            Ok((first_id, None))
        );

        devices.abort_attachment(first_id).unwrap();
        let exit = ExitOperationId::new(90).unwrap();
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(100).unwrap();
        let revoke = devices
            .begin_device_revoke(device, driver, exit, &mut operations)
            .unwrap();
        let binding = devices.binding(device).unwrap();
        devices
            .record_device_released(device, released(binding, device, revoke.operation))
            .unwrap();
        let reclaim = devices.finish_driver_revoke(driver, exit).unwrap();
        devices.preflight_driver_reclaim(reclaim).unwrap();
        crate::completion_record::assert_device_observation(reclaim);
        devices.commit_driver_reclaim(reclaim);
        devices.release(device);
        let replacement = devices
            .mint(receipt(driver, DmaIsolation::IommuDomain, 2))
            .unwrap();
        assert_eq!(replacement.slot, device.slot);
        assert_ne!(replacement.generation, device.generation);
        assert_eq!(
            devices.prepare_dma(device, sealed(driver), &pin_use(device, first)),
            Err(KernelStatus::StaleHandle)
        );
        first.binding_key = 1;
        assert!(devices
            .prepare_dma(replacement, sealed(driver), &pin_use(replacement, first))
            .is_ok());
    }

    #[test]
    fn dma_pin_is_live_resolved_single_device_and_reverse_ordered() {
        let driver = process(1);
        let (mut resident, object, resolved) = resident_dma_pages(PageShareMode::WriteTransferred);
        let mut pins = DmaPinAuthority::<2>::new();
        let reversed = [resolved[1], resolved[0]];
        assert!(matches!(
            pins.prepare_pin(
                pin_plan(
                    driver,
                    object,
                    PinnedDmaKind::TransferredBuffer,
                    DmaDirection::DeviceWrites,
                ),
                &reversed,
                &mut resident,
            ),
            Err(KernelStatus::OperationDenied)
        ));
        let mut backing_gateway = FakeDmaBackingGateway::default();
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(200).unwrap();
        let live = crate::device_gateway::pin_dma_buffer(
            &mut backing_gateway,
            &mut pins,
            &mut resident,
            &mut operations,
            pin_plan(
                driver,
                object,
                PinnedDmaKind::TransferredBuffer,
                DmaDirection::DeviceWrites,
            ),
            &resolved,
        )
        .unwrap();
        let pin = live.pin;

        // Published pin keeps the exact resident generations non-recyclable.
        let scrub = ScrubbedResidentReceipt::from_hivebase(resolved[0].resident_id(), 100).unwrap();
        assert!(matches!(
            resident.prepare_recycle(resolved[0].resident_id(), &scrub),
            Err(KernelStatus::OperationDenied)
        ));
        assert!(matches!(
            pins.prepare_pin(
                pin_plan(
                    driver,
                    object,
                    PinnedDmaKind::TransferredBuffer,
                    DmaDirection::DeviceWrites,
                ),
                &resolved,
                &mut resident,
            ),
            Err(KernelStatus::OperationDenied)
        ));

        let mut devices = Devices::new();
        let device = devices
            .mint(receipt(driver, DmaIsolation::IommuDomain, 1))
            .unwrap();
        let denied_direction = DeviceDmaRequest {
            pin: live,
            binding_key: 1,
            buffer_offset: 0,
            length: DEVICE_PAGE_SIZE,
            direction: DmaDirection::DeviceReads,
        };
        assert!(matches!(
            pins.prepare_device_use(device, denied_direction),
            Err(KernelStatus::OperationDenied)
        ));
        let request = DeviceDmaRequest {
            direction: DmaDirection::DeviceWrites,
            ..denied_direction
        };
        let binding = devices.binding(device).unwrap();
        let mut dma_gateway = FakeDmaDeviceGateway::new(binding);
        dma_gateway.commit_effect_then_error_once = true;
        assert_eq!(
            crate::device_gateway::map_device_dma(
                &mut dma_gateway,
                &mut pins,
                &mut devices,
                &mut operations,
                sealed(driver),
                device,
                request,
            ),
            Err(KernelStatus::ProviderDead)
        );
        let saved_operation = dma_gateway.last_mapping_operation.unwrap();
        let mapped = crate::device_gateway::map_device_dma(
            &mut dma_gateway,
            &mut pins,
            &mut devices,
            &mut operations,
            sealed(driver),
            device,
            request,
        )
        .unwrap();
        assert_eq!(dma_gateway.last_mapping_operation, Some(saved_operation));
        let attachment = mapped.attachment;
        let dma_binding = mapped.binding;
        assert_eq!(mapped.device_address.raw(), 0xA000_0000);
        assert_eq!(
            devices.live_dma_attachment(attachment).unwrap().dma_binding,
            Some(dma_binding)
        );
        assert!(matches!(
            pins.preflight_device_use(
                device,
                DeviceDmaRequest {
                    buffer_offset: DEVICE_PAGE_SIZE,
                    ..request
                }
            ),
            Err(KernelStatus::StalePermit)
        ));
        assert_eq!(
            pins.begin_unpin(pin, &mut operations),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            pins.preflight_custodian_unpin(pin, BootGenerationId::new(1).unwrap(), driver),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            pins.custodian_pin_to_reclaim(BootGenerationId::new(1).unwrap(), driver),
            Ok(Some(pin))
        );
        assert_eq!(
            pins.custodian_pin_to_reclaim(BootGenerationId::new(1).unwrap(), process(2)),
            Ok(None)
        );

        // The selector scans the complete journal: a later same-custodian record from another
        // boot generation poisons the result, while an unrelated custodian remains invisible.
        let spare = (pin.slot as usize + 1) % pins.slots.len();
        let saved_spare = pins.slots[spare];
        let mut later = match pins.slots[pin.slot as usize] {
            DmaPinSlot::Live { record, .. } => record,
            _ => unreachable!(),
        };
        later.receipt.boot_generation = BootGenerationId::new(2).unwrap();
        pins.slots[spare] = DmaPinSlot::Live {
            generation: 1,
            record: later,
        };
        assert_eq!(
            pins.custodian_pin_to_reclaim(BootGenerationId::new(1).unwrap(), driver),
            Err(KernelStatus::StalePermit)
        );
        later.receipt.custodian = process(2);
        pins.slots[spare] = DmaPinSlot::Live {
            generation: 1,
            record: later,
        };
        assert_eq!(
            pins.custodian_pin_to_reclaim(BootGenerationId::new(1).unwrap(), driver),
            Ok(Some(pin))
        );
        later.receipt.custodian = driver;
        later.receipt.boot_generation = BootGenerationId::new(1).unwrap();
        pins.slots[spare] = DmaPinSlot::Prepared {
            generation: 1,
            record: later,
        };
        assert_eq!(
            pins.custodian_pin_to_reclaim(BootGenerationId::new(1).unwrap(), driver),
            Err(KernelStatus::StalePermit)
        );
        pins.slots[spare] = saved_spare;

        // Device teardown needs the exact DMA binding/unmap operation; generic detach is denied.
        assert_eq!(
            devices.detach_attachment(
                attachment,
                DeviceAttachmentDetachReceipt::from_trusted_composite(
                    attachment,
                    device,
                    binding.lease,
                    binding.lease_epoch,
                )
            ),
            Err(KernelStatus::StalePermit)
        );
        let exit = ExitOperationId::new(70).unwrap();
        assert_eq!(
            devices.quiesced_dma_attachment(driver, exit, attachment),
            Err(KernelStatus::StalePermit)
        );
        let revoke = devices
            .begin_device_revoke(device, driver, exit, &mut operations)
            .unwrap();
        assert_eq!(
            devices.driver_attachment_needing_reclaim(driver, exit),
            Ok(None)
        );
        assert_eq!(
            devices.quiesced_dma_attachment(driver, exit, attachment),
            Err(KernelStatus::StalePermit)
        );
        devices
            .record_device_quiesced(
                device,
                driver,
                exit,
                PhysicalDeviceQuiescedGrant::new(
                    binding.physical_device,
                    binding.lease,
                    binding.lease_epoch,
                    binding.resource_revision,
                    revoke.operation,
                )
                .unwrap(),
            )
            .unwrap();
        assert_eq!(
            devices.driver_attachment_needing_reclaim(driver, exit),
            Ok(Some(attachment))
        );
        assert_eq!(
            devices.driver_device_needing_release(driver, exit),
            Ok(None)
        );
        assert_eq!(
            devices.quiesced_dma_attachment(process(2), exit, attachment),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            devices.quiesced_dma_attachment(driver, ExitOperationId::new(71).unwrap(), attachment),
            Err(KernelStatus::StalePermit)
        );
        let quiesce = devices
            .quiesced_dma_attachment(driver, exit, attachment)
            .unwrap();
        assert_eq!(quiesce.completion_sequence, revoke.operation.raw());
        // Selector-only additional ledger entry: it must inspect every matching attachment,
        // keep the first same-kind candidate, and still reject a later unresolved Prepared one.
        let spare = (attachment.slot as usize + 1) % devices.attachments.len();
        let saved_spare = devices.attachments[spare];
        let mut extra = devices.live_dma_attachment(attachment).unwrap();
        extra.id = DeviceAttachmentId::new(spare as u32, 1, DeviceAttachmentKind::Dma).unwrap();
        devices.attachments[spare] = AttachmentSlot::LiveDma(extra);
        assert_eq!(
            devices.driver_attachment_needing_reclaim(driver, exit),
            Ok(Some(attachment))
        );
        devices.attachments[spare] = AttachmentSlot::PreparedDma(extra);
        assert_eq!(
            devices.driver_attachment_needing_reclaim(driver, exit),
            Err(KernelStatus::StalePermit)
        );
        devices.attachments[spare] = saved_spare;
        dma_gateway.fail_release_once = true;
        assert_eq!(
            crate::device_gateway::unmap_device_dma(
                &mut dma_gateway,
                &mut pins,
                &mut devices,
                &mut operations,
                attachment,
                quiesce,
            ),
            Err(KernelStatus::ProviderDead)
        );
        assert!(devices.live_dma_attachment(attachment).is_ok());
        assert_eq!(
            devices.quiesced_dma_attachment(driver, exit, attachment),
            Ok(quiesce)
        );
        assert_eq!(
            pins.begin_unpin(pin, &mut operations),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            pins.preflight_custodian_unpin(pin, BootGenerationId::new(1).unwrap(), driver),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            pins.custodian_pin_to_reclaim(BootGenerationId::new(1).unwrap(), driver),
            Ok(Some(pin))
        );
        crate::device_gateway::unmap_device_dma(
            &mut dma_gateway,
            &mut pins,
            &mut devices,
            &mut operations,
            attachment,
            quiesce,
        )
        .unwrap();
        assert_eq!(
            pins.custodian_pin_to_reclaim(BootGenerationId::new(1).unwrap(), driver),
            Ok(Some(pin))
        );
        assert_eq!(
            pins.preflight_custodian_unpin(pin, BootGenerationId::new(1).unwrap(), driver),
            Ok(())
        );

        assert_eq!(
            devices.driver_device_needing_release(driver, exit),
            Ok(Some(device))
        );
        assert_eq!(
            devices.driver_device_needing_release(process(2), exit),
            Ok(None)
        );
        assert_eq!(
            devices.driver_device_needing_release(driver, ExitOperationId::new(71).unwrap()),
            Err(KernelStatus::AlreadyCompleted)
        );
        assert_eq!(
            pins.preflight_custodian_unpin(pin, BootGenerationId::new(2).unwrap(), driver),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            pins.preflight_custodian_unpin(pin, BootGenerationId::new(1).unwrap(), process(2)),
            Err(KernelStatus::StalePermit)
        );

        // HS terminal-release failure leaves a retryable BackingDetached tombstone and
        // cannot advance the kernel pin generation.
        backing_gateway.fail_release_once = true;
        assert_eq!(
            crate::device_gateway::unpin_dma_buffer(
                &mut backing_gateway,
                &mut pins,
                &mut resident,
                &mut operations,
                pin,
            ),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(pins.live_receipt(pin), Err(KernelStatus::StalePermit));
        assert_eq!(
            pins.custodian_pin_to_reclaim(BootGenerationId::new(1).unwrap(), driver),
            Ok(Some(pin))
        );
        assert_eq!(
            pins.preflight_custodian_unpin(pin, BootGenerationId::new(1).unwrap(), driver),
            Ok(())
        );
        crate::device_gateway::unpin_dma_buffer(
            &mut backing_gateway,
            &mut pins,
            &mut resident,
            &mut operations,
            pin,
        )
        .unwrap();
        assert!(matches!(
            pins.live_receipt(pin),
            Err(KernelStatus::StaleHandle)
        ));
        assert_eq!(
            pins.custodian_pin_to_reclaim(BootGenerationId::new(1).unwrap(), driver),
            Ok(None)
        );
        assert!(!pins.has_custodian_pin(driver));
        assert!(matches!(
            pins.prepare_device_use(device, request),
            Err(KernelStatus::StaleHandle)
        ));

        // Exact pages become recyclable only after HS unpin and resident pin release.
        for (index, page) in resolved.iter().copied().enumerate() {
            let scrub =
                ScrubbedResidentReceipt::from_hivebase(page.resident_id(), 100 + index as u64)
                    .unwrap();
            let recycle = resident
                .prepare_recycle(page.resident_id(), &scrub)
                .unwrap();
            resident.commit_recycle(recycle, scrub);
        }
    }

    #[test]
    fn uncertain_dma_backing_commit_retains_exact_pin_operation_and_resumes() {
        let driver = process(1);
        let (mut resident, object, resolved) = resident_dma_pages(PageShareMode::WriteTransferred);
        let mut pins = DmaPinAuthority::<1>::new();
        let mut gateway = FakeDmaBackingGateway {
            fail_commit_once: true,
            ..FakeDmaBackingGateway::default()
        };
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(500).unwrap();
        let plan = pin_plan(
            driver,
            object,
            PinnedDmaKind::TransferredBuffer,
            DmaDirection::DeviceWrites,
        );

        assert_eq!(
            crate::device_gateway::pin_dma_buffer(
                &mut gateway,
                &mut pins,
                &mut resident,
                &mut operations,
                plan,
                &resolved,
            ),
            Err(KernelStatus::ProviderDead)
        );
        let retry = pins.prepare_pin(plan, &resolved, &mut resident).unwrap();
        let pin = retry.pin;
        assert_eq!(
            retry.saved_operation(),
            Some(DeviceGatewayOperationId::new(500).unwrap())
        );
        assert_eq!(
            pins.abort_local_pin(retry, &mut resident),
            Err(KernelStatus::StalePermit)
        );

        let live = crate::device_gateway::pin_dma_buffer(
            &mut gateway,
            &mut pins,
            &mut resident,
            &mut operations,
            plan,
            &resolved,
        )
        .unwrap();
        assert_eq!(live.pin, pin);
        assert_eq!(
            gateway.last_pin_operation,
            Some(gateway.live.unwrap().operation())
        );
    }

    #[test]
    fn dma_window_publication_reserves_capacity_and_recovers_exact_object() {
        let driver = process(1);
        let (mut resident, object, resolved) = resident_dma_pages(PageShareMode::Private);
        let mut objects = ObjectAuthority::<1, 64, 0, 0>::new();
        let mut gateway = FakeDmaBackingGateway {
            fail_commit_once: true,
            ..FakeDmaBackingGateway::default()
        };
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(550).unwrap();
        let plan = pin_plan(
            driver,
            object,
            PinnedDmaKind::DriverPrivateBounce,
            DmaDirection::Bidirectional,
        );

        assert_eq!(
            crate::device_gateway::publish_dma_window(
                &mut gateway,
                &mut objects,
                &mut resident,
                &mut operations,
                plan,
                &resolved,
            ),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(objects.buffer_available(), 0);
        assert_eq!(
            objects.mint_buffer(b"cannot steal reserved capacity"),
            Err(KernelStatus::ResourceExhausted)
        );
        let request_drift = pin_plan_with_identity(
            driver,
            object,
            PinnedDmaKind::DriverPrivateBounce,
            DmaDirection::Bidirectional,
            2,
            1,
        );
        assert_eq!(
            crate::device_gateway::publish_dma_window(
                &mut gateway,
                &mut objects,
                &mut resident,
                &mut operations,
                request_drift,
                &resolved,
            ),
            Err(KernelStatus::OperationDenied)
        );

        let (published, fresh) = crate::device_gateway::publish_dma_window(
            &mut gateway,
            &mut objects,
            &mut resident,
            &mut operations,
            plan,
            &resolved,
        )
        .unwrap();
        assert!(fresh);
        assert_eq!(published.slot, 0);
        assert_eq!(published.generation, 1);
        let (recovered, fresh) = crate::device_gateway::publish_dma_window(
            &mut gateway,
            &mut objects,
            &mut resident,
            &mut operations,
            plan,
            &resolved,
        )
        .unwrap();
        assert_eq!(recovered, published);
        assert!(!fresh);

        let drifted = pin_plan_with_identity(
            driver,
            object,
            PinnedDmaKind::DriverPrivateBounce,
            DmaDirection::Bidirectional,
            1,
            2,
        );
        assert_eq!(
            crate::device_gateway::publish_dma_window(
                &mut gateway,
                &mut objects,
                &mut resident,
                &mut operations,
                drifted,
                &resolved,
            ),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn terminal_dma_pin_abort_releases_unpublished_buffer_capacity() {
        let driver = process(1);
        let (mut resident, object, resolved) = resident_dma_pages(PageShareMode::Private);
        let mut objects = ObjectAuthority::<1, 64, 0, 0>::new();
        let mut gateway = FakeDmaBackingGateway {
            terminal_aborted: true,
            ..FakeDmaBackingGateway::default()
        };
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(575).unwrap();
        let plan = pin_plan(
            driver,
            object,
            PinnedDmaKind::DriverPrivateBounce,
            DmaDirection::Bidirectional,
        );

        assert_eq!(
            crate::device_gateway::publish_dma_window(
                &mut gateway,
                &mut objects,
                &mut resident,
                &mut operations,
                plan,
                &resolved,
            ),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(objects.buffer_available(), 1);
        let control = objects
            .mint_buffer(b"available after terminal abort")
            .unwrap();
        assert_eq!(control.slot, 0);
        assert_eq!(control.generation, 1);
    }

    #[test]
    fn malformed_dma_backing_grant_retains_journal_until_exact_terminal_abort() {
        let driver = process(1);
        let (mut resident, object, resolved) = resident_dma_pages(PageShareMode::WriteTransferred);
        let mut pins = DmaPinAuthority::<1>::new();
        let mut gateway = FakeDmaBackingGateway {
            malformed_page_count: true,
            ..FakeDmaBackingGateway::default()
        };
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(600).unwrap();
        let plan = pin_plan(
            driver,
            object,
            PinnedDmaKind::TransferredBuffer,
            DmaDirection::DeviceWrites,
        );

        assert_eq!(
            crate::device_gateway::pin_dma_buffer(
                &mut gateway,
                &mut pins,
                &mut resident,
                &mut operations,
                plan,
                &resolved,
            ),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(
            gateway.quarantined,
            Some(DmaBackingPinId::new(4, 1).unwrap())
        );

        let retry = pins.prepare_pin(plan, &resolved, &mut resident).unwrap();
        let old_pin = retry.pin;
        assert_eq!(
            retry.saved_operation(),
            Some(DeviceGatewayOperationId::new(600).unwrap())
        );
        assert_eq!(
            pins.abort_local_pin(retry, &mut resident),
            Err(KernelStatus::StalePermit)
        );

        gateway.live = None;
        gateway.terminal_aborted = true;
        assert_eq!(
            crate::device_gateway::pin_dma_buffer(
                &mut gateway,
                &mut pins,
                &mut resident,
                &mut operations,
                plan,
                &resolved,
            ),
            Err(KernelStatus::StalePermit)
        );
        let fresh = pins.prepare_pin(plan, &resolved, &mut resident).unwrap();
        assert_eq!(fresh.pin.slot, old_pin.slot);
        assert_ne!(fresh.pin.generation, old_pin.generation);
        pins.abort_local_pin(fresh, &mut resident).unwrap();
    }

    #[test]
    fn aborted_dma_pin_releases_all_resident_reservations_and_advances_generation() {
        let driver = process(1);
        let (mut resident, object, resolved) = resident_dma_pages(PageShareMode::Private);
        let mut pins = DmaPinAuthority::<1>::new();
        let first = pins
            .prepare_pin(
                pin_plan(
                    driver,
                    object,
                    PinnedDmaKind::DriverPrivateBounce,
                    DmaDirection::Bidirectional,
                ),
                &resolved,
                &mut resident,
            )
            .unwrap();
        let stale = first.pin;
        pins.abort_local_pin(first, &mut resident).unwrap();
        let second = pins
            .prepare_pin(
                pin_plan(
                    driver,
                    object,
                    PinnedDmaKind::DriverPrivateBounce,
                    DmaDirection::Bidirectional,
                ),
                &resolved,
                &mut resident,
            )
            .unwrap();
        assert_ne!(second.pin, stale);
        assert!(matches!(
            pins.live_receipt(stale),
            Err(KernelStatus::StaleHandle)
        ));
        pins.abort_local_pin(second, &mut resident).unwrap();
    }

    #[test]
    fn revoke_blocks_new_work_and_requires_stop_plus_all_detaches() {
        let driver = process(1);
        let exit = ExitOperationId::new(90).unwrap();
        let mut devices = Devices::new();
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(100).unwrap();
        let device = devices
            .mint(receipt(driver, DmaIsolation::NoIommuBounce, 1))
            .unwrap();
        devices.retain(device).unwrap();
        let mmio = devices
            .prepare_mmio(device, sealed(driver), mmio_request(driver))
            .map(prepared_mmio)
            .unwrap();
        commit(&mut devices, device, mmio);
        let revoke = devices
            .begin_device_revoke(device, driver, exit, &mut operations)
            .unwrap();
        assert_eq!(
            devices.prepare_mmio(device, sealed(driver), mmio_request(driver)),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(
            devices.finish_driver_revoke(driver, exit),
            Err(KernelStatus::StalePermit)
        );
        let binding = devices.binding(device).unwrap();
        assert_eq!(
            devices.record_device_released(device, released(binding, device, revoke.operation)),
            Err(KernelStatus::StalePermit)
        );
        detach(&mut devices, device, mmio);
        devices
            .record_device_released(device, released(binding, device, revoke.operation))
            .unwrap();
        let reclaim = devices.finish_driver_revoke(driver, exit).unwrap();
        assert_eq!(reclaim.driver(), driver);
        assert_eq!(reclaim.exit(), exit);
        assert_eq!(reclaim.device_count(), 1);
        assert_eq!(
            devices.preflight_final_reference_release(device, 1),
            Err(KernelStatus::WrongState)
        );
        devices.preflight_driver_reclaim(reclaim).unwrap();
        devices.commit_driver_reclaim(reclaim);
        assert_eq!(devices.preflight_final_reference_release(device, 2), Ok(()));
        assert_eq!(
            devices.current_revocation(device),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(devices.retain(device), Err(KernelStatus::ProviderDead));
        assert_eq!(
            devices.preflight_final_reference_release(
                ObjectRef::new(HandleType::Device, device.slot, device.generation + 1).unwrap(),
                1,
            ),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            devices.preflight_final_reference_release(device, 3),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn revoke_preserves_prepared_owner_and_mints_distinct_operations_per_device() {
        let driver = process(1);
        let exit = ExitOperationId::new(90).unwrap();
        let mut devices = Devices::new();
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(100).unwrap();
        let first = devices
            .mint(receipt(driver, DmaIsolation::NoIommuBounce, 1))
            .unwrap();
        let second = devices
            .mint(receipt(driver, DmaIsolation::NoIommuBounce, 2))
            .unwrap();
        let prepared = devices
            .prepare_mmio(first, sealed(driver), mmio_request(driver))
            .map(prepared_mmio)
            .unwrap();
        assert_eq!(
            devices.begin_device_revoke(first, driver, exit, &mut operations),
            Err(KernelStatus::StalePermit)
        );
        devices.abort_attachment(prepared).unwrap();

        let first_revoke = devices
            .begin_device_revoke(first, driver, exit, &mut operations)
            .unwrap();
        let second_revoke = devices
            .begin_device_revoke(second, driver, exit, &mut operations)
            .unwrap();
        assert_eq!(first_revoke.operation.raw(), 100);
        assert_eq!(second_revoke.operation.raw(), 101);
        assert_ne!(first_revoke.operation, second_revoke.operation);

        for (device, revoke) in [(first, first_revoke), (second, second_revoke)] {
            let binding = devices.binding(device).unwrap();
            devices
                .record_device_released(device, released(binding, device, revoke.operation))
                .unwrap();
        }
        assert_eq!(
            devices
                .finish_driver_revoke(driver, exit)
                .unwrap()
                .device_count(),
            2
        );
    }

    #[test]
    fn aborted_attachment_generation_cannot_be_replayed() {
        let driver = process(1);
        let mut devices = Devices::new();
        let device = devices
            .mint(receipt(driver, DmaIsolation::NoIommuBounce, 1))
            .unwrap();
        let old = devices
            .prepare_mmio(device, sealed(driver), mmio_request(driver))
            .map(prepared_mmio)
            .unwrap();
        devices.abort_attachment(old).unwrap();
        assert_eq!(
            devices.prepare_mmio(device, sealed(driver), mmio_request(driver)),
            Err(KernelStatus::StalePermit)
        );
        let mut next_request = mmio_request(driver);
        next_request.mapping = DeviceMappingId::new(41).unwrap();
        let new = devices
            .prepare_mmio(device, sealed(driver), next_request)
            .map(prepared_mmio)
            .unwrap();
        assert_eq!(old.slot, new.slot);
        assert_ne!(old.generation, new.generation);
        let binding = devices.binding(device).unwrap();
        assert_eq!(
            devices.commit_attachment(
                old,
                DeviceAttachmentCommitReceipt::from_trusted_composite(
                    old,
                    device,
                    binding.lease,
                    binding.lease_epoch,
                )
            ),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn revoked_object_recycles_only_after_last_handle_reference() {
        let driver = process(1);
        let exit = ExitOperationId::new(90).unwrap();
        let mut devices = Devices::new();
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(100).unwrap();
        let device = devices
            .mint(receipt(driver, DmaIsolation::NoIommuBounce, 1))
            .unwrap();
        devices.retain(device).unwrap();
        let revoke = devices
            .begin_device_revoke(device, driver, exit, &mut operations)
            .unwrap();
        let binding = devices.binding(device).unwrap();
        devices
            .record_device_released(device, released(binding, device, revoke.operation))
            .unwrap();
        let reclaim = devices.finish_driver_revoke(driver, exit).unwrap();
        devices.preflight_driver_reclaim(reclaim).unwrap();
        devices.commit_driver_reclaim(reclaim);
        devices.release(device);
        assert_eq!(devices.reference_count(device), Ok(1));
        devices.release(device);
        assert_eq!(
            devices.reference_count(device),
            Err(KernelStatus::StaleHandle)
        );
        let replacement = devices
            .mint(receipt(driver, DmaIsolation::NoIommuBounce, 2))
            .unwrap();
        assert_eq!(replacement.slot, device.slot);
        assert_ne!(replacement.generation, device.generation);
    }

    #[test]
    fn early_last_close_cannot_recycle_before_reclaim_receipt_is_consumed() {
        let driver = process(1);
        let exit = ExitOperationId::new(90).unwrap();
        let mut devices = Devices::new();
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(100).unwrap();
        let device = devices
            .mint(receipt(driver, DmaIsolation::NoIommuBounce, 1))
            .unwrap();
        let revoke = devices
            .begin_device_revoke(device, driver, exit, &mut operations)
            .unwrap();
        devices.release(device);
        assert_eq!(devices.reference_count(device), Ok(0));
        let binding = devices.binding(device).unwrap();
        devices
            .record_device_released(device, released(binding, device, revoke.operation))
            .unwrap();
        let reclaim = devices.finish_driver_revoke(driver, exit).unwrap();
        assert_eq!(devices.reference_count(device), Ok(0));
        devices.preflight_driver_reclaim(reclaim).unwrap();
        devices.commit_driver_reclaim(reclaim);
        assert_eq!(
            devices.reference_count(device),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn device_generation_boot_reserved_max_return_retires_before_next_boot_reserve() {
        let driver = process(2);
        let spec = boot_device_spec(driver);
        let mut devices = Devices::new();
        devices.devices[0] = DeviceSlot::Vacant {
            next_generation: RawHandle::GENERATION_MASK as u32,
        };

        let reserved = devices.reserve_boot_device(spec).unwrap();
        let old = reserved.device();
        assert_eq!(old.slot, 0);
        assert_eq!(old.generation, RawHandle::GENERATION_MASK as u32);
        assert!(RawHandle::new(old.slot, old.generation, old.kind).is_some());
        let table = HandleTable::<1>::new().snapshot_id();
        devices.bind_boot_initial_handle_table(old, table).unwrap();
        assert_eq!(devices.preflight_unpublished_return(old), Ok(()));

        // Bind an attempt, prove the typed return gate rejects it, then clear the exact aborted
        // operation. Only after that does the original no-activation return/release path proceed.
        let resolution = PhysicalDeviceResolution::new(
            spec.platform_resource_digest,
            PhysicalDeviceId::new(1, 3).unwrap(),
            11,
            spec.device_class,
            spec.isolation,
            spec.interface_revision,
        )
        .unwrap();
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(1).unwrap();
        let operation = operations.mint().unwrap();
        devices
            .bind_boot_activation_attempt(old, operation, resolution)
            .unwrap();
        assert_eq!(
            devices.preflight_unpublished_return(old),
            Err(KernelStatus::WrongState)
        );
        let before = match devices.devices[old.slot as usize] {
            DeviceSlot::BootReserved { reservation, .. } => reservation,
            _ => panic!("bound attempt must stay BootReserved"),
        };
        assert_eq!(
            devices.release_reference(old),
            Err(KernelStatus::StalePermit)
        );
        assert!(matches!(devices.devices[old.slot as usize],
        DeviceSlot::BootReserved { generation, reservation }
            if generation == old.generation && reservation == before));
        assert_eq!(
            devices.current_revocation(old),
            Ok(reserved.grant().revocation)
        );
        devices
            .clear_aborted_boot_activation_operation(old, operation)
            .unwrap();
        assert_eq!(devices.preflight_unpublished_return(old), Ok(()));
        assert_eq!(devices.release_reference(old), Ok(()));
        assert_eq!(
            devices.current_revocation(old),
            Err(KernelStatus::StaleHandle)
        );

        let next = devices.reserve_boot_device(spec).unwrap().device();
        assert_eq!(next.slot, 1);
        assert_eq!(next.generation, 1);
        assert!(matches!(devices.devices[0], DeviceSlot::Retired));
        devices.release(next);
    }

    #[test]
    fn device_generation_revoked_final_handle_release_retires_max_before_boot_reserve() {
        let driver = process(2);
        let mut devices = Devices::new();
        devices.devices[0] = DeviceSlot::Vacant {
            next_generation: RawHandle::GENERATION_MASK as u32,
        };
        let device = devices
            .mint(receipt(driver, DmaIsolation::NoIommuBounce, 2))
            .unwrap();
        assert_eq!(device.slot, 0);
        assert_eq!(device.generation, RawHandle::GENERATION_MASK as u32);
        assert!(RawHandle::new(device.slot, device.generation, device.kind).is_some());

        let exit = ExitOperationId::new(0xD301).unwrap();
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(100).unwrap();
        let revoke = devices
            .begin_device_revoke(device, driver, exit, &mut operations)
            .unwrap();
        let binding = devices.binding(device).unwrap();
        devices
            .record_device_released(device, released(binding, device, revoke.operation))
            .unwrap();
        let receipt = devices.finish_driver_revoke(driver, exit).unwrap();
        devices.preflight_driver_reclaim(receipt).unwrap();
        devices.commit_driver_reclaim(receipt);

        // Reclaim has consumed the D90 receipt; releasing the last local handle is the Vacant writer.
        devices.release(device);
        assert_eq!(
            devices.current_revocation(device),
            Err(KernelStatus::StaleHandle)
        );
        let next = devices
            .reserve_boot_device(boot_device_spec(driver))
            .unwrap()
            .device();
        assert_eq!(next.slot, 1);
        assert_eq!(next.generation, 1);
        assert!(matches!(devices.devices[0], DeviceSlot::Retired));
        devices.release(next);
    }

    #[test]
    fn device_generation_revoked_zero_refs_before_reclaim_retires_max_at_d90_commit() {
        let driver = process(2);
        let mut devices = Devices::new();
        devices.devices[0] = DeviceSlot::Vacant {
            next_generation: RawHandle::GENERATION_MASK as u32,
        };
        let device = devices
            .mint(receipt(driver, DmaIsolation::NoIommuBounce, 2))
            .unwrap();
        assert_eq!(device.slot, 0);
        assert_eq!(device.generation, RawHandle::GENERATION_MASK as u32);
        assert!(RawHandle::new(device.slot, device.generation, device.kind).is_some());

        let exit = ExitOperationId::new(0xD302).unwrap();
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(100).unwrap();
        let revoke = devices
            .begin_device_revoke(device, driver, exit, &mut operations)
            .unwrap();
        let binding = devices.binding(device).unwrap();
        devices
            .record_device_released(device, released(binding, device, revoke.operation))
            .unwrap();

        // The last reference can reach zero while the exact reclaim receipt is still pending. That
        // state stays Revoked; D90 receipt commit is the second distinct Vacant writer.
        devices.release_reference(device).unwrap();
        let DeviceSlot::Revoked {
            generation,
            record,
            receipt_consumed,
            ..
        } = devices.devices[0]
        else {
            panic!("release before D90 receipt must retain the Revoked journal")
        };
        assert_eq!(generation, RawHandle::GENERATION_MASK as u32);
        assert_eq!(record.references, 0);
        assert!(!receipt_consumed);

        let receipt = devices.finish_driver_revoke(driver, exit).unwrap();
        devices.preflight_driver_reclaim(receipt).unwrap();
        devices.commit_driver_reclaim(receipt);
        assert_eq!(
            devices.current_revocation(device),
            Err(KernelStatus::StaleHandle)
        );
        let next = devices
            .reserve_boot_device(boot_device_spec(driver))
            .unwrap()
            .device();
        assert_eq!(next.slot, 1);
        assert_eq!(next.generation, 1);
        assert!(matches!(devices.devices[0], DeviceSlot::Retired));
        devices.release(next);
    }
}
