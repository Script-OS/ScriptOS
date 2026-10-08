//! SYSTEM VirtIO block root: MM-owned mappings, Device-owned transport and a bounded SOSBLOCK loop.
//!
//! The root has one thread and one in-flight request. It never discovers a device, accepts a
//! physical address, allocates DMA memory or derives caller identity from a payload.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(all(target_os = "scriptos", not(target_endian = "little")))]
compile_error!("the ScriptOS VirtIO block root requires a little-endian target");
#[cfg(all(target_os = "scriptos", not(target_pointer_width = "64")))]
compile_error!("the ScriptOS VirtIO block root requires a 64-bit target");
#[cfg(all(
    target_os = "scriptos",
    feature = "m1-boot",
    not(feature = "c4-memory-import")
))]
compile_error!("the ScriptOS M1 VirtIO block root requires c4-memory-import");

#[cfg(target_os = "scriptos")]
use core::{
    cell::UnsafeCell,
    hint::spin_loop,
    ptr::{read_volatile, write_volatile},
    sync::atomic::{fence, Ordering},
};

#[cfg(target_os = "scriptos")]
use runtime_native::{
    trap::{
        invoke, BootMonotonicInstant, BufferLocalWindowObservation as RuntimeBufferObservation,
        ControlBufferSnapshot, DeviceWaitResult, EndpointReceiveDelivery, InvocationStartResult,
        InvocationTakeResultDelivery, IpcWaitResult, KernelCallError, KernelCallSuccess, TrapCall,
    },
    StartupContext,
};
#[cfg(target_os = "scriptos")]
use scriptos_system_services::{
    device_data::{
        BlockAdapterError, BlockCompletionOutcome, BlockEndpointAdapter, BlockQueue, BlockRequest,
        BlockTicket,
    },
    kernel_call_failure_status, retry_root_request, BlockBootstrapFailureStage,
};
#[cfg(all(target_os = "scriptos", not(feature = "c4-memory-import")))]
use shared::system_boot::block_driver_ready_contract_digest;
#[cfg(all(target_os = "scriptos", feature = "c4-memory-import"))]
use shared::system_boot::c4_block_driver_ready_contract_digest as block_driver_ready_contract_digest;
#[cfg(target_os = "scriptos")]
use shared::{
    block_service::{BlockEndpointRequest, BlockNamespaceReply, BlockServiceProviderStatus},
    device_gateway::DmaDirection,
    kernel_abi::{
        AbsoluteDeadline, BufferLocalWindowObservation, DeviceDmaBindDescriptor,
        DeviceMmioMapDescriptor, InvocationResultEnvelope, KernelStatus, RawHandle,
        ReceivedCallerIdentity, ReceivedInvocationEnvelope, ReceivedIssuerKind,
        ReceivedSubjectKind, DEVICE_READY_INTERRUPT_PENDING, DEVICE_READY_TERMINAL,
        INVOCATION_RESULT_ENVELOPE_MAX_BYTES, RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES,
    },
    memory_service::{
        MmDeviceLayoutSpec, MmSystemMemoryProtocolError, MmSystemMemoryProviderStatus,
        MmSystemMemoryReply, MmSystemMemoryRequest, MmSystemMemoryRequestId,
    },
    startup_abi::StartupEnvironment,
    system_boot::{
        block_driver_boot_clock_handle, block_driver_device_handle, block_driver_failure_digest,
        block_driver_memory_endpoint_handle, block_driver_process_self_handle,
        block_driver_service_endpoint_handle, BLOCK_DRIVER_DMA_PROFILE_KEY,
        BLOCK_DRIVER_ENTRY_CONTRACT_ID, BLOCK_DRIVER_FORBIDDEN_FEATURES,
        BLOCK_DRIVER_MAX_TRANSFER_BYTES, BLOCK_DRIVER_QUEUE_SIZE,
        BLOCK_DRIVER_RECEIVE_WINDOW_TICKS, BLOCK_DRIVER_REQUEST_WINDOW_TICKS,
        BLOCK_DRIVER_REQUIRED_FEATURES, C3_RAW_STORE_ROOT_INDEX, C3_ROOT_ROLE_IDS,
    },
};
#[cfg(target_os = "scriptos")]
use virtio_block_core::{
    activate_after_reset, close_interrupt_path, ensure_operational, notify_queue, reset_device,
    reset_modern_device, ModernBlockConfiguration, ModernBlockPolicy, ModernBlockRegisterAccess,
    ModernBlockRequestError, ModernBlockRequestKind, ModernBlockRequestPlan, SplitQueuePlacement,
};

#[cfg(any(target_os = "scriptos", test))]
const PAGE_BYTES: u64 = 4096;
#[cfg(any(target_os = "scriptos", test))]
const DMA_BYTES: usize =
    shared::system_boot::BLOCK_DRIVER_DMA_PAGE_COUNT as usize * PAGE_BYTES as usize;
#[cfg(target_os = "scriptos")]
const MMIO_MAPPING_KEY: u64 = 1;
#[cfg(target_os = "scriptos")]
const DMA_BINDING_KEY: u64 = 1;
#[cfg(target_os = "scriptos")]
const DESCRIPTOR_TABLE_OFFSET: usize = 0;
#[cfg(target_os = "scriptos")]
const AVAILABLE_RING_OFFSET: usize = 128;
#[cfg(target_os = "scriptos")]
const USED_RING_OFFSET: usize = 160;
#[cfg(target_os = "scriptos")]
const REQUEST_HEADER_OFFSET: usize = 256;
#[cfg(target_os = "scriptos")]
const REQUEST_STATUS_OFFSET: usize = 272;
#[cfg(any(target_os = "scriptos", test))]
const BOUNCE_OFFSET: usize = PAGE_BYTES as usize;
#[cfg(target_os = "scriptos")]
const REQUEST_STATUS_SENTINEL: u8 = 0xff;
#[cfg(target_os = "scriptos")]
const RAW_STORE_ROOT_ROLE: u64 = C3_ROOT_ROLE_IDS[C3_RAW_STORE_ROOT_INDEX as usize];

#[cfg(target_os = "scriptos")]
#[repr(C, align(4096))]
struct DriverDmaRegion(UnsafeCell<[u8; DMA_BYTES]>);

#[cfg(target_os = "scriptos")]
// SAFETY: block-v1.1 has one runtime thread. Device access is ordered by the explicit DMA fences,
// and no second CPU owner exists.
unsafe impl Sync for DriverDmaRegion {}

#[cfg(target_os = "scriptos")]
#[link_section = ".scriptos.dma"]
static DRIVER_DMA: DriverDmaRegion = DriverDmaRegion(UnsafeCell::new([0; DMA_BYTES]));

