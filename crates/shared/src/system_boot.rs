//! Authority-free contracts for SYSTEM boot roots, including C4 artifacts awaiting joint wiring.
//!
//! This module does not select a machine generation, mint a capability or authorize a package.
//! It only keeps the service artifact, D125 manifest producer and formal verifier on one exact
//! role/EntryContract/initial-slot vocabulary.

#[cfg(feature = "boot-handoff")]
use crate::boot_memory_import::{
    BOOT_MEMORY_IMPORT_BULK_WINDOW_PAYLOAD_WORDS, BOOT_MEMORY_IMPORT_HEADER_WORDS,
    BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS, BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS,
    BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS, BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS,
    BOOT_MEMORY_IMPORT_STREAM_REVISION,
};
use crate::boot_policy::MachineBulkBufferMode;
#[cfg(feature = "boot-handoff")]
use crate::invocation_policy::BulkTerminalDisposition;
#[cfg(feature = "boot-handoff")]
use crate::memory_service::{
    MM_SYSTEM_MEMORY_INTERFACE_ID, MM_SYSTEM_MEMORY_INTERFACE_REVISION,
    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
    MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT,
    MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT, MM_SYSTEM_MEMORY_OPERATION_SET_ID,
};
#[cfg(feature = "boot-handoff")]
use crate::random_service::{
    RANDOM_MAX_REQUEST_BYTES, RANDOM_SERVICE_INTERFACE_ID, RANDOM_SERVICE_INTERFACE_REVISION,
    RANDOM_SERVICE_OPERATION_DESCRIBE_STATE, RANDOM_SERVICE_OPERATION_FILL,
    RANDOM_SERVICE_OPERATION_SET_ID,
};
use crate::{
    device_gateway::DEVICE_KNOWN_RIGHTS,
    kernel_abi::{
        BulkBufferProfileKey, DmaWindowProfileKey, HandleType, RawHandle, AUDIT_STREAM_RIGHT_DRAIN,
        AUDIT_STREAM_RIGHT_WAIT, BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE, ENDPOINT_RIGHT_INVOKE,
        ENDPOINT_RIGHT_RECEIVE, ENDPOINT_RIGHT_WAIT_RECEIVE, PROCESS_RIGHT_DESCRIBE_BOOT_CONTEXT,
        PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
    },
    startup_abi::EntryContractId,
};

#[cfg(feature = "boot-handoff")]
use crate::block_service::{
    BLOCK_SERVICE_INTERFACE_ID, BLOCK_SERVICE_INTERFACE_REVISION,
    BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE, BLOCK_SERVICE_OPERATION_FLUSH,
    BLOCK_SERVICE_OPERATION_READ, BLOCK_SERVICE_OPERATION_SET_ID, BLOCK_SERVICE_OPERATION_WRITE,
};
#[cfg(feature = "boot-handoff")]
use crate::entropy_source::{
    ENTROPY_SOURCE_BATCH_BYTES, ENTROPY_SOURCE_INTERFACE_ID, ENTROPY_SOURCE_INTERFACE_REVISION,
    ENTROPY_SOURCE_OPERATION_FILL_BATCH, ENTROPY_SOURCE_OPERATION_SET_ID,
};
#[cfg(feature = "boot-handoff")]
use crate::raw_store::{
    RAW_STORE_ALLOCATION_LEAF_MAX_ENTRIES, RAW_STORE_ARENA_OFFSET,
    RAW_STORE_OPERATION_ID_POLICY_REVISION, RAW_STORE_SEGMENT_BYTES,
    RAW_STORE_SEGMENT_PAGE_LEDGER_BYTES, RAW_STORE_TREE_INTERNAL_MAX_ENTRIES,
};
#[cfg(feature = "boot-handoff")]
use crate::raw_store_service::{
    raw_store_boot_domain_bindings_are_canonical, RawStoreBootDomainBinding,
    RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT, RAW_STORE_REF_OBSERVATION_BYTES,
    RAW_STORE_SERVICE_INTERFACE_ID, RAW_STORE_SERVICE_INTERFACE_REVISION,
    RAW_STORE_SERVICE_MAX_CHUNK_BYTES, RAW_STORE_SERVICE_MAX_OBJECT_BYTES,
    RAW_STORE_SERVICE_OPERATIONS, RAW_STORE_SERVICE_OPERATION_SET_ID,
    RAW_STORE_SERVICE_REPLY_SCHEMA_REVISION, RAW_STORE_SESSION_OBSERVATION_BYTES,
};
#[cfg(feature = "boot-handoff")]
use crate::{
    device_gateway::{DEVICE_INTERFACE_ID, DEVICE_INTERFACE_REVISION},
    kernel_abi::{
        BOOT_MONOTONIC_CLOCK_INTERFACE_ID, BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
        BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID, CLOCK_OPERATION_NOW, CLOCK_RIGHT_READ_NOW,
        DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT, DEVICE_OPERATION_BIND_DMA,
        DEVICE_OPERATION_DESCRIBE_BLOCK_NAMESPACE, DEVICE_OPERATION_MAP_MMIO,
        PROCESS_OPERATION_DESCRIBE_BOOT_CONTEXT, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
        PROCESS_SELF_INTERFACE_ID, PROCESS_SELF_INTERFACE_REVISION, PROCESS_SELF_OPERATION_SET_ID,
    },
};

pub const C3_SYSTEM_ROOT_COUNT: u32 = 7;
pub const C3_PM_ROOT_INDEX: u32 = 0;
pub const C3_MM_ROOT_INDEX: u32 = 1;
pub const C3_AUDIT_ROOT_INDEX: u32 = 2;
pub const C3_BLOCK_DRIVER_ROOT_INDEX: u32 = 3;
pub const C3_RNG_DRIVER_ROOT_INDEX: u32 = 4;
pub const C3_RAW_STORE_ROOT_INDEX: u32 = 5;
pub const C3_ENTROPY_ROOT_INDEX: u32 = 6;

/// Current generation's MM client contract, indexed by the same imported root index. Both the
/// MM provider and the formal kernel adapter consume this table; neither keeps a role switch.
/// Empty entries authorize no operation. C4 replaces the complete table with its joint roster.
#[cfg(feature = "boot-handoff")]
pub const C3_MM_CLIENT_OPERATIONS: [&[crate::kernel_abi::OperationId];
    C3_SYSTEM_ROOT_COUNT as usize] = {
    let mut operations: [&[crate::kernel_abi::OperationId]; C3_SYSTEM_ROOT_COUNT as usize] =
        [&[]; C3_SYSTEM_ROOT_COUNT as usize];
    operations[C3_BLOCK_DRIVER_ROOT_INDEX as usize] = &[
        MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
        MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
    ];
    operations[C3_RNG_DRIVER_ROOT_INDEX as usize] = operations[C3_BLOCK_DRIVER_ROOT_INDEX as usize];
    operations[C3_RAW_STORE_ROOT_INDEX as usize] =
        &[MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW];
    operations[C3_ENTROPY_ROOT_INDEX as usize] = operations[C3_RAW_STORE_ROOT_INDEX as usize];
    operations
};

pub const AUDIT_PROCESS_SELF_SLOT: u32 = 0;
pub const AUDIT_BOOT_CLOCK_SLOT: u32 = 1;
pub const AUDIT_STREAM_SLOT: u32 = 2;
pub const AUDIT_INITIAL_HANDLE_COUNT: usize = 3;
pub const AUDIT_STREAM_RIGHTS: u64 = AUDIT_STREAM_RIGHT_DRAIN | AUDIT_STREAM_RIGHT_WAIT;
pub const AUDIT_SPOOL_RECORD_CAPACITY: u64 = 2048;
pub const AUDIT_SPOOL_RECORD_BYTES: u64 = crate::audit_record::INVOCATION_AUDIT_RECORD_BYTES as u64;
pub const AUDIT_SPOOL_BYTES: u64 = AUDIT_SPOOL_RECORD_CAPACITY * AUDIT_SPOOL_RECORD_BYTES;
pub const AUDIT_SPOOL_PAGES: u32 = 328;
pub const AUDIT_READY_STATE_COLLECTING: u32 = 1;
pub const AUDIT_READY_CONTRACT_DOMAIN: &[u8] = b"ScriptOS Audit Collector ReadyContract v1\0";
pub const AUDIT_FAILURE_DOMAIN: &[u8] = b"ScriptOS Audit Collector Failure v1\0";
const _: () = assert!(AUDIT_SPOOL_BYTES == AUDIT_SPOOL_PAGES as u64 * 4096);

/// D131: one initial request plus at most three retries for the existing retryable pre-Ready
/// MM requests and raw-store page I/O. This is a service policy, not a kernel grant extension.
pub const C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS: u32 = 4;

pub const ENTROPY_PROCESS_SELF_SLOT: u32 = 0;
pub const ENTROPY_SOURCE_CLIENT_SLOT: u32 = 1;
pub const ENTROPY_BOOT_CLOCK_SLOT: u32 = 2;
pub const ENTROPY_RANDOM_PROVIDER_SLOT: u32 = 3;
pub const ENTROPY_MEMORY_CLIENT_SLOT: u32 = 4;
pub const ENTROPY_INITIAL_HANDLE_COUNT: usize = 5;
pub const ENTROPY_GRANT_POLICY_REVISION: u32 = 2;
pub const ENTROPY_SOURCE_QUEUE_UNITS: u32 = 2;
pub const ENTROPY_SOURCE_BULK_PAGE_COUNT: u32 = 1;
pub const ENTROPY_SOURCE_BULK_MODE: MachineBulkBufferMode = MachineBulkBufferMode::WriteTransferred;
pub const ENTROPY_RANDOM_QUEUE_UNITS: u32 = 16;
pub const ENTROPY_RANDOM_MAX_OPERATION_UNITS: u64 = 16;
pub const ENTROPY_RANDOM_BUFFER_RIGHTS: u64 = BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE;
pub const ENTROPY_SOURCE_BUFFER_RIGHTS: u64 = BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE;
pub const ENTROPY_READY_STATE_SEQUENCE: u32 = 1;
pub const ENTROPY_READY_ENTROPY_EPOCH: u64 = 0;
pub const ENTROPY_SOURCE_BATCH_DEADLINE_TICKS: u64 = 1_000_000;
pub const ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS: u64 = u64::MAX / 2;
pub const ENTROPY_RANDOM_CALL_DEADLINE_TICKS: u64 = 2_500_000;
pub const ENTROPY_RANDOM_CPU_TICKS: u64 = 500_000;
pub const ENTROPY_FIRST_SEED_ATTEMPT_TICKS: u64 = 4_000_000;
pub const ENTROPY_SOURCE_BULK_PROFILE_KEY: BulkBufferProfileKey = match BulkBufferProfileKey::new(1)
{
    Some(value) => value,
    None => panic!("entropy source bulk profile key must be non-zero"),
};
pub const ENTROPY_PROCESS_SELF_RIGHTS: u64 =
    PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER | PROCESS_RIGHT_DESCRIBE_BOOT_CONTEXT;
pub const ENTROPY_SOURCE_CLIENT_RIGHTS: u64 = ENDPOINT_RIGHT_INVOKE;
pub const ENTROPY_RANDOM_PROVIDER_RIGHTS: u64 =
    ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE;
pub const ENTROPY_MEMORY_CLIENT_RIGHTS: u64 = ENDPOINT_RIGHT_INVOKE;
pub const ENTROPY_SOURCE_BULK_OPERATION_BUDGET: u64 = 1;

pub const ENTROPY_READY_CONTRACT_DOMAIN: &[u8] = b"ScriptOS Entropy Service ReadyContract v3\0";
pub const ENTROPY_FAILURE_DOMAIN: &[u8] = b"ScriptOS Entropy Service Failure v1\0";

/// Canonical runtime-semantic target profile used by the current Native RV64 SYSTEM roots.
/// The raw JSON target file and compiler invocation belong to build provenance; this identifier
/// covers only the ABI/data-layout/ISA contract that changes load or execution semantics.
pub const SCRIPTOS_NATIVE_RV64_SEMANTIC_PROFILE_ID: [u8; 32] =
    *b"SOS.Native.RV64IMAC.lp64.v1\0\0\0\0\0";

/// Acyclic identity input for the QEMU M1 machine projection and its service artifacts. This
/// contains no ELF/profile digest or activation state. The running generation remains selected
/// by the complete machine profile; compiling a new service does not admit a partial generation.
pub const QEMU_VIRT_M1_ROOT_ROLE_IDS: [u64; 11] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
/// Initial Package journal capacity; a longer history is incomplete, never truncated.
pub const PACKAGE_MAX_HISTORY_RECORDS: u64 = 64;
pub const IDENTITY_ROOT_INDEX: usize = 8;
pub const CREDENTIAL_ROOT_INDEX: usize = 9;
pub const ASSEMBLER_ROOT_INDEX: usize = 10;

/// Current seven-artifact projection of the same machine identity input.
pub const C3_ROOT_ROLE_IDS: [u64; C3_SYSTEM_ROOT_COUNT as usize] = {
    let mut roles = [0; C3_SYSTEM_ROOT_COUNT as usize];
    let mut index = 0;
    while index < roles.len() {
        roles[index] = QEMU_VIRT_M1_ROOT_ROLE_IDS[index];
        index += 1;
    }
    roles
};

#[cfg(feature = "boot-handoff")]
pub const RAW_STORE_BOOT_DOMAIN_POLICY_REVISION: u32 = 2;
/// C3 has no persistent-store clients. The first client domains enter atomically with the four
/// C4 roots that consume them; predeclaring those domains here would bind nonexistent roles.
#[cfg(feature = "boot-handoff")]
pub const C3_RAW_STORE_BOOT_DOMAIN_BINDINGS: [RawStoreBootDomainBinding; 0] = [];

/// Exact provider-private ObjectPut staging shape for the current raw-store root package.
/// C3 has no ObjectPut stream owner, so it also carries no provider-private staging pages. C4
/// introduces both the four domains and their exact staging capacity in a new machine generation.
#[cfg(feature = "boot-handoff")]
pub const C3_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT: usize = 0;
#[cfg(feature = "boot-handoff")]
pub const C3_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT: u32 =
    (C3_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT * RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT)
        as u32;

