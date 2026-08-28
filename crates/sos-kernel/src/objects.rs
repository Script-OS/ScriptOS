//! 非 IPC typed object 的 composite authority。
//!
//! 按 docs/architecture/kernel/ipc.md §2.16 AUTH-1：`IpcObjectRouter` 只路由 Endpoint/Invocation/Reply；Buffer 和
//! File/device 必须落在 IPC 模块之外。本类型拥有不可变控制 [`BufferArena`] 与
//! driver-local [`DeviceAuthority`]，对其它 kind 返回 `WrongHandleType`。它仍是
//! host-testable mechanism：控制 Buffer 不是 MM-backed 数据面；Device MMIO 与 DMA pin
//! 已有各自的 VS/HS authority composite seam，formal G-stage/MMIO private transport 也已闭合；
//! IOMMU-or-bounce backend 与 production generation owner/trap adapter 尚未原子接线。

use crate::buffer::{
    BufferArena, BulkBufferBinding, BulkBufferCustodyPhase, BulkBufferMappingPublicationReceipt,
    BulkBufferMappingReturnReceipt, PreparedBulkBufferCustody, PreparedBulkBufferPublication,
    PreparedBulkBufferReturn, PreparedDmaWindowPublication, RestoredBulkBufferCustody,
};
use crate::capability::{ObjectAccess, ObjectRef};
use crate::device::{
    DeviceAuthority, DeviceBinding, DeviceLeaseReceipt, DeviceObjectAccess, DeviceReclaimAccess,
    DmaPinAuthority, DmaPinId, DriverDeviceReclaimReceipt, MmDmaPinPlan, PinnedDmaBufferReceipt,
};
use crate::endpoint::EndpointPublication;
use crate::lifecycle::{AddressSpaceId, LifecycleEpoch};
use crate::wait::{WaitObjectAccess, WaitSourceId};
use security::Deadline;
use security::{RevocationStamp, Rights};
use shared::kernel_abi::{HandleType, KernelStatus, VirtualLayoutReservationId};

/// Typed object-router facet for the generation-local BootMonotonic Clock view. The caller
/// supplies the one kernel-owned snapshot already used by the dispatch gate; implementations
/// must never re-read a timer after authorization and return a different ClockEpoch/tick fact.
pub trait BootMonotonicClockAccess: ObjectAccess {
    fn read_boot_monotonic_snapshot(
        &self,
        object: ObjectRef,
        caller: ObjectRef,
        caller_lifecycle_epoch: LifecycleEpoch,
        snapshot: Deadline,
    ) -> Result<Deadline, KernelStatus>;
}

/// Typed object-router facet for observing one already-published provider-local bulk mapping.
/// The observation is data, not mapping authority; implementations that do not own the bulk
/// custody ledger must fail closed instead of upgrading another Buffer class.
pub trait BulkBufferLocalWindowAccess: ObjectAccess {
    fn describe_local_bulk_buffer(
        &self,
        object: ObjectRef,
        provider: ObjectRef,
        provider_space: AddressSpaceId,
    ) -> Result<shared::kernel_abi::BufferLocalWindowObservation, KernelStatus>;
}

/// C2 BootGeneration profile：kernel 同时维护的 logical DMA pins。它是 bounded
/// mechanism ceiling，不进入 Native ABI；扩大时必须与 resident/HiveBase/device
/// attachment ledger 联合核算。
pub const PRODUCTION_DMA_PINS: usize = 16;

pub struct ObjectAuthority<
    const BUFFERS: usize,
    const BYTES: usize,
    const DEVICES: usize = 4,
    const DEVICE_ATTACHMENTS: usize = 16,
> {
    buffers: BufferArena<BUFFERS, BYTES>,
    devices: DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    dma_pins: DmaPinAuthority<PRODUCTION_DMA_PINS>,
}

