//! C3 Entropy root: one sealed source client, one Random provider and one in-page DRBG core.
//!
//! The binary owns no device or memory authority. SYSTEM MM publishes the one approved source
//! window, the kernel enforces both bulk terminal dispositions, and all source/output bytes stay
//! within their invocation-scoped mappings.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

use core::{cell::UnsafeCell, mem::MaybeUninit};

use entropy_core::ProductionEntropyCore;
use runtime_native::trap::KernelCallError;
use shared::{
    entropy_source::EntropySourceProviderStatus,
    kernel_abi::{KernelStatus, OperationId, BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE},
    random_service::{
        RandomProviderStatus, RANDOM_SERVICE_OPERATION_DESCRIBE_STATE,
        RANDOM_SERVICE_OPERATION_FILL,
    },
};

#[cfg(all(target_os = "scriptos", not(target_endian = "little")))]
compile_error!("the ScriptOS entropy root requires a little-endian target");
#[cfg(all(target_os = "scriptos", not(target_pointer_width = "64")))]
compile_error!("the ScriptOS entropy root requires a 64-bit target");
#[cfg(all(
    target_os = "scriptos",
    feature = "m1-boot",
    not(feature = "c4-memory-import")
))]
compile_error!("the M1 entropy seed requires the C4 SystemMemory contract");

#[cfg(target_os = "scriptos")]
use core::{hint::spin_loop, ptr::write_volatile};
#[cfg(target_os = "scriptos")]
use entropy_core::{
    ClockObservation, CoreError, FillContext, ObjectRef, Quality, State, StateSnapshot,
    SOURCE_BATCH_BYTES, SOURCE_PROFILE_VIRTIO_RNG,
};
#[cfg(target_os = "scriptos")]
use runtime_native::{
    trap::{
        invoke, process_boot_context_from_call_success, BootMonotonicInstant,
        BufferLocalWindowObservation as RuntimeBufferObservation, ControlBufferSnapshot,
        EndpointReceiveDelivery, InvocationStartResult, InvocationTakeResultDelivery,
        IpcWaitResult, KernelCallSuccess, TrapCall, WaitManyResult,
    },
    StartupContext,
};
#[cfg(target_os = "scriptos")]
use scriptos_system_services::{kernel_call_failure_status, retry_root_request};
#[cfg(target_os = "scriptos")]
use shared::{
    entropy_source::{
        EntropySourceProtocolError, EntropySourceReply, EntropySourceRequest,
        ENTROPY_SOURCE_BATCH_BYTES,
    },
    kernel_abi::{
        AbsoluteDeadline, BufferLocalWindowObservation, InvocationResultEnvelope,
        ProcessBootContextObservation, RawHandle, ReceivedInvocationEnvelope, WaitSpec,
        BOOT_FAULT_REPLY_KEY_BYTES, ENDPOINT_REQUEST_AVAILABLE,
        INVOCATION_RESULT_ENVELOPE_MAX_BYTES, INVOCATION_TERMINAL,
        RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES,
    },
    memory_service::{
        MmSystemMemoryProtocolError, MmSystemMemoryProviderStatus, MmSystemMemoryReply,
        MmSystemMemoryRequest, MmSystemMemoryRequestId,
    },
    random_service::{
        RandomEndpointRequest, RandomProfile, RandomQuality, RandomServiceProtocolError,
        RandomServiceReply, RandomState,
    },
    startup_abi::StartupEnvironment,
    system_boot::{
        entropy_boot_clock_handle, entropy_failure_digest, entropy_memory_client_handle,
        entropy_process_self_handle, entropy_random_provider_handle, entropy_source_client_handle,
        C3_ENTROPY_ROOT_INDEX, ENTROPY_ENTRY_CONTRACT_ID, ENTROPY_FIRST_SEED_ATTEMPT_TICKS,
        ENTROPY_RANDOM_CALL_DEADLINE_TICKS, ENTROPY_SOURCE_BATCH_DEADLINE_TICKS,
        ENTROPY_SOURCE_BULK_PROFILE_KEY, QEMU_VIRT_M1_ROOT_ROLE_IDS,
    },
};

#[cfg(all(target_os = "scriptos", feature = "c4-memory-import"))]
use shared::system_boot::c4_entropy_ready_contract_digest as entropy_ready_contract_digest;
#[cfg(all(target_os = "scriptos", not(feature = "c4-memory-import")))]
use shared::system_boot::entropy_ready_contract_digest;

const PAGE_BYTES: usize = 4096;
const _: [(); PAGE_BYTES - core::mem::size_of::<ProductionEntropyCore>()] =
    [(); PAGE_BYTES - core::mem::size_of::<ProductionEntropyCore>()];

#[cfg(target_os = "scriptos")]
const SOURCE_WAIT_USER_KEY: u64 = 0x534f_5552_4345;
#[cfg(target_os = "scriptos")]
const RANDOM_WAIT_USER_KEY: u64 = 0x5241_4e44_4f4d;

