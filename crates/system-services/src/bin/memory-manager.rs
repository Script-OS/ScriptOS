//! SYSTEM MM root: import the complete immutable boot registry before publishing Ready.
//!
//! The mm-v4.1 artifact deliberately has one bootstrap/runtime thread and a statically wired registry. It
//! initializes its independent BootWired heap from the authenticated import before Ready.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(target_os = "scriptos")]
use core::{cell::UnsafeCell, hint::spin_loop};

#[cfg(all(target_os = "scriptos", not(target_endian = "little")))]
compile_error!("the ScriptOS boot-memory import stream currently requires a little-endian target");
#[cfg(all(target_os = "scriptos", not(target_pointer_width = "64")))]
compile_error!("the ScriptOS boot-memory import window currently requires a 64-bit target");
#[cfg(all(
    target_os = "scriptos",
    feature = "m1-boot",
    not(feature = "c4-memory-import")
))]
compile_error!("M1 MM requires the anonymous MemoryControl and SystemMemory import vocabulary");

#[cfg(target_os = "scriptos")]
use runtime_native::trap::{FaultReceiveDelivery, FaultReplySuccess};
#[cfg(target_os = "scriptos")]
use runtime_native::{
    trap::{
        invoke, BootMemoryImportWindowDescription, BootMonotonicInstant, ControlBufferSnapshot,
        EndpointReceiveDelivery, IpcWaitResult, KernelCallError, KernelCallSuccess,
        MemoryControlBufferWindowPublication,
        MemoryControlDeviceLayoutObservation as RuntimeMemoryControlObservation, TrapCall,
    },
    StartupContext,
};
#[cfg(target_os = "scriptos")]
use scriptos_system_services::{
    kernel_call_failure_status, mm_boot_import_failure_status, mm_boot_registry_failure_status,
    mm_registry::{
        MmRuntimeLayoutError, MmRuntimeLayoutReservation, MmRuntimeLayoutReserveDecision,
        PreparedMmRuntimeLayoutProjection, SystemMmBootRegistry,
    },
    mm_runtime_layout_failure_status, verify_boot_memory_import_window,
};
#[cfg(target_os = "scriptos")]
use shared::fault_ipc::{FaultReplyAction, FaultReplyRequest, ReceivedFaultEnvelope};
#[cfg(target_os = "scriptos")]
use shared::{
    kernel_abi::{
        encode_exact_delegate_descriptor, AbsoluteDeadline, KernelStatus,
        MemoryControlAddressSpaceIdentity, MemoryControlDeviceLayoutPhase,
        MemoryControlDeviceLayoutRequest, MemoryControlProcessIdentity,
        MemoryControlPublishBulkBufferWindowRequest, MemoryControlPublishPinnedDmaWindowRequest,
        MmInitializationFailureStage, RawHandle, ReceivedCallerIdentity,
        ReceivedInvocationEnvelope, VirtualLayoutReservationId, EXACT_DELEGATE_DESCRIPTOR_BYTES,
        MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS, RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES,
    },
    memory_service::{
        MmDeviceLayoutSpec, MmSystemMemoryOperations, MmSystemMemoryProviderStatus,
        MmSystemMemoryReply, MmSystemMemoryRequest, MmSystemMemoryRequestId,
    },
    startup_abi::StartupEnvironment,
    system_boot::{
        mm_boot_clock_handle, mm_boot_memory_handoff_handle, mm_failure_digest,
        mm_memory_control_handle, mm_process_self_handle, mm_system_memory_endpoint_handle,
        MM_BOOT_IMPORT_MAX_BYTES, MM_ENTRY_CONTRACT_ID, MM_SYSTEM_MEMORY_RECEIVE_WINDOW_TICKS,
    },
};

#[cfg(all(
    target_os = "scriptos",
    feature = "c4-memory-import",
    not(feature = "m1-boot")
))]
use shared::system_boot::{
    c4_mm_ready_contract_digest as mm_ready_contract_digest,
    C4_MM_CLIENT_OPERATIONS as MM_CLIENT_OPERATIONS,
    QEMU_VIRT_M1_ROOT_ROLE_IDS as MM_ROOT_ROLE_IDS,
};
#[cfg(all(
    target_os = "scriptos",
    not(feature = "c4-memory-import"),
    not(feature = "m1-boot")
))]
use shared::system_boot::{
    mm_ready_contract_digest, C3_MM_CLIENT_OPERATIONS as MM_CLIENT_OPERATIONS,
    C3_ROOT_ROLE_IDS as MM_ROOT_ROLE_IDS,
};

/// The sole MM thread uses a fully mapped BootWired arena. Allocation and free send no
/// SystemMemory IPC; allocator descriptors and registry custody remain outside this arena.
#[cfg(target_os = "scriptos")]
mod wired_heap {
    use super::*;
    use core::{
        alloc::{GlobalAlloc, Layout},
        cell::RefCell,
        ptr::NonNull,
    };
    use mem::{Heap, Owner, Page, PAGE};
    const BYTES: usize = shared::system_boot::MM_BOOT_WIRED_HEAP_BYTES;
    const HEAP_PAGES:usize=BYTES/PAGE;
    struct Pages(UnsafeCell<[Page; HEAP_PAGES]>);
    unsafe impl Sync for Pages {}
    static PAGES: Pages = Pages(UnsafeCell::new([const { Page::EMPTY }; HEAP_PAGES]));
    struct Allocator(RefCell<Option<Heap<'static>>>);
    // SAFETY: MM has exactly one serialized bootstrap/runtime thread; RefCell rejects reentry.
    unsafe impl Sync for Allocator {}
    impl Allocator {
        fn with<T>(&self, f: impl FnOnce(&mut Heap<'static>) -> T) -> T {
            let mut slot = self
                .0
                .try_borrow_mut()
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
            f(slot
                .as_mut()
                .unwrap_or_else(|| runtime_native::entry_contract_failure()))
        }
    }
    unsafe impl GlobalAlloc for Allocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            self.with(|heap| match heap.alloc_layout(layout) {
                Ok(p) => p.as_ptr(),
                // Fallible consumers reject capacity; infallible alloc keeps fatal OOM.
                // This return does not assume rollback of retained kernel custody.
                Err(mem::Error::Exhausted) => core::ptr::null_mut(),
                Err(_) => runtime_native::entry_contract_failure(),
            })
        }
        unsafe fn dealloc(&self, pointer: *mut u8, _layout: Layout) {
            self.with(|heap| unsafe { heap.dealloc(NonNull::new_unchecked(pointer)) })
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        }
    }
    #[global_allocator]
    static ALLOCATOR: Allocator = Allocator(RefCell::new(None));
    extern "C" {
        static __scriptos_mm_heap_start: u8;
    }
    pub fn initialize(
        registry: &SystemMmBootRegistry,
        approved: shared::startup_abi::MmBootProvisioning<'_>,
    ) {
        let base: usize;
        unsafe {
            core::arch::asm!("lla {base}, {symbol}", base = out(reg) base,
                symbol = sym __scriptos_mm_heap_start, options(nostack, nomem));
        }
        let generation = scriptos_system_services::mm_core::approve_boot_wired_heap(
            registry,
            base as u64,
            approved.source_selection(),
        )
        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        // SAFETY: authenticated import contains the exact zero-private fully committed MM
        // object approved/accounted by the original RootImage/BootResourcePlan. Controls are
        // separate static BSS; this sole thread owns the arena and descriptors.
        let heap = unsafe {
            Heap::new(
                base as *mut u8,
                BYTES,
                &mut *PAGES.0.get(),
                Owner {
                    thread: 1,
                    epoch: generation,
                },
                generation,
            )
        }
        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        *ALLOCATOR.0.borrow_mut() = Some(heap);
    }
}

#[cfg(target_os = "scriptos")]
struct RegistryCell(UnsafeCell<SystemMmBootRegistry>);

#[cfg(target_os = "scriptos")]
// SAFETY: mm-v4.1 has one bootstrap/runtime thread. Future workers must replace this with the MM's
// own explicit lock before adding another access path.
unsafe impl Sync for RegistryCell {}

#[cfg(target_os = "scriptos")]
static REGISTRY: RegistryCell = RegistryCell(UnsafeCell::new(SystemMmBootRegistry::new()));

#[cfg(target_os = "scriptos")]
struct ReceiveBufferCell(UnsafeCell<[u8; RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES]>);

#[cfg(target_os = "scriptos")]
// SAFETY: the mm-v4.1 service contract has exactly one runtime request thread.
unsafe impl Sync for ReceiveBufferCell {}

#[cfg(target_os = "scriptos")]
static RECEIVE_BUFFER: ReceiveBufferCell =
    ReceiveBufferCell(UnsafeCell::new([0; RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES]));

#[cfg(target_os = "scriptos")]
const _: () = assert!(RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES >= EXACT_DELEGATE_DESCRIPTOR_BYTES);

#[cfg(target_os = "scriptos")]
struct ControlWordsCell(UnsafeCell<[u64; MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS]>);

#[cfg(target_os = "scriptos")]
// SAFETY: descriptor bytes are written and synchronously snapshotted by the same sole MM thread.
unsafe impl Sync for ControlWordsCell {}

#[cfg(target_os = "scriptos")]
static CONTROL_WORDS: ControlWordsCell =
    ControlWordsCell(UnsafeCell::new([0; MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS]));

#[cfg(target_os = "scriptos")]
runtime_native::scriptos_native_entry!(mm_main);

#[cfg(target_os = "scriptos")]
fn mm_main(context: StartupContext<'static>) -> ! {
    let data = context.data();
    let header = data.header();
    if header.entry_contract != MM_ENTRY_CONTRACT_ID
        || header.argv_count != 0
        || header.environment != StartupEnvironment::NoEnvironment
        || data.mm_boot_provisioning().is_err()
    {
        park_initialization_pending(
            MmInitializationFailureStage::EntryContract,
            KernelStatus::AbiRevisionMismatch,
        );
    }

    let approved = data.mm_boot_provisioning().unwrap_or_else(|_| {
        park_initialization_pending(
            MmInitializationFailureStage::EntryContract,
            KernelStatus::AbiRevisionMismatch,
        )
    });

    let handoff = mm_boot_memory_handoff_handle();
    let description = import_window_description(handoff).unwrap_or_else(|error| {
        park_initialization_pending(
            MmInitializationFailureStage::ImportWindowDescribe,
            kernel_call_failure_status(error),
        )
    });

    if description.exact_byte_count() > MM_BOOT_IMPORT_MAX_BYTES as u64 {
        park_initialization_pending(
            MmInitializationFailureStage::ImportWindowVerify,
            KernelStatus::ResourceExhausted,
        );
    }
    let word_count = description.exact_byte_count() as usize / core::mem::size_of::<u64>();
    // SAFETY: ImportWindowDescribe is trusted kernel output for the current exact MM AddressSpace.
    // The typed decoder has checked page alignment, word alignment and range overflow; the profile
    // ceiling above bounds the slice. The handoff keeps this `RO+NX` mapping live until Ready or an
    // authorized teardown, and this bootstrap thread does not retain the slice past either point.
    let words =
        unsafe { core::slice::from_raw_parts(description.window_gva() as *const u64, word_count) };
    let verified_window = verify_boot_memory_import_window(
        words,
        description.schema_revision(),
        description.exact_byte_count(),
    )
    .unwrap_or_else(|error| {
        park_initialization_pending(
            MmInitializationFailureStage::ImportWindowVerify,
            mm_boot_import_failure_status(error),
        )
    });
    let registry = private_registry();
    registry.stage(verified_window).unwrap_or_else(|error| {
        park_initialization_pending(
            MmInitializationFailureStage::CandidateRegistryBuild,
            mm_boot_registry_failure_status(error),
        )
    });

    wired_heap::initialize(registry, approved);

    let (operations, ready_contract) =
        preflight_runtime_contract(registry).unwrap_or_else(|error| {
            park_initialization_pending(
                MmInitializationFailureStage::RuntimeContract,
                kernel_call_failure_status(error),
            )
        });

    loop {
        let ready = TrapCall::boot_root_ready(ready_contract).unwrap_or_else(|status| {
            park_initialization_pending(MmInitializationFailureStage::ReadyPrepare, status)
        });
        match unsafe { invoke(ready) }.and_then(|result| result.expect_empty()) {
            Ok(()) => {
                registry
                    .mark_ready()
                    .unwrap_or_else(|_| runtime_native::entry_contract_failure());
                break;
            }
            Err(error) => {
                report_initialization_failure(
                    MmInitializationFailureStage::ReadyPrepare,
                    kernel_call_failure_status(error),
                );
                yield_once();
            }
        }
    }

    serve_system_memory(registry, operations, approved)
}

