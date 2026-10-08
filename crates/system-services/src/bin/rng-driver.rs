//! SYSTEM VirtIO entropy-source root: MM-owned mappings, Device-owned transport and one bounded batch.
//!
//! The driver publishes raw device samples to the later Entropy Service. It does not credit
//! entropy, claim `CryptoReady`, expose a physical lease or accept caller-provided source identity.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(all(target_os = "scriptos", not(target_endian = "little")))]
compile_error!("the ScriptOS VirtIO rng root requires a little-endian target");
#[cfg(all(target_os = "scriptos", not(target_pointer_width = "64")))]
compile_error!("the ScriptOS VirtIO rng root requires a 64-bit target");
#[cfg(all(
    target_os = "scriptos",
    feature = "m1-boot",
    not(feature = "c4-memory-import")
))]
compile_error!("the ScriptOS M1 VirtIO rng root requires c4-memory-import");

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
    kernel_call_failure_status, retry_root_request, validate_rng_completion,
    RngBootstrapFailureStage,
};
#[cfg(all(target_os = "scriptos", feature = "c4-memory-import"))]
use shared::system_boot::c4_rng_driver_ready_contract_digest as rng_driver_ready_contract_digest;
#[cfg(all(target_os = "scriptos", not(feature = "c4-memory-import")))]
use shared::system_boot::rng_driver_ready_contract_digest;
#[cfg(target_os = "scriptos")]
use shared::{
    device_gateway::DmaDirection,
    entropy_source::{
        EntropySourceProviderStatus, EntropySourceRequest, ENTROPY_SOURCE_BATCH_BYTES,
    },
    kernel_abi::{
        AbsoluteDeadline, BufferLocalWindowObservation, DeviceDmaBindDescriptor,
        DeviceMmioMapDescriptor, InvocationResultEnvelope, KernelStatus, RawHandle,
        ReceivedCallerIdentity, ReceivedInvocationEnvelope, ReceivedIssuerKind,
        ReceivedSubjectKind, BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE, DEVICE_READY_INTERRUPT_PENDING,
        DEVICE_READY_TERMINAL, INVOCATION_RESULT_ENVELOPE_MAX_BYTES,
        RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES,
    },
    memory_service::{
        MmDeviceLayoutSpec, MmSystemMemoryProtocolError, MmSystemMemoryProviderStatus,
        MmSystemMemoryReply, MmSystemMemoryRequest, MmSystemMemoryRequestId,
    },
    startup_abi::StartupEnvironment,
    system_boot::{
        rng_driver_boot_clock_handle, rng_driver_device_handle, rng_driver_failure_digest,
        rng_driver_memory_endpoint_handle, rng_driver_process_self_handle,
        rng_driver_source_endpoint_handle, C3_ENTROPY_ROOT_INDEX, C3_ROOT_ROLE_IDS,
        RNG_DRIVER_DMA_PAGE_COUNT, RNG_DRIVER_DMA_PROFILE_KEY, RNG_DRIVER_ENTRY_CONTRACT_ID,
        RNG_DRIVER_FORBIDDEN_FEATURES, RNG_DRIVER_QUEUE_SIZE, RNG_DRIVER_RECEIVE_WINDOW_TICKS,
        RNG_DRIVER_REQUEST_WINDOW_TICKS, RNG_DRIVER_REQUIRED_FEATURES,
    },
};
#[cfg(target_os = "scriptos")]
use virtio_mmio_core::{
    activate_after_reset, close_interrupt_path, ensure_operational, notify_queue, reset_device,
    reset_modern_device, ModernMmioRegisterAccess, ModernTransportConfiguration,
    ModernTransportPolicy, SplitQueuePlacement, VIRTIO_F_VERSION_1,
};