#[cfg(target_os = "scriptos")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
enum EntropyFailureStage {
    EntryContract = 1,
    Clock = 2,
    BootContext = 3,
    SourceWindow = 4,
    Core = 5,
    Ready = 6,
    Source = 7,
    Wait = 8,
    Random = 9,
    BootFaultKey = 10,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SourceFailureDisposition {
    Temporary,
    ProviderLost,
    Fatal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RandomWindowFailureDisposition {
    InvalidRequest,
    NotAuthorized,
    TerminalSafe,
    Fatal,
}

impl RandomWindowFailureDisposition {
    const fn reply_status(self) -> Option<RandomProviderStatus> {
        match self {
            Self::InvalidRequest | Self::TerminalSafe => Some(RandomProviderStatus::InvalidRequest),
            Self::NotAuthorized => Some(RandomProviderStatus::NotAuthorized),
            Self::Fatal => None,
        }
    }
}

const fn classify_random_window_status(status: KernelStatus) -> RandomWindowFailureDisposition {
    match status {
        KernelStatus::UnsupportedOperation => RandomWindowFailureDisposition::InvalidRequest,
        KernelStatus::OperationDenied => RandomWindowFailureDisposition::NotAuthorized,
        KernelStatus::StaleHandle
        | KernelStatus::DeadlineExceeded
        | KernelStatus::Cancelled
        | KernelStatus::StalePermit
        | KernelStatus::AlreadyCompleted
        | KernelStatus::ClockEpochMismatch
        | KernelStatus::WrongState => RandomWindowFailureDisposition::TerminalSafe,
        _ => RandomWindowFailureDisposition::Fatal,
    }
}

const fn classify_source_start_status(status: KernelStatus) -> SourceFailureDisposition {
    match status {
        KernelStatus::WouldBlock
        | KernelStatus::ResourceExhausted
        | KernelStatus::DeadlineExceeded
        | KernelStatus::Cancelled
        | KernelStatus::ClockEpochMismatch => SourceFailureDisposition::Temporary,
        KernelStatus::ProviderDead => SourceFailureDisposition::ProviderLost,
        _ => SourceFailureDisposition::Fatal,
    }
}

const fn classify_source_terminal_status(status: KernelStatus) -> SourceFailureDisposition {
    match status {
        KernelStatus::DeadlineExceeded
        | KernelStatus::Cancelled
        | KernelStatus::ClockEpochMismatch => SourceFailureDisposition::Temporary,
        KernelStatus::ProviderDead => SourceFailureDisposition::ProviderLost,
        _ => SourceFailureDisposition::Fatal,
    }
}

const fn classify_source_provider_status(
    status: EntropySourceProviderStatus,
) -> SourceFailureDisposition {
    match status {
        EntropySourceProviderStatus::DeviceError
        | EntropySourceProviderStatus::Cancelled
        | EntropySourceProviderStatus::Unavailable => SourceFailureDisposition::Temporary,
        EntropySourceProviderStatus::InvalidRequest
        | EntropySourceProviderStatus::NotAuthorized => SourceFailureDisposition::Fatal,
        EntropySourceProviderStatus::Success => SourceFailureDisposition::Fatal,
    }
}

const fn is_known_random_operation(operation: OperationId) -> bool {
    operation.0 == RANDOM_SERVICE_OPERATION_DESCRIBE_STATE.0
        || operation.0 == RANDOM_SERVICE_OPERATION_FILL.0
}

#[cfg(feature = "m1-boot")]
fn ordinary_random_caller_is_authorized(
    expected: shared::caller_source::CallerSource,
    observed: shared::caller_source::CallerSource,
    envelope: shared::kernel_abi::ReceivedInvocationEnvelope,
    system_workspace: u64,
) -> bool {
    let sender = envelope.current_sender;
    expected == observed
        && system_workspace != 0
        && envelope.is_well_formed()
        && envelope.expects_reply
        && !envelope.delegated
        && envelope.origin == sender
        && sender.workspace_id == system_workspace
        && sender.subject_kind == shared::kernel_abi::ReceivedSubjectKind::System
        && sender.issuer_kind == shared::kernel_abi::ReceivedIssuerKind::Assembler
        && is_known_random_operation(envelope.operation)
}

const fn random_window_length(requested: u64) -> Option<u64> {
    if requested == 0 {
        return None;
    }
    let rounded = match requested.checked_add(4095) {
        Some(value) => value / 4096 * 4096,
        None => return None,
    };
    if rounded == 0 {
        None
    } else {
        Some(rounded)
    }
}

const fn random_window_is_exact(gva: u64, length: u64, access: u64, requested: u64) -> bool {
    let Some(expected_length) = random_window_length(requested) else {
        return false;
    };
    access == BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE
        && gva % PAGE_BYTES as u64 == 0
        && length == expected_length
        && gva.checked_add(length).is_some()
}

fn wait_round_time_expired(error: &KernelCallError) -> bool {
    matches!(
        error,
        KernelCallError::Kernel(KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch)
    )
}

#[repr(C, align(4096))]
struct EntropyStatePage {
    core: UnsafeCell<MaybeUninit<ProductionEntropyCore>>,
    padding: [u8; PAGE_BYTES - core::mem::size_of::<ProductionEntropyCore>()],
}

const _: [(); PAGE_BYTES] = [(); core::mem::size_of::<EntropyStatePage>()];
const _: [(); PAGE_BYTES] = [(); core::mem::align_of::<EntropyStatePage>()];

#[cfg(target_os = "scriptos")]
extern "C" {
    static __scriptos_entropy_state_start: u8;
    static __scriptos_entropy_source_scratch_start: u8;
    static __scriptos_entropy_control_start: u8;
}

#[cfg(target_os = "scriptos")]
runtime_native::scriptos_native_entry!(entropy_main);

#[cfg(target_os = "scriptos")]
fn entropy_main(context: StartupContext<'static>) -> ! {
    let data = context.data();
    let header = data.header();
    if header.entry_contract != ENTROPY_ENTRY_CONTRACT_ID
        || header.argv_count != 0
        || header.environment != StartupEnvironment::NoEnvironment
    {
        fail_before_ready(
            EntropyFailureStage::EntryContract,
            KernelStatus::AbiRevisionMismatch,
        );
    }
    #[cfg(feature = "m1-boot")]
    let ordinary_credential = match data.provisioning_region() {
        Ok(None) => None,
        Ok(Some(_)) => Some(
            data.service_provisioning()
                .ok()
                .and_then(shared::caller_source::CallerSource::decode)
                .unwrap_or_else(|| {
                    fail_before_ready(
                        EntropyFailureStage::EntryContract,
                        KernelStatus::AbiRevisionMismatch,
                    )
                }),
        ),
        Err(_) => fail_before_ready(
            EntropyFailureStage::EntryContract,
            KernelStatus::AbiRevisionMismatch,
        ),
    };
    #[cfg(not(feature = "m1-boot"))]
    if data.require_absent_provisioning().is_err() {
        fail_before_ready(
            EntropyFailureStage::EntryContract,
            KernelStatus::AbiRevisionMismatch,
        );
    }
    let initial_now = now().unwrap_or_else(|error| {
        fail_before_ready(
            EntropyFailureStage::Clock,
            kernel_call_failure_status(error),
        )
    });
    let boot_deadline = initial_now
        .checked_add_ticks(ENTROPY_RANDOM_CALL_DEADLINE_TICKS)
        .unwrap_or_else(|| {
            fail_before_ready(EntropyFailureStage::Clock, KernelStatus::ResourceExhausted)
        });
    let describe =
        TrapCall::process_describe_boot_context(entropy_process_self_handle(), boot_deadline)
            .unwrap_or_else(|status| fail_before_ready(EntropyFailureStage::BootContext, status));
    let boot_context = unsafe { invoke(describe) }
        .and_then(process_boot_context_from_call_success)
        .unwrap_or_else(|error| {
            fail_before_ready(
                EntropyFailureStage::BootContext,
                kernel_call_failure_status(error),
            )
        });
    if boot_context.root_role() != QEMU_VIRT_M1_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize] {
        fail_before_ready(
            EntropyFailureStage::BootContext,
            KernelStatus::OperationDenied,
        );
    }

    let request = MmSystemMemoryRequest::AcquireBulkBufferWindow {
        request: MmSystemMemoryRequestId::new(1)
            .unwrap_or_else(|| runtime_native::entry_contract_failure()),
        profile_key: ENTROPY_SOURCE_BULK_PROFILE_KEY,
    };
    let source_buffer = match call_mm_until_terminal(request) {
        MmSystemMemoryReply::BulkBufferWindow {
            buffer,
            gva,
            length,
        } if gva == source_page_address() && length == ENTROPY_SOURCE_BATCH_BYTES => buffer,
        MmSystemMemoryReply::Failed(status) => fail_before_ready(
            EntropyFailureStage::SourceWindow,
            mm_provider_failure_status(status),
        ),
        _ => fail_before_ready(
            EntropyFailureStage::SourceWindow,
            KernelStatus::AbiRevisionMismatch,
        ),
    };
    // AcquireBulkBufferWindow returns the exact sealed owner window above. DescribeLocalWindow
    // is a provider-only observation and cannot describe this CallerOwned source buffer.

    let core = ProductionEntropyCore::production(
        boot_context.boot_generation(),
        boot_context.root_role(),
        SOURCE_PROFILE_VIRTIO_RNG,
    )
    .unwrap_or_else(|_| {
        fail_before_ready(EntropyFailureStage::Core, KernelStatus::AbiRevisionMismatch)
    });
    // SAFETY: the linker reserves this aligned SystemSecret page exclusively for the sole Entropy
    // thread. It is initialized exactly once before Ready, and no reference is published.
    let core = unsafe { (&mut *state_page().core.get()).write(core) };

    let ready = TrapCall::boot_root_ready(entropy_ready_contract_digest())
        .unwrap_or_else(|status| fail_before_ready(EntropyFailureStage::Ready, status));
    unsafe { invoke(ready) }
        .and_then(KernelCallSuccess::expect_empty)
        .unwrap_or_else(|error| {
            fail_before_ready(
                EntropyFailureStage::Ready,
                kernel_call_failure_status(error),
            )
        });

    EntropyRuntime {
        boot_context,
        source_buffer,
        source_lost: false,
        fault_key_installed: false,
        random_sequence: 0,
        attempt: None,
        pending: None,
        retry_at: None,
        #[cfg(feature = "m1-boot")]
        ordinary_credential,
    }
    .serve(core)
}

#[cfg(target_os = "scriptos")]
#[derive(Clone, Copy)]
struct RuntimeFailure {
    stage: EntropyFailureStage,
    status: KernelStatus,
}

#[cfg(target_os = "scriptos")]
impl RuntimeFailure {
    const fn new(stage: EntropyFailureStage, status: KernelStatus) -> Self {
        Self { stage, status }
    }

    fn boundary(stage: EntropyFailureStage, error: KernelCallError) -> Self {
        Self::new(stage, kernel_call_failure_status(error))
    }
}

#[cfg(target_os = "scriptos")]
#[derive(Clone, Copy)]
struct SeedAttempt {
    deadline: AbsoluteDeadline,
    successful_batches: u8,
}

#[cfg(target_os = "scriptos")]
#[derive(Clone, Copy)]
struct SourcePending {
    invocation: RawHandle,
    expected_sequence: u64,
    deadline: AbsoluteDeadline,
    fail_after_reap: Option<RuntimeFailure>,
}

#[cfg(target_os = "scriptos")]
struct EntropyRuntime {
    boot_context: ProcessBootContextObservation,
    source_buffer: RawHandle,
    source_lost: bool,
    fault_key_installed: bool,
    random_sequence: u64,
    attempt: Option<SeedAttempt>,
    pending: Option<SourcePending>,
    retry_at: Option<AbsoluteDeadline>,
    #[cfg(feature = "m1-boot")]
    ordinary_credential: Option<shared::caller_source::CallerSource>,
}

#[cfg(target_os = "scriptos")]
impl EntropyRuntime {
    fn serve(mut self, core: &mut ProductionEntropyCore) -> ! {
        loop {
            if let Some(pending) = self.pending.take() {
                if let Some(failure) = pending.fail_after_reap {
                    let cleanup = self.reap_source(core, pending, true, true);
                    fail_after_ready(cleanup.err().unwrap_or(failure));
                }
                match self.wait_source_or_random(core, pending) {
                    Ok(PendingProgress::StillPending(pending)) => {
                        self.pending = Some(pending);
                    }
                    Ok(PendingProgress::Reap { pending, cancel }) => {
                        let result = self
                            .reap_source(core, pending, cancel, false)
                            .unwrap_or_else(|failure| fail_after_ready(failure));
                        self.finish_source(core, result);
                    }
                    Err(failure) => {
                        let cleanup = self.reap_source(core, pending, true, true);
                        fail_after_ready(cleanup.err().unwrap_or(failure));
                    }
                }
                continue;
            }

            if !self.fault_key_installed && core.snapshot().state == State::CryptoReady {
                self.install_boot_fault_key(core)
                    .unwrap_or_else(|failure| fail_after_ready(failure));
            }
            let state = core.snapshot().state;
            if !needs_source(state) || self.source_lost {
                self.attempt = None;
                self.retry_at = None;
                let deadline =
                    service_deadline(ENTROPY_RANDOM_CALL_DEADLINE_TICKS).unwrap_or_else(|error| {
                        fail_after_ready(RuntimeFailure::boundary(
                            EntropyFailureStage::Clock,
                            error,
                        ))
                    });
                self.wait_and_serve_random(core, deadline)
                    .unwrap_or_else(|failure| fail_after_ready(failure));
                continue;
            }

            if let Some(attempt) = self.attempt {
                let instant = now().unwrap_or_else(|error| {
                    fail_after_ready(RuntimeFailure::boundary(EntropyFailureStage::Clock, error))
                });
                if attempt.successful_batches >= 2 || deadline_reached(instant, attempt.deadline) {
                    self.mark_temporary(core)
                        .unwrap_or_else(|failure| fail_after_ready(failure));
                    self.finish_attempt(attempt.deadline);
                    continue;
                }
                match self.start_source(attempt.deadline) {
                    Ok(SourceStart::Pending(pending)) => self.pending = Some(pending),
                    Ok(SourceStart::Temporary) => {
                        self.mark_temporary(core)
                            .unwrap_or_else(|failure| fail_after_ready(failure));
                        self.finish_attempt(attempt.deadline);
                    }
                    Ok(SourceStart::ProviderLost) => self
                        .mark_provider_lost(core)
                        .unwrap_or_else(|failure| fail_after_ready(failure)),
                    Err(failure) => fail_after_ready(failure),
                }
                continue;
            }

            if let Some(retry_at) = self.retry_at {
                let instant = now().unwrap_or_else(|error| {
                    fail_after_ready(RuntimeFailure::boundary(EntropyFailureStage::Clock, error))
                });
                if instant.clock_epoch() != retry_at.clock_epoch {
                    let retry_at = instant
                        .checked_add_ticks(ENTROPY_FIRST_SEED_ATTEMPT_TICKS)
                        .unwrap_or_else(|| {
                            fail_after_ready(RuntimeFailure::new(
                                EntropyFailureStage::Clock,
                                KernelStatus::ResourceExhausted,
                            ))
                        });
                    self.retry_at = Some(retry_at);
                    self.wait_and_serve_random(core, retry_at)
                        .unwrap_or_else(|failure| fail_after_ready(failure));
                    continue;
                }
                if !deadline_reached(instant, retry_at) {
                    self.wait_and_serve_random(core, retry_at)
                        .unwrap_or_else(|failure| fail_after_ready(failure));
                    continue;
                }
            }
            let deadline =
                service_deadline(ENTROPY_FIRST_SEED_ATTEMPT_TICKS).unwrap_or_else(|error| {
                    fail_after_ready(RuntimeFailure::boundary(EntropyFailureStage::Clock, error))
                });
            self.retry_at = None;
            self.attempt = Some(SeedAttempt {
                deadline,
                successful_batches: 0,
            });
        }
    }

