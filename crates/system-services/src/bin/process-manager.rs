//! PM root: a bounded mechanical BootServiceSet coordinator.
//!
//! It does not implement workspace assembly and does not inherit the legacy PID/Message PM. The
//! kernel-owned ledger decides permit eligibility from the signed StartAfter DAG; this service
//! only waits, commits and releases the exact observations installed in its fresh table.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(any(target_os = "scriptos", test))]
use runtime_native::{
    trap::{BootMonotonicInstant, KernelCallError, KernelCallSuccess, TrapCall},
    StartupContext,
};
#[cfg(any(target_os = "scriptos", test))]
use scriptos_system_services::{kernel_call_failure_status, PmBootstrapFailureStage};
#[cfg(any(target_os = "scriptos", test))]
use shared::{
    kernel_abi::{
        AbsoluteDeadline, KernelStatus, RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES,
        START_PERMIT_READY_COMMIT_ELIGIBLE, START_PERMIT_READY_TERMINAL,
    },
    process_service::{
        pm_ordinary_start_assembler_role, pm_ordinary_start_endpoint_handle, RequestError,
        StartOrdinaryRequest, StartOrdinaryStatus,
    },
    startup_abi::StartupEnvironment,
    system_boot::{
        pm_failure_digest, pm_ready_contract_digest, PM_BOOT_REQUEST_WINDOW_TICKS,
        PM_ENTRY_CONTRACT_ID,
    },
};

#[cfg(all(test, feature = "m1-boot"))]
use m1_tests::invoke;
#[cfg(all(target_os = "scriptos", not(test)))]
use runtime_native::trap::invoke;
#[cfg(all(
    any(target_os = "scriptos", test),
    not(feature = "m1-boot"),
    feature = "c4-memory-import"
))]
use shared::system_boot::{
    c4_pm_boot_clock_handle as pm_boot_clock_handle,
    c4_pm_child_start_permit as pm_child_start_permit, C4_SYSTEM_ROOT_COUNT as SYSTEM_ROOT_COUNT,
};
#[cfg(all(
    any(target_os = "scriptos", test),
    not(feature = "m1-boot"),
    not(feature = "c4-memory-import")
))]
use shared::system_boot::{
    pm_boot_clock_handle, pm_child_start_permit, C3_SYSTEM_ROOT_COUNT as SYSTEM_ROOT_COUNT,
};
#[cfg(all(any(target_os = "scriptos", test), feature = "m1-boot"))]
use shared::{
    boot_policy::M1_FOUNDATION_ROOT_COUNT,
    system_boot::{m1_pm_boot_clock_handle, m1_pm_child_start_permit, m1_pm_root_count},
};
#[cfg(all(test, not(feature = "m1-boot")))]
use tests::invoke;

#[cfg(target_os = "scriptos")]
runtime_native::scriptos_native_entry!(pm_main);

#[cfg(any(target_os = "scriptos", test))]
fn pm_main(context: StartupContext<'static>) -> ! {
    let data = context.data();
    let header = data.header();
    let expected_argv_count = u32::from(cfg!(feature = "m1-boot"));
    if header.entry_contract != PM_ENTRY_CONTRACT_ID
        || header.argv_count != expected_argv_count
        || header.environment != StartupEnvironment::NoEnvironment
        || data.require_absent_provisioning().is_err()
    {
        fail_before_ready(
            PmBootstrapFailureStage::EntryContract,
            KernelStatus::AbiRevisionMismatch,
        );
    }

    #[cfg(feature = "m1-boot")]
    let root_count = data
        .argument(0)
        .ok()
        .and_then(m1_pm_root_count)
        .unwrap_or_else(|| {
            fail_before_ready(
                PmBootstrapFailureStage::EntryContract,
                KernelStatus::AbiRevisionMismatch,
            )
        });
    #[cfg(not(feature = "m1-boot"))]
    let root_count = SYSTEM_ROOT_COUNT;
    #[cfg(feature = "m1-boot")]
    let clock = m1_pm_boot_clock_handle(root_count).unwrap_or_else(|| {
        fail_before_ready(
            PmBootstrapFailureStage::EntryContract,
            KernelStatus::AbiRevisionMismatch,
        )
    });
    #[cfg(not(feature = "m1-boot"))]
    let clock = pm_boot_clock_handle();
    let _ = now(clock).unwrap_or_else(|error| {
        fail_before_ready(
            PmBootstrapFailureStage::Clock,
            kernel_call_failure_status(error),
        )
    });
    let ready = TrapCall::boot_root_ready(pm_ready_contract_digest())
        .unwrap_or_else(|status| fail_before_ready(PmBootstrapFailureStage::Ready, status));
    unsafe { invoke(ready) }
        .and_then(|result| result.expect_empty())
        .unwrap_or_else(|error| {
            fail_before_ready(
                PmBootstrapFailureStage::Ready,
                kernel_call_failure_status(error),
            )
        });

    for root_index in 1..root_count {
        #[cfg(feature = "m1-boot")]
        let permit = m1_pm_child_start_permit(root_index, root_count);
        #[cfg(not(feature = "m1-boot"))]
        let permit = pm_child_start_permit(root_index);
        let permit = permit.unwrap_or_else(|| {
            fail_after_ready(
                PmBootstrapFailureStage::PermitWait,
                KernelStatus::AbiRevisionMismatch,
            )
        });
        let mut expected_sequence = 0;
        let commit_eligible = loop {
            let deadline = request_deadline(clock).unwrap_or_else(|error| {
                fail_after_ready(
                    PmBootstrapFailureStage::Deadline,
                    kernel_call_failure_status(error),
                )
            });
            let wait = TrapCall::wait_start_permit(
                permit,
                START_PERMIT_READY_COMMIT_ELIGIBLE | START_PERMIT_READY_TERMINAL,
                expected_sequence,
                deadline,
            )
            .unwrap_or_else(|status| fail_after_ready(PmBootstrapFailureStage::PermitWait, status));
            let observation = match unsafe { invoke(wait) }.and_then(|result| {
                runtime_native::trap::StartPermitWaitResult::from_call_success(result)
            }) {
                Ok(value) => value,
                Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)) => continue,
                Err(error) => fail_after_ready(
                    PmBootstrapFailureStage::PermitWait,
                    kernel_call_failure_status(error),
                ),
            };
            expected_sequence = observation.readiness_sequence();
            if observation.terminal() {
                #[cfg(feature = "m1-boot")]
                if root_index >= M1_FOUNDATION_ROOT_COUNT {
                    // A failed seed is not a PM failure. Kernel B1 must handle the terminal
                    // observation and its dependency-scoped cleanup.
                    break false;
                }
                fail_after_ready(
                    PmBootstrapFailureStage::PermitTerminal,
                    KernelStatus::ProviderDead,
                );
            }
            if observation.commit_eligible() {
                break true;
            }
        };
        if commit_eligible {
            let deadline = request_deadline(clock).unwrap_or_else(|error| {
                fail_after_ready(
                    PmBootstrapFailureStage::Deadline,
                    kernel_call_failure_status(error),
                )
            });
            let commit = TrapCall::start_commit(permit, deadline).unwrap_or_else(|status| {
                fail_after_ready(PmBootstrapFailureStage::StartCommit, status)
            });
            let result = unsafe { invoke(commit) }
                .and_then(runtime_native::trap::StartCommitResult::from_call_success)
                .unwrap_or_else(|error| {
                    fail_after_ready(
                        PmBootstrapFailureStage::StartCommit,
                        kernel_call_failure_status(error),
                    )
                });
            if let runtime_native::trap::StartCommitResult::TargetFailed { status, .. } = result {
                #[cfg(feature = "m1-boot")]
                let seed = root_index >= M1_FOUNDATION_ROOT_COUNT;
                #[cfg(not(feature = "m1-boot"))]
                let seed = false;
                if !seed {
                    fail_after_ready(PmBootstrapFailureStage::StartCommit, status);
                }
            }
        }

        let close = TrapCall::close_start_permit(permit).unwrap_or_else(|status| {
            fail_after_ready(PmBootstrapFailureStage::PermitClose, status)
        });
        unsafe { invoke(close) }
            .and_then(|result| result.expect_empty())
            .unwrap_or_else(|error| {
                fail_after_ready(
                    PmBootstrapFailureStage::PermitClose,
                    kernel_call_failure_status(error),
                )
            });
    }

    unsafe { invoke(TrapCall::yield_now()) }
        .and_then(|result| result.expect_empty())
        .unwrap_or_else(|error| {
            fail_after_ready(
                PmBootstrapFailureStage::IdleYield,
                kernel_call_failure_status(error),
            )
        });

    match (
        cfg!(feature = "m1-boot"),
        pm_ordinary_start_assembler_role(root_count),
    ) {
        (true, Some(role)) => {
            let endpoint = pm_ordinary_start_endpoint_handle(root_count).unwrap_or_else(|| {
                fail_after_ready(
                    PmBootstrapFailureStage::EntryContract,
                    KernelStatus::AbiRevisionMismatch,
                )
            });
            serve_ordinary_starts(clock, endpoint, role)
        }
        _ => idle_without_ordinary_assembler(clock),
    }
}

#[cfg(any(target_os = "scriptos", test))]
fn idle_without_ordinary_assembler(clock: shared::kernel_abi::RawHandle) -> ! {
    loop {
        let deadline = request_deadline(clock).unwrap_or_else(|error| {
            fail_after_ready(
                PmBootstrapFailureStage::Deadline,
                kernel_call_failure_status(error),
            )
        });
        let sleep = TrapCall::sleep_until(deadline)
            .unwrap_or_else(|status| fail_after_ready(PmBootstrapFailureStage::IdleSleep, status));
        match unsafe { invoke(sleep) }.and_then(|result| result.expect_empty()) {
            Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded))
            | Err(KernelCallError::Kernel(KernelStatus::ClockEpochMismatch)) => {}
            Ok(()) => fail_after_ready(PmBootstrapFailureStage::IdleSleep, KernelStatus::Success),
            Err(error) => fail_after_ready(
                PmBootstrapFailureStage::IdleSleep,
                kernel_call_failure_status(error),
            ),
        }
    }
}

#[cfg(any(target_os = "scriptos", test))]
#[repr(align(16))]
struct ReceiveBytes([u8; ORDINARY_RECEIVE_STORAGE_BYTES]);

#[cfg(any(target_os = "scriptos", test))]
const ORDINARY_RECEIVE_STORAGE_BYTES: usize = if shared::completion_record::COMPLETION_RECORD_BYTES > RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES { shared::completion_record::COMPLETION_RECORD_BYTES } else { RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES };

#[cfg(any(target_os = "scriptos", test))]
use scriptos_system_services::pm_ordinary::{OrdinaryReclaimCache, OrdinaryReclaimClient,
    ORDINARY_RECLAIM_TARGET_CAPACITY};

#[cfg(any(target_os = "scriptos", test))]
static mut ORDINARY_START_RECEIVE: ReceiveBytes =
    ReceiveBytes([0; ORDINARY_RECEIVE_STORAGE_BYTES]);

#[cfg(any(target_os = "scriptos", test))]
fn ordinary_start_receive_va() -> u64 {
    unsafe { core::ptr::addr_of_mut!(ORDINARY_START_RECEIVE.0) as *mut u8 as u64 }
}

#[cfg(any(target_os = "scriptos", test))]
fn ordinary_start_received_bytes(length: usize) -> &'static [u8] {
    unsafe {
        core::slice::from_raw_parts(
            core::ptr::addr_of!(ORDINARY_START_RECEIVE.0) as *const u8,
            length,
        )
    }
}

#[cfg(any(target_os = "scriptos", test))]
fn ordinary_start_write_snapshot_input(bytes: &[u8]) {
    assert!(bytes.len() <= ORDINARY_RECEIVE_STORAGE_BYTES);
    unsafe {
        core::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            core::ptr::addr_of_mut!(ORDINARY_START_RECEIVE.0) as *mut u8,
            bytes.len(),
        );
    }
}

#[cfg(any(target_os = "scriptos", test))]
fn serve_ordinary_starts(
    clock: shared::kernel_abi::RawHandle,
    endpoint: shared::kernel_abi::RawHandle,
    approved_assembler_role: u64,
) -> ! {
    let mut endpoint_sequence = 0;
    let mut cache_storage = core::mem::MaybeUninit::uninit();
    let cache = OrdinaryReclaimCache::<ORDINARY_RECLAIM_TARGET_CAPACITY>::initialize(&mut cache_storage);
    let mut discovery = OrdinaryReclaimDiscovery::default();
    let mut reclaim = OrdinaryReclaimClient::default();
    'serve: loop {
        // An older unresolved Discover precedes a fresh reclaim sequence.
        let older_discovery = discovery.pending_call.is_some();
        if !older_discovery { progress_ordinary_reclaim_turn(&mut reclaim, cache, clock); }
        loop {
            match discovery.progress(
                &mut cache.targets,
                || {
                    request_deadline(clock).unwrap_or_else(|error| {
                        fail_after_ready(
                            PmBootstrapFailureStage::Deadline,
                            kernel_call_failure_status(error),
                        )
                    })
                },
                &mut |call| unsafe { invoke(call) },
            ) {
                Ok(()) => break,
                Err(KernelCallError::Kernel(KernelStatus::ProcessExiting)) => {
                    // The terminal-only router rejected this Discover. Earlier unknown grants
                    // remain in the original kernel table until PM D90; do not ACK/Close them.
                    fail_after_ready(
                        PmBootstrapFailureStage::PermitWait,
                        KernelStatus::ProcessExiting,
                    )
                }
                Err(_) => {
                    let _ = unsafe { invoke(TrapCall::yield_now()) };
                }
            }
        }
        if older_discovery { progress_ordinary_reclaim_turn(&mut reclaim, cache, clock); }
        if let Some((_, target)) = cache.next_dead_launcher_child() {
            let deadline = request_deadline(clock).unwrap_or_else(|error|
                fail_after_ready(PmBootstrapFailureStage::Deadline, kernel_call_failure_status(error)));
            let mut pending = OrdinaryStopPending::new(target, target.lifecycle_epoch(), None, deadline);
            loop {
                match pending.progress(cache, &mut |call| unsafe { invoke(call) }) {
                    Ok(true) if pending.status == KernelStatus::Success
                        || pending.status == KernelStatus::AlreadyCompleted => break,
                    Ok(true) if matches!(pending.status,
                        KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch) => continue 'serve,
                    Ok(true) => fail_after_ready(PmBootstrapFailureStage::PermitWait, pending.status),
                    Ok(false) | Err(_) => { let _ = unsafe { invoke(TrapCall::yield_now()) }; }
                }
            }
        }
        let deadline = request_deadline(clock).unwrap_or_else(|error| {
            fail_after_ready(
                PmBootstrapFailureStage::Deadline,
                kernel_call_failure_status(error),
            )
        });
        let receive = TrapCall::endpoint_receive(
            endpoint,
            ordinary_start_receive_va(),
            RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64,
            deadline,
        )
        .unwrap_or_else(|status| fail_after_ready(PmBootstrapFailureStage::PermitWait, status));
        let delivery = match unsafe { invoke(receive) }
            .and_then(runtime_native::trap::EndpointReceiveDelivery::from_call_success)
        {
            Ok(delivery) => delivery,
            Err(KernelCallError::Kernel(
                KernelStatus::WouldBlock
                | KernelStatus::HandleTableFull
                | KernelStatus::DeadlineExceeded
                | KernelStatus::ClockEpochMismatch,
            )) => {
                // Receive took no custody. Park on the original provider source so an
                // otherwise idle generation can run kernel reclaim. A request arriving
                // between Receive and Wait is observed by the same level/sequence pair.
                let deadline = poll_deadline_with(clock, &mut |call| unsafe { invoke(call) }).unwrap_or_else(|error| {
                    fail_after_ready(PmBootstrapFailureStage::Deadline, kernel_call_failure_status(error))
                });
                let wait = TrapCall::wait_endpoint_request(endpoint, endpoint_sequence, deadline)
                    .unwrap_or_else(|status| {
                        fail_after_ready(PmBootstrapFailureStage::PermitWait, status)
                    });
                match unsafe { invoke(wait) }
                    .and_then(runtime_native::trap::IpcWaitResult::from_endpoint_call_success)
                {
                    Ok(observation) => endpoint_sequence = observation.readiness_sequence(),
                    Err(KernelCallError::Kernel(
                        KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                    )) => {}
                    Err(error) => fail_after_ready(
                        PmBootstrapFailureStage::PermitWait,
                        kernel_call_failure_status(error),
                    ),
                }
                continue;
            }
            Err(error) => fail_after_ready(
                PmBootstrapFailureStage::PermitWait,
                kernel_call_failure_status(error),
            ),
        };
        let Some(reply) = delivery.reply() else {
            fail_after_ready(
                PmBootstrapFailureStage::PermitWait,
                KernelStatus::InvalidDescriptor,
            )
        };
        let bytes = ordinary_start_received_bytes(delivery.envelope_bytes());
        let envelope = match shared::kernel_abi::ReceivedInvocationEnvelope::decode(bytes) {
            Ok(envelope) => envelope,
            Err(_) => {
                let reject = TrapCall::reply_commit(
                    reply,
                    KernelStatus::Success as u32,
                    [StartOrdinaryStatus::InvalidRequest as u64, 0],
                    shared::kernel_abi::RawHandle::INVALID,
                    0,
                )
                .unwrap_or_else(|status| {
                    fail_after_ready(PmBootstrapFailureStage::PermitWait, status)
                });
                unsafe { invoke(reject) }
                    .and_then(|result| result.expect_empty())
                    .unwrap_or_else(|error| {
                        fail_after_ready(
                            PmBootstrapFailureStage::PermitWait,
                            kernel_call_failure_status(error),
                        )
                    });
                continue;
            }
        };
        if envelope.operation == shared::process_service::STOP_ORDINARY {
            let request = shared::process_service::StopOrdinaryRequest::from_envelope(
                &envelope, approved_assembler_role);
            let mut pending = match request {
                Ok(request) => match cache.bound_child_stop_target(
                    request.launcher_epoch(), request.child_lifecycle_epoch()) {
                    Ok(target) => OrdinaryStopPending::new(target, request.child_lifecycle_epoch(), Some(reply), envelope.deadline),
                    Err(status) => OrdinaryStopPending::reject(reply, status),
                },
                Err(_) => OrdinaryStopPending::reject(reply, KernelStatus::InvalidDescriptor),
            };
            loop {
                match pending.progress(cache, &mut |call| unsafe { invoke(call) }) {
                    Ok(true) => break,
                    Ok(false) | Err(_) => { let _ = unsafe { invoke(TrapCall::yield_now()) }; }
                }
            }
            continue;
        }
        if envelope.operation != shared::process_service::START_ORDINARY {
            let mut pending = OrdinaryCompletionPending::new(&envelope, approved_assembler_role, reply, cache);
            loop {
                match pending.progress(cache, &mut |call| unsafe { invoke(call) }) {
                    Ok(true) => break,
                    Ok(false) | Err(_) => { let _ = unsafe { invoke(TrapCall::yield_now()) }; }
                }
            }
            continue;
        }
        let request =
            match StartOrdinaryRequest::from_envelope(&envelope, approved_assembler_role)
            {
                Ok(request) => request,
                Err(error) => {
                    reject_ordinary_start(reply, &envelope, error);
                    continue;
                }
            };
        if request.launcher_epoch() != 0 {
            let Some(parent) = cache.live_started_target(request.launcher_epoch()) else {
                reject_ordinary_start(reply, &envelope, RequestError::WrongSequence);
                continue;
            };
            let deadline = ordinary_attempt_deadline_with(
                clock, request.plan().deadline(), PM_BOOT_REQUEST_WINDOW_TICKS,
                &mut |call| unsafe { invoke(call) },
            ).unwrap_or_else(|error|
                fail_after_ready(PmBootstrapFailureStage::PermitWait, kernel_call_failure_status(error)));
            let observed = unsafe { invoke(TrapCall::observe_process_reclaim(parent.process(), deadline)
                .unwrap_or_else(|status| fail_after_ready(PmBootstrapFailureStage::PermitWait, status))) }
                .and_then(runtime_native::trap::ProcessReclaimResult::from_observe_success)
                .unwrap_or_else(|error|
                    fail_after_ready(PmBootstrapFailureStage::PermitWait, kernel_call_failure_status(error)));
            if observed.observation().phase() != shared::kernel_abi::ProcessReclaimPhase::Live {
                reject_ordinary_start(reply, &envelope, RequestError::WrongSequence);
                continue;
            }
        }
        let mut pending = OrdinaryStartPending::new(request, reply);
        loop {
            if pending.pending_call.is_some() {
                let result = pending.progress(clock, &mut cache.targets, &mut |call| unsafe { invoke(call) });
                pending.publish_started_binding(cache).unwrap_or_else(|status|
                    fail_after_ready(PmBootstrapFailureStage::PermitWait, status));
                match result {
                    Ok(true) => break,
                    _ if pending.pending_call.is_some() => {
                        let _ = unsafe { invoke(TrapCall::yield_now()) };
                        continue;
                    }
                    _ => {}
                }
            }
            // This cursor owns ORDINARY_START_RECEIVE as the SnapshotControlBuffer output VA.
            // Do not run reclaim, Receive, Completion, or another cursor until its exact
            // Snapshot/Stage/Commit/Close/Reply transaction reaches a known boundary.
            let result = pending.progress(clock, &mut cache.targets, &mut |call| unsafe { invoke(call) });
            pending.publish_started_binding(cache).unwrap_or_else(|status|
                fail_after_ready(PmBootstrapFailureStage::PermitWait, status));
            match result {
                Ok(true) => break,
                Ok(false) | Err(_) => {
                    // Keep this exact permit and Reply until their current operation is known.
                    // No later Receive or rebuilt request may overtake an unknown outcome.
                    let _ = unsafe { invoke(TrapCall::yield_now()) }
                        .and_then(|result| result.expect_empty());
                }
            }
        }
    }
}

#[cfg(any(target_os = "scriptos", test))]
struct OrdinaryStopPending {
    target: Option<runtime_native::trap::StartTargetProcessResult>,
    epoch: u64,
    reply: Option<shared::kernel_abi::RawHandle>,
    deadline: AbsoluteDeadline,
    status: KernelStatus,
    exit: u64,
    pending: Option<TrapCall>,
    done: bool,
}

#[cfg(any(target_os = "scriptos", test))]
impl OrdinaryStopPending {
    fn new(target: runtime_native::trap::StartTargetProcessResult, epoch: u64,
        reply: Option<shared::kernel_abi::RawHandle>, deadline: AbsoluteDeadline) -> Self
    {
        Self { target: Some(target), epoch, reply, deadline,
            status: KernelStatus::Success, exit: 0, pending: None, done: false }
    }

    fn reject(reply: shared::kernel_abi::RawHandle, status: KernelStatus) -> Self {
        Self { target: None, epoch: 0, reply: Some(reply), deadline: AbsoluteDeadline::new(0, 0),
            status, exit: 0, pending: None, done: false }
    }

    fn progress(&mut self, cache: &mut OrdinaryReclaimCache<ORDINARY_RECLAIM_TARGET_CAPACITY>,
        execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>)
        -> Result<bool, KernelCallError>
    {
        if self.done { return Ok(true); }
        let call = match self.pending {
            Some(call) => call,
            None => {
                let call = if let Some(target) = self.target {
                    TrapCall::stop_process(target.process(), self.epoch, self.deadline)
                } else {
                    TrapCall::reply_commit(self.reply.ok_or(KernelCallError::NonCanonicalSuccess)?,
                        self.status as u32, [self.exit, if self.exit == 0 { 0 } else { self.epoch }],
                        shared::kernel_abi::RawHandle::INVALID, 0)
                }.map_err(KernelCallError::Kernel)?;
                self.pending = Some(call);
                call
            }
        };
        match execute(call) {
            Ok(success) if self.target.is_some() => {
                let stop = runtime_native::trap::ProcessStopResult::from_call_success(self.epoch, success)?;
                cache.mark_stop_issued(self.target.expect("selected original target"))
                    .map_err(KernelCallError::Kernel)?;
                self.exit = stop.exit();
                self.target = None;
                self.pending = None;
                if self.reply.is_none() { self.done = true; }
            }
            Ok(success) => {
                success.expect_empty()?;
                self.reply = None;
                self.pending = None;
                self.done = true;
            }
            Err(KernelCallError::Kernel(status)) if self.target.is_some() => {
                if status == KernelStatus::AlreadyCompleted {
                    cache.mark_stop_issued(self.target.expect("selected original target"))
                        .map_err(KernelCallError::Kernel)?;
                }
                self.target = None;
                self.pending = None;
                self.status = status;
                if self.reply.is_none() { self.done = true; }
            }
            Err(error) => return Err(error),
        }
        Ok(self.done)
    }
}

#[cfg(test)]
mod ordinary_stop_tests {
    use super::*;
    use core::mem::MaybeUninit;
    use shared::kernel_abi::{HandleType, RawHandle};

    #[test]
    fn stop_uses_original_child_coordinator_and_exact_reply() {
        let mut storage = MaybeUninit::uninit();
        let cache = OrdinaryReclaimCache::<ORDINARY_RECLAIM_TARGET_CAPACITY>::initialize(&mut storage);
        let parent = runtime_native::trap::StartTargetProcessResult::from_call_success(
            KernelCallSuccess { words: [RawHandle::new(40, 3, HandleType::Process).unwrap().raw(), 7, 0] })
            .unwrap();
        let child = runtime_native::trap::StartTargetProcessResult::from_call_success(
            KernelCallSuccess { words: [RawHandle::new(41, 3, HandleType::Process).unwrap().raw(), 8, 0] })
            .unwrap();
        cache.targets[0] = Some(parent);
        cache.bind_started(parent, 0).unwrap();
        cache.targets[1] = Some(child);
        cache.bind_started(child, 7).unwrap();
        let reply = RawHandle::new(42, 3, HandleType::Reply).unwrap();
        let deadline = AbsoluteDeadline::new(500, 9);
        let mut pending = OrdinaryStopPending::new(child, 8, Some(reply), deadline);
        let stop = TrapCall::stop_process(child.process(), 8, deadline).unwrap();
        assert_eq!(pending.progress(cache, &mut |call| {
            assert_eq!(call, stop);
            Ok(KernelCallSuccess { words: [0xD90, 8, 0] })
        }), Ok(false));
        assert_eq!(cache.next_dead_launcher_child(), None);
        let commit = TrapCall::reply_commit(reply, KernelStatus::Success as u32,
            [0xD90, 8], RawHandle::INVALID, 0).unwrap();
        assert_eq!(pending.progress(cache, &mut |call| {
            assert_eq!(call, commit);
            Ok(KernelCallSuccess { words: [0; 3] })
        }), Ok(true));
    }

