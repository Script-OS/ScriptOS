use shared::interface_contract::{self, InterfaceContract};
use shared::interface_policy::{
    intersect_provider_policy, resolve_resources, Error, OperationResourceLimits,
};
use shared::invocation_policy::{
    encode_invocation_policy_rule, invocation_policy_rules_are_canonical, BulkTerminalDisposition,
    InvocationAttachmentPolicyProfile as Attachment, InvocationBudgetProfile as Budget,
    InvocationPolicyDecisionProfile, InvocationPolicyRuleProfile as Rule,
    InvocationTransferModeSet,
};
use shared::kernel_abi::{HandleType, OperationId};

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
        ordinary_phase:0,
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
fn rich_contract_bytes() -> Vec<u8> {
    let sample = InterfaceContract::parse(GOLDEN).unwrap();
    let mut op = sample.operation(0).unwrap();
    op.request_inline = [0, 2];
    op.request_descriptor = [0, 4];
    op.request_attachment_count = 1;
    op.request_attachments[0] = Attachment::new(
        HandleType::Endpoint,
        InvocationTransferModeSet::BORROW
            .union(InvocationTransferModeSet::MOVE)
            .union(InvocationTransferModeSet::DELEGATE),
        0b1111,
        100,
        3,
    );
    let mut bytes = vec![0; interface_contract::MAX_BYTES];
    let n = interface_contract::encode([4, 5], 1, &[(op, sample.protocol(0).unwrap())], &mut bytes)
        .unwrap();
    bytes.truncate(n);
    bytes
}
fn bulk_contract_bytes() -> Vec<u8> {
    let sample = InterfaceContract::parse(GOLDEN).unwrap();
    let mut op = sample.operation(0).unwrap();
    op.bulk_terminal = BulkTerminalDisposition::ReturnOnAnyTerminal;
    op.request_attachment_count = 1;
    op.request_attachments[0] = Attachment::new(
        HandleType::Buffer,
        InvocationTransferModeSet::BORROW,
        0b1111,
        100,
        3,
    );
    let mut bytes = vec![0; interface_contract::MAX_BYTES];
    let n = interface_contract::encode([4, 5], 1, &[(op, sample.protocol(0).unwrap())], &mut bytes)
        .unwrap();
    bytes.truncate(n);
    bytes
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

#[test]
fn provider_intersection_uses_one_common_origin_quota_for_all_operations() {
    let bytes = contract_bytes(2);
    let contract = InterfaceContract::parse(&bytes).unwrap();
    let provider = [candidate(&contract, 0), candidate(&contract, 1)];
    let mut client = provider;
    client[0].decision.maximum_call_ticks = 80;
    client[0].decision.per_origin_outstanding_limit = 3;
    client[0].decision.per_origin_budget_limit = Budget::new(80, 20, 9000, 10);
    client[1].decision.maximum_call_ticks = 60;
    client[1].decision.per_origin_outstanding_limit = 1;
    client[1].decision.per_origin_budget_limit = Budget::new(90, 10, 8000, 8);
    let mut output = [provider[0]; 3];
    assert_eq!(
        intersect_provider_policy(&contract, &provider, &client, &mut output),
        Ok(2)
    );
    assert_eq!(output[0].decision.maximum_call_ticks, 80);
    assert_eq!(output[1].decision.maximum_call_ticks, 60);
    assert_eq!(output[0].decision.per_origin_outstanding_limit, 1);
    assert_eq!(output[1].decision.per_origin_outstanding_limit, 1);
    assert_eq!(
        output[0].decision.per_origin_budget_limit,
        Budget::new(80, 10, 8000, 8)
    );
    assert_eq!(
        output[1].decision.per_origin_budget_limit,
        Budget::new(80, 10, 8000, 8)
    );
    assert_eq!(output[2], provider[0]);
}

#[test]
fn provider_intersection_is_symmetric_idempotent_and_failure_atomic() {
    let bytes = contract_bytes(2);
    let contract = InterfaceContract::parse(&bytes).unwrap();
    let left = [candidate(&contract, 0), candidate(&contract, 1)];
    let mut right = left;
    right[0].decision.maximum_call_ticks = 70;
    let mut ab = [left[0]; 3];
    let mut ba = [left[0]; 3];
    assert_eq!(
        intersect_provider_policy(&contract, &left, &right, &mut ab),
        Ok(2)
    );
    assert_eq!(
        intersect_provider_policy(&contract, &right, &left, &mut ba),
        Ok(2)
    );
    assert_eq!(ab, ba);
    let mut identity = [left[0]; 3];
    intersect_provider_policy(&contract, &left, &left, &mut identity).unwrap();
    assert_eq!(&identity[..2], &left);
    let mut twice = [left[0]; 3];
    intersect_provider_policy(&contract, &ab[..2], &ab[..2], &mut twice).unwrap();
    assert_eq!(&twice[..2], &ab[..2]);

    let mut bad = right;
    bad[1].decision.operation_units += 1;
    let sentinel = [left[0]; 3];
    let mut output = sentinel;
    assert_eq!(
        intersect_provider_policy(&contract, &left, &bad, &mut output),
        Err(Error::Contract)
    );
    assert_eq!(output, sentinel);
}

#[test]
fn resolve_resources_rejects_reservation_above_the_complete_set_quota() {
    let bytes = contract_bytes(2);
    let contract = InterfaceContract::parse(&bytes).unwrap();
    let mut candidates = [candidate(&contract, 0), candidate(&contract, 1)];
    candidates[0].decision.reservation = Budget::new(15, 2, 1024, 1);
    candidates[0].decision.per_origin_budget_limit = Budget::new(15, 2, 1024, 1);
    candidates[1].decision.per_origin_budget_limit = Budget::new(10, 2, 1024, 1);
    let mut caps = candidates.map(limits);
    caps[0].maximum_reservation = Budget::new(20, 2, 1024, 1);
    let sentinel = candidates;
    let mut output = sentinel;
    assert_eq!(
        resolve_resources(&contract, &candidates, &caps, &mut output),
        Err(Error::Resources)
    );
    assert_eq!(output, sentinel);
}

#[test]
fn resolve_resources_uses_each_dimension_of_the_cross_operation_quota() {
    let bytes = contract_bytes(3);
    let contract = InterfaceContract::parse(&bytes).unwrap();
    let mut candidates = [
        candidate(&contract, 0),
        candidate(&contract, 1),
        candidate(&contract, 2),
    ];
    for rule in &mut candidates {
        rule.decision.reservation = Budget::new(10, 2, 1024, 1);
    }
    let mut caps = candidates.map(limits);
    let candidate_budgets = [
        Budget::new(80, 30, 9000, 9),
        Budget::new(90, 20, 8000, 8),
        Budget::new(70, 25, 7000, 7),
    ];
    let limit_budgets = [
        Budget::new(60, 40, 9500, 6),
        Budget::new(75, 15, 8500, 5),
        Budget::new(65, 35, 7500, 4),
    ];
    for i in 0..3 {
        candidates[i].decision.per_origin_budget_limit = candidate_budgets[i];
        caps[i].per_origin_budget_limit = limit_budgets[i];
    }
    let mut output = [candidates[0]; 4];
    assert_eq!(
        resolve_resources(&contract, &candidates, &caps, &mut output),
        Ok(3)
    );
    let common = Budget::new(60, 15, 7000, 4);
    for rule in &output[..3] {
        assert_eq!(rule.decision.per_origin_budget_limit, common);
        assert!(rule.decision.reservation.fits_within(common));
    }
    assert_eq!(output[3], candidates[0]);
}

#[test]
fn provider_intersection_rejects_incomplete_unsorted_duplicate_wrong_and_invalid_sets() {
    let bytes = contract_bytes(2);
    let contract = InterfaceContract::parse(&bytes).unwrap();
    let rules = [candidate(&contract, 0), candidate(&contract, 1)];
    let sentinel = [rules[0]; 3];
    let mut output = sentinel;
    let cases: Vec<(Vec<Rule>, Vec<Rule>, Error)> = vec![
        (rules[..1].to_vec(), rules.to_vec(), Error::Coverage),
        (vec![rules[1], rules[0]], rules.to_vec(), Error::Rules),
        (vec![rules[0], rules[0]], rules.to_vec(), Error::Rules),
        (
            vec![
                Rule {
                    operation: OperationId(99),
                    ..rules[0]
                },
                Rule {
                    operation: OperationId(100),
                    ..rules[1]
                },
            ],
            rules.to_vec(),
            Error::Contract,
        ),
        (
            vec![
                Rule {
                    decision: InvocationPolicyDecisionProfile {
                        operation_units: 0,
                        ..rules[0].decision
                    },
                    ..rules[0]
                },
                rules[1],
            ],
            rules.to_vec(),
            Error::Rules,
        ),
    ];
    for (provider, client, error) in cases {
        assert_eq!(
            intersect_provider_policy(&contract, &provider, &client, &mut output),
            Err(error)
        );
        assert_eq!(output, sentinel);
    }
    assert_eq!(
        intersect_provider_policy(&contract, &rules, &rules, &mut output[..1]),
        Err(Error::OutputTooSmall)
    );
    assert_eq!(output, sentinel);
}

#[test]
fn provider_intersection_rejects_all_cost_and_bulk_drift() {
    let bytes = contract_bytes(1);
    let contract = InterfaceContract::parse(&bytes).unwrap();
    let provider = [candidate(&contract, 0)];
    let sentinel = [provider[0]; 2];
    let mut output = sentinel;
    let mut drift = provider[0];
    drift.decision.operation_units += 1;
    assert_eq!(
        intersect_provider_policy(&contract, &provider, &[drift], &mut output),
        Err(Error::Contract)
    );
    for reservation in [
        Budget::new(11, 2, 1024, 1),
        Budget::new(10, 3, 1024, 1),
        Budget::new(10, 2, 1025, 1),
        Budget::new(10, 2, 1024, 2),
    ] {
        drift = provider[0];
        drift.decision.reservation = reservation;
        assert_eq!(
            intersect_provider_policy(&contract, &provider, &[drift], &mut output),
            Err(Error::Contract)
        );
        assert_eq!(output, sentinel);
    }
    let bulk_bytes = bulk_contract_bytes();
    let bulk_contract = InterfaceContract::parse(&bulk_bytes).unwrap();
    let bulk_provider = [candidate(&bulk_contract, 0)];
    drift = bulk_provider[0];
    drift.decision.bulk_terminal_disposition =
        BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke;
    assert_eq!(
        intersect_provider_policy(&bulk_contract, &bulk_provider, &[drift], &mut output),
        Err(Error::Contract)
    );
}

#[test]
fn provider_intersection_intersects_real_ranges_and_attachments() {
    let bytes = rich_contract_bytes();
    let contract = InterfaceContract::parse(&bytes).unwrap();
    let mut provider = [candidate(&contract, 0)];
    provider[0].maximum_descriptor_words = 2;
    provider[0].attachments[0].maximum_rights = 0b1110;
    provider[0].attachments[0].maximum_operation_budget = 80;
    provider[0].attachments[0].maximum_delegation_depth = 2;
    let mut client = provider;
    client[0].minimum_inline_words = 2;
    client[0].maximum_inline_words = 2;
    client[0].minimum_descriptor_words = 1;
    client[0].maximum_descriptor_words = 3;
    client[0].attachments[0] = Attachment::new(
        HandleType::Endpoint,
        InvocationTransferModeSet::MOVE,
        0b0111,
        60,
        3,
    );
    let mut output = [provider[0]; 2];
    intersect_provider_policy(&contract, &provider, &client, &mut output).unwrap();
    let merged = output[0];
    assert_eq!(
        (merged.minimum_inline_words, merged.maximum_inline_words),
        (2, 2)
    );
    assert_eq!(
        (
            merged.minimum_descriptor_words,
            merged.maximum_descriptor_words
        ),
        (1, 2)
    );
    assert_eq!(
        merged.attachments[0].transfer_modes.bits(),
        InvocationTransferModeSet::MOVE.bits()
    );
    assert_eq!(merged.attachments[0].maximum_rights, 0b0110);
    assert_eq!(merged.attachments[0].maximum_operation_budget, 60);
    assert_eq!(merged.attachments[0].maximum_delegation_depth, 2);
    assert_eq!(output[1], provider[0]);
    let before_failure = output;

    let mut narrow_provider = provider[0];
    narrow_provider.maximum_inline_words = 1;
    let mut empty_range = client[0];
    empty_range.minimum_inline_words = 2;
    empty_range.maximum_inline_words = 2;
    assert_eq!(
        intersect_provider_policy(&contract, &[narrow_provider], &[empty_range], &mut output),
        Err(Error::Resources)
    );
    assert_eq!(output, before_failure);
    let mut narrow_descriptor = provider[0];
    narrow_descriptor.maximum_descriptor_words = 0;
    assert_eq!(
        intersect_provider_policy(&contract, &[narrow_descriptor], &client, &mut output),
        Err(Error::Resources)
    );
    assert_eq!(output, before_failure);
    let mut empty_modes = client[0];
    empty_modes.attachments[0].transfer_modes = InvocationTransferModeSet::DELEGATE;
    let mut narrow_modes = provider[0];
    narrow_modes.attachments[0].transfer_modes =
        InvocationTransferModeSet::BORROW.union(InvocationTransferModeSet::MOVE);
    assert_eq!(
        intersect_provider_policy(&contract, &[narrow_modes], &[empty_modes], &mut output),
        Err(Error::Resources)
    );
    assert_eq!(output, before_failure);
}

#[test]
fn provider_intersection_rejects_cross_operation_quota_and_handles_max16_tail() {
    let bytes = contract_bytes(2);
    let contract = InterfaceContract::parse(&bytes).unwrap();
    let mut provider = [candidate(&contract, 0), candidate(&contract, 1)];
    provider[0].decision.reservation = Budget::new(15, 2, 1024, 1);
    provider[0].decision.per_origin_budget_limit = Budget::new(15, 2, 1024, 1);
    provider[1].decision.per_origin_budget_limit = Budget::new(10, 2, 1024, 1);
    let client = provider;
    let sentinel = [provider[0]; 3];
    let mut output = sentinel;
    assert_eq!(
        intersect_provider_policy(&contract, &provider, &client, &mut output),
        Err(Error::Resources)
    );
    assert_eq!(output, sentinel);

    let bytes = contract_bytes(interface_contract::MAX_OPERATIONS);
    let contract = InterfaceContract::parse(&bytes).unwrap();
    let provider: Vec<_> = (0..contract.operation_count())
        .map(|i| candidate(&contract, i))
        .collect();
    let client = provider.clone();
    let sentinel = provider[0];
    let mut output = vec![sentinel; interface_contract::MAX_OPERATIONS + 1];
    assert_eq!(
        intersect_provider_policy(&contract, &provider, &client, &mut output),
        Ok(interface_contract::MAX_OPERATIONS)
    );
    assert_eq!(output[16], sentinel);
    assert_eq!(output[15], provider[15]);
}
