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
fn package_boot_contract_has_five_dense_fresh_typed_handles_and_exact_rights() {
    let handles = package_initial_handles();
    assert_eq!(handles.len(), 5);
    assert_eq!(
        [
            PACKAGE_PROCESS_SELF_SLOT,
            PACKAGE_PROVIDER_SLOT,
            PACKAGE_CLOCK_SLOT,
            PACKAGE_RAW_CLIENT_SLOT,
            PACKAGE_MEMORY_CLIENT_SLOT
        ],
        [0, 1, 2, 3, 4]
    );
    assert_eq!(PACKAGE_ENTRY_CONTRACT_ID.bytes(), *b"SOS.PKG.BOOT.v1!");
    assert_eq!(PACKAGE_ROOT_INDEX, 7);
    assert_eq!(QEMU_VIRT_M1_ROOT_ROLE_IDS[PACKAGE_ROOT_INDEX], 8);
    assert_eq!((PACKAGE_GRANT_POLICY_REVISION, PACKAGE_QUEUE_UNITS), (6, 1));
    assert_eq!(
        PACKAGE_READY_CONTRACT_DOMAIN,
        b"ScriptOS Package Recovery ReadyContract v10\0"
    );
    assert_eq!(
        M1_PACKAGE_READY_CONTRACT_DOMAIN,
        b"ScriptOS Package Recovery ReadyContract v11\0"
    );
    assert_eq!(shared::package_catalog_service::INTERFACE_REVISION, 3);
    assert_eq!(
        shared::package_catalog_service::OPERATION_SET_ID,
        0x534f_5350_4b47_0003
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
        PACKAGE_PROCESS_SELF_RIGHTS,
        PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER | PROCESS_RIGHT_DESCRIBE_BOOT_CONTEXT
    );
    assert_eq!(
        PACKAGE_PROVIDER_RIGHTS,
        ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE
    );
    assert_eq!(PACKAGE_CLOCK_RIGHTS, CLOCK_RIGHT_READ_NOW);
    assert_eq!(PACKAGE_CLIENT_RIGHTS, ENDPOINT_RIGHT_INVOKE);
    assert_eq!(PACKAGE_CLIENT_RIGHTS & !ENDPOINT_RIGHT_INVOKE, 0);
}

#[test]
fn package_raw_read_operations_are_exactly_the_three_read_only_operations() {
    use shared::raw_store_service::{
        RAW_STORE_OPERATION_DESCRIBE_SESSION, RAW_STORE_OPERATION_READ_OBJECT_RANGE,
        RAW_STORE_OPERATION_READ_REF,
    };
    assert_eq!(
        PACKAGE_RAW_READ_OPERATIONS,
        [
            RAW_STORE_OPERATION_DESCRIBE_SESSION,
            RAW_STORE_OPERATION_READ_OBJECT_RANGE,
            RAW_STORE_OPERATION_READ_REF,
        ]
    );
}

