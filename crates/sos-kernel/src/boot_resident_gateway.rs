//! SoS kernel-private adapter for the formal HiveBase resident gateway.
//!
//! This module imports digest-verified wire success into the existing move-only resident
//! receipts. Its bounded journal is transport correlation only: it remembers the exact request
//! needed to retry or close a HiveBase backing operation, but owns no page, frame, mapping,
//! workspace, source lease or lifecycle authority.

#![allow(dead_code)]

use core::mem::MaybeUninit;

use shared::{
    boot_private_handoff::BOOT_PRIVATE_RESIDENT_PAGE_SLOTS,
    boot_resident_gateway::{
        boot_resident_gateway_scratch_digest, BootResidentGatewayPage, BootResidentGatewayParts,
        ResidentGatewayContentPolicy, ResidentGatewayOperation, ResidentGatewayOwner,
        ResidentGatewayPageKind, ResidentGatewayStatus, BOOT_RESIDENT_GATEWAY_PAGE_BYTES,
    },
    device_gateway::WorkspaceResourceIdentity,
    kernel_abi::KernelStatus,
};

use crate::{
    boot_import_window::{
        BootImportWindowPageRequest, BootImportWindowSealReceipt, BootImportWindowSealRequest,
    },
    boot_materializer::{
        BootBackingRequest, BootContentRequest, BootImportWindowWriteRequest, BootResidentGateway,
        BootResidentScrubOutcome,
    },
    boot_private_handoff::BootInventoryBoundReceipt,
    fault::{
        BootResidentBackingReceipt, BootResidentContentPolicy, BootResidentPageIdentity,
        BootTransportBackingReceipt, BootTransportContentReceipt, BootTransportPageIdentity,
        ResidentContentReceipt, ResidentScrubRequest, ScrubbedResidentReceipt,
    },
    lifecycle::{BootGenerationId, WorkspaceId},
    vm,
};

#[cfg(target_arch = "riscv64")]
use shared::boot_private_handoff::{
    BootPrivateHandoffFunction, BOOT_PRIVATE_CONTROL_VIRTUAL_BASE, BOOT_PRIVATE_HANDOFF_EXTENSION,
    BOOT_PRIVATE_SCRATCH_VIRTUAL_BASE,
};

/// The machine transport is deliberately narrower than the adapter. It can publish one scratch
/// page and synchronously exchange one already-canonical control page; it cannot select an
/// address, workspace, generation or operation identity.
pub(crate) trait BootResidentExchangeTransport {
    fn publish_scratch(
        &mut self,
        page: &[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), KernelStatus>;

    #[cfg(feature = "c4-memory-import")]
    fn take_scratch(&mut self, _page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES])
        -> Result<(), KernelStatus> {
        Err(KernelStatus::ProviderDead)
    }

    fn exchange_in_place(
        &mut self,
        page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), BootResidentTransportFailure>;

    #[cfg(feature = "c4-memory-import")]
    fn exchange_workspace_memory_in_place(
        &mut self,
        _page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), BootResidentTransportFailure> {
        Err(BootResidentTransportFailure::Uncertain)
    }

    #[cfg(feature = "c4-memory-import")]
    fn exchange_local_workspace_binding_in_place(
        &mut self,
        _page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), BootResidentTransportFailure> {
        Err(BootResidentTransportFailure::Uncertain)
    }

    #[cfg(feature = "c4-memory-import")]
    fn submit_local_workspace_request(&mut self, _bytes: &[u8]) -> Result<(), KernelStatus> {
        Err(KernelStatus::ProviderDead)
    }

    #[cfg(feature = "c4-memory-import")]
    fn submit_staged_local_workspace_request(
        &mut self, _prefix: &[u8], _total: usize,
    ) -> Result<(), KernelStatus> {
        Err(KernelStatus::ProviderDead)
    }

    #[cfg(feature = "c4-memory-import")]
    fn with_local_workspace_request<R, F>(&mut self, _inspect: F) -> Result<Option<R>, KernelStatus>
    where
        F: for<'frame> FnOnce(&'frame [u8]) -> Result<R, KernelStatus>,
    {
        Err(KernelStatus::ProviderDead)
    }

    #[cfg(feature = "c4-memory-import")]
    fn acknowledge_local_workspace_request(&mut self) -> Result<(), KernelStatus> {
        Err(KernelStatus::ProviderDead)
    }

    #[cfg(feature = "c4-memory-import")]
    fn submit_local_workspace_terminal(&mut self, _bytes: &[u8]) -> Result<(), KernelStatus> {
        Err(KernelStatus::ProviderDead)
    }

    #[cfg(feature = "c4-memory-import")]
    fn submit_staged_local_workspace_terminal(
        &mut self, _prefix: &[u8], _total: usize,
    ) -> Result<(), KernelStatus> {
        Err(KernelStatus::ProviderDead)
    }

    #[cfg(feature = "c4-memory-import")]
    fn with_local_workspace_terminal<R, F>(&mut self, _inspect: F) -> Result<Option<R>, KernelStatus>
    where
        F: for<'frame> FnOnce(&'frame [u8]) -> Result<R, KernelStatus>,
    {
        Err(KernelStatus::ProviderDead)
    }

    #[cfg(feature = "c4-memory-import")]
    fn acknowledge_local_workspace_terminal(&mut self) -> Result<(), KernelStatus> {
        Err(KernelStatus::ProviderDead)
    }
}

/// An authenticated rejection is not an Abort receipt. The original MemoryControl journal
/// owns the phase-specific absence proof and recovery intent; this adapter never refunds.
#[cfg(feature = "c4-memory-import")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorkspaceMemoryExchangeFailure {
    /// This attempt did not send. Earlier uncertain attempts may already have committed; this
    /// result says nothing about their state and cannot authorize any refund by itself.
    NotSent(KernelStatus),
    Uncertain,
    Rejected(shared::workspace_memory_gateway::WorkspaceMemoryStatus),
}

#[cfg(feature = "c4-memory-import")]
fn read_failure(failure: WorkspaceMemoryExchangeFailure) -> KernelStatus {
    match failure {
        WorkspaceMemoryExchangeFailure::NotSent(status) => status,
        WorkspaceMemoryExchangeFailure::Uncertain | WorkspaceMemoryExchangeFailure::Rejected(_) => KernelStatus::WouldBlock,
    }
}

/// The original HS Prepare checks the exact journal record before capacity. A first
/// authenticated rejection proves absence; ResourceExhausted also proves it after an unknown
/// attempt. Stale can describe a changed binding, and NotSent describes only this attempt.
#[cfg(feature = "c4-memory-import")]
pub(crate) fn prepare_rejection_proves_absence(
    uncertain: bool,
    status: shared::workspace_memory_gateway::WorkspaceMemoryStatus,
) -> bool {
    !uncertain
        || status == shared::workspace_memory_gateway::WorkspaceMemoryStatus::ResourceExhausted
}

/// The original adapter alone constructs this after validating the full request and exact-page
/// correlation. The resident owner still checks its original reservation and physical uniqueness.
#[cfg(feature = "c4-memory-import")]
pub(crate) struct AnonymousResidentBackingReceipt {
    committed: crate::memory_control::CommittedAnonymousPage,
    backing: shared::workspace_memory_gateway::WorkspaceResidentPage,
}

#[cfg(feature = "c4-memory-import")]
impl AnonymousResidentBackingReceipt {
    pub(crate) fn committed(&self) -> &crate::memory_control::CommittedAnonymousPage {
        &self.committed
    }
    pub(crate) fn backing(&self) -> shared::workspace_memory_gateway::WorkspaceResidentPage {
        self.backing
    }
}

/// Authenticated backing for the retained ordinary creator's original private Stack page.
/// Only this adapter constructs the receipt, after checking the exact mailbox response.
#[cfg(feature = "c4-memory-import")]
#[must_use = "retain until the original initial mapping publishes or physically closes"]
pub(crate) struct OrdinaryInitialStackBackingReceipt {
    page: crate::memory_control::OrdinaryInitialStackPage,
    backing: shared::workspace_memory_gateway::WorkspaceResidentPage,
}

#[cfg(feature = "c4-memory-import")]
impl OrdinaryInitialStackBackingReceipt {
    pub(crate) fn page(&self) -> &crate::memory_control::OrdinaryInitialStackPage { &self.page }
    pub(crate) const fn backing(&self) -> shared::workspace_memory_gateway::WorkspaceResidentPage {
        self.backing
    }
}

/// Both original HS operations have returned exact authenticated Released states. This is
/// not a legacy boot scrub receipt and cannot be constructed from a caller's phase words.
#[cfg(feature = "c4-memory-import")]
pub(crate) struct OrdinaryInitialStackReleaseReceipt {
    release: crate::memory_control::initial_stack::OrdinaryInitialStackRelease,
}

/// Materialization is not initialized-content authority for a PrivateImage.
#[cfg(feature = "c4-memory-import")]
pub(crate) struct OrdinaryPrivateBackingReceipt {
    page: crate::memory_control::ordinary_private::OrdinaryPrivatePage,
    backing: shared::workspace_memory_gateway::WorkspaceResidentPage,
}
#[cfg(feature = "c4-memory-import")]
impl OrdinaryPrivateBackingReceipt {
    pub(crate) fn page(&self) -> crate::memory_control::ordinary_private::OrdinaryPrivatePage {self.page}
    pub(crate) fn backing(&self) -> shared::workspace_memory_gateway::WorkspaceResidentPage {self.backing}
}

/// Only an authenticated exact page Init/Ack exchange constructs this value.
#[cfg(feature = "c4-memory-import")]
pub(crate) struct OrdinaryPrivateInitReceipt {
    intent: crate::memory_control::ordinary_private::OrdinaryPrivatePageIntent,
}
#[cfg(feature = "c4-memory-import")]
impl OrdinaryPrivateInitReceipt {
    pub(crate) fn intent(&self) -> crate::memory_control::ordinary_private::OrdinaryPrivatePageIntent {self.intent}
}

#[cfg(feature = "c4-memory-import")]
impl OrdinaryInitialStackReleaseReceipt {
    pub(crate) fn release(&self) -> &crate::memory_control::initial_stack::OrdinaryInitialStackRelease {
        &self.release
    }
}

/// One exact response used to terminate the retained, never-published stack transaction.
/// Only this original gateway can attest the HS state; a local phase cannot mint a refund.
#[cfg(feature = "c4-memory-import")]
pub(crate) struct OrdinaryInitialStackCleanupReceipt {
    action: shared::workspace_memory_gateway::WorkspaceMemoryAction,
    request: shared::workspace_memory_gateway::MemoryOperationRequest,
    state: Option<shared::workspace_memory_gateway::MemoryOperationState>,
}

#[cfg(feature = "c4-memory-import")]
impl OrdinaryInitialStackCleanupReceipt {
    pub(crate) const fn action(&self) -> shared::workspace_memory_gateway::WorkspaceMemoryAction { self.action }
    pub(crate) const fn request(&self) -> shared::workspace_memory_gateway::MemoryOperationRequest { self.request }
    pub(crate) const fn state(&self) -> Option<shared::workspace_memory_gateway::MemoryOperationState> { self.state }
    pub(crate) const fn prepare_absence_proven(&self) -> bool { self.state.is_none() }
}

/// An authenticated cache page in the original HS operation. This is a mechanical backing
/// fact, not a content seal or a source capability. The source owner must retain the original
/// operation and validate its current custody before using this move-only receipt.
#[cfg(feature = "c4-memory-import")]
pub(crate) struct CacheResidentBackingReceipt {
    reserved: crate::fault::ReservedCachePage,
    backing: shared::workspace_memory_gateway::WorkspaceResidentPage,
    state: shared::workspace_memory_gateway::MemoryOperationState,
}

#[cfg(feature = "c4-memory-import")]
impl CacheResidentBackingReceipt {
    pub(crate) fn request(&self) -> shared::workspace_memory_gateway::MemoryOperationRequest {
        self.reserved.request()
    }
    pub(crate) fn page_index(&self) -> u64 {
        self.reserved.page_index()
    }
    pub(crate) fn page(&self) -> vm::ResidentPageId {
        self.reserved.page()
    }
    pub(crate) fn backing(&self) -> shared::workspace_memory_gateway::WorkspaceResidentPage {
        self.backing
    }
    pub(crate) fn state(&self) -> shared::workspace_memory_gateway::MemoryOperationState {
        self.state
    }
}

/// Mechanical operation closure/seal from the same digest-verified HS journal. It carries no
/// Package content approval or resource refund; the original local owner consumes the state.
#[cfg(feature = "c4-memory-import")]
pub(crate) struct CacheResidentOperationReceipt {
    action: shared::workspace_memory_gateway::WorkspaceMemoryAction,
    reserved: crate::fault::ReservedCacheOperation,
    state: shared::workspace_memory_gateway::MemoryOperationState,
}

#[cfg(feature = "c4-memory-import")]
pub(crate) struct CachePageWriteReceipt {
    write: crate::fault::PreparedCacheWritePage,
}

#[cfg(feature = "c4-memory-import")]
impl CachePageWriteReceipt {
    pub(crate) fn write(&self) -> &crate::fault::PreparedCacheWritePage {
        &self.write
    }
}

#[cfg(feature = "c4-memory-import")]
impl CacheResidentOperationReceipt {
    pub(crate) fn action(&self) -> shared::workspace_memory_gateway::WorkspaceMemoryAction {
        self.action
    }
    pub(crate) fn request(&self) -> shared::workspace_memory_gateway::MemoryOperationRequest {
        self.reserved.request()
    }
    pub(crate) fn reservation_digest(&self) -> [u8; 32] {
        self.reserved.reservation_digest()
    }
    pub(crate) fn state(&self) -> shared::workspace_memory_gateway::MemoryOperationState {
        self.state
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootResidentTransportFailure {
    Uncertain,
    Fatal(KernelStatus),
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ProductionBootResidentExchangeTransport;

// The Host test seam routes existing encoded resident or workspace pages through a protocol-
// specific owned callback. It owns no Runtime, lease, publication or dereferenceable world pointer.
#[cfg(all(test, not(target_arch = "riscv64"), feature = "c4-memory-import"))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum HostExchangeProtocol { Resident, WorkspaceMemory }

#[cfg(all(test, not(target_arch = "riscv64"), feature = "c4-memory-import"))]
pub(crate) type HostResidentExchangeCallback = std::boxed::Box<
    dyn FnMut(&mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES])
        -> Result<(), BootResidentTransportFailure> + 'static,
>;

#[cfg(all(test, not(target_arch = "riscv64"), feature = "c4-memory-import"))]
struct HostWorkspaceExchangeHook {
    protocol: HostExchangeProtocol,
    page_key: usize,
    callback: std::boxed::Box<
        dyn FnMut(&mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES])
                -> Result<(), BootResidentTransportFailure>
            + 'static,
    >,
}

#[cfg(all(test, not(target_arch = "riscv64"), feature = "c4-memory-import"))]
std::thread_local! {
    static HOST_WORKSPACE_EXCHANGE_HOOK:
        core::cell::RefCell<Option<HostWorkspaceExchangeHook>> = core::cell::RefCell::new(None);
}

#[cfg(all(test, not(target_arch = "riscv64"), feature = "c4-memory-import"))]
struct HostWorkspaceExchangeScopeGuard;

#[cfg(all(test, not(target_arch = "riscv64"), feature = "c4-memory-import"))]
impl Drop for HostWorkspaceExchangeScopeGuard {
    fn drop(&mut self) {
        HOST_WORKSPACE_EXCHANGE_HOOK.with(|slot| {
            *slot
                .try_borrow_mut()
                .expect("workspace exchange borrow ends before lexical scope guard") = None;
        });
    }
}

/// Install one thread-local Host response source for a lexical test body. The callback owns its
/// state and receives only the encoded page for the exact work-page address supplied by the test.
#[cfg(all(test, not(target_arch = "riscv64"), feature = "c4-memory-import"))]
pub(crate) fn with_test_workspace_exchange<R>(
    page_key: usize, callback: HostResidentExchangeCallback, body: impl FnOnce() -> R,
) -> Result<R, KernelStatus> {
    with_test_exchange(HostExchangeProtocol::WorkspaceMemory, page_key, callback, body)
}

#[cfg(all(test, not(target_arch = "riscv64"), feature = "c4-memory-import"))]
pub(crate) fn with_test_resident_exchange<R>(
    page_key: usize, callback: HostResidentExchangeCallback, body: impl FnOnce() -> R,
) -> Result<R, KernelStatus> {
    with_test_exchange(HostExchangeProtocol::Resident, page_key, callback, body)
}

#[cfg(all(test, not(target_arch = "riscv64"), feature = "c4-memory-import"))]
fn with_test_exchange<R>(
    protocol: HostExchangeProtocol, page_key: usize, callback: HostResidentExchangeCallback,
    body: impl FnOnce() -> R,
) -> Result<R, KernelStatus> {
    HOST_WORKSPACE_EXCHANGE_HOOK.with(|slot| {
        let mut installed = slot
            .try_borrow_mut()
            .map_err(|_| KernelStatus::WrongState)?;
        if installed.is_some() {
            return Err(KernelStatus::WrongState);
        }
        *installed = Some(HostWorkspaceExchangeHook { protocol, page_key, callback });
        Ok(())
    })?;
    let _scope = HostWorkspaceExchangeScopeGuard;
    Ok(body())
}

#[cfg(all(test, not(target_arch = "riscv64"), feature = "c4-memory-import"))]
fn exchange_host_workspace_page(
    page_key: usize,
    page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
) -> Result<(), BootResidentTransportFailure> {
    exchange_host_page(HostExchangeProtocol::WorkspaceMemory, page_key, page)
}

#[cfg(all(test, not(target_arch = "riscv64"), feature = "c4-memory-import"))]
fn exchange_host_page(
    protocol: HostExchangeProtocol, page_key: usize,
    page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
) -> Result<(), BootResidentTransportFailure> {
    HOST_WORKSPACE_EXCHANGE_HOOK.with(|slot| {
        let mut installed = slot.try_borrow_mut()
            .map_err(|_| BootResidentTransportFailure::Fatal(KernelStatus::ProviderDead))?;
        let Some(hook) = installed.as_mut() else {
            return Err(match protocol {
                HostExchangeProtocol::WorkspaceMemory => BootResidentTransportFailure::Uncertain,
                HostExchangeProtocol::Resident => BootResidentTransportFailure::Fatal(KernelStatus::ProviderDead),
            });
        };
        if hook.protocol != protocol || hook.page_key != page_key {
            return Err(BootResidentTransportFailure::Fatal(KernelStatus::ProviderDead));
        }
        (hook.callback)(page)
    })
}

#[cfg(target_arch = "riscv64")]
impl BootResidentExchangeTransport for ProductionBootResidentExchangeTransport {
    #[cfg(feature = "c4-memory-import")]
    fn take_scratch(&mut self, page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES])
        -> Result<(), KernelStatus> {
        let scratch = BOOT_PRIVATE_SCRATCH_VIRTUAL_BASE as *mut u64;
        // SAFETY: the synchronous private exchange returned ownership of the original U=0
        // page to this decision hart. Copy then erase; no shared view escapes the transport.
        unsafe { core::arch::asm!("fence rw, rw", options(nostack)) };
        for (index, bytes) in page.chunks_exact_mut(8).enumerate() {
            let word = unsafe { scratch.add(index).read_volatile() };
            bytes.copy_from_slice(&word.to_le_bytes());
            unsafe { scratch.add(index).write_volatile(0) };
        }
        unsafe { core::arch::asm!("fence rw, rw", options(nostack)) };
        Ok(())
    }

