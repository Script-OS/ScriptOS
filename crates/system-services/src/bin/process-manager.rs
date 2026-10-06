//! PM root: a bounded mechanical BootServiceSet coordinator.
//!
//! It does not implement workspace assembly and does not inherit the legacy PID/Message PM. The
//! kernel-owned ledger decides permit eligibility from the signed StartAfter DAG; this service
//! only waits, commits and releases the exact observations installed in its fresh table.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(any(target_os = "scriptos", test))]
use runtime_native::{
    trap::{BootMonotonicInstant, KernelCallError, TrapCall},
    StartupContext,
};
#[cfg(any(target_os = "scriptos", test))]
use scriptos_system_services::{kernel_call_failure_status, PmBootstrapFailureStage};
#[cfg(any(target_os = "scriptos", test))]
use shared::{
    kernel_abi::{
        AbsoluteDeadline, KernelStatus, START_PERMIT_READY_COMMIT_ELIGIBLE,
        START_PERMIT_READY_TERMINAL,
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

#[cfg(not(target_os = "scriptos"))]
fn main() {}

#[cfg(all(test, not(feature = "m1-boot")))]
mod tests {
    use super::*;
    use runtime_native::trap::{KernelCallError, KernelCallSuccess};
    use shared::bootstrap_catalog::CATALOG_BINDING_BYTES;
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
            words: [ticks, u64::from(epoch), 0],
        })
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
        let payload = [0u8; CATALOG_BINDING_BYTES];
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
    fn c4_pm_runs_ten_permits_with_clock_slot_eleven_and_ordered_idle() {
        let (root_count, clock_slot) = profile();
        assert_eq!(root_count, 11);
        assert_eq!(clock_slot, 11);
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

    #[cfg(not(feature = "c4-memory-import"))]
    #[test]
    fn c3_pm_runs_six_permits_with_clock_slot_seven_and_ordered_idle() {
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
    fn pm_idle_uses_one_checked_yield_then_canonical_sleep() {
        let source = include_str!("process-manager.rs");
        let start = source
            .find("invoke(TrapCall::yield_now())")
            .expect("PM idle must yield exactly once before sleeping");
        let end = source[start..]
            .find("#[cfg(any(target_os = \"scriptos\", test))]\nfn now(")
            .map(|offset| start + offset)
            .expect("idle loop must end before clock helpers");
        let idle = &source[start..end];
        assert_eq!(idle.matches("TrapCall::yield_now()").count(), 1);
        assert!(idle.contains("PmBootstrapFailureStage::IdleYield"));
        assert!(idle.contains("let deadline = request_deadline(clock)"));
        assert!(idle.contains("TrapCall::sleep_until(deadline)"));
        assert!(idle.contains("KernelStatus::DeadlineExceeded"));
        assert!(idle.contains("KernelStatus::ClockEpochMismatch"));
        assert!(idle.contains("PmBootstrapFailureStage::IdleSleep"));
        assert!(idle.find("TrapCall::yield_now()").unwrap() < idle.find("loop {").unwrap());
        assert!(
            idle.find("TrapCall::sleep_until(deadline)").unwrap() > idle.find("loop {").unwrap()
        );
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