    #[test]
    fn unknown_stop_keeps_same_call_and_reply() {
        let mut storage = MaybeUninit::uninit();
        let cache = OrdinaryReclaimCache::<ORDINARY_RECLAIM_TARGET_CAPACITY>::initialize(&mut storage);
        let child = runtime_native::trap::StartTargetProcessResult::from_call_success(
            KernelCallSuccess { words: [RawHandle::new(41, 3, HandleType::Process).unwrap().raw(), 8, 0] })
            .unwrap();
        let reply = RawHandle::new(42, 3, HandleType::Reply).unwrap();
        let deadline = AbsoluteDeadline::new(500, 9);
        let mut pending = OrdinaryStopPending::new(child, 8, Some(reply), deadline);
        let stop = TrapCall::stop_process(child.process(), 8, deadline).unwrap();
        let unknown = KernelCallError::UnknownKernelStatus(91);
        assert_eq!(pending.progress(cache, &mut |call| {
            assert_eq!(call, stop);
            Err(unknown)
        }), Err(unknown));
        assert_eq!(pending.pending, Some(stop));
        assert_eq!(pending.reply, Some(reply));
    }
}

#[cfg(any(target_os = "scriptos", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CompletionReplyPhase { CloseTarget, SnapshotData, SnapshotDescriptor, Reply, CloseDescriptor, Done }

#[cfg(any(target_os = "scriptos", test))]
struct OrdinaryCompletionPending {
    reply: shared::kernel_abi::RawHandle,
    deadline: AbsoluteDeadline,
    status: KernelStatus,
    inline: [u64; 2],
    bytes: usize,
    response: shared::kernel_abi::RawHandle,
    descriptor: shared::kernel_abi::RawHandle,
    consume: Option<scriptos_system_services::pm_ordinary::OrdinaryCompletionConsume>,
    phase: CompletionReplyPhase,
    pending: Option<TrapCall>,
    uncertain: Option<KernelCallError>,
}

#[cfg(any(target_os = "scriptos", test))]
impl OrdinaryCompletionPending {
    fn new(envelope: &shared::kernel_abi::ReceivedInvocationEnvelope, role: u64,
        reply: shared::kernel_abi::RawHandle,
        cache: &OrdinaryReclaimCache<ORDINARY_RECLAIM_TARGET_CAPACITY>) -> Self
    {
        use shared::process_service as pm;
        let mut pending = Self { reply, deadline: envelope.deadline, status: KernelStatus::Success,
            inline: [0; 2], bytes: 0, response: shared::kernel_abi::RawHandle::INVALID,
            descriptor: shared::kernel_abi::RawHandle::INVALID, consume: None,
            phase: CompletionReplyPhase::Reply, pending: None, uncertain: None };
        let result = match envelope.operation {
            pm::FETCH_COMPLETION => pm::FetchCompletionRequest::from_envelope(envelope, role)
                .map_err(|_| KernelStatus::InvalidDescriptor).and_then(|request| {
                    if let Some((_, entry, body)) = cache.oldest_completion(request.sequence())? {
                        let offset = request.offset() as usize;
                        pending.bytes = request.chunk_bytes() as usize;
                        ordinary_start_write_snapshot_input(&body[offset..offset + pending.bytes]);
                        pending.inline = [entry.sequence, shared::completion_record::completion_ack_word(
                            entry.outcome.ok_or(KernelStatus::WouldBlock)?)];
                        pending.phase = CompletionReplyPhase::SnapshotData;
                    }
                    Ok(())
                }),
            pm::CONFIRM_COMPLETION => pm::ConfirmCompletionRequest::from_envelope(envelope, role)
                .map_err(|_| KernelStatus::InvalidDescriptor).and_then(|request| {
                    let mut digest = [0; 32];
                    for (chunk, word) in digest.chunks_exact_mut(8).zip(request.digest_words()) {
                        chunk.copy_from_slice(&word.to_le_bytes());
                    }
                    let outcome = shared::completion_record::decode_completion_ack_word(request.outcome_word(), None)?;
                    let receipt = scriptos_system_services::pm_ordinary::CompletionConsumeReceipt {
                        sequence: request.sequence(), outcome, digest };
                    pending.consume = cache.prepare_consume(receipt)?;
                    pending.inline = [request.sequence(), request.outcome_word()];
                    if pending.consume.is_some() { pending.phase = CompletionReplyPhase::CloseTarget; }
                    Ok(())
                }),
            _ => Err(KernelStatus::InvalidDescriptor),
        };
        if let Err(status) = result {
            pending.status = status;
            pending.inline = [0; 2];
            pending.bytes = 0;
            pending.consume = None;
            pending.phase = CompletionReplyPhase::Reply;
        }
        pending
    }

    fn progress(&mut self, cache: &mut OrdinaryReclaimCache<ORDINARY_RECLAIM_TARGET_CAPACITY>,
        execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>)
        -> Result<bool, KernelCallError>
    {
        if let Some(error) = self.uncertain { return Err(error); }
        if self.phase == CompletionReplyPhase::Done { return Ok(true); }
        if self.phase == CompletionReplyPhase::CloseTarget {
            match self.consume.as_mut().ok_or(KernelCallError::NonCanonicalSuccess)?.progress(cache, execute) {
                Ok(_) => { self.phase = CompletionReplyPhase::Reply; return Ok(false); }
                Err(error) => { self.uncertain = Some(error); return Err(error); }
            }
        }
        let call = match self.pending {
            Some(call) => call,
            None => {
                let call = match self.phase {
                    CompletionReplyPhase::SnapshotData => TrapCall::snapshot_control_buffer(
                        shared::system_boot::pm_process_self_handle(),
                        ordinary_start_receive_va(), self.bytes as u64, self.deadline),
                    CompletionReplyPhase::SnapshotDescriptor => {
                        let bytes = shared::process_service::encode_completion_fetch_move_descriptor(self.response, self.deadline)
                            .ok_or(KernelCallError::NonCanonicalSuccess)?;
                        ordinary_start_write_snapshot_input(&bytes);
                        TrapCall::snapshot_control_buffer(shared::system_boot::pm_process_self_handle(),
                            ordinary_start_receive_va(), bytes.len() as u64, self.deadline)
                    },
                    CompletionReplyPhase::Reply => TrapCall::reply_commit(self.reply, self.status as u32,
                        self.inline, self.descriptor, u8::from(self.bytes != 0)),
                    CompletionReplyPhase::CloseDescriptor => TrapCall::close_control_buffer(self.descriptor),
                    _ => return Err(KernelCallError::NonCanonicalSuccess),
                }.map_err(KernelCallError::Kernel)?;
                self.pending = Some(call);
                call
            }
        };
        let result = execute(call).and_then(|success| {
            match self.phase {
                CompletionReplyPhase::SnapshotData => {
                    self.response = runtime_native::trap::ControlBufferSnapshot::from_call_success(success, self.bytes as u64)?.handle();
                    self.phase = CompletionReplyPhase::SnapshotDescriptor;
                },
                CompletionReplyPhase::SnapshotDescriptor => {
                    self.descriptor = runtime_native::trap::ControlBufferSnapshot::from_call_success(success,
                        shared::process_service::FETCH_COMPLETION_MOVE_DESCRIPTOR_BYTES as u64)?.handle();
                    self.phase = CompletionReplyPhase::Reply;
                },
                CompletionReplyPhase::Reply => {
                    success.expect_empty()?;
                    // Known Reply consumes Reply and moves the data buffer. Only the descriptor remains local.
                    self.reply = shared::kernel_abi::RawHandle::INVALID;
                    self.response = shared::kernel_abi::RawHandle::INVALID;
                    self.phase = if self.descriptor == shared::kernel_abi::RawHandle::INVALID {
                        CompletionReplyPhase::Done
                    } else { CompletionReplyPhase::CloseDescriptor };
                },
                CompletionReplyPhase::CloseDescriptor => { success.expect_empty()?; self.phase = CompletionReplyPhase::Done; },
                _ => return Err(KernelCallError::NonCanonicalSuccess),
            }
            Ok(())
        });
        if let Err(error) = result { self.uncertain = Some(error); return Err(error); }
        self.pending = None;
        Ok(self.phase == CompletionReplyPhase::Done)
    }
}

#[cfg(any(target_os = "scriptos", test))]
fn reject_ordinary_start(
    reply: shared::kernel_abi::RawHandle,
    envelope: &shared::kernel_abi::ReceivedInvocationEnvelope,
    error: RequestError,
) {
    if let Some(permit) = envelope.attachments.first().copied().filter(|handle| {
        handle
            .decode()
            .is_some_and(|parts| parts.kind == shared::kernel_abi::HandleType::StartPermit)
    }) {
        let close = TrapCall::close_start_permit(permit).unwrap_or_else(|status| {
            fail_after_ready(PmBootstrapFailureStage::PermitClose, status)
        });
        unsafe { invoke(close) }
            .and_then(|result| result.expect_empty())
            .unwrap_or_else(|error| {
                fail_after_ready(
                    PmBootstrapFailureStage::PermitClose,
                    kernel_call_failure_status(error),
                )
            });
    }
    if let Some(namespace) = envelope.attachments.get(1).copied().filter(|handle| {
        handle
            .decode()
            .is_some_and(|parts| parts.kind == shared::kernel_abi::HandleType::Namespace)
    }) {
        let close = TrapCall::close_namespace(namespace).unwrap_or_else(|status| {
            fail_after_ready(PmBootstrapFailureStage::PermitClose, status)
        });
        unsafe { invoke(close) }
            .and_then(|result| result.expect_empty())
            .unwrap_or_else(|error| {
                fail_after_ready(
                    PmBootstrapFailureStage::PermitClose,
                    kernel_call_failure_status(error),
                )
            });
    }
    let status = if error == RequestError::UnapprovedCallerClass {
        StartOrdinaryStatus::NotAuthorized
    } else {
        StartOrdinaryStatus::InvalidRequest
    };
    let reply_call = TrapCall::reply_commit(
        reply,
        KernelStatus::Success as u32,
        [status as u64, 0],
        shared::kernel_abi::RawHandle::INVALID,
        0,
    )
    .unwrap_or_else(|status| fail_after_ready(PmBootstrapFailureStage::PermitWait, status));
    match unsafe { invoke(reply_call) }.and_then(|result| result.expect_empty()) {
        Ok(()) | Err(KernelCallError::Kernel(KernelStatus::AlreadyCompleted)) => {}
        Err(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
        )) => {
            // A known pre-consumption expiry cannot become a usable Reply again. Release the
            // original observation before this provider receives another request.
            let close = TrapCall::close_reply(reply).unwrap_or_else(|status| {
                fail_after_ready(PmBootstrapFailureStage::PermitWait, status)
            });
            match unsafe { invoke(close) }.and_then(|result| result.expect_empty()) {
                Ok(()) | Err(KernelCallError::Kernel(KernelStatus::StaleHandle)) => {}
                Err(error) => fail_after_ready(
                    PmBootstrapFailureStage::PermitWait,
                    kernel_call_failure_status(error),
                ),
            }
        }
        Err(error) => fail_after_ready(
            PmBootstrapFailureStage::PermitWait,
            kernel_call_failure_status(error),
        ),
    }
}

#[cfg(any(target_os = "scriptos", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OrdinaryStartPhase {
    Wait { expected_sequence: u64 },
    Acquire { terminal: bool },
    SnapshotStageSelf,
    StageSelf,
    CloseStageSelfDescriptor { staged: bool },
    SnapshotStageNamespace,
    StageNamespace,
    CloseStageNamespaceDescriptor { staged: bool },
    Commit { target_retained: bool },
    Close(StartOrdinaryStatus),
    CloseNamespace(StartOrdinaryStatus),
    Reply(StartOrdinaryStatus),
    CloseExpiredReply,
}

/// One client cursor/exact call, without duplicating the kernel's owner or scan state.
#[cfg(any(target_os = "scriptos", test))]
#[derive(Default)]
struct OrdinaryReclaimDiscovery {
    cursor: u32,
    pending_call: Option<TrapCall>,
}

#[cfg(any(target_os = "scriptos", test))]
impl OrdinaryReclaimDiscovery {
    /// Resolve at most one physical slot at a request boundary. An unresolved call always
    /// precedes capacity/deadline preparation; the caller may only Yield or request own exit
    /// after the explicit canonical terminal refusal.
    fn progress(
        &mut self,
        targets: &mut [Option<runtime_native::trap::StartTargetProcessResult>],
        deadline: impl FnOnce() -> AbsoluteDeadline,
        execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    ) -> Result<(), KernelCallError> {
        let call = match self.pending_call {
            Some(call) => call,
            None => {
                if targets.iter().all(Option::is_some) {
                    return Ok(());
                }
                let call = TrapCall::pm_discover_reclaim_target(self.cursor, deadline())
                    .map_err(KernelCallError::Kernel)?;
                self.pending_call = Some(call);
                call
            }
        };
        let result = match execute(call).and_then(|success| {
            runtime_native::trap::PmReclaimDiscoveryResult::from_call_success(self.cursor, success)
        }) {
            Ok(result) => result,
            Err(
                error @ KernelCallError::Kernel(
                    KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                ),
            ) => {
                self.pending_call = None;
                return Err(error);
            }
            Err(error) => return Err(error),
        };
        match result.target() {
            Ok(Some(target)) => retain_ordinary_reclaim_target(targets, target)?,
            Ok(None) | Err(KernelStatus::HandleTableFull) => {}
            Err(_) => return Err(KernelCallError::NonCanonicalSuccess),
        }
        // Saving the canonical target is complete before either cursor or pending call moves.
        self.cursor = result.next_cursor().unwrap_or(0);
        self.pending_call = None;
        Ok(())
    }
}

#[cfg(any(target_os = "scriptos", test))]
fn retain_ordinary_reclaim_target(
    targets: &mut [Option<runtime_native::trap::StartTargetProcessResult>],
    target: runtime_native::trap::StartTargetProcessResult,
) -> Result<(), KernelCallError> {
    if targets
        .iter()
        .flatten()
        .any(|saved| saved.process() == target.process() && *saved != target)
    {
        return Err(KernelCallError::NonCanonicalSuccess);
    }
    if !targets.contains(&Some(target)) {
        let slot = targets
            .iter_mut()
            .find(|slot| slot.is_none())
            .ok_or(KernelCallError::NonCanonicalSuccess)?;
        *slot = Some(target);
    }
    Ok(())
}

/// Resolve an unknown exact reclaim call before any other service operation. Canonical
/// attempt refusals allow a later turn to refresh only that selected request's deadline.
#[cfg(any(target_os = "scriptos", test))]
fn progress_ordinary_reclaim_turn(
    client: &mut OrdinaryReclaimClient,
    cache: &mut OrdinaryReclaimCache<ORDINARY_RECLAIM_TARGET_CAPACITY>,
    clock: shared::kernel_abi::RawHandle,
) {
    loop {
        // Single-threaded PM: an unknown Read owns this physical window until decoded.
        // No Receive or other business call occurs while this loop retains an exact request.
        let output = unsafe { &mut *core::ptr::addr_of_mut!(ORDINARY_START_RECEIVE.0)
            .cast::<[u8; shared::completion_record::COMPLETION_RECORD_BYTES]>() };
        match client.progress(&cache.targets, &mut cache.journal, ordinary_start_receive_va(), output,
            || request_deadline(clock), &mut |call, _| unsafe { invoke(call) }) {
            Ok(()) => return,
            Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch))
                if !client.holds_read_window() => return,
            // A canonical attempt expiry refreshes this Read, but does not release its
            // stable output window to Receive or another business operation.

            Err(KernelCallError::Kernel(KernelStatus::ProcessExiting)) => {
                // This explicit terminal-only refusal permits PM's own exit even after
                // an earlier unknown request. It grants no target ACK/Close/absence fact.
                fail_after_ready(PmBootstrapFailureStage::PermitWait, KernelStatus::ProcessExiting)
            }
            Err(_) if client.custody_full() => {
                fail_after_ready(PmBootstrapFailureStage::PermitWait, KernelStatus::ResourceExhausted)
            }
            Err(_) => { let _ = unsafe { invoke(TrapCall::yield_now()) }; }
        }
    }
}

/// Retains the exact received pair and phase until a syscall's outcome is decoded. On any
/// uncertain result the caller retries this object; it never receives or reconstructs a request.
#[cfg(any(target_os = "scriptos", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OrdinaryStartPending {
    permit: shared::kernel_abi::RawHandle,
    namespace: shared::kernel_abi::RawHandle,
    extras: [shared::kernel_abi::RawHandle; shared::namespace::MAX_INITIAL_EXTRAS],
    close_initial_index: usize,
    plan: shared::namespace::CoreInitialPlan,
    reply: shared::kernel_abi::RawHandle,
    phase: OrdinaryStartPhase,
    pending_call: Option<TrapCall>,
    coordinator: Option<runtime_native::trap::StartTargetProcessResult>,
    stage_descriptor: Option<shared::kernel_abi::RawHandle>,
    namespace_in_source: bool,
    launcher_epoch: u64,
    committed_status: Option<StartOrdinaryStatus>,
    binding_published: bool,
}

#[cfg(any(target_os = "scriptos", test))]
impl OrdinaryStartPending {
    fn new(
        request: StartOrdinaryRequest,
        reply: shared::kernel_abi::RawHandle,
    ) -> Self {
        let mut pending = Self::from_tuple(request.permit(), request.namespace(), request.plan(), reply);
        pending.extras[..request.extras().len()].copy_from_slice(request.extras());
        pending.launcher_epoch = request.launcher_epoch();
        pending
    }

    fn from_tuple(
        permit: shared::kernel_abi::RawHandle,
        namespace: shared::kernel_abi::RawHandle,
        plan: shared::namespace::CoreInitialPlan,
        reply: shared::kernel_abi::RawHandle,
    ) -> Self {
        Self {
            permit,
            namespace,
            extras: [shared::kernel_abi::RawHandle::INVALID; shared::namespace::MAX_INITIAL_EXTRAS],
            close_initial_index: 0,
            plan,
            reply,
            phase: OrdinaryStartPhase::Wait {
                expected_sequence: 0,
            },
            pending_call: None,
            coordinator: None,
            stage_descriptor: None,
            namespace_in_source: true,
            launcher_epoch: 0,
            committed_status: None,
            binding_published: false,
        }
    }

    fn publish_started_binding<const N: usize>(
        &mut self,
        cache: &mut OrdinaryReclaimCache<N>,
    ) -> Result<(), KernelStatus> {
        if self.committed_status != Some(StartOrdinaryStatus::Started)
            || self.binding_published
        {
            return Ok(());
        }
        let target = self.coordinator.ok_or(KernelStatus::WrongState)?;
        cache.bind_started(target, self.launcher_epoch)?;
        self.binding_published = true;
        Ok(())
    }

