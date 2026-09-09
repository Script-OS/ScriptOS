//! Ordinary interface resource-policy composition over complete operation sets.
//!
//! This pure producer step checks request-contract compatibility and resource
//! ceilings. It neither authenticates a grant source nor installs a PolicySetSeal.
use crate::interface_contract::InterfaceContract;
use crate::invocation_policy::{
    invocation_policy_rules_are_canonical, InvocationBudgetProfile, InvocationCallKind,
    InvocationPolicyRuleProfile,
};
use crate::kernel_abi::{InvokeMode, OperationId};

/// Deployment ceilings for one exact dispatch key. These are policy inputs,
/// not physical capacity facts, current usage counters or live reservations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperationResourceLimits {
    pub operation: OperationId,
    pub mode: InvokeMode,
    pub call_kind: InvocationCallKind,
    /// Maximum duration in the policy's tick unit, not an AbsoluteDeadline.
    pub maximum_call_ticks: u64,
    pub maximum_reservation: InvocationBudgetProfile,
    pub per_origin_outstanding_limit: u32,
    pub per_origin_budget_limit: InvocationBudgetProfile,
    pub maximum_delegation_depth: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Coverage,
    Rules,
    Contract,
    Resources,
    OutputTooSmall,
}

/// Resolve every declared operation, in canonical dispatch-key order. The
/// candidate's operation cost and required per-call reservation remain exact.
/// Only allowed ceilings shrink; an unsatisfied demand rejects the entire set.
///
/// Request/attachment choices must already fit the interface; no missing rule
/// is interpreted as a default or deny-all rule. All operations share the tightest
/// per-origin cumulative ceilings, as required by the kernel charge domain.
/// Capability-policy intersection,
/// source authorization, reply checking, aggregate provider/workspace admission
/// and the current generation's registry capacity are separate required steps.
/// On error, all output entries remain unchanged; success leaves the tail intact.
pub fn resolve_resources(
    contract: &InterfaceContract<'_>,
    candidates: &[InvocationPolicyRuleProfile],
    limits: &[OperationResourceLimits],
    output: &mut [InvocationPolicyRuleProfile],
) -> Result<usize, Error> {
    let count = contract.operation_count();
    if candidates.len() != count || limits.len() != count {
        return Err(Error::Coverage);
    }
    if !invocation_policy_rules_are_canonical(candidates) {
        return Err(Error::Rules);
    }
    if output.len() < count {
        return Err(Error::OutputTooSmall);
    }
    let mut common_outstanding = u32::MAX;
    let mut common_budget = InvocationBudgetProfile::new(u64::MAX, u64::MAX, u64::MAX, u64::MAX);
    // Preflight the entire set before writing. Inputs are immutable and the
    // write pass only repeats the bounded arithmetic; no allocation or scratch
    // registry is needed to preserve failure atomicity.
    for (i, (&candidate, &limit)) in candidates.iter().zip(limits).enumerate() {
        if candidate.canonical_key() != (limit.operation.0, limit.mode as u8, limit.call_kind as u8)
        {
            return Err(Error::Coverage);
        }
        if !contract
            .operation(i)
            .unwrap()
            .allows_request_policy(&candidate)
        {
            return Err(Error::Contract);
        }
        common_outstanding = common_outstanding
            .min(candidate.decision.per_origin_outstanding_limit)
            .min(limit.per_origin_outstanding_limit);
        common_budget = budget_min(common_budget, candidate.decision.per_origin_budget_limit);
        common_budget = budget_min(common_budget, limit.per_origin_budget_limit);
    }
    for (&candidate, &limit) in candidates.iter().zip(limits) {
        let effective = narrow(candidate, limit);
        if !candidate
            .decision
            .reservation
            .fits_within(limit.maximum_reservation)
            || !candidate.decision.reservation.fits_within(common_budget)
            || common_outstanding == 0
            || !effective.is_well_formed()
        {
            return Err(Error::Resources);
        }
    }
    for (i, (&candidate, &limit)) in candidates.iter().zip(limits).enumerate() {
        let mut effective = narrow(candidate, limit);
        effective.decision.per_origin_outstanding_limit = common_outstanding;
        effective.decision.per_origin_budget_limit = common_budget;
        output[i] = effective;
    }
    Ok(count)
}

