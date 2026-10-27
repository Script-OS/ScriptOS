//! Post-materializer BootServiceSet StartCommit composite.
//!
//! This module owns no persistent authority. It joins the exact root admission plan from the
//! BootGeneration ledger with lifecycle, Endpoint publication permits and root-bound machine
//! facets under the caller's one kernel mutation gate. The target BootStaged table is the only
//! producer-set index after SYSTEM MM retires the materializer journal.

use core::mem::MaybeUninit;

use security::Deadline;
use shared::{
    boot_bundle::MAX_BOOT_ROOTS,
    boot_root::MAX_INITIAL_HANDLE_ENTRIES,
    kernel_abi::{HandleType, KernelStatus, START_PERMIT_READY_TERMINAL},
};

use crate::{
    boot_generation_ledger::{
        BootGenerationHealth, BootGenerationLedger, BootGenerationLedgerError,
        BootGenerationWaitCommit, BootRootStartPlan, DeviceGatewayOperationAuthority,
        PreparedBootPmTermination as PreparedBootPmLedgerTermination, PreparedBootRootFailure,
        PreparedBootRootStart, PreparedBootRootTermination,
    },
    boot_machine_facets::{BootMachineFacetAuthority, PreparedBootMachineFacetActivation},
    boot_memory_handoff::{
        BootMemoryHandoffArmedFact, BootMemoryHandoffAuthority, BootMemoryHandoffPhase,
        BootObjectRouter, PreparedBootMemoryHandoffAbort,
    },
    capability::{HandleTable, ObjectAccess, ObjectRef, MAX_HANDLES_PER_PROCESS},
    device::DeviceAuthority,
    device_gateway::{activate_boot_reserved_device, DeviceGatewaySession, DeviceGatewayTransport},
    endpoint::{
        BootPublicationPermitRecord, EndpointAuthority, PreparedBootEndpointPublication,
        PreparedProviderClosingBatch, ProviderClosingBatchDisposition, PublicationPermitArena,
    },
    fault::{FaultDispatchAuthority, FaultOrigin, PreparedInitialPublish, ResidentPageAuthority},
    invocation::{InvocationArena, InvocationAuthority},
    lifecycle::{
        BootStartPublicationEffects, ExitOperationId, PreparedBootPmExit,
        PreparedBootRootHandleAbort, PreparedBootRootTerminalCleanup, PreparedBootStartCommit,
        PreparedBootStartFailure, PreparedD90ExitFreeze, PreparedOrdinaryPmPreparedChildren,
        ProcessHandleTableAccess,
        ProcessPublicationAccess, StartCommitAuthority, StartFact, TerminationActor,
        TerminationCause, TerminationFact, MAX_LAYOUT_MAPPINGS,
    },
    memory_control::{
        ActiveMemoryControlFact, MemoryControlAuthority, PreparedMemoryControlAbort,
        PreparedMemoryControlRevocation,
    },
    wait::{PreparedWaitEventBatch, ThreadKey, WaitCore, WaitEvent, WaitSourceId, WakeBatch},
};

/// One BootRoot D90 can publish at most one readiness event per root and destroy at most one
/// Endpoint WaitSource per Endpoint slot.  This is a kernel-image bound, not a persistent object
/// or ABI promise; generation admission already fixes both arenas to `MAX_BOOT_ROOTS` in C3.
const BOOT_ROOT_D90_WAIT_EVENTS: usize = MAX_BOOT_ROOTS * 2;

/// Endpoint and machine-facet publication tokens share the root's one InitialHandle bound.
pub(crate) enum PreparedBootRootPublication {
    Endpoint(PreparedBootEndpointPublication),
    MachineFacet(PreparedBootMachineFacetActivation),
}

struct PreparedPostMmStart<const PUBLICATION_PERMITS: usize> {
    ledger_plan: PreparedBootRootStart,
    lifecycle_plan: PreparedBootStartCommit,
    publish_plan: PreparedInitialPublish<MAX_LAYOUT_MAPPINGS>,
    publication_records: [Option<BootPublicationPermitRecord>; PUBLICATION_PERMITS],
    publication_record_count: usize,
}

/// Caller-owned operation storage for one MM or post-MM StartCommit attempt.
///
/// The publication plan slots are initialized individually so the coordinator never needs a
/// stack-sized array temporary.  The abort slot is initialized only by the abort-plan producer;
/// callers consume or discard that plan before reusing the scratch for another operation.
pub(crate) struct BootStartScratch<const PUBLICATION_PERMITS: usize> {
    publication_plans: [Option<PreparedBootRootPublication>; MAX_INITIAL_HANDLE_ENTRIES],
    abort: MaybeUninit<PreparedPostMmAbortPlan<PUBLICATION_PERMITS>>,
    success: MaybeUninit<PreparedPostMmStart<PUBLICATION_PERMITS>>,
}

impl<const PUBLICATION_PERMITS: usize> BootStartScratch<PUBLICATION_PERMITS> {
    pub(crate) fn init_in_place(output: &mut MaybeUninit<Self>) {
        assert!(!core::mem::needs_drop::<PreparedBootRootPublication>());
        assert!(!core::mem::needs_drop::<
            PreparedPostMmAbortPlan<PUBLICATION_PERMITS>,
        >());
        assert!(!core::mem::needs_drop::<
            PreparedPostMmStart<PUBLICATION_PERMITS>,
        >());
        let output = output.as_mut_ptr();
        // SAFETY: each publication slot is written exactly once before the caller obtains the
        // initialized scratch, and the abort field is a MaybeUninit slot by construction.
        unsafe {
            let plans = core::ptr::addr_of_mut!((*output).publication_plans)
                .cast::<Option<PreparedBootRootPublication>>();
            for index in 0..MAX_INITIAL_HANDLE_ENTRIES {
                plans.add(index).write(None);
            }
            core::ptr::addr_of_mut!((*output).abort).write(MaybeUninit::uninit());
            core::ptr::addr_of_mut!((*output).success).write(MaybeUninit::uninit());
        }
    }

    pub(crate) fn publication_plans_mut(
        &mut self,
    ) -> &mut [Option<PreparedBootRootPublication>; MAX_INITIAL_HANDLE_ENTRIES] {
        &mut self.publication_plans
    }

    fn abort_slot_mut(&mut self) -> &mut MaybeUninit<PreparedPostMmAbortPlan<PUBLICATION_PERMITS>> {
        &mut self.abort
    }

    pub(crate) fn clear_publication_plans(&mut self) {
        for plan in &mut self.publication_plans {
            *plan = None;
        }
    }

    fn success_slot_mut(&mut self) -> &mut MaybeUninit<PreparedPostMmStart<PUBLICATION_PERMITS>> {
        &mut self.success
    }

    fn publication_plans_and_success_mut(
        &mut self,
    ) -> (
        &mut [Option<PreparedBootRootPublication>; MAX_INITIAL_HANDLE_ENTRIES],
        &mut MaybeUninit<PreparedPostMmStart<PUBLICATION_PERMITS>>,
    ) {
        let Self {
            publication_plans,
            success,
            ..
        } = self;
        (publication_plans, success)
    }

    fn discard_abort(&mut self) {
        // SAFETY: callers invoke this only after the abort producer returned Ok and initialized
        // the complete plan.  The plan is intentionally drop-free, so this has no token cleanup
        // effects and leaves the MaybeUninit slot available for reuse.
        unsafe { self.abort.assume_init_drop() };
    }
}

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
    // ready_contract_digest was frozen nonzero by the policy filter when the blueprint was
    // verified; this observer only reads it, so the zero-value re-check is gone.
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
    root: BootRootStartPlan,
    detach: crate::lifecycle::PreparedBootUnpublishedDetach,
    fault_rollback: crate::fault::PreparedUnpublishedFaultRollback<MAX_LAYOUT_MAPPINGS>,
    table_abort: PreparedBootRootHandleAbort,
    start_failure: PreparedBootStartFailure,
    publication_records: [Option<BootPublicationPermitRecord>; PUBLICATION_PERMITS],
    publication_record_count: usize,
    handoff_abort: Option<PreparedBootMemoryHandoffAbort>,
    memory_control_abort: Option<PreparedMemoryControlAbort>,
}

/// Complete effect-free proof for PM D90 plus its still-unstarted child cleanup. Fresh owns the
/// ledger sweep, every still-Prepared child cleanup, PM freeze, provider Closing and their joint
/// Wait batch. Replay verifies the retained frozen authorities and stores only the exact already
/// committed termination fact; it cannot repeat cleanup, source death or a ledger transition.
#[must_use = "a prepared boot PM termination must commit under the same kernel mutation gate"]
pub(crate) struct PreparedBootPmD90<
    const THREADS: usize,
    const PUBLICATION_PERMITS: usize,
    const ENDPOINTS: usize,
    const WAIT_THREADS: usize,
> {
    state: PreparedBootPmD90State,
    replay: MaybeUninit<TerminationFact>,
    ledger: MaybeUninit<PreparedBootPmLedgerTermination>,
    child_cleanups: [Option<PreparedPmChildCleanup<PUBLICATION_PERMITS>>; MAX_BOOT_ROOTS],
    ordinary_children: MaybeUninit<PreparedOrdinaryPmPreparedChildren>,
    pm_exit: MaybeUninit<PreparedBootPmExit<THREADS>>,
    provider: MaybeUninit<PreparedProviderClosingBatch<ENDPOINTS>>,
    waits: MaybeUninit<PreparedWaitEventBatch<WAIT_THREADS, BOOT_ROOT_D90_WAIT_EVENTS>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PreparedBootPmD90State {
    Fresh,
    Replay,
    Consumed,
}

impl<
        const THREADS: usize,
        const PUBLICATION_PERMITS: usize,
        const ENDPOINTS: usize,
        const WAIT_THREADS: usize,
    > PreparedBootPmD90<THREADS, PUBLICATION_PERMITS, ENDPOINTS, WAIT_THREADS>
{
    pub(crate) const fn is_replay(&self) -> bool {
        matches!(self.state, PreparedBootPmD90State::Replay)
    }

    pub(crate) fn pm_root(&self) -> Option<BootRootStartPlan> {
        match self.state {
            PreparedBootPmD90State::Fresh => {
                // SAFETY: successful Fresh prepare initializes the ledger slot before publishing
                // the state, and commit changes the state before the moved slot can be observed.
                Some(unsafe { self.ledger.assume_init_ref() }.pm_root())
            }
            PreparedBootPmD90State::Replay | PreparedBootPmD90State::Consumed => None,
        }
    }

    pub(crate) fn threads(&self) -> Option<&[ThreadKey]> {
        match self.state {
            PreparedBootPmD90State::Fresh => {
                // SAFETY: successful Fresh prepare initializes the PM exit slot before publishing
                // the state, and commit changes the state before the moved slot can be observed.
                Some(unsafe { self.pm_exit.assume_init_ref() }.threads())
            }
            PreparedBootPmD90State::Replay | PreparedBootPmD90State::Consumed => None,
        }
    }

    pub(crate) fn wait_freeze(&self) -> Option<&crate::wait::PreparedWaitFreezeBatch<THREADS>> {
        match self.state {
            PreparedBootPmD90State::Fresh => {
                // SAFETY: the original Fresh prepare initialized this exact PM exit proof.
                Some(unsafe { self.pm_exit.assume_init_ref() }.wait_freeze())
            }
            PreparedBootPmD90State::Replay | PreparedBootPmD90State::Consumed => None,
        }
    }

    pub(crate) fn ledger_plan(&self) -> Option<&PreparedBootPmLedgerTermination> {
        match self.state {
            PreparedBootPmD90State::Fresh => {
                // SAFETY: see `pm_root`.
                Some(unsafe { self.ledger.assume_init_ref() })
            }
            PreparedBootPmD90State::Replay | PreparedBootPmD90State::Consumed => None,
        }
    }

    pub(crate) fn event_preview(
        &self,
    ) -> Option<&PreparedWaitEventBatch<WAIT_THREADS, BOOT_ROOT_D90_WAIT_EVENTS>> {
        match self.state {
            PreparedBootPmD90State::Fresh => {
                // SAFETY: successful Fresh prepare initializes the wait-event slot before
                // publishing the state. Replay never initializes it, and commit marks the plan
                // Consumed before moving the slot.
                Some(unsafe { self.waits.assume_init_ref() })
            }
            PreparedBootPmD90State::Replay | PreparedBootPmD90State::Consumed => None,
        }
    }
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
    const RESIDENT_PAGES: usize,
    const RESIDENT_ATTACHMENTS: usize,
    const INVOCATIONS: usize,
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
    invocations: &mut InvocationArena<INVOCATIONS>,
    machine_facets: &mut BootMachineFacetAuthority,
    devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    resident: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    coordinator: ObjectRef,
    permit: ObjectRef,
    scratch: &mut BootStartScratch<PUBLICATION_PERMITS>,
) -> Result<BootGenerationWaitCommit<TerminationFact, WAIT_THREADS>, BootRootStartError> {
    let ledger_plan = ledger
        .preflight_permit_abandon_with_wait(coordinator, permit, endpoints.wait_core_mut())
        .map_err(BootRootStartError::LedgerRejected)?;
    let root = ledger_plan.root_start();
    let output = scratch.abort_slot_mut().as_mut_ptr();
    // Each proof enters the existing operation scratch only after its preflight succeeds.
    unsafe { core::ptr::addr_of_mut!((*output).ledger_plan).write(ledger_plan) };
    let lease = ledger
        .preflight_root_view_lease(root)
        .map_err(BootRootStartError::LedgerRejected)?;
    let table_abort = lifecycle
        .prepare_boot_root_handle_abort_from_ledger(root)
        .map_err(BootRootStartError::AuthorityRejected)?;
    reject_pending_boot_device_publication(table_abort.initial_objects(), devices)
        .map_err(|_| BootRootStartError::DeviceReconciliationRequired)?;
    unsafe { core::ptr::addr_of_mut!((*output).table_abort).write(table_abort) };
    let table_abort = unsafe { &*core::ptr::addr_of!((*output).table_abort) };
    let start_failure = lifecycle
        .prepare_boot_start_failure_from_ledger(root, Some(coordinator))
        .map_err(BootRootStartError::AuthorityRejected)?;
    unsafe { core::ptr::addr_of_mut!((*output).start_failure).write(start_failure) };
    let detach = lifecycle
        .preflight_boot_unpublished_detach(root, lease, fault, resident)
        .map_err(BootRootStartError::AuthorityRejected)?;
    unsafe { core::ptr::addr_of_mut!((*output).detach).write(detach) };
    let fault_rollback = fault
        .prepare_unpublished_fault_rollback(lease)
        .map_err(BootRootStartError::AuthorityRejected)?;
    unsafe { core::ptr::addr_of_mut!((*output).fault_rollback).write(fault_rollback) };
    let (publication_records, publication_record_count) = publication_permits
        .prepared_boot_provider_records(root.process(), root.context())
        .map_err(BootRootStartError::AuthorityRejected)?;

    unsafe {
        core::ptr::addr_of_mut!((*output).publication_records).write(publication_records);
        core::ptr::addr_of_mut!((*output).publication_record_count).write(publication_record_count);
    }
    let publication_records = unsafe { &*core::ptr::addr_of!((*output).publication_records) };

    let mut table_provider_endpoints = [None; MAX_INITIAL_HANDLE_ENTRIES];
    let mut table_provider_endpoint_count = 0usize;
    let mut table_machine_facets = [None; MAX_INITIAL_HANDLE_ENTRIES];
    let mut table_machine_facet_count = 0usize;
    let mut boot_device = None;
    let mut audit_stream = None;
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
            shared::kernel_abi::HandleType::AuditStream => {
                if audit_stream.replace(object).is_some() {
                    return Err(BootRootStartError::AuthorityRejected(
                        KernelStatus::OperationDenied,
                    ));
                }
            }
            _ => {}
        }
    }
    if audit_stream.is_some() && boot_device.is_some() {
        return Err(BootRootStartError::AuthorityRejected(
            KernelStatus::OperationDenied,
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
        lifecycle,
        endpoints,
        publication_permits,
        handoff,
        invocations,
        machine_facets,
        devices,
        fault,
        resident,
        KernelStatus::OperationDenied,
        scratch,
    )
}

/// Generation-aware D90 for the exact BootServiceSet PM. This is one outer transaction: every
/// still-Prepared child table/provider set, the PM permit closure, WaitCore freeze and ledger
/// transition are preflighted before the first mutation. A generation that is already Unhealthy
/// keeps its original first cause while still recording the PM's exact termination fact.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[cfg(test)]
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
    const RESIDENT_PAGES: usize,
    const RESIDENT_ATTACHMENTS: usize,
    const INVOCATIONS: usize,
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
    invocations: &mut InvocationArena<INVOCATIONS>,
    memory_control: &mut MemoryControlAuthority,
    machine_facets: &mut BootMachineFacetAuthority,
    devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    resident: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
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
        invocations,
        memory_control,
        machine_facets,
        devices,
        fault,
        resident,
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
#[cfg(test)]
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
    const RESIDENT_PAGES: usize,
    const RESIDENT_ATTACHMENTS: usize,
    const INVOCATIONS: usize,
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
    invocations: &mut InvocationArena<INVOCATIONS>,
    memory_control: &mut MemoryControlAuthority,
    machine_facets: &mut BootMachineFacetAuthority,
    devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    resident: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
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
        invocations,
        memory_control,
        machine_facets,
        devices,
        fault,
        resident,
        pm_process,
        exit,
        TerminationCause::InitializationFailed,
        TerminationActor::ProcessSelf,
        u64::from(status),
        Some(failure_digest),
    )
}

