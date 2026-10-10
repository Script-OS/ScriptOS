//! Per-workspace bootstrap assembler preparation seed.
//!
//! Entry reads the StartupData assembler selector, acquires two Ordinary MM windows, then
//! prepares (Head recover, catalog receipt/range, persist), then reads an optional machine-pinned
//! source in the same NativeHeap scratch.
//! The allocation, committed pages and Virtual reservation are released before Ready/idle.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(all(target_os = "scriptos", not(feature = "c4-memory-import")))]
compile_error!("Assembler requires the C4 Native heap and MM interface");

#[cfg(all(target_os = "scriptos", feature = "c4-memory-import"))]
mod native {
    use core::{cell::UnsafeCell, mem::MaybeUninit};
    use runtime_native::{
        heap::{NativeHeap, Owner, Page, PAGE},
        memory::AnonymousMemory,
        trap::{
            invoke, process_boot_context_from_call_success, BootMonotonicInstant, KernelCallError,
            KernelCallSuccess, TrapCall,
        },
        StartupContext,
    };
    use scriptos_system_services::{
        assembler_catalog, assembler_prepare, assembler_raw, assembler_runtime, bootstrap_heap,
        kernel_call_failure_status,
    };
    use shared::{bootstrap_preparation::MAX_BYTES, kernel_abi::KernelStatus, system_boot::*};

    #[cfg(feature = "m1-boot")]
    mod machine_assembler {
        include!(env!("SCRIPTOS_M1_ASSEMBLER_PROFILE_RS"));
    }
    #[cfg(feature = "m1-boot")]
    const RUNTIME_ASSEMBLER_ROLE: u64 = machine_assembler::ROOT_ROLE;
    #[cfg(not(feature = "m1-boot"))]
    const RUNTIME_ASSEMBLER_ROLE: u64 = QEMU_VIRT_M1_ROOT_ROLE_IDS[ASSEMBLER_ROOT_INDEX];
    #[cfg(feature = "m1-boot")]
    fn runtime_ready_contract_digest() -> [u8; 32] {
        m1_assembler_ready_contract_digest(machine_assembler::profile())
    }
    #[cfg(not(feature = "m1-boot"))]
    fn runtime_ready_contract_digest() -> [u8; 32] {
        assembler_ready_contract_digest()
    }
    // Bind side, actual local role, complete RawStore input and exact source selection in readonly LOAD.
    #[cfg(feature = "m1-boot")]
    #[no_mangle]
    #[link_section = ".scriptos.assembler.profile"]
    pub static __scriptos_m1_assembler_build_profile: [u8;
        shared::boot_policy::M1AssemblerRootBuildProfile::ELF_METADATA_BYTES] =
        machine_assembler::PROFILE_METADATA;

    #[repr(transparent)]
    struct Local<T>(UnsafeCell<T>);
    // Entry and the complete bootstrap run on the sole initial Thread.
    unsafe impl<T> Sync for Local<T> {}

    const MAX_SCRATCH_BYTES: usize = shared::boot_native_source::MAX_SOURCE_BYTES;
    const PREPARATION_HEAP_PAGES: usize = MAX_SCRATCH_BYTES.div_ceil(PAGE);
    const _: () = assert!(MAX_SCRATCH_BYTES >= MAX_BYTES);
    static HEAP_PAGES: Local<[Page; PREPARATION_HEAP_PAGES]> = Local(UnsafeCell::new(
        [const { Page::EMPTY }; PREPARATION_HEAP_PAGES],
    ));
    static HEAP: Local<MaybeUninit<NativeHeap<'static>>> =
        Local(UnsafeCell::new(MaybeUninit::uninit()));

    #[derive(Clone, Copy)]
    #[repr(u32)]
    enum Stage {
        Entry = 1,
        Clock = 2,
        Context = 3,
        Memory = 4,
        Recover = 6,
        Catalog = 7,
        Persist = 8,
        Ready = 9,
        Idle = 10,
        Heap = 11,
        Source = 12,
        PackageContent = 13,
    }

