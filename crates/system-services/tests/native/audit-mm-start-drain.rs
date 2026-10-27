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
    kernel_abi::{AbsoluteDeadline, DecodedKernelRequest, InvokeMode, KernelStatus},
    startup_abi::StartupEnvironment,
    system_boot::{
        audit_boot_clock_handle, audit_failure_digest, audit_stream_handle,
        AUDIT_SPOOL_RECORD_BYTES,
    },
};
#[cfg(target_os = "scriptos")]
runtime_native::scriptos_native_entry!(audit_mm_start_drain_main);

#[cfg(target_os = "scriptos")]
mod fixture {
    use super::*;
    use runtime_native::trap::process_boot_context_from_call_success;
    use scriptos_system_services::audit_persistence::{self, RawCallError};
    use shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW;
    use shared::{
        audit_record::INVOCATION_AUDIT_RECORD_BYTES,
        boot_policy::M1RawStoreCaller,
        raw_store_service::{RawStoreEndpointRequest, RawStoreProviderStatus},
        system_boot::*,
    };

    mod machine {
        include!(env!("SCRIPTOS_M1_AUDIT_PROFILE_RS"));
    }
    #[no_mangle]
    #[link_section = ".scriptos.audit.profile"]
    pub static __scriptos_m1_audit_build_profile: [u8;
        shared::boot_policy::M1RawStoreRootBuildProfile::ELF_METADATA_BYTES] =
        machine::PROFILE.elf_metadata();
    unsafe extern "C" {
        static mut __scriptos_audit_spool_start: u8;
        static __scriptos_m1_audit_raw_start: u8;
    }

    pub fn run(context: StartupContext<'static>) -> ! {
        let data = context.data();
        if data.header().entry_contract != M1_AUDIT_ENTRY_CONTRACT_ID
            || data.header().argv_count != 0
            || data.header().environment != StartupEnvironment::NoEnvironment
            || data.require_absent_provisioning().is_err()
        {
            fail_before_ready(1, KernelStatus::AbiRevisionMismatch);
        }
        let binding = machine::PROFILE
            .boot_binding(M1RawStoreCaller::SystemAudit)
            .unwrap_or_else(|| fail_before_ready(1, KernelStatus::OperationDenied));
        if Some(binding.operation_mask)
            != shared::raw_store_service::raw_store_boot_operation_mask(&M1_AUDIT_RAW_OPERATIONS)
        {
            fail_before_ready(1, KernelStatus::OperationDenied);
        }
        let end = service_deadline(M1_AUDIT_CALL_DEADLINE_TICKS)
            .unwrap_or_else(|e| fail_before_ready(1, failure_status(e)));
        let own = TrapCall::process_describe_boot_context(audit_process_self_handle(), end)
            .map_err(KernelCallError::Kernel)
            .and_then(|c| unsafe { invoke(c) })
            .and_then(process_boot_context_from_call_success)
            .unwrap_or_else(|e| fail_before_ready(1, failure_status(e)));
        if own.root_role() != binding.root_role_id {
            fail_before_ready(1, KernelStatus::OperationDenied);
        }
        let raw_gva = raw_page() as u64;
        let ready = TrapCall::boot_root_ready(m1_audit_ready_contract_digest(machine::PROFILE, true))
            .unwrap_or_else(|s| fail_before_ready(2, s));
        unsafe { invoke(ready) }
            .and_then(KernelCallSuccess::expect_empty)
            .unwrap_or_else(|e| fail_before_ready(2, failure_status(e)));

        let (mut count, mut readiness) = (0usize, 0u64);
        loop {
            drain_available(&mut count);
            let mut refused = false;
            match audit_persistence::call_raw(RawStoreEndpointRequest::ProbeReady, &mut |c| {
                execute_collecting(c, &mut count, &mut readiness, &mut refused)
            }) {
                Ok(reply) if reply.status() == RawStoreProviderStatus::Success => break,
                Err(RawCallError::StartRefused(
                    KernelStatus::OperationDenied | KernelStatus::WrongState,
                )) => wait_audit(&mut readiness),
                _ => fail_after_ready(3),
            }
        }

        let (mut first, mut saw_mm_refusal, mut pressure_drains) = (None, false, 0usize);
        // At most 64 successful prefills and one probe fill the original capsule pool.
        // Existing startup records can make the first refusal occur earlier.
        for _ in 0..65 {
            let (mut refused, mut collecting) = (false, false);
            let buffer = audit_persistence::acquire_window(raw_gva, &mut |c| {
                execute_pressure(
                    c,
                    &mut count,
                    &mut readiness,
                    &mut refused,
                    &mut collecting,
                    &mut saw_mm_refusal,
                    &mut pressure_drains,
                )
            })
            .unwrap_or_else(|_| fail_after_ready(4));
            if let Some(retained) = first {
                // The cached MM object has a new receiver alias at each result delivery.
                // Keep the first live alias; Close later aliases without refunding capsules.
                if buffer != retained {
                    TrapCall::close_control_buffer(buffer)
                        .map_err(KernelCallError::Kernel)
                        .and_then(|call| unsafe { invoke(call) })
                        .and_then(KernelCallSuccess::expect_empty)
                        .unwrap_or_else(|_| fail_after_ready(5));
                }
            } else {
                first = Some(buffer);
            }
            if saw_mm_refusal {
                if pressure_drains == 0 {
                    fail_after_ready(6);
                }
                collect_and_wait(&mut count, &mut readiness);
            }
        }
        fail_after_ready(7)
    }