impl<
        const BUFFERS: usize,
        const BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
    > ObjectAuthority<BUFFERS, BYTES, DEVICES, DEVICE_ATTACHMENTS>
{
    pub const fn new() -> Self {
        Self {
            buffers: BufferArena::new(),
            devices: DeviceAuthority::new(),
            dma_pins: DmaPinAuthority::new(),
        }
    }

    /// 铸造控制 Buffer 的初始 owned reference。发布进 HandleTable 是转移，不再 retain。
    pub fn mint_buffer(&mut self, bytes: &[u8]) -> Result<ObjectRef, KernelStatus> {
        self.buffers.create(bytes)
    }

    pub(crate) fn dma_window_receipt(
        &self,
        object: ObjectRef,
    ) -> Result<PinnedDmaBufferReceipt, KernelStatus> {
        let receipt = self.buffers.dma_window_receipt(object)?;
        if self.dma_pins.live_receipt(receipt.pin())? != receipt {
            return Err(KernelStatus::StalePermit);
        }
        Ok(receipt)
    }

    pub(crate) fn existing_dma_window(
        &self,
        plan: MmDmaPinPlan,
        pages: &[crate::vm::ResolvedResidentPage],
    ) -> Result<Option<(ObjectRef, PinnedDmaBufferReceipt)>, KernelStatus> {
        let Some(receipt) = self.dma_pins.live_receipt_for_plan(plan, pages)? else {
            return Ok(None);
        };
        let object = self
            .buffers
            .dma_window_object(receipt)?
            .ok_or(KernelStatus::ProviderDead)?;
        Ok(Some((object, receipt)))
    }

    pub(crate) fn reserve_dma_window(
        &mut self,
        pin: DmaPinId,
    ) -> Result<PreparedDmaWindowPublication, KernelStatus> {
        self.buffers.reserve_dma_window(pin)
    }

    pub(crate) fn commit_dma_window(
        &mut self,
        prepared: PreparedDmaWindowPublication,
        receipt: PinnedDmaBufferReceipt,
    ) -> ObjectRef {
        self.buffers.commit_dma_window(prepared, receipt)
    }

    pub(crate) fn abort_dma_window(&mut self, prepared: PreparedDmaWindowPublication) {
        self.buffers.abort_dma_window(prepared);
    }

    pub(crate) fn reserve_bulk_buffer(
        &mut self,
        reservation: VirtualLayoutReservationId,
    ) -> Result<PreparedBulkBufferPublication, KernelStatus> {
        self.buffers.reserve_bulk(reservation)
    }

    pub(crate) fn commit_bulk_buffer(
        &mut self,
        prepared: PreparedBulkBufferPublication,
        binding: BulkBufferBinding,
    ) -> ObjectRef {
        self.buffers.commit_bulk(prepared, binding)
    }

    pub(crate) fn abort_bulk_buffer(&mut self, prepared: PreparedBulkBufferPublication) {
        self.buffers.abort_bulk(prepared);
    }

    /// Identify the exact live bulk Buffer generation without exposing `BufferArena` or treating
    /// control/DmaWindow Buffer objects as MM-backed data planes. The IPC outer gate uses
    /// `WrongHandleType` as the structured "ordinary Buffer" classification result.
    pub(crate) fn bulk_buffer_custody_phase(
        &self,
        object: ObjectRef,
    ) -> Result<BulkBufferCustodyPhase, KernelStatus> {
        self.buffers.bulk_custody_phase(object)
    }

    pub(crate) fn bulk_buffer_for_invocation(
        &self,
        invocation: ObjectRef,
    ) -> Result<Option<ObjectRef>, KernelStatus> {
        self.buffers.bulk_buffer_for_invocation(invocation)
    }

    pub(crate) fn bulk_buffer_for_request(
        &self,
        generation: crate::lifecycle::BootGenerationId,
        owner: ObjectRef,
        request_id: u64,
    ) -> Result<Option<(ObjectRef, BulkBufferBinding)>, KernelStatus> {
        self.buffers
            .bulk_buffer_for_request(generation, owner, request_id)
    }

    /// Reserve the sole bulk Buffer custody journal after generic IPC has fixed the exact
    /// descriptor-derived attachment and provider route. This remains PTE- and HandleTable-
    /// invisible; the caller must abort it if any later VM/resident prepare fails.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_bulk_buffer_custody(
        &mut self,
        object: ObjectRef,
        caller: ObjectRef,
        caller_space: AddressSpaceId,
        invocation: ObjectRef,
        endpoint: ObjectRef,
        endpoint_epoch: u64,
        publication: EndpointPublication,
        provider: ObjectRef,
        provider_space: AddressSpaceId,
        deadline: Deadline,
        now: Deadline,
    ) -> Result<PreparedBulkBufferCustody, KernelStatus> {
        self.buffers.prepare_bulk_custody(
            object,
            caller,
            caller_space,
            invocation,
            endpoint,
            endpoint_epoch,
            publication,
            provider,
            provider_space,
            deadline,
            now,
        )
    }

    pub(crate) fn abort_bulk_buffer_custody(
        &mut self,
        prepared: PreparedBulkBufferCustody,
    ) -> Result<(), KernelStatus> {
        self.buffers.abort_bulk_custody(prepared)
    }

    /// Last fallible Buffer-ledger check before the lifecycle authority mutates any PTE.
    pub(crate) fn preflight_bulk_buffer_publication(
        &self,
        prepared: &PreparedBulkBufferCustody,
        now: Deadline,
    ) -> Result<(), KernelStatus> {
        self.buffers
            .preflight_bulk_custody_publication(prepared, now)
    }

    /// Consume the lifecycle/VM/resident closure receipt at the same outer commit point. All
    /// ordinary failures were exhausted by the preflight; divergence is a kernel invariant
    /// failure rather than a recoverable syscall result.
    pub(crate) fn commit_bulk_buffer_publication(
        &mut self,
        prepared: PreparedBulkBufferCustody,
        receipt: BulkBufferMappingPublicationReceipt,
    ) {
        self.buffers
            .commit_bulk_custody_publication(prepared, receipt);
    }

    pub(crate) fn prepare_bulk_buffer_return(
        &mut self,
        object: ObjectRef,
        invocation: ObjectRef,
    ) -> Result<PreparedBulkBufferReturn, KernelStatus> {
        self.buffers.prepare_bulk_custody_return(object, invocation)
    }

    pub(crate) fn preflight_bulk_buffer_return(
        &self,
        prepared: &PreparedBulkBufferReturn,
    ) -> Result<(), KernelStatus> {
        self.buffers.preflight_bulk_custody_return(prepared)
    }

    /// Consume the symmetric provider-unmap/owner-restore closure. The invisible custody
    /// reference remains held until the outer capability transaction has closed provider
    /// visibility and restored caller ownership.
    pub(crate) fn commit_bulk_buffer_return(
        &mut self,
        prepared: PreparedBulkBufferReturn,
        receipt: BulkBufferMappingReturnReceipt,
    ) -> RestoredBulkBufferCustody {
        self.buffers.commit_bulk_custody_return(prepared, receipt)
    }

    pub(crate) fn preflight_finish_bulk_buffer_return(
        &self,
        restored: &RestoredBulkBufferCustody,
    ) -> Result<(), KernelStatus> {
        self.buffers.preflight_finish_bulk_custody_return(restored)
    }

    pub(crate) fn finish_bulk_buffer_return(&mut self, restored: RestoredBulkBufferCustody) {
        self.buffers.finish_bulk_custody_return(restored);
    }

    pub(crate) fn buffer_available(&self) -> usize {
        self.buffers.available()
    }

    pub fn buffer_references(&self, object: ObjectRef) -> Result<u32, KernelStatus> {
        self.buffers.reference_count(object)
    }

    /// 只接受受信 gateway 已盖章的 receipt；没有 Native wire decoder。
    pub fn mint_device(&mut self, receipt: DeviceLeaseReceipt) -> Result<ObjectRef, KernelStatus> {
        self.devices.mint(receipt)
    }

    pub fn device_references(&self, object: ObjectRef) -> Result<u32, KernelStatus> {
        self.devices.reference_count(object)
    }

    pub fn devices(&self) -> &DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS> {
        &self.devices
    }

    pub fn devices_mut(&mut self) -> &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS> {
        &mut self.devices
    }

    pub fn dma_pins(&self) -> &DmaPinAuthority<PRODUCTION_DMA_PINS> {
        &self.dma_pins
    }

    pub fn dma_pins_mut(&mut self) -> &mut DmaPinAuthority<PRODUCTION_DMA_PINS> {
        &mut self.dma_pins
    }

    pub(crate) fn dma_bind_parts_mut(
        &mut self,
    ) -> (
        &mut DmaPinAuthority<PRODUCTION_DMA_PINS>,
        &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    ) {
        (&mut self.dma_pins, &mut self.devices)
    }
}

