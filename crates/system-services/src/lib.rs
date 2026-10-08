//! ScriptOS Native SYSTEM service implementations.
//!
//! This crate is the target BootServiceSet service family. It is intentionally separate from the
//! frozen `sos-services` regression runtime: no PID routing, legacy Message, QEMU-loader address,
//! scenario branch or raw syscall is accepted here.

#![no_std]

#[cfg(any(feature = "package-verification", test))]
extern crate alloc;

#[cfg(any(target_os = "scriptos", test))]
pub mod assembler_catalog;
pub mod assembler_preparation;
#[cfg(any(target_os = "scriptos", test))]
pub mod assembler_prepare;
#[cfg(any(target_os = "scriptos", test))]
pub mod assembler_raw;
#[cfg(any(target_os = "scriptos", test))]
pub mod assembler_runtime;
#[cfg(any(target_os = "scriptos", test))]
pub mod audit_persistence;
#[cfg(any(target_os = "scriptos", test))]
mod boot_invocation;
#[cfg(all(feature = "c4-memory-import", any(target_os = "scriptos", test)))]
pub mod bootstrap_heap;
pub mod credential_recovery;
#[cfg(any(target_os = "scriptos", test))]
pub mod credential_runtime;
pub mod device_data;
#[cfg(any(target_os = "scriptos", test))]
pub mod identity_raw;
pub mod identity_recovery;
#[cfg(any(target_os = "scriptos", test))]
pub mod identity_runtime;
/// MM-2/PAGER-2 anonymous slice: commitment, anonymous zero pages and stack growth.
pub mod mm_core;
pub mod mm_registry;
pub mod package_catalog;
#[cfg(any(all(target_os = "scriptos", feature = "package-verification"), test))]
pub mod package_raw;
pub mod package_recovery;
#[cfg(any(all(target_os = "scriptos", feature = "package-verification"), test))]
pub mod package_runtime;

use mm_registry::{MmBootRegistryError, MmRuntimeLayoutError};
use runtime_native::trap::KernelCallError;
use shared::{
    boot_memory_import::{
        BootMemoryImportStreamError, BootMemoryImportStreamView, BOOT_MEMORY_IMPORT_STREAM_REVISION,
    },
    kernel_abi::KernelStatus,
    memory_service::MmSystemMemoryProviderStatus,
    system_boot::MM_BOOT_IMPORT_MAX_BYTES,
};

/// Run one pre-Ready logical request with the package-bound bootstrap attempt ceiling. `None` is the
/// only retryable result; errors remain terminal and the final exhausted attempt does not yield.
pub fn retry_bootstrap_request<T>(
    mut attempt: impl FnMut() -> Result<Option<T>, KernelStatus>,
    mut retry_yield: impl FnMut(),
) -> Result<T, KernelStatus> {
    for attempt_index in 0..shared::system_boot::C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS {
        match attempt()? {
            Some(value) => return Ok(value),
            None if attempt_index + 1 < shared::system_boot::C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS => {
                retry_yield()
            }
            None => {}
        }
    }
    Err(KernelStatus::ResourceExhausted)
}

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
    IdleYield = 9,
    IdleSleep = 10,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum RngBootstrapFailureStage {
    EntryContract = 1,
    Clock = 2,
    MmioLayout = 3,
    MmioMap = 4,
    DmaWindow = 5,
    DmaBind = 6,
    TransportReset = 7,
    TransportActivate = 8,
    RuntimeState = 9,
    Ready = 10,
}

/// Stable diagnostics for raw-store bootstrap before it may publish its mount Ready fact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum RawStoreBootstrapFailureStage {
    EntryContract = 1,
    Clock = 2,
    ReadBuffer = 3,
    WriteBuffer = 4,
    BlockNamespace = 5,
    AnchorRead = 6,
    AnchorSelection = 7,
    ReservedPrefixRead = 8,
    ReservedPrefix = 9,
    MountScratch = 10,
    AllocationRead = 11,
    AllocationClosure = 12,
    TransactionRead = 13,
    TransactionBinding = 14,
    TreeRead = 15,
    TreeClosure = 16,
    ObjectHeaderRead = 17,
    ObjectClosure = 18,
    RelationRead = 19,
    RelationClosure = 20,
    WriteSetRead = 21,
    PhysicalClosure = 22,
    MountClosureUnavailable = 23,
    SessionPlan = 24,
    WriteSetWrite = 25,
    TransactionWrite = 26,
    DataFlush = 27,
    AnchorWrite = 28,
    AnchorFlush = 29,
    OwnerPromotion = 30,
    Ready = 31,
    RuntimeState = 32,
}