#[test]
fn package_invocation_rules_round_trip_the_exact_canonical_profile() {
    assert!(
        shared::invocation_policy::invocation_policy_rules_are_canonical(&PACKAGE_INVOCATION_RULES)
    );
    // §439: the deadline window follows the user-authorized emulation scaling family.
    assert_eq!(PACKAGE_CALL_DEADLINE_TICKS, 1_000_000 * 100_000);
    assert_eq!(PACKAGE_CPU_TICKS, 500_000);
    use shared::package_catalog_service::{
        DESCRIBE_CATALOG, READ_CATALOG_RANGE, READ_CONTENT_RANGE, READ_PROVENANCE_RANGE,
        READ_RECORD_RANGE, WINDOW_BYTES,
    };
    assert_eq!(PACKAGE_INVOCATION_RULES.len(), 6);
    let acquire = PACKAGE_INVOCATION_RULES[5];
    assert_eq!(
        acquire.operation,
        shared::package_catalog_service::ACQUIRE_SOURCE
    );
    assert_eq!(acquire.mode, InvokeMode::Start);
    assert_eq!(acquire.call_kind, InvocationCallKind::Own);
    assert_eq!(
        (
            acquire.minimum_descriptor_words,
            acquire.maximum_descriptor_words
        ),
        (5, 5)
    );
    assert_eq!(
        (acquire.minimum_inline_words, acquire.maximum_inline_words),
        (0, 0)
    );
    assert_eq!(acquire.attachment_count, 0);
    assert_eq!(
        acquire.decision.bulk_terminal_disposition,
        BulkTerminalDisposition::NoBulk
    );
    assert_eq!(acquire.decision.reservation.io_bytes, 0);
    assert_eq!(
        decode_invocation_policy_rule(&encode_invocation_policy_rule(acquire).unwrap()),
        Some(acquire)
    );
    let rule = PACKAGE_INVOCATION_RULES[0];
    assert_eq!(rule.operation, DESCRIBE_CATALOG);
    assert_eq!(rule.mode, InvokeMode::Start);
    assert_eq!(rule.call_kind, InvocationCallKind::Own);
    assert_eq!(
        (rule.minimum_inline_words, rule.maximum_inline_words),
        (0, 0)
    );
    assert_eq!(
        (rule.minimum_descriptor_words, rule.maximum_descriptor_words),
        (1, 1)
    );
    let range = PACKAGE_INVOCATION_RULES[1];
    assert_eq!(range.operation, READ_CATALOG_RANGE);
    assert_eq!(
        (
            range.minimum_descriptor_words,
            range.maximum_descriptor_words
        ),
        (3, 3)
    );
    assert_eq!(range.decision.reservation.io_bytes, WINDOW_BYTES as u64);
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
        PACKAGE_CALL_DEADLINE_TICKS
    );
    assert_eq!(rule.decision.reservation.cpu_ticks, PACKAGE_CPU_TICKS);
    assert_eq!(rule.decision.reservation.resident_pages, 0);
    assert_eq!(rule.decision.reservation.io_bytes, WINDOW_BYTES as u64);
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

    for (rule, operation, descriptor_words) in [
        (PACKAGE_INVOCATION_RULES[2], READ_RECORD_RANGE, 7),
        (PACKAGE_INVOCATION_RULES[3], READ_CONTENT_RANGE, 8),
        (PACKAGE_INVOCATION_RULES[4], READ_PROVENANCE_RANGE, 7),
    ] {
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
        assert_eq!(
            rule.attachments[0].maximum_rights,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE
        );
        assert_eq!(rule.attachments[0].maximum_operation_budget, 1);
        assert_eq!(rule.attachments[0].maximum_delegation_depth, 0);
        assert_eq!(rule.decision.operation_units, 1);
        assert_eq!(rule.decision.reservation.io_bytes, WINDOW_BYTES as u64);
        assert_eq!(rule.decision.reservation.io_queue_entries, 1);
        assert_eq!(
            rule.decision.bulk_terminal_disposition,
            BulkTerminalDisposition::ReturnOnAnyTerminal
        );
        let encoded = encode_invocation_policy_rule(rule).expect("canonical range rule");
        assert_eq!(encoded.len(), INVOCATION_POLICY_RULE_CANONICAL_BYTES);
        assert_eq!(decode_invocation_policy_rule(&encoded), Some(rule));
    }
}