#[cfg(feature = "boot-handoff")]
const _: () = assert!(
    C3_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT
        <= crate::raw_store_service::RAW_STORE_BOOT_DOMAIN_MAX_BINDINGS
        && C3_RAW_STORE_BOOT_DOMAIN_BINDINGS.len() <= C3_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT
        && C3_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT as usize
            == C3_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT
                * RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT
);

pub const PM_ENTRY_CONTRACT_ID: EntryContractId = match EntryContractId::new(*b"SOS.PM.BOOT.v1!!") {
    Some(value) => value,
    None => panic!("the PM EntryContract identifier must be non-zero"),
};

pub const MM_ENTRY_CONTRACT_ID: EntryContractId = match EntryContractId::new(*b"SOS.MM.BOOT.v4!!") {
    Some(value) => value,
    None => panic!("the SYSTEM MM EntryContract identifier must be non-zero"),
};

pub const AUDIT_ENTRY_CONTRACT_ID: EntryContractId =
    match EntryContractId::new(*b"SOS.AUD.BOOT.v1!") {
        Some(value) => value,
        None => panic!("the Audit EntryContract identifier must be non-zero"),
    };

pub const BLOCK_DRIVER_ENTRY_CONTRACT_ID: EntryContractId =
    match EntryContractId::new(*b"SOS.BLK.BOOT.v1!") {
        Some(value) => value,
        None => panic!("the block-driver EntryContract identifier must be non-zero"),
    };

pub const RNG_DRIVER_ENTRY_CONTRACT_ID: EntryContractId =
    match EntryContractId::new(*b"SOS.RNG.BOOT.v1!") {
        Some(value) => value,
        None => panic!("the rng-driver EntryContract identifier must be non-zero"),
    };

pub const RAW_STORE_ENTRY_CONTRACT_ID: EntryContractId =
    match EntryContractId::new(*b"SOS.RAW.BOOT.v1!") {
        Some(value) => value,
        None => panic!("the raw-store EntryContract identifier must be non-zero"),
    };

pub const ENTROPY_ENTRY_CONTRACT_ID: EntryContractId =
    match EntryContractId::new(*b"SOS.ENT.BOOT.v1!") {
        Some(value) => value,
        None => panic!("the entropy EntryContract identifier must be non-zero"),
    };

/// C4 Identity contracts do not add a root to the running C3 roster.
pub const IDENTITY_ENTRY_CONTRACT_ID: EntryContractId =
    match EntryContractId::new(*b"SOS.IDN.BOOT.v1!") {
        Some(value) => value,
        None => panic!("the Identity EntryContract identifier must be non-zero"),
    };
pub const IDENTITY_PROCESS_SELF_SLOT: u32 = 0;
pub const IDENTITY_PROVIDER_SLOT: u32 = 1;
pub const IDENTITY_CLOCK_SLOT: u32 = 2;
pub const IDENTITY_RAW_CLIENT_SLOT: u32 = 3;
pub const IDENTITY_MEMORY_CLIENT_SLOT: u32 = 4;
pub const IDENTITY_INITIAL_HANDLE_COUNT: usize = 5;
pub const IDENTITY_GRANT_POLICY_REVISION: u32 = 1;
pub const IDENTITY_PROCESS_SELF_RIGHTS: u64 =
    PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER | PROCESS_RIGHT_DESCRIBE_BOOT_CONTEXT;
pub const IDENTITY_PROVIDER_RIGHTS: u64 = ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE;
pub const IDENTITY_CLIENT_RIGHTS: u64 = ENDPOINT_RIGHT_INVOKE;
pub const IDENTITY_QUEUE_UNITS: u32 = 2;
pub const IDENTITY_RECEIVE_WINDOW_TICKS: u64 = 1_000_000;
pub const IDENTITY_CALL_DEADLINE_TICKS: u64 = 2_500_000;
pub const IDENTITY_CPU_TICKS: u64 = 500_000;
pub const IDENTITY_RAW_REQUEST_WINDOW_TICKS: u64 = 1_000_000;
/// Artifact recovery ceiling, not a persistent format or UserId-space limit. Never truncate.
pub const IDENTITY_MAX_HISTORY_RECORDS: u64 = 64;
pub const IDENTITY_RAW_READ_PAGE_COUNT: u32 = 1;
pub const IDENTITY_RAW_READ_PROFILE_KEY: BulkBufferProfileKey = match BulkBufferProfileKey::new(1) {
    Some(value) => value,
    None => panic!("the Identity raw-read profile key must be non-zero"),
};
pub const IDENTITY_BULK_OPERATION_BUDGET: u64 = 1;
pub const IDENTITY_RAW_READ_DEADLINE_WINDOW_TICKS: u64 = u64::MAX / 2;
pub const IDENTITY_RAW_READ_OPERATIONS: [crate::kernel_abi::OperationId; 3] = [
    crate::raw_store_service::RAW_STORE_OPERATION_DESCRIBE_SESSION,
    crate::raw_store_service::RAW_STORE_OPERATION_READ_OBJECT_RANGE,
    crate::raw_store_service::RAW_STORE_OPERATION_READ_REF,
];
pub const IDENTITY_READY_CONTRACT_DOMAIN: &[u8] = b"ScriptOS Identity Recovery ReadyContract v2\0";

/// C4 Credential recovery is a consumer root. It owns no provider Endpoint; its only service
/// calls are the three read-only raw-store operations, the two Identity queries, and MM bulk
/// acquisition. These facts are deliberately separate from the C3 roster.
pub const CREDENTIAL_ENTRY_CONTRACT_ID: EntryContractId =
    match EntryContractId::new(*b"SOS.CRD.BOOT.v1!") {
        Some(value) => value,
        None => panic!("the Credential EntryContract identifier must be non-zero"),
    };
pub const CREDENTIAL_PROCESS_SELF_SLOT: u32 = 0;
pub const CREDENTIAL_CLOCK_SLOT: u32 = 1;
pub const CREDENTIAL_RAW_CLIENT_SLOT: u32 = 2;
pub const CREDENTIAL_MEMORY_CLIENT_SLOT: u32 = 3;
pub const CREDENTIAL_IDENTITY_CLIENT_SLOT: u32 = 4;
pub const CREDENTIAL_INITIAL_HANDLE_COUNT: usize = 5;
pub const CREDENTIAL_GRANT_POLICY_REVISION: u32 = 1;
pub const CREDENTIAL_PROCESS_SELF_RIGHTS: u64 =
    PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER | PROCESS_RIGHT_DESCRIBE_BOOT_CONTEXT;
pub const CREDENTIAL_CLOCK_RIGHTS: u64 = crate::kernel_abi::CLOCK_RIGHT_READ_NOW;
pub const CREDENTIAL_CLIENT_RIGHTS: u64 = ENDPOINT_RIGHT_INVOKE;
pub const CREDENTIAL_CALL_DEADLINE_TICKS: u64 = 1_000_000;
pub const CREDENTIAL_IDLE_SLEEP_TICKS: u64 = 1_000_000;
pub const CREDENTIAL_MAX_HISTORY_RECORDS: u64 = 64;
pub const CREDENTIAL_RAW_READ_PROFILE_KEY: BulkBufferProfileKey = match BulkBufferProfileKey::new(1)
{
    Some(value) => value,
    None => panic!("the Credential raw-read profile key must be non-zero"),
};
pub const CREDENTIAL_IDENTITY_PROFILE_KEY: BulkBufferProfileKey = match BulkBufferProfileKey::new(2)
{
    Some(value) => value,
    None => panic!("the Credential Identity profile key must be non-zero"),
};
pub const CREDENTIAL_BULK_PAGE_COUNT: u32 = 1;
pub const CREDENTIAL_BULK_OPERATION_BUDGET: u64 = 1;
pub const CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS: u64 = u64::MAX / 2;
pub const CREDENTIAL_STATE_PAGE_COUNT: u32 = 24;
#[cfg(feature = "boot-handoff")]
pub fn credential_storage_mapping_indices(
    plan: crate::boot_root::RootImagePlanView<'_>,
    raw: u32,
    identity: u32,
) -> Option<[u32; 3]> {
    use crate::boot_root::{RootImageMappingKind, ROOT_PAGE_BYTES};
    use crate::memory_security::MemorySecurityClass;
    let header = plan.header();
    let reserved = [
        header.entry_mapping_index,
        header.stack_mapping_index,
        header.tls_mapping_index,
        header.startup_mapping_index,
        header.env_mapping_index,
    ];
    if raw == identity
        || [raw, identity]
            .iter()
            .any(|index| *index >= header.mapping_count || reserved.contains(index))
    {
        return None;
    }
    let exact = |index: u32, pages: u32, class| {
        let mapping = plan.mapping(index as usize).ok()?;
        (mapping.kind == RootImageMappingKind::ZeroedPrivate
            && mapping.security_class == class
            && mapping.permissions.bits() == 0b11
            && mapping.memory_bytes == u64::from(pages) * ROOT_PAGE_BYTES
            && mapping.alignment >= ROOT_PAGE_BYTES
            && mapping.source_offset == 0
            && mapping.source_bytes == 0
            && mapping.guard_low_bytes == 0
            && mapping.guard_high_bytes == 0)
            .then_some(())
    };
    exact(raw, 1, MemorySecurityClass::SystemSecret)?;
    exact(identity, 1, MemorySecurityClass::Ordinary)?;
    let stack = plan.mapping(header.stack_mapping_index as usize).ok()?;
    if stack.kind != RootImageMappingKind::Stack
        || stack.security_class != MemorySecurityClass::SystemSecret
    {
        return None;
    }
    let mut state = None;
    for index in 0..header.mapping_count {
        let mapping = plan.mapping(index as usize).ok()?;
        if index == raw || index == identity || index == header.stack_mapping_index {
            continue;
        }
        if mapping.security_class == MemorySecurityClass::Ordinary && !mapping.permissions.write() {
            continue;
        }
        if reserved.contains(&index)
            || exact(
                index,
                CREDENTIAL_STATE_PAGE_COUNT,
                MemorySecurityClass::SystemSecret,
            )
            .is_none()
            || state.replace(index).is_some()
        {
            return None;
        }
    }
    Some([state?, raw, identity])
}

pub const CREDENTIAL_RAW_READ_OPERATIONS: [crate::kernel_abi::OperationId; 3] = [
    crate::raw_store_service::RAW_STORE_OPERATION_DESCRIBE_SESSION,
    crate::raw_store_service::RAW_STORE_OPERATION_READ_OBJECT_RANGE,
    crate::raw_store_service::RAW_STORE_OPERATION_READ_REF,
];
pub const CREDENTIAL_IDENTITY_OPERATIONS: [crate::kernel_abi::OperationId; 2] = [
    crate::identity_service::DESCRIBE_RECOVERY,
    crate::identity_service::RESOLVE_CREATION,
];
pub const CREDENTIAL_READY_CONTRACT_DOMAIN: &[u8] =
    b"ScriptOS Credential Recovery ReadyContract v2\0";

pub const fn credential_initial_handles() -> [RawHandle; CREDENTIAL_INITIAL_HANDLE_COUNT] {
    let kinds = [
        HandleType::Process,
        HandleType::Clock,
        HandleType::Endpoint,
        HandleType::Endpoint,
        HandleType::Endpoint,
    ];
    let mut handles = [RawHandle::INVALID; CREDENTIAL_INITIAL_HANDLE_COUNT];
    let mut index = 0;
    while index < handles.len() {
        handles[index] =
            match RawHandle::new(index as u32, BOOT_INITIAL_HANDLE_GENERATION, kinds[index]) {
                Some(handle) => handle,
                None => panic!("the Credential initial handles must be representable"),
            };
        index += 1;
    }
    handles
}