    /// The sealed Entropy stack is private SystemSecret storage. A successful Generate consumes
    /// the original DRBG sequence even if the following trap fails; there is no retry after send.
    #[inline(never)]
    fn install_boot_fault_key(
        &mut self,
        core: &mut ProductionEntropyCore,
    ) -> Result<(), RuntimeFailure> {
        let instant =
            now().map_err(|error| RuntimeFailure::boundary(EntropyFailureStage::Clock, error))?;
        let mut key = [0u8; BOOT_FAULT_REPLY_KEY_BYTES];
        let generated = core.generate_boot_fault_reply_key(clock_observation(instant), &mut key);
        let result = match generated {
            Ok(_) => TrapCall::boot_install_fault_reply_key(key.as_ptr() as u64)
                .map_err(|status| RuntimeFailure::new(EntropyFailureStage::BootFaultKey, status))
                .and_then(|call| {
                    // SAFETY: key is an initialized stack array kept alive and immutable until
                    // this synchronous kernel copyin returns, then it is zeroized.
                    unsafe { invoke(call) }
                        .and_then(KernelCallSuccess::expect_empty)
                        .map_err(|error| {
                            RuntimeFailure::boundary(EntropyFailureStage::BootFaultKey, error)
                        })
                })
                .map(|()| {
                    self.fault_key_installed = true;
                }),
            // No bytes were produced. The next loop observes the core's new state and uses
            // the existing source recovery flow; this is not a repeated kernel deposit.
            Err(CoreError::NotSeeded | CoreError::ReseedRequired | CoreError::InvalidClock) => {
                Ok(())
            }
            Err(CoreError::CounterExhausted) => Err(RuntimeFailure::new(
                EntropyFailureStage::BootFaultKey,
                KernelStatus::ResourceExhausted,
            )),
            Err(_) => Err(RuntimeFailure::new(
                EntropyFailureStage::BootFaultKey,
                KernelStatus::WrongState,
            )),
        };
        // SAFETY: this local buffer is exclusively owned and remains valid across the
        // synchronous trap. Clear on success and every failure before the terminal path.
        unsafe { volatile_zero(key.as_mut_ptr(), key.len()) };
        result
    }

    fn start_source(
        &self,
        attempt_deadline: AbsoluteDeadline,
    ) -> Result<SourceStart, RuntimeFailure> {
        // SAFETY: no source Invocation exists here, so the owner mapping is visible. The exact
        // source window was proven at bootstrap and after every prior terminal return.
        unsafe { volatile_zero(source_page_ptr(), PAGE_BYTES) };
        let attempt_now =
            now().map_err(|error| RuntimeFailure::boundary(EntropyFailureStage::Clock, error))?;
        if attempt_now.clock_epoch() != attempt_deadline.clock_epoch {
            return Ok(SourceStart::Temporary);
        }
        let snapshot_deadline = earlier_deadline(
            attempt_now
                .checked_add_ticks(ENTROPY_SOURCE_BATCH_DEADLINE_TICKS)
                .ok_or(RuntimeFailure::new(
                    EntropyFailureStage::Clock,
                    KernelStatus::ResourceExhausted,
                ))?,
            attempt_deadline,
        );
        let request =
            EntropySourceRequest::fill_batch(0, self.source_buffer).ok_or(RuntimeFailure::new(
                EntropyFailureStage::Source,
                KernelStatus::AbiRevisionMismatch,
            ))?;
        // The attachment grant inside the descriptor bytes is the source buffer's borrow
        // deadline, not the invoke call deadline: Endpoint::Invoke admission rejects any call
        // deadline further than the sealed source endpoint's 1_000_000-tick ceiling ahead of now.
        let descriptor =
            request
                .encode_buffer_descriptor(attempt_deadline)
                .ok_or(RuntimeFailure::new(
                    EntropyFailureStage::Source,
                    KernelStatus::AbiRevisionMismatch,
                ))?;
        let snapshot = snapshot_control(&descriptor, snapshot_deadline)
            .map_err(|error| RuntimeFailure::boundary(EntropyFailureStage::Source, error))?;
        let call_now = match now() {
            Ok(instant) => instant,
            Err(error) => {
                return close_then(
                    snapshot,
                    Err(RuntimeFailure::boundary(EntropyFailureStage::Clock, error)),
                );
            }
        };
        if call_now.clock_epoch() != attempt_deadline.clock_epoch {
            return close_then(snapshot, Ok(SourceStart::Temporary));
        }
        let Some(ceiling) = call_now.checked_add_ticks(ENTROPY_SOURCE_BATCH_DEADLINE_TICKS) else {
            return close_then(
                snapshot,
                Err(RuntimeFailure::new(
                    EntropyFailureStage::Clock,
                    KernelStatus::ResourceExhausted,
                )),
            );
        };
        let call_deadline = earlier_deadline(ceiling, attempt_deadline);
        let start_call = TrapCall::entropy_source_invoke_start(
            entropy_source_client_handle(),
            request,
            snapshot.handle(),
            call_deadline,
        )
        .map_err(KernelCallError::Kernel);
        // SAFETY: the control descriptor has been copied to an immutable Buffer snapshot;
        // invocation custody begins here and the source page is not borrowed through Rust.
        let started = start_call
            .and_then(|call| unsafe { invoke(call) })
            .and_then(InvocationStartResult::from_call_success);
        let snapshot_close = close_snapshot(snapshot);
        match (started, snapshot_close) {
            (Ok(started), close) => Ok(SourceStart::Pending(SourcePending {
                invocation: started.invocation(),
                expected_sequence: 0,
                deadline: call_deadline,
                fail_after_reap: close
                    .err()
                    .map(|error| RuntimeFailure::boundary(EntropyFailureStage::Source, error)),
            })),
            (Err(error), Ok(())) => match error {
                KernelCallError::Kernel(status) => match classify_source_start_status(status) {
                    SourceFailureDisposition::Temporary => Ok(SourceStart::Temporary),
                    SourceFailureDisposition::ProviderLost => Ok(SourceStart::ProviderLost),
                    SourceFailureDisposition::Fatal => {
                        Err(RuntimeFailure::boundary(EntropyFailureStage::Source, error))
                    }
                },
                _ => Err(RuntimeFailure::boundary(EntropyFailureStage::Source, error)),
            },
            (_, Err(error)) => Err(RuntimeFailure::boundary(EntropyFailureStage::Source, error)),
        }
    }