    extern "C" {
        static __scriptos_assembler_catalog_read_start: u8;
        static __scriptos_assembler_raw_read_start: u8;
    }

    runtime_native::scriptos_native_entry!(assembler_main);

    fn assembler_main(context: StartupContext<'static>) -> ! {
        let selector = assembler_runtime::boot_selector(context.data())
            .unwrap_or_else(|status| fail(Stage::Entry, status, false));
        let expected = selector.binding();
        let source = selector.source_selection();
        #[cfg(feature = "m1-boot")]
        if source != machine_assembler::profile().source_selection() {
            fail(Stage::Entry, KernelStatus::OperationDenied, false);
        }
        #[cfg(not(feature = "m1-boot"))]
        if source.is_some() {
            fail(Stage::Entry, KernelStatus::OperationDenied, false);
        }
        let scratch_bytes = source
            .map_or(0, |source| source.source_bytes() as usize)
            .max(if source.is_some() {
                shared::package_record::MAX_BYTES
            } else {
                MAX_BYTES
            });
        let heap_pages = scratch_bytes.div_ceil(PAGE);

        let handles = assembler_initial_handles();
        let current_now = now(handles[ASSEMBLER_CLOCK_SLOT as usize])
            .unwrap_or_else(|error| fail(Stage::Clock, kernel_call_failure_status(error), false));
        let deadline = current_now
            .checked_add_ticks(ASSEMBLER_CALL_DEADLINE_TICKS)
            .unwrap_or_else(|| fail(Stage::Clock, KernelStatus::ResourceExhausted, false));
        let own = unsafe {
            invoke(
                TrapCall::process_describe_boot_context(
                    handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
                    deadline,
                )
                .unwrap_or_else(|status| fail(Stage::Context, status, false)),
            )
        }
        .and_then(process_boot_context_from_call_success)
        .unwrap_or_else(|error| fail(Stage::Context, kernel_call_failure_status(error), false));
        if own.root_role() != RUNTIME_ASSEMBLER_ROLE
            || source.is_some_and(|source| source.workspace() != own.system_workspace())
        {
            fail(Stage::Context, KernelStatus::OperationDenied, false);
        }

        let catalog_page = catalog_page_ptr();
        let raw_page = raw_page_ptr();
        let buffers = assembler_runtime::acquire_windows(catalog_page as u64, raw_page as u64)
            .unwrap_or_else(|error| fail(Stage::Memory, kernel_call_failure_status(error), false));

        let client = AnonymousMemory::new(
            handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
            handles[ASSEMBLER_CLOCK_SLOT as usize],
            handles[ASSEMBLER_MEMORY_CLIENT_SLOT as usize],
            2, // acquire_windows completed and closed MM requests 1 and 2.
            ASSEMBLER_CALL_DEADLINE_TICKS,
            ASSEMBLER_CALL_DEADLINE_TICKS,
        )
        .unwrap_or_else(|_| fail(Stage::Heap, KernelStatus::InvalidDescriptor, false));
        // SAFETY: sole Entry owns wired controls outside the MM payload. The runtime-local
        // incarnation is not a kernel Thread ID or cryptographic seed (H5/H6 remain separate).
        // Retain the original client through every unknown result and ReadyFailed/D90 path.
        let heap = unsafe {
            let heap = NativeHeap::new(
                client,
                &mut (&mut *HEAP_PAGES.0.get())[..heap_pages],
                Owner {
                    thread: 1,
                    epoch: own.boot_generation(),
                },
                own.boot_generation(),
            )
            .unwrap_or_else(|_| fail(Stage::Heap, KernelStatus::InvalidDescriptor, false));
            (&mut *HEAP.0.get()).write(heap)
        };
        // Recovery may read a previous Head larger than the current catalog. Keep the full
        // codec bound, including its header, rather than allocating only the new binding length.
        let pointer = unsafe {
            bootstrap_heap::allocate_zeroed_with(heap, scratch_bytes, &mut |call| {
                // SAFETY: the bootstrap heap owns the serialized MM request and wired control
                // storage; no payload borrow exists before this Commit completes.
                invoke(call)
            })
        }
        .unwrap_or_else(|error| fail(Stage::Heap, kernel_call_failure_status(error), false));
        // SAFETY: exact Commit completed and the allocation is initialized and exclusively
        // owned. prepare_inputs returns only value facts; no payload borrow survives this call.
        let preparation = unsafe {
            prepare_inputs(
                selector.package_inputs(),
                source,
                buffers,
                [catalog_page, raw_page],
                core::slice::from_raw_parts_mut(pointer.as_ptr(), scratch_bytes),
            )
        };
        if let Err(error) = preparation {
            fail_prepare(error);
        }
        unsafe { heap.dealloc(pointer) }
            .unwrap_or_else(|_| fail(Stage::Heap, KernelStatus::WrongState, false));
        heap.decommit(0, heap_pages)
            .unwrap_or_else(|_| fail(Stage::Heap, KernelStatus::WrongState, false));
        unsafe {
            bootstrap_heap::finish_pending_with(heap, &mut |call| {
                // SAFETY: the payload borrow ended before Decommit; heap control remains wired.
                invoke(call)
            })
        }
        .unwrap_or_else(|error| fail(Stage::Heap, kernel_call_failure_status(error), false));
        heap.release()
            .unwrap_or_else(|_| fail(Stage::Heap, KernelStatus::WrongState, false));
        unsafe {
            bootstrap_heap::finish_pending_with(heap, &mut |call| {
                // SAFETY: Release follows Decommit and no payload reference remains live.
                invoke(call)
            })
        }
        .unwrap_or_else(|error| fail(Stage::Heap, kernel_call_failure_status(error), false));
        if !heap.is_released() {
            fail(Stage::Heap, KernelStatus::WrongState, false);
        }

        let ready = TrapCall::boot_root_ready(runtime_ready_contract_digest())
            .unwrap_or_else(|status| fail(Stage::Ready, status, false));
        unsafe { invoke(ready) }
            .and_then(KernelCallSuccess::expect_empty)
            .unwrap_or_else(|error| fail(Stage::Ready, kernel_call_failure_status(error), false));

        loop {
            let deadline = now(handles[ASSEMBLER_CLOCK_SLOT as usize])
                .and_then(|instant| {
                    instant
                        .checked_add_ticks(ASSEMBLER_IDLE_SLEEP_TICKS)
                        .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
                })
                .unwrap_or_else(|error| fail(Stage::Idle, kernel_call_failure_status(error), true));
            let sleep = TrapCall::sleep_until(deadline)
                .unwrap_or_else(|status| fail(Stage::Idle, status, true));
            match unsafe { invoke(sleep) }.and_then(KernelCallSuccess::expect_empty) {
                Err(KernelCallError::Kernel(
                    KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                )) => {}
                Ok(()) => fail(Stage::Idle, KernelStatus::WrongState, true),
                Err(error) => fail(Stage::Idle, kernel_call_failure_status(error), true),
            }
        }
    }