#[cfg(feature = "boot-handoff")]
pub fn credential_ready_contract_digest() -> [u8; 32] {
    use crate::raw_store_service as raw;
    let mut h = blake3::Hasher::new();
    h.update(CREDENTIAL_READY_CONTRACT_DOMAIN);
    h.update(&CREDENTIAL_ENTRY_CONTRACT_ID.bytes());
    h.update(&CREDENTIAL_GRANT_POLICY_REVISION.to_le_bytes());
    for role in [
        QEMU_VIRT_M1_ROOT_ROLE_IDS[CREDENTIAL_ROOT_INDEX],
        QEMU_VIRT_M1_ROOT_ROLE_IDS[IDENTITY_ROOT_INDEX],
    ] {
        h.update(&role.to_le_bytes());
    }
    for handle in credential_initial_handles() {
        h.update(&handle.raw().to_le_bytes());
    }
    for value in [
        CREDENTIAL_PROCESS_SELF_RIGHTS,
        CREDENTIAL_CLOCK_RIGHTS,
        CREDENTIAL_CLIENT_RIGHTS,
        CREDENTIAL_CLIENT_RIGHTS,
        CREDENTIAL_CLIENT_RIGHTS,
    ] {
        h.update(&value.to_le_bytes());
    }
    for (id, revision, operations) in [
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
            raw::RAW_STORE_SERVICE_INTERFACE_ID,
            raw::RAW_STORE_SERVICE_INTERFACE_REVISION,
            raw::RAW_STORE_SERVICE_OPERATION_SET_ID,
        ),
        (
            MM_SYSTEM_MEMORY_INTERFACE_ID,
            MM_SYSTEM_MEMORY_INTERFACE_REVISION,
            MM_SYSTEM_MEMORY_OPERATION_SET_ID,
        ),
        (
            crate::identity_service::INTERFACE_ID,
            crate::identity_service::INTERFACE_REVISION,
            crate::identity_service::OPERATION_SET_ID,
        ),
    ] {
        h.update(&id[0].to_le_bytes());
        h.update(&id[1].to_le_bytes());
        h.update(&revision.to_le_bytes());
        h.update(&operations.to_le_bytes());
    }
    for op in [
        PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
        PROCESS_OPERATION_DESCRIBE_BOOT_CONTEXT,
        CLOCK_OPERATION_NOW,
        MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
    ] {
        h.update(&op.0.to_le_bytes());
    }
    for ops in [
        CREDENTIAL_RAW_READ_OPERATIONS.as_slice(),
        CREDENTIAL_IDENTITY_OPERATIONS.as_slice(),
    ] {
        h.update(&(ops.len() as u32).to_le_bytes());
        for op in ops {
            h.update(&op.0.to_le_bytes());
        }
    }
    h.update(&0u32.to_le_bytes());
    h.update(&CREDENTIAL_CALL_DEADLINE_TICKS.to_le_bytes());
    h.update(&CREDENTIAL_IDLE_SLEEP_TICKS.to_le_bytes());
    h.update(&C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS.to_le_bytes());
    h.update(&CREDENTIAL_MAX_HISTORY_RECORDS.to_le_bytes());
    h.update(&(raw::RAW_STORE_SERVICE_REPLY_SCHEMA_REVISION).to_le_bytes());
    h.update(&(raw::RAW_STORE_SESSION_OBSERVATION_BYTES as u64).to_le_bytes());
    h.update(&(raw::RAW_STORE_REF_OBSERVATION_BYTES as u64).to_le_bytes());
    h.update(&(crate::identity_service::OBSERVATION_HEADER_BYTES as u64).to_le_bytes());
    h.update(&(crate::identity_service::MAX_OBSERVATION_BYTES as u64).to_le_bytes());
    h.update(&(crate::credential_enrollment::BYTES as u64).to_le_bytes());
    h.update(&(crate::credential_record::BYTES as u64).to_le_bytes());
    h.update(crate::credential_enrollment::HEAD_REF_DOMAIN);
    h.update(&CREDENTIAL_STATE_PAGE_COUNT.to_le_bytes());
    h.update(&[
        crate::MemorySecurityClass::SystemSecret as u8,
        crate::MemorySecurityClass::SystemSecret as u8,
    ]);
    // The already-owned Ordinary Identity page stages public descriptors before Endpoint Start.
    h.update(&CREDENTIAL_IDENTITY_PROFILE_KEY.raw().to_le_bytes());
    h.update(&crate::kernel_abi::PROCESS_CONTROL_BUFFER_MAX_BYTES.to_le_bytes());
    for (key, slot, class) in [
        (
            CREDENTIAL_RAW_READ_PROFILE_KEY,
            CREDENTIAL_RAW_CLIENT_SLOT,
            crate::MemorySecurityClass::SystemSecret,
        ),
        (
            CREDENTIAL_IDENTITY_PROFILE_KEY,
            CREDENTIAL_IDENTITY_CLIENT_SLOT,
            crate::MemorySecurityClass::Ordinary,
        ),
    ] {
        h.update(&key.raw().to_le_bytes());
        h.update(&slot.to_le_bytes());
        h.update(&CREDENTIAL_BULK_PAGE_COUNT.to_le_bytes());
        h.update(&[MachineBulkBufferMode::WriteTransferred as u8, class as u8]);
        h.update(&CREDENTIAL_BULK_OPERATION_BUDGET.to_le_bytes());
        h.update(&CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS.to_le_bytes());
        h.update(&(BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE).to_le_bytes());
        h.update(&[BulkTerminalDisposition::ReturnOnAnyTerminal as u8]);
    }
    *h.finalize().as_bytes()
}

pub const fn identity_initial_handles() -> [RawHandle; IDENTITY_INITIAL_HANDLE_COUNT] {
    let kinds = [
        HandleType::Process,
        HandleType::Endpoint,
        HandleType::Clock,
        HandleType::Endpoint,
        HandleType::Endpoint,
    ];
    let mut handles = [RawHandle::INVALID; IDENTITY_INITIAL_HANDLE_COUNT];
    let mut index = 0;
    while index < handles.len() {
        handles[index] =
            match RawHandle::new(index as u32, BOOT_INITIAL_HANDLE_GENERATION, kinds[index]) {
                Some(handle) => handle,
                None => panic!("the Identity initial handles must be representable"),
            };
        index += 1;
    }
    handles
}

/// The single machine projection must consume this complete rule set; it still owns policy and
/// trampoline IDs, exact Endpoint references and cross-root grants.
pub const IDENTITY_INVOCATION_RULES: [crate::invocation_policy::InvocationPolicyRuleProfile; 2] = [
    identity_invocation_rule(
        crate::identity_service::DESCRIBE_RECOVERY,
        1,
        crate::identity_service::OBSERVATION_HEADER_BYTES as u64,
    ),
    identity_invocation_rule(
        crate::identity_service::RESOLVE_CREATION,
        5,
        crate::identity_service::MAX_OBSERVATION_BYTES as u64,
    ),
];
const fn identity_invocation_rule(
    operation: crate::kernel_abi::OperationId,
    words: u8,
    bytes: u64,
) -> crate::invocation_policy::InvocationPolicyRuleProfile {
    use crate::invocation_policy::*;
    let mut attachments = InvocationPolicyRuleProfile::empty_attachments();
    attachments[0] = InvocationAttachmentPolicyProfile::new(
        HandleType::Buffer,
        InvocationTransferModeSet::BORROW,
        BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
        0,
        0,
    );
    // MM reserves the bulk pages before invocation; the call allocates no new resident page.
    let budget = InvocationBudgetProfile::new(IDENTITY_CPU_TICKS, 0, bytes, 1);
    InvocationPolicyRuleProfile {
        operation,
        mode: crate::kernel_abi::InvokeMode::Start,
        call_kind: InvocationCallKind::Own,
        minimum_inline_words: 0,
        maximum_inline_words: 0,
        minimum_descriptor_words: words,
        maximum_descriptor_words: words,
        attachment_count: 1,
        attachments,
        decision: InvocationPolicyDecisionProfile {
            operation_units: 1,
            maximum_call_ticks: IDENTITY_CALL_DEADLINE_TICKS,
            reservation: budget,
            per_origin_outstanding_limit: 1,
            per_origin_budget_limit: budget,
            maximum_delegation_depth: 0,
            bulk_terminal_disposition: BulkTerminalDisposition::ReturnOnAnyTerminal,
        },
    }
}

#[cfg(feature = "boot-handoff")]
pub fn identity_ready_contract_digest() -> [u8; 32] {
    use crate::invocation_policy::{
        encode_invocation_policy_rule, invocation_policy_rules_are_canonical,
    };
    use crate::{identity_service as identity, raw_store_service as raw};
    let mut h = blake3::Hasher::new();
    h.update(IDENTITY_READY_CONTRACT_DOMAIN);
    h.update(&IDENTITY_ENTRY_CONTRACT_ID.bytes());
    h.update(&IDENTITY_GRANT_POLICY_REVISION.to_le_bytes());
    for index in [
        IDENTITY_ROOT_INDEX,
        CREDENTIAL_ROOT_INDEX,
        ASSEMBLER_ROOT_INDEX,
    ] {
        h.update(&QEMU_VIRT_M1_ROOT_ROLE_IDS[index].to_le_bytes());
    }
    for handle in identity_initial_handles() {
        h.update(&handle.raw().to_le_bytes());
    }
    for value in [
        IDENTITY_PROCESS_SELF_RIGHTS,
        IDENTITY_PROVIDER_RIGHTS,
        CLOCK_RIGHT_READ_NOW,
        IDENTITY_CLIENT_RIGHTS,
        IDENTITY_CLIENT_RIGHTS,
    ] {
        h.update(&value.to_le_bytes());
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
            MM_SYSTEM_MEMORY_INTERFACE_REVISION,
            MM_SYSTEM_MEMORY_OPERATION_SET_ID,
        ),
    ] {
        h.update(&id[0].to_le_bytes());
        h.update(&id[1].to_le_bytes());
        h.update(&revision.to_le_bytes());
        h.update(&operations.to_le_bytes());
    }
    for op in [
        PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
        PROCESS_OPERATION_DESCRIBE_BOOT_CONTEXT,
        CLOCK_OPERATION_NOW,
        MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
    ] {
        h.update(&op.0.to_le_bytes());
    }
    h.update(&(IDENTITY_RAW_READ_OPERATIONS.len() as u32).to_le_bytes());
    for op in IDENTITY_RAW_READ_OPERATIONS {
        h.update(&op.0.to_le_bytes());
    }
    assert!(invocation_policy_rules_are_canonical(
        &IDENTITY_INVOCATION_RULES
    ));
    h.update(&(IDENTITY_INVOCATION_RULES.len() as u32).to_le_bytes());
    for rule in IDENTITY_INVOCATION_RULES {
        h.update(&encode_invocation_policy_rule(rule).expect("canonical Identity rule"));
    }
    h.update(&IDENTITY_QUEUE_UNITS.to_le_bytes());
    h.update(&IDENTITY_RECEIVE_WINDOW_TICKS.to_le_bytes());
    h.update(&IDENTITY_RAW_REQUEST_WINDOW_TICKS.to_le_bytes());
    h.update(&C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS.to_le_bytes());
    h.update(&IDENTITY_MAX_HISTORY_RECORDS.to_le_bytes());
    h.update(&(identity::OBSERVATION_HEADER_BYTES as u64).to_le_bytes());
    h.update(&(identity::MAX_OBSERVATION_BYTES as u64).to_le_bytes());
    h.update(&raw::RAW_STORE_SERVICE_REPLY_SCHEMA_REVISION.to_le_bytes());
    h.update(&(raw::RAW_STORE_SESSION_OBSERVATION_BYTES as u64).to_le_bytes());
    h.update(&(raw::RAW_STORE_REF_OBSERVATION_BYTES as u64).to_le_bytes());
    h.update(&IDENTITY_RAW_READ_PROFILE_KEY.raw().to_le_bytes());
    h.update(&IDENTITY_RAW_READ_PAGE_COUNT.to_le_bytes());
    h.update(&IDENTITY_BULK_OPERATION_BUDGET.to_le_bytes());
    h.update(&IDENTITY_RAW_READ_DEADLINE_WINDOW_TICKS.to_le_bytes());
    h.update(&(BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE).to_le_bytes());
    h.update(&[
        MachineBulkBufferMode::WriteTransferred as u8,
        crate::MemorySecurityClass::Ordinary as u8,
        BulkTerminalDisposition::ReturnOnAnyTerminal as u8,
    ]);
    h.update(crate::identity_creation::HEAD_REF_DOMAIN);
    for bytes in [
        crate::identity_creation::BYTES,
        crate::identity_user_record::MAX_BYTES,
        crate::identity_membership::BYTES,
    ] {
        h.update(&(bytes as u64).to_le_bytes());
    }
    *h.finalize().as_bytes()
}

pub const PM_PROCESS_SELF_SLOT: u32 = 0;
pub const PM_FIRST_CHILD_PERMIT_SLOT: u32 = 1;
pub const PM_LAST_CHILD_PERMIT_SLOT: u32 = C3_SYSTEM_ROOT_COUNT - 1;
pub const PM_BOOT_CLOCK_SLOT: u32 = C3_SYSTEM_ROOT_COUNT;
pub const BOOT_INITIAL_HANDLE_GENERATION: u32 = 1;

pub const MM_PROCESS_SELF_SLOT: u32 = 0;
pub const MM_BOOT_MEMORY_HANDOFF_SLOT: u32 = 1;
pub const MM_MEMORY_CONTROL_SLOT: u32 = 2;
pub const MM_BOOT_CLOCK_SLOT: u32 = 3;
pub const MM_SYSTEM_MEMORY_ENDPOINT_SLOT: u32 = 4;
pub const MM_SYSTEM_MEMORY_PROVIDER_RIGHTS: u64 =
    ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE;
/// Finite provider polling window. This is an implementation profile, not a caller deadline or
/// an Endpoint authority lifetime.
pub const MM_SYSTEM_MEMORY_RECEIVE_WINDOW_TICKS: u64 = 1_000_000;
/// C2/C3 production leaf profile. This is a closed-world implementation ceiling, not a Native
/// ABI promise; changing it changes the SYSTEM MM package and BootGeneration policy together.
#[cfg(feature = "boot-handoff")]
pub const MM_BOOT_IMPORT_MAX_RESIDENT_PAGES: usize = 1024;
#[cfg(feature = "boot-handoff")]
pub const MM_BOOT_IMPORT_MAX_OBJECTS: usize =
    crate::boot_bundle::MAX_BOOT_ROOTS * crate::boot_root::MAX_ROOT_IMAGE_MAPPINGS;
/// At most one ordinary bulk profile may select an initial owner mapping, so the generation-wide
/// import ceiling is identical to the object ceiling. This is stream storage, not a Buffer quota.
#[cfg(feature = "boot-handoff")]
pub const MM_BOOT_IMPORT_MAX_BULK_WINDOWS: usize = MM_BOOT_IMPORT_MAX_OBJECTS;
/// Current closed-world SYSTEM MM budget for all post-import runtime layout reservations across
/// all live AddressSpaces and purposes (Device, MM-backed Buffer, future typed shared windows).
/// This is a package/BootGeneration mechanism profile, not a Native ABI promise.
#[cfg(feature = "boot-handoff")]
pub const MM_RUNTIME_LAYOUT_MAX_RESERVATIONS: usize = 32;
/// One root must be able to retain all of its initial mappings and, in the worst distribution,
/// consume the complete generation-wide runtime reservation budget.
#[cfg(feature = "boot-handoff")]
pub const MM_LAYOUT_REGIONS_PER_ROOT: usize =
    crate::boot_root::MAX_ROOT_IMAGE_MAPPINGS + MM_RUNTIME_LAYOUT_MAX_RESERVATIONS;
#[cfg(feature = "boot-handoff")]
pub const MM_BOOT_IMPORT_MAX_WORDS: usize = BOOT_MEMORY_IMPORT_HEADER_WORDS
    + crate::boot_bundle::MAX_BOOT_ROOTS
        * (BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS)
    + MM_BOOT_IMPORT_MAX_OBJECTS
        * (BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS)
    + MM_BOOT_IMPORT_MAX_RESIDENT_PAGES
        * (BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS)
    + MM_BOOT_IMPORT_MAX_BULK_WINDOWS
        * (BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_BULK_WINDOW_PAYLOAD_WORDS);
#[cfg(feature = "boot-handoff")]
pub const MM_BOOT_IMPORT_MAX_BYTES: usize = MM_BOOT_IMPORT_MAX_WORDS * core::mem::size_of::<u64>();

