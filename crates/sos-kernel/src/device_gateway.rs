//! VS kernel 对 HiveBase physical-device gateway 的唯一适配层。
//!
//! VU descriptor 不会进入本模块。上层 activation composite 必须先验证 resource-service
//! policy permit 与 live `SealedCaller`，再调用 [`DeviceGatewaySession::acquire`]；返回的
//! physical grant 仍需与本地 Process/AddressSpace 联结，不能直接成为 DeviceHandle。

use crate::boot_generation_ledger::DeviceGatewayOperationAuthority;
use crate::capability::{
    map_grant_use_error, HandleTable, ObjectAccess, ObjectRef, BUFFER_BIND_DMA, BUFFER_READ,
};
#[cfg(test)]
use crate::device::DeviceInterruptDelivery;
use crate::device::{
    DeviceActivationOutcome, DeviceActivationPermitArena, DeviceActivationPermitId,
    DeviceAttachmentCommitReceipt, DeviceAttachmentDetachReceipt, DeviceAttachmentId,
    DeviceAuthority, DeviceDmaRequest, DeviceLeaseReceipt, DeviceMappingId, DeviceMmioMappingState,
    DeviceMmioRequest, DeviceReleasedReceipt, DeviceRevokeRequest, DmaBackingPinReceipt,
    DmaBackingUnpinReceipt, DmaBackingUnpinRequest, DmaDeviceQuiesceReceipt, DmaPinAuthority,
    MmDmaPinPlan, PrepareDmaPinUseOutcome, PreparedDmaPinTransaction, PreparedDmaPinUse,
    DEVICE_BIND_DMA, DEVICE_CONTROL, DEVICE_MAP_MMIO,
};
use crate::fault::{ResidentDmaBackingFact, ResidentPageAuthority, MAX_RESIDENT_DMA_PIN_PAGES};
use crate::lifecycle::{ProcessHandleTableAccess, ProcessPublicationAccess, StartCommitAuthority};
use crate::objects::ObjectAuthority;
use crate::wait::WaitCore;
use core::sync::atomic::{fence, Ordering};
use security::{Deadline, Rights};
#[cfg(target_arch = "riscv64")]
use shared::device_gateway::DEVICE_GATEWAY_EXTENSION;
use shared::device_gateway::{
    DeviceApertureId, DeviceClass, DeviceGatewayFunction, DeviceGatewayOperationId,
    DeviceGatewayStatus, DeviceInterruptClaimGrant, DeviceInterruptRouteId, DeviceLeaseId,
    DeviceMmioApertureGrant, DeviceMmioUnmapReceipt, DeviceWindowGrant, DmaBackingControlBlock,
    DmaBackingControlPhase, DmaBackingControlRecord, DmaBackingPinGrant, DmaBackingPinId,
    DmaBackingUnpinGrant, DmaDeviceAddress, DmaDeviceBindingGrant, DmaDeviceBindingId,
    DmaDeviceUnmapReceipt, DmaDirection, DmaIsolation, PhysicalDeviceId, PhysicalDeviceLeaseGrant,
    PhysicalDeviceQuiescedGrant, PhysicalDeviceReleasedGrant, PhysicalDeviceResolution,
    PhysicalDeviceStoppedGrant, WorkspaceResourceIdentity, DEVICE_WINDOW_LIMIT,
    DMA_CONTROL_PAGE_BYTES, DMA_CONTROL_RECORD_LIMIT,
};
use shared::kernel_abi::{
    AbsoluteDeadline, CapInvokeRequest, DeviceDmaBindDescriptor, DeviceMmioMapDescriptor,
    HandleType, InvokeMode, KernelStatus, RawHandle, TrapResultWords,
    DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT, DEVICE_OPERATION_BIND_DMA,
    DEVICE_OPERATION_DESCRIBE_BLOCK_NAMESPACE, DEVICE_OPERATION_MAP_MMIO,
    DEVICE_OPERATION_UNMAP_MMIO,
};

pub trait DeviceGatewayTransport {
    fn call(&mut self, function: DeviceGatewayFunction, args: [u64; 6]) -> [u64; 8];
}

/// Kernel side of the one generation-bound DMA control page. Implementations may expose only the
/// pre-bound page owned by the BootGeneration; no method accepts an address or creates a mapping.
pub(crate) trait DmaControlPageAccess {
    fn write_page(&mut self, page: &[u8; DMA_CONTROL_PAGE_BYTES]) -> Result<(), KernelStatus>;
    fn read_page(&mut self, page: &mut [u8; DMA_CONTROL_PAGE_BYTES]) -> Result<(), KernelStatus>;
    fn scrub_page(&mut self) -> Result<(), KernelStatus>;
}

pub struct DeviceGatewaySession<T> {
    transport: T,
    reconciliation_operation: Option<DeviceGatewayOperationId>,
    quarantined: bool,
    orphan_aperture: Option<DeviceApertureId>,
}

/// One BootGeneration's linear device authority owner. The operation namespace and private
/// HiveBase session move together so lease, MMIO, DMA, interrupt and revoke transactions cannot
/// accidentally continue through different quarantine domains.
///
/// Install only through [`DeviceGenerationOwnerSlot`]: ledger-issued operations, the exact
/// generation session and the fixed page token first move into `Armed`; the first successful
/// StartCommit which actually publishes a Device turns that exact state into this live owner.
/// The owner is deliberately not installed in the production trap router yet. Until the live
/// driver, initial Device/Buffer handles and formal trap route cut over together, Device provider
/// operations remain `UnsupportedOperation` at the trap.
#[must_use = "the generation-local gateway owner must remain live with its BootGeneration"]
pub(crate) struct DeviceGenerationOwner<T, P> {
    generation: crate::lifecycle::BootGenerationId,
    operations: DeviceGatewayOperationAuthority,
    gateway: DeviceGatewaySession<T>,
    dma_control: P,
    transport_journal: DeviceTransportJournal,
    activation_permits: DeviceActivationPermitArena<1>,
}

/// One physical home for the generation-local Device owner.
///
/// `Vacant` owns nothing. `Armed` retains the one Frozen-generation operation namespace, session
/// and page token while StartCommit is still fallible. `Live` is published only after a Device was
/// actually committed. A second arm is rejected so a later composite cannot construct another
/// quarantine domain. None of these states opens a trap route or marks the driver Ready.
pub(crate) enum DeviceGenerationOwnerSlot<T, P> {
    Vacant,
    Armed {
        generation: crate::lifecycle::BootGenerationId,
        operations: DeviceGatewayOperationAuthority,
        gateway: DeviceGatewaySession<T>,
        dma_control: P,
    },
    Live(DeviceGenerationOwner<T, P>),
}

impl<T, P> DeviceGenerationOwnerSlot<T, P> {
    pub(crate) const fn vacant() -> Self {
        Self::Vacant
    }

    pub(crate) const fn is_vacant(&self) -> bool {
        matches!(self, Self::Vacant)
    }

    pub(crate) const fn is_armed(&self) -> bool {
        matches!(self, Self::Armed { .. })
    }

    pub(crate) const fn is_bound(&self) -> bool {
        matches!(self, Self::Live(_))
    }
}

impl<T: DeviceGatewayTransport, P: DmaControlPageAccess> DeviceGenerationOwnerSlot<T, P> {
    /// CSR ingress is a read-only projection of the original Device pending fact and the
    /// sole generation transport journal. It never admits a second private transaction.
    pub(crate) fn interrupts_blocked(&self, has_pending_interrupt: bool) -> bool {
        has_pending_interrupt
            || match self {
                Self::Live(owner) => {
                    !matches!(owner.transport_journal, DeviceTransportJournal::Idle)
                        || owner.gateway.reconciliation_required()
                }
                Self::Vacant | Self::Armed { .. } => false,
            }
    }

    /// Read the original replay identity and Begin acknowledgement without adding a cursor.
    pub(crate) fn retained_stop(&self) -> Option<(DeviceRevokeRequest, bool)> {
        match self {
            Self::Live(owner) => match owner.transport_journal {
                DeviceTransportJournal::Stop { request, begun } => Some((request, begun)),
                _ => None,
            },
            Self::Vacant | Self::Armed { .. } => None,
        }
    }

    /// Rebind the retained Stop to this original driver/exit. The bool is the existing
    /// quiesced fact: false resumes Begin/Quiesce, true resumes Release.
    pub(crate) fn preflight_retained_stop<const DEVICES: usize, const ATTACHMENTS: usize>(
        &self,
        devices: &DeviceAuthority<DEVICES, ATTACHMENTS>,
        driver: ObjectRef,
        exit: crate::lifecycle::ExitOperationId,
    ) -> Result<Option<(ObjectRef, bool)>, KernelStatus> {
        let Some((request, begun)) = self.retained_stop() else {
            return Ok(None);
        };
        if devices.binding(request.device)?.driver != driver {
            return Ok(None);
        }
        if devices.preflight_device_revoke_start(request.device, driver, exit)? != Some(request) {
            return Err(KernelStatus::StalePermit);
        }
        let quiesced = devices.device_is_quiesced(request.device, request)?;
        if quiesced && !begun {
            return Err(KernelStatus::WrongState);
        }
        if quiesced && devices.preflight_device_stop(request.device, driver, exit)? != request {
            return Err(KernelStatus::StalePermit);
        }
        Ok(Some((request.device, quiesced)))
    }

    pub(crate) fn arm(
        &mut self,
        generation: crate::lifecycle::BootGenerationId,
        operations: DeviceGatewayOperationAuthority,
        gateway: DeviceGatewaySession<T>,
        dma_control: P,
    ) -> Result<(), KernelStatus> {
        if !self.is_vacant() {
            return Err(KernelStatus::AlreadyCompleted);
        }
        *self = Self::Armed {
            generation,
            operations,
            gateway,
            dma_control,
        };
        Ok(())
    }

    /// Narrow StartCommit-only projection. `Armed` may activate the first boot Device; `Live`
    /// reuses the same session for any later Device root. Ordinary runtime operations must use
    /// [`Self::get_mut`] and therefore cannot observe `Armed`.
    pub(crate) fn operation_session(
        &mut self,
    ) -> Result<
        (
            &mut DeviceGatewayOperationAuthority,
            &mut DeviceGatewaySession<T>,
        ),
        KernelStatus,
    > {
        match self {
            Self::Armed {
                operations,
                gateway,
                ..
            } => Ok((operations, gateway)),
            Self::Live(owner) => Ok(owner.operation_session()),
            Self::Vacant => Err(KernelStatus::WrongState),
        }
    }

    pub(crate) fn commit_started(
        &mut self,
    ) -> Result<&mut DeviceGenerationOwner<T, P>, KernelStatus> {
        if !self.is_armed() {
            return Err(if self.is_bound() {
                KernelStatus::AlreadyCompleted
            } else {
                KernelStatus::WrongState
            });
        }
        let Self::Armed {
            generation,
            operations,
            gateway,
            dma_control,
        } = core::mem::replace(self, Self::Vacant)
        else {
            unreachable!("armed Device owner slot changed inside the unique kernel gate")
        };
        *self = Self::Live(DeviceGenerationOwner::new(
            generation,
            operations,
            gateway,
            dma_control,
        ));
        self.get_mut()
    }

    pub(crate) fn get_mut(&mut self) -> Result<&mut DeviceGenerationOwner<T, P>, KernelStatus> {
        match self {
            Self::Live(owner) => Ok(owner),
            Self::Vacant | Self::Armed { .. } => Err(KernelStatus::WrongState),
        }
    }
}

/// DMA private-transport view that excludes the operation namespace so pin/bind composites can
/// borrow the unique operation authority and the HiveBase session together.
struct DevicePrivateTransport<'a, T, P> {
    gateway: &'a mut DeviceGatewaySession<T>,
    dma_control: &'a mut P,
    transport_journal: &'a mut DeviceTransportJournal,
}

#[derive(Clone, Copy)]
enum DeviceTransportJournal {
    Idle,
    Backing {
        request: DmaBackingControlBlock,
        backing: Option<DmaBackingPinId>,
    },
    BackingClosure {
        request: TransportDmaBackingClosure,
        grant: Option<DmaBackingUnpinGrant>,
    },
    Binding {
        request: TransportDmaBindingRequest,
        binding: Option<DmaDeviceBindingId>,
    },
    BindingClosure {
        binding: DmaDeviceBindingId,
        operation: DeviceGatewayOperationId,
        receipt: Option<DmaDeviceUnmapReceipt>,
    },
    InterruptRead {
        claim: Option<DeviceInterruptClaimGrant>,
    },
    InterruptCompletion {
        claim: DeviceInterruptClaimGrant,
    },
    Stop {
        request: DeviceRevokeRequest,
        begun: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TransportDmaBackingClosure {
    backing: DmaBackingPinId,
    workspace: WorkspaceResourceIdentity,
    page_set_digest: [u8; 32],
    pin_operation: DeviceGatewayOperationId,
    unpin_operation: DeviceGatewayOperationId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TransportDmaBindingRequest {
    lease: DeviceLeaseId,
    workspace: WorkspaceResourceIdentity,
    backing: DmaBackingPinId,
    backing_offset: u64,
    length: u64,
    direction: DmaDirection,
    binding_key: u64,
    operation: DeviceGatewayOperationId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TransportPreparedDmaBacking {
    backing: DmaBackingPinId,
    operation: DeviceGatewayOperationId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TransportPreparedDmaBinding {
    binding: DmaDeviceBindingId,
    request: TransportDmaBindingRequest,
}

impl<T: DeviceGatewayTransport, P: DmaControlPageAccess> DeviceGenerationOwner<T, P> {
    const fn new(
        generation: crate::lifecycle::BootGenerationId,
        operations: DeviceGatewayOperationAuthority,
        gateway: DeviceGatewaySession<T>,
        dma_control: P,
    ) -> Self {
        Self {
            generation,
            operations,
            gateway,
            dma_control,
            transport_journal: DeviceTransportJournal::Idle,
            activation_permits: DeviceActivationPermitArena::new(),
        }
    }

    /// Subsequent post-MM Device StartCommit reuses this generation session. It is not a second
    /// operation namespace and does not re-bind the owner slot.
    pub(crate) fn operation_session(
        &mut self,
    ) -> (
        &mut DeviceGatewayOperationAuthority,
        &mut DeviceGatewaySession<T>,
    ) {
        (&mut self.operations, &mut self.gateway)
    }

    pub(crate) fn activation_parts(&mut self) -> (
        &mut DeviceGatewayOperationAuthority, &mut DeviceGatewaySession<T>,
        &mut DeviceActivationPermitArena<1>,
    ) { (&mut self.operations, &mut self.gateway, &mut self.activation_permits) }

    pub(crate) fn unpublished_activation(&self) -> Option<(DeviceActivationPermitId, crate::device::PreparedDeviceActivation)> {
        self.activation_permits.unpublished()
    }

    pub(crate) fn close_driver_activation(
        &mut self, process: ObjectRef, epoch: crate::lifecycle::LifecycleEpoch,
    ) -> Result<(), KernelStatus> {
        if let Some(permit) = self.activation_permits.for_driver(process, epoch) {
            self.activation_permits.close(permit)?;
        }
        Ok(())
    }

    pub(crate) const fn generation(&self) -> crate::lifecycle::BootGenerationId {
        self.generation
    }

    fn private_transport(&mut self) -> DevicePrivateTransport<'_, T, P> {
        DevicePrivateTransport {
            gateway: &mut self.gateway,
            dma_control: &mut self.dma_control,
            transport_journal: &mut self.transport_journal,
        }
    }

    fn split_operations(
        &mut self,
    ) -> (
        &mut DeviceGatewayOperationAuthority,
        DevicePrivateTransport<'_, T, P>,
    ) {
        (
            &mut self.operations,
            DevicePrivateTransport {
                gateway: &mut self.gateway,
                dma_control: &mut self.dma_control,
                transport_journal: &mut self.transport_journal,
            },
        )
    }

    pub(crate) fn publish_dma_window<
        const BUFFERS: usize,
        const BUFFER_BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const RESIDENTS: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &mut self,
        objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        resident: &mut ResidentPageAuthority<RESIDENTS, RESIDENT_ATTACHMENTS>,
        plan: MmDmaPinPlan,
        pages: &[crate::vm::ResolvedResidentPage],
    ) -> Result<(ObjectRef, bool), KernelStatus> {
        if plan.boot_generation() != self.generation {
            return Err(KernelStatus::StalePermit);
        }
        let (operations, mut transport) = self.split_operations();
        publish_dma_window(&mut transport, objects, resident, operations, plan, pages)
    }

    pub(crate) fn unmap_dma<const PINS: usize, const DEVICES: usize, const ATTACHMENTS: usize>(
        &mut self,
        pins: &mut DmaPinAuthority<PINS>,
        devices: &mut DeviceAuthority<DEVICES, ATTACHMENTS>,
        attachment: DeviceAttachmentId,
        quiesce: DmaDeviceQuiesceReceipt,
    ) -> Result<(), KernelStatus> {
        let (operations, mut transport) = self.split_operations();
        unmap_device_dma(
            &mut transport,
            pins,
            devices,
            operations,
            attachment,
            quiesce,
        )
    }

    pub(crate) fn reclaim_custodian_dma_pin<
        const BUFFERS: usize,
        const BUFFER_BYTES: usize,
        const DEVICES: usize,
        const ATTACHMENTS: usize,
        const RESIDENTS: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &mut self,
        objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, ATTACHMENTS>,
        resident: &mut ResidentPageAuthority<RESIDENTS, RESIDENT_ATTACHMENTS>,
        driver: ObjectRef,
        pin: crate::device::DmaPinId,
    ) -> Result<(), KernelStatus> {
        objects.preflight_custodian_dma_unpin(self.generation, driver, pin)?;
        let (operations, mut transport) = self.split_operations();
        unpin_dma_buffer(
            &mut transport,
            objects.dma_pins_mut(),
            resident,
            operations,
            pin,
        )
    }

    /// Reclaim one retained attachment using the Device's saved HS quiesce fact. The caller
    /// owns the lifecycle mutation gate; no VU payload can supply the hardware completion.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub(crate) fn reclaim_device_attachment<
        const PROCESSES: usize,
        const THREADS: usize,
        const START_PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const BUFFERS: usize,
        const BUFFER_BYTES: usize,
        const DEVICES: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            START_PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, ATTACHMENTS>,
        driver: ObjectRef,
        exit: crate::lifecycle::ExitOperationId,
        attachment: DeviceAttachmentId,
    ) -> Result<(), KernelStatus> {
        match attachment.kind {
            crate::device::DeviceAttachmentKind::Dma => {
                let (pins, devices) = objects.dma_bind_parts_mut();
                let quiesce = devices.quiesced_dma_attachment(driver, exit, attachment)?;
                self.unmap_dma(pins, devices, attachment, quiesce)
            }
            crate::device::DeviceAttachmentKind::Mmio => {
                self.admit_private_transport()?;
                if !matches!(self.transport_journal, DeviceTransportJournal::Idle) {
                    return Err(KernelStatus::ProviderDead);
                }
                let devices = objects.devices();
                let device = devices.live_mmio_attachment(attachment)?.device;
                let request = devices
                    .preflight_device_revoke_start(device, driver, exit)?
                    .ok_or(KernelStatus::StalePermit)?;
                if !devices.device_is_quiesced(device, request)? {
                    return Err(KernelStatus::WrongState);
                }
                unmap_device_mmio(
                    &mut self.gateway,
                    lifecycle,
                    objects,
                    &mut self.operations,
                    attachment,
                )
            }
        }
    }

    /// Native Device v1 provider dispatch for MapMmio/UnmapMmio/BindDma. This is a host-testable
    /// production contract, not a second trap router: the outer router must retain ownership of
    /// generic meta operations and call this method only for Device operations 1/2/3 after the
    /// atomic BootGeneration cutover.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub(crate) fn dispatch_mmio<
        const PROCESSES: usize,
        const THREADS: usize,
        const START_PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const BUFFERS: usize,
        const BUFFER_BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const CALLER_HANDLES: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            START_PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        caller: ObjectRef,
        table: &HandleTable<CALLER_HANDLES>,
        objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> TrapResultWords {
        let operation = request.control.operation();
        let resumes_exact_dma_binding = operation == DEVICE_OPERATION_BIND_DMA
            && matches!(
                self.transport_journal,
                DeviceTransportJournal::Binding { .. }
            );
        if (!matches!(self.transport_journal, DeviceTransportJournal::Idle)
            && !resumes_exact_dma_binding)
            || self.gateway.reconciliation_required()
        {
            return TrapResultWords {
                words: [KernelStatus::ProviderDead as u64, 0, 0, 0],
            };
        }
        let result = match operation {
            DEVICE_OPERATION_MAP_MMIO => {
                self.route_map_mmio(lifecycle, caller, table, objects, request, now)
            }
            DEVICE_OPERATION_UNMAP_MMIO => {
                self.route_unmap_mmio(lifecycle, caller, table, objects, request)
            }
            DEVICE_OPERATION_BIND_DMA => {
                self.route_bind_dma(lifecycle, caller, table, objects, request, now)
            }
            DEVICE_OPERATION_DESCRIBE_BLOCK_NAMESPACE => {
                self.route_describe_block_namespace(lifecycle, caller, table, objects, request, now)
            }
            _ => table
                .resolve(request.target, HandleType::Device, Rights::NONE)
                .and(Err(KernelStatus::UnsupportedOperation)),
        };
        match result {
            Ok(words) => TrapResultWords {
                words: [KernelStatus::Success as u64, words[0], words[1], words[2]],
            },
            Err(status) => TrapResultWords {
                words: [status as u64, 0, 0, 0],
            },
        }
    }

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn route_describe_block_namespace<
        const PROCESSES: usize,
        const THREADS: usize,
        const START_PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const BUFFERS: usize,
        const BUFFER_BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const CALLER_HANDLES: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            START_PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        caller: ObjectRef,
        table: &HandleTable<CALLER_HANDLES>,
        objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> Result<[u64; 3], KernelStatus> {
        if request.control.mode() != InvokeMode::Blocking
            || request.control.inline_count() != 0
            || request.control.attachment_count() != 0
            || request.inline_words != [0, 0]
            || request.descriptor != RawHandle::INVALID
            || request.deadline.clock_epoch == 0
            || !request.deadline.is_well_formed()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if request.deadline.clock_epoch != now.clock_epoch {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        if request.deadline.ticks <= now.ticks {
            return Err(KernelStatus::DeadlineExceeded);
        }
        let device_capability =
            *table.resolve(request.target, HandleType::Device, DEVICE_CONTROL)?;
        let requested_deadline =
            Deadline::new(request.deadline.ticks, request.deadline.clock_epoch);
        device_capability
            .grant
            .permits(
                DEVICE_CONTROL,
                requested_deadline,
                1,
                objects.current_revocation(device_capability.object)?,
            )
            .map_err(map_grant_use_error)?;
        validate_live_driver(lifecycle, objects, caller, device_capability.object)?;
        let observation = objects
            .devices()
            .block_namespace(device_capability.object)?;
        Ok(observation.to_result_words())
    }

    /// Native Device v1 AcknowledgeInterrupt. WaitCore is required because ack consumes the
    /// published claim sequence; this does not open PLIC, VSEIP, or the Device trap router.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub(crate) fn dispatch_acknowledge_interrupt<
        const PROCESSES: usize,
        const THREADS: usize,
        const START_PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const BUFFERS: usize,
        const BUFFER_BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const CALLER_HANDLES: usize,
        const WAIT_THREADS: usize,
        const WAIT_SOURCES: usize,
        const WAIT_REGISTRATIONS: usize,
    >(
        &mut self,
        lifecycle: &StartCommitAuthority<
            PROCESSES,
            THREADS,
            START_PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        caller: ObjectRef,
        table: &HandleTable<CALLER_HANDLES>,
        objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
        request: CapInvokeRequest,
    ) -> TrapResultWords {
        if self.gateway.reconciliation_required() {
            return TrapResultWords {
                words: [KernelStatus::ProviderDead as u64, 0, 0, 0],
            };
        }
        if request.control.operation() != DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT {
            return TrapResultWords {
                words: [KernelStatus::UnsupportedOperation as u64, 0, 0, 0],
            };
        }
        let result =
            self.route_acknowledge_interrupt(lifecycle, caller, table, objects, waits, request);
        match result {
            Ok(words) => TrapResultWords {
                words: [KernelStatus::Success as u64, words[0], words[1], words[2]],
            },
            Err(status) => TrapResultWords {
                words: [status as u64, 0, 0, 0],
            },
        }
    }

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn route_acknowledge_interrupt<
        const PROCESSES: usize,
        const THREADS: usize,
        const START_PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const BUFFERS: usize,
        const BUFFER_BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const CALLER_HANDLES: usize,
        const WAIT_THREADS: usize,
        const WAIT_SOURCES: usize,
        const WAIT_REGISTRATIONS: usize,
    >(
        &mut self,
        lifecycle: &StartCommitAuthority<
            PROCESSES,
            THREADS,
            START_PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        caller: ObjectRef,
        table: &HandleTable<CALLER_HANDLES>,
        objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
        request: CapInvokeRequest,
    ) -> Result<[u64; 3], KernelStatus> {
        if request.control.mode() != InvokeMode::Blocking
            || request.control.inline_count() != 1
            || request.control.attachment_count() != 0
            || request.deadline != AbsoluteDeadline::new(0, 0)
            || request.inline_words[0] == 0
            || request.inline_words[1] != 0
            || request.descriptor != RawHandle::INVALID
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        // Ack is owner-scoped closure of a published claim. Control grant expiry cannot strand
        // an already-claimed physical interrupt; the live driver binding is still mandatory.
        let device = table
            .resolve(request.target, HandleType::Device, Rights::NONE)?
            .object;
        validate_live_driver(lifecycle, objects, caller, device)?;
        let sequence = request.inline_words[0];
        acknowledge_device_interrupt(self, objects.devices_mut(), waits, device, sequence)?;
        Ok([sequence, 0, 0])
    }

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn route_map_mmio<
        const PROCESSES: usize,
        const THREADS: usize,
        const START_PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const BUFFERS: usize,
        const BUFFER_BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const CALLER_HANDLES: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            START_PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        caller: ObjectRef,
        table: &HandleTable<CALLER_HANDLES>,
        objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> Result<[u64; 3], KernelStatus> {
        validate_map_request_shape(request, now)?;
        let device_capability =
            *table.resolve(request.target, HandleType::Device, DEVICE_MAP_MMIO)?;
        let requested_deadline =
            Deadline::new(request.deadline.ticks, request.deadline.clock_epoch);
        device_capability
            .grant
            .permits(
                DEVICE_MAP_MMIO,
                requested_deadline,
                1,
                objects.current_revocation(device_capability.object)?,
            )
            .map_err(map_grant_use_error)?;

        let descriptor_capability =
            *table.resolve(request.descriptor, HandleType::Buffer, BUFFER_READ)?;
        descriptor_capability
            .grant
            .permits(
                BUFFER_READ,
                now,
                0,
                objects.current_revocation(descriptor_capability.object)?,
            )
            .map_err(map_grant_use_error)?;
        if objects.buffer_len(descriptor_capability.object)? != DeviceMmioMapDescriptor::BYTE_LEN {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut bytes = [0u8; DeviceMmioMapDescriptor::BYTE_LEN];
        objects.read_buffer_exact(descriptor_capability.object, &mut bytes)?;
        let descriptor = DeviceMmioMapDescriptor::from_le_bytes(bytes);
        if !descriptor.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }

        let binding = validate_live_driver(lifecycle, objects, caller, device_capability.object)?;
        let mapping = DeviceMappingId::new(descriptor.mapping_key())
            .ok_or(KernelStatus::InvalidDescriptor)?;
        map_device_mmio(
            &mut self.gateway,
            lifecycle,
            objects,
            &mut self.operations,
            caller,
            device_capability.object,
            DeviceMmioRequest {
                address_space: binding.address_space,
                mapping,
                layout_reservation: descriptor
                    .layout_reservation()
                    .ok_or(KernelStatus::InvalidDescriptor)?,
                window_index: descriptor.window_index(),
                window_offset: descriptor.window_offset(),
                gva: descriptor.gva(),
                length: descriptor.length(),
                writable: descriptor.writable(),
            },
        )?;
        Ok([
            descriptor.mapping_key(),
            descriptor.gva(),
            descriptor.length(),
        ])
    }

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn route_unmap_mmio<
        const PROCESSES: usize,
        const THREADS: usize,
        const START_PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const BUFFERS: usize,
        const BUFFER_BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const CALLER_HANDLES: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            START_PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        caller: ObjectRef,
        table: &HandleTable<CALLER_HANDLES>,
        objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        request: CapInvokeRequest,
    ) -> Result<[u64; 3], KernelStatus> {
        if request.control.mode() != InvokeMode::Blocking
            || request.control.inline_count() != 1
            || request.control.attachment_count() != 0
            || request.deadline != AbsoluteDeadline::new(0, 0)
            || request.inline_words[0] == 0
            || request.inline_words[1] != 0
            || request.descriptor != RawHandle::INVALID
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        // Unmap is an ownership-scoped terminal cleanup, not a fresh use of MapMmio authority.
        // The exact Device handle and live driver binding are still mandatory, but expiration or
        // revocation of the mapping right cannot strand an already-live aperture.
        let device = table
            .resolve(request.target, HandleType::Device, Rights::NONE)?
            .object;
        validate_live_driver(lifecycle, objects, caller, device)?;
        let mapping =
            DeviceMappingId::new(request.inline_words[0]).ok_or(KernelStatus::InvalidDescriptor)?;
        match objects.devices().mmio_mapping_state(device, mapping)? {
            DeviceMmioMappingState::Live(attachment) => unmap_device_mmio(
                &mut self.gateway,
                lifecycle,
                objects,
                &mut self.operations,
                attachment,
            )?,
            DeviceMmioMappingState::Released => {}
        }
        Ok([mapping.raw(), 0, 0])
    }

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn route_bind_dma<
        const PROCESSES: usize,
        const THREADS: usize,
        const START_PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const BUFFERS: usize,
        const BUFFER_BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const CALLER_HANDLES: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            START_PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        caller: ObjectRef,
        table: &HandleTable<CALLER_HANDLES>,
        objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> Result<[u64; 3], KernelStatus> {
        validate_map_request_shape(request, now)?;
        let device_capability =
            *table.resolve(request.target, HandleType::Device, DEVICE_BIND_DMA)?;
        let requested_deadline =
            Deadline::new(request.deadline.ticks, request.deadline.clock_epoch);
        device_capability
            .grant
            .permits(
                DEVICE_BIND_DMA,
                requested_deadline,
                1,
                objects.current_revocation(device_capability.object)?,
            )
            .map_err(map_grant_use_error)?;

        let descriptor_capability =
            *table.resolve(request.descriptor, HandleType::Buffer, BUFFER_READ)?;
        descriptor_capability
            .grant
            .permits(
                BUFFER_READ,
                now,
                0,
                objects.current_revocation(descriptor_capability.object)?,
            )
            .map_err(map_grant_use_error)?;
        if objects.buffer_len(descriptor_capability.object)? != DeviceDmaBindDescriptor::BYTE_LEN {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut bytes = [0u8; DeviceDmaBindDescriptor::BYTE_LEN];
        objects.read_buffer_exact(descriptor_capability.object, &mut bytes)?;
        let descriptor = DeviceDmaBindDescriptor::from_le_bytes(bytes);
        if !descriptor.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let direction = descriptor
            .direction()
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let dma_capability = *table.resolve(
            descriptor.buffer_handle(),
            HandleType::Buffer,
            BUFFER_BIND_DMA,
        )?;
        dma_capability
            .grant
            .permits(
                BUFFER_BIND_DMA,
                requested_deadline,
                1,
                objects.current_revocation(dma_capability.object)?,
            )
            .map_err(map_grant_use_error)?;
        let receipt = objects.dma_window_receipt(dma_capability.object)?;
        validate_live_driver(lifecycle, objects, caller, device_capability.object)?;
        let binding = objects.devices().binding(device_capability.object)?;
        let canonical_profile = match binding.class {
            DeviceClass::Block => shared::system_boot::BLOCK_DRIVER_DMA_PROFILE_KEY,
            DeviceClass::Entropy => shared::system_boot::RNG_DRIVER_DMA_PROFILE_KEY,
            DeviceClass::Network | DeviceClass::Uart => {
                return Err(KernelStatus::UnsupportedOperation)
            }
        };
        if !receipt.matches_generation_profile(self.generation, canonical_profile) {
            return Err(KernelStatus::StalePermit);
        }
        let sealed = lifecycle.sealed_caller(caller)?;
        let dma_request = DeviceDmaRequest {
            pin: receipt,
            binding_key: descriptor.binding_key(),
            buffer_offset: descriptor.buffer_offset(),
            length: descriptor.length(),
            direction,
        };
        if let DeviceTransportJournal::Binding {
            request: expected, ..
        } = self.transport_journal
        {
            let prepared = match objects
                .dma_pins()
                .preflight_device_use(device_capability.object, dma_request)?
            {
                PrepareDmaPinUseOutcome::Prepared(prepared) if !prepared.is_fresh() => prepared,
                PrepareDmaPinUseOutcome::Prepared(_)
                | PrepareDmaPinUseOutcome::AlreadyCommitted { .. } => {
                    return Err(KernelStatus::ProviderDead)
                }
            };
            let (backing, backing_offset, length, direction) = prepared.transport_binding_parts();
            let (recovery_binding, recovery_backing_offset, recovery_operation) = objects
                .devices()
                .preflight_dma_binding_recovery(device_capability.object, sealed, &prepared)
                .map_err(|_| KernelStatus::ProviderDead)?;
            if recovery_binding != binding || recovery_backing_offset != backing_offset {
                return Err(KernelStatus::ProviderDead);
            }
            if expected
                != (TransportDmaBindingRequest {
                    lease: recovery_binding.lease,
                    workspace: recovery_binding.hivebase_workspace,
                    backing,
                    backing_offset,
                    length,
                    direction,
                    binding_key: dma_request.binding_key,
                    operation: recovery_operation,
                })
            {
                return Err(KernelStatus::ProviderDead);
            }
        }
        let (operations, mut transport) = self.split_operations();
        let (pins, devices) = objects.dma_bind_parts_mut();
        let mapped = map_device_dma(
            &mut transport,
            pins,
            devices,
            operations,
            sealed,
            device_capability.object,
            dma_request,
        )?;
        Ok([
            descriptor.binding_key(),
            mapped.device_address.raw(),
            descriptor.length(),
        ])
    }
}

impl<T: DeviceGatewayTransport, P: DmaControlPageAccess> DeviceGenerationOwner<T, P> {
    fn admit_private_transport(&self) -> Result<(), KernelStatus> {
        self.gateway.admit_generation()?;
        if self.gateway.reconciliation_operation.is_some() {
            return Err(KernelStatus::ProviderDead);
        }
        Ok(())
    }

    fn call_private(&mut self, function: DeviceGatewayFunction, args: [u64; 6]) -> [u64; 8] {
        self.gateway.transport.call(function, args)
    }

    fn require_private_success(status: u64) -> Result<(), KernelStatus> {
        match DeviceGatewayStatus::from_raw(status) {
            Some(DeviceGatewayStatus::Success) => Ok(()),
            Some(_) => Err(map_status(status)),
            None => Err(KernelStatus::ProviderDead),
        }
    }

    fn require_empty_private_success(words: [u64; 8]) -> Result<(), KernelStatus> {
        Self::require_private_success(words[0])?;
        if words[1..] != [0; 7] {
            return Err(KernelStatus::ProviderDead);
        }
        Ok(())
    }

    /// Uncertain Stop replies retain the same operation for reconciliation. Only the original
    /// admitted transport and exact Stop journal may produce pending; known rejections and
    /// structural or quarantine failures retain their original errors.
    fn require_stop_reply(
        &self,
        request: DeviceRevokeRequest,
        require_begun: bool,
        words: [u64; 8],
        expected: [u64; 7],
    ) -> Result<(), KernelStatus> {
        self.admit_private_transport()?;
        if !matches!(self.transport_journal,
            DeviceTransportJournal::Stop { request: found, begun }
                if found == request && (!require_begun || begun))
        {
            return Err(KernelStatus::ProviderDead);
        }
        match DeviceGatewayStatus::from_raw(words[0]) {
            Some(DeviceGatewayStatus::Success) if words[1..] == expected => Ok(()),
            Some(DeviceGatewayStatus::Success) | None => Err(KernelStatus::WouldBlock),
            Some(DeviceGatewayStatus::ResetPending) if require_begun && words[1..] == [0; 7] => {
                Err(KernelStatus::WouldBlock)
            }
            Some(_) => Err(map_status(words[0])),
        }
    }

    pub(crate) fn read_interrupt_claim(
        &mut self,
    ) -> Result<Option<DeviceInterruptClaimGrant>, KernelStatus> {
        self.admit_private_transport()?;
        match self.transport_journal {
            DeviceTransportJournal::Idle => {
                self.transport_journal = DeviceTransportJournal::InterruptRead { claim: None };
            }
            DeviceTransportJournal::InterruptRead { claim: Some(claim) } => {
                return Ok(Some(claim));
            }
            DeviceTransportJournal::InterruptRead { claim: None } => {}
            _ => return Err(KernelStatus::ProviderDead),
        }

        let words = self.call_private(DeviceGatewayFunction::ReadInterruptClaim, [0; 6]);
        let status = DeviceGatewayStatus::from_raw(words[0]).ok_or(KernelStatus::ProviderDead)?;
        if status == DeviceGatewayStatus::Busy {
            if words[1..] != [0; 7] {
                return Err(KernelStatus::ProviderDead);
            }
            self.transport_journal = DeviceTransportJournal::Idle;
            return Ok(None);
        }
        if status != DeviceGatewayStatus::Success {
            return Err(map_status(words[0]));
        }
        if words[7] != 0 {
            return Err(KernelStatus::ProviderDead);
        }
        let route =
            DeviceInterruptRouteId::from_packed(words[1]).ok_or(KernelStatus::ProviderDead)?;
        let physical_device =
            PhysicalDeviceId::from_packed(words[2]).ok_or(KernelStatus::ProviderDead)?;
        let lease = DeviceLeaseId::from_packed(words[3]).ok_or(KernelStatus::ProviderDead)?;
        let claim = DeviceInterruptClaimGrant::new(
            route,
            physical_device,
            lease,
            words[4],
            words[5],
            words[6],
        )
        .ok_or(KernelStatus::ProviderDead)?;
        self.transport_journal = DeviceTransportJournal::InterruptRead { claim: Some(claim) };
        Ok(Some(claim))
    }

    pub(crate) fn preflight_finish_interrupt_delivery(
        &self,
        claim: DeviceInterruptClaimGrant,
    ) -> Result<(), KernelStatus> {
        match self.transport_journal {
            DeviceTransportJournal::InterruptRead { claim: Some(found) } if found == claim => {
                Ok(())
            }
            _ => Err(KernelStatus::StalePermit),
        }
    }

    pub(crate) fn commit_finish_interrupt_delivery(&mut self, claim: DeviceInterruptClaimGrant) {
        assert!(matches!(
            self.transport_journal,
            DeviceTransportJournal::InterruptRead { claim: Some(found) } if found == claim
        ));
        self.transport_journal = DeviceTransportJournal::Idle;
    }

    pub(crate) fn preflight_interrupt_completion(
        &self,
        claim: DeviceInterruptClaimGrant,
    ) -> Result<(), KernelStatus> {
        self.admit_private_transport()?;
        match self.transport_journal {
            DeviceTransportJournal::Idle => Ok(()),
            DeviceTransportJournal::InterruptCompletion { claim: found } if found == claim => {
                Ok(())
            }
            _ => Err(KernelStatus::ProviderDead),
        }
    }

    pub(crate) fn complete_interrupt_claim(
        &mut self,
        claim: DeviceInterruptClaimGrant,
    ) -> Result<(), KernelStatus> {
        self.preflight_interrupt_completion(claim)?;
        match self.transport_journal {
            DeviceTransportJournal::Idle => {
                self.transport_journal = DeviceTransportJournal::InterruptCompletion { claim };
            }
            DeviceTransportJournal::InterruptCompletion { claim: found } if found == claim => {}
            _ => return Err(KernelStatus::ProviderDead),
        }
        let words = self.call_private(
            DeviceGatewayFunction::CompleteInterruptClaim,
            [
                claim.route().packed(),
                claim.physical_device().packed(),
                claim.lease().packed(),
                claim.lease_epoch(),
                claim.route_epoch(),
                claim.claim_sequence(),
            ],
        );
        Self::require_empty_private_success(words)
    }

    pub(crate) fn commit_finish_interrupt_completion(&mut self, claim: DeviceInterruptClaimGrant) {
        assert!(matches!(
            self.transport_journal,
            DeviceTransportJournal::InterruptCompletion { claim: found } if found == claim
        ));
        self.transport_journal = DeviceTransportJournal::Idle;
    }

    pub(crate) fn begin_device_lifecycle_revoke<
        Q,
        const DEVICES: usize,
        const ATTACHMENTS: usize,
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        devices: &mut DeviceAuthority<DEVICES, ATTACHMENTS>,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
        device: ObjectRef,
        driver: ObjectRef,
        exit: crate::lifecycle::ExitOperationId,
        admit_wakes: impl FnOnce(
            &crate::wait::PreparedReadinessBatch<THREADS, 1>,
        ) -> Result<Q, KernelStatus>,
        publish_wakes: impl FnOnce(
            Q,
            &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
            &crate::wait::WakeBatch<THREADS>,
        ),
    ) -> Result<(DeviceRevokeRequest, crate::wait::WakeBatch<THREADS>), KernelStatus> {
        let existing = devices.preflight_device_revoke_start(device, driver, exit)?;
        self.admit_private_transport()?;
        match self.transport_journal {
            DeviceTransportJournal::Idle => {}
            DeviceTransportJournal::Stop { request, .. } if existing == Some(request) => {}
            _ => return Err(KernelStatus::ProviderDead),
        }
        let preview = devices.preflight_interrupt_shutdown(waits, device)?;
        let future = admit_wakes(&preview)?;
        let operation = match existing {
            Some(request) => request.operation,
            None => self.operations.mint()?,
        };
        let wakes = devices.begin_interrupt_shutdown(waits, device)?;
        assert_eq!(wakes, *preview.wakes());
        // Publish survivor wakes before the fallible HS exchange. An uncertain Begin keeps
        // the original Device journal, while the already committed terminal remains visible.
        publish_wakes(future, waits, &wakes);
        let request = match existing {
            Some(request) => request,
            None => devices.commit_device_revoke_start(device, driver, exit, operation),
        };
        <Self as DeviceRevokeGateway>::begin(self, request)?;
        Ok((request, wakes))
    }

    pub(crate) fn finish_device_lifecycle_revoke<
        const DEVICES: usize,
        const ATTACHMENTS: usize,
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        devices: &mut DeviceAuthority<DEVICES, ATTACHMENTS>,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
        device: ObjectRef,
        driver: ObjectRef,
        exit: crate::lifecycle::ExitOperationId,
    ) -> Result<(), KernelStatus> {
        let request = devices.preflight_device_stop(device, driver, exit)?;
        let source = devices.preflight_interrupt_source_destroy(waits, device)?;
        if matches!(self.transport_journal, DeviceTransportJournal::Idle)
            && devices.device_is_quiesced(device, request)?
        {
            self.transport_journal = DeviceTransportJournal::Stop {
                request,
                begun: true,
            };
        }
        let grant = <Self as DeviceRevokeGateway>::stop_and_release(self, request)?;
        let Some(receipt) =
            DeviceReleasedReceipt::from_hivebase_grant(grant, request.device, request.operation)
        else {
            <Self as DeviceRevokeGateway>::quarantine(self, request);
            return Err(KernelStatus::ProviderDead);
        };
        if grant.physical_device() != request.physical_device
            || grant.lease() != request.lease
            || grant.lease_epoch() != request.lease_epoch
            || grant.resource_revision() != request.resource_revision
        {
            <Self as DeviceRevokeGateway>::quarantine(self, request);
            return Err(KernelStatus::ProviderDead);
        }
        devices.commit_interrupt_source_destroy(waits, device, source);
        devices
            .record_device_released(device, receipt)
            .expect("same-gate lifecycle stop preflight must publish Device Revoked");
        <Self as DeviceRevokeGateway>::commit_finished(self, request);
        Ok(())
    }

