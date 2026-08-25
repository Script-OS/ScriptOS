//! SoS-side typed observations from the kernel-private HiveBase boot handoff.
//!
//! Digest verification only proves canonical page integrity. The future production exchange
//! entry must additionally prove the private page/aperture mapping, SYSTEM boot workspace, VS
//! trap provenance and response correlation before calling these constructors. No value in this
//! module is a capability or a Native ABI type.

#![allow(dead_code)]

use shared::boot_private_handoff::{
    BootInventoryBindingFacts, BootPrivateHandoffDigestVerifiedView, HandoffOperation,
    HandoffOwner, HandoffStatus,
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
        if binding_digest != page.binding_digest() {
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
            receipt_digest: [16; 32],
            failure_reason: 0,
        }
    }

    fn parse(parts: BootPrivateHandoffParts) -> [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES] {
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
        assert_eq!(receipt.response_receipt_digest(), [16; 32]);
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
}