#[cfg(target_os = "scriptos")]
const PAGE_BYTES: u64 = 4096;
#[cfg(target_os = "scriptos")]
const DMA_BYTES: usize = RNG_DRIVER_DMA_PAGE_COUNT as usize * PAGE_BYTES as usize;
#[cfg(target_os = "scriptos")]
const MMIO_MAPPING_KEY: u64 = 1;
#[cfg(target_os = "scriptos")]
const DMA_BINDING_KEY: u64 = 1;
#[cfg(target_os = "scriptos")]
const VIRTIO_DEVICE_ENTROPY: u32 = 4;
#[cfg(target_os = "scriptos")]
const DESCRIPTOR_TABLE_OFFSET: usize = 0;
#[cfg(target_os = "scriptos")]
const AVAILABLE_RING_OFFSET: usize = 128;
#[cfg(target_os = "scriptos")]
const USED_RING_OFFSET: usize = 160;
#[cfg(target_os = "scriptos")]
const SAMPLE_OFFSET: usize = PAGE_BYTES as usize;
#[cfg(target_os = "scriptos")]
const VIRTQ_DESC_F_WRITE: u16 = 2;
#[cfg(target_os = "scriptos")]
const ENTROPY_ROOT_ROLE: u64 = C3_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize];

#[cfg(target_os = "scriptos")]
#[repr(C, align(4096))]
struct DriverDmaRegion(UnsafeCell<[u8; DMA_BYTES]>);

#[cfg(target_os = "scriptos")]
// SAFETY: rng-v1.1 has one runtime thread and all device visibility is explicitly fenced.
unsafe impl Sync for DriverDmaRegion {}

#[cfg(target_os = "scriptos")]
#[link_section = ".scriptos.dma"]
static DRIVER_DMA: DriverDmaRegion = DriverDmaRegion(UnsafeCell::new([0; DMA_BYTES]));

#[cfg(target_os = "scriptos")]
struct Scratch<const N: usize>(UnsafeCell<[u8; N]>);

#[cfg(target_os = "scriptos")]
// SAFETY: the sole driver thread consumes each scratch prefix synchronously before reuse.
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
runtime_native::scriptos_native_entry!(rng_main);