    fn progress(
        &mut self,
        clock: shared::kernel_abi::RawHandle,
        targets: &mut [Option<runtime_native::trap::StartTargetProcessResult>],
        execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    ) -> Result<bool, KernelCallError> {
        if let Some(call) = self.pending_call {
            return self.execute_pending_phase(call, targets, execute);
        }
        match self.phase {
            OrdinaryStartPhase::Wait { expected_sequence } => {
                let deadline = match ordinary_attempt_deadline_with(
                    clock,
                    self.plan.deadline(),
                    ORDINARY_RECLAIM_POLL_TICKS,
                    execute,
                ) {
                    Ok(deadline) => deadline,
                    Err(error) if start_commit_failure_is_no_effect(error) => {
                        self.phase = OrdinaryStartPhase::Close(StartOrdinaryStatus::TargetFailed);
                        return Ok(false);
                    }
                    Err(error) => return Err(error),
                };
                let call = TrapCall::wait_start_permit(
                    self.permit,
                    START_PERMIT_READY_COMMIT_ELIGIBLE | START_PERMIT_READY_TERMINAL,
                    expected_sequence,
                    deadline,
                )
                .map_err(KernelCallError::Kernel)?;
                let observation = match execute(call).and_then(|result| {
                    runtime_native::trap::StartPermitWaitResult::from_call_success(result)
                }) {
                    Ok(observation) => observation,
                    Err(error) => {
                        if !matches!(
                            error,
                            KernelCallError::Kernel(
                                KernelStatus::WouldBlock
                                    | KernelStatus::DeadlineExceeded
                                    | KernelStatus::ClockEpochMismatch
                            )
                        ) {
                            self.pending_call = Some(call);
                        } else if matches!(error, KernelCallError::Kernel(KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch)) {
                            self.phase = OrdinaryStartPhase::Close(StartOrdinaryStatus::TargetFailed);
                        }
                        return Err(error);
                    }
                };
                // A terminal readiness bit does not identify the winning operation. Resolve it
                // through this permit's typed Commit result before replying or closing custody.
                if observation.terminal() || observation.commit_eligible() {
                    self.phase = OrdinaryStartPhase::Acquire {
                        terminal: observation.terminal(),
                    };
                } else {
                    self.phase = OrdinaryStartPhase::Wait {
                        expected_sequence: observation.readiness_sequence(),
                    };
                }
            }
            OrdinaryStartPhase::Acquire { terminal } => {
                // Unknown retries enter above before inspecting capacity. A terminal permit may
                // still replay an already retained witness even when this local cache is full.
                if !terminal && targets.iter().all(Option::is_some) {
                    return Err(KernelCallError::Kernel(KernelStatus::HandleTableFull));
                }
                let deadline = match ordinary_attempt_deadline_with(
                    clock,
                    self.plan.deadline(),
                    PM_BOOT_REQUEST_WINDOW_TICKS,
                    execute,
                ) {
                    Ok(deadline) => deadline,
                    Err(error) if start_commit_failure_is_no_effect(error) => {
                        self.phase = OrdinaryStartPhase::Close(StartOrdinaryStatus::TargetFailed);
                        return Ok(false);
                    }
                    Err(error) => return Err(error),
                };
                let call = TrapCall::acquire_start_target_process(self.permit, deadline)
                    .map_err(KernelCallError::Kernel)?;
                self.pending_call = Some(call);
                return self.execute_pending_phase(call, targets, execute);
            }
            OrdinaryStartPhase::SnapshotStageSelf => {
                let _coordinator = self.coordinator.ok_or(KernelCallError::NonCanonicalSuccess)?;
                let bytes = shared::namespace::encode_stage_process_self_descriptor(self.plan);
                ordinary_start_write_snapshot_input(&bytes);
                let call = TrapCall::snapshot_control_buffer(
                    shared::system_boot::pm_process_self_handle(),
                    ordinary_start_receive_va(),
                    shared::namespace::PROCESS_SELF_STAGE_DESCRIPTOR_BYTES as u64,
                    self.plan.deadline(),
                )
                .map_err(KernelCallError::Kernel)?;
                self.pending_call = Some(call);
                return self.execute_pending_phase(call, targets, execute);
            }
            OrdinaryStartPhase::StageSelf => {
                let descriptor = self.stage_descriptor.ok_or(KernelCallError::NonCanonicalSuccess)?;
                let call = TrapCall::start_stage_process_self(
                    self.permit,
                    descriptor,
                    self.plan.deadline(),
                )
                .map_err(KernelCallError::Kernel)?;
                self.pending_call = Some(call);
                return self.execute_pending_phase(call, targets, execute);
            }
            OrdinaryStartPhase::CloseStageSelfDescriptor { staged } => {
                let descriptor = self.stage_descriptor.ok_or(KernelCallError::NonCanonicalSuccess)?;
                let call = TrapCall::close_control_buffer(descriptor).map_err(KernelCallError::Kernel)?;
                self.pending_call = Some(call);
                if let Err(error) = execute(call).and_then(|result| result.expect_empty()) {
                    return Err(error);
                }
                self.pending_call = None;
                self.stage_descriptor = None;
                self.phase = if staged {
                    OrdinaryStartPhase::SnapshotStageNamespace
                } else {
                    OrdinaryStartPhase::Close(StartOrdinaryStatus::TargetFailed)
                };
            }
            OrdinaryStartPhase::SnapshotStageNamespace => {
                let (bytes, length) = shared::namespace::encode_stage_initial_move_descriptor(
                    self.namespace, &self.extras[..self.plan.moved_extra_count()], self.plan,
                ).ok_or(KernelCallError::NonCanonicalSuccess)?;
                ordinary_start_write_snapshot_input(&bytes[..length]);
                let call = TrapCall::snapshot_control_buffer(
                    shared::system_boot::pm_process_self_handle(),
                    ordinary_start_receive_va(),
                    length as u64,
                    self.plan.deadline(),
                )
                .map_err(KernelCallError::Kernel)?;
                self.pending_call = Some(call);
                return self.execute_pending_phase(call, targets, execute);
            }
            OrdinaryStartPhase::StageNamespace => {
                let descriptor = self.stage_descriptor.ok_or(KernelCallError::NonCanonicalSuccess)?;
                let call = TrapCall::start_stage_handles(
                    self.permit,
                    descriptor,
                    (1 + self.plan.moved_extra_count()) as u8,
                    self.plan.deadline(),
                )
                .map_err(KernelCallError::Kernel)?;
                self.pending_call = Some(call);
                return self.execute_pending_phase(call, targets, execute);
            }
            OrdinaryStartPhase::CloseStageNamespaceDescriptor { staged } => {
                let descriptor = self.stage_descriptor.ok_or(KernelCallError::NonCanonicalSuccess)?;
                let call = TrapCall::close_control_buffer(descriptor).map_err(KernelCallError::Kernel)?;
                self.pending_call = Some(call);
                if let Err(error) = execute(call).and_then(|result| result.expect_empty()) {
                    return Err(error);
                }
                self.pending_call = None;
                self.stage_descriptor = None;
                if staged {
                    self.phase = OrdinaryStartPhase::Commit { target_retained: true };
                } else {
                    self.phase = OrdinaryStartPhase::Close(StartOrdinaryStatus::TargetFailed);
                }
            }
            OrdinaryStartPhase::Commit { target_retained } => {
                let deadline = ordinary_attempt_deadline_with(
                    clock,
                    self.plan.deadline(),
                    PM_BOOT_REQUEST_WINDOW_TICKS,
                    execute,
                )?;
                let call = TrapCall::start_commit(self.permit, deadline)
                    .map_err(KernelCallError::Kernel)?;
                let result = match execute(call)
                    .and_then(runtime_native::trap::StartCommitResult::from_call_success)
                {
                    Ok(result) => result,
                    Err(error) => {
                        if !start_commit_failure_is_no_effect(error) {
                            self.pending_call = Some(call);
                        }
                        return Err(error);
                    }
                };
                let status = match ordinary_start_commit_status(
                    result,
                    target_retained && !self.namespace_in_source,
                    self.coordinator,
                ) {
                    Ok(status) => status,
                    Err(error) => {
                        self.pending_call = Some(call);
                        return Err(error);
                    }
                };
                self.committed_status = Some(status);
                self.phase = OrdinaryStartPhase::Close(status);
            }
            OrdinaryStartPhase::Close(status) => {
                let call =
                    TrapCall::close_start_permit(self.permit).map_err(KernelCallError::Kernel)?;
                if let Err(error) = execute(call).and_then(|result| result.expect_empty()) {
                    self.pending_call = Some(call);
                    return Err(error);
                }
                if status != StartOrdinaryStatus::Started {
                    // A known non-started Commit/Abort restores the exact Namespace Move to
                    // this source table; after a successful start it remains in the child.
                    self.namespace_in_source = true;
                } else if self.namespace_in_source {
                    return Err(KernelCallError::NonCanonicalSuccess);
                }
                self.phase = if self.namespace_in_source {
                    OrdinaryStartPhase::CloseNamespace(status)
                } else {
                    OrdinaryStartPhase::Reply(status)
                };
            }
            OrdinaryStartPhase::CloseNamespace(status) => {
                let raw = if self.close_initial_index == 0 { self.namespace }
                    else { self.extras[self.close_initial_index - 1] };
                let call = TrapCall::close_initial_handle(raw).map_err(KernelCallError::Kernel)?;
                if let Err(error) = execute(call).and_then(|result| result.expect_empty()) {
                    self.pending_call = Some(call);
                    return Err(error);
                }
                self.close_initial_index += 1;
                if self.close_initial_index > self.plan.moved_extra_count() {
                    self.namespace_in_source = false;
                    self.phase = OrdinaryStartPhase::Reply(status);
                }
            }
            OrdinaryStartPhase::Reply(status) => {
                let epoch = ordinary_start_reply_epoch(status, self.coordinator)?;
                let call = TrapCall::reply_commit(
                    self.reply,
                    KernelStatus::Success as u32,
                    [status as u64, epoch],
                    shared::kernel_abi::RawHandle::INVALID,
                    0,
                )
                .map_err(KernelCallError::Kernel)?;
                match execute(call).and_then(|result| result.expect_empty()) {
                    // The original authenticated Reply attempt consumes this one-shot
                    // observation even when caller Cancel already won the Invocation.
                    Ok(()) | Err(KernelCallError::Kernel(KernelStatus::AlreadyCompleted)) => {
                        self.pending_call = None;
                        return Ok(true);
                    }
                    Err(KernelCallError::Kernel(
                        KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                    )) => {
                        // Native20 reports these only before Reply consumption. Its use
                        // grant cannot be refreshed: release this original observation.
                        self.pending_call = None;
                        self.phase = OrdinaryStartPhase::CloseExpiredReply;
                    }
                    Err(error) => {
                        self.pending_call = Some(call);
                        return Err(error);
                    }
                }
            }
            OrdinaryStartPhase::CloseExpiredReply => {
                let call = TrapCall::close_reply(self.reply).map_err(KernelCallError::Kernel)?;
                match execute(call).and_then(|result| result.expect_empty()) {
                    // The canonical expired Reply has already been observed. A stale exact
                    // Close means that this original handle is absent, including on the
                    // first attempt; an unknown result still retains the same Close for retry.
                    Ok(()) | Err(KernelCallError::Kernel(KernelStatus::StaleHandle)) => {}
                    Err(error) => {
                        self.pending_call = Some(call);
                        return Err(error);
                    }
                }
                self.pending_call = None;
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn execute_pending_phase(
        &mut self,
        call: TrapCall,
        targets: &mut [Option<runtime_native::trap::StartTargetProcessResult>],
        execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    ) -> Result<bool, KernelCallError> {
        match self.phase {
            OrdinaryStartPhase::Wait { expected_sequence } => {
                let observation = match execute(call).and_then(|result| {
                    runtime_native::trap::StartPermitWaitResult::from_call_success(result)
                }) {
                    Ok(observation) => observation,
                    Err(error) => {
                        if matches!(
                            error,
                            KernelCallError::Kernel(
                                KernelStatus::WouldBlock
                                    | KernelStatus::DeadlineExceeded
                                    | KernelStatus::ClockEpochMismatch
                            )
                        ) {
                            self.pending_call = None;
                        }
                        return Err(error);
                    }
                };
                self.pending_call = None;
                // Terminal covers Commit, Abort, and unhealthy outcomes. Only the typed result
                // for this same permit can establish the winner.
                if observation.terminal() || observation.commit_eligible() {
                    self.phase = OrdinaryStartPhase::Acquire {
                        terminal: observation.terminal(),
                    };
                } else {
                    self.phase = OrdinaryStartPhase::Wait {
                        expected_sequence: observation.readiness_sequence().max(expected_sequence),
                    };
                }
            }
            OrdinaryStartPhase::Acquire { terminal } => {
                match execute(call)
                    .and_then(runtime_native::trap::StartTargetProcessResult::from_call_success)
                {
                    Ok(target) => {
                        retain_ordinary_reclaim_target(targets, target)?;
                        self.pending_call = None;
                        self.coordinator = Some(target);
                        self.phase = if terminal {
                            OrdinaryStartPhase::Commit { target_retained: true }
                        } else {
                            OrdinaryStartPhase::SnapshotStageSelf
                        };
                    }
                    Err(
                        error @ KernelCallError::Kernel(
                            KernelStatus::DeadlineExceeded
                            | KernelStatus::ClockEpochMismatch
                            | KernelStatus::HandleTableFull,
                        ),
                    ) => {
                        self.pending_call = None;
                        return Err(error);
                    }
                    Err(KernelCallError::Kernel(
                        KernelStatus::OperationDenied | KernelStatus::ProcessExiting,
                    )) if terminal => {
                        // Only the earlier terminal observation permits resolving this missing
                        // witness through Commit. A generic Acquire rejection cannot start a child.
                        self.pending_call = None;
                        self.phase = OrdinaryStartPhase::Commit {
                            target_retained: false,
                        };
                    }
                    Err(error) => return Err(error),
                }
            }
            OrdinaryStartPhase::SnapshotStageSelf => {
                match execute(call).and_then(|success| runtime_native::trap::ControlBufferSnapshot::from_call_success(
                    success,
                    shared::namespace::PROCESS_SELF_STAGE_DESCRIPTOR_BYTES as u64,
                )) {
                    Ok(snapshot) => {
                        self.pending_call = None;
                        self.stage_descriptor = Some(snapshot.handle());
                        self.phase = OrdinaryStartPhase::StageSelf;
                    }
                    Err(error) => {
                        if matches!(error, KernelCallError::Kernel(_)) {
                            self.pending_call = None;
                            self.phase = OrdinaryStartPhase::Close(StartOrdinaryStatus::TargetFailed);
                        }
                        return Err(error);
                    }
                }
            }
            OrdinaryStartPhase::StageSelf => {
                match execute(call) {
                    Ok(result) if result.words == [1 + u64::from(self.plan.kernel_clock().is_some()), 0, 0] => {
                        self.pending_call = None;
                        self.phase = OrdinaryStartPhase::CloseStageSelfDescriptor { staged: true };
                    }
                    Ok(_) => return Err(KernelCallError::NonCanonicalSuccess),
                    Err(error) if matches!(error, KernelCallError::Kernel(_)) => {
                        self.pending_call = None;
                        self.phase = OrdinaryStartPhase::CloseStageSelfDescriptor { staged: false };
                        return Err(error);
                    }
                    Err(error) => return Err(error),
                }
            }
            OrdinaryStartPhase::CloseStageSelfDescriptor { staged } => {
                match execute(call).and_then(|result| result.expect_empty()) {
                    Ok(()) | Err(KernelCallError::Kernel(KernelStatus::StaleHandle)) => {
                        self.pending_call = None;
                        self.stage_descriptor = None;
                        self.phase = if staged {
                            OrdinaryStartPhase::SnapshotStageNamespace
                        } else {
                            OrdinaryStartPhase::Close(StartOrdinaryStatus::TargetFailed)
                        };
                    }
                    Err(error) => return Err(error),
                }
            }
            OrdinaryStartPhase::SnapshotStageNamespace => {
                match execute(call).and_then(|success| runtime_native::trap::ControlBufferSnapshot::from_call_success(
                    success,
                    (32 + (1 + self.plan.moved_extra_count()) * 48) as u64,
                )) {
                    Ok(snapshot) => {
                        self.pending_call = None;
                        self.stage_descriptor = Some(snapshot.handle());
                        self.phase = OrdinaryStartPhase::StageNamespace;
                    }
                    Err(error) => {
                        if matches!(error, KernelCallError::Kernel(_)) {
                            self.pending_call = None;
                            self.phase = OrdinaryStartPhase::Close(StartOrdinaryStatus::TargetFailed);
                        }
                        return Err(error);
                    }
                }
            }
            OrdinaryStartPhase::StageNamespace => {
                match execute(call) {
                    Ok(result) if result.words == [self.plan.initial_handle_count() as u64, 0, 0] => {
                        self.pending_call = None;
                        self.namespace_in_source = false;
                        self.phase = OrdinaryStartPhase::CloseStageNamespaceDescriptor { staged: true };
                    }
                    Ok(_) => return Err(KernelCallError::NonCanonicalSuccess),
                    Err(error) if matches!(error, KernelCallError::Kernel(_)) => {
                        self.pending_call = None;
                        self.phase = OrdinaryStartPhase::CloseStageNamespaceDescriptor { staged: false };
                        return Err(error);
                    }
                    Err(error) => return Err(error),
                }
            }
            OrdinaryStartPhase::CloseStageNamespaceDescriptor { staged } => {
                match execute(call).and_then(|result| result.expect_empty()) {
                    Ok(()) | Err(KernelCallError::Kernel(KernelStatus::StaleHandle)) => {
                        self.pending_call = None;
                        self.stage_descriptor = None;
                        if staged {
                            self.phase = OrdinaryStartPhase::Commit { target_retained: true };
                        } else {
                            self.phase = OrdinaryStartPhase::Close(StartOrdinaryStatus::TargetFailed);
                        }
                    }
                    Err(error) => return Err(error),
                }
            }
            OrdinaryStartPhase::Commit { target_retained } => {
                let result = match execute(call)
                    .and_then(runtime_native::trap::StartCommitResult::from_call_success)
                {
                    Ok(result) => result,
                    Err(error) => {
                        if start_commit_failure_is_no_effect(error) {
                            self.pending_call = None;
                        }
                        return Err(error);
                    }
                };
                let status = ordinary_start_commit_status(
                    result,
                    target_retained && !self.namespace_in_source,
                    self.coordinator,
                )?;
                self.pending_call = None;
                self.committed_status = Some(status);
                self.phase = OrdinaryStartPhase::Close(status);
            }
            OrdinaryStartPhase::Close(status) => {
                match execute(call).and_then(|result| result.expect_empty()) {
                    // The typed target outcome is already fixed. An exact Close retry
                    // may observe its original raw generation was removed; retain the
                    // same outcome and release only this local observation obligation.
                    Ok(()) | Err(KernelCallError::Kernel(KernelStatus::StaleHandle)) => {}
                    Err(error) => return Err(error),
                }
                self.pending_call = None;
                if status != StartOrdinaryStatus::Started {
                    self.namespace_in_source = true;
                } else if self.namespace_in_source {
                    return Err(KernelCallError::NonCanonicalSuccess);
                }
                self.phase = if self.namespace_in_source {
                    OrdinaryStartPhase::CloseNamespace(status)
                } else {
                    OrdinaryStartPhase::Reply(status)
                };
            }
            OrdinaryStartPhase::CloseNamespace(status) => {
                match execute(call).and_then(|result| result.expect_empty()) {
                    Ok(()) => {
                        self.pending_call = None;
                        self.close_initial_index += 1;
                        if self.close_initial_index > self.plan.moved_extra_count() {
                            self.namespace_in_source = false;
                            self.phase = OrdinaryStartPhase::Reply(status);
                        }
                    }
                    Err(error) => return Err(error),
                }
            }
            OrdinaryStartPhase::Reply(_) => {
                match execute(call).and_then(|result| result.expect_empty()) {
                    Ok(()) | Err(KernelCallError::Kernel(KernelStatus::AlreadyCompleted)) => {
                        self.pending_call = None;
                        return Ok(true);
                    }
                    Err(KernelCallError::Kernel(
                        KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                    )) => {
                        self.pending_call = None;
                        self.phase = OrdinaryStartPhase::CloseExpiredReply;
                    }
                    Err(error) => return Err(error),
                }
            }
            OrdinaryStartPhase::CloseExpiredReply => {
                match execute(call).and_then(|result| result.expect_empty()) {
                    // Only this mechanical release phase can resolve an uncertain
                    // Close from the exact original raw observation's absence.
                    Ok(()) | Err(KernelCallError::Kernel(KernelStatus::StaleHandle)) => {
                        self.pending_call = None;
                        return Ok(true);
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(false)
    }
}

#[cfg(any(target_os = "scriptos", test))]
fn ordinary_start_commit_status(
    result: runtime_native::trap::StartCommitResult,
    target_retained: bool,
    coordinator: Option<runtime_native::trap::StartTargetProcessResult>,
) -> Result<StartOrdinaryStatus, KernelCallError> {
    match result {
        runtime_native::trap::StartCommitResult::Started { lifecycle_epoch, .. }
            if target_retained
                && coordinator.is_some_and(|target| target.lifecycle_epoch() == lifecycle_epoch) => {
            Ok(StartOrdinaryStatus::Started)
        }
        runtime_native::trap::StartCommitResult::TargetFailed { .. } => {
            Ok(StartOrdinaryStatus::TargetFailed)
        }
        // The target may already be Live; keep the exact unresolved call and both observations.
        // No Reply/Close or later request may turn a missing capability into a claimed success.
        _ => Err(KernelCallError::NonCanonicalSuccess),
    }
}

#[cfg(any(target_os = "scriptos", test))]
fn ordinary_start_reply_epoch(
    status: StartOrdinaryStatus,
    coordinator: Option<runtime_native::trap::StartTargetProcessResult>,
) -> Result<u64, KernelCallError> {
    if status == StartOrdinaryStatus::Started {
        coordinator.map(runtime_native::trap::StartTargetProcessResult::lifecycle_epoch)
            .ok_or(KernelCallError::NonCanonicalSuccess)
    } else {
        Ok(0)
    }
}

/// These statuses guarantee only that this syscall attempt had no effect. If it followed an
/// uncertain attempt, the same permit remains the authority for resolving the earlier winner.
/// Refreshing the syscall deadline never changes the LA or grant deadline.
#[cfg(any(target_os = "scriptos", test))]
const fn start_commit_failure_is_no_effect(error: KernelCallError) -> bool {
    matches!(
        error,
        KernelCallError::Kernel(KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch)
    )
}

// BootMonotonic ticks are an opaque local polling budget, with no Hz/ms claim.
#[cfg(any(target_os = "scriptos", test))]
const ORDINARY_RECLAIM_POLL_TICKS: u64 = 1_000_000;

#[cfg(any(target_os = "scriptos", test))]
fn poll_deadline_with(
    clock: shared::kernel_abi::RawHandle,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<AbsoluteDeadline, KernelCallError> {
    let call = TrapCall::clock_now(clock).map_err(KernelCallError::Kernel)?;
    execute(call).and_then(BootMonotonicInstant::from_call_success)?
        .checked_add_ticks(ORDINARY_RECLAIM_POLL_TICKS)
        .ok_or(KernelCallError::Kernel(KernelStatus::DeadlineExceeded))
}

#[cfg(any(target_os = "scriptos", test))]
fn request_deadline_with(
    clock: shared::kernel_abi::RawHandle,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<AbsoluteDeadline, KernelCallError> {
    let call = TrapCall::clock_now(clock).map_err(KernelCallError::Kernel)?;
    let instant = execute(call).and_then(BootMonotonicInstant::from_call_success)?;
    instant
        .checked_add_ticks(PM_BOOT_REQUEST_WINDOW_TICKS)
        .ok_or(KernelCallError::Kernel(KernelStatus::DeadlineExceeded))
}

#[cfg(any(target_os = "scriptos", test))]
fn ordinary_attempt_deadline_with(
    clock: shared::kernel_abi::RawHandle,
    launch_end: AbsoluteDeadline,
    attempt_ticks: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<AbsoluteDeadline, KernelCallError> {
    let call = TrapCall::clock_now(clock).map_err(KernelCallError::Kernel)?;
    let instant = execute(call).and_then(BootMonotonicInstant::from_call_success)?;
    if launch_end.clock_epoch == 0 || launch_end.clock_epoch != instant.clock_epoch() {
        return Err(KernelCallError::Kernel(KernelStatus::ClockEpochMismatch));
    }
    if instant.ticks() >= launch_end.ticks {
        return Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded));
    }
    let attempt_end = instant
        .checked_add_ticks(attempt_ticks)
        .ok_or(KernelCallError::Kernel(KernelStatus::DeadlineExceeded))?;
    let ticks = core::cmp::min(attempt_end.ticks, launch_end.ticks);
    if ticks <= instant.ticks() {
        return Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded));
    }
    Ok(AbsoluteDeadline::new(ticks, launch_end.clock_epoch))
}

#[cfg(any(target_os = "scriptos", test))]
fn now(clock: shared::kernel_abi::RawHandle) -> Result<BootMonotonicInstant, KernelCallError> {
    let call = TrapCall::clock_now(clock).map_err(KernelCallError::Kernel)?;
    unsafe { invoke(call) }.and_then(BootMonotonicInstant::from_call_success)
}

#[cfg(any(target_os = "scriptos", test))]
fn request_deadline(
    clock: shared::kernel_abi::RawHandle,
) -> Result<AbsoluteDeadline, KernelCallError> {
    now(clock)?
        .checked_add_ticks(PM_BOOT_REQUEST_WINDOW_TICKS)
        .ok_or(KernelCallError::Kernel(KernelStatus::DeadlineExceeded))
}

#[cfg(any(target_os = "scriptos", test))]
fn fail_before_ready(stage: PmBootstrapFailureStage, status: KernelStatus) -> ! {
    let digest = pm_failure_digest(stage as u32, status as u32);
    if let Ok(call) = TrapCall::boot_root_ready_failed(status as u32, digest) {
        let _ = unsafe { invoke(call) };
    }
    runtime_native::entry_contract_failure()
}

#[cfg(any(target_os = "scriptos", test))]
fn fail_after_ready(stage: PmBootstrapFailureStage, status: KernelStatus) -> ! {
    let call = TrapCall::process_exit_declare(status as u32, stage as u32);
    let _ = unsafe { invoke(call) };
    runtime_native::entry_contract_failure()
}

#[cfg(test)]
fn test_plan(epoch: u32) -> shared::namespace::CoreInitialPlan {
    shared::namespace::CoreInitialPlan::new(
        shared::startup_abi::EntryContractId::new(PM_ENTRY_CONTRACT_ID.bytes()).unwrap(),
        0,
        1,
        AbsoluteDeadline::new(u64::MAX - 1, epoch),
    )
    .unwrap()
}

#[cfg(test)]
fn test_pending(
    permit: shared::kernel_abi::RawHandle,
    reply: shared::kernel_abi::RawHandle,
    epoch: u32,
) -> OrdinaryStartPending {
    let namespace = shared::kernel_abi::RawHandle::new(
        32,
        3,
        shared::kernel_abi::HandleType::Namespace,
    )
    .unwrap();
    OrdinaryStartPending::from_tuple(permit, namespace, test_plan(epoch), reply)
}

#[cfg(not(target_os = "scriptos"))]
fn main() {}

#[cfg(all(test, not(feature = "m1-boot")))]
mod tests {
    use super::*;
    use runtime_native::trap::{KernelCallError, KernelCallSuccess};
    use shared::kernel_abi::pack_wait_observation;
    use shared::startup_abi::{
        STARTUP_ABI_REVISION, STARTUP_ARG_RECORD_BYTES, STARTUP_DATA_FLAG_ENVIRONMENT_PRESENT,
        STARTUP_DATA_FLAG_NO_ENVIRONMENT, STARTUP_DATA_HEADER_BYTES, STARTUP_DATA_MAGIC,
        STARTUP_PROVISIONING_KIND_ASSEMBLER,
    };
    use std::{
        cell::RefCell,
        collections::VecDeque,
        panic::{catch_unwind, panic_any, AssertUnwindSafe},
    };

    type ExpectedCall = (TrapCall, Result<KernelCallSuccess, KernelCallError>);

    #[derive(Debug)]
    struct MockStop(TrapCall);

    thread_local! {
        static EXPECTED: RefCell<VecDeque<ExpectedCall>> = const { RefCell::new(VecDeque::new()) };
        static STOP_AFTER: RefCell<Option<TrapCall>> = const { RefCell::new(None) };
    }

    // Mirror the production trap boundary so the PM test path exercises the same call sites.
    pub(super) unsafe fn invoke(call: TrapCall) -> Result<KernelCallSuccess, KernelCallError> {
        let expected = EXPECTED.with(|queue| queue.borrow_mut().pop_front());
        let (expected_call, result) =
            expected.unwrap_or_else(|| panic!("unexpected PM trap: {call:?}"));
        // Compare both the syscall selector and the complete register image, including the final
        // ABI word. TrapCall equality has the same coverage, but these assertions make the test
        // boundary explicit.
        assert_eq!(call.call(), expected_call.call());
        assert_eq!(call.words(), expected_call.words());
        let is_last_expected = EXPECTED.with(|queue| queue.borrow().is_empty());
        if is_last_expected && STOP_AFTER.with(|stop| stop.borrow().as_ref() == Some(&call)) {
            panic_any(MockStop(call));
        }
        result
    }

    /// Build a parseable StartupData v2 image for the PM Entry contract.
    ///
    /// `argv` are the argument texts, `environment` selects the explicit EnvBlock reference and
    /// `provisioning` appends an optional `(kind, payload)` tail region. The generic v2 parser
    /// validates the region length for its kind only; PM must never interpret those bytes.
    fn entry_startup_context(
        argv: &[&str],
        environment: StartupEnvironment,
        provisioning: Option<(u32, &[u8])>,
    ) -> StartupContext<'static> {
        let payload_bytes: usize = argv.iter().map(|argument| argument.len()).sum();
        let payload_offset = STARTUP_DATA_HEADER_BYTES + argv.len() * STARTUP_ARG_RECORD_BYTES;
        let tail_offset = payload_offset + payload_bytes;
        let total_bytes = tail_offset + provisioning.map_or(0, |(_, payload)| payload.len());
        let mut bytes = vec![0u8; total_bytes];
        bytes[0..8].copy_from_slice(&STARTUP_DATA_MAGIC);
        bytes[8..10].copy_from_slice(&STARTUP_ABI_REVISION.to_le_bytes());
        bytes[10..12].copy_from_slice(&(STARTUP_DATA_HEADER_BYTES as u16).to_le_bytes());
        bytes[12..16].copy_from_slice(
            &match environment {
                StartupEnvironment::NoEnvironment => STARTUP_DATA_FLAG_NO_ENVIRONMENT,
                StartupEnvironment::EnvBlock { .. } => STARTUP_DATA_FLAG_ENVIRONMENT_PRESENT,
            }
            .to_le_bytes(),
        );
        bytes[16..20].copy_from_slice(&(total_bytes as u32).to_le_bytes());
        bytes[20..24].copy_from_slice(&(argv.len() as u32).to_le_bytes());
        bytes[24..26].copy_from_slice(&(STARTUP_ARG_RECORD_BYTES as u16).to_le_bytes());
        bytes[28..32].copy_from_slice(&(STARTUP_DATA_HEADER_BYTES as u32).to_le_bytes());
        bytes[32..36].copy_from_slice(&(payload_offset as u32).to_le_bytes());
        bytes[36..40].copy_from_slice(&(payload_bytes as u32).to_le_bytes());
        bytes[40..56].copy_from_slice(&PM_ENTRY_CONTRACT_ID.bytes());
        if let StartupEnvironment::EnvBlock {
            va,
            bytes: env_bytes,
            abi_revision,
            env_revision,
            view_digest,
        } = environment
        {
            bytes[56..64].copy_from_slice(&va.to_le_bytes());
            bytes[64..68].copy_from_slice(&env_bytes.to_le_bytes());
            bytes[68..70].copy_from_slice(&abi_revision.to_le_bytes());
            bytes[72..80].copy_from_slice(&env_revision.to_le_bytes());
            bytes[80..112].copy_from_slice(&view_digest);
        }
        if let Some((kind, payload)) = provisioning {
            bytes[120..124].copy_from_slice(&kind.to_le_bytes());
            bytes[124..126].copy_from_slice(&(tail_offset as u16).to_le_bytes());
            bytes[126..128].copy_from_slice(&(payload.len() as u16).to_le_bytes());
            bytes[tail_offset..].copy_from_slice(payload);
        }
        let mut cursor = payload_offset;
        for (index, argument) in argv.iter().enumerate() {
            let record = STARTUP_DATA_HEADER_BYTES + index * STARTUP_ARG_RECORD_BYTES;
            bytes[record..record + 4].copy_from_slice(&(cursor as u32).to_le_bytes());
            bytes[record + 4..record + 8].copy_from_slice(&(argument.len() as u32).to_le_bytes());
            bytes[cursor..cursor + argument.len()].copy_from_slice(argument.as_bytes());
            cursor += argument.len();
        }
        let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
        StartupContext::parse(bytes, usize::from(STARTUP_ABI_REVISION)).unwrap()
    }

    fn startup_context() -> StartupContext<'static> {
        entry_startup_context(&[], StartupEnvironment::NoEnvironment, None)
    }

    fn empty() -> Result<KernelCallSuccess, KernelCallError> {
        Ok(KernelCallSuccess { words: [0; 3] })
    }

    fn clock_result(ticks: u64, epoch: u32) -> Result<KernelCallSuccess, KernelCallError> {
        Ok(KernelCallSuccess {
            words: [ticks, u64::from(epoch), 10_000_000],
        })
    }

    fn ordinary_poll_deadline(ticks: u64, epoch: u32) -> AbsoluteDeadline {
        AbsoluteDeadline::new(ticks + ORDINARY_RECLAIM_POLL_TICKS, epoch)
    }

    fn queue_clock(queue: &mut VecDeque<ExpectedCall>, ticks: u64, epoch: u32) {
        queue.push_back((
            TrapCall::clock_now(pm_boot_clock_handle()).unwrap(),
            clock_result(ticks, epoch),
        ));
    }

    fn queue_ready(queue: &mut VecDeque<ExpectedCall>) {
        queue.push_back((
            TrapCall::boot_root_ready(pm_ready_contract_digest()).unwrap(),
            empty(),
        ));
    }

    fn queue_wait(
        queue: &mut VecDeque<ExpectedCall>,
        root_index: u32,
        expected_sequence: u64,
        deadline: AbsoluteDeadline,
        result: Result<KernelCallSuccess, KernelCallError>,
    ) {
        queue.push_back((
            TrapCall::wait_start_permit(
                pm_child_start_permit(root_index).unwrap(),
                START_PERMIT_READY_COMMIT_ELIGIBLE | START_PERMIT_READY_TERMINAL,
                expected_sequence,
                deadline,
            )
            .unwrap(),
            result,
        ));
    }

    fn commit_eligible(sequence: u64) -> Result<KernelCallSuccess, KernelCallError> {
        Ok(KernelCallSuccess {
            words: [
                0,
                sequence,
                pack_wait_observation(0, START_PERMIT_READY_COMMIT_ELIGIBLE),
            ],
        })
    }

    fn terminal(sequence: u64) -> Result<KernelCallSuccess, KernelCallError> {
        Ok(KernelCallSuccess {
            words: [
                0,
                sequence,
                pack_wait_observation(0, START_PERMIT_READY_TERMINAL),
            ],
        })
    }

    fn queue_successful_root(
        queue: &mut VecDeque<ExpectedCall>,
        root_index: u32,
        ticks: u64,
        epoch: u32,
        sequence: u64,
    ) {
        let deadline = AbsoluteDeadline::new(
            ticks.checked_add(PM_BOOT_REQUEST_WINDOW_TICKS).unwrap(),
            epoch,
        );
        queue_clock(queue, ticks, epoch);
        queue_wait(queue, root_index, 0, deadline, commit_eligible(sequence));
        queue_clock(queue, ticks, epoch);
        queue.push_back((
            TrapCall::start_commit(pm_child_start_permit(root_index).unwrap(), deadline).unwrap(),
            Ok(KernelCallSuccess {
                words: [
                    shared::kernel_abi::START_COMMIT_OUTCOME_STARTED,
                    1,
                    sequence,
                ],
            }),
        ));
        queue.push_back((
            TrapCall::close_start_permit(pm_child_start_permit(root_index).unwrap()).unwrap(),
            empty(),
        ));
    }

    fn run_until_stop(queue: VecDeque<ExpectedCall>, stop_after: TrapCall) -> MockStop {
        run_until_stop_with(startup_context(), queue, stop_after)
    }

    fn run_until_stop_with(
        context: StartupContext<'static>,
        queue: VecDeque<ExpectedCall>,
        stop_after: TrapCall,
    ) -> MockStop {
        EXPECTED.with(|expected| *expected.borrow_mut() = queue);
        STOP_AFTER.with(|stop| *stop.borrow_mut() = Some(stop_after));
        let panic = catch_unwind(AssertUnwindSafe(|| pm_main(context)))
            .expect_err("PM test entry must reach its dedicated mock stop");
        STOP_AFTER.with(|stop| *stop.borrow_mut() = None);
        assert!(EXPECTED.with(|expected| expected.borrow().is_empty()));
        *panic
            .downcast::<MockStop>()
            .expect("PM must stop through the expected terminal mock call")
    }

    fn profile() -> (u32, u32) {
        let clock_slot = pm_boot_clock_handle().decode().unwrap().slot;
        (SYSTEM_ROOT_COUNT, clock_slot)
    }

    #[test]
    fn pm_clock_failure_reports_ready_failed_without_entering_root_loop() {
        let (_, clock_slot) = profile();
        let status = KernelStatus::ClockEpochMismatch;
        let stage = PmBootstrapFailureStage::Clock;
        let clock = TrapCall::clock_now(pm_boot_clock_handle()).unwrap();
        let ready_failed = TrapCall::boot_root_ready_failed(
            status as u32,
            pm_failure_digest(stage as u32, status as u32),
        )
        .unwrap();
        let mut queue = VecDeque::new();
        queue.push_back((clock, Err(KernelCallError::Kernel(status))));
        queue.push_back((ready_failed, empty()));
        let stop = run_until_stop(queue, ready_failed);
        assert_eq!(stop.0, ready_failed);
        assert_eq!(
            clock.call(),
            TrapCall::clock_now(pm_boot_clock_handle()).unwrap().call()
        );
        assert_eq!(clock_slot, pm_boot_clock_handle().decode().unwrap().slot);
    }

    /// Queue the single EntryContract failure trap and return it as the mock stop call. The queue
    /// holds no Clock or Ready call, so an early entry that tried either would fail the mock.
    fn queue_entry_failure(queue: &mut VecDeque<ExpectedCall>) -> TrapCall {
        let status = KernelStatus::AbiRevisionMismatch;
        let ready_failed = TrapCall::boot_root_ready_failed(
            status as u32,
            pm_failure_digest(PmBootstrapFailureStage::EntryContract as u32, status as u32),
        )
        .unwrap();
        queue.push_back((ready_failed, empty()));
        ready_failed
    }

    fn assert_entry_failure(context: StartupContext<'static>) {
        let mut queue = VecDeque::new();
        let ready_failed = queue_entry_failure(&mut queue);
        let stop = run_until_stop_with(context, queue, ready_failed);
        assert_eq!(stop.0, ready_failed);
    }

    #[test]
    fn pm_entry_provisioning_reports_ready_failed_without_clock_or_ready() {
        // The assembler-kind region only has to be canonical in length; PM must reject its
        // presence without ever interpreting the payload bytes.
        let payload = [0u8; shared::startup_abi::ASSEMBLER_PROVISIONING_PREFIX_BYTES + 80];
        assert_entry_failure(entry_startup_context(
            &[],
            StartupEnvironment::NoEnvironment,
            Some((STARTUP_PROVISIONING_KIND_ASSEMBLER, &payload)),
        ));
    }

    #[test]
    fn pm_entry_argument_reports_ready_failed_without_clock_or_ready() {
        assert_entry_failure(entry_startup_context(
            &["boot"],
            StartupEnvironment::NoEnvironment,
            None,
        ));
    }

    #[test]
    fn pm_entry_environment_reports_ready_failed_without_clock_or_ready() {
        assert_entry_failure(entry_startup_context(
            &[],
            StartupEnvironment::EnvBlock {
                va: 0x40_0000,
                bytes: 4096,
                abi_revision: 1,
                env_revision: 1,
                view_digest: [0x5a; 32],
            },
            None,
        ));
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn c4_pm_runs_ten_permits_then_idles_without_an_approved_assembler() {
        let (root_count, clock_slot) = profile();
        assert_eq!(root_count, 11);
        assert_eq!(clock_slot, 11);
        let epoch = clock_slot as u32;
        let ticks = 100;
        let mut queue = VecDeque::new();
        queue_clock(&mut queue, ticks, epoch);
        queue_ready(&mut queue);
        for root_index in 1..root_count {
            queue_successful_root(&mut queue, root_index, ticks, epoch, root_index as u64);
        }
        queue.push_back((TrapCall::yield_now(), empty()));
        queue_clock(&mut queue, ticks, epoch);
        queue.push_back((
            TrapCall::sleep_until(AbsoluteDeadline::new(
                ticks + PM_BOOT_REQUEST_WINDOW_TICKS,
                epoch,
            ))
            .unwrap(),
            Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)),
        ));
        queue_clock(&mut queue, ticks, epoch);
        let final_sleep = TrapCall::sleep_until(AbsoluteDeadline::new(
            ticks + PM_BOOT_REQUEST_WINDOW_TICKS,
            epoch,
        ))
        .unwrap();
        queue.push_back((
            final_sleep,
            Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)),
        ));
        let stop = run_until_stop(queue, final_sleep);
        assert_eq!(stop.0, final_sleep);
    }

    #[cfg(not(feature = "c4-memory-import"))]
    #[test]
    fn c3_pm_runs_six_permits_then_idles_without_an_approved_assembler() {
        let (root_count, clock_slot) = profile();
        assert_eq!(root_count, 7);
        assert_eq!(clock_slot, 7);
        let epoch = clock_slot as u32;
        let ticks = 100;
        let deadline = AbsoluteDeadline::new(ticks + PM_BOOT_REQUEST_WINDOW_TICKS, epoch);
        let mut queue = VecDeque::new();
        queue_clock(&mut queue, ticks, epoch);
        queue_ready(&mut queue);
        for root_index in 1..root_count {
            queue_successful_root(&mut queue, root_index, ticks, epoch, root_index as u64);
        }
        queue.push_back((TrapCall::yield_now(), empty()));
        queue_clock(&mut queue, ticks, epoch);
        queue.push_back((
            TrapCall::sleep_until(deadline).unwrap(),
            Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)),
        ));
        queue_clock(&mut queue, ticks, epoch);
        let final_sleep = TrapCall::sleep_until(deadline).unwrap();
        queue.push_back((
            final_sleep,
            Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)),
        ));
        let stop = run_until_stop(queue, final_sleep);
        assert_eq!(stop.0, final_sleep);
    }

    #[test]
    fn pm_retries_deadline_on_the_same_permit_and_terminal_stops_before_next_root() {
        let (root_count, clock_slot) = profile();
        assert!(root_count >= 3);
        let epoch = clock_slot as u32;
        let ticks = 100;
        let deadline = AbsoluteDeadline::new(ticks + PM_BOOT_REQUEST_WINDOW_TICKS, epoch);
        let mut queue = VecDeque::new();
        queue_clock(&mut queue, ticks, epoch);
        queue_ready(&mut queue);
        queue_clock(&mut queue, ticks, epoch);
        queue_wait(
            &mut queue,
            1,
            0,
            deadline,
            Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)),
        );
        queue_clock(&mut queue, ticks, epoch);
        queue_wait(&mut queue, 1, 0, deadline, commit_eligible(1));
        queue_clock(&mut queue, ticks, epoch);
        queue.push_back((
            TrapCall::start_commit(pm_child_start_permit(1).unwrap(), deadline).unwrap(),
            Ok(KernelCallSuccess {
                words: [shared::kernel_abi::START_COMMIT_OUTCOME_STARTED, 1, 1],
            }),
        ));
        queue.push_back((
            TrapCall::close_start_permit(pm_child_start_permit(1).unwrap()).unwrap(),
            empty(),
        ));
        queue_clock(&mut queue, ticks, epoch);
        queue_wait(&mut queue, 2, 0, deadline, terminal(1));
        let process_exit = TrapCall::process_exit_declare(
            KernelStatus::ProviderDead as u32,
            PmBootstrapFailureStage::PermitTerminal as u32,
        );
        queue.push_back((process_exit, empty()));
        let stop = run_until_stop(queue, process_exit);
        assert_eq!(stop.0, process_exit);
    }

    #[test]
    fn pm_after_roster_enters_the_ordinary_start_receive_loop() {
        let source = include_str!("process-manager.rs");
        let start = source.find("fn serve_ordinary_starts(").unwrap();
        let end = source[start..]
            .find("fn reject_ordinary_start(")
            .map(|offset| start + offset)
            .unwrap();
        let service = &source[start..end];
        assert!(service.contains("TrapCall::endpoint_receive("));
        assert!(service.contains("StartOrdinaryRequest::from_envelope"));
        assert!(service.contains("pending.progress(clock"));
        assert!(!service.contains("TrapCall::sleep_until("));
    }

    #[test]
    fn ordinary_start_pending_preserves_pair_and_retries_same_wait_after_unknown_result() {
        let permit =
            shared::kernel_abi::RawHandle::new(30, 3, shared::kernel_abi::HandleType::StartPermit)
                .unwrap();
        let reply =
            shared::kernel_abi::RawHandle::new(31, 3, shared::kernel_abi::HandleType::Reply)
                .unwrap();
        let clock = pm_boot_clock_handle();
        let ticks = 100;
        let epoch = clock.decode().unwrap().generation;
        let deadline = AbsoluteDeadline::new(ticks + PM_BOOT_REQUEST_WINDOW_TICKS, epoch);
        let wait = TrapCall::wait_start_permit(
            permit,
            START_PERMIT_READY_COMMIT_ELIGIBLE | START_PERMIT_READY_TERMINAL,
            0,
            ordinary_poll_deadline(ticks, epoch),
        )
        .unwrap();
        let mut targets = [None; ORDINARY_RECLAIM_TARGET_CAPACITY];
        let mut pending = test_pending(permit, reply, epoch);
        let mut calls = VecDeque::from([
            (
                TrapCall::clock_now(clock).unwrap(),
                clock_result(ticks, epoch),
            ),
            (wait, Err(KernelCallError::Kernel(KernelStatus::WouldBlock))),
        ]);
        let mut execute = |call| {
            let (expected, result) = calls.pop_front().expect("queued call");
            assert_eq!(call, expected);
            result
        };
        assert!(pending.progress(clock, &mut targets, &mut execute).is_err());
        assert_eq!(pending.permit, permit);
        assert_eq!(pending.reply, reply);
        assert_eq!(
            pending.phase,
            OrdinaryStartPhase::Wait {
                expected_sequence: 0
            }
        );
        drop(execute);

        let mut calls = VecDeque::from([
            (
                TrapCall::clock_now(clock).unwrap(),
                clock_result(ticks, epoch),
            ),
            (wait, commit_eligible(4)),
        ]);
        let mut execute = |call| {
            let (expected, result) = calls.pop_front().expect("queued retry call");
            assert_eq!(call, expected);
            result
        };
        assert!(!pending.progress(clock, &mut targets, &mut execute).unwrap());
        assert_eq!(
            pending.phase,
            OrdinaryStartPhase::Acquire { terminal: false }
        );
    }

    fn acquired_target(epoch: u64) -> Result<KernelCallSuccess, KernelCallError> {
        let raw =
            shared::kernel_abi::RawHandle::new(29, 3, shared::kernel_abi::HandleType::Process)
                .unwrap();
        Ok(KernelCallSuccess {
            words: [raw.raw(), epoch, 0],
        })
    }

    fn ordinary_start_pending_at_commit(
        permit: shared::kernel_abi::RawHandle,
        reply: shared::kernel_abi::RawHandle,
        _clock: shared::kernel_abi::RawHandle,
        epoch: u32,
        targets: &mut [Option<runtime_native::trap::StartTargetProcessResult>],
    ) -> OrdinaryStartPending {
        let mut pending = test_pending(permit, reply, epoch);
        let target = runtime_native::trap::StartTargetProcessResult::from_call_success(
            acquired_target(9).unwrap(),
        ).unwrap();
        retain_ordinary_reclaim_target(targets, target).unwrap();
        pending.coordinator = Some(target);
        pending.namespace_in_source = false;
        pending.phase = OrdinaryStartPhase::Commit { target_retained: true };
        pending
    }

    #[test]
    fn ordinary_start_pending_resolves_terminal_wait_with_same_permit_commit() {
        let permit =
            shared::kernel_abi::RawHandle::new(30, 3, shared::kernel_abi::HandleType::StartPermit)
                .unwrap();
        let reply =
            shared::kernel_abi::RawHandle::new(31, 3, shared::kernel_abi::HandleType::Reply)
                .unwrap();
        let clock = pm_boot_clock_handle();
        let epoch = clock.decode().unwrap().generation;
        let ticks = 100;
        let deadline = AbsoluteDeadline::new(ticks + PM_BOOT_REQUEST_WINDOW_TICKS, epoch);
        let mut targets = [None; ORDINARY_RECLAIM_TARGET_CAPACITY];
        // The terminal positive replays the kernel's already acquired witness.
        targets[0] = Some(
            runtime_native::trap::StartTargetProcessResult::from_call_success(
                acquired_target(9).unwrap(),
            )
            .unwrap(),
        );
        let mut pending = test_pending(permit, reply, epoch);
        pending.namespace_in_source = false;
        let mut calls = VecDeque::from([
            (
                TrapCall::clock_now(clock).unwrap(),
                clock_result(ticks, epoch),
            ),
            (
                TrapCall::wait_start_permit(
                    permit,
                    START_PERMIT_READY_COMMIT_ELIGIBLE | START_PERMIT_READY_TERMINAL,
                    0,
                    ordinary_poll_deadline(ticks, epoch),
                )
                .unwrap(),
                terminal(7),
            ),
            (
                TrapCall::clock_now(clock).unwrap(),
                clock_result(ticks, epoch),
            ),
            (
                TrapCall::acquire_start_target_process(permit, deadline).unwrap(),
                acquired_target(9),
            ),
            (
                TrapCall::clock_now(clock).unwrap(),
                clock_result(ticks, epoch),
            ),
            (
                TrapCall::start_commit(permit, deadline).unwrap(),
                Ok(KernelCallSuccess {
                    words: [shared::kernel_abi::START_COMMIT_OUTCOME_STARTED, 9, 7],
                }),
            ),
        ]);
        let mut execute = |call| {
            let (expected, result) = calls.pop_front().expect("queued terminal resolution");
            assert_eq!(call, expected);
            result
        };

        assert!(!pending.progress(clock, &mut targets, &mut execute).unwrap());
        assert_eq!(
            pending.phase,
            OrdinaryStartPhase::Acquire { terminal: true }
        );
        assert!(!pending.progress(clock, &mut targets, &mut execute).unwrap());
        assert_eq!(
            pending.phase,
            OrdinaryStartPhase::Commit {
                target_retained: true
            }
        );
        assert_eq!(pending.pending_call, None);
        assert_eq!(pending.permit, permit);
        assert_eq!(pending.reply, reply);

        assert!(!pending.progress(clock, &mut targets, &mut execute).unwrap());
        assert_eq!(
            pending.phase,
            OrdinaryStartPhase::Close(StartOrdinaryStatus::Started)
        );
        assert_eq!(pending.pending_call, None);
        assert_eq!(pending.permit, permit);
        assert_eq!(pending.reply, reply);
        assert!(calls.is_empty());
    }

    #[test]
    fn ordinary_start_pending_replayed_terminal_wait_still_requires_typed_commit_result() {
        let permit =
            shared::kernel_abi::RawHandle::new(30, 3, shared::kernel_abi::HandleType::StartPermit)
                .unwrap();
        let reply =
            shared::kernel_abi::RawHandle::new(31, 3, shared::kernel_abi::HandleType::Reply)
                .unwrap();
        let clock = pm_boot_clock_handle();
        let epoch = clock.decode().unwrap().generation;
        let ticks = 100;
        let deadline = AbsoluteDeadline::new(ticks + PM_BOOT_REQUEST_WINDOW_TICKS, epoch);
        let wait = TrapCall::wait_start_permit(
            permit,
            START_PERMIT_READY_COMMIT_ELIGIBLE | START_PERMIT_READY_TERMINAL,
            0,
            ordinary_poll_deadline(ticks, epoch),
        )
        .unwrap();
        let mut targets = [None; ORDINARY_RECLAIM_TARGET_CAPACITY];
        // The terminal positive replays the kernel's already acquired witness.
        targets[0] = Some(
            runtime_native::trap::StartTargetProcessResult::from_call_success(
                acquired_target(9).unwrap(),
            )
            .unwrap(),
        );
        let mut pending = test_pending(permit, reply, epoch);
        pending.namespace_in_source = false;
        let mut first_attempt = VecDeque::from([
            (
                TrapCall::clock_now(clock).unwrap(),
                clock_result(ticks, epoch),
            ),
            (wait, Err(KernelCallError::NonCanonicalSuccess)),
        ]);
        let mut execute = |call| {
            let (expected, result) = first_attempt
                .pop_front()
                .expect("queued uncertain Wait attempt");
            assert_eq!(call, expected);
            result
        };
        assert_eq!(
            pending.progress(clock, &mut targets, &mut execute),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        assert_eq!(pending.pending_call, Some(wait));
        assert_eq!(
            pending.phase,
            OrdinaryStartPhase::Wait {
                expected_sequence: 0
            }
        );
        drop(execute);
        assert!(first_attempt.is_empty());

        let mut resolution = VecDeque::from([
            (wait, terminal(8)),
            (
                TrapCall::clock_now(clock).unwrap(),
                clock_result(ticks, epoch),
            ),
            (
                TrapCall::acquire_start_target_process(permit, deadline).unwrap(),
                acquired_target(9),
            ),
            (
                TrapCall::clock_now(clock).unwrap(),
                clock_result(ticks, epoch),
            ),
            (
                TrapCall::start_commit(permit, deadline).unwrap(),
                Ok(KernelCallSuccess {
                    words: [shared::kernel_abi::START_COMMIT_OUTCOME_STARTED, 9, 8],
                }),
            ),
        ]);
        let mut execute = |call| {
            let (expected, result) = resolution
                .pop_front()
                .expect("queued replayed terminal resolution");
            assert_eq!(call, expected);
            result
        };
        assert!(!pending.progress(clock, &mut targets, &mut execute).unwrap());
        assert_eq!(
            pending.phase,
            OrdinaryStartPhase::Acquire { terminal: true }
        );
        assert!(!pending.progress(clock, &mut targets, &mut execute).unwrap());
        assert_eq!(
            pending.phase,
            OrdinaryStartPhase::Commit {
                target_retained: true
            }
        );
        assert_eq!(pending.pending_call, None);
        assert_eq!(pending.permit, permit);
        assert_eq!(pending.reply, reply);

        assert!(!pending.progress(clock, &mut targets, &mut execute).unwrap());
        assert_eq!(
            pending.phase,
            OrdinaryStartPhase::Close(StartOrdinaryStatus::Started)
        );
        assert_eq!(pending.permit, permit);
        assert_eq!(pending.reply, reply);
        assert!(resolution.is_empty());
    }

    #[test]
    fn ordinary_start_pending_rebuilds_commit_only_after_known_no_effect_deadlines() {
        let permit =
            shared::kernel_abi::RawHandle::new(30, 3, shared::kernel_abi::HandleType::StartPermit)
                .unwrap();
        let reply =
            shared::kernel_abi::RawHandle::new(31, 3, shared::kernel_abi::HandleType::Reply)
                .unwrap();
        let clock = pm_boot_clock_handle();
        let initial_epoch = clock.decode().unwrap().generation;

        for (failure, fresh_ticks) in [
            (KernelStatus::DeadlineExceeded, 120),
            (KernelStatus::ClockEpochMismatch, 140),
        ] {
            let mut targets = [None; ORDINARY_RECLAIM_TARGET_CAPACITY];
            let mut pending =
                ordinary_start_pending_at_commit(permit, reply, clock, initial_epoch, &mut targets);
            let expired = AbsoluteDeadline::new(100 + PM_BOOT_REQUEST_WINDOW_TICKS, initial_epoch);
            let mut calls = VecDeque::from([
                (
                    TrapCall::clock_now(clock).unwrap(),
                    clock_result(100, initial_epoch),
                ),
                (
                    TrapCall::start_commit(permit, expired).unwrap(),
                    Err(KernelCallError::Kernel(failure)),
                ),
                (
                    TrapCall::clock_now(clock).unwrap(),
                    clock_result(fresh_ticks, initial_epoch),
                ),
                (
                    TrapCall::start_commit(
                        permit,
                        AbsoluteDeadline::new(
                            fresh_ticks + PM_BOOT_REQUEST_WINDOW_TICKS,
                            initial_epoch,
                        ),
                    )
                    .unwrap(),
                    Ok(KernelCallSuccess {
                        words: [shared::kernel_abi::START_COMMIT_OUTCOME_STARTED, 9, 4],
                    }),
                ),
            ]);
            let mut execute = |call| {
                let (expected, result) = calls.pop_front().expect("queued commit call");
                assert_eq!(call, expected);
                result
            };
            assert_eq!(
                pending.progress(clock, &mut targets, &mut execute),
                Err(KernelCallError::Kernel(failure))
            );
            assert_eq!(
                pending.phase,
                OrdinaryStartPhase::Commit {
                    target_retained: true
                }
            );
            assert_eq!(pending.pending_call, None);
            assert_eq!(pending.permit, permit);
            assert_eq!(pending.reply, reply);
            assert!(!pending.progress(clock, &mut targets, &mut execute).unwrap());
            assert_eq!(
                pending.phase,
                OrdinaryStartPhase::Close(StartOrdinaryStatus::Started)
            );
            assert_eq!(pending.pending_call, None);
            assert!(calls.is_empty());
        }
    }

    #[test]
    fn ordinary_start_pending_retries_exact_commit_after_uncertain_result_without_clock() {
        let permit =
            shared::kernel_abi::RawHandle::new(30, 3, shared::kernel_abi::HandleType::StartPermit)
                .unwrap();
        let reply =
            shared::kernel_abi::RawHandle::new(31, 3, shared::kernel_abi::HandleType::Reply)
                .unwrap();
        let clock = pm_boot_clock_handle();
        let epoch = clock.decode().unwrap().generation;
        let mut targets = [None; ORDINARY_RECLAIM_TARGET_CAPACITY];
        let mut pending =
            ordinary_start_pending_at_commit(permit, reply, clock, epoch, &mut targets);
        let deadline = AbsoluteDeadline::new(100 + PM_BOOT_REQUEST_WINDOW_TICKS, epoch);
        let exact_call = TrapCall::start_commit(permit, deadline).unwrap();
        let mut calls = VecDeque::from([
            (
                TrapCall::clock_now(clock).unwrap(),
                clock_result(100, epoch),
            ),
            (exact_call, Err(KernelCallError::NonCanonicalSuccess)),
        ]);
        let mut execute = |call| {
            let (expected, result) = calls.pop_front().expect("queued uncertain commit");
            assert_eq!(call, expected);
            result
        };
        assert_eq!(
            pending.progress(clock, &mut targets, &mut execute),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        assert_eq!(
            pending.phase,
            OrdinaryStartPhase::Commit {
                target_retained: true
            }
        );
        assert_eq!(pending.pending_call, Some(exact_call));
        drop(execute);

        let mut calls = VecDeque::from([(
            exact_call,
            Ok(KernelCallSuccess {
                words: [shared::kernel_abi::START_COMMIT_OUTCOME_STARTED, 9, 4],
            }),
        )]);
        let mut execute = |call| {
            let (expected, result) = calls.pop_front().expect("queued exact replay");
            assert_eq!(call, expected);
            result
        };
        assert!(!pending.progress(clock, &mut targets, &mut execute).unwrap());
        assert_eq!(
            pending.phase,
            OrdinaryStartPhase::Close(StartOrdinaryStatus::Started)
        );
        assert_eq!(pending.pending_call, None);
        assert!(calls.is_empty());
    }

    #[test]
    fn ordinary_start_pending_rejects_commit_for_another_epoch_without_replying() {
        let permit = shared::kernel_abi::RawHandle::new(30, 3, shared::kernel_abi::HandleType::StartPermit).unwrap();
        let reply = shared::kernel_abi::RawHandle::new(31, 3, shared::kernel_abi::HandleType::Reply).unwrap();
        let clock = pm_boot_clock_handle();
        let epoch = clock.decode().unwrap().generation;
        let mut targets = [None; ORDINARY_RECLAIM_TARGET_CAPACITY];
        let mut pending = ordinary_start_pending_at_commit(permit, reply, clock, epoch, &mut targets);
        let call = TrapCall::start_commit(permit, AbsoluteDeadline::new(100 + PM_BOOT_REQUEST_WINDOW_TICKS, epoch)).unwrap();
        let mut calls = VecDeque::from([
            (TrapCall::clock_now(clock).unwrap(), clock_result(100, epoch)),
            (call, Ok(KernelCallSuccess { words: [shared::kernel_abi::START_COMMIT_OUTCOME_STARTED, 8, 4] })),
        ]);
        let mut execute = |actual| {
            let (expected, result) = calls.pop_front().expect("only the original Commit may run");
            assert_eq!(actual, expected);
            result
        };
        assert_eq!(pending.progress(clock, &mut targets, &mut execute), Err(KernelCallError::NonCanonicalSuccess));
        assert_eq!(pending.phase, OrdinaryStartPhase::Commit { target_retained: true });
        assert_eq!(pending.pending_call, Some(call));
        assert_eq!(pending.coordinator.unwrap().lifecycle_epoch(), 9);
        assert!(calls.is_empty());
    }

    #[test]
    fn ordinary_start_pending_unknown_then_expired_replay_resolves_cached_winner_same_permit() {
        let permit =
            shared::kernel_abi::RawHandle::new(30, 3, shared::kernel_abi::HandleType::StartPermit)
                .unwrap();
        let reply =
            shared::kernel_abi::RawHandle::new(31, 3, shared::kernel_abi::HandleType::Reply)
                .unwrap();
        let clock = pm_boot_clock_handle();
        let initial_epoch = clock.decode().unwrap().generation;
        let mut targets = [None; ORDINARY_RECLAIM_TARGET_CAPACITY];
        let mut pending =
            ordinary_start_pending_at_commit(permit, reply, clock, initial_epoch, &mut targets);
        let original_deadline =
            AbsoluteDeadline::new(100 + PM_BOOT_REQUEST_WINDOW_TICKS, initial_epoch);
        let original_call = TrapCall::start_commit(permit, original_deadline).unwrap();
        let mut first_attempt = VecDeque::from([
            (
                TrapCall::clock_now(clock).unwrap(),
                clock_result(100, initial_epoch),
            ),
            (original_call, Err(KernelCallError::NonCanonicalSuccess)),
        ]);
        let mut execute = |call| {
            let (expected, result) = first_attempt
                .pop_front()
                .expect("queued uncertain first attempt");
            assert_eq!(call, expected);
            result
        };
        assert_eq!(
            pending.progress(clock, &mut targets, &mut execute),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        assert_eq!(pending.pending_call, Some(original_call));
        assert_eq!(
            pending.phase,
            OrdinaryStartPhase::Commit {
                target_retained: true
            }
        );
        assert_eq!(pending.permit, permit);
        assert_eq!(pending.reply, reply);
        drop(execute);
        assert!(first_attempt.is_empty());

        let fresh_ticks = 180;
        let fresh_epoch = initial_epoch;
        let fresh_deadline =
            AbsoluteDeadline::new(fresh_ticks + PM_BOOT_REQUEST_WINDOW_TICKS, fresh_epoch);
        let mut replay_and_resolution = VecDeque::from([
            (
                original_call,
                Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)),
            ),
            (
                TrapCall::clock_now(clock).unwrap(),
                clock_result(fresh_ticks, fresh_epoch),
            ),
            (
                TrapCall::start_commit(permit, fresh_deadline).unwrap(),
                // The permit's already-selected winner is replayed from lifecycle state.
                Ok(KernelCallSuccess {
                    words: [shared::kernel_abi::START_COMMIT_OUTCOME_STARTED, 9, 7],
                }),
            ),
        ]);
        let mut execute = |call| {
            let (expected, result) = replay_and_resolution
                .pop_front()
                .expect("queued exact replay and resolution");
            assert_eq!(call, expected);
            result
        };
        assert_eq!(
            pending.progress(clock, &mut targets, &mut execute),
            Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded))
        );
        assert_eq!(pending.pending_call, None);
        assert_eq!(
            pending.phase,
            OrdinaryStartPhase::Commit {
                target_retained: true
            }
        );
        assert_eq!(pending.permit, permit);
        assert_eq!(pending.reply, reply);

        assert!(!pending.progress(clock, &mut targets, &mut execute).unwrap());
        assert_eq!(
            pending.phase,
            OrdinaryStartPhase::Close(StartOrdinaryStatus::Started)
        );
        assert_eq!(pending.pending_call, None);
        assert_eq!(pending.permit, permit);
        assert_eq!(pending.reply, reply);
        assert!(replay_and_resolution.is_empty());
    }

    #[test]
    fn ordinary_start_pending_finishes_when_cancelled_invocation_consumes_reply() {
        let permit =
            shared::kernel_abi::RawHandle::new(30, 3, shared::kernel_abi::HandleType::StartPermit)
                .unwrap();
        let reply =
            shared::kernel_abi::RawHandle::new(31, 3, shared::kernel_abi::HandleType::Reply).unwrap();
        let clock = pm_boot_clock_handle();
        let epoch = clock.decode().unwrap().generation;
        let mut targets = [None; ORDINARY_RECLAIM_TARGET_CAPACITY];
        let mut pending =
            ordinary_start_pending_at_commit(permit, reply, clock, epoch, &mut targets);
        let deadline = AbsoluteDeadline::new(100 + PM_BOOT_REQUEST_WINDOW_TICKS, epoch);
        let reply_call = TrapCall::reply_commit(
            reply,
            KernelStatus::Success as u32,
            [StartOrdinaryStatus::Started as u64, 9],
            shared::kernel_abi::RawHandle::INVALID,
            0,
        )
        .unwrap();
        let consumed_reply =
            KernelCallSuccess::from_result_words([KernelStatus::AlreadyCompleted as u64, 0, 0, 0]);
        assert_eq!(
            consumed_reply,
            Err(KernelCallError::Kernel(KernelStatus::AlreadyCompleted))
        );
        let mut calls = VecDeque::from([
            (
                TrapCall::clock_now(clock).unwrap(),
                clock_result(100, epoch),
            ),
            (
                TrapCall::start_commit(permit, deadline).unwrap(),
                KernelCallSuccess::from_result_words([
                    KernelStatus::Success as u64,
                    shared::kernel_abi::START_COMMIT_OUTCOME_STARTED,
                    9,
                    4,
                ]),
            ),
            (
                TrapCall::close_start_permit(permit).unwrap(),
                KernelCallSuccess::from_result_words([KernelStatus::Success as u64, 0, 0, 0]),
            ),
            (reply_call, consumed_reply),
        ]);
        let mut execute = |call| {
            let (expected, result) = calls.pop_front().expect("queued Commit/Close/losing Reply");
            assert_eq!(call, expected);
            result
        };
        assert!(!pending.progress(clock, &mut targets, &mut execute).unwrap());
        assert_eq!(
            pending.phase,
            OrdinaryStartPhase::Close(StartOrdinaryStatus::Started)
        );
        assert!(!pending.progress(clock, &mut targets, &mut execute).unwrap());
        assert_eq!(
            pending.phase,
            OrdinaryStartPhase::Reply(StartOrdinaryStatus::Started)
        );
        assert!(pending.progress(clock, &mut targets, &mut execute).unwrap());
        assert_eq!(pending.pending_call, None);
        assert_eq!((pending.permit, pending.reply), (permit, reply));
        assert!(calls.is_empty());
    }

    #[test]
    fn ordinary_start_pending_unknown_reply_preserves_exact_call_until_known_consumed() {
        let permit =
            shared::kernel_abi::RawHandle::new(30, 3, shared::kernel_abi::HandleType::StartPermit)
                .unwrap();
        let reply =
            shared::kernel_abi::RawHandle::new(31, 3, shared::kernel_abi::HandleType::Reply).unwrap();
        let clock = pm_boot_clock_handle();
        let mut targets = [None; ORDINARY_RECLAIM_TARGET_CAPACITY];
        let mut pending = test_pending(permit, reply, clock.decode().unwrap().generation);
        pending.phase = OrdinaryStartPhase::Reply(StartOrdinaryStatus::TargetFailed);
        let exact_call = TrapCall::reply_commit(
            reply,
            KernelStatus::Success as u32,
            [StartOrdinaryStatus::TargetFailed as u64, 0],
            shared::kernel_abi::RawHandle::INVALID,
            0,
        )
        .unwrap();
        for (words, expected_error) in [
            (
                [u64::MAX, 0, 0, 0],
                KernelCallError::UnknownKernelStatus(u64::MAX),
            ),
            (
                [KernelStatus::AlreadyCompleted as u64, 1, 0, 0],
                KernelCallError::NonCanonicalFailure(KernelStatus::AlreadyCompleted),
            ),
            (
                [KernelStatus::Success as u64, 1, 0, 0],
                KernelCallError::NonCanonicalSuccess,
            ),
            (
                [KernelStatus::StaleHandle as u64, 0, 0, 0],
                KernelCallError::Kernel(KernelStatus::StaleHandle),
            ),
        ] {
            let mut calls = 0;
            let mut execute = |call| {
                calls += 1;
                assert_eq!(call, exact_call);
                KernelCallSuccess::from_result_words(words)
            };
            assert_eq!(
                pending.progress(clock, &mut targets, &mut execute),
                Err(expected_error)
            );
            assert_eq!(calls, 1);
            assert_eq!(pending.pending_call, Some(exact_call));
            assert_eq!(
                pending.phase,
                OrdinaryStartPhase::Reply(StartOrdinaryStatus::TargetFailed)
            );
            assert_eq!((pending.permit, pending.reply), (permit, reply));
        }
        let mut calls = 0;
        let mut execute = |call| {
            calls += 1;
            assert_eq!(call, exact_call);
            KernelCallSuccess::from_result_words([KernelStatus::AlreadyCompleted as u64, 0, 0, 0])
        };
        assert!(pending.progress(clock, &mut targets, &mut execute).unwrap());
        assert_eq!(calls, 1);
        assert_eq!(pending.pending_call, None);
    }

    #[test]
    fn expired_reply_releases_original_observation_after_unknown_close() {
        let permit =
            shared::kernel_abi::RawHandle::new(30, 3, shared::kernel_abi::HandleType::StartPermit)
                .unwrap();
        let reply =
            shared::kernel_abi::RawHandle::new(31, 3, shared::kernel_abi::HandleType::Reply).unwrap();
        let clock = pm_boot_clock_handle();
        for status in [
            KernelStatus::DeadlineExceeded,
            KernelStatus::ClockEpochMismatch,
        ] {
            let mut targets = [None; ORDINARY_RECLAIM_TARGET_CAPACITY];
            let mut pending = test_pending(permit, reply, clock.decode().unwrap().generation);
            pending.phase = OrdinaryStartPhase::Reply(StartOrdinaryStatus::Started);
            pending.namespace_in_source = false;
            pending.coordinator = Some(runtime_native::trap::StartTargetProcessResult::from_call_success(
                acquired_target(9).unwrap(),
            ).unwrap());
            let exact_reply = TrapCall::reply_commit(
                reply,
                KernelStatus::Success as u32,
                [StartOrdinaryStatus::Started as u64, 9],
                shared::kernel_abi::RawHandle::INVALID,
                0,
            )
            .unwrap();
            let exact_close = TrapCall::close_reply(reply).unwrap();
            let mut calls = VecDeque::from([
                (
                    exact_reply,
                    KernelCallSuccess::from_result_words([u64::MAX, 0, 0, 0]),
                ),
                (
                    exact_reply,
                    KernelCallSuccess::from_result_words([status as u64, 0, 0, 0]),
                ),
                (
                    exact_close,
                    KernelCallSuccess::from_result_words([KernelStatus::Success as u64, 1, 0, 0]),
                ),
                (
                    exact_close,
                    KernelCallSuccess::from_result_words([KernelStatus::StaleHandle as u64, 0, 0, 0]),
                ),
            ]);
            let mut execute = |call| {
                let (expected, result) = calls
                    .pop_front()
                    .expect("original Reply or mechanical Close");
                assert_eq!(call, expected);
                result
            };
            assert_eq!(
                pending.progress(clock, &mut targets, &mut execute),
                Err(KernelCallError::UnknownKernelStatus(u64::MAX))
            );
            assert_eq!(pending.pending_call, Some(exact_reply));
            assert!(!pending.progress(clock, &mut targets, &mut execute).unwrap());
            assert_eq!(pending.phase, OrdinaryStartPhase::CloseExpiredReply);
            assert_eq!(pending.pending_call, None);
            assert_eq!(
                pending.progress(clock, &mut targets, &mut execute),
                Err(KernelCallError::NonCanonicalSuccess)
            );
            assert_eq!(pending.pending_call, Some(exact_close));
            assert_eq!(pending.phase, OrdinaryStartPhase::CloseExpiredReply);
            assert!(pending.progress(clock, &mut targets, &mut execute).unwrap());
            assert_eq!(pending.pending_call, None);
            assert_eq!((pending.permit, pending.reply), (permit, reply));
            assert!(calls.is_empty());
        }
    }

    #[test]
    fn known_target_outcome_survives_unknown_permit_close_and_exact_stale_retry() {
        let permit =
            shared::kernel_abi::RawHandle::new(30, 3, shared::kernel_abi::HandleType::StartPermit)
                .unwrap();
        let reply =
            shared::kernel_abi::RawHandle::new(31, 3, shared::kernel_abi::HandleType::Reply).unwrap();
        let clock = pm_boot_clock_handle();
        let epoch = clock.decode().unwrap().generation;
        for (status, outcome, detail) in [
            (
                StartOrdinaryStatus::Started,
                shared::kernel_abi::START_COMMIT_OUTCOME_STARTED,
                4,
            ),
            (
                StartOrdinaryStatus::TargetFailed,
                shared::kernel_abi::START_COMMIT_OUTCOME_TARGET_FAILED,
                KernelStatus::DeadlineExceeded as u64,
            ),
        ] {
            let mut targets = [None; ORDINARY_RECLAIM_TARGET_CAPACITY];
            let mut pending =
                ordinary_start_pending_at_commit(permit, reply, clock, epoch, &mut targets);
            let deadline = AbsoluteDeadline::new(100 + PM_BOOT_REQUEST_WINDOW_TICKS, epoch);
            let exact_close = TrapCall::close_start_permit(permit).unwrap();
            let exact_reply = TrapCall::reply_commit(
                reply,
                KernelStatus::Success as u32,
                [status as u64, if status == StartOrdinaryStatus::Started { 9 } else { 0 }],
                shared::kernel_abi::RawHandle::INVALID,
                0,
            )
            .unwrap();
            let mut calls = VecDeque::from([
                (
                    TrapCall::clock_now(clock).unwrap(),
                    clock_result(100, epoch),
                ),
                (
                    TrapCall::start_commit(permit, deadline).unwrap(),
                    KernelCallSuccess::from_result_words([
                        KernelStatus::Success as u64,
                        outcome,
                        9,
                        detail,
                    ]),
                ),
                (
                    exact_close,
                    KernelCallSuccess::from_result_words([KernelStatus::Success as u64, 1, 0, 0]),
                ),
                (
                    exact_close,
                    KernelCallSuccess::from_result_words([KernelStatus::StaleHandle as u64, 1, 0, 0]),
                ),
                (
                    exact_close,
                    KernelCallSuccess::from_result_words([KernelStatus::StaleHandle as u64, 0, 0, 0]),
                ),
                (
                    exact_reply,
                    KernelCallSuccess::from_result_words([KernelStatus::Success as u64, 0, 0, 0]),
                ),
            ]);
            if status == StartOrdinaryStatus::TargetFailed {
                calls.insert(
                    5,
                    (
                        TrapCall::close_namespace(pending.namespace).unwrap(),
                        KernelCallSuccess::from_result_words([KernelStatus::Success as u64, 0, 0, 0]),
                    ),
                );
            }
            let mut execute = |call| {
                let (expected, result) = calls.pop_front().expect("original target/Close/Reply call");
                assert_eq!(call, expected);
                result
            };
            assert!(!pending.progress(clock, &mut targets, &mut execute).unwrap());
            assert_eq!(pending.phase, OrdinaryStartPhase::Close(status));
            assert_eq!(
                pending.progress(clock, &mut targets, &mut execute),
                Err(KernelCallError::NonCanonicalSuccess)
            );
            assert_eq!(pending.pending_call, Some(exact_close));
            assert_eq!(pending.phase, OrdinaryStartPhase::Close(status));
            assert_eq!(
                pending.progress(clock, &mut targets, &mut execute),
                Err(KernelCallError::NonCanonicalFailure(
                    KernelStatus::StaleHandle
                ))
            );
            assert_eq!(pending.pending_call, Some(exact_close));
            assert_eq!(pending.phase, OrdinaryStartPhase::Close(status));
            assert!(!pending.progress(clock, &mut targets, &mut execute).unwrap());
            assert_eq!(pending.pending_call, None);
            if status == StartOrdinaryStatus::TargetFailed {
                assert_eq!(pending.phase, OrdinaryStartPhase::CloseNamespace(status));
                assert!(!pending.progress(clock, &mut targets, &mut execute).unwrap());
            }
            assert_eq!(pending.phase, OrdinaryStartPhase::Reply(status));
            assert_eq!((pending.permit, pending.reply), (permit, reply));
            assert!(pending.progress(clock, &mut targets, &mut execute).unwrap());
            assert_eq!(pending.pending_call, None);
            assert!(calls.is_empty());
        }
    }

    #[test]
    fn ordinary_start_pending_closes_same_permit_then_replies_with_scalar_result() {
        let permit =
            shared::kernel_abi::RawHandle::new(30, 3, shared::kernel_abi::HandleType::StartPermit)
                .unwrap();
        let reply =
            shared::kernel_abi::RawHandle::new(31, 3, shared::kernel_abi::HandleType::Reply)
                .unwrap();
        let clock = pm_boot_clock_handle();
        let ticks = 100;
        let epoch = clock.decode().unwrap().generation;
        let deadline = AbsoluteDeadline::new(ticks + PM_BOOT_REQUEST_WINDOW_TICKS, epoch);
        let mut targets = [None; ORDINARY_RECLAIM_TARGET_CAPACITY];
        let mut pending = test_pending(permit, reply, epoch);
        let process_self_descriptor = shared::kernel_abi::RawHandle::new(
            42, 3, shared::kernel_abi::HandleType::Buffer,
        ).unwrap();
        let namespace_descriptor = shared::kernel_abi::RawHandle::new(
            43, 3, shared::kernel_abi::HandleType::Buffer,
        ).unwrap();
        let process_self = shared::system_boot::pm_process_self_handle();
        let mut calls = VecDeque::from([
            (
                TrapCall::clock_now(clock).unwrap(),
                clock_result(ticks, epoch),
            ),
            (
                TrapCall::wait_start_permit(
                    permit,
                    START_PERMIT_READY_COMMIT_ELIGIBLE | START_PERMIT_READY_TERMINAL,
                    0,
                    ordinary_poll_deadline(ticks, epoch),
                )
                .unwrap(),
                commit_eligible(5),
            ),
            (
                TrapCall::clock_now(clock).unwrap(),
                clock_result(ticks, epoch),
            ),
            (
                TrapCall::acquire_start_target_process(permit, deadline).unwrap(),
                acquired_target(6),
            ),
            (
                TrapCall::snapshot_control_buffer(
                    process_self,
                    ordinary_start_receive_va(),
                    shared::namespace::PROCESS_SELF_STAGE_DESCRIPTOR_BYTES as u64,
                    pending.plan.deadline(),
                ).unwrap(),
                Ok(KernelCallSuccess {
                    words: [process_self_descriptor.raw(), shared::namespace::PROCESS_SELF_STAGE_DESCRIPTOR_BYTES as u64, 0],
                }),
            ),
            (
                TrapCall::start_stage_process_self(
                    permit,
                    process_self_descriptor,
                    pending.plan.deadline(),
                ).unwrap(),
                Ok(KernelCallSuccess { words: [1, 0, 0] }),
            ),
            (TrapCall::close_control_buffer(process_self_descriptor).unwrap(), empty()),
            (
                TrapCall::snapshot_control_buffer(
                    process_self,
                    ordinary_start_receive_va(),
                    shared::namespace::STAGE_NAMESPACE_DESCRIPTOR_BYTES as u64,
                    pending.plan.deadline(),
                ).unwrap(),
                Ok(KernelCallSuccess {
                    words: [namespace_descriptor.raw(), shared::namespace::STAGE_NAMESPACE_DESCRIPTOR_BYTES as u64, 0],
                }),
            ),
            (
                TrapCall::start_stage_handles(
                    permit,
                    namespace_descriptor,
                    (1 + pending.plan.moved_extra_count()) as u8,
                    pending.plan.deadline(),
                ).unwrap(),
                Ok(KernelCallSuccess { words: [2, 0, 0] }),
            ),
            (TrapCall::close_control_buffer(namespace_descriptor).unwrap(), empty()),
            (
                TrapCall::clock_now(clock).unwrap(),
                clock_result(ticks, epoch),
            ),
            (
                TrapCall::start_commit(permit, deadline).unwrap(),
                Ok(KernelCallSuccess {
                    words: [shared::kernel_abi::START_COMMIT_OUTCOME_STARTED, 6, 5],
                }),
            ),
            (TrapCall::close_start_permit(permit).unwrap(), empty()),
            (
                TrapCall::reply_commit(
                    reply,
                    StartOrdinaryStatus::Started as u32,
                    [0, 6],
                    shared::kernel_abi::RawHandle::INVALID,
                    0,
                )
                .unwrap(),
                empty(),
            ),
        ]);
        let mut execute = |call| {
            let (expected, result) = calls.pop_front().expect("queued call");
            assert_eq!(call, expected);
            result
        };
        for complete in [false, false, false, false, false, false, false, false, false, false, true] {
            assert_eq!(
                pending.progress(clock, &mut targets, &mut execute).unwrap(),
                complete
            );
        }
        assert!(calls.is_empty());

        // Kernel Stage returns the cumulative hidden-table count, not an empty result.
        // Malformed/unknown results keep this exact Stage tuple and source custody.
        for (phase, expected_count, descriptor, call, after) in [
            (OrdinaryStartPhase::StageSelf, 1, process_self_descriptor,
                TrapCall::start_stage_process_self(permit, process_self_descriptor, pending.plan.deadline()).unwrap(),
                OrdinaryStartPhase::CloseStageSelfDescriptor { staged: true }),
            (OrdinaryStartPhase::StageNamespace, 2, namespace_descriptor,
                TrapCall::start_stage_handles(
                    permit,
                    namespace_descriptor,
                    (1 + pending.plan.moved_extra_count()) as u8,
                    pending.plan.deadline(),
                ).unwrap(),
                OrdinaryStartPhase::CloseStageNamespaceDescriptor { staged: true }),
        ] {
            let mut cursor = test_pending(permit, reply, epoch);
            cursor.phase = phase;
            cursor.stage_descriptor = Some(descriptor);
            cursor.pending_call = Some(call);
            for words in [[0, 0, 0], [3 - expected_count, 0, 0], [3, 0, 0],
                [expected_count, 1, 0], [expected_count, 0, 1]] {
                assert_eq!(cursor.progress(clock, &mut targets, &mut |actual| {
                    assert_eq!(actual, call);
                    Ok(KernelCallSuccess { words })
                }), Err(KernelCallError::NonCanonicalSuccess));
                assert_eq!(cursor.phase, phase);
                assert_eq!(cursor.pending_call, Some(call));
                assert_eq!(cursor.stage_descriptor, Some(descriptor));
                assert!(cursor.namespace_in_source);
            }
            assert_eq!(cursor.progress(clock, &mut targets, &mut |actual| {
                assert_eq!(actual, call);
                KernelCallSuccess::from_result_words([u64::MAX, 0, 0, 0])
            }), Err(KernelCallError::UnknownKernelStatus(u64::MAX)));
            assert_eq!(cursor.phase, phase);
            assert_eq!(cursor.pending_call, Some(call));
            assert!(cursor.namespace_in_source);
            assert!(!cursor.progress(clock, &mut targets, &mut |actual| {
                assert_eq!(actual, call);
                Ok(KernelCallSuccess { words: [expected_count, 0, 0] })
            }).unwrap());
            assert_eq!(cursor.phase, after);
            assert_eq!(cursor.pending_call, None);
            assert_eq!(cursor.stage_descriptor, Some(descriptor));
            assert_eq!(cursor.namespace_in_source, expected_count == 1);
        }
    }

    #[test]
    fn ordinary_start_stage_self_failure_aborts_before_closing_owned_namespace() {
        let permit = shared::kernel_abi::RawHandle::new(
            30, 3, shared::kernel_abi::HandleType::StartPermit,
        ).unwrap();
        let reply = shared::kernel_abi::RawHandle::new(
            31, 3, shared::kernel_abi::HandleType::Reply,
        ).unwrap();
        let clock = pm_boot_clock_handle();
        let epoch = clock.decode().unwrap().generation;
        let ticks = 100;
        let deadline = AbsoluteDeadline::new(ticks + PM_BOOT_REQUEST_WINDOW_TICKS, epoch);
        let process_self_descriptor = shared::kernel_abi::RawHandle::new(
            42, 3, shared::kernel_abi::HandleType::Buffer,
        ).unwrap();
        let process_self = shared::system_boot::pm_process_self_handle();
        let namespace = test_pending(permit, reply, epoch).namespace;
        let mut targets = [None; ORDINARY_RECLAIM_TARGET_CAPACITY];
        let mut pending = test_pending(permit, reply, epoch);
        let mut calls = VecDeque::from([
            (
                TrapCall::clock_now(clock).unwrap(),
                clock_result(ticks, epoch),
            ),
            (
                TrapCall::wait_start_permit(
                    permit,
                    START_PERMIT_READY_COMMIT_ELIGIBLE | START_PERMIT_READY_TERMINAL,
                    0,
                    ordinary_poll_deadline(ticks, epoch),
                ).unwrap(),
                commit_eligible(6),
            ),
            (
                TrapCall::clock_now(clock).unwrap(),
                clock_result(ticks, epoch),
            ),
            (
                TrapCall::acquire_start_target_process(permit, deadline).unwrap(),
                acquired_target(7),
            ),
            (
                TrapCall::snapshot_control_buffer(
                    process_self,
                    ordinary_start_receive_va(),
                    shared::namespace::PROCESS_SELF_STAGE_DESCRIPTOR_BYTES as u64,
                    pending.plan.deadline(),
                ).unwrap(),
                Ok(KernelCallSuccess {
                    words: [process_self_descriptor.raw(), shared::namespace::PROCESS_SELF_STAGE_DESCRIPTOR_BYTES as u64, 0],
                }),
            ),
            (
                TrapCall::start_stage_process_self(
                    permit,
                    process_self_descriptor,
                    pending.plan.deadline(),
                ).unwrap(),
                Err(KernelCallError::Kernel(KernelStatus::OperationDenied)),
            ),
            (TrapCall::close_control_buffer(process_self_descriptor).unwrap(), empty()),
            (TrapCall::close_start_permit(permit).unwrap(), empty()),
            (TrapCall::close_namespace(namespace).unwrap(), empty()),
            (
                TrapCall::reply_commit(
                    reply,
                    KernelStatus::Success as u32,
                    [StartOrdinaryStatus::TargetFailed as u64, 0],
                    shared::kernel_abi::RawHandle::INVALID,
                    0,
                ).unwrap(),
                empty(),
            ),
        ]);
        let mut execute = |call| {
            let (expected, result) = calls.pop_front().expect("exact failed stage cursor call");
            assert_eq!(call, expected);
            result
        };
        for _ in 0..3 {
            assert!(!pending.progress(clock, &mut targets, &mut execute).unwrap());
        }
        assert_eq!(
            pending.progress(clock, &mut targets, &mut execute),
            Err(KernelCallError::Kernel(KernelStatus::OperationDenied))
        );
        assert!(pending.namespace_in_source);
        assert!(!pending.progress(clock, &mut targets, &mut execute).unwrap());
        assert!(!pending.progress(clock, &mut targets, &mut execute).unwrap());
        assert!(!pending.progress(clock, &mut targets, &mut execute).unwrap());
        assert!(!pending.namespace_in_source);
        assert!(pending.progress(clock, &mut targets, &mut execute).unwrap());
        assert!(!pending.namespace_in_source);
        assert!(calls.is_empty());
    }
}