#[cfg(target_os = "scriptos")]
struct Scratch<const N: usize>(UnsafeCell<[u8; N]>);

#[cfg(target_os = "scriptos")]
// SAFETY: every scratch region is synchronously consumed by block-v1.1's sole thread.
unsafe impl<const N: usize> Sync for Scratch<N> {}

#[cfg(target_os = "scriptos")]
static CONTROL_BYTES: Scratch<64> = Scratch(UnsafeCell::new([0; 64]));
#[cfg(target_os = "scriptos")]
static RECEIVE_BYTES: Scratch<RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES> =
    Scratch(UnsafeCell::new([0; RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES]));
#[cfg(target_os = "scriptos")]
static RESULT_BYTES: Scratch<INVOCATION_RESULT_ENVELOPE_MAX_BYTES> =
    Scratch(UnsafeCell::new([0; INVOCATION_RESULT_ENVELOPE_MAX_BYTES]));

#[cfg(target_os = "scriptos")]
runtime_native::scriptos_native_entry!(block_main);

#[cfg(target_os = "scriptos")]
fn block_main(context: StartupContext<'static>) -> ! {
    let data = context.data();
    let header = data.header();
    if header.entry_contract != BLOCK_DRIVER_ENTRY_CONTRACT_ID
        || header.argv_count != 0
        || header.environment != StartupEnvironment::NoEnvironment
        || data.require_absent_provisioning().is_err()
    {
        fail_before_ready(
            BlockBootstrapFailureStage::EntryContract,
            KernelStatus::AbiRevisionMismatch,
        );
    }
    let _ = now().unwrap_or_else(|error| {
        fail_before_ready(
            BlockBootstrapFailureStage::Clock,
            kernel_call_failure_status(error),
        )
    });

    let mmio_spec = MmDeviceLayoutSpec::new(1, 12, true).unwrap_or_else(|| {
        fail_before_ready(
            BlockBootstrapFailureStage::MmioLayout,
            KernelStatus::AbiRevisionMismatch,
        )
    });
    let reserve_request = MmSystemMemoryRequest::Reserve {
        request: request_id(1),
        spec: mmio_spec,
    };
    let (mmio_reservation, mmio_gva) =
        match call_mm_until_terminal(reserve_request, BlockBootstrapFailureStage::MmioLayout) {
            MmSystemMemoryReply::Reserved { reservation, gva } => (reservation, gva),
            MmSystemMemoryReply::Failed(status) => fail_before_ready(
                BlockBootstrapFailureStage::MmioLayout,
                mm_provider_failure_status(status),
            ),
            _ => fail_before_ready(
                BlockBootstrapFailureStage::MmioLayout,
                KernelStatus::AbiRevisionMismatch,
            ),
        };

    let mmio_descriptor = DeviceMmioMapDescriptor::new(
        0,
        MMIO_MAPPING_KEY,
        mmio_reservation,
        0,
        mmio_gva,
        PAGE_BYTES,
        true,
    )
    .unwrap_or_else(|| {
        fail_before_ready(
            BlockBootstrapFailureStage::MmioMap,
            KernelStatus::AbiRevisionMismatch,
        )
    });
    map_mmio(mmio_descriptor).unwrap_or_else(|error| {
        fail_before_ready(
            BlockBootstrapFailureStage::MmioMap,
            kernel_call_failure_status(error),
        )
    });

    let dma_request = MmSystemMemoryRequest::AcquirePinnedDmaWindow {
        request: request_id(2),
        profile_key: BLOCK_DRIVER_DMA_PROFILE_KEY,
    };
    let (dma_buffer, dma_gva, dma_length) =
        match call_mm_until_terminal(dma_request, BlockBootstrapFailureStage::DmaWindow) {
            MmSystemMemoryReply::PinnedDmaWindow {
                buffer,
                gva,
                length,
            } => (buffer, gva, length),
            MmSystemMemoryReply::Failed(status) => fail_before_ready(
                BlockBootstrapFailureStage::DmaWindow,
                mm_provider_failure_status(status),
            ),
            _ => fail_before_ready(
                BlockBootstrapFailureStage::DmaWindow,
                KernelStatus::AbiRevisionMismatch,
            ),
        };
    if dma_gva != dma_cpu_base() || dma_length != DMA_BYTES as u64 {
        fail_before_ready(
            BlockBootstrapFailureStage::DmaWindow,
            KernelStatus::AbiRevisionMismatch,
        );
    }

    let dma_descriptor = DeviceDmaBindDescriptor::new(
        DMA_BINDING_KEY,
        dma_buffer,
        0,
        dma_length,
        DmaDirection::Bidirectional,
    )
    .unwrap_or_else(|| {
        fail_before_ready(
            BlockBootstrapFailureStage::DmaBind,
            KernelStatus::AbiRevisionMismatch,
        )
    });
    let device_dma_base = bind_dma(dma_descriptor).unwrap_or_else(|error| {
        fail_before_ready(
            BlockBootstrapFailureStage::DmaBind,
            kernel_call_failure_status(error),
        )
    });

    clear_dma();
    let mut mmio = MmioRegisters::new(mmio_gva).unwrap_or_else(|| {
        fail_before_ready(
            BlockBootstrapFailureStage::MmioMap,
            KernelStatus::AbiRevisionMismatch,
        )
    });
    reset_device(&mut mmio).unwrap_or_else(|_| {
        fail_before_ready(
            BlockBootstrapFailureStage::TransportReset,
            KernelStatus::WrongState,
        )
    });
    let policy = transport_policy();
    let placement = queue_placement(device_dma_base).unwrap_or_else(|| {
        fail_before_ready(
            BlockBootstrapFailureStage::DmaBind,
            KernelStatus::AbiRevisionMismatch,
        )
    });
    let configuration = activate_after_reset(&mut mmio, policy, placement).unwrap_or_else(|_| {
        fail_before_ready(
            BlockBootstrapFailureStage::TransportActivate,
            KernelStatus::WrongState,
        )
    });
    let namespace = describe_block_namespace().unwrap_or_else(|error| {
        fail_before_ready(
            BlockBootstrapFailureStage::BlockNamespace,
            kernel_call_failure_status(error),
        )
    });
    if namespace.logical_block_bytes() != configuration.logical_block_bytes() {
        fail_before_ready(
            BlockBootstrapFailureStage::BlockNamespace,
            KernelStatus::AbiRevisionMismatch,
        );
    }
    let normal_capacity_blocks = namespace
        .normal_capacity_blocks(configuration.capacity_blocks())
        .unwrap_or_else(|| {
            fail_before_ready(
                BlockBootstrapFailureStage::BlockNamespace,
                KernelStatus::AbiRevisionMismatch,
            )
        });
    let queue = BlockQueue::<1>::new(
        normal_capacity_blocks,
        configuration.logical_block_bytes(),
        BLOCK_DRIVER_MAX_TRANSFER_BYTES,
        1,
    )
    .unwrap_or_else(|| {
        fail_before_ready(
            BlockBootstrapFailureStage::RuntimeState,
            KernelStatus::AbiRevisionMismatch,
        )
    });

    let ready = TrapCall::boot_root_ready(block_driver_ready_contract_digest())
        .unwrap_or_else(|status| fail_before_ready(BlockBootstrapFailureStage::Ready, status));
    unsafe { invoke(ready) }
        .and_then(KernelCallSuccess::expect_empty)
        .unwrap_or_else(|error| {
            fail_before_ready(
                BlockBootstrapFailureStage::Ready,
                kernel_call_failure_status(error),
            )
        });

    DriverRuntime {
        mmio,
        configuration,
        policy,
        placement,
        queue,
        adapter: BlockEndpointAdapter::new(),
        device_dma_base,
        block_namespace: namespace,
        normal_capacity_blocks,
        available_index: 0,
        used_index: 0,
        endpoint_sequence: 0,
        device_sequence: 0,
        _mmio_reservation: mmio_reservation,
        _dma_buffer: dma_buffer,
    }
    .serve()
}

