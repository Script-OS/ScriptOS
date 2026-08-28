//! C3 persistent raw-store root artifact boundary.
//!
//! This target artifact proves the exact Native entry contract, acquires the two owner-local block
//! buffers from SYSTEM MM, observes the live normal namespace and admits both anchors plus the
//! reserved prefix through the authorized block Endpoint. It deliberately publishes a typed boot
//! failure until tree closure and durable BootSession recovery are complete; early format
//! admission is not mount readiness.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(all(target_os = "scriptos", not(target_endian = "little")))]
compile_error!("the ScriptOS raw-store root requires a little-endian target");
#[cfg(all(target_os = "scriptos", not(target_pointer_width = "64")))]
compile_error!("the ScriptOS raw-store root requires a 64-bit target");

#[cfg(target_os = "scriptos")]
use core::cell::UnsafeCell;
#[cfg(target_os = "scriptos")]
use core::hint::spin_loop;
#[cfg(target_os = "scriptos")]
use runtime_native::{
    trap::{
        invoke, BootMonotonicInstant, ControlBufferSnapshot, InvocationStartResult,
        InvocationTakeResultDelivery, IpcWaitResult, KernelCallError, KernelCallSuccess, TrapCall,
    },
    StartupContext,
};
#[cfg(target_os = "scriptos")]
use scriptos_system_services::{kernel_call_failure_status, RawStoreBootstrapFailureStage};
#[cfg(target_os = "scriptos")]
use shared::{
    block_service::{
        BlockEndpointRequest, BlockNamespaceReply, BlockServiceProtocolError,
        BlockServiceProviderStatus, BlockServiceReply, BLOCK_BUFFER_DESCRIPTOR_BYTES,
    },
    kernel_abi::{
        AbsoluteDeadline, InvocationResultEnvelope, KernelStatus, RawHandle,
        INVOCATION_RESULT_ENVELOPE_MAX_BYTES,
    },
    memory_service::{
        MmSystemMemoryProtocolError, MmSystemMemoryProviderStatus, MmSystemMemoryReply,
        MmSystemMemoryRequest, MmSystemMemoryRequestId,
    },
    raw_store::{
        select_newest_anchor, RawStoreGeometry, RawStoreReservedPrefixVerifier,
        RAW_STORE_ANCHOR_A_OFFSET, RAW_STORE_ANCHOR_B_OFFSET, RAW_STORE_ARENA_OFFSET,
        RAW_STORE_PAGE_BYTES, RAW_STORE_RESERVED_PREFIX_OFFSET,
    },
    system_boot::{
        raw_store_block_endpoint_handle, raw_store_boot_clock_handle, raw_store_failure_digest,
        raw_store_memory_endpoint_handle, raw_store_process_self_handle,
        RAW_STORE_BLOCK_BUFFER_PAGE_COUNT, RAW_STORE_BLOCK_READ_PROFILE_KEY,
        RAW_STORE_BLOCK_WRITE_PROFILE_KEY, RAW_STORE_ENTRY_CONTRACT_ID,
        RAW_STORE_REQUEST_WINDOW_TICKS,
    },
};

#[cfg(target_os = "scriptos")]
const PAGE_BYTES: usize = 4096;
#[cfg(target_os = "scriptos")]
const BLOCK_BUFFER_BYTES: usize = RAW_STORE_BLOCK_BUFFER_PAGE_COUNT as usize * PAGE_BYTES;

#[cfg(target_os = "scriptos")]
#[repr(C, align(4096))]
struct RawStoreBlockBuffer(UnsafeCell<[u8; BLOCK_BUFFER_BYTES]>);

#[cfg(target_os = "scriptos")]
// SAFETY: the root has one thread and does not expose either buffer before SYSTEM MM seals its
// exact provider projection.
unsafe impl Sync for RawStoreBlockBuffer {}

#[cfg(target_os = "scriptos")]
struct Scratch<const N: usize>(UnsafeCell<[u8; N]>);