#[cfg(target_os = "scriptos")]
fn private_registry() -> &'static mut SystemMmBootRegistry {
    // SAFETY: `RegistryCell` has a single SYSTEM MM bootstrap/runtime-thread owner in mm-v4.1.
    unsafe { &mut *REGISTRY.0.get() }
}

#[cfg(target_os = "scriptos")]
fn import_window_description(
    handoff: RawHandle,
) -> Result<BootMemoryImportWindowDescription, KernelCallError> {
    let call =
        TrapCall::boot_memory_import_window_describe(handoff).map_err(KernelCallError::Kernel)?;
    unsafe { invoke(call) }.and_then(BootMemoryImportWindowDescription::from_call_success)
}

/// Prove the complete mm-v4.1 initial-table contract before publishing Ready. MemoryControl itself
/// remains Prepared until the Ready composite, so this gate exercises only ProcessSelf, the
/// BootMonotonic Clock and the provider Endpoint wait facet. A request already visible before
/// Ready proves a broken StartAfter/invocation-policy graph and is not dequeued.
#[cfg(target_os = "scriptos")]
fn preflight_runtime_contract(
    registry: &SystemMmBootRegistry,
) -> Result<(&'static [MmSystemMemoryOperations], [u8; 32]), KernelCallError> {
    #[cfg(feature = "m1-boot")]
    let system = registry
        .m1_local_system_contract()
        .map_err(|_| KernelCallError::Kernel(KernelStatus::AbiRevisionMismatch))?;
    #[cfg(not(feature = "m1-boot"))]
    if registry
        .header()
        .is_none_or(|header| header.root_count as usize != MM_CLIENT_OPERATIONS.len())
        || MM_ROOT_ROLE_IDS.iter().enumerate().any(|(index, role)| {
            registry
                .root(index)
                .is_none_or(|root| root.root_index != index as u32 || root.role != *role)
        })
        || MM_CLIENT_OPERATIONS
            .iter()
            .any(|operations| !operations.is_supported())
    {
        return Err(KernelCallError::Kernel(KernelStatus::AbiRevisionMismatch));
    }
    let deadline = service_deadline(MM_SYSTEM_MEMORY_RECEIVE_WINDOW_TICKS)?;
    // SAFETY: the mm-v4.1 artifact has one thread and no request can be received before this gate.
    unsafe {
        (*CONTROL_WORDS.0.get())[0] = 0x534f_534d_4d50_5246;
    }
    let snapshot_call = TrapCall::snapshot_control_buffer(
        mm_process_self_handle(),
        CONTROL_WORDS.0.get() as u64,
        core::mem::size_of::<u64>() as u64,
        deadline,
    )
    .map_err(KernelCallError::Kernel)?;
    // SAFETY: the single MM bootstrap thread owns this wired control word through the exact
    // synchronous Snapshot copyin; the snapshot owns the bytes after it returns.
    let snapshot = unsafe { invoke(snapshot_call) }.and_then(|result| {
        ControlBufferSnapshot::from_call_success(result, core::mem::size_of::<u64>() as u64)
    })?;
    close_control_buffer(snapshot)?;

    let wait_deadline = service_deadline(1)?;
    let wait =
        TrapCall::wait_endpoint_request(mm_system_memory_endpoint_handle(), 0, wait_deadline)
            .map_err(KernelCallError::Kernel)?;
    match unsafe { invoke(wait) }.and_then(IpcWaitResult::from_endpoint_call_success) {
        Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)) => Ok(()),
        Ok(_) => Err(KernelCallError::Kernel(KernelStatus::OperationDenied)),
        Err(error) => Err(error),
    }?;
    #[cfg(feature = "m1-boot")]
    return Ok((
        shared::system_boot::m1_mm_client_operations(system),
        shared::system_boot::m1_mm_ready_contract_digest(system),
    ));
    #[cfg(not(feature = "m1-boot"))]
    Ok((&MM_CLIENT_OPERATIONS, mm_ready_contract_digest()))
}

#[cfg(target_os = "scriptos")]
fn service_deadline(relative_ticks: u64) -> Result<AbsoluteDeadline, KernelCallError> {
    let now_call = TrapCall::clock_now(mm_boot_clock_handle()).map_err(KernelCallError::Kernel)?;
    let now = unsafe { invoke(now_call) }.and_then(BootMonotonicInstant::from_call_success)?;
    now.checked_add_ticks(relative_ticks)
        .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
}

#[cfg(target_os = "scriptos")]
fn close_control_buffer(snapshot: ControlBufferSnapshot) -> Result<(), KernelCallError> {
    let close =
        TrapCall::close_control_buffer(snapshot.handle()).map_err(KernelCallError::Kernel)?;
    unsafe { invoke(close) }.and_then(KernelCallSuccess::expect_empty)
}

/// Serialized provider loop. The Endpoint policy admits only direct Start invocations for the
/// configured SystemMemory operation set, so a missing Reply handle or a noncanonical kernel
/// envelope is an ABI boundary failure rather than a recoverable client protocol error.
#[cfg(target_os = "scriptos")]
fn serve_system_memory(
    registry: &'static mut SystemMmBootRegistry,
    operations: &'static [MmSystemMemoryOperations],
    approved: shared::startup_abi::MmBootProvisioning<'static>,
) -> ! {
    let mut expected_sequence = 0;
    let mut fault_first = true;
    let mut ordinary_recovery_cursor = 0;
    loop {
        let work = receive_system_memory_request(
            &mut expected_sequence,
            registry,
            fault_first,
            &mut ordinary_recovery_cursor,
        );
        if let ReceivedSystemMemoryWork::Fault(fault) = &work {
            reply_fault(registry, *fault);
            // Give one ordinary request a chance before the next fault-first iteration.
            fault_first = false;
            continue;
        }
        let ReceivedSystemMemoryWork::Ordinary { reply, envelope } = work else {
            unreachable!("fault work is consumed before ordinary dispatch")
        };
        fault_first = true;
        if let Err(error) = registry.authorize_system_memory_request(envelope, operations) {
            close_rejected_received_sources(envelope);
            commit_system_memory_reply(
                reply,
                MmSystemMemoryReply::Failed(mm_runtime_layout_failure_status(error)),
                envelope.deadline,
            );
            continue;
        }
        let response = match MmSystemMemoryRequest::decode(envelope) {
            Ok(MmSystemMemoryRequest::Reserve { request, spec }) => handle_reserve(
                registry,
                envelope.current_sender,
                request,
                spec,
                envelope.deadline,
            ),
            Ok(MmSystemMemoryRequest::Release {
                request,
                reservation,
            }) => handle_release(
                registry,
                envelope.current_sender,
                request,
                reservation,
                envelope.deadline,
            ),
            Ok(MmSystemMemoryRequest::AcquirePinnedDmaWindow {
                request,
                profile_key,
            }) => handle_acquire_pinned_dma_window(
                registry,
                envelope.current_sender,
                request,
                profile_key,
                envelope.deadline,
            ),
            Ok(MmSystemMemoryRequest::AcquireBulkBufferWindow {
                request,
                profile_key,
            }) => handle_acquire_bulk_buffer_window(
                registry,
                envelope.current_sender,
                request,
                profile_key,
                envelope.deadline,
            ),
            #[cfg(feature = "c4-memory-import")]
            Ok(
                request @ (MmSystemMemoryRequest::ReserveAnonymous { .. }
                | MmSystemMemoryRequest::CommitAnonymous { .. }
                | MmSystemMemoryRequest::DecommitAnonymous { .. }),
            ) => registry
                .handle_anonymous_admission(envelope.current_sender, request, |request| {
                    invoke_anonymous_memory_control(request, envelope.deadline)
                })
                .unwrap_or_else(|_| runtime_native::entry_contract_failure()),
            // Whole-reservation Release remains a separate H4 transaction.
            #[cfg(feature = "c4-memory-import")]
            Ok(request @ MmSystemMemoryRequest::ReleaseAnonymous { .. }) => registry
                .handle_anonymous_release(envelope.current_sender, request, |request| {
                    invoke_anonymous_memory_control(request, envelope.deadline)
                })
                .unwrap_or_else(|_| runtime_native::entry_contract_failure()),
            #[cfg(feature = "c4-memory-import")]
            Ok(MmSystemMemoryRequest::SourceFactory(request)) => registry
                .handle_source_factory(envelope.current_sender, request, reply, |request| {
                    invoke_source_memory_control(request, envelope.deadline)
                })
                .unwrap_or_else(|error| match error {
                    KernelCallError::Kernel(status) => MmSystemMemoryReply::Failed(
                        recoverable_memory_control_status(status)
                            .unwrap_or_else(|| runtime_native::entry_contract_failure()),
                    ),
                    _ => runtime_native::entry_contract_failure(),
                }),
            #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
            Ok(MmSystemMemoryRequest::Ordinary(request)) => {
                handle_ordinary(registry, envelope, reply, request, approved)
            }
            #[cfg(not(all(feature = "c4-memory-import", feature = "package-verification")))]
            Ok(MmSystemMemoryRequest::Ordinary(_)) => {
                close_rejected_received_sources(envelope);
                MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::NotAuthorized)
            }
            Err(_) => {
                close_rejected_received_sources(envelope);
                MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::InvalidRequest)
            }
        };
        let published = commit_system_memory_reply(reply, response, envelope.deadline);
        #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
        if let MmSystemMemoryReply::OrdinaryPrepared { creator_key, address_space, .. } = response {
            if published {
                let index = registry.ordinary_index(envelope.current_sender, envelope.inline_words[1])
                    .unwrap_or_else(|_| runtime_native::entry_contract_failure());
                let mut op = registry.take_ordinary(index)
                    .unwrap_or_else(|_| runtime_native::entry_contract_failure());
                op.record_prepared_publication(creator_key, address_space)
                    .unwrap_or_else(|_| runtime_native::entry_contract_failure());
                ordinary_terminal_cleanup(&mut op);
                registry.restore_ordinary(index, op);
            }
        }
        #[cfg(not(all(feature = "c4-memory-import", feature = "package-verification")))]
        let _ = published;
    }
}

