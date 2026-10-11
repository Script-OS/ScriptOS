//! SYSTEM MM root: import the complete immutable boot registry before publishing Ready.
//!
//! The mm-v4.1 artifact deliberately has one bootstrap/runtime thread and a statically wired registry. It
//! performs no heap allocation, paging, VFS or ordinary IPC before the handoff linearization point.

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
        MmRuntimeLayoutReservation, MmRuntimeLayoutReserveDecision,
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
        || data.require_absent_provisioning().is_err()
    {
        park_initialization_pending(
            MmInitializationFailureStage::EntryContract,
            KernelStatus::AbiRevisionMismatch,
        );
    }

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

    serve_system_memory(registry, operations)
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
) -> ! {
    let mut expected_sequence = 0;
    let mut fault_first = true;
    loop {
        let work = receive_system_memory_request(&mut expected_sequence, registry, fault_first);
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
            commit_system_memory_reply(
                reply,
                MmSystemMemoryReply::Failed(mm_runtime_layout_failure_status(error)),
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
            Err(_) => MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::InvalidRequest),
        };
        commit_system_memory_reply(reply, response);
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
) -> ReceivedSystemMemoryWork {
    loop {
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
                KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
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
            let profile = target.profile();
            let descriptor = MemoryControlPublishBulkBufferWindowRequest::new(
                MemoryControlAddressSpaceIdentity::new(
                    owner_address_space.slot,
                    owner_address_space.generation,
                )
                .unwrap_or_else(|| runtime_native::entry_contract_failure()),
                MemoryControlProcessIdentity::new(requester.slot, requester.generation)
                    .unwrap_or_else(|| runtime_native::entry_contract_failure()),
                record.request().raw(),
                shared::kernel_abi::BulkBufferProfileKey::new(profile.profile_key)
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
    let snapshot = snapshot_control_words(&request.words(), deadline)?;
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
fn commit_system_memory_reply(reply: RawHandle, response: MmSystemMemoryReply) {
    let descriptor = response.result_attachment().map(|source| {
        snapshot_exact_delegate_descriptor(source)
            .unwrap_or_else(|_| runtime_native::entry_contract_failure())
    });
    let descriptor_handle = descriptor
        .map(ControlBufferSnapshot::handle)
        .unwrap_or(RawHandle::INVALID);
    let attachment_count = u8::from(descriptor.is_some());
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
    match result {
        Ok(())
        | Err(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
            | KernelStatus::Cancelled
            | KernelStatus::StaleHandle
            | KernelStatus::AlreadyCompleted,
        )) => {}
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
