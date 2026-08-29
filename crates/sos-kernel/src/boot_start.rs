//! Post-materializer BootServiceSet StartCommit composite.
//!
//! This module owns no persistent authority. It joins the exact root admission plan from the
//! BootGeneration ledger with lifecycle, Endpoint publication permits and root-bound machine
//! facets under the caller's one kernel mutation gate. The target BootStaged table is the only
//! producer-set index after SYSTEM MM retires the materializer journal.

use security::Deadline;
use shared::{
    boot_bundle::MAX_BOOT_ROOTS,
    boot_root::MAX_INITIAL_HANDLE_ENTRIES,
    kernel_abi::{HandleType, KernelStatus},
};

use crate::{
    boot_generation_ledger::{
        BootGenerationHealth, BootGenerationLedger, BootGenerationLedgerError,
        BootGenerationWaitCommit, DeviceGatewayOperationAuthority, PreparedBootRootAbandon,
        PreparedBootRootStart,
    },
    boot_machine_facets::{BootMachineFacetAuthority, PreparedBootMachineFacetActivation},
    boot_memory_handoff::{
        BootMemoryHandoffAuthority, BootObjectRouter, PreparedBootMemoryHandoffAbort,
    },
    capability::{HandleTable, ObjectAccess, ObjectRef, MAX_HANDLES_PER_PROCESS},
    device::DeviceAuthority,
    device_gateway::{activate_boot_reserved_device, DeviceGatewaySession, DeviceGatewayTransport},
    endpoint::{
        BootPublicationPermitRecord, EndpointAuthority, PreparedBootEndpointPublication,
        PublicationPermitArena,
    },
    lifecycle::{
        BootStartPublicationEffects, ExitOperationId, PreparedBootRootHandleAbort,
        PreparedBootRootTerminalCleanup, PreparedBootStartFailure, ProcessHandleTableAccess,
        ProcessPublicationAccess, StartCommitAuthority, StartFact, TerminationActor,
        TerminationCause, TerminationFact,
    },
    memory_control::{MemoryControlAuthority, PreparedMemoryControlAbort},
    wait::{WaitCore, WakeBatch},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootRootStartError {
    LedgerRejected(BootGenerationLedgerError),
    AuthorityRejected(KernelStatus),
    /// The exact boot Device operation/resolution remains owned by reconciliation. This is not a
    /// terminal root failure: the same StartPermit must be retried after HiveBase recovers.
    DeviceReconciliationRequired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootPmTerminationError {
    LedgerRejected(BootGenerationLedgerError),
    AuthorityRejected(KernelStatus),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootRootExitError {
    LedgerRejected(BootGenerationLedgerError),
    AuthorityRejected(KernelStatus),
}

/// Observe an already committed SYSTEM MM Ready after the original syscall result was lost.
///
/// This is deliberately outside `BootRootMaterializer`: a successful first commit retires that
/// owner. The current MM table supplies only selectors for the unique root-pinned handoff and
/// MemoryControl objects; the two authorities and the generation ledger independently recover
/// and compare the complete committed facts. No grant deadline is re-evaluated because it
/// authorized the original Armed -> Committed transition, not observation of its history.
pub(crate) fn observe_committed_boot_mm_ready<const HANDLES: usize>(
    ledger: &BootGenerationLedger,
    handoff: &BootMemoryHandoffAuthority,
    memory_control: &MemoryControlAuthority,
    current_start: StartFact,
    table: &HandleTable<HANDLES>,
    ready_contract_digest: [u8; 32],
) -> Result<BootGenerationHealth, KernelStatus> {
    if ready_contract_digest == [0; 32] {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if handoff.phase() != crate::boot_memory_handoff::BootMemoryHandoffPhase::Committed {
        return Err(KernelStatus::WrongState);
    }

    let mut attachments = [None; HANDLES];
    let attachment_count = table.snapshot_attachments(&mut attachments);
    debug_assert!(attachment_count <= attachments.len());
    let mut handoff_object = None;
    let mut memory_control_object = None;
    for object in attachments[..attachment_count].iter().flatten().copied() {
        let selected = match object.kind {
            HandleType::BootMemoryHandoff => &mut handoff_object,
            HandleType::MemoryControl => &mut memory_control_object,
            _ => continue,
        };
        match *selected {
            Some(found) if found != object => return Err(KernelStatus::OperationDenied),
            Some(_) => {}
            None => *selected = Some(object),
        }
    }

    let committed = handoff.committed_fact(handoff_object.ok_or(KernelStatus::OperationDenied)?)?;
    if committed.start() != current_start
        || committed.ready_contract_digest() != ready_contract_digest
    {
        return Err(KernelStatus::StalePermit);
    }
    let active_control = memory_control.active_fact(
        memory_control_object.ok_or(KernelStatus::OperationDenied)?,
        current_start,
    )?;
    ledger
        .observe_mm_handoff_ready(committed, active_control)
        .map_err(|error| match error {
            BootGenerationLedgerError::WrongPhase => KernelStatus::WrongState,
            _ => KernelStatus::StalePermit,
        })
}

struct PreparedPmChildCleanup<const PUBLICATION_PERMITS: usize> {
    table_abort: PreparedBootRootHandleAbort,
    start_failure: PreparedBootStartFailure,
    publication_records: [Option<BootPublicationPermitRecord>; PUBLICATION_PERMITS],
    publication_record_count: usize,
    handoff_abort: Option<PreparedBootMemoryHandoffAbort>,
    memory_control_abort: Option<PreparedMemoryControlAbort>,
}

/// A boot-origin Device that is already live while its driver Process is not yet published owns
/// an externally visible physical lease. Generic table teardown cannot distinguish that crash
/// window from a completed StartCommit, so only exact activation reconciliation may advance it.
fn reject_pending_boot_device_publication<const DEVICES: usize, const DEVICE_ATTACHMENTS: usize>(
    initial_objects: &[Option<ObjectRef>],
    devices: &DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
) -> Result<(), KernelStatus> {
    for object in initial_objects.iter().flatten().copied() {
        if object.kind == shared::kernel_abi::HandleType::Device
            && devices.boot_publication_pending(object)?
        {
            return Err(KernelStatus::ProviderDead);
        }
    }
    Ok(())
}

/// Explicit PM abandonment of one still-unstarted post-MM root. This is the typed implementation
/// behind BootServiceSet `Close(StartPermit)`: it never falls back to ordinary source-table
/// staging and it does not accept caller-supplied generation, role, root index or producer list.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn abandon_post_mm_root<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    const ENDPOINTS: usize,
    const QUEUE: usize,
    const WAIT_THREADS: usize,
    const WAIT_SOURCES: usize,
    const WAIT_REGISTRATIONS: usize,
    const PUBLICATION_PERMITS: usize,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
>(
    ledger: &mut BootGenerationLedger,
    lifecycle: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    endpoints: &mut EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    publication_permits: &mut PublicationPermitArena<PUBLICATION_PERMITS>,
    handoff: &mut BootMemoryHandoffAuthority,
    machine_facets: &mut BootMachineFacetAuthority,
    devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    coordinator: ObjectRef,
    permit: ObjectRef,
) -> Result<BootGenerationWaitCommit<TerminationFact, WAIT_THREADS>, BootRootStartError> {
    let ledger_plan = ledger
        .preflight_permit_abandon_with_wait(coordinator, permit, endpoints.wait_core_mut())
        .map_err(BootRootStartError::LedgerRejected)?;
    let root = ledger_plan.root_start();
    let table_abort = lifecycle
        .prepare_boot_root_handle_abort_from_ledger(root)
        .map_err(BootRootStartError::AuthorityRejected)?;
    reject_pending_boot_device_publication(table_abort.initial_objects(), devices)
        .map_err(|_| BootRootStartError::DeviceReconciliationRequired)?;
    let start_failure = lifecycle
        .prepare_boot_start_failure_from_ledger(root, Some(coordinator))
        .map_err(BootRootStartError::AuthorityRejected)?;
    let (publication_records, publication_record_count) = publication_permits
        .prepared_boot_provider_records(root.process(), root.context())
        .map_err(BootRootStartError::AuthorityRejected)?;

    let mut table_provider_endpoints = [None; MAX_INITIAL_HANDLE_ENTRIES];
    let mut table_provider_endpoint_count = 0usize;
    let mut table_machine_facets = [None; MAX_INITIAL_HANDLE_ENTRIES];
    let mut table_machine_facet_count = 0usize;
    let mut boot_device = None;
    for object in table_abort.initial_objects().iter().flatten().copied() {
        match object.kind {
            shared::kernel_abi::HandleType::Endpoint => {
                if endpoints
                    .is_boot_provider(object, root.process())
                    .map_err(BootRootStartError::AuthorityRejected)?
                {
                    table_provider_endpoints[table_provider_endpoint_count] = Some(object);
                    table_provider_endpoint_count += 1;
                }
            }
            shared::kernel_abi::HandleType::HiveBaseGateway
            | shared::kernel_abi::HandleType::Clock => {
                table_machine_facets[table_machine_facet_count] = Some(object);
                table_machine_facet_count += 1;
            }
            shared::kernel_abi::HandleType::BootMemoryHandoff => {
                return Err(BootRootStartError::AuthorityRejected(
                    KernelStatus::OperationDenied,
                ));
            }
            shared::kernel_abi::HandleType::Device => {
                if boot_device.replace(object).is_some() {
                    return Err(BootRootStartError::AuthorityRejected(
                        KernelStatus::OperationDenied,
                    ));
                }
            }
            _ => {}
        }
    }
    let publication_set_matches = publication_record_count == table_provider_endpoint_count
        && publication_records[..publication_record_count]
            .iter()
            .flatten()
            .all(|record| {
                table_provider_endpoints[..table_provider_endpoint_count]
                    .contains(&Some(record.endpoint))
            });
    let (machine_objects, machine_object_count) = machine_facets
        .prepared_root_objects(
            root.generation(),
            root.role(),
            root.process(),
            root.lifecycle_epoch(),
        )
        .map_err(BootRootStartError::AuthorityRejected)?;
    let machine_set_matches = machine_object_count == table_machine_facet_count
        && machine_objects[..machine_object_count]
            .iter()
            .flatten()
            .all(|object| {
                table_machine_facets[..table_machine_facet_count].contains(&Some(*object))
            });
    if !publication_set_matches || !machine_set_matches {
        return Err(BootRootStartError::AuthorityRejected(
            KernelStatus::OperationDenied,
        ));
    }

    commit_abandonment(
        ledger,
        ledger_plan,
        lifecycle,
        endpoints,
        publication_permits,
        handoff,
        machine_facets,
        devices,
        table_abort,
        start_failure,
        &publication_records[..publication_record_count],
    )
}

/// Generation-aware D90 for the exact BootServiceSet PM. This is one outer transaction: every
/// still-Prepared child table/provider set, the PM permit closure, WaitCore freeze and ledger
/// transition are preflighted before the first mutation. A generation that is already Unhealthy
/// keeps its original first cause while still recording the PM's exact termination fact.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn terminate_boot_pm<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    const ENDPOINTS: usize,
    const QUEUE: usize,
    const WAIT_THREADS: usize,
    const WAIT_SOURCES: usize,
    const WAIT_REGISTRATIONS: usize,
    const PUBLICATION_PERMITS: usize,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
>(
    ledger: &mut BootGenerationLedger,
    lifecycle: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    endpoints: &mut EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    publication_permits: &mut PublicationPermitArena<PUBLICATION_PERMITS>,
    handoff: &mut BootMemoryHandoffAuthority,
    memory_control: &mut MemoryControlAuthority,
    machine_facets: &mut BootMachineFacetAuthority,
    devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    pm_process: ObjectRef,
    exit: ExitOperationId,
    cause: TerminationCause,
    actor: TerminationActor,
    status: u64,
) -> Result<BootGenerationWaitCommit<TerminationFact, WAIT_THREADS>, BootPmTerminationError> {
    terminate_boot_pm_inner(
        ledger,
        lifecycle,
        endpoints,
        publication_permits,
        handoff,
        memory_control,
        machine_facets,
        devices,
        pm_process,
        exit,
        cause,
        actor,
        status,
        None,
    )
}

/// PM initialization failure uses the same complete child sweep as PM loss, but fixes the D90
/// fact to ProcessSelf/InitializationFailed and records RootReadyFailed rather than PmLost.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn terminate_boot_pm_ready_failed_from_materializer<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    const ENDPOINTS: usize,
    const QUEUE: usize,
    const WAIT_THREADS: usize,
    const WAIT_SOURCES: usize,
    const WAIT_REGISTRATIONS: usize,
    const PUBLICATION_PERMITS: usize,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
>(
    ledger: &mut BootGenerationLedger,
    lifecycle: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    endpoints: &mut EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    publication_permits: &mut PublicationPermitArena<PUBLICATION_PERMITS>,
    handoff: &mut BootMemoryHandoffAuthority,
    memory_control: &mut MemoryControlAuthority,
    machine_facets: &mut BootMachineFacetAuthority,
    devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    pm_process: ObjectRef,
    exit: ExitOperationId,
    status: u32,
    failure_digest: [u8; 32],
) -> Result<BootGenerationWaitCommit<TerminationFact, WAIT_THREADS>, BootPmTerminationError> {
    terminate_boot_pm_inner(
        ledger,
        lifecycle,
        endpoints,
        publication_permits,
        handoff,
        memory_control,
        machine_facets,
        devices,
        pm_process,
        exit,
        TerminationCause::InitializationFailed,
        TerminationActor::ProcessSelf,
        u64::from(status),
        Some(failure_digest),
    )
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn terminate_boot_pm_inner<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    const ENDPOINTS: usize,
    const QUEUE: usize,
    const WAIT_THREADS: usize,
    const WAIT_SOURCES: usize,
    const WAIT_REGISTRATIONS: usize,
    const PUBLICATION_PERMITS: usize,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
>(
    ledger: &mut BootGenerationLedger,
    lifecycle: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    endpoints: &mut EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    publication_permits: &mut PublicationPermitArena<PUBLICATION_PERMITS>,
    handoff: &mut BootMemoryHandoffAuthority,
    memory_control: &mut MemoryControlAuthority,
    machine_facets: &mut BootMachineFacetAuthority,
    devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    pm_process: ObjectRef,
    exit: ExitOperationId,
    cause: TerminationCause,
    actor: TerminationActor,
    status: u64,
    ready_failure_digest: Option<[u8; 32]>,
) -> Result<BootGenerationWaitCommit<TerminationFact, WAIT_THREADS>, BootPmTerminationError> {
    let valid_kind = match ready_failure_digest {
        None => !matches!(
            cause,
            TerminationCause::StartFailed | TerminationCause::InitializationFailed
        ),
        Some(digest) => {
            cause == TerminationCause::InitializationFailed
                && actor == TerminationActor::ProcessSelf
                && digest != [0; 32]
        }
    };
    if !valid_kind {
        return Err(BootPmTerminationError::AuthorityRejected(
            KernelStatus::InvalidDescriptor,
        ));
    }
    if let Some(recorded) = ledger
        .root_termination_fact(pm_process)
        .map_err(BootPmTerminationError::LedgerRejected)?
    {
        if recorded.exit != exit
            || recorded.cause != cause
            || recorded.actor != actor
            || recorded.status != status
        {
            return Err(BootPmTerminationError::AuthorityRejected(
                KernelStatus::AlreadyCompleted,
            ));
        }
        if let Some(failure_digest) = ready_failure_digest {
            ledger
                .observe_root_ready_failure(pm_process, failure_digest)
                .map_err(BootPmTerminationError::LedgerRejected)?;
        }
        let lifecycle_fact = lifecycle
            .termination_fact(pm_process)
            .map_err(BootPmTerminationError::AuthorityRejected)?;
        if lifecycle_fact != recorded {
            return Err(BootPmTerminationError::AuthorityRejected(
                KernelStatus::StalePermit,
            ));
        }
        return Ok(BootGenerationWaitCommit::new(recorded, WakeBatch::new()));
    }
    let ledger_plan = match ready_failure_digest {
        None => ledger
            .preflight_pm_loss_with_wait(pm_process, endpoints.wait_core_mut())
            .map_err(BootPmTerminationError::LedgerRejected)?,
        Some(failure_digest) => {
            let caller = lifecycle
                .preflight_boot_root_ready(pm_process)
                .map_err(BootPmTerminationError::AuthorityRejected)?;
            ledger
                .preflight_pm_ready_failure_with_wait(
                    caller,
                    failure_digest,
                    endpoints.wait_core_mut(),
                )
                .map_err(BootPmTerminationError::LedgerRejected)?
        }
    };
    let pm_root = ledger_plan.pm_root();
    let mut child_cleanups: [Option<PreparedPmChildCleanup<PUBLICATION_PERMITS>>; MAX_BOOT_ROOTS] =
        [const { None }; MAX_BOOT_ROOTS];
    let mut prepared_child_permits = [None; MAX_BOOT_ROOTS];

    for (root_index, root) in ledger_plan.unstarted_roots().iter().copied().enumerate() {
        let Some(root) = root else { continue };
        let prepared = lifecycle
            .prepare_boot_root_terminal_cleanup_from_ledger(root, pm_process)
            .map_err(BootPmTerminationError::AuthorityRejected)?;
        let PreparedBootRootTerminalCleanup::Pending {
            table: table_abort,
            failure: start_failure,
        } = prepared
        else {
            continue;
        };
        reject_pending_boot_device_publication(table_abort.initial_objects(), devices)
            .map_err(BootPmTerminationError::AuthorityRejected)?;
        let (publication_records, publication_record_count) = publication_permits
            .prepared_boot_provider_records(root.process(), root.context())
            .map_err(BootPmTerminationError::AuthorityRejected)?;

        let mut table_provider_endpoints = [None; MAX_INITIAL_HANDLE_ENTRIES];
        let mut table_provider_endpoint_count = 0usize;
        let mut table_machine_facets = [None; MAX_INITIAL_HANDLE_ENTRIES];
        let mut table_machine_facet_count = 0usize;
        let mut handoff_abort = None;
        let mut memory_control_abort = None;
        for object in table_abort.initial_objects().iter().flatten().copied() {
            match object.kind {
                shared::kernel_abi::HandleType::Endpoint => {
                    if endpoints
                        .is_boot_provider(object, root.process())
                        .map_err(BootPmTerminationError::AuthorityRejected)?
                    {
                        table_provider_endpoints[table_provider_endpoint_count] = Some(object);
                        table_provider_endpoint_count += 1;
                    }
                }
                shared::kernel_abi::HandleType::HiveBaseGateway
                | shared::kernel_abi::HandleType::Clock => {
                    table_machine_facets[table_machine_facet_count] = Some(object);
                    table_machine_facet_count += 1;
                }
                shared::kernel_abi::HandleType::BootMemoryHandoff => {
                    if handoff_abort.is_some() {
                        return Err(BootPmTerminationError::AuthorityRejected(
                            KernelStatus::InvalidDescriptor,
                        ));
                    }
                    handoff_abort = Some(
                        handoff
                            .preflight_prepared_abort(
                                object,
                                root.generation(),
                                root.role(),
                                root.process(),
                                root.lifecycle_epoch(),
                                root.initial_handle_table(),
                            )
                            .map_err(BootPmTerminationError::AuthorityRejected)?,
                    );
                }
                shared::kernel_abi::HandleType::MemoryControl => {
                    if memory_control_abort.is_some() {
                        return Err(BootPmTerminationError::AuthorityRejected(
                            KernelStatus::InvalidDescriptor,
                        ));
                    }
                    memory_control_abort = Some(
                        memory_control
                            .preflight_prepared_abort(
                                object,
                                root.generation(),
                                root.root_index(),
                                root.role(),
                                root.process(),
                                root.lifecycle_epoch(),
                                root.address_space(),
                                root.initial_handle_table(),
                            )
                            .map_err(BootPmTerminationError::AuthorityRejected)?,
                    );
                }
                _ => {}
            }
        }
        if handoff_abort.is_some() != memory_control_abort.is_some() {
            return Err(BootPmTerminationError::AuthorityRejected(
                KernelStatus::InvalidDescriptor,
            ));
        }
        let publication_set_matches = publication_record_count == table_provider_endpoint_count
            && publication_records[..publication_record_count]
                .iter()
                .flatten()
                .all(|record| {
                    table_provider_endpoints[..table_provider_endpoint_count]
                        .contains(&Some(record.endpoint))
                });
        let (machine_objects, machine_object_count) = machine_facets
            .prepared_root_objects(
                root.generation(),
                root.role(),
                root.process(),
                root.lifecycle_epoch(),
            )
            .map_err(BootPmTerminationError::AuthorityRejected)?;
        let machine_set_matches = machine_object_count == table_machine_facet_count
            && machine_objects[..machine_object_count]
                .iter()
                .flatten()
                .all(|object| {
                    table_machine_facets[..table_machine_facet_count].contains(&Some(*object))
                });
        if !publication_set_matches || !machine_set_matches {
            return Err(BootPmTerminationError::AuthorityRejected(
                KernelStatus::OperationDenied,
            ));
        }
        prepared_child_permits[root_index] = Some(root.permit());
        child_cleanups[root_index] = Some(PreparedPmChildCleanup {
            table_abort,
            start_failure,
            publication_records,
            publication_record_count,
            handoff_abort,
            memory_control_abort,
        });
    }

    let pm_exit = lifecycle
        .preflight_boot_pm_exit_with_waits(
            pm_root,
            &prepared_child_permits,
            exit,
            cause,
            actor,
            status,
            endpoints.wait_core_mut(),
        )
        .map_err(BootPmTerminationError::AuthorityRejected)?;

    let mut child_terminations = [None; MAX_BOOT_ROOTS];
    for (root_index, cleanup) in child_cleanups.iter_mut().enumerate() {
        let Some(cleanup) = cleanup.take() else {
            continue;
        };
        for record in cleanup.publication_records[..cleanup.publication_record_count]
            .iter()
            .flatten()
            .copied()
        {
            publication_permits.commit_abort_prepared(record.permit, record.generation);
        }
        {
            let mut router = BootObjectRouter::new_with_memory_control(
                endpoints,
                handoff,
                memory_control,
                machine_facets,
                devices,
            );
            lifecycle.commit_boot_root_handle_abort(cleanup.table_abort, &mut router);
        }
        if let Some(handoff_abort) = cleanup.handoff_abort {
            handoff.finish_prepared_abort(handoff_abort);
        }
        if let Some(memory_control_abort) = cleanup.memory_control_abort {
            memory_control.finish_prepared_abort(memory_control_abort);
        }
        child_terminations[root_index] =
            Some(lifecycle.commit_boot_start_failure(
                cleanup.start_failure,
                KernelStatus::ProcessExiting as u64,
            ));
    }
    let termination = lifecycle.commit_boot_pm_exit_with_waits(pm_exit, endpoints.wait_core_mut());
    let (_, wakes) = ledger
        .commit_pm_termination_with_wait(
            ledger_plan,
            termination,
            child_terminations,
            endpoints.wait_core_mut(),
        )
        .into_parts();
    Ok(BootGenerationWaitCommit::new(termination, wakes))
}

/// Generation-aware D90 for one already-started non-PM BootRoot. The caller provides no role,
/// root index or generation: the ledger derives the root from the exact Process object, lifecycle
/// rechecks the consumed start identity, and both commits remain under one outer mutation gate.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn terminate_boot_root<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    O: ObjectAccess,
    const WAIT_THREADS: usize,
    const WAIT_SOURCES: usize,
    const WAIT_REGISTRATIONS: usize,
>(
    ledger: &mut BootGenerationLedger,
    lifecycle: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    objects: &mut O,
    waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
    process: ObjectRef,
    exit: ExitOperationId,
    cause: TerminationCause,
    actor: TerminationActor,
    status: u64,
) -> Result<BootGenerationWaitCommit<TerminationFact, WAIT_THREADS>, BootRootExitError> {
    if matches!(
        cause,
        TerminationCause::StartFailed | TerminationCause::InitializationFailed
    ) {
        return Err(BootRootExitError::AuthorityRejected(
            KernelStatus::InvalidDescriptor,
        ));
    }
    if let Some(recorded) = ledger
        .root_termination_fact(process)
        .map_err(BootRootExitError::LedgerRejected)?
    {
        if recorded.exit != exit
            || recorded.cause != cause
            || recorded.actor != actor
            || recorded.status != status
        {
            return Err(BootRootExitError::AuthorityRejected(
                KernelStatus::AlreadyCompleted,
            ));
        }
        let lifecycle_fact = lifecycle
            .termination_fact(process)
            .map_err(BootRootExitError::AuthorityRejected)?;
        if lifecycle_fact != recorded {
            return Err(BootRootExitError::AuthorityRejected(
                KernelStatus::StalePermit,
            ));
        }
        return Ok(BootGenerationWaitCommit::new(recorded, WakeBatch::new()));
    }
    let ledger_plan = ledger
        .preflight_root_loss_with_wait(process, waits)
        .map_err(BootRootExitError::LedgerRejected)?;
    let lifecycle_plan = lifecycle
        .preflight_boot_root_exit_with_waits(ledger_plan.root(), exit, cause, actor, status, waits)
        .map_err(BootRootExitError::AuthorityRejected)?;
    let termination = lifecycle.commit_boot_root_exit_with_waits(lifecycle_plan, objects, waits);
    let (_, wakes) = ledger
        .commit_root_termination_with_wait(ledger_plan, termination, waits)
        .into_parts();
    Ok(BootGenerationWaitCommit::new(termination, wakes))
}

/// Generation-aware SYSTEM MM D90. Unlike ordinary root loss, this gate proves the unique
/// root-pinned MemoryControl attachment and makes it Revoking before lifecycle freeze. Pager,
/// layout and device reconciliation remains a later typed teardown; D90 cannot retire the
/// authority or recycle MM state while those receipts are outstanding.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn terminate_boot_mm<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    O: ObjectAccess,
    const WAIT_THREADS: usize,
    const WAIT_SOURCES: usize,
    const WAIT_REGISTRATIONS: usize,
>(
    ledger: &mut BootGenerationLedger,
    lifecycle: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    memory_control: &mut MemoryControlAuthority,
    objects: &mut O,
    waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
    process: ObjectRef,
    exit: ExitOperationId,
    cause: TerminationCause,
    actor: TerminationActor,
    status: u64,
) -> Result<BootGenerationWaitCommit<TerminationFact, WAIT_THREADS>, BootRootExitError> {
    if matches!(
        cause,
        TerminationCause::StartFailed | TerminationCause::InitializationFailed
    ) {
        return Err(BootRootExitError::AuthorityRejected(
            KernelStatus::InvalidDescriptor,
        ));
    }
    if let Some(recorded) = ledger
        .root_termination_fact(process)
        .map_err(BootRootExitError::LedgerRejected)?
    {
        if recorded.exit != exit
            || recorded.cause != cause
            || recorded.actor != actor
            || recorded.status != status
        {
            return Err(BootRootExitError::AuthorityRejected(
                KernelStatus::AlreadyCompleted,
            ));
        }
        let lifecycle_fact = lifecycle
            .termination_fact(process)
            .map_err(BootRootExitError::AuthorityRejected)?;
        if lifecycle_fact != recorded
            || memory_control.phase() != crate::memory_control::MemoryControlPhase::Revoking
        {
            return Err(BootRootExitError::AuthorityRejected(
                KernelStatus::StalePermit,
            ));
        }
        return Ok(BootGenerationWaitCommit::new(recorded, WakeBatch::new()));
    }

    let ledger_plan = ledger
        .preflight_mm_loss_with_wait(process, waits)
        .map_err(BootRootExitError::LedgerRejected)?;
    let start = lifecycle
        .start_fact(process)
        .map_err(BootRootExitError::AuthorityRejected)?;
    let mut attachments = [None; MAX_HANDLES_PER_PROCESS];
    let attachment_count = lifecycle
        .handles(process)
        .map_err(BootRootExitError::AuthorityRejected)?
        .snapshot_attachments(&mut attachments);
    let mut control_object = None;
    for object in attachments[..attachment_count].iter().flatten().copied() {
        if object.kind == HandleType::MemoryControl && control_object.replace(object).is_some() {
            return Err(BootRootExitError::AuthorityRejected(
                KernelStatus::OperationDenied,
            ));
        }
    }
    let control_plan = memory_control
        .preflight_revoke(
            control_object.ok_or(BootRootExitError::AuthorityRejected(
                KernelStatus::OperationDenied,
            ))?,
            start,
        )
        .map_err(BootRootExitError::AuthorityRejected)?;
    let lifecycle_plan = lifecycle
        .preflight_boot_root_exit_with_waits(ledger_plan.root(), exit, cause, actor, status, waits)
        .map_err(BootRootExitError::AuthorityRejected)?;

    // From here every operation is infallible under the outer lifecycle/generation mutation
    // gate. Revocation becomes visible before the process can be observed Frozen/ExitPending.
    memory_control.commit_begin_revocation(control_plan);
    let termination = lifecycle.commit_boot_root_exit_with_waits(lifecycle_plan, objects, waits);
    let (_, wakes) = ledger
        .commit_root_termination_with_wait(ledger_plan, termination, waits)
        .into_parts();
    Ok(BootGenerationWaitCommit::new(termination, wakes))
}

/// Ordinary post-MM BootRoot initialization failure. The caller can report only status and a
/// typed non-zero failure digest; root/generation/start identity comes from the exact current
/// Live StartFact. D90 freeze and `RootReadyFailed` publication are one transaction. PM and
/// SYSTEM MM are rejected by the ledger preflight because their failure closures are wider.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn terminate_boot_root_ready_failed<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    O: ObjectAccess,
    const WAIT_THREADS: usize,
    const WAIT_SOURCES: usize,
    const WAIT_REGISTRATIONS: usize,
>(
    ledger: &mut BootGenerationLedger,
    lifecycle: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    objects: &mut O,
    waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
    process: ObjectRef,
    exit: ExitOperationId,
    status: u32,
    failure_digest: [u8; 32],
) -> Result<BootGenerationWaitCommit<TerminationFact, WAIT_THREADS>, BootRootExitError> {
    if let Some(recorded) = ledger
        .root_termination_fact(process)
        .map_err(BootRootExitError::LedgerRejected)?
    {
        if recorded.exit != exit
            || recorded.cause != TerminationCause::InitializationFailed
            || recorded.actor != TerminationActor::ProcessSelf
            || recorded.status != u64::from(status)
        {
            return Err(BootRootExitError::AuthorityRejected(
                KernelStatus::AlreadyCompleted,
            ));
        }
        ledger
            .observe_root_ready_failure(process, failure_digest)
            .map_err(BootRootExitError::LedgerRejected)?;
        let lifecycle_fact = lifecycle
            .termination_fact(process)
            .map_err(BootRootExitError::AuthorityRejected)?;
        if lifecycle_fact != recorded {
            return Err(BootRootExitError::AuthorityRejected(
                KernelStatus::StalePermit,
            ));
        }
        return Ok(BootGenerationWaitCommit::new(recorded, WakeBatch::new()));
    }

    let caller = lifecycle
        .preflight_boot_root_ready(process)
        .map_err(BootRootExitError::AuthorityRejected)?;
    let ledger_plan = ledger
        .preflight_root_ready_failure_with_wait(caller, failure_digest, waits)
        .map_err(BootRootExitError::LedgerRejected)?;
    let lifecycle_plan = lifecycle
        .preflight_boot_root_exit_with_waits(
            ledger_plan.root(),
            exit,
            TerminationCause::InitializationFailed,
            TerminationActor::ProcessSelf,
            u64::from(status),
            waits,
        )
        .map_err(BootRootExitError::AuthorityRejected)?;
    let termination = lifecycle.commit_boot_root_exit_with_waits(lifecycle_plan, objects, waits);
    let (_, wakes) = ledger
        .commit_root_termination_with_wait(ledger_plan, termination, waits)
        .into_parts();
    Ok(BootGenerationWaitCommit::new(termination, wakes))
}

#[must_use = "terminal boot-root failure wakes must be delivered before releasing scheduler gate"]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct BootRootStartFailure<const THREADS: usize> {
    error: BootRootStartError,
    wakes: WakeBatch<THREADS>,
}

impl<const THREADS: usize> BootRootStartFailure<THREADS> {
    fn new(error: BootRootStartError, wakes: WakeBatch<THREADS>) -> Self {
        Self { error, wakes }
    }

    pub(crate) const fn error(&self) -> BootRootStartError {
        self.error
    }

    pub(crate) const fn wakes(&self) -> &WakeBatch<THREADS> {
        &self.wakes
    }
}

impl<const THREADS: usize> From<BootRootStartError> for BootRootStartFailure<THREADS> {
    fn from(error: BootRootStartError) -> Self {
        Self::new(error, WakeBatch::new())
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn start_post_mm_root<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    const ENDPOINTS: usize,
    const QUEUE: usize,
    const WAIT_THREADS: usize,
    const WAIT_SOURCES: usize,
    const WAIT_REGISTRATIONS: usize,
    const PUBLICATION_PERMITS: usize,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
    T: DeviceGatewayTransport,
>(
    ledger: &mut BootGenerationLedger,
    lifecycle: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    endpoints: &mut EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    publication_permits: &mut PublicationPermitArena<PUBLICATION_PERMITS>,
    handoff: &mut BootMemoryHandoffAuthority,
    machine_facets: &mut BootMachineFacetAuthority,
    devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    device_operations: &mut DeviceGatewayOperationAuthority,
    device_gateway: &mut DeviceGatewaySession<T>,
    coordinator: ObjectRef,
    permit: ObjectRef,
    now: Deadline,
) -> Result<
    (BootGenerationWaitCommit<StartFact, WAIT_THREADS>, bool),
    BootRootStartFailure<WAIT_THREADS>,
> {
    let ledger_plan = ledger
        .preflight_permit_start_with_wait(coordinator, permit, endpoints.wait_core_mut())
        .map_err(|error| BootRootStartError::LedgerRejected(error))?;
    let root = ledger_plan.root_start();

    // Both legal terminal outcomes are fixed before any provider publication or lifecycle
    // mutation. A later preflight rejection therefore cannot strand a PM-owned permit.
    let table_abort = lifecycle
        .prepare_boot_root_handle_abort_from_ledger(root)
        .map_err(|status| BootRootStartError::AuthorityRejected(status))?;
    let start_failure = lifecycle
        .prepare_boot_start_failure_from_ledger(root, Some(coordinator))
        .map_err(|status| BootRootStartError::AuthorityRejected(status))?;
    let (publication_records, publication_record_count) = publication_permits
        .prepared_boot_provider_records(root.process(), root.context())
        .map_err(|status| BootRootStartError::AuthorityRejected(status))?;

    let lifecycle_plan = {
        let router = BootObjectRouter::new(endpoints, handoff, machine_facets, devices);
        match lifecycle.preflight_boot_start_commit_from_ledger(
            root,
            Some(coordinator),
            &router,
            now,
        ) {
            Ok(plan) => plan,
            Err(status) => {
                let error = BootRootStartError::AuthorityRejected(status);
                return Err(commit_terminal_failure(
                    ledger,
                    ledger_plan,
                    lifecycle,
                    endpoints,
                    publication_permits,
                    handoff,
                    machine_facets,
                    devices,
                    table_abort,
                    start_failure,
                    &publication_records[..publication_record_count],
                    error,
                ));
            }
        }
    };

    let provider = lifecycle_plan.process();
    let context = lifecycle_plan.context();
    let mut table_provider_endpoints = [None; MAX_INITIAL_HANDLE_ENTRIES];
    let mut table_provider_endpoint_count = 0usize;
    let mut table_machine_facets = [None; MAX_INITIAL_HANDLE_ENTRIES];
    let mut table_machine_facet_count = 0usize;
    let mut boot_device = None;
    for object in lifecycle_plan.initial_objects().iter().flatten().copied() {
        match object.kind {
            shared::kernel_abi::HandleType::Endpoint => {
                let is_provider = match endpoints.is_boot_provider(object, provider) {
                    Ok(is_provider) => is_provider,
                    Err(status) => {
                        return Err(commit_terminal_failure(
                            ledger,
                            ledger_plan,
                            lifecycle,
                            endpoints,
                            publication_permits,
                            handoff,
                            machine_facets,
                            devices,
                            table_abort,
                            start_failure,
                            &publication_records[..publication_record_count],
                            BootRootStartError::AuthorityRejected(status),
                        ));
                    }
                };
                if is_provider {
                    table_provider_endpoints[table_provider_endpoint_count] = Some(object);
                    table_provider_endpoint_count += 1;
                }
            }
            shared::kernel_abi::HandleType::HiveBaseGateway
            | shared::kernel_abi::HandleType::Clock => {
                table_machine_facets[table_machine_facet_count] = Some(object);
                table_machine_facet_count += 1;
            }
            shared::kernel_abi::HandleType::BootMemoryHandoff => {
                return Err(commit_terminal_failure(
                    ledger,
                    ledger_plan,
                    lifecycle,
                    endpoints,
                    publication_permits,
                    handoff,
                    machine_facets,
                    devices,
                    table_abort,
                    start_failure,
                    &publication_records[..publication_record_count],
                    BootRootStartError::AuthorityRejected(KernelStatus::OperationDenied),
                ));
            }
            shared::kernel_abi::HandleType::Device => {
                if boot_device.replace(object).is_some() {
                    return Err(commit_terminal_failure(
                        ledger,
                        ledger_plan,
                        lifecycle,
                        endpoints,
                        publication_permits,
                        handoff,
                        machine_facets,
                        devices,
                        table_abort,
                        start_failure,
                        &publication_records[..publication_record_count],
                        BootRootStartError::AuthorityRejected(KernelStatus::OperationDenied),
                    ));
                }
            }
            _ => {}
        }
    }

    let publication_set_matches = publication_record_count == table_provider_endpoint_count
        && publication_records[..publication_record_count]
            .iter()
            .flatten()
            .all(|record| {
                table_provider_endpoints[..table_provider_endpoint_count]
                    .contains(&Some(record.endpoint))
            });
    let (machine_objects, machine_object_count) = match machine_facets.prepared_root_objects(
        root.generation(),
        root.role(),
        provider,
        lifecycle_plan.lifecycle_epoch(),
    ) {
        Ok(found) => found,
        Err(status) => {
            return Err(commit_terminal_failure(
                ledger,
                ledger_plan,
                lifecycle,
                endpoints,
                publication_permits,
                handoff,
                machine_facets,
                devices,
                table_abort,
                start_failure,
                &publication_records[..publication_record_count],
                BootRootStartError::AuthorityRejected(status),
            ));
        }
    };
    let machine_set_matches = machine_object_count == table_machine_facet_count
        && machine_objects[..machine_object_count]
            .iter()
            .flatten()
            .all(|object| {
                table_machine_facets[..table_machine_facet_count].contains(&Some(*object))
            });
    if !publication_set_matches || !machine_set_matches {
        return Err(commit_terminal_failure(
            ledger,
            ledger_plan,
            lifecycle,
            endpoints,
            publication_permits,
            handoff,
            machine_facets,
            devices,
            table_abort,
            start_failure,
            &publication_records[..publication_record_count],
            BootRootStartError::AuthorityRejected(KernelStatus::OperationDenied),
        ));
    }

    if let Some(device) = boot_device {
        if let Err(status) = devices.preflight_boot_process_publication(
            device,
            root.generation(),
            root.root_index(),
            root.role(),
            provider,
            lifecycle_plan.lifecycle_epoch(),
            context.workspace.workspace,
            root.address_space(),
            lifecycle_plan.initial_handle_table(),
        ) {
            return Err(commit_terminal_failure(
                ledger,
                ledger_plan,
                lifecycle,
                endpoints,
                publication_permits,
                handoff,
                machine_facets,
                devices,
                table_abort,
                start_failure,
                &publication_records[..publication_record_count],
                BootRootStartError::AuthorityRejected(status),
            ));
        }
    }

    let mut endpoint_plans: [Option<PreparedBootEndpointPublication>; MAX_INITIAL_HANDLE_ENTRIES] =
        [const { None }; MAX_INITIAL_HANDLE_ENTRIES];
    for (index, record) in publication_records[..publication_record_count]
        .iter()
        .flatten()
        .copied()
        .enumerate()
    {
        endpoint_plans[index] = match endpoints.preflight_boot_publication(
            publication_permits,
            record.permit,
            record.endpoint,
            provider,
            context,
        ) {
            Ok(plan) => Some(plan),
            Err(status) => {
                return Err(commit_terminal_failure(
                    ledger,
                    ledger_plan,
                    lifecycle,
                    endpoints,
                    publication_permits,
                    handoff,
                    machine_facets,
                    devices,
                    table_abort,
                    start_failure,
                    &publication_records[..publication_record_count],
                    BootRootStartError::AuthorityRejected(status),
                ));
            }
        };
    }

    let mut facet_plans: [Option<PreparedBootMachineFacetActivation>; MAX_INITIAL_HANDLE_ENTRIES] =
        [const { None }; MAX_INITIAL_HANDLE_ENTRIES];
    for (index, object) in machine_objects[..machine_object_count]
        .iter()
        .flatten()
        .copied()
        .enumerate()
    {
        facet_plans[index] = match machine_facets.preflight_activate(
            object,
            root.generation(),
            root.role(),
            provider,
            lifecycle_plan.lifecycle_epoch(),
            lifecycle_plan.initial_handle_table(),
        ) {
            Ok(plan) => Some(plan),
            Err(status) => {
                return Err(commit_terminal_failure(
                    ledger,
                    ledger_plan,
                    lifecycle,
                    endpoints,
                    publication_permits,
                    handoff,
                    machine_facets,
                    devices,
                    table_abort,
                    start_failure,
                    &publication_records[..publication_record_count],
                    BootRootStartError::AuthorityRejected(status),
                ));
            }
        };
    }

    if let Some(device) = boot_device {
        if let Err(status) =
            activate_boot_reserved_device(device_gateway, device_operations, devices, device)
        {
            if status == KernelStatus::ProviderDead {
                return Err(BootRootStartFailure::from(
                    BootRootStartError::DeviceReconciliationRequired,
                ));
            }
            return Err(commit_terminal_failure(
                ledger,
                ledger_plan,
                lifecycle,
                endpoints,
                publication_permits,
                handoff,
                machine_facets,
                devices,
                table_abort,
                start_failure,
                &publication_records[..publication_record_count],
                BootRootStartError::AuthorityRejected(status),
            ));
        }
        // Arm before Process Live so Native cannot observe an unarmed Device handle. This does
        // not open PLIC/IMSIC or the Device trap; it only consumes the generation WaitCore slot.
        match devices.arm_interrupt_wait_source(endpoints.wait_core_mut(), device) {
            Ok(_) | Err(KernelStatus::AlreadyCompleted) => {}
            Err(status) => {
                return Err(commit_terminal_failure(
                    ledger,
                    ledger_plan,
                    lifecycle,
                    endpoints,
                    publication_permits,
                    handoff,
                    machine_facets,
                    devices,
                    table_abort,
                    start_failure,
                    &publication_records[..publication_record_count],
                    BootRootStartError::AuthorityRejected(status),
                ));
            }
        }
    }

    let mut committed_wakes = None;
    let initial_handle_table = lifecycle_plan.initial_handle_table();
    let fact = lifecycle.commit_boot_start_with(
        lifecycle_plan,
        BootStartPublicationEffects {
            provides_ipc: publication_record_count != 0,
            requires_device_reclaim: boot_device.is_some(),
        },
        |fact, _lifecycle| {
            if let Some(device) = boot_device {
                devices.commit_boot_process_publication(device, fact, initial_handle_table);
            }
            for plan in endpoint_plans[..publication_record_count]
                .iter_mut()
                .map(Option::take)
                .flatten()
            {
                endpoints.commit_boot_publication(publication_permits, plan);
            }
            for plan in facet_plans[..machine_object_count]
                .iter_mut()
                .map(Option::take)
                .flatten()
            {
                machine_facets.commit_activate(plan, fact);
            }
            committed_wakes = Some(ledger.commit_root_started_with_wait(
                ledger_plan,
                fact,
                endpoints.wait_core_mut(),
            ));
        },
    );
    Ok((
        BootGenerationWaitCommit::new(
            fact,
            committed_wakes.expect("boot root ledger commit must run before Process publication"),
        ),
        boot_device.is_some(),
    ))
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn commit_abandonment<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    const ENDPOINTS: usize,
    const QUEUE: usize,
    const WAIT_THREADS: usize,
    const WAIT_SOURCES: usize,
    const WAIT_REGISTRATIONS: usize,
    const PUBLICATION_PERMITS: usize,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
>(
    ledger: &mut BootGenerationLedger,
    ledger_plan: PreparedBootRootAbandon,
    lifecycle: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    endpoints: &mut EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    publication_permits: &mut PublicationPermitArena<PUBLICATION_PERMITS>,
    handoff: &mut BootMemoryHandoffAuthority,
    machine_facets: &mut BootMachineFacetAuthority,
    devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    table_abort: PreparedBootRootHandleAbort,
    start_failure: PreparedBootStartFailure,
    publication_records: &[Option<BootPublicationPermitRecord>],
) -> Result<BootGenerationWaitCommit<TerminationFact, WAIT_THREADS>, BootRootStartError> {
    for record in publication_records.iter().flatten().copied() {
        publication_permits.commit_abort_prepared(record.permit, record.generation);
    }
    let mut router = BootObjectRouter::new(endpoints, handoff, machine_facets, devices);
    lifecycle.commit_boot_root_handle_abort(table_abort, &mut router);
    let termination =
        lifecycle.commit_boot_start_failure(start_failure, KernelStatus::OperationDenied as u64);
    let (_, wakes) = ledger
        .commit_root_abandoned_with_wait(ledger_plan, termination, endpoints.wait_core_mut())
        .into_parts();
    Ok(BootGenerationWaitCommit::new(termination, wakes))
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn commit_terminal_failure<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    const ENDPOINTS: usize,
    const QUEUE: usize,
    const WAIT_THREADS: usize,
    const WAIT_SOURCES: usize,
    const WAIT_REGISTRATIONS: usize,
    const PUBLICATION_PERMITS: usize,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
>(
    ledger: &mut BootGenerationLedger,
    ledger_plan: PreparedBootRootStart,
    lifecycle: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    endpoints: &mut EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    publication_permits: &mut PublicationPermitArena<PUBLICATION_PERMITS>,
    handoff: &mut BootMemoryHandoffAuthority,
    machine_facets: &mut BootMachineFacetAuthority,
    devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    table_abort: PreparedBootRootHandleAbort,
    start_failure: PreparedBootStartFailure,
    publication_records: &[Option<BootPublicationPermitRecord>],
    error: BootRootStartError,
) -> BootRootStartFailure<WAIT_THREADS> {
    if reject_pending_boot_device_publication(table_abort.initial_objects(), devices).is_err() {
        return BootRootStartFailure::from(BootRootStartError::DeviceReconciliationRequired);
    }
    for record in publication_records.iter().flatten().copied() {
        publication_permits.commit_abort_prepared(record.permit, record.generation);
    }
    let mut router = BootObjectRouter::new(endpoints, handoff, machine_facets, devices);
    lifecycle.commit_boot_root_handle_abort(table_abort, &mut router);
    let status = match error {
        BootRootStartError::LedgerRejected(_) => KernelStatus::OperationDenied as u64,
        BootRootStartError::AuthorityRejected(status) => status as u64,
        BootRootStartError::DeviceReconciliationRequired => {
            unreachable!("ambiguous Device activation cannot enter terminal table cleanup")
        }
    };
    let termination = lifecycle.commit_boot_start_failure(start_failure, status);
    let (_, wakes) = ledger
        .commit_root_start_failed(ledger_plan, termination, endpoints.wait_core_mut())
        .into_parts();
    BootRootStartFailure::new(error, wakes)
}