/// Validate one virtio-rng used-ring element for the single-descriptor queue. Entropy devices may
/// legally complete only a prefix; the driver accumulates these prefixes until one fixed service
/// batch is full and never publishes a partial batch.
pub const fn validate_rng_completion(remaining: u32, used_id: u32, used_len: u32) -> Option<u32> {
    if remaining == 0
        || remaining as u64 > shared::entropy_source::ENTROPY_SOURCE_BATCH_BYTES
        || used_id != 0
        || used_len == 0
        || used_len > remaining
    {
        None
    } else {
        Some(used_len)
    }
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
) -> MmSystemMemoryProviderStatus {
    match error {
        MmRuntimeLayoutError::InvalidRequest => MmSystemMemoryProviderStatus::InvalidRequest,
        MmRuntimeLayoutError::UnauthorizedCaller => MmSystemMemoryProviderStatus::NotAuthorized,
        MmRuntimeLayoutError::StaleRequest | MmRuntimeLayoutError::StaleReservation => {
            MmSystemMemoryProviderStatus::StaleRequest
        }
        MmRuntimeLayoutError::CapacityExceeded => MmSystemMemoryProviderStatus::CapacityExceeded,
        MmRuntimeLayoutError::WrongPhase => MmSystemMemoryProviderStatus::WrongPhase,
        MmRuntimeLayoutError::NotActive => MmSystemMemoryProviderStatus::Unavailable,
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
    use core::cell::Cell;

    #[test]
    fn bootstrap_retry_exhaustion_has_no_fifth_attempt_or_final_yield() {
        let attempts = Cell::new(0);
        let yields = Cell::new(0);
        assert_eq!(
            retry_bootstrap_request::<u32>(
                || {
                    attempts.set(attempts.get() + 1);
                    Ok(None)
                },
                || yields.set(yields.get() + 1),
            ),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(attempts.get(), 4);
        assert_eq!(yields.get(), 3);
    }

    #[test]
    fn bootstrap_retry_can_succeed_on_the_fourth_attempt() {
        let attempts = Cell::new(0);
        let yields = Cell::new(0);
        assert_eq!(
            retry_bootstrap_request(
                || {
                    attempts.set(attempts.get() + 1);
                    Ok((attempts.get() == 4).then_some(0xA5u32))
                },
                || yields.set(yields.get() + 1),
            ),
            Ok(0xA5)
        );
        assert_eq!(attempts.get(), 4);
        assert_eq!(yields.get(), 3);
    }

    #[test]
    fn bootstrap_retry_propagates_fatal_error_immediately() {
        let attempts = Cell::new(0);
        let yields = Cell::new(0);
        assert_eq!(
            retry_bootstrap_request::<u32>(
                || {
                    attempts.set(attempts.get() + 1);
                    Err(KernelStatus::ProviderDead)
                },
                || yields.set(yields.get() + 1),
            ),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(attempts.get(), 1);
        assert_eq!(yields.get(), 0);
    }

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
            MmSystemMemoryProviderStatus::NotAuthorized
        );
        assert_eq!(
            mm_runtime_layout_failure_status(MmRuntimeLayoutError::StaleReservation),
            MmSystemMemoryProviderStatus::StaleRequest
        );
        assert_eq!(
            mm_runtime_layout_failure_status(MmRuntimeLayoutError::NotActive),
            MmSystemMemoryProviderStatus::Unavailable
        );
    }

    #[test]
    fn rng_completion_accepts_partial_progress_but_never_zero_or_overrun() {
        assert_eq!(validate_rng_completion(4096, 0, 1024), Some(1024));
        assert_eq!(validate_rng_completion(3072, 0, 3072), Some(3072));
        assert_eq!(validate_rng_completion(4096, 0, 0), None);
        assert_eq!(validate_rng_completion(4096, 1, 4096), None);
        assert_eq!(validate_rng_completion(4096, 0, 4097), None);
        assert_eq!(validate_rng_completion(0, 0, 1), None);
    }
}

#[cfg(all(test, feature = "c4-memory-import", not(target_os = "scriptos")))]
mod package_heap_tests;
