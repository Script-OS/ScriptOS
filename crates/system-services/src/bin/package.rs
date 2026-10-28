//! Package Store recovery root. Entry reads the StartupData Package selector, recovers the
//! journal and every historical success closure, binds the catalog against independent revision Refs, then verifies each
//! winner record's storage, signatures and complete Native contents, then Ready and Receive. Failure is
//! ReadyFailed, not Unavailable after Ready.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(all(
    target_os = "scriptos",
    not(all(feature = "c4-memory-import", feature = "package-verification"))
))]
compile_error!("Package requires c4-memory-import and package-verification before Ready");

#[cfg(all(
    target_os = "scriptos",
    feature = "c4-memory-import",
    feature = "package-verification"
))]
mod native {
    use core::alloc::{GlobalAlloc, Layout};
    use core::cell::{Cell, RefCell};
    use core::ptr::NonNull;
    use runtime_native::{
        heap::{NativeHeap, Owner, Page, PAGE},
        memory::AnonymousMemory,
        trap::{
            invoke, process_boot_context_from_call_success, BootMonotonicInstant, IpcWaitResult,
            KernelCallError, KernelCallSuccess, TrapCall,
        },
        StartupContext, SyncCell,
    };
    use scriptos_system_services::{
        bootstrap_heap::{self, DrivenHeapError},
        kernel_call_failure_status,
        package_catalog::CallerPolicy,
        package_raw::ReadError,
        package_recovery::{Error as RecoveryError, RecoveredJournal},
        package_runtime::{self, CatalogBindError, WinnerRecordError},
    };
    use shared::{
        kernel_abi::{AbsoluteDeadline, KernelStatus, RawHandle},
        memory_service::MmSystemMemoryReply,
        package_object_storage::MAX_READ_BYTES,
        package_record::MAX_BYTES as RECORD_MAX_BYTES,
        system_boot::*,
    };

    #[cfg(feature = "m1-boot")]
    mod machine_raw_store {
        include!(env!("SCRIPTOS_M1_RAW_STORE_PROFILE_RS"));
    }
    #[cfg(feature = "m1-boot")]
    const PACKAGE_RAW_BINDING: shared::raw_store_service::RawStoreBootDomainBinding =
        match machine_raw_store::PROFILE
            .boot_binding(shared::boot_policy::M1RawStoreCaller::SystemPackage)
        {
            Some(binding) => binding,
            None => panic!("the checked profile contains the SYSTEM Package boot binding"),
        };
    #[cfg(feature = "m1-boot")]
    const _: () = assert!(
        PACKAGE_RAW_BINDING.operation_mask
            == match shared::raw_store_service::raw_store_boot_operation_mask(
                &PACKAGE_RAW_READ_OPERATIONS
            ) {
                Some(mask) => mask,
                None => panic!("the Package read operations are canonical"),
            },
        "the M1 Package seed requires exactly its three RawStore read operations"
    );
    #[cfg(feature = "m1-boot")]
    const RUNTIME_PACKAGE_ROLE: u64 = PACKAGE_RAW_BINDING.root_role_id;
    #[cfg(not(feature = "m1-boot"))]
    const RUNTIME_PACKAGE_ROLE: u64 = QEMU_VIRT_M1_ROOT_ROLE_IDS[PACKAGE_ROOT_INDEX];
    #[cfg(not(feature = "m1-boot"))]
    const RUNTIME_ASSEMBLER_ROLE: u64 = QEMU_VIRT_M1_ROOT_ROLE_IDS[ASSEMBLER_ROOT_INDEX];
    #[cfg(feature = "m1-boot")]
    #[inline(never)]
    fn runtime_ready_contract_digest() -> [u8; 32] {
        m1_package_ready_contract_digest(machine_raw_store::PROFILE)
    }
    #[cfg(not(feature = "m1-boot"))]
    #[inline(never)]
    fn runtime_ready_contract_digest() -> [u8; 32] {
        package_ready_contract_digest()
    }
    // Keep the same checked RawStore build input inspectable in Package's readonly LOAD.
    #[cfg(feature = "m1-boot")]
    #[no_mangle]
    #[link_section = ".scriptos.raw_store.profile"]
    pub static __scriptos_m1_raw_store_build_profile: [u8;
        shared::boot_policy::M1RawStoreRootBuildProfile::ELF_METADATA_BYTES] =
        machine_raw_store::PROFILE.elf_metadata();

