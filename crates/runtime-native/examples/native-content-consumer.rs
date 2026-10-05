//! Ordinary Native corpus consumer. No handles, services, allocator or CRT.
#![cfg_attr(target_os = "scriptos", no_std)]

#[cfg(target_os = "scriptos")]
runtime_native::scriptos_native_entry!(consume);

#[cfg(target_os = "scriptos")]
core::arch::global_asm!(".symver answer,answer@SOS_TEST_1");

#[cfg(target_os = "scriptos")]
extern "C" {
    fn answer() -> i32;
}

#[cfg(target_os = "scriptos")]
fn consume(context: runtime_native::StartupContext<'static>) -> ! {
    use runtime_native::{
        entry_contract_failure,
        trap::{invoke, TrapCall},
    };
    let data = context.data();
    // The fixture's entry contract takes exactly one argument and no environment.
    // Parsing validates the entire canonical sequence before this application runs.
    if data.header().entry_contract.bytes() != [0x77; 16]
        || data.header().argv_count != 1
        || data.argument(0) != Ok("native-content")
        || data.require_absent_provisioning().is_err()
        || !matches!(
            data.header().environment,
            shared::startup_abi::StartupEnvironment::NoEnvironment
        )
    {
        entry_contract_failure();
    }
    // SAFETY: the content contract is int answer(void), LP64, with no preconditions.
    // The exact versioned direct provider is bound before this entry executes.
    let status = unsafe { answer() };
    if status < 0 {
        entry_contract_failure();
    }
    // SAFETY: ProcessSelf is the required slot-0 entry grant; this exit request carries only
    // scalar status/selector words and no user-memory pointers or handle attachments.
    let _ = unsafe { invoke(TrapCall::process_exit_declare(status as u32, 0)) };
    // Accepted exit cannot return. A rejected/invalid result is a boundary failure.
    entry_contract_failure()
}