#[cfg(target_os = "scriptos")]
struct DriverRuntime {
    mmio: MmioRegisters,
    configuration: ModernBlockConfiguration,
    policy: ModernBlockPolicy,
    placement: SplitQueuePlacement,
    queue: BlockQueue<1>,
    adapter: BlockEndpointAdapter<1>,
    device_dma_base: u64,
    block_namespace: shared::kernel_abi::DeviceBlockNamespaceObservation,
    normal_capacity_blocks: u64,
    available_index: u16,
    used_index: u16,
    endpoint_sequence: u64,
    device_sequence: u64,
    _mmio_reservation: shared::kernel_abi::VirtualLayoutReservationId,
    _dma_buffer: RawHandle,
}

#[cfg(target_os = "scriptos")]
impl DriverRuntime {
    fn serve(mut self) -> ! {
        loop {
            let received = self.receive();
            if !authorized_raw_store(received.envelope.origin) {
                commit_reply(received.reply, BlockServiceProviderStatus::NotAuthorized);
                continue;
            }
            let wire = match BlockEndpointRequest::decode(received.envelope) {
                Ok(wire) => wire,
                Err(_) => {
                    commit_reply(received.reply, BlockServiceProviderStatus::InvalidRequest);
                    continue;
                }
            };
            if matches!(wire, BlockEndpointRequest::DescribeNamespace) {
                let observation = BlockNamespaceReply::success(
                    self.normal_capacity_blocks,
                    self.configuration.logical_block_bytes(),
                )
                .unwrap_or_else(|| fail_after_ready(BlockBootstrapFailureStage::RuntimeState));
                commit_namespace_reply(received.reply, observation);
                continue;
            }
            let observation = match wire.buffer() {
                Some(buffer) => match describe_buffer(buffer, received.envelope.deadline) {
                    Ok(observation) => Some(observation),
                    Err(_) => {
                        commit_reply(received.reply, BlockServiceProviderStatus::Unavailable);
                        continue;
                    }
                },
                None => None,
            };
            let (ticket, request) =
                match self
                    .adapter
                    .submit_received(&mut self.queue, received.envelope, observation)
                {
                    Ok(accepted) => accepted,
                    Err(error) => {
                        commit_reply(received.reply, error.provider_status());
                        continue;
                    }
                };

            let status = self.execute(ticket, request, received.envelope.deadline);
            commit_reply(received.reply, status);
            self.adapter
                .release_after_terminal(request)
                .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::RuntimeState));
        }
    }

    fn receive(&mut self) -> ReceivedRequest {
        loop {
            let deadline = service_deadline(BLOCK_DRIVER_RECEIVE_WINDOW_TICKS)
                .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::Clock));
            let wait = TrapCall::wait_endpoint_request(
                block_driver_service_endpoint_handle(),
                self.endpoint_sequence,
                deadline,
            )
            .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::RuntimeState));
            match unsafe { invoke(wait) }.and_then(IpcWaitResult::from_endpoint_call_success) {
                Ok(observation) => self.endpoint_sequence = observation.readiness_sequence(),
                Err(KernelCallError::Kernel(
                    KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                )) => continue,
                Err(_) => fail_after_ready(BlockBootstrapFailureStage::RuntimeState),
            }

            let deadline = service_deadline(BLOCK_DRIVER_RECEIVE_WINDOW_TICKS)
                .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::Clock));
            let receive = TrapCall::endpoint_receive(
                block_driver_service_endpoint_handle(),
                RECEIVE_BYTES.0.get() as u64,
                RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64,
                deadline,
            )
            .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::RuntimeState));
            // SAFETY: the sole driver thread owns RECEIVE_BYTES until the synchronous copyout
            // returns; the envelope is read only after a successful delivery length check.
            let delivery = match unsafe { invoke(receive) }
                .and_then(EndpointReceiveDelivery::from_call_success)
            {
                Ok(delivery) => delivery,
                Err(KernelCallError::Kernel(
                    KernelStatus::WouldBlock
                    | KernelStatus::DeadlineExceeded
                    | KernelStatus::ClockEpochMismatch,
                )) => continue,
                Err(_) => fail_after_ready(BlockBootstrapFailureStage::RuntimeState),
            };
            let reply = delivery
                .reply()
                .unwrap_or_else(|| fail_after_ready(BlockBootstrapFailureStage::RuntimeState));
            // SAFETY: Receive copied this exact bounded prefix and the sole thread consumes it
            // before the next Receive.
            let bytes = unsafe { &(&*RECEIVE_BYTES.0.get())[..delivery.envelope_bytes()] };
            let envelope = ReceivedInvocationEnvelope::decode(bytes)
                .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::RuntimeState));
            return ReceivedRequest { reply, envelope };
        }
    }

    fn execute(
        &mut self,
        ticket: BlockTicket,
        request: BlockRequest,
        invocation_deadline: AbsoluteDeadline,
    ) -> BlockServiceProviderStatus {
        let plan = request_plan(self.configuration, self.block_namespace, ticket, request)
            .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::RuntimeState));
        if ensure_operational(&mut self.mmio).is_err() {
            self.queue
                .withdraw_staged(ticket)
                .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::RuntimeState));
            self.reset_idle_transport();
            return BlockServiceProviderStatus::Unavailable;
        }

        let before = match request.buffer_window() {
            Some(_) => match self.revalidate(request) {
                Ok(observation) => Some(observation),
                Err(_) => {
                    self.queue.withdraw_staged(ticket).unwrap_or_else(|_| {
                        fail_after_ready(BlockBootstrapFailureStage::RuntimeState)
                    });
                    return BlockServiceProviderStatus::Unavailable;
                }
            },
            None => None,
        };
        if matches!(request, BlockRequest::Write { .. }) {
            copy_client_to_bounce(
                request,
                before
                    .unwrap_or_else(|| fail_after_ready(BlockBootstrapFailureStage::RuntimeState)),
                ticket.transfer_bytes() as usize,
            );
        }
        self.prepare_request(plan);
        self.queue
            .mark_dispatched(ticket)
            .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::RuntimeState));
        self.publish_request();

        let completion = self.wait_for_completion(ticket, plan, invocation_deadline);
        let mut status = completion.provider_status();
        if matches!(
            completion,
            BlockCompletionOutcome::Success | BlockCompletionOutcome::DeviceError
        ) && request.buffer_window().is_some()
        {
            match self.revalidate(request) {
                Ok(after) => {
                    if completion == BlockCompletionOutcome::Success
                        && matches!(request, BlockRequest::Read { .. })
                    {
                        copy_bounce_to_client(request, after, ticket.transfer_bytes() as usize);
                    }
                }
                Err(_) => status = BlockServiceProviderStatus::Unavailable,
            }
        }
        // SAFETY: wait_for_completion returns only after the exact used entry is consumed or
        // reset_active_transport has reset/reinitialized the queue. No request still owns the
        // payload. Erase on every returned outcome, including failed post-I/O revalidation,
        // before ReplyCommit can return the client's window or the next request can start.
        unsafe { erase_completed_payload(dma_cpu_base() as *mut u8) };
        status
    }

    fn revalidate(
        &self,
        request: BlockRequest,
    ) -> Result<BufferLocalWindowObservation, BlockAdapterError> {
        let (buffer, deadline) = self.adapter.revalidation_target(request)?;
        let fresh =
            describe_buffer(buffer, deadline).map_err(|_| BlockAdapterError::ObservationDrift)?;
        self.adapter.revalidate(request, fresh)
    }

    fn prepare_request(&mut self, plan: ModernBlockRequestPlan) {
        write_dma_u32(REQUEST_HEADER_OFFSET, plan.wire_type());
        write_dma_u32(REQUEST_HEADER_OFFSET + 4, 0);
        write_dma_u64(REQUEST_HEADER_OFFSET + 8, plan.sector());
        write_dma_u8(REQUEST_STATUS_OFFSET, REQUEST_STATUS_SENTINEL);
        for index in 0..3 {
            clear_descriptor(index);
        }
        let descriptors = plan
            .descriptors(
                self.device_dma_base + REQUEST_HEADER_OFFSET as u64,
                if plan.kind() == ModernBlockRequestKind::Flush {
                    None
                } else {
                    Some(self.device_dma_base + BOUNCE_OFFSET as u64)
                },
                self.device_dma_base + REQUEST_STATUS_OFFSET as u64,
            )
            .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::RuntimeState));
        for index in 0..usize::from(descriptors.count()) {
            let descriptor = descriptors
                .get(index)
                .unwrap_or_else(|| fail_after_ready(BlockBootstrapFailureStage::RuntimeState));
            write_descriptor(
                descriptor.index() as usize,
                descriptor.address(),
                descriptor.length(),
                descriptor.flags(),
                descriptor.next(),
            );
        }
    }

    fn publish_request(&mut self) {
        let ring = AVAILABLE_RING_OFFSET + 4 + usize::from(self.available_index % 8) * 2;
        write_dma_u16(ring, 0);
        fence(Ordering::Release);
        self.available_index = self.available_index.wrapping_add(1);
        write_dma_u16(AVAILABLE_RING_OFFSET + 2, self.available_index);
        // MmioRegisters::write32 orders the avail.idx RAM store before QueueNotify's MMIO store.
        notify_queue(&mut self.mmio, 0);
    }

    fn wait_for_completion(
        &mut self,
        ticket: BlockTicket,
        plan: ModernBlockRequestPlan,
        deadline: AbsoluteDeadline,
    ) -> BlockCompletionOutcome {
        loop {
            let wait = TrapCall::wait_device(
                block_driver_device_handle(),
                DEVICE_READY_INTERRUPT_PENDING | DEVICE_READY_TERMINAL,
                self.device_sequence,
                deadline,
            )
            .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::RuntimeState));
            let observation =
                match unsafe { invoke(wait) }.and_then(DeviceWaitResult::from_call_success) {
                    Ok(observation) => observation,
                    Err(KernelCallError::Kernel(
                        KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                    )) => return self.reset_active_transport(ticket),
                    Err(_) => fail_after_ready(BlockBootstrapFailureStage::RuntimeState),
                };
            self.device_sequence = observation.readiness_sequence();
            if observation.terminal() {
                fail_after_ready(BlockBootstrapFailureStage::RuntimeState);
            }
            if !observation.interrupt_pending() {
                continue;
            }
            close_interrupt_path(&mut self.mmio)
                .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::RuntimeState));
            let ack = TrapCall::device_acknowledge_interrupt(
                block_driver_device_handle(),
                observation.readiness_sequence(),
            )
            .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::RuntimeState));
            unsafe { invoke(ack) }
                .and_then(|result| {
                    result.expect_device_interrupt_ack(observation.readiness_sequence())
                })
                .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::RuntimeState));

            let observed_used = read_dma_u16(USED_RING_OFFSET + 2);
            if observed_used == self.used_index {
                continue;
            }
            let expected_used = self.used_index.wrapping_add(1);
            if observed_used != expected_used {
                return self.reset_active_transport(ticket);
            }
            fence(Ordering::Acquire);
            let element = USED_RING_OFFSET + 4 + usize::from(self.used_index % 8) * 8;
            let used_id = read_dma_u32(element);
            let used_len = read_dma_u32(element + 4);
            let status = read_dma_u8(REQUEST_STATUS_OFFSET);
            self.used_index = expected_used;
            let outcome = match plan.validate_completion(0, used_id, used_len, status) {
                Ok(()) => BlockCompletionOutcome::Success,
                Err(
                    ModernBlockRequestError::DeviceIoError
                    | ModernBlockRequestError::UnsupportedRequest,
                ) => BlockCompletionOutcome::DeviceError,
                Err(_) => return self.reset_active_transport(ticket),
            };
            self.queue
                .complete(ticket, outcome)
                .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::RuntimeState));
            return self
                .queue
                .take_completion(ticket)
                .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::RuntimeState))
                .outcome();
        }
    }

    fn reset_active_transport(&mut self, ticket: BlockTicket) -> BlockCompletionOutcome {
        reset_modern_device(&mut self.mmio, 0)
            .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::TransportReset));
        self.queue
            .reset_transport()
            .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::RuntimeState));
        self.reactivate_after_reset();
        self.queue
            .take_completion(ticket)
            .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::RuntimeState))
            .outcome()
    }

    fn reset_idle_transport(&mut self) {
        reset_modern_device(&mut self.mmio, 0)
            .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::TransportReset));
        self.queue
            .reset_transport()
            .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::RuntimeState));
        self.reactivate_after_reset();
    }

    fn reactivate_after_reset(&mut self) {
        clear_dma();
        let configuration = activate_after_reset(&mut self.mmio, self.policy, self.placement)
            .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::TransportActivate));
        if configuration != self.configuration {
            fail_after_ready(BlockBootstrapFailureStage::TransportActivate);
        }
        self.available_index = 0;
        self.used_index = 0;
    }
}