    fn wait_source_or_random(
        &mut self,
        core: &mut ProductionEntropyCore,
        mut pending: SourcePending,
    ) -> Result<PendingProgress, RuntimeFailure> {
        let wait = wait_many_source_and_random(
            pending.invocation,
            pending.expected_sequence,
            entropy_random_provider_handle(),
            self.random_sequence,
            pending.deadline,
        )?;
        match wait {
            WaitSelection::Spurious { source, sequence } => {
                if source {
                    pending.expected_sequence = sequence;
                } else {
                    self.random_sequence = sequence;
                }
                Ok(PendingProgress::StillPending(pending))
            }
            WaitSelection::SourceTerminal { sequence } => {
                pending.expected_sequence = sequence;
                Ok(PendingProgress::Reap {
                    pending,
                    cancel: false,
                })
            }
            WaitSelection::RandomRequest { sequence } => {
                self.random_sequence = sequence;
                self.receive_and_serve_random(core)?;
                Ok(PendingProgress::StillPending(pending))
            }
            WaitSelection::SourceDeadline => Ok(PendingProgress::Reap {
                pending,
                cancel: true,
            }),
        }
    }

    fn reap_source(
        &self,
        core: &mut ProductionEntropyCore,
        pending: SourcePending,
        cancel: bool,
        discard: bool,
    ) -> Result<SourceTerminal, RuntimeFailure> {
        if cancel {
            let call = TrapCall::invocation_cancel(pending.invocation)
                .map_err(|status| RuntimeFailure::new(EntropyFailureStage::Source, status))?;
            match unsafe { invoke(call) }.and_then(KernelCallSuccess::expect_empty) {
                Ok(())
                | Err(KernelCallError::Kernel(
                    KernelStatus::AlreadyCompleted | KernelStatus::Cancelled,
                )) => {}
                Err(error) => {
                    return Err(RuntimeFailure::boundary(EntropyFailureStage::Source, error))
                }
            }
            wait_invocation_for_reap(pending.invocation, pending.expected_sequence)?;
        }

        let take = TrapCall::invocation_take_result(
            pending.invocation,
            control_page_address(),
            INVOCATION_RESULT_ENVELOPE_MAX_BYTES as u64,
        )
        .map_err(|status| RuntimeFailure::new(EntropyFailureStage::Source, status))?;
        // SAFETY: the sole service thread owns its Ordinary control page for the complete
        // synchronous result copyout; only a validated delivery prefix is decoded afterwards.
        let delivery = unsafe { invoke(take) }
            .and_then(InvocationTakeResultDelivery::from_call_success)
            .map_err(|error| RuntimeFailure::boundary(EntropyFailureStage::Source, error));
        let envelope = delivery.map(|delivery| {
            // SAFETY: TakeResult initialized exactly this bounded prefix in the Ordinary control
            // page. It is decoded by value before the page is reused.
            let bytes = unsafe { control_prefix(delivery.envelope_bytes()) };
            InvocationResultEnvelope::decode(bytes).map_err(|_| {
                RuntimeFailure::new(
                    EntropyFailureStage::Source,
                    KernelStatus::AbiRevisionMismatch,
                )
            })
        });
        let close = TrapCall::close_invocation(pending.invocation)
            .map_err(|status| RuntimeFailure::new(EntropyFailureStage::Source, status))
            .and_then(|call| {
                unsafe { invoke(call) }
                    .and_then(KernelCallSuccess::expect_empty)
                    .map_err(|error| RuntimeFailure::boundary(EntropyFailureStage::Source, error))
            });

        // A successful TakeResult delivery proves the invocation is terminal. This source route
        // is sealed ReturnOnAnyTerminal, whose mapping tail restores the exact MM-issued owner
        // window before terminal visibility. A failed TakeResult gives no such proof: propagate
        // that failure without reading or scrubbing the possibly transferred source page.
        let envelope = envelope?;
        if let Err(failure) = close {
            // SAFETY: successful terminal delivery above proves the source owner mapping is
            // restored. Clear the returned secret before failing on the observer close.
            unsafe { volatile_zero(source_page_ptr(), PAGE_BYTES) };
            return Err(failure);
        }
        let envelope = match envelope {
            Ok(envelope) => envelope,
            Err(failure) => {
                // SAFETY: same restored-window proof as above.
                unsafe { volatile_zero(source_page_ptr(), PAGE_BYTES) };
                return Err(failure);
            }
        };
        if discard {
            // SAFETY: same restored-window proof as above; no bytes are interpreted.
            unsafe { volatile_zero(source_page_ptr(), PAGE_BYTES) };
            return Ok(SourceTerminal::Discarded);
        }

        match EntropySourceReply::decode(envelope) {
            Ok(reply) if reply.status() == EntropySourceProviderStatus::Success => {
                let instant = now()
                    .map_err(|error| RuntimeFailure::boundary(EntropyFailureStage::Clock, error));
                let result = instant.and_then(|instant| {
                    // SAFETY: successful terminal delivery proves this exact MM-issued source
                    // page is owner-visible. `ingest_batch` never retains the borrow.
                    let batch = unsafe { &*(source_page_ptr().cast::<[u8; SOURCE_BATCH_BYTES]>()) };
                    match core.ingest_batch(
                        clock_observation(instant),
                        reply.source_epoch(),
                        reply.batch_sequence(),
                        batch,
                    ) {
                        Ok(_) => Ok(SourceTerminal::Ingested),
                        Err(CoreError::Source(_)) => Ok(SourceTerminal::HealthRejected),
                        Err(error) => Err(core_source_failure(error)),
                    }
                });
                // SAFETY: the exact restored page remains owner-visible and the core borrow ended.
                unsafe { volatile_zero(source_page_ptr(), PAGE_BYTES) };
                result
            }
            Ok(reply) => {
                // SAFETY: no failure reply bytes are accepted as entropy; clear the whole page.
                unsafe { volatile_zero(source_page_ptr(), PAGE_BYTES) };
                match classify_source_provider_status(reply.status()) {
                    SourceFailureDisposition::Temporary => Ok(SourceTerminal::Temporary),
                    SourceFailureDisposition::ProviderLost => Ok(SourceTerminal::ProviderLost),
                    SourceFailureDisposition::Fatal => Err(RuntimeFailure::new(
                        EntropyFailureStage::Source,
                        KernelStatus::OperationDenied,
                    )),
                }
            }
            Err(EntropySourceProtocolError::Transport(status)) => {
                // SAFETY: transport failure cannot contribute bytes, but custody is restored.
                unsafe { volatile_zero(source_page_ptr(), PAGE_BYTES) };
                match classify_source_terminal_status(status) {
                    SourceFailureDisposition::Temporary => Ok(SourceTerminal::Temporary),
                    SourceFailureDisposition::ProviderLost => Ok(SourceTerminal::ProviderLost),
                    SourceFailureDisposition::Fatal => {
                        Err(RuntimeFailure::new(EntropyFailureStage::Source, status))
                    }
                }
            }
            Err(
                EntropySourceProtocolError::Delivery(_)
                | EntropySourceProtocolError::InvalidShape
                | EntropySourceProtocolError::UnsupportedOperation
                | EntropySourceProtocolError::NonCanonicalReply,
            ) => {
                // SAFETY: malformed terminal data is never ingested and the restored page is
                // cleared before generation failure.
                unsafe { volatile_zero(source_page_ptr(), PAGE_BYTES) };
                Err(RuntimeFailure::new(
                    EntropyFailureStage::Source,
                    KernelStatus::AbiRevisionMismatch,
                ))
            }
        }
    }

    fn finish_source(&mut self, core: &mut ProductionEntropyCore, terminal: SourceTerminal) {
        let attempt = self.attempt.unwrap_or_else(|| {
            fail_after_ready(RuntimeFailure::new(
                EntropyFailureStage::Source,
                KernelStatus::WrongState,
            ))
        });
        match terminal {
            SourceTerminal::Ingested => {
                let successful_batches =
                    attempt
                        .successful_batches
                        .checked_add(1)
                        .unwrap_or_else(|| {
                            fail_after_ready(RuntimeFailure::new(
                                EntropyFailureStage::Source,
                                KernelStatus::ResourceExhausted,
                            ))
                        });
                if core.snapshot().state == State::CryptoReady || successful_batches >= 2 {
                    if core.snapshot().state == State::CryptoReady {
                        self.attempt = None;
                        self.retry_at = None;
                    } else {
                        self.finish_attempt(attempt.deadline);
                    }
                } else {
                    self.attempt = Some(SeedAttempt {
                        successful_batches,
                        ..attempt
                    });
                }
            }
            SourceTerminal::Temporary => {
                self.mark_temporary(core)
                    .unwrap_or_else(|failure| fail_after_ready(failure));
                self.finish_attempt(attempt.deadline);
            }
            SourceTerminal::ProviderLost => self
                .mark_provider_lost(core)
                .unwrap_or_else(|failure| fail_after_ready(failure)),
            SourceTerminal::HealthRejected => self.finish_attempt(attempt.deadline),
            SourceTerminal::Discarded => fail_after_ready(RuntimeFailure::new(
                EntropyFailureStage::Source,
                KernelStatus::WrongState,
            )),
        }
    }

    fn finish_attempt(&mut self, earliest_retry: AbsoluteDeadline) {
        let instant = now().unwrap_or_else(|error| {
            fail_after_ready(RuntimeFailure::boundary(EntropyFailureStage::Clock, error))
        });
        let earliest_retry = if instant.clock_epoch() == earliest_retry.clock_epoch {
            earliest_retry
        } else {
            instant
                .checked_add_ticks(ENTROPY_FIRST_SEED_ATTEMPT_TICKS)
                .unwrap_or_else(|| {
                    fail_after_ready(RuntimeFailure::new(
                        EntropyFailureStage::Clock,
                        KernelStatus::ResourceExhausted,
                    ))
                })
        };
        self.attempt = None;
        self.retry_at = Some(earliest_retry);
    }