#[cfg(target_os = "scriptos")]
// SAFETY: raw-store-v1 has one thread and consumes each delivered result before scratch reuse.
unsafe impl<const N: usize> Sync for Scratch<N> {}

#[cfg(target_os = "scriptos")]
#[link_section = ".scriptos.raw_store.read"]
static BLOCK_READ_BUFFER: RawStoreBlockBuffer =
    RawStoreBlockBuffer(UnsafeCell::new([0; BLOCK_BUFFER_BYTES]));

#[cfg(target_os = "scriptos")]
#[link_section = ".scriptos.raw_store.write"]
static BLOCK_WRITE_BUFFER: RawStoreBlockBuffer =
    RawStoreBlockBuffer(UnsafeCell::new([0; BLOCK_BUFFER_BYTES]));

#[cfg(target_os = "scriptos")]
static RESULT_BYTES: Scratch<INVOCATION_RESULT_ENVELOPE_MAX_BYTES> =
    Scratch(UnsafeCell::new([0; INVOCATION_RESULT_ENVELOPE_MAX_BYTES]));

#[cfg(target_os = "scriptos")]
static CONTROL_BYTES: Scratch<BLOCK_BUFFER_DESCRIPTOR_BYTES> =
    Scratch(UnsafeCell::new([0; BLOCK_BUFFER_DESCRIPTOR_BYTES]));

#[cfg(target_os = "scriptos")]
runtime_native::scriptos_native_entry!(raw_store_main);

#[cfg(target_os = "scriptos")]
fn raw_store_main(context: StartupContext<'static>) -> ! {
    if context.data().header().entry_contract != RAW_STORE_ENTRY_CONTRACT_ID {
        fail_before_ready(
            RawStoreBootstrapFailureStage::EntryContract,
            KernelStatus::AbiRevisionMismatch,
        );
    }
    let _ = now().unwrap_or_else(|error| {
        fail_before_ready(
            RawStoreBootstrapFailureStage::Clock,
            kernel_call_failure_status(error),
        )
    });

    let read_request = MmSystemMemoryRequest::AcquireBulkBufferWindow {
        request: request_id(1),
        profile_key: RAW_STORE_BLOCK_READ_PROFILE_KEY,
    };
    let read_buffer = acquire_bulk_buffer(
        read_request,
        BLOCK_READ_BUFFER.0.get() as u64,
        RawStoreBootstrapFailureStage::ReadBuffer,
    );

    let write_request = MmSystemMemoryRequest::AcquireBulkBufferWindow {
        request: request_id(2),
        profile_key: RAW_STORE_BLOCK_WRITE_PROFILE_KEY,
    };
    let write_buffer = acquire_bulk_buffer(
        write_request,
        BLOCK_WRITE_BUFFER.0.get() as u64,
        RawStoreBootstrapFailureStage::WriteBuffer,
    );

    let namespace = describe_namespace();
    let capacity_blocks = namespace.normal_capacity_blocks().unwrap_or_else(|| {
        fail_before_ready(
            RawStoreBootstrapFailureStage::BlockNamespace,
            block_provider_failure_status(namespace.status()),
        )
    });
    let logical_block_bytes = namespace.logical_block_bytes().unwrap_or_else(|| {
        fail_before_ready(
            RawStoreBootstrapFailureStage::BlockNamespace,
            KernelStatus::AbiRevisionMismatch,
        )
    });
    let geometry = RawStoreGeometry::from_blocks(capacity_blocks, logical_block_bytes)
        .unwrap_or_else(|_| {
            fail_before_ready(
                RawStoreBootstrapFailureStage::BlockNamespace,
                KernelStatus::InvalidDescriptor,
            )
        });

    let mut anchor_a = [0; RAW_STORE_PAGE_BYTES];
    read_page(
        geometry,
        read_buffer,
        RAW_STORE_ANCHOR_A_OFFSET,
        &mut anchor_a,
        RawStoreBootstrapFailureStage::AnchorRead,
    );
    let mut anchor_b = [0; RAW_STORE_PAGE_BYTES];
    read_page(
        geometry,
        read_buffer,
        RAW_STORE_ANCHOR_B_OFFSET,
        &mut anchor_b,
        RawStoreBootstrapFailureStage::AnchorRead,
    );
    let _selection = select_newest_anchor(&anchor_a, &anchor_b, geometry).unwrap_or_else(|_| {
        fail_before_ready(
            RawStoreBootstrapFailureStage::AnchorSelection,
            KernelStatus::InvalidDescriptor,
        )
    });

    let mut reserved = RawStoreReservedPrefixVerifier::new();
    let mut offset = RAW_STORE_RESERVED_PREFIX_OFFSET;
    while offset < RAW_STORE_ARENA_OFFSET {
        read_page_into_owner_buffer(
            geometry,
            read_buffer,
            offset,
            RawStoreBootstrapFailureStage::ReservedPrefixRead,
        );
        // SAFETY: the successful terminal block reply returned WriteTransferred custody and the
        // exact owner mapping before this sole root thread observes the full page.
        let page = unsafe { &*BLOCK_READ_BUFFER.0.get() };
        reserved.observe(offset, page).unwrap_or_else(|_| {
            fail_before_ready(
                RawStoreBootstrapFailureStage::ReservedPrefix,
                KernelStatus::InvalidDescriptor,
            )
        });
        offset = offset
            .checked_add(RAW_STORE_PAGE_BYTES as u64)
            .unwrap_or_else(|| {
                fail_before_ready(
                    RawStoreBootstrapFailureStage::ReservedPrefix,
                    KernelStatus::ResourceExhausted,
                )
            });
    }
    reserved.finish().unwrap_or_else(|_| {
        fail_before_ready(
            RawStoreBootstrapFailureStage::ReservedPrefix,
            KernelStatus::InvalidDescriptor,
        )
    });

    let _write_buffer = write_buffer;
    fail_before_ready(
        RawStoreBootstrapFailureStage::MountClosureUnavailable,
        KernelStatus::UnsupportedOperation,
    )
}