    fn execute_collecting(
        c: TrapCall,
        count: &mut usize,
        seq: &mut u64,
        refused: &mut bool,
    ) -> Result<KernelCallSuccess, KernelCallError> {
        collect_call(c, count, seq, refused, &mut |_| {})
    }

    fn execute_pressure(
        c: TrapCall,
        count: &mut usize,
        seq: &mut u64,
        refused: &mut bool,
        collecting: &mut bool,
        saw: &mut bool,
        drains: &mut usize,
    ) -> Result<KernelCallSuccess, KernelCallError> {
        use shared::kernel_abi::{decode_request, CurrentExecutionRequest};
        let decoded = decode_request(c.call() as u64, c.words());
        let start = match &decoded {
            Ok(DecodedKernelRequest::CapInvoke(r)) if r.control.mode() == InvokeMode::Start => {
                Some((r.target, r.control.operation()))
            }
            _ => None,
        };
        let yield_now = matches!(
            decoded,
            Ok(DecodedKernelRequest::CurrentExecution(
                CurrentExecutionRequest::Yield
            ))
        );
        if let Some((target, op)) = start {
            let mm = target == m1_audit_initial_handles()[M1_AUDIT_MEMORY_CLIENT_SLOT as usize]
                && op == MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW;
            let result = collect_call(c, count, seq, refused, &mut |n| *drains += n);
            if matches!(
                result,
                Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
            ) {
                *collecting = true;
                if mm {
                    *saw = true;
                }
            }
            return result;
        }
        if yield_now && *collecting {
            return collect_call(c, count, seq, refused, &mut |n| *drains += n);
        }
        unsafe { invoke(c) }
    }

