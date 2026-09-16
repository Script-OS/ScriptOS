#![cfg(feature = "boot-handoff")]

use shared::boot_policy::MachineBulkBufferMode;
use shared::kernel_abi::*;
use shared::memory_service::{
    C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION, C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
    MM_SYSTEM_MEMORY_INTERFACE_ID, MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
};
use shared::system_boot::*;

#[test]
fn credential_boot_contract_has_exact_five_handles_and_profiles() {
    assert_eq!(CREDENTIAL_ENTRY_CONTRACT_ID.bytes(), *b"SOS.CRD.BOOT.v1!");
    let handles = credential_initial_handles();
    assert_eq!(handles.len(), 5);
    let kinds = [
        HandleType::Process,
        HandleType::Clock,
        HandleType::Endpoint,
        HandleType::Endpoint,
        HandleType::Endpoint,
    ];
    for (index, (handle, kind)) in handles.into_iter().zip(kinds).enumerate() {
        let parts = handle.decode().unwrap();
        assert_eq!(
            (parts.slot, parts.generation, parts.kind),
            (index as u32, BOOT_INITIAL_HANDLE_GENERATION, kind)
        );
    }
    assert_eq!(CREDENTIAL_RAW_READ_OPERATIONS.len(), 3);
    assert_eq!(CREDENTIAL_IDENTITY_OPERATIONS.len(), 2);
    assert_eq!(CREDENTIAL_RAW_READ_PROFILE_KEY.raw(), 1);
    assert_eq!(CREDENTIAL_IDENTITY_PROFILE_KEY.raw(), 2);
    assert_eq!(CREDENTIAL_STATE_PAGE_COUNT, 24);
    assert_eq!(CREDENTIAL_BULK_PAGE_COUNT, 1);
    assert_eq!(CREDENTIAL_BULK_OPERATION_BUDGET, 1);
    assert_eq!(CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS, u64::MAX / 2);
}

fn u32le(h: &mut blake3::Hasher, value: u32) {
    h.update(&value.to_le_bytes());
}
fn u64le(h: &mut blake3::Hasher, value: u64) {
    h.update(&value.to_le_bytes());
}

#[test]
fn credential_ready_digest_matches_independent_canonical_preimage() {
    let mut h = blake3::Hasher::new();
    h.update(CREDENTIAL_READY_CONTRACT_DOMAIN);
    h.update(&CREDENTIAL_ENTRY_CONTRACT_ID.bytes());
    u32le(&mut h, CREDENTIAL_GRANT_POLICY_REVISION);
    for role in [10u64, 9u64] {
        u64le(&mut h, role);
    }
    for (slot, kind) in [
        (0u32, HandleType::Process),
        (1, HandleType::Clock),
        (2, HandleType::Endpoint),
        (3, HandleType::Endpoint),
        (4, HandleType::Endpoint),
    ] {
        u64le(&mut h, RawHandle::new(slot, 1, kind).unwrap().raw());
    }
    for value in [
        CREDENTIAL_PROCESS_SELF_RIGHTS,
        CREDENTIAL_CLOCK_RIGHTS,
        CREDENTIAL_CLIENT_RIGHTS,
        CREDENTIAL_CLIENT_RIGHTS,
        CREDENTIAL_CLIENT_RIGHTS,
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
            BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
            BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
            BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
        ),
        (
            shared::raw_store_service::RAW_STORE_SERVICE_INTERFACE_ID,
            shared::raw_store_service::RAW_STORE_SERVICE_INTERFACE_REVISION,
            shared::raw_store_service::RAW_STORE_SERVICE_OPERATION_SET_ID,
        ),
        (
            MM_SYSTEM_MEMORY_INTERFACE_ID,
            C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
            C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
        ),
        (
            shared::identity_service::INTERFACE_ID,
            shared::identity_service::INTERFACE_REVISION,
            shared::identity_service::OPERATION_SET_ID,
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
    ] {
        u32le(&mut h, op.0);
    }
    u32le(&mut h, 3);
    for op in [1u32, 2, 3] {
        u32le(&mut h, op);
    }
    u32le(&mut h, 2);
    for op in [1u32, 2] {
        u32le(&mut h, op);
    }
    u32le(&mut h, 0);
    u64le(&mut h, CREDENTIAL_CALL_DEADLINE_TICKS);
    u64le(&mut h, CREDENTIAL_IDLE_SLEEP_TICKS);
    u32le(&mut h, C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS);
    u64le(&mut h, CREDENTIAL_MAX_HISTORY_RECORDS);
    u32le(
        &mut h,
        shared::raw_store_service::RAW_STORE_SERVICE_REPLY_SCHEMA_REVISION,
    );
    u64le(
        &mut h,
        shared::raw_store_service::RAW_STORE_SESSION_OBSERVATION_BYTES as u64,
    );
    u64le(
        &mut h,
        shared::raw_store_service::RAW_STORE_REF_OBSERVATION_BYTES as u64,
    );
    u64le(
        &mut h,
        shared::identity_service::OBSERVATION_HEADER_BYTES as u64,
    );
    u64le(
        &mut h,
        shared::identity_service::MAX_OBSERVATION_BYTES as u64,
    );
    u64le(&mut h, shared::credential_enrollment::BYTES as u64);
    u64le(&mut h, shared::credential_record::BYTES as u64);
    h.update(shared::credential_enrollment::HEAD_REF_DOMAIN);
    u32le(&mut h, CREDENTIAL_STATE_PAGE_COUNT);
    h.update(&[
        shared::MemorySecurityClass::SystemSecret as u8,
        shared::MemorySecurityClass::SystemSecret as u8,
    ]);
    u64le(&mut h, 2); // Ordinary Identity window also stages public control metadata.
    u64le(&mut h, 480);
    for (key, slot, class) in [
        (1u64, 2u32, shared::MemorySecurityClass::SystemSecret),
        (2, 4, shared::MemorySecurityClass::Ordinary),
    ] {
        u64le(&mut h, key);
        u32le(&mut h, slot);
        u32le(&mut h, 1);
        h.update(&[MachineBulkBufferMode::WriteTransferred as u8, class as u8]);
        u64le(&mut h, 1);
        u64le(&mut h, u64::MAX / 2);
        u64le(&mut h, BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE);
        h.update(&[shared::invocation_policy::BulkTerminalDisposition::ReturnOnAnyTerminal as u8]);
    }
    assert_eq!(*h.finalize().as_bytes(), credential_ready_contract_digest());
}
