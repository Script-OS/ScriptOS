#![cfg(feature = "boot-handoff")]

use shared::boot_policy::MachineBulkBufferMode;
use shared::invocation_policy::{
    decode_invocation_policy_rule, encode_invocation_policy_rule, BulkTerminalDisposition,
    InvocationCallKind, InvocationTransferModeSet, INVOCATION_POLICY_RULE_CANONICAL_BYTES,
};
use shared::kernel_abi::*;
use shared::memory_service::{
    C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION, C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
    MM_SYSTEM_MEMORY_INTERFACE_ID, MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
};
use shared::system_boot::*;

fn u32le(hasher: &mut blake3::Hasher, value: u32) {
    hasher.update(&value.to_le_bytes());
}

fn u64le(hasher: &mut blake3::Hasher, value: u64) {
    hasher.update(&value.to_le_bytes());
}

#[test]
fn identity_boot_contract_has_five_dense_fresh_typed_handles_and_exact_rights() {
    let handles = identity_initial_handles();
    assert_eq!(handles.len(), 5);
    assert_eq!(
        [
            IDENTITY_PROCESS_SELF_SLOT,
            IDENTITY_PROVIDER_SLOT,
            IDENTITY_CLOCK_SLOT,
            IDENTITY_RAW_CLIENT_SLOT,
            IDENTITY_MEMORY_CLIENT_SLOT
        ],
        [0, 1, 2, 3, 4]
    );
    assert_eq!(IDENTITY_ENTRY_CONTRACT_ID.bytes(), *b"SOS.IDN.BOOT.v1!");
    assert_eq!(
        (IDENTITY_GRANT_POLICY_REVISION, IDENTITY_QUEUE_UNITS),
        (1, 2)
    );
    let kinds = [
        HandleType::Process,
        HandleType::Endpoint,
        HandleType::Clock,
        HandleType::Endpoint,
        HandleType::Endpoint,
    ];
    for (slot, (handle, kind)) in handles.into_iter().zip(kinds).enumerate() {
        let parts = handle.decode().expect("fresh typed handle");
        assert_eq!(parts.slot, slot as u32);
        assert_eq!(parts.generation, BOOT_INITIAL_HANDLE_GENERATION);
        assert_eq!(parts.kind, kind);
    }
    assert_eq!(
        IDENTITY_PROCESS_SELF_RIGHTS,
        PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER | PROCESS_RIGHT_DESCRIBE_BOOT_CONTEXT
    );
    assert_eq!(
        IDENTITY_PROVIDER_RIGHTS,
        ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE
    );
    assert_eq!(IDENTITY_CLIENT_RIGHTS, ENDPOINT_RIGHT_INVOKE);
    assert_eq!(IDENTITY_CLIENT_RIGHTS & !ENDPOINT_RIGHT_INVOKE, 0);
}

#[test]
fn identity_raw_read_operations_are_exactly_the_three_read_only_operations() {
    use shared::raw_store_service::{
        RAW_STORE_OPERATION_DESCRIBE_SESSION, RAW_STORE_OPERATION_READ_OBJECT_RANGE,
        RAW_STORE_OPERATION_READ_REF,
    };
    assert_eq!(
        IDENTITY_RAW_READ_OPERATIONS,
        [
            RAW_STORE_OPERATION_DESCRIBE_SESSION,
            RAW_STORE_OPERATION_READ_OBJECT_RANGE,
            RAW_STORE_OPERATION_READ_REF,
        ]
    );
}

#[test]
fn identity_invocation_rules_round_trip_the_exact_canonical_profiles() {
    assert!(
        shared::invocation_policy::invocation_policy_rules_are_canonical(
            &IDENTITY_INVOCATION_RULES
        )
    );
    // §439: the deadline window follows the user-authorized emulation scaling family.
    assert_eq!(IDENTITY_CALL_DEADLINE_TICKS, 2_500_000 * 100_000);
    assert_eq!(IDENTITY_CPU_TICKS, 500_000);
    use shared::identity_service::{DESCRIBE_RECOVERY, MAX_OBSERVATION_BYTES, RESOLVE_CREATION};
    for (rule, (operation, descriptor_words, io_bytes)) in
        IDENTITY_INVOCATION_RULES.into_iter().zip([
            (
                DESCRIBE_RECOVERY,
                1,
                shared::identity_service::OBSERVATION_HEADER_BYTES as u64,
            ),
            (RESOLVE_CREATION, 5, MAX_OBSERVATION_BYTES as u64),
        ])
    {
        assert_eq!(rule.operation, operation);
        assert_eq!(rule.mode, InvokeMode::Start);
        assert_eq!(rule.call_kind, InvocationCallKind::Own);
        assert_eq!(
            (rule.minimum_inline_words, rule.maximum_inline_words),
            (0, 0)
        );
        assert_eq!(
            (rule.minimum_descriptor_words, rule.maximum_descriptor_words),
            (descriptor_words, descriptor_words)
        );
        assert_eq!(rule.attachment_count, 1);
        assert_eq!(rule.attachments[0].kind, HandleType::Buffer);
        assert_eq!(
            rule.attachments[0].transfer_modes,
            InvocationTransferModeSet::BORROW
        );
        assert!(rule.attachments[0]
            .transfer_modes
            .contains(TransferMode::Borrow));
        assert_eq!(
            rule.attachments[0].maximum_rights,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE
        );
        assert_eq!(rule.attachments[0].maximum_operation_budget, 1);
        assert_eq!(rule.attachments[0].maximum_delegation_depth, 0);
        assert!(rule.attachments[1..]
            .iter()
            .all(|a| *a == shared::invocation_policy::InvocationAttachmentPolicyProfile::EMPTY));
        assert_eq!(rule.decision.operation_units, 1);
        assert_eq!(
            rule.decision.maximum_call_ticks,
            IDENTITY_CALL_DEADLINE_TICKS
        );
        assert_eq!(rule.decision.reservation.cpu_ticks, IDENTITY_CPU_TICKS);
        assert_eq!(rule.decision.reservation.resident_pages, 0);
        assert_eq!(rule.decision.reservation.io_bytes, io_bytes);
        assert_eq!(rule.decision.reservation.io_queue_entries, 1);
        assert_eq!(rule.decision.per_origin_outstanding_limit, 1);
        assert_eq!(
            rule.decision.per_origin_budget_limit,
            rule.decision.reservation
        );
        assert_eq!(rule.decision.maximum_delegation_depth, 0);
        assert_eq!(
            rule.decision.bulk_terminal_disposition,
            BulkTerminalDisposition::ReturnOnAnyTerminal
        );
        let encoded = encode_invocation_policy_rule(rule).expect("canonical rule");
        assert_eq!(encoded.len(), INVOCATION_POLICY_RULE_CANONICAL_BYTES);
        assert_eq!(decode_invocation_policy_rule(&encoded), Some(rule));
    }
}