#[cfg(target_os = "scriptos")]
fn rng_main(context: StartupContext<'static>) -> ! {
    let data = context.data();
    let header = data.header();
    if header.entry_contract != RNG_DRIVER_ENTRY_CONTRACT_ID
        || header.argv_count != 0
        || header.environment != StartupEnvironment::NoEnvironment
        || data.require_absent_provisioning().is_err()
    {
        fail_before_ready(
            RngBootstrapFailureStage::EntryContract,
            KernelStatus::AbiRevisionMismatch,
        );
    }
    let _ = now().unwrap_or_else(|error| {
        fail_before_ready(
            RngBootstrapFailureStage::Clock,
            kernel_call_failure_status(error),
        )
    });

    let mmio_spec = MmDeviceLayoutSpec::new(1, 12, true).unwrap_or_else(|| {
        fail_before_ready(
            RngBootstrapFailureStage::MmioLayout,
            KernelStatus::AbiRevisionMismatch,
        )
    });
    let reserve_request = MmSystemMemoryRequest::Reserve {
        request: request_id(1),
        spec: mmio_spec,
    };
    let (mmio_reservation, mmio_gva) =
        match call_mm_until_terminal(reserve_request, RngBootstrapFailureStage::MmioLayout) {
            MmSystemMemoryReply::Reserved { reservation, gva } => (reservation, gva),
            MmSystemMemoryReply::Failed(status) => fail_before_ready(
                RngBootstrapFailureStage::MmioLayout,
                mm_provider_failure_status(status),
            ),
            _ => fail_before_ready(
                RngBootstrapFailureStage::MmioLayout,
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
            RngBootstrapFailureStage::MmioMap,
            KernelStatus::AbiRevisionMismatch,
        )
    });
    map_mmio(mmio_descriptor).unwrap_or_else(|error| {
        fail_before_ready(
            RngBootstrapFailureStage::MmioMap,
            kernel_call_failure_status(error),
        )
    });

    let dma_request = MmSystemMemoryRequest::AcquirePinnedDmaWindow {
        request: request_id(2),
        profile_key: RNG_DRIVER_DMA_PROFILE_KEY,
    };
    let (dma_buffer, dma_gva, dma_length) =
        match call_mm_until_terminal(dma_request, RngBootstrapFailureStage::DmaWindow) {
            MmSystemMemoryReply::PinnedDmaWindow {
                buffer,
                gva,
                length,
            } => (buffer, gva, length),
            MmSystemMemoryReply::Failed(status) => fail_before_ready(
                RngBootstrapFailureStage::DmaWindow,
                mm_provider_failure_status(status),
            ),
            _ => fail_before_ready(
                RngBootstrapFailureStage::DmaWindow,
                KernelStatus::AbiRevisionMismatch,
            ),
        };
    if dma_gva != dma_cpu_base() || dma_length != DMA_BYTES as u64 {
        fail_before_ready(
            RngBootstrapFailureStage::DmaWindow,
            KernelStatus::AbiRevisionMismatch,
        );
    }

    let dma_descriptor = DeviceDmaBindDescriptor::new(
        DMA_BINDING_KEY,
        dma_buffer,
        0,
        dma_length,
        DmaDirection::DeviceWrites,
    )
    .unwrap_or_else(|| {
        fail_before_ready(
            RngBootstrapFailureStage::DmaBind,
            KernelStatus::AbiRevisionMismatch,
        )
    });
    let device_dma_base = bind_dma(dma_descriptor).unwrap_or_else(|error| {
        fail_before_ready(
            RngBootstrapFailureStage::DmaBind,
            kernel_call_failure_status(error),
        )
    });

    clear_dma();
    let mut mmio = MmioRegisters::new(mmio_gva).unwrap_or_else(|| {
        fail_before_ready(
            RngBootstrapFailureStage::MmioMap,
            KernelStatus::AbiRevisionMismatch,
        )
    });
    reset_device(&mut mmio).unwrap_or_else(|_| {
        fail_before_ready(
            RngBootstrapFailureStage::TransportReset,
            KernelStatus::WrongState,
        )
    });
    let policy = transport_policy();
    let placement = queue_placement(device_dma_base).unwrap_or_else(|| {
        fail_before_ready(
            RngBootstrapFailureStage::DmaBind,
            KernelStatus::AbiRevisionMismatch,
        )
    });
    let configuration = activate_after_reset(&mut mmio, policy, placement).unwrap_or_else(|_| {
        fail_before_ready(
            RngBootstrapFailureStage::TransportActivate,
            KernelStatus::WrongState,
        )
    });

    let ready = TrapCall::boot_root_ready(rng_driver_ready_contract_digest())
        .unwrap_or_else(|status| fail_before_ready(RngBootstrapFailureStage::Ready, status));
    unsafe { invoke(ready) }
        .and_then(KernelCallSuccess::expect_empty)
        .unwrap_or_else(|error| {
            fail_before_ready(
                RngBootstrapFailureStage::Ready,
                kernel_call_failure_status(error),
            )
        });

    DriverRuntime {
        mmio,
        configuration,
        policy,
        placement,
        device_dma_base,
        available_index: 0,
        used_index: 0,
        endpoint_sequence: 0,
        device_sequence: 0,
        source_epoch: 1,
        batch_sequence: 0,
        _mmio_reservation: mmio_reservation,
        _dma_buffer: dma_buffer,
    }
    .serve()
}

#[cfg(target_os = "scriptos")]
struct DriverRuntime {
    mmio: MmioRegisters,
    configuration: ModernTransportConfiguration,
    policy: ModernTransportPolicy,
    placement: SplitQueuePlacement,
    device_dma_base: u64,
    available_index: u16,
    used_index: u16,
    endpoint_sequence: u64,
    device_sequence: u64,
    source_epoch: u64,
    batch_sequence: u64,
    _mmio_reservation: shared::kernel_abi::VirtualLayoutReservationId,
    _dma_buffer: RawHandle,
}

#[cfg(target_os = "scriptos")]
impl DriverRuntime {
    fn serve(mut self) -> ! {
        loop {
            let received = self.receive();
            if !authorized_entropy_service(received.envelope.origin) {
                commit_reply(
                    received.reply,
                    EntropySourceProviderStatus::NotAuthorized,
                    0,
                    0,
                );
                continue;
            }
            let request = match EntropySourceRequest::decode(received.envelope) {
                Ok(request) => request,
                Err(_) => {
                    commit_reply(
                        received.reply,
                        EntropySourceProviderStatus::InvalidRequest,
                        0,
                        0,
                    );
                    continue;
                }
            };
            let baseline = match describe_buffer(request.buffer(), received.envelope.deadline) {
                Ok(observation) if valid_window(request, observation) => observation,
                _ => {
                    commit_reply(
                        received.reply,
                        EntropySourceProviderStatus::Unavailable,
                        0,
                        0,
                    );
                    continue;
                }
            };
            let status = self.execute(request, baseline, received.envelope.deadline);
            match status {
                EntropySourceProviderStatus::Success => {
                    self.batch_sequence = self.batch_sequence.checked_add(1).unwrap_or_else(|| {
                        fail_after_ready(RngBootstrapFailureStage::RuntimeState)
                    });
                    commit_reply(
                        received.reply,
                        status,
                        self.source_epoch,
                        self.batch_sequence,
                    );
                }
                _ => commit_reply(received.reply, status, 0, 0),
            }
        }
    }

