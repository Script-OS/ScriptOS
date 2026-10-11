//! Physical storage for one production runtime authority graph.
//!
//! This module owns the aggregate type and its in-place initialization protocol. A booted kernel
//! artifact may instantiate it exactly once. Process/Thread/HandleTable truth remains in the
//! artifact-specific publication implementation because publication must project exact scheduler
//! slots without manufacturing an overlapping table borrow.
//!
//! The aggregate deliberately exposes no whole-owner reference and no safe constructor. Kernel
//! entry/trap code may only project one exact field through the unsafe raw-pointer functions below
//! while holding its single runtime mutation gate. The separate legacy and formal kernel artifacts
//! are mutually exclusive boot products; they may each instantiate this type during the C7
//! migration, but no artifact may contain two live instances or a runtime selector between them.

use core::mem::MaybeUninit;

use security::Deadline;
use shared::{
    boot_bundle::MAX_BOOT_ROOTS,
    boot_root::MAX_BOOT_ENDPOINT_QUEUE_UNITS,
    kernel_abi::{
        CapInvokeRequest, HandleType, KernelStatus, TrapResultWords, MAX_WAIT_SPECS,
        PROCESS_CONTROL_BUFFER_MAX_BYTES,
    },
};

#[cfg(target_arch = "riscv64")]
use crate::boot_generation::BootRootPolicy;
use crate::lifecycle::{MAX_BULK_BUFFER_MAPPING_PAGES, MAX_LAYOUT_MAPPINGS};

use crate::{
    boot_generation_ledger::{
        BootGenerationHealth, BootGenerationLedger, BootGenerationLedgerError,
        BootGenerationLedgerError::UnknownRootProcess, BootGenerationMaterialization,
        BootGenerationPhase, BootGenerationWaitCommit, BootRootStartPlan,
        PreparedBootRootReadyWait, PreparedPublishedRootClosure, BOOT_GENERATION_POLICY_SETS,
    },
    boot_materializer::{BootMaterializerError, BootPublishedRollbackOutcome},
    boot_start::{
        commit_prevalidated_ordinary_boot_root_d90, prepare_ordinary_boot_root_exit_d90,
        prepare_ordinary_boot_root_ready_failed_d90, revalidate_ordinary_boot_root_d90,
        terminate_boot_mm, terminate_boot_root, terminate_boot_root_ready_failed,
        BootPmTerminationError, BootRootExitError, BootRootStartError, PreparedBootPmD90,
        PreparedBootRootD90,
    },
    capability::{HandleTable, ObjectRef, MAX_HANDLES_PER_PROCESS},
    device_gateway::{
        preflight_device_interrupt_publication, DeviceGenerationOwnerSlot,
        ProductionDeviceGatewayTransport, ProductionDmaControlPage,
    },
    endpoint::{EndpointArena, EndpointAuthority, PublicationPermitArena},
    fault::FaultDispatchAuthority,
    invocation::InvocationArena,
    ipc_core::IpcAuthority,
    lifecycle::{
        AddressSpaceClosureKind, AddressSpacePhase, BootGenerationId, CompletionRecord,
        ExecutionSubject, ExitOperationId, FormalFirstVuExecution, PermitIssuer,
        PreparedAddressSpaceSwitch, PreparedPublishedD90FinalRelease,
        PreparedUnpublishedRollbackFinalRelease, ProcessHandleTableAccess,
        ProcessPublicationAccess, StartCommitAuthority, StartFact, TerminationActor,
        TerminationCause, TerminationFact,
    },
    objects::ObjectAuthority,
    reply::{ReplyArena, REPLY_USE},
    vm,
    wait::{WaitCore, WakeBatch},
    MemoryControlAuthority, ProductionBootGenerationState, ProductionResidentPageState,
};

#[cfg(target_arch = "riscv64")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FormalMmReadyDispatchError {
    Fatal(KernelStatus),
    Retry {
        stage: crate::boot_materializer::BootMaterializerRetryStage,
        status: KernelStatus,
    },
}

#[cfg(target_arch = "riscv64")]
impl From<KernelStatus> for FormalMmReadyDispatchError {
    fn from(status: KernelStatus) -> Self {
        Self::Fatal(status)
    }
}

#[cfg(target_arch = "riscv64")]
use crate::buffer::{snapshot_control_buffer, ControlBufferSnapshotSource};
#[cfg(any(test, target_arch = "riscv64"))]
use crate::endpoint::ENDPOINT_INVOKE;
#[cfg(target_arch = "riscv64")]
use crate::lifecycle::CurrentUserRangePermit;

#[cfg(target_arch = "riscv64")]
use crate::{
    boot_memory_handoff::BootMemoryHandoffPhase,
    endpoint::{ENDPOINT_RECEIVE, ENDPOINT_WAIT_RECEIVE},
    lifecycle::FORMAL_EXIT_OPERATION,
    memory_control::MemoryControlPhase,
};
#[cfg(any(test, target_arch = "riscv64"))]
use security::RevocationStamp;
#[cfg(any(test, target_arch = "riscv64"))]
use shared::kernel_abi::{InvokeMode, RawHandle, ENDPOINT_REQUEST_AVAILABLE};
#[cfg(any(test, target_arch = "riscv64"))]
use shared::kernel_abi::{
    DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT, DEVICE_OPERATION_BIND_DMA,
    DEVICE_OPERATION_DESCRIBE_BLOCK_NAMESPACE, DEVICE_OPERATION_MAP_MMIO,
    DEVICE_OPERATION_UNMAP_MMIO,
};

#[cfg(target_arch = "riscv64")]
use shared::kernel_abi::{
    META_OPERATION_CLOSE, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER, START_PERMIT_OPERATION_COMMIT,
    START_PERMIT_READY_MASK,
};

#[cfg(any(test, target_arch = "riscv64"))]
use shared::memory_service::{
    MmDeviceLayoutSpec, MmSystemMemoryRequestId,
    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
    MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
};

#[cfg(any(test, target_arch = "riscv64"))]
use shared::memory_service::{
    MM_SYSTEM_MEMORY_INTERFACE_ID, MM_SYSTEM_MEMORY_INTERFACE_REVISION,
    MM_SYSTEM_MEMORY_OPERATION_SET_ID,
};

#[cfg(target_arch = "riscv64")]
use crate::ipc_core::{
    invocation_request_from_cap, minted_revocation, InvocationPeerTable, InvokeStartRequest,
    InvokeStartResult,
};

#[cfg(any(test, target_arch = "riscv64"))]
use crate::{
    capability::{
        map_grant_use_error, read_invocation_descriptor, Capability, HandleTableSnapshotId,
        ObjectAccess, TransferRequest, BUFFER_BIND_DMA, BUFFER_READ, BUFFER_READ_WRITE,
    },
    device::{
        DeviceBinding, DeviceClass, DeviceInterruptDelivery, PreparedDeviceInterruptPublication,
        DEVICE_CONTROL,
    },
    endpoint::EndpointRoute,
    fault::ResidentPageSource,
    invocation::{
        BulkTerminalDisposition, CallContext, InvocationAuditBinding, InvocationAuthority,
        InvocationReplyBinding, InvocationRequest, INVOCATION_CANCEL, INVOCATION_TAKE_RESULT,
        INVOCATION_TERMINAL, INVOCATION_WAIT,
    },
    ipc_core::{
        InterfacePolicyAccess, InvocationCallKind, PreparedBoundedReceive,
        PreparedBoundedReceiveOutcome, PreparedInvocationClose, PreparedInvokeStart,
        PreparedReplyAttempt, PreparedTakeResult, ReplyCommit, ReplyRequest,
    },
    lifecycle::{AddressSpaceId, CallerIdentityAccess, MappingRecord, PageShareMode, SealedCaller},
    wait::{
        prepare_wait_control, ThreadKey, WaitCommit, WaitId, WaitObjectAccess, WaitSourceId,
        WaitStart,
    },
};

#[cfg(any(test, target_arch = "riscv64"))]
use crate::boot_generation_ledger::BootRootMaterializationReceipt;

#[cfg(any(test, target_arch = "riscv64"))]
use crate::boot_materializer::BootMaterializerRollbackReceipt;

#[cfg(any(test, target_arch = "riscv64"))]
use security::GrantBounds;
#[cfg(any(test, target_arch = "riscv64"))]
use security::Rights;

#[cfg(any(test, target_arch = "riscv64"))]
use shared::kernel_abi::{
    pack_wait_observation, AbsoluteDeadline, InvocationResultEnvelope, ReceivedCallerIdentity,
    ReceivedInvocationEnvelope, ReceivedIssuerKind, ReceivedSubjectKind, TransferMode,
    VirtualLayoutReservationId, WaitArguments, WaitControlRequest, WaitOperation,
    DEVICE_READY_INTERRUPT_PENDING, DEVICE_READY_MASK, DEVICE_READY_TERMINAL,
    ENDPOINT_OPERATION_RECEIVE, INVOCATION_RESULT_ENVELOPE_HEADER_BYTES,
    INVOCATION_RESULT_ENVELOPE_MAX_BYTES, RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES,
    RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES, REPLY_OPERATION_COMMIT,
};

#[cfg(test)]
use crate::boot_private_handoff::BootPrivateBindExchange;
#[cfg(target_arch = "riscv64")]
use crate::boot_private_handoff::ProductionBootPrivateBindExchange;
#[cfg(target_arch = "riscv64")]
use shared::boot_private_handoff::{
    BOOT_PRIVATE_SOURCE_WINDOW_BASE, BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES,
};

/// Current C3 production build profile.
///
/// These values are bounded kernel-image capacities, not Native ABI promises and not a fixed root
/// topology. Generation admission must reject any complete graph which does not fit them.
pub const PRODUCTION_PROCESS_SLOTS: usize = 14;
pub const PRODUCTION_THREAD_SLOTS: usize = 32;
pub const PRODUCTION_ENDPOINTS: usize = BOOT_GENERATION_POLICY_SETS;
pub const PRODUCTION_ENDPOINT_QUEUE_UNITS: usize = MAX_BOOT_ENDPOINT_QUEUE_UNITS as usize;
pub const PRODUCTION_INVOCATIONS_PER_THREAD: usize = 2;
pub const PRODUCTION_INVOCATIONS: usize =
    PRODUCTION_THREAD_SLOTS * PRODUCTION_INVOCATIONS_PER_THREAD;
pub const PRODUCTION_REPLIES: usize = PRODUCTION_INVOCATIONS;
pub const PRODUCTION_PUBLICATION_PERMITS: usize = PRODUCTION_ENDPOINTS;
pub const PRODUCTION_BUFFERS: usize = PRODUCTION_PROCESS_SLOTS * 2;
pub const PRODUCTION_CONTROL_BUFFER_BYTES: usize = PROCESS_CONTROL_BUFFER_MAX_BYTES as usize;
pub const PRODUCTION_DEVICES: usize = 4;
pub const PRODUCTION_DEVICE_ATTACHMENTS: usize = 16;
// The generation owns one Audit source independently of every process/Invocation lifetime.
pub const PRODUCTION_WAIT_SOURCES: usize =
    PRODUCTION_ENDPOINTS + PRODUCTION_INVOCATIONS + MAX_BOOT_ROOTS + PRODUCTION_DEVICES + 1;
pub const PRODUCTION_WAIT_REGISTRATIONS: usize = PRODUCTION_THREAD_SLOTS * MAX_WAIT_SPECS as usize;
/// Every boot root retains one LaunchAuthority for its lifecycle. Match the Native build's
/// complete roster; generation admission and reservation still enforce the actual capacity.
#[cfg(not(feature = "c4-memory-import"))]
pub const PRODUCTION_LAUNCH_AUTHORITIES: usize = shared::system_boot::C3_SYSTEM_ROOT_COUNT as usize;
#[cfg(feature = "c4-memory-import")]
pub const PRODUCTION_LAUNCH_AUTHORITIES: usize = shared::system_boot::C4_SYSTEM_ROOT_COUNT as usize;

pub type ProductionWaitCore =
    WaitCore<PRODUCTION_THREAD_SLOTS, PRODUCTION_WAIT_SOURCES, PRODUCTION_WAIT_REGISTRATIONS>;
pub type ProductionObjects = ObjectAuthority<
    PRODUCTION_BUFFERS,
    PRODUCTION_CONTROL_BUFFER_BYTES,
    PRODUCTION_DEVICES,
    PRODUCTION_DEVICE_ATTACHMENTS,
>;
pub type ProductionEndpoints = EndpointArena<PRODUCTION_ENDPOINTS, PRODUCTION_ENDPOINT_QUEUE_UNITS>;
pub type ProductionInvocations = InvocationArena<PRODUCTION_INVOCATIONS>;
pub type ProductionReplies = ReplyArena<PRODUCTION_REPLIES>;
pub type ProductionPublicationPermits = PublicationPermitArena<PRODUCTION_PUBLICATION_PERMITS>;
pub(crate) type ProductionDeviceGenerationOwner =
    DeviceGenerationOwnerSlot<ProductionDeviceGatewayTransport, ProductionDmaControlPage>;
#[cfg(any(test, target_arch = "riscv64"))]
type ProductionIpcAuthority<'a> = IpcAuthority<
    'a,
    PRODUCTION_ENDPOINTS,
    PRODUCTION_ENDPOINT_QUEUE_UNITS,
    PRODUCTION_INVOCATIONS,
    PRODUCTION_REPLIES,
    PRODUCTION_THREAD_SLOTS,
    PRODUCTION_WAIT_SOURCES,
    PRODUCTION_WAIT_REGISTRATIONS,
>;
pub type ProductionLifeAuthority<PUB> = StartCommitAuthority<
    PRODUCTION_PROCESS_SLOTS,
    PRODUCTION_THREAD_SLOTS,
    PRODUCTION_PROCESS_SLOTS,
    MAX_HANDLES_PER_PROCESS,
    PRODUCTION_PROCESS_SLOTS,
    PRODUCTION_LAUNCH_AUTHORITIES,
    PUB,
    { vm::PRODUCTION_VM_POOL_PAGES },
>;
pub type ProductionFaultAuthority =
    FaultDispatchAuthority<PRODUCTION_THREAD_SLOTS, PRODUCTION_PROCESS_SLOTS, MAX_LAYOUT_MAPPINGS>;
pub(crate) type ProductionPreparedBootRootD90 =
    PreparedBootRootD90<PRODUCTION_THREAD_SLOTS, PRODUCTION_ENDPOINTS, PRODUCTION_THREAD_SLOTS>;
pub(crate) type ProductionPreparedBootPmD90 = PreparedBootPmD90<
    PRODUCTION_THREAD_SLOTS,
    PRODUCTION_PUBLICATION_PERMITS,
    PRODUCTION_ENDPOINTS,
    PRODUCTION_THREAD_SLOTS,
>;

/// One kernel-owned non-PM D90 transaction, on a current-root trap or after the PM barrier.
/// The variant preserves MM's extra control/handoff proof; it is transient operation storage.
pub(crate) enum PreparedGenerationRootD90 {
    Ordinary(ProductionPreparedBootRootD90),
    Mm(
        crate::boot_start::PreparedBootMmD90<
            PRODUCTION_THREAD_SLOTS,
            PRODUCTION_ENDPOINTS,
            PRODUCTION_THREAD_SLOTS,
        >,
    ),
}

impl PreparedGenerationRootD90 {
    pub(crate) fn root_plan(&self) -> &ProductionPreparedBootRootD90 {
        match self {
            Self::Ordinary(plan) => plan,
            Self::Mm(plan) => plan.root_plan(),
        }
    }

    pub(crate) fn event_preview(
        &self,
    ) -> &crate::wait::PreparedWaitEventBatch<PRODUCTION_THREAD_SLOTS, { MAX_BOOT_ROOTS * 2 }> {
        match self {
            Self::Ordinary(plan) => plan.wait_event_batch(),
            Self::Mm(plan) => plan.event_preview(),
        }
    }
}

#[cfg(target_arch = "riscv64")]
struct FormalBootPermitWaitObjects<'a, PUB>
where
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    lifecycle: &'a ProductionLifeAuthority<PUB>,
    ledger: &'a BootGenerationLedger,
    owner: ObjectRef,
}

#[cfg(target_arch = "riscv64")]
pub(crate) struct FormalControlSnapshotSource<'a> {
    permit: Option<CurrentUserRangePermit<'a>>,
}

#[cfg(target_arch = "riscv64")]
impl ControlBufferSnapshotSource for FormalControlSnapshotSource<'_> {
    fn copy_control_snapshot(
        &mut self,
        fact: StartFact,
        local_va: u64,
        output: &mut [u8],
    ) -> Result<(), KernelStatus> {
        let permit = self.permit.take().ok_or(KernelStatus::OperationDenied)?;
        if permit.process() != fact.process
            || permit.thread() != fact.thread
            || permit.lifecycle_epoch() != fact.lifecycle_epoch
            || permit.address_space() != fact.address_space
            || permit.local_va() != local_va
            || permit.bytes() != output.len()
        {
            return Err(KernelStatus::OperationDenied);
        }
        crate::uaccess::copy_from_current_user(permit, output)
    }
}

#[cfg(target_arch = "riscv64")]
impl<PUB> ObjectAccess for FormalBootPermitWaitObjects<'_, PUB>
where
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        self.ledger.preflight_published_health()?;
        let root = self
            .ledger
            .published_root_plan_for_permit(self.owner, object)?;
        self.lifecycle
            .boot_root_permit_observation_revocation(self.owner, root)
    }

    fn buffer_len(&self, _object: ObjectRef) -> Result<usize, KernelStatus> {
        Err(KernelStatus::WrongHandleType)
    }

    fn read_buffer_exact(
        &self,
        _object: ObjectRef,
        _output: &mut [u8],
    ) -> Result<(), KernelStatus> {
        Err(KernelStatus::WrongHandleType)
    }

    fn retain(&mut self, _object: ObjectRef) -> Result<(), KernelStatus> {
        Err(KernelStatus::OperationDenied)
    }

    fn release(&mut self, _object: ObjectRef) {
        unreachable!("formal boot WaitOne never transfers an object reference")
    }
}

#[cfg(target_arch = "riscv64")]
impl<PUB> WaitObjectAccess for FormalBootPermitWaitObjects<'_, PUB>
where
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    fn resolve_wait_source(
        &self,
        object: ObjectRef,
        granted_rights: Rights,
        interests: u32,
    ) -> Result<crate::wait::WaitSourceId, KernelStatus> {
        if granted_rights != Rights::NONE {
            return Err(KernelStatus::OperationDenied);
        }
        self.ledger
            .resolve_start_permit_wait_source(object, interests)
    }
}

/// Process/Thread/frame/stack/satp, generation, StartFact, sealed caller and HandleTable
/// snapshot captured before WaitCore may publish Registering. Hardware CSRs stay live in
/// the trap leaf and are rechecked there; this token only stores the execution tuple the
/// leaf already proved against those CSRs.
#[cfg(target_arch = "riscv64")]
#[derive(Clone, Copy)]
struct FormalWaitTrapIdentity {
    current_process: ObjectRef,
    current_execution_thread: ObjectRef,
    current_address_space_satp: usize,
    current_frame: usize,
    current_kernel_stack_top: usize,
    generation: BootGenerationId,
    caller_start: StartFact,
    caller_identity: SealedCaller,
    current_table_snapshot: HandleTableSnapshotId,
}

#[cfg(target_arch = "riscv64")]
impl FormalWaitTrapIdentity {
    fn capture<PUB>(
        lifecycle: &ProductionLifeAuthority<PUB>,
        ledger: &BootGenerationLedger,
        current: &FormalFirstVuExecution,
    ) -> Result<Self, KernelStatus>
    where
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
    {
        let caller_start = lifecycle.start_fact(current.process())?;
        let caller_identity = lifecycle.sealed_caller(current.process())?;
        let generation = ledger.active_runtime_generation()?;
        let (caller_blueprint, caller_receipt) =
            ledger.active_started_root_runtime_facts(caller_start)?;
        if caller_receipt.generation() != generation
            || caller_receipt.process() != caller_start.process
            || caller_receipt.thread() != caller_start.thread
            || caller_receipt.address_space() != caller_start.address_space
            || caller_receipt.expected_context() != caller_start.context
            || caller_receipt.prepared_lifecycle_epoch() != caller_start.lifecycle_epoch
            || caller_receipt.launch_operation() != caller_start.launch
            || caller_receipt.final_layout_digest() != caller_start.initial_layout_seal_digest
            || caller_blueprint.role != caller_receipt.role()
        {
            return Err(KernelStatus::StalePermit);
        }
        let table = lifecycle.process_handle_table(current.process())?;
        Ok(Self {
            current_process: current.process(),
            current_execution_thread: current.thread(),
            current_address_space_satp: current.address_space_satp(),
            current_frame: current.frame(),
            current_kernel_stack_top: current.kernel_stack_top(),
            generation,
            caller_start,
            caller_identity,
            current_table_snapshot: table.snapshot_id(),
        })
    }

    fn revalidate<PUB>(
        &self,
        lifecycle: &ProductionLifeAuthority<PUB>,
        ledger: &BootGenerationLedger,
    ) -> Result<(), KernelStatus>
    where
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
    {
        let current = lifecycle.current_formal_execution()?;
        if current.process() != self.current_process
            || current.thread() != self.current_execution_thread
            || current.address_space_satp() != self.current_address_space_satp
            || current.frame() != self.current_frame
            || current.kernel_stack_top() != self.current_kernel_stack_top
            || lifecycle.start_fact(self.current_process)? != self.caller_start
            || lifecycle.sealed_caller(self.current_process)? != self.caller_identity
            || ledger.active_runtime_generation()? != self.generation
        {
            return Err(KernelStatus::StalePermit);
        }
        let (caller_blueprint, caller_receipt) =
            ledger.active_started_root_runtime_facts(self.caller_start)?;
        if caller_receipt.generation() != self.generation
            || caller_receipt.process() != self.caller_start.process
            || caller_receipt.thread() != self.caller_start.thread
            || caller_receipt.address_space() != self.caller_start.address_space
            || caller_receipt.expected_context() != self.caller_start.context
            || caller_receipt.prepared_lifecycle_epoch() != self.caller_start.lifecycle_epoch
            || caller_receipt.launch_operation() != self.caller_start.launch
            || caller_receipt.final_layout_digest() != self.caller_start.initial_layout_seal_digest
            || caller_blueprint.role != caller_receipt.role()
        {
            return Err(KernelStatus::StalePermit);
        }
        let table = lifecycle.process_handle_table(self.current_process)?;
        if table.snapshot_id() != self.current_table_snapshot {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }
}

#[cfg(target_arch = "riscv64")]
pub(crate) struct PreparedFormalBootWaitSwitch {
    address_space: Option<PreparedAddressSpaceSwitch>,
    current_thread: ThreadKey,
    request: WaitControlRequest,
    now: Deadline,
    target_start: Option<StartFact>,
    trap: FormalWaitTrapIdentity,
    waited_handle: RawHandle,
    waited_object: Option<ObjectRef>,
    wait_source: Option<WaitSourceId>,
    waited_revocation: Option<RevocationStamp>,
}

/// Read-only runtime half of the MM-Ready handoff.  It derives the waiting PM only from the
/// generation receipt and lifecycle fact, then reserves the exact MM -> PM VM transition.  The
/// publication layer owns the corresponding `WaitId`; no process/thread table scan is involved.
#[cfg(target_arch = "riscv64")]
pub(crate) struct PreparedFormalMmReadyTarget {
    pub(crate) pm_start: StartFact,
    pub(crate) address_space: PreparedAddressSpaceSwitch,
}

/// Short-lived lifecycle/VM half of one formal scheduler Yield.  Publication supplies only the
/// exact target selected by its own bounded Ready scan; this token re-derives both root facts and
/// the AddressSpace switch from the active generation before any publication mutation.
#[cfg(target_arch = "riscv64")]
pub(crate) struct PreparedFormalActiveYield {
    address_space: PreparedAddressSpaceSwitch,
    source_satp: usize,
    target_satp: usize,
}

#[cfg(target_arch = "riscv64")]
impl PreparedFormalActiveYield {
    pub(crate) const fn source_satp(&self) -> usize {
        self.source_satp
    }

    pub(crate) const fn target_satp(&self) -> usize {
        self.target_satp
    }
}

#[cfg(target_arch = "riscv64")]
impl PreparedFormalMmReadyTarget {
    pub(crate) const fn target_satp(&self) -> usize {
        match self.address_space.target_satp() {
            Some(satp) => satp,
            None => panic!("MM Ready always transfers to PM's AddressSpace"),
        }
    }
}

/// Sole formal proof that the receipt-selected PM is Waiting on the precise still-unready block
/// permit source.  It is created only by the read-only preflight below and consumed by the MM
/// first-Ready wrapper; it is not a scheduler entity or a generic dispatcher argument.
#[cfg(target_arch = "riscv64")]
pub(crate) struct PreparedFormalMmReadyWake {
    pm_start: StartFact,
    pm_wait: WaitId,
    source: WaitSourceId,
}

#[cfg(target_arch = "riscv64")]
impl PreparedFormalMmReadyWake {
    pub(crate) const fn pm_wait(&self) -> WaitId {
        self.pm_wait
    }

    pub(crate) const fn pm_start(&self) -> StartFact {
        self.pm_start
    }
}

#[cfg(target_arch = "riscv64")]
impl PreparedFormalBootWaitSwitch {
    pub(crate) const fn target_start(&self) -> Option<StartFact> {
        self.target_start
    }

    pub(crate) fn target_satp(&self) -> usize {
        match self.address_space.as_ref() {
            Some(switch) => switch.target_satp().unwrap_or(0),
            None => 0,
        }
    }
}

#[cfg(target_arch = "riscv64")]
pub(crate) enum FormalBootWaitCommit {
    Immediate(TrapResultWords),
    Waiting {
        wait: WaitId,
        address_space: Option<PreparedAddressSpaceSwitch>,
        target_start: Option<StartFact>,
    },
}

/// Read-only identity and VM half of the MM's sole resumable WaitOne.  This is a short-lived
/// move-only token; the pending wait itself remains owned by WaitCore and the formal Thread's
/// exact `WaitId` publication. Commit revalidates the saved trap tuple, HandleTable snapshot,
/// Endpoint capability/revocation and WaitSource before WaitCore may publish Registering.
#[cfg(target_arch = "riscv64")]
pub(crate) struct PreparedFormalEndpointWait {
    pub(crate) address_space: Option<PreparedAddressSpaceSwitch>,
    pub(crate) current_thread: ThreadKey,
    pub(crate) request: WaitControlRequest,
    pub(crate) now: Deadline,
    pub(crate) deadline: Deadline,
    target_start: Option<StartFact>,
    trap: FormalWaitTrapIdentity,
    waited_handle: RawHandle,
    waited_capability: Capability,
    wait_source: WaitSourceId,
    waited_revocation: RevocationStamp,
}

#[cfg(target_arch = "riscv64")]
impl PreparedFormalEndpointWait {
    pub(crate) const fn target_start(&self) -> Option<StartFact> {
        self.target_start
    }
}

#[cfg(target_arch = "riscv64")]
pub(crate) enum FormalEndpointWaitCommit {
    Immediate(TrapResultWords),
    Waiting {
        wait: WaitId,
        address_space: Option<PreparedAddressSpaceSwitch>,
        deadline: Deadline,
        target_start: Option<StartFact>,
    },
}

/// Closed-world ordinary-root Invocation wait proof. It admits the existing exact WaitOne routes
/// and the exact Entropy and SYSTEM Audit two-source pairs. Every fallible
/// provenance fact is copied out before WaitCore may publish Registering, then commit revalidates
/// the same snapshot before using the common ordinary wait path.
#[cfg(any(test, target_arch = "riscv64"))]
pub(crate) struct PreparedFormalOrdinaryInvocationWait {
    address_space: Option<PreparedAddressSpaceSwitch>,
    current_thread: ThreadKey,
    request: WaitControlRequest,
    now: Deadline,
    target_start: Option<StartFact>,
    current_process: ObjectRef,
    current_execution_thread: ObjectRef,
    current_address_space_satp: usize,
    current_frame: usize,
    current_kernel_stack_top: usize,
    generation: BootGenerationId,
    caller_start: StartFact,
    caller_root_index: u32,
    caller_identity: SealedCaller,
    current_table_snapshot: HandleTableSnapshotId,
    waited_handle: RawHandle,
    waited_capability: Capability,
    waited_invocation: ObjectRef,
    reply: InvocationReplyBinding,
    context: CallContext,
    audit: InvocationAuditBinding,
    immutable_request: InvocationRequest,
    expects_reply: bool,
    bulk_terminal_disposition: BulkTerminalDisposition,
    provider_root_index: u32,
    provider_start: StartFact,
    provider_identity: SealedCaller,
    provider_table_snapshot: HandleTableSnapshotId,
    canonical_provider_endpoint: ObjectRef,
    route: EndpointRoute,
    many: Option<PreparedFormalInvocationWaitMany>,
}

#[cfg(any(test, target_arch = "riscv64"))]
#[derive(Clone, Copy)]
struct PreparedFormalInvocationWaitMany {
    spec_buffer: RawHandle,
    spec_buffer_capability: Capability,
    spec_buffer_revocation: RevocationStamp,
    specs: [shared::kernel_abi::WaitSpec; 2],
    additional: PreparedFormalInvocationWaitSource,
}

#[cfg(any(test, target_arch = "riscv64"))]
#[derive(Clone, Copy)]
enum PreparedFormalInvocationWaitSource {
    Entropy {
        handle: RawHandle,
        capability: Capability,
        revocation: RevocationStamp,
        source: WaitSourceId,
        route: EndpointRoute,
    },
    Audit {
        capability: Capability,
        source: WaitSourceId,
    },
}

#[cfg(any(test, target_arch = "riscv64"))]
impl PreparedFormalOrdinaryInvocationWait {
    pub(crate) const fn target_start(&self) -> Option<StartFact> {
        self.target_start
    }
}

#[cfg(any(test, target_arch = "riscv64"))]
pub(crate) enum FormalOrdinaryWaitCommit {
    Immediate(TrapResultWords),
    Waiting {
        wait: WaitId,
        address_space: Option<PreparedAddressSpaceSwitch>,
        target_start: Option<StartFact>,
    },
}

/// AuditStream WaitOne binds the generation-owned stream and the current root that received
/// the initial capability. SYSTEM sink co-waits use the ordinary Invocation composite above.
#[cfg(target_arch = "riscv64")]
pub(crate) struct PreparedFormalAuditWait {
    current: FormalFirstVuExecution,
    start: StartFact,
    generation: BootGenerationId,
    capability: Capability,
    source: WaitSourceId,
    request: WaitControlRequest,
    now: Deadline,
    address_space: Option<PreparedAddressSpaceSwitch>,
    target_start: Option<StartFact>,
}

#[cfg(target_arch = "riscv64")]
impl PreparedFormalAuditWait {
    pub(crate) const fn target_start(&self) -> Option<StartFact> {
        self.target_start
    }
}

/// Narrow ordinary driver-root WaitOne proof for the root's canonical Device. The token remains
/// distinct from Invocation wait provenance: it snapshots the live Device binding and interrupt
/// source directly, then commit revalidates every fact before WaitCore may publish Registering.
#[cfg(any(test, target_arch = "riscv64"))]
pub(crate) struct PreparedFormalOrdinaryDeviceWait {
    address_space: Option<PreparedAddressSpaceSwitch>,
    current_thread: ThreadKey,
    request: WaitControlRequest,
    now: Deadline,
    target_start: Option<StartFact>,
    current_process: ObjectRef,
    current_execution_thread: ObjectRef,
    current_address_space_satp: usize,
    current_frame: usize,
    current_kernel_stack_top: usize,
    generation: BootGenerationId,
    caller_start: StartFact,
    caller_receipt: BootRootMaterializationReceipt,
    caller_root_index: u32,
    caller_identity: SealedCaller,
    current_table_snapshot: HandleTableSnapshotId,
    waited_handle: RawHandle,
    waited_capability: Capability,
    waited_device: ObjectRef,
    waited_revocation: RevocationStamp,
    binding: DeviceBinding,
    wait_source: WaitSourceId,
}

#[cfg(any(test, target_arch = "riscv64"))]
impl PreparedFormalOrdinaryDeviceWait {
    pub(crate) const fn target_start(&self) -> Option<StartFact> {
        self.target_start
    }
}

#[cfg(any(test, target_arch = "riscv64"))]
#[derive(Clone, Copy)]
struct PreparedFormalOrdinaryInvocationObservation {
    current_process: ObjectRef,
    current_execution_thread: ObjectRef,
    current_address_space_satp: usize,
    current_frame: usize,
    current_kernel_stack_top: usize,
    generation: BootGenerationId,
    caller_start: StartFact,
    caller_root_index: u32,
    current_table_snapshot: HandleTableSnapshotId,
    waited_handle: RawHandle,
    waited_capability: Capability,
    waited_invocation: ObjectRef,
    reply: InvocationReplyBinding,
    context: CallContext,
    audit: InvocationAuditBinding,
    immutable_request: InvocationRequest,
    expects_reply: bool,
    bulk_terminal_disposition: BulkTerminalDisposition,
    provider_root_index: u32,
    provider_start: StartFact,
    provider_identity: SealedCaller,
    provider_table_snapshot: HandleTableSnapshotId,
    canonical_provider_endpoint: ObjectRef,
    route: EndpointRoute,
}

#[cfg(any(test, target_arch = "riscv64"))]
impl PreparedFormalOrdinaryInvocationObservation {
    fn validate_current_table(
        &self,
        execution: &FormalFirstVuExecution,
        table: &HandleTable<MAX_HANDLES_PER_PROCESS>,
    ) -> Result<(), KernelStatus> {
        if execution.process() != self.current_process
            || execution.thread() != self.current_execution_thread
            || execution.address_space_satp() != self.current_address_space_satp
            || execution.frame() != self.current_frame
            || execution.kernel_stack_top() != self.current_kernel_stack_top
            || table.snapshot_id() != self.current_table_snapshot
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    fn validate_provider_snapshot<PUB>(
        &self,
        lifecycle: &ProductionLifeAuthority<PUB>,
        ledger: &BootGenerationLedger,
    ) -> Result<RawHandle, KernelStatus>
    where
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
    {
        let _ = formal_ordinary_invoke_client_handle(
            ledger,
            self.caller_root_index,
            self.provider_root_index,
        )
        .ok_or(KernelStatus::OperationDenied)?;
        let health = ledger.health().ok_or(KernelStatus::WrongState)?;
        if health.generation != self.generation
            || health.ready_mask & (1u16 << self.provider_root_index) == 0
            || lifecycle.start_fact(self.provider_identity.process)? != self.provider_start
            || lifecycle.sealed_caller(self.provider_identity.process)? != self.provider_identity
        {
            return Err(KernelStatus::StalePermit);
        }
        let (blueprint, receipt) = ledger.active_started_root_runtime_facts(self.provider_start)?;
        if receipt.generation() != self.generation
            || receipt.root_index() != self.provider_root_index
            || blueprint.root_index != self.provider_root_index
            || blueprint.role != receipt.role()
            || receipt.process() != self.provider_start.process
            || receipt.thread() != self.provider_start.thread
            || receipt.address_space() != self.provider_start.address_space
            || receipt.expected_context() != self.provider_start.context
            || receipt.prepared_lifecycle_epoch() != self.provider_start.lifecycle_epoch
            || receipt.launch_operation() != self.provider_start.launch
            || receipt.final_layout_digest() != self.provider_start.initial_layout_seal_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        let provider_handle = formal_provider_endpoint_contract(ledger, self.provider_root_index)
            .ok_or(KernelStatus::OperationDenied)?
            .0;
        let provider_table = lifecycle.process_handle_table(self.provider_identity.process)?;
        if provider_table.snapshot_id() != self.provider_table_snapshot
            || provider_table
                .resolve(
                    provider_handle,
                    HandleType::Endpoint,
                    canonical_mm_provider_wait_rights(),
                )?
                .object
                != self.canonical_provider_endpoint
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(provider_handle)
    }
}

#[must_use = "a prepared ordinary TakeResult must be committed or explicitly aborted"]
#[cfg(any(test, target_arch = "riscv64"))]
pub(crate) struct PreparedFormalOrdinaryInvocationTakeResult {
    observation: PreparedFormalOrdinaryInvocationObservation,
    prepared: PreparedTakeResult,
    now: Deadline,
    local_va: u64,
    encoded_len: usize,
}

#[must_use = "a prepared ordinary Invocation Cancel must be committed or explicitly aborted"]
#[cfg(any(test, target_arch = "riscv64"))]
pub(crate) struct PreparedFormalOrdinaryInvocationCancel {
    observation: PreparedFormalOrdinaryInvocationObservation,
    prepared: crate::lifecycle::PreparedCancelWithBulkTerminal<PRODUCTION_THREAD_SLOTS>,
}

#[cfg(any(test, target_arch = "riscv64"))]
impl PreparedFormalOrdinaryInvocationCancel {
    pub(crate) fn wait_preview(
        &self,
    ) -> &crate::wait::PreparedReadinessBatch<PRODUCTION_THREAD_SLOTS, 2> {
        self.prepared.cancel_attempt().wait_preview()
    }
}

#[cfg(any(test, target_arch = "riscv64"))]
impl PreparedFormalOrdinaryInvocationTakeResult {
    pub(crate) const fn local_va(&self) -> u64 {
        self.local_va
    }

    pub(crate) const fn encoded_len(&self) -> usize {
        self.encoded_len
    }

    pub(crate) fn encoded(&self) -> &[u8] {
        self.prepared.encoded()
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) fn validate_write_permit(
        &self,
        execution: &FormalFirstVuExecution,
        permit: &CurrentUserRangePermit<'_>,
    ) -> Result<(), KernelStatus> {
        if execution.process() != self.observation.current_process
            || execution.thread() != self.observation.current_execution_thread
            || execution.address_space_satp() != self.observation.current_address_space_satp
            || execution.frame() != self.observation.current_frame
            || execution.kernel_stack_top() != self.observation.current_kernel_stack_top
            || permit.process() != self.observation.current_process
            || permit.thread() != self.observation.current_execution_thread
            || permit.lifecycle_epoch() != self.observation.caller_start.lifecycle_epoch
            || permit.address_space() != self.observation.caller_start.address_space
            || permit.address_space_satp() != self.observation.current_address_space_satp
            || permit.local_va() != self.local_va
            || permit.bytes() != self.encoded_len
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }
}

#[must_use = "a prepared ordinary Invocation close must be committed or explicitly aborted"]
#[cfg(any(test, target_arch = "riscv64"))]
pub(crate) struct PreparedFormalOrdinaryInvocationClose {
    current: FormalFirstVuExecution,
    caller_start: StartFact,
    current_table_snapshot: crate::capability::HandleTableSnapshotId,
    prepared: PreparedInvocationClose,
}

#[cfg(any(test, target_arch = "riscv64"))]
impl PreparedFormalOrdinaryInvocationClose {
    fn validate_current_table(
        &self,
        execution: &FormalFirstVuExecution,
        table: &HandleTable<MAX_HANDLES_PER_PROCESS>,
    ) -> Result<(), KernelStatus> {
        if execution.process() != self.current.process()
            || execution.thread() != self.current.thread()
            || execution.address_space_satp() != self.current.address_space_satp()
            || execution.frame() != self.current.frame()
            || execution.kernel_stack_top() != self.current.kernel_stack_top()
            || table.snapshot_id() != self.current_table_snapshot
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }
}

#[must_use = "a prepared active-provider receive must be committed or explicitly aborted"]
#[cfg(any(test, target_arch = "riscv64"))]
pub(crate) struct PreparedFormalActiveProviderReceive {
    current_process: ObjectRef,
    current_execution_thread: ObjectRef,
    current_address_space: crate::lifecycle::AddressSpaceId,
    current_address_space_satp: usize,
    current_lifecycle_epoch: crate::lifecycle::LifecycleEpoch,
    current_frame: usize,
    current_kernel_stack_top: usize,
    generation: crate::lifecycle::BootGenerationId,
    provider_root_index: u32,
    current_table_snapshot: HandleTableSnapshotId,
    canonical_provider_endpoint: ObjectRef,
    route: EndpointRoute,
    endpoint_handle: RawHandle,
    reply_revocation: RevocationStamp,
    now: Deadline,
    local_va: u64,
    encoded_len: usize,
    prepared: PreparedBoundedReceive<4, 6, PRODUCTION_THREAD_SLOTS>,
    bulk_terminal:
        MaybeUninit<crate::lifecycle::PreparedTransportWithBulkTerminal<PRODUCTION_THREAD_SLOTS>>,
    has_bulk_terminal: bool,
}

#[cfg(any(test, target_arch = "riscv64"))]
impl PreparedFormalActiveProviderReceive {
    /// Return the exact inner Receive proof slot without moving its bounded aggregate.  The
    /// formal trap owns this slot through its operation-local scratch.
    pub(crate) unsafe fn prepared_slot(
        output: *mut Self,
    ) -> *mut PreparedBoundedReceive<4, 6, PRODUCTION_THREAD_SLOTS> {
        core::ptr::addr_of_mut!((*output).prepared)
    }

    pub(crate) const fn local_va(&self) -> u64 {
        self.local_va
    }

    pub(crate) const fn encoded_len(&self) -> usize {
        self.encoded_len
    }

    pub(crate) fn encoded_envelope(&self) -> Option<&[u8]> {
        self.prepared.encoded_envelope()
    }

    pub(crate) fn outcome(&self) -> PreparedBoundedReceiveOutcome {
        self.prepared.outcome()
    }

    pub(crate) const fn wait_preview(
        &self,
    ) -> &crate::wait::PreparedReadinessBatch<PRODUCTION_THREAD_SLOTS, 6> {
        self.prepared.wait_preview()
    }

    pub(crate) fn bulk_terminal_wait_preview(
        &self,
    ) -> Option<&crate::wait::PreparedReadinessBatch<PRODUCTION_THREAD_SLOTS, 2>> {
        self.has_bulk_terminal.then(|| {
            unsafe { self.bulk_terminal.assume_init_ref() }
                .transport_attempt()
                .wait_preview()
        })
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) fn validate_write_permit(
        &self,
        execution: &FormalFirstVuExecution,
        permit: &CurrentUserRangePermit<'_>,
    ) -> Result<(), KernelStatus> {
        if execution.process() != self.current_process
            || execution.thread() != self.current_execution_thread
            || permit.address_space() != self.current_address_space
            || execution.address_space_satp() != self.current_address_space_satp
            || execution.frame() != self.current_frame
            || execution.kernel_stack_top() != self.current_kernel_stack_top
            || permit.process() != self.current_process
            || permit.thread() != self.current_execution_thread
            || permit.lifecycle_epoch() != self.current_lifecycle_epoch
            || permit.address_space_satp() != self.current_address_space_satp
            || permit.local_va() != self.local_va
            || permit.bytes() != self.encoded_len
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }
}

#[must_use = "a prepared active-provider reply must be committed or explicitly aborted"]
#[cfg(any(test, target_arch = "riscv64"))]
pub(crate) struct PreparedFormalActiveProviderReply {
    current_process: ObjectRef,
    current_execution_thread: ObjectRef,
    current_address_space_satp: usize,
    current_frame: usize,
    current_kernel_stack_top: usize,
    generation: crate::lifecycle::BootGenerationId,
    provider_root_index: u32,
    current_table_snapshot: HandleTableSnapshotId,
    caller_table_snapshot: HandleTableSnapshotId,
    caller_process: ObjectRef,
    reply_handle: RawHandle,
    operation: shared::kernel_abi::OperationId,
    delegated_result: Option<FormalMmDelegatedResultProof>,
    prepared: crate::lifecycle::PreparedReplyWithBulkTerminal<PRODUCTION_THREAD_SLOTS>,
}

#[cfg(any(test, target_arch = "riscv64"))]
impl PreparedFormalActiveProviderReply {
    pub(crate) const fn terminal_won(&self) -> bool {
        self.prepared.reply_attempt().terminal_won()
    }

    pub(crate) fn terminal_wait_preview(
        &self,
    ) -> Option<&crate::wait::PreparedReadinessBatch<PRODUCTION_THREAD_SLOTS, 2>> {
        self.prepared.reply_attempt().terminal_wait_preview()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(any(test, target_arch = "riscv64"))]
struct FormalActiveMmReplyRequest {
    provider_status: shared::memory_service::MmSystemMemoryProviderStatus,
    inline: [u64; 2],
    descriptor: RawHandle,
    attachment_count: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(any(test, target_arch = "riscv64"))]
struct FormalMmBulkResultProof {
    source_handle: RawHandle,
    source_object: ObjectRef,
    source_capability: Capability,
    binding: crate::buffer::BulkBufferBinding,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(any(test, target_arch = "riscv64"))]
struct FormalMmPinnedDmaResultProof {
    source_handle: RawHandle,
    source_object: ObjectRef,
    source_capability: Capability,
    receipt: crate::device::PinnedDmaBufferReceipt,
    caller_mapping: MappingRecord,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(any(test, target_arch = "riscv64"))]
enum FormalMmDelegatedResultProof {
    Bulk(FormalMmBulkResultProof),
    PinnedDma(FormalMmPinnedDmaResultProof),
}

#[cfg(any(test, target_arch = "riscv64"))]
impl FormalMmDelegatedResultProof {
    const fn source_handle(self) -> RawHandle {
        match self {
            Self::Bulk(proof) => proof.source_handle,
            Self::PinnedDma(proof) => proof.source_handle,
        }
    }

    const fn source_object(self) -> ObjectRef {
        match self {
            Self::Bulk(proof) => proof.source_object,
            Self::PinnedDma(proof) => proof.source_object,
        }
    }
}

#[cfg(any(test, target_arch = "riscv64"))]
struct FormalMmReplyExactResultObjects<'a, O> {
    inner: &'a mut O,
    exact_source: ObjectRef,
}

#[cfg(any(test, target_arch = "riscv64"))]
impl<O: ObjectAccess> ObjectAccess for FormalMmReplyExactResultObjects<'_, O> {
    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        self.inner.current_revocation(object)
    }

    fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
        self.inner.buffer_len(object)
    }

    fn read_buffer_exact(&self, object: ObjectRef, output: &mut [u8]) -> Result<(), KernelStatus> {
        self.inner.read_buffer_exact(object, output)
    }

    fn preflight_generic_ipc_transfer(&self, object: ObjectRef) -> Result<(), KernelStatus> {
        if object.kind != HandleType::Buffer {
            return self.inner.preflight_generic_ipc_transfer(object);
        }
        if object == self.exact_source {
            Ok(())
        } else {
            Err(KernelStatus::UnsupportedOperation)
        }
    }

    fn ipc_bulk_buffer_for_invocation(
        &self,
        invocation: ObjectRef,
    ) -> Result<Option<ObjectRef>, KernelStatus> {
        self.inner.ipc_bulk_buffer_for_invocation(invocation)
    }

    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        self.inner.retain(object)
    }

    fn release(&mut self, object: ObjectRef) {
        self.inner.release(object);
    }
}

#[cfg(any(test, target_arch = "riscv64"))]
fn canonical_mm_provider_wait_rights() -> Rights {
    Rights::from_bits(
        crate::endpoint::ENDPOINT_RECEIVE.bits() | crate::endpoint::ENDPOINT_WAIT_RECEIVE.bits(),
    )
}

/// Kernel-owned caller/provider identity snapshot for the only formal ordinary-root Start path.
/// It is populated exclusively from two Live lifecycle records before either HandleTable becomes
/// mutable and cannot be constructed from request payload.
#[derive(Clone, Copy)]
#[cfg(any(test, target_arch = "riscv64"))]
pub(crate) struct FormalOrdinaryInvokeIdentities {
    caller: SealedCaller,
    provider: SealedCaller,
}

#[cfg(any(test, target_arch = "riscv64"))]
impl CallerIdentityAccess for FormalOrdinaryInvokeIdentities {
    fn sealed_caller(&self, process: ObjectRef) -> Result<SealedCaller, KernelStatus> {
        if process == self.caller.process {
            Ok(self.caller)
        } else if process == self.provider.process {
            Ok(self.provider)
        } else {
            Err(KernelStatus::StalePermit)
        }
    }
}

/// Invisible Start transaction whose caller/provider lifecycle facts were fixed before the
/// distinct mutable HandleTables were projected. The formal dispatcher must either abort it after
/// future-wake preflight failure or consume it through the matching commit method.
#[must_use = "a prepared formal InvokeStart must be committed or explicitly aborted"]
#[cfg(any(test, target_arch = "riscv64"))]
pub(crate) struct PreparedFormalOrdinaryInvokeStart {
    prepared: PreparedInvokeStart<PRODUCTION_THREAD_SLOTS>,
    bulk: core::mem::MaybeUninit<crate::lifecycle::PreparedBulkInvocationPublication>,
    has_bulk: bool,
    caller_start: StartFact,
    provider_start: StartFact,
    identities: FormalOrdinaryInvokeIdentities,
}

#[cfg(any(test, target_arch = "riscv64"))]
impl PreparedFormalOrdinaryInvokeStart {
    pub(crate) const fn wait_preview(
        &self,
    ) -> &crate::wait::PreparedReadinessBatch<PRODUCTION_THREAD_SLOTS, 1> {
        self.prepared.wait_preview()
    }
}

#[cfg(any(test, target_arch = "riscv64"))]
fn formal_active_driver_root_handles(
    ledger: &BootGenerationLedger,
    root_index: u32,
) -> Option<(RawHandle, RawHandle)> {
    Some(match ledger.runtime_root_role(root_index).ok()?.raw() {
        role if role
            == shared::system_boot::C3_ROOT_ROLE_IDS
                [shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX as usize] =>
        {
            (
                shared::system_boot::block_driver_process_self_handle(),
                shared::system_boot::block_driver_device_handle(),
            )
        }
        role if role
            == shared::system_boot::C3_ROOT_ROLE_IDS
                [shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX as usize] =>
        {
            (
                shared::system_boot::rng_driver_process_self_handle(),
                shared::system_boot::rng_driver_device_handle(),
            )
        }
        _ => return None,
    })
}

#[cfg(all(feature = "c4-memory-import", any(test, target_arch = "riscv64")))]
#[path = "production_runtime_c4.rs"]
mod c4_services;

#[cfg(all(test, feature = "c4-memory-import"))]
#[path = "production_runtime_c4_tests.rs"]
mod c4_service_tests;

/// Map one trusted ordinary caller/provider pair to the caller's canonical local client selector.
/// Provider selection must happen through this handle before operation-specific validation so
/// colliding operation numbers cannot select a service.
#[cfg(any(test, target_arch = "riscv64"))]
pub(crate) fn formal_ordinary_invoke_client_handle(
    ledger: &BootGenerationLedger,
    caller_root_index: u32,
    provider_root_index: u32,
) -> Option<RawHandle> {
    let caller_role = ledger.runtime_root_role(caller_root_index).ok()?;
    let provider_role = ledger.runtime_root_role(provider_root_index).ok()?;
    if provider_role.raw()
        == shared::system_boot::C3_ROOT_ROLE_IDS[shared::system_boot::C3_MM_ROOT_INDEX as usize]
    {
        return formal_ordinary_root_memory_endpoint_handle(ledger, caller_root_index);
    }
    #[cfg(feature = "c4-memory-import")]
    if caller_role.raw()
        == shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS
            [shared::system_boot::C3_AUDIT_ROOT_INDEX as usize]
        && !ledger
            .runtime_local_source_identity()
            .ok()?
            .is_some_and(|source| source.is_system())
    {
        return None;
    }
    #[cfg(feature = "c4-memory-import")]
    if let Some(handle) = c4_services::client(caller_role, provider_role) {
        return Some(handle);
    }
    match (caller_role.raw(), provider_role.raw()) {
        (caller, provider)
            if caller
                == shared::system_boot::C3_ROOT_ROLE_IDS
                    [shared::system_boot::C3_RAW_STORE_ROOT_INDEX as usize]
                && provider
                    == shared::system_boot::C3_ROOT_ROLE_IDS
                        [shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX as usize] =>
        {
            Some(shared::system_boot::raw_store_block_endpoint_handle())
        }
        (caller, provider)
            if caller
                == shared::system_boot::C3_ROOT_ROLE_IDS
                    [shared::system_boot::C3_ENTROPY_ROOT_INDEX as usize]
                && provider
                    == shared::system_boot::C3_ROOT_ROLE_IDS
                        [shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX as usize] =>
        {
            Some(shared::system_boot::entropy_source_client_handle())
        }
        _ => None,
    }
}

#[cfg(any(test, target_arch = "riscv64"))]
fn formal_ordinary_invoke_provider_root(
    ledger: &BootGenerationLedger,
    caller_root_index: u32,
    target: RawHandle,
) -> Option<u32> {
    (0..shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS.len() as u32).find(|&provider| {
        formal_ordinary_invoke_client_handle(ledger, caller_root_index, provider) == Some(target)
    })
}

/// Authority-free shape/root admission for one ordinary SYSTEM-root IPC Start. Root identity comes
/// from the active BootGeneration receipt; the exact local target selects MM, block, or entropy
/// source before the chosen service's operation and shape are checked.
#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_ordinary_invoke_start_request(
    ledger: &BootGenerationLedger,
    caller_root_index: u32,
    request: CapInvokeRequest,
) -> Result<(RawHandle, u32), KernelStatus> {
    let provider_root_index =
        formal_ordinary_invoke_provider_root(ledger, caller_root_index, request.target)
            .ok_or(KernelStatus::OperationDenied)?;
    let expected_target =
        formal_ordinary_invoke_client_handle(ledger, caller_root_index, provider_root_index)
            .ok_or(KernelStatus::OperationDenied)?;
    if request.control.mode() != InvokeMode::Start {
        return Err(KernelStatus::UnsupportedOperation);
    }
    #[cfg(feature = "c4-memory-import")]
    if c4_services::is_provider(ledger.runtime_root_role(provider_root_index)?) {
        c4_services::validate_start(
            ledger.runtime_root_role(caller_root_index)?,
            ledger.runtime_root_role(provider_root_index)?,
            request,
        )?;
        return Ok((expected_target, provider_root_index));
    }
    match provider_root_index {
        shared::system_boot::C3_MM_ROOT_INDEX => {
            if !formal_ordinary_root_allows_memory_operation(
                ledger,
                caller_root_index,
                request.control.operation(),
            ) {
                return Err(KernelStatus::UnsupportedOperation);
            }
        }
        shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX => {
            if !matches!(
                request.control.operation(),
                shared::block_service::BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE
                    | shared::block_service::BLOCK_SERVICE_OPERATION_READ
                    | shared::block_service::BLOCK_SERVICE_OPERATION_WRITE
                    | shared::block_service::BLOCK_SERVICE_OPERATION_FLUSH
            ) {
                return Err(KernelStatus::UnsupportedOperation);
            }
        }
        shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX => {
            if request.control.operation()
                != shared::entropy_source::ENTROPY_SOURCE_OPERATION_FILL_BATCH
            {
                return Err(KernelStatus::UnsupportedOperation);
            }
        }
        _ => return Err(KernelStatus::OperationDenied),
    }
    let valid_inline = match provider_root_index {
        shared::system_boot::C3_MM_ROOT_INDEX => {
            request.control.inline_count() == 2
                && formal_ordinary_mm_inline_words_are_canonical(
                    ledger,
                    caller_root_index,
                    request.control.operation(),
                    request.inline_words,
                )
        }
        shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX => {
            if formal_block_operation_carries_bulk(request.control.operation()) {
                request.control.inline_count() == 2
                    && request.inline_words[1] != 0
                    && request.inline_words[1] <= u64::from(u32::MAX)
            } else {
                request.control.inline_count() == 0 && request.inline_words == [0, 0]
            }
        }
        shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX => {
            request.control.inline_count() == 0 && request.inline_words == [0, 0]
        }
        _ => false,
    };
    let bulk = (provider_root_index == shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX
        && formal_block_operation_carries_bulk(request.control.operation()))
        || (provider_root_index == shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX
            && request.control.operation()
                == shared::entropy_source::ENTROPY_SOURCE_OPERATION_FILL_BATCH);
    let memory_range = provider_root_index == shared::system_boot::C3_MM_ROOT_INDEX
        && formal_mm_operation_has_range(request.control.operation());
    let valid_descriptor = if memory_range {
        request.control.attachment_count() == 0
            && request
                .descriptor
                .decode()
                .is_some_and(|parts| parts.kind == HandleType::Buffer)
    } else if bulk {
        request.control.attachment_count() == 1
            && request
                .descriptor
                .decode()
                .is_some_and(|parts| parts.kind == HandleType::Buffer)
    } else {
        request.control.attachment_count() == 0 && request.descriptor == RawHandle::INVALID
    };
    if !valid_inline
        || !valid_descriptor
        || request.deadline.clock_epoch == 0
        || !request.deadline.is_well_formed()
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok((expected_target, provider_root_index))
}

#[cfg(any(test, target_arch = "riscv64"))]
fn formal_block_operation_carries_bulk(operation: shared::kernel_abi::OperationId) -> bool {
    matches!(
        operation,
        shared::block_service::BLOCK_SERVICE_OPERATION_READ
            | shared::block_service::BLOCK_SERVICE_OPERATION_WRITE
    )
}

#[cfg(any(test, target_arch = "riscv64"))]
fn formal_service_bulk_rights(
    ledger: &BootGenerationLedger,
    provider: u32,
    operation: shared::kernel_abi::OperationId,
) -> Option<Rights> {
    let role = ledger.runtime_root_role(provider).ok()?;
    if (role.raw()
        == shared::system_boot::C3_ROOT_ROLE_IDS
            [shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX as usize]
        && formal_block_operation_carries_bulk(operation))
        || (role.raw()
            == shared::system_boot::C3_ROOT_ROLE_IDS
                [shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX as usize]
            && operation == shared::entropy_source::ENTROPY_SOURCE_OPERATION_FILL_BATCH)
    {
        return Some(BUFFER_READ_WRITE);
    }
    #[cfg(feature = "c4-memory-import")]
    if let Some((_, _, rights)) = c4_services::shape(role, operation) {
        return rights;
    }
    None
}

#[cfg(any(test, target_arch = "riscv64"))]
fn formal_ordinary_root_mm_client_contract(
    ledger: &BootGenerationLedger,
    root_index: u32,
) -> Option<shared::system_boot::M1MmClientContract> {
    let role = ledger.runtime_root_role(root_index).ok()?;
    if let Some(local) = ledger.runtime_local_source_identity().ok()? {
        let row = *shared::system_boot::m1_mm_client_contract(local.is_system())
            .get(root_index as usize)?;
        return (row.root_role_id == role.raw()).then_some(row);
    }
    // An authenticated single-kernel source retains its original closed C3/C4 roster.
    #[cfg(feature = "c4-memory-import")]
    let operations = &shared::system_boot::C4_MM_CLIENT_OPERATIONS[..];
    #[cfg(not(feature = "c4-memory-import"))]
    let operations = &shared::system_boot::C3_MM_CLIENT_OPERATIONS[..];
    let operations = *operations.get(root_index as usize)?;
    let endpoint = match root_index {
        shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX => {
            Some(shared::system_boot::block_driver_memory_endpoint_handle())
        }
        shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX => {
            Some(shared::system_boot::rng_driver_memory_endpoint_handle())
        }
        shared::system_boot::C3_RAW_STORE_ROOT_INDEX => {
            Some(shared::system_boot::raw_store_memory_endpoint_handle())
        }
        shared::system_boot::C3_ENTROPY_ROOT_INDEX => {
            Some(shared::system_boot::entropy_memory_client_handle())
        }
        #[cfg(feature = "c4-memory-import")]
        index if index as usize == shared::system_boot::IDENTITY_ROOT_INDEX => Some(
            shared::system_boot::identity_initial_handles()
                [shared::system_boot::IDENTITY_MEMORY_CLIENT_SLOT as usize],
        ),
        #[cfg(feature = "c4-memory-import")]
        index if index as usize == shared::system_boot::CREDENTIAL_ROOT_INDEX => Some(
            shared::system_boot::credential_initial_handles()
                [shared::system_boot::CREDENTIAL_MEMORY_CLIENT_SLOT as usize],
        ),
        #[cfg(feature = "c4-memory-import")]
        index if index as usize == shared::system_boot::ASSEMBLER_ROOT_INDEX => Some(
            shared::system_boot::assembler_initial_handles()
                [shared::system_boot::ASSEMBLER_MEMORY_CLIENT_SLOT as usize],
        ),
        #[cfg(feature = "c4-memory-import")]
        index if index as usize == shared::system_boot::PACKAGE_ROOT_INDEX => Some(
            shared::system_boot::package_initial_handles()
                [shared::system_boot::PACKAGE_MEMORY_CLIENT_SLOT as usize],
        ),
        _ => None,
    };
    Some(shared::system_boot::M1MmClientContract {
        root_role_id: role.raw(),
        operations,
        endpoint,
    })
}

#[cfg(any(test, target_arch = "riscv64"))]
fn formal_ordinary_root_memory_endpoint_handle(
    ledger: &BootGenerationLedger,
    root_index: u32,
) -> Option<RawHandle> {
    formal_ordinary_root_mm_client_contract(ledger, root_index)?.endpoint
}

#[cfg(any(test, target_arch = "riscv64"))]
fn formal_ordinary_root_allows_memory_operation(
    ledger: &BootGenerationLedger,
    root_index: u32,
    operation: shared::kernel_abi::OperationId,
) -> bool {
    formal_ordinary_root_mm_client_contract(ledger, root_index)
        .is_some_and(|row| row.endpoint.is_some() && row.operations.contains(&operation))
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_driver_device_request(
    ledger: &BootGenerationLedger,
    root_index: u32,
    request: CapInvokeRequest,
) -> Result<RawHandle, KernelStatus> {
    let (_, expected_device) = formal_active_driver_root_handles(ledger, root_index)
        .ok_or(KernelStatus::OperationDenied)?;
    if request
        .target
        .decode()
        .is_none_or(|parts| parts.kind != HandleType::Device)
        || request.target != expected_device
    {
        return Err(KernelStatus::OperationDenied);
    }
    match request.control.operation() {
        DEVICE_OPERATION_MAP_MMIO | DEVICE_OPERATION_BIND_DMA => {}
        DEVICE_OPERATION_DESCRIBE_BLOCK_NAMESPACE => {
            if ledger.runtime_root_role(root_index)?.raw()
                != shared::system_boot::C3_ROOT_ROLE_IDS
                    [shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX as usize]
            {
                return Err(KernelStatus::OperationDenied);
            }
        }
        DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT => {
            if request.control.mode() != InvokeMode::Blocking
                || request.control.inline_count() != 1
                || request.control.attachment_count() != 0
                || request.deadline != AbsoluteDeadline::new(0, 0)
                || request.inline_words[0] == 0
                || request.inline_words[1] != 0
                || request.descriptor != RawHandle::INVALID
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
        }
        DEVICE_OPERATION_UNMAP_MMIO => return Err(KernelStatus::UnsupportedOperation),
        _ => return Err(KernelStatus::UnsupportedOperation),
    }
    Ok(expected_device)
}

#[cfg(any(test, target_arch = "riscv64"))]
fn formal_ordinary_mm_inline_words_are_canonical(
    ledger: &BootGenerationLedger,
    root_index: u32,
    operation: shared::kernel_abi::OperationId,
    inline_words: [u64; 2],
) -> bool {
    MmSystemMemoryRequestId::new(inline_words[0]).is_some()
        && match operation {
            MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT => {
                MmDeviceLayoutSpec::from_word(inline_words[1]).is_some()
            }
            MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW => {
                shared::kernel_abi::BulkBufferProfileKey::new(inline_words[1]).is_some()
            }
            MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW => {
                shared::kernel_abi::DmaWindowProfileKey::new(inline_words[1])
                    == formal_ordinary_driver_dma_profile_key(ledger, root_index)
            }
            #[cfg(feature = "c4-memory-import")]
            shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS => {
                shared::memory_service::MmAnonymousReservationSpec::from_word(inline_words[1])
                    .is_some()
            }
            #[cfg(feature = "c4-memory-import")]
            shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS
            | shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS
            | shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS => {
                VirtualLayoutReservationId::from_raw(inline_words[1]).is_some()
            }
            _ => false,
        }
}

#[cfg(any(test, target_arch = "riscv64"))]
fn formal_mm_operation_has_range(operation: shared::kernel_abi::OperationId) -> bool {
    cfg!(feature = "c4-memory-import")
        && matches!(
            operation,
            shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS
                | shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS
        )
}

#[cfg(any(test, target_arch = "riscv64"))]
fn formal_mm_descriptor_words_are_canonical(
    operation: shared::kernel_abi::OperationId,
    word_count: u8,
    words: &[u64; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize],
) -> bool {
    if formal_mm_operation_has_range(operation) {
        #[cfg(feature = "c4-memory-import")]
        return word_count == 2
            && words[2..].iter().all(|&word| word == 0)
            && shared::memory_service::MmAnonymousPageRange::from_words([words[0], words[1]])
                .is_some();
    }
    word_count == 0 && words.iter().all(|&word| word == 0)
}

#[cfg(any(test, target_arch = "riscv64"))]
fn formal_ordinary_driver_dma_profile_key(
    ledger: &BootGenerationLedger,
    root_index: u32,
) -> Option<shared::kernel_abi::DmaWindowProfileKey> {
    let role = ledger.runtime_root_role(root_index).ok()?;
    match role.raw() {
        role if role
            == shared::system_boot::C3_ROOT_ROLE_IDS
                [shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX as usize] =>
        {
            Some(shared::system_boot::BLOCK_DRIVER_DMA_PROFILE_KEY)
        }
        role if role
            == shared::system_boot::C3_ROOT_ROLE_IDS
                [shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX as usize] =>
        {
            Some(shared::system_boot::RNG_DRIVER_DMA_PROFILE_KEY)
        }
        _ => None,
    }
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_ordinary_invocation_request(
    ledger: &BootGenerationLedger,
    caller_root_index: u32,
    provider_root_index: u32,
    request: InvocationRequest,
    expects_reply: bool,
    bulk_terminal_disposition: BulkTerminalDisposition,
) -> Result<(), KernelStatus> {
    let _ = formal_ordinary_invoke_client_handle(ledger, caller_root_index, provider_root_index)
        .ok_or(KernelStatus::OperationDenied)?;
    let (_, _, expected_revision, _) =
        formal_provider_endpoint_contract(ledger, provider_root_index)
            .ok_or(KernelStatus::OperationDenied)?;
    if !expects_reply
        || !request.is_well_formed()
        || request.expected_interface_revision != expected_revision
    {
        return Err(KernelStatus::StalePermit);
    }
    #[cfg(feature = "c4-memory-import")]
    if c4_services::is_provider(ledger.runtime_root_role(provider_root_index)?) {
        return if c4_services::validate_request(
            ledger.runtime_root_role(caller_root_index)?,
            ledger.runtime_root_role(provider_root_index)?,
            request,
            bulk_terminal_disposition,
        ) {
            Ok(())
        } else {
            Err(KernelStatus::StalePermit)
        };
    }
    let valid_request = match provider_root_index {
        shared::system_boot::C3_MM_ROOT_INDEX => {
            bulk_terminal_disposition == BulkTerminalDisposition::NoBulk
                && formal_mm_descriptor_words_are_canonical(
                    request.operation,
                    request.descriptor_word_count,
                    &request.descriptor_words,
                )
                && request.attachment_count == 0
                && formal_ordinary_root_allows_memory_operation(
                    ledger,
                    caller_root_index,
                    request.operation,
                )
                && request.inline_count == 2
                && formal_ordinary_mm_inline_words_are_canonical(
                    ledger,
                    caller_root_index,
                    request.operation,
                    request.inline,
                )
        }
        shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX => {
            if formal_block_operation_carries_bulk(request.operation) {
                bulk_terminal_disposition == BulkTerminalDisposition::ReturnOnAnyTerminal
                    && request.inline_count == 2
                    && request.inline[1] != 0
                    && request.inline[1] <= u64::from(u32::MAX)
                    && request.descriptor_word_count == 1
                    && request.attachment_count == 1
            } else {
                matches!(
                    request.operation,
                    shared::block_service::BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE
                        | shared::block_service::BLOCK_SERVICE_OPERATION_FLUSH
                ) && bulk_terminal_disposition == BulkTerminalDisposition::NoBulk
                    && request.inline_count == 0
                    && request.inline == [0, 0]
                    && request.descriptor_word_count == 0
                    && request.attachment_count == 0
            }
        }
        shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX => {
            request.operation == shared::entropy_source::ENTROPY_SOURCE_OPERATION_FILL_BATCH
                && bulk_terminal_disposition == BulkTerminalDisposition::ReturnOnAnyTerminal
                && request.inline_count == 0
                && request.inline == [0, 0]
                && request.descriptor_word_count == 1
                && request.descriptor_words[0]
                    .checked_add(shared::entropy_source::ENTROPY_SOURCE_BATCH_BYTES)
                    .is_some()
                && request.attachment_count == 1
        }
        _ => false,
    };
    if !valid_request {
        return Err(KernelStatus::StalePermit);
    }
    Ok(())
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_ordinary_mm_received_request(
    ledger: &BootGenerationLedger,
    root_index: u32,
    envelope: ReceivedInvocationEnvelope,
) -> Result<(), KernelStatus> {
    let _ = formal_ordinary_root_memory_endpoint_handle(ledger, root_index)
        .ok_or(KernelStatus::OperationDenied)?;
    if !formal_ordinary_root_allows_memory_operation(ledger, root_index, envelope.operation) {
        return Err(KernelStatus::OperationDenied);
    }
    if !formal_ordinary_mm_inline_words_are_canonical(
        ledger,
        root_index,
        envelope.operation,
        envelope.inline_words,
    ) || !formal_mm_descriptor_words_are_canonical(
        envelope.operation,
        envelope.descriptor_word_count,
        &envelope.descriptor_words,
    ) {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(())
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_ordinary_invocation_wait_request(
    ledger: &BootGenerationLedger,
    root_index: u32,
    request: WaitControlRequest,
) -> Result<RawHandle, KernelStatus> {
    let _ = formal_ordinary_root_memory_endpoint_handle(ledger, root_index)
        .ok_or(KernelStatus::OperationDenied)?;
    let (target, interests, _expected) = match request.arguments {
        WaitArguments::One {
            target,
            interests,
            expected,
        } if request.control.operation() == WaitOperation::WaitOne
            && request.control.spec_count() == 0 =>
        {
            (target, interests, expected)
        }
        _ => return Err(KernelStatus::InvalidDescriptor),
    };
    if interests != INVOCATION_TERMINAL {
        return Err(KernelStatus::OperationDenied);
    }
    if !request.deadline.is_well_formed() {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(target)
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_entropy_wait_many_specs(
    ledger: &BootGenerationLedger,
    root_index: u32,
    specs: [shared::kernel_abi::WaitSpec; 2],
) -> Result<RawHandle, KernelStatus> {
    if ledger.runtime_root_role(root_index)?.raw()
        != shared::system_boot::C3_ROOT_ROLE_IDS
            [shared::system_boot::C3_ENTROPY_ROOT_INDEX as usize]
    {
        return Err(KernelStatus::OperationDenied);
    }
    if !specs[0].is_well_formed()
        || specs[0].interests != INVOCATION_TERMINAL
        || specs[0]
            .target
            .decode()
            .is_none_or(|parts| parts.kind != HandleType::Invocation)
        || !specs[1].is_well_formed()
        || specs[1].target != shared::system_boot::entropy_random_provider_handle()
        || specs[1].interests != ENDPOINT_REQUEST_AVAILABLE
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(specs[0].target)
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_audit_wait_many_specs(
    ledger: &BootGenerationLedger,
    root_index: u32,
    specs: [shared::kernel_abi::WaitSpec; 2],
) -> Result<RawHandle, KernelStatus> {
    if root_index != shared::system_boot::C3_AUDIT_ROOT_INDEX
        || ledger.runtime_root_role(root_index)?.raw()
            != shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS[root_index as usize]
        || !ledger
            .runtime_local_source_identity()?
            .is_some_and(|source| source.is_system())
    {
        return Err(KernelStatus::OperationDenied);
    }
    if !specs[0].is_well_formed()
        || specs[0].interests != INVOCATION_TERMINAL
        || specs[0]
            .target
            .decode()
            .is_none_or(|parts| parts.kind != HandleType::Invocation)
        || !specs[1].is_well_formed()
        || specs[1].target != shared::system_boot::audit_stream_handle()
        || specs[1].interests != shared::kernel_abi::AUDIT_STREAM_READABLE
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(specs[0].target)
}

#[cfg(any(test, target_arch = "riscv64"))]
fn resolve_formal_wait_many_spec_buffer<O: ObjectAccess, const HANDLES: usize>(
    table: &HandleTable<HANDLES>,
    objects: &O,
    handle: RawHandle,
    deadline: Deadline,
) -> Result<
    (
        Capability,
        RevocationStamp,
        [shared::kernel_abi::WaitSpec; 2],
    ),
    KernelStatus,
> {
    let capability = *table.resolve(handle, HandleType::Buffer, BUFFER_READ)?;
    let revocation = objects.current_revocation(capability.object)?;
    capability
        .grant
        .permits(BUFFER_READ, deadline, 0, revocation)
        .map_err(map_grant_use_error)?;
    let mut bytes = [0u8; shared::kernel_abi::WaitSpec::BYTE_LEN * 2];
    if objects.buffer_len(capability.object)? < bytes.len() {
        return Err(KernelStatus::InvalidDescriptor);
    }
    objects.read_buffer_exact(capability.object, &mut bytes)?;
    let specs = [
        shared::kernel_abi::WaitSpec::from_le_bytes(
            bytes[..shared::kernel_abi::WaitSpec::BYTE_LEN]
                .try_into()
                .unwrap(),
        ),
        shared::kernel_abi::WaitSpec::from_le_bytes(
            bytes[shared::kernel_abi::WaitSpec::BYTE_LEN..]
                .try_into()
                .unwrap(),
        ),
    ];
    Ok((capability, revocation, specs))
}

/// Resolve only the live sole Stream capability against its retained activation. Ordinary
/// dynamic handles may change the current table; they cannot replace this immutable binding.
#[cfg(any(test, target_arch = "riscv64"))]
fn resolve_formal_audit_stream_authority<
    const HANDLES: usize,
    const INVOCATIONS: usize,
    const THREADS: usize,
    const SOURCES: usize,
    const REGISTRATIONS: usize,
>(
    table: &HandleTable<HANDLES>,
    authority: &InvocationAuthority<'_, INVOCATIONS, THREADS, SOURCES, REGISTRATIONS>,
    start: StartFact,
    generation: BootGenerationId,
    root_index: u32,
    role: crate::lifecycle::RootRoleId,
    initial_table: HandleTableSnapshotId,
    handle: RawHandle,
    required: Rights,
    deadline: Deadline,
) -> Result<(Capability, WaitSourceId), KernelStatus> {
    if root_index != shared::system_boot::C3_AUDIT_ROOT_INDEX
        || handle != shared::system_boot::audit_stream_handle()
    {
        return Err(KernelStatus::OperationDenied);
    }
    let capability = *table.resolve(handle, HandleType::AuditStream, required)?;
    if table.unique_occupied_handle_for_object(capability.object)? != Some((handle, capability)) {
        return Err(KernelStatus::StalePermit);
    }
    let source = authority.authorize_audit_stream(
        capability.object,
        &start,
        generation,
        root_index,
        role,
        initial_table,
    )?;
    capability
        .grant
        .permits(
            required,
            deadline,
            1,
            authority.current_revocation(capability.object)?,
        )
        .map_err(map_grant_use_error)?;
    Ok((capability, source))
}

#[cfg(any(test, target_arch = "riscv64"))]
fn formal_ordinary_device_class(
    ledger: &BootGenerationLedger,
    root_index: u32,
) -> Option<DeviceClass> {
    match ledger.runtime_root_role(root_index).ok()?.raw() {
        role if role
            == shared::system_boot::C3_ROOT_ROLE_IDS
                [shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX as usize] =>
        {
            Some(DeviceClass::Block)
        }
        role if role
            == shared::system_boot::C3_ROOT_ROLE_IDS
                [shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX as usize] =>
        {
            Some(DeviceClass::Entropy)
        }
        _ => None,
    }
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_ordinary_device_wait_request(
    ledger: &BootGenerationLedger,
    root_index: u32,
    request: WaitControlRequest,
) -> Result<(RawHandle, u32), KernelStatus> {
    let (_, expected_device) = formal_active_driver_root_handles(ledger, root_index)
        .ok_or(KernelStatus::OperationDenied)?;
    let (target, interests) = match request.arguments {
        WaitArguments::One {
            target, interests, ..
        } if request.control.operation() == WaitOperation::WaitOne
            && request.control.spec_count() == 0 =>
        {
            (target, interests)
        }
        _ => return Err(KernelStatus::InvalidDescriptor),
    };
    if target != expected_device {
        return Err(KernelStatus::OperationDenied);
    }
    if interests == 0 || interests & !DEVICE_READY_MASK != 0 {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if !request.deadline.is_well_formed() {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok((target, interests))
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_ordinary_device_binding(
    ledger: &BootGenerationLedger,
    root_index: u32,
    caller_start: StartFact,
    binding: DeviceBinding,
) -> Result<(), KernelStatus> {
    if formal_ordinary_device_class(ledger, root_index) != Some(binding.class)
        || binding.driver != caller_start.process
        || binding.driver_lifecycle_epoch != caller_start.lifecycle_epoch
        || binding.workspace != caller_start.context.workspace.workspace
        || binding.address_space != caller_start.address_space
    {
        return Err(KernelStatus::StalePermit);
    }
    Ok(())
}

#[cfg(any(test, target_arch = "riscv64"))]
pub(crate) fn validate_formal_object_wait_deadline(
    now: Deadline,
    request: WaitControlRequest,
) -> Result<Deadline, KernelStatus> {
    if !request.deadline.is_well_formed() {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let deadline = Deadline::new(request.deadline.ticks, request.deadline.clock_epoch);
    if deadline.clock_epoch != now.clock_epoch {
        return Err(KernelStatus::ClockEpochMismatch);
    }
    if now.ticks >= deadline.ticks {
        return Err(KernelStatus::DeadlineExceeded);
    }
    Ok(deadline)
}

#[cfg(any(test, target_arch = "riscv64"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FormalOrdinaryDeviceWaitAuthority {
    capability: Capability,
    device: ObjectRef,
    revocation: RevocationStamp,
    binding: DeviceBinding,
    source: WaitSourceId,
}

#[cfg(any(test, target_arch = "riscv64"))]
fn resolve_formal_ordinary_device_wait_authority<
    const HANDLES: usize,
    const BUFFERS: usize,
    const BUFFER_BYTES: usize,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
>(
    ledger: &BootGenerationLedger,
    root_index: u32,
    caller_start: StartFact,
    table: &HandleTable<HANDLES>,
    objects: &ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
    waited_handle: RawHandle,
    interests: u32,
    deadline: Deadline,
) -> Result<FormalOrdinaryDeviceWaitAuthority, KernelStatus> {
    let (_, canonical_handle) = formal_active_driver_root_handles(ledger, root_index)
        .ok_or(KernelStatus::OperationDenied)?;
    if waited_handle != canonical_handle {
        return Err(KernelStatus::OperationDenied);
    }
    let capability = *table.resolve(waited_handle, HandleType::Device, Rights::NONE)?;
    let device = capability.object;
    if table.unique_occupied_handle_for_object(device)? != Some((waited_handle, capability)) {
        return Err(KernelStatus::StalePermit);
    }
    let revocation = objects.current_revocation(device)?;
    capability
        .grant
        .permits(Rights::NONE, deadline, 0, revocation)
        .map_err(map_grant_use_error)?;
    let binding = objects.devices().binding(device)?;
    validate_formal_ordinary_device_binding(ledger, root_index, caller_start, binding)?;
    let source = objects.resolve_wait_source(device, capability.grant.bounds.rights, interests)?;
    Ok(FormalOrdinaryDeviceWaitAuthority {
        capability,
        device,
        revocation,
        binding,
        source,
    })
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_ordinary_invocation_take_result_request(
    ledger: &BootGenerationLedger,
    root_index: u32,
    request: CapInvokeRequest,
) -> Result<(RawHandle, u64, usize), KernelStatus> {
    let _ = formal_ordinary_root_memory_endpoint_handle(ledger, root_index)
        .ok_or(KernelStatus::OperationDenied)?;
    if request.control.operation() != shared::kernel_abi::INVOCATION_OPERATION_TAKE_RESULT
        || request.control.mode() != InvokeMode::Receive
    {
        return Err(KernelStatus::UnsupportedOperation);
    }
    if request.control.inline_count() != 2
        || request.control.attachment_count() != 0
        || request.descriptor != RawHandle::INVALID
        || request.deadline != AbsoluteDeadline::new(0, 0)
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let local_va = request.inline_words[0];
    let capacity =
        usize::try_from(request.inline_words[1]).map_err(|_| KernelStatus::InvalidDescriptor)?;
    if local_va == 0
        || !(INVOCATION_RESULT_ENVELOPE_HEADER_BYTES..=INVOCATION_RESULT_ENVELOPE_MAX_BYTES)
            .contains(&capacity)
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let capacity_u64 = u64::try_from(capacity).map_err(|_| KernelStatus::InvalidDescriptor)?;
    if local_va.checked_add(capacity_u64).is_none() {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok((request.target, local_va, capacity))
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_ordinary_invocation_cancel_request(
    ledger: &BootGenerationLedger,
    root_index: u32,
    request: CapInvokeRequest,
) -> Result<RawHandle, KernelStatus> {
    let _ = formal_ordinary_root_memory_endpoint_handle(ledger, root_index)
        .ok_or(KernelStatus::OperationDenied)?;
    if request.control.operation() != shared::kernel_abi::INVOCATION_OPERATION_CANCEL {
        return Err(KernelStatus::UnsupportedOperation);
    }
    if request.control.mode() != InvokeMode::Blocking
        || request.control.inline_count() != 0
        || request.control.attachment_count() != 0
        || request.descriptor != RawHandle::INVALID
        || request.deadline != AbsoluteDeadline::new(0, 0)
        || request.inline_words != [0, 0]
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(request.target)
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_ordinary_invocation_close_request(
    ledger: &BootGenerationLedger,
    root_index: u32,
    request: CapInvokeRequest,
) -> Result<RawHandle, KernelStatus> {
    let _ = formal_ordinary_root_memory_endpoint_handle(ledger, root_index)
        .ok_or(KernelStatus::OperationDenied)?;
    validate_formal_invocation_close_request(request)
}

/// Shared canonical shape for the ordinary Close leaf and Unhealthy local-cleanup admission.
#[cfg(any(test, target_arch = "riscv64"))]
pub(crate) fn validate_formal_invocation_close_request(
    request: CapInvokeRequest,
) -> Result<RawHandle, KernelStatus> {
    if request.control.operation() != shared::kernel_abi::META_OPERATION_CLOSE {
        return Err(KernelStatus::UnsupportedOperation);
    }
    if !request
        .target
        .decode()
        .is_some_and(|parts| parts.kind == HandleType::Invocation)
        || request.control.mode() != InvokeMode::Blocking
        || request.control.inline_count() != 0
        || request.control.attachment_count() != 0
        || request.descriptor != RawHandle::INVALID
        || request.deadline != AbsoluteDeadline::new(0, 0)
        || request.inline_words != [0, 0]
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(request.target)
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_active_provider_receive_request(
    ledger: &BootGenerationLedger,
    provider_root_index: u32,
    request: CapInvokeRequest,
) -> Result<(u64, usize), KernelStatus> {
    let (expected, _, _, _) = formal_provider_endpoint_contract(ledger, provider_root_index)
        .filter(|_| formal_root_receives_service_calls(ledger, provider_root_index))
        .ok_or(KernelStatus::OperationDenied)?;
    if request.target != expected
        || request.control.operation() != ENDPOINT_OPERATION_RECEIVE
        || request.control.mode() != InvokeMode::Receive
    {
        return Err(KernelStatus::UnsupportedOperation);
    }
    if request.control.inline_count() != 2
        || request.control.attachment_count() != 0
        || request.descriptor != RawHandle::INVALID
        || request.deadline.ticks == 0
        || request.deadline.clock_epoch == 0
        || !request.deadline.is_well_formed()
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let local_va = request.inline_words[0];
    let capacity =
        usize::try_from(request.inline_words[1]).map_err(|_| KernelStatus::InvalidDescriptor)?;
    if local_va == 0
        || !(RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES..=RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES)
            .contains(&capacity)
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if local_va
        .checked_add(u64::try_from(capacity).map_err(|_| KernelStatus::InvalidDescriptor)?)
        .is_none()
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok((local_va, capacity))
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_active_mm_reply_request(
    request: CapInvokeRequest,
) -> Result<(RawHandle, FormalActiveMmReplyRequest), KernelStatus> {
    if request.control.operation() != REPLY_OPERATION_COMMIT
        || request.control.mode() != InvokeMode::Blocking
    {
        return Err(KernelStatus::UnsupportedOperation);
    }
    if request.control.inline_count() != 2
        || request.control.attachment_count() > 1
        || !request.deadline.is_well_formed()
        || request.deadline.clock_epoch != 0
        || ((request.control.attachment_count() == 0) != (request.descriptor == RawHandle::INVALID))
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let provider_status =
        u32::try_from(request.deadline.ticks).map_err(|_| KernelStatus::InvalidDescriptor)?;
    Ok((
        request.target,
        FormalActiveMmReplyRequest {
            provider_status: shared::memory_service::MmSystemMemoryProviderStatus::from_raw(
                provider_status,
            )
            .ok_or(KernelStatus::InvalidDescriptor)?,
            inline: request.inline_words,
            descriptor: request.descriptor,
            attachment_count: request.control.attachment_count(),
        },
    ))
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_block_namespace_reply_request(
    request: CapInvokeRequest,
) -> Result<(RawHandle, shared::block_service::BlockNamespaceReply), KernelStatus> {
    if request.control.operation() != REPLY_OPERATION_COMMIT
        || request.control.mode() != InvokeMode::Blocking
    {
        return Err(KernelStatus::UnsupportedOperation);
    }
    if request
        .target
        .decode()
        .is_none_or(|parts| parts.kind != HandleType::Reply)
    {
        return Err(KernelStatus::WrongHandleType);
    }
    if request.control.inline_count() != 2
        || request.control.attachment_count() != 0
        || request.descriptor != RawHandle::INVALID
        || !request.deadline.is_well_formed()
        || request.deadline.clock_epoch != 0
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let provider_status = shared::block_service::BlockServiceProviderStatus::from_raw(
        u32::try_from(request.deadline.ticks).map_err(|_| KernelStatus::InvalidDescriptor)?,
    )
    .ok_or(KernelStatus::InvalidDescriptor)?;
    let reply = if provider_status == shared::block_service::BlockServiceProviderStatus::Success {
        let logical_block_bytes =
            u32::try_from(request.inline_words[1]).map_err(|_| KernelStatus::InvalidDescriptor)?;
        shared::block_service::BlockNamespaceReply::success(
            request.inline_words[0],
            logical_block_bytes,
        )
        .ok_or(KernelStatus::InvalidDescriptor)?
    } else {
        if request.inline_words != [0, 0] {
            return Err(KernelStatus::InvalidDescriptor);
        }
        shared::block_service::BlockNamespaceReply::failure(provider_status)
            .ok_or(KernelStatus::InvalidDescriptor)?
    };
    Ok((request.target, reply))
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_block_reply_request(
    request: CapInvokeRequest,
    operation: shared::kernel_abi::OperationId,
) -> Result<
    (
        RawHandle,
        shared::block_service::BlockServiceProviderStatus,
        [u64; 2],
    ),
    KernelStatus,
> {
    use shared::block_service::*;
    if operation == BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE {
        let (handle, reply) = validate_formal_block_namespace_reply_request(request)?;
        return Ok((handle, reply.status(), reply.inline_words()));
    }
    if !matches!(
        operation,
        BLOCK_SERVICE_OPERATION_READ
            | BLOCK_SERVICE_OPERATION_WRITE
            | BLOCK_SERVICE_OPERATION_FLUSH
    ) || request.control.operation() != REPLY_OPERATION_COMMIT
        || request.control.mode() != InvokeMode::Blocking
    {
        return Err(KernelStatus::UnsupportedOperation);
    }
    if request
        .target
        .decode()
        .is_none_or(|parts| parts.kind != HandleType::Reply)
    {
        return Err(KernelStatus::WrongHandleType);
    }
    if request.control.inline_count() != 2
        || request.control.attachment_count() != 0
        || request.inline_words != [0, 0]
        || request.descriptor != RawHandle::INVALID
        || !request.deadline.is_well_formed()
        || request.deadline.clock_epoch != 0
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let status = u32::try_from(request.deadline.ticks)
        .ok()
        .and_then(BlockServiceProviderStatus::from_raw)
        .ok_or(KernelStatus::InvalidDescriptor)?;
    Ok((request.target, status, [0, 0]))
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_entropy_source_reply_request(
    request: CapInvokeRequest,
) -> Result<
    (
        RawHandle,
        shared::entropy_source::EntropySourceProviderStatus,
        [u64; 2],
    ),
    KernelStatus,
> {
    if request.control.operation() != REPLY_OPERATION_COMMIT
        || request.control.mode() != InvokeMode::Blocking
    {
        return Err(KernelStatus::UnsupportedOperation);
    }
    if request
        .target
        .decode()
        .is_none_or(|parts| parts.kind != HandleType::Reply)
    {
        return Err(KernelStatus::WrongHandleType);
    }
    if request.control.inline_count() != 2
        || request.control.attachment_count() != 0
        || request.descriptor != RawHandle::INVALID
        || !request.deadline.is_well_formed()
        || request.deadline.clock_epoch != 0
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let status = u32::try_from(request.deadline.ticks)
        .ok()
        .and_then(shared::entropy_source::EntropySourceProviderStatus::from_raw)
        .ok_or(KernelStatus::InvalidDescriptor)?;
    let canonical_payload = match status {
        shared::entropy_source::EntropySourceProviderStatus::Success => {
            request.inline_words[0] != 0 && request.inline_words[1] != 0
        }
        _ => request.inline_words == [0, 0],
    };
    if !canonical_payload {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok((request.target, status, request.inline_words))
}

#[cfg(any(test, target_arch = "riscv64"))]
fn formal_live_request_envelope(
    request: InvocationRequest,
    caller: SealedCaller,
    endpoint: ObjectRef,
    endpoint_epoch: u64,
    attachments: [RawHandle; shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize],
) -> Result<ReceivedInvocationEnvelope, KernelStatus> {
    let identity = caller.received_identity()?;
    Ok(ReceivedInvocationEnvelope {
        expects_reply: true,
        delegated: false,
        interface_revision: request.expected_interface_revision,
        operation: request.operation,
        inline_count: request.inline_count,
        descriptor_word_count: request.descriptor_word_count,
        attachment_count: request.attachment_count,
        delegation_depth: 0,
        deadline: AbsoluteDeadline::new(1, 1),
        call_slot: 1,
        call_generation: 1,
        audit_trace_epoch: 1,
        audit_trace_sequence: 1,
        endpoint_slot: endpoint.slot,
        endpoint_generation: endpoint.generation,
        endpoint_epoch,
        origin: identity,
        current_sender: identity,
        inline_words: request.inline,
        descriptor_words: request.descriptor_words,
        attachments,
    })
}

#[cfg(any(test, target_arch = "riscv64"))]
fn formal_decode_live_mm_request(
    request: InvocationRequest,
    caller: SealedCaller,
    endpoint: ObjectRef,
    endpoint_epoch: u64,
) -> Result<shared::memory_service::MmSystemMemoryRequest, KernelStatus> {
    shared::memory_service::MmSystemMemoryRequest::decode(formal_live_request_envelope(
        request,
        caller,
        endpoint,
        endpoint_epoch,
        [RawHandle::INVALID; shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize],
    )?)
    .map_err(|_| KernelStatus::InvalidDescriptor)
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_active_mm_reply_shape(
    operation: shared::kernel_abi::OperationId,
    reply: FormalActiveMmReplyRequest,
    attachment: Option<RawHandle>,
) -> Result<(), KernelStatus> {
    let mut envelope = InvocationResultEnvelope {
        transport_status: KernelStatus::Success,
        provider_status: reply.provider_status as u32,
        delivery_status: KernelStatus::Success,
        result_attachment_count: 0,
        delivered_attachment_count: 0,
        inline_words: reply.inline,
        attachments: [RawHandle::INVALID; shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize],
    };
    #[cfg(feature = "c4-memory-import")]
    if matches!(
        operation,
        shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS
            | shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS
            | shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS
            | shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS
    ) {
        if reply.attachment_count != 0
            || reply.descriptor != RawHandle::INVALID
            || attachment.is_some()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        return shared::memory_service::MmSystemMemoryReply::decode(operation, envelope)
            .map(|_| ())
            .map_err(|_| KernelStatus::InvalidDescriptor);
    }
    if reply.provider_status != shared::memory_service::MmSystemMemoryProviderStatus::Success {
        if reply.inline != [0, 0]
            || reply.attachment_count != 0
            || reply.descriptor != RawHandle::INVALID
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        return match shared::memory_service::MmSystemMemoryReply::decode(operation, envelope) {
            Ok(shared::memory_service::MmSystemMemoryReply::Failed(_))
                if matches!(
                    operation,
                    MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT
                        | MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW
                        | MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW
                ) =>
            {
                Ok(())
            }
            _ if matches!(
                operation,
                MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT
                    | MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW
                    | MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW
            ) =>
            {
                Err(KernelStatus::InvalidDescriptor)
            }
            _ => Err(KernelStatus::UnsupportedOperation),
        };
    }
    match operation {
        MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT => {
            if reply.attachment_count != 0 || reply.descriptor != RawHandle::INVALID {
                return Err(KernelStatus::InvalidDescriptor);
            }
            match shared::memory_service::MmSystemMemoryReply::decode(operation, envelope) {
                Ok(shared::memory_service::MmSystemMemoryReply::Reserved { .. }) => Ok(()),
                _ => Err(KernelStatus::InvalidDescriptor),
            }
        }
        MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW
        | MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW => {
            let buffer = attachment.ok_or(KernelStatus::InvalidDescriptor)?;
            if reply.attachment_count != 1 || reply.descriptor == RawHandle::INVALID {
                return Err(KernelStatus::InvalidDescriptor);
            }
            envelope.result_attachment_count = 1;
            envelope.delivered_attachment_count = 1;
            envelope.attachments[0] = buffer;
            match (
                operation,
                shared::memory_service::MmSystemMemoryReply::decode(operation, envelope),
            ) {
                (
                    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                    Ok(shared::memory_service::MmSystemMemoryReply::BulkBufferWindow { .. }),
                )
                | (
                    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
                    Ok(shared::memory_service::MmSystemMemoryReply::PinnedDmaWindow { .. }),
                ) => Ok(()),
                _ => Err(KernelStatus::InvalidDescriptor),
            }
        }
        _ => Err(KernelStatus::UnsupportedOperation),
    }
}

#[cfg(any(test, target_arch = "riscv64"))]
fn formal_mm_bulk_result_required_rights(mode: PageShareMode) -> Rights {
    match mode {
        PageShareMode::ReadBorrowed => BUFFER_READ,
        PageShareMode::WriteTransferred => BUFFER_READ_WRITE,
        PageShareMode::Private => unreachable!("machine bulk profiles exclude private mappings"),
    }
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_received_boot_root_identity(
    ledger: &BootGenerationLedger,
    identity: ReceivedCallerIdentity,
    process: ObjectRef,
    sealed: SealedCaller,
    active_generation: crate::lifecycle::BootGenerationId,
    root_index: u32,
) -> Result<(), KernelStatus> {
    if identity.process_slot != process.slot
        || identity.process_generation != process.generation
        || identity.subject_kind != ReceivedSubjectKind::BootRoot
        || identity.issuer_kind != ReceivedIssuerKind::BootServiceSet
        || identity.workspace_generation != sealed.workspace.generation
        || identity.workspace_id != sealed.workspace.workspace.raw()
        || identity.package_instance_id != sealed.package_instance.raw()
    {
        return Err(KernelStatus::StalePermit);
    }
    let (subject_generation, role) = match sealed.subject {
        crate::lifecycle::ExecutionSubject::BootRoot { generation, role } => (generation, role),
        crate::lifecycle::ExecutionSubject::User(_)
        | crate::lifecycle::ExecutionSubject::System { .. } => {
            return Err(KernelStatus::OperationDenied);
        }
    };
    let issuer_generation = match sealed.issuer {
        crate::lifecycle::PermitIssuer::BootServiceSet { generation } => generation,
        crate::lifecycle::PermitIssuer::Assembler { .. } => {
            return Err(KernelStatus::OperationDenied);
        }
    };
    if subject_generation != active_generation || issuer_generation != active_generation {
        return Err(KernelStatus::StalePermit);
    }
    if identity.subject_primary != subject_generation.raw()
        || identity.subject_role != role.raw()
        || identity.issuer_revision != issuer_generation.raw()
        || ledger.runtime_root_role(root_index)? != role
    {
        return Err(KernelStatus::StalePermit);
    }
    if formal_ordinary_root_memory_endpoint_handle(ledger, root_index).is_none() {
        return Err(KernelStatus::OperationDenied);
    }
    Ok(())
}

#[cfg(any(test, target_arch = "riscv64"))]
fn formal_root_receives_service_calls(ledger: &BootGenerationLedger, root: u32) -> bool {
    let Ok(role) = ledger.runtime_root_role(root) else {
        return false;
    };
    if [
        shared::system_boot::C3_MM_ROOT_INDEX,
        shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
        shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
    ]
    .iter()
    .any(|&index| role.raw() == shared::system_boot::C3_ROOT_ROLE_IDS[index as usize])
    {
        return true;
    }
    #[cfg(feature = "c4-memory-import")]
    if c4_services::is_provider(role) {
        return true;
    }
    false
}

/// Canonical provider selector and publication identity for the admitted C3 roots.
#[cfg(any(test, target_arch = "riscv64"))]
fn formal_provider_endpoint_contract(
    ledger: &BootGenerationLedger,
    root_index: u32,
) -> Option<(RawHandle, [u64; 2], u32, u64)> {
    use shared::{block_service, entropy_source, random_service, raw_store_service, system_boot};
    let role = ledger.runtime_root_role(root_index).ok()?;
    Some(match role.raw() {
        role if role == system_boot::C3_ROOT_ROLE_IDS[system_boot::C3_MM_ROOT_INDEX as usize] => (
            system_boot::mm_system_memory_endpoint_handle(),
            MM_SYSTEM_MEMORY_INTERFACE_ID,
            MM_SYSTEM_MEMORY_INTERFACE_REVISION,
            MM_SYSTEM_MEMORY_OPERATION_SET_ID,
        ),
        role if role
            == system_boot::C3_ROOT_ROLE_IDS[system_boot::C3_BLOCK_DRIVER_ROOT_INDEX as usize] =>
        {
            (
                system_boot::block_driver_service_endpoint_handle(),
                block_service::BLOCK_SERVICE_INTERFACE_ID,
                block_service::BLOCK_SERVICE_INTERFACE_REVISION,
                block_service::BLOCK_SERVICE_OPERATION_SET_ID,
            )
        }
        role if role
            == system_boot::C3_ROOT_ROLE_IDS[system_boot::C3_RNG_DRIVER_ROOT_INDEX as usize] =>
        {
            (
                system_boot::rng_driver_source_endpoint_handle(),
                entropy_source::ENTROPY_SOURCE_INTERFACE_ID,
                entropy_source::ENTROPY_SOURCE_INTERFACE_REVISION,
                entropy_source::ENTROPY_SOURCE_OPERATION_SET_ID,
            )
        }
        role if role
            == system_boot::C3_ROOT_ROLE_IDS[system_boot::C3_RAW_STORE_ROOT_INDEX as usize] =>
        {
            (
                system_boot::raw_store_service_endpoint_handle(),
                raw_store_service::RAW_STORE_SERVICE_INTERFACE_ID,
                raw_store_service::RAW_STORE_SERVICE_INTERFACE_REVISION,
                raw_store_service::RAW_STORE_SERVICE_OPERATION_SET_ID,
            )
        }
        role if role
            == system_boot::C3_ROOT_ROLE_IDS[system_boot::C3_ENTROPY_ROOT_INDEX as usize] =>
        {
            (
                system_boot::entropy_random_provider_handle(),
                random_service::RANDOM_SERVICE_INTERFACE_ID,
                random_service::RANDOM_SERVICE_INTERFACE_REVISION,
                random_service::RANDOM_SERVICE_OPERATION_SET_ID,
            )
        }
        #[cfg(feature = "c4-memory-import")]
        role if role
            == system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS[system_boot::PACKAGE_ROOT_INDEX] =>
        {
            (
                system_boot::package_initial_handles()[system_boot::PACKAGE_PROVIDER_SLOT as usize],
                shared::package_catalog_service::INTERFACE_ID,
                shared::package_catalog_service::INTERFACE_REVISION,
                shared::package_catalog_service::OPERATION_SET_ID,
            )
        }
        #[cfg(feature = "c4-memory-import")]
        role if role
            == system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS[system_boot::IDENTITY_ROOT_INDEX] =>
        {
            (
                system_boot::identity_initial_handles()
                    [system_boot::IDENTITY_PROVIDER_SLOT as usize],
                shared::identity_service::INTERFACE_ID,
                shared::identity_service::INTERFACE_REVISION,
                shared::identity_service::OPERATION_SET_ID,
            )
        }
        _ => return None,
    })
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_provider_endpoint_route(
    ledger: &BootGenerationLedger,
    root_index: u32,
    handle: RawHandle,
    route: EndpointRoute,
    provider: ObjectRef,
    provider_identity: SealedCaller,
) -> Result<(), KernelStatus> {
    let (expected_handle, interface, revision, operations) =
        formal_provider_endpoint_contract(ledger, root_index)
            .ok_or(KernelStatus::OperationDenied)?;
    if handle != expected_handle {
        return Err(KernelStatus::OperationDenied);
    }
    if route.provider != provider
        || route.publication.interface_id != interface
        || route.publication.interface_revision != revision
        || route.publication.operation_set_id != operations
        || route.publication.package_instance_id != [provider_identity.package_instance.raw(), 0]
        || route.publication.workspace_id != [provider_identity.workspace.workspace.raw(), 0]
    {
        return Err(KernelStatus::StalePermit);
    }
    Ok(())
}

/// Rejoin the original destination owners in the caller's current runtime gate. The returned
/// advertisement is only data; neither it nor a previous mailbox observation grants ingress.
#[cfg(all(feature = "c4-memory-import", any(test, target_arch = "riscv64")))]
pub(crate) fn current_local_workspace_provider<
    const P: usize,
    const T: usize,
    const L: usize,
    const H: usize,
    const A: usize,
    const S: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
    const VM: usize,
    const E: usize,
    const Q: usize,
    const WT: usize,
    const WS: usize,
    const WR: usize,
>(
    ledger: &BootGenerationLedger,
    lifecycle: &StartCommitAuthority<P, T, L, H, A, S, PUB, VM>,
    endpoints: &EndpointAuthority<'_, E, Q, WT, WS, WR>,
    instance: shared::local_workspace_channel::KernelInstance,
    index: usize,
) -> Result<
    (
        ObjectRef,
        shared::local_workspace_channel::binding::EndpointAdvertisement,
    ),
    KernelStatus,
> {
    let root_index = match index {
        0 => shared::system_boot::PACKAGE_ROOT_INDEX as u32,
        1 => shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
        _ => return Err(KernelStatus::OperationDenied),
    };
    let receipt = ledger
        .root_materialization_receipt(root_index as usize)
        .map_err(|_| KernelStatus::StalePermit)?;
    let start = lifecycle.start_fact(receipt.process())?;
    ledger.ready_local_workspace_provider(start, instance, index)?;
    let (handle, _, _, _) = formal_provider_endpoint_contract(ledger, root_index)
        .ok_or(KernelStatus::OperationDenied)?;
    let capability = lifecycle.process_handle_table(start.process)?.resolve(
        handle,
        HandleType::Endpoint,
        canonical_mm_provider_wait_rights(),
    )?;
    if capability.is_borrowed()
        || capability.grant.revocation != endpoints.current_revocation(capability.object)?
    {
        return Err(KernelStatus::StalePermit);
    }
    let endpoint = capability.object;
    let route = endpoints.route(endpoint)?;
    let identity = lifecycle.sealed_caller(start.process)?;
    validate_formal_provider_endpoint_route(
        ledger,
        root_index,
        handle,
        route,
        start.process,
        identity,
    )?;
    Ok((
        endpoint,
        endpoints.local_workspace_advertisement(lifecycle, endpoint, instance, index)?,
    ))
}

/// Per-request target freshness and recorded policy shape only. The caller must obtain the
/// protected current pair and authenticate remote origin, then independently admit local
/// attachments, deadline, Audit, budget, Invocation and terminal capacity before publication.
#[cfg(all(feature = "c4-memory-import", any(test, target_arch = "riscv64")))]
pub(crate) fn preflight_local_workspace_peer_target<
    const P: usize,
    const T: usize,
    const L: usize,
    const H: usize,
    const A: usize,
    const S: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
    const VM: usize,
    const E: usize,
    const Q: usize,
    const WT: usize,
    const WS: usize,
    const WR: usize,
>(
    ledger: &BootGenerationLedger,
    lifecycle: &StartCommitAuthority<P, T, L, H, A, S, PUB, VM>,
    endpoints: &EndpointAuthority<'_, E, Q, WT, WS, WR>,
    instance: shared::local_workspace_channel::KernelInstance,
    wire: shared::local_workspace_channel::Request<'_>,
) -> Result<(ObjectRef, crate::invocation::InvocationPolicyAuthorization), KernelStatus> {
    wire.validate().map_err(|error| match error {
        shared::local_workspace_channel::Error::UnsupportedOperation => {
            KernelStatus::UnsupportedOperation
        }
        _ => KernelStatus::InvalidDescriptor,
    })?;
    let index = match wire.binding.export_id {
        1 => 0,
        2 => 1,
        _ => return Err(KernelStatus::OperationDenied),
    };
    let (endpoint, current) =
        current_local_workspace_provider(ledger, lifecycle, endpoints, instance, index)?;
    if wire.binding.destination != instance
        || wire.binding.export_generation != current.export_generation
        || wire.interface_id != current.interface_id
        || wire.interface_revision != current.interface_revision
    {
        return Err(KernelStatus::StalePermit);
    }
    let operation_bit = wire
        .operation
        .0
        .checked_sub(1)
        .and_then(|shift| 1u64.checked_shl(shift))
        .ok_or(KernelStatus::UnsupportedOperation)?;
    if current.operation_mask & operation_bit == 0 {
        return Err(KernelStatus::UnsupportedOperation);
    }
    let route = endpoints.route(endpoint)?;
    let mut descriptor_words = [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize];
    descriptor_words[..shared::local_workspace_channel::MAX_DESCRIPTOR_WORDS]
        .copy_from_slice(&wire.descriptor_words);
    let request = InvocationRequest {
        expected_interface_revision: wire.interface_revision,
        operation: wire.operation,
        inline_count: wire.inline_count,
        inline: wire.inline_words,
        descriptor_word_count: wire.descriptor_word_count,
        descriptor_words,
        attachment_count: u8::from(wire.copy != shared::local_workspace_channel::BorrowCopy::None),
    };
    let policy = ledger.authorize_recorded(
        route.publication,
        request,
        InvokeMode::Start,
        InvocationCallKind::Own,
    )?;
    if policy.policy_set_digest != route.policy_set_digest {
        return Err(KernelStatus::StalePermit);
    }
    Ok((endpoint, policy))
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_active_mm_endpoint_route(
    ledger: &BootGenerationLedger,
    route: EndpointRoute,
    provider: ObjectRef,
    provider_identity: SealedCaller,
) -> Result<(), KernelStatus> {
    validate_formal_provider_endpoint_route(
        ledger,
        shared::system_boot::C3_MM_ROOT_INDEX,
        shared::system_boot::mm_system_memory_endpoint_handle(),
        route,
        provider,
        provider_identity,
    )
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_mm_bulk_result_proof<PUB>(
    runtime: &mut ProductionRuntimeAuthority<PUB>,
    current_process: ObjectRef,
    generation: crate::lifecycle::BootGenerationId,
    canonical_mm_endpoint: ObjectRef,
    mm_route: EndpointRoute,
    caller_process: ObjectRef,
    caller_start: StartFact,
    caller_identity: SealedCaller,
    caller_root_index: u32,
    invocation: ObjectRef,
    request: InvocationRequest,
    now: Deadline,
) -> Result<FormalMmBulkResultProof, KernelStatus>
where
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    let ledger = &runtime.boot_generation;
    if formal_ordinary_root_memory_endpoint_handle(ledger, caller_root_index).is_none()
        || !formal_ordinary_root_allows_memory_operation(
            ledger,
            caller_root_index,
            MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
        )
    {
        return Err(KernelStatus::OperationDenied);
    }
    let decoded = formal_decode_live_mm_request(
        request,
        caller_identity,
        canonical_mm_endpoint,
        mm_route.endpoint_epoch,
    )?;
    let (request_id, profile_key) = match decoded {
        shared::memory_service::MmSystemMemoryRequest::AcquireBulkBufferWindow {
            request,
            profile_key,
        } => (request.raw(), profile_key),
        _ => return Err(KernelStatus::UnsupportedOperation),
    };
    let (caller_blueprint, caller_receipt) =
        ledger.active_bulk_window_owner_runtime_facts(caller_start)?;
    if caller_receipt.generation() != generation
        || caller_receipt.root_index() != caller_root_index
        || caller_blueprint.root_index != caller_root_index
        || caller_blueprint.role != caller_receipt.role()
        || caller_receipt.process() != caller_start.process
        || caller_receipt.thread() != caller_start.thread
        || caller_receipt.address_space() != caller_start.address_space
        || caller_receipt.expected_context() != caller_start.context
        || caller_receipt.prepared_lifecycle_epoch() != caller_start.lifecycle_epoch
        || caller_receipt.launch_operation() != caller_start.launch
        || caller_receipt.final_layout_digest() != caller_start.initial_layout_seal_digest
    {
        return Err(KernelStatus::StalePermit);
    }

    let current_start = runtime.lifecycle.start_fact(current_process)?;
    let current_table = runtime.lifecycle.process_handle_table(current_process)?;
    let memory_control = current_table
        .resolve(
            shared::system_boot::mm_memory_control_handle(),
            HandleType::MemoryControl,
            Rights::from_bits(shared::kernel_abi::MEMORY_CONTROL_RIGHT_PUBLISH_BULK_BUFFER_WINDOW),
        )?
        .object;
    let active = runtime
        .memory_control
        .active_fact(memory_control, current_start)?;
    ledger.validate_active_memory_control(active)?;
    let sealed =
        runtime
            .memory_control
            .bulk_profile_binding(active, caller_root_index, profile_key)?;
    if sealed.policy_set_digest() != caller_blueprint.bulk_buffer_window_policy_digest() {
        return Err(KernelStatus::StalePermit);
    }
    let profile = sealed.profile();
    let page_count =
        usize::try_from(profile.page_count).map_err(|_| KernelStatus::InvalidDescriptor)?;
    if page_count == 0 || page_count > MAX_BULK_BUFFER_MAPPING_PAGES {
        return Err(KernelStatus::InvalidDescriptor);
    }

    let owner_table = runtime.lifecycle.handles(caller_process)?;
    let endpoint_capability = owner_table.occupied_capability_at_slot(
        profile.endpoint_client_slot,
        HandleType::Endpoint,
        ENDPOINT_INVOKE,
    )?;
    if endpoint_capability.object != sealed.endpoint() {
        return Err(KernelStatus::StalePermit);
    }
    endpoint_capability
        .grant
        .permits(
            ENDPOINT_INVOKE,
            now,
            0,
            runtime
                .endpoints
                .current_revocation(endpoint_capability.object)?,
        )
        .map_err(map_grant_use_error)?;
    let downstream_route = EndpointAuthority::new(&mut runtime.endpoints, &mut runtime.waits)
        .route(endpoint_capability.object)?;
    if downstream_route.provider == caller_process || downstream_route.provider == current_process {
        return Err(KernelStatus::OperationDenied);
    }
    let provider_start = runtime.lifecycle.start_fact(downstream_route.provider)?;
    let (provider_blueprint, provider_receipt) =
        ledger.active_ready_root_runtime_facts(provider_start)?;
    if provider_receipt.address_space() != provider_start.address_space
        || provider_receipt.process() != provider_start.process
        || provider_receipt.thread() != provider_start.thread
        || provider_receipt.expected_context() != provider_start.context
        || provider_receipt.prepared_lifecycle_epoch() != provider_start.lifecycle_epoch
        || provider_receipt.launch_operation() != provider_start.launch
        || provider_receipt.final_layout_digest() != provider_start.initial_layout_seal_digest
    {
        return Err(KernelStatus::StalePermit);
    }

    let resident = runtime.resident.authority_mut()?;
    let mut resident_ids = [None; MAX_BULK_BUFFER_MAPPING_PAGES];
    let owner_mapping = runtime.lifecycle.resolve_boot_owned_window(
        caller_start,
        caller_start.address_space,
        caller_receipt.final_layout_digest(),
        profile.owner_mapping_index,
        page_count,
        &mut resident_ids,
    )?;
    for (page_index, resident_id) in resident_ids.iter().copied().take(page_count).enumerate() {
        let resident_id = resident_id.ok_or(KernelStatus::StalePermit)?;
        let fact = resident
            .boot_fact(resident_id)
            .ok_or(KernelStatus::StalePermit)?;
        let identity = fact.identity();
        if fact.page().resident_id() != resident_id
            || fact.source() != ResidentPageSource::OwnedInitialized
            || identity.generation() != caller_receipt.generation()
            || identity.root_index() != caller_blueprint.root_index
            || identity.mapping_index() != profile.owner_mapping_index
            || identity.page_index() as usize != page_index
            || identity.source_lease_epoch() != caller_receipt.source_lease_epoch()
        {
            return Err(KernelStatus::StalePermit);
        }
    }
    let mode = match profile.mode {
        shared::boot_policy::MachineBulkBufferMode::ReadBorrowed => PageShareMode::ReadBorrowed,
        shared::boot_policy::MachineBulkBufferMode::WriteTransferred => {
            PageShareMode::WriteTransferred
        }
    };

    let Some((buffer, found_binding)) = runtime.objects.bulk_buffer_for_request(
        caller_receipt.generation(),
        caller_process,
        request_id,
    )?
    else {
        return Err(KernelStatus::StalePermit);
    };
    let provider_mapping = runtime
        .memory_control
        .derive_bulk_provider_mapping_for_binding(
            &runtime.lifecycle,
            caller_blueprint,
            owner_mapping,
            sealed,
            provider_blueprint,
            provider_start,
            downstream_route,
            found_binding.provider_reservation(),
            found_binding.provider_mapping().base,
            mode,
        )?;
    if provider_mapping.size != (profile.page_count as u64) * crate::vm::PAGE_SIZE {
        return Err(KernelStatus::StalePermit);
    }
    let expected = crate::buffer::BulkBufferBinding::from_mm_authority(
        caller_receipt.generation(),
        request_id,
        profile_key,
        found_binding.grant_deadline(),
        caller_process,
        caller_start.address_space,
        owner_mapping,
        0,
        owner_mapping.size,
        endpoint_capability.object,
        downstream_route.endpoint_epoch,
        downstream_route.publication,
        downstream_route.provider,
        provider_start.address_space,
        found_binding.provider_reservation(),
        provider_mapping,
        mode,
    )?;
    if expected != found_binding {
        return Err(KernelStatus::StalePermit);
    }
    let reservation = runtime
        .lifecycle
        .bulk_layout_reservation(buffer, found_binding.provider_reservation())?;
    if reservation.buffer() != buffer
        || reservation.owner_space() != found_binding.owner_space()
        || reservation.owner_mapping() != found_binding.owner_mapping()
        || reservation.owner_window_offset() != found_binding.window_offset()
        || reservation.provider_space() != found_binding.provider_space()
        || reservation.provider_mapping() != provider_mapping
    {
        return Err(KernelStatus::StalePermit);
    }
    let (source_handle, source_capability) = current_table
        .unique_occupied_handle_for_object(buffer)?
        .ok_or(KernelStatus::StalePermit)?;
    let rights = formal_mm_bulk_result_required_rights(mode);
    let current_revocation = runtime.objects.current_revocation(buffer)?;
    if source_capability != *current_table.resolve(source_handle, HandleType::Buffer, rights)?
        || source_capability.is_borrowed()
        || source_capability.is_coordinator_pinned()
        || source_capability.grant.bounds.rights != rights
        || source_capability.grant.bounds.deadline != found_binding.grant_deadline()
        || source_capability.grant.bounds.operation_budget_ceiling
            != profile.buffer_operation_budget
        || source_capability.grant.bounds.delegation_depth != 1
    {
        return Err(KernelStatus::StalePermit);
    }
    source_capability
        .grant
        .permits(rights, now, 0, current_revocation)
        .map_err(map_grant_use_error)?;
    if runtime.objects.bulk_buffer_custody_phase(buffer)?
        != crate::buffer::BulkBufferCustodyPhase::CallerOwned
        || runtime
            .objects
            .bulk_buffer_for_invocation(invocation)?
            .is_some()
    {
        return Err(KernelStatus::StalePermit);
    }
    Ok(FormalMmBulkResultProof {
        source_handle,
        source_object: buffer,
        source_capability,
        binding: found_binding,
    })
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_mm_pinned_dma_result_proof<PUB>(
    runtime: &mut ProductionRuntimeAuthority<PUB>,
    current_process: ObjectRef,
    generation: crate::lifecycle::BootGenerationId,
    canonical_mm_endpoint: ObjectRef,
    mm_route: EndpointRoute,
    caller_process: ObjectRef,
    caller_start: StartFact,
    caller_identity: SealedCaller,
    caller_root_index: u32,
    request: InvocationRequest,
    now: Deadline,
) -> Result<FormalMmPinnedDmaResultProof, KernelStatus>
where
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    let ledger = &runtime.boot_generation;
    if formal_ordinary_root_memory_endpoint_handle(ledger, caller_root_index).is_none()
        || !formal_ordinary_root_allows_memory_operation(
            ledger,
            caller_root_index,
            MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
        )
    {
        return Err(KernelStatus::OperationDenied);
    }
    let decoded = formal_decode_live_mm_request(
        request,
        caller_identity,
        canonical_mm_endpoint,
        mm_route.endpoint_epoch,
    )?;
    let (request_id, profile_key) = match decoded {
        shared::memory_service::MmSystemMemoryRequest::AcquirePinnedDmaWindow {
            request,
            profile_key,
        } => (request.raw(), profile_key),
        _ => return Err(KernelStatus::UnsupportedOperation),
    };
    if Some(profile_key) != formal_ordinary_driver_dma_profile_key(ledger, caller_root_index) {
        return Err(KernelStatus::InvalidDescriptor);
    }

    let (caller_blueprint, caller_receipt) =
        ledger.active_pre_ready_root_runtime_facts(caller_start)?;
    if caller_receipt.generation() != generation
        || caller_receipt.root_index() != caller_root_index
        || caller_blueprint.root_index != caller_root_index
        || caller_blueprint.role != caller_receipt.role()
        || caller_receipt.process() != caller_start.process
        || caller_receipt.thread() != caller_start.thread
        || caller_receipt.address_space() != caller_start.address_space
        || caller_receipt.expected_context() != caller_start.context
        || caller_receipt.prepared_lifecycle_epoch() != caller_start.lifecycle_epoch
        || caller_receipt.launch_operation() != caller_start.launch
        || caller_receipt.final_layout_digest() != caller_start.initial_layout_seal_digest
    {
        return Err(KernelStatus::StalePermit);
    }

    let current_start = runtime.lifecycle.start_fact(current_process)?;
    let current_table = runtime.lifecycle.process_handle_table(current_process)?;
    let memory_control = current_table
        .resolve(
            shared::system_boot::mm_memory_control_handle(),
            HandleType::MemoryControl,
            Rights::from_bits(shared::kernel_abi::MEMORY_CONTROL_RIGHT_PUBLISH_PINNED_DMA_WINDOW),
        )?
        .object;
    let active = runtime
        .memory_control
        .active_fact(memory_control, current_start)?;
    ledger.validate_active_memory_control(active)?;
    let sealed =
        runtime
            .memory_control
            .dma_profile_binding(active, caller_root_index, profile_key)?;
    if sealed.policy_set_digest() != caller_blueprint.driver_dma_window_policy_digest() {
        return Err(KernelStatus::StalePermit);
    }
    let profile = sealed.profile();
    let page_count =
        usize::try_from(profile.page_count).map_err(|_| KernelStatus::InvalidDescriptor)?;
    if page_count == 0 || page_count > crate::fault::MAX_RESIDENT_DMA_PIN_PAGES {
        return Err(KernelStatus::InvalidDescriptor);
    }

    let caller_table = runtime.lifecycle.handles(caller_process)?;
    let (_, canonical_device_handle) = formal_active_driver_root_handles(ledger, caller_root_index)
        .ok_or(KernelStatus::OperationDenied)?;
    let device_capability = *caller_table.resolve(
        canonical_device_handle,
        HandleType::Device,
        crate::device::DEVICE_BIND_DMA,
    )?;
    if device_capability.object != sealed.device()
        || caller_table.unique_occupied_handle_for_object(device_capability.object)?
            != Some((canonical_device_handle, device_capability))
    {
        return Err(KernelStatus::StalePermit);
    }
    let device_revocation = runtime
        .objects
        .devices()
        .current_revocation(device_capability.object)?;
    device_capability
        .grant
        .permits(crate::device::DEVICE_BIND_DMA, now, 0, device_revocation)
        .map_err(map_grant_use_error)?;
    let device_binding = runtime
        .objects
        .devices()
        .binding(device_capability.object)?;
    if device_binding.driver != caller_process
        || device_binding.driver_lifecycle_epoch != caller_start.lifecycle_epoch
        || device_binding.workspace != caller_start.context.workspace.workspace
        || device_binding.address_space != caller_start.address_space
    {
        return Err(KernelStatus::StalePermit);
    }

    let resident = runtime.resident.authority_mut()?;
    let mut resident_ids = [None; crate::fault::MAX_RESIDENT_DMA_PIN_PAGES];
    let caller_mapping = runtime.lifecycle.resolve_boot_owned_window(
        caller_start,
        caller_start.address_space,
        caller_receipt.final_layout_digest(),
        profile.mapping_index,
        page_count,
        &mut resident_ids,
    )?;
    if caller_mapping.binding.workspace != caller_start.context.workspace.workspace
        || caller_mapping.size != u64::from(profile.page_count) * crate::vm::PAGE_SIZE
    {
        return Err(KernelStatus::StalePermit);
    }
    let first_resident = resident_ids[0].ok_or(KernelStatus::StalePermit)?;
    let first_page = resident
        .boot_fact(first_resident)
        .ok_or(KernelStatus::StalePermit)?
        .page();
    let mut resolved_pages = [first_page; crate::fault::MAX_RESIDENT_DMA_PIN_PAGES];
    for page_index in 0..page_count {
        let resident_id = resident_ids[page_index].ok_or(KernelStatus::StalePermit)?;
        let fact = resident
            .boot_fact(resident_id)
            .ok_or(KernelStatus::StalePermit)?;
        let resolved = fact.page();
        let identity = fact.identity();
        if resolved.resident_id() != resident_id
            || fact.source() != ResidentPageSource::OwnedInitialized
            || identity.generation() != caller_receipt.generation()
            || identity.root_index() != caller_blueprint.root_index
            || identity.mapping_index() != profile.mapping_index
            || identity.page_index() as usize != page_index
            || identity.source_lease_epoch() != caller_receipt.source_lease_epoch()
        {
            return Err(KernelStatus::StalePermit);
        }
        resolved_pages[page_index] = resolved;
    }
    let object_offset = caller_mapping
        .binding
        .object_page_base
        .checked_mul(crate::device::DEVICE_PAGE_SIZE)
        .ok_or(KernelStatus::InvalidDescriptor)?;
    let plan = crate::device::MmDmaPinPlan::from_system_mm(
        caller_receipt.generation(),
        request_id,
        sealed,
        device_binding,
        caller_mapping.binding.object,
        caller_process,
        caller_mapping.binding.workspace,
        caller_mapping.binding.security_scope,
        caller_mapping.binding.security_class,
        object_offset,
        caller_mapping.size,
    )
    .ok_or(KernelStatus::InvalidDescriptor)?;
    let (buffer, receipt) = runtime
        .objects
        .existing_dma_window(plan, &resolved_pages[..page_count])?
        .ok_or(KernelStatus::StalePermit)?;
    if runtime.objects.dma_window_receipt(buffer)? != receipt {
        return Err(KernelStatus::StalePermit);
    }
    let (source_handle, source_capability) = current_table
        .unique_occupied_handle_for_object(buffer)?
        .ok_or(KernelStatus::StalePermit)?;
    let current_revocation = runtime.objects.current_revocation(buffer)?;
    if source_capability
        != *current_table.resolve(source_handle, HandleType::Buffer, BUFFER_BIND_DMA)?
        || source_capability.is_borrowed()
        || source_capability.is_coordinator_pinned()
        || source_capability.grant.bounds.rights != BUFFER_BIND_DMA
        || source_capability.grant.bounds.operation_budget_ceiling
            != profile.buffer_operation_budget
        || source_capability.grant.bounds.delegation_depth != 1
    {
        return Err(KernelStatus::StalePermit);
    }
    source_capability
        .grant
        .permits(
            BUFFER_BIND_DMA,
            now,
            profile.buffer_operation_budget,
            current_revocation,
        )
        .map_err(map_grant_use_error)?;
    Ok(FormalMmPinnedDmaResultProof {
        source_handle,
        source_object: buffer,
        source_capability,
        receipt,
        caller_mapping,
    })
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_mm_exact_result_descriptor<O, const HANDLES: usize>(
    table: &HandleTable<HANDLES>,
    objects: &O,
    descriptor: RawHandle,
    expected_source_handle: RawHandle,
    expected_source_object: ObjectRef,
    now: Deadline,
) -> Result<(), KernelStatus>
where
    O: ObjectAccess,
{
    let descriptor_capability = *table.resolve(descriptor, HandleType::Buffer, BUFFER_READ)?;
    if descriptor_capability.object == expected_source_object {
        return Err(KernelStatus::InvalidDescriptor);
    }
    match objects.preflight_generic_ipc_transfer(descriptor_capability.object) {
        Ok(()) => {}
        Err(KernelStatus::UnsupportedOperation) => return Err(KernelStatus::InvalidDescriptor),
        Err(status) => return Err(status),
    }
    let parsed = read_invocation_descriptor(table, objects, descriptor, 1, now)?;
    if !parsed.words().is_empty()
        || parsed.delegation_parent().is_some()
        || parsed.own_guard().is_some()
        || parsed.attachments().len() != 1
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let attachment: TransferRequest = parsed.attachments()[0];
    if attachment.mode != TransferMode::DelegateExact
        || attachment.source != expected_source_handle
        || attachment.requested != GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0)
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(())
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_active_provider_received_invocation<PUB>(
    lifecycle: &ProductionLifeAuthority<PUB>,
    ledger: &BootGenerationLedger,
    provider_root_index: u32,
    active_generation: crate::lifecycle::BootGenerationId,
    canonical_provider_endpoint: ObjectRef,
    route: EndpointRoute,
    envelope: ReceivedInvocationEnvelope,
) -> Result<(), KernelStatus>
where
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    if envelope.endpoint_slot != canonical_provider_endpoint.slot
        || envelope.endpoint_generation != canonical_provider_endpoint.generation
        || envelope.endpoint_epoch != route.endpoint_epoch
        || envelope.origin != envelope.current_sender
    {
        return Err(KernelStatus::StalePermit);
    }
    let process = ObjectRef::new(
        HandleType::Process,
        envelope.current_sender.process_slot,
        envelope.current_sender.process_generation,
    )
    .ok_or(KernelStatus::StalePermit)?;
    let start = lifecycle.start_fact(process)?;
    let operation = envelope.operation;
    let (blueprint, receipt) = if provider_root_index == shared::system_boot::C3_MM_ROOT_INDEX
        && operation == MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW
    {
        ledger.active_bulk_window_owner_runtime_facts(start)?
    } else if provider_root_index == shared::system_boot::C3_MM_ROOT_INDEX
        && operation == MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW
    {
        ledger.active_pre_ready_root_runtime_facts(start)?
    } else {
        ledger.active_started_root_runtime_facts(start)?
    };
    if receipt.generation() != active_generation
        || blueprint.root_index != receipt.root_index()
        || blueprint.role != receipt.role()
    {
        return Err(KernelStatus::StalePermit);
    }
    let sealed = lifecycle.sealed_caller(process)?;
    let role = match sealed.subject {
        crate::lifecycle::ExecutionSubject::BootRoot { role, .. } => role,
        crate::lifecycle::ExecutionSubject::User(_)
        | crate::lifecycle::ExecutionSubject::System { .. } => {
            return Err(KernelStatus::OperationDenied);
        }
    };
    if role != blueprint.role {
        return Err(KernelStatus::StalePermit);
    }
    validate_formal_received_boot_root_identity(
        ledger,
        envelope.current_sender,
        process,
        sealed,
        active_generation,
        blueprint.root_index,
    )?;
    validate_formal_provider_received_request(
        ledger,
        provider_root_index,
        blueprint.root_index,
        envelope,
    )
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_provider_received_request(
    ledger: &BootGenerationLedger,
    provider_root_index: u32,
    caller_root_index: u32,
    envelope: ReceivedInvocationEnvelope,
) -> Result<(), KernelStatus> {
    let provider_role = ledger.runtime_root_role(provider_root_index)?;
    let caller_role = ledger.runtime_root_role(caller_root_index)?;
    #[cfg(feature = "c4-memory-import")]
    if c4_services::is_provider(provider_role) {
        return c4_services::validate_received(caller_role, provider_role, envelope);
    }
    match provider_role.raw() {
        role if role
            == shared::system_boot::C3_ROOT_ROLE_IDS
                [shared::system_boot::C3_MM_ROOT_INDEX as usize] =>
        {
            validate_formal_ordinary_mm_received_request(ledger, caller_root_index, envelope)
        }
        role if role
            == shared::system_boot::C3_ROOT_ROLE_IDS
                [shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX as usize] =>
        {
            if caller_role.raw()
                != shared::system_boot::C3_ROOT_ROLE_IDS
                    [shared::system_boot::C3_RAW_STORE_ROOT_INDEX as usize]
            {
                return Err(KernelStatus::OperationDenied);
            }
            shared::block_service::BlockEndpointRequest::decode(envelope)
                .map(|_| ())
                .map_err(|_| KernelStatus::InvalidDescriptor)
        }
        role if role
            == shared::system_boot::C3_ROOT_ROLE_IDS
                [shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX as usize] =>
        {
            if caller_role.raw()
                != shared::system_boot::C3_ROOT_ROLE_IDS
                    [shared::system_boot::C3_ENTROPY_ROOT_INDEX as usize]
            {
                return Err(KernelStatus::OperationDenied);
            }
            shared::entropy_source::EntropySourceRequest::decode(envelope)
                .map(|_| ())
                .map_err(|_| KernelStatus::InvalidDescriptor)
        }
        _ => Err(KernelStatus::OperationDenied),
    }
}

#[cfg(target_arch = "riscv64")]
unsafe fn validate_formal_current_active_mm_service_trap<PUB>(
    target: *mut ProductionRuntimeAuthority<PUB>,
    execution: &FormalFirstVuExecution,
) -> Result<(FormalFirstVuExecution, BootGenerationId, SealedCaller), KernelStatus>
where
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    let (current, generation, identity, root_index) =
        unsafe { validate_formal_current_active_provider_service_trap(target, execution) }?;
    if root_index != shared::system_boot::C3_MM_ROOT_INDEX {
        return Err(KernelStatus::OperationDenied);
    }
    Ok((current, generation, identity))
}

#[cfg(target_arch = "riscv64")]
unsafe fn validate_formal_current_active_provider_service_trap<PUB>(
    target: *mut ProductionRuntimeAuthority<PUB>,
    execution: &FormalFirstVuExecution,
) -> Result<
    (
        FormalFirstVuExecution,
        crate::lifecycle::BootGenerationId,
        SealedCaller,
        u32,
    ),
    KernelStatus,
>
where
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    let (current, _) = unsafe {
        ProductionRuntimeAuthority::<PUB>::validate_formal_current_active_root_trap(target)
    }?;
    if current.process() != execution.process()
        || current.thread() != execution.thread()
        || current.address_space_satp() != execution.address_space_satp()
        || current.frame() != execution.frame()
        || current.kernel_stack_top() != execution.kernel_stack_top()
    {
        return Err(KernelStatus::StalePermit);
    }
    let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
    let health = ledger.health().ok_or(KernelStatus::WrongState)?;
    let pm_mm = (1u16 << shared::system_boot::C3_PM_ROOT_INDEX)
        | (1u16 << shared::system_boot::C3_MM_ROOT_INDEX);
    if health.started_mask & pm_mm != pm_mm
        || health.ready_mask & pm_mm != pm_mm
        || health.unhealthy.is_some()
        || ledger.pending_source_release().is_some()
        || unsafe { &*core::ptr::addr_of!((*target).boot) }.handoff_phase()
            != BootMemoryHandoffPhase::Committed
        || unsafe { &*core::ptr::addr_of!((*target).memory_control) }.phase()
            != MemoryControlPhase::Active
    {
        return Err(KernelStatus::WrongState);
    }
    let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
    let start = lifecycle.start_fact(current.process())?;
    let (blueprint, receipt) = ledger.active_started_root_runtime_facts(start)?;
    let root_index = receipt.root_index();
    if !formal_root_receives_service_calls(ledger, root_index) {
        return Err(KernelStatus::OperationDenied);
    }
    if health.ready_mask & (1u16 << root_index) == 0 {
        return Err(KernelStatus::WrongState);
    }
    if blueprint.root_index != root_index
        || blueprint.role != receipt.role()
        || receipt.generation() != health.generation
        || receipt.process() != current.process()
        || receipt.thread() != current.thread()
        || receipt.address_space() != start.address_space
    {
        return Err(KernelStatus::StalePermit);
    }
    let identity = lifecycle.sealed_caller(current.process())?;
    let (subject_generation, role) = match identity.subject {
        crate::lifecycle::ExecutionSubject::BootRoot { generation, role } => (generation, role),
        crate::lifecycle::ExecutionSubject::User(_)
        | crate::lifecycle::ExecutionSubject::System { .. } => {
            return Err(KernelStatus::OperationDenied);
        }
    };
    let issuer_generation = match identity.issuer {
        crate::lifecycle::PermitIssuer::BootServiceSet { generation } => generation,
        crate::lifecycle::PermitIssuer::Assembler { .. } => {
            return Err(KernelStatus::OperationDenied);
        }
    };
    if subject_generation != health.generation
        || issuer_generation != health.generation
        || role != blueprint.role
    {
        return Err(KernelStatus::StalePermit);
    }
    Ok((current, health.generation, identity, root_index))
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_ordinary_invocation_wait_provenance(
    ledger: &BootGenerationLedger,
    caller_root_index: u32,
    provider_root_index: u32,
    current_identity: SealedCaller,
    route: EndpointRoute,
    provider_identity: SealedCaller,
    canonical_provider_endpoint: ObjectRef,
    reply: InvocationReplyBinding,
    context: CallContext,
    audit: InvocationAuditBinding,
    request: InvocationRequest,
    expects_reply: bool,
    bulk_terminal_disposition: BulkTerminalDisposition,
) -> Result<(), KernelStatus> {
    let (_, expected_interface, expected_revision, expected_operations) =
        formal_provider_endpoint_contract(ledger, provider_root_index)
            .ok_or(KernelStatus::OperationDenied)?;
    let _ = formal_ordinary_invoke_client_handle(ledger, caller_root_index, provider_root_index)
        .ok_or(KernelStatus::OperationDenied)?;
    let current_process = current_identity.process;
    if route.provider == current_process {
        return Err(KernelStatus::OperationDenied);
    }
    if route.provider.slot == current_process.slot {
        return Err(KernelStatus::StalePermit);
    }
    if !route.publication.is_well_formed()
        || route.provider != provider_identity.process
        || route.endpoint_epoch == 0
        || route.publication.interface_id != expected_interface
        || route.publication.interface_revision != expected_revision
        || route.publication.operation_set_id != expected_operations
        || route.publication.package_instance_id != [provider_identity.package_instance.raw(), 0]
        || route.publication.workspace_id != [provider_identity.workspace.workspace.raw(), 0]
        || route.publication.invocation_policy_id == 0
    {
        return Err(KernelStatus::StalePermit);
    }
    if reply.caller != current_process
        || reply.call != context.call
        || reply.deadline != context.deadline
        || reply.authority.provider != route.provider
        || reply.authority.endpoint != canonical_provider_endpoint
        || reply.authority.endpoint_epoch != route.endpoint_epoch
        || context.origin != current_identity
        || context.current_sender != current_identity
        || context.charge_owner != current_identity
        || context.delegation.depth != 0
        || context.delegation.parent_call.is_some()
        || audit.provider_identity != provider_identity
        || audit.provider_package_instance_id != route.publication.package_instance_id
        || audit.provider_workspace_id != route.publication.workspace_id
        || audit.interface_id != route.publication.interface_id
        || audit.interface_revision != route.publication.interface_revision
        || audit.operation_set_id != route.publication.operation_set_id
        || audit.invocation_policy_id != route.publication.invocation_policy_id
        || audit.policy_set_digest != route.policy_set_digest
        || audit.mode != InvokeMode::Start
    {
        return Err(KernelStatus::StalePermit);
    }
    validate_formal_ordinary_invocation_request(
        ledger,
        caller_root_index,
        provider_root_index,
        request,
        expects_reply,
        bulk_terminal_disposition,
    )
}

#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_ordinary_invocation_wait_policy(
    policy: &impl InterfacePolicyAccess,
    route: EndpointRoute,
    request: InvocationRequest,
    bulk_terminal_disposition: BulkTerminalDisposition,
) -> Result<(), KernelStatus> {
    // The source attachment has already been authenticated by Start and may have been revoked
    // by terminal cleanup. The live Invocation's audit digest was matched to this exact route;
    // consult that sealed rule instead of synthesizing a TransferRequest for a dead handle.
    let authorization = if bulk_terminal_disposition == BulkTerminalDisposition::NoBulk {
        policy.authorize(
            route.publication,
            request,
            &[],
            InvokeMode::Start,
            InvocationCallKind::Own,
        )
    } else {
        policy.authorize_recorded(
            route.publication,
            request,
            InvokeMode::Start,
            InvocationCallKind::Own,
        )
    }
    .map_err(|status| match status {
        KernelStatus::UnsupportedOperation => KernelStatus::StalePermit,
        other => other,
    })?;
    if authorization.policy_set_digest != route.policy_set_digest
        || authorization.decision.bulk_terminal_disposition != bulk_terminal_disposition
    {
        return Err(KernelStatus::StalePermit);
    }
    Ok(())
}

#[cfg(any(test, target_arch = "riscv64"))]
#[inline(always)]
fn formal_runtime_invariant_breach() -> ! {
    #[cfg(test)]
    panic!("formal runtime invariant breached");
    #[cfg(all(not(test), target_arch = "riscv64"))]
    production_boot_fatal()
}

#[cfg(any(test, target_arch = "riscv64"))]
fn commit_formal_ordinary_invocation_wait_with_ipc<
    O: ObjectAccess,
    const HANDLES: usize,
    const ENDPOINTS: usize,
    const QUEUE: usize,
    const INVOCATIONS: usize,
    const REPLIES: usize,
    const THREADS: usize,
    const SOURCES: usize,
    const REGISTRATIONS: usize,
>(
    table: &HandleTable<HANDLES>,
    objects: &O,
    ipc: &mut IpcAuthority<
        '_,
        ENDPOINTS,
        QUEUE,
        INVOCATIONS,
        REPLIES,
        THREADS,
        SOURCES,
        REGISTRATIONS,
    >,
    current_thread: ThreadKey,
    request: WaitControlRequest,
    now: Deadline,
    address_space: Option<PreparedAddressSpaceSwitch>,
    target_start: Option<StartFact>,
) -> Result<FormalOrdinaryWaitCommit, KernelStatus> {
    let start = ipc.prepare_wait_control(table, objects, current_thread, request, now)?;
    let wait = match start {
        WaitStart::Immediate(result) => {
            return Ok(FormalOrdinaryWaitCommit::Immediate(formal_wait_result(
                result,
            )));
        }
        WaitStart::Prepared(wait) => wait,
    };
    match ipc.commit_wait(wait, now) {
        Ok(WaitCommit::Immediate(result)) => {
            let exact = ipc
                .take_wait_result(wait)
                .unwrap_or_else(|_| formal_runtime_invariant_breach());
            if exact != result {
                formal_runtime_invariant_breach();
            }
            Ok(FormalOrdinaryWaitCommit::Immediate(formal_wait_result(
                exact,
            )))
        }
        Ok(WaitCommit::Waiting) => Ok(FormalOrdinaryWaitCommit::Waiting {
            wait,
            address_space,
            target_start,
        }),
        Err(_) => formal_runtime_invariant_breach(),
    }
}

#[cfg(any(test, target_arch = "riscv64"))]
fn commit_formal_object_wait<
    O: ObjectAccess + WaitObjectAccess,
    const HANDLES: usize,
    const THREADS: usize,
    const SOURCES: usize,
    const REGISTRATIONS: usize,
>(
    table: &HandleTable<HANDLES>,
    objects: &O,
    waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    current_thread: ThreadKey,
    request: WaitControlRequest,
    now: Deadline,
    address_space: Option<PreparedAddressSpaceSwitch>,
    target_start: Option<StartFact>,
) -> Result<FormalOrdinaryWaitCommit, KernelStatus> {
    let start = prepare_wait_control(table, objects, waits, current_thread, request, now)?;
    let wait = match start {
        WaitStart::Immediate(result) => {
            return Ok(FormalOrdinaryWaitCommit::Immediate(formal_wait_result(
                result,
            )));
        }
        WaitStart::Prepared(wait) => wait,
    };
    match waits.commit_wait(wait, now) {
        Ok(WaitCommit::Immediate(result)) => {
            let exact = waits
                .take_result(wait)
                .unwrap_or_else(|_| formal_runtime_invariant_breach());
            if exact != result {
                formal_runtime_invariant_breach();
            }
            Ok(FormalOrdinaryWaitCommit::Immediate(formal_wait_result(
                exact,
            )))
        }
        Ok(WaitCommit::Waiting) => Ok(FormalOrdinaryWaitCommit::Waiting {
            wait,
            address_space,
            target_start,
        }),
        Err(_) => formal_runtime_invariant_breach(),
    }
}

/// Closed-world timer admission for the MM resumable wait. This predicate is available to host
/// tests as well as the RV64 artifact so PM+MM deadline ordering is not only a target property.
#[cfg(any(test, target_arch = "riscv64"))]
fn validate_formal_mm_wait_deadline(
    existing: Option<Deadline>,
    now: Deadline,
    requested: Deadline,
) -> Result<(), KernelStatus> {
    if requested.clock_epoch != now.clock_epoch {
        return Err(KernelStatus::ClockEpochMismatch);
    }
    if now.ticks >= requested.ticks {
        return Ok(());
    }
    match existing {
        Some(existing)
            if existing.clock_epoch == requested.clock_epoch
                && existing.ticks > requested.ticks =>
        {
            Ok(())
        }
        Some(existing) if existing.clock_epoch != requested.clock_epoch => {
            Err(KernelStatus::ClockEpochMismatch)
        }
        Some(_) | None => Err(KernelStatus::OperationDenied),
    }
}

#[cfg(target_arch = "riscv64")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FormalStartPermitRoute {
    Mm,
    PostMm,
}

#[cfg(target_arch = "riscv64")]
fn classify_formal_start_permit_route(root: BootRootStartPlan) -> FormalStartPermitRoute {
    if root.root_index() == shared::system_boot::C3_MM_ROOT_INDEX {
        FormalStartPermitRoute::Mm
    } else {
        FormalStartPermitRoute::PostMm
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FormalPmTrapShape {
    PreMm,
    PostMm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FormalPostMmStartFailureDisposition {
    Reply(KernelStatus),
    Fatal,
}

fn formal_known_root_mask(ledger: &BootGenerationLedger) -> Result<u16, KernelStatus> {
    ledger.known_root_mask().map_err(|error| match error {
        BootGenerationLedgerError::WrongPhase => KernelStatus::WrongState,
        _ => KernelStatus::StalePermit,
    })
}

fn classify_formal_pm_trap_shape(
    health: BootGenerationHealth,
    known_mask: u16,
    handoff_phase: crate::boot_memory_handoff::BootMemoryHandoffPhase,
    memory_control_phase: crate::memory_control::MemoryControlPhase,
    pm_runtime_open: bool,
    pending_source_release: bool,
) -> Result<FormalPmTrapShape, KernelStatus> {
    let pm_bit = 1u16 << shared::system_boot::C3_PM_ROOT_INDEX;
    let mm_bit = 1u16 << shared::system_boot::C3_MM_ROOT_INDEX;
    let required_started = pm_bit | mm_bit;
    let masks_are_bounded =
        health.started_mask & !known_mask == 0 && health.ready_mask & !known_mask == 0;
    let ready_is_started = health.ready_mask & !health.started_mask == 0;
    if !masks_are_bounded
        || !ready_is_started
        || health.unhealthy.is_some()
        || pending_source_release
    {
        return Err(KernelStatus::WrongState);
    }
    let pre_mm_shape = matches!(
        (health.started_mask, health.ready_mask),
        (started, ready)
            if started == pm_bit && (ready == 0 || ready == pm_bit)
                || started == required_started && ready == pm_bit
    );
    if pre_mm_shape {
        return if pm_runtime_open {
            Ok(FormalPmTrapShape::PreMm)
        } else {
            Err(KernelStatus::WrongState)
        };
    }
    let post_mm_shape = health.started_mask & required_started == required_started
        && health.ready_mask & required_started == required_started
        && handoff_phase == crate::boot_memory_handoff::BootMemoryHandoffPhase::Committed
        && memory_control_phase == crate::memory_control::MemoryControlPhase::Active;
    if post_mm_shape {
        Ok(FormalPmTrapShape::PostMm)
    } else {
        Err(KernelStatus::WrongState)
    }
}

fn classify_formal_post_mm_start_failure(
    error: BootRootStartError,
    phase: BootGenerationPhase,
    health: Option<BootGenerationHealth>,
    post_mm_shape: Result<FormalPmTrapShape, KernelStatus>,
) -> FormalPostMmStartFailureDisposition {
    if phase == BootGenerationPhase::Active
        && health.is_some_and(|health| health.unhealthy.is_none())
        && matches!(post_mm_shape, Ok(FormalPmTrapShape::PostMm))
    {
        FormalPostMmStartFailureDisposition::Reply(map_boot_root_start_error(error))
    } else {
        FormalPostMmStartFailureDisposition::Fatal
    }
}

/// Validate the original admitted post-MM root failure before replying to its PM caller.
/// The caller supplies the lifecycle fact; the ledger independently binds it to the same
/// retained StartFailed/rollback transaction. Unhealthy alone does not authorize a reply.
pub(crate) fn formal_post_mm_terminal_start_failure_status(
    ledger: &BootGenerationLedger,
    root: BootRootStartPlan,
    termination: TerminationFact,
    error: BootRootStartError,
) -> Result<KernelStatus, KernelStatus> {
    let status = match error {
        BootRootStartError::AuthorityRejected(status) if status != KernelStatus::Success => status,
        BootRootStartError::LedgerRejected(_) => KernelStatus::OperationDenied,
        _ => return Err(KernelStatus::StalePermit),
    };
    ledger.preflight_published_health()?;
    let expected_failure =
        if ledger.root_is_foundation(root.process())? {
            Some(crate::boot_generation_ledger::BootGenerationFirstFailure::Root {
            root_index: root.root_index(),
            reason: crate::boot_generation_ledger::BootGenerationUnhealthyReason::RootStartFailed,
        })
        } else {
            None
        };
    let expected_phase = if expected_failure.is_some() {
        BootGenerationPhase::Unhealthy
    } else {
        BootGenerationPhase::Active
    };
    if ledger.phase() != expected_phase
        || ledger.root_is_pm_or_mm(root.process())? != (false, false)
        || ledger.health().and_then(|health| health.unhealthy) != expected_failure
        || termination.status != status as u64
    {
        return Err(KernelStatus::StalePermit);
    }
    let rollback = ledger
        .retained_terminal_root_fault_rollback(root)
        .map_err(published_root_closure_status)?;
    ledger
        .preflight_terminal_root_closure(root, termination, rollback)
        .map_err(published_root_closure_status)?;
    Ok(status)
}

/// The sole production runtime owner instantiated by one kernel artifact.
///
/// `PUB` is the artifact's exact Process/Thread publication boundary. It is owned transitively by
/// `lifecycle`; the production tables themselves remain outside this aggregate so publication can
/// project exact disjoint slots while a caller HandleTable is borrowed.
pub struct ProductionRuntimeAuthority<PUB>
where
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    lifecycle: ProductionLifeAuthority<PUB>,
    fault: ProductionFaultAuthority,
    boot_generation: BootGenerationLedger,
    boot: ProductionBootGenerationState,
    resident: ProductionResidentPageState,
    waits: ProductionWaitCore,
    objects: ProductionObjects,
    memory_control: MemoryControlAuthority,
    device_generation: ProductionDeviceGenerationOwner,
    endpoints: ProductionEndpoints,
    invocations: ProductionInvocations,
    replies: ProductionReplies,
    publication_permits: ProductionPublicationPermits,
}

impl<PUB> ProductionRuntimeAuthority<PUB>
where
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    /// Construct the complete aggregate directly in its final static storage.
    ///
    /// # Safety
    ///
    /// `target` must identify one aligned, uninitialized, uniquely owned slot which remains live
    /// for the kernel incarnation. No trap, scheduler or authority projection may run until this
    /// method returns. It must be called at most once for that slot.
    pub unsafe fn init_in_place(target: *mut Self, publication: PUB) {
        // SAFETY: guaranteed by the caller. Every field is written exactly once and the aggregate
        // is published only after the final write returns.
        unsafe {
            ProductionLifeAuthority::<PUB>::init_into(
                &mut *core::ptr::addr_of_mut!((*target).lifecycle)
                    .cast::<MaybeUninit<ProductionLifeAuthority<PUB>>>(),
                publication,
            );
            ProductionFaultAuthority::init_in_place(
                &mut *core::ptr::addr_of_mut!((*target).fault)
                    .cast::<MaybeUninit<ProductionFaultAuthority>>(),
            );
            BootGenerationLedger::init_into(
                &mut *core::ptr::addr_of_mut!((*target).boot_generation)
                    .cast::<MaybeUninit<BootGenerationLedger>>(),
            );
            ProductionBootGenerationState::init_in_place(
                &mut *core::ptr::addr_of_mut!((*target).boot)
                    .cast::<MaybeUninit<ProductionBootGenerationState>>(),
            );
            ProductionResidentPageState::init_in_place(
                &mut *core::ptr::addr_of_mut!((*target).resident)
                    .cast::<MaybeUninit<ProductionResidentPageState>>(),
            );
            ProductionWaitCore::init_in_place(
                &mut *core::ptr::addr_of_mut!((*target).waits)
                    .cast::<MaybeUninit<ProductionWaitCore>>(),
            );
            ProductionObjects::init_in_place(
                &mut *core::ptr::addr_of_mut!((*target).objects)
                    .cast::<MaybeUninit<ProductionObjects>>(),
            );
            MemoryControlAuthority::init_into(
                &mut *core::ptr::addr_of_mut!((*target).memory_control)
                    .cast::<MaybeUninit<MemoryControlAuthority>>(),
            );
            // Vacant is storage only: it owns no Device operation namespace, gateway session or
            // DMA page token until the exact Frozen BootGeneration arms it.
            core::ptr::addr_of_mut!((*target).device_generation)
                .write(ProductionDeviceGenerationOwner::vacant());
            ProductionEndpoints::init_in_place(
                &mut *core::ptr::addr_of_mut!((*target).endpoints)
                    .cast::<MaybeUninit<ProductionEndpoints>>(),
            );
            ProductionInvocations::init_in_place(
                &mut *core::ptr::addr_of_mut!((*target).invocations)
                    .cast::<MaybeUninit<ProductionInvocations>>(),
            );
            ProductionReplies::init_in_place(
                &mut *core::ptr::addr_of_mut!((*target).replies)
                    .cast::<MaybeUninit<ProductionReplies>>(),
            );
            ProductionPublicationPermits::init_in_place(
                &mut *core::ptr::addr_of_mut!((*target).publication_permits)
                    .cast::<MaybeUninit<ProductionPublicationPermits>>(),
            );
        }
    }

    /// # Safety
    /// Caller must hold the artifact's unique runtime gate and uphold aliasing for this exact
    /// field projection.
    pub unsafe fn lifecycle_ptr(target: *mut Self) -> *mut ProductionLifeAuthority<PUB> {
        // SAFETY: the caller guarantees `target` points to the initialized aggregate.
        unsafe { core::ptr::addr_of_mut!((*target).lifecycle) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn boot_generation_ptr(target: *mut Self) -> *mut BootGenerationLedger {
        unsafe { core::ptr::addr_of_mut!((*target).boot_generation) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn boot_ptr(target: *mut Self) -> *mut ProductionBootGenerationState {
        unsafe { core::ptr::addr_of_mut!((*target).boot) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn fault_ptr(target: *mut Self) -> *mut ProductionFaultAuthority {
        unsafe { core::ptr::addr_of_mut!((*target).fault) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn resident_ptr(target: *mut Self) -> *mut ProductionResidentPageState {
        unsafe { core::ptr::addr_of_mut!((*target).resident) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn waits_ptr(target: *mut Self) -> *mut ProductionWaitCore {
        unsafe { core::ptr::addr_of_mut!((*target).waits) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn objects_ptr(target: *mut Self) -> *mut ProductionObjects {
        unsafe { core::ptr::addr_of_mut!((*target).objects) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn memory_control_ptr(target: *mut Self) -> *mut MemoryControlAuthority {
        unsafe { core::ptr::addr_of_mut!((*target).memory_control) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub(crate) unsafe fn device_generation_ptr(
        target: *mut Self,
    ) -> *mut ProductionDeviceGenerationOwner {
        unsafe { core::ptr::addr_of_mut!((*target).device_generation) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn endpoints_ptr(target: *mut Self) -> *mut ProductionEndpoints {
        unsafe { core::ptr::addr_of_mut!((*target).endpoints) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn invocations_ptr(target: *mut Self) -> *mut ProductionInvocations {
        unsafe { core::ptr::addr_of_mut!((*target).invocations) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn replies_ptr(target: *mut Self) -> *mut ProductionReplies {
        unsafe { core::ptr::addr_of_mut!((*target).replies) }
    }

    /// # Safety
    /// Same contract as [`Self::lifecycle_ptr`].
    pub unsafe fn publication_permits_ptr(target: *mut Self) -> *mut ProductionPublicationPermits {
        unsafe { core::ptr::addr_of_mut!((*target).publication_permits) }
    }

    /// Enter the original production aggregate for device layout op1/op3 and C4 anonymous op7.
    ///
    /// # Safety
    ///
    /// The caller must hold the artifact's unique runtime mutation gate, pass the current sealed
    /// SYSTEM MM `StartFact`, provide the exact current MM HandleTable, and create no overlapping
    /// aggregate projection for the duration of this call.
    pub(crate) unsafe fn dispatch_layout_memory_control(
        target: *mut Self,
        current_start: StartFact,
        caller_table: &HandleTable<MAX_HANDLES_PER_PROCESS>,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> TrapResultWords {
        if !matches!(
            request.control.operation(),
            shared::kernel_abi::MEMORY_CONTROL_OPERATION_PROJECT_DEVICE_LAYOUT
                | shared::kernel_abi::MEMORY_CONTROL_OPERATION_OBSERVE_DEVICE_LAYOUT
        ) && !(cfg!(feature = "c4-memory-import")
            && request.control.operation()
                == shared::kernel_abi::MEMORY_CONTROL_OPERATION_TRANSACT_ANONYMOUS)
        {
            return TrapResultWords {
                words: [KernelStatus::UnsupportedOperation as u64, 0, 0, 0],
            };
        }
        #[cfg(feature = "c4-memory-import")]
        if request.control.operation()
            == shared::kernel_abi::MEMORY_CONTROL_OPERATION_TRANSACT_ANONYMOUS
        {
            // The same unique gate projects the original journal, gateway and lifecycle owners.
            let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
            let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
            let control = unsafe { &mut *core::ptr::addr_of_mut!((*target).memory_control) };
            let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
            let fault = unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) };
            let objects = unsafe { &*core::ptr::addr_of!((*target).objects) };
            let resident = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
            let resident_generation = resident.initialized_generation();
            let resident = match resident.authority_mut() {
                Ok(resident) => resident,
                Err(status) => {
                    return TrapResultWords {
                        words: [status as u64, 0, 0, 0],
                    };
                }
            };
            let workspace = boot.workspace_memory_identity(ledger);
            let result = control.dispatch_anonymous(
                lifecycle,
                current_start,
                caller_table,
                objects,
                fault,
                resident,
                request,
                now,
                |active| {
                    ledger.validate_active_memory_control(active)?;
                    if resident_generation != Some(active.generation()) {
                        return Err(KernelStatus::StalePermit);
                    }
                    Ok(())
                },
                workspace,
                |action, request| boot.exchange_workspace_memory(ledger, action, request),
            );
            if result.words[0] != KernelStatus::Success as u64 {
                return result;
            }
            let finish = (|| {
                let observation = shared::memory_control_anonymous::MemoryControlAnonymousObservation::from_result_words(
                    [result.words[1], result.words[2], result.words[3]],
                )?;
                if observation.state
                    == shared::workspace_memory_gateway::MemoryOperationState::Committed
                {
                    if let Some(reservation) =
                        control.committed_anonymous_layout_to_publish(observation.operation_id)?
                    {
                        let endpoints = crate::endpoint::EndpointAuthority::new(
                            unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) },
                            unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) },
                        );
                        crate::boot_runtime::publish_ready_anonymous_layout(
                            ledger,
                            lifecycle,
                            control,
                            &endpoints,
                            fault,
                            reservation,
                            now,
                        )?;
                    }
                    // D415: HS keeps backing publication at per-page Materialize, never at
                    // Commit. Before the Committed observation becomes MM's Success, every
                    // page in the exact committed Preserve range must carry its resident
                    // backing. Failure keeps the exact Committed HS journal pending; the
                    // caller retries the same commitment, never a refund or a false success.
                    control.materialize_committed_preserve_range(
                        lifecycle,
                        fault,
                        resident,
                        ledger.active_runtime_generation()?,
                        |active| ledger.validate_active_memory_control(active),
                        observation.operation_id,
                        |committed| {
                            use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure;
                            boot.materialize_anonymous_page(ledger, committed)
                                .map_err(|failure| match failure {
                                    WorkspaceMemoryExchangeFailure::NotSent(status) => status,
                                    WorkspaceMemoryExchangeFailure::Uncertain
                                    | WorkspaceMemoryExchangeFailure::Rejected(_) => {
                                        KernelStatus::WouldBlock
                                    }
                                })
                        },
                    )?;
                }
                Ok::<(), KernelStatus>(())
            })();
            // A failed local publication retains the exact Committed HS journal and both
            // original occupancy owners. Retry observes it; no error authorizes a refund.
            return match finish {
                Ok(()) => result,
                Err(status) => TrapResultWords {
                    words: [status as u64, 0, 0, 0],
                },
            };
        }
        // SAFETY: upheld by the caller. Every raw projection names one disjoint field of the one
        // initialized runtime aggregate, and the exact caller HandleTable comes from the separate
        // formal publication owner rather than a second lifecycle table projection.
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };
        let fault = unsafe { &*core::ptr::addr_of!((*target).fault) };
        let objects = unsafe { &*core::ptr::addr_of!((*target).objects) };
        control.dispatch_device_layout(
            ledger,
            lifecycle,
            current_start,
            caller_table,
            objects,
            fault,
            request,
            now,
        )
    }

    /// Project a committed anonymous page and consume its exact HS backing in the original
    /// owners. This is a prerequisite for fault installation, not a fault dispatch or VM commit.
    ///
    /// # Safety
    /// The caller holds the sole runtime mutation gate for this entire call, supplies the
    /// faulting thread's current sealed StartFact and page-aligned GVA, and must independently
    /// complete the ServicePager/fault-view authorization before exposing a PTE.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) unsafe fn materialize_anonymous_backing(
        target: *mut Self,
        current_start: StartFact,
        page_gva: u64,
    ) -> Result<crate::vm::ResolvedResidentPage, KernelStatus> {
        // SAFETY: disjoint original fields, kept under the caller's unique gate through bind.
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };
        let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
        let resident = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
        let generation = ledger.active_runtime_generation()?;
        if resident.initialized_generation() != Some(generation) {
            return Err(KernelStatus::StalePermit);
        }
        let resident = resident.authority_mut()?;
        let committed = control.committed_anonymous_page(
            lifecycle,
            resident,
            generation,
            current_start,
            page_gva,
            |active| ledger.validate_active_memory_control(active),
        )?;
        let receipt = boot
            .materialize_anonymous_page(ledger, committed)
            .map_err(|failure| {
                use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure;
                match failure {
                    WorkspaceMemoryExchangeFailure::NotSent(status) => status,
                    // Neither a lost reply nor a rejection is a decommit/refund receipt.
                    WorkspaceMemoryExchangeFailure::Uncertain
                    | WorkspaceMemoryExchangeFailure::Rejected(_) => KernelStatus::WouldBlock,
                }
            })?;
        resident.bind_anonymous_backing(receipt)
    }

    /// Enter the only production aggregate for MemoryControl v3 op6.
    ///
    /// # Safety
    ///
    /// The caller must hold the artifact's unique runtime mutation gate, pass the current sealed
    /// SYSTEM MM `StartFact`, and create no overlapping field projection for the duration of this
    /// call. The composite itself borrows each exact disjoint authority only for this operation.
    pub unsafe fn dispatch_bulk_memory_control(
        target: *mut Self,
        current_start: StartFact,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> TrapResultWords {
        let failure = |status| TrapResultWords {
            words: [status as u64, 0, 0, 0],
        };
        // SAFETY: upheld by the caller. `addr_of_mut!` names disjoint fields of the one initialized
        // aggregate; no reference escapes this call.
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let control = unsafe { &mut *core::ptr::addr_of_mut!((*target).memory_control) };
        let resident_state = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
        let resident = match resident_state.authority_mut() {
            Ok(resident) => &*resident,
            Err(status) => return failure(status),
        };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let mut endpoint_authority = EndpointAuthority::new(endpoints, waits);
        let fault = unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) };
        control.publish_bulk_buffer_window(
            ledger,
            lifecycle,
            current_start,
            &mut endpoint_authority,
            objects,
            resident,
            fault,
            request,
            now,
        )
    }

    /// Enter the only production aggregate for MemoryControl v3 op5. The exact DMA profile and
    /// target Device are read from the Active MemoryControl journal; the generation-local device
    /// slot contributes only the already Live gateway owner.
    ///
    /// # Safety
    ///
    /// The caller must hold the artifact's unique runtime mutation gate, pass the current sealed
    /// SYSTEM MM `StartFact`, and create no overlapping aggregate projections for this call.
    pub unsafe fn dispatch_dma_memory_control(
        target: *mut Self,
        current_start: StartFact,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> TrapResultWords {
        let failure = |status| TrapResultWords {
            words: [status as u64, 0, 0, 0],
        };
        // SAFETY: upheld by the caller; every projection names one disjoint field and remains
        // bounded by this synchronous composite.
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };
        let resident_state = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
        let resident = match resident_state.authority_mut() {
            Ok(resident) => resident,
            Err(status) => return failure(status),
        };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let device_slot = unsafe { &mut *core::ptr::addr_of_mut!((*target).device_generation) };
        control.publish_pinned_dma_window(
            ledger,
            lifecycle,
            current_start,
            objects,
            resident,
            device_slot,
            request,
            now,
        )
    }

    /// The production BootRoot caller for `ProcessExitDeclare` and fatal faults.
    ///
    /// The caller supplies only the kernel-stamped operation/cause.  Root identity is recovered
    /// from the exact Live `StartFact` and the active generation ledger before either authority is
    /// mutably projected. Ordinary ScriptOsNative processes are deliberately rejected by the
    /// `proc` boundary; this composite never falls through to the legacy death path. PM, SYSTEM
    /// MM, and ordinary roots each enter their exact generation-aware coordinator.
    pub unsafe fn terminate_current_system_root(
        target: *mut Self,
        process: crate::capability::ObjectRef,
        exit: ExitOperationId,
        cause: TerminationCause,
        actor: TerminationActor,
        status: u64,
    ) -> Result<(TerminationFact, WakeBatch<PRODUCTION_THREAD_SLOTS>), KernelStatus> {
        {
            let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
            let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
            let generation = ledger.generation().ok_or(KernelStatus::WrongState)?;
            if let Some(termination) = ledger
                .root_termination_fact(process)
                .map_err(|_| KernelStatus::StalePermit)?
            {
                match termination.context.map(|context| context.subject) {
                    Some(ExecutionSubject::BootRoot {
                        generation: subject_generation,
                        ..
                    }) if subject_generation == generation => {}
                    _ => return Err(KernelStatus::OperationDenied),
                }
            } else {
                let start = lifecycle.start_fact(process)?;
                match (start.context.subject, start.issuer) {
                    (
                        ExecutionSubject::BootRoot {
                            generation: subject_generation,
                            ..
                        },
                        PermitIssuer::BootServiceSet {
                            generation: issuer_generation,
                        },
                    ) if subject_generation == generation && issuer_generation == generation => {}
                    _ => return Err(KernelStatus::OperationDenied),
                }
                if start.process != process || start.context.process != process {
                    return Err(KernelStatus::StalePermit);
                }
            }
            // PM and SYSTEM MM have wider generation/device/memory-control closures. Select their
            // exact composite here rather than silently routing either special root through the
            // ordinary-root transaction.
            let (is_pm, is_mm) = ledger.root_is_pm_or_mm(process)?;
            if is_pm && is_mm {
                return Err(KernelStatus::OperationDenied);
            }
            if is_pm {
                return Self::terminate_pm_d90(target, process, exit, cause, actor, status);
            }
            if is_mm {
                return Self::terminate_mm_d90(target, process, exit, cause, actor, status);
            }
        }

        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let commit = terminate_boot_root(
            ledger, lifecycle, objects, waits, process, exit, cause, actor, status,
        )
        .map_err(map_boot_root_exit_error)?;
        Ok(commit.into_parts())
    }

    unsafe fn terminate_pm_d90(
        target: *mut Self,
        process: crate::capability::ObjectRef,
        exit: ExitOperationId,
        cause: TerminationCause,
        actor: TerminationActor,
        status: u64,
    ) -> Result<(TerminationFact, WakeBatch<PRODUCTION_THREAD_SLOTS>), KernelStatus> {
        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let publication_permits =
            unsafe { &mut *core::ptr::addr_of_mut!((*target).publication_permits) };
        let memory_control = unsafe { &mut *core::ptr::addr_of_mut!((*target).memory_control) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let devices = objects.devices_mut();
        let fault = unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) };
        let resident_state = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
        let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
        let mut endpoint_authority = EndpointAuthority::new(endpoints, waits);
        let commit = boot
            .terminate_production_pm(
                ledger,
                lifecycle,
                &mut endpoint_authority,
                publication_permits,
                unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) },
                memory_control,
                devices,
                fault,
                resident_state,
                process,
                exit,
                cause,
                actor,
                status,
            )
            .map_err(map_boot_pm_exit_error)?;
        Ok(commit.into_parts())
    }

    unsafe fn terminate_mm_d90(
        target: *mut Self,
        process: crate::capability::ObjectRef,
        exit: ExitOperationId,
        cause: TerminationCause,
        actor: TerminationActor,
        status: u64,
    ) -> Result<(TerminationFact, WakeBatch<PRODUCTION_THREAD_SLOTS>), KernelStatus> {
        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let memory_control = unsafe { &mut *core::ptr::addr_of_mut!((*target).memory_control) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let fault = unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let mut endpoint_authority = EndpointAuthority::new(endpoints, waits);
        let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
        let commit = terminate_boot_mm(
            ledger,
            lifecycle,
            memory_control,
            boot.handoff_authority(),
            &mut endpoint_authority,
            fault,
            process,
            exit,
            cause,
            actor,
            status,
        )
        .map_err(map_boot_root_exit_error)?;
        Ok(commit.into_parts())
    }

    unsafe fn terminate_pm_ready_failed_d90(
        target: *mut Self,
        process: crate::capability::ObjectRef,
        exit: ExitOperationId,
        status: u32,
        failure_digest: [u8; 32],
    ) -> Result<(TerminationFact, WakeBatch<PRODUCTION_THREAD_SLOTS>), KernelStatus> {
        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let publication_permits =
            unsafe { &mut *core::ptr::addr_of_mut!((*target).publication_permits) };
        let memory_control = unsafe { &mut *core::ptr::addr_of_mut!((*target).memory_control) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let devices = objects.devices_mut();
        let fault = unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) };
        let resident_state = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
        let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
        let mut endpoint_authority = EndpointAuthority::new(endpoints, waits);
        let commit = boot
            .terminate_production_pm_ready_failed(
                ledger,
                lifecycle,
                &mut endpoint_authority,
                publication_permits,
                unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) },
                memory_control,
                devices,
                fault,
                resident_state,
                process,
                exit,
                status,
                failure_digest,
            )
            .map_err(crate::boot_runtime::materializer_status)?;
        Ok(commit.into_parts())
    }

    /// Classify the current process using only kernel-owned lifecycle and generation provenance.
    /// `Ok(false)` is reserved for a verified ordinary process; a BootRoot-shaped fact with any
    /// issuer, role, process, or generation drift is an error and cannot downgrade to ordinary.
    pub unsafe fn classify_current_system_root(
        target: *mut Self,
        process: crate::capability::ObjectRef,
    ) -> Result<bool, KernelStatus> {
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let generation = ledger.generation();
        let ledger_member = ledger.root_membership(process)?;
        let termination = match ledger.root_termination_fact(process) {
            Ok(termination) => termination,
            Err(UnknownRootProcess) if !ledger_member => None,
            Err(UnknownRootProcess) => return Err(KernelStatus::StalePermit),
            Err(BootGenerationLedgerError::WrongPhase) => None,
            Err(_) => return Err(KernelStatus::StalePermit),
        };
        if let Some(termination) = termination {
            if termination.process != process {
                return Err(KernelStatus::StalePermit);
            }
            let context = termination.context.ok_or(KernelStatus::StalePermit)?;
            let subject_generation = match context.subject {
                ExecutionSubject::BootRoot { generation, .. } => generation,
                ExecutionSubject::User(_) | ExecutionSubject::System { .. } => {
                    return Err(KernelStatus::OperationDenied);
                }
            };
            if context.process != process || Some(subject_generation) != generation {
                return Err(KernelStatus::StalePermit);
            }
            ledger.validate_root_subject(process, context.subject)?;
            return Ok(true);
        }

        let start = match lifecycle.start_fact(process) {
            Ok(start) => start,
            Err(KernelStatus::InvalidHandle) if !ledger_member => {
                return Err(KernelStatus::StalePermit);
            }
            Err(status) => return Err(status),
        };
        if !classify_start_provenance(generation, ledger_member, start)? {
            return Ok(false);
        }
        ledger.validate_root_start(start)?;
        Ok(true)
    }

    /// The production BootRoot `BootRootReadyFailed` caller. Its identity and generation are
    /// checked by the same composite boundary as process exit; PM enters its materializer-owned
    /// failure transaction, while SYSTEM MM requires the separate nonterminal diagnostic form.
    pub unsafe fn terminate_current_system_root_ready_failed(
        target: *mut Self,
        process: crate::capability::ObjectRef,
        exit: ExitOperationId,
        status: u32,
        failure_digest: [u8; 32],
    ) -> Result<(TerminationFact, WakeBatch<PRODUCTION_THREAD_SLOTS>), KernelStatus> {
        {
            let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
            let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
            let generation = ledger.generation().ok_or(KernelStatus::WrongState)?;
            if let Some(termination) = ledger
                .root_termination_fact(process)
                .map_err(|_| KernelStatus::StalePermit)?
            {
                match termination.context.map(|context| context.subject) {
                    Some(ExecutionSubject::BootRoot {
                        generation: subject_generation,
                        ..
                    }) if subject_generation == generation => {}
                    _ => return Err(KernelStatus::OperationDenied),
                }
            } else {
                let start = lifecycle.start_fact(process)?;
                match (start.context.subject, start.issuer) {
                    (
                        ExecutionSubject::BootRoot {
                            generation: subject_generation,
                            ..
                        },
                        PermitIssuer::BootServiceSet {
                            generation: issuer_generation,
                        },
                    ) if subject_generation == generation && issuer_generation == generation => {}
                    _ => return Err(KernelStatus::OperationDenied),
                }
                if start.process != process || start.context.process != process {
                    return Err(KernelStatus::StalePermit);
                }
            }
            let (is_pm, is_mm) = ledger.root_is_pm_or_mm(process)?;
            if is_pm && is_mm {
                return Err(KernelStatus::OperationDenied);
            }
            if is_pm {
                return Self::terminate_pm_ready_failed_d90(
                    target,
                    process,
                    exit,
                    status,
                    failure_digest,
                );
            }
            if is_mm {
                return Err(KernelStatus::OperationDenied);
            }
        }

        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let commit = terminate_boot_root_ready_failed(
            ledger,
            lifecycle,
            objects,
            waits,
            process,
            exit,
            status,
            failure_digest,
        )
        .map_err(map_boot_root_exit_error)?;
        Ok(commit.into_parts())
    }

    /// Enter the only production aggregate for published D90 final release.
    ///
    /// # Safety
    ///
    /// The caller must hold the artifact's unique runtime mutation gate and must not keep any
    /// overlapping field projection alive across this composite.
    pub(crate) unsafe fn commit_published_d90_final_release(
        target: *mut Self,
        process: crate::capability::ObjectRef,
        exit: ExitOperationId,
    ) -> Result<CompletionRecord, KernelStatus> {
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        let fault = unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) };
        let resident_state = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
        let resident = resident_state
            .authority_mut()
            .expect("published D90 final-release caller must enter with resident authority armed");
        let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let memory_control = unsafe { &mut *core::ptr::addr_of_mut!((*target).memory_control) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let mut boot_router = boot.published_final_release_router(objects, memory_control);
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        if let Ok(completion) = lifecycle.completion_record(process) {
            if let Some(completion) =
                replay_published_d90_completion(ledger, process, exit, completion)?
            {
                return Ok(completion);
            }
        }
        let prepared = lifecycle.prepare_published_d90_final_release(
            process,
            exit,
            fault,
            &mut ipc,
            &mut boot_router,
            resident,
        )?;
        let termination = lifecycle.termination_fact(process)?;
        let root_closure = ledger
            .preflight_published_root_closure(
                prepared.process(),
                prepared.exit(),
                termination.lifecycle_epoch,
                prepared.address_space(),
                prepared.expected_initial_layout_seal_digest(),
                termination,
            )
            .map_err(published_root_closure_status)?;
        let completion = lifecycle.commit_published_d90_final_release(
            fault,
            prepared,
            &mut ipc,
            &mut boot_router,
            resident,
        );
        ledger.commit_published_root_completion(root_closure, completion);
        Ok(completion)
    }

    /// Enter the only production aggregate for a failed pre-Frozen materialization while its
    /// transaction still owns the exact ledger/source borrow.
    ///
    /// # Safety
    ///
    /// The caller must hold the artifact's unique runtime mutation gate. `transaction` must have
    /// been minted from this aggregate's boot-generation field; the caller must not project that
    /// field separately while this composite borrows every disjoint materialization authority.
    pub(crate) unsafe fn progress_failed_production_materialization(
        target: *mut Self,
        transaction: &mut BootGenerationMaterialization<'_, '_>,
    ) -> Result<BootPublishedRollbackOutcome, BootMaterializerError> {
        let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
        if !boot.is_published() {
            return Err(BootMaterializerError::WrongPhase);
        }
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let fault = unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let memory_control = unsafe { &mut *core::ptr::addr_of_mut!((*target).memory_control) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let publication_permits =
            unsafe { &mut *core::ptr::addr_of_mut!((*target).publication_permits) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let resident_state = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
        let resident = resident_state
            .authority_mut()
            .map_err(BootMaterializerError::AuthorityRejected)?;
        let mut endpoint_authority = EndpointAuthority::new(endpoints, waits);
        boot.progress_failed_production_materialization(
            transaction,
            lifecycle,
            fault,
            &mut endpoint_authority,
            publication_permits,
            unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) },
            memory_control,
            objects,
            resident,
        )
    }

    /// Enter the only production aggregate for post-Frozen whole-generation unpublished rollback.
    ///
    /// # Safety
    ///
    /// The caller must hold the artifact's unique runtime mutation gate and must not keep any
    /// overlapping field projection alive across this composite.
    pub(crate) unsafe fn progress_production_unpublished_rollback(
        target: *mut Self,
    ) -> Result<BootPublishedRollbackOutcome, BootMaterializerError> {
        let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
        if !boot.is_published() {
            return Err(BootMaterializerError::WrongPhase);
        }
        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let fault = unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let memory_control = unsafe { &mut *core::ptr::addr_of_mut!((*target).memory_control) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let publication_permits =
            unsafe { &mut *core::ptr::addr_of_mut!((*target).publication_permits) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let resident_state = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
        let resident = resident_state
            .authority_mut()
            .map_err(BootMaterializerError::AuthorityRejected)?;
        let mut endpoint_authority = EndpointAuthority::new(endpoints, waits);
        boot.progress_production_unpublished_rollback(
            ledger,
            lifecycle,
            fault,
            &mut endpoint_authority,
            publication_permits,
            unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) },
            memory_control,
            objects,
            resident,
        )
    }

    /// Close the retired pre-Frozen generation through the one fixed production SBH1 exchange.
    /// No mailbox, generation, digest or lease identity is accepted from the artifact caller.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn close_production_inventory_rollback(
        target: *mut Self,
        rollback: BootMaterializerRollbackReceipt,
    ) -> Result<(), (KernelStatus, BootMaterializerRollbackReceipt)> {
        let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
        if !boot.is_published() {
            return Err((KernelStatus::WrongState, rollback));
        }
        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        let mut exchange = ProductionBootPrivateBindExchange;
        crate::boot_runtime::close_production_inventory_rollback(ledger, rollback, &mut exchange)
    }

    /// Host-only seam for validating the same aggregate ownership/correlation contract without
    /// exposing a production transport parameter.
    #[cfg(test)]
    pub(crate) unsafe fn close_production_inventory_rollback_with_exchange(
        target: *mut Self,
        rollback: BootMaterializerRollbackReceipt,
        exchange: &mut impl BootPrivateBindExchange,
    ) -> Result<(), (KernelStatus, BootMaterializerRollbackReceipt)> {
        let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
        if !boot.is_published() {
            return Err((KernelStatus::WrongState, rollback));
        }
        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        crate::boot_runtime::close_production_inventory_rollback(ledger, rollback, exchange)
    }

    /// The one formal C3 Gate-1 aggregate.  The caller owns no mutable runtime projection: it
    /// supplies its copied SourcePresented snapshot, immutable machine root policy and the
    /// unpublished transaction slot; that slot owns no independent runtime authority.
    /// The aggregate itself opens the fixed protected source aperture for the live transaction's
    /// short borrow. Every mutable authority below is a disjoint field of this one aggregate and
    /// remains behind the formal artifact's single-hart mutation gate.
    ///
    /// A returned error is possible only before a transaction exists, after a fully closed
    /// pre-Frozen rollback, or after the exact `PmStartFailed` normalizer has retired its local
    /// state into `Unhealthy`.  Any other failure is terminal here so a live source transaction
    /// can never unwind out of the composite.
    ///
    /// # Safety
    /// `target` and `transaction_storage` must be disjoint, aligned, pinned storage exclusively
    /// held by the formal initialization gate. The transaction slot must be uninitialized; no
    /// caller may inspect it during this call or assume it initialized afterward. This composite
    /// destroys its source and ledger borrows in place before any returning post-begin path.
    #[cfg(target_arch = "riscv64")]
    // Keep materialization scratch out of the enclosing bootstrap frame and its rollback
    // callees. This boundary is measured under the fixed 64 KiB bootstrap stack budget.
    #[inline(never)]
    pub(crate) unsafe fn boot_to_pm_active<P>(
        target: *mut Self,
        presented_snapshot: &[u8; shared::boot_private_handoff::BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        policy: &P,
        transaction_storage: *mut MaybeUninit<BootGenerationMaterialization<'_, '_>>,
    ) -> Result<StartFact, KernelStatus>
    where
        P: BootRootPolicy,
    {
        let boot = unsafe { core::ptr::addr_of_mut!((*target).boot) };
        let ledger = unsafe { core::ptr::addr_of_mut!((*target).boot_generation) };
        let resident_state = unsafe { core::ptr::addr_of_mut!((*target).resident) };
        let mut exchange = ProductionBootPrivateBindExchange;

        // Begin is effect-free until it has obtained the live ledger/source transaction.  A
        // rejection here owns no transaction and is therefore an ordinary terminal admission
        // result for the formal facade.
        {
            let presented =
                shared::boot_private_handoff::BootPrivateHandoffPage::parse_digest_verified(
                    presented_snapshot,
                )
                .map_err(|_| KernelStatus::InvalidDescriptor)?;
            if !crate::boot_runtime::is_canonical_source_presented(presented.page())
                || presented.page().bundle_bytes() > BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES
                || presented.page().source_window_bytes() > BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES
                || presented.page().source_window_bytes() < presented.page().bundle_bytes()
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let source_bytes = usize::try_from(presented.page().bundle_bytes())
                .map_err(|_| KernelStatus::InvalidDescriptor)?;
            // SAFETY: the authenticated SourcePresented snapshot is the only source length
            // authority.  This short borrow is captured solely by the live materialization
            // transaction and is ended when the resident receipt consumes and drops it before
            // Frozen; no formal caller supplies an address, length, or retained source view.
            let source = unsafe {
                core::slice::from_raw_parts(
                    BOOT_PRIVATE_SOURCE_WINDOW_BASE as *const u8,
                    source_bytes,
                )
            };
            unsafe {
                (&mut *boot).begin_production_generation_into(
                    &mut *ledger,
                    source,
                    presented_snapshot,
                    policy,
                    &mut *transaction_storage,
                )?;
            }
        }
        // SAFETY: begin published every field in this pinned slot. The source/ledger borrows
        // are confined to this composite and destroyed before any direct ledger projection.
        let transaction = unsafe { (*transaction_storage).assume_init_mut() };

        // Bind is the one pre-resident provider side effect.  Provider absence means the exact
        // request remains retriable; every other response drift must retain the transaction and
        // stop instead of returning through its destructor.
        loop {
            let result = unsafe {
                (&mut *boot).bind_production_generation(
                    transaction,
                    &mut *resident_state,
                    presented_snapshot,
                    &mut exchange,
                )
            };
            match result {
                Ok(()) => break,
                Err(KernelStatus::ProviderDead) => continue,
                Err(_) => production_boot_fatal(),
            }
        }

        let resident_commit = unsafe {
            let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
            let fault = &mut *core::ptr::addr_of_mut!((*target).fault);
            let endpoints = &mut *core::ptr::addr_of_mut!((*target).endpoints);
            let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
            let publication_permits = &mut *core::ptr::addr_of_mut!((*target).publication_permits);
            let memory_control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
            let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
            let invocations = &mut *core::ptr::addr_of_mut!((*target).invocations);
            let mut endpoint_authority = EndpointAuthority::new(endpoints, waits);
            (&mut *boot).commit_production_residents(
                transaction,
                &mut *resident_state,
                fault,
                lifecycle,
                &mut endpoint_authority,
                publication_permits,
                memory_control,
                objects.devices_mut(),
                invocations,
            )
        };

        if let Err(status) = resident_commit {
            let rollback = loop {
                match unsafe {
                    Self::progress_failed_production_materialization(target, transaction)
                } {
                    Ok(BootPublishedRollbackOutcome::Progressed) => continue,
                    Ok(BootPublishedRollbackOutcome::Retired(receipt)) => break receipt,
                    Err(BootMaterializerError::AuthorityRejected(KernelStatus::ProviderDead)) => {
                        continue;
                    }
                    Err(_) => production_boot_fatal(),
                }
            };
            if transaction.phase() != BootGenerationPhase::InventoryBound {
                production_boot_fatal();
            }
            unsafe {
                (*transaction_storage).assume_init_drop();
                BootGenerationMaterialization::clear_storage(&mut *transaction_storage);
            };
            let mut rollback = rollback;
            loop {
                match unsafe { Self::close_production_inventory_rollback(target, rollback) } {
                    Ok(()) => return Err(status),
                    Err((KernelStatus::ProviderDead, receipt)) => rollback = receipt,
                    Err(_) => production_boot_fatal(),
                }
            }
        }

        // A successful resident receipt consumes the Rust source borrow.  It must be dropped
        // before Frozen obtains its direct ledger projection; SourceReleasePending has no
        // rollback path.
        unsafe {
            (*transaction_storage).assume_init_drop();
            BootGenerationMaterialization::clear_storage(&mut *transaction_storage);
        };
        loop {
            let result = unsafe {
                crate::boot_runtime::freeze_production_inventory(&mut *ledger, &mut exchange)
            };
            match result {
                Ok(()) => break,
                Err(KernelStatus::ProviderDead) => continue,
                Err(_) => production_boot_fatal(),
            }
        }
        unsafe {
            crate::boot_runtime::arm_production_device_generation(
                &mut *ledger,
                &mut *core::ptr::addr_of_mut!((*target).device_generation),
            )
        }
        .unwrap_or_else(|_| production_boot_fatal());

        let now = unsafe { crate::boot_runtime::production_pm_start_deadline(&*ledger) }
            .unwrap_or_else(|_| production_boot_fatal());
        let pm_start = unsafe {
            let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
            let endpoints = &mut *core::ptr::addr_of_mut!((*target).endpoints);
            let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
            let publication_permits = &mut *core::ptr::addr_of_mut!((*target).publication_permits);
            let memory_control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
            let fault = &mut *core::ptr::addr_of_mut!((*target).fault);
            let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
            let mut endpoint_authority = EndpointAuthority::new(endpoints, waits);
            (&mut *boot).start_production_pm(
                &mut *ledger,
                lifecycle,
                &mut endpoint_authority,
                publication_permits,
                memory_control,
                objects.devices_mut(),
                fault,
                &mut *resident_state,
                now,
            )
        };
        let start = match pm_start {
            Ok(start) => start,
            Err(status) => {
                if !unsafe { (&*ledger).is_exact_pm_start_failed() }
                    || !unsafe { (&*boot).pm_start_failed() }
                {
                    production_boot_fatal();
                }
                loop {
                    match unsafe { Self::progress_production_unpublished_rollback(target) } {
                        Ok(BootPublishedRollbackOutcome::Progressed) => continue,
                        Ok(BootPublishedRollbackOutcome::Retired(_)) => return Err(status),
                        Err(BootMaterializerError::AuthorityRejected(
                            KernelStatus::ProviderDead,
                        )) => continue,
                        Err(_) => production_boot_fatal(),
                    }
                }
            }
        };

        let health = unsafe { (&*ledger).health() };
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let (is_pm, is_mm) = unsafe { (&*ledger).root_is_pm_or_mm(start.process) }
            .unwrap_or_else(|_| production_boot_fatal());
        if unsafe { (&*ledger).phase() } != BootGenerationPhase::Active
            || unsafe { (&*ledger).pending_source_release() }.is_some()
            || !matches!(
                health,
                Some(health)
                    if health.started_mask.count_ones() == 1
                        && health.ready_mask == 0
                        && health.unhealthy.is_none()
            )
            || !is_pm
            || is_mm
            || unsafe { (&*ledger).validate_root_start(start) }.is_err()
            || lifecycle.start_fact(start.process) != Ok(start)
            || lifecycle.process_lifecycle(start.process)
                != Ok(crate::lifecycle::ProcessLifecycle::Live)
            || lifecycle.initial_thread(start.process) != Ok(start.thread)
            || lifecycle.thread_lifecycle(start.thread)
                != Ok(crate::lifecycle::ThreadLifecycle::Ready)
            || !unsafe { (&*boot).pm_started() }
            || !lifecycle.execution_closed()
        {
            production_boot_fatal();
        }
        Ok(start)
    }

    /// Formal C3's sole post-Gate-1 execution edge. The composite rechecks the generation ledger
    /// and PM materializer while borrowing every authority together, then delegates the final
    /// lifecycle/VM linearization. No caller-provided identity is trusted after this boundary.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn enter_formal_first_vu(
        target: *mut Self,
        start: StartFact,
        decision_vhart: u8,
        trap_entry: u64,
        restore_entry: u64,
        terminal_entry: u64,
        text_start: u64,
        text_bytes: u64,
        state_start: u64,
        state_bytes: u64,
        init_start: u64,
        init_bytes: u64,
        stack_bytes: u64,
        after_hardware: impl FnOnce(),
        switch_hardware: impl FnOnce(usize),
    ) -> Result<FormalFirstVuExecution, KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
        let health = ledger.health().ok_or(KernelStatus::WrongState)?;
        if ledger.phase() != BootGenerationPhase::Active
            || health.started_mask != (1u16 << shared::system_boot::C3_PM_ROOT_INDEX)
            || health.ready_mask != 0
            || health.unhealthy.is_some()
            || ledger.pending_source_release().is_some()
            || !boot.pm_started()
            || ledger.validate_root_start(start).is_err()
            || ledger
                .root_materialization_receipt(shared::system_boot::C3_PM_ROOT_INDEX as usize)
                .is_err()
        {
            return Err(KernelStatus::WrongState);
        }
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let (pm_blueprint, pm_receipt) = ledger
            .active_pre_ready_root_runtime_facts(start)
            .map_err(|_| KernelStatus::StalePermit)?;
        if pm_receipt.process() != start.process
            || pm_receipt.root_index() != shared::system_boot::C3_PM_ROOT_INDEX
            || pm_blueprint.root_index != shared::system_boot::C3_PM_ROOT_INDEX
            || pm_blueprint.role != pm_receipt.role()
            || pm_receipt.thread() != start.thread
            || pm_receipt.address_space() != start.address_space
            || pm_receipt.expected_context() != start.context
            || pm_receipt.prepared_lifecycle_epoch() != start.lifecycle_epoch
            || pm_receipt.launch_operation() != start.launch
            || pm_receipt.final_layout_digest() != start.initial_layout_seal_digest
            || lifecycle.start_fact(start.process)? != start
        {
            return Err(KernelStatus::StalePermit);
        }
        lifecycle
            .process_handle_table(start.process)?
            .validate_boot_publication(
                pm_receipt.start_permit(),
                pm_receipt.initial_handle_table(),
            )?;
        lifecycle.enter_formal_first_vu(
            start,
            decision_vhart,
            trap_entry,
            restore_entry,
            terminal_entry,
            text_start,
            text_bytes,
            state_start,
            state_bytes,
            init_start,
            init_bytes,
            stack_bytes,
            after_hardware,
            switch_hardware,
        )
    }

    /// Reconstruct the first-ready slice's current formal PM fact from the live
    /// generation/lifecycle/VM aggregate.
    ///
    /// The trap supplies no identity. This validator derives it from the only current
    /// publication. Pre-MM, PM may be alone or MM may already be StartedNotReady. After MM Ready
    /// has committed, later roots may also be Started/Ready, but the current tuple must still
    /// re-derive the exact PM receipt and the committed MM facts from authority-owned state.
    pub(crate) unsafe fn validate_formal_current_pm_trap(
        target: *mut Self,
    ) -> Result<FormalFirstVuExecution, KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
        let memory_control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };
        let health = ledger.health().ok_or(KernelStatus::WrongState)?;
        let known_mask = formal_known_root_mask(ledger)?;
        let shape = classify_formal_pm_trap_shape(
            health,
            known_mask,
            boot.handoff_phase(),
            memory_control.phase(),
            boot.pm_current_runtime_open(),
            ledger.pending_source_release().is_some(),
        )?;
        if ledger.phase() != BootGenerationPhase::Active {
            return Err(KernelStatus::WrongState);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let execution = lifecycle.current_formal_execution()?;
        let start = lifecycle.start_fact(execution.process())?;
        let (blueprint, receipt) = ledger.active_started_root_runtime_facts(start)?;
        if receipt.root_index() != shared::system_boot::C3_PM_ROOT_INDEX
            || blueprint.root_index != shared::system_boot::C3_PM_ROOT_INDEX
            || blueprint.role != receipt.role()
            || receipt.process() != start.process
            || receipt.thread() != start.thread
            || receipt.address_space() != start.address_space
            || receipt.expected_context() != start.context
            || receipt.prepared_lifecycle_epoch() != start.lifecycle_epoch
            || receipt.launch_operation() != start.launch
            || receipt.final_layout_digest() != start.initial_layout_seal_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        if shape == FormalPmTrapShape::PostMm {
            let mm_receipt = ledger
                .root_materialization_receipt(shared::system_boot::C3_MM_ROOT_INDEX as usize)
                .map_err(|_| KernelStatus::StalePermit)?;
            let mm_start = lifecycle.start_fact(mm_receipt.process())?;
            if mm_receipt.thread() != mm_start.thread
                || mm_receipt.address_space() != mm_start.address_space
            {
                return Err(KernelStatus::StalePermit);
            }
            let mm_table = lifecycle.handles(mm_start.process)?;
            let memory_control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };
            boot.validate_formal_c3_committed_mm_current(
                ledger,
                memory_control,
                mm_start,
                mm_table,
            )?;
        }
        Ok(execution)
    }

    /// Return the authority-derived PM route shape without accepting any request payload.  The
    /// dispatcher uses this only to keep post-MM generic waits from falling back into the
    /// pre-Ready block-permit special case after a malformed/stale active admission.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn formal_current_pm_is_post_mm(
        target: *mut Self,
    ) -> Result<bool, KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let health = ledger.health().ok_or(KernelStatus::WrongState)?;
        let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
        let memory_control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };
        Ok(matches!(
            classify_formal_pm_trap_shape(
                health,
                formal_known_root_mask(ledger)?,
                boot.handoff_phase(),
                memory_control.phase(),
                boot.pm_current_runtime_open(),
                ledger.pending_source_release().is_some(),
            )?,
            FormalPmTrapShape::PostMm
        ))
    }

    /// Validate a synchronous PM fatal against the current Active or Unhealthy identity proof.
    /// The Unhealthy arm is still identity-only; termination remains in the existing PM D90
    /// transaction.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn validate_formal_first_ready_pm_fatal(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
    ) -> Result<(), KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let current = match ledger.phase() {
            BootGenerationPhase::Active => {
                unsafe { Self::validate_formal_current_pm_trap(target) }?
            }
            BootGenerationPhase::Unhealthy => {
                unsafe { Self::validate_formal_unhealthy_pm_trap(target) }?
            }
            _ => return Err(KernelStatus::WrongState),
        };
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::WrongState);
        }
        Ok(())
    }

    /// Select and prepare a single remaining started root from retained generation facts.
    /// This kernel-only entry requires the PM barrier and an inactive VM/current tuple. Each
    /// successful step consumes one root; no user execution or persistent cursor participates.
    ///
    /// # Safety
    /// The caller exclusively owns the production mutation gate and must commit the returned
    /// plan, including its future scheduler wakes, before allowing another authority mutation.
    #[inline(never)]
    pub(crate) unsafe fn prepare_next_generation_root_d90(
        target: *mut Self,
    ) -> Result<Option<PreparedGenerationRootD90>, KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        if !lifecycle.execution_inactive() {
            return Err(KernelStatus::WrongState);
        }
        let next = match ledger.phase() {
            BootGenerationPhase::Active => ledger.next_unavailable_seed_root_d90()?,
            BootGenerationPhase::Unhealthy => ledger.next_pm_terminated_root_d90()?,
            _ => return Err(KernelStatus::WrongState),
        };
        let Some(root) = next else {
            return Ok(None);
        };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let endpoints = EndpointAuthority::new(endpoints, waits);
        let fault = unsafe { &*core::ptr::addr_of!((*target).fault) };
        let (_, is_mm) = ledger.root_is_pm_or_mm(root.process())?;
        let exit = crate::lifecycle::FORMAL_EXIT_OPERATION;
        let cause = TerminationCause::Killed;
        let actor = TerminationActor::Kernel;
        let status = KernelStatus::ProcessExiting as u64;
        if is_mm {
            let memory_control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };
            let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
            let handoff = boot.handoff_authority();
            let prepared = match handoff.phase() {
                crate::boot_memory_handoff::BootMemoryHandoffPhase::Armed => {
                    crate::boot_start::prepare_pre_ready_boot_mm_exit_d90(
                        ledger,
                        lifecycle,
                        memory_control,
                        handoff,
                        &endpoints,
                        fault,
                        root.process(),
                        exit,
                        cause,
                        actor,
                        status,
                    )
                }
                crate::boot_memory_handoff::BootMemoryHandoffPhase::Committed => {
                    crate::boot_start::prepare_boot_mm_exit_d90(
                        ledger,
                        lifecycle,
                        memory_control,
                        handoff,
                        &endpoints,
                        fault,
                        root.process(),
                        exit,
                        cause,
                        actor,
                        status,
                    )
                }
                _ => return Err(KernelStatus::WrongState),
            }
            .map_err(map_boot_root_exit_error)?;
            Ok(Some(PreparedGenerationRootD90::Mm(prepared)))
        } else {
            let prepared = prepare_ordinary_boot_root_exit_d90(
                ledger,
                lifecycle,
                &endpoints,
                fault,
                root.process(),
                exit,
                cause,
                actor,
                status,
            )
            .map_err(map_boot_root_exit_error)?;
            Ok(Some(PreparedGenerationRootD90::Ordinary(prepared)))
        }
    }

    /// Consume one fully prepared generation D90 under the same idle mutation gate. All
    /// admission and scheduler preview work must precede this infallible state-only tail.
    ///
    /// # Safety
    /// The plan must be the unconsumed output of the matching prepare on this aggregate.
    #[inline(never)]
    pub(crate) unsafe fn commit_prevalidated_generation_root_d90(
        target: *mut Self,
        prepared: PreparedGenerationRootD90,
    ) -> BootGenerationWaitCommit<TerminationFact, PRODUCTION_THREAD_SLOTS> {
        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let mut endpoints = EndpointAuthority::new(endpoints, waits);
        let fault = unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) };
        match prepared {
            PreparedGenerationRootD90::Ordinary(plan) => {
                commit_prevalidated_ordinary_boot_root_d90(
                    ledger,
                    lifecycle,
                    &mut endpoints,
                    fault,
                    plan,
                )
            }
            PreparedGenerationRootD90::Mm(plan) => {
                let memory_control =
                    unsafe { &mut *core::ptr::addr_of_mut!((*target).memory_control) };
                crate::boot_start::commit_prevalidated_boot_mm_d90(
                    ledger,
                    lifecycle,
                    memory_control,
                    &mut endpoints,
                    fault,
                    plan,
                )
            }
        }
    }

    /// Advance one IPC step after the selected D90 barrier. Unhealthy retains its whole-
    /// generation zero-registration gate; Active preserves independent survivor waits.
    ///
    /// # Safety
    /// The caller owns the idle mutation gate and has verified the hardware/current idle tuple.
    #[inline(never)]
    pub(crate) unsafe fn progress_generation_ipc_reclaim(
        target: *mut Self,
        now: Deadline,
        admit_wakes: impl FnMut(
            &crate::wait::PreparedReadinessBatch<PRODUCTION_THREAD_SLOTS, 2>,
        ) -> Result<(), KernelStatus>,
    ) -> Result<BootGenerationWaitCommit<bool, PRODUCTION_THREAD_SLOTS>, KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let waits = unsafe { &*core::ptr::addr_of!((*target).waits) };
        if !lifecycle.execution_inactive()
            || (ledger.phase() == crate::boot_generation_ledger::BootGenerationPhase::Unhealthy
                && waits.registration_count() != 0)
        {
            return Err(KernelStatus::WrongState);
        }
        let mut selected = None;
        for termination in ledger.reclaimable_root_terminations(false)? {
            if lifecycle.termination_fact(termination.process)? != termination {
                return Err(KernelStatus::StalePermit);
            }
            if lifecycle.reclaim_requires_ipc(termination.process, termination.exit)?
                && !lifecycle
                    .exit_record_ipc_reclaim_complete(termination.process, termination.exit)?
                && selected.is_none()
            {
                selected = Some(termination);
            }
        }
        let Some(termination) = selected else {
            return Ok(BootGenerationWaitCommit::new(false, WakeBatch::new()));
        };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let views = unsafe { &*core::ptr::addr_of!((*target).fault) };
        let resident =
            unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) }.authority_mut()?;
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        // A real D90 already committed Closing and destroyed the exact sources. Do not repair
        // an open provider here; that would conceal a torn lifecycle/Endpoint transaction.
        if ipc
            .preflight_begin_provider_death(termination.process)?
            .newly_closing_count()
            != 0
        {
            return Err(KernelStatus::WrongState);
        }
        let progress = lifecycle.reclaim_provider_ipc_step(
            &mut ipc,
            objects,
            views,
            resident,
            termination.process,
            termination.exit,
            now,
            admit_wakes,
        )?;
        assert_eq!(progress.invalidated_endpoints, 0);
        if ledger.phase() == crate::boot_generation_ledger::BootGenerationPhase::Unhealthy {
            assert!(progress.wakes.as_slice().is_empty());
        }
        assert!(progress.complete || progress.terminalized_invocations == 1);
        Ok(BootGenerationWaitCommit::new(true, progress.wakes))
    }

    /// Reclaim Device ownership after every root has passed D90 and IPC reclamation. The
    /// original Buffer, Device and pin journals determine the next step; no cursor is added.
    ///
    /// # Safety
    /// The caller owns the idle mutation gate and verified the exact hardware/current idle tuple.
    #[inline(never)]
    pub(crate) unsafe fn progress_generation_device_reclaim<Q>(
        target: *mut Self,
        admit_wakes: impl FnOnce(
            &crate::wait::PreparedReadinessBatch<PRODUCTION_THREAD_SLOTS, 1>,
        ) -> Result<Q, KernelStatus>,
        publish_wakes: impl FnOnce(Q, &mut ProductionWaitCore, &WakeBatch<PRODUCTION_THREAD_SLOTS>),
    ) -> Result<bool, KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let generation = ledger.generation().ok_or(KernelStatus::WrongState)?;
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let waits = unsafe { &*core::ptr::addr_of!((*target).waits) };
        let objects = unsafe { &*core::ptr::addr_of!((*target).objects) };
        if !lifecycle.execution_inactive()
            || (ledger.phase() == crate::boot_generation_ledger::BootGenerationPhase::Unhealthy
                && waits.registration_count() != 0)
        {
            return Err(KernelStatus::WrongState);
        }
        let owner_slot = unsafe { &*core::ptr::addr_of!((*target).device_generation) };
        let retained_stop = owner_slot.retained_stop();
        let mut selected = None;
        let mut attachment = None;
        let mut window = None;
        let mut pin = None;
        let mut release = None;
        let mut closure = None;
        for termination in ledger.reclaimable_root_terminations(false)? {
            if lifecycle.termination_fact(termination.process)? != termination {
                return Err(KernelStatus::StalePermit);
            }
            if lifecycle.reclaim_requires_ipc(termination.process, termination.exit)?
                && !lifecycle
                    .exit_record_ipc_reclaim_complete(termination.process, termination.exit)?
            {
                return Err(KernelStatus::WrongState);
            }
            let (required, complete) = lifecycle
                .exit_record_device_reclaim_state(termination.process, termination.exit)?;
            if retained_stop.is_some() {
                if let Some((device, quiesced)) = owner_slot.preflight_retained_stop(
                    objects.devices(),
                    termination.process,
                    termination.exit,
                )? {
                    if !required
                        || complete
                        || objects
                            .custodian_dma_window_to_revoke(generation, termination.process)?
                            .is_some()
                    {
                        return Err(KernelStatus::WrongState);
                    }
                    if quiesced {
                        if objects
                            .dma_pins()
                            .custodian_pin_to_reclaim(generation, termination.process)?
                            .is_some()
                            || objects
                                .devices()
                                .driver_attachment_needing_reclaim(
                                    termination.process,
                                    termination.exit,
                                )?
                                .is_some()
                            || objects
                                .devices()
                                .driver_device_needing_quiesce(
                                    termination.process,
                                    termination.exit,
                                )?
                                .is_some()
                            || objects.devices().driver_device_needing_release(
                                termination.process,
                                termination.exit,
                            )? != Some(device)
                        {
                            return Err(KernelStatus::WrongState);
                        }
                        release = Some((termination, device));
                    } else {
                        selected = Some((termination, device));
                    }
                }
                continue;
            }
            let found_window =
                objects.custodian_dma_window_to_revoke(generation, termination.process)?;
            let found_pin = objects
                .dma_pins()
                .custodian_pin_to_reclaim(generation, termination.process)?;
            let found_release = objects
                .devices()
                .driver_device_needing_release(termination.process, termination.exit)?;
            if (found_window.is_some() || found_pin.is_some() || found_release.is_some())
                && (!required || complete)
            {
                return Err(KernelStatus::WrongState);
            }
            if window.is_none() {
                window = found_window.map(|found| (termination, found));
            }
            if pin.is_none() {
                pin = found_pin.map(|found| (termination, found));
            }
            if release.is_none() {
                release = found_release.map(|found| (termination, found));
            }
            if required && !complete && closure.is_none() {
                closure = Some(termination);
            }
            if let Some(found) = objects
                .devices()
                .driver_attachment_needing_reclaim(termination.process, termination.exit)?
            {
                if !required || complete {
                    return Err(KernelStatus::WrongState);
                }
                if attachment.is_none() {
                    attachment = Some((termination, found));
                }
            }
            if let Some(device) = objects
                .devices()
                .driver_device_needing_quiesce(termination.process, termination.exit)?
            {
                if !required || complete {
                    return Err(KernelStatus::WrongState);
                }
                if selected.is_none() {
                    selected = Some((termination, device));
                }
            }
        }
        if retained_stop.is_some() && selected.is_none() && release.is_none() {
            return Err(KernelStatus::StalePermit);
        }
        if window.is_none()
            && selected.is_none()
            && attachment.is_none()
            && pin.is_none()
            && release.is_none()
            && closure.is_none()
        {
            return Ok(false);
        }
        let owner =
            unsafe { &mut *core::ptr::addr_of_mut!((*target).device_generation) }.get_mut()?;
        if owner.generation() != generation {
            return Err(KernelStatus::StalePermit);
        }
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        if let Some((termination, object)) = window {
            objects.revoke_custodian_dma_window(generation, termination.process, object)?;
        } else if let Some((termination, device)) = selected {
            let devices = objects.devices_mut();
            if !matches!(retained_stop, Some((_, true))) {
                let (_, wakes) = owner.begin_device_lifecycle_revoke(
                    devices,
                    waits,
                    device,
                    termination.process,
                    termination.exit,
                    admit_wakes,
                    publish_wakes,
                )?;
                if ledger.phase() == crate::boot_generation_ledger::BootGenerationPhase::Unhealthy {
                    assert!(wakes.as_slice().is_empty());
                }
            }
            owner.quiesce_device_lifecycle_revoke(
                devices,
                device,
                termination.process,
                termination.exit,
            )?;
        } else if let Some((termination, attachment)) = attachment {
            let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
            owner.reclaim_device_attachment(
                lifecycle,
                objects,
                termination.process,
                termination.exit,
                attachment,
            )?;
        } else if let Some((termination, pin)) = pin {
            let resident = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
            if resident.initialized_generation() != Some(generation) {
                return Err(KernelStatus::StalePermit);
            }
            owner.reclaim_custodian_dma_pin(
                objects,
                resident.authority_mut()?,
                termination.process,
                pin,
            )?;
        } else if let Some((termination, device)) = release {
            owner.finish_device_lifecycle_revoke(
                objects.devices_mut(),
                waits,
                device,
                termination.process,
                termination.exit,
            )?;
        } else if let Some(termination) = closure {
            let receipt = objects
                .devices_mut()
                .finish_driver_revoke(termination.process, termination.exit)?;
            let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
            lifecycle.begin_reclaim(termination.process, termination.exit)?;
            lifecycle.record_device_reclaim_receipt(
                termination.process,
                termination.exit,
                receipt,
                objects,
            )?;
        }
        Ok(true)
    }

    /// Close original runtime placement journals after all roots' IPC and Device obligations.
    /// A step first recovers/closes an original anonymous operation, then scrubs one revoked
    /// bulk page or acknowledges one empty terminal projection.
    ///
    /// # Safety
    /// The caller owns the idle mutation gate and verified the exact hardware/current idle tuple.
    #[inline(never)]
    pub(crate) unsafe fn progress_generation_runtime_layout_reclaim(
        target: *mut Self,
    ) -> Result<bool, KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let generation = ledger.generation().ok_or(KernelStatus::WrongState)?;
        if ledger.phase() == crate::boot_generation_ledger::BootGenerationPhase::Active
            && ledger.pending_seed_root_reclaim_mask()? == 0
        {
            return Ok(false);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let waits = unsafe { &*core::ptr::addr_of!((*target).waits) };
        if !lifecycle.execution_inactive()
            || (ledger.phase() == crate::boot_generation_ledger::BootGenerationPhase::Unhealthy
                && waits.registration_count() != 0)
        {
            return Err(KernelStatus::WrongState);
        }
        let mut selected = None;
        for termination in ledger.reclaimable_root_terminations(false)? {
            if lifecycle.termination_fact(termination.process)? != termination {
                return Err(KernelStatus::StalePermit);
            }
            if lifecycle.reclaim_requires_ipc(termination.process, termination.exit)?
                && !lifecycle
                    .exit_record_ipc_reclaim_complete(termination.process, termination.exit)?
            {
                return Err(KernelStatus::WrongState);
            }
            let (required, complete) = lifecycle
                .exit_record_device_reclaim_state(termination.process, termination.exit)?;
            if required && !complete {
                return Err(KernelStatus::WrongState);
            }
        }
        #[cfg(feature = "c4-memory-import")]
        {
            let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
            let fault = unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) };
            let resident = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
            if resident.initialized_generation() != Some(generation) {
                return Err(KernelStatus::StalePermit);
            }
            let control = unsafe { &mut *core::ptr::addr_of_mut!((*target).memory_control) };
            let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
            let active =
                ledger.phase() == crate::boot_generation_ledger::BootGenerationPhase::Active;
            if active {
                let fact = ledger
                    .retained_mm_memory_control_fact()
                    .map_err(published_root_closure_status)?;
                ledger.validate_active_memory_control(control.active_fact(
                    fact.object(),
                    *lifecycle.start_fact_ref(fact.start().process)?,
                )?)?;
            }
            for selected_root in ledger
                .reclaimable_root_terminations(false)?
                .filter(|_| active)
                .map(Some)
                .chain(core::iter::once(None).filter(|_| !active))
            {
                if control.progress_exited_anonymous(
                    lifecycle,
                    fault,
                    resident.authority_mut()?,
                    generation,
                    selected_root,
                    |action, request| {
                        boot.exchange_exited_workspace_memory(
                            ledger,
                            selected_root,
                            action,
                            request,
                        )
                    },
                )? {
                    return Ok(true);
                }
            }
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        for termination in ledger.reclaimable_root_terminations(false)? {
            let space = termination.address_space.ok_or(KernelStatus::StalePermit)?;
            if let Some(id) = lifecycle.exited_runtime_layout_to_reclaim(generation, space)? {
                if selected.is_none() {
                    selected = Some(id);
                }
            }
        }
        let Some(id) = selected else {
            return Ok(false);
        };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let resident = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
        if resident.initialized_generation() != Some(generation) {
            return Err(KernelStatus::StalePermit);
        }
        let resident = resident.authority_mut()?;
        if let Some((buffer, request)) =
            lifecycle.exited_runtime_layout_scrub_request(generation, id, resident)?
        {
            let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
            match boot.scrub_resident_backing(request)? {
                crate::boot_materializer::BootResidentScrubOutcome::Complete(receipt) => {
                    lifecycle
                        .commit_bulk_revoked_scrub(buffer, id, resident, receipt)
                        .map_err(|(status, _)| status)?;
                }
                crate::boot_materializer::BootResidentScrubOutcome::Retry(retry) => {
                    if retry.request() != request {
                        return Err(KernelStatus::StalePermit);
                    }
                    return Err(retry.status());
                }
            }
        } else {
            let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
            lifecycle.release_exited_runtime_layout(generation, id, objects, resident)?;
        }
        Ok(true)
    }

    /// Advance the original reclaim journals after all generation terminal barriers. Close and
    /// scrub the pre-ready MM import transport first, then detach a frozen address space or
    /// scrub one semantic resident page, including ledger-owned unpublished roots that already
    /// detached during terminal cleanup. Completion and final release remain separate.
    ///
    /// # Safety
    /// The caller owns the idle mutation gate and verified the exact hardware/current idle tuple.
    #[inline(never)]
    pub(crate) unsafe fn progress_generation_address_space_reclaim(
        target: *mut Self,
    ) -> Result<bool, KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let generation = ledger.generation().ok_or(KernelStatus::WrongState)?;
        if ledger.phase() == crate::boot_generation_ledger::BootGenerationPhase::Active
            && ledger.pending_seed_root_reclaim_mask()? == 0
        {
            return Ok(false);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let waits = unsafe { &*core::ptr::addr_of!((*target).waits) };
        if !lifecycle.execution_inactive()
            || (ledger.phase() == crate::boot_generation_ledger::BootGenerationPhase::Unhealthy
                && waits.registration_count() != 0)
        {
            return Err(KernelStatus::WrongState);
        }
        let resident = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
        if resident.initialized_generation() != Some(generation) {
            return Err(KernelStatus::StalePermit);
        }
        let resident = resident.authority_mut()?;
        let mut selected = None;
        let mut mm = None;
        for termination in ledger.reclaimable_root_terminations(true)? {
            if lifecycle.termination_fact(termination.process)? != termination {
                return Err(KernelStatus::StalePermit);
            }
            if termination.cause == TerminationCause::StartFailed {
                lifecycle.verify_boot_root_terminal_fact(
                    termination.process,
                    termination.exit,
                    termination,
                )?;
            }
            if lifecycle.reclaim_requires_ipc(termination.process, termination.exit)?
                && !lifecycle
                    .exit_record_ipc_reclaim_complete(termination.process, termination.exit)?
            {
                return Err(KernelStatus::WrongState);
            }
            let (required, complete) = lifecycle
                .exit_record_device_reclaim_state(termination.process, termination.exit)?;
            if required && !complete {
                return Err(KernelStatus::WrongState);
            }
            if ledger.root_is_pm_or_mm(termination.process)?.1 {
                if mm.replace(termination).is_some() {
                    return Err(KernelStatus::StalePermit);
                }
            }
            let space = termination.address_space.ok_or(KernelStatus::StalePermit)?;
            if lifecycle
                .exited_runtime_layout_to_reclaim(generation, space)?
                .is_some()
            {
                return Err(KernelStatus::WrongState);
            }
            let object = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation)
                .ok_or(KernelStatus::StalePermit)?;
            match lifecycle.address_space_phase(object)? {
                AddressSpacePhase::Frozen if termination.cause != TerminationCause::StartFailed => {
                    if selected.is_none() {
                        selected = Some((termination, None));
                    }
                }
                AddressSpacePhase::DetachedAwaitingScrub => {
                    if let Some(request) = lifecycle.next_resident_scrub_request(
                        termination.process,
                        termination.exit,
                        resident,
                    )? {
                        if selected.is_none() {
                            selected = Some((termination, Some(request)));
                        }
                    }
                }
                _ => return Err(KernelStatus::WrongState),
            }
        }
        if let Some(mm) = mm {
            let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
            let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
            let memory_control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };
            if boot.progress_pre_ready_mm_import_window(
                ledger,
                lifecycle,
                memory_control,
                resident,
                mm,
            )? {
                return Ok(true);
            }
        }
        let Some((termination, request)) = selected else {
            return Ok(false);
        };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        if let Some(request) = request {
            let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
            match boot.scrub_resident_backing(request)? {
                crate::boot_materializer::BootResidentScrubOutcome::Complete(receipt) => {
                    lifecycle
                        .commit_resident_scrub(
                            termination.process,
                            termination.exit,
                            resident,
                            receipt,
                        )
                        .map_err(|(status, _)| status)?;
                }
                crate::boot_materializer::BootResidentScrubOutcome::Retry(retry) => {
                    if retry.request() != request {
                        return Err(KernelStatus::StalePermit);
                    }
                    return Err(retry.status());
                }
            }
        } else {
            lifecycle.begin_reclaim(termination.process, termination.exit)?;
            let fault = unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) };
            let prepared = lifecycle.prepare_d130_address_space_reclaim(
                termination.process,
                termination.exit,
                fault,
                resident,
            )?;
            lifecycle.commit_d130_address_space_reclaim(prepared, fault, resident)?;
        }
        Ok(true)
    }

    /// Observe the complete canonical root set without resolving recycled lifecycle slots.
    /// A root already completed by its original owner is skipped by later generation cleanup.
    ///
    /// # Safety
    /// The caller owns the idle mutation gate and verified the hardware/current idle tuple.
    pub(crate) unsafe fn generation_root_reclaim_complete(
        target: *mut Self,
    ) -> Result<bool, KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        if ledger.next_pm_terminated_root_d90()?.is_some() {
            return Ok(false);
        }
        let known_mask = ledger
            .known_root_mask()
            .map_err(published_root_closure_status)?;
        Ok(known_mask != 0 && ledger.completed_root_mask()? == known_mask)
    }

    /// Prepare every pending root and ledger completion slot before the first final effect.
    /// Commit in canonical root order under the same gate; PM closes its child permit
    /// observations before child finalization recycles those permits. No per-root progress
    /// phase escapes this activation, and no external operation occurs in the commit tail.
    ///
    /// # Safety
    /// The caller owns the idle mutation gate and verified the hardware/current idle tuple.
    #[inline(never)]
    pub(crate) unsafe fn progress_generation_root_final_release(
        target: *mut Self,
    ) -> Result<bool, KernelStatus> {
        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        let generation = ledger.generation().ok_or(KernelStatus::WrongState)?;
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let active = ledger.phase() == crate::boot_generation_ledger::BootGenerationPhase::Active;
        if !lifecycle.execution_inactive() || (!active && waits.registration_count() != 0) {
            return Err(KernelStatus::WrongState);
        }
        let resident_state = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
        if resident_state.initialized_generation() != Some(generation) {
            return Err(KernelStatus::StalePermit);
        }
        let resident = resident_state.authority_mut()?;
        let fault = unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) };
        let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let memory_control = unsafe { &mut *core::ptr::addr_of_mut!((*target).memory_control) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        if active {
            if ledger.next_unavailable_seed_root_d90()?.is_some() {
                return Err(KernelStatus::WrongState);
            }
        } else if ledger.next_pm_terminated_root_d90()?.is_some() {
            return Err(KernelStatus::WrongState);
        }
        let completed_mask = ledger.completed_root_mask()?;
        let known_mask = ledger
            .known_root_mask()
            .map_err(published_root_closure_status)?;
        let selected_mask = if active {
            ledger.pending_seed_root_reclaim_mask()?
        } else {
            known_mask & !completed_mask
        };
        if selected_mask == 0 {
            return Ok(false);
        }
        let registry_retirement = if active {
            None
        } else {
            boot.prepare_terminal_registry_retirement(ledger, lifecycle, memory_control)?
        };
        // A committed MM import already retired the boot registry. Retain the original
        // ledger activation/termination facts while every root's final plan is prepared;
        // Revoking must survive MM's handle close until the whole wave has acknowledged.
        let control_retirement = if !active && registry_retirement.is_none() {
            let active = ledger
                .retained_mm_memory_control_fact()
                .map_err(published_root_closure_status)?;
            let termination = ledger
                .root_termination_fact(active.start().process)
                .map_err(published_root_closure_status)?
                .ok_or(KernelStatus::WrongState)?;
            if completed_mask & (1u16 << active.root_index()) == 0
                && lifecycle.termination_fact(termination.process)? != termination
            {
                return Err(KernelStatus::StalePermit);
            }
            memory_control.preflight_retire(active, &termination)?;
            Some((active, termination))
        } else {
            None
        };
        let mut router = boot
            .published_final_release_router(objects, memory_control)
            .with_terminal_registry_retirement(registry_retirement.as_ref());
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        enum RootFinalRelease {
            Published(
                PreparedPublishedD90FinalRelease<PRODUCTION_THREAD_SLOTS, MAX_HANDLES_PER_PROCESS>,
                PreparedPublishedRootClosure,
            ),
            Unpublished(
                PreparedUnpublishedRollbackFinalRelease<MAX_LAYOUT_MAPPINGS>,
                BootRootStartPlan,
            ),
        }
        let mut plans: [Option<RootFinalRelease>; MAX_BOOT_ROOTS] = core::array::from_fn(|_| None);
        let count = ledger
            .known_root_mask()
            .map_err(published_root_closure_status)?
            .count_ones() as usize;
        let mut pm_index = None;
        for (index, slot) in plans[..count].iter_mut().enumerate() {
            // Select before resolving a Life slot: independent roots and acknowledged roots
            // remain outside the local wave, including after exact Process/AS slot reuse.
            if selected_mask & (1u16 << index) == 0 {
                continue;
            }
            let receipt = ledger
                .root_materialization_receipt(index)
                .map_err(published_root_closure_status)?;
            if ledger.root_is_pm_or_mm(receipt.process())?.0 {
                if pm_index.replace(index).is_some() {
                    return Err(KernelStatus::StalePermit);
                }
            }
            let termination = ledger
                .root_termination_fact(receipt.process())
                .map_err(published_root_closure_status)?
                .ok_or(KernelStatus::WrongState)?;
            if lifecycle.termination_fact(termination.process)? != termination {
                return Err(KernelStatus::StalePermit);
            }
            *slot = Some(if termination.cause == TerminationCause::StartFailed {
                let root = ledger
                    .root_start_plan_for_unpublished_rollback(index)
                    .map_err(published_root_closure_status)?;
                let rollback = ledger
                    .retained_terminal_root_fault_rollback(root)
                    .map_err(published_root_closure_status)?;
                let prepared = lifecycle.prepare_terminal_boot_root_final_release(
                    root,
                    rollback,
                    resident,
                    ipc.wait_core(),
                )?;
                ledger
                    .preflight_terminal_root_closure(root, termination, rollback)
                    .map_err(published_root_closure_status)?;
                RootFinalRelease::Unpublished(prepared, root)
            } else {
                let prepared = lifecycle.prepare_published_d90_final_release(
                    termination.process,
                    termination.exit,
                    fault,
                    &mut ipc,
                    &mut router,
                    resident,
                )?;
                let root = ledger
                    .preflight_published_root_closure(
                        prepared.process(),
                        prepared.exit(),
                        termination.lifecycle_epoch,
                        prepared.address_space(),
                        prepared.expected_initial_layout_seal_digest(),
                        termination,
                    )
                    .map_err(published_root_closure_status)?;
                if !matches!(&root, PreparedPublishedRootClosure::BootRoot { root_index, .. } if *root_index == index)
                {
                    return Err(KernelStatus::StalePermit);
                }
                RootFinalRelease::Published(prepared, root)
            });
        }
        // Each table was checked individually above. Shared Buffer/Device observations must
        // also fit the total release count across this whole final wave before any effect.
        for entry in plans.iter().flatten() {
            let RootFinalRelease::Published(plan, _) = entry else {
                continue;
            };
            for object in plan.final_objects() {
                if matches!(object.kind, HandleType::Buffer | HandleType::Device) {
                    let references = plans
                        .iter()
                        .flatten()
                        .filter_map(|entry| match entry {
                            RootFinalRelease::Published(other, _) => Some(other),
                            RootFinalRelease::Unpublished(..) => None,
                        })
                        .flat_map(|other| other.final_objects())
                        .filter(|found| *found == object)
                        .count();
                    router.preflight_published_final_release(
                        object,
                        u32::try_from(references).map_err(|_| KernelStatus::ResourceExhausted)?,
                    )?;
                }
            }
        }
        // All fallible preparation is complete. The remaining operations assert the facts
        // owned by these plans and cannot publish a partially completed wave to another caller.
        let pm = pm_index.and_then(|index| plans[index].take());
        for entry in pm.into_iter().chain(plans.into_iter().flatten()) {
            let completion = match entry {
                RootFinalRelease::Published(prepared, root) => {
                    let completion = lifecycle.commit_published_d90_final_release(
                        fault,
                        prepared,
                        &mut ipc,
                        &mut router,
                        resident,
                    );
                    ledger.commit_published_root_completion(root, completion);
                    completion
                }
                RootFinalRelease::Unpublished(prepared, root) => {
                    let completion = lifecycle.commit_unpublished_rollback_final_release(
                        prepared,
                        ipc.wait_core_mut(),
                        resident,
                    );
                    ledger
                        .record_unpublished_root_completion(root, completion)
                        .expect(
                            "the joint preflight fixed the exact terminal root completion slot",
                        );
                    completion
                }
            };
            lifecycle
                .acknowledge_completion(completion.process, completion.exit)
                .expect("the just-published exact tombstone is waiting for its trusted owner ack");
            match completion.address_space_closure.kind() {
                AddressSpaceClosureKind::PublishedD90 => ledger
                    .acknowledge_published_root_completion(completion.process, completion.exit),
                AddressSpaceClosureKind::UnpublishedRollback => ledger
                    .acknowledge_unpublished_root_completion(completion.process, completion.exit),
            }
            .expect("the same gate retained the exact root completion");
        }
        drop(router);
        drop(ipc);
        if active {
            assert_eq!(
                ledger
                    .completed_root_mask()
                    .expect("the same gate committed exact selected root completions and acks")
                    & selected_mask,
                selected_mask
            );
        } else {
            assert!(unsafe { Self::generation_root_reclaim_complete(target) }
                .expect("the same gate committed the exact canonical root completions and acks"));
        }
        if let Some((active, termination)) = control_retirement {
            memory_control.commit_retire(active, &termination);
        }
        if let Some(prepared) = registry_retirement {
            boot.commit_terminal_registry_retirement(prepared);
        }
        Ok(true)
    }

    /// Joint terminal preflight for the formal PM scheduler edge.  The exact current execution,
    /// PM AddressSpace and vHart are derived from lifecycle publication; no caller payload can
    /// select them. The PM composite separately preflights and consumes its future wake batch.
    pub(crate) unsafe fn prepare_formal_pm_terminal_address_space_switch(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
    ) -> Result<PreparedAddressSpaceSwitch, KernelStatus> {
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let current = lifecycle.current_formal_execution()?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let start = lifecycle.start_fact(execution.process())?;
        let address_space = ObjectRef::new(
            HandleType::AddressSpace,
            start.address_space.slot,
            start.address_space.generation,
        )
        .ok_or(KernelStatus::StalePermit)?;
        let virtual_hart = lifecycle.current_formal_virtual_hart(execution)?;
        lifecycle.preflight_address_space_switch(Some(address_space), None, virtual_hart)
    }

    /// An inactive Unhealthy generation must enter terminal progress, even when PM is sleeping.
    /// Healthy generations retain the original resumable-idle timer/source semantics.
    pub(crate) unsafe fn generation_terminal_idle_required(
        target: *mut Self,
    ) -> Result<bool, KernelStatus> {
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        if !lifecycle.execution_inactive() {
            return Err(KernelStatus::WrongState);
        }
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        ledger.preflight_published_health()?;
        Ok(ledger.phase() == crate::boot_generation_ledger::BootGenerationPhase::Unhealthy)
    }

    /// Prepare the original PM barrier from retained generation identity, without manufacturing
    /// CurrentExecution. Only the inactive terminal gate may request this kernel termination.
    ///
    /// # Safety
    /// The caller owns the idle mutation gate and provides disjoint exclusive output storage.
    pub(crate) unsafe fn prepare_inactive_generation_pm_termination_into(
        target: *mut Self,
        output: *mut ProductionPreparedBootPmD90,
    ) -> Result<bool, KernelStatus> {
        if !unsafe { Self::generation_terminal_idle_required(target) }? {
            return Ok(false);
        }
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let Some(pm) = ledger.unhealthy_unterminated_pm()? else {
            return Ok(false);
        };
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let start = lifecycle.start_fact(pm.process())?;
        if ledger.unhealthy_pm_runtime_receipt(start)? != pm {
            return Err(KernelStatus::StalePermit);
        }
        unsafe {
            Self::prepare_production_pm_termination_for_process(
                target,
                pm.process(),
                TerminationCause::Killed,
                TerminationActor::Kernel,
                KernelStatus::ProcessExiting as u64,
                None,
                output,
            )
        }?;
        Ok(true)
    }

    /// Prepare the exact current formal PM D90 transaction directly into source-owned scratch.
    /// The terminal-only ledger projection admits the canonical PM in either Active or Unhealthy
    /// without changing the narrower runtime trap classifier. The caller retains the production
    /// mutation gate while transferring the initialized plan to the idle-stack commit.
    ///
    /// # Safety
    /// `target` must be the uniquely borrowed production aggregate and `output` must be aligned,
    /// writable, exclusively owned storage disjoint from it. The output may be consumed only
    /// after this function succeeds.
    #[allow(clippy::too_many_arguments)]
    unsafe fn prepare_production_pm_termination_for_process(
        target: *mut Self,
        process: ObjectRef,
        cause: TerminationCause,
        actor: TerminationActor,
        status: u64,
        ready_failure_digest: Option<[u8; 32]>,
        output: *mut ProductionPreparedBootPmD90,
    ) -> Result<(), KernelStatus> {
        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let publication_permits =
            unsafe { &mut *core::ptr::addr_of_mut!((*target).publication_permits) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let memory_control = unsafe { &mut *core::ptr::addr_of_mut!((*target).memory_control) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let fault = unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) };
        let resident = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
        let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
        let mut endpoint_authority = EndpointAuthority::new(endpoints, waits);
        unsafe {
            boot.prepare_production_pm_termination_into(
                ledger,
                lifecycle,
                &mut endpoint_authority,
                publication_permits,
                invocations,
                memory_control,
                objects.devices_mut(),
                fault,
                resident,
                process,
                crate::lifecycle::FORMAL_EXIT_OPERATION,
                cause,
                actor,
                status,
                ready_failure_digest,
                output,
            )
        }
        .map_err(map_boot_pm_exit_error)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) unsafe fn prepare_formal_pm_termination_into(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        cause: TerminationCause,
        actor: TerminationActor,
        status: u64,
        ready_failure_digest: Option<[u8; 32]>,
        output: *mut ProductionPreparedBootPmD90,
    ) -> Result<(), KernelStatus> {
        {
            let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
            ledger.preflight_user_execution_admission()?;
            if ledger.pending_source_release().is_some() {
                return Err(KernelStatus::WrongState);
            }
            let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
            lifecycle.validate_current_formal_execution(execution)?;
            let start = *lifecycle.start_fact_ref(execution.process())?;
            let (blueprint, receipt) = ledger.terminal_started_root_runtime_facts(start)?;
            let (is_pm, is_mm) = ledger.root_is_pm_or_mm(start.process)?;
            if !is_pm || is_mm {
                return Err(KernelStatus::OperationDenied);
            }
            if blueprint.root_index != shared::system_boot::C3_PM_ROOT_INDEX
                || receipt.root_index() != shared::system_boot::C3_PM_ROOT_INDEX
                || receipt.process() != execution.process()
                || receipt.thread() != execution.thread()
            {
                return Err(KernelStatus::StalePermit);
            }
        }

        unsafe {
            Self::prepare_production_pm_termination_for_process(
                target,
                execution.process(),
                cause,
                actor,
                status,
                ready_failure_digest,
                output,
            )
        }
    }

    /// Prepare PM D90 for a terminal fault reply delivered by the Ready MM pager. The pager's
    /// current execution is MM; the target PM identity comes only from the authenticated fault
    /// context and the active generation/lifecycle facts. This method performs no commit or
    /// callback and leaves the scheduler current tuple untouched.
    #[cfg(target_arch = "riscv64")]
    #[allow(clippy::too_many_arguments)]
    pub(crate) unsafe fn prepare_formal_fault_pm_termination_into(
        target: *mut Self,
        pager_execution: &FormalFirstVuExecution,
        fault_context: &crate::fault::FaultContext,
        status: u64,
        output: *mut ProductionPreparedBootPmD90,
    ) -> Result<(), KernelStatus> {
        let (current, is_mm) = unsafe { Self::validate_formal_current_active_root_trap(target) }?;
        if !is_mm
            || current.process() != pager_execution.process()
            || current.thread() != pager_execution.thread()
            || current.frame() != pager_execution.frame()
            || current.address_space_satp() != pager_execution.address_space_satp()
            || current.kernel_stack_top() != pager_execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        ledger.preflight_user_execution_admission()?;
        if ledger.pending_source_release().is_some() {
            return Err(KernelStatus::WrongState);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let target_start = lifecycle.start_fact(fault_context.process)?;
        if fault_context.thread != target_start.thread
            || fault_context.address_space != target_start.address_space
            || fault_context.lifecycle_epoch != target_start.lifecycle_epoch
            || fault_context.origin
                != (crate::fault::FaultOrigin {
                    subject: target_start.context.subject,
                    workspace: target_start.context.workspace.workspace,
                    package_instance: target_start.context.package_instance,
                })
            || target_start.context.process != fault_context.process
            || target_start.process != fault_context.process
        {
            return Err(KernelStatus::StalePermit);
        }
        let (is_pm, is_mm_target) = ledger.root_is_pm_or_mm(target_start.process)?;
        if !is_pm || is_mm_target {
            return Err(KernelStatus::OperationDenied);
        }
        let now = unsafe { Self::formal_boot_now(target) }?;
        let endpoints = EndpointAuthority::new(
            unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) },
            unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) },
        );
        let ready = crate::boot_runtime::authorize_ready_boot_pager_binding(
            ledger,
            lifecycle,
            unsafe { &*core::ptr::addr_of!((*target).memory_control) },
            &endpoints,
            target_start,
            now,
        )?;
        if ready.binding().pager != pager_execution.process() {
            return Err(KernelStatus::StalePermit);
        }
        let fault = unsafe { &*core::ptr::addr_of!((*target).fault) };
        let authenticated = fault.authenticated_reply_context(
            ready.binding().pager,
            ready.binding().endpoint,
            fault_context.reply,
            fault_context.mapping_epoch,
        )?;
        if authenticated != *fault_context {
            return Err(KernelStatus::StalePermit);
        }
        unsafe {
            Self::prepare_production_pm_termination_for_process(
                target,
                target_start.process,
                TerminationCause::Fault,
                TerminationActor::Kernel,
                status,
                None,
                output,
            )
        }
    }

    /// Consume a successful formal PM preparation after the scheduler has switched to idle.
    /// Every fallible authority lookup was completed by the source-stack prepare under the same
    /// production mutation gate.
    ///
    /// # Safety
    /// `prepared` must point to the initialized, exclusively owned output from the matching
    /// prepare on this aggregate, with no intervening authority mutation.
    pub(crate) unsafe fn commit_prevalidated_formal_pm_termination_in_place(
        target: *mut Self,
        prepared: *mut ProductionPreparedBootPmD90,
    ) -> BootGenerationWaitCommit<TerminationFact, PRODUCTION_THREAD_SLOTS> {
        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let publication_permits =
            unsafe { &mut *core::ptr::addr_of_mut!((*target).publication_permits) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let memory_control = unsafe { &mut *core::ptr::addr_of_mut!((*target).memory_control) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let fault = unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) };
        let resident = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
        let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
        let mut endpoint_authority = EndpointAuthority::new(endpoints, waits);
        unsafe {
            boot.commit_production_pm_termination_in_place(
                ledger,
                lifecycle,
                &mut endpoint_authority,
                publication_permits,
                invocations,
                memory_control,
                objects.devices_mut(),
                fault,
                resident,
                prepared,
            )
        }
    }

    /// Read-only admission for the canonical pre-Ready PM `BootRootReadyFailed` form.  The
    /// materializer must still be exactly `PmStarted`; a Ready PM or any other generation shape
    /// cannot be downgraded into this initialization-failure transaction.
    pub(crate) unsafe fn validate_formal_pm_ready_failed(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
    ) -> Result<(), KernelStatus> {
        let current = unsafe { Self::validate_formal_current_pm_trap(target) }?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let health = ledger.health().ok_or(KernelStatus::WrongState)?;
        let pm_bit = 1u16 << shared::system_boot::C3_PM_ROOT_INDEX;
        let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
        if health.started_mask != pm_bit
            || health.ready_mask != 0
            || health.unhealthy.is_some()
            || ledger.pending_source_release().is_some()
            || !boot.pm_started()
        {
            return Err(KernelStatus::WrongState);
        }
        Ok(())
    }

    /// Reconstruct the exact current SYSTEM MM execution from kernel publication, generation
    /// receipts, and the pre-Ready resource gate. This never consults PM identity or a legacy
    /// process table; a drifted/foreign current tuple fails closed.
    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn validate_formal_current_mm_trap(
        target: *mut Self,
    ) -> Result<FormalFirstVuExecution, KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
        let health = ledger.health().ok_or(KernelStatus::WrongState)?;
        let pm_bit = 1u16 << shared::system_boot::C3_PM_ROOT_INDEX;
        let mm_bit = 1u16 << shared::system_boot::C3_MM_ROOT_INDEX;
        if ledger.phase() != BootGenerationPhase::Active
            || health.started_mask != pm_bit | mm_bit
            || health.ready_mask != pm_bit
            || health.unhealthy.is_some()
            || ledger.pending_source_release().is_some()
            || !boot.mm_started()
            || boot.handoff_phase() != crate::boot_memory_handoff::BootMemoryHandoffPhase::Armed
        {
            return Err(KernelStatus::WrongState);
        }
        let memory_control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };
        if memory_control.phase() != crate::memory_control::MemoryControlPhase::Prepared {
            return Err(KernelStatus::WrongState);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let execution = lifecycle.current_formal_execution()?;
        let start = lifecycle.start_fact(execution.process())?;
        let (blueprint, receipt) = ledger.active_pre_ready_root_runtime_facts(start)?;
        if receipt.root_index() != shared::system_boot::C3_MM_ROOT_INDEX
            || blueprint.root_index != shared::system_boot::C3_MM_ROOT_INDEX
            || blueprint.role != receipt.role()
            || receipt.role().raw()
                != shared::system_boot::C3_ROOT_ROLE_IDS
                    [shared::system_boot::C3_MM_ROOT_INDEX as usize]
            || receipt.process() != start.process
            || receipt.thread() != start.thread
            || receipt.address_space() != start.address_space
            || receipt.expected_context() != start.context
            || receipt.prepared_lifecycle_epoch() != start.lifecycle_epoch
            || receipt.launch_operation() != start.launch
            || receipt.final_layout_digest() != start.initial_layout_seal_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(execution)
    }

    /// Validate one exact current started BootRoot without applying the PM exclusion used by the
    /// generic active-root classifier. This is the common provenance gate for any Running started
    /// root that wants to reuse root-generic formal scheduler machinery.
    #[cfg(any(test, target_arch = "riscv64"))]
    unsafe fn validate_formal_current_started_root_trap(
        target: *mut Self,
    ) -> Result<(FormalFirstVuExecution, BootRootMaterializationReceipt), KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let generation = ledger.active_runtime_generation()?;
        let health = ledger.health().ok_or(KernelStatus::WrongState)?;
        if health.unhealthy.is_some() || ledger.pending_source_release().is_some() {
            return Err(KernelStatus::WrongState);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let execution = lifecycle.current_formal_execution()?;
        let start = lifecycle.start_fact(execution.process())?;
        let (blueprint, receipt) = ledger.active_started_root_runtime_facts(start)?;
        if receipt.generation() != generation
            || blueprint.root_index != receipt.root_index()
            || blueprint.role != receipt.role()
            || receipt.process() != start.process
            || receipt.thread() != start.thread
            || receipt.address_space() != start.address_space
            || receipt.expected_context() != start.context
            || receipt.prepared_lifecycle_epoch() != start.lifecycle_epoch
            || receipt.launch_operation() != start.launch
            || receipt.final_layout_digest() != start.initial_layout_seal_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        let _ = lifecycle.current_formal_virtual_hart(&execution)?;
        Ok((execution, receipt))
    }

    #[cfg(any(test, target_arch = "riscv64"))]
    fn classify_formal_active_started_root(
        receipt: BootRootMaterializationReceipt,
    ) -> Result<bool, KernelStatus> {
        if receipt.root_index() == shared::system_boot::C3_PM_ROOT_INDEX {
            return Err(KernelStatus::StalePermit);
        }
        Ok(receipt.root_index() == shared::system_boot::C3_MM_ROOT_INDEX)
    }

    /// Validate an active BootRoot current not admitted by the narrow PM/MM classifiers. The
    /// returned bit identifies MM after its post-MM shape has acquired later-root mask bits.
    /// MM retains its complete Ready/handoff/control and PM barrier proof after seed D90;
    /// ordinary roots keep the generic started-root identity used by their runtime routes.
    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn validate_formal_current_active_root_trap(
        target: *mut Self,
    ) -> Result<(FormalFirstVuExecution, bool), KernelStatus> {
        let (execution, receipt) =
            unsafe { Self::validate_formal_current_started_root_trap(target) }?;
        let is_mm = Self::classify_formal_active_started_root(receipt)?;
        if is_mm {
            unsafe { Self::validate_formal_terminal_source(target, &execution, true) }?;
        }
        Ok((execution, is_mm))
    }

    /// Terminal-only current-root validator. Unlike the ordinary capability/IPC validator this
    /// admits an already-Unhealthy generation so the next started ordinary root can publish its
    /// own D90 fact. It never downgrades PM/MM and it requires the current root's termination
    /// fact to be absent; all nonterminal routes continue using the Active-only validator above.
    #[cfg(any(test, target_arch = "riscv64"))]
    fn validate_formal_terminal_published_started_root(
        ledger: &BootGenerationLedger,
        start: StartFact,
    ) -> Result<BootRootMaterializationReceipt, KernelStatus> {
        let (_, receipt) = ledger.terminal_started_root_runtime_facts(start)?;
        Ok(receipt)
    }

    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn validate_formal_current_terminal_root_trap(
        target: *mut Self,
    ) -> Result<(FormalFirstVuExecution, BootRootMaterializationReceipt), KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        ledger.preflight_user_execution_admission()?;
        if !matches!(
            ledger.phase(),
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ) {
            return Err(KernelStatus::WrongState);
        }
        let health = ledger.health().ok_or(KernelStatus::WrongState)?;
        if health.started_mask == 0 || ledger.pending_source_release().is_some() {
            return Err(KernelStatus::WrongState);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let execution = lifecycle.current_formal_execution()?;
        let start = lifecycle.start_fact(execution.process())?;
        if start.process != execution.process()
            || start.thread != execution.thread()
            || start.address_space.generation == 0
        {
            return Err(KernelStatus::StalePermit);
        }
        let receipt = Self::validate_formal_terminal_published_started_root(ledger, start)?;
        let (is_pm, is_mm) = ledger.root_is_pm_or_mm(execution.process())?;
        if is_pm || is_mm {
            return Err(KernelStatus::OperationDenied);
        }
        Ok((execution, receipt))
    }

    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn validate_formal_current_terminal_root_trap_against(
        target: *mut Self,
        expected: &FormalFirstVuExecution,
    ) -> Result<(), KernelStatus> {
        unsafe { Self::validate_formal_terminal_source(target, expected, false) }
    }

    /// A still-live Ready MM may observe another root's loss before PM closes user execution.
    /// This grants only the terminal dispatcher route; the original Ready-MM proof still
    /// checks current execution, canonical StartFact, Committed handoff and Active control.
    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn validate_formal_unhealthy_mm_trap(
        target: *mut Self,
    ) -> Result<FormalFirstVuExecution, KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        if ledger.phase() != BootGenerationPhase::Unhealthy {
            return Err(KernelStatus::WrongState);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let execution = lifecycle.current_formal_execution()?;
        unsafe { Self::validate_formal_terminal_source(target, &execution, true) }?;
        Ok(execution)
    }

    /// Common current proof; MM additionally retains its Ready control/handoff admission.
    /// The selector is supplied by the kernel's typed D90 path, never by the user request.
    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn validate_formal_terminal_source(
        target: *mut Self,
        expected: &FormalFirstVuExecution,
        mm: bool,
    ) -> Result<(), KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        ledger.preflight_user_execution_admission()?;
        if !matches!(
            ledger.phase(),
            BootGenerationPhase::Active | BootGenerationPhase::Unhealthy
        ) {
            return Err(KernelStatus::WrongState);
        }
        let health = ledger.health().ok_or(KernelStatus::WrongState)?;
        if health.started_mask == 0 || ledger.pending_source_release().is_some() {
            return Err(KernelStatus::WrongState);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        lifecycle.validate_current_formal_execution(expected)?;
        let start = lifecycle.start_fact_ref(expected.process())?;
        if start.thread != expected.thread() || start.address_space.generation == 0 {
            return Err(KernelStatus::StalePermit);
        }
        ledger.validate_terminal_started_root_runtime_facts(start)?;
        let (is_pm, is_mm) = ledger.root_is_pm_or_mm(expected.process())?;
        if is_pm || is_mm != mm {
            return Err(KernelStatus::OperationDenied);
        }
        if mm {
            let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
            let control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };
            if health.ready_mask & (1 << shared::system_boot::C3_MM_ROOT_INDEX) == 0
                || boot.handoff_phase()
                    != crate::boot_memory_handoff::BootMemoryHandoffPhase::Committed
                || control.phase() != crate::memory_control::MemoryControlPhase::Active
            {
                return Err(KernelStatus::WrongState);
            }
        }
        Ok(())
    }

    /// Pre-Ready MM retains the original narrow Armed/Prepared admission; no Ready fact is
    /// synthesized. Both reads occur under the same mutation gate before the D90 commit.
    #[cfg(any(test, target_arch = "riscv64"))]
    unsafe fn validate_formal_pre_ready_mm_terminal_source(
        target: *mut Self,
        expected: &FormalFirstVuExecution,
    ) -> Result<(), KernelStatus> {
        unsafe { Self::validate_formal_current_mm_trap(target) }?;
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        lifecycle.validate_current_formal_execution(expected)
    }

    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn validate_formal_root_terminal_current(
        target: *mut Self,
        expected: &FormalFirstVuExecution,
        prepared: &PreparedGenerationRootD90,
    ) -> Result<(), KernelStatus> {
        if prepared.root_plan().root().process() != expected.process() {
            return Err(KernelStatus::StalePermit);
        }
        match prepared {
            PreparedGenerationRootD90::Mm(plan) if plan.is_pre_ready() => unsafe {
                Self::validate_formal_pre_ready_mm_terminal_source(target, expected)
            },
            _ => unsafe {
                Self::validate_formal_terminal_source(
                    target,
                    expected,
                    matches!(prepared, PreparedGenerationRootD90::Mm(_)),
                )
            },
        }
    }

    /// A current Ready-MM fault uses the original MM D90 transaction, including control revoke.
    /// Armed/pre-Ready MM is deliberately rejected by the source gate.
    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn prepare_formal_ready_mm_synchronous_fatal(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        code: u64,
    ) -> Result<PreparedGenerationRootD90, KernelStatus> {
        if code == 8 || code & (1u64 << 63) != 0 {
            return Err(KernelStatus::OperationDenied);
        }
        unsafe { Self::validate_formal_terminal_source(target, execution, true) }?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
        let control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };
        let fault = unsafe { &*core::ptr::addr_of!((*target).fault) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let endpoints = EndpointAuthority::new(endpoints, waits);
        crate::boot_start::prepare_boot_mm_exit_d90(
            ledger,
            lifecycle,
            control,
            boot.handoff_authority(),
            &endpoints,
            fault,
            execution.process(),
            crate::lifecycle::FORMAL_EXIT_OPERATION,
            TerminationCause::Fault,
            TerminationActor::Kernel,
            code,
        )
        .map(PreparedGenerationRootD90::Mm)
        .map_err(map_boot_root_exit_error)
    }

    /// Before-first-Ready MM fault: preserve Armed handoff and Prepared control for typed reclaim.
    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn prepare_formal_pre_ready_mm_synchronous_fatal(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        code: u64,
    ) -> Result<PreparedGenerationRootD90, KernelStatus> {
        if code == 8 || code & (1u64 << 63) != 0 {
            return Err(KernelStatus::OperationDenied);
        }
        unsafe { Self::validate_formal_pre_ready_mm_terminal_source(target, execution) }?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
        let control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };
        let fault = unsafe { &*core::ptr::addr_of!((*target).fault) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let endpoints = EndpointAuthority::new(endpoints, waits);
        crate::boot_start::prepare_pre_ready_boot_mm_exit_d90(
            ledger,
            lifecycle,
            control,
            boot.handoff_authority(),
            &endpoints,
            fault,
            execution.process(),
            crate::lifecycle::FORMAL_EXIT_OPERATION,
            TerminationCause::Fault,
            TerminationActor::Kernel,
            code,
        )
        .map(PreparedGenerationRootD90::Mm)
        .map_err(map_boot_root_exit_error)
    }

    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn revalidate_formal_root_d90(
        target: *mut Self,
        prepared: &PreparedGenerationRootD90,
    ) -> Result<(), KernelStatus> {
        match prepared {
            PreparedGenerationRootD90::Ordinary(plan) => unsafe {
                Self::revalidate_formal_ordinary_boot_root_d90(target, plan)
            },
            PreparedGenerationRootD90::Mm(plan) => {
                let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
                let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
                let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
                let control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };
                let fault = unsafe { &*core::ptr::addr_of!((*target).fault) };
                let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
                let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
                let endpoints = EndpointAuthority::new(endpoints, waits);
                crate::boot_start::revalidate_boot_mm_d90(
                    ledger,
                    lifecycle,
                    control,
                    boot.handoff_authority(),
                    &endpoints,
                    fault,
                    plan,
                )
                .map_err(map_boot_root_exit_error)
            }
        }
    }

    /// Consume the exact source-stack proof after the idle-stack switch, without moving it.
    /// # Safety
    /// The initialized exclusive plan was revalidated under the same mutation gate and is
    /// consumed once. Its containing scratch must be cleared without dropping the moved fields.
    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn commit_prevalidated_formal_root_d90_in_place(
        target: *mut Self,
        prepared: *mut PreparedGenerationRootD90,
    ) {
        match unsafe { &mut *prepared } {
            PreparedGenerationRootD90::Ordinary(plan) => unsafe {
                Self::commit_prevalidated_formal_ordinary_boot_root_d90_in_place(target, plan)
            },
            PreparedGenerationRootD90::Mm(plan) => {
                let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
                let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
                let control = unsafe { &mut *core::ptr::addr_of_mut!((*target).memory_control) };
                let fault = unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) };
                let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
                let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
                let mut endpoints = EndpointAuthority::new(endpoints, waits);
                unsafe {
                    crate::boot_start::commit_prevalidated_boot_mm_d90_in_place(
                        ledger,
                        lifecycle,
                        control,
                        &mut endpoints,
                        fault,
                        plan,
                    );
                }
            }
        }
    }

    /// Prepare ordinary ProcessExitDeclare with all identity/cause/actor fields fixed by the
    /// kernel. The caller contributes only the exact current execution and status evidence.
    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn prepare_formal_ordinary_process_exit_declare(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        status: u64,
    ) -> Result<ProductionPreparedBootRootD90, KernelStatus> {
        let (current, _) = unsafe { Self::validate_formal_current_terminal_root_trap(target) }?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let fault = unsafe { &*core::ptr::addr_of!((*target).fault) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let endpoint_authority = EndpointAuthority::new(endpoints, waits);
        prepare_ordinary_boot_root_exit_d90(
            ledger,
            lifecycle,
            &endpoint_authority,
            fault,
            current.process(),
            crate::lifecycle::FORMAL_EXIT_OPERATION,
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            status,
        )
        .map_err(map_boot_root_exit_error)
    }

    /// Prepare ordinary ReadyFailed with the canonical InitializationFailed/ProcessSelf shape.
    /// The digest is part of the typed admission and must be nonzero.
    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn prepare_formal_ordinary_ready_failed(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        status: u32,
        failure_digest: [u8; 32],
    ) -> Result<ProductionPreparedBootRootD90, KernelStatus> {
        let (current, _) = unsafe { Self::validate_formal_current_terminal_root_trap(target) }?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let fault = unsafe { &*core::ptr::addr_of!((*target).fault) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let endpoint_authority = EndpointAuthority::new(endpoints, waits);
        let exit = crate::lifecycle::FORMAL_EXIT_OPERATION;
        prepare_ordinary_boot_root_ready_failed_d90(
            ledger,
            lifecycle,
            &endpoint_authority,
            fault,
            current.process(),
            exit,
            status,
            failure_digest,
        )
        .map_err(map_boot_root_exit_error)
    }

    /// Prepare ordinary synchronous fatal loss. The hardware cause is accepted only when it is
    /// neither the user-ecall code nor an interrupt-marked scause.
    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn prepare_formal_ordinary_synchronous_fatal(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        synchronous_code: u64,
    ) -> Result<ProductionPreparedBootRootD90, KernelStatus> {
        if synchronous_code == 8 || synchronous_code & (1u64 << 63) != 0 {
            return Err(KernelStatus::OperationDenied);
        }
        let (current, _) = unsafe { Self::validate_formal_current_terminal_root_trap(target) }?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let fault = unsafe { &*core::ptr::addr_of!((*target).fault) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let endpoint_authority = EndpointAuthority::new(endpoints, waits);
        prepare_ordinary_boot_root_exit_d90(
            ledger,
            lifecycle,
            &endpoint_authority,
            fault,
            current.process(),
            crate::lifecycle::FORMAL_EXIT_OPERATION,
            TerminationCause::Fault,
            TerminationActor::Kernel,
            synchronous_code,
        )
        .map_err(map_boot_root_exit_error)
    }

    /// Final read-only gate for the exact ordinary D90 token.
    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn revalidate_formal_ordinary_boot_root_d90(
        target: *mut Self,
        prepared: &ProductionPreparedBootRootD90,
    ) -> Result<(), KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let fault = unsafe { &*core::ptr::addr_of!((*target).fault) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let endpoint_authority = EndpointAuthority::new(endpoints, waits);
        revalidate_ordinary_boot_root_d90(ledger, lifecycle, &endpoint_authority, fault, prepared)
            .map_err(map_boot_root_exit_error)
    }

    /// Mechanical ordinary D90 commit. All fallible checks must have completed in the final
    /// gate; this function performs no lookup or Result-producing operation.
    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn commit_prevalidated_formal_ordinary_boot_root_d90(
        target: *mut Self,
        prepared: ProductionPreparedBootRootD90,
    ) -> BootGenerationWaitCommit<TerminationFact, PRODUCTION_THREAD_SLOTS> {
        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let fault = unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) };
        let mut endpoint_authority = EndpointAuthority::new(endpoints, waits);
        commit_prevalidated_ordinary_boot_root_d90(
            ledger,
            lifecycle,
            &mut endpoint_authority,
            fault,
            prepared,
        )
    }

    /// Consume the formal ordinary D90 plan directly from its terminal scratch slot.  This
    /// continuation is entered only after the assembly stack switch and performs no fallible
    /// observation or result construction.
    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn commit_prevalidated_formal_ordinary_boot_root_d90_in_place(
        target: *mut Self,
        prepared: *mut ProductionPreparedBootRootD90,
    ) {
        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let fault = unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) };
        let mut endpoint_authority = EndpointAuthority::new(endpoints, waits);
        unsafe {
            crate::boot_start::commit_prevalidated_ordinary_boot_root_d90_in_place(
                ledger,
                lifecycle,
                &mut endpoint_authority,
                fault,
                prepared,
            );
        }
    }

    /// Read-only scheduler filter. Publication first proves its candidate tuple; Lifecycle and
    /// the ledger then bind the exact StartFact and current or prospective failure closure.
    #[cfg(any(test, feature = "formal-c3", feature = "formal-m1"))]
    pub(crate) unsafe fn formal_scheduler_target_available(
        target: *mut Self,
        process: ObjectRef,
        thread: ObjectRef,
        prospective_loss: Option<&BootRootStartPlan>,
        observed_generation: Option<BootGenerationId>,
    ) -> Result<bool, KernelStatus> {
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let start = lifecycle.start_fact_ref(process)?;
        if start.thread != thread {
            return Err(KernelStatus::StalePermit);
        }
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        match observed_generation {
            Some(generation) => ledger.started_root_execution_available_after_health_preflight(
                generation,
                start,
                prospective_loss,
            ),
            None => ledger.preflight_started_root_execution_availability(start, prospective_loss),
        }
    }

    /// Last-gate VM proof for the formal ordinary terminal publication. The publication token
    /// has already fixed either the exact successor tuple or the idle SATP; this method only
    /// reserves the corresponding lifecycle AddressSpace switch and does no scheduler lookup.
    #[cfg(any(test, feature = "formal-c3", feature = "formal-m1"))]
    pub(crate) unsafe fn prepare_formal_ordinary_terminal_address_space_into(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        publication: &crate::formal_runtime::PreparedFormalTerminalPublication,
        prospective_loss: &BootRootStartPlan,
        output: *mut crate::formal_runtime::PreparedFormalOrdinaryTerminalAddressSpace,
    ) -> Result<(), KernelStatus> {
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        ledger.preflight_user_execution_admission()?;
        let source_start = lifecycle.start_fact_ref(execution.process())?;
        if source_start.thread != execution.thread() || source_start.address_space.generation == 0 {
            return Err(KernelStatus::StalePermit);
        }
        let source_space = ObjectRef::new(
            HandleType::AddressSpace,
            source_start.address_space.slot,
            source_start.address_space.generation,
        )
        .ok_or(KernelStatus::StalePermit)?;
        let virtual_hart = lifecycle.current_formal_virtual_hart(execution)?;
        let (target_space, target_satp, expected_switch_satp) = match publication.successor_target()
        {
            Some((process, thread, target_satp)) => {
                if process == execution.process()
                    || target_satp == 0
                    || target_satp == execution.address_space_satp()
                {
                    return Err(KernelStatus::StalePermit);
                }
                let target_start = lifecycle.start_fact_ref(process)?;
                if target_start.thread != thread
                    || target_start.process != process
                    || target_start.address_space.generation == 0
                {
                    return Err(KernelStatus::StalePermit);
                }
                if !ledger.preflight_started_root_execution_availability(
                    target_start,
                    Some(prospective_loss),
                )? {
                    return Err(KernelStatus::OperationDenied);
                }
                let target_space = ObjectRef::new(
                    HandleType::AddressSpace,
                    target_start.address_space.slot,
                    target_start.address_space.generation,
                )
                .ok_or(KernelStatus::StalePermit)?;
                if target_space == source_space {
                    return Err(KernelStatus::StalePermit);
                }
                (Some(target_space), target_satp, Some(target_satp))
            }
            None => {
                let target_satp = publication
                    .resumable_idle_satp()
                    .ok_or(KernelStatus::StalePermit)?;
                if target_satp == 0 || target_satp == execution.address_space_satp() {
                    return Err(KernelStatus::OperationDenied);
                }
                (None, target_satp, None)
            }
        };
        let switch_output = unsafe {
            crate::formal_runtime::PreparedFormalOrdinaryTerminalAddressSpace::address_space_slot(
                output,
            )
        };
        unsafe {
            lifecycle.preflight_address_space_switch_into(
                Some(source_space),
                target_space,
                virtual_hart,
                expected_switch_satp,
                switch_output,
            )?;
            crate::formal_runtime::PreparedFormalOrdinaryTerminalAddressSpace::write_exact_hardware_target_satp(
                output,
                target_satp,
            );
        }
        Ok(())
    }

    /// Derive the sole MM-Ready scheduler target without accepting any identity from the trap.
    ///
    /// This is intentionally separate from publication's Waiting-token preflight: lifecycle owns
    /// the receipt/AddressSpace facts while publication owns the kernel-held `WaitId`.  Both are
    /// read-only and the formal trap's single mutation gate keeps their observations coherent
    /// until the Ready composite begins its first irreversible window effect.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_mm_ready_target(
        target: *mut Self,
        current_mm: &FormalFirstVuExecution,
    ) -> Result<PreparedFormalMmReadyTarget, KernelStatus> {
        let current = unsafe { Self::validate_formal_current_mm_trap(target) }?;
        if current.process() != current_mm.process()
            || current.thread() != current_mm.thread()
            || current.address_space_satp() != current_mm.address_space_satp()
            || current.frame() != current_mm.frame()
            || current.kernel_stack_top() != current_mm.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let pm_receipt = ledger
            .root_materialization_receipt(shared::system_boot::C3_PM_ROOT_INDEX as usize)
            .map_err(|_| KernelStatus::StalePermit)?;
        if pm_receipt.root_index() != shared::system_boot::C3_PM_ROOT_INDEX {
            return Err(KernelStatus::StalePermit);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let pm_start = lifecycle.start_fact(pm_receipt.process())?;
        let (pm_blueprint, checked_receipt) = ledger.active_started_root_runtime_facts(pm_start)?;
        if checked_receipt != pm_receipt
            || pm_blueprint.root_index != shared::system_boot::C3_PM_ROOT_INDEX
            || pm_receipt.process() != pm_start.process
            || pm_receipt.thread() != pm_start.thread
            || pm_receipt.address_space() != pm_start.address_space
            || pm_receipt.expected_context() != pm_start.context
            || pm_receipt.prepared_lifecycle_epoch() != pm_start.lifecycle_epoch
            || pm_receipt.launch_operation() != pm_start.launch
            || pm_receipt.final_layout_digest() != pm_start.initial_layout_seal_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        let mm_start = lifecycle.start_fact(current.process())?;
        if mm_start.thread != current.thread() {
            return Err(KernelStatus::StalePermit);
        }
        let mm_space = ObjectRef::new(
            HandleType::AddressSpace,
            mm_start.address_space.slot,
            mm_start.address_space.generation,
        )
        .ok_or(KernelStatus::StalePermit)?;
        let pm_space = ObjectRef::new(
            HandleType::AddressSpace,
            pm_start.address_space.slot,
            pm_start.address_space.generation,
        )
        .ok_or(KernelStatus::StalePermit)?;
        let virtual_hart = lifecycle.current_formal_virtual_hart(&current)?;
        let address_space = lifecycle.preflight_address_space_switch(
            Some(mm_space),
            Some(pm_space),
            virtual_hart,
        )?;
        if address_space.target_satp() == Some(current.address_space_satp()) {
            return Err(KernelStatus::StalePermit);
        }
        Ok(PreparedFormalMmReadyTarget {
            pm_start,
            address_space,
        })
    }

    /// Joint active-generation preflight for the generic formal Yield edge.  The publication
    /// token names only the B1-selected target; process/thread roots, generation, AddressSpace
    /// and vHart are all re-derived here from lifecycle and the materialization ledger.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_active_yield(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        target_process: ObjectRef,
        target_thread: ObjectRef,
        target_satp: usize,
    ) -> Result<PreparedFormalActiveYield, KernelStatus> {
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let current = lifecycle.current_formal_execution()?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let generation = ledger.active_runtime_generation()?;

        let validate_root = |start: StartFact| -> Result<(), KernelStatus> {
            let (blueprint, receipt) = ledger.active_started_root_runtime_facts(start)?;
            let subject_generation = match start.context.subject {
                ExecutionSubject::BootRoot { generation, .. } => generation,
                ExecutionSubject::User(_) | ExecutionSubject::System { .. } => {
                    return Err(KernelStatus::StalePermit);
                }
            };
            if subject_generation != generation
                || receipt.generation() != generation
                || blueprint.root_index != receipt.root_index()
                || blueprint.role != receipt.role()
                || receipt.process() != start.process
                || receipt.thread() != start.thread
                || receipt.address_space() != start.address_space
                || receipt.expected_context() != start.context
                || receipt.prepared_lifecycle_epoch() != start.lifecycle_epoch
                || receipt.launch_operation() != start.launch
                || receipt.final_layout_digest() != start.initial_layout_seal_digest
            {
                return Err(KernelStatus::StalePermit);
            }
            Ok(())
        };

        let source_start = lifecycle.start_fact(execution.process())?;
        if source_start.thread != execution.thread()
            || source_start.process != execution.process()
            || source_start.address_space.generation == 0
        {
            return Err(KernelStatus::StalePermit);
        }
        validate_root(source_start)?;

        let target_start = lifecycle.start_fact(target_process)?;
        if target_start.process != target_process
            || target_start.thread != target_thread
            || target_start.address_space.generation == 0
        {
            return Err(KernelStatus::StalePermit);
        }
        validate_root(target_start)?;

        let source_space = ObjectRef::new(
            HandleType::AddressSpace,
            source_start.address_space.slot,
            source_start.address_space.generation,
        )
        .ok_or(KernelStatus::StalePermit)?;
        let target_space = ObjectRef::new(
            HandleType::AddressSpace,
            target_start.address_space.slot,
            target_start.address_space.generation,
        )
        .ok_or(KernelStatus::StalePermit)?;
        if target_satp == 0
            || (source_space == target_space && target_satp != execution.address_space_satp())
        {
            return Err(KernelStatus::StalePermit);
        }
        let virtual_hart = lifecycle.current_formal_virtual_hart(execution)?;
        let address_space = lifecycle.preflight_address_space_switch(
            Some(source_space),
            Some(target_space),
            virtual_hart,
        )?;
        if address_space.target_satp() != Some(target_satp)
            || address_space.target_satp() == Some(0)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(PreparedFormalActiveYield {
            address_space,
            source_satp: execution.address_space_satp(),
            target_satp,
        })
    }

    /// Derive the lifecycle/VM half of an active wait switch from the B1-selected target.  The
    /// waited permit/endpoint is deliberately absent from this helper: its target identity is
    /// bound only after the independent publication Ready scan has produced the same process,
    /// thread and satp.
    #[cfg(target_arch = "riscv64")]
    unsafe fn preflight_formal_active_wait_target(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        target_process: ObjectRef,
        target_thread: ObjectRef,
        target_satp: usize,
    ) -> Result<(StartFact, PreparedAddressSpaceSwitch), KernelStatus> {
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let current = lifecycle.current_formal_execution()?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let generation = ledger.active_runtime_generation()?;
        let validate_root = |start: StartFact| -> Result<(), KernelStatus> {
            let (blueprint, receipt) = ledger.active_started_root_runtime_facts(start)?;
            let subject_generation = match start.context.subject {
                ExecutionSubject::BootRoot { generation, .. } => generation,
                ExecutionSubject::User(_) | ExecutionSubject::System { .. } => {
                    return Err(KernelStatus::StalePermit);
                }
            };
            if subject_generation != generation
                || receipt.generation() != generation
                || blueprint.root_index != receipt.root_index()
                || blueprint.role != receipt.role()
                || receipt.process() != start.process
                || receipt.thread() != start.thread
                || receipt.address_space() != start.address_space
                || receipt.expected_context() != start.context
                || receipt.prepared_lifecycle_epoch() != start.lifecycle_epoch
                || receipt.launch_operation() != start.launch
                || receipt.final_layout_digest() != start.initial_layout_seal_digest
            {
                return Err(KernelStatus::StalePermit);
            }
            Ok(())
        };
        let source_start = lifecycle.start_fact(execution.process())?;
        if source_start.process != execution.process()
            || source_start.thread != execution.thread()
            || source_start.address_space.generation == 0
        {
            return Err(KernelStatus::StalePermit);
        }
        validate_root(source_start)?;
        let target_start = lifecycle.start_fact(target_process)?;
        if target_start.process != target_process
            || target_start.thread != target_thread
            || target_start.address_space.generation == 0
        {
            return Err(KernelStatus::StalePermit);
        }
        validate_root(target_start)?;
        let source_space = ObjectRef::new(
            HandleType::AddressSpace,
            source_start.address_space.slot,
            source_start.address_space.generation,
        )
        .ok_or(KernelStatus::StalePermit)?;
        let target_space = ObjectRef::new(
            HandleType::AddressSpace,
            target_start.address_space.slot,
            target_start.address_space.generation,
        )
        .ok_or(KernelStatus::StalePermit)?;
        if target_satp == 0
            || target_satp == execution.address_space_satp()
            || source_space == target_space
        {
            return Err(KernelStatus::StalePermit);
        }
        let virtual_hart = lifecycle.current_formal_virtual_hart(execution)?;
        let address_space = lifecycle.preflight_address_space_switch(
            Some(source_space),
            Some(target_space),
            virtual_hart,
        )?;
        if address_space.target_satp() != Some(target_satp)
            || address_space.target_satp() == Some(0)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok((target_start, address_space))
    }

    /// Prove that the PM publication token names the one still-blocked wait on the canonical
    /// Audit permit.  This must complete before MM closes its import window: publishing
    /// Ready later wakes that source and therefore has no recoverable "wrong waiter" path.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_mm_ready_wait(
        target: *mut Self,
        pm_start: StartFact,
        pm_wait: WaitId,
    ) -> Result<PreparedFormalMmReadyWake, KernelStatus> {
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        if lifecycle.start_fact(pm_start.process)? != pm_start {
            return Err(KernelStatus::StalePermit);
        }
        let raw =
            shared::system_boot::pm_child_start_permit(shared::system_boot::C3_AUDIT_ROOT_INDEX)
                .ok_or(KernelStatus::StalePermit)?;
        let permit = lifecycle.resolve_process_handle_object(
            pm_start.process,
            raw,
            HandleType::StartPermit,
            Rights::NONE,
        )?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let plan = ledger.published_root_plan_for_permit(pm_start.process, permit)?;
        if plan.root_index() != shared::system_boot::C3_AUDIT_ROOT_INDEX {
            return Err(KernelStatus::StalePermit);
        }
        let source = ledger.resolve_start_permit_wait_source(permit, START_PERMIT_READY_MASK)?;
        let waits = unsafe { &*core::ptr::addr_of!((*target).waits) };
        let (_, readiness) = waits.source_snapshot(source)?;
        if readiness & START_PERMIT_READY_MASK != 0 {
            return Err(KernelStatus::WrongState);
        }
        waits.preflight_exact_waiting_registration(pm_wait, source, START_PERMIT_READY_MASK)?;
        Ok(PreparedFormalMmReadyWake {
            pm_start,
            pm_wait,
            source,
        })
    }

    /// Narrow lost-success current validator.  It deliberately admits only the completed C3 MM
    /// shape; it does not reuse the Armed import-window validator or a retired materializer.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn validate_formal_current_committed_mm_trap(
        target: *mut Self,
    ) -> Result<FormalFirstVuExecution, KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
        let health = ledger.health().ok_or(KernelStatus::WrongState)?;
        let pm_bit = 1u16 << shared::system_boot::C3_PM_ROOT_INDEX;
        let mm_bit = 1u16 << shared::system_boot::C3_MM_ROOT_INDEX;
        let memory_control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };
        if ledger.phase() != BootGenerationPhase::Active
            || health.started_mask != pm_bit | mm_bit
            || health.ready_mask != pm_bit | mm_bit
            || health.unhealthy.is_some()
            || ledger.pending_source_release().is_some()
            || boot.handoff_phase() != crate::boot_memory_handoff::BootMemoryHandoffPhase::Committed
            || memory_control.phase() != crate::memory_control::MemoryControlPhase::Active
        {
            return Err(KernelStatus::WrongState);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let execution = lifecycle.current_formal_execution()?;
        let start = lifecycle.start_fact(execution.process())?;
        let (blueprint, receipt) = ledger.active_started_root_runtime_facts(start)?;
        if receipt.root_index() != shared::system_boot::C3_MM_ROOT_INDEX
            || blueprint.root_index != shared::system_boot::C3_MM_ROOT_INDEX
            || receipt.process() != start.process
            || receipt.thread() != start.thread
            || receipt.address_space() != start.address_space
            || receipt.expected_context() != start.context
            || receipt.prepared_lifecycle_epoch() != start.lifecycle_epoch
            || receipt.launch_operation() != start.launch
            || receipt.final_layout_digest() != start.initial_layout_seal_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(execution)
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn validate_formal_current_execution(
        target: *mut Self,
        expected: &FormalFirstVuExecution,
    ) -> Result<FormalFirstVuExecution, KernelStatus> {
        let current = unsafe { Self::validate_formal_current_mm_trap(target) }
            .or_else(|_| unsafe { Self::validate_formal_current_committed_mm_trap(target) })
            .or_else(|_| unsafe { Self::validate_formal_current_pm_trap(target) })
            .or_else(|_| unsafe {
                Self::validate_formal_current_active_root_trap(target)
                    .map(|(execution, _)| execution)
            })?;
        if current.process() != expected.process()
            || current.thread() != expected.thread()
            || current.address_space_satp() != expected.address_space_satp()
            || current.frame() != expected.frame()
            || current.kernel_stack_top() != expected.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(current)
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_mm_import_window_describe(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        table: &HandleTable<MAX_HANDLES_PER_PROCESS>,
        request: CapInvokeRequest,
    ) -> TrapResultWords {
        let failure = |status| TrapResultWords {
            words: [status as u64, 0, 0, 0],
        };
        let current = match unsafe { Self::validate_formal_current_mm_trap(target) } {
            Ok(current) => current,
            Err(status) => return failure(status),
        };
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return failure(KernelStatus::StalePermit);
        }
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let generation = match ledger.active_runtime_generation() {
            Ok(generation) => generation,
            Err(status) => return failure(status),
        };
        let now = match unsafe { Self::formal_boot_now(target) } {
            Ok(now) => now,
            Err(status) => return failure(status),
        };
        let start = match unsafe { &*core::ptr::addr_of!((*target).lifecycle) }
            .start_fact(current.process())
        {
            Ok(start) => start,
            Err(status) => return failure(status),
        };
        let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
        boot.dispatch_import_window_describe(generation, start, table, request, now)
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_mm_clock_now(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        table: &HandleTable<MAX_HANDLES_PER_PROCESS>,
        request: CapInvokeRequest,
    ) -> TrapResultWords {
        let failure = |status| TrapResultWords {
            words: [status as u64, 0, 0, 0],
        };
        // Clock remains part of the MM service contract after Ready has consumed the import
        // owner. Select the existing validator for that phase; later roots may already be live.
        let validated = match unsafe { &*core::ptr::addr_of!((*target).boot) }.handoff_phase() {
            BootMemoryHandoffPhase::Armed => unsafe {
                Self::validate_formal_current_mm_trap(target)
            },
            BootMemoryHandoffPhase::Committed => unsafe {
                validate_formal_current_active_mm_service_trap(target, execution)
                    .map(|(current, _, _)| current)
            },
            _ => Err(KernelStatus::WrongState),
        };
        let current = match validated {
            Ok(current) => current,
            Err(status) => return failure(status),
        };
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return failure(KernelStatus::StalePermit);
        }
        let start = match unsafe { &*core::ptr::addr_of!((*target).lifecycle) }
            .start_fact(current.process())
        {
            Ok(start) => start,
            Err(status) => return failure(status),
        };
        let now = match unsafe { Self::formal_boot_now(target) } {
            Ok(now) => now,
            Err(status) => return failure(status),
        };
        unsafe {
            Self::dispatch_formal_boot_clock_now_for_start(target, start, table, request, now)
        }
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) fn prepare_formal_snapshot_control_buffer_source<'a>(
        lifecycle: &'a ProductionLifeAuthority<PUB>,
        execution: &FormalFirstVuExecution,
        expected_target: RawHandle,
        request: CapInvokeRequest,
    ) -> Result<FormalControlSnapshotSource<'a>, KernelStatus> {
        if request.target != expected_target {
            return Err(KernelStatus::OperationDenied);
        }
        if request.control.operation() != PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER
            || request.control.mode() != InvokeMode::Blocking
            || request.control.inline_count() != 2
            || request.control.attachment_count() != 0
            || request.descriptor != RawHandle::INVALID
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let local_va = request.inline_words[0];
        let length = usize::try_from(request.inline_words[1])
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        if local_va == 0 || length == 0 || length > PROCESS_CONTROL_BUFFER_MAX_BYTES as usize {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let permit = lifecycle.prepare_current_control_snapshot(local_va, length)?;
        let fact = lifecycle.start_fact(execution.process())?;
        if permit.process() != execution.process()
            || permit.thread() != execution.thread()
            || permit.lifecycle_epoch() != fact.lifecycle_epoch
            || permit.address_space() != fact.address_space
            || permit.address_space_satp() != execution.address_space_satp()
            || fact.thread != execution.thread()
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(FormalControlSnapshotSource {
            permit: Some(permit),
        })
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_snapshot_control_buffer(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        table: &mut HandleTable<MAX_HANDLES_PER_PROCESS>,
        request: CapInvokeRequest,
        mut source: FormalControlSnapshotSource<'_>,
    ) -> TrapResultWords {
        let failure = |status| TrapResultWords {
            words: [status as u64, 0, 0, 0],
        };
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let now = match unsafe { Self::formal_boot_now(target) } {
            Ok(now) => now,
            Err(status) => return failure(status),
        };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        match snapshot_control_buffer(
            lifecycle,
            execution.process(),
            table,
            objects,
            &mut source,
            request,
            now,
        ) {
            Ok(words) => TrapResultWords {
                words: [KernelStatus::Success as u64, words[0], words[1], words[2]],
            },
            Err(status) => failure(status),
        }
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_buffer_close(
        target: *mut Self,
        _execution: &FormalFirstVuExecution,
        table: &mut HandleTable<MAX_HANDLES_PER_PROCESS>,
        request: CapInvokeRequest,
    ) -> Result<TrapResultWords, KernelStatus> {
        if request.control.operation() != META_OPERATION_CLOSE
            || request.control.mode() != shared::kernel_abi::InvokeMode::Blocking
            || request.control.inline_count() != 0
            || request.control.attachment_count() != 0
            || request.deadline != shared::kernel_abi::AbsoluteDeadline::new(0, 0)
            || request.inline_words != [0, 0]
            || request.descriptor != RawHandle::INVALID
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        table.resolve(request.target, HandleType::Buffer, Rights::NONE)?;
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        Ok(crate::capability::dispatch_cap_invoke(
            table,
            objects,
            request,
            Deadline::new(0, 0),
        ))
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_driver_device_request(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        table: &HandleTable<MAX_HANDLES_PER_PROCESS>,
        request: CapInvokeRequest,
    ) -> TrapResultWords {
        let failure = |status| TrapResultWords {
            words: [status as u64, 0, 0, 0],
        };
        if request
            .target
            .decode()
            .is_none_or(|parts| parts.kind != HandleType::Device)
        {
            return failure(KernelStatus::OperationDenied);
        }
        if !matches!(
            request.control.operation(),
            DEVICE_OPERATION_MAP_MMIO
                | DEVICE_OPERATION_BIND_DMA
                | DEVICE_OPERATION_DESCRIBE_BLOCK_NAMESPACE
                | DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT
        ) {
            return failure(KernelStatus::UnsupportedOperation);
        }
        let (start, root_index, _expected_process, _expected_device) =
            match unsafe { Self::rebind_formal_current_driver_root(target, execution) } {
                Ok(binding) => binding,
                Err(status) => return failure(status),
            };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        if let Err(status) = validate_formal_driver_device_request(ledger, root_index, request) {
            return failure(status);
        }
        if request.control.operation() == DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT {
            let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
            let live_table = match lifecycle.process_handle_table(start.process) {
                Ok(table) => table,
                Err(status) => return failure(status),
            };
            let capability = match table.resolve(request.target, HandleType::Device, Rights::NONE) {
                Ok(capability) => *capability,
                Err(status) => return failure(status),
            };
            if live_table.snapshot_id() != table.snapshot_id()
                || live_table
                    .resolve(request.target, HandleType::Device, Rights::NONE)
                    .is_ok_and(|found| *found == capability)
                    == false
                || table
                    .unique_occupied_handle_for_object(capability.object)
                    .is_ok_and(|found| found == Some((request.target, capability)))
                    == false
            {
                return failure(KernelStatus::StalePermit);
            }
            let objects = unsafe { &*core::ptr::addr_of!((*target).objects) };
            let binding = match objects.devices().binding(capability.object) {
                Ok(binding) => binding,
                Err(status) => return failure(status),
            };
            if validate_formal_ordinary_device_binding(ledger, root_index, start, binding).is_err()
            {
                return failure(KernelStatus::StalePermit);
            }
            let owner = match unsafe { &mut *core::ptr::addr_of_mut!((*target).device_generation) }
                .get_mut()
            {
                Ok(owner) => owner,
                Err(status) => return failure(status),
            };
            let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
            let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
            return owner.dispatch_acknowledge_interrupt(
                lifecycle,
                start.process,
                table,
                objects,
                waits,
                request,
            );
        }
        let now = match unsafe { Self::formal_boot_now(target) } {
            Ok(now) => now,
            Err(status) => return failure(status),
        };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let owner =
            match unsafe { &mut *core::ptr::addr_of_mut!((*target).device_generation) }.get_mut() {
                Ok(owner) => owner,
                Err(status) => return failure(status),
            };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        owner.dispatch_mmio(lifecycle, start.process, table, objects, request, now)
    }

    /// Read the unique private-HS interrupt journal and prepare Device/Wait publication without
    /// changing either local authority. The owner read journal remains live until the formal
    /// scheduler publication tail commits and explicitly closes it.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_device_interrupt_publication(
        target: *mut Self,
    ) -> Result<Option<PreparedDeviceInterruptPublication<PRODUCTION_THREAD_SLOTS>>, KernelStatus>
    {
        let owner =
            unsafe { &mut *core::ptr::addr_of_mut!((*target).device_generation) }.get_mut()?;
        let objects = unsafe { &*core::ptr::addr_of!((*target).objects) };
        let waits = unsafe { &*core::ptr::addr_of!((*target).waits) };
        preflight_device_interrupt_publication(owner, objects.devices(), waits)
    }

    /// First local interrupt-publication commit: Device pending is written before WaitCore makes
    /// the claim observable. This does not close the private owner journal; formal publication
    /// must commit its future wake batch first.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_device_interrupt_readiness(
        target: *mut Self,
        prepared: PreparedDeviceInterruptPublication<PRODUCTION_THREAD_SLOTS>,
    ) -> DeviceInterruptDelivery<PRODUCTION_THREAD_SLOTS> {
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        objects
            .devices_mut()
            .commit_interrupt_publication(waits, prepared)
    }

    /// Final assert-only owner-journal closure after Device, WaitCore and scheduler publication
    /// have all committed the exact claim.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_device_interrupt_delivery(
        target: *mut Self,
        claim: crate::device::DeviceInterruptClaimGrant,
    ) {
        let owner = unsafe { &mut *core::ptr::addr_of_mut!((*target).device_generation) }
            .get_mut()
            .expect("preflight retained the live Device generation owner");
        owner.commit_finish_interrupt_delivery(claim);
    }

    /// Read-only CSR projection of the original Device and generation transport owners.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn formal_device_interrupts_blocked(target: *mut Self) -> bool {
        let pending = unsafe { &*core::ptr::addr_of!((*target).objects) }
            .devices()
            .has_pending_interrupt();
        unsafe { &*core::ptr::addr_of!((*target).device_generation) }.interrupts_blocked(pending)
    }

    /// Rebind the sole PM execution admitted after the exact MM StartCommit failure.  This is a
    /// read-only sibling of `validate_formal_current_pm_trap`: it admits only the one canonical
    /// PM ProcessExitDeclare trap needed to preserve the MM first-cause fact and append PM's
    /// exact ExitDeclared fact.  No other operation may use an Unhealthy generation.
    pub(crate) unsafe fn validate_formal_mm_start_failed_pm_trap(
        target: *mut Self,
    ) -> Result<(FormalFirstVuExecution, TerminationFact), KernelStatus> {
        let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
        if !boot.mm_start_failed() {
            return Err(KernelStatus::WrongState);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let current = lifecycle.current_formal_execution()?;
        let pm_start = lifecycle.start_fact(current.process())?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let (pm, mm, termination) = ledger.exact_mm_start_failed_reply_facts(pm_start)?;
        if pm.root_index() != shared::system_boot::C3_PM_ROOT_INDEX
            || pm.process() != pm_start.process
            || pm.thread() != pm_start.thread
            || pm.address_space() != pm_start.address_space
            || pm.expected_context() != pm_start.context
            || pm.prepared_lifecycle_epoch() != pm_start.lifecycle_epoch
            || pm.launch_operation() != pm_start.launch
            || pm.final_layout_digest() != pm_start.initial_layout_seal_digest
            || mm.root_index() != shared::system_boot::C3_MM_ROOT_INDEX
            || ledger
                .root_termination_fact(pm.process())
                .map_err(|_| KernelStatus::StalePermit)?
                != None
            || lifecycle.process_lifecycle(pm_start.process)?
                != crate::lifecycle::ProcessLifecycle::Live
            || lifecycle.thread_lifecycle(pm_start.thread)?
                != crate::lifecycle::ThreadLifecycle::Ready
            || lifecycle.process_lifecycle(mm.process())?
                != crate::lifecycle::ProcessLifecycle::ExitPending
            || lifecycle.thread_lifecycle(mm.thread())? != crate::lifecycle::ThreadLifecycle::Frozen
            || lifecycle.address_space_phase(
                ObjectRef::new(
                    HandleType::AddressSpace,
                    mm.address_space().slot,
                    mm.address_space().generation,
                )
                .ok_or(KernelStatus::StalePermit)?,
            )? != crate::lifecycle::AddressSpacePhase::DetachedAwaitingScrub
            || lifecycle.termination_fact(mm.process())? != termination
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok((current, termination))
    }

    /// Rebind the live PM for terminal replies, its own exit, or a hardware fatal after the
    /// generation became Unhealthy. The ledger remains the sole root/first-cause authority;
    /// an MM StartCommit failure additionally retains its original complete failure proof.
    pub(crate) unsafe fn validate_formal_unhealthy_pm_trap(
        target: *mut Self,
    ) -> Result<FormalFirstVuExecution, KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let execution = lifecycle.current_formal_execution()?;
        let start = lifecycle.start_fact(execution.process())?;
        let receipt = ledger.unhealthy_pm_runtime_receipt(start)?;
        if receipt.process() != execution.process()
            || receipt.thread() != execution.thread()
            || lifecycle.process_lifecycle(start.process)?
                != crate::lifecycle::ProcessLifecycle::Live
            || lifecycle.thread_lifecycle(start.thread)? != crate::lifecycle::ThreadLifecycle::Ready
        {
            return Err(KernelStatus::StalePermit);
        }
        let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
        if boot.mm_start_failed() {
            return unsafe { Self::validate_formal_mm_start_failed_pm_trap(target) }
                .map(|(execution, _)| execution);
        }
        Ok(execution)
    }

    /// Terminate the exact first-ready PM after a hardware-stamped synchronous Native fault.
    /// The trap supplies no identity, exit operation, cause or actor. This composite rebinds the
    /// captured execution to the one Active PM root, then enters the existing generation-aware
    /// PM D90 transaction with only the non-ecall synchronous cause code as status evidence.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn terminate_formal_first_ready_pm_fault(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        scause_code: u64,
    ) -> Result<(TerminationFact, WakeBatch<PRODUCTION_THREAD_SLOTS>), KernelStatus> {
        if scause_code == 8 || scause_code & (1u64 << 63) != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let current = unsafe { Self::validate_formal_current_pm_trap(target) }?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let result = unsafe {
            Self::terminate_current_system_root(
                target,
                current.process(),
                FORMAL_EXIT_OPERATION,
                TerminationCause::Fault,
                TerminationActor::Kernel,
                scause_code,
            )
        }?;
        Ok(result)
    }

    /// Rebind one first-ready slice operation to the exact current PM and caller HandleTable.
    ///
    /// `table` is projected directly from the artifact's `FormalPublicationState`; this method
    /// deliberately does not ask lifecycle publication for another table reference. The immutable
    /// lifecycle borrow is used only for the current execution and StartFact; the caller-projected
    /// table is checked against the exact publication transform of the sealed BootStaged snapshot.
    /// This check is intentionally scoped to Clock -> Ready and immediate Ready replay:
    /// later PM operations such as Close(StartPermit) legitimately change the table and require the
    /// next dispatcher slice's wider post-bootstrap validator.
    #[cfg(target_arch = "riscv64")]
    unsafe fn validate_formal_pm_initial_table(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        table: &HandleTable<MAX_HANDLES_PER_PROCESS>,
    ) -> Result<StartFact, KernelStatus> {
        let current = unsafe { Self::validate_formal_current_pm_trap(target) }?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let start = lifecycle.start_fact(current.process())?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let (_, receipt) = ledger.active_started_root_runtime_facts(start)?;
        table.validate_boot_publication(receipt.start_permit(), receipt.initial_handle_table())?;
        Ok(start)
    }

    #[cfg(target_arch = "riscv64")]
    unsafe fn dispatch_formal_boot_clock_now_for_start(
        target: *mut Self,
        start: StartFact,
        table: &HandleTable<MAX_HANDLES_PER_PROCESS>,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> TrapResultWords {
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
        crate::lifecycle::dispatch_formal_clock_now(
            lifecycle,
            start.process,
            table,
            boot.machine_facets(),
            request,
            now,
        )
    }

    /// Dispatch the sole Clock operation enabled by the current formal runtime slice.
    ///
    /// The Boot clock view is owned by `ProductionBootGenerationState.machine_facets`; the
    /// ordinary object authority cannot impersonate it. `rdtime` is sampled exactly once and the
    /// epoch comes only from the active generation ledger.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_clock_now(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        table: &HandleTable<MAX_HANDLES_PER_PROCESS>,
        request: CapInvokeRequest,
    ) -> TrapResultWords {
        let failure = |status| TrapResultWords {
            words: [status as u64, 0, 0, 0],
        };
        let current = match unsafe { Self::validate_formal_current_execution(target, execution) } {
            Ok(current) => current,
            Err(status) => return failure(status),
        };
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let start = match lifecycle.start_fact(current.process()) {
            Ok(start) => start,
            Err(status) => return failure(status),
        };
        let now = match unsafe { Self::formal_boot_now(target) } {
            Ok(now) => now,
            Err(status) => return failure(status),
        };
        unsafe {
            Self::dispatch_formal_boot_clock_now_for_start(target, start, table, request, now)
        }
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn rebind_formal_current_ordinary_root(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
    ) -> Result<(StartFact, u32, RawHandle), KernelStatus> {
        let (current, is_mm) = unsafe { Self::validate_formal_current_active_root_trap(target) }?;
        if is_mm {
            return Err(KernelStatus::OperationDenied);
        }
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let start = lifecycle.start_fact(current.process())?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let generation = ledger.active_runtime_generation()?;
        let (blueprint, receipt) = ledger.active_started_root_runtime_facts(start)?;
        if receipt.generation() != generation
            || blueprint.root_index != receipt.root_index()
            || blueprint.role != receipt.role()
            || receipt.process() != start.process
            || receipt.thread() != start.thread
            || receipt.address_space() != start.address_space
            || receipt.expected_context() != start.context
            || receipt.prepared_lifecycle_epoch() != start.lifecycle_epoch
            || receipt.launch_operation() != start.launch
            || receipt.final_layout_digest() != start.initial_layout_seal_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        let (expected_process, _) =
            Self::formal_ordinary_root_handles(ledger, receipt.root_index())
                .ok_or(KernelStatus::OperationDenied)?;
        Ok((start, receipt.root_index(), expected_process))
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_system_launch_authority(
        target: *mut Self, execution: &FormalFirstVuExecution, request: CapInvokeRequest,
    ) -> Result<TrapResultWords, KernelStatus> {
        let (start, _, _) = unsafe { Self::rebind_formal_current_ordinary_root(target, execution) }?;
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        if request.control.mode() != shared::kernel_abi::InvokeMode::Blocking
            || request.control.inline_count() != 0 || request.control.attachment_count() != 0
            || request.deadline != shared::kernel_abi::AbsoluteDeadline::new(0, 0)
            || request.inline_words != [0, 0]
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        match request.control.operation() {
            shared::kernel_abi::META_OPERATION_CLOSE => {
                if request.descriptor != RawHandle::INVALID { return Err(KernelStatus::InvalidDescriptor); }
                lifecycle.close_local_system_launch_authority(start.process, request.target)?;
                Ok(TrapResultWords { words: [KernelStatus::Success as u64, 0, 0, 0] })
            }
            shared::kernel_abi::META_OPERATION_DUPLICATE | shared::kernel_abi::META_OPERATION_RESTRICT => {
                lifecycle.process_handle_table(start.process)?.resolve(request.target, HandleType::LaunchAuthority, Rights::NONE)?;
                Err(KernelStatus::OperationDenied)
            }
            shared::kernel_abi::LAUNCH_AUTHORITY_OPERATION_NARROW_SYSTEM => {
                let now = unsafe { Self::formal_boot_now(target) }?;
                let table = lifecycle.process_handle_table(start.process)?;
                let required = Rights::from_bits(shared::kernel_abi::LAUNCH_AUTHORITY_RIGHT_NARROW_SYSTEM);
                let capability = *table.resolve(request.target, HandleType::LaunchAuthority, required)?;
                let revocation = lifecycle.system_launch_issuer_revocation(start.process, capability.object)?;
                capability.grant.permits(required, now, 1, revocation).map_err(map_grant_use_error)?;
                let objects = unsafe { &*core::ptr::addr_of!((*target).objects) };
                let parsed = read_invocation_descriptor(table, objects, request.descriptor, 0, now)?;
                if parsed.delegation_parent().is_some() || parsed.own_guard().is_some() || !parsed.attachments().is_empty() {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                let descriptor = shared::kernel_abi::SystemLaunchNarrowDescriptor::from_words(parsed.words())?;
                let child = lifecycle.derive_system_launch_authority_for_process(start.process, capability.object, descriptor, now)?;
                Ok(TrapResultWords { words: [KernelStatus::Success as u64, child.raw(), 0, 0] })
            }
            _ => Err(KernelStatus::UnsupportedOperation),
        }
    }

    /// One synchronous bootstrap deposit by the exact current Ready Entropy root. Field
    /// projections remain disjoint under the formal runtime's single mutation gate; the
    /// lifecycle read borrow covers both PTE validation and the complete bounded copy.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_boot_fault_key_install(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        source: u64,
    ) -> Result<(), KernelStatus> {
        let (start, _, _) =
            unsafe { Self::rebind_formal_current_ordinary_root(target, execution) }?;
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let fault = unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) };
        ledger.install_boot_fault_reply_key(start, fault, |bytes| {
            let permit = lifecycle.prepare_current_boot_fault_key(source)?;
            if permit.process() != start.process
                || permit.thread() != start.thread
                || permit.lifecycle_epoch() != start.lifecycle_epoch
                || permit.address_space() != start.address_space
                || permit.address_space_satp() != execution.address_space_satp()
            {
                return Err(KernelStatus::StalePermit);
            }
            crate::uaccess::copy_from_current_user(permit, bytes)
        })
    }

    #[cfg(any(test, target_arch = "riscv64"))]
    fn formal_ordinary_root_handles(
        ledger: &BootGenerationLedger,
        root_index: u32,
    ) -> Option<(RawHandle, RawHandle)> {
        use shared::system_boot::*;
        let role = ledger.runtime_root_role(root_index).ok()?;
        Some(match role.raw() {
            role if role == QEMU_VIRT_M1_ROOT_ROLE_IDS[C3_AUDIT_ROOT_INDEX as usize] => {
                (audit_process_self_handle(), audit_boot_clock_handle())
            }
            role if role == QEMU_VIRT_M1_ROOT_ROLE_IDS[C3_BLOCK_DRIVER_ROOT_INDEX as usize] => (
                block_driver_process_self_handle(),
                block_driver_boot_clock_handle(),
            ),
            role if role == QEMU_VIRT_M1_ROOT_ROLE_IDS[C3_RNG_DRIVER_ROOT_INDEX as usize] => (
                rng_driver_process_self_handle(),
                rng_driver_boot_clock_handle(),
            ),
            role if role == QEMU_VIRT_M1_ROOT_ROLE_IDS[C3_RAW_STORE_ROOT_INDEX as usize] => (
                raw_store_process_self_handle(),
                raw_store_boot_clock_handle(),
            ),
            role if role == QEMU_VIRT_M1_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize] => {
                (entropy_process_self_handle(), entropy_boot_clock_handle())
            }
            #[cfg(feature = "c4-memory-import")]
            role if role == QEMU_VIRT_M1_ROOT_ROLE_IDS[PACKAGE_ROOT_INDEX] => {
                let handles = package_initial_handles();
                (
                    handles[PACKAGE_PROCESS_SELF_SLOT as usize],
                    handles[PACKAGE_CLOCK_SLOT as usize],
                )
            }
            #[cfg(feature = "c4-memory-import")]
            role if role == QEMU_VIRT_M1_ROOT_ROLE_IDS[IDENTITY_ROOT_INDEX] => {
                let handles = identity_initial_handles();
                (
                    handles[IDENTITY_PROCESS_SELF_SLOT as usize],
                    handles[IDENTITY_CLOCK_SLOT as usize],
                )
            }
            #[cfg(feature = "c4-memory-import")]
            role if role == QEMU_VIRT_M1_ROOT_ROLE_IDS[CREDENTIAL_ROOT_INDEX] => {
                let handles = credential_initial_handles();
                (
                    handles[CREDENTIAL_PROCESS_SELF_SLOT as usize],
                    handles[CREDENTIAL_CLOCK_SLOT as usize],
                )
            }
            #[cfg(feature = "c4-memory-import")]
            role if role == QEMU_VIRT_M1_ROOT_ROLE_IDS[ASSEMBLER_ROOT_INDEX] => {
                let handles = assembler_initial_handles();
                (
                    handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
                    handles[ASSEMBLER_CLOCK_SLOT as usize],
                )
            }
            _ => return None,
        })
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn rebind_formal_current_driver_root(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
    ) -> Result<(StartFact, u32, RawHandle, RawHandle), KernelStatus> {
        let (start, root_index, expected_process) =
            unsafe { Self::rebind_formal_current_ordinary_root(target, execution) }?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let role = ledger.runtime_root_role(root_index)?;
        if ![
            shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS
                [shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX as usize],
            shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS
                [shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX as usize],
        ]
        .contains(&role.raw())
        {
            return Err(KernelStatus::OperationDenied);
        }
        let (driver_process, expected_device) =
            formal_active_driver_root_handles(ledger, root_index)
                .ok_or(KernelStatus::OperationDenied)?;
        if driver_process != expected_process {
            return Err(KernelStatus::StalePermit);
        }
        Ok((start, root_index, expected_process, expected_device))
    }

    /// Prepare an ordinary root IPC Start admitted by the current formal artifact.
    /// Every identity and route fact is copied from kernel-owned lifecycle/Endpoint state before
    /// `live_tables_mut` creates the one distinct caller/provider table transaction.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_ordinary_invoke_start_into(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
        audit_failure: &mut Option<crate::invocation::AuditCapacityFailure>,
        output: *mut PreparedFormalOrdinaryInvokeStart,
    ) -> Result<(), KernelStatus> {
        *audit_failure = None;
        let (current, is_mm) = unsafe { Self::validate_formal_current_active_root_trap(target) }?;
        if is_mm
            || current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }

        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let caller_start = lifecycle.start_fact(current.process())?;
        let generation = ledger.active_runtime_generation()?;
        let (caller_blueprint, caller_receipt) =
            ledger.active_started_root_runtime_facts(caller_start)?;
        if caller_receipt.generation() != generation
            || caller_blueprint.root_index != caller_receipt.root_index()
            || caller_blueprint.role != caller_receipt.role()
            || caller_receipt.process() != caller_start.process
            || caller_receipt.thread() != caller_start.thread
            || caller_receipt.address_space() != caller_start.address_space
            || caller_receipt.expected_context() != caller_start.context
            || caller_receipt.prepared_lifecycle_epoch() != caller_start.lifecycle_epoch
            || caller_receipt.launch_operation() != caller_start.launch
            || caller_receipt.final_layout_digest() != caller_start.initial_layout_seal_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        let caller_root_index = caller_receipt.root_index();
        #[cfg(feature = "c4-memory-import")]
        {
            let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
            let endpoints = unsafe { &*core::ptr::addr_of!((*target).endpoints) };
            if ledger
                .preflight_local_workspace_peer_source(
                    lifecycle,
                    endpoints,
                    boot.local_workspace_instance(generation)?,
                    current.process(),
                    request,
                )?
                .is_some()
            {
                // Eligibility does not authorize publication. Keep the peer closed until the
                // original Wired, receiver admission and terminal owners form a complete path.
                return Err(KernelStatus::OperationDenied);
            }
        }
        let (expected_target, expected_provider_root_index) =
            validate_formal_ordinary_invoke_start_request(ledger, caller_root_index, request)?;
        let caller_identity = lifecycle.sealed_caller(current.process())?;
        let endpoint_capability = *lifecycle.handles(current.process())?.resolve(
            expected_target,
            HandleType::Endpoint,
            ENDPOINT_INVOKE,
        )?;

        let route = {
            let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
            let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
            EndpointAuthority::new(endpoints, waits).route(endpoint_capability.object)?
        };
        if route.provider == current.process() {
            return Err(KernelStatus::OperationDenied);
        }
        if route.provider.slot == current.process().slot {
            return Err(KernelStatus::StalePermit);
        }
        let provider_start = lifecycle.start_fact(route.provider)?;
        let (provider_blueprint, provider_receipt) =
            ledger.active_started_root_runtime_facts(provider_start)?;
        let provider_root_index = provider_receipt.root_index();
        if provider_root_index != expected_provider_root_index {
            return Err(KernelStatus::OperationDenied);
        }
        let health = ledger.health().ok_or(KernelStatus::WrongState)?;
        if health.generation != generation || health.ready_mask & (1u16 << provider_root_index) == 0
        {
            return Err(KernelStatus::WrongState);
        }
        if provider_receipt.generation() != generation
            || provider_blueprint.root_index != provider_root_index
            || provider_blueprint.role != provider_receipt.role()
            || provider_receipt.process() != provider_start.process
            || provider_receipt.thread() != provider_start.thread
            || provider_receipt.address_space() != provider_start.address_space
            || provider_receipt.expected_context() != provider_start.context
            || provider_receipt.prepared_lifecycle_epoch() != provider_start.lifecycle_epoch
            || provider_receipt.launch_operation() != provider_start.launch
            || provider_receipt.final_layout_digest() != provider_start.initial_layout_seal_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        let provider_identity = lifecycle.sealed_caller(route.provider)?;
        let provider_handle = formal_provider_endpoint_contract(ledger, provider_root_index)
            .ok_or(KernelStatus::OperationDenied)?
            .0;
        let canonical_provider_endpoint = lifecycle
            .process_handle_table(route.provider)?
            .resolve(
                provider_handle,
                HandleType::Endpoint,
                canonical_mm_provider_wait_rights(),
            )?
            .object;
        if canonical_provider_endpoint != endpoint_capability.object {
            return Err(KernelStatus::StalePermit);
        }
        validate_formal_provider_endpoint_route(
            ledger,
            provider_root_index,
            provider_handle,
            route,
            route.provider,
            provider_identity,
        )?;
        let identities = FormalOrdinaryInvokeIdentities {
            caller: caller_identity,
            provider: provider_identity,
        };
        let now = unsafe { Self::formal_boot_now(target) }?;
        let (_, _, interface_revision, _) =
            formal_provider_endpoint_contract(ledger, provider_root_index)
                .ok_or(KernelStatus::OperationDenied)?;
        let dispatch = InvokeStartRequest {
            caller: current.process(),
            endpoint: expected_target,
            request: invocation_request_from_cap(request, interface_revision),
            descriptor: request.descriptor,
            deadline: Deadline::new(request.deadline.ticks, request.deadline.clock_epoch),
            invocation_revocation: minted_revocation(now),
        };

        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let (caller_table, provider_table) =
            lifecycle.live_tables_mut(current.process(), route.provider)?;
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        let mut peer = InvocationPeerTable::Distinct(provider_table);
        let prepared_slot = core::ptr::addr_of_mut!((*output).prepared);
        unsafe {
            if formal_service_bulk_rights(ledger, provider_root_index, request.control.operation())
                .is_some()
            {
                ipc.prepare_invoke_start_bulk_into(
                    caller_table,
                    &mut peer,
                    objects,
                    ledger,
                    &identities,
                    dispatch,
                    now,
                    audit_failure,
                    prepared_slot,
                )?;
            } else {
                ipc.prepare_invoke_start_into(
                    caller_table,
                    &mut peer,
                    objects,
                    ledger,
                    &identities,
                    dispatch,
                    now,
                    audit_failure,
                    prepared_slot,
                )?;
            }
            core::ptr::addr_of_mut!((*output).bulk).write(core::mem::MaybeUninit::uninit());
            core::ptr::addr_of_mut!((*output).has_bulk).write(false);
            core::ptr::addr_of_mut!((*output).caller_start).write(caller_start);
            core::ptr::addr_of_mut!((*output).provider_start).write(provider_start);
            core::ptr::addr_of_mut!((*output).identities).write(identities);
        }
        Ok(())
    }

    /// Rebind the actual create failure to this still-current ordinary root and exact admission
    /// state. This never infers exhaustion from a generic status or creates a new failure fact.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn revalidate_formal_audit_capacity_failure(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        failure: &crate::invocation::AuditCapacityFailure,
    ) -> Result<(), KernelStatus> {
        unsafe { Self::rebind_formal_current_ordinary_root(target, execution) }?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        if ledger.active_runtime_generation()? != failure.generation() {
            return Err(KernelStatus::StalePermit);
        }
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        InvocationAuthority::new(invocations, waits).revalidate_audit_capacity_failure(failure)
    }

    /// Sibling of IPC prepare: the same scratch now owns the complete invisible Start. Keeping
    /// mapping prepare separate also lets its failure unwind through the original abort leaf
    /// without retaining the IPC parser's frame.
    #[cfg(target_arch = "riscv64")]
    #[inline(never)]
    pub(crate) unsafe fn prepare_formal_ordinary_invoke_bulk_publication_in_place(
        target: *mut Self,
        prepared: *mut PreparedFormalOrdinaryInvokeStart,
    ) -> Result<(), KernelStatus> {
        let prepared = unsafe { &mut *prepared };
        if prepared.has_bulk {
            return Err(KernelStatus::WrongState);
        }
        let request = *prepared.prepared.request_ref();
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let (caller_blueprint, _) =
            ledger.active_started_root_runtime_facts(prepared.caller_start)?;
        let (provider_blueprint, _) =
            ledger.active_started_root_runtime_facts(prepared.provider_start)?;
        let caller_root_index = caller_blueprint.root_index;
        let provider_root_index = provider_blueprint.root_index;
        validate_formal_ordinary_invocation_request(
            ledger,
            caller_root_index,
            provider_root_index,
            request,
            true,
            prepared.prepared.caller_ref().bulk_terminal_disposition(),
        )?;
        #[cfg(feature = "c4-memory-import")]
        if c4_services::is_provider(ledger.runtime_root_role(provider_root_index)?) {
            let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
            let mut attachments =
                [RawHandle::INVALID; shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize];
            if request.attachment_count == 1 {
                let (source, _, _) = prepared
                    .prepared
                    .caller_ref()
                    .attachments()
                    .next()
                    .ok_or(KernelStatus::StalePermit)?;
                attachments[0] = lifecycle
                    .process_handle_table(prepared.caller_start.process)?
                    .unique_occupied_handle_for_object(source)?
                    .ok_or(KernelStatus::StalePermit)?
                    .0;
            }
            let envelope = formal_live_request_envelope(
                request,
                prepared.identities.caller,
                prepared.prepared.caller_ref().endpoint(),
                prepared.prepared.caller_ref().endpoint_epoch(),
                attachments,
            )?;
            c4_services::validate_received(
                ledger.runtime_root_role(caller_root_index)?,
                ledger.runtime_root_role(provider_root_index)?,
                envelope,
            )?;
        }
        if prepared.prepared.caller_ref().bulk_terminal_disposition()
            == BulkTerminalDisposition::NoBulk
        {
            return Ok(());
        }
        let required_rights =
            formal_service_bulk_rights(ledger, provider_root_index, request.operation)
                .ok_or(KernelStatus::OperationDenied)?;
        if prepared.prepared.caller_ref().attachments().count() != 1
            || prepared
                .prepared
                .caller_ref()
                .attachments()
                .any(|(_, mode, rights)| {
                    mode != shared::kernel_abi::TransferMode::Borrow || rights != required_rights
                })
        {
            return Err(KernelStatus::OperationDenied);
        }
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let views = unsafe { &*core::ptr::addr_of!((*target).fault) };
        let resident =
            unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) }.authority_mut()?;
        let has_bulk = lifecycle.prepare_bulk_invocation_publication_into(
            prepared.prepared.caller_ref(),
            objects,
            views,
            resident,
            prepared.bulk.as_mut_ptr(),
        )?;
        if !has_bulk {
            return Err(KernelStatus::StalePermit);
        }
        prepared.has_bulk = true;
        Ok(())
    }

    /// Roll back an invisible Start after a later effect-free publication gate rejects it.
    /// Sibling of live MM Start prepare so unpublished `destroy_source` is not nested
    /// under that frame.
    #[cfg(target_arch = "riscv64")]
    #[inline(never)]
    pub(crate) unsafe fn abort_formal_ordinary_invoke_start_in_place(
        target: *mut Self,
        prepared: *mut PreparedFormalOrdinaryInvokeStart,
    ) {
        let prepared_ref = unsafe { &mut *prepared };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        assert_eq!(
            lifecycle.start_fact(prepared_ref.caller_start.process),
            Ok(prepared_ref.caller_start)
        );
        assert_eq!(
            lifecycle.start_fact(prepared_ref.provider_start.process),
            Ok(prepared_ref.provider_start)
        );
        assert_eq!(
            lifecycle.sealed_caller(prepared_ref.caller_start.process),
            Ok(prepared_ref.identities.caller)
        );
        assert_eq!(
            lifecycle.sealed_caller(prepared_ref.provider_start.process),
            Ok(prepared_ref.identities.provider)
        );
        if prepared_ref.has_bulk {
            prepared_ref.has_bulk = false;
            let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
            let resident = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) }
                .authority_mut()
                .expect("prepared bulk Start retains resident authority");
            lifecycle.abort_bulk_invocation_publication_in_place(
                prepared_ref.bulk.as_mut_ptr(),
                objects,
                resident,
            );
        }
        let (caller_table, provider_table) = lifecycle
            .live_tables_mut(
                prepared_ref.caller_start.process,
                prepared_ref.provider_start.process,
            )
            .expect("prepared formal Start must retain both Live HandleTables");
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        let mut peer = InvocationPeerTable::Distinct(provider_table);
        unsafe {
            ipc.abort_invoke_start_in_place(
                caller_table,
                &mut peer,
                objects,
                core::ptr::addr_of_mut!((*prepared).prepared),
            )
        };
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn refresh_formal_ordinary_invoke_start_admission(
        target: *mut Self,
        prepared: &mut PreparedFormalOrdinaryInvokeStart,
    ) -> Result<(), KernelStatus> {
        let now = if prepared.prepared.caller_ref().has_own_guard() {
            Some(unsafe { Self::formal_boot_now(target) }?)
        } else {
            None
        };
        unsafe { Self::revalidate_formal_ordinary_invoke_start(target, prepared, now) }
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn revalidate_formal_ordinary_invoke_start(
        target: *mut Self,
        prepared: &mut PreparedFormalOrdinaryInvokeStart,
        admission_now: Option<Deadline>,
    ) -> Result<(), KernelStatus> {
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        if lifecycle.start_fact(prepared.caller_start.process) != Ok(prepared.caller_start)
            || lifecycle.start_fact(prepared.provider_start.process) != Ok(prepared.provider_start)
            || lifecycle.sealed_caller(prepared.caller_start.process)
                != Ok(prepared.identities.caller)
            || lifecycle.sealed_caller(prepared.provider_start.process)
                != Ok(prepared.identities.provider)
        {
            return Err(KernelStatus::StalePermit);
        }
        let (caller_table, provider_table) = lifecycle
            .live_tables_mut(
                prepared.caller_start.process,
                prepared.provider_start.process,
            )
            .map_err(|_| KernelStatus::StalePermit)?;
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        let mut peer = InvocationPeerTable::Distinct(provider_table);
        let has_bulk = prepared.prepared.caller_ref().bulk_terminal_disposition()
            != BulkTerminalDisposition::NoBulk;
        if prepared.has_bulk != has_bulk {
            return Err(KernelStatus::StalePermit);
        }
        if let Some(now) = admission_now {
            ipc.revalidate_prepared_query_admission_at(
                caller_table,
                &peer,
                &mut prepared.prepared,
                now,
            )
        } else if has_bulk {
            ipc.revalidate_prepared_bulk_invoke_start(caller_table, &mut peer, &prepared.prepared)
        } else {
            ipc.revalidate_prepared_invoke_start(caller_table, &mut peer, &prepared.prepared)
        }
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_ordinary_invoke_start_in_place(
        target: *mut Self,
        prepared: *mut PreparedFormalOrdinaryInvokeStart,
        output: *mut InvokeStartResult<PRODUCTION_THREAD_SLOTS>,
    ) {
        unsafe { Self::revalidate_formal_ordinary_invoke_start(target, &mut *prepared, None) }
            .expect("formal Start must remain exact before bulk or IPC publication");
        let prepared_ref = unsafe { &mut *prepared };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        assert_eq!(
            lifecycle.start_fact(prepared_ref.caller_start.process),
            Ok(prepared_ref.caller_start)
        );
        assert_eq!(
            lifecycle.start_fact(prepared_ref.provider_start.process),
            Ok(prepared_ref.provider_start)
        );
        assert_eq!(
            lifecycle.sealed_caller(prepared_ref.caller_start.process),
            Ok(prepared_ref.identities.caller)
        );
        assert_eq!(
            lifecycle.sealed_caller(prepared_ref.provider_start.process),
            Ok(prepared_ref.identities.provider)
        );
        let bulk_lease = if prepared_ref.has_bulk {
            prepared_ref.has_bulk = false;
            let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
            let resident = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) }
                .authority_mut()
                .expect("prepared bulk Start retains resident authority");
            Some(lifecycle.commit_bulk_invocation_publication_in_place(
                prepared_ref.bulk.as_mut_ptr(),
                objects,
                resident,
            ))
        } else {
            None
        };
        let (caller_table, provider_table) = lifecycle
            .live_tables_mut(
                prepared_ref.caller_start.process,
                prepared_ref.provider_start.process,
            )
            .expect("prepared formal Start must retain both Live HandleTables");
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        let mut peer = InvocationPeerTable::Distinct(provider_table);
        unsafe {
            if bulk_lease.is_some() {
                ipc.commit_prepared_bulk_invoke_start_in_place(
                    caller_table,
                    &mut peer,
                    core::ptr::addr_of_mut!((*prepared).prepared),
                    output,
                );
            } else {
                ipc.commit_prepared_invoke_start_in_place(
                    caller_table,
                    &mut peer,
                    core::ptr::addr_of_mut!((*prepared).prepared),
                    output,
                );
            }
        };
        if let Some(lease) = bulk_lease {
            lifecycle.release_bulk_address_space_mutation(lease);
        }
    }

    #[cfg(target_arch = "riscv64")]
    unsafe fn preflight_formal_ordinary_invocation_observation_into(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        waited_handle: RawHandle,
        rights: Rights,
        output: *mut PreparedFormalOrdinaryInvocationObservation,
    ) -> Result<u32, KernelStatus> {
        let (current, is_mm) = unsafe { Self::validate_formal_current_active_root_trap(target) }?;
        if is_mm
            || current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let caller_identity = lifecycle.sealed_caller(current.process())?;
        let caller_start = lifecycle.start_fact(current.process())?;
        let generation = ledger.active_runtime_generation()?;
        let (caller_blueprint, caller_receipt) =
            ledger.active_started_root_runtime_facts(caller_start)?;
        if caller_receipt.generation() != generation
            || caller_blueprint.root_index != caller_receipt.root_index()
            || caller_blueprint.role != caller_receipt.role()
        {
            return Err(KernelStatus::StalePermit);
        }
        let caller_root_index = caller_receipt.root_index();
        let table = lifecycle.process_handle_table(current.process())?;
        let current_table_snapshot = table.snapshot_id();
        let waited_capability = *table.resolve(waited_handle, HandleType::Invocation, rights)?;
        let waited_invocation = waited_capability.object;
        let (reply, context, audit, immutable_request, expects_reply, bulk_terminal_disposition) = {
            let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
            let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
            let invocation_authority = InvocationAuthority::new(invocations, waits);
            (
                invocation_authority.reply_binding(waited_invocation)?,
                invocation_authority.call_context(waited_invocation)?,
                invocation_authority.audit_binding(waited_invocation)?,
                invocation_authority.request(waited_invocation)?,
                invocation_authority.expects_reply(waited_invocation)?,
                invocation_authority.bulk_terminal_disposition(waited_invocation)?,
            )
        };
        let provider_start = lifecycle.start_fact(reply.authority.provider)?;
        let (provider_blueprint, provider_receipt) =
            ledger.active_started_root_runtime_facts(provider_start)?;
        let provider_root_index = provider_receipt.root_index();
        let _ =
            formal_ordinary_invoke_client_handle(ledger, caller_root_index, provider_root_index)
                .ok_or(KernelStatus::OperationDenied)?;
        let health = ledger.health().ok_or(KernelStatus::WrongState)?;
        if health.generation != generation || health.ready_mask & (1u16 << provider_root_index) == 0
        {
            return Err(KernelStatus::WrongState);
        }
        let provider_handle = formal_provider_endpoint_contract(ledger, provider_root_index)
            .ok_or(KernelStatus::OperationDenied)?
            .0;
        if provider_receipt.generation() != generation
            || provider_blueprint.root_index != provider_root_index
            || provider_blueprint.role != provider_receipt.role()
            || provider_receipt.process() != provider_start.process
            || provider_receipt.thread() != provider_start.thread
            || provider_receipt.address_space() != provider_start.address_space
            || provider_receipt.expected_context() != provider_start.context
            || provider_receipt.prepared_lifecycle_epoch() != provider_start.lifecycle_epoch
            || provider_receipt.launch_operation() != provider_start.launch
            || provider_receipt.final_layout_digest() != provider_start.initial_layout_seal_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        let provider_identity = lifecycle.sealed_caller(reply.authority.provider)?;
        let provider_table = lifecycle.process_handle_table(reply.authority.provider)?;
        let provider_table_snapshot = provider_table.snapshot_id();
        let canonical_provider_endpoint = provider_table
            .resolve(
                provider_handle,
                HandleType::Endpoint,
                canonical_mm_provider_wait_rights(),
            )?
            .object;
        let route = {
            let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
            let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
            EndpointAuthority::new(endpoints, waits).route(canonical_provider_endpoint)?
        };
        validate_formal_provider_endpoint_route(
            ledger,
            provider_root_index,
            provider_handle,
            route,
            provider_identity.process,
            provider_identity,
        )?;
        validate_formal_ordinary_invocation_wait_provenance(
            ledger,
            caller_root_index,
            provider_root_index,
            caller_identity,
            route,
            provider_identity,
            canonical_provider_endpoint,
            reply,
            context,
            audit,
            immutable_request,
            expects_reply,
            bulk_terminal_disposition,
        )?;
        validate_formal_ordinary_invocation_wait_policy(
            ledger,
            route,
            immutable_request,
            bulk_terminal_disposition,
        )?;
        // Write the observation in its caller-owned final slot; do not return this aggregate.
        unsafe {
            core::ptr::addr_of_mut!((*output).current_process).write(current.process());
            core::ptr::addr_of_mut!((*output).current_execution_thread).write(current.thread());
            core::ptr::addr_of_mut!((*output).current_address_space_satp)
                .write(current.address_space_satp());
            core::ptr::addr_of_mut!((*output).current_frame).write(current.frame());
            core::ptr::addr_of_mut!((*output).current_kernel_stack_top)
                .write(current.kernel_stack_top());
            core::ptr::addr_of_mut!((*output).generation).write(generation);
            core::ptr::addr_of_mut!((*output).caller_start).write(caller_start);
            core::ptr::addr_of_mut!((*output).caller_root_index).write(caller_root_index);
            core::ptr::addr_of_mut!((*output).current_table_snapshot).write(current_table_snapshot);
            core::ptr::addr_of_mut!((*output).waited_handle).write(waited_handle);
            core::ptr::addr_of_mut!((*output).waited_capability).write(waited_capability);
            core::ptr::addr_of_mut!((*output).waited_invocation).write(waited_invocation);
            core::ptr::addr_of_mut!((*output).reply).write(reply);
            core::ptr::addr_of_mut!((*output).context).write(context);
            core::ptr::addr_of_mut!((*output).audit).write(audit);
            core::ptr::addr_of_mut!((*output).immutable_request).write(immutable_request);
            core::ptr::addr_of_mut!((*output).expects_reply).write(expects_reply);
            core::ptr::addr_of_mut!((*output).bulk_terminal_disposition)
                .write(bulk_terminal_disposition);
            core::ptr::addr_of_mut!((*output).provider_root_index).write(provider_root_index);
            core::ptr::addr_of_mut!((*output).provider_start).write(provider_start);
            core::ptr::addr_of_mut!((*output).provider_identity).write(provider_identity);
            core::ptr::addr_of_mut!((*output).provider_table_snapshot)
                .write(provider_table_snapshot);
            core::ptr::addr_of_mut!((*output).canonical_provider_endpoint)
                .write(canonical_provider_endpoint);
            core::ptr::addr_of_mut!((*output).route).write(route);
        }
        Ok(caller_root_index)
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_ordinary_invocation_cancel_into(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
        output: *mut PreparedFormalOrdinaryInvocationCancel,
    ) -> Result<(), KernelStatus> {
        let observation_slot = core::ptr::addr_of_mut!((*output).observation);
        let caller_root_index = Self::preflight_formal_ordinary_invocation_observation_into(
            target,
            execution,
            request.target,
            INVOCATION_CANCEL,
            observation_slot,
        )?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let waited_handle =
            validate_formal_ordinary_invocation_cancel_request(ledger, caller_root_index, request)?;
        let observation = &*observation_slot;
        if waited_handle != observation.waited_handle {
            return Err(KernelStatus::StalePermit);
        }
        let now = Self::formal_boot_now(target)?;
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let (caller_table, provider_table) = lifecycle.live_tables_mut(
            observation.current_process,
            observation.provider_identity.process,
        )?;
        let endpoints = &mut *core::ptr::addr_of_mut!((*target).endpoints);
        let invocations = &mut *core::ptr::addr_of_mut!((*target).invocations);
        let replies = &mut *core::ptr::addr_of_mut!((*target).replies);
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        let carrier = core::ptr::addr_of_mut!((*output).prepared);
        crate::lifecycle::PreparedCancelWithBulkTerminal::initialize_empty_bulk(carrier);
        ipc.prepare_cancel_attempt_into(
            caller_table,
            provider_table,
            waited_handle,
            now,
            crate::lifecycle::PreparedCancelWithBulkTerminal::cancel_slot(carrier),
        )
    }

    #[cfg(target_arch = "riscv64")]
    #[inline(never)]
    pub(crate) unsafe fn prepare_formal_ordinary_cancel_bulk_terminal_in_place(
        target: *mut Self,
        prepared: *mut PreparedFormalOrdinaryInvocationCancel,
    ) -> Result<(), KernelStatus> {
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
        let views = &*core::ptr::addr_of!((*target).fault);
        let resident = (&mut *core::ptr::addr_of_mut!((*target).resident)).authority_mut()?;
        lifecycle.prepare_cancel_bulk_terminal_in_place(
            objects,
            views,
            resident,
            core::ptr::addr_of_mut!((*prepared).prepared),
        )
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn abort_formal_ordinary_invocation_cancel_in_place(
        target: *mut Self,
        prepared: *mut PreparedFormalOrdinaryInvocationCancel,
    ) {
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let endpoints = &mut *core::ptr::addr_of_mut!((*target).endpoints);
        let invocations = &mut *core::ptr::addr_of_mut!((*target).invocations);
        let replies = &mut *core::ptr::addr_of_mut!((*target).replies);
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
        let resident = (&mut *core::ptr::addr_of_mut!((*target).resident))
            .authority_mut()
            .expect("prepared Cancel retains resident authority");
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        lifecycle.abort_cancel_with_bulk_terminal_in_place(
            &mut ipc,
            objects,
            resident,
            core::ptr::addr_of_mut!((*prepared).prepared),
        );
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn revalidate_formal_ordinary_invocation_cancel(
        target: *mut Self,
        prepared: &PreparedFormalOrdinaryInvocationCancel,
    ) -> Result<(), KernelStatus> {
        let observation = &prepared.observation;
        let (current, is_mm) = Self::validate_formal_current_active_root_trap(target)?;
        if is_mm
            || current.process() != observation.current_process
            || current.thread() != observation.current_execution_thread
            || current.address_space_satp() != observation.current_address_space_satp
            || current.frame() != observation.current_frame
            || current.kernel_stack_top() != observation.current_kernel_stack_top
        {
            return Err(KernelStatus::StalePermit);
        }
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        if ledger.active_runtime_generation()? != observation.generation {
            return Err(KernelStatus::StalePermit);
        }
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        if lifecycle.start_fact(observation.current_process)? != observation.caller_start
            || lifecycle.sealed_caller(observation.current_process)? != observation.context.origin
        {
            return Err(KernelStatus::StalePermit);
        }
        let provider_handle = observation.validate_provider_snapshot(lifecycle, ledger)?;
        let (caller_table, provider_table) = lifecycle.live_tables_mut(
            observation.current_process,
            observation.provider_identity.process,
        )?;
        let caller_table = caller_table as *const HandleTable<MAX_HANDLES_PER_PROCESS>;
        let provider_table = provider_table as *const HandleTable<MAX_HANDLES_PER_PROCESS>;
        if *(*caller_table).resolve(
            observation.waited_handle,
            HandleType::Invocation,
            INVOCATION_CANCEL,
        )? != observation.waited_capability
        {
            return Err(KernelStatus::StalePermit);
        }
        let endpoints = &mut *core::ptr::addr_of_mut!((*target).endpoints);
        let invocations = &mut *core::ptr::addr_of_mut!((*target).invocations);
        let replies = &mut *core::ptr::addr_of_mut!((*target).replies);
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        let live_route = EndpointAuthority::new(endpoints, waits)
            .route(observation.canonical_provider_endpoint)?;
        validate_formal_provider_endpoint_route(
            ledger,
            observation.provider_root_index,
            provider_handle,
            live_route,
            observation.provider_identity.process,
            observation.provider_identity,
        )?;
        let invocation_authority = InvocationAuthority::new(invocations, waits);
        let live_reply = invocation_authority.reply_binding(observation.waited_invocation)?;
        let live_context = invocation_authority.call_context(observation.waited_invocation)?;
        let live_audit = invocation_authority.audit_binding(observation.waited_invocation)?;
        let live_request = invocation_authority.request(observation.waited_invocation)?;
        let live_expects_reply =
            invocation_authority.expects_reply(observation.waited_invocation)?;
        let live_bulk =
            invocation_authority.bulk_terminal_disposition(observation.waited_invocation)?;
        if live_route != observation.route
            || live_reply != observation.reply
            || live_context != observation.context
            || live_audit != observation.audit
            || live_request != observation.immutable_request
            || live_expects_reply != observation.expects_reply
            || live_bulk != observation.bulk_terminal_disposition
        {
            return Err(KernelStatus::StalePermit);
        }
        validate_formal_ordinary_invocation_wait_provenance(
            ledger,
            observation.caller_root_index,
            observation.provider_root_index,
            observation.context.origin,
            live_route,
            observation.audit.provider_identity,
            observation.canonical_provider_endpoint,
            live_reply,
            live_context,
            live_audit,
            live_request,
            live_expects_reply,
            live_bulk,
        )?;
        validate_formal_ordinary_invocation_wait_policy(
            ledger,
            live_route,
            live_request,
            live_bulk,
        )?;
        let objects = &*core::ptr::addr_of!((*target).objects);
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        lifecycle.revalidate_cancel_with_bulk_terminal(
            &mut ipc,
            &*caller_table,
            &*provider_table,
            objects,
            &prepared.prepared,
        )
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_ordinary_invocation_cancel_in_place(
        target: *mut Self,
        prepared: *mut PreparedFormalOrdinaryInvocationCancel,
        output: *mut WakeBatch<PRODUCTION_THREAD_SLOTS>,
    ) {
        let observation = &*core::ptr::addr_of!((*prepared).observation);
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let (_, provider_table) = lifecycle
            .live_tables_mut(
                observation.current_process,
                observation.provider_identity.process,
            )
            .expect("prepared ordinary Cancel must retain both live tables");
        let provider_table = provider_table as *mut HandleTable<MAX_HANDLES_PER_PROCESS>;
        let endpoints = &mut *core::ptr::addr_of_mut!((*target).endpoints);
        let invocations = &mut *core::ptr::addr_of_mut!((*target).invocations);
        let replies = &mut *core::ptr::addr_of_mut!((*target).replies);
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
        let resident = (&mut *core::ptr::addr_of_mut!((*target).resident))
            .authority_mut()
            .expect("prepared Cancel retains resident authority");
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        lifecycle.commit_cancel_with_bulk_terminal_in_place(
            &mut ipc,
            &mut *provider_table,
            objects,
            resident,
            core::ptr::addr_of_mut!((*prepared).prepared),
            output,
        );
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_ordinary_invocation_take_result_into(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
        output: *mut PreparedFormalOrdinaryInvocationTakeResult,
    ) -> Result<(), KernelStatus> {
        let observation_slot = core::ptr::addr_of_mut!((*output).observation);
        let caller_root_index = unsafe {
            Self::preflight_formal_ordinary_invocation_observation_into(
                target,
                execution,
                request.target,
                INVOCATION_TAKE_RESULT,
                observation_slot,
            )
        }?;
        let observation = unsafe { &*observation_slot };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let (_, local_va, capacity) = validate_formal_ordinary_invocation_take_result_request(
            ledger,
            caller_root_index,
            request,
        )?;
        let now = unsafe { Self::formal_boot_now(target) }?;
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let table = lifecycle.process_handle_table(observation.current_process)?;
        if table.snapshot_id() != observation.current_table_snapshot {
            return Err(KernelStatus::StalePermit);
        }
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        let prepared =
            ipc.prepare_take_result_delivery(table, objects, observation.waited_handle, now)?;
        let encoded_len = prepared.encoded().len();
        if encoded_len > capacity {
            ipc.abort_take_result(prepared);
            return Err(KernelStatus::InvalidUserBuffer);
        }
        unsafe {
            core::ptr::addr_of_mut!((*output).prepared).write(prepared);
            core::ptr::addr_of_mut!((*output).now).write(now);
            core::ptr::addr_of_mut!((*output).local_va).write(local_va);
            core::ptr::addr_of_mut!((*output).encoded_len).write(encoded_len);
        }
        Ok(())
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn abort_formal_ordinary_invocation_take_result_in_place(
        target: *mut Self,
        prepared: *mut PreparedFormalOrdinaryInvocationTakeResult,
    ) {
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        ipc.abort_take_result(unsafe { core::ptr::addr_of!((*prepared).prepared).read() });
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn revalidate_formal_ordinary_invocation_take_result(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        table: &HandleTable<MAX_HANDLES_PER_PROCESS>,
        prepared: &PreparedFormalOrdinaryInvocationTakeResult,
    ) -> Result<(), KernelStatus> {
        let observation = &prepared.observation;
        observation.validate_current_table(execution, table)?;
        if *table.resolve(
            observation.waited_handle,
            HandleType::Invocation,
            INVOCATION_TAKE_RESULT,
        )? != observation.waited_capability
        {
            return Err(KernelStatus::StalePermit);
        }
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        if ledger.active_runtime_generation()? != observation.generation {
            return Err(KernelStatus::StalePermit);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        if lifecycle.start_fact(observation.current_process)? != observation.caller_start
            || lifecycle.sealed_caller(observation.current_process)? != observation.context.origin
        {
            return Err(KernelStatus::StalePermit);
        }
        let provider_handle = observation.validate_provider_snapshot(lifecycle, ledger)?;
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let live_route = EndpointAuthority::new(endpoints, waits)
            .route(observation.canonical_provider_endpoint)?;
        validate_formal_provider_endpoint_route(
            ledger,
            observation.provider_root_index,
            provider_handle,
            live_route,
            observation.provider_identity.process,
            observation.provider_identity,
        )?;
        let invocation_authority = InvocationAuthority::new(invocations, waits);
        let live_reply = invocation_authority.reply_binding(observation.waited_invocation)?;
        let live_context = invocation_authority.call_context(observation.waited_invocation)?;
        let live_audit = invocation_authority.audit_binding(observation.waited_invocation)?;
        let live_request = invocation_authority.request(observation.waited_invocation)?;
        let live_expects_reply =
            invocation_authority.expects_reply(observation.waited_invocation)?;
        let live_bulk =
            invocation_authority.bulk_terminal_disposition(observation.waited_invocation)?;
        if live_route != observation.route
            || live_reply != observation.reply
            || live_context != observation.context
            || live_audit != observation.audit
            || live_request != observation.immutable_request
            || live_expects_reply != observation.expects_reply
            || live_bulk != observation.bulk_terminal_disposition
        {
            return Err(KernelStatus::StalePermit);
        }
        validate_formal_ordinary_invocation_wait_provenance(
            ledger,
            observation.caller_root_index,
            observation.provider_root_index,
            observation.context.origin,
            live_route,
            observation.audit.provider_identity,
            observation.canonical_provider_endpoint,
            live_reply,
            live_context,
            live_audit,
            live_request,
            live_expects_reply,
            live_bulk,
        )?;
        validate_formal_ordinary_invocation_wait_policy(
            ledger,
            live_route,
            live_request,
            live_bulk,
        )?;
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        let revalidated = ipc.prepare_take_result_delivery(
            table,
            objects,
            observation.waited_handle,
            prepared.now,
        )?;
        let matches = revalidated.encoded() == prepared.prepared.encoded();
        ipc.abort_take_result(revalidated);
        if !matches {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_ordinary_invocation_take_result_in_place(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        table: &mut HandleTable<MAX_HANDLES_PER_PROCESS>,
        prepared: *mut PreparedFormalOrdinaryInvocationTakeResult,
    ) -> usize {
        let prepared = unsafe { &mut *prepared };
        prepared
            .observation
            .validate_current_table(execution, table)
            .unwrap_or_else(|_| production_boot_fatal());
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        let committed = ipc.commit_take_result_delivery(table, objects, unsafe {
            core::ptr::addr_of!(prepared.prepared).read()
        });
        if committed.1 != prepared.encoded_len {
            production_boot_fatal();
        }
        committed.1
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_ordinary_invocation_close(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
    ) -> Result<PreparedFormalOrdinaryInvocationClose, KernelStatus> {
        // Close releases a local observation; neither a live provider nor its invocation policy
        // grants that authority. The terminal current-root proof also covers Unhealthy cleanup.
        let (current, receipt) =
            unsafe { Self::validate_formal_current_terminal_root_trap(target) }?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let handle = validate_formal_ordinary_invocation_close_request(
            ledger,
            receipt.root_index(),
            request,
        )?;
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let caller_start = lifecycle.start_fact(current.process())?;
        let table = lifecycle.process_handle_table(current.process())?;
        let current_table_snapshot = table.snapshot_id();
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        let prepared = ipc.prepare_invocation_close(table, handle)?;
        Ok(PreparedFormalOrdinaryInvocationClose {
            current,
            caller_start,
            current_table_snapshot,
            prepared,
        })
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn abort_formal_ordinary_invocation_close(
        target: *mut Self,
        prepared: PreparedFormalOrdinaryInvocationClose,
    ) {
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        ipc.abort_invocation_close(prepared.prepared);
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn revalidate_formal_ordinary_invocation_close(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        table: &HandleTable<MAX_HANDLES_PER_PROCESS>,
        prepared: &PreparedFormalOrdinaryInvocationClose,
    ) -> Result<(), KernelStatus> {
        prepared.validate_current_table(execution, table)?;
        unsafe {
            Self::validate_formal_current_terminal_root_trap_against(target, &prepared.current)
        }?;
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        if lifecycle.start_fact(prepared.current.process())? != prepared.caller_start {
            return Err(KernelStatus::StalePermit);
        }
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        ipc.revalidate_invocation_close(table, &prepared.prepared)
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_ordinary_invocation_close(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        table: &mut HandleTable<MAX_HANDLES_PER_PROCESS>,
        prepared: PreparedFormalOrdinaryInvocationClose,
    ) {
        prepared
            .validate_current_table(execution, table)
            .unwrap_or_else(|_| production_boot_fatal());
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        ipc.commit_invocation_close(table, objects, prepared.prepared);
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_active_provider_receive_into(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
        output: *mut PreparedFormalActiveProviderReceive,
    ) -> Result<(), KernelStatus> {
        let (current, generation, current_identity, provider_root_index) =
            unsafe { validate_formal_current_active_provider_service_trap(target, execution) }?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let (local_va, capacity) =
            validate_formal_active_provider_receive_request(ledger, provider_root_index, request)?;
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let current_start = lifecycle.start_fact(current.process())?;
        let table = lifecycle.process_handle_table(current.process())?;
        let current_table_snapshot = table.snapshot_id();
        let endpoint_capability =
            *table.resolve(request.target, HandleType::Endpoint, ENDPOINT_RECEIVE)?;
        let route = {
            let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
            let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
            EndpointAuthority::new(endpoints, waits).route(endpoint_capability.object)?
        };
        validate_formal_provider_endpoint_route(
            ledger,
            provider_root_index,
            request.target,
            route,
            current.process(),
            current_identity,
        )?;
        let now = unsafe { Self::formal_boot_now(target) }?;
        let reply_revocation = minted_revocation(now);
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let objects = unsafe { &*core::ptr::addr_of!((*target).objects) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        let prepared = PreparedFormalActiveProviderReceive::prepared_slot(output);
        ipc.prepare_bounded_receive_into::<_, MAX_HANDLES_PER_PROCESS, 4, 6>(
            table,
            objects,
            request.target,
            current.process(),
            now,
            reply_revocation,
            prepared,
        )?;
        drop(ipc);
        let prepared_ref = unsafe { &*prepared };
        Self::validate_formal_bulk_provider_receive(
            target,
            provider_root_index,
            generation,
            endpoint_capability.object,
            route,
            prepared_ref,
        )?;
        let encoded_len = match prepared_ref.encoded_envelope() {
            Some(encoded) => {
                let envelope = ReceivedInvocationEnvelope::decode(encoded)?;
                let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
                validate_formal_active_provider_received_invocation(
                    lifecycle,
                    ledger,
                    provider_root_index,
                    generation,
                    endpoint_capability.object,
                    route,
                    envelope,
                )?;
                if encoded.len() > capacity {
                    return Err(KernelStatus::InvalidUserBuffer);
                }
                encoded.len()
            }
            None => 0,
        };
        unsafe {
            core::ptr::addr_of_mut!((*output).bulk_terminal).write(MaybeUninit::uninit());
            core::ptr::addr_of_mut!((*output).has_bulk_terminal).write(false);
            core::ptr::addr_of_mut!((*output).current_process).write(current.process());
            core::ptr::addr_of_mut!((*output).current_execution_thread).write(current.thread());
            core::ptr::addr_of_mut!((*output).current_address_space)
                .write(current_start.address_space);
            core::ptr::addr_of_mut!((*output).current_address_space_satp)
                .write(current.address_space_satp());
            core::ptr::addr_of_mut!((*output).current_lifecycle_epoch)
                .write(current_start.lifecycle_epoch);
            core::ptr::addr_of_mut!((*output).current_frame).write(current.frame());
            core::ptr::addr_of_mut!((*output).current_kernel_stack_top)
                .write(current.kernel_stack_top());
            core::ptr::addr_of_mut!((*output).generation).write(generation);
            core::ptr::addr_of_mut!((*output).provider_root_index).write(provider_root_index);
            core::ptr::addr_of_mut!((*output).current_table_snapshot).write(current_table_snapshot);
            core::ptr::addr_of_mut!((*output).canonical_provider_endpoint)
                .write(endpoint_capability.object);
            core::ptr::addr_of_mut!((*output).route).write(route);
            core::ptr::addr_of_mut!((*output).endpoint_handle).write(request.target);
            core::ptr::addr_of_mut!((*output).reply_revocation).write(reply_revocation);
            core::ptr::addr_of_mut!((*output).now).write(now);
            core::ptr::addr_of_mut!((*output).local_va).write(local_va);
            core::ptr::addr_of_mut!((*output).encoded_len).write(encoded_len);
        }
        Ok(())
    }

    /// Read the immutable Start provenance and the exact reserved Borrow before delivery or
    /// terminal preparation. No provider-supplied descriptor can replace these facts.
    #[cfg(target_arch = "riscv64")]
    unsafe fn validate_formal_bulk_provider_receive(
        target: *mut Self,
        root: u32,
        generation: BootGenerationId,
        endpoint: ObjectRef,
        route: EndpointRoute,
        prepared: &PreparedBoundedReceive<4, 6, PRODUCTION_THREAD_SLOTS>,
    ) -> Result<(), KernelStatus> {
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        if root == shared::system_boot::C3_MM_ROOT_INDEX
            || !formal_root_receives_service_calls(ledger, root)
        {
            return Ok(());
        }
        let invocation = match prepared.outcome() {
            PreparedBoundedReceiveOutcome::Delivered { invocation, .. }
            | PreparedBoundedReceiveOutcome::NeedsBulkTerminal { invocation, .. } => invocation,
            PreparedBoundedReceiveOutcome::WouldBlock => return Ok(()),
        };
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let invocations = &mut *core::ptr::addr_of_mut!((*target).invocations);
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        let authority = InvocationAuthority::new(invocations, waits);
        let reply = authority.reply_binding(invocation)?;
        let start = lifecycle.start_fact(reply.caller)?;
        let (blueprint, receipt) = ledger.active_started_root_runtime_facts(start)?;
        if receipt.generation() != generation
            || formal_ordinary_invoke_client_handle(ledger, blueprint.root_index, root).is_none()
            || receipt.root_index() != blueprint.root_index
            || receipt.role() != blueprint.role
        {
            return Err(KernelStatus::StalePermit);
        }
        let request = authority.request(invocation)?;
        let disposition = authority.bulk_terminal_disposition(invocation)?;
        validate_formal_ordinary_invocation_wait_provenance(
            ledger,
            blueprint.root_index,
            root,
            lifecycle.sealed_caller(reply.caller)?,
            route,
            lifecycle.sealed_caller(route.provider)?,
            endpoint,
            reply,
            authority.call_context(invocation)?,
            authority.audit_binding(invocation)?,
            request,
            authority.expects_reply(invocation)?,
            disposition,
        )?;
        validate_formal_ordinary_invocation_wait_policy(ledger, route, request, disposition)?;
        if let Some(required_rights) = formal_service_bulk_rights(ledger, root, request.operation) {
            let objects = &*core::ptr::addr_of!((*target).objects);
            let buffer = objects
                .bulk_buffer_for_invocation(invocation)?
                .ok_or(KernelStatus::StalePermit)?;
            let table = lifecycle.process_handle_table(route.provider)?;
            let (handle, rights) = crate::capability::preflight_borrowed_request_attachment(
                table, invocation, buffer,
            )?;
            if rights != required_rights {
                return Err(KernelStatus::StalePermit);
            }
            if let Some(encoded) = prepared.encoded_envelope() {
                let envelope = ReceivedInvocationEnvelope::decode(encoded)?;
                if envelope.attachments[0] != handle {
                    return Err(KernelStatus::StalePermit);
                }
                if root == shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX {
                    let decoded = shared::entropy_source::EntropySourceRequest::decode(envelope)
                        .map_err(|_| KernelStatus::StalePermit)?;
                    if decoded.buffer_offset() != request.descriptor_words[0]
                        || decoded.buffer() != handle
                    {
                        return Err(KernelStatus::StalePermit);
                    }
                }
                use crate::objects::BulkBufferLocalWindowAccess;
                objects.describe_local_bulk_buffer(
                    buffer,
                    route.provider,
                    lifecycle.start_fact(route.provider)?.address_space,
                )?;
            }
        }
        Ok(())
    }

    /// Prepare mapping/custody cleanup in the same trap scratch, before wake or user-copy gates.
    #[cfg(target_arch = "riscv64")]
    #[inline(never)]
    pub(crate) unsafe fn prepare_formal_provider_receive_bulk_terminal_in_place(
        target: *mut Self,
        prepared: *mut PreparedFormalActiveProviderReceive,
    ) -> Result<(), KernelStatus> {
        let prepared = &mut *prepared;
        let PreparedBoundedReceiveOutcome::NeedsBulkTerminal {
            invocation,
            cause,
            status,
        } = prepared.outcome()
        else {
            return Ok(());
        };
        if prepared.has_bulk_terminal {
            return Err(KernelStatus::WrongState);
        }
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        // The table is a disjoint publication-owned projection; lifecycle owns the VM proofs.
        let table = lifecycle.process_handle_table(prepared.current_process)?
            as *const HandleTable<MAX_HANDLES_PER_PROCESS>;
        let endpoints = &mut *core::ptr::addr_of_mut!((*target).endpoints);
        let invocations = &mut *core::ptr::addr_of_mut!((*target).invocations);
        let replies = &mut *core::ptr::addr_of_mut!((*target).replies);
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
        let views = &*core::ptr::addr_of!((*target).fault);
        let resident = (&mut *core::ptr::addr_of_mut!((*target).resident)).authority_mut()?;
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        match cause {
            crate::invocation::InvocationTerminalCause::Deadline => lifecycle
                .prepare_expire_with_bulk_terminal_current_provider_into(
                    &mut ipc,
                    &*table,
                    objects,
                    views,
                    resident,
                    invocation,
                    prepared.now,
                    prepared.bulk_terminal.as_mut_ptr(),
                )?,
            crate::invocation::InvocationTerminalCause::TransportFailure => lifecycle
                .prepare_transport_failure_with_bulk_terminal_current_provider_into(
                    &mut ipc,
                    &*table,
                    objects,
                    views,
                    resident,
                    invocation,
                    status,
                    prepared.now,
                    prepared.bulk_terminal.as_mut_ptr(),
                )?,
            _ => return Err(KernelStatus::StalePermit),
        }
        prepared.has_bulk_terminal = true;
        Ok(())
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn abort_formal_active_provider_receive_in_place(
        target: *mut Self,
        prepared: *mut PreparedFormalActiveProviderReceive,
    ) {
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        let outer = &mut *prepared;
        if outer.has_bulk_terminal {
            outer.has_bulk_terminal = false;
            let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
            let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
            let resident = (&mut *core::ptr::addr_of_mut!((*target).resident))
                .authority_mut()
                .expect("prepared Receive retains resident authority");
            lifecycle.abort_transport_with_bulk_terminal_in_place(
                &mut ipc,
                objects,
                resident,
                outer.bulk_terminal.as_mut_ptr(),
            );
        }
        let prepared = PreparedFormalActiveProviderReceive::prepared_slot(prepared);
        unsafe { ipc.abort_bounded_receive_in_place(prepared) };
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn revalidate_formal_active_provider_receive(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        table: &HandleTable<MAX_HANDLES_PER_PROCESS>,
        prepared: &PreparedFormalActiveProviderReceive,
    ) -> Result<(), KernelStatus> {
        if execution.process() != prepared.current_process
            || execution.thread() != prepared.current_execution_thread
            || execution.address_space_satp() != prepared.current_address_space_satp
            || execution.frame() != prepared.current_frame
            || execution.kernel_stack_top() != prepared.current_kernel_stack_top
            || table.snapshot_id() != prepared.current_table_snapshot
        {
            return Err(KernelStatus::StalePermit);
        }
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        if ledger.active_runtime_generation()? != prepared.generation
            || ledger.pending_source_release().is_some()
            || unsafe { &*core::ptr::addr_of!((*target).boot) }.handoff_phase()
                != BootMemoryHandoffPhase::Committed
            || unsafe { &*core::ptr::addr_of!((*target).memory_control) }.phase()
                != MemoryControlPhase::Active
        {
            return Err(KernelStatus::StalePermit);
        }
        if ledger.health().ok_or(KernelStatus::WrongState)?.ready_mask
            & (1u16 << prepared.provider_root_index)
            == 0
            || formal_provider_endpoint_contract(ledger, prepared.provider_root_index).map(|c| c.0)
                != Some(prepared.endpoint_handle)
        {
            return Err(KernelStatus::StalePermit);
        }
        let endpoint_capability = *table.resolve(
            prepared.endpoint_handle,
            HandleType::Endpoint,
            ENDPOINT_RECEIVE,
        )?;
        if endpoint_capability.object != prepared.canonical_provider_endpoint {
            return Err(KernelStatus::StalePermit);
        }
        let live_route = {
            let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
            let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
            EndpointAuthority::new(endpoints, waits).route(endpoint_capability.object)?
        };
        if live_route != prepared.route || live_route.provider != execution.process() {
            return Err(KernelStatus::StalePermit);
        }
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let objects = unsafe { &*core::ptr::addr_of!((*target).objects) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        ipc.revalidate_bounded_receive::<_, MAX_HANDLES_PER_PROCESS, 4, 6>(
            table,
            objects,
            &prepared.prepared,
        )?;
        drop(ipc);
        Self::validate_formal_bulk_provider_receive(
            target,
            prepared.provider_root_index,
            prepared.generation,
            prepared.canonical_provider_endpoint,
            prepared.route,
            &prepared.prepared,
        )?;
        if prepared.has_bulk_terminal {
            let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
            let endpoints = &mut *core::ptr::addr_of_mut!((*target).endpoints);
            let invocations = &mut *core::ptr::addr_of_mut!((*target).invocations);
            let replies = &mut *core::ptr::addr_of_mut!((*target).replies);
            let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
            let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
            lifecycle.revalidate_transport_with_bulk_terminal(
                &mut ipc,
                table,
                objects,
                prepared.bulk_terminal.assume_init_ref(),
            )?;
        } else if matches!(
            prepared.outcome(),
            PreparedBoundedReceiveOutcome::NeedsBulkTerminal { .. }
        ) {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_active_provider_receive_in_place(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        table: &mut HandleTable<MAX_HANDLES_PER_PROCESS>,
        prepared: *mut PreparedFormalActiveProviderReceive,
        output: *mut crate::ipc_core::BoundedReceiveCommitOutcome<PRODUCTION_THREAD_SLOTS>,
    ) {
        let prepared = unsafe { &mut *prepared };
        if execution.process() != prepared.current_process
            || execution.thread() != prepared.current_execution_thread
            || execution.address_space_satp() != prepared.current_address_space_satp
            || execution.frame() != prepared.current_frame
            || execution.kernel_stack_top() != prepared.current_kernel_stack_top
        {
            production_boot_fatal();
        }
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        if prepared.has_bulk_terminal {
            prepared.has_bulk_terminal = false;
            let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
            let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
            let resident = (&mut *core::ptr::addr_of_mut!((*target).resident))
                .authority_mut()
                .expect("prepared Receive retains resident authority");
            let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
            let wakes = lifecycle.commit_transport_with_bulk_terminal_in_place(
                &mut ipc,
                table,
                objects,
                resident,
                prepared.bulk_terminal.as_mut_ptr(),
            );
            // Keep the completed head queued. The next bounded Receive removes it and retains
            // the Endpoint's level readiness; no second fallible prepare follows terminal effects.
            output.write(crate::ipc_core::BoundedReceiveCommitOutcome::would_block(
                wakes,
            ));
            return;
        }
        let objects = unsafe { &*core::ptr::addr_of!((*target).objects) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        unsafe {
            ipc.commit_bounded_receive_in_place(
                table,
                objects,
                PreparedFormalActiveProviderReceive::prepared_slot(
                    prepared as *mut PreparedFormalActiveProviderReceive,
                ),
                output,
            )
        };
        let committed = unsafe { &*output };
        if committed.delivered() {
            if committed.envelope_bytes() != prepared.encoded_len {
                production_boot_fatal();
            }
        } else if prepared.encoded_len != 0 {
            production_boot_fatal();
        }
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_active_provider_reply_into(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
        output: *mut PreparedFormalActiveProviderReply,
    ) -> Result<(), KernelStatus> {
        let (current, generation, current_identity, provider_root_index) =
            unsafe { validate_formal_current_active_provider_service_trap(target, execution) }?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let now = unsafe { Self::formal_boot_now(target) }?;
        let reply_handle = request.target;
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let current_table = lifecycle.process_handle_table(current.process())?;
        let reply_capability =
            *current_table.resolve(reply_handle, HandleType::Reply, REPLY_USE)?;
        let (invocation, live_reply, live_context, live_audit, live_request, live_expects_reply) = {
            let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
            let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
            let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
            let (invocation, _) =
                replies.binding_for_use(reply_capability.object, current.process())?;
            let invocation_authority = InvocationAuthority::new(invocations, waits);
            (
                invocation,
                invocation_authority.reply_binding(invocation)?,
                invocation_authority.call_context(invocation)?,
                invocation_authority.audit_binding(invocation)?,
                invocation_authority.request(invocation)?,
                invocation_authority.expects_reply(invocation)?,
            )
        };
        let reply_request = if provider_root_index == shared::system_boot::C3_MM_ROOT_INDEX {
            let (_, reply) = validate_formal_active_mm_reply_request(request)?;
            ReplyRequest {
                provider: current.process(),
                now,
                provider_status: reply.provider_status as u32,
                inline: reply.inline,
                descriptor: reply.descriptor,
                attachment_count: reply.attachment_count,
            }
        } else if provider_root_index == shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX {
            let (_, status, inline) =
                validate_formal_block_reply_request(request, live_request.operation)?;
            ReplyRequest {
                provider: current.process(),
                now,
                provider_status: status as u32,
                inline,
                descriptor: RawHandle::INVALID,
                attachment_count: 0,
            }
        } else if provider_root_index == shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX
            && live_request.operation == shared::entropy_source::ENTROPY_SOURCE_OPERATION_FILL_BATCH
        {
            let (_, status, inline) = validate_formal_entropy_source_reply_request(request)?;
            ReplyRequest {
                provider: current.process(),
                now,
                provider_status: status as u32,
                inline,
                descriptor: RawHandle::INVALID,
                attachment_count: 0,
            }
        } else {
            #[cfg(feature = "c4-memory-import")]
            {
                if !c4_services::is_provider(ledger.runtime_root_role(provider_root_index)?) {
                    return Err(KernelStatus::OperationDenied);
                }
                c4_services::reply_request(request, current.process(), now)?
            }
            #[cfg(not(feature = "c4-memory-import"))]
            return Err(KernelStatus::OperationDenied);
        };
        let caller_process = live_context.origin.process;
        let caller_start = lifecycle.start_fact(caller_process)?;
        let (caller_blueprint, caller_receipt) = {
            if provider_root_index == shared::system_boot::C3_MM_ROOT_INDEX
                && live_request.operation == MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW
            {
                ledger.active_bulk_window_owner_runtime_facts(caller_start)?
            } else if provider_root_index == shared::system_boot::C3_MM_ROOT_INDEX
                && live_request.operation == MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW
            {
                ledger.active_pre_ready_root_runtime_facts(caller_start)?
            } else {
                ledger.active_started_root_runtime_facts(caller_start)?
            }
        };
        if caller_receipt.generation() != generation {
            return Err(KernelStatus::StalePermit);
        }
        let caller_identity = lifecycle.sealed_caller(caller_process)?;
        let (caller_subject_generation, caller_role) = match caller_identity.subject {
            crate::lifecycle::ExecutionSubject::BootRoot { generation, role } => (generation, role),
            crate::lifecycle::ExecutionSubject::User(_)
            | crate::lifecycle::ExecutionSubject::System { .. } => {
                return Err(KernelStatus::OperationDenied);
            }
        };
        let caller_issuer_generation = match caller_identity.issuer {
            crate::lifecycle::PermitIssuer::BootServiceSet { generation } => generation,
            crate::lifecycle::PermitIssuer::Assembler { .. } => {
                return Err(KernelStatus::OperationDenied);
            }
        };
        if caller_subject_generation != generation
            || caller_issuer_generation != generation
            || caller_blueprint.root_index != caller_receipt.root_index()
            || caller_blueprint.role != caller_receipt.role()
            || formal_ordinary_invoke_client_handle(
                ledger,
                caller_blueprint.root_index,
                provider_root_index,
            )
            .is_none()
            || caller_role != caller_blueprint.role
        {
            return Err(KernelStatus::StalePermit);
        }
        let canonical_provider_endpoint = current_table
            .resolve(
                formal_provider_endpoint_contract(ledger, provider_root_index)
                    .ok_or(KernelStatus::OperationDenied)?
                    .0,
                HandleType::Endpoint,
                canonical_mm_provider_wait_rights(),
            )?
            .object;
        let route = {
            let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
            let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
            EndpointAuthority::new(endpoints, waits).route(canonical_provider_endpoint)?
        };
        validate_formal_provider_endpoint_route(
            ledger,
            provider_root_index,
            formal_provider_endpoint_contract(ledger, provider_root_index)
                .ok_or(KernelStatus::OperationDenied)?
                .0,
            route,
            current.process(),
            current_identity,
        )?;
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let live_bulk =
            InvocationAuthority::new(invocations, waits).bulk_terminal_disposition(invocation)?;
        validate_formal_ordinary_invocation_wait_provenance(
            ledger,
            caller_blueprint.root_index,
            provider_root_index,
            caller_identity,
            route,
            current_identity,
            canonical_provider_endpoint,
            live_reply,
            live_context,
            live_audit,
            live_request,
            live_expects_reply,
            live_bulk,
        )?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        validate_formal_ordinary_invocation_wait_policy(ledger, route, live_request, live_bulk)?;
        #[cfg(feature = "c4-memory-import")]
        // A terminal winner has already returned the loan. Its late Reply still has to
        // reach the original losing attempt, which consumes Reply without publishing a body.
        if c4_services::is_provider(ledger.runtime_root_role(provider_root_index)?)
            && InvocationAuthority::new(invocations, waits).is_pending(invocation)?
        {
            let mut attachments =
                [RawHandle::INVALID; shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize];
            if live_request.attachment_count == 1 {
                let objects = &*core::ptr::addr_of!((*target).objects);
                let buffer = objects
                    .bulk_buffer_for_invocation(invocation)?
                    .ok_or(KernelStatus::StalePermit)?;
                let (handle, rights) = crate::capability::preflight_borrowed_request_attachment(
                    current_table,
                    invocation,
                    buffer,
                )?;
                if Some(rights)
                    != formal_service_bulk_rights(
                        ledger,
                        provider_root_index,
                        live_request.operation,
                    )
                {
                    return Err(KernelStatus::StalePermit);
                }
                attachments[0] = handle;
            }
            let envelope = formal_live_request_envelope(
                live_request,
                caller_identity,
                canonical_provider_endpoint,
                route.endpoint_epoch,
                attachments,
            )?;
            c4_services::validate_received(
                ledger.runtime_root_role(caller_blueprint.root_index)?,
                ledger.runtime_root_role(provider_root_index)?,
                envelope,
            )?;
            c4_services::validate_reply(
                ledger.runtime_root_role(provider_root_index)?,
                envelope,
                reply_request,
            )?;
        }
        let delegated_result = if provider_root_index == shared::system_boot::C3_MM_ROOT_INDEX {
            let reply = FormalActiveMmReplyRequest {
                provider_status: shared::memory_service::MmSystemMemoryProviderStatus::from_raw(
                    reply_request.provider_status,
                )
                .ok_or(KernelStatus::InvalidDescriptor)?,
                inline: reply_request.inline,
                descriptor: reply_request.descriptor,
                attachment_count: reply_request.attachment_count,
            };
            match (reply.provider_status, live_request.operation) {
                (
                    shared::memory_service::MmSystemMemoryProviderStatus::Success,
                    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                ) => {
                    let proof = validate_formal_mm_bulk_result_proof(
                        unsafe { &mut *target },
                        current.process(),
                        generation,
                        canonical_provider_endpoint,
                        route,
                        caller_process,
                        caller_start,
                        caller_identity,
                        caller_blueprint.root_index,
                        invocation,
                        live_request,
                        now,
                    )?;
                    let base = proof
                        .binding
                        .owner_mapping()
                        .base
                        .checked_add(proof.binding.window_offset())
                        .ok_or(KernelStatus::InvalidDescriptor)?;
                    if reply.inline != [base, proof.binding.length()] {
                        return Err(KernelStatus::InvalidDescriptor);
                    }
                    validate_formal_active_mm_reply_shape(
                        live_request.operation,
                        reply,
                        Some(proof.source_handle),
                    )?;
                    Some(FormalMmDelegatedResultProof::Bulk(proof))
                }
                (
                    shared::memory_service::MmSystemMemoryProviderStatus::Success,
                    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
                ) => {
                    let proof = validate_formal_mm_pinned_dma_result_proof(
                        unsafe { &mut *target },
                        current.process(),
                        generation,
                        canonical_provider_endpoint,
                        route,
                        caller_process,
                        caller_start,
                        caller_identity,
                        caller_blueprint.root_index,
                        live_request,
                        now,
                    )?;
                    if reply.inline != [proof.caller_mapping.base, proof.caller_mapping.size] {
                        return Err(KernelStatus::InvalidDescriptor);
                    }
                    validate_formal_active_mm_reply_shape(
                        live_request.operation,
                        reply,
                        Some(proof.source_handle),
                    )?;
                    Some(FormalMmDelegatedResultProof::PinnedDma(proof))
                }
                _ => {
                    validate_formal_active_mm_reply_shape(live_request.operation, reply, None)?;
                    None
                }
            }
        } else {
            None
        };
        if let Some(proof) = delegated_result {
            let current_table = unsafe { &*core::ptr::addr_of!((*target).lifecycle) }
                .process_handle_table(current.process())?;
            let objects = unsafe { &*core::ptr::addr_of!((*target).objects) };
            validate_formal_mm_exact_result_descriptor(
                current_table,
                objects,
                reply_request.descriptor,
                proof.source_handle(),
                proof.source_object(),
                now,
            )?;
        }

        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let (provider_table, caller_table) =
            lifecycle.live_tables_mut(current.process(), caller_process)?;
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        let carrier = core::ptr::addr_of_mut!((*output).prepared);
        crate::lifecycle::PreparedReplyWithBulkTerminal::initialize_empty_bulk(carrier);
        let prepared_slot = crate::lifecycle::PreparedReplyWithBulkTerminal::reply_slot(carrier);
        if let Some(proof) = delegated_result {
            let mut scoped = FormalMmReplyExactResultObjects {
                inner: objects,
                exact_source: proof.source_object(),
            };
            unsafe {
                ipc.prepare_reply_attempt_into(
                    provider_table,
                    caller_table,
                    &mut scoped,
                    reply_handle,
                    reply_request,
                    prepared_slot,
                )?
            };
        } else {
            unsafe {
                ipc.prepare_reply_attempt_into(
                    provider_table,
                    caller_table,
                    objects,
                    reply_handle,
                    reply_request,
                    prepared_slot,
                )?
            };
        }
        let current_table_snapshot = provider_table.snapshot_id();
        let caller_table_snapshot = caller_table.snapshot_id();
        core::ptr::addr_of_mut!((*output).current_process).write(current.process());
        core::ptr::addr_of_mut!((*output).current_execution_thread).write(current.thread());
        core::ptr::addr_of_mut!((*output).current_address_space_satp)
            .write(current.address_space_satp());
        core::ptr::addr_of_mut!((*output).current_frame).write(current.frame());
        core::ptr::addr_of_mut!((*output).current_kernel_stack_top)
            .write(current.kernel_stack_top());
        core::ptr::addr_of_mut!((*output).generation).write(generation);
        core::ptr::addr_of_mut!((*output).provider_root_index).write(provider_root_index);
        core::ptr::addr_of_mut!((*output).current_table_snapshot).write(current_table_snapshot);
        core::ptr::addr_of_mut!((*output).caller_table_snapshot).write(caller_table_snapshot);
        core::ptr::addr_of_mut!((*output).caller_process).write(caller_process);
        core::ptr::addr_of_mut!((*output).reply_handle).write(reply_handle);
        core::ptr::addr_of_mut!((*output).operation).write(live_request.operation);
        core::ptr::addr_of_mut!((*output).delegated_result).write(delegated_result);
        Ok(())
    }

    /// Join optional bulk cleanup after the exact IPC attempt has fixed its result. This sibling
    /// keeps the IPC parser frame off the VM prepare chain and all effects behind the wake gate.
    #[cfg(target_arch = "riscv64")]
    #[inline(never)]
    pub(crate) unsafe fn prepare_formal_provider_reply_bulk_terminal_in_place(
        target: *mut Self,
        prepared: *mut PreparedFormalActiveProviderReply,
    ) -> Result<(), KernelStatus> {
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
        let views = &*core::ptr::addr_of!((*target).fault);
        let resident = (&mut *core::ptr::addr_of_mut!((*target).resident)).authority_mut()?;
        lifecycle.prepare_reply_bulk_terminal_in_place(
            objects,
            views,
            resident,
            core::ptr::addr_of_mut!((*prepared).prepared),
        )
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn abort_formal_active_provider_reply_in_place(
        target: *mut Self,
        prepared: *mut PreparedFormalActiveProviderReply,
    ) {
        let prepared_ref = unsafe { &*prepared };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let (provider_table, caller_table) = lifecycle
            .live_tables_mut(prepared_ref.current_process, prepared_ref.caller_process)
            .expect("prepared active-provider reply must retain both live tables");
        let provider_table = provider_table as *mut HandleTable<MAX_HANDLES_PER_PROCESS>;
        let caller_table = caller_table as *mut HandleTable<MAX_HANDLES_PER_PROCESS>;
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        unsafe {
            let resident = (&mut *core::ptr::addr_of_mut!((*target).resident))
                .authority_mut()
                .expect("prepared Reply retains resident authority");
            lifecycle.abort_reply_with_bulk_terminal_in_place(
                &mut ipc,
                &mut *provider_table,
                &mut *caller_table,
                objects,
                resident,
                core::ptr::addr_of_mut!((*prepared).prepared),
            )
        };
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn revalidate_formal_active_provider_reply(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        prepared: &PreparedFormalActiveProviderReply,
    ) -> Result<(), KernelStatus> {
        let (current, generation, current_identity, provider_root_index) =
            unsafe { validate_formal_current_active_provider_service_trap(target, execution) }?;
        if current.process() != prepared.current_process
            || current.thread() != prepared.current_execution_thread
            || current.address_space_satp() != prepared.current_address_space_satp
            || current.frame() != prepared.current_frame
            || current.kernel_stack_top() != prepared.current_kernel_stack_top
            || generation != prepared.generation
            || provider_root_index != prepared.provider_root_index
        {
            return Err(KernelStatus::StalePermit);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let caller_identity = lifecycle.sealed_caller(prepared.caller_process)?;
        let caller_start = lifecycle.start_fact(prepared.caller_process)?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let (caller_blueprint, caller_receipt) = if provider_root_index
            == shared::system_boot::C3_MM_ROOT_INDEX
            && prepared.operation == MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW
        {
            ledger.active_bulk_window_owner_runtime_facts(caller_start)?
        } else if provider_root_index == shared::system_boot::C3_MM_ROOT_INDEX
            && prepared.operation == MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW
        {
            ledger.active_pre_ready_root_runtime_facts(caller_start)?
        } else {
            ledger.active_started_root_runtime_facts(caller_start)?
        };
        if caller_receipt.generation() != generation
            || caller_blueprint.root_index != caller_receipt.root_index()
            || caller_blueprint.role != caller_receipt.role()
            || formal_ordinary_invoke_client_handle(
                ledger,
                caller_blueprint.root_index,
                provider_root_index,
            )
            .is_none()
        {
            return Err(KernelStatus::StalePermit);
        }
        let provider_table = lifecycle.process_handle_table(current.process())?;
        let caller_table = lifecycle.process_handle_table(prepared.caller_process)?;
        if provider_table.snapshot_id() != prepared.current_table_snapshot
            || caller_table.snapshot_id() != prepared.caller_table_snapshot
        {
            return Err(KernelStatus::StalePermit);
        }
        let reply_capability =
            *provider_table.resolve(prepared.reply_handle, HandleType::Reply, REPLY_USE)?;
        let canonical_provider_endpoint = provider_table
            .resolve(
                formal_provider_endpoint_contract(ledger, provider_root_index)
                    .ok_or(KernelStatus::OperationDenied)?
                    .0,
                HandleType::Endpoint,
                canonical_mm_provider_wait_rights(),
            )?
            .object;
        let route = {
            let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
            let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
            EndpointAuthority::new(endpoints, waits).route(canonical_provider_endpoint)?
        };
        validate_formal_provider_endpoint_route(
            ledger,
            provider_root_index,
            formal_provider_endpoint_contract(ledger, provider_root_index)
                .ok_or(KernelStatus::OperationDenied)?
                .0,
            route,
            current.process(),
            current_identity,
        )?;
        let (caller_process, invocation, immutable_request) = {
            let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
            let (invocation, _) =
                replies.binding_for_use(reply_capability.object, current.process())?;
            let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
            let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
            let authority = InvocationAuthority::new(invocations, waits);
            let reply = authority.reply_binding(invocation)?;
            let context = authority.call_context(invocation)?;
            let audit = authority.audit_binding(invocation)?;
            let immutable_request = authority.request(invocation)?;
            let expects_reply = authority.expects_reply(invocation)?;
            let bulk = authority.bulk_terminal_disposition(invocation)?;
            validate_formal_ordinary_invocation_wait_provenance(
                ledger,
                caller_blueprint.root_index,
                provider_root_index,
                caller_identity,
                route,
                current_identity,
                canonical_provider_endpoint,
                reply,
                context,
                audit,
                immutable_request,
                expects_reply,
                bulk,
            )?;
            validate_formal_ordinary_invocation_wait_policy(
                unsafe { &*core::ptr::addr_of!((*target).boot_generation) },
                route,
                immutable_request,
                bulk,
            )?;
            (context.origin.process, invocation, immutable_request)
        };
        if caller_process != prepared.caller_process {
            return Err(KernelStatus::StalePermit);
        }
        if immutable_request.operation != prepared.operation {
            return Err(KernelStatus::StalePermit);
        }
        if let Some(expected) = prepared.delegated_result {
            if provider_root_index != shared::system_boot::C3_MM_ROOT_INDEX {
                return Err(KernelStatus::StalePermit);
            }
            let now = unsafe { Self::formal_boot_now(target) }?;
            let actual = match expected {
                FormalMmDelegatedResultProof::Bulk(_) => {
                    FormalMmDelegatedResultProof::Bulk(validate_formal_mm_bulk_result_proof(
                        unsafe { &mut *target },
                        current.process(),
                        generation,
                        canonical_provider_endpoint,
                        route,
                        caller_process,
                        caller_start,
                        caller_identity,
                        caller_blueprint.root_index,
                        invocation,
                        immutable_request,
                        now,
                    )?)
                }
                FormalMmDelegatedResultProof::PinnedDma(_) => {
                    FormalMmDelegatedResultProof::PinnedDma(
                        validate_formal_mm_pinned_dma_result_proof(
                            unsafe { &mut *target },
                            current.process(),
                            generation,
                            canonical_provider_endpoint,
                            route,
                            caller_process,
                            caller_start,
                            caller_identity,
                            caller_blueprint.root_index,
                            immutable_request,
                            now,
                        )?,
                    )
                }
            };
            if actual != expected {
                return Err(KernelStatus::StalePermit);
            }
        }
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let (provider_table, caller_table) =
            lifecycle.live_tables_mut(current.process(), prepared.caller_process)?;
        let provider_table = provider_table as *const HandleTable<MAX_HANDLES_PER_PROCESS>;
        let caller_table = caller_table as *const HandleTable<MAX_HANDLES_PER_PROCESS>;
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        let objects = &*core::ptr::addr_of!((*target).objects);
        lifecycle.revalidate_reply_with_bulk_terminal(
            &mut ipc,
            &*provider_table,
            &*caller_table,
            objects,
            &prepared.prepared,
        )
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_active_provider_reply_in_place(
        target: *mut Self,
        prepared: *mut PreparedFormalActiveProviderReply,
        output: *mut ReplyCommit<PRODUCTION_THREAD_SLOTS>,
    ) {
        let prepared_ref = unsafe { &*prepared };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let (provider_table, caller_table) = lifecycle
            .live_tables_mut(prepared_ref.current_process, prepared_ref.caller_process)
            .expect("prepared active-provider reply must retain both live tables");
        let provider_table = provider_table as *mut HandleTable<MAX_HANDLES_PER_PROCESS>;
        let caller_table = caller_table as *mut HandleTable<MAX_HANDLES_PER_PROCESS>;
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        let prepared_slot = core::ptr::addr_of_mut!((*prepared).prepared);
        let resident = (&mut *core::ptr::addr_of_mut!((*target).resident))
            .authority_mut()
            .expect("prepared Reply retains resident authority");
        lifecycle.commit_reply_with_bulk_terminal_in_place(
            &mut ipc,
            &mut *provider_table,
            &mut *caller_table,
            objects,
            resident,
            prepared_slot,
            output,
        );
    }

    /// Read-only admission for one closed-world ordinary Invocation wait. The current root,
    /// waited Invocation and provider publication are re-derived for every route; Entropy's exact
    /// two-source wait additionally proves its own Random Endpoint before registration.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_ordinary_invocation_wait(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: WaitControlRequest,
        scheduler_target: Option<(ObjectRef, ObjectRef, usize)>,
    ) -> Result<PreparedFormalOrdinaryInvocationWait, KernelStatus> {
        let (current, is_mm) = unsafe { Self::validate_formal_current_active_root_trap(target) }?;
        if is_mm
            || current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let caller_identity = lifecycle.sealed_caller(current.process())?;
        let caller_start = lifecycle.start_fact(current.process())?;
        let generation = ledger.active_runtime_generation()?;
        let (caller_blueprint, caller_receipt) =
            ledger.active_started_root_runtime_facts(caller_start)?;
        if caller_receipt.generation() != generation
            || caller_blueprint.root_index != caller_receipt.root_index()
            || caller_blueprint.role != caller_receipt.role()
        {
            return Err(KernelStatus::StalePermit);
        }
        let caller_root_index = caller_receipt.root_index();
        let now = unsafe { Self::formal_boot_now(target) }?;
        if !request.deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if request.deadline.clock_epoch != now.clock_epoch {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        let deadline = Deadline::new(request.deadline.ticks, request.deadline.clock_epoch);

        let table = lifecycle.process_handle_table(current.process())?;
        let current_table_snapshot = table.snapshot_id();
        let (raw, many_input) = match request.arguments {
            WaitArguments::One { .. } => (
                validate_formal_ordinary_invocation_wait_request(
                    ledger,
                    caller_root_index,
                    request,
                )?,
                None,
            ),
            WaitArguments::Many {
                spec_count: 2,
                spec_buffer,
            } if request.control.operation() == WaitOperation::WaitMany
                && request.control.spec_count() == 2
                && spec_buffer != RawHandle::INVALID =>
            {
                let objects = unsafe { &*core::ptr::addr_of!((*target).objects) };
                let (capability, revocation, specs) =
                    resolve_formal_wait_many_spec_buffer(table, objects, spec_buffer, deadline)?;
                let invocation = if caller_root_index == shared::system_boot::C3_AUDIT_ROOT_INDEX {
                    let (blueprint, _) =
                        ledger.active_bulk_window_owner_runtime_facts(caller_start)?;
                    if !shared::system_boot::m1_audit_post_ready_sink_owner(
                        blueprint.root_index,
                        blueprint.role.raw(),
                        blueprint.entry_contract,
                    ) {
                        return Err(KernelStatus::OperationDenied);
                    }
                    validate_formal_audit_wait_many_specs(ledger, caller_root_index, specs)?
                } else {
                    validate_formal_entropy_wait_many_specs(ledger, caller_root_index, specs)?
                };
                (
                    invocation,
                    Some((spec_buffer, capability, revocation, specs)),
                )
            }
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        let waited_capability = *table.resolve(raw, HandleType::Invocation, INVOCATION_WAIT)?;
        let invocation = waited_capability.object;
        let (reply, context, audit, immutable_request, expects_reply, bulk_terminal_disposition) = {
            let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
            let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
            let invocation_authority = InvocationAuthority::new(invocations, waits);
            (
                invocation_authority.reply_binding(invocation)?,
                invocation_authority.call_context(invocation)?,
                invocation_authority.audit_binding(invocation)?,
                invocation_authority.request(invocation)?,
                invocation_authority.expects_reply(invocation)?,
                invocation_authority.bulk_terminal_disposition(invocation)?,
            )
        };
        let provider_start = lifecycle.start_fact(reply.authority.provider)?;
        let (provider_blueprint, provider_receipt) =
            ledger.active_started_root_runtime_facts(provider_start)?;
        let provider_root_index = provider_receipt.root_index();
        let _ =
            formal_ordinary_invoke_client_handle(ledger, caller_root_index, provider_root_index)
                .ok_or(KernelStatus::OperationDenied)?;
        let health = ledger.health().ok_or(KernelStatus::WrongState)?;
        if health.generation != generation || health.ready_mask & (1u16 << provider_root_index) == 0
        {
            return Err(KernelStatus::WrongState);
        }
        let provider_handle = formal_provider_endpoint_contract(ledger, provider_root_index)
            .ok_or(KernelStatus::OperationDenied)?
            .0;
        if provider_receipt.generation() != generation
            || provider_blueprint.root_index != provider_root_index
            || provider_blueprint.role != provider_receipt.role()
            || provider_receipt.process() != provider_start.process
            || provider_receipt.thread() != provider_start.thread
            || provider_receipt.address_space() != provider_start.address_space
            || provider_receipt.expected_context() != provider_start.context
            || provider_receipt.prepared_lifecycle_epoch() != provider_start.lifecycle_epoch
            || provider_receipt.launch_operation() != provider_start.launch
            || provider_receipt.final_layout_digest() != provider_start.initial_layout_seal_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        let provider_identity = lifecycle.sealed_caller(reply.authority.provider)?;
        let provider_table = lifecycle.process_handle_table(reply.authority.provider)?;
        let provider_table_snapshot = provider_table.snapshot_id();
        let canonical_provider_endpoint = provider_table
            .resolve(
                provider_handle,
                HandleType::Endpoint,
                canonical_mm_provider_wait_rights(),
            )?
            .object;
        let route = {
            let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
            let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
            EndpointAuthority::new(endpoints, waits).route(canonical_provider_endpoint)?
        };
        validate_formal_provider_endpoint_route(
            ledger,
            provider_root_index,
            provider_handle,
            route,
            provider_identity.process,
            provider_identity,
        )?;
        validate_formal_ordinary_invocation_wait_provenance(
            ledger,
            caller_root_index,
            provider_root_index,
            caller_identity,
            route,
            provider_identity,
            canonical_provider_endpoint,
            reply,
            context,
            audit,
            immutable_request,
            expects_reply,
            bulk_terminal_disposition,
        )?;
        validate_formal_ordinary_invocation_wait_policy(
            ledger,
            route,
            immutable_request,
            bulk_terminal_disposition,
        )?;
        let many = match many_input {
            Some((spec_buffer, spec_buffer_capability, spec_buffer_revocation, specs))
                if caller_root_index == shared::system_boot::C3_AUDIT_ROOT_INDEX =>
            {
                let (stream_start, stream_generation, capability, source) = unsafe {
                    Self::resolve_formal_audit_authority(
                        target,
                        execution,
                        specs[1].target,
                        Rights::from_bits(shared::kernel_abi::AUDIT_STREAM_RIGHT_WAIT),
                        deadline,
                    )
                }?;
                if stream_start != caller_start || stream_generation != generation {
                    return Err(KernelStatus::StalePermit);
                }
                Some(PreparedFormalInvocationWaitMany {
                    spec_buffer,
                    spec_buffer_capability,
                    spec_buffer_revocation,
                    specs,
                    additional: PreparedFormalInvocationWaitSource::Audit { capability, source },
                })
            }
            Some((spec_buffer, spec_buffer_capability, spec_buffer_revocation, specs)) => {
                if provider_root_index != shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX
                    || immutable_request.operation
                        != shared::entropy_source::ENTROPY_SOURCE_OPERATION_FILL_BATCH
                    || bulk_terminal_disposition != BulkTerminalDisposition::ReturnOnAnyTerminal
                {
                    return Err(KernelStatus::OperationDenied);
                }
                let random_handle = shared::system_boot::entropy_random_provider_handle();
                let rights =
                    Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits());
                let random_capability =
                    *table.resolve(random_handle, HandleType::Endpoint, rights)?;
                let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
                let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
                let random_route =
                    EndpointAuthority::new(endpoints, waits).route(random_capability.object)?;
                validate_formal_provider_endpoint_route(
                    ledger,
                    caller_root_index,
                    random_handle,
                    random_route,
                    current.process(),
                    caller_identity,
                )?;
                let random_source = endpoints.resolve_wait_source(
                    random_capability.object,
                    random_capability.grant.bounds.rights,
                    ENDPOINT_REQUEST_AVAILABLE,
                )?;
                let random_revocation = endpoints.current_revocation(random_capability.object)?;
                random_capability
                    .grant
                    .permits(Rights::NONE, deadline, 0, random_revocation)
                    .map_err(map_grant_use_error)?;
                Some(PreparedFormalInvocationWaitMany {
                    spec_buffer,
                    spec_buffer_capability,
                    spec_buffer_revocation,
                    specs,
                    additional: PreparedFormalInvocationWaitSource::Entropy {
                        handle: random_handle,
                        capability: random_capability,
                        revocation: random_revocation,
                        source: random_source,
                        route: random_route,
                    },
                })
            }
            None => None,
        };

        let (target_start, address_space) = match scheduler_target {
            Some((target_process, target_thread, target_satp)) => {
                let (start, address_space) = unsafe {
                    Self::preflight_formal_active_wait_target(
                        target,
                        execution,
                        target_process,
                        target_thread,
                        target_satp,
                    )
                }?;
                (Some(start), Some(address_space))
            }
            None => {
                let old_space = ObjectRef::new(
                    HandleType::AddressSpace,
                    caller_start.address_space.slot,
                    caller_start.address_space.generation,
                )
                .ok_or(KernelStatus::StalePermit)?;
                let virtual_hart = lifecycle.current_formal_virtual_hart(&current)?;
                let address_space = lifecycle.preflight_address_space_switch(
                    Some(old_space),
                    None,
                    virtual_hart,
                )?;
                (None, Some(address_space))
            }
        };
        let current_thread = ThreadKey::new(current.thread().slot, current.thread().generation)
            .ok_or(KernelStatus::StalePermit)?;
        Ok(PreparedFormalOrdinaryInvocationWait {
            address_space,
            current_thread,
            request,
            now,
            target_start,
            current_process: current.process(),
            current_execution_thread: current.thread(),
            current_address_space_satp: current.address_space_satp(),
            current_frame: current.frame(),
            current_kernel_stack_top: current.kernel_stack_top(),
            generation,
            caller_start,
            caller_root_index,
            caller_identity,
            current_table_snapshot,
            waited_handle: raw,
            waited_capability,
            waited_invocation: invocation,
            reply,
            context,
            audit,
            immutable_request,
            expects_reply,
            bulk_terminal_disposition,
            provider_root_index,
            provider_start,
            provider_identity,
            provider_table_snapshot,
            canonical_provider_endpoint,
            route,
            many,
        })
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_ordinary_invocation_wait(
        target: *mut Self,
        prepared: PreparedFormalOrdinaryInvocationWait,
    ) -> Result<FormalOrdinaryWaitCommit, KernelStatus> {
        let PreparedFormalOrdinaryInvocationWait {
            address_space,
            current_thread,
            request,
            now,
            target_start,
            current_process,
            current_execution_thread,
            current_address_space_satp,
            current_frame,
            current_kernel_stack_top,
            generation,
            caller_start,
            caller_root_index,
            caller_identity,
            current_table_snapshot,
            waited_handle,
            waited_capability,
            waited_invocation,
            reply,
            context,
            audit,
            immutable_request,
            expects_reply,
            bulk_terminal_disposition,
            provider_root_index,
            provider_start,
            provider_identity,
            provider_table_snapshot,
            canonical_provider_endpoint,
            route,
            many,
        } = prepared;
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let current = lifecycle.current_formal_execution()?;
        if current.process() != current_process
            || current.thread() != current_execution_thread
            || current.address_space_satp() != current_address_space_satp
            || current.frame() != current_frame
            || current.kernel_stack_top() != current_kernel_stack_top
        {
            return Err(KernelStatus::StalePermit);
        }
        if lifecycle.start_fact(current_process)? != caller_start
            || lifecycle.sealed_caller(current_process)? != caller_identity
            || ledger.active_runtime_generation()? != generation
        {
            return Err(KernelStatus::StalePermit);
        }
        let (caller_blueprint, caller_receipt) =
            ledger.active_started_root_runtime_facts(caller_start)?;
        if caller_receipt.generation() != generation
            || caller_receipt.root_index() != caller_root_index
            || caller_blueprint.root_index != caller_root_index
            || caller_blueprint.role != caller_receipt.role()
            || caller_receipt.process() != caller_start.process
            || caller_receipt.thread() != caller_start.thread
            || caller_receipt.address_space() != caller_start.address_space
            || caller_receipt.expected_context() != caller_start.context
            || caller_receipt.prepared_lifecycle_epoch() != caller_start.lifecycle_epoch
            || caller_receipt.launch_operation() != caller_start.launch
            || caller_receipt.final_layout_digest() != caller_start.initial_layout_seal_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        let table = lifecycle.process_handle_table(current_process)?;
        if table.snapshot_id() != current_table_snapshot {
            return Err(KernelStatus::StalePermit);
        }
        match many {
            None => {
                if validate_formal_ordinary_invocation_wait_request(
                    ledger,
                    caller_root_index,
                    request,
                )? != waited_handle
                {
                    return Err(KernelStatus::StalePermit);
                }
            }
            Some(proof) => {
                let WaitArguments::Many {
                    spec_count: 2,
                    spec_buffer,
                } = request.arguments
                else {
                    return Err(KernelStatus::StalePermit);
                };
                if request.control.operation() != WaitOperation::WaitMany
                    || request.control.spec_count() != 2
                    || spec_buffer != proof.spec_buffer
                    || proof.specs[0].target != waited_handle
                {
                    return Err(KernelStatus::StalePermit);
                }
                let live_handle = match proof.additional {
                    PreparedFormalInvocationWaitSource::Entropy { .. } => {
                        validate_formal_entropy_wait_many_specs(
                            ledger,
                            caller_root_index,
                            proof.specs,
                        )?
                    }
                    PreparedFormalInvocationWaitSource::Audit { .. } => {
                        let (blueprint, _) =
                            ledger.active_bulk_window_owner_runtime_facts(caller_start)?;
                        if !shared::system_boot::m1_audit_post_ready_sink_owner(
                            blueprint.root_index,
                            blueprint.role.raw(),
                            blueprint.entry_contract,
                        ) {
                            return Err(KernelStatus::StalePermit);
                        }
                        validate_formal_audit_wait_many_specs(
                            ledger,
                            caller_root_index,
                            proof.specs,
                        )?
                    }
                };
                if live_handle != waited_handle {
                    return Err(KernelStatus::StalePermit);
                }
            }
        }
        let live_waited = *table.resolve(waited_handle, HandleType::Invocation, INVOCATION_WAIT)?;
        if live_waited != waited_capability || live_waited.object != waited_invocation {
            return Err(KernelStatus::StalePermit);
        }
        if lifecycle.start_fact(provider_identity.process)? != provider_start
            || lifecycle.sealed_caller(provider_identity.process)? != provider_identity
        {
            return Err(KernelStatus::StalePermit);
        }
        let health = ledger.health().ok_or(KernelStatus::WrongState)?;
        if health.generation != generation || health.ready_mask & (1u16 << provider_root_index) == 0
        {
            return Err(KernelStatus::WrongState);
        }
        let (provider_blueprint, provider_receipt) =
            ledger.active_started_root_runtime_facts(provider_start)?;
        if provider_receipt.generation() != generation
            || provider_blueprint.root_index != provider_root_index
            || provider_receipt.root_index() != provider_root_index
            || provider_receipt.process() != provider_start.process
            || provider_receipt.thread() != provider_start.thread
            || provider_receipt.address_space() != provider_start.address_space
            || provider_receipt.expected_context() != provider_start.context
            || provider_receipt.prepared_lifecycle_epoch() != provider_start.lifecycle_epoch
            || provider_receipt.launch_operation() != provider_start.launch
            || provider_receipt.final_layout_digest() != provider_start.initial_layout_seal_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        let provider_table = lifecycle.process_handle_table(provider_identity.process)?;
        if provider_table.snapshot_id() != provider_table_snapshot {
            return Err(KernelStatus::StalePermit);
        }
        let provider_handle = formal_provider_endpoint_contract(ledger, provider_root_index)
            .ok_or(KernelStatus::OperationDenied)?
            .0;
        let _ =
            formal_ordinary_invoke_client_handle(ledger, caller_root_index, provider_root_index)
                .ok_or(KernelStatus::OperationDenied)?;
        let provider_endpoint = *provider_table.resolve(
            provider_handle,
            HandleType::Endpoint,
            canonical_mm_provider_wait_rights(),
        )?;
        if provider_endpoint.object != canonical_provider_endpoint {
            return Err(KernelStatus::StalePermit);
        }
        let live_route = {
            let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
            let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
            EndpointAuthority::new(endpoints, waits).route(canonical_provider_endpoint)?
        };
        if live_route != route {
            return Err(KernelStatus::StalePermit);
        }
        validate_formal_provider_endpoint_route(
            ledger,
            provider_root_index,
            provider_handle,
            route,
            provider_identity.process,
            provider_identity,
        )?;
        let (live_reply, live_context, live_audit, live_request, live_expects_reply, live_bulk) = {
            let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
            let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
            let invocation_authority = InvocationAuthority::new(invocations, waits);
            (
                invocation_authority.reply_binding(waited_invocation)?,
                invocation_authority.call_context(waited_invocation)?,
                invocation_authority.audit_binding(waited_invocation)?,
                invocation_authority.request(waited_invocation)?,
                invocation_authority.expects_reply(waited_invocation)?,
                invocation_authority.bulk_terminal_disposition(waited_invocation)?,
            )
        };
        if live_context != context
            || live_audit != audit
            || live_request != immutable_request
            || live_expects_reply != expects_reply
            || live_bulk != bulk_terminal_disposition
            || live_reply != reply
        {
            return Err(KernelStatus::StalePermit);
        }
        validate_formal_ordinary_invocation_wait_provenance(
            ledger,
            caller_root_index,
            provider_root_index,
            caller_identity,
            route,
            provider_identity,
            canonical_provider_endpoint,
            reply,
            context,
            audit,
            immutable_request,
            expects_reply,
            bulk_terminal_disposition,
        )?;
        validate_formal_ordinary_invocation_wait_policy(
            ledger,
            route,
            immutable_request,
            bulk_terminal_disposition,
        )?;
        if let Some(proof) = many {
            let objects = unsafe { &*core::ptr::addr_of!((*target).objects) };
            let live_buffer = resolve_formal_wait_many_spec_buffer(
                table,
                objects,
                proof.spec_buffer,
                Deadline::new(request.deadline.ticks, request.deadline.clock_epoch),
            )?;
            if live_buffer
                != (
                    proof.spec_buffer_capability,
                    proof.spec_buffer_revocation,
                    proof.specs,
                )
            {
                return Err(KernelStatus::StalePermit);
            }
            match proof.additional {
                PreparedFormalInvocationWaitSource::Entropy {
                    handle,
                    capability,
                    revocation,
                    source,
                    route: source_route,
                } => {
                    if provider_root_index != shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX
                        || immutable_request.operation
                            != shared::entropy_source::ENTROPY_SOURCE_OPERATION_FILL_BATCH
                        || bulk_terminal_disposition != BulkTerminalDisposition::ReturnOnAnyTerminal
                    {
                        return Err(KernelStatus::StalePermit);
                    }
                    let rights =
                        Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits());
                    let live_random = *table.resolve(handle, HandleType::Endpoint, rights)?;
                    if live_random != capability {
                        return Err(KernelStatus::StalePermit);
                    }
                    let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
                    let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
                    let live_route =
                        EndpointAuthority::new(endpoints, waits).route(live_random.object)?;
                    if live_route != source_route
                        || endpoints.current_revocation(live_random.object)? != revocation
                        || endpoints.resolve_wait_source(
                            live_random.object,
                            live_random.grant.bounds.rights,
                            ENDPOINT_REQUEST_AVAILABLE,
                        )? != source
                    {
                        return Err(KernelStatus::StalePermit);
                    }
                    validate_formal_provider_endpoint_route(
                        ledger,
                        caller_root_index,
                        handle,
                        live_route,
                        current_process,
                        caller_identity,
                    )?;
                }
                PreparedFormalInvocationWaitSource::Audit { capability, source } => {
                    let invocations =
                        unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
                    let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
                    let authority = InvocationAuthority::new(invocations, waits);
                    let live = resolve_formal_audit_stream_authority(
                        table,
                        &authority,
                        caller_start,
                        generation,
                        caller_root_index,
                        caller_receipt.role(),
                        caller_receipt.initial_handle_table(),
                        proof.specs[1].target,
                        Rights::from_bits(shared::kernel_abi::AUDIT_STREAM_RIGHT_WAIT),
                        Deadline::new(request.deadline.ticks, request.deadline.clock_epoch),
                    )?;
                    if live != (capability, source) {
                        return Err(KernelStatus::StalePermit);
                    }
                }
            }
        }
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let objects = unsafe { &*core::ptr::addr_of!((*target).objects) };
        let mut ipc: ProductionIpcAuthority<'_> =
            IpcAuthority::new(endpoints, invocations, replies, waits);
        commit_formal_ordinary_invocation_wait_with_ipc(
            table,
            objects,
            &mut ipc,
            current_thread,
            request,
            now,
            address_space,
            target_start,
        )
    }

    /// Read-only admission for an ordinary block/rng root waiting on its canonical Device. The
    /// live root, table, capability, Device binding and WaitSource are fixed before WaitCore may
    /// publish a registration; raw handle shape alone never selects this path.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_ordinary_device_wait(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: WaitControlRequest,
        scheduler_target: Option<(ObjectRef, ObjectRef, usize)>,
    ) -> Result<PreparedFormalOrdinaryDeviceWait, KernelStatus> {
        let now = unsafe { Self::formal_boot_now(target) }?;
        let deadline = validate_formal_object_wait_deadline(now, request)?;
        let (caller_start, caller_root_index, _expected_process, expected_device) =
            unsafe { Self::rebind_formal_current_driver_root(target, execution) }?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let (waited_handle, interests) =
            validate_formal_ordinary_device_wait_request(ledger, caller_root_index, request)?;
        if waited_handle != expected_device {
            return Err(KernelStatus::OperationDenied);
        }

        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let current = lifecycle.current_formal_execution()?;
        let caller_identity = lifecycle.sealed_caller(current.process())?;
        let generation = ledger.active_runtime_generation()?;
        let (caller_blueprint, caller_receipt) =
            ledger.active_started_root_runtime_facts(caller_start)?;
        if caller_receipt.generation() != generation
            || caller_receipt.root_index() != caller_root_index
            || caller_blueprint.root_index != caller_root_index
            || caller_blueprint.role != caller_receipt.role()
            || caller_receipt.process() != caller_start.process
            || caller_receipt.thread() != caller_start.thread
            || caller_receipt.address_space() != caller_start.address_space
            || caller_receipt.expected_context() != caller_start.context
            || caller_receipt.prepared_lifecycle_epoch() != caller_start.lifecycle_epoch
            || caller_receipt.launch_operation() != caller_start.launch
            || caller_receipt.final_layout_digest() != caller_start.initial_layout_seal_digest
        {
            return Err(KernelStatus::StalePermit);
        }

        let table = lifecycle.process_handle_table(current.process())?;
        let current_table_snapshot = table.snapshot_id();
        let objects = unsafe { &*core::ptr::addr_of!((*target).objects) };
        let authority = resolve_formal_ordinary_device_wait_authority(
            ledger,
            caller_root_index,
            caller_start,
            table,
            objects,
            waited_handle,
            interests,
            deadline,
        )?;
        let waits = unsafe { &*core::ptr::addr_of!((*target).waits) };
        waits.source_snapshot(authority.source)?;

        let (target_start, address_space) = match scheduler_target {
            Some((target_process, target_thread, target_satp)) => {
                let (start, address_space) = unsafe {
                    Self::preflight_formal_active_wait_target(
                        target,
                        execution,
                        target_process,
                        target_thread,
                        target_satp,
                    )
                }?;
                (Some(start), Some(address_space))
            }
            None => {
                let old_space = ObjectRef::new(
                    HandleType::AddressSpace,
                    caller_start.address_space.slot,
                    caller_start.address_space.generation,
                )
                .ok_or(KernelStatus::StalePermit)?;
                let virtual_hart = lifecycle.current_formal_virtual_hart(&current)?;
                let address_space = lifecycle.preflight_address_space_switch(
                    Some(old_space),
                    None,
                    virtual_hart,
                )?;
                (None, Some(address_space))
            }
        };
        let current_thread = ThreadKey::new(current.thread().slot, current.thread().generation)
            .ok_or(KernelStatus::StalePermit)?;
        Ok(PreparedFormalOrdinaryDeviceWait {
            address_space,
            current_thread,
            request,
            now,
            target_start,
            current_process: current.process(),
            current_execution_thread: current.thread(),
            current_address_space_satp: current.address_space_satp(),
            current_frame: current.frame(),
            current_kernel_stack_top: current.kernel_stack_top(),
            generation,
            caller_start,
            caller_receipt,
            caller_root_index,
            caller_identity,
            current_table_snapshot,
            waited_handle,
            waited_capability: authority.capability,
            waited_device: authority.device,
            waited_revocation: authority.revocation,
            binding: authority.binding,
            wait_source: authority.source,
        })
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_ordinary_device_wait(
        target: *mut Self,
        prepared: PreparedFormalOrdinaryDeviceWait,
    ) -> Result<FormalOrdinaryWaitCommit, KernelStatus> {
        let PreparedFormalOrdinaryDeviceWait {
            address_space,
            current_thread,
            request,
            now,
            target_start,
            current_process,
            current_execution_thread,
            current_address_space_satp,
            current_frame,
            current_kernel_stack_top,
            generation,
            caller_start,
            caller_receipt,
            caller_root_index,
            caller_identity,
            current_table_snapshot,
            waited_handle,
            waited_capability,
            waited_device,
            waited_revocation,
            binding,
            wait_source,
        } = prepared;
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let current = lifecycle.current_formal_execution()?;
        if current.process() != current_process
            || current.thread() != current_execution_thread
            || current.address_space_satp() != current_address_space_satp
            || current.frame() != current_frame
            || current.kernel_stack_top() != current_kernel_stack_top
            || lifecycle.start_fact(current_process)? != caller_start
            || lifecycle.sealed_caller(current_process)? != caller_identity
        {
            return Err(KernelStatus::StalePermit);
        }
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        if ledger.active_runtime_generation()? != generation {
            return Err(KernelStatus::StalePermit);
        }
        let (caller_blueprint, live_receipt) =
            ledger.active_started_root_runtime_facts(caller_start)?;
        if live_receipt != caller_receipt
            || live_receipt.generation() != generation
            || live_receipt.root_index() != caller_root_index
            || caller_blueprint.root_index != caller_root_index
            || caller_blueprint.role != live_receipt.role()
            || live_receipt.process() != caller_start.process
            || live_receipt.thread() != caller_start.thread
            || live_receipt.address_space() != caller_start.address_space
            || live_receipt.expected_context() != caller_start.context
            || live_receipt.prepared_lifecycle_epoch() != caller_start.lifecycle_epoch
            || live_receipt.launch_operation() != caller_start.launch
            || live_receipt.final_layout_digest() != caller_start.initial_layout_seal_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        let (live_handle, interests) =
            validate_formal_ordinary_device_wait_request(ledger, caller_root_index, request)?;
        if live_handle != waited_handle {
            return Err(KernelStatus::StalePermit);
        }
        let table = lifecycle.process_handle_table(current_process)?;
        if table.snapshot_id() != current_table_snapshot {
            return Err(KernelStatus::StalePermit);
        }
        let objects = unsafe { &*core::ptr::addr_of!((*target).objects) };
        let deadline = Deadline::new(request.deadline.ticks, request.deadline.clock_epoch);
        let live_authority = resolve_formal_ordinary_device_wait_authority(
            ledger,
            caller_root_index,
            caller_start,
            table,
            objects,
            waited_handle,
            interests,
            deadline,
        )?;
        if live_authority
            != (FormalOrdinaryDeviceWaitAuthority {
                capability: waited_capability,
                device: waited_device,
                revocation: waited_revocation,
                binding,
                source: wait_source,
            })
        {
            return Err(KernelStatus::StalePermit);
        }
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        waits.source_snapshot(wait_source)?;
        commit_formal_object_wait(
            table,
            objects,
            waits,
            current_thread,
            request,
            now,
            address_space,
            target_start,
        )
    }

    #[cfg(target_arch = "riscv64")]
    unsafe fn resolve_formal_audit_authority(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        handle: RawHandle,
        required: Rights,
        deadline: Deadline,
    ) -> Result<(StartFact, BootGenerationId, Capability, WaitSourceId), KernelStatus> {
        let (start, root_index, _) =
            unsafe { Self::rebind_formal_current_ordinary_root(target, execution) }?;
        if root_index != shared::system_boot::C3_AUDIT_ROOT_INDEX
            || handle != shared::system_boot::audit_stream_handle()
        {
            return Err(KernelStatus::OperationDenied);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let generation = ledger.active_runtime_generation()?;
        let (_, receipt) = ledger.active_started_root_runtime_facts(start)?;
        let table = lifecycle.process_handle_table(start.process)?;
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let authority = InvocationAuthority::new(invocations, waits);
        let (capability, source) = resolve_formal_audit_stream_authority(
            table,
            &authority,
            start,
            generation,
            root_index,
            receipt.role(),
            receipt.initial_handle_table(),
            handle,
            required,
            deadline,
        )?;
        Ok((start, generation, capability, source))
    }

    /// One interrupt-disabled copyout transaction. All rejection paths retain the terminal
    /// record and readiness; only a complete 656-byte user copy consumes the prepared slot.
    #[cfg(target_arch = "riscv64")]
    #[inline(never)]
    pub(crate) unsafe fn dispatch_formal_audit_stream(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
    ) -> Result<[u64; 3], KernelStatus> {
        use shared::kernel_abi::*;
        if request.control.operation().0 >= META_OPERATION_CLOSE.0 {
            return Err(KernelStatus::OperationDenied);
        }
        if request.control.operation() != AUDIT_STREAM_OPERATION_DRAIN {
            return unsafe { Self::dispatch_formal_audit_checkpoint(target, execution, request) };
        }
        if request.control.mode() != InvokeMode::Receive
            || request.control.inline_count() != 2
            || request.control.attachment_count() != 0
            || request.deadline != AbsoluteDeadline::new(0, 0)
            || request.descriptor != RawHandle::INVALID
            || request.inline_words[1] != AUDIT_STREAM_RECORD_BYTES
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let now = unsafe { Self::formal_boot_now(target) }?;
        let (start, _, _, _) = unsafe {
            Self::resolve_formal_audit_authority(
                target,
                execution,
                request.target,
                Rights::from_bits(AUDIT_STREAM_RIGHT_DRAIN),
                now,
            )
        }?;
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let mut authority = InvocationAuthority::new(invocations, waits);
        let mut prepared = MaybeUninit::uninit();
        unsafe { authority.prepare_terminal_audit_drain_into(prepared.as_mut_ptr())? };
        let prepared = unsafe { prepared.assume_init() };
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let permit = lifecycle.prepare_current_audit_record_write(request.inline_words[0])?;
        if permit.process() != start.process
            || permit.thread() != start.thread
            || permit.address_space() != start.address_space
            || permit.lifecycle_epoch() != start.lifecycle_epoch
            || permit.address_space_satp() != execution.address_space_satp()
        {
            return Err(KernelStatus::StalePermit);
        }
        let mut encoded = [0u8; shared::audit_record::INVOCATION_AUDIT_RECORD_BYTES];
        prepared
            .record()
            .to_wire_record()?
            .encode_into(&mut encoded)
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        authority.revalidate_terminal_audit_drain(&prepared)?;
        crate::uaccess::copy_to_current_user(permit, &encoded)?;
        let _ = authority.commit_terminal_audit_drain(prepared);
        Ok([AUDIT_STREAM_RECORD_BYTES, 0, 0])
    }

    #[cfg(target_arch = "riscv64")]
    unsafe fn dispatch_formal_audit_checkpoint(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
    ) -> Result<[u64; 3], KernelStatus> {
        use shared::kernel_abi::*;
        let operation = request.control.operation();
        let expected_count = match operation {
            AUDIT_STREAM_OPERATION_READ_PROGRESS => 1,
            AUDIT_STREAM_OPERATION_SEAL_PREFIX | AUDIT_STREAM_OPERATION_ACKNOWLEDGE_PREFIX => 2,
            _ => return Err(KernelStatus::UnsupportedOperation),
        };
        if request.control.mode() != InvokeMode::Blocking
            || request.control.inline_count() != expected_count
            || request.control.attachment_count() != 0
            || request.deadline != AbsoluteDeadline::new(0, 0)
            || request.descriptor != RawHandle::INVALID
            || request.inline_words[0] == 0
            || (expected_count == 1 && request.inline_words[1] != 0)
            || (expected_count == 2 && request.inline_words[1] == 0)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let now = unsafe { Self::formal_boot_now(target) }?;
        let (_, generation, _, _) = unsafe {
            Self::resolve_formal_audit_authority(
                target,
                execution,
                request.target,
                Rights::from_bits(AUDIT_STREAM_RIGHT_DRAIN),
                now,
            )
        }?;
        if request.inline_words[0] != generation.raw() {
            return Err(KernelStatus::StaleHandle);
        }
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let mut authority = InvocationAuthority::new(invocations, waits);
        let (prefix, in_flight_cut) = match operation {
            AUDIT_STREAM_OPERATION_READ_PROGRESS => authority.read_audit_progress(generation)?,
            AUDIT_STREAM_OPERATION_SEAL_PREFIX => {
                let prefix = authority.seal_audit_prefix(generation, request.inline_words[1])?;
                (prefix, prefix.cut)
            }
            AUDIT_STREAM_OPERATION_ACKNOWLEDGE_PREFIX => {
                let prefix =
                    authority.acknowledge_audit_prefix(generation, request.inline_words[1])?;
                (prefix, 0)
            }
            _ => unreachable!(),
        };
        let counts = u64::from(prefix.delivered) | (u64::from(prefix.withdrawn) << 32);
        Ok([prefix.cut, counts, in_flight_cut])
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_audit_wait(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: WaitControlRequest,
        scheduler_target: Option<(ObjectRef, ObjectRef, usize)>,
    ) -> Result<PreparedFormalAuditWait, KernelStatus> {
        let (handle, interests) = match request.arguments {
            WaitArguments::One {
                target, interests, ..
            } if request.control.operation() == shared::kernel_abi::WaitOperation::WaitOne
                && request.control.spec_count() == 0 =>
            {
                (target, interests)
            }
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        if interests != shared::kernel_abi::AUDIT_STREAM_READABLE {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let now = unsafe { Self::formal_boot_now(target) }?;
        let deadline = validate_formal_object_wait_deadline(now, request)?;
        let (start, generation, capability, source) = unsafe {
            Self::resolve_formal_audit_authority(
                target,
                execution,
                handle,
                Rights::from_bits(shared::kernel_abi::AUDIT_STREAM_RIGHT_WAIT),
                deadline,
            )
        }?;
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let current = lifecycle.current_formal_execution()?;
        let (target_start, address_space) = match scheduler_target {
            Some((process, thread, satp)) => {
                let (start, address_space) = unsafe {
                    Self::preflight_formal_active_wait_target(
                        target, execution, process, thread, satp,
                    )
                }?;
                (Some(start), Some(address_space))
            }
            None => {
                let old_space = ObjectRef::new(
                    HandleType::AddressSpace,
                    start.address_space.slot,
                    start.address_space.generation,
                )
                .ok_or(KernelStatus::StalePermit)?;
                let hart = lifecycle.current_formal_virtual_hart(&current)?;
                (
                    None,
                    Some(lifecycle.preflight_address_space_switch(Some(old_space), None, hart)?),
                )
            }
        };
        Ok(PreparedFormalAuditWait {
            current,
            start,
            generation,
            capability,
            source,
            request,
            now,
            address_space,
            target_start,
        })
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_audit_wait(
        target: *mut Self,
        prepared: PreparedFormalAuditWait,
    ) -> Result<FormalOrdinaryWaitCommit, KernelStatus> {
        let handle = match prepared.request.arguments {
            WaitArguments::One { target, .. } => target,
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        let live = unsafe {
            Self::resolve_formal_audit_authority(
                target,
                &prepared.current,
                handle,
                Rights::from_bits(shared::kernel_abi::AUDIT_STREAM_RIGHT_WAIT),
                Deadline::new(
                    prepared.request.deadline.ticks,
                    prepared.request.deadline.clock_epoch,
                ),
            )
        }?;
        if live
            != (
                prepared.start,
                prepared.generation,
                prepared.capability,
                prepared.source,
            )
        {
            return Err(KernelStatus::StalePermit);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let table = lifecycle.process_handle_table(prepared.start.process)?;
        let invocations = unsafe { &*core::ptr::addr_of!((*target).invocations) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let thread = ThreadKey::new(
            prepared.current.thread().slot,
            prepared.current.thread().generation,
        )
        .ok_or(KernelStatus::StalePermit)?;
        commit_formal_object_wait(
            table,
            invocations,
            waits,
            thread,
            prepared.request,
            prepared.now,
            prepared.address_space,
            prepared.target_start,
        )
    }

    /// Observe only the Buffer window already published for the exact current root. Its live
    /// capability and custody journal select the mapping; the request supplies no address.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_ordinary_buffer_describe_local_window(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        table: &HandleTable<MAX_HANDLES_PER_PROCESS>,
        request: CapInvokeRequest,
    ) -> TrapResultWords {
        let result = (|| {
            let (start, _, _) =
                unsafe { Self::rebind_formal_current_ordinary_root(target, execution) }?;
            if request.control.operation()
                != shared::kernel_abi::BUFFER_OPERATION_DESCRIBE_LOCAL_WINDOW
            {
                return Err(KernelStatus::UnsupportedOperation);
            }
            let now = unsafe { Self::formal_boot_now(target) }?;
            let objects = unsafe { &*core::ptr::addr_of!((*target).objects) };
            crate::lifecycle::route_buffer_describe_local_window(
                start, table, objects, request, now,
            )
        })();
        match result {
            Ok([a1, a2, a3]) => TrapResultWords {
                words: [KernelStatus::Success as u64, a1, a2, a3],
            },
            Err(status) => TrapResultWords {
                words: [status as u64, 0, 0, 0],
            },
        }
    }

    /// Ordinary SYSTEM roots use the same lifecycle clock composite as PM/MM.  The current
    /// publication supplies the live HandleTable; the initial table is provenance only and is
    /// intentionally not compared here.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_ordinary_clock_now(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        table: &HandleTable<MAX_HANDLES_PER_PROCESS>,
        request: CapInvokeRequest,
    ) -> TrapResultWords {
        let failure = |status| TrapResultWords {
            words: [status as u64, 0, 0, 0],
        };
        let (current, is_mm) =
            match unsafe { Self::validate_formal_current_active_root_trap(target) } {
                Ok(value) => value,
                Err(status) => return failure(status),
            };
        if is_mm
            || current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return failure(KernelStatus::StalePermit);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let start = match lifecycle.start_fact(current.process()) {
            Ok(start) => start,
            Err(status) => return failure(status),
        };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let (_, receipt) = match ledger.active_started_root_runtime_facts(start) {
            Ok(facts) => facts,
            Err(status) => return failure(status),
        };
        let (_, expected_clock) =
            match Self::formal_ordinary_root_handles(ledger, receipt.root_index()) {
                Some(handles) => handles,
                None => return failure(KernelStatus::OperationDenied),
            };
        if request.target != expected_clock {
            return failure(KernelStatus::OperationDenied);
        }
        let now = match unsafe { Self::formal_boot_now(target) } {
            Ok(now) => now,
            Err(status) => return failure(status),
        };
        unsafe {
            Self::dispatch_formal_boot_clock_now_for_start(target, start, table, request, now)
        }
    }

    /// Ordinary ProcessSelf::DescribeBootContext derives identity from the exact current
    /// lifecycle StartFact and validates the current (possibly evolved) HandleTable grant.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_ordinary_describe_boot_context(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        table: &HandleTable<MAX_HANDLES_PER_PROCESS>,
        request: CapInvokeRequest,
    ) -> TrapResultWords {
        let failure = |status| TrapResultWords {
            words: [status as u64, 0, 0, 0],
        };
        let (current, is_mm) =
            match unsafe { Self::validate_formal_current_active_root_trap(target) } {
                Ok(value) => value,
                Err(status) => return failure(status),
            };
        if is_mm
            || current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return failure(KernelStatus::StalePermit);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let start = match lifecycle.start_fact(current.process()) {
            Ok(start) => start,
            Err(status) => return failure(status),
        };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let (_, receipt) = match ledger.active_started_root_runtime_facts(start) {
            Ok(facts) => facts,
            Err(status) => return failure(status),
        };
        let (expected_process, _) =
            match Self::formal_ordinary_root_handles(ledger, receipt.root_index()) {
                Some(handles) => handles,
                None => return failure(KernelStatus::OperationDenied),
            };
        if request.target != expected_process {
            return failure(KernelStatus::OperationDenied);
        }
        let now = match unsafe { Self::formal_boot_now(target) } {
            Ok(now) => now,
            Err(status) => return failure(status),
        };
        lifecycle
            .describe_boot_process_context(current.process(), table, request, now)
            .map(|observation| TrapResultWords {
                words: [
                    KernelStatus::Success as u64,
                    observation.to_result_words()[0],
                    observation.to_result_words()[1],
                    observation.to_result_words()[2],
                ],
            })
            .unwrap_or_else(failure)
    }

    /// Commit or exactly replay PM's BootRootReady publication through the existing production
    /// joint gate. The returned WakeBatch is operational output and must be consumed by the trap
    /// scheduler boundary even though the one-running-PM state cannot currently contain a waiter.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_pm_boot_root_ready(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        table: &HandleTable<MAX_HANDLES_PER_PROCESS>,
        ready_contract_digest: [u8; 32],
    ) -> Result<WakeBatch<PRODUCTION_THREAD_SLOTS>, KernelStatus> {
        let start = unsafe { Self::validate_formal_pm_initial_table(target, execution, table) }?;
        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        if ledger.active_runtime_root_is_mm(start.process)? {
            return Err(KernelStatus::OperationDenied);
        }
        let caller = lifecycle.preflight_boot_root_ready(start.process)?;
        let mut prepared = MaybeUninit::uninit();
        unsafe {
            ledger
                .preflight_root_ready_from_lifecycle_with_wait_into(
                    caller,
                    ready_contract_digest,
                    waits,
                    prepared.as_mut_ptr(),
                )
                .map_err(|error| match error {
                    BootGenerationLedgerError::WaitAuthorityRejected(status) => status,
                    BootGenerationLedgerError::WrongPhase => KernelStatus::WrongState,
                    BootGenerationLedgerError::WrongGeneration
                    | BootGenerationLedgerError::InvalidReadyReceipt
                    | BootGenerationLedgerError::StaleSourceLease => KernelStatus::StalePermit,
                    _ => KernelStatus::OperationDenied,
                })?;
            let prepared = &mut *prepared.as_mut_ptr();
            if !prepared.wakes().as_slice().is_empty() {
                return Err(KernelStatus::OperationDenied);
            }
            let _ = ledger.commit_root_ready_with_wait_in_place(prepared, waits);
            Ok(*prepared.wakes())
        }
    }

    /// Ordinary active-root Ready preflight.  Lifecycle derives the caller identity, while the
    /// ledger joins its exact receipt to the WaitCore shadow publication before either authority
    /// is mutated.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_ordinary_boot_root_ready(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        ready_contract_digest: [u8; 32],
    ) -> Result<PreparedBootRootReadyWait<PRODUCTION_THREAD_SLOTS>, KernelStatus> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            Self::preflight_formal_ordinary_boot_root_ready_into(
                target,
                execution,
                ready_contract_digest,
                output.as_mut_ptr(),
            )?;
            Ok(output.assume_init())
        }
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_ordinary_boot_root_ready_into(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        ready_contract_digest: [u8; 32],
        output: *mut PreparedBootRootReadyWait<PRODUCTION_THREAD_SLOTS>,
    ) -> Result<(), KernelStatus> {
        let (current, is_mm) = unsafe { Self::validate_formal_current_active_root_trap(target) }?;
        if is_mm
            || current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let caller = lifecycle.preflight_boot_root_ready(current.process())?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let waits = unsafe { &*core::ptr::addr_of!((*target).waits) };
        unsafe {
            ledger.preflight_root_ready_from_lifecycle_with_wait_into(
                caller,
                ready_contract_digest,
                waits,
                output,
            )
        }
        .map_err(|error| match error {
            BootGenerationLedgerError::WaitAuthorityRejected(status) => status,
            BootGenerationLedgerError::WrongPhase => KernelStatus::WrongState,
            BootGenerationLedgerError::WrongGeneration
            | BootGenerationLedgerError::InvalidReadyReceipt
            | BootGenerationLedgerError::StaleSourceLease => KernelStatus::StalePermit,
            _ => KernelStatus::OperationDenied,
        })
    }

    /// Commit half of ordinary Ready.  The caller must have completed publication's whole-batch
    /// preflight against the token returned above; only the fixed ledger/WaitCore mutation occurs.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_ordinary_boot_root_ready(
        target: *mut Self,
        prepared: PreparedBootRootReadyWait<PRODUCTION_THREAD_SLOTS>,
    ) -> BootGenerationWaitCommit<BootGenerationHealth, PRODUCTION_THREAD_SLOTS> {
        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let mut prepared = prepared;
        let health = ledger.commit_root_ready_with_wait_in_place(&mut prepared, waits);
        BootGenerationWaitCommit::new(health, *prepared.wakes())
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_ordinary_boot_root_ready_in_place(
        target: *mut Self,
        prepared: *mut PreparedBootRootReadyWait<PRODUCTION_THREAD_SLOTS>,
    ) -> BootGenerationHealth {
        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        unsafe { ledger.commit_root_ready_with_wait_in_place(&mut *prepared, waits) }
    }

    /// Formal MM `BootRootReady` production call graph.  The formal dispatcher has already
    /// proved the PM Waiting target and its exact registration; this wrapper only re-derives the
    /// current MM fact/table under the aggregate gate before entering the shared production path.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_mm_boot_root_ready(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        wake: PreparedFormalMmReadyWake,
        ready_contract_digest: [u8; 32],
        output: &mut MaybeUninit<
            BootGenerationWaitCommit<BootGenerationHealth, PRODUCTION_THREAD_SLOTS>,
        >,
    ) -> Result<(), FormalMmReadyDispatchError> {
        let start = unsafe { Self::validate_formal_current_mm_trap(target) }?;
        if start.process() != execution.process()
            || start.thread() != execution.thread()
            || start.address_space_satp() != execution.address_space_satp()
            || start.frame() != execution.frame()
            || start.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(FormalMmReadyDispatchError::Fatal(KernelStatus::StalePermit));
        }
        let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let resident = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
        let memory_control = unsafe { &mut *core::ptr::addr_of_mut!((*target).memory_control) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        if wake.pm_start() != lifecycle.start_fact(wake.pm_start().process)? {
            return Err(FormalMmReadyDispatchError::Fatal(KernelStatus::StalePermit));
        }
        boot.preflight_formal_c3_current_mm_canonical_handles(lifecycle, start.process())?;
        waits.preflight_exact_waiting_registration(
            wake.pm_wait,
            wake.source,
            START_PERMIT_READY_MASK,
        )?;
        boot.commit_production_mm_ready_outcome(
            ledger,
            lifecycle,
            resident,
            memory_control,
            waits,
            start.process(),
            ready_contract_digest,
            output,
        )
        .map_err(FormalMmReadyDispatchError::Fatal)
        .and_then(|outcome| match outcome {
            crate::boot_materializer::BootMaterializerCommitOutcome::Committed => Ok(()),
            crate::boot_materializer::BootMaterializerCommitOutcome::Retry { stage, status } => {
                Err(FormalMmReadyDispatchError::Retry { stage, status })
            }
        })
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn observe_formal_committed_mm_boot_root_ready(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        table: &HandleTable<MAX_HANDLES_PER_PROCESS>,
        ready_contract_digest: [u8; 32],
    ) -> Result<BootGenerationHealth, KernelStatus> {
        if ready_contract_digest == [0; 32] {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let current = unsafe { Self::validate_formal_current_committed_mm_trap(target) }?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let start = lifecycle.start_fact(current.process())?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
        let memory_control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };
        boot.preflight_formal_c3_committed_mm_canonical_handles(memory_control, start, table)?;
        boot.observe_committed_mm_ready(ledger, memory_control, start, table, ready_contract_digest)
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn take_formal_mm_ready_wait_result(
        target: *mut Self,
        wait: WaitId,
    ) -> Result<crate::wait::WaitResult, KernelStatus> {
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        waits.take_result(wait)
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn formal_boot_now(target: *mut Self) -> Result<Deadline, KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let clock_epoch = ledger
            .boot_clock_epoch()
            .map_err(|_| KernelStatus::WrongState)?;
        if clock_epoch == 0 {
            return Err(KernelStatus::StalePermit);
        }
        let ticks: usize;
        unsafe {
            core::arch::asm!(
                "rdtime {ticks}",
                ticks = out(reg) ticks,
                options(nomem, nostack, preserves_flags)
            );
        }
        Ok(Deadline::new(ticks as u64, clock_epoch))
    }

    /// Effect-free MM vs post-MM StartPermit classification. This is not StartCommit authority.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn classify_formal_pm_start_commit(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
    ) -> Result<FormalStartPermitRoute, KernelStatus> {
        let current = unsafe { Self::validate_formal_current_pm_trap(target) }
            .or_else(|_| unsafe { Self::validate_formal_unhealthy_pm_trap(target) })?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.frame() != execution.frame()
            || request.control.operation().0 != START_PERMIT_OPERATION_COMMIT.0
            || request.control.mode() != shared::kernel_abi::InvokeMode::Blocking
            || request.control.inline_count() != 0
            || request.control.attachment_count() != 0
            || request.inline_words != [0, 0]
            || request.descriptor != RawHandle::INVALID
            || request.deadline.clock_epoch == 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let permit = lifecycle.resolve_process_handle_object(
            current.process(),
            request.target,
            HandleType::StartPermit,
            Rights::NONE,
        )?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let root = ledger.published_root_plan_for_permit(current.process(), permit)?;
        Ok(classify_formal_start_permit_route(root))
    }

    #[cfg(target_arch = "riscv64")]
    #[inline(never)]
    pub(crate) unsafe fn dispatch_formal_post_mm_start_commit(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
        scratch: &mut crate::boot_start::BootStartScratch<PRODUCTION_PUBLICATION_PERMITS>,
    ) -> Result<TrapResultWords, KernelStatus> {
        let current = unsafe { Self::validate_formal_current_pm_trap(target) }
            .or_else(|_| unsafe { Self::validate_formal_unhealthy_pm_trap(target) })?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.frame() != execution.frame()
            || request.control.operation().0 != START_PERMIT_OPERATION_COMMIT.0
            || request.control.mode() != shared::kernel_abi::InvokeMode::Blocking
            || request.control.inline_count() != 0
            || request.control.attachment_count() != 0
            || request.inline_words != [0, 0]
            || request.descriptor != RawHandle::INVALID
            || request.deadline.clock_epoch == 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let now = unsafe { Self::formal_boot_now(target) }?;
        if request.deadline.clock_epoch != now.clock_epoch {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        if request.deadline.ticks <= now.ticks {
            return Err(KernelStatus::DeadlineExceeded);
        }
        let (permit, root) = {
            let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
            let capability = lifecycle.process_handle_table(current.process())?.resolve(
                request.target,
                HandleType::StartPermit,
                Rights::NONE,
            )?;
            let permit = capability.object;
            let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
            let root = ledger.published_root_plan_for_permit(current.process(), permit)?;
            let revocation =
                lifecycle.boot_root_permit_observation_revocation(current.process(), root)?;
            capability
                .grant
                .permits(Rights::NONE, now, 0, revocation)
                .map_err(map_grant_use_error)?;
            if !matches!(
                classify_formal_start_permit_route(root),
                FormalStartPermitRoute::PostMm
            ) {
                return Err(KernelStatus::OperationDenied);
            }
            if let Some(fact) = lifecycle.observe_boot_root_start_commit(root)? {
                ledger.validate_retained_root_start_observation(root, fact)?;
                return Ok(TrapResultWords {
                    words: [
                        KernelStatus::Success as u64,
                        shared::kernel_abi::START_COMMIT_OUTCOME_STARTED,
                        fact.lifecycle_epoch.raw(),
                        fact.start_commit_sequence,
                    ],
                });
            }
            if ledger.phase() != BootGenerationPhase::Active {
                return Err(KernelStatus::WrongState);
            }
            (permit, root)
        };
        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let endpoint_arena = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let mut endpoints = EndpointAuthority::new(endpoint_arena, waits);
        let publication_permits =
            unsafe { &mut *core::ptr::addr_of_mut!((*target).publication_permits) };
        let memory_control = unsafe { &mut *core::ptr::addr_of_mut!((*target).memory_control) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let devices = objects.devices_mut();
        let fault = unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) };
        let resident = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
        let device_owner = unsafe { &mut *core::ptr::addr_of_mut!((*target).device_generation) };
        let commit = match boot.start_production_post_mm_root(
            ledger,
            lifecycle,
            &mut endpoints,
            publication_permits,
            unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) },
            devices,
            fault,
            resident,
            device_owner,
            current.process(),
            permit,
            now,
            scratch,
        ) {
            Ok(commit) => commit,
            Err(error) => {
                if !error.wakes().as_slice().is_empty() {
                    production_boot_fatal();
                }
                if ledger
                    .root_termination_fact(root.process())
                    .unwrap_or_else(|_| production_boot_fatal())
                    .is_some()
                {
                    if boot.handoff_phase()
                        != crate::boot_memory_handoff::BootMemoryHandoffPhase::Committed
                        || memory_control.phase()
                            != crate::memory_control::MemoryControlPhase::Active
                    {
                        production_boot_fatal();
                    }
                    let termination = lifecycle
                        .termination_fact(root.process())
                        .unwrap_or_else(|_| production_boot_fatal());
                    let status = formal_post_mm_terminal_start_failure_status(
                        ledger,
                        root,
                        termination,
                        error.error(),
                    )
                    .unwrap_or_else(|_| production_boot_fatal());
                    return Ok(TrapResultWords {
                        words: [
                            KernelStatus::Success as u64,
                            shared::kernel_abi::START_COMMIT_OUTCOME_TARGET_FAILED,
                            termination.lifecycle_epoch.raw(),
                            status as u64,
                        ],
                    });
                }
                let health = ledger.health();
                let post_mm_shape = match (health, formal_known_root_mask(ledger)) {
                    (Some(health), Ok(known_mask)) => classify_formal_pm_trap_shape(
                        health,
                        known_mask,
                        boot.handoff_phase(),
                        memory_control.phase(),
                        boot.pm_current_runtime_open(),
                        ledger.pending_source_release().is_some(),
                    ),
                    _ => Err(KernelStatus::WrongState),
                };
                match classify_formal_post_mm_start_failure(
                    error.error(),
                    ledger.phase(),
                    health,
                    post_mm_shape,
                ) {
                    FormalPostMmStartFailureDisposition::Reply(status) => {
                        return Err(status);
                    }
                    FormalPostMmStartFailureDisposition::Fatal => {
                        production_boot_fatal();
                    }
                }
            }
        };
        if !commit.wakes().as_slice().is_empty() {
            production_boot_fatal();
        }
        let fact = *commit.value();
        Ok(TrapResultWords {
            words: [
                KernelStatus::Success as u64,
                shared::kernel_abi::START_COMMIT_OUTCOME_STARTED,
                fact.lifecycle_epoch.raw(),
                fact.start_commit_sequence,
            ],
        })
    }

    #[cfg(target_arch = "riscv64")]
    #[inline(never)]
    pub(crate) unsafe fn dispatch_formal_mm_start_commit(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
        scratch: &mut crate::boot_start::BootStartScratch<PRODUCTION_PUBLICATION_PERMITS>,
    ) -> Result<TrapResultWords, KernelStatus> {
        let current = unsafe { Self::validate_formal_current_pm_trap(target) }
            .or_else(|_| unsafe { Self::validate_formal_unhealthy_pm_trap(target) })?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.frame() != execution.frame()
            || request.control.operation().0 != START_PERMIT_OPERATION_COMMIT.0
            || request.control.mode() != shared::kernel_abi::InvokeMode::Blocking
            || request.control.inline_count() != 0
            || request.control.attachment_count() != 0
            || request.inline_words != [0, 0]
            || request.descriptor != RawHandle::INVALID
            || request.deadline.clock_epoch == 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let now = unsafe { Self::formal_boot_now(target) }?;
        if request.deadline.clock_epoch != now.clock_epoch {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        if request.deadline.ticks <= now.ticks {
            return Err(KernelStatus::DeadlineExceeded);
        }
        let permit = {
            let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
            let capability = lifecycle.process_handle_table(current.process())?.resolve(
                request.target,
                HandleType::StartPermit,
                Rights::NONE,
            )?;
            let permit = capability.object;
            let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
            let root = ledger.published_root_plan_for_permit(current.process(), permit)?;
            if !matches!(
                classify_formal_start_permit_route(root),
                FormalStartPermitRoute::Mm
            ) {
                return Err(KernelStatus::OperationDenied);
            }
            let revocation =
                lifecycle.boot_root_permit_observation_revocation(current.process(), root)?;
            capability
                .grant
                .permits(Rights::NONE, now, 0, revocation)
                .map_err(map_grant_use_error)?;
            if let Some(fact) = lifecycle.observe_boot_root_start_commit(root)? {
                ledger.validate_retained_root_start_observation(root, fact)?;
                return Ok(TrapResultWords {
                    words: [
                        KernelStatus::Success as u64,
                        shared::kernel_abi::START_COMMIT_OUTCOME_STARTED,
                        fact.lifecycle_epoch.raw(),
                        fact.start_commit_sequence,
                    ],
                });
            }
            if ledger.phase() != BootGenerationPhase::Active {
                return Err(KernelStatus::WrongState);
            }
            permit
        };
        let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
        let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        let endpoint_arena = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let mut endpoints = EndpointAuthority::new(endpoint_arena, waits);
        let publication_permits =
            unsafe { &mut *core::ptr::addr_of_mut!((*target).publication_permits) };
        let memory_control = unsafe { &mut *core::ptr::addr_of_mut!((*target).memory_control) };
        let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
        let devices = objects.devices_mut();
        let fault = unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) };
        let resident = unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) };
        let commit = match boot.start_production_mm(
            ledger,
            lifecycle,
            &mut endpoints,
            publication_permits,
            memory_control,
            devices,
            fault,
            resident,
            permit,
            now,
            scratch,
        ) {
            Ok(commit) => commit,
            Err(error) => {
                if !error.wakes().as_slice().is_empty() {
                    production_boot_fatal();
                }
                return Err(crate::boot_runtime::materializer_status(error.error()));
            }
        };
        if !commit.wakes().as_slice().is_empty() {
            production_boot_fatal();
        }
        let fact = *commit.value();
        Ok(TrapResultWords {
            words: [
                KernelStatus::Success as u64,
                shared::kernel_abi::START_COMMIT_OUTCOME_STARTED,
                fact.lifecycle_epoch.raw(),
                fact.start_commit_sequence,
            ],
        })
    }

    /// Canonical WaitOne on the MM permit after PM Ready.  The ledger source is already
    /// CommitEligible, so the same wait parser/core must return Immediate and no scheduler or VM
    /// state is prepared or changed.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_mm_permit_wait(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: WaitControlRequest,
    ) -> Result<TrapResultWords, KernelStatus> {
        let current = unsafe { Self::validate_formal_current_pm_trap(target) }?;
        let (raw, interests) = match request.arguments {
            WaitArguments::One {
                target, interests, ..
            } if request.control.operation() == WaitOperation::WaitOne
                && request.control.spec_count() == 0 =>
            {
                (target, interests)
            }
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        let expected_raw =
            shared::system_boot::pm_child_start_permit(shared::system_boot::C3_MM_ROOT_INDEX)
                .ok_or(KernelStatus::StalePermit)?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.frame() != execution.frame()
            || raw != expected_raw
            || interests != START_PERMIT_READY_MASK
        {
            return Err(KernelStatus::OperationDenied);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let permit = lifecycle.resolve_process_handle_object(
            current.process(),
            raw,
            HandleType::StartPermit,
            Rights::NONE,
        )?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let root = ledger.published_root_plan_for_permit(current.process(), permit)?;
        let health = ledger.health().ok_or(KernelStatus::WrongState)?;
        let pm_bit = 1u16 << shared::system_boot::C3_PM_ROOT_INDEX;
        let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
        if root.root_index() != shared::system_boot::C3_MM_ROOT_INDEX
            || health.started_mask != pm_bit
            || health.ready_mask != pm_bit
            || !boot.pm_started()
            || boot.handoff_phase() != BootMemoryHandoffPhase::Prepared
        {
            return Err(KernelStatus::OperationDenied);
        }
        let source = ledger.resolve_start_permit_wait_source(permit, interests)?;
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let (_, readiness) = waits.source_snapshot(source)?;
        if readiness & interests == 0 {
            return Err(KernelStatus::WrongState);
        }
        let now = unsafe { Self::formal_boot_now(target) }?;
        let thread = ThreadKey::new(current.thread().slot, current.thread().generation)
            .ok_or(KernelStatus::StalePermit)?;
        let table = lifecycle.process_handle_table(current.process())?;
        let adapter = FormalBootPermitWaitObjects {
            lifecycle,
            ledger,
            owner: current.process(),
        };
        match prepare_wait_control(table, &adapter, waits, thread, request, now)? {
            WaitStart::Immediate(result) => Ok(formal_wait_result(result)),
            WaitStart::Prepared(_) => production_boot_fatal(),
        }
    }

    /// Close the exact PM observation, first committing typed abandonment if still Prepared.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_permit_close(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
        scratch: &mut crate::boot_start::BootStartScratch<PRODUCTION_PUBLICATION_PERMITS>,
    ) -> Result<TrapResultWords, KernelStatus> {
        let current = unsafe { Self::validate_formal_current_pm_trap(target) }
            .or_else(|_| unsafe { Self::validate_formal_unhealthy_pm_trap(target) })?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.frame() != execution.frame()
            || request.control.operation() != META_OPERATION_CLOSE
            || request.control.mode() != shared::kernel_abi::InvokeMode::Blocking
            || request.control.inline_count() != 0
            || request.control.attachment_count() != 0
            || request.deadline != shared::kernel_abi::AbsoluteDeadline::new(0, 0)
            || request.inline_words != [0, 0]
            || request.descriptor != RawHandle::INVALID
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let permit = lifecycle.resolve_process_handle_object(
            current.process(),
            request.target,
            HandleType::StartPermit,
            Rights::NONE,
        )?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let root = ledger.published_root_plan_for_permit(current.process(), permit)?;
        let prepared_target = matches!(lifecycle.observe_boot_root_start_commit(root), Ok(None));
        let close = if prepared_target {
            lifecycle.preflight_abandon_boot_permit_observation(
                current.process(),
                root,
                request.target,
            )?
        } else {
            lifecycle.preflight_close_terminal_boot_permit(
                current.process(),
                root,
                request.target,
            )?
        };
        if prepared_target {
            if !matches!(
                classify_formal_start_permit_route(root),
                FormalStartPermitRoute::PostMm
            ) {
                return Err(KernelStatus::OperationDenied);
            }
            let memory_control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };
            if memory_control.phase() != MemoryControlPhase::Active {
                return Err(KernelStatus::WrongState);
            }
            let ledger = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot_generation) };
            let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
            let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
            let mut endpoints = EndpointAuthority::new(
                unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) },
                unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) },
            );
            let objects = unsafe { &mut *core::ptr::addr_of_mut!((*target).objects) };
            let abandoned = boot
                .abandon_production_post_mm_root(
                    ledger,
                    lifecycle,
                    &mut endpoints,
                    unsafe { &mut *core::ptr::addr_of_mut!((*target).publication_permits) },
                    unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) },
                    objects.devices_mut(),
                    unsafe { &mut *core::ptr::addr_of_mut!((*target).fault) },
                    unsafe { &mut *core::ptr::addr_of_mut!((*target).resident) },
                    current.process(),
                    permit,
                    scratch,
                )
                .map_err(map_boot_root_start_error)?;
            if !abandoned.wakes().as_slice().is_empty() {
                production_boot_fatal();
            }
        }
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        lifecycle.commit_close_terminal_boot_permit(close);
        Ok(TrapResultWords {
            words: [KernelStatus::Success as u64, 0, 0, 0],
        })
    }

    /// Read-only admission for the MM's one resumable WaitOne.  The endpoint capability, typed
    /// wait facet, deadline and MM -> idle AddressSpace transition are all fixed before the IPC
    /// authority is allowed to publish a Registering WaitCore record.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_mm_wait(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: WaitControlRequest,
    ) -> Result<PreparedFormalEndpointWait, KernelStatus> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            Self::preflight_formal_mm_wait_into(target, execution, request, output.as_mut_ptr())
        }?;
        Ok(unsafe { output.assume_init() })
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_mm_wait_into(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: WaitControlRequest,
        output: *mut PreparedFormalEndpointWait,
    ) -> Result<(), KernelStatus> {
        let current = unsafe { Self::validate_formal_current_mm_trap(target) }?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let (raw, interests, expected) = match request.arguments {
            WaitArguments::One {
                target,
                interests,
                expected,
            } if request.control.operation() == WaitOperation::WaitOne
                && request.control.spec_count() == 0 =>
            {
                (target, interests, expected)
            }
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        if raw != shared::system_boot::mm_system_memory_endpoint_handle()
            || interests != ENDPOINT_REQUEST_AVAILABLE
            || expected != 0
        {
            return Err(KernelStatus::OperationDenied);
        }
        if !request.deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let now = unsafe { Self::formal_boot_now(target) }?;
        let deadline = Deadline::new(request.deadline.ticks, request.deadline.clock_epoch);
        // The closed world already has PM's blocking StartPermit wait registered.  Admit the
        // MM timer only when that older wait is strictly later in the same clock epoch; then an
        // expire_due sweep can only wake this exact MM wait before PM becomes deliverable.  A
        // deadline already elapsed is intentionally left to the ordinary immediate path below.
        let existing_deadline = if now.ticks < deadline.ticks {
            unsafe { &*core::ptr::addr_of!((*target).waits) }.next_deadline()?
        } else {
            None
        };
        validate_formal_mm_wait_deadline(existing_deadline, now, deadline)?;

        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let trap = FormalWaitTrapIdentity::capture(lifecycle, ledger, &current)?;
        let table = lifecycle.process_handle_table(current.process())?;
        let rights = Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits());
        let capability = *table.resolve(raw, HandleType::Endpoint, rights)?;
        // The selector is MM-local; only the still-live pre-Ready materializer journal
        // identifies the Endpoint arena object installed at that slot.
        let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
        let endpoint = boot
            .initial_handle_object(shared::system_boot::C3_MM_ROOT_INDEX as usize, 4)
            .ok_or(KernelStatus::StalePermit)?;
        if capability.object != endpoint {
            return Err(KernelStatus::StalePermit);
        }
        let endpoint_arena = unsafe { &*core::ptr::addr_of!((*target).endpoints) };
        let wait_source = endpoint_arena.resolve_wait_source(
            capability.object,
            capability.grant.bounds.rights,
            interests,
        )?;
        let waited_revocation = endpoint_arena.current_revocation(capability.object)?;

        let old_space = ObjectRef::new(
            HandleType::AddressSpace,
            trap.caller_start.address_space.slot,
            trap.caller_start.address_space.generation,
        )
        .ok_or(KernelStatus::StalePermit)?;
        let virtual_hart = lifecycle.current_formal_virtual_hart(&current)?;
        let address_space =
            lifecycle.preflight_address_space_switch(Some(old_space), None, virtual_hart)?;
        let current_thread = ThreadKey::new(current.thread().slot, current.thread().generation)
            .ok_or(KernelStatus::StalePermit)?;
        unsafe {
            output.write(PreparedFormalEndpointWait {
                address_space: Some(address_space),
                current_thread,
                request,
                now,
                deadline,
                target_start: None,
                trap,
                waited_handle: raw,
                waited_capability: capability,
                wait_source,
                waited_revocation,
            });
        }
        Ok(())
    }

    /// Read-only admission for root-generic active sleep. The request carries no wait source, so
    /// the exact current root identity and optional Ready target are re-derived entirely from the
    /// active generation and publication before WaitCore may publish a timer-backed wait.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_active_sleep(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: WaitControlRequest,
        scheduler_target: Option<(ObjectRef, ObjectRef, usize)>,
    ) -> Result<PreparedFormalBootWaitSwitch, KernelStatus> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            Self::preflight_formal_active_sleep_into(
                target,
                execution,
                request,
                scheduler_target,
                output.as_mut_ptr(),
            )
        }?;
        Ok(unsafe { output.assume_init() })
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_active_sleep_into(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: WaitControlRequest,
        scheduler_target: Option<(ObjectRef, ObjectRef, usize)>,
        output: *mut PreparedFormalBootWaitSwitch,
    ) -> Result<(), KernelStatus> {
        let (current, _receipt) =
            unsafe { Self::validate_formal_current_started_root_trap(target) }?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        match request.arguments {
            WaitArguments::Many {
                spec_count: 0,
                spec_buffer,
            } if request.control.operation() == WaitOperation::WaitMany
                && request.control.spec_count() == 0
                && spec_buffer == RawHandle::INVALID => {}
            _ => return Err(KernelStatus::InvalidDescriptor),
        }
        if request.deadline.clock_epoch == 0 || !request.deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let now = unsafe { Self::formal_boot_now(target) }?;
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let trap = FormalWaitTrapIdentity::capture(lifecycle, ledger, &current)?;
        let (target_start, address_space) = match scheduler_target {
            Some((target_process, target_thread, target_satp)) => {
                let (start, address_space) = unsafe {
                    Self::preflight_formal_active_wait_target(
                        target,
                        execution,
                        target_process,
                        target_thread,
                        target_satp,
                    )
                }?;
                (Some(start), Some(address_space))
            }
            None => {
                let old_space = ObjectRef::new(
                    HandleType::AddressSpace,
                    trap.caller_start.address_space.slot,
                    trap.caller_start.address_space.generation,
                )
                .ok_or(KernelStatus::StalePermit)?;
                let virtual_hart = lifecycle.current_formal_virtual_hart(&current)?;
                let address_space = lifecycle.preflight_address_space_switch(
                    Some(old_space),
                    None,
                    virtual_hart,
                )?;
                (None, Some(address_space))
            }
        };
        let current_thread = ThreadKey::new(current.thread().slot, current.thread().generation)
            .ok_or(KernelStatus::StalePermit)?;
        unsafe {
            output.write(PreparedFormalBootWaitSwitch {
                address_space,
                current_thread,
                request,
                now,
                target_start,
                trap,
                waited_handle: RawHandle::INVALID,
                waited_object: None,
                wait_source: None,
                waited_revocation: None,
            });
        }
        Ok(())
    }

    /// Read-only post-MM admission for a ready root's provider Endpoint WaitOne. Identity/authentication
    /// remains exact, but the scheduling target is independently selected by publication rather
    /// than inferred from the endpoint or its eventual producer.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_active_endpoint_wait(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: WaitControlRequest,
        scheduler_target: Option<(ObjectRef, ObjectRef, usize)>,
    ) -> Result<PreparedFormalEndpointWait, KernelStatus> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            Self::preflight_formal_active_endpoint_wait_into(
                target,
                execution,
                request,
                scheduler_target,
                output.as_mut_ptr(),
            )
        }?;
        Ok(unsafe { output.assume_init() })
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_active_endpoint_wait_into(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: WaitControlRequest,
        scheduler_target: Option<(ObjectRef, ObjectRef, usize)>,
        output: *mut PreparedFormalEndpointWait,
    ) -> Result<(), KernelStatus> {
        let (current, receipt) =
            unsafe { Self::validate_formal_current_started_root_trap(target) }?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let root_index = receipt.root_index();
        let (expected_handle, _, _, _) = formal_provider_endpoint_contract(ledger, root_index)
            .ok_or(KernelStatus::OperationDenied)?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let (raw, interests, _expected) = match request.arguments {
            WaitArguments::One {
                target,
                interests,
                expected,
            } if request.control.operation() == WaitOperation::WaitOne
                && request.control.spec_count() == 0 =>
            {
                (target, interests, expected)
            }
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        let allowed = ENDPOINT_REQUEST_AVAILABLE
            | if root_index == shared::system_boot::C3_MM_ROOT_INDEX {
                shared::kernel_abi::ENDPOINT_FAULT_AVAILABLE
            } else {
                0
            };
        if raw != expected_handle || interests == 0 || interests & !allowed != 0 {
            return Err(KernelStatus::OperationDenied);
        }
        if !request.deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let now = unsafe { Self::formal_boot_now(target) }?;
        let deadline = Deadline::new(request.deadline.ticks, request.deadline.clock_epoch);
        if deadline.clock_epoch != now.clock_epoch {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        let health = ledger.health().ok_or(KernelStatus::WrongState)?;
        let pm_mm = (1u16 << shared::system_boot::C3_PM_ROOT_INDEX)
            | (1u16 << shared::system_boot::C3_MM_ROOT_INDEX);
        if health.ready_mask & (1u16 << root_index) == 0
            || health.started_mask & pm_mm != pm_mm
            || health.ready_mask & pm_mm != pm_mm
            || health.unhealthy.is_some()
            || ledger.pending_source_release().is_some()
            || unsafe { &*core::ptr::addr_of!((*target).boot) }.handoff_phase()
                != BootMemoryHandoffPhase::Committed
            || unsafe { &*core::ptr::addr_of!((*target).memory_control) }.phase()
                != MemoryControlPhase::Active
        {
            return Err(KernelStatus::WrongState);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let trap = FormalWaitTrapIdentity::capture(lifecycle, ledger, &current)?;
        let table = lifecycle.process_handle_table(current.process())?;
        let rights = Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits());
        let capability = *table.resolve(raw, HandleType::Endpoint, rights)?;
        // Resolve the provider-local selector through its live table, then authenticate the
        // published route against the root receipt; raw handle slots are not object slots.
        let route = {
            let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
            let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
            EndpointAuthority::new(endpoints, waits).route(capability.object)?
        };
        validate_formal_provider_endpoint_route(
            ledger,
            root_index,
            raw,
            route,
            current.process(),
            trap.caller_identity,
        )?;
        let endpoint_arena = unsafe { &*core::ptr::addr_of!((*target).endpoints) };
        let source = endpoint_arena.resolve_wait_source(
            capability.object,
            capability.grant.bounds.rights,
            interests,
        )?;
        let waited_revocation = endpoint_arena.current_revocation(capability.object)?;
        let waits = unsafe { &*core::ptr::addr_of!((*target).waits) };
        waits.source_snapshot(source)?;
        let (target_start, address_space) = match scheduler_target {
            Some((target_process, target_thread, target_satp)) => {
                let (start, address_space) = unsafe {
                    Self::preflight_formal_active_wait_target(
                        target,
                        execution,
                        target_process,
                        target_thread,
                        target_satp,
                    )
                }?;
                (Some(start), Some(address_space))
            }
            None => {
                let old_space = ObjectRef::new(
                    HandleType::AddressSpace,
                    trap.caller_start.address_space.slot,
                    trap.caller_start.address_space.generation,
                )
                .ok_or(KernelStatus::StalePermit)?;
                let virtual_hart = lifecycle.current_formal_virtual_hart(&current)?;
                let address_space = lifecycle.preflight_address_space_switch(
                    Some(old_space),
                    None,
                    virtual_hart,
                )?;
                (None, Some(address_space))
            }
        };
        let current_thread = ThreadKey::new(current.thread().slot, current.thread().generation)
            .ok_or(KernelStatus::StalePermit)?;
        unsafe {
            output.write(PreparedFormalEndpointWait {
                address_space,
                current_thread,
                request,
                now,
                deadline,
                target_start,
                trap,
                waited_handle: raw,
                waited_capability: capability,
                wait_source: source,
                waited_revocation,
            });
        }
        Ok(())
    }

    /// Commit the already-preflighted provider WaitOne through the full Endpoint+Invocation+Reply+
    /// WaitCore authority. A prepared wait is the only path that may return a resumable token;
    /// an immediate race result is taken from WaitCore before this function returns.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_endpoint_wait(
        target: *mut Self,
        prepared: PreparedFormalEndpointWait,
    ) -> Result<FormalEndpointWaitCommit, KernelStatus> {
        let mut prepared = MaybeUninit::new(prepared);
        unsafe { Self::commit_formal_endpoint_wait_in_place(target, prepared.as_mut_ptr()) }
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_endpoint_wait_in_place(
        target: *mut Self,
        prepared: *mut PreparedFormalEndpointWait,
    ) -> Result<FormalEndpointWaitCommit, KernelStatus> {
        let PreparedFormalEndpointWait {
            address_space,
            current_thread,
            request,
            now,
            deadline,
            target_start,
            trap,
            waited_handle,
            waited_capability,
            wait_source,
            waited_revocation,
        } = unsafe { core::ptr::read(prepared) };
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        trap.revalidate(lifecycle, ledger)?;
        let table = lifecycle.process_handle_table(trap.current_process)?;
        if table.snapshot_id() != trap.current_table_snapshot {
            return Err(KernelStatus::StalePermit);
        }
        let (raw, interests, _) = match request.arguments {
            WaitArguments::One {
                target,
                interests,
                expected,
            } if request.control.operation() == WaitOperation::WaitOne
                && request.control.spec_count() == 0 =>
            {
                (target, interests, expected)
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        if raw != waited_handle {
            return Err(KernelStatus::StalePermit);
        }
        let rights = Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits());
        let live_capability = *table.resolve(waited_handle, HandleType::Endpoint, rights)?;
        if live_capability != waited_capability {
            return Err(KernelStatus::StalePermit);
        }
        let route = {
            let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
            let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
            EndpointAuthority::new(endpoints, waits).route(live_capability.object)?
        };
        let (_, receipt) = ledger.active_started_root_runtime_facts(trap.caller_start)?;
        validate_formal_provider_endpoint_route(
            ledger,
            receipt.root_index(),
            waited_handle,
            route,
            trap.current_process,
            trap.caller_identity,
        )?;
        let endpoint_arena = unsafe { &*core::ptr::addr_of!((*target).endpoints) };
        let live_source = endpoint_arena.resolve_wait_source(
            waited_capability.object,
            waited_capability.grant.bounds.rights,
            interests,
        )?;
        let live_revocation = endpoint_arena.current_revocation(waited_capability.object)?;
        if live_source != wait_source || live_revocation != waited_revocation {
            return Err(KernelStatus::StalePermit);
        }
        let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
        let invocations = unsafe { &mut *core::ptr::addr_of_mut!((*target).invocations) };
        let replies = unsafe { &mut *core::ptr::addr_of_mut!((*target).replies) };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let objects = unsafe { &*core::ptr::addr_of!((*target).objects) };
        let mut ipc = IpcAuthority::new(endpoints, invocations, replies, waits);
        // Prepare errors precede WaitCore mutation, including grant rejection and exhausted
        // registration capacity. Return them to the caller without committing scheduler/AS state.
        let start = ipc.prepare_wait_control(table, objects, current_thread, request, now)?;
        let wait = match start {
            WaitStart::Immediate(result) => {
                return Ok(FormalEndpointWaitCommit::Immediate(formal_wait_result(
                    result,
                )));
            }
            WaitStart::Prepared(wait) => wait,
        };
        match ipc.commit_wait(wait, now) {
            Ok(WaitCommit::Immediate(result)) => {
                let exact = ipc
                    .take_wait_result(wait)
                    .unwrap_or_else(|_| production_boot_fatal());
                if exact != result {
                    production_boot_fatal();
                }
                Ok(FormalEndpointWaitCommit::Immediate(formal_wait_result(
                    exact,
                )))
            }
            Ok(WaitCommit::Waiting) => Ok(FormalEndpointWaitCommit::Waiting {
                wait,
                address_space,
                deadline,
                target_start,
            }),
            Err(_) => production_boot_fatal(),
        }
    }

    /// Resume preflight for the exact MM WaitOne identity captured by formal publication.  The
    /// target is derived from the generation receipt rather than from timer-interrupt payload.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_mm_wait_resume(
        target: *mut Self,
        process: ObjectRef,
        thread: ObjectRef,
        address_space_satp: usize,
        virtual_hart: u8,
    ) -> Result<PreparedAddressSpaceSwitch, KernelStatus> {
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let start = lifecycle.start_fact(process)?;
        if start.thread != thread || start.address_space.generation == 0 {
            return Err(KernelStatus::StalePermit);
        }
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let (blueprint, receipt) = ledger.active_pre_ready_root_runtime_facts(start)?;
        if receipt.root_index() != shared::system_boot::C3_MM_ROOT_INDEX
            || blueprint.root_index != shared::system_boot::C3_MM_ROOT_INDEX
            || receipt.process() != process
            || receipt.thread() != thread
            || receipt.address_space() != start.address_space
        {
            return Err(KernelStatus::StalePermit);
        }
        if address_space_satp == 0 || virtual_hart == 0 || virtual_hart >= 64 {
            return Err(KernelStatus::OperationDenied);
        }
        let space = ObjectRef::new(
            HandleType::AddressSpace,
            start.address_space.slot,
            start.address_space.generation,
        )
        .ok_or(KernelStatus::StalePermit)?;
        lifecycle.preflight_address_space_switch(None, Some(space), virtual_hart)
    }

    /// Published-health and PM-barrier admission for one interrupt-disabled resumable-idle activation.
    /// The returned generation is an observed scalar, never an authority or a value that may be
    /// cached across WFI.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_resumable_idle_generation(
        target: *mut Self,
    ) -> Result<BootGenerationId, KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        ledger.preflight_user_execution_admission()
    }

    /// The original interrupt-disabled idle mutation gate owns this private observation.
    /// Advertisement production rejoins the original Ready/lifecycle/Endpoint facts in this
    /// gate. The protected mailbox retains observations, never remote caller or import rights.
    #[cfg(all(target_arch = "riscv64", feature = "formal-m1"))]
    pub(crate) unsafe fn refresh_formal_local_workspace_binding(
        target: *mut Self,
        generation: BootGenerationId,
    ) -> Result<(), KernelStatus> {
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        if ledger.preflight_user_execution_admission()? != generation {
            return Err(KernelStatus::StalePermit);
        }
        let boot = unsafe { &mut *core::ptr::addr_of_mut!((*target).boot) };
        let mut exports = shared::local_workspace_channel::binding::NO_ADVERTISEMENTS;
        if let Some(instance) = boot.local_workspace_instance(generation)? {
            let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
            let endpoints = unsafe { &mut *core::ptr::addr_of_mut!((*target).endpoints) };
            let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
            for (index, slot) in exports.iter_mut().enumerate() {
                // Missing, pre-Ready, dying or stale providers withdraw their observation. The
                // local source must be authenticated SYSTEM; NORMAL never advertises these two
                // services even if a colliding local index/handle exists.
                let authority = EndpointAuthority::new(endpoints, waits);
                *slot = current_local_workspace_provider(
                    ledger, lifecycle, &authority, instance, index,
                )
                .ok()
                .map(|(_, observation)| observation);
            }
        }
        // Absence/failure only clears the private observation; existing resource progress
        // and scheduling retain their original admission and retry rules.
        let _ = boot.refresh_local_workspace_binding(generation, exports);
        Ok(())
    }

    /// Resume the exact waiter selected by the formal publication gate after the complete
    /// published topology was checked in the same interrupt-disabled, single-owner idle
    /// activation.  The saved publication identity may be the pre-Ready MM or any Active or
    /// terminal-only Unhealthy root.  This local rebind deliberately does not rescan global
    /// health; it rechecks the observed generation and exact lifecycle/root/AS identity only.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_resumable_wait_resume_after_idle_generation(
        target: *mut Self,
        observed_generation: BootGenerationId,
        process: ObjectRef,
        thread: ObjectRef,
        address_space_satp: usize,
        virtual_hart: u8,
    ) -> Result<PreparedAddressSpaceSwitch, KernelStatus> {
        if address_space_satp == 0 || virtual_hart == 0 || virtual_hart >= 64 {
            return Err(KernelStatus::OperationDenied);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let start = lifecycle.start_fact(process)?;
        if start.thread != thread {
            return Err(KernelStatus::StalePermit);
        }
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let (_, receipt) =
            ledger.started_root_runtime_facts_after_health_preflight(observed_generation, start)?;
        if !ledger.started_root_execution_available_after_health_preflight(
            observed_generation,
            &start,
            None,
        )? {
            return Err(KernelStatus::OperationDenied);
        }
        if receipt.process() != process
            || receipt.thread() != thread
            || receipt.address_space() != start.address_space
        {
            return Err(KernelStatus::StalePermit);
        }
        let space = ObjectRef::new(
            HandleType::AddressSpace,
            start.address_space.slot,
            start.address_space.generation,
        )
        .ok_or(KernelStatus::StalePermit)?;
        let prepared = lifecycle.preflight_address_space_switch(None, Some(space), virtual_hart)?;
        if prepared.target_satp() != Some(address_space_satp) {
            return Err(KernelStatus::StalePermit);
        }
        Ok(prepared)
    }

    /// Read-only half of the first truly blocking PM permit wait and PM -> MM switch.  Every
    /// lifecycle/publication/AddressSpace/VM check must complete before the caller runs
    /// `prepare_wait_control`, because that operation may publish Registering state.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_audit_wait_switch(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: WaitControlRequest,
    ) -> Result<PreparedFormalBootWaitSwitch, KernelStatus> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            Self::preflight_formal_audit_wait_switch_into(
                target,
                execution,
                request,
                output.as_mut_ptr(),
            )
        }?;
        Ok(unsafe { output.assume_init() })
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_audit_wait_switch_into(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: WaitControlRequest,
        output: *mut PreparedFormalBootWaitSwitch,
    ) -> Result<(), KernelStatus> {
        let current = unsafe { Self::validate_formal_current_pm_trap(target) }?;
        let (raw, interests) = match request.arguments {
            WaitArguments::One {
                target, interests, ..
            } if request.control.operation() == WaitOperation::WaitOne
                && request.control.spec_count() == 0 =>
            {
                (target, interests)
            }
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
            || interests != START_PERMIT_READY_MASK
            || raw
                != shared::system_boot::pm_child_start_permit(
                    shared::system_boot::C3_AUDIT_ROOT_INDEX,
                )
                .ok_or(KernelStatus::StalePermit)?
        {
            return Err(KernelStatus::OperationDenied);
        }
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        // The consumed MM observation must already be absent before PM can block on the next root.
        if lifecycle
            .resolve_process_handle_object(
                current.process(),
                shared::system_boot::pm_child_start_permit(shared::system_boot::C3_MM_ROOT_INDEX)
                    .ok_or(KernelStatus::StalePermit)?,
                HandleType::StartPermit,
                Rights::NONE,
            )
            .is_ok()
        {
            return Err(KernelStatus::OperationDenied);
        }
        let permit = lifecycle.resolve_process_handle_object(
            current.process(),
            raw,
            HandleType::StartPermit,
            Rights::NONE,
        )?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let trap = FormalWaitTrapIdentity::capture(lifecycle, ledger, &current)?;
        let audit = ledger.published_root_plan_for_permit(current.process(), permit)?;
        let health = ledger.health().ok_or(KernelStatus::WrongState)?;
        let expected_started = (1u16 << shared::system_boot::C3_PM_ROOT_INDEX)
            | (1u16 << shared::system_boot::C3_MM_ROOT_INDEX);
        let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
        let memory_control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };
        if audit.root_index() != shared::system_boot::C3_AUDIT_ROOT_INDEX
            || health.started_mask != expected_started
            || health.ready_mask != (1u16 << shared::system_boot::C3_PM_ROOT_INDEX)
            || !boot.mm_started()
            || boot.handoff_phase() != BootMemoryHandoffPhase::Armed
            || memory_control.phase() != MemoryControlPhase::Prepared
        {
            return Err(KernelStatus::OperationDenied);
        }
        let wait_source = ledger.resolve_start_permit_wait_source(permit, interests)?;
        let waited_revocation = lifecycle
            .boot_lifecycle_published_permit_current_revocation(current.process(), permit)?;
        let mm_receipt = ledger
            .root_materialization_receipt(shared::system_boot::C3_MM_ROOT_INDEX as usize)
            .map_err(|_| KernelStatus::StalePermit)?;
        let target_start = lifecycle.start_fact(mm_receipt.process())?;
        let (mm_blueprint, checked_receipt) =
            ledger.active_pre_ready_root_runtime_facts(target_start)?;
        if mm_blueprint.root_index != shared::system_boot::C3_MM_ROOT_INDEX
            || checked_receipt != mm_receipt
        {
            return Err(KernelStatus::StalePermit);
        }
        let virtual_hart = lifecycle.current_formal_virtual_hart(&current)?;
        let old_space = ObjectRef::new(
            HandleType::AddressSpace,
            trap.caller_start.address_space.slot,
            trap.caller_start.address_space.generation,
        )
        .ok_or(KernelStatus::StalePermit)?;
        let target_space = ObjectRef::new(
            HandleType::AddressSpace,
            target_start.address_space.slot,
            target_start.address_space.generation,
        )
        .ok_or(KernelStatus::StalePermit)?;
        let address_space = lifecycle.preflight_address_space_switch(
            Some(old_space),
            Some(target_space),
            virtual_hart,
        )?;
        let current_thread = ThreadKey::new(current.thread().slot, current.thread().generation)
            .ok_or(KernelStatus::StalePermit)?;
        let now = unsafe { Self::formal_boot_now(target) }?;
        unsafe {
            output.write(PreparedFormalBootWaitSwitch {
                address_space: Some(address_space),
                current_thread,
                request,
                now,
                target_start: Some(target_start),
                trap,
                waited_handle: raw,
                waited_object: Some(permit),
                wait_source: Some(wait_source),
                waited_revocation: Some(waited_revocation),
            });
        }
        Ok(())
    }

    /// Read-only post-MM admission for a PM-owned ordinary-child StartPermit WaitOne.  The
    /// permit identifies only the waited root; the scheduler target is supplied separately by
    /// publication's current-relative Ready scan.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_active_pm_wait(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: WaitControlRequest,
        scheduler_target: Option<(ObjectRef, ObjectRef, usize)>,
    ) -> Result<PreparedFormalBootWaitSwitch, KernelStatus> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            Self::preflight_formal_active_pm_wait_into(
                target,
                execution,
                request,
                scheduler_target,
                output.as_mut_ptr(),
            )
        }?;
        Ok(unsafe { output.assume_init() })
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn preflight_formal_active_pm_wait_into(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: WaitControlRequest,
        scheduler_target: Option<(ObjectRef, ObjectRef, usize)>,
        output: *mut PreparedFormalBootWaitSwitch,
    ) -> Result<(), KernelStatus> {
        let current = unsafe { Self::validate_formal_current_pm_trap(target) }?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let (raw, interests, _expected) = match request.arguments {
            WaitArguments::One {
                target,
                interests,
                expected,
            } if request.control.operation() == WaitOperation::WaitOne
                && request.control.spec_count() == 0 =>
            {
                (target, interests, expected)
            }
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        if interests != START_PERMIT_READY_MASK {
            return Err(KernelStatus::OperationDenied);
        }
        if !request.deadline.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let now = unsafe { Self::formal_boot_now(target) }?;
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let permit = lifecycle.resolve_process_handle_object(
            current.process(),
            raw,
            HandleType::StartPermit,
            Rights::NONE,
        )?;
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        let trap = FormalWaitTrapIdentity::capture(lifecycle, ledger, &current)?;
        let plan = ledger.published_root_plan_for_permit(current.process(), permit)?;
        if plan.root_index() == shared::system_boot::C3_PM_ROOT_INDEX
            || plan.root_index() == shared::system_boot::C3_MM_ROOT_INDEX
        {
            return Err(KernelStatus::OperationDenied);
        }
        if plan.generation() != trap.generation {
            return Err(KernelStatus::StalePermit);
        }
        let health = ledger.health().ok_or(KernelStatus::WrongState)?;
        let pm_mm = (1u16 << shared::system_boot::C3_PM_ROOT_INDEX)
            | (1u16 << shared::system_boot::C3_MM_ROOT_INDEX);
        let boot = unsafe { &*core::ptr::addr_of!((*target).boot) };
        let memory_control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };
        if health.started_mask & pm_mm != pm_mm
            || health.ready_mask & pm_mm != pm_mm
            || health.unhealthy.is_some()
            || ledger.pending_source_release().is_some()
            || boot.handoff_phase() != crate::boot_memory_handoff::BootMemoryHandoffPhase::Committed
            || memory_control.phase() != crate::memory_control::MemoryControlPhase::Active
        {
            return Err(KernelStatus::WrongState);
        }
        let source = ledger.resolve_start_permit_wait_source(permit, interests)?;
        let waited_revocation =
            lifecycle.boot_root_permit_observation_revocation(current.process(), plan)?;
        let waits = unsafe { &*core::ptr::addr_of!((*target).waits) };
        waits.source_snapshot(source)?;
        let (target_start, address_space) = match scheduler_target {
            Some((target_process, target_thread, target_satp)) => {
                let (start, address_space) = unsafe {
                    Self::preflight_formal_active_wait_target(
                        target,
                        execution,
                        target_process,
                        target_thread,
                        target_satp,
                    )
                }?;
                (Some(start), Some(address_space))
            }
            None => {
                let old_space = ObjectRef::new(
                    HandleType::AddressSpace,
                    trap.caller_start.address_space.slot,
                    trap.caller_start.address_space.generation,
                )
                .ok_or(KernelStatus::StalePermit)?;
                let virtual_hart = lifecycle.current_formal_virtual_hart(&current)?;
                let address_space = lifecycle.preflight_address_space_switch(
                    Some(old_space),
                    None,
                    virtual_hart,
                )?;
                (None, Some(address_space))
            }
        };
        let current_thread = ThreadKey::new(current.thread().slot, current.thread().generation)
            .ok_or(KernelStatus::StalePermit)?;
        unsafe {
            output.write(PreparedFormalBootWaitSwitch {
                address_space,
                current_thread,
                request,
                now,
                target_start,
                trap,
                waited_handle: raw,
                waited_object: Some(permit),
                wait_source: Some(source),
                waited_revocation: Some(waited_revocation),
            });
        }
        Ok(())
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_block_wait(
        target: *mut Self,
        prepared: PreparedFormalBootWaitSwitch,
    ) -> Result<FormalBootWaitCommit, KernelStatus> {
        let mut prepared = MaybeUninit::new(prepared);
        unsafe { Self::commit_formal_block_wait_in_place(target, prepared.as_mut_ptr()) }
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_block_wait_in_place(
        target: *mut Self,
        prepared: *mut PreparedFormalBootWaitSwitch,
    ) -> Result<FormalBootWaitCommit, KernelStatus> {
        let PreparedFormalBootWaitSwitch {
            address_space,
            current_thread,
            request,
            now,
            target_start,
            trap,
            waited_handle,
            waited_object,
            wait_source,
            waited_revocation,
        } = unsafe { core::ptr::read(prepared) };
        let lifecycle = unsafe { &*core::ptr::addr_of!((*target).lifecycle) };
        let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };
        trap.revalidate(lifecycle, ledger)?;
        let owner = trap.current_process;
        let table = lifecycle.process_handle_table(owner)?;
        if table.snapshot_id() != trap.current_table_snapshot {
            return Err(KernelStatus::StalePermit);
        }
        match request.arguments {
            WaitArguments::Many {
                spec_count: 0,
                spec_buffer,
            } if request.control.operation() == WaitOperation::WaitMany
                && request.control.spec_count() == 0
                && spec_buffer == RawHandle::INVALID
                && waited_handle == RawHandle::INVALID
                && waited_object.is_none()
                && wait_source.is_none()
                && waited_revocation.is_none() => {}
            WaitArguments::One {
                target, interests, ..
            } if request.control.operation() == WaitOperation::WaitOne
                && request.control.spec_count() == 0
                && target == waited_handle =>
            {
                let live_object = lifecycle.resolve_process_handle_object(
                    owner,
                    waited_handle,
                    HandleType::StartPermit,
                    Rights::NONE,
                )?;
                if Some(live_object) != waited_object {
                    return Err(KernelStatus::StalePermit);
                }
                let live_source =
                    ledger.resolve_start_permit_wait_source(live_object, interests)?;
                let root = ledger.published_root_plan_for_permit(owner, live_object)?;
                let live_revocation =
                    lifecycle.boot_root_permit_observation_revocation(owner, root)?;
                if Some(live_source) != wait_source || Some(live_revocation) != waited_revocation {
                    return Err(KernelStatus::StalePermit);
                }
            }
            _ => return Err(KernelStatus::StalePermit),
        }
        let adapter = FormalBootPermitWaitObjects {
            lifecycle,
            ledger,
            owner,
        };
        let waits = unsafe { &mut *core::ptr::addr_of_mut!((*target).waits) };
        let start = match prepare_wait_control(table, &adapter, waits, current_thread, request, now)
        {
            Ok(start) => start,
            Err(_) => production_boot_fatal(),
        };
        let wait = match start {
            WaitStart::Immediate(result) => {
                return Ok(FormalBootWaitCommit::Immediate(formal_wait_result(result)));
            }
            WaitStart::Prepared(wait) => match waits.commit_wait(wait, now) {
                Ok(WaitCommit::Immediate(result)) => {
                    let terminal = waits
                        .take_result(wait)
                        .unwrap_or_else(|_| production_boot_fatal());
                    if terminal != result {
                        production_boot_fatal();
                    }
                    return Ok(FormalBootWaitCommit::Immediate(formal_wait_result(
                        terminal,
                    )));
                }
                Ok(WaitCommit::Waiting) => wait,
                Err(_) => production_boot_fatal(),
            },
        };
        Ok(FormalBootWaitCommit::Waiting {
            wait,
            address_space,
            target_start,
        })
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_address_space_switch(
        target: *mut Self,
        prepared: PreparedAddressSpaceSwitch,
        switch_hardware: impl FnOnce(Option<usize>),
    ) {
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        lifecycle.commit_address_space_switch(prepared, switch_hardware);
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_address_space_switch_in_place(
        target: *mut Self,
        prepared: &mut PreparedAddressSpaceSwitch,
        switch_hardware: impl FnOnce(Option<usize>),
    ) {
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        lifecycle.commit_address_space_switch_in_place(prepared, switch_hardware);
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn commit_formal_active_yield_address_space(
        target: *mut Self,
        prepared: PreparedFormalActiveYield,
        switch_hardware: impl FnOnce(Option<usize>),
    ) {
        let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };
        lifecycle.commit_address_space_switch(prepared.address_space, switch_hardware);
    }
}

#[cfg(any(test, target_arch = "riscv64"))]
fn formal_wait_result(result: crate::wait::WaitResult) -> TrapResultWords {
    TrapResultWords {
        words: [
            result.status as u64,
            result.user_key,
            result.readiness_sequence,
            pack_wait_observation(result.spec_index, result.readiness),
        ],
    }
}

#[cfg(any(test, target_arch = "riscv64"))]
pub(crate) fn formal_mm_start_failure_status(
    termination: TerminationFact,
) -> Result<KernelStatus, KernelStatus> {
    match KernelStatus::from_raw(termination.status) {
        Some(KernelStatus::Success) | None => Err(KernelStatus::StalePermit),
        Some(status) => Ok(status),
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn production_boot_fatal() -> ! {
    loop {
        core::hint::spin_loop();
    }
}

fn classify_start_provenance(
    generation: Option<BootGenerationId>,
    ledger_member: bool,
    start: StartFact,
) -> Result<bool, KernelStatus> {
    match (start.context.subject, start.issuer) {
        (ExecutionSubject::System { .. }, PermitIssuer::Assembler { .. }) => {
            if !start
                .context
                .subject
                .matches_issuer(start.issuer, start.context.package_instance)
            {
                return Err(KernelStatus::OperationDenied);
            }
            if ledger_member {
                return Err(KernelStatus::StalePermit);
            }
            Ok(false)
        }
        (ExecutionSubject::System { .. }, PermitIssuer::BootServiceSet { .. }) => {
            Err(KernelStatus::OperationDenied)
        }
        (ExecutionSubject::User(_), PermitIssuer::Assembler { .. }) if !ledger_member => Ok(false),
        (ExecutionSubject::User(_), PermitIssuer::Assembler { .. }) => {
            Err(KernelStatus::StalePermit)
        }
        (ExecutionSubject::User(_), PermitIssuer::BootServiceSet { .. })
        | (ExecutionSubject::BootRoot { .. }, PermitIssuer::Assembler { .. }) => {
            Err(KernelStatus::OperationDenied)
        }
        (
            ExecutionSubject::BootRoot {
                generation: subject_generation,
                ..
            },
            PermitIssuer::BootServiceSet {
                generation: issuer_generation,
            },
        ) => {
            if Some(subject_generation) != generation || Some(issuer_generation) != generation {
                return Err(KernelStatus::StalePermit);
            }
            Ok(true)
        }
    }
}

fn map_boot_root_exit_error(error: BootRootExitError) -> KernelStatus {
    match error {
        BootRootExitError::AuthorityRejected(status) => status,
        BootRootExitError::LedgerRejected(error) => match error {
            BootGenerationLedgerError::WrongPhase => KernelStatus::WrongState,
            BootGenerationLedgerError::UnknownRootProcess
            | BootGenerationLedgerError::WrongGeneration
            | BootGenerationLedgerError::InvalidFailureFact
            | BootGenerationLedgerError::InvalidRootReceipt => KernelStatus::StalePermit,
            _ => KernelStatus::OperationDenied,
        },
    }
}

fn map_boot_root_start_error(error: BootRootStartError) -> KernelStatus {
    match error {
        BootRootStartError::AuthorityRejected(status) => status,
        BootRootStartError::DeviceReconciliationRequired => KernelStatus::ProviderDead,
        BootRootStartError::LedgerRejected(error) => match error {
            BootGenerationLedgerError::Busy | BootGenerationLedgerError::RootAlreadyStarted => {
                KernelStatus::AlreadyCompleted
            }
            BootGenerationLedgerError::WrongPhase => KernelStatus::WrongState,
            BootGenerationLedgerError::WrongGeneration
            | BootGenerationLedgerError::InvalidRootReceipt
            | BootGenerationLedgerError::UnknownRootProcess => KernelStatus::StalePermit,
            _ => KernelStatus::OperationDenied,
        },
    }
}

fn map_boot_pm_exit_error(error: BootPmTerminationError) -> KernelStatus {
    match error {
        BootPmTerminationError::AuthorityRejected(status) => status,
        BootPmTerminationError::LedgerRejected(error) => match error {
            BootGenerationLedgerError::WrongPhase => KernelStatus::WrongState,
            BootGenerationLedgerError::UnknownRootProcess
            | BootGenerationLedgerError::WrongGeneration
            | BootGenerationLedgerError::InvalidFailureFact
            | BootGenerationLedgerError::InvalidRootReceipt => KernelStatus::StalePermit,
            _ => KernelStatus::OperationDenied,
        },
    }
}

fn published_root_closure_status(error: BootGenerationLedgerError) -> KernelStatus {
    match error {
        BootGenerationLedgerError::WrongPhase => KernelStatus::WrongState,
        BootGenerationLedgerError::InvalidFailureFact
        | BootGenerationLedgerError::InvalidRootReceipt
        | BootGenerationLedgerError::WrongGeneration
        | BootGenerationLedgerError::UnknownRootProcess => KernelStatus::StalePermit,
        BootGenerationLedgerError::WaitAuthorityRejected(status) => status,
        _ => KernelStatus::OperationDenied,
    }
}

pub(crate) fn replay_published_d90_completion(
    ledger: &mut BootGenerationLedger,
    process: crate::capability::ObjectRef,
    exit: ExitOperationId,
    completion: CompletionRecord,
) -> Result<Option<CompletionRecord>, KernelStatus> {
    if completion.exit != exit
        || completion.address_space_closure.kind() != AddressSpaceClosureKind::PublishedD90
        || completion.process != process
        || completion.termination.process != process
        || completion.termination.exit != exit
        || completion.address_space_closure.process() != process
        || completion.address_space_closure.exit() != exit
    {
        return Err(KernelStatus::AlreadyCompleted);
    }
    ledger
        .ensure_published_root_completion(completion)
        .map_err(published_root_closure_status)?;
    Ok(Some(completion))
}

#[cfg(test)]
mod tests {
    extern crate std;

    #[test]
    fn formal_mm_operation_policy_preserves_the_current_closed_root_contract() {
        #[cfg(not(feature = "c4-memory-import"))]
        let expected = [0u32, 0, 0, 0b1010, 0b1010, 0b10000, 0b10000, 0];
        #[cfg(feature = "c4-memory-import")]
        let expected = [
            0u32,
            0,
            0,
            0b1010,
            0b1010,
            0b10000,
            0b10000,
            0b1_1111_0000,
            0b10000,
            0b10000,
            0b1_1111_0000,
        ];
        for (root, mask) in expected.into_iter().enumerate() {
            for operation in 0..=9 {
                assert_eq!(
                    super::formal_ordinary_root_allows_memory_operation(
                        &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                        root as u32,
                        shared::kernel_abi::OperationId(operation),
                    ),
                    mask & (1 << operation) != 0,
                );
            }
        }
        assert!(!super::formal_ordinary_root_allows_memory_operation(
            &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
            u32::MAX,
            shared::kernel_abi::OperationId(4),
        ));
    }

    #[test]
    fn formal_mm_dispatch_keeps_caller_owned_commit_slot() {
        let source = include_str!("production_runtime.rs");
        let start = source
            .find("pub(crate) unsafe fn dispatch_formal_mm_boot_root_ready(")
            .expect("formal MM dispatch must remain source-visible");
        let end = source[start..]
            .find("    pub(crate) unsafe fn observe_formal_committed_mm_boot_root_ready(")
            .expect("formal MM dispatch must have a bounded body");
        let body = &source[start..start + end];
        assert!(!body.contains("let mut output = MaybeUninit::uninit()"));
        assert!(body.contains("            output,\n"));

        let materializer = include_str!("boot_materializer.rs");
        let leaf_start = materializer
            .find("fn commit_mm_ready_tail<")
            .expect("MM Ready final leaf must remain source-visible");
        let leaf_end = materializer[leaf_start..]
            .find("\n    fn preflight_mm_transfer(")
            .map(|offset| leaf_start + offset)
            .expect("MM Ready final leaf must have a bounded body");
        let leaf = &materializer[leaf_start..leaf_end];
        assert!(!leaf.contains("Result<"));
        assert!(!leaf.contains("?"));
        assert!(!leaf.contains("health()"));
        assert!(!leaf.contains("lookup"));

        let ledger = include_str!("boot_generation_ledger.rs");
        let ledger_start = ledger
            .find("pub(crate) fn commit_mm_handoff_ready_into<")
            .expect("MM Ready ledger commit must remain source-visible");
        let ledger_end = ledger[ledger_start..]
            .find("\n    /// Lost-result recovery")
            .map(|offset| ledger_start + offset)
            .expect("MM Ready ledger commit must have a bounded body");
        let ledger_commit = &ledger[ledger_start..ledger_end];
        assert!(ledger_commit.contains("commit_publish_readiness_batch_in_place"));
        assert!(!ledger_commit.contains("publish_readiness("));
        assert!(!ledger_commit.contains("publish_terminal_readiness("));
        assert!(!leaf.contains("publish_readiness("));
        assert!(!leaf.contains("publish_terminal_readiness("));
    }

    use std::boxed::Box;

    use crate::{
        boot_generation_ledger::{BootGenerationHealth, BootGenerationUnhealthyReason},
        boot_memory_handoff::BootMemoryHandoffPhase,
        capability::{
            HandleTable, ObjectAccess, ObjectRef, TransferRequest, BUFFER_READ, BUFFER_READ_WRITE,
            MAX_HANDLES_PER_PROCESS,
        },
        device::{
            DeviceLeaseReceipt, DmaIsolation, PhysicalDeviceId, PhysicalDeviceLeaseGrant,
            DEVICE_CONTROL,
        },
        endpoint::{
            EndpointAuthority, EndpointPublication, ENDPOINT_INVOKE, ENDPOINT_RECEIVE,
            ENDPOINT_WAIT_RECEIVE,
        },
        invocation::{
            BulkTerminalDisposition, InvocationAuthority, InvocationPolicyAuthorization,
            InvocationPolicyDecision, InvocationRequest, PolicySetDigest, INVOCATION_TERMINAL,
            INVOCATION_WAIT,
        },
        ipc_core::{InterfacePolicyAccess, InvocationCallKind, InvokeStartRequest, IpcAuthority},
        lifecycle::{
            testutil, AddressSpaceId, AssemblyRevision, BoundExecutionContext, InitialGrantDigest,
            LaunchOperationId, LifecycleEpoch, MappingId, MappingObjectKind, MappingPopulation,
            NoopPublication, PackageInstanceId, PageShareMode, RootRoleId, UserId,
            WorkspaceGeneration, WorkspaceId,
        },
        memory_control::MemoryControlPhase,
        objects::ObjectAuthority,
        reply::ReplyArena,
        wait::{CancelCause, ThreadKey, WaitCore},
    };
    use security::{Deadline, GrantBounds, GrantCeiling, RevocationStamp, Rights};
    use shared::device_gateway::{
        DeviceClass, DeviceLeaseId, DeviceWindowGrant, WorkspaceResourceIdentity,
    };
    use shared::kernel_abi::{
        AbsoluteDeadline, HandleAttachment, HandleType, InvocationDescriptorHeader, KernelStatus,
        TransferMode, WaitArguments, WaitControlRequest, WaitControlWord, WaitOperation,
        DEVICE_READY_INTERRUPT_PENDING, DEVICE_READY_TERMINAL, MAX_INVOCATION_DESCRIPTOR_BYTES,
    };

    use super::*;

    type TestPublication = NoopPublication<PRODUCTION_PROCESS_SLOTS, MAX_HANDLES_PER_PROCESS>;
    type SmallEndpoints = crate::endpoint::EndpointArena<2, 2>;
    type SmallInvocations = crate::invocation::InvocationArena<6>;
    type SmallReplies = ReplyArena<4>;
    type SmallWaits = WaitCore<2, 10, 8>;
    type SmallTable = HandleTable<12>;
    type SmallLife = crate::lifecycle::StartCommitAuthority<
        2,
        2,
        2,
        4,
        2,
        2,
        crate::lifecycle::NoopPublication,
        34,
    >;

    #[test]
    fn production_launch_authority_capacity_matches_native_root_roster() {
        struct NoopResidentPageLifecycle;

        impl crate::lifecycle::ResidentPageLifecycle for NoopResidentPageLifecycle {
            fn preflight_release(
                &self,
                _site: crate::lifecycle::ResidentReleaseSite,
            ) -> Result<(), KernelStatus> {
                Ok(())
            }

            fn commit_release(&mut self, _site: crate::lifecycle::ResidentReleaseSite) {}
        }

        #[cfg(not(feature = "c4-memory-import"))]
        let initial_handles = [8, 5, 3, 5, 5, 5, 5];
        #[cfg(feature = "c4-memory-import")]
        let initial_handles = [12, 5, 3, 5, 5, 5, 5, 5, 5, 5, 6];
        assert_eq!(PRODUCTION_LAUNCH_AUTHORITIES, initial_handles.len());
        let mut authority: ProductionLifeAuthority<TestPublication> =
            ProductionLifeAuthority::new(TestPublication::new());
        let generation = BootGenerationId::new(1).unwrap();
        let mut spaces = [None; PRODUCTION_LAUNCH_AUTHORITIES];
        let mut prepared: [Option<crate::lifecycle::PreparedBootLaunchCapacity>;
            PRODUCTION_LAUNCH_AUTHORITIES] = core::array::from_fn(|_| None);

        for root_index in 0..PRODUCTION_LAUNCH_AUTHORITIES {
            let space = authority.address_space_begin().unwrap();
            let capacity = authority
                .reserve_boot_root_launch_capacity(
                    space,
                    generation,
                    RootRoleId::new((root_index + 1) as u64).unwrap(),
                    initial_handles[root_index],
                )
                .unwrap();
            spaces[root_index] = Some(space);
            prepared[root_index] = Some(capacity);
        }

        // An extra root must fail at the authority boundary while its Building AddressSpace
        // remains independently reclaimable.
        let extra_space = authority.address_space_begin().unwrap();
        assert!(matches!(
            authority.reserve_boot_root_launch_capacity(
                extra_space,
                generation,
                RootRoleId::new(PRODUCTION_LAUNCH_AUTHORITIES as u64 + 1).unwrap(),
                5,
            ),
            Err(KernelStatus::ResourceExhausted)
        ));
        authority
            .abort_building_address_space(extra_space, &mut NoopResidentPageLifecycle)
            .unwrap();

        // Aborting one exact capacity returns its authority slot and AddressSpace backing for
        // reuse, including the generation advancement on both resources.
        let first_capacity = prepared[0].take().unwrap();
        let first_launch_authority = first_capacity.authority();
        authority
            .abort_boot_root_launch_capacity(first_capacity)
            .map_err(|(status, _)| status)
            .unwrap();
        let first_space = spaces[0].take().unwrap();
        authority
            .abort_building_address_space(first_space, &mut NoopResidentPageLifecycle)
            .unwrap();
        let recycled_space = authority.address_space_begin().unwrap();
        let recycled = authority
            .reserve_boot_root_launch_capacity(
                recycled_space,
                generation,
                RootRoleId::new(1).unwrap(),
                initial_handles[0],
            )
            .unwrap();
        assert_eq!(recycled_space.slot, first_space.slot);
        assert_eq!(recycled_space.generation, first_space.generation + 1);
        assert_eq!(recycled.authority().slot, first_launch_authority.slot);
        assert_eq!(
            recycled.authority().generation,
            first_launch_authority.generation + 1
        );
        authority
            .abort_boot_root_launch_capacity(recycled)
            .map_err(|(status, _)| status)
            .unwrap();
        authority
            .abort_building_address_space(recycled_space, &mut NoopResidentPageLifecycle)
            .unwrap();

        for root_index in 1..PRODUCTION_LAUNCH_AUTHORITIES {
            authority
                .abort_boot_root_launch_capacity(prepared[root_index].take().unwrap())
                .map_err(|(status, _)| status)
                .unwrap();
            authority
                .abort_building_address_space(
                    spaces[root_index].take().unwrap(),
                    &mut NoopResidentPageLifecycle,
                )
                .unwrap();
        }
    }

    fn ordinary_mm_start_request(
        target: RawHandle,
        operation: shared::kernel_abi::OperationId,
        mode: InvokeMode,
        attachment_count: u8,
        descriptor: RawHandle,
        request_id: u64,
        spec: u64,
    ) -> CapInvokeRequest {
        CapInvokeRequest {
            target,
            control: shared::kernel_abi::CapInvokeControl::new(
                operation,
                mode,
                2,
                attachment_count,
            )
            .unwrap(),
            deadline: shared::kernel_abi::AbsoluteDeadline::new(500, 7),
            inline_words: [request_id, spec],
            descriptor,
        }
    }

    #[test]
    fn formal_ordinary_mm_start_admission_matches_exact_root_contract() {
        let reserve_spec = MmDeviceLayoutSpec::new(2, 12, true).unwrap().to_word();
        let bulk_profile = shared::kernel_abi::BulkBufferProfileKey::new(1)
            .unwrap()
            .raw();
        for (root, target, operation, word1) in [
            (
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                shared::system_boot::block_driver_memory_endpoint_handle(),
                MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
                reserve_spec,
            ),
            (
                shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
                shared::system_boot::rng_driver_memory_endpoint_handle(),
                MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
                reserve_spec,
            ),
            (
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                shared::system_boot::block_driver_memory_endpoint_handle(),
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
                shared::system_boot::BLOCK_DRIVER_DMA_PROFILE_KEY.raw(),
            ),
            (
                shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
                shared::system_boot::rng_driver_memory_endpoint_handle(),
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
                shared::system_boot::RNG_DRIVER_DMA_PROFILE_KEY.raw(),
            ),
            (
                shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
                shared::system_boot::raw_store_memory_endpoint_handle(),
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                bulk_profile,
            ),
            (
                shared::system_boot::C3_ENTROPY_ROOT_INDEX,
                shared::system_boot::entropy_memory_client_handle(),
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                bulk_profile,
            ),
        ] {
            let request = ordinary_mm_start_request(
                target,
                operation,
                InvokeMode::Start,
                0,
                RawHandle::INVALID,
                1,
                word1,
            );
            assert_eq!(
                validate_formal_ordinary_invoke_start_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    root,
                    request
                ),
                Ok((target, shared::system_boot::C3_MM_ROOT_INDEX))
            );
        }
    }

    #[test]
    fn formal_ordinary_mm_start_rejects_cross_root_operations_and_bad_shapes() {
        let reserve_spec = MmDeviceLayoutSpec::new(1, 12, false).unwrap().to_word();
        let bulk_profile = shared::kernel_abi::BulkBufferProfileKey::new(2)
            .unwrap()
            .raw();
        let block_target = shared::system_boot::block_driver_memory_endpoint_handle();
        let raw_target = shared::system_boot::raw_store_memory_endpoint_handle();

        assert_eq!(
            validate_formal_ordinary_invoke_start_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
                ordinary_mm_start_request(
                    block_target,
                    MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
                    InvokeMode::Start,
                    0,
                    RawHandle::INVALID,
                    1,
                    reserve_spec,
                )
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(
            validate_formal_ordinary_invoke_start_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_ENTROPY_ROOT_INDEX,
                ordinary_mm_start_request(
                    shared::system_boot::entropy_memory_client_handle(),
                    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
                    InvokeMode::Start,
                    0,
                    RawHandle::INVALID,
                    1,
                    shared::system_boot::BLOCK_DRIVER_DMA_PROFILE_KEY.raw(),
                ),
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        for root in [
            shared::system_boot::C3_PM_ROOT_INDEX,
            shared::system_boot::C3_MM_ROOT_INDEX,
        ] {
            assert_eq!(
                validate_formal_ordinary_invoke_start_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    root,
                    ordinary_mm_start_request(
                        block_target,
                        MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
                        InvokeMode::Start,
                        0,
                        RawHandle::INVALID,
                        1,
                        shared::system_boot::BLOCK_DRIVER_DMA_PROFILE_KEY.raw(),
                    ),
                ),
                Err(KernelStatus::OperationDenied)
            );
        }
        assert_eq!(
            validate_formal_ordinary_invoke_start_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                ordinary_mm_start_request(
                    raw_target,
                    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                    InvokeMode::Start,
                    0,
                    RawHandle::INVALID,
                    1,
                    bulk_profile,
                )
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(
            validate_formal_ordinary_invoke_start_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                ordinary_mm_start_request(
                    block_target,
                    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                    InvokeMode::Start,
                    0,
                    RawHandle::INVALID,
                    1,
                    bulk_profile,
                )
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(
            validate_formal_ordinary_invoke_start_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
                ordinary_mm_start_request(
                    raw_target,
                    MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
                    InvokeMode::Start,
                    0,
                    RawHandle::INVALID,
                    1,
                    reserve_spec,
                )
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(
            validate_formal_ordinary_invoke_start_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                ordinary_mm_start_request(
                    shared::system_boot::block_driver_service_endpoint_handle(),
                    MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
                    InvokeMode::Start,
                    0,
                    RawHandle::INVALID,
                    1,
                    reserve_spec,
                )
            ),
            Err(KernelStatus::OperationDenied)
        );

        assert_eq!(
            validate_formal_ordinary_invoke_start_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                ordinary_mm_start_request(
                    block_target,
                    shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT,
                    InvokeMode::Start,
                    0,
                    RawHandle::INVALID,
                    1,
                    reserve_spec,
                )
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(
            validate_formal_ordinary_invoke_start_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
                ordinary_mm_start_request(
                    raw_target,
                    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
                    InvokeMode::Start,
                    0,
                    RawHandle::INVALID,
                    1,
                    shared::system_boot::BLOCK_DRIVER_DMA_PROFILE_KEY.raw(),
                )
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(
            validate_formal_ordinary_invoke_start_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                ordinary_mm_start_request(
                    block_target,
                    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
                    InvokeMode::Start,
                    0,
                    RawHandle::INVALID,
                    1,
                    2,
                )
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        for mode in [InvokeMode::Blocking, InvokeMode::Send] {
            assert_eq!(
                validate_formal_ordinary_invoke_start_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
                    ordinary_mm_start_request(
                        raw_target,
                        MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                        mode,
                        0,
                        RawHandle::INVALID,
                        1,
                        bulk_profile,
                    )
                ),
                Err(KernelStatus::UnsupportedOperation)
            );
        }

        let descriptor = RawHandle::new(9, 1, HandleType::Buffer).unwrap();
        for request in [
            ordinary_mm_start_request(
                raw_target,
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                InvokeMode::Start,
                0,
                descriptor,
                1,
                bulk_profile,
            ),
            ordinary_mm_start_request(
                raw_target,
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                InvokeMode::Start,
                1,
                descriptor,
                1,
                bulk_profile,
            ),
            ordinary_mm_start_request(
                raw_target,
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                InvokeMode::Start,
                0,
                RawHandle::INVALID,
                0,
                bulk_profile,
            ),
            ordinary_mm_start_request(
                raw_target,
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                InvokeMode::Start,
                0,
                RawHandle::INVALID,
                1,
                0,
            ),
        ] {
            assert_eq!(
                validate_formal_ordinary_invoke_start_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
                    request,
                ),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        let mut wrong_inline = ordinary_mm_start_request(
            block_target,
            MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
            InvokeMode::Start,
            0,
            RawHandle::INVALID,
            1,
            reserve_spec,
        );
        wrong_inline.control = shared::kernel_abi::CapInvokeControl::new(
            MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
            InvokeMode::Start,
            1,
            0,
        )
        .unwrap();
        assert_eq!(
            validate_formal_ordinary_invoke_start_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                wrong_inline,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut no_deadline = ordinary_mm_start_request(
            raw_target,
            MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
            InvokeMode::Start,
            0,
            RawHandle::INVALID,
            1,
            bulk_profile,
        );
        no_deadline.deadline = AbsoluteDeadline::new(0, 0);
        assert_eq!(
            validate_formal_ordinary_invoke_start_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
                no_deadline,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn formal_raw_store_block_start_selects_by_handle_before_opcode_and_shape() {
        let target = shared::system_boot::raw_store_block_endpoint_handle();
        let request = |target, operation, inline_count, attachment_count| CapInvokeRequest {
            target,
            control: shared::kernel_abi::CapInvokeControl::new(
                operation,
                InvokeMode::Start,
                inline_count,
                attachment_count,
            )
            .unwrap(),
            deadline: AbsoluteDeadline::new(500, 7),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        };
        let describe = request(
            target,
            shared::block_service::BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE,
            0,
            0,
        );
        assert_eq!(
            validate_formal_ordinary_invoke_start_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
                describe,
            ),
            Ok((target, shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX))
        );
        assert_eq!(
            validate_formal_ordinary_invoke_start_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
                CapInvokeRequest {
                    target: shared::system_boot::raw_store_memory_endpoint_handle(),
                    ..describe
                },
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            validate_formal_ordinary_invoke_start_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_ENTROPY_ROOT_INDEX,
                describe,
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            validate_formal_ordinary_invoke_start_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
                request(
                    target,
                    shared::block_service::BLOCK_SERVICE_OPERATION_FLUSH,
                    0,
                    0,
                ),
            ),
            Ok((target, shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX))
        );
        for malformed in [
            request(
                target,
                shared::block_service::BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE,
                1,
                0,
            ),
            request(
                target,
                shared::block_service::BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE,
                0,
                1,
            ),
        ] {
            assert_eq!(
                validate_formal_ordinary_invoke_start_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
                    malformed,
                ),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }

    #[test]
    fn formal_entropy_fill_batch_start_is_bound_to_rng_and_exact_bulk_shape() {
        let target = shared::system_boot::entropy_source_client_handle();
        let descriptor = RawHandle::new(9, 1, HandleType::Buffer).unwrap();
        let source_buffer = RawHandle::new(10, 1, HandleType::Buffer).unwrap();
        let wire =
            shared::entropy_source::EntropySourceRequest::fill_batch(0, source_buffer).unwrap();
        let encoded = wire
            .encode_buffer_descriptor(AbsoluteDeadline::new(500, 7))
            .unwrap();
        assert_eq!(
            encoded.len(),
            shared::entropy_source::ENTROPY_SOURCE_BUFFER_DESCRIPTOR_BYTES
        );
        let request = CapInvokeRequest {
            target,
            control: shared::kernel_abi::CapInvokeControl::new(
                wire.operation(),
                InvokeMode::Start,
                0,
                1,
            )
            .unwrap(),
            deadline: AbsoluteDeadline::new(500, 7),
            inline_words: [0, 0],
            descriptor,
        };
        assert_eq!(
            validate_formal_ordinary_invoke_start_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_ENTROPY_ROOT_INDEX,
                request,
            ),
            Ok((target, shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX))
        );
        for invalid in [
            CapInvokeRequest {
                inline_words: [1, 0],
                ..request
            },
            CapInvokeRequest {
                control: shared::kernel_abi::CapInvokeControl::new(
                    shared::entropy_source::ENTROPY_SOURCE_OPERATION_FILL_BATCH,
                    InvokeMode::Start,
                    0,
                    0,
                )
                .unwrap(),
                descriptor: RawHandle::INVALID,
                ..request
            },
            CapInvokeRequest {
                target: shared::system_boot::raw_store_block_endpoint_handle(),
                ..request
            },
        ] {
            assert!(validate_formal_ordinary_invoke_start_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_ENTROPY_ROOT_INDEX,
                invalid,
            )
            .is_err());
        }
        assert_eq!(
            validate_formal_ordinary_invoke_start_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
                request,
            ),
            Err(KernelStatus::OperationDenied)
        );

        let mut descriptor_words = [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize];
        descriptor_words[0] = 0;
        let live = InvocationRequest {
            expected_interface_revision: shared::entropy_source::ENTROPY_SOURCE_INTERFACE_REVISION,
            operation: shared::entropy_source::ENTROPY_SOURCE_OPERATION_FILL_BATCH,
            inline_count: 0,
            inline: [0, 0],
            descriptor_word_count: 1,
            descriptor_words,
            attachment_count: 1,
        };
        assert_eq!(
            validate_formal_ordinary_invocation_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_ENTROPY_ROOT_INDEX,
                shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
                live,
                true,
                BulkTerminalDisposition::ReturnOnAnyTerminal,
            ),
            Ok(())
        );
        assert!(validate_formal_ordinary_invocation_request(
            &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
            shared::system_boot::C3_ENTROPY_ROOT_INDEX,
            shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
            live,
            true,
            BulkTerminalDisposition::NoBulk,
        )
        .is_err());
        let mut overflow = live;
        overflow.descriptor_words[0] = u64::MAX;
        assert_eq!(
            validate_formal_ordinary_invocation_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_ENTROPY_ROOT_INDEX,
                shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
                overflow,
                true,
                BulkTerminalDisposition::ReturnOnAnyTerminal,
            ),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn formal_block_bulk_start_and_observation_require_the_same_wire_shape() {
        let caller = shared::system_boot::C3_RAW_STORE_ROOT_INDEX;
        let provider = shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX;
        let target = shared::system_boot::raw_store_block_endpoint_handle();
        let (_, _, revision, _) = formal_provider_endpoint_contract(
            &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
            provider,
        )
        .unwrap();
        for operation in [
            shared::block_service::BLOCK_SERVICE_OPERATION_READ,
            shared::block_service::BLOCK_SERVICE_OPERATION_WRITE,
        ] {
            let request = CapInvokeRequest {
                target,
                control: shared::kernel_abi::CapInvokeControl::new(
                    operation,
                    InvokeMode::Start,
                    2,
                    1,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(500, 7),
                inline_words: [123, 1],
                descriptor: RawHandle::new(9, 1, HandleType::Buffer).unwrap(),
            };
            assert_eq!(
                validate_formal_ordinary_invoke_start_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    caller,
                    request
                ),
                Ok((target, provider))
            );
            let mut recorded = crate::ipc_core::invocation_request_from_cap(request, revision);
            // The descriptor parser, not the trap inline envelope, produces this count.
            recorded.descriptor_word_count = 1;
            assert_eq!(
                validate_formal_ordinary_invocation_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    caller,
                    provider,
                    recorded,
                    true,
                    BulkTerminalDisposition::ReturnOnAnyTerminal
                ),
                Ok(())
            );
            assert_eq!(
                validate_formal_ordinary_invocation_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    caller,
                    provider,
                    recorded,
                    true,
                    BulkTerminalDisposition::NoBulk
                ),
                Err(KernelStatus::StalePermit)
            );
            for (count, descriptor) in [
                (0, request.descriptor),
                (u64::from(u32::MAX) + 1, request.descriptor),
                (1, RawHandle::INVALID),
                (1, RawHandle::new(9, 1, HandleType::File).unwrap()),
            ] {
                assert_eq!(
                    validate_formal_ordinary_invoke_start_request(
                        &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                        caller,
                        CapInvokeRequest {
                            inline_words: [123, count],
                            descriptor,
                            ..request
                        }
                    ),
                    Err(KernelStatus::InvalidDescriptor)
                );
            }
            for words in [0, 2] {
                assert_eq!(
                    validate_formal_ordinary_invocation_request(
                        &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                        caller,
                        provider,
                        InvocationRequest {
                            descriptor_word_count: words,
                            ..recorded
                        },
                        true,
                        BulkTerminalDisposition::ReturnOnAnyTerminal
                    ),
                    Err(KernelStatus::StalePermit)
                );
            }
            assert_eq!(
                validate_formal_ordinary_invocation_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    shared::system_boot::C3_ENTROPY_ROOT_INDEX,
                    provider,
                    recorded,
                    true,
                    BulkTerminalDisposition::ReturnOnAnyTerminal
                ),
                Err(KernelStatus::OperationDenied)
            );
        }
    }

    #[test]
    fn formal_active_driver_root_handles_only_block_and_rng() {
        assert_eq!(
            formal_active_driver_root_handles(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX
            ),
            Some((
                shared::system_boot::block_driver_process_self_handle(),
                shared::system_boot::block_driver_device_handle(),
            ))
        );
        assert_eq!(
            formal_active_driver_root_handles(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX
            ),
            Some((
                shared::system_boot::rng_driver_process_self_handle(),
                shared::system_boot::rng_driver_device_handle(),
            ))
        );
        for root in [
            shared::system_boot::C3_PM_ROOT_INDEX,
            shared::system_boot::C3_MM_ROOT_INDEX,
            shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
            shared::system_boot::C3_ENTROPY_ROOT_INDEX,
        ] {
            assert_eq!(
                formal_active_driver_root_handles(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    root
                ),
                None
            );
        }
    }

    #[cfg(feature = "c4-memory-import")]
    fn check_m1_assembler_control_selectors(system: bool) {
        use shared::system_boot::*;
        let expected = Some((
            assembler_initial_handles()[ASSEMBLER_PROCESS_SELF_SLOT as usize],
            assembler_initial_handles()[ASSEMBLER_CLOCK_SLOT as usize],
        ));
        {
            let ledger = crate::boot_generation_ledger::runtime_role_fixture_for_test(Some(system));
            let index = if system { 8 } else { 3 };
            assert_eq!(ledger.runtime_root_role(index).unwrap().raw(), 11);
            assert_eq!(
                ProductionRuntimeAuthority::<TestPublication>::formal_ordinary_root_handles(
                    &ledger, index
                ),
                expected
            );
            assert_eq!(expected.unwrap().0.decode().unwrap().slot, 0);
            assert_eq!(expected.unwrap().1.decode().unwrap().slot, 1);
            assert_ne!(
                expected.unwrap().1,
                identity_initial_handles()[IDENTITY_CLOCK_SLOT as usize]
            );
            assert_ne!(expected.unwrap().1, block_driver_boot_clock_handle());
            assert_eq!(
                ProductionRuntimeAuthority::<TestPublication>::formal_ordinary_root_handles(
                    &ledger,
                    u32::MAX
                ),
                None
            );
        }
        let empty = BootGenerationLedger::new();
        assert_eq!(
            ProductionRuntimeAuthority::<TestPublication>::formal_ordinary_root_handles(&empty, 3),
            None
        );
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn m1_assembler_system_control_selectors_follow_retained_local_role() {
        check_m1_assembler_control_selectors(true);
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn m1_assembler_normal_control_selectors_follow_retained_local_role() {
        check_m1_assembler_control_selectors(false);
    }

    #[test]
    fn formal_ordinary_root_handles_cover_control_snapshot_roots() {
        for (root_index, expected_process, expected_clock) in [
            (
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                shared::system_boot::block_driver_process_self_handle(),
                shared::system_boot::block_driver_boot_clock_handle(),
            ),
            (
                shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
                shared::system_boot::rng_driver_process_self_handle(),
                shared::system_boot::rng_driver_boot_clock_handle(),
            ),
            (
                shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
                shared::system_boot::raw_store_process_self_handle(),
                shared::system_boot::raw_store_boot_clock_handle(),
            ),
            (
                shared::system_boot::C3_ENTROPY_ROOT_INDEX,
                shared::system_boot::entropy_process_self_handle(),
                shared::system_boot::entropy_boot_clock_handle(),
            ),
        ] {
            assert_eq!(
                ProductionRuntimeAuthority::<TestPublication>::formal_ordinary_root_handles(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    root_index,
                ),
                Some((expected_process, expected_clock))
            );
        }
        for root_index in [
            shared::system_boot::C3_PM_ROOT_INDEX,
            shared::system_boot::C3_MM_ROOT_INDEX,
        ] {
            assert_eq!(
                ProductionRuntimeAuthority::<TestPublication>::formal_ordinary_root_handles(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    root_index,
                ),
                None
            );
        }
    }

    #[test]
    fn formal_driver_device_request_validator_matrix() {
        let block_describe = CapInvokeRequest {
            target: shared::system_boot::block_driver_device_handle(),
            control: shared::kernel_abi::CapInvokeControl::new(
                DEVICE_OPERATION_DESCRIBE_BLOCK_NAMESPACE,
                InvokeMode::Blocking,
                0,
                0,
            )
            .unwrap(),
            deadline: AbsoluteDeadline::new(100, 3),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        };
        assert_eq!(
            validate_formal_driver_device_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                block_describe,
            ),
            Ok(shared::system_boot::block_driver_device_handle())
        );
        assert_eq!(
            validate_formal_driver_device_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
                CapInvokeRequest {
                    target: shared::system_boot::rng_driver_device_handle(),
                    ..block_describe
                },
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            validate_formal_driver_device_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                CapInvokeRequest {
                    control: shared::kernel_abi::CapInvokeControl::new(
                        DEVICE_OPERATION_MAP_MMIO,
                        InvokeMode::Blocking,
                        0,
                        0,
                    )
                    .unwrap(),
                    ..block_describe
                },
            ),
            Ok(shared::system_boot::block_driver_device_handle())
        );
        assert_eq!(
            validate_formal_driver_device_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                CapInvokeRequest {
                    control: shared::kernel_abi::CapInvokeControl::new(
                        DEVICE_OPERATION_BIND_DMA,
                        InvokeMode::Blocking,
                        0,
                        0,
                    )
                    .unwrap(),
                    ..block_describe
                },
            ),
            Ok(shared::system_boot::block_driver_device_handle())
        );
        assert_eq!(
            validate_formal_driver_device_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
                CapInvokeRequest {
                    target: shared::system_boot::rng_driver_device_handle(),
                    control: shared::kernel_abi::CapInvokeControl::new(
                        DEVICE_OPERATION_MAP_MMIO,
                        InvokeMode::Blocking,
                        0,
                        0,
                    )
                    .unwrap(),
                    ..block_describe
                },
            ),
            Ok(shared::system_boot::rng_driver_device_handle())
        );
        assert_eq!(
            validate_formal_driver_device_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
                CapInvokeRequest {
                    target: shared::system_boot::rng_driver_device_handle(),
                    control: shared::kernel_abi::CapInvokeControl::new(
                        DEVICE_OPERATION_BIND_DMA,
                        InvokeMode::Blocking,
                        0,
                        0,
                    )
                    .unwrap(),
                    ..block_describe
                },
            ),
            Ok(shared::system_boot::rng_driver_device_handle())
        );
        assert_eq!(
            validate_formal_driver_device_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                CapInvokeRequest {
                    target: RawHandle::new(99, 1, HandleType::Device).unwrap(),
                    ..block_describe
                },
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            validate_formal_driver_device_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                CapInvokeRequest {
                    target: shared::system_boot::block_driver_process_self_handle(),
                    ..block_describe
                },
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            validate_formal_driver_device_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
                block_describe,
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            validate_formal_driver_device_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_ENTROPY_ROOT_INDEX,
                block_describe,
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            validate_formal_driver_device_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                CapInvokeRequest {
                    control: shared::kernel_abi::CapInvokeControl::new(
                        DEVICE_OPERATION_UNMAP_MMIO,
                        InvokeMode::Blocking,
                        0,
                        0,
                    )
                    .unwrap(),
                    ..block_describe
                },
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(
            validate_formal_driver_device_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                CapInvokeRequest {
                    control: shared::kernel_abi::CapInvokeControl::new(
                        DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT,
                        InvokeMode::Blocking,
                        1,
                        0,
                    )
                    .unwrap(),
                    deadline: AbsoluteDeadline::new(0, 0),
                    inline_words: [1, 0],
                    ..block_describe
                },
            ),
            Ok(shared::system_boot::block_driver_device_handle())
        );
        assert_eq!(
            validate_formal_driver_device_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
                CapInvokeRequest {
                    target: shared::system_boot::rng_driver_device_handle(),
                    control: shared::kernel_abi::CapInvokeControl::new(
                        DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT,
                        InvokeMode::Blocking,
                        1,
                        0,
                    )
                    .unwrap(),
                    deadline: AbsoluteDeadline::new(0, 0),
                    inline_words: [1, 0],
                    ..block_describe
                },
            ),
            Ok(shared::system_boot::rng_driver_device_handle())
        );
        assert_eq!(
            validate_formal_driver_device_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                CapInvokeRequest {
                    control: shared::kernel_abi::CapInvokeControl::new(
                        shared::kernel_abi::OperationId(0xffff),
                        InvokeMode::Blocking,
                        0,
                        0,
                    )
                    .unwrap(),
                    ..block_describe
                },
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(
            validate_formal_driver_device_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
                CapInvokeRequest {
                    target: shared::system_boot::rng_driver_device_handle(),
                    control: shared::kernel_abi::CapInvokeControl::new(
                        DEVICE_OPERATION_DESCRIBE_BLOCK_NAMESPACE,
                        InvokeMode::Blocking,
                        0,
                        0,
                    )
                    .unwrap(),
                    ..block_describe
                },
            ),
            Err(KernelStatus::OperationDenied)
        );
    }

    struct MmPolicy;

    impl InterfacePolicyAccess for MmPolicy {
        fn authorize(
            &self,
            publication: EndpointPublication,
            request: InvocationRequest,
            attachments: &[TransferRequest],
            mode: InvokeMode,
            _call_kind: InvocationCallKind,
        ) -> Result<InvocationPolicyAuthorization, KernelStatus> {
            let mm_request = publication.interface_id == MM_SYSTEM_MEMORY_INTERFACE_ID
                && publication.interface_revision == MM_SYSTEM_MEMORY_INTERFACE_REVISION
                && publication.operation_set_id == MM_SYSTEM_MEMORY_OPERATION_SET_ID
                && match request.operation {
                    MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT
                    | MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW => {
                        formal_ordinary_mm_inline_words_are_canonical(
                            &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                            shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                            request.operation,
                            request.inline,
                        )
                    }
                    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW => {
                        formal_ordinary_mm_inline_words_are_canonical(
                            &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                            shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
                            request.operation,
                            request.inline,
                        )
                    }
                    _ => false,
                };
            let block_describe = publication.interface_id
                == shared::block_service::BLOCK_SERVICE_INTERFACE_ID
                && publication.interface_revision
                    == shared::block_service::BLOCK_SERVICE_INTERFACE_REVISION
                && publication.operation_set_id
                    == shared::block_service::BLOCK_SERVICE_OPERATION_SET_ID
                && request.expected_interface_revision
                    == shared::block_service::BLOCK_SERVICE_INTERFACE_REVISION
                && request.operation
                    == shared::block_service::BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE
                && request.inline_count == 0
                && request.inline == [0; shared::kernel_abi::MAX_INLINE_WORDS as usize];
            if (mm_request || block_describe)
                && publication.invocation_policy_id == 8
                && request.descriptor_word_count == 0
                && request.attachment_count == 0
                && attachments.is_empty()
                && mode == InvokeMode::Start
            {
                Ok(InvocationPolicyAuthorization {
                    decision: InvocationPolicyDecision {
                        operation_units: 2,
                        maximum_call_ticks: 1_000,
                        reservation: crate::invocation::InvocationBudgetSet::new(10, 1, 64, 1),
                        per_origin_outstanding_limit: 8,
                        per_origin_budget_limit: crate::invocation::InvocationBudgetSet::new(
                            80, 8, 512, 8,
                        ),
                        maximum_delegation_depth: 4,
                        bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
                    },
                    policy_set_digest: PolicySetDigest::from_authority([0xA5; 32]),
                })
            } else {
                Err(KernelStatus::UnsupportedOperation)
            }
        }
    }

    struct NoExternalObjects;

    impl ObjectAccess for NoExternalObjects {
        fn current_revocation(&self, _object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
            Err(KernelStatus::WrongHandleType)
        }

        fn buffer_len(&self, _object: ObjectRef) -> Result<usize, KernelStatus> {
            Err(KernelStatus::WrongHandleType)
        }

        fn read_buffer_exact(
            &self,
            _object: ObjectRef,
            _output: &mut [u8],
        ) -> Result<(), KernelStatus> {
            Err(KernelStatus::WrongHandleType)
        }

        fn retain(&mut self, _object: ObjectRef) -> Result<(), KernelStatus> {
            Err(KernelStatus::OperationDenied)
        }

        fn release(&mut self, _object: ObjectRef) {
            unreachable!("ordinary invocation wait tests never transfer external objects")
        }
    }

    fn object(kind: HandleType, slot: u32) -> ObjectRef {
        ObjectRef::new(kind, slot, 1).unwrap()
    }

    struct ReplyBulkObjects {
        descriptor_object: ObjectRef,
        source_object: ObjectRef,
        descriptor_is_bulk: bool,
        revocation: RevocationStamp,
        bytes: [u8; MAX_INVOCATION_DESCRIPTOR_BYTES as usize],
        len: usize,
        retained: usize,
    }

    impl ReplyBulkObjects {
        fn new(
            descriptor_object: ObjectRef,
            source_object: ObjectRef,
            attachment: HandleAttachment,
        ) -> Self {
            Self::new_with_descriptor_bulk(descriptor_object, source_object, false, attachment)
        }

        fn new_with_descriptor_bulk(
            descriptor_object: ObjectRef,
            source_object: ObjectRef,
            descriptor_is_bulk: bool,
            attachment: HandleAttachment,
        ) -> Self {
            let mut bytes = [0u8; MAX_INVOCATION_DESCRIPTOR_BYTES as usize];
            let attachments_offset = InvocationDescriptorHeader::BYTE_LEN;
            let total = attachments_offset + HandleAttachment::BYTE_LEN;
            let header = InvocationDescriptorHeader {
                abi_revision: shared::kernel_abi::KERNEL_ABI_REVISION,
                header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
                flags: 0,
                word_count: 0,
                attachment_count: 1,
                words_offset: 0,
                attachments_offset: attachments_offset as u32,
                total_bytes: total as u32,
                context_handle_low: 0,
                context_handle_high: 0,
            };
            bytes[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
            bytes[attachments_offset..total].copy_from_slice(&attachment.to_le_bytes());
            Self {
                descriptor_object,
                source_object,
                descriptor_is_bulk,
                revocation: RevocationStamp::new(50, 1),
                bytes,
                len: total,
                retained: 1,
            }
        }
    }

    impl ObjectAccess for ReplyBulkObjects {
        fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
            if object == self.descriptor_object || object == self.source_object {
                Ok(self.revocation)
            } else {
                Err(KernelStatus::WrongHandleType)
            }
        }

        fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
            if object == self.descriptor_object {
                Ok(self.len)
            } else {
                Err(KernelStatus::WrongHandleType)
            }
        }

        fn read_buffer_exact(
            &self,
            object: ObjectRef,
            output: &mut [u8],
        ) -> Result<(), KernelStatus> {
            if object != self.descriptor_object || output.len() != self.len {
                return Err(KernelStatus::WrongHandleType);
            }
            output.copy_from_slice(&self.bytes[..self.len]);
            Ok(())
        }

        fn preflight_generic_ipc_transfer(&self, object: ObjectRef) -> Result<(), KernelStatus> {
            if object == self.source_object {
                Ok(())
            } else if object == self.descriptor_object && self.descriptor_is_bulk {
                Err(KernelStatus::UnsupportedOperation)
            } else if object.kind == HandleType::Buffer {
                Ok(())
            } else {
                Ok(())
            }
        }

        fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
            if object != self.source_object {
                return Err(KernelStatus::OperationDenied);
            }
            self.retained += 1;
            Ok(())
        }

        fn release(&mut self, object: ObjectRef) {
            assert_eq!(object, self.source_object);
            self.retained -= 1;
        }
    }

    fn small_grant(
        rights: Rights,
        deadline: Deadline,
        revocation: RevocationStamp,
    ) -> GrantCeiling {
        GrantCeiling::new(GrantBounds::new(rights, deadline, 16, 1), revocation)
    }

    fn exact_delegate_attachment(source: RawHandle) -> HandleAttachment {
        HandleAttachment {
            handle: source,
            rights: 0,
            deadline_ticks: 0,
            operation_budget_ceiling: 0,
            deadline_epoch: 0,
            transfer_mode: TransferMode::DelegateExact as u8,
            delegation_depth: 0,
            reserved: 0,
        }
    }

    fn move_result_attachment(source: RawHandle) -> HandleAttachment {
        HandleAttachment {
            handle: source,
            rights: Rights::from_bits(1).bits(),
            deadline_ticks: 100,
            operation_budget_ceiling: 16,
            deadline_epoch: 1,
            transfer_mode: TransferMode::Move as u8,
            delegation_depth: 1,
            reserved: 0,
        }
    }

    fn revalidate_active_mm_reply_outer_fixture(
        ipc: &mut IpcAuthority<'_, 2, 2, 6, 4, 2, 10, 8>,
        provider_table: &SmallTable,
        caller_table: &SmallTable,
        outer_provider_snapshot: HandleTableSnapshotId,
        outer_caller_snapshot: HandleTableSnapshotId,
        prepared: &PreparedReplyAttempt<2>,
    ) -> Result<(), KernelStatus> {
        if provider_table.snapshot_id() != outer_provider_snapshot
            || caller_table.snapshot_id() != outer_caller_snapshot
        {
            return Err(KernelStatus::StalePermit);
        }
        ipc.revalidate_reply_attempt(provider_table, caller_table, prepared)
    }

    fn dummy_bulk_binding(
        owner: ObjectRef,
        provider: ObjectRef,
    ) -> crate::buffer::BulkBufferBinding {
        let owner_mapping = MappingRecord {
            id: MappingId::new(0x900).unwrap(),
            generation: 1,
            binding: testutil::fixture_mapping_binding(
                3,
                MappingObjectKind::Anonymous,
                PageShareMode::WriteTransferred,
            ),
            charge_owner: testutil::fixture_charge_owner(),
            read: true,
            write: true,
            execute: false,
            content_sealed: false,
            base: 0x0000_4000_0000,
            size: crate::vm::PAGE_SIZE,
            population: MappingPopulation::FullyMapped,
            alignment: crate::vm::PAGE_SIZE,
            guard_low_size: 0,
            guard_high_size: 0,
        };
        let mut provider_mapping = owner_mapping;
        provider_mapping.id = MappingId::new(0x901).unwrap();
        provider_mapping.generation = 7;
        provider_mapping.base = 0x0000_5000_0000;
        provider_mapping.population = MappingPopulation::CustodyLatent;
        crate::buffer::BulkBufferBinding::from_mm_authority(
            BootGenerationId::new(7).unwrap(),
            19,
            shared::kernel_abi::BulkBufferProfileKey::new(17).unwrap(),
            Deadline::new(100, 7),
            owner,
            AddressSpaceId::new(5, 1).unwrap(),
            owner_mapping,
            0,
            owner_mapping.size,
            object(HandleType::Endpoint, 12),
            5,
            publication_for_mm(31),
            provider,
            AddressSpaceId::new(6, 1).unwrap(),
            VirtualLayoutReservationId::new(0, 1).unwrap(),
            provider_mapping,
            PageShareMode::WriteTransferred,
        )
        .unwrap()
    }

    fn start_live_small(life: &mut SmallLife, package: u64) -> ObjectRef {
        let launch = LaunchOperationId::new(package).unwrap();
        let assembly = AssemblyRevision::new(60).unwrap();
        let authority = life
            .mint_launch_authority(testutil::fixture_scope(package))
            .unwrap();
        let space = life
            .mint_sealed_address_space(testutil::fixture_layout(launch, assembly))
            .unwrap();
        let words = testutil::fixture_words(launch, assembly, package);
        let mut source: HandleTable<4> = HandleTable::new();
        let prepared =
            testutil::prepare_launch(life, &mut source, authority, space, &words).unwrap();
        let permit =
            testutil::resolve_ref(&source, prepared.permit, HandleType::StartPermit).unwrap();
        let plan = life
            .start_commit_preflight(
                &mut source,
                permit,
                &mut NoExternalObjects,
                Deadline::new(50, 3),
            )
            .unwrap();
        life.commit_start(&mut source, plan);
        testutil::resolve_ref(&source, prepared.process, HandleType::Process).unwrap()
    }

    fn publication_for_mm(provider_package: u64) -> EndpointPublication {
        EndpointPublication {
            package_instance_id: [provider_package, 0],
            workspace_id: [20, 0],
            interface_id: MM_SYSTEM_MEMORY_INTERFACE_ID,
            interface_revision: MM_SYSTEM_MEMORY_INTERFACE_REVISION,
            operation_set_id: MM_SYSTEM_MEMORY_OPERATION_SET_ID,
            invocation_policy_id: 8,
        }
    }

    fn setup_mm_endpoint(
        endpoints: &mut SmallEndpoints,
        waits: &mut SmallWaits,
        caller_table: &mut SmallTable,
        provider_table: &mut SmallTable,
        provider: ObjectRef,
        life: &SmallLife,
    ) -> (ObjectRef, RawHandle, RawHandle) {
        let identity = life.sealed_caller(provider).unwrap();
        setup_test_endpoint(
            endpoints,
            waits,
            caller_table,
            provider_table,
            provider,
            publication_for_mm(identity.package_instance.raw()),
        )
    }

    fn setup_test_endpoint(
        endpoints: &mut SmallEndpoints,
        waits: &mut SmallWaits,
        caller_table: &mut SmallTable,
        provider_table: &mut SmallTable,
        provider: ObjectRef,
        publication: EndpointPublication,
    ) -> (ObjectRef, RawHandle, RawHandle) {
        let mut authority = EndpointAuthority::new(endpoints, waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        let endpoint_revocation = authority.current_revocation(endpoint).unwrap();
        authority
            .publish_fixture(endpoint, provider, publication)
            .unwrap();
        let provider_endpoint = provider_table
            .issue(
                endpoint,
                small_grant(
                    Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                    Deadline::new(200, 1),
                    endpoint_revocation,
                ),
            )
            .unwrap();
        authority.retain(endpoint).unwrap();
        let caller_endpoint = caller_table
            .issue(
                endpoint,
                small_grant(ENDPOINT_INVOKE, Deadline::new(200, 1), endpoint_revocation),
            )
            .unwrap();
        (endpoint, caller_endpoint, provider_endpoint)
    }

    fn reserve_layout_request(request_id: u64, spec: u64) -> InvocationRequest {
        let mut inline = [0u64; shared::kernel_abi::MAX_INLINE_WORDS as usize];
        inline[0] = request_id;
        inline[1] = spec;
        InvocationRequest {
            expected_interface_revision: MM_SYSTEM_MEMORY_INTERFACE_REVISION,
            operation: MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
            inline_count: 2,
            inline,
            descriptor_word_count: 0,
            descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize],
            attachment_count: 0,
        }
    }

    fn describe_block_namespace_request() -> InvocationRequest {
        InvocationRequest {
            expected_interface_revision: shared::block_service::BLOCK_SERVICE_INTERFACE_REVISION,
            operation: shared::block_service::BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE,
            inline_count: 0,
            inline: [0; shared::kernel_abi::MAX_INLINE_WORDS as usize],
            descriptor_word_count: 0,
            descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize],
            attachment_count: 0,
        }
    }

    fn acquire_bulk_buffer_window_request(request_id: u64, profile_key: u64) -> InvocationRequest {
        let mut inline = [0u64; shared::kernel_abi::MAX_INLINE_WORDS as usize];
        inline[0] = request_id;
        inline[1] = profile_key;
        InvocationRequest {
            expected_interface_revision: MM_SYSTEM_MEMORY_INTERFACE_REVISION,
            operation: MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
            inline_count: 2,
            inline,
            descriptor_word_count: 0,
            descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize],
            attachment_count: 0,
        }
    }

    fn acquire_pinned_dma_window_request(request_id: u64, profile_key: u64) -> InvocationRequest {
        let mut request = acquire_bulk_buffer_window_request(request_id, profile_key);
        request.operation = MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW;
        request
    }

    fn invoke_request(
        caller: ObjectRef,
        endpoint: RawHandle,
        request_id: u64,
        spec: u64,
    ) -> InvokeStartRequest {
        InvokeStartRequest {
            caller,
            endpoint,
            request: reserve_layout_request(request_id, spec),
            descriptor: RawHandle::INVALID,
            deadline: Deadline::new(100, 1),
            invocation_revocation: RevocationStamp::new(30, request_id),
        }
    }

    fn invoke_request_with_operation(
        caller: ObjectRef,
        endpoint: RawHandle,
        request: InvocationRequest,
        request_id: u64,
    ) -> InvokeStartRequest {
        InvokeStartRequest {
            caller,
            endpoint,
            request,
            descriptor: RawHandle::INVALID,
            deadline: Deadline::new(100, 1),
            invocation_revocation: RevocationStamp::new(30, request_id),
        }
    }

    fn wait_one_request(
        target: RawHandle,
        expected: u64,
        deadline: Deadline,
    ) -> WaitControlRequest {
        WaitControlRequest {
            control: WaitControlWord::new(WaitOperation::WaitOne, 0).unwrap(),
            deadline: AbsoluteDeadline::new(deadline.ticks, deadline.clock_epoch),
            arguments: WaitArguments::One {
                target,
                interests: INVOCATION_TERMINAL,
                expected,
            },
        }
    }

    fn device_wait_one_request(
        target: RawHandle,
        interests: u32,
        expected: u64,
        deadline: Deadline,
    ) -> WaitControlRequest {
        WaitControlRequest {
            control: WaitControlWord::new(WaitOperation::WaitOne, 0).unwrap(),
            deadline: AbsoluteDeadline::new(deadline.ticks, deadline.clock_epoch),
            arguments: WaitArguments::One {
                target,
                interests,
                expected,
            },
        }
    }

    type DeviceWaitObjects = ObjectAuthority<1, 4096, 1, 1>;
    type DeviceWaits = WaitCore<1, 2, 2>;

    struct DeviceWaitFixture {
        start: StartFact,
        objects: DeviceWaitObjects,
        waits: DeviceWaits,
        table: SmallTable,
        thread: ThreadKey,
        raw: RawHandle,
        device: ObjectRef,
        source: WaitSourceId,
        revocation: RevocationStamp,
    }

    fn device_wait_fixture_with_grant_revocation(
        class: DeviceClass,
        rights: Rights,
        grant_revocation: RevocationStamp,
    ) -> DeviceWaitFixture {
        let mut life = SmallLife::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live_small(&mut life, 30);
        let start = life.start_fact(caller).unwrap();
        let thread = ThreadKey::new(start.thread.slot, start.thread.generation).unwrap();
        let mut waits = DeviceWaits::new();
        waits.bind_thread(thread).unwrap();
        let revocation = RevocationStamp::new(0xD0, 1);
        let grant = PhysicalDeviceLeaseGrant::new(
            PhysicalDeviceId::new(1, 1).unwrap(),
            DeviceLeaseId::new(1, 1).unwrap(),
            7,
            11,
            class,
            DmaIsolation::NoIommuBounce,
            WorkspaceResourceIdentity::new(9, 1).unwrap(),
            1,
            [DeviceWindowGrant::unused(); crate::device::MAX_DEVICE_WINDOWS],
        )
        .unwrap();
        let receipt = DeviceLeaseReceipt::from_gateway_grant(
            grant,
            caller,
            start.lifecycle_epoch,
            start.context.workspace.workspace,
            start.address_space,
            1,
            revocation,
        )
        .unwrap();
        let mut objects = DeviceWaitObjects::new();
        let device = objects.devices_mut().mint(receipt).unwrap();
        let source = objects
            .devices_mut()
            .arm_interrupt_wait_source(&mut waits, device)
            .unwrap();
        let mut table = SmallTable::new();
        for slot in 0..shared::system_boot::BLOCK_DRIVER_DEVICE_SLOT {
            let raw = table
                .issue(
                    object(HandleType::Buffer, 80 + slot),
                    small_grant(Rights::NONE, Deadline::new(100, 1), revocation),
                )
                .unwrap();
            assert_eq!(raw.decode().unwrap().slot, slot);
        }
        let raw = table
            .issue(
                device,
                small_grant(rights, Deadline::new(100, 1), grant_revocation),
            )
            .unwrap();
        assert_eq!(raw.decode().unwrap().slot, 3);
        DeviceWaitFixture {
            start,
            objects,
            waits,
            table,
            thread,
            raw,
            device,
            source,
            revocation,
        }
    }

    fn device_wait_fixture(class: DeviceClass, rights: Rights) -> DeviceWaitFixture {
        device_wait_fixture_with_grant_revocation(class, rights, RevocationStamp::new(0xD0, 1))
    }

    #[cfg(feature = "formal-m1")]
    fn driver_received_fixture_for_test(
        rng: bool,
        operation: shared::kernel_abi::OperationId,
    ) -> ReceivedInvocationEnvelope {
        let caller = if rng {
            shared::system_boot::C3_ENTROPY_ROOT_INDEX
        } else {
            shared::system_boot::C3_RAW_STORE_ROOT_INDEX
        };
        let (_, _, identity) = sealed_boot_root_identity_fixture(
            BootGenerationId::new(7).unwrap(),
            RootRoleId::new(shared::system_boot::C3_ROOT_ROLE_IDS[caller as usize]).unwrap(),
        );
        let bulk = rng
            || matches!(
                operation,
                shared::block_service::BLOCK_SERVICE_OPERATION_READ
                    | shared::block_service::BLOCK_SERVICE_OPERATION_WRITE
            );
        let mut attachments =
            [RawHandle::INVALID; shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize];
        if bulk {
            attachments[0] = RawHandle::new(9, 1, HandleType::Buffer).unwrap();
        }
        ReceivedInvocationEnvelope {
            expects_reply: true,
            delegated: false,
            interface_revision: if rng {
                shared::entropy_source::ENTROPY_SOURCE_INTERFACE_REVISION
            } else {
                shared::block_service::BLOCK_SERVICE_INTERFACE_REVISION
            },
            operation,
            inline_count: if bulk && !rng { 2 } else { 0 },
            descriptor_word_count: u8::from(bulk),
            attachment_count: u8::from(bulk),
            delegation_depth: 0,
            deadline: AbsoluteDeadline::new(100, 3),
            call_slot: 1,
            call_generation: 1,
            audit_trace_epoch: 1,
            audit_trace_sequence: 1,
            endpoint_slot: 2,
            endpoint_generation: 1,
            endpoint_epoch: 1,
            origin: identity,
            current_sender: identity,
            inline_words: if bulk && !rng { [0, 1] } else { [0, 0] },
            descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize],
            attachments,
        }
    }

    #[cfg(feature = "formal-m1")]
    #[test]
    fn m1_system_device_selectors_and_wait_authority_use_actual_roles() {
        let ledger = crate::boot_generation_ledger::runtime_role_fixture_for_test(Some(true));
        for (root, class, process, device) in [
            (
                3,
                DeviceClass::Block,
                shared::system_boot::block_driver_process_self_handle(),
                shared::system_boot::block_driver_device_handle(),
            ),
            (
                4,
                DeviceClass::Entropy,
                shared::system_boot::rng_driver_process_self_handle(),
                shared::system_boot::rng_driver_device_handle(),
            ),
        ] {
            assert_eq!(
                ledger.runtime_root_role(root).unwrap().raw(),
                u64::from(root) + 1
            );
            assert_eq!(
                formal_active_driver_root_handles(&ledger, root),
                Some((process, device))
            );
            assert_eq!(formal_ordinary_device_class(&ledger, root), Some(class));
            let request = CapInvokeRequest {
                target: device,
                control: shared::kernel_abi::CapInvokeControl::new(
                    DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT,
                    InvokeMode::Blocking,
                    1,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [1, 0],
                descriptor: RawHandle::INVALID,
            };
            assert_eq!(
                validate_formal_driver_device_request(&ledger, root, request),
                Ok(device)
            );
            assert_eq!(
                validate_formal_driver_device_request(
                    &ledger,
                    root,
                    CapInvokeRequest {
                        inline_words: [0, 0],
                        ..request
                    }
                ),
                Err(KernelStatus::InvalidDescriptor)
            );
            let describe = CapInvokeRequest {
                control: shared::kernel_abi::CapInvokeControl::new(
                    DEVICE_OPERATION_DESCRIBE_BLOCK_NAMESPACE,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap(),
                inline_words: [0, 0],
                ..request
            };
            assert_eq!(
                validate_formal_driver_device_request(&ledger, root, describe),
                if class == DeviceClass::Block {
                    Ok(device)
                } else {
                    Err(KernelStatus::OperationDenied)
                }
            );
            let deadline = Deadline::new(100, 1);
            let wait_request =
                device_wait_one_request(device, DEVICE_READY_INTERRUPT_PENDING, 0, deadline);
            assert_eq!(
                validate_formal_ordinary_device_wait_request(&ledger, root, wait_request),
                Ok((device, DEVICE_READY_INTERRUPT_PENDING))
            );
            // This is the original low-level User transport fixture; source/role selection does
            // not authenticate its StartFact as a published M1 BootRoot.
            let mut fixture = device_wait_fixture(class, DEVICE_CONTROL);
            let binding = fixture.objects.devices().binding(fixture.device).unwrap();
            assert_eq!(
                validate_formal_ordinary_device_binding(&ledger, root, fixture.start, binding),
                Ok(())
            );
            let authority = resolve_formal_ordinary_device_wait_authority(
                &ledger,
                root,
                fixture.start,
                &fixture.table,
                &fixture.objects,
                fixture.raw,
                DEVICE_READY_INTERRUPT_PENDING,
                deadline,
            )
            .unwrap();
            assert_eq!(authority.device, fixture.device);
            assert_eq!(authority.binding, binding);
            assert_eq!(authority.source, fixture.source);
            let wait = match commit_formal_object_wait(
                &fixture.table,
                &fixture.objects,
                &mut fixture.waits,
                fixture.thread,
                wait_request,
                Deadline::new(10, 1),
                None,
                None,
            )
            .unwrap()
            {
                FormalOrdinaryWaitCommit::Waiting { wait, .. } => wait,
                FormalOrdinaryWaitCommit::Immediate(result) => {
                    panic!("fixture must wait: {result:?}")
                }
            };
            assert_eq!(
                fixture
                    .waits
                    .publish_readiness(authority.source, DEVICE_READY_INTERRUPT_PENDING)
                    .unwrap()
                    .as_slice(),
                &[wait]
            );
            assert_eq!(
                fixture.waits.take_result(wait).unwrap().readiness,
                DEVICE_READY_INTERRUPT_PENDING
            );
        }
    }

    #[cfg(feature = "formal-m1")]
    #[test]
    fn m1_normal_and_missing_sources_reject_device_index_collisions() {
        let normal = crate::boot_generation_ledger::runtime_role_fixture_for_test(Some(false));
        assert_eq!(normal.runtime_root_role(3).unwrap().raw(), 11);
        let missing = BootGenerationLedger::new();
        let fixture = device_wait_fixture(DeviceClass::Block, DEVICE_CONTROL);
        let binding = fixture.objects.devices().binding(fixture.device).unwrap();
        let deadline = Deadline::new(100, 1);
        let request = CapInvokeRequest {
            target: fixture.raw,
            control: shared::kernel_abi::CapInvokeControl::new(
                DEVICE_OPERATION_MAP_MMIO,
                InvokeMode::Blocking,
                0,
                0,
            )
            .unwrap(),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        };
        for ledger in [&normal, &missing] {
            for root in [3, 4] {
                assert_eq!(formal_active_driver_root_handles(ledger, root), None);
                assert_eq!(formal_ordinary_device_class(ledger, root), None);
                assert_eq!(
                    validate_formal_driver_device_request(ledger, root, request),
                    Err(KernelStatus::OperationDenied)
                );
                assert_eq!(
                    validate_formal_ordinary_device_wait_request(
                        ledger,
                        root,
                        device_wait_one_request(
                            fixture.raw,
                            DEVICE_READY_INTERRUPT_PENDING,
                            0,
                            deadline
                        )
                    ),
                    Err(KernelStatus::OperationDenied)
                );
                assert_eq!(
                    validate_formal_ordinary_device_binding(ledger, root, fixture.start, binding),
                    Err(KernelStatus::StalePermit)
                );
                assert_eq!(
                    resolve_formal_ordinary_device_wait_authority(
                        ledger,
                        root,
                        fixture.start,
                        &fixture.table,
                        &fixture.objects,
                        fixture.raw,
                        DEVICE_READY_INTERRUPT_PENDING,
                        deadline
                    ),
                    Err(KernelStatus::OperationDenied)
                );
            }
        }
        assert_eq!(fixture.waits.registration_count(), 0);
    }

    #[cfg(feature = "formal-m1")]
    #[test]
    fn m1_system_driver_received_requests_use_actual_caller_provider_roles() {
        let ledger = crate::boot_generation_ledger::runtime_role_fixture_for_test(Some(true));
        for (provider, caller, rng, operations) in [
            (
                3,
                5,
                false,
                &[
                    shared::block_service::BLOCK_SERVICE_OPERATION_READ,
                    shared::block_service::BLOCK_SERVICE_OPERATION_WRITE,
                    shared::block_service::BLOCK_SERVICE_OPERATION_FLUSH,
                    shared::block_service::BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE,
                ][..],
            ),
            (
                4,
                6,
                true,
                &[shared::entropy_source::ENTROPY_SOURCE_OPERATION_FILL_BATCH][..],
            ),
        ] {
            for &operation in operations {
                let envelope = driver_received_fixture_for_test(rng, operation);
                assert_eq!(
                    validate_formal_provider_received_request(&ledger, provider, caller, envelope),
                    Ok(())
                );
                assert_eq!(
                    validate_formal_provider_received_request(&ledger, provider, 8, envelope),
                    Err(KernelStatus::OperationDenied)
                );
                assert!(
                    validate_formal_provider_received_request(&ledger, provider, 9, envelope)
                        .is_err()
                );
                assert_eq!(
                    validate_formal_provider_received_request(&ledger, 8, caller, envelope),
                    Err(KernelStatus::OperationDenied)
                );
                assert_eq!(
                    validate_formal_provider_received_request(
                        &ledger,
                        provider,
                        caller,
                        ReceivedInvocationEnvelope {
                            delegated: true,
                            ..envelope
                        }
                    ),
                    Err(KernelStatus::InvalidDescriptor)
                );
            }
        }
    }

    #[cfg(feature = "formal-m1")]
    #[test]
    fn m1_normal_received_requests_reject_absent_driver_and_raw_store_roles() {
        let normal = crate::boot_generation_ledger::runtime_role_fixture_for_test(Some(false));
        let missing = BootGenerationLedger::new();
        let block = driver_received_fixture_for_test(
            false,
            shared::block_service::BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE,
        );
        let rng = driver_received_fixture_for_test(
            true,
            shared::entropy_source::ENTROPY_SOURCE_OPERATION_FILL_BATCH,
        );
        assert_eq!(
            shared::block_service::BlockEndpointRequest::decode(block),
            Ok(shared::block_service::BlockEndpointRequest::DescribeNamespace)
        );
        assert!(shared::entropy_source::EntropySourceRequest::decode(rng).is_ok());
        for ledger in [&normal, &missing] {
            // NORMAL3 is Assembler; local callers5/6 and provider4 are absent. A valid wire
            // envelope does not supply those retained-source identities.
            assert!(validate_formal_provider_received_request(ledger, 3, 5, block).is_err());
            assert!(validate_formal_provider_received_request(ledger, 4, 6, rng).is_err());
        }
        assert_eq!(
            validate_formal_provider_received_request(&normal, 3, 3, block),
            Err(KernelStatus::OperationDenied)
        );
    }

    fn take_result_request(
        target: RawHandle,
        operation: shared::kernel_abi::OperationId,
        mode: InvokeMode,
        inline_count: u8,
        attachment_count: u8,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
        local_va: u64,
        capacity: u64,
    ) -> CapInvokeRequest {
        CapInvokeRequest {
            target,
            control: shared::kernel_abi::CapInvokeControl::new(
                operation,
                mode,
                inline_count,
                attachment_count,
            )
            .unwrap(),
            deadline,
            inline_words: [local_va, capacity],
            descriptor,
        }
    }

    fn close_request(
        target: RawHandle,
        operation: shared::kernel_abi::OperationId,
        mode: InvokeMode,
        inline_count: u8,
        attachment_count: u8,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
        inline_words: [u64; 2],
    ) -> CapInvokeRequest {
        CapInvokeRequest {
            target,
            control: shared::kernel_abi::CapInvokeControl::new(
                operation,
                mode,
                inline_count,
                attachment_count,
            )
            .unwrap(),
            deadline,
            inline_words,
            descriptor,
        }
    }

    fn active_mm_receive_request(
        target: RawHandle,
        operation: shared::kernel_abi::OperationId,
        mode: InvokeMode,
        inline_count: u8,
        attachment_count: u8,
        descriptor: RawHandle,
        deadline: AbsoluteDeadline,
        local_va: u64,
        capacity: u64,
    ) -> CapInvokeRequest {
        CapInvokeRequest {
            target,
            control: shared::kernel_abi::CapInvokeControl::new(
                operation,
                mode,
                inline_count,
                attachment_count,
            )
            .unwrap(),
            deadline,
            inline_words: [local_va, capacity],
            descriptor,
        }
    }

    fn active_mm_reply_request(
        target: RawHandle,
        operation: shared::kernel_abi::OperationId,
        mode: InvokeMode,
        inline_count: u8,
        attachment_count: u8,
        descriptor: RawHandle,
        provider_status: u64,
        reserved: u32,
        inline_words: [u64; 2],
    ) -> CapInvokeRequest {
        CapInvokeRequest {
            target,
            control: shared::kernel_abi::CapInvokeControl::new(
                operation,
                mode,
                inline_count,
                attachment_count,
            )
            .unwrap(),
            deadline: AbsoluteDeadline::new(provider_status, reserved),
            inline_words,
            descriptor,
        }
    }

    #[test]
    fn formal_ordinary_invocation_wait_request_is_exact_waitone_on_allowed_roots() {
        let target = RawHandle::new(7, 1, HandleType::Invocation).unwrap();
        let request = wait_one_request(target, 9, Deadline::new(100, 7));
        for root in [
            shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
            shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
            shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
            shared::system_boot::C3_ENTROPY_ROOT_INDEX,
        ] {
            assert_eq!(
                validate_formal_ordinary_invocation_wait_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    root,
                    request
                ),
                Ok(target)
            );
        }
        for root in [
            shared::system_boot::C3_PM_ROOT_INDEX,
            shared::system_boot::C3_MM_ROOT_INDEX,
        ] {
            assert_eq!(
                validate_formal_ordinary_invocation_wait_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    root,
                    request
                ),
                Err(KernelStatus::OperationDenied)
            );
        }

        assert_eq!(
            validate_formal_ordinary_invocation_wait_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                WaitControlRequest {
                    control: WaitControlWord::new(WaitOperation::WaitMany, 1).unwrap(),
                    deadline: AbsoluteDeadline::new(100, 7),
                    arguments: WaitArguments::Many {
                        spec_count: 1,
                        spec_buffer: RawHandle::INVALID,
                    },
                }
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            validate_formal_ordinary_invocation_wait_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                WaitControlRequest {
                    arguments: WaitArguments::One {
                        target,
                        interests: 0,
                        expected: 0,
                    },
                    ..request
                }
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            validate_formal_ordinary_invocation_wait_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                WaitControlRequest {
                    deadline: AbsoluteDeadline {
                        reserved: 1,
                        ..AbsoluteDeadline::new(100, 7)
                    },
                    ..request
                }
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[cfg(feature = "formal-m1")]
    fn entropy_wait_many_specs_for_test() -> [shared::kernel_abi::WaitSpec; 2] {
        [
            shared::kernel_abi::WaitSpec {
                target: RawHandle::new(7, 1, HandleType::Invocation).unwrap(),
                interests: INVOCATION_TERMINAL,
                flags: 0,
                expected: 9,
                user_key: 0x51,
            },
            shared::kernel_abi::WaitSpec {
                target: shared::system_boot::entropy_random_provider_handle(),
                interests: ENDPOINT_REQUEST_AVAILABLE,
                flags: 0,
                expected: 12,
                user_key: 0x52,
            },
        ]
    }

    #[cfg(feature = "formal-m1")]
    #[test]
    fn m1_system_entropy_wait_many_uses_actual_source_role() {
        let ledger = crate::boot_generation_ledger::runtime_role_fixture_for_test(Some(true));
        assert_eq!(ledger.runtime_root_role(6).unwrap().raw(), 7);
        let specs = entropy_wait_many_specs_for_test();
        assert_eq!(
            validate_formal_entropy_wait_many_specs(&ledger, 6, specs),
            Ok(specs[0].target)
        );
        assert_eq!(
            validate_formal_entropy_wait_many_specs(&ledger, 8, specs),
            Err(KernelStatus::OperationDenied)
        );
        for malformed in [
            [specs[1], specs[0]],
            [
                shared::kernel_abi::WaitSpec {
                    interests: 0,
                    ..specs[0]
                },
                specs[1],
            ],
            [
                specs[0],
                shared::kernel_abi::WaitSpec {
                    target: shared::system_boot::rng_driver_source_endpoint_handle(),
                    ..specs[1]
                },
            ],
        ] {
            assert_eq!(
                validate_formal_entropy_wait_many_specs(&ledger, 6, malformed),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }

    #[cfg(feature = "formal-m1")]
    #[test]
    fn m1_normal_and_missing_sources_reject_entropy_wait_many() {
        let normal = crate::boot_generation_ledger::runtime_role_fixture_for_test(Some(false));
        assert_eq!(normal.runtime_root_role(3).unwrap().raw(), 11);
        let missing = BootGenerationLedger::new();
        let specs = entropy_wait_many_specs_for_test();
        assert_eq!(
            validate_formal_entropy_wait_many_specs(&normal, 3, specs),
            Err(KernelStatus::OperationDenied)
        );
        assert!(validate_formal_entropy_wait_many_specs(&normal, 6, specs).is_err());
        assert!(validate_formal_entropy_wait_many_specs(&missing, 6, specs).is_err());
    }

    #[cfg(feature = "formal-m1")]
    #[test]
    fn m1_source_service_codec_indices_follow_role_checked_routes() {
        // Finite approved rosters: any non-C4 route admitted by the actual client selector
        // has the original codec index. This is value/shape evidence, not live publication.
        for local in [Some(true), Some(false), None] {
            let ledger = crate::boot_generation_ledger::runtime_role_fixture_for_test(local);
            for caller in 0..12 {
                for provider in 0..12 {
                    if formal_ordinary_invoke_client_handle(&ledger, caller, provider).is_none() {
                        continue;
                    }
                    let caller_role = ledger.runtime_root_role(caller).unwrap();
                    let provider_role = ledger.runtime_root_role(provider).unwrap();
                    if c4_services::is_provider(provider_role) {
                        continue;
                    }
                    match provider_role.raw() {
                        2 => assert_eq!(provider, 1),
                        4 => {
                            assert_eq!((caller, provider), (5, 3));
                            assert_eq!(caller_role.raw(), 6);
                        }
                        5 => {
                            assert_eq!((caller, provider), (6, 4));
                            assert_eq!(caller_role.raw(), 7);
                        }
                        role => panic!("unexpected non-C4 service role {role}"),
                    }
                }
            }
        }
        let ledger = crate::boot_generation_ledger::runtime_role_fixture_for_test(Some(true));
        let normal = crate::boot_generation_ledger::runtime_role_fixture_for_test(Some(false));
        let missing = BootGenerationLedger::new();
        for (provider, caller, rng, operations) in [
            (
                3,
                5,
                false,
                &[
                    shared::block_service::BLOCK_SERVICE_OPERATION_READ,
                    shared::block_service::BLOCK_SERVICE_OPERATION_WRITE,
                    shared::block_service::BLOCK_SERVICE_OPERATION_FLUSH,
                    shared::block_service::BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE,
                ][..],
            ),
            (
                4,
                6,
                true,
                &[shared::entropy_source::ENTROPY_SOURCE_OPERATION_FILL_BATCH][..],
            ),
        ] {
            let client = formal_ordinary_invoke_client_handle(&ledger, caller, provider).unwrap();
            for &operation in operations {
                let envelope = driver_received_fixture_for_test(rng, operation);
                let request = CapInvokeRequest {
                    target: client,
                    control: shared::kernel_abi::CapInvokeControl::new(
                        operation,
                        InvokeMode::Start,
                        envelope.inline_count,
                        envelope.attachment_count,
                    )
                    .unwrap(),
                    deadline: envelope.deadline,
                    inline_words: envelope.inline_words,
                    descriptor: if envelope.attachment_count == 0 {
                        RawHandle::INVALID
                    } else {
                        RawHandle::new(10, 1, HandleType::Buffer).unwrap()
                    },
                };
                let invocation = InvocationRequest {
                    expected_interface_revision: envelope.interface_revision,
                    operation,
                    inline_count: envelope.inline_count,
                    inline: envelope.inline_words,
                    descriptor_word_count: envelope.descriptor_word_count,
                    descriptor_words: envelope.descriptor_words,
                    attachment_count: envelope.attachment_count,
                };
                let bulk = if envelope.attachment_count == 0 {
                    BulkTerminalDisposition::NoBulk
                } else {
                    BulkTerminalDisposition::ReturnOnAnyTerminal
                };
                assert_eq!(
                    validate_formal_ordinary_invoke_start_request(&ledger, caller, request),
                    Ok((client, provider))
                );
                assert_eq!(
                    validate_formal_ordinary_invocation_request(
                        &ledger, caller, provider, invocation, true, bulk
                    ),
                    Ok(())
                );
                assert_eq!(
                    validate_formal_provider_received_request(&ledger, provider, caller, envelope),
                    Ok(())
                );
                assert_eq!(
                    validate_formal_ordinary_invocation_request(
                        &ledger,
                        caller,
                        provider,
                        InvocationRequest {
                            expected_interface_revision: envelope.interface_revision + 1,
                            ..invocation
                        },
                        true,
                        bulk
                    ),
                    Err(KernelStatus::StalePermit)
                );
                for absent in [&normal, &missing] {
                    assert!(
                        validate_formal_ordinary_invoke_start_request(absent, 3, request).is_err()
                    );
                    assert!(validate_formal_ordinary_invocation_request(
                        absent, 3, provider, invocation, true, bulk
                    )
                    .is_err());
                }
            }
        }
    }

    #[test]
    fn formal_entropy_wait_many_pair_is_exact_and_keeps_observations() {
        let invocation = RawHandle::new(7, 1, HandleType::Invocation).unwrap();
        let specs = [
            shared::kernel_abi::WaitSpec {
                target: invocation,
                interests: INVOCATION_TERMINAL,
                flags: 0,
                expected: 9,
                user_key: 0x51,
            },
            shared::kernel_abi::WaitSpec {
                target: shared::system_boot::entropy_random_provider_handle(),
                interests: ENDPOINT_REQUEST_AVAILABLE,
                flags: 0,
                expected: 12,
                user_key: 0x52,
            },
        ];
        assert_eq!(
            validate_formal_entropy_wait_many_specs(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_ENTROPY_ROOT_INDEX,
                specs,
            ),
            Ok(invocation)
        );
        assert_eq!(
            validate_formal_entropy_wait_many_specs(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
                specs,
            ),
            Err(KernelStatus::OperationDenied)
        );
        for malformed in [
            [specs[1], specs[0]],
            [
                shared::kernel_abi::WaitSpec {
                    interests: 0,
                    ..specs[0]
                },
                specs[1],
            ],
            [
                specs[0],
                shared::kernel_abi::WaitSpec {
                    target: shared::system_boot::rng_driver_source_endpoint_handle(),
                    ..specs[1]
                },
            ],
        ] {
            assert_eq!(
                validate_formal_entropy_wait_many_specs(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    shared::system_boot::C3_ENTROPY_ROOT_INDEX,
                    malformed,
                ),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }

    #[test]
    fn formal_ordinary_device_wait_request_is_exact_driver_waitone() {
        let block = shared::system_boot::block_driver_device_handle();
        let pending = device_wait_one_request(
            block,
            DEVICE_READY_INTERRUPT_PENDING,
            7,
            Deadline::new(100, 1),
        );
        assert_eq!(
            validate_formal_ordinary_device_wait_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                pending,
            ),
            Ok((block, DEVICE_READY_INTERRUPT_PENDING))
        );
        for interests in [
            DEVICE_READY_TERMINAL,
            DEVICE_READY_INTERRUPT_PENDING | DEVICE_READY_TERMINAL,
        ] {
            assert_eq!(
                validate_formal_ordinary_device_wait_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                    device_wait_one_request(block, interests, 0, Deadline::new(100, 1)),
                ),
                Ok((block, interests))
            );
        }
        for root in [
            shared::system_boot::C3_PM_ROOT_INDEX,
            shared::system_boot::C3_MM_ROOT_INDEX,
            shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
            shared::system_boot::C3_ENTROPY_ROOT_INDEX,
        ] {
            assert_eq!(
                validate_formal_ordinary_device_wait_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    root,
                    pending
                ),
                Err(KernelStatus::OperationDenied)
            );
        }
        assert_eq!(
            validate_formal_ordinary_device_wait_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                device_wait_one_request(
                    RawHandle::new(4, 1, HandleType::Device).unwrap(),
                    DEVICE_READY_TERMINAL,
                    0,
                    Deadline::new(100, 1),
                ),
            ),
            Err(KernelStatus::OperationDenied)
        );
        for interests in [0, DEVICE_READY_MASK << 1, DEVICE_READY_MASK | (1 << 31)] {
            assert_eq!(
                validate_formal_ordinary_device_wait_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                    device_wait_one_request(block, interests, 0, Deadline::new(100, 1)),
                ),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        let malformed = WaitControlRequest {
            control: WaitControlWord::new(WaitOperation::WaitMany, 1).unwrap(),
            ..pending
        };
        assert_eq!(
            validate_formal_ordinary_device_wait_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                malformed,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            validate_formal_ordinary_device_wait_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                WaitControlRequest {
                    deadline: AbsoluteDeadline {
                        reserved: 1,
                        ..pending.deadline
                    },
                    ..pending
                },
            ),
            Err(KernelStatus::InvalidDescriptor)
        );

        assert_eq!(
            validate_formal_object_wait_deadline(Deadline::new(10, 1), pending),
            Ok(Deadline::new(100, 1))
        );
        for ticks in [10, 9] {
            assert_eq!(
                validate_formal_object_wait_deadline(
                    Deadline::new(10, 1),
                    WaitControlRequest {
                        deadline: AbsoluteDeadline::new(ticks, 1),
                        ..pending
                    },
                ),
                Err(KernelStatus::DeadlineExceeded)
            );
        }
        assert_eq!(
            validate_formal_object_wait_deadline(
                Deadline::new(10, 1),
                WaitControlRequest {
                    deadline: AbsoluteDeadline::new(9, 2),
                    ..pending
                },
            ),
            Err(KernelStatus::ClockEpochMismatch)
        );
    }

    #[test]
    fn formal_ordinary_device_wait_authority_rebinds_class_identity_table_and_revocation() {
        let block_root = shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX;
        let fixture = device_wait_fixture(DeviceClass::Block, DEVICE_CONTROL);
        let deadline = Deadline::new(100, 1);
        assert_eq!(
            fixture.raw,
            shared::system_boot::block_driver_device_handle()
        );
        assert_eq!(
            resolve_formal_ordinary_device_wait_authority(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                block_root,
                fixture.start,
                &fixture.table,
                &fixture.objects,
                fixture.raw,
                DEVICE_READY_INTERRUPT_PENDING,
                deadline,
            ),
            Ok(FormalOrdinaryDeviceWaitAuthority {
                capability: *fixture
                    .table
                    .resolve(fixture.raw, HandleType::Device, Rights::NONE)
                    .unwrap(),
                device: fixture.device,
                revocation: fixture.revocation,
                binding: fixture.objects.devices().binding(fixture.device).unwrap(),
                source: fixture.source,
            })
        );
        assert_eq!(
            resolve_formal_ordinary_device_wait_authority(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
                fixture.start,
                &fixture.table,
                &fixture.objects,
                fixture.raw,
                DEVICE_READY_INTERRUPT_PENDING,
                deadline,
            ),
            Err(KernelStatus::StalePermit)
        );

        let binding = fixture.objects.devices().binding(fixture.device).unwrap();
        for drifted in [
            DeviceBinding {
                class: DeviceClass::Entropy,
                ..binding
            },
            DeviceBinding {
                driver: object(HandleType::Process, fixture.start.process.slot + 1),
                ..binding
            },
            DeviceBinding {
                driver_lifecycle_epoch: LifecycleEpoch::new(
                    fixture.start.lifecycle_epoch.raw() + 1,
                )
                .unwrap(),
                ..binding
            },
            DeviceBinding {
                workspace: WorkspaceId::new(fixture.start.context.workspace.workspace.raw() + 1)
                    .unwrap(),
                ..binding
            },
            DeviceBinding {
                address_space: AddressSpaceId::new(
                    fixture.start.address_space.slot + 1,
                    fixture.start.address_space.generation,
                )
                .unwrap(),
                ..binding
            },
        ] {
            assert_eq!(
                validate_formal_ordinary_device_binding(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    block_root,
                    fixture.start,
                    drifted
                ),
                Err(KernelStatus::StalePermit)
            );
        }

        let stale_grant = device_wait_fixture_with_grant_revocation(
            DeviceClass::Block,
            DEVICE_CONTROL,
            RevocationStamp::new(0xD0, 2),
        );
        assert_eq!(
            resolve_formal_ordinary_device_wait_authority(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                block_root,
                stale_grant.start,
                &stale_grant.table,
                &stale_grant.objects,
                stale_grant.raw,
                DEVICE_READY_INTERRUPT_PENDING,
                deadline,
            ),
            Err(KernelStatus::OperationDenied)
        );

        let mut duplicate = device_wait_fixture(DeviceClass::Block, DEVICE_CONTROL);
        let before = duplicate.table.snapshot_id();
        duplicate
            .table
            .issue(
                duplicate.device,
                small_grant(DEVICE_CONTROL, deadline, duplicate.revocation),
            )
            .unwrap();
        assert_ne!(duplicate.table.snapshot_id(), before);
        assert_eq!(
            resolve_formal_ordinary_device_wait_authority(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                block_root,
                duplicate.start,
                &duplicate.table,
                &duplicate.objects,
                duplicate.raw,
                DEVICE_READY_INTERRUPT_PENDING,
                deadline,
            ),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn formal_ordinary_device_wait_commit_preserves_wait_core_semantics_and_rights() {
        let block = shared::system_boot::block_driver_device_handle();
        let now = Deadline::new(10, 1);
        let deadline = Deadline::new(100, 1);

        for interests in [
            DEVICE_READY_INTERRUPT_PENDING,
            DEVICE_READY_TERMINAL,
            DEVICE_READY_INTERRUPT_PENDING | DEVICE_READY_TERMINAL,
        ] {
            let mut fixture = device_wait_fixture(DeviceClass::Block, DEVICE_CONTROL);
            fixture
                .waits
                .publish_readiness(fixture.source, interests)
                .unwrap();
            assert!(matches!(
                commit_formal_object_wait(
                    &fixture.table,
                    &fixture.objects,
                    &mut fixture.waits,
                    fixture.thread,
                    device_wait_one_request(block, interests, 1, deadline),
                    now,
                    None,
                    None,
                ),
                Ok(FormalOrdinaryWaitCommit::Immediate(TrapResultWords {
                    words: [status, _, 1, observation],
                })) if status == KernelStatus::Success as u64
                    && observation == pack_wait_observation(0, interests)
            ));
            assert_eq!(fixture.waits.registration_count(), 0);
        }

        let mut blocked = device_wait_fixture(DeviceClass::Block, DEVICE_CONTROL);
        let wait = match commit_formal_object_wait(
            &blocked.table,
            &blocked.objects,
            &mut blocked.waits,
            blocked.thread,
            device_wait_one_request(block, DEVICE_READY_INTERRUPT_PENDING, 0, deadline),
            now,
            None,
            None,
        )
        .unwrap()
        {
            FormalOrdinaryWaitCommit::Waiting { wait, .. } => wait,
            FormalOrdinaryWaitCommit::Immediate(result) => {
                panic!("zero-readiness exact-current wait must block: {result:?}")
            }
        };
        assert_eq!(blocked.waits.registration_count(), 1);
        assert_eq!(
            blocked
                .waits
                .publish_readiness(blocked.source, DEVICE_READY_INTERRUPT_PENDING)
                .unwrap()
                .as_slice(),
            &[wait]
        );
        let result = blocked.waits.take_result(wait).unwrap();
        assert_eq!(result.readiness_sequence, 1);
        assert_eq!(result.readiness, DEVICE_READY_INTERRUPT_PENDING);

        for expected in [0, 99] {
            let mut changed = device_wait_fixture(DeviceClass::Block, DEVICE_CONTROL);
            changed.waits.publish_readiness(changed.source, 0).unwrap();
            assert!(matches!(
                commit_formal_object_wait(
                    &changed.table,
                    &changed.objects,
                    &mut changed.waits,
                    changed.thread,
                    device_wait_one_request(block, DEVICE_READY_TERMINAL, expected, deadline),
                    now,
                    None,
                    None,
                ),
                Ok(FormalOrdinaryWaitCommit::Immediate(TrapResultWords {
                    words: [status, _, 1, observation],
                })) if status == KernelStatus::Success as u64
                    && observation == pack_wait_observation(0, 0)
            ));
            assert_eq!(changed.waits.registration_count(), 0);
        }

        for timed_deadline in [Deadline::new(10, 1), Deadline::new(9, 1)] {
            let mut timed = device_wait_fixture(DeviceClass::Block, DEVICE_CONTROL);
            assert!(matches!(
                commit_formal_object_wait(
                    &timed.table,
                    &timed.objects,
                    &mut timed.waits,
                    timed.thread,
                    device_wait_one_request(
                        block,
                        DEVICE_READY_INTERRUPT_PENDING,
                        0,
                        timed_deadline,
                    ),
                    now,
                    None,
                    None,
                ),
                Ok(FormalOrdinaryWaitCommit::Immediate(TrapResultWords {
                    words: [status, 0, 0, 0],
                })) if status == KernelStatus::DeadlineExceeded as u64
            ));
            assert_eq!(timed.waits.registration_count(), 0);
        }

        for (rights, interests) in [
            (Rights::NONE, DEVICE_READY_TERMINAL),
            (Rights::NONE, DEVICE_READY_INTERRUPT_PENDING),
            (
                Rights::from_bits(shared::device_gateway::DEVICE_RIGHT_MAP_MMIO),
                DEVICE_READY_INTERRUPT_PENDING | DEVICE_READY_TERMINAL,
            ),
        ] {
            let denied = device_wait_fixture(DeviceClass::Block, rights);
            assert_eq!(
                resolve_formal_ordinary_device_wait_authority(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                    denied.start,
                    &denied.table,
                    &denied.objects,
                    denied.raw,
                    interests,
                    deadline,
                ),
                Err(KernelStatus::OperationDenied)
            );
            assert_eq!(denied.waits.registration_count(), 0);
        }
    }

    #[test]
    fn formal_ordinary_invocation_take_result_request_is_exact_receive_on_allowed_roots() {
        let target = RawHandle::new(8, 2, HandleType::Invocation).unwrap();
        let request = take_result_request(
            target,
            shared::kernel_abi::INVOCATION_OPERATION_TAKE_RESULT,
            InvokeMode::Receive,
            2,
            0,
            RawHandle::INVALID,
            AbsoluteDeadline::new(0, 0),
            0x4000,
            INVOCATION_RESULT_ENVELOPE_HEADER_BYTES as u64,
        );
        for root in [
            shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
            shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
            shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
            shared::system_boot::C3_ENTROPY_ROOT_INDEX,
        ] {
            assert_eq!(
                validate_formal_ordinary_invocation_take_result_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    root,
                    request
                ),
                Ok((target, 0x4000, INVOCATION_RESULT_ENVELOPE_HEADER_BYTES))
            );
        }
        for root in [
            shared::system_boot::C3_PM_ROOT_INDEX,
            shared::system_boot::C3_MM_ROOT_INDEX,
        ] {
            assert_eq!(
                validate_formal_ordinary_invocation_take_result_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    root,
                    request
                ),
                Err(KernelStatus::OperationDenied)
            );
        }
        assert_eq!(
            validate_formal_ordinary_invocation_take_result_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                take_result_request(
                    target,
                    shared::kernel_abi::CLOCK_OPERATION_NOW,
                    InvokeMode::Receive,
                    2,
                    0,
                    RawHandle::INVALID,
                    AbsoluteDeadline::new(0, 0),
                    0x4000,
                    INVOCATION_RESULT_ENVELOPE_HEADER_BYTES as u64,
                )
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(
            validate_formal_ordinary_invocation_take_result_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                take_result_request(
                    target,
                    shared::kernel_abi::INVOCATION_OPERATION_TAKE_RESULT,
                    InvokeMode::Blocking,
                    2,
                    0,
                    RawHandle::INVALID,
                    AbsoluteDeadline::new(0, 0),
                    0x4000,
                    INVOCATION_RESULT_ENVELOPE_HEADER_BYTES as u64,
                )
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        for invalid in [
            take_result_request(
                target,
                shared::kernel_abi::INVOCATION_OPERATION_TAKE_RESULT,
                InvokeMode::Receive,
                1,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(0, 0),
                0x4000,
                INVOCATION_RESULT_ENVELOPE_HEADER_BYTES as u64,
            ),
            take_result_request(
                target,
                shared::kernel_abi::INVOCATION_OPERATION_TAKE_RESULT,
                InvokeMode::Receive,
                2,
                1,
                RawHandle::INVALID,
                AbsoluteDeadline::new(0, 0),
                0x4000,
                INVOCATION_RESULT_ENVELOPE_HEADER_BYTES as u64,
            ),
            take_result_request(
                target,
                shared::kernel_abi::INVOCATION_OPERATION_TAKE_RESULT,
                InvokeMode::Receive,
                2,
                0,
                RawHandle::new(1, 1, HandleType::Process).unwrap(),
                AbsoluteDeadline::new(0, 0),
                0x4000,
                INVOCATION_RESULT_ENVELOPE_HEADER_BYTES as u64,
            ),
            take_result_request(
                target,
                shared::kernel_abi::INVOCATION_OPERATION_TAKE_RESULT,
                InvokeMode::Receive,
                2,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(1, 0),
                0x4000,
                INVOCATION_RESULT_ENVELOPE_HEADER_BYTES as u64,
            ),
            take_result_request(
                target,
                shared::kernel_abi::INVOCATION_OPERATION_TAKE_RESULT,
                InvokeMode::Receive,
                2,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(0, 0),
                0,
                INVOCATION_RESULT_ENVELOPE_HEADER_BYTES as u64,
            ),
            take_result_request(
                target,
                shared::kernel_abi::INVOCATION_OPERATION_TAKE_RESULT,
                InvokeMode::Receive,
                2,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(0, 0),
                0x4000,
                (INVOCATION_RESULT_ENVELOPE_HEADER_BYTES - 1) as u64,
            ),
            take_result_request(
                target,
                shared::kernel_abi::INVOCATION_OPERATION_TAKE_RESULT,
                InvokeMode::Receive,
                2,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(0, 0),
                0x4000,
                (INVOCATION_RESULT_ENVELOPE_MAX_BYTES + 1) as u64,
            ),
            take_result_request(
                target,
                shared::kernel_abi::INVOCATION_OPERATION_TAKE_RESULT,
                InvokeMode::Receive,
                2,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(0, 0),
                u64::MAX - INVOCATION_RESULT_ENVELOPE_HEADER_BYTES as u64 + 1,
                INVOCATION_RESULT_ENVELOPE_HEADER_BYTES as u64,
            ),
        ] {
            assert_eq!(
                validate_formal_ordinary_invocation_take_result_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                    invalid
                ),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }

    #[test]
    fn formal_ordinary_invocation_cancel_request_is_exact_canonical_wire() {
        let target = RawHandle::new(9, 3, HandleType::Invocation).unwrap();
        let canonical = close_request(
            target,
            shared::kernel_abi::INVOCATION_OPERATION_CANCEL,
            InvokeMode::Blocking,
            0,
            0,
            RawHandle::INVALID,
            AbsoluteDeadline::new(0, 0),
            [0, 0],
        );
        for root in [
            shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
            shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
            shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
            shared::system_boot::C3_ENTROPY_ROOT_INDEX,
        ] {
            assert_eq!(
                validate_formal_ordinary_invocation_cancel_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    root,
                    canonical
                ),
                Ok(target)
            );
        }
        for root in [
            shared::system_boot::C3_PM_ROOT_INDEX,
            shared::system_boot::C3_MM_ROOT_INDEX,
        ] {
            assert_eq!(
                validate_formal_ordinary_invocation_cancel_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    root,
                    canonical
                ),
                Err(KernelStatus::OperationDenied)
            );
        }
        assert_eq!(
            validate_formal_ordinary_invocation_cancel_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                close_request(
                    target,
                    shared::kernel_abi::META_OPERATION_CLOSE,
                    InvokeMode::Blocking,
                    0,
                    0,
                    RawHandle::INVALID,
                    AbsoluteDeadline::new(0, 0),
                    [0, 0],
                )
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        for invalid in [
            close_request(
                target,
                shared::kernel_abi::INVOCATION_OPERATION_CANCEL,
                InvokeMode::Receive,
                0,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(0, 0),
                [0, 0],
            ),
            close_request(
                target,
                shared::kernel_abi::INVOCATION_OPERATION_CANCEL,
                InvokeMode::Blocking,
                1,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(0, 0),
                [1, 0],
            ),
            close_request(
                target,
                shared::kernel_abi::INVOCATION_OPERATION_CANCEL,
                InvokeMode::Blocking,
                0,
                1,
                RawHandle::INVALID,
                AbsoluteDeadline::new(0, 0),
                [0, 0],
            ),
            close_request(
                target,
                shared::kernel_abi::INVOCATION_OPERATION_CANCEL,
                InvokeMode::Blocking,
                0,
                0,
                RawHandle::new(1, 1, HandleType::Process).unwrap(),
                AbsoluteDeadline::new(0, 0),
                [0, 0],
            ),
            close_request(
                target,
                shared::kernel_abi::INVOCATION_OPERATION_CANCEL,
                InvokeMode::Blocking,
                0,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(1, 0),
                [0, 0],
            ),
            close_request(
                target,
                shared::kernel_abi::INVOCATION_OPERATION_CANCEL,
                InvokeMode::Blocking,
                0,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(0, 0),
                [0, 1],
            ),
        ] {
            assert_eq!(
                validate_formal_ordinary_invocation_cancel_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                    invalid
                ),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }

    #[test]
    fn formal_ordinary_invocation_close_request_is_exact_meta_close_on_allowed_roots() {
        let target = RawHandle::new(9, 3, HandleType::Invocation).unwrap();
        let request = close_request(
            target,
            shared::kernel_abi::META_OPERATION_CLOSE,
            InvokeMode::Blocking,
            0,
            0,
            RawHandle::INVALID,
            AbsoluteDeadline::new(0, 0),
            [0, 0],
        );
        for root in [
            shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
            shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
            shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
            shared::system_boot::C3_ENTROPY_ROOT_INDEX,
        ] {
            assert_eq!(
                validate_formal_ordinary_invocation_close_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    root,
                    request
                ),
                Ok(target)
            );
        }
        for root in [
            shared::system_boot::C3_PM_ROOT_INDEX,
            shared::system_boot::C3_MM_ROOT_INDEX,
        ] {
            assert_eq!(
                validate_formal_ordinary_invocation_close_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    root,
                    request
                ),
                Err(KernelStatus::OperationDenied)
            );
        }
        assert_eq!(
            validate_formal_ordinary_invocation_close_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                close_request(
                    target,
                    shared::kernel_abi::CLOCK_OPERATION_NOW,
                    InvokeMode::Blocking,
                    0,
                    0,
                    RawHandle::INVALID,
                    AbsoluteDeadline::new(0, 0),
                    [0, 0],
                )
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        for invalid in [
            close_request(
                RawHandle::new(1, 1, HandleType::Buffer).unwrap(),
                shared::kernel_abi::META_OPERATION_CLOSE,
                InvokeMode::Blocking,
                0,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(0, 0),
                [0, 0],
            ),
            close_request(
                target,
                shared::kernel_abi::META_OPERATION_CLOSE,
                InvokeMode::Receive,
                0,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(0, 0),
                [0, 0],
            ),
            close_request(
                target,
                shared::kernel_abi::META_OPERATION_CLOSE,
                InvokeMode::Blocking,
                1,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(0, 0),
                [0, 0],
            ),
            close_request(
                target,
                shared::kernel_abi::META_OPERATION_CLOSE,
                InvokeMode::Blocking,
                0,
                1,
                RawHandle::INVALID,
                AbsoluteDeadline::new(0, 0),
                [0, 0],
            ),
            close_request(
                target,
                shared::kernel_abi::META_OPERATION_CLOSE,
                InvokeMode::Blocking,
                0,
                0,
                RawHandle::new(1, 1, HandleType::Process).unwrap(),
                AbsoluteDeadline::new(0, 0),
                [0, 0],
            ),
            close_request(
                target,
                shared::kernel_abi::META_OPERATION_CLOSE,
                InvokeMode::Blocking,
                0,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(1, 0),
                [0, 0],
            ),
            close_request(
                target,
                shared::kernel_abi::META_OPERATION_CLOSE,
                InvokeMode::Blocking,
                0,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(0, 0),
                [1, 0],
            ),
        ] {
            assert_eq!(
                validate_formal_ordinary_invocation_close_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                    invalid
                ),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }

    #[test]
    fn formal_active_provider_receive_request_uses_the_exact_provider_endpoint() {
        let target = shared::system_boot::mm_system_memory_endpoint_handle();
        let request = active_mm_receive_request(
            target,
            ENDPOINT_OPERATION_RECEIVE,
            InvokeMode::Receive,
            2,
            0,
            RawHandle::INVALID,
            AbsoluteDeadline::new(100, 7),
            0x5000,
            RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES as u64,
        );
        assert_eq!(
            validate_formal_active_provider_receive_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_MM_ROOT_INDEX,
                request
            ),
            Ok((0x5000, RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES))
        );
        let block_request = CapInvokeRequest {
            target: shared::system_boot::block_driver_service_endpoint_handle(),
            ..request
        };
        assert_eq!(
            validate_formal_active_provider_receive_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                block_request
            ),
            Ok((0x5000, RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES))
        );
        let rng_request = CapInvokeRequest {
            target: shared::system_boot::rng_driver_source_endpoint_handle(),
            ..request
        };
        assert_eq!(
            validate_formal_active_provider_receive_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
                rng_request
            ),
            Ok((0x5000, RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES))
        );
        assert_eq!(
            validate_formal_active_provider_receive_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                request
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(
            validate_formal_active_provider_receive_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_MM_ROOT_INDEX,
                block_request
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(
            validate_formal_active_provider_receive_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
                block_request
            ),
            if cfg!(feature = "c4-memory-import") {
                // Provider-local handles may have identical bits in distinct root tables.
                Ok((0x5000, RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES))
            } else {
                Err(KernelStatus::OperationDenied)
            }
        );
        for invalid in [
            active_mm_receive_request(
                target,
                shared::kernel_abi::CLOCK_OPERATION_NOW,
                InvokeMode::Receive,
                2,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(100, 7),
                0x5000,
                RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES as u64,
            ),
            active_mm_receive_request(
                target,
                ENDPOINT_OPERATION_RECEIVE,
                InvokeMode::Blocking,
                2,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(100, 7),
                0x5000,
                RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES as u64,
            ),
            active_mm_receive_request(
                target,
                ENDPOINT_OPERATION_RECEIVE,
                InvokeMode::Receive,
                1,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(100, 7),
                0x5000,
                RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES as u64,
            ),
            active_mm_receive_request(
                target,
                ENDPOINT_OPERATION_RECEIVE,
                InvokeMode::Receive,
                2,
                1,
                RawHandle::INVALID,
                AbsoluteDeadline::new(100, 7),
                0x5000,
                RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES as u64,
            ),
            active_mm_receive_request(
                target,
                ENDPOINT_OPERATION_RECEIVE,
                InvokeMode::Receive,
                2,
                0,
                RawHandle::new(1, 1, HandleType::Process).unwrap(),
                AbsoluteDeadline::new(100, 7),
                0x5000,
                RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES as u64,
            ),
            active_mm_receive_request(
                target,
                ENDPOINT_OPERATION_RECEIVE,
                InvokeMode::Receive,
                2,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(0, 7),
                0x5000,
                RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES as u64,
            ),
            active_mm_receive_request(
                target,
                ENDPOINT_OPERATION_RECEIVE,
                InvokeMode::Receive,
                2,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(100, 0),
                0x5000,
                RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES as u64,
            ),
            active_mm_receive_request(
                target,
                ENDPOINT_OPERATION_RECEIVE,
                InvokeMode::Receive,
                2,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(100, 7),
                0,
                RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES as u64,
            ),
            active_mm_receive_request(
                target,
                ENDPOINT_OPERATION_RECEIVE,
                InvokeMode::Receive,
                2,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(100, 7),
                0x5000,
                (RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES - 1) as u64,
            ),
        ] {
            assert!(matches!(
                validate_formal_active_provider_receive_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    shared::system_boot::C3_MM_ROOT_INDEX,
                    invalid
                ),
                Err(KernelStatus::UnsupportedOperation | KernelStatus::InvalidDescriptor)
            ));
        }
    }

    #[cfg(feature = "c4-memory-import")]
    fn assert_m1_assembler_mm_contract_for_topology(system: bool) {
        use shared::{memory_service::*, system_boot::*};
        let ledger = crate::boot_generation_ledger::runtime_role_fixture_for_test(Some(system));
        let root = if system { 8 } else { 3 };
        let clients = m1_mm_client_contract(system);
        let row = clients[root as usize];
        let contract = formal_ordinary_root_mm_client_contract(&ledger, root).unwrap();
        assert_eq!(contract, row);
        assert_eq!(
            contract.root_role_id,
            ledger.runtime_root_role(root).unwrap().raw()
        );
        assert_eq!(
            contract.endpoint,
            Some(assembler_initial_handles()[ASSEMBLER_MEMORY_CLIENT_SLOT as usize])
        );
        assert_eq!(
            formal_ordinary_root_memory_endpoint_handle(&ledger, root),
            contract.endpoint
        );
        assert_eq!(formal_ordinary_driver_dma_profile_key(&ledger, root), None);
        for operation in 4..=8 {
            assert!(formal_ordinary_root_allows_memory_operation(
                &ledger,
                root,
                shared::kernel_abi::OperationId(operation)
            ));
        }
        for operation in [
            MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
            MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
        ] {
            assert!(!formal_ordinary_root_allows_memory_operation(
                &ledger, root, operation
            ));
            let start = ordinary_mm_start_request(
                contract.endpoint.unwrap(),
                operation,
                InvokeMode::Start,
                0,
                RawHandle::INVALID,
                17,
                if operation == MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT {
                    MmDeviceLayoutSpec::new(1, 12, false).unwrap().to_word()
                } else {
                    BLOCK_DRIVER_DMA_PROFILE_KEY.raw()
                },
            );
            assert_eq!(
                validate_formal_ordinary_invoke_start_request(&ledger, root, start),
                Err(KernelStatus::UnsupportedOperation)
            );
        }

        let request_id = MmSystemMemoryRequestId::new(17).unwrap();
        let reservation = VirtualLayoutReservationId::new(2, 3).unwrap();
        let range = MmAnonymousPageRange::new(0, 16).unwrap();
        let wires = [
            MmSystemMemoryRequest::AcquireBulkBufferWindow {
                request: request_id,
                profile_key: shared::kernel_abi::BulkBufferProfileKey::new(1).unwrap(),
            },
            MmSystemMemoryRequest::ReserveAnonymous {
                request: request_id,
                spec: MmAnonymousReservationSpec::new(16, 16).unwrap(),
            },
            MmSystemMemoryRequest::CommitAnonymous {
                request: request_id,
                reservation,
                range,
            },
            MmSystemMemoryRequest::DecommitAnonymous {
                request: request_id,
                reservation,
                range,
            },
            MmSystemMemoryRequest::ReleaseAnonymous {
                request: request_id,
                reservation,
            },
        ];
        let (_, caller, identity) = sealed_boot_root_identity_fixture(
            BootGenerationId::new(7).unwrap(),
            RootRoleId::new(row.root_role_id).unwrap(),
        );
        assert_eq!(
            validate_formal_received_boot_root_identity(
                &ledger,
                identity,
                caller.process,
                caller,
                BootGenerationId::new(7).unwrap(),
                root,
            ),
            Ok(())
        );
        let missing = BootGenerationLedger::new();
        assert_eq!(
            formal_ordinary_root_mm_client_contract(&missing, root),
            None
        );
        assert_eq!(
            formal_ordinary_root_memory_endpoint_handle(&missing, root),
            None
        );
        assert_eq!(
            formal_ordinary_invoke_client_handle(&missing, root, C3_MM_ROOT_INDEX),
            None
        );
        assert!(!formal_ordinary_root_allows_memory_operation(
            &missing,
            root,
            MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW
        ));
        if system {
            assert_eq!(
                formal_ordinary_driver_dma_profile_key(&ledger, C3_BLOCK_DRIVER_ROOT_INDEX),
                Some(BLOCK_DRIVER_DMA_PROFILE_KEY)
            );
            assert_eq!(
                formal_ordinary_driver_dma_profile_key(&ledger, C3_RNG_DRIVER_ROOT_INDEX),
                Some(RNG_DRIVER_DMA_PROFILE_KEY)
            );
        }
        for wire in wires {
            let descriptor_count = wire.descriptor_word_count() as u8;
            let start = ordinary_mm_start_request(
                contract.endpoint.unwrap(),
                wire.operation(),
                InvokeMode::Start,
                0,
                if descriptor_count == 0 {
                    RawHandle::INVALID
                } else {
                    RawHandle::new(9, 1, HandleType::Buffer).unwrap()
                },
                wire.inline_words()[0],
                wire.inline_words()[1],
            );
            assert_eq!(
                validate_formal_ordinary_invoke_start_request(&ledger, root, start),
                Ok((contract.endpoint.unwrap(), C3_MM_ROOT_INDEX))
            );
            let mut invoke = InvocationRequest {
                expected_interface_revision: MM_SYSTEM_MEMORY_INTERFACE_REVISION,
                operation: wire.operation(),
                inline_count: 2,
                inline: wire.inline_words(),
                descriptor_word_count: descriptor_count,
                descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize],
                attachment_count: 0,
            };
            invoke.descriptor_words[..descriptor_count as usize]
                .copy_from_slice(&wire.descriptor_words()[..descriptor_count as usize]);
            assert_eq!(
                validate_formal_ordinary_invocation_request(
                    &ledger,
                    root,
                    C3_MM_ROOT_INDEX,
                    invoke,
                    true,
                    BulkTerminalDisposition::NoBulk
                ),
                Ok(())
            );
            assert_eq!(
                formal_decode_live_mm_request(invoke, caller, object(HandleType::Endpoint, 1), 1),
                Ok(wire)
            );
            let received = ReceivedInvocationEnvelope {
                expects_reply: true,
                delegated: false,
                interface_revision: MM_SYSTEM_MEMORY_INTERFACE_REVISION,
                operation: invoke.operation,
                inline_count: 2,
                descriptor_word_count: descriptor_count,
                attachment_count: 0,
                delegation_depth: 0,
                deadline: start.deadline,
                call_slot: 1,
                call_generation: 1,
                audit_trace_epoch: 1,
                audit_trace_sequence: 1,
                endpoint_slot: 1,
                endpoint_generation: 1,
                endpoint_epoch: 1,
                origin: identity,
                current_sender: identity,
                inline_words: invoke.inline,
                descriptor_words: invoke.descriptor_words,
                attachments: [RawHandle::INVALID;
                    shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize],
            };
            assert_eq!(
                validate_formal_ordinary_mm_received_request(&ledger, root, received),
                Ok(())
            );
            assert_eq!(
                validate_formal_provider_received_request(
                    &ledger,
                    C3_MM_ROOT_INDEX,
                    root,
                    received
                ),
                Ok(())
            );
            assert_eq!(MmSystemMemoryRequest::decode(received), Ok(wire));
        }
        assert_eq!(
            validate_formal_active_provider_receive_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                C3_MM_ROOT_INDEX,
                active_mm_receive_request(
                    mm_system_memory_endpoint_handle(),
                    ENDPOINT_OPERATION_RECEIVE,
                    InvokeMode::Receive,
                    2,
                    0,
                    RawHandle::INVALID,
                    AbsoluteDeadline::new(100, 7),
                    0x5000,
                    RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES as u64
                ),
            ),
            Ok((0x5000, RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES))
        );

        // These lifecycle controls use the same local ledger decision as the request path.
        let invocation = RawHandle::new(9, 3, HandleType::Invocation).unwrap();
        assert_eq!(
            validate_formal_ordinary_invocation_wait_request(
                &ledger,
                root,
                wait_one_request(invocation, 1, Deadline::new(100, 7))
            ),
            Ok(invocation)
        );
        assert!(validate_formal_ordinary_invocation_take_result_request(
            &ledger,
            root,
            close_request(
                invocation,
                shared::kernel_abi::INVOCATION_OPERATION_TAKE_RESULT,
                InvokeMode::Receive,
                2,
                0,
                RawHandle::INVALID,
                AbsoluteDeadline::new(0, 0),
                [0x5000, INVOCATION_RESULT_ENVELOPE_HEADER_BYTES as u64],
            )
        )
        .is_ok());
        assert_eq!(
            validate_formal_ordinary_invocation_cancel_request(
                &ledger,
                root,
                close_request(
                    invocation,
                    shared::kernel_abi::INVOCATION_OPERATION_CANCEL,
                    InvokeMode::Blocking,
                    0,
                    0,
                    RawHandle::INVALID,
                    AbsoluteDeadline::new(0, 0),
                    [0, 0],
                )
            ),
            Ok(invocation)
        );
        assert_eq!(
            validate_formal_ordinary_invocation_close_request(
                &ledger,
                root,
                close_request(
                    invocation,
                    shared::kernel_abi::META_OPERATION_CLOSE,
                    InvokeMode::Blocking,
                    0,
                    0,
                    RawHandle::INVALID,
                    AbsoluteDeadline::new(0, 0),
                    [0, 0],
                )
            ),
            Ok(invocation)
        );

        let single_kernel_source =
            crate::boot_generation_ledger::runtime_role_fixture_for_test(None);
        assert_ne!(
            formal_ordinary_root_mm_client_contract(&single_kernel_source, root),
            Some(row)
        );
        let foreign = crate::boot_generation_ledger::runtime_role_fixture_for_test(Some(!system));
        assert_ne!(
            formal_ordinary_root_mm_client_contract(&foreign, root),
            Some(row)
        );
        assert!(validate_formal_received_boot_root_identity(
            &foreign,
            identity,
            caller.process,
            caller,
            BootGenerationId::new(7).unwrap(),
            root
        )
        .is_err());
        assert!(validate_formal_received_boot_root_identity(
            &single_kernel_source,
            identity,
            caller.process,
            caller,
            BootGenerationId::new(7).unwrap(),
            root
        )
        .is_err());
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn m1_system_assembler_mm_consumers_share_local_contract() {
        assert_m1_assembler_mm_contract_for_topology(true);
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn m1_normal_assembler_mm_consumers_share_local_contract() {
        assert_m1_assembler_mm_contract_for_topology(false);
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn formal_heap_consumer_anonymous_requests_preserve_range_and_caller_authority() {
        use shared::memory_service::*;
        use shared::system_boot::*;
        for (root, handles, memory_slot, clock_slot) in [
            (
                PACKAGE_ROOT_INDEX as u32,
                package_initial_handles().to_vec(),
                PACKAGE_MEMORY_CLIENT_SLOT,
                PACKAGE_CLOCK_SLOT,
            ),
            (
                ASSEMBLER_ROOT_INDEX as u32,
                assembler_initial_handles().to_vec(),
                ASSEMBLER_MEMORY_CLIENT_SLOT,
                ASSEMBLER_CLOCK_SLOT,
            ),
        ] {
            let target = handles[memory_slot as usize];
            assert_eq!(
                ProductionRuntimeAuthority::<TestPublication>::formal_ordinary_root_handles(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    root
                ),
                Some((
                    handles[PACKAGE_PROCESS_SELF_SLOT as usize],
                    handles[clock_slot as usize]
                ))
            );
            let reservation = VirtualLayoutReservationId::new(2, 3).unwrap();
            let request_id = MmSystemMemoryRequestId::new(2).unwrap();
            let range = MmAnonymousPageRange::new(0, 16).unwrap();
            let requests = [
                MmSystemMemoryRequest::ReserveAnonymous {
                    request: request_id,
                    spec: MmAnonymousReservationSpec::new(16, 16).unwrap(),
                },
                MmSystemMemoryRequest::CommitAnonymous {
                    request: request_id,
                    reservation,
                    range,
                },
                MmSystemMemoryRequest::DecommitAnonymous {
                    request: request_id,
                    reservation,
                    range,
                },
                MmSystemMemoryRequest::ReleaseAnonymous {
                    request: request_id,
                    reservation,
                },
            ];
            let (_, caller, identity) = sealed_boot_root_identity_fixture(
                BootGenerationId::new(7).unwrap(),
                RootRoleId::new(QEMU_VIRT_M1_ROOT_ROLE_IDS[root as usize]).unwrap(),
            );
            for wire in requests {
                let count = wire.descriptor_word_count() as u8;
                let start = CapInvokeRequest {
                    target,
                    control: shared::kernel_abi::CapInvokeControl::new(
                        wire.operation(),
                        InvokeMode::Start,
                        2,
                        0,
                    )
                    .unwrap(),
                    deadline: AbsoluteDeadline::new(500, 7),
                    inline_words: wire.inline_words(),
                    descriptor: if count == 0 {
                        RawHandle::INVALID
                    } else {
                        RawHandle::new(9, 1, HandleType::Buffer).unwrap()
                    },
                };
                assert_eq!(
                    validate_formal_ordinary_invoke_start_request(
                        &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                        root,
                        start
                    ),
                    Ok((target, C3_MM_ROOT_INDEX))
                );
                let mut request = InvocationRequest {
                    expected_interface_revision: MM_SYSTEM_MEMORY_INTERFACE_REVISION,
                    operation: wire.operation(),
                    inline_count: 2,
                    inline: wire.inline_words(),
                    descriptor_word_count: count,
                    descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize],
                    attachment_count: 0,
                };
                request.descriptor_words[..count as usize]
                    .copy_from_slice(&wire.descriptor_words()[..count as usize]);
                let validate = |request| {
                    validate_formal_ordinary_invocation_request(
                        &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                        root,
                        C3_MM_ROOT_INDEX,
                        request,
                        true,
                        BulkTerminalDisposition::NoBulk,
                    )
                };
                assert_eq!(validate(request), Ok(()));
                assert_eq!(
                    formal_decode_live_mm_request(
                        request,
                        caller,
                        object(HandleType::Endpoint, 1),
                        1
                    ),
                    Ok(wire)
                );
                let received = ReceivedInvocationEnvelope {
                    expects_reply: true,
                    delegated: false,
                    interface_revision: MM_SYSTEM_MEMORY_INTERFACE_REVISION,
                    operation: request.operation,
                    inline_count: 2,
                    descriptor_word_count: count,
                    attachment_count: 0,
                    delegation_depth: 0,
                    deadline: start.deadline,
                    call_slot: 1,
                    call_generation: 1,
                    audit_trace_epoch: 1,
                    audit_trace_sequence: 1,
                    endpoint_slot: 1,
                    endpoint_generation: 1,
                    endpoint_epoch: 1,
                    origin: identity,
                    current_sender: identity,
                    inline_words: request.inline,
                    descriptor_words: request.descriptor_words,
                    attachments: [RawHandle::INVALID;
                        shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize],
                };
                assert_eq!(
                    validate_formal_ordinary_mm_received_request(
                        &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                        root,
                        received
                    ),
                    Ok(())
                );
                assert_eq!(MmSystemMemoryRequest::decode(received), Ok(wire));
                for other in [
                    C3_RAW_STORE_ROOT_INDEX,
                    C3_ENTROPY_ROOT_INDEX,
                    IDENTITY_ROOT_INDEX as u32,
                    CREDENTIAL_ROOT_INDEX as u32,
                ] {
                    assert!(!formal_ordinary_root_allows_memory_operation(
                        &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                        other,
                        wire.operation()
                    ));
                    assert!(validate_formal_ordinary_invoke_start_request(
                        &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                        other,
                        start
                    )
                    .is_err());
                }
                for inline in [
                    [0, request.inline[1]],
                    [request.inline[0], 0],
                    [request.inline[0], 1],
                ] {
                    assert!(validate(InvocationRequest { inline, ..request }).is_err());
                }
                assert!(validate(InvocationRequest {
                    attachment_count: 1,
                    ..request
                })
                .is_err());
                if count != 0 {
                    assert!(validate_formal_ordinary_invoke_start_request(
                        &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                        root,
                        CapInvokeRequest {
                            descriptor: RawHandle::INVALID,
                            ..start
                        }
                    )
                    .is_err());
                    assert!(validate(InvocationRequest {
                        descriptor_word_count: 0,
                        descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize],
                        ..request
                    })
                    .is_err());
                    for words in [[0, 0], [u64::MAX, 1], [0, u64::MAX]] {
                        let mut malformed = request;
                        malformed.descriptor_words[..2].copy_from_slice(&words);
                        assert!(validate(malformed).is_err());
                        assert!(validate_formal_ordinary_mm_received_request(
                            &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                            root,
                            ReceivedInvocationEnvelope {
                                descriptor_words: malformed.descriptor_words,
                                ..received
                            }
                        )
                        .is_err());
                    }
                }
                let mut dirty = request;
                dirty.descriptor_words[2] = 1;
                assert!(validate(dirty).is_err());
                assert!(validate_formal_ordinary_mm_received_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    root,
                    ReceivedInvocationEnvelope {
                        descriptor_words: dirty.descriptor_words,
                        ..received
                    }
                )
                .is_err());
            }
        }
    }

    #[cfg(not(feature = "c4-memory-import"))]
    #[test]
    fn formal_c3_does_not_route_package_memory_calls() {
        assert_eq!(
            ProductionRuntimeAuthority::<TestPublication>::formal_ordinary_root_handles(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::PACKAGE_ROOT_INDEX as u32
            ),
            None
        );
        assert_eq!(
            formal_ordinary_root_memory_endpoint_handle(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::PACKAGE_ROOT_INDEX as u32
            ),
            None
        );
        for operation in 5..=8 {
            assert!(!formal_ordinary_root_allows_memory_operation(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::PACKAGE_ROOT_INDEX as u32,
                shared::kernel_abi::OperationId(operation)
            ));
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn formal_package_anonymous_reply_is_scalar_and_operation_canonical() {
        use shared::memory_service::*;
        let reservation = VirtualLayoutReservationId::new(2, 3).unwrap().raw();
        for (operation, inline) in [
            (
                MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS,
                [reservation, 0x8000_0000],
            ),
            (
                MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS,
                [reservation, 0],
            ),
            (
                MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS,
                [reservation, 0],
            ),
            (
                MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS,
                [reservation, 0],
            ),
        ] {
            let reply = FormalActiveMmReplyRequest {
                provider_status: MmSystemMemoryProviderStatus::Success,
                inline,
                descriptor: RawHandle::INVALID,
                attachment_count: 0,
            };
            assert_eq!(
                validate_formal_active_mm_reply_shape(operation, reply, None),
                Ok(())
            );
            for malformed in [
                FormalActiveMmReplyRequest {
                    inline: [0, inline[1]],
                    ..reply
                },
                FormalActiveMmReplyRequest {
                    inline: [reservation, 1],
                    ..reply
                },
                FormalActiveMmReplyRequest {
                    descriptor: RawHandle::new(8, 1, HandleType::Buffer).unwrap(),
                    attachment_count: 1,
                    ..reply
                },
            ] {
                assert!(validate_formal_active_mm_reply_shape(operation, malformed, None).is_err());
            }
            assert!(validate_formal_active_mm_reply_shape(
                operation,
                reply,
                Some(RawHandle::new(8, 1, HandleType::Buffer).unwrap())
            )
            .is_err());
            let failure = FormalActiveMmReplyRequest {
                provider_status: MmSystemMemoryProviderStatus::CapacityExceeded,
                inline: [0, 0],
                ..reply
            };
            assert_eq!(
                validate_formal_active_mm_reply_shape(operation, failure, None),
                Ok(())
            );
            assert!(validate_formal_active_mm_reply_shape(
                operation,
                FormalActiveMmReplyRequest {
                    inline: [reservation, 0],
                    ..failure
                },
                None
            )
            .is_err());
        }
    }

    #[test]
    fn formal_active_mm_reply_request_and_shape_are_canonical_for_op1_op3_and_op4() {
        let target = RawHandle::new(3, 2, HandleType::Reply).unwrap();
        let request = active_mm_reply_request(
            target,
            REPLY_OPERATION_COMMIT,
            InvokeMode::Blocking,
            2,
            0,
            RawHandle::INVALID,
            shared::memory_service::MmSystemMemoryProviderStatus::Success as u64,
            0,
            [0x6000, 0x8000_0000],
        );
        assert_eq!(
            validate_formal_active_mm_reply_request(request),
            Ok((
                target,
                FormalActiveMmReplyRequest {
                    provider_status: shared::memory_service::MmSystemMemoryProviderStatus::Success,
                    inline: [0x6000, 0x8000_0000],
                    descriptor: RawHandle::INVALID,
                    attachment_count: 0,
                }
            ))
        );
        assert_eq!(
            validate_formal_active_mm_reply_shape(
                MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
                FormalActiveMmReplyRequest {
                    provider_status: shared::memory_service::MmSystemMemoryProviderStatus::Success,
                    inline: [
                        VirtualLayoutReservationId::new(2, 3).unwrap().raw(),
                        0x8000_0000
                    ],
                    descriptor: RawHandle::INVALID,
                    attachment_count: 0,
                },
                None,
            ),
            Ok(())
        );
        let bulk_attachment = RawHandle::new(7, 4, HandleType::Buffer).unwrap();
        assert_eq!(
            validate_formal_active_mm_reply_shape(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                FormalActiveMmReplyRequest {
                    provider_status: shared::memory_service::MmSystemMemoryProviderStatus::Success,
                    inline: [0x6000, 0x4000],
                    descriptor: RawHandle::new(8, 1, HandleType::Buffer).unwrap(),
                    attachment_count: 1,
                },
                Some(bulk_attachment),
            ),
            Ok(())
        );
        assert_eq!(
            validate_formal_active_mm_reply_shape(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
                FormalActiveMmReplyRequest {
                    provider_status: shared::memory_service::MmSystemMemoryProviderStatus::Success,
                    inline: [0x8000, 0x2000],
                    descriptor: RawHandle::new(8, 1, HandleType::Buffer).unwrap(),
                    attachment_count: 1,
                },
                Some(bulk_attachment),
            ),
            Ok(())
        );
        assert_eq!(
            validate_formal_active_mm_reply_shape(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                FormalActiveMmReplyRequest {
                    provider_status: shared::memory_service::MmSystemMemoryProviderStatus::Pending,
                    inline: [0, 0],
                    descriptor: RawHandle::INVALID,
                    attachment_count: 0,
                },
                None,
            ),
            Ok(())
        );
        assert_eq!(
            validate_formal_active_mm_reply_request(active_mm_reply_request(
                target,
                ENDPOINT_OPERATION_RECEIVE,
                InvokeMode::Blocking,
                2,
                0,
                RawHandle::INVALID,
                0,
                0,
                [0, 0],
            )),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(
            validate_formal_active_mm_reply_request(active_mm_reply_request(
                target,
                REPLY_OPERATION_COMMIT,
                InvokeMode::Receive,
                2,
                0,
                RawHandle::INVALID,
                0,
                0,
                [0, 0],
            )),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(
            validate_formal_active_mm_reply_request(active_mm_reply_request(
                target,
                REPLY_OPERATION_COMMIT,
                InvokeMode::Blocking,
                1,
                0,
                RawHandle::INVALID,
                0,
                0,
                [0, 0],
            )),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            validate_formal_active_mm_reply_request(active_mm_reply_request(
                target,
                REPLY_OPERATION_COMMIT,
                InvokeMode::Blocking,
                2,
                1,
                RawHandle::INVALID,
                0,
                0,
                [0, 0],
            )),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            validate_formal_active_mm_reply_request(active_mm_reply_request(
                target,
                REPLY_OPERATION_COMMIT,
                InvokeMode::Blocking,
                2,
                1,
                RawHandle::new(1, 1, HandleType::Buffer).unwrap(),
                9,
                0,
                [0, 0],
            )),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            validate_formal_active_mm_reply_request(active_mm_reply_request(
                target,
                REPLY_OPERATION_COMMIT,
                InvokeMode::Blocking,
                2,
                0,
                RawHandle::new(1, 1, HandleType::Process).unwrap(),
                0,
                0,
                [0, 0],
            )),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            validate_formal_active_mm_reply_request(active_mm_reply_request(
                target,
                REPLY_OPERATION_COMMIT,
                InvokeMode::Blocking,
                2,
                0,
                RawHandle::INVALID,
                u64::from(u32::MAX) + 1,
                0,
                [0, 0],
            )),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            validate_formal_active_mm_reply_request(active_mm_reply_request(
                target,
                REPLY_OPERATION_COMMIT,
                InvokeMode::Blocking,
                2,
                0,
                RawHandle::INVALID,
                0,
                1,
                [0, 0],
            )),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            validate_formal_active_mm_reply_request(CapInvokeRequest {
                deadline: AbsoluteDeadline {
                    reserved: 1,
                    ..AbsoluteDeadline::new(0, 0)
                },
                ..active_mm_reply_request(
                    target,
                    REPLY_OPERATION_COMMIT,
                    InvokeMode::Blocking,
                    2,
                    0,
                    RawHandle::INVALID,
                    0,
                    0,
                    [0, 0],
                )
            }),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            validate_formal_active_mm_reply_shape(
                MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
                FormalActiveMmReplyRequest {
                    provider_status: shared::memory_service::MmSystemMemoryProviderStatus::Success,
                    inline: [0x6000, 0x8000],
                    descriptor: RawHandle::new(8, 1, HandleType::Buffer).unwrap(),
                    attachment_count: 1,
                },
                Some(bulk_attachment),
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            validate_formal_active_mm_reply_shape(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                FormalActiveMmReplyRequest {
                    provider_status: shared::memory_service::MmSystemMemoryProviderStatus::Success,
                    inline: [0x6000, 0x4000],
                    descriptor: RawHandle::INVALID,
                    attachment_count: 0,
                },
                None,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            validate_formal_active_mm_reply_shape(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
                FormalActiveMmReplyRequest {
                    provider_status: shared::memory_service::MmSystemMemoryProviderStatus::Pending,
                    inline: [0, 0],
                    descriptor: RawHandle::INVALID,
                    attachment_count: 0,
                },
                None,
            ),
            Ok(())
        );
    }

    #[test]
    fn formal_block_io_reply_is_bound_to_the_received_operation() {
        use shared::block_service::*;
        let target = RawHandle::new(3, 2, HandleType::Reply).unwrap();
        for operation in [
            BLOCK_SERVICE_OPERATION_READ,
            BLOCK_SERVICE_OPERATION_WRITE,
            BLOCK_SERVICE_OPERATION_FLUSH,
        ] {
            for raw_status in 0..=7 {
                let request = active_mm_reply_request(
                    target,
                    REPLY_OPERATION_COMMIT,
                    InvokeMode::Blocking,
                    2,
                    0,
                    RawHandle::INVALID,
                    raw_status,
                    0,
                    [0, 0],
                );
                let status = BlockServiceProviderStatus::from_raw(raw_status as u32).unwrap();
                assert_eq!(
                    validate_formal_block_reply_request(request, operation),
                    Ok((target, status, [0, 0]))
                );
                // Namespace payload cannot be substituted for an I/O completion, even on success.
                assert_eq!(
                    validate_formal_block_reply_request(
                        CapInvokeRequest {
                            inline_words: [65_536, 4096],
                            ..request
                        },
                        operation
                    ),
                    Err(KernelStatus::InvalidDescriptor)
                );
                assert_eq!(
                    validate_formal_block_reply_request(
                        CapInvokeRequest {
                            descriptor: RawHandle::new(8, 1, HandleType::Buffer).unwrap(),
                            ..request
                        },
                        operation
                    ),
                    Err(KernelStatus::InvalidDescriptor)
                );
                assert_eq!(
                    validate_formal_block_reply_request(
                        CapInvokeRequest {
                            deadline: AbsoluteDeadline::new(8, 0),
                            ..request
                        },
                        operation
                    ),
                    Err(KernelStatus::InvalidDescriptor)
                );
            }
        }
        let success = active_mm_reply_request(
            target,
            REPLY_OPERATION_COMMIT,
            InvokeMode::Blocking,
            2,
            0,
            RawHandle::INVALID,
            0,
            0,
            [0, 0],
        );
        assert_eq!(
            validate_formal_block_reply_request(
                success,
                BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            validate_formal_block_reply_request(success, shared::kernel_abi::OperationId(99)),
            Err(KernelStatus::UnsupportedOperation)
        );
    }

    #[test]
    fn formal_entropy_source_reply_is_canonical() {
        use shared::entropy_source::EntropySourceProviderStatus;

        let target = RawHandle::new(3, 2, HandleType::Reply).unwrap();
        let success = active_mm_reply_request(
            target,
            REPLY_OPERATION_COMMIT,
            InvokeMode::Blocking,
            2,
            0,
            RawHandle::INVALID,
            EntropySourceProviderStatus::Success as u64,
            0,
            [7, 2],
        );
        assert_eq!(
            validate_formal_entropy_source_reply_request(success),
            Ok((target, EntropySourceProviderStatus::Success, [7, 2]))
        );
        let unavailable = active_mm_reply_request(
            target,
            REPLY_OPERATION_COMMIT,
            InvokeMode::Blocking,
            2,
            0,
            RawHandle::INVALID,
            EntropySourceProviderStatus::Unavailable as u64,
            0,
            [0, 0],
        );
        assert_eq!(
            validate_formal_entropy_source_reply_request(unavailable),
            Ok((target, EntropySourceProviderStatus::Unavailable, [0, 0]))
        );
        for invalid in [
            CapInvokeRequest {
                inline_words: [0, 2],
                ..success
            },
            CapInvokeRequest {
                inline_words: [7, 0],
                ..success
            },
            CapInvokeRequest {
                inline_words: [7, 2],
                ..unavailable
            },
            CapInvokeRequest {
                inline_words: [7, 0],
                ..unavailable
            },
            CapInvokeRequest {
                deadline: AbsoluteDeadline::new(u64::from(u32::MAX) + 1, 0),
                ..success
            },
        ] {
            assert_eq!(
                validate_formal_entropy_source_reply_request(invalid),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }

    #[test]
    fn formal_block_namespace_reply_request_is_canonical_and_typed() {
        let target = RawHandle::new(3, 2, HandleType::Reply).unwrap();
        let request = |operation,
                       mode,
                       inline_count,
                       attachment_count,
                       descriptor,
                       provider_status,
                       reserved,
                       inline_words| {
            CapInvokeRequest {
                target,
                control: shared::kernel_abi::CapInvokeControl::new(
                    operation,
                    mode,
                    inline_count,
                    attachment_count,
                )
                .unwrap(),
                deadline: AbsoluteDeadline {
                    ticks: provider_status,
                    clock_epoch: 0,
                    reserved,
                },
                inline_words,
                descriptor,
            }
        };

        let success = shared::block_service::BlockNamespaceReply::success(65_536, 4096).unwrap();
        assert_eq!(
            validate_formal_block_namespace_reply_request(request(
                REPLY_OPERATION_COMMIT,
                InvokeMode::Blocking,
                2,
                0,
                RawHandle::INVALID,
                shared::block_service::BlockServiceProviderStatus::Success as u64,
                0,
                [65_536, 4096],
            )),
            Ok((target, success))
        );
        for status in [
            shared::block_service::BlockServiceProviderStatus::InvalidRequest,
            shared::block_service::BlockServiceProviderStatus::NotAuthorized,
            shared::block_service::BlockServiceProviderStatus::QueueExhausted,
            shared::block_service::BlockServiceProviderStatus::DeviceError,
            shared::block_service::BlockServiceProviderStatus::Cancelled,
            shared::block_service::BlockServiceProviderStatus::CompletionUnknown,
            shared::block_service::BlockServiceProviderStatus::Unavailable,
        ] {
            assert_eq!(
                validate_formal_block_namespace_reply_request(request(
                    REPLY_OPERATION_COMMIT,
                    InvokeMode::Blocking,
                    2,
                    0,
                    RawHandle::INVALID,
                    status as u64,
                    0,
                    [0, 0],
                )),
                Ok((
                    target,
                    shared::block_service::BlockNamespaceReply::failure(status).unwrap(),
                ))
            );
        }

        for malformed in [
            request(
                REPLY_OPERATION_COMMIT,
                InvokeMode::Blocking,
                2,
                0,
                RawHandle::INVALID,
                0,
                0,
                [0, 4096],
            ),
            request(
                REPLY_OPERATION_COMMIT,
                InvokeMode::Blocking,
                2,
                0,
                RawHandle::INVALID,
                0,
                0,
                [65_536, 256],
            ),
            request(
                REPLY_OPERATION_COMMIT,
                InvokeMode::Blocking,
                2,
                0,
                RawHandle::INVALID,
                0,
                0,
                [65_536, u32::MAX as u64 + 1],
            ),
            request(
                REPLY_OPERATION_COMMIT,
                InvokeMode::Blocking,
                2,
                0,
                RawHandle::INVALID,
                1,
                0,
                [1, 0],
            ),
            request(
                REPLY_OPERATION_COMMIT,
                InvokeMode::Blocking,
                2,
                0,
                RawHandle::INVALID,
                0,
                1,
                [0, 0],
            ),
            request(
                REPLY_OPERATION_COMMIT,
                InvokeMode::Blocking,
                2,
                0,
                RawHandle::INVALID,
                8,
                0,
                [0, 0],
            ),
            request(
                REPLY_OPERATION_COMMIT,
                InvokeMode::Blocking,
                2,
                0,
                RawHandle::INVALID,
                u64::from(u32::MAX) + 1,
                0,
                [0, 0],
            ),
            request(
                REPLY_OPERATION_COMMIT,
                InvokeMode::Blocking,
                2,
                1,
                RawHandle::new(8, 1, HandleType::Buffer).unwrap(),
                0,
                0,
                [65_536, 4096],
            ),
            request(
                REPLY_OPERATION_COMMIT,
                InvokeMode::Blocking,
                2,
                0,
                RawHandle::new(8, 1, HandleType::Buffer).unwrap(),
                0,
                0,
                [65_536, 4096],
            ),
        ] {
            assert_eq!(
                validate_formal_block_namespace_reply_request(malformed),
                Err(KernelStatus::InvalidDescriptor)
            );
        }

        assert_eq!(
            validate_formal_block_namespace_reply_request(request(
                ENDPOINT_OPERATION_RECEIVE,
                InvokeMode::Blocking,
                2,
                0,
                RawHandle::INVALID,
                0,
                0,
                [0, 0],
            )),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(
            validate_formal_block_namespace_reply_request(request(
                REPLY_OPERATION_COMMIT,
                InvokeMode::Receive,
                2,
                0,
                RawHandle::INVALID,
                0,
                0,
                [0, 0],
            )),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(
            validate_formal_block_namespace_reply_request(CapInvokeRequest {
                target: RawHandle::new(3, 2, HandleType::Endpoint).unwrap(),
                ..request(
                    REPLY_OPERATION_COMMIT,
                    InvokeMode::Blocking,
                    2,
                    0,
                    RawHandle::INVALID,
                    0,
                    0,
                    [0, 0],
                )
            }),
            Err(KernelStatus::WrongHandleType)
        );
    }

    #[test]
    fn formal_ordinary_invocation_wait_provenance_rejects_drifted_live_mm_start() {
        let mut endpoints = SmallEndpoints::new();
        let mut waits = SmallWaits::new();
        let mut invocations = SmallInvocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = SmallReplies::new();
        let mut caller_table = SmallTable::new();
        let mut provider_table = SmallTable::new();
        let mut life = SmallLife::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live_small(&mut life, 30);
        let provider = start_live_small(&mut life, 31);
        let (endpoint, caller_endpoint, _provider_endpoint) = setup_mm_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let spec = MmDeviceLayoutSpec::new(1, 12, false).unwrap().to_word();
        let started = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            ipc.invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut NoExternalObjects,
                &MmPolicy,
                &life,
                invoke_request(caller, caller_endpoint, 1, spec),
                Deadline::new(1, 1),
            )
            .unwrap()
        };
        let invocation = caller_table
            .resolve(started.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        let caller_identity = life.sealed_caller(caller).unwrap();
        let provider_identity = life.sealed_caller(provider).unwrap();
        let route = EndpointAuthority::new(&mut endpoints, &mut waits)
            .route(endpoint)
            .unwrap();
        let authority = InvocationAuthority::new(&mut invocations, &mut waits);
        let reply = authority.reply_binding(invocation).unwrap();
        let context = authority.call_context(invocation).unwrap();
        let audit = authority.audit_binding(invocation).unwrap();
        let request = authority.request(invocation).unwrap();
        let expects_reply = authority.expects_reply(invocation).unwrap();
        let bulk = authority.bulk_terminal_disposition(invocation).unwrap();
        let block_root = shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX;

        assert_eq!(
            validate_formal_ordinary_invocation_wait_provenance(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                block_root,
                shared::system_boot::C3_MM_ROOT_INDEX,
                caller_identity,
                route,
                provider_identity,
                endpoint,
                reply,
                context,
                audit,
                request,
                expects_reply,
                bulk,
            ),
            Ok(())
        );

        let mut send_audit = audit;
        send_audit.mode = InvokeMode::Send;
        assert_eq!(
            validate_formal_ordinary_invocation_wait_provenance(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                block_root,
                shared::system_boot::C3_MM_ROOT_INDEX,
                caller_identity,
                route,
                provider_identity,
                endpoint,
                reply,
                context,
                send_audit,
                request,
                expects_reply,
                bulk,
            ),
            Err(KernelStatus::StalePermit)
        );
        let mut delegated = context;
        delegated.delegation.depth = 1;
        assert_eq!(
            validate_formal_ordinary_invocation_wait_provenance(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                block_root,
                shared::system_boot::C3_MM_ROOT_INDEX,
                caller_identity,
                route,
                provider_identity,
                endpoint,
                reply,
                delegated,
                audit,
                request,
                expects_reply,
                bulk,
            ),
            Err(KernelStatus::StalePermit)
        );
        let mut wrong_origin = context;
        wrong_origin.origin = provider_identity;
        assert_eq!(
            validate_formal_ordinary_invocation_wait_provenance(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                block_root,
                shared::system_boot::C3_MM_ROOT_INDEX,
                caller_identity,
                route,
                provider_identity,
                endpoint,
                reply,
                wrong_origin,
                audit,
                request,
                expects_reply,
                bulk,
            ),
            Err(KernelStatus::StalePermit)
        );
        let mut wrong_request = request;
        wrong_request.attachment_count = 1;
        assert_eq!(
            validate_formal_ordinary_invocation_wait_provenance(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                block_root,
                shared::system_boot::C3_MM_ROOT_INDEX,
                caller_identity,
                route,
                provider_identity,
                endpoint,
                reply,
                context,
                audit,
                wrong_request,
                expects_reply,
                bulk,
            ),
            Err(KernelStatus::StalePermit)
        );
        let mut wrong_reply = reply;
        wrong_reply.authority.endpoint_epoch = route.endpoint_epoch + 1;
        assert_eq!(
            validate_formal_ordinary_invocation_wait_provenance(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                block_root,
                shared::system_boot::C3_MM_ROOT_INDEX,
                caller_identity,
                route,
                provider_identity,
                endpoint,
                wrong_reply,
                context,
                audit,
                request,
                expects_reply,
                bulk,
            ),
            Err(KernelStatus::StalePermit)
        );
        let mut wrong_route = route;
        wrong_route.provider = caller;
        assert_eq!(
            validate_formal_ordinary_invocation_wait_provenance(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                block_root,
                shared::system_boot::C3_MM_ROOT_INDEX,
                caller_identity,
                wrong_route,
                provider_identity,
                endpoint,
                reply,
                context,
                audit,
                request,
                expects_reply,
                bulk,
            ),
            Err(KernelStatus::OperationDenied)
        );

        let bulk_profile = shared::kernel_abi::BulkBufferProfileKey::new(3)
            .unwrap()
            .raw();
        let started_bulk = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            ipc.invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut NoExternalObjects,
                &MmPolicy,
                &life,
                invoke_request_with_operation(
                    caller,
                    caller_endpoint,
                    acquire_bulk_buffer_window_request(2, bulk_profile),
                    2,
                ),
                Deadline::new(2, 1),
            )
            .unwrap()
        };
        let bulk_invocation = caller_table
            .resolve(
                started_bulk.invocation,
                HandleType::Invocation,
                INVOCATION_WAIT,
            )
            .unwrap()
            .object;
        let bulk_authority = InvocationAuthority::new(&mut invocations, &mut waits);
        let bulk_reply = bulk_authority.reply_binding(bulk_invocation).unwrap();
        let bulk_context = bulk_authority.call_context(bulk_invocation).unwrap();
        let bulk_audit = bulk_authority.audit_binding(bulk_invocation).unwrap();
        let bulk_request = bulk_authority.request(bulk_invocation).unwrap();
        let bulk_expects_reply = bulk_authority.expects_reply(bulk_invocation).unwrap();
        let bulk_disposition = bulk_authority
            .bulk_terminal_disposition(bulk_invocation)
            .unwrap();
        let raw_store_root = shared::system_boot::C3_RAW_STORE_ROOT_INDEX;
        assert_eq!(
            validate_formal_ordinary_invocation_wait_provenance(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                raw_store_root,
                shared::system_boot::C3_MM_ROOT_INDEX,
                caller_identity,
                route,
                provider_identity,
                endpoint,
                bulk_reply,
                bulk_context,
                bulk_audit,
                bulk_request,
                bulk_expects_reply,
                bulk_disposition,
            ),
            Ok(())
        );
        assert_eq!(
            validate_formal_ordinary_invocation_wait_provenance(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                block_root,
                shared::system_boot::C3_MM_ROOT_INDEX,
                caller_identity,
                route,
                provider_identity,
                endpoint,
                bulk_reply,
                bulk_context,
                bulk_audit,
                bulk_request,
                bulk_expects_reply,
                bulk_disposition,
            ),
            Err(KernelStatus::StalePermit)
        );
        let mut bad_bulk_request = bulk_request;
        bad_bulk_request.inline[1] = 0;
        assert_eq!(
            validate_formal_ordinary_invocation_wait_provenance(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                raw_store_root,
                shared::system_boot::C3_MM_ROOT_INDEX,
                caller_identity,
                route,
                provider_identity,
                endpoint,
                bulk_reply,
                bulk_context,
                bulk_audit,
                bad_bulk_request,
                bulk_expects_reply,
                bulk_disposition,
            ),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn formal_ordinary_invocation_wait_commit_preserves_wait_core_semantics() {
        let mut endpoints = SmallEndpoints::new();
        let mut waits = SmallWaits::new();
        let mut invocations = SmallInvocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = SmallReplies::new();
        let mut caller_table = SmallTable::new();
        let mut provider_table = SmallTable::new();
        let mut life = SmallLife::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live_small(&mut life, 30);
        let provider = start_live_small(&mut life, 31);
        let caller_thread = life.start_fact(caller).unwrap().thread;
        let thread = ThreadKey::new(caller_thread.slot, caller_thread.generation).unwrap();
        waits.bind_thread(thread).unwrap();
        let (_endpoint, caller_endpoint, _provider_endpoint) = setup_mm_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let spec = MmDeviceLayoutSpec::new(2, 12, true).unwrap().to_word();
        let started = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            ipc.invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut NoExternalObjects,
                &MmPolicy,
                &life,
                invoke_request(caller, caller_endpoint, 1, spec),
                Deadline::new(1, 1),
            )
            .unwrap()
        };

        let waiting = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            commit_formal_ordinary_invocation_wait_with_ipc(
                &caller_table,
                &NoExternalObjects,
                &mut ipc,
                thread,
                wait_one_request(started.invocation, 0, Deadline::new(100, 1)),
                Deadline::new(1, 1),
                None,
                None,
            )
            .unwrap()
        };
        let wait = match waiting {
            FormalOrdinaryWaitCommit::Waiting { wait, .. } => wait,
            FormalOrdinaryWaitCommit::Immediate(result) => {
                panic!("pending invocation must not be immediate: {result:?}")
            }
        };
        let invocation = caller_table
            .resolve(started.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        let reply_binding = InvocationAuthority::new(&mut invocations, &mut waits)
            .reply_binding(invocation)
            .unwrap();
        let wakes = InvocationAuthority::new(&mut invocations, &mut waits)
            .reply(
                invocation,
                reply_binding.authority,
                Deadline::new(3, 1),
                0,
                [0; 2],
                0,
            )
            .unwrap();
        assert_eq!(wakes.as_slice(), &[wait]);
        let taken = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits)
            .take_wait_result(wait)
            .unwrap();
        assert_eq!(taken.status, KernelStatus::Success);
        assert_eq!(taken.readiness_sequence, 1);
        assert_eq!(taken.readiness, INVOCATION_TERMINAL);
        assert_eq!(
            IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits)
                .take_wait_result(wait),
            Err(KernelStatus::StaleHandle)
        );

        let terminal = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            commit_formal_ordinary_invocation_wait_with_ipc(
                &caller_table,
                &NoExternalObjects,
                &mut ipc,
                thread,
                wait_one_request(started.invocation, 1, Deadline::new(100, 1)),
                Deadline::new(4, 1),
                None,
                None,
            )
            .unwrap()
        };
        assert!(matches!(
            terminal,
            FormalOrdinaryWaitCommit::Immediate(TrapResultWords {
                words: [status, _, sequence, readiness],
            }) if status == KernelStatus::Success as u64
                && sequence == 1
                && readiness == pack_wait_observation(0, INVOCATION_TERMINAL)
        ));

        let stale_expected = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            commit_formal_ordinary_invocation_wait_with_ipc(
                &caller_table,
                &NoExternalObjects,
                &mut ipc,
                thread,
                wait_one_request(started.invocation, 0, Deadline::new(100, 1)),
                Deadline::new(4, 1),
                None,
                None,
            )
            .unwrap()
        };
        assert!(matches!(
            stale_expected,
            FormalOrdinaryWaitCommit::Immediate(TrapResultWords {
                words: [status, _, sequence, readiness],
            }) if status == KernelStatus::Success as u64
                && sequence == 1
                && readiness == pack_wait_observation(0, INVOCATION_TERMINAL)
        ));

        let second = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            ipc.invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut NoExternalObjects,
                &MmPolicy,
                &life,
                invoke_request(caller, caller_endpoint, 2, spec),
                Deadline::new(1, 1),
            )
            .unwrap()
        };
        let timed_out = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            commit_formal_ordinary_invocation_wait_with_ipc(
                &caller_table,
                &NoExternalObjects,
                &mut ipc,
                thread,
                wait_one_request(second.invocation, 0, Deadline::new(1, 1)),
                Deadline::new(1, 1),
                None,
                None,
            )
            .unwrap()
        };
        assert!(matches!(
            timed_out,
            FormalOrdinaryWaitCommit::Immediate(TrapResultWords {
                words: [status, ..],
            }) if status == KernelStatus::DeadlineExceeded as u64
        ));
        assert_eq!(
            IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits)
                .invocation_result(&caller_table, second.invocation),
            Err(KernelStatus::WouldBlock)
        );

        let pending_mismatch = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            commit_formal_ordinary_invocation_wait_with_ipc(
                &caller_table,
                &NoExternalObjects,
                &mut ipc,
                thread,
                wait_one_request(second.invocation, 1, Deadline::new(100, 1)),
                Deadline::new(2, 1),
                None,
                None,
            )
            .unwrap()
        };
        assert!(matches!(
            pending_mismatch,
            FormalOrdinaryWaitCommit::Immediate(TrapResultWords {
                words: [status, _, sequence, readiness],
            }) if status == KernelStatus::Success as u64 && sequence == 0 && readiness == 0
        ));

        let no_wait_rights = caller_table
            .issue(
                invocation,
                small_grant(
                    Rights::NONE,
                    Deadline::new(100, 1),
                    RevocationStamp::new(30, 1),
                ),
            )
            .unwrap();
        assert!(matches!(
            commit_formal_ordinary_invocation_wait_with_ipc(
                &caller_table,
                &NoExternalObjects,
                &mut IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits),
                thread,
                wait_one_request(no_wait_rights, 1, Deadline::new(100, 1)),
                Deadline::new(4, 1),
                None,
                None,
            ),
            Err(KernelStatus::OperationDenied)
        ));
        let stale = RawHandle::new(
            started.invocation.decode().unwrap().slot,
            started.invocation.decode().unwrap().generation + 1,
            HandleType::Invocation,
        )
        .unwrap();
        assert!(matches!(
            commit_formal_ordinary_invocation_wait_with_ipc(
                &caller_table,
                &NoExternalObjects,
                &mut IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits),
                thread,
                wait_one_request(stale, 0, Deadline::new(100, 1)),
                Deadline::new(4, 1),
                None,
                None,
            ),
            Err(KernelStatus::StaleHandle)
        ));
        assert!(matches!(
            commit_formal_ordinary_invocation_wait_with_ipc(
                &caller_table,
                &NoExternalObjects,
                &mut IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits),
                thread,
                wait_one_request(caller_endpoint, 0, Deadline::new(100, 1)),
                Deadline::new(4, 1),
                None,
                None,
            ),
            Err(KernelStatus::WrongHandleType
                | KernelStatus::InvalidDescriptor
                | KernelStatus::OperationDenied)
        ));
        let cancelled = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            commit_formal_ordinary_invocation_wait_with_ipc(
                &caller_table,
                &NoExternalObjects,
                &mut ipc,
                thread,
                wait_one_request(second.invocation, 0, Deadline::new(100, 1)),
                Deadline::new(2, 1),
                None,
                None,
            )
            .unwrap()
        };
        let wait = match cancelled {
            FormalOrdinaryWaitCommit::Waiting { wait, .. } => wait,
            FormalOrdinaryWaitCommit::Immediate(result) => {
                panic!("third invocation unexpectedly immediate: {result:?}")
            }
        };
        assert_eq!(
            IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits)
                .cancel_wait(wait, CancelCause::Cancelled),
            Ok(true)
        );
        assert_eq!(
            IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits)
                .invocation_result(&caller_table, second.invocation),
            Err(KernelStatus::WouldBlock)
        );
    }

    #[test]
    fn formal_ordinary_wait_many_commits_mixed_invocation_and_endpoint_sources() {
        for winner in 0..=2 {
            let mut endpoints = SmallEndpoints::new();
            let mut waits = SmallWaits::new();
            let mut invocations = SmallInvocations::with_audit_capacity_for_test(64, &mut waits);
            let mut replies = SmallReplies::new();
            let mut caller_table = SmallTable::new();
            let mut provider_table = SmallTable::new();
            let mut life = SmallLife::new(crate::lifecycle::NoopPublication::new());
            let caller = start_live_small(&mut life, 30);
            let provider = start_live_small(&mut life, 31);
            let caller_thread = life.start_fact(caller).unwrap().thread;
            let thread = ThreadKey::new(caller_thread.slot, caller_thread.generation).unwrap();
            waits.bind_thread(thread).unwrap();
            let (_, caller_endpoint, _) = setup_mm_endpoint(
                &mut endpoints,
                &mut waits,
                &mut caller_table,
                &mut provider_table,
                provider,
                &life,
            );
            let (_random_endpoint, random_client_handle, random_provider_handle) =
                setup_mm_endpoint(
                    &mut endpoints,
                    &mut waits,
                    &mut provider_table,
                    &mut caller_table,
                    caller,
                    &life,
                );
            let spec = MmDeviceLayoutSpec::new(2, 12, true).unwrap().to_word();
            let started =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits)
                    .invoke_start(
                        &mut caller_table,
                        &mut provider_table,
                        &mut NoExternalObjects,
                        &MmPolicy,
                        &life,
                        invoke_request(caller, caller_endpoint, 1, spec),
                        Deadline::new(1, 1),
                    )
                    .unwrap();
            let invocation = caller_table
                .resolve(started.invocation, HandleType::Invocation, INVOCATION_WAIT)
                .unwrap()
                .object;
            let specs = [
                shared::kernel_abi::WaitSpec {
                    target: started.invocation,
                    interests: INVOCATION_TERMINAL,
                    flags: 0,
                    expected: 0,
                    user_key: 0x51,
                },
                shared::kernel_abi::WaitSpec {
                    target: random_provider_handle,
                    interests: ENDPOINT_REQUEST_AVAILABLE,
                    flags: 0,
                    expected: 0,
                    user_key: 0x52,
                },
            ];
            let mut bytes = [0u8; shared::kernel_abi::WaitSpec::BYTE_LEN * 2];
            bytes[..shared::kernel_abi::WaitSpec::BYTE_LEN]
                .copy_from_slice(&specs[0].to_le_bytes());
            bytes[shared::kernel_abi::WaitSpec::BYTE_LEN..]
                .copy_from_slice(&specs[1].to_le_bytes());
            let mut objects = crate::objects::ObjectAuthority::<2, 64>::new();
            let spec_object = objects.mint_buffer(&bytes).unwrap();
            let spec_revocation = objects.current_revocation(spec_object).unwrap();
            let spec_buffer = caller_table
                .issue(
                    spec_object,
                    small_grant(BUFFER_READ, Deadline::new(200, 1), spec_revocation),
                )
                .unwrap();
            let request = WaitControlRequest {
                control: WaitControlWord::new(WaitOperation::WaitMany, 2).unwrap(),
                deadline: AbsoluteDeadline::new(100, 1),
                arguments: WaitArguments::Many {
                    spec_count: 2,
                    spec_buffer,
                },
            };
            let reply = InvocationAuthority::new(&mut invocations, &mut waits)
                .reply_binding(invocation)
                .unwrap();
            if winner == 2 {
                let incoming =
                    IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits)
                        .invoke_start(
                            &mut provider_table,
                            &mut caller_table,
                            &mut NoExternalObjects,
                            &MmPolicy,
                            &life,
                            invoke_request(provider, random_client_handle, 2, spec),
                            Deadline::new(1, 1),
                        )
                        .unwrap();
                assert!(incoming.wakes.as_slice().is_empty());
                InvocationAuthority::new(&mut invocations, &mut waits)
                    .reply(
                        invocation,
                        reply.authority,
                        Deadline::new(2, 1),
                        0,
                        [0; 2],
                        0,
                    )
                    .unwrap();
            }
            let commit = commit_formal_ordinary_invocation_wait_with_ipc(
                &caller_table,
                &objects,
                &mut IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits),
                thread,
                request,
                Deadline::new(1, 1),
                None,
                None,
            )
            .unwrap();
            if winner == 2 {
                assert!(matches!(
                    commit,
                    FormalOrdinaryWaitCommit::Immediate(TrapResultWords {
                        words: [status, 0x51, 1, readiness],
                    }) if status == KernelStatus::Success as u64
                        && readiness == pack_wait_observation(0, INVOCATION_TERMINAL)
                ));
                continue;
            }
            let wait = match commit {
                FormalOrdinaryWaitCommit::Waiting { wait, .. } => wait,
                FormalOrdinaryWaitCommit::Immediate(result) => {
                    panic!("both mixed sources were pending: {result:?}")
                }
            };
            let wakes = if winner == 0 {
                InvocationAuthority::new(&mut invocations, &mut waits)
                    .reply(
                        invocation,
                        reply.authority,
                        Deadline::new(2, 1),
                        0,
                        [0; 2],
                        0,
                    )
                    .unwrap()
            } else {
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits)
                    .invoke_start(
                        &mut provider_table,
                        &mut caller_table,
                        &mut NoExternalObjects,
                        &MmPolicy,
                        &life,
                        invoke_request(provider, random_client_handle, 2, spec),
                        Deadline::new(2, 1),
                    )
                    .unwrap()
                    .wakes
            };
            assert_eq!(wakes.as_slice(), &[wait]);
            let result =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits)
                    .take_wait_result(wait)
                    .unwrap();
            assert_eq!(result.spec_index, winner);
            assert_eq!(result.user_key, if winner == 0 { 0x51 } else { 0x52 });
            assert_eq!(
                result.readiness,
                if winner == 0 {
                    INVOCATION_TERMINAL
                } else {
                    ENDPOINT_REQUEST_AVAILABLE
                }
            );
            assert_eq!(
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits,)
                    .take_wait_result(wait),
                Err(KernelStatus::StaleHandle)
            );
        }
    }

    #[cfg(feature = "formal-m1")]
    #[test]
    fn formal_audit_mixed_wait_rejoins_live_stream_and_wakes_each_source_once() {
        use shared::kernel_abi::{WaitSpec, AUDIT_STREAM_READABLE, AUDIT_STREAM_RIGHT_WAIT};
        use shared::system_boot::{audit_stream_handle, C3_AUDIT_ROOT_INDEX};
        // Real arenas/table/Buffer/WaitCore. The retained StartFact below is an activation
        // fixture; guest validation separately exercises current execution and ledger receipts.
        for winner in 0..=2 {
            let ledger = crate::boot_generation_ledger::runtime_role_fixture_for_test(Some(true));
            let generation = BootGenerationId::new(7).unwrap();
            let role = ledger.runtime_root_role(C3_AUDIT_ROOT_INDEX).unwrap();
            let mut endpoints = SmallEndpoints::new();
            let mut waits = SmallWaits::new();
            let mut invocations = SmallInvocations::new();
            let mut replies = SmallReplies::new();
            let mut caller_table = SmallTable::new();
            let mut provider_table = SmallTable::new();
            let mut life = SmallLife::new(NoopPublication::new());
            let caller = start_live_small(&mut life, 30);
            let provider = start_live_small(&mut life, 31);
            let mut start = life.start_fact(caller).unwrap();
            start.context.subject = ExecutionSubject::BootRoot { generation, role };
            start.issuer = PermitIssuer::BootServiceSet { generation };
            let thread = ThreadKey::new(start.thread.slot, start.thread.generation).unwrap();
            waits.bind_thread(thread).unwrap();
            caller_table
                .issue(
                    caller,
                    small_grant(
                        Rights::NONE,
                        Deadline::new(200, 1),
                        RevocationStamp::new(1, 1),
                    ),
                )
                .unwrap();
            caller_table
                .issue(
                    object(HandleType::Clock, 1),
                    small_grant(
                        Rights::NONE,
                        Deadline::new(200, 1),
                        RevocationStamp::new(2, 1),
                    ),
                )
                .unwrap();
            let stream = invocations
                .mint_audit_stream(
                    generation,
                    C3_AUDIT_ROOT_INDEX,
                    role,
                    caller,
                    start.lifecycle_epoch,
                    start.address_space,
                    64,
                )
                .unwrap();
            let stream_revocation = invocations.current_revocation(stream).unwrap();
            let stream_rights = Rights::from_bits(AUDIT_STREAM_RIGHT_WAIT);
            let stream_handle = caller_table
                .issue(
                    stream,
                    small_grant(stream_rights, Deadline::new(200, 1), stream_revocation),
                )
                .unwrap();
            assert_eq!(stream_handle, audit_stream_handle());
            let initial_table = caller_table.snapshot_id();
            invocations
                .commit_audit_initial_table_binding(stream, initial_table)
                .unwrap();
            let mut authority = InvocationAuthority::new(&mut invocations, &mut waits);
            let activation = authority
                .preflight_audit_stream_activation(
                    stream,
                    generation,
                    C3_AUDIT_ROOT_INDEX,
                    role,
                    caller,
                    start.lifecycle_epoch,
                    start.address_space,
                    initial_table,
                )
                .unwrap();
            authority.commit_audit_stream_activation(activation, start);
            let original_stream = resolve_formal_audit_stream_authority(
                &caller_table,
                &authority,
                start,
                generation,
                C3_AUDIT_ROOT_INDEX,
                role,
                initial_table,
                stream_handle,
                stream_rights,
                Deadline::new(100, 1),
            )
            .unwrap();
            drop(authority);
            let (_, caller_endpoint, _) = setup_mm_endpoint(
                &mut endpoints,
                &mut waits,
                &mut caller_table,
                &mut provider_table,
                provider,
                &life,
            );
            let layout = MmDeviceLayoutSpec::new(2, 12, true).unwrap().to_word();
            let first =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits)
                    .invoke_start(
                        &mut caller_table,
                        &mut provider_table,
                        &mut NoExternalObjects,
                        &MmPolicy,
                        &life,
                        invoke_request(caller, caller_endpoint, 1, layout),
                        Deadline::new(1, 1),
                    )
                    .unwrap();
            let second =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits)
                    .invoke_start(
                        &mut caller_table,
                        &mut provider_table,
                        &mut NoExternalObjects,
                        &MmPolicy,
                        &life,
                        invoke_request(caller, caller_endpoint, 2, layout),
                        Deadline::new(1, 1),
                    )
                    .unwrap();
            let first_object = caller_table
                .resolve(first.invocation, HandleType::Invocation, INVOCATION_WAIT)
                .unwrap()
                .object;
            let second_object = caller_table
                .resolve(second.invocation, HandleType::Invocation, INVOCATION_WAIT)
                .unwrap()
                .object;
            let specs = [
                WaitSpec {
                    target: first.invocation,
                    interests: INVOCATION_TERMINAL,
                    flags: 0,
                    expected: 0,
                    user_key: 0,
                },
                WaitSpec {
                    target: stream_handle,
                    interests: AUDIT_STREAM_READABLE,
                    flags: 0,
                    expected: 0,
                    user_key: 1,
                },
            ];
            let mut bytes = [0; WaitSpec::BYTE_LEN * 2];
            bytes[..WaitSpec::BYTE_LEN].copy_from_slice(&specs[0].to_le_bytes());
            bytes[WaitSpec::BYTE_LEN..].copy_from_slice(&specs[1].to_le_bytes());
            let mut objects = ObjectAuthority::<2, 64>::new();
            let buffer = objects.mint_buffer(&bytes).unwrap();
            let buffer_revocation = objects.current_revocation(buffer).unwrap();
            let spec_buffer = caller_table
                .issue(
                    buffer,
                    small_grant(BUFFER_READ, Deadline::new(200, 1), buffer_revocation),
                )
                .unwrap();
            let (_, _, parsed) = resolve_formal_wait_many_spec_buffer(
                &caller_table,
                &objects,
                spec_buffer,
                Deadline::new(100, 1),
            )
            .unwrap();
            assert_eq!(parsed, specs);
            assert_eq!(
                validate_formal_audit_wait_many_specs(&ledger, C3_AUDIT_ROOT_INDEX, parsed),
                Ok(first.invocation)
            );
            let prepared_table = caller_table.snapshot_id();
            assert_ne!(prepared_table, initial_table);
            let live_stream = resolve_formal_audit_stream_authority(
                &caller_table,
                &InvocationAuthority::new(&mut invocations, &mut waits),
                start,
                generation,
                C3_AUDIT_ROOT_INDEX,
                role,
                initial_table,
                stream_handle,
                stream_rights,
                Deadline::new(100, 1),
            )
            .unwrap();
            assert_eq!(live_stream, original_stream);
            // Exact buffer/stream proofs remain valid after unrelated dynamic allocations;
            // the composite separately pins this *current* snapshot until commit.
            assert_eq!(caller_table.snapshot_id(), prepared_table);
            let request = WaitControlRequest {
                control: WaitControlWord::new(WaitOperation::WaitMany, 2).unwrap(),
                deadline: AbsoluteDeadline::new(100, 1),
                arguments: WaitArguments::Many {
                    spec_count: 2,
                    spec_buffer,
                },
            };
            if winner == 2 {
                let mut authority = InvocationAuthority::new(&mut invocations, &mut waits);
                let reply = authority.reply_binding(first_object).unwrap();
                assert!(authority
                    .reply(
                        first_object,
                        reply.authority,
                        Deadline::new(2, 1),
                        0,
                        [0; 2],
                        0
                    )
                    .unwrap()
                    .as_slice()
                    .is_empty());
            }
            let commit = commit_formal_ordinary_invocation_wait_with_ipc(
                &caller_table,
                &objects,
                &mut IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits),
                thread,
                request,
                Deadline::new(2, 1),
                None,
                None,
            )
            .unwrap();
            if winner == 2 {
                assert!(
                    matches!(commit, FormalOrdinaryWaitCommit::Immediate(TrapResultWords {
                    words: [status, 0, 1, readiness],
                }) if status == KernelStatus::Success as u64 && readiness == pack_wait_observation(0, INVOCATION_TERMINAL))
                );
                continue;
            }
            let wait = match commit {
                FormalOrdinaryWaitCommit::Waiting { wait, .. } => wait,
                _ => panic!("both sources must initially be pending"),
            };
            let completed_object = if winner == 0 {
                first_object
            } else {
                second_object
            };
            let mut authority = InvocationAuthority::new(&mut invocations, &mut waits);
            let reply = authority.reply_binding(completed_object).unwrap();
            let wakes = authority
                .reply(
                    completed_object,
                    reply.authority,
                    Deadline::new(3, 1),
                    0,
                    [0; 2],
                    0,
                )
                .unwrap();
            assert_eq!(wakes.as_slice(), &[wait]);
            drop(authority);
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let observation = ipc.take_wait_result(wait).unwrap();
            assert_eq!(observation.spec_index, winner);
            assert_eq!(observation.user_key, winner as u64);
            assert_eq!(
                observation.readiness,
                if winner == 0 {
                    INVOCATION_TERMINAL
                } else {
                    AUDIT_STREAM_READABLE
                }
            );
            assert_eq!(ipc.take_wait_result(wait), Err(KernelStatus::StaleHandle));
            if winner == 1 {
                assert_eq!(
                    ipc.invocation_result(&caller_table, first.invocation),
                    Err(KernelStatus::WouldBlock)
                );
            }
        }
    }

    #[test]
    fn formal_audit_stream_resolver_rejects_drift_without_registering_a_wait() {
        use shared::kernel_abi::AUDIT_STREAM_RIGHT_WAIT;
        let generation = BootGenerationId::new(7).unwrap();
        let role = RootRoleId::new(3).unwrap();
        let mut life = SmallLife::new(NoopPublication::new());
        let process = start_live_small(&mut life, 30);
        let mut start = life.start_fact(process).unwrap();
        start.context.subject = ExecutionSubject::BootRoot { generation, role };
        start.issuer = PermitIssuer::BootServiceSet { generation };
        let mut table = SmallTable::new();
        table
            .issue(
                process,
                small_grant(
                    Rights::NONE,
                    Deadline::new(200, 1),
                    RevocationStamp::new(1, 1),
                ),
            )
            .unwrap();
        table
            .issue(
                object(HandleType::Clock, 1),
                small_grant(
                    Rights::NONE,
                    Deadline::new(200, 1),
                    RevocationStamp::new(2, 1),
                ),
            )
            .unwrap();
        let mut arena = SmallInvocations::new();
        let mut waits = SmallWaits::new();
        let stream = arena
            .mint_audit_stream(
                generation,
                2,
                role,
                process,
                start.lifecycle_epoch,
                start.address_space,
                64,
            )
            .unwrap();
        let rights = Rights::from_bits(AUDIT_STREAM_RIGHT_WAIT);
        let handle = table
            .issue(
                stream,
                small_grant(
                    rights,
                    Deadline::new(200, 1),
                    arena.current_revocation(stream).unwrap(),
                ),
            )
            .unwrap();
        let initial = table.snapshot_id();
        arena
            .commit_audit_initial_table_binding(stream, initial)
            .unwrap();
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let activation = authority
            .preflight_audit_stream_activation(
                stream,
                generation,
                2,
                role,
                process,
                start.lifecycle_epoch,
                start.address_space,
                initial,
            )
            .unwrap();
        authority.commit_audit_stream_activation(activation, start);
        let resolve = |table: &SmallTable,
                       authority: &InvocationAuthority<'_, 6, 2, 10, 8>,
                       start,
                       generation,
                       role,
                       initial,
                       deadline| {
            resolve_formal_audit_stream_authority(
                table, authority, start, generation, 2, role, initial, handle, rights, deadline,
            )
        };
        let expected = resolve(
            &table,
            &authority,
            start,
            generation,
            role,
            initial,
            Deadline::new(100, 1),
        )
        .unwrap();
        let mut wrong_start = start;
        wrong_start.lifecycle_epoch = LifecycleEpoch::new(start.lifecycle_epoch.raw() + 1).unwrap();
        assert_eq!(
            resolve(
                &table,
                &authority,
                wrong_start,
                generation,
                role,
                initial,
                Deadline::new(100, 1)
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            resolve(
                &table,
                &authority,
                start,
                BootGenerationId::new(8).unwrap(),
                role,
                initial,
                Deadline::new(100, 1)
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            resolve(
                &table,
                &authority,
                start,
                generation,
                RootRoleId::new(4).unwrap(),
                initial,
                Deadline::new(100, 1)
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert!(resolve(
            &table,
            &authority,
            start,
            generation,
            role,
            initial,
            Deadline::new(201, 1)
        )
        .is_err());
        let dummy = object(HandleType::File, 0);
        let dynamic = table
            .issue(
                dummy,
                small_grant(
                    Rights::NONE,
                    Deadline::new(200, 1),
                    RevocationStamp::new(3, 1),
                ),
            )
            .unwrap();
        let dynamic_snapshot = table.snapshot_id();
        assert_ne!(dynamic_snapshot, initial);
        assert_eq!(
            resolve(
                &table,
                &authority,
                start,
                generation,
                role,
                initial,
                Deadline::new(100, 1)
            ),
            Ok(expected)
        );
        assert_eq!(
            resolve(
                &table,
                &authority,
                start,
                generation,
                role,
                dynamic_snapshot,
                Deadline::new(100, 1)
            ),
            Err(KernelStatus::OperationDenied)
        );
        // Manufacture an otherwise unreachable duplicate to test the resolver's sole-cap gate.
        // This is a core rejection fixture, not a production prepare/commit table-drift test.
        let alias = table.issue(stream, expected.0.grant).unwrap();
        assert_eq!(
            resolve(
                &table,
                &authority,
                start,
                generation,
                role,
                initial,
                Deadline::new(100, 1)
            ),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            table.close(alias, &mut authority),
            Err(KernelStatus::OperationDenied)
        );
        table.consume_without_release(alias).unwrap();
        assert_eq!(
            resolve(
                &table,
                &authority,
                start,
                generation,
                role,
                initial,
                Deadline::new(100, 1)
            ),
            Ok(expected)
        );
        authority.release(stream);
        // Generation-owned teardown revokes the sole observation; stale activation cannot replay.
        assert!(resolve(
            &table,
            &authority,
            start,
            generation,
            role,
            initial,
            Deadline::new(100, 1)
        )
        .is_err());
        let _ = dynamic;
    }

    #[cfg(feature = "formal-m1")]
    fn audit_wait_many_specs_for_parser_test() -> [shared::kernel_abi::WaitSpec; 2] {
        [
            shared::kernel_abi::WaitSpec {
                target: shared::kernel_abi::RawHandle::new(
                    7,
                    1,
                    shared::kernel_abi::HandleType::Invocation,
                )
                .unwrap(),
                interests: crate::invocation::INVOCATION_TERMINAL,
                flags: 0,
                expected: 0x1122_3344_5566_7788,
                user_key: 0xA1,
            },
            shared::kernel_abi::WaitSpec {
                target: shared::system_boot::audit_stream_handle(),
                interests: shared::kernel_abi::AUDIT_STREAM_READABLE,
                flags: 0,
                expected: 0x8877_6655_4433_2211,
                user_key: 0xA2,
            },
        ]
    }

    #[cfg(feature = "formal-m1")]
    fn audit_wait_many_bytes_for_parser_test(
        specs: [shared::kernel_abi::WaitSpec; 2],
    ) -> [u8; shared::kernel_abi::WaitSpec::BYTE_LEN * 2] {
        let mut bytes = [0u8; shared::kernel_abi::WaitSpec::BYTE_LEN * 2];
        bytes[..shared::kernel_abi::WaitSpec::BYTE_LEN].copy_from_slice(&specs[0].to_le_bytes());
        bytes[shared::kernel_abi::WaitSpec::BYTE_LEN..].copy_from_slice(&specs[1].to_le_bytes());
        bytes
    }

    #[cfg(feature = "formal-m1")]
    fn audit_wait_many_buffer_for_parser_test(
        bytes: &[u8],
        rights: security::Rights,
        grant_deadline: security::Deadline,
    ) -> (
        crate::objects::ObjectAuthority<2, 64>,
        crate::capability::HandleTable<2>,
        shared::kernel_abi::RawHandle,
        crate::capability::ObjectRef,
    ) {
        let mut objects = crate::objects::ObjectAuthority::<2, 64>::new();
        let object = objects.mint_buffer(bytes).unwrap();
        let revocation = objects.current_revocation(object).unwrap();
        let mut table = crate::capability::HandleTable::<2>::new();
        let handle = table
            .issue(object, small_grant(rights, grant_deadline, revocation))
            .unwrap();
        (objects, table, handle, object)
    }

    #[cfg(feature = "formal-m1")]
    #[test]
    fn m1_audit_wait_many_validator_requires_exact_root_role_and_system_source() {
        use shared::system_boot::C3_AUDIT_ROOT_INDEX;

        let specs = audit_wait_many_specs_for_parser_test();
        let system = crate::boot_generation_ledger::runtime_role_fixture_for_test(Some(true));
        let normal = crate::boot_generation_ledger::runtime_role_fixture_for_test(Some(false));
        let no_local_source = crate::boot_generation_ledger::runtime_role_fixture_for_test(None);

        for ledger in [&system, &normal, &no_local_source] {
            assert_eq!(
                ledger.runtime_root_role(C3_AUDIT_ROOT_INDEX).unwrap().raw(),
                3
            );
        }
        assert!(system
            .runtime_local_source_identity()
            .unwrap()
            .unwrap()
            .is_system());
        assert!(!normal
            .runtime_local_source_identity()
            .unwrap()
            .unwrap()
            .is_system());
        assert!(no_local_source
            .runtime_local_source_identity()
            .unwrap()
            .is_none());

        assert_eq!(
            validate_formal_audit_wait_many_specs(&system, C3_AUDIT_ROOT_INDEX, specs),
            Ok(specs[0].target)
        );
        assert_eq!(
            validate_formal_audit_wait_many_specs(&normal, C3_AUDIT_ROOT_INDEX, specs),
            Err(shared::kernel_abi::KernelStatus::OperationDenied)
        );
        assert_eq!(
            validate_formal_audit_wait_many_specs(&no_local_source, C3_AUDIT_ROOT_INDEX, specs),
            Err(shared::kernel_abi::KernelStatus::OperationDenied)
        );
        assert_eq!(
            validate_formal_audit_wait_many_specs(&system, C3_AUDIT_ROOT_INDEX + 1, specs),
            Err(shared::kernel_abi::KernelStatus::OperationDenied)
        );

        // Source/role projection evidence only: this fixture does not run production preflight,
        // lifecycle publication, the WaitCore, or an activated AuditStream.
    }

    #[cfg(feature = "formal-m1")]
    #[test]
    fn m1_audit_wait_many_validator_rejects_wrong_source_shape_and_encoding() {
        use shared::kernel_abi::{HandleType, KernelStatus, RawHandle, WaitSpec};

        let ledger = crate::boot_generation_ledger::runtime_role_fixture_for_test(Some(true));
        let specs = audit_wait_many_specs_for_parser_test();
        let root = shared::system_boot::C3_AUDIT_ROOT_INDEX;
        let wrong_interest = [
            WaitSpec {
                interests: 0,
                ..specs[0]
            },
            specs[1],
        ];
        let wrong_invocation_type = [
            WaitSpec {
                target: shared::system_boot::audit_stream_handle(),
                ..specs[0]
            },
            specs[1],
        ];
        let entropy_pair = [
            specs[0],
            WaitSpec {
                target: shared::system_boot::entropy_random_provider_handle(),
                interests: shared::kernel_abi::ENDPOINT_REQUEST_AVAILABLE,
                ..specs[1]
            },
        ];
        let swapped_sources = [specs[1], specs[0]];
        let wrong_stream_interest = [
            specs[0],
            WaitSpec {
                interests: shared::kernel_abi::AUDIT_STREAM_READABLE | 2,
                ..specs[1]
            },
        ];
        let bad_flags = [
            specs[0],
            WaitSpec {
                flags: 1,
                ..specs[1]
            },
        ];
        let stale_audit_parts = specs[1].target.decode().unwrap();
        let stale_audit_handle = RawHandle::new(
            stale_audit_parts.slot,
            stale_audit_parts.generation + 1,
            HandleType::AuditStream,
        )
        .unwrap();
        let stale_stream = [
            specs[0],
            WaitSpec {
                target: stale_audit_handle,
                ..specs[1]
            },
        ];

        for malformed in [
            wrong_interest,
            wrong_invocation_type,
            entropy_pair,
            swapped_sources,
            bad_flags,
            wrong_stream_interest,
            stale_stream,
        ] {
            assert_eq!(
                validate_formal_audit_wait_many_specs(&ledger, root, malformed),
                Err(KernelStatus::InvalidDescriptor),
                "malformed pair: {malformed:?}"
            );
        }
    }

    #[cfg(feature = "formal-m1")]
    #[test]
    fn m1_wait_many_spec_buffer_parser_preserves_both_public_records() {
        let specs = audit_wait_many_specs_for_parser_test();
        let bytes = audit_wait_many_bytes_for_parser_test(specs);
        let (objects, table, handle, object) =
            audit_wait_many_buffer_for_parser_test(&bytes, BUFFER_READ, Deadline::new(200, 1));
        let (capability, revocation, parsed) =
            resolve_formal_wait_many_spec_buffer(&table, &objects, handle, Deadline::new(100, 1))
                .unwrap();

        assert_eq!(capability.object, object);
        assert_eq!(revocation, objects.current_revocation(object).unwrap());
        assert_eq!(parsed, specs);
        assert_eq!(parsed[0].expected, 0x1122_3344_5566_7788);
        assert_eq!(parsed[0].user_key, 0xA1);
        assert_eq!(parsed[1].expected, 0x8877_6655_4433_2211);
        assert_eq!(parsed[1].user_key, 0xA2);
    }

    #[cfg(feature = "formal-m1")]
    #[test]
    fn m1_wait_many_spec_buffer_parser_rejects_missing_rights_short_stale_expired_and_closed() {
        use shared::kernel_abi::{HandleType, KernelStatus, RawHandle};

        let specs = audit_wait_many_specs_for_parser_test();
        let bytes = audit_wait_many_bytes_for_parser_test(specs);

        let (objects, table, handle, _) = audit_wait_many_buffer_for_parser_test(
            &bytes,
            security::Rights::NONE,
            Deadline::new(200, 1),
        );
        assert_eq!(
            resolve_formal_wait_many_spec_buffer(&table, &objects, handle, Deadline::new(100, 1))
                .unwrap_err(),
            KernelStatus::OperationDenied
        );

        let (objects, table, handle, _) = audit_wait_many_buffer_for_parser_test(
            &bytes[..63],
            BUFFER_READ,
            Deadline::new(200, 1),
        );
        assert_eq!(
            resolve_formal_wait_many_spec_buffer(&table, &objects, handle, Deadline::new(100, 1))
                .unwrap_err(),
            KernelStatus::InvalidDescriptor
        );

        let (objects, table, handle, _) =
            audit_wait_many_buffer_for_parser_test(&bytes, BUFFER_READ, Deadline::new(200, 1));
        let parts = handle.decode().unwrap();
        let stale = RawHandle::new(parts.slot, parts.generation + 1, HandleType::Buffer).unwrap();
        assert_eq!(
            resolve_formal_wait_many_spec_buffer(&table, &objects, stale, Deadline::new(100, 1))
                .unwrap_err(),
            KernelStatus::StaleHandle
        );

        let (objects, table, handle, _) =
            audit_wait_many_buffer_for_parser_test(&bytes, BUFFER_READ, Deadline::new(40, 1));
        assert_eq!(
            resolve_formal_wait_many_spec_buffer(&table, &objects, handle, Deadline::new(50, 1))
                .unwrap_err(),
            KernelStatus::DeadlineExceeded
        );

        let (mut objects, mut table, handle, _) =
            audit_wait_many_buffer_for_parser_test(&bytes, BUFFER_READ, Deadline::new(200, 1));
        table.close(handle, &mut objects).unwrap();
        assert_eq!(table.occupied(), 0);
        assert_eq!(
            resolve_formal_wait_many_spec_buffer(&table, &objects, handle, Deadline::new(100, 1))
                .unwrap_err(),
            KernelStatus::StaleHandle
        );
    }

    type TestOwner = ProductionRuntimeAuthority<TestPublication>;
    #[test]
    fn in_place_owner_initialization_publishes_one_disjoint_graph() {
        let mut storage = Box::<TestOwner>::new_uninit();
        let owner = storage.as_mut_ptr();
        // SAFETY: Box provides one aligned uninitialized slot and no projection occurs before the
        // complete in-place initialization returns.
        unsafe { TestOwner::init_in_place(owner, TestPublication::new()) };

        // SAFETY: initialization is complete and no mutable projection is live.
        assert!(unsafe { &*TestOwner::device_generation_ptr(owner) }.is_vacant());

        // SAFETY: the owner is initialized and the test only compares field addresses. It does
        // not create references or mutate any authority.
        let addresses = unsafe {
            [
                TestOwner::lifecycle_ptr(owner).cast::<u8>() as usize,
                TestOwner::fault_ptr(owner).cast::<u8>() as usize,
                TestOwner::boot_generation_ptr(owner).cast::<u8>() as usize,
                TestOwner::boot_ptr(owner).cast::<u8>() as usize,
                TestOwner::resident_ptr(owner).cast::<u8>() as usize,
                TestOwner::waits_ptr(owner).cast::<u8>() as usize,
                TestOwner::objects_ptr(owner).cast::<u8>() as usize,
                TestOwner::memory_control_ptr(owner).cast::<u8>() as usize,
                TestOwner::device_generation_ptr(owner).cast::<u8>() as usize,
                TestOwner::endpoints_ptr(owner).cast::<u8>() as usize,
                TestOwner::invocations_ptr(owner).cast::<u8>() as usize,
                TestOwner::replies_ptr(owner).cast::<u8>() as usize,
                TestOwner::publication_permits_ptr(owner).cast::<u8>() as usize,
            ]
        };
        for (index, address) in addresses.iter().enumerate() {
            assert_ne!(*address, 0);
            assert!(!addresses[..index].contains(address));
        }

        // SAFETY: every field has been initialized exactly once above.
        let owner = unsafe { storage.assume_init() };
        drop(owner);
    }

    #[test]
    fn unpublished_rollback_enters_only_through_initialized_aggregate_storage() {
        let mut storage = Box::<TestOwner>::new_uninit();
        let owner = storage.as_mut_ptr();
        // SAFETY: Box provides one aligned uninitialized slot and no projection occurs before the
        // complete in-place initialization returns.
        unsafe { TestOwner::init_in_place(owner, TestPublication::new()) };

        let entry: unsafe fn(
            *mut TestOwner,
        )
            -> Result<BootPublishedRollbackOutcome, BootMaterializerError> =
            TestOwner::progress_production_unpublished_rollback;
        // SAFETY: initialization is complete and this call is the test's only live aggregate
        // projection. The boot owner has not published a materializer, so the composite must fail
        // before attempting to project an uninitialized resident authority.
        assert_eq!(
            unsafe { entry(owner) },
            Err(BootMaterializerError::WrongPhase)
        );

        // SAFETY: every field has been initialized exactly once above.
        let owner = unsafe { storage.assume_init() };
        drop(owner);
    }

    fn classifier_start(subject: ExecutionSubject, issuer: PermitIssuer) -> StartFact {
        let process = ObjectRef::new(HandleType::Process, 7, 1).expect("fixture process");
        StartFact {
            process,
            thread: ObjectRef::new(HandleType::Thread, 8, 1).expect("fixture thread"),
            launch: LaunchOperationId::new(1).expect("fixture launch"),
            lifecycle_epoch: LifecycleEpoch::new(1).expect("fixture epoch"),
            initial_grant_digest: InitialGrantDigest::from_bytes([0; 32]),
            initial_layout_seal_digest: [0; 32],
            address_space: AddressSpaceId::new(1, 1).expect("fixture address space"),
            issuer,
            context: BoundExecutionContext {
                subject,
                workspace: WorkspaceGeneration {
                    workspace: WorkspaceId::new(1).expect("fixture workspace"),
                    generation: 1,
                },
                package_instance: PackageInstanceId::new(1).expect("fixture package"),
                process,
            },
            abi_revision: 1,
            start_commit_sequence: 1,
        }
    }

    fn sealed_boot_root_identity_fixture(
        generation: BootGenerationId,
        role: RootRoleId,
    ) -> (ObjectRef, SealedCaller, ReceivedCallerIdentity) {
        let process = ObjectRef::new(HandleType::Process, 7, 1).expect("fixture process");
        let workspace = WorkspaceGeneration {
            workspace: WorkspaceId::new(1).expect("fixture workspace"),
            generation: 1,
        };
        let sealed = SealedCaller {
            process,
            subject: ExecutionSubject::BootRoot { generation, role },
            workspace,
            package_instance: PackageInstanceId::new(1).expect("fixture package"),
            issuer: PermitIssuer::BootServiceSet { generation },
        };
        let identity = ReceivedCallerIdentity {
            process_slot: process.slot,
            process_generation: process.generation,
            subject_kind: ReceivedSubjectKind::BootRoot,
            issuer_kind: ReceivedIssuerKind::BootServiceSet,
            workspace_generation: workspace.generation,
            subject_primary: generation.raw(),
            subject_role: role.raw(),
            workspace_id: workspace.workspace.raw(),
            package_instance_id: sealed.package_instance.raw(),
            issuer_revision: generation.raw(),
        };
        (process, sealed, identity)
    }

    #[test]
    fn root_classifier_accepts_exact_ordinary_system_and_rejects_boot_or_alias_provenance() {
        let assembly = AssemblyRevision::new(0x8000_0000_0000_0003).unwrap();
        let issuer = PermitIssuer::Assembler { assembly };
        let mut exact = classifier_start(ExecutionSubject::User(UserId::new(11).unwrap()), issuer);
        exact.context.subject = ExecutionSubject::System {
            assembly,
            package_instance: exact.context.package_instance,
        };
        for generation in [None, Some(BootGenerationId::new(7).unwrap())] {
            assert_eq!(
                classify_start_provenance(generation, false, exact),
                Ok(false)
            );
            assert_eq!(
                classify_start_provenance(generation, true, exact),
                Err(KernelStatus::StalePermit)
            );
        }
        for alias in 0..3 {
            let mut bad = exact;
            match alias {
                0 => {
                    bad.issuer = PermitIssuer::Assembler {
                        assembly: AssemblyRevision::new(4).unwrap(),
                    }
                }
                1 => {
                    bad.context.package_instance =
                        PackageInstanceId::new(exact.context.package_instance.raw() + 1).unwrap()
                }
                _ => {
                    bad.issuer = PermitIssuer::BootServiceSet {
                        generation: BootGenerationId::new(7).unwrap(),
                    }
                }
            }
            assert_eq!(
                classify_start_provenance(Some(BootGenerationId::new(7).unwrap()), false, bad),
                Err(KernelStatus::OperationDenied)
            );
        }
    }

    #[test]
    fn root_classifier_keeps_ordinary_and_exact_bootroot_provenance_separate() {
        let generation = BootGenerationId::new(7).expect("fixture generation");
        let ordinary = classifier_start(
            ExecutionSubject::User(UserId::new(11).expect("fixture user")),
            PermitIssuer::Assembler {
                assembly: AssemblyRevision::new(3).expect("fixture assembly"),
            },
        );
        assert_eq!(
            classify_start_provenance(Some(generation), false, ordinary),
            Ok(false)
        );
        assert_eq!(
            classify_start_provenance(Some(generation), true, ordinary),
            Err(KernelStatus::StalePermit)
        );

        let exact = classifier_start(
            ExecutionSubject::BootRoot {
                generation,
                role: RootRoleId::new(2).expect("fixture role"),
            },
            PermitIssuer::BootServiceSet { generation },
        );
        assert_eq!(
            classify_start_provenance(Some(generation), true, exact),
            Ok(true)
        );
    }

    #[test]
    fn root_classifier_rejects_issuer_subject_and_generation_drift() {
        let generation = BootGenerationId::new(7).expect("fixture generation");
        let role = RootRoleId::new(2).expect("fixture role");
        let bootroot = |subject_generation, issuer_generation| {
            classifier_start(
                ExecutionSubject::BootRoot {
                    generation: subject_generation,
                    role,
                },
                PermitIssuer::BootServiceSet {
                    generation: issuer_generation,
                },
            )
        };
        let stale_generation = BootGenerationId::new(8).expect("fixture stale generation");
        assert_eq!(
            classify_start_provenance(
                Some(generation),
                true,
                bootroot(stale_generation, generation)
            ),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            classify_start_provenance(
                Some(generation),
                true,
                bootroot(generation, stale_generation)
            ),
            Err(KernelStatus::StalePermit)
        );

        let wrong_issuer = classifier_start(
            ExecutionSubject::BootRoot { generation, role },
            PermitIssuer::Assembler {
                assembly: AssemblyRevision::new(3).expect("fixture assembly"),
            },
        );
        assert_eq!(
            classify_start_provenance(Some(generation), true, wrong_issuer),
            Err(KernelStatus::OperationDenied)
        );

        let wrong_subject = classifier_start(
            ExecutionSubject::User(UserId::new(11).expect("fixture user")),
            PermitIssuer::BootServiceSet { generation },
        );
        assert_eq!(
            classify_start_provenance(Some(generation), true, wrong_subject),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn formal_mm_deadline_admission_closes_pm_wake_race_before_registration() {
        let now = Deadline::new(10, 7);
        assert_eq!(
            validate_formal_mm_wait_deadline(Some(Deadline::new(30, 7)), now, Deadline::new(20, 7)),
            Ok(())
        );
        assert_eq!(
            validate_formal_mm_wait_deadline(Some(Deadline::new(20, 7)), now, Deadline::new(20, 7)),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            validate_formal_mm_wait_deadline(None, now, Deadline::new(20, 7)),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            validate_formal_mm_wait_deadline(Some(Deadline::new(30, 7)), now, Deadline::new(9, 7)),
            Ok(())
        );
        assert_eq!(
            validate_formal_mm_wait_deadline(Some(Deadline::new(30, 8)), now, Deadline::new(20, 7)),
            Err(KernelStatus::ClockEpochMismatch)
        );
    }

    #[test]
    fn formal_received_boot_root_identity_rejects_role_drift() {
        let generation = BootGenerationId::new(7).expect("fixture generation");
        let role = RootRoleId::new(
            shared::system_boot::C3_ROOT_ROLE_IDS
                [shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX as usize],
        )
        .expect("fixture role");
        let (process, sealed, identity) = sealed_boot_root_identity_fixture(generation, role);
        assert_eq!(
            validate_formal_received_boot_root_identity(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                identity,
                process,
                sealed,
                generation,
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
            ),
            Ok(())
        );
        let (other_process, other_sealed, other_identity) =
            sealed_boot_root_identity_fixture(generation, RootRoleId::new(2).unwrap());
        assert_eq!(
            validate_formal_received_boot_root_identity(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                other_identity,
                other_process,
                other_sealed,
                generation,
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
            ),
            Err(KernelStatus::StalePermit)
        );
        let drifted = ReceivedCallerIdentity {
            subject_role: RootRoleId::new(3).expect("fixture drifted role").raw(),
            ..identity
        };
        assert_eq!(
            validate_formal_received_boot_root_identity(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                drifted,
                process,
                sealed,
                generation,
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
            ),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn formal_rng_received_request_requires_entropy_and_canonical_fill_batch_wire() {
        let generation = BootGenerationId::new(7).unwrap();
        let role = RootRoleId::new(
            shared::system_boot::C3_ROOT_ROLE_IDS
                [shared::system_boot::C3_ENTROPY_ROOT_INDEX as usize],
        )
        .unwrap();
        let (_, _, identity) = sealed_boot_root_identity_fixture(generation, role);
        let buffer = RawHandle::new(9, 1, HandleType::Buffer).unwrap();
        let mut descriptor_words = [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize];
        descriptor_words[0] = 0;
        let mut attachments =
            [RawHandle::INVALID; shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize];
        attachments[0] = buffer;
        let envelope = ReceivedInvocationEnvelope {
            expects_reply: true,
            delegated: false,
            interface_revision: shared::entropy_source::ENTROPY_SOURCE_INTERFACE_REVISION,
            operation: shared::entropy_source::ENTROPY_SOURCE_OPERATION_FILL_BATCH,
            inline_count: 0,
            descriptor_word_count: 1,
            attachment_count: 1,
            delegation_depth: 0,
            deadline: AbsoluteDeadline::new(100, 3),
            call_slot: 1,
            call_generation: 1,
            audit_trace_epoch: 1,
            audit_trace_sequence: 1,
            endpoint_slot: 2,
            endpoint_generation: 1,
            endpoint_epoch: 1,
            origin: identity,
            current_sender: identity,
            inline_words: [0, 0],
            descriptor_words,
            attachments,
        };
        assert_eq!(
            validate_formal_provider_received_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
                shared::system_boot::C3_ENTROPY_ROOT_INDEX,
                envelope,
            ),
            Ok(())
        );
        assert_eq!(
            validate_formal_provider_received_request(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
                shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
                envelope,
            ),
            Err(KernelStatus::OperationDenied)
        );
        for malformed in [
            ReceivedInvocationEnvelope {
                operation: shared::block_service::BLOCK_SERVICE_OPERATION_WRITE,
                ..envelope
            },
            ReceivedInvocationEnvelope {
                inline_count: 1,
                inline_words: [1, 0],
                ..envelope
            },
            ReceivedInvocationEnvelope {
                descriptor_words: {
                    let mut words = descriptor_words;
                    words[0] = u64::MAX;
                    words
                },
                ..envelope
            },
            ReceivedInvocationEnvelope {
                attachments: [RawHandle::INVALID;
                    shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize],
                ..envelope
            },
        ] {
            assert_eq!(
                validate_formal_provider_received_request(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
                    shared::system_boot::C3_ENTROPY_ROOT_INDEX,
                    malformed,
                ),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }

    #[test]
    fn formal_mm_reply_decode_keeps_transport_and_provider_status_separate() {
        let reservation =
            shared::kernel_abi::VirtualLayoutReservationId::new(2, 3).expect("reservation");
        let reserved = shared::kernel_abi::InvocationResultEnvelope {
            transport_status: KernelStatus::Success,
            provider_status: shared::memory_service::MmSystemMemoryProviderStatus::Success as u32,
            delivery_status: KernelStatus::Success,
            result_attachment_count: 0,
            delivered_attachment_count: 0,
            inline_words: [reservation.raw(), 0x4000],
            attachments: [RawHandle::INVALID; shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize],
        };
        assert_eq!(
            shared::memory_service::MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
                reserved,
            ),
            Ok(shared::memory_service::MmSystemMemoryReply::Reserved {
                reservation,
                gva: 0x4000,
            })
        );

        let pending = shared::kernel_abi::InvocationResultEnvelope {
            provider_status: shared::memory_service::MmSystemMemoryProviderStatus::Pending as u32,
            inline_words: [0, 0],
            ..reserved
        };
        assert_eq!(
            shared::memory_service::MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
                pending,
            ),
            Ok(shared::memory_service::MmSystemMemoryReply::Failed(
                shared::memory_service::MmSystemMemoryProviderStatus::Pending,
            ))
        );
    }

    #[test]
    fn formal_mm_endpoint_identity_uses_local_table_and_published_provider_route() {
        let mut endpoints = SmallEndpoints::new();
        let mut waits = SmallWaits::new();
        let mut caller_table = SmallTable::new();
        let mut provider_table = SmallTable::new();
        let mut life = SmallLife::new(crate::lifecycle::NoopPublication::new());
        let provider = start_live_small(&mut life, 31);
        let identity = life.sealed_caller(provider).unwrap();
        for _ in 0..4 {
            provider_table
                .issue(
                    provider,
                    small_grant(
                        Rights::NONE,
                        Deadline::new(200, 1),
                        RevocationStamp::new(1, 1),
                    ),
                )
                .unwrap();
        }
        let (endpoint, _, provider_handle) = setup_mm_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        assert_eq!(
            provider_handle,
            shared::system_boot::mm_system_memory_endpoint_handle()
        );
        assert_ne!(provider_handle.decode().unwrap().slot, endpoint.slot);
        let capability = provider_table
            .resolve(
                provider_handle,
                HandleType::Endpoint,
                canonical_mm_provider_wait_rights(),
            )
            .unwrap();
        assert_eq!(capability.object, endpoint);
        let route = EndpointAuthority::new(&mut endpoints, &mut waits)
            .route(capability.object)
            .unwrap();
        assert_eq!(
            validate_formal_active_mm_endpoint_route(
                &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                route,
                provider,
                identity
            ),
            Ok(())
        );
        for field in 0..6 {
            let mut stale = route;
            match field {
                0 => stale.provider = object(HandleType::Process, provider.slot + 1),
                1 => stale.publication.interface_id[0] ^= 1,
                2 => stale.publication.interface_revision ^= 1,
                3 => stale.publication.operation_set_id ^= 1,
                4 => stale.publication.package_instance_id[0] ^= 1,
                5 => stale.publication.workspace_id[0] ^= 1,
                _ => unreachable!(),
            }
            assert_eq!(
                validate_formal_active_mm_endpoint_route(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    stale,
                    provider,
                    identity
                ),
                Err(KernelStatus::StalePermit),
            );
        }
    }

    #[test]
    fn formal_ordinary_provider_endpoint_routes_use_each_canonical_local_handle() {
        let providers = [
            (
                shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
                shared::system_boot::block_driver_service_endpoint_handle(),
                shared::block_service::BLOCK_SERVICE_INTERFACE_ID,
                shared::block_service::BLOCK_SERVICE_INTERFACE_REVISION,
                shared::block_service::BLOCK_SERVICE_OPERATION_SET_ID,
            ),
            (
                shared::system_boot::C3_RNG_DRIVER_ROOT_INDEX,
                shared::system_boot::rng_driver_source_endpoint_handle(),
                shared::entropy_source::ENTROPY_SOURCE_INTERFACE_ID,
                shared::entropy_source::ENTROPY_SOURCE_INTERFACE_REVISION,
                shared::entropy_source::ENTROPY_SOURCE_OPERATION_SET_ID,
            ),
            (
                shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
                shared::system_boot::raw_store_service_endpoint_handle(),
                shared::raw_store_service::RAW_STORE_SERVICE_INTERFACE_ID,
                shared::raw_store_service::RAW_STORE_SERVICE_INTERFACE_REVISION,
                shared::raw_store_service::RAW_STORE_SERVICE_OPERATION_SET_ID,
            ),
            (
                shared::system_boot::C3_ENTROPY_ROOT_INDEX,
                shared::system_boot::entropy_random_provider_handle(),
                shared::random_service::RANDOM_SERVICE_INTERFACE_ID,
                shared::random_service::RANDOM_SERVICE_INTERFACE_REVISION,
                shared::random_service::RANDOM_SERVICE_OPERATION_SET_ID,
            ),
        ];

        for (root_index, expected_handle, interface_id, interface_revision, operation_set_id) in
            providers
        {
            let mut endpoints = SmallEndpoints::new();
            let mut waits = SmallWaits::new();
            let mut provider_table = SmallTable::new();
            let mut life = SmallLife::new(crate::lifecycle::NoopPublication::new());
            let provider = start_live_small(&mut life, u64::from(root_index) + 31);
            let identity = life.sealed_caller(provider).unwrap();
            let expected_slot = expected_handle.decode().unwrap().slot;
            for slot in 0..expected_slot {
                provider_table
                    .issue(
                        object(HandleType::Process, 200 + slot),
                        small_grant(
                            Rights::NONE,
                            Deadline::new(200, 1),
                            RevocationStamp::new(1, 1),
                        ),
                    )
                    .unwrap();
            }
            let mut authority = EndpointAuthority::new(&mut endpoints, &mut waits);
            let endpoint = authority.create_unpublished(provider, 2).unwrap();
            let endpoint_revocation = authority.current_revocation(endpoint).unwrap();
            authority
                .publish_fixture(
                    endpoint,
                    provider,
                    EndpointPublication {
                        package_instance_id: [identity.package_instance.raw(), 0],
                        workspace_id: [identity.workspace.workspace.raw(), 0],
                        interface_id,
                        interface_revision,
                        operation_set_id,
                        invocation_policy_id: 8,
                    },
                )
                .unwrap();
            let provider_handle = provider_table
                .issue(
                    endpoint,
                    small_grant(
                        canonical_mm_provider_wait_rights(),
                        Deadline::new(200, 1),
                        endpoint_revocation,
                    ),
                )
                .unwrap();
            authority.retain(endpoint).unwrap();
            assert_eq!(provider_handle, expected_handle);
            assert_ne!(provider_handle.decode().unwrap().slot, endpoint.slot);

            let capability = provider_table
                .resolve(
                    provider_handle,
                    HandleType::Endpoint,
                    canonical_mm_provider_wait_rights(),
                )
                .unwrap();
            assert_eq!(capability.object, endpoint);
            let route = authority.route(endpoint).unwrap();
            assert_eq!(
                validate_formal_provider_endpoint_route(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    root_index,
                    provider_handle,
                    route,
                    provider,
                    identity,
                ),
                Ok(())
            );

            let expected_parts = provider_handle.decode().unwrap();
            let wrong_handle = RawHandle::new(
                expected_parts.slot ^ 1,
                expected_parts.generation,
                expected_parts.kind,
            )
            .unwrap();
            assert_eq!(
                validate_formal_provider_endpoint_route(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    root_index,
                    wrong_handle,
                    route,
                    provider,
                    identity,
                ),
                Err(KernelStatus::OperationDenied)
            );
            assert_eq!(
                validate_formal_provider_endpoint_route(
                    &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                    shared::system_boot::C3_PM_ROOT_INDEX,
                    provider_handle,
                    route,
                    provider,
                    identity,
                ),
                Err(KernelStatus::OperationDenied)
            );

            for field in 0..6 {
                let mut stale = route;
                match field {
                    0 => stale.provider = object(HandleType::Process, provider.slot + 1),
                    1 => stale.publication.interface_id[0] ^= 1,
                    2 => stale.publication.interface_revision ^= 1,
                    3 => stale.publication.operation_set_id ^= 1,
                    4 => stale.publication.package_instance_id[0] ^= 1,
                    5 => stale.publication.workspace_id[0] ^= 1,
                    _ => unreachable!(),
                }
                assert_eq!(
                    validate_formal_provider_endpoint_route(
                        &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
                        root_index,
                        provider_handle,
                        stale,
                        provider,
                        identity,
                    ),
                    Err(KernelStatus::StalePermit)
                );
            }
        }
    }

    #[test]
    fn formal_mm_op1_core_fixture_closes_start_receive_reply_wait_take_and_close() {
        let mut endpoints = SmallEndpoints::new();
        let mut waits = SmallWaits::new();
        let mut invocations = SmallInvocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = SmallReplies::new();
        let mut caller_table = SmallTable::new();
        let mut provider_table = SmallTable::new();
        let mut life = SmallLife::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live_small(&mut life, 30);
        let provider = start_live_small(&mut life, 31);
        let caller_thread = life.start_fact(caller).unwrap().thread;
        let thread = ThreadKey::new(caller_thread.slot, caller_thread.generation).unwrap();
        waits.bind_thread(thread).unwrap();
        let (_endpoint, caller_endpoint, provider_endpoint) = setup_mm_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let spec = MmDeviceLayoutSpec::new(2, 12, true).unwrap().to_word();
        let started = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            ipc.invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut NoExternalObjects,
                &MmPolicy,
                &life,
                invoke_request(caller, caller_endpoint, 1, spec),
                Deadline::new(1, 1),
            )
            .unwrap()
        };

        let (reply, received_call) = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let prepared = ipc
                .prepare_bounded_receive::<_, 12, 4, 6>(
                    &provider_table,
                    &NoExternalObjects,
                    provider_endpoint,
                    provider,
                    Deadline::new(2, 1),
                    RevocationStamp::new(40, 1),
                )
                .unwrap();
            let envelope = shared::kernel_abi::ReceivedInvocationEnvelope::decode(
                prepared.encoded_envelope().unwrap(),
            )
            .unwrap();
            assert_eq!(
                envelope.operation,
                MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT
            );
            assert_eq!(envelope.attachment_count, 0);
            match ipc.commit_bounded_receive(&mut provider_table, &NoExternalObjects, prepared) {
                crate::ipc_core::ReceiveResult::Delivered { reply, call, .. } => (reply, call),
                other => panic!("canonical op1 must be delivered: {other:?}"),
            }
        };
        assert_eq!(received_call, started.call);

        let reservation =
            shared::kernel_abi::VirtualLayoutReservationId::new(2, 3).expect("reservation");
        {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let mut prepared = ipc
                .prepare_reply_attempt(
                    &mut provider_table,
                    &mut caller_table,
                    &mut NoExternalObjects,
                    reply,
                    crate::ipc_core::ReplyRequest {
                        provider,
                        now: Deadline::new(3, 1),
                        provider_status:
                            shared::memory_service::MmSystemMemoryProviderStatus::Success as u32,
                        inline: [reservation.raw(), 0x4000],
                        descriptor: RawHandle::INVALID,
                        attachment_count: 0,
                    },
                )
                .unwrap();
            ipc.commit_reply_preterminal(
                &mut provider_table,
                &mut caller_table,
                &mut NoExternalObjects,
                &mut prepared,
            );
            let commit = ipc.commit_reply_terminal(
                &mut provider_table,
                &mut caller_table,
                &mut NoExternalObjects,
                prepared,
            );
            assert_eq!(commit.invocation_status, KernelStatus::Success);
        }

        let terminal = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            commit_formal_ordinary_invocation_wait_with_ipc(
                &caller_table,
                &NoExternalObjects,
                &mut ipc,
                thread,
                wait_one_request(started.invocation, 0, Deadline::new(100, 1)),
                Deadline::new(4, 1),
                None,
                None,
            )
            .unwrap()
        };
        assert!(matches!(
            terminal,
            FormalOrdinaryWaitCommit::Immediate(TrapResultWords {
                words: [status, _, 1, readiness],
            }) if status == KernelStatus::Success as u64
                && readiness == pack_wait_observation(0, INVOCATION_TERMINAL)
        ));

        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let prepared = ipc
            .prepare_take_result_delivery(
                &caller_table,
                &mut NoExternalObjects,
                started.invocation,
                Deadline::new(4, 1),
            )
            .unwrap();
        let (encoded, encoded_len) =
            ipc.commit_take_result_delivery(&mut caller_table, &mut NoExternalObjects, prepared);
        let envelope =
            shared::kernel_abi::InvocationResultEnvelope::decode(&encoded[..encoded_len]).unwrap();
        assert_eq!(envelope.result_attachment_count, 0);
        assert_eq!(envelope.delivered_attachment_count, 0);
        assert_eq!(
            shared::memory_service::MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
                envelope,
            ),
            Ok(shared::memory_service::MmSystemMemoryReply::Reserved {
                reservation,
                gva: 0x4000,
            })
        );
        let close = ipc
            .prepare_invocation_close(&caller_table, started.invocation)
            .unwrap();
        ipc.commit_invocation_close(&mut caller_table, &mut NoExternalObjects, close);
        assert!(matches!(
            caller_table.resolve(started.invocation, HandleType::Invocation, Rights::NONE),
            Err(KernelStatus::StaleHandle)
        ));
    }

    #[test]
    fn formal_block_describe_core_fixture_closes_no_attachment_transaction() {
        let mut endpoints = SmallEndpoints::new();
        let mut waits = SmallWaits::new();
        let mut invocations = SmallInvocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = SmallReplies::new();
        let mut caller_table = SmallTable::new();
        let mut provider_table = SmallTable::new();
        let mut life = SmallLife::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live_small(&mut life, 30);
        let provider = start_live_small(&mut life, 31);
        let caller_thread = life.start_fact(caller).unwrap().thread;
        let thread = ThreadKey::new(caller_thread.slot, caller_thread.generation).unwrap();
        waits.bind_thread(thread).unwrap();
        let provider_identity = life.sealed_caller(provider).unwrap();
        let publication = EndpointPublication {
            package_instance_id: [provider_identity.package_instance.raw(), 0],
            workspace_id: [provider_identity.workspace.workspace.raw(), 0],
            interface_id: shared::block_service::BLOCK_SERVICE_INTERFACE_ID,
            interface_revision: shared::block_service::BLOCK_SERVICE_INTERFACE_REVISION,
            operation_set_id: shared::block_service::BLOCK_SERVICE_OPERATION_SET_ID,
            invocation_policy_id: 8,
        };
        let (endpoint, caller_endpoint, provider_endpoint) = setup_test_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            publication,
        );
        let started = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            ipc.invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut NoExternalObjects,
                &MmPolicy,
                &life,
                invoke_request_with_operation(
                    caller,
                    caller_endpoint,
                    describe_block_namespace_request(),
                    1,
                ),
                Deadline::new(1, 1),
            )
            .unwrap()
        };
        let invocation = caller_table
            .resolve(started.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        let caller_identity = life.sealed_caller(caller).unwrap();
        let route = EndpointAuthority::new(&mut endpoints, &mut waits)
            .route(endpoint)
            .unwrap();

        let (reply, received_call) = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let prepared = ipc
                .prepare_bounded_receive::<_, 12, 4, 6>(
                    &provider_table,
                    &NoExternalObjects,
                    provider_endpoint,
                    provider,
                    Deadline::new(2, 1),
                    RevocationStamp::new(40, 1),
                )
                .unwrap();
            let envelope = shared::kernel_abi::ReceivedInvocationEnvelope::decode(
                prepared.encoded_envelope().unwrap(),
            )
            .unwrap();
            assert_eq!(
                shared::block_service::BlockEndpointRequest::decode(envelope),
                Ok(shared::block_service::BlockEndpointRequest::DescribeNamespace)
            );
            assert_eq!(envelope.attachment_count, 0);
            match ipc.commit_bounded_receive(&mut provider_table, &NoExternalObjects, prepared) {
                crate::ipc_core::ReceiveResult::Delivered { reply, call, .. } => (reply, call),
                other => panic!("canonical block DescribeNamespace must be delivered: {other:?}"),
            }
        };
        assert_eq!(received_call, started.call);

        {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let mut prepared = ipc
                .prepare_reply_attempt(
                    &mut provider_table,
                    &mut caller_table,
                    &mut NoExternalObjects,
                    reply,
                    crate::ipc_core::ReplyRequest {
                        provider,
                        now: Deadline::new(3, 1),
                        provider_status: shared::block_service::BlockServiceProviderStatus::Success
                            as u32,
                        inline: [65_536, 4096],
                        descriptor: RawHandle::INVALID,
                        attachment_count: 0,
                    },
                )
                .unwrap();
            ipc.commit_reply_preterminal(
                &mut provider_table,
                &mut caller_table,
                &mut NoExternalObjects,
                &mut prepared,
            );
            let commit = ipc.commit_reply_terminal(
                &mut provider_table,
                &mut caller_table,
                &mut NoExternalObjects,
                prepared,
            );
            assert_eq!(commit.invocation_status, KernelStatus::Success);
        }

        let authority = InvocationAuthority::new(&mut invocations, &mut waits);
        let immutable_request = authority.request(invocation).unwrap();
        let reply_binding = authority.reply_binding(invocation).unwrap();
        let context = authority.call_context(invocation).unwrap();
        let audit = authority.audit_binding(invocation).unwrap();
        let expects_reply = authority.expects_reply(invocation).unwrap();
        let bulk = authority.bulk_terminal_disposition(invocation).unwrap();
        validate_formal_ordinary_invocation_wait_provenance(
            &crate::boot_generation_ledger::runtime_role_fixture_for_test(None),
            shared::system_boot::C3_RAW_STORE_ROOT_INDEX,
            shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
            caller_identity,
            route,
            provider_identity,
            endpoint,
            reply_binding,
            context,
            audit,
            immutable_request,
            expects_reply,
            bulk,
        )
        .unwrap();
        assert_eq!(bulk, BulkTerminalDisposition::NoBulk);

        let terminal = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            commit_formal_ordinary_invocation_wait_with_ipc(
                &caller_table,
                &NoExternalObjects,
                &mut ipc,
                thread,
                wait_one_request(started.invocation, 0, Deadline::new(100, 1)),
                Deadline::new(4, 1),
                None,
                None,
            )
            .unwrap()
        };
        assert!(matches!(terminal, FormalOrdinaryWaitCommit::Immediate(_)));

        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let prepared = ipc
            .prepare_take_result_delivery(
                &caller_table,
                &mut NoExternalObjects,
                started.invocation,
                Deadline::new(4, 1),
            )
            .unwrap();
        let (encoded, encoded_len) =
            ipc.commit_take_result_delivery(&mut caller_table, &mut NoExternalObjects, prepared);
        let envelope =
            shared::kernel_abi::InvocationResultEnvelope::decode(&encoded[..encoded_len]).unwrap();
        assert_eq!(envelope.result_attachment_count, 0);
        assert_eq!(envelope.delivered_attachment_count, 0);
        assert_eq!(
            shared::block_service::BlockNamespaceReply::decode(envelope),
            Ok(shared::block_service::BlockNamespaceReply::success(65_536, 4096).unwrap())
        );
        let close = ipc
            .prepare_invocation_close(&caller_table, started.invocation)
            .unwrap();
        ipc.commit_invocation_close(&mut caller_table, &mut NoExternalObjects, close);
        assert!(matches!(
            caller_table.resolve(started.invocation, HandleType::Invocation, Rights::NONE),
            Err(KernelStatus::StaleHandle)
        ));
    }

    #[test]
    fn formal_active_mm_deadline_reply_outer_snapshot_follows_move_cleanup() {
        let mut endpoints = SmallEndpoints::new();
        let mut waits = SmallWaits::new();
        let mut invocations = SmallInvocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = SmallReplies::new();
        let mut caller_table = SmallTable::new();
        let mut provider_table = SmallTable::new();
        let mut life = SmallLife::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live_small(&mut life, 30);
        let provider = start_live_small(&mut life, 31);
        let (_endpoint, caller_endpoint, provider_endpoint) = setup_mm_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let descriptor_object = object(HandleType::Buffer, 141);
        let moved_object = object(HandleType::File, 142);
        let revocation = RevocationStamp::new(50, 1);
        let descriptor = provider_table
            .issue(
                descriptor_object,
                small_grant(BUFFER_READ, Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let moved = provider_table
            .issue(
                moved_object,
                small_grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let mut objects = ReplyBulkObjects::new(
            descriptor_object,
            moved_object,
            move_result_attachment(moved),
        );
        let spec = MmDeviceLayoutSpec::new(2, 12, true).unwrap().to_word();
        let started = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            ipc.invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &MmPolicy,
                &life,
                invoke_request(caller, caller_endpoint, 141, spec),
                Deadline::new(1, 1),
            )
            .unwrap()
        };
        let reply = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let prepared = ipc
                .prepare_bounded_receive::<_, 12, 4, 6>(
                    &provider_table,
                    &objects,
                    provider_endpoint,
                    provider,
                    Deadline::new(2, 1),
                    RevocationStamp::new(40, 141),
                )
                .unwrap();
            match ipc.commit_bounded_receive(&mut provider_table, &objects, prepared) {
                crate::ipc_core::ReceiveResult::Delivered { reply, .. } => reply,
                other => panic!("deadline fixture must deliver the invocation: {other:?}"),
            }
        };

        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let mut prepared = ipc
            .prepare_reply_attempt(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                crate::ipc_core::ReplyRequest {
                    provider,
                    now: Deadline::new(100, 1),
                    provider_status: 0,
                    inline: [0; 2],
                    descriptor,
                    attachment_count: 1,
                },
            )
            .unwrap();
        let outer_provider_snapshot = provider_table.snapshot_id();
        let outer_caller_snapshot = caller_table.snapshot_id();
        assert_eq!(caller_table.pending(), 0);
        assert!(provider_table
            .resolve(moved, HandleType::File, Rights::from_bits(1))
            .is_ok());
        assert_eq!(
            revalidate_active_mm_reply_outer_fixture(
                &mut ipc,
                &provider_table,
                &caller_table,
                outer_provider_snapshot,
                outer_caller_snapshot,
                &prepared,
            ),
            Ok(())
        );
        ipc.commit_reply_preterminal(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            &mut prepared,
        );
        let committed = ipc.commit_reply_terminal(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            prepared,
        );
        assert_eq!(committed.invocation_status, KernelStatus::DeadlineExceeded);
        assert_eq!(caller_table.pending(), 0);
        assert!(provider_table
            .resolve(moved, HandleType::File, Rights::from_bits(1))
            .is_ok());
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation)
                .unwrap()
                .transport,
            KernelStatus::DeadlineExceeded
        );
    }

    #[test]
    fn formal_active_mm_already_completed_reply_outer_snapshot_follows_move_cleanup() {
        let mut endpoints = SmallEndpoints::new();
        let mut waits = SmallWaits::new();
        let mut invocations = SmallInvocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = SmallReplies::new();
        let mut caller_table = SmallTable::new();
        let mut provider_table = SmallTable::new();
        let mut life = SmallLife::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live_small(&mut life, 30);
        let provider = start_live_small(&mut life, 31);
        let (_endpoint, caller_endpoint, provider_endpoint) = setup_mm_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let descriptor_object = object(HandleType::Buffer, 143);
        let moved_object = object(HandleType::File, 144);
        let revocation = RevocationStamp::new(50, 1);
        let descriptor = provider_table
            .issue(
                descriptor_object,
                small_grant(BUFFER_READ, Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let moved = provider_table
            .issue(
                moved_object,
                small_grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let mut objects = ReplyBulkObjects::new(
            descriptor_object,
            moved_object,
            move_result_attachment(moved),
        );
        let spec = MmDeviceLayoutSpec::new(2, 12, true).unwrap().to_word();
        let started = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            ipc.invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &MmPolicy,
                &life,
                invoke_request(caller, caller_endpoint, 143, spec),
                Deadline::new(1, 1),
            )
            .unwrap()
        };
        let reply = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let prepared = ipc
                .prepare_bounded_receive::<_, 12, 4, 6>(
                    &provider_table,
                    &objects,
                    provider_endpoint,
                    provider,
                    Deadline::new(2, 1),
                    RevocationStamp::new(40, 143),
                )
                .unwrap();
            match ipc.commit_bounded_receive(&mut provider_table, &objects, prepared) {
                crate::ipc_core::ReceiveResult::Delivered { reply, .. } => reply,
                other => panic!("already-completed fixture must deliver the invocation: {other:?}"),
            }
        };
        {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            ipc.cancel(
                &caller_table,
                &mut provider_table,
                &mut objects,
                started.invocation,
                Deadline::new(3, 1),
            )
            .unwrap();
        }

        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let mut prepared = ipc
            .prepare_reply_attempt(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                crate::ipc_core::ReplyRequest {
                    provider,
                    now: Deadline::new(4, 1),
                    provider_status: 0,
                    inline: [0; 2],
                    descriptor,
                    attachment_count: 1,
                },
            )
            .unwrap();
        let outer_provider_snapshot = provider_table.snapshot_id();
        let outer_caller_snapshot = caller_table.snapshot_id();
        assert_eq!(caller_table.pending(), 0);
        assert!(provider_table
            .resolve(moved, HandleType::File, Rights::from_bits(1))
            .is_ok());
        assert_eq!(
            revalidate_active_mm_reply_outer_fixture(
                &mut ipc,
                &provider_table,
                &caller_table,
                outer_provider_snapshot,
                outer_caller_snapshot,
                &prepared,
            ),
            Ok(())
        );
        ipc.commit_reply_preterminal(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            &mut prepared,
        );
        let committed = ipc.commit_reply_terminal(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            prepared,
        );
        assert_eq!(committed.invocation_status, KernelStatus::AlreadyCompleted);
        assert_eq!(caller_table.pending(), 0);
        assert!(provider_table
            .resolve(moved, HandleType::File, Rights::from_bits(1))
            .is_ok());
        assert!(matches!(
            provider_table.resolve(reply, HandleType::Reply, crate::reply::REPLY_USE),
            Err(KernelStatus::StaleHandle)
        ));
    }

    #[test]
    fn formal_mm_op4_reply_take_result_delegates_one_buffer_and_preserves_mm_source() {
        let mut endpoints = SmallEndpoints::new();
        let mut waits = SmallWaits::new();
        let mut invocations = SmallInvocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = SmallReplies::new();
        let mut caller_table = SmallTable::new();
        let mut provider_table = SmallTable::new();
        let mut life = SmallLife::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live_small(&mut life, 30);
        let provider = start_live_small(&mut life, 31);
        let (_endpoint, caller_endpoint, provider_endpoint) = setup_mm_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let source_buffer = object(HandleType::Buffer, 87);
        let descriptor_buffer = object(HandleType::Buffer, 88);
        let source_handle = provider_table
            .issue(
                source_buffer,
                small_grant(
                    BUFFER_READ_WRITE,
                    Deadline::new(200, 1),
                    RevocationStamp::new(50, 1),
                ),
            )
            .unwrap();
        let descriptor = provider_table
            .issue(
                descriptor_buffer,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(200, 1), 0, 0),
                    RevocationStamp::new(50, 1),
                ),
            )
            .unwrap();
        let mut objects = ReplyBulkObjects::new(
            descriptor_buffer,
            source_buffer,
            exact_delegate_attachment(source_handle),
        );
        let request = acquire_bulk_buffer_window_request(
            2,
            shared::kernel_abi::BulkBufferProfileKey::new(17)
                .unwrap()
                .raw(),
        );
        let started = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            ipc.invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &MmPolicy,
                &life,
                invoke_request_with_operation(caller, caller_endpoint, request, 2),
                Deadline::new(1, 1),
            )
            .unwrap()
        };
        let reply = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let prepared = ipc
                .prepare_bounded_receive::<_, 12, 4, 6>(
                    &provider_table,
                    &objects,
                    provider_endpoint,
                    provider,
                    Deadline::new(2, 1),
                    RevocationStamp::new(40, 2),
                )
                .unwrap();
            let envelope = shared::kernel_abi::ReceivedInvocationEnvelope::decode(
                prepared.encoded_envelope().unwrap(),
            )
            .unwrap();
            assert_eq!(
                envelope.operation,
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW
            );
            assert_eq!(envelope.attachment_count, 0);
            match ipc.commit_bounded_receive(&mut provider_table, &objects, prepared) {
                crate::ipc_core::ReceiveResult::Delivered { reply, .. } => reply,
                other => panic!("canonical op4 must be delivered: {other:?}"),
            }
        };

        let source_before = *provider_table
            .resolve(source_handle, HandleType::Buffer, BUFFER_READ_WRITE)
            .unwrap();
        {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let mut prepared = ipc
                .prepare_reply_attempt(
                    &mut provider_table,
                    &mut caller_table,
                    &mut objects,
                    reply,
                    crate::ipc_core::ReplyRequest {
                        provider,
                        now: Deadline::new(3, 1),
                        provider_status:
                            shared::memory_service::MmSystemMemoryProviderStatus::Success as u32,
                        inline: [0x8000, 0x4000],
                        descriptor,
                        attachment_count: 1,
                    },
                )
                .unwrap();
            ipc.commit_reply_preterminal(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                &mut prepared,
            );
            let commit = ipc.commit_reply_terminal(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                prepared,
            );
            assert_eq!(commit.invocation_status, KernelStatus::Success);
        }

        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let prepared = ipc
            .prepare_take_result_delivery(
                &caller_table,
                &mut objects,
                started.invocation,
                Deadline::new(4, 1),
            )
            .unwrap();
        let preview =
            shared::kernel_abi::InvocationResultEnvelope::decode(prepared.encoded()).unwrap();
        assert_eq!(preview.result_attachment_count, 1);
        assert_eq!(preview.delivered_attachment_count, 1);
        let (encoded, encoded_len) =
            ipc.commit_take_result_delivery(&mut caller_table, &mut objects, prepared);
        let envelope =
            shared::kernel_abi::InvocationResultEnvelope::decode(&encoded[..encoded_len]).unwrap();
        let child = envelope.attachments[0];
        assert_eq!(
            shared::memory_service::MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                envelope,
            ),
            Ok(
                shared::memory_service::MmSystemMemoryReply::BulkBufferWindow {
                    buffer: child,
                    gva: 0x8000,
                    length: 0x4000,
                }
            )
        );
        let child_capability = *caller_table
            .resolve(child, HandleType::Buffer, BUFFER_READ_WRITE)
            .unwrap();
        assert_eq!(child_capability.object, source_buffer);
        assert_eq!(
            child_capability.grant.bounds.rights,
            source_before.grant.bounds.rights
        );
        assert_eq!(
            child_capability.grant.bounds.deadline,
            source_before.grant.bounds.deadline
        );
        assert_eq!(
            child_capability.grant.bounds.operation_budget_ceiling,
            source_before.grant.bounds.operation_budget_ceiling
        );
        assert_eq!(child_capability.grant.bounds.delegation_depth, 0);
        assert_eq!(
            *provider_table
                .resolve(source_handle, HandleType::Buffer, BUFFER_READ_WRITE)
                .unwrap(),
            source_before
        );
    }

    #[test]
    fn formal_mm_op3_reply_take_result_delegates_exact_dma_window_and_preserves_mm_source() {
        let mut endpoints = SmallEndpoints::new();
        let mut waits = SmallWaits::new();
        let mut invocations = SmallInvocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = SmallReplies::new();
        let mut caller_table = SmallTable::new();
        let mut provider_table = SmallTable::new();
        let mut life = SmallLife::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live_small(&mut life, 30);
        let provider = start_live_small(&mut life, 31);
        let (_endpoint, caller_endpoint, provider_endpoint) = setup_mm_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let source_buffer = object(HandleType::Buffer, 91);
        let descriptor_buffer = object(HandleType::Buffer, 92);
        let source_handle = provider_table
            .issue(
                source_buffer,
                small_grant(
                    BUFFER_BIND_DMA,
                    Deadline::new(200, 1),
                    RevocationStamp::new(50, 1),
                ),
            )
            .unwrap();
        let descriptor = provider_table
            .issue(
                descriptor_buffer,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(200, 1), 0, 0),
                    RevocationStamp::new(50, 1),
                ),
            )
            .unwrap();
        let mut objects = ReplyBulkObjects::new(
            descriptor_buffer,
            source_buffer,
            exact_delegate_attachment(source_handle),
        );
        let request = acquire_pinned_dma_window_request(
            2,
            shared::system_boot::BLOCK_DRIVER_DMA_PROFILE_KEY.raw(),
        );
        let started = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            ipc.invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &MmPolicy,
                &life,
                invoke_request_with_operation(caller, caller_endpoint, request, 2),
                Deadline::new(1, 1),
            )
            .unwrap()
        };
        let reply = {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let prepared = ipc
                .prepare_bounded_receive::<_, 12, 4, 6>(
                    &provider_table,
                    &objects,
                    provider_endpoint,
                    provider,
                    Deadline::new(2, 1),
                    RevocationStamp::new(40, 3),
                )
                .unwrap();
            let envelope = shared::kernel_abi::ReceivedInvocationEnvelope::decode(
                prepared.encoded_envelope().unwrap(),
            )
            .unwrap();
            assert_eq!(
                envelope.operation,
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW
            );
            match ipc.commit_bounded_receive(&mut provider_table, &objects, prepared) {
                crate::ipc_core::ReceiveResult::Delivered { reply, .. } => reply,
                other => panic!("canonical op3 must be delivered: {other:?}"),
            }
        };
        let source_before = *provider_table
            .resolve(source_handle, HandleType::Buffer, BUFFER_BIND_DMA)
            .unwrap();
        validate_formal_mm_exact_result_descriptor(
            &provider_table,
            &objects,
            descriptor,
            source_handle,
            source_buffer,
            Deadline::new(3, 1),
        )
        .unwrap();
        {
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let mut scoped = FormalMmReplyExactResultObjects {
                inner: &mut objects,
                exact_source: source_buffer,
            };
            let mut prepared = ipc
                .prepare_reply_attempt(
                    &mut provider_table,
                    &mut caller_table,
                    &mut scoped,
                    reply,
                    crate::ipc_core::ReplyRequest {
                        provider,
                        now: Deadline::new(3, 1),
                        provider_status:
                            shared::memory_service::MmSystemMemoryProviderStatus::Success as u32,
                        inline: [0xa000, 0x2000],
                        descriptor,
                        attachment_count: 1,
                    },
                )
                .unwrap();
            ipc.commit_reply_preterminal(
                &mut provider_table,
                &mut caller_table,
                &mut scoped,
                &mut prepared,
            );
            let commit = ipc.commit_reply_terminal(
                &mut provider_table,
                &mut caller_table,
                &mut scoped,
                prepared,
            );
            assert_eq!(commit.invocation_status, KernelStatus::Success);
        }

        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let prepared = ipc
            .prepare_take_result_delivery(
                &caller_table,
                &mut objects,
                started.invocation,
                Deadline::new(4, 1),
            )
            .unwrap();
        let preview =
            shared::kernel_abi::InvocationResultEnvelope::decode(prepared.encoded()).unwrap();
        assert_eq!(preview.result_attachment_count, 1);
        assert_eq!(preview.delivered_attachment_count, 1);
        let preview_handle = preview.attachments[0];
        let (encoded, encoded_len) =
            ipc.commit_take_result_delivery(&mut caller_table, &mut objects, prepared);
        let envelope =
            shared::kernel_abi::InvocationResultEnvelope::decode(&encoded[..encoded_len]).unwrap();
        assert_eq!(envelope.attachments[0], preview_handle);
        assert_eq!(
            shared::memory_service::MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
                envelope,
            ),
            Ok(
                shared::memory_service::MmSystemMemoryReply::PinnedDmaWindow {
                    buffer: preview_handle,
                    gva: 0xa000,
                    length: 0x2000,
                }
            )
        );
        let child_capability = *caller_table
            .resolve(preview_handle, HandleType::Buffer, BUFFER_BIND_DMA)
            .unwrap();
        assert_eq!(child_capability.object, source_buffer);
        assert_eq!(child_capability.grant.bounds.rights, BUFFER_BIND_DMA);
        assert_eq!(child_capability.grant.bounds.delegation_depth, 0);
        assert_eq!(
            *provider_table
                .resolve(source_handle, HandleType::Buffer, BUFFER_BIND_DMA)
                .unwrap(),
            source_before
        );
    }

    #[test]
    fn formal_active_mm_bulk_result_descriptor_rejects_non_exact_delegate_and_requested_drift() {
        let mut life = SmallLife::new(crate::lifecycle::NoopPublication::new());
        let owner = start_live_small(&mut life, 30);
        let provider = start_live_small(&mut life, 31);
        let source_buffer = object(HandleType::Buffer, 87);
        let descriptor_buffer = object(HandleType::Buffer, 88);
        let mut table = SmallTable::new();
        let source_handle = table
            .issue(
                source_buffer,
                small_grant(
                    BUFFER_READ_WRITE,
                    Deadline::new(200, 1),
                    RevocationStamp::new(50, 1),
                ),
            )
            .unwrap();
        let source_capability = *table
            .resolve(source_handle, HandleType::Buffer, BUFFER_READ_WRITE)
            .unwrap();
        let proof = FormalMmBulkResultProof {
            source_handle,
            source_object: source_buffer,
            source_capability,
            binding: dummy_bulk_binding(owner, provider),
        };
        for mode in [
            TransferMode::Move,
            TransferMode::Borrow,
            TransferMode::Delegate,
        ] {
            let mut bad = exact_delegate_attachment(source_handle);
            bad.transfer_mode = mode as u8;
            let objects = ReplyBulkObjects::new(descriptor_buffer, source_buffer, bad);
            let descriptor = table
                .issue(
                    descriptor_buffer,
                    GrantCeiling::new(
                        GrantBounds::new(BUFFER_READ, Deadline::new(200, 1), 0, 0),
                        RevocationStamp::new(50, 1),
                    ),
                )
                .unwrap();
            assert_eq!(
                validate_formal_mm_exact_result_descriptor(
                    &table,
                    &objects,
                    descriptor,
                    proof.source_handle,
                    proof.source_object,
                    Deadline::new(3, 1),
                ),
                Err(KernelStatus::InvalidDescriptor)
            );
        }

        let mut bad = exact_delegate_attachment(source_handle);
        bad.rights = BUFFER_READ.bits();
        let objects = ReplyBulkObjects::new(descriptor_buffer, source_buffer, bad);
        let descriptor = table
            .issue(
                descriptor_buffer,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(200, 1), 0, 0),
                    RevocationStamp::new(50, 1),
                ),
            )
            .unwrap();
        assert_eq!(
            validate_formal_mm_exact_result_descriptor(
                &table,
                &objects,
                descriptor,
                proof.source_handle,
                proof.source_object,
                Deadline::new(3, 1),
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn formal_active_mm_bulk_result_descriptor_rejects_source_self_descriptor() {
        let mut life = SmallLife::new(crate::lifecycle::NoopPublication::new());
        let owner = start_live_small(&mut life, 30);
        let provider = start_live_small(&mut life, 31);
        let source_buffer = object(HandleType::Buffer, 87);
        let mut table = SmallTable::new();
        let source_handle = table
            .issue(
                source_buffer,
                small_grant(
                    BUFFER_READ_WRITE,
                    Deadline::new(200, 1),
                    RevocationStamp::new(50, 1),
                ),
            )
            .unwrap();
        let source_capability = *table
            .resolve(source_handle, HandleType::Buffer, BUFFER_READ_WRITE)
            .unwrap();
        let proof = FormalMmBulkResultProof {
            source_handle,
            source_object: source_buffer,
            source_capability,
            binding: dummy_bulk_binding(owner, provider),
        };
        let objects = ReplyBulkObjects::new(
            source_buffer,
            source_buffer,
            exact_delegate_attachment(source_handle),
        );
        assert_eq!(
            validate_formal_mm_exact_result_descriptor(
                &table,
                &objects,
                source_handle,
                proof.source_handle,
                proof.source_object,
                Deadline::new(3, 1),
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn formal_active_mm_bulk_result_descriptor_rejects_other_bulk_buffer_descriptor() {
        let mut life = SmallLife::new(crate::lifecycle::NoopPublication::new());
        let owner = start_live_small(&mut life, 30);
        let provider = start_live_small(&mut life, 31);
        let source_buffer = object(HandleType::Buffer, 87);
        let descriptor_buffer = object(HandleType::Buffer, 88);
        let mut table = SmallTable::new();
        let source_handle = table
            .issue(
                source_buffer,
                small_grant(
                    BUFFER_READ_WRITE,
                    Deadline::new(200, 1),
                    RevocationStamp::new(50, 1),
                ),
            )
            .unwrap();
        let descriptor_handle = table
            .issue(
                descriptor_buffer,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(200, 1), 0, 0),
                    RevocationStamp::new(50, 1),
                ),
            )
            .unwrap();
        let source_capability = *table
            .resolve(source_handle, HandleType::Buffer, BUFFER_READ_WRITE)
            .unwrap();
        let proof = FormalMmBulkResultProof {
            source_handle,
            source_object: source_buffer,
            source_capability,
            binding: dummy_bulk_binding(owner, provider),
        };
        let objects = ReplyBulkObjects::new_with_descriptor_bulk(
            descriptor_buffer,
            source_buffer,
            true,
            exact_delegate_attachment(source_handle),
        );
        assert_eq!(
            validate_formal_mm_exact_result_descriptor(
                &table,
                &objects,
                descriptor_handle,
                proof.source_handle,
                proof.source_object,
                Deadline::new(3, 1),
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn formal_ordinary_take_result_uses_delivery_prepare_and_commit_seams() {
        let source = include_str!("production_runtime.rs");
        let preflight = {
            let start = source
                .find("pub(crate) unsafe fn preflight_formal_ordinary_invocation_take_result")
                .unwrap();
            let end = source[start..]
                .find("pub(crate) unsafe fn abort_formal_ordinary_invocation_take_result")
                .map(|offset| start + offset)
                .unwrap();
            &source[start..end]
        };
        assert!(preflight.contains("prepare_take_result_delivery("));
        let revalidate = {
            let start = source
                .find("pub(crate) unsafe fn revalidate_formal_ordinary_invocation_take_result")
                .unwrap();
            let end = source[start..]
                .find("pub(crate) unsafe fn commit_formal_ordinary_invocation_take_result")
                .map(|offset| start + offset)
                .unwrap();
            &source[start..end]
        };
        assert!(revalidate.contains("prepare_take_result_delivery("));
        let commit = {
            let start = source
                .find("pub(crate) unsafe fn commit_formal_ordinary_invocation_take_result")
                .unwrap();
            let end = source[start..]
                .find("pub(crate) unsafe fn preflight_formal_ordinary_invocation_close")
                .map(|offset| start + offset)
                .unwrap();
            &source[start..end]
        };
        assert!(commit.contains("commit_take_result_delivery("));
        assert!(!commit.contains("commit_take_result(table,"));
    }

    #[test]
    fn formal_active_mm_reply_revalidate_uses_snapshot_revalidate_without_reprepare() {
        let source = include_str!("production_runtime.rs");
        let start = source
            .find("pub(crate) unsafe fn revalidate_formal_active_provider_reply")
            .unwrap();
        let end = source[start..]
            .find("pub(crate) unsafe fn commit_formal_active_provider_reply")
            .map(|offset| start + offset)
            .unwrap();
        let route = &source[start..end];
        assert!(route.contains("validate_formal_mm_bulk_result_proof("));
        assert!(route.contains("lifecycle.revalidate_reply_with_bulk_terminal("));
        assert!(!route.contains("prepare_reply_attempt("));
    }

    #[test]
    fn formal_active_mm_reply_revalidate_uses_operation_phase_for_delegated_results() {
        let source = include_str!("production_runtime.rs");
        let start = source
            .find("pub(crate) unsafe fn revalidate_formal_active_provider_reply")
            .unwrap();
        let end = source[start..]
            .find("pub(crate) unsafe fn commit_formal_active_provider_reply")
            .map(|offset| start + offset)
            .unwrap();
        let route = &source[start..end];
        assert!(route.contains("prepared.operation =="));
        assert!(route.contains("MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW"));
        assert!(route.contains("MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW"));
        assert!(route.contains("prepared.delegated_result"));
        assert!(route.contains("ledger.active_pre_ready_root_runtime_facts(caller_start)?"));
        assert!(route.contains("ledger.active_bulk_window_owner_runtime_facts(caller_start)?"));
        assert!(route.contains("ledger.active_started_root_runtime_facts(caller_start)?"));
    }

    #[test]
    fn formal_active_mm_bulk_result_proof_keeps_live_root_profile_route_and_binding_checks() {
        let source = include_str!("production_runtime.rs");
        let start = source
            .find("fn validate_formal_mm_bulk_result_proof")
            .unwrap();
        let end = source[start..]
            .find("fn validate_formal_mm_pinned_dma_result_proof")
            .map(|offset| start + offset)
            .unwrap();
        let proof = &source[start..end];

        assert!(proof.contains("formal_ordinary_root_allows_memory_operation("));
        assert!(proof.contains("active_bulk_window_owner_runtime_facts(caller_start)"));
        assert!(proof.contains("active_ready_root_runtime_facts(provider_start)"));
        assert!(proof.contains(".bulk_profile_binding(active, caller_root_index, profile_key)"));
        assert!(proof.contains(".route(endpoint_capability.object)?"));
        assert!(proof.contains("let (provider_blueprint, provider_receipt) ="));
        assert!(proof.contains(
            ".derive_bulk_provider_mapping_for_binding(\n            &runtime.lifecycle,\n            caller_blueprint,\n            owner_mapping,\n            sealed,\n            provider_blueprint,\n            provider_start,\n            downstream_route,\n            found_binding.provider_reservation(),\n            found_binding.provider_mapping().base,\n            mode,"
        ));
        assert!(!proof.contains("runtime.lifecycle.derive_bulk_provider_mapping("));
        assert!(
            proof.contains("let expected = crate::buffer::BulkBufferBinding::from_mm_authority(")
        );
        assert!(proof.contains("if expected != found_binding {"));
    }

    #[test]
    fn formal_active_mm_pinned_result_proof_rebinds_live_dma_authorities() {
        let source = include_str!("production_runtime.rs");
        let start = source
            .find("fn validate_formal_mm_pinned_dma_result_proof")
            .unwrap();
        let end = source[start..]
            .find("fn validate_formal_mm_exact_result_descriptor")
            .map(|offset| start + offset)
            .unwrap();
        let proof = &source[start..end];

        assert!(proof.contains("active_pre_ready_root_runtime_facts(caller_start)"));
        assert!(proof.contains(".dma_profile_binding(active, caller_root_index, profile_key)"));
        assert!(proof.contains("canonical_device_handle"));
        assert!(proof.contains(".resolve_boot_owned_window("));
        assert!(proof.contains("MmDmaPinPlan::from_system_mm("));
        assert!(proof.contains(".existing_dma_window(plan, &resolved_pages[..page_count])?"));
        assert!(proof.contains("runtime.objects.dma_window_receipt(buffer)? != receipt"));
        assert!(proof.contains(".unique_occupied_handle_for_object(buffer)?"));
        assert!(proof.contains("source_capability.grant.bounds.rights != BUFFER_BIND_DMA"));
    }

    #[test]
    fn layout_memory_control_composite_uses_exact_table_and_never_reaches_proc_legacy_route() {
        let source = include_str!("production_runtime.rs");
        let start = source
            .find("pub(crate) unsafe fn dispatch_layout_memory_control(")
            .expect("production runtime must expose the layout-only MemoryControl composite");
        let end = source[start..]
            .find("pub unsafe fn dispatch_bulk_memory_control(")
            .map(|offset| start + offset)
            .expect("layout composite must precede the existing op6 composite");
        let route = &source[start..end];
        let guard = route
            .find("if !matches!(")
            .expect("layout composite must reject unsupported ops before any field projection");
        let first_projection = route
            .find("let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };")
            .expect("layout composite must project runtime fields explicitly");
        assert!(route.contains("caller_table: &HandleTable<MAX_HANDLES_PER_PROCESS>"));
        assert!(route.contains("MEMORY_CONTROL_OPERATION_PROJECT_DEVICE_LAYOUT"));
        assert!(route.contains("MEMORY_CONTROL_OPERATION_OBSERVE_DEVICE_LAYOUT"));
        assert!(route.contains("KernelStatus::UnsupportedOperation as u64"));
        assert!(route.contains(
            "let lifecycle = unsafe { &mut *core::ptr::addr_of_mut!((*target).lifecycle) };"
        ));
        assert!(route
            .contains("let ledger = unsafe { &*core::ptr::addr_of!((*target).boot_generation) };"));
        assert!(route
            .contains("let control = unsafe { &*core::ptr::addr_of!((*target).memory_control) };"));
        assert!(
            route.contains("let objects = unsafe { &*core::ptr::addr_of!((*target).objects) };")
        );
        assert!(route.contains("control.dispatch_device_layout("));
        assert!(!route.contains("crate::proc::dispatch_current_memory_control("));
        assert!(!route.contains("production_runtime_authority_ptr("));
        assert!(guard < first_projection);
    }

    #[test]
    fn layout_memory_control_composite_materializes_preserve_before_success_words() {
        // D415: the Committed observation must gain its resident backing through the
        // dispatch-owned boot step before the original Success words are returned.
        let source = include_str!("production_runtime.rs");
        let start = source
            .find("pub(crate) unsafe fn dispatch_layout_memory_control(")
            .expect("production runtime must expose the layout-only MemoryControl composite");
        let end = source[start..]
            .find("pub unsafe fn dispatch_bulk_memory_control(")
            .map(|offset| start + offset)
            .expect("layout composite must precede the existing op6 composite");
        let route = &source[start..end];
        let success_gate = route
            .find("if result.words[0] != KernelStatus::Success as u64 {")
            .expect("composite must keep the exchange result gate");
        let finish = route
            .find("let finish = (|| {")
            .expect("composite must observe the successful state in the local tail");
        assert!(finish > success_gate);
        let materialize = route
            .find("control.materialize_committed_preserve_range(")
            .expect("composite must materialize the committed Preserve range");
        assert!(materialize > finish);
        let ret = route[materialize..]
            .find("return match finish {")
            .map(|offset| materialize + offset)
            .expect("composite must gate the original Success words on the local tail");
        assert!(ret > materialize);
        // D426: the materialization target is the Preserve journal's original caller
        // StartFact, never the driving thread's current_start (MM proxy commits).
        assert!(!route[materialize..ret].contains("current_start"));
        assert!(route[materialize..ret].contains("WorkspaceMemoryExchangeFailure::Uncertain"));
        assert!(route[materialize..ret].contains("KernelStatus::WouldBlock"));
    }

    #[test]
    fn layout_memory_control_composite_rejects_cancel_and_ack_without_mutating_owner_state() {
        let mut storage = Box::<TestOwner>::new_uninit();
        let owner = storage.as_mut_ptr();
        unsafe { TestOwner::init_in_place(owner, TestPublication::new()) };

        let boot_phase_before = unsafe { (&*TestOwner::boot_generation_ptr(owner)).phase() };
        let memory_phase_before = unsafe { (&*TestOwner::memory_control_ptr(owner)).phase() };
        let device_vacant_before =
            unsafe { (&*TestOwner::device_generation_ptr(owner)).is_vacant() };
        let table = HandleTable::<MAX_HANDLES_PER_PROCESS>::new();
        let current_start = classifier_start(
            ExecutionSubject::User(UserId::new(11).unwrap()),
            PermitIssuer::Assembler {
                assembly: AssemblyRevision::new(3).unwrap(),
            },
        );
        for operation in [
            shared::kernel_abi::MEMORY_CONTROL_OPERATION_CANCEL_DEVICE_LAYOUT,
            shared::kernel_abi::MEMORY_CONTROL_OPERATION_ACKNOWLEDGE_DEVICE_LAYOUT_RELEASE,
        ] {
            let request = CapInvokeRequest {
                target: shared::system_boot::mm_memory_control_handle(),
                control: shared::kernel_abi::CapInvokeControl::new(
                    operation,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(100, 3),
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            };
            let result = unsafe {
                TestOwner::dispatch_layout_memory_control(
                    owner,
                    current_start,
                    &table,
                    request,
                    Deadline::new(50, 3),
                )
            };
            assert_eq!(
                result.words,
                [KernelStatus::UnsupportedOperation as u64, 0, 0, 0]
            );
            assert_eq!(
                unsafe { (&*TestOwner::boot_generation_ptr(owner)).phase() },
                boot_phase_before
            );
            assert_eq!(
                unsafe { (&*TestOwner::memory_control_ptr(owner)).phase() },
                memory_phase_before
            );
            assert_eq!(
                unsafe { (&*TestOwner::device_generation_ptr(owner)).is_vacant() },
                device_vacant_before
            );
        }

        let owner = unsafe { storage.assume_init() };
        drop(owner);
    }

    #[test]
    fn active_wait_keeps_observed_sequence_and_only_pre_ready_is_zero_based() {
        let source = include_str!("production_runtime.rs");
        let active_mm = source
            .find("pub(crate) unsafe fn preflight_formal_active_endpoint_wait")
            .unwrap();
        let active_pm = source
            .find("pub(crate) unsafe fn preflight_formal_active_pm_wait")
            .unwrap();
        let active_end = source
            .find("pub(crate) unsafe fn commit_formal_endpoint_wait")
            .unwrap();
        let active = &source[active_mm..active_end];
        assert!(!active.contains("expected != 0"));
        assert!(!active.contains("readiness & interests"));
        let pm = &source[active_pm..];
        assert!(!pm[..pm
            .find("pub(crate) unsafe fn commit_formal_block_wait")
            .unwrap()]
            .contains("expected != 0"));
        let pre_ready = &source[source
            .find("pub(crate) unsafe fn preflight_formal_mm_wait")
            .unwrap()..active_mm];
        assert!(pre_ready.contains("expected != 0"));
    }

    #[test]
    fn formal_active_started_root_classifier_keeps_pm_exclusion_outside_shared_validator() {
        let initial_handle_table = HandleTable::<MAX_HANDLES_PER_PROCESS>::new().snapshot_id();
        let pm_start = classifier_start(
            ExecutionSubject::BootRoot {
                generation: BootGenerationId::new(9).unwrap(),
                role: RootRoleId::new(
                    shared::system_boot::C3_ROOT_ROLE_IDS
                        [shared::system_boot::C3_PM_ROOT_INDEX as usize],
                )
                .unwrap(),
            },
            PermitIssuer::BootServiceSet {
                generation: BootGenerationId::new(9).unwrap(),
            },
        );
        let pm = BootRootMaterializationReceipt::from_materializer(
            BootGenerationId::new(9).unwrap(),
            [1; 32],
            1,
            shared::system_boot::C3_PM_ROOT_INDEX,
            RootRoleId::new(
                shared::system_boot::C3_ROOT_ROLE_IDS
                    [shared::system_boot::C3_PM_ROOT_INDEX as usize],
            )
            .unwrap(),
            [2; 32],
            pm_start.process,
            pm_start.thread,
            pm_start.address_space,
            object(HandleType::LaunchAuthority, 4),
            None,
            pm_start.launch,
            object(HandleType::StartPermit, 5),
            pm_start.context,
            pm_start.lifecycle_epoch,
            [3; 32],
            initial_handle_table,
            1,
            0,
            [4; 32],
        )
        .unwrap();
        let mm_start = classifier_start(
            ExecutionSubject::BootRoot {
                generation: BootGenerationId::new(9).unwrap(),
                role: RootRoleId::new(
                    shared::system_boot::C3_ROOT_ROLE_IDS
                        [shared::system_boot::C3_MM_ROOT_INDEX as usize],
                )
                .unwrap(),
            },
            PermitIssuer::BootServiceSet {
                generation: BootGenerationId::new(9).unwrap(),
            },
        );
        let mm = BootRootMaterializationReceipt::from_materializer(
            BootGenerationId::new(9).unwrap(),
            [1; 32],
            1,
            shared::system_boot::C3_MM_ROOT_INDEX,
            RootRoleId::new(
                shared::system_boot::C3_ROOT_ROLE_IDS
                    [shared::system_boot::C3_MM_ROOT_INDEX as usize],
            )
            .unwrap(),
            [2; 32],
            mm_start.process,
            mm_start.thread,
            mm_start.address_space,
            object(HandleType::LaunchAuthority, 4),
            None,
            mm_start.launch,
            object(HandleType::StartPermit, 5),
            mm_start.context,
            mm_start.lifecycle_epoch,
            [3; 32],
            initial_handle_table,
            1,
            0,
            [4; 32],
        )
        .unwrap();
        let ordinary_start = classifier_start(
            ExecutionSubject::BootRoot {
                generation: BootGenerationId::new(9).unwrap(),
                role: RootRoleId::new(
                    shared::system_boot::C3_ROOT_ROLE_IDS
                        [shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX as usize],
                )
                .unwrap(),
            },
            PermitIssuer::BootServiceSet {
                generation: BootGenerationId::new(9).unwrap(),
            },
        );
        let ordinary = BootRootMaterializationReceipt::from_materializer(
            BootGenerationId::new(9).unwrap(),
            [1; 32],
            1,
            shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX,
            RootRoleId::new(
                shared::system_boot::C3_ROOT_ROLE_IDS
                    [shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX as usize],
            )
            .unwrap(),
            [2; 32],
            ordinary_start.process,
            ordinary_start.thread,
            ordinary_start.address_space,
            object(HandleType::LaunchAuthority, 4),
            None,
            ordinary_start.launch,
            object(HandleType::StartPermit, 5),
            ordinary_start.context,
            ordinary_start.lifecycle_epoch,
            [3; 32],
            initial_handle_table,
            1,
            0,
            [4; 32],
        )
        .unwrap();
        assert_eq!(
            TestOwner::classify_formal_active_started_root(pm),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(TestOwner::classify_formal_active_started_root(mm), Ok(true));
        assert_eq!(
            TestOwner::classify_formal_active_started_root(ordinary),
            Ok(false)
        );
    }

    #[test]
    fn formal_active_sleep_preflight_rebinds_current_root_before_waitcore_mutation() {
        let source = include_str!("production_runtime.rs");
        let start = source
            .find("pub(crate) unsafe fn preflight_formal_active_sleep")
            .expect("active sleep must have one production preflight composite");
        let end = source[start..]
            .find("pub(crate) unsafe fn preflight_formal_active_endpoint_wait")
            .map(|offset| start + offset)
            .expect("active sleep must precede active MM wait");
        let route = &source[start..end];
        let current = route
            .find("validate_formal_current_started_root_trap")
            .expect("active sleep must rebind the exact started root without PM exclusion");
        let deadline = route
            .find("request.deadline.clock_epoch == 0")
            .expect("active sleep must validate finite deadline shape");
        let now = route
            .find("formal_boot_now")
            .expect("active sleep must obtain trusted current time");
        let target = route
            .find("preflight_formal_active_wait_target")
            .expect("active sleep must reuse the active wait target composite");
        let idle = route
            .find("preflight_address_space_switch")
            .expect("active sleep must reserve the idle switch before mutation");
        assert!(current < deadline && deadline < now);
        assert!(now < target && target < idle);
        assert!(!route.contains("prepare_wait_control("));
        assert!(!route.contains("commit_wait("));
        assert!(!route.contains("resolve_process_handle_object("));
        assert!(!route.contains("validate_formal_current_active_root_trap"));
    }

    #[test]
    fn formal_active_root_validator_still_excludes_pm_after_shared_started_root_validation() {
        let source = include_str!("production_runtime.rs");
        let start = source
            .find("pub(crate) unsafe fn validate_formal_current_active_root_trap")
            .expect("active root validator must exist");
        let end = source[start..]
            .find("pub(crate) unsafe fn preflight_formal_mm_ready_target")
            .map(|offset| start + offset)
            .expect("active root validator must precede mm-ready target");
        let route = &source[start..end];
        assert!(route.contains("validate_formal_current_started_root_trap"));
        assert!(route.contains("classify_formal_active_started_root"));
        assert!(!route.contains("receipt.root_index() == shared::system_boot::C3_PM_ROOT_INDEX"));
    }

    #[test]
    fn formal_pm_trap_shape_allows_started_not_ready_later_root_post_mm() {
        let known_mask = 0b111;
        let health = BootGenerationHealth {
            generation: BootGenerationId::new(1).unwrap(),
            started_mask: 0b111,
            ready_mask: 0b011,
            unhealthy: None,
        };
        assert_eq!(
            classify_formal_pm_trap_shape(
                health,
                known_mask,
                BootMemoryHandoffPhase::Committed,
                MemoryControlPhase::Active,
                false,
                false,
            ),
            Ok(FormalPmTrapShape::PostMm)
        );
    }

    #[test]
    fn formal_pm_trap_shape_allows_ready_later_root_post_mm() {
        let known_mask = 0b111;
        let health = BootGenerationHealth {
            generation: BootGenerationId::new(1).unwrap(),
            started_mask: 0b111,
            ready_mask: 0b111,
            unhealthy: None,
        };
        assert_eq!(
            classify_formal_pm_trap_shape(
                health,
                known_mask,
                BootMemoryHandoffPhase::Committed,
                MemoryControlPhase::Active,
                false,
                false,
            ),
            Ok(FormalPmTrapShape::PostMm)
        );
    }

    #[test]
    fn formal_pm_trap_shape_rejects_unknown_started_mask_bits() {
        let known_mask = 0b011;
        let health = BootGenerationHealth {
            generation: BootGenerationId::new(1).unwrap(),
            started_mask: 0b111,
            ready_mask: 0b011,
            unhealthy: None,
        };
        assert_eq!(
            classify_formal_pm_trap_shape(
                health,
                known_mask,
                BootMemoryHandoffPhase::Committed,
                MemoryControlPhase::Active,
                false,
                false,
            ),
            Err(KernelStatus::WrongState)
        );
    }

    #[test]
    fn formal_pm_trap_shape_rejects_ready_outside_started() {
        let known_mask = 0b111;
        let health = BootGenerationHealth {
            generation: BootGenerationId::new(1).unwrap(),
            started_mask: 0b011,
            ready_mask: 0b111,
            unhealthy: None,
        };
        assert_eq!(
            classify_formal_pm_trap_shape(
                health,
                known_mask,
                BootMemoryHandoffPhase::Committed,
                MemoryControlPhase::Active,
                false,
                false,
            ),
            Err(KernelStatus::WrongState)
        );
    }

    #[test]
    fn formal_pm_trap_shape_rejects_unhealthy_generation() {
        let known_mask = 0b111;
        let health = BootGenerationHealth {
            generation: BootGenerationId::new(1).unwrap(),
            started_mask: 0b111,
            ready_mask: 0b011,
            unhealthy: Some(
                crate::boot_generation_ledger::BootGenerationFirstFailure::Root {
                    root_index: 2,
                    reason: BootGenerationUnhealthyReason::RootStartFailed,
                },
            ),
        };
        assert_eq!(
            classify_formal_pm_trap_shape(
                health,
                known_mask,
                BootMemoryHandoffPhase::Committed,
                MemoryControlPhase::Active,
                false,
                false,
            ),
            Err(KernelStatus::WrongState)
        );
    }

    #[test]
    fn formal_post_mm_start_failure_without_original_root_proof_is_fatal() {
        let health = BootGenerationHealth {
            generation: BootGenerationId::new(1).unwrap(),
            started_mask: 0b111,
            ready_mask: 0b011,
            unhealthy: Some(crate::boot_generation_ledger::BootGenerationFirstFailure::Root { root_index: 2, reason: crate::boot_generation_ledger::BootGenerationUnhealthyReason::RootStartFailed }),
        };
        assert_eq!(
            classify_formal_post_mm_start_failure(
                BootRootStartError::AuthorityRejected(KernelStatus::ProviderDead),
                BootGenerationPhase::Unhealthy,
                Some(health),
                Err(KernelStatus::WrongState),
            ),
            FormalPostMmStartFailureDisposition::Fatal
        );
    }

    #[test]
    fn formal_post_mm_start_failure_healthy_provider_dead_is_replyable() {
        let health = BootGenerationHealth {
            generation: BootGenerationId::new(1).unwrap(),
            started_mask: 0b011,
            ready_mask: 0b011,
            unhealthy: None,
        };
        assert_eq!(
            classify_formal_post_mm_start_failure(
                BootRootStartError::AuthorityRejected(KernelStatus::ProviderDead),
                BootGenerationPhase::Active,
                Some(health),
                Ok(FormalPmTrapShape::PostMm),
            ),
            FormalPostMmStartFailureDisposition::Reply(KernelStatus::ProviderDead)
        );
        assert_eq!(
            classify_formal_post_mm_start_failure(
                BootRootStartError::DeviceReconciliationRequired,
                BootGenerationPhase::Active,
                Some(health),
                Ok(FormalPmTrapShape::PostMm),
            ),
            FormalPostMmStartFailureDisposition::Reply(KernelStatus::ProviderDead)
        );
    }

    #[test]
    fn formal_post_mm_start_failure_unhealthy_other_reason_is_fatal() {
        let health = BootGenerationHealth {
            generation: BootGenerationId::new(1).unwrap(),
            started_mask: 0b111,
            ready_mask: 0b111,
            unhealthy: Some(crate::boot_generation_ledger::BootGenerationFirstFailure::Root { root_index: 1, reason: crate::boot_generation_ledger::BootGenerationUnhealthyReason::RootReadyFailed }),
        };
        assert_eq!(
            classify_formal_post_mm_start_failure(
                BootRootStartError::AuthorityRejected(KernelStatus::ProviderDead),
                BootGenerationPhase::Unhealthy,
                Some(health),
                Err(KernelStatus::WrongState),
            ),
            FormalPostMmStartFailureDisposition::Fatal
        );
    }

    #[test]
    fn formal_post_mm_start_failure_non_active_or_missing_health_is_fatal() {
        let healthy = BootGenerationHealth {
            generation: BootGenerationId::new(1).unwrap(),
            started_mask: 0b111,
            ready_mask: 0b111,
            unhealthy: None,
        };
        assert_eq!(
            classify_formal_post_mm_start_failure(
                BootRootStartError::AuthorityRejected(KernelStatus::ProviderDead),
                BootGenerationPhase::PmHandoffSealed,
                None,
                Err(KernelStatus::WrongState),
            ),
            FormalPostMmStartFailureDisposition::Fatal
        );
        assert_eq!(
            classify_formal_post_mm_start_failure(
                BootRootStartError::AuthorityRejected(KernelStatus::ProviderDead),
                BootGenerationPhase::Active,
                None,
                Err(KernelStatus::WrongState),
            ),
            FormalPostMmStartFailureDisposition::Fatal
        );
        assert_eq!(
            classify_formal_post_mm_start_failure(
                BootRootStartError::AuthorityRejected(KernelStatus::ProviderDead),
                BootGenerationPhase::Active,
                Some(healthy),
                Ok(FormalPmTrapShape::PreMm),
            ),
            FormalPostMmStartFailureDisposition::Fatal
        );
    }
}
