//! Ordinary UART package Entry. The trusted Start adapter supplies its exact Device handle.
#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(target_os = "scriptos")]
runtime_native::scriptos_native_entry!(uart_main);

#[cfg(target_os = "scriptos")]
core::arch::global_asm!(include_str!(env!("SCRIPTOS_UART_NOTES_S")));

// Public descriptors use this Ordinary image page while input remains on the Secret stack.
#[cfg(target_os = "scriptos")]
core::arch::global_asm!(
    ".pushsection .bss.scriptos_uart_control, \"aw\", @nobits",
    ".balign 4096",
    ".global __scriptos_uart_control_start",
    "__scriptos_uart_control_start:",
    ".zero 4096",
    ".popsection",
);

#[cfg(target_os = "scriptos")]
fn uart_main(context: runtime_native::StartupContext<'static>) -> ! {
    use runtime_native::trap::{invoke, TrapCall};
    use scriptos_system_services::uart_runtime::{map_uart, run, UartRegisters};
    use shared::{
        kernel_abi::KernelStatus, startup_abi::StartupEnvironment,
        uart_driver::UART_ENTRY_CONTRACT_ID,
    };
    struct Registers(*mut u8);
    impl UartRegisters for Registers {
        fn read(&mut self, offset: usize) -> u8 {
            #[cfg(target_arch = "riscv64")]
            unsafe {
                core::arch::asm!("fence iorw, iorw", options(nostack))
            };
            unsafe { core::ptr::read_volatile(self.0.add(offset)) }
        }
        fn write(&mut self, offset: usize, value: u8) {
            unsafe { core::ptr::write_volatile(self.0.add(offset), value) };
            #[cfg(target_arch = "riscv64")]
            unsafe {
                core::arch::asm!("fence iorw, iorw", options(nostack))
            };
        }
    }
    let data = context.data();
    if data.header().entry_contract != UART_ENTRY_CONTRACT_ID
        || data.header().argv_count != 0
        || data.header().environment != StartupEnvironment::NoEnvironment
        || data.require_absent_provisioning().is_err()
    {
        runtime_native::entry_contract_failure();
    }
    let mut execute = |call| unsafe { invoke(call) };
    // SAFETY: this Entry takes the image control page once and keeps its exclusive borrow.
    let control_page = unsafe { &mut *control_page() };
    let result = map_uart(control_page, &mut execute)
        .and_then(|gva| run(Registers(gva as *mut u8), control_page, &mut execute));
    let status = result
        .err()
        .map(scriptos_system_services::kernel_call_failure_status)
        .unwrap_or(KernelStatus::Success);
    let _ = unsafe { invoke(TrapCall::process_exit_declare(status as u32, 0)) };
    runtime_native::entry_contract_failure()
}

#[cfg(target_os = "scriptos")]
fn control_page() -> *mut [u8; 4096] {
    extern "C" { static __scriptos_uart_control_start: u8; }
    let address: u64;
    // SAFETY: Entry alone owns the page-aligned zero-file-byte Ordinary .bss page.
    // PC-relative materialization follows the image's actual placement without a relocation.
    unsafe {
        core::arch::asm!("lla {address}, {symbol}", address = out(reg) address,
            symbol = sym __scriptos_uart_control_start, options(nostack, preserves_flags));
        address as *mut [u8; 4096]
    }
}

#[cfg(not(target_os = "scriptos"))]
fn main() {}