    fn receive(&mut self) -> ReceivedRequest {
        loop {
            let deadline = service_deadline(RNG_DRIVER_RECEIVE_WINDOW_TICKS)
                .unwrap_or_else(|_| fail_after_ready(RngBootstrapFailureStage::Clock));
            let wait = TrapCall::wait_endpoint_request(
                rng_driver_source_endpoint_handle(),
                self.endpoint_sequence,
                deadline,
            )
            .unwrap_or_else(|_| fail_after_ready(RngBootstrapFailureStage::RuntimeState));
            match unsafe { invoke(wait) }.and_then(IpcWaitResult::from_endpoint_call_success) {
                Ok(observation) => self.endpoint_sequence = observation.readiness_sequence(),
                Err(KernelCallError::Kernel(
                    KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                )) => continue,
                Err(_) => fail_after_ready(RngBootstrapFailureStage::RuntimeState),
            }

            let deadline = service_deadline(RNG_DRIVER_RECEIVE_WINDOW_TICKS)
                .unwrap_or_else(|_| fail_after_ready(RngBootstrapFailureStage::Clock));
            let receive = TrapCall::endpoint_receive(
                rng_driver_source_endpoint_handle(),
                RECEIVE_BYTES.0.get() as u64,
                RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64,
                deadline,
            )
            .unwrap_or_else(|_| fail_after_ready(RngBootstrapFailureStage::RuntimeState));
            // SAFETY: the sole driver thread owns RECEIVE_BYTES until copyout returns; it
            // decodes only the successful bounded delivery prefix before the next Receive.
            let delivery = match unsafe { invoke(receive) }
                .and_then(EndpointReceiveDelivery::from_call_success)
            {
                Ok(delivery) => delivery,
                Err(KernelCallError::Kernel(
                    KernelStatus::WouldBlock
                    | KernelStatus::DeadlineExceeded
                    | KernelStatus::ClockEpochMismatch,
                )) => continue,
                Err(_) => fail_after_ready(RngBootstrapFailureStage::RuntimeState),
            };
            let reply = delivery
                .reply()
                .unwrap_or_else(|| fail_after_ready(RngBootstrapFailureStage::RuntimeState));
            // SAFETY: Receive copied this bounded prefix; the sole thread consumes it before reuse.
            let bytes = unsafe { &(&*RECEIVE_BYTES.0.get())[..delivery.envelope_bytes()] };
            let envelope = ReceivedInvocationEnvelope::decode(bytes)
                .unwrap_or_else(|_| fail_after_ready(RngBootstrapFailureStage::RuntimeState));
            return ReceivedRequest { reply, envelope };
        }
    }

    fn execute(
        &mut self,
        request: EntropySourceRequest,
        baseline: BufferLocalWindowObservation,
        deadline: AbsoluteDeadline,
    ) -> EntropySourceProviderStatus {
        if ensure_operational(&mut self.mmio).is_err() {
            self.reset_transport();
            return EntropySourceProviderStatus::Unavailable;
        }
        let fresh = match describe_buffer(request.buffer(), deadline) {
            Ok(observation) if observation == baseline && valid_window(request, observation) => {
                observation
            }
            _ => return EntropySourceProviderStatus::Unavailable,
        };
        clear_sample();
        let mut filled = 0u32;
        while filled < ENTROPY_SOURCE_BATCH_BYTES as u32 {
            let remaining = ENTROPY_SOURCE_BATCH_BYTES as u32 - filled;
            self.prepare_request(filled, remaining);
            self.publish_request();
            match self.wait_for_completion(deadline, remaining) {
                Ok(written) => filled += written,
                Err(status) => return status,
            }
        }
        let after = match describe_buffer(request.buffer(), deadline) {
            Ok(observation) if observation == fresh && valid_window(request, observation) => {
                observation
            }
            _ => return EntropySourceProviderStatus::Unavailable,
        };
        copy_sample_to_client(request, after);
        EntropySourceProviderStatus::Success
    }

