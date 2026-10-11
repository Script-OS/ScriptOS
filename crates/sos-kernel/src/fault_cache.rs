//! Cache backing stays in the original resident arena. These private mechanical transitions
//! do not publish a Package source, writable alias, mapping, capability, borrow or refund.

use super::*;
use crate::boot_resident_gateway::{CacheResidentBackingReceipt, CacheResidentOperationReceipt};
use shared::workspace_memory_gateway::{
    MemoryMethod, MemoryOperationRequest, MemoryOperationState, WorkspaceMemoryAction,
    WorkspaceMemoryPage,
};

#[cfg(test)]
#[path = "fault_cache_tests.rs"]
mod tests;

/// Projection of a real local slot under the sole runtime gate. The adapter returns the same
/// page generation with its wire receipt; a terminal or reused slot cannot consume it later.
pub(crate) struct ReservedCachePage {
    request: MemoryOperationRequest,
    page_index: u64,
    page: vm::ResidentPageId,
}

pub(crate) struct ReservedCacheOperation {
    request: MemoryOperationRequest,
    reservation_digest: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CachePageContent {
    Empty,
    Writing { bytes: u64, digest: [u8; 32] },
    Written { bytes: u64, digest: [u8; 32] },
}

/// The original page records its immutable write intent before any transport effect. An
/// uncertain copy can retry only the same bytes; this projection cannot authorize a new body.
pub(crate) struct PreparedCacheWritePage {
    reserved: ReservedCachePage,
    backing: shared::workspace_memory_gateway::WorkspaceResidentPage,
    bytes: u64,
    digest: [u8; 32],
}

impl PreparedCacheWritePage {
    pub(crate) fn reserved(&self) -> &ReservedCachePage {
        &self.reserved
    }
    pub(crate) fn backing(&self) -> shared::workspace_memory_gateway::WorkspaceResidentPage {
        self.backing
    }
    pub(crate) fn bytes(&self) -> u64 {
        self.bytes
    }
    pub(crate) fn digest(&self) -> [u8; 32] {
        self.digest
    }
}

impl ReservedCacheOperation {
    pub(crate) fn request(&self) -> MemoryOperationRequest {
        self.request
    }
    pub(crate) fn reservation_digest(&self) -> [u8; 32] {
        self.reservation_digest
    }
}

impl ReservedCachePage {
    pub(crate) fn request(&self) -> MemoryOperationRequest {
        self.request
    }
    pub(crate) fn page_index(&self) -> u64 {
        self.page_index
    }
    pub(crate) fn page(&self) -> vm::ResidentPageId {
        self.page
    }