impl<
        const BUFFERS: usize,
        const BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
    > Default for ObjectAuthority<BUFFERS, BYTES, DEVICES, DEVICE_ATTACHMENTS>
{
    fn default() -> Self {
        Self::new()
    }
}

impl<
        const BUFFERS: usize,
        const BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
    > ObjectAccess for ObjectAuthority<BUFFERS, BYTES, DEVICES, DEVICE_ATTACHMENTS>
{
    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        match object.kind {
            HandleType::Buffer => self.buffers.current_revocation(object),
            HandleType::Device => self.devices.current_revocation(object),
            _ => Err(KernelStatus::WrongHandleType),
        }
    }

    fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
        if object.kind != HandleType::Buffer {
            return Err(KernelStatus::WrongHandleType);
        }
        self.buffers.buffer_len(object)
    }

    fn read_buffer_exact(&self, object: ObjectRef, output: &mut [u8]) -> Result<(), KernelStatus> {
        if object.kind != HandleType::Buffer {
            return Err(KernelStatus::WrongHandleType);
        }
        self.buffers.read_buffer_exact(object, output)
    }

    fn preflight_generic_ipc_transfer(&self, object: ObjectRef) -> Result<(), KernelStatus> {
        if object.kind == HandleType::Buffer {
            self.buffers.preflight_generic_ipc_transfer(object)
        } else {
            Ok(())
        }
    }

    fn ipc_bulk_buffer_for_invocation(
        &self,
        invocation: ObjectRef,
    ) -> Result<Option<ObjectRef>, KernelStatus> {
        self.bulk_buffer_for_invocation(invocation)
    }

    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        match object.kind {
            HandleType::Buffer => self.buffers.retain(object),
            HandleType::Device => self.devices.retain(object),
            _ => Err(KernelStatus::WrongHandleType),
        }
    }

    fn release(&mut self, object: ObjectRef) {
        match object.kind {
            HandleType::Buffer => self.buffers.release(object),
            HandleType::Device => self.devices.release(object),
            _ => {}
        }
    }
}

