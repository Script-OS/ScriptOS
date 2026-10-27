//! Ordinary Native service loader entry. It verifies the assembler-selected configuration
//! payload and the owner-provided workspace budget before admitting and advancing the graph.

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
    use scriptos_system_services::service_loader::{
        read_configuration_payload, LoaderRun, NodeState, Observation,
    };
    use shared::{
        kernel_abi::{HandleType, RawHandle},
        namespace::{NamespaceStatus, NodeObservation, LOADER_CONFIGURATION_PATH},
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
        let mut run = LoaderRun::new(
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

        let _ = started_epoch;
        let mut next_operation = 1u64;
        loop {
            if let Some(node) = run.next_launch() {
                let local_operation = take_operation(&mut next_operation);
                run.begin_launch(node.id, local_operation)
                    .unwrap_or_else(|_| runtime_native::entry_contract_failure());
                let started = match run_control(process, namespace, ControlRequest::LaunchNode(node.id)) {
                    ControlOutcome::LaunchNode {
                        status: NamespaceStatus::Ok,
                        operation: Some(_), started_epoch: Some(epoch),
                    } => Some(epoch),
                    ControlOutcome::LaunchNode { status: NamespaceStatus::Unavailable, .. } => None,
                    _ => runtime_native::entry_contract_failure(),
                };
                run.complete_launch(node.id, local_operation, started)
                    .unwrap_or_else(|_| runtime_native::entry_contract_failure());
                continue;
            }

            for index in 0..run.node_count() {
                let (node, state) = run.node_at(index)
                    .unwrap_or_else(|| runtime_native::entry_contract_failure());
                let (epoch, previous) = match state {
                    NodeState::Started { epoch, sequence }
                    | NodeState::Ready { epoch, sequence }
                    | NodeState::StopRequired { epoch, sequence }
                    | NodeState::StopPending { epoch, sequence, .. } => (epoch, sequence),
                    _ => continue,
                };
                match run_control(process, namespace, ControlRequest::ObserveNode(node.id, epoch)) {
                    ControlOutcome::ObserveNode { status: NamespaceStatus::Unavailable, .. } => {}
                    ControlOutcome::ObserveNode {
                        status: NamespaceStatus::Ok,
                        observation: Some(_), sequence: Some(sequence),
                    } if sequence <= previous => {}
                    ControlOutcome::ObserveNode {
                        status: NamespaceStatus::Ok,
                        observation: Some(kind), sequence: Some(sequence),
                    } => match kind {
                        NodeObservation::Ready if !matches!(state, NodeState::StopPending { .. }) =>
                            run.observe(node.id, epoch, sequence, Observation::Ready)
                                .unwrap_or_else(|_| runtime_native::entry_contract_failure()),
                        NodeObservation::Ready => {}
                        NodeObservation::Failed => run.complete_from_pm(
                            node.id, epoch, sequence, Observation::Failed,
                        ).unwrap_or_else(|_| runtime_native::entry_contract_failure()),
                        NodeObservation::Exited => run.complete_from_pm(
                            node.id, epoch, sequence, Observation::Exited,
                        ).unwrap_or_else(|_| runtime_native::entry_contract_failure()),
                    },
                    _ => runtime_native::entry_contract_failure(),
                }
            }

            if let Some((node_id, epoch)) = run.next_stop() {
                if matches!(run.node_state(node_id), Some(NodeState::StopPending { retry: true, .. })) {
                    run.begin_stop_retry(node_id, epoch)
                        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
                } else {
                    let local_operation = take_operation(&mut next_operation);
                    run.begin_stop(node_id, epoch, local_operation)
                        .unwrap_or_else(|_| runtime_native::entry_contract_failure());
                }
                match run_control(process, namespace, ControlRequest::StopNode(node_id, epoch)) {
                    ControlOutcome::StopNode {
                        status: NamespaceStatus::Ok,
                        d90_exit: Some(_), child_epoch: Some(got),
                    } if got == epoch => {}
                    // A known PM refusal may be a zero-effect expired attempt. The next pass
                    // observes Completion first, then retries this exact child if still live.
                    ControlOutcome::StopNode { status: NamespaceStatus::Unavailable, .. } =>
                        run.reject_stop(node_id, epoch)
                            .unwrap_or_else(|_| runtime_native::entry_contract_failure()),
                    _ => runtime_native::entry_contract_failure(),
                }
                continue;
            }

            // The next observation may arrive after this pass. Yield without issuing another
            // launch or stop while its original effect is still unknown.
            unsafe { runtime_native::trap::invoke(runtime_native::trap::TrapCall::yield_now()) }
                .unwrap_or_else(|_| runtime_native::entry_contract_failure());
        }
    }

    fn take_operation(next: &mut u64) -> u64 {
        let current = *next;
        *next = current.checked_add(1)
            .unwrap_or_else(|| runtime_native::entry_contract_failure());
        current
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