#[cfg(test)]
mod ordinary_custody_tests {
    use super::*;
    use runtime_native::trap::StartTargetProcessResult;
    use shared::kernel_abi::{pack_wait_observation, HandleType, RawHandle};
    use std::collections::VecDeque;

    #[test]
    fn failed_initial_tuple_keeps_unknown_extra_close_before_reply() {
        let permit = RawHandle::new(20, 1, HandleType::StartPermit).unwrap();
        let reply = RawHandle::new(21, 1, HandleType::Reply).unwrap();
        let source = RawHandle::new(22, 1, HandleType::ByteSource).unwrap();
        let mut pending = test_pending(permit, reply, 1);
        pending.plan = pending.plan.with_initial_handles(&[
            shared::namespace::InitialHandleSpec::new(2, HandleType::ByteSource, 3).unwrap(),
        ]).unwrap();
        pending.extras[0] = source;
        pending.phase = OrdinaryStartPhase::CloseNamespace(StartOrdinaryStatus::TargetFailed);
        let mut targets = [None; 1];
        let namespace_close = TrapCall::close_initial_handle(pending.namespace).unwrap();
        assert_eq!(pending.progress(clock(), &mut targets, &mut |call| {
            assert_eq!(call, namespace_close);
            success([0; 3])
        }), Ok(false));
        let extra_close = TrapCall::close_initial_handle(source).unwrap();
        assert!(pending.progress(clock(), &mut targets, &mut |call| {
            assert_eq!(call, extra_close);
            Err(KernelCallError::NonCanonicalSuccess)
        }).is_err());
        assert_eq!(pending.pending_call, Some(extra_close));
        assert!(pending.namespace_in_source);
        assert_eq!(pending.progress(clock(), &mut targets, &mut |call| {
            assert_eq!(call, extra_close);
            success([0; 3])
        }), Ok(false));
        assert_eq!(pending.phase, OrdinaryStartPhase::Reply(StartOrdinaryStatus::TargetFailed));
        assert!(!pending.namespace_in_source);
    }

