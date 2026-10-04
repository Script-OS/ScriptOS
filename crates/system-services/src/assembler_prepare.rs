//! Assembler pre-Ready preparation. Identity, current Package receipt/catalog, domain-4 Head recover,
//! and persist share one caller-owned destination and the three Ordinary owner windows. This
//! does not publish Ready. Matching the current selector does not grant Ready.

use crate::{
    assembler_catalog, assembler_identity, assembler_raw,
    assembler_raw::{PersistedPreparation, ReadError},
};
use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
use shared::bootstrap_catalog::CatalogBinding;
use shared::bootstrap_preparation::{self as preparation, HEADER_BYTES, MAX_BYTES};
use shared::kernel_abi::RawHandle;
use shared::raw_store::RAW_STORE_PAGE_BYTES;
use shared::system_boot::*;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Identity(assembler_identity::Error),
    Recover(assembler_raw::Error<ReadError>),
    Catalog(assembler_catalog::Error),
    Persist(assembler_raw::Error<ReadError>),
    Input,
}

/// Observe Identity, recover Head, check the current Package receipt and catalog, then persist.
/// `destination`
/// is caller-owned and must hold `MAX_BYTES`; this does not allocate and does not retain a mapping.
///
/// # Safety
/// Entry must validate the sealed ProcessSelf/Clock/Package/Identity/raw handles, current role,
/// and exclusive windows before calling. Each owner page is the exact live page-aligned Ordinary
/// RW MM mapping for its buffer under WriteTransferred/ReturnOnAnyTerminal. The sole caller owns
/// them without aliases or outstanding invocations. No Rust reference to an owner page may span
/// an invocation. On error enter pre-Ready failure/D90 without accessing or scrubbing a transferred
/// window.
#[cfg(target_os = "scriptos")]
pub unsafe fn prepare(
    expected: CatalogBinding,
    catalog_buffer: RawHandle,
    catalog_page: *mut u8,
    identity_buffer: RawHandle,
    identity_page: *mut u8,
    raw_buffer: RawHandle,
    raw_page: *mut u8,
    destination: &mut [u8],
) -> Result<PersistedPreparation, Error> {
    unsafe {
        prepare_with(
            expected,
            catalog_buffer,
            catalog_page,
            identity_buffer,
            identity_page,
            raw_buffer,
            raw_page,
            destination,
            &mut |call| {
                // SAFETY: the preparation owner keeps all three pages and the destination alive
                // through the nested synchronous calls.
                runtime_native::trap::invoke(call)
            },
        )
    }
}

pub(crate) unsafe fn prepare_with(
    expected: CatalogBinding,
    catalog_buffer: RawHandle,
    catalog_page: *mut u8,
    identity_buffer: RawHandle,
    identity_page: *mut u8,
    raw_buffer: RawHandle,
    raw_page: *mut u8,
    destination: &mut [u8],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<PersistedPreparation, Error> {
    if destination.len() < MAX_BYTES
        || catalog_page.is_null()
        || catalog_page as usize % RAW_STORE_PAGE_BYTES != 0
        || identity_page.is_null()
        || identity_page as usize % RAW_STORE_PAGE_BYTES != 0
        || raw_page.is_null()
        || raw_page as usize % RAW_STORE_PAGE_BYTES != 0
        || expected.store_id() == [0; 32]
        || expected.byte_length() == 0
    {
        return Err(Error::Input);
    }
    let handles = assembler_initial_handles();
    assembler_identity::describe_recovery_with(
        expected.store_id(),
        handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
        handles[ASSEMBLER_CLOCK_SLOT as usize],
        handles[ASSEMBLER_IDENTITY_CLIENT_SLOT as usize],
        identity_buffer,
        identity_page,
        ASSEMBLER_CALL_DEADLINE_TICKS,
        execute,
    )
    .map_err(Error::Identity)?;
    let recovered_head = assembler_raw::recover_with(
        expected.store_id(),
        raw_buffer,
        raw_page,
        destination,
        execute,
    )
    .map_err(Error::Recover)?
    .map(|head| (head.object_id, head.ref_sequence));
    let observation = assembler_catalog::describe_catalog_with(
        expected,
        handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
        handles[ASSEMBLER_CLOCK_SLOT as usize],
        handles[ASSEMBLER_PACKAGE_CLIENT_SLOT as usize],
        catalog_buffer,
        catalog_page,
        ASSEMBLER_CALL_DEADLINE_TICKS,
        execute,
    )
    .map_err(Error::Catalog)?;
    let catalog_len = assembler_catalog::read_catalog_range_with(
        expected,
        handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
        handles[ASSEMBLER_CLOCK_SLOT as usize],
        handles[ASSEMBLER_PACKAGE_CLIENT_SLOT as usize],
        catalog_buffer,
        catalog_page,
        ASSEMBLER_CALL_DEADLINE_TICKS,
        &mut destination[HEADER_BYTES..],
        execute,
    )
    .map_err(Error::Catalog)?;
    let catalog = shared::bootstrap_catalog::Catalog::parse(
        &destination[HEADER_BYTES..HEADER_BYTES + catalog_len],
    )
    .map_err(|_| Error::Catalog(assembler_catalog::Error::Body))?;
    let forest = catalog.forest();
    if usize::from(observation.action_count) != catalog.action_count()
        || usize::from(observation.node_count) != forest.node_count()
        || (0..forest.node_count()).any(|index| {
            forest.node(index).map(|node| node.revision())
                != Some(observation.nodes[index].revision)
        })
    {
        return Err(Error::Catalog(assembler_catalog::Error::Protocol(
            shared::package_catalog_service::Error::Binding,
        )));
    }
    let n = preparation::encode_in_place(expected, destination, catalog_len)
        .map_err(|_| Error::Input)?;
    assembler_raw::persist_with(
        expected.store_id(),
        recovered_head,
        &destination[..n],
        raw_buffer,
        raw_page,
        execute,
    )
    .map_err(Error::Persist)
}

#[cfg(test)]
#[path = "assembler_prepare_tests.rs"]
mod tests;