/// Authenticate cleanup against the original AS-owned MC lease, without reauthorizing a
/// revoked/expired LA or borrowing Boot producer authority for an ordinary target.
fn preflight_pm_ordinary_retained_owners<
    const P: usize, const T: usize, const Q: usize, const H: usize,
    const AS: usize, const A: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>, const V: usize,
>(
    lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
    memory_control: &MemoryControlAuthority,
    prepared: &PreparedOrdinaryPmPreparedChildren,
) -> Result<(), KernelStatus> {
    for permit in prepared.permits() {
        let space = lifecycle.ordinary_start_permit_owned_retained_space(prepared.owner(), permit)?
            .ok_or(KernelStatus::StalePermit)?;
        let object = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation)
            .ok_or(KernelStatus::StalePermit)?;
        let (_, lease) = memory_control.ordinary_address_space_owner(object)?
            .ok_or(KernelStatus::StalePermit)?;
        lifecycle.validate_ordinary_start_permit_owned_retained_owner(lease, prepared.owner(), permit)?;
    }
    Ok(())
}

/// Effect-free PM D90 and unstarted-child-cleanup preflight. The caller owns the output storage;
/// the replay/fresh discriminator is published only by a successful return, and an error leaves
/// every kernel authority unchanged.
///
/// # Safety
/// `output` must point to aligned, writable, exclusively owned storage disjoint from the inputs.
/// It may be read as an initialized plan only after this function returns `Ok(())`.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) unsafe fn prepare_boot_pm_termination_into<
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
    const RESIDENT_PAGES: usize,
    const RESIDENT_ATTACHMENTS: usize,
    const INVOCATIONS: usize,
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
    invocations: &mut InvocationArena<INVOCATIONS>,
    memory_control: &mut MemoryControlAuthority,
    machine_facets: &mut BootMachineFacetAuthority,
    devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    resident: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    pm_process: ObjectRef,
    exit: ExitOperationId,
    cause: TerminationCause,
    actor: TerminationActor,
    status: u64,
    ready_failure_digest: Option<[u8; 32]>,
    output: *mut PreparedBootPmD90<THREADS, PUBLICATION_PERMITS, ENDPOINTS, WAIT_THREADS>,
) -> Result<(), BootPmTerminationError> {
    let child_cleanups = unsafe {
        core::ptr::addr_of_mut!((*output).replay).write(MaybeUninit::uninit());
        core::ptr::addr_of_mut!((*output).ledger).write(MaybeUninit::uninit());
        core::ptr::addr_of_mut!((*output).pm_exit).write(MaybeUninit::uninit());
        core::ptr::addr_of_mut!((*output).provider).write(MaybeUninit::uninit());
        core::ptr::addr_of_mut!((*output).waits).write(MaybeUninit::uninit());
        core::ptr::addr_of_mut!((*output).ordinary_children).write(MaybeUninit::uninit());
        let child_cleanups = core::ptr::addr_of_mut!((*output).child_cleanups)
            .cast::<Option<PreparedPmChildCleanup<PUBLICATION_PERMITS>>>();
        for root_index in 0..MAX_BOOT_ROOTS {
            child_cleanups.add(root_index).write(None);
        }
        child_cleanups
    };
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
        let (is_pm, is_mm) = ledger
            .root_is_pm_or_mm(pm_process)
            .map_err(BootPmTerminationError::AuthorityRejected)?;
        if !is_pm || is_mm {
            return Err(BootPmTerminationError::AuthorityRejected(
                KernelStatus::OperationDenied,
            ));
        }
        if recorded.exit != exit
            || recorded.cause != cause
            || recorded.actor != actor
            || recorded.status != status
        {
            return Err(BootPmTerminationError::AuthorityRejected(
                KernelStatus::AlreadyCompleted,
            ));
        }
        let lifecycle_fact = lifecycle
            .termination_fact(pm_process)
            .map_err(BootPmTerminationError::AuthorityRejected)?;
        if lifecycle_fact != recorded {
            return Err(BootPmTerminationError::AuthorityRejected(
                KernelStatus::StalePermit,
            ));
        }
        let (requires_ipc, ipc_complete) = lifecycle
            .preflight_boot_pm_exit_replay(recorded, endpoints.wait_core(), fault)
            .map_err(BootPmTerminationError::AuthorityRejected)?;
        let provider = endpoints
            .preflight_begin_provider_death(pm_process)
            .map_err(BootPmTerminationError::AuthorityRejected)?;
        admit_provider_closing(
            true,
            requires_ipc,
            ipc_complete,
            provider.disposition(),
            provider.matched_endpoint_count(),
            provider.newly_closing_count(),
        )
        .map_err(BootPmTerminationError::AuthorityRejected)?;
        if let Some(failure_digest) = ready_failure_digest {
            ledger
                .observe_root_ready_failure(pm_process, failure_digest)
                .map_err(BootPmTerminationError::LedgerRejected)?;
        }
        unsafe {
            core::ptr::addr_of_mut!((*output).replay).write(MaybeUninit::new(recorded));
            core::ptr::addr_of_mut!((*output).state).write(PreparedBootPmD90State::Replay);
        }
        return Ok(());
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
    unsafe { core::ptr::addr_of_mut!((*output).ledger).write(MaybeUninit::new(ledger_plan)) };
    let ledger_plan = unsafe { (*output).ledger.assume_init_ref() };
    let pm_root = ledger_plan.pm_root();
    let require_terminal_child_sources =
        ledger.phase() == crate::boot_generation_ledger::BootGenerationPhase::Unhealthy;
    let mut prepared_child_permits = [None; MAX_BOOT_ROOTS];

    for (root_index, root) in ledger_plan.unstarted_roots().iter().copied().enumerate() {
        if ledger_plan.completed_root_mask() & (1u16 << root_index) != 0 {
            if root.is_some() {
                return Err(BootPmTerminationError::LedgerRejected(
                    BootGenerationLedgerError::InvalidFailureFact,
                ));
            }
            continue;
        }
        let Some(root) = root else { continue };
        if require_terminal_child_sources {
            let source =
                root.permit_wait_source()
                    .ok_or(BootPmTerminationError::AuthorityRejected(
                        KernelStatus::OperationDenied,
                    ))?;
            endpoints
                .wait_core_mut()
                .preflight_destroy_terminal_source(source, START_PERMIT_READY_TERMINAL)
                .map_err(BootPmTerminationError::AuthorityRejected)?;
        }
        let prepared = lifecycle
            .prepare_boot_root_terminal_cleanup_from_ledger(root, pm_process)
            .map_err(BootPmTerminationError::AuthorityRejected)?;
        let (table_abort, start_failure) = match prepared {
            PreparedBootRootTerminalCleanup::Pending { table, failure } => {
                let lease_present = ledger
                    .root_view_lease_present(root)
                    .map_err(BootPmTerminationError::LedgerRejected)?;
                if !lease_present {
                    return Err(BootPmTerminationError::AuthorityRejected(
                        KernelStatus::StalePermit,
                    ));
                }
                (table, failure)
            }
            PreparedBootRootTerminalCleanup::AlreadyTerminal => {
                let termination = lifecycle
                    .termination_fact(root.process())
                    .map_err(BootPmTerminationError::AuthorityRejected)?;
                let lease_present = ledger
                    .root_view_lease_present(root)
                    .map_err(BootPmTerminationError::LedgerRejected)?;
                let recorded = ledger
                    .root_termination_fact(root.process())
                    .map_err(BootPmTerminationError::LedgerRejected)?;
                let address_space_ref = ObjectRef::new(
                    HandleType::AddressSpace,
                    root.address_space().slot,
                    root.address_space().generation,
                )
                .ok_or(BootPmTerminationError::AuthorityRejected(
                    KernelStatus::InvalidDescriptor,
                ))?;
                if lease_present
                    || recorded != Some(termination)
                    || termination.cause != TerminationCause::StartFailed
                    || termination.lifecycle_epoch != root.lifecycle_epoch()
                    || termination.address_space != Some(root.address_space())
                    || termination.context != Some(root.context())
                    || lifecycle.address_space_phase(address_space_ref)
                        != Ok(crate::lifecycle::AddressSpacePhase::DetachedAwaitingScrub)
                {
                    return Err(BootPmTerminationError::AuthorityRejected(
                        KernelStatus::StalePermit,
                    ));
                }
                continue;
            }
            PreparedBootRootTerminalCleanup::AlreadyCompleted(completion) => {
                let lease_present = ledger
                    .root_view_lease_present(root)
                    .map_err(BootPmTerminationError::LedgerRejected)?;
                let recorded = ledger
                    .root_termination_fact(root.process())
                    .map_err(BootPmTerminationError::LedgerRejected)?;
                if lease_present
                    || recorded != Some(completion.termination)
                    || completion.termination.process != root.process()
                    || completion.termination.cause != TerminationCause::StartFailed
                    || completion.termination.lifecycle_epoch != root.lifecycle_epoch()
                    || completion.termination.address_space != Some(root.address_space())
                    || completion.termination.context != Some(root.context())
                {
                    return Err(BootPmTerminationError::AuthorityRejected(
                        KernelStatus::StalePermit,
                    ));
                }
                continue;
            }
        };
        let lease = ledger
            .preflight_terminal_root_view_lease(root)
            .map_err(BootPmTerminationError::LedgerRejected)?;
        let detach = lifecycle
            .preflight_boot_unpublished_detach(root, lease, fault, resident)
            .map_err(BootPmTerminationError::AuthorityRejected)?;
        let fault_rollback = fault
            .prepare_unpublished_fault_rollback(lease)
            .map_err(BootPmTerminationError::AuthorityRejected)?;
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
                shared::kernel_abi::HandleType::AuditStream => {
                    invocations
                        .preflight_audit_unpublished_return(object)
                        .map_err(BootPmTerminationError::AuthorityRejected)?;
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
                        && endpoints.publication(record.endpoint)
                            == Err(KernelStatus::OperationDenied)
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
        unsafe {
            child_cleanups
                .add(root_index)
                .write(Some(PreparedPmChildCleanup {
                    root,
                    detach,
                    fault_rollback,
                    table_abort,
                    start_failure,
                    publication_records,
                    publication_record_count,
                    handoff_abort,
                    memory_control_abort,
                }))
        };
    }

    // This storage is read only after the complete ordinary preflight succeeds. Replay
    // returns above without inspecting it, just like the other Fresh-only proof slots.
    let ordinary_output = core::ptr::addr_of_mut!((*output).ordinary_children)
        .cast::<PreparedOrdinaryPmPreparedChildren>();
    lifecycle.preflight_ordinary_pm_prepared_children_into(
        pm_process, endpoints.wait_core(), ordinary_output,
    ).map_err(BootPmTerminationError::AuthorityRejected)?;
    let ordinary_children = &*ordinary_output;
    preflight_pm_ordinary_retained_owners(lifecycle, memory_control, ordinary_children)
        .map_err(BootPmTerminationError::AuthorityRejected)?;
    let pm_exit = lifecycle
        .preflight_boot_pm_exit_with_prepared_ordinary(
            pm_root,
            &prepared_child_permits,
            ordinary_children,
            exit,
            cause,
            actor,
            status,
            endpoints.wait_core_mut(),
            fault,
        )
        .map_err(BootPmTerminationError::AuthorityRejected)?;
    let provider = endpoints
        .preflight_begin_provider_death(pm_process)
        .map_err(BootPmTerminationError::AuthorityRejected)?;
    admit_provider_closing(
        false,
        pm_exit.requires_ipc_reclaim(),
        false,
        provider.disposition(),
        provider.matched_endpoint_count(),
        provider.newly_closing_count(),
    )
    .map_err(BootPmTerminationError::AuthorityRejected)?;
    ledger
        .preflight_retained_terminal_permit_sources(endpoints.wait_core())
        .map_err(BootPmTerminationError::LedgerRejected)?;
    let (ledger_events, ledger_event_count) = ledger_plan.readiness_events();
    let event_count = ledger_event_count
        .checked_add(provider.destroy_events().len())
        .and_then(|count| count.checked_add(ordinary_children.len()))
        .filter(|count| *count <= BOOT_ROOT_D90_WAIT_EVENTS)
        .ok_or(BootPmTerminationError::AuthorityRejected(
            KernelStatus::ResourceExhausted,
        ))?;
    let mut events = [WaitEvent::DestroySource {
        source: WaitSourceId {
            slot: u32::MAX,
            generation: 0,
        },
    }; BOOT_ROOT_D90_WAIT_EVENTS];
    events[..ledger_event_count].copy_from_slice(&ledger_events[..ledger_event_count]);
    for (index, event) in provider.destroy_events().enumerate() {
        events[ledger_event_count + index] = event;
    }
    let ordinary_event_start = ledger_event_count + provider.destroy_events().len();
    for (index, event) in ordinary_children.events().enumerate() {
        events[ordinary_event_start + index] = event;
    }
    let waits = endpoints
        .wait_core()
        .preflight_wait_event_batch_after_prepared_freeze(
            &events[..event_count],
            pm_exit.wait_freeze(),
        )
        .map_err(BootPmTerminationError::AuthorityRejected)?;
    unsafe {
        core::ptr::addr_of_mut!((*output).pm_exit).write(MaybeUninit::new(pm_exit));
        core::ptr::addr_of_mut!((*output).provider).write(MaybeUninit::new(provider));
        core::ptr::addr_of_mut!((*output).waits).write(MaybeUninit::new(waits));
        core::ptr::addr_of_mut!((*output).state).write(PreparedBootPmD90State::Fresh);
    }
    Ok(())
}

/// Infallible PM D90 tail. Every fallible lookup and authority check is owned by
/// `prepare_boot_pm_termination_into`; this consumes only the exact saved child, lifecycle and
/// ledger proofs under the caller's unchanged mutation gate.
///
/// # Safety
/// `prepared` must point to an exclusively owned plan from a successful prepare against these
/// authorities. The same mutation gate must exclude changes between prepare and this sole commit.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) unsafe fn commit_boot_pm_termination_in_place<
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
    O: ObjectAccess,
    const RESIDENT_PAGES: usize,
    const RESIDENT_ATTACHMENTS: usize,
    const INVOCATIONS: usize,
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
    invocations: &mut InvocationArena<INVOCATIONS>,
    memory_control: &mut MemoryControlAuthority,
    machine_facets: &mut BootMachineFacetAuthority,
    objects: &mut O,
    fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    resident: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    prepared: *mut PreparedBootPmD90<THREADS, PUBLICATION_PERMITS, ENDPOINTS, WAIT_THREADS>,
) -> BootGenerationWaitCommit<TerminationFact, WAIT_THREADS> {
    let prepared = unsafe { &mut *prepared };
    match prepared.state {
        PreparedBootPmD90State::Replay => {
            prepared.state = PreparedBootPmD90State::Consumed;
            let recorded = unsafe { *prepared.replay.assume_init_ref() };
            return BootGenerationWaitCommit::new(recorded, WakeBatch::new());
        }
        PreparedBootPmD90State::Fresh => {
            prepared.state = PreparedBootPmD90State::Consumed;
        }
        PreparedBootPmD90State::Consumed => panic!("boot PM termination plan already consumed"),
    }

    // Revalidate the newly joined provider and Wait proofs before child cleanup can mutate
    // any authority. The caller retains the same mutation gate through the whole tail.
    ledger
        .revalidate_pm_termination_selection(unsafe { prepared.ledger.assume_init_ref() })
        .expect("PM D90 completed-root selection must remain exact before child cleanup");
    let ordinary_children = unsafe { prepared.ordinary_children.assume_init_ref() };
    let pm_process = unsafe { prepared.ledger.assume_init_ref() }.pm_root().process();
    lifecycle.revalidate_ordinary_pm_prepared_children(
        ordinary_children, pm_process, endpoints.wait_core(),
    ).expect("PM D90 retains every ordinary target and permit/source/snapshot binding");
    preflight_pm_ordinary_retained_owners(lifecycle, memory_control, ordinary_children)
        .expect("PM D90 retains the original MC/AS captured lineage before any effect");
    endpoints
        .revalidate_begin_provider_death(unsafe { prepared.provider.assume_init_ref() })
        .expect("PM D90 provider proof must remain exact before child cleanup");
    endpoints
        .wait_core()
        .revalidate_wait_event_batch_after_prepared_freeze(
            unsafe { prepared.waits.assume_init_ref() },
            unsafe { prepared.pm_exit.assume_init_ref() }.wait_freeze(),
        )
        .expect("PM D90 joint Wait proof must remain exact before child cleanup");

    // Close route/receive publication before child table aborts return their PM client
    // references. The Closing token owns the pre-cleanup reference snapshot; committing it
    // afterward would overwrite or reject those legitimate decrements. Closing retains its
    // kernel reference and FIFO, so releasing child clients cannot destroy the endpoint.
    // The WaitSource remains untouched until PM freeze and the joint Wait commit below.
    endpoints.commit_begin_provider_death_state_only_in_place(unsafe {
        prepared.provider.assume_init_mut()
    });

    // Restore the original ordinary source escrow and release delegated target references
    // before PM freeze records attachments. Draft and physical custody remain outstanding;
    // Boot controls are still handled by their original producer cleanup below.
    {
        let mut router = crate::boot_memory_handoff::BootObjectRouter::new_runtime_with_memory_control(
            objects, handoff, memory_control, machine_facets);
        lifecycle.commit_ordinary_pm_prepared_children(ordinary_children,
            &mut endpoints.namespace_objects(&mut router));
    }

    let mut child_terminations = [None; MAX_BOOT_ROOTS];
    // Every child Endpoint is proven Unpublished. Such an Endpoint cannot resolve its WaitSource
    // to a process, so zero-reference destruction cannot alter the preflighted PM Wait binding.
    // In an already-Unhealthy generation, child source terminal facts were fixed by the first
    // failure; this pass consumes only the saved local cleanup proofs.
    for (root_index, cleanup) in prepared.child_cleanups.iter_mut().enumerate() {
        let Some(cleanup) = cleanup.take() else {
            continue;
        };
        lifecycle.commit_boot_unpublished_detach(cleanup.detach, resident);
        ledger.commit_terminal_root_fault_rollback(cleanup.root, cleanup.fault_rollback, fault);
        for record in cleanup.publication_records[..cleanup.publication_record_count]
            .iter()
            .flatten()
            .copied()
        {
            publication_permits.commit_abort_prepared(record.permit, record.generation);
        }
        {
            let mut router = BootObjectRouter::new_with_audit(
                endpoints,
                handoff,
                memory_control,
                machine_facets,
                Some(&mut *objects),
                invocations,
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
    let pm_exit = unsafe { prepared.pm_exit.assume_init_read() };
    let termination =
        lifecycle.commit_boot_pm_exit_with_waits(pm_exit, endpoints.wait_core_mut(), fault);
    // The saved canonical batch is now applied after the exact PM freeze.
    let waits = unsafe { prepared.waits.assume_init_mut() };
    endpoints
        .wait_core_mut()
        .commit_wait_event_batch_in_place(waits);
    let wakes = *waits.wakes();
    let ledger_plan = unsafe { prepared.ledger.assume_init_read() };
    ledger.commit_pm_termination_state_only(ledger_plan, termination, child_terminations);
    BootGenerationWaitCommit::new(termination, wakes)
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[cfg(test)]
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
    const RESIDENT_PAGES: usize,
    const RESIDENT_ATTACHMENTS: usize,
    const INVOCATIONS: usize,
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
    invocations: &mut InvocationArena<INVOCATIONS>,
    memory_control: &mut MemoryControlAuthority,
    machine_facets: &mut BootMachineFacetAuthority,
    devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    resident: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    pm_process: ObjectRef,
    exit: ExitOperationId,
    cause: TerminationCause,
    actor: TerminationActor,
    status: u64,
    ready_failure_digest: Option<[u8; 32]>,
) -> Result<BootGenerationWaitCommit<TerminationFact, WAIT_THREADS>, BootPmTerminationError> {
    let mut prepared = MaybeUninit::<
        PreparedBootPmD90<THREADS, PUBLICATION_PERMITS, ENDPOINTS, WAIT_THREADS>,
    >::uninit();
    unsafe {
        prepare_boot_pm_termination_into(
            ledger,
            lifecycle,
            endpoints,
            publication_permits,
            handoff,
            invocations,
            memory_control,
            machine_facets,
            devices,
            fault,
            resident,
            pm_process,
            exit,
            cause,
            actor,
            status,
            ready_failure_digest,
            prepared.as_mut_ptr(),
        )?;
        Ok(commit_boot_pm_termination_in_place(
            ledger,
            lifecycle,
            endpoints,
            publication_permits,
            handoff,
            invocations,
            memory_control,
            machine_facets,
            devices,
            fault,
            resident,
            prepared.as_mut_ptr(),
        ))
    }
}

/// Short-lived, move-only proof for one ledger-selected non-PM SYSTEM-root D90 transaction.  It joins
/// the generation fact, lifecycle/fault freeze, provider closing and the strict WaitEvent preview
/// without creating a persistent phase, journal or authority.
#[must_use = "an ordinary boot-root D90 plan must commit under the same outer mutation gate"]
pub(crate) struct PreparedBootRootD90<
    const THREADS: usize,
    const ENDPOINTS: usize,
    const WAIT_THREADS: usize,
> {
    ledger: PreparedBootRootTermination,
    lifecycle: PreparedD90ExitFreeze<0, THREADS>,
    provider: PreparedProviderClosingBatch<ENDPOINTS>,
    waits: PreparedWaitEventBatch<WAIT_THREADS, BOOT_ROOT_D90_WAIT_EVENTS>,
}

#[cfg(any(test, feature = "formal-c3", feature = "formal-m1"))]
const ORDINARY_D90_SCHEDULER_TOKEN_BYTES: usize = 64;
/// Live-token phase A: all read-only proofs coexist before the first D90 mutation.  This is a
/// phase profile only; the release trap frame/depth gate accounts for the remaining call chain.
#[cfg(any(test, feature = "formal-c3", feature = "formal-m1"))]
pub(crate) const ORDINARY_D90_TERMINAL_TOKEN_SET_BYTES: usize =
    core::mem::size_of::<PreparedBootRootD90<32, MAX_BOOT_ROOTS, 32>>()
        + core::mem::size_of::<crate::formal_runtime::PreparedFormalTerminalPublication>()
        + core::mem::size_of::<crate::formal_runtime::PreparedFormalOrdinaryTerminalAddressSpace>()
        + core::mem::size_of::<crate::lifecycle::FormalFirstVuExecution>()
        + core::mem::size_of::<crate::formal_runtime::NativeTrapFrame>()
        + core::mem::size_of::<u64>()
        + ORDINARY_D90_SCHEDULER_TOKEN_BYTES;
/// Live-token phase B: after D90 is consumed, its compact committed fact/wake result coexists
/// with the formal publication and the final address-space proof.
#[cfg(any(test, feature = "formal-c3", feature = "formal-m1"))]
pub(crate) const ORDINARY_D90_COMMIT_PHASE_BYTES: usize =
    core::mem::size_of::<BootGenerationWaitCommit<TerminationFact, 32>>()
        + core::mem::size_of::<crate::formal_runtime::PreparedFormalTerminalPublication>()
        + core::mem::size_of::<crate::formal_runtime::PreparedFormalOrdinaryTerminalAddressSpace>()
        + ORDINARY_D90_SCHEDULER_TOKEN_BYTES;
#[cfg(any(test, feature = "formal-c3", feature = "formal-m1"))]
const _: () = {
    assert!(
        ORDINARY_D90_TERMINAL_TOKEN_SET_BYTES
            <= crate::formal_runtime::FORMAL_IPC_LIVE_TOKEN_LIMIT_BYTES
    );
    assert!(
        ORDINARY_D90_COMMIT_PHASE_BYTES <= crate::formal_runtime::FORMAL_IPC_LIVE_TOKEN_LIMIT_BYTES
    );
};

impl<const THREADS: usize, const ENDPOINTS: usize, const WAIT_THREADS: usize>
    PreparedBootRootD90<THREADS, ENDPOINTS, WAIT_THREADS>
{
    pub(crate) const fn root(&self) -> BootRootStartPlan {
        self.ledger.root()
    }

    pub(crate) const fn root_ref(&self) -> &BootRootStartPlan {
        self.ledger.root_ref()
    }

    pub(crate) fn threads(&self) -> &[ThreadKey] {
        self.lifecycle.threads()
    }

    pub(crate) const fn wait_preview(&self) -> &WakeBatch<WAIT_THREADS> {
        self.waits.wakes()
    }

    /// Exact WaitCore wake batch captured after the lifecycle freeze and provider-closing
    /// preview. The outer formal terminal composite must compare this batch before it prepares
    /// its own future-wake publication.
    pub(crate) const fn wait_event_batch(
        &self,
    ) -> &PreparedWaitEventBatch<WAIT_THREADS, BOOT_ROOT_D90_WAIT_EVENTS> {
        &self.waits
    }

    pub(crate) fn expected_fact(&self) -> TerminationFact {
        self.lifecycle.expected_termination_fact()
    }

    pub(crate) fn expected_fact_ref(&self) -> &TerminationFact {
        self.lifecycle.expected_termination_fact_ref()
    }

    pub(crate) fn fresh_fact_ref(&self) -> Option<&TerminationFact> {
        self.lifecycle.fresh_termination_fact_ref()
    }

    pub(crate) fn is_replay(&self) -> bool {
        self.lifecycle.is_replay()
    }
}

fn admit_provider_closing(
    replay: bool,
    requires_ipc_reclaim: bool,
    ipc_reclaim_complete: bool,
    disposition: ProviderClosingBatchDisposition,
    matched_endpoint_count: usize,
    newly_closing_count: usize,
) -> Result<(), KernelStatus> {
    use ProviderClosingBatchDisposition::{AlreadyClosing, Fresh, NoEndpoints};

    let accepted = match (
        replay,
        requires_ipc_reclaim,
        ipc_reclaim_complete,
        disposition,
    ) {
        (false, false, false, NoEndpoints)
        | (false, true, false, Fresh)
        | (true, false, false, NoEndpoints)
        | (true, true, false, AlreadyClosing)
        | (true, true, true, AlreadyClosing | NoEndpoints) => true,
        _ => false,
    };
    let exact_shape = match disposition {
        NoEndpoints => matched_endpoint_count == 0 && newly_closing_count == 0,
        Fresh => matched_endpoint_count != 0 && newly_closing_count == matched_endpoint_count,
        AlreadyClosing => matched_endpoint_count != 0 && newly_closing_count == 0,
    };
    if !accepted || !exact_shape {
        return Err(KernelStatus::WrongState);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn prepare_started_boot_root_d90_core<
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
>(
    ledger: &BootGenerationLedger,
    lifecycle: &StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    endpoints: &EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    ledger_plan: PreparedBootRootTermination,
    exit: ExitOperationId,
    cause: TerminationCause,
    actor: TerminationActor,
    status: u64,
    #[cfg(feature = "c4-memory-import")] source_coverage: Option<crate::objects::SourceD90Coverage>,
) -> Result<PreparedBootRootD90<THREADS, ENDPOINTS, WAIT_THREADS>, BootRootExitError> {
    let lifecycle_plan = lifecycle
        .prepare_boot_root_d90_exit_freeze_without_child_abort(
            ledger_plan.root(),
            exit,
            cause,
            actor,
            status,
            fault,
            endpoints.wait_core(),
            #[cfg(feature = "c4-memory-import")]
            source_coverage,
        )
        .map_err(BootRootExitError::AuthorityRejected)?;

    let replay = match (
        ledger_plan.replay_termination(),
        lifecycle_plan.replay_termination_fact(),
    ) {
        (None, None) => false,
        (Some(ledger_fact), Some(lifecycle_fact)) if ledger_fact == lifecycle_fact => true,
        _ => {
            return Err(BootRootExitError::AuthorityRejected(
                KernelStatus::StalePermit,
            ));
        }
    };
    let expected = lifecycle_plan.expected_termination_fact();
    ledger
        .revalidate_root_termination_commit(&ledger_plan, expected)
        .map_err(BootRootExitError::LedgerRejected)?;
    let provider = endpoints
        .preflight_begin_provider_death(ledger_plan.root().process())
        .map_err(BootRootExitError::AuthorityRejected)?;
    admit_provider_closing(
        replay,
        lifecycle_plan.requires_ipc_reclaim(),
        lifecycle_plan.ipc_reclaim_complete(),
        provider.disposition(),
        provider.matched_endpoint_count(),
        provider.newly_closing_count(),
    )
    .map_err(BootRootExitError::AuthorityRejected)?;

    ledger
        .preflight_retained_terminal_permit_sources(endpoints.wait_core())
        .map_err(BootRootExitError::LedgerRejected)?;
    let (ledger_events, ledger_event_count) = ledger_plan.readiness_events();
    let provider_event_count = provider.destroy_events().len();
    let event_count = ledger_event_count.checked_add(provider_event_count).ok_or(
        BootRootExitError::AuthorityRejected(KernelStatus::ResourceExhausted),
    )?;
    if event_count > BOOT_ROOT_D90_WAIT_EVENTS {
        return Err(BootRootExitError::AuthorityRejected(
            KernelStatus::ResourceExhausted,
        ));
    }
    let mut events = [WaitEvent::DestroySource {
        source: WaitSourceId {
            slot: u32::MAX,
            generation: 0,
        },
    }; BOOT_ROOT_D90_WAIT_EVENTS];
    events[..ledger_event_count].copy_from_slice(&ledger_events[..ledger_event_count]);
    for (index, event) in provider.destroy_events().enumerate() {
        events[ledger_event_count + index] = event;
    }
    let waits = endpoints
        .wait_core()
        .preflight_wait_event_batch_after_prepared_freeze(
            &events[..event_count],
            lifecycle_plan.wait_freeze(),
        )
        .map_err(BootRootExitError::AuthorityRejected)?;

    Ok(PreparedBootRootD90 {
        ledger: ledger_plan,
        lifecycle: lifecycle_plan,
        provider,
        waits,
    })
}

/// Direct-output form of the ordinary D90 preflight. Each proof is written to the caller-owned
/// slot as soon as its own preflight completes; after `Empty -> Writing`, an error is terminal and
/// the partially initialized slot must never be observed or retried.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) unsafe fn prepare_ordinary_boot_root_d90_core_into<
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
>(
    ledger: &BootGenerationLedger,
    lifecycle: &StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    endpoints: &EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    ledger_plan: &PreparedBootRootTermination,
    exit: ExitOperationId,
    cause: TerminationCause,
    actor: TerminationActor,
    status: u64,
    output: *mut PreparedBootRootD90<THREADS, ENDPOINTS, WAIT_THREADS>,
) -> Result<(), BootRootExitError> {
    let ledger_ref = ledger_plan;
    let lifecycle_slot = core::ptr::addr_of_mut!((*output).lifecycle);
    unsafe {
        lifecycle.prepare_d90_exit_freeze_without_child_abort_into(
            fault,
            ledger_ref.root().process(),
            exit,
            cause,
            actor,
            status,
            endpoints.wait_core(),
            lifecycle_slot,
        )
    }
    .map_err(BootRootExitError::AuthorityRejected)?;
    let lifecycle_ref = &*lifecycle_slot;
    let replay = match (
        ledger_ref.replay_termination(),
        lifecycle_ref.replay_termination_fact(),
    ) {
        (None, None) => false,
        (Some(ledger_fact), Some(lifecycle_fact)) if ledger_fact == lifecycle_fact => true,
        _ => {
            return Err(BootRootExitError::AuthorityRejected(
                KernelStatus::StalePermit,
            ));
        }
    };
    let expected = lifecycle_ref.expected_termination_fact_ref();
    ledger
        .revalidate_root_termination_commit_ref(ledger_ref, expected)
        .map_err(BootRootExitError::LedgerRejected)?;
    let provider_slot = core::ptr::addr_of_mut!((*output).provider);
    unsafe {
        endpoints.preflight_begin_provider_death_into(ledger_ref.root().process(), provider_slot)
    }
    .map_err(BootRootExitError::AuthorityRejected)?;
    let provider_ref = &*provider_slot;
    admit_provider_closing(
        replay,
        lifecycle_ref.requires_ipc_reclaim(),
        lifecycle_ref.ipc_reclaim_complete(),
        provider_ref.disposition(),
        provider_ref.matched_endpoint_count(),
        provider_ref.newly_closing_count(),
    )
    .map_err(BootRootExitError::AuthorityRejected)?;
    ledger
        .preflight_retained_terminal_permit_sources(endpoints.wait_core())
        .map_err(BootRootExitError::LedgerRejected)?;
    let (ledger_events, ledger_event_count) = ledger_ref.readiness_events();
    let provider_event_count = provider_ref.destroy_events().len();
    let event_count = ledger_event_count.checked_add(provider_event_count).ok_or(
        BootRootExitError::AuthorityRejected(KernelStatus::ResourceExhausted),
    )?;
    if event_count > BOOT_ROOT_D90_WAIT_EVENTS {
        return Err(BootRootExitError::AuthorityRejected(
            KernelStatus::ResourceExhausted,
        ));
    }
    let mut events = [WaitEvent::DestroySource {
        source: WaitSourceId {
            slot: u32::MAX,
            generation: 0,
        },
    }; BOOT_ROOT_D90_WAIT_EVENTS];
    events[..ledger_event_count].copy_from_slice(&ledger_events[..ledger_event_count]);
    for (index, event) in provider_ref.destroy_events().enumerate() {
        events[ledger_event_count + index] = event;
    }
    let waits_slot = core::ptr::addr_of_mut!((*output).waits);
    unsafe {
        endpoints
            .wait_core()
            .preflight_wait_event_batch_after_prepared_freeze_into(
                &events[..event_count],
                lifecycle_ref.wait_freeze(),
                waits_slot,
            )
    }
    .map_err(BootRootExitError::AuthorityRejected)?;
    Ok(())
}

/// Prepare ProcessExitDeclare or a synchronous-fatal loss for an ordinary started SYSTEM root.
/// PM and SYSTEM MM are rejected by the ledger admission and retain their wider coordinators.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn prepare_ordinary_boot_root_exit_d90<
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
>(
    ledger: &BootGenerationLedger,
    lifecycle: &StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    endpoints: &EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    process: ObjectRef,
    exit: ExitOperationId,
    cause: TerminationCause,
    actor: TerminationActor,
    status: u64,
) -> Result<PreparedBootRootD90<THREADS, ENDPOINTS, WAIT_THREADS>, BootRootExitError> {
    if matches!(
        cause,
        TerminationCause::StartFailed | TerminationCause::InitializationFailed
    ) {
        return Err(BootRootExitError::AuthorityRejected(
            KernelStatus::InvalidDescriptor,
        ));
    }
    let ledger_plan = ledger
        .preflight_root_loss_state(process)
        .map_err(BootRootExitError::LedgerRejected)?;
    prepare_started_boot_root_d90_core(
        ledger,
        lifecycle,
        endpoints,
        fault,
        ledger_plan,
        exit,
        cause,
        actor,
        status,
        #[cfg(feature = "c4-memory-import")]
        None,
    )
}

/// Prepare ordinary BootRoot `BootRootReadyFailed`.  Fresh admission derives its identity from
/// the current Live StartFact; replay instead proves the retained failure receipt and exact D90
/// fact, so a lost reply still replays the canonical ObserveTerminalSnapshot events.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn prepare_ordinary_boot_root_ready_failed_d90<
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
>(
    ledger: &BootGenerationLedger,
    lifecycle: &StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    endpoints: &EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    process: ObjectRef,
    exit: ExitOperationId,
    status: u32,
    failure_digest: [u8; 32],
) -> Result<PreparedBootRootD90<THREADS, ENDPOINTS, WAIT_THREADS>, BootRootExitError> {
    let ledger_plan = if ledger
        .root_termination_fact(process)
        .map_err(BootRootExitError::LedgerRejected)?
        .is_some()
    {
        ledger
            .preflight_root_ready_failure_replay(process, failure_digest)
            .map_err(BootRootExitError::LedgerRejected)?
    } else {
        let caller = lifecycle
            .preflight_boot_root_ready(process)
            .map_err(BootRootExitError::AuthorityRejected)?;
        ledger
            .preflight_root_ready_failure_state(caller, failure_digest)
            .map_err(BootRootExitError::LedgerRejected)?
    };
    prepare_started_boot_root_d90_core(
        ledger,
        lifecycle,
        endpoints,
        fault,
        ledger_plan,
        exit,
        TerminationCause::InitializationFailed,
        TerminationActor::ProcessSelf,
        u64::from(status),
        #[cfg(feature = "c4-memory-import")]
        None,
    )
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) unsafe fn prepare_ordinary_boot_root_exit_d90_into<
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
>(
    ledger: &BootGenerationLedger,
    lifecycle: &StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    endpoints: &EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    process: ObjectRef,
    exit: ExitOperationId,
    cause: TerminationCause,
    actor: TerminationActor,
    status: u64,
    output: *mut PreparedBootRootD90<THREADS, ENDPOINTS, WAIT_THREADS>,
) -> Result<(), BootRootExitError> {
    if matches!(
        cause,
        TerminationCause::StartFailed | TerminationCause::InitializationFailed
    ) {
        return Err(BootRootExitError::AuthorityRejected(
            KernelStatus::InvalidDescriptor,
        ));
    }
    let ledger_slot = core::ptr::addr_of_mut!((*output).ledger);
    unsafe { ledger.preflight_root_loss_state_into(process, ledger_slot) }
        .map_err(BootRootExitError::LedgerRejected)?;
    let ledger_ref = &*ledger_slot;
    prepare_ordinary_boot_root_d90_core_into(
        ledger, lifecycle, endpoints, fault, ledger_ref, exit, cause, actor, status, output,
    )
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) unsafe fn prepare_ordinary_boot_root_ready_failed_d90_into<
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
>(
    ledger: &BootGenerationLedger,
    lifecycle: &StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    endpoints: &EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    process: ObjectRef,
    exit: ExitOperationId,
    status: u32,
    failure_digest: [u8; 32],
    output: *mut PreparedBootRootD90<THREADS, ENDPOINTS, WAIT_THREADS>,
) -> Result<(), BootRootExitError> {
    let has_termination = if ledger
        .root_has_termination_fact(process)
        .map_err(BootRootExitError::LedgerRejected)?
    {
        true
    } else {
        false
    };
    let ledger_slot = core::ptr::addr_of_mut!((*output).ledger);
    if has_termination {
        ledger
            .preflight_root_ready_failure_replay_into(process, failure_digest, ledger_slot)
            .map_err(BootRootExitError::LedgerRejected)?;
    } else {
        let caller = lifecycle
            .preflight_boot_root_ready(process)
            .map_err(BootRootExitError::AuthorityRejected)?;
        ledger
            .preflight_root_ready_failure_state_into(caller, failure_digest, ledger_slot)
            .map_err(BootRootExitError::LedgerRejected)?;
    }
    let ledger_ref = &*ledger_slot;
    prepare_ordinary_boot_root_d90_core_into(
        ledger,
        lifecycle,
        endpoints,
        fault,
        ledger_ref,
        exit,
        TerminationCause::InitializationFailed,
        TerminationActor::ProcessSelf,
        u64::from(status),
        output,
    )
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn revalidate_ordinary_boot_root_d90<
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
>(
    ledger: &BootGenerationLedger,
    lifecycle: &StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    endpoints: &EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    prepared: &PreparedBootRootD90<THREADS, ENDPOINTS, WAIT_THREADS>,
) -> Result<(), BootRootExitError> {
    ledger
        .revalidate_root_termination_commit(&prepared.ledger, prepared.expected_fact())
        .map_err(BootRootExitError::LedgerRejected)?;
    lifecycle
        .revalidate_d90_exit_freeze_without_child_abort(
            fault,
            &prepared.lifecycle,
            endpoints.wait_core(),
        )
        .map_err(BootRootExitError::AuthorityRejected)?;
    endpoints
        .revalidate_begin_provider_death(&prepared.provider)
        .map_err(BootRootExitError::AuthorityRejected)?;
    endpoints
        .wait_core()
        .revalidate_wait_event_batch_after_prepared_freeze(
            &prepared.waits,
            prepared.lifecycle.wait_freeze(),
        )
        .map_err(BootRootExitError::AuthorityRejected)
}

/// Commit a fully revalidated non-PM root D90 plan.  Every operation after the first mutation
/// is mechanical and infallible: lifecycle/fault/wait freeze, provider metadata Closing, the
/// canonical event batch, then the generation fact.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn commit_prevalidated_ordinary_boot_root_d90<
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
    fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    prepared: PreparedBootRootD90<THREADS, ENDPOINTS, WAIT_THREADS>,
) -> BootGenerationWaitCommit<TerminationFact, WAIT_THREADS> {
    let expected = prepared.expected_fact();
    let expected_wakes = *prepared.wait_preview();
    let PreparedBootRootD90 {
        ledger: ledger_plan,
        lifecycle: lifecycle_plan,
        provider,
        waits,
    } = prepared;

    let termination = lifecycle.commit_d90_exit_freeze_without_child_abort(
        fault,
        lifecycle_plan,
        endpoints.wait_core_mut(),
    );
    assert_eq!(termination, expected);
    endpoints.commit_begin_provider_death_state_only(provider);
    let wakes = endpoints.wait_core_mut().commit_wait_event_batch(waits);
    assert_eq!(wakes, expected_wakes);
    ledger.commit_prevalidated_root_termination_state(ledger_plan, termination);
    BootGenerationWaitCommit::new(termination, wakes)
}

/// In-place counterpart for the formal terminal continuation.  Only the individual linear
/// proofs are moved out of the fixed scratch slot; the aggregate D90 plan never returns through
/// the post-switch call chain.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) unsafe fn commit_prevalidated_ordinary_boot_root_d90_in_place<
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
    fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    prepared: *mut PreparedBootRootD90<THREADS, ENDPOINTS, WAIT_THREADS>,
) {
    let prepared_ref = unsafe { &mut *prepared };
    prepared_ref.ledger.assert_unconsumed(ledger);
    lifecycle.commit_d90_exit_freeze_without_child_abort_in_place(
        fault,
        &mut prepared_ref.lifecycle,
        endpoints.wait_core_mut(),
    );
    endpoints.commit_begin_provider_death_state_only_in_place(&mut prepared_ref.provider);
    endpoints
        .wait_core_mut()
        .commit_wait_event_batch_in_place(&mut prepared_ref.waits);
    let ledger_plan = &mut prepared_ref.ledger;
    let lifecycle_plan = &prepared_ref.lifecycle;
    let expected = if lifecycle_plan.is_replay() {
        None
    } else {
        Some(
            lifecycle_plan
                .fresh_termination_fact_ref()
                .expect("fresh D90 fact"),
        )
    };
    ledger.commit_prevalidated_root_termination_state_in_place(ledger_plan, expected);
}

/// Revalidate then consume an ordinary-root D90 plan. The returned commit is mechanical; all
/// fallible observations happen before this function delegates to the prevalidated tail.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn commit_ordinary_boot_root_d90<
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
    fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    prepared: PreparedBootRootD90<THREADS, ENDPOINTS, WAIT_THREADS>,
) -> Result<BootGenerationWaitCommit<TerminationFact, WAIT_THREADS>, BootRootExitError> {
    revalidate_ordinary_boot_root_d90(ledger, lifecycle, endpoints, fault, &prepared)?;
    Ok(commit_prevalidated_ordinary_boot_root_d90(
        ledger, lifecycle, endpoints, fault, prepared,
    ))
}

/// Sequential (non-`PreparedBootRootD90`) generation-aware D90 for one already-started non-PM
/// BootRoot, used by the live production runtime path in `production_runtime`; host fixtures
/// and tests share it. The caller provides no role, root index or generation: the ledger derives
/// the root from the exact Process object, lifecycle rechecks the consumed start identity, and
/// both commits remain under one outer mutation gate.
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
    // The ordinary selector applies to replay too; PM/MM must retain their wider proof gates.
    let ledger_plan = ledger
        .preflight_root_loss_with_wait(process, waits)
        .map_err(BootRootExitError::LedgerRejected)?;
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
    let lifecycle_plan = lifecycle
        .preflight_boot_root_exit_with_waits(ledger_plan.root(), exit, cause, actor, status, waits)
        .map_err(BootRootExitError::AuthorityRejected)?;
    let termination = lifecycle.commit_boot_root_exit_with_waits(lifecycle_plan, objects, waits);
    let (_, wakes) = ledger
        .commit_root_termination_with_wait(ledger_plan, termination, waits)
        .into_parts();
    Ok(BootGenerationWaitCommit::new(termination, wakes))
}

/// MM D90 retains its exact Ready or pre-Ready control graph until later typed resource closure.
/// The common non-PM root proof owns fault/lifecycle freeze, Endpoint Closing and the wait batch;
/// only the MM selector may combine it with this revocation proof.
#[must_use = "MM D90 must commit in the same kernel mutation gate"]
pub(crate) struct PreparedBootMmD90<
    const THREADS: usize,
    const ENDPOINTS: usize,
    const WAIT_THREADS: usize,
> {
    root: PreparedBootRootD90<THREADS, ENDPOINTS, WAIT_THREADS>,
    control: PreparedMmControlD90,
}

impl<const THREADS: usize, const ENDPOINTS: usize, const WAIT_THREADS: usize>
    PreparedBootMmD90<THREADS, ENDPOINTS, WAIT_THREADS>
{
    pub(crate) const fn root_plan(&self) -> &PreparedBootRootD90<THREADS, ENDPOINTS, WAIT_THREADS> {
        &self.root
    }

    pub(crate) const fn is_pre_ready(&self) -> bool {
        matches!(&self.control, PreparedMmControlD90::PreReady { .. })
    }

    pub(crate) const fn event_preview(
        &self,
    ) -> &PreparedWaitEventBatch<WAIT_THREADS, BOOT_ROOT_D90_WAIT_EVENTS> {
        self.root.wait_event_batch()
    }
}

enum PreparedMmControlD90 {
    Ready {
        plan: Option<PreparedMemoryControlRevocation>,
        fact: ActiveMemoryControlFact,
    },
    PreReady {
        object: ObjectRef,
        armed: BootMemoryHandoffArmedFact,
    },
}

fn mm_d90_attachment(
    fact: &TerminationFact,
    kind: HandleType,
) -> Result<ObjectRef, BootRootExitError> {
    let mut found = None;
    for object in fact.attachments[..fact.attachment_count as usize]
        .iter()
        .flatten()
        .copied()
    {
        if object.kind == kind && found.replace(object).is_some() {
            return Err(BootRootExitError::AuthorityRejected(
                KernelStatus::OperationDenied,
            ));
        }
    }
    found.ok_or(BootRootExitError::AuthorityRejected(
        KernelStatus::StalePermit,
    ))
}

/// Prepare the complete Ready-MM D90 without changing any authority. Started-but-not-Ready MM
/// remains a separate handoff/Prepared-control closure and is rejected by the MM ledger selector.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[inline(never)]
pub(crate) fn prepare_boot_mm_exit_d90<
    const B: usize,
    const BYTES: usize,
    const D: usize,
    const DA: usize,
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
>(
    ledger: &BootGenerationLedger,
    lifecycle: &StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    memory_control: &MemoryControlAuthority,
    objects: &crate::objects::ObjectAuthority<B, BYTES, D, DA>,
    handoff: &BootMemoryHandoffAuthority,
    endpoints: &EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    process: ObjectRef,
    exit: ExitOperationId,
    cause: TerminationCause,
    actor: TerminationActor,
    status: u64,
) -> Result<PreparedBootMmD90<THREADS, ENDPOINTS, WAIT_THREADS>, BootRootExitError> {
    if matches!(
        cause,
        TerminationCause::StartFailed | TerminationCause::InitializationFailed
    ) {
        return Err(BootRootExitError::AuthorityRejected(
            KernelStatus::InvalidDescriptor,
        ));
    }
    let ledger_plan = ledger
        .preflight_mm_loss_state(process)
        .map_err(BootRootExitError::LedgerRejected)?;
    let control_fact = ledger
        .retained_mm_memory_control_fact()
        .map_err(BootRootExitError::LedgerRejected)?;
    #[cfg(feature = "c4-memory-import")]
    let source_coverage = if actor == TerminationActor::Kernel
        && matches!(cause, TerminationCause::Fault | TerminationCause::Killed)
    {
        memory_control
            .prepare_source_mm_death(
                objects,
                control_fact,
                ledger_plan.replay_termination().is_some(),
                lifecycle
                    .process_handle_table(process)
                    .map_err(BootRootExitError::AuthorityRejected)?,
            )
            .map_err(BootRootExitError::AuthorityRejected)?
    } else {
        None
    };
    let root = prepare_started_boot_root_d90_core(
        ledger,
        lifecycle,
        endpoints,
        fault,
        ledger_plan,
        exit,
        cause,
        actor,
        status,
        #[cfg(feature = "c4-memory-import")]
        source_coverage,
    )?;
    if control_fact.start().process != root.root().process()
        || control_fact.start().address_space != root.root().address_space()
        || control_fact.generation() != root.root().generation()
    {
        return Err(BootRootExitError::AuthorityRejected(
            KernelStatus::StalePermit,
        ));
    }
    let control_object = mm_d90_attachment(root.expected_fact_ref(), HandleType::MemoryControl)?;
    if control_object != control_fact.object() {
        return Err(BootRootExitError::AuthorityRejected(
            KernelStatus::StalePermit,
        ));
    }
    handoff
        .verify_committed(
            mm_d90_attachment(root.expected_fact_ref(), HandleType::BootMemoryHandoff)?,
            ledger
                .retained_mm_handoff_fact()
                .map_err(BootRootExitError::LedgerRejected)?,
        )
        .map_err(BootRootExitError::AuthorityRejected)?;
    let control = memory_control
        .prepare_d90_revocation(control_fact, root.is_replay())
        .map_err(BootRootExitError::AuthorityRejected)?;
    Ok(PreparedBootMmD90 {
        root,
        control: PreparedMmControlD90::Ready {
            plan: control,
            fact: control_fact,
        },
    })
}

/// Started-not-Ready MM D90 retains the exact Armed/Prepared graph without activation or release.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[inline(never)]
pub(crate) fn prepare_pre_ready_boot_mm_exit_d90<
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
>(
    ledger: &BootGenerationLedger,
    lifecycle: &StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    memory_control: &MemoryControlAuthority,
    handoff: &BootMemoryHandoffAuthority,
    endpoints: &EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    process: ObjectRef,
    exit: ExitOperationId,
    cause: TerminationCause,
    actor: TerminationActor,
    status: u64,
) -> Result<PreparedBootMmD90<THREADS, ENDPOINTS, WAIT_THREADS>, BootRootExitError> {
    if matches!(
        cause,
        TerminationCause::StartFailed | TerminationCause::InitializationFailed
    ) {
        return Err(BootRootExitError::AuthorityRejected(
            KernelStatus::InvalidDescriptor,
        ));
    }
    let ledger_plan = ledger
        .preflight_pre_ready_mm_loss_state(process)
        .map_err(BootRootExitError::LedgerRejected)?;
    let start = lifecycle
        .boot_root_start_identity_from_ledger(ledger_plan.root())
        .map_err(BootRootExitError::AuthorityRejected)?;
    let root = prepare_started_boot_root_d90_core(
        ledger,
        lifecycle,
        endpoints,
        fault,
        ledger_plan,
        exit,
        cause,
        actor,
        status,
        #[cfg(feature = "c4-memory-import")]
        None,
    )?;
    let armed = handoff
        .armed_fact(
            mm_d90_attachment(root.expected_fact_ref(), HandleType::BootMemoryHandoff)?,
            start,
        )
        .map_err(BootRootExitError::AuthorityRejected)?;
    if armed.generation() != root.root().generation()
        || armed.mm_role() != root.root().role()
        || armed.initial_handle_table() != root.root().initial_handle_table()
    {
        return Err(BootRootExitError::AuthorityRejected(
            KernelStatus::StalePermit,
        ));
    }
    let object = mm_d90_attachment(root.expected_fact_ref(), HandleType::MemoryControl)?;
    memory_control
        .preflight_pre_ready_d90(object, root.root().root_index(), armed)
        .map_err(BootRootExitError::AuthorityRejected)?;
    Ok(PreparedBootMmD90 {
        root,
        control: PreparedMmControlD90::PreReady { object, armed },
    })
}

/// Revalidate MM D90 without changing any authority; exact replay checks every retained
/// authority.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[inline(never)]
pub(crate) fn revalidate_boot_mm_d90<
    const B: usize,
    const BYTES: usize,
    const D: usize,
    const DA: usize,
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
>(
    ledger: &BootGenerationLedger,
    lifecycle: &StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    memory_control: &MemoryControlAuthority,
    objects: &crate::objects::ObjectAuthority<B, BYTES, D, DA>,
    handoff: &BootMemoryHandoffAuthority,
    endpoints: &EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    prepared: &PreparedBootMmD90<THREADS, ENDPOINTS, WAIT_THREADS>,
) -> Result<(), BootRootExitError> {
    revalidate_ordinary_boot_root_d90(ledger, lifecycle, endpoints, fault, &prepared.root)?;
    match &prepared.control {
        PreparedMmControlD90::Ready { fact, .. } => {
            #[cfg(feature = "c4-memory-import")]
            if let Some(expected) = prepared.root.lifecycle.source_coverage() {
                let actual = memory_control
                    .prepare_source_mm_death(
                        objects,
                        *fact,
                        prepared.root.is_replay(),
                        lifecycle
                            .process_handle_table(fact.start().process)
                            .map_err(BootRootExitError::AuthorityRejected)?,
                    )
                    .map_err(BootRootExitError::AuthorityRejected)?;
                if actual.as_ref() != Some(expected) {
                    return Err(BootRootExitError::AuthorityRejected(
                        KernelStatus::StalePermit,
                    ));
                }
            }
            if ledger
                .retained_mm_memory_control_fact()
                .map_err(BootRootExitError::LedgerRejected)?
                != *fact
            {
                return Err(BootRootExitError::AuthorityRejected(
                    KernelStatus::StalePermit,
                ));
            }
            handoff
                .verify_committed(
                    mm_d90_attachment(
                        prepared.root.expected_fact_ref(),
                        HandleType::BootMemoryHandoff,
                    )?,
                    ledger
                        .retained_mm_handoff_fact()
                        .map_err(BootRootExitError::LedgerRejected)?,
                )
                .map_err(BootRootExitError::AuthorityRejected)?;
            let _ = memory_control
                .prepare_d90_revocation(*fact, prepared.root.is_replay())
                .map_err(BootRootExitError::AuthorityRejected)?;
        }
        PreparedMmControlD90::PreReady { object, armed } => {
            let _ = ledger
                .preflight_pre_ready_mm_loss_state(prepared.root.root().process())
                .map_err(BootRootExitError::LedgerRejected)?;
            let fresh = handoff
                .armed_fact(armed.object(), armed.start())
                .map_err(BootRootExitError::AuthorityRejected)?;
            if fresh != *armed {
                return Err(BootRootExitError::AuthorityRejected(
                    KernelStatus::StalePermit,
                ));
            }
            memory_control
                .preflight_pre_ready_d90(*object, prepared.root.root().root_index(), *armed)
                .map_err(BootRootExitError::AuthorityRejected)?;
        }
    }
    Ok(())
}

/// Commit an MM D90 plan after [`revalidate_boot_mm_d90`] succeeds under the same mutation gate.
/// Every operation after the first mutation is mechanical and infallible.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[inline(never)]
pub(crate) fn commit_prevalidated_boot_mm_d90<
    const B: usize,
    const BYTES: usize,
    const D: usize,
    const DA: usize,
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
    objects: &mut crate::objects::ObjectAuthority<B, BYTES, D, DA>,
    endpoints: &mut EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    prepared: PreparedBootMmD90<THREADS, ENDPOINTS, WAIT_THREADS>,
) -> BootGenerationWaitCommit<TerminationFact, WAIT_THREADS> {
    #[cfg(feature = "c4-memory-import")]
    if let Some(coverage) = prepared.root.lifecycle.source_coverage() {
        objects.commit_source_mm_death(coverage);
    }
    let PreparedBootMmD90 { root, control } = prepared;
    // Prepared control already rejects runtime operations. Its exact binding and the Armed
    // handoff remain retained for typed reclaim; Ready control alone crosses into Revoking.
    if let PreparedMmControlD90::Ready {
        plan: Some(plan), ..
    } = control
    {
        memory_control.commit_begin_revocation(plan);
    }
    let commit = commit_prevalidated_ordinary_boot_root_d90(ledger, lifecycle, endpoints, fault, root);
    #[cfg(feature = "c4-memory-import")]
    objects.source_business_owner_terminated(commit.value());
    commit
}

/// In-place counterpart for the formal MM terminal continuation. The caller must have
/// revalidated the exact plan under the same mutation gate and must exclusively own the
/// initialized slot. This consumes the plan exactly once without moving the MM or root
/// aggregate through the continuation stack.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) unsafe fn commit_prevalidated_boot_mm_d90_in_place<
    const B: usize,
    const BYTES: usize,
    const D: usize,
    const DA: usize,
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
    objects: &mut crate::objects::ObjectAuthority<B, BYTES, D, DA>,
    endpoints: &mut EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    prepared: *mut PreparedBootMmD90<THREADS, ENDPOINTS, WAIT_THREADS>,
) {
    #[cfg(feature = "c4-memory-import")]
    let business_owner_fact = unsafe { &*prepared }.root.expected_fact();
    #[cfg(feature = "c4-memory-import")]
    if let Some(coverage) = unsafe { &*prepared }.root.lifecycle.source_coverage() {
        objects.commit_source_mm_death(coverage);
    }
    let control = unsafe { &*core::ptr::addr_of!((*prepared).control) };
    if let PreparedMmControlD90::Ready {
        plan: Some(plan), ..
    } = control
    {
        memory_control.commit_begin_revocation_ref(plan);
    }
    unsafe {
        commit_prevalidated_ordinary_boot_root_d90_in_place(
            ledger,
            lifecycle,
            endpoints,
            fault,
            core::ptr::addr_of_mut!((*prepared).root),
        );
    }
    #[cfg(feature = "c4-memory-import")]
    objects.source_business_owner_terminated(&business_owner_fact);
}