    type ExpectedCall = (TrapCall, Result<KernelCallSuccess, KernelCallError>);

    fn raw(kind: HandleType, slot: u32, generation: u32) -> RawHandle {
        RawHandle::new(slot, generation, kind).unwrap()
    }

    fn clock() -> RawHandle {
        raw(HandleType::Clock, 1, 1)
    }

    fn deadline(ticks: u64, epoch: u32) -> AbsoluteDeadline {
        AbsoluteDeadline::new(ticks + PM_BOOT_REQUEST_WINDOW_TICKS, epoch)
    }

    fn poll_deadline(ticks: u64, epoch: u32) -> AbsoluteDeadline {
        AbsoluteDeadline::new(ticks + ORDINARY_RECLAIM_POLL_TICKS, epoch)
    }

    fn success(words: [u64; 3]) -> Result<KernelCallSuccess, KernelCallError> {
        Ok(KernelCallSuccess { words })
    }

    fn now(ticks: u64, epoch: u32) -> ExpectedCall {
        (
            TrapCall::clock_now(clock()).unwrap(),
            success([ticks, u64::from(epoch), 0]),
        )
    }

    fn step(
        pending: &mut OrdinaryStartPending,
        targets: &mut [Option<StartTargetProcessResult>],
        calls: &mut VecDeque<ExpectedCall>,
    ) -> Result<bool, KernelCallError> {
        pending.progress(clock(), targets, &mut |call| {
            let (expected, result) = calls
                .pop_front()
                .expect("only the queued original phase may run");
            assert_eq!(call, expected);
            result
        })
    }