    #[cfg(test)]
    pub(crate) fn for_test(request: MemoryOperationRequest, page_index: u64) -> Self {
        Self {
            request,
            page_index,
            page: vm::ResidentPageId::new(0, 1).unwrap(),
        }
    }
}

impl<const ATTACHMENTS: usize> ResidentPageSlot<ATTACHMENTS> {
    fn cache_identity(&self) -> Option<(MemoryOperationRequest, u64)> {
        match self {
            Self::CacheReserved {
                request,
                page_index,
                ..
            }
            | Self::CacheBacked {
                request,
                page_index,
                ..
            }
            | Self::CacheClosed {
                request,
                page_index,
                ..
            } => Some((*request, *page_index)),
            _ => None,
        }
    }
}

impl<const PAGES: usize, const ATTACHMENTS: usize> ResidentPageAuthority<PAGES, ATTACHMENTS> {
    /// Reserve the complete canonical object before the first HS exchange. Exact replay is
    /// effect free; a different request cannot borrow the existing operation's local capacity.
    pub(crate) fn reserve_cache_pages(
        &mut self,
        request: MemoryOperationRequest,
    ) -> Result<(), KernelStatus> {
        if !matches!(request.method, MemoryMethod::CacheResident { .. }) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        WorkspaceMemoryPage::request(WorkspaceMemoryAction::Prepare, request)
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        let needed = usize::try_from(request.range.page_count)
            .map_err(|_| KernelStatus::ResourceExhausted)?;
        let mut present = 0usize;
        let mut vacant = 0usize;
        for slot in &self.pages {
            if let Some((held, _)) = slot.cache_identity() {
                if held == request {
                    if matches!(slot, ResidentPageSlot::CacheClosed { .. }) {
                        return Err(KernelStatus::AlreadyCompleted);
                    }
                    present += 1;
                } else if held.boot_generation == request.boot_generation
                    && (held.operation_id == request.operation_id || held.object == request.object)
                {
                    return Err(KernelStatus::OperationDenied);
                }
            } else if matches!(slot, ResidentPageSlot::Vacant { .. }) {
                vacant += 1;
            }
        }
        if present == needed {
            return Ok(());
        }
        if present != 0 {
            return Err(KernelStatus::WrongState);
        }
        if vacant < needed {
            return Err(KernelStatus::ResourceExhausted);
        }
        let mut page_index = 0u64;
        for slot in &mut self.pages {
            if let ResidentPageSlot::Vacant { next_generation } = *slot {
                *slot = ResidentPageSlot::CacheReserved {
                    generation: next_generation,
                    request,
                    page_index,
                };
                page_index += 1;
                if page_index == request.range.page_count {
                    break;
                }
            }
        }
        Ok(())
    }

    /// Roll back only the source owner's reservation whose HS cache operation was never sent
    /// or whose Prepare was proven absent by the original phase-aware rejection rule. The
    /// owner retains that proof before entry. No backed/closed page can use this local path;
    /// a possibly created operation requires its actual terminal and ACK.
    pub(crate) fn cancel_absent_cache_reservation(
        &mut self,
        request: MemoryOperationRequest,
    ) -> Result<(), KernelStatus> {
        let mut count = 0u64;
        for slot in &self.pages {
            if slot
                .cache_identity()
                .is_some_and(|(held, _)| held == request)
            {
                if !matches!(slot, ResidentPageSlot::CacheReserved { .. }) {
                    return Err(KernelStatus::OperationDenied);
                }
                count += 1;
            }
        }
        if count != request.range.page_count {
            return Err(KernelStatus::StaleHandle);
        }
        for slot in &mut self.pages {
            if let ResidentPageSlot::CacheReserved {
                request: held,
                generation,
                ..
            } = *slot
            {
                if held == request {
                    *slot = match generation.checked_add(1) {
                        Some(next_generation) => ResidentPageSlot::Vacant { next_generation },
                        None => ResidentPageSlot::Retired,
                    };
                }
            }
        }
        Ok(())
    }

    pub(crate) fn cache_page(
        &self,
        request: MemoryOperationRequest,
        page_index: u64,
    ) -> Result<vm::ResidentPageId, KernelStatus> {
        self.pages
            .iter()
            .enumerate()
            .find_map(|(slot, held)| {
                if held.cache_identity() != Some((request, page_index)) {
                    return None;
                }
                let generation = match held {
                    ResidentPageSlot::CacheReserved { generation, .. }
                    | ResidentPageSlot::CacheBacked { generation, .. } => *generation,
                    _ => return None,
                };
                vm::ResidentPageId::new(slot as u32, generation)
            })
            .ok_or(KernelStatus::StaleHandle)
    }

    pub(crate) fn reserved_cache_page(
        &self,
        request: MemoryOperationRequest,
        page_index: u64,
    ) -> Result<ReservedCachePage, KernelStatus> {
        let page = self.cache_page(request, page_index)?;
        Ok(ReservedCachePage {
            request,
            page_index,
            page,
        })
    }

