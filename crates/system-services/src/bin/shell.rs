//! Ordinary User shell, entered only through the common Native startup contract.
#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]
#[cfg(target_os = "scriptos")]
core::arch::global_asm!(include_str!(env!("SCRIPTOS_SHELL_NOTES_S")));
#[cfg(target_os = "scriptos")]
mod native {
    use core::cell::UnsafeCell;
    use runtime_native::{
        trap::{invoke, TrapCall},
        StartupContext,
    };
    use scriptos_system_services::shell_runtime::{self, State};
    use shared::{
        environment_service as env, kernel_abi::KernelStatus, startup_abi::StartupEnvironment,
    };
    struct Local<T>(UnsafeCell<T>);
    unsafe impl<T> Sync for Local<T> {}
    static STATE: Local<State> = Local(UnsafeCell::new(State::new()));
    #[repr(align(4096))]
    struct Page([u8; 4096]);
    static CONTROL: Local<Page> = Local(UnsafeCell::new(Page([0; 4096])));
    extern "C" {
        static __scriptos_shell_vfs_buffer_start: u8;
        static __scriptos_shell_environment_buffer_start: u8;
    }
    fn windows() -> (*mut u8, *mut u8) {
        let vfs: u64;
        let environment: u64;
        unsafe {
            core::arch::asm!("lla {vfs}, {vfs_symbol}","lla {environment}, {environment_symbol}",
            vfs=out(reg)vfs,environment=out(reg)environment,
            vfs_symbol=sym __scriptos_shell_vfs_buffer_start,
            environment_symbol=sym __scriptos_shell_environment_buffer_start,options(nostack,nomem));
        }
        (vfs as *mut u8, environment as *mut u8)
    }
    runtime_native::scriptos_native_entry!(shell_main);
    fn shell_main(context: StartupContext<'static>) -> ! {
        let data = context.data();
        if data.header().entry_contract != shared::shell_entry::ENTRY_ID
            || data.header().argv_count != 0
            || data.require_absent_provisioning().is_err()
        {
            runtime_native::entry_contract_failure();
        }
        let StartupEnvironment::EnvBlock {
            va,
            bytes,
            abi_revision: 1,
            view_digest,
            ..
        } = data.header().environment
        else {
            runtime_native::entry_contract_failure()
        };
        if bytes as usize > env::BLOCK_MAX || (bytes as usize) < env::BLOCK_HEADER + env::MAP_HEADER
        {
            runtime_native::entry_contract_failure();
        }
        // StartCommit publishes this independent immutable RO+NX mapping for process lifetime.
        let block = unsafe { core::slice::from_raw_parts(va as *const u8, bytes as usize) };
        if shared::raw_store::raw_store_object_id(block) != view_digest {
            runtime_native::entry_contract_failure();
        }
        let _environment = env::Map::parse(&block[env::BLOCK_HEADER..], false)
            .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        let (vfs_page, environment_page) = windows();
        let result = unsafe {
            shell_runtime::run(
                &mut *STATE.0.get(),
                vfs_page,
                environment_page,
                &mut (*CONTROL.0.get()).0,
                &mut |c| invoke(c),
            )
        };
        let status = result
            .err()
            .map(scriptos_system_services::kernel_call_failure_status)
            .unwrap_or(KernelStatus::Success);
        let _ = unsafe { invoke(TrapCall::process_exit_declare(status as u32, 0)) };
        runtime_native::entry_contract_failure()
    }
}
#[cfg(not(target_os = "scriptos"))]
fn main() {}
