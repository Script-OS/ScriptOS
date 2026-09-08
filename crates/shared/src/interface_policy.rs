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
/// is interpreted as a default or deny-all rule. Capability-policy intersection,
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
    // Preflight the entire set before writing. Inputs are immutable and the
    // second pass only repeats the bounded arithmetic; no allocation or scratch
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
        let effective = narrow(candidate, limit);
        if !candidate
            .decision
            .reservation
            .fits_within(limit.maximum_reservation)
            || !effective.is_well_formed()
        {
            return Err(Error::Resources);
        }
    }
    for (i, (&candidate, &limit)) in candidates.iter().zip(limits).enumerate() {
        output[i] = narrow(candidate, limit);
    }
    Ok(count)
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
    let budget = &mut decision.per_origin_budget_limit;
    let cap = limit.per_origin_budget_limit;
    budget.cpu_ticks = budget.cpu_ticks.min(cap.cpu_ticks);
    budget.resident_pages = budget.resident_pages.min(cap.resident_pages);
    budget.io_bytes = budget.io_bytes.min(cap.io_bytes);
    budget.io_queue_entries = budget.io_queue_entries.min(cap.io_queue_entries);
    decision.maximum_delegation_depth = decision
        .maximum_delegation_depth
        .min(limit.maximum_delegation_depth);
    rule
}