#[cfg(target_os = "scriptos")]
#[derive(Clone, Copy)]
struct ReceivedRequest {
    reply: RawHandle,
    envelope: ReceivedInvocationEnvelope,
}

#[cfg(target_os = "scriptos")]
#[derive(Clone, Copy)]
struct MmioRegisters {
    base: *mut u8,
}

#[cfg(target_os = "scriptos")]
impl MmioRegisters {
    fn new(base: u64) -> Option<Self> {
        if base == 0 || base % PAGE_BYTES != 0 || base.checked_add(PAGE_BYTES).is_none() {
            None
        } else {
            Some(Self {
                base: base as *mut u8,
            })
        }
    }
}

#[cfg(target_os = "scriptos")]
impl ModernBlockRegisterAccess for MmioRegisters {
    fn read32(&mut self, offset: u32) -> u32 {
        if u64::from(offset) + 4 > PAGE_BYTES || offset % 4 != 0 {
            fail_after_ready(BlockBootstrapFailureStage::RuntimeState);
        }
        // SAFETY: MM mapped this exact writable page and the transport core only uses aligned
        // modern VirtIO register offsets inside it. The I/O fences order prior register reads
        // and writes before this read, and this read before following RAM accesses.
        unsafe {
            core::arch::asm!("fence io,i", options(nostack, preserves_flags));
            let value = read_volatile(self.base.add(offset as usize).cast::<u32>());
            core::arch::asm!("fence i,rw", options(nostack, preserves_flags));
            value
        }
    }

