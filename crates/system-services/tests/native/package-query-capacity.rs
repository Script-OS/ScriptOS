//! Native Package capacity scenario. Uses the original Assembler authority and MM stream.
//! The scenario producer substitutes only SYSTEM's Assembler ELF; quotas stay unchanged.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

// Reuse the actual client implementation, including descriptor custody and terminal closes.
#[cfg(target_os = "scriptos")]
#[path = "../../src/assembler_catalog.rs"]
mod assembler_catalog;
#[cfg(target_os = "scriptos")]
#[path = "../../src/boot_invocation.rs"]
mod boot_invocation;

#[cfg(target_os = "scriptos")]
mod native {
    use core::{cell::UnsafeCell, mem::MaybeUninit};
    use runtime_native::{
        memory::{AnonymousMemory, Progress},
        trap::{
            invoke, process_boot_context_from_call_success, BootMonotonicInstant, KernelCallError,
            KernelCallSuccess, TrapCall,
        },
        StartupContext,
    };
    use scriptos_system_services::{assembler_prepare, assembler_raw, assembler_runtime};
    use shared::{
        kernel_abi::{decode_request, DecodedKernelRequest, KernelStatus, RawHandle},
        memory_service::{
            MmAnonymousPageRange, MmAnonymousReservationSpec, MmSystemMemoryReply as Reply,
            MmSystemMemoryRequest as Request,
        },
        system_boot::*,
    };

    mod machine_assembler {
        include!(env!("SCRIPTOS_M1_ASSEMBLER_PROFILE_RS"));
    }
    #[no_mangle]
    #[link_section = ".scriptos.assembler.profile"]
    pub static __scriptos_m1_assembler_build_profile: [u8;
        shared::boot_policy::M1AssemblerRootBuildProfile::ELF_METADATA_BYTES] =
        machine_assembler::PROFILE_METADATA;

    #[repr(transparent)]
    struct Local<T>(UnsafeCell<T>);
    // One initial Thread owns the entire test. Controls remain wired even on fail-stop.
    unsafe impl<T> Sync for Local<T> {}
    static MEMORY: Local<MaybeUninit<AnonymousMemory>> =
        Local(UnsafeCell::new(MaybeUninit::uninit()));
    const PRESSURE_PAGES: u32 = 512;
    const SCRATCH_PAGES: u32 = 64;
    const SCRATCH_BYTES: usize = SCRATCH_PAGES as usize * 4096;
    const _: () = assert!(SCRATCH_BYTES >= shared::boot_native_source::MAX_SOURCE_BYTES);
    const _: () = assert!(SCRATCH_BYTES >= shared::package_record::MAX_BYTES);

    #[derive(Clone, Copy)]
    #[repr(u32)]
    enum Stage {
        Entry = 1,
        Memory = 2,
        Prepare = 3,
        Source = 4,
        Refusal = 5,
        Buffer = 6,
        Followup = 7,
        Ready = 8,
        Idle = 9,
    }

    extern "C" {
        static __scriptos_assembler_catalog_read_start: u8;
        static __scriptos_assembler_raw_read_start: u8;
    }
    runtime_native::scriptos_native_entry!(assembler_main);

