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
    BootPrivateHandoffFunction, BOOT_PRIVATE_CONTROL_SCRATCH_BASE,
    BOOT_PRIVATE_CONTROL_WINDOW_BASE, BOOT_PRIVATE_HANDOFF_EXTENSION,
};

/// The machine transport is deliberately narrower than the adapter. It can publish one scratch
/// page and synchronously exchange one already-canonical control page; it cannot select an
/// address, workspace, generation or operation identity.
pub(crate) trait BootResidentExchangeTransport {
    fn publish_scratch(
        &mut self,
        page: &[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), KernelStatus>;

    fn exchange_in_place(
        &mut self,
        page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), KernelStatus>;
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ProductionBootResidentExchangeTransport;

#[cfg(target_arch = "riscv64")]
impl BootResidentExchangeTransport for ProductionBootResidentExchangeTransport {
    fn publish_scratch(
        &mut self,
        page: &[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), KernelStatus> {
        let scratch = BOOT_PRIVATE_CONTROL_SCRATCH_BASE as *mut u64;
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
    ) -> Result<(), KernelStatus> {
        let mailbox = BOOT_PRIVATE_CONTROL_WINDOW_BASE as *mut u64;
        for (index, bytes) in page.chunks_exact(8).enumerate() {
            let word = u64::from_le_bytes(
                bytes
                    .try_into()
                    .map_err(|_| KernelStatus::InvalidDescriptor)?,
            );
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
                in("a6") BootPrivateHandoffFunction::ResidentExchange.raw(),
                in("a7") BOOT_PRIVATE_HANDOFF_EXTENSION,
                options(nostack)
            );
        }
        if [a0, a1, a2, a3, a4, a5] != [0; 6] {
            return Err(KernelStatus::ProviderDead);
        }
        for (index, bytes) in page.chunks_exact_mut(8).enumerate() {
            // SAFETY: synchronous return transfers the complete mailbox response back to this
            // hart; copying it ends the live shared-memory borrow before parsing.
            let word = unsafe { mailbox.add(index).read_volatile() };
            bytes.copy_from_slice(&word.to_le_bytes());
        }
        Ok(())
    }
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
        &mut self,
        _page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), KernelStatus> {
        Err(KernelStatus::ProviderDead)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CorrelationPhase {
    Empty,
    BackingLive,
    ContentLive,
    Terminal,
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
    generation: BootGenerationId,
    source_lease_epoch: u64,
    next_operation: u64,
    pending_request: Option<BootResidentGatewayParts>,
    quarantined: bool,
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
    ) -> Result<(), KernelStatus> {
        let facts = bound.facts();
        let generation = BootGenerationId::new(facts.boot_generation())
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if facts.source_lease_epoch() == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let this = out.as_mut_ptr();
        // SAFETY: caller supplies unpublished final storage. Every field and record is written
        // exactly once before the enclosing production marker is published.
        unsafe {
            core::ptr::addr_of_mut!((*this).transport)
                .write(ProductionBootResidentExchangeTransport);
            core::ptr::addr_of_mut!((*this).generation).write(generation);
            core::ptr::addr_of_mut!((*this).source_lease_epoch).write(facts.source_lease_epoch());
            core::ptr::addr_of_mut!((*this).next_operation).write(1);
            core::ptr::addr_of_mut!((*this).pending_request).write(None);
            core::ptr::addr_of_mut!((*this).quarantined).write(false);
            let records = core::ptr::addr_of_mut!((*this).records).cast::<CorrelationRecord>();
            for index in 0..BOOT_PRIVATE_RESIDENT_PAGE_SLOTS {
                records.add(index).write(CorrelationRecord::EMPTY);
            }
            core::ptr::addr_of_mut!((*this).work_page).write([0; BOOT_RESIDENT_GATEWAY_PAGE_BYTES]);
        }
        Ok(())
    }
}

impl<T: BootResidentExchangeTransport, const SLOTS: usize> BootResidentGatewayAdapter<T, SLOTS> {
    #[cfg(test)]
    fn for_test(transport: T, generation: BootGenerationId, source_lease_epoch: u64) -> Self {
        Self {
            transport,
            generation,
            source_lease_epoch,
            next_operation: 1,
            pending_request: None,
            quarantined: false,
            records: [CorrelationRecord::EMPTY; SLOTS],
            work_page: [0; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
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

    fn exchange_request(
        &mut self,
        mut request: BootResidentGatewayParts,
    ) -> Result<BootResidentGatewayParts, KernelStatus> {
        if self.quarantined {
            return Err(KernelStatus::ProviderDead);
        }
        request.operation_id = match self.pending_request {
            Some(pending) if same_logical_request(pending, request) => pending.operation_id,
            _ => self.allocate_operation()?,
        };
        self.pending_request = Some(request);
        match self.exchange_wire(request) {
            Ok(response) => {
                self.pending_request = None;
                Ok(response)
            }
            Err(status) => {
                if status == KernelStatus::ProviderDead {
                    self.quarantined = true;
                }
                Err(status)
            }
        }
    }

    fn exchange_wire(
        &mut self,
        request: BootResidentGatewayParts,
    ) -> Result<BootResidentGatewayParts, KernelStatus> {
        BootResidentGatewayPage::new(request)
            .map_err(|_| KernelStatus::ProviderDead)?
            .encode_into(&mut self.work_page)
            .map_err(|_| KernelStatus::ProviderDead)?;
        let request_page = BootResidentGatewayPage::parse_digest_verified(&self.work_page)
            .map_err(|_| KernelStatus::ProviderDead)?
            .page();
        let request_digest = request_page.message_digest();
        self.transport.exchange_in_place(&mut self.work_page)?;
        let response = BootResidentGatewayPage::parse_digest_verified(&self.work_page)
            .map_err(|_| KernelStatus::ProviderDead)?
            .page();
        let response_parts = response.parts();
        if response_parts.owner != ResidentGatewayOwner::HiveBase
            || response_parts.correlation_digest != request_digest
            || normalized_request(response_parts) != request
        {
            return Err(KernelStatus::ProviderDead);
        }
        match response_parts.status {
            ResidentGatewayStatus::Success => Ok(response_parts),
            status => Err(map_gateway_status(status)),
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
        if let Err(status) = self.transport.publish_scratch(&self.work_page) {
            if status == KernelStatus::ProviderDead {
                self.quarantined = true;
            }
            return Err(status);
        }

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

    fn release_page(
        &mut self,
        page: vm::ResidentPageId,
        backing_operation: u64,
    ) -> Result<(), KernelStatus> {
        let index = page.slot_for_authority() as usize;
        let record = *self.records.get(index).ok_or(KernelStatus::StalePermit)?;
        if record.resident_generation != page.generation_for_authority()
            || record.acquire_operation != backing_operation
        {
            return Err(KernelStatus::StalePermit);
        }
        let operation_kind = match record.phase {
            CorrelationPhase::BackingLive => ResidentGatewayOperation::AbortAcquire,
            CorrelationPhase::ContentLive => ResidentGatewayOperation::Scrub,
            CorrelationPhase::Empty | CorrelationPhase::Terminal => {
                return Err(KernelStatus::WrongState)
            }
        };
        let page_kind = match record.identity {
            CorrelationIdentity::Semantic { .. } => ResidentGatewayPageKind::Semantic,
            CorrelationIdentity::Transport { .. } => ResidentGatewayPageKind::Transport,
            CorrelationIdentity::Empty => return Err(KernelStatus::StalePermit),
        };
        let mut request = self.base_request(operation_kind, page_kind);
        request.target_operation = backing_operation;
        set_release_identity(&mut request, page, record.identity);
        self.exchange_request(request)?;
        self.records[index].phase = CorrelationPhase::Terminal;
        Ok(())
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
        match self.release_page(receipt.page(), receipt.operation()) {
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
    ) -> Result<ScrubbedResidentReceipt, KernelStatus> {
        self.release_page(request.page(), request.backing_operation())?;
        self.import_or_quarantine(ScrubbedResidentReceipt::from_hivebase(
            request.page(),
            request.backing_operation(),
        ))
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
        match self.release_page(receipt.page(), receipt.operation()) {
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

fn map_gateway_status(status: ResidentGatewayStatus) -> KernelStatus {
    match status {
        ResidentGatewayStatus::Request | ResidentGatewayStatus::Success => {
            KernelStatus::ProviderDead
        }
        ResidentGatewayStatus::InvalidRequest => KernelStatus::InvalidDescriptor,
        ResidentGatewayStatus::Stale => KernelStatus::StalePermit,
        // A correct adapter never reuses one operation for a different request. Receiving
        // Conflict therefore means the two trusted ledgers have diverged; continuing would risk
        // abandoning an external effect under the wrong local journal entry.
        ResidentGatewayStatus::Conflict => KernelStatus::ProviderDead,
        ResidentGatewayStatus::WrongState => KernelStatus::WrongState,
        ResidentGatewayStatus::ResourceExhausted => KernelStatus::ResourceExhausted,
        ResidentGatewayStatus::Failed => KernelStatus::ProviderDead,
    }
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
        operation_ids: [u64; 8],
        operation_count: usize,
        corrupt_correlation: bool,
        reject_status: Option<ResidentGatewayStatus>,
    }

    impl FixtureTransport {
        fn new() -> Self {
            Self {
                operations: [None; 8],
                operation_ids: [0; 8],
                operation_count: 0,
                corrupt_correlation: false,
                reject_status: None,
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
        ) -> Result<(), KernelStatus> {
            let request = BootResidentGatewayPage::parse_digest_verified(page)
                .map_err(|_| KernelStatus::InvalidDescriptor)?
                .page();
            self.operations[self.operation_count] = Some(request.parts().operation);
            self.operation_ids[self.operation_count] = request.parts().operation_id;
            self.operation_count += 1;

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
                    .map_err(|_| KernelStatus::InvalidDescriptor)?
                    .encode_into(page)
                    .map_err(|_| KernelStatus::InvalidDescriptor);
            }
            match response.operation {
                ResidentGatewayOperation::Acquire => {
                    response.gpa = BOOT_PRIVATE_RESIDENT_ARENA_BASE
                        + u64::from(response.resident_slot) * vm::PAGE_SIZE;
                    if response.page_kind == ResidentGatewayPageKind::Semantic {
                        response.resource_workspace =
                            WorkspaceResourceIdentity::new(0, 7).unwrap().packed();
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
                .ok_or(KernelStatus::InvalidDescriptor)?
                .bytes();
            BootResidentGatewayPage::new(response)
                .map_err(|_| KernelStatus::InvalidDescriptor)?
                .encode_into(page)
                .map_err(|_| KernelStatus::InvalidDescriptor)
        }
    }

    fn semantic_identity(generation: u32) -> (BootResidentPageIdentity, vm::ResidentPageId) {
        let boot_generation = BootGenerationId::new(3).unwrap();
        (
            BootResidentPageIdentity::new(boot_generation, 9, 0, 1, 2).unwrap(),
            vm::ResidentPageId::new(0, generation).unwrap(),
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
        adapter.release_page(first_page, first.operation()).unwrap();

        let (identity, second_page) = semantic_identity(2);
        let second = adapter
            .acquire_semantic(identity, second_page, workspace)
            .unwrap();
        assert_eq!(second.operation(), 3);
        adapter.records[0].phase = CorrelationPhase::ContentLive;
        adapter
            .release_page(second_page, second.operation())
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
        assert_eq!(adapter.records[0].phase, CorrelationPhase::Terminal);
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
    }

    #[test]
    fn structured_rejection_retries_the_exact_operation_and_request() {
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
        assert_eq!(&adapter.transport.operation_ids[..2], &[1, 1]);
        assert_eq!(adapter.next_operation, 2);
        assert!(!adapter.quarantined);

        let mut later = request;
        later.binding_digest = [0x45; 32];
        assert_eq!(
            adapter.exchange_request(later),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(adapter.transport.operation_ids[2], 2);
        assert_eq!(adapter.next_operation, 3);

        // Exhaustion cannot erase the last deterministic rejection: although no new logical
        // operation may be allocated, the exact pending request remains replayable.
        adapter.next_operation = 0;
        let mut exhausted = later;
        exhausted.binding_digest = [0x46; 32];
        assert_eq!(
            adapter.exchange_request(exhausted),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(
            adapter.exchange_request(later),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(adapter.transport.operation_ids[3], 2);
    }
}
