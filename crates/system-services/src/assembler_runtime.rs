//! Native assembler bootstrap: StartupData selector then catalog (two Ordinary pages),
//! Identity (one Ordinary page), and domain-4 raw (one Ordinary page) MM owner windows.
//! Preparation and Ready live in Entry; this module does not call them.

use crate::boot_invocation;
use runtime_native::trap::{InvocationStartResult, KernelCallError, KernelCallSuccess, TrapCall};
use shared::kernel_abi::{KernelStatus, RawHandle};
use shared::memory_service::{
    MmSystemMemoryProtocolError, MmSystemMemoryProviderStatus, MmSystemMemoryReply,
    MmSystemMemoryRequest, MmSystemMemoryRequestId,
};
use shared::startup_abi::{AssemblerBootProvisioning, StartupDataView, StartupEnvironment};
use shared::system_boot::*;

const PAGE_BYTES: usize = 4096;
const CATALOG_WINDOW_BYTES: usize =
    shared::system_boot::ASSEMBLER_CATALOG_BULK_PAGE_COUNT as usize * PAGE_BYTES;
const RAW_WINDOW_BYTES: usize =
    shared::system_boot::ASSEMBLER_RAW_READ_PAGE_COUNT as usize * PAGE_BYTES;
const _: () = assert!(CATALOG_WINDOW_BYTES == shared::package_catalog_service::WINDOW_BYTES);
const _: () = assert!(RAW_WINDOW_BYTES == PAGE_BYTES);

/// Entry gate: BootRoot identity then the assembler typed selector. expected_store is
/// `binding.store_id`; the wrong kind or an absent region fails closed.
pub fn boot_selector(data: StartupDataView<'_>) -> Result<AssemblerBootProvisioning, KernelStatus> {
    if data.header().entry_contract != ASSEMBLER_ENTRY_CONTRACT_ID
        || data.header().argv_count != 0
        || data.header().environment != StartupEnvironment::NoEnvironment
    {
        return Err(KernelStatus::AbiRevisionMismatch);
    }
    data.assembler_boot_provisioning()
        .map_err(|_| KernelStatus::AbiRevisionMismatch)
}

#[cfg(target_os = "scriptos")]
pub fn acquire_windows(
    catalog_gva: u64,
    identity_gva: u64,
    raw_gva: u64,
) -> Result<[RawHandle; 3], KernelCallError> {
    acquire_with(catalog_gva, identity_gva, raw_gva, &mut |call| {
        // SAFETY: this bootstrap helper makes only bounded window-acquisition calls before
        // creating owner-page references.
        unsafe { runtime_native::trap::invoke(call) }
    })
}

fn acquire_with(
    catalog_gva: u64,
    identity_gva: u64,
    raw_gva: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<[RawHandle; 3], KernelCallError> {
    if !separate_windows(
        catalog_gva,
        CATALOG_WINDOW_BYTES as u64,
        identity_gva,
        PAGE_BYTES as u64,
    ) || !separate_windows(
        catalog_gva,
        CATALOG_WINDOW_BYTES as u64,
        raw_gva,
        RAW_WINDOW_BYTES as u64,
    ) || !separate_windows(
        identity_gva,
        PAGE_BYTES as u64,
        raw_gva,
        RAW_WINDOW_BYTES as u64,
    ) {
        return Err(KernelCallError::NonCanonicalSuccess);
    }
    let catalog = acquire_one(
        1,
        ASSEMBLER_CATALOG_PROFILE_KEY,
        catalog_gva,
        CATALOG_WINDOW_BYTES as u64,
        execute,
    )?;
    let identity = acquire_one(
        2,
        ASSEMBLER_IDENTITY_PROFILE_KEY,
        identity_gva,
        PAGE_BYTES as u64,
        execute,
    )?;
    let raw = acquire_one(
        3,
        ASSEMBLER_RAW_PROFILE_KEY,
        raw_gva,
        RAW_WINDOW_BYTES as u64,
        execute,
    )?;
    if catalog == identity || catalog == raw || identity == raw {
        return Err(KernelCallError::NonCanonicalSuccess);
    }
    Ok([catalog, identity, raw])
}

fn acquire_one(
    id: u64,
    key: shared::kernel_abi::BulkBufferProfileKey,
    expected_gva: u64,
    expected_length: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawHandle, KernelCallError> {
    let handles = assembler_initial_handles();
    let end = boot_invocation::deadline(
        handles[ASSEMBLER_CLOCK_SLOT as usize],
        ASSEMBLER_CALL_DEADLINE_TICKS,
        execute,
    )?;
    let request = MmSystemMemoryRequest::AcquireBulkBufferWindow {
        request: MmSystemMemoryRequestId::new(id).ok_or(KernelCallError::NonCanonicalSuccess)?,
        profile_key: key,
    };
    let endpoint = handles[ASSEMBLER_MEMORY_CLIENT_SLOT as usize];
    for attempt in 0..C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS {
        let start =
            TrapCall::mm_system_memory_invoke_start(endpoint, request, RawHandle::INVALID, end)
                .map_err(KernelCallError::Kernel)?;
        let invocation = execute(start)
            .and_then(InvocationStartResult::from_call_success)?
            .invocation();
        let result = boot_invocation::take_terminal(
            invocation,
            end,
            handles[ASSEMBLER_CLOCK_SLOT as usize],
            ASSEMBLER_CALL_DEADLINE_TICKS,
            execute,
        );
        let close = TrapCall::close_invocation(invocation)
            .map_err(KernelCallError::Kernel)
            .and_then(&mut *execute)
            .and_then(KernelCallSuccess::expect_empty);
        if close.is_err() {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        let reply =
            MmSystemMemoryReply::decode(request.operation(), result?).map_err(
                |error| match error {
                    MmSystemMemoryProtocolError::Transport(status)
                    | MmSystemMemoryProtocolError::Delivery(status) => {
                        KernelCallError::Kernel(status)
                    }
                    _ => KernelCallError::NonCanonicalSuccess,
                },
            )?;
        match reply {
            MmSystemMemoryReply::BulkBufferWindow {
                buffer,
                gva,
                length,
            } if gva == expected_gva && length == expected_length => return Ok(buffer),
            MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::Pending)
                if attempt + 1 < C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS =>
            {
                execute(TrapCall::yield_now()).and_then(KernelCallSuccess::expect_empty)?;
            }
            MmSystemMemoryReply::Failed(status) => {
                return Err(KernelCallError::Kernel(match status {
                    MmSystemMemoryProviderStatus::NotAuthorized => KernelStatus::OperationDenied,
                    MmSystemMemoryProviderStatus::Pending
                    | MmSystemMemoryProviderStatus::CapacityExceeded => {
                        KernelStatus::ResourceExhausted
                    }
                    _ => KernelStatus::WrongState,
                }))
            }
            _ => return Err(KernelCallError::NonCanonicalSuccess),
        }
    }
    Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
}

fn separate_windows(first: u64, first_len: u64, second: u64, second_len: u64) -> bool {
    first != 0
        && second != 0
        && first_len != 0
        && second_len != 0
        && first % PAGE_BYTES as u64 == 0
        && second % PAGE_BYTES as u64 == 0
        && first.checked_add(first_len).is_some_and(|end| {
            end <= second
                || second
                    .checked_add(second_len)
                    .is_some_and(|end| end <= first)
        })
}

#[cfg(test)]
#[path = "assembler_runtime_tests.rs"]
mod tests;
