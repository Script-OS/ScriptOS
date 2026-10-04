//! C4 Credential control-plane recovery root.
//!
//! Recovery owns its classified state and the two MM-published windows.  It has no provider
//! endpoint and does not perform C5 entropy, enrollment, or user-admission work.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(target_os = "scriptos")]
mod native {
    use core::ptr;

    use runtime_native::{
        trap::{
            invoke, process_boot_context_from_call_success, BootMonotonicInstant, KernelCallError,
            KernelCallSuccess, TrapCall,
        },
        StartupContext,
    };
    use scriptos_system_services::{
        credential_recovery::{RecoveredHistory, RecoveryError},
        credential_runtime::{self, ReadError},
        kernel_call_failure_status,
    };
    use shared::{kernel_abi::KernelStatus, startup_abi::StartupEnvironment, system_boot::*};

    #[derive(Clone, Copy)]
    #[repr(u32)]
    enum Stage {
        Entry = 1,
        Clock = 2,
        Context = 3,
        Memory = 4,
        Recovery = 5,
        Ready = 6,
        Idle = 7,
    }

    extern "C" {
        static __scriptos_credential_state_start: u8;
        static __scriptos_credential_raw_read_start: u8;
        static __scriptos_credential_identity_read_start: u8;
    }

    const STATE_BYTES: usize = CREDENTIAL_STATE_PAGE_COUNT as usize * 4096;
    const _: [(); STATE_BYTES - core::mem::size_of::<RecoveredHistory>()] =
        [(); STATE_BYTES - core::mem::size_of::<RecoveredHistory>()];

    runtime_native::scriptos_native_entry!(credential_main);

    fn credential_main(context: StartupContext<'static>) -> ! {
        let data = context.data();
        let header = data.header();
        if header.entry_contract != CREDENTIAL_ENTRY_CONTRACT_ID
            || header.argv_count != 0
            || header.environment != StartupEnvironment::NoEnvironment
            || data.require_absent_provisioning().is_err()
        {
            fail(Stage::Entry, KernelStatus::AbiRevisionMismatch, false);
        }

        let handles = credential_initial_handles();
        let current_now = now(handles[CREDENTIAL_CLOCK_SLOT as usize])
            .unwrap_or_else(|error| fail(Stage::Clock, kernel_call_failure_status(error), false));
        let deadline = current_now
            .checked_add_ticks(CREDENTIAL_CALL_DEADLINE_TICKS)
            .unwrap_or_else(|| fail(Stage::Clock, KernelStatus::ResourceExhausted, false));
        let own = unsafe {
            invoke(
                TrapCall::process_describe_boot_context(
                    handles[CREDENTIAL_PROCESS_SELF_SLOT as usize],
                    deadline,
                )
                .unwrap_or_else(|status| fail(Stage::Context, status, false)),
            )
        }
        .and_then(process_boot_context_from_call_success)
        .unwrap_or_else(|error| fail(Stage::Context, kernel_call_failure_status(error), false));
        if own.root_role() != QEMU_VIRT_M1_ROOT_ROLE_IDS[CREDENTIAL_ROOT_INDEX] {
            fail(Stage::Context, KernelStatus::OperationDenied, false);
        }

        let raw_page = raw_page_ptr();
        let identity_page = identity_page_ptr();
        let buffers = credential_runtime::acquire_windows(raw_page as u64, identity_page as u64)
            .unwrap_or_else(|error| fail(Stage::Memory, kernel_call_failure_status(error), false));

        // SAFETY: the linker reserves the aligned classified state region and both exact owner
        // pages; MM returns the corresponding sealed transfer handles.  The runtime wrapper
        // enforces terminal custody before exposing either page to the recovery checker.
        let history = unsafe {
            let state = state_address() as *mut RecoveredHistory;
            ptr::write(state, RecoveredHistory::new());
            &mut *state
        };
        // SAFETY: the two pointers refer only to the linker-owned one-page windows above.
        if let Err(error) = unsafe {
            credential_runtime::recover(history, buffers[0], raw_page, buffers[1], identity_page)
        } {
            let status = match error {
                RecoveryError::Source(ReadError::Kernel(error)) => {
                    kernel_call_failure_status(error)
                }
                _ => KernelStatus::WrongState,
            };
            fail(Stage::Recovery, status, false);
        }

        let ready = TrapCall::boot_root_ready(credential_ready_contract_digest())
            .unwrap_or_else(|status| fail(Stage::Ready, status, false));
        unsafe { invoke(ready) }
            .and_then(KernelCallSuccess::expect_empty)
            .unwrap_or_else(|error| fail(Stage::Ready, kernel_call_failure_status(error), false));

        loop {
            let deadline = now(handles[CREDENTIAL_CLOCK_SLOT as usize])
                .and_then(|instant| {
                    instant
                        .checked_add_ticks(CREDENTIAL_IDLE_SLEEP_TICKS)
                        .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
                })
                .unwrap_or_else(|error| fail(Stage::Idle, kernel_call_failure_status(error), true));
            let sleep = TrapCall::sleep_until(deadline)
                .unwrap_or_else(|status| fail(Stage::Idle, status, true));
            match unsafe { invoke(sleep) }.and_then(KernelCallSuccess::expect_empty) {
                Err(KernelCallError::Kernel(
                    KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                )) => {}
                Ok(()) => fail(Stage::Idle, KernelStatus::WrongState, true),
                Err(error) => fail(Stage::Idle, kernel_call_failure_status(error), true),
            }
        }
    }

    fn now(clock: shared::kernel_abi::RawHandle) -> Result<BootMonotonicInstant, KernelCallError> {
        let call = TrapCall::clock_now(clock).map_err(KernelCallError::Kernel)?;
        unsafe { invoke(call) }.and_then(BootMonotonicInstant::from_call_success)
    }

    fn state_address() -> u64 {
        let address: u64;
        // SAFETY: `lla` materializes the PC-relative address of the linker-defined classified
        // state region without introducing a writable GOT or a relative data relocation.
        unsafe {
            core::arch::asm!(
                "lla {address}, {symbol}",
                address = out(reg) address,
                symbol = sym __scriptos_credential_state_start,
                options(nostack, nomem)
            );
        }
        address
    }

    fn raw_page_ptr() -> *mut u8 {
        let address: u64;
        unsafe {
            core::arch::asm!(
                "lla {address}, {symbol}",
                address = out(reg) address,
                symbol = sym __scriptos_credential_raw_read_start,
                options(nostack, nomem)
            );
        }
        address as *mut u8
    }

    fn identity_page_ptr() -> *mut u8 {
        let address: u64;
        unsafe {
            core::arch::asm!(
                "lla {address}, {symbol}",
                address = out(reg) address,
                symbol = sym __scriptos_credential_identity_read_start,
                options(nostack, nomem)
            );
        }
        address as *mut u8
    }

    fn fail(stage: Stage, status: KernelStatus, ready: bool) -> ! {
        if ready {
            let _ = unsafe { invoke(TrapCall::process_exit_declare(status as u32, stage as u32)) };
        } else {
            let mut hash = blake3::Hasher::new();
            hash.update(b"ScriptOS Credential Failure v1\0");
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
    panic!("scriptos-credential requires the ScriptOS Native target");
}