    fn write32(&mut self, offset: u32, value: u32) {
        if u64::from(offset) + 4 > PAGE_BYTES || offset % 4 != 0 {
            fail_after_ready(BlockBootstrapFailureStage::RuntimeState);
        }
        // SAFETY: same mapping proof as `read32`. The fence orders prior coherent DMA writes
        // (including avail.idx) and MMIO operations before this device-register output.
        unsafe {
            core::arch::asm!("fence iorw,o", options(nostack, preserves_flags));
            write_volatile(self.base.add(offset as usize).cast::<u32>(), value);
        }
    }
}

#[cfg(target_os = "scriptos")]
fn request_id(raw: u64) -> MmSystemMemoryRequestId {
    MmSystemMemoryRequestId::new(raw).unwrap_or_else(|| runtime_native::entry_contract_failure())
}

#[cfg(target_os = "scriptos")]
fn call_mm_until_terminal(
    request: MmSystemMemoryRequest,
    stage: BlockBootstrapFailureStage,
) -> MmSystemMemoryReply {
    retry_root_request(
        || {
            let deadline =
                service_deadline(BLOCK_DRIVER_REQUEST_WINDOW_TICKS).unwrap_or_else(|_| {
                    fail_before_ready(BlockBootstrapFailureStage::Clock, KernelStatus::WrongState)
                });
            match call_mm_once(request, deadline) {
                Ok(MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::Pending))
                | Err(KernelCallError::Kernel(
                    KernelStatus::Cancelled
                    | KernelStatus::DeadlineExceeded
                    | KernelStatus::ClockEpochMismatch,
                )) => Ok(None),
                Ok(reply) => Ok(Some(reply)),
                Err(error) => Err(kernel_call_failure_status(error)),
            }
        },
        yield_once,
        KernelStatus::ResourceExhausted,
    )
    .unwrap_or_else(|status| fail_before_ready(stage, status))
}

#[cfg(target_os = "scriptos")]
fn call_mm_once(
    request: MmSystemMemoryRequest,
    deadline: AbsoluteDeadline,
) -> Result<MmSystemMemoryReply, KernelCallError> {
    let start = TrapCall::mm_system_memory_invoke_start(
        block_driver_memory_endpoint_handle(),
        request,
        RawHandle::INVALID,
        deadline,
    )
    .map_err(KernelCallError::Kernel)?;
    let invocation = unsafe { invoke(start) }
        .and_then(InvocationStartResult::from_call_success)?
        .invocation();
    let result = take_invocation_result(invocation, deadline).and_then(|envelope| {
        match MmSystemMemoryReply::decode(request.operation(), envelope) {
            Ok(reply) => Ok(reply),
            Err(
                MmSystemMemoryProtocolError::Transport(status)
                | MmSystemMemoryProtocolError::Delivery(status),
            ) => Err(KernelCallError::Kernel(status)),
            Err(_) => Err(KernelCallError::NonCanonicalSuccess),
        }
    });
    let close = TrapCall::close_invocation(invocation).map_err(KernelCallError::Kernel);
    let close_result = close
        .and_then(|call| unsafe { invoke(call) })
        .and_then(KernelCallSuccess::expect_empty);
    match (result, close_result) {
        (Ok(reply), Ok(())) => Ok(reply),
        (Err(error), _) => Err(error),
        (Ok(_), Err(error)) => Err(error),
    }
}

