//! 非 IPC typed object 的 composite authority。
//!
//! 按 docs/architecture/kernel/ipc.md §2.16 AUTH-1：`IpcObjectRouter` 只路由 Endpoint/Invocation/Reply；Buffer 和
//! File/device 必须落在 IPC 模块之外。本类型拥有不可变控制 [`BufferArena`] 与
//! driver-local [`DeviceAuthority`]，对其它 kind 返回 `WrongHandleType`。它仍是
//! host-testable mechanism：控制 Buffer 不是 MM-backed 数据面；Device MMIO 与 DMA pin
//! 已有各自的 VS/HS authority composite seam，formal G-stage/MMIO private transport 也已闭合；
//! IOMMU-or-bounce backend 与 production generation owner/trap adapter 尚未原子接线。

use core::mem::MaybeUninit;

use crate::buffer::{
    BufferArena, BulkBufferBinding, BulkBufferCustodyPhase, BulkBufferMappingPublicationReceipt,
    BulkBufferMappingTerminalReceipt, ClosedBulkBufferTerminal, PreparedBulkBufferCustody,
    PreparedBulkBufferPublication, PreparedBulkBufferTerminal, PreparedDmaWindowPublication,
};
use crate::capability::{ObjectAccess, ObjectRef};
use crate::byte_channel::ByteChannelArena;
use crate::device::{
    DeviceAuthority, DeviceBinding, DeviceLeaseReceipt, DeviceObjectAccess, DeviceReclaimAccess,
    DmaPinAuthority, DmaPinId, DriverDeviceReclaimReceipt, MmDmaPinPlan, PinnedDmaBufferReceipt,
};
use crate::endpoint::EndpointPublication;
use crate::invocation::{BulkTerminalDisposition, InvocationTerminalCause};
use crate::lifecycle::{AddressSpaceId, LifecycleEpoch};
use crate::wait::{WaitObjectAccess, WaitSourceId};
use security::Deadline;
use security::{RevocationStamp, Rights};
use shared::kernel_abi::{HandleType, KernelStatus, RawHandle, VirtualLayoutReservationId};

#[cfg(feature = "c4-memory-import")]
#[path = "objects_sealed.rs"]
mod sealed;
#[cfg(feature = "c4-memory-import")]
pub(crate) use sealed::{
    Creation as SourceCreation, GatewayAction as SourceGatewayAction, OwnedSourceReference,
    PackageKeeper, SourceD90Coverage, SourceId,
};
#[cfg(feature = "c4-memory-import")]
pub(crate) use sealed::{GatewayAction as SealedCacheAction, OrdinaryOutputCreation, OrdinaryOutputId,
    SealedOrdinaryOutputPage, ReleasedOrdinaryOutput};

