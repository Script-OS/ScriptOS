//! D114 single-generation preparation, publication and health ledger.
//!
//! This module does not allocate pages or lifecycle objects.  It consumes opaque receipts from
//! those kernel-private authorities and makes their ordering/binding mechanically checkable.  No
//! type here is decoded from Native ABI or IPC, and none of the receipts is a capability.

use core::mem::MaybeUninit;

use shared::{
    boot_bundle::{BootBundleSourceRollbackReceipt, MAX_BOOT_ROOTS},
    boot_kernel::boot_generation_materialized_digest,
    device_gateway::DeviceGatewayOperationId,
    invocation_policy::MAX_INVOCATION_POLICY_RULES_PER_SET,
    kernel_abi::{
        HandleType, InvokeMode, KernelStatus, MmInitializationFailureStage,
        START_PERMIT_READY_COMMIT_ELIGIBLE, START_PERMIT_READY_MASK, START_PERMIT_READY_TERMINAL,
    },
};

use security::Deadline;

use crate::{
    boot_generation::{
        BootGenerationBlueprint, BootGenerationMaterializationSource, BootGenerationRequirements,
        BootInitialHandleGrantApproval, BootRootBlueprint, BootRootMaterializationSource,
    },
    boot_memory_handoff::{
        BootMemoryHandoffArmedFact, BootMemoryHandoffCommitFact, PreparedBootMemoryHandoffCommit,
    },
    boot_private_handoff::{
        BootInventoryBoundReceipt, BootInventoryFailedReceipt, BootInventoryFrozenReceipt,
    },
    capability::{HandleTableSnapshotId, ObjectRef, TransferRequest},
    invocation::{InvocationPolicyAuthorization, InvocationRequest},
    invocation_policy::InvocationPolicyRegistry,
    ipc_core::{InterfacePolicyAccess, InvocationCallKind},
    lifecycle::{
        AddressSpaceId, BootGenerationId, BoundExecutionContext, ExecutionSubject, LifecycleEpoch,
        PermitIssuer, PreparedBootRootReady, RootRoleId, StartFact, TerminationFact,
    },
    memory_control::{ActiveMemoryControlFact, PreparedMemoryControlActivation},
    wait::{WaitCore, WaitSourceId, WakeBatch},
};
use shared::kernel_abi::KERNEL_ABI_REVISION;

const ROOT_INPUT_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootRootInput v5\0";
const RESIDENT_SET_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootResidentRootSet v2\0";
const PM_HANDOFF_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootPmHandoff v1\0";
const MM_HANDOFF_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootMmHandoffCommit v2\0";
const MM_MEMORY_CONTROL_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootMmMemoryControl v3\0";

/// Current M1 build profile: every production Endpoint can bind one complete immutable policy
/// set, and every set can consume the shared canonical maximum rule count. These are kernel
/// storage capacities, not Native ABI constants.
pub const BOOT_GENERATION_POLICY_SETS: usize = MAX_BOOT_ROOTS;
pub const BOOT_GENERATION_POLICY_RULES: usize =
    BOOT_GENERATION_POLICY_SETS * MAX_INVOCATION_POLICY_RULES_PER_SET;
type BootGenerationPolicyRegistry =
    InvocationPolicyRegistry<BOOT_GENERATION_POLICY_SETS, BOOT_GENERATION_POLICY_RULES>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootGenerationPhase {
    Empty,
    BlueprintDerived,
    InventoryBound,
    CapacityReserved,
    /// Every per-root receipt is present, but no joint resident receipt exists yet.
    RootReceiptsComplete,
    /// The joint receipt is durable and the Rust source borrow is gone; HiveBase has not yet
    /// acknowledged exact-idempotent revocation of the protected source lease.
    SourceReleasePending,
    RootsMaterialized,
    PmHandoffSealed,
    Active,
    Unhealthy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootGenerationLedgerError {
    Busy,
    GenerationIdExhausted,
    WrongPhase,
    WrongGeneration,
    WrongBundle,
    WrongSourceLease,
    StaleSourceLease,
    InvalidInventoryBinding,
    InvalidCapacityReceipt,
    InvalidRootReceipt,
    DuplicateRootReceipt,
    ResidentReceiptMissing,
    InvalidPmHandoff,
    WrongCoordinator,
    RootAlreadyStarted,
    DependencyNotReady,
    RootNotStarted,
    InvalidReadyReceipt,
    InvalidFailureFact,
    UnknownRootProcess,
    InvalidRollbackReceipt,
    WaitAuthorityRejected(KernelStatus),
}

/// BootGeneration-scoped device/resource operation namespace. It is issued exactly once from the
/// authenticated Frozen-inventory floor and shared by boot activation, post-start activation,
/// MMIO, DMA and revoke transactions. An operation becomes retry state only after its owning
/// transaction has persisted it; the number itself grants no device authority.
#[must_use = "the unique device operation namespace must remain owned for the BootGeneration"]
pub(crate) struct DeviceGatewayOperationAuthority {
    next_operation: u64,
}

impl DeviceGatewayOperationAuthority {
    const fn from_inventory_floor(first: u64) -> Option<Self> {
        if first == 0 {
            None
        } else {
            Some(Self {
                next_operation: first,
            })
        }
    }

    pub(crate) fn mint(&mut self) -> Result<DeviceGatewayOperationId, KernelStatus> {
        let operation = DeviceGatewayOperationId::new(self.next_operation)
            .ok_or(KernelStatus::ResourceExhausted)?;
        self.next_operation = self.next_operation.checked_add(1).unwrap_or(0);
        Ok(operation)
    }

    #[cfg(test)]
    pub(crate) const fn from_floor_for_test(first: u64) -> Option<Self> {
        Self::from_inventory_floor(first)
    }
}

/// Opaque evidence that the one boot materializer journal held every authority reservation needed
/// by one exact blueprint before publication.
///
/// The ledger deliberately does not invent page-table-page or audit-slot counts. A prepared VM
/// leaf is the authority fact for its exact page-table path; durable audit capacity belongs to the
/// later AUDIT authority. `reservation_digest` binds the materializer's canonical lifecycle,
/// AddressSpace, mapping-slot, resident-slot, VM-leaf, object and initial-handle facts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootCapacityReservationReceipt {
    generation: BootGenerationId,
    bundle_digest: [u8; 32],
    source_lease_epoch: u64,
    requirements: BootGenerationRequirements,
    reservation_digest: [u8; 32],
}

impl BootCapacityReservationReceipt {
    pub(crate) fn from_materializer(
        generation: BootGenerationId,
        bundle_digest: [u8; 32],
        source_lease_epoch: u64,
        requirements: BootGenerationRequirements,
        reservation_digest: [u8; 32],
    ) -> Option<Self> {
        if source_lease_epoch == 0
            || digest_is_zero(&bundle_digest)
            || digest_is_zero(&reservation_digest)
        {
            return None;
        }
        Some(Self {
            generation,
            bundle_digest,
            source_lease_epoch,
            requirements,
            reservation_digest,
        })
    }
}

/// Opaque evidence for one fully Wired, still-unpublished root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootRootMaterializationReceipt {
    generation: BootGenerationId,
    bundle_digest: [u8; 32],
    source_lease_epoch: u64,
    root_index: u32,
    role: RootRoleId,
    root_input_digest: [u8; 32],
    process: ObjectRef,
    thread: ObjectRef,
    address_space: AddressSpaceId,
    launch_authority: ObjectRef,
    launch_operation: crate::lifecycle::LaunchOperationId,
    start_permit: ObjectRef,
    expected_context: BoundExecutionContext,
    prepared_lifecycle_epoch: LifecycleEpoch,
    final_layout_digest: [u8; 32],
    initial_handle_table: HandleTableSnapshotId,
    resident_pages: u64,
    resident_attachments: u64,
    materialization_digest: [u8; 32],
}

impl BootRootMaterializationReceipt {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_materializer(
        generation: BootGenerationId,
        bundle_digest: [u8; 32],
        source_lease_epoch: u64,
        root_index: u32,
        role: RootRoleId,
        root_input_digest: [u8; 32],
        process: ObjectRef,
        thread: ObjectRef,
        address_space: AddressSpaceId,
        launch_authority: ObjectRef,
        launch_operation: crate::lifecycle::LaunchOperationId,
        start_permit: ObjectRef,
        expected_context: BoundExecutionContext,
        prepared_lifecycle_epoch: LifecycleEpoch,
        final_layout_digest: [u8; 32],
        initial_handle_table: HandleTableSnapshotId,
        resident_pages: u64,
        resident_attachments: u64,
        materialization_digest: [u8; 32],
    ) -> Option<Self> {
        if source_lease_epoch == 0
            || root_index >= MAX_BOOT_ROOTS as u32
            || process.kind != HandleType::Process
            || process.generation == 0
            || thread.kind != HandleType::Thread
            || thread.generation == 0
            || launch_authority.kind != HandleType::LaunchAuthority
            || launch_authority.generation == 0
            || launch_operation.raw() == 0
            || start_permit.kind != HandleType::StartPermit
            || start_permit.generation == 0
            || address_space.generation == 0
            || expected_context.process != process
            || expected_context.subject != (ExecutionSubject::BootRoot { generation, role })
            || digest_is_zero(&bundle_digest)
            || digest_is_zero(&root_input_digest)
            || digest_is_zero(&final_layout_digest)
            || digest_is_zero(&initial_handle_table.bytes())
            || digest_is_zero(&materialization_digest)
        {
            return None;
        }
        Some(Self {
            generation,
            bundle_digest,
            source_lease_epoch,
            root_index,
            role,
            root_input_digest,
            process,
            thread,
            address_space,
            launch_authority,
            launch_operation,
            start_permit,
            expected_context,
            prepared_lifecycle_epoch,
            final_layout_digest,
            initial_handle_table,
            resident_pages,
            resident_attachments,
            materialization_digest,
        })
    }

    pub const fn process(self) -> ObjectRef {
        self.process
    }

    pub const fn thread(self) -> ObjectRef {
        self.thread
    }

    pub const fn start_permit(self) -> ObjectRef {
        self.start_permit
    }

    pub(crate) const fn generation(self) -> BootGenerationId {
        self.generation
    }

    pub(crate) const fn source_lease_epoch(self) -> u64 {
        self.source_lease_epoch
    }

    pub(crate) const fn root_index(self) -> u32 {
        self.root_index
    }

    pub(crate) const fn role(self) -> RootRoleId {
        self.role
    }

    pub(crate) const fn address_space(self) -> AddressSpaceId {
        self.address_space
    }

    pub(crate) const fn launch_authority(self) -> ObjectRef {
        self.launch_authority
    }

    pub(crate) const fn expected_context(self) -> BoundExecutionContext {
        self.expected_context
    }

    pub(crate) const fn prepared_lifecycle_epoch(self) -> LifecycleEpoch {
        self.prepared_lifecycle_epoch
    }

    pub(crate) const fn final_layout_digest(self) -> [u8; 32] {
        self.final_layout_digest
    }

    pub(crate) const fn initial_handle_table(self) -> HandleTableSnapshotId {
        self.initial_handle_table
    }

    pub(crate) const fn launch_operation(self) -> crate::lifecycle::LaunchOperationId {
        self.launch_operation
    }

    pub(crate) const fn root_input_digest(self) -> [u8; 32] {
        self.root_input_digest
    }

    pub(crate) const fn resident_pages(self) -> u64 {
        self.resident_pages
    }

    pub(crate) const fn resident_attachments(self) -> u64 {
        self.resident_attachments
    }

    pub(crate) const fn materialization_digest(self) -> [u8; 32] {
        self.materialization_digest
    }
}

/// Joint receipt that lets HiveBase revoke the exact boot source lease after every root became
/// resident.  It contains no disk offset or authority handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootResidentMaterializationReceipt {
    generation: BootGenerationId,
    source_lease_epoch: u64,
    bundle_digest: [u8; 32],
    root_mask: u16,
    resident_pages: u64,
    resident_attachments: u64,
    root_set_digest: [u8; 32],
    materialized_operation_digest: [u8; 32],
}

impl BootResidentMaterializationReceipt {
    pub const fn generation(self) -> BootGenerationId {
        self.generation
    }

    pub const fn source_lease_epoch(self) -> u64 {
        self.source_lease_epoch
    }

    pub const fn bundle_digest(self) -> [u8; 32] {
        self.bundle_digest
    }

    pub const fn root_set_digest(self) -> [u8; 32] {
        self.root_set_digest
    }

    pub const fn materialized_operation_digest(self) -> [u8; 32] {
        self.materialized_operation_digest
    }
}

/// Exact PM-table seal emitted by the boot-only handle-staging composite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootPmHandoffReceipt {
    generation: BootGenerationId,
    bundle_digest: [u8; 32],
    pm_process: ObjectRef,
    pm_initial_table: HandleTableSnapshotId,
    pinned_permit_mask: u16,
    handoff_digest: [u8; 32],
}

impl BootPmHandoffReceipt {
    #[cfg(test)]
    pub(crate) fn from_materializer(
        generation: BootGenerationId,
        bundle_digest: [u8; 32],
        pm_process: ObjectRef,
        pm_initial_table: HandleTableSnapshotId,
        pinned_permit_mask: u16,
        handoff_digest: [u8; 32],
    ) -> Option<Self> {
        if pm_process.kind != HandleType::Process
            || pm_process.generation == 0
            || digest_is_zero(&bundle_digest)
            || digest_is_zero(&handoff_digest)
        {
            return None;
        }
        Some(Self {
            generation,
            bundle_digest,
            pm_process,
            pm_initial_table,
            pinned_permit_mask,
            handoff_digest,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootGenerationRollbackReceipt {
    generation: BootGenerationId,
    bundle_digest: [u8; 32],
    source_lease_epoch: u64,
    released_objects: u32,
    released_mappings: u32,
    released_pages: u64,
    released_root_launches: u32,
    released_address_spaces: u32,
    rollback_digest: [u8; 32],
}

impl BootGenerationRollbackReceipt {
    #[allow(clippy::too_many_arguments)]
    pub(crate) const fn from_materializer_cleanup(
        generation: BootGenerationId,
        bundle_digest: [u8; 32],
        source_lease_epoch: u64,
        released_objects: u32,
        released_mappings: u32,
        released_pages: u64,
        released_root_launches: u32,
        released_address_spaces: u32,
        rollback_digest: [u8; 32],
    ) -> Option<Self> {
        if source_lease_epoch == 0
            || digest_is_zero(&bundle_digest)
            || digest_is_zero(&rollback_digest)
        {
            return None;
        }
        Some(Self {
            generation,
            bundle_digest,
            source_lease_epoch,
            released_objects,
            released_mappings,
            released_pages,
            released_root_launches,
            released_address_spaces,
            rollback_digest,
        })
    }

    #[cfg(test)]
    pub(crate) const fn from_test(
        generation: BootGenerationId,
        bundle_digest: [u8; 32],
        source_lease_epoch: u64,
        rollback_digest: [u8; 32],
    ) -> Option<Self> {
        Self::from_materializer_cleanup(
            generation,
            bundle_digest,
            source_lease_epoch,
            0,
            0,
            0,
            0,
            0,
            rollback_digest,
        )
    }

    pub const fn generation(self) -> BootGenerationId {
        self.generation
    }

    pub const fn source_lease_epoch(self) -> u64 {
        self.source_lease_epoch
    }

    pub const fn bundle_digest(self) -> [u8; 32] {
        self.bundle_digest
    }

    pub const fn rollback_digest(self) -> [u8; 32] {
        self.rollback_digest
    }
}

/// Receipt produced by the typed Ready gate for one exact already-started root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootRootReadyReceipt {
    generation: BootGenerationId,
    root_index: u32,
    process: ObjectRef,
    start_commit_sequence: u64,
    ready_contract_digest: [u8; 32],
}

/// Opaque terminal result from the same typed Ready gate that would otherwise mint Ready.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootRootReadyFailureReceipt {
    generation: BootGenerationId,
    root_index: u32,
    process: ObjectRef,
    start_commit_sequence: u64,
    failure_digest: [u8; 32],
}

/// Latest bounded observation for SYSTEM MM while it is Live but has not published its first
/// Ready. This is audit state only: it grants no cleanup, termination, retry or handoff authority.
/// A later successful Ready seals the value as history without changing its identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootMmInitializationDiagnostic {
    generation: BootGenerationId,
    root_index: u32,
    handoff: BootMemoryHandoffArmedFact,
    stage: MmInitializationFailureStage,
    status: KernelStatus,
    failure_digest: [u8; 32],
    first_observed_at: Deadline,
    last_observed_at: Deadline,
    retry_count: u32,
}

impl BootMmInitializationDiagnostic {
    pub(crate) const fn generation(self) -> BootGenerationId {
        self.generation
    }

    pub(crate) const fn root_index(self) -> u32 {
        self.root_index
    }

    pub(crate) const fn start(self) -> StartFact {
        self.handoff.start()
    }

    pub(crate) const fn handoff_object(self) -> ObjectRef {
        self.handoff.object()
    }

    pub(crate) const fn stage(self) -> MmInitializationFailureStage {
        self.stage
    }

    pub(crate) const fn status(self) -> KernelStatus {
        self.status
    }

    pub(crate) const fn failure_digest(self) -> [u8; 32] {
        self.failure_digest
    }

    pub(crate) const fn first_observed_at(self) -> Deadline {
        self.first_observed_at
    }

    pub(crate) const fn last_observed_at(self) -> Deadline {
        self.last_observed_at
    }