    fn prepare_request(&mut self, filled: u32, remaining: u32) {
        if remaining == 0
            || u64::from(filled)
                .checked_add(u64::from(remaining))
                .is_none_or(|end| end > ENTROPY_SOURCE_BATCH_BYTES)
        {
            fail_after_ready(RngBootstrapFailureStage::RuntimeState);
        }
        let sample_address = self
            .device_dma_base
            .checked_add(SAMPLE_OFFSET as u64)
            .and_then(|address| address.checked_add(u64::from(filled)))
            .unwrap_or_else(|| fail_after_ready(RngBootstrapFailureStage::RuntimeState));
        clear_descriptor(0);
        write_descriptor(0, sample_address, remaining, VIRTQ_DESC_F_WRITE, 0);
    }

    fn publish_request(&mut self) {
        let ring = AVAILABLE_RING_OFFSET
            + 4
            + usize::from(self.available_index % RNG_DRIVER_QUEUE_SIZE as u16) * 2;
        write_dma_u16(ring, 0);
        fence(Ordering::Release);
        self.available_index = self.available_index.wrapping_add(1);
        write_dma_u16(AVAILABLE_RING_OFFSET + 2, self.available_index);
        notify_queue(&mut self.mmio, 0);
    }

    fn wait_for_completion(
        &mut self,
        deadline: AbsoluteDeadline,
        remaining: u32,
    ) -> Result<u32, EntropySourceProviderStatus> {
        loop {
            let wait = TrapCall::wait_device(
                rng_driver_device_handle(),
                DEVICE_READY_INTERRUPT_PENDING | DEVICE_READY_TERMINAL,
                self.device_sequence,
                deadline,
            )
            .unwrap_or_else(|_| fail_after_ready(RngBootstrapFailureStage::RuntimeState));
            let observation =
                match unsafe { invoke(wait) }.and_then(DeviceWaitResult::from_call_success) {
                    Ok(observation) => observation,
                    Err(KernelCallError::Kernel(
                        KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                    )) => {
                        self.reset_transport();
                        return Err(EntropySourceProviderStatus::Cancelled);
                    }
                    Err(_) => fail_after_ready(RngBootstrapFailureStage::RuntimeState),
                };
            self.device_sequence = observation.readiness_sequence();
            if observation.terminal() {
                fail_after_ready(RngBootstrapFailureStage::RuntimeState);
            }
            if !observation.interrupt_pending() {
                continue;
            }
            close_interrupt_path(&mut self.mmio)
                .unwrap_or_else(|_| fail_after_ready(RngBootstrapFailureStage::RuntimeState));
            let ack = TrapCall::device_acknowledge_interrupt(
                rng_driver_device_handle(),
                observation.readiness_sequence(),
            )
            .unwrap_or_else(|_| fail_after_ready(RngBootstrapFailureStage::RuntimeState));
            unsafe { invoke(ack) }
                .and_then(|result| {
                    result.expect_device_interrupt_ack(observation.readiness_sequence())
                })
                .unwrap_or_else(|_| fail_after_ready(RngBootstrapFailureStage::RuntimeState));

            let observed_used = read_dma_u16(USED_RING_OFFSET + 2);
            if observed_used == self.used_index {
                continue;
            }
            let expected_used = self.used_index.wrapping_add(1);
            if observed_used != expected_used {
                self.reset_transport();
                return Err(EntropySourceProviderStatus::DeviceError);
            }
            fence(Ordering::Acquire);
            let element = USED_RING_OFFSET
                + 4
                + usize::from(self.used_index % RNG_DRIVER_QUEUE_SIZE as u16) * 8;
            let used_id = read_dma_u32(element);
            let used_len = read_dma_u32(element + 4);
            let Some(written) = validate_rng_completion(remaining, used_id, used_len) else {
                self.reset_transport();
                return Err(EntropySourceProviderStatus::DeviceError);
            };
            self.used_index = expected_used;
            return Ok(written);
        }
    }

