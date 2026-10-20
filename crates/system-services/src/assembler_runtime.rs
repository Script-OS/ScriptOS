//! Native assembler bootstrap: StartupData selector then catalog (two Ordinary pages),
//! and raw (one Ordinary page) MM owner windows.
//! Preparation and Ready live in Entry; this module does not call them.

use crate::boot_invocation;
use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
use shared::kernel_abi::{KernelStatus, RawHandle};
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
pub fn boot_selector(
    data: StartupDataView<'_>,
    profile: Option<shared::boot_policy::M1AssemblerRootBuildProfile>,
) -> Result<AssemblerBootProvisioning<'_>, KernelStatus> {
    let provisioned = data.assembler_boot_provisioning()
        .map_err(|_| KernelStatus::AbiRevisionMismatch)?;
    if data.header().entry_contract != ASSEMBLER_ENTRY_CONTRACT_ID
        || data.header().total_bytes as usize > PAGE_BYTES
        || (data.header().argv_count != 0
            && !profile.is_some_and(|profile| profile.system() && profile.source_selection().is_some()))
        || data.header().environment != StartupEnvironment::NoEnvironment
        || provisioned.source_selection() != profile.and_then(|profile| profile.source_selection())
    {
        return Err(KernelStatus::AbiRevisionMismatch);
    }
    // Entry consumes a nonempty signed locator after the original Assembly commit and
    // before Ready. A source-free or verification-free root cannot fulfill that path.
    if provisioned.initial_selection_object_id().is_some()
        && (provisioned.source_selection().is_none() || !cfg!(feature = "package-verification"))
    {
        return Err(KernelStatus::WrongState);
    }
    Ok(provisioned)
}

#[cfg(target_os = "scriptos")]
pub fn acquire_windows(catalog_gva: u64, raw_gva: u64) -> Result<[RawHandle; 2], KernelCallError> {
    acquire_with(catalog_gva, raw_gva, &mut |call| {
        // SAFETY: this bootstrap helper makes only bounded window-acquisition calls before
        // creating owner-page references.
        unsafe { runtime_native::trap::invoke(call) }
    })
}

fn acquire_with(
    catalog_gva: u64,
    raw_gva: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<[RawHandle; 2], KernelCallError> {
    if !separate_windows(
        catalog_gva,
        CATALOG_WINDOW_BYTES as u64,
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
    let raw = acquire_one(
        2,
        ASSEMBLER_RAW_PROFILE_KEY,
        raw_gva,
        RAW_WINDOW_BYTES as u64,
        execute,
    )?;
    if catalog == raw {
        return Err(KernelCallError::NonCanonicalSuccess);
    }
    Ok([catalog, raw])
}

fn acquire_one(
    id: u64,
    key: shared::kernel_abi::BulkBufferProfileKey,
    expected_gva: u64,
    expected_length: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawHandle, KernelCallError> {
    let handles = assembler_initial_handles();
    boot_invocation::acquire_bulk_window(
        handles[ASSEMBLER_CLOCK_SLOT as usize],
        handles[ASSEMBLER_MEMORY_CLIENT_SLOT as usize],
        ASSEMBLER_CALL_DEADLINE_TICKS,
        id,
        key,
        expected_gva,
        expected_length,
        execute,
    )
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