    fn assembler_main(context: StartupContext<'static>) -> ! {
        let selector = assembler_runtime::boot_selector(context.data())
            .unwrap_or_else(|status| fail(Stage::Entry, status));
        let source = selector
            .source_selection()
            .filter(|s| Some(*s) == machine_assembler::profile().source_selection())
            .unwrap_or_else(|| fail(Stage::Entry, KernelStatus::OperationDenied));
        let expected = selector.binding();
        let handles = assembler_initial_handles();
        let clock = handles[ASSEMBLER_CLOCK_SLOT as usize];
        let process = handles[ASSEMBLER_PROCESS_SELF_SLOT as usize];
        let package = handles[ASSEMBLER_PACKAGE_CLIENT_SLOT as usize];
        let deadline = now(clock)
            .checked_add_ticks(ASSEMBLER_CALL_DEADLINE_TICKS)
            .unwrap_or_else(|| fail(Stage::Entry, KernelStatus::ResourceExhausted));
        let own = unsafe {
            invoke(
                TrapCall::process_describe_boot_context(process, deadline)
                    .unwrap_or_else(|status| fail(Stage::Entry, status)),
            )
        }
        .and_then(process_boot_context_from_call_success)
        .unwrap_or_else(|_| fail(Stage::Entry, KernelStatus::WrongState));
        if own.root_role() != machine_assembler::ROOT_ROLE
            || source.workspace() != own.system_workspace()
        {
            fail(Stage::Entry, KernelStatus::OperationDenied);
        }
        let (catalog_page, raw_page) = pages();
        let buffers = assembler_runtime::acquire_windows(catalog_page as u64, raw_page as u64)
            .unwrap_or_else(|_| fail(Stage::Memory, KernelStatus::WrongState));
        // Requests 1 and 2 have completed and closed. No second client advances this sender.
        let client = AnonymousMemory::new(
            process,
            clock,
            handles[ASSEMBLER_MEMORY_CLIENT_SLOT as usize],
            2,
            ASSEMBLER_CALL_DEADLINE_TICKS,
            ASSEMBLER_CALL_DEADLINE_TICKS,
        )
        .unwrap_or_else(|_| fail(Stage::Memory, KernelStatus::InvalidDescriptor));
        let client = unsafe { (&mut *MEMORY.0.get()).write(client) };
        let spec = MmAnonymousReservationSpec::new(PRESSURE_PAGES, 16).unwrap();
        let request_id = client.next_request_id().unwrap();
        let reserved = drive(
            client,
            Request::ReserveAnonymous {
                request: request_id,
                spec,
            },
        );
        let Reply::Reserved { reservation, gva } = reserved else {
            fail(Stage::Memory, KernelStatus::WrongState);
        };
        let all = MmAnonymousPageRange::new(0, u64::from(PRESSURE_PAGES)).unwrap();
        let scratch = MmAnonymousPageRange::new(0, u64::from(SCRATCH_PAGES)).unwrap();
        let request_id = client.next_request_id().unwrap();
        drive(
            client,
            Request::CommitAnonymous {
                request: request_id,
                reservation,
                range: all,
            },
        );

        // Only the committed prefix is borrowed. Preparation/source reads do not warm the
        // Package content checker. The pressure allocation remains live throughout refusal.
        unsafe {
            let destination = core::slice::from_raw_parts_mut(gva as *mut u8, SCRATCH_BYTES);
            destination.fill(0);
            assembler_prepare::prepare(
                expected,
                buffers[0],
                catalog_page,
                buffers[1],
                raw_page,
                destination,
            )
            .unwrap_or_else(|_| fail(Stage::Prepare, KernelStatus::WrongState));
            assembler_raw::read_boot_source(
                expected.store_id(),
                source,
                buffers[1],
                raw_page,
                destination,
            )
            .unwrap_or_else(|_| fail(Stage::Source, KernelStatus::WrongState));
            let result = crate::assembler_catalog::check_package_inputs_with(
                selector.package_inputs(),
                process,
                clock,
                package,
                buffers[0],
                catalog_page,
                ASSEMBLER_CALL_DEADLINE_TICKS,
                destination,
                &mut |call| {
                    if matches!(decode_request(call.call() as u64, call.words()),
                        Ok(DecodedKernelRequest::CapInvoke(cap))
                        if cap.target == package)
                    {
                        // The original helper has snapshotted and cleared its descriptor.
                        // End this owner borrow before the real Start transfers the window.
                        core::slice::from_raw_parts_mut(
                            catalog_page,
                            shared::package_catalog_service::WINDOW_BYTES,
                        )
                        .fill(0xa5);
                    }
                    invoke(call)
                },
            );
            if result
                != Err(crate::assembler_catalog::Error::Provider(
                    shared::package_catalog_service::Status::ResourceExhausted,
                ))
            {
                // Unknown transport/custody never permits an owner-window read or a new MM ID.
                fail(Stage::Refusal, KernelStatus::WrongState);
            }
            if core::slice::from_raw_parts(
                catalog_page,
                shared::package_catalog_service::WINDOW_BYTES,
            )
            .iter()
            .any(|b| *b != 0xa5)
            {
                fail(Stage::Buffer, KernelStatus::WrongState);
            }
        }
        // All pressure payload references ended before Decommit. Retain the same reservation
        // and original stream; recommit only the private scratch for the subsequent query.
        let request_id = client.next_request_id().unwrap();
        drive(
            client,
            Request::DecommitAnonymous {
                request: request_id,
                reservation,
                range: all,
            },
        );
        let request_id = client.next_request_id().unwrap();
        drive(
            client,
            Request::CommitAnonymous {
                request: request_id,
                reservation,
                range: scratch,
            },
        );
        unsafe {
            let destination = core::slice::from_raw_parts_mut(gva as *mut u8, SCRATCH_BYTES);
            destination.fill(0);
            crate::assembler_catalog::check_package_inputs_with(
                selector.package_inputs(),
                process,
                clock,
                package,
                buffers[0],
                catalog_page,
                ASSEMBLER_CALL_DEADLINE_TICKS,
                destination,
                &mut |call| invoke(call),
            )
            .unwrap_or_else(|_| fail(Stage::Followup, KernelStatus::WrongState));
        }
        let request_id = client.next_request_id().unwrap();
        drive(
            client,
            Request::DecommitAnonymous {
                request: request_id,
                reservation,
                range: scratch,
            },
        );
        let request_id = client.next_request_id().unwrap();
        drive(
            client,
            Request::ReleaseAnonymous {
                request: request_id,
                reservation,
            },
        );
        let ready = TrapCall::boot_root_ready(m1_assembler_ready_contract_digest(
            machine_assembler::profile(),
        ))
        .unwrap_or_else(|status| fail(Stage::Ready, status));
        unsafe { invoke(ready) }
            .and_then(KernelCallSuccess::expect_empty)
            .unwrap_or_else(|_| fail(Stage::Ready, KernelStatus::WrongState));
        loop {
            let end = now(clock)
                .checked_add_ticks(ASSEMBLER_IDLE_SLEEP_TICKS)
                .unwrap_or_else(|| fail(Stage::Idle, KernelStatus::ResourceExhausted));
            let call = TrapCall::sleep_until(end).unwrap_or_else(|s| fail(Stage::Idle, s));
            match unsafe { invoke(call) }.and_then(KernelCallSuccess::expect_empty) {
                Err(KernelCallError::Kernel(
                    KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                )) => {}
                _ => fail(Stage::Idle, KernelStatus::WrongState),
            }
        }
    }