    // End all temporary business borrows before the caller decommits the heap payload.
    #[inline(never)]
    fn prepare_inputs(
        inputs: shared::startup_abi::PackageBootProvisioning<'_>,
        source: Option<shared::boot_native_source::BootNativeSourceSelection>,
        buffers: [shared::kernel_abi::RawHandle; 2],
        pages: [*mut u8; 2],
        destination: &mut [u8],
    ) -> Result<assembler_raw::PersistedPreparation, assembler_prepare::Error> {
        let expected = inputs.binding();
        let preparation = unsafe {
            assembler_prepare::prepare(
                expected,
                buffers[0],
                pages[0],
                buffers[1],
                pages[1],
                destination,
            )
        }?;
        if let Some(source) = source {
            unsafe {
                assembler_raw::read_boot_source(
                    expected.store_id(),
                    source,
                    buffers[1],
                    pages[1],
                    destination,
                )
            }
            .map_err(assembler_prepare::Error::BootSource)?;
            unsafe {
                assembler_catalog::check_package_inputs(inputs, buffers[0], pages[0], destination)
            }
            .map_err(assembler_prepare::Error::PackageContent)?;
        }
        Ok(preparation)
    }

    fn now(clock: shared::kernel_abi::RawHandle) -> Result<BootMonotonicInstant, KernelCallError> {
        let call = TrapCall::clock_now(clock).map_err(KernelCallError::Kernel)?;
        unsafe { invoke(call) }.and_then(BootMonotonicInstant::from_call_success)
    }