#[cfg(target_os = "scriptos")]
fn take_invocation_result(
    invocation: RawHandle,
    initial_deadline: AbsoluteDeadline,
) -> Result<InvocationResultEnvelope, KernelCallError> {
    let mut deadline = initial_deadline;
    let mut cancelled = false;
    loop {
        let wait = TrapCall::wait_invocation_terminal(invocation, 0, deadline)
            .map_err(KernelCallError::Kernel)?;
        match unsafe { invoke(wait) }.and_then(IpcWaitResult::from_invocation_call_success) {
            Ok(_) => break,
            Err(KernelCallError::Kernel(
                KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
            )) => {
                if !cancelled {
                    let cancel =
                        TrapCall::invocation_cancel(invocation).map_err(KernelCallError::Kernel)?;
                    match unsafe { invoke(cancel) }.and_then(KernelCallSuccess::expect_empty) {
                        Ok(())
                        | Err(KernelCallError::Kernel(
                            KernelStatus::AlreadyCompleted | KernelStatus::Cancelled,
                        )) => {}
                        Err(error) => return Err(error),
                    }
                    cancelled = true;
                }
                deadline = service_deadline(BLOCK_DRIVER_REQUEST_WINDOW_TICKS)?;
            }
            Err(error) => return Err(error),
        }
    }
    let take = TrapCall::invocation_take_result(
        invocation,
        RESULT_BYTES.0.get() as u64,
        INVOCATION_RESULT_ENVELOPE_MAX_BYTES as u64,
    )
    .map_err(KernelCallError::Kernel)?;
    // SAFETY: the sole driver thread owns RESULT_BYTES while TakeResult writes it; decoding
    // uses only the length accepted by the delivery envelope after the trap returns.
    let delivery =
        unsafe { invoke(take) }.and_then(InvocationTakeResultDelivery::from_call_success)?;
    // SAFETY: TakeResult copied this exact bounded prefix and the sole thread consumes it before
    // another result delivery.
    let bytes = unsafe { &(&*RESULT_BYTES.0.get())[..delivery.envelope_bytes()] };
    InvocationResultEnvelope::decode(bytes).map_err(|_| KernelCallError::NonCanonicalSuccess)
}

#[cfg(target_os = "scriptos")]
fn map_mmio(descriptor: DeviceMmioMapDescriptor) -> Result<(), KernelCallError> {
    let deadline = service_deadline(BLOCK_DRIVER_REQUEST_WINDOW_TICKS)?;
    let snapshot = snapshot_control(&descriptor.to_le_bytes())?;
    let call = TrapCall::device_map_mmio(block_driver_device_handle(), snapshot.handle(), deadline)
        .map_err(KernelCallError::Kernel);
    // SAFETY: the immutable descriptor snapshot is live through this call; no Rust reference
    // to the newly mapped aperture exists before the checked mapping result returns.
    let result = call
        .and_then(|call| unsafe { invoke(call) })
        .and_then(|success| success.expect_device_mmio_map(descriptor));
    close_snapshot(snapshot)?;
    result
}

#[cfg(target_os = "scriptos")]
fn bind_dma(descriptor: DeviceDmaBindDescriptor) -> Result<u64, KernelCallError> {
    let deadline = service_deadline(BLOCK_DRIVER_REQUEST_WINDOW_TICKS)?;
    let snapshot = snapshot_control(&descriptor.to_le_bytes())?;
    let call = TrapCall::device_bind_dma(block_driver_device_handle(), snapshot.handle(), deadline)
        .map_err(KernelCallError::Kernel);
    // SAFETY: the descriptor snapshot and pinned Buffer remain live. The driver owns the DMA
    // window and establishes no Rust slice to it while DeviceBindDma changes custody.
    let result = call
        .and_then(|call| unsafe { invoke(call) })
        .and_then(|success| success.expect_device_dma_bind(descriptor));
    close_snapshot(snapshot)?;
    result
}

#[cfg(target_os = "scriptos")]
fn describe_block_namespace(
) -> Result<shared::kernel_abi::DeviceBlockNamespaceObservation, KernelCallError> {
    let deadline = service_deadline(BLOCK_DRIVER_REQUEST_WINDOW_TICKS)?;
    let call = TrapCall::device_describe_block_namespace(block_driver_device_handle(), deadline)
        .map_err(KernelCallError::Kernel)?;
    unsafe { invoke(call) }.and_then(KernelCallSuccess::expect_device_block_namespace)
}

#[cfg(target_os = "scriptos")]
fn snapshot_control(bytes: &[u8]) -> Result<ControlBufferSnapshot, KernelCallError> {
    if bytes.is_empty() || bytes.len() > 64 {
        return Err(KernelCallError::Kernel(KernelStatus::InvalidDescriptor));
    }
    // SAFETY: the sole driver thread synchronously snapshots this prefix before reuse.
    unsafe { (&mut *CONTROL_BYTES.0.get())[..bytes.len()].copy_from_slice(bytes) };
    let deadline = service_deadline(BLOCK_DRIVER_REQUEST_WINDOW_TICKS)?;
    let call = TrapCall::snapshot_control_buffer(
        block_driver_process_self_handle(),
        CONTROL_BYTES.0.get() as u64,
        bytes.len() as u64,
        deadline,
    )
    .map_err(KernelCallError::Kernel)?;
    // SAFETY: CONTROL_BYTES holds the initialized prefix and is private to this thread for
    // the synchronous copyin; only the new control Buffer survives this call.
    unsafe { invoke(call) }
        .and_then(|result| ControlBufferSnapshot::from_call_success(result, bytes.len() as u64))
}

#[cfg(target_os = "scriptos")]
fn close_snapshot(snapshot: ControlBufferSnapshot) -> Result<(), KernelCallError> {
    let close =
        TrapCall::close_control_buffer(snapshot.handle()).map_err(KernelCallError::Kernel)?;
    unsafe { invoke(close) }.and_then(KernelCallSuccess::expect_empty)
}

#[cfg(target_os = "scriptos")]
fn describe_buffer(
    buffer: RawHandle,
    deadline: AbsoluteDeadline,
) -> Result<BufferLocalWindowObservation, KernelCallError> {
    let call = TrapCall::buffer_describe_local_window(buffer, deadline)
        .map_err(KernelCallError::Kernel)?;
    unsafe { invoke(call) }
        .and_then(RuntimeBufferObservation::from_call_success)
        .map(RuntimeBufferObservation::get)
}

#[cfg(target_os = "scriptos")]
fn transport_policy() -> ModernBlockPolicy {
    ModernBlockPolicy::new(
        0,
        BLOCK_DRIVER_QUEUE_SIZE,
        BLOCK_DRIVER_REQUIRED_FEATURES,
        0,
        BLOCK_DRIVER_FORBIDDEN_FEATURES,
    )
    .unwrap_or_else(|| runtime_native::entry_contract_failure())
}

#[cfg(target_os = "scriptos")]
fn queue_placement(device_base: u64) -> Option<SplitQueuePlacement> {
    SplitQueuePlacement::new(
        device_base.checked_add(DESCRIPTOR_TABLE_OFFSET as u64)?,
        device_base.checked_add(AVAILABLE_RING_OFFSET as u64)?,
        device_base.checked_add(USED_RING_OFFSET as u64)?,
    )
}