    fn waiting_target(
        permit: RawHandle,
        reply: RawHandle,
        terminal: bool,
        targets: &mut [Option<StartTargetProcessResult>],
    ) -> OrdinaryStartPending {
        let mut pending = test_pending(permit, reply, 1);
        let readiness = if terminal {
            START_PERMIT_READY_TERMINAL
        } else {
            START_PERMIT_READY_COMMIT_ELIGIBLE
        };
        let mut calls = VecDeque::from([
            now(100, 1),
            (
                TrapCall::wait_start_permit(
                    permit,
                    START_PERMIT_READY_COMMIT_ELIGIBLE | START_PERMIT_READY_TERMINAL,
                    0,
                    poll_deadline(100, 1),
                )
                .unwrap(),
                success([0, 3, pack_wait_observation(0, readiness)]),
            ),
        ]);
        assert_eq!(step(&mut pending, targets, &mut calls), Ok(false));
        assert!(calls.is_empty());
        assert_eq!(pending.phase, OrdinaryStartPhase::Acquire { terminal });
        pending
    }

    fn stage_calls(
        pending: &OrdinaryStartPending,
        process_self_descriptor: RawHandle,
        namespace_descriptor: RawHandle,
    ) -> Vec<ExpectedCall> {
        let process_self = shared::system_boot::pm_process_self_handle();
        let plan_deadline = pending.plan.deadline();
        vec![
            (
                TrapCall::snapshot_control_buffer(
                    process_self,
                    ordinary_start_receive_va(),
                    shared::namespace::PROCESS_SELF_STAGE_DESCRIPTOR_BYTES as u64,
                    plan_deadline,
                )
                .unwrap(),
                success([
                    process_self_descriptor.raw(),
                    shared::namespace::PROCESS_SELF_STAGE_DESCRIPTOR_BYTES as u64,
                    0,
                ]),
            ),
            (
                TrapCall::start_stage_process_self(
                    pending.permit,
                    process_self_descriptor,
                    plan_deadline,
                )
                .unwrap(),
                success([1, 0, 0]),
            ),
            (
                TrapCall::close_control_buffer(process_self_descriptor).unwrap(),
                success([0; 3]),
            ),
            (
                TrapCall::snapshot_control_buffer(
                    process_self,
                    ordinary_start_receive_va(),
                    shared::namespace::STAGE_NAMESPACE_DESCRIPTOR_BYTES as u64,
                    plan_deadline,
                )
                .unwrap(),
                success([
                    namespace_descriptor.raw(),
                    shared::namespace::STAGE_NAMESPACE_DESCRIPTOR_BYTES as u64,
                    0,
                ]),
            ),
            (
                TrapCall::start_stage_handles(
                    pending.permit,
                    namespace_descriptor,
                    (1 + pending.plan.moved_extra_count()) as u8,
                    plan_deadline,
                )
                .unwrap(),
                success([2, 0, 0]),
            ),
            (
                TrapCall::close_control_buffer(namespace_descriptor).unwrap(),
                success([0; 3]),
            ),
        ]
    }

    #[test]
    fn targets_survive_two_requests_permit_close_and_reply_completion() {
        let mut targets = [None; ORDINARY_RECLAIM_TARGET_CAPACITY];
        for (index, status) in [
            StartOrdinaryStatus::Started,
            StartOrdinaryStatus::TargetFailed,
        ]
        .into_iter()
        .enumerate()
        {
            let permit = raw(HandleType::StartPermit, 30, 3 + index as u32);
            let reply = raw(HandleType::Reply, 31, 3 + index as u32);
            let target = raw(HandleType::Process, 20 + index as u32, 2);
            let epoch = 9 + index as u64;
            let mut pending = waiting_target(permit, reply, false, &mut targets);
            let commit = match status {
                StartOrdinaryStatus::Started => {
                    [shared::kernel_abi::START_COMMIT_OUTCOME_STARTED, epoch, 7]
                }
                _ => [
                    shared::kernel_abi::START_COMMIT_OUTCOME_TARGET_FAILED,
                    epoch,
                    KernelStatus::Cancelled as u64,
                ],
            };
            let process_self_descriptor = raw(HandleType::Buffer, 42, 3);
            let namespace_descriptor = raw(HandleType::Buffer, 43, 3);
            let mut calls = VecDeque::from([
                now(101, 1),
                (
                    TrapCall::acquire_start_target_process(permit, deadline(101, 1)).unwrap(),
                    success([target.raw(), epoch, 0]),
                ),
            ]);
            calls.extend(stage_calls(
                &pending,
                process_self_descriptor,
                namespace_descriptor,
            ));
            calls.extend([
                now(102, 1),
                (
                    TrapCall::start_commit(permit, deadline(102, 1)).unwrap(),
                    success(commit),
                ),
                (
                    TrapCall::close_start_permit(permit).unwrap(),
                    success([0; 3]),
                ),
            ]);
            if status == StartOrdinaryStatus::TargetFailed {
                calls.push_back((
                    TrapCall::close_namespace(pending.namespace).unwrap(),
                    success([0; 3]),
                ));
            }
            calls.push_back((
                TrapCall::reply_commit(
                    reply,
                    KernelStatus::Success as u32,
                    [status as u64, if status == StartOrdinaryStatus::Started { epoch } else { 0 }],
                    RawHandle::INVALID,
                    0,
                )
                .unwrap(),
                success([0; 3]),
            ));
            for _ in 0..(9 + usize::from(status == StartOrdinaryStatus::TargetFailed)) {
                assert_eq!(step(&mut pending, &mut targets, &mut calls), Ok(false));
                assert_eq!(targets[index].unwrap().process(), target);
                assert_eq!(targets[index].unwrap().lifecycle_epoch(), epoch);
                assert_eq!(targets.iter().flatten().count(), index + 1);
            }
            assert_eq!(step(&mut pending, &mut targets, &mut calls), Ok(true));
            assert_eq!(targets[index].unwrap().process(), target);
            assert_eq!(targets[index].unwrap().lifecycle_epoch(), epoch);
            assert_eq!(targets.iter().flatten().count(), index + 1);
            assert!(calls.is_empty());
            assert_eq!(
                targets[0].unwrap().process(),
                raw(HandleType::Process, 20, 2)
            );
        }
    }

    #[test]
    fn unknown_acquire_holds_exact_call_until_one_target_is_retained() {
        let permit = raw(HandleType::StartPermit, 30, 3);
        let reply = raw(HandleType::Reply, 31, 3);
        let target = raw(HandleType::Process, 20, 2);
        let mut targets = [None; ORDINARY_RECLAIM_TARGET_CAPACITY];
        let mut pending = waiting_target(permit, reply, false, &mut targets);
        let acquire = TrapCall::acquire_start_target_process(permit, deadline(101, 1)).unwrap();
        let process_self_descriptor = raw(HandleType::Buffer, 42, 3);
        let namespace_descriptor = raw(HandleType::Buffer, 43, 3);
        let mut calls = VecDeque::from([
            now(101, 1),
            (acquire, Err(KernelCallError::NonCanonicalSuccess)),
            (
                acquire,
                Err(KernelCallError::NonCanonicalFailure(
                    KernelStatus::OperationDenied,
                )),
            ),
            (acquire, success([target.raw(), 9, 0])),
        ]);
        calls.extend(stage_calls(
            &pending,
            process_self_descriptor,
            namespace_descriptor,
        ));
        for error in [
            KernelCallError::NonCanonicalSuccess,
            KernelCallError::NonCanonicalFailure(KernelStatus::OperationDenied),
        ] {
            assert_eq!(step(&mut pending, &mut targets, &mut calls), Err(error));
            assert_eq!(pending.pending_call, Some(acquire));
            assert_eq!(
                pending.phase,
                OrdinaryStartPhase::Acquire { terminal: false }
            );
            assert_eq!((pending.permit, pending.reply), (permit, reply));
            assert!(targets.iter().all(Option::is_none));
        }
        assert_eq!(step(&mut pending, &mut targets, &mut calls), Ok(false));
        assert_eq!(pending.pending_call, None);
        assert_eq!(pending.phase, OrdinaryStartPhase::SnapshotStageSelf);
        for _ in 0..6 {
            assert_eq!(step(&mut pending, &mut targets, &mut calls), Ok(false));
        }
        assert_eq!(
            pending.phase,
            OrdinaryStartPhase::Commit {
                target_retained: true
            }
        );
        assert_eq!(targets.iter().flatten().count(), 1);
        assert_eq!(targets[0].unwrap().process(), target);
        assert!(calls.is_empty());
    }

    #[test]
    fn known_no_effect_acquire_and_local_capacity_preserve_pending_custody() {
        let permit = raw(HandleType::StartPermit, 30, 3);
        let reply = raw(HandleType::Reply, 31, 3);
        for status in [
            KernelStatus::DeadlineExceeded,
            KernelStatus::ClockEpochMismatch,
            KernelStatus::HandleTableFull,
        ] {
            let mut targets = [None; ORDINARY_RECLAIM_TARGET_CAPACITY];
            let mut pending = waiting_target(permit, reply, false, &mut targets);
            let process_self_descriptor = raw(HandleType::Buffer, 42, 3);
            let namespace_descriptor = raw(HandleType::Buffer, 43, 3);
            let mut calls = VecDeque::from([
                now(101, 1),
                (
                    TrapCall::acquire_start_target_process(permit, deadline(101, 1)).unwrap(),
                    Err(KernelCallError::Kernel(status)),
                ),
                now(102, 1),
                (
                    TrapCall::acquire_start_target_process(permit, deadline(102, 1)).unwrap(),
                    success([raw(HandleType::Process, 20, 2).raw(), 9, 0]),
                ),
            ]);
            calls.extend(stage_calls(
                &pending,
                process_self_descriptor,
                namespace_descriptor,
            ));
            assert_eq!(
                step(&mut pending, &mut targets, &mut calls),
                Err(KernelCallError::Kernel(status))
            );
            assert_eq!(pending.pending_call, None);
            assert_eq!(
                pending.phase,
                OrdinaryStartPhase::Acquire { terminal: false }
            );
            assert_eq!((pending.permit, pending.reply), (permit, reply));
            assert!(targets.iter().all(Option::is_none));
            assert_eq!(step(&mut pending, &mut targets, &mut calls), Ok(false));
            for _ in 0..6 {
                assert_eq!(step(&mut pending, &mut targets, &mut calls), Ok(false));
            }
            assert_eq!(
                pending.phase,
                OrdinaryStartPhase::Commit {
                    target_retained: true
                }
            );
            assert_eq!(targets.iter().flatten().count(), 1);
            assert!(calls.is_empty());
        }
        // These are SDK observations for the local bound check, not manufactured kernel grants.
        let mut targets = core::array::from_fn::<_, ORDINARY_RECLAIM_TARGET_CAPACITY, _>(|index| {
            Some(
                StartTargetProcessResult::from_call_success(
                    success([raw(HandleType::Process, index as u32, 2).raw(), 9, 0]).unwrap(),
                )
                .unwrap(),
            )
        });
        let before = targets;
        let mut pending = waiting_target(permit, reply, false, &mut targets);
        let mut calls = VecDeque::new();
        assert_eq!(
            step(&mut pending, &mut targets, &mut calls),
            Err(KernelCallError::Kernel(KernelStatus::HandleTableFull))
        );
        assert_eq!(targets, before);
        assert_eq!(pending.pending_call, None);
        assert_eq!((pending.permit, pending.reply), (permit, reply));
        // Full cache can still recognize the terminal permit's exact original cached observation.
        let mut pending = waiting_target(permit, reply, true, &mut targets);
        let saved = targets[0].unwrap();
        let mut calls = VecDeque::from([
            now(101, 1),
            (
                TrapCall::acquire_start_target_process(permit, deadline(101, 1)).unwrap(),
                success([saved.process().raw(), saved.lifecycle_epoch(), 0]),
            ),
        ]);
        assert_eq!(step(&mut pending, &mut targets, &mut calls), Ok(false));
        assert_eq!(targets, before);
        assert!(calls.is_empty());
    }

    #[test]
    fn missing_target_requires_terminal_wait_and_typed_failure_never_started() {
        let permit = raw(HandleType::StartPermit, 30, 3);
        let reply = raw(HandleType::Reply, 31, 3);
        for status in [KernelStatus::OperationDenied, KernelStatus::ProcessExiting] {
            let mut targets = [None; ORDINARY_RECLAIM_TARGET_CAPACITY];
            let mut pending = waiting_target(permit, reply, false, &mut targets);
            let acquire = TrapCall::acquire_start_target_process(permit, deadline(101, 1)).unwrap();
            let mut calls =
                VecDeque::from([now(101, 1), (acquire, Err(KernelCallError::Kernel(status)))]);
            assert_eq!(
                step(&mut pending, &mut targets, &mut calls),
                Err(KernelCallError::Kernel(status))
            );
            assert_eq!(
                pending.phase,
                OrdinaryStartPhase::Acquire { terminal: false }
            );
            assert_eq!(pending.pending_call, Some(acquire));
            assert!(calls.is_empty());

            for started in [false, true] {
                let mut targets = [None; ORDINARY_RECLAIM_TARGET_CAPACITY];
                let mut pending = waiting_target(permit, reply, true, &mut targets);
                let commit = TrapCall::start_commit(permit, deadline(102, 1)).unwrap();
                let result = if started {
                    [shared::kernel_abi::START_COMMIT_OUTCOME_STARTED, 9, 7]
                } else {
                    [
                        shared::kernel_abi::START_COMMIT_OUTCOME_TARGET_FAILED,
                        9,
                        KernelStatus::Cancelled as u64,
                    ]
                };
                let mut calls = VecDeque::from([
                    now(101, 1),
                    (acquire, Err(KernelCallError::Kernel(status))),
                    now(102, 1),
                    (commit, success(result)),
                ]);
                assert_eq!(step(&mut pending, &mut targets, &mut calls), Ok(false));
                assert_eq!(
                    pending.phase,
                    OrdinaryStartPhase::Commit {
                        target_retained: false
                    }
                );
                if started {
                    assert_eq!(
                        step(&mut pending, &mut targets, &mut calls),
                        Err(KernelCallError::NonCanonicalSuccess)
                    );
                    assert_eq!(pending.pending_call, Some(commit));
                    assert_eq!(
                        pending.phase,
                        OrdinaryStartPhase::Commit {
                            target_retained: false
                        }
                    );
                    calls.push_back((commit, success(result)));
                    assert_eq!(
                        step(&mut pending, &mut targets, &mut calls),
                        Err(KernelCallError::NonCanonicalSuccess)
                    );
                } else {
                    assert_eq!(step(&mut pending, &mut targets, &mut calls), Ok(false));
                    assert_eq!(
                        pending.phase,
                        OrdinaryStartPhase::Close(StartOrdinaryStatus::TargetFailed)
                    );
                }
                assert_eq!((pending.permit, pending.reply), (permit, reply));
                assert!(targets.iter().all(Option::is_none));
                assert!(calls.is_empty());
            }
        }
    }
}

#[cfg(test)]
mod ordinary_discovery_tests {
    use super::*;
    use runtime_native::trap::StartTargetProcessResult;
    use shared::kernel_abi::{HandleType, RawHandle};

    fn observation(slot: u32, epoch: u64) -> StartTargetProcessResult {
        StartTargetProcessResult::from_call_success(KernelCallSuccess {
            words: [
                RawHandle::new(slot, 3, HandleType::Process).unwrap().raw(),
                epoch,
                0,
            ],
        })
        .unwrap()
    }

    fn reply(cursor_word: u64, target: Option<StartTargetProcessResult>) -> KernelCallSuccess {
        KernelCallSuccess {
            words: [
                cursor_word,
                target.map_or(0, |t| t.process().raw()),
                target.map_or(0, |t| t.lifecycle_epoch()),
            ],
        }
    }

    fn deadline() -> AbsoluteDeadline {
        AbsoluteDeadline::new(101, 1)
    }

    #[test]
    fn discovery_saves_before_next_and_deduplicates_the_existing_acquire_observation() {
        let first = observation(20, 7);
        let second = observation(21, 8);
        // These are SDK protocol observations, not grants manufactured in a Kernel table.
        let mut targets = [Some(first), None];
        let mut discovery = OrdinaryReclaimDiscovery {
            cursor: 7,
            ..Default::default()
        };
        discovery
            .progress(&mut targets, deadline, &mut |call| {
                assert_eq!(
                    call,
                    TrapCall::pm_discover_reclaim_target(7, deadline()).unwrap()
                );
                Ok(reply(37, Some(first)))
            })
            .unwrap();
        assert_eq!(targets, [Some(first), None]);
        assert_eq!((discovery.cursor, discovery.pending_call), (8, None));
        discovery
            .progress(&mut targets, deadline, &mut |call| {
                assert_eq!(
                    call,
                    TrapCall::pm_discover_reclaim_target(8, deadline()).unwrap()
                );
                Ok(reply(41, Some(second)))
            })
            .unwrap();
        assert_eq!(targets, [Some(first), Some(second)]);
        assert_eq!((discovery.cursor, discovery.pending_call), (9, None));
        discovery
            .progress(
                &mut targets,
                || panic!("local full must not read Clock"),
                &mut |_| panic!("local full must not issue a fresh discovery"),
            )
            .unwrap();
        assert_eq!((discovery.cursor, discovery.pending_call), (9, None));
        // An already uncertain attempt precedes capacity. It may replay a retained target,
        // but an unexpected fresh success must never overwrite a target or advance.
        let call = TrapCall::pm_discover_reclaim_target(9, deadline()).unwrap();
        discovery.pending_call = Some(call);
        assert_eq!(
            discovery.progress(&mut targets, || panic!("exact retry"), &mut |actual| {
                assert_eq!(actual, call);
                Ok(reply(45, Some(observation(22, 9))))
            }),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        assert_eq!(targets, [Some(first), Some(second)]);
        assert_eq!((discovery.cursor, discovery.pending_call), (9, Some(call)));
        discovery
            .progress(&mut targets, || panic!("exact retry"), &mut |actual| {
                assert_eq!(actual, call);
                Ok(reply(45, Some(first)))
            })
            .unwrap();
        assert_eq!(targets, [Some(first), Some(second)]);
        assert_eq!((discovery.cursor, discovery.pending_call), (10, None));
    }

    #[test]
    fn discovery_unknown_and_malformed_next_hold_the_exact_call_and_cursor() {
        let target = observation(20, 7);
        let mut targets = [None; ORDINARY_RECLAIM_TARGET_CAPACITY];
        let mut discovery = OrdinaryReclaimDiscovery {
            cursor: 7,
            ..Default::default()
        };
        let call = TrapCall::pm_discover_reclaim_target(7, deadline()).unwrap();
        let unknown = KernelCallError::UnknownKernelStatus(0xdead);
        assert_eq!(
            discovery.progress(&mut targets, deadline, &mut |actual| {
                assert_eq!(actual, call);
                Err(unknown)
            }),
            Err(unknown)
        );
        for result in [
            Err(KernelCallError::NonCanonicalFailure(
                KernelStatus::DeadlineExceeded,
            )),
            Ok(reply(41, Some(target))),
            Ok(reply(33, Some(target))),
        ] {
            assert!(discovery
                .progress(
                    &mut targets,
                    || panic!("unknown cannot read Clock"),
                    &mut |actual| {
                        assert_eq!(actual, call);
                        result
                    }
                )
                .is_err());
            assert_eq!((discovery.cursor, discovery.pending_call), (7, Some(call)));
            assert!(targets.iter().all(Option::is_none));
        }
        discovery
            .progress(&mut targets, || panic!("exact retry"), &mut |actual| {
                assert_eq!(actual, call);
                Ok(reply(37, Some(target)))
            })
            .unwrap();
        assert_eq!(targets[0], Some(target));
        assert_eq!(targets.iter().flatten().count(), 1);
        assert_eq!((discovery.cursor, discovery.pending_call), (8, None));
    }

    #[test]
    fn discovery_refreshes_only_attempt_errors_and_inner_full_retains_checked_next() {
        let mut targets = [None; ORDINARY_RECLAIM_TARGET_CAPACITY];
        let mut discovery = OrdinaryReclaimDiscovery {
            cursor: 7,
            ..Default::default()
        };
        for (ticks, epoch, status) in [
            (101, 1, KernelStatus::DeadlineExceeded),
            (102, 2, KernelStatus::ClockEpochMismatch),
        ] {
            let attempt = AbsoluteDeadline::new(ticks, epoch);
            assert_eq!(
                discovery.progress(&mut targets, || attempt, &mut |call| {
                    assert_eq!(
                        call,
                        TrapCall::pm_discover_reclaim_target(7, attempt).unwrap()
                    );
                    Err(KernelCallError::Kernel(status))
                }),
                Err(KernelCallError::Kernel(status))
            );
            assert_eq!((discovery.cursor, discovery.pending_call), (7, None));
        }
        discovery
            .progress(&mut targets, deadline, &mut |_| Ok(reply(38, None)))
            .unwrap();
        assert_eq!((discovery.cursor, discovery.pending_call), (8, None));
        assert!(targets.iter().all(Option::is_none));
        let call = TrapCall::pm_discover_reclaim_target(8, deadline()).unwrap();
        assert_eq!(
            discovery.progress(&mut targets, deadline, &mut |_| {
                Err(KernelCallError::Kernel(KernelStatus::HandleTableFull))
            }),
            Err(KernelCallError::Kernel(KernelStatus::HandleTableFull))
        );
        assert_eq!((discovery.cursor, discovery.pending_call), (8, Some(call)));
        discovery
            .progress(
                &mut targets,
                || panic!("outer failure gives no next"),
                &mut |actual| {
                    assert_eq!(actual, call);
                    Ok(reply(40, None))
                },
            )
            .unwrap();
        assert_eq!((discovery.cursor, discovery.pending_call), (9, None));
        discovery
            .progress(&mut targets, deadline, &mut |_| Ok(reply(0, None)))
            .unwrap();
        assert_eq!((discovery.cursor, discovery.pending_call), (0, None));
    }

    #[test]
    fn discovery_rejects_same_raw_different_epoch_without_releasing_the_saved_target() {
        let target = observation(20, 7);
        let mut targets = [Some(target), None];
        let mut discovery = OrdinaryReclaimDiscovery {
            cursor: 7,
            ..Default::default()
        };
        let call = TrapCall::pm_discover_reclaim_target(7, deadline()).unwrap();
        assert_eq!(
            discovery.progress(&mut targets, deadline, &mut |_| {
                Ok(reply(37, Some(observation(20, 8))))
            }),
            Err(KernelCallError::NonCanonicalSuccess)
        );
        assert_eq!(targets, [Some(target), None]);
        assert_eq!((discovery.cursor, discovery.pending_call), (7, Some(call)));
        discovery
            .progress(&mut targets, || panic!("exact retry"), &mut |actual| {
                assert_eq!(actual, call);
                Ok(reply(37, Some(target)))
            })
            .unwrap();
        assert_eq!(targets, [Some(target), None]);
        assert_eq!((discovery.cursor, discovery.pending_call), (8, None));
    }
}

#[cfg(test)]
mod ordinary_reclaim_client_tests {
    use super::*;
    use core::mem::MaybeUninit;
    use scriptos_system_services::pm_ordinary::OrdinaryCompletionJournal;
    use shared::completion_record::COMPLETION_RECORD_BYTES;
    use runtime_native::trap::StartTargetProcessResult;
    use shared::kernel_abi::{
        HandleType, ProcessReclaimBlocker, ProcessReclaimObservation, ProcessReclaimPhase,
        RawHandle,
    };
    use std::cell::Cell;

