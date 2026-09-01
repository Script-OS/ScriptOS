//! C3 PM root: a bounded mechanical BootServiceSet coordinator.
//!
//! It does not implement workspace assembly and does not inherit the legacy PID/Message PM. The
//! kernel-owned ledger decides permit eligibility from the signed StartAfter DAG; this service
//! only waits, commits and releases the exact observations installed in its fresh table.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(target_os = "scriptos")]
use runtime_native::{
    trap::{invoke, BootMonotonicInstant, KernelCallError, TrapCall},
    StartupContext,
};
#[cfg(target_os = "scriptos")]
use scriptos_system_services::{kernel_call_failure_status, PmBootstrapFailureStage};
#[cfg(target_os = "scriptos")]
use shared::{
    kernel_abi::{
        AbsoluteDeadline, KernelStatus, START_PERMIT_READY_COMMIT_ELIGIBLE,
        START_PERMIT_READY_TERMINAL,
    },
    system_boot::{
        pm_boot_clock_handle, pm_child_start_permit, pm_failure_digest, pm_ready_contract_digest,
        C3_SYSTEM_ROOT_COUNT, PM_BOOT_REQUEST_WINDOW_TICKS, PM_ENTRY_CONTRACT_ID,
    },
};

#[cfg(target_os = "scriptos")]
runtime_native::scriptos_native_entry!(pm_main);

#[cfg(target_os = "scriptos")]
fn pm_main(context: StartupContext<'static>) -> ! {
    if context.data().header().entry_contract != PM_ENTRY_CONTRACT_ID {
        fail_before_ready(
            PmBootstrapFailureStage::EntryContract,
            KernelStatus::AbiRevisionMismatch,
        );
    }

    let clock = pm_boot_clock_handle();
    let _ = now(clock).unwrap_or_else(|error| {
        fail_before_ready(
            PmBootstrapFailureStage::Clock,
            kernel_call_failure_status(error),
        )
    });
    let ready = TrapCall::boot_root_ready(pm_ready_contract_digest())
        .unwrap_or_else(|status| fail_before_ready(PmBootstrapFailureStage::Ready, status));
    invoke(ready)
        .and_then(|result| result.expect_empty())
        .unwrap_or_else(|error| {
            fail_before_ready(
                PmBootstrapFailureStage::Ready,
                kernel_call_failure_status(error),
            )
        });

    for root_index in 1..C3_SYSTEM_ROOT_COUNT {
        let permit = pm_child_start_permit(root_index).unwrap_or_else(|| {
            fail_after_ready(
                PmBootstrapFailureStage::PermitWait,
                KernelStatus::AbiRevisionMismatch,
            )
        });
        let mut expected_sequence = 0;
        loop {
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
            let observation = match invoke(wait).and_then(|result| {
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
                fail_after_ready(
                    PmBootstrapFailureStage::PermitTerminal,
                    KernelStatus::ProviderDead,
                );
            }
            if observation.commit_eligible() {
                break;
            }
        }

        let deadline = request_deadline(clock).unwrap_or_else(|error| {
            fail_after_ready(
                PmBootstrapFailureStage::Deadline,
                kernel_call_failure_status(error),
            )
        });
        let commit = TrapCall::start_commit(permit, deadline).unwrap_or_else(|status| {
            fail_after_ready(PmBootstrapFailureStage::StartCommit, status)
        });
        invoke(commit)
            .and_then(runtime_native::trap::StartCommitResult::from_call_success)
            .unwrap_or_else(|error| {
                fail_after_ready(
                    PmBootstrapFailureStage::StartCommit,
                    kernel_call_failure_status(error),
                )
            });

        let close = TrapCall::close_start_permit(permit).unwrap_or_else(|status| {
            fail_after_ready(PmBootstrapFailureStage::PermitClose, status)
        });
        invoke(close)
            .and_then(|result| result.expect_empty())
            .unwrap_or_else(|error| {
                fail_after_ready(
                    PmBootstrapFailureStage::PermitClose,
                    kernel_call_failure_status(error),
                )
            });
    }

    invoke(TrapCall::yield_now())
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
        match invoke(sleep).and_then(|result| result.expect_empty()) {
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

#[cfg(target_os = "scriptos")]
fn now(clock: shared::kernel_abi::RawHandle) -> Result<BootMonotonicInstant, KernelCallError> {
    let call = TrapCall::clock_now(clock).map_err(KernelCallError::Kernel)?;
    invoke(call).and_then(BootMonotonicInstant::from_call_success)
}

#[cfg(target_os = "scriptos")]
fn request_deadline(
    clock: shared::kernel_abi::RawHandle,
) -> Result<AbsoluteDeadline, KernelCallError> {
    now(clock)?
        .checked_add_ticks(PM_BOOT_REQUEST_WINDOW_TICKS)
        .ok_or(KernelCallError::Kernel(KernelStatus::DeadlineExceeded))
}

#[cfg(target_os = "scriptos")]
fn fail_before_ready(stage: PmBootstrapFailureStage, status: KernelStatus) -> ! {
    let digest = pm_failure_digest(stage as u32, status as u32);
    if let Ok(call) = TrapCall::boot_root_ready_failed(status as u32, digest) {
        let _ = invoke(call);
    }
    runtime_native::entry_contract_failure()
}

#[cfg(target_os = "scriptos")]
fn fail_after_ready(stage: PmBootstrapFailureStage, status: KernelStatus) -> ! {
    let call = TrapCall::process_exit_declare(status as u32, stage as u32);
    let _ = invoke(call);
    runtime_native::entry_contract_failure()
}

#[cfg(not(target_os = "scriptos"))]
fn main() {}

#[cfg(test)]
mod tests {
    #[test]
    fn pm_idle_uses_one_checked_yield_then_canonical_sleep() {
        let source = include_str!("process-manager.rs");
        let start = source
            .find("invoke(TrapCall::yield_now())")
            .expect("PM idle must yield exactly once before sleeping");
        let end = source[start..]
            .find("#[cfg(target_os = \"scriptos\")]\nfn now(")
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