#[cfg(target_os = "scriptos")]
fn request_plan(
    configuration: ModernBlockConfiguration,
    block_namespace: shared::kernel_abi::DeviceBlockNamespaceObservation,
    ticket: BlockTicket,
    request: BlockRequest,
) -> Result<ModernBlockRequestPlan, ModernBlockRequestError> {
    let (kind, lba, blocks, data_bytes) = match request {
        BlockRequest::Read {
            lba, block_count, ..
        } => (
            ModernBlockRequestKind::Read,
            lba,
            block_count,
            Some(ticket.transfer_bytes()),
        ),
        BlockRequest::Write {
            lba, block_count, ..
        } => (
            ModernBlockRequestKind::Write,
            lba,
            block_count,
            Some(ticket.transfer_bytes()),
        ),
        BlockRequest::Flush => (ModernBlockRequestKind::Flush, 0, 0, None),
    };
    let physical_lba = if kind == ModernBlockRequestKind::Flush {
        0
    } else {
        block_namespace
            .physical_lba(lba)
            .ok_or(ModernBlockRequestError::RequestOutOfRange)?
    };
    ModernBlockRequestPlan::new(
        configuration.capacity_blocks(),
        configuration.logical_block_bytes(),
        kind,
        physical_lba,
        blocks,
        data_bytes,
        BLOCK_DRIVER_MAX_TRANSFER_BYTES,
    )
}

#[cfg(target_os = "scriptos")]
fn authorized_raw_store(caller: ReceivedCallerIdentity) -> bool {
    caller.is_well_formed()
        && caller.subject_kind == ReceivedSubjectKind::BootRoot
        && caller.issuer_kind == ReceivedIssuerKind::BootServiceSet
        && caller.subject_role == RAW_STORE_ROOT_ROLE
}

#[cfg(target_os = "scriptos")]
fn commit_reply(reply: RawHandle, status: BlockServiceProviderStatus) {
    let call = TrapCall::block_service_reply_commit(reply, status)
        .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::RuntimeState));
    match unsafe { invoke(call) }.and_then(KernelCallSuccess::expect_empty) {
        Ok(())
        | Err(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
            | KernelStatus::Cancelled
            | KernelStatus::StaleHandle
            | KernelStatus::AlreadyCompleted,
        )) => {}
        Err(_) => fail_after_ready(BlockBootstrapFailureStage::RuntimeState),
    }
}

#[cfg(target_os = "scriptos")]
fn commit_namespace_reply(reply: RawHandle, observation: BlockNamespaceReply) {
    let call = TrapCall::block_namespace_reply_commit(reply, observation)
        .unwrap_or_else(|_| fail_after_ready(BlockBootstrapFailureStage::RuntimeState));
    match unsafe { invoke(call) }.and_then(KernelCallSuccess::expect_empty) {
        Ok(())
        | Err(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
            | KernelStatus::Cancelled
            | KernelStatus::StaleHandle
            | KernelStatus::AlreadyCompleted,
        )) => {}
        Err(_) => fail_after_ready(BlockBootstrapFailureStage::RuntimeState),
    }
}

#[cfg(target_os = "scriptos")]
fn mm_provider_failure_status(status: MmSystemMemoryProviderStatus) -> KernelStatus {
    match status {
        MmSystemMemoryProviderStatus::InvalidRequest => KernelStatus::InvalidDescriptor,
        MmSystemMemoryProviderStatus::NotAuthorized => KernelStatus::OperationDenied,
        MmSystemMemoryProviderStatus::CapacityExceeded => KernelStatus::ResourceExhausted,
        MmSystemMemoryProviderStatus::Pending => KernelStatus::WouldBlock,
        MmSystemMemoryProviderStatus::StaleRequest
        | MmSystemMemoryProviderStatus::WrongPhase
        | MmSystemMemoryProviderStatus::Unavailable => KernelStatus::WrongState,
        MmSystemMemoryProviderStatus::Success => KernelStatus::AbiRevisionMismatch,
    }
}

#[cfg(target_os = "scriptos")]
fn now() -> Result<BootMonotonicInstant, KernelCallError> {
    let call =
        TrapCall::clock_now(block_driver_boot_clock_handle()).map_err(KernelCallError::Kernel)?;
    unsafe { invoke(call) }.and_then(BootMonotonicInstant::from_call_success)
}

#[cfg(target_os = "scriptos")]
fn service_deadline(relative_ticks: u64) -> Result<AbsoluteDeadline, KernelCallError> {
    now()?
        .checked_add_ticks(relative_ticks)
        .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
}

#[cfg(target_os = "scriptos")]
fn fail_before_ready(stage: BlockBootstrapFailureStage, status: KernelStatus) -> ! {
    let digest = block_driver_failure_digest(stage as u32, status as u32);
    if let Ok(call) = TrapCall::boot_root_ready_failed(status as u32, digest) {
        let _ = unsafe { invoke(call) };
    }
    runtime_native::entry_contract_failure()
}

#[cfg(target_os = "scriptos")]
fn fail_after_ready(stage: BlockBootstrapFailureStage) -> ! {
    let call = TrapCall::process_exit_declare(KernelStatus::WrongState as u32, stage as u32);
    let _ = unsafe { invoke(call) };
    runtime_native::entry_contract_failure()
}

#[cfg(target_os = "scriptos")]
fn yield_once() {
    match unsafe { invoke(TrapCall::yield_now()) }.and_then(KernelCallSuccess::expect_empty) {
        Ok(()) => {}
        Err(_) => {
            spin_loop();
            runtime_native::entry_contract_failure();
        }
    }
}

#[cfg(target_os = "scriptos")]
fn dma_cpu_base() -> u64 {
    DRIVER_DMA.0.get() as u64
}

#[cfg(target_os = "scriptos")]
fn clear_dma() {
    for offset in 0..DMA_BYTES {
        write_dma_u8(offset, 0);
    }
    fence(Ordering::Release);
}

/// # Safety
/// `dma_base` covers the driver's complete DMA region. Its sole request has completed or the
/// device reset has finished, and the caller has already copied any successful read result.
/// No device or CPU may access the payload until this erasure finishes. Transport indices and
/// ring metadata remain live and must not be cleared between requests.
#[cfg(any(target_os = "scriptos", test))]
unsafe fn erase_completed_payload(dma_base: *mut u8) {
    const _: () = assert!(
        BOUNCE_OFFSET + shared::system_boot::BLOCK_DRIVER_MAX_TRANSFER_BYTES as usize == DMA_BYTES
    );
    for offset in BOUNCE_OFFSET..DMA_BYTES {
        // SAFETY: the caller proves completed DMA custody and the fixed region bounds above.
        unsafe { core::ptr::write_volatile(dma_base.add(offset), 0) };
    }
    core::sync::atomic::fence(core::sync::atomic::Ordering::Release);
}

