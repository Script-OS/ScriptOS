//! Post-materializer BootServiceSet StartCommit composite.
//!
//! This module owns no persistent authority. It joins the exact root admission plan from the
//! BootGeneration ledger with lifecycle, Endpoint publication permits and root-bound machine
//! facets under the caller's one kernel mutation gate. The target BootStaged table is the only
//! producer-set index after SYSTEM MM retires the materializer journal.

use security::Deadline;
use shared::{boot_root::MAX_INITIAL_HANDLE_ENTRIES, kernel_abi::KernelStatus};

use crate::{
    boot_generation_ledger::{
        BootGenerationLedger, BootGenerationLedgerError, BootGenerationWaitCommit,
        PreparedBootRootAbandon, PreparedBootRootStart,
    },
    boot_machine_facets::{BootMachineFacetAuthority, PreparedBootMachineFacetActivation},
    boot_memory_handoff::{BootMemoryHandoffAuthority, BootObjectRouter},
    capability::ObjectRef,
    endpoint::{
        BootPublicationPermitRecord, EndpointAuthority, PreparedBootEndpointPublication,
        PublicationPermitArena,
    },
    lifecycle::{
        PreparedBootRootHandleAbort, PreparedBootStartFailure, ProcessHandleTableAccess,
        ProcessPublicationAccess, StartCommitAuthority, StartFact, TerminationFact,
    },
    wait::WakeBatch,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootRootStartError {
    LedgerRejected(BootGenerationLedgerError),
    AuthorityRejected(KernelStatus),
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
        table_abort,
        start_failure,
        &publication_records[..publication_record_count],
    )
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
    coordinator: ObjectRef,
    permit: ObjectRef,
    now: Deadline,
) -> Result<BootGenerationWaitCommit<StartFact, WAIT_THREADS>, BootRootStartFailure<WAIT_THREADS>> {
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
        let router = BootObjectRouter::new(endpoints, handoff, machine_facets);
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
                    table_abort,
                    start_failure,
                    &publication_records[..publication_record_count],
                    BootRootStartError::AuthorityRejected(KernelStatus::OperationDenied),
                ));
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
            table_abort,
            start_failure,
            &publication_records[..publication_record_count],
            BootRootStartError::AuthorityRejected(KernelStatus::OperationDenied),
        ));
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
                    table_abort,
                    start_failure,
                    &publication_records[..publication_record_count],
                    BootRootStartError::AuthorityRejected(status),
                ));
            }
        };
    }

    let mut committed_wakes = None;
    let fact = lifecycle.commit_boot_start_with(lifecycle_plan, |fact| {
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
    });
    Ok(BootGenerationWaitCommit::new(
        fact,
        committed_wakes.expect("boot root ledger commit must run before Process publication"),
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
    table_abort: PreparedBootRootHandleAbort,
    start_failure: PreparedBootStartFailure,
    publication_records: &[Option<BootPublicationPermitRecord>],
) -> Result<BootGenerationWaitCommit<TerminationFact, WAIT_THREADS>, BootRootStartError> {
    for record in publication_records.iter().flatten().copied() {
        publication_permits.commit_abort_prepared(record.permit, record.generation);
    }
    let mut router = BootObjectRouter::new(endpoints, handoff, machine_facets);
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
    table_abort: PreparedBootRootHandleAbort,
    start_failure: PreparedBootStartFailure,
    publication_records: &[Option<BootPublicationPermitRecord>],
    error: BootRootStartError,
) -> BootRootStartFailure<WAIT_THREADS> {
    for record in publication_records.iter().flatten().copied() {
        publication_permits.commit_abort_prepared(record.permit, record.generation);
    }
    let mut router = BootObjectRouter::new(endpoints, handoff, machine_facets);
    lifecycle.commit_boot_root_handle_abort(table_abort, &mut router);
    let status = match error {
        BootRootStartError::LedgerRejected(_) => KernelStatus::OperationDenied as u64,
        BootRootStartError::AuthorityRejected(status) => status as u64,
    };
    let termination = lifecycle.commit_boot_start_failure(start_failure, status);
    let (_, wakes) = ledger
        .commit_root_start_failed(ledger_plan, termination, endpoints.wait_core_mut())
        .into_parts();
    BootRootStartFailure::new(error, wakes)
}