    fn publish_scratch(
        &mut self,
        page: &[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), KernelStatus> {
        let scratch = BOOT_PRIVATE_SCRATCH_VIRTUAL_BASE as *mut u64;
        for (index, bytes) in page.chunks_exact(8).enumerate() {
            let word = u64::from_le_bytes(
                bytes
                    .try_into()
                    .map_err(|_| KernelStatus::InvalidDescriptor)?,
            );
            // SAFETY: the formal root maps this exact scratch page U=0, RW and NX. The current
            // decision hart is the only SoS-side owner before ResidentExchange.
            unsafe { scratch.add(index).write_volatile(word) };
        }
        // SAFETY: release every scratch write before the subsequent control-page request.
        unsafe { core::arch::asm!("fence rw, rw", options(nostack)) };
        Ok(())
    }

    fn exchange_in_place(
        &mut self,
        page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), BootResidentTransportFailure> {
        exchange_control_page(page, BootPrivateHandoffFunction::ResidentExchange)
    }

    #[cfg(feature = "c4-memory-import")]
    fn exchange_workspace_memory_in_place(
        &mut self,
        page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), BootResidentTransportFailure> {
        exchange_control_page(page, BootPrivateHandoffFunction::WorkspaceMemoryExchange)
    }

    #[cfg(feature = "c4-memory-import")]
    fn exchange_local_workspace_binding_in_place(
        &mut self,
        page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), BootResidentTransportFailure> {
        exchange_control_page(
            page,
            BootPrivateHandoffFunction::LocalWorkspaceChannelBinding,
        )
    }

    #[cfg(feature = "c4-memory-import")]
    fn submit_local_workspace_request(&mut self, bytes: &[u8]) -> Result<(), KernelStatus> {
        submit_local_workspace_frame(
            BootPrivateHandoffFunction::LocalWorkspaceChannelSubmit,
            bytes,
            shared::local_workspace_channel::HEADER_BYTES,
            shared::local_workspace_channel::MAX_REQUEST_BYTES,
        )
    }

    #[cfg(feature = "c4-memory-import")]
    fn submit_staged_local_workspace_request(
        &mut self, prefix: &[u8], total: usize,
    ) -> Result<(), KernelStatus> {
        use shared::boot_private_handoff::BOOT_PRIVATE_CHANNEL_TX_VIRTUAL_BASE;
        use shared::local_workspace_channel::MAX_REQUEST_BYTES;
        if prefix.len() < shared::local_workspace_channel::HEADER_BYTES
            || total <= prefix.len() || total > MAX_REQUEST_BYTES
        { return Err(KernelStatus::InvalidDescriptor); }
        let tx = BOOT_PRIVATE_CHANNEL_TX_VIRTUAL_BASE as *mut u8;
        for (index, byte) in prefix.iter().enumerate() {
            unsafe { tx.add(index).write_volatile(*byte) };
        }
        match local_workspace_channel_doorbell(
            BootPrivateHandoffFunction::LocalWorkspaceChannelSubmit, total,
        )? {
            0 => Ok(()),
            value if value == KernelStatus::WouldBlock as usize => Err(KernelStatus::WouldBlock),
            _ => Err(KernelStatus::ProviderDead),
        }
    }

    #[cfg(feature = "c4-memory-import")]
    fn with_local_workspace_request<R, F>(&mut self, inspect: F) -> Result<Option<R>, KernelStatus>
    where
        F: for<'frame> FnOnce(&'frame [u8]) -> Result<R, KernelStatus>,
    {
        with_local_workspace_frame(
            BootPrivateHandoffFunction::LocalWorkspaceChannelReceive,
            shared::local_workspace_channel::HEADER_BYTES,
            shared::local_workspace_channel::MAX_REQUEST_BYTES,
            inspect,
        )
    }

    #[cfg(feature = "c4-memory-import")]
    fn acknowledge_local_workspace_request(&mut self) -> Result<(), KernelStatus> {
        match local_workspace_channel_doorbell(
            BootPrivateHandoffFunction::LocalWorkspaceChannelAcknowledge,
            0,
        )? {
            0 => Ok(()),
            _ => Err(KernelStatus::ProviderDead),
        }
    }

    #[cfg(feature = "c4-memory-import")]
    fn submit_local_workspace_terminal(&mut self, bytes: &[u8]) -> Result<(), KernelStatus> {
        submit_local_workspace_frame(
            BootPrivateHandoffFunction::LocalWorkspaceTerminalSubmit,
            bytes,
            shared::local_workspace_channel::terminal::HEADER_BYTES,
            shared::local_workspace_channel::source::MAX_FRAME_BYTES,
        )
    }

    #[cfg(feature = "c4-memory-import")]
    fn submit_staged_local_workspace_terminal(
        &mut self, prefix: &[u8], total: usize,
    ) -> Result<(), KernelStatus> {
        use shared::boot_private_handoff::BOOT_PRIVATE_CHANNEL_TX_VIRTUAL_BASE;
        use shared::local_workspace_channel::{source, terminal};
        let valid = if prefix.len() == terminal::HEADER_BYTES {
            (terminal::HEADER_BYTES..=terminal::MAX_TERMINAL_BYTES).contains(&total)
        } else if prefix.len() == source::HEADER_BYTES {
            (source::HEADER_BYTES..=source::MAX_FRAME_BYTES).contains(&total)
        } else {
            false
        };
        if !valid {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let tx = BOOT_PRIVATE_CHANNEL_TX_VIRTUAL_BASE as *mut u8;
        for (index, byte) in prefix.iter().enumerate() {
            unsafe { tx.add(index).write_volatile(*byte) };
        }
        match local_workspace_channel_doorbell(
            BootPrivateHandoffFunction::LocalWorkspaceTerminalSubmit, total,
        )? {
            0 => Ok(()),
            value if value == KernelStatus::WouldBlock as usize => Err(KernelStatus::WouldBlock),
            _ => Err(KernelStatus::ProviderDead),
        }
    }

    #[cfg(feature = "c4-memory-import")]
    fn with_local_workspace_terminal<R, F>(&mut self, inspect: F) -> Result<Option<R>, KernelStatus>
    where
        F: for<'frame> FnOnce(&'frame [u8]) -> Result<R, KernelStatus>,
    {
        with_local_workspace_frame(
            BootPrivateHandoffFunction::LocalWorkspaceTerminalReceive,
            shared::local_workspace_channel::terminal::HEADER_BYTES,
            shared::local_workspace_channel::source::MAX_FRAME_BYTES,
            inspect,
        )
    }

    #[cfg(feature = "c4-memory-import")]
    fn acknowledge_local_workspace_terminal(&mut self) -> Result<(), KernelStatus> {
        match local_workspace_channel_doorbell(
            BootPrivateHandoffFunction::LocalWorkspaceTerminalAcknowledge,
            0,
        )? {
            0 => Ok(()),
            _ => Err(KernelStatus::ProviderDead),
        }
    }
}

