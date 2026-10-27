//! D114 single-generation preparation, publication and health ledger.
//!
//! This module does not allocate pages or lifecycle objects.  It consumes opaque receipts from
//! those kernel-private authorities and makes their ordering/binding mechanically checkable.  No
//! type here is decoded from Native ABI or IPC, and none of the receipts is a capability.

use core::mem::MaybeUninit;

use shared::{
    boot_bundle::{BootBundleSourceRollbackReceipt, M1LocalSourceIdentity, MAX_BOOT_ROOTS},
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
    boot_materializer::{
        BootMaterializerError, BootMaterializerRollbackReceipt, BootPublishedRollbackOutcome,
        BootResidentGateway, BootRootMaterializer,
    },
    boot_memory_handoff::{
        BootMemoryHandoffArmedFact, BootMemoryHandoffCommitFact, PreparedBootMemoryHandoffCommit,
    },
    boot_private_handoff::{
        BootInventoryBoundReceipt, BootInventoryFailedReceipt, BootInventoryFrozenReceipt,
    },
    capability::{HandleTableSnapshotId, ObjectAccess, ObjectRef, TransferRequest},
    fault::{
        FaultDispatchAuthority, PreparedUnpublishedFaultRollback, ResidentPageAuthority,
        UnpublishedFaultRollbackFact, UnpublishedViewLease,
    },
    invocation::{AuditCapacityFailure, InvocationPolicyAuthorization, InvocationRequest},
    invocation_policy::InvocationPolicyRegistry,
    ipc_core::{InterfacePolicyAccess, InvocationCallKind},
    lifecycle::{
        AddressSpaceClosureFact, AddressSpaceClosureKind, AddressSpaceClosureOutcome,
        AddressSpaceId, BootGenerationId, BootRootLaunchDraft, BoundExecutionContext,
        CompletionRecord, ExecutionSubject, ExitOperationId, InitialPagerMode, LifecycleEpoch,
        PermitIssuer, PreparedBootRootReady, ProcessHandleTableAccess, ProcessPublicationAccess,
        RootRoleId, StartCommitAuthority, StartFact, TerminationCause, TerminationFact,
        MAX_LAYOUT_MAPPINGS,
    },
    memory_control::{ActiveMemoryControlFact, PreparedMemoryControlActivation},
    wait::{PreparedReadinessBatch, WaitCore, WaitEvent, WaitSourceId, WakeBatch},
};
use shared::kernel_abi::KERNEL_ABI_REVISION;

#[cfg(not(feature = "c4-memory-import"))]
const ROOT_INPUT_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootRootInput v6\0";
#[cfg(feature = "c4-memory-import")]
const ROOT_INPUT_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootRootInput v7\0";
const RESIDENT_SET_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootResidentRootSet v3\0";
const PM_HANDOFF_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootPmHandoff v1\0";
const MM_HANDOFF_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootMmHandoffCommit v3\0";
const MM_MEMORY_CONTROL_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootMmMemoryControl v4\0";

/// Current M1 build profile: every production Endpoint can bind one complete immutable policy
/// set. Per-set framing and the pooled registry are independent limits: ordinary Header rev2
/// permits 23 MM rules without enlarging the original 256-slot physical rule registry.
pub const BOOT_GENERATION_POLICY_SETS: usize = MAX_BOOT_ROOTS;
pub const BOOT_GENERATION_POLICY_RULES: usize = 256;
type BootGenerationPolicyRegistry =
    InvocationPolicyRegistry<BOOT_GENERATION_POLICY_SETS, BOOT_GENERATION_POLICY_RULES>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootGenerationPhase {
    Empty,
    BlueprintDerived,
    InventoryBound,
    /// All initial view leases have moved from the materializer into this ledger. The leases are
    /// retained here for prepublication rollback; capacity and root receipts are still absent.
    RootViewsUnpublished,
    /// All initial view leases have been consumed by unpublished rollback. The materializer is
    /// finishing its bounded capacity/scrub tail before the generation can return to inventory.
    RootViewsRollbackPending,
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
pub(crate) struct RootViewLeaseAdoptionIdentity {
    pub(crate) address_space: AddressSpaceId,
    pub(crate) pager_mode: InitialPagerMode,
    pub(crate) digest: [u8; 32],
    pub(crate) count: u32,
}

/// Effect-free admission for the one-way materializer -> ledger lease handoff. This plan carries
/// identities only; the move-only leases remain in the caller until the infallible commit.
#[must_use = "a root-view adoption plan must be committed immediately"]
pub(crate) struct PreparedRootViewLeaseAdoption {
    generation: BootGenerationId,
    root_count: usize,
    transition_sequence: u64,
    identities: [Option<RootViewLeaseAdoptionIdentity>; MAX_BOOT_ROOTS],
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
        if source_lease_epoch == 0 {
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
    system_issuer: Option<ObjectRef>,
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
    fn overlaps_launch_authority(self, other: Self) -> bool {
        self.launch_authority.slot == other.launch_authority.slot
            || self.system_issuer.is_some_and(|issuer| {
                issuer.slot == other.launch_authority.slot
                    || other.system_issuer.is_some_and(|other| issuer.slot == other.slot)
            })
            || other.system_issuer.is_some_and(|issuer| issuer.slot == self.launch_authority.slot)
    }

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
        system_issuer: Option<ObjectRef>,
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
        // Handles and the bound context were minted by the typed allocators and the materializer
        // in this same synchronous chain, so their kinds, nonzero generations and context
        // equality are construction invariants checked only in debug builds. The digests were
        // all computed by kernel hashers over nonempty domains; a zero digest is not
        // constructible and is no longer re-checked here. What stays a hard check is the
        // cross-fact validation: bounds, the nonzero launch operation and the requirement that a
        // SYSTEM issuer never shares the root launch-authority slot.
        debug_assert!(process.kind == HandleType::Process && process.generation != 0);
        debug_assert!(thread.kind == HandleType::Thread && thread.generation != 0);
        debug_assert!(
            launch_authority.kind == HandleType::LaunchAuthority
                && launch_authority.generation != 0
        );
        debug_assert!(system_issuer.is_none_or(|issuer| {
            issuer.kind == HandleType::LaunchAuthority && issuer.generation != 0
        }));
        debug_assert!(start_permit.kind == HandleType::StartPermit && start_permit.generation != 0);
        debug_assert!(address_space.generation != 0);
        debug_assert!(expected_context.process == process);
        debug_assert!(
            expected_context.subject == (ExecutionSubject::BootRoot { generation, role })
        );
        if source_lease_epoch == 0
            || root_index >= MAX_BOOT_ROOTS as u32
            || system_issuer.is_some_and(|issuer| issuer.slot == launch_authority.slot)
            || launch_operation.raw() == 0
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
            system_issuer,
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

    pub(crate) const fn system_issuer(self) -> Option<ObjectRef> {
        self.system_issuer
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
        if pm_process.kind != HandleType::Process || pm_process.generation == 0 {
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
    m1_local_source: Option<M1LocalSourceIdentity>,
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
        m1_local_source: Option<M1LocalSourceIdentity>,
        released_objects: u32,
        released_mappings: u32,
        released_pages: u64,
        released_root_launches: u32,
        released_address_spaces: u32,
        rollback_digest: [u8; 32],
    ) -> Option<Self> {
        if source_lease_epoch == 0 {
            return None;
        }
        if let Some(identity) = m1_local_source {
            if identity.source_lease_epoch() != source_lease_epoch {
                return None;
            }
            let local_digest = identity.local_digest();
            let mut index = 0;
            while index < 32 {
                if local_digest[index] != bundle_digest[index] {
                    return None;
                }
                index += 1;
            }
        }
        Some(Self {
            generation,
            bundle_digest,
            source_lease_epoch,
            m1_local_source,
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
            None,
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

    pub const fn m1_local_source(self) -> Option<M1LocalSourceIdentity> {
        self.m1_local_source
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
pub enum BootGenerationFirstFailure {
    Root {
        root_index: u32,
        reason: BootGenerationUnhealthyReason,
    },
    AuditCapacity(AuditCapacityFailure),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootGenerationHealth {
    pub generation: BootGenerationId,
    pub started_mask: u16,
    pub ready_mask: u16,
    pub unhealthy: Option<BootGenerationFirstFailure>,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    expected_system_issuer: Option<ObjectRef>,
    expected_launch_operation: crate::lifecycle::LaunchOperationId,
    expected_context: BoundExecutionContext,
    expected_lifecycle_epoch: LifecycleEpoch,
    expected_initial_layout_seal_digest: [u8; 32],
    expected_initial_handle_table: HandleTableSnapshotId,
    permit_wait_source: Option<WaitSourceId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RetainedUnpublishedRootIdentity {
    generation: BootGenerationId,
    root_index: u32,
    role: RootRoleId,
    process: ObjectRef,
    address_space: AddressSpaceId,
    lifecycle_epoch: LifecycleEpoch,
    exit: ExitOperationId,
    initial_layout_seal_digest: [u8; 32],
    context: BoundExecutionContext,
    adopted_view: RootViewLeaseAdoptionIdentity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BootPermitReadinessPublish {
    source: WaitSourceId,
    readiness: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RootViewLeaseAccess {
    ActiveOnly,
    TerminalCleanup,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootPermitReadinessPlan {
    transition_sequence: u64,
    publishes: [Option<BootPermitReadinessPublish>; MAX_BOOT_ROOTS],
}

/// Ordinary Ready's joint ledger/wait preview.  The wait preview is shadow-state evidence, not
/// a terminal-result token; only its exact move-only value may cross the single mutation gate.
#[must_use = "ordinary Ready must consume its complete ledger/wait preview"]
pub(crate) struct PreparedBootRootReadyWait<const THREADS: usize> {
    receipt: BootRootReadyReceipt,
    transition_sequence: u64,
    readiness: BootPermitReadinessPlan,
    waits: PreparedReadinessBatch<THREADS, MAX_BOOT_ROOTS>,
}

impl<const THREADS: usize> PreparedBootRootReadyWait<THREADS> {
    pub(crate) fn wakes(&self) -> &WakeBatch<THREADS> {
        self.waits.wakes()
    }

    pub(crate) fn readiness_entries(
        &self,
    ) -> impl Iterator<Item = crate::wait::ReadinessPreviewWake> + '_ {
        self.waits.entries()
    }

    pub(crate) fn wait_preview(&self) -> &PreparedReadinessBatch<THREADS, MAX_BOOT_ROOTS> {
        &self.waits
    }
}

impl BootPermitReadinessPlan {
    const fn empty(transition_sequence: u64) -> Self {
        Self {
            transition_sequence,
            publishes: [None; MAX_BOOT_ROOTS],
        }
    }

    fn publish_wait_events(self) -> ([WaitEvent; MAX_BOOT_ROOTS], usize) {
        let mut events = [WaitEvent::DestroySource {
            source: WaitSourceId {
                slot: u32::MAX,
                generation: 0,
            },
        }; MAX_BOOT_ROOTS];
        let mut count = 0;
        for publish in self.publishes.into_iter().flatten() {
            events[count] = WaitEvent::PublishReadiness {
                source: publish.source,
                readiness: publish.readiness,
                terminal: publish.readiness == START_PERMIT_READY_TERMINAL,
            };
            count += 1;
        }
        (events, count)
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

/// Effect-free admission for PM StartCommit.  It deliberately does not create any WaitSource;
/// the materializer consumes this token only after every lifecycle/endpoint/facet failure path has
/// been prepared.  The late-arm step then turns it into [`PreparedBootPmStart`] in one final
/// wait-core/ledger mutation.
#[must_use = "PM start admission must be consumed by the late wait-facet arm"]
pub(crate) struct PreparedBootPmStartAdmission {
    generation: BootGenerationId,
    transition_sequence: u64,
    arm_transition_sequence: u64,
    root_transition_sequence: u64,
    handoff: BootPmHandoffReceipt,
    root_start: BootRootStartPlan,
}

/// Bounded handoff for the one recovery step after PM StartCommit failed.  It proves that PM is
/// already terminal while every non-PM root still owns its unpublished lease and boot wait facet.
/// The normalizer consumes this token only after typed initial-handle cleanup has been preflighted;
/// it does not perform D130 detach/fault/StartFailed work.
#[must_use = "PM start-failure normalization must consume its exact ledger witness"]
pub(crate) struct PreparedPmStartFailedNormalization {
    generation: BootGenerationId,
    transition_sequence: u64,
    pm_root_index: u32,
    root_count: u32,
    roots: [Option<BootRootStartPlan>; MAX_BOOT_ROOTS],
    wait_sources: [Option<WaitSourceId>; MAX_BOOT_ROOTS],
}

/// A non-PM admission plan fixes both legal outcomes before lifecycle publication: success
/// terminalizes this exact StartPermit; any later authority rejection poisons the generation and
/// terminalizes every still-unstarted permit. Both halves are preflighted against one WaitCore
/// sequence domain before the operation crosses its terminal boundary.
#[must_use = "a prepared root start must commit either success or generation-terminal failure"]
#[derive(Clone, Copy)]
pub(crate) struct PreparedBootRootStart {
    root_start: BootRootStartPlan,
    success_readiness: BootPermitReadinessPlan,
    failure_readiness: BootPermitReadinessPlan,
}

/// Exact failure tail for an unstarted non-PM root. Start admission derives this proof after
/// its dependency gate; explicit PM abandonment derives it without requiring dependencies to
/// be Ready. Both commit only after the original typed rollback has completed.
#[must_use = "a prepared unstarted root failure must commit with the exact D90 StartFailed fact"]
pub(crate) struct PreparedBootRootFailure {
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
    completed_root_mask: u16,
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

#[derive(Clone, Copy)]
enum BootRootTerminationSelector {
    Ordinary,
    MmReady,
    MmPreReady,
}

enum BootRootTerminationDisposition {
    Fresh {
        terminal_readiness: BootPermitReadinessPlan,
    },
    Replay {
        termination: TerminationFact,
    },
}

/// Generation-aware D90 admission for one already-started non-PM root. The Active generation's
/// first failure publishes terminal readiness; later fresh deaths and exact replays observe the
/// retained terminal snapshot without repairing it. Later roots keep the original unhealthy cause
/// while still appending their exact per-root facts. Ready failure carries the typed gate receipt
/// and is therefore not interchangeable with ordinary root loss.
#[must_use = "a prepared boot root termination must commit with the exact D90 termination fact"]
pub(crate) struct PreparedBootRootTermination {
    transition_sequence: u64,
    root: BootRootStartPlan,
    kind: BootRootTerminationKind,
    disposition: BootRootTerminationDisposition,
}

#[must_use = "a prepared root termination wait batch must be committed"]
pub(crate) struct PreparedBootRootTerminationWithWait<const THREADS: usize> {
    state: PreparedBootRootTermination,
    waits: PreparedReadinessBatch<THREADS, MAX_BOOT_ROOTS>,
}

#[must_use = "an audit-capacity failure must commit its generation health and wait publication"]
pub(crate) struct PreparedBootAuditCapacityFailure<const THREADS: usize> {
    generation: BootGenerationId,
    transition_sequence: u64,
    fact: AuditCapacityFailure,
    terminal_readiness: BootPermitReadinessPlan,
    waits: PreparedReadinessBatch<THREADS, MAX_BOOT_ROOTS>,
}

impl<const THREADS: usize> PreparedBootAuditCapacityFailure<THREADS> {
    pub(crate) fn wait_preview(&self) -> &PreparedReadinessBatch<THREADS, MAX_BOOT_ROOTS> {
        &self.waits
    }
}

impl PreparedBootRootTermination {
    pub(crate) fn assert_unconsumed(&self, ledger: &BootGenerationLedger) {
        assert_ne!(self.transition_sequence, 0);
        assert_eq!(self.transition_sequence, ledger.transition_sequence);
    }

    pub(crate) const fn root(&self) -> BootRootStartPlan {
        self.root
    }

    /// Borrow the exact retained D90 identity for read-only prospective-loss checks.
    pub(crate) const fn root_ref(&self) -> &BootRootStartPlan {
        &self.root
    }

    pub(crate) const fn transition_sequence(&self) -> u64 {
        self.transition_sequence
    }

    pub(crate) const fn replay_termination(&self) -> Option<TerminationFact> {
        match &self.disposition {
            BootRootTerminationDisposition::Fresh { .. } => None,
            BootRootTerminationDisposition::Replay { termination, .. } => Some(*termination),
        }
    }

    pub(crate) fn readiness_events(&self) -> ([WaitEvent; MAX_BOOT_ROOTS], usize) {
        match &self.disposition {
            BootRootTerminationDisposition::Fresh { terminal_readiness } => {
                terminal_readiness.publish_wait_events()
            }
            BootRootTerminationDisposition::Replay { .. } => {
                BootPermitReadinessPlan::empty(self.transition_sequence).publish_wait_events()
            }
        }
    }
}

impl<const THREADS: usize> PreparedBootRootTerminationWithWait<THREADS> {
    pub(crate) const fn root(&self) -> BootRootStartPlan {
        self.state.root()
    }

    pub(crate) const fn replay_termination(&self) -> Option<TerminationFact> {
        self.state.replay_termination()
    }
}

/// Armed handoff、MM private import 与 generation Ready 的短生命 joint plan。
/// 它不拥有 registry；只把 handoff authority 的 exact fact 固定到当前 ledger transition。
#[must_use = "MM handoff readiness must commit after registry ownership transfer"]
pub(crate) struct PreparedBootMmReady<const THREADS: usize> {
    transition_sequence: u64,
    root_index: u32,
    fact: BootMemoryHandoffCommitFact,
    handoff_digest: [u8; 32],
    memory_control_fact: ActiveMemoryControlFact,
    memory_control_digest: [u8; 32],
    readiness: BootPermitReadinessPlan,
    waits: PreparedReadinessBatch<THREADS, MAX_BOOT_ROOTS>,
}

#[must_use = "published root-closure preflight must be consumed by the same runtime gate"]
pub(crate) enum PreparedPublishedRootClosure {
    OrdinaryProcess,
    BootRoot {
        root_index: usize,
        termination: TerminationFact,
        lifecycle_epoch: LifecycleEpoch,
        address_space: AddressSpaceId,
        initial_layout_seal_digest: [u8; 32],
    },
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

    pub(crate) const fn system_issuer(self) -> Option<ObjectRef> {
        self.expected_system_issuer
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

    pub(crate) const fn permit_wait_source(self) -> Option<WaitSourceId> {
        self.permit_wait_source
    }
}

#[cfg(test)]
pub(crate) fn boot_root_start_plan_for_test(
    generation: BootGenerationId,
    transition_sequence: u64,
    root_index: u32,
    process: ObjectRef,
    thread: ObjectRef,
    permit: ObjectRef,
    role: RootRoleId,
    address_space: AddressSpaceId,
    launch_authority: ObjectRef,
    system_issuer: Option<ObjectRef>,
    launch_operation: crate::lifecycle::LaunchOperationId,
    context: BoundExecutionContext,
    lifecycle_epoch: LifecycleEpoch,
    initial_layout_seal_digest: [u8; 32],
    initial_handle_table: HandleTableSnapshotId,
    permit_wait_source: Option<WaitSourceId>,
) -> BootRootStartPlan {
    BootRootStartPlan {
        generation,
        transition_sequence,
        root_index,
        expected_process: process,
        expected_thread: thread,
        expected_permit: permit,
        expected_role: role,
        expected_address_space: address_space,
        expected_launch_authority: launch_authority,
        expected_system_issuer: system_issuer,
        expected_launch_operation: launch_operation,
        expected_context: context,
        expected_lifecycle_epoch: lifecycle_epoch,
        expected_initial_layout_seal_digest: initial_layout_seal_digest,
        expected_initial_handle_table: initial_handle_table,
        permit_wait_source,
    }
}

impl PreparedBootPmStart {
    pub(crate) const fn root_start(&self) -> BootRootStartPlan {
        self.root_start
    }
}

impl PreparedBootPmStartAdmission {
    pub(crate) const fn root_start(&self) -> BootRootStartPlan {
        self.root_start
    }
}

impl PreparedPmStartFailedNormalization {
    pub(crate) const fn pm_root(&self) -> BootRootStartPlan {
        self.roots[self.pm_root_index as usize].expect("PM normalization token contains PM root")
    }

    pub(crate) const fn root(&self, root_index: usize) -> Option<BootRootStartPlan> {
        if root_index >= MAX_BOOT_ROOTS {
            None
        } else {
            self.roots[root_index]
        }
    }
}

impl PreparedBootRootStart {
    pub(crate) const fn root_start(&self) -> BootRootStartPlan {
        self.root_start
    }

    pub(crate) const fn failure_plan(self) -> PreparedBootRootFailure {
        PreparedBootRootFailure {
            root_start: self.root_start,
            failure_readiness: self.failure_readiness,
        }
    }
}

impl PreparedBootRootFailure {
    pub(crate) const fn root_start(&self) -> BootRootStartPlan {
        self.root_start
    }
}

impl PreparedBootPmTermination {
    pub(crate) const fn completed_root_mask(&self) -> u16 {
        self.completed_root_mask
    }

    pub(crate) const fn pm_root(&self) -> BootRootStartPlan {
        self.pm_root
    }

    pub(crate) const fn unstarted_roots(&self) -> &[Option<BootRootStartPlan>; MAX_BOOT_ROOTS] {
        &self.unstarted_roots
    }

    pub(crate) fn readiness_events(&self) -> ([WaitEvent; MAX_BOOT_ROOTS], usize) {
        self.terminal_readiness.map_or_else(
            || BootPermitReadinessPlan::empty(self.transition_sequence).publish_wait_events(),
            BootPermitReadinessPlan::publish_wait_events,
        )
    }
}

/// Short-lived transaction that owns the authenticated source borrow while roots are copied and
/// sealed.  Dropping it early does not clear the ledger or release the HiveBase lease: the ledger
/// remains pre-publication and can only be cleared by an exact rollback receipt.
pub struct BootGenerationMaterialization<'source, 'ledger> {
    ledger: &'ledger mut BootGenerationLedger,
    source: MaybeUninit<BootGenerationMaterializationSource<'source>>,
    source_live: bool,
    generation: BootGenerationId,
}

impl<'source> BootGenerationMaterialization<'source, '_> {
    /// Only the live transaction exposes its source. Storage is cleared as soon as the exact
    /// resident receipt consumes the borrow, so retained scratch cannot become a second loader.
    fn source(&self) -> Option<&BootGenerationMaterializationSource<'source>> {
        self.source_live
            .then(|| unsafe { self.source.assume_init_ref() })
    }

    fn release_source(&mut self) {
        if self.source_live {
            unsafe { self.source.assume_init_drop() };
            self.source_live = false;
            // This is uninitialized storage again. Retain the pointer erasure even when the
            // retired transaction is never read again in this kernel incarnation.
            let bytes = self.source.as_mut_ptr().cast::<u8>();
            for index in 0..core::mem::size_of_val(&self.source) {
                unsafe { bytes.add(index).write_volatile(0) };
            }
        }
    }

    /// Erase unpublished or already-dropped transaction storage, including rejected partial
    /// proofs. This does not release a live transaction or mutate its ledger/provider state.
    pub(crate) fn clear_storage(out: &mut MaybeUninit<Self>) {
        let bytes = out.as_mut_ptr().cast::<u8>();
        for index in 0..core::mem::size_of_val(out) {
            unsafe { bytes.add(index).write_volatile(0) };
        }
    }

    /// # Safety
    /// `out` must be unpublished transaction storage. The caller must initialize this source
    /// slot completely before `begin_in_place`, and never expose a partial transaction.
    pub(crate) unsafe fn source_slot<'slot>(
        out: &'slot mut MaybeUninit<Self>,
    ) -> &'slot mut MaybeUninit<BootGenerationMaterializationSource<'source>> {
        unsafe { &mut *core::ptr::addr_of_mut!((*out.as_mut_ptr()).source) }
    }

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
        self.source()
            .map(BootGenerationMaterializationSource::blueprint)
            .or(self.ledger.blueprint)
            .expect("materialization transaction has a blueprint")
    }

    pub(crate) fn blueprint_ref(&self) -> &BootGenerationBlueprint {
        self.source()
            .map(BootGenerationMaterializationSource::blueprint_ref)
            .or_else(|| self.ledger.blueprint.as_ref())
            .expect("materialization transaction has a blueprint")
    }

    /// Exact protected-source lease that remains borrowed by this transaction. Boot page
    /// identities bind this epoch before any backing exists; once resident materialization
    /// consumes the source, the transaction deliberately stops exposing it.
    pub fn source_lease(
        &self,
    ) -> Result<shared::boot_bundle::BootBundleSourceLeaseReceipt, BootGenerationLedgerError> {
        self.source()
            .map(BootGenerationMaterializationSource::source_lease)
            .ok_or(BootGenerationLedgerError::WrongSourceLease)
    }

    /// Borrow one exact root from the still-live authenticated source.  Once the resident receipt
    /// has consumed that source, no bundle bytes can be recovered through the ledger.
    pub fn root(
        &self,
        root_index: usize,
    ) -> Result<BootRootMaterializationSource<'source>, BootGenerationLedgerError> {
        self.source()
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
        self.source()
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

    pub(crate) fn boot_clock_frequency(&self) -> Result<u64, BootGenerationLedgerError> {
        self.ledger.boot_clock_frequency()
    }

    pub(crate) const fn phase(&self) -> BootGenerationPhase {
        self.ledger.phase()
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

    /// Adopt the complete canonical staged-view prefix before any resident attachment or PTE is
    /// published. Ledger and fault checks are effect-free; only after both pass are all tokens
    /// consumed and the resulting leases moved into the ledger in one infallible transition.
    pub(crate) fn preflight_root_view_lease_adoption(
        &self,
        identities: [Option<RootViewLeaseAdoptionIdentity>; MAX_BOOT_ROOTS],
    ) -> Result<PreparedRootViewLeaseAdoption, BootGenerationLedgerError> {
        self.ledger
            .preflight_root_view_lease_adoption(self.generation, identities)
    }

    pub(crate) fn commit_root_view_lease_adoption(
        &mut self,
        prepared: PreparedRootViewLeaseAdoption,
        leases: [Option<UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>>; MAX_BOOT_ROOTS],
    ) {
        self.ledger
            .commit_root_view_lease_adoption(prepared, leases);
    }

    /// Narrow pre-Frozen projection used only by the materializer rollback preflight while this
    /// transaction still owns the ledger borrow.
    pub(crate) fn preflight_materializer_root_view_lease(
        &self,
        root_index: usize,
        generation: BootGenerationId,
        role: RootRoleId,
        address_space: AddressSpaceId,
    ) -> Result<&UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>, BootGenerationLedgerError> {
        self.ledger.preflight_materializer_root_view_lease(
            root_index,
            generation,
            role,
            address_space,
        )
    }

    /// Atomically publish one already-verified materializer journal into the generation ledger.
    /// Every check is effect-free; only after the whole capacity/root set and source binding pass
    /// does the ledger cross the three internal milestones and consume the Rust source borrow.
    pub(crate) fn commit_verified_resident_set(
        &mut self,
        capacity: BootCapacityReservationReceipt,
        roots: &[Option<BootRootMaterializationReceipt>; MAX_BOOT_ROOTS],
    ) -> Result<BootResidentMaterializationReceipt, BootGenerationLedgerError> {
        if let Some(receipt) = self.ledger.resident_receipt {
            return if self.ledger.capacity == Some(capacity)
                && self.ledger.roots.as_slice() == roots.as_slice()
            {
                Ok(receipt)
            } else {
                Err(BootGenerationLedgerError::InvalidRootReceipt)
            };
        }
        let source = match self
            .source_live
            .then(|| unsafe { self.source.assume_init_ref() })
        {
            Some(source) => source,
            None => return Err(BootGenerationLedgerError::WrongSourceLease),
        };
        let receipt =
            match self
                .ledger
                .commit_verified_resident_set(self.generation, source, capacity, roots)
            {
                Ok(receipt) => receipt,
                Err(error) => return Err(error),
            };
        self.release_source();
        Ok(receipt)
    }

    pub(crate) fn rollback_published_pages<
        G: BootResidentGateway,
        O: ObjectAccess,
        const OBJECTS: usize,
        const PAGES: usize,
        const IMPORT_PAGES: usize,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
        const WAIT_THREADS: usize,
        const WAIT_SOURCES: usize,
        const WAIT_REGISTRATIONS: usize,
    >(
        &mut self,
        materializer: &mut BootRootMaterializer<OBJECTS, PAGES, IMPORT_PAGES>,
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
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
        gateway: &mut G,
        objects: &mut O,
        waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    ) -> Result<BootPublishedRollbackOutcome, BootMaterializerError> {
        materializer.rollback_published_pages(
            Some(self.ledger),
            lifecycle,
            fault,
            gateway,
            objects,
            waits,
            resident,
        )
    }

    /// Bounded variant for the production coordinator. The transaction remains live across
    /// provider failures, so its protected source borrow and the exact ledger generation cannot
    /// be detached from the resumable materializer journal.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn rollback_published_pages_step<
        G: BootResidentGateway,
        O: ObjectAccess,
        const OBJECTS: usize,
        const PAGES: usize,
        const IMPORT_PAGES: usize,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
        const WAIT_THREADS: usize,
        const WAIT_SOURCES: usize,
        const WAIT_REGISTRATIONS: usize,
    >(
        &mut self,
        materializer: &mut BootRootMaterializer<OBJECTS, PAGES, IMPORT_PAGES>,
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
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
        gateway: &mut G,
        objects: &mut O,
        waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    ) -> Result<BootPublishedRollbackOutcome, BootMaterializerError> {
        materializer.rollback_published_pages_step(
            Some(self.ledger),
            lifecycle,
            fault,
            gateway,
            objects,
            waits,
            resident,
            1,
        )
    }

    #[cfg(test)]
    pub(crate) fn root_address_space_closure_fact(
        &self,
        root_index: usize,
    ) -> Result<Option<AddressSpaceClosureFact>, BootGenerationLedgerError> {
        self.ledger.root_address_space_closure_fact(root_index)
    }

    #[cfg(test)]
    pub(crate) fn root_completion_record(
        &self,
        root_index: usize,
    ) -> Result<Option<CompletionRecord>, BootGenerationLedgerError> {
        self.ledger.root_completion_record(root_index)
    }

    #[cfg(test)]
    pub(crate) fn root_completion_acknowledged(
        &self,
        root_index: usize,
    ) -> Result<bool, BootGenerationLedgerError> {
        self.ledger.root_completion_acknowledged(root_index)
    }

    #[cfg(test)]
    pub(crate) fn record_root_views_rollback_completion(
        &mut self,
        root_index: usize,
        draft: &BootRootLaunchDraft,
        initial_layout_seal_digest: [u8; 32],
        completion: CompletionRecord,
    ) -> Result<(), BootGenerationLedgerError> {
        self.ledger.record_root_views_rollback_completion(
            root_index,
            draft,
            initial_layout_seal_digest,
            completion,
        )
    }

    #[cfg(test)]
    pub(crate) fn acknowledge_unpublished_root_completion(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
    ) -> Result<(), BootGenerationLedgerError> {
        self.ledger
            .acknowledge_unpublished_root_completion(process, exit)
    }

    #[cfg(test)]
    pub(crate) fn force_unpublished_root_attempt_facts_for_test(
        &mut self,
        root_index: usize,
        termination: TerminationFact,
        closure: AddressSpaceClosureFact,
    ) -> Result<(), BootGenerationLedgerError> {
        self.ledger
            .force_unpublished_root_attempt_facts_for_test(root_index, termination, closure)
    }

    #[cfg(test)]
    pub(crate) fn clear_unpublished_root_attempt_facts_for_test(
        &mut self,
        root_index: usize,
    ) -> Result<(), BootGenerationLedgerError> {
        self.ledger
            .clear_unpublished_root_attempt_facts_for_test(root_index)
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
            .source_live
            .then(|| unsafe { self.source.assume_init_ref() })
            .ok_or(BootGenerationLedgerError::WrongSourceLease)?;
        let receipt = self
            .ledger
            .complete_resident_materialization(self.generation, source)?;
        self.release_source();
        Ok(receipt)
    }
}

impl Drop for BootGenerationMaterialization<'_, '_> {
    fn drop(&mut self) {
        self.release_source();
    }
}

enum RootViewJournalEntry {
    Unpublished(UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>),
    RolledBack(UnpublishedFaultRollbackFact<MAX_LAYOUT_MAPPINGS>),
}

impl RootViewJournalEntry {
    fn unpublished(&self) -> Option<&UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>> {
        match self {
            Self::Unpublished(lease) => Some(lease),
            Self::RolledBack(_) => None,
        }
    }

    fn into_unpublished(self) -> Option<UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>> {
        match self {
            Self::Unpublished(lease) => Some(lease),
            Self::RolledBack(_) => None,
        }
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
    /// The sole owner of adopted BootWired initial-view rollback/publish leases. Terminal
    /// cleanup retains the authority's rollback fact in the same slot after consuming the
    /// move-only lease; neither is reconstructed from a receipt/digest.
    root_view_journal: [Option<RootViewJournalEntry>; MAX_BOOT_ROOTS],
    root_view_identities: [Option<RootViewLeaseAdoptionIdentity>; MAX_BOOT_ROOTS],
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
    unhealthy: Option<BootGenerationFirstFailure>,
    root_termination_facts: [Option<TerminationFact>; MAX_BOOT_ROOTS],
    root_address_space_closure_facts: [Option<AddressSpaceClosureFact>; MAX_BOOT_ROOTS],
    retained_unpublished_root_identities: [Option<RetainedUnpublishedRootIdentity>; MAX_BOOT_ROOTS],
    root_completion_records: [Option<CompletionRecord>; MAX_BOOT_ROOTS],
    root_completion_acknowledged: [bool; MAX_BOOT_ROOTS],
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
            root_view_journal: [const { None }; MAX_BOOT_ROOTS],
            root_view_identities: [None; MAX_BOOT_ROOTS],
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
            root_address_space_closure_facts: [None; MAX_BOOT_ROOTS],
            retained_unpublished_root_identities: [None; MAX_BOOT_ROOTS],
            root_completion_records: [None; MAX_BOOT_ROOTS],
            root_completion_acknowledged: [false; MAX_BOOT_ROOTS],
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
            core::ptr::addr_of_mut!((*this).root_view_journal)
                .write([const { None }; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).root_view_identities).write([None; MAX_BOOT_ROOTS]);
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
            core::ptr::addr_of_mut!((*this).root_address_space_closure_facts)
                .write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).retained_unpublished_root_identities)
                .write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).root_completion_records).write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).root_completion_acknowledged)
                .write([false; MAX_BOOT_ROOTS]);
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

    /// Read retained source provenance after publication, including terminal observations.
    /// A valid single-kernel receipt has no local identity; a missing receipt is an error.
    /// This does not authorize a caller or replace the live lifecycle/HandleTable gates.
    pub(crate) fn runtime_local_source_identity(
        &self,
    ) -> Result<Option<M1LocalSourceIdentity>, KernelStatus> {
        if !matches!(
            self.phase,
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ) {
            return Err(KernelStatus::WrongState);
        }
        let generation = self.generation.ok_or(KernelStatus::StalePermit)?;
        if self.policy_generation != Some(generation) {
            return Err(KernelStatus::StalePermit);
        }
        let bound = self.inventory_bound.ok_or(KernelStatus::StalePermit)?;
        self.validate_inventory_binding(bound)
            .map_err(|_| KernelStatus::StalePermit)?;
        Ok(self
            .source_lease
            .ok_or(KernelStatus::StalePermit)?
            .m1_local_source())
    }

    /// Read the ordinary resource selection from this generation's approved profile.
    pub(crate) fn runtime_ordinary_device_policy(
        &self,
    ) -> Result<Option<shared::boot_policy::MachineDevicePolicyProfile>, KernelStatus> {
        self.active_runtime_generation()?;
        Ok(self.blueprint.as_ref().ok_or(KernelStatus::WrongState)?.ordinary_device_policy)
    }

    pub(crate) fn runtime_ordinary_uart_target(&self) -> Result<Option<([u8; 32], u16)>, KernelStatus> {
        self.active_runtime_generation()?;
        Ok(self.blueprint.as_ref().ok_or(KernelStatus::WrongState)?.ordinary_uart_target)
    }

    pub(crate) fn runtime_ordinary_identity_target(&self) -> Result<Option<([u8; 32], u16)>, KernelStatus> {
        self.active_runtime_generation()?;
        Ok(self.blueprint.as_ref().ok_or(KernelStatus::WrongState)?.ordinary_identity_target)
    }

    pub(crate) fn runtime_ordinary_environment_target(&self)->Result<Option<([u8;32],u16)>,KernelStatus> {
        self.active_runtime_generation()?;
        Ok(self.blueprint.as_ref().ok_or(KernelStatus::WrongState)?.ordinary_environment_target)
    }

    pub(crate) fn runtime_ordinary_peer_export(
        &self,
    ) -> Result<shared::boot_policy::MachineOrdinaryPeerExportProfile, KernelStatus> {
        self.active_runtime_generation()?;
        self.blueprint.as_ref().ok_or(KernelStatus::WrongState)?.ordinary_peer_export
            .filter(|profile| profile.is_well_formed())
            .ok_or(KernelStatus::OperationDenied)
    }

    pub(crate) fn runtime_ordinary_bulk_window_policy(
        &self, source: [u8; 32], instance: u16,
        profile_key: shared::kernel_abi::BulkBufferProfileKey,
    ) -> Result<shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile, KernelStatus> {
        self.active_runtime_generation()?;
        self.blueprint.as_ref().ok_or(KernelStatus::WrongState)?.ordinary_bulk_windows
            .iter().copied().flatten()
            .find(|profile| profile.key() == (source, instance, profile_key.raw()))
            .ok_or(KernelStatus::OperationDenied)
    }

    pub(crate) fn runtime_ordinary_memory_policy(
        &self, source: [u8; 32], instance: u16,
    ) -> Result<shared::boot_policy::MachineOrdinaryMemoryPolicyProfile, KernelStatus> {
        self.active_runtime_generation()?;
        self.blueprint.as_ref().ok_or(KernelStatus::WrongState)?.ordinary_memory_profiles
            .iter().copied().flatten().find(|profile| profile.key() == (source, instance))
            .ok_or(KernelStatus::OperationDenied)
    }

    /// Resolve a local index only through the same retained source and approved role roster.
    /// Callers must additionally join this role to the current StartFact/root receipt.
    pub(crate) fn runtime_root_role(&self, root_index: u32) -> Result<RootRoleId, KernelStatus> {
        let local = self.runtime_local_source_identity()?;
        let blueprint = self.blueprint.as_ref().ok_or(KernelStatus::StalePermit)?;
        let root = blueprint
            .root(root_index as usize)
            .ok_or(KernelStatus::OperationDenied)?;
        let roles = &shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS;
        let expected = if let Some(local) = local {
            let clients = shared::system_boot::m1_mm_client_contract(local.is_system());
            if blueprint.root_count as usize != clients.len() {
                return Err(KernelStatus::StalePermit);
            }
            clients.get(root_index as usize).map(|row| row.root_role_id)
        } else {
            #[cfg(feature = "c4-memory-import")]
            let count = roles.len();
            #[cfg(not(feature = "c4-memory-import"))]
            let count = shared::system_boot::C3_ROOT_ROLE_IDS.len();
            roles[..count].get(root_index as usize).copied()
        };
        if root.root_index != root_index || expected != Some(root.role.raw()) {
            return Err(KernelStatus::StalePermit);
        }
        Ok(root.role)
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
        let blueprint = self.blueprint.as_ref().ok_or(KernelStatus::StalePermit)?;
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
            .position(|root| root.as_ref().is_some_and(|root| root.process == process))
            .ok_or(KernelStatus::OperationDenied)?;
        let root = self.roots[root_index]
            .as_ref()
            .ok_or(KernelStatus::StalePermit)?;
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
        self.require_current_root_available(root_index)?;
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

    /// Authenticate the sole MM Ready/control owner without fabricating a target StartFact.
    /// Ordinary Building address spaces have no Process yet; their original creator owner
    /// separately authenticates target custody before the shared pager publication check.
    pub(crate) fn active_ready_mm_pager_owner(&self) -> Result<ActiveMemoryControlFact, KernelStatus> {
        let generation = self.active_runtime_generation()?;
        self.preflight_published_health()?;
        self.active_ready_mm_pager_owner_after_health_preflight(generation)
    }

    /// The same interrupt-disabled gate already checked complete published health. Rebind the
    /// actual Ready MM locally without rescanning the whole generation for each candidate.
    pub(crate) fn active_ready_mm_pager_owner_after_health_preflight(
        &self,
        generation: BootGenerationId,
    ) -> Result<ActiveMemoryControlFact, KernelStatus> {
        self.validate_published_generation_after_health_preflight(generation)?;
        if self.phase != BootGenerationPhase::Active {
            return Err(KernelStatus::WrongState);
        }
        let active = self.mm_memory_control_fact.ok_or(KernelStatus::WrongState)?;
        self.validate_active_memory_control(active)?;
        let mm_index = self.validate_started_root_runtime_facts_inner(&active.start(), generation, false)?;
        self.require_current_root_available(mm_index)?;
        let blueprint = self.blueprint.as_ref().ok_or(KernelStatus::StalePermit)?;
        if mm_index != blueprint.mm_root_index as usize
            || active.root_index() != blueprint.mm_root_index
            || self.ready_mask & (1u16 << mm_index) == 0
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(active)
    }

    /// A boot target may still be pre-Ready but must retain its actual current StartFact.
    /// The single-threaded MM cannot page itself.
    pub(crate) fn active_mm_pager_owner(
        &self, target: StartFact,
    ) -> Result<ActiveMemoryControlFact, KernelStatus> {
        let active = self.active_ready_mm_pager_owner()?;
        let target_index = self.validate_started_root_runtime_facts_inner(
            &target, active.generation(), false)?;
        self.require_current_root_available(target_index)?;
        if target_index == active.root_index() as usize
            || target.address_space == active.start().address_space
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(active)
    }

    /// Re-resolve one started-but-not-Ready BootRoot from the Active generation. This is a
    /// provenance view for pre-Ready runtime composites, not launch authority: the caller must
    /// still validate the live lifecycle, mapping, resident and resource facts owned by their
    /// respective authorities.
    pub(crate) fn active_pre_ready_root_runtime_facts(
        &self,
        start: StartFact,
    ) -> Result<(BootRootBlueprint, BootRootMaterializationReceipt), KernelStatus> {
        let generation = self.active_runtime_generation()?;
        let facts = self.started_root_runtime_facts_inner(start, generation, true)?;
        self.require_current_root_available(facts.0.root_index as usize)?;
        Ok(facts)
    }

    /// Resolve any current started root, including an already-Ready Endpoint provider. This is
    /// still provenance-only: the caller must validate the live Endpoint/lifecycle/resource
    /// authorities in the same composite before publishing an effect.
    pub(crate) fn active_started_root_runtime_facts(
        &self,
        start: StartFact,
    ) -> Result<(BootRootBlueprint, BootRootMaterializationReceipt), KernelStatus> {
        let generation = self.active_runtime_generation()?;
        let facts = self.started_root_runtime_facts_inner(start, generation, false)?;
        self.require_current_root_available(facts.0.root_index as usize)?;
        Ok(facts)
    }

    /// Runtime identity only: live IPC handles legitimately change the caller table after
    /// boot publication. Relevant grants and the original Reply/Invocation remain separate
    /// checks in the Source composite; the initial whole-table hash is a boot boundary.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn validate_source_factory_caller(
        &self,
        start: StartFact,
        generation: BootGenerationId,
    ) -> Result<(), KernelStatus> {
        let (blueprint, receipt) = self.active_started_root_runtime_facts(start)?;
        if blueprint.root_index as usize != shared::system_boot::PACKAGE_ROOT_INDEX
            || blueprint.entry_contract != shared::system_boot::PACKAGE_ENTRY_CONTRACT_ID
            || receipt.generation() != generation
            || self.health().ok_or(KernelStatus::WrongState)?.ready_mask
                & (1u16 << blueprint.root_index) == 0
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// A bulk sink must already have committed Ready in this Active generation. Publication
    /// and the live lifecycle/Endpoint remain separate checks in the enclosing composite.
    pub(crate) fn active_ready_root_runtime_facts(
        &self,
        start: StartFact,
    ) -> Result<(BootRootBlueprint, BootRootMaterializationReceipt), KernelStatus> {
        let facts = self.active_started_root_runtime_facts(start)?;
        if self.ready_mask & (1u16 << facts.0.root_index) == 0 {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(facts)
    }

    /// Preserve pre-Ready bulk initialization for ordinary roots. The exact approved Audit
    /// v2 owner collects first and acquires its later Raw sink window only after Ready.
    /// This is provenance, not permission to publish a provider or bypass custody checks.
    pub(crate) fn active_bulk_window_owner_runtime_facts(
        &self,
        start: StartFact,
    ) -> Result<(BootRootBlueprint, BootRootMaterializationReceipt), KernelStatus> {
        let facts = self.active_started_root_runtime_facts(start)?;
        let ready = self.ready_mask & (1u16 << facts.0.root_index) != 0;
        let post_ready = shared::system_boot::m1_audit_post_ready_sink_owner(
            facts.0.root_index,
            facts.0.role.raw(),
            facts.0.entry_contract,
        );
        if ready != post_ready
            || (post_ready && self.runtime_local_source_identity()?.is_none())
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(facts)
    }

    /// The ordinary input window is acquired after the exact local SYSTEM Assembler is Ready.
    /// The key comes from the original authenticated request, not a returned Buffer selector.
    /// MemoryControl still checks the sealed profile, mapping and live Endpoint independently.
    pub(crate) fn active_bulk_window_owner_runtime_facts_for_profile(
        &self,
        start: StartFact,
        profile_key: shared::kernel_abi::BulkBufferProfileKey,
    ) -> Result<(BootRootBlueprint, BootRootMaterializationReceipt), KernelStatus> {
        #[cfg(feature = "c4-memory-import")]
        {
            use shared::system_boot as boot;
            let facts = self.active_started_root_runtime_facts(start)?;
            let root = facts.0;
            let ready = self.ready_mask & (1u16 << root.root_index) != 0;
            if !ready
                && profile_key == boot::ASSEMBLER_ORDINARY_PROFILE_KEY
                && (root.entry_contract == boot::ASSEMBLER_ENTRY_CONTRACT_ID
                    || root.role.raw()
                        == boot::QEMU_VIRT_M1_ROOT_ROLE_IDS[boot::ASSEMBLER_ROOT_INDEX])
            {
                return Err(KernelStatus::OperationDenied);
            }
            if ready
                && root.root_index == if self.runtime_local_source_identity()?.is_some_and(|source|source.is_system()) {
                    shared::boot_policy::M1_SYSTEM_ROOT_COUNT-1 } else { shared::boot_policy::M1_NORMAL_ROOT_COUNT-1 }
                && root.role.raw() == boot::QEMU_VIRT_M1_ROOT_ROLE_IDS[boot::ASSEMBLER_ROOT_INDEX]
                && root.entry_contract == boot::ASSEMBLER_ENTRY_CONTRACT_ID
                && root.bulk_buffer_window_count() == 3
                && !digest_is_zero(&root.bulk_buffer_window_policy_digest())
                && profile_key == boot::ASSEMBLER_ORDINARY_PROFILE_KEY
                && self.runtime_local_source_identity()?.is_some()
            {
                return Ok(facts);
            }
        }
        #[cfg(not(feature = "c4-memory-import"))]
        let _ = profile_key;
        // Keep the original Audit post-Ready gate and the remaining pre-Ready owner rules.
        self.active_bulk_window_owner_runtime_facts(start)
    }

    /// The first M1 advertisement producers are actual Ready SYSTEM Package/RawStore roots.
    /// A paired mailbox is only instance metadata. Rejoin the retained authenticated source,
    /// exact local kernel revision, original lifecycle StartFact and current Ready bit here.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn ready_local_workspace_provider(
        &self,
        start: StartFact,
        instance: shared::local_workspace_channel::KernelInstance,
        index: usize,
    ) -> Result<BootRootMaterializationReceipt, KernelStatus> {
        let source = self
            .runtime_local_source_identity()?
            .filter(|source| source.is_system())
            .ok_or(KernelStatus::OperationDenied)?;
        let generation = self.active_runtime_generation()?;
        let blueprint = self.blueprint.as_ref().ok_or(KernelStatus::StalePermit)?;
        if source.workspace_id() != instance.workspace_id
            || blueprint.memory_policy.system_workspace_id != instance.workspace_id
            || blueprint.memory_policy.workspace_generation != instance.workspace_generation
            || generation.raw() != instance.kernel_generation
            || blueprint.kernel_revision_digest != instance.kernel_revision
        {
            return Err(KernelStatus::StalePermit);
        }
        let expected_index = match index {
            0 => shared::system_boot::PACKAGE_ROOT_INDEX as u32,
            1 => shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
            _ => return Err(KernelStatus::OperationDenied),
        };
        let (root, receipt) = self.active_started_root_runtime_facts(start)?;
        if root.root_index != expected_index
            || self.runtime_root_role(expected_index)? != root.role
            || self.ready_mask & (1u16 << expected_index) == 0
        {
            return Err(KernelStatus::WrongState);
        }
        Ok(receipt)
    }

    /// Effect-free source eligibility for an original NORMAL initial peer import. The actual
    /// lifecycle owner supplies Live identity/StartFact and its current HandleTable. A source may
    /// still be pre-Ready. This is not policy-cost, expiry-at-now, Wired or receiver admission.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn preflight_local_workspace_peer_source<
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
    >(
        &self,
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
        endpoints: &crate::endpoint::EndpointArena<ENDPOINTS, QUEUE>,
        instance: Option<shared::local_workspace_channel::KernelInstance>,
        process: ObjectRef,
        request: shared::kernel_abi::CapInvokeRequest,
    ) -> Result<Option<shared::boot_root::InitialHandleIntent>, KernelStatus> {
        let actual_start = lifecycle.start_fact(process)?;
        let capability = lifecycle.process_handle_table(process)?.resolve(
            request.target, HandleType::Endpoint, crate::endpoint::ENDPOINT_INVOKE)?;
        if !endpoints.is_boot_peer_import(capability.object)? {return Ok(None);}
        let start = match actual_start.context.subject {
            crate::lifecycle::ExecutionSubject::BootRoot { .. } => actual_start,
            crate::lifecycle::ExecutionSubject::System { .. } =>
                lifecycle.ordinary_local_workspace_peer_owner(self, actual_start, capability.object)?,
            _ => return Ok(None),
        };
        let caller = lifecycle.sealed_caller(start.process)?;
        let generation = self.active_runtime_generation()?;
        let index = self.validate_started_root_runtime_facts_inner(&start, generation, false)?;
        self.require_current_root_available(index)?;
        let blueprint = self.blueprint.as_ref().ok_or(KernelStatus::StalePermit)?;
        let root = blueprint.root(index).ok_or(KernelStatus::StalePermit)?;
        let Some(intent) = endpoints.boot_peer_source_intent(
            capability.object,
            start,
            root.root_index,
            root.initial_handle_plan_digest,
            request.control.operation(),
        )?
        else {
            return Ok(None);
        };
        let source = self
            .runtime_local_source_identity()?
            .filter(|source| !source.is_system())
            .ok_or(KernelStatus::OperationDenied)?;
        let instance = instance.ok_or(KernelStatus::StalePermit)?;
        if source.workspace_id() != instance.workspace_id
            || blueprint.memory_policy.system_workspace_id != instance.workspace_id
            || blueprint.memory_policy.workspace_generation != instance.workspace_generation
            || generation.raw() != instance.kernel_generation
            || blueprint.kernel_revision_digest != instance.kernel_revision
            || caller.process != start.process
            || caller.subject != start.context.subject
            || caller.workspace != start.context.workspace
            || caller.package_instance != start.context.package_instance
            || caller.issuer != start.issuer
            || caller.workspace.workspace.raw() != instance.workspace_id
            || caller.workspace.generation != instance.workspace_generation
            || self.runtime_root_role(root.root_index)? != root.role
        {
            return Err(KernelStatus::StalePermit);
        }
        if request.control.mode() != InvokeMode::Start {
            return Err(KernelStatus::UnsupportedOperation);
        }
        let bounds = capability.grant.bounds;
        if capability.is_borrowed()
            || !bounds
                .rights
                .is_subset_of(security::Rights::from_bits(intent.rights))
            || bounds.operation_budget_ceiling > intent.operation_budget
            || bounds.delegation_depth > intent.delegation_depth
        {
            return Err(KernelStatus::OperationDenied);
        }
        capability
            .grant
            .permits(
                crate::endpoint::ENDPOINT_INVOKE,
                Deadline::new(request.deadline.ticks, request.deadline.clock_epoch),
                1,
                endpoints.current_revocation(capability.object)?,
            )
            .map_err(crate::capability::map_grant_use_error)?;
        Ok(Some(intent))
    }

    /// D130-G bootstrap deposit, authenticated by the original generation/root journal.
    /// Ready proves service admission, not random quality: the sealed Entropy implementation
    /// generates this purpose-specific output only from its approved CryptoReady DRBG.
    /// The caller holds the current-execution mutation gate and supplies a synchronous uaccess
    /// copy from that same StartFact's private SystemSecret mapping. No key bytes are returned.
    pub(crate) fn install_boot_fault_reply_key<
        const THREADS: usize,
        const ADDRESS_SPACES: usize,
        const VIEWS: usize,
    >(
        &self,
        start: StartFact,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, VIEWS>,
        read: impl FnOnce(
            &mut [u8; shared::kernel_abi::BOOT_FAULT_REPLY_KEY_BYTES],
        ) -> Result<(), KernelStatus>,
    ) -> Result<(), KernelStatus> {
        use shared::system_boot::{C3_ENTROPY_ROOT_INDEX, C3_ROOT_ROLE_IDS};
        let generation = self.active_runtime_generation()?;
        let index = self.validate_started_root_runtime_facts_inner(&start, generation, false)?;
        self.require_current_root_available(index)?;
        if index != C3_ENTROPY_ROOT_INDEX as usize
            || start.context.subject
                != (ExecutionSubject::BootRoot {
                    generation,
                    role: RootRoleId::new(C3_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize])
                        .ok_or(KernelStatus::OperationDenied)?,
                })
            || self.ready_mask & (1u16 << index) == 0
        {
            return Err(KernelStatus::OperationDenied);
        }
        fault.preflight_boot_key_install()?;
        let mut bytes = [0u8; shared::kernel_abi::BOOT_FAULT_REPLY_KEY_BYTES];
        let result = read(&mut bytes).and_then(|()| {
            fault.arm(
                crate::fault::FaultCapabilityKey::from_boot_entropy(bytes)
                    .ok_or(KernelStatus::InvalidDescriptor)?,
            )
        });
        // Also erase partially copied input on uaccess failure, before reporting the status.
        for byte in &mut bytes {
            unsafe { core::ptr::write_volatile(byte, 0) };
        }
        result
    }

    /// Effect-free full published-health admission for one interrupt-disabled idle activation.
    /// The returned generation is an observed scalar, not an authority and not a value that may
    /// be cached across WFI.  Active and Unhealthy both retain the complete topology check because
    /// a terminal-only ordinary root may be the next canonical waiter selected for D90 progress.
    pub(crate) fn preflight_published_health(&self) -> Result<BootGenerationId, KernelStatus> {
        if !matches!(
            self.phase,
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ) {
            return Err(KernelStatus::WrongState);
        }
        let generation = self.generation.ok_or(KernelStatus::WrongState)?;
        if self.policy_generation != Some(generation) {
            return Err(KernelStatus::StalePermit);
        }
        self.validate_published_health_consistency()
            .map_err(|_| KernelStatus::StalePermit)?;
        Ok(generation)
    }

    /// Effect-free admission for formal user execution and recovery.  Published health is
    /// validated first, then the canonical blueprint's PM root is the sole generation barrier:
    /// an Unhealthy generation remains admissible while PM is alive, but an exact committed PM
    /// D90 fact permanently closes user execution for the generation.
    pub(crate) fn preflight_user_execution_admission(
        &self,
    ) -> Result<BootGenerationId, KernelStatus> {
        let generation = self.preflight_published_health()?;
        self.user_execution_admission_after_health_preflight(generation)?;
        Ok(generation)
    }

    /// Local rebind of an observation from this same mutation gate, never across WFI. This is
    /// shared by BootRoot and ordinary System candidates; availability is a separate policy.
    pub(crate) fn user_execution_admission_after_health_preflight(
        &self,
        generation: BootGenerationId,
    ) -> Result<(), KernelStatus> {
        self.validate_published_generation_after_health_preflight(generation)?;
        let blueprint = self.blueprint.as_ref().ok_or(KernelStatus::StalePermit)?;
        if self.root_termination_facts[blueprint.pm_root_index as usize].is_some() {
            return Err(KernelStatus::ProcessExiting);
        }
        Ok(())
    }

    fn validate_published_generation_after_health_preflight(
        &self,
        generation: BootGenerationId,
    ) -> Result<(), KernelStatus> {
        if !matches!(self.phase, BootGenerationPhase::Active | BootGenerationPhase::Unhealthy) {
            return Err(KernelStatus::WrongState);
        }
        if self.generation != Some(generation) || self.policy_generation != Some(generation) {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// Rebind the live canonical PM after another root made the published generation Unhealthy.
    /// The existing health and terminal-root projections remain the sole owners of topology and
    /// StartFact validation; this observer only narrows their result to the PM runtime route.
    pub(crate) fn unhealthy_pm_runtime_receipt(
        &self,
        start: StartFact,
    ) -> Result<BootRootMaterializationReceipt, KernelStatus> {
        if self.phase != BootGenerationPhase::Unhealthy || self.pending_source_release().is_some() {
            return Err(KernelStatus::WrongState);
        }
        self.preflight_user_execution_admission()?;
        let (_, receipt) = self.terminal_started_root_runtime_facts(start)?;
        let (is_pm, is_mm) = self.root_is_pm_or_mm(receipt.process())?;
        if !is_pm || is_mm {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(receipt)
    }

    /// Select the canonical still-live PM for an inactive Unhealthy generation's barrier.
    /// This is an identity observation; the caller must bind its actual lifecycle StartFact
    /// and run the complete original PM D90 composite before it acquires any effect.
    pub(crate) fn unhealthy_unterminated_pm(
        &self,
    ) -> Result<Option<BootRootMaterializationReceipt>, KernelStatus> {
        self.preflight_published_health()?;
        if self.phase != BootGenerationPhase::Unhealthy || self.pending_source_release().is_some() {
            return Err(KernelStatus::WrongState);
        }
        let blueprint = self.blueprint.as_ref().ok_or(KernelStatus::StalePermit)?;
        let pm_index = blueprint.pm_root_index as usize;
        if self.root_termination_facts[pm_index].is_some() {
            return Ok(None);
        }
        if self.started_mask & (1u16 << pm_index) == 0 {
            return Err(KernelStatus::StalePermit);
        }
        self.root_materialization_receipt(pm_index)
            .map(Some)
            .map_err(|_| KernelStatus::StalePermit)
    }

    /// Original canonical PM D90 barrier for inactive kernel teardown. This is positive
    /// termination provenance, not an unavailable dependency bit or failed user admission.
    pub(crate) fn pm_terminated_generation(
        &self,
    ) -> Result<BootGenerationId, KernelStatus> {
        let generation = self.preflight_published_health()?;
        if self.phase != BootGenerationPhase::Unhealthy || self.pending_source_release().is_some() {
            return Err(KernelStatus::WrongState);
        }
        let blueprint = self.blueprint.as_ref().ok_or(KernelStatus::StalePermit)?;
        let pm_index = blueprint.pm_root_index as usize;
        let pm_termination = self.root_termination_facts[pm_index]
            .filter(|fact| fact.cause != TerminationCause::StartFailed)
            .ok_or(KernelStatus::WrongState)?;
        let pm = self.roots[pm_index].ok_or(KernelStatus::StalePermit)?;
        if pm_termination.process != pm.process()
            || pm_termination.lifecycle_epoch != pm.prepared_lifecycle_epoch()
            || pm_termination.address_space != Some(pm.address_space())
            || pm_termination.context != Some(pm.expected_context())
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(generation)
    }

    /// Select the next canonical live root after exact PM D90 closed user execution. Ordinary
    /// roots retain blueprint order and SYSTEM MM is considered only after every ordinary root.
    /// This is a read-only identity plan: the caller must still run the role-specific lifecycle
    /// and resource D90 preflights before committing that root.
    pub(crate) fn next_pm_terminated_root_d90(
        &self,
    ) -> Result<Option<BootRootStartPlan>, KernelStatus> {
        let generation = self.pm_terminated_generation()?;
        let blueprint = self.blueprint.as_ref().ok_or(KernelStatus::StalePermit)?;
        let pm_index = blueprint.pm_root_index as usize;
        let mm_index = blueprint.mm_root_index as usize;
        for root_index in 0..blueprint.root_count as usize {
            if root_index == pm_index || root_index == mm_index {
                continue;
            }
            if self.started_mask & (1u16 << root_index) != 0
                && self.root_termination_facts[root_index].is_none()
            {
                return self
                    .preflight_root(generation, root_index as u32)
                    .map(Some)
                    .map_err(|_| KernelStatus::StalePermit);
            }
        }
        if self.started_mask & (1u16 << mm_index) != 0
            && self.root_termination_facts[mm_index].is_none()
        {
            return self
                .preflight_root(generation, blueprint.mm_root_index)
                .map(Some)
                .map_err(|_| KernelStatus::StalePermit);
        }
        Ok(None)
    }

    /// Select a live dependency of a failed seed from the approved DAG. Foundation roots
    /// remain outside this local path. The caller still owns the original Lifecycle/Endpoint
    /// D90 composite; this observation grants no freeze or resource release authority.
    pub(crate) fn next_unavailable_seed_root_d90(
        &self,
    ) -> Result<Option<BootRootStartPlan>, KernelStatus> {
        let generation = self.preflight_published_health()?;
        if self.phase != BootGenerationPhase::Active || self.pending_source_release().is_some() {
            return Err(KernelStatus::WrongState);
        }
        let blueprint = self.blueprint.as_ref().ok_or(KernelStatus::StalePermit)?;
        let unavailable = self.unavailable_roots_after_failure(None);
        if unavailable
            & (blueprint.foundation_root_mask
                | (1u16 << blueprint.pm_root_index)
                | (1u16 << blueprint.mm_root_index))
            != 0
        {
            return Err(KernelStatus::StalePermit);
        }
        for index in 0..blueprint.root_count as usize {
            if unavailable & self.started_mask & (1u16 << index) != 0
                && self.root_termination_facts[index].is_none()
            {
                return self
                    .preflight_root(generation, index as u32)
                    .map(Some)
                    .map_err(|_| KernelStatus::StalePermit);
            }
        }
        Ok(None)
    }

    /// Local resource selection follows the same seed D90 barrier. Only original terminal
    /// owners are selected: a blocked Prepared dependent must first be abandoned by PM's
    /// typed Close. Completed roots are excluded before any later Lifecycle lookup.
    pub(crate) fn pending_seed_root_reclaim_mask(&self) -> Result<u16, KernelStatus> {
        if self.next_unavailable_seed_root_d90()?.is_some() {
            return Err(KernelStatus::WrongState);
        }
        let completed = self.completed_root_mask()?;
        let generation = self.generation.ok_or(KernelStatus::WrongState)?;
        let blueprint = self.blueprint.as_ref().ok_or(KernelStatus::StalePermit)?;
        let mut selected = 0;
        for index in 0..blueprint.root_count as usize {
            if completed & (1u16 << index) != 0 || self.root_termination_facts[index].is_none() {
                continue;
            }
            if blueprint.root_is_foundation(index as u32)
                || index == blueprint.pm_root_index as usize
                || index == blueprint.mm_root_index as usize
            {
                return Err(KernelStatus::StalePermit);
            }
            if self.started_mask & (1u16 << index) == 0 {
                if !matches!(
                    self.root_view_journal[index],
                    Some(RootViewJournalEntry::RolledBack(_))
                ) {
                    return Err(KernelStatus::WrongState);
                }
                let root = self
                    .preflight_root(generation, index as u32)
                    .map_err(|_| KernelStatus::StalePermit)?;
                self.retained_terminal_root_fault_rollback(root)
                    .map_err(|_| KernelStatus::StalePermit)?;
            }
            selected |= 1u16 << index;
        }
        Ok(selected)
    }

    /// Select original terminal owners for an idle resource step. Unhealthy cleanup keeps
    /// its whole-generation PM barrier and canonical order; Active cleanup admits only seeds
    /// whose dependency D90 wave has completed. No progress or availability state is stored.
    pub(crate) fn reclaimable_root_terminations(
        &self,
        include_unpublished: bool,
    ) -> Result<impl Iterator<Item = TerminationFact> + '_, KernelStatus> {
        let (seed_mask, published, unpublished) = match self.phase {
            BootGenerationPhase::Active => (self.pending_seed_root_reclaim_mask()?, None, None),
            BootGenerationPhase::Unhealthy => (
                0,
                Some(self.terminated_generation_roots()?),
                if include_unpublished {
                    Some(self.rolled_back_generation_roots()?)
                } else {
                    None
                },
            ),
            _ => return Err(KernelStatus::WrongState),
        };
        let seeds =
            self.root_termination_facts
                .iter()
                .enumerate()
                .filter_map(move |(index, fact)| {
                    (seed_mask & (1u16 << index) != 0
                        && (include_unpublished || self.started_mask & (1u16 << index) != 0))
                        .then(|| {
                            fact.expect("validated selected seed retains its original termination")
                        })
                });
        Ok(seeds
            .chain(published.into_iter().flatten())
            .chain(unpublished.into_iter().flatten()))
    }

    /// Scheduler admission uses current availability separately from terminal provenance.
    /// A prepared root D90 can preview the dependency closure before its first effect. The
    /// original Unhealthy terminal-only routes retain their existing PM execution barrier.
    pub(crate) fn preflight_started_root_execution_availability(
        &self,
        start: &StartFact,
        prospective_loss: Option<&BootRootStartPlan>,
    ) -> Result<bool, KernelStatus> {
        let generation = self.preflight_user_execution_admission()?;
        self.started_root_execution_available_after_health_preflight(
            generation,
            start,
            prospective_loss,
        )
    }

    /// The idle mutation gate already validated complete health for this observed generation.
    /// Rebind only the candidate and the optional exact prospective D90 root before restore.
    pub(crate) fn started_root_execution_available_after_health_preflight(
        &self,
        generation: BootGenerationId,
        start: &StartFact,
        prospective_loss: Option<&BootRootStartPlan>,
    ) -> Result<bool, KernelStatus> {
        self.user_execution_admission_after_health_preflight(generation)?;
        let index = self.validate_started_root_runtime_facts_inner(start, generation, false)?;
        let failed_index = self.prospective_root_loss_after_health_preflight(generation, prospective_loss)?;
        Ok(self.phase != BootGenerationPhase::Active
            || self.unavailable_roots_after_failure(failed_index) & (1u16 << index) == 0)
    }

    /// A dynamic child has no DAG row. While Active it needs the original MM service chain;
    /// current or prospective Unhealthy permits terminal-only recovery while PM is still alive. A prospective PM
    /// termination closes all user recovery, unlike an unavailable PM dependency bit.
    pub(crate) fn ordinary_system_execution_available_after_health_preflight(
        &self,
        generation: BootGenerationId,
        prospective_loss: Option<&BootRootStartPlan>,
    ) -> Result<bool, KernelStatus> {
        self.user_execution_admission_after_health_preflight(generation)?;
        let failed_index = self.prospective_root_loss_after_health_preflight(generation, prospective_loss)?;
        let blueprint = self.blueprint.as_ref().ok_or(KernelStatus::StalePermit)?;
        if failed_index == Some(blueprint.pm_root_index) {
            return Ok(false);
        }
        Ok(self.phase != BootGenerationPhase::Active
            || failed_index.is_some_and(|index| blueprint.root_is_foundation(index))
            || self.unavailable_roots_after_failure(failed_index) & (1u16 << blueprint.mm_root_index) == 0)
    }

    /// The optional loss must be the original current plan for a real started BootRoot.
    /// This observes no ordinary child and grants no root membership or role.
    fn prospective_root_loss_after_health_preflight(
        &self,
        generation: BootGenerationId,
        prospective_loss: Option<&BootRootStartPlan>,
    ) -> Result<Option<u32>, KernelStatus> {
        if let Some(root) = prospective_loss {
            if root.generation() != generation
                || self
                    .preflight_root(generation, root.root_index())
                    .ok()
                    .as_ref()
                    != Some(root)
                || self.started_mask & (1u16 << root.root_index()) == 0
                || self.root_termination_facts[root.root_index() as usize].is_some()
            {
                return Err(KernelStatus::StalePermit);
            }
            Ok(Some(root.root_index()))
        } else {
            Ok(None)
        }
    }

    /// The IPC wave starts only after every started root has a retained D90 fact. Return
    /// canonical ordinary roots, then MM, then PM; lifecycle must independently rebind every
    /// fact before any reclaim mutation. No progress state is retained in this iterator.
    pub(crate) fn terminated_generation_roots(
        &self,
    ) -> Result<impl Iterator<Item = TerminationFact> + '_, KernelStatus> {
        if self.next_pm_terminated_root_d90()?.is_some() {
            return Err(KernelStatus::WrongState);
        }
        let completed_mask = self.completed_root_mask()?;
        let blueprint = self.blueprint.as_ref().ok_or(KernelStatus::StalePermit)?;
        let pm = blueprint.pm_root_index as usize;
        let mm = blueprint.mm_root_index as usize;
        let ordinary = self.root_termination_facts[..blueprint.root_count as usize]
            .iter()
            .enumerate()
            .filter(move |(index, _)| {
                *index != pm
                    && *index != mm
                    && self.started_mask & (1u16 << *index) != 0
                    && completed_mask & (1u16 << *index) == 0
            })
            .map(|(_, fact)| fact.expect("all started roots passed the D90 barrier"));
        Ok(
            ordinary.chain([mm, pm].into_iter().filter_map(move |index| {
                (self.started_mask & (1u16 << index) != 0 && completed_mask & (1u16 << index) == 0)
                    .then(|| {
                        self.root_termination_facts[index].expect("D90 barrier retains root fact")
                    })
            })),
        )
    }

    /// Ledger-owned unpublished rollbacks after the same whole-generation D90 barrier. The
    /// original complete fault fact must still match every selected root; materializer-owned
    /// rollback journals remain outside this set. Lifecycle rebinds each detached scrub journal.
    pub(crate) fn rolled_back_generation_roots(
        &self,
    ) -> Result<impl Iterator<Item = TerminationFact> + '_, KernelStatus> {
        if self.next_pm_terminated_root_d90()?.is_some() {
            return Err(KernelStatus::WrongState);
        }
        let completed_mask = self.completed_root_mask()?;
        let generation = self.generation.ok_or(KernelStatus::WrongState)?;
        for (index, journal) in self.root_view_journal.iter().enumerate() {
            if completed_mask & (1u16 << index) != 0 {
                continue;
            }
            if matches!(journal, Some(RootViewJournalEntry::RolledBack(_))) {
                let root = self
                    .preflight_root(generation, index as u32)
                    .map_err(|_| KernelStatus::StalePermit)?;
                self.retained_terminal_root_fault_rollback(root)
                    .map_err(|_| KernelStatus::StalePermit)?;
            }
        }
        Ok(self
            .root_view_journal
            .iter()
            .enumerate()
            .filter_map(move |(index, journal)| {
                (completed_mask & (1u16 << index) == 0
                    && matches!(journal, Some(RootViewJournalEntry::RolledBack(_))))
                .then(|| {
                    self.root_termination_facts[index]
                        .expect("validated ledger rollback retains exact StartFailed fact")
                })
            }))
    }

    /// Local started-root rebind after `preflight_published_health` completed in the same
    /// interrupt-disabled, single-owner idle activation.  It deliberately does not repeat the
    /// global topology scan: generation, policy and phase are rechecked before the existing exact
    /// root/start/termination identity helper is used.
    pub(crate) fn started_root_runtime_facts_after_health_preflight(
        &self,
        observed_generation: BootGenerationId,
        start: StartFact,
    ) -> Result<(BootRootBlueprint, BootRootMaterializationReceipt), KernelStatus> {
        if !matches!(
            self.phase,
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ) {
            return Err(KernelStatus::WrongState);
        }
        if self.generation != Some(observed_generation)
            || self.policy_generation != Some(observed_generation)
        {
            return Err(KernelStatus::StalePermit);
        }
        self.started_root_runtime_facts_inner(start, observed_generation, false)
    }

    /// Resolve an exact started BootRoot for a terminal-only route. Unlike the ordinary runtime
    /// views this admits an already-Unhealthy generation, while retaining the same full identity
    /// and absent-termination checks in the shared helper below.
    pub(crate) fn terminal_started_root_runtime_facts(
        &self,
        start: StartFact,
    ) -> Result<(BootRootBlueprint, BootRootMaterializationReceipt), KernelStatus> {
        if !matches!(
            self.phase,
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ) {
            return Err(KernelStatus::WrongState);
        }
        let generation = self.generation.ok_or(KernelStatus::WrongState)?;
        if self.policy_generation != Some(generation) {
            return Err(KernelStatus::StalePermit);
        }
        // Terminal provenance may admit an already-Unhealthy generation, but it must never
        // trust the phase/first-cause summary without rechecking the complete published topology.
        // Keep the ledger error private to this helper's implementation and fail closed at the
        // kernel-status boundary if any published root/source/termination projection is torn.
        self.validate_published_health_consistency()
            .map_err(|_| KernelStatus::StalePermit)?;
        let _ = self.blueprint.ok_or(KernelStatus::StalePermit)?;
        self.started_root_runtime_facts_inner(start, generation, false)
    }

    pub(crate) fn validate_terminal_started_root_runtime_facts(
        &self,
        start: &StartFact,
    ) -> Result<(), KernelStatus> {
        if !matches!(
            self.phase,
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ) {
            return Err(KernelStatus::WrongState);
        }
        let generation = self.generation.ok_or(KernelStatus::WrongState)?;
        if self.policy_generation != Some(generation) {
            return Err(KernelStatus::StalePermit);
        }
        self.validate_published_health_consistency()
            .map_err(|_| KernelStatus::StalePermit)?;
        self.validate_started_root_runtime_facts_inner(start, generation, false)
            .map(|_| ())
    }

    fn started_root_runtime_facts_inner(
        &self,
        start: StartFact,
        generation: BootGenerationId,
        require_pre_ready: bool,
    ) -> Result<(BootRootBlueprint, BootRootMaterializationReceipt), KernelStatus> {
        let root_index =
            self.validate_started_root_runtime_facts_inner(&start, generation, require_pre_ready)?;
        let blueprint = self.blueprint.as_ref().ok_or(KernelStatus::StalePermit)?;
        let root_blueprint = blueprint
            .root(root_index)
            .ok_or(KernelStatus::StalePermit)?;
        let root = self.roots[root_index]
            .as_ref()
            .ok_or(KernelStatus::StalePermit)?;
        Ok((root_blueprint, *root))
    }

    fn validate_started_root_runtime_facts_inner(
        &self,
        start: &StartFact,
        generation: BootGenerationId,
        require_pre_ready: bool,
    ) -> Result<usize, KernelStatus> {
        let blueprint = self.blueprint.as_ref().ok_or(KernelStatus::StalePermit)?;
        let root_index = self
            .roots
            .iter()
            .take(blueprint.root_count as usize)
            .position(|root| {
                root.as_ref()
                    .is_some_and(|root| root.process == start.process)
            })
            .ok_or(KernelStatus::OperationDenied)?;
        let root = self.roots[root_index]
            .as_ref()
            .ok_or(KernelStatus::StalePermit)?;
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
            || root.launch_operation() != start.launch
            || root.final_layout_digest() != start.initial_layout_seal_digest
            || root.prepared_lifecycle_epoch() != start.lifecycle_epoch
            || root.address_space() != start.address_space
            || root.expected_context() != start.context
            || start.abi_revision != KERNEL_ABI_REVISION
            || start.start_commit_sequence == 0
            || self.start_sequences[root_index] != start.start_commit_sequence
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
        Ok(root_index)
    }

    /// # Safety
    /// Only `out.source` is initialized, by the complete semantic/source producer. No reference
    /// to the enclosing transaction may exist. Error preserves that source and mutates nothing.
    pub(crate) unsafe fn begin_in_place<'source, 'ledger>(
        &'ledger mut self,
        out: &mut MaybeUninit<BootGenerationMaterialization<'source, 'ledger>>,
    ) -> Result<(), BootGenerationLedgerError> {
        let ptr = out.as_mut_ptr();
        let source = unsafe { (*core::ptr::addr_of!((*ptr).source)).assume_init_ref() };
        if self.phase != BootGenerationPhase::Empty || self.policy_generation.is_some() {
            return Err(BootGenerationLedgerError::Busy);
        }
        let raw = match self.next_generation {
            Some(raw) => raw,
            None => return Err(BootGenerationLedgerError::GenerationIdExhausted),
        };
        let generation = match BootGenerationId::new(raw) {
            Some(generation) => generation,
            None => return Err(BootGenerationLedgerError::GenerationIdExhausted),
        };
        let source_lease = source.source_lease();
        if source_lease.source_lease_epoch() <= self.last_source_lease_epoch {
            return Err(BootGenerationLedgerError::StaleSourceLease);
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
        unsafe {
            core::ptr::addr_of_mut!((*ptr).ledger).write(self);
            core::ptr::addr_of_mut!((*ptr).generation).write(generation);
            core::ptr::addr_of_mut!((*ptr).source_live).write(true);
        }
        Ok(())
    }

    #[cfg(test)]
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
        let mut out = MaybeUninit::uninit();
        unsafe { BootGenerationMaterialization::source_slot(&mut out) }.write(source);
        match unsafe { self.begin_in_place(&mut out) } {
            Ok(()) => Ok(unsafe { out.assume_init() }),
            Err(error) => Err((error, unsafe {
                BootGenerationMaterialization::source_slot(&mut out).assume_init_read()
            })),
        }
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
        self.validate_inventory_binding(receipt)?;
        self.inventory_bound = Some(receipt);
        self.phase = BootGenerationPhase::InventoryBound;
        self.bump_transition();
        Ok(())
    }

    fn validate_inventory_binding(
        &self,
        receipt: BootInventoryBoundReceipt,
    ) -> Result<(), BootGenerationLedgerError> {
        let generation = self
            .generation
            .ok_or(BootGenerationLedgerError::InvalidInventoryBinding)?;
        let blueprint = self
            .blueprint
            .as_ref()
            .ok_or(BootGenerationLedgerError::InvalidInventoryBinding)?;
        let source = self
            .source_lease
            .ok_or(BootGenerationLedgerError::InvalidInventoryBinding)?;
        let facts = receipt.facts();
        if facts.boot_generation() != generation.raw()
            || facts.m1_local_source() != source.m1_local_source()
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
    ) -> Result<&BootGenerationBlueprint, BootGenerationLedgerError> {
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
        let root_count = blueprint.root_count;
        let index = receipt.root_index as usize;
        if self.roots[index].is_some() {
            return Err(BootGenerationLedgerError::DuplicateRootReceipt);
        }
        if self.roots.iter().flatten().any(|existing| {
            existing.process == receipt.process
                || existing.thread == receipt.thread
                || existing.address_space == receipt.address_space
                || existing.overlaps_launch_authority(receipt)
                || existing.start_permit == receipt.start_permit
        }) {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        self.roots[index] = Some(receipt);
        if self.materialized_mask() == all_roots_mask(root_count) {
            self.phase = BootGenerationPhase::RootReceiptsComplete;
        }
        self.bump_transition();
        Ok(())
    }

    fn preflight_root_view_lease_adoption(
        &self,
        generation: BootGenerationId,
        identities: [Option<RootViewLeaseAdoptionIdentity>; MAX_BOOT_ROOTS],
    ) -> Result<PreparedRootViewLeaseAdoption, BootGenerationLedgerError> {
        if self.phase != BootGenerationPhase::InventoryBound
            || self.generation != Some(generation)
            || self.source_lease.is_none()
            || self.blueprint.is_none()
            || self.root_view_journal.iter().any(Option::is_some)
        {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        let root_count = blueprint.root_count as usize;
        if root_count == 0 || root_count > MAX_BOOT_ROOTS {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        for (index, identity) in identities.iter().enumerate() {
            let Some(identity) = identity else {
                if index < root_count {
                    return Err(BootGenerationLedgerError::InvalidRootReceipt);
                }
                continue;
            };
            if index >= root_count
                || identity.address_space.generation == 0
                || identity.digest == [0; 32]
                || identity.count == 0
                || identity.count as usize > MAX_LAYOUT_MAPPINGS
                || identity.pager_mode
                    != (InitialPagerMode::BootWired {
                        generation,
                        role: blueprint
                            .root(index)
                            .ok_or(BootGenerationLedgerError::InvalidRootReceipt)?
                            .role,
                    })
                || identities[..index]
                    .iter()
                    .flatten()
                    .any(|previous| previous.address_space == identity.address_space)
            {
                return Err(BootGenerationLedgerError::InvalidRootReceipt);
            }
        }
        Ok(PreparedRootViewLeaseAdoption {
            generation,
            root_count,
            transition_sequence: self.transition_sequence,
            identities,
        })
    }

    /// Infallibly commit the already-preflighted materializer -> ledger lease adoption. Every
    /// identity is rechecked before the first ledger mutation; a mismatch is kernel fail-stop.
    fn commit_root_view_lease_adoption(
        &mut self,
        prepared: PreparedRootViewLeaseAdoption,
        mut leases: [Option<UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>>; MAX_BOOT_ROOTS],
    ) {
        assert_eq!(self.phase, BootGenerationPhase::InventoryBound);
        assert_eq!(self.generation, Some(prepared.generation));
        assert_eq!(self.transition_sequence, prepared.transition_sequence);
        assert!(self.root_view_journal.iter().all(Option::is_none));
        assert!(leases[prepared.root_count..].iter().all(Option::is_none));
        for (index, identity) in prepared.identities.iter().enumerate() {
            let Some(identity) = identity else {
                assert!(index >= prepared.root_count);
                continue;
            };
            let lease = leases[index]
                .as_ref()
                .expect("root-view adoption must provide every exact lease");
            assert_eq!(lease.address_space(), identity.address_space);
            assert_eq!(lease.pager_mode(), identity.pager_mode);
            assert_eq!(lease.digest(), identity.digest);
            assert_eq!(lease.count(), identity.count);
        }
        for (index, lease) in leases.iter_mut().enumerate().take(prepared.root_count) {
            self.root_view_identities[index] = Some(
                prepared.identities[index]
                    .expect("root-view adoption preflight fixed every canonical identity"),
            );
            self.root_view_journal[index] = Some(RootViewJournalEntry::Unpublished(
                lease
                    .take()
                    .expect("root-view adoption preflight fixed every lease"),
            ));
        }
        self.phase = BootGenerationPhase::RootViewsUnpublished;
        self.bump_transition();
    }

    pub(crate) fn preflight_materializer_root_view_lease(
        &self,
        root_index: usize,
        generation: BootGenerationId,
        role: RootRoleId,
        address_space: AddressSpaceId,
    ) -> Result<&UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>, BootGenerationLedgerError> {
        if self.phase != BootGenerationPhase::RootViewsUnpublished
            || self.generation != Some(generation)
            || self.capacity.is_some()
            || self.roots.iter().any(Option::is_some)
            || self.resident_receipt.is_some()
        {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        if root_index >= blueprint.root_count as usize {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        let expected_role = blueprint
            .root(root_index)
            .ok_or(BootGenerationLedgerError::InvalidRootReceipt)?
            .role;
        if expected_role != role || address_space.generation == 0 {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        let lease = self.root_view_journal[root_index]
            .as_ref()
            .and_then(RootViewJournalEntry::unpublished)
            .ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
        if lease.address_space() != address_space
            || lease.pager_mode() != (InitialPagerMode::BootWired { generation, role })
            || lease.count() == 0
            || lease.count() as usize > MAX_LAYOUT_MAPPINGS
            || (0..lease.count() as usize).any(|index| lease.epoch(index) == Some(0))
        {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        Ok(lease)
    }

    pub(crate) fn take_materializer_root_view_lease(
        &mut self,
        root_index: usize,
        generation: BootGenerationId,
        role: RootRoleId,
        address_space: AddressSpaceId,
    ) -> UnpublishedViewLease<MAX_LAYOUT_MAPPINGS> {
        self.preflight_materializer_root_view_lease(root_index, generation, role, address_space)
            .expect("materializer root-view lease must be preflighted before consumption");
        self.root_view_journal[root_index]
            .take()
            .and_then(RootViewJournalEntry::into_unpublished)
            .expect("preflighted materializer root-view lease must remain uniquely owned")
    }

    /// Complete the bounded rollback tail only after lifecycle capacity has been released.
    /// During the tail the ledger remains closed in `RootViewsRollbackPending`.
    pub(crate) fn mark_root_views_rollback_pending(&mut self) {
        assert_eq!(self.phase, BootGenerationPhase::RootViewsUnpublished);
        assert!(self.capacity.is_none());
        assert!(self.roots.iter().all(Option::is_none));
        assert!(self.resident_receipt.is_none());
        assert!(self.root_view_journal.iter().all(Option::is_none));
        assert_eq!(self.started_mask, 0);
        assert_eq!(self.ready_mask, 0);
        self.phase = BootGenerationPhase::RootViewsRollbackPending;
        self.bump_transition();
    }

    pub(crate) fn complete_root_views_rollback_to_inventory_bound(&mut self) {
        assert_eq!(self.phase, BootGenerationPhase::RootViewsRollbackPending);
        assert!(self.capacity.is_none());
        assert!(self.roots.iter().all(Option::is_none));
        assert!(self.resident_receipt.is_none());
        assert!(self.root_view_journal.iter().all(Option::is_none));
        let root_count = self
            .blueprint
            .expect("rollback phase has blueprint")
            .root_count as usize;
        assert!(self.root_view_identities[..root_count]
            .iter()
            .all(Option::is_some));
        assert!(self.root_view_identities[root_count..]
            .iter()
            .all(Option::is_none));
        assert_eq!(self.started_mask, 0);
        assert_eq!(self.ready_mask, 0);
        let completion_tail_closed = self.canonical_root_completion_tail_closed(root_count);
        let completion_tail_absent = self.root_termination_facts[..root_count]
            .iter()
            .all(Option::is_none)
            && self.root_address_space_closure_facts[..root_count]
                .iter()
                .all(Option::is_none)
            && (0..root_count).all(|root_index| {
                self.retained_unpublished_root_completion_is_canonical(root_index)
            });
        assert!(completion_tail_closed || completion_tail_absent);
        assert!(self.retained_unpublished_root_identities[root_count..]
            .iter()
            .all(Option::is_none));
        assert!(self.root_completion_records[root_count..]
            .iter()
            .all(Option::is_none));
        assert!(self.root_completion_acknowledged[root_count..]
            .iter()
            .all(|acknowledged| !acknowledged));
        self.clear_current_unpublished_root_attempt_state(root_count);
        self.phase = BootGenerationPhase::InventoryBound;
        self.bump_transition();
    }

    /// Whole-generation production path. Validation observes no mutable authority state and the
    /// ledger is not changed until capacity, every canonical root and the protected source are
    /// proven to be one exact set. Initial view leases are already owned by this ledger.
    fn commit_verified_resident_set(
        &mut self,
        generation: BootGenerationId,
        source: &BootGenerationMaterializationSource<'_>,
        capacity: BootCapacityReservationReceipt,
        roots: &[Option<BootRootMaterializationReceipt>; MAX_BOOT_ROOTS],
    ) -> Result<BootResidentMaterializationReceipt, BootGenerationLedgerError> {
        self.require_phase(BootGenerationPhase::RootViewsUnpublished)?;
        if generation != self.generation.expect("phase has generation")
            || source.blueprint_ref() != self.blueprint.as_ref().expect("phase has blueprint")
            || Some(source.source_lease()) != self.source_lease
        {
            return Err(BootGenerationLedgerError::WrongSourceLease);
        }
        let blueprint = self.validate_capacity_receipt(capacity)?;
        if roots
            .iter()
            .skip(blueprint.root_count as usize)
            .any(Option::is_some)
            || self.root_view_journal[..blueprint.root_count as usize]
                .iter()
                .any(Option::is_none)
            || self.root_view_journal[blueprint.root_count as usize..]
                .iter()
                .any(Option::is_some)
        {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        for (index, receipt) in roots
            .iter()
            .take(blueprint.root_count as usize)
            .copied()
            .enumerate()
        {
            let receipt = receipt.ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
            let lease = self.root_view_journal[index]
                .as_ref()
                .and_then(RootViewJournalEntry::unpublished)
                .ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
            let root = blueprint
                .root(index)
                .ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
            if receipt.root_index != index as u32
                || receipt.role != root.role
                || receipt.root_input_digest != boot_root_input_digest(root)
                || receipt.resident_pages != root.resident_pages()
                || receipt.resident_attachments != root.resident_pages()
                || roots[..index].iter().flatten().any(|existing| {
                    existing.process == receipt.process
                        || existing.thread == receipt.thread
                        || existing.address_space == receipt.address_space
                        || existing.overlaps_launch_authority(receipt)
                        || existing.start_permit == receipt.start_permit
                })
            {
                return Err(BootGenerationLedgerError::InvalidRootReceipt);
            }
            if lease.address_space() != receipt.address_space
                || lease.pager_mode()
                    != (crate::lifecycle::InitialPagerMode::BootWired {
                        generation,
                        role: receipt.role,
                    })
            {
                return Err(BootGenerationLedgerError::InvalidRootReceipt);
            }
            self.require_binding(
                receipt.generation,
                receipt.bundle_digest,
                receipt.source_lease_epoch,
            )?;
        }
        let resident = resident_set_receipt(
            generation,
            source.source_lease().source_lease_epoch(),
            blueprint,
            roots,
        );

        // These milestones are internally ordered but externally atomic under the transaction's
        // exclusive ledger borrow. No caller can observe or resume a prefix of this commit.
        self.capacity = Some(capacity);
        self.phase = BootGenerationPhase::CapacityReserved;
        self.bump_transition();
        for (stored, receipt) in self.roots.iter_mut().zip(roots.iter().copied()) {
            *stored = receipt;
        }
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
                    | BootGenerationPhase::Active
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
        let blueprint = source.blueprint_ref();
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

    /// Counter frequency from this generation's original protected InventoryBound receipt.
    pub fn boot_clock_frequency(&self) -> Result<u64, BootGenerationLedgerError> {
        let frequency = self.inventory_bound.ok_or(BootGenerationLedgerError::WrongPhase)?
            .facts().timebase_frequency();
        if frequency == 0 { return Err(BootGenerationLedgerError::InvalidInventoryBinding); }
        Ok(frequency)
    }

    /// Commit the one typed HiveBase `Bound -> Frozen` response. A bare source-release receipt is
    /// deliberately insufficient: PM and later driver activation must consume the same inventory
    /// terminal fact.
    pub(crate) fn acknowledge_inventory_frozen(
        &mut self,
        receipt: BootInventoryFrozenReceipt,
    ) -> Result<(), BootGenerationLedgerError> {
        if self.phase == BootGenerationPhase::SourceReleasePending
            && self.root_termination_facts.iter().any(Option::is_some)
        {
            return Err(BootGenerationLedgerError::WrongSourceLease);
        }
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
            || release.m1_local_source() != source.m1_local_source()
            || (release.m1_local_source().is_some()
                && release.root_set_digest() != resident.root_set_digest())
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

    /// Allocate and bind every non-PM StartPermit wait facet only after all PM start outcomes have
    /// been prepared. Sources are first created into a private local array; until the final ledger
    /// assignment no object resolver can discover them. Capacity/readiness failure destroys that
    /// local prefix and leaves the ledger and transition sequence untouched.
    pub(crate) fn arm_pm_start_wait_facets<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        admission: PreparedBootPmStartAdmission,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<PreparedBootPmStart, BootGenerationLedgerError> {
        if self.phase != BootGenerationPhase::RootsMaterialized
            || self.generation != Some(admission.generation)
            || self.transition_sequence != admission.transition_sequence
            || self.start_permit_wait_sources.iter().any(Option::is_some)
            || self.started_mask != 0
            || self.ready_mask != 0
        {
            return Err(BootGenerationLedgerError::InvalidPmHandoff);
        }
        let blueprint = self.blueprint.expect("phase has blueprint");
        let current_root = self.preflight_root(admission.generation, blueprint.pm_root_index)?;
        if current_root != admission.root_start {
            return Err(BootGenerationLedgerError::InvalidPmHandoff);
        }
        let terminal_transition = admission.arm_transition_sequence;
        let mut created = [None; MAX_BOOT_ROOTS];
        let mut failure_readiness = BootPermitReadinessPlan::empty(terminal_transition);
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
            if let Err(status) =
                waits.preflight_publish_terminal_readiness(source, START_PERMIT_READY_TERMINAL)
            {
                destroy_unpublished_sources(waits, &mut created);
                return Err(BootGenerationLedgerError::WaitAuthorityRejected(status));
            }
            failure_readiness.publishes[root_index] = Some(BootPermitReadinessPublish {
                source,
                readiness: START_PERMIT_READY_TERMINAL,
            });
        }
        self.start_permit_wait_sources = created;
        self.bump_transition();
        let mut root_start = admission.root_start;
        assert_eq!(self.transition_sequence, admission.arm_transition_sequence);
        root_start.transition_sequence = admission.root_transition_sequence;
        Ok(PreparedBootPmStart {
            handoff: admission.handoff,
            root_start,
            failure_readiness,
        })
    }

    /// Effect-free admission for the typed cleanup bridge after PM StartCommit failure. PM is
    /// already terminal in this state; every non-PM root must still retain its unpublished lease,
    /// terminal StartPermit wait source and no StartFailed fact. The source destruction itself is
    /// committed only after the materializer has preflighted typed initial-handle returns.
    pub(crate) fn preflight_pm_start_failed_normalization<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        generation: BootGenerationId,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<PreparedPmStartFailedNormalization, BootGenerationLedgerError> {
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        if self.phase != BootGenerationPhase::Unhealthy
            || self.generation != Some(generation)
            || self.started_mask != 0
            || self.ready_mask != 0
            || self.unhealthy
                != Some(BootGenerationFirstFailure::Root {
                    root_index: blueprint.pm_root_index,
                    reason: BootGenerationUnhealthyReason::RootStartFailed,
                })
        {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        self.transition_sequence
            .checked_add(1)
            .ok_or(BootGenerationLedgerError::GenerationIdExhausted)?;
        let root_count = blueprint.root_count as usize;
        let pm_root_index = blueprint.pm_root_index as usize;
        let pm_root = self.preflight_root(generation, blueprint.pm_root_index)?;
        let pm_termination = self.root_termination_facts[pm_root_index]
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
        if pm_termination.process != pm_root.expected_process
            || pm_termination.lifecycle_epoch != pm_root.expected_lifecycle_epoch
            || pm_termination.address_space != Some(pm_root.expected_address_space)
            || pm_termination.context != Some(pm_root.expected_context)
            || pm_termination.cause != TerminationCause::StartFailed
            || self.root_view_journal[pm_root_index].is_some()
            || self.start_permit_wait_sources[pm_root_index].is_some()
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }

        let mut roots = [None; MAX_BOOT_ROOTS];
        let mut wait_sources = [None; MAX_BOOT_ROOTS];
        for root_index in 0..MAX_BOOT_ROOTS {
            if root_index >= root_count {
                if self.roots[root_index].is_some()
                    || self.root_view_journal[root_index].is_some()
                    || self.start_permit_wait_sources[root_index].is_some()
                    || self.root_termination_facts[root_index].is_some()
                {
                    return Err(BootGenerationLedgerError::InvalidRootReceipt);
                }
                continue;
            }
            let root = self.preflight_root(generation, root_index as u32)?;
            if root_index == pm_root_index {
                roots[root_index] = Some(root);
                continue;
            }
            if self.root_view_journal[root_index].is_none()
                || self.root_termination_facts[root_index].is_some()
            {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
            let source = self.start_permit_wait_sources[root_index].ok_or(
                BootGenerationLedgerError::WaitAuthorityRejected(KernelStatus::OperationDenied),
            )?;
            waits
                .preflight_destroy_terminal_source(source, START_PERMIT_READY_TERMINAL)
                .map_err(BootGenerationLedgerError::WaitAuthorityRejected)?;
            if root.permit_wait_source != Some(source) {
                return Err(BootGenerationLedgerError::InvalidRootReceipt);
            }
            roots[root_index] = Some(root);
            wait_sources[root_index] = Some(source);
        }
        Ok(PreparedPmStartFailedNormalization {
            generation,
            transition_sequence: self.transition_sequence,
            pm_root_index: blueprint.pm_root_index,
            root_count: blueprint.root_count,
            roots,
            wait_sources,
        })
    }

    /// Commit the wait-source half of PM StartFailed normalization. Every source is terminal and
    /// registration-free by preflight, so destroy and ledger-array clear are the only infallible
    /// mutation sequence. No PM source or publication permit is touched here.
    pub(crate) fn commit_pm_start_failed_wait_source_cleanup<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        plan: PreparedPmStartFailedNormalization,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) {
        assert_eq!(self.phase, BootGenerationPhase::Unhealthy);
        assert_eq!(self.generation, Some(plan.generation));
        assert_eq!(self.transition_sequence, plan.transition_sequence);
        assert_eq!(self.started_mask, 0);
        assert_eq!(self.ready_mask, 0);
        let blueprint = self.blueprint.expect("normalization retains its blueprint");
        assert_eq!(blueprint.root_count, plan.root_count);
        assert_eq!(blueprint.pm_root_index, plan.pm_root_index);
        for root_index in 0..MAX_BOOT_ROOTS {
            match plan.wait_sources[root_index] {
                Some(source) => {
                    let wakes = waits
                        .destroy_source(source)
                        .expect("terminal boot wait source must remain live until cleanup");
                    assert!(
                        wakes.as_slice().is_empty(),
                        "boot StartPermit source cleanup cannot wake a user waiter"
                    );
                    assert_eq!(self.start_permit_wait_sources[root_index], Some(source));
                }
                None => assert!(self.start_permit_wait_sources[root_index].is_none()),
            }
        }
        self.start_permit_wait_sources = [None; MAX_BOOT_ROOTS];
        self.bump_transition();
    }

    /// Test-only fixture for exercising non-PM wait facets in isolation. Production
    /// PM startup must use [`Self::arm_pm_start_wait_facets`] after its complete admission.
    #[cfg(test)]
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
        let plan = self.preflight_terminal_unstarted_permits_state()?;
        self.preflight_terminal_readiness_plan(plan, waits)
    }

    fn preflight_terminal_readiness_plan<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        plan: BootPermitReadinessPlan,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<BootPermitReadinessPlan, BootGenerationLedgerError> {
        self.preflight_retained_terminal_permit_sources(waits)?;
        for publish in plan.publishes.into_iter().flatten() {
            waits
                .preflight_publish_readiness(publish.source)
                .map_err(BootGenerationLedgerError::WaitAuthorityRejected)?;
            waits
                .preflight_publish_terminal_readiness(publish.source, publish.readiness)
                .map_err(BootGenerationLedgerError::WaitAuthorityRejected)?;
        }
        Ok(plan)
    }

    /// Existing terminal facets are observations, never fresh publications. A closed facet
    /// must retain its exact ledger-owned source identity and a target termination fact; a
    /// merely blocked Prepared target still needs its live terminal facet until typed abandon.
    pub(crate) fn preflight_retained_terminal_permit_sources<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<(), BootGenerationLedgerError> {
        let blueprint = self.blueprint.expect("terminal facets have blueprint");
        let unavailable = self.unavailable_roots_after_failure(None);
        let completed = self
            .completed_root_mask()
            .map_err(BootGenerationLedgerError::WaitAuthorityRejected)?;
        for index in 0..blueprint.root_count as usize {
            if index == blueprint.pm_root_index as usize
                || completed & (1u16 << index) != 0
                || self.started_mask & (1u16 << index) != 0
                || unavailable & (1u16 << index) == 0
            {
                continue;
            }
            let source = self.start_permit_wait_sources[index].ok_or(
                BootGenerationLedgerError::WaitAuthorityRejected(KernelStatus::OperationDenied),
            )?;
            let observed = match waits.source_snapshot(source) {
                Ok((u64::MAX, START_PERMIT_READY_TERMINAL)) => Ok(()),
                Err(KernelStatus::StaleHandle) if self.root_termination_facts[index].is_some() => {
                    waits.preflight_observe_source_destroyed(source)
                }
                _ => Err(KernelStatus::StalePermit),
            };
            observed.map_err(BootGenerationLedgerError::WaitAuthorityRejected)?;
        }
        Ok(())
    }

    fn preflight_terminal_unstarted_permits_state(
        &self,
    ) -> Result<BootPermitReadinessPlan, BootGenerationLedgerError> {
        self.preflight_newly_unavailable_permits(all_roots_mask(
            self.blueprint
                .expect("published phase has blueprint")
                .root_count,
        ))
    }

    /// Availability is derived from retained termination facts and the approved dependency DAG.
    /// Started and Ready remain historical facts; no second lifecycle or progress state is kept.
    fn unavailable_roots_after_failure(&self, failed_root: Option<u32>) -> u16 {
        let blueprint = self.blueprint.expect("root availability has blueprint");
        let all = all_roots_mask(blueprint.root_count);
        if self.phase == BootGenerationPhase::Unhealthy {
            return all;
        }
        let mut unavailable = 0;
        for index in 0..blueprint.root_count as usize {
            if self.root_termination_facts[index].is_some() || failed_root == Some(index as u32) {
                if blueprint.root_is_foundation(index as u32) {
                    return all;
                }
                unavailable |= 1u16 << index;
            }
        }
        if unavailable == 0 {
            return 0;
        }
        loop {
            let previous = unavailable;
            for index in 0..blueprint.root_count as usize {
                if blueprint
                    .root(index)
                    .expect("approved root")
                    .dependency_mask
                    & unavailable
                    != 0
                {
                    unavailable |= 1u16 << index;
                }
            }
            if unavailable == previous {
                return unavailable;
            }
        }
    }

    fn preflight_root_failure_readiness_state(
        &self,
        root_index: u32,
    ) -> Result<BootPermitReadinessPlan, BootGenerationLedgerError> {
        self.preflight_newly_unavailable_permits(
            self.unavailable_roots_after_failure(Some(root_index)),
        )
    }

    fn require_current_root_available(&self, root_index: usize) -> Result<(), KernelStatus> {
        let blueprint = self.blueprint.as_ref().ok_or(KernelStatus::StalePermit)?;
        if root_index >= blueprint.root_count as usize {
            return Err(KernelStatus::StalePermit);
        }
        if self.unavailable_roots_after_failure(None) & (1u16 << root_index) != 0 {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(())
    }

    fn preflight_newly_unavailable_permits(
        &self,
        unavailable_after: u16,
    ) -> Result<BootPermitReadinessPlan, BootGenerationLedgerError> {
        let blueprint = self.blueprint.expect("published phase has blueprint");
        let newly_unavailable = unavailable_after & !self.unavailable_roots_after_failure(None);
        let mut plan = BootPermitReadinessPlan::empty(self.transition_sequence);
        for root_index in 0..blueprint.root_count as usize {
            if root_index == blueprint.pm_root_index as usize
                || self.started_mask & (1u16 << root_index) != 0
                || newly_unavailable & (1u16 << root_index) == 0
            {
                continue;
            }
            let source = self.start_permit_wait_sources[root_index].ok_or(
                BootGenerationLedgerError::WaitAuthorityRejected(KernelStatus::OperationDenied),
            )?;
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
        let unavailable = self.unavailable_roots_after_failure(None);
        let mut plan = BootPermitReadinessPlan::empty(self.transition_sequence);
        for root_index in 0..blueprint.root_count as usize {
            if root_index == blueprint.pm_root_index as usize
                || self.started_mask & (1u16 << root_index) != 0
                || unavailable & (1u16 << root_index) != 0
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

    /// PM-first composite 的 effect-free admission。PM table identity 来自 materializer 保存的
    /// exact BootStaged snapshot；permit mask 与逐 root StartPermit identity 则由 ledger 自己的
    /// resident receipts 重算。该阶段绝不创建 WaitSource；调用方必须在所有 lifecycle,
    /// Endpoint 与 facet failure preflight 完成后再消费 admission。
    pub(crate) fn preflight_pm_start_admission(
        &self,
        generation: BootGenerationId,
        pm_process: ObjectRef,
        pm_initial_table: HandleTableSnapshotId,
        pinned_permit_mask: u16,
    ) -> Result<PreparedBootPmStartAdmission, BootGenerationLedgerError> {
        self.require_phase(BootGenerationPhase::RootsMaterialized)?;
        if self.resident_receipt.is_none()
            || self
                .inventory_frozen
                .is_none_or(|frozen| Some(frozen.bound()) != self.inventory_bound)
            || self.start_permit_wait_sources.iter().any(Option::is_some)
            || self.started_mask != 0
            || self.ready_mask != 0
            || self.pm_handoff.is_some()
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
        let arm_transition_sequence = self
            .transition_sequence
            .checked_add(1)
            .ok_or(BootGenerationLedgerError::GenerationIdExhausted)?;
        let root_transition_sequence = arm_transition_sequence
            .checked_add(1)
            .ok_or(BootGenerationLedgerError::GenerationIdExhausted)?;
        root_start.transition_sequence = self.transition_sequence;
        Ok(PreparedBootPmStartAdmission {
            generation,
            transition_sequence: self.transition_sequence,
            arm_transition_sequence,
            root_transition_sequence,
            handoff,
            root_start,
        })
    }

    /// [`Self::preflight_pm_start_admission`] and late-arm 后的不可失败 half. The intermediate
    /// `PmHandoffSealed` mutation is not externally observable because the caller retains the same
    /// ledger mutation gate through `commit_root_started` and Process publication.
    pub(crate) fn commit_pm_started(&mut self, plan: PreparedBootPmStart, fact: StartFact) {
        assert_eq!(self.phase, BootGenerationPhase::RootsMaterialized);
        assert_eq!(
            plan.handoff.generation,
            self.generation.expect("active generation")
        );
        assert_eq!(
            plan.failure_readiness.transition_sequence,
            self.transition_sequence
        );
        assert_eq!(
            plan.root_start.transition_sequence,
            self.transition_sequence
                .checked_add(1)
                .expect("PM start admission reserved handoff transition")
        );
        assert!(self.wait_facets_are_complete());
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
        assert_eq!(
            plan.root_start.transition_sequence,
            self.transition_sequence
                .checked_add(1)
                .expect("PM start admission reserved handoff transition")
        );
        assert!(self.wait_facets_are_complete());
        self.root_termination_facts[pm_root_index as usize] = Some(termination);
        self.unhealthy = Some(BootGenerationFirstFailure::Root {
            root_index: pm_root_index,
            reason: BootGenerationUnhealthyReason::RootStartFailed,
        });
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
        if self.unavailable_roots_after_failure(None) & (1u16 << root_index) != 0
            || root.dependency_mask & self.ready_mask != root.dependency_mask
        {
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
        // A healthy Active generation cannot start a root whose permit was already terminalized.
        // The second check fixes the exact terminal value consumed by the infallible commit half.
        waits
            .preflight_publish_readiness(source)
            .map_err(BootGenerationLedgerError::WaitAuthorityRejected)?;
        waits
            .preflight_publish_terminal_readiness(source, START_PERMIT_READY_TERMINAL)
            .map_err(BootGenerationLedgerError::WaitAuthorityRejected)?;
        let mut success_readiness = BootPermitReadinessPlan::empty(self.transition_sequence);
        success_readiness.publishes[root_index as usize] = Some(BootPermitReadinessPublish {
            source,
            readiness: START_PERMIT_READY_TERMINAL,
        });
        let failure_readiness = self.preflight_terminal_readiness_plan(
            self.preflight_root_failure_readiness_state(root_index)?,
            waits,
        )?;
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

    /// Runtime provenance lookup for one PM-local BootServiceSet permit.  Unlike StartCommit this
    /// does not test dependency readiness or mutate readiness; callers use it only to prove the
    /// exact canonical root selected by an already resolved PM HandleTable entry.
    pub(crate) fn published_root_plan_for_permit(
        &self,
        coordinator: ObjectRef,
        permit: ObjectRef,
    ) -> Result<BootRootStartPlan, KernelStatus> {
        self.validate_published_health_consistency()
            .map_err(|_| KernelStatus::StalePermit)?;
        if !matches!(
            self.phase,
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ) || permit.kind != HandleType::StartPermit
            || permit.generation == 0
        {
            return Err(KernelStatus::WrongState);
        }
        let generation = self.generation.ok_or(KernelStatus::WrongState)?;
        let blueprint = self.blueprint.ok_or(KernelStatus::WrongState)?;
        let pm = self.roots[blueprint.pm_root_index as usize].ok_or(KernelStatus::StalePermit)?;
        if coordinator != pm.process {
            return Err(KernelStatus::OperationDenied);
        }
        let root_index = self
            .roots
            .iter()
            .take(blueprint.root_count as usize)
            .position(|root| root.is_some_and(|root| root.start_permit == permit))
            .ok_or(KernelStatus::InvalidHandle)?;
        if root_index == blueprint.pm_root_index as usize {
            return Err(KernelStatus::OperationDenied);
        }
        self.preflight_root(generation, root_index as u32)
            .map_err(|_| KernelStatus::StalePermit)
    }

    /// Join a Lifecycle-owned Consumed observation with the retained Started history. A target
    /// termination changes current availability but does not erase this original commit result.
    pub(crate) fn validate_retained_root_start_observation(
        &self,
        root: BootRootStartPlan,
        start: StartFact,
    ) -> Result<(), KernelStatus> {
        self.validate_published_health_consistency()
            .map_err(|_| KernelStatus::StalePermit)?;
        let index = root.root_index as usize;
        if self.preflight_root(root.generation, root.root_index).ok() != Some(root)
            || self.started_mask & (1u16 << root.root_index) == 0
            || self.start_lifecycle_epochs[index] != Some(start.lifecycle_epoch)
            || self.start_sequences[index] != start.start_commit_sequence
            || !matches_start_fact(root, start)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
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
    ) -> Result<PreparedBootRootFailure, BootGenerationLedgerError> {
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
        if self.root_termination_facts[root_index].is_some() {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let failure_readiness = self.preflight_terminal_readiness_plan(
            self.preflight_root_failure_readiness_state(root_index as u32)?,
            waits,
        )?;
        Ok(PreparedBootRootFailure {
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
        let pm_index = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?
            .pm_root_index;
        let receipt =
            self.ready_failure_receipt_from_lifecycle(caller, failure_digest, Some(pm_index))?;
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
        self.validate_published_health_consistency()?;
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
        // PM can fault after committing MM but before the scheduler leaves PM.  MM is already a
        // published child in that state: it is deliberately excluded from the unstarted sweep and
        // retains its Armed handoff/Prepared MemoryControl graph for the later generation teardown.
        // No other StartedNotReady child is admitted by this narrow C3 edge.
        if self.started_mask & mm_bit != 0 && self.ready_mask & mm_bit == 0 {
            let allowed_started = (1u16 << pm_index) | mm_bit;
            if self.started_mask != allowed_started || self.ready_mask != (1u16 << pm_index) {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
        }
        let pm_root = self.preflight_root(generation, blueprint.pm_root_index)?;
        let completed_root_mask = self
            .completed_root_mask()
            .map_err(BootGenerationLedgerError::WaitAuthorityRejected)?;
        let mut unstarted_roots = [None; MAX_BOOT_ROOTS];
        for root_index in 0..blueprint.root_count as usize {
            if root_index != pm_index
                && self.started_mask & (1u16 << root_index) == 0
                && completed_root_mask & (1u16 << root_index) == 0
            {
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
            completed_root_mask,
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
    ) -> Result<PreparedBootRootTerminationWithWait<THREADS>, BootGenerationLedgerError> {
        self.preflight_root_termination_with_wait(
            process,
            BootRootTerminationKind::Lost,
            BootRootTerminationSelector::Ordinary,
            waits,
        )
    }

    pub(crate) fn preflight_root_loss_state(
        &self,
        process: ObjectRef,
    ) -> Result<PreparedBootRootTermination, BootGenerationLedgerError> {
        self.preflight_root_termination_state(
            process,
            BootRootTerminationKind::Lost,
            BootRootTerminationSelector::Ordinary,
        )
    }

    pub(crate) unsafe fn preflight_root_loss_state_into(
        &self,
        process: ObjectRef,
        output: *mut PreparedBootRootTermination,
    ) -> Result<(), BootGenerationLedgerError> {
        self.preflight_root_termination_state_into(
            process,
            BootRootTerminationKind::Lost,
            BootRootTerminationSelector::Ordinary,
            output,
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
    ) -> Result<PreparedBootRootTerminationWithWait<THREADS>, BootGenerationLedgerError> {
        if self.mm_memory_control_fact.is_none() || digest_is_zero(&self.mm_memory_control_digest) {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        self.preflight_root_termination_with_wait(
            process,
            BootRootTerminationKind::Lost,
            BootRootTerminationSelector::MmReady,
            waits,
        )
    }

    pub(crate) fn preflight_mm_loss_state(
        &self,
        process: ObjectRef,
    ) -> Result<PreparedBootRootTermination, BootGenerationLedgerError> {
        if self.mm_memory_control_fact.is_none() || digest_is_zero(&self.mm_memory_control_digest) {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        self.preflight_root_termination_state(
            process,
            BootRootTerminationKind::Lost,
            BootRootTerminationSelector::MmReady,
        )
    }

    /// Select the canonical SYSTEM MM after StartCommit but before its Ready handoff commits.
    /// The outer transaction must additionally bind the still-Armed handoff and Prepared
    /// MemoryControl authorities; this ledger token grants neither authority by itself.
    pub(crate) fn preflight_pre_ready_mm_loss_state(
        &self,
        process: ObjectRef,
    ) -> Result<PreparedBootRootTermination, BootGenerationLedgerError> {
        self.preflight_root_termination_state(
            process,
            BootRootTerminationKind::Lost,
            BootRootTerminationSelector::MmPreReady,
        )
    }

    /// Historical MM Ready handoff fact for a kernel-owned D90 transaction.
    pub(crate) fn retained_mm_handoff_fact(
        &self,
    ) -> Result<BootMemoryHandoffCommitFact, BootGenerationLedgerError> {
        self.validate_published_health_consistency()?;
        self.mm_handoff_fact
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)
    }

    /// Historical MM Ready fact for a kernel-owned D90 transaction. This does not grant runtime
    /// MemoryControl operation authority in an Unhealthy generation.
    pub(crate) fn retained_mm_memory_control_fact(
        &self,
    ) -> Result<ActiveMemoryControlFact, BootGenerationLedgerError> {
        self.validate_published_health_consistency()?;
        self.mm_memory_control_fact
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)
    }

    /// The original full health observation belongs to this same interrupt-disabled gate.
    /// Retain the Ready lineage even after MM D90; this is not user or MC operation admission.
    pub(crate) fn retained_mm_memory_control_fact_after_health_preflight(
        &self,
        generation: BootGenerationId,
    ) -> Result<ActiveMemoryControlFact, KernelStatus> {
        self.validate_published_generation_after_health_preflight(generation)?;
        let fact = self.mm_memory_control_fact.ok_or(KernelStatus::WrongState)?;
        let blueprint = self.blueprint.as_ref().ok_or(KernelStatus::StalePermit)?;
        if fact.generation() != generation || fact.root_index() != blueprint.mm_root_index
            || self.ready_mask & (1u16 << blueprint.mm_root_index) == 0
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(fact)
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
    ) -> Result<PreparedBootRootTerminationWithWait<THREADS>, BootGenerationLedgerError> {
        let receipt = self.ready_failure_receipt_from_lifecycle(caller, failure_digest, None)?;
        self.preflight_root_termination_with_wait(
            receipt.process,
            BootRootTerminationKind::ReadyFailed(receipt),
            BootRootTerminationSelector::Ordinary,
            waits,
        )
    }

    pub(crate) fn preflight_root_ready_failure_state(
        &self,
        caller: PreparedBootRootReady,
        failure_digest: [u8; 32],
    ) -> Result<PreparedBootRootTermination, BootGenerationLedgerError> {
        let mut output = core::mem::MaybeUninit::uninit();
        unsafe {
            self.preflight_root_ready_failure_state_into(
                caller,
                failure_digest,
                output.as_mut_ptr(),
            )?;
            Ok(output.assume_init())
        }
    }

    /// Direct-output ordinary ReadyFailed admission.  The receipt is a small identity witness;
    /// the termination plan itself is written only into the caller's final slot.
    pub(crate) unsafe fn preflight_root_ready_failure_state_into(
        &self,
        caller: PreparedBootRootReady,
        failure_digest: [u8; 32],
        output: *mut PreparedBootRootTermination,
    ) -> Result<(), BootGenerationLedgerError> {
        let receipt = self.ready_failure_receipt_from_lifecycle(caller, failure_digest, None)?;
        self.preflight_root_termination_state_into(
            receipt.process,
            BootRootTerminationKind::ReadyFailed(receipt),
            BootRootTerminationSelector::Ordinary,
            output,
        )
    }

    /// Admit a replay of an already-recorded ordinary ReadyFailed root without requiring the
    /// original Live StartFact token.  The receipt and retained D90 fact are both checked by the
    /// state-only admission; this grants no fresh failure authority.
    pub(crate) fn preflight_root_ready_failure_replay(
        &self,
        process: ObjectRef,
        failure_digest: [u8; 32],
    ) -> Result<PreparedBootRootTermination, BootGenerationLedgerError> {
        let mut output = core::mem::MaybeUninit::uninit();
        unsafe {
            self.preflight_root_ready_failure_replay_into(
                process,
                failure_digest,
                output.as_mut_ptr(),
            )?;
            Ok(output.assume_init())
        }
    }

    /// Direct-output replay admission for an already-published ordinary ReadyFailed fact.
    pub(crate) unsafe fn preflight_root_ready_failure_replay_into(
        &self,
        process: ObjectRef,
        failure_digest: [u8; 32],
        output: *mut PreparedBootRootTermination,
    ) -> Result<(), BootGenerationLedgerError> {
        self.observe_root_ready_failure(process, failure_digest)?;
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        let root_index = self
            .roots
            .iter()
            .take(blueprint.root_count as usize)
            .position(|root| root.is_some_and(|root| root.process == process))
            .ok_or(BootGenerationLedgerError::UnknownRootProcess)?;
        let receipt = self.ready_failure_facts[root_index]
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
        self.preflight_root_termination_state_into(
            process,
            BootRootTerminationKind::ReadyFailed(receipt),
            BootRootTerminationSelector::Ordinary,
            output,
        )
    }

    /// Derive the identity for a ReadyFailed receipt without interpreting the caller's failure
    /// digest as a ReadyContract. `Some(root_index)` is the dedicated PM path; `None` is the
    /// ordinary path and rejects both PM and SYSTEM MM, whose failure closures are wider.
    fn ready_failure_receipt_from_lifecycle(
        &self,
        caller: PreparedBootRootReady,
        failure_digest: [u8; 32],
        expected_root_index: Option<u32>,
    ) -> Result<BootRootReadyFailureReceipt, BootGenerationLedgerError> {
        if digest_is_zero(&failure_digest) {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let fact = caller.into_start_fact();
        let (generation, role) = match fact.context.subject {
            ExecutionSubject::BootRoot { generation, role } => (generation, role),
            ExecutionSubject::User(_) | ExecutionSubject::System { .. } => {
                return Err(BootGenerationLedgerError::InvalidFailureFact)
            }
        };
        if fact.issuer != (PermitIssuer::BootServiceSet { generation }) {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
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
            .position(|root| root.is_some_and(|root| root.process == fact.process))
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)? as u32;
        let ordinary_root =
            root_index != blueprint.pm_root_index && root_index != blueprint.mm_root_index;
        if expected_root_index.is_some_and(|expected| expected != root_index)
            || expected_root_index.is_none() && !ordinary_root
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let bit = 1u16 << root_index;
        if self.started_mask & bit == 0 || self.ready_mask & bit != 0 {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let plan = self
            .preflight_root(generation, root_index)
            .map_err(|_| BootGenerationLedgerError::InvalidFailureFact)?;
        if plan.expected_role != role
            || !matches_start_fact(plan, fact)
            || self.start_sequences[root_index as usize] != fact.start_commit_sequence
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        Ok(BootRootReadyFailureReceipt {
            generation,
            root_index,
            process: fact.process,
            start_commit_sequence: fact.start_commit_sequence,
            failure_digest,
        })
    }

    fn preflight_root_termination_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        process: ObjectRef,
        kind: BootRootTerminationKind,
        selector: BootRootTerminationSelector,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<PreparedBootRootTerminationWithWait<THREADS>, BootGenerationLedgerError> {
        let state = self.preflight_root_termination_state(process, kind, selector)?;
        self.preflight_retained_terminal_permit_sources(waits)?;
        let (events, event_count) = state.readiness_events();
        let prepared_waits = waits
            .preflight_wait_event_batch::<MAX_BOOT_ROOTS>(&events[..event_count])
            .map_err(BootGenerationLedgerError::WaitAuthorityRejected)?;
        Ok(PreparedBootRootTerminationWithWait {
            state,
            waits: prepared_waits,
        })
    }

    /// Prepare the first generation-wide failure caused by exhaustion of the already-bound
    /// invocation audit capacity. The fact is minted only by the invocation arena; this ledger
    /// only validates its generation and exact capacity boundary.
    pub(crate) unsafe fn preflight_audit_capacity_failure_with_wait_into<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        fact: AuditCapacityFailure,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
        output: *mut PreparedBootAuditCapacityFailure<THREADS>,
    ) -> Result<(), BootGenerationLedgerError> {
        self.validate_published_health_consistency()?;
        let generation = self
            .generation
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        if self.phase != BootGenerationPhase::Active || self.unhealthy.is_some() {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        if self.policy_generation != Some(generation)
            || fact.generation() != generation
            || fact.capacity() == 0
            || fact
                .acknowledged_cut()
                .checked_add(fact.capacity())
                .and_then(|cut| cut.checked_add(1))
                != Some(fact.attempted_sequence())
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        self.transition_sequence
            .checked_add(1)
            .ok_or(BootGenerationLedgerError::GenerationIdExhausted)?;
        self.preflight_retained_terminal_permit_sources(waits)?;
        let terminal_readiness = self.preflight_terminal_unstarted_permits_state()?;
        let (events, event_count) = terminal_readiness.publish_wait_events();
        let mut readiness_events = [(
            WaitSourceId {
                slot: u32::MAX,
                generation: 0,
            },
            0,
            false,
        ); MAX_BOOT_ROOTS];
        for (target, event) in readiness_events[..event_count]
            .iter_mut()
            .zip(events[..event_count].iter())
        {
            *target = match event {
                WaitEvent::PublishReadiness {
                    source,
                    readiness,
                    terminal,
                } => (*source, *readiness, *terminal),
                _ => unreachable!(),
            };
        }
        unsafe {
            waits
                .preflight_publish_readiness_batch_into::<MAX_BOOT_ROOTS>(
                    &readiness_events[..event_count],
                    core::ptr::addr_of_mut!((*output).waits),
                )
                .map_err(BootGenerationLedgerError::WaitAuthorityRejected)?;
            core::ptr::addr_of_mut!((*output).generation).write(generation);
            core::ptr::addr_of_mut!((*output).transition_sequence).write(self.transition_sequence);
            core::ptr::addr_of_mut!((*output).fact).write(fact);
            core::ptr::addr_of_mut!((*output).terminal_readiness).write(terminal_readiness);
        }
        Ok(())
    }

    pub(crate) fn revalidate_audit_capacity_failure_commit<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        plan: &PreparedBootAuditCapacityFailure<THREADS>,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<(), BootGenerationLedgerError> {
        self.validate_published_health_consistency()?;
        if self.phase != BootGenerationPhase::Active
            || self.unhealthy.is_some()
            || self.generation != Some(plan.generation)
            || self.policy_generation != Some(plan.generation)
            || plan.transition_sequence != self.transition_sequence
            || plan.fact.generation() != plan.generation
            || plan.fact.capacity() == 0
            || plan
                .fact
                .acknowledged_cut()
                .checked_add(plan.fact.capacity())
                .and_then(|cut| cut.checked_add(1))
                != Some(plan.fact.attempted_sequence())
            || plan.terminal_readiness != self.preflight_terminal_unstarted_permits_state()?
        {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        self.transition_sequence
            .checked_add(1)
            .ok_or(BootGenerationLedgerError::GenerationIdExhausted)?;
        self.preflight_retained_terminal_permit_sources(waits)?;
        let (events, event_count) = plan.terminal_readiness.publish_wait_events();
        let fresh = waits
            .preflight_wait_event_batch::<MAX_BOOT_ROOTS>(&events[..event_count])
            .map_err(BootGenerationLedgerError::WaitAuthorityRejected)?;
        if fresh != plan.waits {
            return Err(BootGenerationLedgerError::WaitAuthorityRejected(
                KernelStatus::StalePermit,
            ));
        }
        Ok(())
    }

    pub(crate) fn commit_audit_capacity_failure_in_place<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        plan: &mut PreparedBootAuditCapacityFailure<THREADS>,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> BootGenerationWaitCommit<BootGenerationHealth, THREADS> {
        assert_eq!(self.phase, BootGenerationPhase::Active);
        assert!(self.unhealthy.is_none());
        assert_eq!(self.generation, Some(plan.generation));
        assert_eq!(self.transition_sequence, plan.transition_sequence);
        waits.commit_publish_readiness_batch_in_place(&mut plan.waits);
        self.unhealthy = Some(BootGenerationFirstFailure::AuditCapacity(plan.fact));
        self.phase = BootGenerationPhase::Unhealthy;
        self.bump_transition();
        let committed = BootGenerationWaitCommit::new(
            self.health()
                .expect("audit capacity failure keeps published generation health"),
            *plan.waits.wakes(),
        );
        plan.transition_sequence = 0;
        committed
    }

    /// Effect-free ordinary root termination admission. This state token deliberately does not
    /// borrow or mutate WaitCore; callers bind its canonical readiness events to the shared wait
    /// event engine in a thin wrapper before committing either side.
    fn preflight_root_termination_state(
        &self,
        process: ObjectRef,
        kind: BootRootTerminationKind,
        selector: BootRootTerminationSelector,
    ) -> Result<PreparedBootRootTermination, BootGenerationLedgerError> {
        let mut output = core::mem::MaybeUninit::uninit();
        unsafe {
            self.preflight_root_termination_state_into(
                process,
                kind,
                selector,
                output.as_mut_ptr(),
            )?;
            Ok(output.assume_init())
        }
    }

    /// Direct-output ordinary termination admission.  The short ledger token is initialized in
    /// its final slot; callers entering the formal scratch never receive a by-value plan.
    unsafe fn preflight_root_termination_state_into(
        &self,
        process: ObjectRef,
        kind: BootRootTerminationKind,
        selector: BootRootTerminationSelector,
        output: *mut PreparedBootRootTermination,
    ) -> Result<(), BootGenerationLedgerError> {
        self.validate_published_health_consistency()?;
        if !matches!(
            self.phase,
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ) {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        if (self.phase == BootGenerationPhase::Active && self.unhealthy.is_some())
            || (self.phase == BootGenerationPhase::Unhealthy && self.unhealthy.is_none())
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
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
        let ready = self.ready_mask & (1u16 << root_index) != 0;
        let selected = match selector {
            BootRootTerminationSelector::Ordinary => !is_mm,
            BootRootTerminationSelector::MmReady => is_mm && ready,
            BootRootTerminationSelector::MmPreReady => {
                is_mm
                    && !ready
                    && matches!(kind, BootRootTerminationKind::Lost)
                    && self.mm_handoff_fact.is_none()
                    && digest_is_zero(&self.mm_handoff_digest)
                    && self.mm_memory_control_fact.is_none()
                    && digest_is_zero(&self.mm_memory_control_digest)
            }
        };
        if !selected {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        if let BootRootTerminationKind::ReadyFailed(receipt) = kind {
            if receipt.root_index as usize != root_index
                || self.ready_mask & (1u16 << root_index) != 0
                || receipt.generation != self.generation.expect("published generation")
                || receipt.process != process
                || receipt.start_commit_sequence != self.start_sequences[root_index]
                || digest_is_zero(&receipt.failure_digest)
            {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
        }
        let root = self.preflight_root(
            self.generation.expect("published phase has generation"),
            root_index as u32,
        )?;
        let disposition = match self.root_termination_facts[root_index] {
            None => {
                if self.ready_failure_facts[root_index].is_some() {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
                let terminal_readiness =
                    self.preflight_root_failure_readiness_state(root_index as u32)?;
                BootRootTerminationDisposition::Fresh { terminal_readiness }
            }
            Some(recorded) => match kind {
                BootRootTerminationKind::Lost => {
                    if self.ready_failure_facts[root_index].is_some()
                        || matches!(
                            recorded.cause,
                            crate::lifecycle::TerminationCause::StartFailed
                                | crate::lifecycle::TerminationCause::InitializationFailed
                        )
                        || recorded.process != root.expected_process
                        || recorded.lifecycle_epoch != root.expected_lifecycle_epoch
                        || recorded.address_space != Some(root.expected_address_space)
                        || recorded.context != Some(root.expected_context)
                    {
                        return Err(BootGenerationLedgerError::InvalidFailureFact);
                    }
                    BootRootTerminationDisposition::Replay {
                        termination: recorded,
                    }
                }
                BootRootTerminationKind::ReadyFailed(receipt) => {
                    if recorded.cause != crate::lifecycle::TerminationCause::InitializationFailed
                        || self.ready_failure_facts[root_index] != Some(receipt)
                        || receipt.generation != root.generation
                        || receipt.root_index != root.root_index
                        || receipt.process != root.expected_process
                        || receipt.start_commit_sequence != self.start_sequences[root_index]
                        || recorded.process != root.expected_process
                        || recorded.lifecycle_epoch != root.expected_lifecycle_epoch
                        || recorded.address_space != Some(root.expected_address_space)
                        || recorded.context != Some(root.expected_context)
                    {
                        return Err(BootGenerationLedgerError::InvalidFailureFact);
                    }
                    BootRootTerminationDisposition::Replay {
                        termination: recorded,
                    }
                }
            },
        };
        core::ptr::addr_of_mut!((*output).transition_sequence).write(self.transition_sequence);
        core::ptr::addr_of_mut!((*output).root).write(root);
        core::ptr::addr_of_mut!((*output).kind).write(kind);
        core::ptr::addr_of_mut!((*output).disposition).write(disposition);
        Ok(())
    }

    /// Infallible half of the PM/root StartCommit + generation-ledger joint linearization gate.
    /// A mismatch is a kernel invariant violation: the caller must hold the same mutation gate
    /// across lifecycle preflight, lifecycle commit and this method.
    #[cfg(test)]
    pub(crate) fn commit_root_started(&mut self, plan: BootRootStartPlan, fact: StartFact) {
        self.commit_root_started_without_wait(plan, fact);
    }

    pub(crate) fn commit_root_started_without_wait(
        &mut self,
        plan: BootRootStartPlan,
        fact: StartFact,
    ) {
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
        let mut wakes = WakeBatch::new();
        for publish in plan.success_readiness.publishes.into_iter().flatten() {
            assert_eq!(publish.readiness, START_PERMIT_READY_TERMINAL);
            waits.commit_publish_terminal_readiness_in_place(
                publish.source,
                publish.readiness,
                &mut wakes,
            );
        }
        self.bump_transition();
        wakes
    }

    /// Linearize a failed StartCommit or explicit PM abandonment after lifecycle and every
    /// typed producer committed their exact rollback. Foundation failure ends the generation;
    /// seed failure preserves Active and blocks its approved dependency closure. Close cannot
    /// substitute dropping an observation for the exact D90 StartFailed fact.
    pub(crate) fn commit_unstarted_root_failure_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        plan: PreparedBootRootFailure,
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
        if self
            .blueprint
            .expect("active blueprint")
            .root_is_foundation(root_plan.root_index)
        {
            self.unhealthy = Some(BootGenerationFirstFailure::Root {
                root_index: root_plan.root_index,
                reason: BootGenerationUnhealthyReason::RootStartFailed,
            });
            self.phase = BootGenerationPhase::Unhealthy;
        }
        let wakes = commit_permit_readiness(waits, plan.failure_readiness);
        self.bump_transition();
        BootGenerationWaitCommit::new(
            self.health().expect("failed root generation has health"),
            wakes,
        )
    }

    /// The dual acknowledgement may change without advancing the ledger transition. Revalidate
    /// the retained selection before any producer mutation; no recycled live slot is consulted.
    pub(crate) fn revalidate_pm_termination_selection(
        &self,
        plan: &PreparedBootPmTermination,
    ) -> Result<(), BootGenerationLedgerError> {
        if plan.transition_sequence != self.transition_sequence
            || self
                .completed_root_mask()
                .map_err(BootGenerationLedgerError::WaitAuthorityRejected)?
                != plan.completed_root_mask
            || plan
                .unstarted_roots
                .iter()
                .enumerate()
                .any(|(index, root)| {
                    plan.completed_root_mask & (1u16 << index) != 0 && root.is_some()
                })
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        Ok(())
    }

    /// Commit only the PM and still-unstarted child D90 ledger state after an outer transaction
    /// has preflighted every producer and Wait event. Active -> Unhealthy records `PmLost` or the
    /// typed `RootReadyFailed` first cause; an already-Unhealthy generation retains its original
    /// cause. This tail does not touch WaitCore and cannot fail after its first state write.
    pub(crate) fn commit_pm_termination_state_only(
        &mut self,
        plan: PreparedBootPmTermination,
        termination: TerminationFact,
        child_terminations: [Option<TerminationFact>; MAX_BOOT_ROOTS],
    ) -> BootGenerationHealth {
        // The outer owner revalidated the completed selection before producer effects.
        // Its unchanged mutation gate now protects that proof: child rollback journals
        // legitimately precede their ledger termination facts in this mechanical tail.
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
                }
                (Some(_), Some(_)) | (None, None) => {
                    panic!("PM-loss child terminal facts must match the exact cleanup plan")
                }
            }
        }

        let active_readiness = if self.phase == BootGenerationPhase::Active {
            let readiness = plan
                .terminal_readiness
                .expect("Active PM-loss preflight includes terminal readiness");
            assert_eq!(readiness.transition_sequence, self.transition_sequence);
            Some(readiness)
        } else {
            assert!(plan.terminal_readiness.is_none());
            None
        };
        self.transition_sequence
            .checked_add(1)
            .expect("one boot attempt cannot execute 2^64 generation transitions");

        if let BootPmTerminationKind::ReadyFailed(receipt) = plan.kind {
            self.ready_failure_facts[root.root_index as usize] = Some(receipt);
        }
        for root_index in 0..MAX_BOOT_ROOTS {
            if plan.unstarted_roots[root_index].is_some()
                && self.root_termination_facts[root_index].is_none()
            {
                self.root_termination_facts[root_index] = child_terminations[root_index];
            }
        }
        self.root_termination_facts[root.root_index as usize] = Some(termination);

        if active_readiness.is_some() {
            let reason = match plan.kind {
                BootPmTerminationKind::Lost => BootGenerationUnhealthyReason::PmLost,
                BootPmTerminationKind::ReadyFailed(_) => {
                    BootGenerationUnhealthyReason::RootReadyFailed
                }
            };
            self.unhealthy = Some(BootGenerationFirstFailure::Root {
                root_index: root.root_index,
                reason,
            });
            self.phase = BootGenerationPhase::Unhealthy;
        }
        self.bump_transition();
        self.health()
            .expect("PM loss keeps a published unhealthy generation")
    }

    /// Ledger-only test fixture; production joins provider events in the PM D90 composite.
    #[cfg(test)]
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
        let (events, event_count) = plan.readiness_events();
        let prepared = waits
            .preflight_wait_event_batch::<MAX_BOOT_ROOTS>(&events[..event_count])
            .expect("PM-loss readiness events must still match their prepared ledger plan");
        let health = self.commit_pm_termination_state_only(plan, termination, child_terminations);
        let wakes = waits.commit_wait_event_batch(prepared);
        BootGenerationWaitCommit::new(health, wakes)
    }

    pub(crate) fn revalidate_root_termination_commit(
        &self,
        plan: &PreparedBootRootTermination,
        termination: TerminationFact,
    ) -> Result<(), BootGenerationLedgerError> {
        self.revalidate_root_termination_commit_ref(plan, &termination)
    }

    /// Borrowed final gate used by the direct-output D90 path.  The lifecycle token remains the
    /// sole owner of its attachment-bearing fact; this validator observes it without copying.
    pub(crate) fn revalidate_root_termination_commit_ref(
        &self,
        plan: &PreparedBootRootTermination,
        termination: &TerminationFact,
    ) -> Result<(), BootGenerationLedgerError> {
        self.validate_published_health_consistency()?;
        if !matches!(
            self.phase,
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ) || plan.transition_sequence != self.transition_sequence
        {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        let root = plan.root;
        if let BootRootTerminationDisposition::Fresh { terminal_readiness } = &plan.disposition {
            if *terminal_readiness
                != self.preflight_root_failure_readiness_state(root.root_index)?
            {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
        }
        if let BootRootTerminationDisposition::Replay {
            termination: recorded,
            ..
        } = &plan.disposition
        {
            if self.root_termination_facts[root.root_index as usize] != Some(*recorded)
                || termination != recorded
            {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
            return Ok(());
        }
        if root.generation
            != self
                .generation
                .ok_or(BootGenerationLedgerError::WrongPhase)?
            || root.root_index >= MAX_BOOT_ROOTS as u32
            || root.root_index
                == self
                    .blueprint
                    .ok_or(BootGenerationLedgerError::WrongPhase)?
                    .pm_root_index
            || self.started_mask & (1u16 << root.root_index) == 0
            || termination.process != root.expected_process
            || termination.lifecycle_epoch != root.expected_lifecycle_epoch
            || termination.address_space != Some(root.expected_address_space)
            || termination.context != Some(root.expected_context)
            || self.root_termination_facts[root.root_index as usize].is_some()
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        match plan.kind {
            BootRootTerminationKind::Lost => {
                if matches!(
                    termination.cause,
                    crate::lifecycle::TerminationCause::StartFailed
                        | crate::lifecycle::TerminationCause::InitializationFailed
                ) {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
            }
            BootRootTerminationKind::ReadyFailed(receipt) => {
                if termination.cause != crate::lifecycle::TerminationCause::InitializationFailed
                    || receipt.generation != root.generation
                    || receipt.root_index != root.root_index
                    || receipt.process != root.expected_process
                    || receipt.start_commit_sequence
                        != self.start_sequences[root.root_index as usize]
                    || self.ready_failure_facts[root.root_index as usize].is_some()
                {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
            }
        }
        self.transition_sequence
            .checked_add(1)
            .ok_or(BootGenerationLedgerError::GenerationIdExhausted)?;
        Ok(())
    }

    /// Commit the exact non-PM BootRoot state after lifecycle freeze has published its trusted
    /// TerminationFact. This method never touches WaitCore and cannot fail after its first write.
    pub(crate) fn commit_root_termination_state(
        &mut self,
        plan: PreparedBootRootTermination,
        termination: TerminationFact,
    ) -> BootGenerationHealth {
        self.revalidate_root_termination_commit(&plan, termination)
            .expect("root termination state token must be committed under its exact gate");
        self.commit_prevalidated_root_termination_state(plan, termination)
    }

    /// Infallible state tail shared by the state-only and WaitCore wrappers. The caller must
    /// complete [`Self::revalidate_root_termination_commit`] immediately before the outer
    /// composite's first mutation; this method performs assertions and mechanical writes only.
    pub(crate) fn commit_prevalidated_root_termination_state(
        &mut self,
        plan: PreparedBootRootTermination,
        termination: TerminationFact,
    ) -> BootGenerationHealth {
        if matches!(
            &plan.disposition,
            BootRootTerminationDisposition::Replay { .. }
        ) {
            return self
                .health()
                .expect("root termination replay keeps a published generation health");
        }
        let root = plan.root;
        let index = root.root_index as usize;
        if let BootRootTerminationKind::ReadyFailed(receipt) = plan.kind {
            self.ready_failure_facts[index] = Some(receipt);
        }
        self.root_termination_facts[index] = Some(termination);
        if self.phase == BootGenerationPhase::Active
            && self
                .blueprint
                .expect("published blueprint")
                .root_is_foundation(root.root_index)
        {
            let reason = match plan.kind {
                BootRootTerminationKind::Lost => BootGenerationUnhealthyReason::RootLost,
                BootRootTerminationKind::ReadyFailed(_) => {
                    BootGenerationUnhealthyReason::RootReadyFailed
                }
            };
            self.unhealthy = Some(BootGenerationFirstFailure::Root {
                root_index: root.root_index,
                reason,
            });
            self.phase = BootGenerationPhase::Unhealthy;
        }
        self.bump_transition();
        self.health()
            .expect("root termination keeps a published generation health")
    }

    /// In-place ordinary-root terminal commit. The prepared ledger plan and termination fact
    /// remain in their scratch slots; this narrow tail performs only the already-gated writes and
    /// does not return health or construct a wait-commit aggregate.
    pub(crate) fn commit_prevalidated_root_termination_state_in_place(
        &mut self,
        plan: &mut PreparedBootRootTermination,
        termination: Option<&TerminationFact>,
    ) {
        assert_ne!(plan.transition_sequence, 0);
        assert_eq!(plan.transition_sequence, self.transition_sequence);
        if matches!(
            &plan.disposition,
            BootRootTerminationDisposition::Replay { .. }
        ) {
            assert!(termination.is_none());
            plan.transition_sequence = 0;
            return;
        }
        let termination =
            termination.expect("fresh root termination requires exact lifecycle fact");
        let root = plan.root;
        let index = root.root_index as usize;
        if let BootRootTerminationKind::ReadyFailed(receipt) = &plan.kind {
            self.ready_failure_facts[index] = Some(*receipt);
        }
        self.root_termination_facts[index] = Some(*termination);
        if self.phase == BootGenerationPhase::Active
            && self
                .blueprint
                .expect("published blueprint")
                .root_is_foundation(root.root_index)
        {
            let reason = match &plan.kind {
                BootRootTerminationKind::Lost => BootGenerationUnhealthyReason::RootLost,
                BootRootTerminationKind::ReadyFailed(_) => {
                    BootGenerationUnhealthyReason::RootReadyFailed
                }
            };
            self.unhealthy = Some(BootGenerationFirstFailure::Root {
                root_index: root.root_index,
                reason,
            });
            self.phase = BootGenerationPhase::Unhealthy;
        }
        self.bump_transition();
        assert!(matches!(
            self.phase,
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ));
        plan.transition_sequence = 0;
    }

    /// Commit the exact non-PM BootRoot D90 and its canonical readiness events. The old public
    /// shape remains a thin compatibility wrapper over the state-only commit and shared event
    /// engine.
    pub(crate) fn commit_root_termination_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        plan: PreparedBootRootTerminationWithWait<THREADS>,
        termination: TerminationFact,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> BootGenerationWaitCommit<BootGenerationHealth, THREADS> {
        let PreparedBootRootTerminationWithWait {
            state,
            waits: prepared_waits,
        } = plan;
        self.revalidate_root_termination_commit(&state, termination)
            .expect("root termination wait commit must use an exact state token");
        let wakes = waits.commit_wait_event_batch(prepared_waits);
        let health = self.commit_prevalidated_root_termination_state(state, termination);
        BootGenerationWaitCommit::new(health, wakes)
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
        let prepared = self.preflight_root_ready_from_lifecycle_with_wait(
            caller,
            ready_contract_digest,
            waits,
        )?;
        Ok(self.commit_root_ready_with_wait(prepared, waits))
    }

    /// Complete ordinary Ready admission before either the ledger or WaitCore is changed.  The
    /// readiness sources are simulated in canonical root-index order, including the exact future
    /// result for every currently Waiting registration.
    pub(crate) fn preflight_root_ready_from_lifecycle_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        caller: PreparedBootRootReady,
        ready_contract_digest: [u8; 32],
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<PreparedBootRootReadyWait<THREADS>, BootGenerationLedgerError> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            self.preflight_root_ready_from_lifecycle_with_wait_into(
                caller,
                ready_contract_digest,
                waits,
                output.as_mut_ptr(),
            )?;
            Ok(output.assume_init())
        }
    }

    /// Direct-output ordinary Ready preflight. The caller owns the final token storage; no
    /// complete Ready aggregate is materialized on the preflight stack.
    pub(crate) unsafe fn preflight_root_ready_from_lifecycle_with_wait_into<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        caller: PreparedBootRootReady,
        ready_contract_digest: [u8; 32],
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
        output: *mut PreparedBootRootReadyWait<THREADS>,
    ) -> Result<(), BootGenerationLedgerError> {
        let receipt = self.ready_receipt_from_lifecycle(caller, ready_contract_digest)?;
        let generation = self
            .generation
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        if receipt.generation != generation {
            return Err(BootGenerationLedgerError::WrongGeneration);
        }
        let index = receipt.root_index as usize;
        let root = self
            .roots
            .get(index)
            .and_then(Option::as_ref)
            .ok_or(BootGenerationLedgerError::InvalidReadyReceipt)?;
        let blueprint = self
            .blueprint
            .as_ref()
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        if index >= blueprint.root_count as usize
            || receipt.root_index == blueprint.mm_root_index
            || self.started_mask & (1u16 << receipt.root_index) == 0
            || root.process != receipt.process
            || self.start_sequences[index] != receipt.start_commit_sequence
        {
            return Err(BootGenerationLedgerError::InvalidReadyReceipt);
        }
        let bit = 1u16 << receipt.root_index;
        let mut readiness = BootPermitReadinessPlan::empty(self.transition_sequence);
        let mut events = [(
            WaitSourceId {
                slot: u32::MAX,
                generation: 0,
            },
            0u32,
            false,
        ); MAX_BOOT_ROOTS];
        let mut event_count = 0;
        if self.ready_mask & bit == 0 {
            self.require_phase(BootGenerationPhase::Active)?;
            readiness = self.preflight_newly_eligible_permits(receipt.root_index, waits)?;
            for publish in readiness.publishes.into_iter().flatten() {
                events[event_count] = (publish.source, publish.readiness, false);
                event_count += 1;
            }
        } else if self.ready_contract_digests[index] != receipt.ready_contract_digest {
            return Err(BootGenerationLedgerError::InvalidReadyReceipt);
        }
        unsafe {
            waits.preflight_publish_readiness_batch_into::<MAX_BOOT_ROOTS>(
                &events[..event_count],
                core::ptr::addr_of_mut!((*output).waits),
            )
        }
        .map_err(BootGenerationLedgerError::WaitAuthorityRejected)?;
        core::ptr::addr_of_mut!((*output).receipt).write(receipt);
        core::ptr::addr_of_mut!((*output).transition_sequence).write(self.transition_sequence);
        core::ptr::addr_of_mut!((*output).readiness).write(readiness);
        Ok(())
    }

    /// Infallible half of the ordinary Ready gate.  The preview has already bound the ledger
    /// transition, source sequences and all future wake results; any mismatch is fail-stop.
    pub(crate) fn commit_root_ready_with_wait<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        prepared: PreparedBootRootReadyWait<THREADS>,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> BootGenerationWaitCommit<BootGenerationHealth, THREADS> {
        let mut prepared = prepared;
        let health = self.commit_root_ready_with_wait_in_place(&mut prepared, waits);
        BootGenerationWaitCommit::new(health, *prepared.wakes())
    }

    /// In-place ordinary Ready commit for an outer transaction scratch. The exact preview remains
    /// available through `prepared` after the ledger/WaitCore mutation.
    pub(crate) fn commit_root_ready_with_wait_in_place<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        prepared: &mut PreparedBootRootReadyWait<THREADS>,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> BootGenerationHealth {
        let receipt = prepared.receipt;
        let transition_sequence = prepared.transition_sequence;
        let readiness = prepared.readiness;
        assert_eq!(self.transition_sequence, transition_sequence);
        let index = receipt.root_index as usize;
        let bit = 1u16 << receipt.root_index;
        assert_eq!(self.generation, Some(receipt.generation));
        assert!(index < MAX_BOOT_ROOTS);
        if self.ready_mask & bit != 0 {
            assert_eq!(
                self.ready_contract_digests[index],
                receipt.ready_contract_digest
            );
            return self
                .health()
                .expect("replayed Ready retains generation health");
        }
        assert_eq!(self.phase, BootGenerationPhase::Active);
        self.require_current_root_available(index)
            .expect("new Ready preflight excludes unavailable roots");
        self.ready_mask |= bit;
        self.ready_contract_digests[index] = receipt.ready_contract_digest;
        waits.commit_publish_readiness_batch_in_place(&mut prepared.waits);
        assert_eq!(readiness.transition_sequence, transition_sequence);
        self.bump_transition();
        self.health().expect("active Ready commit retains health")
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
        let expected_ready_contract_digest = self
            .blueprint
            .expect("phase has blueprint")
            .root(index)
            .ok_or(BootGenerationLedgerError::InvalidReadyReceipt)?
            .ready_contract_digest;
        if receipt.ready_contract_digest != expected_ready_contract_digest {
            return Err(BootGenerationLedgerError::InvalidReadyReceipt);
        }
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
        let expected_ready_contract_digest = self
            .blueprint
            .expect("phase has blueprint")
            .root(index)
            .ok_or(BootGenerationLedgerError::InvalidReadyReceipt)?
            .ready_contract_digest;
        if receipt.ready_contract_digest != expected_ready_contract_digest {
            return Err(BootGenerationLedgerError::InvalidReadyReceipt);
        }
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
        self.require_current_root_available(index)
            .map_err(|_| BootGenerationLedgerError::InvalidReadyReceipt)?;
        let readiness = self.preflight_newly_eligible_permits(receipt.root_index, waits)?;
        let (events, event_count) = readiness.publish_wait_events();
        let prepared = waits
            .preflight_wait_event_batch::<MAX_BOOT_ROOTS>(&events[..event_count])
            .map_err(BootGenerationLedgerError::WaitAuthorityRejected)?;
        self.ready_mask |= bit;
        self.ready_contract_digests[index] = receipt.ready_contract_digest;
        let wakes = waits.commit_wait_event_batch(prepared);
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
            ExecutionSubject::System { .. } => {
                return Err(BootGenerationLedgerError::InvalidReadyReceipt)
            }
        };
        if fact.issuer != (PermitIssuer::BootServiceSet { generation }) {
            return Err(BootGenerationLedgerError::InvalidReadyReceipt);
        }
        let blueprint = self
            .blueprint
            .as_ref()
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        let root_index = self
            .roots
            .iter()
            .take(blueprint.root_count as usize)
            .position(|root| {
                root.as_ref()
                    .is_some_and(|root| root.process == fact.process)
            })
            .ok_or(BootGenerationLedgerError::InvalidReadyReceipt)? as u32;
        if root_index == blueprint.mm_root_index {
            return Err(BootGenerationLedgerError::InvalidReadyReceipt);
        }
        if self.ready_mask & (1u16 << root_index) == 0 {
            self.require_current_root_available(root_index as usize)
                .map_err(|_| BootGenerationLedgerError::InvalidReadyReceipt)?;
        }
        let root_blueprint = blueprint
            .root(root_index as usize)
            .ok_or(BootGenerationLedgerError::InvalidReadyReceipt)?;
        if root_blueprint.ready_contract_digest != ready_contract_digest {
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
    pub(crate) unsafe fn preflight_mm_handoff_ready_into<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        handoff: &PreparedBootMemoryHandoffCommit,
        memory_control: &PreparedMemoryControlActivation,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
        output: *mut PreparedBootMmReady<THREADS>,
    ) -> Result<(), BootGenerationLedgerError> {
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
        let blueprint = self.blueprint.as_ref().expect("active phase has blueprint");
        let root_index = blueprint.mm_root_index;
        let index = root_index as usize;
        let root = self.roots[index]
            .as_ref()
            .ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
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
            || fact.ready_contract_digest() != root_blueprint.ready_contract_digest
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
        let mut events = [(
            WaitSourceId {
                slot: u32::MAX,
                generation: 0,
            },
            0u32,
            false,
        ); MAX_BOOT_ROOTS];
        let mut event_count = 0;
        for publish in readiness.publishes.into_iter().flatten() {
            events[event_count] = (publish.source, publish.readiness, false);
            event_count += 1;
        }
        waits
            .preflight_publish_readiness_batch_into::<MAX_BOOT_ROOTS>(
                &events[..event_count],
                core::ptr::addr_of_mut!((*output).waits),
            )
            .map_err(BootGenerationLedgerError::WaitAuthorityRejected)?;
        core::ptr::addr_of_mut!((*output).transition_sequence).write(self.transition_sequence);
        core::ptr::addr_of_mut!((*output).root_index).write(root_index);
        core::ptr::addr_of_mut!((*output).fact).write(fact);
        core::ptr::addr_of_mut!((*output).handoff_digest).write(handoff_digest);
        core::ptr::addr_of_mut!((*output).memory_control_fact).write(memory_control_fact);
        core::ptr::addr_of_mut!((*output).memory_control_digest).write(memory_control_digest);
        core::ptr::addr_of_mut!((*output).readiness).write(readiness);
        Ok(())
    }

    /// MM registry 已成为 sole owner、materializer 已 Retired、handoff 已 Committed 后的
    /// 不可失败 ledger 半段。Ready bit 是最后一个 externally observable mutation。
    pub(crate) fn commit_mm_handoff_ready_into<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        plan: &mut PreparedBootMmReady<THREADS>,
        fact: BootMemoryHandoffCommitFact,
        memory_control_fact: ActiveMemoryControlFact,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
        output: &mut core::mem::MaybeUninit<
            BootGenerationWaitCommit<BootGenerationHealth, THREADS>,
        >,
    ) {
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
        assert_eq!(plan.readiness.transition_sequence, self.transition_sequence);
        self.mm_handoff_fact = Some(fact);
        self.mm_handoff_digest = plan.handoff_digest;
        self.mm_memory_control_fact = Some(memory_control_fact);
        self.mm_memory_control_digest = plan.memory_control_digest;
        self.ready_contract_digests[plan.root_index as usize] = fact.ready_contract_digest();
        self.ready_mask |= bit;
        self.bump_transition();
        waits.commit_publish_readiness_batch_in_place(&mut plan.waits);
        // SAFETY: the caller-owned slot is uninitialized and is written exactly once in this
        // infallible tail. The prepared WaitCore token above owns the exact wake projection, so
        // only its already-initialized WakeBatch is copied into the final output field.
        let output = output.as_mut_ptr();
        unsafe {
            core::ptr::addr_of_mut!((*output).wakes).write(*plan.waits.wakes());
            core::ptr::addr_of_mut!((*output).value).write(BootGenerationHealth {
                generation: fact.generation(),
                started_mask: self.started_mask,
                ready_mask: self.ready_mask,
                unhealthy: self.unhealthy,
            });
        }
    }

    /// Lost-result recovery observes only the exact committed fact; it never re-enters the
    /// materializer or asks SYSTEM MM to import the snapshot a second time.
    pub(crate) fn observe_mm_handoff_ready(
        &self,
        fact: BootMemoryHandoffCommitFact,
        memory_control_fact: ActiveMemoryControlFact,
    ) -> Result<BootGenerationHealth, BootGenerationLedgerError> {
        self.require_phase(BootGenerationPhase::Active)?;
        let blueprint = self
            .blueprint
            .as_ref()
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        let generation = self
            .generation
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        self.validate_mm_handoff_ready_facts(blueprint, generation, fact, memory_control_fact)
            .map_err(|_| BootGenerationLedgerError::InvalidReadyReceipt)?;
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
        let expected_ready_contract_digest = self
            .blueprint
            .expect("phase has blueprint")
            .root(index)
            .ok_or(BootGenerationLedgerError::InvalidReadyReceipt)?
            .ready_contract_digest;
        if receipt.ready_contract_digest != expected_ready_contract_digest {
            return Err(BootGenerationLedgerError::InvalidReadyReceipt);
        }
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
        self.require_current_root_available(index)
            .map_err(|_| BootGenerationLedgerError::InvalidReadyReceipt)?;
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
                == Some(BootGenerationFirstFailure::Root {
                    root_index: receipt.root_index,
                    reason: BootGenerationUnhealthyReason::RootReadyFailed,
                })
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
        let (events, event_count) = readiness.publish_wait_events();
        let prepared = waits
            .preflight_wait_event_batch::<MAX_BOOT_ROOTS>(&events[..event_count])
            .map_err(BootGenerationLedgerError::WaitAuthorityRejected)?;
        self.ready_failure_facts[index] = Some(receipt);
        self.unhealthy = Some(BootGenerationFirstFailure::Root {
            root_index: receipt.root_index,
            reason: BootGenerationUnhealthyReason::RootReadyFailed,
        });
        self.phase = BootGenerationPhase::Unhealthy;
        let wakes = waits.commit_wait_event_batch(prepared);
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
            self.unhealthy = Some(BootGenerationFirstFailure::Root {
                root_index: index as u32,
                reason,
            });
            self.phase = BootGenerationPhase::Unhealthy;
            let (events, event_count) = readiness.publish_wait_events();
            let prepared = waits
                .preflight_wait_event_batch::<MAX_BOOT_ROOTS>(&events[..event_count])
                .map_err(BootGenerationLedgerError::WaitAuthorityRejected)?;
            waits.commit_wait_event_batch(prepared)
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
            || source_rollback.m1_local_source() != source.m1_local_source()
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

    /// Effect-free bridge from the exact retired materializer journal into the ledger's terminal
    /// rollback identity.  InventoryBound is the only phase with no remaining local root/capacity
    /// ownership and no started SYSTEM root; every other phase must finish its typed cleanup (or
    /// published D90) before it can reach this gate.
    pub(crate) fn bind_retired_materializer_rollback(
        &self,
        receipt: BootMaterializerRollbackReceipt,
    ) -> Result<BootGenerationRollbackReceipt, BootGenerationLedgerError> {
        self.require_phase(BootGenerationPhase::InventoryBound)?;
        let rollback = receipt
            .into_generation_rollback()
            .ok_or(BootGenerationLedgerError::InvalidRollbackReceipt)?;
        self.validate_rollback_receipt(rollback)?;
        Ok(rollback)
    }

    fn validate_rollback_receipt(
        &self,
        receipt: BootGenerationRollbackReceipt,
    ) -> Result<(), BootGenerationLedgerError> {
        self.require_phase(BootGenerationPhase::InventoryBound)?;
        let blueprint = self.blueprint.expect("phase has blueprint");
        let expected_source_epoch = self
            .source_lease
            .map(|source| source.source_lease_epoch())
            .expect("materialization phase has source provenance");
        if receipt.generation != self.generation.expect("phase has generation")
            || receipt.bundle_digest != blueprint.bundle_digest
            || receipt.source_lease_epoch != expected_source_epoch
            || receipt.m1_local_source
                != self
                    .source_lease
                    .expect("phase has source")
                    .m1_local_source()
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

    /// Validate the complete published health projection before admitting another ordinary root
    /// termination.  This is deliberately effect-free: it binds every retained termination and
    /// ReadyFailed receipt to its materialized root, then proves the first unhealthy cause from
    /// the exact root fact instead of trusting the summary tuple alone.
    fn validate_published_health_consistency(&self) -> Result<(), BootGenerationLedgerError> {
        let blueprint = self
            .blueprint
            .as_ref()
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        let generation = self
            .generation
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        self.validate_published_health_header(blueprint)?;
        self.validate_published_root_consistency(blueprint, generation)?;
        self.validate_published_pm_consistency(blueprint, generation)?;
        self.validate_retained_mm_consistency(blueprint)?;
        self.validate_published_mm_exact_consistency(blueprint, generation)?;
        self.validate_published_first_cause(blueprint, generation)
    }

    #[inline(never)]
    fn validate_published_health_header(
        &self,
        blueprint: &BootGenerationBlueprint,
    ) -> Result<(), BootGenerationLedgerError> {
        if !matches!(
            self.phase,
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ) {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        if blueprint.root_count == 0 || blueprint.root_count as usize > MAX_BOOT_ROOTS {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let source_lease = self
            .source_lease
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
        if source_lease.bundle_digest() != blueprint.bundle_digest
            || source_lease.boot_attempt() != blueprint.boot_attempt
            || source_lease.physical_slot_generation() != blueprint.physical_slot_generation
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let root_count = blueprint.root_count as usize;
        if blueprint.pm_root_index >= blueprint.root_count
            || blueprint.mm_root_index >= blueprint.root_count
            || blueprint.pm_root_index == blueprint.mm_root_index
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let canonical_mask = all_roots_mask(blueprint.root_count);
        if self.started_mask & !canonical_mask != 0
            || self.ready_mask & !canonical_mask != 0
            || self.ready_mask & !self.started_mask != 0
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }

        if self.phase == BootGenerationPhase::Active {
            if self.unhealthy.is_some()
                || (0..root_count).any(|index| {
                    blueprint.root_is_foundation(index as u32)
                        && (self.root_termination_facts[index].is_some()
                            || self.ready_failure_facts[index].is_some())
                })
            {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
        } else {
            let Some(first_failure) = self.unhealthy else {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            };
            if matches!(
                first_failure,
                BootGenerationFirstFailure::Root { root_index, .. }
                    if root_index as usize >= root_count
            ) {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
        }

        let pm_start_failed_special = self.phase == BootGenerationPhase::Unhealthy
            && self.unhealthy
                == Some(BootGenerationFirstFailure::Root {
                    root_index: blueprint.pm_root_index,
                    reason: BootGenerationUnhealthyReason::RootStartFailed,
                })
            && self.started_mask == 0
            && self.ready_mask == 0
            && self.pm_handoff.is_none();
        if pm_start_failed_special {
            let mut any_non_pm_wait_source = false;
            let mut missing_non_pm_wait_source = false;
            for index in 0..root_count {
                if index == blueprint.pm_root_index as usize {
                    continue;
                }
                if self.start_permit_wait_sources[index].is_some() {
                    any_non_pm_wait_source = true;
                } else {
                    missing_non_pm_wait_source = true;
                }
            }
            if any_non_pm_wait_source && missing_non_pm_wait_source {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
        }
        Ok(())
    }

    #[inline(never)]
    fn validate_published_root_consistency(
        &self,
        blueprint: &BootGenerationBlueprint,
        generation: BootGenerationId,
    ) -> Result<(), BootGenerationLedgerError> {
        let source_lease = self
            .source_lease
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
        let root_count = blueprint.root_count as usize;
        let canonical_mask = all_roots_mask(blueprint.root_count);
        let pm_start_failed_special = self.phase == BootGenerationPhase::Unhealthy
            && self.unhealthy
                == Some(BootGenerationFirstFailure::Root {
                    root_index: blueprint.pm_root_index,
                    reason: BootGenerationUnhealthyReason::RootStartFailed,
                })
            && self.started_mask == 0
            && self.ready_mask == 0
            && self.pm_handoff.is_none();

        for index in 0..MAX_BOOT_ROOTS {
            let root = self.roots[index];
            let termination = self.root_termination_facts[index];
            let receipt = self.ready_failure_facts[index];
            if index >= root_count {
                if root.is_some()
                    || self.root_view_journal[index].is_some()
                    || self.root_view_identities[index].is_some()
                    || termination.is_some()
                    || receipt.is_some()
                    || self.started_mask & (1u16 << index) != 0
                    || self.ready_mask & (1u16 << index) != 0
                    || self.start_sequences[index] != 0
                    || self.start_lifecycle_epochs[index].is_some()
                    || !digest_is_zero(&self.ready_contract_digests[index])
                    || self.start_permit_wait_sources[index].is_some()
                    || self.root_address_space_closure_facts[index].is_some()
                    || self.retained_unpublished_root_identities[index].is_some()
                    || self.root_completion_records[index].is_some()
                    || self.root_completion_acknowledged[index]
                {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
                continue;
            }
            let Some(root) = root else {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            };
            let root_blueprint = blueprint
                .root(index)
                .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
            if root.generation != generation
                || root.root_index as usize != index
                || root.role != root_blueprint.role
                || root.root_input_digest != boot_root_input_digest(root_blueprint)
                || root.bundle_digest != blueprint.bundle_digest
                || root.source_lease_epoch == 0
                || root.source_lease_epoch != source_lease.source_lease_epoch()
                || root_blueprint.dependency_mask & !canonical_mask != 0
            {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
            let started = self.started_mask & (1u16 << index) != 0;
            let identity = self.root_view_identities[index]
                .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
            let expected_pager = InitialPagerMode::BootWired {
                generation,
                role: root_blueprint.role,
            };
            if identity.address_space != root.address_space
                || identity.pager_mode != expected_pager
                || identity.digest == [0; 32]
                || identity.count == 0
                || identity.count as usize > MAX_LAYOUT_MAPPINGS
            {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
            if started {
                if self.root_view_journal[index].is_some() {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
            } else if let Some(termination) = termination {
                if termination.cause == TerminationCause::StartFailed {
                    if let Some(journal) = self.root_view_journal[index].as_ref() {
                        let RootViewJournalEntry::RolledBack(fact) = journal else {
                            return Err(BootGenerationLedgerError::InvalidFailureFact);
                        };
                        if fact.address_space() != identity.address_space
                            || fact.pager_mode() != identity.pager_mode
                            || fact.lease_digest() != identity.digest
                            || fact.lease_count() != identity.count
                            || termination.exit
                                != ExitOperationId::new(root.prepared_lifecycle_epoch.raw())
                                    .ok_or(BootGenerationLedgerError::InvalidFailureFact)?
                        {
                            return Err(BootGenerationLedgerError::InvalidFailureFact);
                        }
                    }
                } else if self.root_view_journal[index].is_some() {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
            } else {
                let lease = self.root_view_journal[index]
                    .as_ref()
                    .and_then(RootViewJournalEntry::unpublished)
                    .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
                if lease.address_space() != identity.address_space
                    || lease.pager_mode() != identity.pager_mode
                    || lease.digest() != identity.digest
                    || lease.count() != identity.count
                {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
            }
            if index == blueprint.pm_root_index as usize {
                if self.start_permit_wait_sources[index].is_some() {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
            } else if !pm_start_failed_special && self.start_permit_wait_sources[index].is_none() {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
            if started {
                if self.start_sequences[index] == 0
                    || self.start_lifecycle_epochs[index] != Some(root.prepared_lifecycle_epoch)
                {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
            } else if self.start_sequences[index] != 0
                || self.start_lifecycle_epochs[index].is_some()
            {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
            if self.ready_mask & (1u16 << index) != 0 {
                if digest_is_zero(&root_blueprint.ready_contract_digest)
                    || self.ready_contract_digests[index] != root_blueprint.ready_contract_digest
                {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
            } else if !digest_is_zero(&self.ready_contract_digests[index]) {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
            if index != blueprint.pm_root_index as usize
                && started
                && root_blueprint.dependency_mask & !self.ready_mask != 0
            {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
            if let Some(termination) = termination {
                let expected_epoch = if started {
                    self.start_lifecycle_epochs[index]
                        .ok_or(BootGenerationLedgerError::InvalidFailureFact)?
                } else {
                    root.prepared_lifecycle_epoch
                };
                if (termination.cause == TerminationCause::StartFailed && started)
                    || (termination.cause != TerminationCause::StartFailed && !started)
                {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
                if termination.process != root.process
                    || termination.lifecycle_epoch != expected_epoch
                    || termination.address_space != Some(root.address_space)
                    || termination.context != Some(root.expected_context)
                {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
                if termination.cause == TerminationCause::InitializationFailed && receipt.is_none()
                {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
            } else if receipt.is_some() {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
            if let Some(receipt) = receipt {
                if termination.is_none()
                    || receipt.generation != generation
                    || receipt.root_index as usize != index
                    || receipt.process != root.process
                    || receipt.start_commit_sequence != self.start_sequences[index]
                    || digest_is_zero(&receipt.failure_digest)
                    || self.started_mask & (1u16 << index) == 0
                    || self.ready_mask & (1u16 << index) != 0
                    || termination
                        .is_none_or(|fact| fact.cause != TerminationCause::InitializationFailed)
                {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
            }
        }
        Ok(())
    }

    #[inline(never)]
    fn validate_published_pm_consistency(
        &self,
        blueprint: &BootGenerationBlueprint,
        generation: BootGenerationId,
    ) -> Result<(), BootGenerationLedgerError> {
        let pm_index = blueprint.pm_root_index as usize;
        let pm_bit = 1u16 << blueprint.pm_root_index;
        let pm_root = self.roots[pm_index].ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
        let pm_termination = self.root_termination_facts[pm_index];
        let pm_start_failed = self.phase == BootGenerationPhase::Unhealthy
            && self.unhealthy
                == Some(BootGenerationFirstFailure::Root {
                    root_index: blueprint.pm_root_index,
                    reason: BootGenerationUnhealthyReason::RootStartFailed,
                })
            && self.started_mask == 0
            && self.ready_mask == 0
            && self.pm_handoff.is_none()
            && self.ready_failure_facts[pm_index].is_none()
            && pm_termination.is_some_and(|termination| {
                termination.process == pm_root.process
                    && termination.lifecycle_epoch == pm_root.prepared_lifecycle_epoch
                    && termination.address_space == Some(pm_root.address_space)
                    && termination.context == Some(pm_root.expected_context)
                    && termination.cause == TerminationCause::StartFailed
            });
        if pm_start_failed {
            if self.root_termination_facts[pm_index].is_none()
                || self.root_termination_facts[pm_index + 1..]
                    .iter()
                    .any(Option::is_some)
                || self.root_termination_facts[..pm_index]
                    .iter()
                    .any(Option::is_some)
            {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
            return Ok(());
        }

        if self.started_mask & pm_bit == 0 {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let handoff = self
            .pm_handoff
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
        let expected_permit_mask = all_roots_mask(blueprint.root_count) & !pm_bit;
        if handoff.generation != generation
            || handoff.bundle_digest != blueprint.bundle_digest
            || handoff.pm_process != pm_root.process
            || handoff.pm_initial_table != pm_root.initial_handle_table
            || handoff.pinned_permit_mask != expected_permit_mask
            || handoff.handoff_digest
                != boot_pm_handoff_digest(
                    generation,
                    blueprint.bundle_digest,
                    pm_root.process,
                    pm_root.initial_handle_table,
                    expected_permit_mask,
                    &self.roots,
                    blueprint.root_count,
                    blueprint.pm_root_index,
                )
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        Ok(())
    }

    #[inline(never)]
    fn validate_retained_mm_consistency(
        &self,
        blueprint: &BootGenerationBlueprint,
    ) -> Result<(), BootGenerationLedgerError> {
        let mm_index = blueprint.mm_root_index as usize;
        let mm_bit = 1u16 << blueprint.mm_root_index;
        let started = self.started_mask & mm_bit != 0;
        let ready = self.ready_mask & mm_bit != 0;
        let termination = self.root_termination_facts[mm_index];
        if self.ready_failure_facts[mm_index].is_some() {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        if !started || !ready {
            if self.mm_handoff_fact.is_some()
                || !digest_is_zero(&self.mm_handoff_digest)
                || self.mm_memory_control_fact.is_some()
                || !digest_is_zero(&self.mm_memory_control_digest)
            {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
            if !started && self.mm_initialization_diagnostic.is_some() {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
            if started
                && termination.is_some_and(|fact| {
                    self.phase != BootGenerationPhase::Unhealthy
                        || matches!(
                            fact.cause,
                            TerminationCause::StartFailed | TerminationCause::InitializationFailed
                        )
                })
            {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
            if !started
                && termination.is_some_and(|fact| fact.cause != TerminationCause::StartFailed)
            {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
        }
        Ok(())
    }

    #[inline(never)]
    fn validate_published_mm_exact_consistency(
        &self,
        blueprint: &BootGenerationBlueprint,
        generation: BootGenerationId,
    ) -> Result<(), BootGenerationLedgerError> {
        let index = blueprint.mm_root_index as usize;
        let bit = 1u16 << blueprint.mm_root_index;
        if self.started_mask & bit == 0 || self.ready_mask & bit == 0 {
            return Ok(());
        }
        let fact = self
            .mm_handoff_fact
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
        let memory_control = self
            .mm_memory_control_fact
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
        self.validate_mm_handoff_ready_facts(blueprint, generation, fact, memory_control)?;
        let termination = self.root_termination_facts[index];
        if termination.is_some_and(|fact| {
            matches!(
                fact.cause,
                TerminationCause::StartFailed | TerminationCause::InitializationFailed
            )
        }) {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        if fact.generation() != generation {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        Ok(())
    }

    #[inline(never)]
    fn validate_mm_handoff_ready_facts(
        &self,
        blueprint: &BootGenerationBlueprint,
        generation: BootGenerationId,
        fact: BootMemoryHandoffCommitFact,
        memory_control: ActiveMemoryControlFact,
    ) -> Result<(), BootGenerationLedgerError> {
        let root_index = blueprint.mm_root_index;
        let index = root_index as usize;
        let root = self.roots[index].ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
        let root_blueprint = blueprint
            .root(index)
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
        let bit = 1u16 << root_index;
        let start = fact.start();
        if self.mm_handoff_fact != Some(fact)
            || self.mm_handoff_digest != boot_mm_handoff_digest(root_index, fact)
            || self.mm_memory_control_fact != Some(memory_control)
            || self.mm_memory_control_digest != boot_mm_memory_control_digest(memory_control)
            || self.ready_mask & bit == 0
            || fact.generation() != generation
            || fact.mm_role() != root_blueprint.role
            || fact.mm_process() != root.process
            || fact.prepared_lifecycle_epoch() != root.prepared_lifecycle_epoch
            || fact.initial_handle_table() != root.initial_handle_table
            || start.process != root.process
            || start.thread != root.thread
            || start.launch != root.launch_operation
            || self.start_lifecycle_epochs[index] != Some(start.lifecycle_epoch)
            || start.address_space != root.address_space
            || start.context != root.expected_context
            || start.initial_layout_seal_digest != root.final_layout_digest
            || start.abi_revision != KERNEL_ABI_REVISION
            || start.issuer != (PermitIssuer::BootServiceSet { generation })
            || start.start_commit_sequence == 0
            || self.start_sequences[index] != start.start_commit_sequence
            || fact.ready_contract_digest() != root_blueprint.ready_contract_digest
            || digest_is_zero(&fact.registry_snapshot_digest())
            || digest_is_zero(&fact.transfer_digest())
            || digest_is_zero(&fact.import_operation_digest())
            || digest_is_zero(&fact.ready_contract_digest())
            || memory_control.object().kind != HandleType::MemoryControl
            || memory_control.generation() != generation
            || memory_control.root_index() != root_index
            || memory_control.mm_role() != fact.mm_role()
            || memory_control.start() != start
            || memory_control.initial_handle_table() != fact.initial_handle_table()
            || memory_control.registry_digest() != fact.registry_snapshot_digest()
            || memory_control.control_epoch() == 0
            || self.ready_contract_digests[index] != root_blueprint.ready_contract_digest
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        Ok(())
    }

    #[inline(never)]
    fn validate_published_first_cause(
        &self,
        blueprint: &BootGenerationBlueprint,
        generation: BootGenerationId,
    ) -> Result<(), BootGenerationLedgerError> {
        let first_cause = match self.phase {
            BootGenerationPhase::Active => return Ok(()),
            BootGenerationPhase::Unhealthy => self
                .unhealthy
                .ok_or(BootGenerationLedgerError::InvalidFailureFact)?,
            _ => return Err(BootGenerationLedgerError::WrongPhase),
        };
        let (first_index, first_reason) = match first_cause {
            BootGenerationFirstFailure::Root { root_index, reason } => {
                if !blueprint.root_is_foundation(root_index) {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
                (root_index as usize, reason)
            }
            BootGenerationFirstFailure::AuditCapacity(fact) => {
                if fact.generation() != generation
                    || fact.capacity() == 0
                    || fact
                        .acknowledged_cut()
                        .checked_add(fact.capacity())
                        .and_then(|cut| cut.checked_add(1))
                        != Some(fact.attempted_sequence())
                {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
                return Ok(());
            }
        };
        let first_root = self.root_termination_facts[first_index]
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
        match first_reason {
            BootGenerationUnhealthyReason::RootStartFailed => {
                if first_root.cause != TerminationCause::StartFailed {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
            }
            BootGenerationUnhealthyReason::RootReadyFailed => {
                let receipt = self.ready_failure_facts[first_index]
                    .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
                if first_root.cause != TerminationCause::InitializationFailed
                    || receipt.root_index as usize != first_index
                    || receipt.process != first_root.process
                    || receipt.generation != generation
                    || receipt.start_commit_sequence != self.start_sequences[first_index]
                {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
            }
            BootGenerationUnhealthyReason::RootLost => {
                if first_index == blueprint.pm_root_index as usize
                    || matches!(
                        first_root.cause,
                        TerminationCause::StartFailed | TerminationCause::InitializationFailed
                    )
                {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
            }
            BootGenerationUnhealthyReason::PmLost => {
                if first_index != blueprint.pm_root_index as usize
                    || matches!(
                        first_root.cause,
                        TerminationCause::StartFailed | TerminationCause::InitializationFailed
                    )
                {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
            }
        }
        Ok(())
    }

    /// Gate-1's only accepted PM StartCommit failure.  This is deliberately a read-only
    /// classification over the ledger's canonical PM root index, not a generic unhealthy
    /// predicate: a child failure or a published PM must never enter the unpublished normalizer.
    pub(crate) fn is_exact_pm_start_failed(&self) -> bool {
        let Some(blueprint) = self.blueprint else {
            return false;
        };
        self.phase == BootGenerationPhase::Unhealthy
            && self.started_mask == 0
            && self.ready_mask == 0
            && matches!(
                self.unhealthy,
                Some(BootGenerationFirstFailure::Root { root_index, reason: BootGenerationUnhealthyReason::RootStartFailed })
                    if root_index == blueprint.pm_root_index
            )
    }

    /// Rebind the one terminal SYSTEM MM StartCommit failure to the still-live PM.  This is a
    /// read-only one-shot reply proof, not a permission to dispatch further calls while the
    /// generation is Unhealthy.
    pub(crate) fn exact_mm_start_failed_reply_facts(
        &self,
        pm_start: StartFact,
    ) -> Result<
        (
            BootRootMaterializationReceipt,
            BootRootMaterializationReceipt,
            TerminationFact,
        ),
        KernelStatus,
    > {
        let blueprint = self.blueprint.ok_or(KernelStatus::WrongState)?;
        let generation = self.generation.ok_or(KernelStatus::WrongState)?;
        let pm_index = blueprint.pm_root_index as usize;
        let mm_index = blueprint.mm_root_index as usize;
        let pm_bit = 1u16 << pm_index;
        if self.phase != BootGenerationPhase::Unhealthy
            || self.started_mask != pm_bit
            || self.ready_mask != pm_bit
            || self.unhealthy
                != Some(BootGenerationFirstFailure::Root {
                    root_index: blueprint.mm_root_index,
                    reason: BootGenerationUnhealthyReason::RootStartFailed,
                })
            || self.pending_source_release().is_some()
            || self.root_termination_facts[pm_index].is_some()
        {
            return Err(KernelStatus::WrongState);
        }
        let pm = self.roots[pm_index].ok_or(KernelStatus::StalePermit)?;
        let mm = self.roots[mm_index].ok_or(KernelStatus::StalePermit)?;
        let pm_plan = self
            .preflight_root(generation, blueprint.pm_root_index)
            .map_err(|_| KernelStatus::StalePermit)?;
        if !matches_start_fact(pm_plan, pm_start)
            || self.start_sequences[pm_index] != pm_start.start_commit_sequence
            || self.start_lifecycle_epochs[pm_index] != Some(pm_start.lifecycle_epoch)
        {
            return Err(KernelStatus::StalePermit);
        }
        let termination = self.root_termination_facts[mm_index].ok_or(KernelStatus::StalePermit)?;
        let expected_exit =
            crate::lifecycle::ExitOperationId::new(mm.prepared_lifecycle_epoch().raw())
                .ok_or(KernelStatus::StalePermit)?;
        if termination.process != mm.process()
            || termination.exit != expected_exit
            || termination.cause != crate::lifecycle::TerminationCause::StartFailed
            || termination.actor != crate::lifecycle::TerminationActor::Kernel
            || termination.lifecycle_epoch != mm.prepared_lifecycle_epoch()
            || termination.address_space != Some(mm.address_space())
            || termination.context != Some(mm.expected_context())
            || termination.attachment_count != 0
            || termination.attachments.iter().any(Option::is_some)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok((pm, mm, termination))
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

    /// Observe only the resident-root termination bit.  Formal terminal admission uses this
    /// narrow shape selector so it does not copy the attachment-bearing `TerminationFact` merely
    /// to choose the fresh versus replay direct-output producer.
    pub(crate) fn root_has_termination_fact(
        &self,
        process: ObjectRef,
    ) -> Result<bool, BootGenerationLedgerError> {
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        let root_index = self
            .roots
            .iter()
            .take(blueprint.root_count as usize)
            .position(|root| root.is_some_and(|root| root.process == process))
            .ok_or(BootGenerationLedgerError::UnknownRootProcess)?;
        Ok(self.root_termination_facts[root_index].is_some())
    }

    /// Resolve whether an exact resident root is the generation PM or SYSTEM MM root.
    ///
    /// This is intentionally a provenance-only pair of booleans rather than a caller-visible role
    /// authority.  Teardown callers use it to prevent an ordinary-root transaction from claiming
    /// either special root; the PM/MM materializer composites remain the only owners of those
    /// wider closures.  Unlike `active_runtime_generation`, this admits `Unhealthy` so an exact
    /// later-root failure or retry cannot be hidden by the first D90 failure.
    /// Read the approved failure classification for one exact retained root identity.
    pub(crate) fn root_is_foundation(&self, process: ObjectRef) -> Result<bool, KernelStatus> {
        let blueprint = self.blueprint.as_ref().ok_or(KernelStatus::WrongState)?;
        let index = self
            .roots
            .iter()
            .take(blueprint.root_count as usize)
            .position(|root| root.as_ref().is_some_and(|root| root.process == process))
            .ok_or(KernelStatus::OperationDenied)?;
        Ok(blueprint.root_is_foundation(index as u32))
    }

    pub(crate) fn root_is_pm_or_mm(
        &self,
        process: ObjectRef,
    ) -> Result<(bool, bool), KernelStatus> {
        if !matches!(
            self.phase,
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ) {
            return Err(KernelStatus::WrongState);
        }
        if process.kind != HandleType::Process || process.generation == 0 {
            return Err(KernelStatus::WrongHandleType);
        }
        let generation = self.generation.ok_or(KernelStatus::WrongState)?;
        let blueprint = self.blueprint.as_ref().ok_or(KernelStatus::StalePermit)?;
        if blueprint.root_count == 0
            || blueprint.root_count > MAX_BOOT_ROOTS as u32
            || blueprint.pm_root_index >= blueprint.root_count
            || blueprint.mm_root_index >= blueprint.root_count
        {
            return Err(KernelStatus::StalePermit);
        }
        let root_index = self
            .roots
            .iter()
            .take(blueprint.root_count as usize)
            .position(|root| root.as_ref().is_some_and(|root| root.process == process))
            .ok_or(KernelStatus::OperationDenied)?;
        let root = self.roots[root_index]
            .as_ref()
            .ok_or(KernelStatus::StalePermit)?;
        if root.generation() != generation
            || root.root_index() as usize != root_index
            || root.process() != process
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok((
            root_index as u32 == blueprint.pm_root_index,
            root_index as u32 == blueprint.mm_root_index,
        ))
    }

    /// Observe exact membership in the resident root set without requiring an Active phase.
    /// Membership is kept separate from role classification so a root whose lifecycle fact has
    /// drifted cannot be downgraded to an ordinary process merely because its termination fact is
    /// absent.
    pub(crate) fn root_membership(&self, process: ObjectRef) -> Result<bool, KernelStatus> {
        if process.kind != HandleType::Process || process.generation == 0 {
            return Err(KernelStatus::WrongHandleType);
        }
        let Some(blueprint) = self.blueprint else {
            return Ok(false);
        };
        if blueprint.root_count == 0 || blueprint.root_count > MAX_BOOT_ROOTS as u32 {
            return Err(KernelStatus::StalePermit);
        }
        Ok(self
            .roots
            .iter()
            .take(blueprint.root_count as usize)
            .any(|root| root.is_some_and(|root| root.process == process)))
    }

    /// Validate the exact BootRoot subject carried by a lifecycle fact against the resident root
    /// receipt.  This is provenance only: it mints no role and deliberately admits Unhealthy for
    /// post-first-cause teardown/retry.
    pub(crate) fn validate_root_subject(
        &self,
        process: ObjectRef,
        subject: ExecutionSubject,
    ) -> Result<(), KernelStatus> {
        let ExecutionSubject::BootRoot { generation, role } = subject else {
            return Err(KernelStatus::OperationDenied);
        };
        if !matches!(
            self.phase,
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ) {
            return Err(KernelStatus::WrongState);
        }
        if process.kind != HandleType::Process || process.generation == 0 {
            return Err(KernelStatus::WrongHandleType);
        }
        let ledger_generation = self.generation.ok_or(KernelStatus::WrongState)?;
        if generation != ledger_generation {
            return Err(KernelStatus::StalePermit);
        }
        let blueprint = self.blueprint.ok_or(KernelStatus::StalePermit)?;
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
        if root.generation() != ledger_generation
            || root.root_index() as usize != root_index
            || root.process() != process
            || root.role() != root_blueprint.role
            || role != root_blueprint.role
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// Validate a live BootRoot StartFact, including the exact role, issuer, root receipt and
    /// started bit.  A BootRoot-shaped fact that drifts in any of these fields is rejected rather
    /// than being reclassified as an ordinary process.
    pub(crate) fn validate_root_start(&self, start: StartFact) -> Result<(), KernelStatus> {
        let process = start.process;
        if process.kind != HandleType::Process || process.generation == 0 {
            return Err(KernelStatus::WrongHandleType);
        }
        let (generation, role) = match start.context.subject {
            ExecutionSubject::BootRoot { generation, role } => (generation, role),
            ExecutionSubject::User(_) | ExecutionSubject::System { .. } => {
                return Err(KernelStatus::OperationDenied)
            }
        };
        let issuer_generation = match start.issuer {
            PermitIssuer::BootServiceSet { generation } => generation,
            PermitIssuer::Assembler { .. } => return Err(KernelStatus::OperationDenied),
        };
        let ledger_generation = self.generation.ok_or(KernelStatus::WrongState)?;
        if generation != ledger_generation || issuer_generation != ledger_generation {
            return Err(KernelStatus::StalePermit);
        }
        if start.context.process != process {
            return Err(KernelStatus::StalePermit);
        }
        self.validate_root_subject(process, start.context.subject)?;
        let blueprint = self.blueprint.ok_or(KernelStatus::StalePermit)?;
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
            || root.role() != role
            || root.thread() != start.thread
            || root.address_space() != start.address_space
            || root.expected_context() != start.context
            || root.prepared_lifecycle_epoch() != start.lifecycle_epoch
            || root.generation() != ledger_generation
            || root.root_index() as usize != root_index
            || root_blueprint.role != role
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    pub(crate) fn root_address_space_closure_fact(
        &self,
        root_index: usize,
    ) -> Result<Option<AddressSpaceClosureFact>, BootGenerationLedgerError> {
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        if root_index >= blueprint.root_count as usize {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        Ok(self.root_address_space_closure_facts[root_index])
    }

    /// Observe completed roots from the original retained records, after the owner has joined
    /// lifecycle completion and its acknowledgement. Old Process/AddressSpace slots may already
    /// belong to another generation; no live object lookup is part of this observation.
    /// This mask does not admit reclaim: callers retain their original generation/D90 gates.
    pub(crate) fn completed_root_mask(&self) -> Result<u16, KernelStatus> {
        let count = self
            .known_root_mask()
            .map_err(|_| KernelStatus::StalePermit)?
            .count_ones() as usize;
        if self.root_completion_records[count..]
            .iter()
            .any(Option::is_some)
            || self.root_completion_acknowledged[count..]
                .iter()
                .any(|ack| *ack)
        {
            return Err(KernelStatus::StalePermit);
        }
        let mut mask = 0;
        for index in 0..count {
            let Some(completion) = self.root_completion_records[index] else {
                if self.root_completion_acknowledged[index] {
                    return Err(KernelStatus::StalePermit);
                }
                continue;
            };
            if completion.process
                != self.roots[index]
                    .ok_or(KernelStatus::StalePermit)?
                    .process()
                || self.root_termination_facts[index] != Some(completion.termination)
            {
                return Err(KernelStatus::StalePermit);
            }
            let acknowledged = if completion.termination.cause == TerminationCause::StartFailed {
                let root = self
                    .root_start_plan_for_unpublished_rollback(index)
                    .map_err(|_| KernelStatus::StalePermit)?;
                self.terminal_root_completion_acknowledged(root, completion)
            } else {
                self.published_root_completion_acknowledged(completion)
            }
            .map_err(|_| KernelStatus::StalePermit)?;
            if !acknowledged {
                return Err(KernelStatus::WrongState);
            }
            mask |= 1u16 << index;
        }
        Ok(mask)
    }

    #[cfg(test)]
    pub(crate) fn root_completion_record(
        &self,
        root_index: usize,
    ) -> Result<Option<CompletionRecord>, BootGenerationLedgerError> {
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        if root_index >= blueprint.root_count as usize {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        Ok(self.root_completion_records[root_index])
    }

    #[cfg(test)]
    pub(crate) fn root_completion_acknowledged(
        &self,
        root_index: usize,
    ) -> Result<bool, BootGenerationLedgerError> {
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        if root_index >= blueprint.root_count as usize {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        Ok(self.root_completion_acknowledged[root_index])
    }

    #[cfg(test)]
    pub(crate) fn force_unpublished_root_attempt_facts_for_test(
        &mut self,
        root_index: usize,
        termination: TerminationFact,
        closure: AddressSpaceClosureFact,
    ) -> Result<(), BootGenerationLedgerError> {
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        if root_index >= blueprint.root_count as usize {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        self.root_termination_facts[root_index] = Some(termination);
        self.root_address_space_closure_facts[root_index] = Some(closure);
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn clear_unpublished_root_attempt_facts_for_test(
        &mut self,
        root_index: usize,
    ) -> Result<(), BootGenerationLedgerError> {
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        if root_index >= blueprint.root_count as usize {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        self.root_termination_facts[root_index] = None;
        self.root_address_space_closure_facts[root_index] = None;
        Ok(())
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

    pub(crate) fn known_root_mask(&self) -> Result<u16, BootGenerationLedgerError> {
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        let root_count = blueprint.root_count as usize;
        if root_count == 0
            || root_count > MAX_BOOT_ROOTS
            || self.roots[..root_count].iter().any(Option::is_none)
            || self.roots[root_count..].iter().any(Option::is_some)
        {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        Ok(all_roots_mask(blueprint.root_count))
    }

    pub(crate) fn preflight_published_root_closure(
        &self,
        process: ObjectRef,
        exit: ExitOperationId,
        lifecycle_epoch: LifecycleEpoch,
        address_space: AddressSpaceId,
        initial_layout_seal_digest: [u8; 32],
        termination: TerminationFact,
    ) -> Result<PreparedPublishedRootClosure, BootGenerationLedgerError> {
        let Some(root_index) = self.published_root_index_for_termination(process, termination)?
        else {
            return Ok(PreparedPublishedRootClosure::OrdinaryProcess);
        };
        self.validate_published_boot_root_closure(
            root_index,
            process,
            exit,
            lifecycle_epoch,
            address_space,
            initial_layout_seal_digest,
            termination,
        )?;
        if self.root_address_space_closure_facts[root_index].is_some() {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        if self.root_completion_records[root_index].is_some()
            || self.root_completion_acknowledged[root_index]
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        Ok(PreparedPublishedRootClosure::BootRoot {
            root_index,
            termination,
            lifecycle_epoch,
            address_space,
            initial_layout_seal_digest,
        })
    }

    fn validate_published_completion_common(
        &self,
        completion: CompletionRecord,
    ) -> Result<(), BootGenerationLedgerError> {
        if completion.process != completion.termination.process
            || completion.exit != completion.termination.exit
            || completion.finalized.process != completion.process
            || completion.finalized.exit != completion.exit
            || u32::try_from(completion.finalized.handles_closed).ok()
                != Some(completion.handle_table_closure.closed_handle_count())
            || completion.handle_table_closure.process() != completion.process
            || completion.handle_table_closure.exit() != completion.exit
            || completion.ipc_closure.is_some_and(|closure| {
                closure.process() != completion.process || closure.exit() != completion.exit
            })
            || completion.device_closure.is_some_and(|receipt| {
                receipt.driver() != completion.process || receipt.exit() != completion.exit
            })
            || completion.address_space_closure.kind() != AddressSpaceClosureKind::PublishedD90
            || completion.address_space_closure.process() != completion.process
            || completion.address_space_closure.exit() != completion.exit
            || completion.address_space_closure.lifecycle_epoch()
                != completion.termination.lifecycle_epoch
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        Ok(())
    }

    /// Validate one complete published-root CompletionRecord against the already retained
    /// termination and address-space closure facts. This is observation only.
    pub(crate) fn validate_published_root_completion(
        &self,
        completion: CompletionRecord,
    ) -> Result<(), BootGenerationLedgerError> {
        self.validate_published_completion_common(completion)?;
        let address_space = completion
            .termination
            .address_space
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
        if completion.address_space_closure.address_space() != address_space {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let Some(root_index) =
            self.published_root_index_for_termination(completion.process, completion.termination)?
        else {
            return Ok(());
        };
        self.validate_published_boot_root_closure(
            root_index,
            completion.process,
            completion.exit,
            completion.termination.lifecycle_epoch,
            address_space,
            completion
                .address_space_closure
                .initial_layout_seal_digest(),
            completion.termination,
        )?;
        if self.root_address_space_closure_facts[root_index]
            != Some(completion.address_space_closure)
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        if self.root_completion_records[root_index] != Some(completion) {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        Ok(())
    }

    /// Idempotently retain the complete published-root CompletionRecord for an exact replay.
    pub(crate) fn ensure_published_root_completion(
        &mut self,
        completion: CompletionRecord,
    ) -> Result<(), BootGenerationLedgerError> {
        self.validate_published_completion_common(completion)?;
        let address_space = completion
            .termination
            .address_space
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
        if completion.address_space_closure.address_space() != address_space {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let Some(root_index) =
            self.published_root_index_for_termination(completion.process, completion.termination)?
        else {
            return Ok(());
        };
        self.validate_published_boot_root_closure(
            root_index,
            completion.process,
            completion.exit,
            completion.termination.lifecycle_epoch,
            address_space,
            completion
                .address_space_closure
                .initial_layout_seal_digest(),
            completion.termination,
        )?;
        if self.root_address_space_closure_facts[root_index]
            .is_some_and(|existing| existing != completion.address_space_closure)
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        match self.root_completion_records[root_index] {
            Some(existing) if existing != completion => {
                return Err(BootGenerationLedgerError::InvalidFailureFact)
            }
            Some(_) => {}
            None if self.root_completion_acknowledged[root_index] => {
                return Err(BootGenerationLedgerError::InvalidFailureFact)
            }
            None => {}
        }
        if self.root_address_space_closure_facts[root_index].is_none() {
            self.commit_published_root_address_space_closure(
                PreparedPublishedRootClosure::BootRoot {
                    root_index,
                    termination: completion.termination,
                    lifecycle_epoch: completion.termination.lifecycle_epoch,
                    address_space,
                    initial_layout_seal_digest: completion
                        .address_space_closure
                        .initial_layout_seal_digest(),
                },
                completion.address_space_closure,
            );
        }
        match self.root_completion_records[root_index] {
            Some(existing) if existing == completion => Ok(()),
            Some(_) => Err(BootGenerationLedgerError::InvalidFailureFact),
            None => {
                self.root_completion_records[root_index] = Some(completion);
                self.root_completion_acknowledged[root_index] = false;
                Ok(())
            }
        }
    }

    /// Borrow the one unpublished initial-view lease for an exact, not-yet-started BootRoot.
    /// This is an observation only; the lease remains owned by the ledger until the enclosing
    /// start/rollback composite reaches its infallible half.
    pub(crate) fn preflight_root_view_lease(
        &self,
        plan: BootRootStartPlan,
    ) -> Result<&UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>, BootGenerationLedgerError> {
        self.preflight_root_view_lease_with_phase(plan, RootViewLeaseAccess::ActiveOnly)
    }

    pub(crate) fn preflight_terminal_root_view_lease(
        &self,
        plan: BootRootStartPlan,
    ) -> Result<&UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>, BootGenerationLedgerError> {
        self.preflight_root_view_lease_with_phase(plan, RootViewLeaseAccess::TerminalCleanup)
    }

    fn preflight_root_view_lease_with_phase(
        &self,
        plan: BootRootStartPlan,
        access: RootViewLeaseAccess,
    ) -> Result<&UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>, BootGenerationLedgerError> {
        let generation = self
            .generation
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        let phase_ok = matches!(
            self.phase,
            BootGenerationPhase::SourceReleasePending
                | BootGenerationPhase::RootsMaterialized
                | BootGenerationPhase::PmHandoffSealed
                | BootGenerationPhase::Active
        ) || (access == RootViewLeaseAccess::TerminalCleanup
            && self.phase == BootGenerationPhase::Unhealthy);
        if plan.generation != generation || !phase_ok {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        let root_index = plan.root_index as usize;
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        if root_index >= blueprint.root_count as usize
            || self.started_mask & (1u16 << root_index) != 0
        {
            return Err(BootGenerationLedgerError::RootAlreadyStarted);
        }
        if self.root_termination_facts[root_index].is_some() {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let root = self.roots[root_index].ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
        if root.generation != plan.generation
            || root.root_index != plan.root_index
            || root.process != plan.expected_process
            || root.thread != plan.expected_thread
            || root.start_permit != plan.expected_permit
            || root.role != plan.expected_role
            || root.address_space != plan.expected_address_space
            || root.launch_authority != plan.expected_launch_authority
            || root.system_issuer != plan.expected_system_issuer
            || root.launch_operation != plan.expected_launch_operation
            || root.expected_context != plan.expected_context
            || root.prepared_lifecycle_epoch != plan.expected_lifecycle_epoch
            || root.final_layout_digest != plan.expected_initial_layout_seal_digest
            || root.initial_handle_table != plan.expected_initial_handle_table
        {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        let lease = self.root_view_journal[root_index]
            .as_ref()
            .and_then(RootViewJournalEntry::unpublished)
            .ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
        if lease.address_space() != plan.expected_address_space
            || lease.pager_mode()
                != (InitialPagerMode::BootWired {
                    generation: plan.generation,
                    role: plan.expected_role,
                })
        {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        Ok(lease)
    }

    /// Verify an exact root identity and report whether its linear unpublished-view lease is
    /// still resident.  Terminal PM cleanup uses this observation to distinguish a pending
    /// prepared root from an already-consumed StartFailed root without swallowing mismatches.
    pub(crate) fn root_view_lease_present(
        &self,
        plan: BootRootStartPlan,
    ) -> Result<bool, BootGenerationLedgerError> {
        let generation = self
            .generation
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        if plan.generation != generation {
            return Err(BootGenerationLedgerError::WrongGeneration);
        }
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        let root_index = plan.root_index as usize;
        if root_index >= blueprint.root_count as usize {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        let root = self.roots[root_index].ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
        if root.generation != plan.generation
            || root.root_index != plan.root_index
            || root.process != plan.expected_process
            || root.thread != plan.expected_thread
            || root.start_permit != plan.expected_permit
            || root.role != plan.expected_role
            || root.address_space != plan.expected_address_space
            || root.launch_authority != plan.expected_launch_authority
            || root.system_issuer != plan.expected_system_issuer
            || root.launch_operation != plan.expected_launch_operation
            || root.expected_context != plan.expected_context
            || root.prepared_lifecycle_epoch != plan.expected_lifecycle_epoch
            || root.final_layout_digest != plan.expected_initial_layout_seal_digest
            || root.initial_handle_table != plan.expected_initial_handle_table
        {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        match self.root_view_journal[root_index].as_ref() {
            Some(RootViewJournalEntry::Unpublished(_)) => Ok(true),
            Some(RootViewJournalEntry::RolledBack(_)) => {
                self.retained_terminal_root_fault_rollback(plan)?;
                Ok(false)
            }
            // Published roots and materializer-owned rollback both move their lease out.
            None => Ok(false),
        }
    }

    /// Consume the exact unpublished lease after the caller's complete effect-free preflight.
    /// Any mismatch is a kernel invariant failure; returning a recoverable error here would
    /// risk losing the only rollback authority.
    pub(crate) fn take_root_view_lease(
        &mut self,
        plan: BootRootStartPlan,
    ) -> UnpublishedViewLease<MAX_LAYOUT_MAPPINGS> {
        self.preflight_root_view_lease(plan)
            .expect("root view lease must be preflighted before consumption");
        self.root_view_journal[plan.root_index as usize]
            .take()
            .and_then(RootViewJournalEntry::into_unpublished)
            .expect("preflighted root view lease must remain uniquely owned")
    }

    pub(crate) fn take_terminal_root_view_lease(
        &mut self,
        plan: BootRootStartPlan,
    ) -> UnpublishedViewLease<MAX_LAYOUT_MAPPINGS> {
        self.preflight_terminal_root_view_lease(plan)
            .expect("terminal cleanup lease must be preflighted before consumption");
        self.root_view_journal[plan.root_index as usize]
            .take()
            .and_then(RootViewJournalEntry::into_unpublished)
            .expect("preflighted terminal cleanup lease must remain uniquely owned")
    }

    pub(crate) fn commit_terminal_root_fault_rollback<
        const THREADS: usize,
        const ADDRESS_SPACES: usize,
    >(
        &mut self,
        root: BootRootStartPlan,
        prepared: PreparedUnpublishedFaultRollback<MAX_LAYOUT_MAPPINGS>,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    ) {
        self.preflight_terminal_root_view_lease(root)
            .expect("terminal fault rollback requires the exact unpublished lease");
        let root_index = root.root_index as usize;
        let lease = self.root_view_journal[root_index]
            .take()
            .and_then(RootViewJournalEntry::into_unpublished)
            .expect("terminal fault rollback lease must remain uniquely owned");
        let fact = fault
            .commit_unpublished_fault_rollback(lease, prepared)
            .expect("terminal fault rollback preflight must remain exact");
        self.root_view_journal[root_index] = Some(RootViewJournalEntry::RolledBack(fact));
    }

    pub(crate) fn retained_terminal_root_fault_rollback(
        &self,
        root: BootRootStartPlan,
    ) -> Result<UnpublishedFaultRollbackFact<MAX_LAYOUT_MAPPINGS>, BootGenerationLedgerError> {
        let generation = self
            .generation
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        let root_index = root.root_index as usize;
        if root.generation != generation
            || root_index >= blueprint.root_count as usize
            || self.started_mask & (1u16 << root.root_index) != 0
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let mut canonical = self.preflight_root(generation, root.root_index)?;
        // This observes retained history after the terminal transaction. Its sequence and
        // WaitSource may already have advanced/closed; neither authorizes a new effect here.
        canonical.transition_sequence = root.transition_sequence;
        canonical.permit_wait_source = root.permit_wait_source;
        if canonical != root {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        let termination = self.root_termination_facts[root_index]
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
        if termination.process != root.expected_process
            || termination.exit
                != ExitOperationId::new(root.expected_lifecycle_epoch.raw())
                    .ok_or(BootGenerationLedgerError::InvalidFailureFact)?
            || termination.lifecycle_epoch != root.expected_lifecycle_epoch
            || termination.address_space != Some(root.expected_address_space)
            || termination.context != Some(root.expected_context)
            || termination.cause != TerminationCause::StartFailed
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let identity = self.root_view_identities[root_index]
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
        let fact = match self.root_view_journal[root_index].as_ref() {
            Some(RootViewJournalEntry::RolledBack(fact)) => *fact,
            _ => return Err(BootGenerationLedgerError::InvalidFailureFact),
        };
        if fact.address_space() != identity.address_space
            || fact.pager_mode() != identity.pager_mode
            || fact.lease_digest() != identity.digest
            || fact.lease_count() != identity.count
            || fact.address_space() != root.expected_address_space
            || fact.pager_mode()
                != (InitialPagerMode::BootWired {
                    generation,
                    role: root.expected_role,
                })
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        Ok(fact)
    }

    /// Active terminal provenance belongs only to a failed, never-started approved seed.
    /// Original rollback and completion validators remain responsible for its resource closure.
    fn preflight_active_terminal_seed(
        &self,
        root_index: usize,
    ) -> Result<(), BootGenerationLedgerError> {
        if self.phase != BootGenerationPhase::Active {
            return Ok(());
        }
        self.validate_published_health_consistency()?;
        let blueprint = self
            .blueprint
            .as_ref()
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        let termination = self
            .root_termination_facts
            .get(root_index)
            .copied()
            .flatten()
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
        if root_index >= blueprint.root_count as usize
            || blueprint.root_is_foundation(root_index as u32)
            || self.started_mask & (1u16 << root_index) != 0
            || termination.cause != TerminationCause::StartFailed
            || termination.actor != crate::lifecycle::TerminationActor::Kernel
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        Ok(())
    }

    /// Rehydrate the exact root-start identity for a ledger-owned unpublished rollback.  This
    /// narrow surface is intentionally available before any root is started; it does not expose
    /// a generic phase getter or permit a caller to mint a replacement lease.
    pub(crate) fn root_start_plan_for_unpublished_rollback(
        &self,
        root_index: usize,
    ) -> Result<BootRootStartPlan, BootGenerationLedgerError> {
        if !matches!(
            self.phase,
            BootGenerationPhase::SourceReleasePending
                | BootGenerationPhase::RootsMaterialized
                | BootGenerationPhase::Active
                | BootGenerationPhase::Unhealthy
        ) {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        let generation = self
            .generation
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        if root_index >= blueprint.root_count as usize {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        self.preflight_active_terminal_seed(root_index)?;
        self.preflight_root(generation, root_index as u32)
    }

    pub(crate) fn root_start_failed_without_lease(
        &self,
        plan: BootRootStartPlan,
    ) -> Result<Option<TerminationFact>, BootGenerationLedgerError> {
        if self.phase != BootGenerationPhase::Unhealthy {
            return Ok(None);
        }
        let root_index = plan.root_index as usize;
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        if root_index >= blueprint.root_count as usize {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        let Some(termination) = self.root_termination_facts[root_index] else {
            return Ok(None);
        };
        if termination.process == plan.expected_process
            && termination.lifecycle_epoch == plan.expected_lifecycle_epoch
            && termination.exit
                == ExitOperationId::new(plan.expected_lifecycle_epoch.raw())
                    .expect("root lifecycle epoch is nonzero")
            && termination.address_space == Some(plan.expected_address_space)
            && termination.context == Some(plan.expected_context)
            && termination.cause == crate::lifecycle::TerminationCause::StartFailed
            && self.root_view_journal[root_index].is_none()
        {
            Ok(Some(termination))
        } else {
            Err(BootGenerationLedgerError::InvalidFailureFact)
        }
    }

    /// Record one exact StartFailed fact produced by the unpublished-root teardown composite.
    /// This is deliberately a fail-stop commit: the lifecycle fact has already been checked
    /// against the same root plan, so accepting a different fact would leave the generation
    /// without an auditable terminal owner.
    pub(crate) fn record_unpublished_root_start_failed(
        &mut self,
        plan: BootRootStartPlan,
        termination: TerminationFact,
    ) {
        assert!(matches!(
            self.phase,
            BootGenerationPhase::SourceReleasePending
                | BootGenerationPhase::RootsMaterialized
                | BootGenerationPhase::Unhealthy
        ));
        assert_eq!(self.started_mask & (1u16 << plan.root_index), 0);
        assert_eq!(termination.process, plan.expected_process);
        assert_eq!(termination.lifecycle_epoch, plan.expected_lifecycle_epoch);
        assert_eq!(termination.address_space, Some(plan.expected_address_space));
        assert_eq!(termination.context, Some(plan.expected_context));
        assert_eq!(
            termination.cause,
            crate::lifecycle::TerminationCause::StartFailed
        );
        let slot = &mut self.root_termination_facts[plan.root_index as usize];
        match slot {
            Some(existing) => assert_eq!(*existing, termination),
            None => {
                *slot = Some(termination);
                if self.phase == BootGenerationPhase::RootsMaterialized {
                    self.unhealthy = Some(BootGenerationFirstFailure::Root {
                        root_index: plan.root_index,
                        reason: BootGenerationUnhealthyReason::RootStartFailed,
                    });
                    self.phase = BootGenerationPhase::Unhealthy;
                }
                self.bump_transition();
            }
        }
    }

    pub(crate) fn record_root_views_rollback_completion(
        &mut self,
        root_index: usize,
        draft: &BootRootLaunchDraft,
        initial_layout_seal_digest: [u8; 32],
        completion: CompletionRecord,
    ) -> Result<(), BootGenerationLedgerError> {
        if self.phase != BootGenerationPhase::RootViewsRollbackPending {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        if self.capacity.is_some()
            || self.roots.iter().any(Option::is_some)
            || self.resident_receipt.is_some()
        {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        let generation = self
            .generation
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        let root = blueprint
            .root(root_index)
            .ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
        let adopted_view = self.root_view_identities[root_index]
            .ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
        let identity = RetainedUnpublishedRootIdentity {
            generation,
            root_index: root_index as u32,
            role: root.role,
            process: draft.process(),
            address_space: draft.address_space(),
            lifecycle_epoch: draft.lifecycle_epoch(),
            exit: ExitOperationId::new(draft.lifecycle_epoch().raw())
                .ok_or(BootGenerationLedgerError::InvalidFailureFact)?,
            initial_layout_seal_digest,
            context: draft.context(),
            adopted_view,
        };
        if draft.boot_generation() != generation
            || draft.role() != root.role
            || adopted_view.address_space != draft.address_space()
            || adopted_view.pager_mode
                != (InitialPagerMode::BootWired {
                    generation,
                    role: root.role,
                })
        {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        self.record_unpublished_root_completion_inner(identity, completion)
    }

    pub(crate) fn record_unpublished_root_completion(
        &mut self,
        plan: BootRootStartPlan,
        completion: CompletionRecord,
    ) -> Result<(), BootGenerationLedgerError> {
        let identity = self.unpublished_root_identity(plan)?;
        self.record_unpublished_root_completion_inner(identity, completion)
    }

    /// Joint-wave admission before lifecycle releases any root. This uses the retained
    /// ledger rollback, never a nonzero status alone or a reconstructed launch draft.
    pub(crate) fn preflight_terminal_root_closure(
        &self,
        root: BootRootStartPlan,
        termination: TerminationFact,
        rollback: UnpublishedFaultRollbackFact<MAX_LAYOUT_MAPPINGS>,
    ) -> Result<(), BootGenerationLedgerError> {
        let identity = self.unpublished_root_identity(root)?;
        let index = root.root_index() as usize;
        if self.retained_terminal_root_fault_rollback(root)? != rollback
            || self.root_termination_facts[index] != Some(termination)
            || termination.actor != crate::lifecycle::TerminationActor::Kernel
            || termination.attachment_count != 0
            || termination.attachments.iter().any(Option::is_some)
            || self.root_address_space_closure_facts[index].is_some()
            || self.retained_unpublished_root_identities[index].is_some()
            || self.root_completion_records[index].is_some()
            || self.root_completion_acknowledged[index]
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        for other in 0..self.known_root_mask()?.count_ones() as usize {
            if other == index {
                continue;
            }
            if self.roots[other].is_some_and(|found| {
                found.process() == identity.process
                    || found.address_space() == identity.address_space
            }) || self.retained_unpublished_root_identities[other].is_some_and(|found| {
                found.process == identity.process || found.address_space == identity.address_space
            }) || self.root_completion_records[other].is_some_and(|found| {
                found.process == identity.process
                    || found.address_space_closure.address_space() == identity.address_space
            }) {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
        }
        Ok(())
    }

    /// Pure terminal observation after the final wave: original slots may already be recycled.
    pub(crate) fn terminal_root_completion_acknowledged(
        &self,
        root: BootRootStartPlan,
        completion: CompletionRecord,
    ) -> Result<bool, BootGenerationLedgerError> {
        let identity = self.unpublished_root_identity(root)?;
        self.validate_unpublished_root_completion_inner(identity, completion)?;
        let index = root.root_index() as usize;
        if self.retained_unpublished_root_identities[index] != Some(identity)
            || self.root_completion_records[index] != Some(completion)
            || self.root_address_space_closure_facts[index]
                != Some(completion.address_space_closure)
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        Ok(self.root_completion_acknowledged[index])
    }

    fn unpublished_root_identity(
        &self,
        plan: BootRootStartPlan,
    ) -> Result<RetainedUnpublishedRootIdentity, BootGenerationLedgerError> {
        if !matches!(
            self.phase,
            BootGenerationPhase::SourceReleasePending
                | BootGenerationPhase::RootsMaterialized
                | BootGenerationPhase::Active
                | BootGenerationPhase::Unhealthy
        ) {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        let generation = self
            .generation
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        self.preflight_active_terminal_seed(plan.root_index() as usize)?;
        let expected = self.preflight_root(generation, plan.root_index())?;
        if expected.generation != plan.generation
            || expected.root_index != plan.root_index
            || expected.expected_process != plan.expected_process
            || expected.expected_thread != plan.expected_thread
            || expected.expected_permit != plan.expected_permit
            || expected.expected_role != plan.expected_role
            || expected.expected_address_space != plan.expected_address_space
            || expected.expected_launch_authority != plan.expected_launch_authority
            || expected.expected_system_issuer != plan.expected_system_issuer
            || expected.expected_launch_operation != plan.expected_launch_operation
            || expected.expected_context != plan.expected_context
            || expected.expected_lifecycle_epoch != plan.expected_lifecycle_epoch
            || expected.expected_initial_layout_seal_digest
                != plan.expected_initial_layout_seal_digest
            || expected.expected_initial_handle_table != plan.expected_initial_handle_table
        {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        let adopted_view = self.root_view_identities[plan.root_index() as usize]
            .ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
        if adopted_view.address_space != plan.address_space()
            || adopted_view.pager_mode
                != (InitialPagerMode::BootWired {
                    generation: plan.generation(),
                    role: plan.role(),
                })
        {
            return Err(BootGenerationLedgerError::InvalidRootReceipt);
        }
        Ok(RetainedUnpublishedRootIdentity {
            generation: plan.generation(),
            root_index: plan.root_index(),
            role: plan.role(),
            process: plan.process(),
            address_space: plan.address_space(),
            lifecycle_epoch: plan.lifecycle_epoch(),
            exit: ExitOperationId::new(plan.lifecycle_epoch().raw())
                .ok_or(BootGenerationLedgerError::InvalidFailureFact)?,
            initial_layout_seal_digest: plan.initial_layout_seal_digest(),
            context: plan.context(),
            adopted_view,
        })
    }

    pub(crate) fn acknowledge_unpublished_root_completion(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
    ) -> Result<(), BootGenerationLedgerError> {
        if !matches!(
            self.phase,
            BootGenerationPhase::RootViewsRollbackPending
                | BootGenerationPhase::SourceReleasePending
                | BootGenerationPhase::RootsMaterialized
                | BootGenerationPhase::Active
                | BootGenerationPhase::Unhealthy
        ) {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        let root_count = blueprint.root_count as usize;
        let root_index = self.retained_unpublished_root_identities[..root_count]
            .iter()
            .position(|identity| identity.is_some_and(|identity| identity.process == process))
            .ok_or(BootGenerationLedgerError::UnknownRootProcess)?;
        self.preflight_active_terminal_seed(root_index)?;
        let completion = self.root_completion_records[root_index]
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
        if completion.exit != exit || completion.process != process {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        if self.root_completion_acknowledged[root_index] {
            return Ok(());
        }
        self.root_completion_acknowledged[root_index] = true;
        Ok(())
    }

    fn commit_published_root_address_space_closure(
        &mut self,
        prepared: PreparedPublishedRootClosure,
        fact: AddressSpaceClosureFact,
    ) {
        let PreparedPublishedRootClosure::BootRoot {
            root_index,
            termination,
            lifecycle_epoch,
            address_space,
            initial_layout_seal_digest,
        } = prepared
        else {
            return;
        };
        assert!(matches!(
            self.phase,
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ));
        let blueprint = self
            .blueprint
            .expect("published root closure requires an active blueprint");
        assert!(root_index < blueprint.root_count as usize);
        let root =
            self.roots[root_index].expect("published root closure preflight fixed the exact root");
        assert_eq!(fact.kind(), AddressSpaceClosureKind::PublishedD90);
        assert_ne!(fact.closure_digest(), [0; 32]);
        assert_eq!(fact.process(), root.process);
        assert_eq!(fact.exit(), termination.exit);
        assert_eq!(fact.lifecycle_epoch(), lifecycle_epoch);
        assert_eq!(fact.address_space(), address_space);
        assert_eq!(
            fact.initial_layout_seal_digest(),
            initial_layout_seal_digest
        );
        assert_eq!(termination.process, root.process);
        assert_eq!(termination.lifecycle_epoch, lifecycle_epoch);
        assert_eq!(termination.address_space, Some(address_space));
        assert_eq!(termination.context, Some(root.expected_context));
        assert_eq!(self.root_termination_facts[root_index], Some(termination));
        let slot = &mut self.root_address_space_closure_facts[root_index];
        match slot {
            Some(existing) => assert_eq!(*existing, fact),
            None => *slot = Some(fact),
        }
    }

    /// Commit the complete published-root closure after its exact lifecycle completion has been
    /// produced. The caller must have preflighted the completion slot; this half cannot fail.
    pub(crate) fn commit_published_root_completion(
        &mut self,
        prepared: PreparedPublishedRootClosure,
        completion: CompletionRecord,
    ) {
        let PreparedPublishedRootClosure::BootRoot { root_index, .. } = prepared else {
            return;
        };
        assert!(self
            .validate_published_completion_common(completion)
            .is_ok());
        assert!(self.root_completion_records[root_index].is_none());
        assert!(!self.root_completion_acknowledged[root_index]);
        self.commit_published_root_address_space_closure(
            prepared,
            completion.address_space_closure,
        );
        self.root_completion_records[root_index] = Some(completion);
        assert!(self.validate_published_root_completion(completion).is_ok());
    }

    pub(crate) fn acknowledge_published_root_completion(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
    ) -> Result<(), BootGenerationLedgerError> {
        let termination = self
            .root_termination_facts
            .iter()
            .flatten()
            .copied()
            .find(|termination| termination.process == process)
            .ok_or(BootGenerationLedgerError::UnknownRootProcess)?;
        let Some(root_index) = self.published_root_index_for_termination(process, termination)?
        else {
            return Err(BootGenerationLedgerError::UnknownRootProcess);
        };
        let completion = self.root_completion_records[root_index]
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
        if completion.process != process || completion.exit != exit {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        self.validate_published_root_completion(completion)?;
        if self.root_completion_acknowledged[root_index] {
            return Ok(());
        }
        self.root_completion_acknowledged[root_index] = true;
        Ok(())
    }

    pub(crate) fn published_root_completion_acknowledged(
        &self,
        completion: CompletionRecord,
    ) -> Result<bool, BootGenerationLedgerError> {
        self.validate_published_root_completion(completion)?;
        let root_index = self
            .published_root_index_for_termination(completion.process, completion.termination)?
            .ok_or(BootGenerationLedgerError::UnknownRootProcess)?;
        Ok(self.root_completion_acknowledged[root_index])
    }

    fn published_root_index_for_termination(
        &self,
        process: ObjectRef,
        termination: TerminationFact,
    ) -> Result<Option<usize>, BootGenerationLedgerError> {
        let Some(context) = termination.context else {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        };
        let subject = context.subject;
        if !subject.matches_instance(context.package_instance) {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let Some(blueprint) = self.blueprint else {
            return match subject {
                ExecutionSubject::User(_) | ExecutionSubject::System { .. } => Ok(None),
                ExecutionSubject::BootRoot { .. } => {
                    Err(BootGenerationLedgerError::InvalidRootReceipt)
                }
            };
        };
        match subject {
            ExecutionSubject::User(_) | ExecutionSubject::System { .. } => Ok(self
                .roots
                .iter()
                .take(blueprint.root_count as usize)
                .position(|root| root.is_some_and(|root| root.process == process))),
            ExecutionSubject::BootRoot { .. } => self
                .roots
                .iter()
                .take(blueprint.root_count as usize)
                .position(|root| root.is_some_and(|root| root.process == process))
                .map(Some)
                .ok_or(BootGenerationLedgerError::UnknownRootProcess),
        }
    }

    fn validate_published_boot_root_closure(
        &self,
        root_index: usize,
        process: ObjectRef,
        exit: ExitOperationId,
        lifecycle_epoch: LifecycleEpoch,
        address_space: AddressSpaceId,
        initial_layout_seal_digest: [u8; 32],
        termination: TerminationFact,
    ) -> Result<(), BootGenerationLedgerError> {
        if !matches!(
            self.phase,
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ) {
            return Err(BootGenerationLedgerError::WrongPhase);
        }
        let root = self.roots[root_index].ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
        if root.process != process
            || lifecycle_epoch != root.prepared_lifecycle_epoch
            || address_space != root.address_space
            || initial_layout_seal_digest != root.final_layout_digest
            || termination
                != self.root_termination_facts[root_index]
                    .ok_or(BootGenerationLedgerError::InvalidFailureFact)?
            || termination.process != process
            || termination.exit != exit
            || termination.lifecycle_epoch != lifecycle_epoch
            || termination.address_space != Some(address_space)
            || termination.context != Some(root.expected_context)
            || termination.cause == crate::lifecycle::TerminationCause::StartFailed
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        Ok(())
    }

    /// Complete the ledger-owned unpublished rollback only after every exact root lease has been
    /// consumed by its fault authority.  The ledger never reconstructs or drops a lease here.
    pub(crate) fn commit_materializer_unpublished_rollback(&mut self) {
        assert!(matches!(
            self.phase,
            BootGenerationPhase::SourceReleasePending
                | BootGenerationPhase::RootsMaterialized
                | BootGenerationPhase::Unhealthy
        ));
        let blueprint = self.blueprint.expect("rollback phase has blueprint");
        assert!(self.root_view_journal[..blueprint.root_count as usize]
            .iter()
            .all(Option::is_none));
        assert!(self.root_view_journal[blueprint.root_count as usize..]
            .iter()
            .all(Option::is_none));
        assert_eq!(self.started_mask, 0);
        assert_eq!(self.ready_mask, 0);
        assert!(self.canonical_root_completion_tail_closed(blueprint.root_count as usize));
        if self.phase == BootGenerationPhase::SourceReleasePending {
            self.capacity = None;
            self.roots = [None; MAX_BOOT_ROOTS];
            self.resident_receipt = None;
            self.clear_current_unpublished_root_attempt_state(blueprint.root_count as usize);
            self.phase = BootGenerationPhase::InventoryBound;
        } else {
            assert_eq!(self.phase, BootGenerationPhase::Unhealthy);
        }
        self.bump_transition();
    }

    pub(crate) fn unpublished_root_leases_ready_for_rollback(&self) -> bool {
        if !matches!(
            self.phase,
            BootGenerationPhase::SourceReleasePending
                | BootGenerationPhase::RootsMaterialized
                | BootGenerationPhase::Unhealthy
        ) || self.started_mask != 0
        {
            return false;
        }
        let Some(blueprint) = self.blueprint else {
            return false;
        };
        if self.start_permit_wait_sources[..blueprint.root_count as usize]
            .iter()
            .any(Option::is_some)
            || self.start_permit_wait_sources[blueprint.root_count as usize..]
                .iter()
                .any(Option::is_some)
        {
            return false;
        }
        if matches!(
            self.phase,
            BootGenerationPhase::SourceReleasePending | BootGenerationPhase::RootsMaterialized
        ) {
            self.root_view_journal[..blueprint.root_count as usize]
                .iter()
                .all(|journal| {
                    journal
                        .as_ref()
                        .is_some_and(|entry| entry.unpublished().is_some())
                })
                && self.root_view_journal[blueprint.root_count as usize..]
                    .iter()
                    .all(Option::is_none)
        } else {
            self.root_view_journal[..blueprint.root_count as usize]
                .iter()
                .enumerate()
                .all(|(index, journal)| {
                    journal
                        .as_ref()
                        .is_some_and(|entry| entry.unpublished().is_some())
                        || self.root_termination_facts[index].is_some()
                })
                && self.root_view_journal[blueprint.root_count as usize..]
                    .iter()
                    .all(Option::is_none)
        }
    }

    fn preflight_root(
        &self,
        generation: BootGenerationId,
        root_index: u32,
    ) -> Result<BootRootStartPlan, BootGenerationLedgerError> {
        if generation != self.generation.expect("phase has generation") {
            return Err(BootGenerationLedgerError::WrongGeneration);
        }
        let blueprint = self.blueprint.as_ref().expect("phase has blueprint");
        let root_blueprint = blueprint
            .root(root_index as usize)
            .ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
        let root = self.roots[root_index as usize]
            .as_ref()
            .expect("materialized root exists");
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
            expected_system_issuer: root.system_issuer,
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
    ) -> Result<&BootGenerationBlueprint, BootGenerationLedgerError> {
        if Some(generation) != self.generation {
            return Err(BootGenerationLedgerError::WrongGeneration);
        }
        let blueprint = self
            .blueprint
            .as_ref()
            .expect("non-empty phase has blueprint");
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

    fn validate_unpublished_root_completion_inner(
        &self,
        identity: RetainedUnpublishedRootIdentity,
        completion: CompletionRecord,
    ) -> Result<(), BootGenerationLedgerError> {
        let blueprint = self
            .blueprint
            .ok_or(BootGenerationLedgerError::WrongPhase)?;
        let root_count = blueprint.root_count as usize;
        let root = blueprint
            .root(identity.root_index as usize)
            .ok_or(BootGenerationLedgerError::InvalidRootReceipt)?;
        let root_index = identity.root_index as usize;
        if self.started_mask & (1u16 << root_index) != 0 {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        let terminal_rollback = match self.root_view_journal[root_index].as_ref() {
            Some(RootViewJournalEntry::RolledBack(_)) => {
                let plan = self.preflight_root(identity.generation, identity.root_index)?;
                Some(self.retained_terminal_root_fault_rollback(plan)?)
            }
            Some(RootViewJournalEntry::Unpublished(_)) => {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
            None => None,
        };
        let termination_matches_existing_or_fresh = match self.root_termination_facts[root_index] {
            Some(existing) if existing != completion.termination => false,
            Some(_) if completion.termination.status == 0 => true,
            Some(_) => {
                terminal_rollback.is_some()
                    || (identity.root_index == blueprint.pm_root_index
                        && self.phase == BootGenerationPhase::Unhealthy
                        && self.unhealthy
                            == Some(BootGenerationFirstFailure::Root {
                                root_index: blueprint.pm_root_index,
                                reason: BootGenerationUnhealthyReason::RootStartFailed,
                            }))
            }
            None => completion.termination.status == 0,
        };
        let details = completion
            .address_space_closure
            .unpublished_rollback_details()
            .ok_or(BootGenerationLedgerError::InvalidFailureFact)?;
        let outcome_matches = match completion.address_space_closure.outcome() {
            AddressSpaceClosureOutcome::Reclaimed { next_generation } => {
                next_generation
                    == identity
                        .address_space
                        .generation
                        .checked_add(1)
                        .ok_or(BootGenerationLedgerError::InvalidFailureFact)?
            }
            AddressSpaceClosureOutcome::Retired => identity.address_space.generation == u32::MAX,
        };
        if self.generation != Some(identity.generation)
            || root.role != identity.role
            || completion.process != identity.process
            || completion.exit != identity.exit
            || completion.termination.process != identity.process
            || completion.termination.exit != identity.exit
            || completion.termination.cause != TerminationCause::StartFailed
            || completion.termination.actor != crate::lifecycle::TerminationActor::Kernel
            || !termination_matches_existing_or_fresh
            || completion.termination.lifecycle_epoch != identity.lifecycle_epoch
            || completion.termination.address_space != Some(identity.address_space)
            || completion.termination.context != Some(identity.context)
            || completion.termination.attachment_count != 0
            || completion
                .termination
                .attachments
                .iter()
                .any(Option::is_some)
            || completion.finalized.process != identity.process
            || completion.finalized.exit != identity.exit
            || completion.finalized.threads_released != 1
            || completion.finalized.handles_closed != 0
            || completion.handle_table_closure.process() != identity.process
            || completion.handle_table_closure.exit() != identity.exit
            || completion.handle_table_closure.pre_close_snapshot()
                != completion.handle_table_closure.post_close_snapshot()
            || completion.handle_table_closure.closed_handle_count()
                != u32::try_from(completion.finalized.handles_closed)
                    .map_err(|_| BootGenerationLedgerError::InvalidFailureFact)?
            || completion.handle_table_closure.closed_handle_count() != 0
            || completion.address_space_closure.kind()
                != AddressSpaceClosureKind::UnpublishedRollback
            || completion.address_space_closure.process() != identity.process
            || completion.address_space_closure.exit() != identity.exit
            || completion.address_space_closure.lifecycle_epoch() != identity.lifecycle_epoch
            || completion.address_space_closure.address_space() != identity.address_space
            || completion.address_space_closure.previous_generation()
                != identity.address_space.generation
            || !outcome_matches
            || completion
                .address_space_closure
                .initial_layout_seal_digest()
                != identity.initial_layout_seal_digest
            || details.boot_generation() != identity.generation
            || details.root_index() != identity.root_index
            || details.role() != identity.role
            || details.lease_digest() != identity.adopted_view.digest
            || details.lease_count() != identity.adopted_view.count
            || details.fault_closure_digest() == [0; 32]
            || terminal_rollback
                .is_some_and(|fact| details.fault_closure_digest() != fact.closure_digest())
            || details.released_borrow_count() != 0
            || completion.ipc_closure.is_some()
            || completion.device_closure.is_some()
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        for index in 0..root_count {
            if index == identity.root_index as usize {
                continue;
            }
            if self.retained_unpublished_root_identities[index].is_some_and(|existing| {
                existing.process == identity.process
                    || existing.address_space == identity.address_space
            }) || self.root_completion_records[index].is_some_and(|existing| {
                existing.process == completion.process
                    || existing.address_space_closure.address_space()
                        == completion.address_space_closure.address_space()
            }) {
                return Err(BootGenerationLedgerError::InvalidFailureFact);
            }
        }
        match (
            self.retained_unpublished_root_identities[root_index],
            self.root_completion_records[root_index],
        ) {
            (Some(existing_identity), Some(existing_completion))
                if existing_identity == identity && existing_completion == completion => {}
            (Some(_), Some(_)) => {
                if !self.root_completion_acknowledged[root_index] {
                    return Err(BootGenerationLedgerError::InvalidFailureFact);
                }
            }
            (None, None) => {}
            _ => return Err(BootGenerationLedgerError::InvalidFailureFact),
        };
        if self.root_termination_facts[root_index]
            .is_some_and(|existing| existing != completion.termination)
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        if self.root_address_space_closure_facts[root_index]
            .is_some_and(|existing| existing != completion.address_space_closure)
        {
            return Err(BootGenerationLedgerError::InvalidFailureFact);
        }
        Ok(())
    }

    fn record_unpublished_root_completion_inner(
        &mut self,
        identity: RetainedUnpublishedRootIdentity,
        completion: CompletionRecord,
    ) -> Result<(), BootGenerationLedgerError> {
        self.validate_unpublished_root_completion_inner(identity, completion)?;
        let root_index = identity.root_index as usize;
        self.root_termination_facts[root_index].get_or_insert(completion.termination);
        self.root_address_space_closure_facts[root_index]
            .get_or_insert(completion.address_space_closure);
        if self.root_completion_records[root_index] != Some(completion)
            || self.retained_unpublished_root_identities[root_index] != Some(identity)
        {
            if self.root_completion_records[root_index].is_some() {
                self.root_completion_acknowledged[root_index] = false;
            }
            self.retained_unpublished_root_identities[root_index] = Some(identity);
            self.root_completion_records[root_index] = Some(completion);
        }
        Ok(())
    }

    fn canonical_root_completion_tail_closed(&self, root_count: usize) -> bool {
        self.root_view_identities[..root_count]
            .iter()
            .all(Option::is_some)
            && self.root_view_identities[root_count..]
                .iter()
                .all(Option::is_none)
            && self.retained_unpublished_root_identities[..root_count]
                .iter()
                .all(Option::is_some)
            && self.retained_unpublished_root_identities[root_count..]
                .iter()
                .all(Option::is_none)
            && self.root_termination_facts[..root_count]
                .iter()
                .all(Option::is_some)
            && self.root_termination_facts[root_count..]
                .iter()
                .all(Option::is_none)
            && self.root_address_space_closure_facts[..root_count]
                .iter()
                .all(Option::is_some)
            && self.root_address_space_closure_facts[root_count..]
                .iter()
                .all(Option::is_none)
            && self.root_completion_records[..root_count]
                .iter()
                .all(Option::is_some)
            && self.root_completion_records[root_count..]
                .iter()
                .all(Option::is_none)
            && self.root_completion_acknowledged[..root_count]
                .iter()
                .all(|acknowledged| *acknowledged)
            && self.root_completion_acknowledged[root_count..]
                .iter()
                .all(|acknowledged| !*acknowledged)
    }

    fn clear_current_unpublished_root_attempt_state(&mut self, root_count: usize) {
        self.root_view_identities[..root_count].fill(None);
        self.root_termination_facts[..root_count].fill(None);
        self.root_address_space_closure_facts[..root_count].fill(None);
        self.root_view_identities[root_count..].fill(None);
        self.root_termination_facts[root_count..].fill(None);
        self.root_address_space_closure_facts[root_count..].fill(None);
    }

    fn retained_unpublished_root_completion_is_canonical(&self, root_index: usize) -> bool {
        match (
            self.retained_unpublished_root_identities[root_index],
            self.root_completion_records[root_index],
            self.root_completion_acknowledged[root_index],
        ) {
            (None, None, false) => true,
            (Some(identity), Some(completion), true) => {
                completion.process == identity.process
                    && completion.exit == identity.exit
                    && completion.address_space_closure.address_space() == identity.address_space
                    && completion.address_space_closure.lifecycle_epoch()
                        == identity.lifecycle_epoch
                    && completion
                        .address_space_closure
                        .initial_layout_seal_digest()
                        == identity.initial_layout_seal_digest
                    && completion.termination.process == identity.process
                    && completion.termination.exit == identity.exit
                    && completion.termination.lifecycle_epoch == identity.lifecycle_epoch
                    && completion.termination.address_space == Some(identity.address_space)
                    && completion.termination.context == Some(identity.context)
            }
            _ => false,
        }
    }

    fn clear_prepublication(&mut self) {
        assert!(
            self.root_view_journal.iter().all(Option::is_none),
            "prepublication clear requires every unpublished view lease to be consumed"
        );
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
        self.root_view_identities = [None; MAX_BOOT_ROOTS];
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
        self.root_address_space_closure_facts = [None; MAX_BOOT_ROOTS];
        self.retained_unpublished_root_identities = [None; MAX_BOOT_ROOTS];
        self.root_completion_records = [None; MAX_BOOT_ROOTS];
        self.root_completion_acknowledged = [false; MAX_BOOT_ROOTS];
        self.ready_failure_facts = [None; MAX_BOOT_ROOTS];
    }

    pub(crate) fn invocation_policies(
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

    /// The ordinary producer passes the original Prepared-context proof. Stable checked
    /// provider keys reuse this generation's complete canonical set across failed starts.
    pub(crate) fn install_ordinary_policy_set(
        &mut self, prepared: crate::lifecycle::OrdinaryPreparedPublication,
        key: crate::invocation_policy::InvocationPolicySetKey,
        profiles: &[shared::invocation_policy::InvocationPolicyRuleProfile],
    ) -> Result<crate::invocation_policy::PolicySetSeal, KernelStatus> {
        let generation = self.active_runtime_generation()?;
        if !matches!(prepared.issuer(), crate::lifecycle::PermitIssuer::Assembler { .. }) {
            return Err(KernelStatus::OperationDenied);
        }
        self.invocation_policies_mut(generation).map_err(|_| KernelStatus::StalePermit)?
            .install_profile_set(prepared.issuer(), key, profiles).map_err(|error| error.kernel_status())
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
        self.unhealthy = Some(BootGenerationFirstFailure::Root { root_index, reason });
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

    fn authorize_recorded(
        &self,
        publication: crate::endpoint::EndpointPublication,
        request: InvocationRequest,
        mode: InvokeMode,
        call_kind: InvocationCallKind,
    ) -> Result<InvocationPolicyAuthorization, KernelStatus> {
        let generation = self.active_runtime_generation()?;
        let policies = self
            .invocation_policies(generation)
            .map_err(|_| KernelStatus::StalePermit)?;
        InterfacePolicyAccess::authorize_recorded(policies, publication, request, mode, call_kind)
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
        assert_eq!(publish.readiness, START_PERMIT_READY_TERMINAL);
        waits.commit_publish_terminal_readiness_in_place(
            publish.source,
            publish.readiness,
            &mut wakes,
        );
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
    hasher.update(&root.ready_contract_digest);
    hasher.update(&root.entry_contract.bytes());
    hasher.update(&root.launch_timeout_ticks.to_le_bytes());
    hasher.update(&root.layout_window_start.to_le_bytes());
    hasher.update(&root.layout_window_end.to_le_bytes());
    hasher.update(&root.max_stack_random_padding.to_le_bytes());
    hasher.update(&root.driver_dma_window_count().to_le_bytes());
    hasher.update(&root.driver_dma_window_policy_digest());
    hasher.update(&root.bulk_buffer_window_count().to_le_bytes());
    hasher.update(&root.bulk_buffer_window_policy_digest());
    #[cfg(feature = "c4-memory-import")]
    {
        hasher.update(&root.memory_limits.virtual_pages.to_le_bytes());
        hasher.update(&root.memory_limits.preserve_pages.to_le_bytes());
        hasher.update(&root.memory_limits.resident_pages.to_le_bytes());
    }
    *hasher.finalize().as_bytes()
}

fn resident_set_receipt(
    generation: BootGenerationId,
    source_lease_epoch: u64,
    blueprint: &BootGenerationBlueprint,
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
        ExecutionSubject::System {
            assembly,
            package_instance,
        } => {
            hasher.update(&[2]);
            hasher.update(&assembly.raw().to_le_bytes());
            hasher.update(&package_instance.raw().to_le_bytes());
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
    if let Some(issuer) = root.system_issuer {
        hash_object_ref(hasher, issuer);
    }
    hasher.update(&root.launch_operation.raw().to_le_bytes());
    hash_object_ref(hasher, root.start_permit);
    hasher.update(&root.prepared_lifecycle_epoch.raw().to_le_bytes());
    match root.expected_context.subject {
        ExecutionSubject::BootRoot { generation, role } => {
            hasher.update(&1u16.to_le_bytes());
            hasher.update(&generation.raw().to_le_bytes());
            hasher.update(&role.raw().to_le_bytes());
        }
        ExecutionSubject::User(_) | ExecutionSubject::System { .. } => {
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
pub(crate) fn runtime_role_fixture_for_test(local: Option<bool>) -> BootGenerationLedger {
    runtime_gate_tests::runtime_role_fixture(local)
}

#[cfg(test)]
pub(crate) mod runtime_gate_tests {
    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn ordinary_system_policy_uses_real_ready_mm_and_actual_pm_d90_barrier() {
        use crate::production_runtime::{ProductionRuntimeAuthority as RuntimeOwner,
            ProductionPreparedBootPmD90, PRODUCTION_PROCESS_SLOTS};
        type Publication = crate::lifecycle::NoopPublication<PRODUCTION_PROCESS_SLOTS,
            { crate::capability::MAX_HANDLES_PER_PROCESS }>;
        type Runtime = RuntimeOwner<Publication>;
        for foundation in [0b011, 0b111] {
            let mut storage = std::boxed::Box::<Runtime>::new_uninit();
            let target = storage.as_mut_ptr();
            unsafe { Runtime::init_in_place(target, Publication::new()); }
            let _owner = unsafe { storage.assume_init() };
            let starts = unsafe { crate::boot_generation::tests::prepare_formal_ready_mm_runtime(target, foundation) };
            // Noop publication owns the real tables but does not bind WaitCore as the formal
            // publication does. Bind the actual original ThreadKeys before a real D90 freeze.
            for start in starts {
                unsafe { &mut *Runtime::waits_ptr(target) }.bind_thread(
                    crate::wait::ThreadKey::new(start.thread.slot, start.thread.generation).unwrap()).unwrap();
            }
            let ledger = unsafe { &*Runtime::boot_generation_ptr(target) };
            let generation = ledger.preflight_user_execution_admission().unwrap();
            let active = ledger.active_ready_mm_pager_owner().unwrap();
            assert_eq!(active.start(), starts[1]);
            assert_eq!(ledger.active_ready_mm_pager_owner_after_health_preflight(generation), Ok(active));
            assert_eq!(ledger.retained_mm_memory_control_fact_after_health_preflight(generation), Ok(active));
            let wrong = BootGenerationId::new(generation.raw() + 1).unwrap();
            assert_eq!(ledger.user_execution_admission_after_health_preflight(wrong), Err(KernelStatus::StalePermit));
            assert_eq!(ledger.retained_mm_memory_control_fact_after_health_preflight(wrong), Err(KernelStatus::StalePermit));
            assert_eq!(ledger.ordinary_system_execution_available_after_health_preflight(wrong, None), Err(KernelStatus::StalePermit));
            let seed = ledger.preflight_root(generation, 2).unwrap();
            let pm = ledger.preflight_root(generation, 0).unwrap();
            assert_eq!(ledger.ordinary_system_execution_available_after_health_preflight(generation, None), Ok(true));
            assert_eq!(ledger.ordinary_system_execution_available_after_health_preflight(generation, Some(&seed)), Ok(true));
            assert_eq!(ledger.ordinary_system_execution_available_after_health_preflight(generation, Some(&pm)), Ok(false));
            let mut wrong_index = seed;
            wrong_index.root_index = MAX_BOOT_ROOTS as u32;
            let mut wrong_process = seed;
            wrong_process.expected_process = starts[0].process;
            let mut wrong_generation = seed;
            wrong_generation.generation = wrong;
            for plan in [wrong_index, wrong_process, wrong_generation] {
                assert_eq!(ledger.ordinary_system_execution_available_after_health_preflight(generation, Some(&plan)),
                    Err(KernelStatus::StalePermit));
            }
            let mut endpoints = crate::endpoint::EndpointAuthority::new(
                unsafe { &mut *Runtime::endpoints_ptr(target) }, unsafe { &mut *Runtime::waits_ptr(target) });
            let prepared = crate::boot_start::prepare_ordinary_boot_root_exit_d90(
                ledger, unsafe { &*Runtime::lifecycle_ptr(target) }, &endpoints,
                unsafe { &*Runtime::fault_ptr(target) }, starts[2].process,
                crate::lifecycle::FORMAL_EXIT_OPERATION, crate::lifecycle::TerminationCause::Fault,
                crate::lifecycle::TerminationActor::Kernel, 13).unwrap();
            let commit = crate::boot_start::commit_prevalidated_ordinary_boot_root_d90(
                unsafe { &mut *Runtime::boot_generation_ptr(target) },
                unsafe { &mut *Runtime::lifecycle_ptr(target) }, &mut endpoints,
                unsafe { &mut *Runtime::fault_ptr(target) }, prepared);
            assert!(commit.wakes().as_slice().is_empty());
            drop(endpoints);
            let ledger = unsafe { &*Runtime::boot_generation_ptr(target) };
            assert_eq!(ledger.preflight_user_execution_admission(), Ok(generation));
            assert_eq!(ledger.ordinary_system_execution_available_after_health_preflight(generation, None), Ok(true));
            assert_eq!(ledger.ordinary_system_execution_available_after_health_preflight(generation, Some(&seed)), Err(KernelStatus::StalePermit));
            assert_eq!(ledger.retained_mm_memory_control_fact_after_health_preflight(generation), Ok(active));
            if foundation == 0b011 {
                assert_eq!(ledger.phase(), BootGenerationPhase::Active);
                continue;
            }
            assert_eq!(ledger.phase(), BootGenerationPhase::Unhealthy);
            assert_ne!(ledger.unavailable_roots_after_failure(None) & 1, 0,
                "unavailable PM dependency bit is not the actual PM D90 barrier");
            assert_eq!(ledger.user_execution_admission_after_health_preflight(generation), Ok(()));
            assert_eq!(ledger.active_ready_mm_pager_owner_after_health_preflight(generation), Err(KernelStatus::WrongState));
            let mut pm = core::mem::MaybeUninit::<ProductionPreparedBootPmD90>::uninit();
            assert!(unsafe { Runtime::prepare_inactive_generation_pm_termination_into(target, pm.as_mut_ptr()) }.unwrap());
            let commit = unsafe { Runtime::commit_prevalidated_formal_pm_termination_in_place(target, pm.as_mut_ptr()) };
            assert_eq!(commit.value().process, starts[0].process);
            assert!(commit.wakes().as_slice().is_empty());
            let ledger = unsafe { &*Runtime::boot_generation_ptr(target) };
            assert_eq!(ledger.preflight_user_execution_admission(), Err(KernelStatus::ProcessExiting));
            assert_eq!(ledger.user_execution_admission_after_health_preflight(generation), Err(KernelStatus::ProcessExiting));
            assert_eq!(ledger.ordinary_system_execution_available_after_health_preflight(generation, None), Err(KernelStatus::ProcessExiting));
            let observed = ledger.preflight_published_health().unwrap();
            assert_eq!(ledger.retained_mm_memory_control_fact_after_health_preflight(observed), Ok(active),
                "historical physical identity grants no user execution after PM death");
        }
    }

    // Corrupt an already-real retained fact only after the same composite succeeds. No
    // authority is created, and this seam is absent from every production build.
    #[cfg(feature = "source-caller-host")]
    pub(crate) fn inject_source_caller_fault(ledger: &mut super::BootGenerationLedger, case: u8) {
        let index = shared::system_boot::PACKAGE_ROOT_INDEX;
        match case {
            0 => ledger.blueprint.as_mut().unwrap().root_mut_for_caller_fault(index)
                .entry_contract = shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID,
            1 => ledger.blueprint.as_mut().unwrap().root_mut_for_caller_fault(index)
                .root_index = index as u32 + 1,
            2 => ledger.roots[index].as_mut().unwrap().generation =
                crate::lifecycle::BootGenerationId::new(ledger.generation.unwrap().raw() + 1).unwrap(),
            3 => ledger.start_lifecycle_epochs[index] = Some(crate::lifecycle::LifecycleEpoch::new(
                ledger.start_lifecycle_epochs[index].unwrap().raw() + 1).unwrap()),
            _ => unreachable!(),
        }
    }
    extern crate std;
    use super::*;
    use crate::vm;
    use crate::{
        boot_generation::boot_generation_blueprint_for_test,
        boot_machine_facets::BootMachineFacetAuthority,
        boot_memory_handoff::BootMemoryHandoffAuthority,
        boot_start,
        capability::{HandleTable, ObjectAccess},
        device::DeviceAuthority,
        endpoint::EndpointPublication,
        fault::{
            FaultDispatchAuthority, KernelMappingView, MappingViewState, ResidentBackingReceipt,
            ResidentCapabilityKey, ResidentPageAuthority, ResidentPageSource,
        },
        invocation::{
            AuditCapacityFailure, BulkTerminalDisposition, InvocationArena, InvocationAuditBinding,
            InvocationAuthority, InvocationBinding, InvocationBudgetSet, InvocationChargeDomain,
            InvocationGrantDigest, InvocationPolicyDecision, PolicySetDigest,
        },
        invocation_policy::{InvocationPolicyRule, InvocationPolicySetKey},
        lifecycle::{
            self, initial_layout_seal_digest_for_authority, testutil, AssemblyRevision,
            BootRootLaunchDraft, BootRootLaunchSpec, BootStartPublicationEffects,
            BoundExecutionContext, ExecutionSubject, ExitOperationId, InitialGrantDigest,
            InitialPagerMode, LifecycleEpoch, MappingObjectKind, NoopPublication,
            PackageInstanceId, PermitIssuer, RootRoleId, SealedCaller, StartCommitAuthority,
            StartFact, TerminationActor, TerminationCause, TerminationFact, UserId,
            WorkspaceGeneration, WorkspaceId, MAX_LAYOUT_MAPPINGS,
        },
        memory_control::MemoryControlAuthority,
        wait::{ThreadKey, WaitCommit, WaitCore, WaitSourceId, WaitSpec, WaitStart},
    };
    use security::{Deadline, GrantBounds, RevocationStamp, Rights};
    use shared::{
        device_gateway::WorkspaceResourceIdentity,
        kernel_abi::{
            AbsoluteDeadline, ExecutionClass, HandleType, OperationId, KERNEL_ABI_REVISION,
            MAX_DESCRIPTOR_WORDS, MAX_INLINE_WORDS,
        },
        startup_abi::EntryContractId,
    };

    #[test]
    fn pm_wait_arm_preflights_the_exact_terminal_snapshot() {
        let source = include_str!("boot_generation_ledger.rs");
        let start = source
            .find("pub(crate) fn arm_pm_start_wait_facets<")
            .expect("production PM wait arm must remain source-visible");
        let end = source[start..]
            .find("\n    /// Effect-free admission for the typed cleanup bridge")
            .map(|offset| start + offset)
            .expect("production PM wait arm must retain a bounded body");
        let body = &source[start..end];
        assert!(body.contains(
            ".preflight_publish_terminal_readiness(source, START_PERMIT_READY_TERMINAL)"
        ));
        assert!(!body.contains("waits.preflight_publish_readiness(source)"));
    }

    type BootAuth = StartCommitAuthority<4, 4, 4, 4, 4, 4, NoopPublication<4, 4>, 68>;
    type BootFault = FaultDispatchAuthority<4, 4, MAX_LAYOUT_MAPPINGS>;
    type BootResident = ResidentPageAuthority<64, 64>;

    struct BootObjects;

    impl BootObjects {
        const fn new() -> Self {
            Self
        }
    }

    impl ObjectAccess for BootObjects {
        fn current_revocation(
            &self,
            _object: crate::capability::ObjectRef,
        ) -> Result<RevocationStamp, KernelStatus> {
            Ok(RevocationStamp::new(17, 1))
        }

        fn buffer_len(&self, _object: crate::capability::ObjectRef) -> Result<usize, KernelStatus> {
            Err(KernelStatus::WrongHandleType)
        }

        fn read_buffer_exact(
            &self,
            _object: crate::capability::ObjectRef,
            _output: &mut [u8],
        ) -> Result<(), KernelStatus> {
            Err(KernelStatus::WrongHandleType)
        }

        fn retain(&mut self, _object: crate::capability::ObjectRef) -> Result<(), KernelStatus> {
            Ok(())
        }

        fn release(&mut self, _object: crate::capability::ObjectRef) {}
    }

    fn boot_assembly() -> AssemblyRevision {
        AssemblyRevision::new(61).unwrap()
    }

    fn audit_capacity_failure(
        generation: BootGenerationId,
        acknowledged_prefix: bool,
    ) -> AuditCapacityFailure {
        let mut waits = WaitCore::<4, 8, 8>::new();
        let caller = ObjectRef::new(HandleType::Process, 71, 1).unwrap();
        let provider = ObjectRef::new(HandleType::Process, 72, 1).unwrap();
        let endpoint = ObjectRef::new(HandleType::Endpoint, 73, 1).unwrap();
        let workspace = WorkspaceGeneration {
            workspace: WorkspaceId::new(74).unwrap(),
            generation: 1,
        };
        let identity = |process| SealedCaller {
            process,
            subject: ExecutionSubject::User(UserId::new(75).unwrap()),
            workspace,
            package_instance: PackageInstanceId::new(76).unwrap(),
            issuer: PermitIssuer::Assembler {
                assembly: boot_assembly(),
            },
        };
        let binding = InvocationBinding {
            caller: crate::invocation::InvocationCallerIdentity::Local(identity(caller)),
            caller_table: Some(HandleTable::<1>::new().snapshot_id()),
            peer_source: None,
            invocation_grant: InvocationGrantDigest::from_authority([0x91; 32]),
            provider,
            endpoint,
            endpoint_epoch: 1,
            deadline: Deadline::new(100, 6),
            revocation: RevocationStamp::new(1, 1),
            request: InvocationRequest {
                expected_interface_revision: 1,
                operation: OperationId(1),
                inline_count: 0,
                inline: [0; MAX_INLINE_WORDS as usize],
                descriptor_word_count: 0,
                descriptor_words: [0; MAX_DESCRIPTOR_WORDS as usize],
                attachment_count: 0,
            },
            charge_domain: InvocationChargeDomain {
                provider_package_instance_id: [76, 0],
                provider_workspace_id: [74, 0],
                invocation_policy_id: 1,
            },
            policy: InvocationPolicyDecision {
                operation_units: 1,
                maximum_call_ticks: 100,
                reservation: InvocationBudgetSet::new(1, 1, 1, 1),
                per_origin_outstanding_limit: 1,
                per_origin_budget_limit: InvocationBudgetSet::new(1, 1, 1, 1),
                maximum_delegation_depth: 1,
                bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
            },
            audit: InvocationAuditBinding {
                provider_identity: crate::invocation::InvocationProviderIdentity::Local(identity(provider)),
                provider_package_instance_id: [76, 0],
                provider_workspace_id: [74, 0],
                interface_id: [1, 0],
                interface_revision: 1,
                operation_set_id: 1,
                invocation_policy_id: 1,
                policy_set_digest: PolicySetDigest::from_authority([0x92; 32]),
                mode: InvokeMode::Start,
            },
            expects_reply: true,
        };
        if !acknowledged_prefix {
            let mut invocations = InvocationArena::<1>::new();
            let mut authority = InvocationAuthority::new(&mut invocations, &mut waits);
            authority
                .bind_generation_audit_admission(generation, 1)
                .unwrap();
            authority.create(binding, Deadline::new(1, 6)).unwrap();
            let mut failure = None;
            assert_eq!(
                authority.create_with_audit_failure(
                    binding,
                    None,
                    Deadline::new(2, 6),
                    &mut failure,
                ),
                Err(KernelStatus::AuditUnavailable)
            );
            return failure.expect("the real zero-cut boundary mints the capacity fact");
        }

        let mut invocations = InvocationArena::<3>::new();
        let mut authority = InvocationAuthority::new(&mut invocations, &mut waits);
        authority
            .bind_generation_audit_admission(generation, 3)
            .unwrap();
        let mut acknowledged_binding = binding;
        acknowledged_binding.policy.per_origin_outstanding_limit = 3;
        acknowledged_binding.policy.per_origin_budget_limit = InvocationBudgetSet::new(3, 3, 3, 3);

        let first = authority
            .create(acknowledged_binding, Deadline::new(1, 6))
            .unwrap();
        let withdrawn = authority
            .create(acknowledged_binding, Deadline::new(2, 6))
            .unwrap();
        authority.abort_unpublished_create(withdrawn).unwrap();
        let third = authority
            .create(acknowledged_binding, Deadline::new(3, 6))
            .unwrap();
        authority
            .publish_dispatched(third, Deadline::new(4, 6))
            .unwrap();
        authority.cancel(third, Deadline::new(5, 6)).unwrap();
        assert_eq!(authority.take_terminal_audit().unwrap().event.sequence, 3);

        authority
            .publish_dispatched(first, Deadline::new(6, 6))
            .unwrap();
        authority.cancel(first, Deadline::new(7, 6)).unwrap();
        assert_eq!(authority.take_terminal_audit().unwrap().event.sequence, 1);
        let (progress, in_flight) = authority.read_audit_progress(generation).unwrap();
        assert_eq!(
            (progress.cut, progress.delivered, progress.withdrawn),
            (3, 2, 1)
        );
        assert_eq!(in_flight, 0);

        let sealed = authority.seal_audit_prefix(generation, 2).unwrap();
        assert_eq!((sealed.cut, sealed.delivered, sealed.withdrawn), (2, 1, 1));
        assert_eq!(
            authority.acknowledge_audit_prefix(generation, 2),
            Ok(sealed)
        );
        authority.release(first);
        authority.release(third);

        let fourth = authority
            .create(acknowledged_binding, Deadline::new(8, 6))
            .unwrap();
        assert_eq!(
            authority.call_context(fourth).unwrap().audit_trace.sequence,
            4
        );
        let fifth = authority
            .create(acknowledged_binding, Deadline::new(9, 6))
            .unwrap();
        assert_eq!(
            authority.call_context(fifth).unwrap().audit_trace.sequence,
            5
        );
        let mut failure = None;
        assert_eq!(
            authority.create_with_audit_failure(
                acknowledged_binding,
                None,
                Deadline::new(10, 6),
                &mut failure,
            ),
            Err(KernelStatus::AuditUnavailable)
        );
        let fact = failure.expect("the real acknowledged boundary mints the capacity fact");
        assert_eq!(fact.generation(), generation);
        assert_eq!(fact.capacity(), 3);
        assert_eq!(fact.acknowledged_cut(), 2);
        assert_eq!(fact.attempted_sequence(), 6);
        assert_eq!(authority.revalidate_audit_capacity_failure(&fact), Ok(()));
        fact
    }

    // Ledger-state controls only: source and receipts are explicit synthetic test inputs. The
    // Endpoint test separately runs real boot StartCommit/publication; neither proves guest boot.
    #[cfg(feature = "c4-memory-import")]
    fn advertisement_ledger_fixture(
        index: usize,
    ) -> (
        BootGenerationLedger,
        StartFact,
        shared::local_workspace_channel::KernelInstance,
    ) {
        let mut ledger = runtime_role_fixture(Some(true));
        let root_index = if index == 0 {
            shared::system_boot::PACKAGE_ROOT_INDEX
        } else {
            shared::system_boot::C3_RAW_STORE_ROOT_INDEX as usize
        };
        ledger
            .blueprint
            .as_mut()
            .unwrap()
            .memory_policy
            .system_workspace_id = 12;
        let root = ledger.blueprint.unwrap().root(root_index).unwrap();
        let generation = ledger.generation.unwrap();
        let object = |kind| ObjectRef::new(kind, 10 + root_index as u32, 1).unwrap();
        let process = object(HandleType::Process);
        let context = BoundExecutionContext {
            subject: ExecutionSubject::BootRoot {
                generation,
                role: root.role,
            },
            workspace: WorkspaceGeneration {
                workspace: WorkspaceId::new(12).unwrap(),
                generation: 1,
            },
            package_instance: PackageInstanceId::new(50 + root_index as u64).unwrap(),
            process,
        };
        ledger.roots[root_index] = Some(
            BootRootMaterializationReceipt::from_materializer(
                generation,
                [0x32; 32],
                4,
                root_index as u32,
                root.role,
                boot_root_input_digest(root),
                process,
                object(HandleType::Thread),
                AddressSpaceId::new(root_index as u32, 1).unwrap(),
                object(HandleType::LaunchAuthority),
                None,
                crate::lifecycle::LaunchOperationId::new(901 + root_index as u64).unwrap(),
                object(HandleType::StartPermit),
                context,
                LifecycleEpoch::new(40 + root_index as u64).unwrap(),
                [0xB0; 32],
                HandleTable::<4>::new().snapshot_id(),
                1,
                1,
                [0xC0; 32],
            )
            .unwrap(),
        );
        ledger.started_mask = 1 << root_index;
        ledger.ready_mask = 1 << root_index;
        ledger.start_sequences[root_index] = 40 + root_index as u64;
        ledger.start_lifecycle_epochs[root_index] =
            Some(ledger.roots[root_index].unwrap().prepared_lifecycle_epoch());
        let start = fixture_started_root_fact(&ledger, root_index);
        let instance = shared::local_workspace_channel::KernelInstance {
            workspace_id: 12,
            workspace_generation: 1,
            kernel_generation: generation.raw(),
            kernel_revision: [0x14; 32],
        };
        (ledger, start, instance)
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn local_workspace_provider_requires_exact_ready_and_started_state() {
        for index in 0..2 {
            let (mut ledger, start, instance) = advertisement_ledger_fixture(index);
            assert!(ledger
                .ready_local_workspace_provider(start, instance, index)
                .is_ok());
            assert_eq!(
                ledger.ready_local_workspace_provider(start, instance, 2),
                Err(KernelStatus::OperationDenied)
            );
            ledger.ready_mask = 0;
            assert!(ledger.active_started_root_runtime_facts(start).is_ok());
            assert_eq!(
                ledger.ready_local_workspace_provider(start, instance, index),
                Err(KernelStatus::WrongState)
            );
            ledger.ready_mask = ledger.started_mask;
            ledger.started_mask = 0;
            assert_eq!(
                ledger.ready_local_workspace_provider(start, instance, index),
                Err(KernelStatus::StalePermit)
            );
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn local_workspace_provider_rejects_instance_and_start_fact_drift() {
        let (ledger, start, instance) = advertisement_ledger_fixture(0);
        for field in 0..4 {
            let mut wrong = instance;
            match field {
                0 => wrong.workspace_id += 1,
                1 => wrong.workspace_generation += 1,
                2 => wrong.kernel_generation += 1,
                _ => wrong.kernel_revision[0] ^= 1,
            };
            assert_eq!(
                ledger.ready_local_workspace_provider(start, wrong, 0),
                Err(KernelStatus::StalePermit)
            );
        }
        for field in 0..4 {
            let mut wrong = start;
            match field {
                0 => wrong.start_commit_sequence += 1,
                1 => wrong.initial_layout_seal_digest[0] ^= 1,
                2 => wrong.context.package_instance = PackageInstanceId::new(999).unwrap(),
                _ => wrong.lifecycle_epoch = LifecycleEpoch::new(999).unwrap(),
            };
            assert_eq!(
                ledger.ready_local_workspace_provider(wrong, instance, 0),
                Err(KernelStatus::StalePermit)
            );
        }
        assert_eq!(
            ledger.ready_local_workspace_provider(start, instance, 1),
            Err(KernelStatus::WrongState)
        );
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn local_workspace_provider_rejects_non_m1_normal_and_unhealthy_sources() {
        let (_, start, instance) = advertisement_ledger_fixture(0);
        for source in [None, Some(false)] {
            let ledger = runtime_role_fixture(source);
            assert_eq!(
                ledger.ready_local_workspace_provider(start, instance, 0),
                Err(KernelStatus::OperationDenied)
            );
        }
        let (mut ledger, start, instance) = advertisement_ledger_fixture(0);
        ledger.phase = BootGenerationPhase::Unhealthy;
        assert!(ledger.runtime_local_source_identity().is_ok());
        assert_eq!(
            ledger.ready_local_workspace_provider(start, instance, 0),
            Err(KernelStatus::UnsupportedOperation)
        );
    }

    #[cfg(feature = "c4-memory-import")]
    type PeerProviderLife = StartCommitAuthority<2, 2, 2, 4, 2, 2, NoopPublication, 34>;

    // Synthetic SYSTEM source/Ready ledger joined to an actual boot lifecycle, staged table,
    // registry seal and publication commit. No actual nine-root producer, ingress or guest.
    #[cfg(feature = "c4-memory-import")]
    fn with_peer_provider(
        index: usize,
        entry_contract: Option<EntryContractId>,
        test: impl FnOnce(
            &mut BootGenerationLedger,
            &mut PeerProviderLife,
            &mut crate::endpoint::EndpointAuthority<'_, 2, 2, 2, 3, 0>,
            shared::local_workspace_channel::KernelInstance,
            ObjectRef,
            InvocationRequest,
        ),
    ) {
        with_peer_provider_operation(index,entry_contract,None,test);
    }

    #[cfg(feature="c4-memory-import")]
    fn with_peer_provider_operation(
        index: usize,
        entry_contract: Option<EntryContractId>,
        raw_operation:Option<OperationId>,
        test: impl FnOnce(
            &mut BootGenerationLedger,
            &mut PeerProviderLife,
            &mut crate::endpoint::EndpointAuthority<'_, 2, 2, 2, 3, 0>,
            shared::local_workspace_channel::KernelInstance,
            ObjectRef,
            InvocationRequest,
        ),
    ) {
        use crate::capability::PreparedBootInitialHandle;
        use crate::endpoint::{EndpointArena, EndpointAuthority, PublicationPermitArena};
        use security::GrantCeiling;
        let (mut ledger, _, instance) = advertisement_ledger_fixture(index);
        let root_index = if index == 0 {
            shared::system_boot::PACKAGE_ROOT_INDEX
        } else {
            shared::system_boot::C3_RAW_STORE_ROOT_INDEX as usize
        };
        if let Some(entry_contract) = entry_contract {
            let previous = ledger.blueprint.unwrap();
            let mut roots = core::array::from_fn(|index| previous.root(index));
            roots[root_index].as_mut().unwrap().entry_contract = entry_contract;
            ledger.blueprint = Some(boot_generation_blueprint_for_test(
                previous.bundle_digest, previous.root_count, previous.pm_root_index,
                previous.mm_root_index, previous.requirements, roots,
            ));
        }
        let root = ledger.blueprint.unwrap().root(root_index).unwrap();
        let generation = ledger.generation.unwrap();
        let mut life = PeerProviderLife::new(NoopPublication::new());
        let launch = lifecycle::LaunchOperationId::new(901).unwrap();
        let mut layout = testutil::fixture_boot_layout(launch, boot_assembly());
        layout.seal.pager = InitialPagerMode::BootWired {
            generation,
            role: root.role,
        };
        let space = life.address_space_begin().unwrap();
        let capacity = life
            .reserve_boot_root_launch_capacity(space, generation, root.role, 2)
            .unwrap();
        for record in layout.mappings.iter().flatten().copied() {
            life.address_space_map(space, record).unwrap();
        }
        life.address_space_seal(space, layout.seal).unwrap();
        let plan = life
            .prepare_boot_root_launch_draft(
                &capacity,
                BootRootLaunchSpec {
                    context: BoundExecutionContext {
                        subject: ExecutionSubject::BootRoot {
                            generation,
                            role: root.role,
                        },
                        workspace: WorkspaceGeneration {
                            workspace: WorkspaceId::new(12).unwrap(),
                            generation: 1,
                        },
                        package_instance: PackageInstanceId::new(57).unwrap(),
                        process: capacity.process(),
                    },
                    launch,
                    assembly: boot_assembly(),
                    abi_revision: KERNEL_ABI_REVISION,
                    execution_class: ExecutionClass::NativeRv64Integer,
                    deadline: AbsoluteDeadline::new(150, 3),
                    entry: lifecycle::MappingId::new(testutil::FIXTURE_ENTRY).unwrap(),
                    entry_offset: testutil::FIXTURE_ENTRY_OFFSET,
                    stack: lifecycle::MappingId::new(testutil::FIXTURE_STACK).unwrap(),
                    initial_sp_offset: testutil::FIXTURE_SP_OFFSET,
                    tls: Some(lifecycle::MappingId::new(testutil::FIXTURE_TLS).unwrap()),
                    tls_offset: 0,
                    initial_handle_count: 2,
                },
            )
            .unwrap();
        let draft = life.commit_boot_root_launch_draft(capacity, plan);
        let mut arena = EndpointArena::<2, 2>::new();
        let mut waits = WaitCore::<2, 3, 0>::new();
        let mut endpoints = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = endpoints.create_unpublished(draft.process(), 2).unwrap();
        let stamp = endpoints.current_revocation(endpoint).unwrap();
        let rights = Rights::from_bits(
            crate::endpoint::ENDPOINT_RECEIVE.bits()
                | crate::endpoint::ENDPOINT_WAIT_RECEIVE.bits(),
        );
        let grant = GrantCeiling::new(GrantBounds::new(rights, Deadline::new(150, 3), 8, 0), stamp);
        let mut staged = [
            Some(PreparedBootInitialHandle::from_typed_producer(0, endpoint, grant).unwrap()),
            Some(PreparedBootInitialHandle::from_typed_producer(1, endpoint, grant).unwrap()),
        ];
        endpoints.retain(endpoint).unwrap();
        let staging = life
            .prepare_boot_root_handle_staging(&draft, &staged)
            .unwrap();
        let table = life.commit_boot_root_handle_staging(&draft, staging, &mut staged);
        let (interface_id, interface_revision, operation_set_id) = if index == 0 {
            (
                shared::package_catalog_service::INTERFACE_ID,
                shared::package_catalog_service::INTERFACE_REVISION,
                shared::package_catalog_service::OPERATION_SET_ID,
            )
        } else {
            (
                shared::raw_store_service::RAW_STORE_SERVICE_INTERFACE_ID,
                shared::raw_store_service::RAW_STORE_SERVICE_INTERFACE_REVISION,
                shared::raw_store_service::RAW_STORE_SERVICE_OPERATION_SET_ID,
            )
        };
        let publication = EndpointPublication {
            package_instance_id: [57, 0],
            workspace_id: [12, 0],
            interface_id,
            interface_revision,
            operation_set_id,
            invocation_policy_id: 8,
        };
        let mut request = InvocationRequest {
            expected_interface_revision: interface_revision,
            operation: if index == 0 {
                shared::package_catalog_service::DESCRIBE_CATALOG
            } else {
                raw_operation.unwrap_or(shared::raw_store_service::RAW_STORE_OPERATION_DESCRIBE_CAPACITY)
            },
            inline_count: u8::from(raw_operation.is_some_and(|operation| {
                !matches!(operation,
                    shared::raw_store_service::RAW_STORE_OPERATION_PROBE_READY
                        | shared::raw_store_service::RAW_STORE_OPERATION_DESCRIBE_PHYSICAL_HEADROOM)
            })),
            inline: [0; MAX_INLINE_WORDS as usize],
            descriptor_word_count: 0,
            descriptor_words: [0; MAX_DESCRIPTOR_WORDS as usize],
            attachment_count: 0,
        };
        let issuer = PermitIssuer::BootServiceSet { generation };
        let policies = ledger.invocation_policies_mut(generation).unwrap();
        let seal = if index == 0 {
            request.descriptor_word_count = 1;
            request.attachment_count = 1;
            policies
                .install_profile_set(
                    issuer,
                    InvocationPolicySetKey::from_publication(publication),
                    &shared::system_boot::PACKAGE_INVOCATION_RULES,
                )
                .unwrap()
        } else {
            // Current-policy mechanism control for Raw DescribeCapacity, without Buffer.
            let rule = InvocationPolicyRule::new(
                request.operation,
                InvokeMode::Start,
                InvocationCallKind::Own,
                request.inline_count,
                request.inline_count,
                0,
                0,
                0,
                InvocationPolicyRule::empty_attachments(),
                InvocationPolicyDecision {
                    operation_units: 1,
                    maximum_call_ticks: 10,
                    reservation: InvocationBudgetSet::new(1, 0, 0, 0),
                    per_origin_outstanding_limit: 1,
                    per_origin_budget_limit: InvocationBudgetSet::new(1, 0, 0, 0),
                    maximum_delegation_depth: 0,
                    bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
                },
            );
            policies
                .install_set(
                    issuer,
                    InvocationPolicySetKey::from_publication(publication),
                    &[rule],
                )
                .unwrap()
        };
        let mut permits = PublicationPermitArena::<1>::new();
        let permit = permits
            .seal_boot(
                &draft,
                policies,
                endpoint,
                publication,
                seal,
            )
            .unwrap();
        let publication_plan = endpoints
            .preflight_boot_publication(
                &permits,
                permit,
                endpoint,
                draft.process(),
                draft.context(),
            )
            .unwrap();
        let start_plan = life
            .preflight_boot_start_commit(&draft, None, table, &endpoints, Deadline::new(50, 3))
            .unwrap();
        let start = life.commit_boot_start_with(
            start_plan,
            BootStartPublicationEffects {
                provides_ipc: true,
                requires_device_reclaim: false,
            },
            |_, _| {
                endpoints.commit_boot_publication(&mut permits, publication_plan);
            },
        );
        // Retained source/Ready are explicit fixture facts, not a signed SYSTEM producer.
        ledger.roots[root_index] = Some(
            BootRootMaterializationReceipt::from_materializer(
                generation,
                [0x32; 32],
                4,
                root_index as u32,
                root.role,
                boot_root_input_digest(root),
                start.process,
                start.thread,
                start.address_space,
                draft.authority(),
                None,
                start.launch,
                draft.permit(),
                start.context,
                start.lifecycle_epoch,
                start.initial_layout_seal_digest,
                table,
                2,
                1,
                [0xC0; 32],
            )
            .unwrap(),
        );
        ledger.start_sequences[root_index] = start.start_commit_sequence;
        ledger.start_lifecycle_epochs[root_index] = Some(start.lifecycle_epoch);
        test(
            &mut ledger,
            &mut life,
            &mut endpoints,
            instance,
            endpoint,
            request,
        );
    }

    // Finite runtime identity checks: lifecycle/initial table/Buffer are real owners;
    // source/Ready are explicit fixture inputs, not Guest or full Source IPC admission.
    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn source_caller_identity_survives_runtime_owned_control_handle_custody() {
        use security::GrantCeiling;
        with_peer_provider(0, Some(shared::system_boot::PACKAGE_ENTRY_CONTRACT_ID),
            |ledger, life, endpoints, _, endpoint, _| {
                let process = endpoints.route(endpoint).unwrap().provider;
                let start = life.start_fact(process).unwrap();
                let generation = ledger.generation.unwrap();
                let (_, receipt) = ledger.active_started_root_runtime_facts(start).unwrap();
                let original = life.handles(process).unwrap().snapshot_id();
                assert_eq!(life.handles(process).unwrap().validate_boot_publication(
                    receipt.start_permit(), receipt.initial_handle_table()), Ok(()));
                assert_eq!(ledger.validate_source_factory_caller(start, generation), Ok(()));
                let mut objects = crate::objects::ObjectAuthority::<1, 192>::new();
                let object = objects.mint_buffer(&[0x52; 192]).unwrap();
                let control = life.live_handles(process).unwrap().issue(object, GrantCeiling::new(
                    GrantBounds::new(crate::capability::BUFFER_READ, Deadline::new(150, 3), 0, 0),
                    objects.current_revocation(object).unwrap())).unwrap();
                assert_ne!(life.handles(process).unwrap().snapshot_id(), original);
                assert_eq!(life.handles(process).unwrap().validate_boot_publication(
                    receipt.start_permit(), receipt.initial_handle_table()), Err(KernelStatus::StalePermit));
                assert_eq!(life.start_fact(process).unwrap(), start);
                assert_eq!(ledger.validate_source_factory_caller(start, generation), Ok(()));
                life.live_handles(process).unwrap().close(control, &mut objects).unwrap();
                // Close advances the slot generation; it cannot restore the boot table hash.
                assert_ne!(life.handles(process).unwrap().snapshot_id(), original);
                assert_eq!(ledger.validate_source_factory_caller(start, generation), Ok(()));
                assert_eq!(ledger.active_started_root_runtime_facts(start).unwrap().1, receipt);
            });
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn source_caller_identity_rejects_wrong_root_entry_generation_epoch_and_ready() {
        for (index, entry) in [(0, shared::system_boot::PACKAGE_ENTRY_CONTRACT_ID),
            (1, shared::system_boot::PACKAGE_ENTRY_CONTRACT_ID),
            (0, EntryContractId::new([0x99; 16]).unwrap())] {
            with_peer_provider(index, Some(entry), |ledger, life, endpoints, _, endpoint, _| {
                let process = endpoints.route(endpoint).unwrap().provider;
                let start = life.start_fact(process).unwrap();
                let generation = ledger.generation.unwrap();
                let before = life.handles(process).unwrap().snapshot_id();
                let sequence = ledger.transition_sequence;
                if index != 0 || entry != shared::system_boot::PACKAGE_ENTRY_CONTRACT_ID {
                    assert_eq!(ledger.validate_source_factory_caller(start, generation), Err(KernelStatus::StalePermit));
                } else {
                    assert_eq!(ledger.validate_source_factory_caller(start,
                        BootGenerationId::new(generation.raw()+1).unwrap()), Err(KernelStatus::StalePermit));
                    let mut wrong = start;
                    wrong.lifecycle_epoch = LifecycleEpoch::new(start.lifecycle_epoch.raw()+1).unwrap();
                    assert_eq!(ledger.validate_source_factory_caller(wrong, generation), Err(KernelStatus::StalePermit));
                    ledger.ready_mask = 0;
                    assert_eq!(ledger.validate_source_factory_caller(start, generation), Err(KernelStatus::StalePermit));
                }
                assert_eq!(life.handles(process).unwrap().snapshot_id(), before);
                assert_eq!(ledger.transition_sequence, sequence);
                assert_eq!(life.start_fact(process).unwrap(), start);
            });
        }
    }

    // ReceivedCallerIdentity here is foreign wire data, never a local SealedCaller.
    #[cfg(feature = "c4-memory-import")]
    fn peer_target_wire(
        instance: shared::local_workspace_channel::KernelInstance,
        current: shared::local_workspace_channel::binding::EndpointAdvertisement,
        request: InvocationRequest,
    ) -> shared::local_workspace_channel::Request<'static> {
        use shared::local_workspace_channel::{
            BorrowCopy, KernelInstance, Request, RequestBinding,
        };
        Request {
            binding: RequestBinding {
                machine_epoch: 17,
                channel_generation: 41,
                sequence: 1,
                export_id: current.export_id,
                export_generation: current.export_generation,
                source: KernelInstance {
                    workspace_id: 2,
                    workspace_generation: 2,
                    kernel_generation: 19,
                    kernel_revision: [0x29; 32],
                },
                destination: instance,
            },
            interface_id: current.interface_id,
            interface_revision: request.expected_interface_revision,
            operation: request.operation,
            call_slot: 5,
            call_generation: 1,
            audit_trace_epoch: 7,
            audit_trace_sequence: 8,
            deadline: AbsoluteDeadline::new(500, 7),
            origin: shared::kernel_abi::ReceivedCallerIdentity {
                process_slot: 0,
                process_generation: 1,
                subject_kind: shared::kernel_abi::ReceivedSubjectKind::BootRoot,
                issuer_kind: shared::kernel_abi::ReceivedIssuerKind::BootServiceSet,
                workspace_id: 2,
                workspace_generation: 2,
                package_instance_id: 77,
                subject_primary: 19,
                subject_role: 11,
                issuer_revision: 19,
            },
            caller_source: None,
            invocation_grant: [0x66; 32],
            budget: [1, 0, 8192, 1],
            inline_count: request.inline_count,
            inline_words: request.inline,
            descriptor_word_count: request.descriptor_word_count,
            descriptor_words: core::array::from_fn(|index| request.descriptor_words[index]),
            copy: if current.export_id == 1 {
                BorrowCopy::Output { bytes: 8192 }
            } else {
                BorrowCopy::None
            },
            input: &[],
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn local_workspace_peer_target_rejoins_current_provider_and_exact_policy_without_effects() {
        use crate::production_runtime::{
            current_local_workspace_provider, local_workspace_peer_invocation_binding,
            preflight_local_workspace_peer_target,
        };
        for index in 0..2 {
            with_peer_provider(
                index,
                None,
                |ledger, life, endpoints, instance, endpoint, request| {
                    let (observed_endpoint, current) =
                        current_local_workspace_provider(ledger, life, endpoints, instance, index)
                            .unwrap();
                    assert_eq!(observed_endpoint, endpoint);
                    let wire = peer_target_wire(instance, current, request);
                    let process = endpoints.route(endpoint).unwrap().provider;
                    let table = life.handles(process).unwrap().snapshot_id();
                    let health = ledger.health();
                    let sequence = ledger.transition_sequence;
                    let stamp = endpoints.current_revocation(endpoint).unwrap();
                    let route = endpoints.route(endpoint).unwrap();
                    let source = crate::wait::WaitObjectAccess::resolve_wait_source(
                        endpoints,
                        endpoint,
                        Rights::from_bits(
                            crate::endpoint::ENDPOINT_RECEIVE.bits()
                                | crate::endpoint::ENDPOINT_WAIT_RECEIVE.bits(),
                        ),
                        shared::kernel_abi::ENDPOINT_REQUEST_AVAILABLE,
                    )
                    .unwrap();
                    let readiness = endpoints.wait_core_mut().source_snapshot(source).unwrap();
                    let (selected, policy) = preflight_local_workspace_peer_target(
                        ledger, life, endpoints, instance, wire,
                    )
                    .unwrap();
                    assert_eq!(selected, endpoint);
                    assert_eq!(policy.policy_set_digest, route.policy_set_digest);
                    let channel = shared::local_workspace_channel::binding::ChannelBinding { peer_startup_checkpoint: None,
                        machine_epoch: wire.binding.machine_epoch,
                        channel_generation: wire.binding.channel_generation,
                        local: instance,
                        peer: wire.binding.source,
                        peer_exports: shared::local_workspace_channel::binding::NO_ADVERTISEMENTS,
                    };
                    let local_now = Deadline::new(10, 3);
                    let admitted = local_workspace_peer_invocation_binding(
                        channel, wire, endpoint, route, life.sealed_caller(process).unwrap(),
                        policy, local_now,
                    ).unwrap();
                    assert_eq!(admitted.caller.received_identity(), Ok(wire.origin));
                    assert_eq!(admitted.deadline.clock_epoch, local_now.clock_epoch);
                    assert_eq!(admitted.deadline.ticks, local_now.ticks + policy.decision.maximum_call_ticks);
                    assert_eq!(admitted.policy.reservation, policy.decision.reservation);
                    let mut wrong_channel = channel;
                    wrong_channel.peer.workspace_generation += 1;
                    assert_eq!(
                        local_workspace_peer_invocation_binding(
                            wrong_channel, wire, endpoint, route,
                            life.sealed_caller(process).unwrap(), policy, local_now,
                        ),
                        Err(KernelStatus::StalePermit),
                    );
                    for field in 0..5 {
                        let mut stale = wire;
                        match field {
                            0 => stale.binding.export_generation ^= 1,
                            1 => stale.binding.destination.workspace_id += 1,
                            2 => stale.binding.destination.workspace_generation += 1,
                            3 => stale.binding.destination.kernel_generation += 1,
                            4 => stale.binding.destination.kernel_revision[0] ^= 1,
                            _ => unreachable!(),
                        }
                        assert_eq!(
                            preflight_local_workspace_peer_target(
                                ledger, life, endpoints, instance, stale
                            ),
                            Err(KernelStatus::StalePermit),
                            "field {field}"
                        );
                    }
                    for operation in [0, 64, u32::MAX] {
                        let wrong = shared::local_workspace_channel::Request {
                            operation: OperationId(operation),
                            ..wire
                        };
                        assert_eq!(
                            preflight_local_workspace_peer_target(
                                ledger, life, endpoints, instance, wrong
                            ),
                            Err(KernelStatus::UnsupportedOperation)
                        );
                    }
                    let wrong = shared::local_workspace_channel::Request {
                        descriptor_word_count: request.descriptor_word_count + 1,
                        ..wire
                    };
                    assert_eq!(
                        preflight_local_workspace_peer_target(
                            ledger, life, endpoints, instance, wrong
                        ),
                        Err(KernelStatus::InvalidDescriptor)
                    );
                    assert_eq!(life.handles(process).unwrap().snapshot_id(), table);
                    assert_eq!(ledger.health(), health);
                    assert_eq!(ledger.transition_sequence, sequence);
                    assert_eq!(endpoints.current_revocation(endpoint), Ok(stamp));
                    assert_eq!(endpoints.route(endpoint), Ok(route));
                    assert_eq!(
                        endpoints.wait_core_mut().source_snapshot(source).unwrap(),
                        readiness
                    );
                    assert_eq!(
                        endpoints.preflight_receive(endpoint, process, route.endpoint_epoch),
                        Err(KernelStatus::WouldBlock)
                    );
                },
            );
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn normal_audit_peer_probe_rejoins_current_raw_provider_and_policy() {
        use crate::production_runtime::{current_local_workspace_provider,
            preflight_local_workspace_peer_target};
        for operation in [shared::raw_store_service::RAW_STORE_OPERATION_PROBE_READY,
            shared::raw_store_service::RAW_STORE_OPERATION_DESCRIBE_PHYSICAL_HEADROOM] {
            with_peer_provider_operation(1, None, Some(operation),
                |ledger, life, endpoints, instance, endpoint, request| {
                    let (_, current) = current_local_workspace_provider(
                        ledger, life, endpoints, instance, 1).unwrap();
                    let mut wire = peer_target_wire(instance, current, request);
                    wire.origin.subject_role = shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS[
                        shared::system_boot::C3_AUDIT_ROOT_INDEX as usize];
                    assert_eq!(wire.inline_count, 0);
                    let (selected, _) = preflight_local_workspace_peer_target(
                        ledger, life, endpoints, instance, wire)
                        .unwrap_or_else(|status| panic!("operation {}: {status:?}", operation.0));
                    assert_eq!(selected, endpoint);
                });
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn ordinary_normal_peer_source_survives_codec_invocation_and_selects_only_raw9() {
        use crate::production_runtime::{current_local_workspace_provider,
            preflight_local_workspace_peer_target,local_workspace_peer_invocation_binding};
        use shared::{caller_source::CallerSource,raw_store_caller_bindings::{CallerBinding,CallerBindings},
            boot_policy::{M1RawStoreCaller,M1RawStoreCallerBinding,M1RawStorePolicyProfile,M1RawStoreRootBuildProfile,M1_RAW_STORE_CALLERS},
            kernel_abi::{ReceivedSubjectKind,ReceivedIssuerKind},local_workspace_channel::{Request,BorrowCopy}};
        // This receiver fixture has a real local provider/route/policy. The foreign facts below
        // model one protected source-gate observation, not a foreign local Process or Guest run.
        with_peer_provider_operation(1,None,Some(shared::raw_store_service::RAW_STORE_OPERATION_COMMIT_OBJECT_PUT),|ledger,life,endpoints,instance,endpoint,request| {
            let (_,current)=current_local_workspace_provider(ledger,life,endpoints,instance,1).unwrap();
            let mut wire=peer_target_wire(instance,current,request);
            wire.origin.subject_kind=ReceivedSubjectKind::System;
            wire.origin.issuer_kind=ReceivedIssuerKind::Assembler;
            wire.origin.subject_primary=71;wire.origin.issuer_revision=71;wire.origin.subject_role=wire.origin.package_instance_id;
            let source=CallerSource::new([0xED;32],3).unwrap();wire.caller_source=Some(source);
            wire.operation=shared::raw_store_service::RAW_STORE_OPERATION_COMMIT_OBJECT_PUT;
            wire.inline_count=1;wire.inline_words=[9,0];wire.descriptor_word_count=0;
            wire.descriptor_words.fill(0);wire.copy=BorrowCopy::None;
            let mut bytes=[0;shared::local_workspace_channel::MAX_REQUEST_BYTES];
            let n=wire.encode(&mut bytes).unwrap();let decoded=Request::decode(&bytes[..n]).unwrap();
            assert_eq!(decoded,wire);
            let (_,policy)=preflight_local_workspace_peer_target(ledger,life,endpoints,instance,decoded).unwrap();
            let route=endpoints.route(endpoint).unwrap();
            let channel=shared::local_workspace_channel::binding::ChannelBinding { peer_startup_checkpoint: None,machine_epoch:wire.binding.machine_epoch,
                channel_generation:wire.binding.channel_generation,local:instance,peer:wire.binding.source,
                peer_exports:shared::local_workspace_channel::binding::NO_ADVERTISEMENTS};
            let binding=local_workspace_peer_invocation_binding(channel,decoded,endpoint,route,
                life.sealed_caller(route.provider).unwrap(),policy,Deadline::new(10,3)).unwrap();
            let mut waits=crate::wait::WaitCore::<4,8,4>::new();
            let mut arena=InvocationArena::<4>::with_audit_capacity_for_test(16,&mut waits);
            let mut authority=InvocationAuthority::new(&mut arena,&mut waits);
            let invocation=authority.create(binding,Deadline::new(10,3)).unwrap();
            let context=authority.call_context(invocation).unwrap();
            assert_eq!(context.peer_source,Some(source));assert_eq!(context.current_sender.local(),None);
            assert_eq!(authority.reply_binding(invocation).unwrap().caller,None);
            let envelope=crate::ipc_core::prepare_received_invocation_envelope(true,context.call,None,endpoint,
                route.endpoint_epoch,context,authority.request(invocation).unwrap(),0,
                [shared::kernel_abi::RawHandle::INVALID;shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize]).unwrap();
            assert!(matches!(shared::raw_store_service::RawStoreEndpointRequest::decode(envelope),
                Ok(shared::raw_store_service::RawStoreEndpointRequest::CommitObjectPut {operation_id:9})));
            let rows=M1_RAW_STORE_CALLERS.map(|caller|M1RawStoreCallerBinding {caller,
                domain:shared::raw_store::RawStoreDomainId::new(caller as u64).unwrap(),operation_mask:375});
            let profile=M1RawStoreRootBuildProfile::new(M1RawStorePolicyProfile::new(&rows).unwrap(),6,5,10,11,2,11).unwrap();
            let mut configured=[0;shared::raw_store_caller_bindings::MAX_BYTES];
            let n=shared::raw_store_caller_bindings::encode(&[CallerBinding {caller:M1RawStoreCaller::NormalEnvironment,source}],&mut configured).unwrap();
            let configured=CallerBindings::parse(&configured[..n]).unwrap();
            assert_eq!(configured.authorize_local(profile,envelope,context.peer_source.unwrap(),1).unwrap().raw(),9);
            assert!(configured.authorize_local(profile,envelope,CallerSource::new([0xEE;32],3).unwrap(),1).is_none());
            let mut wrong=envelope;wrong.current_sender.workspace_id=1;wrong.origin=wrong.current_sender;
            assert!(configured.authorize_local(profile,wrong,source,1).is_none());
            let mut missing=wire;missing.caller_source=None;assert!(missing.validate().is_err());
            let mut invalid=binding;invalid.peer_source=None;
            assert_eq!(authority.create(invalid,Deadline::new(11,3)),Err(KernelStatus::InvalidDescriptor));
            authority.publish_dispatched(invocation,Deadline::new(11,3)).unwrap();
            authority.provider_died(route.provider,Deadline::new(12,3)).unwrap();
            authority.release(invocation);
        });
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn local_workspace_peer_target_cached_observation_cannot_rescue_withdrawn_owners() {
        use crate::production_runtime::{
            current_local_workspace_provider, preflight_local_workspace_peer_target,
        };
        for index in 0..2 {
            for variant in 0..7 {
                with_peer_provider(
                    index,
                    None,
                    |ledger, life, endpoints, instance, endpoint, request| {
                        let (_, cached) = current_local_workspace_provider(
                            ledger, life, endpoints, instance, index,
                        )
                        .unwrap();
                        let wire = peer_target_wire(instance, cached, request);
                        let process = endpoints.route(endpoint).unwrap().provider;
                        let root_index = if index == 0 {
                            shared::system_boot::PACKAGE_ROOT_INDEX
                        } else {
                            shared::system_boot::C3_RAW_STORE_ROOT_INDEX as usize
                        };
                        match variant {
                            0 => ledger.ready_mask = 0,
                            1 => ledger.start_sequences[root_index] += 1,
                            2 => ledger.source_lease = None,
                            3 => ledger.phase = BootGenerationPhase::Unhealthy,
                            4 => {
                                life.live_handles(process)
                                    .unwrap()
                                    .restrict(
                                        shared::kernel_abi::RawHandle::new(
                                            1,
                                            1,
                                            HandleType::Endpoint,
                                        )
                                        .unwrap(),
                                        GrantBounds::new(Rights::NONE, Deadline::new(150, 3), 8, 0),
                                    )
                                    .unwrap();
                            }
                            5 => {
                                endpoints.provider_died(endpoint, process).unwrap();
                            }
                            6 => {
                                life.live_handles(process)
                                    .unwrap()
                                    .close(
                                        shared::kernel_abi::RawHandle::new(
                                            1,
                                            1,
                                            HandleType::Endpoint,
                                        )
                                        .unwrap(),
                                        endpoints,
                                    )
                                    .unwrap();
                            }
                            _ => unreachable!(),
                        }
                        let table = life.handles(process).unwrap().snapshot_id();
                        let health = ledger.health();
                        let sequence = ledger.transition_sequence;
                        assert!(
                            preflight_local_workspace_peer_target(
                                ledger, life, endpoints, instance, wire
                            )
                            .is_err(),
                            "variant {variant}"
                        );
                        assert_eq!(life.handles(process).unwrap().snapshot_id(), table);
                        assert_eq!(ledger.health(), health);
                        assert_eq!(ledger.transition_sequence, sequence);
                    },
                );
            }
        }
    }

    // Source/role projection only. This fixture is not a published lifecycle or a guest boot.
    pub(super) fn runtime_role_fixture(local: Option<bool>) -> BootGenerationLedger {
        use shared::{
            boot_bundle::{BootBundleSourceLeaseReceipt, M1LocalSourceIdentity},
            boot_private_handoff::BootInventoryBindingFacts,
            system_boot::*,
        };
        let generation = BootGenerationId::new(7).unwrap();
        let identity = local.map(|system| {
            M1LocalSourceIdentity::new(
                1,
                1,
                4,
                [0x31; 32],
                system,
                12,
                if system { 4096 } else { 8192 },
                4096,
                [0x32; 32],
            )
            .unwrap()
        });
        let source = identity
            .map(BootBundleSourceLeaseReceipt::from_m1_local)
            .unwrap_or_else(|| {
                BootBundleSourceLeaseReceipt::new(1, 1, 4, 4096, [0x32; 32]).unwrap()
            });
        let mut roles = [0; MAX_BOOT_ROOTS];
        let count = if let Some(system) = local {
            let clients = m1_mm_client_contract(system);
            for (index, row) in clients.iter().enumerate() {
                roles[index] = row.root_role_id;
            }
            clients.len()
        } else {
            #[cfg(feature = "c4-memory-import")]
            let approved = &QEMU_VIRT_M1_ROOT_ROLE_IDS[..];
            #[cfg(not(feature = "c4-memory-import"))]
            let approved = &C3_ROOT_ROLE_IDS[..];
            roles[..approved.len()].copy_from_slice(approved);
            approved.len()
        };
        let mut roots = [None; MAX_BOOT_ROOTS];
        let layout = testutil::fixture_boot_layout(
            crate::lifecycle::LaunchOperationId::new(901).unwrap(),
            boot_assembly(),
        );
        for index in 0..count {
            roots[index] = Some(boot_root_blueprint(
                index as u32,
                RootRoleId::new(roles[index]).unwrap(),
                0,
                layout,
                0,
            ));
        }
        let mut ledger = BootGenerationLedger::new();
        ledger.generation = Some(generation);
        BootGenerationPolicyRegistry::init_into(&mut ledger.invocation_policies, generation);
        ledger.policy_generation = Some(generation);
        ledger.source_lease = Some(source);
        ledger.blueprint = Some(boot_generation_blueprint_for_test(
            [0x32; 32],
            count as u32,
            0,
            1,
            BootGenerationRequirements::default(),
            roots,
        ));
        let facts = BootInventoryBindingFacts::new(
            7, 1, 1, 4, [0x32; 32], [0x41; 32], [0x42; 32], [0x43; 32], 9, 2,
            1_000_003,
        )
        .unwrap()
        .with_m1_local_source(identity)
        .unwrap();
        ledger.inventory_bound = Some(BootInventoryBoundReceipt::from_test(facts, 4096, 1, 1));
        ledger.phase = BootGenerationPhase::Active;
        ledger
    }

    #[cfg(feature = "c4-memory-import")]
    fn audit_bulk_owner_fixture(
        local: Option<bool>,
        root_index: usize,
        entry_contract: EntryContractId,
        role_override: Option<RootRoleId>,
        ready: bool,
    ) -> (BootGenerationLedger, StartFact) {
        bulk_window_owner_fixture(
            local,
            root_index,
            entry_contract,
            role_override,
            ready,
            None,
        )
    }

    #[cfg(feature = "c4-memory-import")]
    fn bulk_window_owner_fixture(
        local: Option<bool>,
        root_index: usize,
        entry_contract: EntryContractId,
        role_override: Option<RootRoleId>,
        ready: bool,
        bulk_policy: Option<(u32, [u8; 32])>,
    ) -> (BootGenerationLedger, StartFact) {
        let mut ledger = runtime_role_fixture(local);
        let previous = ledger.blueprint.unwrap();
        let mut roots = core::array::from_fn(|index| previous.root(index));
        let mut root = roots[root_index].expect("machine-approved root exists");
        root.entry_contract = entry_contract;
        if let Some(role) = role_override {
            root.role = role;
        }
        if let Some((count, digest)) = bulk_policy {
            root.bulk_buffer_window_count = count;
            root.bulk_buffer_window_policy_digest = digest;
        }
        roots[root_index] = Some(root);
        ledger.blueprint = Some(boot_generation_blueprint_for_test(
            previous.bundle_digest,
            previous.root_count,
            previous.pm_root_index,
            previous.mm_root_index,
            previous.requirements,
            roots,
        ));

        let generation = ledger.generation.unwrap();
        let process = ObjectRef::new(HandleType::Process, 10 + root_index as u32, 1).unwrap();
        let receipt = BootRootMaterializationReceipt::from_materializer(
            generation,
            previous.bundle_digest,
            4,
            root_index as u32,
            root.role,
            boot_root_input_digest(root),
            process,
            ObjectRef::new(HandleType::Thread, 10 + root_index as u32, 1).unwrap(),
            AddressSpaceId::new(root_index as u32, 1).unwrap(),
            ObjectRef::new(HandleType::LaunchAuthority, 10 + root_index as u32, 1).unwrap(),
            None,
            crate::lifecycle::LaunchOperationId::new(901 + root_index as u64).unwrap(),
            ObjectRef::new(HandleType::StartPermit, 10 + root_index as u32, 1).unwrap(),
            BoundExecutionContext {
                subject: ExecutionSubject::BootRoot {
                    generation,
                    role: root.role,
                },
                workspace: WorkspaceGeneration {
                    workspace: WorkspaceId::new(12).unwrap(),
                    generation: 1,
                },
                package_instance: PackageInstanceId::new(50 + root_index as u64).unwrap(),
                process,
            },
            LifecycleEpoch::new(40 + root_index as u64).unwrap(),
            [0xB0; 32],
            HandleTable::<4>::new().snapshot_id(),
            1,
            1,
            [0xC0; 32],
        )
        .unwrap();
        ledger.roots[root_index] = Some(receipt);
        ledger.started_mask = 1 << root_index;
        ledger.start_sequences[root_index] = 40 + root_index as u64;
        ledger.start_lifecycle_epochs[root_index] = Some(receipt.prepared_lifecycle_epoch());

        let start = fixture_started_root_fact(&ledger, root_index);
        if ready {
            // This test-only ledger receipt helper also records the blueprint's Ready digest.
            let ready_receipt = fixture_ready_receipt(&ledger, root_index);
            ledger.record_root_ready(ready_receipt).unwrap();
        }
        (ledger, start)
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn audit_bulk_window_owner_is_exactly_ready_m1_audit_v2() {
        use shared::system_boot::{
            C3_AUDIT_ROOT_INDEX, M1_AUDIT_ENTRY_CONTRACT_ID, QEMU_VIRT_M1_ROOT_ROLE_IDS,
        };
        let index = C3_AUDIT_ROOT_INDEX as usize;
        let canonical_role = RootRoleId::new(QEMU_VIRT_M1_ROOT_ROLE_IDS[index]).unwrap();

        let (pre_ready, start) =
            audit_bulk_owner_fixture(Some(true), index, M1_AUDIT_ENTRY_CONTRACT_ID, None, false);
        assert!(pre_ready.active_pre_ready_root_runtime_facts(start).is_ok());
        assert_eq!(
            pre_ready.active_ready_root_runtime_facts(start),
            Err(KernelStatus::OperationDenied),
        );
        assert_eq!(
            pre_ready.active_bulk_window_owner_runtime_facts(start),
            Err(KernelStatus::OperationDenied),
        );

        let (ready, start) =
            audit_bulk_owner_fixture(Some(true), index, M1_AUDIT_ENTRY_CONTRACT_ID, None, true);
        let (blueprint, receipt) = ready.active_bulk_window_owner_runtime_facts(start).unwrap();
        assert!(ready.active_ready_root_runtime_facts(start).is_ok());
        assert_eq!(blueprint.root_index, index as u32);
        assert_eq!(blueprint.role, canonical_role);
        assert_eq!(blueprint.entry_contract, M1_AUDIT_ENTRY_CONTRACT_ID);
        assert_eq!(receipt.process(), start.process);
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn ordinary_bulk_window_owner_requires_exact_profile_after_system_assembler_ready() {
        use shared::system_boot as boot;
        let index = (shared::boot_policy::M1_SYSTEM_ROOT_COUNT - 1) as usize;
        let (ledger, start) = bulk_window_owner_fixture(
            Some(true),
            index,
            boot::ASSEMBLER_ENTRY_CONTRACT_ID,
            None,
            true,
            Some((3, [0x53; 32])),
        );
        let sequence = ledger.transition_sequence;
        let (root, receipt) = ledger
            .active_bulk_window_owner_runtime_facts_for_profile(
                start,
                boot::ASSEMBLER_ORDINARY_PROFILE_KEY,
            )
            .unwrap();
        assert_eq!(root.root_index, index as u32);
        assert_eq!(receipt.process(), start.process);
        assert_eq!(ledger.transition_sequence, sequence);
        // The old provenance entry remains strict; this is a profile-selected exception.
        assert_eq!(
            ledger.active_bulk_window_owner_runtime_facts(start),
            Err(KernelStatus::OperationDenied)
        );
        for key in [1, 2, 4] {
            assert_eq!(
                ledger.active_bulk_window_owner_runtime_facts_for_profile(
                    start,
                    shared::kernel_abi::BulkBufferProfileKey::new(key).unwrap(),
                ),
                Err(KernelStatus::OperationDenied)
            );
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn ordinary_bulk_window_owner_rejects_noncanonical_root_role_entry_and_policy() {
        use shared::system_boot as boot;
        let index = (shared::boot_policy::M1_SYSTEM_ROOT_COUNT - 1) as usize;
        let assembler_role =
            RootRoleId::new(boot::QEMU_VIRT_M1_ROOT_ROLE_IDS[boot::ASSEMBLER_ROOT_INDEX]).unwrap();
        for (local, root, entry, role, count, digest) in [
            (
                Some(true),
                index - 1,
                boot::ASSEMBLER_ENTRY_CONTRACT_ID,
                Some(assembler_role),
                3,
                [0x53; 32],
            ),
            (
                Some(true),
                index,
                boot::ASSEMBLER_ENTRY_CONTRACT_ID,
                Some(RootRoleId::new(99).unwrap()),
                3,
                [0x53; 32],
            ),
            (
                Some(true),
                index,
                boot::PACKAGE_ENTRY_CONTRACT_ID,
                None,
                3,
                [0x53; 32],
            ),
            (
                Some(true),
                index,
                boot::ASSEMBLER_ENTRY_CONTRACT_ID,
                None,
                0,
                [0x53; 32],
            ),
            (
                Some(true),
                index,
                boot::ASSEMBLER_ENTRY_CONTRACT_ID,
                None,
                2,
                [0x53; 32],
            ),
            (
                Some(true),
                index,
                boot::ASSEMBLER_ENTRY_CONTRACT_ID,
                None,
                4,
                [0x53; 32],
            ),
            (
                Some(true),
                index,
                boot::ASSEMBLER_ENTRY_CONTRACT_ID,
                None,
                3,
                [0; 32],
            ),
            (
                Some(false),
                (shared::boot_policy::M1_NORMAL_ROOT_COUNT - 1) as usize,
                boot::ASSEMBLER_ENTRY_CONTRACT_ID,
                None,
                3,
                [0x53; 32],
            ),
            (
                None,
                index,
                boot::ASSEMBLER_ENTRY_CONTRACT_ID,
                Some(assembler_role),
                3,
                [0x53; 32],
            ),
        ] {
            let (ledger, start) =
                bulk_window_owner_fixture(local, root, entry, role, true, Some((count, digest)));
            // Every candidate has internally matching original Start/receipt/blueprint facts.
            assert!(ledger.active_started_root_runtime_facts(start).is_ok());
            assert_eq!(
                ledger.active_bulk_window_owner_runtime_facts_for_profile(
                    start,
                    boot::ASSEMBLER_ORDINARY_PROFILE_KEY,
                ),
                Err(KernelStatus::OperationDenied)
            );
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn ordinary_bulk_window_owner_preserves_original_audit_and_pre_ready_rules() {
        use shared::system_boot as boot;
        for ready in [false, true] {
            let (audit, start) = audit_bulk_owner_fixture(
                Some(true),
                boot::C3_AUDIT_ROOT_INDEX as usize,
                boot::M1_AUDIT_ENTRY_CONTRACT_ID,
                None,
                ready,
            );
            assert_eq!(
                audit.active_bulk_window_owner_runtime_facts_for_profile(
                    start,
                    boot::ASSEMBLER_CATALOG_PROFILE_KEY,
                ),
                audit.active_bulk_window_owner_runtime_facts(start)
            );
        }
        let index = (shared::boot_policy::M1_SYSTEM_ROOT_COUNT - 1) as usize;
        let (ledger, start) = bulk_window_owner_fixture(
            Some(true),
            index,
            boot::ASSEMBLER_ENTRY_CONTRACT_ID,
            None,
            false,
            Some((3, [0x53; 32])),
        );
        for key in [
            boot::ASSEMBLER_CATALOG_PROFILE_KEY,
            boot::ASSEMBLER_RAW_PROFILE_KEY,
        ] {
            assert_eq!(
                ledger.active_bulk_window_owner_runtime_facts_for_profile(start, key),
                ledger.active_bulk_window_owner_runtime_facts(start)
            );
            assert!(ledger
                .active_bulk_window_owner_runtime_facts_for_profile(start, key)
                .is_ok());
        }
        assert_eq!(
            ledger.active_bulk_window_owner_runtime_facts_for_profile(
                start,
                boot::ASSEMBLER_ORDINARY_PROFILE_KEY,
            ),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn ordinary_bulk_window_owner_rechecks_retained_source_and_current_generation() {
        use shared::system_boot as boot;
        let index = (shared::boot_policy::M1_SYSTEM_ROOT_COUNT - 1) as usize;
        let fixture = || {
            bulk_window_owner_fixture(
                Some(true),
                index,
                boot::ASSEMBLER_ENTRY_CONTRACT_ID,
                None,
                true,
                Some((3, [0x53; 32])),
            )
        };
        let (mut ledger, start) = fixture();
        let normal = runtime_role_fixture(Some(false));
        ledger.source_lease = normal.source_lease;
        ledger.inventory_bound = normal.inventory_bound;
        assert!(ledger.active_started_root_runtime_facts(start).is_ok());
        assert_eq!(
            ledger.active_bulk_window_owner_runtime_facts_for_profile(
                start,
                boot::ASSEMBLER_ORDINARY_PROFILE_KEY,
            ),
            Err(KernelStatus::OperationDenied)
        );
        let (mut ledger, start) = fixture();
        ledger.source_lease = None;
        assert!(ledger
            .active_bulk_window_owner_runtime_facts_for_profile(
                start,
                boot::ASSEMBLER_ORDINARY_PROFILE_KEY,
            )
            .is_err());
        let (mut ledger, start) = fixture();
        ledger.generation = Some(BootGenerationId::new(2).unwrap());
        assert!(ledger
            .active_bulk_window_owner_runtime_facts_for_profile(
                start,
                boot::ASSEMBLER_ORDINARY_PROFILE_KEY,
            )
            .is_err());
        let (ledger, mut stale) = fixture();
        stale.start_commit_sequence += 1;
        assert_eq!(
            ledger.active_bulk_window_owner_runtime_facts_for_profile(
                stale,
                boot::ASSEMBLER_ORDINARY_PROFILE_KEY,
            ),
            Err(KernelStatus::StalePermit)
        );
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn audit_bulk_window_owner_rejects_legacy_contract_wrong_role_and_wrong_index() {
        use shared::system_boot::{
            AUDIT_ENTRY_CONTRACT_ID, C3_AUDIT_ROOT_INDEX, C3_RAW_STORE_ROOT_INDEX,
            M1_AUDIT_ENTRY_CONTRACT_ID, QEMU_VIRT_M1_ROOT_ROLE_IDS,
        };
        let audit_index = C3_AUDIT_ROOT_INDEX as usize;
        let canonical_role = RootRoleId::new(QEMU_VIRT_M1_ROOT_ROLE_IDS[audit_index]).unwrap();
        let wrong_role = RootRoleId::new(canonical_role.raw() + 100).unwrap();

        let (legacy, legacy_start) =
            audit_bulk_owner_fixture(Some(true), audit_index, AUDIT_ENTRY_CONTRACT_ID, None, true);
        assert_eq!(
            legacy.active_bulk_window_owner_runtime_facts(legacy_start),
            Err(KernelStatus::OperationDenied),
        );

        // Internally receipt/blueprint/StartFact-consistent, but wrong machine role. This synthetic
        // selector-edge case does not claim that the source producer could authorize this role.
        let (wrong_role_ledger, wrong_role_start) = audit_bulk_owner_fixture(
            Some(true),
            audit_index,
            M1_AUDIT_ENTRY_CONTRACT_ID,
            Some(wrong_role),
            true,
        );
        assert_eq!(
            wrong_role_ledger.active_bulk_window_owner_runtime_facts(wrong_role_start),
            Err(KernelStatus::OperationDenied),
        );

        // Another canonical M1 role carries the v2 contract but cannot own Audit's post-Ready sink.
        let (wrong_index, wrong_index_start) = audit_bulk_owner_fixture(
            Some(true),
            C3_RAW_STORE_ROOT_INDEX as usize,
            M1_AUDIT_ENTRY_CONTRACT_ID,
            None,
            true,
        );
        assert_eq!(
            wrong_index.active_bulk_window_owner_runtime_facts(wrong_index_start),
            Err(KernelStatus::OperationDenied),
        );
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn audit_bulk_window_owner_rejects_stale_start_and_terminated_root() {
        use shared::system_boot::{C3_AUDIT_ROOT_INDEX, M1_AUDIT_ENTRY_CONTRACT_ID};
        let index = C3_AUDIT_ROOT_INDEX as usize;
        let (ready, canonical) =
            audit_bulk_owner_fixture(Some(true), index, M1_AUDIT_ENTRY_CONTRACT_ID, None, true);

        let mut stale = canonical;
        stale.start_commit_sequence += 1;
        assert_eq!(
            ready.active_bulk_window_owner_runtime_facts(stale),
            Err(KernelStatus::StalePermit),
        );

        // Active + terminated cannot be a valid published health state. This exact-shaped marker
        // intentionally isolates the common validator's defensive termination rejection; it is not
        // evidence of a committed Active termination transaction.
        let mut terminated = ready;
        let root = terminated.roots[index].unwrap();
        terminated.root_termination_facts[index] = Some(TerminationFact {
            process: root.process(),
            exit: ExitOperationId::new(990).unwrap(),
            cause: TerminationCause::Fault,
            actor: TerminationActor::Kernel,
            status: 9,
            lifecycle_epoch: root.prepared_lifecycle_epoch(),
            address_space: Some(root.address_space()),
            context: Some(root.expected_context()),
            attachment_count: 0,
            attachments: [None; crate::capability::MAX_HANDLES_PER_PROCESS],
        });
        assert_eq!(
            terminated.active_bulk_window_owner_runtime_facts(canonical),
            Err(KernelStatus::StalePermit),
        );
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn audit_bulk_window_owner_rejects_a_valid_unhealthy_generation() {
        let (mut ledger, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        ledger.policy_generation = ledger.generation;
        let start = fixture_started_root_fact(&ledger, 1);
        assert_eq!(
            ledger.active_bulk_window_owner_runtime_facts(start),
            Err(KernelStatus::UnsupportedOperation),
        );
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn audit_bulk_window_owner_requires_retained_local_source() {
        for local in [Some(true), Some(false), None] {
            let (ledger, start) = audit_bulk_owner_fixture(
                local,
                shared::system_boot::C3_AUDIT_ROOT_INDEX as usize,
                shared::system_boot::M1_AUDIT_ENTRY_CONTRACT_ID,
                None,
                true,
            );
            assert!(ledger.active_started_root_runtime_facts(start).is_ok());
            assert_eq!(
                ledger.active_bulk_window_owner_runtime_facts(start).is_ok(),
                local.is_some()
            );
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn bulk_sink_provider_requires_ready_and_current_start() {
        let (mut ledger, start, _) = advertisement_ledger_fixture(1);
        let index = shared::system_boot::C3_RAW_STORE_ROOT_INDEX as usize;
        ledger.ready_mask = 0;
        ledger.ready_contract_digests[index] = [0; 32];
        assert!(ledger.active_started_root_runtime_facts(start).is_ok());
        assert_eq!(
            ledger.active_ready_root_runtime_facts(start),
            Err(KernelStatus::OperationDenied)
        );
        let ready = fixture_ready_receipt(&ledger, index);
        ledger.record_root_ready(ready).unwrap();
        assert!(ledger.active_ready_root_runtime_facts(start).is_ok());
        let mut stale = start;
        stale.start_commit_sequence += 1;
        assert_eq!(
            ledger.active_ready_root_runtime_facts(stale),
            Err(KernelStatus::StalePermit)
        );
        ledger.phase = BootGenerationPhase::Unhealthy;
        assert_eq!(
            ledger.active_ready_root_runtime_facts(start),
            Err(KernelStatus::UnsupportedOperation)
        );
    }

    #[test]
    fn runtime_source_role_projection_accepts_exact_system_normal_and_single_kernel() {
        for local in [Some(true), Some(false), None] {
            let mut ledger = runtime_role_fixture(local);
            let retained = ledger.source_lease.unwrap().m1_local_source();
            let count = ledger.blueprint.unwrap().root_count as usize;
            for phase in [BootGenerationPhase::Active, BootGenerationPhase::Unhealthy] {
                ledger.phase = phase;
                let sequence = ledger.transition_sequence;
                assert_eq!(ledger.runtime_local_source_identity(), Ok(retained));
                for index in 0..count {
                    assert_eq!(
                        ledger.runtime_root_role(index as u32),
                        Ok(ledger.blueprint.unwrap().root(index).unwrap().role)
                    );
                }
                assert_eq!(
                    ledger.runtime_root_role(count as u32),
                    Err(KernelStatus::OperationDenied)
                );
                assert_eq!(ledger.transition_sequence, sequence);
                assert_eq!(ledger.source_lease.unwrap().m1_local_source(), retained);
            }
        }
    }

    #[test]
    fn runtime_source_role_projection_rejects_missing_foreign_stale_and_index_collision() {
        use shared::{
            boot_bundle::{BootBundleSourceLeaseReceipt, M1LocalSourceIdentity},
            boot_private_handoff::BootInventoryBindingFacts,
        };
        let replace_root = |ledger: &mut BootGenerationLedger,
                            index: usize,
                            role: RootRoleId,
                            local_index: u32| {
            let blueprint = ledger.blueprint.unwrap();
            let mut roots = core::array::from_fn(|index| blueprint.root(index));
            let root = roots[index].as_mut().unwrap();
            root.role = role;
            root.root_index = local_index;
            ledger.blueprint = Some(boot_generation_blueprint_for_test(
                blueprint.bundle_digest,
                blueprint.root_count,
                blueprint.pm_root_index,
                blueprint.mm_root_index,
                blueprint.requirements,
                roots,
            ));
        };
        for local in [Some(true), Some(false), None] {
            for variant in 0..18 {
                let mut ledger = runtime_role_fixture(local);
                let last = ledger.blueprint.unwrap().root_count as usize - 1;
                let source = ledger.source_lease.unwrap();
                match variant {
                    0 => ledger.source_lease = None,
                    1 => ledger.inventory_bound = None,
                    2 => ledger.blueprint = None,
                    3 => ledger.policy_generation = None,
                    4 => ledger.generation = Some(BootGenerationId::new(8).unwrap()),
                    5 => ledger.blueprint.as_mut().unwrap().boot_attempt = 2,
                    6 => ledger.blueprint.as_mut().unwrap().physical_slot_generation = 2,
                    7 => ledger.blueprint.as_mut().unwrap().bundle_digest = [0x33; 32],
                    8 => ledger.blueprint.as_mut().unwrap().generation_sequence = 2,
                    9 => ledger.blueprint.as_mut().unwrap().trust_policy_epoch = 2,
                    10 => {
                        ledger.source_lease = Some(
                            BootBundleSourceLeaseReceipt::new(1, 1, 5, 4096, [0x32; 32]).unwrap(),
                        )
                    }
                    11 => {
                        ledger.source_lease = Some(
                            BootBundleSourceLeaseReceipt::new(1, 1, 4, 8192, [0x32; 32]).unwrap(),
                        )
                    }
                    12 => ledger.phase = BootGenerationPhase::Empty,
                    13 => ledger.phase = BootGenerationPhase::BlueprintDerived,
                    14 => {
                        replace_root(&mut ledger, last, RootRoleId::new(99).unwrap(), last as u32)
                    }
                    15 => {
                        let role = ledger.blueprint.unwrap().root(last).unwrap().role;
                        replace_root(&mut ledger, last, role, 99);
                    }
                    16 => {
                        let foreign = M1LocalSourceIdentity::new(
                            1, 1, 4, [0x31; 32], true, 13, 4096, 4096, [0x32; 32],
                        )
                        .unwrap();
                        let facts = BootInventoryBindingFacts::new(
                            7, 1, 1, 4, [0x32; 32], [0x41; 32], [0x42; 32], [0x43; 32], 9, 2,
                            1_000_003,
                        )
                        .unwrap()
                        .with_m1_local_source(Some(foreign))
                        .unwrap();
                        ledger.inventory_bound =
                            Some(BootInventoryBoundReceipt::from_test(facts, 4096, 1, 1));
                    }
                    17 => {
                        // Preserve a valid lease but remove its matching inventory binding.
                        let facts = BootInventoryBindingFacts::new(
                            7, 2, 1, 4, [0x32; 32], [0x41; 32], [0x42; 32], [0x43; 32], 9, 2,
                            1_000_003,
                        )
                        .unwrap();
                        ledger.inventory_bound =
                            Some(BootInventoryBoundReceipt::from_test(facts, 4096, 1, 1));
                    }
                    _ => unreachable!(),
                }
                let sequence = ledger.transition_sequence;
                assert!(
                    ledger.runtime_root_role(last as u32).is_err(),
                    "local={local:?}, variant={variant}"
                );
                assert_eq!(ledger.transition_sequence, sequence);
                if ![0, 10, 11].contains(&variant) {
                    assert_eq!(ledger.source_lease, Some(source));
                }
            }
        }
        for system in [true, false] {
            let mut ledger = runtime_role_fixture(Some(system));
            let index = if system { 8 } else { 3 };
            replace_root(
                &mut ledger,
                index,
                RootRoleId::new(if system { 9 } else { 4 }).unwrap(),
                index as u32,
            );
            assert_eq!(
                ledger.runtime_root_role(index as u32),
                Err(KernelStatus::StalePermit)
            );
            ledger.blueprint.as_mut().unwrap().root_count += 1;
            assert!(ledger.runtime_root_role(0).is_err());
        }
    }

    fn boot_fault_origin(fact: crate::lifecycle::StartFact) -> crate::fault::FaultOrigin {
        crate::fault::FaultOrigin {
            subject: fact.context.subject,
            workspace: fact.context.workspace.workspace,
            package_instance: fact.context.package_instance,
        }
    }

    fn boot_root_blueprint(
        root_index: u32,
        role: RootRoleId,
        dependency_mask: u16,
        layout: lifecycle::SealedLayout,
        initial_handle_count: u32,
    ) -> crate::boot_generation::BootRootBlueprint {
        let mapping_count = layout.mappings.iter().flatten().count() as u32;
        crate::boot_generation::BootRootBlueprint {
            #[cfg(feature = "c4-memory-import")]
            memory_limits: crate::boot_generation::memory_limits_for_test(),
            root_index,
            role,
            dependency_mask,
            root_image_plan_digest: [0x20 + root_index as u8; 32],
            execution_context_digest: [0x30 + root_index as u8; 32],
            initial_handle_plan_digest: [0x40 + root_index as u8; 32],
            root_image_bytes_digest: [0x50 + root_index as u8; 32],
            package_revision_digest: [0x60 + root_index as u8; 32],
            ready_contract_digest: [0x70 + root_index as u8; 32],
            entry_contract: EntryContractId::new([0x80 + root_index as u8; 16]).unwrap(),
            launch_timeout_ticks: 256 + u64::from(root_index),
            layout_window_start: layout.seal.layout_window_start,
            layout_window_end: layout.seal.layout_window_end,
            max_stack_random_padding: 0,
            mapping_count,
            startup_abi_revision: layout.seal.startup_abi_revision,
            startup_mapping_index: 3,
            startup_data_offset: layout.seal.startup_data_offset,
            startup_data_bytes: layout.seal.startup_data_bytes,
            initial_handle_count,
            immutable_image_pages: 2,
            private_image_pages: 2,
            zeroed_private_pages: 1,
            driver_dma_window_count: 0,
            driver_dma_window_policy_digest: [0; 32],
            bulk_buffer_window_count: 0,
            bulk_buffer_window_policy_digest: [0; 32],
        }
    }

    fn fixture_unpublished_view_lease<const ADDRESS_SPACES: usize>(
        fault: &mut FaultDispatchAuthority<4, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
        address_space: AddressSpaceId,
        generation: BootGenerationId,
        role: RootRoleId,
    ) -> crate::fault::UnpublishedViewLease<MAX_LAYOUT_MAPPINGS> {
        let launch =
            crate::lifecycle::LaunchOperationId::new(901 + u64::from(role.raw() - 1)).unwrap();
        let layout = testutil::fixture_boot_layout(launch, boot_assembly());
        let view = KernelMappingView::from_initial_record(
            layout.mappings[0].expect("fixture has an initial mapping"),
            MappingViewState::Active,
        );
        let token = fault
            .prepare_initial_views(
                address_space,
                InitialPagerMode::BootWired { generation, role },
                &[view],
            )
            .unwrap();
        fault.commit_initial_views(token)
    }

    /// Ordinary-termination B3e fixture. View identities/leases go through the production
    /// adoption commit; receipts use the materializer constructor. Remaining published
    /// topology (source lease, PM handoff digest, WaitCore StartPermit sources) is fully
    /// isomorphic. A hand-empty phase/mask/termination tuple is not evidence.
    fn root_termination_fixture(
        phase: BootGenerationPhase,
    ) -> (
        BootGenerationLedger,
        ObjectRef,
        WaitSourceId,
        WaitCore<4, 4, 4>,
        TerminationFact,
    ) {
        root_termination_fixture_with_dependencies::<4>(phase, &[0, 0, 0], 0b111, 0b011)
    }

    #[test]
    fn issuer_capacity_receipt_retains_exact_ref_and_rejects_cross_root_aliases() {
        // Synthetic ledger controls only; lifecycle tests separately exercise real reservations.
        for first in [0, 1] {
            let second_index = 1 - first;
            let (mut ledger, _, _, _, _) = root_termination_fixture(BootGenerationPhase::Active);
            let mut root = ledger.roots[first].unwrap();
            let pages = ledger.blueprint.unwrap().root(first).unwrap().resident_pages();
            root.resident_pages = pages;
            root.resident_attachments = pages;
            let issuer = ObjectRef::new(HandleType::LaunchAuthority, 8, 3).unwrap();
            let digest = |receipt| {
                let mut hasher = blake3::Hasher::new();
                hash_root_materialization_receipt(&mut hasher, receipt);
                *hasher.finalize().as_bytes()
            };
            let original = digest(root);
            root.system_issuer = Some(issuer);
            assert_ne!(digest(root), original);
            let bound = digest(root);
            root.system_issuer = Some(ObjectRef::new(HandleType::LaunchAuthority, 8, 4).unwrap());
            assert_ne!(digest(root), bound);
            root.system_issuer = Some(issuer);
            ledger.roots[first] = None;
            ledger.phase = BootGenerationPhase::CapacityReserved;
            let mut alias = root;
            alias.system_issuer = Some(ledger.roots[second_index].unwrap().launch_authority);
            let before = (ledger.phase, ledger.transition_sequence, ledger.roots);
            assert_eq!(ledger.record_root_materialized(alias), Err(BootGenerationLedgerError::InvalidRootReceipt));
            assert_eq!((ledger.phase, ledger.transition_sequence, ledger.roots), before);
            ledger.record_root_materialized(root).unwrap();
            assert_eq!(ledger.root_materialization_receipt(first).unwrap().system_issuer(), Some(issuer));
            assert_eq!(ledger.preflight_root(root.generation, first as u32).unwrap().system_issuer(), Some(issuer));
            let mut second = ledger.roots[second_index].take().unwrap();
            let pages = ledger.blueprint.unwrap().root(second_index).unwrap().resident_pages();
            second.resident_pages = pages;
            second.resident_attachments = pages;
            ledger.phase = BootGenerationPhase::CapacityReserved;
            for alias in [issuer, root.launch_authority,
                ObjectRef::new(HandleType::LaunchAuthority, issuer.slot, issuer.generation + 1).unwrap()] {
                let mut rejected = second;
                rejected.system_issuer = Some(alias);
                let before = (ledger.phase, ledger.transition_sequence, ledger.roots);
                assert_eq!(ledger.record_root_materialized(rejected), Err(BootGenerationLedgerError::InvalidRootReceipt));
                assert_eq!((ledger.phase, ledger.transition_sequence, ledger.roots), before);
            }
            let mut rejected = second;
            rejected.launch_authority = issuer;
            let before = (ledger.phase, ledger.transition_sequence, ledger.roots);
            assert_eq!(ledger.record_root_materialized(rejected), Err(BootGenerationLedgerError::InvalidRootReceipt));
            assert_eq!((ledger.phase, ledger.transition_sequence, ledger.roots), before);
        }
    }

    /// Finite ledger controls use the same receipt/adoption path with a larger test-only DAG.
    /// This does not mint Lifecycle objects or establish a native M1 bundle/producer proof.
    fn root_termination_fixture_with_dependencies<const SLOTS: usize>(
        phase: BootGenerationPhase,
        dependencies: &[u16],
        foundation_mask: u16,
        started_mask: u16,
    ) -> (
        BootGenerationLedger,
        ObjectRef,
        WaitSourceId,
        WaitCore<4, SLOTS, 4>,
        TerminationFact,
    ) {
        assert!(dependencies.len() >= 3 && dependencies.len() <= SLOTS);
        assert!(dependencies.len() <= MAX_BOOT_ROOTS);
        let root_count = dependencies.len() as u32;
        let generation = BootGenerationId::new(91).unwrap();
        let mut roots = [None; MAX_BOOT_ROOTS];
        let mut receipts = [None; MAX_BOOT_ROOTS];
        let mut ordinary_process = ObjectRef::new(HandleType::Process, 11, 1).unwrap();
        for index in 0..root_count {
            let role = RootRoleId::new(u64::from(index + 1)).unwrap();
            let launch = crate::lifecycle::LaunchOperationId::new(901 + u64::from(index)).unwrap();
            let mut layout = testutil::fixture_boot_layout(launch, boot_assembly());
            layout.seal.pager = InitialPagerMode::BootWired { generation, role };
            let blueprint =
                boot_root_blueprint(index, role, dependencies[index as usize], layout, 0);
            let process =
                ObjectRef::new(HandleType::Process, 10 + index, 1).expect("valid process");
            let thread = ObjectRef::new(HandleType::Thread, 10 + index, 1).unwrap();
            let authority = ObjectRef::new(HandleType::LaunchAuthority, 10 + index, 1).unwrap();
            let permit = ObjectRef::new(HandleType::StartPermit, 10 + index, 1).unwrap();
            let context = BoundExecutionContext {
                subject: ExecutionSubject::BootRoot { generation, role },
                workspace: WorkspaceGeneration {
                    workspace: WorkspaceId::new(20).unwrap(),
                    generation: 1,
                },
                package_instance: PackageInstanceId::new(u64::from(index + 1)).unwrap(),
                process,
            };
            roots[index as usize] = Some(blueprint);
            receipts[index as usize] = Some(
                BootRootMaterializationReceipt::from_materializer(
                    generation,
                    [0xA5; 32],
                    1,
                    index,
                    role,
                    boot_root_input_digest(blueprint),
                    process,
                    thread,
                    AddressSpaceId::new(10 + index, 1).unwrap(),
                    authority,
                    None,
                    launch,
                    permit,
                    context,
                    LifecycleEpoch::new(40 + u64::from(index)).unwrap(),
                    [0xB0 + index as u8; 32],
                    HandleTable::<4>::new().snapshot_id(),
                    1,
                    1,
                    [0xC0 + index as u8; 32],
                )
                .unwrap(),
            );
            if index == 1 {
                ordinary_process = process;
            }
        }
        let mut blueprint = boot_generation_blueprint_for_test(
            [0xA5; 32],
            root_count,
            0,
            2,
            crate::boot_generation::BootGenerationRequirements {
                root_processes: root_count,
                root_threads: root_count,
                root_address_spaces: root_count,
                root_start_permits: root_count,
                root_launch_authorities: root_count,
                ..crate::boot_generation::BootGenerationRequirements::default()
            },
            roots,
        );
        blueprint.foundation_root_mask = foundation_mask;
        let mut ledger = BootGenerationLedger::new();
        ledger.generation = Some(generation);
        ledger.blueprint = Some(blueprint);
        ledger.roots = receipts;
        ledger.source_lease = Some(
            shared::boot_bundle::BootBundleSourceLeaseReceipt::new(1, 1, 1, 1, [0xA5; 32]).unwrap(),
        );
        ledger.phase = BootGenerationPhase::InventoryBound;
        let mut fault = FaultDispatchAuthority::<4, SLOTS, MAX_LAYOUT_MAPPINGS>::armed_for_test();
        let mut identities = [None; MAX_BOOT_ROOTS];
        let mut leases = [const { None }; MAX_BOOT_ROOTS];
        for index in 0..root_count as usize {
            let root = ledger.roots[index].unwrap();
            let address_space = AddressSpaceId::new(index as u32, 1).unwrap();
            let lease =
                fixture_unpublished_view_lease(&mut fault, address_space, generation, root.role());
            let mut receipt = root;
            receipt.address_space = address_space;
            ledger.roots[index] = Some(receipt);
            identities[index] = Some(RootViewLeaseAdoptionIdentity {
                address_space,
                pager_mode: lease.pager_mode(),
                digest: lease.digest(),
                count: lease.count(),
            });
            leases[index] = Some(lease);
        }
        let adoption = ledger
            .preflight_root_view_lease_adoption(generation, identities)
            .expect("fixture identities are production-shaped");
        ledger.commit_root_view_lease_adoption(adoption, leases);
        ledger.started_mask = started_mask;
        for index in 0..root_count as usize {
            if started_mask & (1u16 << index) != 0 {
                ledger.start_sequences[index] = 40 + index as u64;
                ledger.start_lifecycle_epochs[index] =
                    Some(ledger.roots[index].unwrap().prepared_lifecycle_epoch());
            }
        }
        let pm = ledger.roots[0].unwrap();
        let pinned_permit_mask =
            all_roots_mask(blueprint.root_count) & !(1 << blueprint.pm_root_index);
        ledger.pm_handoff = Some(BootPmHandoffReceipt {
            generation,
            bundle_digest: blueprint.bundle_digest,
            pm_process: pm.process(),
            pm_initial_table: pm.initial_handle_table,
            pinned_permit_mask,
            handoff_digest: boot_pm_handoff_digest(
                generation,
                blueprint.bundle_digest,
                pm.process(),
                pm.initial_handle_table,
                pinned_permit_mask,
                &ledger.roots,
                blueprint.root_count,
                blueprint.pm_root_index,
            ),
        });
        for index in 0..root_count as usize {
            if started_mask & (1u16 << index) != 0 {
                fault.rollback_unpublished_views(
                    ledger.root_view_journal[index]
                        .take()
                        .and_then(RootViewJournalEntry::into_unpublished)
                        .unwrap(),
                );
            }
        }
        if phase != BootGenerationPhase::Active {
            fault.rollback_unpublished_views(
                ledger.root_view_journal[2]
                    .take()
                    .and_then(RootViewJournalEntry::into_unpublished)
                    .unwrap(),
            );
        }
        ledger.phase = phase;
        if phase == BootGenerationPhase::Unhealthy {
            ledger.unhealthy = Some(BootGenerationFirstFailure::Root {
                root_index: 2,
                reason: BootGenerationUnhealthyReason::RootStartFailed,
            });
        }
        let mut waits = WaitCore::new();
        let source = waits.create_source().unwrap();
        ledger.start_permit_wait_sources[1] = Some(waits.create_source().unwrap());
        ledger.start_permit_wait_sources[2] = Some(source);
        for index in 3..root_count as usize {
            ledger.start_permit_wait_sources[index] = Some(waits.create_source().unwrap());
        }
        let termination = TerminationFact {
            process: ordinary_process,
            exit: ExitOperationId::new(700).unwrap(),
            cause: TerminationCause::Fault,
            actor: TerminationActor::Kernel,
            status: 9,
            lifecycle_epoch: LifecycleEpoch::new(41).unwrap(),
            address_space: Some(ledger.roots[1].unwrap().address_space()),
            context: Some(ledger.roots[1].unwrap().expected_context()),
            attachment_count: 0,
            attachments: [None; crate::capability::MAX_HANDLES_PER_PROCESS],
        };
        if phase == BootGenerationPhase::Unhealthy {
            let root = ledger.roots[2].unwrap();
            ledger.root_termination_facts[2] = Some(TerminationFact {
                process: root.process(),
                exit: ExitOperationId::new(701).unwrap(),
                cause: TerminationCause::StartFailed,
                actor: TerminationActor::Kernel,
                status: 8,
                lifecycle_epoch: root.prepared_lifecycle_epoch(),
                address_space: Some(root.address_space()),
                context: Some(root.expected_context()),
                attachment_count: 0,
                attachments: [None; crate::capability::MAX_HANDLES_PER_PROCESS],
            });
            assert!(waits
                .publish_terminal_readiness(source, START_PERMIT_READY_TERMINAL)
                .unwrap()
                .as_slice()
                .is_empty());
        }
        (ledger, ordinary_process, source, waits, termination)
    }

    fn fixture_started_root_fact(ledger: &BootGenerationLedger, root_index: usize) -> StartFact {
        let receipt = ledger.root_materialization_receipt(root_index).unwrap();
        StartFact {
            process: receipt.process(),
            thread: receipt.thread(),
            launch: receipt.launch_operation(),
            lifecycle_epoch: receipt.prepared_lifecycle_epoch(),
            initial_grant_digest: InitialGrantDigest::from_bytes([0xD1; 32]),
            initial_layout_seal_digest: receipt.final_layout_digest(),
            address_space: receipt.address_space(),
            issuer: PermitIssuer::BootServiceSet {
                generation: receipt.generation(),
            },
            context: receipt.expected_context(),
            abi_revision: KERNEL_ABI_REVISION,
            start_commit_sequence: 40 + root_index as u64,
        }
    }

    fn seed_dependency_fixture(
        started_mask: u16,
    ) -> (
        BootGenerationLedger,
        ObjectRef,
        WaitSourceId,
        WaitCore<4, 6, 4>,
        TerminationFact,
    ) {
        root_termination_fixture_with_dependencies::<6>(
            BootGenerationPhase::Active,
            &[0, 0, 0, 1 << 1, 1 << 3, 0],
            (1 << 0) | (1 << 2),
            started_mask,
        )
    }

    fn fixture_ready_receipt(ledger: &BootGenerationLedger, index: usize) -> BootRootReadyReceipt {
        let root = ledger.roots[index].unwrap();
        BootRootReadyReceipt::from_ready_gate(
            root.generation(),
            index as u32,
            root.process(),
            ledger.start_sequences[index],
            ledger
                .blueprint
                .unwrap()
                .root(index)
                .unwrap()
                .ready_contract_digest,
        )
        .unwrap()
    }

    #[test]
    fn seed_loss_blocks_transitive_dependents_and_preserves_ready_history_and_independent_wait() {
        let (mut ledger, process, _source, mut waits, termination) = seed_dependency_fixture(0b11);
        let ready = fixture_ready_receipt(&ledger, 1);
        let _ = ledger
            .record_root_ready_with_wait(ready, &mut waits)
            .unwrap();
        let dependent_source = ledger.start_permit_wait_sources[3].unwrap();
        let independent_source = ledger.start_permit_wait_sources[5].unwrap();
        let independent_before = waits.source_snapshot(independent_source).unwrap();
        let mut wait_handles = [None; 2];
        for (index, source) in [dependent_source, independent_source]
            .into_iter()
            .enumerate()
        {
            let thread = ThreadKey::new(2 + index as u32, 1).unwrap();
            waits.bind_thread(thread).unwrap();
            let WaitStart::Prepared(wait) = waits
                .prepare_wait(
                    thread,
                    &[WaitSpec {
                        source,
                        interests: START_PERMIT_READY_TERMINAL,
                        observed_sequence: waits.source_snapshot(source).unwrap().0,
                        user_key: index as u64,
                    }],
                    Deadline::new(90, 3),
                    Deadline::new(80, 3),
                )
                .unwrap()
            else {
                panic!("each terminal observer must initially block")
            };
            assert_eq!(
                waits.commit_wait(wait, Deadline::new(81, 3)),
                Ok(WaitCommit::Waiting)
            );
            wait_handles[index] = Some(wait);
        }
        let plan = ledger
            .preflight_root_loss_with_wait(process, &waits)
            .unwrap();
        let result = ledger.commit_root_termination_with_wait(plan, termination, &mut waits);
        assert_eq!(result.wakes().as_slice(), &[wait_handles[0].unwrap()]);
        assert_eq!(waits.registration_count(), 1);
        assert_eq!(
            waits.source_snapshot(independent_source),
            Ok(independent_before)
        );
        assert_eq!(ledger.phase(), BootGenerationPhase::Active);
        assert_eq!(ledger.unhealthy, None);
        assert_eq!(
            ledger.unavailable_roots_after_failure(None),
            (1 << 1) | (1 << 3) | (1 << 4)
        );
        assert_eq!(ledger.started_mask, 0b11);
        assert_eq!(ledger.ready_mask, 1 << 1);
        for index in [3, 4] {
            assert_eq!(
                waits.source_snapshot(ledger.start_permit_wait_sources[index].unwrap()),
                Ok((u64::MAX, START_PERMIT_READY_TERMINAL))
            );
            assert!(matches!(
                ledger.preflight_root_start_with_wait(
                    ledger.generation.unwrap(),
                    ledger.roots[0].unwrap().process(),
                    index as u32,
                    &waits
                ),
                Err(BootGenerationLedgerError::DependencyNotReady)
            ));
        }
        assert!(ledger
            .preflight_root_start_with_wait(
                ledger.generation.unwrap(),
                ledger.roots[0].unwrap().process(),
                5,
                &waits
            )
            .is_ok());
        let before = ledger.transition_sequence;
        assert!(ledger
            .record_root_ready_with_wait(ready, &mut waits)
            .unwrap()
            .wakes()
            .as_slice()
            .is_empty());
        assert_eq!(ledger.transition_sequence, before);
        let replay = ledger
            .preflight_root_loss_with_wait(process, &waits)
            .unwrap();
        let mut wrong = termination;
        wrong.status += 1;
        assert_eq!(
            ledger.revalidate_root_termination_commit(&replay.state, wrong),
            Err(BootGenerationLedgerError::InvalidFailureFact)
        );
        let result = ledger.commit_root_termination_with_wait(replay, termination, &mut waits);
        assert!(result.wakes().as_slice().is_empty());
        assert_eq!(ledger.transition_sequence, before);
        assert_eq!(waits.registration_count(), 1);
        assert_eq!(ledger.validate_published_health_consistency(), Ok(()));
    }

    #[test]
    fn seed_start_failed_keeps_independent_start_available_without_started_or_ready_bits() {
        let (mut ledger, process, _source, mut waits, mut termination) = seed_dependency_fixture(1);
        let plan = ledger
            .preflight_root_start_with_wait(
                ledger.generation.unwrap(),
                ledger.roots[0].unwrap().process(),
                1,
                &waits,
            )
            .unwrap();
        termination.cause = TerminationCause::StartFailed;
        // This finite control exercises the ledger tail. The native composite must separately
        // prove the actual Lifecycle failure and producer rollback before reaching this tail.
        ledger.root_view_journal[1] = None;
        let result = ledger.commit_unstarted_root_failure_with_wait(
            plan.failure_plan(),
            termination,
            &mut waits,
        );
        assert_eq!(result.value().unhealthy, None);
        assert_eq!(ledger.phase(), BootGenerationPhase::Active);
        assert_eq!(ledger.started_mask, 1);
        assert_eq!(ledger.ready_mask, 0);
        assert_eq!(ledger.root_termination_fact(process), Ok(Some(termination)));
        for index in [1, 3, 4] {
            assert_eq!(
                waits.source_snapshot(ledger.start_permit_wait_sources[index].unwrap()),
                Ok((u64::MAX, START_PERMIT_READY_TERMINAL))
            );
        }
        assert!(ledger
            .preflight_root_start_with_wait(
                ledger.generation.unwrap(),
                ledger.roots[0].unwrap().process(),
                5,
                &waits
            )
            .is_ok());
        assert_eq!(ledger.validate_published_health_consistency(), Ok(()));
    }

    #[test]
    fn blocked_started_seed_rejects_new_ready_and_current_service_but_retains_terminal_provenance()
    {
        let (mut ledger, process, _source, mut waits, termination) =
            seed_dependency_fixture(0b1011);
        let generation = ledger.generation.unwrap();
        BootGenerationPolicyRegistry::init_into(&mut ledger.invocation_policies, generation);
        ledger.policy_generation = Some(generation);
        let ready = fixture_ready_receipt(&ledger, 1);
        let _ = ledger
            .record_root_ready_with_wait(ready, &mut waits)
            .unwrap();
        let blocked_ready = fixture_ready_receipt(&ledger, 3);
        let blocked_start = fixture_started_root_fact(&ledger, 3);
        assert!(ledger
            .active_started_root_runtime_facts(blocked_start)
            .is_ok());
        let plan = ledger
            .preflight_root_loss_with_wait(process, &waits)
            .unwrap();
        let _ = ledger.commit_root_termination_with_wait(plan, termination, &mut waits);
        let before = (
            ledger.transition_sequence,
            ledger.ready_mask,
            ledger.ready_contract_digests,
        );
        assert!(matches!(
            ledger.record_root_ready_with_wait(blocked_ready, &mut waits),
            Err(BootGenerationLedgerError::InvalidReadyReceipt)
        ));
        assert_eq!(
            ledger.record_root_ready(blocked_ready),
            Err(BootGenerationLedgerError::InvalidReadyReceipt)
        );
        assert_eq!(
            ledger.active_started_root_runtime_facts(blocked_start),
            Err(KernelStatus::OperationDenied)
        );
        assert!(ledger
            .terminal_started_root_runtime_facts(blocked_start)
            .is_ok());
        assert_eq!(
            (
                ledger.transition_sequence,
                ledger.ready_mask,
                ledger.ready_contract_digests
            ),
            before
        );
    }

    #[test]
    fn seed_idle_d90_selection_and_scheduler_admission_use_exact_failure_closure() {
        // Ledger-only projection: real publication freeze, scrub and scheduler restore are
        // verified by their original owner controls, not manufactured by this finite DAG.
        let (mut ledger, process, _source, mut waits, termination) =
            seed_dependency_fixture(0b101011);
        let generation = ledger.generation.unwrap();
        BootGenerationPolicyRegistry::init_into(&mut ledger.invocation_policies, generation);
        ledger.policy_generation = Some(generation);
        let ready = fixture_ready_receipt(&ledger, 1);
        let _ = ledger
            .record_root_ready_with_wait(ready, &mut waits)
            .unwrap();
        let dependent = fixture_started_root_fact(&ledger, 3);
        let independent = fixture_started_root_fact(&ledger, 5);
        let source = ledger.preflight_root(generation, 1).unwrap();
        let foundation = ledger.preflight_root(generation, 0).unwrap();
        let before = (
            ledger.transition_sequence,
            ledger.started_mask,
            ledger.ready_mask,
        );
        assert_eq!(ledger.next_unavailable_seed_root_d90(), Ok(None));
        assert_eq!(ledger.pending_seed_root_reclaim_mask(), Ok(0));
        assert_eq!(
            ledger.preflight_started_root_execution_availability(&dependent, None),
            Ok(true)
        );
        assert_eq!(
            ledger.preflight_started_root_execution_availability(&dependent, Some(&source)),
            Ok(false)
        );
        assert_eq!(
            ledger.preflight_started_root_execution_availability(&independent, Some(&source)),
            Ok(true)
        );
        assert_eq!(
            ledger.preflight_started_root_execution_availability(&independent, Some(&foundation)),
            Ok(false)
        );
        let mut wrong_source = source;
        wrong_source.expected_process = independent.process;
        assert_eq!(
            ledger.preflight_started_root_execution_availability(&dependent, Some(&wrong_source)),
            Err(KernelStatus::StalePermit)
        );
        let mut stale_source = source;
        stale_source.transition_sequence += 1;
        let mut foreign_generation = source;
        foreign_generation.generation = BootGenerationId::new(92).unwrap();
        assert_ne!(foreign_generation.generation(), generation);
        for rejected in [&stale_source, &foreign_generation] {
            assert_eq!(
                ledger.preflight_started_root_execution_availability(&independent, Some(rejected)),
                Err(KernelStatus::StalePermit)
            );
        }
        assert_eq!(
            (
                ledger.transition_sequence,
                ledger.started_mask,
                ledger.ready_mask
            ),
            before
        );

        let loss = ledger
            .preflight_root_loss_with_wait(process, &waits)
            .unwrap();
        let _ = ledger.commit_root_termination_with_wait(loss, termination, &mut waits);
        let selected = ledger.next_unavailable_seed_root_d90().unwrap().unwrap();
        assert_eq!(selected.root_index(), 3);
        assert_eq!(
            ledger.pending_seed_root_reclaim_mask(),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(
            ledger.preflight_started_root_execution_availability(&dependent, None),
            Ok(false)
        );
        assert_eq!(
            ledger.preflight_started_root_execution_availability(&independent, None),
            Ok(true)
        );
        assert_eq!(
            ledger.next_pm_terminated_root_d90(),
            Err(KernelStatus::WrongState)
        );
        let dependent_loss = ledger
            .preflight_root_loss_with_wait(dependent.process, &waits)
            .unwrap();
        let dependent_termination = TerminationFact {
            process: dependent.process,
            exit: crate::lifecycle::FORMAL_EXIT_OPERATION,
            lifecycle_epoch: dependent.lifecycle_epoch,
            address_space: Some(dependent.address_space),
            context: Some(dependent.context),
            status: KernelStatus::ProcessExiting as u64,
            cause: TerminationCause::Killed,
            actor: TerminationActor::Kernel,
            ..termination
        };
        let _ = ledger.commit_root_termination_with_wait(
            dependent_loss,
            dependent_termination,
            &mut waits,
        );
        // Unstarted transitive root 4 awaits its PM's typed Close; independent live root 5
        // and both Foundation roots are never selected by the local D90 observer.
        assert_eq!(ledger.next_unavailable_seed_root_d90(), Ok(None));
        assert_eq!(
            ledger.pending_seed_root_reclaim_mask(),
            Ok((1 << 1) | (1 << 3))
        );
        assert_eq!(ledger.phase(), BootGenerationPhase::Active);
        assert_eq!(ledger.unhealthy, None);
        assert_eq!(ledger.started_mask, before.1);
        let mut stale = dependent;
        stale.start_commit_sequence += 1;
        assert_eq!(
            ledger.preflight_started_root_execution_availability(&stale, None),
            Err(KernelStatus::StalePermit)
        );
        ledger.root_view_identities[5].as_mut().unwrap().digest = [0; 32];
        assert_eq!(
            ledger.next_unavailable_seed_root_d90(),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn closed_terminal_seed_facet_requires_own_termination_before_later_foundation_failure() {
        for abandoned in [false, true] {
            let (mut ledger, process, _source, mut waits, termination) =
                seed_dependency_fixture(0b11);
            let plan = ledger
                .preflight_root_loss_with_wait(process, &waits)
                .unwrap();
            let _ = ledger.commit_root_termination_with_wait(plan, termination, &mut waits);
            let blocked = ledger.roots[3].unwrap();
            let blocked_source = ledger.start_permit_wait_sources[3].unwrap();
            if abandoned {
                let abandon = ledger
                    .preflight_permit_abandon_with_wait(
                        ledger.roots[0].unwrap().process(),
                        blocked.start_permit(),
                        &waits,
                    )
                    .unwrap();
                let terminal = TerminationFact {
                    process: blocked.process(),
                    exit: ExitOperationId::new(703).unwrap(),
                    cause: TerminationCause::StartFailed,
                    actor: TerminationActor::Kernel,
                    status: KernelStatus::OperationDenied as u64,
                    lifecycle_epoch: blocked.prepared_lifecycle_epoch(),
                    address_space: Some(blocked.address_space()),
                    context: Some(blocked.expected_context()),
                    attachment_count: 0,
                    attachments: [None; crate::capability::MAX_HANDLES_PER_PROCESS],
                };
                // Ledger-only typed tail control; actual producer/Close ownership is separate.
                ledger.root_view_journal[3] = None;
                let _ =
                    ledger.commit_unstarted_root_failure_with_wait(abandon, terminal, &mut waits);
            }
            waits.destroy_source(blocked_source).unwrap();
            let replacement = waits.create_source().unwrap();
            assert_eq!(replacement.slot, blocked_source.slot);
            assert_ne!(replacement.generation, blocked_source.generation);
            let replacement_before = waits.source_snapshot(replacement);
            if !abandoned {
                assert!(ledger
                    .preflight_retained_terminal_permit_sources(&waits)
                    .is_err());
                assert!(ledger
                    .preflight_root_start_with_wait(
                        ledger.generation.unwrap(),
                        ledger.roots[0].unwrap().process(),
                        2,
                        &waits
                    )
                    .is_err());
                continue;
            }
            assert_eq!(
                ledger.preflight_retained_terminal_permit_sources(&waits),
                Ok(())
            );
            let mm = ledger.roots[2].unwrap();
            let plan = ledger
                .preflight_root_start_with_wait(
                    ledger.generation.unwrap(),
                    ledger.roots[0].unwrap().process(),
                    2,
                    &waits,
                )
                .unwrap();
            let terminal = TerminationFact {
                process: mm.process(),
                exit: ExitOperationId::new(704).unwrap(),
                cause: TerminationCause::StartFailed,
                actor: TerminationActor::Kernel,
                status: KernelStatus::OperationDenied as u64,
                lifecycle_epoch: mm.prepared_lifecycle_epoch(),
                address_space: Some(mm.address_space()),
                context: Some(mm.expected_context()),
                attachment_count: 0,
                attachments: [None; crate::capability::MAX_HANDLES_PER_PROCESS],
            };
            ledger.root_view_journal[2] = None;
            let _ = ledger.commit_unstarted_root_failure_with_wait(
                plan.failure_plan(),
                terminal,
                &mut waits,
            );
            assert_eq!(ledger.phase(), BootGenerationPhase::Unhealthy);
            assert_eq!(
                ledger.unhealthy,
                Some(BootGenerationFirstFailure::Root {
                    root_index: 2,
                    reason: BootGenerationUnhealthyReason::RootStartFailed,
                })
            );
            assert_eq!(waits.source_snapshot(replacement), replacement_before);
            assert_eq!(
                waits.source_snapshot(ledger.start_permit_wait_sources[5].unwrap()),
                Ok((u64::MAX, START_PERMIT_READY_TERMINAL))
            );
            assert_eq!(ledger.validate_published_health_consistency(), Ok(()));
        }
    }

    #[test]
    fn audit_capacity_after_seed_loss_is_the_immutable_global_first_cause() {
        let (mut ledger, process, _source, mut waits, termination) = seed_dependency_fixture(0b11);
        let generation = ledger.generation.unwrap();
        BootGenerationPolicyRegistry::init_into(&mut ledger.invocation_policies, generation);
        ledger.policy_generation = Some(generation);
        let plan = ledger
            .preflight_root_loss_with_wait(process, &waits)
            .unwrap();
        let _ = ledger.commit_root_termination_with_wait(plan, termination, &mut waits);
        let fact = audit_capacity_failure(generation, false);
        let mut plan = MaybeUninit::uninit();
        unsafe {
            ledger
                .preflight_audit_capacity_failure_with_wait_into(fact, &waits, plan.as_mut_ptr())
                .unwrap()
        };
        let mut plan = unsafe { plan.assume_init() };
        ledger
            .revalidate_audit_capacity_failure_commit(&plan, &waits)
            .unwrap();
        let _ = ledger.commit_audit_capacity_failure_in_place(&mut plan, &mut waits);
        assert_eq!(ledger.phase(), BootGenerationPhase::Unhealthy);
        assert_eq!(
            ledger.unhealthy,
            Some(BootGenerationFirstFailure::AuditCapacity(fact))
        );
        let replay = ledger
            .preflight_root_loss_with_wait(process, &waits)
            .unwrap();
        let _ = ledger.commit_root_termination_with_wait(replay, termination, &mut waits);
        assert_eq!(
            ledger.unhealthy,
            Some(BootGenerationFirstFailure::AuditCapacity(fact))
        );
        assert_eq!(ledger.validate_published_health_consistency(), Ok(()));
    }

    fn entropy_key_fixture() -> (BootGenerationLedger, StartFact) {
        use shared::system_boot::{C3_ENTROPY_ROOT_INDEX, C3_ROOT_ROLE_IDS};

        let (mut ledger, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        ledger.policy_generation = ledger.generation;
        let generation = ledger.generation.unwrap();
        let index = C3_ENTROPY_ROOT_INDEX as usize;
        let role = RootRoleId::new(C3_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize]).unwrap();
        let launch = crate::lifecycle::LaunchOperationId::new(990).unwrap();
        let mut layout = testutil::fixture_boot_layout(launch, boot_assembly());
        layout.seal.pager = InitialPagerMode::BootWired { generation, role };
        let root_blueprint = boot_root_blueprint(index as u32, role, 0, layout, 0);
        let process = ObjectRef::new(HandleType::Process, 60, 1).unwrap();
        let thread = ObjectRef::new(HandleType::Thread, 60, 1).unwrap();
        let authority = ObjectRef::new(HandleType::LaunchAuthority, 60, 1).unwrap();
        let permit = ObjectRef::new(HandleType::StartPermit, 60, 1).unwrap();
        let address_space = AddressSpaceId::new(60, 1).unwrap();
        let context = BoundExecutionContext {
            subject: ExecutionSubject::BootRoot { generation, role },
            workspace: WorkspaceGeneration {
                workspace: WorkspaceId::new(20).unwrap(),
                generation: 1,
            },
            package_instance: PackageInstanceId::new(60).unwrap(),
            process,
        };
        let receipt = BootRootMaterializationReceipt::from_materializer(
            generation,
            [0xA5; 32],
            1,
            index as u32,
            role,
            boot_root_input_digest(root_blueprint),
            process,
            thread,
            address_space,
            authority,
            None,
            launch,
            permit,
            context,
            LifecycleEpoch::new(60).unwrap(),
            [0xD5; 32],
            HandleTable::<4>::new().snapshot_id(),
            1,
            1,
            [0xE5; 32],
        )
        .unwrap();
        let old_blueprint = ledger.blueprint.unwrap();
        let mut roots = [None; MAX_BOOT_ROOTS];
        for root_index in 0..3 {
            roots[root_index] = old_blueprint.root(root_index);
        }
        roots[index] = Some(root_blueprint);
        ledger.blueprint = Some(boot_generation_blueprint_for_test(
            old_blueprint.bundle_digest,
            (index + 1) as u32,
            old_blueprint.pm_root_index,
            old_blueprint.mm_root_index,
            old_blueprint.requirements,
            roots,
        ));
        ledger.roots[index] = Some(receipt);
        ledger.started_mask |= 1u16 << index;
        ledger.ready_mask |= 1u16 << index;
        ledger.start_sequences[index] = 40 + index as u64;
        ledger.start_lifecycle_epochs[index] = Some(receipt.prepared_lifecycle_epoch());
        {
            let start = fixture_started_root_fact(&ledger, index);
            (ledger, start)
        }
    }

    fn assert_key_install_rejected(
        mut ledger: BootGenerationLedger,
        mut start: StartFact,
        mutate: impl FnOnce(&mut BootGenerationLedger, &mut StartFact),
    ) {
        let mut fault = BootFault::unarmed();
        let mut callbacks = 0;
        mutate(&mut ledger, &mut start);
        assert!(ledger
            .install_boot_fault_reply_key(start, &mut fault, |output| {
                callbacks += 1;
                output.copy_from_slice(&[0xA7; 32]);
                Ok(())
            })
            .is_err());
        assert_eq!(callbacks, 0, "rejected admission must not read the key");
    }

    #[test]
    fn install_boot_fault_reply_key_is_one_shot_and_requires_canonical_entropy_root() {
        let (ledger, start) = entropy_key_fixture();
        let mut fault = BootFault::unarmed();
        let mut callbacks = 0;
        assert_eq!(
            ledger.install_boot_fault_reply_key(start, &mut fault, |output| {
                callbacks += 1;
                output.copy_from_slice(&[0xA7; 32]);
                Ok(())
            }),
            Ok(())
        );
        assert_eq!(callbacks, 1);
        assert_eq!(
            ledger.install_boot_fault_reply_key(start, &mut fault, |_| {
                callbacks += 1;
                Ok(())
            }),
            Err(KernelStatus::AlreadyCompleted)
        );
        assert_eq!(callbacks, 1, "re-arm is rejected before uaccess");

        let (mut ledger, _) = entropy_key_fixture();
        ledger.ready_mask |= 1 << 1;
        let ordinary = fixture_started_root_fact(&ledger, 1);
        assert!(ledger.active_started_root_runtime_facts(ordinary).is_ok());
        assert_key_install_rejected(ledger, ordinary, |_, _| {});

        let (ledger, start) = entropy_key_fixture();
        assert_key_install_rejected(ledger, start, |ledger, _| {
            ledger.ready_mask &= !(1u16 << 6);
        });
        let (ledger, start) = entropy_key_fixture();
        assert_key_install_rejected(ledger, start, |ledger, start| {
            start.context.subject = ExecutionSubject::BootRoot {
                generation: ledger.generation.unwrap(),
                role: RootRoleId::new(1).unwrap(),
            };
        });
        let (ledger, start) = entropy_key_fixture();
        assert_key_install_rejected(ledger, start, |_, start| {
            let old_generation = BootGenerationId::new(90).unwrap();
            let role = match start.context.subject {
                ExecutionSubject::BootRoot { role, .. } => role,
                ExecutionSubject::User(_) | ExecutionSubject::System { .. } => unreachable!(),
            };
            start.context.subject = ExecutionSubject::BootRoot {
                generation: old_generation,
                role,
            };
            start.issuer = PermitIssuer::BootServiceSet {
                generation: old_generation,
            };
        });
        let (ledger, mut start) = entropy_key_fixture();
        start.process = ObjectRef::new(HandleType::Process, 11, 1).unwrap();
        assert_key_install_rejected(ledger, start, |_, _| {});
        let (ledger, start) = entropy_key_fixture();
        assert_key_install_rejected(ledger, start, |_, start| {
            start.thread = ObjectRef::new(HandleType::Thread, 61, 1).unwrap();
        });
        let (ledger, start) = entropy_key_fixture();
        assert_key_install_rejected(ledger, start, |_, start| {
            start.address_space = AddressSpaceId::new(61, 1).unwrap();
        });
        let (ledger, start) = entropy_key_fixture();
        assert_key_install_rejected(ledger, start, |_, start| {
            start.launch = crate::lifecycle::LaunchOperationId::new(991).unwrap();
        });
        let (ledger, start) = entropy_key_fixture();
        assert_key_install_rejected(ledger, start, |_, start| {
            start.lifecycle_epoch = LifecycleEpoch::new(61).unwrap();
        });
        let (ledger, start) = entropy_key_fixture();
        assert_key_install_rejected(ledger, start, |_, start| {
            start.context.package_instance = PackageInstanceId::new(61).unwrap();
        });
        let (ledger, start) = entropy_key_fixture();
        assert_key_install_rejected(ledger, start, |_, start| {
            start.start_commit_sequence += 1;
        });
        let (ledger, start) = entropy_key_fixture();
        assert_key_install_rejected(ledger, start, |ledger, _| {
            ledger.phase = BootGenerationPhase::Unhealthy;
        });
        let (mut ledger, start) = entropy_key_fixture();
        ledger.root_termination_facts[6] = Some(TerminationFact {
            process: start.process,
            exit: ExitOperationId::new(900).unwrap(),
            cause: TerminationCause::Fault,
            actor: TerminationActor::Kernel,
            status: 1,
            lifecycle_epoch: start.lifecycle_epoch,
            address_space: Some(start.address_space),
            context: Some(start.context),
            attachment_count: 0,
            attachments: [None; crate::capability::MAX_HANDLES_PER_PROCESS],
        });
        assert_key_install_rejected(ledger, start, |_, _| {});
    }

    #[test]
    fn install_boot_fault_reply_key_rejects_bad_reads_without_poisoning_retry() {
        let (ledger, start) = entropy_key_fixture();
        let mut fault = BootFault::unarmed();
        assert_eq!(
            ledger.install_boot_fault_reply_key(start, &mut fault, |_| Ok(())),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut partial = false;
        assert_eq!(
            ledger.install_boot_fault_reply_key(start, &mut fault, |output| {
                output[0] = 0xA7;
                partial = true;
                Err(KernelStatus::InvalidDescriptor)
            }),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert!(partial);
        assert_eq!(
            ledger.install_boot_fault_reply_key(start, &mut fault, |output| {
                output.copy_from_slice(&[0xA7; 32]);
                Ok(())
            }),
            Ok(())
        );
    }

    fn post_pm_barrier_selection_fixture() -> BootGenerationLedger {
        let (mut ledger, _process, _source, _waits, mut pm_termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        ledger.policy_generation = ledger.generation;
        let mut blueprint = ledger.blueprint.unwrap();
        blueprint.mm_root_index = 1;
        ledger.blueprint = Some(blueprint);

        let ordinary = ledger.roots[2].unwrap();
        ledger.root_view_journal[2] = None;
        ledger.started_mask |= 1 << 2;
        ledger.start_sequences[2] = 42;
        ledger.start_lifecycle_epochs[2] = Some(ordinary.prepared_lifecycle_epoch());

        let pm = ledger.roots[blueprint.pm_root_index as usize].unwrap();
        pm_termination.process = pm.process();
        pm_termination.exit = ExitOperationId::new(702).unwrap();
        pm_termination.cause = TerminationCause::Fault;
        pm_termination.lifecycle_epoch = pm.prepared_lifecycle_epoch();
        pm_termination.address_space = Some(pm.address_space());
        pm_termination.context = Some(pm.expected_context());
        ledger.root_termination_facts[blueprint.pm_root_index as usize] = Some(pm_termination);
        ledger.unhealthy = Some(BootGenerationFirstFailure::Root {
            root_index: blueprint.pm_root_index,
            reason: BootGenerationUnhealthyReason::PmLost,
        });
        ledger.phase = BootGenerationPhase::Unhealthy;
        assert!(ledger.validate_published_health_consistency().is_ok());
        ledger
    }

    #[test]
    fn audit_capacity_failure_is_first_cause_wakes_and_survives_later_root_loss() {
        for acknowledged_prefix in [false, true] {
            let (mut ledger, process, source, mut waits, termination) =
                root_termination_fixture(BootGenerationPhase::Active);
            let generation = ledger.generation.unwrap();
            let fact = audit_capacity_failure(generation, acknowledged_prefix);
            assert_eq!(fact.capacity(), if acknowledged_prefix { 3 } else { 1 });
            assert_eq!(
                fact.acknowledged_cut(),
                if acknowledged_prefix { 2 } else { 0 }
            );
            assert_eq!(
                fact.attempted_sequence(),
                if acknowledged_prefix { 6 } else { 2 }
            );
            // The ledger gate also binds the installed policy generation, independently of formal routing.
            let mut rejected = MaybeUninit::uninit();
            ledger.policy_generation = None;
            assert_eq!(
                unsafe {
                    ledger.preflight_audit_capacity_failure_with_wait_into(
                        fact,
                        &waits,
                        rejected.as_mut_ptr(),
                    )
                },
                Err(BootGenerationLedgerError::InvalidFailureFact)
            );
            assert_eq!(ledger.unhealthy, None);
            ledger.policy_generation = Some(generation);
            let observer = ThreadKey::new(3, 1).unwrap();
            waits.bind_thread(observer).unwrap();
            let WaitStart::Prepared(wait) = waits
                .prepare_wait(
                    observer,
                    &[WaitSpec {
                        source,
                        interests: START_PERMIT_READY_TERMINAL,
                        observed_sequence: 0,
                        user_key: 0xA131,
                    }],
                    Deadline::new(90, 3),
                    Deadline::new(80, 3),
                )
                .unwrap()
            else {
                panic!("the unstarted permit must still be pending");
            };
            assert_eq!(
                waits.commit_wait(wait, Deadline::new(81, 3)),
                Ok(WaitCommit::Waiting)
            );
            let transition_before = ledger.transition_sequence;
            let mut prepared = MaybeUninit::uninit();
            unsafe {
                ledger
                    .preflight_audit_capacity_failure_with_wait_into(
                        fact,
                        &waits,
                        prepared.as_mut_ptr(),
                    )
                    .unwrap();
            }
            let mut prepared = unsafe { prepared.assume_init() };
            assert_eq!(prepared.wait_preview().wakes().as_slice(), &[wait]);
            assert_eq!(ledger.transition_sequence, transition_before);
            assert_eq!(ledger.unhealthy, None);
            ledger
                .revalidate_audit_capacity_failure_commit(&prepared, &waits)
                .unwrap();
            let committed =
                ledger.commit_audit_capacity_failure_in_place(&mut prepared, &mut waits);
            assert_eq!(committed.wakes().as_slice(), &[wait]);
            assert_eq!(
                committed.value().unhealthy,
                Some(BootGenerationFirstFailure::AuditCapacity(fact))
            );
            assert_eq!(ledger.transition_sequence, transition_before + 1);

            let mut replay = MaybeUninit::uninit();
            assert_eq!(
                unsafe {
                    ledger.preflight_audit_capacity_failure_with_wait_into(
                        fact,
                        &waits,
                        replay.as_mut_ptr(),
                    )
                },
                Err(BootGenerationLedgerError::WrongPhase)
            );
            let later = ledger
                .preflight_root_loss_with_wait(process, &waits)
                .unwrap();
            let later = ledger.commit_root_termination_with_wait(later, termination, &mut waits);
            assert_eq!(
                later.value().unhealthy,
                Some(BootGenerationFirstFailure::AuditCapacity(fact))
            );
            assert_eq!(ledger.root_termination_facts[1], Some(termination));
        }
    }

    #[test]
    fn audit_capacity_wait_drift_revalidation_has_no_ledger_effect() {
        let (mut ledger, _process, source, mut waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        ledger.policy_generation = ledger.generation;
        let fact = audit_capacity_failure(ledger.generation.unwrap(), false);
        let mut prepared = MaybeUninit::uninit();
        unsafe {
            ledger
                .preflight_audit_capacity_failure_with_wait_into(
                    fact,
                    &waits,
                    prepared.as_mut_ptr(),
                )
                .unwrap();
        }
        let prepared = unsafe { prepared.assume_init() };
        let before = (ledger.phase, ledger.transition_sequence, ledger.unhealthy);
        waits
            .publish_readiness(source, START_PERMIT_READY_COMMIT_ELIGIBLE)
            .unwrap();
        assert_eq!(
            ledger.revalidate_audit_capacity_failure_commit(&prepared, &waits),
            Err(BootGenerationLedgerError::WaitAuthorityRejected(
                KernelStatus::StalePermit
            ))
        );
        assert_eq!(
            (ledger.phase, ledger.transition_sequence, ledger.unhealthy),
            before
        );
    }

    fn boot_receipt(
        generation: BootGenerationId,
        blueprint: crate::boot_generation::BootRootBlueprint,
        draft: &BootRootLaunchDraft,
        layout: lifecycle::SealedLayout,
        initial_handle_table: crate::capability::HandleTableSnapshotId,
    ) -> BootRootMaterializationReceipt {
        BootRootMaterializationReceipt::from_materializer(
            generation,
            [0xA5; 32],
            1,
            blueprint.root_index,
            blueprint.role,
            boot_root_input_digest(blueprint),
            draft.process(),
            draft.thread(),
            draft.address_space(),
            draft.authority(),
            draft.system_issuer(),
            draft.launch(),
            draft.permit(),
            draft.context(),
            draft.lifecycle_epoch(),
            initial_layout_seal_digest_for_authority(&layout.seal),
            initial_handle_table,
            blueprint.resident_pages(),
            blueprint.resident_pages(),
            [0x90 + blueprint.root_index as u8; 32],
        )
        .unwrap()
    }

    #[allow(clippy::type_complexity)]
    fn build_boot_unpublished_root<
        const N: usize,
        const H: usize,
        PUB: lifecycle::ProcessPublicationAccess + lifecycle::ProcessHandleTableAccess<H>,
        const VM: usize,
    >(
        auth: &mut StartCommitAuthority<N, N, N, H, N, N, PUB, VM>,
        fault: &mut FaultDispatchAuthority<N, N, MAX_LAYOUT_MAPPINGS>,
        resident: &mut BootResident,
        generation: BootGenerationId,
        role: RootRoleId,
        launch: crate::lifecycle::LaunchOperationId,
        initial_handle_count: u32,
    ) -> (
        lifecycle::SealedLayout,
        BootRootLaunchDraft,
        crate::fault::UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>,
    ) {
        let mut layout = testutil::fixture_boot_layout(launch, boot_assembly());
        layout.seal.pager = InitialPagerMode::BootWired { generation, role };
        let space_object = auth.address_space_begin().unwrap();
        let space =
            crate::lifecycle::AddressSpaceId::new(space_object.slot, space_object.generation)
                .unwrap();
        let capacity = auth
            .reserve_boot_root_launch_capacity(space_object, generation, role, initial_handle_count)
            .unwrap();

        let mut views = [KernelMappingView::from_initial_record(
            layout.mappings[0].unwrap(),
            MappingViewState::Active,
        ); MAX_LAYOUT_MAPPINGS];
        let mut view_count = 0usize;
        for record in layout.mappings.iter().flatten().copied() {
            views[view_count] =
                KernelMappingView::from_initial_record(record, MappingViewState::Active);
            view_count += 1;
        }
        let token = fault
            .prepare_initial_views(space, layout.seal.pager, &views[..view_count])
            .unwrap();

        for record in layout.mappings.iter().flatten().copied() {
            let view = fault.initial_view(&token, record.id).unwrap();
            let page_count = usize::try_from(record.size / vm::PAGE_SIZE).unwrap();
            let mut resolved_pages = [None; 4];
            let mut installs = [const { None }; 4];
            for step in 0..page_count {
                let gva = record.base + step as u64 * vm::PAGE_SIZE;
                let object_page_index = record.binding.object_page_base + step as u64;
                let source = match record.binding.kind {
                    MappingObjectKind::SealedPackage | MappingObjectKind::FileRevision => {
                        ResidentPageSource::VerifiedImmutable
                    }
                    MappingObjectKind::Anonymous | MappingObjectKind::Stack => {
                        ResidentPageSource::OwnedInitialized
                    }
                    #[cfg(feature = "c4-memory-import")]
                    MappingObjectKind::OrdinaryOutput => panic!("Output requires its genuine cache owner and typed install"),
                };
                let backing = ResidentBackingReceipt::from_hivebase(
                    record.binding.workspace,
                    WorkspaceResourceIdentity::new(1, 1).unwrap(),
                    0x0000_0004_0000_0000
                        + launch.raw() * 0x10_0000
                        + record.id.raw() * 0x10_000
                        + step as u64 * vm::PAGE_SIZE,
                    source,
                    6_000 + launch.raw() * 100 + record.id.raw() + step as u64,
                )
                .unwrap();
                let resolved = resident
                    .register_backing(
                        backing,
                        record.binding.object,
                        object_page_index,
                        record.binding.share,
                        record.binding.security_class,
                        record.binding.security_scope,
                    )
                    .unwrap()
                    .0;
                resolved_pages[step] = Some(resolved);
                installs[step] = Some(
                    resident
                        .prepare_initial_install(resolved, space, record, view, gva)
                        .unwrap(),
                );
            }
            auth.address_space_map_with_for_test(space_object, record, |step, _| {
                Ok(resolved_pages[step as usize].unwrap())
            })
            .unwrap();
            for install in installs.into_iter().flatten() {
                resident.commit_fault_install(install);
            }
        }
        auth.address_space_seal(space_object, layout.seal).unwrap();
        let plan = auth
            .prepare_boot_root_launch_draft(
                &capacity,
                BootRootLaunchSpec {
                    context: BoundExecutionContext {
                        subject: ExecutionSubject::BootRoot { generation, role },
                        workspace: WorkspaceGeneration {
                            workspace: WorkspaceId::new(20).unwrap(),
                            generation: 1,
                        },
                        package_instance: PackageInstanceId::new(u64::from(role.raw())).unwrap(),
                        process: capacity.process(),
                    },
                    launch,
                    assembly: boot_assembly(),
                    abi_revision: KERNEL_ABI_REVISION,
                    execution_class: ExecutionClass::NativeRv64Integer,
                    deadline: AbsoluteDeadline::new(150, 3),
                    entry: crate::lifecycle::MappingId::new(testutil::FIXTURE_ENTRY).unwrap(),
                    entry_offset: testutil::FIXTURE_ENTRY_OFFSET,
                    stack: crate::lifecycle::MappingId::new(testutil::FIXTURE_STACK).unwrap(),
                    initial_sp_offset: testutil::FIXTURE_SP_OFFSET,
                    tls: Some(crate::lifecycle::MappingId::new(testutil::FIXTURE_TLS).unwrap()),
                    tls_offset: 0,
                    initial_handle_count,
                },
            )
            .unwrap();
        let draft = auth.commit_boot_root_launch_draft(capacity, plan);
        let lease = fault.commit_initial_views(token);
        (layout, draft, lease)
    }

    fn start_boot_root<
        const N: usize,
        const H: usize,
        PUB: lifecycle::ProcessPublicationAccess + lifecycle::ProcessHandleTableAccess<H>,
        const VM: usize,
    >(
        auth: &mut StartCommitAuthority<N, N, N, H, N, N, PUB, VM>,
        fault: &mut FaultDispatchAuthority<N, N, MAX_LAYOUT_MAPPINGS>,
        root: BootRootStartPlan,
        coordinator: Option<crate::capability::ObjectRef>,
        lease: crate::fault::UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>,
    ) -> crate::lifecycle::StartFact {
        let plan = auth
            .preflight_boot_start_commit_from_ledger(
                root,
                coordinator,
                &BootObjects::new(),
                Deadline::new(50, 3),
            )
            .unwrap();
        let fact = auth.commit_boot_start_with(
            plan,
            BootStartPublicationEffects {
                provides_ipc: false,
                requires_device_reclaim: false,
            },
            |_, _| {},
        );
        let publish = fault
            .preflight_publish_initial_views(
                &lease,
                ThreadKey::new(fact.thread.slot, fact.thread.generation).unwrap(),
                fact.process,
                fact.lifecycle_epoch,
                boot_fault_origin(fact),
            )
            .unwrap();
        fault.commit_publish_initial_views(lease, publish);
        fact
    }

    pub(crate) type SchedulerJointLife<PUB> = StartCommitAuthority<
        6,
        6,
        6,
        { crate::capability::MAX_HANDLES_PER_PROCESS },
        6,
        6,
        PUB,
        102,
    >;

    /// Mechanical DAG fixture over real Life/Fault/Resident and caller-owned publication/Wait.
    /// Source policy and PM handoff are finite fixture inputs. MM is Started, not Ready: this
    /// does not establish materializer inventory, MM handoff/control, signed M1 or native boot.
    #[allow(clippy::type_complexity)]
    pub(crate) unsafe fn scheduler_joint_owners<PUB>(
        publication: PUB,
        waits: *mut crate::production_runtime::ProductionWaitCore,
    ) -> (
        BootGenerationLedger,
        std::boxed::Box<SchedulerJointLife<PUB>>,
        FaultDispatchAuthority<6, 6, MAX_LAYOUT_MAPPINGS>,
        BootResident,
        [StartFact; 5],
        [BootRootStartPlan; 6],
        WaitSourceId,
    )
    where
        PUB: lifecycle::ProcessPublicationAccess
            + lifecycle::ProcessHandleTableAccess<{ crate::capability::MAX_HANDLES_PER_PROCESS }>,
    {
        let generation = BootGenerationId::new(91).unwrap();
        let mut life = std::boxed::Box::new(SchedulerJointLife::new(publication));
        let mut fault = FaultDispatchAuthority::<6, 6, MAX_LAYOUT_MAPPINGS>::armed_for_test();
        let mut resident = BootResident::new(ResidentCapabilityKey::for_test());
        let dependencies = [0, 0, 0, 1 << 2, 0, 1 << 3];
        let mut drafts = [const { None }; 6];
        let mut layouts = [None; 6];
        let mut leases = [const { None }; MAX_BOOT_ROOTS];
        let mut roots = [None; MAX_BOOT_ROOTS];
        for index in 0..6 {
            let role = RootRoleId::new(index as u64 + 1).unwrap();
            let count = if index == 0 { 5 } else { 0 };
            let (layout, draft, lease) = build_boot_unpublished_root(
                &mut life,
                &mut fault,
                &mut resident,
                generation,
                role,
                lifecycle::LaunchOperationId::new(501 + index as u64).unwrap(),
                count,
            );
            roots[index] = Some(boot_root_blueprint(
                index as u32,
                role,
                dependencies[index],
                layout,
                count,
            ));
            layouts[index] = Some(layout);
            drafts[index] = Some(draft);
            leases[index] = Some(lease);
        }
        let pm = drafts[0].as_ref().unwrap();
        let bounds = GrantBounds::new(Rights::NONE, Deadline::new(90, 3), 0, 0);
        let mut staged = [const { None }; 5];
        for index in 1..6 {
            staged[index - 1] = Some(
                life.prepare_boot_root_start_permit_handle(
                    pm,
                    drafts[index].as_ref().unwrap(),
                    (index - 1) as u32,
                    bounds,
                )
                .unwrap(),
            );
        }
        let staging = life.prepare_boot_root_handle_staging(pm, &staged).unwrap();
        life.commit_boot_root_handle_staging(pm, staging, &mut staged);
        let pm_initial_table = life.handles(pm.process()).unwrap().snapshot_id();
        let mut blueprint = boot_generation_blueprint_for_test(
            [0xA5; 32],
            6,
            0,
            1,
            crate::boot_generation::BootGenerationRequirements {
                root_processes: 6,
                root_threads: 6,
                root_address_spaces: 6,
                root_start_permits: 6,
                root_launch_authorities: 6,
                mapping_records: 30,
                memory_objects: 30,
                initial_handle_slots: 5,
                ..crate::boot_generation::BootGenerationRequirements::default()
            },
            roots,
        );
        blueprint.foundation_root_mask = 0b11;
        let mut ledger = BootGenerationLedger::new();
        ledger.generation = Some(generation);
        ledger.blueprint = Some(blueprint);
        ledger.policy_generation = Some(generation);
        BootGenerationPolicyRegistry::init_into(&mut ledger.invocation_policies, generation);
        for index in 0..6 {
            let draft = drafts[index].as_ref().unwrap();
            ledger.roots[index] = Some(boot_receipt(
                generation,
                roots[index].unwrap(),
                draft,
                layouts[index].unwrap(),
                life.handles(draft.process()).unwrap().snapshot_id(),
            ));
        }
        ledger.source_lease = Some(
            shared::boot_bundle::BootBundleSourceLeaseReceipt::new(1, 1, 1, 1, [0xA5; 32]).unwrap(),
        );
        ledger.phase = BootGenerationPhase::InventoryBound;
        let identities = core::array::from_fn(|index| {
            leases[index]
                .as_ref()
                .map(|lease| RootViewLeaseAdoptionIdentity {
                    address_space: lease.address_space(),
                    pager_mode: lease.pager_mode(),
                    digest: lease.digest(),
                    count: lease.count(),
                })
        });
        let adoption = ledger
            .preflight_root_view_lease_adoption(generation, identities)
            .unwrap();
        ledger.commit_root_view_lease_adoption(adoption, leases);
        let pinned_permit_mask = 0b111110;
        ledger.pm_handoff = Some(BootPmHandoffReceipt {
            generation,
            bundle_digest: blueprint.bundle_digest,
            pm_process: pm.process(),
            pm_initial_table,
            pinned_permit_mask,
            handoff_digest: boot_pm_handoff_digest(
                generation,
                blueprint.bundle_digest,
                pm.process(),
                pm_initial_table,
                pinned_permit_mask,
                &ledger.roots,
                blueprint.root_count,
                blueprint.pm_root_index,
            ),
        });
        ledger.phase = BootGenerationPhase::RootsMaterialized;
        ledger
            .arm_start_permit_wait_facets(unsafe { &mut *waits })
            .unwrap();
        ledger.phase = BootGenerationPhase::PmHandoffSealed;
        let pm_plan = ledger.preflight_pm_publication(generation).unwrap();
        let lease = ledger.root_view_journal[0]
            .take()
            .and_then(RootViewJournalEntry::into_unpublished)
            .unwrap();
        let pm_start = start_boot_root(&mut life, &mut fault, pm_plan, None, lease);
        ledger.commit_root_started(pm_plan, pm_start);
        let ready = life.preflight_boot_root_ready(pm_start.process).unwrap();
        let committed = ledger
            .record_root_ready_from_lifecycle_with_wait(
                ready,
                roots[0].unwrap().ready_contract_digest,
                unsafe { &mut *waits },
            )
            .unwrap();
        assert!(committed.wakes().as_slice().is_empty());
        let mut starts = [pm_start; 5];
        for index in 1..5 {
            let plan = ledger
                .preflight_root_start_with_wait(
                    generation,
                    pm_start.process,
                    index as u32,
                    unsafe { &*waits },
                )
                .unwrap();
            let lease = ledger.root_view_journal[index]
                .take()
                .and_then(RootViewJournalEntry::into_unpublished)
                .unwrap();
            let fact = start_boot_root(
                &mut life,
                &mut fault,
                plan.root_start(),
                Some(pm_start.process),
                lease,
            );
            let wakes = ledger.commit_root_started_with_wait(plan, fact, unsafe { &mut *waits });
            assert!(wakes.as_slice().is_empty());
            starts[index] = fact;
            if index != 1 {
                let ready = life.preflight_boot_root_ready(fact.process).unwrap();
                let committed = ledger
                    .record_root_ready_from_lifecycle_with_wait(
                        ready,
                        roots[index].unwrap().ready_contract_digest,
                        unsafe { &mut *waits },
                    )
                    .unwrap();
                assert!(committed.wakes().as_slice().is_empty());
            }
        }
        ledger.preflight_published_health().unwrap();
        let plans =
            core::array::from_fn(|index| ledger.preflight_root(generation, index as u32).unwrap());
        let source = plans[5].permit_wait_source.unwrap();
        (ledger, life, fault, resident, starts, plans, source)
    }

    fn commit_boot_start_failed_from_ledger(
        ledger: &mut BootGenerationLedger,
        auth: &mut BootAuth,
        fault: &mut BootFault,
        resident: &mut BootResident,
        waits: &mut WaitCore<4, 4, 4>,
        generation: BootGenerationId,
        coordinator: crate::capability::ObjectRef,
        root_index: u32,
    ) -> (
        crate::lifecycle::TerminationFact,
        BootGenerationWaitCommit<BootGenerationHealth, 4>,
    ) {
        let plan = ledger
            .preflight_root_start_with_wait(generation, coordinator, root_index, waits)
            .unwrap();
        let root = plan.root_start();
        let table = auth
            .prepare_boot_root_handle_abort_from_ledger(root)
            .unwrap();
        let failure = auth
            .prepare_boot_start_failure_from_ledger(root, Some(coordinator))
            .unwrap();
        let lease = ledger.preflight_root_view_lease(root).unwrap();
        let detach = auth
            .preflight_boot_unpublished_detach(root, lease, fault, resident)
            .unwrap();
        auth.commit_boot_unpublished_detach(detach, resident);
        let lease = ledger.take_root_view_lease(root);
        fault.rollback_unpublished_views(lease);
        auth.commit_boot_root_handle_abort(table, &mut BootObjects::new());
        let termination =
            auth.commit_boot_start_failure(failure, KernelStatus::ProcessExiting as u64);
        let commit =
            ledger.commit_unstarted_root_failure_with_wait(plan.failure_plan(), termination, waits);
        (termination, commit)
    }

    #[test]
    fn published_health_validation_is_a_borrowed_leaf_coordinator() {
        let source = include_str!("boot_generation_ledger.rs");
        let start = source
            .find("fn validate_published_health_consistency(")
            .unwrap();
        let end = source[start..]
            .find("fn validate_published_health_header(")
            .map(|offset| start + offset)
            .unwrap();
        let coordinator = &source[start..end];
        assert!(coordinator.contains(".blueprint\n            .as_ref()"));
        for leaf in [
            "validate_published_health_header",
            "validate_published_root_consistency",
            "validate_published_pm_consistency",
            "validate_retained_mm_consistency",
            "validate_published_mm_exact_consistency",
            "validate_published_first_cause",
        ] {
            assert!(coordinator.contains(leaf));
        }
        assert!(!coordinator.contains("for index in"));
        assert!(!coordinator.contains("boot_mm_handoff_digest"));

        let exact = source.find("fn validate_mm_handoff_ready_facts(").unwrap();
        let first_cause = source[exact..]
            .find("fn validate_published_first_cause(")
            .map(|offset| exact + offset)
            .unwrap();
        assert!(!source[exact..first_cause].contains("self\n            .blueprint"));
    }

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
    fn terminal_started_root_helper_accepts_active_ordinary_root() {
        let (mut ledger, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        ledger.policy_generation = ledger.generation;
        let start = fixture_started_root_fact(&ledger, 1);
        let (blueprint, receipt) = ledger.terminal_started_root_runtime_facts(start).unwrap();
        assert_eq!(blueprint.root_index, 1);
        assert_eq!(receipt.process(), start.process);
        assert_eq!(receipt.thread(), start.thread);
        assert_eq!(receipt.address_space(), start.address_space);
    }

    #[test]
    fn terminal_started_root_helper_accepts_unhealthy_unterminated_ordinary_root() {
        let (mut ledger, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        ledger.policy_generation = ledger.generation;
        let start = fixture_started_root_fact(&ledger, 1);
        assert_eq!(
            ledger.terminal_started_root_runtime_facts(start).unwrap().1,
            ledger.roots[1].unwrap()
        );
        assert_eq!(
            ledger.active_started_root_runtime_facts(start),
            Err(KernelStatus::UnsupportedOperation)
        );
    }

    #[test]
    fn idle_health_preflight_and_local_rebind_admit_active_and_unhealthy() {
        for phase in [BootGenerationPhase::Active, BootGenerationPhase::Unhealthy] {
            let (mut ledger, _process, _source, _waits, _termination) =
                root_termination_fixture(phase);
            ledger.policy_generation = ledger.generation;
            let start = fixture_started_root_fact(&ledger, 1);
            let observed = ledger.preflight_published_health().unwrap();
            let (blueprint, receipt) = ledger
                .started_root_runtime_facts_after_health_preflight(observed, start)
                .unwrap();
            assert_eq!(blueprint.root_index, 1);
            assert_eq!(receipt.process(), start.process);
            assert_eq!(receipt.thread(), start.thread);
        }
    }

    #[test]
    fn idle_health_preflight_rejects_torn_topology() {
        let (mut torn, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        torn.policy_generation = torn.generation;
        torn.root_view_identities[1]
            .as_mut()
            .expect("fixture publishes every root identity")
            .digest = [0; 32];
        assert_eq!(
            torn.preflight_published_health(),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn user_execution_admission_accepts_active_generation() {
        let (mut ledger, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        ledger.policy_generation = ledger.generation;

        assert_eq!(
            ledger.preflight_user_execution_admission(),
            ledger.generation.ok_or(KernelStatus::WrongState)
        );
    }

    #[test]
    fn user_execution_admission_accepts_non_pm_failure_and_audit_capacity_first_causes() {
        let (mut root_failed, process, _source, mut root_waits, termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        root_failed.policy_generation = root_failed.generation;
        let root_plan = root_failed
            .preflight_root_loss_with_wait(process, &root_waits)
            .unwrap();
        let _ =
            root_failed.commit_root_termination_with_wait(root_plan, termination, &mut root_waits);
        assert!(root_failed.root_termination_facts[0].is_none());
        assert_eq!(
            root_failed.preflight_user_execution_admission(),
            root_failed.generation.ok_or(KernelStatus::WrongState)
        );

        let (mut capacity_failed, _process, _source, mut capacity_waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        capacity_failed.policy_generation = capacity_failed.generation;
        let generation = capacity_failed.generation.unwrap();
        let mut capacity_plan = MaybeUninit::uninit();
        unsafe {
            capacity_failed
                .preflight_audit_capacity_failure_with_wait_into(
                    audit_capacity_failure(generation, false),
                    &capacity_waits,
                    capacity_plan.as_mut_ptr(),
                )
                .unwrap();
        }
        let mut capacity_plan = unsafe { capacity_plan.assume_init() };
        capacity_failed
            .revalidate_audit_capacity_failure_commit(&capacity_plan, &capacity_waits)
            .unwrap();
        let _ = capacity_failed
            .commit_audit_capacity_failure_in_place(&mut capacity_plan, &mut capacity_waits);
        assert!(capacity_failed.root_termination_facts[0].is_none());
        assert_eq!(
            capacity_failed.preflight_user_execution_admission(),
            Ok(generation)
        );
    }

    #[test]
    fn user_execution_admission_rejects_committed_pm_d90_while_started_child_remains_live() {
        let (mut ledger, _process, _source, mut waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        ledger.policy_generation = ledger.generation;
        let blueprint = ledger.blueprint.unwrap();
        let pm_index = blueprint.pm_root_index as usize;
        let pm = ledger.roots[pm_index].unwrap();
        let plan = ledger
            .preflight_pm_loss_with_wait(pm.process(), &waits)
            .unwrap();
        let pm_termination = TerminationFact {
            process: pm.process(),
            exit: ExitOperationId::new(702).unwrap(),
            cause: TerminationCause::Fault,
            actor: TerminationActor::Kernel,
            status: 10,
            lifecycle_epoch: pm.prepared_lifecycle_epoch(),
            address_space: Some(pm.address_space()),
            context: Some(pm.expected_context()),
            attachment_count: 0,
            attachments: [None; crate::capability::MAX_HANDLES_PER_PROCESS],
        };
        let _ = ledger.commit_pm_termination_with_wait(
            plan,
            pm_termination,
            [None; MAX_BOOT_ROOTS],
            &mut waits,
        );

        assert_ne!(ledger.started_mask & (1 << 1), 0);
        assert!(ledger.root_termination_facts[1].is_none());
        assert_eq!(
            ledger.preflight_published_health(),
            Ok(ledger.generation.unwrap())
        );
        assert_eq!(
            ledger.preflight_user_execution_admission(),
            Err(KernelStatus::ProcessExiting)
        );
    }

    #[test]
    fn unhealthy_pm_runtime_receipt_requires_an_unhealthy_generation_and_canonical_pm() {
        let (mut active, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        active.policy_generation = active.generation;
        let active_pm = fixture_started_root_fact(&active, 0);
        assert_eq!(
            active.unhealthy_pm_runtime_receipt(active_pm),
            Err(KernelStatus::WrongState)
        );

        let (mut unhealthy, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        unhealthy.policy_generation = unhealthy.generation;
        let pm = fixture_started_root_fact(&unhealthy, 0);
        assert_eq!(
            unhealthy.unhealthy_pm_runtime_receipt(pm),
            Ok(unhealthy.roots[0].unwrap())
        );
        let ordinary = fixture_started_root_fact(&unhealthy, 1);
        assert_eq!(
            unhealthy.unhealthy_pm_runtime_receipt(ordinary),
            Err(KernelStatus::OperationDenied)
        );

        let (mut mm_generation, _process, _source, mut waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        mm_generation.policy_generation = mm_generation.generation;
        let mm_receipt = mm_generation.roots[2].unwrap();
        mm_generation.root_view_journal[2] = None;
        mm_generation.started_mask |= 1 << 2;
        mm_generation.start_sequences[2] = 42;
        mm_generation.start_lifecycle_epochs[2] = Some(mm_receipt.prepared_lifecycle_epoch());
        let generation = mm_generation.generation.unwrap();
        let mut plan = MaybeUninit::uninit();
        unsafe {
            mm_generation
                .preflight_audit_capacity_failure_with_wait_into(
                    audit_capacity_failure(generation, false),
                    &waits,
                    plan.as_mut_ptr(),
                )
                .unwrap();
        }
        let mut plan = unsafe { plan.assume_init() };
        let _ = mm_generation.commit_audit_capacity_failure_in_place(&mut plan, &mut waits);
        let mm = fixture_started_root_fact(&mm_generation, 2);
        assert_eq!(
            mm_generation.unhealthy_pm_runtime_receipt(mm),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn unhealthy_pm_runtime_receipt_preserves_root_and_audit_capacity_first_causes() {
        let (mut root_failed, process, _source, mut waits, termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        root_failed.policy_generation = root_failed.generation;
        let plan = root_failed
            .preflight_root_loss_with_wait(process, &waits)
            .unwrap();
        let _ = root_failed.commit_root_termination_with_wait(plan, termination, &mut waits);
        let first_cause = root_failed.unhealthy;
        let pm = fixture_started_root_fact(&root_failed, 0);
        assert_eq!(
            root_failed.unhealthy_pm_runtime_receipt(pm),
            Ok(root_failed.roots[0].unwrap())
        );
        assert_eq!(root_failed.unhealthy, first_cause);

        let (mut capacity_failed, _process, _source, mut waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        capacity_failed.policy_generation = capacity_failed.generation;
        let generation = capacity_failed.generation.unwrap();
        let mut plan = MaybeUninit::uninit();
        unsafe {
            capacity_failed
                .preflight_audit_capacity_failure_with_wait_into(
                    audit_capacity_failure(generation, false),
                    &waits,
                    plan.as_mut_ptr(),
                )
                .unwrap();
        }
        let mut plan = unsafe { plan.assume_init() };
        let _ = capacity_failed.commit_audit_capacity_failure_in_place(&mut plan, &mut waits);
        let first_cause = capacity_failed.unhealthy;
        let pm = fixture_started_root_fact(&capacity_failed, 0);
        assert_eq!(
            capacity_failed.unhealthy_pm_runtime_receipt(pm),
            Ok(capacity_failed.roots[0].unwrap())
        );
        assert_eq!(capacity_failed.unhealthy, first_cause);
    }

    #[test]
    fn unhealthy_pm_runtime_receipt_rejects_torn_health_and_pm_termination() {
        let (mut torn_view, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        torn_view.policy_generation = torn_view.generation;
        let pm = fixture_started_root_fact(&torn_view, 0);
        torn_view.root_view_identities[1]
            .as_mut()
            .expect("fixture publishes the ordinary root identity")
            .digest = [0; 32];
        assert_eq!(
            torn_view.unhealthy_pm_runtime_receipt(pm),
            Err(KernelStatus::StalePermit)
        );

        let (mut torn_receipt, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        torn_receipt.policy_generation = torn_receipt.generation;
        let pm = fixture_started_root_fact(&torn_receipt, 0);
        torn_receipt.roots[0]
            .as_mut()
            .expect("fixture publishes the PM receipt")
            .final_layout_digest[0] ^= 1;
        assert_eq!(
            torn_receipt.unhealthy_pm_runtime_receipt(pm),
            Err(KernelStatus::StalePermit)
        );

        let (mut torn_cause, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        torn_cause.policy_generation = torn_cause.generation;
        let pm = fixture_started_root_fact(&torn_cause, 0);
        torn_cause.unhealthy = Some(BootGenerationFirstFailure::Root {
            root_index: 1,
            reason: BootGenerationUnhealthyReason::RootReadyFailed,
        });
        assert_eq!(
            torn_cause.unhealthy_pm_runtime_receipt(pm),
            Err(KernelStatus::StalePermit)
        );

        let (mut pm_dead, _process, _source, mut waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        pm_dead.policy_generation = pm_dead.generation;
        let pm = fixture_started_root_fact(&pm_dead, 0);
        let plan = pm_dead
            .preflight_pm_loss_with_wait(pm.process, &waits)
            .unwrap();
        let receipt = pm_dead.roots[0].unwrap();
        let termination = TerminationFact {
            process: receipt.process(),
            exit: ExitOperationId::new(702).unwrap(),
            cause: TerminationCause::ExitDeclared,
            actor: TerminationActor::ProcessSelf,
            status: 0,
            lifecycle_epoch: receipt.prepared_lifecycle_epoch(),
            address_space: Some(receipt.address_space()),
            context: Some(receipt.expected_context()),
            attachment_count: 0,
            attachments: [None; crate::capability::MAX_HANDLES_PER_PROCESS],
        };
        let _ = pm_dead.commit_pm_termination_with_wait(
            plan,
            termination,
            [None; MAX_BOOT_ROOTS],
            &mut waits,
        );
        assert_eq!(
            pm_dead.unhealthy_pm_runtime_receipt(pm),
            Err(KernelStatus::ProcessExiting)
        );
    }

    #[test]
    fn unhealthy_unterminated_pm_selects_only_the_canonical_live_pm() {
        let (mut healthy, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        healthy.policy_generation = healthy.generation;
        assert_eq!(
            healthy.unhealthy_unterminated_pm(),
            Err(KernelStatus::WrongState)
        );

        let (mut unpublished, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        unpublished.policy_generation = unpublished.generation;
        unpublished.phase = BootGenerationPhase::RootsMaterialized;
        assert_eq!(
            unpublished.unhealthy_unterminated_pm(),
            Err(KernelStatus::WrongState)
        );

        let (mut unhealthy, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        unhealthy.policy_generation = unhealthy.generation;
        let blueprint = unhealthy.blueprint.unwrap();
        let pm_index = blueprint.pm_root_index as usize;
        let before = (
            unhealthy.phase,
            unhealthy.generation,
            unhealthy.policy_generation,
            unhealthy.source_lease,
            unhealthy.roots,
            unhealthy.started_mask,
            unhealthy.ready_mask,
            unhealthy.unhealthy,
            unhealthy.root_termination_facts,
            unhealthy.transition_sequence,
        );
        let selected = unhealthy.unhealthy_unterminated_pm().unwrap().unwrap();
        let canonical_pm = unhealthy.roots[pm_index].unwrap();
        assert_eq!(selected, canonical_pm);
        assert_eq!(selected.root_index() as usize, pm_index);
        assert_eq!(selected.generation(), unhealthy.generation.unwrap());
        for index in 0..blueprint.root_count as usize {
            if index != pm_index {
                assert_ne!(
                    selected.process(),
                    unhealthy.roots[index].unwrap().process()
                );
            }
        }
        assert_eq!(
            (
                unhealthy.phase,
                unhealthy.generation,
                unhealthy.policy_generation,
                unhealthy.source_lease,
                unhealthy.roots,
                unhealthy.started_mask,
                unhealthy.ready_mask,
                unhealthy.unhealthy,
                unhealthy.root_termination_facts,
                unhealthy.transition_sequence,
            ),
            before
        );

        let (mut terminated, _process, _source, mut waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        terminated.policy_generation = terminated.generation;
        let pm_index = terminated.blueprint.unwrap().pm_root_index as usize;
        let pm = terminated.roots[pm_index].unwrap();
        let plan = terminated
            .preflight_pm_loss_with_wait(pm.process(), &waits)
            .unwrap();
        let pm_termination = TerminationFact {
            process: pm.process(),
            exit: ExitOperationId::new(702).unwrap(),
            cause: TerminationCause::Fault,
            actor: TerminationActor::Kernel,
            status: 10,
            lifecycle_epoch: pm.prepared_lifecycle_epoch(),
            address_space: Some(pm.address_space()),
            context: Some(pm.expected_context()),
            attachment_count: 0,
            attachments: [None; crate::capability::MAX_HANDLES_PER_PROCESS],
        };
        let _ = terminated.commit_pm_termination_with_wait(
            plan,
            pm_termination,
            [None; MAX_BOOT_ROOTS],
            &mut waits,
        );
        assert_eq!(terminated.unhealthy_unterminated_pm(), Ok(None));
    }

    #[test]
    fn unhealthy_unterminated_pm_rejects_source_generation_and_owner_drift_without_mutation() {
        let (mut source_generation, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        source_generation.policy_generation = source_generation.generation;
        source_generation.roots[0].as_mut().unwrap().generation =
            BootGenerationId::new(92).unwrap();
        let before_source_generation = (
            source_generation.phase,
            source_generation.generation,
            source_generation.policy_generation,
            source_generation.source_lease,
            source_generation.roots,
            source_generation.started_mask,
            source_generation.ready_mask,
            source_generation.unhealthy,
            source_generation.root_termination_facts,
            source_generation.transition_sequence,
        );
        assert_eq!(
            source_generation.unhealthy_unterminated_pm(),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            (
                source_generation.phase,
                source_generation.generation,
                source_generation.policy_generation,
                source_generation.source_lease,
                source_generation.roots,
                source_generation.started_mask,
                source_generation.ready_mask,
                source_generation.unhealthy,
                source_generation.root_termination_facts,
                source_generation.transition_sequence,
            ),
            before_source_generation
        );

        let (mut owner, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        owner.policy_generation = owner.generation;
        let other_root_process = owner.roots[1].unwrap().process();
        owner.roots[0].as_mut().unwrap().process = other_root_process;
        let before_owner = (
            owner.phase,
            owner.generation,
            owner.policy_generation,
            owner.source_lease,
            owner.roots,
            owner.started_mask,
            owner.ready_mask,
            owner.unhealthy,
            owner.root_termination_facts,
            owner.transition_sequence,
        );
        assert_eq!(
            owner.unhealthy_unterminated_pm(),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            (
                owner.phase,
                owner.generation,
                owner.policy_generation,
                owner.source_lease,
                owner.roots,
                owner.started_mask,
                owner.ready_mask,
                owner.unhealthy,
                owner.root_termination_facts,
                owner.transition_sequence,
            ),
            before_owner
        );
    }

    #[test]
    fn user_execution_admission_rejects_torn_published_facts_without_effect() {
        let (mut ledger, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        ledger.policy_generation = ledger.generation;
        ledger.root_view_identities[1]
            .as_mut()
            .expect("fixture publishes every root identity")
            .digest = [0; 32];
        let before = (
            ledger.phase,
            ledger.generation,
            ledger.policy_generation,
            ledger.transition_sequence,
            ledger.started_mask,
            ledger.ready_mask,
            ledger.unhealthy,
            ledger.root_termination_facts,
        );

        assert_eq!(
            ledger.preflight_user_execution_admission(),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            (
                ledger.phase,
                ledger.generation,
                ledger.policy_generation,
                ledger.transition_sequence,
                ledger.started_mask,
                ledger.ready_mask,
                ledger.unhealthy,
                ledger.root_termination_facts,
            ),
            before
        );
    }

    #[test]
    fn post_pm_barrier_root_selection_rejects_pre_barrier_and_stale_health() {
        let (mut active, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        active.policy_generation = active.generation;
        assert_eq!(
            active.next_pm_terminated_root_d90(),
            Err(KernelStatus::WrongState)
        );

        let (mut unhealthy, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        unhealthy.policy_generation = unhealthy.generation;
        assert_eq!(
            unhealthy.next_pm_terminated_root_d90(),
            Err(KernelStatus::WrongState)
        );

        let (mut pm_start_failed, _process, _source, _waits, mut termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        pm_start_failed.policy_generation = pm_start_failed.generation;
        let blueprint = pm_start_failed.blueprint.unwrap();
        let pm = pm_start_failed.roots[blueprint.pm_root_index as usize].unwrap();
        pm_start_failed.phase = BootGenerationPhase::Unhealthy;
        pm_start_failed.started_mask = 0;
        pm_start_failed.ready_mask = 0;
        pm_start_failed.start_sequences[0] = 0;
        pm_start_failed.start_sequences[1] = 0;
        pm_start_failed.start_lifecycle_epochs[0] = None;
        pm_start_failed.start_lifecycle_epochs[1] = None;
        pm_start_failed.pm_handoff = None;
        pm_start_failed.unhealthy = Some(BootGenerationFirstFailure::Root {
            root_index: blueprint.pm_root_index,
            reason: BootGenerationUnhealthyReason::RootStartFailed,
        });
        termination.process = pm.process();
        termination.lifecycle_epoch = pm.prepared_lifecycle_epoch();
        termination.address_space = Some(pm.address_space());
        termination.context = Some(pm.expected_context());
        termination.cause = TerminationCause::StartFailed;
        pm_start_failed.root_termination_facts[blueprint.pm_root_index as usize] =
            Some(termination);
        let mut fault = BootFault::armed_for_test();
        pm_start_failed.root_view_journal[1] = Some(RootViewJournalEntry::Unpublished(
            fixture_unpublished_view_lease(
                &mut fault,
                pm_start_failed.roots[1].unwrap().address_space(),
                pm_start_failed.generation.unwrap(),
                pm_start_failed.roots[1].unwrap().role(),
            ),
        ));
        assert!(pm_start_failed
            .validate_published_health_consistency()
            .is_ok());
        assert_eq!(
            pm_start_failed.next_pm_terminated_root_d90(),
            Err(KernelStatus::WrongState)
        );

        let mut stale = post_pm_barrier_selection_fixture();
        stale.root_view_identities[2]
            .as_mut()
            .expect("fixture retains canonical root identity")
            .digest = [0; 32];
        assert_eq!(
            stale.next_pm_terminated_root_d90(),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn post_pm_barrier_root_selection_keeps_ordinary_order_and_mm_last() {
        let mut ledger = post_pm_barrier_selection_fixture();
        let blueprint = ledger.blueprint.unwrap();
        assert_eq!(blueprint.mm_root_index, 1);

        assert!(matches!(
            ledger.terminated_generation_roots(),
            Err(KernelStatus::WrongState)
        ));
        let ordinary = ledger.next_pm_terminated_root_d90().unwrap().unwrap();
        assert_eq!(ordinary.root_index(), 2);
        assert_ne!(ordinary.root_index(), blueprint.pm_root_index);

        let ordinary_root = ledger.roots[ordinary.root_index() as usize].unwrap();
        ledger.root_termination_facts[ordinary.root_index() as usize] = Some(TerminationFact {
            process: ordinary_root.process(),
            exit: ExitOperationId::new(703).unwrap(),
            cause: TerminationCause::Killed,
            actor: TerminationActor::Kernel,
            status: KernelStatus::ProcessExiting as u64,
            lifecycle_epoch: ordinary_root.prepared_lifecycle_epoch(),
            address_space: Some(ordinary_root.address_space()),
            context: Some(ordinary_root.expected_context()),
            attachment_count: 0,
            attachments: [None; crate::capability::MAX_HANDLES_PER_PROCESS],
        });
        assert!(ledger.validate_published_health_consistency().is_ok());

        let mm = ledger.next_pm_terminated_root_d90().unwrap().unwrap();
        assert_eq!(mm.root_index(), blueprint.mm_root_index);
        let mm_root = ledger.roots[mm.root_index() as usize].unwrap();
        ledger.root_termination_facts[mm.root_index() as usize] = Some(TerminationFact {
            process: mm_root.process(),
            exit: ExitOperationId::new(704).unwrap(),
            cause: TerminationCause::Killed,
            actor: TerminationActor::Kernel,
            status: KernelStatus::ProcessExiting as u64,
            lifecycle_epoch: mm_root.prepared_lifecycle_epoch(),
            address_space: Some(mm_root.address_space()),
            context: Some(mm_root.expected_context()),
            attachment_count: 0,
            attachments: [None; crate::capability::MAX_HANDLES_PER_PROCESS],
        });
        assert!(ledger.validate_published_health_consistency().is_ok());
        assert_eq!(ledger.next_pm_terminated_root_d90(), Ok(None));
        let ordered = ledger
            .terminated_generation_roots()
            .unwrap()
            .map(|fact| fact.process);
        let pm = ledger.blueprint.unwrap().pm_root_index as usize;
        assert!(ordered.eq([
            ordinary.process(),
            mm.process(),
            ledger.roots[pm].unwrap().process()
        ]));
    }

    #[test]
    fn idle_health_local_rebind_rejects_identity_generation_phase_and_termination_drift() {
        let (mut ledger, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        ledger.policy_generation = ledger.generation;
        let observed = ledger.preflight_published_health().unwrap();
        let canonical = fixture_started_root_fact(&ledger, 1);
        let rejects = |start| {
            assert_eq!(
                ledger.started_root_runtime_facts_after_health_preflight(observed, start),
                Err(KernelStatus::StalePermit)
            );
        };

        let mut drifted = canonical;
        drifted.thread = ObjectRef::new(HandleType::Thread, 99, 1).unwrap();
        rejects(drifted);
        let mut drifted = canonical;
        drifted.launch = crate::lifecycle::LaunchOperationId::new(999).unwrap();
        rejects(drifted);
        let mut drifted = canonical;
        drifted.initial_layout_seal_digest[0] ^= 1;
        rejects(drifted);
        let mut drifted = canonical;
        drifted.abi_revision = KERNEL_ABI_REVISION.wrapping_add(1);
        rejects(drifted);
        let mut drifted = canonical;
        drifted.start_commit_sequence = 0;
        rejects(drifted);
        let mut drifted = canonical;
        drifted.start_commit_sequence += 1;
        rejects(drifted);

        assert_eq!(
            ledger.started_root_runtime_facts_after_health_preflight(
                BootGenerationId::new(observed.raw() + 1).unwrap(),
                canonical,
            ),
            Err(KernelStatus::StalePermit)
        );

        ledger.phase = BootGenerationPhase::RootsMaterialized;
        assert_eq!(
            ledger.started_root_runtime_facts_after_health_preflight(observed, canonical),
            Err(KernelStatus::WrongState)
        );

        let (mut ledger, _process, _source, _waits, termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        ledger.policy_generation = ledger.generation;
        let observed = ledger.preflight_published_health().unwrap();
        let canonical = fixture_started_root_fact(&ledger, 1);
        ledger.root_termination_facts[1] = Some(termination);
        assert_eq!(
            ledger.started_root_runtime_facts_after_health_preflight(observed, canonical),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn terminal_started_root_helper_rejects_terminated_target() {
        let (mut ledger, _process, _source, _waits, termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        ledger.policy_generation = ledger.generation;
        ledger.root_termination_facts[1] = Some(termination);
        let start = fixture_started_root_fact(&ledger, 1);
        assert_eq!(
            ledger.terminal_started_root_runtime_facts(start),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn terminal_started_root_helper_rejects_published_root_topology_tampering() {
        let (mut ledger, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        ledger.policy_generation = ledger.generation;
        ledger.root_view_identities[1]
            .as_mut()
            .expect("fixture publishes every root identity")
            .digest = [0; 32];
        let start = fixture_started_root_fact(&ledger, 1);
        assert_eq!(
            ledger.terminal_started_root_runtime_facts(start),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn terminal_started_root_helper_retains_pm_mm_provenance_for_production_exclusion() {
        let (mut ledger, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        ledger.policy_generation = ledger.generation;
        let pm_start = fixture_started_root_fact(&ledger, 0);
        assert!(ledger.terminal_started_root_runtime_facts(pm_start).is_ok());
        assert_eq!(ledger.root_is_pm_or_mm(pm_start.process), Ok((true, false)));
        let mm_start = fixture_started_root_fact(&ledger, 2);
        assert_eq!(ledger.root_is_pm_or_mm(mm_start.process), Ok((false, true)));
    }

    #[test]
    fn pre_ready_mm_loss_selects_only_started_unready_mm_with_empty_ready_facts() {
        let (mut ledger, ordinary, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        let blueprint = ledger.blueprint.unwrap();
        let mm_index = blueprint.mm_root_index as usize;
        let mm = ledger.roots[mm_index].unwrap();
        ledger.root_view_journal[mm_index] = None;
        ledger.started_mask |= 1 << mm_index;
        ledger.start_sequences[mm_index] = 42;
        ledger.start_lifecycle_epochs[mm_index] = Some(mm.prepared_lifecycle_epoch());
        assert!(ledger.validate_published_health_consistency().is_ok());

        assert!(ledger.preflight_root_loss_state(mm.process()).is_err());
        assert!(ledger.preflight_mm_loss_state(mm.process()).is_err());
        assert!(ledger.preflight_pre_ready_mm_loss_state(ordinary).is_err());

        ledger.mm_handoff_digest = [0xD9; 32];
        assert!(ledger
            .preflight_pre_ready_mm_loss_state(mm.process())
            .is_err());
        ledger.mm_handoff_digest = [0; 32];

        let before = (
            ledger.transition_sequence,
            ledger.phase,
            ledger.unhealthy,
            ledger.root_termination_facts,
        );
        let plan = ledger
            .preflight_pre_ready_mm_loss_state(mm.process())
            .unwrap();
        assert_eq!(
            (
                ledger.transition_sequence,
                ledger.phase,
                ledger.unhealthy,
                ledger.root_termination_facts,
            ),
            before
        );
        let termination = TerminationFact {
            process: mm.process(),
            exit: ExitOperationId::new(703).unwrap(),
            cause: TerminationCause::Fault,
            actor: TerminationActor::Kernel,
            status: 11,
            lifecycle_epoch: mm.prepared_lifecycle_epoch(),
            address_space: Some(mm.address_space()),
            context: Some(mm.expected_context()),
            attachment_count: 0,
            attachments: [None; crate::capability::MAX_HANDLES_PER_PROCESS],
        };
        ledger
            .revalidate_root_termination_commit(&plan, termination)
            .unwrap();
        ledger.commit_prevalidated_root_termination_state(plan, termination);
        assert!(ledger.validate_published_health_consistency().is_ok());
        assert_eq!(
            ledger
                .preflight_pre_ready_mm_loss_state(mm.process())
                .unwrap()
                .replay_termination(),
            Some(termination)
        );
    }

    #[test]
    fn pm_loss_accepts_exact_pre_ready_mm_d90_as_already_closed_child() {
        let (mut ledger, mm_process, _source, waits, termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        let mut blueprint = ledger.blueprint.unwrap();
        blueprint.mm_root_index = 1;
        ledger.blueprint = Some(blueprint);
        ledger.ready_mask = 1 << blueprint.pm_root_index;
        ledger.ready_contract_digests[blueprint.pm_root_index as usize] = blueprint
            .root(blueprint.pm_root_index as usize)
            .unwrap()
            .ready_contract_digest;
        assert!(ledger.validate_published_health_consistency().is_ok());

        let mm_plan = ledger
            .preflight_pre_ready_mm_loss_state(mm_process)
            .unwrap();
        ledger
            .revalidate_root_termination_commit(&mm_plan, termination)
            .unwrap();
        ledger.commit_prevalidated_root_termination_state(mm_plan, termination);
        assert!(ledger.validate_published_health_consistency().is_ok());

        let pm = ledger.roots[blueprint.pm_root_index as usize].unwrap();
        assert!(ledger
            .preflight_pm_loss_with_wait(pm.process(), &waits)
            .is_ok());
    }

    #[test]
    fn root_termination_disposition_publishes_only_new_failures_without_repair() {
        let (active, process, source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        let fresh = active.preflight_root_loss_state(process).unwrap();
        let (events, event_count) = fresh.readiness_events();
        assert_eq!(event_count, 1);
        assert_eq!(
            events[0],
            WaitEvent::PublishReadiness {
                source,
                readiness: START_PERMIT_READY_TERMINAL,
                terminal: true,
            }
        );

        let (mut unhealthy, process, source, mut waits, termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        let fresh = unhealthy.preflight_root_loss_state(process).unwrap();
        let (_events, event_count) = fresh.readiness_events();
        assert_eq!(event_count, 0);
        let before_source = waits.source_snapshot(source).unwrap();
        let prepared = unhealthy
            .preflight_root_loss_with_wait(process, &waits)
            .unwrap();
        let _ = unhealthy.commit_root_termination_with_wait(prepared, termination, &mut waits);
        assert_eq!(waits.source_snapshot(source), Ok(before_source));

        let replay = unhealthy.preflight_root_loss_state(process).unwrap();
        assert_eq!(replay.replay_termination(), Some(termination));
        let (_events, event_count) = replay.readiness_events();
        assert_eq!(event_count, 0);
    }

    #[test]
    fn terminal_readiness_events_keep_canonical_root_index_order_and_empty_is_zero() {
        let first = WaitSourceId {
            slot: 3,
            generation: 5,
        };
        let second = WaitSourceId {
            slot: 1,
            generation: 7,
        };
        let plan = BootPermitReadinessPlan {
            transition_sequence: 9,
            publishes: [
                None,
                Some(BootPermitReadinessPublish {
                    source: first,
                    readiness: START_PERMIT_READY_TERMINAL,
                }),
                None,
                Some(BootPermitReadinessPublish {
                    source: second,
                    readiness: START_PERMIT_READY_TERMINAL,
                }),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
            ],
        };
        let (publish, publish_count) = plan.publish_wait_events();
        assert_eq!(publish_count, 2);
        assert!(matches!(
            publish[0],
            WaitEvent::PublishReadiness { source, .. } if source == first
        ));
        assert!(matches!(
            publish[1],
            WaitEvent::PublishReadiness { source, .. } if source == second
        ));
        let empty = BootPermitReadinessPlan::empty(10);
        assert_eq!(empty.publish_wait_events().1, 0);
    }

    #[test]
    fn unhealthy_root_termination_observe_rejects_wait_drift_without_ledger_mutation() {
        for terminal_level in [None, Some(START_PERMIT_READY_COMMIT_ELIGIBLE)] {
            let (mut ledger, process, _source, mut waits, _termination) =
                root_termination_fixture(BootGenerationPhase::Unhealthy);
            let drifted = waits.create_source().unwrap();
            if let Some(readiness) = terminal_level {
                assert!(waits
                    .publish_terminal_readiness(drifted, readiness)
                    .unwrap()
                    .as_slice()
                    .is_empty());
            }
            ledger.start_permit_wait_sources[2] = Some(drifted);
            let before = (
                ledger.transition_sequence,
                ledger.unhealthy,
                ledger.root_termination_facts,
                waits.source_snapshot(drifted),
            );
            assert!(matches!(
                ledger.preflight_root_loss_with_wait(process, &waits),
                Err(BootGenerationLedgerError::WaitAuthorityRejected(
                    KernelStatus::StalePermit
                ))
            ));
            assert_eq!(
                (
                    ledger.transition_sequence,
                    ledger.unhealthy,
                    ledger.root_termination_facts,
                    waits.source_snapshot(drifted),
                ),
                before
            );
        }
    }

    #[test]
    #[should_panic]
    fn root_termination_wait_token_does_not_repreflight_after_wait_core_drift() {
        let (mut ledger, process, source, mut waits, termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        let observer = ThreadKey::new(3, 1).unwrap();
        waits.bind_thread(observer).unwrap();
        let WaitStart::Prepared(wait) = waits
            .prepare_wait(
                observer,
                &[WaitSpec {
                    source,
                    interests: START_PERMIT_READY_TERMINAL,
                    observed_sequence: 0,
                    user_key: 0xD90,
                }],
                Deadline::new(90, 3),
                Deadline::new(80, 3),
            )
            .unwrap()
        else {
            panic!("the terminal permit must be pending");
        };
        assert_eq!(
            waits.commit_wait(wait, Deadline::new(81, 3)),
            Ok(WaitCommit::Waiting)
        );
        let plan = ledger
            .preflight_root_loss_with_wait(process, &waits)
            .unwrap();
        waits
            .publish_readiness(source, START_PERMIT_READY_COMMIT_ELIGIBLE)
            .unwrap();
        let _ = ledger.commit_root_termination_with_wait(plan, termination, &mut waits);
    }

    #[test]
    fn root_termination_state_commit_leaves_wait_core_unchanged() {
        let (mut ledger, process, source, waits, termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        let before = waits.source_snapshot(source);
        let first_cause = ledger.unhealthy;
        let plan = ledger.preflight_root_loss_state(process).unwrap();
        ledger
            .revalidate_root_termination_commit(&plan, termination)
            .unwrap();
        ledger.commit_prevalidated_root_termination_state(plan, termination);
        assert_eq!(waits.source_snapshot(source), before);
        assert_eq!(ledger.unhealthy, first_cause);
    }

    #[test]
    fn root_termination_phase_health_inconsistency_rejects_without_mutation() {
        let (mut active_fact, process, _source, _waits, termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        active_fact.root_termination_facts[1] = Some(termination);
        let before = (
            active_fact.transition_sequence,
            active_fact.unhealthy,
            active_fact.root_termination_facts,
        );
        assert!(active_fact.preflight_root_loss_state(process).is_err());
        assert_eq!(
            (
                active_fact.transition_sequence,
                active_fact.unhealthy,
                active_fact.root_termination_facts,
            ),
            before
        );

        let (mut active_unhealthy, process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        active_unhealthy.unhealthy = Some(BootGenerationFirstFailure::Root {
            root_index: 1,
            reason: BootGenerationUnhealthyReason::RootLost,
        });
        let before = (
            active_unhealthy.transition_sequence,
            active_unhealthy.unhealthy,
            active_unhealthy.root_termination_facts,
        );
        assert!(active_unhealthy.preflight_root_loss_state(process).is_err());
        assert_eq!(
            (
                active_unhealthy.transition_sequence,
                active_unhealthy.unhealthy,
                active_unhealthy.root_termination_facts,
            ),
            before
        );

        let (mut unhealthy_missing_cause, process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        unhealthy_missing_cause.unhealthy = None;
        let before = (
            unhealthy_missing_cause.transition_sequence,
            unhealthy_missing_cause.unhealthy,
            unhealthy_missing_cause.root_termination_facts,
        );
        assert!(unhealthy_missing_cause
            .preflight_root_loss_state(process)
            .is_err());
        assert_eq!(
            (
                unhealthy_missing_cause.transition_sequence,
                unhealthy_missing_cause.unhealthy,
                unhealthy_missing_cause.root_termination_facts,
            ),
            before
        );

        let (mut active_cross_root, process, _source, _waits, termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        let root = active_cross_root.roots[2].unwrap();
        active_cross_root.root_termination_facts[2] = Some(TerminationFact {
            process: root.process(),
            exit: ExitOperationId::new(702).unwrap(),
            cause: TerminationCause::StartFailed,
            actor: TerminationActor::Kernel,
            status: termination.status,
            lifecycle_epoch: root.prepared_lifecycle_epoch(),
            address_space: Some(root.address_space()),
            context: Some(root.expected_context()),
            attachment_count: 0,
            attachments: [None; crate::capability::MAX_HANDLES_PER_PROCESS],
        });
        active_cross_root.ready_failure_facts[2] = Some(BootRootReadyFailureReceipt {
            generation: active_cross_root.generation.unwrap(),
            root_index: 2,
            process: root.process(),
            start_commit_sequence: active_cross_root.start_sequences[2],
            failure_digest: [0xD5; 32],
        });
        let before = (
            active_cross_root.transition_sequence,
            active_cross_root.unhealthy,
            active_cross_root.root_termination_facts,
            active_cross_root.ready_failure_facts,
        );
        assert!(active_cross_root
            .preflight_root_loss_state(process)
            .is_err());
        assert_eq!(
            (
                active_cross_root.transition_sequence,
                active_cross_root.unhealthy,
                active_cross_root.root_termination_facts,
                active_cross_root.ready_failure_facts,
            ),
            before
        );

        let (mut cause_mismatch, process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        cause_mismatch.unhealthy = Some(BootGenerationFirstFailure::Root {
            root_index: 1,
            reason: BootGenerationUnhealthyReason::RootStartFailed,
        });
        let before = (
            cause_mismatch.transition_sequence,
            cause_mismatch.unhealthy,
            cause_mismatch.root_termination_facts,
        );
        assert!(cause_mismatch.preflight_root_loss_state(process).is_err());
        assert_eq!(
            (
                cause_mismatch.transition_sequence,
                cause_mismatch.unhealthy,
                cause_mismatch.root_termination_facts,
            ),
            before
        );

        let (mut reason_mismatch, process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        reason_mismatch.unhealthy = Some(BootGenerationFirstFailure::Root {
            root_index: 2,
            reason: BootGenerationUnhealthyReason::RootLost,
        });
        let before = (
            reason_mismatch.transition_sequence,
            reason_mismatch.unhealthy,
            reason_mismatch.root_termination_facts,
        );
        assert!(reason_mismatch.preflight_root_loss_state(process).is_err());
        assert_eq!(
            (
                reason_mismatch.transition_sequence,
                reason_mismatch.unhealthy,
                reason_mismatch.root_termination_facts,
            ),
            before
        );

        let (mut orphan_receipt, process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        orphan_receipt.ready_failure_facts[1] = Some(BootRootReadyFailureReceipt {
            generation: orphan_receipt.generation.unwrap(),
            root_index: 1,
            process,
            start_commit_sequence: orphan_receipt.start_sequences[1],
            failure_digest: [0xD4; 32],
        });
        let before = (
            orphan_receipt.transition_sequence,
            orphan_receipt.unhealthy,
            orphan_receipt.root_termination_facts,
            orphan_receipt.ready_failure_facts,
        );
        assert!(orphan_receipt.preflight_root_loss_state(process).is_err());
        assert_eq!(
            (
                orphan_receipt.transition_sequence,
                orphan_receipt.unhealthy,
                orphan_receipt.root_termination_facts,
                orphan_receipt.ready_failure_facts,
            ),
            before
        );
    }

    #[test]
    fn published_health_validator_accepts_canonical_root_termination_matrix() {
        let (ledger, _process, _source, _waits, _) =
            root_termination_fixture(BootGenerationPhase::Active);
        assert!(ledger.validate_published_health_consistency().is_ok());

        let (ledger, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        assert!(ledger.validate_published_health_consistency().is_ok());

        let (mut pm_start_failed, _process, _source, _waits, mut termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        let pm = pm_start_failed.roots[0].unwrap();
        pm_start_failed.phase = BootGenerationPhase::Unhealthy;
        pm_start_failed.started_mask = 0;
        pm_start_failed.ready_mask = 0;
        pm_start_failed.start_sequences[0] = 0;
        pm_start_failed.start_lifecycle_epochs[0] = None;
        pm_start_failed.start_sequences[1] = 0;
        pm_start_failed.start_lifecycle_epochs[1] = None;
        pm_start_failed.pm_handoff = None;
        pm_start_failed.unhealthy = Some(BootGenerationFirstFailure::Root {
            root_index: 0,
            reason: BootGenerationUnhealthyReason::RootStartFailed,
        });
        termination.process = pm.process();
        termination.lifecycle_epoch = pm.prepared_lifecycle_epoch();
        termination.address_space = Some(pm.address_space());
        termination.context = Some(pm.expected_context());
        termination.cause = TerminationCause::StartFailed;
        pm_start_failed.root_termination_facts[0] = Some(termination);
        let mut fault = BootFault::armed_for_test();
        pm_start_failed.root_view_journal[1] = Some(RootViewJournalEntry::Unpublished(
            fixture_unpublished_view_lease(
                &mut fault,
                pm_start_failed.roots[1].unwrap().address_space(),
                pm_start_failed.generation.unwrap(),
                pm_start_failed.roots[1].unwrap().role(),
            ),
        ));
        assert!(pm_start_failed
            .validate_published_health_consistency()
            .is_ok());

        let (mut ordinary_start_failed, _process, _source, _waits, mut termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        let ordinary = ordinary_start_failed.roots[1].unwrap();
        ordinary_start_failed.phase = BootGenerationPhase::Unhealthy;
        ordinary_start_failed.unhealthy = Some(BootGenerationFirstFailure::Root {
            root_index: 1,
            reason: BootGenerationUnhealthyReason::RootStartFailed,
        });
        ordinary_start_failed.started_mask &= !(1 << 1);
        ordinary_start_failed.start_sequences[1] = 0;
        ordinary_start_failed.start_lifecycle_epochs[1] = None;
        termination.process = ordinary.process();
        termination.lifecycle_epoch = ordinary.prepared_lifecycle_epoch();
        termination.address_space = Some(ordinary.address_space());
        termination.context = Some(ordinary.expected_context());
        termination.cause = TerminationCause::StartFailed;
        ordinary_start_failed.root_termination_facts[1] = Some(termination);
        assert!(ordinary_start_failed
            .validate_published_health_consistency()
            .is_ok());

        let (mut ready_failed, process, _source, _waits, mut termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        let digest = [0xD6; 32];
        termination.cause = TerminationCause::InitializationFailed;
        ready_failed.root_termination_facts[1] = Some(termination);
        ready_failed.ready_failure_facts[1] = Some(BootRootReadyFailureReceipt {
            generation: ready_failed.generation.unwrap(),
            root_index: 1,
            process,
            start_commit_sequence: ready_failed.start_sequences[1],
            failure_digest: digest,
        });
        ready_failed.unhealthy = Some(BootGenerationFirstFailure::Root {
            root_index: 1,
            reason: BootGenerationUnhealthyReason::RootReadyFailed,
        });
        assert!(ready_failed.validate_published_health_consistency().is_ok());

        let (mut root_lost, _process, _source, _waits, termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        root_lost.unhealthy = Some(BootGenerationFirstFailure::Root {
            root_index: 1,
            reason: BootGenerationUnhealthyReason::RootLost,
        });
        root_lost.root_termination_facts[1] = Some(termination);
        assert!(root_lost.validate_published_health_consistency().is_ok());

        let (mut pm_lost, _process, _source, _waits, mut termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        let pm = pm_lost.roots[0].unwrap();
        pm_lost.phase = BootGenerationPhase::Unhealthy;
        pm_lost.unhealthy = Some(BootGenerationFirstFailure::Root {
            root_index: 0,
            reason: BootGenerationUnhealthyReason::PmLost,
        });
        termination.process = pm.process();
        termination.lifecycle_epoch = pm_lost.start_lifecycle_epochs[0].unwrap();
        termination.address_space = Some(pm.address_space());
        termination.context = Some(pm.expected_context());
        pm_lost.root_termination_facts[0] = Some(termination);
        assert!(pm_lost.validate_published_health_consistency().is_ok());
    }

    #[test]
    fn published_health_validator_rejects_progress_and_handoff_tampering_without_mutation() {
        for case in 0u8..9 {
            let (mut ledger, process, _source, _waits, _termination) =
                root_termination_fixture(BootGenerationPhase::Active);
            match case {
                0 => ledger.started_mask |= 1 << 3,
                1 => ledger.ready_mask |= 1 << 2,
                2 => ledger.start_sequences[1] = 0,
                3 => ledger.start_lifecycle_epochs[1] = Some(LifecycleEpoch::new(99).unwrap()),
                4 => {
                    ledger.ready_mask |= 1 << 0;
                    ledger.ready_contract_digests[0] = [0xA6; 32];
                }
                5 => ledger.ready_mask |= 1 << 3,
                6 => {
                    let blueprint = ledger.blueprint.unwrap();
                    let mut root = blueprint.root(1).unwrap();
                    root.dependency_mask = 1 << 2;
                    let mut roots = [None; MAX_BOOT_ROOTS];
                    for index in 0..blueprint.root_count as usize {
                        roots[index] = blueprint.root(index);
                    }
                    roots[1] = Some(root);
                    ledger.blueprint = Some(boot_generation_blueprint_for_test(
                        blueprint.bundle_digest,
                        blueprint.root_count,
                        blueprint.pm_root_index,
                        blueprint.mm_root_index,
                        blueprint.requirements,
                        roots,
                    ));
                    let mut receipt = ledger.roots[1].unwrap();
                    receipt.root_input_digest = boot_root_input_digest(root);
                    ledger.roots[1] = Some(receipt);
                }
                7 => {
                    let mut handoff = ledger.pm_handoff.unwrap();
                    handoff.pm_process = process;
                    ledger.pm_handoff = Some(handoff);
                }
                8 => {
                    let mut handoff = ledger.pm_handoff.unwrap();
                    handoff.handoff_digest[0] ^= 1;
                    ledger.pm_handoff = Some(handoff);
                }
                _ => unreachable!(),
            }
            let before = (
                ledger.transition_sequence,
                ledger.started_mask,
                ledger.ready_mask,
                ledger.start_sequences,
                ledger.start_lifecycle_epochs,
                ledger.ready_contract_digests,
                ledger.pm_handoff,
            );
            assert!(ledger.validate_published_health_consistency().is_err());
            assert_eq!(
                (
                    ledger.transition_sequence,
                    ledger.started_mask,
                    ledger.ready_mask,
                    ledger.start_sequences,
                    ledger.start_lifecycle_epochs,
                    ledger.ready_contract_digests,
                    ledger.pm_handoff,
                ),
                before
            );
        }
    }

    #[test]
    fn published_health_validator_rejects_inconsistent_mm_publication_without_mutation() {
        let (mut not_ready, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        not_ready.mm_handoff_digest = [0xE1; 32];
        let before = (
            not_ready.transition_sequence,
            not_ready.started_mask,
            not_ready.ready_mask,
            not_ready.mm_handoff_fact,
            not_ready.mm_handoff_digest,
            not_ready.mm_memory_control_fact,
            not_ready.mm_memory_control_digest,
        );
        assert!(not_ready.validate_published_health_consistency().is_err());
        assert_eq!(
            (
                not_ready.transition_sequence,
                not_ready.started_mask,
                not_ready.ready_mask,
                not_ready.mm_handoff_fact,
                not_ready.mm_handoff_digest,
                not_ready.mm_memory_control_fact,
                not_ready.mm_memory_control_digest,
            ),
            before
        );

        let (mut ready_without_facts, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        let mm = ready_without_facts.roots[2].unwrap();
        ready_without_facts.started_mask |= 1 << 2;
        ready_without_facts.ready_mask |= 1 << 2;
        ready_without_facts.start_sequences[2] = 42;
        ready_without_facts.start_lifecycle_epochs[2] = Some(mm.prepared_lifecycle_epoch());
        ready_without_facts.ready_contract_digests[2] = ready_without_facts
            .blueprint
            .unwrap()
            .root(2)
            .unwrap()
            .ready_contract_digest;
        let before = (
            ready_without_facts.transition_sequence,
            ready_without_facts.started_mask,
            ready_without_facts.ready_mask,
            ready_without_facts.start_sequences,
            ready_without_facts.start_lifecycle_epochs,
            ready_without_facts.ready_contract_digests,
            ready_without_facts.mm_handoff_fact,
            ready_without_facts.mm_memory_control_fact,
        );
        assert!(ready_without_facts
            .validate_published_health_consistency()
            .is_err());
        assert_eq!(
            (
                ready_without_facts.transition_sequence,
                ready_without_facts.started_mask,
                ready_without_facts.ready_mask,
                ready_without_facts.start_sequences,
                ready_without_facts.start_lifecycle_epochs,
                ready_without_facts.ready_contract_digests,
                ready_without_facts.mm_handoff_fact,
                ready_without_facts.mm_memory_control_fact,
            ),
            before
        );

        let (mut mm_ready_failed, _process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        let mm = mm_ready_failed.roots[2].unwrap();
        mm_ready_failed.started_mask |= 1 << 2;
        mm_ready_failed.start_sequences[2] = 43;
        mm_ready_failed.start_lifecycle_epochs[2] = Some(mm.prepared_lifecycle_epoch());
        mm_ready_failed.ready_failure_facts[2] = Some(BootRootReadyFailureReceipt {
            generation: mm_ready_failed.generation.unwrap(),
            root_index: 2,
            process: mm.process(),
            start_commit_sequence: 43,
            failure_digest: [0xE2; 32],
        });
        let before = (
            mm_ready_failed.transition_sequence,
            mm_ready_failed.started_mask,
            mm_ready_failed.ready_mask,
            mm_ready_failed.ready_failure_facts,
        );
        assert!(mm_ready_failed
            .validate_published_health_consistency()
            .is_err());
        assert_eq!(
            (
                mm_ready_failed.transition_sequence,
                mm_ready_failed.started_mask,
                mm_ready_failed.ready_mask,
                mm_ready_failed.ready_failure_facts,
            ),
            before
        );
    }

    #[test]
    fn hand_empty_ledger_is_not_ordinary_termination_evidence() {
        let mut empty = BootGenerationLedger::new();
        empty.phase = BootGenerationPhase::Active;
        empty.generation = Some(BootGenerationId::new(91).unwrap());
        empty.started_mask = 1 << 1;
        assert!(empty.validate_published_health_consistency().is_err());
        let process = ObjectRef::new(HandleType::Process, 11, 1).unwrap();
        assert!(empty.preflight_root_loss_state(process).is_err());

        let (ledger, process, _source, _waits, _termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        assert!(ledger.validate_published_health_consistency().is_ok());
        assert!(ledger.preflight_root_loss_state(process).is_ok());
        assert!(ledger.root_view_identities[..3].iter().all(Option::is_some));
        assert!(ledger.root_view_identities[3..].iter().all(Option::is_none));
        assert!(ledger.source_lease.is_some());
        assert!(ledger.pm_handoff.is_some());
        assert!(ledger.start_permit_wait_sources[1].is_some());
        assert!(ledger.start_permit_wait_sources[2].is_some());
        assert!(ledger.start_permit_wait_sources[0].is_none());
    }

    #[test]
    fn published_health_validator_rejects_provenance_and_lease_tampering_without_mutation() {
        for case in 0u8..7 {
            let (mut ledger, _process, _source, _waits, _termination) =
                root_termination_fixture(BootGenerationPhase::Active);
            match case {
                0 => ledger.source_lease = None,
                1 => {
                    ledger.source_lease = Some(
                        shared::boot_bundle::BootBundleSourceLeaseReceipt::new(
                            1, 1, 2, 1, [0xA5; 32],
                        )
                        .unwrap(),
                    );
                }
                2 => {
                    let mut root = ledger.roots[1].unwrap();
                    root.source_lease_epoch = 2;
                    ledger.roots[1] = Some(root);
                }
                3 => ledger.root_view_identities[1] = None,
                4 => {
                    let mut identity = ledger.root_view_identities[2].unwrap();
                    identity.digest[0] ^= 1;
                    ledger.root_view_identities[2] = Some(identity);
                }
                5 => ledger.root_view_journal[2] = None,
                6 => ledger.start_permit_wait_sources[1] = None,
                _ => unreachable!(),
            }
            let before_lease_presence: [bool; MAX_BOOT_ROOTS] =
                core::array::from_fn(|index| ledger.root_view_journal[index].is_some());
            let before = (
                ledger.transition_sequence,
                ledger.source_lease,
                ledger.roots,
                ledger.root_view_identities,
                before_lease_presence,
                ledger.start_permit_wait_sources,
            );
            assert!(
                ledger.validate_published_health_consistency().is_err(),
                "provenance tamper case {case} unexpectedly accepted"
            );
            let after_lease_presence: [bool; MAX_BOOT_ROOTS] =
                core::array::from_fn(|index| ledger.root_view_journal[index].is_some());
            assert_eq!(
                (
                    ledger.transition_sequence,
                    ledger.source_lease,
                    ledger.roots,
                    ledger.root_view_identities,
                    after_lease_presence,
                    ledger.start_permit_wait_sources,
                ),
                before
            );
        }

        let (mut mixed, _process, _source, _waits, mut termination) =
            root_termination_fixture(BootGenerationPhase::Active);
        let pm = mixed.roots[0].unwrap();
        mixed.phase = BootGenerationPhase::Unhealthy;
        mixed.started_mask = 0;
        mixed.ready_mask = 0;
        mixed.start_sequences[0] = 0;
        mixed.start_lifecycle_epochs[0] = None;
        mixed.start_sequences[1] = 0;
        mixed.start_lifecycle_epochs[1] = None;
        mixed.pm_handoff = None;
        mixed.unhealthy = Some(BootGenerationFirstFailure::Root {
            root_index: 0,
            reason: BootGenerationUnhealthyReason::RootStartFailed,
        });
        termination.process = pm.process();
        termination.lifecycle_epoch = pm.prepared_lifecycle_epoch();
        termination.address_space = Some(pm.address_space());
        termination.context = Some(pm.expected_context());
        termination.cause = TerminationCause::StartFailed;
        mixed.root_termination_facts[0] = Some(termination);
        let mut fault = BootFault::armed_for_test();
        mixed.root_view_journal[1] = Some(RootViewJournalEntry::Unpublished(
            fixture_unpublished_view_lease(
                &mut fault,
                mixed.roots[1].unwrap().address_space(),
                mixed.generation.unwrap(),
                mixed.roots[1].unwrap().role(),
            ),
        ));
        mixed.start_permit_wait_sources[2] = None;
        let before = (
            mixed.transition_sequence,
            mixed.unhealthy,
            mixed.start_permit_wait_sources,
            mixed.root_termination_facts,
        );
        assert!(mixed.validate_published_health_consistency().is_err());
        assert_eq!(
            (
                mixed.transition_sequence,
                mixed.unhealthy,
                mixed.start_permit_wait_sources,
                mixed.root_termination_facts,
            ),
            before
        );
    }

    #[test]
    fn root_termination_started_state_cause_mismatch_rejects_without_mutation() {
        let (mut started_root, process, _source, _waits, mut termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        let started = started_root.roots[1].unwrap();
        termination.process = started.process();
        termination.lifecycle_epoch = started_root.start_lifecycle_epochs[1].unwrap();
        termination.address_space = Some(started.address_space());
        termination.context = Some(started.expected_context());
        termination.cause = TerminationCause::StartFailed;
        started_root.root_termination_facts[1] = Some(termination);
        let before = (
            started_root.transition_sequence,
            started_root.unhealthy,
            started_root.root_termination_facts,
            started_root.ready_failure_facts,
        );
        assert!(started_root.preflight_root_loss_state(process).is_err());
        assert_eq!(
            (
                started_root.transition_sequence,
                started_root.unhealthy,
                started_root.root_termination_facts,
                started_root.ready_failure_facts,
            ),
            before
        );

        let (mut unstarted_loss, process, _source, _waits, mut termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        let unstarted = unstarted_loss.roots[2].unwrap();
        termination.process = unstarted.process();
        termination.lifecycle_epoch = unstarted.prepared_lifecycle_epoch();
        termination.address_space = Some(unstarted.address_space());
        termination.context = Some(unstarted.expected_context());
        termination.cause = TerminationCause::Fault;
        unstarted_loss.root_termination_facts[2] = Some(termination);
        let before = (
            unstarted_loss.transition_sequence,
            unstarted_loss.unhealthy,
            unstarted_loss.root_termination_facts,
            unstarted_loss.ready_failure_facts,
        );
        assert!(unstarted_loss.preflight_root_loss_state(process).is_err());
        assert_eq!(
            (
                unstarted_loss.transition_sequence,
                unstarted_loss.unhealthy,
                unstarted_loss.root_termination_facts,
                unstarted_loss.ready_failure_facts,
            ),
            before
        );

        let (mut unstarted_initialization, process, _source, _waits, mut termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        let unstarted = unstarted_initialization.roots[2].unwrap();
        termination.process = unstarted.process();
        termination.lifecycle_epoch = unstarted.prepared_lifecycle_epoch();
        termination.address_space = Some(unstarted.address_space());
        termination.context = Some(unstarted.expected_context());
        termination.cause = TerminationCause::InitializationFailed;
        unstarted_initialization.root_termination_facts[2] = Some(termination);
        let before = (
            unstarted_initialization.transition_sequence,
            unstarted_initialization.unhealthy,
            unstarted_initialization.root_termination_facts,
            unstarted_initialization.ready_failure_facts,
        );
        assert!(unstarted_initialization
            .preflight_root_loss_state(process)
            .is_err());
        assert_eq!(
            (
                unstarted_initialization.transition_sequence,
                unstarted_initialization.unhealthy,
                unstarted_initialization.root_termination_facts,
                unstarted_initialization.ready_failure_facts,
            ),
            before
        );
    }

    #[test]
    fn root_loss_exact_replay_preserves_first_cause_and_transition() {
        let (mut ledger, process, _source, _waits, termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        ledger.unhealthy = Some(BootGenerationFirstFailure::Root {
            root_index: 2,
            reason: BootGenerationUnhealthyReason::RootStartFailed,
        });
        let first_cause = ledger.unhealthy;
        let first_transition = ledger.transition_sequence;
        let plan = ledger.preflight_root_loss_state(process).unwrap();
        ledger.commit_root_termination_state(plan, termination);
        let committed_transition = ledger.transition_sequence;
        let replay = ledger.preflight_root_loss_state(process).unwrap();
        assert_eq!(replay.replay_termination(), Some(termination));
        ledger
            .revalidate_root_termination_commit(&replay, termination)
            .unwrap();
        ledger.commit_prevalidated_root_termination_state(replay, termination);
        assert_eq!(ledger.transition_sequence, committed_transition);
        assert_eq!(ledger.unhealthy, first_cause);
        assert_eq!(ledger.root_termination_facts[1], Some(termination));
        assert!(committed_transition > first_transition);
    }

    #[test]
    fn ready_failed_exact_replay_preserves_failure_fact_and_transition() {
        let (mut ledger, process, _source, _waits, mut termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        let digest = [0xD1; 32];
        let receipt = BootRootReadyFailureReceipt {
            generation: ledger.generation.unwrap(),
            root_index: 1,
            process,
            start_commit_sequence: ledger.start_sequences[1],
            failure_digest: digest,
        };
        termination.cause = TerminationCause::InitializationFailed;
        ledger.ready_failure_facts[1] = Some(receipt);
        ledger.root_termination_facts[1] = Some(termination);
        ledger.unhealthy = Some(BootGenerationFirstFailure::Root {
            root_index: 1,
            reason: BootGenerationUnhealthyReason::RootReadyFailed,
        });
        let before = (
            ledger.transition_sequence,
            ledger.unhealthy,
            ledger.ready_failure_facts,
            ledger.root_termination_facts,
        );
        let plan = ledger
            .preflight_root_ready_failure_replay(process, digest)
            .unwrap();
        assert_eq!(plan.replay_termination(), Some(termination));
        ledger.commit_root_termination_state(plan, termination);
        assert_eq!(
            (
                ledger.transition_sequence,
                ledger.unhealthy,
                ledger.ready_failure_facts,
                ledger.root_termination_facts,
            ),
            before
        );
    }

    #[test]
    fn root_termination_replay_rejects_wrong_digest_kind_and_identity_without_mutation() {
        let (mut ledger, process, _source, _waits, mut termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        let digest = [0xD2; 32];
        let receipt = BootRootReadyFailureReceipt {
            generation: ledger.generation.unwrap(),
            root_index: 1,
            process,
            start_commit_sequence: ledger.start_sequences[1],
            failure_digest: digest,
        };
        termination.cause = TerminationCause::InitializationFailed;
        ledger.ready_failure_facts[1] = Some(receipt);
        ledger.root_termination_facts[1] = Some(termination);
        ledger.unhealthy = Some(BootGenerationFirstFailure::Root {
            root_index: 1,
            reason: BootGenerationUnhealthyReason::RootReadyFailed,
        });
        let before = (
            ledger.transition_sequence,
            ledger.unhealthy,
            ledger.ready_failure_facts,
            ledger.root_termination_facts,
        );
        assert!(ledger
            .preflight_root_ready_failure_replay(process, [0xD3; 32])
            .is_err());
        assert!(ledger
            .preflight_root_ready_failure_replay(
                ObjectRef::new(HandleType::Process, 99, 1).unwrap(),
                digest,
            )
            .is_err());
        let (mut lost, lost_process, _source, _waits, lost_termination) =
            root_termination_fixture(BootGenerationPhase::Unhealthy);
        lost.root_termination_facts[1] = Some(lost_termination);
        lost.unhealthy = Some(BootGenerationFirstFailure::Root {
            root_index: 1,
            reason: BootGenerationUnhealthyReason::RootLost,
        });
        let lost_before = (
            lost.transition_sequence,
            lost.unhealthy,
            lost.ready_failure_facts,
            lost.root_termination_facts,
        );
        assert!(lost
            .preflight_root_ready_failure_replay(lost_process, digest)
            .is_err());
        assert_eq!(
            (
                lost.transition_sequence,
                lost.unhealthy,
                lost.ready_failure_facts,
                lost.root_termination_facts,
            ),
            lost_before
        );
        assert_eq!(
            (
                ledger.transition_sequence,
                ledger.unhealthy,
                ledger.ready_failure_facts,
                ledger.root_termination_facts,
            ),
            before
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
            bulk_terminal_disposition: crate::invocation::BulkTerminalDisposition::NoBulk,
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

    fn boot_terminal_owner_fixture(
        foundation_mask: u16,
    ) -> (
        BootGenerationLedger,
        BootAuth,
        BootFault,
        BootResident,
        WaitCore<4, 4, 4>,
        StartFact,
        crate::lifecycle::BootRootLaunchDraft,
        crate::lifecycle::BootRootLaunchDraft,
        WaitSourceId,
        WaitSourceId,
    ) {
        let generation = BootGenerationId::new(91).unwrap();
        let pm_role = RootRoleId::new(1).unwrap();
        let mm_role = RootRoleId::new(2).unwrap();
        let child_role = RootRoleId::new(3).unwrap();

        let mut lifecycle = BootAuth::new(NoopPublication::new());
        let mut fault = BootFault::armed_for_test();
        let mut resident = BootResident::new(ResidentCapabilityKey::for_test());
        let (pm_layout, pm_draft, pm_lease) = build_boot_unpublished_root(
            &mut lifecycle,
            &mut fault,
            &mut resident,
            generation,
            pm_role,
            crate::lifecycle::LaunchOperationId::new(501).unwrap(),
            2,
        );
        let (mm_layout, mm_draft, mm_lease) = build_boot_unpublished_root(
            &mut lifecycle,
            &mut fault,
            &mut resident,
            generation,
            mm_role,
            crate::lifecycle::LaunchOperationId::new(502).unwrap(),
            0,
        );
        let (child_layout, child_draft, child_lease) = build_boot_unpublished_root(
            &mut lifecycle,
            &mut fault,
            &mut resident,
            generation,
            child_role,
            crate::lifecycle::LaunchOperationId::new(503).unwrap(),
            0,
        );

        let permit_bounds = GrantBounds::new(Rights::NONE, Deadline::new(90, 3), 0, 0);
        let mm_handle = lifecycle
            .prepare_boot_root_start_permit_handle(&pm_draft, &mm_draft, 0, permit_bounds)
            .unwrap();
        let child_handle = lifecycle
            .prepare_boot_root_start_permit_handle(&pm_draft, &child_draft, 1, permit_bounds)
            .unwrap();
        let mut staged = [Some(mm_handle), Some(child_handle)];
        let staging = lifecycle
            .prepare_boot_root_handle_staging(&pm_draft, &staged)
            .unwrap();
        lifecycle.commit_boot_root_handle_staging(&pm_draft, staging, &mut staged);
        let pm_initial_table = lifecycle.handles(pm_draft.process()).unwrap().snapshot_id();

        let pm_blueprint = boot_root_blueprint(0, pm_role, 0, pm_layout, 2);
        let mm_blueprint = boot_root_blueprint(1, mm_role, 0, mm_layout, 0);
        let child_blueprint = boot_root_blueprint(2, child_role, 0, child_layout, 0);
        let mut roots = [None; MAX_BOOT_ROOTS];
        roots[0] = Some(pm_blueprint);
        roots[1] = Some(mm_blueprint);
        roots[2] = Some(child_blueprint);
        let mut blueprint = boot_generation_blueprint_for_test(
            [0xA5; 32],
            3,
            0,
            1,
            crate::boot_generation::BootGenerationRequirements {
                root_processes: 3,
                root_threads: 3,
                root_address_spaces: 3,
                root_start_permits: 3,
                root_launch_authorities: 3,
                mapping_records: 15,
                memory_objects: 15,
                initial_handle_slots: 2,
                ..crate::boot_generation::BootGenerationRequirements::default()
            },
            roots,
        );

        blueprint.foundation_root_mask = foundation_mask;

        let mut ledger = BootGenerationLedger::new();
        ledger.generation = Some(generation);
        ledger.blueprint = Some(blueprint);
        ledger.phase = BootGenerationPhase::RootsMaterialized;
        ledger.roots[0] = Some(boot_receipt(
            generation,
            pm_blueprint,
            &pm_draft,
            pm_layout,
            pm_initial_table,
        ));
        BootGenerationPolicyRegistry::init_into(&mut ledger.invocation_policies, generation);
        ledger.policy_generation = Some(generation);
        ledger.roots[1] = Some(boot_receipt(
            generation,
            mm_blueprint,
            &mm_draft,
            mm_layout,
            lifecycle.handles(mm_draft.process()).unwrap().snapshot_id(),
        ));
        ledger.roots[2] = Some(boot_receipt(
            generation,
            child_blueprint,
            &child_draft,
            child_layout,
            lifecycle
                .handles(child_draft.process())
                .unwrap()
                .snapshot_id(),
        ));
        ledger.source_lease = Some(
            shared::boot_bundle::BootBundleSourceLeaseReceipt::new(1, 1, 1, 1, [0xA5; 32]).unwrap(),
        );
        ledger.phase = BootGenerationPhase::InventoryBound;
        let mut identities = [None; MAX_BOOT_ROOTS];
        let mut leases = [const { None }; MAX_BOOT_ROOTS];
        for (index, lease) in [pm_lease, mm_lease, child_lease].into_iter().enumerate() {
            identities[index] = Some(RootViewLeaseAdoptionIdentity {
                address_space: lease.address_space(),
                pager_mode: lease.pager_mode(),
                digest: lease.digest(),
                count: lease.count(),
            });
            leases[index] = Some(lease);
        }
        let adoption = ledger
            .preflight_root_view_lease_adoption(generation, identities)
            .unwrap();
        ledger.commit_root_view_lease_adoption(adoption, leases);
        let pm_lease = ledger.root_view_journal[0]
            .take()
            .and_then(RootViewJournalEntry::into_unpublished)
            .unwrap();
        let pm_root = ledger.preflight_root(generation, 0).unwrap();
        let pm_start = start_boot_root(&mut lifecycle, &mut fault, pm_root, None, pm_lease);
        // This ledger/lifecycle fixture omits materializer inventory; keep its retained PM
        // handoff exact without claiming production PM publication evidence.
        let pinned_permit_mask = 0b110;
        ledger.pm_handoff = Some(BootPmHandoffReceipt {
            generation,
            bundle_digest: blueprint.bundle_digest,
            pm_process: pm_start.process,
            pm_initial_table,
            pinned_permit_mask,
            handoff_digest: boot_pm_handoff_digest(
                generation,
                blueprint.bundle_digest,
                pm_start.process,
                pm_initial_table,
                pinned_permit_mask,
                &ledger.roots,
                blueprint.root_count,
                blueprint.pm_root_index,
            ),
        });
        ledger.phase = BootGenerationPhase::RootsMaterialized;
        let mut waits: WaitCore<4, 4, 4> = WaitCore::new();
        ledger.arm_start_permit_wait_facets(&mut waits).unwrap();
        let mm_wait_source = ledger
            .resolve_start_permit_wait_source(
                mm_draft.permit(),
                START_PERMIT_READY_COMMIT_ELIGIBLE | START_PERMIT_READY_TERMINAL,
            )
            .unwrap();
        let child_wait_source = ledger
            .resolve_start_permit_wait_source(
                child_draft.permit(),
                START_PERMIT_READY_COMMIT_ELIGIBLE | START_PERMIT_READY_TERMINAL,
            )
            .unwrap();
        assert_eq!(
            waits.source_snapshot(mm_wait_source),
            Ok((1, START_PERMIT_READY_COMMIT_ELIGIBLE))
        );
        assert_eq!(
            waits.source_snapshot(child_wait_source),
            Ok((1, START_PERMIT_READY_COMMIT_ELIGIBLE))
        );

        ledger.phase = BootGenerationPhase::Active;
        ledger.started_mask = 1;
        ledger.ready_mask = 1;
        ledger.ready_contract_digests[0] = pm_blueprint.ready_contract_digest;
        ledger.start_sequences[0] = pm_start.start_commit_sequence;
        ledger.start_lifecycle_epochs[0] = Some(pm_start.lifecycle_epoch);
        assert!(matches!(
            lifecycle.process_lifecycle(pm_start.process),
            Ok(crate::lifecycle::ProcessLifecycle::Live)
        ));
        assert!(matches!(
            lifecycle.process_lifecycle(child_draft.process()),
            Ok(crate::lifecycle::ProcessLifecycle::Prepared)
        ));
        assert!(matches!(
            lifecycle.process_lifecycle(mm_draft.process()),
            Ok(crate::lifecycle::ProcessLifecycle::Prepared)
        ));

        (
            ledger,
            lifecycle,
            fault,
            resident,
            waits,
            pm_start,
            mm_draft,
            child_draft,
            mm_wait_source,
            child_wait_source,
        )
    }

    #[test]
    fn active_seed_typed_abandon_close_and_dual_ack_survive_reuse_before_pm_loss() {
        for close_first in [true, false] {
            // Trusted finite blueprint fixture; actual Lifecycle/Fault/Resident owners are used.
            // This does not stand in for authenticated M1 artifacts or a native trap execution.
            let (
                mut ledger,
                mut lifecycle,
                mut fault,
                mut resident,
                mut waits,
                pm_start,
                mm_draft,
                seed_draft,
                mm_source,
                seed_source,
            ) = boot_terminal_owner_fixture(0b011);
            let generation = ledger.generation.unwrap();
            let root = ledger.preflight_root(generation, 2).unwrap();
            let raw = shared::kernel_abi::RawHandle::new(1, 1, HandleType::StartPermit).unwrap();
            for wrong in [
                shared::kernel_abi::RawHandle::INVALID,
                shared::kernel_abi::RawHandle::new(1, 1, HandleType::Clock).unwrap(),
                shared::kernel_abi::RawHandle::new(0, 1, HandleType::StartPermit).unwrap(),
            ] {
                assert!(lifecycle
                    .preflight_abandon_boot_permit_observation(pm_start.process, root, wrong)
                    .is_err());
                assert_eq!(ledger.root_termination_facts[2], None);
                assert_eq!(
                    waits.source_snapshot(seed_source),
                    Ok((1, START_PERMIT_READY_COMMIT_ELIGIBLE))
                );
            }
            assert!(lifecycle
                .preflight_abandon_boot_permit_observation(mm_draft.process(), root, raw)
                .is_err());
            let mut close = Some(
                lifecycle
                    .preflight_abandon_boot_permit_observation(pm_start.process, root, raw)
                    .unwrap(),
            );
            let independent = waits.create_source().unwrap();
            let independent_thread = ThreadKey::new(3, 1).unwrap();
            waits.bind_thread(independent_thread).unwrap();
            let WaitStart::Prepared(independent_wait) = waits
                .prepare_wait(
                    independent_thread,
                    &[WaitSpec {
                        source: independent,
                        interests: 1,
                        observed_sequence: 0,
                        user_key: 91,
                    }],
                    Deadline::new(90, 3),
                    Deadline::new(80, 3),
                )
                .unwrap()
            else {
                panic!("independent observer must wait")
            };
            assert_eq!(
                waits.commit_wait(independent_wait, Deadline::new(81, 3)),
                Ok(WaitCommit::Waiting)
            );
            let mut arena = crate::endpoint::EndpointArena::<1, 4>::new();
            let mut publications = crate::endpoint::PublicationPermitArena::<1>::new();
            let mut handoff = crate::boot_memory_handoff::BootMemoryHandoffAuthority::new();
            let mut invocations = crate::invocation::InvocationArena::<4>::new();
            let mut facets = crate::boot_machine_facets::BootMachineFacetAuthority::new();
            let mut devices = crate::device::DeviceAuthority::<0, 0>::new();
            let mut scratch = core::mem::MaybeUninit::uninit();
            crate::boot_start::BootStartScratch::init_in_place(&mut scratch);
            let failed = {
                let mut endpoints = crate::endpoint::EndpointAuthority::new(&mut arena, &mut waits);
                crate::boot_start::abandon_post_mm_root(
                    &mut ledger,
                    &mut lifecycle,
                    &mut endpoints,
                    &mut publications,
                    &mut handoff,
                    &mut invocations,
                    &mut facets,
                    &mut devices,
                    &mut fault,
                    &mut resident,
                    pm_start.process,
                    root.permit(),
                    unsafe { scratch.assume_init_mut() },
                )
                .unwrap()
            };
            let termination = *failed.value();
            assert!(failed.wakes().as_slice().is_empty());
            assert_eq!(ledger.phase(), BootGenerationPhase::Active);
            assert_eq!(ledger.health().unwrap().unhealthy, None);
            assert_eq!(ledger.root_termination_facts[2], Some(termination));
            assert_eq!(
                lifecycle.termination_fact(seed_draft.process()),
                Ok(termination)
            );
            assert_eq!(waits.registration_count(), 1);
            assert_eq!(waits.source_snapshot(independent), Ok((0, 0)));
            assert_eq!(
                waits.source_snapshot(mm_source),
                Ok((1, START_PERMIT_READY_COMMIT_ELIGIBLE))
            );
            assert_eq!(
                waits.source_snapshot(seed_source),
                Ok((u64::MAX, START_PERMIT_READY_TERMINAL))
            );
            let error = crate::boot_start::BootRootStartError::AuthorityRejected(
                KernelStatus::OperationDenied,
            );
            assert_eq!(
                crate::production_runtime::formal_post_mm_terminal_start_failure_status(
                    &ledger,
                    root,
                    termination,
                    error
                ),
                Ok(KernelStatus::OperationDenied)
            );
            for status in [0, termination.status + 1] {
                let mut wrong = termination;
                wrong.status = status;
                assert!(
                    crate::production_runtime::formal_post_mm_terminal_start_failure_status(
                        &ledger, root, wrong, error
                    )
                    .is_err()
                );
            }
            let mut wrong_generation = root;
            wrong_generation.generation = BootGenerationId::new(92).unwrap();
            let mut wrong_role = root;
            wrong_role.expected_role = mm_draft.role();
            for wrong in [wrong_generation, wrong_role] {
                assert!(
                    crate::production_runtime::formal_post_mm_terminal_start_failure_status(
                        &ledger,
                        wrong,
                        termination,
                        error
                    )
                    .is_err()
                );
            }
            let mut wrong_actor = termination;
            wrong_actor.actor = TerminationActor::ProcessSelf;
            assert!(
                crate::production_runtime::formal_post_mm_terminal_start_failure_status(
                    &ledger,
                    root,
                    wrong_actor,
                    error
                )
                .is_err()
            );
            let wrong_root = ledger.preflight_root(generation, 1).unwrap();
            assert!(ledger
                .preflight_terminal_root_closure(
                    wrong_root,
                    termination,
                    ledger.retained_terminal_root_fault_rollback(root).unwrap()
                )
                .is_err());
            if close_first {
                lifecycle.commit_close_terminal_boot_permit(close.take().unwrap());
            }
            let rollback = ledger.retained_terminal_root_fault_rollback(root).unwrap();
            assert!(lifecycle
                .prepare_terminal_boot_root_final_release(root, rollback, &resident, &waits)
                .is_err());
            let mut scrubbed = 0;
            while let Some(request) = lifecycle
                .next_resident_scrub_request(root.process(), termination.exit, &resident)
                .unwrap()
            {
                // Exact receipt from the host HS model; no guest/hardware claim.
                let receipt = crate::fault::ScrubbedResidentReceipt::from_hivebase(
                    request.page(),
                    request.backing_operation(),
                )
                .unwrap();
                lifecycle
                    .commit_resident_scrub(root.process(), termination.exit, &mut resident, receipt)
                    .unwrap();
                scrubbed += 1;
            }
            assert!(scrubbed > 0);
            let final_plan = lifecycle
                .prepare_terminal_boot_root_final_release(root, rollback, &resident, &waits)
                .unwrap();
            ledger
                .preflight_terminal_root_closure(root, termination, rollback)
                .unwrap();
            let completion = lifecycle.commit_unpublished_rollback_final_release(
                final_plan,
                &mut waits,
                &mut resident,
            );
            ledger
                .record_unpublished_root_completion(root, completion)
                .unwrap();
            assert_eq!(ledger.completed_root_mask(), Err(KernelStatus::WrongState));
            assert_eq!(
                ledger.pending_seed_root_reclaim_mask(),
                Err(KernelStatus::WrongState)
            );
            lifecycle
                .acknowledge_completion(completion.process, completion.exit)
                .unwrap();
            ledger
                .acknowledge_unpublished_root_completion(completion.process, completion.exit)
                .unwrap();
            if !close_first {
                lifecycle.commit_close_terminal_boot_permit(close.take().unwrap());
            }
            assert_eq!(
                lifecycle.handles(pm_start.process).unwrap().resolve(
                    raw,
                    HandleType::StartPermit,
                    Rights::NONE
                ),
                Err(KernelStatus::StaleHandle)
            );
            assert_eq!(ledger.completed_root_mask(), Ok(0b100));
            assert_eq!(ledger.pending_seed_root_reclaim_mask(), Ok(0));
            assert_eq!(
                ledger.reclaimable_root_terminations(true).unwrap().count(),
                0
            );
            assert_eq!(ledger.root_termination_facts[2], Some(termination));
            assert_eq!(waits.registration_count(), 1);
            assert_eq!(
                waits.source_snapshot(seed_source),
                Ok((u64::MAX, START_PERMIT_READY_TERMINAL))
            );
            let (replacement_layout, replacement, replacement_lease) = build_boot_unpublished_root(
                &mut lifecycle,
                &mut fault,
                &mut resident,
                BootGenerationId::new(92).unwrap(),
                RootRoleId::new(4).unwrap(),
                crate::lifecycle::LaunchOperationId::new(504).unwrap(),
                0,
            );
            assert_eq!(replacement.process().slot, root.process().slot);
            assert_eq!(
                replacement.process().generation,
                root.process().generation + 1
            );
            assert_eq!(replacement.address_space().slot, root.address_space().slot);
            assert_eq!(
                replacement.address_space().generation,
                root.address_space().generation + 1
            );
            // Allocation alone preserves the old completion observer. An actual second
            // typed final release below replaces it in the same Process slot.
            assert_eq!(lifecycle.termination_fact(root.process()), Ok(termination));
            let seal = initial_layout_seal_digest_for_authority(&replacement_layout.seal);
            let table = lifecycle
                .prepare_boot_root_handle_abort(&replacement)
                .unwrap();
            let failure = lifecycle
                .prepare_boot_start_failure(&replacement, None)
                .unwrap();
            let rollback = fault
                .prepare_unpublished_fault_rollback(&replacement_lease)
                .unwrap();
            let detach = lifecycle
                .preflight_boot_unpublished_detach_from_draft(
                    &replacement,
                    seal,
                    &replacement_lease,
                    &fault,
                    &resident,
                )
                .unwrap();
            lifecycle.commit_boot_unpublished_detach(detach, &mut resident);
            let rollback = fault
                .commit_unpublished_fault_rollback(replacement_lease, rollback)
                .unwrap();
            lifecycle.commit_boot_root_handle_abort(table, &mut BootObjects::new());
            let next =
                lifecycle.commit_boot_start_failure(failure, KernelStatus::ProcessExiting as u64);
            while let Some(request) = lifecycle
                .next_resident_scrub_request(next.process, next.exit, &resident)
                .unwrap()
            {
                let receipt = crate::fault::ScrubbedResidentReceipt::from_hivebase(
                    request.page(),
                    request.backing_operation(),
                )
                .unwrap();
                lifecycle
                    .commit_resident_scrub(next.process, next.exit, &mut resident, receipt)
                    .unwrap();
            }
            let final_release = lifecycle
                .prepare_unpublished_rollback_final_release(
                    &replacement,
                    3,
                    seal,
                    rollback,
                    &resident,
                    &waits,
                )
                .unwrap();
            let replaced = lifecycle.commit_unpublished_rollback_final_release(
                final_release,
                &mut waits,
                &mut resident,
            );
            assert_eq!(lifecycle.completion_record(next.process), Ok(replaced));
            assert!(lifecycle.termination_fact(root.process()).is_err());
            assert!(lifecycle.completion_record(root.process()).is_err());
            assert_eq!(ledger.completed_root_mask(), Ok(0b100));
            let plan = ledger
                .preflight_pm_loss_with_wait(pm_start.process, &waits)
                .unwrap();
            assert!(plan.unstarted_roots()[2].is_none());
            assert!(plan.unstarted_roots()[1].is_some());
            // NoopPublication omits production's StartCommit Wait binding. Bind the
            // exact PM thread before exercising its original D90 freeze preflight.
            waits
                .bind_thread(
                    ThreadKey::new(pm_start.thread.slot, pm_start.thread.generation).unwrap(),
                )
                .unwrap();
            let mut memory_control = crate::memory_control::MemoryControlAuthority::new();
            let pm_loss = {
                let mut endpoints = crate::endpoint::EndpointAuthority::new(&mut arena, &mut waits);
                crate::boot_start::terminate_boot_pm(
                    &mut ledger,
                    &mut lifecycle,
                    &mut endpoints,
                    &mut publications,
                    &mut handoff,
                    &mut invocations,
                    &mut memory_control,
                    &mut facets,
                    &mut devices,
                    &mut fault,
                    &mut resident,
                    pm_start.process,
                    crate::lifecycle::ExitOperationId::new(777).unwrap(),
                    TerminationCause::ExitDeclared,
                    TerminationActor::ProcessSelf,
                    17,
                )
                .unwrap()
            };
            assert_eq!(pm_loss.value().process, pm_start.process);
            assert_eq!(ledger.phase(), BootGenerationPhase::Unhealthy);
            assert_eq!(ledger.root_completion_records[2], Some(completion));
            assert_eq!(ledger.completed_root_mask(), Ok(0b100));
            assert_eq!(ledger.root_termination_facts[2], Some(termination));
            assert_eq!(waits.source_snapshot(independent), Ok((0, 0)));
            assert_eq!(waits.registration_count(), 1);
        }
    }

    #[test]
    fn pm_termination_after_mm_start_failed_still_sees_exact_pm_and_cleans_pending_child() {
        let (
            mut ledger,
            mut lifecycle,
            mut fault,
            mut resident,
            mut waits,
            pm_start,
            mm_draft,
            child_draft,
            mm_wait_source,
            child_wait_source,
        ) = boot_terminal_owner_fixture(0b111);
        let generation = ledger.generation.unwrap();
        let blueprint = ledger.blueprint.unwrap();
        let observer = ThreadKey::new(3, 1).unwrap();
        waits.bind_thread(observer).unwrap();
        let WaitStart::Prepared(child_wait) = waits
            .prepare_wait(
                observer,
                &[WaitSpec {
                    source: child_wait_source,
                    interests: START_PERMIT_READY_TERMINAL,
                    observed_sequence: 1,
                    user_key: 0xD90,
                }],
                Deadline::new(90, 3),
                Deadline::new(80, 3),
            )
            .unwrap()
        else {
            panic!(
                "terminal observer must block until the first MM StartFailed commit terminalizes the child StartPermit"
            );
        };
        assert_eq!(
            waits.commit_wait(child_wait, Deadline::new(81, 3)),
            Ok(WaitCommit::Waiting)
        );
        let (mm_termination, mm_failure) = commit_boot_start_failed_from_ledger(
            &mut ledger,
            &mut lifecycle,
            &mut fault,
            &mut resident,
            &mut waits,
            generation,
            pm_start.process,
            1,
        );
        assert_eq!(mm_failure.wakes().as_slice(), &[child_wait]);
        let mm_observed = waits.take_result(child_wait).unwrap();
        assert_eq!(mm_observed.status, KernelStatus::Success);
        assert_eq!(mm_observed.readiness, START_PERMIT_READY_TERMINAL);
        let mm_plan = ledger.root_start_plan_for_unpublished_rollback(1).unwrap();
        assert_eq!(mm_plan.permit_wait_source(), Some(mm_wait_source));
        let mm_terminal_stamp = lifecycle
            .boot_root_permit_observation_revocation(pm_start.process, mm_plan)
            .expect("the original typed StartFailed keeps its PM observation stamp");
        assert_eq!(mm_terminal_stamp.epoch, 0);
        assert_eq!(
            lifecycle.observe_boot_root_start_commit(mm_plan),
            Err(KernelStatus::StalePermit)
        );
        let mm_raw = shared::kernel_abi::RawHandle::new(0, 1, HandleType::StartPermit).unwrap();
        let mm_close = lifecycle
            .preflight_close_terminal_boot_permit(pm_start.process, mm_plan, mm_raw)
            .expect("Aborted Close uses the original terminal permit without a Live target gate");
        lifecycle.commit_close_terminal_boot_permit(mm_close);
        assert_eq!(
            lifecycle.termination_fact(mm_plan.process()),
            Ok(mm_termination)
        );
        assert_eq!(
            ledger.root_termination_fact(mm_plan.process()),
            Ok(Some(mm_termination))
        );
        assert_eq!(
            lifecycle.handles(pm_start.process).unwrap().resolve(
                mm_raw,
                HandleType::StartPermit,
                Rights::NONE
            ),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            waits.source_snapshot(mm_wait_source),
            Ok((u64::MAX, START_PERMIT_READY_TERMINAL))
        );
        assert_eq!(
            waits.source_snapshot(child_wait_source),
            Ok((u64::MAX, START_PERMIT_READY_TERMINAL))
        );
        let child_plan = ledger.root_start_plan_for_unpublished_rollback(2).unwrap();
        assert_eq!(child_plan.permit_wait_source(), Some(child_wait_source));
        assert_eq!(ledger.root_view_lease_present(child_plan), Ok(true));
        assert_eq!(ledger.root_view_lease_present(mm_plan), Ok(false));
        assert_eq!(ledger.started_mask, 1);
        assert_eq!(ledger.ready_mask, 1);
        assert_eq!(ledger.root_termination_facts[0], None);
        assert_eq!(
            ledger.exact_mm_start_failed_reply_facts(pm_start),
            Ok((
                ledger.roots[0].unwrap(),
                ledger.roots[1].unwrap(),
                mm_termination
            ))
        );
        assert_eq!(
            ledger.health().unwrap().unhealthy,
            Some(BootGenerationFirstFailure::Root {
                root_index: 1,
                reason: BootGenerationUnhealthyReason::RootStartFailed
            })
        );
        assert_eq!(
            ledger.root_termination_fact(mm_draft.process()),
            Ok(Some(mm_termination))
        );
        assert!(matches!(
            lifecycle.prepare_boot_root_terminal_cleanup_from_ledger(mm_plan, pm_start.process),
            Ok(crate::lifecycle::PreparedBootRootTerminalCleanup::AlreadyTerminal)
        ));
        assert!(matches!(
            lifecycle.process_lifecycle(mm_draft.process()),
            Ok(crate::lifecycle::ProcessLifecycle::ExitPending)
        ));
        assert!(matches!(
            lifecycle.process_lifecycle(child_draft.process()),
            Ok(crate::lifecycle::ProcessLifecycle::Prepared)
        ));
        assert_eq!(
            lifecycle.address_space_phase(
                ObjectRef::new(
                    HandleType::AddressSpace,
                    mm_draft.address_space().slot,
                    mm_draft.address_space().generation,
                )
                .unwrap(),
            ),
            Ok(crate::lifecycle::AddressSpacePhase::DetachedAwaitingScrub)
        );
        waits
            .bind_thread(ThreadKey::new(pm_start.thread.slot, pm_start.thread.generation).unwrap())
            .unwrap();
        let mut arena = crate::endpoint::EndpointArena::<4, 1>::new();
        let mut endpoints = crate::endpoint::EndpointAuthority::new(&mut arena, &mut waits);
        let mut publication_permits = crate::endpoint::PublicationPermitArena::<4>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = MemoryControlAuthority::new();
        let mut machine_facets = BootMachineFacetAuthority::new();
        let mut devices = DeviceAuthority::<4, 4>::new();

        let mut audit_invocations = crate::invocation::InvocationArena::<4>::new();
        let child_lease = ledger
            .preflight_terminal_root_view_lease(child_plan)
            .unwrap();
        let child_lease_digest = child_lease.digest();
        let child_lease_count = child_lease.count();
        let child_lease_epochs: [_; MAX_LAYOUT_MAPPINGS] =
            core::array::from_fn(|index| child_lease.epoch(index));
        assert!(matches!(
            ledger.rolled_back_generation_roots(),
            Err(KernelStatus::WrongState)
        ));
        let result = boot_start::terminate_boot_pm(
            &mut ledger,
            &mut lifecycle,
            &mut endpoints,
            &mut publication_permits,
            &mut handoff,
            &mut audit_invocations,
            &mut memory_control,
            &mut machine_facets,
            &mut devices,
            &mut fault,
            &mut resident,
            pm_start.process,
            crate::lifecycle::ExitOperationId::new(777).unwrap(),
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            17,
        );
        let result = result.expect(
            "post-MM StartFailed PM termination must keep PM's exact published ownership and clean the remaining pending child",
        );
        let termination = *result.value();
        assert!(result.wakes().as_slice().is_empty());
        assert_eq!(termination.process, pm_start.process);
        assert_eq!(
            termination.exit,
            crate::lifecycle::ExitOperationId::new(777).unwrap()
        );
        assert_eq!(termination.cause, TerminationCause::ExitDeclared);
        assert_eq!(termination.actor, TerminationActor::ProcessSelf);
        assert_eq!(termination.status, 17);
        assert_eq!(termination.lifecycle_epoch, pm_start.lifecycle_epoch);
        assert_eq!(termination.address_space, Some(pm_start.address_space));
        assert_eq!(termination.context, Some(pm_start.context));
        assert_eq!(
            ledger.root_termination_fact(pm_start.process),
            Ok(Some(termination))
        );
        assert_eq!(
            ledger.root_termination_fact(mm_draft.process()),
            Ok(Some(mm_termination))
        );
        assert_eq!(
            lifecycle.termination_fact(mm_draft.process()),
            Ok(mm_termination)
        );
        let child_termination = lifecycle.termination_fact(child_draft.process()).unwrap();
        assert_eq!(child_termination.cause, TerminationCause::StartFailed);
        assert_eq!(
            ledger.root_termination_fact(child_draft.process()),
            Ok(Some(child_termination))
        );
        assert!(matches!(
            lifecycle.prepare_boot_root_terminal_cleanup_from_ledger(child_plan, pm_start.process),
            Ok(crate::lifecycle::PreparedBootRootTerminalCleanup::AlreadyTerminal)
        ));
        assert_eq!(ledger.root_view_lease_present(child_plan), Ok(false));
        let child_rollback = ledger
            .retained_terminal_root_fault_rollback(child_plan)
            .expect("typed child rollback fact must remain readable after PM cleanup");
        assert!(ledger
            .rolled_back_generation_roots()
            .unwrap()
            .eq([child_termination]));
        assert_eq!(child_rollback.address_space(), child_plan.address_space());
        assert_eq!(
            child_rollback.pager_mode(),
            InitialPagerMode::BootWired {
                generation: child_plan.generation(),
                role: child_plan.role(),
            }
        );
        assert_eq!(child_rollback.lease_count(), child_lease_count);
        assert_eq!(child_rollback.lease_digest(), child_lease_digest);
        assert_ne!(child_rollback.closure_digest(), [0; 32]);
        for (index, epoch) in child_lease_epochs.iter().enumerate() {
            assert_eq!(child_rollback.epoch(index), *epoch);
        }
        assert_eq!(
            ledger.retained_terminal_root_fault_rollback(mm_plan),
            Err(BootGenerationLedgerError::InvalidFailureFact)
        );
        let mut wrong_root = child_plan;
        wrong_root.root_index = mm_plan.root_index;
        assert!(ledger
            .retained_terminal_root_fault_rollback(wrong_root)
            .is_err());
        let mut wrong_epoch = child_plan;
        wrong_epoch.expected_lifecycle_epoch = LifecycleEpoch::new(999).unwrap();
        assert!(ledger
            .retained_terminal_root_fault_rollback(wrong_epoch)
            .is_err());
        let child_bit = 1u16 << child_plan.root_index;
        ledger.started_mask |= child_bit;
        assert!(ledger
            .retained_terminal_root_fault_rollback(child_plan)
            .is_err());
        ledger.started_mask &= !child_bit;
        let saved_child_termination = ledger.root_termination_facts[child_plan.root_index as usize];
        ledger.root_termination_facts[child_plan.root_index as usize] = None;
        assert!(ledger
            .retained_terminal_root_fault_rollback(child_plan)
            .is_err());
        ledger.root_termination_facts[child_plan.root_index as usize] = saved_child_termination;
        let mut wrong_termination = saved_child_termination.unwrap();
        wrong_termination.exit = ExitOperationId::new(999).unwrap();
        ledger.root_termination_facts[child_plan.root_index as usize] = Some(wrong_termination);
        assert!(ledger
            .retained_terminal_root_fault_rollback(child_plan)
            .is_err());
        assert!(ledger.validate_published_health_consistency().is_err());
        ledger.root_termination_facts[child_plan.root_index as usize] = saved_child_termination;
        assert_eq!(
            ledger.retained_terminal_root_fault_rollback(child_plan),
            Ok(child_rollback)
        );
        let child_index = child_plan.root_index as usize;
        let saved_identity = ledger.root_view_identities[child_index].unwrap();
        ledger.root_view_identities[child_index]
            .as_mut()
            .unwrap()
            .digest[0] ^= 1;
        assert!(ledger.root_view_lease_present(child_plan).is_err());
        assert!(ledger.validate_published_health_consistency().is_err());
        assert!(matches!(
            ledger.rolled_back_generation_roots(),
            Err(KernelStatus::StalePermit)
        ));
        ledger.root_view_identities[child_index] = Some(saved_identity);
        assert_eq!(
            endpoints.wait_core_mut().source_snapshot(child_wait_source),
            Ok((u64::MAX, START_PERMIT_READY_TERMINAL))
        );
        assert_eq!(
            endpoints.wait_core_mut().source_snapshot(mm_wait_source),
            Ok((u64::MAX, START_PERMIT_READY_TERMINAL))
        );
        assert!(lifecycle
            .handles(child_draft.process())
            .unwrap()
            .is_quiescent());
        assert_eq!(
            lifecycle.handles(child_draft.process()).unwrap().pending(),
            0
        );
        assert_eq!(
            lifecycle.handles(child_draft.process()).unwrap().occupied(),
            0
        );
        assert!(matches!(
            lifecycle.process_lifecycle(pm_start.process),
            Ok(crate::lifecycle::ProcessLifecycle::ExitPending)
        ));
        assert!(matches!(
            lifecycle.process_lifecycle(child_draft.process()),
            Ok(crate::lifecycle::ProcessLifecycle::ExitPending)
        ));
        assert_eq!(
            ledger.health().unwrap().unhealthy,
            Some(BootGenerationFirstFailure::Root {
                root_index: 1,
                reason: BootGenerationUnhealthyReason::RootStartFailed
            })
        );
        assert_eq!(ledger.health().unwrap().started_mask, 1);
        assert_eq!(ledger.health().unwrap().ready_mask, 1);
        assert!(lifecycle
            .prepare_terminal_boot_root_final_release(
                child_plan,
                child_rollback,
                &resident,
                endpoints.wait_core(),
            )
            .is_err());
        let mut scrubbed = 0;
        while let Some(request) = lifecycle
            .next_resident_scrub_request(child_plan.process(), child_termination.exit, &resident)
            .unwrap()
        {
            // Host HS model: only acknowledge the exact request from the real detach journal.
            let receipt = crate::fault::ScrubbedResidentReceipt::from_hivebase(
                request.page(),
                request.backing_operation(),
            )
            .unwrap();
            lifecycle
                .commit_resident_scrub(
                    child_plan.process(),
                    child_termination.exit,
                    &mut resident,
                    receipt,
                )
                .unwrap();
            scrubbed += 1;
        }
        assert!(scrubbed > 0);
        assert!(lifecycle
            .prepare_unpublished_rollback_final_release(
                &child_draft,
                child_plan.root_index(),
                child_plan.initial_layout_seal_digest(),
                child_rollback,
                &resident,
                endpoints.wait_core(),
            )
            .is_ok());
        let mut wrong_authority = child_plan;
        wrong_authority.expected_launch_authority = mm_plan.launch_authority();
        let mut wrong_launch = child_plan;
        wrong_launch.expected_launch_operation = mm_plan.launch_operation();
        let mut wrong_thread = child_plan;
        wrong_thread.expected_thread = pm_start.thread;
        let mut wrong_seal = child_plan;
        wrong_seal.expected_initial_layout_seal_digest[0] ^= 1;
        for wrong in [wrong_authority, wrong_launch, wrong_thread, wrong_seal] {
            assert!(lifecycle
                .prepare_terminal_boot_root_final_release(
                    wrong,
                    child_rollback,
                    &resident,
                    endpoints.wait_core(),
                )
                .is_err());
        }
        assert!(lifecycle
            .prepare_terminal_boot_root_final_release(
                child_plan,
                child_rollback,
                &resident,
                endpoints.wait_core(),
            )
            .is_ok());
        // Preparation leaves completion to the later joint wave, after PM observations close.
        assert!(lifecycle.completion_record(child_plan.process()).is_err());
        assert_eq!(
            lifecycle.termination_fact(child_plan.process()),
            Ok(child_termination)
        );

        ledger
            .preflight_terminal_root_closure(child_plan, child_termination, child_rollback)
            .unwrap();
        for status in [0, child_termination.status + 1] {
            let mut wrong = child_termination;
            wrong.status = status;
            assert!(ledger
                .preflight_terminal_root_closure(child_plan, wrong, child_rollback)
                .is_err());
            assert_eq!(ledger.root_completion_records[child_index], None);
            assert!(!ledger.root_completion_acknowledged[child_index]);
        }
        ledger.root_completion_acknowledged[child_index] = true;
        assert!(ledger
            .preflight_terminal_root_closure(child_plan, child_termination, child_rollback)
            .is_err());
        ledger.root_completion_acknowledged[child_index] = false;

        // Real PM final close precedes child permit recycling. This host fixture proves the
        // two domains' ordering and exact child admission, not full generation retirement.
        drop(endpoints);
        lifecycle
            .begin_reclaim(termination.process, termination.exit)
            .unwrap();
        let detach = lifecycle
            .prepare_d130_address_space_reclaim(
                termination.process,
                termination.exit,
                &mut fault,
                &mut resident,
            )
            .unwrap();
        lifecycle
            .commit_d130_address_space_reclaim(detach, &mut fault, &mut resident)
            .unwrap();
        while let Some(request) = lifecycle
            .next_resident_scrub_request(termination.process, termination.exit, &resident)
            .unwrap()
        {
            let receipt = crate::fault::ScrubbedResidentReceipt::from_hivebase(
                request.page(),
                request.backing_operation(),
            )
            .unwrap();
            lifecycle
                .commit_resident_scrub(
                    termination.process,
                    termination.exit,
                    &mut resident,
                    receipt,
                )
                .unwrap();
        }
        let mut replies = crate::reply::ReplyArena::<4>::new();
        let mut ipc = crate::ipc_core::IpcAuthority::new(
            &mut arena,
            &mut audit_invocations,
            &mut replies,
            &mut waits,
        );
        let mut objects = BootObjects::new();
        let mut router =
            crate::boot_memory_handoff::BootObjectRouter::new_runtime_with_memory_control(
                &mut objects,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
            );
        let pm_final = lifecycle
            .prepare_published_d90_final_release(
                termination.process,
                termination.exit,
                &fault,
                &mut ipc,
                &mut router,
                &resident,
            )
            .unwrap();
        let child_final = lifecycle
            .prepare_terminal_boot_root_final_release(
                child_plan,
                child_rollback,
                &resident,
                ipc.wait_core(),
            )
            .unwrap();
        ledger
            .preflight_terminal_root_closure(child_plan, child_termination, child_rollback)
            .unwrap();
        let pm_closure = ledger
            .preflight_published_root_closure(
                pm_final.process(),
                pm_final.exit(),
                termination.lifecycle_epoch,
                pm_final.address_space(),
                pm_final.expected_initial_layout_seal_digest(),
                termination,
            )
            .unwrap();
        let pm_completion = lifecycle.commit_published_d90_final_release(
            &mut fault,
            pm_final,
            &mut ipc,
            &mut router,
            &mut resident,
        );
        // The MM observation was already closed above; PM final release closes only
        // the remaining child observation in its exact handle table.
        assert_eq!(pm_completion.handle_table_closure.closed_handle_count(), 1);
        let child_completion = lifecycle.commit_unpublished_rollback_final_release(
            child_final,
            ipc.wait_core_mut(),
            &mut resident,
        );
        assert_ne!(child_completion.termination.status, 0);
        for status in [0, child_termination.status + 1] {
            let mut wrong = child_completion;
            wrong.termination.status = status;
            assert!(ledger
                .record_unpublished_root_completion(child_plan, wrong)
                .is_err());
            assert_eq!(ledger.root_completion_records[child_index], None);
            assert_eq!(ledger.root_address_space_closure_facts[child_index], None);
            assert!(!ledger.root_completion_acknowledged[child_index]);
        }
        let journal = ledger.root_view_journal[child_index].take();
        assert!(ledger
            .record_unpublished_root_completion(child_plan, child_completion)
            .is_err());
        ledger.root_view_journal[child_index] = journal;
        ledger.started_mask |= child_bit;
        assert!(ledger
            .record_unpublished_root_completion(child_plan, child_completion)
            .is_err());
        ledger.started_mask &= !child_bit;
        ledger
            .record_unpublished_root_completion(child_plan, child_completion)
            .unwrap();
        assert_eq!(
            ledger.terminal_root_completion_acknowledged(child_plan, child_completion),
            Ok(false)
        );
        lifecycle
            .acknowledge_completion(child_completion.process, child_completion.exit)
            .unwrap();
        ledger
            .acknowledge_unpublished_root_completion(
                child_completion.process,
                child_completion.exit,
            )
            .unwrap();
        assert_eq!(
            ledger.terminal_root_completion_acknowledged(child_plan, child_completion),
            Ok(true)
        );
        ledger
            .record_unpublished_root_completion(child_plan, child_completion)
            .unwrap();
        assert_eq!(
            ledger.root_completion_records[child_index],
            Some(child_completion)
        );
        assert!(ledger.root_completion_acknowledged[child_index]);

        assert_eq!(ledger.completed_root_mask(), Ok(child_bit));
        assert!(ledger
            .rolled_back_generation_roots()
            .unwrap()
            .next()
            .is_none());
        assert!(ledger
            .terminated_generation_roots()
            .unwrap()
            .eq([termination]));

        let saved_completion = ledger.root_completion_records[child_index];
        ledger.root_completion_records[child_index] = None;
        assert_eq!(ledger.completed_root_mask(), Err(KernelStatus::StalePermit));
        ledger.root_completion_records[child_index] = saved_completion;
        ledger.root_completion_acknowledged[child_index] = false;
        assert_eq!(ledger.completed_root_mask(), Err(KernelStatus::WrongState));
        assert!(ledger.rolled_back_generation_roots().is_err());
        ledger.root_completion_acknowledged[child_index] = true;
        let saved_closure = ledger.root_address_space_closure_facts[child_index];
        ledger.root_address_space_closure_facts[child_index] = None;
        assert_eq!(ledger.completed_root_mask(), Err(KernelStatus::StalePermit));
        ledger.root_address_space_closure_facts[child_index] = saved_closure;
        ledger.root_completion_records[MAX_BOOT_ROOTS - 1] = saved_completion;
        assert_eq!(ledger.completed_root_mask(), Err(KernelStatus::StalePermit));
        ledger.root_completion_records[MAX_BOOT_ROOTS - 1] = None;

        drop(ipc);
        drop(router);
        let (_reused_process_layout, reused_process, _reused_process_lease) =
            build_boot_unpublished_root(
                &mut lifecycle,
                &mut fault,
                &mut resident,
                generation,
                RootRoleId::new(44).unwrap(),
                crate::lifecycle::LaunchOperationId::new(901).unwrap(),
                0,
            );
        assert_eq!(reused_process.process().slot, child_plan.process().slot);
        assert_ne!(
            reused_process.process().generation,
            child_plan.process().generation
        );
        // The published record also remains canonical after its AddressSpace slot was reused.
        ledger.commit_published_root_completion(pm_closure, pm_completion);
        assert_eq!(ledger.completed_root_mask(), Err(KernelStatus::WrongState));
        lifecycle
            .acknowledge_completion(pm_completion.process, pm_completion.exit)
            .unwrap();
        ledger
            .acknowledge_published_root_completion(pm_completion.process, pm_completion.exit)
            .unwrap();
        let completed = child_bit | 1u16 << blueprint.pm_root_index;
        let (_reused_space_layout, reused_space, _reused_space_lease) = build_boot_unpublished_root(
            &mut lifecycle,
            &mut fault,
            &mut resident,
            generation,
            RootRoleId::new(45).unwrap(),
            crate::lifecycle::LaunchOperationId::new(902).unwrap(),
            0,
        );
        assert_eq!(
            reused_space.address_space().slot,
            child_plan.address_space().slot
        );
        assert_ne!(
            reused_space.address_space().generation,
            child_plan.address_space().generation
        );
        assert_eq!(
            lifecycle.termination_fact(child_plan.process()),
            Ok(child_termination)
        );
        assert_eq!(
            lifecycle.process_lifecycle(reused_process.process()),
            Ok(crate::lifecycle::ProcessLifecycle::Prepared)
        );
        assert!(lifecycle
            .address_space_phase(
                ObjectRef::new(
                    HandleType::AddressSpace,
                    child_plan.address_space().slot,
                    child_plan.address_space().generation,
                )
                .unwrap()
            )
            .is_err());
        // The actual lifecycle slots have changed; retained completion is still canonical.
        // Other roots remain pending, and this observation neither repairs nor refunds them.
        assert_eq!(ledger.completed_root_mask(), Ok(completed));
        assert_ne!(
            ledger.completed_root_mask().unwrap(),
            ledger.known_root_mask().unwrap()
        );
        assert!(ledger
            .rolled_back_generation_roots()
            .unwrap()
            .next()
            .is_none());
        assert!(ledger
            .terminated_generation_roots()
            .unwrap()
            .next()
            .is_none());
        // A valid acknowledged published record cannot certify a different ledger slot.
        let mm_index = mm_plan.root_index() as usize;
        assert_eq!(ledger.root_completion_records[mm_index], None);
        ledger.root_completion_records[mm_index] = Some(pm_completion);
        assert_eq!(ledger.completed_root_mask(), Err(KernelStatus::StalePermit));
        ledger.root_completion_records[mm_index] = None;
        ledger.root_completion_records[child_index] = Some(pm_completion);
        assert_eq!(ledger.completed_root_mask(), Err(KernelStatus::StalePermit));
        ledger.root_completion_records[child_index] = saved_completion;
        assert_eq!(reused_space.process().slot, pm_start.process.slot);
        assert_ne!(
            reused_space.process().generation,
            pm_start.process.generation
        );
        assert_eq!(
            lifecycle.termination_fact(pm_start.process),
            Ok(termination)
        );
        // Occupation preserves the old tombstone. The next real completion replaces it;
        // the generation ledger's original typed records must survive that replacement too.
        for (layout, draft, lease, old_process) in [
            (
                _reused_process_layout,
                reused_process,
                _reused_process_lease,
                child_plan.process(),
            ),
            (
                _reused_space_layout,
                reused_space,
                _reused_space_lease,
                pm_start.process,
            ),
        ] {
            let seal = initial_layout_seal_digest_for_authority(&layout.seal);
            let table = lifecycle.prepare_boot_root_handle_abort(&draft).unwrap();
            let failure = lifecycle.prepare_boot_start_failure(&draft, None).unwrap();
            let rollback = fault.prepare_unpublished_fault_rollback(&lease).unwrap();
            let detach = lifecycle
                .preflight_boot_unpublished_detach_from_draft(
                    &draft, seal, &lease, &fault, &resident,
                )
                .unwrap();
            lifecycle.commit_boot_unpublished_detach(detach, &mut resident);
            let rollback = fault
                .commit_unpublished_fault_rollback(lease, rollback)
                .unwrap();
            lifecycle.commit_boot_root_handle_abort(table, &mut BootObjects::new());
            let next =
                lifecycle.commit_boot_start_failure(failure, KernelStatus::ProcessExiting as u64);
            while let Some(request) = lifecycle
                .next_resident_scrub_request(next.process, next.exit, &resident)
                .unwrap()
            {
                let receipt = crate::fault::ScrubbedResidentReceipt::from_hivebase(
                    request.page(),
                    request.backing_operation(),
                )
                .unwrap();
                lifecycle
                    .commit_resident_scrub(next.process, next.exit, &mut resident, receipt)
                    .unwrap();
            }
            let final_release = lifecycle
                .prepare_unpublished_rollback_final_release(
                    &draft, 3, seal, rollback, &resident, &waits,
                )
                .unwrap();
            let replaced = lifecycle.commit_unpublished_rollback_final_release(
                final_release,
                &mut waits,
                &mut resident,
            );
            assert_eq!(lifecycle.completion_record(next.process), Ok(replaced));
            assert!(lifecycle.termination_fact(old_process).is_err());
            assert!(lifecycle.completion_record(old_process).is_err());
            assert_eq!(ledger.completed_root_mask(), Ok(completed));
            assert!(ledger
                .terminated_generation_roots()
                .unwrap()
                .next()
                .is_none());
            assert!(ledger
                .rolled_back_generation_roots()
                .unwrap()
                .next()
                .is_none());
        }
        assert_eq!(ledger.completed_root_mask(), Ok(completed));
        assert_ne!(completed, ledger.known_root_mask().unwrap());
        assert!(ledger
            .terminated_generation_roots()
            .unwrap()
            .next()
            .is_none());
    }
}

#[cfg(test)]
mod m1_terminal_identity_tests {
    use super::*;
    use shared::{
        boot_bundle::{BootBundleSourceLeaseReceipt, BootBundleSourceReleaseReceipt},
        boot_private_handoff::BootInventoryBindingFacts,
    };

    fn identity(workspace: u64) -> M1LocalSourceIdentity {
        M1LocalSourceIdentity::new(
            2, 3, 4, [0x31; 32], false, workspace, 8192, 4096, [0x32; 32],
        )
        .unwrap()
    }
    // A ledger fixture exercises only retained terminal admission, not native M1 startup.
    fn ledger(identity: M1LocalSourceIdentity, phase: BootGenerationPhase) -> BootGenerationLedger {
        let generation = BootGenerationId::new(7).unwrap();
        let mut ledger = BootGenerationLedger::new();
        ledger.generation = Some(generation);
        BootGenerationPolicyRegistry::init_into(&mut ledger.invocation_policies, generation);
        ledger.policy_generation = Some(generation);
        ledger.source_lease = Some(BootBundleSourceLeaseReceipt::from_m1_local(identity));
        ledger.blueprint = Some(crate::boot_generation::boot_generation_blueprint_for_test(
            identity.local_digest(),
            1,
            0,
            0,
            BootGenerationRequirements::default(),
            [None; MAX_BOOT_ROOTS],
        ));
        let facts = BootInventoryBindingFacts::new(
            7,
            2,
            3,
            4,
            identity.local_digest(),
            [0x41; 32],
            [0x42; 32],
            [0x43; 32],
            9,
            2,
            1_000_003,
        )
        .unwrap()
        .with_m1_local_source(Some(identity))
        .unwrap();
        ledger.inventory_bound = Some(BootInventoryBoundReceipt::from_test(facts, 4096, 1, 1));
        ledger.resident_receipt = Some(BootResidentMaterializationReceipt {
            generation,
            source_lease_epoch: 4,
            bundle_digest: identity.local_digest(),
            root_mask: 1,
            resident_pages: 1,
            resident_attachments: 1,
            root_set_digest: [0x51; 32],
            materialized_operation_digest: [0x52; 32],
        });
        ledger.phase = phase;
        ledger
    }
    #[test]
    fn m1_frozen_ack_requires_same_retained_local_source_and_resident_root_set() {
        for variant in 0..3 {
            let mut ledger = ledger(identity(12), BootGenerationPhase::SourceReleasePending);
            let receipt_identity = if variant == 1 {
                identity(13)
            } else {
                identity(12)
            };
            let root_set = if variant == 2 { [0x53; 32] } else { [0x51; 32] };
            let mut facts = ledger.inventory_bound.unwrap().facts();
            if variant == 1 {
                facts = BootInventoryBindingFacts::new(
                    7,
                    2,
                    3,
                    4,
                    receipt_identity.local_digest(),
                    [0x41; 32],
                    [0x42; 32],
                    [0x43; 32],
                    9,
                    2,
                    1_000_003,
                )
                .unwrap()
                .with_m1_local_source(Some(receipt_identity))
                .unwrap();
            }
            let bound = BootInventoryBoundReceipt::from_test(facts, 4096, 1, 1);
            let release = BootBundleSourceReleaseReceipt::from_m1_local(
                receipt_identity,
                7,
                [0x52; 32],
                root_set,
            )
            .unwrap();
            let frozen = BootInventoryFrozenReceipt::from_test(bound, release).unwrap();
            let before = ledger.transition_sequence;
            if variant == 0 {
                ledger.acknowledge_inventory_frozen(frozen).unwrap();
                assert_eq!(ledger.phase(), BootGenerationPhase::RootsMaterialized);
                ledger.acknowledge_inventory_frozen(frozen).unwrap();
            } else {
                assert_eq!(
                    ledger.acknowledge_inventory_frozen(frozen),
                    Err(BootGenerationLedgerError::WrongSourceLease)
                );
                assert_eq!(ledger.phase(), BootGenerationPhase::SourceReleasePending);
                assert_eq!(ledger.transition_sequence, before);
                assert!(ledger.inventory_frozen.is_none());
            }
        }
    }
    #[test]
    fn m1_failed_ack_requires_actual_cleanup_identity_and_exact_retry() {
        let mut ledger = ledger(identity(12), BootGenerationPhase::InventoryBound);
        let make = |local| {
            BootGenerationRollbackReceipt::from_materializer_cleanup(
                BootGenerationId::new(7).unwrap(),
                [0x32; 32],
                4,
                Some(local),
                1,
                1,
                1,
                1,
                1,
                [0x61; 32],
            )
            .unwrap()
        };
        let rollback = make(identity(12));
        let bound = ledger.inventory_bound.unwrap();
        let source =
            BootBundleSourceRollbackReceipt::from_m1_local(identity(12), 7, [0x61; 32]).unwrap();
        let failed = BootInventoryFailedReceipt::from_test(bound, source).unwrap();
        let before = ledger.transition_sequence;
        assert_eq!(
            ledger.acknowledge_inventory_failed(make(identity(13)), failed),
            Err(BootGenerationLedgerError::InvalidRollbackReceipt)
        );
        assert_eq!(ledger.transition_sequence, before);
        assert_eq!(ledger.phase(), BootGenerationPhase::InventoryBound);
        ledger
            .acknowledge_inventory_failed(rollback, failed)
            .unwrap();
        assert_eq!(ledger.phase(), BootGenerationPhase::Empty);
        ledger
            .acknowledge_inventory_failed(rollback, failed)
            .unwrap();
        assert!(ledger.source_lease.is_none());
    }
}
