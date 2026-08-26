//! C3 SYSTEM MM root: import the complete immutable boot registry before publishing Ready.
//!
//! The first revision deliberately has one bootstrap thread and a statically wired registry. It
//! performs no heap allocation, paging, VFS or ordinary IPC before the handoff linearization point.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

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
    kernel_call_failure_status, mm_boot_import_failure_status, verify_boot_memory_import_window,
};
#[cfg(target_os = "scriptos")]
use shared::{
    kernel_abi::{KernelStatus, MmInitializationFailureStage, RawHandle},
    system_boot::{
        mm_boot_memory_handoff_handle, mm_failure_digest, MM_BOOT_IMPORT_MAX_BYTES,
        MM_ENTRY_CONTRACT_ID,
    },
};

#[cfg(target_os = "scriptos")]
runtime_native::scriptos_native_entry!(mm_main);

#[cfg(target_os = "scriptos")]
fn mm_main(context: StartupContext<'static>) -> ! {
    if context.data().header().entry_contract != MM_ENTRY_CONTRACT_ID {
        fail_before_ready(
            MmInitializationFailureStage::EntryContract,
            KernelStatus::AbiRevisionMismatch,
        );
    }

    let handoff = mm_boot_memory_handoff_handle();
    let description = import_window_description(handoff).unwrap_or_else(|error| {
        fail_before_ready(
            MmInitializationFailureStage::ImportWindowDescribe,
            kernel_call_failure_status(error),
        )
    });

    if description.exact_byte_count() > MM_BOOT_IMPORT_MAX_BYTES as u64 {
        fail_before_ready(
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
        fail_before_ready(
            MmInitializationFailureStage::ImportWindowVerify,
            mm_boot_import_failure_status(error),
        )
    });
    let _verified_header = verified_window.header();

    // A borrowed verified view is not the final MM registry. Until the bounded private registry
    // builder is wired, publishing Ready would close the window and discard the only fact source.
    fail_before_ready(
        MmInitializationFailureStage::CandidateRegistryBuild,
        KernelStatus::UnsupportedOperation,
    )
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
fn fail_before_ready(stage: MmInitializationFailureStage, status: KernelStatus) -> ! {
    let digest = mm_failure_digest(stage as u32, status as u32);
    if let Ok(call) = TrapCall::boot_mm_initialization_failed(stage, status, digest) {
        let _ = invoke(call);
    }
    runtime_native::entry_contract_failure()
}

#[cfg(not(target_os = "scriptos"))]
fn main() {}