/// A bounded request deadline slice. This is not the StartPermit authority lifetime: the kernel
/// independently checks the permit's machine-policy deadline on every attempt.
pub const PM_BOOT_REQUEST_WINDOW_TICKS: u64 = 1_000_000;

pub const BLOCK_DRIVER_PROCESS_SELF_SLOT: u32 = 0;
pub const BLOCK_DRIVER_SERVICE_ENDPOINT_SLOT: u32 = 1;
pub const BLOCK_DRIVER_BOOT_CLOCK_SLOT: u32 = 2;
pub const BLOCK_DRIVER_DEVICE_SLOT: u32 = 3;
pub const BLOCK_DRIVER_MEMORY_ENDPOINT_SLOT: u32 = 4;
pub const BLOCK_DRIVER_INITIAL_HANDLE_COUNT: usize = 5;

/// C3 M1 uses one direct split queue and one 8KiB boot-resident DMA window. These are
/// BootGeneration/package policy facts, not Native ABI ceilings.
pub const BLOCK_DRIVER_QUEUE_SIZE: u32 = 8;
pub const BLOCK_DRIVER_DMA_PROFILE_KEY: DmaWindowProfileKey = match DmaWindowProfileKey::new(1) {
    Some(value) => value,
    None => panic!("the block-driver DMA profile key must be non-zero"),
};
pub const BLOCK_DRIVER_DMA_PAGE_COUNT: u32 = 2;
pub const BLOCK_DRIVER_DMA_BUFFER_OPERATION_BUDGET: u64 = 1;
pub const BLOCK_DRIVER_DMA_BUFFER_DEADLINE_WINDOW_TICKS: u64 = u64::MAX / 2;
pub const BLOCK_DRIVER_MAX_TRANSFER_BYTES: u64 = 4096;
pub const BLOCK_DRIVER_REQUIRED_FEATURES: u64 = (1 << 32) | (1 << 6) | (1 << 9);
pub const BLOCK_DRIVER_FORBIDDEN_FEATURES: u64 = 1 << 5;
pub const BLOCK_DRIVER_DEVICE_RIGHTS: u64 = DEVICE_KNOWN_RIGHTS;
pub const BLOCK_DRIVER_SERVICE_PROVIDER_RIGHTS: u64 =
    ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE;
pub const BLOCK_DRIVER_MEMORY_CLIENT_RIGHTS: u64 = ENDPOINT_RIGHT_INVOKE;
pub const BLOCK_DRIVER_RECEIVE_WINDOW_TICKS: u64 = 1_000_000;
pub const BLOCK_DRIVER_REQUEST_WINDOW_TICKS: u64 = 1_000_000;

pub const RNG_DRIVER_PROCESS_SELF_SLOT: u32 = 0;
pub const RNG_DRIVER_SOURCE_ENDPOINT_SLOT: u32 = 1;
pub const RNG_DRIVER_BOOT_CLOCK_SLOT: u32 = 2;
pub const RNG_DRIVER_DEVICE_SLOT: u32 = 3;
pub const RNG_DRIVER_MEMORY_ENDPOINT_SLOT: u32 = 4;
pub const RNG_DRIVER_INITIAL_HANDLE_COUNT: usize = 5;
pub const RNG_DRIVER_QUEUE_SIZE: u32 = 8;
pub const RNG_DRIVER_DMA_PROFILE_KEY: DmaWindowProfileKey = match DmaWindowProfileKey::new(1) {
    Some(value) => value,
    None => panic!("the rng-driver DMA profile key must be non-zero"),
};
pub const RNG_DRIVER_DMA_PAGE_COUNT: u32 = 2;
pub const RNG_DRIVER_REQUIRED_FEATURES: u64 = 1 << 32;
pub const RNG_DRIVER_FORBIDDEN_FEATURES: u64 = 0;
pub const RNG_DRIVER_DEVICE_RIGHTS: u64 = DEVICE_KNOWN_RIGHTS;
pub const RNG_DRIVER_SOURCE_PROVIDER_RIGHTS: u64 =
    ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE;
pub const RNG_DRIVER_MEMORY_CLIENT_RIGHTS: u64 = ENDPOINT_RIGHT_INVOKE;
pub const RNG_DRIVER_RECEIVE_WINDOW_TICKS: u64 = 1_000_000;
pub const RNG_DRIVER_REQUEST_WINDOW_TICKS: u64 = 1_000_000;

pub const RAW_STORE_PROCESS_SELF_SLOT: u32 = 0;
pub const RAW_STORE_SERVICE_ENDPOINT_SLOT: u32 = 1;
pub const RAW_STORE_BOOT_CLOCK_SLOT: u32 = 2;
pub const RAW_STORE_BLOCK_ENDPOINT_SLOT: u32 = 3;
pub const RAW_STORE_MEMORY_ENDPOINT_SLOT: u32 = 4;
pub const RAW_STORE_INITIAL_HANDLE_COUNT: usize = 5;
pub const RAW_STORE_PROCESS_SELF_RIGHTS: u64 =
    PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER | PROCESS_RIGHT_DESCRIBE_BOOT_CONTEXT;
pub const RAW_STORE_SERVICE_PROVIDER_RIGHTS: u64 =
    ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE;
pub const RAW_STORE_BLOCK_CLIENT_RIGHTS: u64 = ENDPOINT_RIGHT_INVOKE;
pub const RAW_STORE_MEMORY_CLIENT_RIGHTS: u64 = ENDPOINT_RIGHT_INVOKE;
pub const RAW_STORE_RECEIVE_WINDOW_TICKS: u64 = 1_000_000;
pub const RAW_STORE_REQUEST_WINDOW_TICKS: u64 = 1_000_000;
pub const RAW_STORE_BLOCK_BUFFER_PAGE_COUNT: u32 = 1;
pub const RAW_STORE_BLOCK_BUFFER_MODE: MachineBulkBufferMode =
    MachineBulkBufferMode::WriteTransferred;
pub const RAW_STORE_BLOCK_BUFFER_OPERATION_BUDGET: u64 = 1;
pub const RAW_STORE_BLOCK_BUFFER_DEADLINE_WINDOW_TICKS: u64 = u64::MAX / 2;
pub const BLOCK_DRIVER_SERVICE_ENDPOINT_QUEUE_UNITS: u32 = 4;
pub const RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS: u32 = 4;

/// Classified storage layout shared by the raw artifact producer and boot semantic gate.
/// The two transfer pages, one private scratch segment and the stack carry physical-page bytes.
/// The signed plan supplies scratch/stack capacity; no extra Buffer or DMA authority is created.
#[cfg(feature = "boot-handoff")]
pub fn raw_store_storage_security_classes_match(
    plan: crate::boot_root::RootImagePlanView<'_>,
    bulk_indices: [u32; 2],
) -> bool {
    use crate::boot_root::{RootImageMappingKind, ROOT_PAGE_BYTES};
    use crate::memory_security::MemorySecurityClass;
    let header = plan.header();
    let reserved = [
        header.entry_mapping_index,
        header.stack_mapping_index,
        header.tls_mapping_index,
        header.startup_mapping_index,
        header.env_mapping_index,
    ];
    if bulk_indices[0] == bulk_indices[1]
        || bulk_indices
            .iter()
            .any(|index| *index >= header.mapping_count || reserved.contains(index))
    {
        return false;
    }
    let mut scratch_count = 0;
    for index in 0..header.mapping_count {
        let Ok(mapping) = plan.mapping(index as usize) else {
            return false;
        };
        if index == header.stack_mapping_index {
            if mapping.kind != RootImageMappingKind::Stack
                || mapping.security_class != MemorySecurityClass::SystemSecret
            {
                return false;
            }
        } else if bulk_indices.contains(&index)
            || mapping.security_class == MemorySecurityClass::SystemSecret
        {
            if reserved.contains(&index)
                || mapping.kind != RootImageMappingKind::ZeroedPrivate
                || mapping.security_class != MemorySecurityClass::SystemSecret
                || mapping.permissions.bits() != 0b11
                || mapping.memory_bytes == 0
                || mapping.memory_bytes % ROOT_PAGE_BYTES != 0
                || mapping.source_offset != 0
                || mapping.source_bytes != 0
                || mapping.guard_low_bytes != 0
                || mapping.guard_high_bytes != 0
            {
                return false;
            }
            if bulk_indices.contains(&index) {
                if mapping.memory_bytes
                    != u64::from(RAW_STORE_BLOCK_BUFFER_PAGE_COUNT) * ROOT_PAGE_BYTES
                {
                    return false;
                }
            } else {
                scratch_count += 1;
            }
        }
    }
    scratch_count == 1
}
/// C3 M1 raw-store mount verifier ceiling. The service still observes the complete live block
/// namespace, but refuses an anchor whose committed prefix exceeds this package-bound budget.
/// This is neither an on-disk format limit nor a Native ABI promise; a later private-paging
/// profile may replace the static root-owned ledger and raise the value atomically.
#[cfg(feature = "boot-handoff")]
pub const RAW_STORE_MOUNT_MAX_COMMITTED_CAPACITY_BYTES: u64 = 1024 * 1024 * 1024;
#[cfg(feature = "boot-handoff")]
pub const RAW_STORE_MOUNT_MAX_SEGMENT_COUNT: usize = ((RAW_STORE_MOUNT_MAX_COMMITTED_CAPACITY_BYTES
    - RAW_STORE_ARENA_OFFSET)
    / RAW_STORE_SEGMENT_BYTES) as usize;
#[cfg(feature = "boot-handoff")]
pub const RAW_STORE_MOUNT_SEGMENT_LEDGER_BYTES: usize =
    RAW_STORE_MOUNT_MAX_SEGMENT_COUNT * RAW_STORE_SEGMENT_PAGE_LEDGER_BYTES;
#[cfg(feature = "boot-handoff")]
const RAW_STORE_MOUNT_MAX_ALLOCATION_LEAF_PAGES: usize =
    RAW_STORE_MOUNT_MAX_SEGMENT_COUNT.div_ceil(RAW_STORE_ALLOCATION_LEAF_MAX_ENTRIES);
/// Exact metadata-page scratch budget for rewriting the M1 maximum Allocation tree. The current
/// M1 ceiling needs one internal root above its bounded leaf set.
#[cfg(feature = "boot-handoff")]
pub const RAW_STORE_MOUNT_MAX_ALLOCATION_AUTHORING_PAGES: usize =
    RAW_STORE_MOUNT_MAX_ALLOCATION_LEAF_PAGES + 1;
#[cfg(feature = "boot-handoff")]
const _: () = assert!(
    RAW_STORE_MOUNT_MAX_ALLOCATION_LEAF_PAGES > 1
        && RAW_STORE_MOUNT_MAX_ALLOCATION_LEAF_PAGES <= RAW_STORE_TREE_INTERNAL_MAX_ENTRIES
);
pub const RAW_STORE_BLOCK_READ_PROFILE_KEY: BulkBufferProfileKey =
    match BulkBufferProfileKey::new(1) {
        Some(value) => value,
        None => panic!("the raw-store block-read profile key must be non-zero"),
    };
pub const RAW_STORE_BLOCK_WRITE_PROFILE_KEY: BulkBufferProfileKey =
    match BulkBufferProfileKey::new(2) {
        Some(value) => value,
        None => panic!("the raw-store block-write profile key must be non-zero"),
    };
pub const PM_READY_CONTRACT_DOMAIN: &[u8] = b"ScriptOS PM BootCoordinator ReadyContract v1\0";
pub const PM_FAILURE_DOMAIN: &[u8] = b"ScriptOS PM BootCoordinator Failure v1\0";
pub const MM_READY_CONTRACT_DOMAIN: &[u8] = b"ScriptOS SYSTEM MM BootRegistry ReadyContract v5\0";
pub const MM_FAILURE_DOMAIN: &[u8] = b"ScriptOS SYSTEM MM BootRegistry Failure v3\0";
pub const BLOCK_DRIVER_READY_CONTRACT_DOMAIN: &[u8] =
    b"ScriptOS VirtIO Block Driver ReadyContract v4\0";
pub const BLOCK_DRIVER_FAILURE_DOMAIN: &[u8] = b"ScriptOS VirtIO Block Driver Failure v1\0";
pub const RNG_DRIVER_READY_CONTRACT_DOMAIN: &[u8] =
    b"ScriptOS VirtIO RNG Driver ReadyContract v3\0";
pub const RNG_DRIVER_FAILURE_DOMAIN: &[u8] = b"ScriptOS VirtIO RNG Driver Failure v1\0";
pub const RAW_STORE_READY_CONTRACT_DOMAIN: &[u8] =
    b"ScriptOS Persistent RawStore ReadyContract v4\0";
pub const RAW_STORE_FAILURE_DOMAIN: &[u8] = b"ScriptOS Persistent RawStore Failure v1\0";
pub const fn pm_process_self_handle() -> RawHandle {
    match RawHandle::new(
        PM_PROCESS_SELF_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Process,
    ) {
        Some(value) => value,
        None => panic!("the canonical PM ProcessSelf handle must be representable"),
    }
}

/// Return the exact PM-local StartPermit handle for one non-PM canonical root index.
pub const fn pm_child_start_permit(root_index: u32) -> Option<RawHandle> {
    if root_index <= C3_PM_ROOT_INDEX || root_index >= C3_SYSTEM_ROOT_COUNT {
        return None;
    }
    RawHandle::new(
        PM_FIRST_CHILD_PERMIT_SLOT + root_index - 1,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::StartPermit,
    )
}

pub const fn pm_boot_clock_handle() -> RawHandle {
    match RawHandle::new(
        PM_BOOT_CLOCK_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Clock,
    ) {
        Some(value) => value,
        None => panic!("the canonical PM Clock handle must be representable"),
    }
}

pub const fn mm_process_self_handle() -> RawHandle {
    match RawHandle::new(
        MM_PROCESS_SELF_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Process,
    ) {
        Some(value) => value,
        None => panic!("the canonical SYSTEM MM ProcessSelf handle must be representable"),
    }
}