#[cfg(all(target_arch = "riscv64", feature = "c4-memory-import"))]
fn submit_local_workspace_frame(
    function: BootPrivateHandoffFunction,
    bytes: &[u8],
    minimum: usize,
    maximum: usize,
) -> Result<(), KernelStatus> {
    use shared::boot_private_handoff::BOOT_PRIVATE_CHANNEL_TX_VIRTUAL_BASE;
    if !(minimum..=maximum).contains(&bytes.len()) {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let tx = BOOT_PRIVATE_CHANNEL_TX_VIRTUAL_BASE as *mut u8;
    for (index, byte) in bytes.iter().enumerate() {
        unsafe { tx.add(index).write_volatile(*byte) };
    }
    let status = local_workspace_channel_doorbell(function, bytes.len())?;
    if status == 0 {
        Ok(())
    } else if status == KernelStatus::WouldBlock as usize {
        Err(KernelStatus::WouldBlock)
    } else {
        Err(KernelStatus::ProviderDead)
    }
}

/// Stage bytes in the already-mapped protected TX frame while the provider is the current
/// AddressSpace. The caller's exact uaccess permits govern every guest read.
#[cfg(all(target_arch = "riscv64", feature = "formal-m1"))]
pub(crate) fn stage_local_workspace_response_output(
    header_bytes: usize,
    bytes: usize,
    fill: impl FnOnce(&mut [u8]) -> Result<(), KernelStatus>,
) -> Result<(), KernelStatus> {
    use shared::boot_private_handoff::BOOT_PRIVATE_CHANNEL_TX_VIRTUAL_BASE;
    use shared::local_workspace_channel::{source, terminal};
    let maximum = match header_bytes {
        terminal::HEADER_BYTES => terminal::MAX_TERMINAL_BYTES,
        source::HEADER_BYTES => source::MAX_FRAME_BYTES,
        _ => return Err(KernelStatus::InvalidDescriptor),
    };
    if header_bytes.checked_add(bytes).is_none_or(|total| total > maximum) {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let output = unsafe {
        core::slice::from_raw_parts_mut(
            (BOOT_PRIVATE_CHANNEL_TX_VIRTUAL_BASE as *mut u8).add(header_bytes), bytes,
        )
    };
    fill(output)
}

#[cfg(all(target_arch = "riscv64", feature = "formal-m1"))]
pub(crate) fn stage_local_workspace_request_input(
    prefix: usize,
    bytes: usize,
    fill: impl FnOnce(&mut [u8]) -> Result<(), KernelStatus>,
) -> Result<(), KernelStatus> {
    use shared::boot_private_handoff::BOOT_PRIVATE_CHANNEL_TX_VIRTUAL_BASE;
    if prefix < shared::local_workspace_channel::HEADER_BYTES
        || prefix.checked_add(bytes).is_none_or(|total| total > shared::local_workspace_channel::MAX_REQUEST_BYTES)
    { return Err(KernelStatus::InvalidDescriptor); }
    let input = unsafe {
        core::slice::from_raw_parts_mut(
            (BOOT_PRIVATE_CHANNEL_TX_VIRTUAL_BASE as *mut u8).add(prefix), bytes,
        )
    };
    fill(input)
}

#[cfg(all(target_arch = "riscv64", feature = "c4-memory-import"))]
fn with_local_workspace_frame<R, F>(
    function: BootPrivateHandoffFunction,
    minimum: usize,
    maximum: usize,
    inspect: F,
) -> Result<Option<R>, KernelStatus>
where
    F: for<'frame> FnOnce(&'frame [u8]) -> Result<R, KernelStatus>,
{
    use shared::boot_private_handoff::BOOT_PRIVATE_CHANNEL_RX_VIRTUAL_BASE;
    let bytes = local_workspace_channel_doorbell(function, 0)?;
    if bytes == 0 {
        return Ok(None);
    }
    if !(minimum..=maximum).contains(&bytes) {
        return Err(KernelStatus::InvalidDescriptor);
    }
    // The protected RX alias is read-only and stable until ACK. This synchronous borrow
    // runs on the stopped decision hart; the callback cannot return a reference to RX.
    let frame = unsafe {
        core::slice::from_raw_parts(BOOT_PRIVATE_CHANNEL_RX_VIRTUAL_BASE as *const u8, bytes)
    };
    inspect(frame).map(Some)
}

/// The original TX/RX mapping and stopped-kernel doorbell carry a reverse one-shot message.
#[cfg(all(target_arch = "riscv64", feature = "formal-m1"))]
pub(crate) fn submit_user_admission(bytes: &[u8]) -> Result<(),KernelStatus> {
    use shared::local_workspace_channel::user_admission::FRAME_BYTES;
    submit_local_workspace_frame(BootPrivateHandoffFunction::UserAdmissionSubmit,bytes,FRAME_BYTES,FRAME_BYTES)
}
#[cfg(all(target_arch = "riscv64", feature = "formal-m1"))]
pub(crate) fn commit_user_admission() -> Result<(),KernelStatus> {
    if local_workspace_channel_doorbell(BootPrivateHandoffFunction::UserAdmissionCommit,0)?==0 { Ok(()) }
    else { Err(KernelStatus::ProviderDead) }
}
#[cfg(all(target_arch = "riscv64", feature = "formal-m1"))]
pub(crate) fn receive_user_admission() -> Result<Option<shared::local_workspace_channel::user_admission::UserAdmission>,KernelStatus> {
    use shared::local_workspace_channel::user_admission::{UserAdmission,FRAME_BYTES};
    with_local_workspace_frame(BootPrivateHandoffFunction::UserAdmissionReceive,FRAME_BYTES,FRAME_BYTES,
        |bytes|UserAdmission::decode(bytes).map_err(|_|KernelStatus::InvalidDescriptor))
}
#[cfg(all(target_arch = "riscv64", feature = "formal-m1"))]
pub(crate) fn acknowledge_user_admission() -> Result<(),KernelStatus> {
    if local_workspace_channel_doorbell(BootPrivateHandoffFunction::UserAdmissionAcknowledge,0)?==0 { Ok(()) }
    else { Err(KernelStatus::ProviderDead) }
}

/// Functions 4/7 carry bounded lengths, 5/8 return retained RX lengths, and 6/9 advance
/// the one-in-flight phase. Workspace and owner come from the formal trap, never a register.
#[cfg(all(target_arch = "riscv64", feature = "c4-memory-import"))]
fn local_workspace_channel_doorbell(
    function: BootPrivateHandoffFunction,
    length: usize,
) -> Result<usize, KernelStatus> {
    let mut a0 = length;
    let mut a1 = 0usize;
    let mut a2 = 0usize;
    let mut a3 = 0usize;
    let mut a4 = 0usize;
    let mut a5 = 0usize;
    unsafe {
        core::arch::asm!(
            "fence rw, rw",
            "ecall",
            "fence rw, rw",
            inlateout("a0") a0,
            inlateout("a1") a1,
            inlateout("a2") a2,
            inlateout("a3") a3,
            inlateout("a4") a4,
            inlateout("a5") a5,
            in("a6") function.raw(),
            in("a7") BOOT_PRIVATE_HANDOFF_EXTENSION,
            options(nostack)
        );
    }
    if [a1, a2, a3, a4, a5] != [0; 5] {
        return Err(KernelStatus::ProviderDead);
    }
    Ok(a0)
}

/// All protocols alternate the same original U=0 mailbox under the unique runtime gate.
/// Selecting the private function never selects backing, workspace or authority.
#[cfg(target_arch = "riscv64")]
fn exchange_control_page(
    page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    function: BootPrivateHandoffFunction,
) -> Result<(), BootResidentTransportFailure> {
    let mailbox = BOOT_PRIVATE_CONTROL_VIRTUAL_BASE as *mut u64;
    for (index, bytes) in page.chunks_exact(8).enumerate() {
        let word =
            u64::from_le_bytes(bytes.try_into().map_err(|_| {
                BootResidentTransportFailure::Fatal(KernelStatus::InvalidDescriptor)
            })?);
        // SAFETY: the current decision hart owns the SoS half of this alternating mailbox.
        unsafe { mailbox.add(index).write_volatile(word) };
    }

    let mut a0 = 0usize;
    let mut a1 = 0usize;
    let mut a2 = 0usize;
    let mut a3 = 0usize;
    let mut a4 = 0usize;
    let mut a5 = 0usize;
    // SAFETY: the dedicated formal trap path authenticates current workspace/root/hart from
    // the stopped execution record. Registers carry only the fixed function selector.
    unsafe {
        core::arch::asm!(
            "fence rw, rw",
            "ecall",
            "fence rw, rw",
            inlateout("a0") a0,
            inlateout("a1") a1,
            inlateout("a2") a2,
            inlateout("a3") a3,
            inlateout("a4") a4,
            inlateout("a5") a5,
            in("a6") function.raw(),
            in("a7") BOOT_PRIVATE_HANDOFF_EXTENSION,
            options(nostack)
        );
    }
    if [a0, a1, a2, a3, a4, a5] != [0; 6] {
        return Err(BootResidentTransportFailure::Fatal(
            KernelStatus::ProviderDead,
        ));
    }
    for (index, bytes) in page.chunks_exact_mut(8).enumerate() {
        // SAFETY: synchronous return transfers the complete mailbox response back to this
        // hart; copying it ends the live shared-memory borrow before parsing.
        let word = unsafe { mailbox.add(index).read_volatile() };
        bytes.copy_from_slice(&word.to_le_bytes());
    }
    Ok(())
}

#[cfg(not(target_arch = "riscv64"))]
impl BootResidentExchangeTransport for ProductionBootResidentExchangeTransport {
    fn publish_scratch(
        &mut self,
        _page: &[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), KernelStatus> {
        Err(KernelStatus::ProviderDead)
    }

    fn exchange_in_place(
        &mut self, page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), BootResidentTransportFailure> {
        #[cfg(all(test, feature = "c4-memory-import"))]
        { exchange_host_page(HostExchangeProtocol::Resident, page.as_mut_ptr() as usize, page) }
        #[cfg(not(all(test, feature = "c4-memory-import")))]
        { let _ = page; Err(BootResidentTransportFailure::Fatal(KernelStatus::ProviderDead)) }
    }

    #[cfg(all(test, not(target_arch = "riscv64"), feature = "c4-memory-import"))]
    fn exchange_workspace_memory_in_place(
        &mut self,
        page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), BootResidentTransportFailure> {
        exchange_host_workspace_page(page.as_mut_ptr() as usize, page)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CorrelationPhase {
    Empty,
    BackingLive,
    ContentLive,
    TerminalAbortAcquire,
    TerminalScrub,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CorrelationIdentity {
    Empty,
    Semantic {
        workspace: u64,
        root_index: u32,
        mapping_index: u32,
        page_index: u32,
    },
    Transport {
        address_space_slot: u32,
        address_space_generation: u32,
        page_index: u32,
        source_bytes: u32,
        byte_offset: u64,
        binding_digest: [u8; 32],
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExpectedReleaseIdentity {
    Journaled,
    Semantic {
        identity: BootResidentPageIdentity,
        workspace: WorkspaceId,
    },
    Transport(BootTransportPageIdentity),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RequestSlot {
    Empty,
    PendingUncertain(BootResidentGatewayParts),
    AuthenticatedRejected {
        request: BootResidentGatewayParts,
        status: KernelStatus,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WireExchangeFailure {
    Uncertain,
    AuthenticatedRejected(KernelStatus),
    Fatal(KernelStatus),
    Quarantine,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClassifiedReleaseFailure {
    Retry,
    Fatal(KernelStatus),
}

const fn wire_exchange_status(failure: WireExchangeFailure) -> KernelStatus {
    match failure {
        WireExchangeFailure::Uncertain => KernelStatus::WouldBlock,
        WireExchangeFailure::AuthenticatedRejected(status) | WireExchangeFailure::Fatal(status) => {
            status
        }
        WireExchangeFailure::Quarantine => KernelStatus::ProviderDead,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CorrelationRecord {
    resident_generation: u32,
    phase: CorrelationPhase,
    acquire_operation: u64,
    identity: CorrelationIdentity,
}

impl CorrelationRecord {
    const EMPTY: Self = Self {
        resident_generation: 0,
        phase: CorrelationPhase::Empty,
        acquire_operation: 0,
        identity: CorrelationIdentity::Empty,
    };
}

/// One Bound session's private resident protocol adapter. `records` reconstruct wire cleanup and
/// detects local cross-slot mistakes; the authoritative state remains in HiveBase and the existing
/// `ResidentPageAuthority`.
pub(crate) struct BootResidentGatewayAdapter<T, const SLOTS: usize> {
    transport: T,
    pub(crate) generation: BootGenerationId,
    source_lease_epoch: u64,
    next_operation: u64,
    request_slot: RequestSlot,
    quarantined: bool,
    #[cfg(feature = "c4-memory-import")]
    pub(crate) hivebase_workspace: Option<WorkspaceResourceIdentity>,
    #[cfg(feature = "c4-memory-import")]
    channel_request: Option<shared::local_workspace_channel::binding::BindingRequest>,
    #[cfg(feature = "c4-memory-import")]
    channel_binding: Option<shared::local_workspace_channel::binding::ChannelBinding>,
    records: [CorrelationRecord; SLOTS],
    work_page: [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
}

pub(crate) type ProductionBootResidentGateway = BootResidentGatewayAdapter<
    ProductionBootResidentExchangeTransport,
    BOOT_PRIVATE_RESIDENT_PAGE_SLOTS,
>;

impl
    BootResidentGatewayAdapter<
        ProductionBootResidentExchangeTransport,
        BOOT_PRIVATE_RESIDENT_PAGE_SLOTS,
    >
{
    pub(crate) fn init_in_place(
        out: &mut MaybeUninit<Self>,
        bound: BootInventoryBoundReceipt,
        blueprint: &crate::boot_generation::BootGenerationBlueprint,
    ) -> Result<(), KernelStatus> {
        let facts = bound.facts();
        let generation = BootGenerationId::new(facts.boot_generation())
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if facts.source_lease_epoch() == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        #[cfg(feature = "c4-memory-import")]
        let channel_request = Self::channel_request(bound, blueprint)?;
        #[cfg(not(feature = "c4-memory-import"))]
        let _ = blueprint;
        let this = out.as_mut_ptr();
        // SAFETY: caller supplies unpublished final storage. Every field and record is written
        // exactly once before the enclosing production marker is published.
        unsafe {
            core::ptr::addr_of_mut!((*this).transport)
                .write(ProductionBootResidentExchangeTransport);
            core::ptr::addr_of_mut!((*this).generation).write(generation);
            core::ptr::addr_of_mut!((*this).source_lease_epoch).write(facts.source_lease_epoch());
            core::ptr::addr_of_mut!((*this).next_operation).write(1);
            core::ptr::addr_of_mut!((*this).request_slot).write(RequestSlot::Empty);
            core::ptr::addr_of_mut!((*this).quarantined).write(false);
            #[cfg(feature = "c4-memory-import")]
            core::ptr::addr_of_mut!((*this).hivebase_workspace).write(None);
            #[cfg(feature = "c4-memory-import")]
            core::ptr::addr_of_mut!((*this).channel_request).write(channel_request);
            #[cfg(feature = "c4-memory-import")]
            core::ptr::addr_of_mut!((*this).channel_binding).write(None);
            let records = core::ptr::addr_of_mut!((*this).records).cast::<CorrelationRecord>();
            for index in 0..BOOT_PRIVATE_RESIDENT_PAGE_SLOTS {
                records.add(index).write(CorrelationRecord::EMPTY);
            }
            core::ptr::addr_of_mut!((*this).work_page).write([0; BOOT_RESIDENT_GATEWAY_PAGE_BYTES]);
        }
        Ok(())
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn channel_request(
        bound: BootInventoryBoundReceipt,
        blueprint: &crate::boot_generation::BootGenerationBlueprint,
    ) -> Result<Option<shared::local_workspace_channel::binding::BindingRequest>, KernelStatus>
    {
        let Some(local) = bound.facts().m1_local_source() else {
            return Ok(None);
        };
        let policy = blueprint.memory_policy;
        if local.workspace_id() != policy.system_workspace_id
            || bound.trust_policy_epoch() != policy.machine_policy_epoch
        {
            return Err(KernelStatus::StalePermit);
        }
        let request = shared::local_workspace_channel::binding::BindingRequest { local_startup_checkpoint: None,
            machine_epoch: bound.trust_policy_epoch(),
            local: shared::local_workspace_channel::KernelInstance {
                workspace_id: policy.system_workspace_id,
                workspace_generation: policy.workspace_generation,
                kernel_generation: bound.facts().boot_generation(),
                kernel_revision: blueprint.kernel_revision_digest,
            },
            inventory_binding: bound.facts().binding_digest(),
            local_exports: shared::local_workspace_channel::binding::NO_ADVERTISEMENTS,
        };
        request
            .validate()
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        Ok(Some(request))
    }
}

impl<T: BootResidentExchangeTransport, const SLOTS: usize> BootResidentGatewayAdapter<T, SLOTS> {
    #[cfg(all(test, not(target_arch = "riscv64"), feature = "c4-memory-import"))]
    pub(crate) fn workspace_work_page_key_for_test(&self) -> usize {
        self.work_page.as_ptr() as usize
    }

    #[cfg(all(test, not(target_arch = "riscv64"), feature = "c4-memory-import"))]
    pub(crate) fn correlation_counts_for_test(&self) -> (usize, usize) {
        let semantic = self.records.iter().filter(|record|
            matches!(record.identity, CorrelationIdentity::Semantic { .. })).count();
        let transport = self.records.iter().filter(|record|
            matches!(record.identity, CorrelationIdentity::Transport { .. })).count();
        (semantic, transport)
    }

    #[cfg(test)]
    pub(crate) fn for_test(
        transport: T,
        generation: BootGenerationId,
        source_lease_epoch: u64,
    ) -> Self {
        Self {
            transport,
            generation,
            source_lease_epoch,
            next_operation: 1,
            request_slot: RequestSlot::Empty,
            quarantined: false,
            #[cfg(feature = "c4-memory-import")]
            hivebase_workspace: None,
            #[cfg(feature = "c4-memory-import")]
            channel_request: None,
            #[cfg(feature = "c4-memory-import")]
            channel_binding: None,
            records: [CorrelationRecord::EMPTY; SLOTS],
            work_page: [0; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
        }
    }

    /// Reuse the original private mailbox without touching resident or MemoryControl journals.
    /// A missing peer is a normal boot observation. Any failed refresh clears the observation;
    /// callers must still obtain original Endpoint/provider/caller admission before an RPC.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn local_workspace_instance(
        &self,
    ) -> Option<shared::local_workspace_channel::KernelInstance> {
        self.channel_request.map(|request| request.local)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn refresh_local_workspace_binding(
        &mut self,
        exports: shared::local_workspace_channel::binding::EndpointAdvertisements,
        checkpoint: Option<shared::local_workspace_channel::binding::StartupCheckpoint>,
    ) -> Result<Option<shared::local_workspace_channel::binding::ChannelBinding>, KernelStatus>
    {
        use shared::local_workspace_channel::binding::{decode_reply, encode_request};
        self.channel_binding = None;
        let Some(mut request) = self.channel_request else {
            return Ok(None);
        };
        if self.quarantined {
            return Err(KernelStatus::ProviderDead);
        }
        // An authenticated rejection is a completed resident exchange. Keep its exact retry
        // cache while allowing an independent read-only observation; only uncertainty owns
        // an unresolved exchange. Neither path advances the resident operation sequence.
        if matches!(self.request_slot, RequestSlot::PendingUncertain(_)) {
            return Err(KernelStatus::WouldBlock);
        }
        request.local_exports = exports;
        request.local_startup_checkpoint = checkpoint;
        encode_request(request, &mut self.work_page)
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        self.transport
            .exchange_local_workspace_binding_in_place(&mut self.work_page)
            .map_err(|failure| match failure {
                BootResidentTransportFailure::Uncertain => KernelStatus::WouldBlock,
                BootResidentTransportFailure::Fatal(status) => status,
            })?;
        let binding =
            decode_reply(&self.work_page, request).map_err(|_| KernelStatus::InvalidDescriptor)?;
        self.channel_binding = binding;
        Ok(binding)
    }

    /// The caller has already prepared an original Pending Invocation and its bounded copy.
    /// This adapter owns only the fixed byte transport; HiveBase rechecks the current pair.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn submit_local_workspace_request(&mut self, bytes: &[u8]) -> Result<(), KernelStatus> {
        if self.quarantined || self.channel_binding.is_none() {
            return Err(KernelStatus::WrongState);
        }
        self.transport.submit_local_workspace_request(bytes)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn submit_staged_local_workspace_request(
        &mut self, prefix: &[u8], total: usize,
    ) -> Result<(), KernelStatus> {
        if self.quarantined || self.channel_binding.is_none() {
            return Err(KernelStatus::WrongState);
        }
        self.transport.submit_staged_local_workspace_request(prefix, total)
    }

    /// Decode in place while the protected RX lease is retained. A failed inspection leaves
    /// the frame pending, so its owner can choose the terminal action before ACK.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn with_local_workspace_request<R, F>(
        &mut self,
        inspect: F,
    ) -> Result<Option<R>, KernelStatus>
    where
        F: for<'frame> FnOnce(shared::local_workspace_channel::Request<'frame>) -> Result<R, KernelStatus>,
    {
        if self.quarantined {
            return Err(KernelStatus::WrongState);
        }
        self.transport.with_local_workspace_request(|frame| {
            let request = shared::local_workspace_channel::Request::decode(frame)
                .map_err(|_| KernelStatus::InvalidDescriptor)?;
            // A lost observation must not prevent draining RX and producing its error
            // terminal. When a pair is available, however, bind the protected request to
            // this receiver and the currently selected peer before exposing it.
            if let Some(pair) = self.channel_binding {
                let binding = request.binding;
                if binding.machine_epoch != pair.machine_epoch
                    || binding.channel_generation != pair.channel_generation
                    || binding.source != pair.peer
                    || binding.destination != pair.local
                {
                    return Err(KernelStatus::InvalidDescriptor);
                }
            }
            inspect(request)
        })
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn acknowledge_local_workspace_request(&mut self) -> Result<(), KernelStatus> {
        if self.quarantined {
            return Err(KernelStatus::WrongState);
        }
        self.transport.acknowledge_local_workspace_request()
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn submit_local_workspace_terminal(&mut self, bytes: &[u8]) -> Result<(), KernelStatus> {
        if self.quarantined {
            return Err(KernelStatus::WrongState);
        }
        self.transport.submit_local_workspace_terminal(bytes)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn submit_staged_local_workspace_terminal(
        &mut self, prefix: &[u8], total: usize,
    ) -> Result<(), KernelStatus> {
        if self.quarantined { return Err(KernelStatus::WrongState); }
        self.transport.submit_staged_local_workspace_terminal(prefix, total)
    }

    /// Match the received terminal to the caller's retained original request before any
    /// Invocation or Buffer custody changes. A failure leaves RX available for retry/diagnosis.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn with_local_workspace_terminal<R, F>(
        &mut self,
        request: &shared::local_workspace_channel::Request<'_>,
        inspect: F,
    ) -> Result<Option<R>, KernelStatus>
    where
        F: for<'frame> FnOnce(shared::local_workspace_channel::terminal::Terminal<'frame>) -> Result<R, KernelStatus>,
    {
        self.with_local_workspace_response(request, |frame| {
            let terminal = shared::local_workspace_channel::terminal::Terminal::decode(frame, request)
                .map_err(|_| KernelStatus::InvalidDescriptor)?;
            inspect(terminal)
        })
    }

    /// Inspect retained response bytes after the same quarantine and current-pair checks used
    /// by the typed Terminal path. The callback cannot acknowledge or retain the RX borrow.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn with_local_workspace_response<R, F>(
        &mut self,
        request: &shared::local_workspace_channel::Request<'_>,
        inspect: F,
    ) -> Result<Option<R>, KernelStatus>
    where
        F: for<'frame> FnOnce(&'frame [u8]) -> Result<R, KernelStatus>,
    {
        if self.quarantined {
            return Err(KernelStatus::WrongState);
        }
        self.transport.with_local_workspace_terminal(|frame| {
            // The caller retains the original request while receiving its terminal. Check
            // that request's direction against the current pair when one is available;
            // absent binding still permits reading RX for cleanup/error completion.
            if let Some(pair) = self.channel_binding {
                let binding = request.binding;
                if binding.machine_epoch != pair.machine_epoch
                    || binding.channel_generation != pair.channel_generation
                    || binding.source != pair.local
                    || binding.destination != pair.peer
                {
                    return Err(KernelStatus::InvalidDescriptor);
                }
            }
            inspect(frame)
        })
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn acknowledge_local_workspace_terminal(&mut self) -> Result<(), KernelStatus> {
        if self.quarantined {
            return Err(KernelStatus::WrongState);
        }
        self.transport.acknowledge_local_workspace_terminal()
    }

    /// The Active MemoryControl composite supplies the original journal request. Materialize
    /// uses an exact-page exchange below; other actions return the authenticated operation state.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn exchange_workspace_memory(
        &mut self,
        action: shared::workspace_memory_gateway::WorkspaceMemoryAction,
        request: shared::workspace_memory_gateway::MemoryOperationRequest,
    ) -> Result<
        shared::workspace_memory_gateway::MemoryOperationState,
        WorkspaceMemoryExchangeFailure,
    > {
        use shared::workspace_memory_gateway::WorkspaceMemoryPage;
        self.validate_workspace_memory_exchange(request)?;
        let sent = WorkspaceMemoryPage::request(action, request).map_err(|_| {
            WorkspaceMemoryExchangeFailure::NotSent(KernelStatus::InvalidDescriptor)
        })?;
        self.exchange_workspace_memory_page(sent)?
            .state()
            .ok_or(WorkspaceMemoryExchangeFailure::Uncertain)
    }

    /// Bind an authenticated exact-page reply to the original kernel promise. This carries no
    /// boot Acquire/content/Seal authority and never allocates a second resident identity.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn materialize_anonymous_page(
        &mut self,
        committed: crate::memory_control::CommittedAnonymousPage,
    ) -> Result<AnonymousResidentBackingReceipt, WorkspaceMemoryExchangeFailure> {
        use shared::workspace_memory_gateway::WorkspaceMemoryPage;
        self.validate_workspace_memory_exchange(committed.request())?;
        let sent = WorkspaceMemoryPage::materialization_request(
            committed.request(),
            committed.page_index(),
        )
        .map_err(|_| WorkspaceMemoryExchangeFailure::NotSent(KernelStatus::InvalidDescriptor))?;
        let response = self.exchange_workspace_memory_page(sent)?;
        let backing = response
            .resident()
            .ok_or(WorkspaceMemoryExchangeFailure::Uncertain)?;
        Ok(AnonymousResidentBackingReceipt { committed, backing })
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn materialize_ordinary_initial_stack_page(
        &mut self,
        page: crate::memory_control::OrdinaryInitialStackPage,
    ) -> Result<OrdinaryInitialStackBackingReceipt, WorkspaceMemoryExchangeFailure> {
        use shared::workspace_memory_gateway::{MemoryMethod, MemoryOperationState, WorkspaceMemoryPage};
        use WorkspaceMemoryExchangeFailure::{NotSent, Uncertain};
        let request = page.request();
        if request.method != MemoryMethod::PreserveCommit {
            return Err(NotSent(KernelStatus::InvalidDescriptor));
        }
        self.validate_workspace_memory_exchange(request)?;
        let sent = WorkspaceMemoryPage::materialization_request(request, page.page_index())
            .map_err(|_| NotSent(KernelStatus::InvalidDescriptor))?;
        let response = self.exchange_workspace_memory_page(sent)?;
        if response.state() != Some(MemoryOperationState::Committed) {
            return Err(Uncertain);
        }
        let backing = response.resident().ok_or(Uncertain)?;
        Ok(OrdinaryInitialStackBackingReceipt { page, backing })
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn materialize_ordinary_private_page(&mut self,
        page:crate::memory_control::ordinary_private::OrdinaryPrivatePage,
    )->Result<OrdinaryPrivateBackingReceipt,WorkspaceMemoryExchangeFailure> {
        use shared::workspace_memory_gateway::{MemoryMethod,MemoryOperationState,WorkspaceMemoryPage};
        use WorkspaceMemoryExchangeFailure::{NotSent,Uncertain};
        if page.request().method!=MemoryMethod::PreserveCommit {
            return Err(NotSent(KernelStatus::InvalidDescriptor));
        }
        self.validate_workspace_memory_exchange(page.request())?;
        let sent=WorkspaceMemoryPage::materialization_request(page.request(),page.index())
            .map_err(|_|NotSent(KernelStatus::InvalidDescriptor))?;
        let response=self.exchange_workspace_memory_page(sent)?;
        if response.state()!=Some(MemoryOperationState::Committed) {return Err(Uncertain);}
        Ok(OrdinaryPrivateBackingReceipt {page,backing:response.resident().ok_or(Uncertain)?})
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn initialize_ordinary_private_page(&mut self,
        intent:crate::memory_control::ordinary_private::OrdinaryPrivatePageIntent,body:&[u8;4096],
    )->Result<OrdinaryPrivateInitReceipt,WorkspaceMemoryExchangeFailure> {
        use shared::workspace_memory_gateway::{private_page_init_digest,MemoryOperationState,WorkspaceMemoryAction};
        use WorkspaceMemoryExchangeFailure::{NotSent,Uncertain};
        self.validate_workspace_memory_exchange(intent.page().request())?;
        let sent=intent.sent();
        if sent.action()==WorkspaceMemoryAction::InitializePrivatePage {
            if private_page_init_digest(body)!=intent.body_digest() {
                return Err(NotSent(KernelStatus::InvalidDescriptor));
            }
            self.transport.publish_scratch(body).map_err(NotSent)?;
        }
        if self.exchange_workspace_memory_page(sent)?.state()!=Some(MemoryOperationState::Committed) {
            return Err(Uncertain);
        }
        Ok(OrdinaryPrivateInitReceipt {intent})
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn release_ordinary_initial_stack(
        &mut self,
        release: crate::memory_control::initial_stack::OrdinaryInitialStackRelease,
    ) -> Result<OrdinaryInitialStackReleaseReceipt, WorkspaceMemoryExchangeFailure> {
        use shared::workspace_memory_gateway::{MemoryOperationState, WorkspaceMemoryAction};
        self.validate_workspace_memory_exchange(release.preserve())?;
        self.validate_workspace_memory_exchange(release.virtual_reservation())?;
        // Retain the original kernel detach/scrub owner on every uncertain result. An exact
        // replay can finish either Released prefix without allocating or refunding again.
        if self.exchange_workspace_memory(WorkspaceMemoryAction::Release, release.preserve())?
            != MemoryOperationState::Released
            || self.exchange_workspace_memory(WorkspaceMemoryAction::Release, release.virtual_reservation())?
                != MemoryOperationState::Released
        {
            return Err(WorkspaceMemoryExchangeFailure::Uncertain);
        }
        Ok(OrdinaryInitialStackReleaseReceipt { release })
    }

    /// Replaying the already-retained Prepare resolves a lost result only to terminate it.
    /// This route cannot Commit, materialize, publish a PTE, or consume another namespace tuple.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn exchange_ordinary_initial_stack_cleanup(
        &mut self,
        action: shared::workspace_memory_gateway::WorkspaceMemoryAction,
        request: shared::workspace_memory_gateway::MemoryOperationRequest,
    ) -> Result<OrdinaryInitialStackCleanupReceipt, WorkspaceMemoryExchangeFailure> {
        use shared::workspace_memory_gateway::{MemoryMethod, MemoryOperationState, WorkspaceMemoryAction};
        if !matches!(action, WorkspaceMemoryAction::Prepare | WorkspaceMemoryAction::Observe
            | WorkspaceMemoryAction::Abort | WorkspaceMemoryAction::Release | WorkspaceMemoryAction::Acknowledge)
            || !matches!(request.method, MemoryMethod::VirtualReserve { .. } | MemoryMethod::PreserveCommit)
        {
            return Err(WorkspaceMemoryExchangeFailure::NotSent(KernelStatus::InvalidDescriptor));
        }
        let state = match self.exchange_workspace_memory(action, request) {
            Ok(state) => state,
            // The original HS looks up this exact tuple before checking capacity. Even after
            // a lost Prepare reply, this authenticated rejection proves no original record.
            // Stale and NotSent do not prove absence and never create this receipt.
            Err(WorkspaceMemoryExchangeFailure::Rejected(
                shared::workspace_memory_gateway::WorkspaceMemoryStatus::ResourceExhausted))
                if action == WorkspaceMemoryAction::Prepare => {
                    return Ok(OrdinaryInitialStackCleanupReceipt { action, request, state: None });
                }
            Err(failure) => return Err(failure),
        };
        let admissible = match action {
            WorkspaceMemoryAction::Prepare => matches!(state, MemoryOperationState::Prepared
                | MemoryOperationState::Committed | MemoryOperationState::Aborted),
            WorkspaceMemoryAction::Observe => matches!(state, MemoryOperationState::Prepared
                | MemoryOperationState::Committed | MemoryOperationState::Aborted | MemoryOperationState::Released),
            WorkspaceMemoryAction::Abort => state == MemoryOperationState::Aborted,
            WorkspaceMemoryAction::Release => state == MemoryOperationState::Released,
            WorkspaceMemoryAction::Acknowledge => state == MemoryOperationState::Acknowledged,
            _ => false,
        };
        if !admissible { return Err(WorkspaceMemoryExchangeFailure::Uncertain); }
        Ok(OrdinaryInitialStackCleanupReceipt { action, request, state: Some(state) })
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn materialize_cache_page(
        &mut self,
        reserved: crate::fault::ReservedCachePage,
    ) -> Result<CacheResidentBackingReceipt, WorkspaceMemoryExchangeFailure> {
        use shared::workspace_memory_gateway::{MemoryMethod, WorkspaceMemoryPage};
        let request = reserved.request();
        let page_index = reserved.page_index();
        if !matches!(request.method, MemoryMethod::CacheResident { .. }) {
            return Err(WorkspaceMemoryExchangeFailure::NotSent(
                KernelStatus::InvalidDescriptor,
            ));
        }
        self.validate_workspace_memory_exchange(request)?;
        let sent =
            WorkspaceMemoryPage::materialization_request(request, page_index).map_err(|_| {
                WorkspaceMemoryExchangeFailure::NotSent(KernelStatus::InvalidDescriptor)
            })?;
        let response = self.exchange_workspace_memory_page(sent)?;
        let backing = response
            .resident()
            .ok_or(WorkspaceMemoryExchangeFailure::Uncertain)?;
        let state = response
            .state()
            .ok_or(WorkspaceMemoryExchangeFailure::Uncertain)?;
        Ok(CacheResidentBackingReceipt {
            reserved,
            backing,
            state,
        })
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn exchange_cache_operation(
        &mut self,
        action: shared::workspace_memory_gateway::WorkspaceMemoryAction,
        reserved: crate::fault::ReservedCacheOperation,
    ) -> Result<CacheResidentOperationReceipt, WorkspaceMemoryExchangeFailure> {
        use shared::workspace_memory_gateway::{MemoryMethod, WorkspaceMemoryAction};
        let request = reserved.request();
        if !matches!(request.method, MemoryMethod::CacheResident { .. })
            || matches!(
                action,
                WorkspaceMemoryAction::Materialize | WorkspaceMemoryAction::Write | WorkspaceMemoryAction::Read
            )
        {
            return Err(WorkspaceMemoryExchangeFailure::NotSent(
                KernelStatus::InvalidDescriptor,
            ));
        }
        let state = self.exchange_workspace_memory(action, request)?;
        Ok(CacheResidentOperationReceipt {
            action,
            reserved,
            state,
        })
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn write_cache_page(
        &mut self,
        write: crate::fault::PreparedCacheWritePage,
        bytes: &[u8],
    ) -> Result<CachePageWriteReceipt, WorkspaceMemoryExchangeFailure> {
        use shared::workspace_memory_gateway::{cache_page_write_digest, WorkspaceMemoryPage};
        use WorkspaceMemoryExchangeFailure::NotSent;
        if bytes.len() as u64 != write.bytes() || cache_page_write_digest(bytes) != write.digest() {
            return Err(NotSent(KernelStatus::InvalidDescriptor));
        }
        let reserved = write.reserved();
        self.validate_workspace_memory_exchange(reserved.request())?;
        let sent = WorkspaceMemoryPage::cache_write_request(
            reserved.request(),
            reserved.page_index(),
            write.backing(),
            bytes,
        )
        .map_err(|_| NotSent(KernelStatus::InvalidDescriptor))?;
        self.work_page.fill(0);
        self.work_page[..bytes.len()].copy_from_slice(bytes);
        self.transport
            .publish_scratch(&self.work_page)
            .map_err(NotSent)?;
        self.exchange_workspace_memory_page(sent)?;
        Ok(CachePageWriteReceipt { write })
    }

    /// Use the existing work page only under the synchronous gate. The consumer receives no
    /// backing/mapping authority and cannot retain scratch beyond this call.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn read_cache_page(
        &mut self, request: shared::workspace_memory_gateway::MemoryOperationRequest,
        page_index: u64, backing: shared::workspace_memory_gateway::WorkspaceResidentPage,
        range: core::ops::Range<usize>, consume: impl FnOnce(&[u8]) -> Result<(), KernelStatus>,
    ) -> Result<(), KernelStatus> {
        use shared::workspace_memory_gateway::{cache_page_read_digest, WorkspaceMemoryPage};
        let result = (|| {
            self.validate_workspace_memory_exchange(request).map_err(read_failure)?;
            let sent = WorkspaceMemoryPage::cache_read_request(request, page_index, backing)
                .map_err(|_| KernelStatus::InvalidDescriptor)?;
            let response = self.exchange_workspace_memory_page(sent).map_err(read_failure)?;
            self.transport.take_scratch(&mut self.work_page)?;
            if response.payload_bytes() != BOOT_RESIDENT_GATEWAY_PAGE_BYTES as u64
                || response.payload_digest() != cache_page_read_digest(&self.work_page) {
                return Err(KernelStatus::WouldBlock);
            }
            let bytes = self.work_page.get(range).ok_or(KernelStatus::InvalidDescriptor)?;
            consume(bytes)
        })();
        self.work_page.fill(0);
        // Cleanup is an invariant of this private gate. It cannot return a failed scrub to VU.
        self.transport.publish_scratch(&self.work_page).expect("private Read scratch must be erased");
        result
    }

    #[cfg(feature = "c4-memory-import")]
    fn validate_workspace_memory_exchange(
        &self,
        request: shared::workspace_memory_gateway::MemoryOperationRequest,
    ) -> Result<(), WorkspaceMemoryExchangeFailure> {
        use WorkspaceMemoryExchangeFailure::NotSent;
        if self.quarantined {
            return Err(NotSent(KernelStatus::ProviderDead));
        }
        if request.boot_generation != self.generation.raw() {
            return Err(NotSent(KernelStatus::StalePermit));
        }
        let workspace = self
            .hivebase_workspace
            .ok_or(NotSent(KernelStatus::WrongState))?;
        if request.workspace != workspace {
            return Err(NotSent(KernelStatus::StalePermit));
        }
        if self.request_slot != RequestSlot::Empty {
            return Err(NotSent(KernelStatus::WrongState));
        }
        Ok(())
    }

    #[cfg(feature = "c4-memory-import")]
    fn exchange_workspace_memory_page(
        &mut self,
        sent: shared::workspace_memory_gateway::WorkspaceMemoryPage,
    ) -> Result<shared::workspace_memory_gateway::WorkspaceMemoryPage, WorkspaceMemoryExchangeFailure>
    {
        use shared::workspace_memory_gateway::{WorkspaceMemoryPage, WorkspaceMemoryStatus};
        use WorkspaceMemoryExchangeFailure::{NotSent, Rejected, Uncertain};
        self.work_page = sent
            .encode()
            .map_err(|_| NotSent(KernelStatus::InvalidDescriptor))?;
        self.transport
            .exchange_workspace_memory_in_place(&mut self.work_page)
            .map_err(|_| Uncertain)?;
        let response =
            WorkspaceMemoryPage::parse_digest_verified(&self.work_page).map_err(|_| Uncertain)?;
        if response.owner() != ResidentGatewayOwner::HiveBase
            || response.action() != sent.action()
            || response.request_parts() != sent.request_parts()
            || response.page_index() != sent.page_index()
            || response.correlation_digest() != sent.message_digest()
            || sent.action() == shared::workspace_memory_gateway::WorkspaceMemoryAction::Read
                && response.resident() != sent.resident()
            || matches!(sent.action(),
                shared::workspace_memory_gateway::WorkspaceMemoryAction::Write
                    | shared::workspace_memory_gateway::WorkspaceMemoryAction::InitializePrivatePage
                    | shared::workspace_memory_gateway::WorkspaceMemoryAction::AcknowledgePrivatePage)
                && (response.resident() != sent.resident()
                    || response.payload_bytes() != sent.payload_bytes()
                    || response.payload_digest() != sent.payload_digest())
        {
            return Err(Uncertain);
        }
        match response.status() {
            WorkspaceMemoryStatus::Success => Ok(response),
            WorkspaceMemoryStatus::Request => Err(Uncertain),
            rejected => Err(Rejected(rejected)),
        }
    }

    fn allocate_operation(&mut self) -> Result<u64, KernelStatus> {
        let operation = self.next_operation;
        if operation == 0 {
            return Err(KernelStatus::ResourceExhausted);
        }
        self.next_operation = operation.checked_add(1).unwrap_or(0);
        Ok(operation)
    }

    fn import_or_quarantine<R>(&mut self, value: Option<R>) -> Result<R, KernelStatus> {
        match value {
            Some(value) => Ok(value),
            None => {
                self.quarantined = true;
                Err(KernelStatus::ProviderDead)
            }
        }
    }

    fn exchange_request_classified(
        &mut self,
        mut request: BootResidentGatewayParts,
    ) -> Result<BootResidentGatewayParts, WireExchangeFailure> {
        self.preflight_request_transition(request)
            .map_err(WireExchangeFailure::Fatal)?;
        match self.request_slot {
            RequestSlot::Empty => {
                request.operation_id = self
                    .allocate_operation()
                    .map_err(WireExchangeFailure::Fatal)?;
                self.request_slot = RequestSlot::PendingUncertain(request);
            }
            RequestSlot::PendingUncertain(pending) => {
                request.operation_id = pending.operation_id;
            }
            RequestSlot::AuthenticatedRejected {
                request: rejected,
                status,
            } => {
                if same_logical_request(rejected, request) {
                    return Err(WireExchangeFailure::AuthenticatedRejected(status));
                }
                request.operation_id = self
                    .allocate_operation()
                    .map_err(WireExchangeFailure::Fatal)?;
                self.request_slot = RequestSlot::PendingUncertain(request);
            }
        }
        match self.exchange_wire(request) {
            Ok(response) => {
                self.request_slot = RequestSlot::Empty;
                Ok(response)
            }
            Err(WireExchangeFailure::Uncertain) => Err(WireExchangeFailure::Uncertain),
            Err(WireExchangeFailure::AuthenticatedRejected(status)) => {
                self.request_slot = RequestSlot::AuthenticatedRejected { request, status };
                Err(WireExchangeFailure::AuthenticatedRejected(status))
            }
            Err(WireExchangeFailure::Fatal(status)) => Err(WireExchangeFailure::Fatal(status)),
            Err(WireExchangeFailure::Quarantine) => {
                self.quarantined = true;
                Err(WireExchangeFailure::Quarantine)
            }
        }
    }

    fn exchange_request(
        &mut self,
        request: BootResidentGatewayParts,
    ) -> Result<BootResidentGatewayParts, KernelStatus> {
        self.exchange_request_classified(request)
            .map_err(wire_exchange_status)
    }

    fn preflight_request_transition(
        &self,
        request: BootResidentGatewayParts,
    ) -> Result<(), KernelStatus> {
        if self.quarantined {
            return Err(KernelStatus::ProviderDead);
        }
        match self.request_slot {
            RequestSlot::Empty => {
                if self.next_operation == 0 {
                    Err(KernelStatus::ResourceExhausted)
                } else {
                    Ok(())
                }
            }
            RequestSlot::PendingUncertain(pending) => {
                if same_logical_request(pending, request) {
                    Ok(())
                } else {
                    Err(KernelStatus::WrongState)
                }
            }
            RequestSlot::AuthenticatedRejected {
                request: rejected,
                status,
            } => {
                if same_logical_request(rejected, request) {
                    Err(status)
                } else if authenticated_rejection_allows_next(rejected, request) {
                    if self.next_operation == 0 {
                        Err(KernelStatus::ResourceExhausted)
                    } else {
                        Ok(())
                    }
                } else {
                    Err(KernelStatus::WrongState)
                }
            }
        }
    }

    fn exchange_wire(
        &mut self,
        request: BootResidentGatewayParts,
    ) -> Result<BootResidentGatewayParts, WireExchangeFailure> {
        BootResidentGatewayPage::new(request)
            .map_err(|_| WireExchangeFailure::Quarantine)?
            .encode_into(&mut self.work_page)
            .map_err(|_| WireExchangeFailure::Quarantine)?;
        // The encoder just wrote this request and its message digest into this kernel-owned
        // scratch buffer; reading the digest back at the fixed shared layout offset (80..112,
        // BootResidentGateway MESSAGE_DIGEST_*) is a field extraction of our own output, not a
        // verification, so the former request re-parse is gone. Only the HiveBase response is
        // digest-verified below.
        let request_digest: [u8; 32] = self.work_page[80..112]
            .try_into()
            .expect("fixed-width resident-gateway message digest slot");
        self.transport
            .exchange_in_place(&mut self.work_page)
            .map_err(|failure| match failure {
                BootResidentTransportFailure::Uncertain => WireExchangeFailure::Uncertain,
                // A transport-level fatal result means the wire outcome is not retryable. Keep
                // the request slot behind the sticky quarantine barrier so a later caller cannot
                // reinterpret its pending state as exact-idempotent retry authority.
                BootResidentTransportFailure::Fatal(_status) => WireExchangeFailure::Quarantine,
            })?;
        let response = BootResidentGatewayPage::parse_digest_verified(&self.work_page)
            .map_err(|_| WireExchangeFailure::Quarantine)?
            .page();
        let response_parts = response.parts();
        if response_parts.owner != ResidentGatewayOwner::HiveBase
            || response_parts.correlation_digest != request_digest
            || normalized_request(response_parts) != request
        {
            return Err(WireExchangeFailure::Quarantine);
        }
        match response_parts.status {
            ResidentGatewayStatus::Success => Ok(response_parts),
            ResidentGatewayStatus::InvalidRequest => Err(
                WireExchangeFailure::AuthenticatedRejected(KernelStatus::InvalidDescriptor),
            ),
            ResidentGatewayStatus::Stale => Err(WireExchangeFailure::AuthenticatedRejected(
                KernelStatus::StalePermit,
            )),
            ResidentGatewayStatus::WrongState => Err(WireExchangeFailure::AuthenticatedRejected(
                KernelStatus::WrongState,
            )),
            ResidentGatewayStatus::ResourceExhausted => Err(
                WireExchangeFailure::AuthenticatedRejected(KernelStatus::ResourceExhausted),
            ),
            ResidentGatewayStatus::Request
            | ResidentGatewayStatus::Conflict
            | ResidentGatewayStatus::Failed => Err(WireExchangeFailure::Quarantine),
        }
    }

    fn base_request(
        &self,
        operation: ResidentGatewayOperation,
        page_kind: ResidentGatewayPageKind,
    ) -> BootResidentGatewayParts {
        BootResidentGatewayParts {
            owner: ResidentGatewayOwner::SoS,
            operation,
            status: ResidentGatewayStatus::Request,
            page_kind,
            content_policy: ResidentGatewayContentPolicy::None,
            operation_id: 0,
            target_operation: 0,
            correlation_digest: [0; 32],
            boot_generation: self.generation.raw(),
            source_lease_epoch: self.source_lease_epoch,
            workspace: 0,
            resident_slot: 0,
            resident_generation: 0,
            root_index: 0,
            mapping_index: 0,
            page_index: 0,
            address_space_slot: 0,
            address_space_generation: 0,
            source_bytes: 0,
            object_slot: 0,
            object_generation: 0,
            object_page_index: 0,
            byte_offset: 0,
            page_count: 0,
            gpa: 0,
            seal_epoch: 0,
            failure_reason: 0,
            binding_digest: [0; 32],
            source_digest: [0; 32],
            transfer_digest: [0; 32],
            content_digest: [0; 32],
            receipt_digest: [0; 32],
            resource_workspace: 0,
        }
    }

    fn acquire_semantic(
        &mut self,
        identity: BootResidentPageIdentity,
        page: vm::ResidentPageId,
        workspace: WorkspaceId,
    ) -> Result<BootResidentBackingReceipt, KernelStatus> {
        self.require_semantic_session(identity, page)?;
        self.preflight_acquire(page)?;
        let mut request = self.base_request(
            ResidentGatewayOperation::Acquire,
            ResidentGatewayPageKind::Semantic,
        );
        request.workspace = workspace.raw();
        set_semantic_page_identity(&mut request, identity, page);
        let response = self.exchange_request(request)?;
        let operation = response.operation_id;
        let hivebase_workspace = self.import_or_quarantine(
            WorkspaceResourceIdentity::from_packed(response.resource_workspace),
        )?;
        let receipt = self.import_or_quarantine(BootResidentBackingReceipt::from_hivebase(
            identity,
            page,
            workspace,
            hivebase_workspace,
            response.gpa,
            operation,
        ))?;
        #[cfg(feature = "c4-memory-import")]
        match self.hivebase_workspace {
            None => self.hivebase_workspace = Some(hivebase_workspace),
            Some(expected) if expected == hivebase_workspace => {}
            Some(_) => {
                self.quarantined = true;
                return Err(KernelStatus::ProviderDead);
            }
        }
        if let Err(status) = self.publish_acquire(
            page,
            operation,
            CorrelationIdentity::Semantic {
                workspace: workspace.raw(),
                root_index: identity.root_index(),
                mapping_index: identity.mapping_index(),
                page_index: identity.page_index(),
            },
        ) {
            self.quarantined = true;
            return Err(status);
        }
        Ok(receipt)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn workspace_memory_identity(
        &self,
        generation: BootGenerationId,
    ) -> Result<WorkspaceResourceIdentity, KernelStatus> {
        if self.quarantined {
            return Err(KernelStatus::ProviderDead);
        }
        if generation != self.generation {
            return Err(KernelStatus::StalePermit);
        }
        self.hivebase_workspace.ok_or(KernelStatus::WrongState)
    }

    fn initialize_semantic(
        &mut self,
        request: BootContentRequest<'_>,
    ) -> Result<ResidentContentReceipt, KernelStatus> {
        self.require_semantic_session(request.identity(), request.page())?;
        let index = self.require_record(
            request.page(),
            request.backing_operation(),
            CorrelationPhase::BackingLive,
        )?;
        let expected = CorrelationIdentity::Semantic {
            workspace: match self.records[index].identity {
                CorrelationIdentity::Semantic { workspace, .. } => workspace,
                _ => return Err(KernelStatus::StalePermit),
            },
            root_index: request.identity().root_index(),
            mapping_index: request.identity().mapping_index(),
            page_index: request.identity().page_index(),
        };
        if !identity_matches(self.records[index].identity, expected) {
            return Err(KernelStatus::StalePermit);
        }
        let mut wire = self.base_request(
            ResidentGatewayOperation::Initialize,
            ResidentGatewayPageKind::Semantic,
        );
        wire.target_operation = request.backing_operation();
        set_semantic_page_identity(&mut wire, request.identity(), request.page());
        wire.workspace = match self.records[index].identity {
            CorrelationIdentity::Semantic { workspace, .. } => workspace,
            _ => return Err(KernelStatus::StalePermit),
        };
        wire.object_slot = request.object().slot;
        wire.object_generation = request.object().generation;
        wire.object_page_index = request.object_page_index();
        match request.policy() {
            BootResidentContentPolicy::ZeroPrivate => {
                if !request.source_bytes().is_empty() {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                wire.content_policy = ResidentGatewayContentPolicy::ZeroPrivate;
            }
            BootResidentContentPolicy::CopyPrivate {
                root_image_digest,
                source_offset,
                source_bytes,
            }
            | BootResidentContentPolicy::CopySealed {
                root_image_digest,
                source_offset,
                source_bytes,
            } => {
                if request.source_bytes().len() != source_bytes as usize {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                wire.content_policy = if matches!(
                    request.policy(),
                    BootResidentContentPolicy::CopySealed { .. }
                ) {
                    ResidentGatewayContentPolicy::CopySealed
                } else {
                    ResidentGatewayContentPolicy::CopyPrivate
                };
                wire.source_digest = root_image_digest;
                wire.byte_offset = source_offset;
                wire.source_bytes = source_bytes;
            }
        }
        let response = self.exchange_request(wire)?;
        let operation = response.operation_id;
        self.records[index].phase = CorrelationPhase::ContentLive;
        match request.policy() {
            BootResidentContentPolicy::CopySealed { .. } => {
                let receipt = ResidentContentReceipt::verified_immutable(
                    request.identity(),
                    request.page(),
                    request.backing_operation(),
                    request.object(),
                    request.object_page_index(),
                    request.policy(),
                    operation,
                    response.content_digest,
                    response.seal_epoch,
                );
                self.import_or_quarantine(receipt)
            }
            _ => {
                let receipt = ResidentContentReceipt::owned_initialized(
                    request.identity(),
                    request.page(),
                    request.backing_operation(),
                    request.object(),
                    request.object_page_index(),
                    request.policy(),
                    operation,
                    response.content_digest,
                );
                self.import_or_quarantine(receipt)
            }
        }
    }

    fn acquire_transport(
        &mut self,
        page_request: BootImportWindowPageRequest,
    ) -> Result<BootTransportBackingReceipt, KernelStatus> {
        let identity = page_request.identity();
        let page = page_request.page();
        self.require_transport_session(identity, page)?;
        self.preflight_acquire(page)?;
        let mut request = self.base_request(
            ResidentGatewayOperation::Acquire,
            ResidentGatewayPageKind::Transport,
        );
        set_transport_page_identity(&mut request, identity, page);
        request.source_bytes = page_request.source_bytes();
        request.byte_offset = page_request.byte_offset();
        let response = self.exchange_request(request)?;
        let operation = response.operation_id;
        let receipt = self.import_or_quarantine(BootTransportBackingReceipt::from_hivebase(
            identity,
            page,
            response.gpa,
            operation,
        ))?;
        if let Err(status) = self.publish_acquire(
            page,
            operation,
            CorrelationIdentity::Transport {
                address_space_slot: identity.address_space().slot,
                address_space_generation: identity.address_space().generation,
                page_index: identity.page_index(),
                source_bytes: page_request.source_bytes(),
                byte_offset: page_request.byte_offset(),
                binding_digest: identity.binding_digest(),
            },
        ) {
            self.quarantined = true;
            return Err(status);
        }
        Ok(receipt)
    }

    fn initialize_transport(
        &mut self,
        request: BootImportWindowWriteRequest<'_>,
    ) -> Result<BootTransportContentReceipt, KernelStatus> {
        let binding = request.binding();
        self.require_transport_session(binding.identity(), binding.page())?;
        let index = self.require_record(
            binding.page(),
            binding.backing_operation(),
            CorrelationPhase::BackingLive,
        )?;
        let expected = CorrelationIdentity::Transport {
            address_space_slot: binding.identity().address_space().slot,
            address_space_generation: binding.identity().address_space().generation,
            page_index: binding.identity().page_index(),
            source_bytes: binding.source_bytes(),
            byte_offset: binding.byte_offset(),
            binding_digest: binding.identity().binding_digest(),
        };
        if !identity_matches(self.records[index].identity, expected) {
            return Err(KernelStatus::StalePermit);
        }
        self.work_page.fill(0);
        for offset in 0..binding.source_bytes() as usize {
            self.work_page[offset] = request.byte(offset)?;
        }
        let source_digest =
            boot_resident_gateway_scratch_digest(binding.source_bytes(), &self.work_page)
                .ok_or(KernelStatus::InvalidDescriptor)?;
        let mut wire = self.base_request(
            ResidentGatewayOperation::Initialize,
            ResidentGatewayPageKind::Transport,
        );
        wire.target_operation = binding.backing_operation();
        wire.content_policy = ResidentGatewayContentPolicy::ImportBytes;
        set_transport_page_identity(&mut wire, binding.identity(), binding.page());
        wire.source_bytes = binding.source_bytes();
        wire.byte_offset = binding.byte_offset();
        wire.source_digest = source_digest;
        self.preflight_request_transition(wire)?;
        if let Err(status) = self.transport.publish_scratch(&self.work_page) {
            if status == KernelStatus::ProviderDead {
                self.quarantined = true;
            }
            return Err(status);
        }
        let response = self.exchange_request(wire)?;
        let operation = response.operation_id;
        self.records[index].phase = CorrelationPhase::ContentLive;
        let receipt = BootTransportContentReceipt::from_hivebase(
            binding.identity(),
            binding.page(),
            binding.backing_operation(),
            operation,
            response.content_digest,
            response.seal_epoch,
        );
        self.import_or_quarantine(receipt)
    }

    fn release_page_classified(
        &mut self,
        page: vm::ResidentPageId,
        backing_operation: u64,
        expected_operation: ResidentGatewayOperation,
        expected_identity: ExpectedReleaseIdentity,
    ) -> Result<(), ClassifiedReleaseFailure> {
        let index = page.slot_for_authority() as usize;
        let record = *self
            .records
            .get(index)
            .ok_or(ClassifiedReleaseFailure::Fatal(KernelStatus::StalePermit))?;
        if record.resident_generation != page.generation_for_authority()
            || record.acquire_operation != backing_operation
        {
            return Err(ClassifiedReleaseFailure::Fatal(KernelStatus::StalePermit));
        }
        if !release_identity_matches(
            record.identity,
            expected_identity,
            self.generation,
            self.source_lease_epoch,
        ) {
            return Err(ClassifiedReleaseFailure::Fatal(KernelStatus::StalePermit));
        }
        let (live_phase, terminal_phase) = match expected_operation {
            ResidentGatewayOperation::AbortAcquire => (
                CorrelationPhase::BackingLive,
                CorrelationPhase::TerminalAbortAcquire,
            ),
            ResidentGatewayOperation::Scrub => (
                CorrelationPhase::ContentLive,
                CorrelationPhase::TerminalScrub,
            ),
            _ => {
                return Err(ClassifiedReleaseFailure::Fatal(
                    KernelStatus::InvalidDescriptor,
                ))
            }
        };
        if record.phase == terminal_phase {
            return Ok(());
        }
        if record.phase != live_phase {
            return Err(ClassifiedReleaseFailure::Fatal(KernelStatus::WrongState));
        }
        let page_kind = match record.identity {
            CorrelationIdentity::Semantic { .. } => ResidentGatewayPageKind::Semantic,
            CorrelationIdentity::Transport { .. } => ResidentGatewayPageKind::Transport,
            CorrelationIdentity::Empty => {
                return Err(ClassifiedReleaseFailure::Fatal(KernelStatus::StalePermit))
            }
        };
        let mut request = self.base_request(expected_operation, page_kind);
        request.target_operation = backing_operation;
        set_release_identity(&mut request, page, record.identity);
        self.exchange_request_classified(request)
            .map_err(|failure| match failure {
                WireExchangeFailure::Uncertain => ClassifiedReleaseFailure::Retry,
                WireExchangeFailure::AuthenticatedRejected(status)
                | WireExchangeFailure::Fatal(status) => ClassifiedReleaseFailure::Fatal(status),
                WireExchangeFailure::Quarantine => {
                    ClassifiedReleaseFailure::Fatal(KernelStatus::ProviderDead)
                }
            })?;
        self.records[index].phase = terminal_phase;
        Ok(())
    }

    fn release_page(
        &mut self,
        page: vm::ResidentPageId,
        backing_operation: u64,
        expected_operation: ResidentGatewayOperation,
        expected_identity: ExpectedReleaseIdentity,
    ) -> Result<(), KernelStatus> {
        self.release_page_classified(
            page,
            backing_operation,
            expected_operation,
            expected_identity,
        )
        .map_err(|failure| match failure {
            ClassifiedReleaseFailure::Retry => KernelStatus::WouldBlock,
            ClassifiedReleaseFailure::Fatal(status) => status,
        })
    }

    fn publish_acquire(
        &mut self,
        page: vm::ResidentPageId,
        operation: u64,
        identity: CorrelationIdentity,
    ) -> Result<(), KernelStatus> {
        let index = page.slot_for_authority() as usize;
        let record = self
            .records
            .get_mut(index)
            .ok_or(KernelStatus::ProviderDead)?;
        if matches!(
            record.phase,
            CorrelationPhase::BackingLive | CorrelationPhase::ContentLive
        ) || (record.resident_generation != 0
            && page.generation_for_authority() <= record.resident_generation)
        {
            return Err(KernelStatus::ProviderDead);
        }
        *record = CorrelationRecord {
            resident_generation: page.generation_for_authority(),
            phase: CorrelationPhase::BackingLive,
            acquire_operation: operation,
            identity,
        };
        Ok(())
    }

    fn preflight_acquire(&self, page: vm::ResidentPageId) -> Result<(), KernelStatus> {
        let index = page.slot_for_authority() as usize;
        let record = self
            .records
            .get(index)
            .ok_or(KernelStatus::ResourceExhausted)?;
        if matches!(
            record.phase,
            CorrelationPhase::BackingLive | CorrelationPhase::ContentLive
        ) || (record.resident_generation != 0
            && page.generation_for_authority() <= record.resident_generation)
        {
            Err(KernelStatus::StalePermit)
        } else {
            Ok(())
        }
    }

    fn require_record(
        &self,
        page: vm::ResidentPageId,
        backing_operation: u64,
        phase: CorrelationPhase,
    ) -> Result<usize, KernelStatus> {
        let index = page.slot_for_authority() as usize;
        let record = self.records.get(index).ok_or(KernelStatus::StalePermit)?;
        if record.resident_generation != page.generation_for_authority()
            || record.acquire_operation != backing_operation
            || record.phase != phase
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(index)
    }

    fn require_semantic_session(
        &self,
        identity: BootResidentPageIdentity,
        page: vm::ResidentPageId,
    ) -> Result<(), KernelStatus> {
        if identity.generation() != self.generation
            || identity.source_lease_epoch() != self.source_lease_epoch
            || page.generation_for_authority() == 0
        {
            Err(KernelStatus::StalePermit)
        } else {
            Ok(())
        }
    }

    fn require_transport_session(
        &self,
        identity: BootTransportPageIdentity,
        page: vm::ResidentPageId,
    ) -> Result<(), KernelStatus> {
        if identity.generation() != self.generation
            || identity.source_lease_epoch() != self.source_lease_epoch
            || page.generation_for_authority() == 0
        {
            Err(KernelStatus::StalePermit)
        } else {
            Ok(())
        }
    }
}

impl<T: BootResidentExchangeTransport, const SLOTS: usize> BootResidentGateway
    for BootResidentGatewayAdapter<T, SLOTS>
{
    fn acquire_backing(
        &mut self,
        request: BootBackingRequest,
    ) -> Result<BootResidentBackingReceipt, KernelStatus> {
        self.acquire_semantic(request.identity(), request.page(), request.workspace())
    }

    fn abort_acquired_backing(
        &mut self,
        receipt: BootResidentBackingReceipt,
    ) -> Result<(), (KernelStatus, BootResidentBackingReceipt)> {
        if let Err(status) = self.require_semantic_session(receipt.identity(), receipt.page()) {
            return Err((status, receipt));
        }
        match self.release_page(
            receipt.page(),
            receipt.operation(),
            ResidentGatewayOperation::AbortAcquire,
            ExpectedReleaseIdentity::Semantic {
                identity: receipt.identity(),
                workspace: receipt.workspace(),
            },
        ) {
            Ok(()) => Ok(()),
            Err(status) => Err((status, receipt)),
        }
    }

    fn initialize_content(
        &mut self,
        request: BootContentRequest<'_>,
    ) -> Result<ResidentContentReceipt, KernelStatus> {
        self.initialize_semantic(request)
    }

    fn scrub_backing(
        &mut self,
        request: ResidentScrubRequest,
    ) -> Result<BootResidentScrubOutcome, KernelStatus> {
        // Materializer and transport cleanup use one journaled entry point. Select the
        // existing release wire operation from the adapter's exact page phase; the
        // classified release below still checks generation, acquire operation and identity.
        let record = self
            .records
            .get(request.page().slot_for_authority() as usize)
            .ok_or(KernelStatus::StalePermit)?;
        let operation = match record.phase {
            CorrelationPhase::BackingLive | CorrelationPhase::TerminalAbortAcquire => {
                ResidentGatewayOperation::AbortAcquire
            }
            _ => ResidentGatewayOperation::Scrub,
        };
        match self.release_page_classified(
            request.page(),
            request.backing_operation(),
            operation,
            ExpectedReleaseIdentity::Journaled,
        ) {
            Ok(()) => self
                .import_or_quarantine(ScrubbedResidentReceipt::from_hivebase(
                    request.page(),
                    request.backing_operation(),
                ))
                .map(BootResidentScrubOutcome::Complete),
            Err(ClassifiedReleaseFailure::Retry) => Ok(BootResidentScrubOutcome::Retry(
                crate::boot_materializer::BootResidentScrubRetry::from_uncertain_transport(request),
            )),
            Err(ClassifiedReleaseFailure::Fatal(status)) => Err(status),
        }
    }

    fn acquire_import_window_backing(
        &mut self,
        request: BootImportWindowPageRequest,
    ) -> Result<BootTransportBackingReceipt, KernelStatus> {
        self.acquire_transport(request)
    }

    fn abort_acquired_import_window_backing(
        &mut self,
        receipt: BootTransportBackingReceipt,
    ) -> Result<(), (KernelStatus, BootTransportBackingReceipt)> {
        if let Err(status) = self.require_transport_session(receipt.identity(), receipt.page()) {
            return Err((status, receipt));
        }
        match self.release_page(
            receipt.page(),
            receipt.operation(),
            ResidentGatewayOperation::AbortAcquire,
            ExpectedReleaseIdentity::Transport(receipt.identity()),
        ) {
            Ok(()) => Ok(()),
            Err(status) => Err((status, receipt)),
        }
    }

    fn initialize_import_window_content(
        &mut self,
        request: BootImportWindowWriteRequest<'_>,
    ) -> Result<BootTransportContentReceipt, KernelStatus> {
        self.initialize_transport(request)
    }

    fn seal_import_window(
        &mut self,
        request: BootImportWindowSealRequest,
    ) -> Result<BootImportWindowSealReceipt, KernelStatus> {
        let mut wire = self.base_request(
            ResidentGatewayOperation::Seal,
            ResidentGatewayPageKind::Transport,
        );
        wire.binding_digest = request.binding_digest();
        wire.page_count = request.page_count();
        wire.transfer_digest = request.transfer_digest();
        let response = self.exchange_request(wire)?;
        self.import_or_quarantine(BootImportWindowSealReceipt::from_hivebase(
            request.binding_digest(),
            request.page_count(),
            request.transfer_digest(),
            response.seal_epoch,
        ))
    }
}

fn normalized_request(mut response: BootResidentGatewayParts) -> BootResidentGatewayParts {
    response.owner = ResidentGatewayOwner::SoS;
    response.status = ResidentGatewayStatus::Request;
    response.correlation_digest = [0; 32];
    response.gpa = 0;
    response.seal_epoch = 0;
    response.failure_reason = 0;
    response.content_digest = [0; 32];
    response.receipt_digest = [0; 32];
    response.resource_workspace = 0;
    response
}

fn same_logical_request(
    mut left: BootResidentGatewayParts,
    mut right: BootResidentGatewayParts,
) -> bool {
    left.operation_id = 0;
    right.operation_id = 0;
    left == right
}

fn authenticated_rejection_allows_next(
    rejected: BootResidentGatewayParts,
    next: BootResidentGatewayParts,
) -> bool {
    if rejected.boot_generation != next.boot_generation
        || rejected.source_lease_epoch != next.source_lease_epoch
    {
        return false;
    }
    match (rejected.operation, next.operation) {
        (ResidentGatewayOperation::Acquire, ResidentGatewayOperation::Acquire) => true,
        (
            ResidentGatewayOperation::Initialize,
            ResidentGatewayOperation::Initialize | ResidentGatewayOperation::AbortAcquire,
        ) => same_resident_operation_scope(rejected, next),
        (ResidentGatewayOperation::Seal, ResidentGatewayOperation::Scrub) => {
            next.page_kind == ResidentGatewayPageKind::Transport
                && rejected.binding_digest == next.binding_digest
        }
        _ => false,
    }
}

fn same_resident_operation_scope(
    left: BootResidentGatewayParts,
    right: BootResidentGatewayParts,
) -> bool {
    left.target_operation == right.target_operation
        && left.page_kind == right.page_kind
        && left.workspace == right.workspace
        && left.resident_slot == right.resident_slot
        && left.resident_generation == right.resident_generation
        && left.root_index == right.root_index
        && left.mapping_index == right.mapping_index
        && left.page_index == right.page_index
        && left.address_space_slot == right.address_space_slot
        && left.address_space_generation == right.address_space_generation
        && left.binding_digest == right.binding_digest
        && (right.operation != ResidentGatewayOperation::Initialize
            || right.page_kind != ResidentGatewayPageKind::Transport
            || (left.source_bytes == right.source_bytes && left.byte_offset == right.byte_offset))
}

fn set_semantic_page_identity(
    request: &mut BootResidentGatewayParts,
    identity: BootResidentPageIdentity,
    page: vm::ResidentPageId,
) {
    request.resident_slot = page.slot_for_authority();
    request.resident_generation = page.generation_for_authority();
    request.root_index = identity.root_index();
    request.mapping_index = identity.mapping_index();
    request.page_index = identity.page_index();
}

fn set_transport_page_identity(
    request: &mut BootResidentGatewayParts,
    identity: BootTransportPageIdentity,
    page: vm::ResidentPageId,
) {
    request.resident_slot = page.slot_for_authority();
    request.resident_generation = page.generation_for_authority();
    request.page_index = identity.page_index();
    request.address_space_slot = identity.address_space().slot;
    request.address_space_generation = identity.address_space().generation;
    request.binding_digest = identity.binding_digest();
}

fn set_release_identity(
    request: &mut BootResidentGatewayParts,
    page: vm::ResidentPageId,
    identity: CorrelationIdentity,
) {
    request.resident_slot = page.slot_for_authority();
    request.resident_generation = page.generation_for_authority();
    match identity {
        CorrelationIdentity::Semantic {
            workspace,
            root_index,
            mapping_index,
            page_index,
        } => {
            request.workspace = workspace;
            request.root_index = root_index;
            request.mapping_index = mapping_index;
            request.page_index = page_index;
        }
        CorrelationIdentity::Transport {
            address_space_slot,
            address_space_generation,
            page_index,
            binding_digest,
            ..
        } => {
            request.address_space_slot = address_space_slot;
            request.address_space_generation = address_space_generation;
            request.page_index = page_index;
            request.binding_digest = binding_digest;
        }
        CorrelationIdentity::Empty => {}
    }
}

fn identity_matches(left: CorrelationIdentity, right: CorrelationIdentity) -> bool {
    left == right
}

fn release_identity_matches(
    journaled: CorrelationIdentity,
    expected: ExpectedReleaseIdentity,
    generation: BootGenerationId,
    source_lease_epoch: u64,
) -> bool {
    match (journaled, expected) {
        (CorrelationIdentity::Semantic { .. }, ExpectedReleaseIdentity::Journaled)
        | (CorrelationIdentity::Transport { .. }, ExpectedReleaseIdentity::Journaled) => true,
        (
            CorrelationIdentity::Semantic {
                workspace,
                root_index,
                mapping_index,
                page_index,
            },
            ExpectedReleaseIdentity::Semantic {
                identity,
                workspace: expected_workspace,
            },
        ) => {
            identity.generation() == generation
                && identity.source_lease_epoch() == source_lease_epoch
                && workspace == expected_workspace.raw()
                && root_index == identity.root_index()
                && mapping_index == identity.mapping_index()
                && page_index == identity.page_index()
        }
        (
            CorrelationIdentity::Transport {
                address_space_slot,
                address_space_generation,
                page_index,
                binding_digest,
                ..
            },
            ExpectedReleaseIdentity::Transport(identity),
        ) => {
            identity.generation() == generation
                && identity.source_lease_epoch() == source_lease_epoch
                && address_space_slot == identity.address_space().slot
                && address_space_generation == identity.address_space().generation
                && page_index == identity.page_index()
                && binding_digest == identity.binding_digest()
        }
        _ => false,
    }
}

const _: () = {
    assert!(BOOT_PRIVATE_RESIDENT_PAGE_SLOTS == crate::fault::PRODUCTION_RESIDENT_PAGES);
};

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use shared::boot_private_handoff::BOOT_PRIVATE_RESIDENT_ARENA_BASE;
    use shared::boot_resident_gateway::boot_resident_gateway_success_receipt_digest;

    #[derive(Clone)]
    struct FixtureTransport {
        operations: [Option<ResidentGatewayOperation>; 8],
        page_kinds: [Option<ResidentGatewayPageKind>; 8],
        operation_ids: [u64; 8],
        operation_count: usize,
        corrupt_correlation: bool,
        reject_status: Option<ResidentGatewayStatus>,
        transport_status: Option<KernelStatus>,
        workspace_identity: WorkspaceResourceIdentity,
    }

    impl FixtureTransport {
        fn new() -> Self {
            Self {
                operations: [None; 8],
                page_kinds: [None; 8],
                operation_ids: [0; 8],
                operation_count: 0,
                corrupt_correlation: false,
                reject_status: None,
                transport_status: None,
                workspace_identity: WorkspaceResourceIdentity::new(0, 7).unwrap(),
            }
        }
    }

    impl BootResidentExchangeTransport for FixtureTransport {
        fn publish_scratch(
            &mut self,
            _page: &[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
        ) -> Result<(), KernelStatus> {
            Ok(())
        }

        fn exchange_in_place(
            &mut self,
            page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
        ) -> Result<(), BootResidentTransportFailure> {
            let request = BootResidentGatewayPage::parse_digest_verified(page)
                .map_err(|_| BootResidentTransportFailure::Fatal(KernelStatus::InvalidDescriptor))?
                .page();
            self.operations[self.operation_count] = Some(request.parts().operation);
            self.page_kinds[self.operation_count] = Some(request.parts().page_kind);
            self.operation_ids[self.operation_count] = request.parts().operation_id;
            self.operation_count += 1;
            if let Some(status) = self.transport_status {
                return Err(if status == KernelStatus::WouldBlock {
                    BootResidentTransportFailure::Uncertain
                } else {
                    BootResidentTransportFailure::Fatal(status)
                });
            }

            let mut response = request.parts();
            response.owner = ResidentGatewayOwner::HiveBase;
            response.status = self.reject_status.unwrap_or(ResidentGatewayStatus::Success);
            response.correlation_digest = if self.corrupt_correlation {
                [0xCC; 32]
            } else {
                request.message_digest()
            };
            if response.status != ResidentGatewayStatus::Success {
                response.failure_reason = 1;
                return BootResidentGatewayPage::new(response)
                    .map_err(|_| {
                        BootResidentTransportFailure::Fatal(KernelStatus::InvalidDescriptor)
                    })?
                    .encode_into(page)
                    .map_err(|_| {
                        BootResidentTransportFailure::Fatal(KernelStatus::InvalidDescriptor)
                    });
            }
            match response.operation {
                ResidentGatewayOperation::Acquire => {
                    response.gpa = BOOT_PRIVATE_RESIDENT_ARENA_BASE
                        + u64::from(response.resident_slot) * vm::PAGE_SIZE;
                    if response.page_kind == ResidentGatewayPageKind::Semantic {
                        response.resource_workspace = self.workspace_identity.packed();
                    }
                }
                ResidentGatewayOperation::Initialize => {
                    response.content_digest = [0xA5; 32];
                    if matches!(
                        response.content_policy,
                        ResidentGatewayContentPolicy::CopySealed
                            | ResidentGatewayContentPolicy::ImportBytes
                    ) {
                        response.seal_epoch = response.operation_id;
                    }
                }
                ResidentGatewayOperation::Seal => {
                    response.seal_epoch = response.operation_id;
                }
                ResidentGatewayOperation::Scrub | ResidentGatewayOperation::AbortAcquire => {}
            }
            response.receipt_digest = [1; 32];
            response.receipt_digest = boot_resident_gateway_success_receipt_digest(response)
                .ok_or(BootResidentTransportFailure::Fatal(
                    KernelStatus::InvalidDescriptor,
                ))?
                .bytes();
            BootResidentGatewayPage::new(response)
                .map_err(|_| BootResidentTransportFailure::Fatal(KernelStatus::InvalidDescriptor))?
                .encode_into(page)
                .map_err(|_| BootResidentTransportFailure::Fatal(KernelStatus::InvalidDescriptor))
        }
    }

    fn semantic_identity(generation: u32) -> (BootResidentPageIdentity, vm::ResidentPageId) {
        semantic_identity_at(0, generation, 2)
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn semantic_acquires_bind_one_authenticated_physical_workspace() {
        let mut adapter = BootResidentGatewayAdapter::<FixtureTransport, 3>::for_test(
            FixtureTransport::new(),
            BootGenerationId::new(3).unwrap(),
            9,
        );
        assert_eq!(
            adapter.workspace_memory_identity(BootGenerationId::new(3).unwrap()),
            Err(KernelStatus::WrongState)
        );
        let workspace = WorkspaceId::new(4).unwrap();
        let expected = adapter.transport.workspace_identity;
        for slot in 0..2 {
            let (identity, page) = semantic_identity_at(slot, 1, slot);
            adapter.acquire_semantic(identity, page, workspace).unwrap();
            assert_eq!(
                adapter.workspace_memory_identity(BootGenerationId::new(3).unwrap()),
                Ok(expected)
            );
        }
        // A correctly encoded/correlated reply from a different resource generation must not
        // create a local backing record or replace the previously fixed identity.
        adapter.transport.workspace_identity = WorkspaceResourceIdentity::new(0, 8).unwrap();
        let (identity, page) = semantic_identity_at(2, 1, 2);
        assert!(matches!(
            adapter.acquire_semantic(identity, page, workspace),
            Err(KernelStatus::ProviderDead)
        ));
        assert_eq!(adapter.hivebase_workspace, Some(expected));
        assert_eq!(adapter.records[2], CorrelationRecord::EMPTY);
        assert_eq!(
            adapter.workspace_memory_identity(BootGenerationId::new(3).unwrap()),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(adapter.transport.operation_count, 3);
    }

    fn semantic_identity_at(
        slot: u32,
        resident_generation: u32,
        page_index: u32,
    ) -> (BootResidentPageIdentity, vm::ResidentPageId) {
        let boot_generation = BootGenerationId::new(3).unwrap();
        (
            BootResidentPageIdentity::new(boot_generation, 9, 0, 1, page_index).unwrap(),
            vm::ResidentPageId::new(slot, resident_generation).unwrap(),
        )
    }

    #[test]
    fn cleanup_translation_uses_abort_before_content_and_scrub_after_content() {
        let generation = BootGenerationId::new(3).unwrap();
        let mut adapter = BootResidentGatewayAdapter::<FixtureTransport, 1>::for_test(
            FixtureTransport::new(),
            generation,
            9,
        );
        let workspace = WorkspaceId::new(4).unwrap();

        let (identity, first_page) = semantic_identity(1);
        let first = adapter
            .acquire_semantic(identity, first_page, workspace)
            .unwrap();
        assert_eq!(first.operation(), 1);
        adapter
            .release_page(
                first_page,
                first.operation(),
                ResidentGatewayOperation::AbortAcquire,
                ExpectedReleaseIdentity::Semantic {
                    identity,
                    workspace,
                },
            )
            .unwrap();

        let (identity, second_page) = semantic_identity(2);
        let second = adapter
            .acquire_semantic(identity, second_page, workspace)
            .unwrap();
        assert_eq!(second.operation(), 3);
        adapter.records[0].phase = CorrelationPhase::ContentLive;
        adapter
            .release_page(
                second_page,
                second.operation(),
                ResidentGatewayOperation::Scrub,
                ExpectedReleaseIdentity::Journaled,
            )
            .unwrap();

        assert_eq!(
            &adapter.transport.operations[..4],
            &[
                Some(ResidentGatewayOperation::Acquire),
                Some(ResidentGatewayOperation::AbortAcquire),
                Some(ResidentGatewayOperation::Acquire),
                Some(ResidentGatewayOperation::Scrub),
            ]
        );
        assert_eq!(adapter.records[0].phase, CorrelationPhase::TerminalScrub);
    }

    #[test]
    fn journaled_cleanup_aborts_backing_live_and_replays_exact_terminal() {
        let generation = BootGenerationId::new(3).unwrap();
        let mut adapter = BootResidentGatewayAdapter::<FixtureTransport, 1>::for_test(
            FixtureTransport::new(),
            generation,
            9,
        );
        let (identity, page) = semantic_identity(1);
        let backing = adapter
            .acquire_semantic(identity, page, WorkspaceId::new(4).unwrap())
            .unwrap();
        let request = ResidentScrubRequest::new(page, backing.operation()).unwrap();

        let completion = adapter.scrub_backing(request).unwrap();
        assert_eq!(completion.page(), page);
        assert_eq!(completion.backing_operation(), backing.operation());
        assert_eq!(
            adapter.records[0].phase,
            CorrelationPhase::TerminalAbortAcquire
        );
        assert_eq!(
            &adapter.transport.operations[..2],
            &[
                Some(ResidentGatewayOperation::Acquire),
                Some(ResidentGatewayOperation::AbortAcquire),
            ]
        );

        let replay = adapter.scrub_backing(request).unwrap();
        assert_eq!(replay.page(), page);
        assert_eq!(adapter.transport.operation_count, 2);
        let stale = ResidentScrubRequest::new(
            vm::ResidentPageId::new(
                page.slot_for_authority(),
                page.generation_for_authority() + 1,
            )
            .unwrap(),
            backing.operation(),
        )
        .unwrap();
        assert_eq!(adapter.scrub_backing(stale), Err(KernelStatus::StalePermit));
        assert_eq!(adapter.transport.operation_count, 2);
    }

    #[test]
    fn journaled_cleanup_after_initialize_rejection_keeps_exact_abort_correlation() {
        let generation = BootGenerationId::new(3).unwrap();
        let mut adapter = BootResidentGatewayAdapter::<FixtureTransport, 1>::for_test(
            FixtureTransport::new(),
            generation,
            9,
        );
        let workspace = WorkspaceId::new(4).unwrap();
        let (identity, page) = semantic_identity(1);
        let backing = adapter.acquire_semantic(identity, page, workspace).unwrap();
        let mut initialize = adapter.base_request(
            ResidentGatewayOperation::Initialize,
            ResidentGatewayPageKind::Semantic,
        );
        initialize.target_operation = backing.operation();
        initialize.workspace = workspace.raw();
        initialize.content_policy = ResidentGatewayContentPolicy::ZeroPrivate;
        initialize.object_generation = 1;
        set_semantic_page_identity(&mut initialize, identity, page);
        adapter.transport.reject_status = Some(ResidentGatewayStatus::WrongState);
        assert_eq!(
            adapter.exchange_request(initialize),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(adapter.records[0].phase, CorrelationPhase::BackingLive);

        adapter.transport.reject_status = None;
        let request = ResidentScrubRequest::new(page, backing.operation()).unwrap();
        assert_eq!(adapter.scrub_backing(request).unwrap().page(), page);
        assert_eq!(
            &adapter.transport.operations[..3],
            &[
                Some(ResidentGatewayOperation::Acquire),
                Some(ResidentGatewayOperation::Initialize),
                Some(ResidentGatewayOperation::AbortAcquire),
            ]
        );
        assert_eq!(&adapter.transport.operation_ids[..3], &[1, 2, 3]);
        assert_eq!(
            adapter.records[0].phase,
            CorrelationPhase::TerminalAbortAcquire
        );
    }

    #[test]
    fn journaled_abort_uncertainty_retries_same_operation() {
        let generation = BootGenerationId::new(3).unwrap();
        let mut adapter = BootResidentGatewayAdapter::<FixtureTransport, 1>::for_test(
            FixtureTransport::new(),
            generation,
            9,
        );
        let (identity, page) = semantic_identity(1);
        let backing = adapter
            .acquire_semantic(identity, page, WorkspaceId::new(4).unwrap())
            .unwrap();
        let request = ResidentScrubRequest::new(page, backing.operation()).unwrap();
        adapter.transport.transport_status = Some(KernelStatus::WouldBlock);
        assert!(matches!(
            adapter.scrub_backing(request),
            Ok(BootResidentScrubOutcome::Retry(_))
        ));
        assert_eq!(adapter.records[0].phase, CorrelationPhase::BackingLive);
        assert!(matches!(
            adapter.request_slot,
            RequestSlot::PendingUncertain(pending) if pending.operation_id == 2
        ));
        adapter.transport.transport_status = None;
        assert_eq!(adapter.scrub_backing(request).unwrap().page(), page);
        assert_eq!(&adapter.transport.operation_ids[..3], &[1, 2, 2]);
        assert_eq!(
            adapter.records[0].phase,
            CorrelationPhase::TerminalAbortAcquire
        );
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn transport_backing_live_uses_transport_abort_from_journaled_cleanup() {
        let generation = BootGenerationId::new(3).unwrap();
        let mut adapter = BootResidentGatewayAdapter::<FixtureTransport, 1>::for_test(
            FixtureTransport::new(),
            generation,
            9,
        );
        let identity = BootTransportPageIdentity::new(
            generation,
            9,
            crate::lifecycle::AddressSpaceId::new(1, 1).unwrap(),
            0,
            [0xA5; 32],
        )
        .unwrap();
        let page = vm::ResidentPageId::new(0, 1).unwrap();
        let mut acquire = adapter.base_request(
            ResidentGatewayOperation::Acquire,
            ResidentGatewayPageKind::Transport,
        );
        set_transport_page_identity(&mut acquire, identity, page);
        acquire.source_bytes = 4096;
        let response = adapter.exchange_request(acquire).unwrap();
        adapter
            .publish_acquire(
                page,
                response.operation_id,
                CorrelationIdentity::Transport {
                    address_space_slot: identity.address_space().slot,
                    address_space_generation: identity.address_space().generation,
                    page_index: identity.page_index(),
                    source_bytes: 4096,
                    byte_offset: 0,
                    binding_digest: identity.binding_digest(),
                },
            )
            .unwrap();

        let cleanup = ResidentScrubRequest::new(page, response.operation_id).unwrap();
        assert_eq!(adapter.scrub_backing(cleanup).unwrap().page(), page);
        assert_eq!(
            adapter.records[0].phase,
            CorrelationPhase::TerminalAbortAcquire
        );
        assert_eq!(
            &adapter.transport.operations[..2],
            &[
                Some(ResidentGatewayOperation::Acquire),
                Some(ResidentGatewayOperation::AbortAcquire),
            ]
        );
        assert_eq!(
            adapter.transport.page_kinds[1],
            Some(ResidentGatewayPageKind::Transport)
        );
    }

    #[test]
    fn malformed_authenticated_response_fails_without_publishing_local_state() {
        let generation = BootGenerationId::new(3).unwrap();
        let mut transport = FixtureTransport::new();
        transport.corrupt_correlation = true;
        let mut adapter =
            BootResidentGatewayAdapter::<FixtureTransport, 1>::for_test(transport, generation, 9);
        let (identity, page) = semantic_identity(1);
        assert!(matches!(
            adapter.acquire_semantic(identity, page, WorkspaceId::new(4).unwrap()),
            Err(KernelStatus::ProviderDead)
        ));
        assert_eq!(adapter.records[0], CorrelationRecord::EMPTY);
        assert!(adapter.quarantined);
        #[cfg(feature = "c4-memory-import")]
        assert_eq!(adapter.hivebase_workspace, None);
    }

    #[test]
    fn authenticated_initialize_rejection_allows_exact_abort_with_higher_operation() {
        let generation = BootGenerationId::new(3).unwrap();
        let mut adapter = BootResidentGatewayAdapter::<FixtureTransport, 1>::for_test(
            FixtureTransport::new(),
            generation,
            9,
        );
        let workspace = WorkspaceId::new(4).unwrap();
        let (identity, page) = semantic_identity(1);
        let backing = adapter.acquire_semantic(identity, page, workspace).unwrap();

        let mut initialize = adapter.base_request(
            ResidentGatewayOperation::Initialize,
            ResidentGatewayPageKind::Semantic,
        );
        initialize.target_operation = backing.operation();
        initialize.workspace = workspace.raw();
        initialize.content_policy = ResidentGatewayContentPolicy::ZeroPrivate;
        initialize.object_generation = 1;
        set_semantic_page_identity(&mut initialize, identity, page);
        adapter.transport.reject_status = Some(ResidentGatewayStatus::WrongState);
        assert_eq!(
            adapter.exchange_request(initialize),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(adapter.records[0].phase, CorrelationPhase::BackingLive);

        adapter.transport.reject_status = None;
        assert!(adapter.abort_acquired_backing(backing).is_ok());
        assert_eq!(
            &adapter.transport.operations[..3],
            &[
                Some(ResidentGatewayOperation::Acquire),
                Some(ResidentGatewayOperation::Initialize),
                Some(ResidentGatewayOperation::AbortAcquire),
            ]
        );
        assert_eq!(&adapter.transport.operation_ids[..3], &[1, 2, 3]);
        assert_eq!(
            adapter.records[0].phase,
            CorrelationPhase::TerminalAbortAcquire
        );
        assert_eq!(adapter.request_slot, RequestSlot::Empty);
    }

    #[test]
    fn abort_replay_is_local_and_rejects_cross_kind_or_stale_identity() {
        let generation = BootGenerationId::new(3).unwrap();
        let mut adapter = BootResidentGatewayAdapter::<FixtureTransport, 1>::for_test(
            FixtureTransport::new(),
            generation,
            9,
        );
        let workspace = WorkspaceId::new(4).unwrap();
        let hivebase_workspace = WorkspaceResourceIdentity::new(0, 7).unwrap();
        let (identity, page) = semantic_identity(1);
        let receipt = adapter.acquire_semantic(identity, page, workspace).unwrap();
        let operation = receipt.operation();
        let replay = BootResidentBackingReceipt::from_hivebase(
            identity,
            page,
            workspace,
            hivebase_workspace,
            BOOT_PRIVATE_RESIDENT_ARENA_BASE,
            operation,
        )
        .unwrap();
        let wrong_workspace = BootResidentBackingReceipt::from_hivebase(
            identity,
            page,
            WorkspaceId::new(5).unwrap(),
            hivebase_workspace,
            BOOT_PRIVATE_RESIDENT_ARENA_BASE,
            operation,
        )
        .unwrap();

        assert_eq!(
            adapter.release_page(
                page,
                operation,
                ResidentGatewayOperation::Scrub,
                ExpectedReleaseIdentity::Journaled,
            ),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(adapter.transport.operation_count, 1);
        assert!(matches!(
            adapter.abort_acquired_backing(wrong_workspace),
            Err((KernelStatus::StalePermit, _))
        ));
        assert_eq!(adapter.transport.operation_count, 1);
        assert!(adapter.abort_acquired_backing(receipt).is_ok());
        assert_eq!(adapter.transport.operation_count, 2);
        assert_eq!(
            adapter.records[0].phase,
            CorrelationPhase::TerminalAbortAcquire
        );
        assert!(adapter.abort_acquired_backing(replay).is_ok());
        assert_eq!(adapter.transport.operation_count, 2);

        let stale_identity =
            BootResidentPageIdentity::new(generation, 9, 0, 1, identity.page_index() + 1).unwrap();
        assert_eq!(
            adapter.release_page(
                page,
                operation,
                ResidentGatewayOperation::AbortAcquire,
                ExpectedReleaseIdentity::Semantic {
                    identity: stale_identity,
                    workspace,
                },
            ),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            adapter.release_page(
                page,
                operation,
                ResidentGatewayOperation::Scrub,
                ExpectedReleaseIdentity::Journaled,
            ),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(
            adapter.release_page(
                vm::ResidentPageId::new(0, 2).unwrap(),
                operation,
                ResidentGatewayOperation::AbortAcquire,
                ExpectedReleaseIdentity::Semantic {
                    identity,
                    workspace,
                },
            ),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            adapter.release_page(
                page,
                operation + 1,
                ResidentGatewayOperation::AbortAcquire,
                ExpectedReleaseIdentity::Semantic {
                    identity,
                    workspace,
                },
            ),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(adapter.transport.operation_count, 2);
    }

    #[test]
    fn scrub_receipt_loss_replays_exact_terminal_without_transport() {
        let generation = BootGenerationId::new(3).unwrap();
        let mut adapter = BootResidentGatewayAdapter::<FixtureTransport, 1>::for_test(
            FixtureTransport::new(),
            generation,
            9,
        );
        let (identity, page) = semantic_identity(1);
        let workspace = WorkspaceId::new(4).unwrap();
        let backing = adapter.acquire_semantic(identity, page, workspace).unwrap();
        let backing_operation = backing.operation();
        adapter.records[0].phase = CorrelationPhase::ContentLive;
        let request = ResidentScrubRequest::new(page, backing_operation).unwrap();

        assert_eq!(
            adapter.release_page(
                page,
                backing_operation,
                ResidentGatewayOperation::AbortAcquire,
                ExpectedReleaseIdentity::Semantic {
                    identity,
                    workspace,
                },
            ),
            Err(KernelStatus::WrongState)
        );
        let lost = adapter.scrub_backing(request).unwrap();
        assert_eq!(adapter.transport.operation_count, 2);
        drop(lost);

        let replay = adapter.scrub_backing(request).unwrap();
        assert_eq!(replay.page(), page);
        assert_eq!(replay.backing_operation(), backing_operation);
        assert_eq!(adapter.transport.operation_count, 2);
        assert_eq!(adapter.records[0].phase, CorrelationPhase::TerminalScrub);
    }

    #[test]
    fn scrub_transport_uncertainty_returns_exact_retry_then_completes() {
        let generation = BootGenerationId::new(3).unwrap();
        let transport = FixtureTransport::new();
        let mut adapter =
            BootResidentGatewayAdapter::<FixtureTransport, 1>::for_test(transport, generation, 9);
        let (identity, page) = semantic_identity(1);
        let workspace = WorkspaceId::new(4).unwrap();
        let backing = adapter.acquire_semantic(identity, page, workspace).unwrap();
        let request = ResidentScrubRequest::new(page, backing.operation()).unwrap();
        adapter.records[0].phase = CorrelationPhase::ContentLive;
        adapter.transport.transport_status = Some(KernelStatus::WouldBlock);

        let retry = adapter.scrub_backing(request).unwrap();
        assert_eq!(
            retry,
            BootResidentScrubOutcome::Retry(
                crate::boot_materializer::BootResidentScrubRetry::from_uncertain_transport(request,),
            )
        );
        assert_eq!(adapter.records[0].phase, CorrelationPhase::ContentLive);
        assert_eq!(adapter.transport.operation_count, 2);
        assert!(matches!(
            adapter.request_slot,
            RequestSlot::PendingUncertain(pending) if pending.operation_id == 2
        ));

        adapter.transport.transport_status = None;
        let complete = adapter.scrub_backing(request).unwrap();
        assert_eq!(complete.page(), page);
        assert_eq!(complete.backing_operation(), backing.operation());
        assert_eq!(adapter.records[0].phase, CorrelationPhase::TerminalScrub);
        assert_eq!(&adapter.transport.operation_ids[..3], &[1, 2, 2]);
        let replay = adapter.scrub_backing(request).unwrap();
        assert_eq!(replay.page(), page);
        assert_eq!(adapter.transport.operation_count, 3);
    }

    #[test]
    fn completed_first_page_is_recoverable_while_second_page_cleanup_is_pending() {
        let generation = BootGenerationId::new(3).unwrap();
        let mut adapter = BootResidentGatewayAdapter::<FixtureTransport, 2>::for_test(
            FixtureTransport::new(),
            generation,
            9,
        );
        let workspace = WorkspaceId::new(4).unwrap();
        let (first_identity, first_page) = semantic_identity_at(0, 1, 2);
        let first_backing = adapter
            .acquire_semantic(first_identity, first_page, workspace)
            .unwrap();
        let first_operation = first_backing.operation();
        adapter.records[0].phase = CorrelationPhase::ContentLive;
        let first_scrub = ResidentScrubRequest::new(first_page, first_operation).unwrap();
        drop(adapter.scrub_backing(first_scrub).unwrap());

        let (second_identity, second_page) = semantic_identity_at(1, 1, 3);
        let second_backing = adapter
            .acquire_semantic(second_identity, second_page, workspace)
            .unwrap();
        let second_operation = second_backing.operation();
        adapter.records[1].phase = CorrelationPhase::ContentLive;
        let second_scrub = ResidentScrubRequest::new(second_page, second_operation).unwrap();
        adapter.transport.reject_status = Some(ResidentGatewayStatus::WrongState);
        assert_eq!(
            adapter.scrub_backing(second_scrub),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(adapter.transport.operation_count, 4);

        let recovered_first = adapter.scrub_backing(first_scrub).unwrap();
        assert_eq!(recovered_first.page(), first_page);
        assert_eq!(recovered_first.backing_operation(), first_operation);
        assert_eq!(adapter.transport.operation_count, 4);

        adapter.transport.reject_status = None;
        assert_eq!(
            adapter.scrub_backing(second_scrub),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(adapter.transport.operation_count, 4);
    }

    #[test]
    fn seal_rejection_replays_locally_and_rejects_binding_content_drift() {
        let generation = BootGenerationId::new(3).unwrap();
        let mut transport = FixtureTransport::new();
        transport.reject_status = Some(ResidentGatewayStatus::WrongState);
        let mut adapter =
            BootResidentGatewayAdapter::<FixtureTransport, 1>::for_test(transport, generation, 9);
        let mut request = adapter.base_request(
            ResidentGatewayOperation::Seal,
            ResidentGatewayPageKind::Transport,
        );
        request.binding_digest = [0x44; 32];
        request.page_count = 1;
        request.transfer_digest = [0x55; 32];

        assert_eq!(
            adapter.exchange_request(request),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(
            adapter.exchange_request(request),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(&adapter.transport.operation_ids[..1], &[1]);
        assert_eq!(adapter.next_operation, 2);
        assert!(!adapter.quarantined);

        let mut later = request;
        later.binding_digest = [0x45; 32];
        assert_eq!(
            adapter.exchange_request(later),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(adapter.transport.operation_count, 1);
        assert_eq!(adapter.next_operation, 2);
        assert!(matches!(
            adapter.request_slot,
            RequestSlot::AuthenticatedRejected {
                request: rejected,
                status: KernelStatus::WrongState,
            } if rejected.operation_id == 1 && same_logical_request(rejected, request)
        ));

        let mut transfer_drift = request;
        transfer_drift.transfer_digest = [0x56; 32];
        assert_eq!(
            adapter.exchange_request(transfer_drift),
            Err(KernelStatus::WrongState)
        );
        let mut count_drift = request;
        count_drift.page_count = 2;
        assert_eq!(
            adapter.exchange_request(count_drift),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(adapter.transport.operation_count, 1);
        assert_eq!(adapter.next_operation, 2);
    }

    #[test]
    fn seal_rejection_only_allows_same_binding_transport_scrub_cleanup() {
        let generation = BootGenerationId::new(3).unwrap();
        let adapter = BootResidentGatewayAdapter::<FixtureTransport, 1>::for_test(
            FixtureTransport::new(),
            generation,
            9,
        );
        let mut seal = adapter.base_request(
            ResidentGatewayOperation::Seal,
            ResidentGatewayPageKind::Transport,
        );
        seal.binding_digest = [0x91; 32];
        seal.page_count = 1;
        seal.transfer_digest = [0x92; 32];
        let mut scrub = adapter.base_request(
            ResidentGatewayOperation::Scrub,
            ResidentGatewayPageKind::Transport,
        );
        scrub.target_operation = 41;
        scrub.resident_generation = 1;
        scrub.address_space_generation = 1;
        scrub.binding_digest = seal.binding_digest;

        assert!(authenticated_rejection_allows_next(seal, scrub));
        let mut wrong_binding = scrub;
        wrong_binding.binding_digest = [0x93; 32];
        assert!(!authenticated_rejection_allows_next(seal, wrong_binding));
        let mut semantic = scrub;
        semantic.page_kind = ResidentGatewayPageKind::Semantic;
        assert!(!authenticated_rejection_allows_next(seal, semantic));
        let mut corrected_seal = seal;
        corrected_seal.transfer_digest = [0x94; 32];
        assert!(!authenticated_rejection_allows_next(seal, corrected_seal));
    }

    #[test]
    fn corrected_initialize_requires_the_same_backing_and_identity() {
        let generation = BootGenerationId::new(3).unwrap();
        let mut transport = FixtureTransport::new();
        transport.reject_status = Some(ResidentGatewayStatus::WrongState);
        let mut adapter =
            BootResidentGatewayAdapter::<FixtureTransport, 1>::for_test(transport, generation, 9);
        let workspace = WorkspaceId::new(4).unwrap();
        let (identity, page) = semantic_identity(1);
        let mut initialize = adapter.base_request(
            ResidentGatewayOperation::Initialize,
            ResidentGatewayPageKind::Semantic,
        );
        initialize.target_operation = 41;
        initialize.workspace = workspace.raw();
        initialize.content_policy = ResidentGatewayContentPolicy::ZeroPrivate;
        initialize.object_generation = 1;
        set_semantic_page_identity(&mut initialize, identity, page);
        assert_eq!(
            adapter.exchange_request(initialize),
            Err(KernelStatus::WrongState)
        );

        let mut wrong_backing = initialize;
        wrong_backing.target_operation = 42;
        assert_eq!(
            adapter.exchange_request(wrong_backing),
            Err(KernelStatus::WrongState)
        );
        let mut wrong_identity = initialize;
        wrong_identity.page_index += 1;
        assert_eq!(
            adapter.exchange_request(wrong_identity),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(adapter.transport.operation_count, 1);
        assert_eq!(adapter.next_operation, 2);

        let mut corrected = initialize;
        corrected.object_page_index = 1;
        adapter.transport.reject_status = None;
        let response = adapter.exchange_request(corrected).unwrap();
        assert_eq!(response.operation_id, 2);
        assert_eq!(&adapter.transport.operation_ids[..2], &[1, 2]);
        assert_eq!(adapter.request_slot, RequestSlot::Empty);
    }

    #[test]
    fn authenticated_conflict_quarantines_the_session() {
        let generation = BootGenerationId::new(3).unwrap();
        let mut transport = FixtureTransport::new();
        transport.reject_status = Some(ResidentGatewayStatus::Conflict);
        let mut adapter =
            BootResidentGatewayAdapter::<FixtureTransport, 1>::for_test(transport, generation, 9);
        let mut request = adapter.base_request(
            ResidentGatewayOperation::Seal,
            ResidentGatewayPageKind::Transport,
        );
        request.binding_digest = [0x84; 32];
        request.page_count = 1;
        request.transfer_digest = [0x85; 32];

        assert_eq!(
            adapter.exchange_request(request),
            Err(KernelStatus::ProviderDead)
        );
        assert!(adapter.quarantined);
        assert_eq!(adapter.transport.operation_count, 1);
        assert_eq!(
            adapter.exchange_request(request),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(adapter.transport.operation_count, 1);
    }

    #[test]
    fn transport_uncertainty_keeps_the_exact_pending_request() {
        let generation = BootGenerationId::new(3).unwrap();
        let mut transport = FixtureTransport::new();
        transport.transport_status = Some(KernelStatus::WouldBlock);
        let mut adapter =
            BootResidentGatewayAdapter::<FixtureTransport, 1>::for_test(transport, generation, 9);
        let mut request = adapter.base_request(
            ResidentGatewayOperation::Seal,
            ResidentGatewayPageKind::Transport,
        );
        request.binding_digest = [0x64; 32];
        request.page_count = 1;
        request.transfer_digest = [0x65; 32];

        assert_eq!(
            adapter.exchange_request(request),
            Err(KernelStatus::WouldBlock)
        );
        assert!(matches!(
            adapter.request_slot,
            RequestSlot::PendingUncertain(pending) if pending.operation_id == 1
        ));
        assert!(!adapter.quarantined);

        let mut different = request;
        different.transfer_digest = [0x66; 32];
        assert_eq!(
            adapter.exchange_request(different),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(adapter.transport.operation_count, 1);

        adapter.transport.transport_status = None;
        let recovered = adapter.exchange_request(request).unwrap();
        assert_eq!(recovered.operation_id, 1);
        assert_eq!(&adapter.transport.operation_ids[..2], &[1, 1]);
        assert_eq!(adapter.request_slot, RequestSlot::Empty);
    }

    #[test]
    fn transport_fatal_quarantines_before_an_exact_retry_can_be_sent() {
        let generation = BootGenerationId::new(3).unwrap();
        let mut transport = FixtureTransport::new();
        transport.transport_status = Some(KernelStatus::ResourceExhausted);
        let mut adapter =
            BootResidentGatewayAdapter::<FixtureTransport, 1>::for_test(transport, generation, 9);
        let mut request = adapter.base_request(
            ResidentGatewayOperation::Seal,
            ResidentGatewayPageKind::Transport,
        );
        request.binding_digest = [0x66; 32];
        request.page_count = 1;
        request.transfer_digest = [0x67; 32];

        assert_eq!(
            adapter.exchange_request(request),
            Err(KernelStatus::ProviderDead)
        );
        assert!(adapter.quarantined);
        assert_eq!(adapter.transport.operation_count, 1);
        assert_eq!(
            adapter.exchange_request(request),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(adapter.transport.operation_count, 1);
    }

    #[test]
    fn operation_exhaustion_does_not_erase_an_uncertain_exact_retry() {
        let generation = BootGenerationId::new(3).unwrap();
        let mut transport = FixtureTransport::new();
        transport.transport_status = Some(KernelStatus::WouldBlock);
        let mut adapter =
            BootResidentGatewayAdapter::<FixtureTransport, 1>::for_test(transport, generation, 9);
        let mut request = adapter.base_request(
            ResidentGatewayOperation::Seal,
            ResidentGatewayPageKind::Transport,
        );
        request.binding_digest = [0x74; 32];
        request.page_count = 1;
        request.transfer_digest = [0x75; 32];

        assert_eq!(
            adapter.exchange_request(request),
            Err(KernelStatus::WouldBlock)
        );
        adapter.next_operation = 0;
        assert_eq!(
            adapter.exchange_request(request),
            Err(KernelStatus::WouldBlock)
        );
        assert_eq!(&adapter.transport.operation_ids[..2], &[1, 1]);

        adapter.transport.transport_status = None;
        let recovered = adapter.exchange_request(request).unwrap();
        assert_eq!(recovered.operation_id, 1);
        assert_eq!(adapter.request_slot, RequestSlot::Empty);

        let mut new_request = request;
        new_request.transfer_digest = [0x76; 32];
        assert_eq!(
            adapter.exchange_request(new_request),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(adapter.request_slot, RequestSlot::Empty);
        assert_eq!(adapter.transport.operation_count, 3);
    }
}
#[cfg(all(test, feature = "c4-memory-import"))]
#[path = "workspace_memory_gateway_tests.rs"]
pub(crate) mod workspace_memory_tests;

#[cfg(all(test, feature = "c4-memory-import"))]
#[path = "local_workspace_binding_tests.rs"]
mod local_workspace_binding_tests;


#[cfg(all(test, not(target_arch = "riscv64"), feature = "c4-memory-import"))]
mod host_workspace_exchange_hook_tests {
    use super::*;
    use std::sync::{atomic::{AtomicUsize, Ordering}, Arc};

    fn callback(counter: Arc<AtomicUsize>) -> std::boxed::Box<
        dyn FnMut(&mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES])
                -> Result<(), BootResidentTransportFailure>
            + 'static,
    > {
        std::boxed::Box::new(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }

    #[test]
    fn resident_and_workspace_protocols_cannot_use_each_others_callback() {
        let calls = Arc::new(AtomicUsize::new(0));
        with_test_resident_exchange(0x5678, callback(Arc::clone(&calls)), || {
            let mut page = [0; BOOT_RESIDENT_GATEWAY_PAGE_BYTES];
            assert_eq!(exchange_host_workspace_page(0x5678, &mut page),
                Err(BootResidentTransportFailure::Fatal(KernelStatus::ProviderDead)));
            assert_eq!(calls.load(Ordering::SeqCst), 0);
            assert_eq!(exchange_host_page(HostExchangeProtocol::Resident, 0x5678, &mut page), Ok(()));
        }).unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let mut page = [0; BOOT_RESIDENT_GATEWAY_PAGE_BYTES];
        assert_eq!(exchange_host_page(HostExchangeProtocol::Resident, 0x5678, &mut page),
            Err(BootResidentTransportFailure::Fatal(KernelStatus::ProviderDead)));
        assert_eq!(exchange_host_workspace_page(0x5678, &mut page), Err(BootResidentTransportFailure::Uncertain));
    }

    #[test]
    fn hook_is_thread_local_and_rejects_a_different_work_page() {
        let calls = Arc::new(AtomicUsize::new(0));
        let page_key = 0x1234usize;
        let calls_for_hook = Arc::clone(&calls);
        with_test_workspace_exchange(page_key, callback(calls_for_hook), || {
            let child = std::thread::spawn(move || {
                let mut page = [0u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES];
                exchange_host_workspace_page(page_key, &mut page)
            });
            let mut other_page = [0u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES];
            assert_eq!(
                exchange_host_workspace_page(page_key + 1, &mut other_page),
                Err(BootResidentTransportFailure::Fatal(KernelStatus::ProviderDead))
            );
            assert_eq!(
                child.join().unwrap(),
                Err(BootResidentTransportFailure::Uncertain)
            );
            assert_eq!(calls.load(Ordering::SeqCst), 0);
            let mut page = [0u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES];
            assert_eq!(exchange_host_workspace_page(page_key, &mut page), Ok(()));
            assert_eq!(calls.load(Ordering::SeqCst), 1);
        })
        .unwrap();
    }

    #[test]
    fn nested_registration_and_recursive_exchange_do_not_call_backend() {
        let calls = Arc::new(AtomicUsize::new(0));
        let callback_calls = Arc::clone(&calls);
        let result = with_test_workspace_exchange(
            0x2345,
            std::boxed::Box::new(move |_| {
                callback_calls.fetch_add(1, Ordering::SeqCst);
                let nested = with_test_workspace_exchange(
                    0x2345,
                    std::boxed::Box::new(|_| Ok(())),
                    || (),
                );
                assert!(matches!(nested, Err(KernelStatus::WrongState)));
                let mut page = [0u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES];
                assert_eq!(
                    exchange_host_workspace_page(0x2345, &mut page),
                    Err(BootResidentTransportFailure::Fatal(KernelStatus::ProviderDead))
                );
                Ok(())
            }),
            || {
                let nested = with_test_workspace_exchange(
                    0x2345,
                    std::boxed::Box::new(|_| Ok(())),
                    || (),
                );
                assert!(matches!(nested, Err(KernelStatus::WrongState)));
                let mut page = [0u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES];
                exchange_host_workspace_page(0x2345, &mut page)
            },
        )
        .unwrap();
        assert_eq!(result, Ok(()));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn normal_and_unwound_scopes_clear_tls_for_a_fresh_scope() {
        let calls = Arc::new(AtomicUsize::new(0));
        with_test_workspace_exchange(0x3456, callback(Arc::clone(&calls)), || ()).unwrap();
        with_test_workspace_exchange(0x3457, callback(Arc::clone(&calls)), || ()).unwrap();

        let panic_result = std::panic::catch_unwind(
            std::panic::AssertUnwindSafe(|| {
                let _ = with_test_workspace_exchange(
                    0x4567,
                    callback(Arc::clone(&calls)),
                    || panic!("exercise lexical cleanup after unwind"),
                );
            }),
        );
        assert!(panic_result.is_err());
        with_test_workspace_exchange(0x4568, callback(Arc::clone(&calls)), || ()).unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }
}