#[cfg(target_os = "scriptos")]
enum ReceivedSystemMemoryWork {
    Ordinary {
        reply: RawHandle,
        envelope: ReceivedInvocationEnvelope,
    },
    Fault(ReceivedFaultEnvelope),
}

#[cfg(target_os = "scriptos")]
fn receive_system_memory_request(
    expected_sequence: &mut u64,
    _registry: &mut SystemMmBootRegistry,
    mut fault_first: bool,
    ordinary_recovery_cursor: &mut usize,
) -> ReceivedSystemMemoryWork {
    loop {
        #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
        progress_ordinary(_registry, ordinary_recovery_cursor);
        #[cfg(feature = "c4-memory-import")]
        {
            // Resolve one accepted transaction per existing wait iteration, even if its caller
            // disappeared. The journal supplies the original identity, not a new request/queue.
            let mut attempt_deadline = None;
            _registry
                .progress_pending_anonymous(|request| {
                    let deadline = match attempt_deadline {
                        Some(deadline) => deadline,
                        None => {
                            let deadline = service_deadline(MM_SYSTEM_MEMORY_RECEIVE_WINDOW_TICKS)?;
                            attempt_deadline = Some(deadline);
                            deadline
                        }
                    };
                    invoke_anonymous_memory_control(request, deadline)
                })
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
            _registry
                .progress_pending_source(|request| {
                    let deadline = service_deadline(MM_SYSTEM_MEMORY_RECEIVE_WINDOW_TICKS)?;
                    invoke_source_memory_control(request, deadline)
                })
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        }
        #[cfg(all(feature = "m1-boot", feature = "c4-memory-import"))]
        if !_registry.m1_local_system_contract()
            .unwrap_or_else(|_| runtime_native::entry_contract_failure()) {
            _registry.progress_peer_source(|request| {
                let words = request.words().map_err(KernelCallError::Kernel)?;
                let deadline = service_deadline(MM_SYSTEM_MEMORY_RECEIVE_WINDOW_TICKS)?;
                invoke_source_memory_control_words(&words, deadline)
            }).unwrap_or_else(|_| runtime_native::entry_contract_failure());
        }
        let wait_deadline = service_deadline(MM_SYSTEM_MEMORY_RECEIVE_WINDOW_TICKS)
            .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        let wait_interests = shared::kernel_abi::ENDPOINT_REQUEST_AVAILABLE
            | shared::kernel_abi::ENDPOINT_FAULT_AVAILABLE;
        let wait = TrapCall::wait_endpoint_request_with_interests(
            mm_system_memory_endpoint_handle(),
            wait_interests,
            *expected_sequence,
            wait_deadline,
        )
        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        match unsafe { invoke(wait) }.and_then(|result| {
            IpcWaitResult::from_endpoint_call_success_with_interests(result, wait_interests)
        }) {
            Ok(observation) => *expected_sequence = observation.readiness_sequence(),
            Err(KernelCallError::Kernel(
                KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch
                | KernelStatus::Cancelled,
            )) => continue,
            Err(_) => runtime_native::entry_contract_failure(),
        }

        if fault_first {
            let fault_receive = TrapCall::endpoint_fault_receive(
                mm_system_memory_endpoint_handle(),
                RECEIVE_BUFFER.0.get() as u64,
            )
            .unwrap_or_else(|_| runtime_native::entry_contract_failure());
            // SAFETY: RECEIVE_BUFFER is private to this serialized provider loop and has no
            // live Rust reference while the kernel copies the fixed fault envelope into it.
            match unsafe { invoke(fault_receive) }.and_then(FaultReceiveDelivery::from_call_success)
            {
                Ok(_) => {
                    // SAFETY: FaultReceive copied exactly the fixed wire envelope into the sole
                    // MM scratch range before returning success.
                    let bytes = unsafe { &*RECEIVE_BUFFER.0.get() };
                    let fault = ReceivedFaultEnvelope::decode(
                        &bytes[..shared::fault_ipc::RECEIVED_FAULT_ENVELOPE_BYTES],
                    )
                    .unwrap_or_else(|_| runtime_native::entry_contract_failure());
                    return ReceivedSystemMemoryWork::Fault(fault);
                }
                Err(KernelCallError::Kernel(KernelStatus::WouldBlock)) => {}
                Err(_) => runtime_native::entry_contract_failure(),
            }
            fault_first = false;
        }

        let receive_deadline = service_deadline(MM_SYSTEM_MEMORY_RECEIVE_WINDOW_TICKS)
            .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        let receive = TrapCall::endpoint_receive(
            mm_system_memory_endpoint_handle(),
            RECEIVE_BUFFER.0.get() as u64,
            RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64,
            receive_deadline,
        )
        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        // SAFETY: the sole MM thread owns RECEIVE_BUFFER until the synchronous copyout ends;
        // decoding starts only after delivery validates the copied prefix length.
        let delivery =
            match unsafe { invoke(receive) }.and_then(EndpointReceiveDelivery::from_call_success) {
                Ok(delivery) => delivery,
                Err(KernelCallError::Kernel(
                    KernelStatus::WouldBlock
                    | KernelStatus::DeadlineExceeded
                    | KernelStatus::ClockEpochMismatch,
                )) => {
                    if !fault_first {
                        fault_first = true;
                    }
                    continue;
                }
                Err(_) => runtime_native::entry_contract_failure(),
            };
        let reply = delivery
            .reply()
            .unwrap_or_else(|| runtime_native::entry_contract_failure());
        // SAFETY: Endpoint::Receive has just copied exactly `envelope_bytes` into this sole
        // thread's private buffer and the typed delivery decoder bounded that length.
        let envelope_bytes = unsafe {
            let buffer = &*RECEIVE_BUFFER.0.get();
            &buffer[..delivery.envelope_bytes()]
        };
        let envelope = ReceivedInvocationEnvelope::decode(envelope_bytes)
            .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        return ReceivedSystemMemoryWork::Ordinary { reply, envelope };
    }
}

