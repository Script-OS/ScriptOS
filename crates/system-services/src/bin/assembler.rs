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
    use core::{
        cell::{RefCell, UnsafeCell},
        ptr::NonNull,
    };
    use runtime_native::{
        heap::{NativeHeap, Owner, Page, PAGE},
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
    fn runtime_system()->bool {
        #[cfg(feature="m1-boot")] {machine_assembler::profile().system()}
        #[cfg(not(feature="m1-boot"))] {true}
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
    const GRAPH_HEAP_PAGES: usize = ASSEMBLER_HEAP_ARENA_BYTES / PAGE;
    const _: () = assert!(MAX_SCRATCH_BYTES >= MAX_BYTES);
    static HEAP_PAGES: Local<[Page; GRAPH_HEAP_PAGES]> =
        Local(UnsafeCell::new([const { Page::EMPTY }; GRAPH_HEAP_PAGES]));
    fn heap_failure(error: KernelCallError) -> ! {
        fail(Stage::Heap, kernel_call_failure_status(error), false)
    }
    struct HeapAllocationFailure;
    impl scriptos_system_services::native_allocator::AllocationFailure for HeapAllocationFailure {
        fn fail(error: KernelCallError) -> ! {
            heap_failure(error)
        }
    }
    #[cfg_attr(feature="package-verification",global_allocator)]
    static HEAP:scriptos_system_services::native_allocator::NativeAllocator<HeapAllocationFailure> =
        scriptos_system_services::native_allocator::NativeAllocator::new();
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
        #[cfg(feature="m1-boot")]
        static __scriptos_assembler_terminal_read_start:u8;
    }

    runtime_native::scriptos_native_entry!(assembler_main);

    fn assembler_main(context: StartupContext<'static>) -> ! {
        let (selector, own, buffers, pages) = prepare_boot(&context);
        run_prepared(context, &selector, own, buffers, pages[0], pages[1])
    }

    #[inline(never)]
    fn prepare_boot(context: &StartupContext<'static>) -> (
        shared::startup_abi::AssemblerBootProvisioning<'static>,
        shared::kernel_abi::ProcessBootContextObservation,
        [shared::kernel_abi::RawHandle; 2],
        [*mut u8; 2],
    ) {
        #[cfg(feature = "m1-boot")]
        let profile = Some(machine_assembler::profile());
        #[cfg(not(feature = "m1-boot"))]
        let profile = None;
        let selector = assembler_runtime::boot_selector(context.data(), profile)
            .unwrap_or_else(|status| fail(Stage::Entry, status, false));
        let expected = selector.binding();
        let source = selector.source_selection();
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
            HEAP.install(heap);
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
            RuntimeAssemblyOwner::new(expected.store_id(), own, selection.workspace_generation(),
                shared::kernel_abi::RawHandle::new(assembler_namespace_provider_slot(runtime_system()),
                    BOOT_INITIAL_HANDLE_GENERATION,shared::kernel_abi::HandleType::Endpoint).unwrap(),
                assembler_pm_start_handle_for(runtime_system()))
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

        (selector, own, buffers, [catalog_page, raw_page])
    }

    // Preparation's complete Catalog checker and the Ready/launch loop have disjoint
    // local state. Keep the latter's continuation out of the verifier's active frame.
    #[inline(never)]
    fn run_prepared(
        context: StartupContext<'static>,
        selector: &shared::startup_abi::AssemblerBootProvisioning<'static>,
        own: shared::kernel_abi::ProcessBootContextObservation,
        buffers: [shared::kernel_abi::RawHandle; 2],
        catalog_page: *mut u8,
        raw_page: *mut u8,
    ) -> ! {
        let handles = assembler_initial_handles();
        let expected = selector.binding();
        let source = selector.source_selection();
        #[cfg(all(feature = "package-verification", feature = "m1-boot"))]
        let initial_loader_selected = selector.initial_selection_object_id().is_some();
        #[cfg(all(feature = "package-verification", not(feature = "m1-boot")))]
        let initial_loader_selected = false;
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
            let result = if runtime_system() {
                let assembly_object_id = owner.selected_target(selection)
                    .unwrap_or_else(|_| fail(Stage::LaunchAuthority, KernelStatus::WrongState, true))
                    .reference.assembly_object_id;
                let reference = shared::native_action::NativeTargetReference {
                    assembly_object_id,
                    action: selection.action(),
                };
                run_selected_launch(owner, reference, selection.limits(),
                    &arguments[..count], initial_loader_selected, None, 0, None, &handles, catalog_page, None)
            } else {
                let mut ordinal = 0;
                let mut last = None;
                while let Some((encoded, limits)) = owner.selected_support_target(selection, ordinal)
                    .unwrap_or_else(|_| fail(Stage::LaunchAuthority, KernelStatus::WrongState, true))
                {
                    let reference = shared::native_action::NativeTargetReference::parse(&encoded)
                        .unwrap_or_else(|_| fail(Stage::LaunchAuthority, KernelStatus::WrongState, true));
                    last = run_selected_launch(owner, reference, limits, &[], false,
                        None, 0, None, &handles, catalog_page, None);
                    if last.is_none() {
                        fail(Stage::LaunchAuthority, KernelStatus::ProviderDead, true);
                    }
                    ordinal += 1;
                }
                last
            };
            #[cfg(feature = "m1-boot")]
            {
                if result.is_none() {
                    fail(Stage::LaunchAuthority, KernelStatus::ProviderDead, true);
                }
                // The provider starts only after the exact PM Started receipt and local
                // LaunchAuthority/RuntimeLaunch retirement.
                let endpoint = shared::kernel_abi::RawHandle::new(
                    assembler_namespace_provider_slot(runtime_system()),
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
            let mut terminal=None;
            let mut user_seat=None;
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
                    let completed = unsafe { scriptos_system_services::assembler_completion::consume_one_from(
                        owner.pm_client(),expected.store_id(), own.boot_generation(), buffers[1], raw_page,
                        &mut *COMPLETION_SCRATCH.0.get()) }
                        .unwrap_or_else(|_| fail(Stage::Persist, KernelStatus::WrongState, true));
                    if let Some(completed) = completed {
                        owner.record_loader_completion(completed)
                            .unwrap_or_else(|_| fail(Stage::Persist, KernelStatus::WrongState, true));
                        owner.retain_completion_record(completed,unsafe{&*COMPLETION_SCRATCH.0.get()}.record())
                            .unwrap_or_else(|_|fail(Stage::Persist,KernelStatus::WrongState,true));
                        if let Some(process)=owner.completed_user_action_process(completed.lifecycle_epoch){
                            unsafe{invoke(TrapCall::close_process_coordinator(process).unwrap())}.and_then(KernelCallSuccess::expect_empty)
                                .unwrap_or_else(|error|fail(Stage::Persist,kernel_call_failure_status(error),true));
                            owner.user_action_process_closed(completed.lifecycle_epoch,process).unwrap_or_else(|_|fail(Stage::Persist,KernelStatus::WrongState,true));
                        }
                    }
                }
                if service.is_idle() {
                    let ready = owner.startup_required_targets_ready(source.unwrap())
                        .unwrap_or_else(|_| fail(Stage::Namespace, KernelStatus::WrongState, true));
                    let checkpoint_end = now(handles[ASSEMBLER_CLOCK_SLOT as usize])
                        .and_then(|now| now.checked_add_ticks(ASSEMBLER_CALL_DEADLINE_TICKS)
                            .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted)))
                        .unwrap_or_else(|error| fail(Stage::Namespace, kernel_call_failure_status(error), true));
                    let status = TrapCall::process_boot_checkpoint(handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
                        ready, checkpoint_end).and_then(|call| unsafe { invoke(call) }
                            .map_err(kernel_call_failure_status));
                    match status {
                        Ok(result) if shared::kernel_abi::BootCheckpointObservation::from_result_words(result.words)
                            .is_some_and(|observation| observation.services_ready == ready) => {},
                        Ok(_) => fail(Stage::Namespace, KernelStatus::InvalidDescriptor, true),
                        Err(status) => fail(Stage::Namespace, status, true),
                    }
                }
                if !runtime_system()&&service.is_idle(){
                    if let Some(seat)=user_seat.as_mut(){
                        if relay_user_seat(seat,terminal.as_mut().unwrap(),owner,handles[ASSEMBLER_CLOCK_SLOT as usize]){user_seat=None;}
                    }else if let Some(selection)=source {
                        user_seat=import_user_shell(owner,selector.package_inputs(),selection,expected.store_id(),
                            buffers[1],raw_page,&handles,catalog_page,&mut terminal,receive_deadline);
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
                    Ok(scriptos_system_services::NamespaceServiceProgress::UserActionRequested)=>{
                        if runtime_system(){fail(Stage::Namespace,KernelStatus::OperationDenied,true);}
                        handle_user_action(service,owner,selector.package_inputs(),source.unwrap_or_else(||fail(Stage::Assembly,KernelStatus::WrongState,true)),
                            expected.store_id(),buffers[1],raw_page,&handles,catalog_page,&mut terminal,&mut user_seat);
                    }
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
                            Some(deadline), &handles, catalog_page, None,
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
    /// The provider keeps the original Reply and borrowed Namespace live through this call.
    /// Caller identity comes from Receive+DescribeBinding; target/argv/request-key carry no authority.
    #[allow(clippy::too_many_arguments)]
    fn handle_user_action(service:&mut scriptos_system_services::NamespaceService,owner:&mut RuntimeAssemblyOwner,
        approved:shared::startup_abi::PackageBootProvisioning<'_>,selection:shared::boot_native_source::BootNativeSourceSelection,
        store:[u8;32],raw_buffer:shared::kernel_abi::RawHandle,raw_page:*mut u8,handles:&[shared::kernel_abi::RawHandle],catalog_page:*mut u8,
        terminal:&mut Option<scriptos_system_services::terminal_client::TerminalClient>,seat:&mut Option<UserSeat>){
        use shared::namespace::{NamespaceStatus as Status,USER_LOOKUP,USER_LAUNCH,USER_OBSERVE,USER_STOP};
        let(request,controller,body)=service.user_action_request().unwrap_or_else(|_|fail(Stage::Namespace,KernelStatus::WrongState,true));
        let body=body.to_vec();
        let finish=|service:&mut scriptos_system_services::NamespaceService,status,words,bytes:&[u8]|service.finish_user_action(status,words,bytes)
            .unwrap_or_else(|_|fail(Stage::Namespace,KernelStatus::WrongState,true));
        let(scope,authority,parent_epoch)=match owner.user_controller(controller){Ok(v)=>v,Err(_)=>{finish(service,Status::InvalidRequest,[0;2],&[]);return;}};
        let stamp=now(handles[ASSEMBLER_CLOCK_SLOT as usize]).unwrap_or_else(|error|fail(Stage::Clock,kernel_call_failure_status(error),true));
        if stamp.clock_epoch()!=scope.clock_epoch||stamp.ticks()>=scope.expires{finish(service,Status::Unavailable,[0;2],&[]);return;}
        match request.operation(){
            USER_LOOKUP=>{
                // The controller's environment is supplied by admission, outside USER_LAUNCH.
                let name=match core::str::from_utf8(&body){Ok(name)if name!="shell"=>name,_=>{finish(service,Status::NotVisible,[0;2],&[]);return;}};
                if owner.user_target(scope,name).is_err(){
                    let candidate=match owner.collect_user_action(approved,selection,scope,name){Ok(candidate)=>candidate,Err(_)=>{finish(service,Status::NotVisible,[0;2],&[]);return;}};
                    let pending=owner.prepare(selection,candidate,None,|_,_|false).unwrap_or_else(|_|fail(Stage::Assembly,KernelStatus::WrongState,true));
                    let mut scratch=alloc::vec![0;MAX_SCRATCH_BYTES.max(shared::native_assembly::MAX_BYTES)];
                    let retained=HEAP.with_heap(|heap|heap.committed_bytes()/PAGE);
                    let limit=assembler_raw::assembly::history_limit_after_inputs(GRAPH_HEAP_PAGES,retained).unwrap_or_else(|_|fail(Stage::Persist,KernelStatus::ResourceExhausted,true));
                    let committed=unsafe{assembler_raw::assembly::persist(store,selection,pending.candidate(),raw_buffer,raw_page,&mut scratch,limit,
                        &mut|end|HEAP.with_heap(|heap|heap.set_outer_deadline(end).map_err(|_|KernelCallError::Kernel(KernelStatus::WrongState))))}
                        .unwrap_or_else(|_|fail(Stage::Persist,KernelStatus::WrongState,true));
                    pending.commit(committed).unwrap_or_else(|_|fail(Stage::Persist,KernelStatus::WrongState,true));
                }
                let(target,_)=owner.user_target(scope,name).unwrap_or_else(|_|fail(Stage::Assembly,KernelStatus::WrongState,true));
                finish(service,Status::Ok,[target.len()as u64,0],&target);
            },
            USER_LAUNCH=>{
                let body=match shared::namespace::user_actions::LaunchBody::parse(&body){Some(v)=>v,None=>{finish(service,Status::InvalidRequest,[0;2],&[]);return;}};
                let target=body.target();let key=request.inline_words()[1];
                let foreground_epoch=body.foreground_epoch();
                let current_seat=seat.as_mut().filter(|seat|seat.operation==controller.selector)
                    .unwrap_or_else(||fail(Stage::Namespace,KernelStatus::WrongState,true));
                if current_seat.controller.is_some_and(|existing|existing!=controller){
                    finish(service,Status::InvalidRequest,[0;2],&[]);return;
                }
                let(expected,limits)=match owner.user_target(scope,target.action.name){Ok(v)=>v,Err(_)=>{finish(service,Status::NotVisible,[0;2],&[]);return;}};
                let mut encoded=[0;shared::native_action::TARGET_BYTES];target.encode_into(&mut encoded).unwrap();
                if encoded!=expected||body.arg(0)!=Some(target.action.name.as_bytes())
                    ||owner.user_action_observation(controller,key,0).unwrap_or_else(|_|fail(Stage::Namespace,KernelStatus::WrongState,true)).is_some(){
                    finish(service,Status::InvalidRequest,[0;2],&[]);return;
                }
                if owner.advance_user_foreground(controller,key,foreground_epoch).is_err(){
                    finish(service,Status::InvalidRequest,[0;2],&[]);return;
                }
                terminal.as_mut().unwrap_or_else(||fail(Stage::LaunchAuthority,KernelStatus::WrongState,true))
                    .set_foreground(foreground_epoch,&mut|call|unsafe{invoke(call)})
                    .unwrap_or_else(|_|fail(Stage::LaunchAuthority,KernelStatus::WrongState,true));
                let arguments:Vec<_>=(0..body.argc()).map(|i|core::str::from_utf8(body.arg(i).unwrap()).unwrap()).collect();
                // Move custody is handed off only after the entire canonical target/controller
                // preflight. Any later unknown result retains this continuation until D90.
                let moved=service.take_user_launch_handles().unwrap_or_else(|_|fail(Stage::Namespace,KernelStatus::WrongState,true));
                let result=run_selected_launch(owner,target,limits,&arguments,false,None,parent_epoch,Some(request.deadline()),handles,catalog_page,
                    Some(UserLaunchInput{authority,end:request.deadline(),environment:None,context:Some(moved[3]),streams:[moved[0],moved[1],moved[2]]}));
                // The contract may not consume stdio or context. After a known MM/PM terminal,
                // close every still-local Move generation; transferred generations are stale.
                for handle in moved{let call=TrapCall::close_initial_handle(handle).unwrap();
                    match unsafe{invoke(call)}.and_then(KernelCallSuccess::expect_empty){Ok(())|Err(KernelCallError::Kernel(KernelStatus::StaleHandle))=>{},
                        Err(error)=>fail(Stage::LaunchAuthority,kernel_call_failure_status(error),true)}}
                if let Some((operation,epoch))=result{
                    owner.bind_user_action(operation,controller,key,foreground_epoch).unwrap_or_else(|_|fail(Stage::Namespace,KernelStatus::WrongState,true));
                    current_seat.controller=Some(controller);
                    finish(service,Status::Ok,[operation,epoch],&[]);
                }else{
                    finish(service,Status::Unavailable,[0;2],&[]);
                }
            },
            USER_OBSERVE|USER_STOP=>{
                let words=request.inline_words();
                let observation=owner.user_action_observation(controller,words[0],words[1]).unwrap_or_else(|_|fail(Stage::Namespace,KernelStatus::WrongState,true));
                let Some((operation,epoch,completion))=observation else{finish(service,Status::NotVisible,[0;2],&[]);return;};
                if request.operation()==USER_OBSERVE{finish(service,Status::Ok,[operation,epoch],completion.map(|bytes|bytes.as_slice()).unwrap_or(&[]));}
                else if completion.is_some(){finish(service,Status::Ok,[operation,epoch],&[]);}
                else{match scriptos_system_services::assembler_completion::stop_bound_child_from(owner.pm_client(),parent_epoch,epoch,request.deadline())
                    .unwrap_or_else(|_|fail(Stage::Namespace,KernelStatus::WrongState,true)){
                    Ok(_)|Err(KernelStatus::AlreadyCompleted)=>finish(service,Status::Ok,[operation,epoch],&[]),Err(_)=>finish(service,Status::Unavailable,[0;2],&[]),
                }}
            },_=>finish(service,Status::InvalidRequest,[0;2],&[]),
        }
    }

    #[allow(clippy::too_many_arguments)]
    struct UserLaunchInput {
        authority:shared::kernel_abi::RawHandle,
        end:shared::kernel_abi::AbsoluteDeadline,
        environment:Option<scriptos_system_services::environment_launch::LaunchEnvironment>,
        context:Option<shared::kernel_abi::RawHandle>,
        streams:[shared::kernel_abi::RawHandle;3],
    }
    /// One M1 seat continuation in this original Assembler loop, not a durable session registry.
    struct UserSeat {
        authority:shared::kernel_abi::RawHandle,
        operation:u64,
        peers:[shared::kernel_abi::RawHandle;3],
        attached:bool,
        interrupt:bool,
        pending_stop_epoch:u64,
        controller:Option<scriptos_system_services::assembly_runtime::UserActionController>,
        input:[u8;256],input_at:usize,input_len:usize,
        output:[u8;256],output_at:usize,output_len:usize,
        output_stream:usize,output_eof:[bool;2],
    }

    fn import_user_shell(owner:&mut RuntimeAssemblyOwner,approved:shared::startup_abi::PackageBootProvisioning<'_>,
        selection:shared::boot_native_source::BootNativeSourceSelection,store:[u8;32],
        raw_buffer:shared::kernel_abi::RawHandle,raw_page:*mut u8,handles:&[shared::kernel_abi::RawHandle],catalog_page:*mut u8,
        terminal:&mut Option<scriptos_system_services::terminal_client::TerminalClient>,end:shared::kernel_abi::AbsoluteDeadline,
    )->Option<UserSeat>{
        use shared::kernel_abi::{RawHandle,HandleType};
        let process=handles[ASSEMBLER_PROCESS_SELF_SLOT as usize];let clock=handles[ASSEMBLER_CLOCK_SLOT as usize];
        let mut admission_key=0;
        let call=TrapCall::import_user_admission(process,Some((&mut admission_key as *mut u64)as u64),end)
            .unwrap_or_else(|status|fail(Stage::LaunchAuthority,status,true));
        let imported=match unsafe{invoke(call)}{
            Ok(result)=>runtime_native::trap::user_launch_authority_from_call_success(result)
                .unwrap_or_else(|error|fail(Stage::LaunchAuthority,kernel_call_failure_status(error),true)),
            Err(KernelCallError::Kernel(KernelStatus::WouldBlock))=>return None,
            Err(error)=>fail(Stage::LaunchAuthority,kernel_call_failure_status(error),true),
        };
        let observed=unsafe{invoke(TrapCall::process_observe_normal_workspace(process,end).unwrap())}
            .and_then(runtime_native::trap::process_normal_workspace_from_call_success)
            .unwrap_or_else(|error|fail(Stage::Context,kernel_call_failure_status(error),true));
        let stamp=now(clock).unwrap_or_else(|error|fail(Stage::Clock,kernel_call_failure_status(error),true));
        if admission_key==0||(observed.workspace_id(),observed.workspace_generation())!=(selection.workspace(),selection.workspace_generation())
            ||imported.2<=stamp.ticks(){fail(Stage::LaunchAuthority,KernelStatus::StalePermit,true);}
        let scope=shared::caller_user_scope::UserScope{user:imported.1,workspace:observed.workspace_id(),
            generation:observed.workspace_generation(),clock_epoch:stamp.clock_epoch(),expires:imported.2};
        if terminal.is_none(){
            let terminal_page=terminal_page_ptr();
            let reply=HEAP.with_heap(|heap|{
                heap.acquire_bulk_window(ASSEMBLER_TERMINAL_PROFILE_KEY).unwrap_or_else(|_|fail(Stage::Memory,KernelStatus::WrongState,true));
                unsafe{bootstrap_heap::finish_pending_reporting(heap,&mut|call|invoke(call))}
                    .unwrap_or_else(|_|fail(Stage::Memory,KernelStatus::WrongState,true))
            });
            let buffer=match reply{shared::memory_service::MmSystemMemoryReply::BulkBufferWindow{buffer,gva,length}
                if gva==terminal_page as u64&&length==4096=>buffer,_=>fail(Stage::Memory,KernelStatus::WrongState,true)};
            *terminal=Some(unsafe{scriptos_system_services::terminal_client::TerminalClient::new(process,clock,
                RawHandle::new(ASSEMBLER_NORMAL_SUPPORT_TERMINAL_SLOT,BOOT_INITIAL_HANDLE_GENERATION,HandleType::Endpoint).unwrap(),buffer,terminal_page)}
                .unwrap_or_else(|_|fail(Stage::Memory,KernelStatus::WrongState,true)));
        }
        terminal.as_mut().unwrap().prepare(admission_key,&mut|call|unsafe{invoke(call)})
            .unwrap_or_else(|_|fail(Stage::LaunchAuthority,KernelStatus::OperationDenied,true));
        let candidate=owner.collect_user_shell(approved,selection,scope)
            .unwrap_or_else(|_|fail(Stage::Assembly,KernelStatus::WrongState,true));
        let pending=owner.prepare(selection,candidate,None,|_,_|false)
            .unwrap_or_else(|_|fail(Stage::Assembly,KernelStatus::WrongState,true));
        let mut scratch=alloc::vec![0;MAX_SCRATCH_BYTES.max(shared::native_assembly::MAX_BYTES)];
        let retained=HEAP.with_heap(|heap|heap.committed_bytes()/PAGE);
        let limit=assembler_raw::assembly::history_limit_after_inputs(GRAPH_HEAP_PAGES,retained)
            .unwrap_or_else(|_|fail(Stage::Persist,KernelStatus::ResourceExhausted,true));
        let committed=unsafe{assembler_raw::assembly::persist(store,selection,pending.candidate(),raw_buffer,raw_page,
            &mut scratch,limit,&mut|end|HEAP.with_heap(|heap|heap.set_outer_deadline(end)
                .map_err(|_|KernelCallError::Kernel(KernelStatus::WrongState))))}
            .unwrap_or_else(|_|fail(Stage::Persist,KernelStatus::WrongState,true));
        pending.commit(committed).unwrap_or_else(|_|fail(Stage::Persist,KernelStatus::WrongState,true));
        drop(scratch);
        let (encoded,limits)=owner.user_shell_target(scope).unwrap_or_else(|_|fail(Stage::Assembly,KernelStatus::WrongState,true));
        let reference=shared::native_action::NativeTargetReference::parse(&encoded).unwrap();
        let end=now(clock).and_then(|instant|instant.checked_add_ticks(ASSEMBLER_CALL_DEADLINE_TICKS)
            .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted)))
            .unwrap_or_else(|error|fail(Stage::Clock,kernel_call_failure_status(error),true));
        if end.clock_epoch!=scope.clock_epoch||end.ticks>=scope.expires{fail(Stage::LaunchAuthority,KernelStatus::DeadlineExceeded,true);}
        let environment_keys=shared::shell_entry::environment_keys();
        let environment=unsafe{scriptos_system_services::environment_launch::prepare(process,clock,
            owner.support_client(shared::environment_service::ENTRY_ID).unwrap_or_else(|_|fail(Stage::Assembly,KernelStatus::WrongState,true)),imported.0,
            shared::environment_policy::EnvironmentPolicy::CallerView{visible_keys:&environment_keys,
                maximum_block_bytes:shared::environment_service::BLOCK_MAX as u32},end)}
            .unwrap_or_else(|error|fail(Stage::Assembly,kernel_call_failure_status(error),true));
        let create=||unsafe{invoke(TrapCall::process_create_byte_channel(process).unwrap())}
            .and_then(runtime_native::trap::ByteChannelCreateSuccess::from_call_success)
            .unwrap_or_else(|error|fail(Stage::LaunchAuthority,kernel_call_failure_status(error),true));
        let input=create();let output=create();let error=create();
        let launched=run_selected_launch(owner,reference,limits,&[],false,None,0,Some(end),handles,catalog_page,
            Some(UserLaunchInput{authority:imported.0,end,environment:Some(environment),context:None,streams:[input.source(),output.sink(),error.sink()]}))
            .unwrap_or_else(||fail(Stage::LaunchAuthority,KernelStatus::ProviderDead,true));
        Some(UserSeat{authority:imported.0,operation:launched.0,peers:[input.sink(),output.source(),error.source()],
            attached:false,interrupt:false,pending_stop_epoch:0,controller:None,input:[0;256],input_at:0,input_len:0,output:[0;256],output_at:0,output_len:0,output_stream:0,output_eof:[false;2]})
    }

    fn relay_user_seat(seat:&mut UserSeat,terminal:&mut scriptos_system_services::terminal_client::TerminalClient,
        owner:&RuntimeAssemblyOwner,clock:shared::kernel_abi::RawHandle)->bool{
        use shared::byte_stream::{ByteIoResult,ByteIoOutcomeKind};
        let (process,shell_epoch,observation,completed)=owner.started_observation(seat.operation)
            .unwrap_or_else(|_|fail(Stage::LaunchAuthority,KernelStatus::WrongState,true));
        if !seat.attached&&observation==Some(shared::namespace::NodeObservation::Ready){
            terminal.attach(&mut|call|unsafe{invoke(call)}).unwrap_or_else(|_|fail(Stage::LaunchAuthority,KernelStatus::WrongState,true));
            seat.attached=true;
        }
        if seat.attached{
            let (event_epoch,events)=terminal.poll(&mut|call|unsafe{invoke(call)}).unwrap_or_else(|_|fail(Stage::Idle,KernelStatus::WrongState,true));
            if events&scriptos_system_services::terminal_session::INTERRUPT_REQUESTED!=0{
                if owner.user_foreground_epoch(seat.operation).ok()==Some(event_epoch){
                    seat.input.fill(0);seat.input_at=0;seat.input_len=0;
                    seat.interrupt=true;
                    if event_epoch!=0{seat.pending_stop_epoch=event_epoch;}
                }
            }
            if seat.pending_stop_epoch!=0{
                let children=seat.controller.map(|controller|owner.user_foreground_children(controller,seat.operation,seat.pending_stop_epoch)).unwrap_or_default();
                let instant=now(clock).unwrap_or_else(|error|fail(Stage::Clock,kernel_call_failure_status(error),true));
                let stop_deadline=instant.checked_add_ticks(ASSEMBLER_CALL_DEADLINE_TICKS)
                    .unwrap_or_else(||fail(Stage::Clock,KernelStatus::ResourceExhausted,true));
                let mut all_terminal=true;
                for child_epoch in children{
                    match scriptos_system_services::assembler_completion::stop_bound_child_from(
                        owner.pm_client(),shell_epoch,child_epoch,stop_deadline)
                        .unwrap_or_else(|_|fail(Stage::LaunchAuthority,KernelStatus::WrongState,true)){
                        Ok(_) | Err(KernelStatus::AlreadyCompleted)=>{},
                        Err(KernelStatus::DeadlineExceeded)=>all_terminal=false,
                        Err(_)=>fail(Stage::LaunchAuthority,KernelStatus::WrongState,true),
                    }
                }
                if all_terminal{seat.pending_stop_epoch=0;}
            }
            if seat.input_at==seat.input_len{
                seat.input_at=0;
                seat.input_len=if seat.interrupt{seat.interrupt=false;seat.input[0]=3;1}else{
                    match terminal.read(&mut seat.input,&mut|call|unsafe{invoke(call)}){
                        Ok(n)=>n,Err(scriptos_system_services::terminal_client::Error::Provider(shared::terminal_service::Status::WouldBlock))=>0,
                        Err(_)=>fail(Stage::Idle,KernelStatus::WrongState,true),
                    }
                };
            }
            if seat.input_at<seat.input_len{
                let bytes=&seat.input[seat.input_at..seat.input_len];
                let result=unsafe{invoke(TrapCall::byte_sink_write(seat.peers[0],bytes.as_ptr()as u64,bytes.len()as u64).unwrap())}
                    .unwrap_or_else(|error|fail(Stage::Idle,kernel_call_failure_status(error),true));
                let result=ByteIoResult::from_write_words(result.words,bytes.len()as u64).unwrap_or_else(||fail(Stage::Idle,KernelStatus::WrongState,true));
                match result.kind{ByteIoOutcomeKind::Bytes=>seat.input_at+=result.count as usize,
                    ByteIoOutcomeKind::WouldBlock|ByteIoOutcomeKind::BrokenStream=>{},_=>fail(Stage::Idle,KernelStatus::WrongState,true)}
            }
            if seat.output_at==seat.output_len{
                seat.output_at=0;seat.output_len=0;
                let stream=seat.output_stream;let peer=seat.peers[1+stream];seat.output_stream^=1;
                let result=unsafe{invoke(TrapCall::byte_source_read(peer,seat.output.as_mut_ptr()as u64,seat.output.len()as u64).unwrap())}
                    .unwrap_or_else(|error|fail(Stage::Idle,kernel_call_failure_status(error),true));
                let result=ByteIoResult::from_read_words(result.words,seat.output.len()as u64).unwrap_or_else(||fail(Stage::Idle,KernelStatus::WrongState,true));
                match result.kind{ByteIoOutcomeKind::Bytes=>seat.output_len=result.count as usize,
                    ByteIoOutcomeKind::WouldBlock=>{},ByteIoOutcomeKind::EndOfFile=>seat.output_eof[stream]=true,
                    _=>fail(Stage::Idle,KernelStatus::WrongState,true)}
            }
            if seat.output_at<seat.output_len{
                match terminal.write(&seat.output[seat.output_at..seat.output_len],&mut|call|unsafe{invoke(call)}){
                    Ok(n)=>seat.output_at+=n,Err(scriptos_system_services::terminal_client::Error::Provider(shared::terminal_service::Status::WouldBlock))=>{},
                    Err(_)=>fail(Stage::Idle,KernelStatus::WrongState,true),
                }
            }
        }
        if completed.is_some()&&(!seat.attached||(seat.output_at==seat.output_len&&seat.output_eof==[true;2])){
            terminal.close(&mut|call|unsafe{invoke(call)}).unwrap_or_else(|_|fail(Stage::Idle,KernelStatus::WrongState,true));
            for peer in seat.peers{unsafe{invoke(TrapCall::close_initial_handle(peer).unwrap())}.and_then(KernelCallSuccess::expect_empty)
                .unwrap_or_else(|error|fail(Stage::Idle,kernel_call_failure_status(error),true));}
            unsafe{invoke(TrapCall::close_process_coordinator(process).unwrap())}.and_then(KernelCallSuccess::expect_empty)
                .unwrap_or_else(|error|fail(Stage::Idle,kernel_call_failure_status(error),true));
            unsafe{invoke(TrapCall::close_system_launch_authority(seat.authority).unwrap())}.and_then(KernelCallSuccess::expect_empty)
                .unwrap_or_else(|error|fail(Stage::Idle,kernel_call_failure_status(error),true));
            return true;
        }false
    }

    fn terminal_page_ptr()->*mut u8{
        let address:u64;unsafe{core::arch::asm!("lla {address}, {symbol}",address=out(reg)address,
            symbol=sym __scriptos_assembler_terminal_read_start,options(nostack,nomem));}address as *mut u8
    }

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
        user_launch:Option<UserLaunchInput>,
    ) -> Option<(u64, u64)> {
            if let Some((selector, node_id)) = node_binding {
                owner.reserve_loader_node_start(selector, node_id)
                    .unwrap_or_else(|_| fail(Stage::LaunchAuthority, KernelStatus::WrongState, true));
            }
            let support_binding = if !runtime_system() && !initial_loader_selected && node_binding.is_none() {
                Some(owner.reserve_support_start(reference).unwrap_or_else(|_|
                    fail(Stage::LaunchAuthority,KernelStatus::WrongState,true)))
            } else {None};
            let resolved = owner
                .target(reference)
                .unwrap_or_else(|_| fail(Stage::LaunchAuthority, KernelStatus::WrongState, true));
            let (authority,rpc_end,held_end,environment,user_streams,user_context)=if let Some(user)=user_launch {
                if !matches!(reference.action.realm,shared::native_action::DeploymentRealm::User(_)){
                    fail(Stage::LaunchAuthority,KernelStatus::OperationDenied,true);
                }
                (user.authority,user.end,None,user.environment,Some(user.streams),user.context)
            }else{
            // The snapshot/narrow RPC uses the short request deadline. The returned child end
            // is the exact deadline inherited from the machine-held issuer grant.
            let (authority, rpc_end, held_end) = unsafe {
                scriptos_system_services::assembly_runtime::narrow_system_target(
                    resolved,
                    handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
                    handles[ASSEMBLER_CLOCK_SLOT as usize],
                    assembler_launch_issuer_handle(runtime_system()),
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
            (authority,rpc_end,Some(held_end),None,None,None)
            };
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
            let operation=match environment {
                Some(environment)=>owner.begin_launch_with_environment(reference,arguments,environment,rpc_end),
                None=>owner.begin_launch(reference,arguments,rpc_end),
            }.unwrap_or_else(|_|fail(Stage::LaunchAuthority,KernelStatus::WrongState,true));
            if let Some(held_end) = held_end {
                owner.bind_system_held_end(operation, held_end)
                    .unwrap_or_else(|_| fail(Stage::LaunchAuthority, KernelStatus::WrongState, true));
            }
            let mut uart_byte_peers = None;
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
                        let pm_endpoint = assembler_pm_start_handle_for(runtime_system());
                        {
                            let mut retained = unsafe { &*ORDINARY_START.0.get() }.borrow_mut();
                            let started = retained.as_mut().unwrap_or_else(|| {
                                fail(Stage::LaunchAuthority, KernelStatus::WrongState, true)
                            });
                            if started.plan.entry_contract_id() == shared::uart_driver::UART_ENTRY_CONTRACT_ID {
                                let (initial, peers) = prepare_uart_initial_handles(
                                    handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
                                    started.plan,
                                );
                                for (spec, handle) in shared::uart_driver::initial_handle_specs()[2..]
                                    .iter().zip(initial) {
                                    started.bind_initial_handle(spec.slot, handle)
                                        .unwrap_or_else(|error| fail_ordinary(error));
                                }
                                uart_byte_peers = Some(peers);
                            } else if started.plan.entry_contract_id()
                                == shared::terminal_service::TERMINAL_ENTRY_CONTRACT_ID {
                                let (selector, node_id) = node_binding.unwrap_or_else(||
                                    fail(Stage::LaunchAuthority, KernelStatus::OperationDenied, true));
                                let initial = owner.take_uart_byte_peers_for_terminal(operation, selector, node_id)
                                    .unwrap_or_else(|_| fail(Stage::LaunchAuthority, KernelStatus::WrongState, true));
                                started.bind_initial_handles(&initial)
                                    .unwrap_or_else(|error| fail_ordinary(error));
                            }
                            if matches!(started.plan.entry_contract_id(),id if id==shared::shell_entry::ENTRY_ID||id==shared::file_actions::ENTRY_ID||id==shared::environment_actions::ENTRY_ID){
                                let streams=user_streams.unwrap_or_else(||fail(Stage::LaunchAuthority,KernelStatus::WrongState,true));
                                for(slot,handle)in [3,4,5].into_iter().zip(streams){started.bind_initial_handle(slot,handle).unwrap_or_else(|error|fail_ordinary(error));}
                                if matches!(started.plan.entry_contract_id(),id if id==shared::file_actions::ENTRY_ID||id==shared::environment_actions::ENTRY_ID){
                                    started.bind_initial_handle(9,user_context.unwrap_or_else(||fail(Stage::LaunchAuthority,KernelStatus::WrongState,true)))
                                        .unwrap_or_else(|error|fail_ordinary(error));
                                }
                            }
                            unsafe {
                                scriptos_system_services::assembler_ordinary::create_namespace_for_started_with(
                                    started,
                                    handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
                                    ordinary_start,
                                    &mut |call| invoke(call),
                                )
                            }.unwrap_or_else(|error| fail_ordinary(error));
                            unsafe {
                                scriptos_system_services::assembler_ordinary::create_service_endpoints_for_started_with(
                                    started,
                                    owner,
                                    handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
                                    ordinary_start,
                                    ordinary_end,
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
                            if (node_binding.is_some() || user_streams.is_some())
                                && terminal == shared::process_service::StartOrdinaryStatus::TargetFailed {
                                if let Some(peers) = uart_byte_peers {
                                    for peer in peers {
                                        let close = TrapCall::close_initial_handle(peer).unwrap_or_else(|status|
                                            fail(Stage::LaunchAuthority, status, true));
                                        unsafe { invoke(close) }.and_then(KernelCallSuccess::expect_empty)
                                            .unwrap_or_else(|error| fail(Stage::LaunchAuthority,
                                                kernel_call_failure_status(error), true));
                                    }
                                }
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
                        if let Some((revision,instance)) = support_binding {
                            let process = process.unwrap_or_else(||fail(Stage::LaunchAuthority,KernelStatus::WrongState,true));
                            owner.bind_started_support(operation,revision,instance,process,pm_reply)
                                .unwrap_or_else(|_|fail(Stage::LaunchAuthority,KernelStatus::WrongState,true));
                        }
                        if let Some((selector, node_id)) = node_binding {
                            let process = process.unwrap_or_else(||
                                fail(Stage::LaunchAuthority, KernelStatus::WrongState, true));
                            owner.bind_started_loader_node(
                                selector, node_id, operation, process, pm_reply,
                            ).unwrap_or_else(|_| fail(Stage::LaunchAuthority, KernelStatus::WrongState, true));
                            if let Some(peers) = uart_byte_peers {
                                owner.bind_uart_byte_peers(operation, peers)
                                    .unwrap_or_else(|_| fail(Stage::LaunchAuthority, KernelStatus::WrongState, true));
                            }
                        }
                        return Some((operation, pm_reply.lifecycle_epoch().unwrap_or_else(||
                            fail(Stage::LaunchAuthority, KernelStatus::WrongState, true))));
                    }
                }
            }
            None
    }

    #[cfg(feature = "m1-boot")]
    fn prepare_uart_initial_handles(
        process_self: shared::kernel_abi::RawHandle,
        plan: shared::namespace::CoreInitialPlan,
    ) -> ([shared::kernel_abi::RawHandle; 2], [shared::kernel_abi::RawHandle; 2]) {
        use runtime_native::trap::ByteChannelCreateSuccess;
        let specs = shared::uart_driver::initial_handle_specs();
        if plan.entry_contract_id() != shared::uart_driver::UART_ENTRY_CONTRACT_ID
            || plan.extra_count() != specs.len()
            || specs.iter().enumerate().any(|(index, spec)| plan.extra(index) != Some(*spec))
        { fail(Stage::LaunchAuthority, KernelStatus::OperationDenied, true); }
        let create = || {
            let call = TrapCall::process_create_byte_channel(process_self).unwrap();
            unsafe { invoke(call) }.and_then(ByteChannelCreateSuccess::from_call_success)
                .unwrap_or_else(|error| fail(Stage::LaunchAuthority, kernel_call_failure_status(error), true))
        };
        let rx = create();
        let tx = create();
        ([rx.sink(), tx.source()], [rx.source(), tx.sink()])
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
        let detail = match &error {
            assembler_prepare::Error::PackageContent(error) => Some(package_failure_detail(error)),
            _ => None,
        };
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
        fail_with_detail(stage, status, false, detail);

        fn raw_status(error: assembler_raw::Error<ReadError>) -> KernelStatus {
            match error {
                assembler_raw::Error::Source(ReadError::Kernel(error)) => {
                    kernel_call_failure_status(error)
                }
                _ => KernelStatus::WrongState,
            }
        }
    }

    // Public error classes only. The digest contains no package, source, input or secret bytes.
    fn package_failure_detail(error: &assembler_catalog::Error) -> [u32; 2] {
        use assembler_catalog::Error;
        use shared::{build_provenance::BuildProvenanceError as B, package_catalog_service::Error as P};
        match error {
            Error::Kernel(error) => [1, match error {
                KernelCallError::Kernel(status) => *status as u32,
                KernelCallError::UnknownKernelStatus(_) => 0x10000,
                KernelCallError::NonCanonicalFailure(status) => 0x20000 | *status as u32,
                KernelCallError::NonCanonicalSuccess => 0x30000,
            }],
            Error::Protocol(error) => [2, match error {
                P::Shape => 1, P::Operation => 2, P::Output => 3, P::Observation => 4, P::Binding => 5,
                P::Transport(status) => 0x10000 | *status as u32,
                P::Delivery(status) => 0x20000 | *status as u32,
            }],
            Error::Provider(status) => [3, *status as u32],
            Error::Body => [4, 0],
            Error::Capacity => [5, 0],
            Error::Provenance(error) => [6, match error {
                B::InvalidLength => 1, B::InvalidMagic => 2, B::UnsupportedVersion(_) => 3,
                B::UnsupportedSignatureAlgorithm(_) => 4, B::UnknownFlags => 5,
                B::NonZeroReserved => 6, B::ZeroTrustPolicyEpoch => 7, B::ZeroIdentity => 8,
                B::InvalidTrustRoster => 9, B::TrustPolicyEpochMismatch => 10,
                B::PackageRevisionMismatch => 11, B::UnknownSigningKey => 12,
                B::InvalidVerifyingKey => 13, B::SignatureMismatch => 14,
            }],
        }
    }

    fn fail(stage: Stage, status: KernelStatus, ready: bool) -> ! {
        fail_with_detail(stage, status, ready, None)
    }

    fn fail_with_detail(stage: Stage, status: KernelStatus, ready: bool, detail: Option<[u32; 2]>) -> ! {
        if ready {
            let _ = unsafe { invoke(TrapCall::process_exit_declare(status as u32, stage as u32)) };
        } else {
            let mut hash = blake3::Hasher::new();
            hash.update(b"ScriptOS Assembler Failure v1\0");
            hash.update(&(stage as u32).to_le_bytes());
            hash.update(&(status as u32).to_le_bytes());
            if let Some(detail) = detail {
                for word in detail { hash.update(&word.to_le_bytes()); }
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
    panic!("scriptos-assembler requires the ScriptOS Native target");
}