    static HISTORY: SyncCell<RecoveredJournal> = SyncCell::new(RecoveredJournal::new());
    /// One bounded arena for the retained catalog, record/mapping scratch, complete objects and
    /// the shared verifier's temporary tables. MM accounts both this reservation and each Commit;
    /// a package that exceeds the available budget fails before Ready, never skips a check.
    const HEAP_PAGES: usize = PACKAGE_HEAP_ARENA_BYTES / PAGE;
    static HEAP_PAGES_STORAGE: SyncCell<[Page; HEAP_PAGES]> =
        SyncCell::new([const { Page::EMPTY }; HEAP_PAGES]);
    #[repr(C, align(4096))]
    struct PeerOutputWindow([u8; shared::package_catalog_service::WINDOW_BYTES]);
    static PEER_OUTPUT: SyncCell<PeerOutputWindow> = SyncCell::new(PeerOutputWindow(
        [0; shared::package_catalog_service::WINDOW_BYTES],
    ));

    struct PackageAllocator {
        heap: RefCell<Option<NativeHeap<'static>>>,
        ready: Cell<bool>,
    }

    // SAFETY: this sealed boot root has exactly one initial Thread. The RefCell also rejects
    // re-entry; no NativeHeap mutable borrow can span a call into the allocating verifier.
    unsafe impl Sync for PackageAllocator {}

    impl PackageAllocator {
        fn with_heap<T>(&self, operation: impl FnOnce(&mut NativeHeap<'static>) -> T) -> T {
            let mut heap = self
                .heap
                .try_borrow_mut()
                .unwrap_or_else(|_| fail(Stage::Heap, KernelStatus::WrongState, self.ready.get()));
            operation(
                heap.as_mut().unwrap_or_else(|| {
                    fail(Stage::Heap, KernelStatus::WrongState, self.ready.get())
                }),
            )
        }

        fn zeroed(&self, length: usize) -> NonNull<u8> {
            self.with_heap(|heap| unsafe {
                bootstrap_heap::allocate_zeroed_reporting(heap, length, &mut |call| {
                    // SAFETY: this allocator owns the wired MM control and heap payload through
                    // the synchronous transition; no payload borrow crosses Commit/Release.
                    invoke(call)
                })
            })
            .unwrap_or_else(|driven| fail_heap(driven, self.ready.get()))
        }

        unsafe fn dealloc(&self, pointer: NonNull<u8>) {
            // Reuse empty pages across the verifier's temporary allocations, as the existing
            // NativeAllocator does. The completed startup phase trims unused backing once.
            self.with_heap(|heap| unsafe { heap.dealloc(pointer) })
                .map_err(DrivenHeapError::Heap)
                .unwrap_or_else(|driven| fail_heap(driven, self.ready.get()));
        }
    }

    // SAFETY: all allocations, including alloc::Vec in package-native-core, use the same MM-backed
    // heap and exact Layout. Neither the backing protocol nor failure reporting allocates. Payload
    // pointers stay valid until dealloc or D90 closure; the control storage is wired image BSS.
    unsafe impl GlobalAlloc for PackageAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            self.with_heap(|heap| {
                let result = unsafe {
                    bootstrap_heap::allocate_layout_reporting(heap, layout, &mut |call| {
                        // SAFETY: this allocator serializes the MM request and owns its wired
                        // control and payload storage until the synchronous trap completes.
                        invoke(call)
                    })
                };
                match result {
                    Ok(pointer) => pointer.as_ptr(),
                    Err(driven)
                        if self.ready.get() && driven.recoverable_query_allocation(heap) =>
                    {
                        core::ptr::null_mut()
                    }
                    Err(driven) => fail_heap(driven, self.ready.get()),
                }
            })
        }

