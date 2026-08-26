//! ScriptOS Native SYSTEM service implementations.
//!
//! This crate is the target BootServiceSet service family. It is intentionally separate from the
//! frozen `sos-services` regression runtime: no PID routing, legacy Message, QEMU-loader address,
//! scenario branch or raw syscall is accepted here.

#![no_std]

pub mod device_data;

use runtime_native::trap::KernelCallError;
use shared::{
    boot_memory_import::{
        BootMemoryImportCollector, BootMemoryImportStreamError, BootMemoryImportStreamView,
        BOOT_MEMORY_IMPORT_CHUNK_WORDS,
    },
    kernel_abi::KernelStatus,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum MmBootstrapFailureStage {
    EntryContract = 1,
    SnapshotDescribe = 2,
    SnapshotRead = 3,
    SnapshotVerify = 4,
    Ready = 5,
    ReadyBoundary = 6,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmBootImportError {
    Kernel(KernelCallError),
    Stream(BootMemoryImportStreamError),
}

/// Fill and verify the SYSTEM MM's final BootWired registry storage without heap, user pointers or
/// a second buffer authority. The exact handoff reader remains outside this authority-free core.
pub fn stage_boot_memory_import<'a>(
    storage: &'a mut [u64],
    schema_revision: u32,
    logical_word_count: u64,
    mut read_chunk: impl FnMut(u64) -> Result<[u64; BOOT_MEMORY_IMPORT_CHUNK_WORDS], KernelCallError>,
) -> Result<BootMemoryImportStreamView<'a>, MmBootImportError> {
    let mut collector =
        BootMemoryImportCollector::new(storage, schema_revision, logical_word_count)
            .map_err(MmBootImportError::Stream)?;
    while collector.expected_chunk()
        < logical_word_count.div_ceil(BOOT_MEMORY_IMPORT_CHUNK_WORDS as u64)
    {
        let index = collector.expected_chunk();
        let words = read_chunk(index).map_err(MmBootImportError::Kernel)?;
        collector
            .push_chunk(index, words)
            .map_err(MmBootImportError::Stream)?;
    }
    collector.finish().map_err(MmBootImportError::Stream)
}

pub const fn mm_boot_import_failure_status(error: MmBootImportError) -> KernelStatus {
    match error {
        MmBootImportError::Kernel(error) => kernel_call_failure_status(error),
        MmBootImportError::Stream(BootMemoryImportStreamError::CapacityExceeded) => {
            KernelStatus::ResourceExhausted
        }
        MmBootImportError::Stream(_) => KernelStatus::AbiRevisionMismatch,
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
            mm_boot_import_failure_status(MmBootImportError::Stream(
                BootMemoryImportStreamError::CapacityExceeded
            )),
            KernelStatus::ResourceExhausted
        );
        assert_eq!(
            mm_boot_import_failure_status(MmBootImportError::Stream(
                BootMemoryImportStreamError::InvalidDigest
            )),
            KernelStatus::AbiRevisionMismatch
        );
        assert_eq!(
            mm_boot_import_failure_status(MmBootImportError::Kernel(KernelCallError::Kernel(
                KernelStatus::StalePermit
            ))),
            KernelStatus::StalePermit
        );
    }

    #[test]
    fn mm_import_staging_does_not_read_after_capacity_rejection() {
        let mut storage = [0u64; 4];
        let mut calls = 0;
        let result = stage_boot_memory_import(&mut storage, 1, 100, |_| {
            calls += 1;
            Ok([0; BOOT_MEMORY_IMPORT_CHUNK_WORDS])
        });
        assert_eq!(
            result,
            Err(MmBootImportError::Stream(
                BootMemoryImportStreamError::CapacityExceeded
            ))
        );
        assert_eq!(calls, 0);
    }
}
