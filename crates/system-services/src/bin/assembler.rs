//! Per-workspace bootstrap assembler preparation seed.
//!
//! Entry reads the StartupData assembler selector, acquires two Ordinary MM windows, then
//! prepares (Head recover, catalog receipt/range, persist), then reads an optional machine-pinned
//! source in the same NativeHeap scratch.
//! Temporary input/checker pages are returned before Ready. A checked committed ordinary
//! target retains its original owner state and arena until whole-generation termination.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

extern crate alloc;

#[cfg(all(target_os = "scriptos", not(feature = "c4-memory-import")))]
compile_error!("Assembler requires the C4 Native heap and MM interface");

#[cfg(all(
    target_os = "scriptos",
    feature = "m1-boot",
    not(feature = "package-verification")
))]
compile_error!("M1 Assembler requires the complete Native package graph verifier");

#[cfg(all(target_os = "scriptos", feature = "c4-memory-import"))]
mod native {
    #[cfg(all(feature = "package-verification", feature = "m1-boot"))]
    use alloc::{string::String, vec::Vec};
    #[cfg(feature = "package-verification")]
    use core::alloc::{GlobalAlloc, Layout};
    use core::{
        cell::{RefCell, UnsafeCell},
        ptr::NonNull,
    };
    use runtime_native::{
        heap::{NativeHeap, Owner, Page, MAX_PAGES, PAGE},
        memory::AnonymousMemory,
        trap::{
            invoke, process_boot_context_from_call_success, BootMonotonicInstant, KernelCallError,
            KernelCallSuccess, TrapCall,
        },
        StartupContext,
    };
    #[cfg(feature = "package-verification")]
    use scriptos_system_services::assembly_runtime::RuntimeAssemblyOwner;
    use scriptos_system_services::{
        assembler_blueprint, assembler_catalog, assembler_prepare, assembler_raw, assembler_runtime, bootstrap_heap,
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
    const GRAPH_HEAP_PAGES: usize = MAX_PAGES;
    const _: () = assert!(MAX_SCRATCH_BYTES >= MAX_BYTES);
    static HEAP_PAGES: Local<[Page; GRAPH_HEAP_PAGES]> =
        Local(UnsafeCell::new([const { Page::EMPTY }; GRAPH_HEAP_PAGES]));
    struct AssemblerAllocator(RefCell<Option<NativeHeap<'static>>>);
    // The sealed root has one initial Thread; allocating checkers cannot retain a
    // mutable heap borrow. RefCell rejects re-entry into this sole MM stream.
    unsafe impl Sync for AssemblerAllocator {}
    impl AssemblerAllocator {
        fn with_heap<T>(&self, operation: impl FnOnce(&mut NativeHeap<'static>) -> T) -> T {
            let mut heap = self
                .0
                .try_borrow_mut()
                .unwrap_or_else(|_| fail(Stage::Heap, KernelStatus::WrongState, false));
            operation(
                heap.as_mut()
                    .unwrap_or_else(|| fail(Stage::Heap, KernelStatus::WrongState, false)),
            )
        }
    }
    #[cfg(feature = "package-verification")]
    unsafe impl GlobalAlloc for AssemblerAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            self.with_heap(|heap| unsafe {
                bootstrap_heap::allocate_layout_with(heap, layout, &mut |call| invoke(call))
            })
            .unwrap_or_else(|error| fail(Stage::Heap, kernel_call_failure_status(error), false))
            .as_ptr()
        }
        unsafe fn dealloc(&self, pointer: *mut u8, _layout: Layout) {
            self.with_heap(|heap| unsafe { heap.dealloc(NonNull::new_unchecked(pointer)) })
                .unwrap_or_else(|_| fail(Stage::Heap, KernelStatus::WrongState, false));
            // Drop returns an allocation to this arena only. Decommit/Release happens
            // after the complete preparation/checker scope and all private borrows end.
        }
    }
    #[cfg_attr(feature = "package-verification", global_allocator)]
    static HEAP: AssemblerAllocator = AssemblerAllocator(RefCell::new(None));
    #[cfg(feature = "package-verification")]
    static ASSEMBLY_OWNER: Local<RefCell<Option<RuntimeAssemblyOwner>>> =
        Local(UnsafeCell::new(RefCell::new(None)));
    #[cfg(all(feature = "package-verification", feature = "m1-boot"))]
    static ORDINARY_BUFFER: Local<RefCell<Option<shared::kernel_abi::RawHandle>>> =
        Local(UnsafeCell::new(RefCell::new(None)));
    #[cfg(all(feature = "package-verification", feature = "m1-boot"))]
    static ORDINARY_START: Local<
        RefCell<Option<scriptos_system_services::assembler_ordinary::StartedOrdinary>>,
    > = Local(UnsafeCell::new(RefCell::new(None)));
    #[cfg(all(feature = "package-verification", feature = "m1-boot"))]
    static ORDINARY_PREPARED: Local<
        RefCell<Option<scriptos_system_services::assembler_ordinary::OrdinaryPrepared>>,
    > = Local(UnsafeCell::new(RefCell::new(None)));
    #[cfg(all(feature = "package-verification", feature = "m1-boot"))]
    static ORDINARY_PM_INVOCATION: Local<
        RefCell<Option<scriptos_system_services::assembler_ordinary::PmOrdinaryInvocation>>,
    > = Local(UnsafeCell::new(RefCell::new(None)));
    #[cfg(all(feature = "package-verification", feature = "m1-boot"))]
    static ORDINARY_PROCESS: Local<RefCell<Option<shared::kernel_abi::RawHandle>>> =
        Local(UnsafeCell::new(RefCell::new(None)));
    #[cfg(all(feature = "package-verification", feature = "m1-boot"))]
    static NAMESPACE_RESPONSE_PAGE: Local<scriptos_system_services::NamespaceResponsePage> =
        Local(UnsafeCell::new(scriptos_system_services::NamespaceResponsePage::new()));
    #[cfg(all(feature = "package-verification", feature = "m1-boot"))]
    static NAMESPACE_SERVICE: Local<RefCell<Option<scriptos_system_services::NamespaceService>>> =
        Local(UnsafeCell::new(RefCell::new(None)));
    #[cfg(all(feature = "package-verification", feature = "m1-boot"))]
    static COMPLETION_SCRATCH: Local<scriptos_system_services::assembler_completion::CompletionScratchPage> =
        Local(UnsafeCell::new(scriptos_system_services::assembler_completion::CompletionScratchPage::new()));
    // Match the ordinary PM continuation's bounded progress budget without exposing the
    // bootstrap heap's crate-private implementation constant across the binary boundary.
    #[cfg(all(feature = "package-verification", feature = "m1-boot"))]
    const ORDINARY_PM_PROGRESS_LIMIT: usize = 64;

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
        Assembly = 14,
        LaunchAuthority = 15,
        Namespace = 16,
    }