#[cfg(target_os = "scriptos")]
fn read_page(
    geometry: RawStoreGeometry,
    buffer: RawHandle,
    absolute_offset: u64,
    output: &mut [u8; RAW_STORE_PAGE_BYTES],
    stage: RawStoreBootstrapFailureStage,
) {
    read_page_into_owner_buffer(geometry, buffer, absolute_offset, stage);
    // SAFETY: the successful terminal block reply returned WriteTransferred custody and this
    // sole root thread copies the exact page before the Buffer can be borrowed again.
    output.copy_from_slice(unsafe { &*BLOCK_READ_BUFFER.0.get() });
}

#[cfg(target_os = "scriptos")]
fn read_page_into_owner_buffer(
    geometry: RawStoreGeometry,
    buffer: RawHandle,
    absolute_offset: u64,
    stage: RawStoreBootstrapFailureStage,
) {
    let block_bytes = u64::from(geometry.logical_block_bytes());
    let end = absolute_offset
        .checked_add(RAW_STORE_PAGE_BYTES as u64)
        .unwrap_or_else(|| fail_before_ready(stage, KernelStatus::ResourceExhausted));
    if absolute_offset % block_bytes != 0 || end > geometry.live_capacity_bytes() {
        fail_before_ready(stage, KernelStatus::InvalidDescriptor);
    }
    let lba = absolute_offset / block_bytes;
    let block_count = u32::try_from(RAW_STORE_PAGE_BYTES as u64 / block_bytes)
        .ok()
        .filter(|count| *count != 0)
        .unwrap_or_else(|| fail_before_ready(stage, KernelStatus::InvalidDescriptor));
    let request = BlockEndpointRequest::read(lba, block_count, 0, buffer)
        .unwrap_or_else(|| fail_before_ready(stage, KernelStatus::AbiRevisionMismatch));
    loop {
        let deadline = service_deadline(RAW_STORE_REQUEST_WINDOW_TICKS).unwrap_or_else(|error| {
            fail_before_ready(
                RawStoreBootstrapFailureStage::Clock,
                kernel_call_failure_status(error),
            )
        });
        match call_block_once(request, deadline) {
            Ok(reply) if reply.status() == BlockServiceProviderStatus::Success => return,
            Ok(reply)
                if matches!(
                    reply.status(),
                    BlockServiceProviderStatus::QueueExhausted
                        | BlockServiceProviderStatus::Cancelled
                ) =>
            {
                yield_once()
            }
            Ok(reply) => fail_before_ready(stage, block_provider_failure_status(reply.status())),
            Err(KernelCallError::Kernel(
                KernelStatus::Cancelled
                | KernelStatus::DeadlineExceeded
                | KernelStatus::ClockEpochMismatch,
            )) => yield_once(),
            Err(error) => fail_before_ready(stage, kernel_call_failure_status(error)),
        }
    }
}