    pub(crate) const fn retry_count(self) -> u32 {
        self.retry_count
    }
}

impl BootRootReadyFailureReceipt {
    #[cfg(test)]
    pub(crate) fn from_ready_gate(
        generation: BootGenerationId,
        root_index: u32,
        process: ObjectRef,
        start_commit_sequence: u64,
        failure_digest: [u8; 32],
    ) -> Option<Self> {
        if root_index >= MAX_BOOT_ROOTS as u32
            || process.kind != HandleType::Process
            || process.generation == 0
            || start_commit_sequence == 0
            || digest_is_zero(&failure_digest)
        {
            return None;
        }
        Some(Self {
            generation,
            root_index,
            process,
            start_commit_sequence,
            failure_digest,
        })
    }
}

impl BootRootReadyReceipt {
    #[cfg(test)]
    pub(crate) fn from_ready_gate(
        generation: BootGenerationId,
        root_index: u32,
        process: ObjectRef,
        start_commit_sequence: u64,
        ready_contract_digest: [u8; 32],
    ) -> Option<Self> {
        if root_index >= MAX_BOOT_ROOTS as u32
            || process.kind != HandleType::Process
            || process.generation == 0
            || start_commit_sequence == 0
            || digest_is_zero(&ready_contract_digest)
        {
            return None;
        }
        Some(Self {
            generation,
            root_index,
            process,
            start_commit_sequence,
            ready_contract_digest,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootGenerationUnhealthyReason {
    RootStartFailed,
    RootReadyFailed,
    RootLost,
    PmLost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootGenerationHealth {
    pub generation: BootGenerationId,
    pub started_mask: u16,
    pub ready_mask: u16,
    pub unhealthy: Option<(u32, BootGenerationUnhealthyReason)>,
}

/// A ledger mutation and the scheduler work made visible by the same readiness linearization.
/// Callers must deliver every returned WaitId before releasing their outer scheduler gate.
#[must_use = "boot readiness wakes must be delivered to the scheduler"]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct BootGenerationWaitCommit<T, const THREADS: usize> {
    value: T,
    wakes: WakeBatch<THREADS>,
}

impl<T, const THREADS: usize> BootGenerationWaitCommit<T, THREADS> {
    pub(crate) fn new(value: T, wakes: WakeBatch<THREADS>) -> Self {
        Self { value, wakes }
    }

    pub(crate) fn into_parts(self) -> (T, WakeBatch<THREADS>) {
        (self.value, self.wakes)
    }

    pub(crate) const fn value(&self) -> &T {
        &self.value
    }

    pub(crate) const fn wakes(&self) -> &WakeBatch<THREADS> {
        &self.wakes
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BootRootStartPlan {
    generation: BootGenerationId,
    transition_sequence: u64,
    root_index: u32,
    expected_process: ObjectRef,
    expected_thread: ObjectRef,
    expected_permit: ObjectRef,
    expected_role: RootRoleId,
    expected_address_space: AddressSpaceId,
    expected_launch_authority: ObjectRef,
    expected_launch_operation: crate::lifecycle::LaunchOperationId,
    expected_context: BoundExecutionContext,
    expected_lifecycle_epoch: LifecycleEpoch,
    expected_initial_layout_seal_digest: [u8; 32],
    expected_initial_handle_table: HandleTableSnapshotId,
    permit_wait_source: Option<WaitSourceId>,
}

#[derive(Clone, Copy, Debug)]
struct BootPermitReadinessPublish {
    source: WaitSourceId,
    readiness: u32,
}

#[derive(Clone, Copy, Debug)]
struct BootPermitReadinessPlan {
    transition_sequence: u64,
    publishes: [Option<BootPermitReadinessPublish>; MAX_BOOT_ROOTS],
}

impl BootPermitReadinessPlan {
    const fn empty(transition_sequence: u64) -> Self {
        Self {
            transition_sequence,
            publishes: [None; MAX_BOOT_ROOTS],
        }
    }
}

/// RootsMaterialized -> PmHandoffSealed -> Active(PM Started) 的 joint plan。中间 phase
/// 只存在于同一 exclusive ledger borrow 内；PM Process publication 前两步都已完成。
#[must_use = "PM handoff and root-start plans must commit at the PM StartCommit linearization"]
pub(crate) struct PreparedBootPmStart {
    handoff: BootPmHandoffReceipt,
    root_start: BootRootStartPlan,
    failure_readiness: BootPermitReadinessPlan,
}

/// A non-PM admission plan fixes both legal outcomes before lifecycle publication: success
/// terminalizes this exact StartPermit; any later authority rejection poisons the generation and
/// terminalizes every still-unstarted permit. Both halves are preflighted against one WaitCore
/// sequence domain before the operation crosses its terminal boundary.
#[must_use = "a prepared root start must commit either success or generation-terminal failure"]
pub(crate) struct PreparedBootRootStart {
    root_start: BootRootStartPlan,
    success_readiness: BootPermitReadinessPlan,
    failure_readiness: BootPermitReadinessPlan,
}

/// Exact non-PM root abandonment selected only by the StartPermit held by PM. Unlike a start
/// admission this plan never requires the root's dependencies to be Ready: Close is a terminal
/// generation operation, not an alternate launch order.
#[must_use = "a prepared root abandonment must commit with the exact D90 StartFailed fact"]
pub(crate) struct PreparedBootRootAbandon {
    root_start: BootRootStartPlan,
    failure_readiness: BootPermitReadinessPlan,
}

#[derive(Clone, Copy)]
enum BootPmTerminationKind {
    Lost,
    ReadyFailed(BootRootReadyFailureReceipt),
}

/// Generation-wide PM termination admission. The canonical root array contains exactly the
/// non-PM roots that have never crossed StartCommit; lifecycle decides which still require
/// physical BootStaged cleanup and which already hold an exact terminal D90 fact. ReadyFailed
/// carries its typed gate receipt and cannot be committed as an ordinary PmLost event.
#[must_use = "a prepared PM termination must commit with the exact PM D90 termination fact"]
pub(crate) struct PreparedBootPmTermination {
    transition_sequence: u64,
    pm_root: BootRootStartPlan,
    unstarted_roots: [Option<BootRootStartPlan>; MAX_BOOT_ROOTS],
    kind: BootPmTerminationKind,
    terminal_readiness: Option<BootPermitReadinessPlan>,
}

#[derive(Clone, Copy)]
enum BootRootTerminationKind {
    Lost,
    ReadyFailed(BootRootReadyFailureReceipt),
}

/// Generation-aware D90 admission for one already-started non-PM root. Terminal readiness is
/// present only when this termination is the Active generation's first failure; later roots keep
/// the original unhealthy cause while still appending their exact per-root facts. Ready failure
/// carries the typed gate receipt and is therefore not interchangeable with ordinary root loss.
#[must_use = "a prepared boot root termination must commit with the exact D90 termination fact"]
pub(crate) struct PreparedBootRootTermination {
    transition_sequence: u64,
    root: BootRootStartPlan,
    kind: BootRootTerminationKind,
    terminal_readiness: Option<BootPermitReadinessPlan>,
}

/// Armed handoff、MM private import 与 generation Ready 的短生命 joint plan。
/// 它不拥有 registry；只把 handoff authority 的 exact fact 固定到当前 ledger transition。
#[must_use = "MM handoff readiness must commit after registry ownership transfer"]
pub(crate) struct PreparedBootMmReady {
    transition_sequence: u64,
    root_index: u32,
    fact: BootMemoryHandoffCommitFact,
    handoff_digest: [u8; 32],
    memory_control_fact: ActiveMemoryControlFact,
    memory_control_digest: [u8; 32],
    readiness: BootPermitReadinessPlan,
}

impl BootRootStartPlan {
    pub(crate) const fn generation(self) -> BootGenerationId {
        self.generation
    }

    pub(crate) const fn root_index(self) -> u32 {
        self.root_index
    }

    pub(crate) const fn process(self) -> ObjectRef {
        self.expected_process
    }

    pub(crate) const fn thread(self) -> ObjectRef {
        self.expected_thread
    }

    pub(crate) const fn permit(self) -> ObjectRef {
        self.expected_permit
    }

    pub(crate) const fn role(self) -> RootRoleId {
        self.expected_role
    }

    pub(crate) const fn address_space(self) -> AddressSpaceId {
        self.expected_address_space
    }

    pub(crate) const fn launch_authority(self) -> ObjectRef {
        self.expected_launch_authority
    }

    pub(crate) const fn launch_operation(self) -> crate::lifecycle::LaunchOperationId {
        self.expected_launch_operation
    }

    pub(crate) const fn context(self) -> BoundExecutionContext {
        self.expected_context
    }

    pub(crate) const fn lifecycle_epoch(self) -> LifecycleEpoch {
        self.expected_lifecycle_epoch
    }

    pub(crate) const fn initial_layout_seal_digest(self) -> [u8; 32] {
        self.expected_initial_layout_seal_digest
    }

    pub(crate) const fn initial_handle_table(self) -> HandleTableSnapshotId {
        self.expected_initial_handle_table
    }
}

impl PreparedBootPmStart {
    pub(crate) const fn root_start(&self) -> BootRootStartPlan {
        self.root_start
    }
}

impl PreparedBootRootStart {
    pub(crate) const fn root_start(&self) -> BootRootStartPlan {
        self.root_start
    }
}

impl PreparedBootRootAbandon {
    pub(crate) const fn root_start(&self) -> BootRootStartPlan {
        self.root_start
    }
}

impl PreparedBootPmTermination {
    pub(crate) const fn pm_root(&self) -> BootRootStartPlan {
        self.pm_root
    }

    pub(crate) const fn unstarted_roots(&self) -> &[Option<BootRootStartPlan>; MAX_BOOT_ROOTS] {
        &self.unstarted_roots
    }
}

impl PreparedBootRootTermination {
    pub(crate) const fn root(&self) -> BootRootStartPlan {
        self.root
    }
}

/// Short-lived transaction that owns the authenticated source borrow while roots are copied and
/// sealed.  Dropping it early does not clear the ledger or release the HiveBase lease: the ledger
/// remains pre-publication and can only be cleared by an exact rollback receipt.
pub struct BootGenerationMaterialization<'source, 'ledger> {
    ledger: &'ledger mut BootGenerationLedger,
    source: Option<BootGenerationMaterializationSource<'source>>,
    generation: BootGenerationId,
}

impl<'source> BootGenerationMaterialization<'source, '_> {
    pub const fn generation(&self) -> BootGenerationId {
        self.generation
    }

    /// Exact generation-owned policy registry used by boot Endpoint producers. The registry is
    /// not supplied by the materializer caller and cannot outlive this ledger borrow.
    pub(crate) fn invocation_policies(
        &self,
    ) -> Result<&BootGenerationPolicyRegistry, BootGenerationLedgerError> {
        self.ledger.invocation_policies(self.generation)
    }

    /// Mutable producer view available only while this source-owning materialization transaction
    /// remains live. Runtime dispatch receives no mutable registry access.
    pub(crate) fn invocation_policies_mut(
        &mut self,
    ) -> Result<&mut BootGenerationPolicyRegistry, BootGenerationLedgerError> {
        self.ledger.invocation_policies_mut(self.generation)
    }

    pub fn blueprint(&self) -> BootGenerationBlueprint {
        self.source
            .as_ref()
            .map(BootGenerationMaterializationSource::blueprint)
            .or(self.ledger.blueprint)
            .expect("materialization transaction has a blueprint")
    }

    /// Exact protected-source lease that remains borrowed by this transaction. Boot page
    /// identities bind this epoch before any backing exists; once resident materialization
    /// consumes the source, the transaction deliberately stops exposing it.
    pub fn source_lease(
        &self,
    ) -> Result<shared::boot_bundle::BootBundleSourceLeaseReceipt, BootGenerationLedgerError> {
        self.source
            .as_ref()
            .map(BootGenerationMaterializationSource::source_lease)
            .ok_or(BootGenerationLedgerError::WrongSourceLease)
    }

    /// Borrow one exact root from the still-live authenticated source.  Once the resident receipt
    /// has consumed that source, no bundle bytes can be recovered through the ledger.
    pub fn root(
        &self,
        root_index: usize,
    ) -> Result<BootRootMaterializationSource<'source>, BootGenerationLedgerError> {
        self.source
            .as_ref()
            .ok_or(BootGenerationLedgerError::WrongSourceLease)?
            .root(root_index)
            .map_err(|_| BootGenerationLedgerError::InvalidRootReceipt)
    }

    /// Borrow the exact semantic-policy approval for one signed initial-handle intent. This
    /// remains a read-only proof tied to the protected source borrow; it is not a GrantCeiling.
    pub(crate) fn initial_handle_approval(
        &self,
        root_index: usize,
        handle_index: usize,
    ) -> Result<BootInitialHandleGrantApproval<'_>, BootGenerationLedgerError> {
        self.source
            .as_ref()
            .ok_or(BootGenerationLedgerError::WrongSourceLease)?
            .initial_handle_approval(root_index, handle_index)
            .map_err(|_| BootGenerationLedgerError::InvalidRootReceipt)
    }

    /// Record the exact HiveBase `Discovered -> Bound` response before any capacity authority is
    /// mutated. The response itself is not authority; its producer must be the authenticated
    /// boot-private handoff session.
    pub(crate) fn record_inventory_bound(
        &mut self,
        receipt: BootInventoryBoundReceipt,
    ) -> Result<(), BootGenerationLedgerError> {
        self.ledger.record_inventory_bound(receipt)
    }

    /// The ClockEpoch derived from the exact InventoryBound fact. This remains a read-only
    /// projection of the ledger; it does not mint a clock view or permit timer access.
    pub(crate) fn boot_clock_epoch(&self) -> Result<u32, BootGenerationLedgerError> {
        self.ledger.boot_clock_epoch()
    }

    #[cfg(test)]
    pub fn record_capacity_reserved(
        &mut self,
        receipt: BootCapacityReservationReceipt,
    ) -> Result<(), BootGenerationLedgerError> {
        self.ledger.record_capacity_reserved(receipt)
    }

    #[cfg(test)]
    pub fn record_root_materialized(
        &mut self,
        receipt: BootRootMaterializationReceipt,
    ) -> Result<(), BootGenerationLedgerError> {
        self.ledger.record_root_materialized(receipt)
    }

    /// Atomically publish one already-verified materializer journal into the generation ledger.
    /// Every check is effect-free; only after the whole capacity/root set and source binding pass
    /// does the ledger cross the three internal milestones and consume the Rust source borrow.
    pub(crate) fn commit_verified_resident_set(
        &mut self,
        capacity: BootCapacityReservationReceipt,
        roots: [Option<BootRootMaterializationReceipt>; MAX_BOOT_ROOTS],
    ) -> Result<BootResidentMaterializationReceipt, BootGenerationLedgerError> {
        if let Some(receipt) = self.ledger.resident_receipt {
            return if self.ledger.capacity == Some(capacity) && self.ledger.roots == roots {
                Ok(receipt)
            } else {
                Err(BootGenerationLedgerError::InvalidRootReceipt)
            };
        }
        let source = self
            .source
            .as_ref()
            .ok_or(BootGenerationLedgerError::WrongSourceLease)?;
        let receipt =
            self.ledger
                .commit_verified_resident_set(self.generation, source, capacity, roots)?;
        self.source = None;
        Ok(receipt)
    }

    /// Close the complete resident root set. On success the source borrow is consumed; dropping
    /// this transaction then returns access to the lifetime-free ledger and permits the caller to
    /// present the receipt to HiveBase. On failure the source remains owned here.
    #[cfg(test)]
    pub fn complete_resident_materialization(
        &mut self,
    ) -> Result<BootResidentMaterializationReceipt, BootGenerationLedgerError> {
        if let Some(receipt) = self.ledger.resident_receipt {
            return Ok(receipt);
        }
        let source = self
            .source
            .as_ref()
            .ok_or(BootGenerationLedgerError::WrongSourceLease)?;
        let receipt = self
            .ledger
            .complete_resident_materialization(self.generation, source)?;
        self.source = None;
        Ok(receipt)
    }
}

/// M1 owns one generation slot.  A second begin is impossible until a pre-publication rollback
/// receipt clears the first; an Active/Unhealthy generation is terminal until reboot.
pub struct BootGenerationLedger {
    next_generation: Option<u64>,
    last_source_lease_epoch: u64,
    phase: BootGenerationPhase,
    transition_sequence: u64,
    generation: Option<BootGenerationId>,
    policy_generation: Option<BootGenerationId>,
    invocation_policies: MaybeUninit<BootGenerationPolicyRegistry>,
    source_lease: Option<shared::boot_bundle::BootBundleSourceLeaseReceipt>,
    blueprint: Option<BootGenerationBlueprint>,
    inventory_bound: Option<BootInventoryBoundReceipt>,
    capacity: Option<BootCapacityReservationReceipt>,
    roots: [Option<BootRootMaterializationReceipt>; MAX_BOOT_ROOTS],
    resident_receipt: Option<BootResidentMaterializationReceipt>,
    inventory_frozen: Option<BootInventoryFrozenReceipt>,
    device_operations_issued: bool,
    last_source_rollback_receipt: Option<BootBundleSourceRollbackReceipt>,
    last_inventory_failed_receipt: Option<BootInventoryFailedReceipt>,
    pm_handoff: Option<BootPmHandoffReceipt>,
    mm_handoff_fact: Option<BootMemoryHandoffCommitFact>,
    mm_handoff_digest: [u8; 32],
    mm_memory_control_fact: Option<ActiveMemoryControlFact>,
    mm_memory_control_digest: [u8; 32],
    mm_initialization_diagnostic: Option<BootMmInitializationDiagnostic>,
    started_mask: u16,
    ready_mask: u16,
    start_sequences: [u64; MAX_BOOT_ROOTS],
    start_lifecycle_epochs: [Option<LifecycleEpoch>; MAX_BOOT_ROOTS],
    ready_contract_digests: [[u8; 32]; MAX_BOOT_ROOTS],
    /// One kernel-private wait facet for every non-PM StartPermit. The source identity never
    /// enters a HandleTable or receipt; the exact StartPermit remains the only user-visible key.
    start_permit_wait_sources: [Option<WaitSourceId>; MAX_BOOT_ROOTS],
    unhealthy: Option<(u32, BootGenerationUnhealthyReason)>,
    root_termination_facts: [Option<TerminationFact>; MAX_BOOT_ROOTS],
    ready_failure_facts: [Option<BootRootReadyFailureReceipt>; MAX_BOOT_ROOTS],
    last_rollback_receipt: Option<BootGenerationRollbackReceipt>,
}

impl BootGenerationLedger {
    pub const fn new() -> Self {
        Self {
            next_generation: Some(1),
            last_source_lease_epoch: 0,
            phase: BootGenerationPhase::Empty,
            transition_sequence: 0,
            generation: None,
            policy_generation: None,
            invocation_policies: MaybeUninit::uninit(),
            source_lease: None,
            blueprint: None,
            inventory_bound: None,
            capacity: None,
            roots: [None; MAX_BOOT_ROOTS],
            resident_receipt: None,
            inventory_frozen: None,
            device_operations_issued: false,
            last_source_rollback_receipt: None,
            last_inventory_failed_receipt: None,
            pm_handoff: None,
            mm_handoff_fact: None,
            mm_handoff_digest: [0; 32],
            mm_memory_control_fact: None,
            mm_memory_control_digest: [0; 32],
            mm_initialization_diagnostic: None,
            started_mask: 0,
            ready_mask: 0,
            start_sequences: [0; MAX_BOOT_ROOTS],
            start_lifecycle_epochs: [None; MAX_BOOT_ROOTS],
            ready_contract_digests: [[0; 32]; MAX_BOOT_ROOTS],
            start_permit_wait_sources: [None; MAX_BOOT_ROOTS],
            unhealthy: None,
            root_termination_facts: [None; MAX_BOOT_ROOTS],
            ready_failure_facts: [None; MAX_BOOT_ROOTS],
            last_rollback_receipt: None,
        }
    }

    /// Initialize the ledger directly in its final storage.
    ///
    /// The embedded invocation-policy registry makes this type too large to construct as a
    /// temporary on the kernel boot stack. Callers that own static or heap-backed storage must
    /// use this entry point instead of moving the result of [`Self::new`] into place.
    pub(crate) fn init_into(target: &mut MaybeUninit<Self>) {
        let this = target.as_mut_ptr();
        // SAFETY: `target` is uninitialized storage for one `Self`; every field is written exactly
        // once below, and no reference to the partially initialized value escapes.
        unsafe {
            core::ptr::addr_of_mut!((*this).next_generation).write(Some(1));
            core::ptr::addr_of_mut!((*this).last_source_lease_epoch).write(0);
            core::ptr::addr_of_mut!((*this).phase).write(BootGenerationPhase::Empty);
            core::ptr::addr_of_mut!((*this).transition_sequence).write(0);
            core::ptr::addr_of_mut!((*this).generation).write(None);
            core::ptr::addr_of_mut!((*this).policy_generation).write(None);
            core::ptr::addr_of_mut!((*this).invocation_policies).write(MaybeUninit::uninit());
            core::ptr::addr_of_mut!((*this).source_lease).write(None);
            core::ptr::addr_of_mut!((*this).blueprint).write(None);
            core::ptr::addr_of_mut!((*this).inventory_bound).write(None);
            core::ptr::addr_of_mut!((*this).capacity).write(None);
            core::ptr::addr_of_mut!((*this).roots).write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).resident_receipt).write(None);
            core::ptr::addr_of_mut!((*this).inventory_frozen).write(None);
            core::ptr::addr_of_mut!((*this).device_operations_issued).write(false);
            core::ptr::addr_of_mut!((*this).last_source_rollback_receipt).write(None);
            core::ptr::addr_of_mut!((*this).last_inventory_failed_receipt).write(None);
            core::ptr::addr_of_mut!((*this).pm_handoff).write(None);
            core::ptr::addr_of_mut!((*this).mm_handoff_fact).write(None);
            core::ptr::addr_of_mut!((*this).mm_handoff_digest).write([0; 32]);
            core::ptr::addr_of_mut!((*this).mm_memory_control_fact).write(None);
            core::ptr::addr_of_mut!((*this).mm_memory_control_digest).write([0; 32]);
            core::ptr::addr_of_mut!((*this).mm_initialization_diagnostic).write(None);
            core::ptr::addr_of_mut!((*this).started_mask).write(0);
            core::ptr::addr_of_mut!((*this).ready_mask).write(0);
            core::ptr::addr_of_mut!((*this).start_sequences).write([0; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).start_lifecycle_epochs).write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).ready_contract_digests)
                .write([[0; 32]; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).start_permit_wait_sources)
                .write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).unhealthy).write(None);
            core::ptr::addr_of_mut!((*this).root_termination_facts).write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).ready_failure_facts).write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).last_rollback_receipt).write(None);
        }
    }

    pub const fn phase(&self) -> BootGenerationPhase {
        self.phase
    }

    pub const fn generation(&self) -> Option<BootGenerationId> {
        self.generation
    }

    #[cfg(test)]
    pub(crate) fn invocation_policy_state(&self) -> Option<(BootGenerationId, usize, usize)> {
        let generation = self.policy_generation?;
        let policies = self
            .invocation_policies(generation)
            .expect("published policy generation must match the ledger");
        Some((
            generation,
            policies.installed_sets(),
            policies.installed_rules(),
        ))
    }

    /// Observe the generation only while this M1 owner admits ordinary runtime operations.
    ///
    /// This value is not authority and does not validate a caller identity. The production
    /// composite must obtain its StartFact directly from the jointly borrowed lifecycle owner and
    /// match BootRoot subject/issuer itself. Recovery/teardown paths use separate explicit gates.
    #[doc(hidden)]
    pub fn active_runtime_generation(&self) -> Result<BootGenerationId, KernelStatus> {
        if self.phase != BootGenerationPhase::Active {
            return Err(KernelStatus::UnsupportedOperation);
        }
        let generation = self.generation.ok_or(KernelStatus::UnsupportedOperation)?;
        if self.policy_generation != Some(generation) {
            return Err(KernelStatus::StalePermit);
        }
        Ok(generation)
    }

    /// Classify one exact started BootRoot in the Active generation for the Ready route.
    ///
    /// This is deliberately a read-only provenance check: it does not mint a receipt or expose
    /// the root index to the caller. A process is eligible for the route only when its resident
    /// root receipt, generation, started bit and lifecycle epoch all agree. Unknown or stale
    /// process identities cannot be treated as ordinary roots by default.
    pub(crate) fn active_runtime_root_is_mm(
        &self,
        process: ObjectRef,
    ) -> Result<bool, KernelStatus> {
        let generation = self.active_runtime_generation()?;
        if process.kind != HandleType::Process || process.generation == 0 {
            return Err(KernelStatus::WrongHandleType);
        }
        let blueprint = self.blueprint.ok_or(KernelStatus::StalePermit)?;
        if blueprint.root_count == 0
            || blueprint.root_count > MAX_BOOT_ROOTS as u32
            || blueprint.mm_root_index >= blueprint.root_count
        {
            return Err(KernelStatus::StalePermit);
        }
        let root_index = self
            .roots
            .iter()
            .take(blueprint.root_count as usize)
            .position(|root| root.is_some_and(|root| root.process == process))
            .ok_or(KernelStatus::OperationDenied)?;
        let root = self.roots[root_index].ok_or(KernelStatus::StalePermit)?;
        let root_blueprint = blueprint
            .root(root_index)
            .ok_or(KernelStatus::StalePermit)?;
        let root_bit = 1u16 << root_index;
        if self.started_mask & root_bit == 0
            || self.root_termination_facts[root_index].is_some()
            || self.start_lifecycle_epochs[root_index] != Some(root.prepared_lifecycle_epoch())
            || root.generation() != generation
            || root.root_index() as usize != root_index
            || root.role() != root_blueprint.role
            || root.process() != process
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(root_index as u32 == blueprint.mm_root_index)
    }

    /// Rebind an ordinary MemoryControl operation to the exact fact committed by the MM Ready
    /// transaction. Generation equality alone is insufficient: the object, complete StartFact,
    /// InitialHandleTable snapshot, registry digest and ControlEpoch must still be the same fact
    /// whose digest the ledger published.
    pub(crate) fn validate_active_memory_control(
        &self,
        fact: ActiveMemoryControlFact,
    ) -> Result<(), KernelStatus> {
        let generation = self.active_runtime_generation()?;
        if fact.generation() != generation
            || self.mm_memory_control_fact != Some(fact)
            || digest_is_zero(&self.mm_memory_control_digest)
            || self.mm_memory_control_digest != boot_mm_memory_control_digest(fact)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// Re-resolve one started-but-not-Ready BootRoot from the Active generation. This is a
    /// provenance view for pre-Ready runtime composites, not launch authority: the caller must
    /// still validate the live lifecycle, mapping, resident and resource facts owned by their
    /// respective authorities.
    pub(crate) fn active_pre_ready_root_runtime_facts(
        &self,
        start: StartFact,
    ) -> Result<(BootRootBlueprint, BootRootMaterializationReceipt), KernelStatus> {
        self.active_started_root_runtime_facts_inner(start, true)
    }

    /// Resolve any current started root, including an already-Ready Endpoint provider. This is
    /// still provenance-only: the caller must validate the live Endpoint/lifecycle/resource
    /// authorities in the same composite before publishing an effect.
    pub(crate) fn active_started_root_runtime_facts(
        &self,
        start: StartFact,
    ) -> Result<(BootRootBlueprint, BootRootMaterializationReceipt), KernelStatus> {
        self.active_started_root_runtime_facts_inner(start, false)
    }

    fn active_started_root_runtime_facts_inner(
        &self,
        start: StartFact,
        require_pre_ready: bool,
    ) -> Result<(BootRootBlueprint, BootRootMaterializationReceipt), KernelStatus> {
        let generation = self.active_runtime_generation()?;
        let blueprint = self.blueprint.ok_or(KernelStatus::StalePermit)?;
        let root_index = self
            .roots
            .iter()
            .take(blueprint.root_count as usize)
            .position(|root| root.is_some_and(|root| root.process == start.process))
            .ok_or(KernelStatus::OperationDenied)?;
        let root = self.roots[root_index].ok_or(KernelStatus::StalePermit)?;
        let root_blueprint = blueprint
            .root(root_index)
            .ok_or(KernelStatus::StalePermit)?;
        let root_bit = 1u16 << root_index;
        if self.started_mask & root_bit == 0
            || (require_pre_ready && self.ready_mask & root_bit != 0)
            || self.root_termination_facts[root_index].is_some()
            || self.start_lifecycle_epochs[root_index] != Some(start.lifecycle_epoch)
            || root.generation() != generation
            || root.root_index() as usize != root_index
            || root.role() != root_blueprint.role
            || root.process() != start.process
            || root.thread() != start.thread
            || root.address_space() != start.address_space
            || root.expected_context() != start.context
            || start.context.process != start.process
            || start.context.subject
                != (ExecutionSubject::BootRoot {
                    generation,
                    role: root_blueprint.role,
                })
            || start.issuer != (PermitIssuer::BootServiceSet { generation })
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok((root_blueprint, root))
    }

    pub fn begin<'source>(
        &mut self,
        source: BootGenerationMaterializationSource<'source>,
    ) -> Result<
        BootGenerationMaterialization<'source, '_>,
        (
            BootGenerationLedgerError,
            BootGenerationMaterializationSource<'source>,
        ),
    > {
        if self.phase != BootGenerationPhase::Empty || self.policy_generation.is_some() {
            return Err((BootGenerationLedgerError::Busy, source));
        }
        let raw = match self.next_generation {
            Some(raw) => raw,
            None => return Err((BootGenerationLedgerError::GenerationIdExhausted, source)),
        };
        let generation = match BootGenerationId::new(raw) {
            Some(generation) => generation,
            None => return Err((BootGenerationLedgerError::GenerationIdExhausted, source)),
        };
        let source_lease = source.source_lease();
        if source_lease.source_lease_epoch() <= self.last_source_lease_epoch {
            return Err((BootGenerationLedgerError::StaleSourceLease, source));
        }
        BootGenerationPolicyRegistry::init_into(&mut self.invocation_policies, generation);
        self.policy_generation = Some(generation);
        self.next_generation = raw.checked_add(1);
        self.last_source_lease_epoch = source_lease.source_lease_epoch();
        self.blueprint = Some(source.blueprint());
        self.source_lease = Some(source_lease);
        self.generation = Some(generation);
        self.phase = BootGenerationPhase::BlueprintDerived;
        self.bump_transition();
        Ok(BootGenerationMaterialization {
            ledger: self,
            source: Some(source),
            generation,
        })
    }

    fn record_inventory_bound(
        &mut self,
        receipt: BootInventoryBoundReceipt,
    ) -> Result<(), BootGenerationLedgerError> {
        if self.phase == BootGenerationPhase::InventoryBound {
            return if self.inventory_bound == Some(receipt) {
                Ok(())
            } else {
                Err(BootGenerationLedgerError::InvalidInventoryBinding)
            };
        }
        self.require_phase(BootGenerationPhase::BlueprintDerived)?;
        let generation = self.generation.expect("phase has generation");
        let blueprint = self.blueprint.expect("phase has blueprint");
        let source = self.source_lease.expect("phase has source provenance");
        let facts = receipt.facts();
        if facts.boot_generation() != generation.raw()
            || facts.boot_attempt() != source.boot_attempt()
            || facts.boot_attempt() != blueprint.boot_attempt
            // Clock v1 binds ClockEpoch to the durable HiveBase boot-attempt sequence. Never
            // truncate a wider attempt into the Native ABI's u32 epoch domain.
            || u32::try_from(facts.boot_attempt()).is_err()
            || facts.physical_slot_generation() != source.physical_slot_generation()
            || facts.physical_slot_generation() != blueprint.physical_slot_generation
            || facts.source_lease_epoch() != source.source_lease_epoch()
            || facts.bundle_digest() != source.bundle_digest()
            || facts.bundle_digest() != blueprint.bundle_digest
            || receipt.bundle_bytes() != source.bundle_bytes()
            || receipt.generation_sequence() != blueprint.generation_sequence
            || receipt.trust_policy_epoch() != blueprint.trust_policy_epoch
            || receipt.binding_digest() != facts.binding_digest()
            || receipt.source_window_bytes() < receipt.bundle_bytes()
            || receipt.source_window_bytes() % 4096 != 0
            || digest_is_zero(&receipt.response_receipt_digest())
            || digest_is_zero(&receipt.response_message_digest())
        {
            return Err(BootGenerationLedgerError::InvalidInventoryBinding);
        }
        self.inventory_bound = Some(receipt);
        self.phase = BootGenerationPhase::InventoryBound;
        self.bump_transition();
        Ok(())
    }

    fn record_capacity_reserved(
        &mut self,
        receipt: BootCapacityReservationReceipt,
    ) -> Result<(), BootGenerationLedgerError> {
        self.require_phase(BootGenerationPhase::InventoryBound)?;
        self.validate_capacity_receipt(receipt)?;
        self.capacity = Some(receipt);
        self.phase = BootGenerationPhase::CapacityReserved;
        self.bump_transition();
        Ok(())
    }

    fn validate_capacity_receipt(
        &self,
        receipt: BootCapacityReservationReceipt,
    ) -> Result<BootGenerationBlueprint, BootGenerationLedgerError> {
        let blueprint = self.require_binding(
            receipt.generation,
            receipt.bundle_digest,
            receipt.source_lease_epoch,
        )?;
        if receipt.requirements != blueprint.requirements
            || digest_is_zero(&receipt.reservation_digest)
        {
            return Err(BootGenerationLedgerError::InvalidCapacityReceipt);
        }
        Ok(blueprint)
    }

    fn record_root_materialized(
        &mut self,
        receipt: BootRootMaterializationReceipt,
    ) -> Result<(), BootGenerationLedgerError> {
        self.require_phase(BootGenerationPhase::CapacityReserved)?;
        let blueprint = self.require_binding(
            receipt.generation,
            receipt.bundle_digest,
            receipt.source_lease_epoch,
        )?;
        let root = blueprint
            .root(receipt.root_index as usize)
            .ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
        if receipt.role != root.role
            || receipt.root_input_digest != boot_root_input_digest(root)
            || receipt.resident_pages != root.resident_pages()
            || receipt.resident_attachments != root.resident_pages()
        {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        let index = receipt.root_index as usize;
        if self.roots[index].is_some() {
            return Err(BootGenerationLedgerError::DuplicateRootReceipt);
        }
        if self.roots.iter().flatten().any(|existing| {
            existing.process == receipt.process
                || existing.thread == receipt.thread
                || existing.address_space == receipt.address_space
                || existing.launch_authority == receipt.launch_authority
                || existing.start_permit == receipt.start_permit
        }) {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        self.roots[index] = Some(receipt);
        if self.materialized_mask() == all_roots_mask(blueprint.root_count) {
            self.phase = BootGenerationPhase::RootReceiptsComplete;
        }
        self.bump_transition();
        Ok(())
    }

    /// Whole-generation production path. Validation observes no mutable authority state and the
    /// ledger is not changed until capacity, every canonical root and the protected source are
    /// proven to be one exact set.
    fn commit_verified_resident_set(
        &mut self,
        generation: BootGenerationId,
        source: &BootGenerationMaterializationSource<'_>,
        capacity: BootCapacityReservationReceipt,
        roots: [Option<BootRootMaterializationReceipt>; MAX_BOOT_ROOTS],
    ) -> Result<BootResidentMaterializationReceipt, BootGenerationLedgerError> {
        self.require_phase(BootGenerationPhase::InventoryBound)?;
        if generation != self.generation.expect("phase has generation")
            || source.blueprint() != self.blueprint.expect("phase has blueprint")
            || Some(source.source_lease()) != self.source_lease
        {
            return Err(BootGenerationLedgerError::WrongSourceLease);
        }
        let blueprint = self.validate_capacity_receipt(capacity)?;
        if roots
            .iter()
            .skip(blueprint.root_count as usize)
            .any(Option::is_some)
        {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        let mut accepted: [Option<BootRootMaterializationReceipt>; MAX_BOOT_ROOTS] =
            [None; MAX_BOOT_ROOTS];
        for (index, receipt) in roots
            .iter()
            .take(blueprint.root_count as usize)
            .copied()
            .enumerate()
        {
            let receipt = receipt.ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
            let root = blueprint
                .root(index)
                .ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
            if receipt.root_index != index as u32
                || receipt.role != root.role
                || receipt.root_input_digest != boot_root_input_digest(root)
                || receipt.resident_pages != root.resident_pages()
                || receipt.resident_attachments != root.resident_pages()
                || accepted.iter().flatten().any(|existing| {
                    existing.process == receipt.process
                        || existing.thread == receipt.thread
                        || existing.address_space == receipt.address_space
                        || existing.launch_authority == receipt.launch_authority
                        || existing.start_permit == receipt.start_permit
                })
            {
                return Err(BootGenerationLedgerError::InvalidRootReceipt);
            }
            self.require_binding(
                receipt.generation,
                receipt.bundle_digest,
                receipt.source_lease_epoch,
            )?;
            accepted[index] = Some(receipt);
        }
        let resident = resident_set_receipt(
            generation,
            source.source_lease().source_lease_epoch(),
            blueprint,
            &accepted,
        );

        // These milestones are internally ordered but externally atomic under the transaction's
        // exclusive ledger borrow. No caller can observe or resume a prefix of this commit.
        self.capacity = Some(capacity);
        self.phase = BootGenerationPhase::CapacityReserved;
        self.bump_transition();
        self.roots = accepted;
        self.phase = BootGenerationPhase::RootReceiptsComplete;
        self.bump_transition();
        self.resident_receipt = Some(resident);
        self.phase = BootGenerationPhase::SourceReleasePending;
        self.bump_transition();
        Ok(resident)
    }

    /// Jointly close the root set and consume the Rust-level source borrow.  The returned receipt
    /// is the only value that may authorize HiveBase to revoke the matching source lease.
    fn complete_resident_materialization(
        &mut self,
        generation: BootGenerationId,
        source: &BootGenerationMaterializationSource<'_>,
    ) -> Result<BootResidentMaterializationReceipt, BootGenerationLedgerError> {
        if let Some(receipt) = self.resident_receipt {
            return if matches!(
                self.phase,
                BootGenerationPhase::SourceReleasePending
                    | BootGenerationPhase::RootsMaterialized
                    | BootGenerationPhase::PmHandoffSealed
            ) {
                Ok(receipt)
            } else {
                Err(BootGenerationLedgerError::WrongPhase)
            };
        }
        self.require_phase(BootGenerationPhase::RootReceiptsComplete)?;
        if generation != self.generation.expect("phase has generation") {
            return Err(BootGenerationLedgerError::WrongGeneration);
        }
        let blueprint = source.blueprint();
        let receipt = resident_set_receipt(
            generation,
            source.source_lease().source_lease_epoch(),
            blueprint,
            &self.roots,
        );
        self.resident_receipt = Some(receipt);
        self.phase = BootGenerationPhase::SourceReleasePending;
        self.bump_transition();
        Ok(receipt)
    }

    /// Recover the exact joint receipt while HiveBase source revocation is pending. The receipt
    /// is an idempotency key, not authority; only the private HiveBase handoff may return the
    /// matching release acknowledgment.
    pub const fn pending_source_release(&self) -> Option<BootResidentMaterializationReceipt> {
        if matches!(self.phase, BootGenerationPhase::SourceReleasePending) {
            self.resident_receipt
        } else {
            None
        }
    }

    pub(crate) const fn inventory_bound_receipt(&self) -> Option<BootInventoryBoundReceipt> {
        self.inventory_bound
    }

    /// Return the sole ClockEpoch for this boot generation.
    ///
    /// HiveBase durably advances `boot_attempt` before presenting source authority, and the
    /// InventoryBound gate rejects values outside the ABI epoch domain. Keeping this as a derived
    /// fact avoids a second counter that could diverge across power loss or rollback.
    pub fn boot_clock_epoch(&self) -> Result<u32, BootGenerationLedgerError> {
        let bound = self
            .inventory_bound
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        u32::try_from(bound.facts().boot_attempt())
            .map_err(|_| BootGenerationLedgerError::InvalidInventoryBinding)
    }

    /// Commit the one typed HiveBase `Bound -> Frozen` response. A bare source-release receipt is
    /// deliberately insufficient: PM and later driver activation must consume the same inventory
    /// terminal fact.
    pub(crate) fn acknowledge_inventory_frozen(
        &mut self,
        receipt: BootInventoryFrozenReceipt,
    ) -> Result<(), BootGenerationLedgerError> {
        if matches!(
            self.phase,
            BootGenerationPhase::RootsMaterialized
                | BootGenerationPhase::PmHandoffSealed
                | BootGenerationPhase::Active
                | BootGenerationPhase::Unhealthy
        ) {
            return if self.inventory_frozen == Some(receipt) {
                Ok(())
            } else {
                Err(BootGenerationLedgerError::WrongSourceLease)
            };
        }
        self.require_phase(BootGenerationPhase::SourceReleasePending)?;
        let generation = self.generation.expect("phase has generation");
        let source = self.source_lease.expect("phase has source provenance");
        let resident = self
            .resident_receipt
            .expect("SourceReleasePending has a joint resident receipt");
        let release = receipt.source_release();
        if Some(receipt.bound()) != self.inventory_bound
            || release.boot_attempt() != source.boot_attempt()
            || release.physical_slot_generation() != source.physical_slot_generation()
            || release.source_lease_epoch() != source.source_lease_epoch()
            || release.boot_generation() != generation.raw()
            || release.bundle_digest() != source.bundle_digest()
            || release.operation_digest() != resident.materialized_operation_digest()
            || receipt.terminal_transition_sequence()
                != receipt
                    .bound()
                    .facts()
                    .inventory_transition_sequence()
                    .checked_add(1)
                    .ok_or(BootGenerationLedgerError::InvalidInventoryBinding)?
        {
            return Err(BootGenerationLedgerError::WrongSourceLease);
        }
        self.inventory_frozen = Some(receipt);
        self.phase = BootGenerationPhase::RootsMaterialized;
        self.bump_transition();
        Ok(())
    }

    /// Issue the generation's only device/resource operation namespace from the exact inclusive
    /// floor authenticated by the Frozen inventory terminal. The returned owner must be retained
    /// by the production BootGeneration runtime; dropping it cannot be repaired by reissuing the
    /// same floor because that would permit operation-id reuse.
    pub(crate) fn issue_device_gateway_operations(
        &mut self,
    ) -> Result<DeviceGatewayOperationAuthority, BootGenerationLedgerError> {
        if self.device_operations_issued
            || !matches!(
                self.phase,
                BootGenerationPhase::RootsMaterialized
                    | BootGenerationPhase::PmHandoffSealed
                    | BootGenerationPhase::Active
                    | BootGenerationPhase::Unhealthy
            )
        {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        let frozen = self
            .inventory_frozen
            .ok_or(BootGenerationLedgerError::InvalidInventoryBinding)?;
        let operations = DeviceGatewayOperationAuthority::from_inventory_floor(
            frozen.resource_operation_floor(),
        )
        .ok_or(BootGenerationLedgerError::InvalidInventoryBinding)?;
        self.device_operations_issued = true;
        Ok(operations)
    }

    /// Allocate and bind every non-PM StartPermit wait facet before PM can become schedulable.
    ///
    /// Sources are first created into a private local array. Until the final ledger assignment no
    /// object resolver can discover them, so capacity failure can destroy the whole prefix without
    /// waking a Thread or exposing a partial PM dependency view. Roots with no direct StartAfter
    /// edge begin CommitEligible; all other sources begin with readiness zero.
    pub(crate) fn arm_start_permit_wait_facets<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<(), BootGenerationLedgerError> {
        self.require_phase(BootGenerationPhase::RootsMaterialized)?;
        let blueprint = self.blueprint.expect("phase has blueprint");
        if self.start_permit_wait_sources.iter().any(Option::is_some) {
            self.validate_complete_wait_facet_set(waits)?;
            return Ok(());
        }

        let mut created = [None; MAX_BOOT_ROOTS];
        for root_index in 0..blueprint.root_count as usize {
            if root_index == blueprint.pm_root_index as usize {
                continue;
            }
            let source = match waits.create_source() {
                Ok(source) => source,
                Err(status) => {
                    destroy_unpublished_sources(waits, &mut created);
                    return Err(BootGenerationLedgerError::WaitAuthorityRejected(status));
                }
            };
            created[root_index] = Some(source);
            let root = blueprint
                .root(root_index)
                .expect("authenticated root_count bounds every root");
            if root.dependency_mask == 0 {
                match waits.publish_readiness(source, START_PERMIT_READY_COMMIT_ELIGIBLE) {
                    Ok(wakes) => assert!(
                        wakes.as_slice().is_empty(),
                        "an undiscoverable boot source cannot have a waiter"
                    ),
                    Err(status) => {
                        destroy_unpublished_sources(waits, &mut created);
                        return Err(BootGenerationLedgerError::WaitAuthorityRejected(status));
                    }
                }
            }
        }
        self.start_permit_wait_sources = created;
        self.bump_transition();
        Ok(())
    }

    /// Resolve the intrinsic readiness facet of one exact generation-local StartPermit.
    /// Lifecycle/grant/revocation validation must precede this lookup in the composite object
    /// router; this method owns only the BootGeneration dependency predicate and source binding.
    pub(crate) fn resolve_start_permit_wait_source(
        &self,
        permit: ObjectRef,
        interests: u32,
    ) -> Result<WaitSourceId, KernelStatus> {
        if permit.kind != HandleType::StartPermit {
            return Err(KernelStatus::WrongHandleType);
        }
        if interests == 0 || interests & !START_PERMIT_READY_MASK != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if !matches!(
            self.phase,
            BootGenerationPhase::RootsMaterialized
                | BootGenerationPhase::PmHandoffSealed
                | BootGenerationPhase::Active
                | BootGenerationPhase::Unhealthy
        ) {
            return Err(KernelStatus::OperationDenied);
        }
        let blueprint = self.blueprint.ok_or(KernelStatus::OperationDenied)?;
        let root_index = self
            .roots
            .iter()
            .take(blueprint.root_count as usize)
            .position(|root| root.is_some_and(|root| root.start_permit == permit))
            .ok_or(KernelStatus::InvalidHandle)?;
        if root_index == blueprint.pm_root_index as usize {
            return Err(KernelStatus::OperationDenied);
        }
        self.start_permit_wait_sources[root_index].ok_or(KernelStatus::OperationDenied)
    }

    fn validate_complete_wait_facet_set<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<(), BootGenerationLedgerError> {
        let blueprint = self.blueprint.expect("phase has blueprint");
        for root_index in 0..MAX_BOOT_ROOTS {
            let expected = root_index < blueprint.root_count as usize
                && root_index != blueprint.pm_root_index as usize;
            match (expected, self.start_permit_wait_sources[root_index]) {
                (true, Some(source)) => waits
                    .preflight_publish_readiness(source)
                    .map_err(BootGenerationLedgerError::WaitAuthorityRejected)?,
                (false, None) => {}
                (true, None) | (false, Some(_)) => {
                    return Err(BootGenerationLedgerError::WaitAuthorityRejected(
                        KernelStatus::OperationDenied,
                    ))
                }
            }
        }
        Ok(())
    }

    fn preflight_terminal_unstarted_permits<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<BootPermitReadinessPlan, BootGenerationLedgerError> {
        let blueprint = self.blueprint.expect("published phase has blueprint");
        let mut plan = BootPermitReadinessPlan::empty(self.transition_sequence);
        for root_index in 0..blueprint.root_count as usize {
            if root_index == blueprint.pm_root_index as usize
                || self.started_mask & (1u16 << root_index) != 0
            {
                continue;
            }
            let source = self.start_permit_wait_sources[root_index].ok_or(
                BootGenerationLedgerError::WaitAuthorityRejected(KernelStatus::OperationDenied),
            )?;
            waits
                .preflight_publish_readiness(source)
                .map_err(BootGenerationLedgerError::WaitAuthorityRejected)?;
            plan.publishes[root_index] = Some(BootPermitReadinessPublish {
                source,
                readiness: START_PERMIT_READY_TERMINAL,
            });
        }
        Ok(plan)
    }

    fn preflight_newly_eligible_permits<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        becoming_ready_root: u32,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<BootPermitReadinessPlan, BootGenerationLedgerError> {
        let blueprint = self.blueprint.expect("active phase has blueprint");
        let new_ready_mask = self.ready_mask | (1u16 << becoming_ready_root);
        let mut plan = BootPermitReadinessPlan::empty(self.transition_sequence);
        for root_index in 0..blueprint.root_count as usize {
            if root_index == blueprint.pm_root_index as usize
                || self.started_mask & (1u16 << root_index) != 0
            {
                continue;
            }
            let root = blueprint
                .root(root_index)
                .expect("authenticated root_count bounds every root");
            let was_eligible = root.dependency_mask & self.ready_mask == root.dependency_mask;
            let is_eligible = root.dependency_mask & new_ready_mask == root.dependency_mask;
            if was_eligible || !is_eligible {
                continue;
            }
            let source = self.start_permit_wait_sources[root_index].ok_or(
                BootGenerationLedgerError::WaitAuthorityRejected(KernelStatus::OperationDenied),
            )?;
            waits
                .preflight_publish_readiness(source)
                .map_err(BootGenerationLedgerError::WaitAuthorityRejected)?;
            plan.publishes[root_index] = Some(BootPermitReadinessPublish {
                source,
                readiness: START_PERMIT_READY_COMMIT_ELIGIBLE,
            });
        }
        Ok(plan)
    }

    #[cfg(test)]
    pub fn seal_pm_handoff(
        &mut self,
        receipt: BootPmHandoffReceipt,
    ) -> Result<(), BootGenerationLedgerError> {
        if self.phase == BootGenerationPhase::PmHandoffSealed {
            return if self.pm_handoff == Some(receipt) {
                Ok(())
            } else {
                Err(BootGenerationLedgerError::InvalidPmHandoff)
            };
        }
        self.require_phase(BootGenerationPhase::RootsMaterialized)?;
        let blueprint = self.blueprint.expect("phase has blueprint");
        if self.resident_receipt.is_none()
            || self
                .inventory_frozen
                .is_none_or(|frozen| Some(frozen.bound()) != self.inventory_bound)
        {
            return Err(BootGenerationLedgerError::ResidentReceiptMissing);
        }
        if receipt.generation != self.generation.expect("phase has generation") {
            return Err(BootGenerationLedgerError::WrongGeneration);
        }
        if receipt.bundle_digest != blueprint.bundle_digest {
            return Err(BootGenerationLedgerError::WrongBundle);
        }
        let pm = self.roots[blueprint.pm_root_index as usize]
            .ok_or(BootGenerationLedgerError::InvalidPmHandoff)?;
        let expected_permits =
            all_roots_mask(blueprint.root_count) & !(1u16 << blueprint.pm_root_index);
        if receipt.pm_process != pm.process
            || receipt.pm_initial_table != pm.initial_handle_table
            || receipt.pinned_permit_mask != expected_permits
        {
            return Err(BootGenerationLedgerError::InvalidPmHandoff);
        }
        if receipt.handoff_digest
            != boot_pm_handoff_digest(
                receipt.generation,
                receipt.bundle_digest,
                receipt.pm_process,
                receipt.pm_initial_table,
                receipt.pinned_permit_mask,
                &self.roots,
                blueprint.root_count,
                blueprint.pm_root_index,
            )
        {
            return Err(BootGenerationLedgerError::InvalidPmHandoff);
        }
        self.pm_handoff = Some(receipt);
        self.phase = BootGenerationPhase::PmHandoffSealed;
        self.bump_transition();
        Ok(())
    }

    /// PM-first composite 的唯一 production preflight。PM table identity 来自 materializer
    /// 保存的 exact BootStaged snapshot；permit mask 与逐 root StartPermit identity 则由 ledger
    /// 自己的 resident receipts 重算。调用方不能提供 handoff digest，也不能先推进 phase 再
    /// 尝试取得 root-start plan。
    pub(crate) fn preflight_pm_start<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        generation: BootGenerationId,
        pm_process: ObjectRef,
        pm_initial_table: HandleTableSnapshotId,
        pinned_permit_mask: u16,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<PreparedBootPmStart, BootGenerationLedgerError> {
        self.require_phase(BootGenerationPhase::RootsMaterialized)?;
        if self.resident_receipt.is_none()
            || self
                .inventory_frozen
                .is_none_or(|frozen| Some(frozen.bound()) != self.inventory_bound)
            || !self.wait_facets_are_complete()
            || pm_initial_table.bytes() == [0; 32]
        {
            return Err(BootGenerationLedgerError::ResidentReceiptMissing);
        }
        if generation != self.generation.expect("phase has generation") {
            return Err(BootGenerationLedgerError::WrongGeneration);
        }
        let blueprint = self.blueprint.expect("phase has blueprint");
        let pm = self.roots[blueprint.pm_root_index as usize]
            .ok_or(BootGenerationLedgerError::InvalidPmHandoff)?;
        let expected_permits =
            all_roots_mask(blueprint.root_count) & !(1u16 << blueprint.pm_root_index);
        if pm_process != pm.process
            || pm_initial_table != pm.initial_handle_table
            || pinned_permit_mask != expected_permits
        {
            return Err(BootGenerationLedgerError::InvalidPmHandoff);
        }
        let handoff_digest = boot_pm_handoff_digest(
            generation,
            blueprint.bundle_digest,
            pm_process,
            pm_initial_table,
            pinned_permit_mask,
            &self.roots,
            blueprint.root_count,
            blueprint.pm_root_index,
        );
        if digest_is_zero(&handoff_digest) {
            return Err(BootGenerationLedgerError::InvalidPmHandoff);
        }
        let handoff = BootPmHandoffReceipt {
            generation,
            bundle_digest: blueprint.bundle_digest,
            pm_process,
            pm_initial_table,
            pinned_permit_mask,
            handoff_digest,
        };
        let mut root_start = self.preflight_root(generation, blueprint.pm_root_index)?;
        root_start.transition_sequence = self
            .transition_sequence
            .checked_add(1)
            .ok_or(BootGenerationLedgerError::GenerationIdExhausted)?;
        let failure_readiness = self.preflight_terminal_unstarted_permits(waits)?;
        Ok(PreparedBootPmStart {
            handoff,
            root_start,
            failure_readiness,
        })
    }

    /// [`Self::preflight_pm_start`] 后的不可失败 half。The intermediate
    /// `PmHandoffSealed` mutation is not externally observable because the caller retains the same
    /// ledger mutation gate through `commit_root_started` and Process publication.
    pub(crate) fn commit_pm_started(&mut self, plan: PreparedBootPmStart, fact: StartFact) {
        assert_eq!(self.phase, BootGenerationPhase::RootsMaterialized);
        assert_eq!(
            plan.handoff.generation,
            self.generation.expect("active generation")
        );
        self.pm_handoff = Some(plan.handoff);
        self.phase = BootGenerationPhase::PmHandoffSealed;
        self.bump_transition();
        self.commit_root_started_without_wait(plan.root_start, fact);
    }

    /// Valid PM StartCommit rejection after lifecycle has emitted the exact D90 StartFailed fact.
    /// A failed preflight never published/pinned the PM table, so it must move directly from
    /// RootsMaterialized to Unhealthy without fabricating a PmHandoffSealed receipt.
    pub(crate) fn commit_pm_start_failed<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        plan: PreparedBootPmStart,
        termination: TerminationFact,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> BootGenerationWaitCommit<BootGenerationHealth, THREADS> {
        assert_eq!(self.phase, BootGenerationPhase::RootsMaterialized);
        assert_eq!(
            plan.handoff.generation,
            self.generation.expect("active generation")
        );
        let pm_root_index = self.blueprint.expect("phase has blueprint").pm_root_index;
        assert_eq!(plan.root_start.root_index, pm_root_index);
        assert_eq!(termination.process, plan.root_start.expected_process);
        assert_eq!(
            termination.lifecycle_epoch,
            plan.root_start.expected_lifecycle_epoch
        );
        assert_eq!(
            termination.address_space,
            Some(plan.root_start.expected_address_space)
        );
        assert_eq!(termination.context, Some(plan.root_start.expected_context));
        assert_eq!(
            termination.cause,
            crate::lifecycle::TerminationCause::StartFailed
        );
        assert_eq!(self.started_mask & (1u16 << pm_root_index), 0);
        assert_eq!(
            plan.failure_readiness.transition_sequence,
            self.transition_sequence
        );
        self.root_termination_facts[pm_root_index as usize] = Some(termination);
        self.unhealthy = Some((
            pm_root_index,
            BootGenerationUnhealthyReason::RootStartFailed,
        ));
        self.phase = BootGenerationPhase::Unhealthy;
        let wakes = commit_permit_readiness(waits, plan.failure_readiness);
        self.bump_transition();
        BootGenerationWaitCommit::new(
            self.health().expect("failed PM generation has health"),
            wakes,
        )
    }

    #[cfg(test)]
    pub(crate) fn preflight_pm_publication(
        &self,
        generation: BootGenerationId,
    ) -> Result<BootRootStartPlan, BootGenerationLedgerError> {
        self.require_phase(BootGenerationPhase::PmHandoffSealed)?;
        self.preflight_root(
            generation,
            self.blueprint.expect("phase has blueprint").pm_root_index,
        )
    }

    #[cfg(test)]
    pub(crate) fn preflight_root_start(
        &self,
        generation: BootGenerationId,
        coordinator: ObjectRef,
        root_index: u32,
    ) -> Result<BootRootStartPlan, BootGenerationLedgerError> {
        self.preflight_root_start_without_wait(generation, coordinator, root_index)
    }

    fn preflight_root_start_without_wait(
        &self,
        generation: BootGenerationId,
        coordinator: ObjectRef,
        root_index: u32,
    ) -> Result<BootRootStartPlan, BootGenerationLedgerError> {
        self.require_phase(BootGenerationPhase::Active)?;
        let blueprint = self.blueprint.expect("phase has blueprint");
        let pm = self.roots[blueprint.pm_root_index as usize].expect("PM root exists");
        if coordinator != pm.process {
            return Err(BootGenerationLedgerError::WrongCoordinator);
        }
        if root_index == blueprint.pm_root_index {
            return Err(BootGenerationLedgerError::RootAlreadyStarted);
        }
        let root = blueprint
            .root(root_index as usize)
            .ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
        if self.started_mask & (1u16 << root_index) != 0 {
            return Err(BootGenerationLedgerError::RootAlreadyStarted);
        }
        if root.dependency_mask & self.ready_mask != root.dependency_mask {
            return Err(BootGenerationLedgerError::DependencyNotReady);
        }
        self.preflight_root(generation, root_index)
    }

    pub(crate) fn preflight_root_start_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        generation: BootGenerationId,
        coordinator: ObjectRef,
        root_index: u32,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<PreparedBootRootStart, BootGenerationLedgerError> {
        let root_start =
            self.preflight_root_start_without_wait(generation, coordinator, root_index)?;
        let source = root_start.permit_wait_source.ok_or(
            BootGenerationLedgerError::WaitAuthorityRejected(KernelStatus::OperationDenied),
        )?;
        waits
            .preflight_publish_readiness(source)
            .map_err(BootGenerationLedgerError::WaitAuthorityRejected)?;
        let mut success_readiness = BootPermitReadinessPlan::empty(self.transition_sequence);
        success_readiness.publishes[root_index as usize] = Some(BootPermitReadinessPublish {
            source,
            readiness: START_PERMIT_READY_TERMINAL,
        });
        let failure_readiness = self.preflight_terminal_unstarted_permits(waits)?;
        Ok(PreparedBootRootStart {
            root_start,
            success_readiness,
            failure_readiness,
        })
    }

    /// ABI-facing admission derives root/generation only from the exact StartPermit held by PM.
    /// No root index or BootGenerationId supplied by a VU participates in the lookup.
    pub(crate) fn preflight_permit_start_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        coordinator: ObjectRef,
        permit: ObjectRef,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<PreparedBootRootStart, BootGenerationLedgerError> {
        self.require_phase(BootGenerationPhase::Active)?;
        if permit.kind != HandleType::StartPermit || permit.generation == 0 {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        let blueprint = self.blueprint.expect("active phase has blueprint");
        let root_index = self
            .roots
            .iter()
            .take(blueprint.root_count as usize)
            .position(|root| root.is_some_and(|root| root.start_permit == permit))
            .ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
        self.preflight_root_start_with_wait(
            self.generation.expect("active phase has generation"),
            coordinator,
            root_index as u32,
            waits,
        )
    }

    /// Prepare `Close(StartPermit)` for one still-unstarted BootServiceSet root. The caller does
    /// not supply generation, role or root index; all identity comes from the resident receipt.
    /// Close deliberately ignores StartAfter eligibility because it abandons, rather than starts,
    /// the root. M1 accepts this operation only while the generation is Active; after the first
    /// failure the generation is terminal and remaining permits are cleaned by the PM-loss batch.
    pub(crate) fn preflight_permit_abandon_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        coordinator: ObjectRef,
        permit: ObjectRef,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<PreparedBootRootAbandon, BootGenerationLedgerError> {
        self.require_phase(BootGenerationPhase::Active)?;
        if permit.kind != HandleType::StartPermit || permit.generation == 0 {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        let blueprint = self.blueprint.expect("active phase has blueprint");
        let pm = self.roots[blueprint.pm_root_index as usize].expect("active PM root exists");
        if coordinator != pm.process {
            return Err(BootGenerationLedgerError::WrongCoordinator);
        }
        let root_index = self
            .roots
            .iter()
            .take(blueprint.root_count as usize)
            .position(|root| root.is_some_and(|root| root.start_permit == permit))
            .ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
        if root_index == blueprint.pm_root_index as usize {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        if self.started_mask & (1u16 << root_index) != 0 {
            return Err(BootGenerationLedgerError::RootAlreadyStarted);
        }
        let root_start = self.preflight_root(
            self.generation.expect("active phase has generation"),
            root_index as u32,
        )?;
        let failure_readiness = self.preflight_terminal_unstarted_permits(waits)?;
        Ok(PreparedBootRootAbandon {
            root_start,
            failure_readiness,
        })
    }

    /// Prepare the whole-generation consequence of the exact PM process exiting. This accepts
    /// both Active and already-Unhealthy M1 generations: in the latter case another root remains
    /// the immutable first failure, while PM D90 still needs an exact cleanup/audit closure.
    pub(crate) fn preflight_pm_loss_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        pm_process: ObjectRef,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<PreparedBootPmTermination, BootGenerationLedgerError> {
        self.preflight_pm_termination_with_wait(pm_process, BootPmTerminationKind::Lost, waits)
    }

    /// Prepare PM initialization failure from its exact current Live StartFact. The resulting
    /// plan owns the same whole-generation child sweep as PM loss, but records RootReadyFailed as
    /// the first cause and binds the non-zero failure digest.
    pub(crate) fn preflight_pm_ready_failure_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        caller: PreparedBootRootReady,
        failure_digest: [u8; 32],
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<PreparedBootPmTermination, BootGenerationLedgerError> {
        let ready = self.ready_receipt_from_lifecycle(caller, failure_digest)?;
        let receipt = BootRootReadyFailureReceipt {
            generation: ready.generation,
            root_index: ready.root_index,
            process: ready.process,
            start_commit_sequence: ready.start_commit_sequence,
            failure_digest,
        };
        self.preflight_pm_termination_with_wait(
            receipt.process,
            BootPmTerminationKind::ReadyFailed(receipt),
            waits,
        )
    }

    fn preflight_pm_termination_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        pm_process: ObjectRef,
        kind: BootPmTerminationKind,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<PreparedBootPmTermination, BootGenerationLedgerError> {
        if !matches!(
            self.phase,
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ) {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        let generation = self.generation.expect("published phase has generation");
        let blueprint = self.blueprint.expect("published phase has blueprint");
        let pm_index = blueprint.pm_root_index as usize;
        let pm = self.roots[pm_index].expect("published phase has PM root");
        if pm.process != pm_process || self.started_mask & (1u16 << pm_index) == 0 {
            return Err(BootGenerationLedgerError::WrongCoordinator);
        }
        if let BootPmTerminationKind::ReadyFailed(receipt) = kind {
            if receipt.root_index as usize != pm_index
                || receipt.process != pm_process
                || self.ready_mask & (1u16 << pm_index) != 0
                || self.ready_failure_facts[pm_index].is_some()
            {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
        }
        if self.root_termination_facts[pm_index].is_some() {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let mm_index = blueprint.mm_root_index as usize;
        let mm_bit = 1u16 << mm_index;
        if self.started_mask & mm_bit != 0 && self.ready_mask & mm_bit == 0 {
            // Armed handoff, Prepared MemoryControl, import window and materializer still form one
            // live ownership graph. The generic PM child sweep cannot close it atomically.
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let pm_root = self.preflight_root(generation, blueprint.pm_root_index)?;
        let mut unstarted_roots = [None; MAX_BOOT_ROOTS];
        for root_index in 0..blueprint.root_count as usize {
            if root_index != pm_index && self.started_mask & (1u16 << root_index) == 0 {
                unstarted_roots[root_index] =
                    Some(self.preflight_root(generation, root_index as u32)?);
            }
        }
        let terminal_readiness = if self.phase == BootGenerationPhase::Active {
            Some(self.preflight_terminal_unstarted_permits(waits)?)
        } else {
            None
        };
        Ok(PreparedBootPmTermination {
            transition_sequence: self.transition_sequence,
            pm_root,
            unstarted_roots,
            kind,
            terminal_readiness,
        })
    }

    /// Prepare one already-started non-PM root D90 against the resident generation identity.
    /// Active roots carry the one terminal-readiness plan that will make this death the first
    /// unhealthy cause. Once Unhealthy, later root deaths remain auditable but cannot rewrite the
    /// original cause or republish readiness.
    pub(crate) fn preflight_root_loss_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        process: ObjectRef,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<PreparedBootRootTermination, BootGenerationLedgerError> {
        self.preflight_root_termination_with_wait(
            process,
            BootRootTerminationKind::Lost,
            false,
            waits,
        )
    }

    /// SYSTEM MM loss owns the MemoryControl revocation closure and therefore cannot enter the
    /// ordinary root-loss route. The outer composite supplies and commits that typed authority.
    pub(crate) fn preflight_mm_loss_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        process: ObjectRef,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<PreparedBootRootTermination, BootGenerationLedgerError> {
        if self.mm_memory_control_fact.is_none() || digest_is_zero(&self.mm_memory_control_digest) {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        self.preflight_root_termination_with_wait(
            process,
            BootRootTerminationKind::Lost,
            true,
            waits,
        )
    }

    /// Prepare the ordinary post-MM service ReadyFailed transaction from the exact current Live
    /// StartFact. PM and SYSTEM MM are rejected: their failure paths own additional child or
    /// memory-handoff authority closures and cannot enter this transaction.
    pub(crate) fn preflight_root_ready_failure_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        caller: PreparedBootRootReady,
        failure_digest: [u8; 32],
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<PreparedBootRootTermination, BootGenerationLedgerError> {
        let ready = self.ready_receipt_from_lifecycle(caller, failure_digest)?;
        let receipt = BootRootReadyFailureReceipt {
            generation: ready.generation,
            root_index: ready.root_index,
            process: ready.process,
            start_commit_sequence: ready.start_commit_sequence,
            failure_digest,
        };
        self.preflight_root_termination_with_wait(
            receipt.process,
            BootRootTerminationKind::ReadyFailed(receipt),
            false,
            waits,
        )
    }

    fn preflight_root_termination_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        process: ObjectRef,
        kind: BootRootTerminationKind,
        require_mm: bool,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<PreparedBootRootTermination, BootGenerationLedgerError> {
        if !matches!(
            self.phase,
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ) {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        let blueprint = self.blueprint.expect("published phase has blueprint");
        let root_index = self
            .roots
            .iter()
            .take(blueprint.root_count as usize)
            .position(|root| root.is_some_and(|root| root.process == process))
            .ok_or(BootGenerationLedgerError::UnknownRootProcess)?;
        if root_index == blueprint.pm_root_index as usize
            || self.started_mask & (1u16 << root_index) == 0
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let is_mm = root_index == blueprint.mm_root_index as usize;
        if is_mm != require_mm || (is_mm && self.ready_mask & (1u16 << root_index) == 0) {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        if let BootRootTerminationKind::ReadyFailed(receipt) = kind {
            if receipt.root_index as usize != root_index
                || self.ready_mask & (1u16 << root_index) != 0
                || self.ready_failure_facts[root_index].is_some()
            {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
        }
        if self.root_termination_facts[root_index].is_some() {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let terminal_readiness = if self.phase == BootGenerationPhase::Active {
            Some(self.preflight_terminal_unstarted_permits(waits)?)
        } else {
            None
        };
        Ok(PreparedBootRootTermination {
            transition_sequence: self.transition_sequence,
            root: self.preflight_root(
                self.generation.expect("published phase has generation"),
                root_index as u32,
            )?,
            kind,
            terminal_readiness,
        })
    }

    /// Infallible half of the PM/root StartCommit + generation-ledger joint linearization gate.
    /// A mismatch is a kernel invariant violation: the caller must hold the same mutation gate
    /// across lifecycle preflight, lifecycle commit and this method.
    #[cfg(test)]
    pub(crate) fn commit_root_started(&mut self, plan: BootRootStartPlan, fact: StartFact) {
        self.commit_root_started_without_wait(plan, fact);
    }

    fn commit_root_started_without_wait(&mut self, plan: BootRootStartPlan, fact: StartFact) {
        assert_eq!(plan.generation, self.generation.expect("active generation"));
        assert_eq!(plan.transition_sequence, self.transition_sequence);
        assert!(matches_start_fact(plan, fact));
        let bit = 1u16 << plan.root_index;
        assert_eq!(self.started_mask & bit, 0);
        self.started_mask |= bit;
        self.start_sequences[plan.root_index as usize] = fact.start_commit_sequence;
        self.start_lifecycle_epochs[plan.root_index as usize] = Some(fact.lifecycle_epoch);
        if self.phase == BootGenerationPhase::PmHandoffSealed {
            assert_eq!(
                plan.root_index,
                self.blueprint.expect("phase has blueprint").pm_root_index
            );
            self.phase = BootGenerationPhase::Active;
        } else {
            assert_eq!(self.phase, BootGenerationPhase::Active);
        }
        self.bump_transition();
    }

    pub(crate) fn commit_root_started_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        plan: PreparedBootRootStart,
        fact: StartFact,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> WakeBatch<THREADS> {
        assert_eq!(
            plan.root_start.transition_sequence,
            self.transition_sequence
        );
        assert_eq!(
            plan.success_readiness.transition_sequence,
            self.transition_sequence
        );
        let root_plan = plan.root_start;
        assert_eq!(
            root_plan.generation,
            self.generation.expect("active generation")
        );
        assert!(matches_start_fact(root_plan, fact));
        let bit = 1u16 << root_plan.root_index;
        assert_eq!(self.started_mask & bit, 0);
        assert_eq!(self.phase, BootGenerationPhase::Active);
        self.started_mask |= bit;
        self.start_sequences[root_plan.root_index as usize] = fact.start_commit_sequence;
        self.start_lifecycle_epochs[root_plan.root_index as usize] = Some(fact.lifecycle_epoch);
        let wakes = commit_permit_readiness(waits, plan.success_readiness);
        self.bump_transition();
        wakes
    }

    /// Terminal non-PM StartCommit rejection after the admission/DAG gate succeeded but a later
    /// authority recheck failed. No Started bit was ever published; the exact D90 StartFailed fact
    /// closes the prepared root and monotonically poisons the generation.
    pub(crate) fn commit_root_start_failed<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        plan: PreparedBootRootStart,
        termination: TerminationFact,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> BootGenerationWaitCommit<BootGenerationHealth, THREADS> {
        assert_eq!(self.phase, BootGenerationPhase::Active);
        let root_plan = plan.root_start;
        assert_eq!(
            root_plan.generation,
            self.generation.expect("active generation")
        );
        assert_eq!(root_plan.transition_sequence, self.transition_sequence);
        assert_eq!(
            plan.failure_readiness.transition_sequence,
            self.transition_sequence
        );
        assert_ne!(
            root_plan.root_index,
            self.blueprint.expect("phase has blueprint").pm_root_index
        );
        assert_eq!(termination.process, root_plan.expected_process);
        assert_eq!(
            termination.lifecycle_epoch,
            root_plan.expected_lifecycle_epoch
        );
        assert_eq!(
            termination.address_space,
            Some(root_plan.expected_address_space)
        );
        assert_eq!(termination.context, Some(root_plan.expected_context));
        assert_eq!(
            termination.cause,
            crate::lifecycle::TerminationCause::StartFailed
        );
        assert_eq!(self.started_mask & (1u16 << root_plan.root_index), 0);
        self.root_termination_facts[root_plan.root_index as usize] = Some(termination);
        self.unhealthy = Some((
            root_plan.root_index,
            BootGenerationUnhealthyReason::RootStartFailed,
        ));
        self.phase = BootGenerationPhase::Unhealthy;
        let wakes = commit_permit_readiness(waits, plan.failure_readiness);
        self.bump_transition();
        BootGenerationWaitCommit::new(
            self.health().expect("failed root generation has health"),
            wakes,
        )
    }

    /// Linearize an explicit PM abandonment after lifecycle and every typed producer have
    /// committed their exact terminal cleanup. The supplied TerminationFact is the only accepted
    /// proof that the root reached D90 StartFailed; Close itself cannot fabricate generation
    /// identity or merely drop the caller's observation.
    pub(crate) fn commit_root_abandoned_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        plan: PreparedBootRootAbandon,
        termination: TerminationFact,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> BootGenerationWaitCommit<BootGenerationHealth, THREADS> {
        assert_eq!(self.phase, BootGenerationPhase::Active);
        let root_plan = plan.root_start;
        assert_eq!(
            root_plan.generation,
            self.generation.expect("active generation")
        );
        assert_eq!(root_plan.transition_sequence, self.transition_sequence);
        assert_eq!(
            plan.failure_readiness.transition_sequence,
            self.transition_sequence
        );
        assert_ne!(
            root_plan.root_index,
            self.blueprint.expect("phase has blueprint").pm_root_index
        );
        assert_eq!(termination.process, root_plan.expected_process);
        assert_eq!(
            termination.lifecycle_epoch,
            root_plan.expected_lifecycle_epoch
        );
        assert_eq!(
            termination.address_space,
            Some(root_plan.expected_address_space)
        );
        assert_eq!(termination.context, Some(root_plan.expected_context));
        assert_eq!(
            termination.cause,
            crate::lifecycle::TerminationCause::StartFailed
        );
        assert_eq!(self.started_mask & (1u16 << root_plan.root_index), 0);
        self.root_termination_facts[root_plan.root_index as usize] = Some(termination);
        self.unhealthy = Some((
            root_plan.root_index,
            BootGenerationUnhealthyReason::RootStartFailed,
        ));
        self.phase = BootGenerationPhase::Unhealthy;
        let wakes = commit_permit_readiness(waits, plan.failure_readiness);
        self.bump_transition();
        BootGenerationWaitCommit::new(
            self.health()
                .expect("abandoned root generation is unhealthy"),
            wakes,
        )
    }

    /// Commit PM D90 after every still-Prepared child has been cleaned in the same outer gate.
    /// Active -> Unhealthy records `PmLost` or typed `RootReadyFailed` as first cause and
    /// terminalizes unstarted permits.
    /// If the generation was already Unhealthy, the original first cause is immutable; this call
    /// only records the exact PM death and advances the audit transition.
    pub(crate) fn commit_pm_termination_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        plan: PreparedBootPmTermination,
        termination: TerminationFact,
        child_terminations: [Option<TerminationFact>; MAX_BOOT_ROOTS],
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> BootGenerationWaitCommit<BootGenerationHealth, THREADS> {
        assert!(matches!(
            self.phase,
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ));
        assert_eq!(plan.transition_sequence, self.transition_sequence);
        let root = plan.pm_root;
        assert_eq!(
            root.generation,
            self.generation.expect("published generation")
        );
        assert_eq!(termination.process, root.expected_process);
        assert_eq!(termination.lifecycle_epoch, root.expected_lifecycle_epoch);
        assert_eq!(termination.address_space, Some(root.expected_address_space));
        assert_eq!(termination.context, Some(root.expected_context));
        match plan.kind {
            BootPmTerminationKind::Lost => {
                assert_ne!(
                    termination.cause,
                    crate::lifecycle::TerminationCause::StartFailed
                );
                assert_ne!(
                    termination.cause,
                    crate::lifecycle::TerminationCause::InitializationFailed
                );
            }
            BootPmTerminationKind::ReadyFailed(receipt) => {
                assert_eq!(
                    termination.cause,
                    crate::lifecycle::TerminationCause::InitializationFailed
                );
                assert_eq!(receipt.generation, root.generation);
                assert_eq!(receipt.root_index, root.root_index);
                assert_eq!(receipt.process, root.expected_process);
                assert_eq!(
                    receipt.start_commit_sequence,
                    self.start_sequences[root.root_index as usize]
                );
                assert!(self.ready_failure_facts[root.root_index as usize].is_none());
                self.ready_failure_facts[root.root_index as usize] = Some(receipt);
            }
        }
        assert_eq!(
            root.root_index,
            self.blueprint.expect("published blueprint").pm_root_index
        );
        assert_ne!(self.started_mask & (1u16 << root.root_index), 0);
        assert!(self.root_termination_facts[root.root_index as usize].is_none());

        for root_index in 0..MAX_BOOT_ROOTS {
            let Some(child) = plan.unstarted_roots[root_index] else {
                assert!(child_terminations[root_index].is_none());
                continue;
            };
            match (
                self.root_termination_facts[root_index],
                child_terminations[root_index],
            ) {
                (Some(existing), None) => {
                    assert_eq!(existing.process, child.expected_process);
                    assert_eq!(existing.lifecycle_epoch, child.expected_lifecycle_epoch);
                    assert_eq!(existing.address_space, Some(child.expected_address_space));
                    assert_eq!(existing.context, Some(child.expected_context));
                    assert_eq!(
                        existing.cause,
                        crate::lifecycle::TerminationCause::StartFailed
                    );
                }
                (None, Some(child_termination)) => {
                    assert_eq!(child_termination.process, child.expected_process);
                    assert_eq!(
                        child_termination.lifecycle_epoch,
                        child.expected_lifecycle_epoch
                    );
                    assert_eq!(
                        child_termination.address_space,
                        Some(child.expected_address_space)
                    );
                    assert_eq!(child_termination.context, Some(child.expected_context));
                    assert_eq!(
                        child_termination.cause,
                        crate::lifecycle::TerminationCause::StartFailed
                    );
                    self.root_termination_facts[root_index] = Some(child_termination);
                }
                (Some(_), Some(_)) | (None, None) => {
                    panic!("PM-loss child terminal facts must match the exact cleanup plan")
                }
            }
        }
        self.root_termination_facts[root.root_index as usize] = Some(termination);

        let wakes = if self.phase == BootGenerationPhase::Active {
            let readiness = plan
                .terminal_readiness
                .expect("Active PM-loss preflight includes terminal readiness");
            assert_eq!(readiness.transition_sequence, self.transition_sequence);
            let reason = match plan.kind {
                BootPmTerminationKind::Lost => BootGenerationUnhealthyReason::PmLost,
                BootPmTerminationKind::ReadyFailed(_) => {
                    BootGenerationUnhealthyReason::RootReadyFailed
                }
            };
            self.unhealthy = Some((root.root_index, reason));
            self.phase = BootGenerationPhase::Unhealthy;
            commit_permit_readiness(waits, readiness)
        } else {
            assert!(plan.terminal_readiness.is_none());
            WakeBatch::new()
        };
        self.bump_transition();
        BootGenerationWaitCommit::new(
            self.health()
                .expect("PM loss keeps a published unhealthy generation"),
            wakes,
        )
    }

    /// Commit the exact non-PM BootRoot D90 after lifecycle freeze has published its trusted
    /// TerminationFact in the same outer gate. The first death poisons Active; subsequent deaths
    /// append only their per-root audit fact and preserve the original failure cause.
    pub(crate) fn commit_root_termination_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        plan: PreparedBootRootTermination,
        termination: TerminationFact,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> BootGenerationWaitCommit<BootGenerationHealth, THREADS> {
        assert!(matches!(
            self.phase,
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ));
        assert_eq!(plan.transition_sequence, self.transition_sequence);
        let root = plan.root;
        assert_eq!(
            root.generation,
            self.generation.expect("published generation")
        );
        assert_ne!(
            root.root_index,
            self.blueprint.expect("published blueprint").pm_root_index
        );
        assert_ne!(self.started_mask & (1u16 << root.root_index), 0);
        assert_eq!(termination.process, root.expected_process);
        assert_eq!(termination.lifecycle_epoch, root.expected_lifecycle_epoch);
        assert_eq!(termination.address_space, Some(root.expected_address_space));
        assert_eq!(termination.context, Some(root.expected_context));
        match plan.kind {
            BootRootTerminationKind::Lost => {
                assert_ne!(
                    termination.cause,
                    crate::lifecycle::TerminationCause::StartFailed
                );
                assert_ne!(
                    termination.cause,
                    crate::lifecycle::TerminationCause::InitializationFailed
                );
            }
            BootRootTerminationKind::ReadyFailed(receipt) => {
                assert_eq!(
                    termination.cause,
                    crate::lifecycle::TerminationCause::InitializationFailed
                );
                assert_eq!(receipt.generation, root.generation);
                assert_eq!(receipt.root_index, root.root_index);
                assert_eq!(receipt.process, root.expected_process);
                assert_eq!(
                    receipt.start_commit_sequence,
                    self.start_sequences[root.root_index as usize]
                );
                assert!(self.ready_failure_facts[root.root_index as usize].is_none());
                self.ready_failure_facts[root.root_index as usize] = Some(receipt);
            }
        }
        assert!(self.root_termination_facts[root.root_index as usize].is_none());
        self.root_termination_facts[root.root_index as usize] = Some(termination);

        let wakes = if self.phase == BootGenerationPhase::Active {
            let readiness = plan
                .terminal_readiness
                .expect("Active root-loss preflight includes terminal readiness");
            assert_eq!(readiness.transition_sequence, self.transition_sequence);
            let reason = match plan.kind {
                BootRootTerminationKind::Lost => BootGenerationUnhealthyReason::RootLost,
                BootRootTerminationKind::ReadyFailed(_) => {
                    BootGenerationUnhealthyReason::RootReadyFailed
                }
            };
            self.unhealthy = Some((root.root_index, reason));
            self.phase = BootGenerationPhase::Unhealthy;
            commit_permit_readiness(waits, readiness)
        } else {
            assert!(plan.terminal_readiness.is_none());
            WakeBatch::new()
        };
        self.bump_transition();
        BootGenerationWaitCommit::new(
            self.health()
                .expect("root loss keeps a published unhealthy generation"),
            wakes,
        )
    }

    /// Ordinary BootRoot Ready gate. The receipt identity is derived only from the exact
    /// kernel-owned StartFact; callers may supply the initialized interface contract digest but
    /// cannot self-report generation/root/process/sequence. SYSTEM MM is deliberately excluded:
    /// its Ready bit belongs to the later memory-handoff ownership transfer.
    #[cfg(test)]
    pub(crate) fn record_root_ready_from_lifecycle(
        &mut self,
        caller: PreparedBootRootReady,
        ready_contract_digest: [u8; 32],
    ) -> Result<BootGenerationHealth, BootGenerationLedgerError> {
        let receipt = self.ready_receipt_from_lifecycle(caller, ready_contract_digest)?;
        self.record_root_ready(receipt)
    }

    pub(crate) fn record_root_ready_from_lifecycle_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        caller: PreparedBootRootReady,
        ready_contract_digest: [u8; 32],
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<BootGenerationWaitCommit<BootGenerationHealth, THREADS>, BootGenerationLedgerError>
    {
        let receipt = self.ready_receipt_from_lifecycle(caller, ready_contract_digest)?;
        self.commit_root_ready_receipt_with_wait(receipt, waits)
    }

    #[cfg(test)]
    pub(crate) fn record_root_ready_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        receipt: BootRootReadyReceipt,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<BootGenerationWaitCommit<BootGenerationHealth, THREADS>, BootGenerationLedgerError>
    {
        if receipt.generation
            != self
                .generation
                .ok_or(BootGenerationLedgerError::WrongPhase)?
        {
            return Err(BootGenerationLedgerError::WrongGeneration);
        }
        let index = receipt.root_index as usize;
        let root = self
            .roots
            .get(index)
            .copied()
            .flatten()
            .ok_or(BootGenerationLedgerError::InvalidReadyReceipt)?;
        let bit = 1u16 << receipt.root_index;
        if receipt.root_index == self.blueprint.expect("phase has blueprint").mm_root_index
            || self.started_mask & bit == 0
            || root.process != receipt.process
            || self.start_sequences[index] != receipt.start_commit_sequence
        {
            return Err(BootGenerationLedgerError::InvalidReadyReceipt);
        }
        self.commit_root_ready_receipt_with_wait(receipt, waits)
    }

    fn commit_root_ready_receipt_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        receipt: BootRootReadyReceipt,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<BootGenerationWaitCommit<BootGenerationHealth, THREADS>, BootGenerationLedgerError>
    {
        let index = receipt.root_index as usize;
        let bit = 1u16 << receipt.root_index;
        if self.ready_mask & bit != 0 {
            return if self.ready_contract_digests[index] == receipt.ready_contract_digest {
                Ok(BootGenerationWaitCommit::new(
                    self.health().expect("published generation has health"),
                    WakeBatch::new(),
                ))
            } else {
                Err(BootGenerationLedgerError::InvalidReadyReceipt)
            };
        }
        self.require_phase(BootGenerationPhase::Active)?;
        let readiness = self.preflight_newly_eligible_permits(receipt.root_index, waits)?;
        self.ready_mask |= bit;
        self.ready_contract_digests[index] = receipt.ready_contract_digest;
        let wakes = commit_permit_readiness(waits, readiness);
        self.bump_transition();
        Ok(BootGenerationWaitCommit::new(
            self.health().expect("active generation has health"),
            wakes,
        ))
    }

    fn ready_receipt_from_lifecycle(
        &self,
        caller: PreparedBootRootReady,
        ready_contract_digest: [u8; 32],
    ) -> Result<BootRootReadyReceipt, BootGenerationLedgerError> {
        let fact = caller.into_start_fact();
        if digest_is_zero(&ready_contract_digest) {
            return Err(BootGenerationLedgerError::InvalidReadyReceipt);
        }
        let (generation, role) = match fact.context.subject {
            ExecutionSubject::BootRoot { generation, role } => (generation, role),
            ExecutionSubject::User(_) => {
                return Err(BootGenerationLedgerError::InvalidReadyReceipt)
            }
        };
        if fact.issuer != (PermitIssuer::BootServiceSet { generation }) {
            return Err(BootGenerationLedgerError::InvalidReadyReceipt);
        }
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        let root_index = self
            .roots
            .iter()
            .take(blueprint.root_count as usize)
            .position(|root| root.is_some_and(|root| root.process == fact.process))
            .ok_or(BootGenerationLedgerError::InvalidReadyReceipt)? as u32;
        if root_index == blueprint.mm_root_index {
            return Err(BootGenerationLedgerError::InvalidReadyReceipt);
        }
        let plan = self.preflight_root(generation, root_index)?;
        if plan.expected_role != role
            || !matches_start_fact(plan, fact)
            || self.start_sequences[root_index as usize] != fact.start_commit_sequence
        {
            return Err(BootGenerationLedgerError::InvalidReadyReceipt);
        }
        Ok(BootRootReadyReceipt {
            generation,
            root_index,
            process: fact.process,
            start_commit_sequence: fact.start_commit_sequence,
            ready_contract_digest,
        })
    }

    /// Record one kernel-derived, non-terminal MM initialization observation. The exact Live
    /// StartFact and Armed handoff are verified by the outer materializer composite; the ledger
    /// independently binds them to the current generation. Identical consecutive reports are
    /// lost-result retries and leave the record unchanged. A distinct report replaces only the
    /// latest diagnosis while preserving first observation time and a saturating count.
    pub(crate) fn record_mm_initialization_diagnostic(
        &mut self,
        handoff: BootMemoryHandoffArmedFact,
        stage: MmInitializationFailureStage,
        status: KernelStatus,
        failure_digest: [u8; 32],
        observed_at: Deadline,
    ) -> Result<BootMmInitializationDiagnostic, BootGenerationLedgerError> {
        let start = handoff.start();
        let handoff_object = handoff.object();
        self.require_phase(BootGenerationPhase::Active)?;
        if status == KernelStatus::Success
            || digest_is_zero(&failure_digest)
            || observed_at.clock_epoch == 0
            || handoff_object.kind != HandleType::BootMemoryHandoff
            || handoff_object.generation == 0
            || digest_is_zero(&handoff.registry_snapshot_digest())
            || self.mm_handoff_fact.is_some()
            || !digest_is_zero(&self.mm_handoff_digest)
            || self.mm_memory_control_fact.is_some()
            || !digest_is_zero(&self.mm_memory_control_digest)
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }

        let blueprint = self.blueprint.expect("active phase has blueprint");
        let root_index = blueprint.mm_root_index;
        let index = root_index as usize;
        let root = self.preflight_root(
            self.generation
                .ok_or(BootGenerationLedgerError::WrongPhase)?,
            root_index,
        )?;
        let bit = 1u16 << root_index;
        let pm_bit = 1u16 << blueprint.pm_root_index;
        if self.started_mask & bit == 0 {
            return Err(BootGenerationLedgerError::RootNotStarted);
        }
        if self.ready_mask & bit != 0
            || self.ready_mask & pm_bit == 0
            || self.root_termination_facts[index].is_some()
            || self.ready_failure_facts[index].is_some()
            || handoff.generation() != root.generation
            || handoff.mm_role()
                != blueprint
                    .root(index)
                    .ok_or(BootGenerationLedgerError::InvalidRootReceipt)?
                    .role
            || handoff.initial_handle_table() != root.initial_handle_table()
            || !matches_start_fact(root, start)
            || self.start_sequences[index] != start.start_commit_sequence
            || self.start_lifecycle_epochs[index] != Some(start.lifecycle_epoch)
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }

        if let Some(current) = self.mm_initialization_diagnostic {
            if current.generation != root.generation
                || current.root_index != root_index
                || current.handoff != handoff
                || current.last_observed_at.clock_epoch != observed_at.clock_epoch
                || observed_at.ticks < current.last_observed_at.ticks
            {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
            if current.stage == stage
                && current.status == status
                && current.failure_digest == failure_digest
            {
                return Ok(current);
            }
            let updated = BootMmInitializationDiagnostic {
                stage,
                status,
                failure_digest,
                last_observed_at: observed_at,
                retry_count: current.retry_count.saturating_add(1),
                ..current
            };
            self.mm_initialization_diagnostic = Some(updated);
            self.bump_transition();
            return Ok(updated);
        }

        let diagnostic = BootMmInitializationDiagnostic {
            generation: root.generation,
            root_index,
            handoff,
            stage,
            status,
            failure_digest,
            first_observed_at: observed_at,
            last_observed_at: observed_at,
            retry_count: 1,
        };
        self.mm_initialization_diagnostic = Some(diagnostic);
        self.bump_transition();
        Ok(diagnostic)
    }

    pub(crate) const fn mm_initialization_diagnostic(
        &self,
    ) -> Option<BootMmInitializationDiagnostic> {
        self.mm_initialization_diagnostic
    }

    /// MM private staging 前的 ledger preflight。调用方不能直接提交 StartFact/digest；
    /// 唯一身份输入来自 handoff authority 的短生命 plan。
    pub(crate) fn preflight_mm_handoff_ready<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        handoff: &PreparedBootMemoryHandoffCommit,
        memory_control: &PreparedMemoryControlActivation,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<PreparedBootMmReady, BootGenerationLedgerError> {
        self.require_phase(BootGenerationPhase::Active)?;
        if self.mm_handoff_fact.is_some()
            || !digest_is_zero(&self.mm_handoff_digest)
            || self.mm_memory_control_fact.is_some()
            || !digest_is_zero(&self.mm_memory_control_digest)
        {
            return Err(BootGenerationLedgerError::InvalidReadyReceipt);
        }
        let fact = handoff.fact();
        let memory_control_fact = memory_control.expected_fact();
        if Some(fact.generation()) != self.generation {
            return Err(BootGenerationLedgerError::WrongGeneration);
        }
        let blueprint = self.blueprint.expect("active phase has blueprint");
        let root_index = blueprint.mm_root_index;
        let index = root_index as usize;
        let root = self.roots[index].ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
        let root_blueprint = blueprint
            .root(index)
            .ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
        let start = fact.start();
        let bit = 1u16 << root_index;
        if self.started_mask & bit == 0 {
            return Err(BootGenerationLedgerError::RootNotStarted);
        }
        if self.ready_mask & bit != 0
            || root.process != fact.mm_process()
            || root.prepared_lifecycle_epoch != fact.prepared_lifecycle_epoch()
            || root.initial_handle_table != fact.initial_handle_table()
            || root_blueprint.role != fact.mm_role()
            || root.expected_context.subject
                != (ExecutionSubject::BootRoot {
                    generation: fact.generation(),
                    role: fact.mm_role(),
                })
            || root.expected_context.process != fact.mm_process()
            || root.thread != start.thread
            || root.address_space != start.address_space
            || root.expected_context != start.context
            || root.final_layout_digest != start.initial_layout_seal_digest
            || start.abi_revision != KERNEL_ABI_REVISION
            || start.issuer
                != (PermitIssuer::BootServiceSet {
                    generation: fact.generation(),
                })
            || self.start_sequences[index] != fact.start_commit_sequence()
            || self.start_lifecycle_epochs[index] != Some(fact.prepared_lifecycle_epoch())
            || digest_is_zero(&fact.registry_snapshot_digest())
            || digest_is_zero(&fact.transfer_digest())
            || digest_is_zero(&fact.import_operation_digest())
            || digest_is_zero(&fact.ready_contract_digest())
            || memory_control_fact.object().kind != HandleType::MemoryControl
            || memory_control_fact.generation() != fact.generation()
            || memory_control_fact.root_index() != root_index
            || memory_control_fact.mm_role() != fact.mm_role()
            || memory_control_fact.start() != start
            || memory_control_fact.initial_handle_table() != fact.initial_handle_table()
            || memory_control_fact.registry_digest() != fact.registry_snapshot_digest()
            || memory_control_fact.control_epoch() == 0
        {
            return Err(BootGenerationLedgerError::InvalidReadyReceipt);
        }
        let handoff_digest = boot_mm_handoff_digest(root_index, fact);
        if digest_is_zero(&handoff_digest) {
            return Err(BootGenerationLedgerError::InvalidReadyReceipt);
        }
        let memory_control_digest = boot_mm_memory_control_digest(memory_control_fact);
        if digest_is_zero(&memory_control_digest) {
            return Err(BootGenerationLedgerError::InvalidReadyReceipt);
        }
        let readiness = self.preflight_newly_eligible_permits(root_index, waits)?;
        Ok(PreparedBootMmReady {
            transition_sequence: self.transition_sequence,
            root_index,
            fact,
            handoff_digest,
            memory_control_fact,
            memory_control_digest,
            readiness,
        })
    }

    /// MM registry 已成为 sole owner、materializer 已 Retired、handoff 已 Committed 后的
    /// 不可失败 ledger 半段。Ready bit 是最后一个 externally observable mutation。
    pub(crate) fn commit_mm_handoff_ready<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        plan: PreparedBootMmReady,
        fact: BootMemoryHandoffCommitFact,
        memory_control_fact: ActiveMemoryControlFact,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> BootGenerationWaitCommit<BootGenerationHealth, THREADS> {
        assert_eq!(self.phase, BootGenerationPhase::Active);
        assert_eq!(self.transition_sequence, plan.transition_sequence);
        assert_eq!(fact, plan.fact);
        assert_eq!(self.mm_handoff_fact, None);
        assert_eq!(self.mm_handoff_digest, [0; 32]);
        assert_eq!(memory_control_fact, plan.memory_control_fact);
        assert_eq!(self.mm_memory_control_fact, None);
        assert_eq!(self.mm_memory_control_digest, [0; 32]);
        let bit = 1u16 << plan.root_index;
        assert_ne!(self.started_mask & bit, 0);
        assert_eq!(self.ready_mask & bit, 0);
        self.mm_handoff_fact = Some(fact);
        self.mm_handoff_digest = plan.handoff_digest;
        self.mm_memory_control_fact = Some(memory_control_fact);
        self.mm_memory_control_digest = plan.memory_control_digest;
        self.ready_contract_digests[plan.root_index as usize] = fact.ready_contract_digest();
        self.ready_mask |= bit;
        assert_eq!(plan.readiness.transition_sequence, self.transition_sequence);
        let wakes = commit_permit_readiness(waits, plan.readiness);
        self.bump_transition();
        BootGenerationWaitCommit::new(
            self.health().expect("MM handoff keeps generation Active"),
            wakes,
        )
    }

    /// Lost-result recovery observes only the exact committed fact; it never re-enters the
    /// materializer or asks SYSTEM MM to import the snapshot a second time.
    pub(crate) fn observe_mm_handoff_ready(
        &self,
        fact: BootMemoryHandoffCommitFact,
        memory_control_fact: ActiveMemoryControlFact,
    ) -> Result<BootGenerationHealth, BootGenerationLedgerError> {
        self.require_phase(BootGenerationPhase::Active)?;
        let root_index = self
            .blueprint
            .expect("active phase has blueprint")
            .mm_root_index;
        let bit = 1u16 << root_index;
        if self.mm_handoff_fact != Some(fact)
            || self.mm_handoff_digest != boot_mm_handoff_digest(root_index, fact)
            || self.mm_memory_control_fact != Some(memory_control_fact)
            || self.mm_memory_control_digest != boot_mm_memory_control_digest(memory_control_fact)
            || self.ready_mask & bit == 0
            || self.ready_contract_digests[root_index as usize] != fact.ready_contract_digest()
        {
            return Err(BootGenerationLedgerError::InvalidReadyReceipt);
        }
        Ok(self.health().expect("committed MM handoff is Active"))
    }

    pub(crate) const fn mm_handoff_digest(&self) -> [u8; 32] {
        self.mm_handoff_digest
    }

    pub(crate) const fn mm_memory_control_digest(&self) -> [u8; 32] {
        self.mm_memory_control_digest
    }

    #[cfg(test)]
    pub(crate) fn record_root_ready(
        &mut self,
        receipt: BootRootReadyReceipt,
    ) -> Result<BootGenerationHealth, BootGenerationLedgerError> {
        if !matches!(
            self.phase,
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ) {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        if receipt.generation != self.generation.expect("phase has generation") {
            return Err(BootGenerationLedgerError::WrongGeneration);
        }
        let index = receipt.root_index as usize;
        let root = self
            .roots
            .get(index)
            .copied()
            .flatten()
            .ok_or(BootGenerationLedgerError::InvalidReadyReceipt)?;
        if receipt.root_index == self.blueprint.expect("phase has blueprint").mm_root_index {
            return Err(BootGenerationLedgerError::InvalidReadyReceipt);
        }
        let bit = 1u16 << receipt.root_index;
        if self.started_mask & bit == 0 {
            return Err(BootGenerationLedgerError::RootNotStarted);
        }
        if root.process != receipt.process
            || self.start_sequences[index] != receipt.start_commit_sequence
        {
            return Err(BootGenerationLedgerError::InvalidReadyReceipt);
        }
        if self.ready_mask & bit != 0 {
            return if self.ready_contract_digests[index] == receipt.ready_contract_digest {
                Ok(self.health().expect("published generation has health"))
            } else {
                Err(BootGenerationLedgerError::InvalidReadyReceipt)
            };
        }
        self.require_phase(BootGenerationPhase::Active)?;
        self.ready_mask |= bit;
        self.ready_contract_digests[index] = receipt.ready_contract_digest;
        self.bump_transition();
        Ok(self.health().expect("active generation has health"))
    }

    #[cfg(test)]
    pub(crate) fn record_root_ready_failed_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        receipt: BootRootReadyFailureReceipt,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<BootGenerationWaitCommit<BootGenerationHealth, THREADS>, BootGenerationLedgerError>
    {
        if self.phase == BootGenerationPhase::Unhealthy {
            return if self.unhealthy
                == Some((
                    receipt.root_index,
                    BootGenerationUnhealthyReason::RootReadyFailed,
                ))
                && self.ready_failure_facts[receipt.root_index as usize] == Some(receipt)
            {
                Ok(BootGenerationWaitCommit::new(
                    self.health().expect("unhealthy generation has health"),
                    WakeBatch::new(),
                ))
            } else {
                Err(BootGenerationLedgerError::InvalidFailureFact)
            };
        }
        self.require_phase(BootGenerationPhase::Active)?;
        if receipt.generation != self.generation.expect("phase has generation") {
            return Err(BootGenerationLedgerError::WrongGeneration);
        }
        let index = receipt.root_index as usize;
        let root = self
            .roots
            .get(index)
            .copied()
            .flatten()
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
        let bit = 1u16 << receipt.root_index;
        if self.started_mask & bit == 0
            || self.ready_mask & bit != 0
            || root.process != receipt.process
            || self.start_sequences[index] != receipt.start_commit_sequence
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let readiness = self.preflight_terminal_unstarted_permits(waits)?;
        self.ready_failure_facts[index] = Some(receipt);
        self.unhealthy = Some((
            receipt.root_index,
            BootGenerationUnhealthyReason::RootReadyFailed,
        ));
        self.phase = BootGenerationPhase::Unhealthy;
        let wakes = commit_permit_readiness(waits, readiness);
        self.bump_transition();
        Ok(BootGenerationWaitCommit::new(
            self.health().expect("unhealthy generation has health"),
            wakes,
        ))
    }

    /// Lost-result recovery for the typed ReadyFailed transaction. This is an observation only:
    /// it neither recreates a receipt nor changes generation health. The matching D90 fact is
    /// checked independently by the outer boot composite.
    pub(crate) fn observe_root_ready_failure(
        &self,
        process: ObjectRef,
        failure_digest: [u8; 32],
    ) -> Result<(), BootGenerationLedgerError> {
        if digest_is_zero(&failure_digest) {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        let root_index = self
            .roots
            .iter()
            .take(blueprint.root_count as usize)
            .position(|root| root.is_some_and(|root| root.process == process))
            .ok_or(BootGenerationLedgerError::UnknownRootProcess)?;
        let Some(receipt) = self.ready_failure_facts[root_index] else {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        };
        if receipt.generation != self.generation.expect("published generation")
            || receipt.root_index as usize != root_index
            || receipt.process != process
            || receipt.start_commit_sequence != self.start_sequences[root_index]
            || receipt.failure_digest != failure_digest
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn mark_root_start_failed(
        &mut self,
        termination: TerminationFact,
    ) -> Result<BootGenerationHealth, BootGenerationLedgerError> {
        self.mark_root_terminated(termination, true)
    }

    #[cfg(test)]
    pub fn mark_root_lost(
        &mut self,
        termination: TerminationFact,
    ) -> Result<BootGenerationHealth, BootGenerationLedgerError> {
        self.mark_root_terminated(termination, false)
    }

    pub(crate) fn mark_root_lost_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        termination: TerminationFact,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<BootGenerationWaitCommit<BootGenerationHealth, THREADS>, BootGenerationLedgerError>
    {
        let (index, reason, already_committed) =
            self.validate_root_termination(termination, false)?;
        if already_committed {
            return Ok(BootGenerationWaitCommit::new(
                self.health().expect("unhealthy generation has health"),
                WakeBatch::new(),
            ));
        }
        let readiness = if self.phase == BootGenerationPhase::Active {
            Some(self.preflight_terminal_unstarted_permits(waits)?)
        } else {
            None
        };
        self.root_termination_facts[index] = Some(termination);
        let wakes = if let Some(readiness) = readiness {
            self.unhealthy = Some((index as u32, reason));
            self.phase = BootGenerationPhase::Unhealthy;
            commit_permit_readiness(waits, readiness)
        } else {
            WakeBatch::new()
        };
        self.bump_transition();
        Ok(BootGenerationWaitCommit::new(
            self.health().expect("unhealthy generation has health"),
            wakes,
        ))
    }

    fn mark_root_terminated(
        &mut self,
        termination: TerminationFact,
        start_failed: bool,
    ) -> Result<BootGenerationHealth, BootGenerationLedgerError> {
        let (index, reason, already_committed) =
            self.validate_root_termination(termination, start_failed)?;
        if already_committed {
            return Ok(self.health().expect("unhealthy generation has health"));
        }
        self.root_termination_facts[index] = Some(termination);
        if self.phase == BootGenerationPhase::Unhealthy {
            self.bump_transition();
            Ok(self.health().expect("unhealthy generation has health"))
        } else {
            Ok(self.enter_unhealthy(index as u32, reason))
        }
    }

    fn validate_root_termination(
        &self,
        termination: TerminationFact,
        start_failed: bool,
    ) -> Result<(usize, BootGenerationUnhealthyReason, bool), BootGenerationLedgerError> {
        if !matches!(
            self.phase,
            BootGenerationPhase::PmHandoffSealed
                | BootGenerationPhase::Active
                | BootGenerationPhase::Unhealthy
        ) {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        let blueprint = self.blueprint.expect("phase has blueprint");
        let index = self
            .roots
            .iter()
            .take(blueprint.root_count as usize)
            .position(|root| root.is_some_and(|root| root.process == termination.process))
            .ok_or(BootGenerationLedgerError::UnknownRootProcess)?;
        let root = self.roots[index].expect("matched materialized root");
        let started = self.started_mask & (1u16 << index) != 0;
        let expected_epoch = if started {
            self.start_lifecycle_epochs[index].expect("started root has lifecycle epoch")
        } else {
            root.prepared_lifecycle_epoch
        };
        if start_failed != (termination.cause == crate::lifecycle::TerminationCause::StartFailed)
            || start_failed == started
            || termination.lifecycle_epoch != expected_epoch
            || termination.address_space != Some(root.address_space)
            || termination.context != Some(root.expected_context)
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let reason = if start_failed {
            BootGenerationUnhealthyReason::RootStartFailed
        } else if index as u32 == blueprint.pm_root_index {
            BootGenerationUnhealthyReason::PmLost
        } else {
            BootGenerationUnhealthyReason::RootLost
        };
        if self.phase == BootGenerationPhase::Unhealthy {
            return match self.root_termination_facts[index] {
                Some(found) if found == termination => Ok((index, reason, true)),
                Some(_) => Err(BootGenerationLedgerError::InvalidFailureFact),
                None => Ok((index, reason, false)),
            };
        }
        if !start_failed {
            self.require_phase(BootGenerationPhase::Active)?;
        }
        Ok((index, reason, false))
    }

    /// Close a failed generation only after the exact HiveBase rollback terminal response has
    /// acknowledged aperture/source closure and `Bound -> Failed`. Local cleanup must already be
    /// complete; a bare source rollback receipt or generic callback can no longer clear the ledger.
    pub(crate) fn acknowledge_inventory_failed(
        &mut self,
        receipt: BootGenerationRollbackReceipt,
        acknowledgment: BootInventoryFailedReceipt,
    ) -> Result<(), BootGenerationLedgerError> {
        if self.last_rollback_receipt == Some(receipt)
            && self.last_inventory_failed_receipt == Some(acknowledgment)
        {
            return Ok(());
        }
        self.validate_rollback_receipt(receipt)?;
        let source = self
            .source_lease
            .expect("prepublication phase has source provenance");
        let source_rollback = acknowledgment.source_rollback();
        if Some(acknowledgment.bound()) != self.inventory_bound
            || source_rollback.boot_attempt() != source.boot_attempt()
            || source_rollback.physical_slot_generation() != source.physical_slot_generation()
            || source_rollback.source_lease_epoch() != receipt.source_lease_epoch
            || source_rollback.boot_generation() != receipt.generation.raw()
            || source_rollback.bundle_digest() != receipt.bundle_digest
            || source_rollback.rollback_digest() != receipt.rollback_digest
            || acknowledgment.terminal_transition_sequence()
                != acknowledgment
                    .bound()
                    .facts()
                    .inventory_transition_sequence()
                    .checked_add(1)
                    .ok_or(BootGenerationLedgerError::InvalidInventoryBinding)?
        {
            return Err(BootGenerationLedgerError::WrongSourceLease);
        }
        self.clear_prepublication();
        self.last_rollback_receipt = Some(receipt);
        self.last_source_rollback_receipt = Some(source_rollback);
        self.last_inventory_failed_receipt = Some(acknowledgment);
        Ok(())
    }

    fn validate_rollback_receipt(
        &self,
        receipt: BootGenerationRollbackReceipt,
    ) -> Result<(), BootGenerationLedgerError> {
        if !matches!(
            self.phase,
            BootGenerationPhase::InventoryBound
                | BootGenerationPhase::CapacityReserved
                | BootGenerationPhase::RootReceiptsComplete
                | BootGenerationPhase::SourceReleasePending
        ) {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        let blueprint = self.blueprint.expect("phase has blueprint");
        let expected_source_epoch = self
            .source_lease
            .map(|source| source.source_lease_epoch())
            .expect("materialization phase has source provenance");
        if receipt.generation != self.generation.expect("phase has generation")
            || receipt.bundle_digest != blueprint.bundle_digest
            || receipt.source_lease_epoch != expected_source_epoch
        {
            return Err(BootGenerationLedgerError::InvalidRollbackReceipt);
        }
        Ok(())
    }

    pub const fn health(&self) -> Option<BootGenerationHealth> {
        match (self.generation, self.phase) {
            (Some(generation), BootGenerationPhase::Active | BootGenerationPhase::Unhealthy) => {
                Some(BootGenerationHealth {
                    generation,
                    started_mask: self.started_mask,
                    ready_mask: self.ready_mask,
                    unhealthy: self.unhealthy,
                })
            }
            _ => None,
        }
    }

    /// Internal idempotence observation for a resident BootRoot D90. This is audit state, not a
    /// capability: callers must still compare the exact ExitOperation/cause/actor/status with the
    /// lifecycle fact before treating a retry as success.
    pub(crate) fn root_termination_fact(
        &self,
        process: ObjectRef,
    ) -> Result<Option<TerminationFact>, BootGenerationLedgerError> {
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        let root_index = self
            .roots
            .iter()
            .take(blueprint.root_count as usize)
            .position(|root| root.is_some_and(|root| root.process == process))
            .ok_or(BootGenerationLedgerError::UnknownRootProcess)?;
        Ok(self.root_termination_facts[root_index])
    }

    /// Canonical resident root identity retained for failure-recovery retry after the
    /// materializer has consumed its move-only launch draft. This is immutable provenance, not
    /// launch authority and not a substitute for the lifecycle CompletionRecord.
    pub(crate) fn root_materialization_receipt(
        &self,
        root_index: usize,
    ) -> Result<BootRootMaterializationReceipt, BootGenerationLedgerError> {
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        if root_index >= blueprint.root_count as usize {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        self.roots[root_index].ok_or(BootGenerationLedgerError::InvalidRootReceipt)
    }

    fn preflight_root(
        &self,
        generation: BootGenerationId,
        root_index: u32,
    ) -> Result<BootRootStartPlan, BootGenerationLedgerError> {
        if generation != self.generation.expect("phase has generation") {
            return Err(BootGenerationLedgerError::WrongGeneration);
        }
        let blueprint = self.blueprint.expect("phase has blueprint");
        let root_blueprint = blueprint
            .root(root_index as usize)
            .ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
        let root = self.roots[root_index as usize].expect("materialized root exists");
        let permit_wait_source = if root_index == blueprint.pm_root_index {
            None
        } else {
            self.start_permit_wait_sources[root_index as usize]
        };
        Ok(BootRootStartPlan {
            generation,
            transition_sequence: self.transition_sequence,
            root_index,
            expected_process: root.process,
            expected_thread: root.thread,
            expected_permit: root.start_permit,
            expected_role: root_blueprint.role,
            expected_address_space: root.address_space,
            expected_launch_authority: root.launch_authority,
            expected_launch_operation: root.launch_operation,
            expected_context: root.expected_context,
            expected_lifecycle_epoch: root.prepared_lifecycle_epoch,
            expected_initial_layout_seal_digest: root.final_layout_digest,
            expected_initial_handle_table: root.initial_handle_table,
            permit_wait_source,
        })
    }

    fn wait_facets_are_complete(&self) -> bool {
        let Some(blueprint) = self.blueprint else {
            return false;
        };
        (0..MAX_BOOT_ROOTS).all(|root_index| {
            let expected = root_index < blueprint.root_count as usize
                && root_index != blueprint.pm_root_index as usize;
            self.start_permit_wait_sources[root_index].is_some() == expected
        })
    }

    fn require_binding(
        &self,
        generation: BootGenerationId,
        bundle_digest: [u8; 32],
        source_lease_epoch: u64,
    ) -> Result<BootGenerationBlueprint, BootGenerationLedgerError> {
        if Some(generation) != self.generation {
            return Err(BootGenerationLedgerError::WrongGeneration);
        }
        let blueprint = self.blueprint.expect("non-empty phase has blueprint");
        if bundle_digest != blueprint.bundle_digest {
            return Err(BootGenerationLedgerError::WrongBundle);
        }
        let source_lease = self
            .source_lease
            .ok_or(BootGenerationLedgerError::WrongSourceLease)?;
        if source_lease_epoch != source_lease.source_lease_epoch() {
            return Err(BootGenerationLedgerError::WrongSourceLease);
        }
        Ok(blueprint)
    }

    fn require_phase(&self, phase: BootGenerationPhase) -> Result<(), BootGenerationLedgerError> {
        if self.phase == phase {
            Ok(())
        } else {
            Err(BootGenerationLedgerError::WrongPhase)
        }
    }

    fn materialized_mask(&self) -> u16 {
        self.roots
            .iter()
            .enumerate()
            .fold(0u16, |mask, (index, root)| {
                if root.is_some() {
                    mask | (1u16 << index)
                } else {
                    mask
                }
            })
    }

    fn bump_transition(&mut self) {
        self.transition_sequence = self
            .transition_sequence
            .checked_add(1)
            .expect("one boot attempt cannot execute 2^64 generation transitions");
    }

    fn clear_prepublication(&mut self) {
        let generation = self
            .generation
            .expect("prepublication generation must own one policy registry");
        assert_eq!(
            self.policy_generation,
            Some(generation),
            "prepublication rollback cannot clear a detached policy registry"
        );
        // SAFETY: exact-generation begin initialized the slot and `policy_generation` remains
        // Some until this one terminal clear. Repeated rollback acknowledgments return before
        // entering this method.
        unsafe { self.invocation_policies.assume_init_drop() };
        self.policy_generation = None;
        self.phase = BootGenerationPhase::Empty;
        self.bump_transition();
        self.generation = None;
        self.source_lease = None;
        self.blueprint = None;
        self.inventory_bound = None;
        self.capacity = None;
        self.roots = [None; MAX_BOOT_ROOTS];
        self.resident_receipt = None;
        self.inventory_frozen = None;
        self.device_operations_issued = false;
        self.pm_handoff = None;
        self.mm_handoff_fact = None;
        self.mm_handoff_digest = [0; 32];
        self.mm_memory_control_fact = None;
        self.mm_memory_control_digest = [0; 32];
        self.mm_initialization_diagnostic = None;
        self.started_mask = 0;
        self.ready_mask = 0;
        self.start_sequences = [0; MAX_BOOT_ROOTS];
        self.start_lifecycle_epochs = [None; MAX_BOOT_ROOTS];
        self.ready_contract_digests = [[0; 32]; MAX_BOOT_ROOTS];
        self.start_permit_wait_sources = [None; MAX_BOOT_ROOTS];
        self.unhealthy = None;
        self.root_termination_facts = [None; MAX_BOOT_ROOTS];
        self.ready_failure_facts = [None; MAX_BOOT_ROOTS];
    }

    fn invocation_policies(
        &self,
        generation: BootGenerationId,
    ) -> Result<&BootGenerationPolicyRegistry, BootGenerationLedgerError> {
        if self.policy_generation != Some(generation) || self.generation != Some(generation) {
            return Err(BootGenerationLedgerError::WrongGeneration);
        }
        // SAFETY: matching `policy_generation` is published only after `init_into` completes and
        // is cleared before the storage may become uninitialized again.
        Ok(unsafe { self.invocation_policies.assume_init_ref() })
    }

    fn invocation_policies_mut(
        &mut self,
        generation: BootGenerationId,
    ) -> Result<&mut BootGenerationPolicyRegistry, BootGenerationLedgerError> {
        if self.policy_generation != Some(generation) || self.generation != Some(generation) {
            return Err(BootGenerationLedgerError::WrongGeneration);
        }
        // SAFETY: same invariant as `invocation_policies`; the exclusive ledger borrow also makes
        // the registry borrow unique.
        Ok(unsafe { self.invocation_policies.assume_init_mut() })
    }

    fn enter_unhealthy(
        &mut self,
        root_index: u32,
        reason: BootGenerationUnhealthyReason,
    ) -> BootGenerationHealth {
        debug_assert!(matches!(
            self.phase,
            BootGenerationPhase::PmHandoffSealed | BootGenerationPhase::Active
        ));
        self.unhealthy = Some((root_index, reason));
        self.phase = BootGenerationPhase::Unhealthy;
        self.bump_transition();
        self.health().expect("unhealthy generation has health")
    }
}

impl InterfacePolicyAccess for BootGenerationLedger {
    fn authorize(
        &self,
        publication: crate::endpoint::EndpointPublication,
        request: InvocationRequest,
        attachments: &[TransferRequest],
        mode: InvokeMode,
        call_kind: InvocationCallKind,
    ) -> Result<InvocationPolicyAuthorization, KernelStatus> {
        let generation = self.active_runtime_generation()?;
        let policies = self
            .invocation_policies(generation)
            .map_err(|_| KernelStatus::StalePermit)?;
        InterfacePolicyAccess::authorize(
            policies,
            publication,
            request,
            attachments,
            mode,
            call_kind,
        )
    }
}

impl Drop for BootGenerationLedger {
    fn drop(&mut self) {
        if self.policy_generation.is_some() {
            // SAFETY: the generation marker is installed only after complete in-place
            // initialization and is cleared whenever prepublication rollback consumes it.
            unsafe { self.invocation_policies.assume_init_drop() };
        }
    }
}

fn destroy_unpublished_sources<
    const THREADS: usize,
    const SOURCES: usize,
    const REGISTRATIONS: usize,
>(
    waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    sources: &mut [Option<WaitSourceId>; MAX_BOOT_ROOTS],
) {
    for source in sources.iter_mut().filter_map(Option::take) {
        let wakes = waits
            .destroy_source(source)
            .expect("a just-created unpublished wait source must remain live");
        assert!(
            wakes.as_slice().is_empty(),
            "an unpublished boot wait source cannot have registrations"
        );
    }
}

fn commit_permit_readiness<
    const THREADS: usize,
    const SOURCES: usize,
    const REGISTRATIONS: usize,
>(
    waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    plan: BootPermitReadinessPlan,
) -> WakeBatch<THREADS> {
    let mut wakes = WakeBatch::new();
    for publish in plan.publishes.into_iter().flatten() {
        let batch = waits
            .publish_readiness(publish.source, publish.readiness)
            .expect("readiness preflight and commit share one exclusive wait gate");
        wakes.extend(batch);
    }
    wakes
}

impl Default for BootGenerationLedger {
    fn default() -> Self {
        Self::new()
    }
}

pub(crate) fn boot_root_input_digest(root: BootRootBlueprint) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(ROOT_INPUT_DIGEST_DOMAIN);
    hasher.update(&root.root_index.to_le_bytes());
    hasher.update(&root.role.raw().to_le_bytes());
    hasher.update(&root.dependency_mask.to_le_bytes());
    hasher.update(&root.root_image_plan_digest);
    hasher.update(&root.execution_context_digest);
    hasher.update(&root.initial_handle_plan_digest);
    hasher.update(&root.root_image_bytes_digest);
    hasher.update(&root.package_revision_digest);
    hasher.update(&root.entry_contract.bytes());
    hasher.update(&root.launch_timeout_ticks.to_le_bytes());
    hasher.update(&root.driver_dma_window_count().to_le_bytes());
    hasher.update(&root.driver_dma_window_policy_digest());
    hasher.update(&root.bulk_buffer_window_count().to_le_bytes());
    hasher.update(&root.bulk_buffer_window_policy_digest());
    *hasher.finalize().as_bytes()
}

fn resident_set_receipt(
    generation: BootGenerationId,
    source_lease_epoch: u64,
    blueprint: BootGenerationBlueprint,
    roots: &[Option<BootRootMaterializationReceipt>; MAX_BOOT_ROOTS],
) -> BootResidentMaterializationReceipt {
    let root_mask = all_roots_mask(blueprint.root_count);
    let mut hasher = blake3::Hasher::new();
    hasher.update(RESIDENT_SET_DIGEST_DOMAIN);
    hasher.update(&generation.raw().to_le_bytes());
    hasher.update(&source_lease_epoch.to_le_bytes());
    hasher.update(&blueprint.bundle_digest);
    hasher.update(&root_mask.to_le_bytes());
    for root in roots.iter().take(blueprint.root_count as usize) {
        let root = root.expect("resident-set construction requires the complete root set");
        hash_root_materialization_receipt(&mut hasher, root);
    }
    let root_set_digest = *hasher.finalize().as_bytes();
    let materialized_operation_digest = boot_generation_materialized_digest(
        generation.raw(),
        blueprint.kernel_binding_digest,
        root_set_digest,
    )
    .expect("verified blueprint and root set have nonzero digest identities");
    BootResidentMaterializationReceipt {
        generation,
        source_lease_epoch,
        bundle_digest: blueprint.bundle_digest,
        root_mask,
        resident_pages: blueprint.requirements.resident_pages(),
        resident_attachments: blueprint.requirements.resident_pages(),
        root_set_digest,
        materialized_operation_digest,
    }
}

pub(crate) fn boot_pm_handoff_digest(
    generation: BootGenerationId,
    bundle_digest: [u8; 32],
    pm_process: ObjectRef,
    pm_initial_table: HandleTableSnapshotId,
    pinned_permit_mask: u16,
    roots: &[Option<BootRootMaterializationReceipt>; MAX_BOOT_ROOTS],
    root_count: u32,
    pm_root_index: u32,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(PM_HANDOFF_DIGEST_DOMAIN);
    hasher.update(&generation.raw().to_le_bytes());
    hasher.update(&bundle_digest);
    hash_object_ref(&mut hasher, pm_process);
    hasher.update(&pm_initial_table.bytes());
    hasher.update(&pinned_permit_mask.to_le_bytes());
    for (index, root) in roots.iter().take(root_count as usize).enumerate() {
        if index as u32 == pm_root_index {
            continue;
        }
        let root = root.expect("handoff digest requires complete root set");
        hasher.update(&(index as u32).to_le_bytes());
        hash_object_ref(&mut hasher, root.start_permit);
    }
    *hasher.finalize().as_bytes()
}

fn boot_mm_handoff_digest(root_index: u32, fact: BootMemoryHandoffCommitFact) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(MM_HANDOFF_DIGEST_DOMAIN);
    hasher.update(&fact.generation().raw().to_le_bytes());
    hasher.update(&root_index.to_le_bytes());
    hasher.update(&fact.mm_role().raw().to_le_bytes());
    hash_start_fact(&mut hasher, fact.start());
    hasher.update(&fact.initial_handle_table().bytes());
    hasher.update(&fact.registry_snapshot_digest());
    hasher.update(&fact.transfer_digest());
    hasher.update(&fact.import_operation_digest());
    hasher.update(&fact.ready_contract_digest());
    *hasher.finalize().as_bytes()
}

fn boot_mm_memory_control_digest(fact: ActiveMemoryControlFact) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(MM_MEMORY_CONTROL_DIGEST_DOMAIN);
    hasher.update(&fact.generation().raw().to_le_bytes());
    hasher.update(&fact.root_index().to_le_bytes());
    hasher.update(&fact.mm_role().raw().to_le_bytes());
    hash_object_ref(&mut hasher, fact.object());
    hash_start_fact(&mut hasher, fact.start());
    hasher.update(&fact.initial_handle_table().bytes());
    hasher.update(&fact.registry_digest());
    hasher.update(&fact.control_epoch().to_le_bytes());
    hasher.update(&fact.dma_profile_digest());
    hasher.update(&fact.bulk_profile_digest());
    *hasher.finalize().as_bytes()
}

fn hash_start_fact(hasher: &mut blake3::Hasher, fact: StartFact) {
    hash_object_ref(hasher, fact.process);
    hash_object_ref(hasher, fact.thread);
    hasher.update(&fact.launch.raw().to_le_bytes());
    hasher.update(&fact.lifecycle_epoch.raw().to_le_bytes());
    hasher.update(fact.initial_grant_digest.as_bytes());
    hasher.update(&fact.initial_layout_seal_digest);
    hasher.update(&fact.address_space.slot.to_le_bytes());
    hasher.update(&fact.address_space.generation.to_le_bytes());
    match fact.issuer {
        PermitIssuer::Assembler { assembly } => {
            hasher.update(&[0]);
            hasher.update(&assembly.raw().to_le_bytes());
        }
        PermitIssuer::BootServiceSet { generation } => {
            hasher.update(&[1]);
            hasher.update(&generation.raw().to_le_bytes());
        }
    }
    match fact.context.subject {
        ExecutionSubject::User(user) => {
            hasher.update(&[0]);
            hasher.update(&user.raw().to_le_bytes());
        }
        ExecutionSubject::BootRoot { generation, role } => {
            hasher.update(&[1]);
            hasher.update(&generation.raw().to_le_bytes());
            hasher.update(&role.raw().to_le_bytes());
        }
    }
    hasher.update(&fact.context.workspace.workspace.raw().to_le_bytes());
    hasher.update(&fact.context.workspace.generation.to_le_bytes());
    hasher.update(&fact.context.package_instance.raw().to_le_bytes());
    hash_object_ref(hasher, fact.context.process);
    hasher.update(&fact.abi_revision.to_le_bytes());
    hasher.update(&fact.start_commit_sequence.to_le_bytes());
}

const fn all_roots_mask(root_count: u32) -> u16 {
    if root_count == 0 {
        0
    } else if root_count == 16 {
        u16::MAX
    } else {
        (1u16 << root_count) - 1
    }
}

fn matches_start_fact(plan: BootRootStartPlan, fact: StartFact) -> bool {
    fact.process == plan.expected_process
        && fact.thread == plan.expected_thread
        && fact.launch == plan.expected_launch_operation
        && fact.start_commit_sequence != 0
        && fact.abi_revision == KERNEL_ABI_REVISION
        && fact.address_space == plan.expected_address_space
        && fact.issuer
            == PermitIssuer::BootServiceSet {
                generation: plan.generation,
            }
        && fact.context == plan.expected_context
        && fact.lifecycle_epoch == plan.expected_lifecycle_epoch
        && fact.initial_layout_seal_digest == plan.expected_initial_layout_seal_digest
        && fact.context.subject
            == (ExecutionSubject::BootRoot {
                generation: plan.generation,
                role: plan.expected_role,
            })
}

fn hash_object_ref(hasher: &mut blake3::Hasher, object: ObjectRef) {
    hasher.update(&(object.kind as u16).to_le_bytes());
    hasher.update(&object.slot.to_le_bytes());
    hasher.update(&object.generation.to_le_bytes());
}

fn hash_root_materialization_receipt(
    hasher: &mut blake3::Hasher,
    root: BootRootMaterializationReceipt,
) {
    hasher.update(&root.root_index.to_le_bytes());
    hasher.update(&root.role.raw().to_le_bytes());
    hasher.update(&root.bundle_digest);
    hasher.update(&root.source_lease_epoch.to_le_bytes());
    hasher.update(&root.root_input_digest);
    hash_object_ref(hasher, root.process);
    hash_object_ref(hasher, root.thread);
    hasher.update(&root.address_space.slot.to_le_bytes());
    hasher.update(&root.address_space.generation.to_le_bytes());
    hash_object_ref(hasher, root.launch_authority);
    hasher.update(&root.launch_operation.raw().to_le_bytes());
    hash_object_ref(hasher, root.start_permit);
    hasher.update(&root.prepared_lifecycle_epoch.raw().to_le_bytes());
    match root.expected_context.subject {
        ExecutionSubject::BootRoot { generation, role } => {
            hasher.update(&1u16.to_le_bytes());
            hasher.update(&generation.raw().to_le_bytes());
            hasher.update(&role.raw().to_le_bytes());
        }
        ExecutionSubject::User(_) => {
            unreachable!("root receipt constructor rejects a user execution subject")
        }
    }
    hasher.update(
        &root
            .expected_context
            .workspace
            .workspace
            .raw()
            .to_le_bytes(),
    );
    hasher.update(&root.expected_context.workspace.generation.to_le_bytes());
    hasher.update(&root.expected_context.package_instance.raw().to_le_bytes());
    hash_object_ref(hasher, root.expected_context.process);
    hasher.update(&root.final_layout_digest);
    hasher.update(&root.initial_handle_table.bytes());
    hasher.update(&root.resident_pages.to_le_bytes());
    hasher.update(&root.resident_attachments.to_le_bytes());
    hasher.update(&root.materialization_digest);
}

const fn digest_is_zero(digest: &[u8; 32]) -> bool {
    let mut index = 0;
    while index < digest.len() {
        if digest[index] != 0 {
            return false;
        }
        index += 1;
    }
    true
}

#[cfg(test)]
mod runtime_gate_tests {
    use super::*;
    use crate::{
        endpoint::EndpointPublication,
        invocation::{InvocationBudgetSet, InvocationPolicyDecision},
        invocation_policy::{InvocationPolicyRule, InvocationPolicySetKey},
    };
    use shared::kernel_abi::{OperationId, MAX_DESCRIPTOR_WORDS, MAX_INLINE_WORDS};

    #[test]
    fn ordinary_runtime_generation_exists_only_while_active() {
        let generation = BootGenerationId::new(17).unwrap();
        let mut ledger = BootGenerationLedger::new();
        assert_eq!(
            ledger.active_runtime_generation(),
            Err(KernelStatus::UnsupportedOperation)
        );
        ledger.generation = Some(generation);
        ledger.phase = BootGenerationPhase::Active;
        assert_eq!(
            ledger.active_runtime_generation(),
            Err(KernelStatus::StalePermit)
        );
        BootGenerationPolicyRegistry::init_into(&mut ledger.invocation_policies, generation);
        ledger.policy_generation = Some(generation);
        assert_eq!(ledger.active_runtime_generation(), Ok(generation));
        ledger.phase = BootGenerationPhase::Unhealthy;
        assert_eq!(
            ledger.active_runtime_generation(),
            Err(KernelStatus::UnsupportedOperation)
        );
    }

    #[test]
    fn ledger_policy_facet_is_read_only_and_active_generation_gated() {
        let generation = BootGenerationId::new(19).unwrap();
        let mut ledger = BootGenerationLedger::new();
        ledger.generation = Some(generation);
        BootGenerationPolicyRegistry::init_into(&mut ledger.invocation_policies, generation);
        ledger.policy_generation = Some(generation);
        ledger.phase = BootGenerationPhase::BlueprintDerived;

        let publication = EndpointPublication {
            package_instance_id: [1, 0],
            workspace_id: [2, 0],
            interface_id: [3, 4],
            interface_revision: 5,
            operation_set_id: 6,
            invocation_policy_id: 7,
        };
        let decision = InvocationPolicyDecision {
            operation_units: 1,
            maximum_call_ticks: 10,
            reservation: InvocationBudgetSet::new(1, 0, 0, 0),
            per_origin_outstanding_limit: 1,
            per_origin_budget_limit: InvocationBudgetSet::new(1, 0, 0, 0),
            maximum_delegation_depth: 0,
        };
        let rule = InvocationPolicyRule::new(
            OperationId(8),
            InvokeMode::Start,
            InvocationCallKind::Own,
            0,
            0,
            0,
            0,
            0,
            InvocationPolicyRule::empty_attachments(),
            decision,
        );
        let seal = ledger
            .invocation_policies_mut(generation)
            .unwrap()
            .install_set(
                PermitIssuer::BootServiceSet { generation },
                InvocationPolicySetKey::from_publication(publication),
                &[rule],
            )
            .unwrap();
        let request = InvocationRequest {
            expected_interface_revision: publication.interface_revision,
            operation: OperationId(8),
            inline_count: 0,
            inline: [0; MAX_INLINE_WORDS as usize],
            descriptor_word_count: 0,
            descriptor_words: [0; MAX_DESCRIPTOR_WORDS as usize],
            attachment_count: 0,
        };
        assert_eq!(
            InterfacePolicyAccess::authorize(
                &ledger,
                publication,
                request,
                &[],
                InvokeMode::Start,
                InvocationCallKind::Own,
            ),
            Err(KernelStatus::UnsupportedOperation)
        );

        ledger.phase = BootGenerationPhase::Active;
        assert_eq!(
            InterfacePolicyAccess::authorize(
                &ledger,
                publication,
                request,
                &[],
                InvokeMode::Start,
                InvocationCallKind::Own,
            ),
            Ok(InvocationPolicyAuthorization {
                decision,
                policy_set_digest: seal.digest(),
            })
        );

        ledger.phase = BootGenerationPhase::Unhealthy;
        assert_eq!(
            InterfacePolicyAccess::authorize(
                &ledger,
                publication,
                request,
                &[],
                InvokeMode::Start,
                InvocationCallKind::Own,
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
    }
}
