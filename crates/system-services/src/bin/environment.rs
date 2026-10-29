//! NORMAL local SYSTEM Environment. This ordinary provider never inherits environment itself.
#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]
#[cfg(target_os = "scriptos")]
core::arch::global_asm!(include_str!(env!("SCRIPTOS_ENVIRONMENT_NOTES_S")));
#[cfg(target_os = "scriptos")]
mod native {
    use runtime_native::{
        trap::{invoke, BootMonotonicInstant, IpcWaitResult, KernelCallError, TrapCall},
        StartupContext, SyncCell,
    };
    use scriptos_system_services::{
        environment_runtime::{self, State},
        kernel_call_failure_status,
    };
    use shared::{environment_service as env, kernel_abi::*, startup_abi::StartupEnvironment};
    static STATE: SyncCell<State> = SyncCell::new(State::new());
    extern "C" {
        static __scriptos_environment_raw_buffer_start: u8;
    }
    runtime_native::scriptos_native_entry!(environment_main);
    fn environment_main(context: StartupContext<'static>) -> ! {
        let data = context.data();
        let header = data.header();
        if header.entry_contract != env::ENTRY_ID
            || header.argv_count != 0
            || header.environment != StartupEnvironment::NoEnvironment
        {
            fail(1, KernelStatus::AbiRevisionMismatch);
        }
        let bindings = data
            .service_provisioning()
            .ok()
            .and_then(shared::service_bindings::ServiceBindings::parse)
            .unwrap_or_else(|| fail(1, KernelStatus::InvalidDescriptor));
        let handles = env::initial_handles();
        let page = page();
        let buffer = environment_runtime::acquire(handles, page as u64)
            .unwrap_or_else(|e| fail(2, kernel_call_failure_status(e)));
        let state = STATE.get();
        unsafe { environment_runtime::recover(state, handles, buffer, page) }
            .unwrap_or_else(|_| fail(3, KernelStatus::WrongState));
        // SAFETY: recovery has returned the Raw window and this linker-owned page is exclusive.
        environment_runtime::ready(handles, unsafe { &mut *(page as *mut [u8; 4096]) })
            .unwrap_or_else(|e| fail(4, kernel_call_failure_status(e)));
        let mut sequence = 0;
        loop {
            let instant = unsafe { invoke(TrapCall::clock_now(handles[2]).unwrap()) }
                .and_then(BootMonotonicInstant::from_call_success)
                .unwrap_or_else(|e| fail(5, kernel_call_failure_status(e)));
            let end = instant
                .checked_add_ticks(env::CALL_TICKS)
                .unwrap_or_else(|| fail(5, KernelStatus::ResourceExhausted));
            let wait = TrapCall::wait_endpoint_request(handles[3], sequence, end)
                .unwrap_or_else(|s| fail(5, s));
            match unsafe { invoke(wait) }.and_then(IpcWaitResult::from_endpoint_call_success) {
                Ok(o) => sequence = o.readiness_sequence(),
                Err(KernelCallError::Kernel(
                    KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                )) => continue,
                Err(e) => fail(5, kernel_call_failure_status(e)),
            };
            unsafe { environment_runtime::receive(handles, bindings.own(), state, buffer, page) }
                .unwrap_or_else(|e| fail(6, kernel_call_failure_status(e)));
        }
    }
    fn page() -> *mut u8 {
        let a: u64;
        unsafe {
            core::arch::asm!("lla {a}, {symbol}",a=out(reg)a,symbol=sym __scriptos_environment_raw_buffer_start,options(nostack,nomem));
        }
        a as *mut u8
    }
    fn fail(stage: u32, status: KernelStatus) -> ! {
        let _ = unsafe { invoke(TrapCall::process_exit_declare(status as u32, stage)) };
        runtime_native::entry_contract_failure()
    }
}
#[cfg(not(target_os = "scriptos"))]
fn main() {
    panic!("requires ScriptOS Native")
}
