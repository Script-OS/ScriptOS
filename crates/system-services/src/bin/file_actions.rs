//! Ordinary public File Actions; permissions come from real User/cwd capabilities.
#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]
#[cfg(target_os = "scriptos")]
core::arch::global_asm!(include_str!(env!("SCRIPTOS_FILE_ACTIONS_NOTES_S")));
#[cfg(target_os = "scriptos")]
mod native {
    use core::cell::UnsafeCell;
    use runtime_native::{
        trap::{invoke, TrapCall},
        StartupContext,
    };
    use scriptos_system_services::file_actions_runtime::{self, State};
    use shared::{file_actions as entry, startup_abi::StartupEnvironment};
    struct Local<T>(UnsafeCell<T>);
    unsafe impl<T> Sync for Local<T> {}
    static STATE: Local<State> = Local(UnsafeCell::new(State::new()));
    #[repr(align(4096))]
    struct Page([u8; 4096]);
    static CONTROL: Local<Page> = Local(UnsafeCell::new(Page([0; 4096])));
    extern "C" {
        static __scriptos_file_actions_vfs_buffer_start: u8;
    }
    fn window() -> *mut u8 {
        let address: u64;
        unsafe {
            core::arch::asm!("lla {address}, {symbol}",address=out(reg)address,
 symbol=sym __scriptos_file_actions_vfs_buffer_start,options(nostack,nomem));
        }
        address as *mut u8
    }
    runtime_native::scriptos_native_entry!(main);
    fn main(context: StartupContext<'static>) -> ! {
        let data = context.data();
        let header = data.header();
        if header.entry_contract != entry::ENTRY_ID
            || header.environment != StartupEnvironment::NoEnvironment
            || data.require_absent_provisioning().is_err()
        {
            runtime_native::entry_contract_failure();
        }
        let mut arguments = [""; shared::startup_abi::STARTUP_ARG_MAX_COUNT];
        let count = header.argv_count as usize;
        for (i, a) in arguments[..count].iter_mut().enumerate() {
            *a = data
                .argument(i)
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        }
        let state = unsafe { &mut *STATE.0.get() };
        let control = unsafe { &mut (*CONTROL.0.get()).0 };
        let mut execute = |c| unsafe { invoke(c) };
        let result = unsafe {
            file_actions_runtime::run(state, &arguments[..count], window(), control, &mut execute)
        };
        let code = match result {
            Ok(()) => 0,
            Err(e) => file_actions_runtime::report(
                arguments.first().and_then(|n| entry::Command::parse(n)),
                &e,
                state.committed,
                control,
                &mut execute,
            )
            .unwrap_or(1),
        };
        let _ = unsafe { invoke(TrapCall::process_exit_declare(code, 0)) };
        runtime_native::entry_contract_failure()
    }
}
#[cfg(not(target_os = "scriptos"))]
fn main() {}
