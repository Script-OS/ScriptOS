//! C3 SYSTEM MM root: import the complete immutable boot registry before publishing Ready.
//!
//! The first revision deliberately has one bootstrap thread and a statically wired registry. It
//! performs no heap allocation, paging, VFS or ordinary IPC before the handoff linearization point.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(target_os = "scriptos")]
use core::{cell::UnsafeCell, hint::spin_loop};

#[cfg(all(target_os = "scriptos", not(target_endian = "little")))]
compile_error!("the ScriptOS boot-memory import stream currently requires a little-endian target");
#[cfg(all(target_os = "scriptos", not(target_pointer_width = "64")))]
compile_error!("the ScriptOS boot-memory import window currently requires a 64-bit target");

#[cfg(target_os = "scriptos")]
use runtime_native::{
    trap::{invoke, BootMemoryImportWindowDescription, KernelCallError, TrapCall},
    StartupContext,
};
#[cfg(target_os = "scriptos")]
use scriptos_system_services::{
    kernel_call_failure_status, mm_boot_import_failure_status, mm_boot_registry_failure_status,
    mm_registry::C3MmBootRegistry, verify_boot_memory_import_window,
};
#[cfg(target_os = "scriptos")]
use shared::{
    kernel_abi::{KernelStatus, MmInitializationFailureStage, RawHandle},
    system_boot::{
        mm_boot_memory_handoff_handle, mm_failure_digest, mm_ready_contract_digest,
        MM_BOOT_IMPORT_MAX_BYTES, MM_ENTRY_CONTRACT_ID,
    },
};

#[cfg(target_os = "scriptos")]
struct RegistryCell(UnsafeCell<C3MmBootRegistry>);

#[cfg(target_os = "scriptos")]
// SAFETY: the v1 MM has one bootstrap thread; every access remains in that thread until the
// registry becomes Active. Future workers must replace this with the MM's own explicit lock.
unsafe impl Sync for RegistryCell {}

#[cfg(target_os = "scriptos")]
static REGISTRY: RegistryCell = RegistryCell(UnsafeCell::new(C3MmBootRegistry::new()));

#[cfg(target_os = "scriptos")]
runtime_native::scriptos_native_entry!(mm_main);

#[cfg(target_os = "scriptos")]
fn mm_main(context: StartupContext<'static>) -> ! {
    if context.data().header().entry_contract != MM_ENTRY_CONTRACT_ID {
        park_initialization_pending(
            MmInitializationFailureStage::EntryContract,
            KernelStatus::AbiRevisionMismatch,
        );
    }

    let handoff = mm_boot_memory_handoff_handle();
    let description = import_window_description(handoff).unwrap_or_else(|error| {
        park_initialization_pending(
            MmInitializationFailureStage::ImportWindowDescribe,
            kernel_call_failure_status(error),
        )
    });

    if description.exact_byte_count() > MM_BOOT_IMPORT_MAX_BYTES as u64 {
        park_initialization_pending(
            MmInitializationFailureStage::ImportWindowVerify,
            KernelStatus::ResourceExhausted,
        );
    }
    let word_count = description.exact_byte_count() as usize / core::mem::size_of::<u64>();
    // SAFETY: ImportWindowDescribe is trusted kernel output for the current exact MM AddressSpace.
    // The typed decoder has checked page alignment, word alignment and range overflow; the profile
    // ceiling above bounds the slice. The handoff keeps this `RO+NX` mapping live until Ready or an
    // authorized teardown, and this bootstrap thread does not retain the slice past either point.
    let words =
        unsafe { core::slice::from_raw_parts(description.window_gva() as *const u64, word_count) };
    let verified_window = verify_boot_memory_import_window(
        words,
        description.schema_revision(),
        description.exact_byte_count(),
    )
    .unwrap_or_else(|error| {
        park_initialization_pending(
            MmInitializationFailureStage::ImportWindowVerify,
            mm_boot_import_failure_status(error),
        )
    });
    let registry = private_registry();
    registry.stage(verified_window).unwrap_or_else(|error| {
        park_initialization_pending(
            MmInitializationFailureStage::CandidateRegistryBuild,
            mm_boot_registry_failure_status(error),
        )
    });

    loop {
        let ready =
            TrapCall::boot_root_ready(mm_ready_contract_digest()).unwrap_or_else(|status| {
                park_initialization_pending(MmInitializationFailureStage::ReadyPrepare, status)
            });
        match invoke(ready).and_then(|result| result.expect_empty()) {
            Ok(()) => {
                registry
                    .mark_ready()
                    .unwrap_or_else(|_| runtime_native::entry_contract_failure());
                break;
            }
            Err(error) => {
                report_initialization_failure(
                    MmInitializationFailureStage::ReadyPrepare,
                    kernel_call_failure_status(error),
                );
                yield_once();
            }
        }
    }

    loop {
        yield_once();
    }
}

#[cfg(target_os = "scriptos")]
fn private_registry() -> &'static mut C3MmBootRegistry {
    // SAFETY: `RegistryCell` has a single SYSTEM MM bootstrap-thread owner in v1.
    unsafe { &mut *REGISTRY.0.get() }
}

#[cfg(target_os = "scriptos")]
fn import_window_description(
    handoff: RawHandle,
) -> Result<BootMemoryImportWindowDescription, KernelCallError> {
    let call =
        TrapCall::boot_memory_import_window_describe(handoff).map_err(KernelCallError::Kernel)?;
    invoke(call).and_then(BootMemoryImportWindowDescription::from_call_success)
}

#[cfg(target_os = "scriptos")]
fn report_initialization_failure(stage: MmInitializationFailureStage, status: KernelStatus) {
    let digest = mm_failure_digest(stage as u32, status as u32);
    let call = TrapCall::boot_mm_initialization_failed(stage, status, digest)
        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
    invoke(call)
        .and_then(|result| result.expect_empty())
        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
}

#[cfg(target_os = "scriptos")]
fn park_initialization_pending(stage: MmInitializationFailureStage, status: KernelStatus) -> ! {
    report_initialization_failure(stage, status);
    loop {
        yield_once();
    }
}

#[cfg(target_os = "scriptos")]
fn yield_once() {
    match invoke(TrapCall::yield_now()).and_then(|result| result.expect_empty()) {
        Ok(()) => {}
        Err(_) => {
            // Avoid a compiler-generated tight empty loop if the ABI boundary itself is broken.
            spin_loop();
            runtime_native::entry_contract_failure();
        }
    }
}

#[cfg(not(target_os = "scriptos"))]
fn main() {}
