//! C3 SYSTEM MM root: import the complete immutable boot registry before publishing Ready.
//!
//! The first revision deliberately has one bootstrap thread and a statically wired registry. It
//! performs no heap allocation, paging, VFS or ordinary IPC before the handoff linearization point.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(target_os = "scriptos")]
use core::{cell::UnsafeCell, sync::atomic::fence, sync::atomic::Ordering};
#[cfg(target_os = "scriptos")]
use runtime_native::{
    trap::{
        invoke, BootMemorySnapshotChunk, BootMemorySnapshotDescription, KernelCallError, TrapCall,
    },
    StartupContext,
};
#[cfg(target_os = "scriptos")]
use scriptos_system_services::{
    kernel_call_failure_status, mm_boot_import_failure_status, stage_boot_memory_import,
    MmBootstrapFailureStage,
};
#[cfg(target_os = "scriptos")]
use shared::{
    kernel_abi::{KernelStatus, RawHandle},
    system_boot::{
        mm_boot_memory_handoff_handle, mm_failure_digest, mm_ready_contract_digest,
        MM_BOOT_IMPORT_MAX_WORDS, MM_ENTRY_CONTRACT_ID,
    },
};

#[cfg(target_os = "scriptos")]
struct WiredImportStorage(UnsafeCell<[u64; MM_BOOT_IMPORT_MAX_WORDS]>);

// SAFETY: MM v1 has exactly one bootstrap thread. The storage is never handed to another thread,
// and after Ready it is immutable for the lifetime of this process.
#[cfg(target_os = "scriptos")]
unsafe impl Sync for WiredImportStorage {}

#[cfg(target_os = "scriptos")]
static IMPORT_STORAGE: WiredImportStorage =
    WiredImportStorage(UnsafeCell::new([0; MM_BOOT_IMPORT_MAX_WORDS]));

#[cfg(target_os = "scriptos")]
runtime_native::scriptos_native_entry!(mm_main);

#[cfg(target_os = "scriptos")]
fn mm_main(context: StartupContext<'static>) -> ! {
    if context.data().header().entry_contract != MM_ENTRY_CONTRACT_ID {
        fail_before_ready(
            MmBootstrapFailureStage::EntryContract,
            KernelStatus::AbiRevisionMismatch,
        );
    }

    let handoff = mm_boot_memory_handoff_handle();
    let description = snapshot_description(handoff).unwrap_or_else(|error| {
        fail_before_ready(
            MmBootstrapFailureStage::SnapshotDescribe,
            kernel_call_failure_status(error),
        )
    });

    // SAFETY: the single bootstrap thread is the only accessor until this function publishes
    // Ready. Afterwards the exact initialized prefix remains immutable and this mutable reference
    // is never produced again.
    let storage = unsafe { &mut *IMPORT_STORAGE.0.get() };
    let registry = stage_boot_memory_import(
        storage,
        description.schema_revision(),
        description.logical_word_count(),
        |chunk_index| snapshot_chunk(handoff, chunk_index).map(BootMemorySnapshotChunk::words),
    )
    .unwrap_or_else(|error| {
        fail_before_ready(
            match error {
                scriptos_system_services::MmBootImportError::Kernel(_) => {
                    MmBootstrapFailureStage::SnapshotRead
                }
                scriptos_system_services::MmBootImportError::Stream(_) => {
                    MmBootstrapFailureStage::SnapshotVerify
                }
            },
            mm_boot_import_failure_status(error),
        )
    });

    // Keep the verified view live through the Ready ecall and publish all preceding registry
    // stores before another hart may observe a dependent root as StartEligible.
    let _verified_header = registry.header();
    fence(Ordering::Release);
    let ready = TrapCall::boot_root_ready(mm_ready_contract_digest())
        .unwrap_or_else(|status| fail_before_ready(MmBootstrapFailureStage::Ready, status));
    match invoke(ready) {
        Ok(result) => {
            if result.expect_empty().is_err() {
                fail_after_possible_ready();
            }
        }
        Err(error) => fail_before_ready(
            MmBootstrapFailureStage::Ready,
            kernel_call_failure_status(error),
        ),
    }

    loop {
        let _ = invoke(TrapCall::yield_now());
    }
}

#[cfg(target_os = "scriptos")]
fn snapshot_description(
    handoff: RawHandle,
) -> Result<BootMemorySnapshotDescription, KernelCallError> {
    let call = TrapCall::boot_memory_snapshot_describe(handoff).map_err(KernelCallError::Kernel)?;
    invoke(call).and_then(BootMemorySnapshotDescription::from_call_success)
}

#[cfg(target_os = "scriptos")]
fn snapshot_chunk(
    handoff: RawHandle,
    chunk_index: u64,
) -> Result<BootMemorySnapshotChunk, KernelCallError> {
    let call = TrapCall::boot_memory_snapshot_read(handoff, chunk_index)
        .map_err(KernelCallError::Kernel)?;
    invoke(call).map(BootMemorySnapshotChunk::from_call_success)
}

#[cfg(target_os = "scriptos")]
fn fail_before_ready(stage: MmBootstrapFailureStage, status: KernelStatus) -> ! {
    let digest = mm_failure_digest(stage as u32, status as u32);
    if let Ok(call) = TrapCall::boot_root_ready_failed(status as u32, digest) {
        let _ = invoke(call);
    }
    runtime_native::entry_contract_failure()
}

#[cfg(target_os = "scriptos")]
fn fail_after_possible_ready() -> ! {
    let call = TrapCall::process_exit_declare(
        KernelStatus::AbiRevisionMismatch as u32,
        MmBootstrapFailureStage::ReadyBoundary as u32,
    );
    let _ = invoke(call);
    runtime_native::entry_contract_failure()
}

#[cfg(not(target_os = "scriptos"))]
fn main() {}