pub const fn audit_process_self_handle() -> RawHandle {
    match RawHandle::new(
        AUDIT_PROCESS_SELF_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Process,
    ) {
        Some(value) => value,
        None => panic!("the canonical Audit ProcessSelf handle must be representable"),
    }
}

pub const fn audit_boot_clock_handle() -> RawHandle {
    match RawHandle::new(
        AUDIT_BOOT_CLOCK_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Clock,
    ) {
        Some(value) => value,
        None => panic!("the canonical Audit Clock handle must be representable"),
    }
}

pub const fn audit_stream_handle() -> RawHandle {
    match RawHandle::new(
        AUDIT_STREAM_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::AuditStream,
    ) {
        Some(value) => value,
        None => panic!("the canonical AuditStream handle must be representable"),
    }
}

pub const fn mm_boot_memory_handoff_handle() -> RawHandle {
    match RawHandle::new(
        MM_BOOT_MEMORY_HANDOFF_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::BootMemoryHandoff,
    ) {
        Some(value) => value,
        None => panic!("the canonical SYSTEM MM handoff handle must be representable"),
    }
}

pub const fn mm_memory_control_handle() -> RawHandle {
    match RawHandle::new(
        MM_MEMORY_CONTROL_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::MemoryControl,
    ) {
        Some(value) => value,
        None => panic!("the canonical SYSTEM MM MemoryControl handle must be representable"),
    }
}

pub const fn mm_boot_clock_handle() -> RawHandle {
    match RawHandle::new(
        MM_BOOT_CLOCK_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Clock,
    ) {
        Some(value) => value,
        None => panic!("the canonical SYSTEM MM Clock handle must be representable"),
    }
}

pub const fn mm_system_memory_endpoint_handle() -> RawHandle {
    match RawHandle::new(
        MM_SYSTEM_MEMORY_ENDPOINT_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Endpoint,
    ) {
        Some(value) => value,
        None => panic!("the canonical SYSTEM MM SystemMemory Endpoint must be representable"),
    }
}

pub const fn block_driver_process_self_handle() -> RawHandle {
    match RawHandle::new(
        BLOCK_DRIVER_PROCESS_SELF_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Process,
    ) {
        Some(value) => value,
        None => panic!("the canonical block-driver ProcessSelf handle must be representable"),
    }
}

pub const fn block_driver_service_endpoint_handle() -> RawHandle {
    match RawHandle::new(
        BLOCK_DRIVER_SERVICE_ENDPOINT_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Endpoint,
    ) {
        Some(value) => value,
        None => panic!("the canonical block-service Endpoint handle must be representable"),
    }
}

pub const fn block_driver_boot_clock_handle() -> RawHandle {
    match RawHandle::new(
        BLOCK_DRIVER_BOOT_CLOCK_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Clock,
    ) {
        Some(value) => value,
        None => panic!("the canonical block-driver Clock handle must be representable"),
    }
}

pub const fn block_driver_device_handle() -> RawHandle {
    match RawHandle::new(
        BLOCK_DRIVER_DEVICE_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Device,
    ) {
        Some(value) => value,
        None => panic!("the canonical block-driver Device handle must be representable"),
    }
}

pub const fn block_driver_memory_endpoint_handle() -> RawHandle {
    match RawHandle::new(
        BLOCK_DRIVER_MEMORY_ENDPOINT_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Endpoint,
    ) {
        Some(value) => value,
        None => panic!("the canonical block-driver SystemMemory client must be representable"),
    }
}

pub const fn rng_driver_process_self_handle() -> RawHandle {
    match RawHandle::new(
        RNG_DRIVER_PROCESS_SELF_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Process,
    ) {
        Some(value) => value,
        None => panic!("the canonical rng-driver ProcessSelf handle must be representable"),
    }
}

pub const fn rng_driver_source_endpoint_handle() -> RawHandle {
    match RawHandle::new(
        RNG_DRIVER_SOURCE_ENDPOINT_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Endpoint,
    ) {
        Some(value) => value,
        None => panic!("the canonical entropy-source Endpoint handle must be representable"),
    }
}

pub const fn rng_driver_boot_clock_handle() -> RawHandle {
    match RawHandle::new(
        RNG_DRIVER_BOOT_CLOCK_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Clock,
    ) {
        Some(value) => value,
        None => panic!("the canonical rng-driver Clock handle must be representable"),
    }
}

pub const fn rng_driver_device_handle() -> RawHandle {
    match RawHandle::new(
        RNG_DRIVER_DEVICE_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Device,
    ) {
        Some(value) => value,
        None => panic!("the canonical rng-driver Device handle must be representable"),
    }
}

pub const fn rng_driver_memory_endpoint_handle() -> RawHandle {
    match RawHandle::new(
        RNG_DRIVER_MEMORY_ENDPOINT_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Endpoint,
    ) {
        Some(value) => value,
        None => panic!("the canonical rng-driver SystemMemory client must be representable"),
    }
}

pub const fn entropy_process_self_handle() -> RawHandle {
    match RawHandle::new(
        ENTROPY_PROCESS_SELF_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Process,
    ) {
        Some(value) => value,
        None => panic!("the canonical entropy ProcessSelf handle must be representable"),
    }
}
pub const fn entropy_source_client_handle() -> RawHandle {
    match RawHandle::new(
        ENTROPY_SOURCE_CLIENT_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Endpoint,
    ) {
        Some(value) => value,
        None => panic!("the canonical entropy source client handle must be representable"),
    }
}
pub const fn entropy_boot_clock_handle() -> RawHandle {
    match RawHandle::new(
        ENTROPY_BOOT_CLOCK_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Clock,
    ) {
        Some(value) => value,
        None => panic!("the canonical entropy Clock handle must be representable"),
    }
}
pub const fn entropy_random_provider_handle() -> RawHandle {
    match RawHandle::new(
        ENTROPY_RANDOM_PROVIDER_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Endpoint,
    ) {
        Some(value) => value,
        None => panic!("the canonical entropy provider handle must be representable"),
    }
}
pub const fn entropy_memory_client_handle() -> RawHandle {
    match RawHandle::new(
        ENTROPY_MEMORY_CLIENT_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Endpoint,
    ) {
        Some(value) => value,
        None => panic!("the canonical entropy memory client handle must be representable"),
    }
}

#[cfg(feature = "boot-handoff")]
pub fn entropy_ready_contract_digest() -> [u8; 32] {
    entropy_ready_contract_digest_with_facts(
        MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
        C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS,
        ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS,
        ENTROPY_SOURCE_BUFFER_RIGHTS,
        ENTROPY_RANDOM_BUFFER_RIGHTS,
        BulkTerminalDisposition::ReturnOnAnyTerminal,
        BulkTerminalDisposition::NoBulk,
        BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke,
    )
}

#[cfg(feature = "boot-handoff")]
fn entropy_ready_contract_digest_with_facts(
    acquire_bulk_buffer_window: crate::kernel_abi::OperationId,
    bootstrap_max_request_attempts: u32,
    source_buffer_deadline_window_ticks: u64,
    source_buffer_rights: u64,
    random_buffer_rights: u64,
    source_fill_batch: BulkTerminalDisposition,
    random_describe_state: BulkTerminalDisposition,
    random_fill: BulkTerminalDisposition,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(ENTROPY_READY_CONTRACT_DOMAIN);
    for handle in [
        entropy_process_self_handle(),
        entropy_source_client_handle(),
        entropy_boot_clock_handle(),
        entropy_random_provider_handle(),
        entropy_memory_client_handle(),
    ] {
        hasher.update(&handle.raw().to_le_bytes());
    }
    hasher.update(&bootstrap_max_request_attempts.to_le_bytes());
    hasher.update(&RANDOM_SERVICE_INTERFACE_ID[0].to_le_bytes());
    hasher.update(&RANDOM_SERVICE_INTERFACE_ID[1].to_le_bytes());
    hasher.update(&RANDOM_SERVICE_INTERFACE_REVISION.to_le_bytes());
    hasher.update(&RANDOM_SERVICE_OPERATION_SET_ID.to_le_bytes());
    hasher.update(&RANDOM_SERVICE_OPERATION_DESCRIBE_STATE.0.to_le_bytes());
    hasher.update(&RANDOM_SERVICE_OPERATION_FILL.0.to_le_bytes());
    hasher.update(&RANDOM_MAX_REQUEST_BYTES.to_le_bytes());
    hasher.update(&crate::random_service::RANDOM_PAGE_BYTES.to_le_bytes());
    hasher.update(&ENTROPY_RANDOM_MAX_OPERATION_UNITS.to_le_bytes());
    hasher.update(&ENTROPY_RANDOM_PROVIDER_RIGHTS.to_le_bytes());
    hasher.update(&random_buffer_rights.to_le_bytes());
    hasher.update(&PROCESS_SELF_INTERFACE_ID[0].to_le_bytes());
    hasher.update(&PROCESS_SELF_INTERFACE_ID[1].to_le_bytes());
    hasher.update(&PROCESS_SELF_INTERFACE_REVISION.to_le_bytes());
    hasher.update(&PROCESS_SELF_OPERATION_SET_ID.to_le_bytes());
    hasher.update(&PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER.0.to_le_bytes());
    hasher.update(&PROCESS_OPERATION_DESCRIBE_BOOT_CONTEXT.0.to_le_bytes());
    hasher.update(&PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER.to_le_bytes());
    hasher.update(&PROCESS_RIGHT_DESCRIBE_BOOT_CONTEXT.to_le_bytes());
    hasher.update(&ENTROPY_PROCESS_SELF_RIGHTS.to_le_bytes());
    hasher.update(&ENTROPY_SOURCE_INTERFACE_ID[0].to_le_bytes());
    hasher.update(&ENTROPY_SOURCE_INTERFACE_ID[1].to_le_bytes());
    hasher.update(&ENTROPY_SOURCE_INTERFACE_REVISION.to_le_bytes());
    hasher.update(&ENTROPY_SOURCE_OPERATION_SET_ID.to_le_bytes());
    hasher.update(&ENTROPY_SOURCE_OPERATION_FILL_BATCH.0.to_le_bytes());
    hasher.update(&ENTROPY_SOURCE_BATCH_BYTES.to_le_bytes());
    hasher.update(&ENTROPY_SOURCE_CLIENT_RIGHTS.to_le_bytes());
    hasher.update(&ENTROPY_SOURCE_BULK_OPERATION_BUDGET.to_le_bytes());
    hasher.update(&ENTROPY_SOURCE_BULK_PAGE_COUNT.to_le_bytes());
    hasher.update(&[ENTROPY_SOURCE_BULK_MODE as u8]);
    hasher.update(&source_buffer_rights.to_le_bytes());
    hasher.update(&[source_fill_batch as u8]);
    hasher.update(&BOOT_MONOTONIC_CLOCK_INTERFACE_ID[0].to_le_bytes());
    hasher.update(&BOOT_MONOTONIC_CLOCK_INTERFACE_ID[1].to_le_bytes());
    hasher.update(&BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION.to_le_bytes());
    hasher.update(&BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID.to_le_bytes());
    hasher.update(&CLOCK_OPERATION_NOW.0.to_le_bytes());
    hasher.update(&CLOCK_RIGHT_READ_NOW.to_le_bytes());
    hasher.update(&crate::memory_service::MM_SYSTEM_MEMORY_INTERFACE_ID[0].to_le_bytes());
    hasher.update(&crate::memory_service::MM_SYSTEM_MEMORY_INTERFACE_ID[1].to_le_bytes());
    hasher.update(&crate::memory_service::MM_SYSTEM_MEMORY_INTERFACE_REVISION.to_le_bytes());
    hasher.update(&ENTROPY_GRANT_POLICY_REVISION.to_le_bytes());
    hasher.update(&ENTROPY_SOURCE_QUEUE_UNITS.to_le_bytes());
    hasher.update(&ENTROPY_RANDOM_QUEUE_UNITS.to_le_bytes());
    hasher.update(&ENTROPY_SOURCE_BATCH_DEADLINE_TICKS.to_le_bytes());
    hasher.update(&source_buffer_deadline_window_ticks.to_le_bytes());
    hasher.update(&ENTROPY_RANDOM_CALL_DEADLINE_TICKS.to_le_bytes());
    hasher.update(&ENTROPY_RANDOM_CPU_TICKS.to_le_bytes());
    hasher.update(&ENTROPY_FIRST_SEED_ATTEMPT_TICKS.to_le_bytes());
    hasher.update(&ENTROPY_SOURCE_BULK_PROFILE_KEY.raw().to_le_bytes());
    hasher.update(&ENTROPY_MEMORY_CLIENT_RIGHTS.to_le_bytes());
    hasher.update(&MM_SYSTEM_MEMORY_OPERATION_SET_ID.to_le_bytes());
    hasher.update(&acquire_bulk_buffer_window.0.to_le_bytes());
    hasher.update(&[crate::random_service::RandomState::Unseeded as u8]);
    hasher.update(&[random_describe_state as u8]);
    hasher.update(&[random_fill as u8]);
    hasher.update(&[crate::random_service::RandomProfile::HmacDrbgSha256Rbg2NpV1 as u8]);
    hasher.update(&[crate::random_service::RandomQuality::Cryptographic as u8]);
    hasher.update(&ENTROPY_READY_STATE_SEQUENCE.to_le_bytes());
    hasher.update(&ENTROPY_READY_ENTROPY_EPOCH.to_le_bytes());
    *hasher.finalize().as_bytes()
}

pub const fn raw_store_process_self_handle() -> RawHandle {
    match RawHandle::new(
        RAW_STORE_PROCESS_SELF_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Process,
    ) {
        Some(value) => value,
        None => panic!("the canonical raw-store ProcessSelf handle must be representable"),
    }
}

pub const fn raw_store_service_endpoint_handle() -> RawHandle {
    match RawHandle::new(
        RAW_STORE_SERVICE_ENDPOINT_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Endpoint,
    ) {
        Some(value) => value,
        None => panic!("the canonical raw-store provider Endpoint must be representable"),
    }
}

pub const fn raw_store_boot_clock_handle() -> RawHandle {
    match RawHandle::new(
        RAW_STORE_BOOT_CLOCK_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Clock,
    ) {
        Some(value) => value,
        None => panic!("the canonical raw-store Clock handle must be representable"),
    }
}

