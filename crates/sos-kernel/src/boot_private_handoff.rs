//! SoS-side client and typed observations for the kernel-private HiveBase boot handoff.
//!
//! Digest verification only proves canonical page integrity. The hardware exchange below uses the
//! one fixed kernel-only control aperture and the dedicated SBH1 trap route; the HiveBase endpoint
//! independently proves SYSTEM boot-workspace, decision-hart and G-stage provenance. Request and
//! response parsers then require the complete correlation chain. No value in this module is a
//! capability or a Native ABI type.

#![allow(dead_code)]

use shared::boot_bundle::{BootBundleSourceReleaseReceipt, BootBundleSourceRollbackReceipt};
use shared::boot_private_handoff::{
    boot_private_handoff_success_receipt_digest, BootInventoryBindingFacts,
    BootPrivateHandoffDigestVerifiedView, BootPrivateHandoffPage, BootPrivateHandoffParts,
    HandoffOperation, HandoffOwner, HandoffStatus, BOOT_PRIVATE_HANDOFF_PAGE_BYTES,
};
#[cfg(target_arch = "riscv64")]
use shared::boot_private_handoff::{
    BootPrivateHandoffFunction, BOOT_PRIVATE_CONTROL_VIRTUAL_BASE, BOOT_PRIVATE_HANDOFF_EXTENSION,
};
use shared::kernel_abi::KernelStatus;

use crate::{boot_generation_ledger::BootGenerationRollbackReceipt, lifecycle::BootGenerationId};