    fn catalog_page_ptr() -> *mut u8 {
        let address: u64;
        // SAFETY: `lla` materializes the PC-relative address of the linker-defined catalog page
        // without introducing a writable GOT or a relative data relocation.
        unsafe {
            core::arch::asm!(
                "lla {address}, {symbol}",
                address = out(reg) address,
                symbol = sym __scriptos_assembler_catalog_read_start,
                options(nostack, nomem)
            );
        }
        address as *mut u8
    }

    fn raw_page_ptr() -> *mut u8 {
        let address: u64;
        unsafe {
            core::arch::asm!(
                "lla {address}, {symbol}",
                address = out(reg) address,
                symbol = sym __scriptos_assembler_raw_read_start,
                options(nostack, nomem)
            );
        }
        address as *mut u8
    }

    fn fail_prepare(error: assembler_prepare::Error) -> ! {
        use assembler_raw::ReadError;
        let (stage, status) = match error {
            assembler_prepare::Error::Recover(error) => (Stage::Recover, raw_status(error)),
            assembler_prepare::Error::Catalog(error) => (
                Stage::Catalog,
                match error {
                    assembler_catalog::Error::Kernel(error) => kernel_call_failure_status(error),
                    _ => KernelStatus::WrongState,
                },
            ),
            assembler_prepare::Error::Persist(error) => (Stage::Persist, raw_status(error)),
            assembler_prepare::Error::BootSource(error) => (
                Stage::Source,
                match error {
                    ReadError::Kernel(error) => kernel_call_failure_status(error),
                    _ => KernelStatus::WrongState,
                },
            ),
            assembler_prepare::Error::PackageContent(error) => (
                Stage::PackageContent,
                match error {
                    assembler_catalog::Error::Kernel(error) => kernel_call_failure_status(error),
                    assembler_catalog::Error::Capacity => KernelStatus::ResourceExhausted,
                    _ => KernelStatus::WrongState,
                },
            ),
            assembler_prepare::Error::Input => (Stage::Entry, KernelStatus::WrongState),
        };
        fail(stage, status, false);

        fn raw_status(error: assembler_raw::Error<ReadError>) -> KernelStatus {
            match error {
                assembler_raw::Error::Source(ReadError::Kernel(error)) => {
                    kernel_call_failure_status(error)
                }
                _ => KernelStatus::WrongState,
            }
        }
    }

    fn fail(stage: Stage, status: KernelStatus, ready: bool) -> ! {
        if ready {
            let _ = unsafe { invoke(TrapCall::process_exit_declare(status as u32, stage as u32)) };
        } else {
            let mut hash = blake3::Hasher::new();
            hash.update(b"ScriptOS Assembler Failure v1\0");
            hash.update(&(stage as u32).to_le_bytes());
            hash.update(&(status as u32).to_le_bytes());
            if let Ok(call) =
                TrapCall::boot_root_ready_failed(status as u32, *hash.finalize().as_bytes())
            {
                let _ = unsafe { invoke(call) };
            }
        }
        runtime_native::entry_contract_failure()
    }
}

#[cfg(not(target_os = "scriptos"))]
fn main() {
    panic!("scriptos-assembler requires the ScriptOS Native target");
}