pub const fn raw_store_block_endpoint_handle() -> RawHandle {
    match RawHandle::new(
        RAW_STORE_BLOCK_ENDPOINT_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Endpoint,
    ) {
        Some(value) => value,
        None => panic!("the canonical raw-store block client must be representable"),
    }
}

pub const fn raw_store_memory_endpoint_handle() -> RawHandle {
    match RawHandle::new(
        RAW_STORE_MEMORY_ENDPOINT_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Endpoint,
    ) {
        Some(value) => value,
        None => panic!("the canonical raw-store SystemMemory client must be representable"),
    }
}

#[cfg(feature = "boot-handoff")]
pub fn pm_ready_contract_digest() -> [u8; 32] {
    *blake3::hash(PM_READY_CONTRACT_DOMAIN).as_bytes()
}

#[cfg(feature = "boot-handoff")]
pub fn audit_ready_contract_digest() -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(AUDIT_READY_CONTRACT_DOMAIN);
    hasher.update(&C3_AUDIT_ROOT_INDEX.to_le_bytes());
    hasher.update(&C3_ROOT_ROLE_IDS[C3_AUDIT_ROOT_INDEX as usize].to_le_bytes());
    hasher.update(&AUDIT_ENTRY_CONTRACT_ID.bytes());
    hasher.update(&audit_process_self_handle().raw().to_le_bytes());
    hasher.update(&audit_boot_clock_handle().raw().to_le_bytes());
    hasher.update(&audit_stream_handle().raw().to_le_bytes());
    hasher.update(&AUDIT_STREAM_RIGHTS.to_le_bytes());
    hasher.update(&AUDIT_SPOOL_RECORD_CAPACITY.to_le_bytes());
    hasher.update(&AUDIT_SPOOL_RECORD_BYTES.to_le_bytes());
    hasher.update(&AUDIT_READY_STATE_COLLECTING.to_le_bytes());
    *hasher.finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
pub fn audit_failure_digest(stage: u32, status: u32) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(AUDIT_FAILURE_DOMAIN);
    hasher.update(&stage.to_le_bytes());
    hasher.update(&status.to_le_bytes());
    *hasher.finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
pub fn pm_failure_digest(stage: u32, status: u32) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(PM_FAILURE_DOMAIN);
    hasher.update(&stage.to_le_bytes());
    hasher.update(&status.to_le_bytes());
    *hasher.finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
pub fn mm_ready_contract_digest() -> [u8; 32] {
    mm_ready_contract_digest_with_operations(&C3_MM_CLIENT_OPERATIONS)
}