        unsafe fn dealloc(&self, pointer: *mut u8, _layout: Layout) {
            unsafe { self.dealloc(NonNull::new_unchecked(pointer)) };
        }
    }

    #[global_allocator]
    static ALLOCATOR: PackageAllocator = PackageAllocator {
        heap: RefCell::new(None),
        ready: Cell::new(false),
    };

    extern "C" {
        static __scriptos_package_read_buffer_start: u8;
        static __scriptos_package_source_buffer_start: u8;
    }

    #[derive(Clone, Copy)]
    #[repr(u32)]
    enum Stage {
        Entry = 1,
        Clock = 2,
        Context = 3,
        Memory = 4,
        Recovery = 5,
        Catalog = 6,
        Ready = 7,
        Receive = 8,
        Heap = 9,
    }

    runtime_native::scriptos_native_entry!(package_main);

    fn package_main(context: StartupContext<'static>) -> ! {
        let selector = package_runtime::boot_selector(context.data())
            .unwrap_or_else(|status| fail(Stage::Entry, status, false));
        let expected = selector.binding();
        let handles = package_initial_handles();
        let deadline = now()
            .and_then(|instant| {
                instant
                    .checked_add_ticks(PACKAGE_CALL_DEADLINE_TICKS)
                    .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
            })
            .unwrap_or_else(|error| fail(Stage::Clock, kernel_call_failure_status(error), false));
        let own = unsafe {
            invoke(
                TrapCall::process_describe_boot_context(
                    handles[PACKAGE_PROCESS_SELF_SLOT as usize],
                    deadline,
                )
                .unwrap_or_else(|status| fail(Stage::Context, status, false)),
            )
        }
        .and_then(process_boot_context_from_call_success)
        .unwrap_or_else(|error| fail(Stage::Context, kernel_call_failure_status(error), false));
        if own.root_role() != RUNTIME_PACKAGE_ROLE {
            fail(Stage::Context, KernelStatus::OperationDenied, false);
        }
        #[cfg(feature = "m1-boot")]
        let policy = CallerPolicy::new_m1(own, machine_raw_store::PROFILE)
            .unwrap_or_else(|_| fail(Stage::Context, KernelStatus::AbiRevisionMismatch, false));
        #[cfg(not(feature = "m1-boot"))]
        let policy = CallerPolicy::new(own, RUNTIME_ASSEMBLER_ROLE)
            .unwrap_or_else(|_| fail(Stage::Context, KernelStatus::AbiRevisionMismatch, false));
        let owner = raw_page_ptr();
        let buffer = package_runtime::acquire_raw_window(owner as u64)
            .unwrap_or_else(|error| fail(Stage::Memory, kernel_call_failure_status(error), false));
        // The sole initial runtime Thread constructs one process-lifetime heap. These are
        // runtime-local owner/incarnation discriminators, not a kernel Thread ID or an entropy
        // claim. Approved unpredictable cookie seeding is the separate H6 hardening gate.
        let client = AnonymousMemory::new(
            handles[PACKAGE_PROCESS_SELF_SLOT as usize],
            handles[PACKAGE_CLOCK_SLOT as usize],
            handles[PACKAGE_MEMORY_CLIENT_SLOT as usize],
            1, // acquire_raw_window consumed the caller's first MM request and closed it.
            PACKAGE_CALL_DEADLINE_TICKS,
            PACKAGE_CALL_DEADLINE_TICKS,
        )
        .unwrap_or_else(|_| fail(Stage::Heap, KernelStatus::InvalidDescriptor, false));
        // SAFETY: Entry runs once on the sealed sole Thread. Image BSS and the initial stack
        // are wired Ordinary storage, disjoint from any newly reserved MM payload. ALLOCATOR owns
        // all subsequent Package MM requests and survives until kernel D90 bulk closure.
        unsafe {
            // Reserve the whole arena. Catalog, winner-record and mapping scratch stay live
            // for the service lifetime; verifier temporaries use the same finite heap.
            let pages = HEAP_PAGES_STORAGE.get();
            let heap = NativeHeap::new(
                client,
                pages,
                Owner {
                    thread: 1,
                    epoch: own.boot_generation(),
                },
                own.boot_generation(),
            )
            .unwrap_or_else(|_| fail(Stage::Heap, KernelStatus::InvalidDescriptor, false));
            *ALLOCATOR.heap.borrow_mut() = Some(heap);
        }
        let catalog_pointer = ALLOCATOR.zeroed(expected.byte_length() as usize);
        let history = HISTORY.get();
        let session = match unsafe { package_runtime::recover(history, buffer, owner) } {
            Ok(session) => session,
            Err(error) => {
                let status = match error {
                    RecoveryError::Source(ReadError::Kernel(error)) => {
                        kernel_call_failure_status(error)
                    }
                    _ => KernelStatus::WrongState,
                };
                fail(Stage::Recovery, status, false);
            }
        };
        // SAFETY: exact MM Commit completed before allocation and the helper initialized the
        // exact byte range. The catalog is retained for the service lifetime; no decommit/free
        // occurs while VerifiedCatalog borrows it. Failure terminates through D90, never reuse.
        let catalog_bytes = unsafe {
            core::slice::from_raw_parts_mut(
                catalog_pointer.as_ptr(),
                expected.byte_length() as usize,
            )
        };
        let verified = match unsafe {
            package_runtime::bind_published_catalog(
                expected,
                session.store_id(),
                buffer,
                owner,
                catalog_bytes,
            )
        } {
            Ok(verified) => verified,
            Err(error) => {
                let status = match error {
                    CatalogBindError::Read(RecoveryError::Source(ReadError::Kernel(error))) => {
                        kernel_call_failure_status(error)
                    }
                    _ => KernelStatus::WrongState,
                };
                fail(Stage::Catalog, status, false);
            }
        };
        // The winner record is copied into scratch sized for the largest possible record: the
        // catalog node carries only the winner ID, so the length is discovered from the first
        // reply. The catalog allocation is retained for the service lifetime; both scratches
        // remain private for the initial full check and each later content query.
        let record_pointer = ALLOCATOR.zeroed(RECORD_MAX_BYTES);
        let mapping_pointer = ALLOCATOR.zeroed(MAX_READ_BYTES);
        // SAFETY: the helper initialized exactly these ranges on the live heap and no other
        // owner holds them; Entry retains these allocations through the service loop.
        let (record_bytes, mapping_bytes) = unsafe {
            (
                core::slice::from_raw_parts_mut(record_pointer.as_ptr(), RECORD_MAX_BYTES),
                core::slice::from_raw_parts_mut(mapping_pointer.as_ptr(), MAX_READ_BYTES),
            )
        };
        if let Err(error) = unsafe {
            package_runtime::verify_history_records(
                history,
                buffer,
                owner,
                record_bytes,
                mapping_bytes,
            )
        } {
            let status = match error {
                WinnerRecordError::Read(RecoveryError::Source(ReadError::Kernel(error))) => {
                    kernel_call_failure_status(error)
                }
                WinnerRecordError::Capacity => KernelStatus::ResourceExhausted,
                _ => KernelStatus::WrongState,
            };
            fail(Stage::Recovery, status, false);
        }
        if let Err(error) = unsafe {
            package_runtime::verify_winner_records(
                selector,
                &verified,
                buffer,
                owner,
                record_bytes,
                mapping_bytes,
            )
        } {
            let status = match error {
                WinnerRecordError::Read(RecoveryError::Source(ReadError::Kernel(error))) => {
                    kernel_call_failure_status(error)
                }
                WinnerRecordError::Capacity => KernelStatus::ResourceExhausted,
                _ => KernelStatus::WrongState,
            };
            fail(Stage::Catalog, status, false);
        }
        // Verifier temporaries are gone; trim only empty pages. The retained catalog and
        // record/mapping scratch remain live allocations in the same bounded arena.
        ALLOCATOR.with_heap(|heap| unsafe {
            bootstrap_heap::decommit_empty_reporting(heap, &mut |call| invoke(call))
        })
        .unwrap_or_else(|driven| fail_heap(driven, false));
        let source_buffer = acquire_source_window();
        // Retain the original private record/mapping allocations for bounded content queries.
        // Each query reuses them; no caller Buffer or returned Raw page becomes a cache.
        let ready = TrapCall::boot_root_ready(runtime_ready_contract_digest())
            .unwrap_or_else(|status| fail(Stage::Ready, status, false));
        unsafe { invoke(ready) }
            .and_then(KernelCallSuccess::expect_empty)
            .unwrap_or_else(|error| fail(Stage::Ready, kernel_call_failure_status(error), false));
        ALLOCATOR.ready.set(true);
        let mut sequence = 0;
        loop {
            let end = now()
                .and_then(|instant| {
                    instant
                        .checked_add_ticks(PACKAGE_RECEIVE_WINDOW_TICKS)
                        .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
                })
                .unwrap_or_else(|error| {
                    fail(Stage::Receive, kernel_call_failure_status(error), true)
                });
            let wait = TrapCall::wait_endpoint_request(
                handles[PACKAGE_PROVIDER_SLOT as usize],
                sequence,
                end,
            )
            .unwrap_or_else(|status| fail(Stage::Receive, status, true));
            match unsafe { invoke(wait) }.and_then(IpcWaitResult::from_endpoint_call_success) {
                Ok(observation) => sequence = observation.readiness_sequence(),
                Err(KernelCallError::Kernel(
                    KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                )) => continue,
                Err(error) => fail(Stage::Receive, kernel_call_failure_status(error), true),
            }
            unsafe {
                package_runtime::receive_and_serve(
                    policy,
                    Some((expected, &verified)),
                    selector,
                    buffer,
                    owner,
                    record_bytes,
                    mapping_bytes,
                    &mut PEER_OUTPUT.get().0,
                    &mut |binding: Option<(AbsoluteDeadline, RawHandle)>| {
                        ALLOCATOR
                            .with_heap(|heap| heap.set_query_binding(binding))
                            .unwrap_or_else(|_| fail(Stage::Heap, KernelStatus::WrongState, true));
                        Ok(())
                    },
                    &mut |object, end| {
                        let source = ALLOCATOR.with_heap(|heap| {
                            package_runtime::produce_source_with(
                                heap,
                                expected.store_id(),
                                object,
                                source_buffer,
                                source_page_ptr(),
                                end,
                                &mut |call| invoke(call),
                            )
                        });
                        // An unknown MM result still owns this checked allocation and the
                        // original query guard. Enter D90 before returning to its Drop path.
                        Ok(source.unwrap_or_else(|error| {
                            fail(Stage::Receive, kernel_call_failure_status(error), true)
                        }))
                    },
                )
            }
            .unwrap_or_else(|error| fail(Stage::Receive, kernel_call_failure_status(error), true));
        }
    }

    // Startup MM polling must return before entering the complete content verifier. Keep its
    // temporary frames separate from the long-lived Package/catalog query frame.
    #[inline(never)]
    fn acquire_source_window() -> RawHandle {
        let source_owner = source_page_ptr();
        let source_buffer = ALLOCATOR
            .with_heap(|heap| {
                heap.acquire_bulk_window(PACKAGE_SOURCE_PROFILE_KEY)
                    .map_err(DrivenHeapError::Heap)?;
                // SAFETY: the same sole MM stream retains its result handle through TakeResult
                // and InvocationClose. This does not allocate or change live heap payload.
                unsafe { bootstrap_heap::finish_pending_reporting(heap, &mut |call| invoke(call)) }
            })
            .unwrap_or_else(|driven| fail_heap(driven, false));
        match source_buffer {
            MmSystemMemoryReply::BulkBufferWindow {
                buffer,
                gva,
                length,
            } if gva == source_owner as u64
                && gva != 0
                && length == PACKAGE_SOURCE_WINDOW_BYTES as u64 =>
            {
                buffer
            }
            _ => fail(Stage::Memory, KernelStatus::InvalidDescriptor, false),
        }
    }

    fn raw_page_ptr() -> *const u8 {
        let address: u64;
        unsafe {
            core::arch::asm!(
                "lla {address}, {symbol}",
                address = out(reg) address,
                symbol = sym __scriptos_package_read_buffer_start,
                options(nostack, nomem)
            );
        }
        address as *const u8
    }

    fn source_page_ptr() -> *mut u8 {
        let address: u64;
        unsafe {
            core::arch::asm!(
                "lla {address}, {symbol}",
                address = out(reg) address,
                symbol = sym __scriptos_package_source_buffer_start,
                options(nostack, nomem)
            );
        }
        address as *mut u8
    }

    fn now() -> Result<BootMonotonicInstant, KernelCallError> {
        let call = TrapCall::clock_now(package_initial_handles()[PACKAGE_CLOCK_SLOT as usize])
            .map_err(KernelCallError::Kernel)?;
        unsafe { invoke(call) }.and_then(BootMonotonicInstant::from_call_success)
    }

    fn fail(stage: Stage, status: KernelStatus, ready: bool) -> ! {
        fail_with_exhaustion(stage, status, ready, None, 0, 0)
    }

    /// Terminate on a Package Heap allocation failure with the unchanged status mapping; when
    /// the driven heap classified the failure into a ResourceExhausted arm, the not-ready
    /// failure summary appends that arm after the stage/status pair so the next guest can tell
    /// the allocator, provider Pending/Capacity/Unavailable and progress-limit arms apart. For
    /// the progress-limit arm 5 it also appends the heap's final poll step (`DrivenHeapError::
    /// step`), telling which pending/swallowed-error step the 64 polls stopped on; when that
    /// step is the shared end-of-phase landing 3 it finally appends the entered phase
    /// (`DrivenHeapError::phase`), telling Clock/Snapshot/Start/Wait/Cancel/Take/Close apart.
    fn fail_heap(driven: DrivenHeapError, ready: bool) -> ! {
        let status = kernel_call_failure_status(driven.error());
        let exhaustion = if driven.exhaustion() != 0 {
            Some(driven.exhaustion())
        } else {
            None
        };
        fail_with_exhaustion(
            Stage::Heap,
            status,
            ready,
            exhaustion,
            driven.step(),
            driven.phase(),
        )
    }

    fn fail_with_exhaustion(
        stage: Stage,
        status: KernelStatus,
        ready: bool,
        exhaustion: Option<u32>,
        step: u32,
        phase: u32,
    ) -> ! {
        if ready {
            let _ = unsafe { invoke(TrapCall::process_exit_declare(status as u32, stage as u32)) };
        } else {
            let mut hash = blake3::Hasher::new();
            hash.update(b"ScriptOS Package Failure v1\0");
            hash.update(&(stage as u32).to_le_bytes());
            hash.update(&(status as u32).to_le_bytes());
            if let Some(exhaustion) = exhaustion {
                hash.update(&exhaustion.to_le_bytes());
                if exhaustion == 5 {
                    hash.update(&step.to_le_bytes());
                    // Step 3 is the shared end-of-phase landing; only there does the memory
                    // client know which phase this poll entered.
                    if step == 3 {
                        hash.update(&phase.to_le_bytes());
                    }
                }
            }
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
    panic!("scriptos-package requires the ScriptOS Native target");
}