#[cfg(target_os = "scriptos")]
fn copy_client_to_bounce(
    request: BlockRequest,
    observation: BufferLocalWindowObservation,
    bytes: usize,
) {
    let offset = match request {
        BlockRequest::Write { buffer_offset, .. } => buffer_offset,
        BlockRequest::Read { .. } | BlockRequest::Flush => {
            fail_after_ready(BlockBootstrapFailureStage::RuntimeState)
        }
    };
    let source = observation
        .gva()
        .checked_add(offset)
        .unwrap_or_else(|| fail_after_ready(BlockBootstrapFailureStage::RuntimeState))
        as *const u8;
    for index in 0..bytes {
        // SAFETY: the adapter revalidated the exact provider mapping and queue validation proved
        // `offset + bytes` is inside it. The bounce range is the exclusive pinned DMA page.
        let byte = unsafe { read_volatile(source.add(index)) };
        write_dma_u8(BOUNCE_OFFSET + index, byte);
    }
    fence(Ordering::Release);
}

#[cfg(target_os = "scriptos")]
fn copy_bounce_to_client(
    request: BlockRequest,
    observation: BufferLocalWindowObservation,
    bytes: usize,
) {
    let offset = match request {
        BlockRequest::Read { buffer_offset, .. } => buffer_offset,
        BlockRequest::Write { .. } | BlockRequest::Flush => {
            fail_after_ready(BlockBootstrapFailureStage::RuntimeState)
        }
    };
    let destination = observation
        .gva()
        .checked_add(offset)
        .unwrap_or_else(|| fail_after_ready(BlockBootstrapFailureStage::RuntimeState))
        as *mut u8;
    fence(Ordering::Acquire);
    for index in 0..bytes {
        let byte = read_dma_u8(BOUNCE_OFFSET + index);
        // SAFETY: the adapter revalidated an exact RW provider mapping and queue validation proved
        // `offset + bytes` is inside it.
        unsafe { write_volatile(destination.add(index), byte) };
    }
}

#[cfg(target_os = "scriptos")]
fn clear_descriptor(index: usize) {
    let offset = DESCRIPTOR_TABLE_OFFSET + index * 16;
    write_dma_u64(offset, 0);
    write_dma_u32(offset + 8, 0);
    write_dma_u16(offset + 12, 0);
    write_dma_u16(offset + 14, 0);
}

#[cfg(target_os = "scriptos")]
fn write_descriptor(index: usize, address: u64, length: u32, flags: u16, next: u16) {
    if index >= 3 {
        fail_after_ready(BlockBootstrapFailureStage::RuntimeState);
    }
    let offset = DESCRIPTOR_TABLE_OFFSET + index * 16;
    write_dma_u64(offset, address);
    write_dma_u32(offset + 8, length);
    write_dma_u16(offset + 12, flags);
    write_dma_u16(offset + 14, next);
}

#[cfg(target_os = "scriptos")]
fn dma_ptr(offset: usize, bytes: usize) -> *mut u8 {
    if offset.checked_add(bytes).is_none_or(|end| end > DMA_BYTES) {
        fail_after_ready(BlockBootstrapFailureStage::RuntimeState);
    }
    // SAFETY: bounds are checked above; the exact region has one CPU owner.
    unsafe { DRIVER_DMA.0.get().cast::<u8>().add(offset) }
}

#[cfg(target_os = "scriptos")]
fn read_dma_u8(offset: usize) -> u8 {
    // SAFETY: `dma_ptr` proves one-byte bounds and volatile is required for device-shared memory.
    unsafe { read_volatile(dma_ptr(offset, 1).cast_const()) }
}

#[cfg(target_os = "scriptos")]
fn write_dma_u8(offset: usize, value: u8) {
    // SAFETY: `dma_ptr` proves one-byte bounds and the driver is the sole CPU writer.
    unsafe { write_volatile(dma_ptr(offset, 1), value) }
}

#[cfg(target_os = "scriptos")]
fn read_dma_u16(offset: usize) -> u16 {
    if offset % 2 != 0 {
        fail_after_ready(BlockBootstrapFailureStage::RuntimeState);
    }
    // SAFETY: alignment and bounds are checked; device-shared reads are volatile.
    unsafe { read_volatile(dma_ptr(offset, 2).cast::<u16>()) }
}

#[cfg(target_os = "scriptos")]
fn write_dma_u16(offset: usize, value: u16) {
    if offset % 2 != 0 {
        fail_after_ready(BlockBootstrapFailureStage::RuntimeState);
    }
    // SAFETY: alignment and bounds are checked; driver owns CPU writes.
    unsafe { write_volatile(dma_ptr(offset, 2).cast::<u16>(), value) }
}

#[cfg(target_os = "scriptos")]
fn read_dma_u32(offset: usize) -> u32 {
    if offset % 4 != 0 {
        fail_after_ready(BlockBootstrapFailureStage::RuntimeState);
    }
    // SAFETY: alignment and bounds are checked; device-shared reads are volatile.
    unsafe { read_volatile(dma_ptr(offset, 4).cast::<u32>()) }
}

#[cfg(target_os = "scriptos")]
fn write_dma_u32(offset: usize, value: u32) {
    if offset % 4 != 0 {
        fail_after_ready(BlockBootstrapFailureStage::RuntimeState);
    }
    // SAFETY: alignment and bounds are checked; driver owns CPU writes.
    unsafe { write_volatile(dma_ptr(offset, 4).cast::<u32>(), value) }
}

#[cfg(target_os = "scriptos")]
fn write_dma_u64(offset: usize, value: u64) {
    if offset % 8 != 0 {
        fail_after_ready(BlockBootstrapFailureStage::RuntimeState);
    }
    // SAFETY: alignment and bounds are checked; driver owns CPU writes.
    unsafe { write_volatile(dma_ptr(offset, 8).cast::<u64>(), value) }
}

#[cfg(not(target_os = "scriptos"))]
fn main() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completed_payload_erasure_preserves_live_transport_and_surrounding_memory() {
        let mut memory = [0xa5u8; DMA_BYTES + 16];
        for (index, byte) in memory[8 + BOUNCE_OFFSET..8 + DMA_BYTES]
            .iter_mut()
            .enumerate()
        {
            *byte = (index % 251 + 1) as u8;
        }
        // SAFETY: this CPU-only test owns the complete region and no device is attached.
        unsafe { erase_completed_payload(memory.as_mut_ptr().add(8)) };
        assert!(memory[..8 + BOUNCE_OFFSET].iter().all(|byte| *byte == 0xa5));
        assert!(memory[8 + BOUNCE_OFFSET..8 + DMA_BYTES]
            .iter()
            .all(|byte| *byte == 0));
        assert!(memory[8 + DMA_BYTES..].iter().all(|byte| *byte == 0xa5));
    }
}