#[cfg(feature = "boot-handoff")]
fn mm_ready_contract_digest_with_operations(
    operations_by_root: &[&[crate::kernel_abi::OperationId]],
) -> [u8; 32] {
    assert_eq!(operations_by_root.len(), C3_ROOT_ROLE_IDS.len());
    assert!(operations_by_root.iter().all(|operations| {
        crate::memory_service::mm_system_memory_operations_are_canonical(operations)
    }));
    let mut hasher = blake3::Hasher::new();
    hasher.update(MM_READY_CONTRACT_DOMAIN);
    hasher.update(&BOOT_MEMORY_IMPORT_STREAM_REVISION.to_le_bytes());
    for handle in [
        mm_process_self_handle(),
        mm_boot_memory_handoff_handle(),
        mm_memory_control_handle(),
        mm_boot_clock_handle(),
        mm_system_memory_endpoint_handle(),
    ] {
        hasher.update(&handle.raw().to_le_bytes());
    }
    hasher.update(&MM_SYSTEM_MEMORY_INTERFACE_ID[0].to_le_bytes());
    hasher.update(&MM_SYSTEM_MEMORY_INTERFACE_ID[1].to_le_bytes());
    hasher.update(&MM_SYSTEM_MEMORY_INTERFACE_REVISION.to_le_bytes());
    hasher.update(&MM_SYSTEM_MEMORY_OPERATION_SET_ID.to_le_bytes());
    hasher.update(
        &MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT
            .0
            .to_le_bytes(),
    );
    hasher.update(
        &MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT
            .0
            .to_le_bytes(),
    );
    hasher.update(
        &MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW
            .0
            .to_le_bytes(),
    );
    hasher.update(
        &MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW
            .0
            .to_le_bytes(),
    );
    hasher.update(&MM_SYSTEM_MEMORY_PROVIDER_RIGHTS.to_le_bytes());
    hasher.update(&MM_SYSTEM_MEMORY_RECEIVE_WINDOW_TICKS.to_le_bytes());
    hasher.update(&(operations_by_root.len() as u64).to_le_bytes());
    for (root_index, operations) in operations_by_root.iter().enumerate() {
        hasher.update(&(root_index as u32).to_le_bytes());
        hasher.update(&C3_ROOT_ROLE_IDS[root_index].to_le_bytes());
        hasher.update(&(operations.len() as u64).to_le_bytes());
        for operation in *operations {
            hasher.update(&operation.0.to_le_bytes());
        }
    }
    *hasher.finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
pub fn mm_failure_digest(stage: u32, status: u32) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(MM_FAILURE_DOMAIN);
    hasher.update(&BOOT_MEMORY_IMPORT_STREAM_REVISION.to_le_bytes());
    hasher.update(&stage.to_le_bytes());
    hasher.update(&status.to_le_bytes());
    *hasher.finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
pub fn block_driver_ready_contract_digest() -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(BLOCK_DRIVER_READY_CONTRACT_DOMAIN);
    for handle in [
        block_driver_process_self_handle(),
        block_driver_service_endpoint_handle(),
        block_driver_boot_clock_handle(),
        block_driver_device_handle(),
        block_driver_memory_endpoint_handle(),
    ] {
        hasher.update(&handle.raw().to_le_bytes());
    }
    hasher.update(&BLOCK_SERVICE_INTERFACE_ID[0].to_le_bytes());
    hasher.update(&BLOCK_SERVICE_INTERFACE_ID[1].to_le_bytes());
    hasher.update(&BLOCK_SERVICE_INTERFACE_REVISION.to_le_bytes());
    hasher.update(&BLOCK_SERVICE_OPERATION_SET_ID.to_le_bytes());
    for operation in [
        BLOCK_SERVICE_OPERATION_READ,
        BLOCK_SERVICE_OPERATION_WRITE,
        BLOCK_SERVICE_OPERATION_FLUSH,
        BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE,
    ] {
        hasher.update(&operation.0.to_le_bytes());
    }
    hasher.update(&BLOCK_DRIVER_SERVICE_PROVIDER_RIGHTS.to_le_bytes());
    hasher.update(&BLOCK_DRIVER_RECEIVE_WINDOW_TICKS.to_le_bytes());
    hasher.update(&MM_SYSTEM_MEMORY_INTERFACE_ID[0].to_le_bytes());
    hasher.update(&MM_SYSTEM_MEMORY_INTERFACE_ID[1].to_le_bytes());
    hasher.update(&MM_SYSTEM_MEMORY_INTERFACE_REVISION.to_le_bytes());
    hasher.update(&MM_SYSTEM_MEMORY_OPERATION_SET_ID.to_le_bytes());
    hasher.update(&BLOCK_DRIVER_MEMORY_CLIENT_RIGHTS.to_le_bytes());
    hasher.update(&BLOCK_DRIVER_REQUEST_WINDOW_TICKS.to_le_bytes());
    hasher.update(&C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS.to_le_bytes());
    hasher.update(&DEVICE_INTERFACE_ID[0].to_le_bytes());
    hasher.update(&DEVICE_INTERFACE_ID[1].to_le_bytes());
    hasher.update(&DEVICE_INTERFACE_REVISION.to_le_bytes());
    for operation in [
        DEVICE_OPERATION_MAP_MMIO,
        DEVICE_OPERATION_BIND_DMA,
        DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT,
        DEVICE_OPERATION_DESCRIBE_BLOCK_NAMESPACE,
    ] {
        hasher.update(&operation.0.to_le_bytes());
    }
    hasher.update(&BLOCK_DRIVER_DEVICE_RIGHTS.to_le_bytes());
    hasher.update(&BOOT_MONOTONIC_CLOCK_INTERFACE_ID[0].to_le_bytes());
    hasher.update(&BOOT_MONOTONIC_CLOCK_INTERFACE_ID[1].to_le_bytes());
    hasher.update(&BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION.to_le_bytes());
    hasher.update(&CLOCK_RIGHT_READ_NOW.to_le_bytes());
    hasher.update(&BLOCK_DRIVER_QUEUE_SIZE.to_le_bytes());
    hasher.update(&BLOCK_DRIVER_DMA_PROFILE_KEY.raw().to_le_bytes());
    hasher.update(&BLOCK_DRIVER_DMA_PAGE_COUNT.to_le_bytes());
    hasher.update(&BLOCK_DRIVER_MAX_TRANSFER_BYTES.to_le_bytes());
    hasher.update(&BLOCK_DRIVER_REQUIRED_FEATURES.to_le_bytes());
    hasher.update(&BLOCK_DRIVER_FORBIDDEN_FEATURES.to_le_bytes());
    hasher.update(&(BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE).to_le_bytes());
    hasher.update(&BLOCK_DRIVER_DMA_BUFFER_OPERATION_BUDGET.to_le_bytes());
    hasher.update(&BLOCK_DRIVER_DMA_BUFFER_DEADLINE_WINDOW_TICKS.to_le_bytes());
    // Exact memory roles: the original DMA region and stack carry storage payload; public
    // control/receive/result metadata stays Ordinary and may be used for control snapshots.
    hasher.update(&[
        crate::memory_security::MemorySecurityClass::SystemSecret.raw(),
        crate::memory_security::MemorySecurityClass::SystemSecret.raw(),
        crate::memory_security::MemorySecurityClass::Ordinary.raw(),
    ]);
    hasher.update(&[RAW_STORE_BLOCK_BUFFER_MODE as u8]);
    *hasher.finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
pub fn block_driver_failure_digest(stage: u32, status: u32) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(BLOCK_DRIVER_FAILURE_DOMAIN);
    hasher.update(&stage.to_le_bytes());
    hasher.update(&status.to_le_bytes());
    *hasher.finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
pub fn rng_driver_ready_contract_digest() -> [u8; 32] {
    rng_driver_ready_contract_digest_with_source_operation_budget(
        ENTROPY_SOURCE_BULK_OPERATION_BUDGET,
    )
}

#[cfg(feature = "boot-handoff")]
fn rng_driver_ready_contract_digest_with_source_operation_budget(
    source_operation_budget: u64,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(RNG_DRIVER_READY_CONTRACT_DOMAIN);
    for handle in [
        rng_driver_process_self_handle(),
        rng_driver_source_endpoint_handle(),
        rng_driver_boot_clock_handle(),
        rng_driver_device_handle(),
        rng_driver_memory_endpoint_handle(),
    ] {
        hasher.update(&handle.raw().to_le_bytes());
    }
    hasher.update(&ENTROPY_SOURCE_INTERFACE_ID[0].to_le_bytes());
    hasher.update(&ENTROPY_SOURCE_INTERFACE_ID[1].to_le_bytes());
    hasher.update(&ENTROPY_SOURCE_INTERFACE_REVISION.to_le_bytes());
    hasher.update(&ENTROPY_SOURCE_OPERATION_SET_ID.to_le_bytes());
    hasher.update(&ENTROPY_SOURCE_OPERATION_FILL_BATCH.0.to_le_bytes());
    hasher.update(&ENTROPY_SOURCE_BATCH_BYTES.to_le_bytes());
    hasher.update(&source_operation_budget.to_le_bytes());
    hasher.update(&RNG_DRIVER_SOURCE_PROVIDER_RIGHTS.to_le_bytes());
    hasher.update(&RNG_DRIVER_RECEIVE_WINDOW_TICKS.to_le_bytes());
    hasher.update(&MM_SYSTEM_MEMORY_INTERFACE_ID[0].to_le_bytes());
    hasher.update(&MM_SYSTEM_MEMORY_INTERFACE_ID[1].to_le_bytes());
    hasher.update(&MM_SYSTEM_MEMORY_INTERFACE_REVISION.to_le_bytes());
    hasher.update(&MM_SYSTEM_MEMORY_OPERATION_SET_ID.to_le_bytes());
    hasher.update(&RNG_DRIVER_MEMORY_CLIENT_RIGHTS.to_le_bytes());
    hasher.update(&RNG_DRIVER_REQUEST_WINDOW_TICKS.to_le_bytes());
    hasher.update(&C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS.to_le_bytes());
    hasher.update(&DEVICE_INTERFACE_ID[0].to_le_bytes());
    hasher.update(&DEVICE_INTERFACE_ID[1].to_le_bytes());
    hasher.update(&DEVICE_INTERFACE_REVISION.to_le_bytes());
    for operation in [
        DEVICE_OPERATION_MAP_MMIO,
        DEVICE_OPERATION_BIND_DMA,
        DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT,
    ] {
        hasher.update(&operation.0.to_le_bytes());
    }
    hasher.update(&RNG_DRIVER_DEVICE_RIGHTS.to_le_bytes());
    hasher.update(&BOOT_MONOTONIC_CLOCK_INTERFACE_ID[0].to_le_bytes());
    hasher.update(&BOOT_MONOTONIC_CLOCK_INTERFACE_ID[1].to_le_bytes());
    hasher.update(&BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION.to_le_bytes());
    hasher.update(&CLOCK_RIGHT_READ_NOW.to_le_bytes());
    hasher.update(&RNG_DRIVER_QUEUE_SIZE.to_le_bytes());
    hasher.update(&RNG_DRIVER_DMA_PROFILE_KEY.raw().to_le_bytes());
    hasher.update(&RNG_DRIVER_DMA_PAGE_COUNT.to_le_bytes());
    hasher.update(&RNG_DRIVER_REQUIRED_FEATURES.to_le_bytes());
    hasher.update(&RNG_DRIVER_FORBIDDEN_FEATURES.to_le_bytes());
    hasher.update(&(BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE).to_le_bytes());
    *hasher.finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
pub fn rng_driver_failure_digest(stage: u32, status: u32) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(RNG_DRIVER_FAILURE_DOMAIN);
    hasher.update(&stage.to_le_bytes());
    hasher.update(&status.to_le_bytes());
    *hasher.finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
fn hash_raw_store_boot_domain_policy(
    hasher: &mut blake3::Hasher,
    bindings: &[RawStoreBootDomainBinding],
) {
    assert!(raw_store_boot_domain_bindings_are_canonical(bindings));
    hasher.update(&RAW_STORE_BOOT_DOMAIN_POLICY_REVISION.to_le_bytes());
    hasher.update(&(bindings.len() as u64).to_le_bytes());
    for binding in bindings {
        hasher.update(&binding.root_role_id.to_le_bytes());
        hasher.update(&binding.domain.raw().to_le_bytes());
        hasher.update(&(binding.operations.len() as u64).to_le_bytes());
        for operation in binding.operations {
            hasher.update(&operation.0.to_le_bytes());
        }
    }
}

#[cfg(feature = "boot-handoff")]
pub fn raw_store_ready_contract_digest() -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(RAW_STORE_READY_CONTRACT_DOMAIN);
    for handle in [
        raw_store_process_self_handle(),
        raw_store_service_endpoint_handle(),
        raw_store_boot_clock_handle(),
        raw_store_block_endpoint_handle(),
        raw_store_memory_endpoint_handle(),
    ] {
        hasher.update(&handle.raw().to_le_bytes());
    }
    hasher.update(&PROCESS_SELF_INTERFACE_ID[0].to_le_bytes());
    hasher.update(&PROCESS_SELF_INTERFACE_ID[1].to_le_bytes());
    hasher.update(&PROCESS_SELF_INTERFACE_REVISION.to_le_bytes());
    hasher.update(&PROCESS_SELF_OPERATION_SET_ID.to_le_bytes());
    hasher.update(&PROCESS_OPERATION_DESCRIBE_BOOT_CONTEXT.0.to_le_bytes());
    hasher.update(&RAW_STORE_PROCESS_SELF_RIGHTS.to_le_bytes());
    hasher.update(&RAW_STORE_SERVICE_INTERFACE_ID[0].to_le_bytes());
    hasher.update(&RAW_STORE_SERVICE_INTERFACE_ID[1].to_le_bytes());
    hasher.update(&RAW_STORE_SERVICE_INTERFACE_REVISION.to_le_bytes());
    hasher.update(&RAW_STORE_SERVICE_OPERATION_SET_ID.to_le_bytes());
    hasher.update(&RAW_STORE_SERVICE_REPLY_SCHEMA_REVISION.to_le_bytes());
    hasher.update(&RAW_STORE_OPERATION_ID_POLICY_REVISION.to_le_bytes());
    hasher.update(&(RAW_STORE_SESSION_OBSERVATION_BYTES as u64).to_le_bytes());
    hasher.update(&(RAW_STORE_REF_OBSERVATION_BYTES as u64).to_le_bytes());
    hasher.update(&(RAW_STORE_SERVICE_OPERATIONS.len() as u64).to_le_bytes());
    for operation in RAW_STORE_SERVICE_OPERATIONS {
        hasher.update(&operation.0.to_le_bytes());
    }
    hash_raw_store_boot_domain_policy(&mut hasher, &C3_RAW_STORE_BOOT_DOMAIN_BINDINGS);
    hasher.update(&RAW_STORE_SERVICE_MAX_OBJECT_BYTES.to_le_bytes());
    hasher.update(&RAW_STORE_SERVICE_MAX_CHUNK_BYTES.to_le_bytes());
    hasher.update(&(RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT as u64).to_le_bytes());
    hasher.update(&C3_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT.to_le_bytes());
    hasher.update(&RAW_STORE_SERVICE_PROVIDER_RIGHTS.to_le_bytes());
    hasher.update(&RAW_STORE_RECEIVE_WINDOW_TICKS.to_le_bytes());
    hasher.update(&BLOCK_SERVICE_INTERFACE_ID[0].to_le_bytes());
    hasher.update(&BLOCK_SERVICE_INTERFACE_ID[1].to_le_bytes());
    hasher.update(&BLOCK_SERVICE_INTERFACE_REVISION.to_le_bytes());
    hasher.update(&BLOCK_SERVICE_OPERATION_SET_ID.to_le_bytes());
    for operation in [
        BLOCK_SERVICE_OPERATION_READ,
        BLOCK_SERVICE_OPERATION_WRITE,
        BLOCK_SERVICE_OPERATION_FLUSH,
        BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE,
    ] {
        hasher.update(&operation.0.to_le_bytes());
    }
    hasher.update(&RAW_STORE_BLOCK_CLIENT_RIGHTS.to_le_bytes());
    hasher.update(&MM_SYSTEM_MEMORY_INTERFACE_ID[0].to_le_bytes());
    hasher.update(&MM_SYSTEM_MEMORY_INTERFACE_ID[1].to_le_bytes());
    hasher.update(&MM_SYSTEM_MEMORY_INTERFACE_REVISION.to_le_bytes());
    hasher.update(&MM_SYSTEM_MEMORY_OPERATION_SET_ID.to_le_bytes());
    hasher.update(
        &MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW
            .0
            .to_le_bytes(),
    );
    hasher.update(&RAW_STORE_MEMORY_CLIENT_RIGHTS.to_le_bytes());
    hasher.update(&RAW_STORE_REQUEST_WINDOW_TICKS.to_le_bytes());
    hasher.update(&C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS.to_le_bytes());
    hasher.update(&RAW_STORE_BLOCK_READ_PROFILE_KEY.raw().to_le_bytes());
    hasher.update(&RAW_STORE_BLOCK_WRITE_PROFILE_KEY.raw().to_le_bytes());
    hasher.update(&RAW_STORE_BLOCK_BUFFER_PAGE_COUNT.to_le_bytes());
    hasher.update(&RAW_STORE_MOUNT_MAX_COMMITTED_CAPACITY_BYTES.to_le_bytes());
    hasher.update(&(RAW_STORE_MOUNT_MAX_SEGMENT_COUNT as u64).to_le_bytes());
    hasher.update(&(RAW_STORE_MOUNT_SEGMENT_LEDGER_BYTES as u64).to_le_bytes());
    hasher.update(&(RAW_STORE_MOUNT_MAX_ALLOCATION_AUTHORING_PAGES as u64).to_le_bytes());
    hasher.update(&BOOT_MONOTONIC_CLOCK_INTERFACE_ID[0].to_le_bytes());
    hasher.update(&BOOT_MONOTONIC_CLOCK_INTERFACE_ID[1].to_le_bytes());
    hasher.update(&BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION.to_le_bytes());
    hasher.update(&CLOCK_RIGHT_READ_NOW.to_le_bytes());
    hasher.update(&[RAW_STORE_BLOCK_BUFFER_MODE as u8]);
    hasher.update(&(BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE).to_le_bytes());
    hasher.update(&RAW_STORE_BLOCK_BUFFER_OPERATION_BUDGET.to_le_bytes());
    hasher.update(&RAW_STORE_BLOCK_BUFFER_DEADLINE_WINDOW_TICKS.to_le_bytes());
    // Read/write physical pages, private payload/path scratch and stack are Secret;
    // invocation control remains Ordinary.
    use crate::memory_security::MemorySecurityClass::{Ordinary, SystemSecret};
    hasher.update(&[
        SystemSecret.raw(),
        SystemSecret.raw(),
        SystemSecret.raw(),
        SystemSecret.raw(),
        Ordinary.raw(),
    ]);
    *hasher.finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
pub fn entropy_failure_digest(stage: u32, status: u32) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(ENTROPY_FAILURE_DOMAIN);
    hasher.update(&stage.to_le_bytes());
    hasher.update(&status.to_le_bytes());
    *hasher.finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
pub fn raw_store_failure_digest(stage: u32, status: u32) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(RAW_STORE_FAILURE_DOMAIN);
    hasher.update(&stage.to_le_bytes());
    hasher.update(&status.to_le_bytes());
    *hasher.finalize().as_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pm_initial_handles_are_dense_exact_and_fresh() {
        let process = pm_process_self_handle().decode().unwrap();
        assert_eq!(process.slot, 0);
        assert_eq!(process.generation, BOOT_INITIAL_HANDLE_GENERATION);
        assert_eq!(process.kind, HandleType::Process);

        for root_index in 1..C3_SYSTEM_ROOT_COUNT {
            let permit = pm_child_start_permit(root_index).unwrap().decode().unwrap();
            assert_eq!(permit.slot, root_index);
            assert_eq!(permit.generation, BOOT_INITIAL_HANDLE_GENERATION);
            assert_eq!(permit.kind, HandleType::StartPermit);
        }
        assert_eq!(pm_child_start_permit(0), None);
        assert_eq!(pm_child_start_permit(C3_SYSTEM_ROOT_COUNT), None);

        let clock = pm_boot_clock_handle().decode().unwrap();
        assert_eq!(clock.slot, C3_SYSTEM_ROOT_COUNT);
        assert_eq!(clock.generation, BOOT_INITIAL_HANDLE_GENERATION);
        assert_eq!(clock.kind, HandleType::Clock);
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn mm_initial_handles_and_wired_import_capacity_are_exact() {
        let process = mm_process_self_handle().decode().unwrap();
        assert_eq!(process.slot, MM_PROCESS_SELF_SLOT);
        assert_eq!(process.generation, BOOT_INITIAL_HANDLE_GENERATION);
        assert_eq!(process.kind, HandleType::Process);

        let handoff = mm_boot_memory_handoff_handle().decode().unwrap();
        assert_eq!(handoff.slot, MM_BOOT_MEMORY_HANDOFF_SLOT);
        assert_eq!(handoff.generation, BOOT_INITIAL_HANDLE_GENERATION);
        assert_eq!(handoff.kind, HandleType::BootMemoryHandoff);

        let memory_control = mm_memory_control_handle().decode().unwrap();
        assert_eq!(memory_control.slot, MM_MEMORY_CONTROL_SLOT);
        assert_eq!(memory_control.generation, BOOT_INITIAL_HANDLE_GENERATION);
        assert_eq!(memory_control.kind, HandleType::MemoryControl);

        let clock = mm_boot_clock_handle().decode().unwrap();
        assert_eq!(clock.slot, MM_BOOT_CLOCK_SLOT);
        assert_eq!(clock.generation, BOOT_INITIAL_HANDLE_GENERATION);
        assert_eq!(clock.kind, HandleType::Clock);

        let endpoint = mm_system_memory_endpoint_handle().decode().unwrap();
        assert_eq!(endpoint.slot, MM_SYSTEM_MEMORY_ENDPOINT_SLOT);
        assert_eq!(endpoint.generation, BOOT_INITIAL_HANDLE_GENERATION);
        assert_eq!(endpoint.kind, HandleType::Endpoint);
        assert_eq!(MM_SYSTEM_MEMORY_PROVIDER_RIGHTS, (1 << 2) | (1 << 3));
        assert_ne!(MM_SYSTEM_MEMORY_RECEIVE_WINDOW_TICKS, 0);
        assert_eq!(MM_BOOT_IMPORT_MAX_OBJECTS, 128);
        assert_eq!(MM_BOOT_IMPORT_MAX_BULK_WINDOWS, 128);
        assert_eq!(MM_BOOT_IMPORT_MAX_WORDS, 37_448);
        assert_eq!(MM_BOOT_IMPORT_MAX_BYTES, 299_584);
        assert_eq!(MM_RUNTIME_LAYOUT_MAX_RESERVATIONS, 32);
        assert_eq!(MM_LAYOUT_REGIONS_PER_ROOT, 40);
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn pm_ready_and_failure_domains_are_nonzero_and_separated() {
        let ready = pm_ready_contract_digest();
        let first = pm_failure_digest(1, 2);
        let second = pm_failure_digest(1, 3);
        assert_ne!(ready, [0; 32]);
        assert_ne!(first, [0; 32]);
        assert_ne!(ready, first);
        assert_ne!(first, second);

        let mm_ready = mm_ready_contract_digest();
        let mm_failure = mm_failure_digest(1, 2);
        assert_ne!(mm_ready, [0; 32]);
        assert_ne!(mm_failure, [0; 32]);
        assert_ne!(mm_ready, ready);
        assert_ne!(mm_failure, first);

        let block_ready = block_driver_ready_contract_digest();
        let block_failure = block_driver_failure_digest(1, 2);
        assert_ne!(block_ready, [0; 32]);
        assert_ne!(block_failure, [0; 32]);
        assert_ne!(block_ready, ready);
        assert_ne!(block_ready, mm_ready);
        assert_ne!(block_failure, first);
        assert_ne!(block_failure, mm_failure);
        assert_ne!(block_failure, block_driver_failure_digest(1, 3));

        let rng_ready = rng_driver_ready_contract_digest();
        let rng_failure = rng_driver_failure_digest(1, 2);
        assert_ne!(rng_ready, [0; 32]);
        assert_ne!(rng_failure, [0; 32]);
        assert_ne!(rng_ready, block_ready);
        assert_ne!(rng_failure, block_failure);
        assert_ne!(rng_failure, rng_driver_failure_digest(1, 3));

        let entropy_ready = entropy_ready_contract_digest();
        let entropy_failure = entropy_failure_digest(1, 2);
        assert_ne!(entropy_ready, [0; 32]);
        assert_ne!(entropy_failure, [0; 32]);
        assert_ne!(entropy_ready, rng_ready);
        assert_ne!(entropy_failure, rng_failure);
        assert_ne!(entropy_failure, entropy_failure_digest(1, 3));

        let raw_store_ready = raw_store_ready_contract_digest();
        let raw_store_failure = raw_store_failure_digest(1, 2);
        assert_ne!(raw_store_ready, [0; 32]);
        assert_ne!(raw_store_failure, [0; 32]);
        assert_ne!(raw_store_ready, entropy_ready);
        assert_ne!(raw_store_failure, entropy_failure);
        assert_ne!(raw_store_failure, raw_store_failure_digest(1, 3));
    }

    #[test]
    fn block_driver_initial_handles_are_dense_exact_and_fresh() {
        let handles = [
            (block_driver_process_self_handle(), HandleType::Process),
            (block_driver_service_endpoint_handle(), HandleType::Endpoint),
            (block_driver_boot_clock_handle(), HandleType::Clock),
            (block_driver_device_handle(), HandleType::Device),
            (block_driver_memory_endpoint_handle(), HandleType::Endpoint),
        ];
        assert_eq!(handles.len(), BLOCK_DRIVER_INITIAL_HANDLE_COUNT);
        for (slot, (handle, expected_kind)) in handles.into_iter().enumerate() {
            let parts = handle.decode().unwrap();
            assert_eq!(parts.slot, slot as u32);
            assert_eq!(parts.generation, BOOT_INITIAL_HANDLE_GENERATION);
            assert_eq!(parts.kind, expected_kind);
        }

        assert_eq!(C3_BLOCK_DRIVER_ROOT_INDEX, 3);
        assert_eq!(BLOCK_DRIVER_QUEUE_SIZE, 8);
        assert_eq!(BLOCK_DRIVER_DMA_PROFILE_KEY.raw(), 1);
        assert_eq!(BLOCK_DRIVER_DMA_PAGE_COUNT, 2);
        assert_eq!(BLOCK_DRIVER_MAX_TRANSFER_BYTES, 4096);
        assert_eq!(
            BLOCK_DRIVER_REQUIRED_FEATURES,
            (1 << 32) | (1 << 6) | (1 << 9)
        );
        assert_eq!(BLOCK_DRIVER_FORBIDDEN_FEATURES, 1 << 5);
        assert_eq!(BLOCK_DRIVER_DEVICE_RIGHTS, DEVICE_KNOWN_RIGHTS);
    }

    #[test]
    fn audit_initial_handles_and_spool_are_exact() {
        let handles = [
            (audit_process_self_handle(), HandleType::Process),
            (audit_boot_clock_handle(), HandleType::Clock),
            (audit_stream_handle(), HandleType::AuditStream),
        ];
        assert_eq!(handles.len(), AUDIT_INITIAL_HANDLE_COUNT);
        for (slot, (handle, expected_kind)) in handles.into_iter().enumerate() {
            let parts = handle.decode().unwrap();
            assert_eq!(parts.slot, slot as u32);
            assert_eq!(parts.generation, BOOT_INITIAL_HANDLE_GENERATION);
            assert_eq!(parts.kind, expected_kind);
        }
        assert_eq!(C3_AUDIT_ROOT_INDEX, 2);
        assert_eq!(AUDIT_SPOOL_BYTES, 1_343_488);
        assert_eq!(AUDIT_SPOOL_PAGES, 328);
        assert_ne!(audit_ready_contract_digest(), [0; 32]);
    }

    #[test]
    fn rng_driver_initial_handles_are_dense_exact_and_fresh() {
        let handles = [
            (rng_driver_process_self_handle(), HandleType::Process),
            (rng_driver_source_endpoint_handle(), HandleType::Endpoint),
            (rng_driver_boot_clock_handle(), HandleType::Clock),
            (rng_driver_device_handle(), HandleType::Device),
            (rng_driver_memory_endpoint_handle(), HandleType::Endpoint),
        ];
        assert_eq!(handles.len(), RNG_DRIVER_INITIAL_HANDLE_COUNT);
        for (slot, (handle, expected_kind)) in handles.into_iter().enumerate() {
            let parts = handle.decode().unwrap();
            assert_eq!(parts.slot, slot as u32);
            assert_eq!(parts.generation, BOOT_INITIAL_HANDLE_GENERATION);
            assert_eq!(parts.kind, expected_kind);
        }
        assert_eq!(C3_RNG_DRIVER_ROOT_INDEX, 4);
        assert_eq!(RNG_DRIVER_QUEUE_SIZE, 8);
        assert_eq!(RNG_DRIVER_DMA_PROFILE_KEY.raw(), 1);
        assert_eq!(RNG_DRIVER_DMA_PAGE_COUNT, 2);
        assert_eq!(RNG_DRIVER_REQUIRED_FEATURES, 1 << 32);
        assert_eq!(RNG_DRIVER_FORBIDDEN_FEATURES, 0);
        assert_eq!(RNG_DRIVER_DEVICE_RIGHTS, DEVICE_KNOWN_RIGHTS);
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn rng_ready_contract_binds_source_buffer_operation_budget() {
        let digest = rng_driver_ready_contract_digest();
        assert_ne!(digest, [0; 32]);
        assert_eq!(digest, rng_driver_ready_contract_digest());
        assert_ne!(
            digest,
            rng_driver_ready_contract_digest_with_source_operation_budget(
                ENTROPY_SOURCE_BULK_OPERATION_BUDGET + 1,
            )
        );
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn entropy_ready_contract_digest_is_stable_and_nonzero() {
        let first = entropy_ready_contract_digest();
        assert_ne!(first, [0; 32]);
        assert_eq!(first, entropy_ready_contract_digest());
        assert_ne!(
            first,
            entropy_ready_contract_digest_with_facts(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS,
                ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS - 1,
                ENTROPY_SOURCE_BUFFER_RIGHTS,
                ENTROPY_RANDOM_BUFFER_RIGHTS,
                BulkTerminalDisposition::ReturnOnAnyTerminal,
                BulkTerminalDisposition::NoBulk,
                BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke,
            )
        );
        assert_ne!(
            first,
            entropy_ready_contract_digest_with_facts(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS - 1,
                ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS,
                ENTROPY_SOURCE_BUFFER_RIGHTS,
                ENTROPY_RANDOM_BUFFER_RIGHTS,
                BulkTerminalDisposition::ReturnOnAnyTerminal,
                BulkTerminalDisposition::NoBulk,
                BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke,
            )
        );
        assert_ne!(
            first,
            entropy_ready_contract_digest_with_facts(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS,
                ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS,
                ENTROPY_SOURCE_BUFFER_RIGHTS,
                ENTROPY_RANDOM_BUFFER_RIGHTS,
                BulkTerminalDisposition::NoBulk,
                BulkTerminalDisposition::NoBulk,
                BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke,
            )
        );
        assert_ne!(
            first,
            entropy_ready_contract_digest_with_facts(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS,
                ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS,
                ENTROPY_SOURCE_BUFFER_RIGHTS,
                ENTROPY_RANDOM_BUFFER_RIGHTS,
                BulkTerminalDisposition::ReturnOnAnyTerminal,
                BulkTerminalDisposition::ReturnOnAnyTerminal,
                BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke,
            )
        );
        assert_ne!(
            first,
            entropy_ready_contract_digest_with_facts(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS,
                ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS,
                ENTROPY_SOURCE_BUFFER_RIGHTS,
                ENTROPY_RANDOM_BUFFER_RIGHTS,
                BulkTerminalDisposition::ReturnOnAnyTerminal,
                BulkTerminalDisposition::NoBulk,
                BulkTerminalDisposition::ReturnOnAnyTerminal,
            )
        );
        assert_ne!(
            first,
            entropy_ready_contract_digest_with_facts(
                crate::memory_service::MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
                C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS,
                ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS,
                ENTROPY_SOURCE_BUFFER_RIGHTS,
                ENTROPY_RANDOM_BUFFER_RIGHTS,
                BulkTerminalDisposition::ReturnOnAnyTerminal,
                BulkTerminalDisposition::NoBulk,
                BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke,
            )
        );
        assert_ne!(
            first,
            entropy_ready_contract_digest_with_facts(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS,
                ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS,
                BUFFER_RIGHT_READ,
                ENTROPY_RANDOM_BUFFER_RIGHTS,
                BulkTerminalDisposition::ReturnOnAnyTerminal,
                BulkTerminalDisposition::NoBulk,
                BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke,
            )
        );
        assert_ne!(
            first,
            entropy_ready_contract_digest_with_facts(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS,
                ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS,
                ENTROPY_SOURCE_BUFFER_RIGHTS,
                BUFFER_RIGHT_WRITE,
                BulkTerminalDisposition::ReturnOnAnyTerminal,
                BulkTerminalDisposition::NoBulk,
                BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke,
            )
        );
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn mm_ready_binds_the_same_closed_operation_table_as_its_consumers() {
        use crate::kernel_abi::OperationId;
        use crate::memory_service::mm_system_memory_operations_are_canonical;
        let expected: [&[OperationId]; 7] = [
            &[],
            &[],
            &[],
            &[OperationId(1), OperationId(3)],
            &[OperationId(1), OperationId(3)],
            &[OperationId(4)],
            &[OperationId(4)],
        ];
        assert_eq!(C3_MM_CLIENT_OPERATIONS, expected);
        assert_eq!(
            MM_READY_CONTRACT_DOMAIN,
            b"ScriptOS SYSTEM MM BootRegistry ReadyContract v5\0"
        );
        for operations in expected {
            assert!(mm_system_memory_operations_are_canonical(operations));
        }
        for operations in [
            &[OperationId(0)][..],
            &[OperationId(5)],
            &[OperationId(1), OperationId(1)],
            &[OperationId(3), OperationId(1)],
        ] {
            assert!(!mm_system_memory_operations_are_canonical(operations));
        }
        let original = mm_ready_contract_digest();
        for index in [0, 3, 5] {
            let mut changed = C3_MM_CLIENT_OPERATIONS;
            changed[index] = &[OperationId(2)];
            assert_ne!(original, mm_ready_contract_digest_with_operations(&changed));
        }
        let mut moved = C3_MM_CLIENT_OPERATIONS;
        moved.swap(3, 5);
        assert_ne!(original, mm_ready_contract_digest_with_operations(&moved));
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn raw_store_ready_policy_binds_exact_role_domain_and_operations() {
        use crate::kernel_abi::OperationId;
        use crate::raw_store::RawStoreDomainId;
        let binding = RawStoreBootDomainBinding {
            root_role_id: 91,
            domain: RawStoreDomainId::new(2).unwrap(),
            operations: &IDENTITY_RAW_READ_OPERATIONS,
        };
        let digest = |bindings: &[RawStoreBootDomainBinding]| {
            let mut hasher = blake3::Hasher::new();
            hash_raw_store_boot_domain_policy(&mut hasher, bindings);
            *hasher.finalize().as_bytes()
        };
        // Independent preimage: policy revision, binding count, role, domain, operation count,
        // then each original u32 OperationId; no pointer or Rust slice representation is hashed.
        let mut expected = blake3::Hasher::new();
        expected.update(&2u32.to_le_bytes());
        for word in [1u64, 91, 2, 3] {
            expected.update(&word.to_le_bytes());
        }
        for operation in [1u32, 2, 3] {
            expected.update(&operation.to_le_bytes());
        }
        let original = digest(&[binding]);
        assert_eq!(original, *expected.finalize().as_bytes());
        for changed in [
            RawStoreBootDomainBinding {
                root_role_id: 92,
                ..binding
            },
            RawStoreBootDomainBinding {
                domain: RawStoreDomainId::new(3).unwrap(),
                ..binding
            },
            RawStoreBootDomainBinding {
                operations: &[OperationId(1), OperationId(2), OperationId(4)],
                ..binding
            },
            RawStoreBootDomainBinding {
                operations: &RAW_STORE_SERVICE_OPERATIONS,
                ..binding
            },
        ] {
            assert_ne!(original, digest(&[changed]));
        }
        assert_ne!(original, digest(&[]));
    }

    #[test]
    fn raw_store_initial_handles_are_dense_exact_and_fresh() {
        let handles = [
            (raw_store_process_self_handle(), HandleType::Process),
            (raw_store_service_endpoint_handle(), HandleType::Endpoint),
            (raw_store_boot_clock_handle(), HandleType::Clock),
            (raw_store_block_endpoint_handle(), HandleType::Endpoint),
            (raw_store_memory_endpoint_handle(), HandleType::Endpoint),
        ];
        assert_eq!(handles.len(), RAW_STORE_INITIAL_HANDLE_COUNT);
        for (slot, (handle, expected_kind)) in handles.into_iter().enumerate() {
            let parts = handle.decode().unwrap();
            assert_eq!(parts.slot, slot as u32);
            assert_eq!(parts.generation, BOOT_INITIAL_HANDLE_GENERATION);
            assert_eq!(parts.kind, expected_kind);
        }
        assert_eq!(C3_RAW_STORE_ROOT_INDEX, 5);
        assert_eq!(C3_ENTROPY_ROOT_INDEX, 6);
        #[cfg(feature = "boot-handoff")]
        {
            assert!(raw_store_boot_domain_bindings_are_canonical(
                &C3_RAW_STORE_BOOT_DOMAIN_BINDINGS
            ));
            assert_eq!(RAW_STORE_BOOT_DOMAIN_POLICY_REVISION, 2);
            assert!(C3_RAW_STORE_BOOT_DOMAIN_BINDINGS.is_empty());
            assert_eq!(C3_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT, 0);
            assert_eq!(C3_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT, 0);
        }
        assert_eq!(RAW_STORE_BLOCK_READ_PROFILE_KEY.raw(), 1);
        assert_eq!(RAW_STORE_BLOCK_WRITE_PROFILE_KEY.raw(), 2);
        assert_eq!(RAW_STORE_BLOCK_BUFFER_PAGE_COUNT, 1);
        #[cfg(feature = "boot-handoff")]
        {
            assert_eq!(RAW_STORE_MOUNT_MAX_COMMITTED_CAPACITY_BYTES, 1 << 30);
            assert_eq!(RAW_STORE_MOUNT_MAX_SEGMENT_COUNT, 1023);
            assert_eq!(RAW_STORE_MOUNT_MAX_ALLOCATION_AUTHORING_PAGES, 26);
            assert_eq!(RAW_STORE_SEGMENT_PAGE_LEDGER_BYTES, 312);
            assert!(RAW_STORE_SEGMENT_PAGE_LEDGER_BYTES <= 512);
            assert_eq!(
                RAW_STORE_MOUNT_SEGMENT_LEDGER_BYTES,
                RAW_STORE_MOUNT_MAX_SEGMENT_COUNT * RAW_STORE_SEGMENT_PAGE_LEDGER_BYTES
            );
        }
    }
}