#[cfg(target_os = "scriptos")]
fn request_id(raw: u64) -> MmSystemMemoryRequestId {
    MmSystemMemoryRequestId::new(raw).unwrap_or_else(|| runtime_native::entry_contract_failure())
}

#[cfg(target_os = "scriptos")]
fn acquire_bulk_buffer(
    request: MmSystemMemoryRequest,
    expected_gva: u64,
    stage: RawStoreBootstrapFailureStage,
) -> RawHandle {
    match call_mm_until_terminal(request, stage) {
        MmSystemMemoryReply::BulkBufferWindow {
            buffer,
            gva,
            length,
        } if gva == expected_gva && length == BLOCK_BUFFER_BYTES as u64 => buffer,
        MmSystemMemoryReply::Failed(status) => {
            fail_before_ready(stage, mm_provider_failure_status(status))
        }
        MmSystemMemoryReply::Reserved { .. }
        | MmSystemMemoryReply::Released { .. }
        | MmSystemMemoryReply::PinnedDmaWindow { .. }
        | MmSystemMemoryReply::BulkBufferWindow { .. } => {
            fail_before_ready(stage, KernelStatus::AbiRevisionMismatch)
        }
    }
}

#[cfg(target_os = "scriptos")]
fn call_mm_until_terminal(
    request: MmSystemMemoryRequest,
    stage: RawStoreBootstrapFailureStage,
) -> MmSystemMemoryReply {
    loop {
        let deadline = service_deadline(RAW_STORE_REQUEST_WINDOW_TICKS).unwrap_or_else(|_| {
            fail_before_ready(
                RawStoreBootstrapFailureStage::Clock,
                KernelStatus::WrongState,
            )
        });
        match call_mm_once(request, deadline) {
            Ok(MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::Pending))
            | Err(KernelCallError::Kernel(
                KernelStatus::Cancelled
                | KernelStatus::DeadlineExceeded
                | KernelStatus::ClockEpochMismatch,
            )) => yield_once(),
            Ok(reply) => return reply,
            Err(error) => fail_before_ready(stage, kernel_call_failure_status(error)),
        }
    }
}

#[cfg(target_os = "scriptos")]
fn call_mm_once(
    request: MmSystemMemoryRequest,
    deadline: AbsoluteDeadline,
) -> Result<MmSystemMemoryReply, KernelCallError> {
    let start = TrapCall::mm_system_memory_invoke_start(
        raw_store_memory_endpoint_handle(),
        request,
        deadline,
    )
    .map_err(KernelCallError::Kernel)?;
    let invocation = invoke(start)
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
    close_invocation_result(invocation, result)
}