    // Finite test driver. Completed means the exact original Invocation Close succeeded.
    // Any failure or poll exhaustion retains the wired client and goes directly to fail-stop.
    fn drive(client: &mut AnonymousMemory, request: Request) -> Reply {
        client
            .begin(request)
            .unwrap_or_else(|_| fail(Stage::Memory, KernelStatus::WrongState));
        for _ in 0..64 {
            match unsafe { client.poll_with(&mut |call| invoke(call)) } {
                Ok(Progress::Pending) => {}
                Ok(Progress::Completed {
                    request: got,
                    reply,
                }) if got == request => {
                    let exact = match (request, reply) {
                        (Request::ReserveAnonymous { spec, .. }, Reply::Reserved { gva, .. }) => {
                            gva != 0
                                && gva % (1u64 << spec.alignment_log2()) == 0
                                && gva.checked_add(spec.length()).is_some()
                        }
                        (
                            Request::CommitAnonymous { reservation, .. },
                            Reply::Committed { reservation: got },
                        )
                        | (
                            Request::DecommitAnonymous { reservation, .. },
                            Reply::Decommitted { reservation: got },
                        )
                        | (
                            Request::ReleaseAnonymous { reservation, .. },
                            Reply::Released { reservation: got },
                        ) => reservation == got,
                        _ => false,
                    };
                    if exact {
                        return reply;
                    }
                    fail(Stage::Memory, KernelStatus::WrongState);
                }
                _ => fail(Stage::Memory, KernelStatus::WrongState),
            }
        }
        fail(Stage::Memory, KernelStatus::ResourceExhausted)
    }

    fn now(clock: RawHandle) -> BootMonotonicInstant {
        unsafe { invoke(TrapCall::clock_now(clock).unwrap()) }
            .and_then(BootMonotonicInstant::from_call_success)
            .unwrap_or_else(|_| fail(Stage::Entry, KernelStatus::WrongState))
    }
    fn pages() -> (*mut u8, *mut u8) {
        let catalog: u64;
        let raw: u64;
        unsafe {
            core::arch::asm!("lla {address}, {symbol}", address = out(reg) catalog,
                symbol = sym __scriptos_assembler_catalog_read_start, options(nostack, nomem));
            core::arch::asm!("lla {address}, {symbol}", address = out(reg) raw,
                symbol = sym __scriptos_assembler_raw_read_start, options(nostack, nomem));
        }
        (catalog as *mut u8, raw as *mut u8)
    }
    fn fail(stage: Stage, status: KernelStatus) -> ! {
        let mut hash = blake3::Hasher::new();
        hash.update(b"ScriptOS Package Capacity Test v1\0");
        hash.update(&(stage as u32).to_le_bytes());
        hash.update(&(status as u32).to_le_bytes());
        if let Ok(call) =
            TrapCall::boot_root_ready_failed(status as u32, *hash.finalize().as_bytes())
        {
            let _ = unsafe { invoke(call) };
        }
        runtime_native::entry_contract_failure()
    }
}

#[cfg(not(target_os = "scriptos"))]
fn main() {
    panic!("this capacity test requires the ScriptOS Native target");
}