    pub(crate) fn cache_backing(
        &self,
        request: MemoryOperationRequest,
        page_index: u64,
    ) -> Result<(vm::ResolvedResidentPage, u64, MemoryOperationState), KernelStatus> {
        let page = self.cache_page(request, page_index)?;
        match self.pages[page.slot_for_authority() as usize] {
            ResidentPageSlot::CacheBacked {
                resolved,
                lease_epoch,
                state,
                ..
            } => Ok((resolved, lease_epoch, state)),
            _ => Err(KernelStatus::WouldBlock),
        }
    }

    /// Bind only to the already-reserved full operation/page. No receipt can mint a new slot,
    /// replace a lease, regress a Sealed page, or reuse backing still held by any resident lane.
    pub(crate) fn bind_cache_backing(
        &mut self,
        receipt: CacheResidentBackingReceipt,
    ) -> Result<vm::ResolvedResidentPage, KernelStatus> {
        let request = receipt.request();
        let page_index = receipt.page_index();
        let backing = receipt.backing();
        let state = receipt.state();
        let page = self.cache_page(request, page_index)?;
        if page != receipt.page() {
            return Err(KernelStatus::StaleHandle);
        }
        let index = page.slot_for_authority() as usize;
        let resolved = vm::ResolvedResidentPage::new(page, backing.guest_physical_address)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let mut content = CachePageContent::Empty;
        if let ResidentPageSlot::CacheBacked {
            resolved: old,
            lease_epoch,
            state: previous,
            content: previous_content,
            ..
        } = self.pages[index]
        {
            content = previous_content;
            if old != resolved
                || lease_epoch != backing.lease_epoch
                || previous == MemoryOperationState::Sealed && state != MemoryOperationState::Sealed
            {
                return Err(KernelStatus::OperationDenied);
            }
        } else if !matches!(self.pages[index], ResidentPageSlot::CacheReserved { .. }) {
            return Err(KernelStatus::StaleHandle);
        } else if self.backing_address_is_owned(backing.guest_physical_address) {
            return Err(KernelStatus::OperationDenied);
        }
        self.pages[index] = ResidentPageSlot::CacheBacked {
            generation: page.generation_for_authority(),
            request,
            page_index,
            resolved,
            lease_epoch: backing.lease_epoch,
            state,
            content,
        };
        Ok(resolved)
    }

    pub(crate) fn prepare_cache_write_page(
        &mut self,
        request: MemoryOperationRequest,
        page_index: u64,
        bytes: &[u8],
    ) -> Result<PreparedCacheWritePage, KernelStatus> {
        use shared::workspace_memory_gateway::{cache_page_write_digest, WorkspaceResidentPage};
        if bytes.is_empty() || bytes.len() > 4096 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let reserved = self.reserved_cache_page(request, page_index)?;
        let ResidentPageSlot::CacheBacked {
            resolved,
            lease_epoch,
            state,
            content,
            ..
        } = &mut self.pages[reserved.page.slot_for_authority() as usize]
        else {
            return Err(KernelStatus::WouldBlock);
        };
        if *state != MemoryOperationState::Committed {
            return Err(KernelStatus::OperationDenied);
        }
        let count = bytes.len() as u64;
        let digest = cache_page_write_digest(bytes);
        match *content {
            CachePageContent::Empty => {
                *content = CachePageContent::Writing {
                    bytes: count,
                    digest,
                }
            }
            CachePageContent::Writing {
                bytes,
                digest: held,
            }
            | CachePageContent::Written {
                bytes,
                digest: held,
            } if bytes == count && held == digest => {}
            _ => return Err(KernelStatus::OperationDenied),
        }
        Ok(PreparedCacheWritePage {
            reserved,
            backing: WorkspaceResidentPage {
                guest_physical_address: resolved.gpa_for_authority(),
                lease_epoch: *lease_epoch,
            },
            bytes: count,
            digest,
        })
    }