    fn collect_call(
        c: TrapCall,
        count: &mut usize,
        seq: &mut u64,
        refused: &mut bool,
        record_drains: &mut impl FnMut(usize),
    ) -> Result<KernelCallSuccess, KernelCallError> {
        let remaining = (AUDIT_SPOOL_RECORD_CAPACITY as usize)
            .checked_sub(*count)
            .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))?;
        // SAFETY: the linker reserves 2048 records after the header. This synchronous
        // callback exclusively borrows only the unused tail for kernel copyout.
        let tail = unsafe {
            core::slice::from_raw_parts_mut(
                (spool_address()
                    + shared::audit_checkpoint::HEADER_BYTES as u64
                    + *count as u64 * AUDIT_SPOOL_RECORD_BYTES)
                    as *mut [u8; INVOCATION_AUDIT_RECORD_BYTES],
                remaining,
            )
        };
        let mut drained = 0;
        let result = audit_persistence::invoke_collecting(
            c,
            tail,
            &mut drained,
            seq,
            refused,
            &mut |issued| unsafe { invoke(issued) },
        );
        *count += drained;
        record_drains(drained);
        result
    }

    fn drain_available(count: &mut usize) {
        while *count < AUDIT_SPOOL_RECORD_CAPACITY as usize {
            let address = spool_address()
                + shared::audit_checkpoint::HEADER_BYTES as u64
                + *count as u64 * AUDIT_SPOOL_RECORD_BYTES;
            let call = TrapCall::audit_stream_drain(audit_stream_handle(), address)
                .unwrap_or_else(|_| fail_after_ready(8));
            // SAFETY: this unused spool slot has no Rust reference during copyout.
            match unsafe { invoke(call) }.and_then(AuditStreamDrainSuccess::from_call_success) {
                Ok(r) if r.copied_bytes() == AUDIT_SPOOL_RECORD_BYTES => *count += 1,
                Err(KernelCallError::Kernel(KernelStatus::WouldBlock)) => return,
                _ => fail_after_ready(8),
            }
        }
        fail_after_ready(8)
    }

    fn collect_and_wait(count: &mut usize, seq: &mut u64) -> ! {
        loop {
            drain_available(count);
            wait_audit(seq);
        }
    }
    fn wait_audit(seq: &mut u64) {
        let end = service_deadline(M1_AUDIT_IDLE_TICKS).unwrap_or_else(|_| fail_after_ready(9));
        let call = TrapCall::wait_audit_stream_readable(audit_stream_handle(), *seq, end)
            .unwrap_or_else(|_| fail_after_ready(9));
        match unsafe { invoke(call) }.and_then(IpcWaitResult::from_audit_stream_call_success) {
            Ok(r) => *seq = r.readiness_sequence(),
            Err(KernelCallError::Kernel(
                KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
            )) => {}
            Err(_) => fail_after_ready(9),
        }
    }
    fn service_deadline(ticks: u64) -> Result<AbsoluteDeadline, KernelCallError> {
        let call =
            TrapCall::clock_now(audit_boot_clock_handle()).map_err(KernelCallError::Kernel)?;
        unsafe { invoke(call) }
            .and_then(BootMonotonicInstant::from_call_success)?
            .checked_add_ticks(ticks)
            .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
    }
    fn spool_address() -> u64 {
        let p: u64;
        unsafe {
            core::arch::asm!("lla {p}, {s}", p = out(reg) p, s = sym __scriptos_audit_spool_start, options(nostack, nomem));
        }
        p
    }
    fn raw_page() -> *mut u8 {
        let p: u64;
        unsafe {
            core::arch::asm!("lla {p}, {s}", p = out(reg) p, s = sym __scriptos_m1_audit_raw_start, options(nostack, nomem));
        }
        p as *mut u8
    }
    fn failure_status(e: KernelCallError) -> KernelStatus {
        match e {
            KernelCallError::Kernel(s) => s,
            _ => KernelStatus::AbiRevisionMismatch,
        }
    }
    fn fail_before_ready(stage: u32, status: KernelStatus) -> ! {
        if let Ok(c) = TrapCall::boot_root_ready_failed(
            status as u32,
            audit_failure_digest(stage, status as u32),
        ) {
            let _ = unsafe { invoke(c) };
        }
        runtime_native::entry_contract_failure()
    }
    fn fail_after_ready(stage: u32) -> ! {
        let _ = unsafe {
            invoke(TrapCall::process_exit_declare(
                KernelStatus::WrongState as u32,
                stage,
            ))
        };
        runtime_native::entry_contract_failure()
    }
}

#[cfg(target_os = "scriptos")]
fn audit_mm_start_drain_main(c: StartupContext<'static>) -> ! {
    fixture::run(c)
}
#[cfg(not(target_os = "scriptos"))]
fn main() {}