#[cfg(target_os = "scriptos")]
fn reply_fault(registry: &mut SystemMmBootRegistry, fault: ReceivedFaultEnvelope) {
    use shared::fault_ipc::FaultReplyFailure;
    let mut terminal_action = None;
    // Retries keep the same deadline. Install may transition once to a terminal failure;
    // that terminal attempt receives one finite window, after which MM fails the generation.
    let mut deadline = service_deadline(MM_SYSTEM_MEMORY_RECEIVE_WINDOW_TICKS)
        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
    loop {
        #[cfg(feature = "c4-memory-import")]
        if terminal_action.is_none() {
            // A closed anonymous range may be waiting for the original HS Commit. Progress it
            // here as well as in Receive; retaining a cached source would deadlock this loop.
            registry
                .progress_pending_anonymous(|request| {
                    invoke_anonymous_memory_control(request, deadline)
                })
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        }
        #[cfg(feature = "c4-memory-import")]
        let target = registry.anonymous_fault_target(fault);
        #[cfg(not(feature = "c4-memory-import"))]
        let target: Option<()> = None;
        #[cfg(feature = "c4-memory-import")]
        let install = target.filter(|operation| registry.anonymous_fault_install_ready(*operation));
        #[cfg(not(feature = "c4-memory-import"))]
        let install: Option<()> = None;
        #[cfg(feature = "c4-memory-import")]
        if terminal_action.is_none()
            && install.is_none()
            && target
                .is_some_and(|operation| registry.anonymous_fault_accounting_pending(operation))
        {
            let now =
                service_deadline(0).unwrap_or_else(|_| runtime_native::entry_contract_failure());
            if now.clock_epoch == deadline.clock_epoch && now.ticks < deadline.ticks {
                yield_once();
                continue;
            }
            terminal_action = Some(FaultReplyAction::Fail(
                FaultReplyFailure::BackingUnavailable,
            ));
            deadline = service_deadline(MM_SYSTEM_MEMORY_RECEIVE_WINDOW_TICKS)
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        }
        let action = terminal_action.unwrap_or_else(|| match (target, install) {
            (_, Some(_)) => FaultReplyAction::InstallAnonymous,
            (Some(_), None) => FaultReplyAction::Fail(FaultReplyFailure::BackingUnavailable),
            (None, None) => FaultReplyAction::Reject,
        });
        if action != FaultReplyAction::InstallAnonymous {
            terminal_action = Some(action);
        }
        let words = FaultReplyRequest {
            reply: fault.reply,
            expected_mapping_epoch: fault.mapping_epoch,
            action,
        }
        .to_words()
        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        let result = (|| {
            let snapshot = snapshot_control_words(&words, deadline)?;
            let result = TrapCall::endpoint_fault_reply(
                mm_system_memory_endpoint_handle(),
                snapshot.handle(),
            )
            .map_err(KernelCallError::Kernel)
            .and_then(|call| unsafe { invoke(call) })
            .and_then(FaultReplySuccess::from_call_success);
            // A successful install may already have consumed the capability. A failed close
            // cannot turn that result into a retry of the install or a second resident charge.
            close_control_buffer(snapshot)
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
            result
        })();
        match result {
            Ok(result) => {
                if u64::from(result.outcome()) != words[0] >> 32
                    || u64::from(result.detail()) != words[4] >> 32
                {
                    runtime_native::entry_contract_failure();
                }
                #[cfg(feature = "c4-memory-import")]
                if result.outcome() == 1 {
                    let operation =
                        install.unwrap_or_else(|| runtime_native::entry_contract_failure());
                    registry
                        .validate_anonymous_fault_install(operation)
                        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
                }
                #[cfg(not(feature = "c4-memory-import"))]
                if result.outcome() == 1 {
                    runtime_native::entry_contract_failure();
                }
                return;
            }
            Err(KernelCallError::Kernel(status)) => {
                if action == FaultReplyAction::InstallAnonymous
                    && status == KernelStatus::WrongState
                {
                    // The exact Virtual still exists but the kernel has no current committed
                    // source for this page. A post-discard touch is an ordinary rejected fault.
                    terminal_action = Some(FaultReplyAction::Reject);
                    deadline = service_deadline(MM_SYSTEM_MEMORY_RECEIVE_WINDOW_TICKS)
                        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
                    continue;
                }
                let failure = if action == FaultReplyAction::InstallAnonymous {
                    match status {
                        KernelStatus::DeadlineExceeded
                        | KernelStatus::ClockEpochMismatch
                        | KernelStatus::ResourceExhausted => {
                            Some(FaultReplyFailure::BackingUnavailable)
                        }
                        KernelStatus::OperationDenied => {
                            Some(FaultReplyFailure::IntegrityViolation)
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                if let Some(failure) = failure {
                    // Preserve the exact delivered capability and all uncertain backing; a
                    // terminal failure chooses D90, never a refund or a new fault generation.
                    terminal_action = Some(FaultReplyAction::Fail(failure));
                    deadline = service_deadline(MM_SYSTEM_MEMORY_RECEIVE_WINDOW_TICKS)
                        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
                    continue;
                }
                match status {
                    KernelStatus::WouldBlock
                    | KernelStatus::AuditUnavailable
                    | KernelStatus::ReentrantCall
                    | KernelStatus::HandleTableFull
                    | KernelStatus::ResourceExhausted => yield_once(),
                    // This includes terminal deadline/epoch failure and AlreadyCompleted.
                    // A duplicate outcome must never become a second successful charge.
                    _ => runtime_native::entry_contract_failure(),
                }
            }
            Err(_) => runtime_native::entry_contract_failure(),
        }
    }
}

#[cfg(target_os = "scriptos")]
fn handle_reserve(
    registry: &mut SystemMmBootRegistry,
    caller: ReceivedCallerIdentity,
    request: MmSystemMemoryRequestId,
    spec: MmDeviceLayoutSpec,
    deadline: AbsoluteDeadline,
) -> MmSystemMemoryReply {
    let decision = match registry.prepare_degraded_device_layout_reservation(caller, request, spec)
    {
        Ok(decision) => decision,
        Err(error) => {
            return MmSystemMemoryReply::Failed(mm_runtime_layout_failure_status(error));
        }
    };

    match decision {
        MmRuntimeLayoutReserveDecision::Ready(record) => reserved_reply(record),
        MmRuntimeLayoutReserveDecision::Project(prepared) => {
            reconcile_or_project(registry, caller, request, prepared, deadline)
        }
    }
}

#[cfg(target_os = "scriptos")]
fn handle_acquire_pinned_dma_window(
    registry: &mut SystemMmBootRegistry,
    caller: ReceivedCallerIdentity,
    request: MmSystemMemoryRequestId,
    profile_key: shared::kernel_abi::DmaWindowProfileKey,
    deadline: AbsoluteDeadline,
) -> MmSystemMemoryReply {
    let prepared =
        match registry.prepare_pinned_dma_window_publication(caller, request, profile_key) {
            Ok(prepared) => prepared,
            Err(error) => {
                return MmSystemMemoryReply::Failed(mm_runtime_layout_failure_status(error));
            }
        };
    let requester = prepared.requester();
    let address_space = prepared.address_space();
    let address_space =
        MemoryControlAddressSpaceIdentity::new(address_space.slot, address_space.generation)
            .unwrap_or_else(|| runtime_native::entry_contract_failure());
    let process = requester.process();
    let process = MemoryControlProcessIdentity::new(process.slot, process.generation)
        .unwrap_or_else(|| runtime_native::entry_contract_failure());
    let descriptor = MemoryControlPublishPinnedDmaWindowRequest::new(
        address_space,
        process,
        prepared.request().raw(),
        prepared.profile_key(),
    )
    .unwrap_or_else(|| runtime_native::entry_contract_failure());

    match invoke_pinned_dma_window(descriptor, deadline) {
        Ok(publication) => {
            registry.commit_pinned_dma_window_publication(prepared);
            MmSystemMemoryReply::PinnedDmaWindow {
                buffer: publication.buffer(),
                gva: publication.gva(),
                length: publication.length(),
            }
        }
        // StalePermit does not prove that no first pin was published: its source may have been
        // closed or reclaimed. Keep the admission so a higher request cannot mint a new pin.
        Err(KernelCallError::Kernel(KernelStatus::StalePermit)) => {
            MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::StaleRequest)
        }
        Err(KernelCallError::Kernel(status)) => MmSystemMemoryReply::Failed(
            recoverable_memory_control_status(status)
                .unwrap_or_else(|| runtime_native::entry_contract_failure()),
        ),
        Err(_) => runtime_native::entry_contract_failure(),
    }
}

#[cfg(target_os = "scriptos")]
fn handle_acquire_bulk_buffer_window(
    registry: &mut SystemMmBootRegistry,
    caller: ReceivedCallerIdentity,
    request: MmSystemMemoryRequestId,
    profile_key: shared::kernel_abi::BulkBufferProfileKey,
    deadline: AbsoluteDeadline,
) -> MmSystemMemoryReply {
    let decision = match registry.prepare_degraded_bulk_buffer_window_reservation(
        caller,
        request,
        profile_key,
    ) {
        Ok(decision) => decision,
        #[cfg(feature = "m1-boot")]
        Err(MmRuntimeLayoutError::InvalidRequest) => {
            return handle_acquire_peer_bulk_buffer_window(
                registry, caller, request, profile_key, deadline,
            );
        }
        Err(error) => {
            return MmSystemMemoryReply::Failed(mm_runtime_layout_failure_status(error));
        }
    };
    match decision {
        MmRuntimeLayoutReserveDecision::Ready(record) => bulk_buffer_reply(record),
        MmRuntimeLayoutReserveDecision::Project(prepared) => {
            let record = prepared.record();
            let target = record
                .bulk_buffer_target()
                .unwrap_or_else(|| runtime_native::entry_contract_failure());
            let requester = target.requester().process();
            let owner_address_space = target.owner_address_space();
            let descriptor = MemoryControlPublishBulkBufferWindowRequest::new(
                MemoryControlAddressSpaceIdentity::new(
                    owner_address_space.slot,
                    owner_address_space.generation,
                )
                .unwrap_or_else(|| runtime_native::entry_contract_failure()),
                MemoryControlProcessIdentity::new(requester.slot, requester.generation)
                    .unwrap_or_else(|| runtime_native::entry_contract_failure()),
                record.request().raw(),
                shared::kernel_abi::BulkBufferProfileKey::new(target.profile_key())
                    .unwrap_or_else(|| runtime_native::entry_contract_failure()),
                record.id(),
                record.region().start(),
            )
            .unwrap_or_else(|| runtime_native::entry_contract_failure());
            match invoke_bulk_buffer_window(descriptor, deadline) {
                Ok(publication) => {
                    if publication.gva() != target.owner_gva()
                        || publication.length() != target.length()
                    {
                        runtime_native::entry_contract_failure();
                    }
                    let published = registry.commit_bulk_buffer_window_publication(
                        prepared,
                        publication.buffer(),
                        publication.gva(),
                        publication.length(),
                    );
                    bulk_buffer_reply(published)
                }
                Err(KernelCallError::Kernel(status)) => {
                    let provider = recoverable_memory_control_status(status)
                        .unwrap_or_else(|| runtime_native::entry_contract_failure());
                    // The kernel op6 contract returns errors only after either zero mutation or
                    // complete rollback of its invisible reservation. The local provider range
                    // can therefore be released only on this typed status path.
                    registry.abort_runtime_layout_projection(prepared);
                    MmSystemMemoryReply::Failed(provider)
                }
                Err(_) => runtime_native::entry_contract_failure(),
            }
        }
    }
}

#[cfg(all(target_os = "scriptos", feature = "m1-boot"))]
fn handle_acquire_peer_bulk_buffer_window(
    registry: &SystemMmBootRegistry,
    caller: ReceivedCallerIdentity,
    request: MmSystemMemoryRequestId,
    profile_key: shared::kernel_abi::BulkBufferProfileKey,
    deadline: AbsoluteDeadline,
) -> MmSystemMemoryReply {
    let (process, address_space) = match registry.peer_bulk_owner(caller) {
        Ok(owner) => owner,
        Err(error) => return MmSystemMemoryReply::Failed(mm_runtime_layout_failure_status(error)),
    };
    let descriptor = MemoryControlPublishBulkBufferWindowRequest::new_peer_source(
        MemoryControlAddressSpaceIdentity::new(address_space.slot, address_space.generation)
            .unwrap_or_else(|| runtime_native::entry_contract_failure()),
        MemoryControlProcessIdentity::new(process.slot, process.generation)
            .unwrap_or_else(|| runtime_native::entry_contract_failure()),
        request.raw(),
        profile_key,
    )
    .unwrap_or_else(|| runtime_native::entry_contract_failure());
    match invoke_bulk_buffer_window(descriptor, deadline) {
        Ok(publication) => MmSystemMemoryReply::BulkBufferWindow {
            buffer: publication.buffer(),
            gva: publication.gva(),
            length: publication.length(),
        },
        Err(KernelCallError::Kernel(status)) => MmSystemMemoryReply::Failed(
            recoverable_memory_control_status(status)
                .unwrap_or_else(|| runtime_native::entry_contract_failure()),
        ),
        Err(_) => runtime_native::entry_contract_failure(),
    }
}

#[cfg(target_os = "scriptos")]
fn reconcile_or_project(
    registry: &mut SystemMmBootRegistry,
    caller: ReceivedCallerIdentity,
    request: MmSystemMemoryRequestId,
    prepared: PreparedMmRuntimeLayoutProjection,
    deadline: AbsoluteDeadline,
) -> MmSystemMemoryReply {
    let record = prepared.record();
    match observe_device_layout(record, deadline) {
        Ok(Some(observation)) => {
            let published = registry.commit_device_layout_projection(prepared);
            match observation.phase {
                MemoryControlDeviceLayoutPhase::DeviceReserved
                | MemoryControlDeviceLayoutPhase::Prepared
                | MemoryControlDeviceLayoutPhase::DeviceLive
                | MemoryControlDeviceLayoutPhase::DeviceClosing => reserved_reply(published),
                MemoryControlDeviceLayoutPhase::Released => complete_released_layout(
                    registry,
                    caller,
                    request,
                    published,
                    deadline,
                    MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::WrongPhase),
                ),
            }
        }
        Ok(None) => {
            let request = project_request(record);
            match invoke_memory_control(request, deadline) {
                Ok(result) => {
                    result
                        .expect_empty()
                        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
                    reserved_reply(registry.commit_device_layout_projection(prepared))
                }
                Err(KernelCallError::Kernel(
                    KernelStatus::StalePermit | KernelStatus::AlreadyCompleted,
                )) => runtime_native::entry_contract_failure(),
                Err(KernelCallError::Kernel(status)) => {
                    let provider = recoverable_memory_control_status(status)
                        .unwrap_or_else(|| runtime_native::entry_contract_failure());
                    registry.abort_runtime_layout_projection(prepared);
                    MmSystemMemoryReply::Failed(provider)
                }
                Err(_) => runtime_native::entry_contract_failure(),
            }
        }
        Err(KernelCallError::Kernel(status)) => MmSystemMemoryReply::Failed(
            recoverable_memory_control_status(status)
                .unwrap_or_else(|| runtime_native::entry_contract_failure()),
        ),
        Err(_) => runtime_native::entry_contract_failure(),
    }
}

#[cfg(target_os = "scriptos")]
fn handle_release(
    registry: &mut SystemMmBootRegistry,
    caller: ReceivedCallerIdentity,
    request: MmSystemMemoryRequestId,
    reservation: VirtualLayoutReservationId,
    deadline: AbsoluteDeadline,
) -> MmSystemMemoryReply {
    let record = match registry.runtime_layout_release_target(caller, request, reservation) {
        Ok(Some(record)) => record,
        Ok(None) => return MmSystemMemoryReply::Released { reservation },
        Err(error) => {
            return MmSystemMemoryReply::Failed(mm_runtime_layout_failure_status(error));
        }
    };
    let observation = match observe_device_layout(record, deadline) {
        Ok(Some(observation)) => observation,
        Ok(None) => runtime_native::entry_contract_failure(),
        Err(KernelCallError::Kernel(status)) => {
            return MmSystemMemoryReply::Failed(
                recoverable_memory_control_status(status)
                    .unwrap_or_else(|| runtime_native::entry_contract_failure()),
            );
        }
        Err(_) => runtime_native::entry_contract_failure(),
    };
    match observation.phase {
        MemoryControlDeviceLayoutPhase::DeviceReserved => {
            match invoke_memory_control(cancel_request(record), deadline) {
                Ok(result) => result
                    .expect_empty()
                    .unwrap_or_else(|_| runtime_native::entry_contract_failure()),
                Err(KernelCallError::Kernel(status)) => {
                    return MmSystemMemoryReply::Failed(
                        recoverable_memory_control_status(status)
                            .unwrap_or_else(|| runtime_native::entry_contract_failure()),
                    );
                }
                Err(_) => runtime_native::entry_contract_failure(),
            }
            match observe_device_layout(record, deadline) {
                Ok(Some(after_cancel))
                    if after_cancel.phase == MemoryControlDeviceLayoutPhase::Released =>
                {
                    complete_released_layout(
                        registry,
                        caller,
                        request,
                        record,
                        deadline,
                        MmSystemMemoryReply::Released { reservation },
                    )
                }
                Ok(Some(_)) => MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::Pending),
                Ok(None) => runtime_native::entry_contract_failure(),
                Err(KernelCallError::Kernel(status)) => MmSystemMemoryReply::Failed(
                    recoverable_memory_control_status(status)
                        .unwrap_or_else(|| runtime_native::entry_contract_failure()),
                ),
                Err(_) => runtime_native::entry_contract_failure(),
            }
        }
        MemoryControlDeviceLayoutPhase::Prepared
        | MemoryControlDeviceLayoutPhase::DeviceLive
        | MemoryControlDeviceLayoutPhase::DeviceClosing => {
            MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::Pending)
        }
        MemoryControlDeviceLayoutPhase::Released => complete_released_layout(
            registry,
            caller,
            request,
            record,
            deadline,
            MmSystemMemoryReply::Released { reservation },
        ),
    }
}