    pub(crate) fn quiesce_device_lifecycle_revoke<
        const DEVICES: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
        devices: &mut DeviceAuthority<DEVICES, ATTACHMENTS>,
        device: ObjectRef,
        driver: ObjectRef,
        exit: crate::lifecycle::ExitOperationId,
    ) -> Result<(), KernelStatus> {
        let Some(request) = devices.preflight_device_revoke_start(device, driver, exit)? else {
            return Err(KernelStatus::StalePermit);
        };
        if matches!(self.transport_journal, DeviceTransportJournal::Idle)
            && devices.device_is_quiesced(device, request)?
        {
            return Ok(());
        }
        let grant = <Self as DeviceRevokeGateway>::quiesce(self, request)?;
        devices.record_device_quiesced(device, driver, exit, grant)?;
        <Self as DeviceRevokeGateway>::commit_quiesced(self, request);
        Ok(())
    }
}

impl<T: DeviceGatewayTransport, P: DmaControlPageAccess> DeviceRevokeGateway
    for DeviceGenerationOwner<T, P>
{
    fn begin(&mut self, request: DeviceRevokeRequest) -> Result<(), KernelStatus> {
        self.admit_private_transport()?;
        match self.transport_journal {
            DeviceTransportJournal::Idle => {
                self.transport_journal = DeviceTransportJournal::Stop {
                    request,
                    begun: false,
                };
            }
            DeviceTransportJournal::Stop { request: found, .. } if found == request => {}
            _ => return Err(KernelStatus::ProviderDead),
        }
        let words = self.call_private(
            DeviceGatewayFunction::BeginRevoke,
            [request.lease.packed(), request.operation.raw(), 0, 0, 0, 0],
        );
        self.require_stop_reply(
            request,
            false,
            words,
            [
                request.lease.packed(),
                request.operation.raw(),
                0,
                0,
                0,
                0,
                0,
            ],
        )?;
        self.transport_journal = DeviceTransportJournal::Stop {
            request,
            begun: true,
        };
        Ok(())
    }

    fn quiesce(
        &mut self,
        request: DeviceRevokeRequest,
    ) -> Result<PhysicalDeviceQuiescedGrant, KernelStatus> {
        self.admit_private_transport()?;
        match self.transport_journal {
            DeviceTransportJournal::Stop {
                request: found,
                begun: true,
            } if found == request => {}
            _ => return Err(KernelStatus::ProviderDead),
        }
        let words = self.call_private(
            DeviceGatewayFunction::QuiesceDevice,
            [
                request.physical_device.packed(),
                request.lease.packed(),
                request.lease_epoch,
                request.resource_revision,
                request.operation.raw(),
                0,
            ],
        );
        self.require_stop_reply(
            request,
            true,
            words,
            [
                request.physical_device.packed(),
                request.lease.packed(),
                request.lease_epoch,
                request.resource_revision,
                request.operation.raw(),
                0,
                0,
            ],
        )?;
        PhysicalDeviceQuiescedGrant::new(
            request.physical_device,
            request.lease,
            request.lease_epoch,
            request.resource_revision,
            request.operation,
        )
        .ok_or(KernelStatus::ProviderDead)
    }

    fn commit_quiesced(&mut self, request: DeviceRevokeRequest) {
        assert!(matches!(
            self.transport_journal,
            DeviceTransportJournal::Stop {
                request: found,
                begun: true,
            } if found == request
        ));
        self.transport_journal = DeviceTransportJournal::Idle;
    }

    fn stop_and_release(
        &mut self,
        request: DeviceRevokeRequest,
    ) -> Result<PhysicalDeviceReleasedGrant, KernelStatus> {
        self.admit_private_transport()?;
        match self.transport_journal {
            DeviceTransportJournal::Stop {
                request: found,
                begun: true,
            } if found == request => {}
            _ => return Err(KernelStatus::ProviderDead),
        }
        let words = self.call_private(
            DeviceGatewayFunction::StopAndReleaseDevice,
            [
                request.physical_device.packed(),
                request.lease.packed(),
                request.lease_epoch,
                request.resource_revision,
                request.operation.raw(),
                0,
            ],
        );
        self.require_stop_reply(
            request,
            true,
            words,
            [
                request.physical_device.packed(),
                request.lease.packed(),
                request.lease_epoch,
                request.resource_revision,
                request.operation.raw(),
                0,
                0,
            ],
        )?;
        PhysicalDeviceStoppedGrant::new(
            request.physical_device,
            request.lease,
            request.lease_epoch,
            request.resource_revision,
            request.operation,
        )
        .map(PhysicalDeviceReleasedGrant::new)
        .ok_or(KernelStatus::ProviderDead)
    }

    fn commit_finished(&mut self, request: DeviceRevokeRequest) {
        assert!(matches!(
            self.transport_journal,
            DeviceTransportJournal::Stop {
                request: found,
                begun: true,
            } if found == request
        ));
        self.transport_journal = DeviceTransportJournal::Idle;
    }

    fn quarantine(&mut self, request: DeviceRevokeRequest) {
        assert!(matches!(
            self.transport_journal,
            DeviceTransportJournal::Stop {
                request: found,
                ..
            } if found == request
        ));
        self.gateway.quarantined = true;
    }
}

/// One kernel-local transaction from the private HS claim journal into the unique WaitCore. If
/// Device/Wait publication fails, the owner retains the exact read journal for reconciliation.
#[cfg(test)]
pub(crate) fn publish_device_interrupt<
    T: DeviceGatewayTransport,
    P: DmaControlPageAccess,
    const DEVICES: usize,
    const ATTACHMENTS: usize,
    const THREADS: usize,
    const SOURCES: usize,
    const REGISTRATIONS: usize,
>(
    owner: &mut DeviceGenerationOwner<T, P>,
    devices: &mut DeviceAuthority<DEVICES, ATTACHMENTS>,
    waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
) -> Result<Option<DeviceInterruptDelivery<THREADS>>, KernelStatus> {
    let Some(prepared) = preflight_device_interrupt_publication(owner, devices, waits)? else {
        return Ok(None);
    };
    let claim = prepared.claim();
    let delivery = devices.commit_interrupt_publication(waits, prepared);
    owner.commit_finish_interrupt_delivery(claim);
    Ok(Some(delivery))
}

/// Read the one private-HS claim and jointly preflight Device/Wait publication plus owner-journal
/// closure.  The returned token is the only mutable publication authority; the owner journal
/// remains recoverable until the caller commits its scheduler wake tail.
pub(crate) fn preflight_device_interrupt_publication<
    T: DeviceGatewayTransport,
    P: DmaControlPageAccess,
    const DEVICES: usize,
    const ATTACHMENTS: usize,
    const THREADS: usize,
    const SOURCES: usize,
    const REGISTRATIONS: usize,
>(
    owner: &mut DeviceGenerationOwner<T, P>,
    devices: &DeviceAuthority<DEVICES, ATTACHMENTS>,
    waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
) -> Result<Option<crate::device::PreparedDeviceInterruptPublication<THREADS>>, KernelStatus> {
    let Some(claim) = owner.read_interrupt_claim()? else {
        return Ok(None);
    };
    let prepared = devices.preflight_interrupt_publication(waits, claim)?;
    owner.preflight_finish_interrupt_delivery(claim)?;
    Ok(Some(prepared))
}

/// Complete the HS claim before clearing the kernel level. A lost completion response or local
/// commit failure leaves the exact owner journal in place, so only the same tuple may retry.
pub(crate) fn acknowledge_device_interrupt<
    T: DeviceGatewayTransport,
    P: DmaControlPageAccess,
    const DEVICES: usize,
    const ATTACHMENTS: usize,
    const THREADS: usize,
    const SOURCES: usize,
    const REGISTRATIONS: usize,
>(
    owner: &mut DeviceGenerationOwner<T, P>,
    devices: &mut DeviceAuthority<DEVICES, ATTACHMENTS>,
    waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    device: ObjectRef,
    sequence: u64,
) -> Result<(), KernelStatus> {
    let claim = devices.pending_interrupt_claim(device, sequence)?;
    let prepared = devices.preflight_interrupt_ack(waits, device, claim)?;
    owner.complete_interrupt_claim(claim)?;
    devices.commit_interrupt_ack(waits, prepared);
    owner.commit_finish_interrupt_completion(claim);
    Ok(())
}