    fn mark_temporary(&self, core: &mut ProductionEntropyCore) -> Result<(), RuntimeFailure> {
        core.mark_source_unavailable()
            .map_err(core_transition_failure)
    }

    fn mark_provider_lost(
        &mut self,
        core: &mut ProductionEntropyCore,
    ) -> Result<(), RuntimeFailure> {
        core.mark_provider_lost().map_err(core_transition_failure)?;
        self.source_lost = true;
        self.attempt = None;
        self.retry_at = None;
        Ok(())
    }

    fn wait_and_serve_random(
        &mut self,
        core: &mut ProductionEntropyCore,
        deadline: AbsoluteDeadline,
    ) -> Result<(), RuntimeFailure> {
        let call = TrapCall::wait_endpoint_request(
            entropy_random_provider_handle(),
            self.random_sequence,
            deadline,
        )
        .map_err(|status| RuntimeFailure::new(EntropyFailureStage::Wait, status))?;
        match unsafe { invoke(call) }.and_then(IpcWaitResult::from_endpoint_call_success) {
            Ok(observation) => {
                self.random_sequence = observation.readiness_sequence();
                self.receive_and_serve_random(core)
            }
            Err(KernelCallError::Kernel(
                KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
            )) => Ok(()),
            Err(error) => Err(RuntimeFailure::boundary(EntropyFailureStage::Wait, error)),
        }
    }