    pub(crate) fn consume_cache_write(
        &mut self,
        receipt: crate::boot_resident_gateway::CachePageWriteReceipt,
    ) -> Result<(), KernelStatus> {
        let write = receipt.write();
        let reserved = write.reserved();
        let page = self.cache_page(reserved.request(), reserved.page_index())?;
        if page != reserved.page() {
            return Err(KernelStatus::StaleHandle);
        }
        let ResidentPageSlot::CacheBacked {
            resolved,
            lease_epoch,
            state,
            content,
            ..
        } = &mut self.pages[page.slot_for_authority() as usize]
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if resolved.gpa_for_authority() != write.backing().guest_physical_address
            || *lease_epoch != write.backing().lease_epoch
            || *state != MemoryOperationState::Committed
        {
            return Err(KernelStatus::OperationDenied);
        }
        let written = CachePageContent::Written {
            bytes: write.bytes(),
            digest: write.digest(),
        };
        if !matches!(*content,
            CachePageContent::Writing { bytes, digest } | CachePageContent::Written { bytes, digest }
            if bytes == write.bytes() && digest == write.digest())
        {
            return Err(KernelStatus::StaleHandle);
        }
        *content = written;
        Ok(())
    }

    /// The real source factory checks exact written lengths before it can seal or publish.
    /// The caller owns the complete streaming ObjectHash; these page facts prove that every
    /// byte in that stream has a known original copy receipt and the last page has a zero tail.
    pub(crate) fn validate_cache_contents(
        &self,
        request: MemoryOperationRequest,
        byte_length: u64,
    ) -> Result<(), KernelStatus> {
        if byte_length == 0
            || byte_length.checked_add(4095).map(|end| end / 4096) != Some(request.range.page_count)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        for page_index in 0..request.range.page_count {
            let page = self.cache_page(request, page_index)?;
            let expected = core::cmp::min(byte_length - page_index * 4096, 4096);
            if !matches!(self.pages[page.slot_for_authority() as usize],
                ResidentPageSlot::CacheBacked {
                    state: MemoryOperationState::Committed | MemoryOperationState::Sealed,
                    content: CachePageContent::Written { bytes, .. },
                    ..
                } if bytes == expected)
            {
                return Err(KernelStatus::WouldBlock);
            }
        }
        Ok(())
    }

    /// Whole-object permission state is published locally only after the original HS Seal
    /// receipt and complete local backing preflight. This does not verify the object contents.
    pub(crate) fn consume_cache_seal(
        &mut self,
        receipt: CacheResidentOperationReceipt,
    ) -> Result<(), KernelStatus> {
        if receipt.action() != WorkspaceMemoryAction::Seal
            || receipt.state() != MemoryOperationState::Sealed
        {
            return Err(KernelStatus::OperationDenied);
        }
        let request = receipt.request();
        self.validate_cache_operation_receipt(&receipt)?;
        let mut count = 0u64;
        for slot in &self.pages {
            if slot
                .cache_identity()
                .is_some_and(|(held, _)| held == request)
            {
                if matches!(slot, ResidentPageSlot::CacheClosed { .. }) {
                    return Err(KernelStatus::AlreadyCompleted);
                }
                if !matches!(slot, ResidentPageSlot::CacheBacked { .. }) {
                    return Err(KernelStatus::WouldBlock);
                }
                count += 1;
            }
        }
        if count != request.range.page_count {
            return Err(KernelStatus::StaleHandle);
        }
        for slot in &mut self.pages {
            if let ResidentPageSlot::CacheBacked {
                request: held,
                state,
                ..
            } = slot
            {
                if *held == request {
                    *state = MemoryOperationState::Sealed;
                }
            }
        }
        Ok(())
    }

