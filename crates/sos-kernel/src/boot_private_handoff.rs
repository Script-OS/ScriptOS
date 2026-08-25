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
        response: BootPrivateHandoffDigestVerifiedView<'_>,
    ) -> Option<Self> {
        let page = response.page();
        if !matches_terminal_response(bound, page, HandoffOperation::CommitMaterialized) {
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
        response: BootPrivateHandoffDigestVerifiedView<'_>,
    ) -> Option<Self> {
        let page = response.page();
        if !matches_terminal_response(bound, page, HandoffOperation::CommitRolledBack) {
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
    page: shared::boot_private_handoff::BootPrivateHandoffPage,
    operation: HandoffOperation,
) -> bool {
    let facts = bound.facts();
    let Some(terminal_sequence) = facts.inventory_transition_sequence().checked_add(1) else {
        return false;
    };
    page.owner() == HandoffOwner::HiveBase
        && page.operation() == operation
        && page.status() == HandoffStatus::Success
        && page.boot_generation() == facts.boot_generation()
        && page.boot_attempt() == facts.boot_attempt()
        && page.physical_slot_generation() == facts.physical_slot_generation()
        && page.source_lease_epoch() == facts.source_lease_epoch()
        && page.bundle_bytes() == bound.bundle_bytes()
        && page.generation_sequence() == bound.generation_sequence()
        && page.trust_policy_epoch() == bound.trust_policy_epoch()
        && page.source_window_id() == bound.source_window_id()
        && page.source_window_bytes() == bound.source_window_bytes()
        && page.resource_operation_floor() == facts.resource_operation_floor()
        && page.inventory_transition_sequence() == terminal_sequence
        && page.bundle_digest() == facts.bundle_digest()
        && page.machine_policy_digest() == facts.machine_policy_digest()
        && page.block_resource_digest() == facts.block_resource_digest()
        && page.inventory_digest() == facts.inventory_digest()
        && page.binding_digest() == bound.binding_digest()
        && page.correlation_digest() == bound.response_message_digest()
        && boot_private_handoff_success_receipt_digest(page.parts()).map(|digest| digest.bytes())
            == Some(page.receipt_digest())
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

    fn terminal_parts(
        bound: BootInventoryBoundReceipt,
        operation: HandoffOperation,
    ) -> BootPrivateHandoffParts {
        let mut parts = response_parts();
        parts.operation = operation;
        parts.sequence += 1;
        parts.correlation_digest = bound.response_message_digest();
        parts.inventory_transition_sequence += 1;
        parts.operation_digest = match operation {
            HandoffOperation::CommitMaterialized => [0x41; 32],
            HandoffOperation::CommitRolledBack => [0x42; 32],
            _ => unreachable!(),
        };
        parts
    }

    #[test]
    fn terminal_receipts_bind_bound_sequence_source_and_outcome() {
        let bound = bound_receipt();
        let bytes = parse(terminal_parts(bound, HandoffOperation::CommitMaterialized));
        let view = BootPrivateHandoffPage::parse_digest_verified(&bytes).unwrap();
        let frozen = BootInventoryFrozenReceipt::from_private_response(bound, view).unwrap();
        assert_eq!(frozen.bound(), bound);
        assert_eq!(frozen.terminal_transition_sequence(), 11);
        assert_eq!(frozen.source_release().root_set_digest(), [0x41; 32]);
        assert_ne!(frozen.response_receipt_digest(), [0; 32]);

        let bytes = parse(terminal_parts(bound, HandoffOperation::CommitRolledBack));
        let view = BootPrivateHandoffPage::parse_digest_verified(&bytes).unwrap();
        let failed = BootInventoryFailedReceipt::from_private_response(bound, view).unwrap();
        assert_eq!(failed.bound(), bound);
        assert_eq!(failed.terminal_transition_sequence(), 11);
        assert_eq!(failed.source_rollback().rollback_digest(), [0x42; 32]);
    }

    #[test]
    fn terminal_receipt_rejects_stale_sequence_or_changed_presentation() {
        let bound = bound_receipt();
        let mut stale = terminal_parts(bound, HandoffOperation::CommitMaterialized);
        stale.inventory_transition_sequence -= 1;
        let bytes = parse(stale);
        let view = BootPrivateHandoffPage::parse_digest_verified(&bytes).unwrap();
        assert!(BootInventoryFrozenReceipt::from_private_response(bound, view).is_none());

        let mut changed = terminal_parts(bound, HandoffOperation::CommitMaterialized);
        changed.source_window_id += 1;
        let bytes = parse(changed);
        let view = BootPrivateHandoffPage::parse_digest_verified(&bytes).unwrap();
        assert!(BootInventoryFrozenReceipt::from_private_response(bound, view).is_none());

        let mut uncorrelated = terminal_parts(bound, HandoffOperation::CommitMaterialized);
        uncorrelated.correlation_digest[0] ^= 1;
        let bytes = parse(uncorrelated);
        let view = BootPrivateHandoffPage::parse_digest_verified(&bytes).unwrap();
        assert!(BootInventoryFrozenReceipt::from_private_response(bound, view).is_none());

        let bytes = parse(terminal_parts(bound, HandoffOperation::CommitRolledBack));
        let view = BootPrivateHandoffPage::parse_digest_verified(&bytes).unwrap();
        assert!(BootInventoryFrozenReceipt::from_private_response(bound, view).is_none());
    }
}