#[test]
fn package_ready_digest_matches_independent_canonical_preimage() {
    use shared::package_catalog_service as catalog;
    use shared::raw_store_service as raw;
    assert_eq!(PACKAGE_CONTENT_QUERY_MAX_CLOSURE_BYTES, 1024 * 1024);
    assert_eq!(PACKAGE_CONTENT_QUERY_MAX_PROVENANCE_BYTES, 64 * 1024);
    assert_eq!(PACKAGE_CONTENT_QUERY_MAX_STORAGE_INVOCATIONS, 2048);
    let mut h = blake3::Hasher::new();
    h.update(PACKAGE_READY_CONTRACT_DOMAIN);
    h.update(&PACKAGE_ENTRY_CONTRACT_ID.bytes());
    u32le(&mut h, PACKAGE_GRANT_POLICY_REVISION);
    // Independent expected own/assembler binding, not an alternate machine table.
    for role in [8u64, 11] {
        u64le(&mut h, role);
    }
    for handle in package_initial_handles() {
        u64le(&mut h, handle.raw());
    }
    for value in [
        PACKAGE_PROCESS_SELF_RIGHTS,
        PACKAGE_PROVIDER_RIGHTS,
        PACKAGE_CLOCK_RIGHTS,
        PACKAGE_CLIENT_RIGHTS,
        PACKAGE_CLIENT_RIGHTS,
    ] {
        u64le(&mut h, value);
    }
    for (id, revision, ops) in [
        (
            PROCESS_SELF_INTERFACE_ID,
            PROCESS_SELF_INTERFACE_REVISION,
            PROCESS_SELF_OPERATION_SET_ID,
        ),
        (
            catalog::INTERFACE_ID,
            catalog::INTERFACE_REVISION,
            catalog::OPERATION_SET_ID,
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
        u64le(&mut h, ops);
    }
    for op in [
        PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
        PROCESS_OPERATION_DESCRIBE_BOOT_CONTEXT,
        CLOCK_OPERATION_NOW,
        MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
        OperationId(5),
        OperationId(6),
        OperationId(7),
        OperationId(8),
        OperationId(9),
        OperationId(10),
        OperationId(11),
        OperationId(12),
        OperationId(13),
    ] {
        u32le(&mut h, op.0);
    }
    u32le(&mut h, 3);
    for op in PACKAGE_RAW_READ_OPERATIONS {
        u32le(&mut h, op.0);
    }
    u32le(&mut h, PACKAGE_INVOCATION_RULES.len() as u32);
    for rule in PACKAGE_INVOCATION_RULES {
        h.update(&encode_invocation_policy_rule(rule).unwrap());
    }
    u32le(&mut h, PACKAGE_QUEUE_UNITS);
    u64le(&mut h, PACKAGE_RECEIVE_WINDOW_TICKS);
    u64le(&mut h, PACKAGE_RAW_REQUEST_WINDOW_TICKS);
    u64le(&mut h, PACKAGE_IDLE_SLEEP_TICKS);
    u32le(&mut h, C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS);
    u64le(&mut h, PACKAGE_MAX_HISTORY_RECORDS);
    u64le(&mut h, PACKAGE_CONTENT_QUERY_MAX_CLOSURE_BYTES);
    u64le(&mut h, PACKAGE_CONTENT_QUERY_MAX_PROVENANCE_BYTES);
    u32le(&mut h, PACKAGE_CONTENT_QUERY_MAX_STORAGE_INVOCATIONS);
    u64le(&mut h, catalog::OBSERVATION_HEADER_BYTES as u64);
    u64le(&mut h, catalog::MAX_OBSERVATION_BYTES as u64);
    u64le(&mut h, shared::bootstrap_catalog::MAX_BYTES as u64);
    u32le(&mut h, raw::RAW_STORE_SERVICE_REPLY_SCHEMA_REVISION);
    u64le(&mut h, raw::RAW_STORE_SESSION_OBSERVATION_BYTES as u64);
    u64le(&mut h, raw::RAW_STORE_REF_OBSERVATION_BYTES as u64);
    u64le(&mut h, shared::package_publication::BYTES as u64);
    h.update(shared::package_publication::HEAD_REF_DOMAIN);
    u64le(&mut h, PACKAGE_RAW_READ_PROFILE_KEY.raw());
    u32le(&mut h, PACKAGE_RAW_CLIENT_SLOT);
    u32le(&mut h, PACKAGE_RAW_READ_PAGE_COUNT);
    h.update(&[
        MachineBulkBufferMode::WriteTransferred as u8,
        shared::MemorySecurityClass::Ordinary as u8,
    ]);
    u64le(&mut h, PACKAGE_BULK_OPERATION_BUDGET);
    u64le(&mut h, PACKAGE_RAW_READ_DEADLINE_WINDOW_TICKS);
    u64le(&mut h, BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE);
    h.update(&[BulkTerminalDisposition::ReturnOnAnyTerminal as u8]);
    // Independent exact MM Source window, distinct from the RawStore owner mapping.
    assert_eq!(
        (
            PACKAGE_SOURCE_PROFILE_KEY.raw(),
            PACKAGE_MEMORY_CLIENT_SLOT,
            PACKAGE_SOURCE_PAGE_COUNT
        ),
        (2, 4, 16)
    );
    u64le(&mut h, 2);
    u32le(&mut h, 4);
    u32le(&mut h, 16);
    h.update(&[
        MachineBulkBufferMode::ReadBorrowed as u8,
        shared::MemorySecurityClass::Ordinary as u8,
    ]);
    u64le(&mut h, 1);
    u64le(&mut h, u64::MAX / 2);
    u64le(&mut h, BUFFER_RIGHT_READ);
    h.update(&[BulkTerminalDisposition::ReturnOnAnyTerminal as u8]);
    assert_eq!(*h.finalize().as_bytes(), package_ready_contract_digest());
}
