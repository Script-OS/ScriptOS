//! Opaque production storage for the single-generation boot-only ownership graph.
//!
//! This is a physical crate-boundary wrapper, not a new authority. The materializer and handoff
//! retain their existing state machines; the kernel binary can invoke only narrow composites and
//! cannot obtain their journals or move-only tokens.

use core::mem::MaybeUninit;

use security::{Deadline, Rights};
use shared::kernel_abi::{
    AbsoluteDeadline, CapInvokeRequest, HandleType, InvokeMode, KernelStatus, RawHandle,
    TrapResultWords, BOOT_MEMORY_HANDOFF_OPERATION_IMPORT_WINDOW_DESCRIBE,
};

use crate::{
    boot_generation_ledger::{
        BootGenerationHealth, BootGenerationLedger, BootGenerationMaterialization,
    },
    boot_materializer::{BootMaterializerError, BootRootMaterializer},
    boot_memory_handoff::BootMemoryHandoffAuthority,
    boot_start::observe_committed_boot_mm_ready,
    capability::{map_grant_use_error, HandleTable, ObjectAccess},
    lifecycle::{BootGenerationId, ExecutionSubject, PermitIssuer, StartFact},
    memory_control::MemoryControlAuthority,
};

/// Single in-place slot for the existing boot materializer and one-shot handoff authority.
///
/// `MaybeUninit` is required because the production materializer is too large to construct on a
/// boot stack and may exist only after a verified generation transaction. `initialized` is only a
/// storage publication marker; operational phases remain owned by the enclosed state machines.
pub struct ProductionBootGenerationState {
    materializer: MaybeUninit<BootRootMaterializer>,
    initialized: bool,
    handoff: BootMemoryHandoffAuthority,
}

impl ProductionBootGenerationState {
    pub const fn new() -> Self {
        Self {
            materializer: MaybeUninit::uninit(),
            initialized: false,
            handoff: BootMemoryHandoffAuthority::new(),
        }
    }

    /// Initialize the sole materializer directly in its final runtime storage. Later boot
    /// orchestration must continue through narrow methods on this wrapper; it may not take the
    /// materializer out or create a second copy.
    pub fn initialize_materializer(
        &mut self,
        transaction: &BootGenerationMaterialization<'_, '_>,
    ) -> Result<(), KernelStatus> {
        if self.initialized {
            return Err(KernelStatus::AlreadyCompleted);
        }
        BootRootMaterializer::init_from_transaction(&mut self.materializer, transaction)
            .map_err(materializer_status)?;
        self.initialized = true;
        Ok(())
    }

    /// The only production-shaped `BootMemoryHandoff::ImportWindowDescribe` composite.
    /// Descriptor bytes and caller-supplied identity are deliberately absent from this ABI.
    pub fn dispatch_import_window_describe<const HANDLES: usize>(
        &self,
        active_generation: BootGenerationId,
        current_start: StartFact,
        table: &HandleTable<HANDLES>,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> TrapResultWords {
        let result = self.dispatch_import_window_describe_inner(
            active_generation,
            current_start,
            table,
            request,
            now,
        );
        match result {
            Ok(words) => TrapResultWords {
                words: [KernelStatus::Success as u64, words[0], words[1], words[2]],
            },
            Err(status) => TrapResultWords {
                words: [status as u64, 0, 0, 0],
            },
        }
    }

    /// Lost-success branch for SYSTEM MM Ready. This never touches the retired materializer and
    /// cannot perform the first Ready transition; the production current-execution router must
    /// call it before selecting the still-unwired first-commit branch.
    pub fn observe_committed_mm_ready<const HANDLES: usize>(
        &self,
        ledger: &BootGenerationLedger,
        memory_control: &MemoryControlAuthority,
        current_start: StartFact,
        table: &HandleTable<HANDLES>,
        ready_contract_digest: [u8; 32],
    ) -> Result<BootGenerationHealth, KernelStatus> {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        observe_committed_boot_mm_ready(
            ledger,
            &self.handoff,
            memory_control,
            current_start,
            table,
            ready_contract_digest,
        )
    }

    fn dispatch_import_window_describe_inner<const HANDLES: usize>(
        &self,
        active_generation: BootGenerationId,
        current_start: StartFact,
        table: &HandleTable<HANDLES>,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> Result<[u64; 3], KernelStatus> {
        if request.control.operation() != BOOT_MEMORY_HANDOFF_OPERATION_IMPORT_WINDOW_DESCRIBE {
            return Err(KernelStatus::UnsupportedOperation);
        }
        if request.control.mode() != InvokeMode::Blocking
            || request.control.inline_count() != 0
            || request.control.attachment_count() != 0
            || request.deadline != AbsoluteDeadline::new(0, 0)
            || request.inline_words != [0, 0]
            || request.descriptor != RawHandle::INVALID
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        match (current_start.context.subject, current_start.issuer) {
            (
                ExecutionSubject::BootRoot { generation, .. },
                PermitIssuer::BootServiceSet {
                    generation: issuer_generation,
                },
            ) if generation == active_generation && issuer_generation == active_generation => {}
            (ExecutionSubject::User(_), _) => return Err(KernelStatus::OperationDenied),
            _ => return Err(KernelStatus::StalePermit),
        }

        let capability =
            *table.resolve(request.target, HandleType::BootMemoryHandoff, Rights::NONE)?;
        capability
            .grant
            .permits(
                Rights::NONE,
                now,
                0,
                self.handoff.current_revocation(capability.object)?,
            )
            .map_err(map_grant_use_error)?;
        let materializer = self.materializer()?;
        let description = materializer
            .describe_mm_import_window(&self.handoff, current_start, capability.object)
            .map_err(materializer_status)?;
        if description.gva == 0
            || description.gva & (crate::vm::PAGE_SIZE - 1) != 0
            || description.exact_bytes == 0
            || description.schema_revision == 0
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok([
            description.gva,
            description.exact_bytes,
            u64::from(description.schema_revision),
        ])
    }

    fn materializer(&self) -> Result<&BootRootMaterializer, KernelStatus> {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        // SAFETY: `initialized` is published only after in-place initialization succeeds, and
        // this wrapper never moves or exposes the initialized materializer.
        Ok(unsafe { self.materializer.assume_init_ref() })
    }
}

impl Default for ProductionBootGenerationState {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for ProductionBootGenerationState {
    fn drop(&mut self) {
        if self.initialized {
            // SAFETY: the publication marker is set exactly once after successful initialization.
            // BootRootMaterializer's Drop assertion enforces transfer/teardown before a non-static
            // owner may be destroyed.
            unsafe { self.materializer.assume_init_drop() };
        }
    }
}

fn materializer_status(error: BootMaterializerError) -> KernelStatus {
    match error {
        BootMaterializerError::InvalidGeneration
        | BootMaterializerError::InvalidContext
        | BootMaterializerError::InvalidLayout
        | BootMaterializerError::DeadlineOverflow => KernelStatus::InvalidDescriptor,
        BootMaterializerError::WrongTransaction => KernelStatus::StalePermit,
        BootMaterializerError::WrongPhase => KernelStatus::WrongState,
        BootMaterializerError::WrongRoot => KernelStatus::OperationDenied,
        BootMaterializerError::CapacityExceeded | BootMaterializerError::NamespaceExhausted => {
            KernelStatus::ResourceExhausted
        }
        BootMaterializerError::ClockUnavailable => KernelStatus::ProviderDead,
        BootMaterializerError::AuthorityRejected(status) => status,
        BootMaterializerError::LedgerRejected(_) => KernelStatus::OperationDenied,
    }
}
