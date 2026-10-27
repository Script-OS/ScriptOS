//! ScriptOS Native SYSTEM service implementations.
//!
//! This crate is the target BootServiceSet service family. It is intentionally separate from the
//! frozen `sos-services` regression runtime: no PID routing, legacy Message, QEMU-loader address,
//! scenario branch or raw syscall is accepted here.

#![no_std]

#[cfg(any(feature = "vfs-service", feature = "package-verification", test))]
extern crate alloc;

#[cfg(any(target_os = "scriptos", feature = "package-verification", test))]
pub mod assembler_catalog;
#[cfg(any(feature = "package-verification", test))]
mod assembler_namespace;
#[cfg(all(feature = "package-verification", any(target_os = "scriptos", test)))]
pub use assembler_namespace::{
    NamespaceResponsePage, NamespaceService, NamespaceServiceError, NamespaceServiceProgress,
};
#[cfg(all(
    feature = "c4-memory-import",
    feature = "package-verification",
    any(target_os = "scriptos", test)
))]
pub mod assembler_ordinary;
#[cfg(all(feature = "c4-memory-import", feature = "package-verification", any(target_os = "scriptos", test)))]
pub mod assembler_completion;
pub mod assembler_preparation;
#[cfg(any(feature = "package-verification", test))]
pub mod assembler_blueprint;
#[cfg(any(target_os = "scriptos", test))]
pub mod assembler_prepare;
#[cfg(any(target_os = "scriptos", test))]
pub mod assembler_raw;
#[cfg(any(target_os = "scriptos", test))]
pub mod assembler_runtime;
#[cfg(any(feature = "package-verification", test))]
pub mod assembly_operations;
#[cfg(any(feature = "package-verification", test))]
pub mod assembly_runtime;
#[cfg(any(target_os = "scriptos", test))]
pub mod audit_persistence;
#[cfg(any(target_os = "scriptos", feature = "package-verification", test))]
mod boot_invocation;
#[cfg(all(feature = "c4-memory-import", any(target_os = "scriptos", test)))]
pub mod bootstrap_heap;
#[cfg(any(target_os = "scriptos", test))]
pub mod credential_kdf;
pub mod credential_recovery;
#[cfg(any(target_os = "scriptos", test))]
pub mod credential_activation;
#[cfg(any(target_os = "scriptos", test))]
pub mod credential_attempt;
#[cfg(any(target_os = "scriptos", test))]
pub mod credential_dummy;
#[cfg(all(feature = "c4-memory-import", any(target_os = "scriptos", test)))]
pub mod credential_verify;
#[cfg(any(target_os = "scriptos", test))]
pub mod credential_runtime;
pub mod device_data;
#[cfg(any(target_os = "scriptos", test))]
pub mod identity_raw;
pub mod identity_recovery;
#[cfg(any(target_os = "scriptos", test))]
pub mod identity_runtime;
#[cfg(any(target_os = "scriptos", test))]
pub mod identity_admission;
/// MM-2/PAGER-2 anonymous slice: commitment, anonymous zero pages and stack growth.
pub mod mm_core;
#[cfg(any(feature = "package-verification", test))]
pub mod mm_ordinary_input;
pub mod mm_registry;
pub mod package_catalog;
#[cfg(any(all(target_os = "scriptos", feature = "package-verification"), test))]
pub mod package_raw;
pub mod package_recovery;
#[cfg(any(all(target_os = "scriptos", feature = "package-verification"), test))]
pub mod package_runtime;
pub mod pm_ordinary;
pub mod service_loader;
pub mod shell_syntax;
pub mod terminal_session;
#[cfg(any(target_os = "scriptos", test))]
pub mod terminal_client;
#[cfg(any(target_os = "scriptos", test))]
pub mod shell_runtime;
#[cfg(any(target_os="scriptos",test))]
pub mod file_actions_runtime;
#[cfg(any(target_os="scriptos",test))]
pub mod environment_actions_runtime;
#[cfg(any(target_os = "scriptos", test))]
pub mod terminal_runtime;
#[cfg(all(feature = "c4-memory-import", any(target_os = "scriptos", test)))]
pub mod uart_runtime;
#[cfg(any(feature = "vfs-service", test))]
pub mod vfs_tree;
#[cfg(any(feature = "vfs-service", test))]
pub mod vfs_runtime;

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