    fn receive_and_serve_random(
        &mut self,
        core: &mut ProductionEntropyCore,
    ) -> Result<(), RuntimeFailure> {
        let deadline = service_deadline(ENTROPY_RANDOM_CALL_DEADLINE_TICKS)
            .map_err(|error| RuntimeFailure::boundary(EntropyFailureStage::Clock, error))?;
        let receive = TrapCall::endpoint_receive(
            entropy_random_provider_handle(),
            control_page_address(),
            RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64,
            deadline,
        )
        .map_err(|status| RuntimeFailure::new(EntropyFailureStage::Random, status))?;
        // SAFETY: the Ordinary control page is private to this thread during Receive; the
        // returned delivery length gates the subsequent request-envelope decode.
        let delivery = match unsafe { invoke(receive) }
            .and_then(EndpointReceiveDelivery::from_call_success)
        {
            Ok(delivery) => delivery,
            Err(KernelCallError::Kernel(
                KernelStatus::WouldBlock
                | KernelStatus::DeadlineExceeded
                | KernelStatus::ClockEpochMismatch,
            )) => return Ok(()),
            Err(error) => return Err(RuntimeFailure::boundary(EntropyFailureStage::Random, error)),
        };
        let reply = delivery.reply().ok_or(RuntimeFailure::new(
            EntropyFailureStage::Random,
            KernelStatus::AbiRevisionMismatch,
        ))?;
        // SAFETY: Receive initialized this bounded Ordinary control-page prefix. Decode copies all
        // fields by value before any later trap reuses the page.
        let bytes = unsafe { control_prefix(delivery.envelope_bytes()) };
        let envelope = ReceivedInvocationEnvelope::decode(bytes).map_err(|_| {
            RuntimeFailure::new(
                EntropyFailureStage::Random,
                KernelStatus::AbiRevisionMismatch,
            )
        })?;
        if !is_known_random_operation(envelope.operation) {
            return Err(RuntimeFailure::new(
                EntropyFailureStage::Random,
                KernelStatus::UnsupportedOperation,
            ));
        }
        if envelope.delegated
            || envelope.origin != envelope.current_sender
            || !envelope.origin.is_well_formed()
            || !envelope.current_sender.is_well_formed()
        {
            return commit_random_rejection(
                reply,
                envelope.operation,
                RandomProviderStatus::NotAuthorized,
            );
        }
        #[cfg(feature = "m1-boot")]
        if envelope.current_sender.subject_kind == shared::kernel_abi::ReceivedSubjectKind::System {
            let Some(expected) = self.ordinary_credential else {
                return commit_random_rejection(
                    reply,
                    envelope.operation,
                    RandomProviderStatus::NotAuthorized,
                );
            };
            let mut bytes = [0; shared::caller_source::OBSERVATION_BYTES];
            let call = TrapCall::reply_describe_caller_source(
                reply,
                bytes.as_mut_ptr() as u64,
                envelope.deadline,
            )
            .map_err(|status| RuntimeFailure::new(EntropyFailureStage::Random, status))?;
            let observed = match unsafe { invoke(call) } {
                Ok(result) if result.words == [bytes.len() as u64, 0, 0] => {
                    shared::caller_source::CallerSource::decode(&bytes).ok_or(
                        RuntimeFailure::new(
                            EntropyFailureStage::Random,
                            KernelStatus::AbiRevisionMismatch,
                        ),
                    )?
                }
                Err(KernelCallError::Kernel(_)) => {
                    return commit_random_rejection(
                        reply,
                        envelope.operation,
                        RandomProviderStatus::NotAuthorized,
                    )
                }
                _ => {
                    return Err(RuntimeFailure::new(
                        EntropyFailureStage::Random,
                        KernelStatus::AbiRevisionMismatch,
                    ))
                }
            };
            if !ordinary_random_caller_is_authorized(
                expected,
                observed,
                envelope,
                self.boot_context.system_workspace(),
            ) {
                return commit_random_rejection(
                    reply,
                    envelope.operation,
                    RandomProviderStatus::NotAuthorized,
                );
            }
        }
        let request = match RandomEndpointRequest::decode(envelope) {
            Ok(request) => request,
            Err(RandomServiceProtocolError::InvalidShape) => {
                return commit_random_rejection(
                    reply,
                    envelope.operation,
                    RandomProviderStatus::InvalidRequest,
                )
            }
            Err(RandomServiceProtocolError::UnsupportedOperation) => {
                return Err(RuntimeFailure::new(
                    EntropyFailureStage::Random,
                    KernelStatus::UnsupportedOperation,
                ))
            }
            Err(
                RandomServiceProtocolError::NonCanonicalReply
                | RandomServiceProtocolError::Transport(_)
                | RandomServiceProtocolError::Delivery(_),
            ) => {
                return Err(RuntimeFailure::new(
                    EntropyFailureStage::Random,
                    KernelStatus::AbiRevisionMismatch,
                ))
            }
        };
        match request {
            RandomEndpointRequest::DescribeState => {
                let result = describe_state_reply(core.snapshot()).ok_or(RuntimeFailure::new(
                    EntropyFailureStage::Random,
                    KernelStatus::WrongState,
                ))?;
                commit_random_reply(reply, result)
            }
            RandomEndpointRequest::RandomFill {
                requested_length,
                quality,
                buffer,
            } => self.serve_random_fill(
                core,
                reply,
                request,
                envelope,
                requested_length,
                quality,
                buffer,
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn serve_random_fill(
        &self,
        core: &mut ProductionEntropyCore,
        reply: RawHandle,
        request: RandomEndpointRequest,
        envelope: ReceivedInvocationEnvelope,
        requested_length: u64,
        quality: RandomQuality,
        buffer: RawHandle,
    ) -> Result<(), RuntimeFailure> {
        if quality != RandomQuality::Cryptographic {
            let failure = RandomServiceReply::failure(
                RANDOM_SERVICE_OPERATION_FILL,
                RandomProviderStatus::NotAuthorized,
            )
            .ok_or(RuntimeFailure::new(
                EntropyFailureStage::Random,
                KernelStatus::AbiRevisionMismatch,
            ))?;
            return commit_random_reply(reply, failure);
        }
        let caller_process = match ObjectRef::new(
            envelope.origin.process_slot,
            envelope.origin.process_generation,
        ) {
            Some(object) => object,
            None => {
                return commit_random_reply(
                    reply,
                    random_failure(RandomProviderStatus::NotAuthorized)?,
                )
            }
        };
        let endpoint = match ObjectRef::new(envelope.endpoint_slot, envelope.endpoint_generation) {
            Some(object) => object,
            None => {
                return commit_random_reply(
                    reply,
                    random_failure(RandomProviderStatus::NotAuthorized)?,
                )
            }
        };
        let fill_context = FillContext {
            boot_generation: self.boot_context.boot_generation(),
            root_role: self.boot_context.root_role(),
            caller_workspace: envelope.origin.workspace_id,
            caller_workspace_generation: envelope.origin.workspace_generation,
            caller_process,
            package_instance: envelope.origin.package_instance_id,
            endpoint,
            endpoint_epoch: envelope.endpoint_epoch,
            quality: Quality::Cryptographic,
        };
        let instant =
            now().map_err(|error| RuntimeFailure::boundary(EntropyFailureStage::Clock, error))?;
        // Describe is the last external call before touching the non-retained local mapping.
        let observation = match describe_buffer(buffer, envelope.deadline) {
            Ok(observation) => observation,
            Err(KernelCallError::Kernel(status)) => {
                let disposition = classify_random_window_status(status);
                let Some(reply_status) = disposition.reply_status() else {
                    return Err(RuntimeFailure::new(EntropyFailureStage::Random, status));
                };
                return commit_random_reply(reply, random_failure(reply_status)?);
            }
            Err(error) => return Err(RuntimeFailure::boundary(EntropyFailureStage::Random, error)),
        };
        if !random_window_is_exact(
            observation.gva(),
            observation.length(),
            observation.access(),
            requested_length,
        ) {
            return commit_random_reply(
                reply,
                random_failure(RandomProviderStatus::InvalidRequest)?,
            );
        }
        // Every semantic, identity, clock and exact-window prerequisite is closed before this
        // first data-plane effect. There is no trap between a successful Describe and this access.
        // SAFETY: DescribeLocalWindow proved the exact live provider mapping. Volatile clearing
        // immediately precedes Generate and covers padding as well as the requested output prefix.
        unsafe { volatile_zero(observation.gva() as *mut u8, observation.length() as usize) };
        // SAFETY: the same exact provider mapping remains live and the requested prefix is within
        // the proven rounded window. No reference survives the following ReplyCommit attempt.
        let output = unsafe {
            core::slice::from_raw_parts_mut(observation.gva() as *mut u8, requested_length as usize)
        };
        let generated = core.generate(&fill_context, clock_observation(instant), output);
        let result = match generated {
            Ok(receipt) => {
                RandomServiceReply::random_fill(receipt.entropy_epoch, receipt.output_sequence)
                    .ok_or(RuntimeFailure::new(
                        EntropyFailureStage::Random,
                        KernelStatus::WrongState,
                    ))?
            }
            Err(CoreError::NotSeeded) => random_failure(RandomProviderStatus::EntropyUnavailable)?,
            Err(CoreError::ReseedRequired | CoreError::InvalidClock) => {
                random_failure(RandomProviderStatus::ReseedRequired)?
            }
            Err(CoreError::InvalidIdentity) => random_failure(RandomProviderStatus::NotAuthorized)?,
            Err(CoreError::InvalidQuality | CoreError::InvalidLength) => {
                random_failure(RandomProviderStatus::InvalidRequest)?
            }
            Err(CoreError::CounterExhausted) => {
                return Err(RuntimeFailure::new(
                    EntropyFailureStage::Core,
                    KernelStatus::ResourceExhausted,
                ))
            }
            Err(CoreError::Source(_)) => {
                return Err(RuntimeFailure::new(
                    EntropyFailureStage::Core,
                    KernelStatus::WrongState,
                ))
            }
        };
        // From this point onward the Random window may already be restored or revoked by a
        // competing terminal path. Never inspect, clear or otherwise dereference it again.
        commit_random_reply(reply, result)
    }
}

#[cfg(target_os = "scriptos")]
enum SourceStart {
    Pending(SourcePending),
    Temporary,
    ProviderLost,
}

#[cfg(target_os = "scriptos")]
enum SourceTerminal {
    Ingested,
    Temporary,
    ProviderLost,
    HealthRejected,
    Discarded,
}

#[cfg(target_os = "scriptos")]
enum PendingProgress {
    StillPending(SourcePending),
    Reap {
        pending: SourcePending,
        cancel: bool,
    },
}

#[cfg(target_os = "scriptos")]
enum WaitSelection {
    Spurious { source: bool, sequence: u64 },
    SourceTerminal { sequence: u64 },
    RandomRequest { sequence: u64 },
    SourceDeadline,
}

#[cfg(target_os = "scriptos")]
fn wait_many_source_and_random(
    source: RawHandle,
    source_sequence: u64,
    random: RawHandle,
    random_sequence: u64,
    deadline: AbsoluteDeadline,
) -> Result<WaitSelection, RuntimeFailure> {
    let specs = [
        WaitSpec {
            target: source,
            interests: INVOCATION_TERMINAL,
            flags: 0,
            expected: source_sequence,
            user_key: SOURCE_WAIT_USER_KEY,
        },
        WaitSpec {
            target: random,
            interests: ENDPOINT_REQUEST_AVAILABLE,
            flags: 0,
            expected: random_sequence,
            user_key: RANDOM_WAIT_USER_KEY,
        },
    ];
    let mut bytes = [0u8; WaitSpec::BYTE_LEN * 2];
    bytes[..WaitSpec::BYTE_LEN].copy_from_slice(&specs[0].to_le_bytes());
    bytes[WaitSpec::BYTE_LEN..].copy_from_slice(&specs[1].to_le_bytes());
    let snapshot = match snapshot_control(&bytes, deadline) {
        Ok(snapshot) => snapshot,
        Err(error) if wait_round_time_expired(&error) => {
            return Ok(WaitSelection::SourceDeadline);
        }
        Err(error) => return Err(RuntimeFailure::boundary(EntropyFailureStage::Wait, error)),
    };
    let wait = TrapCall::wait_many(snapshot.handle(), 2, deadline)
        .map_err(KernelCallError::Kernel)
        // SAFETY: the wait-set descriptor is held by the live immutable snapshot; no caller
        // VA or Rust borrow is retained after this synchronous wait.
        .and_then(|call| unsafe { invoke(call) })
        .and_then(|result| WaitManyResult::from_call_success(result, 2));
    let close = close_snapshot(snapshot);
    if let Err(error) = close {
        if wait_round_time_expired(&error) {
            return Ok(WaitSelection::SourceDeadline);
        }
        return Err(RuntimeFailure::boundary(EntropyFailureStage::Wait, error));
    }
    match wait {
        Ok(observation) => {
            let source = match observation.spec_index() {
                0 if observation.user_key() == SOURCE_WAIT_USER_KEY => true,
                1 if observation.user_key() == RANDOM_WAIT_USER_KEY => false,
                _ => {
                    return Err(RuntimeFailure::new(
                        EntropyFailureStage::Wait,
                        KernelStatus::AbiRevisionMismatch,
                    ))
                }
            };
            if observation.readiness() == 0 {
                return Ok(WaitSelection::Spurious {
                    source,
                    sequence: observation.readiness_sequence(),
                });
            }
            match (source, observation.readiness()) {
                (true, INVOCATION_TERMINAL) => Ok(WaitSelection::SourceTerminal {
                    sequence: observation.readiness_sequence(),
                }),
                (false, ENDPOINT_REQUEST_AVAILABLE) => Ok(WaitSelection::RandomRequest {
                    sequence: observation.readiness_sequence(),
                }),
                _ => Err(RuntimeFailure::new(
                    EntropyFailureStage::Wait,
                    KernelStatus::AbiRevisionMismatch,
                )),
            }
        }
        Err(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
            | KernelStatus::Cancelled
            | KernelStatus::ClockEpochMismatch,
        )) => Ok(WaitSelection::SourceDeadline),
        Err(error) => Err(RuntimeFailure::boundary(EntropyFailureStage::Wait, error)),
    }
}

#[cfg(target_os = "scriptos")]
fn wait_invocation_for_reap(
    invocation: RawHandle,
    expected_sequence: u64,
) -> Result<(), RuntimeFailure> {
    let deadline = service_deadline(ENTROPY_SOURCE_BATCH_DEADLINE_TICKS)
        .map_err(|error| RuntimeFailure::boundary(EntropyFailureStage::Clock, error))?;
    let wait = TrapCall::wait_invocation_terminal(invocation, expected_sequence, deadline)
        .map_err(|status| RuntimeFailure::new(EntropyFailureStage::Source, status))?;
    match unsafe { invoke(wait) }.and_then(IpcWaitResult::from_invocation_call_success) {
        Ok(_) => Ok(()),
        Err(error) => Err(RuntimeFailure::boundary(EntropyFailureStage::Source, error)),
    }
}

#[cfg(target_os = "scriptos")]
fn call_mm_until_terminal(request: MmSystemMemoryRequest) -> MmSystemMemoryReply {
    // All attempts belong to the same MM request and retain its original clock/end.
    let deadline = service_deadline(ENTROPY_SOURCE_BATCH_DEADLINE_TICKS).unwrap_or_else(|error| {
        fail_before_ready(
            EntropyFailureStage::Clock,
            kernel_call_failure_status(error),
        )
    });
    retry_root_request(
        || match call_mm_once(request, deadline) {
            Ok(MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::Pending))
            | Err(KernelCallError::Kernel(
                KernelStatus::Cancelled
                | KernelStatus::DeadlineExceeded
                | KernelStatus::ClockEpochMismatch,
            )) => Ok(None),
            Ok(reply) => Ok(Some(reply)),
            Err(error) => Err(kernel_call_failure_status(error)),
        },
        yield_once,
        KernelStatus::ResourceExhausted,
    )
    .unwrap_or_else(|status| fail_before_ready(EntropyFailureStage::SourceWindow, status))
}

#[cfg(target_os = "scriptos")]
fn call_mm_once(
    request: MmSystemMemoryRequest,
    deadline: AbsoluteDeadline,
) -> Result<MmSystemMemoryReply, KernelCallError> {
    let start = TrapCall::mm_system_memory_invoke_start(
        entropy_memory_client_handle(),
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
                deadline = service_deadline(ENTROPY_RANDOM_CALL_DEADLINE_TICKS)?;
            }
            Err(error) => return Err(error),
        }
    }
    let take = TrapCall::invocation_take_result(
        invocation,
        control_page_address(),
        INVOCATION_RESULT_ENVELOPE_MAX_BYTES as u64,
    )
    .map_err(KernelCallError::Kernel)?;
    // SAFETY: the sole service thread owns the Ordinary result page through TakeResult and
    // decodes only the successful bounded delivery prefix after the trap returns.
    let delivery =
        unsafe { invoke(take) }.and_then(InvocationTakeResultDelivery::from_call_success)?;
    // SAFETY: TakeResult initialized this exact Ordinary control-page prefix; decode copies it.
    let bytes = unsafe { control_prefix(delivery.envelope_bytes()) };
    InvocationResultEnvelope::decode(bytes).map_err(|_| KernelCallError::NonCanonicalSuccess)
}

