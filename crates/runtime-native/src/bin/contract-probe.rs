//! Ordinary test PackageRevision used to prove the Native Rust target and EntryContract chain.
//!
//! This is not a BootServiceSet implementation and is never a machine-policy fallback root.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(target_os = "scriptos")]
use runtime_native::StartupContext;

#[cfg(target_os = "scriptos")]
runtime_native::scriptos_native_entry!(probe_main);

#[cfg(target_os = "scriptos")]
fn probe_main(context: StartupContext<'static>) -> ! {
    let data = context.data();
    let _ = data.header().entry_contract;
    let _ = data.argument(0);
    // SAFETY: Yield has no user-memory range or mapping effect.
    let _ = unsafe { runtime_native::trap::invoke(runtime_native::trap::TrapCall::yield_now()) };
    loop {
        core::hint::spin_loop();
    }
}

#[cfg(not(target_os = "scriptos"))]
fn main() {}
