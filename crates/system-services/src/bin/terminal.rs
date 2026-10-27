//! Ordinary C3 Terminal Entry. No Device, authentication, admission or shell launch authority.
#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(target_os = "scriptos")]
runtime_native::scriptos_native_entry!(terminal_main);
#[cfg(target_os = "scriptos")]
core::arch::global_asm!(include_str!(env!("SCRIPTOS_TERMINAL_NOTES_S")));

// Public descriptors use this Ordinary image page while input remains on the Secret stack.
#[cfg(target_os = "scriptos")]
core::arch::global_asm!(
    ".pushsection .bss.scriptos_terminal_control, \"aw\", @nobits",
    ".balign 4096",
    ".global __scriptos_terminal_control_start",
    "__scriptos_terminal_control_start:",
    ".zero 4096",
    ".popsection",
);

#[cfg(target_os = "scriptos")]
fn terminal_main(context: runtime_native::StartupContext<'static>) -> ! {
    use runtime_native::trap::{invoke, TrapCall};
    use shared::{startup_abi::StartupEnvironment, terminal_service::TERMINAL_ENTRY_CONTRACT_ID};
    let data = context.data();
    if data.header().entry_contract != TERMINAL_ENTRY_CONTRACT_ID || data.header().argv_count != 0
        || data.header().environment != StartupEnvironment::NoEnvironment
        || data.service_provisioning().ok()
            .and_then(shared::service_bindings::ServiceBindings::parse).is_none()
    { runtime_native::entry_contract_failure(); }
    // SAFETY: this Entry takes the image control page once and keeps its exclusive borrow.
    let control_page = unsafe { &mut *control_page() };
    let result = scriptos_system_services::terminal_runtime::run_interactive(control_page, &mut |call| unsafe { invoke(call) });
    let status = result.err().map(scriptos_system_services::kernel_call_failure_status)
        .unwrap_or(shared::kernel_abi::KernelStatus::Success);
    let _ = unsafe { invoke(TrapCall::process_exit_declare(status as u32, 0)) };
    runtime_native::entry_contract_failure()
}

#[cfg(target_os = "scriptos")]
fn control_page() -> *mut [u8; 4096] {
    extern "C" { static __scriptos_terminal_control_start: u8; }
    let address: u64;
    // SAFETY: Entry alone owns the page-aligned zero-file-byte Ordinary .bss page.
    // PC-relative materialization follows the image's actual placement without a relocation.
    unsafe {
        core::arch::asm!("lla {address}, {symbol}", address = out(reg) address,
            symbol = sym __scriptos_terminal_control_start, options(nostack, preserves_flags));
        address as *mut [u8; 4096]
    }
}

#[cfg(not(target_os = "scriptos"))]
fn main() {}