#[cfg(target_os = "scriptos")]
fn snapshot_control(
    bytes: &[u8],
    deadline: AbsoluteDeadline,
) -> Result<ControlBufferSnapshot, KernelCallError> {
    if bytes.is_empty() || bytes.len() > PAGE_BYTES {
        return Err(KernelCallError::Kernel(KernelStatus::InvalidDescriptor));
    }
    // SAFETY: the sole service thread writes this Ordinary page and snapshots the prefix before
    // any reuse. No SystemSecret page is reachable through this helper.
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), control_page_ptr(), bytes.len());
    }
    let call = TrapCall::snapshot_control_buffer(
        entropy_process_self_handle(),
        control_page_address(),
        bytes.len() as u64,
        deadline,
    )
    .map_err(KernelCallError::Kernel)?;
    // SAFETY: control_page_ptr holds the initialized Ordinary prefix and remains private to
    // this thread until the synchronous Snapshot copyin has finished.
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
fn close_then(
    snapshot: ControlBufferSnapshot,
    kept: Result<SourceStart, RuntimeFailure>,
) -> Result<SourceStart, RuntimeFailure> {
    match close_snapshot(snapshot) {
        Ok(()) => kept,
        Err(error) => Err(RuntimeFailure::boundary(EntropyFailureStage::Source, error)),
    }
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
fn describe_state_reply(snapshot: StateSnapshot) -> Option<RandomServiceReply> {
    let state = match snapshot.state {
        State::Unseeded => RandomState::Unseeded,
        State::DegradedNoEntropy => RandomState::DegradedNoEntropy,
        State::CryptoReady => RandomState::CryptoReady,
        State::ReseedRequired => RandomState::ReseedRequired,
        State::DeterministicTestReady => return None,
    };
    RandomServiceReply::describe_state(
        state,
        RandomProfile::HmacDrbgSha256Rbg2NpV1,
        snapshot.state_sequence,
        snapshot.entropy_epoch,
    )
}

#[cfg(target_os = "scriptos")]
fn random_failure(status: RandomProviderStatus) -> Result<RandomServiceReply, RuntimeFailure> {
    RandomServiceReply::failure(RANDOM_SERVICE_OPERATION_FILL, status).ok_or(RuntimeFailure::new(
        EntropyFailureStage::Random,
        KernelStatus::AbiRevisionMismatch,
    ))
}

#[cfg(target_os = "scriptos")]
fn commit_random_rejection(
    reply: RawHandle,
    operation: OperationId,
    status: RandomProviderStatus,
) -> Result<(), RuntimeFailure> {
    let result = RandomServiceReply::failure(operation, status).ok_or(RuntimeFailure::new(
        EntropyFailureStage::Random,
        KernelStatus::AbiRevisionMismatch,
    ))?;
    let call = TrapCall::random_service_rejection_reply_commit(reply, operation, result)
        .map_err(|status| RuntimeFailure::new(EntropyFailureStage::Random, status))?;
    finish_random_reply(unsafe { invoke(call) }.and_then(KernelCallSuccess::expect_empty))
}

#[cfg(target_os = "scriptos")]
fn commit_random_reply(reply: RawHandle, result: RandomServiceReply) -> Result<(), RuntimeFailure> {
    let call = TrapCall::random_service_reply_commit(reply, result)
        .map_err(|status| RuntimeFailure::new(EntropyFailureStage::Random, status))?;
    finish_random_reply(unsafe { invoke(call) }.and_then(KernelCallSuccess::expect_empty))
}

#[cfg(target_os = "scriptos")]
fn finish_random_reply(result: Result<(), KernelCallError>) -> Result<(), RuntimeFailure> {
    match result {
        Ok(())
        | Err(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
            | KernelStatus::Cancelled
            | KernelStatus::StaleHandle
            | KernelStatus::AlreadyCompleted,
        )) => Ok(()),
        Err(error) => Err(RuntimeFailure::boundary(EntropyFailureStage::Random, error)),
    }
}

#[cfg(target_os = "scriptos")]
fn core_source_failure(error: CoreError) -> RuntimeFailure {
    match error {
        CoreError::CounterExhausted => {
            RuntimeFailure::new(EntropyFailureStage::Core, KernelStatus::ResourceExhausted)
        }
        _ => RuntimeFailure::new(EntropyFailureStage::Core, KernelStatus::WrongState),
    }
}

#[cfg(target_os = "scriptos")]
fn core_transition_failure(error: CoreError) -> RuntimeFailure {
    match error {
        CoreError::CounterExhausted => {
            RuntimeFailure::new(EntropyFailureStage::Core, KernelStatus::ResourceExhausted)
        }
        _ => RuntimeFailure::new(EntropyFailureStage::Core, KernelStatus::WrongState),
    }
}

#[cfg(target_os = "scriptos")]
fn needs_source(state: State) -> bool {
    matches!(
        state,
        State::Unseeded | State::DegradedNoEntropy | State::ReseedRequired
    )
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
    let call = TrapCall::clock_now(entropy_boot_clock_handle()).map_err(KernelCallError::Kernel)?;
    unsafe { invoke(call) }.and_then(BootMonotonicInstant::from_call_success)
}

#[cfg(target_os = "scriptos")]
fn service_deadline(relative_ticks: u64) -> Result<AbsoluteDeadline, KernelCallError> {
    now()?
        .checked_add_ticks(relative_ticks)
        .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
}

#[cfg(target_os = "scriptos")]
const fn clock_observation(instant: BootMonotonicInstant) -> ClockObservation {
    ClockObservation {
        epoch: instant.clock_epoch(),
        ticks: instant.ticks(),
    }
}

#[cfg(target_os = "scriptos")]
const fn deadline_reached(instant: BootMonotonicInstant, deadline: AbsoluteDeadline) -> bool {
    instant.clock_epoch() != deadline.clock_epoch || instant.ticks() >= deadline.ticks
}

#[cfg(target_os = "scriptos")]
const fn earlier_deadline(left: AbsoluteDeadline, right: AbsoluteDeadline) -> AbsoluteDeadline {
    if left.clock_epoch == right.clock_epoch && left.ticks <= right.ticks {
        left
    } else {
        right
    }
}

#[cfg(target_os = "scriptos")]
fn fail_before_ready(stage: EntropyFailureStage, status: KernelStatus) -> ! {
    let digest = entropy_failure_digest(stage as u32, status as u32);
    if let Ok(call) = TrapCall::boot_root_ready_failed(status as u32, digest) {
        let _ = unsafe { invoke(call) };
    }
    runtime_native::entry_contract_failure()
}

#[cfg(target_os = "scriptos")]
fn fail_after_ready(failure: RuntimeFailure) -> ! {
    let call = TrapCall::process_exit_declare(failure.status as u32, failure.stage as u32);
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
fn state_page() -> &'static EntropyStatePage {
    // SAFETY: this address is an aligned exact-size linker reservation. The shared reference is
    // only used to reach its UnsafeCell, and the service has exactly one thread.
    unsafe { &*(state_page_address() as *const EntropyStatePage) }
}

#[cfg(target_os = "scriptos")]
fn state_page_address() -> u64 {
    let address: u64;
    // SAFETY: `lla` only materializes the PC-relative address of this linker-defined symbol. A
    // normal Rust static reference would require a writable GOT in this PIE and violate the
    // exact zero-file-byte control-page contract.
    unsafe {
        core::arch::asm!(
            "lla {address}, {symbol}",
            address = out(reg) address,
            symbol = sym __scriptos_entropy_state_start,
            options(nostack, nomem)
        );
    }
    address
}

#[cfg(target_os = "scriptos")]
fn source_page_ptr() -> *mut u8 {
    let address: u64;
    // SAFETY: same PC-relative linker-symbol address materialization as `state_page_address`.
    unsafe {
        core::arch::asm!(
            "lla {address}, {symbol}",
            address = out(reg) address,
            symbol = sym __scriptos_entropy_source_scratch_start,
            options(nostack, nomem)
        );
    }
    address as *mut u8
}

#[cfg(target_os = "scriptos")]
fn source_page_address() -> u64 {
    source_page_ptr() as u64
}

#[cfg(target_os = "scriptos")]
fn control_page_ptr() -> *mut u8 {
    let address: u64;
    // SAFETY: same PC-relative linker-symbol address materialization as `state_page_address`.
    unsafe {
        core::arch::asm!(
            "lla {address}, {symbol}",
            address = out(reg) address,
            symbol = sym __scriptos_entropy_control_start,
            options(nostack, nomem)
        );
    }
    address as *mut u8
}

#[cfg(target_os = "scriptos")]
fn control_page_address() -> u64 {
    control_page_ptr() as u64
}

#[cfg(target_os = "scriptos")]
unsafe fn control_prefix(bytes: usize) -> &'static [u8] {
    debug_assert!(bytes <= PAGE_BYTES);
    // SAFETY: callers prove the kernel initialized this bounded prefix immediately before decode.
    unsafe { core::slice::from_raw_parts(control_page_ptr().cast_const(), bytes) }
}

