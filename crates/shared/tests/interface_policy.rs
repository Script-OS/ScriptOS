use shared::interface_contract::{self, InterfaceContract};
use shared::interface_policy::{resolve_resources, Error, OperationResourceLimits};
use shared::invocation_policy::{
    encode_invocation_policy_rule, invocation_policy_rules_are_canonical,
    InvocationBudgetProfile as Budget, InvocationPolicyDecisionProfile,
    InvocationPolicyRuleProfile as Rule,
};
use shared::kernel_abi::OperationId;

const GOLDEN: &[u8] = include_bytes!("fixtures/interface-contract-v1.bin");
fn contract_bytes(count: usize) -> Vec<u8> {
    let sample = InterfaceContract::parse(GOLDEN).unwrap();
    let mut operations = Vec::new();
    for i in 0..count {
        let mut op = sample.operation(0).unwrap();
        op.operation = OperationId(i as u32 + 1);
        operations.push((op, sample.protocol(0).unwrap()));
    }
    let mut bytes = vec![0; interface_contract::MAX_BYTES];
    let n = interface_contract::encode([4, 5], 1, &operations, &mut bytes).unwrap();
    bytes.truncate(n);
    bytes
}
fn candidate(contract: &InterfaceContract<'_>, index: usize) -> Rule {
    let op = contract.operation(index).unwrap();
    Rule {
        operation: op.operation,
        mode: op.semantics.kernel_mode(),
        call_kind: op.call_kind,
        minimum_inline_words: op.request_inline[0],
        maximum_inline_words: op.request_inline[1],
        minimum_descriptor_words: op.request_descriptor[0],
        maximum_descriptor_words: op.request_descriptor[1],
        attachment_count: op.request_attachment_count,
        attachments: op.request_attachments,
        decision: InvocationPolicyDecisionProfile {
            operation_units: 7,
            maximum_call_ticks: 100,
            reservation: Budget::new(10, 2, 1024, 1),
            per_origin_outstanding_limit: 4,
            per_origin_budget_limit: Budget::new(100, 20, 10240, 10),
            maximum_delegation_depth: 3,
            bulk_terminal_disposition: op.bulk_terminal,
        },
    }
}
fn limits(rule: Rule) -> OperationResourceLimits {
    OperationResourceLimits {
        operation: rule.operation,
        mode: rule.mode,
        call_kind: rule.call_kind,
        maximum_call_ticks: 50,
        maximum_reservation: Budget::new(12, 4, 2048, 2),
        per_origin_outstanding_limit: 2,
        per_origin_budget_limit: Budget::new(20, 4, 2048, 2),
        maximum_delegation_depth: 1,
    }
}
#[test]
fn complete_set_narrows_ceilings_but_preserves_demand_and_request_semantics() {
    let bytes = contract_bytes(2);
    let contract = InterfaceContract::parse(&bytes).unwrap();
    let candidates = [candidate(&contract, 0), candidate(&contract, 1)];
    let caps = candidates.map(limits);
    let sentinel = candidates[1];
    let mut output = [sentinel; 3];
    assert_eq!(
        resolve_resources(&contract, &candidates, &caps, &mut output),
        Ok(2)
    );
    for i in 0..2 {
        let mut expected = candidates[i];
        expected.decision.maximum_call_ticks = 50;
        expected.decision.per_origin_outstanding_limit = 2;
        expected.decision.per_origin_budget_limit = Budget::new(20, 4, 2048, 2);
        expected.decision.maximum_delegation_depth = 1;
        assert_eq!(output[i], expected);
        assert!(contract
            .operation(i)
            .unwrap()
            .allows_request_policy(&output[i]));
    }
    assert!(invocation_policy_rules_are_canonical(&output[..2]));
    assert_eq!(output[2], sentinel);
}
#[test]
fn generous_limits_cannot_enlarge_a_candidates_ceilings() {
    let bytes = contract_bytes(1);
    let contract = InterfaceContract::parse(&bytes).unwrap();
    let rule = candidate(&contract, 0);
    let cap = OperationResourceLimits {
        maximum_call_ticks: u64::MAX,
        maximum_reservation: Budget::new(u64::MAX, u64::MAX, u64::MAX, u64::MAX),
        per_origin_outstanding_limit: u32::MAX,
        per_origin_budget_limit: Budget::new(u64::MAX, u64::MAX, u64::MAX, u64::MAX),
        maximum_delegation_depth: u8::MAX,
        ..limits(rule)
    };
    let mut output = [rule];
    resolve_resources(&contract, &[rule], &[cap], &mut output).unwrap();
    assert_eq!(output, [rule]);
    // Reapplying the same cap is deterministic and idempotent.
    let mut second = [rule];
    resolve_resources(&contract, &output, &[cap], &mut second).unwrap();
    assert_eq!(output, second);
}
#[test]
fn any_late_resource_failure_leaves_the_whole_output_unchanged() {
    let bytes = contract_bytes(2);
    let contract = InterfaceContract::parse(&bytes).unwrap();
    let candidates = [candidate(&contract, 0), candidate(&contract, 1)];
    let cap = limits(candidates[1]);
    let too_small = [
        Budget::new(9, 2, 1024, 1),
        Budget::new(10, 1, 1024, 1),
        Budget::new(10, 2, 1023, 1),
        Budget::new(10, 2, 1024, 0),
    ];
    let mut cases = vec![
        OperationResourceLimits {
            maximum_call_ticks: 0,
            ..cap
        },
        OperationResourceLimits {
            per_origin_outstanding_limit: 0,
            ..cap
        },
    ];
    for budget in too_small {
        cases.push(OperationResourceLimits {
            maximum_reservation: budget,
            ..cap
        });
        cases.push(OperationResourceLimits {
            per_origin_budget_limit: budget,
            ..cap
        });
    }
    for bad in cases {
        let mut output = candidates;
        assert_eq!(
            resolve_resources(
                &contract,
                &candidates,
                &[limits(candidates[0]), bad],
                &mut output
            ),
            Err(Error::Resources)
        );
        assert_eq!(output, candidates);
    }
    // Equality at every resource ceiling is legal; zero delegation is also a
    // legitimate ceiling, unlike zero duration or zero admitted outstanding.
    let exact = OperationResourceLimits {
        maximum_reservation: candidates[1].decision.reservation,
        per_origin_budget_limit: candidates[1].decision.reservation,
        maximum_delegation_depth: 0,
        ..cap
    };
    let mut output = candidates;
    resolve_resources(
        &contract,
        &candidates,
        &[limits(candidates[0]), exact],
        &mut output,
    )
    .unwrap();
    assert_eq!(
        output[1].decision.reservation,
        candidates[1].decision.reservation
    );
    assert_eq!(output[1].decision.maximum_delegation_depth, 0);
}
#[test]
fn complete_dispatch_key_coverage_is_mandatory_for_both_input_sets() {
    let bytes = contract_bytes(2);
    let contract = InterfaceContract::parse(&bytes).unwrap();
    let candidates = [candidate(&contract, 0), candidate(&contract, 1)];
    let caps = candidates.map(limits);
    let cases: Vec<(Vec<Rule>, Vec<OperationResourceLimits>, Error)> = vec![
        (candidates[..1].to_vec(), caps.to_vec(), Error::Coverage),
        (candidates.to_vec(), caps[..1].to_vec(), Error::Coverage),
        (vec![candidates[0]; 3], caps.to_vec(), Error::Coverage),
        (
            vec![candidates[1], candidates[0]],
            caps.to_vec(),
            Error::Rules,
        ),
        (vec![candidates[0]; 2], caps.to_vec(), Error::Rules),
        (candidates.to_vec(), vec![caps[1], caps[0]], Error::Coverage),
        (candidates.to_vec(), vec![caps[0]; 2], Error::Coverage),
        (
            candidates.to_vec(),
            vec![
                caps[0],
                OperationResourceLimits {
                    mode: shared::kernel_abi::InvokeMode::Send,
                    ..caps[1]
                },
            ],
            Error::Coverage,
        ),
        (
            candidates.to_vec(),
            vec![
                caps[0],
                OperationResourceLimits {
                    call_kind: shared::invocation_policy::InvocationCallKind::Delegated,
                    ..caps[1]
                },
            ],
            Error::Coverage,
        ),
    ];
    for (rules, ceilings, error) in cases {
        let mut output = candidates;
        assert_eq!(
            resolve_resources(&contract, &rules, &ceilings, &mut output),
            Err(error)
        );
        assert_eq!(output, candidates);
    }
    let mut output = [candidates[0]];
    assert_eq!(
        resolve_resources(&contract, &candidates, &caps, &mut output),
        Err(Error::OutputTooSmall)
    );
    assert_eq!(output, [candidates[0]]);
}
#[test]
fn resource_success_cannot_hide_a_bad_rule_or_changed_interface_contract() {
    let bytes = contract_bytes(2);
    let contract = InterfaceContract::parse(&bytes).unwrap();
    let candidates = [candidate(&contract, 0), candidate(&contract, 1)];
    let mut bad = candidates;
    bad[1].decision.operation_units = 0;
    let mut output = candidates;
    assert_eq!(
        resolve_resources(&contract, &bad, &bad.map(limits), &mut output),
        Err(Error::Rules)
    );
    assert_eq!(output, candidates);
    bad = candidates;
    bad[1].maximum_inline_words += 1;
    assert!(invocation_policy_rules_are_canonical(&bad));
    assert_eq!(
        resolve_resources(&contract, &bad, &bad.map(limits), &mut output),
        Err(Error::Contract)
    );
    assert_eq!(output, candidates);
    // A complete canonical set for a different dispatch key is still not this
    // interface, even when the resource-limit keys agree with that wrong set.
    bad = candidates;
    bad[1].operation = OperationId(3);
    assert_eq!(
        resolve_resources(&contract, &bad, &bad.map(limits), &mut output),
        Err(Error::Contract)
    );
    assert_eq!(output, candidates);
}
#[test]
fn deployment_changes_use_existing_rule_encoding_without_changing_contract_bytes() {
    let bytes = contract_bytes(1);
    let before = bytes.clone();
    let contract = InterfaceContract::parse(&bytes).unwrap();
    let rule = candidate(&contract, 0);
    let first_cap = limits(rule);
    let second_cap = OperationResourceLimits {
        maximum_call_ticks: 25,
        ..first_cap
    };
    let mut first = [rule];
    let mut second = [rule];
    resolve_resources(&contract, &[rule], &[first_cap], &mut first).unwrap();
    resolve_resources(&contract, &[rule], &[second_cap], &mut second).unwrap();
    let left = encode_invocation_policy_rule(first[0]).unwrap();
    let right = encode_invocation_policy_rule(second[0]).unwrap();
    assert_eq!(&left[..216], &right[..216]);
    assert_eq!(&left[224..], &right[224..]);
    assert_eq!(&left[216..224], &50u64.to_le_bytes());
    assert_eq!(&right[216..224], &25u64.to_le_bytes());
    assert_eq!(contract.as_bytes(), before);
}
#[test]
fn maximum_operation_set_is_resolved_without_silent_truncation() {
    let bytes = contract_bytes(interface_contract::MAX_OPERATIONS);
    let contract = InterfaceContract::parse(&bytes).unwrap();
    let candidates: Vec<_> = (0..contract.operation_count())
        .map(|i| candidate(&contract, i))
        .collect();
    let caps: Vec<_> = candidates.iter().copied().map(limits).collect();
    let mut output = candidates.clone();
    assert_eq!(
        resolve_resources(&contract, &candidates, &caps, &mut output),
        Ok(16)
    );
    assert_eq!(output[15].operation, OperationId(16));
    assert_eq!(output[15].decision.maximum_call_ticks, 50);
}