#[cfg(target_os = "scriptos")]
fn complete_released_layout(
    registry: &mut SystemMmBootRegistry,
    caller: ReceivedCallerIdentity,
    request: MmSystemMemoryRequestId,
    record: MmRuntimeLayoutReservation,
    deadline: AbsoluteDeadline,
    committed_reply: MmSystemMemoryReply,
) -> MmSystemMemoryReply {
    let prepared = match registry.prepare_device_layout_release(caller, request, record.id()) {
        Ok(Some(prepared)) => prepared,
        Ok(None) => return committed_reply,
        Err(error) => {
            return MmSystemMemoryReply::Failed(mm_runtime_layout_failure_status(error));
        }
    };
    match invoke_memory_control(acknowledge_release_request(record), deadline) {
        Ok(result) => {
            result
                .expect_empty()
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
            registry.commit_runtime_layout_release_after_ack(prepared);
            committed_reply
        }
        Err(KernelCallError::Kernel(status)) => MmSystemMemoryReply::Failed(
            recoverable_memory_control_status(status)
                .unwrap_or_else(|| runtime_native::entry_contract_failure()),
        ),
        Err(_) => runtime_native::entry_contract_failure(),
    }
}

#[cfg(target_os = "scriptos")]
fn observe_device_layout(
    record: MmRuntimeLayoutReservation,
    deadline: AbsoluteDeadline,
) -> Result<Option<shared::kernel_abi::MemoryControlDeviceLayoutObservation>, KernelCallError> {
    match invoke_memory_control(observe_request(record), deadline) {
        Ok(result) => RuntimeMemoryControlObservation::from_call_success(result)
            .map(|observation| Some(observation.get())),
        Err(KernelCallError::Kernel(KernelStatus::StalePermit)) => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(target_os = "scriptos")]
fn address_space_identity(record: MmRuntimeLayoutReservation) -> MemoryControlAddressSpaceIdentity {
    MemoryControlAddressSpaceIdentity::new(
        record.address_space().slot,
        record.address_space().generation,
    )
    .unwrap_or_else(|| runtime_native::entry_contract_failure())
}

#[cfg(target_os = "scriptos")]
fn project_request(record: MmRuntimeLayoutReservation) -> MemoryControlDeviceLayoutRequest {
    MemoryControlDeviceLayoutRequest::Project {
        address_space: address_space_identity(record),
        reservation: record.id(),
        gva: record.region().start(),
        length: record.region().size(),
        writable: record
            .device_writable()
            .unwrap_or_else(|| runtime_native::entry_contract_failure()),
    }
}

#[cfg(target_os = "scriptos")]
fn observe_request(record: MmRuntimeLayoutReservation) -> MemoryControlDeviceLayoutRequest {
    MemoryControlDeviceLayoutRequest::Observe {
        address_space: address_space_identity(record),
        reservation: record.id(),
    }
}

#[cfg(target_os = "scriptos")]
fn cancel_request(record: MmRuntimeLayoutReservation) -> MemoryControlDeviceLayoutRequest {
    MemoryControlDeviceLayoutRequest::Cancel {
        address_space: address_space_identity(record),
        reservation: record.id(),
    }
}

#[cfg(target_os = "scriptos")]
fn acknowledge_release_request(
    record: MmRuntimeLayoutReservation,
) -> MemoryControlDeviceLayoutRequest {
    MemoryControlDeviceLayoutRequest::AcknowledgeRelease {
        address_space: address_space_identity(record),
        reservation: record.id(),
    }
}

/// Snapshot one exact descriptor into a fresh immutable Buffer, invoke MemoryControl, then close
/// the caller-local Buffer entry before exposing either success or failure to the state machine.
#[cfg(target_os = "scriptos")]
fn invoke_memory_control(
    request: MemoryControlDeviceLayoutRequest,
    deadline: AbsoluteDeadline,
) -> Result<KernelCallSuccess, KernelCallError> {
    let words = request.to_words();
    let word_count = request.word_count();
    let snapshot = snapshot_control_words(&words[..word_count], deadline)?;
    let call = match request {
        MemoryControlDeviceLayoutRequest::Project { .. } => {
            TrapCall::memory_control_project_device_layout(
                mm_memory_control_handle(),
                snapshot.handle(),
                deadline,
            )
        }
        MemoryControlDeviceLayoutRequest::Cancel { .. } => {
            TrapCall::memory_control_cancel_device_layout(
                mm_memory_control_handle(),
                snapshot.handle(),
                deadline,
            )
        }
        MemoryControlDeviceLayoutRequest::Observe { .. } => {
            TrapCall::memory_control_observe_device_layout(
                mm_memory_control_handle(),
                snapshot.handle(),
                deadline,
            )
        }
        MemoryControlDeviceLayoutRequest::AcknowledgeRelease { .. } => {
            TrapCall::memory_control_acknowledge_device_layout_release(
                mm_memory_control_handle(),
                snapshot.handle(),
                deadline,
            )
        }
    };
    let call = match call {
        Ok(call) => call,
        Err(_) => {
            close_control_buffer(snapshot)
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
            runtime_native::entry_contract_failure()
        }
    };
    // SAFETY: the descriptor snapshot is still live. The selected projection concerns the
    // target process; MM holds no Rust reference to that process's virtual range.
    let result = unsafe { invoke(call) };
    close_control_buffer(snapshot).unwrap_or_else(|_| runtime_native::entry_contract_failure());
    result
}

#[cfg(all(target_os = "scriptos", feature = "c4-memory-import"))]
fn invoke_anonymous_memory_control(
    request: shared::memory_control_anonymous::MemoryControlAnonymousRequest,
    deadline: AbsoluteDeadline,
) -> Result<KernelCallSuccess, KernelCallError> {
    let words = request.to_words().map_err(KernelCallError::Kernel)?;
    let snapshot = snapshot_control_words(&words, deadline)?;
    let call = TrapCall::memory_control_transact_anonymous(
        mm_memory_control_handle(),
        snapshot.handle(),
        deadline,
    );
    // SAFETY: the immutable descriptor is live, and the anonymous mapping belongs to the
    // target process; this MM thread holds no Rust payload reference across the transaction.
    let result = call
        .map_err(KernelCallError::Kernel)
        .and_then(|call| unsafe { invoke(call) });
    close_control_buffer(snapshot).unwrap_or_else(|_| runtime_native::entry_contract_failure());
    result
}

#[cfg(all(target_os = "scriptos", feature = "c4-memory-import"))]
fn invoke_source_memory_control(
    request: shared::memory_control_source::MemoryControlSourceRequest,
    deadline: AbsoluteDeadline,
) -> Result<KernelCallSuccess, KernelCallError> {
    request.validate().map_err(KernelCallError::Kernel)?;
    invoke_source_memory_control_words(&request.words(), deadline)
}

#[cfg(all(target_os = "scriptos", feature = "c4-memory-import"))]
fn invoke_source_memory_control_words(
    words: &[u64; shared::memory_control_source::MEMORY_CONTROL_SOURCE_DESCRIPTOR_WORDS],
    deadline: AbsoluteDeadline,
) -> Result<KernelCallSuccess, KernelCallError> {
    let snapshot = snapshot_control_words(words, deadline)?;
    let result = TrapCall::memory_control_source_factory(
        mm_memory_control_handle(),
        snapshot.handle(),
        deadline,
    )
    .map_err(KernelCallError::Kernel)
    .and_then(|call| unsafe { invoke(call) });
    close_control_buffer(snapshot).unwrap_or_else(|_| runtime_native::entry_contract_failure());
    result
}

#[cfg(target_os = "scriptos")]
fn invoke_pinned_dma_window(
    request: MemoryControlPublishPinnedDmaWindowRequest,
    deadline: AbsoluteDeadline,
) -> Result<MemoryControlBufferWindowPublication, KernelCallError> {
    let words = request.to_words();
    let snapshot = snapshot_control_words(&words, deadline)?;
    let call = match TrapCall::memory_control_publish_pinned_dma_window(
        mm_memory_control_handle(),
        snapshot.handle(),
        deadline,
    ) {
        Ok(call) => call,
        Err(status) => {
            close_control_buffer(snapshot)
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
            return Err(KernelCallError::Kernel(status));
        }
    };
    // SAFETY: the descriptor is live through this call. The pinned window belongs to its
    // target process and is not exposed as a Rust reference in this MM provider.
    let result =
        unsafe { invoke(call) }.and_then(MemoryControlBufferWindowPublication::from_call_success);
    close_control_buffer(snapshot).unwrap_or_else(|_| runtime_native::entry_contract_failure());
    result
}

#[cfg(target_os = "scriptos")]
fn invoke_bulk_buffer_window(
    request: MemoryControlPublishBulkBufferWindowRequest,
    deadline: AbsoluteDeadline,
) -> Result<MemoryControlBufferWindowPublication, KernelCallError> {
    let words = request.to_words();
    let snapshot = snapshot_control_words(&words, deadline)?;
    let call = match TrapCall::memory_control_publish_bulk_buffer_window(
        mm_memory_control_handle(),
        snapshot.handle(),
        deadline,
    ) {
        Ok(call) => call,
        Err(status) => {
            close_control_buffer(snapshot)
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
            return Err(KernelCallError::Kernel(status));
        }
    };
    // SAFETY: the descriptor is live; the new provider mapping is not exposed as a Rust
    // reference here before the checked publication result returns.
    let result =
        unsafe { invoke(call) }.and_then(MemoryControlBufferWindowPublication::from_call_success);
    close_control_buffer(snapshot).unwrap_or_else(|_| runtime_native::entry_contract_failure());
    result
}

#[cfg(target_os = "scriptos")]
fn snapshot_control_words(
    words: &[u64],
    deadline: AbsoluteDeadline,
) -> Result<ControlBufferSnapshot, KernelCallError> {
    if words.is_empty() || words.len() > MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS {
        return Err(KernelCallError::Kernel(KernelStatus::InvalidDescriptor));
    }
    // SAFETY: the mm-v4.1 provider has one request thread. SnapshotControlBuffer copies the exact
    // prefix synchronously before this backing array may be reused.
    unsafe {
        let control_words = &mut *CONTROL_WORDS.0.get();
        control_words[..words.len()].copy_from_slice(words);
    }
    let byte_count = (core::mem::size_of_val(words)) as u64;
    let snapshot_call = TrapCall::snapshot_control_buffer(
        mm_process_self_handle(),
        CONTROL_WORDS.0.get() as u64,
        byte_count,
        deadline,
    )
    .map_err(KernelCallError::Kernel)?;
    // SAFETY: CONTROL_WORDS is wired and private to this request thread. No Rust reference to
    // it survives the preceding copy_from_slice before this synchronous snapshot reads it.
    unsafe { invoke(snapshot_call) }
        .and_then(|result| ControlBufferSnapshot::from_call_success(result, byte_count))
}

#[cfg(target_os = "scriptos")]
fn snapshot_exact_delegate_descriptor(
    source: RawHandle,
) -> Result<ControlBufferSnapshot, KernelCallError> {
    let descriptor = if source
        .decode()
        .is_some_and(|parts| parts.kind == shared::kernel_abi::HandleType::Source)
    {
        shared::kernel_abi::encode_source_move_descriptor(source)
    } else {
        encode_exact_delegate_descriptor(source)
    }
    .ok_or(KernelCallError::Kernel(KernelStatus::InvalidDescriptor))?;
    // SAFETY: receive/decode returned an owned envelope and the sole MM request thread cannot
    // enter the next Receive until ReplyCommit completes. The receive scratch is therefore free
    // for this exact descriptor prefix during the synchronous snapshot.
    unsafe {
        let buffer = &mut *RECEIVE_BUFFER.0.get();
        buffer[..descriptor.len()].copy_from_slice(&descriptor);
    }
    let deadline = service_deadline(MM_SYSTEM_MEMORY_RECEIVE_WINDOW_TICKS)?;
    let snapshot_call = TrapCall::snapshot_control_buffer(
        mm_process_self_handle(),
        RECEIVE_BUFFER.0.get() as u64,
        descriptor.len() as u64,
        deadline,
    )
    .map_err(KernelCallError::Kernel)?;
    // SAFETY: the sole MM thread owns RECEIVE_BUFFER until this synchronous descriptor copyin
    // completes; it does not begin another Receive during the snapshot.
    unsafe { invoke(snapshot_call) }.and_then(|result| {
        ControlBufferSnapshot::from_call_success(result, descriptor.len() as u64)
    })
}

#[cfg(target_os = "scriptos")]
fn reserved_reply(record: MmRuntimeLayoutReservation) -> MmSystemMemoryReply {
    MmSystemMemoryReply::Reserved {
        reservation: record.id(),
        gva: record.region().start(),
    }
}

#[cfg(target_os = "scriptos")]
fn bulk_buffer_reply(record: MmRuntimeLayoutReservation) -> MmSystemMemoryReply {
    let target = record
        .bulk_buffer_target()
        .unwrap_or_else(|| runtime_native::entry_contract_failure());
    let buffer = record
        .bulk_buffer_handle()
        .unwrap_or_else(|| runtime_native::entry_contract_failure());
    MmSystemMemoryReply::BulkBufferWindow {
        buffer,
        gva: target.owner_gva(),
        length: target.length(),
    }
}

/// Only errors that the kernel contract defines before mutation can become service statuses. ABI
/// drift, malformed local descriptors and impossible idempotence results are SYSTEM MM fail-stop
/// conditions and deliberately return `None`.
#[cfg(target_os = "scriptos")]
fn recoverable_memory_control_status(status: KernelStatus) -> Option<MmSystemMemoryProviderStatus> {
    match status {
        KernelStatus::OperationDenied => Some(MmSystemMemoryProviderStatus::NotAuthorized),
        KernelStatus::StaleHandle => Some(MmSystemMemoryProviderStatus::StaleRequest),
        // A replayed or already-settled exchange is an idempotency fact, not a provider
        // contract violation: the caller re-queries the journal and settles locally.
        KernelStatus::AlreadyCompleted => Some(MmSystemMemoryProviderStatus::StaleRequest),
        KernelStatus::DeadlineExceeded
        | KernelStatus::Cancelled
        | KernelStatus::WouldBlock
        | KernelStatus::ClockEpochMismatch
        | KernelStatus::AuditUnavailable
        | KernelStatus::ReentrantCall => Some(MmSystemMemoryProviderStatus::Pending),
        KernelStatus::HandleTableFull | KernelStatus::ResourceExhausted => {
            Some(MmSystemMemoryProviderStatus::CapacityExceeded)
        }
        KernelStatus::ProcessExiting | KernelStatus::ProviderDead | KernelStatus::WrongState => {
            Some(MmSystemMemoryProviderStatus::Unavailable)
        }
        KernelStatus::Success
        | KernelStatus::UnknownKernelCall
        | KernelStatus::InvalidHandle
        | KernelStatus::WrongHandleType
        | KernelStatus::UnsupportedOperation
        | KernelStatus::AbiRevisionMismatch
        | KernelStatus::InvalidDescriptor
        | KernelStatus::InvalidUserBuffer
        | KernelStatus::StalePermit
        | KernelStatus::AlreadyCompleted => None,
    }
}

#[cfg(target_os = "scriptos")]
fn commit_system_memory_reply(
    reply: RawHandle, response: MmSystemMemoryReply, deadline: AbsoluteDeadline,
) -> bool {
    #[cfg(feature = "c4-memory-import")]
    let prepared_pair = match response {
        MmSystemMemoryReply::OrdinaryPrepared { address_space, metadata, .. } => Some((address_space, metadata)),
        _ => None,
    };
    #[cfg(not(feature = "c4-memory-import"))]
    let prepared_pair: Option<(RawHandle, RawHandle)> = None;
    let descriptor = if let Some((address_space, metadata)) = prepared_pair {
        #[cfg(feature = "c4-memory-import")]
        {
            let bytes = shared::memory_service::encode_ordinary_prepared_move_descriptor(
                address_space, metadata, deadline)
                .unwrap_or_else(|| runtime_native::entry_contract_failure());
            unsafe { (&mut *RECEIVE_BUFFER.0.get())[..bytes.len()].copy_from_slice(&bytes); }
            let call = TrapCall::snapshot_control_buffer(mm_process_self_handle(),
                RECEIVE_BUFFER.0.get() as u64, bytes.len() as u64, deadline)
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
            Some(unsafe { invoke(call) }.and_then(|result|
                ControlBufferSnapshot::from_call_success(result, bytes.len() as u64))
                .unwrap_or_else(|_| runtime_native::entry_contract_failure()))
        }
        #[cfg(not(feature = "c4-memory-import"))]
        { let _ = (address_space, metadata, deadline); unreachable!() }
    } else {
        response.result_attachment().map(|source| {
            snapshot_exact_delegate_descriptor(source)
                .unwrap_or_else(|_| runtime_native::entry_contract_failure())
        })
    };
    let descriptor_handle = descriptor
        .map(ControlBufferSnapshot::handle)
        .unwrap_or(RawHandle::INVALID);
    let attachment_count = if prepared_pair.is_some() { 2 } else { u8::from(descriptor.is_some()) };
    let call = match TrapCall::reply_commit(
        reply,
        response.provider_status() as u32,
        response.inline_words(),
        descriptor_handle,
        attachment_count,
    ) {
        Ok(call) => call,
        Err(_) => {
            if let Some(snapshot) = descriptor {
                close_control_buffer(snapshot)
                    .unwrap_or_else(|_| runtime_native::entry_contract_failure());
            }
            runtime_native::entry_contract_failure()
        }
    };
    let result = unsafe { invoke(call) }.and_then(KernelCallSuccess::expect_empty);
    if let Some(snapshot) = descriptor {
        close_control_buffer(snapshot).unwrap_or_else(|_| runtime_native::entry_contract_failure());
    }
    if result.is_err() {
        if let Some((_, metadata)) = prepared_pair {
            // A failed Reply restored the original Move escrows. Only this ephemeral
            // metadata snapshot is dropped; the same AS remains in the original op.
            let close = TrapCall::close_control_buffer(metadata)
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
            unsafe { invoke(close) }.and_then(KernelCallSuccess::expect_empty)
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        }
    }
    match result {
        Ok(()) => true,
        Err(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded | KernelStatus::Cancelled
            | KernelStatus::StaleHandle | KernelStatus::AlreadyCompleted,
        )) => false,
        Err(_) => runtime_native::entry_contract_failure(),
    }
}

