//! NORMAL user-independent VFS provider, with its original domain8 and MM owner.
#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]
extern crate alloc;
#[cfg(target_os = "scriptos")]
core::arch::global_asm!(include_str!(env!("SCRIPTOS_VFS_NOTES_S")));
#[cfg(target_os = "scriptos")]
mod native {
    use runtime_native::{
        heap::{NativeHeap, Owner, Page, PAGE},
        memory::AnonymousMemory,
        trap::{invoke, BootMonotonicInstant, IpcWaitResult, KernelCallError, TrapCall},
        StartupContext, SyncCell,
    };
    use scriptos_system_services::{
        kernel_call_failure_status,
        native_allocator::{AllocationFailure, NativeAllocator},
        vfs_provider::{self, State},
    };
    use shared::{kernel_abi::*, startup_abi::StartupEnvironment, vfs_service as vfs};
    // The allocator ceiling does not enlarge this provider's approved 2MiB arena.
    const HEAP_PAGES: usize = 2 * 1024 * 1024 / PAGE;
    static PAGES: SyncCell<[Page; HEAP_PAGES]> =
        SyncCell::new([const { Page::EMPTY }; HEAP_PAGES]);
    static STATE: SyncCell<State> = SyncCell::new(State::new());
    struct HeapAllocationFailure;
    impl AllocationFailure for HeapAllocationFailure {
        fn fail(error: KernelCallError) -> ! {
            heap_failure(error)
        }
    }
    #[global_allocator]
    static HEAP: NativeAllocator<HeapAllocationFailure> = NativeAllocator::new();
    extern "C" {
        static __scriptos_vfs_raw_buffer_start: u8;
    }
    runtime_native::scriptos_native_entry!(vfs_main);
    fn heap_failure(e: KernelCallError) -> ! {
        fail(2, kernel_call_failure_status(e))
    }
    fn vfs_main(context: StartupContext<'static>) -> ! {
        let data = context.data();
        let h = data.header();
        if h.entry_contract != vfs::ENTRY_ID
            || h.argv_count != 0
            || h.environment != StartupEnvironment::NoEnvironment
        {
            fail(1, KernelStatus::AbiRevisionMismatch);
        }
        let bindings = data
            .service_provisioning()
            .ok()
            .and_then(shared::service_bindings::ServiceBindings::parse)
            .unwrap_or_else(|| fail(1, KernelStatus::InvalidDescriptor));
        let handles = vfs::initial_handles();
        let page = page();
        let buffer = vfs_provider::acquire(handles, page as u64)
            .unwrap_or_else(|e| fail(2, kernel_call_failure_status(e)));
        let now = unsafe { invoke(TrapCall::clock_now(handles[2]).unwrap()) }
            .and_then(BootMonotonicInstant::from_call_success)
            .unwrap_or_else(|e| heap_failure(e));
        let client = AnonymousMemory::new(
            handles[0],
            handles[2],
            handles[5],
            1,
            vfs::CALL_TICKS,
            vfs::CALL_TICKS,
        )
        .unwrap_or_else(|_| fail(2, KernelStatus::InvalidDescriptor));
        let heap = unsafe {
            NativeHeap::new(
                client,
                PAGES.get(),
                Owner {
                    thread: 1,
                    epoch: u64::from(now.clock_epoch()),
                },
                1,
            )
        }
        .unwrap_or_else(|_| fail(2, KernelStatus::InvalidDescriptor));
        HEAP.install(heap);
        let state = STATE.get();
        unsafe { vfs_provider::recover(state, handles, buffer, page) }
            .unwrap_or_else(|_| fail(3, KernelStatus::WrongState));
        // SAFETY: recovery returned the Source window before Ready; page is the exclusive
        // linker-owned Ordinary page used for its descriptor.
        vfs_provider::ready(handles, unsafe { &mut *(page as *mut [u8; 4096]) })
            .unwrap_or_else(|e| fail(4, kernel_call_failure_status(e)));
        let mut sequence = 0;
        loop {
            let now = unsafe { invoke(TrapCall::clock_now(handles[2]).unwrap()) }
                .and_then(BootMonotonicInstant::from_call_success)
                .unwrap_or_else(|e| heap_failure(e));
            let end = now
                .checked_add_ticks(vfs::CALL_TICKS)
                .unwrap_or_else(|| fail(5, KernelStatus::ResourceExhausted));
            let wait = TrapCall::wait_endpoint_request(handles[3], sequence, end)
                .unwrap_or_else(|s| fail(5, s));
            match unsafe { invoke(wait) }.and_then(IpcWaitResult::from_endpoint_call_success) {
                Ok(v) => sequence = v.readiness_sequence(),
                Err(KernelCallError::Kernel(
                    KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                )) => continue,
                Err(e) => fail(5, kernel_call_failure_status(e)),
            };
            unsafe { vfs_provider::receive(handles, bindings.own(), state, buffer, page) }
                .unwrap_or_else(|e| fail(6, kernel_call_failure_status(e)));
        }
    }
    fn page() -> *mut u8 {
        let a: u64;
        unsafe {
            core::arch::asm!("lla {a}, {symbol}",a=out(reg)a,symbol=sym __scriptos_vfs_raw_buffer_start,options(nostack,nomem));
        }
        a as *mut u8
    }
    fn fail(stage: u32, status: KernelStatus) -> ! {
        let _ = unsafe { invoke(TrapCall::process_exit_declare(status as u32, stage)) };
        runtime_native::entry_contract_failure()
    }
}
#[cfg(not(target_os = "scriptos"))]
fn main() {
    panic!("requires ScriptOS Native")
}