#[cfg(target_os = "scriptos")]
unsafe fn volatile_zero(start: *mut u8, bytes: usize) {
    for offset in 0..bytes {
        // SAFETY: every caller proves exclusive writable custody of this exact range.
        unsafe { write_volatile(start.add(offset), 0) };
    }
}

#[cfg(not(target_os = "scriptos"))]
fn main() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "m1-boot")]
    #[test]
    fn ordinary_random_access_uses_configured_reply_source() {
        use shared::caller_source::CallerSource;
        use shared::kernel_abi::{
            AbsoluteDeadline, RawHandle, ReceivedCallerIdentity, ReceivedInvocationEnvelope,
            ReceivedIssuerKind, ReceivedSubjectKind, MAX_DESCRIPTOR_WORDS, MAX_HANDLE_ATTACHMENTS,
        };
        let caller = ReceivedCallerIdentity {
            process_slot: 3,
            process_generation: 4,
            subject_kind: ReceivedSubjectKind::System,
            issuer_kind: ReceivedIssuerKind::Assembler,
            workspace_generation: 1,
            subject_primary: 5,
            subject_role: 6,
            workspace_id: 1,
            package_instance_id: 6,
            issuer_revision: 5,
        };
        let mut envelope = ReceivedInvocationEnvelope {
            expects_reply: true,
            delegated: false,
            interface_revision: shared::random_service::RANDOM_SERVICE_INTERFACE_REVISION,
            operation: RANDOM_SERVICE_OPERATION_DESCRIBE_STATE,
            inline_count: 0,
            descriptor_word_count: 0,
            attachment_count: 0,
            delegation_depth: 0,
            deadline: AbsoluteDeadline::new(100, 3),
            call_slot: 1,
            call_generation: 1,
            audit_trace_epoch: 3,
            audit_trace_sequence: 1,
            endpoint_slot: 9,
            endpoint_generation: 1,
            endpoint_epoch: 1,
            origin: caller,
            current_sender: caller,
            inline_words: [0; 2],
            descriptor_words: [0; MAX_DESCRIPTOR_WORDS as usize],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        };
        let source = CallerSource::new([7; 32], 6).unwrap();
        assert!(ordinary_random_caller_is_authorized(
            source, source, envelope, 1
        ));
        for other in [
            CallerSource::new([8; 32], 6).unwrap(),
            CallerSource::new([7; 32], 7).unwrap(),
        ] {
            assert!(!ordinary_random_caller_is_authorized(
                source, other, envelope, 1
            ));
        }
        assert!(!ordinary_random_caller_is_authorized(
            source, source, envelope, 2
        ));
        envelope.delegated = true;
        assert!(!ordinary_random_caller_is_authorized(
            source, source, envelope, 1
        ));
        envelope.delegated = false;
        envelope.operation = OperationId(99);
        assert!(!ordinary_random_caller_is_authorized(
            source, source, envelope, 1
        ));
    }

    #[test]
    fn state_core_fits_the_exact_linker_page() {
        assert!(core::mem::size_of::<ProductionEntropyCore>() <= PAGE_BYTES);
        assert_eq!(core::mem::size_of::<EntropyStatePage>(), PAGE_BYTES);
        assert_eq!(core::mem::align_of::<EntropyStatePage>(), PAGE_BYTES);
    }

    #[test]
    fn source_failure_classes_keep_temporary_and_lost_distinct() {
        assert_eq!(
            classify_source_provider_status(EntropySourceProviderStatus::Unavailable),
            SourceFailureDisposition::Temporary
        );
        assert_eq!(
            classify_source_start_status(KernelStatus::ResourceExhausted),
            SourceFailureDisposition::Temporary
        );
        assert_eq!(
            classify_source_start_status(KernelStatus::ProviderDead),
            SourceFailureDisposition::ProviderLost
        );
        assert_eq!(
            classify_source_terminal_status(KernelStatus::ResourceExhausted),
            SourceFailureDisposition::Fatal
        );
        assert_eq!(
            classify_source_terminal_status(KernelStatus::ClockEpochMismatch),
            SourceFailureDisposition::Temporary
        );
        assert_eq!(
            classify_source_provider_status(EntropySourceProviderStatus::NotAuthorized),
            SourceFailureDisposition::Fatal
        );
    }

    #[test]
    fn random_window_rounding_is_exact_and_bounded_by_caller_validation() {
        assert_eq!(random_window_length(1), Some(4096));
        assert_eq!(random_window_length(4096), Some(4096));
        assert_eq!(random_window_length(4097), Some(8192));
        assert_eq!(random_window_length(65_536), Some(65_536));
        assert_eq!(random_window_length(0), None);
        assert_eq!(random_window_length(u64::MAX), None);
        assert!(random_window_is_exact(
            0x20_000,
            8192,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
            4097,
        ));
        assert!(!random_window_is_exact(
            0x20_001,
            8192,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
            4097,
        ));
        assert!(!random_window_is_exact(
            0x20_000,
            4096,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
            4097,
        ));
        assert!(!random_window_is_exact(
            0x20_000,
            8192,
            BUFFER_RIGHT_READ,
            4097,
        ));
    }

    #[test]
    fn random_window_failures_separate_caller_terminal_and_kernel_corruption() {
        for status in [
            KernelStatus::StaleHandle,
            KernelStatus::DeadlineExceeded,
            KernelStatus::Cancelled,
            KernelStatus::StalePermit,
            KernelStatus::AlreadyCompleted,
            KernelStatus::ClockEpochMismatch,
            KernelStatus::WrongState,
        ] {
            let disposition = classify_random_window_status(status);
            assert_eq!(disposition, RandomWindowFailureDisposition::TerminalSafe);
            assert_eq!(
                disposition.reply_status(),
                Some(RandomProviderStatus::InvalidRequest)
            );
        }
        assert_eq!(
            classify_random_window_status(KernelStatus::UnsupportedOperation),
            RandomWindowFailureDisposition::InvalidRequest
        );
        assert_eq!(
            classify_random_window_status(KernelStatus::OperationDenied),
            RandomWindowFailureDisposition::NotAuthorized
        );
        for status in [
            KernelStatus::InvalidHandle,
            KernelStatus::WrongHandleType,
            KernelStatus::AbiRevisionMismatch,
            KernelStatus::InvalidDescriptor,
        ] {
            assert_eq!(
                classify_random_window_status(status),
                RandomWindowFailureDisposition::Fatal
            );
        }
    }

    #[test]
    fn random_operation_policy_is_closed() {
        assert!(is_known_random_operation(
            RANDOM_SERVICE_OPERATION_DESCRIBE_STATE
        ));
        assert!(is_known_random_operation(RANDOM_SERVICE_OPERATION_FILL));
        assert!(!is_known_random_operation(OperationId(0)));
        assert!(!is_known_random_operation(OperationId(3)));
    }

    #[test]
    fn production_source_uses_exact_ready_contract_without_writable_carriers() {
        let source = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/bin/entropy.rs"));
        assert!(source.contains("boot_root_ready(entropy_ready_contract_digest())"));
        assert!(!source.contains(concat!("EntropyFailureStage", "::NotReady")));
        assert!(!source.contains(concat!("#[", "used]")));
        assert!(!source.contains(concat!("link_", "section")));
        assert!(!source.contains(concat!("static", " mut")));
        let fill = source
            .find("fn serve_random_fill")
            .expect("RandomFill service boundary must remain explicit");
        let fill = &source[fill..];
        let semantics = fill
            .find("if quality != RandomQuality::Cryptographic")
            .expect("RandomFill must reject unsupported quality before data effects");
        let identity = fill
            .find("let caller_process = match ObjectRef::new")
            .expect("RandomFill must derive caller identity before data effects");
        let endpoint = fill
            .find("let endpoint = match ObjectRef::new")
            .expect("RandomFill must derive endpoint identity before data effects");
        let clock = fill
            .find("let instant =")
            .expect("RandomFill must read the clock before data effects");
        let describe = fill
            .find("let observation = match describe_buffer")
            .expect("RandomFill must classify DescribeLocalWindow before use");
        let classify = fill
            .find("let disposition = classify_random_window_status")
            .expect("RandomFill must classify DescribeLocalWindow failures");
        let shape = fill
            .find("if !random_window_is_exact")
            .expect("RandomFill must validate the exact local window before use");
        let clear = fill
            .find("volatile_zero(observation.gva()")
            .expect("RandomFill must clear the proven window before generation");
        let generate = fill
            .find("core.generate(")
            .expect("RandomFill must generate only after window validation");
        assert!(
            semantics < identity
                && identity < endpoint
                && endpoint < clock
                && clock < describe
                && describe < classify
                && classify < shape
                && shape < clear
                && clear < generate
        );
    }

    #[test]
    fn wait_round_time_expired_distinguishes_time_faults_from_other_errors() {
        assert!(wait_round_time_expired(&KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
        )));
        assert!(wait_round_time_expired(&KernelCallError::Kernel(
            KernelStatus::ClockEpochMismatch
        )));
        assert!(!wait_round_time_expired(&KernelCallError::Kernel(
            KernelStatus::Cancelled
        )));
        assert!(!wait_round_time_expired(&KernelCallError::Kernel(
            KernelStatus::StalePermit
        )));
    }
}