    fn reset_transport(&mut self) {
        reset_modern_device(&mut self.mmio, 0)
            .unwrap_or_else(|_| fail_after_ready(RngBootstrapFailureStage::TransportReset));
        clear_dma();
        let configuration = activate_after_reset(&mut self.mmio, self.policy, self.placement)
            .unwrap_or_else(|_| fail_after_ready(RngBootstrapFailureStage::TransportActivate));
        if configuration != self.configuration {
            fail_after_ready(RngBootstrapFailureStage::TransportActivate);
        }
        self.available_index = 0;
        self.used_index = 0;
        self.source_epoch = self
            .source_epoch
            .checked_add(1)
            .unwrap_or_else(|| fail_after_ready(RngBootstrapFailureStage::RuntimeState));
        self.batch_sequence = 0;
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
impl ModernMmioRegisterAccess for MmioRegisters {
    fn read32(&mut self, offset: u32) -> u32 {
        if u64::from(offset) + 4 > PAGE_BYTES || offset % 4 != 0 {
            fail_after_ready(RngBootstrapFailureStage::RuntimeState);
        }
        // SAFETY: MM mapped this exact page; the transport core uses aligned in-range offsets.
        unsafe { read_volatile(self.base.add(offset as usize).cast::<u32>()) }
    }

    fn write32(&mut self, offset: u32, value: u32) {
        if u64::from(offset) + 4 > PAGE_BYTES || offset % 4 != 0 {
            fail_after_ready(RngBootstrapFailureStage::RuntimeState);
        }
        // SAFETY: same mapping proof as `read32`; volatile preserves MMIO semantics.
        unsafe { write_volatile(self.base.add(offset as usize).cast::<u32>(), value) }
    }
}

#[cfg(target_os = "scriptos")]
fn request_id(raw: u64) -> MmSystemMemoryRequestId {
    MmSystemMemoryRequestId::new(raw).unwrap_or_else(|| runtime_native::entry_contract_failure())
}

#[cfg(target_os = "scriptos")]
fn call_mm_until_terminal(
    request: MmSystemMemoryRequest,
    stage: RngBootstrapFailureStage,
) -> MmSystemMemoryReply {
    retry_root_request(
        || {
            let deadline = service_deadline(RNG_DRIVER_REQUEST_WINDOW_TICKS).unwrap_or_else(|_| {
                fail_before_ready(RngBootstrapFailureStage::Clock, KernelStatus::WrongState)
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
        rng_driver_memory_endpoint_handle(),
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
                deadline = service_deadline(RNG_DRIVER_REQUEST_WINDOW_TICKS)?;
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
    // SAFETY: RESULT_BYTES is private to this thread through the synchronous TakeResult;
    // the accepted delivery length bounds the subsequent envelope decode.
    let delivery =
        unsafe { invoke(take) }.and_then(InvocationTakeResultDelivery::from_call_success)?;
    // SAFETY: TakeResult copied this bounded prefix; the sole thread consumes it before reuse.
    let bytes = unsafe { &(&*RESULT_BYTES.0.get())[..delivery.envelope_bytes()] };
    InvocationResultEnvelope::decode(bytes).map_err(|_| KernelCallError::NonCanonicalSuccess)
}

#[cfg(target_os = "scriptos")]
fn map_mmio(descriptor: DeviceMmioMapDescriptor) -> Result<(), KernelCallError> {
    let deadline = service_deadline(RNG_DRIVER_REQUEST_WINDOW_TICKS)?;
    let snapshot = snapshot_control(&descriptor.to_le_bytes())?;
    let call = TrapCall::device_map_mmio(rng_driver_device_handle(), snapshot.handle(), deadline)
        .map_err(KernelCallError::Kernel);
    // SAFETY: the descriptor snapshot is live; no Rust reference to the new MMIO aperture
    // exists before the checked map result is returned.
    let result = call
        .and_then(|call| unsafe { invoke(call) })
        .and_then(|success| success.expect_device_mmio_map(descriptor));
    close_snapshot(snapshot)?;
    result
}

#[cfg(target_os = "scriptos")]
fn bind_dma(descriptor: DeviceDmaBindDescriptor) -> Result<u64, KernelCallError> {
    let deadline = service_deadline(RNG_DRIVER_REQUEST_WINDOW_TICKS)?;
    let snapshot = snapshot_control(&descriptor.to_le_bytes())?;
    let call = TrapCall::device_bind_dma(rng_driver_device_handle(), snapshot.handle(), deadline)
        .map_err(KernelCallError::Kernel);
    // SAFETY: the descriptor and pinned Buffer are live, and this driver does not retain a
    // Rust slice over the DMA window across the custody change.
    let result = call
        .and_then(|call| unsafe { invoke(call) })
        .and_then(|success| success.expect_device_dma_bind(descriptor));
    close_snapshot(snapshot)?;
    result
}

#[cfg(target_os = "scriptos")]
fn snapshot_control(bytes: &[u8]) -> Result<ControlBufferSnapshot, KernelCallError> {
    if bytes.is_empty() || bytes.len() > 64 {
        return Err(KernelCallError::Kernel(KernelStatus::InvalidDescriptor));
    }
    // SAFETY: the sole driver thread snapshots this prefix before scratch reuse.
    unsafe { (&mut *CONTROL_BYTES.0.get())[..bytes.len()].copy_from_slice(bytes) };
    let deadline = service_deadline(RNG_DRIVER_REQUEST_WINDOW_TICKS)?;
    let call = TrapCall::snapshot_control_buffer(
        rng_driver_process_self_handle(),
        CONTROL_BYTES.0.get() as u64,
        bytes.len() as u64,
        deadline,
    )
    .map_err(KernelCallError::Kernel)?;
    // SAFETY: CONTROL_BYTES holds the initialized prefix and is private to this thread through
    // synchronous copyin; the returned control Buffer owns the snapshot afterwards.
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
fn valid_window(request: EntropySourceRequest, observation: BufferLocalWindowObservation) -> bool {
    observation.access() == BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE
        && request
            .buffer_offset()
            .checked_add(ENTROPY_SOURCE_BATCH_BYTES)
            .is_some_and(|end| end <= observation.length())
        && observation
            .gva()
            .checked_add(observation.length())
            .is_some()
}

#[cfg(target_os = "scriptos")]
fn transport_policy() -> ModernTransportPolicy {
    debug_assert_eq!(RNG_DRIVER_REQUIRED_FEATURES, VIRTIO_F_VERSION_1);
    ModernTransportPolicy::new(
        VIRTIO_DEVICE_ENTROPY,
        0,
        RNG_DRIVER_QUEUE_SIZE,
        RNG_DRIVER_REQUIRED_FEATURES,
        0,
        RNG_DRIVER_FORBIDDEN_FEATURES,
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
fn authorized_entropy_service(caller: ReceivedCallerIdentity) -> bool {
    caller.is_well_formed()
        && caller.subject_kind == ReceivedSubjectKind::BootRoot
        && caller.issuer_kind == ReceivedIssuerKind::BootServiceSet
        && caller.subject_role == ENTROPY_ROOT_ROLE
}

#[cfg(target_os = "scriptos")]
fn commit_reply(
    reply: RawHandle,
    status: EntropySourceProviderStatus,
    source_epoch: u64,
    batch_sequence: u64,
) {
    let call = TrapCall::entropy_source_reply_commit(reply, status, source_epoch, batch_sequence)
        .unwrap_or_else(|_| fail_after_ready(RngBootstrapFailureStage::RuntimeState));
    match unsafe { invoke(call) }.and_then(KernelCallSuccess::expect_empty) {
        Ok(())
        | Err(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
            | KernelStatus::Cancelled
            | KernelStatus::StaleHandle
            | KernelStatus::AlreadyCompleted,
        )) => {}
        Err(_) => fail_after_ready(RngBootstrapFailureStage::RuntimeState),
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
        TrapCall::clock_now(rng_driver_boot_clock_handle()).map_err(KernelCallError::Kernel)?;
    unsafe { invoke(call) }.and_then(BootMonotonicInstant::from_call_success)
}

#[cfg(target_os = "scriptos")]
fn service_deadline(relative_ticks: u64) -> Result<AbsoluteDeadline, KernelCallError> {
    now()?
        .checked_add_ticks(relative_ticks)
        .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
}

#[cfg(target_os = "scriptos")]
fn fail_before_ready(stage: RngBootstrapFailureStage, status: KernelStatus) -> ! {
    let digest = rng_driver_failure_digest(stage as u32, status as u32);
    if let Ok(call) = TrapCall::boot_root_ready_failed(status as u32, digest) {
        let _ = unsafe { invoke(call) };
    }
    runtime_native::entry_contract_failure()
}

#[cfg(target_os = "scriptos")]
fn fail_after_ready(stage: RngBootstrapFailureStage) -> ! {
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

#[cfg(target_os = "scriptos")]
fn clear_sample() {
    for offset in 0..ENTROPY_SOURCE_BATCH_BYTES as usize {
        write_dma_u8(SAMPLE_OFFSET + offset, 0);
    }
    fence(Ordering::Release);
}

#[cfg(target_os = "scriptos")]
fn copy_sample_to_client(request: EntropySourceRequest, observation: BufferLocalWindowObservation) {
    let destination = observation
        .gva()
        .checked_add(request.buffer_offset())
        .unwrap_or_else(|| fail_after_ready(RngBootstrapFailureStage::RuntimeState))
        as *mut u8;
    fence(Ordering::Acquire);
    for index in 0..ENTROPY_SOURCE_BATCH_BYTES as usize {
        let byte = read_dma_u8(SAMPLE_OFFSET + index);
        // SAFETY: the exact RW provider mapping was revalidated after device completion.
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
    if index != 0 || address == 0 || length == 0 {
        fail_after_ready(RngBootstrapFailureStage::RuntimeState);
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
        fail_after_ready(RngBootstrapFailureStage::RuntimeState);
    }
    // SAFETY: bounds are checked and this driver is the sole CPU owner.
    unsafe { DRIVER_DMA.0.get().cast::<u8>().add(offset) }
}

#[cfg(target_os = "scriptos")]
fn read_dma_u8(offset: usize) -> u8 {
    // SAFETY: `dma_ptr` proves bounds; device-shared reads are volatile.
    unsafe { read_volatile(dma_ptr(offset, 1).cast_const()) }
}

#[cfg(target_os = "scriptos")]
fn write_dma_u8(offset: usize, value: u8) {
    // SAFETY: `dma_ptr` proves bounds; the driver is the sole CPU writer.
    unsafe { write_volatile(dma_ptr(offset, 1), value) }
}

#[cfg(target_os = "scriptos")]
fn read_dma_u16(offset: usize) -> u16 {
    if offset % 2 != 0 {
        fail_after_ready(RngBootstrapFailureStage::RuntimeState);
    }
    // SAFETY: alignment and bounds are checked.
    unsafe { read_volatile(dma_ptr(offset, 2).cast::<u16>()) }
}

#[cfg(target_os = "scriptos")]
fn write_dma_u16(offset: usize, value: u16) {
    if offset % 2 != 0 {
        fail_after_ready(RngBootstrapFailureStage::RuntimeState);
    }
    // SAFETY: alignment and bounds are checked.
    unsafe { write_volatile(dma_ptr(offset, 2).cast::<u16>(), value) }
}

#[cfg(target_os = "scriptos")]
fn read_dma_u32(offset: usize) -> u32 {
    if offset % 4 != 0 {
        fail_after_ready(RngBootstrapFailureStage::RuntimeState);
    }
    // SAFETY: alignment and bounds are checked.
    unsafe { read_volatile(dma_ptr(offset, 4).cast::<u32>()) }
}

#[cfg(target_os = "scriptos")]
fn write_dma_u32(offset: usize, value: u32) {
    if offset % 4 != 0 {
        fail_after_ready(RngBootstrapFailureStage::RuntimeState);
    }
    // SAFETY: alignment and bounds are checked.
    unsafe { write_volatile(dma_ptr(offset, 4).cast::<u32>(), value) }
}

#[cfg(target_os = "scriptos")]
fn write_dma_u64(offset: usize, value: u64) {
    if offset % 8 != 0 {
        fail_after_ready(RngBootstrapFailureStage::RuntimeState);
    }
    // SAFETY: alignment and bounds are checked.
    unsafe { write_volatile(dma_ptr(offset, 8).cast::<u64>(), value) }
}

#[cfg(not(target_os = "scriptos"))]
fn main() {}