impl<
        const BUFFERS: usize,
        const BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
    > BulkBufferLocalWindowAccess for ObjectAuthority<BUFFERS, BYTES, DEVICES, DEVICE_ATTACHMENTS>
{
    fn describe_local_bulk_buffer(
        &self,
        object: ObjectRef,
        provider: ObjectRef,
        provider_space: AddressSpaceId,
    ) -> Result<shared::kernel_abi::BufferLocalWindowObservation, KernelStatus> {
        self.buffers
            .describe_local_bulk_window(object, provider, provider_space)
    }
}

impl<
        const BUFFERS: usize,
        const BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
    > DeviceObjectAccess for ObjectAuthority<BUFFERS, BYTES, DEVICES, DEVICE_ATTACHMENTS>
{
    fn device_binding(&self, device: ObjectRef) -> Result<DeviceBinding, KernelStatus> {
        self.devices.binding(device)
    }
}

impl<
        const BUFFERS: usize,
        const BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
    > DeviceReclaimAccess for ObjectAuthority<BUFFERS, BYTES, DEVICES, DEVICE_ATTACHMENTS>
{
    fn preflight_driver_reclaim(
        &self,
        receipt: DriverDeviceReclaimReceipt,
    ) -> Result<(), KernelStatus> {
        self.devices.preflight_driver_reclaim(receipt)
    }

    fn commit_driver_reclaim(&mut self, receipt: DriverDeviceReclaimReceipt) {
        self.devices.commit_driver_reclaim(receipt);
    }
}

