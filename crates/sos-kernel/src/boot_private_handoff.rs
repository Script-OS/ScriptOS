//! SoS-side typed observations from the kernel-private HiveBase boot handoff.
//!
//! Digest verification only proves canonical page integrity. The future production exchange
//! entry must additionally prove the private page/aperture mapping, SYSTEM boot workspace, VS
//! trap provenance and response correlation before calling these constructors. No value in this
//! module is a capability or a Native ABI type.

#![allow(dead_code)]

use shared::boot_bundle::{BootBundleSourceReleaseReceipt, BootBundleSourceRollbackReceipt};
use shared::boot_private_handoff::{
    boot_private_handoff_success_receipt_digest, BootInventoryBindingFacts,
    BootPrivateHandoffDigestVerifiedView, HandoffOperation, HandoffOwner, HandoffStatus,
};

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
    /// Consume only a response already copied from the private mailbox and digest-verified.
    /// Channel authentication and correlation remain obligations of the enclosing session.
    pub(crate) fn from_private_response(
        response: BootPrivateHandoffDigestVerifiedView<'_>,
    ) -> Option<Self> {
        let page = response.page();
        if page.owner() != HandoffOwner::HiveBase
            || page.operation() != HandoffOperation::BindGeneration
            || page.status() != HandoffStatus::Success
        {
            return None;
        }
        let facts = BootInventoryBindingFacts::new(
            page.boot_generation(),
            page.boot_attempt(),
            page.physical_slot_generation(),
            page.source_lease_epoch(),
            page.bundle_digest(),
            page.machine_policy_digest(),
            page.block_resource_digest(),
            page.inventory_digest(),
            page.resource_operation_floor(),
            page.inventory_transition_sequence(),
        )?;
        let binding_digest = facts.binding_digest();
        if binding_digest != page.binding_digest()
            || boot_private_handoff_success_receipt_digest(page.parts())
                .map(|digest| digest.bytes())
                != Some(page.receipt_digest())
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
        request: BootPrivateHandoffDigestVerifiedView<'_>,
        response: BootPrivateHandoffDigestVerifiedView<'_>,
    ) -> Option<Self> {
        let request = request.page();
        let page = response.page();
        if !matches_terminal_response(bound, request, page, HandoffOperation::CommitMaterialized) {
            return None;
        }
        let source_release = BootBundleSourceReleaseReceipt::new(
            page.boot_attempt(),
            page.physical_slot_generation(),
            page.source_lease_epoch(),
            page.boot_generation(),
            page.bundle_digest(),
            page.operation_digest(),
        )?;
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
        if source_release.boot_attempt() != facts.boot_attempt()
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
        request: BootPrivateHandoffDigestVerifiedView<'_>,
        response: BootPrivateHandoffDigestVerifiedView<'_>,
    ) -> Option<Self> {
        let request = request.page();
        let page = response.page();
        if !matches_terminal_response(bound, request, page, HandoffOperation::CommitRolledBack) {
            return None;
        }
        let source_rollback = BootBundleSourceRollbackReceipt::new(
            page.boot_attempt(),
            page.physical_slot_generation(),
            page.source_lease_epoch(),
            page.boot_generation(),
            page.bundle_digest(),
            page.operation_digest(),
        )?;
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
        if source_rollback.boot_attempt() != facts.boot_attempt()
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
    request: shared::boot_private_handoff::BootPrivateHandoffPage,
    response: shared::boot_private_handoff::BootPrivateHandoffPage,
    operation: HandoffOperation,
) -> bool {
    let facts = bound.facts();
    let Some(terminal_sequence) = facts.inventory_transition_sequence().checked_add(1) else {
        return false;
    };
    let Some(handoff_sequence) = bound.handoff_sequence().checked_add(1) else {
        return false;
    };
    request.owner() == HandoffOwner::SoS
        && request.operation() == operation
        && request.status() == HandoffStatus::Request
        && request.sequence() == handoff_sequence
        && request.correlation_digest() == bound.response_message_digest()
        && request.boot_generation() == facts.boot_generation()
        && request.boot_attempt() == facts.boot_attempt()
        && request.physical_slot_generation() == facts.physical_slot_generation()
        && request.source_lease_epoch() == facts.source_lease_epoch()
        && request.bundle_bytes() == bound.bundle_bytes()
        && request.generation_sequence() == bound.generation_sequence()
        && request.trust_policy_epoch() == bound.trust_policy_epoch()
        && request.source_window_id() == bound.source_window_id()
        && request.source_window_bytes() == bound.source_window_bytes()
        && request.resource_operation_floor() == facts.resource_operation_floor()
        && request.inventory_transition_sequence() == facts.inventory_transition_sequence()
        && request.bundle_digest() == facts.bundle_digest()
        && request.machine_policy_digest() == facts.machine_policy_digest()
        && request.block_resource_digest() == facts.block_resource_digest()
        && request.inventory_digest() == facts.inventory_digest()
        && request.binding_digest() == bound.binding_digest()
        && response.owner() == HandoffOwner::HiveBase
        && response.operation() == operation
        && response.status() == HandoffStatus::Success
        && response.sequence() == request.sequence()
        && response.correlation_digest() == request.message_digest()
        && response.boot_generation() == request.boot_generation()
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
mod tests {
    extern crate std;

    use super::*;
    use shared::boot_private_handoff::{
        BootPrivateHandoffPage, BootPrivateHandoffParts, BOOT_PRIVATE_HANDOFF_PAGE_BYTES,
    };

    fn response_parts() -> BootPrivateHandoffParts {
        let facts =
            BootInventoryBindingFacts::new(1, 2, 3, 4, [5; 32], [6; 32], [7; 32], [8; 32], 9, 10)
                .unwrap();
        BootPrivateHandoffParts {
            owner: HandoffOwner::HiveBase,
            operation: HandoffOperation::BindGeneration,
            status: HandoffStatus::Success,
            sequence: 11,
            correlation_digest: [12; 32],
            boot_attempt: facts.boot_attempt(),
            physical_slot_generation: facts.physical_slot_generation(),
            source_lease_epoch: facts.source_lease_epoch(),
            bundle_bytes: 4096,
            generation_sequence: 13,
            trust_policy_epoch: 14,
            source_window_id: 15,
            source_window_bytes: 4096,
            boot_generation: facts.boot_generation(),
            resource_operation_floor: facts.resource_operation_floor(),
            inventory_transition_sequence: facts.inventory_transition_sequence(),
            bundle_digest: facts.bundle_digest(),
            machine_policy_digest: facts.machine_policy_digest(),
            block_resource_digest: facts.block_resource_digest(),
            inventory_digest: facts.inventory_digest(),
            binding_digest: facts.binding_digest(),
            operation_digest: [0; 32],
            receipt_digest: [0; 32],
            failure_reason: 0,
            root_set_digest: [0; 32],
        }
    }

    fn parse(mut parts: BootPrivateHandoffParts) -> [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES] {
        parts.receipt_digest = boot_private_handoff_success_receipt_digest(parts)
            .unwrap()
            .bytes();
        BootPrivateHandoffPage::new(parts)
            .unwrap()
            .encode()
            .unwrap()
    }

    #[test]
    fn bound_receipt_recomputes_binding_and_retains_exact_response() {
        let bytes = parse(response_parts());
        let view = BootPrivateHandoffPage::parse_digest_verified(&bytes).unwrap();
        let receipt = BootInventoryBoundReceipt::from_private_response(view).unwrap();
        assert_eq!(receipt.facts().boot_generation(), 1);
        assert_eq!(receipt.bundle_bytes(), 4096);
        assert_eq!(receipt.generation_sequence(), 13);
        assert_eq!(receipt.trust_policy_epoch(), 14);
        assert_eq!(receipt.source_window_id(), 15);
        assert_eq!(receipt.source_window_bytes(), 4096);
        assert_eq!(receipt.handoff_sequence(), 11);
        assert_ne!(receipt.response_receipt_digest(), [0; 32]);
        assert_ne!(receipt.response_message_digest(), [0; 32]);
    }

    #[test]
    fn equal_shaped_response_with_wrong_binding_digest_is_rejected() {
        let mut parts = response_parts();
        parts.binding_digest[0] ^= 1;
        let bytes = parse(parts);
        let view = BootPrivateHandoffPage::parse_digest_verified(&bytes).unwrap();
        assert!(BootInventoryBoundReceipt::from_private_response(view).is_none());
    }

    fn bound_receipt() -> BootInventoryBoundReceipt {
        let bytes = parse(response_parts());
        let view = BootPrivateHandoffPage::parse_digest_verified(&bytes).unwrap();
        BootInventoryBoundReceipt::from_private_response(view).unwrap()
    }

    fn terminal_exchange(
        bound: BootInventoryBoundReceipt,
        operation: HandoffOperation,
    ) -> (
        [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
    ) {
        let mut request = response_parts();
        request.owner = HandoffOwner::SoS;
        request.operation = operation;
        request.status = HandoffStatus::Request;
        request.sequence += 1;
        request.correlation_digest = bound.response_message_digest();
        request.operation_digest = match operation {
            HandoffOperation::CommitMaterialized => [0x41; 32],
            HandoffOperation::CommitRolledBack => [0x42; 32],
            _ => unreachable!(),
        };
        request.root_set_digest = match operation {
            HandoffOperation::CommitMaterialized => [0x43; 32],
            HandoffOperation::CommitRolledBack => [0; 32],
            _ => unreachable!(),
        };
        request.receipt_digest = [0; 32];
        let request_bytes = BootPrivateHandoffPage::new(request)
            .unwrap()
            .encode()
            .unwrap();
        let request_page = BootPrivateHandoffPage::parse_digest_verified(&request_bytes)
            .unwrap()
            .page();
        let mut response = request;
        response.owner = HandoffOwner::HiveBase;
        response.status = HandoffStatus::Success;
        response.correlation_digest = request_page.message_digest();
        response.inventory_transition_sequence += 1;
        (request_bytes, parse(response))
    }

    #[test]
    fn terminal_receipts_bind_bound_sequence_source_and_outcome() {
        let bound = bound_receipt();
        let (request, response) = terminal_exchange(bound, HandoffOperation::CommitMaterialized);
        let request_view = BootPrivateHandoffPage::parse_digest_verified(&request).unwrap();
        let response_view = BootPrivateHandoffPage::parse_digest_verified(&response).unwrap();
        let frozen =
            BootInventoryFrozenReceipt::from_private_response(bound, request_view, response_view)
                .unwrap();
        assert_eq!(frozen.bound(), bound);
        assert_eq!(frozen.terminal_transition_sequence(), 11);
        assert_eq!(frozen.source_release().operation_digest(), [0x41; 32]);
        assert_ne!(frozen.response_receipt_digest(), [0; 32]);

        let (request, response) = terminal_exchange(bound, HandoffOperation::CommitRolledBack);
        let request_view = BootPrivateHandoffPage::parse_digest_verified(&request).unwrap();
        let response_view = BootPrivateHandoffPage::parse_digest_verified(&response).unwrap();
        let failed =
            BootInventoryFailedReceipt::from_private_response(bound, request_view, response_view)
                .unwrap();
        assert_eq!(failed.bound(), bound);
        assert_eq!(failed.terminal_transition_sequence(), 11);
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
        let stale = parse(stale);
        let stale_view = BootPrivateHandoffPage::parse_digest_verified(&stale).unwrap();
        assert!(
            BootInventoryFrozenReceipt::from_private_response(bound, request_view, stale_view)
                .is_none()
        );

        let mut changed = BootPrivateHandoffPage::parse_digest_verified(&response)
            .unwrap()
            .page()
            .parts();
        changed.source_window_id += 1;
        let changed = parse(changed);
        let changed_view = BootPrivateHandoffPage::parse_digest_verified(&changed).unwrap();
        assert!(BootInventoryFrozenReceipt::from_private_response(
            bound,
            request_view,
            changed_view
        )
        .is_none());

        let mut uncorrelated = BootPrivateHandoffPage::parse_digest_verified(&response)
            .unwrap()
            .page()
            .parts();
        uncorrelated.correlation_digest[0] ^= 1;
        let uncorrelated = parse(uncorrelated);
        let uncorrelated_view =
            BootPrivateHandoffPage::parse_digest_verified(&uncorrelated).unwrap();
        assert!(BootInventoryFrozenReceipt::from_private_response(
            bound,
            request_view,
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
            uncorrelated_request,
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
            wrong_request,
            wrong_response
        )
        .is_none());
    }
}
