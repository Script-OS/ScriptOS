//! C3 persistent raw-store root artifact boundary.
//!
//! This first target artifact proves the exact Native entry contract and two owner-local block
//! buffers. It deliberately publishes a typed boot failure until the authorized block/MM mount
//! state machine is complete; build admission is not mount readiness.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(all(target_os = "scriptos", not(target_endian = "little")))]
compile_error!("the ScriptOS raw-store root requires a little-endian target");
#[cfg(all(target_os = "scriptos", not(target_pointer_width = "64")))]
compile_error!("the ScriptOS raw-store root requires a 64-bit target");

#[cfg(target_os = "scriptos")]
use core::cell::UnsafeCell;
#[cfg(target_os = "scriptos")]
use runtime_native::{trap::invoke, StartupContext};
#[cfg(target_os = "scriptos")]
use scriptos_system_services::RawStoreBootstrapFailureStage;
#[cfg(target_os = "scriptos")]
use shared::{
    kernel_abi::KernelStatus,
    system_boot::{
        raw_store_failure_digest, RAW_STORE_BLOCK_BUFFER_PAGE_COUNT, RAW_STORE_ENTRY_CONTRACT_ID,
    },
};

#[cfg(target_os = "scriptos")]
const PAGE_BYTES: usize = 4096;
#[cfg(target_os = "scriptos")]
const BLOCK_BUFFER_BYTES: usize = RAW_STORE_BLOCK_BUFFER_PAGE_COUNT as usize * PAGE_BYTES;

#[cfg(target_os = "scriptos")]
#[repr(C, align(4096))]
struct RawStoreBlockBuffer(UnsafeCell<[u8; BLOCK_BUFFER_BYTES]>);

#[cfg(target_os = "scriptos")]
// SAFETY: the root has one thread and does not expose either buffer before SYSTEM MM seals its
// exact provider projection.
unsafe impl Sync for RawStoreBlockBuffer {}

#[cfg(target_os = "scriptos")]
#[link_section = ".scriptos.raw_store.read"]
#[no_mangle]
static BLOCK_READ_BUFFER: RawStoreBlockBuffer =
    RawStoreBlockBuffer(UnsafeCell::new([0; BLOCK_BUFFER_BYTES]));

#[cfg(target_os = "scriptos")]
#[link_section = ".scriptos.raw_store.write"]
#[no_mangle]
static BLOCK_WRITE_BUFFER: RawStoreBlockBuffer =
    RawStoreBlockBuffer(UnsafeCell::new([0; BLOCK_BUFFER_BYTES]));

#[cfg(target_os = "scriptos")]
runtime_native::scriptos_native_entry!(raw_store_main);

#[cfg(target_os = "scriptos")]
fn raw_store_main(context: StartupContext<'static>) -> ! {
    if context.data().header().entry_contract != RAW_STORE_ENTRY_CONTRACT_ID {
        fail_before_ready(
            RawStoreBootstrapFailureStage::EntryContract,
            KernelStatus::AbiRevisionMismatch,
        );
    }
    let _ = (BLOCK_READ_BUFFER.0.get(), BLOCK_WRITE_BUFFER.0.get());
    fail_before_ready(
        RawStoreBootstrapFailureStage::MountBootstrapUnavailable,
        KernelStatus::UnsupportedOperation,
    )
}

#[cfg(target_os = "scriptos")]
fn fail_before_ready(stage: RawStoreBootstrapFailureStage, status: KernelStatus) -> ! {
    let digest = raw_store_failure_digest(stage as u32, status as u32);
    if let Ok(call) = runtime_native::trap::TrapCall::boot_root_ready_failed(status as u32, digest)
    {
        let _ = invoke(call);
    }
    runtime_native::entry_contract_failure()
}

#[cfg(not(target_os = "scriptos"))]
fn main() {}
