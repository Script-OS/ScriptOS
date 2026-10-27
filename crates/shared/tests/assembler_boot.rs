#![cfg(feature = "boot-handoff")]

use shared::boot_policy::MachineBulkBufferMode;
use shared::kernel_abi::*;
use shared::memory_service::{
    C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION, C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
    MM_SYSTEM_MEMORY_INTERFACE_ID, MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
    MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS, MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS,
    MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS, MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS,
};
use shared::system_boot::*;

#[test]
fn assembler_boot_contract_keeps_five_common_handles_and_adds_system_sources() {
    assert_eq!(ASSEMBLER_ENTRY_CONTRACT_ID.bytes(), *b"SOS.ASM.BOOT.v1!");
    assert_eq!(ASSEMBLER_ROOT_INDEX, 10);
    assert_eq!(QEMU_VIRT_M1_ROOT_ROLE_IDS[ASSEMBLER_ROOT_INDEX], 11);
    assert_eq!(ASSEMBLER_GRANT_POLICY_REVISION, 8);
    assert_eq!(
        ASSEMBLER_READY_CONTRACT_DOMAIN,
        b"ScriptOS Assembler Bootstrap ReadyContract v8\0"
    );
    assert_eq!(
        M1_SYSTEM_ASSEMBLER_READY_CONTRACT_DOMAIN,
        b"ScriptOS M1 SYSTEM Assembler Bootstrap ReadyContract v12\0"
    );
    assert_eq!(
        [
            ASSEMBLER_PROCESS_SELF_SLOT,
            ASSEMBLER_CLOCK_SLOT,
            ASSEMBLER_PACKAGE_CLIENT_SLOT,
            ASSEMBLER_RAW_CLIENT_SLOT,
            ASSEMBLER_MEMORY_CLIENT_SLOT
        ],
        [0, 1, 2, 3, 4]
    );
    let handles = assembler_initial_handles();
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
    assert_eq!(
        ASSEMBLER_PROCESS_SELF_RIGHTS,
        PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER | PROCESS_RIGHT_DESCRIBE_BOOT_CONTEXT
    );
    assert_eq!(ASSEMBLER_CLOCK_RIGHTS, CLOCK_RIGHT_READ_NOW);
    assert_eq!(ASSEMBLER_CLIENT_RIGHTS, ENDPOINT_RIGHT_INVOKE);
    assert_eq!(M1_SYSTEM_ASSEMBLER_INITIAL_HANDLE_COUNT, 9);
    assert_eq!(ASSEMBLER_ENTROPY_CLIENT_SLOT, 8);
    assert_eq!(
        [
            ASSEMBLER_ORDINARY_CLOCK_GRANT,
            ASSEMBLER_ORDINARY_MEMORY_GRANT,
            ASSEMBLER_ORDINARY_RAW_GRANT,
            ASSEMBLER_ORDINARY_ENTROPY_GRANT,
        ],
        [1, 2, 3, 4]
    );
    let issuer = m1_system_assembler_launch_issuer_handle().decode().unwrap();
    assert_eq!(
        (issuer.slot, issuer.generation, issuer.kind),
        (
            5,
            BOOT_INITIAL_HANDLE_GENERATION,
            HandleType::LaunchAuthority
        ),
    );
    assert_eq!(LAUNCH_AUTHORITY_RIGHT_NARROW_SYSTEM, 1);
    let pm = assembler_pm_start_handle().decode().unwrap();
    assert_eq!(
        (pm.slot, pm.generation, pm.kind),
        (6, BOOT_INITIAL_HANDLE_GENERATION, HandleType::Endpoint),
    );
    assert_eq!(
        ASSEMBLER_PACKAGE_OPERATIONS,
        [
            shared::package_catalog_service::DESCRIBE_CATALOG,
            shared::package_catalog_service::READ_CATALOG_RANGE,
            shared::package_catalog_service::READ_RECORD_RANGE,
            shared::package_catalog_service::READ_CONTENT_RANGE,
            shared::package_catalog_service::READ_PROVENANCE_RANGE,
            shared::package_catalog_service::ACQUIRE_SOURCE,
        ]
    );
    assert_eq!(shared::package_catalog_service::INTERFACE_REVISION, 3);
    assert_eq!(
        shared::package_catalog_service::OPERATION_SET_ID,
        0x534f_5350_4b47_0003
    );
    assert_eq!(
        ASSEMBLER_RAW_OPERATIONS,
        [
            shared::raw_store_service::RAW_STORE_OPERATION_DESCRIBE_SESSION,
            shared::raw_store_service::RAW_STORE_OPERATION_READ_OBJECT_RANGE,
            shared::raw_store_service::RAW_STORE_OPERATION_READ_REF,
            shared::raw_store_service::RAW_STORE_OPERATION_DESCRIBE_CAPACITY,
            shared::raw_store_service::RAW_STORE_OPERATION_BEGIN_OBJECT_PUT,
            shared::raw_store_service::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK,
            shared::raw_store_service::RAW_STORE_OPERATION_COMMIT_OBJECT_PUT,
            shared::raw_store_service::RAW_STORE_OPERATION_ABORT_OBJECT_PUT,
            shared::raw_store_service::RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF,
        ]
    );
    assert!(!ASSEMBLER_RAW_OPERATIONS
        .contains(&shared::raw_store_service::RAW_STORE_OPERATION_RELEASE_OBJECT));
    assert_eq!(ASSEMBLER_CATALOG_PROFILE_KEY.raw(), 1);
    assert_eq!(ASSEMBLER_RAW_PROFILE_KEY.raw(), 2);
    assert_eq!(ASSEMBLER_CATALOG_BULK_PAGE_COUNT, 16);
    assert_eq!(ASSEMBLER_RAW_READ_PAGE_COUNT, 1);
}