/// One canonical request exactly as this module encoded it: the typed page, the bytes destined
/// for the private mailbox and the message digest `encode` unconditionally embedded. Nothing
/// downstream re-parses or re-verifies it; only the HiveBase response is digest-verified.
struct EncodedRequest {
    bytes: [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
    page: BootPrivateHandoffPage,
    message_digest: [u8; 32],
}

/// Encode one validated request page and retain the digest just written at the fixed offset.
/// Reading bytes 80..112 back mirrors shared's embedded-digest layout; it is a field extraction,
/// not a verification, because the encoder produced those bytes in the same call.
fn encode_request(page: BootPrivateHandoffPage) -> Option<EncodedRequest> {
    let bytes = page.encode().ok()?;
    let mut message_digest = [0; 32];
    message_digest.copy_from_slice(&bytes[80..112]);
    Some(EncodedRequest {
        bytes,
        page,
        message_digest,
    })
}

/// Construct the one canonical `SourcePresented -> BindGeneration` request.
///
/// `presented` must be a digest-verified snapshot copied from the private control aperture before
/// it is overwritten. The locally minted generation is the only new field; every provenance fact
/// is retained byte-for-byte and the response message digest is the correlation parent.
fn encode_bind_generation_request(
    presented: BootPrivateHandoffDigestVerifiedView<'_>,
    generation: BootGenerationId,
) -> Option<EncodedRequest> {
    let page = BootPrivateHandoffPage::new(bind_generation_request_parts(
        presented.page(),
        generation.raw(),
    )?)
    .ok()?;
    encode_request(page)
}

fn bind_generation_request_parts(
    presented: BootPrivateHandoffPage,
    boot_generation: u64,
) -> Option<BootPrivateHandoffParts> {
    if presented.owner() != HandoffOwner::HiveBase
        || presented.operation() != HandoffOperation::SourcePresented
        || presented.status() != HandoffStatus::Success
        || presented.sequence() != 1
        || presented.message_digest() == [0; 32]
        || boot_generation == 0
    {
        return None;
    }
    let mut parts = presented.parts();
    parts.owner = HandoffOwner::SoS;
    parts.operation = HandoffOperation::BindGeneration;
    parts.status = HandoffStatus::Request;
    parts.sequence = presented.sequence().checked_add(1)?;
    parts.correlation_digest = presented.message_digest();
    parts.boot_generation = boot_generation;
    parts.binding_digest = [0; 32];
    parts.operation_digest = [0; 32];
    parts.receipt_digest = [0; 32];
    parts.failure_reason = 0;
    parts.root_set_digest = [0; 32];
    Some(parts)
}

/// Construct the sole terminal request from an exact Bound receipt.
///
/// Successful materialization supplies both nonzero digests. Rollback supplies only its exact
/// post-cleanup digest. Keeping this builder beside the response parser prevents a future caller
/// from hand-assembling a subtly different provenance tuple.
fn encode_terminal_request(
    bound: BootInventoryBoundReceipt,
    operation: HandoffOperation,
    operation_digest: [u8; 32],
    root_set_digest: [u8; 32],
) -> Option<EncodedRequest> {
    if operation_digest == [0; 32]
        || !matches!(
            (operation, root_set_digest == [0; 32]),
            (HandoffOperation::CommitMaterialized, false)
                | (HandoffOperation::CommitRolledBack, true)
        )
    {
        return None;
    }
    let facts = bound.facts();
    let parts = BootPrivateHandoffParts {
        owner: HandoffOwner::SoS,
        operation,
        status: HandoffStatus::Request,
        sequence: bound.handoff_sequence().checked_add(1)?,
        correlation_digest: bound.response_message_digest(),
        boot_attempt: facts.boot_attempt(),
        physical_slot_generation: facts.physical_slot_generation(),
        source_lease_epoch: facts.source_lease_epoch(),
        bundle_bytes: bound.bundle_bytes(),
        generation_sequence: bound.generation_sequence(),
        trust_policy_epoch: bound.trust_policy_epoch(),
        source_window_id: bound.source_window_id(),
        source_window_bytes: bound.source_window_bytes(),
        boot_generation: facts.boot_generation(),
        resource_operation_floor: facts.resource_operation_floor(),
        inventory_transition_sequence: facts.inventory_transition_sequence(),
        timebase_frequency: facts.timebase_frequency(),
        bundle_digest: facts.bundle_digest(),
        machine_policy_digest: facts.machine_policy_digest(),
        block_resource_digest: facts.block_resource_digest(),
        inventory_digest: facts.inventory_digest(),
        binding_digest: bound.binding_digest(),
        operation_digest,
        receipt_digest: [0; 32],
        failure_reason: 0,
        root_set_digest,
        m1_local_source: facts.m1_local_source(),
    };
    encode_request(BootPrivateHandoffPage::new(parts).ok()?)
}

/// Write one already-canonical request to the fixed private mailbox, ring the exact-zero SBH1
/// doorbell and copy the response into private kernel storage.
///
/// This is deliberately not parameterized by an address, workspace or transport. Those are live
/// machine facts owned by the formal execution record and HiveBase trap endpoint, not caller
/// choices. The hardware fences are part of the mailbox ownership transfer; compiler ordering or
/// volatile access alone is insufficient.
#[cfg(target_arch = "riscv64")]
fn exchange_encoded_request(
    request: &[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
) -> Option<[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES]> {
    use core::arch::asm;

    // The request bytes were just encoded by this module, which unconditionally wrote
    // owner = SoS, status = Request and a terminal operation; re-parsing and re-checking them
    // here would only re-derive what the encoder guaranteed. Only the HiveBase response is
    // digest-verified below.
    let mailbox = BOOT_PRIVATE_CONTROL_VIRTUAL_BASE as *mut u64;
    for (index, bytes) in request.chunks_exact(8).enumerate() {
        let word = u64::from_le_bytes(bytes.try_into().ok()?);
        // SAFETY: the formal bootstrap root maps this exact page RW, NX and U=0. The unique
        // decision hart owns the SoS half of the alternating mailbox until the doorbell.
        unsafe { mailbox.add(index).write_volatile(word) };
    }

    let mut a0 = 0u64;
    let mut a1 = 0u64;
    let mut a2 = 0u64;
    let mut a3 = 0u64;
    let mut a4 = 0u64;
    let mut a5 = 0u64;
    // SAFETY: the dedicated formal trap frame admits only this extension/function with exact-zero
    // payload. The first fence releases the request; HiveBase publishes the complete response
    // before returning, and the second fence acquires it before any volatile read below.
    unsafe {
        asm!(
            "fence rw, rw",
            "ecall",
            "fence rw, rw",
            inlateout("a0") a0,
            inlateout("a1") a1,
            inlateout("a2") a2,
            inlateout("a3") a3,
            inlateout("a4") a4,
            inlateout("a5") a5,
            in("a6") BootPrivateHandoffFunction::Exchange.raw(),
            in("a7") BOOT_PRIVATE_HANDOFF_EXTENSION,
            options(nostack)
        );
    }
    if [a0, a1, a2, a3, a4, a5] != [0; 6] {
        return None;
    }

    let mut response = [0u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES];
    for (index, bytes) in response.chunks_exact_mut(8).enumerate() {
        // SAFETY: the synchronous SBH1 return transferred mailbox ownership back to this exact
        // hart. Reading the full page into private storage ends the live shared-memory borrow.
        let word = unsafe { mailbox.add(index).read_volatile() };
        bytes.copy_from_slice(&word.to_le_bytes());
    }
    BootPrivateHandoffPage::parse_digest_verified(&response).ok()?;
    Some(response)
}

/// Host-testable BindGeneration doorbell. The production RISC-V implementation is the single
/// SBH1 Exchange; tests inject a correlating HiveBase stand-in. Neither implementation accepts an
/// address, workspace or generation from the caller.
pub(crate) trait BootPrivateBindExchange {
    fn exchange(
        &mut self,
        request: &[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
    ) -> Option<[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES]>;
}

/// The only BindGeneration client: snapshot-derived request, one exchange, complete correlation.
///
/// The presented page must already have been copied out of the live mailbox. The doorbell reuses
/// that mailbox, so a later response cannot reconstruct the SourcePresented snapshot.
pub(crate) fn bind_inventory_generation(
    presented: BootPrivateHandoffDigestVerifiedView<'_>,
    generation: BootGenerationId,
    exchange: &mut impl BootPrivateBindExchange,
) -> Result<BootInventoryBoundReceipt, KernelStatus> {
    let request = encode_bind_generation_request(presented, generation)
        .ok_or(KernelStatus::InvalidDescriptor)?;
    let response = exchange
        .exchange(&request.bytes)
        .ok_or(KernelStatus::ProviderDead)?;
    let response_view = BootPrivateHandoffPage::parse_digest_verified(&response)
        .map_err(|_| KernelStatus::InvalidDescriptor)?;
    BootInventoryBoundReceipt::from_private_response(
        presented,
        request.page,
        request.message_digest,
        response_view,
    )
    .ok_or(KernelStatus::StalePermit)
}

/// The only Bound → Frozen client. `operation_digest` and `root_set_digest` must be the exact
/// resident-set facts already committed to the ledger; this function does not mint them.
pub(crate) fn freeze_inventory_generation(
    bound: BootInventoryBoundReceipt,
    operation_digest: [u8; 32],
    root_set_digest: [u8; 32],
    exchange: &mut impl BootPrivateBindExchange,
) -> Result<BootInventoryFrozenReceipt, KernelStatus> {
    let request = encode_terminal_request(
        bound,
        HandoffOperation::CommitMaterialized,
        operation_digest,
        root_set_digest,
    )
    .ok_or(KernelStatus::InvalidDescriptor)?;
    let response = exchange
        .exchange(&request.bytes)
        .ok_or(KernelStatus::ProviderDead)?;
    let response_view = BootPrivateHandoffPage::parse_digest_verified(&response)
        .map_err(|_| KernelStatus::InvalidDescriptor)?;
    BootInventoryFrozenReceipt::from_private_response(
        bound,
        request.page,
        request.message_digest,
        response_view,
    )
    .ok_or(KernelStatus::StalePermit)
}

/// The only pre-Frozen `Bound -> Failed` client. Every request fact is derived from the exact
/// Bound and retired-materializer receipts; callers cannot supply a generation, lease epoch,
/// operation/root-set digest or transport address.
pub(crate) fn rollback_inventory_generation(
    bound: BootInventoryBoundReceipt,
    rollback: BootGenerationRollbackReceipt,
    exchange: &mut impl BootPrivateBindExchange,
) -> Result<BootInventoryFailedReceipt, KernelStatus> {
    let facts = bound.facts();
    if rollback.generation().raw() != facts.boot_generation()
        || rollback.bundle_digest() != facts.bundle_digest()
        || rollback.source_lease_epoch() != facts.source_lease_epoch()
        || rollback.m1_local_source() != facts.m1_local_source()
    {
        return Err(KernelStatus::StalePermit);
    }
    let request = encode_terminal_request(
        bound,
        HandoffOperation::CommitRolledBack,
        rollback.rollback_digest(),
        [0; 32],
    )
    .ok_or(KernelStatus::InvalidDescriptor)?;
    let response = exchange
        .exchange(&request.bytes)
        .ok_or(KernelStatus::ProviderDead)?;
    let response_view = BootPrivateHandoffPage::parse_digest_verified(&response)
        .map_err(|_| KernelStatus::InvalidDescriptor)?;
    BootInventoryFailedReceipt::from_private_response(
        bound,
        request.page,
        request.message_digest,
        response_view,
    )
    .ok_or(KernelStatus::StalePermit)
}

/// Production BindGeneration transport. Defined only where the dedicated SBH1 mailbox exists.
#[cfg(target_arch = "riscv64")]
pub(crate) struct ProductionBootPrivateBindExchange;

#[cfg(target_arch = "riscv64")]
impl BootPrivateBindExchange for ProductionBootPrivateBindExchange {
    fn exchange(
        &mut self,
        request: &[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
    ) -> Option<[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES]> {
        exchange_encoded_request(request)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootInventoryBoundReceipt {
    facts: BootInventoryBindingFacts,
    bundle_bytes: u64,
    generation_sequence: u64,
    trust_policy_epoch: u64,
    source_window_id: u64,
    source_window_bytes: u64,
    handoff_sequence: u64,
    binding_digest: [u8; 32],
    response_receipt_digest: [u8; 32],
    response_message_digest: [u8; 32],
}

impl BootInventoryBoundReceipt {
    /// Consume one complete SourcePresented/request/response chain.
    ///
    /// The caller must snapshot all three pages in private storage before parsing. The request
    /// arrives exactly as the request builder encoded it (typed page plus the message digest the
    /// encoder embedded), so it is never re-parsed here. Equal-shaped response bytes alone are
    /// deliberately insufficient: sequence, locally minted generation, source provenance and
    /// both message-digest correlations must be exact.
    pub(crate) fn from_private_response(
        presented: BootPrivateHandoffDigestVerifiedView<'_>,
        request: BootPrivateHandoffPage,
        request_message_digest: [u8; 32],
        response: BootPrivateHandoffDigestVerifiedView<'_>,
    ) -> Option<Self> {
        let presented = presented.page();
        let page = response.page();
        let transition_sequence = presented.inventory_transition_sequence().checked_add(1)?;
        let facts = BootInventoryBindingFacts::new(
            request.boot_generation(),
            request.boot_attempt(),
            request.physical_slot_generation(),
            request.source_lease_epoch(),
            request.bundle_digest(),
            request.machine_policy_digest(),
            request.block_resource_digest(),
            request.inventory_digest(),
            request.resource_operation_floor(),
            transition_sequence,
            request.timebase_frequency(),
        )?
        .with_m1_local_source(request.m1_local_source())?;
        let binding_digest = facts.binding_digest();
        let mut expected_response = request.parts();
        expected_response.owner = HandoffOwner::HiveBase;
        expected_response.status = HandoffStatus::Success;
        expected_response.correlation_digest = request_message_digest;
        expected_response.inventory_transition_sequence = transition_sequence;
        expected_response.binding_digest = binding_digest;
        expected_response.receipt_digest =
            boot_private_handoff_success_receipt_digest(expected_response)?.bytes();
        if page.owner() != HandoffOwner::HiveBase
            || page.operation() != HandoffOperation::BindGeneration
            || page.status() != HandoffStatus::Success
            || page.parts() != expected_response
        {
            return None;
        }
        Some(Self {
            facts,
            bundle_bytes: page.bundle_bytes(),
            generation_sequence: page.generation_sequence(),
            trust_policy_epoch: page.trust_policy_epoch(),
            source_window_id: page.source_window_id(),
            source_window_bytes: page.source_window_bytes(),
            handoff_sequence: page.sequence(),
            binding_digest,
            response_receipt_digest: page.receipt_digest(),
            response_message_digest: page.message_digest(),
        })
    }

    pub(crate) const fn facts(self) -> BootInventoryBindingFacts {
        self.facts
    }
    pub(crate) const fn bundle_bytes(self) -> u64 {
        self.bundle_bytes
    }
    pub(crate) const fn generation_sequence(self) -> u64 {
        self.generation_sequence
    }
    pub(crate) const fn trust_policy_epoch(self) -> u64 {
        self.trust_policy_epoch
    }
    pub(crate) const fn source_window_id(self) -> u64 {
        self.source_window_id
    }
    pub(crate) const fn source_window_bytes(self) -> u64 {
        self.source_window_bytes
    }
    pub(crate) const fn handoff_sequence(self) -> u64 {
        self.handoff_sequence
    }
    pub(crate) const fn binding_digest(self) -> [u8; 32] {
        self.binding_digest
    }
    pub(crate) const fn response_receipt_digest(self) -> [u8; 32] {
        self.response_receipt_digest
    }
    pub(crate) const fn response_message_digest(self) -> [u8; 32] {
        self.response_message_digest
    }

    #[cfg(test)]
    pub(crate) fn from_test(
        facts: BootInventoryBindingFacts,
        bundle_bytes: u64,
        generation_sequence: u64,
        trust_policy_epoch: u64,
    ) -> Self {
        Self {
            facts,
            bundle_bytes,
            generation_sequence,
            trust_policy_epoch,
            source_window_id: 1,
            source_window_bytes: bundle_bytes.next_multiple_of(4096),
            handoff_sequence: 2,
            binding_digest: facts.binding_digest(),
            response_receipt_digest: [0x52; 32],
            response_message_digest: [0x53; 32],
        }
    }
}

/// SoS observation of the exact HiveBase `Bound -> Frozen` terminal response. This is not a
/// capability; the enclosing private session still proves response correlation and trap/mapping
/// provenance before this parser is reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootInventoryFrozenReceipt {
    bound: BootInventoryBoundReceipt,
    source_release: BootBundleSourceReleaseReceipt,
    terminal_transition_sequence: u64,
    handoff_sequence: u64,
    response_correlation_digest: [u8; 32],
    response_receipt_digest: [u8; 32],
    response_message_digest: [u8; 32],
}

impl BootInventoryFrozenReceipt {
    pub(crate) fn from_private_response(
        bound: BootInventoryBoundReceipt,
        request: BootPrivateHandoffPage,
        request_message_digest: [u8; 32],
        response: BootPrivateHandoffDigestVerifiedView<'_>,
    ) -> Option<Self> {
        let page = response.page();
        if !matches_terminal_response(
            bound,
            request,
            request_message_digest,
            page,
            HandoffOperation::CommitMaterialized,
        ) {
            return None;
        }
        let source_release = match page.m1_local_source() {
            Some(identity) => BootBundleSourceReleaseReceipt::from_m1_local(
                identity,
                page.boot_generation(),
                page.operation_digest(),
                page.root_set_digest(),
            )?,
            None => BootBundleSourceReleaseReceipt::new(
                page.boot_attempt(),
                page.physical_slot_generation(),
                page.source_lease_epoch(),
                page.boot_generation(),
                page.bundle_digest(),
                page.operation_digest(),
            )?,
        };
        Some(Self {
            bound,
            source_release,
            terminal_transition_sequence: page.inventory_transition_sequence(),
            handoff_sequence: page.sequence(),
            response_correlation_digest: page.correlation_digest(),
            response_receipt_digest: page.receipt_digest(),
            response_message_digest: page.message_digest(),
        })
    }

    pub(crate) const fn bound(self) -> BootInventoryBoundReceipt {
        self.bound
    }

    pub(crate) const fn source_release(self) -> BootBundleSourceReleaseReceipt {
        self.source_release
    }

    pub(crate) const fn resource_operation_floor(self) -> u64 {
        self.bound.facts().resource_operation_floor()
    }

    pub(crate) const fn terminal_transition_sequence(self) -> u64 {
        self.terminal_transition_sequence
    }

    pub(crate) const fn response_receipt_digest(self) -> [u8; 32] {
        self.response_receipt_digest
    }

    #[cfg(test)]
    pub(crate) fn from_test(
        bound: BootInventoryBoundReceipt,
        source_release: BootBundleSourceReleaseReceipt,
    ) -> Option<Self> {
        let facts = bound.facts();
        if source_release.m1_local_source() != facts.m1_local_source()
            || source_release.boot_attempt() != facts.boot_attempt()
            || source_release.physical_slot_generation() != facts.physical_slot_generation()
            || source_release.source_lease_epoch() != facts.source_lease_epoch()
            || source_release.boot_generation() != facts.boot_generation()
            || source_release.bundle_digest() != facts.bundle_digest()
        {
            return None;
        }
        Some(Self {
            bound,
            source_release,
            terminal_transition_sequence: facts.inventory_transition_sequence().checked_add(1)?,
            handoff_sequence: bound.handoff_sequence().checked_add(1)?,
            response_correlation_digest: [0x61; 32],
            response_receipt_digest: [0x62; 32],
            response_message_digest: [0x63; 32],
        })
    }
}

/// SoS observation of exact successful rollback closure. It is deliberately disjoint from
/// `BootInventoryFrozenReceipt`: no caller can reinterpret a failed inventory as driver-ready.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootInventoryFailedReceipt {
    bound: BootInventoryBoundReceipt,
    source_rollback: BootBundleSourceRollbackReceipt,
    terminal_transition_sequence: u64,
    handoff_sequence: u64,
    response_correlation_digest: [u8; 32],
    response_receipt_digest: [u8; 32],
    response_message_digest: [u8; 32],
}

impl BootInventoryFailedReceipt {
    pub(crate) fn from_private_response(
        bound: BootInventoryBoundReceipt,
        request: BootPrivateHandoffPage,
        request_message_digest: [u8; 32],
        response: BootPrivateHandoffDigestVerifiedView<'_>,
    ) -> Option<Self> {
        let page = response.page();
        if !matches_terminal_response(
            bound,
            request,
            request_message_digest,
            page,
            HandoffOperation::CommitRolledBack,
        ) {
            return None;
        }
        let source_rollback = match page.m1_local_source() {
            Some(identity) => BootBundleSourceRollbackReceipt::from_m1_local(
                identity,
                page.boot_generation(),
                page.operation_digest(),
            )?,
            None => BootBundleSourceRollbackReceipt::new(
                page.boot_attempt(),
                page.physical_slot_generation(),
                page.source_lease_epoch(),
                page.boot_generation(),
                page.bundle_digest(),
                page.operation_digest(),
            )?,
        };
        Some(Self {
            bound,
            source_rollback,
            terminal_transition_sequence: page.inventory_transition_sequence(),
            handoff_sequence: page.sequence(),
            response_correlation_digest: page.correlation_digest(),
            response_receipt_digest: page.receipt_digest(),
            response_message_digest: page.message_digest(),
        })
    }

    pub(crate) const fn bound(self) -> BootInventoryBoundReceipt {
        self.bound
    }

    pub(crate) const fn source_rollback(self) -> BootBundleSourceRollbackReceipt {
        self.source_rollback
    }

    pub(crate) const fn terminal_transition_sequence(self) -> u64 {
        self.terminal_transition_sequence
    }

    #[cfg(test)]
    pub(crate) fn from_test(
        bound: BootInventoryBoundReceipt,
        source_rollback: BootBundleSourceRollbackReceipt,
    ) -> Option<Self> {
        let facts = bound.facts();
        if source_rollback.m1_local_source() != facts.m1_local_source()
            || source_rollback.boot_attempt() != facts.boot_attempt()
            || source_rollback.physical_slot_generation() != facts.physical_slot_generation()
            || source_rollback.source_lease_epoch() != facts.source_lease_epoch()
            || source_rollback.boot_generation() != facts.boot_generation()
            || source_rollback.bundle_digest() != facts.bundle_digest()
        {
            return None;
        }
        Some(Self {
            bound,
            source_rollback,
            terminal_transition_sequence: facts.inventory_transition_sequence().checked_add(1)?,
            handoff_sequence: bound.handoff_sequence().checked_add(1)?,
            response_correlation_digest: [0x71; 32],
            response_receipt_digest: [0x72; 32],
            response_message_digest: [0x73; 32],
        })
    }
}

fn matches_terminal_response(
    bound: BootInventoryBoundReceipt,
    request: BootPrivateHandoffPage,
    request_message_digest: [u8; 32],
    response: shared::boot_private_handoff::BootPrivateHandoffPage,
    operation: HandoffOperation,
) -> bool {
    // The request arrived exactly as the terminal request builder encoded it from `bound`, so the
    // former request-vs-bound field comparison is dropped; only the HiveBase response is checked
    // here, against the request facts it must mirror field-for-field.
    let facts = bound.facts();
    let Some(terminal_sequence) = facts.inventory_transition_sequence().checked_add(1) else {
        return false;
    };
    response.owner() == HandoffOwner::HiveBase
        && response.operation() == operation
        && response.status() == HandoffStatus::Success
        && response.sequence() == request.sequence()
        && response.correlation_digest() == request_message_digest
        && response.boot_generation() == request.boot_generation()
        && response.m1_local_source() == request.m1_local_source()
        && response.boot_attempt() == request.boot_attempt()
        && response.physical_slot_generation() == request.physical_slot_generation()
        && response.source_lease_epoch() == request.source_lease_epoch()
        && response.bundle_bytes() == request.bundle_bytes()
        && response.generation_sequence() == request.generation_sequence()
        && response.trust_policy_epoch() == request.trust_policy_epoch()
        && response.source_window_id() == request.source_window_id()
        && response.source_window_bytes() == request.source_window_bytes()
        && response.resource_operation_floor() == request.resource_operation_floor()
        && response.inventory_transition_sequence() == terminal_sequence
        && response.bundle_digest() == request.bundle_digest()
        && response.machine_policy_digest() == request.machine_policy_digest()
        && response.block_resource_digest() == request.block_resource_digest()
        && response.inventory_digest() == request.inventory_digest()
        && response.binding_digest() == request.binding_digest()
        && response.operation_digest() == request.operation_digest()
        && response.root_set_digest() == request.root_set_digest()
        && boot_private_handoff_success_receipt_digest(response.parts())
            .map(|digest| digest.bytes())
            == Some(response.receipt_digest())
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;

    use super::*;
    use shared::boot_bundle::M1LocalSourceIdentity;
    use shared::boot_private_handoff::{
        BootPrivateHandoffPage, BootPrivateHandoffParts, BOOT_PRIVATE_HANDOFF_PAGE_BYTES,
    };

    fn presented_parts() -> BootPrivateHandoffParts {
        BootPrivateHandoffParts {
            owner: HandoffOwner::HiveBase,
            operation: HandoffOperation::SourcePresented,
            status: HandoffStatus::Success,
            sequence: 1,
            correlation_digest: [0; 32],
            boot_attempt: 2,
            physical_slot_generation: 3,
            source_lease_epoch: 4,
            bundle_bytes: 4096,
            generation_sequence: 13,
            trust_policy_epoch: 14,
            source_window_id: 15,
            source_window_bytes: 4096,
            boot_generation: 0,
            resource_operation_floor: 9,
            inventory_transition_sequence: 10,
            timebase_frequency: 1_000_003,
            bundle_digest: [5; 32],
            machine_policy_digest: [6; 32],
            block_resource_digest: [7; 32],
            inventory_digest: [8; 32],
            binding_digest: [0; 32],
            operation_digest: [0; 32],
            receipt_digest: [0; 32],
            failure_reason: 0,
            root_set_digest: [0; 32],
            m1_local_source: None,
        }
    }

    fn m1_identity(
        system: bool,
        source_digest: [u8; 32],
        workspace_id: u64,
        local_offset: u64,
    ) -> M1LocalSourceIdentity {
        M1LocalSourceIdentity::new(
            2,
            3,
            4,
            source_digest,
            system,
            workspace_id,
            local_offset,
            4096,
            [5; 32],
        )
        .unwrap()
    }

    fn m1_presented_parts(identity: M1LocalSourceIdentity) -> BootPrivateHandoffParts {
        let mut parts = presented_parts();
        parts.source_lease_epoch = identity.source_lease_epoch();
        parts.bundle_bytes = identity.local_bytes();
        parts.source_window_id = identity.source_lease_epoch();
        parts.source_window_bytes = identity.local_bytes().next_multiple_of(4096);
        parts.bundle_digest = identity.local_digest();
        parts.m1_local_source = Some(identity);
        parts
    }

    fn encode(parts: BootPrivateHandoffParts) -> [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES] {
        BootPrivateHandoffPage::new(parts)
            .unwrap()
            .encode()
            .unwrap()
    }

    fn encode_success(mut parts: BootPrivateHandoffParts) -> [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES] {
        parts.receipt_digest = boot_private_handoff_success_receipt_digest(parts)
            .unwrap()
            .bytes();
        encode(parts)
    }

    fn bind_exchange_from_parts(
        presented_parts: BootPrivateHandoffParts,
    ) -> (
        [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
    ) {
        let presented = encode(presented_parts);
        let presented_view = BootPrivateHandoffPage::parse_digest_verified(&presented).unwrap();
        let request =
            encode_bind_generation_request(presented_view, BootGenerationId::new(1).unwrap())
                .unwrap()
                .bytes;
        let request_page = BootPrivateHandoffPage::parse_digest_verified(&request)
            .unwrap()
            .page();
        let facts = BootInventoryBindingFacts::new(
            request_page.boot_generation(),
            request_page.boot_attempt(),
            request_page.physical_slot_generation(),
            request_page.source_lease_epoch(),
            request_page.bundle_digest(),
            request_page.machine_policy_digest(),
            request_page.block_resource_digest(),
            request_page.inventory_digest(),
            request_page.resource_operation_floor(),
            request_page.inventory_transition_sequence() + 1,
            1_000_003,
        )
        .unwrap()
        .with_m1_local_source(request_page.m1_local_source())
        .unwrap();
        let mut response = request_page.parts();
        response.owner = HandoffOwner::HiveBase;
        response.status = HandoffStatus::Success;
        response.correlation_digest = request_page.message_digest();
        response.inventory_transition_sequence = facts.inventory_transition_sequence();
        response.binding_digest = facts.binding_digest();
        (presented, request, encode_success(response))
    }

    pub(crate) fn clock_rate_protected_roundtrip(facts: BootInventoryBindingFacts)
        -> BootInventoryBoundReceipt {
        let mut parts = presented_parts();
        parts.boot_attempt = facts.boot_attempt();
        parts.physical_slot_generation = facts.physical_slot_generation();
        parts.source_lease_epoch = facts.source_lease_epoch();
        parts.bundle_digest = facts.bundle_digest();
        parts.machine_policy_digest = facts.machine_policy_digest();
        parts.block_resource_digest = facts.block_resource_digest();
        parts.inventory_digest = facts.inventory_digest();
        parts.resource_operation_floor = facts.resource_operation_floor();
        parts.inventory_transition_sequence = facts.inventory_transition_sequence() - 1;
        parts.timebase_frequency = facts.timebase_frequency();
        let presented = encode(parts);
        let request = encode_bind_generation_request(
            BootPrivateHandoffPage::parse_digest_verified(&presented).unwrap(),
            BootGenerationId::new(facts.boot_generation()).unwrap())
            .unwrap()
            .bytes;
        let request_page = BootPrivateHandoffPage::parse_digest_verified(&request).unwrap().page();
        let mut response = request_page.parts();
        response.owner = HandoffOwner::HiveBase;
        response.status = HandoffStatus::Success;
        response.correlation_digest = request_page.message_digest();
        response.inventory_transition_sequence = facts.inventory_transition_sequence();
        response.binding_digest = facts.binding_digest();
        let bytes = encode_success(response);
        let request_view = BootPrivateHandoffPage::parse_digest_verified(&request).unwrap();
        let receipt = BootInventoryBoundReceipt::from_private_response(
            BootPrivateHandoffPage::parse_digest_verified(&presented).unwrap(),
            request_view.page(),
            request_view.page().message_digest(),
            BootPrivateHandoffPage::parse_digest_verified(&bytes).unwrap()).unwrap();
        assert_eq!(receipt.facts(), facts);
        response.timebase_frequency += 1;
        let tampered = encode_success(response);
        assert!(BootInventoryBoundReceipt::from_private_response(
            BootPrivateHandoffPage::parse_digest_verified(&presented).unwrap(),
            request_view.page(),
            request_view.page().message_digest(),
            BootPrivateHandoffPage::parse_digest_verified(&tampered).unwrap()).is_none());
        response.timebase_frequency = 0;
        assert!(BootPrivateHandoffPage::new(response).is_err());
        receipt
    }

    fn bind_exchange() -> (
        [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
    ) {
        bind_exchange_from_parts(presented_parts())
    }

    #[test]
    fn bind_request_and_receipt_retain_the_complete_correlation_chain() {
        let (presented, request, response) = bind_exchange();
        let presented_view = BootPrivateHandoffPage::parse_digest_verified(&presented).unwrap();
        let request_view = BootPrivateHandoffPage::parse_digest_verified(&request).unwrap();
        let response_view = BootPrivateHandoffPage::parse_digest_verified(&response).unwrap();
        let receipt = BootInventoryBoundReceipt::from_private_response(
            presented_view,
            request_view.page(),
            request_view.page().message_digest(),
            response_view,
        )
        .unwrap();
        assert_eq!(receipt.facts().boot_generation(), 1);
        assert_eq!(receipt.bundle_bytes(), 4096);
        assert_eq!(receipt.generation_sequence(), 13);
        assert_eq!(receipt.trust_policy_epoch(), 14);
        assert_eq!(receipt.source_window_id(), 15);
        assert_eq!(receipt.source_window_bytes(), 4096);
        assert_eq!(receipt.handoff_sequence(), 2);
        assert_eq!(receipt.facts().inventory_transition_sequence(), 11);
        assert_ne!(receipt.response_receipt_digest(), [0; 32]);
        assert_ne!(receipt.response_message_digest(), [0; 32]);
    }

    #[test]
    fn equal_shaped_bind_response_with_wrong_binding_or_correlation_is_rejected() {
        let (presented, request, response) = bind_exchange();
        let mut parts = BootPrivateHandoffPage::parse_digest_verified(&response)
            .unwrap()
            .page()
            .parts();
        parts.binding_digest[0] ^= 1;
        let wrong_binding = encode_success(parts);
        let request_view = BootPrivateHandoffPage::parse_digest_verified(&request).unwrap();
        assert!(BootInventoryBoundReceipt::from_private_response(
            BootPrivateHandoffPage::parse_digest_verified(&presented).unwrap(),
            request_view.page(),
            request_view.page().message_digest(),
            BootPrivateHandoffPage::parse_digest_verified(&wrong_binding).unwrap(),
        )
        .is_none());

        let mut parts = BootPrivateHandoffPage::parse_digest_verified(&response)
            .unwrap()
            .page()
            .parts();
        parts.correlation_digest[0] ^= 1;
        let wrong_correlation = encode_success(parts);
        assert!(BootInventoryBoundReceipt::from_private_response(
            BootPrivateHandoffPage::parse_digest_verified(&presented).unwrap(),
            request_view.page(),
            request_view.page().message_digest(),
            BootPrivateHandoffPage::parse_digest_verified(&wrong_correlation).unwrap(),
        )
        .is_none());
    }

    fn bound_receipt() -> BootInventoryBoundReceipt {
        let (presented, request, response) = bind_exchange();
        let request_view = BootPrivateHandoffPage::parse_digest_verified(&request).unwrap();
        BootInventoryBoundReceipt::from_private_response(
            BootPrivateHandoffPage::parse_digest_verified(&presented).unwrap(),
            request_view.page(),
            request_view.page().message_digest(),
            BootPrivateHandoffPage::parse_digest_verified(&response).unwrap(),
        )
        .unwrap()
    }

    fn terminal_exchange(
        bound: BootInventoryBoundReceipt,
        operation: HandoffOperation,
    ) -> (
        [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
    ) {
        let operation_digest = match operation {
            HandoffOperation::CommitMaterialized => [0x41; 32],
            HandoffOperation::CommitRolledBack => [0x42; 32],
            _ => unreachable!(),
        };
        let root_set_digest = match operation {
            HandoffOperation::CommitMaterialized => [0x43; 32],
            HandoffOperation::CommitRolledBack => [0; 32],
            _ => unreachable!(),
        };
        let request_bytes =
            encode_terminal_request(bound, operation, operation_digest, root_set_digest)
                .unwrap()
                .bytes;
        let request_page = BootPrivateHandoffPage::parse_digest_verified(&request_bytes)
            .unwrap()
            .page();
        let mut response = request_page.parts();
        response.owner = HandoffOwner::HiveBase;
        response.status = HandoffStatus::Success;
        response.correlation_digest = request_page.message_digest();
        response.inventory_transition_sequence += 1;
        (request_bytes, encode_success(response))
    }

    struct CapturingExchange {
        response: Option<[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES]>,
        request: Option<[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES]>,
        calls: usize,
    }

    impl BootPrivateBindExchange for CapturingExchange {
        fn exchange(
            &mut self,
            request: &[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        ) -> Option<[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES]> {
            self.calls += 1;
            self.request = Some(*request);
            self.response
        }
    }

    fn m1_bound_receipt(identity: M1LocalSourceIdentity) -> BootInventoryBoundReceipt {
        let (presented, expected_request, response) =
            bind_exchange_from_parts(m1_presented_parts(identity));
        let presented_view = BootPrivateHandoffPage::parse_digest_verified(&presented).unwrap();
        let mut exchange = CapturingExchange {
            response: Some(response),
            request: None,
            calls: 0,
        };
        let bound = bind_inventory_generation(
            presented_view,
            BootGenerationId::new(1).unwrap(),
            &mut exchange,
        )
        .unwrap();
        assert_eq!(exchange.calls, 1);
        assert_eq!(exchange.request, Some(expected_request));
        let request = BootPrivateHandoffPage::parse_digest_verified(&expected_request)
            .unwrap()
            .page();
        assert_eq!(request.m1_local_source(), Some(identity));
        assert_eq!(
            request.correlation_digest(),
            presented_view.page().message_digest()
        );
        assert_eq!(bound.facts().m1_local_source(), Some(identity));
        bound
    }

    fn rollback_receipt(bound: BootInventoryBoundReceipt) -> BootGenerationRollbackReceipt {
        let facts = bound.facts();
        BootGenerationRollbackReceipt::from_materializer_cleanup(
            BootGenerationId::new(facts.boot_generation()).unwrap(),
            facts.bundle_digest(),
            facts.source_lease_epoch(),
            facts.m1_local_source(),
            0,
            0,
            0,
            0,
            0,
            [0x42; 32],
        )
        .unwrap()
    }

    #[test]
    fn rollback_client_emits_only_the_canonical_bound_request() {
        let bound = bound_receipt();
        let rollback = rollback_receipt(bound);
        let (_, response) = terminal_exchange(bound, HandoffOperation::CommitRolledBack);
        let mut exchange = CapturingExchange {
            response: Some(response),
            request: None,
            calls: 0,
        };
        let failed = rollback_inventory_generation(bound, rollback, &mut exchange).unwrap();
        assert_eq!(failed.bound(), bound);
        assert_eq!(
            failed.source_rollback().rollback_digest(),
            rollback.rollback_digest()
        );
        assert_eq!(exchange.calls, 1);
        let request = BootPrivateHandoffPage::parse_digest_verified(
            &exchange.request.expect("rollback request must be captured"),
        )
        .unwrap()
        .page();
        assert_eq!(request.operation(), HandoffOperation::CommitRolledBack);
        assert_eq!(request.operation_digest(), rollback.rollback_digest());
        assert_eq!(request.root_set_digest(), [0; 32]);
        assert_eq!(request.boot_generation(), rollback.generation().raw());
        assert_eq!(request.source_lease_epoch(), rollback.source_lease_epoch());
        assert_eq!(request.bundle_digest(), rollback.bundle_digest());
    }

    #[test]
    fn rollback_client_rejects_identity_or_response_drift() {
        let bound = bound_receipt();
        let exact = rollback_receipt(bound);
        for wrong in [
            BootGenerationRollbackReceipt::from_test(
                BootGenerationId::new(exact.generation().raw() + 1).unwrap(),
                exact.bundle_digest(),
                exact.source_lease_epoch(),
                exact.rollback_digest(),
            )
            .unwrap(),
            BootGenerationRollbackReceipt::from_test(
                exact.generation(),
                [0x99; 32],
                exact.source_lease_epoch(),
                exact.rollback_digest(),
            )
            .unwrap(),
            BootGenerationRollbackReceipt::from_test(
                exact.generation(),
                exact.bundle_digest(),
                exact.source_lease_epoch() + 1,
                exact.rollback_digest(),
            )
            .unwrap(),
        ] {
            let mut exchange = CapturingExchange {
                response: None,
                request: None,
                calls: 0,
            };
            assert_eq!(
                rollback_inventory_generation(bound, wrong, &mut exchange),
                Err(KernelStatus::StalePermit)
            );
            assert_eq!(exchange.calls, 0);
        }

        let (_, response) = terminal_exchange(bound, HandoffOperation::CommitRolledBack);
        for mutate in [0usize, 1] {
            let mut parts = BootPrivateHandoffPage::parse_digest_verified(&response)
                .unwrap()
                .page()
                .parts();
            if mutate == 0 {
                parts.operation_digest[0] ^= 1;
            } else {
                parts.correlation_digest[0] ^= 1;
            }
            let mut exchange = CapturingExchange {
                response: Some(encode_success(parts)),
                request: None,
                calls: 0,
            };
            assert_eq!(
                rollback_inventory_generation(bound, exact, &mut exchange),
                Err(KernelStatus::StalePermit)
            );
            assert_eq!(exchange.calls, 1);
        }
    }

    #[test]
    fn terminal_receipts_bind_bound_sequence_source_and_outcome() {
        let bound = bound_receipt();
        let (request, response) = terminal_exchange(bound, HandoffOperation::CommitMaterialized);
        let request_view = BootPrivateHandoffPage::parse_digest_verified(&request).unwrap();
        let response_view = BootPrivateHandoffPage::parse_digest_verified(&response).unwrap();
        let frozen = BootInventoryFrozenReceipt::from_private_response(
            bound,
            request_view.page(),
            request_view.page().message_digest(),
            response_view,
        )
        .unwrap();
        assert_eq!(frozen.bound(), bound);
        assert_eq!(frozen.terminal_transition_sequence(), 12);
        assert_eq!(frozen.source_release().operation_digest(), [0x41; 32]);
        assert_ne!(frozen.response_receipt_digest(), [0; 32]);

        let (request, response) = terminal_exchange(bound, HandoffOperation::CommitRolledBack);
        let request_view = BootPrivateHandoffPage::parse_digest_verified(&request).unwrap();
        let response_view = BootPrivateHandoffPage::parse_digest_verified(&response).unwrap();
        let failed = BootInventoryFailedReceipt::from_private_response(
            bound,
            request_view.page(),
            request_view.page().message_digest(),
            response_view,
        )
        .unwrap();
        assert_eq!(failed.bound(), bound);
        assert_eq!(failed.terminal_transition_sequence(), 12);
        assert_eq!(failed.source_rollback().rollback_digest(), [0x42; 32]);
    }

    #[test]
    fn terminal_receipt_rejects_stale_sequence_or_changed_presentation() {
        let bound = bound_receipt();
        let (request, response) = terminal_exchange(bound, HandoffOperation::CommitMaterialized);
        let request_view = BootPrivateHandoffPage::parse_digest_verified(&request).unwrap();

        let mut stale = BootPrivateHandoffPage::parse_digest_verified(&response)
            .unwrap()
            .page()
            .parts();
        stale.inventory_transition_sequence -= 1;
        let stale = encode_success(stale);
        let stale_view = BootPrivateHandoffPage::parse_digest_verified(&stale).unwrap();
        assert!(BootInventoryFrozenReceipt::from_private_response(
            bound,
            request_view.page(),
            request_view.page().message_digest(),
            stale_view
        )
        .is_none());

        let mut changed = BootPrivateHandoffPage::parse_digest_verified(&response)
            .unwrap()
            .page()
            .parts();
        changed.source_window_id += 1;
        let changed = encode_success(changed);
        let changed_view = BootPrivateHandoffPage::parse_digest_verified(&changed).unwrap();
        assert!(BootInventoryFrozenReceipt::from_private_response(
            bound,
            request_view.page(),
            request_view.page().message_digest(),
            changed_view
        )
        .is_none());

        let mut uncorrelated = BootPrivateHandoffPage::parse_digest_verified(&response)
            .unwrap()
            .page()
            .parts();
        uncorrelated.correlation_digest[0] ^= 1;
        let uncorrelated = encode_success(uncorrelated);
        let uncorrelated_view =
            BootPrivateHandoffPage::parse_digest_verified(&uncorrelated).unwrap();
        assert!(BootInventoryFrozenReceipt::from_private_response(
            bound,
            request_view.page(),
            request_view.page().message_digest(),
            uncorrelated_view
        )
        .is_none());

        let mut uncorrelated_request = request_view.page().parts();
        uncorrelated_request.correlation_digest[0] ^= 1;
        let uncorrelated_request = BootPrivateHandoffPage::new(uncorrelated_request)
            .unwrap()
            .encode()
            .unwrap();
        let uncorrelated_request =
            BootPrivateHandoffPage::parse_digest_verified(&uncorrelated_request).unwrap();
        let response_view = BootPrivateHandoffPage::parse_digest_verified(&response).unwrap();
        assert!(BootInventoryFrozenReceipt::from_private_response(
            bound,
            uncorrelated_request.page(),
            uncorrelated_request.page().message_digest(),
            response_view
        )
        .is_none());

        let (wrong_request, wrong_response) =
            terminal_exchange(bound, HandoffOperation::CommitRolledBack);
        let wrong_request = BootPrivateHandoffPage::parse_digest_verified(&wrong_request).unwrap();
        let wrong_response =
            BootPrivateHandoffPage::parse_digest_verified(&wrong_response).unwrap();
        assert!(BootInventoryFrozenReceipt::from_private_response(
            bound,
            wrong_request.page(),
            wrong_request.page().message_digest(),
            wrong_response
        )
        .is_none());
    }

    #[test]
    fn m1_source_bound_frozen_and_failed_clients_preserve_identity_and_rootset() {
        let identity = m1_identity(true, [0x51; 32], 11, 4096);
        let (presented, expected_bind_request, bind_response) =
            bind_exchange_from_parts(m1_presented_parts(identity));
        let presented_view = BootPrivateHandoffPage::parse_digest_verified(&presented).unwrap();
        let mut bind_exchange = CapturingExchange {
            response: Some(bind_response),
            request: None,
            calls: 0,
        };
        let bound = bind_inventory_generation(
            presented_view,
            BootGenerationId::new(1).unwrap(),
            &mut bind_exchange,
        )
        .unwrap();
        assert_eq!(bind_exchange.calls, 1);
        assert_eq!(bind_exchange.request, Some(expected_bind_request));
        assert_eq!(bound.facts().m1_local_source(), Some(identity));

        let root_set_digest = [0x43; 32];
        let (expected_freeze_request, freeze_response) =
            terminal_exchange(bound, HandoffOperation::CommitMaterialized);
        let mut freeze_exchange = CapturingExchange {
            response: Some(freeze_response),
            request: None,
            calls: 0,
        };
        let frozen =
            freeze_inventory_generation(bound, [0x41; 32], root_set_digest, &mut freeze_exchange)
                .unwrap();
        assert_eq!(freeze_exchange.calls, 1);
        assert_eq!(freeze_exchange.request, Some(expected_freeze_request));
        let freeze_request =
            BootPrivateHandoffPage::parse_digest_verified(&expected_freeze_request)
                .unwrap()
                .page();
        assert_eq!(freeze_request.m1_local_source(), Some(identity));
        assert_eq!(freeze_request.root_set_digest(), root_set_digest);
        assert_eq!(frozen.bound().facts().m1_local_source(), Some(identity));
        assert_eq!(frozen.source_release().m1_local_source(), Some(identity));
        assert_eq!(frozen.source_release().root_set_digest(), root_set_digest);
        assert_eq!(
            frozen.source_release().bundle_digest(),
            identity.local_digest()
        );

        let rollback = rollback_receipt(bound);
        assert_eq!(rollback.m1_local_source(), Some(identity));
        let (expected_rollback_request, rollback_response) =
            terminal_exchange(bound, HandoffOperation::CommitRolledBack);
        let mut rollback_exchange = CapturingExchange {
            response: Some(rollback_response),
            request: None,
            calls: 0,
        };
        let failed =
            rollback_inventory_generation(bound, rollback, &mut rollback_exchange).unwrap();
        assert_eq!(rollback_exchange.calls, 1);
        assert_eq!(rollback_exchange.request, Some(expected_rollback_request));
        let rollback_request =
            BootPrivateHandoffPage::parse_digest_verified(&expected_rollback_request)
                .unwrap()
                .page();
        assert_eq!(rollback_request.m1_local_source(), Some(identity));
        assert_eq!(rollback_request.root_set_digest(), [0; 32]);
        assert_eq!(failed.bound().facts().m1_local_source(), Some(identity));
        assert_eq!(failed.source_rollback().m1_local_source(), Some(identity));
        assert_eq!(
            failed.source_rollback().bundle_digest(),
            identity.local_digest()
        );
        assert_eq!(
            failed.source_rollback().rollback_digest(),
            rollback.rollback_digest()
        );
    }

    #[test]
    fn m1_bind_and_terminal_clients_reject_legal_identity_cross_wires_and_downgrade() {
        let identity = m1_identity(true, [0x51; 32], 11, 4096);
        let alternate_identities = [
            m1_identity(false, [0x51; 32], 12, 8192),
            m1_identity(true, [0x91; 32], 11, 4096),
            m1_identity(false, [0x51; 32], 11, 12288),
        ];

        for alternate in alternate_identities {
            let (presented, expected_request, response) =
                bind_exchange_from_parts(m1_presented_parts(identity));
            let mut response_parts = BootPrivateHandoffPage::parse_digest_verified(&response)
                .unwrap()
                .page()
                .parts();
            response_parts.m1_local_source = Some(alternate);
            response_parts.binding_digest = BootInventoryBindingFacts::new(
                response_parts.boot_generation,
                response_parts.boot_attempt,
                response_parts.physical_slot_generation,
                response_parts.source_lease_epoch,
                response_parts.bundle_digest,
                response_parts.machine_policy_digest,
                response_parts.block_resource_digest,
                response_parts.inventory_digest,
                response_parts.resource_operation_floor,
                response_parts.inventory_transition_sequence,
                1_000_003,
            )
            .unwrap()
            .with_m1_local_source(Some(alternate))
            .unwrap()
            .binding_digest();
            let response = encode_success(response_parts);
            let mut exchange = CapturingExchange {
                response: Some(response),
                request: None,
                calls: 0,
            };
            assert_eq!(
                bind_inventory_generation(
                    BootPrivateHandoffPage::parse_digest_verified(&presented).unwrap(),
                    BootGenerationId::new(1).unwrap(),
                    &mut exchange,
                ),
                Err(KernelStatus::StalePermit),
                "Bound must reject a valid but different VM/workspace/source identity"
            );
            assert_eq!(exchange.calls, 1);
            assert_eq!(exchange.request, Some(expected_request));

            let bound = m1_bound_receipt(identity);
            let (_, response) = terminal_exchange(bound, HandoffOperation::CommitMaterialized);
            let mut response_parts = BootPrivateHandoffPage::parse_digest_verified(&response)
                .unwrap()
                .page()
                .parts();
            response_parts.m1_local_source = Some(alternate);
            let mut exchange = CapturingExchange {
                response: Some(encode_success(response_parts)),
                request: None,
                calls: 0,
            };
            assert_eq!(
                freeze_inventory_generation(bound, [0x41; 32], [0x43; 32], &mut exchange),
                Err(KernelStatus::StalePermit),
                "terminal response must match the exact Bound identity"
            );
            assert_eq!(exchange.calls, 1);

            let (_, response) = terminal_exchange(bound, HandoffOperation::CommitRolledBack);
            let mut response_parts = BootPrivateHandoffPage::parse_digest_verified(&response)
                .unwrap()
                .page()
                .parts();
            response_parts.m1_local_source = Some(alternate);
            let rollback = rollback_receipt(bound);
            let mut exchange = CapturingExchange {
                response: Some(encode_success(response_parts)),
                request: None,
                calls: 0,
            };
            assert_eq!(
                rollback_inventory_generation(bound, rollback, &mut exchange),
                Err(KernelStatus::StalePermit),
                "Failed response must retain the exact Bound identity"
            );
            assert_eq!(exchange.calls, 1);
        }

        let bound = m1_bound_receipt(identity);
        for operation in [
            HandoffOperation::CommitMaterialized,
            HandoffOperation::CommitRolledBack,
        ] {
            let (_, response) = terminal_exchange(bound, operation);
            let mut response_parts = BootPrivateHandoffPage::parse_digest_verified(&response)
                .unwrap()
                .page()
                .parts();
            response_parts.m1_local_source = None;
            let mut exchange = CapturingExchange {
                response: Some(encode_success(response_parts)),
                request: None,
                calls: 0,
            };
            let result = match operation {
                HandoffOperation::CommitMaterialized => {
                    freeze_inventory_generation(bound, [0x41; 32], [0x43; 32], &mut exchange)
                        .map(|_| ())
                }
                HandoffOperation::CommitRolledBack => {
                    rollback_inventory_generation(bound, rollback_receipt(bound), &mut exchange)
                        .map(|_| ())
                }
                _ => unreachable!(),
            };
            assert_eq!(result, Err(KernelStatus::StalePermit));
            assert_eq!(exchange.calls, 1);
        }
    }
}