/// Run one root request with the shared attempt ceiling bound by its Ready contract. `None` is
/// the only retryable result; typed errors remain terminal, and final exhaustion does not yield.
/// The caller retains the same runtime deadline and supplies its effect-sensitive exhaustion.
pub fn retry_root_request<T, E>(
    mut attempt: impl FnMut() -> Result<Option<T>, E>,
    mut retry_yield: impl FnMut(),
    exhausted: E,
) -> Result<T, E> {
    for attempt_index in 0..shared::system_boot::C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS {
        match attempt()? {
            Some(value) => return Ok(value),
            None if attempt_index + 1 < shared::system_boot::C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS => {
                retry_yield()
            }
            None => {}
        }
    }
    Err(exhausted)
}

/// Raw runtime failures remain either a known provider outcome or a fail-stop consequence.
/// Fatal is returned to the owner so verifier borrows and mutation scratch can close first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawStoreRuntimeError {
    Provider(shared::raw_store_service::RawStoreProviderStatus),
    Fatal,
}

/// A refused Start has no Invocation or Block effect and its descriptor is already closed.
/// Other failures retain their original custody and terminal semantics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawStoreBlockCallError {
    Kernel(KernelCallError),
    StartRefused(KernelStatus),
}

impl RawStoreBlockCallError {
    pub fn kernel_error(self) -> KernelCallError {
        match self {
            Self::Kernel(error) => error,
            Self::StartRefused(status) => KernelCallError::Kernel(status),
        }
    }
}