fn u32le(h: &mut blake3::Hasher, value: u32) {
    h.update(&value.to_le_bytes());
}
fn u64le(h: &mut blake3::Hasher, value: u64) {
    h.update(&value.to_le_bytes());
}

#[test]
fn assembler_ready_digest_matches_independent_canonical_preimage() {
    let mut h = blake3::Hasher::new();
    h.update(ASSEMBLER_READY_CONTRACT_DOMAIN);
    h.update(&ASSEMBLER_ENTRY_CONTRACT_ID.bytes());
    u32le(&mut h, ASSEMBLER_GRANT_POLICY_REVISION);
    for role in [11u64, 8, 6] {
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
        ASSEMBLER_PROCESS_SELF_RIGHTS,
        ASSEMBLER_CLOCK_RIGHTS,
        ASSEMBLER_CLIENT_RIGHTS,
        ASSEMBLER_CLIENT_RIGHTS,
        ASSEMBLER_CLIENT_RIGHTS,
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
            shared::package_catalog_service::INTERFACE_ID,
            shared::package_catalog_service::INTERFACE_REVISION,
            shared::package_catalog_service::OPERATION_SET_ID,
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
        MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS,
        MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS,
        MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS,
        MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS,
    ] {
        u32le(&mut h, op.0);
    }
    u32le(&mut h, 6);
    for op in [
        shared::package_catalog_service::DESCRIBE_CATALOG,
        shared::package_catalog_service::READ_CATALOG_RANGE,
        shared::package_catalog_service::READ_RECORD_RANGE,
        shared::package_catalog_service::READ_CONTENT_RANGE,
        shared::package_catalog_service::READ_PROVENANCE_RANGE,
        shared::package_catalog_service::ACQUIRE_SOURCE,
    ] {
        u32le(&mut h, op.0);
    }
    u32le(&mut h, ASSEMBLER_RAW_OPERATIONS.len() as u32);
    for op in ASSEMBLER_RAW_OPERATIONS {
        u32le(&mut h, op.0);
    }
    u32le(&mut h, 0);
    u64le(&mut h, ASSEMBLER_CALL_DEADLINE_TICKS);
    u32le(&mut h, ASSEMBLER_PACKAGE_INPUT_MAX_CALLS);
    u64le(&mut h, ASSEMBLER_IDLE_SLEEP_TICKS);
    u64le(&mut h, ASSEMBLER_RAW_REQUEST_WINDOW_TICKS);
    u32le(&mut h, C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS);
    u64le(
        &mut h,
        shared::package_catalog_service::OBSERVATION_HEADER_BYTES as u64,
    );
    u64le(
        &mut h,
        shared::package_catalog_service::MAX_OBSERVATION_BYTES as u64,
    );
    u64le(&mut h, shared::bootstrap_catalog::MAX_BYTES as u64);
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
    u64le(&mut h, shared::bootstrap_preparation::HEADER_BYTES as u64);
    u64le(&mut h, shared::bootstrap_preparation::MAX_BYTES as u64);
    h.update(shared::bootstrap_preparation::HEAD_REF_DOMAIN);
    for (key, slot, pages) in [(1u64, 2u32, 16u32), (2, 3, 1)] {
        u64le(&mut h, key);
        u32le(&mut h, slot);
        u32le(&mut h, pages);
        h.update(&[
            MachineBulkBufferMode::WriteTransferred as u8,
            shared::MemorySecurityClass::Ordinary as u8,
        ]);
        u64le(&mut h, 1);
        u64le(&mut h, u64::MAX / 2);
        u64le(&mut h, BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE);
        h.update(&[shared::invocation_policy::BulkTerminalDisposition::ReturnOnAnyTerminal as u8]);
    }
    assert_eq!(*h.finalize().as_bytes(), assembler_ready_contract_digest());
}