#[test]
fn identity_ready_digest_matches_an_independent_complete_preimage() {
    use shared::identity_service as identity;
    use shared::raw_store_service as raw;
    let mut h = blake3::Hasher::new();
    h.update(IDENTITY_READY_CONTRACT_DOMAIN);
    h.update(&IDENTITY_ENTRY_CONTRACT_ID.bytes());
    u32le(&mut h, IDENTITY_GRANT_POLICY_REVISION);
    // Independent expected own/Credential/assembler binding, not an alternate machine table.
    for role in [9u64, 10, 11] {
        u64le(&mut h, role);
    }
    for handle in identity_initial_handles() {
        u64le(&mut h, handle.raw());
    }
    for value in [
        IDENTITY_PROCESS_SELF_RIGHTS,
        IDENTITY_PROVIDER_RIGHTS,
        CLOCK_RIGHT_READ_NOW,
        IDENTITY_CLIENT_RIGHTS,
        IDENTITY_CLIENT_RIGHTS,
    ] {
        u64le(&mut h, value);
    }
    for (id, revision, operations) in [
        (
            PROCESS_SELF_INTERFACE_ID,
            PROCESS_SELF_INTERFACE_REVISION,
            PROCESS_SELF_OPERATION_SET_ID,
        ),
        (
            identity::INTERFACE_ID,
            identity::INTERFACE_REVISION,
            identity::OPERATION_SET_ID,
        ),
        (
            BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
            BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
            BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
        ),
        (
            raw::RAW_STORE_SERVICE_INTERFACE_ID,
            raw::RAW_STORE_SERVICE_INTERFACE_REVISION,
            raw::RAW_STORE_SERVICE_OPERATION_SET_ID,
        ),
        (
            MM_SYSTEM_MEMORY_INTERFACE_ID,
            C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
            C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
        ),
    ] {
        u64le(&mut h, id[0]);
        u64le(&mut h, id[1]);
        u32le(&mut h, revision);
        u64le(&mut h, operations);
    }
    for op in [
        PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
        PROCESS_OPERATION_DESCRIBE_BOOT_CONTEXT,
        CLOCK_OPERATION_NOW,
        MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
    ] {
        u32le(&mut h, op.0);
    }
    u32le(&mut h, IDENTITY_RAW_READ_OPERATIONS.len() as u32);
    for op in IDENTITY_RAW_READ_OPERATIONS {
        u32le(&mut h, op.0);
    }
    u32le(&mut h, IDENTITY_INVOCATION_RULES.len() as u32);
    for rule in IDENTITY_INVOCATION_RULES {
        h.update(&encode_invocation_policy_rule(rule).unwrap());
    }
    u32le(&mut h, IDENTITY_QUEUE_UNITS);
    u64le(&mut h, IDENTITY_RECEIVE_WINDOW_TICKS);
    u64le(&mut h, IDENTITY_RAW_REQUEST_WINDOW_TICKS);
    u32le(&mut h, C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS);
    u64le(&mut h, IDENTITY_MAX_HISTORY_RECORDS);
    u64le(&mut h, identity::OBSERVATION_HEADER_BYTES as u64);
    u64le(&mut h, identity::MAX_OBSERVATION_BYTES as u64);
    u32le(&mut h, raw::RAW_STORE_SERVICE_REPLY_SCHEMA_REVISION);
    u64le(&mut h, raw::RAW_STORE_SESSION_OBSERVATION_BYTES as u64);
    u64le(&mut h, raw::RAW_STORE_REF_OBSERVATION_BYTES as u64);
    u64le(&mut h, IDENTITY_RAW_READ_PROFILE_KEY.raw());
    u32le(&mut h, IDENTITY_RAW_READ_PAGE_COUNT);
    u64le(&mut h, IDENTITY_BULK_OPERATION_BUDGET);
    u64le(&mut h, IDENTITY_RAW_READ_DEADLINE_WINDOW_TICKS);
    u64le(&mut h, BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE);
    h.update(&[
        MachineBulkBufferMode::WriteTransferred as u8,
        shared::MemorySecurityClass::Ordinary as u8,
        BulkTerminalDisposition::ReturnOnAnyTerminal as u8,
    ]);
    h.update(shared::identity_creation::HEAD_REF_DOMAIN);
    for bytes in [
        shared::identity_creation::BYTES,
        shared::identity_user_record::MAX_BYTES,
        shared::identity_membership::BYTES,
    ] {
        u64le(&mut h, bytes as u64);
    }
    assert_eq!(*h.finalize().as_bytes(), identity_ready_contract_digest());
}
