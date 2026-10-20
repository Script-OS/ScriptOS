//! Ordinary Native SYSTEM process that reports its own Ready state, then remains alive.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(target_os = "scriptos")]
mod native {
    core::arch::global_asm!(include_str!(env!("SCRIPTOS_READY_NOTES_S")));

    use core::cell::UnsafeCell;
    use runtime_native::{
        namespace::{ControlClient, ControlOutcome, ControlProgress, ControlRequest, ResponsePage},
        StartupContext,
    };
    use shared::{
        kernel_abi::{HandleType, RawHandle},
        namespace::NamespaceStatus,
        startup_abi::StartupEnvironment,
        system_boot::BOOT_INITIAL_HANDLE_GENERATION,
    };

    const PROCESS_SELF_SLOT: u32 = 0;
    const NAMESPACE_SLOT: u32 = 1;
    const ENTRY_CONTRACT_ID: [u8; 16] = [0x79; 16];

    struct Local<T>(UnsafeCell<T>);
    // The reporter has one thread. ControlClient exclusively borrows this page for its lifetime.
    unsafe impl<T> Sync for Local<T> {}

    static RESPONSE: Local<ResponsePage> = Local(UnsafeCell::new(ResponsePage::new()));

    runtime_native::scriptos_native_entry!(ready_reporter_main);

    fn ready_reporter_main(context: StartupContext<'static>) -> ! {
        let data = context.data();
        let header = data.header();
        if header.entry_contract.bytes() != ENTRY_CONTRACT_ID
            || header.argv_count != 0
            || header.environment != StartupEnvironment::NoEnvironment
            || data.require_absent_provisioning().is_err()
        {
            runtime_native::entry_contract_failure();
        }

        let process = handle(PROCESS_SELF_SLOT, HandleType::Process);
        let namespace = handle(NAMESPACE_SLOT, HandleType::Namespace);
        // SAFETY: the initial EntryContract grants exactly one ProcessSelf and one Namespace
        // slot, and this single-threaded process uses its stable response page for one client.
        let page = unsafe { &mut *RESPONSE.0.get() };
        let mut client =
            ControlClient::new(process, namespace, ControlRequest::ReportNodeReady, page)
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        loop {
            match client
                .step()
                .unwrap_or_else(|_| runtime_native::entry_contract_failure())
            {
                ControlProgress::Advanced => {}
                ControlProgress::Complete(ControlOutcome::ReportNodeReady {
                    status: NamespaceStatus::Ok,
                    child_epoch: Some(epoch),
                    sequence: Some(sequence),
                }) if epoch != 0 && sequence != 0 => break,
                ControlProgress::Complete(_) => runtime_native::entry_contract_failure(),
            }
        }

        loop {
            // SAFETY: Yield has no user-memory range or mapping effect.
            unsafe { runtime_native::trap::invoke(runtime_native::trap::TrapCall::yield_now()) }
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        }
    }

    fn handle(slot: u32, kind: HandleType) -> RawHandle {
        RawHandle::new(slot, BOOT_INITIAL_HANDLE_GENERATION, kind)
            .unwrap_or_else(|| runtime_native::entry_contract_failure())
    }
}

#[cfg(not(target_os = "scriptos"))]
fn main() {
    panic!("scriptos-native-ready-reporter requires the ScriptOS Native target");
}