    fn target(slot: u32, epoch: u64) -> StartTargetProcessResult {
        StartTargetProcessResult::from_call_success(KernelCallSuccess {
            words: [RawHandle::new(slot, 3, HandleType::Process).unwrap().raw(), epoch, 0],
        })
        .unwrap()
    }

    fn projection(
        phase: ProcessReclaimPhase,
        pending: u8,
        blocker: ProcessReclaimBlocker,
        exit: u64,
        sequence: u64,
    ) -> KernelCallSuccess {
        let observation = ProcessReclaimObservation::new(phase, pending, blocker, exit, sequence)
            .expect("test reply must satisfy the public wire projection contract");
        KernelCallSuccess { words: observation.to_result_words() }
    }

    fn attempt(ticks: u64, epoch: u32) -> AbsoluteDeadline {
        AbsoluteDeadline::new(ticks, epoch)
    }

    #[test]
    fn observe_and_progress_are_separate_turns_for_the_same_cached_target() {
        let saved = target(40, 9);
        let targets = [None, Some(saved), None];
        let mut client = OrdinaryReclaimClient::default();
        let mut storage = MaybeUninit::uninit();
        let journal = OrdinaryCompletionJournal::<32>::initialize(&mut storage);
        let mut output = [0; COMPLETION_RECORD_BYTES];
        let observe_deadline = attempt(101, 1);
        let observe = TrapCall::observe_process_reclaim(saved.process(), observe_deadline).unwrap();
        client
            .progress(&targets, journal, 0x4000, &mut output, || Ok(observe_deadline), &mut |call, _| {
                assert_eq!(call, observe);
                Ok(projection(
                    ProcessReclaimPhase::ExitPending,
                    ProcessReclaimObservation::PENDING_ADDRESS_SPACE,
                    ProcessReclaimBlocker::None,
                    77,
                    4,
                ))
            })
            .unwrap();
        assert_eq!(client.cursor(), 0);
        assert_eq!(client.pending_call(), None);
        assert_eq!(client.selected(), Some((1, saved, Some((77, 4)))));

        let progress_deadline = attempt(202, 2);
        let progress = TrapCall::progress_process_reclaim(
            saved.process(), 77, 4, progress_deadline,
        ).unwrap();
        client
            .progress(&targets, journal, 0x4000, &mut output, || Ok(progress_deadline), &mut |call, _| {
                assert_eq!(call, progress);
                Ok(projection(
                    ProcessReclaimPhase::Reclaiming,
                    ProcessReclaimObservation::PENDING_ADDRESS_SPACE,
                    ProcessReclaimBlocker::Pending,
                    77,
                    5,
                ))
            })
            .unwrap();
        assert_eq!(client.selected(), None);
        assert_eq!(client.cursor(), 2);
    }

    #[test]
    fn unknown_and_noncanonical_replay_keep_exact_observe_call_without_reading_clock() {
        let saved = target(41, 10);
        let targets = [Some(saved)];
        let mut client = OrdinaryReclaimClient::default();
        let mut storage = MaybeUninit::uninit();
        let journal = OrdinaryCompletionJournal::<32>::initialize(&mut storage);
        let mut output = [0; COMPLETION_RECORD_BYTES];
        let deadline = attempt(101, 1);
        let exact = TrapCall::observe_process_reclaim(saved.process(), deadline).unwrap();
        let deadline_reads = Cell::new(0);
        let unknown = KernelCallError::UnknownKernelStatus(0xfeed);
        assert_eq!(
            client.progress(
                &targets, journal, 0x4000, &mut output,
                || { deadline_reads.set(deadline_reads.get() + 1); Ok(deadline) },
                &mut |call, _| { assert_eq!(call, exact); Err(unknown) },
            ),
            Err(unknown),
        );
        assert_eq!(deadline_reads.get(), 1);
        for response in [
            Ok(KernelCallSuccess { words: [7, 0, 0] }),
            Err(KernelCallError::NonCanonicalFailure(KernelStatus::DeadlineExceeded)),
        ] {
            assert!(client
                .progress(&targets, journal, 0x4000, &mut output, || panic!("pending exact call must not read Clock"), &mut |call, _| {
                    assert_eq!(call, exact);
                    response
                })
                .is_err());
            assert_eq!(client.pending_call(), Some(exact));
            assert_eq!(client.selected(), Some((0, saved, None)));
            assert_eq!(client.cursor(), 0);
            assert_eq!(deadline_reads.get(), 1);
        }
        client
            .progress(&targets, journal, 0x4000, &mut output, || panic!("exact success replay must not read Clock"), &mut |call, _| {
                assert_eq!(call, exact);
                Ok(projection(
                    ProcessReclaimPhase::ExitPending,
                    ProcessReclaimObservation::PENDING_ADDRESS_SPACE,
                    ProcessReclaimBlocker::None,
                    88,
                    0,
                ))
            })
            .unwrap();
        assert_eq!(client.pending_call(), None);
        assert_eq!(client.selected(), Some((0, saved, Some((88, 0)))));
        assert_eq!(deadline_reads.get(), 1);

        let progress_call = TrapCall::progress_process_reclaim(saved.process(), 88, 0, attempt(202, 2)).unwrap();
        let unknown_progress = KernelCallError::UnknownKernelStatus(0xbeef);
        assert_eq!(
            client.progress(&targets, journal, 0x4000, &mut output, || Ok(attempt(202, 2)), &mut |call, _| {
                assert_eq!(call, progress_call);
                Err(unknown_progress)
            }),
            Err(unknown_progress),
        );
        assert_eq!(client.selected(), Some((0, saved, Some((88, 0)))));
        assert_eq!(client.pending_call(), Some(progress_call));
        for response in [
            Ok(KernelCallSuccess { words: [7, 88, 0] }),
            Err(KernelCallError::NonCanonicalFailure(KernelStatus::DeadlineExceeded)),
        ] {
            assert!(client
                .progress(&targets, journal, 0x4000, &mut output, || panic!("pending exact progress must not read Clock"), &mut |call, _| {
                    assert_eq!(call, progress_call);
                    response
                })
                .is_err());
            assert_eq!(client.selected(), Some((0, saved, Some((88, 0)))));
            assert_eq!(client.pending_call(), Some(progress_call));
            assert_eq!(deadline_reads.get(), 1);
        }
        client
            .progress(&targets, journal, 0x4000, &mut output, || panic!("exact progress replay must not read Clock"), &mut |call, _| {
                assert_eq!(call, progress_call);
                Ok(projection(
                    ProcessReclaimPhase::Reclaiming,
                    ProcessReclaimObservation::PENDING_ADDRESS_SPACE,
                    ProcessReclaimBlocker::Pending,
                    88,
                    1,
                ))
            })
            .unwrap();
        assert_eq!(client.pending_call(), None);
        assert_eq!(client.selected(), None);
        assert_eq!(deadline_reads.get(), 1);
    }

    #[test]
    fn attempt_timeout_and_epoch_mismatch_refresh_only_deadline_for_saved_pair() {
        let saved = target(42, 11);
        let targets = [Some(saved)];
        for (status, old_deadline, fresh_deadline) in [
            (KernelStatus::DeadlineExceeded, attempt(101, 1), attempt(202, 2)),
            (KernelStatus::ClockEpochMismatch, attempt(303, 3), attempt(404, 4)),
        ] {
            let mut client = OrdinaryReclaimClient::default();
        let mut storage = MaybeUninit::uninit();
        let journal = OrdinaryCompletionJournal::<32>::initialize(&mut storage);
        let mut output = [0; COMPLETION_RECORD_BYTES];
            client
                .progress(&targets, journal, 0x4000, &mut output, || Ok(attempt(100, 1)), &mut |call, _| {
                    assert_eq!(call, TrapCall::observe_process_reclaim(saved.process(), attempt(100, 1)).unwrap());
                    Ok(projection(
                        ProcessReclaimPhase::Reclaiming,
                        ProcessReclaimObservation::PENDING_ADDRESS_SPACE,
                        ProcessReclaimBlocker::None,
                        91,
                        17,
                    ))
                })
                .unwrap();
            assert_eq!(client.selected(), Some((0, saved, Some((91, 17)))));

            let expired = TrapCall::progress_process_reclaim(
                saved.process(), 91, 17, old_deadline,
            ).unwrap();
            assert_eq!(
                client.progress(&targets, journal, 0x4000, &mut output, || Ok(old_deadline), &mut |call, _| {
                    assert_eq!(call, expired);
                    Err(KernelCallError::Kernel(status))
                }),
                Err(KernelCallError::Kernel(status)),
            );
            assert_eq!(client.pending_call(), None);
            assert_eq!(client.selected(), Some((0, saved, Some((91, 17)))));

            let refreshed = TrapCall::progress_process_reclaim(
                saved.process(), 91, 17, fresh_deadline,
            ).unwrap();
            client
                .progress(&targets, journal, 0x4000, &mut output, || Ok(fresh_deadline), &mut |call, _| {
                    assert_eq!(call, refreshed);
                    Ok(projection(
                        ProcessReclaimPhase::ExitPending,
                        ProcessReclaimObservation::PENDING_ADDRESS_SPACE,
                        ProcessReclaimBlocker::Unsupported,
                        91,
                        17,
                    ))
                })
                .unwrap();
            assert_eq!(client.pending_call(), None);
            assert_eq!(client.selected(), None);
            assert_eq!(client.cursor(), 0);
        }
    }

    #[test]
    fn pending_and_unsupported_are_known_progress_results_that_rotate() {
        for blocker in [ProcessReclaimBlocker::Pending, ProcessReclaimBlocker::Unsupported] {
            let first = target(43, 12);
            let second = target(44, 13);
            let targets = [Some(first), Some(second)];
            let mut client = OrdinaryReclaimClient::default();
        let mut storage = MaybeUninit::uninit();
        let journal = OrdinaryCompletionJournal::<32>::initialize(&mut storage);
        let mut output = [0; COMPLETION_RECORD_BYTES];
            let deadline = attempt(101, 1);
            client
                .progress(&targets, journal, 0x4000, &mut output, || Ok(deadline), &mut |call, _| {
                    assert_eq!(call, TrapCall::observe_process_reclaim(first.process(), deadline).unwrap());
                    Ok(projection(
                        ProcessReclaimPhase::ExitPending,
                        ProcessReclaimObservation::PENDING_ADDRESS_SPACE,
                        ProcessReclaimBlocker::None,
                        92,
                        0,
                    ))
                })
                .unwrap();
            client
                .progress(&targets, journal, 0x4000, &mut output, || Ok(deadline), &mut |call, _| {
                    assert_eq!(call, TrapCall::progress_process_reclaim(first.process(), 92, 0, deadline).unwrap());
                    Ok(projection(
                        ProcessReclaimPhase::Reclaiming,
                        ProcessReclaimObservation::PENDING_ADDRESS_SPACE,
                        blocker,
                        92,
                        0,
                    ))
                })
                .unwrap();
            assert_eq!(client.cursor(), 1);
            assert_eq!(client.selected(), None);
            client
                .progress(&targets, journal, 0x4000, &mut output, || Ok(deadline), &mut |call, _| {
                    assert_eq!(call, TrapCall::observe_process_reclaim(second.process(), deadline).unwrap());
                    Ok(projection(
                        ProcessReclaimPhase::Live,
                        0,
                        ProcessReclaimBlocker::None,
                        0,
                        0,
                    ))
                })
                .unwrap();
            assert_eq!(client.cursor(), 0);
            assert_eq!(client.selected(), None);
        }
    }

    fn completion_bytes_for_target(saved: StartTargetProcessResult, slot: u32) -> [u8; shared::completion_record::COMPLETION_RECORD_BYTES] {
        use shared::completion_record::*;
        use shared::kernel_abi::HandleType;
        let process = CompletionObjectIdentity { kind: HandleType::Process, slot, generation: 9 };
        let identity = CompletionExitIdentity { process, exit: 10000 + saved.lifecycle_epoch() };
        let record = CompletionRecordObservation {
            identity,
            termination: CompletionTermination {
                identity, cause: CompletionCause::ExitDeclared, actor: CompletionActor::Kernel,
                status: 0, lifecycle_epoch: saved.lifecycle_epoch(), address_space: Some((2, 3)), context: None,
                attachment_count: 0, attachments: [None; COMPLETION_ATTACHMENT_SLOTS],
            },
            finalized: CompletionFinalized { identity, threads_released: 1, handles_closed: 0 },
            handle_table_closure: CompletionHandleClosure {
                identity, pre_close_snapshot: [0; 32], post_close_snapshot: [0; 32], closed_handle_count: 0,
            },
            address_space_closure: CompletionAddressSpaceClosure {
                identity, lifecycle_epoch: saved.lifecycle_epoch(), address_space: (2, 3), previous_generation: 1,
                outcome: CompletionAddressSpaceOutcome::Retired, asid: 0, root_index: 0,
                root_generation: 1, root_gpa: 0, target_harts: 0, closure_digest: [0; 32],
                initial_layout_seal_digest: [0; 32], page_set_digest: [0; 32],
                disposition_digest: [0; 32], vm_leaf_digest: [0; 32], resident_detach_digest: [0; 32],
                scrubbed_digest: [0; 32], leaf_count: 0, unique_page_count: 0, scrub_page_count: 0,
                retained_page_count: 0, remaining_attachment_count: 0, remaining_owner_count: 0,
                details: CompletionAddressSpaceDetails::Published {
                    historic_owner: (1, 1), pending_count: 0, thread_set_digest: [0; 32],
                    current_view_count: 0, current_view_digest: [0; 32], release_digest: [0; 32],
                },
            },
            ipc_closure: None, device_closure: None,
        };
        let mut bytes = [0; COMPLETION_RECORD_BYTES];
        record.encode_into(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn thirty_two_cached_targets_complete_reclaim_then_full_custody_stops_before_last_ack() {
        use scriptos_system_services::pm_ordinary::JournalEntry;
        use shared::kernel_abi::ProcessCompletionAckOutcome;
        let targets = core::array::from_fn::<_, ORDINARY_RECLAIM_TARGET_CAPACITY, _>(|index| {
            Some(target(100 + index as u32, 1000 + index as u64))
        });
        let mut client = OrdinaryReclaimClient::default();
        let mut storage = MaybeUninit::uninit();
        let journal = OrdinaryCompletionJournal::<32>::initialize(&mut storage);
        let mut output = [0; COMPLETION_RECORD_BYTES];
        let mut calls = [0usize; 4]; // Observe, Progress, full Read, exact ACK
        for (index, saved) in targets.iter().flatten().copied().enumerate() {
            let deadline = attempt(500, 5);
            let exit = 10000 + saved.lifecycle_epoch();
            client.progress(&targets, journal, 0x4000, &mut output, || Ok(deadline), &mut |call, _| {
                calls[0] += 1;
                assert_eq!(call, TrapCall::observe_process_reclaim(saved.process(), deadline).unwrap());
                Ok(projection(ProcessReclaimPhase::ExitPending,
                    ProcessReclaimObservation::PENDING_ADDRESS_SPACE, ProcessReclaimBlocker::None, exit, 0))
            }).unwrap();
            client.progress(&targets, journal, 0x4000, &mut output, || Ok(deadline), &mut |call, _| {
                calls[1] += 1;
                assert_eq!(call, TrapCall::progress_process_reclaim(saved.process(), exit, 0, deadline).unwrap());
                Ok(projection(ProcessReclaimPhase::Completed, 0, ProcessReclaimBlocker::None, exit, 1))
            }).unwrap();
            assert_eq!(journal.entry(index), None, "Completed projection is not journal custody");
            let bytes = completion_bytes_for_target(saved, index as u32);
            let read = client.progress(&targets, journal, 0x4000, &mut output, || Ok(deadline), &mut |call, out| {
                calls[2] += 1;
                assert_eq!(call, TrapCall::read_process_completion(saved.process(), exit, 0x4000, deadline).unwrap());
                out.copy_from_slice(&bytes);
                Ok(KernelCallSuccess { words: [COMPLETION_RECORD_BYTES as u64, index as u64, 9] })
            });
            assert_eq!(journal.record(index), Some(&bytes));
            assert_eq!(journal.entry(index), Some(JournalEntry { sequence: index as u64 + 1,
                exit, generation: 9, outcome: None }));
            if index + 1 == ORDINARY_RECLAIM_TARGET_CAPACITY {
                assert_eq!(read, Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted)));
                assert!(client.custody_full());
            } else {
                read.unwrap();
                client.progress(&targets, journal, 0x4000, &mut output, || Ok(deadline), &mut |call, _| {
                    calls[3] += 1;
                    assert_eq!(call, TrapCall::acknowledge_process_completion(saved.process(), exit, deadline).unwrap());
                    Ok(KernelCallSuccess { words: [0, 0, 0] })
                }).unwrap();
                assert_eq!(journal.entry(index).unwrap().outcome, Some(ProcessCompletionAckOutcome::Acknowledged));
            }
        }
        assert_eq!(calls[0] + calls[1], 64, "the original 32 Completed projections still take 64 calls");
        assert_eq!(calls, [32, 32, 32, 31]);
        assert_eq!(calls.iter().sum::<usize>(), 127);
        for (index, saved) in targets.iter().flatten().copied().enumerate() {
            assert_eq!(journal.record(index), Some(&completion_bytes_for_target(saved, index as u32)));
            assert_eq!(journal.entry(index).unwrap().sequence, index as u64 + 1);
            assert_eq!(journal.entry(index).unwrap().outcome,
                if index == 31 { None } else { Some(ProcessCompletionAckOutcome::Acknowledged) });
        }
        assert_eq!(client.pending_call(), None);
        assert_eq!(journal.entry(31).unwrap().outcome, None, "last accepted row is not ACKed");
        assert!(targets.iter().all(Option::is_some), "no local Coord release or cache reuse");
        assert_eq!(client.progress(&targets, journal, 0x4000, &mut output, || panic!("full before Clock"),
            &mut |_, _| panic!("no ACK or Close after Full")),
            Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted)));
    }

    #[test]
    fn maximum_observed_counter_is_accepted_as_exact_progress_input() {
        let saved = target(45, 14);
        let targets = [Some(saved)];
        let mut client = OrdinaryReclaimClient::default();
        let mut storage = MaybeUninit::uninit();
        let journal = OrdinaryCompletionJournal::<32>::initialize(&mut storage);
        let mut output = [0; COMPLETION_RECORD_BYTES];
        let deadline = attempt(101, 1);
        client
            .progress(&targets, journal, 0x4000, &mut output, || Ok(deadline), &mut |call, _| {
                assert_eq!(call, TrapCall::observe_process_reclaim(saved.process(), deadline).unwrap());
                Ok(projection(
                    ProcessReclaimPhase::ExitPending,
                    ProcessReclaimObservation::PENDING_ADDRESS_SPACE,
                    ProcessReclaimBlocker::None,
                    93,
                    u64::MAX,
                ))
            })
            .unwrap();
        let max_progress = TrapCall::progress_process_reclaim(
            saved.process(), 93, u64::MAX, attempt(202, 2),
        ).unwrap();
        client
            .progress(&targets, journal, 0x4000, &mut output, || Ok(attempt(202, 2)), &mut |call, _| {
                assert_eq!(call, max_progress);
                Ok(projection(
                    ProcessReclaimPhase::Reclaiming,
                    ProcessReclaimObservation::PENDING_ADDRESS_SPACE,
                    ProcessReclaimBlocker::Pending,
                    93,
                    u64::MAX,
                ))
            })
            .unwrap();
        assert_eq!(client.cursor(), 0);
        assert_eq!(client.selected(), None);
    }
}


#[cfg(all(test, feature = "m1-boot"))]
mod m1_tests {
    use super::*;
    use packaging::boot_root::encode_m1_pm_startup_data;
    use runtime_native::trap::KernelCallSuccess;
    use shared::{
        boot_policy::{M1_NORMAL_ROOT_COUNT, M1_SYSTEM_ROOT_COUNT},
        kernel_abi::pack_wait_observation,
        startup_abi::STARTUP_ABI_REVISION,
    };
    use std::{
        cell::RefCell,
        collections::VecDeque,
        panic::{catch_unwind, panic_any, AssertUnwindSafe},
    };

    type ExpectedCall = (TrapCall, Result<KernelCallSuccess, KernelCallError>);

    #[derive(Debug)]
    struct MockStop(TrapCall);

    thread_local! {
        static EXPECTED: RefCell<VecDeque<ExpectedCall>> = const { RefCell::new(VecDeque::new()) };
        static STOP_AFTER: RefCell<Option<TrapCall>> = const { RefCell::new(None) };
    }

    pub(super) unsafe fn invoke(call: TrapCall) -> Result<KernelCallSuccess, KernelCallError> {
        let (expected, result) = EXPECTED
            .with(|queue| queue.borrow_mut().pop_front())
            .unwrap_or_else(|| panic!("unexpected M1 PM trap: {call:?}"));
        assert_eq!(call, expected);
        if EXPECTED.with(|queue| queue.borrow().is_empty())
            && STOP_AFTER.with(|stop| stop.borrow().as_ref() == Some(&call))
        {
            panic_any(MockStop(call));
        }
        result
    }

    fn empty() -> Result<KernelCallSuccess, KernelCallError> {
        Ok(KernelCallSuccess { words: [0; 3] })
    }