#[cfg(target_os = "scriptos")]
fn describe_namespace() -> BlockNamespaceReply {
    let stage = RawStoreBootstrapFailureStage::BlockNamespace;
    let deadline = service_deadline(RAW_STORE_REQUEST_WINDOW_TICKS).unwrap_or_else(|error| {
        fail_before_ready(
            RawStoreBootstrapFailureStage::Clock,
            kernel_call_failure_status(error),
        )
    });
    let invocation = start_block_invocation(BlockEndpointRequest::DescribeNamespace, deadline)
        .unwrap_or_else(|error| fail_before_ready(stage, kernel_call_failure_status(error)));
    let result = take_invocation_result(invocation, deadline).and_then(|envelope| {
        match BlockNamespaceReply::decode(envelope) {
            Ok(reply) => Ok(reply),
            Err(
                BlockServiceProtocolError::Transport(status)
                | BlockServiceProtocolError::Delivery(status),
            ) => Err(KernelCallError::Kernel(status)),
            Err(_) => Err(KernelCallError::NonCanonicalSuccess),
        }
    });
    close_invocation_result(invocation, result)
        .unwrap_or_else(|error| fail_before_ready(stage, kernel_call_failure_status(error)))
}

#[cfg(target_os = "scriptos")]
fn call_block_once(
    request: BlockEndpointRequest,
    deadline: AbsoluteDeadline,
) -> Result<BlockServiceReply, KernelCallError> {
    let invocation = start_block_invocation(request, deadline)?;
    let result = take_invocation_result(invocation, deadline).and_then(|envelope| {
        match BlockServiceReply::decode(envelope) {
            Ok(reply) => Ok(reply),
            Err(
                BlockServiceProtocolError::Transport(status)
                | BlockServiceProtocolError::Delivery(status),
            ) => Err(KernelCallError::Kernel(status)),
            Err(_) => Err(KernelCallError::NonCanonicalSuccess),
        }
    });
    close_invocation_result(invocation, result)
}

#[cfg(target_os = "scriptos")]
fn start_block_invocation(
    request: BlockEndpointRequest,
    deadline: AbsoluteDeadline,
) -> Result<RawHandle, KernelCallError> {
    let snapshot = match request.encode_buffer_descriptor(deadline) {
        Some(bytes) => Some(snapshot_control(&bytes)?),
        None if request.attachment_count() == 0 => None,
        None => return Err(KernelCallError::Kernel(KernelStatus::InvalidDescriptor)),
    };
    let descriptor = snapshot
        .map(ControlBufferSnapshot::handle)
        .unwrap_or(RawHandle::INVALID);
    let start = TrapCall::block_service_invoke_start(
        raw_store_block_endpoint_handle(),
        request,
        descriptor,
        deadline,
    )
    .map_err(KernelCallError::Kernel);
    let result = start
        .and_then(invoke)
        .and_then(InvocationStartResult::from_call_success)
        .map(InvocationStartResult::invocation);
    let close_result = match snapshot {
        Some(snapshot) => close_snapshot(snapshot),
        None => Ok(()),
    };
    match (result, close_result) {
        (Ok(invocation), Ok(())) => Ok(invocation),
        (Err(error), _) => Err(error),
        (Ok(_), Err(error)) => Err(error),
    }
}

#[cfg(target_os = "scriptos")]
fn snapshot_control(bytes: &[u8]) -> Result<ControlBufferSnapshot, KernelCallError> {
    if bytes.len() != BLOCK_BUFFER_DESCRIPTOR_BYTES {
        return Err(KernelCallError::Kernel(KernelStatus::InvalidDescriptor));
    }
    // SAFETY: the sole root thread snapshots this exact descriptor before scratch reuse.
    unsafe { (&mut *CONTROL_BYTES.0.get()).copy_from_slice(bytes) };
    let deadline = service_deadline(RAW_STORE_REQUEST_WINDOW_TICKS)?;
    let call = TrapCall::snapshot_control_buffer(
        raw_store_process_self_handle(),
        CONTROL_BYTES.0.get() as u64,
        bytes.len() as u64,
        deadline,
    )
    .map_err(KernelCallError::Kernel)?;
    invoke(call)
        .and_then(|result| ControlBufferSnapshot::from_call_success(result, bytes.len() as u64))
}

#[cfg(target_os = "scriptos")]
fn close_snapshot(snapshot: ControlBufferSnapshot) -> Result<(), KernelCallError> {
    let close =
        TrapCall::close_control_buffer(snapshot.handle()).map_err(KernelCallError::Kernel)?;
    invoke(close).and_then(KernelCallSuccess::expect_empty)
}

