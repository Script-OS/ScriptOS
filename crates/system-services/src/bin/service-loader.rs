//! Ordinary Native service loader entry. It verifies the assembler-selected configuration
//! payload before doing any admission work. Machine/workspace admission is intentionally blocked
//! until an authentic budget and workspace binding are available to this process.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(target_os = "scriptos")]
mod native {
    core::arch::global_asm!(include_str!(env!("SCRIPTOS_LOADER_NOTES_S")));

    use core::cell::UnsafeCell;
    use runtime_native::{
        namespace::{ControlClient, ControlOutcome, ControlProgress, ControlRequest, Progress, ReadClient, ResponsePage},
        StartupContext,
    };
    use scriptos_system_services::service_loader::{read_configuration_payload, LoaderRun};
    use shared::{
        kernel_abi::{HandleType, RawHandle},
        namespace::{NamespaceStatus, LOADER_CONFIGURATION_PATH},
        service_blueprint::WorkspaceKind,
        startup_abi::{LoaderStartBinding, StartupEnvironment},
        system_boot::BOOT_INITIAL_HANDLE_GENERATION,
    };

    const PROCESS_SELF_SLOT: u32 = 0;
    const NAMESPACE_SLOT: u32 = 1;
    const ENTRY_CONTRACT_ID: [u8; 16] = [0x78; 16];

    struct Scratch<T>(UnsafeCell<T>);
    // The ordinary loader has one Native thread. The payload and response page are accessed only
    // by that thread, and each ReadClient finishes before the page is borrowed again.
    unsafe impl<T> Sync for Scratch<T> {}

    static PAYLOAD: Scratch<[u8; shared::service_blueprint::MAX_BYTES]> =
        Scratch(UnsafeCell::new([0; shared::service_blueprint::MAX_BYTES]));
    static RESPONSE: Scratch<ResponsePage> = Scratch(UnsafeCell::new(ResponsePage::new()));

    runtime_native::scriptos_native_entry!(service_loader_main);

    fn service_loader_main(context: StartupContext<'static>) -> ! {
        let data = context.data();
        let header = data.header();
        if header.entry_contract.bytes() != ENTRY_CONTRACT_ID
            || header.argv_count == 0
            || header.environment != StartupEnvironment::NoEnvironment
            || data.require_absent_provisioning().is_err()
        {
            runtime_native::entry_contract_failure();
        }

        let binding = data
            .argument((header.argv_count - 1) as usize)
            .ok()
            .and_then(LoaderStartBinding::parse)
            .unwrap_or_else(|| runtime_native::entry_contract_failure());
        let process = handle(PROCESS_SELF_SLOT, HandleType::Process);
        let namespace = handle(NAMESPACE_SLOT, HandleType::Namespace);
        // SAFETY: the two initial grants are the service-loader EntryContract slots. The payload
        // buffer is a fixed, linker-owned region sized to the service graph's published maximum.
        let payload = unsafe { &mut *PAYLOAD.0.get() };
        let verified = read_configuration_payload(binding, payload, |offset, destination| {
            read_range(process, namespace, offset, destination)
        })
        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        // The exact Namespace view is available only after the assembler independently checked
        // every target against its retained Assembly and the selected configuration. This local
        // admission checks the graph's workspace and parent ceiling; launch authority stays in
        // the assembler and is checked again for each future node request.
        let _run = LoaderRun::new(
            verified,
            WorkspaceKind::System,
            binding.parent_limits,
            |_| Ok(()),
        )
            .unwrap_or_else(|_| runtime_native::entry_contract_failure());

        let started_epoch = match run_control(process, namespace, ControlRequest::Handoff) {
            ControlOutcome::Handoff { status: NamespaceStatus::Ok, started_epoch: Some(epoch) } => epoch,
            _ => runtime_native::entry_contract_failure(),
        };

        // The original assembler now supplies machine workspace, generation, launch operation
        // and parent limits in this binding. It independently admitted this exact payload before
        // Selection. The original PM Started epoch is now reported through the exact Namespace
        // view. Scoped launch/status/stop and owner observation still need the live consumer.
        let _ = started_epoch;
        let _ = runtime_native::namespace::close(namespace);
        runtime_native::entry_contract_failure()
    }

    fn run_control(
        process: RawHandle,
        namespace: RawHandle,
        request: ControlRequest,
    ) -> ControlOutcome {
        let page = unsafe { &mut *RESPONSE.0.get() };
        let mut client = ControlClient::new(process, namespace, request, page)
            .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        loop {
            match client.step().unwrap_or_else(|_| runtime_native::entry_contract_failure()) {
                ControlProgress::Advanced => {}
                ControlProgress::Complete(outcome) => return outcome,
            }
        }
    }

    fn handle(slot: u32, kind: HandleType) -> RawHandle {
        RawHandle::new(slot, BOOT_INITIAL_HANDLE_GENERATION, kind)
            .unwrap_or_else(|| runtime_native::entry_contract_failure())
    }

    fn read_range(
        process: RawHandle,
        namespace: RawHandle,
        offset: u64,
        destination: &mut [u8],
    ) -> Result<(usize, bool), ()> {
        let page = unsafe { &mut *RESPONSE.0.get() };
        let mut client = ReadClient::new_range(
            process,
            namespace,
            LOADER_CONFIGURATION_PATH,
            offset,
            destination.len() as u64,
            page,
        )
        .map_err(|_| ())?;
        loop {
            match client.step().map_err(|_| ())? {
                Progress::Advanced => {}
                Progress::Complete(outcome) => {
                    if outcome.status != NamespaceStatus::Ok {
                        return Err(());
                    }
                    let bytes = client.bytes();
                    if bytes.len() > destination.len() {
                        return Err(());
                    }
                    destination[..bytes.len()].copy_from_slice(bytes);
                    return Ok((bytes.len(), outcome.eof));
                }
            }
        }
    }
}

#[cfg(not(target_os = "scriptos"))]
fn main() {
    panic!("scriptos-service-loader requires the ScriptOS Native target");
}