#[cfg(all(test, feature = "c4-memory-import"))]
pub(crate) use sealed::tests::death_fixture_gateway as source_death_fixture_gateway;
#[cfg(all(test, feature = "c4-memory-import"))]
pub(crate) use sealed::tests::sealed_reply_fixture as sealed_source_reply_fixture;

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
    ) -> Result<(Deadline, u64), KernelStatus>;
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
    byte_channels: ByteChannelArena<BUFFERS, BYTES>,
    devices: DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    dma_pins: DmaPinAuthority<PRODUCTION_DMA_PINS>,
    #[cfg(feature = "c4-memory-import")]
    sealed_objects: sealed::SealedObjects<BUFFERS>,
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
            byte_channels: ByteChannelArena::new(),
            devices: DeviceAuthority::new(),
            dma_pins: DmaPinAuthority::new(),
            #[cfg(feature = "c4-memory-import")]
            sealed_objects: sealed::SealedObjects::new(),
        }
    }

    pub(crate) fn init_in_place(out: &mut MaybeUninit<Self>) {
        assert!(BUFFERS <= RawHandle::SLOT_MASK as usize + 1);
        assert!(DEVICES <= u32::MAX as usize);
        assert!(DEVICE_ATTACHMENTS <= u32::MAX as usize);
        assert!(PRODUCTION_DMA_PINS <= u32::MAX as usize);
        let this = out.as_mut_ptr();
        // SAFETY: each nested authority is initialized exactly once before publication.
        unsafe {
            BufferArena::init_in_place(
                &mut *core::ptr::addr_of_mut!((*this).buffers)
                    .cast::<MaybeUninit<BufferArena<BUFFERS, BYTES>>>(),
            );
            ByteChannelArena::init_in_place(
                &mut *core::ptr::addr_of_mut!((*this).byte_channels)
                    .cast::<MaybeUninit<ByteChannelArena<BUFFERS, BYTES>>>(),
            );
            DeviceAuthority::init_in_place(
                &mut *core::ptr::addr_of_mut!((*this).devices)
                    .cast::<MaybeUninit<DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>>>(),
            );
            DmaPinAuthority::init_in_place(
                &mut *core::ptr::addr_of_mut!((*this).dma_pins)
                    .cast::<MaybeUninit<DmaPinAuthority<PRODUCTION_DMA_PINS>>>(),
            );
            #[cfg(feature = "c4-memory-import")]
            sealed::SealedObjects::init_in_place(
                &mut *core::ptr::addr_of_mut!((*this).sealed_objects)
                    .cast::<MaybeUninit<sealed::SealedObjects<BUFFERS>>>(),
            );
        }
    }

    pub(crate) fn has_bulk_participant(&self, process: ObjectRef) -> Result<bool, KernelStatus> {
        self.buffers.has_bulk_participant(process)
    }

    pub(crate) fn byte_channels(&self) -> &ByteChannelArena<BUFFERS, BYTES> { &self.byte_channels }
    pub(crate) fn byte_channels_mut(&mut self) -> &mut ByteChannelArena<BUFFERS, BYTES> { &mut self.byte_channels }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn begin_source(
        &mut self,
        creation: SourceCreation,
        reservation: crate::capability::ReservedSourceHandle,
    ) -> Result<SourceId, (KernelStatus, crate::capability::ReservedSourceHandle)> {
        self.sealed_objects.begin(creation, reservation)
    }

    /// Internal creator mechanism only; the runtime joint authenticates current custody.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn begin_ordinary_output(&mut self, creation: OrdinaryOutputCreation) -> Result<OrdinaryOutputId, KernelStatus> {
        self.sealed_objects.begin_output(creation)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn ordinary_output_creation(&self, id: OrdinaryOutputId) -> Result<OrdinaryOutputCreation, KernelStatus> {
        self.sealed_objects.output_creation(id)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn sealed_ordinary_output_page(&self, id: OrdinaryOutputId,
        owner: crate::lifecycle::OrdinaryInitialViewOwner, page_index: u64,
    ) -> Result<SealedOrdinaryOutputPage<'_>, KernelStatus> {
        self.sealed_objects.sealed_output_page(id, owner, page_index)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn released_ordinary_output(&self, id: OrdinaryOutputId,
        owner: crate::lifecycle::OrdinaryInitialViewOwner,
    ) -> Result<ReleasedOrdinaryOutput<'_>, KernelStatus> {
        self.sealed_objects.released_output(id, owner)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn release_ordinary_output_cache<T: crate::boot_resident_gateway::BootResidentExchangeTransport,
        const S: usize, const P: usize, const A: usize>(
        &mut self, id: OrdinaryOutputId, owner: crate::lifecycle::OrdinaryInitialViewOwner,
        resident: &mut crate::fault::ResidentPageAuthority<P,A>,
        gateway: &mut crate::boot_resident_gateway::BootResidentGatewayAdapter<T,S>,
    ) -> Result<(), crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure> {
        self.sealed_objects.release_output_cache(id, owner, resident, gateway)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn close_ordinary_output_one<T: crate::boot_resident_gateway::BootResidentExchangeTransport,
        const S: usize, const P: usize, const A: usize>(
        &mut self, id: OrdinaryOutputId, owner: crate::lifecycle::OrdinaryInitialViewOwner,
        resident: &mut crate::fault::ResidentPageAuthority<P,A>,
        gateway: &mut crate::boot_resident_gateway::BootResidentGatewayAdapter<T,S>, release_only: bool,
    ) -> Result<bool, crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure> {
        self.sealed_objects.close_output_one(id, owner, resident, gateway, release_only)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn ordinary_output_physically_closed(&self, id: OrdinaryOutputId,
        owner: crate::lifecycle::OrdinaryInitialViewOwner,
    ) -> Result<bool, KernelStatus> {
        self.sealed_objects.output_physically_closed(id, owner)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn ordinary_output_prepare_may_be_absent(&self, id: OrdinaryOutputId) -> Result<bool, KernelStatus> {
        self.sealed_objects.output_prepare_may_be_absent(id)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn close_ordinary_output(&mut self, id: OrdinaryOutputId, owner: crate::lifecycle::OrdinaryInitialViewOwner) -> Result<(), KernelStatus> {
        self.sealed_objects.close_output(id, owner)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn preflight_ordinary_output_closing(&self, id: OrdinaryOutputId, owner: crate::lifecycle::OrdinaryInitialViewOwner) -> Result<(), KernelStatus> {
        self.sealed_objects.preflight_output_closing(id, owner)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn retire_ordinary_output(&mut self, id: OrdinaryOutputId, owner: crate::lifecycle::OrdinaryInitialViewOwner) -> Result<(), KernelStatus> {
        self.sealed_objects.retire_output(id, owner)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn drive_ordinary_output<T: crate::boot_resident_gateway::BootResidentExchangeTransport,
        const S: usize, const P: usize, const A: usize>(
        &mut self, id: OrdinaryOutputId, owner: crate::lifecycle::OrdinaryInitialViewOwner,
        action: SealedCacheAction<'_>, resident: &mut crate::fault::ResidentPageAuthority<P,A>,
        gateway: &mut crate::boot_resident_gateway::BootResidentGatewayAdapter<T,S>,
    ) -> Result<(), crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure> {
        self.sealed_objects.drive_output(id, owner, action, resident, gateway)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn seal_ordinary_output_with<
        T: crate::boot_resident_gateway::BootResidentExchangeTransport,
        const S: usize, const P: usize, const A: usize, F: FnMut() -> Result<(), KernelStatus>,
    >(
        &mut self, id: OrdinaryOutputId, owner: crate::lifecycle::OrdinaryInitialViewOwner,
        resident: &mut crate::fault::ResidentPageAuthority<P, A>,
        gateway: &mut crate::boot_resident_gateway::BootResidentGatewayAdapter<T, S>, recheck: F,
    ) -> Result<(), crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure> {
        self.sealed_objects.seal_output_with(id, owner, resident, gateway, recheck)
    }

    /// Advance exactly one OrdinaryOutput Provision effect under the runtime's current
    /// creator/namespace gate. The closure is called at the HS boundary; unknown outcomes
    /// remain in the original CacheObject custody/resident reservation for exact replay.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn provision_ordinary_output_one_with<
        T: crate::boot_resident_gateway::BootResidentExchangeTransport,
        const S: usize,
        const P: usize,
        const A: usize,
        F: FnMut() -> Result<(), KernelStatus>,
    >(
        &mut self,
        id: OrdinaryOutputId,
        owner: crate::lifecycle::OrdinaryInitialViewOwner,
        resident: &mut crate::fault::ResidentPageAuthority<P, A>,
        gateway: &mut crate::boot_resident_gateway::BootResidentGatewayAdapter<T, S>,
        recheck: F,
    ) -> Result<bool, crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure> {
        self.sealed_objects.drive_output_provision_one_with(
            id, owner, resident, gateway, recheck,
        )
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn find_source_creation(
        &self,
        creation: SourceCreation,
    ) -> Result<Option<SourceId>, KernelStatus> {
        self.sealed_objects.find_creation(creation)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn validate_source_factory_admission_order(
        &self,
        producer: crate::capability::SourceProducerKey,
    ) -> Result<(), KernelStatus> {
        self.sealed_objects
            .validate_factory_admission_order(producer)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn prepare_source_factory_birth<const H: usize>(
        &self,
        creation: SourceCreation,
        table: &crate::capability::HandleTable<H>,
    ) -> Result<sealed::PreparedFactoryBirth, KernelStatus> {
        self.sealed_objects.prepare_factory_birth(creation, table)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn revalidate_source_factory_birth<const H: usize>(
        &self,
        table: &crate::capability::HandleTable<H>,
        prepared: &sealed::PreparedFactoryBirth,
    ) -> Result<(), KernelStatus> {
        self.sealed_objects
            .revalidate_factory_birth(table, prepared)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn commit_source_factory_birth<const H: usize>(
        &mut self,
        table: &mut crate::capability::HandleTable<H>,
        prepared: sealed::PreparedFactoryBirth,
    ) -> SourceId {
        self.sealed_objects.commit_factory_birth(table, prepared)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn source_prepare_may_be_absent(&self, id: SourceId) -> Result<bool, KernelStatus> {
        self.sealed_objects.prepare_may_be_absent(id)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn cancelled_source_reservation(
        &mut self,
        id: SourceId,
    ) -> Result<Option<crate::capability::ReservedSourceHandle>, KernelStatus> {
        self.sealed_objects.cancelled_reservation(id)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn preflight_cancelled_source_reservation<const H: usize>(
        &self,
        id: SourceId,
        table: &crate::capability::HandleTable<H>,
    ) -> Result<(), KernelStatus> {
        self.sealed_objects
            .preflight_cancelled_reservation(id, table)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn source_creation(&self, id: SourceId) -> Result<SourceCreation, KernelStatus> {
        self.sealed_objects.creation(id)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn find_source_factory_producer(
        &self,
        producer: crate::capability::SourceProducerKey,
    ) -> Result<Option<SourceId>, KernelStatus> {
        self.sealed_objects.find_factory_producer(producer)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn source_factory_state(
        &self,
        id: SourceId,
    ) -> Result<shared::memory_service::MmSourceFactoryState, KernelStatus> {
        self.sealed_objects.factory_state(id)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn register_source_business_custody(
        &mut self,
        id: SourceId,
    ) -> Result<(), KernelStatus> {
        self.sealed_objects.register_business_custody(id)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn source_business_pending(&self, id: SourceId) -> Result<bool, KernelStatus> {
        self.sealed_objects.business_pending(id)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn acknowledge_source_business(&mut self, id: SourceId) -> Result<(), KernelStatus> {
        self.sealed_objects.acknowledge_business(id)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn source_business_owner_terminated(
        &mut self,
        fact: &crate::lifecycle::TerminationFact,
    ) {
        self.sealed_objects.business_owner_terminated(fact)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn prepare_source_mm_death<const H: usize>(
        &self,
        active: crate::memory_control::ActiveMemoryControlFact,
        table: &crate::capability::HandleTable<H>,
        validate: impl FnMut(SourceId) -> Result<(), KernelStatus>,
    ) -> Result<Option<SourceD90Coverage>, KernelStatus> {
        self.sealed_objects
            .prepare_mm_death(active, table, validate)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn commit_source_mm_death(&mut self, coverage: &SourceD90Coverage) {
        self.sealed_objects.commit_mm_death(coverage);
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn source_generation_complete(&self, generation: u64) -> bool {
        self.sealed_objects.generation_complete(generation)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn cancel_source_build(&mut self, id: SourceId) -> Result<(), KernelStatus> {
        self.sealed_objects.cancel_build(id)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn cancel_source_factory<const H: usize>(
        &mut self,
        id: SourceId,
        table: &mut crate::capability::HandleTable<H>,
    ) -> Result<(), KernelStatus> {
        if self.sealed_objects.preflight_factory_cancel(id)? {
            let (raw, _) = table
                .unique_occupied_handle_for_object(id.object())?
                .ok_or(KernelStatus::WouldBlock)?;
            self.sealed_objects.preflight_release(id, 1)?;
            table
                .close(raw, self)
                .expect("factory cancellation retains the sole local lease");
        }
        self.sealed_objects.commit_factory_cancel(id);
        Ok(())
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn source_observation(
        &self,
        id: SourceId,
    ) -> Result<shared::sealed_object::Observation, KernelStatus> {
        self.sealed_objects.observation(id)
    }

    /// Read the original sealed binding through an actual current holder. This is immutable:
    /// no reference, reservation, residency or accounting state is created or consumed.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn prepare_source_observation<const H: usize>(
        &self,
        table: &crate::capability::HandleTable<H>,
        request: shared::kernel_abi::CapInvokeRequest,
        now: Deadline,
    ) -> Result<shared::sealed_object::Observation, KernelStatus> {
        shared::sealed_object::validate_observation_request(request)?;
        self.authorize_source_read(table, request, now)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn prepare_source_content<const H: usize>(
        &self, table: &crate::capability::HandleTable<H>,
        request: shared::kernel_abi::CapInvokeRequest, now: Deadline,
    ) -> Result<shared::workspace_memory_gateway::MemoryOperationRequest, KernelStatus> {
        shared::sealed_object::validate_content_request(request)?;
        let observation = self.authorize_source_read(table, request, now)?;
        let (offset, bytes) = shared::sealed_object::content_read_range(request.inline_words[1]);
        if offset.checked_add(bytes as u64).is_none_or(|end| end > observation.content.byte_length) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let capability = table.resolve(request.target, HandleType::Source, Rights::NONE)?;
        Ok(self.source_creation(SourceId::from_object(capability.object)?)?.residency)
    }

    #[cfg(feature = "c4-memory-import")]
    fn authorize_source_read<const H: usize>(
        &self, table: &crate::capability::HandleTable<H>,
        request: shared::kernel_abi::CapInvokeRequest, now: Deadline,
    ) -> Result<shared::sealed_object::Observation, KernelStatus> {
        if request.deadline.clock_epoch != now.clock_epoch {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        if now.ticks >= request.deadline.ticks {
            return Err(KernelStatus::DeadlineExceeded);
        }
        let required = Rights::from_bits(shared::sealed_object::SOURCE_RIGHT_READ);
        let capability = table.resolve(request.target, HandleType::Source, required)?;
        let id = SourceId::from_object(capability.object)?;
        let observation = self.source_observation(id)?;
        capability.grant.permits(
            required, now, observation.content.page_count(), self.current_revocation(capability.object)?,
        ).map_err(crate::capability::map_grant_use_error)?;
        Ok(observation)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn close_source_keeper(&mut self, keeper: PackageKeeper) -> bool {
        self.sealed_objects.close_keeper(keeper)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn evict_unused_source_cache<const H: usize>(
        &mut self,
        id: SourceId,
        table: &mut crate::capability::HandleTable<H>,
    ) -> Result<bool, KernelStatus> {
        if !self.sealed_objects.cache_has_no_consumers(id)? {
            return Ok(false);
        }
        self.cancel_source_factory(id, table)?;
        Ok(true)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn next_source_closure(&self) -> Option<SourceId> {
        self.sealed_objects.next_closure()
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn retire_source(&mut self, id: SourceId) -> Result<(), KernelStatus> {
        self.sealed_objects.retire(id)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn drive_source_cache<
        T: crate::boot_resident_gateway::BootResidentExchangeTransport,
        const S: usize,
        const P: usize,
        const A: usize,
    >(
        &mut self,
        id: SourceId,
        action: SourceGatewayAction<'_>,
        resident: &mut crate::fault::ResidentPageAuthority<P, A>,
        gateway: &mut crate::boot_resident_gateway::BootResidentGatewayAdapter<T, S>,
    ) -> Result<
        Option<OwnedSourceReference>,
        crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure,
    > {
        self.sealed_objects.drive(id, action, resident, gateway)
    }

    /// The authenticated producer holds the canonical MM table through this complete gate.
    /// Unknown Seal keeps its original token inside Source; a successful receipt publishes
    /// that initial reference into the pre-reserved slot and retains the actual cache keeper.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn preflight_source_publication<const H: usize>(
        &self,
        id: SourceId,
        table: &crate::capability::HandleTable<H>,
        grant: security::GrantCeiling,
    ) -> Result<RawHandle, KernelStatus> {
        table.preflight_source_publication(
            self.sealed_objects.publication_reservation(id)?,
            id.object(),
            grant,
        )
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn commit_source_publication<const H: usize>(
        &mut self,
        table: &mut crate::capability::HandleTable<H>,
        reference: OwnedSourceReference,
        grant: security::GrantCeiling,
        raw: RawHandle,
    ) {
        let id = reference.id;
        table.commit_source_publication(reference.reservation, id.object(), grant, raw);
        self.sealed_objects.commit_keeper_reference(id);
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn seal_source_into<
        T: crate::boot_resident_gateway::BootResidentExchangeTransport,
        const H: usize,
        const S: usize,
        const P: usize,
        const A: usize,
    >(
        &mut self,
        id: SourceId,
        table: &mut crate::capability::HandleTable<H>,
        grant: security::GrantCeiling,
        resident: &mut crate::fault::ResidentPageAuthority<P, A>,
        gateway: &mut crate::boot_resident_gateway::BootResidentGatewayAdapter<T, S>,
    ) -> Result<RawHandle, crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure> {
        use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::NotSent;
        let raw = self
            .preflight_source_publication(id, table, grant)
            .map_err(NotSent)?;
        let reference = self
            .sealed_objects
            .drive(id, SourceGatewayAction::Seal, resident, gateway)?
            .expect("Seal delivers its unique initial reference once");
        assert_eq!(reference.id, id);
        self.commit_source_publication(table, reference, grant, raw);
        Ok(raw)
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

    pub(crate) fn custodian_dma_window_to_revoke(
        &self,
        generation: crate::lifecycle::BootGenerationId,
        driver: ObjectRef,
    ) -> Result<Option<ObjectRef>, KernelStatus> {
        self.buffers
            .custodian_dma_window_to_revoke(generation, driver)
    }

    pub(crate) fn revoke_custodian_dma_window(
        &mut self,
        generation: crate::lifecycle::BootGenerationId,
        driver: ObjectRef,
        object: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let receipt = self.dma_window_receipt(object)?;
        if receipt.custodian() != driver || receipt.boot_generation() != generation {
            return Err(KernelStatus::StalePermit);
        }
        self.buffers.revoke_dma_window(object, receipt)
    }

    pub(crate) fn preflight_custodian_dma_unpin(
        &self,
        generation: crate::lifecycle::BootGenerationId,
        driver: ObjectRef,
        pin: DmaPinId,
    ) -> Result<(), KernelStatus> {
        if self.buffers.has_live_custodian_dma_window(driver) {
            return Err(KernelStatus::WrongState);
        }
        self.dma_pins
            .preflight_custodian_unpin(pin, generation, driver)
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

    pub(crate) fn caller_owned_bulk_binding(
        &self,
        object: ObjectRef,
    ) -> Result<BulkBufferBinding, KernelStatus> {
        self.buffers.caller_owned_bulk_binding(object)
    }

    pub(crate) fn revoke_caller_owned_bulk(
        &mut self,
        object: ObjectRef,
        binding: BulkBufferBinding,
    ) -> Result<(), KernelStatus> {
        self.buffers.revoke_caller_owned_bulk(object, binding)
    }

    pub(crate) fn bulk_buffer_for_invocation(
        &self,
        invocation: ObjectRef,
    ) -> Result<Option<ObjectRef>, KernelStatus> {
        self.buffers.bulk_buffer_for_invocation(invocation)
    }

    pub(crate) fn bulk_binding_for_invocation(
        &self,
        invocation: ObjectRef,
    ) -> Result<Option<(ObjectRef, BulkBufferBinding)>, KernelStatus> {
        self.buffers.bulk_binding_for_invocation(invocation)
    }

    pub(crate) fn published_bulk_read_binding(
        &self,
        invocation: ObjectRef,
    ) -> Result<(ObjectRef, BulkBufferBinding, u64), KernelStatus> {
        self.buffers.published_bulk_read_binding(invocation)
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

    pub(crate) fn create_peer_bulk_buffer(
        &mut self,
        binding: crate::buffer::PeerBulkBufferBinding,
    ) -> Result<ObjectRef, KernelStatus> {
        self.buffers.create_peer_bulk(binding)
    }

    pub(crate) fn create_peer_receive_buffer(
        &mut self,
        binding: crate::buffer::PeerReceiveBufferBinding,
    ) -> Result<ObjectRef, KernelStatus> {
        self.buffers.create_peer_receive(binding)
    }

    pub(crate) fn bind_peer_receive_window(
        &mut self,
        buffer: ObjectRef,
        provider: ObjectRef,
        provider_space: AddressSpaceId,
        gva: u64,
        length: u64,
    ) -> Result<shared::kernel_abi::BufferLocalWindowObservation, KernelStatus> {
        self.buffers.bind_peer_receive_window(buffer, provider, provider_space, gva, length)
    }

    pub(crate) fn peer_receive_buffer_binding(
        &self,
        buffer: ObjectRef,
    ) -> Result<crate::buffer::PeerReceiveBufferBinding, KernelStatus> {
        self.buffers.peer_receive_binding(buffer)
    }

    pub(crate) fn peer_bulk_buffer_for_request(
        &self,
        generation: crate::lifecycle::BootGenerationId,
        owner: ObjectRef,
        request_id: u64,
    ) -> Result<Option<(ObjectRef, crate::buffer::PeerBulkBufferBinding)>, KernelStatus> {
        self.buffers.peer_bulk_for_request(generation, owner, request_id)
    }

    pub(crate) fn peer_bulk_buffer_binding(
        &self,
        buffer: ObjectRef,
    ) -> Result<crate::buffer::PeerBulkBufferBinding, KernelStatus> {
        self.buffers.peer_bulk_binding(buffer)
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
        disposition: BulkTerminalDisposition,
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
            disposition,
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

    pub(crate) fn prepare_bulk_buffer_terminal(
        &mut self,
        object: ObjectRef,
        invocation: ObjectRef,
        cause: InvocationTerminalCause,
    ) -> Result<PreparedBulkBufferTerminal, KernelStatus> {
        self.buffers
            .prepare_bulk_buffer_terminal(object, invocation, cause)
    }

    pub(crate) fn preflight_bulk_buffer_terminal(
        &self,
        prepared: &PreparedBulkBufferTerminal,
    ) -> Result<(), KernelStatus> {
        self.buffers.preflight_bulk_buffer_terminal(prepared)
    }

    /// Reopen the exact Published custody journal when terminal preparation failed before any
    /// mapping/provider visibility effect committed.
    pub(crate) fn abort_bulk_buffer_terminal(&mut self, prepared: PreparedBulkBufferTerminal) {
        self.buffers.abort_bulk_buffer_terminal(prepared);
    }

    /// Consume the exact provider-unmap/terminal closure. The invisible custody
    /// reference remains held until the outer capability transaction has closed provider
    /// visibility and fixed caller-visible terminal state.
    pub(crate) fn commit_bulk_buffer_terminal(
        &mut self,
        prepared: PreparedBulkBufferTerminal,
        receipt: BulkBufferMappingTerminalReceipt,
    ) -> ClosedBulkBufferTerminal {
        self.buffers.commit_bulk_buffer_terminal(prepared, receipt)
    }

    pub(crate) fn preflight_close_bulk_buffer_terminal(
        &self,
        closed: &ClosedBulkBufferTerminal,
    ) -> Result<(), KernelStatus> {
        self.buffers.preflight_close_bulk_buffer_terminal(closed)
    }

    pub(crate) fn close_bulk_buffer_terminal(&mut self, closed: ClosedBulkBufferTerminal) {
        self.buffers.close_bulk_buffer_terminal(closed);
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
            HandleType::ByteSource | HandleType::ByteSink => self.byte_channels.current_revocation(object),
            HandleType::Device => self.devices.current_revocation(object),
            #[cfg(feature = "c4-memory-import")]
            HandleType::Source => self
                .sealed_objects
                .current_revocation(SourceId::from_object(object)?),
            _ => Err(KernelStatus::WrongHandleType),
        }
    }

    fn preflight_final_reference_release(
        &self,
        object: ObjectRef,
        count: u32,
    ) -> Result<(), KernelStatus> {
        match object.kind {
            HandleType::ByteSource | HandleType::ByteSink => self.byte_channels.validate_release(object, count),
            HandleType::Buffer => self
                .buffers
                .preflight_final_reference_release(object, count),
            HandleType::Device => self
                .devices
                .preflight_final_reference_release(object, count),
            #[cfg(feature = "c4-memory-import")]
            HandleType::Source => self
                .sealed_objects
                .preflight_release(SourceId::from_object(object)?, count),
            _ => Err(KernelStatus::WrongHandleType),
        }
    }

    fn external_wait_source(&self, object: ObjectRef, rights: Rights, interests: u32)
        -> Result<WaitSourceId, KernelStatus> {
        self.resolve_wait_source(object, rights, interests)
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
        #[cfg(feature = "c4-memory-import")]
        if object.kind == HandleType::Source {
            return self
                .sealed_objects
                .current_revocation(SourceId::from_object(object)?)
                .map(|_| ());
        }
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

    fn ipc_peer_receive_buffer_binding(&self, buffer: ObjectRef)
        -> Result<Option<crate::buffer::PeerReceiveBufferBinding>, KernelStatus> {
        match self.buffers.peer_receive_binding(buffer) {
            Ok(binding) => Ok(Some(binding)),
            Err(KernelStatus::WrongHandleType) => Ok(None),
            Err(status) => Err(status),
        }
    }

    fn preflight_handle_duplicate(&self, object: ObjectRef) -> Result<(), KernelStatus> {
        if object.kind == HandleType::Buffer { self.buffers.preflight_handle_duplicate(object) } else { Ok(()) }
    }

    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        match object.kind {
            HandleType::Buffer => self.buffers.retain(object),
            HandleType::ByteSource | HandleType::ByteSink => self.byte_channels.retain(object),
            HandleType::Device => self.devices.retain(object),
            #[cfg(feature = "c4-memory-import")]
            HandleType::Source => self.sealed_objects.retain(SourceId::from_object(object)?),
            _ => Err(KernelStatus::WrongHandleType),
        }
    }

    fn release_with_wait_core<const T: usize, const S: usize, const R: usize>(
        &mut self, object: ObjectRef, waits: &mut crate::wait::WaitCore<T, S, R>,
    ) -> [crate::wait::WakeBatch<T>; 2] {
        if matches!(object.kind, HandleType::ByteSource | HandleType::ByteSink) {
            return self.byte_channels.release(waits, object)
                .expect("same-gate exact Byte reference release");
        }
        self.release(object);
        [crate::wait::WakeBatch::new(), crate::wait::WakeBatch::new()]
    }

    fn preflight_release_with_wait_core<const T: usize, const S: usize, const R: usize>(
        &self, object: ObjectRef, count: u32, waits: &crate::wait::WaitCore<T, S, R>,
    ) -> Result<(), KernelStatus> {
        if matches!(object.kind, HandleType::ByteSource | HandleType::ByteSink) {
            self.byte_channels.preflight_release(waits, object, count)
        } else { self.preflight_final_reference_release(object, count) }
    }

    fn release(&mut self, object: ObjectRef) {
        match object.kind {
            HandleType::Buffer => self.buffers.release(object),
            HandleType::ByteSource | HandleType::ByteSink => self.byte_channels.release_retained(object),
            HandleType::Device => self.devices.release(object),
            #[cfg(feature = "c4-memory-import")]
            HandleType::Source => self
                .sealed_objects
                .release(SourceId::from_object(object).expect("typed Source reference")),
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
        if self.dma_pins.has_custodian_pin(receipt.driver())
            || self.buffers.has_live_custodian_dma_window(receipt.driver())
        {
            return Err(KernelStatus::StalePermit);
        }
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
            HandleType::ByteSource | HandleType::ByteSink => self.byte_channels.wait_source(object, granted_rights, interests),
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
    ) -> Result<(Deadline, u64), KernelStatus> {
        Err(KernelStatus::WrongHandleType)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    type Objects = ObjectAuthority<2, 64>;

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
}