/// 生产接线：控制 Buffer 不是 WaitSource（AUTH-1）。Device interrupt WaitSource
/// 由 `DeviceAuthority::interrupt_wait_source` 解释 CONTROL 与 interest mask；
/// Endpoint/Invocation 仍在 IPC composite。其它 kind 结构化拒绝，不伪造 source。
impl<
        const BUFFERS: usize,
        const BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
    > WaitObjectAccess for ObjectAuthority<BUFFERS, BYTES, DEVICES, DEVICE_ATTACHMENTS>
{
    fn resolve_wait_source(
        &self,
        object: ObjectRef,
        granted_rights: Rights,
        interests: u32,
    ) -> Result<WaitSourceId, KernelStatus> {
        match object.kind {
            HandleType::Device => {
                self.devices
                    .interrupt_wait_source(object, granted_rights, interests)
            }
            _ => Err(KernelStatus::UnsupportedOperation),
        }
    }
}

/// The current production external-object authority deliberately does not impersonate the boot
/// machine-facet authority. C3 replaces this negative seam with one composite router after the
/// active root-bound facets and the HiveBase BootMonotonic producer share a gate.
impl<
        const BUFFERS: usize,
        const BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
    > BootMonotonicClockAccess for ObjectAuthority<BUFFERS, BYTES, DEVICES, DEVICE_ATTACHMENTS>
{
    fn read_boot_monotonic_snapshot(
        &self,
        _object: ObjectRef,
        _caller: ObjectRef,
        _caller_lifecycle_epoch: LifecycleEpoch,
        _snapshot: Deadline,
    ) -> Result<Deadline, KernelStatus> {
        Err(KernelStatus::WrongHandleType)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{HandleTable, BUFFER_READ};
    use crate::lifecycle::{
        AssemblyRevision, ExitOperationId, LaunchOperationId, NoopPublication, ProcessLifecycle,
        ReclaimDomain, StartCommitAuthority, TerminationActor, TerminationCause,
    };
    use security::{Deadline, GrantBounds, GrantCeiling};

    type Life = StartCommitAuthority<1, 1, 1, 4, 1, 1, NoopPublication, 17>;
    type Objects = ObjectAuthority<2, 64>;

    fn grant() -> GrantCeiling {
        GrantCeiling::new(
            GrantBounds::new(BUFFER_READ, Deadline::new(100, 3), 8, 0),
            RevocationStamp::new(11, 9),
        )
    }

    fn start_live(life: &mut Life) -> crate::capability::ObjectRef {
        let authority = life
            .mint_launch_authority(crate::lifecycle::testutil::fixture_scope(30))
            .unwrap();
        let launch = LaunchOperationId::new(30).unwrap();
        let assembly = AssemblyRevision::new(60).unwrap();
        let space = life
            .mint_sealed_address_space(crate::lifecycle::testutil::fixture_layout(launch, assembly))
            .unwrap();
        let words = crate::lifecycle::testutil::fixture_words(launch, assembly, 30);
        let mut source: HandleTable<4> = HandleTable::new();
        let prepared =
            crate::lifecycle::testutil::prepare_launch(life, &mut source, authority, space, &words)
                .unwrap();
        let permit = crate::lifecycle::testutil::resolve_ref(
            &source,
            prepared.permit,
            shared::kernel_abi::HandleType::StartPermit,
        )
        .unwrap();
        let plan = life
            .start_commit_preflight(
                &mut source,
                permit,
                &mut Objects::new(),
                Deadline::new(50, 3),
            )
            .unwrap();
        life.commit_start(&mut source, plan);
        crate::lifecycle::testutil::resolve_ref(
            &source,
            prepared.process,
            shared::kernel_abi::HandleType::Process,
        )
        .unwrap()
    }

    #[test]
    fn file_and_endpoint_kinds_are_not_owned_here() {
        let objects = Objects::new();
        let file = ObjectRef::new(HandleType::File, 0, 1).unwrap();
        let endpoint = ObjectRef::new(HandleType::Endpoint, 0, 1).unwrap();
        assert_eq!(
            objects.current_revocation(file),
            Err(KernelStatus::WrongHandleType)
        );
        assert_eq!(
            objects.buffer_len(endpoint),
            Err(KernelStatus::WrongHandleType)
        );
    }

    /// control Buffer 不是 WaitSource--resolve_wait_source 必须结构化
    /// 拒绝（waitable arena 接入前的 production 语义），不伪造 source。
    #[test]
    fn control_buffer_is_not_a_wait_source() {
        use crate::wait::WaitObjectAccess;

        let mut objects = ObjectAuthority::<1, 64>::new();
        let buffer = objects.mint_buffer(b"ctrl").unwrap();
        // 即使 grant 满权、interest 全置，解析仍先于解释被拒绝。
        assert_eq!(
            objects.resolve_wait_source(buffer, Rights::from_bits(u64::MAX), u32::MAX),
            Err(KernelStatus::UnsupportedOperation)
        );
    }

    #[test]
    fn vacant_device_wait_is_delegated_not_structurally_rejected() {
        use crate::wait::WaitObjectAccess;
        use shared::kernel_abi::DEVICE_READY_INTERRUPT_PENDING;

        let objects = Objects::new();
        let device = ObjectRef::new(HandleType::Device, 0, 1).unwrap();
        assert_eq!(
            objects.resolve_wait_source(
                device,
                crate::device::DEVICE_CONTROL,
                DEVICE_READY_INTERRUPT_PENDING,
            ),
            Err(KernelStatus::InvalidHandle)
        );
    }

    #[test]
    fn minted_buffer_survives_live_install_and_is_released_on_finalize() {
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let mut objects = Objects::new();
        let process = start_live(&mut life);
        let buffer = objects.mint_buffer(b"grant-window").unwrap();
        assert_eq!(objects.buffer_references(buffer), Ok(1));
        life.install_live(process, buffer, grant()).unwrap();
        assert_eq!(objects.buffer_references(buffer), Ok(1));

        let exit = ExitOperationId::new(80).unwrap();
        let fact = life
            .declare_exit(
                process,
                exit,
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                0,
            )
            .unwrap();
        assert_eq!(fact.attachment_count, 1);
        assert_eq!(fact.attachments[0], Some(buffer));

        life.begin_reclaim(process, exit).unwrap();
        life.record_reclaim_receipt(process, exit, ReclaimDomain::HandleTable)
            .unwrap();
        life.record_reclaim_receipt(process, exit, ReclaimDomain::AddressSpace)
            .unwrap();
        assert_eq!(
            life.finalize(process, exit, &mut objects),
            Ok(crate::lifecycle::FinalizedFact {
                process,
                exit,
                threads_released: 1,
                handles_closed: 1,
            })
        );
        assert_eq!(
            life.process_lifecycle(process),
            Ok(ProcessLifecycle::Completed)
        );
        assert_eq!(
            objects.buffer_references(buffer),
            Err(KernelStatus::StaleHandle)
        );
    }
}
