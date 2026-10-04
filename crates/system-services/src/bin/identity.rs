//! Read-only Identity BootRoot. Runtime admission still requires the complete machine generation.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(target_os = "scriptos")]
mod native {
    use core::cell::UnsafeCell;
    use runtime_native::{
        trap::{
            invoke, process_boot_context_from_call_success, BootMonotonicInstant, IpcWaitResult,
            KernelCallError, KernelCallSuccess, TrapCall,
        },
        StartupContext,
    };
    use scriptos_system_services::{
        identity_raw,
        identity_recovery::{CallerPolicy, RecoveredHistory},
        identity_runtime, kernel_call_failure_status,
    };
    use shared::{kernel_abi::KernelStatus, startup_abi::StartupEnvironment, system_boot::*};

    #[repr(transparent)]
    struct Local<T>(UnsafeCell<T>);
    // The boot root has one thread. Entry alone borrows history; the raw page is accessed only
    // through the MM/Invocation custody path, never through a shared Rust reference to its bytes.
    unsafe impl<T> Sync for Local<T> {}

    static HISTORY: Local<RecoveredHistory> = Local(UnsafeCell::new(RecoveredHistory::new()));

    extern "C" {
        static __scriptos_identity_read_buffer_start: u8;
    }

    #[derive(Clone, Copy)]
    #[repr(u32)]
    enum Stage {
        Entry = 1,
        Clock = 2,
        Context = 3,
        Memory = 4,
        Recovery = 5,
        Ready = 6,
        Receive = 7,
    }

    runtime_native::scriptos_native_entry!(identity_main);

    fn identity_main(context: StartupContext<'static>) -> ! {
        let data = context.data();
        let header = data.header();
        if header.entry_contract != IDENTITY_ENTRY_CONTRACT_ID
            || header.argv_count != 0
            || header.environment != StartupEnvironment::NoEnvironment
            || data.require_absent_provisioning().is_err()
        {
            fail(Stage::Entry, KernelStatus::AbiRevisionMismatch, false);
        }
        let handles = identity_initial_handles();
        let end = now()
            .and_then(|instant| {
                instant
                    .checked_add_ticks(IDENTITY_RAW_REQUEST_WINDOW_TICKS)
                    .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
            })
            .unwrap_or_else(|error| fail(Stage::Clock, kernel_call_failure_status(error), false));
        let describe = TrapCall::process_describe_boot_context(
            handles[IDENTITY_PROCESS_SELF_SLOT as usize],
            end,
        )
        .unwrap_or_else(|status| fail(Stage::Context, status, false));
        let own = unsafe { invoke(describe) }
            .and_then(process_boot_context_from_call_success)
            .unwrap_or_else(|error| fail(Stage::Context, kernel_call_failure_status(error), false));
        if own.root_role() != QEMU_VIRT_M1_ROOT_ROLE_IDS[IDENTITY_ROOT_INDEX] {
            fail(Stage::Context, KernelStatus::OperationDenied, false);
        }
        let policy = CallerPolicy::new(
            own,
            QEMU_VIRT_M1_ROOT_ROLE_IDS[CREDENTIAL_ROOT_INDEX],
            QEMU_VIRT_M1_ROOT_ROLE_IDS[ASSEMBLER_ROOT_INDEX],
        )
        .unwrap_or_else(|_| fail(Stage::Context, KernelStatus::AbiRevisionMismatch, false));
        let owner = raw_page_ptr();
        let buffer = identity_runtime::acquire_raw_window(owner as u64)
            .unwrap_or_else(|error| fail(Stage::Memory, kernel_call_failure_status(error), false));
        // SAFETY: StartCommit established this exact Entry/initial-table contract; the live
        // ProcessSelf role was checked above. MM's sealed profile returned precisely the
        // linker-owned raw page, one Ordinary RW WriteTransferred page. The signed raw
        // Endpoint policy returns it on every terminal; the sole thread owns both storage
        // regions without any page alias.
        let history = unsafe { &mut *HISTORY.0.get() };
        if let Err(error) = unsafe { identity_raw::recover(history, buffer, owner) } {
            let (status, digest) = identity_raw::recovery_failure(Stage::Recovery as u32, error);
            // Do not touch owner bytes on this path: terminal custody may be unresolved.
            if let Ok(call) = TrapCall::boot_root_ready_failed(status as u32, digest) {
                let _ = unsafe { invoke(call) };
            }
            runtime_native::entry_contract_failure()
        }
        let ready = TrapCall::boot_root_ready(identity_ready_contract_digest())
            .unwrap_or_else(|status| fail(Stage::Ready, status, false));
        unsafe { invoke(ready) }
            .and_then(KernelCallSuccess::expect_empty)
            .unwrap_or_else(|error| fail(Stage::Ready, kernel_call_failure_status(error), false));
        let mut sequence = 0;
        loop {
            let end = now()
                .and_then(|instant| {
                    instant
                        .checked_add_ticks(IDENTITY_RECEIVE_WINDOW_TICKS)
                        .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
                })
                .unwrap_or_else(|error| {
                    fail(Stage::Clock, kernel_call_failure_status(error), true)
                });
            let wait = TrapCall::wait_endpoint_request(
                handles[IDENTITY_PROVIDER_SLOT as usize],
                sequence,
                end,
            )
            .unwrap_or_else(|status| fail(Stage::Receive, status, true));
            match unsafe { invoke(wait) }.and_then(IpcWaitResult::from_endpoint_call_success) {
                Ok(observation) => sequence = observation.readiness_sequence(),
                Err(KernelCallError::Kernel(
                    KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                )) => continue,
                Err(error) => fail(Stage::Receive, kernel_call_failure_status(error), true),
            }
            identity_runtime::receive_and_serve(policy, history).unwrap_or_else(|error| {
                fail(Stage::Receive, kernel_call_failure_status(error), true)
            });
        }
    }

    fn raw_page_ptr() -> *const u8 {
        let address: u64;
        // SAFETY: `lla` materializes the PC-relative address of the linker-defined raw page
        // without introducing a writable GOT or a relative data relocation.
        unsafe {
            core::arch::asm!(
                "lla {address}, {symbol}",
                address = out(reg) address,
                symbol = sym __scriptos_identity_read_buffer_start,
                options(nostack, nomem)
            );
        }
        address as *const u8
    }

    fn now() -> Result<BootMonotonicInstant, KernelCallError> {
        let call = TrapCall::clock_now(identity_initial_handles()[IDENTITY_CLOCK_SLOT as usize])
            .map_err(KernelCallError::Kernel)?;
        unsafe { invoke(call) }.and_then(BootMonotonicInstant::from_call_success)
    }

    fn fail(stage: Stage, status: KernelStatus, ready: bool) -> ! {
        if ready {
            let _ = unsafe { invoke(TrapCall::process_exit_declare(status as u32, stage as u32)) };
        } else {
            let mut hash = blake3::Hasher::new();
            hash.update(b"ScriptOS Identity Failure v1\0");
            hash.update(&(stage as u32).to_le_bytes());
            hash.update(&(status as u32).to_le_bytes());
            if let Ok(call) =
                TrapCall::boot_root_ready_failed(status as u32, *hash.finalize().as_bytes())
            {
                let _ = unsafe { invoke(call) };
            }
        }
        runtime_native::entry_contract_failure()
    }
}

#[cfg(not(target_os = "scriptos"))]
fn main() {
    panic!("scriptos-identity requires the ScriptOS Native target");
}