/// Revalidate and commit MM D90 under one mutation gate.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[inline(never)]
pub(crate) fn commit_boot_mm_d90<
    const B: usize,
    const BYTES: usize,
    const D: usize,
    const DA: usize,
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
    objects: &mut crate::objects::ObjectAuthority<B, BYTES, D, DA>,
    handoff: &BootMemoryHandoffAuthority,
    endpoints: &mut EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    prepared: PreparedBootMmD90<THREADS, ENDPOINTS, WAIT_THREADS>,
) -> Result<BootGenerationWaitCommit<TerminationFact, WAIT_THREADS>, BootRootExitError> {
    revalidate_boot_mm_d90(
        ledger,
        lifecycle,
        memory_control,
        objects,
        handoff,
        endpoints,
        fault,
        &prepared,
    )?;
    Ok(commit_prevalidated_boot_mm_d90(
        ledger,
        lifecycle,
        memory_control,
        objects,
        endpoints,
        fault,
        prepared,
    ))
}

/// MM termination entry used by the production lifecycle dispatcher.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn terminate_boot_mm<
    const B: usize,
    const BYTES: usize,
    const D: usize,
    const DA: usize,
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
    objects: &mut crate::objects::ObjectAuthority<B, BYTES, D, DA>,
    handoff: &BootMemoryHandoffAuthority,
    endpoints: &mut EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    process: ObjectRef,
    exit: ExitOperationId,
    cause: TerminationCause,
    actor: TerminationActor,
    status: u64,
) -> Result<BootGenerationWaitCommit<TerminationFact, WAIT_THREADS>, BootRootExitError> {
    let prepared = match handoff.phase() {
        BootMemoryHandoffPhase::Armed => prepare_pre_ready_boot_mm_exit_d90(
            ledger,
            lifecycle,
            memory_control,
            handoff,
            endpoints,
            fault,
            process,
            exit,
            cause,
            actor,
            status,
        )?,
        BootMemoryHandoffPhase::Committed => prepare_boot_mm_exit_d90(
            ledger,
            lifecycle,
            memory_control,
            objects,
            handoff,
            endpoints,
            fault,
            process,
            exit,
            cause,
            actor,
            status,
        )?,
        _ => {
            return Err(BootRootExitError::AuthorityRejected(
                KernelStatus::WrongState,
            ))
        }
    };
    commit_boot_mm_d90(
        ledger,
        lifecycle,
        memory_control,
        objects,
        handoff,
        endpoints,
        fault,
        prepared,
    )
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

struct PreparedPostMmAbortPlan<const PUBLICATION_PERMITS: usize> {
    ledger_plan: PreparedBootRootFailure,
    table_abort: PreparedBootRootHandleAbort,
    start_failure: PreparedBootStartFailure,
    detach: crate::lifecycle::PreparedBootUnpublishedDetach,
    fault_rollback: crate::fault::PreparedUnpublishedFaultRollback<MAX_LAYOUT_MAPPINGS>,
    publication_records: [Option<BootPublicationPermitRecord>; PUBLICATION_PERMITS],
    publication_record_count: usize,
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[inline(never)]
fn preflight_post_mm_abort_prefix<
    'ledger,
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
    ledger: &'ledger mut BootGenerationLedger,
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
    coordinator: ObjectRef,
    permit: ObjectRef,
    output: &mut MaybeUninit<PreparedPostMmAbortPlan<PUBLICATION_PERMITS>>,
) -> Result<&'ledger crate::fault::UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>, BootRootStartError> {
    let ledger_plan = ledger
        .preflight_permit_start_with_wait(coordinator, permit, endpoints.wait_core_mut())
        .map_err(BootRootStartError::LedgerRejected)?;
    let output = output.as_mut_ptr();
    // Each proof enters its final slot as soon as its own preflight succeeds. A later error
    // leaves an unpublished, drop-free prefix; neither caller observes it on that path.
    unsafe { core::ptr::addr_of_mut!((*output).ledger_plan).write(ledger_plan.failure_plan()) };
    let root = ledger_plan.root_start();
    let lease = ledger
        .preflight_root_view_lease(root)
        .map_err(BootRootStartError::LedgerRejected)?;
    let table_abort = lifecycle
        .prepare_boot_root_handle_abort_from_ledger(root)
        .map_err(BootRootStartError::AuthorityRejected)?;
    unsafe { core::ptr::addr_of_mut!((*output).table_abort).write(table_abort) };
    let start_failure = lifecycle
        .prepare_boot_start_failure_from_ledger(root, Some(coordinator))
        .map_err(BootRootStartError::AuthorityRejected)?;
    unsafe { core::ptr::addr_of_mut!((*output).start_failure).write(start_failure) };
    Ok(lease)
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[inline(never)]
fn preflight_post_mm_abort_plan<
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
    const RESIDENT_PAGES: usize,
    const RESIDENT_ATTACHMENTS: usize,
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
    fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    resident: &ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    coordinator: ObjectRef,
    permit: ObjectRef,
    output: &mut MaybeUninit<PreparedPostMmAbortPlan<PUBLICATION_PERMITS>>,
) -> Result<(), BootRootStartError> {
    let lease =
        preflight_post_mm_abort_prefix(ledger, lifecycle, endpoints, coordinator, permit, output)?;
    let output = output.as_mut_ptr();
    // SAFETY: the prefix initialized this field before returning the borrowed lease.
    let root = unsafe { (*output).ledger_plan.root_start() };
    let detach = lifecycle
        .preflight_boot_unpublished_detach(root, lease, fault, resident)
        .map_err(BootRootStartError::AuthorityRejected)?;
    unsafe { core::ptr::addr_of_mut!((*output).detach).write(detach) };
    let fault_rollback = fault
        .prepare_unpublished_fault_rollback(lease)
        .map_err(BootRootStartError::AuthorityRejected)?;
    unsafe { core::ptr::addr_of_mut!((*output).fault_rollback).write(fault_rollback) };
    let (publication_records, publication_record_count) = publication_permits
        .prepared_boot_provider_records(root.process(), root.context())
        .map_err(BootRootStartError::AuthorityRejected)?;
    unsafe {
        core::ptr::addr_of_mut!((*output).publication_records).write(publication_records);
        core::ptr::addr_of_mut!((*output).publication_record_count).write(publication_record_count);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[inline(never)]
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
    const RESIDENT_PAGES: usize,
    const RESIDENT_ATTACHMENTS: usize,
    const INVOCATIONS: usize,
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
    invocations: &mut InvocationArena<INVOCATIONS>,
    machine_facets: &mut BootMachineFacetAuthority,
    devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    resident: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    device_operations: &mut DeviceGatewayOperationAuthority,
    device_gateway: &mut DeviceGatewaySession<T>,
    coordinator: ObjectRef,
    permit: ObjectRef,
    now: Deadline,
    scratch: &mut BootStartScratch<PUBLICATION_PERMITS>,
) -> Result<
    (BootGenerationWaitCommit<StartFact, WAIT_THREADS>, bool),
    BootRootStartFailure<WAIT_THREADS>,
> {
    if let Err(error) = admit_post_mm_start(
        ledger,
        lifecycle,
        endpoints,
        publication_permits,
        fault,
        resident,
        coordinator,
        permit,
        scratch,
    ) {
        return Err(error.into());
    }
    let result = match prepare_post_mm_start(
        ledger,
        lifecycle,
        endpoints,
        publication_permits,
        handoff,
        invocations,
        machine_facets,
        devices,
        fault,
        coordinator,
        permit,
        now,
        scratch,
    ) {
        Ok(()) => {
            let (publication_plans, success) = scratch.publication_plans_and_success_mut();
            let result = finish_post_mm_publication(
                ledger,
                success,
                lifecycle,
                endpoints,
                publication_permits,
                invocations,
                machine_facets,
                devices,
                fault,
                device_operations,
                device_gateway,
                publication_plans,
            );
            scratch.clear_publication_plans();
            result
        }
        Err(error) => {
            // No publication plan is live when preparation fails; clear any stale scratch
            // observations before entering the existing terminal-failure sibling.
            scratch.clear_publication_plans();
            if let Err(preflight_error) = preflight_post_mm_abort_plan(
                ledger,
                lifecycle,
                endpoints,
                publication_permits,
                fault,
                resident,
                coordinator,
                permit,
                scratch.abort_slot_mut(),
            ) {
                return Err(preflight_error.into());
            }
            return Err(commit_post_mm_start_failure(
                ledger,
                lifecycle,
                endpoints,
                publication_permits,
                handoff,
                invocations,
                machine_facets,
                devices,
                fault,
                resident,
                error,
                scratch,
            ));
        }
    };
    match result {
        Ok(committed) => Ok(committed),
        Err(BootRootStartError::DeviceReconciliationRequired) => {
            Err(BootRootStartError::DeviceReconciliationRequired.into())
        }
        Err(error) => {
            if let Err(preflight_error) = preflight_post_mm_abort_plan(
                ledger,
                lifecycle,
                endpoints,
                publication_permits,
                fault,
                resident,
                coordinator,
                permit,
                scratch.abort_slot_mut(),
            ) {
                return Err(preflight_error.into());
            }
            Err(commit_post_mm_start_failure(
                ledger,
                lifecycle,
                endpoints,
                publication_permits,
                handoff,
                invocations,
                machine_facets,
                devices,
                fault,
                resident,
                error,
                scratch,
            ))
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[inline(never)]
fn admit_post_mm_start<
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
    const RESIDENT_PAGES: usize,
    const RESIDENT_ATTACHMENTS: usize,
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
    fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    resident: &ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    coordinator: ObjectRef,
    permit: ObjectRef,
    scratch: &mut BootStartScratch<PUBLICATION_PERMITS>,
) -> Result<(), BootRootStartError> {
    let result = preflight_post_mm_abort_plan(
        ledger,
        lifecycle,
        endpoints,
        publication_permits,
        fault,
        resident,
        coordinator,
        permit,
        scratch.abort_slot_mut(),
    );
    if result.is_ok() {
        scratch.discard_abort();
    }
    result
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[inline(never)]
fn commit_post_mm_start_failure<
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
    const RESIDENT_PAGES: usize,
    const RESIDENT_ATTACHMENTS: usize,
    const INVOCATIONS: usize,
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
    invocations: &mut InvocationArena<INVOCATIONS>,
    machine_facets: &mut BootMachineFacetAuthority,
    devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    resident: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    error: BootRootStartError,
    scratch: &mut BootStartScratch<PUBLICATION_PERMITS>,
) -> BootRootStartFailure<WAIT_THREADS> {
    commit_terminal_failure(
        ledger,
        lifecycle,
        endpoints,
        publication_permits,
        handoff,
        invocations,
        machine_facets,
        devices,
        fault,
        resident,
        error,
        scratch,
    )
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[inline(never)]
fn prepare_post_mm_start_prefix<
    const THREADS: usize,
    const ADDRESS_SPACES: usize,
    const ENDPOINTS: usize,
    const QUEUE: usize,
    const WAIT_THREADS: usize,
    const WAIT_SOURCES: usize,
    const WAIT_REGISTRATIONS: usize,
    const PUBLICATION_PERMITS: usize,
>(
    ledger: &mut BootGenerationLedger,
    endpoints: &EndpointAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        WAIT_THREADS,
        WAIT_SOURCES,
        WAIT_REGISTRATIONS,
    >,
    publication_permits: &mut PublicationPermitArena<PUBLICATION_PERMITS>,
    fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    coordinator: ObjectRef,
    permit: ObjectRef,
    output: &mut MaybeUninit<PreparedPostMmStart<PUBLICATION_PERMITS>>,
) -> Result<(), BootRootStartError> {
    let ledger_plan = ledger
        .preflight_permit_start_with_wait(coordinator, permit, endpoints.wait_core())
        .map_err(BootRootStartError::LedgerRejected)?;
    let output = output.as_mut_ptr();
    // Each verified field enters its final operation slot before the deeper lifecycle check.
    // Later errors leave only an unpublished, drop-free prefix for the caller to erase.
    unsafe { core::ptr::addr_of_mut!((*output).ledger_plan).write(ledger_plan) };
    let root = unsafe { (*output).ledger_plan.root_start() };
    let (publication_records, publication_record_count) = publication_permits
        .prepared_boot_provider_records(root.process(), root.context())
        .map_err(BootRootStartError::AuthorityRejected)?;
    unsafe {
        core::ptr::addr_of_mut!((*output).publication_records).write(publication_records);
        core::ptr::addr_of_mut!((*output).publication_record_count).write(publication_record_count);
    }
    let lease = ledger
        .preflight_root_view_lease(root)
        .map_err(BootRootStartError::LedgerRejected)?;

    let thread = ThreadKey::new(root.thread().slot, root.thread().generation).ok_or(
        BootRootStartError::AuthorityRejected(KernelStatus::InvalidDescriptor),
    )?;
    let context = root.context();
    let origin = FaultOrigin {
        subject: context.subject,
        workspace: context.workspace.workspace,
        package_instance: context.package_instance,
    };
    let publish_plan = fault
        .preflight_publish_initial_views(
            lease,
            thread,
            root.process(),
            root.lifecycle_epoch(),
            origin,
        )
        .map_err(BootRootStartError::AuthorityRejected)?;
    unsafe { core::ptr::addr_of_mut!((*output).publish_plan).write(publish_plan) };
    Ok(())
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[inline(never)]
fn prepare_post_mm_start<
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
    const INVOCATIONS: usize,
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
    invocations: &mut InvocationArena<INVOCATIONS>,
    machine_facets: &mut BootMachineFacetAuthority,
    devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    coordinator: ObjectRef,
    permit: ObjectRef,
    now: Deadline,
    scratch: &mut BootStartScratch<PUBLICATION_PERMITS>,
) -> Result<(), BootRootStartError> {
    scratch.clear_publication_plans();
    prepare_post_mm_start_prefix(
        ledger,
        endpoints,
        publication_permits,
        fault,
        coordinator,
        permit,
        scratch.success_slot_mut(),
    )?;
    let output = scratch.success_slot_mut().as_mut_ptr();
    // SAFETY: the prefix initialized ledger_plan before returning successfully.
    let root = unsafe { (*output).ledger_plan.root_start() };

    let lifecycle_plan = {
        let router = BootObjectRouter::new_with_audit_without_memory_control(
            endpoints,
            handoff,
            machine_facets,
            devices,
            invocations,
        );
        lifecycle
            .preflight_boot_start_commit_from_ledger(root, Some(coordinator), &router, now)
            .map_err(BootRootStartError::AuthorityRejected)?
    };

    // SAFETY: the prefix initialized every other success field before this final preflight.
    unsafe { core::ptr::addr_of_mut!((*output).lifecycle_plan).write(lifecycle_plan) };
    Ok(())
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[inline(never)]
fn finish_post_mm_publication<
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
    const INVOCATIONS: usize,
    T: DeviceGatewayTransport,
>(
    ledger: &mut BootGenerationLedger,
    success: &mut MaybeUninit<PreparedPostMmStart<PUBLICATION_PERMITS>>,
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
    invocations: &mut InvocationArena<INVOCATIONS>,
    machine_facets: &mut BootMachineFacetAuthority,
    devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    device_operations: &mut DeviceGatewayOperationAuthority,
    device_gateway: &mut DeviceGatewaySession<T>,
    publication_plans: &mut [Option<PreparedBootRootPublication>; MAX_INITIAL_HANDLE_ENTRIES],
) -> Result<(BootGenerationWaitCommit<StartFact, WAIT_THREADS>, bool), BootRootStartError> {
    // SAFETY: the preparation sibling initialized every field before entering this helper. The
    // three linear plans are consumed once; publication records remain borrowed from the same
    // operation slot while the disjoint publication-plan array is filled and consumed.
    let success = success.as_mut_ptr();
    let ledger_plan = unsafe { core::ptr::addr_of!((*success).ledger_plan).read() };
    let lifecycle_plan = unsafe { core::ptr::addr_of!((*success).lifecycle_plan).read() };
    let publish_plan = unsafe { core::ptr::addr_of!((*success).publish_plan).read() };
    let publication_record_count = unsafe { (*success).publication_record_count };
    let publication_records = unsafe { &*core::ptr::addr_of!((*success).publication_records) };
    let publication_records = &publication_records[..publication_record_count];
    let root = ledger_plan.root_start();
    let provider = lifecycle_plan.process();
    let context = lifecycle_plan.context();
    let mut table_provider_endpoint_count = 0usize;
    let mut table_machine_facet_count = 0usize;
    let mut boot_device = None;
    let mut audit_stream = None;
    for object in lifecycle_plan.initial_objects().iter().flatten().copied() {
        match object.kind {
            shared::kernel_abi::HandleType::Endpoint => {
                let is_provider = match endpoints.is_boot_provider(object, provider) {
                    Ok(is_provider) => is_provider,
                    Err(status) => {
                        return Err(BootRootStartError::AuthorityRejected(status));
                    }
                };
                if is_provider {
                    table_provider_endpoint_count += 1;
                }
            }
            shared::kernel_abi::HandleType::HiveBaseGateway
            | shared::kernel_abi::HandleType::Clock => {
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
            shared::kernel_abi::HandleType::AuditStream => {
                if audit_stream.replace(object).is_some() {
                    return Err(BootRootStartError::AuthorityRejected(
                        KernelStatus::OperationDenied,
                    ));
                }
            }
            _ => {}
        }
    }
    if audit_stream.is_some() && boot_device.is_some() {
        return Err(BootRootStartError::AuthorityRejected(
            KernelStatus::OperationDenied,
        ));
    }

    let publication_set_matches = publication_records.len() == table_provider_endpoint_count
        && publication_records.iter().flatten().all(|record| {
            lifecycle_plan
                .initial_objects()
                .contains(&Some(record.endpoint))
        });
    let mut machine_objects = [None; MAX_INITIAL_HANDLE_ENTRIES];
    let machine_object_count = match machine_facets.prepared_root_objects_into(
        root.generation(),
        root.role(),
        provider,
        lifecycle_plan.lifecycle_epoch(),
        &mut machine_objects,
    ) {
        Ok(found) => found,
        Err(status) => {
            return Err(BootRootStartError::AuthorityRejected(status));
        }
    };
    let machine_set_matches = machine_object_count == table_machine_facet_count
        && machine_objects[..machine_object_count]
            .iter()
            .flatten()
            .all(|object| lifecycle_plan.initial_objects().contains(&Some(*object)));
    if !publication_set_matches || !machine_set_matches {
        return Err(BootRootStartError::AuthorityRejected(
            KernelStatus::OperationDenied,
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
            return Err(BootRootStartError::AuthorityRejected(status));
        }
    }

    let mut publication_plan_count = 0usize;
    let mut endpoint_plan_count = 0usize;
    for object in lifecycle_plan.initial_objects().iter().flatten().copied() {
        if let Some(record) = publication_records
            .iter()
            .flatten()
            .find(|record| record.endpoint == object)
            .copied()
        {
            let plan = endpoints
                .preflight_boot_publication(
                    publication_permits,
                    record.permit,
                    record.endpoint,
                    provider,
                    context,
                )
                .map_err(BootRootStartError::AuthorityRejected)?;
            let slot = publication_plans.get_mut(publication_plan_count).ok_or(
                BootRootStartError::AuthorityRejected(KernelStatus::ResourceExhausted),
            )?;
            *slot = Some(PreparedBootRootPublication::Endpoint(plan));
            publication_plan_count += 1;
            endpoint_plan_count += 1;
            continue;
        }
        if machine_objects[..machine_object_count].contains(&Some(object)) {
            let plan = machine_facets
                .preflight_activate(
                    object,
                    root.generation(),
                    root.role(),
                    provider,
                    lifecycle_plan.lifecycle_epoch(),
                    lifecycle_plan.initial_handle_table(),
                )
                .map_err(BootRootStartError::AuthorityRejected)?;
            let slot = publication_plans.get_mut(publication_plan_count).ok_or(
                BootRootStartError::AuthorityRejected(KernelStatus::ResourceExhausted),
            )?;
            *slot = Some(PreparedBootRootPublication::MachineFacet(plan));
            publication_plan_count += 1;
        }
    }
    if endpoint_plan_count != publication_records.len() {
        return Err(BootRootStartError::AuthorityRejected(
            KernelStatus::OperationDenied,
        ));
    }

    // Audit activation is the last fallible StartCommit preflight. It reserves the generation's
    // single kernel-owned source without publishing it; the source is committed in the mutation
    // tail below before Runnable becomes visible.
    let audit_activation = if let Some(object) = audit_stream {
        let authority = InvocationAuthority::new(invocations, endpoints.wait_core_mut());
        Some(
            authority
                .preflight_audit_stream_activation(
                    object,
                    root.generation(),
                    root.root_index(),
                    root.role(),
                    provider,
                    lifecycle_plan.lifecycle_epoch(),
                    root.address_space(),
                    lifecycle_plan.initial_handle_table(),
                )
                .map_err(BootRootStartError::AuthorityRejected)?,
        )
    } else {
        None
    };

    if let Some(device) = boot_device {
        // No WaitCore mutation occurs across this synchronous gateway call. Select its exact
        // slot before even the read-only HS resolution; lease success leaves only local commits.
        let wait_source = devices
            .preflight_boot_interrupt_wait_source(endpoints.wait_core_mut(), device)
            .map_err(BootRootStartError::AuthorityRejected)?;
        if let Err(status) =
            activate_boot_reserved_device(device_gateway, device_operations, devices, device)
        {
            if status == KernelStatus::ProviderDead {
                return Err(BootRootStartError::DeviceReconciliationRequired);
            }
            return Err(BootRootStartError::AuthorityRejected(status));
        }
        devices.commit_boot_interrupt_wait_source(endpoints.wait_core_mut(), wait_source);
    }

    let initial_handle_table = lifecycle_plan.initial_handle_table();
    let mut committed_wakes = None;
    let fact = lifecycle.commit_boot_start_with(
        lifecycle_plan,
        BootStartPublicationEffects {
            provides_ipc: !publication_records.is_empty(),
            requires_device_reclaim: boot_device.is_some(),
        },
        |fact, _lifecycle| {
            let lease = ledger.take_root_view_lease(root);
            fault.commit_publish_initial_views(lease, publish_plan);
            if let Some(device) = boot_device {
                devices.commit_boot_process_publication(device, fact, initial_handle_table);
            }
            for plan in publication_plans[..publication_plan_count]
                .iter_mut()
                .filter_map(Option::take)
            {
                match plan {
                    PreparedBootRootPublication::Endpoint(plan) => {
                        endpoints.commit_boot_publication(publication_permits, plan);
                    }
                    PreparedBootRootPublication::MachineFacet(plan) => {
                        machine_facets.commit_activate(plan, fact);
                    }
                }
            }
            if let Some(plan) = audit_activation {
                InvocationAuthority::new(invocations, endpoints.wait_core_mut())
                    .commit_audit_stream_activation(plan, fact);
            }
            committed_wakes = Some(ledger.commit_root_started_with_wait(
                ledger_plan,
                fact,
                endpoints.wait_core_mut(),
            ));
        },
    );
    let wakes = committed_wakes.expect("post-MM StartCommit publishes exact permit readiness");
    Ok((
        BootGenerationWaitCommit::new(fact, wakes),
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
    const RESIDENT_PAGES: usize,
    const RESIDENT_ATTACHMENTS: usize,
    const INVOCATIONS: usize,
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
    invocations: &mut InvocationArena<INVOCATIONS>,
    machine_facets: &mut BootMachineFacetAuthority,
    devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    resident: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    status: KernelStatus,
    scratch: &mut BootStartScratch<PUBLICATION_PERMITS>,
) -> Result<BootGenerationWaitCommit<TerminationFact, WAIT_THREADS>, BootRootStartError> {
    // SAFETY: the coordinator's sibling preflight returned Ok only after writing every field.
    let admission = unsafe { scratch.abort_slot_mut().assume_init_mut() };
    if reject_pending_boot_device_publication(admission.table_abort.initial_objects(), devices)
        .is_err()
    {
        return Err(BootRootStartError::DeviceReconciliationRequired);
    }
    // Consume the original plans in place; the backing slot is never dropped or reused until
    // this commit returns. Full publication-record storage remains borrowed in the scratch.
    let detach = unsafe { core::ptr::addr_of!(admission.detach).read() };
    lifecycle.commit_boot_unpublished_detach(detach, resident);
    let fault_rollback = unsafe { core::ptr::addr_of!(admission.fault_rollback).read() };
    ledger.commit_terminal_root_fault_rollback(
        admission.ledger_plan.root_start(),
        fault_rollback,
        fault,
    );
    for record in admission.publication_records[..admission.publication_record_count]
        .iter()
        .flatten()
        .copied()
    {
        publication_permits.commit_abort_prepared(record.permit, record.generation);
    }
    let mut router = BootObjectRouter::new_with_audit_without_memory_control(
        endpoints,
        handoff,
        machine_facets,
        devices,
        invocations,
    );
    let table_abort = unsafe { core::ptr::addr_of!(admission.table_abort).read() };
    lifecycle.commit_boot_root_handle_abort(table_abort, &mut router);
    let start_failure = unsafe { core::ptr::addr_of!(admission.start_failure).read() };
    let termination = lifecycle.commit_boot_start_failure(start_failure, status as u64);
    let (_, wakes) = ledger
        .commit_unstarted_root_failure_with_wait(
            unsafe { core::ptr::addr_of!(admission.ledger_plan).read() },
            termination,
            endpoints.wait_core_mut(),
        )
        .into_parts();
    Ok(BootGenerationWaitCommit::new(termination, wakes))
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[inline(never)]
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
    const RESIDENT_PAGES: usize,
    const RESIDENT_ATTACHMENTS: usize,
    const INVOCATIONS: usize,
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
    invocations: &mut InvocationArena<INVOCATIONS>,
    machine_facets: &mut BootMachineFacetAuthority,
    devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    resident: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    error: BootRootStartError,
    scratch: &mut BootStartScratch<PUBLICATION_PERMITS>,
) -> BootRootStartFailure<WAIT_THREADS> {
    let status = match error {
        BootRootStartError::LedgerRejected(_) => KernelStatus::OperationDenied,
        BootRootStartError::AuthorityRejected(status) => status,
        BootRootStartError::DeviceReconciliationRequired => {
            unreachable!("ambiguous Device activation cannot enter terminal table cleanup")
        }
    };
    match commit_abandonment(
        ledger,
        lifecycle,
        endpoints,
        publication_permits,
        handoff,
        invocations,
        machine_facets,
        devices,
        fault,
        resident,
        status,
        scratch,
    ) {
        Ok(commit) => BootRootStartFailure::new(error, commit.into_parts().1),
        Err(error) => error.into(),
    }
}

#[cfg(test)]
mod ordinary_d90_tests {
    use super::{admit_provider_closing, ProviderClosingBatchDisposition};
    use shared::kernel_abi::KernelStatus;

    #[test]
    fn ordinary_provider_closing_matrix_is_exact() {
        use ProviderClosingBatchDisposition::{AlreadyClosing, Fresh, NoEndpoints};

        let cases = [
            (false, false, false, NoEndpoints, 0, 0),
            (false, true, false, Fresh, 1, 1),
            (true, false, false, NoEndpoints, 0, 0),
            (true, true, false, AlreadyClosing, 1, 0),
            (true, true, true, AlreadyClosing, 1, 0),
            (true, true, true, NoEndpoints, 0, 0),
        ];
        for (replay, requires_ipc, ipc_complete, disposition, matched, fresh) in cases {
            assert_eq!(
                admit_provider_closing(
                    replay,
                    requires_ipc,
                    ipc_complete,
                    disposition,
                    matched,
                    fresh,
                ),
                Ok(())
            );
        }

        for replay in [false, true] {
            for requires_ipc in [false, true] {
                for ipc_complete in [false, true] {
                    for (disposition, matched, fresh) in
                        [(NoEndpoints, 0, 0), (Fresh, 1, 1), (AlreadyClosing, 1, 0)]
                    {
                        let legal = cases.contains(&(
                            replay,
                            requires_ipc,
                            ipc_complete,
                            disposition,
                            matched,
                            fresh,
                        ));
                        assert_eq!(
                            admit_provider_closing(
                                replay,
                                requires_ipc,
                                ipc_complete,
                                disposition,
                                matched,
                                fresh,
                            ),
                            if legal {
                                Ok(())
                            } else {
                                Err(KernelStatus::WrongState)
                            }
                        );
                    }
                }
            }
        }

        for (disposition, matched, fresh) in
            [(NoEndpoints, 1, 0), (Fresh, 2, 1), (AlreadyClosing, 0, 0)]
        {
            assert_eq!(
                admit_provider_closing(true, true, true, disposition, matched, fresh,),
                Err(KernelStatus::WrongState)
            );
        }
    }

    #[test]
    fn production_ordinary_d90_terminal_token_set_stays_within_twenty_four_kibibytes() {
        type ProductionShape = super::PreparedBootRootD90<32, { super::MAX_BOOT_ROOTS }, 32>;
        let bytes = core::mem::size_of::<ProductionShape>();
        let ledger = core::mem::size_of::<super::PreparedBootRootTermination>();
        let lifecycle = core::mem::size_of::<super::PreparedD90ExitFreeze<0, 32>>();
        let provider =
            core::mem::size_of::<super::PreparedProviderClosingBatch<{ super::MAX_BOOT_ROOTS }>>();
        let waits = core::mem::size_of::<
            super::PreparedWaitEventBatch<32, { super::BOOT_ROOT_D90_WAIT_EVENTS }>,
        >();
        let formal =
            core::mem::size_of::<crate::formal_runtime::PreparedFormalTerminalPublication>();
        let address_space = core::mem::size_of::<
            crate::formal_runtime::PreparedFormalOrdinaryTerminalAddressSpace,
        >();
        let execution = core::mem::size_of::<crate::lifecycle::FormalFirstVuExecution>();
        let trap_frame = core::mem::size_of::<crate::formal_runtime::NativeTrapFrame>();
        assert_eq!(bytes, ledger + lifecycle + provider + waits);
        assert_eq!(
            super::ORDINARY_D90_TERMINAL_TOKEN_SET_BYTES,
            bytes
                + formal
                + address_space
                + execution
                + trap_frame
                + core::mem::size_of::<u64>()
                + super::ORDINARY_D90_SCHEDULER_TOKEN_BYTES,
        );
        assert!(
            super::ORDINARY_D90_TERMINAL_TOKEN_SET_BYTES
                <= crate::formal_runtime::FORMAL_IPC_LIVE_TOKEN_LIMIT_BYTES,
            "ordinary D90 terminal token set grew to {} bytes",
            super::ORDINARY_D90_TERMINAL_TOKEN_SET_BYTES,
        );
        let commit =
            core::mem::size_of::<super::BootGenerationWaitCommit<super::TerminationFact, 32>>();
        assert_eq!(
            super::ORDINARY_D90_COMMIT_PHASE_BYTES,
            commit + formal + address_space + super::ORDINARY_D90_SCHEDULER_TOKEN_BYTES,
        );
        assert!(
            super::ORDINARY_D90_COMMIT_PHASE_BYTES
                <= crate::formal_runtime::FORMAL_IPC_LIVE_TOKEN_LIMIT_BYTES
        );
    }
}

#[cfg(test)]
mod post_mm_start_stack_tests {
    #[test]
    fn finish_jointly_commits_started_and_terminal_readiness() {
        let source = include_str!("boot_start.rs");
        let start = source
            .find("fn prepare_post_mm_start_prefix<")
            .expect("post-MM preparation prefix must remain source-visible");
        let end = source[start..]
            .find("\nfn finish_post_mm_publication<")
            .map(|offset| start + offset)
            .expect("post-MM finish must end before its publication helper");
        let body = &source[start..end];
        assert!(!body.contains("publish_terminal_readiness("));
        assert!(!body.contains("commit_publish_terminal_readiness_in_place"));
        assert!(body.contains("preflight_permit_start_with_wait"));
        assert!(body.contains("preflight_publish_initial_views"));
        assert!(body.contains("preflight_boot_start_commit_from_ledger"));
        assert!(body.contains("success_slot_mut()"));
        assert!(!body.contains("commit_boot_start_with("));
        assert!(!body.contains("commit_permit_readiness("));
        assert!(!body.contains("commit_terminal_permit_readiness("));
        assert!(!body.contains("commit_root_started_without_wait"));
        assert!(!body.contains("[Option<PreparedBootRootPublication>"));
        assert!(!body.contains("[Option<PreparedBootEndpointPublication>"));
        assert!(!body.contains("[Option<PreparedBootMachineFacetActivation>"));
        assert!(!body.contains(".expect(\"boot endpoint publication preflight"));
        assert!(!body.contains(".expect(\"boot machine facet preflight"));
        let ledger_start = body
            .find("preflight_permit_start_with_wait")
            .expect("ledger start preflight must remain in the outer frame");
        let lease = body
            .find("preflight_root_view_lease")
            .expect("root view lease preflight must remain in the outer frame");
        let fault = body
            .find("preflight_publish_initial_views")
            .expect("fault publication preflight must remain in the outer frame");
        let process = body
            .find("preflight_boot_start_commit_from_ledger")
            .expect("Process preflight must remain in the outer frame");
        assert!(ledger_start < lease);
        assert!(lease < fault);
        assert!(fault < process);

        let helper_start = end;
        let helper_end = source[helper_start..]
            .find("\nfn commit_abandonment<")
            .map(|offset| helper_start + offset)
            .expect("post-MM publication helper must have a bounded body");
        let helper = &source[helper_start..helper_end];
        assert!(helper.contains("publication_plans[..publication_plan_count]"));
        assert!(helper.contains("commit_boot_start_with("));
        assert!(helper.contains("commit_root_started_with_wait"));
        assert!(
            helper.find("commit_boot_start_with(").unwrap()
                < helper.find("commit_root_started_with_wait").unwrap()
        );
    }

    #[test]
    fn coordinator_keeps_abort_and_finish_as_siblings() {
        let source = include_str!("boot_start.rs");
        let start = source
            .find("pub(crate) fn start_post_mm_root<")
            .expect("post-MM coordinator must remain source-visible");
        let end = source[start..]
            .find("\nfn admit_post_mm_start<")
            .map(|offset| start + offset)
            .expect("post-MM coordinator must have a bounded body");
        let body = &source[start..end];
        assert!(body.contains("admit_post_mm_start("));
        assert!(body.contains("prepare_post_mm_start("));
        assert!(body.contains("finish_post_mm_publication("));
        assert!(!body.contains("commit_post_mm_start_readiness("));
        assert!(body.contains("commit_post_mm_start_failure("));
        assert!(body.contains("preflight_post_mm_abort_plan("));
        assert!(!body.contains("PreparedPostMmAbortPlan"));
        assert!(!body.contains("publish_terminal_readiness("));
    }
}
