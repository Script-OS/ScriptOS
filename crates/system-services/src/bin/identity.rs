//! Ordinary Identity recovery provider, published by the original checked assembly and PM Start.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(target_os = "scriptos")]
core::arch::global_asm!(include_str!(env!("SCRIPTOS_IDENTITY_NOTES_S")));

#[cfg(target_os = "scriptos")]
mod native {
    use runtime_native::{
        trap::{
            invoke, BootMonotonicInstant, IpcWaitResult,
            KernelCallError, TrapCall,
        },
        StartupContext, SyncCell,
    };
    use scriptos_system_services::{
        identity_raw,
        identity_recovery::{CallerPolicy, RecoveredHistory},
        identity_runtime, kernel_call_failure_status,
    };
    use shared::{kernel_abi::{KernelStatus, RawHandle, HandleType}, startup_abi::StartupEnvironment, system_boot::*};

    // The service has one thread. Entry alone borrows history; the raw page is accessed only
    // through the MM/Invocation custody path, never through a shared Rust reference to its bytes.
    static HISTORY: SyncCell<RecoveredHistory> = SyncCell::new(RecoveredHistory::new());
    extern "C" {
        static __scriptos_identity_read_buffer_start: u8;
    }

    #[derive(Clone, Copy)]
    #[repr(u32)]
    enum Stage {
        Entry = 1,
        Clock = 2,
        Context = 3,
        Memory = 4,
        Recovery = 5,
        Ready = 6,
        Receive = 7,
    }

    runtime_native::scriptos_native_entry!(identity_main);

    fn identity_main(context: StartupContext<'static>) -> ! {
        let data = context.data();
        let header = data.header();
        if header.entry_contract != IDENTITY_ENTRY_CONTRACT_ID
            || header.argv_count != 0
            || header.environment != StartupEnvironment::NoEnvironment
        {
            fail(Stage::Entry, KernelStatus::AbiRevisionMismatch, false);
        }
        let handles = initial_handles();
        let bindings = data.service_provisioning().ok()
            .and_then(shared::service_bindings::ServiceBindings::parse)
            .unwrap_or_else(|| fail(Stage::Context, KernelStatus::InvalidDescriptor, false));
        let policy = CallerPolicy::new(bindings, 3)
            .unwrap_or_else(|_| fail(Stage::Context, KernelStatus::OperationDenied, false));
        let mut credential_edges = bindings.clients().flatten().filter(|row| row.provider_slot == 3 && row.client_slot==5);
        let credential = credential_edges.next().map(|row| row.client)
            .unwrap_or_else(|| fail(Stage::Context, KernelStatus::OperationDenied, false));
        if credential_edges.next().is_some() {
            fail(Stage::Context, KernelStatus::OperationDenied, false);
        }
        let mut seat_edges=bindings.clients().flatten().filter(|row| row.provider_slot==3
            && row.client_slot==shared::identity_admission::SEAT_CLIENT_SLOT);
        let seat=seat_edges.next().map(|row|row.client);
        if seat_edges.next().is_some() {fail(Stage::Context,KernelStatus::OperationDenied,false);}
        let mut admission=scriptos_system_services::identity_admission::AdmissionState::new();
        let rights = shared::identity_membership::Rights {
            admission: shared::identity_membership::admission::ENTER,
            membership: shared::identity_membership::membership::INSPECT
                | shared::identity_membership::membership::MANAGE,
            workspace: shared::identity_membership::workspace::MANAGE,
        };
        let owner = raw_page_ptr();
        let buffer = identity_runtime::acquire_raw_window(handles, owner as u64)
            .unwrap_or_else(|error| fail(Stage::Memory, kernel_call_failure_status(error), false));
        // SAFETY: StartCommit established this exact Entry/initial-table contract; the live
        // Namespace and provider slots were bound by the checked source. MM returned precisely the
        // linker-owned raw page, one Ordinary RW WriteTransferred page. The signed raw
        // Endpoint policy returns it on every terminal; the sole thread owns both storage
        // regions without any page alias.
        let history = HISTORY.get();
        if let Err(error) = unsafe { identity_raw::recover(history, handles, buffer, owner) } {
            let (status, _) = identity_raw::recovery_failure(Stage::Recovery as u32, error);
            let _ = unsafe { invoke(TrapCall::process_exit_declare(status as u32, Stage::Recovery as u32)) };
            runtime_native::entry_contract_failure()
        }
        // SAFETY: recovery completed and returned the exclusive Ordinary raw page; no Raw
        // transfer remains live while the Ready descriptor is staged into this page.
        identity_runtime::report_ready(handles, unsafe {
            &mut *(owner as *mut [u8; 4096])
        })
            .unwrap_or_else(|error| fail(Stage::Ready, kernel_call_failure_status(error), false));
        let mut sequence = 0;
        loop {
            let end = now()
                .and_then(|instant| {
                    instant
                        .checked_add_ticks(IDENTITY_RECEIVE_WINDOW_TICKS)
                        .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
                })
                .unwrap_or_else(|error| {
                    fail(Stage::Clock, kernel_call_failure_status(error), true)
                });
            let wait = TrapCall::wait_endpoint_request(
                handles[3],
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
            // SAFETY: this sole Entry retains the original recovered History and MM Raw owner;
            // the immutable checked edge and fixed first-owner rights are deployment policy.
            unsafe { identity_runtime::receive_and_serve(handles, policy, credential, rights,
                history, buffer, owner,&mut admission,seat) }.unwrap_or_else(|error| {
                fail(Stage::Receive, kernel_call_failure_status(error), true)
            });
        }
    }

    fn raw_page_ptr() -> *mut u8 {
        let address: u64;
        // SAFETY: `lla` materializes the PC-relative address of the linker-defined raw page
        // without introducing a writable GOT or a relative data relocation.
        unsafe {
            core::arch::asm!(
                "lla {address}, {symbol}",
                address = out(reg) address,
                symbol = sym __scriptos_identity_read_buffer_start,
                options(nostack, nomem)
            );
        }
        address as *mut u8
    }

    fn now() -> Result<BootMonotonicInstant, KernelCallError> {
        let call = TrapCall::clock_now(initial_handles()[2])
            .map_err(KernelCallError::Kernel)?;
        unsafe { invoke(call) }.and_then(BootMonotonicInstant::from_call_success)
    }

    fn initial_handles() -> [RawHandle; 6] {
        let kinds = [HandleType::Process, HandleType::Namespace, HandleType::Clock,
            HandleType::Endpoint, HandleType::Endpoint, HandleType::Endpoint];
        core::array::from_fn(|slot| RawHandle::new(slot as u32, 1, kinds[slot]).unwrap())
    }

    fn fail(stage: Stage, status: KernelStatus, _ready: bool) -> ! {
        let _ = unsafe { invoke(TrapCall::process_exit_declare(status as u32, stage as u32)) };
        runtime_native::entry_contract_failure()
    }
}

#[cfg(not(target_os = "scriptos"))]
fn main() {
    panic!("scriptos-identity requires the ScriptOS Native target");
}