/// Intersect one provider policy and one client policy over a complete
/// operation set. Costs, reservations and bulk semantics must agree exactly;
/// request shapes, attachment permissions and ceilings can only narrow. Every
/// operation shares the resulting per-origin cumulative ceilings. This performs
/// no source authentication or installation. Failure leaves all output unchanged;
/// success leaves the tail intact.
pub fn intersect_provider_policy(
    contract: &InterfaceContract<'_>,
    provider: &[InvocationPolicyRuleProfile],
    client: &[InvocationPolicyRuleProfile],
    output: &mut [InvocationPolicyRuleProfile],
) -> Result<usize, Error> {
    let count = contract.operation_count();
    if provider.len() != count || client.len() != count {
        return Err(Error::Coverage);
    }
    if !invocation_policy_rules_are_canonical(provider)
        || !invocation_policy_rules_are_canonical(client)
    {
        return Err(Error::Rules);
    }
    if output.len() < count {
        return Err(Error::OutputTooSmall);
    }
    let mut common_outstanding = u32::MAX;
    let mut common_budget = InvocationBudgetProfile::new(u64::MAX, u64::MAX, u64::MAX, u64::MAX);
    for i in 0..count {
        let left = provider[i];
        let right = client[i];
        let op = contract.operation(i).ok_or(Error::Coverage)?;
        if !op.allows_request_policy(&left) || !op.allows_request_policy(&right) {
            return Err(Error::Contract);
        }
        if left.decision.operation_units != right.decision.operation_units
            || left.decision.reservation != right.decision.reservation
            || left.decision.bulk_terminal_disposition != right.decision.bulk_terminal_disposition
        {
            return Err(Error::Contract);
        }
        if merge_rule(left, right).is_none() {
            return Err(Error::Resources);
        }
        common_outstanding = common_outstanding
            .min(left.decision.per_origin_outstanding_limit)
            .min(right.decision.per_origin_outstanding_limit);
        common_budget = budget_min(common_budget, left.decision.per_origin_budget_limit);
        common_budget = budget_min(common_budget, right.decision.per_origin_budget_limit);
    }
    for i in 0..count {
        let mut merged = merge_rule(provider[i], client[i]).ok_or(Error::Resources)?;
        merged.decision.per_origin_outstanding_limit = common_outstanding;
        merged.decision.per_origin_budget_limit = common_budget;
        if common_outstanding == 0
            || !merged.decision.reservation.fits_within(common_budget)
            || !merged.is_well_formed()
        {
            return Err(Error::Resources);
        }
    }
    for i in 0..count {
        // The immutable inputs passed the same merge above; this tail has no
        // remaining fallible work after the first output write.
        let mut merged = merge_rule(provider[i], client[i]).expect("preflighted provider policy");
        merged.decision.per_origin_outstanding_limit = common_outstanding;
        merged.decision.per_origin_budget_limit = common_budget;
        output[i] = merged;
    }
    Ok(count)
}

fn budget_min(
    left: InvocationBudgetProfile,
    right: InvocationBudgetProfile,
) -> InvocationBudgetProfile {
    InvocationBudgetProfile::new(
        left.cpu_ticks.min(right.cpu_ticks),
        left.resident_pages.min(right.resident_pages),
        left.io_bytes.min(right.io_bytes),
        left.io_queue_entries.min(right.io_queue_entries),
    )
}

fn merge_rule(
    mut left: InvocationPolicyRuleProfile,
    right: InvocationPolicyRuleProfile,
) -> Option<InvocationPolicyRuleProfile> {
    left.minimum_inline_words = left.minimum_inline_words.max(right.minimum_inline_words);
    left.maximum_inline_words = left.maximum_inline_words.min(right.maximum_inline_words);
    left.minimum_descriptor_words = left
        .minimum_descriptor_words
        .max(right.minimum_descriptor_words);
    left.maximum_descriptor_words = left
        .maximum_descriptor_words
        .min(right.maximum_descriptor_words);
    if left.minimum_inline_words > left.maximum_inline_words
        || left.minimum_descriptor_words > left.maximum_descriptor_words
        || left.attachment_count != right.attachment_count
    {
        return None;
    }
    for i in 0..left.attachment_count as usize {
        let attachment = &mut left.attachments[i];
        let other = right.attachments[i];
        if attachment.kind != other.kind {
            return None;
        }
        let modes = attachment.transfer_modes.bits() & other.transfer_modes.bits();
        attachment.transfer_modes =
            crate::invocation_policy::InvocationTransferModeSet::from_bits(modes)?;
        attachment.maximum_rights &= other.maximum_rights;
        attachment.maximum_operation_budget = attachment
            .maximum_operation_budget
            .min(other.maximum_operation_budget);
        attachment.maximum_delegation_depth = attachment
            .maximum_delegation_depth
            .min(other.maximum_delegation_depth);
    }
    left.decision.maximum_call_ticks = left
        .decision
        .maximum_call_ticks
        .min(right.decision.maximum_call_ticks);
    left.decision.per_origin_outstanding_limit = left
        .decision
        .per_origin_outstanding_limit
        .min(right.decision.per_origin_outstanding_limit);
    left.decision.per_origin_budget_limit = budget_min(
        left.decision.per_origin_budget_limit,
        right.decision.per_origin_budget_limit,
    );
    left.decision.maximum_delegation_depth = left
        .decision
        .maximum_delegation_depth
        .min(right.decision.maximum_delegation_depth);
    Some(left)
}

fn narrow(
    mut rule: InvocationPolicyRuleProfile,
    limit: OperationResourceLimits,
) -> InvocationPolicyRuleProfile {
    let decision = &mut rule.decision;
    decision.maximum_call_ticks = decision.maximum_call_ticks.min(limit.maximum_call_ticks);
    decision.per_origin_outstanding_limit = decision
        .per_origin_outstanding_limit
        .min(limit.per_origin_outstanding_limit);
    decision.per_origin_budget_limit = budget_min(
        decision.per_origin_budget_limit,
        limit.per_origin_budget_limit,
    );
    decision.maximum_delegation_depth = decision
        .maximum_delegation_depth
        .min(limit.maximum_delegation_depth);
    rule
}