    fn startup(system: bool) -> StartupContext<'static> {
        let bytes: &'static [u8] = Box::leak(
            encode_m1_pm_startup_data(system)
                .unwrap()
                .into_boxed_slice(),
        );
        StartupContext::parse(bytes, usize::from(STARTUP_ABI_REVISION)).unwrap()
    }

    fn run_until_stop(
        context: StartupContext<'static>,
        queue: VecDeque<ExpectedCall>,
        stop_after: TrapCall,
    ) {
        EXPECTED.with(|expected| *expected.borrow_mut() = queue);
        STOP_AFTER.with(|stop| *stop.borrow_mut() = Some(stop_after));
        let panic = catch_unwind(AssertUnwindSafe(|| pm_main(context)))
            .expect_err("M1 PM must reach the mock stop");
        STOP_AFTER.with(|stop| *stop.borrow_mut() = None);
        assert!(EXPECTED.with(|expected| expected.borrow().is_empty()));
        let stopped = panic
            .downcast::<MockStop>()
            .expect("M1 PM must stop through the expected trap");
        assert_eq!(stopped.0, stop_after);
    }

    #[test]
    fn discovery_unknown_then_terminal_refusal_only_requests_pm_exit() {
        let count = M1_SYSTEM_ROOT_COUNT;
        let clock = m1_pm_boot_clock_handle(count).unwrap();
        let deadline = AbsoluteDeadline::new(100 + PM_BOOT_REQUEST_WINDOW_TICKS, 1);
        let call = TrapCall::pm_discover_reclaim_target(0, deadline).unwrap();
        let exit = TrapCall::process_exit_declare(
            KernelStatus::ProcessExiting as u32,
            PmBootstrapFailureStage::PermitWait as u32,
        );
        let queue = VecDeque::from([
            (
                TrapCall::clock_now(clock).unwrap(),
                Ok(KernelCallSuccess { words: [100, 1, 0] }),
            ),
            (call, Err(KernelCallError::UnknownKernelStatus(0xfeed))),
            (TrapCall::yield_now(), empty()),
            (
                call,
                Err(KernelCallError::NonCanonicalFailure(
                    KernelStatus::ProcessExiting,
                )),
            ),
            (TrapCall::yield_now(), empty()),
            (
                call,
                Err(KernelCallError::Kernel(KernelStatus::ProcessExiting)),
            ),
            (exit, empty()),
        ]);
        EXPECTED.with(|expected| *expected.borrow_mut() = queue);
        STOP_AFTER.with(|stop| *stop.borrow_mut() = Some(exit));
        let panic = catch_unwind(AssertUnwindSafe(|| {
            serve_ordinary_starts(
                clock,
                pm_ordinary_start_endpoint_handle(count).unwrap(),
                pm_ordinary_start_assembler_role(count).unwrap(),
            )
        }))
        .expect_err("terminal exit request");
        STOP_AFTER.with(|stop| *stop.borrow_mut() = None);
        assert!(EXPECTED.with(|expected| expected.borrow().is_empty()));
        assert_eq!(
            panic
                .downcast::<MockStop>()
                .expect("only the existing exit request")
                .0,
            exit
        );
    }

    #[test]
    fn discovery_unknown_blocks_receive_until_the_exact_target_result_is_saved() {
        let count = M1_SYSTEM_ROOT_COUNT;
        let clock = m1_pm_boot_clock_handle(count).unwrap();
        let endpoint = pm_ordinary_start_endpoint_handle(count).unwrap();
        let deadline = AbsoluteDeadline::new(100 + PM_BOOT_REQUEST_WINDOW_TICKS, 1);
        let call = TrapCall::pm_discover_reclaim_target(0, deadline).unwrap();
        let receive = TrapCall::endpoint_receive(
            endpoint,
            ordinary_start_receive_va(),
            RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64,
            deadline,
        )
        .unwrap();
        let target =
            shared::kernel_abi::RawHandle::new(20, 3, shared::kernel_abi::HandleType::Process)
                .unwrap();
        let queue = VecDeque::from([
            (
                TrapCall::clock_now(clock).unwrap(),
                Ok(KernelCallSuccess { words: [100, 1, 0] }),
            ),
            (call, Err(KernelCallError::UnknownKernelStatus(0xfeed))),
            (TrapCall::yield_now(), empty()),
            (
                call,
                Ok(KernelCallSuccess {
                    words: [9, target.raw(), 7],
                }),
            ),
            (
                TrapCall::clock_now(clock).unwrap(),
                Ok(KernelCallSuccess { words: [100, 1, 0] }),
            ),
            (
                receive,
                Err(KernelCallError::Kernel(KernelStatus::WouldBlock)),
            ),
        ]);
        EXPECTED.with(|expected| *expected.borrow_mut() = queue);
        STOP_AFTER.with(|stop| *stop.borrow_mut() = Some(receive));
        let panic = catch_unwind(AssertUnwindSafe(|| {
            serve_ordinary_starts(
                clock,
                endpoint,
                pm_ordinary_start_assembler_role(count).unwrap(),
            )
        }))
        .expect_err("next Receive barrier");
        STOP_AFTER.with(|stop| *stop.borrow_mut() = None);
        assert!(EXPECTED.with(|expected| expected.borrow().is_empty()));
        assert_eq!(
            panic
                .downcast::<MockStop>()
                .expect("Receive only after exact discovery")
                .0,
            receive
        );
    }

    #[test]
    fn ordinary_pm_empty_receive_waits_on_the_same_endpoint_and_retains_sequence() {
        for root_count in [M1_NORMAL_ROOT_COUNT, M1_SYSTEM_ROOT_COUNT] {
            let clock = m1_pm_boot_clock_handle(root_count).unwrap();
            let endpoint = pm_ordinary_start_endpoint_handle(root_count).unwrap();
            let role = pm_ordinary_start_assembler_role(root_count).unwrap();
            for status in [
                KernelStatus::WouldBlock,
                KernelStatus::HandleTableFull,
                KernelStatus::DeadlineExceeded,
                KernelStatus::ClockEpochMismatch,
            ] {
                for wait_status in [
                    KernelStatus::Success,
                    KernelStatus::DeadlineExceeded,
                    KernelStatus::ClockEpochMismatch,
                ] {
                    let receive = |ticks| {
                        TrapCall::endpoint_receive(
                            endpoint,
                            ordinary_start_receive_va(),
                            RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64,
                            AbsoluteDeadline::new(ticks + PM_BOOT_REQUEST_WINDOW_TICKS, 1),
                        )
                        .unwrap()
                    };
                    let wait = |ticks, sequence| {
                        TrapCall::wait_endpoint_request(
                            endpoint,
                            sequence,
                            AbsoluteDeadline::new(ticks + ORDINARY_RECLAIM_POLL_TICKS, 1),
                        )
                        .unwrap()
                    };
                    let now = |ticks| {
                        (
                            TrapCall::clock_now(clock).unwrap(),
                            Ok(KernelCallSuccess {
                                words: [ticks, 1, 0],
                            }),
                        )
                    };
                    let discover = |cursor, ticks| {
                        (
                            TrapCall::pm_discover_reclaim_target(
                                cursor,
                                AbsoluteDeadline::new(ticks + PM_BOOT_REQUEST_WINDOW_TICKS, 1),
                            )
                            .unwrap(),
                            Ok(KernelCallSuccess {
                                words: [(u64::from(cursor) + 2) << 2, 0, 0],
                            }),
                        )
                    };
                    let observed = if wait_status == KernelStatus::Success {
                        17
                    } else {
                        0
                    };
                    let wait_result = if wait_status == KernelStatus::Success {
                        // Sequence-only wake: Receive still finds no request. The next
                        // Wait must retain this observation instead of spinning on zero.
                        Ok(KernelCallSuccess {
                            words: [0, observed, 0],
                        })
                    } else {
                        Err(KernelCallError::Kernel(wait_status))
                    };
                    let retry_receive = receive(104);
                    let queue = VecDeque::from([
                        now(100),
                        discover(0, 100),
                        now(100),
                        (receive(100), Err(KernelCallError::Kernel(status))),
                        now(101),
                        (wait(101, 0), wait_result),
                        now(102),
                        discover(1, 102),
                        now(102),
                        (
                            receive(102),
                            Err(KernelCallError::Kernel(KernelStatus::WouldBlock)),
                        ),
                        now(103),
                        (
                            wait(103, observed),
                            Ok(KernelCallSuccess {
                                words: [
                                    0,
                                    18,
                                    pack_wait_observation(
                                        0,
                                        shared::kernel_abi::ENDPOINT_REQUEST_AVAILABLE,
                                    ),
                                ],
                            }),
                        ),
                        now(104),
                        discover(2, 104),
                        now(104),
                        (
                            retry_receive,
                            Err(KernelCallError::Kernel(KernelStatus::WouldBlock)),
                        ),
                    ]);
                    EXPECTED.with(|expected| *expected.borrow_mut() = queue);
                    STOP_AFTER.with(|stop| *stop.borrow_mut() = Some(retry_receive));
                    let panic = catch_unwind(AssertUnwindSafe(|| {
                        serve_ordinary_starts(clock, endpoint, role)
                    }))
                    .expect_err("empty Receive must wait and retry the same service endpoint");
                    STOP_AFTER.with(|stop| *stop.borrow_mut() = None);
                    assert!(EXPECTED.with(|expected| expected.borrow().is_empty()));
                    let stopped = panic
                        .downcast::<MockStop>()
                        .expect("PM must retry Receive after the exact Endpoint Wait");
                    assert_eq!(stopped.0, retry_receive);
                }
            }
        }
    }

    #[test]
    fn expired_reply_is_closed_before_pm_receives_the_next_request() {
        use shared::kernel_abi::{
            MAX_DESCRIPTOR_WORDS, MAX_HANDLE_ATTACHMENTS, ReceivedCallerIdentity,
            ReceivedInvocationEnvelope, ReceivedIssuerKind, ReceivedSubjectKind,
        };
        let root_count = M1_SYSTEM_ROOT_COUNT;
        let clock = m1_pm_boot_clock_handle(root_count).unwrap();
        let endpoint = pm_ordinary_start_endpoint_handle(root_count).unwrap();
        let role = pm_ordinary_start_assembler_role(root_count).unwrap();
        let permit =
            shared::kernel_abi::RawHandle::new(30, 3, shared::kernel_abi::HandleType::StartPermit)
                .unwrap();
        let namespace = shared::kernel_abi::RawHandle::new(
            32, 3, shared::kernel_abi::HandleType::Namespace,
        ).unwrap();
        let reply =
            shared::kernel_abi::RawHandle::new(31, 3, shared::kernel_abi::HandleType::Reply).unwrap();
        let identity = ReceivedCallerIdentity {
            process_slot: 7,
            process_generation: 2,
            subject_kind: ReceivedSubjectKind::BootRoot,
            issuer_kind: ReceivedIssuerKind::BootServiceSet,
            workspace_generation: 3,
            subject_primary: 13,
            subject_role: role,
            workspace_id: 17,
            package_instance_id: 13,
            issuer_revision: 13,
        };
        let endpoint_parts = endpoint.decode().unwrap();
        let mut attachments = [shared::kernel_abi::RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
        attachments[0] = permit;
        attachments[1] = namespace;
        let plan = shared::namespace::CoreInitialPlan::new(
            shared::startup_abi::EntryContractId::new(PM_ENTRY_CONTRACT_ID.bytes()).unwrap(),
            0, 1, AbsoluteDeadline::new(100 + PM_BOOT_REQUEST_WINDOW_TICKS, 1),
        ).unwrap();
        let mut descriptor_words = [0; MAX_DESCRIPTOR_WORDS as usize];
        descriptor_words[..shared::namespace::CORE_INITIAL_PLAN_WORDS]
            .copy_from_slice(&plan.words());
        let envelope = ReceivedInvocationEnvelope {
            expects_reply: true,
            delegated: false,
            interface_revision: shared::process_service::INTERFACE_REVISION,
            operation: shared::process_service::START_ORDINARY,
            inline_count: 1,
            descriptor_word_count: shared::namespace::CORE_INITIAL_PLAN_WORDS as u8,
            attachment_count: 2,
            delegation_depth: 0,
            deadline: plan.deadline(),
            call_slot: 1,
            call_generation: 1,
            audit_trace_epoch: 1,
            audit_trace_sequence: 1,
            endpoint_slot: endpoint_parts.slot,
            endpoint_generation: endpoint_parts.generation,
            endpoint_epoch: 1,
            origin: identity,
            current_sender: identity,
            inline_words: [0; 2],
            descriptor_words,
            attachments,
        };
        let mut encoded = [0; RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES];
        let length = envelope.encode(&mut encoded).unwrap();
        let deadline = AbsoluteDeadline::new(100 + PM_BOOT_REQUEST_WINDOW_TICKS, 1);
        let acquired_target = shared::kernel_abi::RawHandle::new(
            29,
            3,
            shared::kernel_abi::HandleType::Process,
        )
        .unwrap();
        let observe = |ticks, phase| {
            let call = TrapCall::observe_process_reclaim(acquired_target,
                AbsoluteDeadline::new(ticks + PM_BOOT_REQUEST_WINDOW_TICKS, 1)).unwrap();
            let observation = shared::kernel_abi::ProcessReclaimObservation::new(phase, 0,
                shared::kernel_abi::ProcessReclaimBlocker::None, 0, 0).unwrap();
            (call, Ok(KernelCallSuccess { words: observation.to_result_words() }))
        };
        let receive = |ticks| {
            TrapCall::endpoint_receive(
                endpoint,
                ordinary_start_receive_va(),
                RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64,
                AbsoluteDeadline::new(ticks + PM_BOOT_REQUEST_WINDOW_TICKS, 1),
            )
            .unwrap()
        };
        let reply_call = TrapCall::reply_commit(
            reply,
            KernelStatus::Success as u32,
            [StartOrdinaryStatus::TargetFailed as u64, 0],
            shared::kernel_abi::RawHandle::INVALID,
            0,
        )
        .unwrap();
        for (status, close_status) in [
            (KernelStatus::DeadlineExceeded, KernelStatus::Success),
            (KernelStatus::DeadlineExceeded, KernelStatus::StaleHandle),
            (KernelStatus::ClockEpochMismatch, KernelStatus::Success),
            (KernelStatus::ClockEpochMismatch, KernelStatus::StaleHandle),
        ] {
            // Model the actual Receive output copy, then decode it through the real server.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    encoded.as_ptr(),
                    ordinary_start_receive_va() as *mut u8,
                    length,
                );
            }
            let clock_result =
                KernelCallSuccess::from_result_words([KernelStatus::Success as u64, 100, 1, 0]);
            let next_receive = receive(101);
            let queue = VecDeque::from([
                (TrapCall::clock_now(clock).unwrap(), clock_result),
                (
                    TrapCall::pm_discover_reclaim_target(0, deadline).unwrap(),
                    Ok(KernelCallSuccess { words: [8, 0, 0] }),
                ),
                (TrapCall::clock_now(clock).unwrap(), clock_result),
                (
                    receive(100),
                    KernelCallSuccess::from_result_words([
                        KernelStatus::Success as u64,
                        reply.raw(),
                        length as u64,
                        0,
                    ]),
                ),
                (TrapCall::clock_now(clock).unwrap(), clock_result),
                (
                    TrapCall::wait_start_permit(
                        permit,
                        START_PERMIT_READY_COMMIT_ELIGIBLE | START_PERMIT_READY_TERMINAL,
                        0,
                        AbsoluteDeadline::new(100 + ORDINARY_RECLAIM_POLL_TICKS, 1),
                    )
                    .unwrap(),
                    KernelCallSuccess::from_result_words([
                        KernelStatus::Success as u64,
                        0,
                        1,
                        pack_wait_observation(0, START_PERMIT_READY_TERMINAL),
                    ]),
                ),
                (TrapCall::yield_now(), empty()),
                (TrapCall::clock_now(clock).unwrap(), clock_result),
                (
                    TrapCall::acquire_start_target_process(permit, deadline).unwrap(),
                    KernelCallSuccess::from_result_words([
                        KernelStatus::Success as u64,
                        acquired_target.raw(),
                        6,
                        0,
                    ]),
                ),
                (TrapCall::yield_now(), empty()),
                (TrapCall::clock_now(clock).unwrap(), clock_result),
                (
                    TrapCall::start_commit(permit, deadline).unwrap(),
                    KernelCallSuccess::from_result_words([
                        KernelStatus::Success as u64,
                        shared::kernel_abi::START_COMMIT_OUTCOME_TARGET_FAILED,
                        6,
                        KernelStatus::ProviderDead as u64,
                    ]),
                ),
                (TrapCall::yield_now(), empty()),
                (TrapCall::close_start_permit(permit).unwrap(), empty()),
                (TrapCall::yield_now(), empty()),
                (TrapCall::close_namespace(namespace).unwrap(), empty()),
                (TrapCall::yield_now(), empty()),
                (
                    reply_call,
                    KernelCallSuccess::from_result_words([status as u64, 0, 0, 0]),
                ),
                (TrapCall::yield_now(), empty()),
                (
                    TrapCall::close_reply(reply).unwrap(),
                    KernelCallSuccess::from_result_words([close_status as u64, 0, 0, 0]),
                ),
                (
                    TrapCall::clock_now(clock).unwrap(),
                    KernelCallSuccess::from_result_words([KernelStatus::Success as u64, 101, 1, 0]),
                ),
                observe(101, shared::kernel_abi::ProcessReclaimPhase::StartFailed),
                (
                    TrapCall::clock_now(clock).unwrap(),
                    KernelCallSuccess::from_result_words([KernelStatus::Success as u64, 101, 1, 0]),
                ),
                (
                    TrapCall::pm_discover_reclaim_target(
                        1,
                        AbsoluteDeadline::new(101 + PM_BOOT_REQUEST_WINDOW_TICKS, 1),
                    )
                    .unwrap(),
                    Ok(KernelCallSuccess { words: [12, 0, 0] }),
                ),
                (
                    TrapCall::clock_now(clock).unwrap(),
                    KernelCallSuccess::from_result_words([KernelStatus::Success as u64, 101, 1, 0]),
                ),
                (
                    next_receive,
                    KernelCallSuccess::from_result_words([KernelStatus::WouldBlock as u64, 0, 0, 0]),
                ),
            ]);
            EXPECTED.with(|expected| *expected.borrow_mut() = queue);
            STOP_AFTER.with(|stop| *stop.borrow_mut() = Some(next_receive));
            let panic = catch_unwind(AssertUnwindSafe(|| {
                serve_ordinary_starts(clock, endpoint, role)
            }))
            .expect_err("the server must close expired Reply and reach its next Receive");
            STOP_AFTER.with(|stop| *stop.borrow_mut() = None);
            assert!(EXPECTED.with(|expected| expected.borrow().is_empty()));
            assert_eq!(
                panic
                    .downcast::<MockStop>()
                    .expect("expected next Receive stop")
                    .0,
                next_receive
            );
        }

        let rejected_reply = TrapCall::reply_commit(
            reply,
            KernelStatus::Success as u32,
            [StartOrdinaryStatus::InvalidRequest as u64, 0],
            shared::kernel_abi::RawHandle::INVALID,
            0,
        )
        .unwrap();
        for (status, close_status) in [
            (KernelStatus::Success, None),
            (KernelStatus::AlreadyCompleted, None),
            (KernelStatus::DeadlineExceeded, Some(KernelStatus::Success)),
            (KernelStatus::DeadlineExceeded, Some(KernelStatus::StaleHandle)),
            (KernelStatus::ClockEpochMismatch, Some(KernelStatus::Success)),
            (KernelStatus::ClockEpochMismatch, Some(KernelStatus::StaleHandle)),
        ] {
            let mut queue = VecDeque::from([
                (TrapCall::close_start_permit(permit).unwrap(), empty()),
                (TrapCall::close_namespace(namespace).unwrap(), empty()),
                (
                    rejected_reply,
                    KernelCallSuccess::from_result_words([status as u64, 0, 0, 0]),
                ),
            ]);
            if let Some(close_status) = close_status {
                queue.push_back((
                    TrapCall::close_reply(reply).unwrap(),
                    KernelCallSuccess::from_result_words([close_status as u64, 0, 0, 0]),
                ));
            }
            EXPECTED.with(|expected| *expected.borrow_mut() = queue);
            reject_ordinary_start(reply, &envelope, RequestError::WrongSequence);
            assert!(EXPECTED.with(|expected| expected.borrow().is_empty()));
        }
    }

    fn run_roster(
        system: bool,
        root_count: u32,
        terminal_from: Option<u32>,
        target_failed: Option<u32>,
    ) {
        let clock = m1_pm_boot_clock_handle(root_count).unwrap();
        let ticks = 100;
        let epoch = 1;
        let deadline = AbsoluteDeadline::new(ticks + PM_BOOT_REQUEST_WINDOW_TICKS, epoch);
        let clock_now = TrapCall::clock_now(clock).unwrap();
        let mut queue = VecDeque::from([
            (
                clock_now,
                Ok(KernelCallSuccess {
                    words: [ticks, epoch as u64, 0],
                }),
            ),
            (
                TrapCall::boot_root_ready(pm_ready_contract_digest()).unwrap(),
                empty(),
            ),
        ]);
        for child in 1..root_count {
            let permit = m1_pm_child_start_permit(child, root_count).unwrap();
            queue.push_back((
                clock_now,
                Ok(KernelCallSuccess {
                    words: [ticks, epoch as u64, 0],
                }),
            ));
            queue.push_back((
                TrapCall::wait_start_permit(
                    permit,
                    START_PERMIT_READY_COMMIT_ELIGIBLE | START_PERMIT_READY_TERMINAL,
                    0,
                    deadline,
                )
                .unwrap(),
                Ok(KernelCallSuccess {
                    words: [
                        0,
                        child as u64,
                        pack_wait_observation(
                            0,
                            if terminal_from.is_some_and(|first| child >= first) {
                                START_PERMIT_READY_TERMINAL
                            } else {
                                START_PERMIT_READY_COMMIT_ELIGIBLE
                            },
                        ),
                    ],
                }),
            ));
            if terminal_from.is_some_and(|first| child >= first) {
                queue.push_back((TrapCall::close_start_permit(permit).unwrap(), empty()));
                continue;
            }
            queue.push_back((
                clock_now,
                Ok(KernelCallSuccess {
                    words: [ticks, epoch as u64, 0],
                }),
            ));
            queue.push_back((
                TrapCall::start_commit(permit, deadline).unwrap(),
                Ok(KernelCallSuccess {
                    words: if target_failed == Some(child) {
                        [
                            shared::kernel_abi::START_COMMIT_OUTCOME_TARGET_FAILED,
                            child as u64,
                            KernelStatus::ProviderDead as u64,
                        ]
                    } else {
                        [
                            shared::kernel_abi::START_COMMIT_OUTCOME_STARTED,
                            child as u64,
                            child as u64,
                        ]
                    },
                }),
            ));
            if target_failed == Some(child) && child < M1_FOUNDATION_ROOT_COUNT {
                let exit = TrapCall::process_exit_declare(
                    KernelStatus::ProviderDead as u32,
                    PmBootstrapFailureStage::StartCommit as u32,
                );
                queue.push_back((exit, empty()));
                run_until_stop(startup(system), queue, exit);
                return;
            }
            queue.push_back((TrapCall::close_start_permit(permit).unwrap(), empty()));
        }
        queue.push_back((TrapCall::yield_now(), empty()));
        run_until_stop(startup(system), queue, TrapCall::yield_now());
    }

    #[test]
    fn normal_pm_consumes_only_three_local_permits_then_yields() {
        run_roster(false, M1_NORMAL_ROOT_COUNT, None, None);
    }

    #[test]
    fn system_pm_consumes_only_eight_local_permits_then_yields() {
        run_roster(true, M1_SYSTEM_ROOT_COUNT, None, None);
    }

    #[test]
    fn normal_seed_terminal_does_not_declare_pm_exit() {
        run_roster(
            false,
            M1_NORMAL_ROOT_COUNT,
            Some(M1_FOUNDATION_ROOT_COUNT),
            None,
        );
    }

    #[test]
    fn system_seed_terminal_preserves_pm_while_observing_remaining_seeds() {
        run_roster(
            true,
            M1_SYSTEM_ROOT_COUNT,
            Some(M1_FOUNDATION_ROOT_COUNT),
            None,
        );
    }

    #[test]
    fn seed_target_failed_closes_the_same_permit_and_continues_roster() {
        run_roster(
            false,
            M1_NORMAL_ROOT_COUNT,
            None,
            Some(M1_FOUNDATION_ROOT_COUNT),
        );
        run_roster(
            true,
            M1_SYSTEM_ROOT_COUNT,
            None,
            Some(M1_FOUNDATION_ROOT_COUNT),
        );
    }

    #[test]
    fn foundation_target_failed_declares_pm_exit_at_start_commit() {
        run_roster(false, M1_NORMAL_ROOT_COUNT, None, Some(1));
    }

    #[test]
    fn foundation_terminal_still_declares_pm_exit() {
        let clock = m1_pm_boot_clock_handle(M1_NORMAL_ROOT_COUNT).unwrap();
        let permit = m1_pm_child_start_permit(1, M1_NORMAL_ROOT_COUNT).unwrap();
        let clock_now = TrapCall::clock_now(clock).unwrap();
        let ticks = 100;
        let deadline = AbsoluteDeadline::new(ticks + PM_BOOT_REQUEST_WINDOW_TICKS, 1);
        let exit = TrapCall::process_exit_declare(
            KernelStatus::ProviderDead as u32,
            PmBootstrapFailureStage::PermitTerminal as u32,
        );
        run_until_stop(
            startup(false),
            VecDeque::from([
                (
                    clock_now,
                    Ok(KernelCallSuccess {
                        words: [ticks, 1, 0],
                    }),
                ),
                (
                    TrapCall::boot_root_ready(pm_ready_contract_digest()).unwrap(),
                    empty(),
                ),
                (
                    clock_now,
                    Ok(KernelCallSuccess {
                        words: [ticks, 1, 0],
                    }),
                ),
                (
                    TrapCall::wait_start_permit(
                        permit,
                        START_PERMIT_READY_COMMIT_ELIGIBLE | START_PERMIT_READY_TERMINAL,
                        0,
                        deadline,
                    )
                    .unwrap(),
                    Ok(KernelCallSuccess {
                        words: [0, 1, pack_wait_observation(0, START_PERMIT_READY_TERMINAL)],
                    }),
                ),
                (exit, empty()),
            ]),
            exit,
        );
    }

    #[test]
    fn pm_rejects_missing_roster_argument_before_clock_or_ready() {
        let bytes: &'static [u8] = Box::leak(
            packaging::boot_root::encode_no_environment_startup_data(PM_ENTRY_CONTRACT_ID)
                .unwrap()
                .into_boxed_slice(),
        );
        let context = StartupContext::parse(bytes, usize::from(STARTUP_ABI_REVISION)).unwrap();
        let status = KernelStatus::AbiRevisionMismatch;
        let failed = TrapCall::boot_root_ready_failed(
            status as u32,
            pm_failure_digest(PmBootstrapFailureStage::EntryContract as u32, status as u32),
        )
        .unwrap();
        run_until_stop(context, VecDeque::from([(failed, empty())]), failed);
    }

    #[test]
    fn pm_rejects_unknown_roster_argument_before_clock_or_ready() {
        let mut bytes = encode_m1_pm_startup_data(false).unwrap();
        let payload = shared::startup_abi::STARTUP_DATA_HEADER_BYTES
            + shared::startup_abi::STARTUP_ARG_RECORD_BYTES;
        bytes[payload..].copy_from_slice(b"bogus!");
        let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
        let context = StartupContext::parse(bytes, usize::from(STARTUP_ABI_REVISION)).unwrap();
        let status = KernelStatus::AbiRevisionMismatch;
        let failed = TrapCall::boot_root_ready_failed(
            status as u32,
            pm_failure_digest(PmBootstrapFailureStage::EntryContract as u32, status as u32),
        )
        .unwrap();
        run_until_stop(context, VecDeque::from([(failed, empty())]), failed);
    }
}
