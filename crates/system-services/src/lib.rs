//! ScriptOS Native SYSTEM service implementations.
//!
//! This crate is the target BootServiceSet service family. It is intentionally separate from the
//! frozen `sos-services` regression runtime: no PID routing, legacy Message, QEMU-loader address,
//! scenario branch or raw syscall is accepted here.

#![no_std]

pub mod device_data;
pub mod mm_registry;

use mm_registry::{MmBootRegistryError, MmRuntimeLayoutError};
use runtime_native::trap::KernelCallError;
use shared::{
    boot_memory_import::{
        BootMemoryImportStreamError, BootMemoryImportStreamView, BOOT_MEMORY_IMPORT_STREAM_REVISION,
    },
    kernel_abi::KernelStatus,
    memory_service::MmDriverMemoryProviderStatus,
    system_boot::MM_BOOT_IMPORT_MAX_BYTES,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum PmBootstrapFailureStage {
    EntryContract = 1,
    Clock = 2,
    Ready = 3,
    Deadline = 4,
    PermitWait = 5,
    PermitTerminal = 6,
    StartCommit = 7,
    PermitClose = 8,
}

/// Stable diagnostics for the C3 block root's pre-Ready transaction. These values identify the
/// failed boundary; they do not authorize cleanup or replace the kernel-owned D90 failure fact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum BlockBootstrapFailureStage {
    EntryContract = 1,
    Clock = 2,
    MmioLayout = 3,
    MmioMap = 4,
    DmaWindow = 5,
    DmaBind = 6,
    TransportReset = 7,
    TransportActivate = 8,
    BlockNamespace = 9,
    RuntimeState = 10,
    Ready = 11,
}

/// Verify one already-mapped handoff-owned import window without allocating or copying it. `words`
/// must be the exact immutable prefix described by `exact_byte_count`; the ScriptOS RV64 mapping
/// is little-endian, so each aligned word is already the canonical decoded LE value.
pub fn verify_boot_memory_import_window<'a>(
    words: &'a [u64],
    schema_revision: u32,
    exact_byte_count: u64,
) -> Result<BootMemoryImportStreamView<'a>, BootMemoryImportStreamError> {
    if schema_revision != BOOT_MEMORY_IMPORT_STREAM_REVISION {
        return Err(BootMemoryImportStreamError::WrongRevision);
    }
    let exact_byte_count = usize::try_from(exact_byte_count)
        .map_err(|_| BootMemoryImportStreamError::CapacityExceeded)?;
    if exact_byte_count > MM_BOOT_IMPORT_MAX_BYTES {
        return Err(BootMemoryImportStreamError::CapacityExceeded);
    }
    if exact_byte_count == 0
        || exact_byte_count % core::mem::size_of::<u64>() != 0
        || words.len().checked_mul(core::mem::size_of::<u64>()) != Some(exact_byte_count)
    {
        return Err(BootMemoryImportStreamError::InvalidHeader);
    }
    BootMemoryImportStreamView::parse(words)
}

pub const fn mm_boot_import_failure_status(error: BootMemoryImportStreamError) -> KernelStatus {
    match error {
        BootMemoryImportStreamError::CapacityExceeded => KernelStatus::ResourceExhausted,
        _ => KernelStatus::AbiRevisionMismatch,
    }
}

pub const fn mm_boot_registry_failure_status(error: MmBootRegistryError) -> KernelStatus {
    match error {
        MmBootRegistryError::CapacityExceeded => KernelStatus::ResourceExhausted,
        MmBootRegistryError::InvalidRecord => KernelStatus::AbiRevisionMismatch,
        MmBootRegistryError::WrongPhase => KernelStatus::AlreadyCompleted,
    }
}

pub const fn mm_runtime_layout_failure_status(
    error: MmRuntimeLayoutError,
) -> MmDriverMemoryProviderStatus {
    match error {
        MmRuntimeLayoutError::InvalidRequest => MmDriverMemoryProviderStatus::InvalidRequest,
        MmRuntimeLayoutError::UnauthorizedCaller => MmDriverMemoryProviderStatus::NotAuthorized,
        MmRuntimeLayoutError::StaleRequest | MmRuntimeLayoutError::StaleReservation => {
            MmDriverMemoryProviderStatus::StaleRequest
        }
        MmRuntimeLayoutError::CapacityExceeded => MmDriverMemoryProviderStatus::CapacityExceeded,
        MmRuntimeLayoutError::WrongPhase => MmDriverMemoryProviderStatus::WrongPhase,
        MmRuntimeLayoutError::NotActive => MmDriverMemoryProviderStatus::Unavailable,
    }
}

pub const fn kernel_call_failure_status(error: KernelCallError) -> KernelStatus {
    match error {
        KernelCallError::Kernel(status) => status,
        KernelCallError::UnknownKernelStatus(_)
        | KernelCallError::NonCanonicalSuccess
        | KernelCallError::NonCanonicalFailure(_) => KernelStatus::AbiRevisionMismatch,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundary_corruption_is_not_downgraded_to_a_provider_error() {
        assert_eq!(
            kernel_call_failure_status(KernelCallError::UnknownKernelStatus(99)),
            KernelStatus::AbiRevisionMismatch
        );
        assert_eq!(
            kernel_call_failure_status(KernelCallError::Kernel(KernelStatus::ProviderDead)),
            KernelStatus::ProviderDead
        );
    }

    #[test]
    fn mm_import_errors_keep_capacity_and_boundary_corruption_distinct() {
        assert_eq!(
            mm_boot_import_failure_status(BootMemoryImportStreamError::CapacityExceeded),
            KernelStatus::ResourceExhausted
        );
        assert_eq!(
            mm_boot_import_failure_status(BootMemoryImportStreamError::InvalidDigest),
            KernelStatus::AbiRevisionMismatch
        );
    }

    #[test]
    fn mm_import_window_rejects_shape_before_stream_parse() {
        let words = [0u64; 4];
        assert_eq!(
            verify_boot_memory_import_window(
                &words,
                BOOT_MEMORY_IMPORT_STREAM_REVISION,
                (MM_BOOT_IMPORT_MAX_BYTES as u64) + 8,
            ),
            Err(BootMemoryImportStreamError::CapacityExceeded)
        );
        assert_eq!(
            verify_boot_memory_import_window(&words, BOOT_MEMORY_IMPORT_STREAM_REVISION, 24),
            Err(BootMemoryImportStreamError::InvalidHeader)
        );
        assert_eq!(
            verify_boot_memory_import_window(&words, 0, 32),
            Err(BootMemoryImportStreamError::WrongRevision)
        );
    }

    #[test]
    fn mm_layout_ledger_errors_remain_provider_statuses() {
        assert_eq!(
            mm_runtime_layout_failure_status(MmRuntimeLayoutError::UnauthorizedCaller),
            MmDriverMemoryProviderStatus::NotAuthorized
        );
        assert_eq!(
            mm_runtime_layout_failure_status(MmRuntimeLayoutError::StaleReservation),
            MmDriverMemoryProviderStatus::StaleRequest
        );
        assert_eq!(
            mm_runtime_layout_failure_status(MmRuntimeLayoutError::NotActive),
            MmDriverMemoryProviderStatus::Unavailable
        );
    }
}
