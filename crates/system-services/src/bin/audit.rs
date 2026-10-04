//! C3 Audit root: drains the generation AuditStream into its fixed private spool.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(target_os = "scriptos")]
use runtime_native::{
    trap::{
        invoke, AuditStreamDrainSuccess, BootMonotonicInstant, IpcWaitResult, KernelCallError,
        KernelCallSuccess, TrapCall,
    },
    StartupContext,
};
#[cfg(target_os = "scriptos")]
use shared::{
    kernel_abi::{AbsoluteDeadline, KernelStatus},
    startup_abi::StartupEnvironment,
    system_boot::{
        audit_boot_clock_handle, audit_failure_digest, audit_ready_contract_digest,
        audit_stream_handle, AUDIT_ENTRY_CONTRACT_ID, AUDIT_SPOOL_BYTES, AUDIT_SPOOL_RECORD_BYTES,
    },
};

#[cfg(target_os = "scriptos")]
unsafe extern "C" {
    static mut __scriptos_audit_spool_start: u8;
}

#[cfg(target_os = "scriptos")]
runtime_native::scriptos_native_entry!(audit_main);

#[cfg(target_os = "scriptos")]
fn audit_main(context: StartupContext<'static>) -> ! {
    let data = context.data();
    let header = data.header();
    if header.entry_contract != AUDIT_ENTRY_CONTRACT_ID
        || header.argv_count != 0
        || header.environment != StartupEnvironment::NoEnvironment
        || data.require_absent_provisioning().is_err()
    {
        fail_before_ready(1, KernelStatus::AbiRevisionMismatch);
    }
    let ready = TrapCall::boot_root_ready(audit_ready_contract_digest())
        .unwrap_or_else(|status| fail_before_ready(2, status));
    unsafe { invoke(ready) }
        .and_then(KernelCallSuccess::expect_empty)
        .unwrap_or_else(|error| fail_before_ready(2, failure_status(error)));

    let mut offset = 0u64;
    let mut readiness_sequence = 0u64;
    loop {
        let wait_for_record = if offset == AUDIT_SPOOL_BYTES {
            true
        } else {
            let end = offset
                .checked_add(AUDIT_SPOOL_RECORD_BYTES)
                .filter(|end| *end <= AUDIT_SPOOL_BYTES)
                .unwrap_or_else(|| fail_after_ready(3));
            let target = spool_address() + offset;
            let drain = TrapCall::audit_stream_drain(audit_stream_handle(), target)
                .unwrap_or_else(|_| fail_after_ready(4));
            // SAFETY: the linker-reserved private spool is live and writable. The checked end
            // bounds the fixed synchronous copy, and no Rust reference aliases this range.
            match unsafe { invoke(drain) }.and_then(AuditStreamDrainSuccess::from_call_success) {
                Ok(result) => {
                    if result.copied_bytes() != AUDIT_SPOOL_RECORD_BYTES {
                        fail_after_ready(4);
                    }
                    offset = end;
                    false
                }
                Err(KernelCallError::Kernel(KernelStatus::WouldBlock)) => true,
                Err(_) => fail_after_ready(4),
            }
        };
        if wait_for_record {
            let deadline = service_deadline(1_000_000).unwrap_or_else(|_| fail_after_ready(5));
            let wait = TrapCall::wait_audit_stream_readable(
                audit_stream_handle(),
                readiness_sequence,
                deadline,
            )
            .unwrap_or_else(|_| fail_after_ready(5));
            match unsafe { invoke(wait) }.and_then(IpcWaitResult::from_audit_stream_call_success) {
                Ok(observation) => readiness_sequence = observation.readiness_sequence(),
                Err(KernelCallError::Kernel(
                    KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                )) => {}
                Err(_) => fail_after_ready(5),
            }
        }
    }
}

#[cfg(target_os = "scriptos")]
fn spool_address() -> u64 {
    let address: u64;
    // SAFETY: materialize the linker symbol relative to PC, as for Entropy's private pages.
    // A Rust static address would introduce a GOT and violate the zero-file-byte spool contract.
    unsafe {
        core::arch::asm!(
            "lla {address}, {symbol}",
            address = out(reg) address,
            symbol = sym __scriptos_audit_spool_start,
            options(nostack, nomem)
        );
    }
    address
}

#[cfg(target_os = "scriptos")]
fn service_deadline(relative_ticks: u64) -> Result<AbsoluteDeadline, KernelCallError> {
    let call = TrapCall::clock_now(audit_boot_clock_handle()).map_err(KernelCallError::Kernel)?;
    unsafe { invoke(call) }
        .and_then(BootMonotonicInstant::from_call_success)?
        .checked_add_ticks(relative_ticks)
        .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
}

#[cfg(target_os = "scriptos")]
fn failure_status(error: KernelCallError) -> KernelStatus {
    match error {
        KernelCallError::Kernel(status) => status,
        _ => KernelStatus::AbiRevisionMismatch,
    }
}

#[cfg(target_os = "scriptos")]
fn fail_before_ready(stage: u32, status: KernelStatus) -> ! {
    if let Ok(call) =
        TrapCall::boot_root_ready_failed(status as u32, audit_failure_digest(stage, status as u32))
    {
        let _ = unsafe { invoke(call) };
    }
    runtime_native::entry_contract_failure()
}

#[cfg(target_os = "scriptos")]
fn fail_after_ready(stage: u32) -> ! {
    let _ = unsafe {
        invoke(TrapCall::process_exit_declare(
            KernelStatus::WrongState as u32,
            stage,
        ))
    };
    runtime_native::entry_contract_failure()
}

#[cfg(not(target_os = "scriptos"))]
fn main() {}