/// Execute one runtime Block I/O with its original deadline and finite queue retries.
/// `call_once` must return only after the original invocation/snapshot custody closes;
/// a late cancelled result must remain an error, never a retryable provider envelope.
pub fn retry_raw_store_block(
    request: shared::block_service::BlockEndpointRequest,
    deadline: shared::kernel_abi::AbsoluteDeadline,
    prior_write_effect: bool,
    remaining_storage_invocations: &mut u32,
    mut call_once: impl FnMut(
        shared::block_service::BlockEndpointRequest,
        shared::kernel_abi::AbsoluteDeadline,
    ) -> Result<
        shared::block_service::BlockServiceReply,
        RawStoreBlockCallError,
    >,
    retry_yield: impl FnMut(),
) -> Result<(), RawStoreRuntimeError> {
    use shared::block_service::{
        BlockEndpointRequest as Request, BlockServiceProviderStatus as Status,
    };
    use shared::raw_store_service::RawStoreProviderStatus as Provider;
    use RawStoreRuntimeError::{Fatal, Provider as Known};
    let read = matches!(request, Request::Read { .. });
    let effect_free = read || matches!(request, Request::Write { .. }) && !prior_write_effect;
    if matches!(request, Request::DescribeNamespace) {
        return Err(Fatal);
    }
    let exhausted = if effect_free {
        Known(Provider::ResourceExhausted)
    } else {
        Fatal
    };
    if *remaining_storage_invocations == 0 {
        return Err(exhausted);
    }
    retry_root_request(
        || {
            if *remaining_storage_invocations == 0 {
                return Err(exhausted);
            }
            *remaining_storage_invocations -= 1;
            match call_once(request, deadline) {
                Ok(reply) => match reply.status() {
                    Status::Success => Ok(Some(())),
                    Status::QueueExhausted if *remaining_storage_invocations == 0 => Err(exhausted),
                    Status::QueueExhausted => Ok(None),
                    Status::Cancelled if effect_free => Err(Known(Provider::Cancelled)),
                    Status::Unavailable if effect_free => Err(Known(Provider::Unavailable)),
                    Status::DeviceError | Status::CompletionUnknown if read => {
                        Err(Known(Provider::Unavailable))
                    }
                    _ => Err(Fatal),
                },
                Err(RawStoreBlockCallError::StartRefused(KernelStatus::WouldBlock))
                    if *remaining_storage_invocations == 0 =>
                {
                    Err(exhausted)
                }
                Err(RawStoreBlockCallError::StartRefused(KernelStatus::WouldBlock)) => Ok(None),
                Err(RawStoreBlockCallError::Kernel(KernelCallError::Kernel(
                    KernelStatus::WouldBlock,
                ))) if read && *remaining_storage_invocations == 0 => Err(exhausted),
                Err(RawStoreBlockCallError::Kernel(KernelCallError::Kernel(
                    KernelStatus::WouldBlock,
                ))) if read => Ok(None),
                Err(RawStoreBlockCallError::Kernel(KernelCallError::Kernel(
                    KernelStatus::Cancelled
                    | KernelStatus::DeadlineExceeded
                    | KernelStatus::ClockEpochMismatch,
                )))
                | Err(RawStoreBlockCallError::StartRefused(
                    KernelStatus::Cancelled
                    | KernelStatus::DeadlineExceeded
                    | KernelStatus::ClockEpochMismatch,
                )) if read => Err(Known(Provider::Cancelled)),
                Err(_) => Err(Fatal),
            }
        },
        retry_yield,
        exhausted,
    )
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
            retry_root_request::<u32, KernelStatus>(
                || {
                    attempts.set(attempts.get() + 1);
                    Ok(None)
                },
                || yields.set(yields.get() + 1),
                KernelStatus::ResourceExhausted,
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
            retry_root_request(
                || {
                    attempts.set(attempts.get() + 1);
                    Ok((attempts.get() == 4).then_some(0xA5u32))
                },
                || yields.set(yields.get() + 1),
                KernelStatus::ResourceExhausted,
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
            retry_root_request::<u32, KernelStatus>(
                || {
                    attempts.set(attempts.get() + 1);
                    Err(KernelStatus::ProviderDead)
                },
                || yields.set(yields.get() + 1),
                KernelStatus::ResourceExhausted,
            ),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(attempts.get(), 1);
        assert_eq!(yields.get(), 0);
    }

    fn raw_block_script_with_remaining(
        request: shared::block_service::BlockEndpointRequest,
        write_effect: bool,
        remaining: &mut u32,
        script: alloc::vec::Vec<
            Result<shared::block_service::BlockServiceReply, RawStoreBlockCallError>,
        >,
    ) -> (Result<(), RawStoreRuntimeError>, usize, usize, usize) {
        let deadline = shared::kernel_abi::AbsoluteDeadline {
            clock_epoch: 7,
            reserved: 0,
            ticks: 100,
        };
        let attempts = Cell::new(0);
        let yields = Cell::new(0);
        let mut replies = script.into_iter();
        let result = retry_raw_store_block(
            request,
            deadline,
            write_effect,
            remaining,
            |actual_request, actual_deadline| {
                assert_eq!(actual_request, request);
                assert_eq!(actual_deadline, deadline);
                attempts.set(attempts.get() + 1);
                replies.next().expect("unexpected extra Block attempt")
            },
            || yields.set(yields.get() + 1),
        );
        (result, attempts.get(), yields.get(), replies.len())
    }

    fn raw_block_script(
        request: shared::block_service::BlockEndpointRequest,
        write_effect: bool,
        script: alloc::vec::Vec<
            Result<shared::block_service::BlockServiceReply, RawStoreBlockCallError>,
        >,
    ) -> (Result<(), RawStoreRuntimeError>, usize, usize, usize) {
        let mut remaining = shared::system_boot::RAW_STORE_REQUEST_MAX_STORAGE_INVOCATIONS - 1;
        raw_block_script_with_remaining(request, write_effect, &mut remaining, script)
    }

    fn raw_block_request(write: bool) -> shared::block_service::BlockEndpointRequest {
        use shared::block_service::BlockEndpointRequest;
        use shared::kernel_abi::{HandleType, RawHandle};
        let buffer = RawHandle::new(30, 1, HandleType::Buffer).unwrap();
        if write {
            BlockEndpointRequest::write(12, 8, 0, buffer).unwrap()
        } else {
            BlockEndpointRequest::read(12, 8, 0, buffer).unwrap()
        }
    }

    fn block_reply(
        status: shared::block_service::BlockServiceProviderStatus,
    ) -> Result<shared::block_service::BlockServiceReply, RawStoreBlockCallError> {
        Ok(shared::block_service::BlockServiceReply::new(status))
    }

    #[test]
    fn runtime_storage_budget_counts_each_start_and_preserves_the_original_deadline() {
        use shared::block_service::BlockServiceProviderStatus::{QueueExhausted, Success};
        let mut remaining = 3;
        assert_eq!(
            raw_block_script_with_remaining(
                raw_block_request(false),
                false,
                &mut remaining,
                alloc::vec![
                    block_reply(QueueExhausted),
                    Err(RawStoreBlockCallError::Kernel(KernelCallError::Kernel(
                        KernelStatus::WouldBlock
                    ))),
                    block_reply(Success),
                ],
            ),
            (Ok(()), 3, 2, 0)
        );
        assert_eq!(remaining, 0);
    }

    #[test]
    fn runtime_storage_budget_zero_and_last_retryable_attempt_have_no_extra_yield() {
        use shared::block_service::{
            BlockEndpointRequest, BlockServiceProviderStatus::QueueExhausted,
        };
        use shared::raw_store_service::RawStoreProviderStatus;
        let mut no_budget = 0;
        assert_eq!(
            raw_block_script_with_remaining(
                raw_block_request(false),
                false,
                &mut no_budget,
                alloc::vec![block_reply(QueueExhausted)]
            ),
            (
                Err(RawStoreRuntimeError::Provider(
                    RawStoreProviderStatus::ResourceExhausted
                )),
                0,
                0,
                1
            )
        );
        let mut no_budget_write = 0;
        assert_eq!(
            raw_block_script_with_remaining(
                raw_block_request(true),
                false,
                &mut no_budget_write,
                alloc::vec![block_reply(QueueExhausted)],
            ),
            (
                Err(RawStoreRuntimeError::Provider(
                    RawStoreProviderStatus::ResourceExhausted
                )),
                0,
                0,
                1,
            )
        );
        let mut last_read = 1;
        assert_eq!(
            raw_block_script_with_remaining(
                raw_block_request(false),
                false,
                &mut last_read,
                alloc::vec![block_reply(QueueExhausted)]
            ),
            (
                Err(RawStoreRuntimeError::Provider(
                    RawStoreProviderStatus::ResourceExhausted
                )),
                1,
                0,
                0
            )
        );
        let mut last_read_would_block = 1;
        assert_eq!(
            raw_block_script_with_remaining(
                raw_block_request(false),
                false,
                &mut last_read_would_block,
                alloc::vec![Err(RawStoreBlockCallError::Kernel(
                    KernelCallError::Kernel(KernelStatus::WouldBlock)
                ))],
            ),
            (
                Err(RawStoreRuntimeError::Provider(
                    RawStoreProviderStatus::ResourceExhausted
                )),
                1,
                0,
                0,
            )
        );
        assert_eq!(last_read_would_block, 0);
        let mut last_write = 1;
        assert_eq!(
            raw_block_script_with_remaining(
                raw_block_request(true),
                true,
                &mut last_write,
                alloc::vec![block_reply(QueueExhausted)]
            ),
            (Err(RawStoreRuntimeError::Fatal), 1, 0, 0)
        );
        let mut flush_budget = 1;
        assert_eq!(
            raw_block_script_with_remaining(
                BlockEndpointRequest::Flush,
                false,
                &mut flush_budget,
                alloc::vec![block_reply(QueueExhausted)]
            ),
            (Err(RawStoreRuntimeError::Fatal), 1, 0, 0)
        );
        let mut no_budget_after_write = 0;
        assert_eq!(
            raw_block_script_with_remaining(
                raw_block_request(true),
                true,
                &mut no_budget_after_write,
                alloc::vec![block_reply(QueueExhausted)],
            ),
            (Err(RawStoreRuntimeError::Fatal), 0, 0, 1)
        );
        let mut no_budget_for_flush = 0;
        assert_eq!(
            raw_block_script_with_remaining(
                BlockEndpointRequest::Flush,
                false,
                &mut no_budget_for_flush,
                alloc::vec![block_reply(QueueExhausted)],
            ),
            (Err(RawStoreRuntimeError::Fatal), 0, 0, 1)
        );
    }

    #[test]
    fn runtime_storage_budget_accumulates_across_page_reads_without_reset() {
        use shared::block_service::BlockServiceProviderStatus::{QueueExhausted, Success};
        use shared::raw_store_service::RawStoreProviderStatus;
        let mut remaining = 3;
        assert_eq!(
            raw_block_script_with_remaining(
                raw_block_request(false),
                false,
                &mut remaining,
                alloc::vec![block_reply(QueueExhausted), block_reply(Success)],
            ),
            (Ok(()), 2, 1, 0)
        );
        assert_eq!(remaining, 1);
        assert_eq!(
            raw_block_script_with_remaining(
                raw_block_request(false),
                false,
                &mut remaining,
                alloc::vec![block_reply(Success)],
            ),
            (Ok(()), 1, 0, 0)
        );
        assert_eq!(remaining, 0);
        assert_eq!(
            raw_block_script_with_remaining(
                raw_block_request(false),
                false,
                &mut remaining,
                alloc::vec![block_reply(Success)],
            ),
            (
                Err(RawStoreRuntimeError::Provider(
                    RawStoreProviderStatus::ResourceExhausted
                )),
                0,
                0,
                1
            )
        );
    }

    #[test]
    fn runtime_read_mixed_backpressure_shares_four_attempts_and_original_deadline() {
        use shared::block_service::BlockServiceProviderStatus::{QueueExhausted, Success};
        use shared::raw_store_service::RawStoreProviderStatus;
        let blocked = || {
            Err(RawStoreBlockCallError::Kernel(KernelCallError::Kernel(
                KernelStatus::WouldBlock,
            )))
        };
        assert_eq!(
            raw_block_script(
                raw_block_request(false),
                false,
                alloc::vec![
                    block_reply(QueueExhausted),
                    blocked(),
                    block_reply(QueueExhausted),
                    block_reply(Success),
                ]
            ),
            (Ok(()), 4, 3, 0)
        );
        assert_eq!(
            raw_block_script(
                raw_block_request(false),
                false,
                alloc::vec![
                    block_reply(QueueExhausted),
                    blocked(),
                    block_reply(QueueExhausted),
                    blocked(),
                    block_reply(Success),
                ]
            ),
            (
                Err(RawStoreRuntimeError::Provider(
                    RawStoreProviderStatus::ResourceExhausted
                )),
                4,
                3,
                1
            )
        );
    }

    #[test]
    fn runtime_write_exhaustion_switches_to_fatal_after_the_first_success() {
        use shared::block_service::BlockServiceProviderStatus::{QueueExhausted, Success};
        use shared::raw_store_service::RawStoreProviderStatus;
        let queue = || alloc::vec![block_reply(QueueExhausted); 4];
        assert_eq!(
            raw_block_script(raw_block_request(true), false, queue()),
            (
                Err(RawStoreRuntimeError::Provider(
                    RawStoreProviderStatus::ResourceExhausted
                )),
                4,
                3,
                0
            )
        );
        assert_eq!(
            raw_block_script(
                raw_block_request(true),
                false,
                alloc::vec![block_reply(Success)]
            ),
            (Ok(()), 1, 0, 0)
        );
        // The successful first Write makes every later page refusal a stop-and-recover outcome.
        assert_eq!(
            raw_block_script(raw_block_request(true), true, queue()),
            (Err(RawStoreRuntimeError::Fatal), 4, 3, 0)
        );
    }

    #[test]
    fn runtime_flush_exhaustion_is_fatal_without_any_effect_free_override() {
        use shared::block_service::{
            BlockEndpointRequest, BlockServiceProviderStatus::QueueExhausted,
        };
        // The same helper owns both DataFlush and AnchorFlush. Neither can refund written data.
        for write_effect in [false, true] {
            assert_eq!(
                raw_block_script(
                    BlockEndpointRequest::Flush,
                    write_effect,
                    alloc::vec![block_reply(QueueExhausted); 4]
                ),
                (Err(RawStoreRuntimeError::Fatal), 4, 3, 0)
            );
        }
    }

    #[test]
    fn runtime_cancelled_late_queue_envelopes_and_custody_errors_do_not_retry() {
        use shared::block_service::{
            BlockEndpointRequest, BlockServiceProviderStatus::QueueExhausted,
        };
        use shared::raw_store_service::RawStoreProviderStatus;
        for status in [
            KernelStatus::Cancelled,
            KernelStatus::DeadlineExceeded,
            KernelStatus::ClockEpochMismatch,
        ] {
            assert_eq!(
                raw_block_script(
                    raw_block_request(false),
                    false,
                    alloc::vec![
                        Err(RawStoreBlockCallError::Kernel(KernelCallError::Kernel(
                            status
                        ))),
                        block_reply(QueueExhausted),
                    ]
                ),
                (
                    Err(RawStoreRuntimeError::Provider(
                        RawStoreProviderStatus::Cancelled
                    )),
                    1,
                    0,
                    1
                )
            );
        }
        for request in [
            raw_block_request(false),
            raw_block_request(true),
            BlockEndpointRequest::Flush,
        ] {
            assert_eq!(
                raw_block_script(
                    request,
                    false,
                    alloc::vec![
                        Err(RawStoreBlockCallError::Kernel(
                            KernelCallError::NonCanonicalSuccess
                        )),
                        block_reply(QueueExhausted),
                    ]
                ),
                (Err(RawStoreRuntimeError::Fatal), 1, 0, 1)
            );
        }
        // A post-Start Write error never gains the Read-only WouldBlock retry rule.
        assert_eq!(
            raw_block_script(
                raw_block_request(true),
                false,
                alloc::vec![
                    Err(RawStoreBlockCallError::Kernel(KernelCallError::Kernel(
                        KernelStatus::WouldBlock
                    ))),
                    block_reply(QueueExhausted),
                ]
            ),
            (Err(RawStoreRuntimeError::Fatal), 1, 0, 1)
        );
    }

    #[test]
    fn runtime_provider_failures_preserve_read_and_write_effect_boundaries() {
        use shared::block_service::{BlockEndpointRequest, BlockServiceProviderStatus as Status};
        use shared::raw_store_service::RawStoreProviderStatus as Provider;
        for (status, read_error, first_write_error) in [
            (
                Status::Cancelled,
                RawStoreRuntimeError::Provider(Provider::Cancelled),
                RawStoreRuntimeError::Provider(Provider::Cancelled),
            ),
            (
                Status::Unavailable,
                RawStoreRuntimeError::Provider(Provider::Unavailable),
                RawStoreRuntimeError::Provider(Provider::Unavailable),
            ),
            (
                Status::DeviceError,
                RawStoreRuntimeError::Provider(Provider::Unavailable),
                RawStoreRuntimeError::Fatal,
            ),
            (
                Status::CompletionUnknown,
                RawStoreRuntimeError::Provider(Provider::Unavailable),
                RawStoreRuntimeError::Fatal,
            ),
            (
                Status::InvalidRequest,
                RawStoreRuntimeError::Fatal,
                RawStoreRuntimeError::Fatal,
            ),
            (
                Status::NotAuthorized,
                RawStoreRuntimeError::Fatal,
                RawStoreRuntimeError::Fatal,
            ),
        ] {
            for (request, effect, expected) in [
                (raw_block_request(false), false, read_error),
                (raw_block_request(true), false, first_write_error),
                (raw_block_request(true), true, RawStoreRuntimeError::Fatal),
                (
                    BlockEndpointRequest::Flush,
                    true,
                    RawStoreRuntimeError::Fatal,
                ),
            ] {
                assert_eq!(
                    raw_block_script(request, effect, alloc::vec![block_reply(status)]),
                    (Err(expected), 1, 0, 0)
                );
            }
        }
        assert_eq!(
            raw_block_script(
                BlockEndpointRequest::DescribeNamespace,
                false,
                alloc::vec![]
            ),
            (Err(RawStoreRuntimeError::Fatal), 0, 0, 0)
        );
    }

    #[test]
    fn runtime_block_start_refusal_and_provider_queue_share_four_attempts() {
        use shared::block_service::{BlockEndpointRequest, BlockServiceProviderStatus as Status};
        for (request, prior_write) in [
            (raw_block_request(false), false),
            (raw_block_request(true), false),
            (raw_block_request(true), true),
            (BlockEndpointRequest::Flush, true),
        ] {
            let mut remaining = 4;
            assert_eq!(
                raw_block_script_with_remaining(
                    request,
                    prior_write,
                    &mut remaining,
                    alloc::vec![
                        Err(RawStoreBlockCallError::StartRefused(
                            KernelStatus::WouldBlock
                        )),
                        block_reply(Status::QueueExhausted),
                        Err(RawStoreBlockCallError::StartRefused(
                            KernelStatus::WouldBlock
                        )),
                        block_reply(Status::Success),
                    ],
                ),
                (Ok(()), 4, 3, 0),
            );
            assert_eq!(remaining, 0);
        }
    }

    #[test]
    fn runtime_block_start_refusal_exhaustion_retains_effect_and_work_boundaries() {
        use shared::block_service::BlockEndpointRequest;
        use shared::raw_store_service::RawStoreProviderStatus;
        let exhausted = RawStoreRuntimeError::Provider(RawStoreProviderStatus::ResourceExhausted);
        for (request, prior_write, expected) in [
            (raw_block_request(false), false, exhausted),
            (raw_block_request(true), false, exhausted),
            (raw_block_request(true), true, RawStoreRuntimeError::Fatal),
            (
                BlockEndpointRequest::Flush,
                false,
                RawStoreRuntimeError::Fatal,
            ),
        ] {
            for (budget, attempts, yields) in [(0, 0, 0), (1, 1, 0), (3, 3, 2), (8, 4, 3)] {
                let mut remaining = budget;
                assert_eq!(
                    raw_block_script_with_remaining(
                        request,
                        prior_write,
                        &mut remaining,
                        alloc::vec![
                            Err(RawStoreBlockCallError::StartRefused(KernelStatus::WouldBlock)); 5
                        ],
                    ),
                    (Err(expected), attempts, yields, 5 - attempts),
                );
                assert_eq!(remaining, budget - attempts as u32);
            }
        }
    }

    #[test]
    fn runtime_write_and_flush_never_retry_post_start_or_cleanup_errors() {
        use shared::block_service::{BlockEndpointRequest, BlockServiceProviderStatus as Status};
        for request in [raw_block_request(true), BlockEndpointRequest::Flush] {
            for prior_write in [false, true] {
                for error in [
                    KernelCallError::Kernel(KernelStatus::WouldBlock),
                    KernelCallError::NonCanonicalSuccess,
                    KernelCallError::UnknownKernelStatus(99),
                ] {
                    assert_eq!(
                        raw_block_script(
                            request,
                            prior_write,
                            alloc::vec![
                                Err(RawStoreBlockCallError::Kernel(error)),
                                block_reply(Status::Success),
                            ],
                        ),
                        (Err(RawStoreRuntimeError::Fatal), 1, 0, 1),
                    );
                }
            }
        }
    }

    #[test]
    fn runtime_block_other_start_refusals_remain_terminal() {
        use shared::block_service::{BlockEndpointRequest, BlockServiceProviderStatus as Status};
        use shared::raw_store_service::RawStoreProviderStatus;
        for status in [
            KernelStatus::ResourceExhausted,
            KernelStatus::AuditUnavailable,
            KernelStatus::Cancelled,
            KernelStatus::DeadlineExceeded,
            KernelStatus::ClockEpochMismatch,
        ] {
            for request in [
                raw_block_request(false),
                raw_block_request(true),
                BlockEndpointRequest::Flush,
            ] {
                let expected = if matches!(request, BlockEndpointRequest::Read { .. })
                    && matches!(
                        status,
                        KernelStatus::Cancelled
                            | KernelStatus::DeadlineExceeded
                            | KernelStatus::ClockEpochMismatch
                    ) {
                    RawStoreRuntimeError::Provider(RawStoreProviderStatus::Cancelled)
                } else {
                    RawStoreRuntimeError::Fatal
                };
                assert_eq!(
                    raw_block_script(
                        request,
                        false,
                        alloc::vec![
                            Err(RawStoreBlockCallError::StartRefused(status)),
                            block_reply(Status::Success),
                        ],
                    ),
                    (Err(expected), 1, 0, 1),
                );
            }
        }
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

#[cfg(all(target_os="scriptos",feature="c4-memory-import"))]
pub mod native_allocator;
#[cfg(all(any(feature="vfs-service",test),any(target_os="scriptos",test)))]
pub mod vfs_provider;

#[cfg(any(target_os="scriptos",test))]
pub mod workspace_client;

#[cfg(any(target_os="scriptos",test))]
pub mod environment_runtime;

#[cfg(all(feature="package-verification",any(target_os="scriptos",test)))]
pub mod environment_launch;

#[cfg(any(target_os = "scriptos", test))]
pub mod namespace_user_client;

#[cfg(any(target_os = "scriptos", test))]
mod shell_action;