#[cfg(target_os = "scriptos")]
fn report_initialization_failure(stage: MmInitializationFailureStage, status: KernelStatus) {
    let digest = mm_failure_digest(stage as u32, status as u32);
    let call = TrapCall::boot_mm_initialization_failed(stage, status, digest)
        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
    unsafe { invoke(call) }
        .and_then(|result| result.expect_empty())
        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
}

#[cfg(target_os = "scriptos")]
fn park_initialization_pending(stage: MmInitializationFailureStage, status: KernelStatus) -> ! {
    report_initialization_failure(stage, status);
    loop {
        yield_once();
    }
}

#[cfg(target_os = "scriptos")]
fn yield_once() {
    match unsafe { invoke(TrapCall::yield_now()) }.and_then(|result| result.expect_empty()) {
        Ok(()) => {}
        Err(_) => {
            // Avoid a compiler-generated tight empty loop if the ABI boundary itself is broken.
            spin_loop();
            runtime_native::entry_contract_failure();
        }
    }
}

#[cfg(not(target_os = "scriptos"))]
fn main() {}

/// A Reply closure never closes an owned Receive attachment. Refused Source transfers require
/// their own actual Close; an unknown Close retains the current table for original fatal D90.
#[cfg(target_os = "scriptos")]
fn close_rejected_received_sources(envelope: ReceivedInvocationEnvelope) {
    for source in envelope
        .attachments
        .iter()
        .take(envelope.attachment_count as usize)
        .copied()
    {
        if source
            .decode()
            .is_some_and(|p| p.kind == shared::kernel_abi::HandleType::Source)
        {
            close_ordinary_source(source)
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        }
    }
}
#[cfg(target_os = "scriptos")]
fn close_ordinary_source(source: RawHandle) -> Result<(), KernelCallError> {
    let call = TrapCall::close_source(source).map_err(KernelCallError::Kernel)?;
    unsafe { invoke(call) }.and_then(KernelCallSuccess::expect_empty)
}
#[cfg(all(
    target_os = "scriptos",
    feature = "c4-memory-import",
    feature = "package-verification"
))]
fn invoke_ordinary_control(
    request: shared::memory_control_ordinary::MemoryControlOrdinaryRequest,
    deadline: AbsoluteDeadline,
) -> Result<shared::memory_control_ordinary::MemoryControlOrdinaryObservation, KernelCallError> {
    request.validate().map_err(KernelCallError::Kernel)?;
    let snapshot = snapshot_control_words(&request.words(), deadline)?;
    let call = TrapCall::memory_control_ordinary_creator(
        mm_memory_control_handle(),
        snapshot.handle(),
        deadline,
    );
    let result = call
        .map_err(KernelCallError::Kernel)
        .and_then(|call| unsafe { invoke(call) });
    close_control_buffer(snapshot).unwrap_or_else(|_| runtime_native::entry_contract_failure());
    result.and_then(|result| {
        shared::memory_control_ordinary::MemoryControlOrdinaryObservation::from_result_words(
            result.words,
        )
        .map_err(|_| KernelCallError::NonCanonicalSuccess)
    })
}
#[cfg(all(
    target_os = "scriptos",
    feature = "c4-memory-import",
    feature = "package-verification"
))]
fn ordinary_response(
    op: &scriptos_system_services::mm_registry::MmOrdinaryOperation,
    finalize: bool,
    deadline: AbsoluteDeadline,
) -> MmSystemMemoryReply {
    if finalize {
        if let Some((address_space, metadata)) = op.prepared_result() {
            let bytes = metadata.encode().unwrap_or_else(|_| runtime_native::entry_contract_failure());
            unsafe { (&mut *RECEIVE_BUFFER.0.get())[..bytes.len()].copy_from_slice(&bytes); }
            let call = TrapCall::snapshot_control_buffer(mm_process_self_handle(),
                RECEIVE_BUFFER.0.get() as u64, bytes.len() as u64, deadline)
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
            return match unsafe { invoke(call) }.and_then(|result|
                ControlBufferSnapshot::from_call_success(result, bytes.len() as u64)) {
                Ok(snapshot) => MmSystemMemoryReply::OrdinaryPrepared {
                    creator_key: op.creator_key, address_space, metadata: snapshot.handle(),
                },
                Err(KernelCallError::Kernel(status)) => MmSystemMemoryReply::Failed(
                    recoverable_memory_control_status(status)
                        .unwrap_or(MmSystemMemoryProviderStatus::InvalidRequest)),
                Err(_) => runtime_native::entry_contract_failure(),
            };
        }
    }
    match op.creator_refused {
        Some(status) => MmSystemMemoryReply::Failed(status),
        None => MmSystemMemoryReply::Ordinary {
            creator_key: op.creator_key,
            state: if op.state() == shared::memory_service::MmOrdinaryState::Prepared {
                shared::memory_service::MmOrdinaryState::Building
            } else { op.state() },
        },
    }
}
#[cfg(all(
    target_os = "scriptos",
    feature = "c4-memory-import",
    feature = "package-verification"
))]
fn ordinary_terminal_cleanup(op: &mut scriptos_system_services::mm_registry::MmOrdinaryOperation) {
    use shared::memory_control_ordinary::MemoryControlOrdinaryAction as Action;
    if op.close_sources_with(close_ordinary_source).is_err() {
        return;
    }
    if !op.terminal() {
        return;
    }
    if op.creator_phase == Some(shared::memory_control_ordinary::MemoryControlOrdinaryPhase::Transferred) {
        // MM settles only its Source references. The original kernel AS-owned payload
        // remains live until actual D130 closure; MM cannot acknowledge or cancel it.
        op.acknowledged = op.sources.is_empty();
        return;
    }
    if op.acknowledge_ready() {
        let deadline = service_deadline(MM_SYSTEM_MEMORY_RECEIVE_WINDOW_TICKS)
            .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        if let Ok(observation) = invoke_ordinary_control(
            op.control(Action::Acknowledge, RawHandle::INVALID),
            deadline,
        ) {
            op.observe(observation)
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
            op.acknowledged = true;
        }
    }
}
#[cfg(all(
    target_os = "scriptos",
    feature = "c4-memory-import",
    feature = "package-verification"
))]
fn progress_ordinary(registry: &mut SystemMmBootRegistry, cursor: &mut usize) {
    use shared::memory_control_ordinary::MemoryControlOrdinaryAction as Action;
    let Some(index) = registry.pending_ordinary_index(*cursor) else {
        return;
    };
    *cursor = (index + 1) % shared::system_boot::MM_RUNTIME_LAYOUT_MAX_RESERVATIONS;
    let mut op = registry
        .take_ordinary(index)
        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
    let deadline = service_deadline(MM_SYSTEM_MEMORY_RECEIVE_WINDOW_TICKS)
        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
    ordinary_terminal_cleanup(&mut op);
    let action = if op.cancel_requested && !op.terminal() {
        Action::Cancel
    } else {
        Action::Query
    };
    if op.creator_key != 0 && !op.acknowledged {
        if let Ok(observation) =
            invoke_ordinary_control(op.control(action, RawHandle::INVALID), deadline)
        {
            op.observe(observation)
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
            ordinary_terminal_cleanup(&mut op);
        }
    }
    registry.restore_ordinary(index, op);
}
#[cfg(all(
    target_os = "scriptos",
    feature = "c4-memory-import",
    feature = "package-verification"
))]
fn handle_ordinary(
    registry: &mut SystemMmBootRegistry,
    envelope: ReceivedInvocationEnvelope,
    reply: RawHandle,
    request: shared::memory_service::MmOrdinaryRequest,
    approved: shared::startup_abi::MmBootProvisioning<'static>,
) -> MmSystemMemoryReply {
    use shared::memory_control_ordinary::MemoryControlOrdinaryAction as Action;
    use shared::memory_service::{
        MmOrdinaryPhase as Phase, MmOrdinaryRequest as Request, MM_ORDINARY_HEADER_BYTES,
    };
    let failure = |error| MmSystemMemoryReply::Failed(mm_runtime_layout_failure_status(error));
    let launch = request.inline_words()[1];
    let mut source = match request {
        Request::Begin { source, .. } => source,
        _ => None,
    };
    // Actual owned handle is retained in this local owner immediately after successful Receive,
    // even before a matching business record or readable Snapshot has been established.
    let index = match request {
        Request::Begin {
            phase: Phase::Header,
            control,
            ..
        } => {
            let mut bytes = [0; MM_ORDINARY_HEADER_BYTES];
            let call = TrapCall::read_buffer_control(
                control,
                bytes.as_mut_ptr() as u64,
                0,
                bytes.len(),
                envelope.deadline,
            );
            if call
                .map_err(KernelCallError::Kernel)
                .and_then(|call| unsafe { invoke(call) })
                .and_then(|r| r.expect_buffer_control_read(bytes.len()))
                .is_err()
            {
                return MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::InvalidRequest);
            }
            let header = match shared::memory_service::MmOrdinaryHeader::decode(&bytes) {
                Ok(h) => h,
                Err(_) => {
                    return MmSystemMemoryReply::Failed(
                        MmSystemMemoryProviderStatus::InvalidRequest,
                    )
                }
            };
            match registry.ordinary_header(
                envelope.current_sender,
                request.request_id(),
                launch,
                header,
            ) {
                Ok(i) => i,
                Err(e) => return failure(e),
            }
        }
        _ => match registry.ordinary_index(envelope.current_sender, launch) {
            Ok(i) => i,
            Err(e) => {
                if let Some(s) = source.take() {
                    close_ordinary_source(s)
                        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
                }
                return failure(e);
            }
        },
    };
    let mut op = registry
        .take_ordinary(index)
        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
    let previous_sources = op.sources.len();
    let previous_accepted_sources = op.accepted_source_count();
    let blocked_tail = op.rejected_tail != 0;
    let received_source = source.is_some();
    if let Some(s) = source.take() {
        if let Err(e) = op.take_received_source(s) {
            close_ordinary_source(s).unwrap_or_else(|_| runtime_native::entry_contract_failure());
            registry.restore_ordinary(index, op);
            return failure(e);
        }
    }
    if blocked_tail && received_source {
        // New custody joins the contiguous rejected tail before any fallible phase/auth check.
        // A successful Close of this new tail element never consumes an earlier unknown Close.
        let _ = op.close_sources_with(close_ordinary_source);
        registry.restore_ordinary(index, op);
        return MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::Pending);
    }
    let result = (|| -> Result<(), MmRuntimeLayoutError> {
        match request {
            Request::Begin {
                phase,
                offset,
                length,
                control,
                input,
                ..
            } => {
                let mut bytes = [0; MM_ORDINARY_HEADER_BYTES];
                let call = TrapCall::read_buffer_control(
                    control,
                    bytes.as_mut_ptr() as u64,
                    0,
                    bytes.len(),
                    envelope.deadline,
                )
                .map_err(|_| MmRuntimeLayoutError::InvalidRequest)?;
                unsafe { invoke(call) }
                    .and_then(|r| r.expect_buffer_control_read(bytes.len()))
                    .map_err(|_| MmRuntimeLayoutError::InvalidRequest)?;
                let header = shared::memory_service::MmOrdinaryHeader::decode(&bytes)
                    .map_err(|_| MmRuntimeLayoutError::InvalidRequest)?;
                if header != op.header {
                    return Err(MmRuntimeLayoutError::StaleRequest);
                }
                // Every frame must use a fresh, actual Reply/Invocation/LA gate. A retained key
                // does not grant a new Begin permission or refresh this operation's outer end.
                if op.creator_refused.is_some() {
                    return Err(MmRuntimeLayoutError::WrongPhase);
                }
                if op.creator_key == 0 && op.validate_unknown {
                    return Err(MmRuntimeLayoutError::WrongPhase);
                }
                let first_validate = op.creator_key == 0;
                if first_validate {
                    op.validate_unknown = true;
                }
                match invoke_ordinary_control(
                    op.control(Action::Validate, reply),
                    envelope.deadline,
                ) {
                    Ok(observation) => {
                        op.observe(observation)?;
                        op.validate_unknown = false;
                    }
                    Err(KernelCallError::Kernel(status)) if first_validate => {
                        op.record_validate_refusal(
                            recoverable_memory_control_status(status)
                                .unwrap_or(MmSystemMemoryProviderStatus::InvalidRequest),
                        )?;
                        return Err(MmRuntimeLayoutError::WrongPhase);
                    }
                    Err(_) if first_validate => {
                        // This Native MemoryControl call is synchronous. A noncanonical
                        // boundary cannot retain an observable key for fair recovery, nor
                        // prove that Validate reserved nothing. Original MM death teardown
                        // consumes its kernel-owned creator storage and actual Source table;
                        // do not return a key0 business failure or invent selector authority.
                        runtime_native::entry_contract_failure();
                    }
                    Err(_) => return Err(MmRuntimeLayoutError::WrongPhase),
                }
                let replay = if phase == Phase::Header {
                    true
                } else {
                    registry.admit_ordinary_frame(
                        &mut op,
                        request.request_id(),
                        [phase as u64, offset, length],
                    )?
                };
                match phase {
                    Phase::Header => {}
                    Phase::CatalogChunk
                    | Phase::RecordChunk
                    | Phase::SourceChunk
                    | Phase::PackageChunk
                    | Phase::StartupChunk | Phase::EnvironmentChunk => {
                        let buffer = input.ok_or(MmRuntimeLayoutError::InvalidRequest)?;
                        let call =
                            TrapCall::buffer_describe_local_window(buffer, envelope.deadline)
                                .map_err(|_| MmRuntimeLayoutError::InvalidRequest)?;
                        let window=unsafe{invoke(call)}.and_then(runtime_native::trap::BufferLocalWindowObservation::from_call_success).map_err(|_|MmRuntimeLayoutError::InvalidRequest)?.get();
                        if window.access() != shared::kernel_abi::BUFFER_RIGHT_READ
                            || length > window.length()
                        {
                            return Err(MmRuntimeLayoutError::InvalidRequest);
                        }
                        let len = usize::try_from(length)
                            .map_err(|_| MmRuntimeLayoutError::InvalidRequest)?;
                        // Actual ReadBorrowed provider mapping exists only while this Reply lives.
                        let input =
                            unsafe { core::slice::from_raw_parts(window.gva() as *const u8, len) };
                        op.append(phase, offset, input, replay)?;
                        if op.complete_inputs() && !op.checked {
                            let selection = approved
                                .source_selection()
                                .ok_or(MmRuntimeLayoutError::InvalidRequest)?;
                            if matches!(shared::native_action::NativeTargetReference::parse(&header.target)
                                .map_err(|_|MmRuntimeLayoutError::InvalidRequest)?.action.realm,
                                shared::native_action::DeploymentRealm::User(_)) {
                                let mut bytes=[0;shared::caller_user_scope::BYTES];
                                let call=TrapCall::reply_describe_user_scope(reply,header.caller_local_la,bytes.as_mut_ptr()as u64,envelope.deadline)
                                    .map_err(|_|MmRuntimeLayoutError::InvalidRequest)?;
                                if unsafe{invoke(call)}.map_err(|_|MmRuntimeLayoutError::InvalidRequest)?.words!=[bytes.len()as u64,0,0] {return Err(MmRuntimeLayoutError::InvalidRequest);}
                                op.user_scope=Some(shared::caller_user_scope::UserScope::decode(&bytes).ok_or(MmRuntimeLayoutError::InvalidRequest)?);
                            }
                            op.check_inputs(approved.package_inputs(),selection).map_err(|e|match e{scriptos_system_services::mm_ordinary_input::Error::Capacity=>MmRuntimeLayoutError::CapacityExceeded,_=>MmRuntimeLayoutError::InvalidRequest})?;
                        }
                    }
                    Phase::EnvironmentView=>{
                        let reference=input.ok_or(MmRuntimeLayoutError::InvalidRequest)?;
                        let mut scope_bytes=[0;shared::caller_user_scope::BYTES];
                        let call=TrapCall::reply_describe_user_scope(reply,header.caller_local_la,scope_bytes.as_mut_ptr()as u64,envelope.deadline).map_err(|_|MmRuntimeLayoutError::InvalidRequest)?;
                        let result=unsafe{invoke(call)}.map_err(|_|MmRuntimeLayoutError::InvalidRequest)?;
                        if result.words!=[scope_bytes.len()as u64,0,0]{return Err(MmRuntimeLayoutError::InvalidRequest);}
                        let scope=shared::caller_user_scope::UserScope::decode(&scope_bytes).ok_or(MmRuntimeLayoutError::InvalidRequest)?;
                        let mut facts=[0;10];let call=TrapCall::service_reference_resolve_environment(reference,facts.as_mut_ptr()as u64,envelope.deadline).map_err(|_|MmRuntimeLayoutError::InvalidRequest)?;
                        let(key,expires)=unsafe{invoke(call)}.and_then(runtime_native::trap::environment_view_from_call_success).map_err(|_|MmRuntimeLayoutError::InvalidRequest)?;
                        if facts[..3]!=scope.words()[..3]{return Err(MmRuntimeLayoutError::InvalidRequest);}
                        let view=shared::environment_service::View::from_words(facts,expires).ok_or(MmRuntimeLayoutError::InvalidRequest)?;
                        if key!=view.revision{return Err(MmRuntimeLayoutError::InvalidRequest);}op.observe_environment_view(view)?;
                    }
                    Phase::SourceMove => {
                        if replay
                            || !op.checked
                            || op.creator_key == 0
                            || op.cancel_requested
                            || offset != previous_accepted_sources as u64
                            || op.sources.len() != previous_sources + 1
                            || op.sources.len() > op.expected_sources
                        {
                            return Err(MmRuntimeLayoutError::WrongPhase);
                        }
                    }
                    Phase::Finalize => {
                        if !op.checked || op.creator_key == 0 || op.cancel_requested {
                            return Err(MmRuntimeLayoutError::WrongPhase);
                        }
                        if !op.begin_attempted {
                            let selection = approved
                                .source_selection()
                                .ok_or(MmRuntimeLayoutError::InvalidRequest)?;
                            let deadline = op.initial_stack_deadline(envelope.deadline)?;
                            let prepared = unsafe {
                                op.prepare_checked_layout_with(
                                    approved.package_inputs(),
                                    selection,
                                    reply,
                                    deadline,
                                    &mut |call| invoke(call),
                                    |control, attempted| begin_ordinary_control(control, attempted, deadline),
                                )
                            };
                            match prepared {
                                Ok(()) => {}
                                Err(scriptos_system_services::mm_ordinary_input::Error::Capacity)
                                    if !op.cancel_requested => return Err(MmRuntimeLayoutError::CapacityExceeded),
                                Err(_) if !op.cancel_requested => return Err(MmRuntimeLayoutError::InvalidRequest),
                                Err(_) => {}
                            }
                        }
                        let deadline = op.initial_stack_deadline(envelope.deadline)?;
                        if !op.cancel_requested {
                            if registry.reserve_ordinary_namespace_ids(&mut op).is_err() {
                                op.cancel_requested = true;
                            }
                        }
                        if !op.cancel_requested {
                            let selection = approved.source_selection()
                                .ok_or(MmRuntimeLayoutError::InvalidRequest)?;
                            let completed = unsafe { op.complete_checked_layout_with(
                                approved.package_inputs(), selection, deadline,
                                &mut |call| invoke(call),
                            ) };
                            if completed.is_err() { op.cancel_requested = true; }
                            if !op.cancel_requested && registry.prepare_ordinary_runtime_layout(&op).is_err() {
                                op.cancel_requested = true;
                            }
                        }
                        // Unknown creation retains the same operation and original cancel path.
                        if op.cancel_requested {
                            if let Ok(observation) = invoke_ordinary_control(
                                op.control(Action::Cancel, RawHandle::INVALID), deadline,
                            ) {
                                op.observe(observation)?;
                            }
                            ordinary_terminal_cleanup(&mut op);
                        }
                    }
                }
            }
            Request::Query { .. } | Request::Cancel { .. } => {
                registry.admit_ordinary_frame(
                    &mut op,
                    request.request_id(),
                    [
                        if matches!(request, Request::Cancel { .. }) {
                            9
                        } else {
                            8
                        },
                        0,
                        0,
                    ],
                )?;
                if matches!(request, Request::Cancel { .. }) {
                    op.cancel_requested = true;
                }
                if let Some(control) =
                    op.recovery_control(matches!(request, Request::Query { .. }), reply)
                {
                    if let Ok(observation) = invoke_ordinary_control(control, envelope.deadline) {
                        op.observe(observation)?;
                    }
                }
                // key0 Cancel cannot turn its Reply into a Query authorization. Closing/key0
                // remains pending, allowing the real caller Query to recover the original key.
                ordinary_terminal_cleanup(&mut op);
            }
        }
        Ok(())
    })();
    if result.is_err() && op.sources.len() > previous_sources {
        let source = *op.sources.last().unwrap();
        // A failed post-Receive Validate is not a failed transfer. Only an actual local Close
        // removes this reference. Unknown remains retained in this operation until the actual reference Close.
        if close_ordinary_source(source).is_ok() {
            op.sources.pop();
        } else {
            op.retain_rejected_receive()
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        }
    }
    let response = match result {
        Ok(()) => {
            registry.commit_ordinary_frame(&mut op);
            ordinary_response(&op, matches!(request,
                Request::Begin { phase: Phase::Finalize, .. }), envelope.deadline)
        }
        Err(e) => op
            .creator_refused
            .map_or_else(|| failure(e), MmSystemMemoryReply::Failed),
    };
    registry.restore_ordinary(index, op);
    response
}