    extern "C" {
        static __scriptos_assembler_catalog_read_start: u8;
        static __scriptos_assembler_raw_read_start: u8;
        #[cfg(feature = "m1-boot")]
        static __scriptos_assembler_ordinary_read_start: u8;
        #[cfg(feature = "m1-boot")]
        static __scriptos_assembler_ordinary_read_end: u8;
    }

    runtime_native::scriptos_native_entry!(assembler_main);

    fn assembler_main(context: StartupContext<'static>) -> ! {
        #[cfg(feature = "m1-boot")]
        let profile = Some(machine_assembler::profile());
        #[cfg(not(feature = "m1-boot"))]
        let profile = None;
        let selector = assembler_runtime::boot_selector(context.data(), profile)
            .unwrap_or_else(|status| fail(Stage::Entry, status, false));
        let expected = selector.binding();
        let source = selector.source_selection();
        #[cfg(all(feature = "package-verification", feature = "m1-boot"))]
        let initial_loader_selected = selector.initial_selection_object_id().is_some();
        #[cfg(all(feature = "package-verification", not(feature = "m1-boot")))]
        let initial_loader_selected = false;
        let scratch_bytes = source
            .map_or(0, |source| source.source_bytes() as usize)
            .max(if source.is_some() {
                shared::package_record::MAX_BYTES
            } else {
                MAX_BYTES
            })
            .max(if source.is_some() && cfg!(feature = "package-verification") {
                shared::blueprint_selection::MAX_CONFIGURATION_BYTES
            } else {
                0
            });
        // Retained inputs and the original checker coexist with scratch. Use the original
        // NativeHeap capacity; the RawStore source-byte ceiling is not a heap bound.
        // The machine independently approves the complete arena before this root runs.
        let heap_pages = if source.is_some() {
            GRAPH_HEAP_PAGES
        } else {
            scratch_bytes.div_ceil(PAGE)
        };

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
        unsafe {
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
            *HEAP.0.borrow_mut() = Some(heap);
        }
        // Recovery may read a previous Head larger than the current catalog. Keep the full
        // codec bound, including its header, rather than allocating only the new binding length.
        let pointer = HEAP
            .with_heap(|heap| unsafe {
                bootstrap_heap::allocate_zeroed_with(heap, scratch_bytes, &mut |call| {
                    // SAFETY: the bootstrap heap owns the serialized MM request and wired control
                    // storage; no payload borrow exists before this Commit completes.
                    invoke(call)
                })
            })
            .unwrap_or_else(|error| fail(Stage::Heap, kernel_call_failure_status(error), false));
        #[cfg(feature = "package-verification")]
        let mut runtime_owner = source.map(|selection| {
            RuntimeAssemblyOwner::new(expected.store_id(), own, selection.workspace_generation())
                .unwrap_or_else(|_| fail(Stage::Assembly, KernelStatus::WrongState, false))
        });
        // SAFETY: exact Commit completed and scratch is exclusively owned. Returned business
        // state owns separate private allocations; no scratch/checker borrow survives this call.
        let preparation = unsafe {
            prepare_inputs(
                selector.package_inputs(),
                source,
                buffers,
                [catalog_page, raw_page],
                core::slice::from_raw_parts_mut(pointer.as_ptr(), scratch_bytes),
                #[cfg(feature = "package-verification")]
                &mut runtime_owner,
                #[cfg(feature = "package-verification")]
                selector.initial_selection_object_id(),
            )
        };
        if let Err(error) = preparation {
            fail_prepare(error);
        }
        HEAP.with_heap(|heap| {
            unsafe {
                bootstrap_heap::dealloc_and_decommit_reporting(heap, pointer, &mut |call| {
                    // SAFETY: all input/checker allocations and borrows have ended. Return
                    // only actual empty committed runs; reserved pages may never have backed.
                    invoke(call)
                })
            }
            .unwrap_or_else(|error| {
                fail(
                    Stage::Heap,
                    kernel_call_failure_status(error.error()),
                    false,
                )
            });
            // A real ordinary target keeps its original private associations backed. Empty
            // input/checker pages have already been returned, without touching live owner pages.
            if source.is_some() {
                return;
            }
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
        });
        #[cfg(feature = "package-verification")]
        unsafe {
            *(&*ASSEMBLY_OWNER.0.get()).borrow_mut() = runtime_owner;
        }

        let ready = TrapCall::boot_root_ready(runtime_ready_contract_digest())
            .unwrap_or_else(|status| fail(Stage::Ready, status, false));
        unsafe { invoke(ready) }
            .and_then(KernelCallSuccess::expect_empty)
            .unwrap_or_else(|error| fail(Stage::Ready, kernel_call_failure_status(error), false));

        // The machine issuer is Live-only. Names are fixed by the actual committed owner
        // association before this first exposure to the original LA transaction.
        #[cfg(feature = "package-verification")]
        if let Some(selection) = source {
            // This one bootstrap action explicitly forwards the machine's full argv sequence.
            let mut arguments = [""; 256];
            let count = context.data().header().argv_count as usize;
            for (index, argument) in arguments[..count].iter_mut().enumerate() {
                *argument = context.data().argument(index)
                    .unwrap_or_else(|_| fail(Stage::Entry, KernelStatus::AbiRevisionMismatch, true));
            }
            let mut owner = unsafe { &*ASSEMBLY_OWNER.0.get() }.borrow_mut();
            let owner = owner.as_mut().unwrap_or_else(||
                fail(Stage::LaunchAuthority, KernelStatus::WrongState, true));
            let assembly_object_id = owner.selected_target(selection)
                .unwrap_or_else(|_| fail(Stage::LaunchAuthority, KernelStatus::WrongState, true))
                .reference.assembly_object_id;
            let reference = shared::native_action::NativeTargetReference {
                assembly_object_id,
                action: selection.action(),
            };
            let result = run_selected_launch(owner, reference, selection.limits(),
                &arguments[..count], initial_loader_selected, None, 0, None, &handles, catalog_page);
            #[cfg(feature = "m1-boot")]
            {
                if result.is_none() {
                    fail(Stage::LaunchAuthority, KernelStatus::ProviderDead, true);
                }
                // The provider starts only after the exact PM Started receipt and local
                // LaunchAuthority/RuntimeLaunch retirement.
                let endpoint = shared::kernel_abi::RawHandle::new(
                    ASSEMBLER_NAMESPACE_PROVIDER_SLOT,
                    BOOT_INITIAL_HANDLE_GENERATION,
                    shared::kernel_abi::HandleType::Endpoint,
                ).unwrap_or_else(|| fail(Stage::Namespace, KernelStatus::InvalidDescriptor, true));
                let page = unsafe { &mut *NAMESPACE_RESPONSE_PAGE.0.get() };
                let service = scriptos_system_services::NamespaceService::new(
                    handles[ASSEMBLER_PROCESS_SELF_SLOT as usize], endpoint, page,
                ).unwrap_or_else(|_| fail(Stage::Namespace, KernelStatus::InvalidDescriptor, true));
                *unsafe { &*NAMESPACE_SERVICE.0.get() }.borrow_mut() = Some(service);
            }
            #[cfg(not(feature = "m1-boot"))]
            let _ = result;
        }

        #[cfg(all(feature = "package-verification", feature = "m1-boot"))]
        if source.is_some() {
            loop {
                let receive_deadline = now(handles[ASSEMBLER_CLOCK_SLOT as usize])
                    .and_then(|instant| instant.checked_add_ticks(ASSEMBLER_IDLE_SLEEP_TICKS)
                        .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted)))
                    .unwrap_or_else(|error| fail(Stage::Namespace, kernel_call_failure_status(error), true));
                let mut services = unsafe { &*NAMESPACE_SERVICE.0.get() }.borrow_mut();
                let service = services.as_mut().unwrap_or_else(|| fail(Stage::Namespace, KernelStatus::WrongState, true));
                let mut owner = unsafe { &*ASSEMBLY_OWNER.0.get() }.borrow_mut();
                let owner = owner.as_mut().unwrap_or_else(|| fail(Stage::Namespace, KernelStatus::WrongState, true));
                if service.is_idle() {
                    // The original Raw window has no outstanding Invocation at this clean
                    // Namespace boundary. Completion consumption owns it until known return.
                    let completed = unsafe { scriptos_system_services::assembler_completion::consume_one(
                        expected.store_id(), own.boot_generation(), buffers[1], raw_page,
                        &mut *COMPLETION_SCRATCH.0.get()) }
                        .unwrap_or_else(|_| fail(Stage::Persist, KernelStatus::WrongState, true));
                    if let Some(completed) = completed {
                        owner.record_loader_node_completion(completed)
                            .unwrap_or_else(|_| fail(Stage::Persist, KernelStatus::WrongState, true));
                    }
                }
                match service.step(owner, receive_deadline, &mut |reply, end, object_id, length, offset, output| {
                    // The Namespace response page is disjoint from the original RawStore MM
                    // window. A failed or uncertain raw operation stops this sole provider.
                    unsafe {
                        assembler_raw::read_configuration_range(
                            reply, end, object_id, length, offset, buffers[1], raw_page, output,
                        )
                    }
                    .map_err(|error| match error {
                        assembler_raw::ReadError::Kernel(error) =>
                            scriptos_system_services::NamespaceServiceError::Kernel(error),
                        _ => scriptos_system_services::NamespaceServiceError::InvalidResponse,
                    })
                }) {
                    Ok(scriptos_system_services::NamespaceServiceProgress::Advanced)
                    | Ok(scriptos_system_services::NamespaceServiceProgress::RequestComplete { .. })
                    | Ok(scriptos_system_services::NamespaceServiceProgress::HandoffComplete { .. })
                    | Ok(scriptos_system_services::NamespaceServiceProgress::NodeObserveComplete { .. })
                    | Ok(scriptos_system_services::NamespaceServiceProgress::LaunchComplete { .. })
                    | Ok(scriptos_system_services::NamespaceServiceProgress::StopComplete { .. }) => {}
                    Ok(scriptos_system_services::NamespaceServiceProgress::NodeReadyComplete {
                        status: shared::namespace::NamespaceStatus::Ok, ..
                    }) => {
                        if owner.initial_graph_last_usable_candidate()
                            .unwrap_or_else(|_| fail(Stage::Persist, KernelStatus::WrongState, true))
                            .is_some() {
                            let machine = source.unwrap_or_else(||
                                fail(Stage::Persist, KernelStatus::WrongState, true));
                            let mut scratch = alloc::vec![0;
                                shared::blueprint_selection::MAX_CONFIGURATION_BYTES];
                            let retained_pages = HEAP.with_heap(|heap|
                                heap.committed_bytes() / PAGE);
                            let history_limit = assembler_raw::assembly::history_limit_after_inputs(
                                GRAPH_HEAP_PAGES, retained_pages,
                            ).unwrap_or_else(|_| fail(Stage::Persist, KernelStatus::ResourceExhausted, true));
                            let (previous, published) = unsafe {
                                assembler_raw::assembly::persist_last_usable(
                                    expected.store_id(), machine, owner, buffers[1], raw_page,
                                    &mut scratch, history_limit, &mut |end| {
                                        HEAP.with_heap(|heap| heap.set_outer_deadline(end)
                                            .map_err(|_| KernelCallError::Kernel(KernelStatus::WrongState)))
                                    },
                                )
                            }.unwrap_or_else(|error| {
                                let status = match error {
                                    assembler_raw::assembly::Error::Raw(
                                        assembler_raw::ReadError::OuterDeadline(status)) => status,
                                    assembler_raw::assembly::Error::Raw(
                                        assembler_raw::ReadError::Kernel(error))
                                    | assembler_raw::assembly::Error::Memory(error) =>
                                        kernel_call_failure_status(error),
                                    assembler_raw::assembly::Error::Capacity
                                    | assembler_raw::assembly::Error::Raw(
                                        assembler_raw::ReadError::Capacity) =>
                                        KernelStatus::ResourceExhausted,
                                    _ => KernelStatus::WrongState,
                                };
                                fail(Stage::Persist, status, true)
                            });
                            owner.record_last_usable_commit(previous, published)
                                .unwrap_or_else(|_| fail(Stage::Persist, KernelStatus::WrongState, true));
                        }
                    }
                    Ok(scriptos_system_services::NamespaceServiceProgress::NodeReadyComplete { .. }) => {}
                    Ok(scriptos_system_services::NamespaceServiceProgress::LaunchRequested {
                        selector, revision, instance, node_id, deadline,
                    }) => {
                        let (target, limits, argument_bytes) = owner.selected_loader_node_target(
                            selector, revision, instance, node_id,
                        ).unwrap_or_else(|_| fail(Stage::Namespace, KernelStatus::WrongState, true));
                        let argument_bytes = argument_bytes.to_vec();
                        let mut action_name = String::new();
                        action_name.push_str(target.reference.action.name);
                        let action = shared::native_action::NativeActionReference {
                            source_object_id: target.reference.action.source_object_id,
                            realm: target.reference.action.realm,
                            name: &action_name,
                        };
                        let reference = shared::native_action::NativeTargetReference {
                            assembly_object_id: target.reference.assembly_object_id,
                            action,
                        };
                        let launcher_epoch = owner.loader_handoff_epoch(selector)
                            .unwrap_or_else(|| fail(Stage::Namespace, KernelStatus::WrongState, true));
                        let arguments = shared::service_blueprint::Arguments::parse(&argument_bytes)
                            .unwrap_or_else(|_| fail(Stage::Namespace, KernelStatus::InvalidDescriptor, true));
                        let launch_arguments: Vec<_> = (0..arguments.len())
                            .map(|index| arguments.get(index).expect("validated Blueprint argv"))
                            .collect();
                        let result = run_selected_launch(
                            owner, reference, limits, &launch_arguments, false, Some((selector, node_id)), launcher_epoch,
                            Some(deadline), &handles, catalog_page,
                        );
                        match result {
                            Some((operation, started_epoch)) => service.finish_launch(operation, started_epoch),
                            None => service.reject_launch(),
                        }.unwrap_or_else(|_| fail(Stage::Namespace, KernelStatus::WrongState, true));
                    }
                    Ok(scriptos_system_services::NamespaceServiceProgress::StopRequested {
                        selector, revision, instance, node_id, child_epoch, deadline,
                    }) => {
                        let (launcher_epoch, exact_child) = owner.selected_loader_node_stop_target(
                            selector, revision, instance, node_id, child_epoch,
                        ).unwrap_or_else(|_| fail(Stage::Namespace, KernelStatus::WrongState, true));
                        match scriptos_system_services::assembler_completion::stop_bound_child(
                            launcher_epoch, exact_child, deadline,
                        ).unwrap_or_else(|_| fail(Stage::Namespace, KernelStatus::WrongState, true)) {
                            Ok(exit) => service.finish_stop(exit, exact_child),
                            Err(_) => service.reject_stop(),
                        }.unwrap_or_else(|_| fail(Stage::Namespace, KernelStatus::WrongState, true));
                    }
                    Err(scriptos_system_services::NamespaceServiceError::Kernel(error)) => {
                        fail(Stage::Namespace, kernel_call_failure_status(error), true)
                    }
                    Err(_) => fail(Stage::Namespace, KernelStatus::WrongState, true),
                }
            }
        }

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
        #[cfg(feature = "package-verification")] runtime_owner: &mut Option<RuntimeAssemblyOwner>,
        #[cfg(feature = "package-verification")]
        initial_selection: Option<shared::startup_abi::InitialBlueprintSelectionObjectId>,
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
            #[cfg(feature = "package-verification")]
            let checked = unsafe {
                assembler_catalog::check_package_graph(
                    inputs,
                    Some(source),
                    buffers[0],
                    pages[0],
                    destination,
                    &mut |end| {
                        HEAP.with_heap(|heap| {
                            heap.set_outer_deadline(end)
                                .map_err(|_| KernelCallError::Kernel(KernelStatus::WrongState))
                        })
                    },
                )
            };
            #[cfg(not(feature = "package-verification"))]
            let checked = unsafe {
                assembler_catalog::check_package_inputs(inputs, buffers[0], pages[0], destination)
            };
            #[cfg(feature = "package-verification")]
            {
                let candidate = checked
                    .map_err(assembler_prepare::Error::PackageContent)?
                    .ok_or(assembler_prepare::Error::Input)?;
                let pending = runtime_owner
                    .as_mut()
                    .ok_or(assembler_prepare::Error::Input)?
                    .prepare(source, candidate, None, |_, _| false)
                    .map_err(assembler_prepare::Error::Runtime)?;
                // Charge every actual retained page, including the pending owned association.
                // Only empty checker backing is returned. No live scratch/owner page is selected.
                let retained_pages = HEAP.with_heap(|heap| {
                    unsafe {
                        bootstrap_heap::decommit_empty_reporting(heap, &mut |call| invoke(call))
                    }
                    .map_err(|error| {
                        assembler_prepare::Error::Assembly(assembler_raw::assembly::Error::Memory(
                            error.error(),
                        ))
                    })?;
                    Ok::<_, assembler_prepare::Error>(heap.committed_bytes() / PAGE)
                })?;
                let history_limit = assembler_raw::assembly::history_limit_after_inputs(
                    GRAPH_HEAP_PAGES,
                    retained_pages,
                )
                .map_err(assembler_prepare::Error::Assembly)?;
                let committed = unsafe {
                    assembler_raw::assembly::persist(
                        expected.store_id(),
                        source,
                        pending.candidate(),
                        buffers[1],
                        pages[1],
                        destination,
                        history_limit,
                        &mut |end| {
                            HEAP.with_heap(|heap| {
                                heap.set_outer_deadline(end)
                                    .map_err(|_| KernelCallError::Kernel(KernelStatus::WrongState))
                            })
                        },
                    )
                }
                .map_err(assembler_prepare::Error::Assembly)?;
                pending
                    .commit(committed)
                    .map_err(assembler_prepare::Error::Runtime)?;
                if let Some(locator) = initial_selection {
                    let owner = runtime_owner
                        .as_ref()
                        .ok_or(assembler_prepare::Error::Input)?;
                    let committed_selection = unsafe {
                        assembler_raw::assembly::persist_initial_selection(
                            expected.store_id(),
                            source,
                            locator,
                            committed,
                            owner,
                            buffers[1],
                            pages[1],
                            destination,
                            history_limit,
                            &mut |end| {
                                HEAP.with_heap(|heap| {
                                    heap.set_outer_deadline(end).map_err(|_| {
                                        KernelCallError::Kernel(KernelStatus::WrongState)
                                    })
                                })
                            },
                        )
                    }
                    .map_err(assembler_prepare::Error::Assembly)?;
                    runtime_owner
                        .as_mut()
                        .ok_or(assembler_prepare::Error::Input)?
                        .retain_initial_loader_configuration(source, committed_selection, committed)
                        .map_err(assembler_prepare::Error::Runtime)?;
                }
            }
            #[cfg(not(feature = "package-verification"))]
            checked.map_err(assembler_prepare::Error::PackageContent)?;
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

    #[cfg(feature = "package-verification")]
    #[allow(clippy::too_many_arguments)]
    fn run_selected_launch(
        owner: &mut RuntimeAssemblyOwner,
        reference: shared::native_action::NativeTargetReference<'_>,
        limits: shared::resource_policy::ResourceLimits,
        arguments: &[&str],
        initial_loader_selected: bool,
        node_binding: Option<(u64, u32)>,
        launcher_epoch: u64,
        request_deadline: Option<shared::kernel_abi::AbsoluteDeadline>,
        handles: &[shared::kernel_abi::RawHandle],
        catalog_page: *mut u8,
    ) -> Option<(u64, u64)> {
            if let Some((selector, node_id)) = node_binding {
                owner.reserve_loader_node_start(selector, node_id)
                    .unwrap_or_else(|_| fail(Stage::LaunchAuthority, KernelStatus::WrongState, true));
            }
            let resolved = owner
                .target(reference)
                .unwrap_or_else(|_| fail(Stage::LaunchAuthority, KernelStatus::WrongState, true));
            let (authority, launch_end) = unsafe {
                scriptos_system_services::assembly_runtime::narrow_system_target(
                    resolved,
                    handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
                    handles[ASSEMBLER_CLOCK_SLOT as usize],
                    m1_system_assembler_launch_issuer_handle(),
                    ASSEMBLER_CALL_DEADLINE_TICKS,
                    request_deadline,
                    1,
                    u32::try_from(limits.handle_entries).unwrap_or_else(|_| {
                        fail(
                            Stage::LaunchAuthority,
                            KernelStatus::ResourceExhausted,
                            true,
                        )
                    }),
                    &mut |call| invoke(call),
                )
            }
            .unwrap_or_else(|error| {
                fail(
                    Stage::LaunchAuthority,
                    kernel_call_failure_status(error),
                    true,
                )
            });
            // The original exact child remains in this caller's table for ordinary Prepare.
            // No BootRoot Process/Start receipt is used as an ordinary target.
            let action = reference.action;
            let assembly_object_id = reference.assembly_object_id;
            owner
                .bind_authority(
                    shared::native_action::NativeTargetReference {
                        assembly_object_id,
                        action,
                    },
                    authority,
                )
                .unwrap_or_else(|_| fail(Stage::LaunchAuthority, KernelStatus::WrongState, true));
            let operation = owner
                .begin_launch(
                    shared::native_action::NativeTargetReference {
                        assembly_object_id,
                        action,
                    },
                    arguments,
                    launch_end,
                )
                .unwrap_or_else(|_| fail(Stage::LaunchAuthority, KernelStatus::WrongState, true));
            let mut index = 0;
            while let Some(expected) = owner
                .launch_source(operation, index)
                .unwrap_or_else(|_| fail(Stage::Assembly, KernelStatus::WrongState, true))
            {
                let source = unsafe {
                    assembler_catalog::acquire_source(
                        expected,
                        handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
                        handles[ASSEMBLER_CLOCK_SLOT as usize],
                        handles[ASSEMBLER_PACKAGE_CLIENT_SLOT as usize],
                        catalog_page,
                        ASSEMBLER_CALL_DEADLINE_TICKS,
                        owner.launch_deadline(operation).unwrap_or_else(|_| {
                            fail(Stage::Assembly, KernelStatus::WrongState, true)
                        }),
                    )
                }
                .unwrap_or_else(|error| {
                    let status = match error {
                        assembler_catalog::Error::Kernel(error) => {
                            kernel_call_failure_status(error)
                        }
                        assembler_catalog::Error::Capacity => KernelStatus::ResourceExhausted,
                        _ => KernelStatus::WrongState,
                    };
                    fail(Stage::PackageContent, status, true)
                });
                unsafe {
                    assembler_catalog::check_source_observation(
                        expected,
                        source,
                        owner.launch_deadline(operation).unwrap_or_else(|_| {
                            fail(Stage::Assembly, KernelStatus::WrongState, true)
                        }),
                    )
                }
                .unwrap_or_else(|error| {
                    let status = match error {
                        assembler_catalog::Error::Kernel(error) => {
                            kernel_call_failure_status(error)
                        }
                        _ => KernelStatus::WrongState,
                    };
                    fail(Stage::PackageContent, status, true)
                });
                unsafe {
                    assembler_catalog::check_source_content(
                        expected,
                        source,
                        owner.launch_deadline(operation).unwrap_or_else(|_| {
                            fail(Stage::Assembly, KernelStatus::WrongState, true)
                        }),
                    )
                }
                .unwrap_or_else(|error| {
                    let status = match error {
                        assembler_catalog::Error::Kernel(error) => {
                            kernel_call_failure_status(error)
                        }
                        _ => KernelStatus::WrongState,
                    };
                    fail(Stage::PackageContent, status, true)
                });
                owner
                    .retain_source(operation, index, source)
                    .unwrap_or_else(|_| fail(Stage::Assembly, KernelStatus::WrongState, true));
                index += 1;
            }
            #[cfg(feature = "m1-boot")]
            {
                let (ordinary_start, ordinary_end) = ordinary_window_span();
                let mut ordinary_buffer = unsafe { &*ORDINARY_BUFFER.0.get() }.borrow_mut();
                // No checker/allocator allocation occurs while the sole original HEAP stream is
                // borrowed. Fill references end before each actual ReadBorrowed invocation.
                let delivery = HEAP
                    .with_heap(|heap| unsafe {
                        scriptos_system_services::assembler_ordinary::deliver_until_prepared_with(
                            owner,
                            operation,
                            heap,
                            handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
                            ordinary_start,
                            ordinary_end,
                            &mut ordinary_buffer,
                            &mut |call| invoke(call),
                            |prepared| {
                                let mut retained =
                                    unsafe { &*ORDINARY_PREPARED.0.get() }.borrow_mut();
                                if retained.is_some() {
                                    fail(Stage::LaunchAuthority, KernelStatus::WrongState, true);
                                }
                                *retained = Some(prepared);
                            },
                        )
                    })
                    .unwrap_or_else(|error| fail_ordinary(error));
                match delivery {
                    scriptos_system_services::assembler_ordinary::Delivery::Terminal(terminal) => {
                        // Vec retirement can deallocate through HEAP, so selector consumption
                        // happens after the mutable HEAP borrow has ended.
                        unsafe {
                            scriptos_system_services::assembler_ordinary::close_local_custody_with(
                                owner,
                                operation,
                                terminal,
                                &mut |call| invoke(call),
                            )
                        }
                        .unwrap_or_else(|error| fail_ordinary(error));
                    }
                    scriptos_system_services::assembler_ordinary::Delivery::Prepared(prepared) => {
                        let retained_prepared = (*unsafe { &*ORDINARY_PREPARED.0.get() }.borrow())
                            .unwrap_or_else(|| {
                                fail(Stage::LaunchAuthority, KernelStatus::WrongState, true)
                            });
                        if retained_prepared != prepared {
                            fail(Stage::LaunchAuthority, KernelStatus::WrongState, true);
                        }
                        let mut retained = unsafe { &*ORDINARY_START.0.get() }.borrow_mut();
                        if retained.is_some() {
                            fail(Stage::LaunchAuthority, KernelStatus::WrongState, true);
                        }
                        unsafe {
                            scriptos_system_services::assembler_ordinary::consume_prepared_with(
                                owner,
                                operation,
                                prepared,
                                handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
                                ordinary_start,
                                &mut |call| invoke(call),
                                |started| {
                                    *retained = Some(started);
                                    *unsafe { &*ORDINARY_PREPARED.0.get() }.borrow_mut() = None;
                                },
                            )
                        }
                        .unwrap_or_else(|error| fail_ordinary(error));
                        drop(retained);
                        let pm_endpoint = assembler_pm_start_handle();
                        {
                            let mut retained = unsafe { &*ORDINARY_START.0.get() }.borrow_mut();
                            let started = retained.as_mut().unwrap_or_else(|| {
                                fail(Stage::LaunchAuthority, KernelStatus::WrongState, true)
                            });
                            unsafe {
                                scriptos_system_services::assembler_ordinary::create_namespace_for_started_with(
                                    started,
                                    handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
                                    ordinary_start,
                                    &mut |call| invoke(call),
                                )
                            }.unwrap_or_else(|error| fail_ordinary(error));
                            unsafe {
                                scriptos_system_services::assembler_ordinary::start_through_pm_with(
                                    started,
                                    pm_endpoint,
                                    launcher_epoch,
                                    handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
                                    ordinary_start,
                                    &mut |call| invoke(call),
                                    |pending| {
                                        if unsafe { &*ORDINARY_PM_INVOCATION.0.get() }.borrow().is_some() {
                                            fail(Stage::LaunchAuthority, KernelStatus::WrongState, true);
                                        }
                                        *unsafe { &*ORDINARY_PROCESS.0.get() }.borrow_mut() = Some(pending.process);
                                        *unsafe { &*ORDINARY_PM_INVOCATION.0.get() }.borrow_mut() = Some(pending);
                                    },
                                )
                            }.unwrap_or_else(|error| fail_ordinary(error));
                        }
                        *unsafe { &*ORDINARY_START.0.get() }.borrow_mut() = None;
                        let mut finished = false;
                        for _ in 0..ORDINARY_PM_PROGRESS_LIMIT {
                            let pending = (*unsafe { &*ORDINARY_PM_INVOCATION.0.get() }.borrow())
                                .unwrap_or_else(|| {
                                    fail(Stage::LaunchAuthority, KernelStatus::WrongState, true)
                                });
                            let deadline = now(handles[ASSEMBLER_CLOCK_SLOT as usize])
                                .and_then(|instant| {
                                    instant
                                        .checked_add_ticks(ASSEMBLER_CALL_DEADLINE_TICKS)
                                        .ok_or(KernelCallError::Kernel(
                                            KernelStatus::ResourceExhausted,
                                        ))
                                })
                                .unwrap_or_else(|error| {
                                    fail(
                                        Stage::LaunchAuthority,
                                        kernel_call_failure_status(error),
                                        true,
                                    )
                                });
                            let status = unsafe {
                                scriptos_system_services::assembler_ordinary::finish_pm_start_invocation_with(
                                    pending,
                                    ordinary_start,
                                    deadline,
                                    &mut |call| invoke(call),
                                    |phase| *unsafe { &*ORDINARY_PM_INVOCATION.0.get() }.borrow_mut() = Some(phase),
                                )
                            };
                            match status {
                                Ok(_) => {
                                    finished = true;
                                    break;
                                }
                                Err(
                                    scriptos_system_services::assembler_ordinary::Error::Pending,
                                ) => {}
                                Err(error) => fail_ordinary(error),
                            }
                        }
                        if !finished {
                            fail(Stage::LaunchAuthority, KernelStatus::DeadlineExceeded, true);
                        }
                        // The StartPermit can still be guarded by the original child LA until
                        // PM reports a terminal result. Keep both the local selector and its
                        // runtime owner across every unknown Start/Invocation outcome.
                        let authority = owner
                            .ordinary_inputs(operation)
                            .unwrap_or_else(|_| {
                                fail(Stage::Assembly, KernelStatus::WrongState, true)
                            })
                            .1
                            .caller_local_la;
                        let pm_reply = (*unsafe { &*ORDINARY_PM_INVOCATION.0.get() }.borrow())
                            .and_then(
                                scriptos_system_services::assembler_ordinary::pm_terminal_reply,
                            )
                            .unwrap_or_else(|| {
                                fail(Stage::LaunchAuthority, KernelStatus::WrongState, true)
                            });
                        let terminal = pm_reply.status();
                        if !scriptos_system_services::assembler_ordinary::pm_status_releases_start_authority(terminal) {
                            // Refusal statuses leave the exact permit in the PM's retained
                            // lifecycle owner. Until its StartFailed cleanup composite exists,
                            // keep our child LA and runtime owner intact and fail-stop.
                            fail(Stage::LaunchAuthority, KernelStatus::OperationDenied, true);
                        }
                        unsafe {
                            scriptos_system_services::assembler_ordinary::close_prepared_local_authority_with(
                                owner,
                                operation,
                                prepared.creator_key,
                                authority,
                                &mut |call| invoke(call),
                            )
                        }
                        .unwrap_or_else(|error| fail_ordinary(error));
                        let process = unsafe { &*ORDINARY_PROCESS.0.get() }.borrow_mut().take();
                        if initial_loader_selected && terminal == shared::process_service::StartOrdinaryStatus::Started {
                            let process = process
                                .unwrap_or_else(|| fail(Stage::LaunchAuthority, KernelStatus::WrongState, true));
                            owner.bind_started_loader(operation, process, pm_reply)
                                .unwrap_or_else(|_| fail(Stage::LaunchAuthority, KernelStatus::WrongState, true));
                        }
                        *unsafe { &*ORDINARY_PM_INVOCATION.0.get() }.borrow_mut() = None;
                        if terminal != shared::process_service::StartOrdinaryStatus::Started {
                            if node_binding.is_some()
                                && terminal == shared::process_service::StartOrdinaryStatus::TargetFailed {
                                if let Some(process) = process {
                                    let close = runtime_native::trap::TrapCall::close_process_coordinator(process)
                                        .unwrap_or_else(|status| fail(Stage::LaunchAuthority, status, true));
                                    unsafe { invoke(close) }
                                        .and_then(runtime_native::trap::KernelCallSuccess::expect_empty)
                                        .unwrap_or_else(|error| fail(Stage::LaunchAuthority,
                                            kernel_call_failure_status(error), true));
                                }
                                return None;
                            }
                            fail(Stage::LaunchAuthority, KernelStatus::ProviderDead, true);
                        }
                        if let Some((selector, node_id)) = node_binding {
                            let process = process.unwrap_or_else(||
                                fail(Stage::LaunchAuthority, KernelStatus::WrongState, true));
                            owner.bind_started_loader_node(
                                selector, node_id, operation, process, pm_reply,
                            ).unwrap_or_else(|_| fail(Stage::LaunchAuthority, KernelStatus::WrongState, true));
                        }
                        return Some((operation, pm_reply.lifecycle_epoch().unwrap_or_else(||
                            fail(Stage::LaunchAuthority, KernelStatus::WrongState, true))));
                    }
                }
            }
            None
    }

    #[cfg(feature = "m1-boot")]
    fn ordinary_window_span() -> (*mut u8, *mut u8) {
        let start: u64;
        let end: u64;
        unsafe {
            core::arch::asm!("lla {start}, {start_symbol}","lla {end}, {end_symbol}",
            start=out(reg)start,end=out(reg)end,start_symbol=sym __scriptos_assembler_ordinary_read_start,
            end_symbol=sym __scriptos_assembler_ordinary_read_end,options(nostack,nomem));
        }
        (start as *mut u8, end as *mut u8)
    }
    #[cfg(feature = "m1-boot")]
    fn fail_ordinary(error: scriptos_system_services::assembler_ordinary::Error) -> ! {
        use scriptos_system_services::assembler_ordinary::Error;
        let status = match error {
            Error::Kernel(e) => kernel_call_failure_status(e),
            Error::Capacity => KernelStatus::ResourceExhausted,
            Error::Provider(_) => KernelStatus::OperationDenied,
            _ => KernelStatus::WrongState,
        };
        fail(Stage::Assembly, status, true)
    }

    fn fail_prepare(error: assembler_prepare::Error) -> ! {
        use assembler_raw::ReadError;
        let (stage, status) = match error {
            #[cfg(feature = "package-verification")]
            assembler_prepare::Error::Runtime(error) => (
                Stage::Assembly,
                match error {
                    scriptos_system_services::assembly_runtime::RuntimeError::Capacity
                    | scriptos_system_services::assembly_runtime::RuntimeError::Exhausted => {
                        KernelStatus::ResourceExhausted
                    }
                    _ => KernelStatus::WrongState,
                },
            ),
            #[cfg(feature = "package-verification")]
            assembler_prepare::Error::Assembly(error) => (
                Stage::Assembly,
                match error {
                    assembler_raw::assembly::Error::Raw(ReadError::Kernel(error))
                    | assembler_raw::assembly::Error::Blueprint(assembler_blueprint::Error::Read(ReadError::Kernel(error)))
                    | assembler_raw::assembly::Error::Memory(error) => {
                        kernel_call_failure_status(error)
                    }
                    assembler_raw::assembly::Error::Capacity
                    | assembler_raw::assembly::Error::Raw(ReadError::Capacity)
                    | assembler_raw::assembly::Error::Blueprint(assembler_blueprint::Error::Read(ReadError::Capacity)) => {
                        KernelStatus::ResourceExhausted
                    }
                    assembler_raw::assembly::Error::Raw(ReadError::OuterDeadline(status)) => status,
                    assembler_raw::assembly::Error::Blueprint(assembler_blueprint::Error::Read(ReadError::OuterDeadline(status))) => status,
                    _ => KernelStatus::WrongState,
                },
            ),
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