    /// Only the exact HS release/abort closes these unmapped private cache lanes. Public
    /// source references and PTEs, once implemented, must close before leaving those lanes.
    /// Returns actual local backed pages, not a quota settlement or a Preserve refund.
    pub(crate) fn consume_cache_closure(
        &mut self,
        receipt: CacheResidentOperationReceipt,
    ) -> Result<u64, KernelStatus> {
        let acknowledged = receipt.action() == WorkspaceMemoryAction::Acknowledge
            && receipt.state() == MemoryOperationState::Acknowledged;
        let released = receipt.action() == WorkspaceMemoryAction::Release
            && receipt.state() == MemoryOperationState::Released;
        let aborted = receipt.action() == WorkspaceMemoryAction::Abort
            && receipt.state() == MemoryOperationState::Aborted;
        if !released && !aborted && !acknowledged {
            return Err(KernelStatus::OperationDenied);
        }
        let request = receipt.request();
        self.validate_cache_operation_receipt(&receipt)?;
        let mut count = 0u64;
        let mut backed = 0u64;
        for slot in &self.pages {
            if slot
                .cache_identity()
                .is_some_and(|(held, _)| held == request)
            {
                if acknowledged != matches!(slot, ResidentPageSlot::CacheClosed { .. }) {
                    return Err(if acknowledged {
                        KernelStatus::OperationDenied
                    } else {
                        KernelStatus::AlreadyCompleted
                    });
                }
                count += 1;
                if matches!(slot, ResidentPageSlot::CacheBacked { .. }) {
                    if aborted {
                        return Err(KernelStatus::OperationDenied);
                    }
                    backed += 1;
                }
            }
        }
        if count != request.range.page_count {
            return Err(KernelStatus::StaleHandle);
        }
        for slot in &mut self.pages {
            if slot
                .cache_identity()
                .is_some_and(|(held, _)| held == request)
            {
                let generation = match *slot {
                    ResidentPageSlot::CacheReserved { generation, .. }
                    | ResidentPageSlot::CacheBacked { generation, .. }
                    | ResidentPageSlot::CacheClosed { generation, .. } => generation,
                    _ => unreachable!(),
                };
                *slot = if acknowledged {
                    match generation.checked_add(1) {
                        Some(next_generation) => ResidentPageSlot::Vacant { next_generation },
                        None => ResidentPageSlot::Retired,
                    }
                } else {
                    let (_, page_index) = slot
                        .cache_identity()
                        .expect("preflight fixed cache identity");
                    ResidentPageSlot::CacheClosed {
                        generation,
                        request,
                        page_index,
                    }
                };
            }
        }
        Ok(backed)
    }

    /// Bind each original page generation without storing a second operation journal. Slot
    /// order is canonical; Closed retains those identities until the original HS ACK arrives.
    pub(crate) fn reserved_cache_operation(
        &self,
        request: MemoryOperationRequest,
    ) -> Result<ReservedCacheOperation, KernelStatus> {
        let sent = WorkspaceMemoryPage::request(WorkspaceMemoryAction::Prepare, request)
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS CacheResidentReservation v1\0");
        hasher.update(&sent.message_digest());
        let mut count = 0u64;
        for (index, slot) in self.pages.iter().enumerate() {
            if let Some((held, page_index)) = slot.cache_identity() {
                if held != request {
                    continue;
                }
                let generation = match slot {
                    ResidentPageSlot::CacheReserved { generation, .. }
                    | ResidentPageSlot::CacheBacked { generation, .. }
                    | ResidentPageSlot::CacheClosed { generation, .. } => *generation,
                    _ => unreachable!(),
                };
                hasher.update(&(index as u64).to_le_bytes());
                hasher.update(&generation.to_le_bytes());
                hasher.update(&page_index.to_le_bytes());
                count += 1;
            }
        }
        if count != request.range.page_count {
            return Err(KernelStatus::StaleHandle);
        }
        Ok(ReservedCacheOperation {
            request,
            reservation_digest: *hasher.finalize().as_bytes(),
        })
    }

    fn validate_cache_operation_receipt(
        &self,
        receipt: &CacheResidentOperationReceipt,
    ) -> Result<(), KernelStatus> {
        if self
            .reserved_cache_operation(receipt.request())?
            .reservation_digest()
            != receipt.reservation_digest()
        {
            return Err(KernelStatus::StaleHandle);
        }
        Ok(())
    }
}