#[cfg(target_os = "scriptos")]
fn close_invocation_result<T>(
    invocation: RawHandle,
    result: Result<T, KernelCallError>,
) -> Result<T, KernelCallError> {
    let close = TrapCall::close_invocation(invocation).map_err(KernelCallError::Kernel);
    let close_result = close
        .and_then(invoke)
        .and_then(KernelCallSuccess::expect_empty);
    match (result, close_result) {
        (Ok(value), Ok(())) => Ok(value),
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
        match invoke(wait).and_then(IpcWaitResult::from_invocation_call_success) {
            Ok(_) => break,
            Err(KernelCallError::Kernel(
                KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
            )) => {
                if !cancelled {
                    let cancel =
                        TrapCall::invocation_cancel(invocation).map_err(KernelCallError::Kernel)?;
                    match invoke(cancel).and_then(KernelCallSuccess::expect_empty) {
                        Ok(())
                        | Err(KernelCallError::Kernel(
                            KernelStatus::AlreadyCompleted | KernelStatus::Cancelled,
                        )) => {}
                        Err(error) => return Err(error),
                    }
                    cancelled = true;
                }
                deadline = service_deadline(RAW_STORE_REQUEST_WINDOW_TICKS)?;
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
    let delivery = invoke(take).and_then(InvocationTakeResultDelivery::from_call_success)?;
    // SAFETY: TakeResult copied this bounded prefix and the sole root thread consumes it before
    // another result delivery.
    let bytes = unsafe { &(&*RESULT_BYTES.0.get())[..delivery.envelope_bytes()] };
    InvocationResultEnvelope::decode(bytes).map_err(|_| KernelCallError::NonCanonicalSuccess)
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
fn block_provider_failure_status(status: BlockServiceProviderStatus) -> KernelStatus {
    match status {
        BlockServiceProviderStatus::InvalidRequest => KernelStatus::InvalidDescriptor,
        BlockServiceProviderStatus::NotAuthorized => KernelStatus::OperationDenied,
        BlockServiceProviderStatus::QueueExhausted => KernelStatus::ResourceExhausted,
        BlockServiceProviderStatus::Cancelled => KernelStatus::Cancelled,
        BlockServiceProviderStatus::DeviceError
        | BlockServiceProviderStatus::CompletionUnknown
        | BlockServiceProviderStatus::Unavailable => KernelStatus::WrongState,
        BlockServiceProviderStatus::Success => KernelStatus::AbiRevisionMismatch,
    }
}

#[cfg(target_os = "scriptos")]
fn now() -> Result<BootMonotonicInstant, KernelCallError> {
    let call =
        TrapCall::clock_now(raw_store_boot_clock_handle()).map_err(KernelCallError::Kernel)?;
    invoke(call).and_then(BootMonotonicInstant::from_call_success)
}

#[cfg(target_os = "scriptos")]
fn service_deadline(relative_ticks: u64) -> Result<AbsoluteDeadline, KernelCallError> {
    now()?
        .checked_add_ticks(relative_ticks)
        .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
}

#[cfg(target_os = "scriptos")]
fn yield_once() {
    match invoke(TrapCall::yield_now()).and_then(KernelCallSuccess::expect_empty) {
        Ok(()) => {}
        Err(_) => {
            spin_loop();
            runtime_native::entry_contract_failure();
        }
    }
}

#[cfg(target_os = "scriptos")]
fn fail_before_ready(stage: RawStoreBootstrapFailureStage, status: KernelStatus) -> ! {
    let digest = raw_store_failure_digest(stage as u32, status as u32);
    if let Ok(call) = runtime_native::trap::TrapCall::boot_root_ready_failed(status as u32, digest)
    {
        let _ = invoke(call);
    }
    runtime_native::entry_contract_failure()
}

#[cfg(not(target_os = "scriptos"))]
fn main() {}