fn dma_control_request(
    request: &DmaBackingPinGatewayRequest,
) -> Result<DmaBackingControlBlock, KernelStatus> {
    if request.page_count() == 0 || request.page_count() > DMA_CONTROL_RECORD_LIMIT {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let first = request.page(0).ok_or(KernelStatus::InvalidDescriptor)?;
    if first.hivebase_workspace != request.workspace() {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let first =
        DmaBackingControlRecord::new(first.page.gpa_for_authority(), first.backing_operation)
            .ok_or(KernelStatus::InvalidDescriptor)?;
    let mut records = [first; DMA_CONTROL_RECORD_LIMIT];
    for (index, slot) in records.iter_mut().enumerate().take(request.page_count()) {
        let fact = request.page(index).ok_or(KernelStatus::InvalidDescriptor)?;
        if fact.hivebase_workspace != request.workspace() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        *slot = DmaBackingControlRecord::new(fact.page.gpa_for_authority(), fact.backing_operation)
            .ok_or(KernelStatus::InvalidDescriptor)?;
    }
    DmaBackingControlBlock::request(
        request.workspace(),
        request.operation(),
        request.page_set_digest(),
        request.kind(),
        request.allowed_direction(),
        &records[..request.page_count()],
    )
    .ok_or(KernelStatus::InvalidDescriptor)
}

impl<T: DeviceGatewayTransport, P: DmaControlPageAccess> DevicePrivateTransport<'_, T, P> {
    fn admit_private_transport(&self) -> Result<(), KernelStatus> {
        self.gateway.admit_generation()?;
        if self.gateway.reconciliation_operation.is_some() {
            return Err(KernelStatus::ProviderDead);
        }
        Ok(())
    }

    fn write_dma_control(&mut self, block: DmaBackingControlBlock) -> Result<(), KernelStatus> {
        let mut page = [0u8; DMA_CONTROL_PAGE_BYTES];
        block.encode_page(&mut page);
        self.dma_control
            .write_page(&page)
            .map_err(|_| KernelStatus::ProviderDead)?;
        fence(Ordering::Release);
        Ok(())
    }

    fn read_dma_control(&mut self) -> Result<DmaBackingControlBlock, KernelStatus> {
        fence(Ordering::Acquire);
        let mut page = [0u8; DMA_CONTROL_PAGE_BYTES];
        self.dma_control
            .read_page(&mut page)
            .map_err(|_| KernelStatus::ProviderDead)?;
        DmaBackingControlBlock::decode_page(&page).ok_or(KernelStatus::ProviderDead)
    }

    fn finish_dma_control(&mut self) -> Result<(), KernelStatus> {
        self.dma_control
            .scrub_page()
            .map_err(|_| KernelStatus::ProviderDead)?;
        *self.transport_journal = DeviceTransportJournal::Idle;
        Ok(())
    }

    fn call_private(&mut self, function: DeviceGatewayFunction, args: [u64; 6]) -> [u64; 8] {
        self.gateway.transport.call(function, args)
    }

    fn require_private_success(status: u64) -> Result<(), KernelStatus> {
        match DeviceGatewayStatus::from_raw(status) {
            Some(DeviceGatewayStatus::Success) => Ok(()),
            Some(_) => Err(map_status(status)),
            None => Err(KernelStatus::ProviderDead),
        }
    }

    fn require_empty_private_success(words: [u64; 8]) -> Result<(), KernelStatus> {
        Self::require_private_success(words[0])?;
        if words[1..] != [0; 7] {
            return Err(KernelStatus::ProviderDead);
        }
        Ok(())
    }

    fn binding_grant_from_words(
        request: TransportDmaBindingRequest,
        words: [u64; 8],
    ) -> Result<DmaDeviceBindingGrant, KernelStatus> {
        if words[0] != DeviceGatewayStatus::Success as u64 || words[7] != 0 {
            return Err(KernelStatus::ProviderDead);
        }
        let binding =
            DmaDeviceBindingId::from_packed(words[1]).ok_or(KernelStatus::ProviderDead)?;
        let lease = DeviceLeaseId::from_packed(words[2]).ok_or(KernelStatus::ProviderDead)?;
        let backing = DmaBackingPinId::from_packed(words[4]).ok_or(KernelStatus::ProviderDead)?;
        let operation =
            DeviceGatewayOperationId::new(words[5]).ok_or(KernelStatus::ProviderDead)?;
        if lease != request.lease || backing != request.backing || operation != request.operation {
            return Err(KernelStatus::ProviderDead);
        }
        let address = DmaDeviceAddress::new(words[6]).ok_or(KernelStatus::ProviderDead)?;
        DmaDeviceBindingGrant::new(
            binding,
            lease,
            words[3],
            request.workspace,
            backing,
            request.backing_offset,
            request.length,
            request.direction,
            operation,
            address,
        )
        .ok_or(KernelStatus::ProviderDead)
    }
}

impl<T: DeviceGatewayTransport, P: DmaControlPageAccess> DmaBackingPinGateway
    for DevicePrivateTransport<'_, T, P>
{
    type Prepared = TransportPreparedDmaBacking;

    fn prepare(
        &mut self,
        request: &DmaBackingPinGatewayRequest,
    ) -> Result<PreparedDmaBackingOutcome<Self::Prepared>, KernelStatus> {
        self.admit_private_transport()?;
        let control_request = dma_control_request(request)?;
        let known_backing = match *self.transport_journal {
            DeviceTransportJournal::Idle => None,
            DeviceTransportJournal::Backing {
                request: existing,
                backing,
            } if existing.matches_request(&control_request) => backing,
            _ => return Err(KernelStatus::ProviderDead),
        };
        *self.transport_journal = DeviceTransportJournal::Backing {
            request: control_request,
            backing: known_backing,
        };
        self.write_dma_control(control_request)?;
        let words = self.call_private(DeviceGatewayFunction::PrepareDmaBacking, [0; 6]);
        let status = DeviceGatewayStatus::from_raw(words[0]).ok_or(KernelStatus::ProviderDead)?;
        if words[1..] != [0; 7] {
            return Err(KernelStatus::ProviderDead);
        }
        match status {
            DeviceGatewayStatus::Success | DeviceGatewayStatus::TerminalAborted => {
                let response = self.read_dma_control()?;
                if !response.matches_request(&control_request) {
                    return Err(KernelStatus::ProviderDead);
                }
                match (status, response.phase(), response.backing()) {
                    (
                        DeviceGatewayStatus::Success,
                        DmaBackingControlPhase::Prepared,
                        Some(backing),
                    ) => {
                        if known_backing.is_some_and(|known| known != backing) {
                            return Err(KernelStatus::ProviderDead);
                        }
                        *self.transport_journal = DeviceTransportJournal::Backing {
                            request: control_request,
                            backing: Some(backing),
                        };
                        Ok(PreparedDmaBackingOutcome::Prepared(
                            TransportPreparedDmaBacking {
                                backing,
                                operation: control_request.operation(),
                            },
                        ))
                    }
                    (
                        DeviceGatewayStatus::Success,
                        DmaBackingControlPhase::Committed,
                        Some(backing),
                    ) => {
                        if known_backing.is_some_and(|known| known != backing) {
                            return Err(KernelStatus::ProviderDead);
                        }
                        let grant = response
                            .committed_grant()
                            .ok_or(KernelStatus::ProviderDead)?;
                        self.finish_dma_control()?;
                        Ok(PreparedDmaBackingOutcome::AlreadyCommitted(grant))
                    }
                    (
                        DeviceGatewayStatus::TerminalAborted,
                        DmaBackingControlPhase::TerminalAborted,
                        Some(backing),
                    ) => {
                        if known_backing.is_some_and(|known| known != backing) {
                            return Err(KernelStatus::ProviderDead);
                        }
                        self.finish_dma_control()?;
                        Ok(PreparedDmaBackingOutcome::TerminalAborted)
                    }
                    _ => Err(KernelStatus::ProviderDead),
                }
            }
            _ => Err(map_status(words[0])),
        }
    }

    fn commit(&mut self, prepared: Self::Prepared) -> Result<DmaBackingPinGrant, KernelStatus> {
        self.admit_private_transport()?;
        let request = match *self.transport_journal {
            DeviceTransportJournal::Backing {
                request,
                backing: Some(backing),
            } if backing == prepared.backing && request.operation() == prepared.operation => {
                request
            }
            _ => return Err(KernelStatus::ProviderDead),
        };
        let input = request
            .prepared_response(prepared.backing)
            .ok_or(KernelStatus::ProviderDead)?;
        self.write_dma_control(input)?;
        let words = self.call_private(
            DeviceGatewayFunction::CommitDmaBacking,
            [
                prepared.backing.packed(),
                prepared.operation.raw(),
                0,
                0,
                0,
                0,
            ],
        );
        Self::require_empty_private_success(words)?;
        let response = self.read_dma_control()?;
        if response.phase() != DmaBackingControlPhase::Committed
            || response.backing() != Some(prepared.backing)
            || !response.matches_request(&request)
        {
            return Err(KernelStatus::ProviderDead);
        }
        let grant = response
            .committed_grant()
            .ok_or(KernelStatus::ProviderDead)?;
        self.finish_dma_control()?;
        Ok(grant)
    }

    fn abort(&mut self, prepared: Self::Prepared) -> Result<(), KernelStatus> {
        self.admit_private_transport()?;
        let request = match *self.transport_journal {
            DeviceTransportJournal::Backing {
                request,
                backing: Some(backing),
            } if backing == prepared.backing && request.operation() == prepared.operation => {
                request
            }
            _ => return Err(KernelStatus::ProviderDead),
        };
        let input = request
            .prepared_response(prepared.backing)
            .ok_or(KernelStatus::ProviderDead)?;
        self.write_dma_control(input)?;
        let words = self.call_private(
            DeviceGatewayFunction::AbortDmaBacking,
            [
                prepared.backing.packed(),
                prepared.operation.raw(),
                0,
                0,
                0,
                0,
            ],
        );
        Self::require_empty_private_success(words)?;
        let response = self.read_dma_control()?;
        if response.phase() != DmaBackingControlPhase::TerminalAborted
            || response.backing() != Some(prepared.backing)
            || !response.matches_request(&request)
        {
            return Err(KernelStatus::ProviderDead);
        }
        self.finish_dma_control()
    }

    fn quarantine(&mut self, _backing: DmaBackingPinId) {
        self.gateway.quarantined = true;
    }

    fn unpin(
        &mut self,
        request: DmaBackingUnpinRequest,
    ) -> Result<DmaBackingUnpinGrant, KernelStatus> {
        self.admit_private_transport()?;
        let transport = TransportDmaBackingClosure {
            backing: request.backing(),
            workspace: request.hivebase_workspace(),
            page_set_digest: request.page_set_digest(),
            pin_operation: request.pin_operation(),
            unpin_operation: request.unpin_operation(),
        };
        match *self.transport_journal {
            DeviceTransportJournal::Idle => {
                *self.transport_journal = DeviceTransportJournal::BackingClosure {
                    request: transport,
                    grant: None,
                };
            }
            DeviceTransportJournal::BackingClosure {
                request: existing,
                grant,
            } if existing == transport => {
                if let Some(grant) = grant {
                    return Ok(grant);
                }
            }
            _ => return Err(KernelStatus::ProviderDead),
        }
        let words = self.call_private(
            DeviceGatewayFunction::UnpinDmaBacking,
            [
                transport.backing.packed(),
                transport.pin_operation.raw(),
                transport.unpin_operation.raw(),
                0,
                0,
                0,
            ],
        );
        Self::require_private_success(words[0])?;
        let backing = DmaBackingPinId::from_packed(words[1]).ok_or(KernelStatus::ProviderDead)?;
        let pin_operation =
            DeviceGatewayOperationId::new(words[2]).ok_or(KernelStatus::ProviderDead)?;
        let unpin_operation =
            DeviceGatewayOperationId::new(words[3]).ok_or(KernelStatus::ProviderDead)?;
        let mut digest = [0u8; 32];
        for (index, word) in words[4..8].iter().copied().enumerate() {
            digest[index * 8..index * 8 + 8].copy_from_slice(&word.to_le_bytes());
        }
        if backing != transport.backing
            || pin_operation != transport.pin_operation
            || unpin_operation != transport.unpin_operation
            || digest != transport.page_set_digest
        {
            return Err(KernelStatus::ProviderDead);
        }
        let grant = DmaBackingUnpinGrant::new(
            backing,
            transport.workspace,
            digest,
            pin_operation,
            unpin_operation,
        )
        .ok_or(KernelStatus::ProviderDead)?;
        *self.transport_journal = DeviceTransportJournal::BackingClosure {
            request: transport,
            grant: Some(grant),
        };
        Ok(grant)
    }

    fn release(&mut self, grant: DmaBackingUnpinGrant) -> Result<(), KernelStatus> {
        self.admit_private_transport()?;
        match *self.transport_journal {
            DeviceTransportJournal::BackingClosure {
                request,
                grant: Some(found),
            } if found == grant
                && request.backing == grant.backing()
                && request.workspace == grant.workspace()
                && request.page_set_digest == grant.page_set_digest()
                && request.pin_operation == grant.pin_operation()
                && request.unpin_operation == grant.unpin_operation() => {}
            _ => return Err(KernelStatus::ProviderDead),
        }
        let words = self.call_private(
            DeviceGatewayFunction::ReleaseDmaBacking,
            [
                grant.backing().packed(),
                grant.pin_operation().raw(),
                grant.unpin_operation().raw(),
                0,
                0,
                0,
            ],
        );
        Self::require_empty_private_success(words)?;
        *self.transport_journal = DeviceTransportJournal::Idle;
        Ok(())
    }
}

impl<T: DeviceGatewayTransport, P: DmaControlPageAccess> DmaBackingPinGateway
    for DeviceGenerationOwner<T, P>
{
    type Prepared = TransportPreparedDmaBacking;

    fn prepare(
        &mut self,
        request: &DmaBackingPinGatewayRequest,
    ) -> Result<PreparedDmaBackingOutcome<Self::Prepared>, KernelStatus> {
        DmaBackingPinGateway::prepare(&mut self.private_transport(), request)
    }

    fn commit(&mut self, prepared: Self::Prepared) -> Result<DmaBackingPinGrant, KernelStatus> {
        DmaBackingPinGateway::commit(&mut self.private_transport(), prepared)
    }

    fn abort(&mut self, prepared: Self::Prepared) -> Result<(), KernelStatus> {
        DmaBackingPinGateway::abort(&mut self.private_transport(), prepared)
    }

    fn quarantine(&mut self, backing: DmaBackingPinId) {
        DmaBackingPinGateway::quarantine(&mut self.private_transport(), backing)
    }

    fn unpin(
        &mut self,
        request: DmaBackingUnpinRequest,
    ) -> Result<DmaBackingUnpinGrant, KernelStatus> {
        DmaBackingPinGateway::unpin(&mut self.private_transport(), request)
    }

    fn release(&mut self, grant: DmaBackingUnpinGrant) -> Result<(), KernelStatus> {
        DmaBackingPinGateway::release(&mut self.private_transport(), grant)
    }
}

impl<T: DeviceGatewayTransport, P: DmaControlPageAccess> DmaDeviceBindingGateway
    for DevicePrivateTransport<'_, T, P>
{
    type Prepared = TransportPreparedDmaBinding;

    fn prepare(
        &mut self,
        lease: DeviceLeaseId,
        workspace: WorkspaceResourceIdentity,
        backing: DmaBackingPinId,
        backing_offset: u64,
        length: u64,
        direction: DmaDirection,
        binding_key: u64,
        operation: DeviceGatewayOperationId,
    ) -> Result<PreparedDmaDeviceBindingOutcome<Self::Prepared>, KernelStatus> {
        self.admit_private_transport()?;
        let request = TransportDmaBindingRequest {
            lease,
            workspace,
            backing,
            backing_offset,
            length,
            direction,
            binding_key,
            operation,
        };
        let known_binding = match *self.transport_journal {
            DeviceTransportJournal::Idle => None,
            DeviceTransportJournal::Binding {
                request: existing,
                binding,
            } if existing == request => binding,
            _ => return Err(KernelStatus::ProviderDead),
        };
        *self.transport_journal = DeviceTransportJournal::Binding {
            request,
            binding: known_binding,
        };
        let words = self.call_private(
            DeviceGatewayFunction::PrepareDmaBinding,
            [
                lease.packed(),
                backing.packed(),
                backing_offset,
                length,
                direction as u64,
                operation.raw(),
            ],
        );
        match DeviceGatewayStatus::from_raw(words[0]) {
            Some(DeviceGatewayStatus::Success) if words[2..] == [0; 6] => {
                let binding =
                    DmaDeviceBindingId::from_packed(words[1]).ok_or(KernelStatus::ProviderDead)?;
                if known_binding.is_some_and(|known| known != binding) {
                    return Err(KernelStatus::ProviderDead);
                }
                *self.transport_journal = DeviceTransportJournal::Binding {
                    request,
                    binding: Some(binding),
                };
                Ok(PreparedDmaDeviceBindingOutcome::Prepared(
                    TransportPreparedDmaBinding { binding, request },
                ))
            }
            Some(DeviceGatewayStatus::Success) => {
                let grant = Self::binding_grant_from_words(request, words)?;
                *self.transport_journal = DeviceTransportJournal::Idle;
                Ok(PreparedDmaDeviceBindingOutcome::AlreadyCommitted(grant))
            }
            Some(DeviceGatewayStatus::TerminalAborted) if words[1..] == [0; 7] => {
                *self.transport_journal = DeviceTransportJournal::Idle;
                Ok(PreparedDmaDeviceBindingOutcome::TerminalAborted)
            }
            Some(_) => Err(map_status(words[0])),
            None => Err(KernelStatus::ProviderDead),
        }
    }

    fn commit(&mut self, prepared: Self::Prepared) -> Result<DmaDeviceBindingGrant, KernelStatus> {
        self.admit_private_transport()?;
        match *self.transport_journal {
            DeviceTransportJournal::Binding {
                request,
                binding: Some(binding),
            } if request == prepared.request && binding == prepared.binding => {}
            _ => return Err(KernelStatus::ProviderDead),
        }
        let words = self.call_private(
            DeviceGatewayFunction::CommitDmaBinding,
            [
                prepared.binding.packed(),
                prepared.request.operation.raw(),
                0,
                0,
                0,
                0,
            ],
        );
        let grant = Self::binding_grant_from_words(prepared.request, words)?;
        if grant.binding() != prepared.binding {
            return Err(KernelStatus::ProviderDead);
        }
        *self.transport_journal = DeviceTransportJournal::Idle;
        Ok(grant)
    }

    fn abort(&mut self, prepared: Self::Prepared) -> Result<(), KernelStatus> {
        self.admit_private_transport()?;
        match *self.transport_journal {
            DeviceTransportJournal::Binding {
                request,
                binding: Some(binding),
            } if request == prepared.request && binding == prepared.binding => {}
            _ => return Err(KernelStatus::ProviderDead),
        }
        let words = self.call_private(
            DeviceGatewayFunction::AbortDmaBinding,
            [
                prepared.binding.packed(),
                prepared.request.operation.raw(),
                0,
                0,
                0,
                0,
            ],
        );
        Self::require_empty_private_success(words)?;
        *self.transport_journal = DeviceTransportJournal::Idle;
        Ok(())
    }

    fn quarantine(&mut self, _binding: DmaDeviceBindingId) {
        self.gateway.quarantined = true;
    }

    fn unmap(
        &mut self,
        binding: DmaDeviceBindingId,
        operation: DeviceGatewayOperationId,
    ) -> Result<DmaDeviceUnmapReceipt, KernelStatus> {
        self.admit_private_transport()?;
        match *self.transport_journal {
            DeviceTransportJournal::Idle => {
                *self.transport_journal = DeviceTransportJournal::BindingClosure {
                    binding,
                    operation,
                    receipt: None,
                };
            }
            DeviceTransportJournal::BindingClosure {
                binding: existing_binding,
                operation: existing_operation,
                receipt,
            } if existing_binding == binding && existing_operation == operation => {
                if let Some(receipt) = receipt {
                    return Ok(receipt);
                }
            }
            _ => return Err(KernelStatus::ProviderDead),
        }
        let words = self.call_private(
            DeviceGatewayFunction::UnmapDmaBinding,
            [binding.packed(), operation.raw(), 0, 0, 0, 0],
        );
        Self::require_private_success(words[0])?;
        if words[7] != 0 {
            return Err(KernelStatus::ProviderDead);
        }
        let receipt = DmaDeviceUnmapReceipt::new(
            DmaDeviceBindingId::from_packed(words[1]).ok_or(KernelStatus::ProviderDead)?,
            DeviceLeaseId::from_packed(words[2]).ok_or(KernelStatus::ProviderDead)?,
            words[3],
            DmaBackingPinId::from_packed(words[4]).ok_or(KernelStatus::ProviderDead)?,
            DeviceGatewayOperationId::new(words[5]).ok_or(KernelStatus::ProviderDead)?,
            DeviceGatewayOperationId::new(words[6]).ok_or(KernelStatus::ProviderDead)?,
        )
        .ok_or(KernelStatus::ProviderDead)?;
        if receipt.binding() != binding || receipt.unmap_operation() != operation {
            return Err(KernelStatus::ProviderDead);
        }
        *self.transport_journal = DeviceTransportJournal::BindingClosure {
            binding,
            operation,
            receipt: Some(receipt),
        };
        Ok(receipt)
    }

    fn release(&mut self, receipt: DmaDeviceUnmapReceipt) -> Result<(), KernelStatus> {
        self.admit_private_transport()?;
        match *self.transport_journal {
            DeviceTransportJournal::BindingClosure {
                binding,
                operation,
                receipt: Some(found),
            } if binding == receipt.binding()
                && operation == receipt.unmap_operation()
                && found == receipt => {}
            _ => return Err(KernelStatus::ProviderDead),
        }
        let words = self.call_private(
            DeviceGatewayFunction::ReleaseDmaBinding,
            [
                receipt.binding().packed(),
                receipt.lease().packed(),
                receipt.lease_epoch(),
                receipt.backing().packed(),
                receipt.mapping_operation().raw(),
                receipt.unmap_operation().raw(),
            ],
        );
        Self::require_empty_private_success(words)?;
        *self.transport_journal = DeviceTransportJournal::Idle;
        Ok(())
    }
}

impl<T: DeviceGatewayTransport, P: DmaControlPageAccess> DmaDeviceBindingGateway
    for DeviceGenerationOwner<T, P>
{
    type Prepared = TransportPreparedDmaBinding;

    fn prepare(
        &mut self,
        lease: DeviceLeaseId,
        workspace: WorkspaceResourceIdentity,
        backing: DmaBackingPinId,
        backing_offset: u64,
        length: u64,
        direction: DmaDirection,
        binding_key: u64,
        operation: DeviceGatewayOperationId,
    ) -> Result<PreparedDmaDeviceBindingOutcome<Self::Prepared>, KernelStatus> {
        DmaDeviceBindingGateway::prepare(
            &mut self.private_transport(),
            lease,
            workspace,
            backing,
            backing_offset,
            length,
            direction,
            binding_key,
            operation,
        )
    }

    fn commit(&mut self, prepared: Self::Prepared) -> Result<DmaDeviceBindingGrant, KernelStatus> {
        DmaDeviceBindingGateway::commit(&mut self.private_transport(), prepared)
    }

    fn abort(&mut self, prepared: Self::Prepared) -> Result<(), KernelStatus> {
        DmaDeviceBindingGateway::abort(&mut self.private_transport(), prepared)
    }

    fn quarantine(&mut self, binding: DmaDeviceBindingId) {
        DmaDeviceBindingGateway::quarantine(&mut self.private_transport(), binding)
    }

    fn unmap(
        &mut self,
        binding: DmaDeviceBindingId,
        operation: DeviceGatewayOperationId,
    ) -> Result<DmaDeviceUnmapReceipt, KernelStatus> {
        DmaDeviceBindingGateway::unmap(&mut self.private_transport(), binding, operation)
    }

    fn release(&mut self, receipt: DmaDeviceUnmapReceipt) -> Result<(), KernelStatus> {
        DmaDeviceBindingGateway::release(&mut self.private_transport(), receipt)
    }
}

fn validate_map_request_shape(
    request: CapInvokeRequest,
    now: Deadline,
) -> Result<(), KernelStatus> {
    if request.control.mode() != InvokeMode::Blocking
        || request.control.inline_count() != 0
        || request.control.attachment_count() != 0
        || !request.deadline.is_well_formed()
        || request.deadline.clock_epoch == 0
        || request.inline_words != [0, 0]
        || request.descriptor == RawHandle::INVALID
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if request.deadline.clock_epoch != now.clock_epoch {
        return Err(KernelStatus::ClockEpochMismatch);
    }
    if request.deadline.ticks <= now.ticks {
        return Err(KernelStatus::DeadlineExceeded);
    }
    Ok(())
}

#[allow(clippy::type_complexity)]
pub(crate) fn validate_live_driver<
    const PROCESSES: usize,
    const THREADS: usize,
    const START_PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    const BUFFERS: usize,
    const BUFFER_BYTES: usize,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
>(
    lifecycle: &StartCommitAuthority<
        PROCESSES,
        THREADS,
        START_PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    objects: &ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
    caller: ObjectRef,
    device: ObjectRef,
) -> Result<crate::device::DeviceBinding, KernelStatus> {
    let principal = lifecycle.device_activation_principal(caller)?;
    let binding = objects.devices().binding(device)?;
    if principal.caller.process != binding.driver
        || principal.caller.workspace.workspace != binding.workspace
        || principal.lifecycle_epoch != binding.driver_lifecycle_epoch
        || principal.address_space != binding.address_space
    {
        return Err(KernelStatus::OperationDenied);
    }
    Ok(binding)
}

impl<T: DeviceGatewayTransport> DeviceGatewaySession<T> {
    pub const fn new(transport: T) -> Self {
        Self {
            transport,
            reconciliation_operation: None,
            quarantined: false,
            orphan_aperture: None,
        }
    }

    /// Resolve one machine-policy digest against Frozen HiveBase inventory. This read-only query
    /// neither allocates a lease nor changes the gateway reconciliation state.
    pub fn resolve_resource(
        &mut self,
        resource_digest: [u8; 32],
    ) -> Result<PhysicalDeviceResolution, KernelStatus> {
        self.admit_generation()?;
        if resource_digest == [0; 32] {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut args = [0u64; 6];
        for (index, word) in resource_digest.chunks_exact(8).enumerate() {
            args[index] = u64::from_le_bytes(word.try_into().expect("fixed digest word"));
        }
        let words = self
            .transport
            .call(DeviceGatewayFunction::ResolveResource, args);
        require_success(words[0])?;
        let physical_device =
            PhysicalDeviceId::from_packed(words[1]).ok_or(KernelStatus::InvalidDescriptor)?;
        let class =
            DeviceClass::from_raw(words[3] as u16).ok_or(KernelStatus::InvalidDescriptor)?;
        let isolation = DmaIsolation::from_raw((words[3] >> 16) as u16)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let interface_revision = (words[3] >> 32) as u32;
        let mut echoed_digest = [0u8; 32];
        for (index, word) in words[4..8].iter().copied().enumerate() {
            echoed_digest[index * 8..index * 8 + 8].copy_from_slice(&word.to_le_bytes());
        }
        let resolution = PhysicalDeviceResolution::new(
            echoed_digest,
            physical_device,
            words[2],
            class,
            isolation,
            interface_revision,
        )
        .ok_or(KernelStatus::InvalidDescriptor)?;
        if resolution.resource_digest() != resource_digest {
            return Err(KernelStatus::StalePermit);
        }
        Ok(resolution)
    }

    pub fn acquire(
        &mut self,
        physical_device: PhysicalDeviceId,
        interface_revision: u32,
        operation: DeviceGatewayOperationId,
    ) -> Result<PhysicalDeviceLeaseGrant, KernelStatus> {
        self.admit_generation()?;
        if self
            .reconciliation_operation
            .is_some_and(|pending| pending != operation)
        {
            return Err(KernelStatus::ProviderDead);
        }
        if interface_revision == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let prepared_words = self.transport.call(
            DeviceGatewayFunction::PrepareLease,
            [
                physical_device.packed(),
                interface_revision as u64,
                operation.raw(),
                0,
                0,
                0,
            ],
        );
        if let Err(error) = require_success(prepared_words[0]) {
            if self.reconciliation_operation == Some(operation) {
                if error == KernelStatus::StalePermit {
                    // The same physical resource no longer owns this operation. HiveBase only
                    // emits Stale here after an exact abort became terminal; a newer/different
                    // live owner would report Busy. The caller may clear its bound attempt.
                    self.reconciliation_operation = None;
                    return Err(error);
                }
                // Any other answer fails to prove that the ambiguous attempt has no live lease.
                return Err(KernelStatus::ProviderDead);
            }
            if error == KernelStatus::ProviderDead {
                self.reconciliation_operation = Some(operation);
            }
            return Err(error);
        }
        let Some(lease) = DeviceLeaseId::from_packed(prepared_words[1]) else {
            // HS 声称 prepare 成功却没有返回可寻址的 exact lease；无法安全
            // cancel，当前 gateway generation 必须停止接受新激活。
            self.reconciliation_operation = Some(operation);
            return Err(KernelStatus::ProviderDead);
        };

        // prepare 的 a2=0；幂等重试若已经 commit，则 HS 直接返回完整 header。
        let header = if prepared_words[2] != 0 {
            prepared_words
        } else {
            let committed = self.transport.call(
                DeviceGatewayFunction::CommitLease,
                [lease.packed(), operation.raw(), 0, 0, 0, 0],
            );
            if require_success(committed[0]).is_ok() {
                committed
            } else {
                // Commit response异常时先查询唯一 lease 事实；若实际上未提交，再
                // abort prepared reservation。绝不盲目重发另一个 acquire operation。
                let observed = self.transport.call(
                    DeviceGatewayFunction::ReadLiveGrant,
                    [lease.packed(), 0, 0, 0, 0, 0],
                );
                if require_success(observed[0]).is_ok() {
                    observed
                } else {
                    let error = self.rollback_failure(lease, operation, map_status(committed[0]));
                    return Err(error);
                }
            }
        };
        let header = match decode_header(header) {
            Ok(header) => header,
            Err(error) => {
                return Err(self.rollback_failure(lease, operation, error));
            }
        };
        if header.lease != lease
            || header.physical_device != physical_device
            || header.interface_revision != interface_revision
        {
            return Err(self.rollback_failure(lease, operation, KernelStatus::StalePermit));
        }

        let mut windows = [DeviceWindowGrant::unused(); DEVICE_WINDOW_LIMIT];
        let mut ordinal = 0;
        while ordinal < windows.len() {
            let words = self.transport.call(
                DeviceGatewayFunction::ReadWindow,
                [lease.packed(), ordinal as u64, 0, 0, 0, 0],
            );
            if let Err(error) = require_success(words[0]) {
                return Err(self.rollback_failure(lease, operation, error));
            }
            if words[4] != header.lease_epoch
                || words[1] > u16::MAX as u64
                || words[2] > u32::MAX as u64
                || words[3] > 1
            {
                return Err(self.rollback_failure(lease, operation, KernelStatus::StalePermit));
            }
            let Some(window) =
                DeviceWindowGrant::new(words[1] as u16, words[2] as u32, words[3] == 1).or_else(
                    || {
                        if words[1] == 0 && words[2] == 0 && words[3] == 0 {
                            Some(DeviceWindowGrant::unused())
                        } else {
                            None
                        }
                    },
                )
            else {
                return Err(self.rollback_failure(
                    lease,
                    operation,
                    KernelStatus::InvalidDescriptor,
                ));
            };
            windows[ordinal] = window;
            ordinal += 1;
        }
        match PhysicalDeviceLeaseGrant::new(
            header.physical_device,
            header.lease,
            header.lease_epoch,
            header.resource_revision,
            header.class,
            header.isolation,
            header.workspace,
            header.interface_revision,
            windows,
        ) {
            Some(grant) => {
                if self.reconciliation_operation == Some(operation) {
                    self.reconciliation_operation = None;
                }
                Ok(grant)
            }
            None => Err(self.rollback_failure(lease, operation, KernelStatus::InvalidDescriptor)),
        }
    }

    /// Acquire the lease for one exact prior Frozen-inventory resolution. A changed physical
    /// revision/class/isolation/interface is rolled back with the same operation before the error
    /// is returned; rollback ambiguity closes this gateway as ProviderDead.
    pub fn acquire_resolved(
        &mut self,
        resolution: PhysicalDeviceResolution,
        operation: DeviceGatewayOperationId,
    ) -> Result<PhysicalDeviceLeaseGrant, KernelStatus> {
        let grant = self.acquire(
            resolution.physical_device(),
            resolution.interface_revision(),
            operation,
        )?;
        if grant.physical_device() != resolution.physical_device()
            || grant.resource_revision() != resolution.resource_revision()
            || grant.class() != resolution.class()
            || grant.isolation() != resolution.isolation()
            || grant.interface_revision() != resolution.interface_revision()
        {
            return Err(self.rollback_failure(grant.lease(), operation, KernelStatus::StalePermit));
        }
        Ok(grant)
    }

    /// 只用于 activation 尚未发布任何本地 Device/G-stage/IOMMU attachment 的
    /// rollback。取消失败把 gateway 绑定到该 exact operation 进入 reconciliation；调用方
    /// 得到 ProviderDead，不能换 operation。后续只允许用同一 operation 重试。
    fn rollback_failure(
        &mut self,
        lease: DeviceLeaseId,
        operation: DeviceGatewayOperationId,
        original: KernelStatus,
    ) -> KernelStatus {
        let cancelled = self.transport.call(
            DeviceGatewayFunction::AbortLease,
            [lease.packed(), operation.raw(), 0, 0, 0, 0],
        );
        if require_success(cancelled[0]).is_ok() {
            if self.reconciliation_operation == Some(operation) {
                self.reconciliation_operation = None;
            }
            original
        } else {
            self.reconciliation_operation = Some(operation);
            KernelStatus::ProviderDead
        }
    }

    pub const fn reconciliation_required(&self) -> bool {
        self.reconciliation_operation.is_some() || self.quarantined
    }

    /// A still-unpublished activation keeps its original permit/operation until exact AbortLease
    /// is known terminal. This is also the original D90 path when a principal dies mid-acquire.
    pub(crate) fn abort_unpublished_activation(
        &mut self, activation: crate::device::PreparedDeviceActivation,
    ) -> Result<(), KernelStatus> {
        let operation = activation.gateway_operation;
        if self.reconciliation_operation != Some(operation) { return Ok(()); }
        let grant = match activation.resolution {
            Some(resolution) => self.acquire_resolved(resolution, operation),
            None => self.acquire(activation.physical_device, activation.interface_revision, operation),
        };
        match grant {
            Ok(grant) => match self.rollback_failure(grant.lease(), operation, KernelStatus::Cancelled) {
                KernelStatus::Cancelled => Ok(()),
                status => Err(status),
            },
            Err(_) if !self.reconciliation_required() => Ok(()),
            Err(status) => Err(status),
        }
    }

    #[cfg(test)]
    pub fn into_inner(self) -> T {
        self.transport
    }

    fn admit_generation(&self) -> Result<(), KernelStatus> {
        if self.quarantined {
            Err(KernelStatus::ProviderDead)
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct DmaBackingPinGatewayRequest {
    workspace: WorkspaceResourceIdentity,
    page_count: usize,
    pages: [Option<ResidentDmaBackingFact>; MAX_RESIDENT_DMA_PIN_PAGES],
    page_set_digest: [u8; 32],
    kind: crate::device::PinnedDmaKind,
    allowed_direction: crate::device::DmaDirection,
    operation: DeviceGatewayOperationId,
}

impl DmaBackingPinGatewayRequest {
    pub(crate) const fn workspace(&self) -> WorkspaceResourceIdentity {
        self.workspace
    }

    pub(crate) const fn page_count(&self) -> usize {
        self.page_count
    }

    pub(crate) fn page(&self, index: usize) -> Option<ResidentDmaBackingFact> {
        self.pages.get(index).copied().flatten()
    }

    pub(crate) const fn page_set_digest(&self) -> [u8; 32] {
        self.page_set_digest
    }

    pub(crate) const fn kind(&self) -> crate::device::PinnedDmaKind {
        self.kind
    }

    pub(crate) const fn allowed_direction(&self) -> crate::device::DmaDirection {
        self.allowed_direction
    }

    pub(crate) const fn operation(&self) -> DeviceGatewayOperationId {
        self.operation
    }
}

pub(crate) trait DmaBackingPinGateway {
    type Prepared: Copy;

    /// An `Err` is not proof of zero effect. `abort` may return `Ok` only after the exact operation
    /// is terminal and owns no Prepared/Live backing; otherwise the kernel retains its journal and
    /// retries `prepare` with the same operation.
    fn prepare(
        &mut self,
        request: &DmaBackingPinGatewayRequest,
    ) -> Result<PreparedDmaBackingOutcome<Self::Prepared>, KernelStatus>;
    fn commit(&mut self, prepared: Self::Prepared) -> Result<DmaBackingPinGrant, KernelStatus>;
    fn abort(&mut self, prepared: Self::Prepared) -> Result<(), KernelStatus>;
    fn quarantine(&mut self, backing: DmaBackingPinId);
    fn unpin(
        &mut self,
        request: DmaBackingUnpinRequest,
    ) -> Result<DmaBackingUnpinGrant, KernelStatus>;
    fn release(&mut self, grant: DmaBackingUnpinGrant) -> Result<(), KernelStatus>;
}

pub(crate) enum PreparedDmaBackingOutcome<P> {
    Prepared(P),
    AlreadyCommitted(DmaBackingPinGrant),
    /// Trusted exact reconciliation proved that the operation owns no backing pin. Only this
    /// outcome permits the kernel to discard the crossed-gateway Prepared journal.
    TerminalAborted,
}

fn dma_backing_request(prepared: &PreparedDmaPinTransaction) -> DmaBackingPinGatewayRequest {
    let mut pages = [None; MAX_RESIDENT_DMA_PIN_PAGES];
    for (index, page) in pages.iter_mut().enumerate().take(prepared.page_count()) {
        *page = Some(
            prepared
                .backing_fact(index)
                .expect("local pin prepare returned a dense backing fact set"),
        );
    }
    DmaBackingPinGatewayRequest {
        workspace: prepared.hivebase_workspace(),
        page_count: prepared.page_count(),
        pages,
        page_set_digest: prepared.page_set_digest(),
        kind: prepared.kind(),
        allowed_direction: prepared.allowed_direction(),
        operation: prepared
            .saved_operation()
            .expect("gateway request requires a persisted DMA pin operation"),
    }
}

enum DmaPinCompletionError {
    /// Exact local/HS reconciliation proved that neither a live backing nor a prepared pin
    /// remains. A paired Buffer reservation may be released.
    Terminal(KernelStatus),
    /// The pin journal and its resident reservations remain the sole retry owner.
    Retryable(KernelStatus),
}

impl DmaPinCompletionError {
    const fn status(&self) -> KernelStatus {
        match self {
            Self::Terminal(status) | Self::Retryable(status) => *status,
        }
    }

    const fn is_terminal(&self) -> bool {
        matches!(self, Self::Terminal(_))
    }
}

fn complete_prepared_dma_pin<
    G: DmaBackingPinGateway,
    const PINS: usize,
    const RESIDENTS: usize,
    const RESIDENT_ATTACHMENTS: usize,
>(
    gateway: &mut G,
    pins: &mut DmaPinAuthority<PINS>,
    resident: &mut ResidentPageAuthority<RESIDENTS, RESIDENT_ATTACHMENTS>,
    operations: &mut DeviceGatewayOperationAuthority,
    mut prepared: PreparedDmaPinTransaction,
) -> Result<crate::device::PinnedDmaBufferReceipt, DmaPinCompletionError> {
    let operation = match prepared.saved_operation() {
        Some(operation) => operation,
        None => match operations.mint() {
            Ok(operation) => {
                if let Err(error) = pins.bind_prepared_pin_operation(&mut prepared, operation) {
                    pins.abort_local_pin(prepared, resident)
                        .expect("fresh DMA pin remains local when operation binding fails");
                    return Err(DmaPinCompletionError::Terminal(error));
                }
                operation
            }
            Err(error) => {
                pins.abort_local_pin(prepared, resident)
                    .expect("operation exhaustion precedes every HiveBase DMA pin effect");
                return Err(DmaPinCompletionError::Terminal(error));
            }
        },
    };
    let request = dma_backing_request(&prepared);
    let gateway_prepared = gateway
        .prepare(&request)
        .map_err(DmaPinCompletionError::Retryable)?;
    let grant = match gateway_prepared {
        PreparedDmaBackingOutcome::TerminalAborted => {
            pins.abort_pin_terminal(prepared, operation, resident)
                .expect("exact terminal abort must match the DMA pin journal");
            return Err(DmaPinCompletionError::Terminal(KernelStatus::StalePermit));
        }
        PreparedDmaBackingOutcome::AlreadyCommitted(grant) => grant,
        PreparedDmaBackingOutcome::Prepared(gateway_prepared) => {
            match gateway.commit(gateway_prepared) {
                Ok(grant) => grant,
                Err(error) => {
                    let rollback_succeeded = gateway.abort(gateway_prepared).is_ok();
                    if rollback_succeeded {
                        pins.abort_pin_terminal(prepared, operation, resident)
                            .expect("terminal HiveBase abort must match the DMA pin journal");
                        return Err(DmaPinCompletionError::Terminal(error));
                    }
                    return Err(DmaPinCompletionError::Retryable(KernelStatus::ProviderDead));
                }
            }
        }
    };
    let receipt = DmaBackingPinReceipt::from_hivebase_grant(grant, prepared.pin());
    let exact = grant.workspace() == request.workspace()
        && grant.page_count() as usize == request.page_count()
        && grant.page_set_digest() == request.page_set_digest()
        && grant.kind() == request.kind()
        && grant.allowed_direction() == request.allowed_direction()
        && grant.operation() == request.operation();
    if !exact || receipt.is_none() {
        gateway.quarantine(grant.backing());
        return Err(DmaPinCompletionError::Retryable(KernelStatus::ProviderDead));
    }
    if pins
        .bind_prepared_backing(
            prepared.pin(),
            receipt.expect("exact authenticated grant must form a backing receipt"),
        )
        .is_err()
    {
        gateway.quarantine(grant.backing());
        return Err(DmaPinCompletionError::Retryable(KernelStatus::ProviderDead));
    }
    pins.commit_pin(prepared, resident)
        .map_err(DmaPinCompletionError::Retryable)
}

/// SYSTEM MM plan、ResidentPage reservations 与 HS physical backing pin 的
/// recoverable composite。所有 local fallible checks precede HS commit；grant
/// 必须 exact-match request 才能发布 live kernel pin。
#[allow(clippy::too_many_arguments)]
#[cfg(test)]
pub(crate) fn pin_dma_buffer<
    G: DmaBackingPinGateway,
    const PINS: usize,
    const RESIDENTS: usize,
    const RESIDENT_ATTACHMENTS: usize,
>(
    gateway: &mut G,
    pins: &mut DmaPinAuthority<PINS>,
    resident: &mut ResidentPageAuthority<RESIDENTS, RESIDENT_ATTACHMENTS>,
    operations: &mut DeviceGatewayOperationAuthority,
    plan: MmDmaPinPlan,
    resolved_pages: &[crate::vm::ResolvedResidentPage],
) -> Result<crate::device::PinnedDmaBufferReceipt, KernelStatus> {
    let prepared = pins.prepare_pin(plan, resolved_pages, resident)?;
    complete_prepared_dma_pin(gateway, pins, resident, operations, prepared)
        .map_err(|error| error.status())
}

/// Exact resident pin plus invisible Buffer reservation. A committed pin is published into the
/// pre-reserved slot in the same kernel gate; uncertain HS outcomes retain both journals for exact
/// retry, while terminal zero-effect releases both.
#[allow(clippy::too_many_arguments)]
pub(crate) fn publish_dma_window<
    G: DmaBackingPinGateway,
    const BUFFERS: usize,
    const BUFFER_BYTES: usize,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
    const RESIDENTS: usize,
    const RESIDENT_ATTACHMENTS: usize,
>(
    gateway: &mut G,
    objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
    resident: &mut ResidentPageAuthority<RESIDENTS, RESIDENT_ATTACHMENTS>,
    operations: &mut DeviceGatewayOperationAuthority,
    plan: MmDmaPinPlan,
    resolved_pages: &[crate::vm::ResolvedResidentPage],
) -> Result<(ObjectRef, bool), KernelStatus> {
    if let Some((object, _)) = objects.existing_dma_window(plan, resolved_pages)? {
        return Ok((object, false));
    }
    let prepared = objects
        .dma_pins_mut()
        .prepare_pin(plan, resolved_pages, resident)?;
    let pin = prepared.pin();
    let publication = match objects.reserve_dma_window(pin) {
        Ok(publication) => publication,
        Err(error) => {
            if prepared.saved_operation().is_none() {
                objects
                    .dma_pins_mut()
                    .abort_local_pin(prepared, resident)
                    .expect("fresh pin has no external effect before Buffer reservation");
            }
            return Err(error);
        }
    };
    match complete_prepared_dma_pin(
        gateway,
        objects.dma_pins_mut(),
        resident,
        operations,
        prepared,
    ) {
        Ok(receipt) => Ok((objects.commit_dma_window(publication, receipt), true)),
        Err(error) => {
            if error.is_terminal() {
                objects.abort_dma_window(publication);
            }
            Err(error.status())
        }
    }
}

/// device attachment 已删除后执行的 backing unpin composite。HS physical unpin
/// 先完成；kernel resident attachment 随后进入 BackingDetached tombstone；只有
/// HS terminal release 成功后 kernel pin generation 才允许复用。任一步失败均可
/// 用同一 unpin operation 幂等重试。
pub(crate) fn unpin_dma_buffer<
    G: DmaBackingPinGateway,
    const PINS: usize,
    const RESIDENTS: usize,
    const RESIDENT_ATTACHMENTS: usize,
>(
    gateway: &mut G,
    pins: &mut DmaPinAuthority<PINS>,
    resident: &mut ResidentPageAuthority<RESIDENTS, RESIDENT_ATTACHMENTS>,
    operations: &mut DeviceGatewayOperationAuthority,
    pin: crate::device::DmaPinId,
) -> Result<(), KernelStatus> {
    let request = pins.begin_unpin(pin, operations)?;
    let grant = gateway.unpin(request)?;
    if grant.backing() != request.backing()
        || grant.workspace() != request.hivebase_workspace()
        || grant.page_set_digest() != request.page_set_digest()
        || grant.pin_operation() != request.pin_operation()
        || grant.unpin_operation() != request.unpin_operation()
    {
        gateway.quarantine(grant.backing());
        return Err(KernelStatus::ProviderDead);
    }
    pins.finish_unpin(DmaBackingUnpinReceipt::from_hivebase(grant), resident)?;
    gateway.release(grant)?;
    pins.release_unpin(grant)
}

/// resource-service policy、Live lifecycle、kernel Device/HandleTable 与 HiveBase
/// physical lease 的唯一 activation composite。所有本地 fallible preflight 都在
/// gateway acquire 前完成；acquire 成功后只执行由同一 `&mut` gate 保证的不可失败
/// commit，不存在“live lease 已返回但本地容量不足”的普通错误路径。
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn activate_device<
    T: DeviceGatewayTransport,
    const ACTIVATION_PERMITS: usize,
    const PROCESSES: usize,
    const THREADS: usize,
    const START_PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    const BUFFERS: usize,
    const BUFFER_BYTES: usize,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
    const WAIT_SOURCES: usize,
    const WAIT_REGISTRATIONS: usize,
>(
    gateway: &mut DeviceGatewaySession<T>,
    permits: &mut DeviceActivationPermitArena<ACTIVATION_PERMITS>,
    lifecycle: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        START_PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
    waits: &mut WaitCore<THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
    permit: DeviceActivationPermitId,
    resource_service: ObjectRef,
    now: Deadline,
    expected_handle: Option<RawHandle>,
) -> Result<DeviceActivationOutcome, KernelStatus> {
    if let Ok(outcome) = permits.consumed(permit) {
        return Ok(outcome);
    }
    let activation = permits.prepared(permit, resource_service)?;
    let current_resource_service = match lifecycle.device_activation_principal(resource_service) {
        Ok(principal) => principal,
        Err(error) => {
            gateway.abort_unpublished_activation(activation)?;
            permits.abort(permit)?;
            return Err(error);
        }
    };
    if current_resource_service != activation.resource_service {
        gateway.abort_unpublished_activation(activation)?;
        permits.abort(permit)?;
        return Err(KernelStatus::StalePermit);
    }
    let driver = activation.driver.caller.process;
    let current_driver = match lifecycle.device_activation_principal(driver) {
        Ok(principal) => principal,
        Err(error) => {
            gateway.abort_unpublished_activation(activation)?;
            permits.abort(permit)?;
            return Err(error);
        }
    };
    if current_driver != activation.driver {
        gateway.abort_unpublished_activation(activation)?;
        permits.abort(permit)?;
        return Err(KernelStatus::StalePermit);
    }

    // 这些计划不发布状态；同一函数持有 lifecycle/object authority 的独占
    // mutation gate，因此 gateway 同步往返期间 exact slot/fact 不会漂移。
    let mint = objects.devices().prepare_mint(activation.physical_device)?;
    let install = lifecycle.prepare_device_install(driver, activation.grant, now)?;
    if expected_handle.is_some_and(|expected| lifecycle.handles(driver)
        .and_then(|table| table.preflight_issue(HandleType::Device)) != Ok(expected)) {
        return Err(KernelStatus::StalePermit);
    }
    let wait_source = waits.preflight_create_source()?;

    let physical_grant = match activation.resolution {
        Some(resolution) => gateway.acquire_resolved(resolution, activation.gateway_operation),
        None => gateway.acquire(activation.physical_device, activation.interface_revision, activation.gateway_operation),
    }?;
    let receipt = DeviceLeaseReceipt::from_gateway_grant(
        physical_grant,
        driver,
        activation.driver.lifecycle_epoch,
        activation.driver.caller.workspace.workspace,
        activation.driver.address_space,
        activation.interface_revision,
        activation.grant.revocation,
    )
    .expect("authenticated gateway grant must match the preflighted activation permit");
    let device = objects.devices_mut().commit_prepared_mint(mint, receipt);
    objects.devices_mut().commit_new_interrupt_wait_source(waits, device, wait_source);
    let handle = lifecycle.commit_prepared_device_install(install, device, objects);
    let outcome = DeviceActivationOutcome {
        device,
        handle,
        lease: physical_grant.lease(),
        lease_epoch: physical_grant.lease_epoch(),
        policy_revision: activation.policy_revision,
        gateway_operation: activation.gateway_operation,
    };
    permits.commit(permit, outcome);
    Ok(outcome)
}

/// Source-closed boot activation of one stable Device ObjectRef. Resolution is read-only; before
/// the first lease mutation, the kernel-minted operation is persisted in the reservation. A
/// non-ambiguous failure clears that attempt, while ProviderDead retains it so the same operation
/// can be retried. Success changes only DeviceAuthority `BootReserved -> Live`; the BootStaged
/// table remains byte-for-byte unchanged for the outer StartCommit.
pub(crate) fn activate_boot_reserved_device<
    T: DeviceGatewayTransport,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
>(
    gateway: &mut DeviceGatewaySession<T>,
    operations: &mut DeviceGatewayOperationAuthority,
    devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    device: ObjectRef,
) -> Result<ObjectRef, KernelStatus> {
    let spec = devices.boot_reservation_spec(device)?;
    let attempt = match devices.boot_activation_attempt(device) {
        Err(KernelStatus::AlreadyCompleted) => return Ok(device),
        Err(error) => return Err(error),
        Ok(attempt) => attempt,
    };
    let (operation, resolution, fresh_attempt) = match attempt {
        Some((operation, resolution)) => (operation, resolution, false),
        None => {
            let resolution = gateway.resolve_resource(spec.platform_resource_digest)?;
            let operation = operations.mint()?;
            devices.bind_boot_activation_attempt(device, operation, resolution)?;
            (operation, resolution, true)
        }
    };
    let prepared = match devices.preflight_boot_activation(device) {
        Ok(prepared) => prepared,
        Err(error) => {
            if fresh_attempt {
                devices.clear_aborted_boot_activation_operation(device, operation)?;
                return Err(error);
            }
            return Err(KernelStatus::ProviderDead);
        }
    };
    let physical_grant = match gateway.acquire_resolved(resolution, operation) {
        Ok(grant) => grant,
        Err(error) => {
            if error != KernelStatus::ProviderDead {
                devices.clear_aborted_boot_activation_operation(device, operation)?;
            }
            return Err(error);
        }
    };
    let revocation = devices
        .current_revocation(device)
        .expect("preflighted boot Device reservation retains its revocation domain");
    let receipt = DeviceLeaseReceipt::from_gateway_grant(
        physical_grant,
        spec.driver,
        spec.driver_lifecycle_epoch,
        spec.workspace,
        spec.address_space,
        spec.interface_revision,
        revocation,
    )
    .expect("exact resolution and a well-formed reservation must form a Device lease receipt");
    Ok(devices.commit_boot_activation(prepared, receipt))
}

/// C2 host/cross gateway seam。正式 SBI transport 在 C3 的新 BootGeneration
/// G-stage backend 就绪后实现；旧 2MiB 全局 MMIO runtime 不允许实现此 trait。
/// `commit` 返回 Err 前必须确认 aperture 未发布，或把自身转入 reconciliation；
/// `quarantine` 记录“HS live、VS unpublished/invalid”的孤儿事实，后续新映射
/// 一律 fail-closed。
pub(crate) trait DeviceMmioApertureGateway {
    type Prepared: Copy;

    #[allow(clippy::too_many_arguments)]
    fn prepare(
        &mut self,
        lease: DeviceLeaseId,
        workspace: WorkspaceResourceIdentity,
        window_index: u16,
        window_offset: u64,
        length: u64,
        writable: bool,
        operation: DeviceGatewayOperationId,
    ) -> Result<PreparedApertureOutcome<Self::Prepared>, KernelStatus>;
    fn commit(&mut self, prepared: Self::Prepared)
        -> Result<DeviceMmioApertureGrant, KernelStatus>;
    fn abort(&mut self, prepared: Self::Prepared) -> Result<(), KernelStatus>;
    fn quarantine(&mut self, aperture: DeviceApertureId);
    fn unmap(
        &mut self,
        aperture: DeviceApertureId,
        operation: DeviceGatewayOperationId,
    ) -> Result<DeviceMmioUnmapReceipt, KernelStatus>;
    fn release(&mut self, receipt: DeviceMmioUnmapReceipt) -> Result<(), KernelStatus>;
}

pub(crate) enum PreparedApertureOutcome<P> {
    Prepared(P),
    AlreadyCommitted(DeviceMmioApertureGrant),
    /// Trusted exact reconciliation proved that this operation reached terminal abort and owns no
    /// aperture. The kernel may now consume its local Prepared journal.
    TerminalAborted,
}

#[derive(Clone, Copy)]
pub(crate) struct TransportPreparedMmioAperture {
    aperture: DeviceApertureId,
    lease: DeviceLeaseId,
    workspace: WorkspaceResourceIdentity,
    operation: DeviceGatewayOperationId,
    page_count: u32,
    writable: bool,
}

impl<T> DeviceGatewaySession<T> {
    #[cfg(test)]
    const fn quarantined_aperture(&self) -> Option<DeviceApertureId> {
        self.orphan_aperture
    }
}

/// Register-level adapter for the authenticated private Device extension. Lease activation and
/// MMIO share this exact session and its generation quarantine; no second wrapper may continue
/// issuing calls after a malformed committed response makes the winning effect unknowable.
impl<T: DeviceGatewayTransport> DeviceGatewaySession<T> {
    fn admit(&self) -> Result<(), KernelStatus> {
        if self.quarantined {
            Err(KernelStatus::ProviderDead)
        } else {
            Ok(())
        }
    }

    fn decode_grant(
        &mut self,
        words: [u64; 8],
        expected: TransportPreparedMmioAperture,
    ) -> Result<DeviceMmioApertureGrant, KernelStatus> {
        if words[7] >> 33 != 0 {
            self.quarantine(expected.aperture);
            return Err(KernelStatus::ProviderDead);
        }
        let Some(aperture) = DeviceApertureId::from_packed(words[1]) else {
            self.quarantine(expected.aperture);
            return Err(KernelStatus::ProviderDead);
        };
        let Some(lease) = DeviceLeaseId::from_packed(words[2]) else {
            self.quarantine(expected.aperture);
            return Err(KernelStatus::ProviderDead);
        };
        let Some(workspace) = WorkspaceResourceIdentity::from_packed(words[4]) else {
            self.quarantine(expected.aperture);
            return Err(KernelStatus::ProviderDead);
        };
        let Some(operation) = DeviceGatewayOperationId::new(words[5]) else {
            self.quarantine(expected.aperture);
            return Err(KernelStatus::ProviderDead);
        };
        let decoded = DeviceMmioApertureGrant::new(
            aperture,
            lease,
            words[3],
            workspace,
            operation,
            words[6],
            words[7] as u32,
            ((words[7] >> 32) & 1) != 0,
        );
        let Some(grant) = decoded else {
            self.quarantine(expected.aperture);
            return Err(KernelStatus::ProviderDead);
        };
        if grant.aperture() != expected.aperture
            || grant.lease() != expected.lease
            || grant.workspace() != expected.workspace
            || grant.operation() != expected.operation
            || grant.page_count() != expected.page_count
            || grant.writable() != expected.writable
        {
            self.quarantine(expected.aperture);
            return Err(KernelStatus::ProviderDead);
        }
        Ok(grant)
    }

    /// Decode the status envelope before interpreting an operation-specific success payload.
    /// Known failures are valid only with a zero payload and imply no effect. Unknown statuses,
    /// nonzero failure payloads and `TerminalAborted` outside exact prepare reconciliation leave
    /// the winner unknowable, so the whole transport generation is quarantined.
    fn admit_response_status(
        &mut self,
        words: [u64; 8],
        aperture: Option<DeviceApertureId>,
        terminal_abort_allowed: bool,
    ) -> Result<DeviceGatewayStatus, KernelStatus> {
        let Some(status) = DeviceGatewayStatus::from_raw(words[0]) else {
            self.quarantine_response(aperture);
            return Err(KernelStatus::ProviderDead);
        };
        match status {
            DeviceGatewayStatus::Success => Ok(status),
            DeviceGatewayStatus::TerminalAborted
                if terminal_abort_allowed && words[1..] == [0; 7] =>
            {
                Ok(status)
            }
            DeviceGatewayStatus::TerminalAborted => {
                self.quarantine_response(aperture);
                Err(KernelStatus::ProviderDead)
            }
            _ if words[1..] == [0; 7] => Err(map_status(words[0])),
            _ => {
                self.quarantine_response(aperture);
                Err(KernelStatus::ProviderDead)
            }
        }
    }

    fn quarantine_response(&mut self, aperture: Option<DeviceApertureId>) {
        self.quarantined = true;
        if self.orphan_aperture.is_none() {
            self.orphan_aperture = aperture;
        }
    }
}

impl<T: DeviceGatewayTransport> DeviceMmioApertureGateway for DeviceGatewaySession<T> {
    type Prepared = TransportPreparedMmioAperture;

    fn prepare(
        &mut self,
        lease: DeviceLeaseId,
        workspace: WorkspaceResourceIdentity,
        window_index: u16,
        window_offset: u64,
        length: u64,
        writable: bool,
        operation: DeviceGatewayOperationId,
    ) -> Result<PreparedApertureOutcome<Self::Prepared>, KernelStatus> {
        self.admit()?;
        if length == 0 || length % shared::device_gateway::DEVICE_PAGE_BYTES != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let page_count = u32::try_from(length / shared::device_gateway::DEVICE_PAGE_BYTES)
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        let words = self.transport.call(
            DeviceGatewayFunction::PrepareMmio,
            [
                lease.packed(),
                window_index as u64,
                window_offset,
                length,
                writable as u64,
                operation.raw(),
            ],
        );
        let status = self.admit_response_status(words, None, true)?;
        if status == DeviceGatewayStatus::TerminalAborted {
            return Ok(PreparedApertureOutcome::TerminalAborted);
        }
        let Some(aperture) = DeviceApertureId::from_packed(words[1]) else {
            self.quarantined = true;
            return Err(KernelStatus::ProviderDead);
        };
        let prepared = TransportPreparedMmioAperture {
            aperture,
            lease,
            workspace,
            operation,
            page_count,
            writable,
        };
        if words[2..] == [0; 6] {
            return Ok(PreparedApertureOutcome::Prepared(prepared));
        }
        self.decode_grant(words, prepared)
            .map(PreparedApertureOutcome::AlreadyCommitted)
    }

    fn commit(
        &mut self,
        prepared: Self::Prepared,
    ) -> Result<DeviceMmioApertureGrant, KernelStatus> {
        self.admit()?;
        let words = self.transport.call(
            DeviceGatewayFunction::CommitMmio,
            [
                prepared.aperture.packed(),
                prepared.operation.raw(),
                0,
                0,
                0,
                0,
            ],
        );
        self.admit_response_status(words, Some(prepared.aperture), false)?;
        self.decode_grant(words, prepared)
    }

    fn abort(&mut self, prepared: Self::Prepared) -> Result<(), KernelStatus> {
        self.admit()?;
        let words = self.transport.call(
            DeviceGatewayFunction::AbortMmio,
            [
                prepared.aperture.packed(),
                prepared.operation.raw(),
                0,
                0,
                0,
                0,
            ],
        );
        self.admit_response_status(words, Some(prepared.aperture), false)?;
        if words == [0; 8] {
            Ok(())
        } else {
            self.quarantine(prepared.aperture);
            Err(KernelStatus::ProviderDead)
        }
    }

    fn quarantine(&mut self, aperture: DeviceApertureId) {
        self.quarantined = true;
        if self.orphan_aperture.is_none() {
            self.orphan_aperture = Some(aperture);
        }
    }

    fn unmap(
        &mut self,
        aperture: DeviceApertureId,
        operation: DeviceGatewayOperationId,
    ) -> Result<DeviceMmioUnmapReceipt, KernelStatus> {
        self.admit()?;
        let words = self.transport.call(
            DeviceGatewayFunction::UnmapMmio,
            [aperture.packed(), operation.raw(), 0, 0, 0, 0],
        );
        self.admit_response_status(words, Some(aperture), false)?;
        if words[6] != 0 || words[7] != 0 {
            self.quarantine(aperture);
            return Err(KernelStatus::ProviderDead);
        }
        let decoded_aperture = DeviceApertureId::from_packed(words[1]);
        let lease = DeviceLeaseId::from_packed(words[2]);
        let mapping_operation = DeviceGatewayOperationId::new(words[4]);
        let unmap_operation = DeviceGatewayOperationId::new(words[5]);
        let receipt = match (decoded_aperture, lease, mapping_operation, unmap_operation) {
            (Some(decoded_aperture), Some(lease), Some(mapping), Some(unmap)) => {
                DeviceMmioUnmapReceipt::new(decoded_aperture, lease, words[3], mapping, unmap)
            }
            _ => None,
        };
        let Some(receipt) = receipt else {
            self.quarantine(aperture);
            return Err(KernelStatus::ProviderDead);
        };
        if receipt.aperture() != aperture || receipt.unmap_operation() != operation {
            self.quarantine(aperture);
            return Err(KernelStatus::ProviderDead);
        }
        Ok(receipt)
    }

    fn release(&mut self, receipt: DeviceMmioUnmapReceipt) -> Result<(), KernelStatus> {
        self.admit()?;
        let words = self.transport.call(
            DeviceGatewayFunction::ReleaseMmio,
            [
                receipt.aperture().packed(),
                receipt.lease().packed(),
                receipt.lease_epoch(),
                receipt.mapping_operation().raw(),
                receipt.unmap_operation().raw(),
                0,
            ],
        );
        self.admit_response_status(words, Some(receipt.aperture()), false)?;
        if words == [0; 8] {
            Ok(())
        } else {
            self.quarantine(receipt.aperture());
            Err(KernelStatus::ProviderDead)
        }
    }
}

/// Trusted hardware-stop seam. `begin` closes new HS resource creation for the exact lease;
/// `stop_and_release` may succeed only after platform quiesce/reset and must retain an
/// exact-idempotent Released tombstone so a lost response can be retried with the same request.
pub(crate) trait DeviceRevokeGateway {
    fn begin(&mut self, request: DeviceRevokeRequest) -> Result<(), KernelStatus>;
    fn quiesce(
        &mut self,
        request: DeviceRevokeRequest,
    ) -> Result<PhysicalDeviceQuiescedGrant, KernelStatus>;
    fn commit_quiesced(&mut self, request: DeviceRevokeRequest);
    fn stop_and_release(
        &mut self,
        request: DeviceRevokeRequest,
    ) -> Result<PhysicalDeviceReleasedGrant, KernelStatus>;
    fn commit_finished(&mut self, request: DeviceRevokeRequest);
    fn quarantine(&mut self, request: DeviceRevokeRequest);
}

/// Publish Terminal and persist the per-Device operation before the first HS effect, then close
/// new HS mappings. Any uncertain result leaves Closing/Revoking and this exact operation as the
/// only recovery owner.
pub(crate) fn begin_device_revoke<
    G: DeviceRevokeGateway,
    const DEVICES: usize,
    const ATTACHMENTS: usize,
    const THREADS: usize,
    const SOURCES: usize,
    const REGISTRATIONS: usize,
>(
    gateway: &mut G,
    devices: &mut DeviceAuthority<DEVICES, ATTACHMENTS>,
    waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    operations: &mut DeviceGatewayOperationAuthority,
    device: ObjectRef,
    driver: ObjectRef,
    exit: crate::lifecycle::ExitOperationId,
) -> Result<(DeviceRevokeRequest, crate::wait::WakeBatch<THREADS>), KernelStatus> {
    let existing = devices.preflight_device_revoke_start(device, driver, exit)?;
    let _ = devices.preflight_interrupt_shutdown(waits, device)?;
    let operation = match existing {
        Some(request) => request.operation,
        None => operations.mint()?,
    };
    let wakes = devices.begin_interrupt_shutdown(waits, device)?;
    let request = match existing {
        Some(request) => request,
        None => devices.commit_device_revoke_start(device, driver, exit, operation),
    };
    gateway.begin(request)?;
    Ok((request, wakes))
}

/// Terminal half after all MMIO/DMA/interrupt/queue owners have closed. HS first proves reset and
/// durable release; only the exact returned grant may move the local Device to Revoked.
pub(crate) fn finish_device_revoke<
    G: DeviceRevokeGateway,
    const DEVICES: usize,
    const ATTACHMENTS: usize,
    const THREADS: usize,
    const SOURCES: usize,
    const REGISTRATIONS: usize,
>(
    gateway: &mut G,
    devices: &mut DeviceAuthority<DEVICES, ATTACHMENTS>,
    waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    device: ObjectRef,
    driver: ObjectRef,
    exit: crate::lifecycle::ExitOperationId,
) -> Result<(), KernelStatus> {
    let request = devices.preflight_device_stop(device, driver, exit)?;
    let source = devices.preflight_interrupt_source_destroy(waits, device)?;
    let grant = gateway.stop_and_release(request)?;
    let Some(receipt) =
        DeviceReleasedReceipt::from_hivebase_grant(grant, request.device, request.operation)
    else {
        gateway.quarantine(request);
        return Err(KernelStatus::ProviderDead);
    };
    if grant.physical_device() != request.physical_device
        || grant.lease() != request.lease
        || grant.lease_epoch() != request.lease_epoch
        || grant.resource_revision() != request.resource_revision
    {
        gateway.quarantine(request);
        return Err(KernelStatus::ProviderDead);
    }
    devices.commit_interrupt_source_destroy(waits, device, source);
    devices
        .record_device_released(device, receipt)
        .expect("released grant and same-gate source preflight must publish Device Revoked");
    gateway.commit_finished(request);
    Ok(())
}

/// HS device-domain mapping authority. The implementation is an authenticated private gateway;
/// VU bytes can neither select a device address nor manufacture any outcome below.
pub(crate) trait DmaDeviceBindingGateway {
    type Prepared: Copy;

    #[allow(clippy::too_many_arguments)]
    fn prepare(
        &mut self,
        lease: DeviceLeaseId,
        workspace: WorkspaceResourceIdentity,
        backing: DmaBackingPinId,
        backing_offset: u64,
        length: u64,
        direction: DmaDirection,
        binding_key: u64,
        operation: DeviceGatewayOperationId,
    ) -> Result<PreparedDmaDeviceBindingOutcome<Self::Prepared>, KernelStatus>;
    fn commit(&mut self, prepared: Self::Prepared) -> Result<DmaDeviceBindingGrant, KernelStatus>;
    fn abort(&mut self, prepared: Self::Prepared) -> Result<(), KernelStatus>;
    fn quarantine(&mut self, binding: DmaDeviceBindingId);
    fn unmap(
        &mut self,
        binding: DmaDeviceBindingId,
        operation: DeviceGatewayOperationId,
    ) -> Result<DmaDeviceUnmapReceipt, KernelStatus>;
    fn release(&mut self, receipt: DmaDeviceUnmapReceipt) -> Result<(), KernelStatus>;
}

pub(crate) enum PreparedDmaDeviceBindingOutcome<P> {
    Prepared(P),
    AlreadyCommitted(DmaDeviceBindingGrant),
    /// Exact HS reconciliation proved that no binding remains. Only this result permits local
    /// terminal abort after a mapping operation crossed the gateway.
    TerminalAborted,
}

struct PreparedDeviceDmaMap {
    attachment: DeviceAttachmentId,
    pin_use: PreparedDmaPinUse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DeviceDmaMapOutcome {
    pub attachment: DeviceAttachmentId,
    pub binding: DmaDeviceBindingId,
    pub device_address: DmaDeviceAddress,
}

fn abort_terminal_device_dma_map<
    const PINS: usize,
    const DEVICES: usize,
    const ATTACHMENTS: usize,
>(
    pins: &mut DmaPinAuthority<PINS>,
    devices: &mut DeviceAuthority<DEVICES, ATTACHMENTS>,
    prepared: PreparedDeviceDmaMap,
    operation: DeviceGatewayOperationId,
) {
    devices
        .preflight_prepared_dma_terminal(prepared.attachment, operation)
        .expect("exact terminal HS abort must match the DMA attachment journal");
    pins.preflight_device_use_abort(&prepared.pin_use)
        .expect("exact terminal HS abort must match the paired prepared pin-use");
    devices
        .abort_prepared_dma_terminal(prepared.attachment, operation)
        .expect("exact terminal HS abort must match the DMA attachment journal");
    pins.commit_device_use_abort(prepared.pin_use);
}

/// Pin-use/Device attachment/HS binding 的唯一 map composite. The exact operation is persisted
/// before the first HS call. Transport uncertainty or a malformed committed grant retains both
/// local journals; only a typed terminal abort may release them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn map_device_dma<
    G: DmaDeviceBindingGateway,
    const PINS: usize,
    const DEVICES: usize,
    const ATTACHMENTS: usize,
>(
    gateway: &mut G,
    pins: &mut DmaPinAuthority<PINS>,
    devices: &mut DeviceAuthority<DEVICES, ATTACHMENTS>,
    operations: &mut DeviceGatewayOperationAuthority,
    caller: crate::lifecycle::SealedCaller,
    device: ObjectRef,
    request: DeviceDmaRequest,
) -> Result<DeviceDmaMapOutcome, KernelStatus> {
    let pin_use = match pins.prepare_device_use(device, request)? {
        PrepareDmaPinUseOutcome::Prepared(prepared) => prepared,
        PrepareDmaPinUseOutcome::AlreadyCommitted {
            attachment,
            backing,
        } => {
            let binding = devices.binding(device)?;
            if caller.process != binding.driver
                || caller.workspace.workspace != binding.workspace
                || !request
                    .pin
                    .matches_device_custody(binding.driver, binding.workspace)
            {
                return Err(KernelStatus::OperationDenied);
            }
            let found = devices.live_dma_attachment(attachment)?;
            let object_offset = request
                .pin
                .object_offset()
                .checked_add(request.buffer_offset)
                .ok_or(KernelStatus::InvalidDescriptor)?;
            if found.device != device
                || found.lease_epoch != binding.lease_epoch
                || found.pin != request.pin.pin()
                || found.binding_key != request.binding_key
                || found.object != request.pin.object()
                || found.security_scope != request.pin.security_scope()
                || found.object_offset != object_offset
                || found.length != request.length
                || found.direction != request.direction
                || found.kind != request.pin.kind()
                || found.backing != backing
                || found.dma_binding.is_none()
                || found.device_address.is_none()
                || found.mapping_operation.is_none()
                || found.quiesce_sequence.is_some()
                || found.unmap_operation.is_some()
            {
                return Err(KernelStatus::StalePermit);
            }
            return Ok(DeviceDmaMapOutcome {
                attachment,
                binding: found
                    .dma_binding
                    .expect("revalidated live DMA attachment has a binding"),
                device_address: found
                    .device_address
                    .expect("revalidated live DMA attachment has a device address"),
            });
        }
    };
    let (attachment, saved_operation) = match devices.prepare_dma(device, caller, &pin_use) {
        Ok(value) => value,
        Err(error) => {
            if pin_use.is_fresh() {
                pins.abort_device_use(pin_use)
                    .expect("fresh pin-use must remain abortable when Device preflight fails");
            }
            return Err(error);
        }
    };
    let prepared = PreparedDeviceDmaMap {
        attachment,
        pin_use,
    };
    let operation = match saved_operation {
        Some(operation) => operation,
        None => match operations.mint() {
            Ok(operation) => {
                if let Err(error) = devices.bind_prepared_dma_operation(attachment, operation) {
                    devices
                        .abort_attachment(attachment)
                        .expect("fresh DMA attachment remains abortable before gateway use");
                    pins.abort_device_use(prepared.pin_use)
                        .expect("fresh DMA pin-use remains abortable before gateway use");
                    return Err(error);
                }
                operation
            }
            Err(error) => {
                devices
                    .abort_attachment(attachment)
                    .expect("fresh DMA attachment remains abortable before operation mint");
                pins.abort_device_use(prepared.pin_use)
                    .expect("fresh DMA pin-use remains abortable before operation mint");
                return Err(error);
            }
        },
    };
    let binding = devices.binding(device)?;
    let dma = devices.prepared_dma_attachment(attachment)?;
    let outcome = gateway.prepare(
        binding.lease,
        binding.hivebase_workspace,
        dma.backing,
        dma.backing_offset,
        dma.length,
        dma.direction,
        request.binding_key,
        operation,
    )?;
    let grant = match outcome {
        PreparedDmaDeviceBindingOutcome::TerminalAborted => {
            abort_terminal_device_dma_map(pins, devices, prepared, operation);
            return Err(KernelStatus::StalePermit);
        }
        PreparedDmaDeviceBindingOutcome::AlreadyCommitted(grant) => grant,
        PreparedDmaDeviceBindingOutcome::Prepared(hs_prepared) => {
            match gateway.commit(hs_prepared) {
                Ok(grant) => grant,
                Err(error) => {
                    if gateway.abort(hs_prepared).is_ok() {
                        abort_terminal_device_dma_map(pins, devices, prepared, operation);
                        return Err(error);
                    }
                    return Err(KernelStatus::ProviderDead);
                }
            }
        }
    };
    if grant.mapping_operation() != operation
        || devices.bind_prepared_dma_grant(attachment, grant).is_err()
    {
        gateway.quarantine(grant.binding());
        return Err(KernelStatus::ProviderDead);
    }
    devices
        .commit_attachment(
            attachment,
            DeviceAttachmentCommitReceipt::from_trusted_composite(
                attachment,
                device,
                binding.lease,
                binding.lease_epoch,
            ),
        )
        .expect("exact bound DMA attachment commit is infallible in the same gate");
    pins.commit_device_use(prepared.pin_use, attachment);
    Ok(DeviceDmaMapOutcome {
        attachment,
        binding: grant.binding(),
        device_address: grant.device_address(),
    })
}

/// Typed quiesce → persist exact unmap operation → HS unmap/release → same-gate local detach.
/// Any gateway failure keeps the Device attachment, quiesce sequence, operation and pin-use live,
/// so retry cannot mint a second unmap identity or make the backing unpinnable early.
pub(crate) fn unmap_device_dma<
    G: DmaDeviceBindingGateway,
    const PINS: usize,
    const DEVICES: usize,
    const ATTACHMENTS: usize,
>(
    gateway: &mut G,
    pins: &mut DmaPinAuthority<PINS>,
    devices: &mut DeviceAuthority<DEVICES, ATTACHMENTS>,
    operations: &mut DeviceGatewayOperationAuthority,
    attachment: DeviceAttachmentId,
    quiesce: DmaDeviceQuiesceReceipt,
) -> Result<(), KernelStatus> {
    let request = devices.prepare_dma_unmap(attachment, quiesce, operations)?;
    pins.preflight_device_use_detach(request.pin, request.attachment)?;
    let local_receipt = DeviceAttachmentDetachReceipt::from_trusted_dma_composite(
        request.attachment,
        request.device,
        request.lease,
        request.lease_epoch,
        request.binding,
        request.mapping_operation,
        request.unmap_operation,
    );
    devices.preflight_dma_detach(request, local_receipt)?;
    let receipt = gateway.unmap(request.binding, request.unmap_operation)?;
    if receipt.binding() != request.binding
        || receipt.lease() != request.lease
        || receipt.lease_epoch() != request.lease_epoch
        || receipt.backing() != request.backing
        || receipt.mapping_operation() != request.mapping_operation
        || receipt.unmap_operation() != request.unmap_operation
    {
        gateway.quarantine(request.binding);
        return Err(KernelStatus::ProviderDead);
    }
    gateway.release(receipt)?;
    devices.commit_dma_detach(request, local_receipt);
    pins.commit_device_use_detach(request.pin, request.attachment);
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DeviceMmioMapOutcome {
    pub attachment: DeviceAttachmentId,
    pub aperture: DeviceApertureId,
}

/// Device/AddressSpace/operation/HS aperture 的唯一 map composite。所有本地
/// capacity/identity 检查都在 HS prepare 前完成；operation 在首次gateway调用前
/// 固化进Prepared attachment。HS commit 后只剩 grant validation、不可失败 VS PTE
/// publish 与 Device attachment publish；不确定结果保留journal以便exact retry。
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn map_device_mmio<
    G: DeviceMmioApertureGateway,
    const PROCESSES: usize,
    const THREADS: usize,
    const START_PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    const BUFFERS: usize,
    const BUFFER_BYTES: usize,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
>(
    gateway: &mut G,
    lifecycle: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        START_PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
    operations: &mut DeviceGatewayOperationAuthority,
    driver: ObjectRef,
    device: ObjectRef,
    request: DeviceMmioRequest,
) -> Result<DeviceMmioMapOutcome, KernelStatus> {
    let caller = lifecycle.sealed_caller(driver)?;
    let binding = objects.devices().binding(device)?;
    let (attachment, saved_operation) = match objects
        .devices_mut()
        .prepare_mmio(device, caller, request)?
    {
        crate::device::PrepareDeviceMmioOutcome::Prepared {
            attachment,
            saved_operation,
        } => (attachment, saved_operation),
        crate::device::PrepareDeviceMmioOutcome::AlreadyLive(attachment) => {
            lifecycle.validate_live_device_mapping(
                request.address_space,
                request.layout_reservation,
                attachment.id,
                request.mapping,
                request.gva,
                request.length,
                request.writable,
            )?;
            return Ok(DeviceMmioMapOutcome {
                attachment: attachment.id,
                aperture: attachment.aperture.ok_or(KernelStatus::StalePermit)?,
            });
        }
        crate::device::PrepareDeviceMmioOutcome::TerminalReleased => {
            return Err(KernelStatus::StalePermit);
        }
    };
    let address_plan = match lifecycle.prepare_device_mapping(
        request.address_space,
        request.layout_reservation,
        attachment,
        request.mapping,
        request.gva,
        request.length,
        request.writable,
    ) {
        Ok(plan) => plan,
        Err(error) => {
            if saved_operation.is_none() {
                objects
                    .devices_mut()
                    .abort_attachment(attachment)
                    .expect("fresh Prepared attachment must be abortable");
            }
            return Err(error);
        }
    };
    let operation = match saved_operation {
        Some(operation) => operation,
        None => match operations.mint() {
            Ok(operation) => {
                if let Err(error) = objects
                    .devices_mut()
                    .bind_prepared_mmio_operation(attachment, operation)
                {
                    lifecycle.abort_prepared_device_mapping(address_plan);
                    objects
                        .devices_mut()
                        .abort_attachment(attachment)
                        .expect("fresh MMIO attachment must remain abortable before gateway use");
                    return Err(error);
                }
                operation
            }
            Err(error) => {
                lifecycle.abort_prepared_device_mapping(address_plan);
                objects
                    .devices_mut()
                    .abort_attachment(attachment)
                    .expect("fresh MMIO attachment must remain abortable before gateway use");
                return Err(error);
            }
        },
    };
    let prepared = match gateway.prepare(
        binding.lease,
        binding.hivebase_workspace,
        request.window_index,
        request.window_offset,
        request.length,
        request.writable,
        operation,
    ) {
        Ok(outcome) => outcome,
        Err(error) => {
            // Once an operation crossed the gateway boundary, a transport error cannot prove that
            // HS retained no state. Drop only the reconstructible VS reservation; the exact Device
            // attachment journal remains the retry owner for this operation.
            lifecycle.abort_prepared_device_mapping(address_plan);
            return Err(error);
        }
    };
    let grant = match prepared {
        PreparedApertureOutcome::TerminalAborted => {
            lifecycle.abort_prepared_device_mapping(address_plan);
            objects
                .devices_mut()
                .abort_prepared_mmio_terminal(attachment, operation)
                .expect("exact terminal reconciliation must match the MMIO journal");
            return Err(KernelStatus::StalePermit);
        }
        PreparedApertureOutcome::AlreadyCommitted(grant) => grant,
        PreparedApertureOutcome::Prepared(prepared) => match gateway.commit(prepared) {
            Ok(grant) => grant,
            Err(error) => {
                let rollback_succeeded = gateway.abort(prepared).is_ok();
                lifecycle.abort_prepared_device_mapping(address_plan);
                if rollback_succeeded {
                    objects
                        .devices_mut()
                        .abort_prepared_mmio_terminal(attachment, operation)
                        .expect("terminal HS abort makes the MMIO journal locally abortable");
                }
                return if rollback_succeeded {
                    Err(error)
                } else {
                    Err(KernelStatus::ProviderDead)
                };
            }
        },
    };

    // HS success is not sufficient: the returned grant must bind the exact local
    // Device lease/workspace/request; its guest-physical page must not alias the VS page-table pool.
    let resolved = lifecycle.resolve_committed_device_aperture(&address_plan, grant.gpa_base());
    let bound = objects
        .devices_mut()
        .bind_prepared_mmio_aperture(attachment, grant);
    if resolved.is_err() || bound.is_err() || grant.operation() != operation {
        gateway.quarantine(grant.aperture());
        lifecycle.abort_prepared_device_mapping(address_plan);
        // A malformed committed grant is an HS orphan, not a local zero-effect failure. Retain the
        // unpublished attachment and operation so reconciliation has an exact owner.
        return Err(KernelStatus::ProviderDead);
    }
    lifecycle.commit_prepared_device_mapping(
        address_plan,
        resolved.expect("checked committed aperture must resolve"),
    );
    objects
        .devices_mut()
        .commit_attachment(
            attachment,
            DeviceAttachmentCommitReceipt::from_trusted_composite(
                attachment,
                device,
                binding.lease,
                binding.lease_epoch,
            ),
        )
        .expect("exact bound MMIO attachment commit is infallible in the same gate");
    Ok(DeviceMmioMapOutcome {
        attachment,
        aperture: grant.aperture(),
    })
}

/// revoke 的固定逆序 composite：固化exact unmap operation → VS clear+sfence →
/// HS unmap+hfence receipt →
/// HS terminal release → 删除 AddressSpace record → 删除 Device attachment。
/// HS 失败时 AddressSpace 保持 VsDetached，Device attachment保持同op，重试不取新号。
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn unmap_device_mmio<
    G: DeviceMmioApertureGateway,
    const PROCESSES: usize,
    const THREADS: usize,
    const START_PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    const BUFFERS: usize,
    const BUFFER_BYTES: usize,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
>(
    gateway: &mut G,
    lifecycle: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        START_PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
    operations: &mut DeviceGatewayOperationAuthority,
    attachment: DeviceAttachmentId,
) -> Result<(), KernelStatus> {
    let mmio = objects.devices().live_mmio_attachment(attachment)?;
    let binding = objects.devices().binding(mmio.device)?;
    let aperture = mmio.aperture.ok_or(KernelStatus::StalePermit)?;
    let mapping_operation = mmio.mapping_operation.ok_or(KernelStatus::StalePermit)?;
    let detach_plan = lifecycle.prepare_device_mapping_detach(
        mmio.address_space,
        mmio.layout_reservation,
        attachment,
        mmio.mapping,
    )?;
    let unmap_operation = objects
        .devices_mut()
        .prepare_mmio_unmap_operation(attachment, operations)?;
    let detached = lifecycle.commit_device_mapping_detach(detach_plan);
    let receipt = gateway.unmap(aperture, unmap_operation)?;
    if receipt.aperture() != aperture
        || receipt.lease() != binding.lease
        || receipt.lease_epoch() != binding.lease_epoch
        || receipt.mapping_operation() != mapping_operation
        || receipt.unmap_operation() != unmap_operation
    {
        gateway.quarantine(aperture);
        return Err(KernelStatus::ProviderDead);
    }
    gateway.release(receipt)?;
    objects
        .devices_mut()
        .detach_attachment(
            attachment,
            DeviceAttachmentDetachReceipt::from_trusted_mmio_composite(
                attachment,
                mmio.device,
                receipt,
            ),
        )
        .expect("exact HS receipt makes Device detach infallible in the same gate");
    lifecycle.finish_device_mapping_detach(detached);
    Ok(())
}

#[derive(Clone, Copy)]
struct GrantHeader {
    lease: DeviceLeaseId,
    lease_epoch: u64,
    resource_revision: u64,
    physical_device: PhysicalDeviceId,
    workspace: WorkspaceResourceIdentity,
    class: DeviceClass,
    isolation: DmaIsolation,
    interface_revision: u32,
}

fn decode_header(words: [u64; 8]) -> Result<GrantHeader, KernelStatus> {
    require_success(words[0])?;
    if words[2] == 0
        || words[3] == 0
        || words[6] >> 32 != 0
        || words[7] == 0
        || words[7] > u32::MAX as u64
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(GrantHeader {
        lease: DeviceLeaseId::from_packed(words[1]).ok_or(KernelStatus::InvalidHandle)?,
        lease_epoch: words[2],
        resource_revision: words[3],
        physical_device: PhysicalDeviceId::from_packed(words[4])
            .ok_or(KernelStatus::InvalidHandle)?,
        workspace: WorkspaceResourceIdentity::from_packed(words[5])
            .ok_or(KernelStatus::InvalidHandle)?,
        class: DeviceClass::from_raw(words[6] as u16).ok_or(KernelStatus::InvalidDescriptor)?,
        isolation: DmaIsolation::from_raw((words[6] >> 16) as u16)
            .ok_or(KernelStatus::InvalidDescriptor)?,
        interface_revision: words[7] as u32,
    })
}

fn require_success(raw: u64) -> Result<(), KernelStatus> {
    match DeviceGatewayStatus::from_raw(raw) {
        Some(DeviceGatewayStatus::Success) => Ok(()),
        Some(_) => Err(map_status(raw)),
        None => Err(KernelStatus::InvalidDescriptor),
    }
}

fn map_status(raw: u64) -> KernelStatus {
    match DeviceGatewayStatus::from_raw(raw) {
        Some(DeviceGatewayStatus::Success) => KernelStatus::Success,
        Some(DeviceGatewayStatus::InvalidRequest) => KernelStatus::InvalidDescriptor,
        Some(DeviceGatewayStatus::Stale) => KernelStatus::StalePermit,
        Some(DeviceGatewayStatus::Busy) => KernelStatus::OperationDenied,
        Some(DeviceGatewayStatus::Exhausted) => KernelStatus::ResourceExhausted,
        Some(DeviceGatewayStatus::WrongState) => KernelStatus::ProviderDead,
        Some(DeviceGatewayStatus::TerminalAborted) => KernelStatus::StalePermit,
        Some(DeviceGatewayStatus::ResetPending) => KernelStatus::ProviderDead,
        None => KernelStatus::InvalidDescriptor,
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ProductionDeviceGatewayTransport;

/// Move-only view of the one DMA transport page already mapped into the formal VS kernel.
///
/// The token contains no caller-selected address and cannot mint another mapping. It is created
/// only while arming the exact Frozen BootGeneration, then moves into that generation's Device
/// owner on the first successful post-MM Device StartCommit.
pub(crate) struct ProductionDmaControlPage {
    generation: crate::lifecycle::BootGenerationId,
}

impl ProductionDmaControlPage {
    pub(crate) const fn for_generation(generation: crate::lifecycle::BootGenerationId) -> Self {
        Self { generation }
    }

    pub(crate) const fn generation(&self) -> crate::lifecycle::BootGenerationId {
        self.generation
    }
}

#[cfg(target_arch = "riscv64")]
impl DmaControlPageAccess for ProductionDmaControlPage {
    fn write_page(&mut self, page: &[u8; DMA_CONTROL_PAGE_BYTES]) -> Result<(), KernelStatus> {
        const WORD_BYTES: usize = core::mem::size_of::<u64>();
        const WORDS: usize = DMA_CONTROL_PAGE_BYTES / WORD_BYTES;
        let base = shared::boot_private_handoff::BOOT_PRIVATE_DMA_CONTROL_VIRTUAL_BASE as *mut u64;
        for index in 0..WORDS {
            let offset = index * WORD_BYTES;
            let word = u64::from_le_bytes(
                page[offset..offset + WORD_BYTES]
                    .try_into()
                    .expect("fixed DMA page chunk is one word"),
            );
            // SAFETY: formal bootstrap maps exactly this kernel-only third control page RW+NX;
            // the move-only generation token serializes every access through one owner.
            unsafe { base.add(index).write_volatile(word) };
        }
        Ok(())
    }

    fn read_page(&mut self, page: &mut [u8; DMA_CONTROL_PAGE_BYTES]) -> Result<(), KernelStatus> {
        const WORD_BYTES: usize = core::mem::size_of::<u64>();
        const WORDS: usize = DMA_CONTROL_PAGE_BYTES / WORD_BYTES;
        let base =
            shared::boot_private_handoff::BOOT_PRIVATE_DMA_CONTROL_VIRTUAL_BASE as *const u64;
        for index in 0..WORDS {
            // SAFETY: same exact mapping and exclusive token contract as `write_page`.
            let word = unsafe { base.add(index).read_volatile() };
            let offset = index * WORD_BYTES;
            page[offset..offset + WORD_BYTES].copy_from_slice(&word.to_le_bytes());
        }
        Ok(())
    }

    fn scrub_page(&mut self) -> Result<(), KernelStatus> {
        const WORDS: usize = DMA_CONTROL_PAGE_BYTES / core::mem::size_of::<u64>();
        let base = shared::boot_private_handoff::BOOT_PRIVATE_DMA_CONTROL_VIRTUAL_BASE as *mut u64;
        for index in 0..WORDS {
            // SAFETY: same exact mapping and exclusive token contract as `write_page`.
            unsafe { base.add(index).write_volatile(0) };
        }
        fence(Ordering::Release);
        Ok(())
    }
}

#[cfg(not(target_arch = "riscv64"))]
impl DmaControlPageAccess for ProductionDmaControlPage {
    fn write_page(&mut self, _page: &[u8; DMA_CONTROL_PAGE_BYTES]) -> Result<(), KernelStatus> {
        Err(KernelStatus::ProviderDead)
    }

    fn read_page(&mut self, _page: &mut [u8; DMA_CONTROL_PAGE_BYTES]) -> Result<(), KernelStatus> {
        Err(KernelStatus::ProviderDead)
    }

    fn scrub_page(&mut self) -> Result<(), KernelStatus> {
        Err(KernelStatus::ProviderDead)
    }
}

#[cfg(target_arch = "riscv64")]
impl DeviceGatewayTransport for ProductionDeviceGatewayTransport {
    fn call(&mut self, function: DeviceGatewayFunction, args: [u64; 6]) -> [u64; 8] {
        let mut a0 = args[0] as usize;
        let mut a1 = args[1] as usize;
        let mut a2 = args[2] as usize;
        let mut a3 = args[3] as usize;
        let mut a4 = args[4] as usize;
        let mut a5 = args[5] as usize;
        let mut a6 = function as usize;
        let mut a7 = DEVICE_GATEWAY_EXTENSION as usize;
        // SAFETY：这是 kernel-only VS ecall；formal HiveBase 以 scause=10、当前hgatp、
        // record-embedded workspace/root/decision-hart认证来源。所有寄存器均为inlateout。
        unsafe {
            core::arch::asm!(
                "ecall",
                inlateout("a0") a0,
                inlateout("a1") a1,
                inlateout("a2") a2,
                inlateout("a3") a3,
                inlateout("a4") a4,
                inlateout("a5") a5,
                inlateout("a6") a6,
                inlateout("a7") a7,
                options(nostack)
            );
        }
        [
            a0 as u64, a1 as u64, a2 as u64, a3 as u64, a4 as u64, a5 as u64, a6 as u64, a7 as u64,
        ]
    }
}

#[cfg(not(target_arch = "riscv64"))]
impl DeviceGatewayTransport for ProductionDeviceGatewayTransport {
    fn call(&mut self, _function: DeviceGatewayFunction, _args: [u64; 6]) -> [u64; 8] {
        let mut out = [0; 8];
        out[0] = DeviceGatewayStatus::WrongState as u64;
        out
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::capability::HandleTable;
    use crate::device::{BootDeviceReservationSpec, DeviceMappingId};
    use crate::lifecycle::{
        self, AddressSpaceId, BootGenerationId, ExitOperationId, LifecycleEpoch, NoopPublication,
        RootRoleId, WorkspaceId,
    };
    use security::{Deadline, GrantBounds, GrantCeiling, RevocationStamp, Rights};
    use shared::memory_security::MemorySecurityClass;
    use std::{cell::RefCell, rc::Rc};

    struct NoDmaControlPage;

    impl DmaControlPageAccess for NoDmaControlPage {
        fn write_page(&mut self, _page: &[u8; DMA_CONTROL_PAGE_BYTES]) -> Result<(), KernelStatus> {
            Err(KernelStatus::ProviderDead)
        }

        fn read_page(
            &mut self,
            _page: &mut [u8; DMA_CONTROL_PAGE_BYTES],
        ) -> Result<(), KernelStatus> {
            Err(KernelStatus::ProviderDead)
        }

        fn scrub_page(&mut self) -> Result<(), KernelStatus> {
            Err(KernelStatus::ProviderDead)
        }
    }

    struct SlotTestTransport;

    impl DeviceGatewayTransport for SlotTestTransport {
        fn call(&mut self, _function: DeviceGatewayFunction, _args: [u64; 6]) -> [u64; 8] {
            let mut words = [0; 8];
            words[0] = DeviceGatewayStatus::WrongState as u64;
            words
        }
    }

    #[test]
    fn device_generation_owner_slot_arms_then_commits_once() {
        let mut slot = DeviceGenerationOwnerSlot::vacant();
        let generation = BootGenerationId::new(1).unwrap();
        assert!(slot.is_vacant());
        assert!(!slot.is_bound());
        assert_eq!(slot.get_mut().err(), Some(KernelStatus::WrongState));
        slot.arm(
            generation,
            DeviceGatewayOperationAuthority::from_floor_for_test(20).unwrap(),
            DeviceGatewaySession::new(SlotTestTransport),
            NoDmaControlPage,
        )
        .unwrap();
        assert!(slot.is_armed());
        assert_eq!(slot.get_mut().err(), Some(KernelStatus::WrongState));
        assert_eq!(slot.commit_started().unwrap().generation, generation);
        assert!(slot.is_bound());
        assert_eq!(
            slot.arm(
                generation,
                DeviceGatewayOperationAuthority::from_floor_for_test(21).unwrap(),
                DeviceGatewaySession::new(SlotTestTransport),
                NoDmaControlPage,
            )
            .err(),
            Some(KernelStatus::AlreadyCompleted)
        );
        assert!(slot.get_mut().is_ok());
    }

    #[test]
    fn device_generation_owner_rejects_cross_generation_dma_before_effects() {
        let mut owner = DeviceGenerationOwner::new(
            BootGenerationId::new(1).unwrap(),
            DeviceGatewayOperationAuthority::from_floor_for_test(20).unwrap(),
            DeviceGatewaySession::new(SlotTestTransport),
            NoDmaControlPage,
        );
        let mut objects = ObjectAuthority::<1, 1, 1, 1>::new();
        let mut resident =
            ResidentPageAuthority::<1, 1>::new(crate::fault::ResidentCapabilityKey::for_test());
        let plan = MmDmaPinPlan::for_test(
            BootGenerationId::new(2).unwrap(),
            1,
            shared::kernel_abi::DmaWindowProfileKey::new(1).unwrap(),
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            crate::lifecycle::MemoryObjectId::new(0, 1).unwrap(),
            ObjectRef {
                kind: HandleType::Process,
                slot: 0,
                generation: 1,
            },
            WorkspaceId::new(1).unwrap(),
            crate::lifecycle::SecurityScopeId::new(1).unwrap(),
            MemorySecurityClass::Ordinary,
            0,
            crate::device::DEVICE_PAGE_SIZE,
            shared::device_gateway::PinnedDmaKind::DriverPrivateBounce,
            DmaDirection::Bidirectional,
        )
        .unwrap();

        assert_eq!(
            owner.publish_dma_window(&mut objects, &mut resident, plan, &[]),
            Err(KernelStatus::StalePermit)
        );
    }

    #[derive(Clone)]
    struct SharedDmaControlPage(Rc<RefCell<[u8; DMA_CONTROL_PAGE_BYTES]>>);

    impl DmaControlPageAccess for SharedDmaControlPage {
        fn write_page(&mut self, page: &[u8; DMA_CONTROL_PAGE_BYTES]) -> Result<(), KernelStatus> {
            *self.0.borrow_mut() = *page;
            Ok(())
        }

        fn read_page(
            &mut self,
            page: &mut [u8; DMA_CONTROL_PAGE_BYTES],
        ) -> Result<(), KernelStatus> {
            *page = *self.0.borrow();
            Ok(())
        }

        fn scrub_page(&mut self) -> Result<(), KernelStatus> {
            self.0.borrow_mut().fill(0);
            Ok(())
        }
    }

    struct InterruptWireTransport {
        pending: Option<DeviceInterruptClaimGrant>,
        completed: Option<DeviceInterruptClaimGrant>,
        revoke: Option<(DeviceLeaseId, DeviceGatewayOperationId)>,
        corrupt_read_once: bool,
        reject_complete_once: bool,
        corrupt_complete_once: bool,
        corrupt_stop_once: bool,
        reads: usize,
        completions: usize,
        stops: usize,
    }

    impl DeviceGatewayTransport for InterruptWireTransport {
        fn call(&mut self, function: DeviceGatewayFunction, args: [u64; 6]) -> [u64; 8] {
            match function {
                DeviceGatewayFunction::ReadInterruptClaim => {
                    self.reads += 1;
                    assert_eq!(args, [0; 6]);
                    let Some(claim) = self.pending else {
                        let mut words = [0; 8];
                        words[0] = DeviceGatewayStatus::Busy as u64;
                        return words;
                    };
                    let mut words = [
                        DeviceGatewayStatus::Success as u64,
                        claim.route().packed(),
                        claim.physical_device().packed(),
                        claim.lease().packed(),
                        claim.lease_epoch(),
                        claim.route_epoch(),
                        claim.claim_sequence(),
                        0,
                    ];
                    if core::mem::take(&mut self.corrupt_read_once) {
                        words[7] = 1;
                    }
                    words
                }
                DeviceGatewayFunction::CompleteInterruptClaim => {
                    self.completions += 1;
                    let claim = self.pending.or(self.completed).unwrap();
                    assert_eq!(
                        args,
                        [
                            claim.route().packed(),
                            claim.physical_device().packed(),
                            claim.lease().packed(),
                            claim.lease_epoch(),
                            claim.route_epoch(),
                            claim.claim_sequence(),
                        ]
                    );
                    if core::mem::take(&mut self.reject_complete_once) {
                        let mut words = [0; 8];
                        words[0] = DeviceGatewayStatus::Busy as u64;
                        return words;
                    }
                    if self.pending == Some(claim) {
                        self.pending = None;
                        self.completed = Some(claim);
                    }
                    let mut words = [0; 8];
                    if core::mem::take(&mut self.corrupt_complete_once) {
                        words[7] = 1;
                    }
                    words
                }
                DeviceGatewayFunction::BeginRevoke => {
                    assert_eq!(args[2..], [0; 4]);
                    let lease = DeviceLeaseId::from_packed(args[0]).unwrap();
                    let operation = DeviceGatewayOperationId::new(args[1]).unwrap();
                    match self.revoke {
                        None => self.revoke = Some((lease, operation)),
                        Some(found) => assert_eq!(found, (lease, operation)),
                    }
                    [
                        DeviceGatewayStatus::Success as u64,
                        lease.packed(),
                        operation.raw(),
                        0,
                        0,
                        0,
                        0,
                        0,
                    ]
                }
                DeviceGatewayFunction::StopAndReleaseDevice => {
                    self.stops += 1;
                    assert_eq!(args[5], 0);
                    assert_eq!(
                        self.revoke,
                        Some((
                            DeviceLeaseId::from_packed(args[1]).unwrap(),
                            DeviceGatewayOperationId::new(args[4]).unwrap(),
                        ))
                    );
                    let mut words = [
                        DeviceGatewayStatus::Success as u64,
                        args[0],
                        args[1],
                        args[2],
                        args[3],
                        args[4],
                        0,
                        0,
                    ];
                    if core::mem::take(&mut self.corrupt_stop_once) {
                        words[7] = 1;
                    }
                    words
                }
                _ => {
                    let mut words = [0; 8];
                    words[0] = DeviceGatewayStatus::WrongState as u64;
                    words
                }
            }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum WireBackingState {
        Fresh,
        Prepared,
        Live,
        Aborted,
    }

    struct DmaWireTransport {
        page: Rc<RefCell<[u8; DMA_CONTROL_PAGE_BYTES]>>,
        calls: usize,
        corrupt_prepare_once: bool,
        backing_state: WireBackingState,
        backing: DmaBackingPinId,
        binding: DmaDeviceBindingId,
        lease: DeviceLeaseId,
        lease_epoch: u64,
        device_address: DmaDeviceAddress,
        binding_request: Option<TransportDmaBindingRequest>,
        live_binding: bool,
        fail_binding_commit_once: bool,
        fail_binding_abort_once: bool,
        backing_closure: Option<[u64; 6]>,
        fail_release_once: bool,
        unpin_calls: usize,
        release_calls: usize,
        backing_digest: [u8; 32],
    }

    impl DeviceGatewayTransport for DmaWireTransport {
        fn call(&mut self, function: DeviceGatewayFunction, args: [u64; 6]) -> [u64; 8] {
            self.calls += 1;
            match function {
                DeviceGatewayFunction::PrepareDmaBacking => {
                    assert_eq!(args, [0; 6]);
                    let request = DmaBackingControlBlock::decode_page(&self.page.borrow()).unwrap();
                    self.backing_digest = request.page_set_digest();
                    let (status, response) = match self.backing_state {
                        WireBackingState::Fresh | WireBackingState::Prepared => {
                            self.backing_state = WireBackingState::Prepared;
                            (
                                DeviceGatewayStatus::Success,
                                request.prepared_response(self.backing).unwrap(),
                            )
                        }
                        WireBackingState::Live => (
                            DeviceGatewayStatus::Success,
                            request.committed_response(self.backing).unwrap(),
                        ),
                        WireBackingState::Aborted => (
                            DeviceGatewayStatus::TerminalAborted,
                            request.terminal_aborted_response(self.backing).unwrap(),
                        ),
                    };
                    response.encode_page(&mut self.page.borrow_mut());
                    if core::mem::take(&mut self.corrupt_prepare_once) {
                        self.page.borrow_mut()[DMA_CONTROL_PAGE_BYTES - 1] = 1;
                    }
                    let mut words = [0; 8];
                    words[0] = status as u64;
                    words
                }
                DeviceGatewayFunction::CommitDmaBacking => {
                    assert_eq!(args[0], self.backing.packed());
                    let request = DmaBackingControlBlock::decode_page(&self.page.borrow()).unwrap();
                    assert_eq!(request.phase(), DmaBackingControlPhase::Prepared);
                    self.backing_state = WireBackingState::Live;
                    request
                        .committed_response(self.backing)
                        .unwrap()
                        .encode_page(&mut self.page.borrow_mut());
                    [0; 8]
                }
                DeviceGatewayFunction::AbortDmaBacking => {
                    let request = DmaBackingControlBlock::decode_page(&self.page.borrow()).unwrap();
                    self.backing_state = WireBackingState::Aborted;
                    request
                        .terminal_aborted_response(self.backing)
                        .unwrap()
                        .encode_page(&mut self.page.borrow_mut());
                    [0; 8]
                }
                DeviceGatewayFunction::PrepareDmaBinding => {
                    let request = TransportDmaBindingRequest {
                        lease: DeviceLeaseId::from_packed(args[0]).unwrap(),
                        workspace: WorkspaceResourceIdentity::new(2, 1).unwrap(),
                        backing: DmaBackingPinId::from_packed(args[1]).unwrap(),
                        backing_offset: args[2],
                        length: args[3],
                        direction: DmaDirection::from_raw(args[4] as u8).unwrap(),
                        binding_key: 0,
                        operation: DeviceGatewayOperationId::new(args[5]).unwrap(),
                    };
                    self.binding_request = Some(request);
                    if self.live_binding {
                        self.binding_words(request)
                    } else {
                        [
                            DeviceGatewayStatus::Success as u64,
                            self.binding.packed(),
                            0,
                            0,
                            0,
                            0,
                            0,
                            0,
                        ]
                    }
                }
                DeviceGatewayFunction::CommitDmaBinding => {
                    let request = self.binding_request.unwrap();
                    assert_eq!(
                        args,
                        [self.binding.packed(), request.operation.raw(), 0, 0, 0, 0]
                    );
                    if core::mem::take(&mut self.fail_binding_commit_once) {
                        let mut words = [0; 8];
                        words[0] = DeviceGatewayStatus::WrongState as u64;
                        words
                    } else {
                        self.live_binding = true;
                        self.binding_words(request)
                    }
                }
                DeviceGatewayFunction::AbortDmaBinding => {
                    if core::mem::take(&mut self.fail_binding_abort_once) {
                        let mut words = [0; 8];
                        words[0] = DeviceGatewayStatus::WrongState as u64;
                        words
                    } else {
                        self.live_binding = false;
                        [0; 8]
                    }
                }
                DeviceGatewayFunction::UnmapDmaBinding => {
                    let request = self.binding_request.unwrap();
                    let unmap = DeviceGatewayOperationId::new(args[1]).unwrap();
                    [
                        DeviceGatewayStatus::Success as u64,
                        self.binding.packed(),
                        self.lease.packed(),
                        self.lease_epoch,
                        request.backing.packed(),
                        request.operation.raw(),
                        unmap.raw(),
                        0,
                    ]
                }
                DeviceGatewayFunction::ReleaseDmaBinding => {
                    assert_eq!(args[0], self.binding.packed());
                    assert_eq!(args[1], self.lease.packed());
                    self.live_binding = false;
                    [0; 8]
                }
                DeviceGatewayFunction::UnpinDmaBacking => {
                    self.unpin_calls += 1;
                    let mut words = [0; 8];
                    assert_eq!(args[0], self.backing.packed());
                    assert_eq!(args[3..], [0; 3]);
                    self.backing_closure = Some(args);
                    words[0] = DeviceGatewayStatus::Success as u64;
                    words[1] = args[0];
                    words[2] = args[1];
                    words[3] = args[2];
                    for (index, chunk) in self.backing_digest.chunks_exact(8).enumerate() {
                        words[4 + index] = u64::from_le_bytes(chunk.try_into().unwrap());
                    }
                    words
                }
                DeviceGatewayFunction::ReleaseDmaBacking => {
                    self.release_calls += 1;
                    assert_eq!(self.backing_closure, Some(args));
                    if core::mem::take(&mut self.fail_release_once) {
                        let mut words = [0; 8];
                        words[0] = DeviceGatewayStatus::WrongState as u64;
                        words
                    } else {
                        [0; 8]
                    }
                }
                _ => {
                    let mut words = [0; 8];
                    words[0] = DeviceGatewayStatus::WrongState as u64;
                    words
                }
            }
        }
    }

    impl DmaWireTransport {
        fn binding_words(&self, request: TransportDmaBindingRequest) -> [u64; 8] {
            [
                DeviceGatewayStatus::Success as u64,
                self.binding.packed(),
                self.lease.packed(),
                self.lease_epoch,
                request.backing.packed(),
                request.operation.raw(),
                self.device_address.raw(),
                0,
            ]
        }
    }

    #[derive(Clone)]
    struct FakeTransport {
        calls: usize,
        aborts: usize,
        physical: PhysicalDeviceId,
        lease: DeviceLeaseId,
        workspace: WorkspaceResourceIdentity,
        fail_commit_once: bool,
        malformed_window: bool,
        fail_abort: bool,
        wrong_resolution_digest: bool,
    }

    impl FakeTransport {
        fn header(&self) -> [u64; 8] {
            [
                0,
                self.lease.packed(),
                7,
                11,
                self.physical.packed(),
                self.workspace.packed(),
                DeviceClass::Block as u64 | ((DmaIsolation::NoIommuBounce as u64) << 16),
                1,
            ]
        }
    }

    impl DeviceGatewayTransport for FakeTransport {
        fn call(&mut self, function: DeviceGatewayFunction, args: [u64; 6]) -> [u64; 8] {
            self.calls += 1;
            match function {
                DeviceGatewayFunction::PrepareLease => {
                    assert_eq!(args[0], self.physical.packed());
                    let mut out = [0; 8];
                    out[1] = self.lease.packed();
                    out
                }
                DeviceGatewayFunction::CommitLease if self.fail_commit_once => {
                    self.fail_commit_once = false;
                    let mut out = [0; 8];
                    out[0] = DeviceGatewayStatus::WrongState as u64;
                    out
                }
                DeviceGatewayFunction::CommitLease | DeviceGatewayFunction::ReadLiveGrant => {
                    self.header()
                }
                DeviceGatewayFunction::ReadWindow => {
                    let ordinal = args[1] as usize;
                    let mut out = [0; 8];
                    out[4] = if self.malformed_window { 99 } else { 7 };
                    if ordinal == 0 {
                        out[1] = 3;
                        out[2] = 2;
                        out[3] = 1;
                    }
                    out
                }
                DeviceGatewayFunction::AbortLease => {
                    self.aborts += 1;
                    let mut out = [0; 8];
                    if self.fail_abort {
                        out[0] = DeviceGatewayStatus::WrongState as u64;
                    }
                    out
                }
                DeviceGatewayFunction::BeginRevoke => [0; 8],
                DeviceGatewayFunction::ResolveResource => {
                    let mut out = [0; 8];
                    out[1] = self.physical.packed();
                    out[2] = 11;
                    out[3] = DeviceClass::Block as u64
                        | ((DmaIsolation::NoIommuBounce as u64) << 16)
                        | (1u64 << 32);
                    out[4..8].copy_from_slice(&args[..4]);
                    if self.wrong_resolution_digest {
                        out[4] ^= 1;
                    }
                    out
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
                | DeviceGatewayFunction::StopAndReleaseDevice
                | DeviceGatewayFunction::QuiesceDevice => {
                    let mut out = [0; 8];
                    out[0] = DeviceGatewayStatus::WrongState as u64;
                    out
                }
            }
        }
    }

    fn fake(fail_commit_once: bool) -> (DeviceGatewaySession<FakeTransport>, PhysicalDeviceId) {
        let physical = PhysicalDeviceId::new(1, 2).unwrap();
        (
            DeviceGatewaySession::new(FakeTransport {
                calls: 0,
                aborts: 0,
                physical,
                lease: DeviceLeaseId::new(2, 3).unwrap(),
                workspace: WorkspaceResourceIdentity::new(4, 5).unwrap(),
                fail_commit_once,
                malformed_window: false,
                fail_abort: false,
                wrong_resolution_digest: false,
            }),
            physical,
        )
    }

    struct MmioWireTransport {
        lease: DeviceLeaseId,
        workspace: WorkspaceResourceIdentity,
        aperture: DeviceApertureId,
        mapping_operation: DeviceGatewayOperationId,
        malformed_commit: bool,
        unknown_commit_status: bool,
        terminal_abort: bool,
        calls: usize,
    }

    impl MmioWireTransport {
        fn grant(&self) -> [u64; 8] {
            [
                DeviceGatewayStatus::Success as u64,
                self.aperture.packed(),
                self.lease.packed(),
                7,
                self.workspace.packed(),
                self.mapping_operation.raw(),
                0x2000_0000,
                1 | (1u64 << 32),
            ]
        }
    }

    impl DeviceGatewayTransport for MmioWireTransport {
        fn call(&mut self, function: DeviceGatewayFunction, args: [u64; 6]) -> [u64; 8] {
            self.calls += 1;
            match function {
                DeviceGatewayFunction::PrepareMmio => {
                    assert_eq!(args[0], self.lease.packed());
                    assert_eq!(args[3], shared::device_gateway::DEVICE_PAGE_BYTES);
                    assert_eq!(args[5], self.mapping_operation.raw());
                    if self.terminal_abort {
                        [
                            DeviceGatewayStatus::TerminalAborted as u64,
                            0,
                            0,
                            0,
                            0,
                            0,
                            0,
                            0,
                        ]
                    } else {
                        [0, self.aperture.packed(), 0, 0, 0, 0, 0, 0]
                    }
                }
                DeviceGatewayFunction::CommitMmio => {
                    let mut grant = self.grant();
                    if self.unknown_commit_status {
                        grant = [u64::MAX, 0, 0, 0, 0, 0, 0, 0];
                    } else if self.malformed_commit {
                        grant[4] ^= 1;
                    }
                    grant
                }
                DeviceGatewayFunction::AbortMmio => [0; 8],
                DeviceGatewayFunction::UnmapMmio => [
                    0,
                    self.aperture.packed(),
                    self.lease.packed(),
                    7,
                    self.mapping_operation.raw(),
                    args[1],
                    0,
                    0,
                ],
                DeviceGatewayFunction::ReleaseMmio => [0; 8],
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
                | DeviceGatewayFunction::StopAndReleaseDevice
                | DeviceGatewayFunction::QuiesceDevice => {
                    let mut out = [0; 8];
                    out[0] = DeviceGatewayStatus::WrongState as u64;
                    out
                }
            }
        }
    }

    fn mmio_wire(
        malformed_commit: bool,
        unknown_commit_status: bool,
        terminal_abort: bool,
    ) -> DeviceGatewaySession<MmioWireTransport> {
        DeviceGatewaySession::new(MmioWireTransport {
            lease: DeviceLeaseId::new(2, 3).unwrap(),
            workspace: WorkspaceResourceIdentity::new(0, 1).unwrap(),
            aperture: DeviceApertureId::new(4, 5).unwrap(),
            mapping_operation: DeviceGatewayOperationId::new(9).unwrap(),
            malformed_commit,
            unknown_commit_status,
            terminal_abort,
            calls: 0,
        })
    }

    #[test]
    fn private_mmio_wire_preserves_exact_prepare_commit_unmap_release_identity() {
        let mut gateway = mmio_wire(false, false, false);
        let prepared = match gateway
            .prepare(
                gateway.transport.lease,
                gateway.transport.workspace,
                0,
                0,
                shared::device_gateway::DEVICE_PAGE_BYTES,
                true,
                gateway.transport.mapping_operation,
            )
            .unwrap()
        {
            PreparedApertureOutcome::Prepared(prepared) => prepared,
            _ => panic!("fresh wire fixture must prepare"),
        };
        let grant = gateway.commit(prepared).unwrap();
        assert_eq!(grant.aperture(), gateway.transport.aperture);
        assert_eq!(grant.workspace(), gateway.transport.workspace);
        let unmap_operation = DeviceGatewayOperationId::new(10).unwrap();
        let receipt = gateway.unmap(grant.aperture(), unmap_operation).unwrap();
        assert_eq!(receipt.mapping_operation(), grant.operation());
        assert_eq!(receipt.unmap_operation(), unmap_operation);
        gateway.release(receipt).unwrap();
        assert_eq!(gateway.transport.calls, 4);
        assert!(!gateway.reconciliation_required());
    }

    #[test]
    fn malformed_committed_mmio_grant_quarantines_the_transport_generation() {
        let mut gateway = mmio_wire(true, false, false);
        let prepared = match gateway
            .prepare(
                gateway.transport.lease,
                gateway.transport.workspace,
                0,
                0,
                shared::device_gateway::DEVICE_PAGE_BYTES,
                true,
                gateway.transport.mapping_operation,
            )
            .unwrap()
        {
            PreparedApertureOutcome::Prepared(prepared) => prepared,
            _ => panic!("fresh wire fixture must prepare"),
        };
        assert_eq!(gateway.commit(prepared), Err(KernelStatus::ProviderDead));
        assert_eq!(gateway.quarantined_aperture(), Some(prepared.aperture));
        assert_eq!(gateway.abort(prepared), Err(KernelStatus::ProviderDead));
    }

    #[test]
    fn unknown_committed_mmio_status_quarantines_instead_of_becoming_descriptor_error() {
        let mut gateway = mmio_wire(false, true, false);
        let prepared = match gateway
            .prepare(
                gateway.transport.lease,
                gateway.transport.workspace,
                0,
                0,
                shared::device_gateway::DEVICE_PAGE_BYTES,
                true,
                gateway.transport.mapping_operation,
            )
            .unwrap()
        {
            PreparedApertureOutcome::Prepared(prepared) => prepared,
            _ => panic!("fresh wire fixture must prepare"),
        };
        assert_eq!(gateway.commit(prepared), Err(KernelStatus::ProviderDead));
        assert_eq!(gateway.quarantined_aperture(), Some(prepared.aperture));
    }

    #[test]
    fn exact_terminal_mmio_abort_is_not_confused_with_transport_failure() {
        let mut gateway = mmio_wire(false, false, true);
        assert!(matches!(
            gateway
                .prepare(
                    gateway.transport.lease,
                    gateway.transport.workspace,
                    0,
                    0,
                    shared::device_gateway::DEVICE_PAGE_BYTES,
                    true,
                    gateway.transport.mapping_operation,
                )
                .unwrap(),
            PreparedApertureOutcome::TerminalAborted
        ));
        assert!(!gateway.reconciliation_required());
    }

    fn reserve_boot_device(devices: &mut DeviceAuthority<2, 2>) -> ObjectRef {
        let driver = ObjectRef::new(shared::kernel_abi::HandleType::Process, 1, 1).unwrap();
        let reserved = devices
            .reserve_boot_device(BootDeviceReservationSpec {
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
                platform_resource_digest: [0xD3; 32],
                device_class: DeviceClass::Block,
                isolation: DmaIsolation::NoIommuBounce,
                interface_id: shared::device_gateway::DEVICE_INTERFACE_ID,
                interface_revision: 1,
                activation_policy_revision: 4,
                normal_block_start_lba: 64,
                logical_block_bytes: 512,
                driver,
                driver_lifecycle_epoch: LifecycleEpoch::new(5).unwrap(),
                workspace: WorkspaceId::new(9).unwrap(),
                address_space: AddressSpaceId::new(1, 3).unwrap(),
                grant_bounds: GrantBounds::new(
                    Rights::from_bits(
                        shared::device_gateway::DEVICE_RIGHT_MAP_MMIO
                            | shared::device_gateway::DEVICE_RIGHT_BIND_DMA,
                    ),
                    Deadline::new(100, 1),
                    8,
                    0,
                ),
            })
            .unwrap();
        let device = reserved.device();
        devices
            .bind_boot_initial_handle_table(device, HandleTable::<2>::new().snapshot_id())
            .unwrap();
        device
    }

    #[test]
    fn resource_resolution_echoes_the_exact_machine_digest() {
        let (mut gateway, physical) = fake(false);
        let digest = [0xD3; 32];
        let resolved = gateway.resolve_resource(digest).unwrap();
        assert_eq!(resolved.resource_digest(), digest);
        assert_eq!(resolved.physical_device(), physical);
        assert_eq!(resolved.class(), DeviceClass::Block);
        assert_eq!(resolved.isolation(), DmaIsolation::NoIommuBounce);
        assert_eq!(resolved.interface_revision(), 1);

        gateway.transport.wrong_resolution_digest = true;
        assert_eq!(
            gateway.resolve_resource(digest),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            gateway.resolve_resource([0; 32]),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn resolved_acquire_rejects_and_aborts_resource_fact_drift() {
        let (mut gateway, physical) = fake(false);
        let resolution = PhysicalDeviceResolution::new(
            [0xD3; 32],
            physical,
            11,
            DeviceClass::Block,
            DmaIsolation::NoIommuBounce,
            1,
        )
        .unwrap();
        let operation = DeviceGatewayOperationId::new(9).unwrap();
        let grant = gateway.acquire_resolved(resolution, operation).unwrap();
        assert_eq!(grant.physical_device(), physical);
        assert_eq!(gateway.transport.aborts, 0);

        let wrong_revision = PhysicalDeviceResolution::new(
            [0xD3; 32],
            physical,
            12,
            DeviceClass::Block,
            DmaIsolation::NoIommuBounce,
            1,
        )
        .unwrap();
        assert_eq!(
            gateway.acquire_resolved(wrong_revision, DeviceGatewayOperationId::new(10).unwrap()),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(gateway.transport.aborts, 1);
    }

    #[test]
    fn boot_activation_reuses_the_stable_device_and_reconciles_the_same_operation() {
        let (mut gateway, _) = fake(false);
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(41).unwrap();
        let mut devices = DeviceAuthority::<2, 2>::new();
        let device = reserve_boot_device(&mut devices);
        let mut waits = WaitCore::<1, 1, 1>::new();
        let wait_plan = devices
            .preflight_boot_interrupt_wait_source(&waits, device)
            .unwrap();
        gateway.transport.malformed_window = true;
        gateway.transport.fail_abort = true;
        assert_eq!(
            activate_boot_reserved_device(&mut gateway, &mut operations, &mut devices, device,),
            Err(KernelStatus::ProviderDead)
        );
        assert!(gateway.reconciliation_required());
        let (operation, resolution) = devices.boot_activation_attempt(device).unwrap().unwrap();
        assert_eq!(operation.raw(), 41);
        assert_eq!(resolution.physical_device(), gateway.transport.physical);
        assert_eq!(devices.binding(device), Err(KernelStatus::StalePermit));

        // An ambiguous lease leaves only the existing activation owner. Its discarded local
        // preflight neither allocates a source nor consumes its generation on reconciliation.
        drop(wait_plan);
        let unused = waits.create_source().unwrap();
        assert_eq!(unused.generation, 1);
        waits.destroy_source(unused).unwrap();
        let wait_plan = devices
            .preflight_boot_interrupt_wait_source(&waits, device)
            .unwrap();
        assert_eq!(
            devices.boot_activation_attempt(device),
            Ok(Some((operation, resolution)))
        );

        let calls = gateway.transport.calls;
        gateway.transport.wrong_resolution_digest = true;
        gateway.transport.malformed_window = false;
        gateway.transport.fail_abort = false;
        assert_eq!(
            activate_boot_reserved_device(&mut gateway, &mut operations, &mut devices, device,),
            Ok(device)
        );
        // Recovery consumes the resolution retained with the exact operation and must not ask a
        // potentially drifted resolver to reinterpret the old attempt.
        assert_eq!(gateway.transport.calls - calls, 6);
        assert!(!gateway.reconciliation_required());
        let source = devices.commit_boot_interrupt_wait_source(&mut waits, wait_plan);
        assert_eq!(source.slot, unused.slot);
        assert_eq!(source.generation, unused.generation + 1);
        assert_eq!(waits.source_snapshot(source), Ok((0, 0)));
        assert_eq!(
            devices.binding(device).unwrap().physical_device,
            gateway.transport.physical
        );
    }

    #[test]
    fn acquire_reconstructs_exact_grant_without_exposing_platform_address() {
        let (mut gateway, physical) = fake(false);
        let grant = gateway
            .acquire(physical, 1, DeviceGatewayOperationId::new(9).unwrap())
            .unwrap();
        assert_eq!(grant.physical_device(), physical);
        assert_eq!(grant.workspace().generation(), 5);
        assert_eq!(grant.windows()[0].index(), 3);
        assert_eq!(grant.windows()[0].page_count(), 2);
        assert!(grant.windows()[0].writable());
        assert!(!grant.windows()[1].is_used());
    }

    #[test]
    fn ambiguous_commit_is_reconciled_by_reading_live_lease() {
        let (mut gateway, physical) = fake(true);
        let grant = gateway
            .acquire(physical, 1, DeviceGatewayOperationId::new(10).unwrap())
            .unwrap();
        assert_eq!(grant.lease_epoch(), 7);
        assert_eq!(gateway.into_inner().calls, 7);
    }

    #[test]
    fn malformed_post_commit_grant_cancels_the_exact_activation_lease() {
        let (mut gateway, physical) = fake(false);
        gateway.transport.malformed_window = true;
        assert_eq!(
            gateway.acquire(physical, 1, DeviceGatewayOperationId::new(11).unwrap()),
            Err(KernelStatus::StalePermit)
        );
        let transport = gateway.into_inner();
        assert_eq!(transport.aborts, 1);
        assert_eq!(transport.calls, 4);
    }

    #[test]
    fn failed_activation_rollback_allows_only_same_operation_reconciliation() {
        let (mut gateway, physical) = fake(false);
        gateway.transport.malformed_window = true;
        gateway.transport.fail_abort = true;
        let operation = DeviceGatewayOperationId::new(12).unwrap();
        assert_eq!(
            gateway.acquire(physical, 1, operation),
            Err(KernelStatus::ProviderDead)
        );
        assert!(gateway.reconciliation_required());
        let calls = gateway.transport.calls;
        assert_eq!(
            gateway.acquire(
                physical,
                1,
                DeviceGatewayOperationId::new(operation.raw() + 1).unwrap(),
            ),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(gateway.transport.calls, calls);
        assert_eq!(
            gateway.acquire(physical, 1, operation),
            Err(KernelStatus::ProviderDead)
        );
        assert!(gateway.transport.calls > calls);
        assert!(gateway.reconciliation_required());
    }

    #[test]
    fn malformed_header_never_becomes_a_grant() {
        let words = [0, 0, 1, 1, 0, 0, 0, 1];
        assert!(matches!(
            decode_header(words),
            Err(KernelStatus::InvalidHandle)
        ));
    }

    type Life = StartCommitAuthority<2, 2, 2, 4, 2, 2, NoopPublication, 34>;
    type Objects = ObjectAuthority<8, 64, 2, 4>;

    fn second_live_driver_device(life: &mut Life, objects: &mut Objects) -> (ObjectRef, ObjectRef) {
        let launch = lifecycle::LaunchOperationId::new(51).unwrap();
        let assembly = lifecycle::AssemblyRevision::new(61).unwrap();
        let authority = life
            .mint_launch_authority(lifecycle::testutil::fixture_scope(31))
            .unwrap();
        let space = life
            .mint_sealed_address_space(lifecycle::testutil::fixture_layout(launch, assembly))
            .unwrap();
        let mut source = HandleTable::<4>::new();
        let prepared = lifecycle::testutil::prepare_launch(
            life,
            &mut source,
            authority,
            space,
            &lifecycle::testutil::fixture_words(launch, assembly, 31),
        )
        .unwrap();
        let driver =
            lifecycle::testutil::resolve_ref(&source, prepared.process, HandleType::Process).unwrap();
        let permit =
            lifecycle::testutil::resolve_ref(&source, prepared.permit, HandleType::StartPermit)
                .unwrap();
        let plan = life
            .start_commit_preflight(&mut source, permit, objects, Deadline::new(50, 3))
            .unwrap();
        let fact = life.commit_start(&mut source, plan);
        let grant = PhysicalDeviceLeaseGrant::new(
            PhysicalDeviceId::new(2, 1).unwrap(),
            DeviceLeaseId::new(2, 1).unwrap(),
            7,
            11,
            DeviceClass::Block,
            DmaIsolation::NoIommuBounce,
            WorkspaceResourceIdentity::new(2, 1).unwrap(),
            1,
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
            driver,
            fact.lifecycle_epoch,
            fact.context.workspace.workspace,
            fact.address_space,
            1,
            RevocationStamp::new(9, 1),
        )
        .unwrap();
        (driver, objects.mint_device(receipt).unwrap())
    }

    fn live_device_fixture() -> (Life, Objects, ObjectRef, ObjectRef, DeviceLeaseId) {
        let launch = lifecycle::LaunchOperationId::new(50).unwrap();
        let assembly = lifecycle::AssemblyRevision::new(60).unwrap();
        let mut life = Life::new(NoopPublication::new());
        let authority = life
            .mint_launch_authority(lifecycle::testutil::fixture_scope(30))
            .unwrap();
        let space = life
            .mint_sealed_address_space(lifecycle::testutil::fixture_layout(launch, assembly))
            .unwrap();
        let mut source: HandleTable<4> = HandleTable::new();
        let prepared = lifecycle::testutil::prepare_launch(
            &mut life,
            &mut source,
            authority,
            space,
            &lifecycle::testutil::fixture_words(launch, assembly, 30),
        )
        .unwrap();
        let driver = lifecycle::testutil::resolve_ref(
            &source,
            prepared.process,
            shared::kernel_abi::HandleType::Process,
        )
        .unwrap();
        let permit = lifecycle::testutil::resolve_ref(
            &source,
            prepared.permit,
            shared::kernel_abi::HandleType::StartPermit,
        )
        .unwrap();
        let mut objects = Objects::new();
        let plan = life
            .start_commit_preflight(&mut source, permit, &mut objects, Deadline::new(50, 3))
            .unwrap();
        let fact = life.commit_start(&mut source, plan);

        let physical = PhysicalDeviceId::new(1, 1).unwrap();
        let lease = DeviceLeaseId::new(1, 1).unwrap();
        let hb_workspace = WorkspaceResourceIdentity::new(2, 1).unwrap();
        let grant = PhysicalDeviceLeaseGrant::new(
            physical,
            lease,
            7,
            11,
            DeviceClass::Block,
            DmaIsolation::NoIommuBounce,
            hb_workspace,
            1,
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
            driver,
            fact.lifecycle_epoch,
            fact.context.workspace.workspace,
            fact.address_space,
            1,
            RevocationStamp::new(9, 1),
        )
        .unwrap();
        let device = objects.mint_device(receipt).unwrap();
        (life, objects, driver, device, lease)
    }

    type DmaDispatchOwner = DeviceGenerationOwner<DmaWireTransport, SharedDmaControlPage>;

    fn dma_dispatch_owner(generation: BootGenerationId, lease: DeviceLeaseId) -> DmaDispatchOwner {
        let shared_page = Rc::new(RefCell::new([0u8; DMA_CONTROL_PAGE_BYTES]));
        let transport = DmaWireTransport {
            page: Rc::clone(&shared_page),
            calls: 0,
            corrupt_prepare_once: false,
            backing_state: WireBackingState::Fresh,
            backing: DmaBackingPinId::new(3, 1).unwrap(),
            binding: DmaDeviceBindingId::new(4, 1).unwrap(),
            lease,
            lease_epoch: 7,
            device_address: DmaDeviceAddress::new(0x9000_0000).unwrap(),
            binding_request: None,
            live_binding: false,
            fail_binding_commit_once: false,
            fail_binding_abort_once: false,
            backing_closure: None,
            fail_release_once: false,
            unpin_calls: 0,
            release_calls: 0,
            backing_digest: [0; 32],
        };
        DeviceGenerationOwner::new(
            generation,
            DeviceGatewayOperationAuthority::from_floor_for_test(20).unwrap(),
            DeviceGatewaySession::new(transport),
            SharedDmaControlPage(shared_page),
        )
    }

    fn live_dma_window_fixture(
        boot_generation: BootGenerationId,
        profile_key: shared::kernel_abi::DmaWindowProfileKey,
        allowed_direction: DmaDirection,
    ) -> (
        Life,
        Objects,
        ObjectRef,
        ObjectRef,
        ObjectRef,
        DmaDispatchOwner,
        ResidentPageAuthority<1, 1>,
    ) {
        let (life, mut objects, driver, device, lease) = live_device_fixture();
        let start = life.start_fact(driver).unwrap();
        let memory_object = lifecycle::MemoryObjectId::new(7, 1).unwrap();
        let security_scope = lifecycle::SecurityScopeId::new(8).unwrap();
        let hivebase_workspace = WorkspaceResourceIdentity::new(2, 1).unwrap();
        let mut resident =
            ResidentPageAuthority::<1, 1>::new(crate::fault::ResidentCapabilityKey::for_test());
        let backing = crate::fault::ResidentBackingReceipt::from_hivebase(
            start.context.workspace.workspace,
            hivebase_workspace,
            0x3000_0000,
            crate::fault::ResidentPageSource::OwnedInitialized,
            31,
        )
        .unwrap();
        let resolved = resident
            .register_backing(
                backing,
                memory_object,
                0,
                lifecycle::PageShareMode::Private,
                MemorySecurityClass::Ordinary,
                security_scope,
            )
            .unwrap()
            .0;
        let plan = MmDmaPinPlan::for_test(
            boot_generation,
            1,
            profile_key,
            hivebase_workspace,
            memory_object,
            driver,
            start.context.workspace.workspace,
            security_scope,
            MemorySecurityClass::Ordinary,
            0,
            crate::device::DEVICE_PAGE_SIZE,
            shared::device_gateway::PinnedDmaKind::DriverPrivateBounce,
            allowed_direction,
        )
        .unwrap();
        let mut owner = dma_dispatch_owner(boot_generation, lease);
        let (dma_window, fresh) = owner
            .publish_dma_window(&mut objects, &mut resident, plan, &[resolved])
            .unwrap();
        assert!(fresh);
        (life, objects, driver, device, dma_window, owner, resident)
    }

    #[test]
    fn reclaim_custodian_dma_pin_is_guarded_and_retries_backing_release() {
        let (_life, mut objects, driver, device, dma_window, mut owner, mut resident) =
            live_dma_window_fixture(
                BootGenerationId::new(1).unwrap(),
                shared::system_boot::BLOCK_DRIVER_DMA_PROFILE_KEY,
                DmaDirection::Bidirectional,
            );
        let pin = objects
            .dma_pins()
            .custodian_pin_to_reclaim(BootGenerationId::new(1).unwrap(), driver)
            .unwrap()
            .unwrap();
        let calls_before = owner.gateway.transport.calls;

        // A live DMA window blocks unpin before the private transport is touched.
        assert_eq!(
            owner.reclaim_custodian_dma_pin(&mut objects, &mut resident, driver, pin,),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(owner.gateway.transport.calls, calls_before);
        assert_eq!(
            objects.revoke_custodian_dma_window(
                BootGenerationId::new(2).unwrap(),
                driver,
                dma_window,
            ),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            objects.revoke_custodian_dma_window(
                BootGenerationId::new(1).unwrap(),
                ObjectRef::new(HandleType::Process, 2, 1).unwrap(),
                dma_window,
            ),
            Err(KernelStatus::StalePermit)
        );
        assert!(objects.dma_window_receipt(dma_window).is_ok());
        objects
            .revoke_custodian_dma_window(BootGenerationId::new(1).unwrap(), driver, dma_window)
            .unwrap();

        // Finish a real opaque Device revoke so the ObjectAuthority guard can be exercised.
        let exit = ExitOperationId::new(70).unwrap();
        let mut waits = WaitCore::<2, 2, 2>::new();
        let mut device_operations =
            DeviceGatewayOperationAuthority::from_floor_for_test(200).unwrap();
        let mut revoke_gateway = FakeRevokeGateway {
            request: None,
            fail_begin_once: false,
            fail_stop_once: false,
            quarantined: false,
        };
        begin_device_revoke(
            &mut revoke_gateway,
            objects.devices_mut(),
            &mut waits,
            &mut device_operations,
            device,
            driver,
            exit,
        )
        .unwrap();
        finish_device_revoke(
            &mut revoke_gateway,
            objects.devices_mut(),
            &mut waits,
            device,
            driver,
            exit,
        )
        .unwrap();
        let reclaim = objects
            .devices_mut()
            .finish_driver_revoke(driver, exit)
            .unwrap();
        assert_eq!(
            crate::device::DeviceReclaimAccess::preflight_driver_reclaim(&objects, reclaim),
            Err(KernelStatus::StalePermit)
        );

        // The first unpin gets an exact fn15 grant, then fn16 fails. Retry reuses the same
        // closure and invokes fn16 only; the BackingDetached identity remains queryable.
        owner.gateway.transport.fail_release_once = true;
        assert_eq!(
            owner.reclaim_custodian_dma_pin(&mut objects, &mut resident, driver, pin),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(owner.gateway.transport.unpin_calls, 1);
        assert_eq!(owner.gateway.transport.release_calls, 1);
        assert_eq!(
            objects
                .dma_pins()
                .custodian_pin_to_reclaim(BootGenerationId::new(1).unwrap(), driver),
            Ok(Some(pin))
        );
        owner
            .reclaim_custodian_dma_pin(&mut objects, &mut resident, driver, pin)
            .unwrap();
        assert_eq!(owner.gateway.transport.unpin_calls, 1);
        assert_eq!(owner.gateway.transport.release_calls, 2);
        assert_eq!(
            objects
                .dma_pins()
                .custodian_pin_to_reclaim(BootGenerationId::new(1).unwrap(), driver),
            Ok(None)
        );
        assert_eq!(
            crate::device::DeviceReclaimAccess::preflight_driver_reclaim(&objects, reclaim),
            Ok(())
        );

        // Terminal Buffer handles remain releasable after the pin has been reclaimed.
        objects.release(dma_window);
        assert_eq!(
            objects.dma_window_receipt(dma_window),
            Err(KernelStatus::StaleHandle)
        );
    }

    fn live_boot_block_namespace_fixture() -> (Life, Objects, ObjectRef, ObjectRef, GrantCeiling) {
        let (life, mut objects, driver, _generic_device, _generic_lease) = live_device_fixture();
        let fact = life.start_fact(driver).unwrap();
        let initial_table = HandleTable::<2>::new().snapshot_id();
        let reserved = objects
            .devices_mut()
            .reserve_boot_device(BootDeviceReservationSpec {
                boot_generation: BootGenerationId::new(8).unwrap(),
                bundle_digest: [0xB8; 32],
                boot_attempt: 3,
                physical_slot_generation: 4,
                trust_policy_epoch: 5,
                source_lease_epoch: 9,
                root_index: 2,
                root_role: RootRoleId::new(3).unwrap(),
                initial_handle_plan_digest: [0x38; 32],
                handle_index: 3,
                symbolic_resource_key: 0xD8,
                platform_resource_digest: [0xD8; 32],
                device_class: DeviceClass::Block,
                isolation: DmaIsolation::NoIommuBounce,
                interface_id: shared::device_gateway::DEVICE_INTERFACE_ID,
                interface_revision: shared::device_gateway::DEVICE_INTERFACE_REVISION,
                activation_policy_revision: 4,
                normal_block_start_lba: 67_584,
                logical_block_bytes: 512,
                driver,
                driver_lifecycle_epoch: fact.lifecycle_epoch,
                workspace: fact.context.workspace.workspace,
                address_space: fact.address_space,
                grant_bounds: GrantBounds::new(DEVICE_CONTROL, Deadline::new(100, 3), 8, 0),
            })
            .unwrap();
        let device = reserved.device();
        let ceiling = reserved.grant();
        objects
            .devices_mut()
            .bind_boot_initial_handle_table(device, initial_table)
            .unwrap();
        let physical = PhysicalDeviceId::new(9, 1).unwrap();
        let resolution = PhysicalDeviceResolution::new(
            [0xD8; 32],
            physical,
            11,
            DeviceClass::Block,
            DmaIsolation::NoIommuBounce,
            shared::device_gateway::DEVICE_INTERFACE_REVISION,
        )
        .unwrap();
        objects
            .devices_mut()
            .bind_boot_activation_attempt(
                device,
                DeviceGatewayOperationId::new(70).unwrap(),
                resolution,
            )
            .unwrap();
        let prepared = objects.devices().preflight_boot_activation(device).unwrap();
        let grant = PhysicalDeviceLeaseGrant::new(
            physical,
            DeviceLeaseId::new(9, 1).unwrap(),
            7,
            11,
            DeviceClass::Block,
            DmaIsolation::NoIommuBounce,
            WorkspaceResourceIdentity::new(2, 1).unwrap(),
            shared::device_gateway::DEVICE_INTERFACE_REVISION,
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
            driver,
            fact.lifecycle_epoch,
            fact.context.workspace.workspace,
            fact.address_space,
            shared::device_gateway::DEVICE_INTERFACE_REVISION,
            ceiling.revocation,
        )
        .unwrap();
        assert_eq!(
            objects
                .devices_mut()
                .commit_boot_activation(prepared, receipt),
            device
        );
        objects
            .devices_mut()
            .commit_boot_process_publication(device, fact, initial_table);
        (life, objects, driver, device, ceiling)
    }

    #[test]
    fn native_block_namespace_survives_boot_publication_and_enforces_call_shape() {
        let (mut life, mut objects, driver, device, ceiling) = live_boot_block_namespace_fixture();
        assert_eq!(
            objects.devices().boot_publication_pending(device),
            Ok(false)
        );
        let mut table = HandleTable::<2>::new();
        let device_handle = table.issue(device, ceiling).unwrap();
        let (gateway, _) = fake(false);
        let mut owner = DeviceGenerationOwner::new(
            BootGenerationId::new(8).unwrap(),
            DeviceGatewayOperationAuthority::from_floor_for_test(80).unwrap(),
            gateway,
            NoDmaControlPage,
        );
        let request = CapInvokeRequest {
            target: device_handle,
            control: shared::kernel_abi::CapInvokeControl::new(
                DEVICE_OPERATION_DESCRIBE_BLOCK_NAMESPACE,
                InvokeMode::Blocking,
                0,
                0,
            )
            .unwrap(),
            deadline: AbsoluteDeadline::new(60, 3),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        };
        assert_eq!(
            owner
                .dispatch_mmio(
                    &mut life,
                    driver,
                    &table,
                    &mut objects,
                    request,
                    Deadline::new(50, 3),
                )
                .words,
            [KernelStatus::Success as u64, 67_584, 512, 0]
        );
        assert_eq!(
            owner
                .dispatch_mmio(
                    &mut life,
                    driver,
                    &table,
                    &mut objects,
                    request,
                    Deadline::new(61, 3),
                )
                .words,
            [KernelStatus::DeadlineExceeded as u64, 0, 0, 0]
        );
        assert_eq!(
            owner
                .dispatch_mmio(
                    &mut life,
                    driver,
                    &table,
                    &mut objects,
                    request,
                    Deadline::new(60, 3),
                )
                .words,
            [KernelStatus::DeadlineExceeded as u64, 0, 0, 0]
        );
        let mut malformed = request;
        malformed.inline_words[0] = 1;
        assert_eq!(
            owner
                .dispatch_mmio(
                    &mut life,
                    driver,
                    &table,
                    &mut objects,
                    malformed,
                    Deadline::new(50, 3),
                )
                .words,
            [KernelStatus::InvalidDescriptor as u64, 0, 0, 0]
        );
    }

    #[test]
    fn native_generation_owner_binds_exact_mm_dma_window_and_returns_structured_result() {
        let (mut life, mut objects, driver, device, dma_window, mut owner, _resident) =
            live_dma_window_fixture(
                BootGenerationId::new(1).unwrap(),
                shared::system_boot::BLOCK_DRIVER_DMA_PROFILE_KEY,
                DmaDirection::Bidirectional,
            );
        let start = life.start_fact(driver).unwrap();
        let mut second_resident =
            ResidentPageAuthority::<1, 1>::new(crate::fault::ResidentCapabilityKey::for_test());
        let second_object = lifecycle::MemoryObjectId::new(8, 1).unwrap();
        let second_scope = lifecycle::SecurityScopeId::new(9).unwrap();
        let hivebase_workspace = WorkspaceResourceIdentity::new(2, 1).unwrap();
        let second_page = second_resident
            .register_backing(
                crate::fault::ResidentBackingReceipt::from_hivebase(
                    start.context.workspace.workspace,
                    hivebase_workspace,
                    0x3100_0000,
                    crate::fault::ResidentPageSource::OwnedInitialized,
                    32,
                )
                .unwrap(),
                second_object,
                0,
                lifecycle::PageShareMode::Private,
                MemorySecurityClass::Ordinary,
                second_scope,
            )
            .unwrap()
            .0;
        owner.gateway.transport.backing_state = WireBackingState::Fresh;
        owner.gateway.transport.backing = DmaBackingPinId::new(5, 1).unwrap();
        let (second_dma_window, second_fresh) = owner
            .publish_dma_window(
                &mut objects,
                &mut second_resident,
                MmDmaPinPlan::for_test(
                    BootGenerationId::new(1).unwrap(),
                    2,
                    shared::system_boot::BLOCK_DRIVER_DMA_PROFILE_KEY,
                    hivebase_workspace,
                    second_object,
                    driver,
                    start.context.workspace.workspace,
                    second_scope,
                    MemorySecurityClass::Ordinary,
                    0,
                    crate::device::DEVICE_PAGE_SIZE,
                    shared::device_gateway::PinnedDmaKind::DriverPrivateBounce,
                    DmaDirection::Bidirectional,
                )
                .unwrap(),
                &[second_page],
            )
            .unwrap();
        assert!(second_fresh);
        let mut table = HandleTable::<10>::new();
        let device_handle = table
            .issue(
                device,
                GrantCeiling::new(
                    GrantBounds::new(DEVICE_BIND_DMA, Deadline::new(100, 3), 1, 0),
                    objects.current_revocation(device).unwrap(),
                ),
            )
            .unwrap();
        let dma_handle = table
            .issue(
                dma_window,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_BIND_DMA, Deadline::new(100, 3), 1, 0),
                    objects.current_revocation(dma_window).unwrap(),
                ),
            )
            .unwrap();
        let second_dma_handle = table
            .issue(
                second_dma_window,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_BIND_DMA, Deadline::new(100, 3), 1, 0),
                    objects.current_revocation(second_dma_window).unwrap(),
                ),
            )
            .unwrap();
        let descriptor = DeviceDmaBindDescriptor::new(
            55,
            dma_handle,
            0,
            crate::device::DEVICE_PAGE_SIZE,
            DmaDirection::DeviceWrites,
        )
        .unwrap();
        let descriptor_object = objects.mint_buffer(&descriptor.to_le_bytes()).unwrap();
        let descriptor_handle = table
            .issue(
                descriptor_object,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(100, 3), 0, 0),
                    objects.current_revocation(descriptor_object).unwrap(),
                ),
            )
            .unwrap();
        let request = CapInvokeRequest {
            target: device_handle,
            control: shared::kernel_abi::CapInvokeControl::new(
                DEVICE_OPERATION_BIND_DMA,
                InvokeMode::Blocking,
                0,
                0,
            )
            .unwrap(),
            deadline: AbsoluteDeadline::new(60, 3),
            inline_words: [0, 0],
            descriptor: descriptor_handle,
        };
        let issue_descriptor =
            |objects: &mut Objects,
             table: &mut HandleTable<10>,
             descriptor: DeviceDmaBindDescriptor| {
                let object = objects.mint_buffer(&descriptor.to_le_bytes()).unwrap();
                table
                    .issue(
                        object,
                        GrantCeiling::new(
                            GrantBounds::new(BUFFER_READ, Deadline::new(100, 3), 0, 0),
                            objects.current_revocation(object).unwrap(),
                        ),
                    )
                    .unwrap()
            };
        let wrong_key_descriptor = issue_descriptor(
            &mut objects,
            &mut table,
            DeviceDmaBindDescriptor::new(
                56,
                dma_handle,
                0,
                crate::device::DEVICE_PAGE_SIZE,
                DmaDirection::DeviceWrites,
            )
            .unwrap(),
        );
        let wrong_window_descriptor = issue_descriptor(
            &mut objects,
            &mut table,
            DeviceDmaBindDescriptor::new(
                55,
                dma_handle,
                crate::device::DEVICE_PAGE_SIZE,
                crate::device::DEVICE_PAGE_SIZE,
                DmaDirection::DeviceWrites,
            )
            .unwrap(),
        );
        let wrong_direction_descriptor = issue_descriptor(
            &mut objects,
            &mut table,
            DeviceDmaBindDescriptor::new(
                55,
                dma_handle,
                0,
                crate::device::DEVICE_PAGE_SIZE,
                DmaDirection::DeviceReads,
            )
            .unwrap(),
        );
        let wrong_pin_descriptor = issue_descriptor(
            &mut objects,
            &mut table,
            DeviceDmaBindDescriptor::new(
                55,
                second_dma_handle,
                0,
                crate::device::DEVICE_PAGE_SIZE,
                DmaDirection::DeviceWrites,
            )
            .unwrap(),
        );
        let other_grant = PhysicalDeviceLeaseGrant::new(
            PhysicalDeviceId::new(10, 1).unwrap(),
            DeviceLeaseId::new(10, 1).unwrap(),
            7,
            11,
            DeviceClass::Block,
            DmaIsolation::NoIommuBounce,
            WorkspaceResourceIdentity::new(2, 1).unwrap(),
            shared::device_gateway::DEVICE_INTERFACE_REVISION,
            [
                DeviceWindowGrant::new(0, 2, true).unwrap(),
                DeviceWindowGrant::unused(),
                DeviceWindowGrant::unused(),
                DeviceWindowGrant::unused(),
            ],
        )
        .unwrap();
        let other_receipt = DeviceLeaseReceipt::from_gateway_grant(
            other_grant,
            driver,
            start.lifecycle_epoch,
            start.context.workspace.workspace,
            start.address_space,
            shared::device_gateway::DEVICE_INTERFACE_REVISION,
            RevocationStamp::new(10, 1),
        )
        .unwrap();
        let other_device = objects.mint_device(other_receipt).unwrap();
        let other_device_handle = table
            .issue(
                other_device,
                GrantCeiling::new(
                    GrantBounds::new(DEVICE_BIND_DMA, Deadline::new(100, 3), 1, 0),
                    objects.current_revocation(other_device).unwrap(),
                ),
            )
            .unwrap();

        owner.gateway.transport.fail_binding_commit_once = true;
        owner.gateway.transport.fail_binding_abort_once = true;
        assert_eq!(
            owner
                .dispatch_mmio(
                    &mut life,
                    driver,
                    &table,
                    &mut objects,
                    request,
                    Deadline::new(50, 3),
                )
                .words,
            [KernelStatus::ProviderDead as u64, 0, 0, 0]
        );
        assert!(matches!(
            owner.transport_journal,
            DeviceTransportJournal::Binding { .. }
        ));
        assert_eq!(
            objects.devices().only_live_dma_attachment_for_test(device),
            Err(KernelStatus::StalePermit)
        );
        let calls_before_drift = owner.gateway.transport.calls;
        let saved_operation = objects
            .devices_mut()
            .set_prepared_dma_operation_for_test(device, DeviceGatewayOperationId::new(99).unwrap())
            .unwrap();
        assert_eq!(
            owner
                .dispatch_mmio(
                    &mut life,
                    driver,
                    &table,
                    &mut objects,
                    request,
                    Deadline::new(50, 3),
                )
                .words,
            [KernelStatus::ProviderDead as u64, 0, 0, 0]
        );
        assert_eq!(owner.gateway.transport.calls, calls_before_drift);
        assert_eq!(
            objects
                .devices_mut()
                .set_prepared_dma_operation_for_test(device, saved_operation),
            Ok(DeviceGatewayOperationId::new(99).unwrap())
        );
        objects
            .devices_mut()
            .set_prepared_dma_visibility_for_test(device, false)
            .unwrap();
        assert_eq!(
            owner
                .dispatch_mmio(
                    &mut life,
                    driver,
                    &table,
                    &mut objects,
                    request,
                    Deadline::new(50, 3),
                )
                .words,
            [KernelStatus::ProviderDead as u64, 0, 0, 0]
        );
        assert_eq!(owner.gateway.transport.calls, calls_before_drift);
        objects
            .devices_mut()
            .set_prepared_dma_visibility_for_test(device, true)
            .unwrap();
        for (target, descriptor) in [
            (device_handle, wrong_key_descriptor),
            (device_handle, wrong_window_descriptor),
            (device_handle, wrong_direction_descriptor),
            (device_handle, wrong_pin_descriptor),
            (other_device_handle, descriptor_handle),
        ] {
            let rejected = owner.dispatch_mmio(
                &mut life,
                driver,
                &table,
                &mut objects,
                CapInvokeRequest {
                    target,
                    descriptor,
                    ..request
                },
                Deadline::new(50, 3),
            );
            assert_ne!(rejected.words[0], KernelStatus::Success as u64);
            assert_eq!(rejected.words[1..], [0, 0, 0]);
            assert_eq!(owner.gateway.transport.calls, calls_before_drift);
            assert!(matches!(
                owner.transport_journal,
                DeviceTransportJournal::Binding { .. }
            ));
        }
        let second_receipt = objects.dma_window_receipt(second_dma_window).unwrap();
        assert!(matches!(
            objects.dma_pins().preflight_device_use(
                device,
                DeviceDmaRequest {
                    pin: second_receipt,
                    binding_key: 55,
                    buffer_offset: 0,
                    length: crate::device::DEVICE_PAGE_SIZE,
                    direction: DmaDirection::DeviceWrites,
                },
            ),
            Ok(PrepareDmaPinUseOutcome::Prepared(prepared)) if prepared.is_fresh()
        ));

        let expected = [
            KernelStatus::Success as u64,
            55,
            0x9000_0000,
            crate::device::DEVICE_PAGE_SIZE,
        ];
        assert_eq!(
            owner
                .dispatch_mmio(
                    &mut life,
                    driver,
                    &table,
                    &mut objects,
                    request,
                    Deadline::new(50, 3),
                )
                .words,
            expected
        );
        let calls_after_first = owner.gateway.transport.calls;
        assert_eq!(
            owner
                .dispatch_mmio(
                    &mut life,
                    driver,
                    &table,
                    &mut objects,
                    request,
                    Deadline::new(50, 3),
                )
                .words,
            expected
        );
        assert_eq!(owner.gateway.transport.calls, calls_after_first);
        let attachment = objects
            .devices()
            .only_live_dma_attachment_for_test(device)
            .unwrap();
        let live = objects.devices().live_dma_attachment(attachment).unwrap();
        assert_eq!(live.device, device);
        assert_eq!(live.length, crate::device::DEVICE_PAGE_SIZE);
        assert_eq!(live.direction, DmaDirection::DeviceWrites);
        assert_eq!(
            live.dma_binding,
            Some(DmaDeviceBindingId::new(4, 1).unwrap())
        );
        assert_eq!(
            live.device_address,
            Some(DmaDeviceAddress::new(0x9000_0000).unwrap())
        );
        assert_eq!(
            live.mapping_operation,
            Some(DeviceGatewayOperationId::new(22).unwrap())
        );

        // A second live pin must not reuse or regress the Device generation's key. The
        // composite rolls back its fresh pin-use before any HS transport effect.
        for key in [55, 54] {
            let calls_before_reject = owner.gateway.transport.calls;
            let result = {
                let (operations, mut transport) = owner.split_operations();
                let (pins, devices) = objects.dma_bind_parts_mut();
                map_device_dma(
                    &mut transport,
                    pins,
                    devices,
                    operations,
                    life.sealed_caller(driver).unwrap(),
                    device,
                    DeviceDmaRequest {
                        pin: second_receipt,
                        binding_key: key,
                        buffer_offset: 0,
                        length: crate::device::DEVICE_PAGE_SIZE,
                        direction: DmaDirection::DeviceWrites,
                    },
                )
            };
            assert_eq!(result, Err(KernelStatus::StalePermit));
            assert_eq!(owner.gateway.transport.calls, calls_before_reject);
            assert!(matches!(
                objects.dma_pins().preflight_device_use(
                    device,
                    DeviceDmaRequest {
                        pin: second_receipt,
                        binding_key: key,
                        buffer_offset: 0,
                        length: crate::device::DEVICE_PAGE_SIZE,
                        direction: DmaDirection::DeviceWrites,
                    },
                ),
                Ok(PrepareDmaPinUseOutcome::Prepared(prepared)) if prepared.is_fresh()
            ));
            assert_eq!(
                objects.devices().only_live_dma_attachment_for_test(device),
                Ok(attachment)
            );
        }

        let wrong_caller = crate::lifecycle::SealedCaller {
            process: ObjectRef::new(HandleType::Process, 99, 1).unwrap(),
            ..life.sealed_caller(driver).unwrap()
        };
        let receipt = objects.dma_window_receipt(dma_window).unwrap();
        let calls_before_wrong_caller = owner.gateway.transport.calls;
        let wrong_caller_result = {
            let (operations, mut transport) = owner.split_operations();
            let (pins, devices) = objects.dma_bind_parts_mut();
            map_device_dma(
                &mut transport,
                pins,
                devices,
                operations,
                wrong_caller,
                device,
                DeviceDmaRequest {
                    pin: receipt,
                    binding_key: 55,
                    buffer_offset: 0,
                    length: crate::device::DEVICE_PAGE_SIZE,
                    direction: DmaDirection::DeviceWrites,
                },
            )
        };
        assert_eq!(wrong_caller_result, Err(KernelStatus::OperationDenied));
        assert_eq!(owner.gateway.transport.calls, calls_before_wrong_caller);
        assert_eq!(
            objects.devices().only_live_dma_attachment_for_test(device),
            Ok(attachment)
        );

        for (target, descriptor) in [
            (device_handle, wrong_key_descriptor),
            (device_handle, wrong_window_descriptor),
            (device_handle, wrong_direction_descriptor),
            (other_device_handle, descriptor_handle),
        ] {
            let drifted = CapInvokeRequest {
                target,
                descriptor,
                ..request
            };
            let rejected = owner.dispatch_mmio(
                &mut life,
                driver,
                &table,
                &mut objects,
                drifted,
                Deadline::new(50, 3),
            );
            assert_ne!(rejected.words[0], KernelStatus::Success as u64);
            assert_eq!(rejected.words[1..], [0, 0, 0]);
            assert_eq!(owner.gateway.transport.calls, calls_after_first);
            assert_eq!(
                objects.devices().only_live_dma_attachment_for_test(device),
                Ok(attachment)
            );
        }
        assert_eq!(
            owner.operations.mint(),
            Ok(DeviceGatewayOperationId::new(23).unwrap())
        );
    }

    #[test]
    fn native_generation_owner_bind_dma_rejects_shape_object_rights_and_direction_without_effects()
    {
        fn run_case(
            dma_rights: Rights,
            allowed_direction: DmaDirection,
            descriptor_direction: DmaDirection,
            use_ordinary_buffer_as_dma: bool,
            malformed_request: bool,
        ) -> (
            TrapResultWords,
            usize,
            usize,
            Result<DeviceAttachmentId, KernelStatus>,
        ) {
            let (mut life, mut objects, driver, device, dma_window, mut owner, _resident) =
                live_dma_window_fixture(
                    BootGenerationId::new(1).unwrap(),
                    shared::system_boot::BLOCK_DRIVER_DMA_PROFILE_KEY,
                    allowed_direction,
                );
            let mut table = HandleTable::<4>::new();
            let device_handle = table
                .issue(
                    device,
                    GrantCeiling::new(
                        GrantBounds::new(DEVICE_BIND_DMA, Deadline::new(100, 3), 1, 0),
                        objects.current_revocation(device).unwrap(),
                    ),
                )
                .unwrap();
            let dma_handle = table
                .issue(
                    dma_window,
                    GrantCeiling::new(
                        GrantBounds::new(dma_rights, Deadline::new(100, 3), 1, 0),
                        objects.current_revocation(dma_window).unwrap(),
                    ),
                )
                .unwrap();
            let descriptor_target = if use_ordinary_buffer_as_dma {
                let ordinary = objects.mint_buffer(b"ordinary buffer").unwrap();
                table
                    .issue(
                        ordinary,
                        GrantCeiling::new(
                            GrantBounds::new(BUFFER_BIND_DMA, Deadline::new(100, 3), 1, 0),
                            objects.current_revocation(ordinary).unwrap(),
                        ),
                    )
                    .unwrap()
            } else {
                dma_handle
            };
            let descriptor_bytes = DeviceDmaBindDescriptor::new(
                55,
                descriptor_target,
                0,
                crate::device::DEVICE_PAGE_SIZE,
                descriptor_direction,
            )
            .unwrap()
            .to_le_bytes();
            let descriptor_object = objects.mint_buffer(&descriptor_bytes).unwrap();
            let descriptor_handle = table
                .issue(
                    descriptor_object,
                    GrantCeiling::new(
                        GrantBounds::new(BUFFER_READ, Deadline::new(100, 3), 0, 0),
                        objects.current_revocation(descriptor_object).unwrap(),
                    ),
                )
                .unwrap();
            let request = CapInvokeRequest {
                target: device_handle,
                control: shared::kernel_abi::CapInvokeControl::new(
                    DEVICE_OPERATION_BIND_DMA,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(60, 3),
                inline_words: if malformed_request { [1, 0] } else { [0, 0] },
                descriptor: descriptor_handle,
            };
            let calls_before = owner.gateway.transport.calls;
            let result = owner.dispatch_mmio(
                &mut life,
                driver,
                &table,
                &mut objects,
                request,
                Deadline::new(50, 3),
            );
            let calls_after = owner.gateway.transport.calls;
            let attachment = objects.devices().only_live_dma_attachment_for_test(device);
            (result, calls_before, calls_after, attachment)
        }

        for (result, calls_before, calls_after, attachment) in [
            run_case(
                BUFFER_BIND_DMA,
                DmaDirection::Bidirectional,
                DmaDirection::DeviceWrites,
                false,
                true,
            ),
            run_case(
                BUFFER_BIND_DMA,
                DmaDirection::Bidirectional,
                DmaDirection::DeviceWrites,
                true,
                false,
            ),
            run_case(
                BUFFER_READ,
                DmaDirection::Bidirectional,
                DmaDirection::DeviceWrites,
                false,
                false,
            ),
            run_case(
                BUFFER_BIND_DMA,
                DmaDirection::DeviceWrites,
                DmaDirection::DeviceReads,
                false,
                false,
            ),
        ] {
            assert_ne!(result.words[0], KernelStatus::Success as u64);
            assert_eq!(result.words[1..], [0, 0, 0]);
            assert_eq!(calls_after, calls_before);
            assert_eq!(attachment, Err(KernelStatus::StalePermit));
        }
    }

    #[test]
    fn native_generation_owner_bind_dma_rejects_stale_generation_and_noncanonical_profile_without_effects(
    ) {
        fn run_policy_case(
            pin_generation: BootGenerationId,
            dispatch_generation: BootGenerationId,
            profile: shared::kernel_abi::DmaWindowProfileKey,
        ) {
            let (mut life, mut objects, driver, device, dma_window, published_owner, _resident) =
                live_dma_window_fixture(pin_generation, profile, DmaDirection::Bidirectional);
            let lease = objects.devices().binding(device).unwrap().lease;
            let mut owner = if pin_generation == dispatch_generation {
                published_owner
            } else {
                dma_dispatch_owner(dispatch_generation, lease)
            };
            let mut table = HandleTable::<3>::new();
            let device_handle = table
                .issue(
                    device,
                    GrantCeiling::new(
                        GrantBounds::new(DEVICE_BIND_DMA, Deadline::new(100, 3), 1, 0),
                        objects.current_revocation(device).unwrap(),
                    ),
                )
                .unwrap();
            let dma_handle = table
                .issue(
                    dma_window,
                    GrantCeiling::new(
                        GrantBounds::new(BUFFER_BIND_DMA, Deadline::new(100, 3), 1, 0),
                        objects.current_revocation(dma_window).unwrap(),
                    ),
                )
                .unwrap();
            let descriptor = DeviceDmaBindDescriptor::new(
                55,
                dma_handle,
                0,
                crate::device::DEVICE_PAGE_SIZE,
                DmaDirection::DeviceWrites,
            )
            .unwrap();
            let descriptor_object = objects.mint_buffer(&descriptor.to_le_bytes()).unwrap();
            let descriptor_handle = table
                .issue(
                    descriptor_object,
                    GrantCeiling::new(
                        GrantBounds::new(BUFFER_READ, Deadline::new(100, 3), 0, 0),
                        objects.current_revocation(descriptor_object).unwrap(),
                    ),
                )
                .unwrap();
            let calls_before = owner.gateway.transport.calls;
            let result = owner.dispatch_mmio(
                &mut life,
                driver,
                &table,
                &mut objects,
                CapInvokeRequest {
                    target: device_handle,
                    control: shared::kernel_abi::CapInvokeControl::new(
                        DEVICE_OPERATION_BIND_DMA,
                        InvokeMode::Blocking,
                        0,
                        0,
                    )
                    .unwrap(),
                    deadline: AbsoluteDeadline::new(60, 3),
                    inline_words: [0, 0],
                    descriptor: descriptor_handle,
                },
                Deadline::new(50, 3),
            );
            assert_eq!(result.words, [KernelStatus::StalePermit as u64, 0, 0, 0]);
            assert_eq!(owner.gateway.transport.calls, calls_before);
            assert_eq!(
                objects.devices().only_live_dma_attachment_for_test(device),
                Err(KernelStatus::StalePermit)
            );
        }

        run_policy_case(
            BootGenerationId::new(2).unwrap(),
            BootGenerationId::new(1).unwrap(),
            shared::system_boot::BLOCK_DRIVER_DMA_PROFILE_KEY,
        );
        run_policy_case(
            BootGenerationId::new(1).unwrap(),
            BootGenerationId::new(1).unwrap(),
            shared::kernel_abi::DmaWindowProfileKey::new(2).unwrap(),
        );
    }

    #[test]
    fn active_seed_device_terminal_preflights_and_publishes_survivors_before_unknown_hs() {
        // Actual Device/Wait/gateway owners with scripted HS. Callback consumption is checked
        // here; the actual formal scheduler/Life/ledger joint control remains a separate gate.
        struct BeginAfterPublication<'a> {
            published: &'a core::cell::Cell<bool>,
            calls: usize,
            unknown_once: bool,
        }
        impl DeviceGatewayTransport for BeginAfterPublication<'_> {
            fn call(&mut self, function: DeviceGatewayFunction, args: [u64; 6]) -> [u64; 8] {
                assert_eq!(function, DeviceGatewayFunction::BeginRevoke);
                assert!(
                    self.published.get(),
                    "terminal survivor wakes must publish before HS"
                );
                self.calls += 1;
                if core::mem::take(&mut self.unknown_once) {
                    let mut words = [0; 8];
                    words[0] = u64::MAX;
                    return words;
                }
                [0, args[0], args[1], 0, 0, 0, 0, 0]
            }
        }
        let (_life, mut objects, driver, device, _) = live_device_fixture();
        let mut waits = WaitCore::<2, 2, 2>::new();
        let source = objects
            .devices_mut()
            .arm_interrupt_wait_source(&mut waits, device)
            .unwrap();
        let mut ids = [None; 2];
        for (slot, id) in ids.iter_mut().enumerate() {
            let key = crate::wait::ThreadKey::new(slot as u32, 1).unwrap();
            waits.bind_thread(key).unwrap();
            let crate::wait::WaitStart::Prepared(wait) = waits
                .prepare_wait(
                    key,
                    &[crate::wait::WaitSpec {
                        source,
                        interests: shared::kernel_abi::DEVICE_READY_TERMINAL,
                        observed_sequence: 0,
                        user_key: slot as u64,
                    }],
                    Deadline::new(100, 3),
                    Deadline::new(50, 3),
                )
                .unwrap()
            else {
                panic!("Device terminal is not yet published")
            };
            assert_eq!(
                waits.commit_wait(wait, Deadline::new(51, 3)),
                Ok(crate::wait::WaitCommit::Waiting)
            );
            *id = Some(wait);
        }
        let published = core::cell::Cell::new(false);
        let mut owner = DeviceGenerationOwner::new(
            BootGenerationId::new(1).unwrap(),
            DeviceGatewayOperationAuthority::from_floor_for_test(20).unwrap(),
            DeviceGatewaySession::new(BeginAfterPublication {
                published: &published,
                calls: 0,
                unknown_once: true,
            }),
            NoDmaControlPage,
        );
        let exit = ExitOperationId::new(70).unwrap();
        let before = waits.source_snapshot(source);
        assert_eq!(
            owner.begin_device_lifecycle_revoke(
                objects.devices_mut(),
                &mut waits,
                device,
                driver,
                exit,
                |preview| {
                    assert_eq!(
                        preview.wakes().as_slice(),
                        &[ids[0].unwrap(), ids[1].unwrap()]
                    );
                    Err::<(), _>(KernelStatus::StalePermit)
                },
                |(), _, _| panic!("rejected preview published")
            ),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(waits.source_snapshot(source), before);
        assert_eq!(waits.registration_count(), 2);
        assert_eq!(owner.gateway.transport.calls, 0);
        assert_eq!(
            objects
                .devices()
                .preflight_device_revoke_start(device, driver, exit),
            Ok(None)
        );
        let result = owner.begin_device_lifecycle_revoke(
            objects.devices_mut(),
            &mut waits,
            device,
            driver,
            exit,
            |preview| Ok(*preview.wakes()),
            |predicted, waits, wakes| {
                assert_eq!(wakes, &predicted);
                assert_eq!(wakes.as_slice(), &[ids[0].unwrap(), ids[1].unwrap()]);
                for id in wakes.as_slice() {
                    waits.take_result(*id).unwrap();
                }
                published.set(true);
            },
        );
        assert_eq!(result.err(), Some(KernelStatus::WouldBlock));
        assert!(published.get());
        assert_eq!(owner.gateway.transport.calls, 1);
        assert_eq!(
            waits.source_snapshot(source),
            Ok((u64::MAX, shared::kernel_abi::DEVICE_READY_TERMINAL))
        );
        assert_eq!(waits.registration_count(), 0);
        let retained = objects
            .devices()
            .preflight_device_revoke_start(device, driver, exit)
            .unwrap()
            .unwrap();
        assert_eq!(
            retained.operation.raw(),
            20,
            "rejected preview must not mint an operation"
        );
        let (request, wakes) = owner
            .begin_device_lifecycle_revoke(
                objects.devices_mut(),
                &mut waits,
                device,
                driver,
                exit,
                |preview| {
                    assert!(preview.wakes().as_slice().is_empty());
                    Ok(())
                },
                |(), _, wakes| assert!(wakes.as_slice().is_empty()),
            )
            .unwrap();
        assert_eq!(request, retained);
        assert!(wakes.as_slice().is_empty());
        assert_eq!(owner.gateway.transport.calls, 2);
    }

    #[test]
    fn active_seed_device_stop_uncertainty_retries_only_the_exact_original_journal() {
        struct StopTransport {
            reply: Option<(DeviceGatewayFunction, u64, bool)>,
            calls: std::vec::Vec<(DeviceGatewayFunction, [u64; 6])>,
        }
        impl DeviceGatewayTransport for StopTransport {
            fn call(&mut self, function: DeviceGatewayFunction, args: [u64; 6]) -> [u64; 8] {
                self.calls.push((function, args));
                let mut words = match function {
                    DeviceGatewayFunction::BeginRevoke => [0, args[0], args[1], 0, 0, 0, 0, 0],
                    DeviceGatewayFunction::QuiesceDevice
                    | DeviceGatewayFunction::StopAndReleaseDevice => {
                        [0, args[0], args[1], args[2], args[3], args[4], 0, 0]
                    }
                    _ => panic!("unexpected stop transport call"),
                };
                if let Some((stage, status, malformed)) = self.reply.take() {
                    assert_eq!(function, stage);
                    words[0] = status;
                    if status != 0 {
                        words[1..].fill(0);
                    }
                    if malformed {
                        words[7] = 1;
                    }
                }
                words
            }
        }
        let mut outcomes = std::vec::Vec::new();
        for stage in [
            DeviceGatewayFunction::BeginRevoke,
            DeviceGatewayFunction::QuiesceDevice,
            DeviceGatewayFunction::StopAndReleaseDevice,
        ] {
            for (status, malformed) in [
                (u64::MAX, false),
                (0, true),
                (DeviceGatewayStatus::ResetPending as u64, false),
            ] {
                if stage == DeviceGatewayFunction::BeginRevoke
                    && status == DeviceGatewayStatus::ResetPending as u64
                {
                    continue;
                }
                let (_life, mut objects, driver, device, _) = live_device_fixture();
                let exit = ExitOperationId::new(70).unwrap();
                let mut waits = WaitCore::<2, 2, 2>::new();
                let source = objects
                    .devices_mut()
                    .arm_interrupt_wait_source(&mut waits, device)
                    .unwrap();
                let mut owner = DeviceGenerationOwner::new(
                    BootGenerationId::new(1).unwrap(),
                    DeviceGatewayOperationAuthority::from_floor_for_test(20).unwrap(),
                    DeviceGatewaySession::new(StopTransport {
                        reply: None,
                        calls: std::vec::Vec::new(),
                    }),
                    NoDmaControlPage,
                );
                if stage != DeviceGatewayFunction::BeginRevoke {
                    owner
                        .begin_device_lifecycle_revoke(
                            objects.devices_mut(),
                            &mut waits,
                            device,
                            driver,
                            exit,
                            |_| Ok(()),
                            |(), _, _| {},
                        )
                        .unwrap();
                }
                if stage == DeviceGatewayFunction::StopAndReleaseDevice {
                    owner
                        .quiesce_device_lifecycle_revoke(
                            objects.devices_mut(),
                            device,
                            driver,
                            exit,
                        )
                        .unwrap();
                }
                owner.gateway.transport.reply = Some((stage, status, malformed));
                let progress =
                    |owner: &mut DeviceGenerationOwner<StopTransport, NoDmaControlPage>,
                     objects: &mut Objects,
                     waits: &mut WaitCore<2, 2, 2>| {
                        match stage {
                            DeviceGatewayFunction::BeginRevoke => owner
                                .begin_device_lifecycle_revoke(
                                    objects.devices_mut(),
                                    waits,
                                    device,
                                    driver,
                                    exit,
                                    |_| Ok(()),
                                    |(), _, _| {},
                                )
                                .map(|_| ()),
                            DeviceGatewayFunction::QuiesceDevice => owner
                                .quiesce_device_lifecycle_revoke(
                                    objects.devices_mut(),
                                    device,
                                    driver,
                                    exit,
                                ),
                            DeviceGatewayFunction::StopAndReleaseDevice => owner
                                .finish_device_lifecycle_revoke(
                                    objects.devices_mut(),
                                    waits,
                                    device,
                                    driver,
                                    exit,
                                ),
                            _ => unreachable!(),
                        }
                    };
                outcomes.push((
                    stage,
                    status,
                    malformed,
                    progress(&mut owner, &mut objects, &mut waits),
                ));
                let retained = objects
                    .devices()
                    .preflight_device_revoke_start(device, driver, exit)
                    .unwrap()
                    .unwrap();
                assert_eq!(retained.operation.raw(), 20);
                assert!(matches!(owner.transport_journal,
                    DeviceTransportJournal::Stop { request, begun }
                    if request == retained && begun == (stage != DeviceGatewayFunction::BeginRevoke)));
                assert_eq!(
                    waits.source_snapshot(source),
                    Ok((u64::MAX, shared::kernel_abi::DEVICE_READY_TERMINAL))
                );
                assert_eq!(
                    objects
                        .devices()
                        .device_is_quiesced(device, retained)
                        .unwrap(),
                    stage == DeviceGatewayFunction::StopAndReleaseDevice
                );
                assert!(objects
                    .devices_mut()
                    .finish_driver_revoke(driver, exit)
                    .is_err());
                // A known rejection must not become pending merely because Stop is retained.
                owner.gateway.transport.reply =
                    Some((stage, DeviceGatewayStatus::WrongState as u64, false));
                assert_eq!(
                    progress(&mut owner, &mut objects, &mut waits),
                    Err(KernelStatus::ProviderDead)
                );
                let attempted = owner.gateway.transport.calls.last().copied().unwrap();
                let calls = owner.gateway.transport.calls.len();
                let foreign = DeviceRevokeRequest {
                    operation: DeviceGatewayOperationId::new(21).unwrap(),
                    ..retained
                };
                let foreign_result = match stage {
                    DeviceGatewayFunction::BeginRevoke => {
                        DeviceRevokeGateway::begin(&mut owner, foreign)
                    }
                    DeviceGatewayFunction::QuiesceDevice => {
                        DeviceRevokeGateway::quiesce(&mut owner, foreign).map(|_| ())
                    }
                    DeviceGatewayFunction::StopAndReleaseDevice => {
                        DeviceRevokeGateway::stop_and_release(&mut owner, foreign).map(|_| ())
                    }
                    _ => unreachable!(),
                };
                assert_eq!(foreign_result, Err(KernelStatus::ProviderDead));
                assert_eq!(owner.gateway.transport.calls.len(), calls);
                owner.gateway.transport.reply =
                    Some((stage, DeviceGatewayStatus::ResetPending as u64, true));
                assert_eq!(
                    progress(&mut owner, &mut objects, &mut waits),
                    Err(KernelStatus::ProviderDead)
                );
                if stage == DeviceGatewayFunction::BeginRevoke {
                    owner.gateway.transport.reply =
                        Some((stage, DeviceGatewayStatus::ResetPending as u64, false));
                    assert_eq!(
                        progress(&mut owner, &mut objects, &mut waits),
                        Err(KernelStatus::ProviderDead)
                    );
                }
                progress(&mut owner, &mut objects, &mut waits).unwrap();
                assert_eq!(
                    owner.gateway.transport.calls.last().copied(),
                    Some(attempted)
                );
                if stage == DeviceGatewayFunction::BeginRevoke {
                    owner
                        .quiesce_device_lifecycle_revoke(
                            objects.devices_mut(),
                            device,
                            driver,
                            exit,
                        )
                        .unwrap();
                }
                if stage != DeviceGatewayFunction::StopAndReleaseDevice {
                    owner
                        .finish_device_lifecycle_revoke(
                            objects.devices_mut(),
                            &mut waits,
                            device,
                            driver,
                            exit,
                        )
                        .unwrap();
                }
                assert!(matches!(
                    owner.transport_journal,
                    DeviceTransportJournal::Idle
                ));
                assert_eq!(
                    objects
                        .devices_mut()
                        .finish_driver_revoke(driver, exit)
                        .unwrap()
                        .device_count(),
                    1
                );
                assert_eq!(
                    waits.source_snapshot(source),
                    Err(KernelStatus::StaleHandle)
                );
            }
        }
        assert!(
            outcomes
                .iter()
                .all(|(_, _, _, result)| *result == Err(KernelStatus::WouldBlock)),
            "uncertain exact Stop replies: {outcomes:?}"
        );
    }

    #[test]
    fn retained_stop_precedes_later_lower_driver_without_foreign_effects() {
        struct StopTransport {
            pending_once: Option<DeviceGatewayFunction>,
            calls: std::vec::Vec<(DeviceGatewayFunction, [u64; 6])>,
        }
        impl DeviceGatewayTransport for StopTransport {
            fn call(&mut self, function: DeviceGatewayFunction, args: [u64; 6]) -> [u64; 8] {
                self.calls.push((function, args));
                if self.pending_once == Some(function) {
                    self.pending_once = None;
                    return [
                        if function == DeviceGatewayFunction::BeginRevoke {
                            u64::MAX
                        } else {
                            DeviceGatewayStatus::ResetPending as u64
                        },
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                    ];
                }
                match function {
                    DeviceGatewayFunction::BeginRevoke => [0, args[0], args[1], 0, 0, 0, 0, 0],
                    DeviceGatewayFunction::QuiesceDevice
                    | DeviceGatewayFunction::StopAndReleaseDevice => {
                        [0, args[0], args[1], args[2], args[3], args[4], 0, 0]
                    }
                    _ => panic!("unexpected private function"),
                }
            }
        }
        for stage in [
            DeviceGatewayFunction::BeginRevoke,
            DeviceGatewayFunction::QuiesceDevice,
            DeviceGatewayFunction::StopAndReleaseDevice,
        ] {
            let (mut life, mut objects, driver_b, device_b, _) = live_device_fixture();
            let (driver_a, device_a) = second_live_driver_device(&mut life, &mut objects);
            assert!(driver_b.slot < driver_a.slot && device_b.slot < device_a.slot);
            let exit_a = ExitOperationId::new(70).unwrap();
            let exit_b = ExitOperationId::new(71).unwrap();
            let mut waits = WaitCore::<2, 2, 2>::new();
            let source_b = objects
                .devices_mut()
                .arm_interrupt_wait_source(&mut waits, device_b)
                .unwrap();
            let source_a = objects
                .devices_mut()
                .arm_interrupt_wait_source(&mut waits, device_a)
                .unwrap();
            let mut slot = DeviceGenerationOwnerSlot::Live(DeviceGenerationOwner::new(
                BootGenerationId::new(1).unwrap(),
                DeviceGatewayOperationAuthority::from_floor_for_test(20).unwrap(),
                DeviceGatewaySession::new(StopTransport {
                    pending_once: Some(stage),
                    calls: std::vec::Vec::new(),
                }),
                NoDmaControlPage,
            ));
            let begin = |slot: &mut DeviceGenerationOwnerSlot<StopTransport, NoDmaControlPage>,
                         objects: &mut Objects,
                         waits: &mut WaitCore<2, 2, 2>,
                         device,
                         driver,
                         exit| {
                slot.get_mut()
                    .unwrap()
                    .begin_device_lifecycle_revoke(
                        objects.devices_mut(),
                        waits,
                        device,
                        driver,
                        exit,
                        |_| Ok(()),
                        |(), _, _| {},
                    )
                    .map(|_| ())
            };
            if stage != DeviceGatewayFunction::BeginRevoke {
                begin(
                    &mut slot,
                    &mut objects,
                    &mut waits,
                    device_a,
                    driver_a,
                    exit_a,
                )
                .unwrap();
            }
            if stage == DeviceGatewayFunction::StopAndReleaseDevice {
                slot.get_mut()
                    .unwrap()
                    .quiesce_device_lifecycle_revoke(objects.devices_mut(), device_a, driver_a, exit_a)
                    .unwrap();
            }
            let result = match stage {
                DeviceGatewayFunction::BeginRevoke => begin(
                    &mut slot,
                    &mut objects,
                    &mut waits,
                    device_a,
                    driver_a,
                    exit_a,
                ),
                DeviceGatewayFunction::QuiesceDevice => slot
                    .get_mut()
                    .unwrap()
                    .quiesce_device_lifecycle_revoke(objects.devices_mut(), device_a, driver_a, exit_a),
                DeviceGatewayFunction::StopAndReleaseDevice => {
                    slot.get_mut().unwrap().finish_device_lifecycle_revoke(
                        objects.devices_mut(),
                        &mut waits,
                        device_a,
                        driver_a,
                        exit_a,
                    )
                }
                _ => unreachable!(),
            };
            assert_eq!(result, Err(KernelStatus::WouldBlock));
            let retained = slot.retained_stop().unwrap();
            assert_eq!(retained.0.device, device_a);
            assert_eq!(retained.0.operation.raw(), 20);
            assert_eq!(retained.1, stage != DeviceGatewayFunction::BeginRevoke);
            // Finite later-loss boundary inputs ordered like the ledger's canonical root scan.
            // Original Life/D90/IPC admission remains in the production caller.
            let mut recovered = None;
            for (driver, exit) in [(driver_b, exit_b), (driver_a, exit_a)] {
                if let Some(target) = slot
                    .preflight_retained_stop(objects.devices(), driver, exit)
                    .unwrap()
                {
                    recovered = Some((driver, exit, target));
                    break;
                }
            }
            assert_eq!(
                recovered,
                Some((
                    driver_a,
                    exit_a,
                    (
                        device_a,
                        stage == DeviceGatewayFunction::StopAndReleaseDevice
                    )
                ))
            );
            assert!(slot
                .preflight_retained_stop(objects.devices(), driver_a, exit_b)
                .is_err());
            assert_eq!(
                objects
                    .devices()
                    .preflight_device_revoke_start(device_b, driver_b, exit_b),
                Ok(None)
            );
            assert_eq!(waits.source_snapshot(source_b), Ok((0, 0)));
            let calls = slot.get_mut().unwrap().gateway.transport.calls.len();
            let previews = core::cell::Cell::new(0);
            let published = core::cell::Cell::new(0);
            assert_eq!(
                slot.get_mut().unwrap().begin_device_lifecycle_revoke(
                    objects.devices_mut(),
                    &mut waits,
                    device_b,
                    driver_b,
                    exit_b,
                    |_| {
                        previews.set(previews.get() + 1);
                        Ok(())
                    },
                    |(), _, _| published.set(published.get() + 1)
                ),
                Err(KernelStatus::ProviderDead)
            );
            assert_eq!(
                (
                    previews.get(),
                    published.get(),
                    waits.source_snapshot(source_b),
                    objects
                        .devices()
                        .preflight_device_revoke_start(device_b, driver_b, exit_b)
                ),
                (0, 0, Ok((0, 0)), Ok(None)),
                "foreign Begin must reject before callbacks, terminal or revoke commit"
            );
            assert_eq!(slot.get_mut().unwrap().gateway.transport.calls.len(), calls);
            assert_eq!(slot.retained_stop(), Some(retained));
            assert_eq!(
                objects
                    .devices()
                    .preflight_device_revoke_start(device_b, driver_b, exit_b),
                Ok(None)
            );
            assert_eq!(waits.source_snapshot(source_b), Ok((0, 0)));
            if !retained.1 {
                begin(
                    &mut slot,
                    &mut objects,
                    &mut waits,
                    device_a,
                    driver_a,
                    exit_a,
                )
                .unwrap();
            }
            if stage != DeviceGatewayFunction::StopAndReleaseDevice {
                slot.get_mut()
                    .unwrap()
                    .quiesce_device_lifecycle_revoke(objects.devices_mut(), device_a, driver_a, exit_a)
                    .unwrap();
            }
            slot.get_mut()
                .unwrap()
                .finish_device_lifecycle_revoke(
                    objects.devices_mut(),
                    &mut waits,
                    device_a,
                    driver_a,
                    exit_a,
                )
                .unwrap();
            assert_eq!(slot.retained_stop(), None);
            assert_eq!(
                waits.source_snapshot(source_a),
                Err(KernelStatus::StaleHandle)
            );
            begin(
                &mut slot,
                &mut objects,
                &mut waits,
                device_b,
                driver_b,
                exit_b,
            )
            .unwrap();
            assert_eq!(
                slot.retained_stop().unwrap().0.operation.raw(),
                21,
                "foreign rejection must not consume the operation namespace"
            );
            slot.get_mut()
                .unwrap()
                .quiesce_device_lifecycle_revoke(objects.devices_mut(), device_b, driver_b, exit_b)
                .unwrap();
            slot.get_mut()
                .unwrap()
                .finish_device_lifecycle_revoke(
                    objects.devices_mut(),
                    &mut waits,
                    device_b,
                    driver_b,
                    exit_b,
                )
                .unwrap();
            assert_eq!(slot.retained_stop(), None);
            assert_eq!(
                waits.source_snapshot(source_b),
                Err(KernelStatus::StaleHandle)
            );
        }
    }

    #[test]
    fn stop_pending_masks_independent_irq_until_original_journal_is_consumed() {
        use crate::formal_runtime::{
            formal_active_sie_mask_from_blocked, formal_resumable_idle_sie_mask_from_blocked,
        };

        struct StopAndInterruptTransport {
            wire: InterruptWireTransport,
            pending_once: Option<DeviceGatewayFunction>,
        }
        impl DeviceGatewayTransport for StopAndInterruptTransport {
            fn call(&mut self, function: DeviceGatewayFunction, args: [u64; 6]) -> [u64; 8] {
                if self.pending_once == Some(function) {
                    self.pending_once = None;
                    return [
                        if function == DeviceGatewayFunction::BeginRevoke {
                            u64::MAX
                        } else {
                            DeviceGatewayStatus::ResetPending as u64
                        },
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                        0,
                    ];
                }
                if function == DeviceGatewayFunction::QuiesceDevice {
                    assert_eq!(args[5], 0);
                    return [0, args[0], args[1], args[2], args[3], args[4], 0, 0];
                }
                self.wire.call(function, args)
            }
        }

        for stage in [
            DeviceGatewayFunction::BeginRevoke,
            DeviceGatewayFunction::QuiesceDevice,
            DeviceGatewayFunction::StopAndReleaseDevice,
        ] {
            let (life, mut objects, driver, device_a, _) = live_device_fixture();
            let fact = life.start_fact(driver).unwrap();
            let physical_b = PhysicalDeviceId::new(2, 1).unwrap();
            let lease_b = DeviceLeaseId::new(2, 1).unwrap();
            let grant_b = PhysicalDeviceLeaseGrant::new(
                physical_b,
                lease_b,
                7,
                11,
                DeviceClass::Block,
                DmaIsolation::NoIommuBounce,
                WorkspaceResourceIdentity::new(2, 1).unwrap(),
                1,
                [
                    DeviceWindowGrant::new(0, 2, true).unwrap(),
                    DeviceWindowGrant::unused(),
                    DeviceWindowGrant::unused(),
                    DeviceWindowGrant::unused(),
                ],
            )
            .unwrap();
            let device_b = objects
                .mint_device(
                    DeviceLeaseReceipt::from_gateway_grant(
                        grant_b,
                        driver,
                        fact.lifecycle_epoch,
                        fact.context.workspace.workspace,
                        fact.address_space,
                        1,
                        RevocationStamp::new(9, 1),
                    )
                    .unwrap(),
                )
                .unwrap();
            let binding_b = objects.devices().binding(device_b).unwrap();
            let mut waits = WaitCore::<2, 2, 2>::new();
            let source_a = objects
                .devices_mut()
                .arm_interrupt_wait_source(&mut waits, device_a)
                .unwrap();
            let source_b = objects
                .devices_mut()
                .arm_interrupt_wait_source(&mut waits, device_b)
                .unwrap();
            let claim_b = DeviceInterruptClaimGrant::new(
                DeviceInterruptRouteId::new(2, 1).unwrap(),
                physical_b,
                lease_b,
                7,
                9,
                1,
            )
            .unwrap();
            let mut slot = DeviceGenerationOwnerSlot::Live(DeviceGenerationOwner::new(
                BootGenerationId::new(1).unwrap(),
                DeviceGatewayOperationAuthority::from_floor_for_test(20).unwrap(),
                DeviceGatewaySession::new(StopAndInterruptTransport {
                    wire: InterruptWireTransport {
                        pending: Some(claim_b),
                        completed: None,
                        revoke: None,
                        corrupt_read_once: false,
                        reject_complete_once: false,
                        corrupt_complete_once: false,
                        corrupt_stop_once: false,
                        reads: 0,
                        completions: 0,
                        stops: 0,
                    },
                    pending_once: Some(stage),
                }),
                NoDmaControlPage,
            ));
            assert!(!slot.interrupts_blocked(objects.devices().has_pending_interrupt()));
            let exit = ExitOperationId::new(70).unwrap();
            let begin =
                |owner: &mut DeviceGenerationOwner<StopAndInterruptTransport, NoDmaControlPage>,
                 objects: &mut Objects,
                 waits: &mut WaitCore<2, 2, 2>| {
                    owner
                        .begin_device_lifecycle_revoke(
                            objects.devices_mut(),
                            waits,
                            device_a,
                            driver,
                            exit,
                            |_| Ok(()),
                            |(), _, _| {},
                        )
                        .map(|_| ())
                };
            if stage != DeviceGatewayFunction::BeginRevoke {
                begin(slot.get_mut().unwrap(), &mut objects, &mut waits).unwrap();
            }
            if stage == DeviceGatewayFunction::StopAndReleaseDevice {
                slot.get_mut()
                    .unwrap()
                    .quiesce_device_lifecycle_revoke(objects.devices_mut(), device_a, driver, exit)
                    .unwrap();
            }
            let result = match stage {
                DeviceGatewayFunction::BeginRevoke => {
                    begin(slot.get_mut().unwrap(), &mut objects, &mut waits)
                }
                DeviceGatewayFunction::QuiesceDevice => slot
                    .get_mut()
                    .unwrap()
                    .quiesce_device_lifecycle_revoke(objects.devices_mut(), device_a, driver, exit),
                DeviceGatewayFunction::StopAndReleaseDevice => {
                    slot.get_mut().unwrap().finish_device_lifecycle_revoke(
                        objects.devices_mut(),
                        &mut waits,
                        device_a,
                        driver,
                        exit,
                    )
                }
                _ => unreachable!(),
            };
            assert_eq!(result, Err(KernelStatus::WouldBlock));
            assert!(!objects.devices().has_pending_interrupt());
            assert_eq!(waits.next_deadline(), Ok(None));
            let blocked = slot.interrupts_blocked(objects.devices().has_pending_interrupt());
            assert_eq!(
                formal_active_sie_mask_from_blocked(blocked),
                0,
                "pending stage {stage:?}"
            );
            assert_eq!(formal_resumable_idle_sie_mask_from_blocked(blocked), 1 << 5);
            let retained = objects
                .devices()
                .preflight_device_revoke_start(device_a, driver, exit)
                .unwrap()
                .unwrap();
            assert_eq!(retained.operation.raw(), 20);
            // The mask prevents native ingress; the original foreign-operation gate remains strict.
            assert_eq!(
                slot.get_mut().unwrap().read_interrupt_claim(),
                Err(KernelStatus::ProviderDead)
            );
            assert_eq!(slot.get_mut().unwrap().gateway.transport.wire.reads, 0);
            assert_eq!(objects.devices().binding(device_b), Ok(binding_b));
            assert_eq!(waits.source_snapshot(source_b), Ok((0, 0)));
            if stage == DeviceGatewayFunction::BeginRevoke {
                begin(slot.get_mut().unwrap(), &mut objects, &mut waits).unwrap();
            }
            if stage != DeviceGatewayFunction::StopAndReleaseDevice {
                slot.get_mut()
                    .unwrap()
                    .quiesce_device_lifecycle_revoke(objects.devices_mut(), device_a, driver, exit)
                    .unwrap();
            }
            slot.get_mut()
                .unwrap()
                .finish_device_lifecycle_revoke(
                    objects.devices_mut(),
                    &mut waits,
                    device_a,
                    driver,
                    exit,
                )
                .unwrap();
            assert_eq!(
                waits.source_snapshot(source_a),
                Err(KernelStatus::StaleHandle)
            );
            assert!(!slot.interrupts_blocked(objects.devices().has_pending_interrupt()));
            assert_eq!(formal_active_sie_mask_from_blocked(false), 1 << 9);
            let delivery =
                publish_device_interrupt(slot.get_mut().unwrap(), objects.devices_mut(), &mut waits)
                    .unwrap()
                    .unwrap();
            assert_eq!(delivery.device, device_b);
            assert_eq!(
                objects.devices().pending_interrupt_claim(device_b, 1),
                Ok(claim_b)
            );
            assert_eq!(waits.source_snapshot(source_b), Ok((1, 1)));
            assert_eq!(
                formal_active_sie_mask_from_blocked(
                    slot.interrupts_blocked(objects.devices().has_pending_interrupt())
                ),
                0
            );
            let ack = objects
                .devices()
                .preflight_interrupt_ack(&waits, device_b, claim_b)
                .unwrap();
            slot.get_mut()
                .unwrap()
                .complete_interrupt_claim(claim_b)
                .unwrap();
            objects.devices_mut().commit_interrupt_ack(&mut waits, ack);
            slot.get_mut()
                .unwrap()
                .commit_finish_interrupt_completion(claim_b);
            assert!(!slot.interrupts_blocked(objects.devices().has_pending_interrupt()));
            assert_eq!(objects.devices().binding(device_b), Ok(binding_b));
            assert_eq!(slot.get_mut().unwrap().gateway.transport.wire.reads, 1);
            assert_eq!(
                slot.get_mut().unwrap().gateway.transport.wire.completions,
                1
            );
        }
    }

    #[test]
    fn interrupt_claim_wait_and_ack_share_one_recoverable_sequence() {
        let (life, mut objects, driver, device, lease) = live_device_fixture();
        let mut waits = WaitCore::<2, 2, 2>::new();
        let source = objects
            .devices_mut()
            .arm_interrupt_wait_source(&mut waits, device)
            .unwrap();
        assert_eq!(
            objects.devices().interrupt_wait_source(
                device,
                Rights::NONE,
                shared::kernel_abi::DEVICE_READY_INTERRUPT_PENDING,
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            objects.devices().interrupt_wait_source(
                device,
                crate::device::DEVICE_CONTROL,
                shared::kernel_abi::DEVICE_READY_INTERRUPT_PENDING,
            ),
            Ok(source)
        );

        let physical = objects.devices().binding(device).unwrap().physical_device;
        let claim = DeviceInterruptClaimGrant::new(
            DeviceInterruptRouteId::new(1, 1).unwrap(),
            physical,
            lease,
            7,
            9,
            1,
        )
        .unwrap();
        let transport = InterruptWireTransport {
            pending: Some(claim),
            completed: None,
            revoke: None,
            corrupt_read_once: true,
            reject_complete_once: true,
            corrupt_complete_once: true,
            corrupt_stop_once: true,
            reads: 0,
            completions: 0,
            stops: 0,
        };
        let mut owner = DeviceGenerationOwner::new(
            BootGenerationId::new(1).unwrap(),
            DeviceGatewayOperationAuthority::from_floor_for_test(20).unwrap(),
            DeviceGatewaySession::new(transport),
            NoDmaControlPage,
        );
        let mut ack_table = HandleTable::<1>::new();
        let ack_handle = ack_table
            .issue(
                device,
                GrantCeiling::new(
                    GrantBounds::new(Rights::NONE, Deadline::new(1, 3), 0, 0),
                    RevocationStamp::new(999, 999),
                ),
            )
            .unwrap();
        let ack_request = CapInvokeRequest {
            target: ack_handle,
            control: shared::kernel_abi::CapInvokeControl::new(
                DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT,
                InvokeMode::Blocking,
                1,
                0,
            )
            .unwrap(),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [1, 0],
            descriptor: RawHandle::INVALID,
        };

        assert!(matches!(
            publish_device_interrupt(&mut owner, objects.devices_mut(), &mut waits),
            Err(KernelStatus::ProviderDead)
        ));
        assert_eq!(waits.source_snapshot(source), Ok((0, 0)));
        let prepared =
            preflight_device_interrupt_publication(&mut owner, objects.devices(), &waits)
                .unwrap()
                .unwrap();
        assert_eq!(waits.source_snapshot(source), Ok((0, 0)));
        assert!(!objects.devices().has_pending_interrupt());
        let delivery = objects
            .devices_mut()
            .commit_interrupt_publication(&mut waits, prepared);
        assert_eq!(delivery.device, device);
        assert_eq!(delivery.source, source);
        assert!(!delivery.already_published);
        assert!(delivery.wakes.as_slice().is_empty());
        assert_eq!(waits.source_snapshot(source), Ok((1, 1)));
        assert!(objects.devices().has_pending_interrupt());
        assert_eq!(owner.gateway.transport.reads, 2);
        assert!(matches!(
            owner.transport_journal,
            DeviceTransportJournal::InterruptRead { claim: Some(found) } if found == claim
        ));
        let local_retry =
            preflight_device_interrupt_publication(&mut owner, objects.devices(), &waits)
                .unwrap()
                .unwrap();
        let local_replay = objects
            .devices_mut()
            .commit_interrupt_publication(&mut waits, local_retry);
        assert!(local_replay.already_published);
        assert!(local_replay.wakes.as_slice().is_empty());
        assert_eq!(owner.gateway.transport.reads, 2);
        owner.commit_finish_interrupt_delivery(claim);

        let replay = publish_device_interrupt(&mut owner, objects.devices_mut(), &mut waits)
            .unwrap()
            .unwrap();
        assert!(replay.already_published);
        assert!(replay.wakes.as_slice().is_empty());
        assert_eq!(waits.source_snapshot(source), Ok((1, 1)));
        assert_eq!(
            objects.devices().pending_interrupt_claim(device, 2),
            Err(KernelStatus::StalePermit)
        );
        let completions_before_rejects = owner.gateway.transport.completions;
        for (caller, request) in [
            (
                ObjectRef::new(HandleType::Process, 1, 1).unwrap(),
                ack_request,
            ),
            (
                driver,
                CapInvokeRequest {
                    target: RawHandle::INVALID,
                    ..ack_request
                },
            ),
            (
                driver,
                CapInvokeRequest {
                    inline_words: [2, 0],
                    ..ack_request
                },
            ),
        ] {
            assert_ne!(
                owner
                    .dispatch_acknowledge_interrupt(
                        &life,
                        caller,
                        &ack_table,
                        &mut objects,
                        &mut waits,
                        request,
                    )
                    .words[0],
                KernelStatus::Success as u64
            );
            assert_eq!(
                owner.gateway.transport.completions,
                completions_before_rejects
            );
            assert_eq!(waits.source_snapshot(source), Ok((1, 1)));
        }

        assert_eq!(
            owner
                .dispatch_acknowledge_interrupt(
                    &life,
                    driver,
                    &ack_table,
                    &mut objects,
                    &mut waits,
                    ack_request,
                )
                .words,
            [KernelStatus::OperationDenied as u64, 0, 0, 0]
        );
        assert!(matches!(
            owner.transport_journal,
            DeviceTransportJournal::InterruptCompletion { claim: found } if found == claim
        ));
        let reads_before_completion = owner.gateway.transport.reads;
        assert_eq!(
            owner.read_interrupt_claim(),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(owner.gateway.transport.reads, reads_before_completion);
        assert_eq!(waits.source_snapshot(source), Ok((1, 1)));
        assert_eq!(
            owner
                .dispatch_acknowledge_interrupt(
                    &life,
                    driver,
                    &ack_table,
                    &mut objects,
                    &mut waits,
                    ack_request,
                )
                .words,
            [KernelStatus::ProviderDead as u64, 0, 0, 0]
        );
        assert!(matches!(
            owner.transport_journal,
            DeviceTransportJournal::InterruptCompletion { claim: found } if found == claim
        ));
        assert_eq!(waits.source_snapshot(source), Ok((1, 1)));
        let prepared_local_ack = objects
            .devices()
            .preflight_interrupt_ack(&waits, device, claim)
            .unwrap();
        owner.complete_interrupt_claim(claim).unwrap();
        let reads_after_physical_completion = owner.gateway.transport.reads;
        assert_eq!(
            owner.read_interrupt_claim(),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(
            owner.gateway.transport.reads,
            reads_after_physical_completion
        );
        assert_eq!(waits.source_snapshot(source), Ok((1, 1)));
        assert_eq!(
            objects.devices().pending_interrupt_claim(device, 1),
            Ok(claim)
        );
        objects
            .devices_mut()
            .commit_interrupt_ack(&mut waits, prepared_local_ack);
        owner.commit_finish_interrupt_completion(claim);
        assert_eq!(waits.source_snapshot(source), Ok((1, 0)));
        assert!(!objects.devices().has_pending_interrupt());
        assert_eq!(owner.gateway.transport.completions, 3);

        let next = DeviceInterruptClaimGrant::new(claim.route(), physical, lease, 7, 9, 2).unwrap();
        owner.gateway.transport.pending = Some(next);
        let delivery = publish_device_interrupt(&mut owner, objects.devices_mut(), &mut waits)
            .unwrap()
            .unwrap();
        assert_eq!(delivery.device, device);
        assert_eq!(waits.source_snapshot(source), Ok((2, 1)));
        assert!(objects.devices().has_pending_interrupt());
        let completions_before_stale_ack = owner.gateway.transport.completions;
        assert_eq!(
            acknowledge_device_interrupt(&mut owner, objects.devices_mut(), &mut waits, device, 1,),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            owner.gateway.transport.completions,
            completions_before_stale_ack
        );
        assert_eq!(waits.source_snapshot(source), Ok((2, 1)));
        let ack_request_n2 = CapInvokeRequest {
            inline_words: [2, 0],
            ..ack_request
        };
        assert_eq!(
            owner
                .dispatch_acknowledge_interrupt(
                    &life,
                    driver,
                    &ack_table,
                    &mut objects,
                    &mut waits,
                    ack_request_n2,
                )
                .words,
            [KernelStatus::Success as u64, 2, 0, 0]
        );
        assert_eq!(waits.source_snapshot(source), Ok((2, 0)));
        assert!(!objects.devices().has_pending_interrupt());

        let terminal_claim =
            DeviceInterruptClaimGrant::new(claim.route(), physical, lease, 7, 9, 3).unwrap();
        owner.gateway.transport.pending = Some(terminal_claim);
        let delivery = publish_device_interrupt(&mut owner, objects.devices_mut(), &mut waits)
            .unwrap()
            .unwrap();
        assert_eq!(delivery.device, device);
        assert_eq!(waits.source_snapshot(source), Ok((3, 1)));
        assert!(objects.devices().has_pending_interrupt());

        let exit = ExitOperationId::new(70).unwrap();
        let (request, wakes) = owner
            .begin_device_lifecycle_revoke(
                objects.devices_mut(),
                &mut waits,
                device,
                driver,
                exit,
                |_| Ok(()),
                |(), _, _| {},
            )
            .unwrap();
        assert_eq!(request.operation.raw(), 20);
        assert!(wakes.as_slice().is_empty());
        assert_eq!(
            waits.source_snapshot(source),
            Ok((u64::MAX, shared::kernel_abi::DEVICE_READY_TERMINAL))
        );
        assert_eq!(
            acknowledge_device_interrupt(&mut owner, objects.devices_mut(), &mut waits, device, 3),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(
            owner.finish_device_lifecycle_revoke(
                objects.devices_mut(),
                &mut waits,
                device,
                driver,
                exit,
            ),
            Err(KernelStatus::WouldBlock)
        );
        assert_eq!(
            waits.source_snapshot(source),
            Ok((u64::MAX, shared::kernel_abi::DEVICE_READY_TERMINAL))
        );
        owner
            .finish_device_lifecycle_revoke(objects.devices_mut(), &mut waits, device, driver, exit)
            .unwrap();
        assert_eq!(
            waits.source_snapshot(source),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(owner.gateway.transport.stops, 2);
        assert_eq!(
            objects
                .devices_mut()
                .finish_driver_revoke(driver, exit)
                .unwrap()
                .device_count(),
            1
        );
    }

    #[test]
    fn interrupt_completion_blocks_next_claim_until_local_ack_tail_finishes() {
        let (_life, mut objects, _driver, device, lease) = live_device_fixture();
        let mut waits = WaitCore::<2, 2, 2>::new();
        let source = objects
            .devices_mut()
            .arm_interrupt_wait_source(&mut waits, device)
            .unwrap();
        let physical = objects.devices().binding(device).unwrap().physical_device;
        let first = DeviceInterruptClaimGrant::new(
            DeviceInterruptRouteId::new(1, 1).unwrap(),
            physical,
            lease,
            7,
            9,
            1,
        )
        .unwrap();
        let transport = InterruptWireTransport {
            pending: Some(first),
            completed: None,
            revoke: None,
            corrupt_read_once: false,
            reject_complete_once: false,
            corrupt_complete_once: false,
            corrupt_stop_once: false,
            reads: 0,
            completions: 0,
            stops: 0,
        };
        let mut owner = DeviceGenerationOwner::new(
            BootGenerationId::new(1).unwrap(),
            DeviceGatewayOperationAuthority::from_floor_for_test(20).unwrap(),
            DeviceGatewaySession::new(transport),
            NoDmaControlPage,
        );
        publish_device_interrupt(&mut owner, objects.devices_mut(), &mut waits)
            .unwrap()
            .unwrap();
        assert_eq!(waits.source_snapshot(source), Ok((1, 1)));

        let prepared = objects
            .devices()
            .preflight_interrupt_ack(&waits, device, first)
            .unwrap();
        owner.complete_interrupt_claim(first).unwrap();
        assert!(matches!(
            owner.transport_journal,
            DeviceTransportJournal::InterruptCompletion { claim } if claim == first
        ));
        let second =
            DeviceInterruptClaimGrant::new(first.route(), physical, lease, 7, 9, 2).unwrap();
        owner.gateway.transport.pending = Some(second);
        let reads_before = owner.gateway.transport.reads;
        assert_eq!(
            owner.read_interrupt_claim(),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(owner.gateway.transport.reads, reads_before);
        assert_eq!(waits.source_snapshot(source), Ok((1, 1)));
        assert_eq!(
            objects.devices().pending_interrupt_claim(device, 1),
            Ok(first)
        );

        objects
            .devices_mut()
            .commit_interrupt_ack(&mut waits, prepared);
        owner.commit_finish_interrupt_completion(first);
        assert_eq!(waits.source_snapshot(source), Ok((1, 0)));
        let prepared =
            preflight_device_interrupt_publication(&mut owner, objects.devices(), &waits)
                .unwrap()
                .unwrap();
        assert_eq!(owner.gateway.transport.reads, reads_before + 1);
        let delivered = objects
            .devices_mut()
            .commit_interrupt_publication(&mut waits, prepared);
        assert_eq!(delivered.device, device);
        assert!(!delivered.already_published);
        owner.commit_finish_interrupt_delivery(second);
        assert_eq!(waits.source_snapshot(source), Ok((2, 1)));
    }

    struct FakeRevokeGateway {
        request: Option<DeviceRevokeRequest>,
        fail_begin_once: bool,
        fail_stop_once: bool,
        quarantined: bool,
    }

    struct QuiesceWireTransport {
        request: Option<DeviceRevokeRequest>,
        calls: usize,
        bad_quiesce_once: bool,
        mmio_unmap: Option<(u64, u64)>,
        fail_unmap_once: bool,
    }

    impl DeviceGatewayTransport for QuiesceWireTransport {
        fn call(&mut self, function: DeviceGatewayFunction, args: [u64; 6]) -> [u64; 8] {
            self.calls += 1;
            match function {
                DeviceGatewayFunction::BeginRevoke => {
                    let lease = DeviceLeaseId::from_packed(args[0]).unwrap();
                    let operation = DeviceGatewayOperationId::new(args[1]).unwrap();
                    self.request = Some(DeviceRevokeRequest {
                        device: ObjectRef {
                            kind: HandleType::Device,
                            slot: 0,
                            generation: 1,
                        },
                        physical_device: PhysicalDeviceId::new(1, 1).unwrap(),
                        lease,
                        lease_epoch: 7,
                        resource_revision: 11,
                        operation,
                    });
                    [
                        DeviceGatewayStatus::Success as u64,
                        args[0],
                        args[1],
                        0,
                        0,
                        0,
                        0,
                        0,
                    ]
                }
                DeviceGatewayFunction::QuiesceDevice => {
                    let mut words = [
                        DeviceGatewayStatus::Success as u64,
                        args[0],
                        args[1],
                        args[2],
                        args[3],
                        args[4],
                        0,
                        0,
                    ];
                    if core::mem::take(&mut self.bad_quiesce_once) {
                        words[7] = 1;
                    }
                    words
                }
                DeviceGatewayFunction::UnmapMmio => {
                    let key = (args[0], args[1]);
                    if let Some(saved) = self.mmio_unmap {
                        assert_eq!(saved, key);
                    }
                    self.mmio_unmap = Some(key);
                    if core::mem::take(&mut self.fail_unmap_once) {
                        return [DeviceGatewayStatus::WrongState as u64, 0, 0, 0, 0, 0, 0, 0];
                    }
                    let request = self.request.unwrap();
                    [
                        0,
                        args[0],
                        request.lease.packed(),
                        request.lease_epoch,
                        20,
                        args[1],
                        0,
                        0,
                    ]
                }
                DeviceGatewayFunction::ReleaseMmio => [0; 8],
                _ => [DeviceGatewayStatus::WrongState as u64, 0, 0, 0, 0, 0, 0, 0],
            }
        }
    }

    impl DeviceRevokeGateway for FakeRevokeGateway {
        fn begin(&mut self, request: DeviceRevokeRequest) -> Result<(), KernelStatus> {
            match self.request {
                None => self.request = Some(request),
                Some(found) if found == request => {}
                Some(_) => return Err(KernelStatus::StalePermit),
            }
            if self.fail_begin_once {
                self.fail_begin_once = false;
                Err(KernelStatus::ProviderDead)
            } else {
                Ok(())
            }
        }

        fn quiesce(
            &mut self,
            request: DeviceRevokeRequest,
        ) -> Result<PhysicalDeviceQuiescedGrant, KernelStatus> {
            if self.request != Some(request) {
                return Err(KernelStatus::StalePermit);
            }
            PhysicalDeviceQuiescedGrant::new(
                request.physical_device,
                request.lease,
                request.lease_epoch,
                request.resource_revision,
                request.operation,
            )
            .ok_or(KernelStatus::InvalidDescriptor)
        }

        fn commit_quiesced(&mut self, request: DeviceRevokeRequest) {
            assert_eq!(self.request, Some(request));
        }

        fn stop_and_release(
            &mut self,
            request: DeviceRevokeRequest,
        ) -> Result<PhysicalDeviceReleasedGrant, KernelStatus> {
            if self.request != Some(request) {
                return Err(KernelStatus::StalePermit);
            }
            if self.fail_stop_once {
                self.fail_stop_once = false;
                return Err(KernelStatus::ProviderDead);
            }
            PhysicalDeviceStoppedGrant::new(
                request.physical_device,
                request.lease,
                request.lease_epoch,
                request.resource_revision,
                request.operation,
            )
            .map(PhysicalDeviceReleasedGrant::new)
            .ok_or(KernelStatus::InvalidDescriptor)
        }

        fn commit_finished(&mut self, request: DeviceRevokeRequest) {
            assert_eq!(self.request, Some(request));
        }

        fn quarantine(&mut self, request: DeviceRevokeRequest) {
            assert_eq!(self.request, Some(request));
            self.quarantined = true;
        }
    }

    #[test]
    fn lifecycle_quiesce_persists_fact_and_retries_without_transport() {
        let (mut life, mut objects, driver, device, lease) = live_device_fixture();
        let mut aperture = FakeApertureGateway::new(lease);
        let mut map_operations = DeviceGatewayOperationAuthority::from_floor_for_test(20).unwrap();
        let mmio = mmio_request(&mut life, driver);
        let attachment = map_device_mmio(
            &mut aperture,
            &mut life,
            &mut objects,
            &mut map_operations,
            driver,
            device,
            mmio,
        )
        .unwrap()
        .attachment;
        let exit = ExitOperationId::new(70).unwrap();
        let mut waits = WaitCore::<2, 2, 2>::new();
        let mut owner = DeviceGenerationOwner::new(
            BootGenerationId::new(1).unwrap(),
            DeviceGatewayOperationAuthority::from_floor_for_test(20).unwrap(),
            DeviceGatewaySession::new(QuiesceWireTransport {
                request: None,
                calls: 0,
                bad_quiesce_once: false,
                mmio_unmap: None,
                fail_unmap_once: false,
            }),
            NoDmaControlPage,
        );
        assert_eq!(
            owner.reclaim_device_attachment(&mut life, &mut objects, driver, exit, attachment),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(owner.gateway.transport.calls, 0);
        owner
            .begin_device_lifecycle_revoke(
                objects.devices_mut(),
                &mut waits,
                device,
                driver,
                exit,
                |_| Ok(()),
                |(), _, _| {},
            )
            .unwrap();
        assert_eq!(
            owner.reclaim_device_attachment(&mut life, &mut objects, driver, exit, attachment),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(owner.gateway.transport.calls, 1);
        owner
            .quiesce_device_lifecycle_revoke(objects.devices_mut(), device, driver, exit)
            .unwrap();
        assert_eq!(owner.gateway.transport.calls, 2);
        assert!(objects.devices().live_mmio_attachment(attachment).is_ok());
        assert_eq!(
            objects
                .devices()
                .preflight_device_stop(device, driver, exit),
            Err(KernelStatus::StalePermit)
        );
        assert!(matches!(
            objects
                .devices()
                .driver_device_needing_quiesce(driver, exit),
            Ok(None)
        ));
        owner
            .quiesce_device_lifecycle_revoke(objects.devices_mut(), device, driver, exit)
            .unwrap();
        assert_eq!(owner.gateway.transport.calls, 2);
        assert_eq!(
            objects
                .devices()
                .preflight_device_stop(device, driver, exit),
            Err(KernelStatus::StalePermit)
        );
        owner.gateway.transport.fail_unmap_once = true;
        assert_eq!(
            owner.reclaim_device_attachment(&mut life, &mut objects, driver, exit, attachment),
            Err(KernelStatus::ProviderDead)
        );
        let unmap = owner.gateway.transport.mmio_unmap;
        assert!(unmap.is_some());
        assert!(objects.devices().live_mmio_attachment(attachment).is_ok());
        assert_eq!(
            owner.reclaim_device_attachment(
                &mut life,
                &mut objects,
                driver,
                ExitOperationId::new(71).unwrap(),
                attachment
            ),
            Err(KernelStatus::AlreadyCompleted)
        );
        assert_eq!(owner.gateway.transport.calls, 3);
        owner
            .reclaim_device_attachment(&mut life, &mut objects, driver, exit, attachment)
            .unwrap();
        assert_eq!(owner.gateway.transport.mmio_unmap, unmap);
        assert_eq!(owner.gateway.transport.calls, 5);
        assert_eq!(
            objects
                .devices()
                .driver_attachment_needing_reclaim(driver, exit),
            Ok(None)
        );
        assert!(objects
            .devices()
            .preflight_device_stop(device, driver, exit)
            .is_ok());
    }

    #[test]
    fn lifecycle_quiesce_bad_response_keeps_stop_journal() {
        let (_life, mut objects, driver, device, _) = live_device_fixture();
        let exit = ExitOperationId::new(70).unwrap();
        let mut waits = WaitCore::<2, 2, 2>::new();
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(200).unwrap();
        let mut owner = DeviceGenerationOwner::new(
            BootGenerationId::new(1).unwrap(),
            DeviceGatewayOperationAuthority::from_floor_for_test(20).unwrap(),
            DeviceGatewaySession::new(QuiesceWireTransport {
                request: None,
                calls: 0,
                bad_quiesce_once: true,
                mmio_unmap: None,
                fail_unmap_once: false,
            }),
            NoDmaControlPage,
        );
        begin_device_revoke(
            &mut owner,
            objects.devices_mut(),
            &mut waits,
            &mut operations,
            device,
            driver,
            exit,
        )
        .unwrap();
        assert_eq!(
            owner.quiesce_device_lifecycle_revoke(objects.devices_mut(), device, driver, exit),
            Err(KernelStatus::WouldBlock)
        );
        assert!(matches!(
            owner.transport_journal,
            DeviceTransportJournal::Stop { begun: true, .. }
        ));
        assert_eq!(
            objects
                .devices()
                .driver_device_needing_quiesce(driver, exit),
            Ok(Some(device))
        );
    }

    #[test]
    fn revoke_operation_exhaustion_precedes_terminal_publication() {
        let (_life, mut objects, driver, device, _) = live_device_fixture();
        let mut waits = WaitCore::<2, 2, 2>::new();
        let source = objects
            .devices_mut()
            .arm_interrupt_wait_source(&mut waits, device)
            .unwrap();
        let mut operations =
            DeviceGatewayOperationAuthority::from_floor_for_test(u64::MAX).unwrap();
        assert_eq!(operations.mint().unwrap().raw(), u64::MAX);
        let mut gateway = FakeRevokeGateway {
            request: None,
            fail_begin_once: false,
            fail_stop_once: false,
            quarantined: false,
        };
        assert_eq!(
            begin_device_revoke(
                &mut gateway,
                objects.devices_mut(),
                &mut waits,
                &mut operations,
                device,
                driver,
                ExitOperationId::new(70).unwrap(),
            ),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(waits.source_snapshot(source), Ok((0, 0)));
        assert!(gateway.request.is_none());
    }

    #[test]
    fn revoke_composite_reuses_one_per_device_operation_across_ambiguous_replies() {
        let (_life, mut objects, driver, device, _) = live_device_fixture();
        let exit = ExitOperationId::new(70).unwrap();
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(200).unwrap();
        let mut waits = WaitCore::<2, 2, 2>::new();
        let mut gateway = FakeRevokeGateway {
            request: None,
            fail_begin_once: true,
            fail_stop_once: true,
            quarantined: false,
        };
        assert_eq!(
            begin_device_revoke(
                &mut gateway,
                objects.devices_mut(),
                &mut waits,
                &mut operations,
                device,
                driver,
                exit,
            ),
            Err(KernelStatus::ProviderDead)
        );
        let request = begin_device_revoke(
            &mut gateway,
            objects.devices_mut(),
            &mut waits,
            &mut operations,
            device,
            driver,
            exit,
        )
        .unwrap()
        .0;
        assert_eq!(
            request.operation,
            DeviceGatewayOperationId::new(200).unwrap()
        );
        assert_eq!(
            finish_device_revoke(
                &mut gateway,
                objects.devices_mut(),
                &mut waits,
                device,
                driver,
                exit,
            ),
            Err(KernelStatus::ProviderDead)
        );
        finish_device_revoke(
            &mut gateway,
            objects.devices_mut(),
            &mut waits,
            device,
            driver,
            exit,
        )
        .unwrap();
        let receipt = objects
            .devices_mut()
            .finish_driver_revoke(driver, exit)
            .unwrap();
        assert_eq!(receipt.device_count(), 1);
        assert!(!gateway.quarantined);
    }

    #[derive(Clone, Copy)]
    struct FakePreparedAperture(DeviceApertureId);

    struct FakeApertureGateway {
        lease: DeviceLeaseId,
        workspace: WorkspaceResourceIdentity,
        aperture: DeviceApertureId,
        mapping_operation: DeviceGatewayOperationId,
        gpa: u64,
        already_committed: bool,
        fail_prepare_once: bool,
        terminal_aborted: bool,
        fail_commit_once: bool,
        fail_abort_once: bool,
        fail_unmap_once: bool,
        last_unmap_operation: Option<DeviceGatewayOperationId>,
        quarantined: bool,
        releases: usize,
    }

    impl FakeApertureGateway {
        fn new(lease: DeviceLeaseId) -> Self {
            Self {
                lease,
                workspace: WorkspaceResourceIdentity::new(2, 1).unwrap(),
                aperture: DeviceApertureId::new(0, 1).unwrap(),
                mapping_operation: DeviceGatewayOperationId::new(20).unwrap(),
                gpa: 0x9000_0000,
                already_committed: false,
                fail_prepare_once: false,
                terminal_aborted: false,
                fail_commit_once: false,
                fail_abort_once: false,
                fail_unmap_once: false,
                last_unmap_operation: None,
                quarantined: false,
                releases: 0,
            }
        }

        fn grant(&self) -> DeviceMmioApertureGrant {
            DeviceMmioApertureGrant::new(
                self.aperture,
                self.lease,
                7,
                self.workspace,
                self.mapping_operation,
                self.gpa,
                1,
                true,
            )
            .unwrap()
        }
    }

    impl DeviceMmioApertureGateway for FakeApertureGateway {
        type Prepared = FakePreparedAperture;

        fn prepare(
            &mut self,
            lease: DeviceLeaseId,
            workspace: WorkspaceResourceIdentity,
            window_index: u16,
            window_offset: u64,
            length: u64,
            writable: bool,
            operation: DeviceGatewayOperationId,
        ) -> Result<PreparedApertureOutcome<Self::Prepared>, KernelStatus> {
            assert_eq!(lease, self.lease);
            assert_eq!(workspace, self.workspace);
            assert_eq!((window_index, window_offset), (0, 0));
            assert_eq!(length, shared::device_gateway::DEVICE_PAGE_BYTES);
            assert!(writable);
            assert_eq!(operation, self.mapping_operation);
            if self.fail_prepare_once {
                self.fail_prepare_once = false;
                Err(KernelStatus::ProviderDead)
            } else if self.terminal_aborted {
                Ok(PreparedApertureOutcome::TerminalAborted)
            } else if self.already_committed {
                Ok(PreparedApertureOutcome::AlreadyCommitted(self.grant()))
            } else {
                Ok(PreparedApertureOutcome::Prepared(FakePreparedAperture(
                    self.aperture,
                )))
            }
        }

        fn commit(
            &mut self,
            prepared: Self::Prepared,
        ) -> Result<DeviceMmioApertureGrant, KernelStatus> {
            assert_eq!(prepared.0, self.aperture);
            if self.fail_commit_once {
                self.fail_commit_once = false;
                self.already_committed = true;
                return Err(KernelStatus::ProviderDead);
            }
            Ok(self.grant())
        }

        fn abort(&mut self, _prepared: Self::Prepared) -> Result<(), KernelStatus> {
            if self.fail_abort_once {
                self.fail_abort_once = false;
                return Err(KernelStatus::ProviderDead);
            }
            Ok(())
        }

        fn quarantine(&mut self, aperture: DeviceApertureId) {
            assert_eq!(aperture, self.aperture);
            self.quarantined = true;
        }

        fn unmap(
            &mut self,
            aperture: DeviceApertureId,
            operation: DeviceGatewayOperationId,
        ) -> Result<DeviceMmioUnmapReceipt, KernelStatus> {
            assert_eq!(aperture, self.aperture);
            match self.last_unmap_operation {
                None => self.last_unmap_operation = Some(operation),
                Some(found) => assert_eq!(found, operation),
            }
            if self.fail_unmap_once {
                self.fail_unmap_once = false;
                return Err(KernelStatus::ProviderDead);
            }
            DeviceMmioUnmapReceipt::new(aperture, self.lease, 7, self.mapping_operation, operation)
                .ok_or(KernelStatus::StalePermit)
        }

        fn release(&mut self, _receipt: DeviceMmioUnmapReceipt) -> Result<(), KernelStatus> {
            self.releases += 1;
            Ok(())
        }
    }

    fn mmio_request(life: &mut Life, driver: ObjectRef) -> DeviceMmioRequest {
        let request = DeviceMmioRequest {
            address_space: life.start_fact(driver).unwrap().address_space,
            mapping: DeviceMappingId::new(40).unwrap(),
            layout_reservation: shared::kernel_abi::VirtualLayoutReservationId::new(0, 1).unwrap(),
            window_index: 0,
            window_offset: 0,
            gva: 0x5000_0000,
            length: shared::device_gateway::DEVICE_PAGE_BYTES,
            writable: true,
        };
        let fault = lifecycle::testutil::fault_for_live_layouts(&life);
        life.project_device_layout_reservation(
            &fault,
            request.address_space,
            request.layout_reservation,
            request.gva,
            request.length,
            request.writable,
        )
        .unwrap();
        request
    }

    #[test]
    fn four_authority_mmio_map_and_retryable_reverse_order_close_exactly() {
        let (mut life, mut objects, driver, device, lease) = live_device_fixture();
        let mut gateway = FakeApertureGateway::new(lease);
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(20).unwrap();
        gateway.already_committed = true; // crash-retry reconstruction path
        let request = mmio_request(&mut life, driver);
        let outcome = map_device_mmio(
            &mut gateway,
            &mut life,
            &mut objects,
            &mut operations,
            driver,
            device,
            request,
        )
        .unwrap();
        assert_eq!(outcome.aperture, gateway.aperture);
        assert_eq!(
            objects
                .devices()
                .live_mmio_attachment(outcome.attachment)
                .unwrap()
                .aperture,
            Some(gateway.aperture)
        );

        gateway.fail_unmap_once = true;
        assert_eq!(
            unmap_device_mmio(
                &mut gateway,
                &mut life,
                &mut objects,
                &mut operations,
                outcome.attachment,
            ),
            Err(KernelStatus::ProviderDead)
        );
        // VS 已撤后保持 VsDetached；同 tuple 重试不得再次依赖 live PTE。
        unmap_device_mmio(
            &mut gateway,
            &mut life,
            &mut objects,
            &mut operations,
            outcome.attachment,
        )
        .unwrap();
        assert_eq!(gateway.releases, 1);
        assert_eq!(
            objects.devices().live_mmio_attachment(outcome.attachment),
            Err(KernelStatus::AlreadyCompleted)
        );
        life.acknowledge_device_layout_release(request.address_space, request.layout_reservation)
            .unwrap();
    }

    #[test]
    fn native_generation_owner_maps_and_unmaps_each_mapping_key_exactly_once() {
        let (mut life, mut objects, driver, device, lease) = live_device_fixture();
        let layout_reservation = shared::kernel_abi::VirtualLayoutReservationId::new(0, 1).unwrap();
        let address_space = life.start_fact(driver).unwrap().address_space;
        let fault = lifecycle::testutil::fault_for_live_layouts(&life);
        life.project_device_layout_reservation(
            &fault,
            address_space,
            layout_reservation,
            0x5000_0000,
            shared::device_gateway::DEVICE_PAGE_BYTES,
            true,
        )
        .unwrap();
        let descriptor = DeviceMmioMapDescriptor::new(
            0,
            40,
            layout_reservation,
            0,
            0x5000_0000,
            shared::device_gateway::DEVICE_PAGE_BYTES,
            true,
        )
        .unwrap();
        let descriptor_object = objects.mint_buffer(&descriptor.to_le_bytes()).unwrap();
        let wrong_descriptor = DeviceMmioMapDescriptor::new(
            0,
            39,
            shared::kernel_abi::VirtualLayoutReservationId::new(1, 1).unwrap(),
            0,
            0x5000_0000,
            shared::device_gateway::DEVICE_PAGE_BYTES,
            true,
        )
        .unwrap();
        let wrong_descriptor_object = objects
            .mint_buffer(&wrong_descriptor.to_le_bytes())
            .unwrap();
        let descriptor_revocation = objects.current_revocation(descriptor_object).unwrap();
        let mut table = HandleTable::<4>::new();
        let device_handle = table
            .issue(
                device,
                GrantCeiling::new(
                    GrantBounds::new(DEVICE_MAP_MMIO, Deadline::new(100, 3), 8, 0),
                    RevocationStamp::new(9, 1),
                ),
            )
            .unwrap();
        let descriptor_handle = table
            .issue(
                descriptor_object,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(100, 3), 0, 0),
                    descriptor_revocation,
                ),
            )
            .unwrap();
        let wrong_descriptor_handle = table
            .issue(
                wrong_descriptor_object,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(100, 3), 0, 0),
                    objects.current_revocation(wrong_descriptor_object).unwrap(),
                ),
            )
            .unwrap();
        let mut session = mmio_wire(false, false, false);
        session.transport.lease = lease;
        session.transport.workspace = WorkspaceResourceIdentity::new(2, 1).unwrap();
        session.transport.mapping_operation = DeviceGatewayOperationId::new(20).unwrap();
        let mut owner = DeviceGenerationOwner::new(
            BootGenerationId::new(1).unwrap(),
            DeviceGatewayOperationAuthority::from_floor_for_test(20).unwrap(),
            session,
            NoDmaControlPage,
        );
        let map = CapInvokeRequest {
            target: device_handle,
            control: shared::kernel_abi::CapInvokeControl::new(
                DEVICE_OPERATION_MAP_MMIO,
                InvokeMode::Blocking,
                0,
                0,
            )
            .unwrap(),
            deadline: AbsoluteDeadline::new(60, 3),
            inline_words: [0, 0],
            descriptor: descriptor_handle,
        };
        assert_eq!(
            validate_map_request_shape(map, Deadline::new(60, 3)),
            Err(KernelStatus::DeadlineExceeded)
        );
        let mut wrong_map = map;
        wrong_map.descriptor = wrong_descriptor_handle;
        owner.transport_journal = DeviceTransportJournal::BindingClosure {
            binding: DmaDeviceBindingId::new(1, 1).unwrap(),
            operation: DeviceGatewayOperationId::new(21).unwrap(),
            receipt: None,
        };
        let calls_before_dma_reconciliation = owner.gateway.transport.calls;
        assert_eq!(
            owner
                .dispatch_mmio(
                    &mut life,
                    driver,
                    &table,
                    &mut objects,
                    map,
                    Deadline::new(50, 3),
                )
                .words,
            [KernelStatus::ProviderDead as u64, 0, 0, 0]
        );
        assert_eq!(
            owner.gateway.transport.calls,
            calls_before_dma_reconciliation
        );
        owner.transport_journal = DeviceTransportJournal::Idle;
        owner.gateway.reconciliation_operation = Some(DeviceGatewayOperationId::new(21).unwrap());
        assert_eq!(
            owner
                .dispatch_mmio(
                    &mut life,
                    driver,
                    &table,
                    &mut objects,
                    map,
                    Deadline::new(50, 3),
                )
                .words,
            [KernelStatus::ProviderDead as u64, 0, 0, 0]
        );
        assert_eq!(
            owner.gateway.transport.calls,
            calls_before_dma_reconciliation
        );
        owner.gateway.reconciliation_operation = None;
        let calls_before_wrong_reservation = owner.gateway.transport.calls;
        assert_eq!(
            owner
                .dispatch_mmio(
                    &mut life,
                    driver,
                    &table,
                    &mut objects,
                    wrong_map,
                    Deadline::new(50, 3),
                )
                .words,
            [KernelStatus::StalePermit as u64, 0, 0, 0]
        );
        assert_eq!(
            owner.gateway.transport.calls,
            calls_before_wrong_reservation
        );
        let expected_map = [
            KernelStatus::Success as u64,
            40,
            0x5000_0000,
            shared::device_gateway::DEVICE_PAGE_BYTES,
        ];
        assert_eq!(
            owner
                .dispatch_mmio(
                    &mut life,
                    driver,
                    &table,
                    &mut objects,
                    map,
                    Deadline::new(50, 3),
                )
                .words,
            expected_map
        );
        let map_calls = owner.gateway.transport.calls;
        assert_eq!(
            owner
                .dispatch_mmio(
                    &mut life,
                    driver,
                    &table,
                    &mut objects,
                    map,
                    Deadline::new(50, 3),
                )
                .words,
            expected_map
        );
        assert_eq!(owner.gateway.transport.calls, map_calls);

        let unmap = CapInvokeRequest {
            target: device_handle,
            control: shared::kernel_abi::CapInvokeControl::new(
                DEVICE_OPERATION_UNMAP_MMIO,
                InvokeMode::Blocking,
                1,
                0,
            )
            .unwrap(),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [40, 0],
            descriptor: RawHandle::INVALID,
        };
        let expected_unmap = [KernelStatus::Success as u64, 40, 0, 0];
        assert_eq!(
            owner
                .dispatch_mmio(
                    &mut life,
                    driver,
                    &table,
                    &mut objects,
                    unmap,
                    Deadline::new(200, 3),
                )
                .words,
            expected_unmap
        );
        let unmap_calls = owner.gateway.transport.calls;
        assert_eq!(
            owner
                .dispatch_mmio(
                    &mut life,
                    driver,
                    &table,
                    &mut objects,
                    unmap,
                    Deadline::new(200, 3),
                )
                .words,
            expected_unmap
        );
        assert_eq!(owner.gateway.transport.calls, unmap_calls);
        assert_eq!(
            owner
                .dispatch_mmio(
                    &mut life,
                    driver,
                    &table,
                    &mut objects,
                    map,
                    Deadline::new(50, 3),
                )
                .words,
            [KernelStatus::StalePermit as u64, 0, 0, 0]
        );
        assert_eq!(owner.gateway.transport.calls, unmap_calls);
    }

    #[test]
    fn dma_transport_reconciles_one_operation_then_serializes_binding_closure() {
        let workspace = WorkspaceResourceIdentity::new(2, 1).unwrap();
        let backing = DmaBackingPinId::new(3, 1).unwrap();
        let binding = DmaDeviceBindingId::new(4, 1).unwrap();
        let lease = DeviceLeaseId::new(5, 1).unwrap();
        let shared_page = Rc::new(RefCell::new([0u8; DMA_CONTROL_PAGE_BYTES]));
        let transport = DmaWireTransport {
            page: Rc::clone(&shared_page),
            calls: 0,
            corrupt_prepare_once: true,
            backing_state: WireBackingState::Fresh,
            backing,
            binding,
            lease,
            lease_epoch: 7,
            device_address: DmaDeviceAddress::new(0x9000_0000).unwrap(),
            binding_request: None,
            live_binding: false,
            fail_binding_commit_once: false,
            fail_binding_abort_once: false,
            backing_closure: None,
            fail_release_once: false,
            unpin_calls: 0,
            release_calls: 0,
            backing_digest: [0; 32],
        };
        let mut owner = DeviceGenerationOwner::new(
            BootGenerationId::new(1).unwrap(),
            DeviceGatewayOperationAuthority::from_floor_for_test(20).unwrap(),
            DeviceGatewaySession::new(transport),
            SharedDmaControlPage(Rc::clone(&shared_page)),
        );
        let mut pages = [None; MAX_RESIDENT_DMA_PIN_PAGES];
        pages[0] = Some(ResidentDmaBackingFact {
            page: crate::vm::ResolvedResidentPage::for_test(1),
            backing_operation: 31,
            hivebase_workspace: workspace,
        });
        pages[1] = Some(ResidentDmaBackingFact {
            page: crate::vm::ResolvedResidentPage::for_test(2),
            backing_operation: 32,
            hivebase_workspace: workspace,
        });
        let request = DmaBackingPinGatewayRequest {
            workspace,
            page_count: 2,
            pages,
            page_set_digest: [0xA5; 32],
            kind: crate::device::PinnedDmaKind::DriverPrivateBounce,
            allowed_direction: DmaDirection::Bidirectional,
            operation: DeviceGatewayOperationId::new(21).unwrap(),
        };
        owner.gateway.reconciliation_operation = Some(DeviceGatewayOperationId::new(20).unwrap());
        assert!(matches!(
            DmaBackingPinGateway::prepare(&mut owner, &request),
            Err(KernelStatus::ProviderDead)
        ));
        assert_eq!(owner.gateway.transport.calls, 0);
        owner.gateway.reconciliation_operation = None;
        assert!(matches!(
            DmaBackingPinGateway::prepare(&mut owner, &request),
            Err(KernelStatus::ProviderDead)
        ));
        assert_eq!(owner.gateway.transport.calls, 1);

        let mut different = request;
        different.operation = DeviceGatewayOperationId::new(22).unwrap();
        assert!(matches!(
            DmaBackingPinGateway::prepare(&mut owner, &different),
            Err(KernelStatus::ProviderDead)
        ));
        assert_eq!(owner.gateway.transport.calls, 1);

        let prepared = match DmaBackingPinGateway::prepare(&mut owner, &request).unwrap() {
            PreparedDmaBackingOutcome::Prepared(prepared) => prepared,
            PreparedDmaBackingOutcome::AlreadyCommitted(_)
            | PreparedDmaBackingOutcome::TerminalAborted => unreachable!(),
        };
        assert_eq!(prepared.backing, backing);
        let grant = DmaBackingPinGateway::commit(&mut owner, prepared).unwrap();
        assert_eq!(grant.backing(), backing);
        assert_eq!(grant.page_set_digest(), [0xA5; 32]);
        assert!(shared_page.borrow().iter().all(|byte| *byte == 0));

        let mapping_operation = DeviceGatewayOperationId::new(22).unwrap();
        let prepared = match DmaDeviceBindingGateway::prepare(
            &mut owner,
            lease,
            workspace,
            backing,
            0,
            0x2000,
            DmaDirection::Bidirectional,
            1,
            mapping_operation,
        )
        .unwrap()
        {
            PreparedDmaDeviceBindingOutcome::Prepared(prepared) => prepared,
            PreparedDmaDeviceBindingOutcome::AlreadyCommitted(_)
            | PreparedDmaDeviceBindingOutcome::TerminalAborted => unreachable!(),
        };
        let live = DmaDeviceBindingGateway::commit(&mut owner, prepared).unwrap();
        assert_eq!(live.binding(), binding);
        assert_eq!(live.device_address().raw(), 0x9000_0000);
        let receipt = DmaDeviceBindingGateway::unmap(
            &mut owner,
            binding,
            DeviceGatewayOperationId::new(23).unwrap(),
        )
        .unwrap();
        assert_eq!(receipt.mapping_operation(), mapping_operation);
        DmaDeviceBindingGateway::release(&mut owner, receipt).unwrap();
        assert!(!owner.gateway.transport.live_binding);
    }

    #[test]
    fn uncertain_map_commit_retains_the_exact_operation_and_resumes_publication() {
        let (mut life, mut objects, driver, device, lease) = live_device_fixture();
        let mut gateway = FakeApertureGateway::new(lease);
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(20).unwrap();
        gateway.fail_commit_once = true;
        gateway.fail_abort_once = true;
        let request = mmio_request(&mut life, driver);

        assert_eq!(
            map_device_mmio(
                &mut gateway,
                &mut life,
                &mut objects,
                &mut operations,
                driver,
                device,
                request,
            ),
            Err(KernelStatus::ProviderDead)
        );
        let prepared = objects
            .devices_mut()
            .prepare_mmio(device, life.sealed_caller(driver).unwrap(), request)
            .unwrap();
        let crate::device::PrepareDeviceMmioOutcome::Prepared {
            attachment,
            saved_operation: saved,
        } = prepared
        else {
            panic!("uncertain gateway result must retain the Prepared journal")
        };
        assert_eq!(saved, Some(gateway.mapping_operation));
        assert_eq!(
            objects.devices_mut().abort_attachment(attachment),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            objects.devices_mut().begin_device_revoke(
                device,
                driver,
                ExitOperationId::new(1).unwrap(),
                &mut operations,
            ),
            Err(KernelStatus::StalePermit)
        );

        let recovered = map_device_mmio(
            &mut gateway,
            &mut life,
            &mut objects,
            &mut operations,
            driver,
            device,
            request,
        )
        .unwrap();
        assert_eq!(recovered.attachment, attachment);
        assert_eq!(
            objects
                .devices()
                .live_mmio_attachment(attachment)
                .unwrap()
                .mapping_operation,
            Some(gateway.mapping_operation)
        );
    }

    #[test]
    fn terminal_map_abort_consumes_the_old_journal_before_a_new_operation() {
        let (mut life, mut objects, driver, device, lease) = live_device_fixture();
        let mut gateway = FakeApertureGateway::new(lease);
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(20).unwrap();
        let request = mmio_request(&mut life, driver);
        gateway.fail_prepare_once = true;

        assert_eq!(
            map_device_mmio(
                &mut gateway,
                &mut life,
                &mut objects,
                &mut operations,
                driver,
                device,
                request,
            ),
            Err(KernelStatus::ProviderDead)
        );
        let prepared = objects
            .devices_mut()
            .prepare_mmio(device, life.sealed_caller(driver).unwrap(), request)
            .unwrap();
        let crate::device::PrepareDeviceMmioOutcome::Prepared {
            attachment: old,
            saved_operation: saved,
        } = prepared
        else {
            panic!("uncertain gateway result must retain the Prepared journal")
        };
        assert_eq!(saved, Some(DeviceGatewayOperationId::new(20).unwrap()));

        gateway.terminal_aborted = true;
        assert_eq!(
            map_device_mmio(
                &mut gateway,
                &mut life,
                &mut objects,
                &mut operations,
                driver,
                device,
                request,
            ),
            Err(KernelStatus::StalePermit)
        );

        gateway.terminal_aborted = false;
        gateway.mapping_operation = DeviceGatewayOperationId::new(21).unwrap();
        assert_eq!(
            objects.devices_mut().prepare_mmio(
                device,
                life.sealed_caller(driver).unwrap(),
                request,
            ),
            Err(KernelStatus::StalePermit)
        );
        let mut next_request = request;
        next_request.mapping = DeviceMappingId::new(request.mapping.raw() + 1).unwrap();
        let new = map_device_mmio(
            &mut gateway,
            &mut life,
            &mut objects,
            &mut operations,
            driver,
            device,
            next_request,
        )
        .unwrap();
        assert_eq!(new.attachment.slot, old.slot);
        assert_ne!(new.attachment.generation, old.generation);
    }

    #[test]
    fn malformed_committed_gpa_quarantines_hs_and_retains_the_operation_journal() {
        let (mut life, mut objects, driver, device, lease) = live_device_fixture();
        let mut gateway = FakeApertureGateway::new(lease);
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(20).unwrap();
        gateway.gpa = 0x0000_0080_0000_0000; // host VmCore page-table pool guest address
        let request = mmio_request(&mut life, driver);
        assert_eq!(
            map_device_mmio(
                &mut gateway,
                &mut life,
                &mut objects,
                &mut operations,
                driver,
                device,
                request,
            ),
            Err(KernelStatus::ProviderDead)
        );
        assert!(gateway.quarantined);
        // VS reservation 已释放，但 Device journal 保留 exact operation 以供 reconciliation。
        let prepared = objects
            .devices_mut()
            .prepare_mmio(device, life.sealed_caller(driver).unwrap(), request)
            .unwrap();
        let crate::device::PrepareDeviceMmioOutcome::Prepared {
            attachment,
            saved_operation: saved,
        } = prepared
        else {
            panic!("malformed committed grant must retain the Prepared journal")
        };
        assert_eq!(attachment.slot, 0);
        assert_eq!(saved, Some(gateway.mapping_operation));
    }
}