#[cfg(all(
    target_os = "scriptos",
    feature = "c4-memory-import",
    feature = "package-verification"
))]
fn begin_ordinary_control(
    request: shared::memory_control_ordinary::MemoryControlOrdinaryRequest,
    attempted: &mut bool,
    deadline: AbsoluteDeadline,
) -> Result<shared::memory_control_ordinary::MemoryControlOrdinaryObservation, KernelCallError> {
    request.validate().map_err(KernelCallError::Kernel)?;
    let snapshot = snapshot_control_words(&request.words(), deadline)?;
    let call = match TrapCall::memory_control_ordinary_creator(
        mm_memory_control_handle(),
        snapshot.handle(),
        deadline,
    ) {
        Ok(call) => call,
        Err(status) => {
            close_control_buffer(snapshot)
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
            return Err(KernelCallError::Kernel(status));
        }
    };
    // Descriptor/snapshot refusal above cannot have created a target. Set this only at the
    // exact first creating invocation boundary, so lost results cannot cause a second Begin.
    *attempted = true;
    let result = unsafe { invoke(call) };
    close_control_buffer(snapshot).unwrap_or_else(|_| runtime_native::entry_contract_failure());
    result.and_then(|r| {
        shared::memory_control_ordinary::MemoryControlOrdinaryObservation::from_result_words(
            r.words,
        )
        .map_err(|_| KernelCallError::NonCanonicalSuccess)
    })
}
