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
    C3_BOOT_MEMORY_IMPORT_STREAM_REVISION, C4_BOOT_MEMORY_IMPORT_STREAM_REVISION,
};
use crate::boot_policy::{
    M1RawStoreRootBuildProfile, MachineBulkBufferMode, M1_NORMAL_ROOT_COUNT, M1_SYSTEM_ROOT_COUNT,
};
#[cfg(feature = "boot-handoff")]
use crate::invocation_policy::BulkTerminalDisposition;
#[cfg(feature = "boot-handoff")]
use crate::memory_service::{
    MmSystemMemoryOperations, C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
    C3_MM_SYSTEM_MEMORY_OPERATION_SET_ID, C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
    C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID, MM_SYSTEM_MEMORY_INTERFACE_ID,
    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
    MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS, MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS,
    MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS, MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT,
    MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS, MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
    MM_SYSTEM_MEMORY_OPERATION_BEGIN_SOURCE, MM_SYSTEM_MEMORY_OPERATION_WRITE_SOURCE,
    MM_SYSTEM_MEMORY_OPERATION_SEAL_SOURCE, MM_SYSTEM_MEMORY_OPERATION_QUERY_SOURCE,
    MM_SYSTEM_MEMORY_OPERATION_CANCEL_SOURCE,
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
    raw_store::RawStoreDomainId,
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
    raw_store_boot_domain_bindings_are_canonical, raw_store_boot_operation_mask,
    raw_store_provider_domains_are_canonical, RawStoreBootDomainBinding,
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
/// Eleven-root roster length. Live generation, PM child permits and MM Ready stay at seven
/// until the joint 5.6 profile; this constant only names the already-projected C4 count.
pub const C4_SYSTEM_ROOT_COUNT: u32 = 11;
pub const C3_PM_ROOT_INDEX: u32 = 0;
pub const C3_MM_ROOT_INDEX: u32 = 1;
pub const C3_AUDIT_ROOT_INDEX: u32 = 2;
pub const C3_BLOCK_DRIVER_ROOT_INDEX: u32 = 3;
pub const C3_RNG_DRIVER_ROOT_INDEX: u32 = 4;
pub const C3_RAW_STORE_ROOT_INDEX: u32 = 5;
pub const C3_ENTROPY_ROOT_INDEX: u32 = 6;

/// Current generation's MM client contract, indexed by the same imported root index. Both the
/// MM provider and the formal kernel adapter consume this table; neither keeps a role switch.
/// Empty entries authorize no operation. Live MM Ready uses this seven-root table.
/// [`C4_MM_CLIENT_OPERATIONS`] is the joint roster construction input; 5.6 generation
/// replaces this table atomically.
#[cfg(feature = "boot-handoff")]
pub const C3_MM_CLIENT_OPERATIONS: [MmSystemMemoryOperations; C3_SYSTEM_ROOT_COUNT as usize] = {
    let mut operations: [MmSystemMemoryOperations; C3_SYSTEM_ROOT_COUNT as usize] =
        [MmSystemMemoryOperations::EMPTY; C3_SYSTEM_ROOT_COUNT as usize];
    operations[C3_BLOCK_DRIVER_ROOT_INDEX as usize] = MmSystemMemoryOperations::new(&[
        MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
        MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
    ])
    .unwrap();
    operations[C3_RNG_DRIVER_ROOT_INDEX as usize] = operations[C3_BLOCK_DRIVER_ROOT_INDEX as usize];
    operations[C3_RAW_STORE_ROOT_INDEX as usize] =
        MmSystemMemoryOperations::new(&[MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW])
            .unwrap();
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

/// Both M1 Audit instances retain all original record slots plus one immutable batch-header page.
pub const M1_AUDIT_SPOOL_BYTES: u64 = AUDIT_SPOOL_BYTES + 4096;
pub const M1_AUDIT_RAW_CLIENT_SLOT: u32 = 3;
pub const M1_AUDIT_MEMORY_CLIENT_SLOT: u32 = 4;
pub const M1_AUDIT_INITIAL_HANDLE_COUNT: usize = 5;
pub const M1_AUDIT_GRANT_POLICY_REVISION: u32 = 2;
pub const M1_AUDIT_RAW_PROFILE_KEY: BulkBufferProfileKey = match BulkBufferProfileKey::new(1) {
    Some(key) => key,
    None => panic!("Audit's owner profile key is nonzero"),
};
/// Each immutable batch chunk fits the existing Raw maximum transfer. This owner mapping
/// remains separate from the spool and Raw's physical page/block buffers.
pub const M1_AUDIT_RAW_PAGE_COUNT: u32 = 16;
pub const M1_AUDIT_RAW_WINDOW_BYTES: usize =
    M1_AUDIT_RAW_PAGE_COUNT as usize * crate::raw_store::RAW_STORE_PAGE_BYTES;
const _: () =
    assert!(M1_AUDIT_RAW_WINDOW_BYTES == crate::raw_store::RAW_STORE_MAX_TRANSFER_BYTES as usize);
pub const M1_AUDIT_CALL_DEADLINE_TICKS: u64 = 100_000_000_000;
pub const M1_AUDIT_IDLE_TICKS: u64 = 1_000_000;
pub const M1_AUDIT_RAW_OPERATIONS: [crate::kernel_abi::OperationId; 10] = [
    crate::raw_store_service::RAW_STORE_OPERATION_DESCRIBE_SESSION,
    crate::raw_store_service::RAW_STORE_OPERATION_READ_OBJECT_RANGE,
    crate::raw_store_service::RAW_STORE_OPERATION_READ_REF,
    crate::raw_store_service::RAW_STORE_OPERATION_BEGIN_OBJECT_PUT,
    crate::raw_store_service::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK,
    crate::raw_store_service::RAW_STORE_OPERATION_COMMIT_OBJECT_PUT,
    crate::raw_store_service::RAW_STORE_OPERATION_ABORT_OBJECT_PUT,
    crate::raw_store_service::RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF,
    crate::raw_store_service::RAW_STORE_OPERATION_PROBE_READY,
    crate::raw_store_service::RAW_STORE_OPERATION_DESCRIBE_PHYSICAL_HEADROOM,
];
pub const M1_AUDIT_ENTRY_CONTRACT_ID: EntryContractId =
    match EntryContractId::new(*b"SOS.AUD.BOOT.v2!") {
        Some(value) => value,
        None => panic!("the SYSTEM Audit EntryContract is nonzero"),
    };

/// Only the approved local Audit v2 owner initializes its sink after collecting Ready.
/// This classification grants nothing; live lifecycle, endpoint and profile checks remain.
pub fn m1_audit_post_ready_sink_owner(
    root_index: u32,
    root_role_id: u64,
    entry_contract: EntryContractId,
) -> bool {
    root_index == C3_AUDIT_ROOT_INDEX
        && root_role_id == QEMU_VIRT_M1_ROOT_ROLE_IDS[C3_AUDIT_ROOT_INDEX as usize]
        && entry_contract == M1_AUDIT_ENTRY_CONTRACT_ID
}

pub const fn m1_audit_initial_handles() -> [RawHandle; M1_AUDIT_INITIAL_HANDLE_COUNT] {
    [
        audit_process_self_handle(),
        audit_boot_clock_handle(),
        audit_stream_handle(),
        match RawHandle::new(
            M1_AUDIT_RAW_CLIENT_SLOT,
            BOOT_INITIAL_HANDLE_GENERATION,
            HandleType::Endpoint,
        ) {
            Some(handle) => handle,
            None => panic!("Audit Raw endpoint slot"),
        },
        match RawHandle::new(
            M1_AUDIT_MEMORY_CLIENT_SLOT,
            BOOT_INITIAL_HANDLE_GENERATION,
            HandleType::Endpoint,
        ) {
            Some(handle) => handle,
            None => panic!("Audit MM endpoint slot"),
        },
    ]
}

#[cfg(all(feature = "boot-handoff", feature = "raw-store-format"))]
pub fn m1_audit_ready_contract_digest(
    profile: crate::boot_policy::M1RawStoreRootBuildProfile,
    system: bool,
) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(if system {
        b"ScriptOS M1 SYSTEM Audit collecting v3\0"
    } else {
        b"ScriptOS M1 NORMAL Audit collecting v3\0"
    });
    hash.update(&M1_AUDIT_ENTRY_CONTRACT_ID.bytes());
    let binding = profile
        .boot_binding(if system {
            crate::boot_policy::M1RawStoreCaller::SystemAudit
        } else {
            crate::boot_policy::M1RawStoreCaller::NormalAudit
        })
        .unwrap();
    hash.update(&profile.root_role_id().to_le_bytes());
    hash.update(&binding.root_role_id.to_le_bytes());
    hash.update(&binding.domain.raw().to_le_bytes());
    hash.update(&binding.operation_mask.to_le_bytes());
    for handle in m1_audit_initial_handles() {
        hash.update(&handle.raw().to_le_bytes());
    }
    hash.update(&M1_AUDIT_GRANT_POLICY_REVISION.to_le_bytes());
    hash.update(&crate::kernel_abi::PROCESS_KNOWN_RIGHTS.to_le_bytes());
    hash.update(&AUDIT_STREAM_RIGHTS.to_le_bytes());
    hash.update(&C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION.to_le_bytes());
    hash.update(
        &MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW
            .0
            .to_le_bytes(),
    );
    hash.update(&(M1_AUDIT_RAW_WINDOW_BYTES as u64).to_le_bytes());
    hash.update(&[MachineBulkBufferMode::WriteTransferred as u8]);
    hash.update(&M1_AUDIT_SPOOL_BYTES.to_le_bytes());
    hash.update(&AUDIT_SPOOL_RECORD_CAPACITY.to_le_bytes());
    hash.update(&(crate::audit_checkpoint::HEADER_BYTES as u64).to_le_bytes());
    hash.update(&(crate::audit_checkpoint::MAX_BYTES as u64).to_le_bytes());
    hash.update(&AUDIT_READY_STATE_COLLECTING.to_le_bytes());
    *hash.finalize().as_bytes()
}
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
// §422 emulation widening x100000 (user-authorized 2026-10-02).
pub const ENTROPY_SOURCE_BATCH_DEADLINE_TICKS: u64 = 100_000_000_000;
pub const ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS: u64 = u64::MAX / 2;
// §422 emulation widening x100000 (user-authorized 2026-10-02).
pub const ENTROPY_RANDOM_CALL_DEADLINE_TICKS: u64 = 250_000_000_000;
pub const ENTROPY_RANDOM_CPU_TICKS: u64 = 500_000;
// §422 emulation widening x100000 (user-authorized 2026-10-02).
pub const ENTROPY_FIRST_SEED_ATTEMPT_TICKS: u64 = 400_000_000_000;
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
const _: () = assert!(QEMU_VIRT_M1_ROOT_ROLE_IDS.len() == C4_SYSTEM_ROOT_COUNT as usize);
const _: () = assert!(C3_SYSTEM_ROOT_COUNT < C4_SYSTEM_ROOT_COUNT);
/// Initial Package journal capacity; a longer history is incomplete, never truncated.
pub const PACKAGE_MAX_HISTORY_RECORDS: u64 = 64;
pub const PACKAGE_ROOT_INDEX: usize = 7;
pub const IDENTITY_ROOT_INDEX: usize = 8;
pub const CREDENTIAL_ROOT_INDEX: usize = 9;
pub const ASSEMBLER_ROOT_INDEX: usize = 10;
const _: () = assert!(PACKAGE_ROOT_INDEX == C3_SYSTEM_ROOT_COUNT as usize);
const _: () = assert!(ASSEMBLER_ROOT_INDEX + 1 == C4_SYSTEM_ROOT_COUNT as usize);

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

/// Joint eleven-root MM client roster: the live C3 prefix, four bulk-window clients, and
/// Package's retained catalog heap and Assembler's temporary preparation heap. Construction
/// input only. Live MM Ready still hashes
/// [`C3_MM_CLIENT_OPERATIONS`]; [`c4_mm_ready_contract_digest`] hashes this table. 5.6
/// generation replaces the live Ready atomically.
#[cfg(feature = "boot-handoff")]
pub const C4_MM_CLIENT_OPERATIONS: [MmSystemMemoryOperations; C4_SYSTEM_ROOT_COUNT as usize] = {
    let mut operations: [MmSystemMemoryOperations; C4_SYSTEM_ROOT_COUNT as usize] =
        [MmSystemMemoryOperations::EMPTY; C4_SYSTEM_ROOT_COUNT as usize];
    let mut index = 0;
    while index < C3_SYSTEM_ROOT_COUNT as usize {
        operations[index] = C3_MM_CLIENT_OPERATIONS[index];
        index += 1;
    }
    operations[PACKAGE_ROOT_INDEX] = operations[C3_RAW_STORE_ROOT_INDEX as usize];
    operations[IDENTITY_ROOT_INDEX] = operations[PACKAGE_ROOT_INDEX];
    operations[CREDENTIAL_ROOT_INDEX] = operations[PACKAGE_ROOT_INDEX];
    operations[ASSEMBLER_ROOT_INDEX] = operations[PACKAGE_ROOT_INDEX];
    // Assign after the other bulk-only roots: copying Package's full set would grant them an
    // anonymous heap without an actual consumer or its independent admission proof.
    operations[PACKAGE_ROOT_INDEX] = MmSystemMemoryOperations::new(&[
        MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
        MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS,
        MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS,
        MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS,
        MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS,
    ])
    .unwrap();
    operations[ASSEMBLER_ROOT_INDEX] = operations[PACKAGE_ROOT_INDEX];
    operations[PACKAGE_ROOT_INDEX] = MmSystemMemoryOperations::new(&[
        MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
        MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS,
        MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS,
        MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS,
        MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS,
        MM_SYSTEM_MEMORY_OPERATION_BEGIN_SOURCE, MM_SYSTEM_MEMORY_OPERATION_WRITE_SOURCE,
        MM_SYSTEM_MEMORY_OPERATION_SEAL_SOURCE, MM_SYSTEM_MEMORY_OPERATION_QUERY_SOURCE,
        MM_SYSTEM_MEMORY_OPERATION_CANCEL_SOURCE,
    ]).unwrap();
    operations
};

/// One acyclic QEMU local-MM contract row. The role, operation subset and local client selector
/// travel together; an imported index must never select a different historical role.
#[cfg(feature = "boot-handoff")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct M1MmClientContract {
    pub root_role_id: u64,
    pub operations: MmSystemMemoryOperations,
    pub endpoint: Option<RawHandle>,
}

#[cfg(feature = "boot-handoff")]
const M1_MM_DEVICE_OPERATIONS: MmSystemMemoryOperations = MmSystemMemoryOperations::new(&[
    MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
])
.unwrap();
#[cfg(feature = "boot-handoff")]
const M1_MM_BULK_OPERATIONS: MmSystemMemoryOperations =
    MmSystemMemoryOperations::new(&[MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW])
        .unwrap();
/// Package retains its catalog heap; each assembler has a local preparation heap. These explicit
/// subsets do not grant device layout or DMA operations to either content consumer.
#[cfg(feature = "boot-handoff")]
const M1_MM_CONTENT_OPERATIONS: MmSystemMemoryOperations = MmSystemMemoryOperations::new(&[
    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
    MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS,
    MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS,
    MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS,
    MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS,
])
.unwrap();

#[cfg(feature = "boot-handoff")]
const M1_MM_PACKAGE_OPERATIONS: MmSystemMemoryOperations = MmSystemMemoryOperations::new(&[
    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
    MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS,
    MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS,
    MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS,
    MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS,
    MM_SYSTEM_MEMORY_OPERATION_BEGIN_SOURCE,
    MM_SYSTEM_MEMORY_OPERATION_WRITE_SOURCE,
    MM_SYSTEM_MEMORY_OPERATION_SEAL_SOURCE,
    MM_SYSTEM_MEMORY_OPERATION_QUERY_SOURCE,
    MM_SYSTEM_MEMORY_OPERATION_CANCEL_SOURCE,
]).unwrap();

#[cfg(feature = "boot-handoff")]
const M1_MM_ASSEMBLER_OPERATIONS: MmSystemMemoryOperations = MmSystemMemoryOperations::new(&[
    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS,
    MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS,MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS,MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS,
    crate::memory_service::MM_SYSTEM_MEMORY_OPERATION_ORDINARY_BEGIN,crate::memory_service::MM_SYSTEM_MEMORY_OPERATION_ORDINARY_QUERY,crate::memory_service::MM_SYSTEM_MEMORY_OPERATION_ORDINARY_CANCEL,
]).unwrap();

#[cfg(feature = "boot-handoff")]
pub const QEMU_M1_SYSTEM_MM_CLIENTS: [M1MmClientContract; M1_SYSTEM_ROOT_COUNT as usize] = [
    M1MmClientContract {
        root_role_id: QEMU_VIRT_M1_ROOT_ROLE_IDS[0],
        operations: MmSystemMemoryOperations::EMPTY,
        endpoint: None,
    },
    M1MmClientContract {
        root_role_id: QEMU_VIRT_M1_ROOT_ROLE_IDS[1],
        operations: MmSystemMemoryOperations::EMPTY,
        endpoint: None,
    },
    M1MmClientContract {
        root_role_id: QEMU_VIRT_M1_ROOT_ROLE_IDS[2],
        operations: M1_MM_BULK_OPERATIONS,
        endpoint: Some(m1_audit_initial_handles()[M1_AUDIT_MEMORY_CLIENT_SLOT as usize]),
    },
    M1MmClientContract {
        root_role_id: QEMU_VIRT_M1_ROOT_ROLE_IDS[3],
        operations: M1_MM_DEVICE_OPERATIONS,
        endpoint: Some(block_driver_memory_endpoint_handle()),
    },
    M1MmClientContract {
        root_role_id: QEMU_VIRT_M1_ROOT_ROLE_IDS[4],
        operations: M1_MM_DEVICE_OPERATIONS,
        endpoint: Some(rng_driver_memory_endpoint_handle()),
    },
    M1MmClientContract {
        root_role_id: QEMU_VIRT_M1_ROOT_ROLE_IDS[5],
        operations: M1_MM_BULK_OPERATIONS,
        endpoint: Some(raw_store_memory_endpoint_handle()),
    },
    M1MmClientContract {
        root_role_id: QEMU_VIRT_M1_ROOT_ROLE_IDS[6],
        operations: M1_MM_BULK_OPERATIONS,
        endpoint: Some(entropy_memory_client_handle()),
    },
    M1MmClientContract {
        root_role_id: QEMU_VIRT_M1_ROOT_ROLE_IDS[7],
        operations: M1_MM_PACKAGE_OPERATIONS,
        endpoint: Some(package_initial_handles()[PACKAGE_MEMORY_CLIENT_SLOT as usize]),
    },
    M1MmClientContract {
        root_role_id: QEMU_VIRT_M1_ROOT_ROLE_IDS[ASSEMBLER_ROOT_INDEX],
        operations: M1_MM_ASSEMBLER_OPERATIONS,
        endpoint: Some(assembler_initial_handles()[ASSEMBLER_MEMORY_CLIENT_SLOT as usize]),
    },
];
#[cfg(feature = "boot-handoff")]
pub const QEMU_M1_NORMAL_MM_CLIENTS: [M1MmClientContract; M1_NORMAL_ROOT_COUNT as usize] = [
    QEMU_M1_SYSTEM_MM_CLIENTS[0],
    QEMU_M1_SYSTEM_MM_CLIENTS[1],
    M1MmClientContract {
        root_role_id: QEMU_VIRT_M1_ROOT_ROLE_IDS[2],
        operations: M1_MM_BULK_OPERATIONS,
        endpoint: Some(m1_audit_initial_handles()[M1_AUDIT_MEMORY_CLIENT_SLOT as usize]),
    },
    M1MmClientContract {
        root_role_id: QEMU_VIRT_M1_ROOT_ROLE_IDS[ASSEMBLER_ROOT_INDEX],
        operations: M1_MM_ASSEMBLER_OPERATIONS,
        endpoint: Some(assembler_initial_handles()[ASSEMBLER_MEMORY_CLIENT_SLOT as usize]),
    },
];

#[cfg(feature = "boot-handoff")]
const fn m1_mm_operations<const N: usize>(
    clients: &[M1MmClientContract; N],
) -> [MmSystemMemoryOperations; N] {
    let mut operations = [MmSystemMemoryOperations::EMPTY; N];
    let mut index = 0;
    while index < N {
        operations[index] = clients[index].operations;
        index += 1;
    }
    operations
}
#[cfg(feature = "boot-handoff")]
const M1_SYSTEM_MM_OPERATIONS: [MmSystemMemoryOperations; M1_SYSTEM_ROOT_COUNT as usize] =
    m1_mm_operations(&QEMU_M1_SYSTEM_MM_CLIENTS);
#[cfg(feature = "boot-handoff")]
const M1_NORMAL_MM_OPERATIONS: [MmSystemMemoryOperations; M1_NORMAL_ROOT_COUNT as usize] =
    m1_mm_operations(&QEMU_M1_NORMAL_MM_CLIENTS);

/// Construction data only. The MM entry must first match the complete verified import roster;
/// the kernel must select the same rows through its approved local input before using a selector.
#[cfg(feature = "boot-handoff")]
pub const fn m1_mm_client_contract(system: bool) -> &'static [M1MmClientContract] {
    if system {
        &QEMU_M1_SYSTEM_MM_CLIENTS
    } else {
        &QEMU_M1_NORMAL_MM_CLIENTS
    }
}

#[cfg(feature = "boot-handoff")]
pub const fn m1_mm_client_operations(system: bool) -> &'static [MmSystemMemoryOperations] {
    if system {
        &M1_SYSTEM_MM_OPERATIONS
    } else {
        &M1_NORMAL_MM_OPERATIONS
    }
}

/// Direct StartAfter bits for the four new roots. Construction input only; producers publish
/// these masks into their offline profiles. Live C3 generation still expands the seven-root
/// machine profile and does not consume this table.
pub const PACKAGE_START_AFTER_MASK: u16 = 1u16 << C3_RAW_STORE_ROOT_INDEX;
pub const IDENTITY_START_AFTER_MASK: u16 = 1u16 << C3_RAW_STORE_ROOT_INDEX;
pub const CREDENTIAL_START_AFTER_MASK: u16 =
    (1u16 << C3_ENTROPY_ROOT_INDEX) | (1u16 << IDENTITY_ROOT_INDEX);
pub const ASSEMBLER_START_AFTER_MASK: u16 =
    (1u16 << PACKAGE_ROOT_INDEX) | (1u16 << C3_RAW_STORE_ROOT_INDEX);
/// M1's ordinary service grants require the local Audit and Entropy seeds as well.
pub const M1_SYSTEM_ASSEMBLER_START_AFTER_MASK: u16 = ASSEMBLER_START_AFTER_MASK
    | (1u16 << C3_AUDIT_ROOT_INDEX)
    | (1u16 << C3_ENTROPY_ROOT_INDEX);

/// Joint eleven-root StartAfter roster: live C3 prefix plus the four new-root masks.
/// Construction input only. Production flattened edges still come from the unique profile.
pub const C4_DIRECT_DEPENDENCY_MASKS: [u16; C4_SYSTEM_ROOT_COUNT as usize] = {
    let mut masks = [0u16; C4_SYSTEM_ROOT_COUNT as usize];
    masks[C3_MM_ROOT_INDEX as usize] = 1u16 << C3_PM_ROOT_INDEX;
    masks[C3_AUDIT_ROOT_INDEX as usize] = 1u16 << C3_MM_ROOT_INDEX;
    masks[C3_BLOCK_DRIVER_ROOT_INDEX as usize] = 1u16 << C3_AUDIT_ROOT_INDEX;
    masks[C3_RNG_DRIVER_ROOT_INDEX as usize] = 1u16 << C3_AUDIT_ROOT_INDEX;
    masks[C3_RAW_STORE_ROOT_INDEX as usize] = 1u16 << C3_BLOCK_DRIVER_ROOT_INDEX;
    masks[C3_ENTROPY_ROOT_INDEX as usize] = 1u16 << C3_RNG_DRIVER_ROOT_INDEX;
    masks[PACKAGE_ROOT_INDEX] = PACKAGE_START_AFTER_MASK;
    masks[IDENTITY_ROOT_INDEX] = IDENTITY_START_AFTER_MASK;
    masks[CREDENTIAL_ROOT_INDEX] = CREDENTIAL_START_AFTER_MASK;
    masks[ASSEMBLER_ROOT_INDEX] = ASSEMBLER_START_AFTER_MASK;
    masks
};

pub const C4_START_AFTER_EDGE_COUNT: usize = 12;
const _: () = assert!(start_after_masks_are_canonical(&C4_DIRECT_DEPENDENCY_MASKS));
const _: () =
    assert!(start_after_edge_count(&C4_DIRECT_DEPENDENCY_MASKS) == C4_START_AFTER_EDGE_COUNT);

/// Low-bit expansion of [`C4_DIRECT_DEPENDENCY_MASKS`]. Reconciliation value from the C4
/// projection; 5.6 generation still derives edges from the unique profile, not this array.
pub const C4_FLATTENED_START_AFTER: [u32; C4_START_AFTER_EDGE_COUNT] =
    flatten_start_after(&C4_DIRECT_DEPENDENCY_MASKS);
const _: () = {
    let expected = [0u32, 1, 2, 2, 3, 4, 5, 5, 6, 8, 5, 7];
    let mut index = 0;
    while index < C4_START_AFTER_EDGE_COUNT {
        if C4_FLATTENED_START_AFTER[index] != expected[index] {
            panic!("C4 flattened StartAfter drifted from the C4 projection");
        }
        index += 1;
    }
};

const fn start_after_masks_are_canonical(masks: &[u16]) -> bool {
    let mut index = 0;
    while index < masks.len() {
        if index >= 16 {
            return false;
        }
        let allowed = if index == 0 { 0 } else { (1u16 << index) - 1 };
        if masks[index] & !allowed != 0 {
            return false;
        }
        index += 1;
    }
    true
}

const fn start_after_edge_count(masks: &[u16]) -> usize {
    let mut count = 0;
    let mut index = 0;
    while index < masks.len() {
        let mut bit = 0u32;
        while bit < 16 {
            if masks[index] & (1u16 << bit) != 0 {
                count += 1;
            }
            bit += 1;
        }
        index += 1;
    }
    count
}

const fn flatten_start_after<const N: usize>(masks: &[u16]) -> [u32; N] {
    let mut edges = [0u32; N];
    let mut written = 0;
    let mut index = 0;
    while index < masks.len() {
        let mut bit = 0u32;
        while bit < 16 {
            if masks[index] & (1u16 << bit) != 0 {
                edges[written] = bit;
                written += 1;
            }
            bit += 1;
        }
        index += 1;
    }
    if written != N {
        panic!("flattened start-after length does not match the edge count");
    }
    edges
}

/// Four objects per root (plan/context/handles/image) plus the trailing kernel pair.
/// Construction input only. 5.6 generation still assigns indices from the unique profile.
pub const C4_OBJECTS_PER_ROOT: u32 = 4;
pub const C4_ROOT_OBJECT_COUNT: u32 = C4_OBJECTS_PER_ROOT * C4_SYSTEM_ROOT_COUNT;
pub const C4_KERNEL_PLAN_OBJECT_INDEX: u32 = C4_ROOT_OBJECT_COUNT;
pub const C4_KERNEL_IMAGE_OBJECT_INDEX: u32 = C4_ROOT_OBJECT_COUNT + 1;
pub const C4_TOTAL_OBJECT_COUNT: usize = (C4_KERNEL_IMAGE_OBJECT_INDEX + 1) as usize;
pub const C4_ROOT_PLAN_OBJECT_INDICES: [u32; C4_SYSTEM_ROOT_COUNT as usize] =
    c4_root_object_indices(0);
pub const C4_ROOT_CONTEXT_OBJECT_INDICES: [u32; C4_SYSTEM_ROOT_COUNT as usize] =
    c4_root_object_indices(1);
pub const C4_ROOT_HANDLE_OBJECT_INDICES: [u32; C4_SYSTEM_ROOT_COUNT as usize] =
    c4_root_object_indices(2);
pub const C4_ROOT_IMAGE_OBJECT_INDICES: [u32; C4_SYSTEM_ROOT_COUNT as usize] =
    c4_root_object_indices(3);

const fn c4_root_object_indices(offset: u32) -> [u32; C4_SYSTEM_ROOT_COUNT as usize] {
    let mut indices = [0u32; C4_SYSTEM_ROOT_COUNT as usize];
    let mut index = 0;
    while index < indices.len() {
        indices[index] = C4_OBJECTS_PER_ROOT * index as u32 + offset;
        index += 1;
    }
    indices
}

const fn c4_root_object_indices_match(
    actual: &[u32; C4_SYSTEM_ROOT_COUNT as usize],
    expected: [u32; C4_SYSTEM_ROOT_COUNT as usize],
) -> bool {
    let mut index = 0;
    while index < actual.len() {
        if actual[index] != expected[index] {
            return false;
        }
        index += 1;
    }
    true
}

const _: () = {
    assert!(C4_OBJECTS_PER_ROOT == 4);
    assert!(C4_ROOT_OBJECT_COUNT == 44);
    assert!(C4_KERNEL_PLAN_OBJECT_INDEX == 44);
    assert!(C4_KERNEL_IMAGE_OBJECT_INDEX == 45);
    assert!(C4_TOTAL_OBJECT_COUNT == 46);
    assert!(C4_SYSTEM_ROOT_COUNT as usize <= crate::boot_bundle::MAX_BOOT_ROOTS);
    assert!(C4_START_AFTER_EDGE_COUNT <= crate::boot_bundle::MAX_BOOT_DEPENDENCIES);
    assert!(C4_TOTAL_OBJECT_COUNT <= crate::boot_bundle::MAX_BOOT_OBJECTS);
    assert!(c4_root_object_indices_match(
        &C4_ROOT_PLAN_OBJECT_INDICES,
        [0, 4, 8, 12, 16, 20, 24, 28, 32, 36, 40]
    ));
    assert!(c4_root_object_indices_match(
        &C4_ROOT_CONTEXT_OBJECT_INDICES,
        [1, 5, 9, 13, 17, 21, 25, 29, 33, 37, 41]
    ));
    assert!(c4_root_object_indices_match(
        &C4_ROOT_HANDLE_OBJECT_INDICES,
        [2, 6, 10, 14, 18, 22, 26, 30, 34, 38, 42]
    ));
    assert!(c4_root_object_indices_match(
        &C4_ROOT_IMAGE_OBJECT_INDICES,
        [3, 7, 11, 15, 19, 23, 27, 31, 35, 39, 43]
    ));
};

/// Exclusive raw-store domains for the four new roots, paired with roster index and
/// role. This explicit binding is not a role-to-domain conversion. C3 Ready binds no
/// client domains; the compiled C4 runtime selects [`C4_RAW_STORE_BOOT_DOMAIN_BINDINGS`]
/// together with its operation subsets, staging capacity and matching Ready digest.
pub const PACKAGE_RAW_STORE_DOMAIN: RawStoreDomainId = match RawStoreDomainId::new(1) {
    Some(value) => value,
    None => panic!("the Package raw-store domain must be representable"),
};
pub const IDENTITY_RAW_STORE_DOMAIN: RawStoreDomainId = match RawStoreDomainId::new(2) {
    Some(value) => value,
    None => panic!("the Identity raw-store domain must be representable"),
};
pub const CREDENTIAL_RAW_STORE_DOMAIN: RawStoreDomainId = match RawStoreDomainId::new(3) {
    Some(value) => value,
    None => panic!("the Credential raw-store domain must be representable"),
};
pub const ASSEMBLER_RAW_STORE_DOMAIN: RawStoreDomainId = match RawStoreDomainId::new(4) {
    Some(value) => value,
    None => panic!("the assembler raw-store domain must be representable"),
};

pub const C4_RAW_STORE_CLIENT_COUNT: usize = 4;
pub const C4_RAW_STORE_CLIENT_ROOT_INDICES: [usize; C4_RAW_STORE_CLIENT_COUNT] = [
    PACKAGE_ROOT_INDEX,
    IDENTITY_ROOT_INDEX,
    CREDENTIAL_ROOT_INDEX,
    ASSEMBLER_ROOT_INDEX,
];
pub const C4_RAW_STORE_CLIENT_ROLE_IDS: [u64; C4_RAW_STORE_CLIENT_COUNT] = [
    QEMU_VIRT_M1_ROOT_ROLE_IDS[PACKAGE_ROOT_INDEX],
    QEMU_VIRT_M1_ROOT_ROLE_IDS[IDENTITY_ROOT_INDEX],
    QEMU_VIRT_M1_ROOT_ROLE_IDS[CREDENTIAL_ROOT_INDEX],
    QEMU_VIRT_M1_ROOT_ROLE_IDS[ASSEMBLER_ROOT_INDEX],
];
pub const C4_RAW_STORE_CLIENT_DOMAINS: [RawStoreDomainId; C4_RAW_STORE_CLIENT_COUNT] = [
    PACKAGE_RAW_STORE_DOMAIN,
    IDENTITY_RAW_STORE_DOMAIN,
    CREDENTIAL_RAW_STORE_DOMAIN,
    ASSEMBLER_RAW_STORE_DOMAIN,
];
const _: () = {
    assert!(PACKAGE_RAW_STORE_DOMAIN.raw() == 1);
    assert!(IDENTITY_RAW_STORE_DOMAIN.raw() == 2);
    assert!(CREDENTIAL_RAW_STORE_DOMAIN.raw() == 3);
    assert!(ASSEMBLER_RAW_STORE_DOMAIN.raw() == 4);
    assert!(C4_RAW_STORE_CLIENT_COUNT == 4);
    assert!(C4_RAW_STORE_CLIENT_COUNT == (C4_SYSTEM_ROOT_COUNT - C3_SYSTEM_ROOT_COUNT) as usize);
    let expected_roles = [8u64, 9, 10, 11];
    let mut index = 0;
    while index < C4_RAW_STORE_CLIENT_COUNT {
        if C4_RAW_STORE_CLIENT_ROOT_INDICES[index] != C3_SYSTEM_ROOT_COUNT as usize + index {
            panic!("C4 raw-store clients must follow the four new-root roster order");
        }
        if C4_RAW_STORE_CLIENT_ROLE_IDS[index] != expected_roles[index] {
            panic!("C4 raw-store client roles drifted from the C4 projection");
        }
        if C4_RAW_STORE_CLIENT_ROLE_IDS[index]
            != QEMU_VIRT_M1_ROOT_ROLE_IDS[C4_RAW_STORE_CLIENT_ROOT_INDICES[index]]
        {
            panic!("C4 raw-store client roles must follow the paired root indices");
        }
        let mut prior = 0;
        while prior < index {
            if C4_RAW_STORE_CLIENT_DOMAINS[prior].raw() == C4_RAW_STORE_CLIENT_DOMAINS[index].raw()
                || C4_RAW_STORE_CLIENT_ROOT_INDICES[prior]
                    == C4_RAW_STORE_CLIENT_ROOT_INDICES[index]
                || C4_RAW_STORE_CLIENT_ROLE_IDS[prior] == C4_RAW_STORE_CLIENT_ROLE_IDS[index]
            {
                panic!("C4 raw-store client pairings must be exclusive");
            }
            prior += 1;
        }
        index += 1;
    }
};

#[cfg(feature = "boot-handoff")]
pub const RAW_STORE_BOOT_DOMAIN_POLICY_REVISION: u32 = 2;
/// C3 has no persistent-store clients. The first client domains enter atomically with the four
/// C4 roots that consume them; predeclaring those domains here would bind nonexistent roles.
#[cfg(feature = "boot-handoff")]
pub const C3_RAW_STORE_BOOT_DOMAIN_BINDINGS: [RawStoreBootDomainBinding; 0] = [];
#[cfg(feature = "boot-handoff")]
pub const C3_RAW_STORE_PROVIDER_DOMAINS: [RawStoreDomainId; 0] = [];

/// Exact provider-private ObjectPut staging shape for the C3 raw-store root package.
/// C3 has no ObjectPut stream owner, so it also carries no provider-private staging pages.
#[cfg(feature = "boot-handoff")]
pub const C3_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT: usize = 0;
#[cfg(feature = "boot-handoff")]
pub const C3_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT: u32 =
    (C3_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT * RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT)
        as u32;

/// Four exclusive domains and four staging slots are selected together by the compiled C4
/// runtime and producer. Operations follow each root's business contract: Package, Identity
/// and Credential use the three reads; assembler uses the decided domain-4 subset without
/// ReleaseObject. `raw_store_ready_contract_digest` hashes the C3 tables independently;
/// [`c4_raw_store_ready_contract_digest`] hashes this C4 policy.
#[cfg(feature = "boot-handoff")]
pub const C4_RAW_STORE_BOOT_DOMAIN_BINDINGS: [RawStoreBootDomainBinding; 4] = [
    RawStoreBootDomainBinding {
        root_role_id: QEMU_VIRT_M1_ROOT_ROLE_IDS[PACKAGE_ROOT_INDEX],
        domain: PACKAGE_RAW_STORE_DOMAIN,
        operation_mask: raw_store_boot_operation_mask(&PACKAGE_RAW_READ_OPERATIONS).unwrap(),
    },
    RawStoreBootDomainBinding {
        root_role_id: QEMU_VIRT_M1_ROOT_ROLE_IDS[IDENTITY_ROOT_INDEX],
        domain: IDENTITY_RAW_STORE_DOMAIN,
        operation_mask: raw_store_boot_operation_mask(&IDENTITY_RAW_READ_OPERATIONS).unwrap(),
    },
    RawStoreBootDomainBinding {
        root_role_id: QEMU_VIRT_M1_ROOT_ROLE_IDS[CREDENTIAL_ROOT_INDEX],
        domain: CREDENTIAL_RAW_STORE_DOMAIN,
        operation_mask: raw_store_boot_operation_mask(&CREDENTIAL_RAW_READ_OPERATIONS).unwrap(),
    },
    RawStoreBootDomainBinding {
        root_role_id: QEMU_VIRT_M1_ROOT_ROLE_IDS[ASSEMBLER_ROOT_INDEX],
        domain: ASSEMBLER_RAW_STORE_DOMAIN,
        operation_mask: raw_store_boot_operation_mask(&ASSEMBLER_RAW_OPERATIONS).unwrap(),
    },
];
#[cfg(feature = "boot-handoff")]
pub const C4_RAW_STORE_PROVIDER_DOMAINS: [RawStoreDomainId;
    C4_RAW_STORE_BOOT_DOMAIN_BINDINGS.len()] =
    sort_c4_raw_store_provider_domains(C4_RAW_STORE_BOOT_DOMAIN_BINDINGS);

#[cfg(feature = "boot-handoff")]
const fn sort_c4_raw_store_provider_domains(
    bindings: [RawStoreBootDomainBinding; C4_RAW_STORE_CLIENT_COUNT],
) -> [RawStoreDomainId; C4_RAW_STORE_CLIENT_COUNT] {
    let mut domains = [bindings[0].domain; C4_RAW_STORE_CLIENT_COUNT];
    let mut index = 0;
    while index < C4_RAW_STORE_CLIENT_COUNT {
        domains[index] = bindings[index].domain;
        index += 1;
    }
    index = 1;
    while index < C4_RAW_STORE_CLIENT_COUNT {
        let value = domains[index];
        let mut insert = index;
        while insert > 0 && domains[insert - 1].raw() > value.raw() {
            domains[insert] = domains[insert - 1];
            insert -= 1;
        }
        domains[insert] = value;
        index += 1;
    }
    domains
}
#[cfg(feature = "boot-handoff")]
pub const C4_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT: usize = C4_RAW_STORE_CLIENT_COUNT;
#[cfg(feature = "boot-handoff")]
pub const C4_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT: u32 =
    (C4_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT * RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT)
        as u32;

#[cfg(feature = "boot-handoff")]
const _: () = assert!(
    C3_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT
        <= crate::raw_store_service::RAW_STORE_PROVIDER_MAX_DOMAINS
        && C3_RAW_STORE_BOOT_DOMAIN_BINDINGS.len() <= C3_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT
        && C3_RAW_STORE_PROVIDER_DOMAINS.len() == C3_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT
        && raw_store_provider_domains_are_canonical(&C3_RAW_STORE_PROVIDER_DOMAINS)
        && C3_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT as usize
            == C3_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT
                * RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT
        && raw_store_boot_domain_bindings_are_canonical(&C4_RAW_STORE_BOOT_DOMAIN_BINDINGS)
        && C4_RAW_STORE_BOOT_DOMAIN_BINDINGS.len() == C4_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT
        && C4_RAW_STORE_PROVIDER_DOMAINS.len() == C4_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT
        && raw_store_provider_domains_are_canonical(&C4_RAW_STORE_PROVIDER_DOMAINS)
        && C4_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT
            <= crate::raw_store_service::RAW_STORE_PROVIDER_MAX_DOMAINS
        && C4_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT as usize
            == C4_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT
                * RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT
        && C4_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT == 256
);

pub const PM_ENTRY_CONTRACT_ID: EntryContractId = match EntryContractId::new(*b"SOS.PM.BOOT.v1!!") {
    Some(value) => value,
    None => panic!("the PM EntryContract identifier must be non-zero"),
};

pub const MM_ENTRY_CONTRACT_ID: EntryContractId = match EntryContractId::new(*b"SOS.MM.BOOT.v5!!") {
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
// §422 emulation widening x100000 (user-authorized 2026-10-02).
pub const IDENTITY_RECEIVE_WINDOW_TICKS: u64 = 100_000_000_000;
pub const IDENTITY_CALL_DEADLINE_TICKS: u64 = 250_000_000_000;
pub const IDENTITY_CPU_TICKS: u64 = 500_000;
// §422 emulation widening x100000 (user-authorized 2026-10-02).
pub const IDENTITY_RAW_REQUEST_WINDOW_TICKS: u64 = 100_000_000_000;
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
// §422 emulation widening x100000 (user-authorized 2026-10-02).
pub const CREDENTIAL_CALL_DEADLINE_TICKS: u64 = 100_000_000_000;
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
            C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
            C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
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
pub const IDENTITY_INVOCATION_RULES: [crate::invocation_policy::InvocationPolicyRuleProfile; 8] = [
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
    identity_creation_rule(crate::identity_service::PREPARE_FIRST, 6, 2),
    identity_creation_rule(crate::identity_service::COMMIT_FIRST, 7, 1),
    identity_creation_rule(crate::identity_service::RESOLVE_OPERATION, 5, 1),
    identity_invocation_rule(crate::identity_service::RESOLVE_FOR_AUTHENTICATION, 2,
        crate::identity_service::MAX_OBSERVATION_BYTES as u64),
    crate::identity_admission::rule(crate::identity_admission::EVALUATE,6),
    crate::identity_admission::rule(crate::identity_admission::CONSUME,4),
];
const fn identity_creation_rule(operation: crate::kernel_abi::OperationId, words: u8, budget: u64)
    -> crate::invocation_policy::InvocationPolicyRuleProfile {
    let mut rule = identity_invocation_rule(operation, words, crate::identity_service::MAX_OBSERVATION_BYTES as u64);
    rule.attachments[0] = crate::invocation_policy::InvocationAttachmentPolicyProfile::new(
        HandleType::Buffer, crate::invocation_policy::InvocationTransferModeSet::BORROW,
        BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE, budget, 0);
    rule
}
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
        1,
        0,
    );
    // MM reserves the bulk pages before invocation; the call allocates no new resident page.
    let budget = InvocationBudgetProfile::new(IDENTITY_CPU_TICKS, 0, bytes, 1);
    InvocationPolicyRuleProfile {
        ordinary_phase: 0,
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
            per_origin_budget_limit: InvocationBudgetProfile::new(
                IDENTITY_CPU_TICKS, 0, crate::identity_service::MAX_OBSERVATION_BYTES as u64, 1),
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
            C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
            C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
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

/// C4 Package Store recovery plus the sealed DescribeCatalog provider Endpoint.
/// Native reads the StartupData Package selector, recovers the journal, binds the catalog
/// object against independent revision Refs, then Ready and Serves.
pub const PACKAGE_ENTRY_CONTRACT_ID: EntryContractId =
    match EntryContractId::new(*b"SOS.PKG.BOOT.v1!") {
        Some(value) => value,
        None => panic!("the Package EntryContract identifier must be non-zero"),
    };
pub const PACKAGE_PROCESS_SELF_SLOT: u32 = 0;
pub const PACKAGE_PROVIDER_SLOT: u32 = 1;
pub const PACKAGE_CLOCK_SLOT: u32 = 2;
pub const PACKAGE_RAW_CLIENT_SLOT: u32 = 3;
pub const PACKAGE_MEMORY_CLIENT_SLOT: u32 = 4;
pub const PACKAGE_INITIAL_HANDLE_COUNT: usize = 5;
/// Virtual arena reserved by the sole Package NativeHeap; Commit remains demand driven.
pub const PACKAGE_HEAP_ARENA_BYTES: usize = 2 * 1024 * 1024;
/// The full immutable input corpus and checker coexist in these two original owners.
/// Page/operation budgets of other services remain separately selected.
pub const ASSEMBLER_HEAP_ARENA_BYTES: usize = 4 * 1024 * 1024;
pub const MM_BOOT_WIRED_HEAP_BYTES: usize = 4 * 1024 * 1024;
pub const PACKAGE_GRANT_POLICY_REVISION: u32 = 6;
pub const PACKAGE_PROCESS_SELF_RIGHTS: u64 =
    PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER | PROCESS_RIGHT_DESCRIBE_BOOT_CONTEXT;
pub const PACKAGE_PROVIDER_RIGHTS: u64 = ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE;
pub const PACKAGE_CLOCK_RIGHTS: u64 = crate::kernel_abi::CLOCK_RIGHT_READ_NOW;
pub const PACKAGE_CLIENT_RIGHTS: u64 = ENDPOINT_RIGHT_INVOKE;
pub const PACKAGE_QUEUE_UNITS: u32 = 1;
// §422 emulation widening x100000 (user-authorized 2026-10-02).
pub const PACKAGE_RECEIVE_WINDOW_TICKS: u64 = 100_000_000_000;
pub const PACKAGE_CALL_DEADLINE_TICKS: u64 = 100_000_000_000;
pub const PACKAGE_CPU_TICKS: u64 = 500_000;
pub const PACKAGE_IDLE_SLEEP_TICKS: u64 = 1_000_000;
// §422 emulation widening x100000 (user-authorized 2026-10-02).
pub const PACKAGE_RAW_REQUEST_WINDOW_TICKS: u64 = 100_000_000_000;
// One complete Raw transfer fits the resident owner window. Raw still verifies the entire
// backing object for every range; splitting one 64 KiB verifier read into physical-page
// requests would repeat that verification sixteen times.
pub const PACKAGE_RAW_READ_PAGE_COUNT: u32 = 16;
pub const PACKAGE_RAW_READ_WINDOW_BYTES: usize =
    PACKAGE_RAW_READ_PAGE_COUNT as usize * crate::raw_store::RAW_STORE_PAGE_BYTES;
const _: () = assert!(
    PACKAGE_RAW_READ_WINDOW_BYTES == crate::raw_store::RAW_STORE_MAX_TRANSFER_BYTES as usize
);
pub const PACKAGE_RAW_READ_PROFILE_KEY: BulkBufferProfileKey = match BulkBufferProfileKey::new(1) {
    Some(value) => value,
    None => panic!("the Package raw-read profile key must be non-zero"),
};
/// Distinct owner storage for Package's immutable whole-object construction requests to MM.
pub const PACKAGE_SOURCE_PAGE_COUNT: u32 = 16;
pub const PACKAGE_SOURCE_WINDOW_BYTES: usize = PACKAGE_SOURCE_PAGE_COUNT as usize * 4096;
pub const PACKAGE_SOURCE_PROFILE_KEY: BulkBufferProfileKey = match BulkBufferProfileKey::new(2) {
    Some(value) => value,
    None => panic!("the Package MM source profile key must be non-zero"),
};
pub const PACKAGE_BULK_OPERATION_BUDGET: u64 = 1;
pub const PACKAGE_RAW_READ_DEADLINE_WINDOW_TICKS: u64 = u64::MAX / 2;
pub const PACKAGE_RAW_READ_OPERATIONS: [crate::kernel_abi::OperationId; 3] = [
    crate::raw_store_service::RAW_STORE_OPERATION_DESCRIBE_SESSION,
    crate::raw_store_service::RAW_STORE_OPERATION_READ_OBJECT_RANGE,
    crate::raw_store_service::RAW_STORE_OPERATION_READ_REF,
];
/// Machine-approved per-query validation limits, independent of request and record bytes.
/// The record maximum and output window do not bound mapped payload or validation work.
pub const PACKAGE_CONTENT_QUERY_MAX_CLOSURE_BYTES: u64 = 1024 * 1024;
pub const PACKAGE_CONTENT_QUERY_MAX_PROVENANCE_BYTES: u64 = 64 * 1024;
/// Maximum actual Raw Endpoint Start attempts for one content query. The Raw provider
/// accounts for its own nested Block work; this is not an audit-window reservation.
pub const PACKAGE_CONTENT_QUERY_MAX_STORAGE_INVOCATIONS: u32 = 2048;
pub const PACKAGE_READY_CONTRACT_DOMAIN: &[u8] = b"ScriptOS Package Recovery ReadyContract v10\0";
pub const M1_PACKAGE_READY_CONTRACT_DOMAIN: &[u8] =
    b"ScriptOS Package Recovery ReadyContract v12\0";

pub const fn package_initial_handles() -> [RawHandle; PACKAGE_INITIAL_HANDLE_COUNT] {
    let kinds = [
        HandleType::Process,
        HandleType::Endpoint,
        HandleType::Clock,
        HandleType::Endpoint,
        HandleType::Endpoint,
    ];
    let mut handles = [RawHandle::INVALID; PACKAGE_INITIAL_HANDLE_COUNT];
    let mut index = 0;
    while index < handles.len() {
        handles[index] =
            match RawHandle::new(index as u32, BOOT_INITIAL_HANDLE_GENERATION, kinds[index]) {
                Some(handle) => handle,
                None => panic!("the Package initial handles must be representable"),
            };
        index += 1;
    }
    handles
}

/// The single machine projection must consume this complete rule set; it still owns policy and
/// trampoline IDs, exact Endpoint references and cross-root grants.
pub const PACKAGE_INVOCATION_RULES: [crate::invocation_policy::InvocationPolicyRuleProfile; 6] = [
    package_invocation_rule(
        crate::package_catalog_service::DESCRIBE_CATALOG,
        1,
        crate::package_catalog_service::WINDOW_BYTES as u64,
    ),
    package_invocation_rule(
        crate::package_catalog_service::READ_CATALOG_RANGE,
        3,
        crate::package_catalog_service::WINDOW_BYTES as u64,
    ),
    package_invocation_rule(
        crate::package_catalog_service::READ_RECORD_RANGE,
        7,
        crate::package_catalog_service::WINDOW_BYTES as u64,
    ),
    package_invocation_rule(
        crate::package_catalog_service::READ_CONTENT_RANGE,
        8,
        crate::package_catalog_service::WINDOW_BYTES as u64,
    ),
    package_invocation_rule(
        crate::package_catalog_service::READ_PROVENANCE_RANGE,
        7,
        crate::package_catalog_service::WINDOW_BYTES as u64,
    ),
    crate::invocation_policy::InvocationPolicyRuleProfile {
        ordinary_phase: 0,
            operation: crate::package_catalog_service::ACQUIRE_SOURCE,
        mode: crate::kernel_abi::InvokeMode::Start,
        call_kind: crate::invocation_policy::InvocationCallKind::Own,
        minimum_inline_words: 0,
        maximum_inline_words: 0,
        minimum_descriptor_words: 5,
        maximum_descriptor_words: 5,
        attachment_count: 0,
        attachments: crate::invocation_policy::InvocationPolicyRuleProfile::empty_attachments(),
        decision: crate::invocation_policy::InvocationPolicyDecisionProfile {
            operation_units: 1,
            maximum_call_ticks: PACKAGE_CALL_DEADLINE_TICKS,
            reservation: crate::invocation_policy::InvocationBudgetProfile::new(PACKAGE_CPU_TICKS, 0, 0, 1),
            per_origin_outstanding_limit: 1,
            per_origin_budget_limit: crate::invocation_policy::InvocationBudgetProfile::new(PACKAGE_CPU_TICKS, 0, 0, 1),
            maximum_delegation_depth: 0,
            bulk_terminal_disposition: crate::invocation_policy::BulkTerminalDisposition::NoBulk,
        },
    },
];
const fn package_invocation_rule(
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
        1,
        0,
    );
    // MM reserves the bulk pages before invocation; the call allocates no new resident page.
    let budget = InvocationBudgetProfile::new(PACKAGE_CPU_TICKS, 0, bytes, 1);
    InvocationPolicyRuleProfile {
        ordinary_phase: 0,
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
            maximum_call_ticks: PACKAGE_CALL_DEADLINE_TICKS,
            reservation: budget,
            per_origin_outstanding_limit: 1,
            per_origin_budget_limit: budget,
            maximum_delegation_depth: 0,
            bulk_terminal_disposition: BulkTerminalDisposition::ReturnOnAnyTerminal,
        },
    }
}

#[cfg(feature = "boot-handoff")]
pub fn package_ready_contract_digest() -> [u8; 32] {
    package_ready_contract_digest_with(
        PACKAGE_READY_CONTRACT_DOMAIN,
        QEMU_VIRT_M1_ROOT_ROLE_IDS[PACKAGE_ROOT_INDEX],
        QEMU_VIRT_M1_ROOT_ROLE_IDS[ASSEMBLER_ROOT_INDEX],
    )
}

/// SYSTEM Package consumes the same pre-ELF RawStore profile as its provider. Only the
/// Package/Assembler roles, the NORMAL catalog peer and Package's RawStore binding enter Ready.
#[cfg(feature = "boot-handoff")]
pub fn m1_package_ready_contract_digest(profile: M1RawStoreRootBuildProfile) -> [u8; 32] {
    use crate::boot_policy::M1RawStoreCaller;
    let package = profile
        .boot_binding(M1RawStoreCaller::SystemPackage)
        .unwrap();
    let assembler = profile
        .boot_binding(M1RawStoreCaller::SystemAssembler)
        .unwrap();
    let common = package_ready_contract_digest_with(
        M1_PACKAGE_READY_CONTRACT_DOMAIN,
        package.root_role_id,
        assembler.root_role_id,
    );
    let mut h = blake3::Hasher::new();
    h.update(M1_PACKAGE_READY_CONTRACT_DOMAIN);
    h.update(&common);
    h.update(&profile.root_role_id().to_le_bytes());
    h.update(&profile.normal_workspace_id().to_le_bytes());
    h.update(&profile.normal_assembler_role_id().to_le_bytes());
    h.update(&package.domain.raw().to_le_bytes());
    h.update(&package.operation_mask.to_le_bytes());
    *h.finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
fn package_ready_contract_digest_with(
    domain: &[u8],
    package_role: u64,
    assembler_role: u64,
) -> [u8; 32] {
    use crate::invocation_policy::{
        encode_invocation_policy_rule, invocation_policy_rules_are_canonical,
    };
    use crate::{package_catalog_service as catalog, raw_store_service as raw};
    let mut h = blake3::Hasher::new();
    h.update(domain);
    h.update(&PACKAGE_ENTRY_CONTRACT_ID.bytes());
    h.update(&PACKAGE_GRANT_POLICY_REVISION.to_le_bytes());
    for role in [package_role, assembler_role] {
        h.update(&role.to_le_bytes());
    }
    for handle in package_initial_handles() {
        h.update(&handle.raw().to_le_bytes());
    }
    for value in [
        PACKAGE_PROCESS_SELF_RIGHTS,
        PACKAGE_PROVIDER_RIGHTS,
        PACKAGE_CLOCK_RIGHTS,
        PACKAGE_CLIENT_RIGHTS,
        PACKAGE_CLIENT_RIGHTS,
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
        MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS,
        MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS,
        MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS,
        MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS,
        MM_SYSTEM_MEMORY_OPERATION_BEGIN_SOURCE,
        MM_SYSTEM_MEMORY_OPERATION_WRITE_SOURCE,
        MM_SYSTEM_MEMORY_OPERATION_SEAL_SOURCE,
        MM_SYSTEM_MEMORY_OPERATION_QUERY_SOURCE,
        MM_SYSTEM_MEMORY_OPERATION_CANCEL_SOURCE,
    ] {
        h.update(&op.0.to_le_bytes());
    }
    h.update(&(PACKAGE_RAW_READ_OPERATIONS.len() as u32).to_le_bytes());
    for op in PACKAGE_RAW_READ_OPERATIONS {
        h.update(&op.0.to_le_bytes());
    }
    assert!(invocation_policy_rules_are_canonical(
        &PACKAGE_INVOCATION_RULES
    ));
    h.update(&(PACKAGE_INVOCATION_RULES.len() as u32).to_le_bytes());
    for rule in PACKAGE_INVOCATION_RULES {
        h.update(&encode_invocation_policy_rule(rule).expect("canonical Package rule"));
    }
    h.update(&PACKAGE_QUEUE_UNITS.to_le_bytes());
    h.update(&PACKAGE_RECEIVE_WINDOW_TICKS.to_le_bytes());
    h.update(&PACKAGE_RAW_REQUEST_WINDOW_TICKS.to_le_bytes());
    h.update(&PACKAGE_IDLE_SLEEP_TICKS.to_le_bytes());
    h.update(&C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS.to_le_bytes());
    h.update(&PACKAGE_MAX_HISTORY_RECORDS.to_le_bytes());
    h.update(&PACKAGE_CONTENT_QUERY_MAX_CLOSURE_BYTES.to_le_bytes());
    h.update(&PACKAGE_CONTENT_QUERY_MAX_PROVENANCE_BYTES.to_le_bytes());
    h.update(&PACKAGE_CONTENT_QUERY_MAX_STORAGE_INVOCATIONS.to_le_bytes());
    h.update(&(catalog::OBSERVATION_HEADER_BYTES as u64).to_le_bytes());
    h.update(&(catalog::MAX_OBSERVATION_BYTES as u64).to_le_bytes());
    h.update(&(crate::bootstrap_catalog::MAX_BYTES as u64).to_le_bytes());
    h.update(&raw::RAW_STORE_SERVICE_REPLY_SCHEMA_REVISION.to_le_bytes());
    h.update(&(raw::RAW_STORE_SESSION_OBSERVATION_BYTES as u64).to_le_bytes());
    h.update(&(raw::RAW_STORE_REF_OBSERVATION_BYTES as u64).to_le_bytes());
    h.update(&(crate::package_publication::BYTES as u64).to_le_bytes());
    h.update(crate::package_publication::HEAD_REF_DOMAIN);
    h.update(&PACKAGE_RAW_READ_PROFILE_KEY.raw().to_le_bytes());
    h.update(&PACKAGE_RAW_CLIENT_SLOT.to_le_bytes());
    h.update(&PACKAGE_RAW_READ_PAGE_COUNT.to_le_bytes());
    h.update(&[
        MachineBulkBufferMode::WriteTransferred as u8,
        crate::MemorySecurityClass::Ordinary as u8,
    ]);
    h.update(&PACKAGE_BULK_OPERATION_BUDGET.to_le_bytes());
    h.update(&PACKAGE_RAW_READ_DEADLINE_WINDOW_TICKS.to_le_bytes());
    h.update(&(BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE).to_le_bytes());
    h.update(&[BulkTerminalDisposition::ReturnOnAnyTerminal as u8]);
    h.update(&PACKAGE_SOURCE_PROFILE_KEY.raw().to_le_bytes());
    h.update(&PACKAGE_MEMORY_CLIENT_SLOT.to_le_bytes());
    h.update(&PACKAGE_SOURCE_PAGE_COUNT.to_le_bytes());
    h.update(&[
        MachineBulkBufferMode::ReadBorrowed as u8,
        crate::MemorySecurityClass::Ordinary as u8,
    ]);
    h.update(&PACKAGE_BULK_OPERATION_BUDGET.to_le_bytes());
    h.update(&PACKAGE_RAW_READ_DEADLINE_WINDOW_TICKS.to_le_bytes());
    h.update(&BUFFER_RIGHT_READ.to_le_bytes());
    h.update(&[BulkTerminalDisposition::ReturnOnAnyTerminal as u8]);
    *h.finalize().as_bytes()
}

/// Assembler bootstrap owns no provider Endpoint. Its sealed clients are Package catalog,
/// its raw domain and MM. Preparation verifies the catalog and durably publishes its Head
/// before Ready; Identity is an ordinary service launched after the seed stage.
pub const ASSEMBLER_ENTRY_CONTRACT_ID: EntryContractId =
    match EntryContractId::new(*b"SOS.ASM.BOOT.v1!") {
        Some(value) => value,
        None => panic!("the Assembler EntryContract identifier must be non-zero"),
    };
pub const ASSEMBLER_PROCESS_SELF_SLOT: u32 = 0;
pub const ASSEMBLER_CLOCK_SLOT: u32 = 1;
pub const ASSEMBLER_PACKAGE_CLIENT_SLOT: u32 = 2;
pub const ASSEMBLER_RAW_CLIENT_SLOT: u32 = 3;
pub const ASSEMBLER_MEMORY_CLIENT_SLOT: u32 = 4;
/// The five common seed handles. NORMAL has no ordinary SYSTEM factory.
pub const ASSEMBLER_INITIAL_HANDLE_COUNT: usize = 5;
pub const ASSEMBLER_SYSTEM_ISSUER_SLOT: u32 = 5;
pub const M1_NORMAL_ASSEMBLER_INITIAL_HANDLE_COUNT: usize = 10;
pub const M1_ASSEMBLER_MAX_INITIAL_HANDLE_COUNT: usize = if M1_SYSTEM_ASSEMBLER_INITIAL_HANDLE_COUNT > M1_NORMAL_ASSEMBLER_INITIAL_HANDLE_COUNT { M1_SYSTEM_ASSEMBLER_INITIAL_HANDLE_COUNT } else { M1_NORMAL_ASSEMBLER_INITIAL_HANDLE_COUNT };
pub const ASSEMBLER_NORMAL_SUPPORT_ISSUER_SLOT:u32=6;
pub const ASSEMBLER_NORMAL_SUPPORT_RAW_SLOT:u32=7;
pub const ASSEMBLER_NORMAL_NAMESPACE_PROVIDER_SLOT:u32=8;
pub const ASSEMBLER_NORMAL_SUPPORT_TERMINAL_SLOT:u32=9;
pub const fn assembler_namespace_provider_slot(system:bool)->u32 {
    if system { ASSEMBLER_NAMESPACE_PROVIDER_SLOT } else { ASSEMBLER_NORMAL_NAMESPACE_PROVIDER_SLOT }
}
pub const fn assembler_launch_issuer_handle(system:bool)->RawHandle {
    match RawHandle::new(if system { ASSEMBLER_SYSTEM_ISSUER_SLOT } else { ASSEMBLER_NORMAL_SUPPORT_ISSUER_SLOT },
        BOOT_INITIAL_HANDLE_GENERATION,HandleType::LaunchAuthority) {Some(handle)=>handle,None=>panic!("Assembler issuer slot")}
}
pub const ASSEMBLER_NAMESPACE_PROVIDER_SLOT: u32 = 7;
pub const ASSEMBLER_ENTROPY_CLIENT_SLOT: u32 = 8;
pub const M1_SYSTEM_ASSEMBLER_INITIAL_HANDLE_COUNT: usize = 9;
pub const ASSEMBLER_ORDINARY_CLOCK_GRANT: u64 = 1;
pub const ASSEMBLER_ORDINARY_MEMORY_GRANT: u64 = 2;
pub const ASSEMBLER_ORDINARY_RAW_GRANT: u64 = 3;
pub const ASSEMBLER_ORDINARY_ENTROPY_GRANT: u64 = 4;
/// Keep the original five common slots and SYSTEM issuer slot stable.
pub const ASSEMBLER_PM_START_CLIENT_SLOT: u32 = 6;
pub const fn assembler_pm_start_handle_for(system:bool) -> RawHandle {
    match RawHandle::new(if system { ASSEMBLER_PM_START_CLIENT_SLOT } else { 5 },BOOT_INITIAL_HANDLE_GENERATION,HandleType::Endpoint) {
        Some(handle)=>handle,None=>panic!("local Assembler PM slot")
    }
}
pub const fn assembler_pm_start_handle() -> RawHandle {
    match RawHandle::new(ASSEMBLER_PM_START_CLIENT_SLOT, BOOT_INITIAL_HANDLE_GENERATION, HandleType::Endpoint) {
        Some(handle) => handle,
        None => panic!("the approved Assembler PM client slot must be representable"),
    }
}
pub const fn m1_system_assembler_launch_issuer_handle() -> RawHandle {
    match RawHandle::new(ASSEMBLER_SYSTEM_ISSUER_SLOT, BOOT_INITIAL_HANDLE_GENERATION, HandleType::LaunchAuthority) {
        Some(handle) => handle,
        None => panic!("the SYSTEM Assembler factory must be representable"),
    }
}
pub const ASSEMBLER_GRANT_POLICY_REVISION: u32 = 8;
pub const ASSEMBLER_PROCESS_SELF_RIGHTS: u64 =
    PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER | PROCESS_RIGHT_DESCRIBE_BOOT_CONTEXT;
pub const M1_NORMAL_ASSEMBLER_PROCESS_SELF_RIGHTS: u64 = ASSEMBLER_PROCESS_SELF_RIGHTS
    | crate::kernel_abi::PROCESS_RIGHT_IMPORT_USER_ADMISSION
    | crate::kernel_abi::PROCESS_RIGHT_CREATE_BYTE_CHANNEL
    | crate::kernel_abi::PROCESS_RIGHT_OBSERVE_NORMAL_WORKSPACE;
pub const M1_SYSTEM_ASSEMBLER_PROCESS_SELF_RIGHTS: u64 = ASSEMBLER_PROCESS_SELF_RIGHTS
    | crate::kernel_abi::PROCESS_RIGHT_CREATE_BYTE_CHANNEL;
pub const ASSEMBLER_CLOCK_RIGHTS: u64 = crate::kernel_abi::CLOCK_RIGHT_READ_NOW;
pub const ASSEMBLER_CLIENT_RIGHTS: u64 = ENDPOINT_RIGHT_INVOKE;
/// Actual Package calls across one complete machine-catalog input check.
pub const ASSEMBLER_PACKAGE_INPUT_MAX_CALLS: u32 = 32768;
// §422 emulation widening x100000 (user-authorized 2026-10-02).
pub const ASSEMBLER_CALL_DEADLINE_TICKS: u64 = 100_000_000_000;
pub const ASSEMBLER_IDLE_SLEEP_TICKS: u64 = 1_000_000;
// §422 emulation widening x100000 (user-authorized 2026-10-02).
pub const ASSEMBLER_RAW_REQUEST_WINDOW_TICKS: u64 = 100_000_000_000;
pub const ASSEMBLER_CATALOG_BULK_PAGE_COUNT: u32 =
    (crate::package_catalog_service::WINDOW_BYTES / 4096) as u32;
/// Original MM Endpoint read-borrow window for complete ordinary input frames.
pub const ASSEMBLER_ORDINARY_PAGE_COUNT:u32=2;
pub const ASSEMBLER_ORDINARY_PROFILE_KEY:BulkBufferProfileKey=match BulkBufferProfileKey::new(3){Some(v)=>v,None=>panic!("ordinary profile key")};
/// NORMAL Assembler Terminal peer I/O uses a distinct one-page Borrow window.
pub const ASSEMBLER_TERMINAL_PAGE_COUNT: u32 = 1;
pub const ASSEMBLER_TERMINAL_PROFILE_KEY: BulkBufferProfileKey = match BulkBufferProfileKey::new(4) {
    Some(value) => value,
    None => panic!("the Assembler Terminal profile key must be non-zero"),
};
pub const ASSEMBLER_RAW_READ_PAGE_COUNT: u32 = 1;
pub const ASSEMBLER_BULK_OPERATION_BUDGET: u64 = 1;
pub const ASSEMBLER_BULK_DEADLINE_WINDOW_TICKS: u64 = u64::MAX / 2;
pub const ASSEMBLER_RAW_READ_DEADLINE_WINDOW_TICKS: u64 = u64::MAX / 2;
pub const ASSEMBLER_CATALOG_PROFILE_KEY: BulkBufferProfileKey = match BulkBufferProfileKey::new(1) {
    Some(value) => value,
    None => panic!("the Assembler catalog profile key must be non-zero"),
};
pub const ASSEMBLER_RAW_PROFILE_KEY: BulkBufferProfileKey = match BulkBufferProfileKey::new(2) {
    Some(value) => value,
    None => panic!("the Assembler raw-read profile key must be non-zero"),
};
pub const ASSEMBLER_PACKAGE_OPERATIONS: [crate::kernel_abi::OperationId; 6] = [
    crate::package_catalog_service::DESCRIBE_CATALOG,
    crate::package_catalog_service::READ_CATALOG_RANGE,
    crate::package_catalog_service::READ_RECORD_RANGE,
    crate::package_catalog_service::READ_CONTENT_RANGE,
    crate::package_catalog_service::READ_PROVENANCE_RANGE,
    crate::package_catalog_service::ACQUIRE_SOURCE,
];
/// Decided domain-4 subset. ReleaseObject is excluded.
pub const ASSEMBLER_RAW_OPERATIONS: [crate::kernel_abi::OperationId; 9] = [
    crate::raw_store_service::RAW_STORE_OPERATION_DESCRIBE_SESSION,
    crate::raw_store_service::RAW_STORE_OPERATION_READ_OBJECT_RANGE,
    crate::raw_store_service::RAW_STORE_OPERATION_READ_REF,
    crate::raw_store_service::RAW_STORE_OPERATION_DESCRIBE_CAPACITY,
    crate::raw_store_service::RAW_STORE_OPERATION_BEGIN_OBJECT_PUT,
    crate::raw_store_service::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK,
    crate::raw_store_service::RAW_STORE_OPERATION_COMMIT_OBJECT_PUT,
    crate::raw_store_service::RAW_STORE_OPERATION_ABORT_OBJECT_PUT,
    crate::raw_store_service::RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF,
];
pub const ASSEMBLER_READY_CONTRACT_DOMAIN: &[u8] =
    b"ScriptOS Assembler Bootstrap ReadyContract v8\0";
pub const M1_SYSTEM_ASSEMBLER_READY_CONTRACT_DOMAIN: &[u8] =
    b"ScriptOS M1 SYSTEM Assembler Bootstrap ReadyContract v12\0";

pub const fn assembler_initial_handles() -> [RawHandle; ASSEMBLER_INITIAL_HANDLE_COUNT] {
    let kinds = [
        HandleType::Process,
        HandleType::Clock,
        HandleType::Endpoint,
        HandleType::Endpoint,
        HandleType::Endpoint,
    ];
    let mut handles = [RawHandle::INVALID; ASSEMBLER_INITIAL_HANDLE_COUNT];
    let mut index = 0;
    while index < handles.len() {
        handles[index] =
            match RawHandle::new(index as u32, BOOT_INITIAL_HANDLE_GENERATION, kinds[index]) {
                Some(handle) => handle,
                None => panic!("the Assembler initial handles must be representable"),
            };
        index += 1;
    }
    handles
}

#[cfg(feature = "boot-handoff")]
pub fn assembler_ready_contract_digest() -> [u8; 32] {
    assembler_ready_contract_digest_with(
        ASSEMBLER_READY_CONTRACT_DOMAIN,
        QEMU_VIRT_M1_ROOT_ROLE_IDS[ASSEMBLER_ROOT_INDEX],
        QEMU_VIRT_M1_ROOT_ROLE_IDS[PACKAGE_ROOT_INDEX],
        QEMU_VIRT_M1_ROOT_ROLE_IDS[C3_RAW_STORE_ROOT_INDEX as usize],
    )
}

/// The SYSTEM preparation seed consumes its actual role, Package/RawStore providers and
/// its sealed RawStore binding. This is not the NORMAL Assembler launch contract.
#[cfg(feature = "boot-handoff")]
pub fn m1_system_assembler_ready_contract_digest(profile: M1RawStoreRootBuildProfile) -> [u8; 32] {
    use crate::boot_policy::M1RawStoreCaller;
    let assembler = profile
        .boot_binding(M1RawStoreCaller::SystemAssembler)
        .unwrap();
    let package = profile
        .boot_binding(M1RawStoreCaller::SystemPackage)
        .unwrap();
    let common = assembler_ready_contract_digest_with(
        M1_SYSTEM_ASSEMBLER_READY_CONTRACT_DOMAIN,
        assembler.root_role_id,
        package.root_role_id,
        profile.root_role_id(),
    );
    let mut h = blake3::Hasher::new();
    h.update(M1_SYSTEM_ASSEMBLER_READY_CONTRACT_DOMAIN);
    h.update(&common);
    h.update(&assembler.domain.raw().to_le_bytes());
    h.update(&assembler.operation_mask.to_le_bytes());
    h.update(&M1_SYSTEM_ASSEMBLER_PROCESS_SELF_RIGHTS.to_le_bytes());
    h.update(&crate::kernel_abi::KERNEL_ABI_REVISION.to_le_bytes());
    h.update(&(M1_SYSTEM_ASSEMBLER_INITIAL_HANDLE_COUNT as u32).to_le_bytes());
    h.update(&m1_system_assembler_launch_issuer_handle().raw().to_le_bytes());
    h.update(&crate::kernel_abi::LAUNCH_AUTHORITY_RIGHT_NARROW_SYSTEM.to_le_bytes());
    h.update(&ASSEMBLER_ENTROPY_CLIENT_SLOT.to_le_bytes());
    for word in crate::random_service::RANDOM_SERVICE_INTERFACE_ID {
        h.update(&word.to_le_bytes());
    }
    h.update(&crate::random_service::RANDOM_SERVICE_INTERFACE_REVISION.to_le_bytes());
    h.update(&crate::random_service::RANDOM_SERVICE_OPERATION_SET_ID.to_le_bytes());
    h.update(&crate::random_service::RANDOM_SERVICE_OPERATION_DESCRIBE_STATE.0.to_le_bytes());
    h.update(&crate::random_service::RANDOM_SERVICE_OPERATION_FILL.0.to_le_bytes());
    h.update(&ASSEMBLER_CLIENT_RIGHTS.to_le_bytes());
    h.update(&ENTROPY_RANDOM_MAX_OPERATION_UNITS.to_le_bytes());
    h.update(&ENTROPY_RANDOM_QUEUE_UNITS.to_le_bytes());
    h.update(&C3_ENTROPY_ROOT_INDEX.to_le_bytes());
    for operation in [crate::memory_service::MM_SYSTEM_MEMORY_OPERATION_ORDINARY_BEGIN,crate::memory_service::MM_SYSTEM_MEMORY_OPERATION_ORDINARY_QUERY,crate::memory_service::MM_SYSTEM_MEMORY_OPERATION_ORDINARY_CANCEL] {h.update(&operation.0.to_le_bytes());}
    h.update(&ASSEMBLER_ORDINARY_PROFILE_KEY.raw().to_le_bytes());
    h.update(&ASSEMBLER_MEMORY_CLIENT_SLOT.to_le_bytes());
    h.update(&ASSEMBLER_ORDINARY_PAGE_COUNT.to_le_bytes());
    h.update(&[MachineBulkBufferMode::ReadBorrowed as u8,crate::MemorySecurityClass::Ordinary as u8]);
    h.update(&ASSEMBLER_BULK_OPERATION_BUDGET.to_le_bytes());
    h.update(&ASSEMBLER_BULK_DEADLINE_WINDOW_TICKS.to_le_bytes());
    h.update(&BUFFER_RIGHT_READ.to_le_bytes());
    h.update(&[BulkTerminalDisposition::ReturnOnAnyTerminal as u8]);
    *h.finalize().as_bytes()
}

/// Per-workspace preparation Ready, not a live import/admission or launch capability.
#[cfg(feature = "boot-handoff")]
pub fn m1_assembler_ready_contract_digest(
    profile: crate::boot_policy::M1AssemblerRootBuildProfile,
) -> [u8; 32] {
    if profile.system() {
        let original = m1_system_assembler_ready_contract_digest(profile.raw_store_profile());
        if let Some(source) = profile.source_selection() {
            let mut h = blake3::Hasher::new();
            h.update(b"ScriptOS M1 SYSTEM Assembler Source ReadyContract v10\0");
            h.update(&original);
            h.update(&source.to_bytes());
            return *h.finalize().as_bytes();
        }
        return original;
    }
    let domain: &[u8] = b"ScriptOS M1 NORMAL Assembler Bootstrap ReadyContract v2\0";
    let raw_profile = profile.raw_store_profile();
    let binding = profile.raw_binding();
    let package = raw_profile
        .boot_binding(crate::boot_policy::M1RawStoreCaller::SystemPackage)
        .unwrap();
    let common = assembler_ready_contract_digest_with(
        domain,
        profile.root_role_id(),
        package.root_role_id,
        raw_profile.root_role_id(),
    );
    let mut h = blake3::Hasher::new();
    h.update(domain);
    h.update(&common);
    h.update(&binding.domain.raw().to_le_bytes());
    h.update(&binding.operation_mask.to_le_bytes());
    h.update(&(M1_NORMAL_ASSEMBLER_INITIAL_HANDLE_COUNT as u32).to_le_bytes());
    h.update(&assembler_launch_issuer_handle(false).raw().to_le_bytes());
    h.update(&ASSEMBLER_NORMAL_NAMESPACE_PROVIDER_SLOT.to_le_bytes());
    if let Some(source)=profile.source_selection() {h.update(&source.to_bytes());}
    h.update(&M1_NORMAL_ASSEMBLER_PROCESS_SELF_RIGHTS.to_le_bytes());
    h.update(&crate::kernel_abi::PROCESS_OPERATION_IMPORT_USER_ADMISSION.0.to_le_bytes());
    h.update(&crate::terminal_service::INTERFACE_ID[0].to_le_bytes());
    h.update(&crate::terminal_service::INTERFACE_ID[1].to_le_bytes());
    h.update(&crate::terminal_service::INTERFACE_REVISION.to_le_bytes());
    h.update(&crate::terminal_service::OPERATION_SET_ID.to_le_bytes());
    h.update(&ASSEMBLER_NORMAL_SUPPORT_TERMINAL_SLOT.to_le_bytes());
    h.update(&ASSEMBLER_TERMINAL_PROFILE_KEY.raw().to_le_bytes());
    h.update(&ASSEMBLER_TERMINAL_PAGE_COUNT.to_le_bytes());
    h.update(&crate::terminal_service::MAX_IO_BYTES.to_le_bytes());
    for operation in crate::terminal_service::OPERATIONS { h.update(&operation.0.to_le_bytes()); }
    h.update(&(BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE).to_le_bytes());
    h.update(&[crate::invocation_policy::BulkTerminalDisposition::ReturnOnAnyTerminal as u8]);
    *h.finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
fn assembler_ready_contract_digest_with(
    domain: &[u8],
    assembler_role: u64,
    package_role: u64,
    raw_store_role: u64,
) -> [u8; 32] {
    use crate::{package_catalog_service as catalog, raw_store_service as raw};
    let mut h = blake3::Hasher::new();
    h.update(domain);
    h.update(&ASSEMBLER_ENTRY_CONTRACT_ID.bytes());
    h.update(&ASSEMBLER_GRANT_POLICY_REVISION.to_le_bytes());
    for role in [assembler_role, package_role, raw_store_role] {
        h.update(&role.to_le_bytes());
    }
    for handle in assembler_initial_handles() {
        h.update(&handle.raw().to_le_bytes());
    }
    for value in [
        ASSEMBLER_PROCESS_SELF_RIGHTS,
        ASSEMBLER_CLOCK_RIGHTS,
        ASSEMBLER_CLIENT_RIGHTS,
        ASSEMBLER_CLIENT_RIGHTS,
        ASSEMBLER_CLIENT_RIGHTS,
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
            catalog::INTERFACE_ID,
            catalog::INTERFACE_REVISION,
            catalog::OPERATION_SET_ID,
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
        MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS,
        MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS,
        MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS,
        MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS,
    ] {
        h.update(&op.0.to_le_bytes());
    }
    for ops in [
        ASSEMBLER_PACKAGE_OPERATIONS.as_slice(),
        ASSEMBLER_RAW_OPERATIONS.as_slice(),
    ] {
        h.update(&(ops.len() as u32).to_le_bytes());
        for op in ops {
            h.update(&op.0.to_le_bytes());
        }
    }
    h.update(&0u32.to_le_bytes());
    h.update(&ASSEMBLER_CALL_DEADLINE_TICKS.to_le_bytes());
    h.update(&ASSEMBLER_PACKAGE_INPUT_MAX_CALLS.to_le_bytes());
    h.update(&ASSEMBLER_IDLE_SLEEP_TICKS.to_le_bytes());
    h.update(&ASSEMBLER_RAW_REQUEST_WINDOW_TICKS.to_le_bytes());
    h.update(&C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS.to_le_bytes());
    h.update(&(catalog::OBSERVATION_HEADER_BYTES as u64).to_le_bytes());
    h.update(&(catalog::MAX_OBSERVATION_BYTES as u64).to_le_bytes());
    h.update(&(crate::bootstrap_catalog::MAX_BYTES as u64).to_le_bytes());
    h.update(&raw::RAW_STORE_SERVICE_REPLY_SCHEMA_REVISION.to_le_bytes());
    h.update(&(raw::RAW_STORE_SESSION_OBSERVATION_BYTES as u64).to_le_bytes());
    h.update(&(raw::RAW_STORE_REF_OBSERVATION_BYTES as u64).to_le_bytes());
    h.update(&(crate::bootstrap_preparation::HEADER_BYTES as u64).to_le_bytes());
    h.update(&(crate::bootstrap_preparation::MAX_BYTES as u64).to_le_bytes());
    h.update(crate::bootstrap_preparation::HEAD_REF_DOMAIN);
    for (key, slot, pages, deadline) in [
        (
            ASSEMBLER_CATALOG_PROFILE_KEY,
            ASSEMBLER_PACKAGE_CLIENT_SLOT,
            ASSEMBLER_CATALOG_BULK_PAGE_COUNT,
            ASSEMBLER_BULK_DEADLINE_WINDOW_TICKS,
        ),
        (
            ASSEMBLER_RAW_PROFILE_KEY,
            ASSEMBLER_RAW_CLIENT_SLOT,
            ASSEMBLER_RAW_READ_PAGE_COUNT,
            ASSEMBLER_RAW_READ_DEADLINE_WINDOW_TICKS,
        ),
    ] {
        h.update(&key.raw().to_le_bytes());
        h.update(&slot.to_le_bytes());
        h.update(&pages.to_le_bytes());
        h.update(&[
            MachineBulkBufferMode::WriteTransferred as u8,
            crate::MemorySecurityClass::Ordinary as u8,
        ]);
        h.update(&ASSEMBLER_BULK_OPERATION_BUDGET.to_le_bytes());
        h.update(&deadline.to_le_bytes());
        h.update(&(BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE).to_le_bytes());
        h.update(&[BulkTerminalDisposition::ReturnOnAnyTerminal as u8]);
    }
    *h.finalize().as_bytes()
}

/// Catalog and raw owner windows recovered from the assembler ELF. Catalog uses two
/// Ordinary pages and raw uses one. Head recovery/ObjectPut also use caller-owned memory.
#[cfg(feature = "boot-handoff")]
pub fn assembler_storage_mapping_indices(
    plan: crate::boot_root::RootImagePlanView<'_>,
    catalog: u32,
    raw: u32,
) -> Option<[u32; 2]> {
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
    if catalog == raw
        || [catalog, raw]
            .iter()
            .any(|index| *index >= header.mapping_count || reserved.contains(index))
    {
        return None;
    }
    let exact = |index: u32, pages: u32| {
        let mapping = plan.mapping(index as usize).ok()?;
        (mapping.kind == RootImageMappingKind::ZeroedPrivate
            && mapping.security_class == MemorySecurityClass::Ordinary
            && mapping.permissions.bits() == 0b11
            && mapping.memory_bytes == u64::from(pages) * ROOT_PAGE_BYTES
            && mapping.alignment >= ROOT_PAGE_BYTES
            && mapping.source_offset == 0
            && mapping.source_bytes == 0
            && mapping.guard_low_bytes == 0
            && mapping.guard_high_bytes == 0)
            .then_some(())
    };
    exact(catalog, ASSEMBLER_CATALOG_BULK_PAGE_COUNT)?;
    exact(raw, ASSEMBLER_RAW_READ_PAGE_COUNT)?;
    let stack = plan.mapping(header.stack_mapping_index as usize).ok()?;
    if stack.kind != RootImageMappingKind::Stack
        || stack.security_class != MemorySecurityClass::Ordinary
    {
        return None;
    }
    for index in 0..header.mapping_count {
        if plan.mapping(index as usize).ok()?.security_class != MemorySecurityClass::Ordinary {
            return None;
        }
    }
    Some([catalog, raw])
}

pub const PM_PROCESS_SELF_SLOT: u32 = 0;
pub const PM_FIRST_CHILD_PERMIT_SLOT: u32 = 1;
pub const PM_LAST_CHILD_PERMIT_SLOT: u32 = C3_SYSTEM_ROOT_COUNT - 1;
pub const PM_BOOT_CLOCK_SLOT: u32 = C3_SYSTEM_ROOT_COUNT;
/// C4 Native build and construction profile use ten permits and a relocated clock.
/// The live exact-seven generation keeps the window above until the atomic 5.6 cutover.
pub const C4_PM_LAST_CHILD_PERMIT_SLOT: u32 = C4_SYSTEM_ROOT_COUNT - 1;
pub const C4_PM_BOOT_CLOCK_SLOT: u32 = C4_SYSTEM_ROOT_COUNT;
pub const C4_PM_INITIAL_HANDLE_COUNT: usize = (C4_PM_BOOT_CLOCK_SLOT + 1) as usize;
const _: () = {
    assert!(C4_PM_LAST_CHILD_PERMIT_SLOT == 10);
    assert!(C4_PM_BOOT_CLOCK_SLOT == 11);
    assert!(C4_PM_INITIAL_HANDLE_COUNT == 12);
    assert!(PM_LAST_CHILD_PERMIT_SLOT == 6);
    assert!(PM_BOOT_CLOCK_SLOT == 7);
    assert!(C4_PM_INITIAL_HANDLE_COUNT <= crate::boot_root::MAX_INITIAL_HANDLE_ENTRIES);
    assert!(C4_PM_LAST_CHILD_PERMIT_SLOT == ASSEMBLER_ROOT_INDEX as u32);
    assert!(C4_PM_BOOT_CLOCK_SLOT == C4_SYSTEM_ROOT_COUNT);
};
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
// §422 emulation widening x100000 (user-authorized 2026-10-02).
pub const MM_SYSTEM_MEMORY_RECEIVE_WINDOW_TICKS: u64 = 100_000_000_000;
/// Initial boot import storage retains its existing 4096-page ceiling. Runtime anonymous
/// residents use the larger physical arena without enlarging this immutable import stream;
/// this record ceiling alone is not an admission result or a Native ABI promise.
#[cfg(feature = "boot-handoff")]
pub const MM_BOOT_IMPORT_MAX_RESIDENT_PAGES: usize = 4096;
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
// §422 emulation widening x100000 (user-authorized 2026-10-02).
pub const PM_BOOT_REQUEST_WINDOW_TICKS: u64 = 100_000_000_000;

pub const BLOCK_DRIVER_PROCESS_SELF_SLOT: u32 = 0;
pub const BLOCK_DRIVER_SERVICE_ENDPOINT_SLOT: u32 = 1;
pub const BLOCK_DRIVER_BOOT_CLOCK_SLOT: u32 = 2;
pub const BLOCK_DRIVER_DEVICE_SLOT: u32 = 3;
pub const BLOCK_DRIVER_MEMORY_ENDPOINT_SLOT: u32 = 4;
pub const BLOCK_DRIVER_INITIAL_HANDLE_COUNT: usize = 5;

/// One direct split queue shares a DMA window with its transfer buffer. These are
/// BootGeneration/package policy facts, not Native ABI ceilings.
pub const BLOCK_DRIVER_QUEUE_SIZE: u32 = 8;
pub const BLOCK_DRIVER_DMA_PROFILE_KEY: DmaWindowProfileKey = match DmaWindowProfileKey::new(1) {
    Some(value) => value,
    None => panic!("the block-driver DMA profile key must be non-zero"),
};
pub const BLOCK_DRIVER_DMA_PAGE_COUNT: u32 =
    (crate::raw_store::RAW_STORE_MAX_TRANSFER_BYTES / crate::boot_root::ROOT_PAGE_BYTES) as u32;
pub const BLOCK_DRIVER_DMA_BUFFER_OPERATION_BUDGET: u64 = 1;
pub const BLOCK_DRIVER_DMA_BUFFER_DEADLINE_WINDOW_TICKS: u64 = u64::MAX / 2;
pub const BLOCK_DRIVER_MAX_TRANSFER_BYTES: u64 =
    (BLOCK_DRIVER_DMA_PAGE_COUNT - 1) as u64 * crate::boot_root::ROOT_PAGE_BYTES;
pub const BLOCK_DRIVER_REQUIRED_FEATURES: u64 = (1 << 32) | (1 << 6) | (1 << 9);
pub const BLOCK_DRIVER_FORBIDDEN_FEATURES: u64 = 1 << 5;
pub const BLOCK_DRIVER_DEVICE_RIGHTS: u64 = DEVICE_KNOWN_RIGHTS;
pub const BLOCK_DRIVER_SERVICE_PROVIDER_RIGHTS: u64 =
    ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE;
pub const BLOCK_DRIVER_MEMORY_CLIENT_RIGHTS: u64 = ENDPOINT_RIGHT_INVOKE;
// §422 emulation widening x100000 (user-authorized 2026-10-02).
pub const BLOCK_DRIVER_RECEIVE_WINDOW_TICKS: u64 = 100_000_000_000;
pub const BLOCK_DRIVER_REQUEST_WINDOW_TICKS: u64 = 100_000_000_000;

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
// §422 emulation widening x100000 (user-authorized 2026-10-02).
pub const RNG_DRIVER_REQUEST_WINDOW_TICKS: u64 = 100_000_000_000;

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
// §422 emulation widening x100000 (user-authorized 2026-10-02).
pub const RAW_STORE_RECEIVE_WINDOW_TICKS: u64 = 100_000_000_000;
pub const RAW_STORE_REQUEST_WINDOW_TICKS: u64 = 100_000_000_000;
/// Maximum Raw Start plus nested Block Start invocations charged to one authorized runtime request.
pub const RAW_STORE_REQUEST_MAX_STORAGE_INVOCATIONS: u32 = 2048;
pub const RAW_STORE_BLOCK_BUFFER_PAGE_COUNT: u32 = BLOCK_DRIVER_DMA_PAGE_COUNT - 1;
pub const RAW_STORE_BLOCK_BUFFER_MODE: MachineBulkBufferMode =
    MachineBulkBufferMode::WriteTransferred;
pub const RAW_STORE_BLOCK_BUFFER_OPERATION_BUDGET: u64 = 1;
pub const RAW_STORE_BLOCK_BUFFER_DEADLINE_WINDOW_TICKS: u64 = u64::MAX / 2;
pub const BLOCK_DRIVER_SERVICE_ENDPOINT_QUEUE_UNITS: u32 = 4;
pub const RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS: u32 = 4;

/// Classified storage layout shared by the raw artifact producer and boot semantic gate.
/// The two transfer buffers, one private scratch segment and the stack carry physical-page bytes.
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
/// Construction input only. Live MM Ready stays on [`MM_READY_CONTRACT_DOMAIN`]. Adding
/// the eleven-root vocabulary and anonymous MemoryControl v4 changes the C4 contract to v7.
/// 5.6 generation replaces v5 atomically; these named facts are not runtime version probing.
pub const C4_MM_READY_CONTRACT_DOMAIN: &[u8] =
    b"ScriptOS SYSTEM MM BootRegistry ReadyContract v7\0";
const _: () = assert!(MM_READY_CONTRACT_DOMAIN.len() == C4_MM_READY_CONTRACT_DOMAIN.len());
pub const M1_MM_READY_CONTRACT_DOMAIN: &[u8] =
    b"ScriptOS M1 Local MM BootRegistry ReadyContract v1\0";
pub const MM_FAILURE_DOMAIN: &[u8] = b"ScriptOS SYSTEM MM BootRegistry Failure v3\0";
pub const BLOCK_DRIVER_READY_CONTRACT_DOMAIN: &[u8] =
    b"ScriptOS VirtIO Block Driver ReadyContract v4\0";
pub const BLOCK_DRIVER_FAILURE_DOMAIN: &[u8] = b"ScriptOS VirtIO Block Driver Failure v1\0";
pub const RNG_DRIVER_READY_CONTRACT_DOMAIN: &[u8] =
    b"ScriptOS VirtIO RNG Driver ReadyContract v3\0";
pub const RNG_DRIVER_FAILURE_DOMAIN: &[u8] = b"ScriptOS VirtIO RNG Driver Failure v1\0";
pub const RAW_STORE_READY_CONTRACT_DOMAIN: &[u8] =
    b"ScriptOS Persistent RawStore ReadyContract v7\0";
/// Construction input only. Live raw Ready stays on [`RAW_STORE_READY_CONTRACT_DOMAIN`].
/// Cumulative storage invocation accounting changes the Ready contract. C4 is v8;
/// M1 is v9. The Persistent C3 domain keeps its same-length representation. Not a runtime probe.
pub const C4_RAW_STORE_READY_CONTRACT_DOMAIN: &[u8] =
    b"ScriptOS Persistent RawStore ReadyContract v8\0";
pub const M1_RAW_STORE_READY_CONTRACT_DOMAIN: &[u8] = b"ScriptOS RawStore ReadyContract v10\0";
const _: () =
    assert!(RAW_STORE_READY_CONTRACT_DOMAIN.len() == C4_RAW_STORE_READY_CONTRACT_DOMAIN.len());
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

/// Exact child permit for the C4 Native build and construction profile. The seven-root
/// helper stays bounded independently until the atomic generation cutover.
pub const fn c4_pm_child_start_permit(root_index: u32) -> Option<RawHandle> {
    if root_index <= C3_PM_ROOT_INDEX || root_index >= C4_SYSTEM_ROOT_COUNT {
        return None;
    }
    RawHandle::new(
        PM_FIRST_CHILD_PERMIT_SLOT + root_index - 1,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::StartPermit,
    )
}

/// Exact C4 Native/profile clock. The seven-root helper retains its own slot 7.
pub const fn c4_pm_boot_clock_handle() -> RawHandle {
    match RawHandle::new(
        C4_PM_BOOT_CLOCK_SLOT,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Clock,
    ) {
        Some(value) => value,
        None => panic!("the canonical C4 PM Clock handle must be representable"),
    }
}

/// The single M1 PM ELF reads this machine-approved StartupData argument. It does not inspect a
/// package, discover handles by probing, or infer the other VM's local root table.
pub const M1_PM_SYSTEM_ARGUMENT: &str = "system";
pub const M1_PM_NORMAL_ARGUMENT: &str = "normal";

pub fn m1_pm_root_count(argument: &str) -> Option<u32> {
    match argument {
        M1_PM_SYSTEM_ARGUMENT => Some(M1_SYSTEM_ROOT_COUNT),
        M1_PM_NORMAL_ARGUMENT => Some(M1_NORMAL_ROOT_COUNT),
        _ => None,
    }
}

/// M1 PM slots are local to the selected four- or nine-root roster.
pub const fn m1_pm_child_start_permit(root_index: u32, root_count: u32) -> Option<RawHandle> {
    if (root_count != M1_SYSTEM_ROOT_COUNT && root_count != M1_NORMAL_ROOT_COUNT)
        || root_index == 0
        || root_index >= root_count
    {
        return None;
    }
    RawHandle::new(
        root_index,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::StartPermit,
    )
}

pub const fn m1_pm_boot_clock_handle(root_count: u32) -> Option<RawHandle> {
    if root_count != M1_SYSTEM_ROOT_COUNT && root_count != M1_NORMAL_ROOT_COUNT {
        return None;
    }
    RawHandle::new(
        root_count,
        BOOT_INITIAL_HANDLE_GENERATION,
        HandleType::Clock,
    )
}

pub const fn m1_pm_start_endpoint_handle(root_count: u32) -> Option<RawHandle> {
    if root_count != M1_SYSTEM_ROOT_COUNT && root_count != M1_NORMAL_ROOT_COUNT { return None; }
    RawHandle::new(root_count + 1, BOOT_INITIAL_HANDLE_GENERATION, HandleType::Endpoint)
}

const _: () = {
    let mut root_index = 1u32;
    while root_index < C3_SYSTEM_ROOT_COUNT {
        match (
            c4_pm_child_start_permit(root_index),
            pm_child_start_permit(root_index),
        ) {
            (Some(left), Some(right)) if left.raw() == right.raw() => {}
            _ => panic!("C4 PM child permits must preserve the live seven-root prefix"),
        }
        root_index += 1;
    }
    while root_index < C4_SYSTEM_ROOT_COUNT {
        if c4_pm_child_start_permit(root_index).is_none()
            || pm_child_start_permit(root_index).is_some()
        {
            panic!("C4 PM child permits must name the four new roots without live handles");
        }
        root_index += 1;
    }
    assert!(c4_pm_child_start_permit(0).is_none());
    assert!(c4_pm_child_start_permit(C4_SYSTEM_ROOT_COUNT).is_none());
    assert!(c4_pm_boot_clock_handle().raw() != pm_boot_clock_handle().raw());
};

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
pub fn c4_entropy_ready_contract_digest() -> [u8; 32] {
    entropy_ready_contract_digest_with_facts_and_memory(
        MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
        C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS,
        ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS,
        ENTROPY_SOURCE_BUFFER_RIGHTS,
        ENTROPY_RANDOM_BUFFER_RIGHTS,
        BulkTerminalDisposition::ReturnOnAnyTerminal,
        BulkTerminalDisposition::NoBulk,
        BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke,
        C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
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
    entropy_ready_contract_digest_with_facts_and_memory(
        acquire_bulk_buffer_window,
        bootstrap_max_request_attempts,
        source_buffer_deadline_window_ticks,
        source_buffer_rights,
        random_buffer_rights,
        source_fill_batch,
        random_describe_state,
        random_fill,
        C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        C3_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
    )
}

#[cfg(feature = "boot-handoff")]
fn entropy_ready_contract_digest_with_facts_and_memory(
    acquire_bulk_buffer_window: crate::kernel_abi::OperationId,
    bootstrap_max_request_attempts: u32,
    source_buffer_deadline_window_ticks: u64,
    source_buffer_rights: u64,
    random_buffer_rights: u64,
    source_fill_batch: BulkTerminalDisposition,
    random_describe_state: BulkTerminalDisposition,
    random_fill: BulkTerminalDisposition,
    mm_interface_revision: u32,
    mm_operation_set_id: u64,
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
    hasher.update(&mm_interface_revision.to_le_bytes());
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
    hasher.update(&mm_operation_set_id.to_le_bytes());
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
    mm_ready_contract_digest_with_profile(
        MM_READY_CONTRACT_DOMAIN,
        &C3_ROOT_ROLE_IDS,
        &C3_MM_CLIENT_OPERATIONS,
        C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        C3_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
        C3_BOOT_MEMORY_IMPORT_STREAM_REVISION,
        false,
    )
}

/// Construction input only. Live [`mm_ready_contract_digest`] stays on the seven-root v5 table.
#[cfg(feature = "boot-handoff")]
pub fn c4_mm_ready_contract_digest() -> [u8; 32] {
    mm_ready_contract_digest_with_profile(
        C4_MM_READY_CONTRACT_DOMAIN,
        &QEMU_VIRT_M1_ROOT_ROLE_IDS,
        &C4_MM_CLIENT_OPERATIONS,
        C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
        C4_BOOT_MEMORY_IMPORT_STREAM_REVISION,
        true,
    )
}

/// M1 local approval binds the exact role/operations/client selector and VM kind. Explicit C4
/// wire vocabulary keeps this construction digest independent of Cargo feature unification.
#[cfg(feature = "boot-handoff")]
pub fn m1_mm_ready_contract_digest(system: bool) -> [u8; 32] {
    m1_mm_ready_contract_digest_for(system, m1_mm_client_contract(system))
}

#[cfg(feature = "boot-handoff")]
fn m1_mm_ready_contract_digest_for(system: bool, clients: &[M1MmClientContract]) -> [u8; 32] {
    let mut roles = [0; M1_SYSTEM_ROOT_COUNT as usize];
    let mut operations = [MmSystemMemoryOperations::EMPTY; M1_SYSTEM_ROOT_COUNT as usize];
    assert!(clients.len() <= roles.len());
    for (index, client) in clients.iter().enumerate() {
        roles[index] = client.root_role_id;
        operations[index] = client.operations;
    }
    let mut hasher = mm_ready_contract_hasher_with_profile(
        M1_MM_READY_CONTRACT_DOMAIN,
        &roles[..clients.len()],
        &operations[..clients.len()],
        C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
        C4_BOOT_MEMORY_IMPORT_STREAM_REVISION,
        true,
    );
    hasher.update(&[u8::from(system)]);
    for client in clients {
        hasher.update(
            &client
                .endpoint
                .unwrap_or(RawHandle::INVALID)
                .raw()
                .to_le_bytes(),
        );
    }
    *hasher.finalize().as_bytes()
}

#[cfg(all(test, feature = "boot-handoff"))]
fn mm_ready_contract_digest_with_operations(
    operations_by_root: &[MmSystemMemoryOperations],
) -> [u8; 32] {
    mm_ready_contract_digest_with_profile(
        MM_READY_CONTRACT_DOMAIN,
        &C3_ROOT_ROLE_IDS,
        operations_by_root,
        C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        C3_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
        C3_BOOT_MEMORY_IMPORT_STREAM_REVISION,
        false,
    )
}

#[cfg(feature = "boot-handoff")]
fn mm_ready_contract_digest_with_profile(
    domain: &[u8],
    role_ids: &[u64],
    operations_by_root: &[MmSystemMemoryOperations],
    interface_revision: u32,
    operation_set_id: u64,
    stream_revision: u32,
    include_c4_vocabulary: bool,
) -> [u8; 32] {
    *mm_ready_contract_hasher_with_profile(
        domain,
        role_ids,
        operations_by_root,
        interface_revision,
        operation_set_id,
        stream_revision,
        include_c4_vocabulary,
    )
    .finalize()
    .as_bytes()
}

#[cfg(feature = "boot-handoff")]
fn mm_ready_contract_hasher_with_profile(
    domain: &[u8],
    role_ids: &[u64],
    operations_by_root: &[MmSystemMemoryOperations],
    interface_revision: u32,
    operation_set_id: u64,
    stream_revision: u32,
    include_c4_vocabulary: bool,
) -> blake3::Hasher {
    assert_eq!(operations_by_root.len(), role_ids.len());
    assert!(operations_by_root.iter().all(|operations| {
        operations.fits_vocabulary(if include_c4_vocabulary { 16 } else { 4 })
    }));
    let mut hasher = blake3::Hasher::new();
    hasher.update(domain);
    hasher.update(&stream_revision.to_le_bytes());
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
    hasher.update(&interface_revision.to_le_bytes());
    hasher.update(&operation_set_id.to_le_bytes());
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
    if include_c4_vocabulary {
        use crate::kernel_abi::{
            C4_MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS, C4_MEMORY_CONTROL_INTERFACE_ID,
            C4_MEMORY_CONTROL_INTERFACE_REVISION, C4_MEMORY_CONTROL_KNOWN_RIGHTS,
            C4_MEMORY_CONTROL_OPERATION_SET_ID, MEMORY_CONTROL_OPERATION_TRANSACT_ANONYMOUS,
            MEMORY_CONTROL_OPERATION_SOURCE_FACTORY,
        };
        for word in C4_MEMORY_CONTROL_INTERFACE_ID {
            hasher.update(&word.to_le_bytes());
        }
        hasher.update(&C4_MEMORY_CONTROL_INTERFACE_REVISION.to_le_bytes());
        hasher.update(&C4_MEMORY_CONTROL_OPERATION_SET_ID.to_le_bytes());
        hasher.update(&C4_MEMORY_CONTROL_KNOWN_RIGHTS.to_le_bytes());
        hasher.update(&(C4_MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS as u32).to_le_bytes());
        hasher.update(&MEMORY_CONTROL_OPERATION_TRANSACT_ANONYMOUS.0.to_le_bytes());
        hasher.update(&MEMORY_CONTROL_OPERATION_SOURCE_FACTORY.0.to_le_bytes());
        for operation in [
            MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS,
            MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS,
            MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS,
            MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS,
            MM_SYSTEM_MEMORY_OPERATION_BEGIN_SOURCE,
            MM_SYSTEM_MEMORY_OPERATION_WRITE_SOURCE,
            MM_SYSTEM_MEMORY_OPERATION_SEAL_SOURCE,
            MM_SYSTEM_MEMORY_OPERATION_QUERY_SOURCE,
            MM_SYSTEM_MEMORY_OPERATION_CANCEL_SOURCE,
        ] {
            hasher.update(&operation.0.to_le_bytes());
        }
    }
    hasher.update(&MM_SYSTEM_MEMORY_PROVIDER_RIGHTS.to_le_bytes());
    hasher.update(&MM_SYSTEM_MEMORY_RECEIVE_WINDOW_TICKS.to_le_bytes());
    hasher.update(&(operations_by_root.len() as u64).to_le_bytes());
    for (root_index, operations) in operations_by_root.iter().enumerate() {
        hasher.update(&(root_index as u32).to_le_bytes());
        hasher.update(&role_ids[root_index].to_le_bytes());
        hasher.update(&(operations.len() as u64).to_le_bytes());
        for operation in operations.iter() {
            hasher.update(&operation.0.to_le_bytes());
        }
    }
    hasher
}

#[cfg(feature = "boot-handoff")]
pub fn mm_failure_digest(stage: u32, status: u32) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(MM_FAILURE_DOMAIN);
    hasher.update(&crate::boot_memory_import::BOOT_MEMORY_IMPORT_STREAM_REVISION.to_le_bytes());
    hasher.update(&stage.to_le_bytes());
    hasher.update(&status.to_le_bytes());
    *hasher.finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
pub fn block_driver_ready_contract_digest() -> [u8; 32] {
    block_driver_ready_contract_digest_with_memory(
        C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        C3_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
    )
}

#[cfg(feature = "boot-handoff")]
pub fn c4_block_driver_ready_contract_digest() -> [u8; 32] {
    block_driver_ready_contract_digest_with_memory(
        C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
    )
}

#[cfg(feature = "boot-handoff")]
fn block_driver_ready_contract_digest_with_memory(
    mm_interface_revision: u32,
    mm_operation_set_id: u64,
) -> [u8; 32] {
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
    hasher.update(&mm_interface_revision.to_le_bytes());
    hasher.update(&mm_operation_set_id.to_le_bytes());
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
        C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        C3_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
    )
}

#[cfg(feature = "boot-handoff")]
pub fn c4_rng_driver_ready_contract_digest() -> [u8; 32] {
    rng_driver_ready_contract_digest_with_source_operation_budget(
        ENTROPY_SOURCE_BULK_OPERATION_BUDGET,
        C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
    )
}

#[cfg(feature = "boot-handoff")]
fn rng_driver_ready_contract_digest_with_source_operation_budget(
    source_operation_budget: u64,
    mm_interface_revision: u32,
    mm_operation_set_id: u64,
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
    hasher.update(&mm_interface_revision.to_le_bytes());
    hasher.update(&mm_operation_set_id.to_le_bytes());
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
        hasher.update(&u64::from(binding.operation_mask.count_ones()).to_le_bytes());
        for operation in RAW_STORE_SERVICE_OPERATIONS {
            if binding.allows_operation(operation) {
                hasher.update(&operation.0.to_le_bytes());
            }
        }
    }
}

#[cfg(feature = "boot-handoff")]
pub fn raw_store_ready_contract_digest() -> [u8; 32] {
    raw_store_ready_contract_digest_with(
        RAW_STORE_READY_CONTRACT_DOMAIN,
        &C3_RAW_STORE_BOOT_DOMAIN_BINDINGS,
        C3_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT,
        C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        C3_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
    )
}

/// Ready contract selected by the compiled C4 runtime and its matching producer.
/// [`raw_store_ready_contract_digest`] independently retains the C3 empty-domain contract.
#[cfg(feature = "boot-handoff")]
pub fn c4_raw_store_ready_contract_digest() -> [u8; 32] {
    raw_store_ready_contract_digest_with(
        C4_RAW_STORE_READY_CONTRACT_DOMAIN,
        &C4_RAW_STORE_BOOT_DOMAIN_BINDINGS,
        C4_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT,
        C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
    )
}

/// Ready contract for the M1 SYSTEM RawStore root, derived only from its pre-ELF build profile.
/// The final machine topology is deliberately not an input to this kernel artifact digest.
#[cfg(feature = "boot-handoff")]
pub fn m1_raw_store_ready_contract_digest(profile: M1RawStoreRootBuildProfile) -> [u8; 32] {
    let common_digest = raw_store_ready_contract_digest_with(
        M1_RAW_STORE_READY_CONTRACT_DOMAIN,
        &profile.boot_bindings(),
        M1RawStoreRootBuildProfile::STAGING_PAGE_COUNT,
        C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
    );
    let mut hasher = blake3::Hasher::new();
    hasher.update(M1_RAW_STORE_READY_CONTRACT_DOMAIN);
    hasher.update(&common_digest);
    hasher.update(&profile.root_role_id().to_le_bytes());
    hasher.update(&profile.normal_workspace_id().to_le_bytes());
    hasher.update(&profile.normal_assembler_role_id().to_le_bytes());
    let bindings = profile.raw_store().bindings();
    hasher.update(&(bindings.len() as u32).to_le_bytes());
    for binding in bindings {
        hasher.update(&[binding.caller as u8]);
        hasher.update(&binding.domain.raw().to_le_bytes());
        hasher.update(&binding.operation_mask.to_le_bytes());
    }
    *hasher.finalize().as_bytes()
}

#[cfg(feature = "boot-handoff")]
fn raw_store_ready_contract_digest_with(
    domain: &[u8],
    bindings: &[RawStoreBootDomainBinding],
    staging_page_count: u32,
    mm_interface_revision: u32,
    mm_operation_set_id: u64,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(domain);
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
    hash_raw_store_boot_domain_policy(&mut hasher, bindings);
    hasher.update(&RAW_STORE_SERVICE_MAX_OBJECT_BYTES.to_le_bytes());
    hasher.update(&RAW_STORE_SERVICE_MAX_CHUNK_BYTES.to_le_bytes());
    hasher.update(&(RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT as u64).to_le_bytes());
    hasher.update(&staging_page_count.to_le_bytes());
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
    hasher.update(&mm_interface_revision.to_le_bytes());
    hasher.update(&mm_operation_set_id.to_le_bytes());
    hasher.update(
        &MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW
            .0
            .to_le_bytes(),
    );
    hasher.update(&RAW_STORE_MEMORY_CLIENT_RIGHTS.to_le_bytes());
    hasher.update(&RAW_STORE_REQUEST_WINDOW_TICKS.to_le_bytes());
    hasher.update(&C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS.to_le_bytes());
    hasher.update(&RAW_STORE_REQUEST_MAX_STORAGE_INVOCATIONS.to_le_bytes());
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
    extern crate std;
    use super::*;

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn named_c3_c4_ready_facts_are_independent_of_codec_features() {
        let facts = [
            ("c3-mm", mm_ready_contract_digest()),
            ("c4-mm", c4_mm_ready_contract_digest()),
            ("c3-block", block_driver_ready_contract_digest()),
            ("c4-block", c4_block_driver_ready_contract_digest()),
            ("c3-rng", rng_driver_ready_contract_digest()),
            ("c4-rng", c4_rng_driver_ready_contract_digest()),
            ("c3-entropy", entropy_ready_contract_digest()),
            ("c4-entropy", c4_entropy_ready_contract_digest()),
            ("c3-raw", raw_store_ready_contract_digest()),
            ("c4-raw", c4_raw_store_ready_contract_digest()),
            ("c4-package", package_ready_contract_digest()),
            ("c4-identity", identity_ready_contract_digest()),
            ("c4-credential", credential_ready_contract_digest()),
            ("c4-assembler", assembler_ready_contract_digest()),
        ];
        for pair in facts[..10].chunks_exact(2) {
            assert_ne!(pair[0].1, pair[1].1);
        }
        let mut hasher = blake3::Hasher::new();
        for (name, digest) in facts {
            assert_ne!(digest, [0; 32]);
            hasher.update(name.as_bytes());
            hasher.update(&digest);
        }
        let digest = *hasher.finalize().as_bytes();
        // C4 MM roster and Package v10 / Assembler v8 bind both actual heap consumers.
        // Same canonical fixture under default C3 and c4-memory-import feature unification.
        // The C4 Package/Identity Borrow attachments carry one operation ceiling unit, so this
        // pin moves with those Endpoint policies (see `package_invocation_rule`).
        // Pin moved with the §410–§423 user-authorized emulation window widening: the ready
        // contract digests hash the finite window constants, so any scaling of that family
        // moves this aggregate.
        // Package v10 binds the distinct Source window and exact bufferless acquisition.
        // Native18 C4 MM revision5 binds the extended operation vocabulary and Entry5.
        // Native20 binds C4 SystemMemory6 and MemoryControl8. Independent old/new
        // preimages reproduce the old pin first; the five C3 facts stay frozen.
        assert_eq!(
            digest,
            [
                0xa1, 0xec, 0x9c, 0x50, 0x72, 0x05, 0xa1, 0xce, 0xd4, 0xa9, 0x22, 0x59, 0xc6, 0x4c, 0x8f, 0x2c,
                0xd8, 0x04, 0xf6, 0x04, 0x83, 0xba, 0x3f, 0x9a, 0xc4, 0x70, 0x06, 0xb3, 0x15, 0x50, 0xc9, 0xf2,
            ]
        );
        std::println!("NAMED_READY_FACTS={digest:02x?}");
    }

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

    #[test]
    fn m1_pm_roster_argument_selects_only_local_permits_and_clock() {
        for (argument, count) in [
            (M1_PM_NORMAL_ARGUMENT, M1_NORMAL_ROOT_COUNT),
            (M1_PM_SYSTEM_ARGUMENT, M1_SYSTEM_ROOT_COUNT),
        ] {
            assert_eq!(m1_pm_root_count(argument), Some(count));
            assert_eq!(m1_pm_child_start_permit(0, count), None);
            assert_eq!(m1_pm_child_start_permit(count, count), None);
            for root_index in 1..count {
                let permit = m1_pm_child_start_permit(root_index, count)
                    .unwrap()
                    .decode()
                    .unwrap();
                assert_eq!(permit.slot, root_index);
                assert_eq!(permit.kind, HandleType::StartPermit);
            }
            let clock = m1_pm_boot_clock_handle(count).unwrap().decode().unwrap();
            assert_eq!(clock.slot, count);
            assert_eq!(clock.kind, HandleType::Clock);
        }
        assert_eq!(m1_pm_root_count(""), None);
        assert_eq!(m1_pm_root_count("SYSTEM"), None);
        assert_eq!(m1_pm_child_start_permit(1, C3_SYSTEM_ROOT_COUNT), None);
        assert_eq!(m1_pm_boot_clock_handle(C4_SYSTEM_ROOT_COUNT), None);
    }

    #[test]
    fn c4_pm_child_permits_name_ten_slots_without_replacing_live_handles() {
        assert_eq!(C4_PM_LAST_CHILD_PERMIT_SLOT, 10);
        assert_eq!(C4_PM_BOOT_CLOCK_SLOT, 11);
        assert_eq!(C4_PM_INITIAL_HANDLE_COUNT, 12);
        assert_eq!(
            C4_PM_LAST_CHILD_PERMIT_SLOT,
            PM_FIRST_CHILD_PERMIT_SLOT + C4_SYSTEM_ROOT_COUNT - 2
        );
        assert_eq!(C4_PM_LAST_CHILD_PERMIT_SLOT, ASSEMBLER_ROOT_INDEX as u32);
        assert!(C4_PM_INITIAL_HANDLE_COUNT <= crate::boot_root::MAX_INITIAL_HANDLE_ENTRIES);
        // Live seven-root PM still rejects the four new-root indices and keeps clock at slot 7.
        assert_eq!(PM_LAST_CHILD_PERMIT_SLOT, C3_SYSTEM_ROOT_COUNT - 1);
        assert_eq!(PM_BOOT_CLOCK_SLOT, C3_SYSTEM_ROOT_COUNT);
        for root_index in C3_SYSTEM_ROOT_COUNT..C4_SYSTEM_ROOT_COUNT {
            assert_eq!(pm_child_start_permit(root_index), None);
        }
        assert_eq!(
            pm_boot_clock_handle().decode().unwrap().slot,
            PM_BOOT_CLOCK_SLOT
        );
        assert_ne!(C4_PM_BOOT_CLOCK_SLOT, PM_BOOT_CLOCK_SLOT);
        assert_ne!(
            C4_PM_INITIAL_HANDLE_COUNT,
            (PM_BOOT_CLOCK_SLOT + 1) as usize
        );
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn m1_mm_local_contract_keeps_assembler_operations_and_slot_together() {
        for (system, expected_roles) in [
            (true, &[1, 2, 3, 4, 5, 6, 7, 8, 11][..]),
            (false, &[1, 2, 3, 11][..]),
        ] {
            let clients = m1_mm_client_contract(system);
            assert_eq!(
                clients
                    .iter()
                    .map(|client| client.root_role_id)
                    .collect::<std::vec::Vec<_>>(),
                expected_roles,
            );
            for (index, client) in clients.iter().enumerate() {
                assert_eq!(client.operations, m1_mm_client_operations(system)[index]);
                assert_eq!(client.operations.is_empty(), client.endpoint.is_none());
                let expected_operations: &[u32] = match client.root_role_id {
                    3 if system => &[4],
                    1..=3 => &[],
                    4 | 5 => &[1, 3],
                    6 | 7 => &[4],
                    8 => &[4, 5, 6, 7, 8, 9, 10, 11, 12, 13],
                    11 if system => &[4, 5, 6, 7, 8, 14, 15, 16],
                    11 => &[4, 5, 6, 7, 8],
                    _ => unreachable!(),
                };
                assert_eq!(
                    client
                        .operations
                        .iter()
                        .map(|op| op.0)
                        .collect::<std::vec::Vec<_>>(),
                    expected_operations
                );
                let expected_slot = match client.root_role_id {
                    3 if system => Some(M1_AUDIT_MEMORY_CLIENT_SLOT),
                    1..=3 => None,
                    11 => Some(4),
                    _ => Some(4),
                };
                assert_eq!(
                    client.endpoint.map(|handle| handle.decode().unwrap().slot),
                    expected_slot
                );
            }
            let assembler = clients.last().unwrap();
            assert_eq!(assembler.root_role_id, 11);
            assert_eq!(assembler.endpoint.unwrap().decode().unwrap().slot, 4);
            assert_eq!(
                assembler.operations.iter().collect::<std::vec::Vec<_>>(),
                if system { &[4, 5, 6, 7, 8, 14, 15, 16][..] } else { &[4, 5, 6, 7, 8][..] }
                    .iter().copied().map(crate::kernel_abi::OperationId).collect::<std::vec::Vec<_>>()
            );
            assert!(!assembler
                .operations
                .contains(&MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT));
            assert!(!assembler
                .operations
                .contains(&MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW));
        }
        assert_ne!(
            QEMU_M1_NORMAL_MM_CLIENTS[3].operations,
            C3_MM_CLIENT_OPERATIONS[3]
        );
        assert_eq!(
            QEMU_M1_SYSTEM_MM_CLIENTS[8].endpoint,
            Some(assembler_initial_handles()[ASSEMBLER_MEMORY_CLIENT_SLOT as usize])
        );
        assert!(!QEMU_M1_SYSTEM_MM_CLIENTS.iter().any(|client| {
            client.root_role_id == QEMU_VIRT_M1_ROOT_ROLE_IDS[IDENTITY_ROOT_INDEX]
        }));

        let normal = m1_mm_ready_contract_digest(false);
        assert_ne!(normal, [0; 32]);
        assert_ne!(normal, m1_mm_ready_contract_digest(true));
        assert_ne!(normal, mm_ready_contract_digest());
        assert_ne!(normal, c4_mm_ready_contract_digest());
        assert_ne!(
            normal,
            m1_mm_ready_contract_digest_for(true, &QEMU_M1_NORMAL_MM_CLIENTS)
        );
        let mut changed = QEMU_M1_NORMAL_MM_CLIENTS;
        changed[3].root_role_id = 4;
        assert_ne!(normal, m1_mm_ready_contract_digest_for(false, &changed));
        changed = QEMU_M1_NORMAL_MM_CLIENTS;
        changed[3].operations = M1_MM_BULK_OPERATIONS;
        assert_ne!(normal, m1_mm_ready_contract_digest_for(false, &changed));
        changed = QEMU_M1_NORMAL_MM_CLIENTS;
        changed[3].endpoint = RawHandle::new(5, 1, HandleType::Endpoint);
        assert_ne!(normal, m1_mm_ready_contract_digest_for(false, &changed));
    }

    #[test]
    fn c4_pm_child_permits_construct_ten_handles_without_replacing_live_handles() {
        for root_index in 1..C3_SYSTEM_ROOT_COUNT {
            assert_eq!(
                c4_pm_child_start_permit(root_index),
                pm_child_start_permit(root_index)
            );
        }
        for root_index in C3_SYSTEM_ROOT_COUNT..C4_SYSTEM_ROOT_COUNT {
            assert_eq!(pm_child_start_permit(root_index), None);
            let permit = c4_pm_child_start_permit(root_index)
                .unwrap()
                .decode()
                .unwrap();
            assert_eq!(permit.slot, root_index);
            assert_eq!(permit.generation, BOOT_INITIAL_HANDLE_GENERATION);
            assert_eq!(permit.kind, HandleType::StartPermit);
        }
        assert_eq!(c4_pm_child_start_permit(0), None);
        assert_eq!(c4_pm_child_start_permit(C4_SYSTEM_ROOT_COUNT), None);
        let clock = c4_pm_boot_clock_handle().decode().unwrap();
        assert_eq!(clock.slot, C4_PM_BOOT_CLOCK_SLOT);
        assert_eq!(clock.generation, BOOT_INITIAL_HANDLE_GENERATION);
        assert_eq!(clock.kind, HandleType::Clock);
        assert_ne!(c4_pm_boot_clock_handle(), pm_boot_clock_handle());
        assert_eq!(
            pm_boot_clock_handle().decode().unwrap().slot,
            PM_BOOT_CLOCK_SLOT
        );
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
        #[cfg(not(feature = "c4-memory-import"))]
        assert_eq!(
            (MM_BOOT_IMPORT_MAX_WORDS, MM_BOOT_IMPORT_MAX_BYTES),
            (37_448, 299_584)
        );
        #[cfg(feature = "c4-memory-import")]
        assert_eq!(
            (MM_BOOT_IMPORT_MAX_WORDS, MM_BOOT_IMPORT_MAX_BYTES),
            (120_454, 963_632)
        );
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
        assert_eq!(BLOCK_DRIVER_DMA_PAGE_COUNT, 16);
        assert_eq!(BLOCK_DRIVER_MAX_TRANSFER_BYTES, 61440);
        assert_eq!(
            BLOCK_DRIVER_REQUIRED_FEATURES,
            (1 << 32) | (1 << 6) | (1 << 9)
        );
        assert_eq!(BLOCK_DRIVER_FORBIDDEN_FEATURES, 1 << 5);
        assert_eq!(BLOCK_DRIVER_DEVICE_RIGHTS, DEVICE_KNOWN_RIGHTS);
    }

    #[cfg(feature = "boot-handoff")]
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
                C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
                C3_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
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
        assert_eq!(
            C3_MM_CLIENT_OPERATIONS,
            expected.map(|ops| MmSystemMemoryOperations::new(ops).unwrap())
        );
        assert_eq!(
            MM_READY_CONTRACT_DOMAIN,
            b"ScriptOS SYSTEM MM BootRegistry ReadyContract v5\0"
        );
        for operations in expected {
            assert!(mm_system_memory_operations_are_canonical(operations));
        }
        #[cfg(not(feature = "c4-memory-import"))]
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
            changed[index] = MmSystemMemoryOperations::new(&[OperationId(2)]).unwrap();
            assert_ne!(original, mm_ready_contract_digest_with_operations(&changed));
        }
        let mut moved = C3_MM_CLIENT_OPERATIONS;
        moved.swap(3, 5);
        assert_ne!(original, mm_ready_contract_digest_with_operations(&moved));
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn c4_mm_client_operations_extend_the_c3_table_without_replacing_ready() {
        use crate::memory_service::MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW;
        assert_eq!(C4_MM_CLIENT_OPERATIONS.len(), C4_SYSTEM_ROOT_COUNT as usize);
        assert_eq!(
            &C4_MM_CLIENT_OPERATIONS[..C3_SYSTEM_ROOT_COUNT as usize],
            &C3_MM_CLIENT_OPERATIONS[..]
        );
        for index in [IDENTITY_ROOT_INDEX, CREDENTIAL_ROOT_INDEX] {
            assert_eq!(
                C4_MM_CLIENT_OPERATIONS[index],
                MmSystemMemoryOperations::new(&[
                    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW
                ])
                .unwrap()
            );
        }
        assert_eq!(
            C4_MM_CLIENT_OPERATIONS[PACKAGE_ROOT_INDEX]
                .iter()
                .collect::<std::vec::Vec<_>>(),
            [
                crate::kernel_abi::OperationId(4),
                crate::kernel_abi::OperationId(5),
                crate::kernel_abi::OperationId(6),
                crate::kernel_abi::OperationId(7),
                crate::kernel_abi::OperationId(8),
                crate::kernel_abi::OperationId(9), crate::kernel_abi::OperationId(10),
                crate::kernel_abi::OperationId(11), crate::kernel_abi::OperationId(12), crate::kernel_abi::OperationId(13)
            ]
        );
        assert_eq!(
            C4_MM_CLIENT_OPERATIONS[ASSEMBLER_ROOT_INDEX],
            MmSystemMemoryOperations::new(&[crate::kernel_abi::OperationId(4), crate::kernel_abi::OperationId(5),
                crate::kernel_abi::OperationId(6), crate::kernel_abi::OperationId(7), crate::kernel_abi::OperationId(8)]).unwrap()
        );
        for operations in C4_MM_CLIENT_OPERATIONS {
            // Current C4 vocabulary construction is feature-independent. Empty/C3 subsets
            // keep their original operation contents; the exact rows are checked above.
            assert!(operations.fits_vocabulary(16));
            // 13 is an unsupported profile-limit argument, even for empty/old subsets.
            // This does not assert that any row gained operation14..16; exact rows above
            // and the real revision4 rejection test independently bind those facts.
            assert!(!operations.fits_vocabulary(13));
        }
        // Live MM Ready remains the seven-root v5 table until the joint 5.6 generation.
        assert_eq!(
            mm_ready_contract_digest(),
            mm_ready_contract_digest_with_operations(&C3_MM_CLIENT_OPERATIONS)
        );
        assert_ne!(C4_MM_CLIENT_OPERATIONS.len(), C3_MM_CLIENT_OPERATIONS.len());
        assert_eq!(
            C4_MM_READY_CONTRACT_DOMAIN,
            b"ScriptOS SYSTEM MM BootRegistry ReadyContract v7\0"
        );
        let c4 = c4_mm_ready_contract_digest();
        assert_ne!(c4, mm_ready_contract_digest());
        assert_ne!(
            c4,
            mm_ready_contract_digest_with_profile(
                MM_READY_CONTRACT_DOMAIN,
                &QEMU_VIRT_M1_ROOT_ROLE_IDS,
                &C4_MM_CLIENT_OPERATIONS,
                C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
                C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
                C3_BOOT_MEMORY_IMPORT_STREAM_REVISION,
                true,
            )
        );
        assert_eq!(
            c4,
            mm_ready_contract_digest_with_profile(
                C4_MM_READY_CONTRACT_DOMAIN,
                &QEMU_VIRT_M1_ROOT_ROLE_IDS,
                &C4_MM_CLIENT_OPERATIONS,
                C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
                C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
                C4_BOOT_MEMORY_IMPORT_STREAM_REVISION,
                true,
            )
        );
    }

    #[test]
    fn c4_start_after_flattens_the_projected_twelve_edges_without_replacing_generation() {
        assert_eq!(
            C4_DIRECT_DEPENDENCY_MASKS[..C3_SYSTEM_ROOT_COUNT as usize],
            [0, 1, 2, 4, 4, 8, 16]
        );
        assert_eq!(
            C4_DIRECT_DEPENDENCY_MASKS[PACKAGE_ROOT_INDEX],
            PACKAGE_START_AFTER_MASK
        );
        assert_eq!(
            C4_DIRECT_DEPENDENCY_MASKS[IDENTITY_ROOT_INDEX],
            IDENTITY_START_AFTER_MASK
        );
        assert_eq!(
            C4_DIRECT_DEPENDENCY_MASKS[CREDENTIAL_ROOT_INDEX],
            CREDENTIAL_START_AFTER_MASK
        );
        assert_eq!(
            C4_DIRECT_DEPENDENCY_MASKS[ASSEMBLER_ROOT_INDEX],
            ASSEMBLER_START_AFTER_MASK
        );
        assert_eq!(PACKAGE_START_AFTER_MASK, 1u16 << C3_RAW_STORE_ROOT_INDEX);
        assert_eq!(IDENTITY_START_AFTER_MASK, PACKAGE_START_AFTER_MASK);
        assert_eq!(
            CREDENTIAL_START_AFTER_MASK,
            (1u16 << C3_ENTROPY_ROOT_INDEX) | (1u16 << IDENTITY_ROOT_INDEX)
        );
        assert_eq!(
            ASSEMBLER_START_AFTER_MASK,
            (1u16 << PACKAGE_ROOT_INDEX) | (1u16 << C3_RAW_STORE_ROOT_INDEX)
        );
        assert_eq!(
            C4_FLATTENED_START_AFTER,
            [0, 1, 2, 2, 3, 4, 5, 5, 6, 8, 5, 7]
        );
        assert_eq!(&C4_FLATTENED_START_AFTER[..6], &[0, 1, 2, 2, 3, 4]);
        assert!(start_after_masks_are_canonical(&C4_DIRECT_DEPENDENCY_MASKS));
        let mut forward = C4_DIRECT_DEPENDENCY_MASKS;
        forward[PACKAGE_ROOT_INDEX] |= 1u16 << ASSEMBLER_ROOT_INDEX;
        assert!(!start_after_masks_are_canonical(&forward));
        // Live seven-root generation still expands its own profile; this table is not a
        // second kernel dependency authority.
        assert_eq!(C4_START_AFTER_EDGE_COUNT, 12);
        assert_ne!(
            C4_FLATTENED_START_AFTER.len(),
            C3_SYSTEM_ROOT_COUNT as usize - 1
        );
    }

    #[test]
    fn c4_object_layout_extends_the_four_object_rule_without_replacing_generation() {
        assert_eq!(C4_OBJECTS_PER_ROOT, 4);
        assert_eq!(C4_ROOT_OBJECT_COUNT, 44);
        assert_eq!(C4_KERNEL_PLAN_OBJECT_INDEX, 44);
        assert_eq!(C4_KERNEL_IMAGE_OBJECT_INDEX, 45);
        assert_eq!(C4_TOTAL_OBJECT_COUNT, 46);
        assert_eq!(
            C4_ROOT_PLAN_OBJECT_INDICES,
            [0, 4, 8, 12, 16, 20, 24, 28, 32, 36, 40]
        );
        assert_eq!(
            C4_ROOT_CONTEXT_OBJECT_INDICES,
            [1, 5, 9, 13, 17, 21, 25, 29, 33, 37, 41]
        );
        assert_eq!(
            C4_ROOT_HANDLE_OBJECT_INDICES,
            [2, 6, 10, 14, 18, 22, 26, 30, 34, 38, 42]
        );
        assert_eq!(
            C4_ROOT_IMAGE_OBJECT_INDICES,
            [3, 7, 11, 15, 19, 23, 27, 31, 35, 39, 43]
        );
        assert_eq!(
            &C4_ROOT_PLAN_OBJECT_INDICES[..C3_SYSTEM_ROOT_COUNT as usize],
            &[0, 4, 8, 12, 16, 20, 24]
        );
        assert_eq!(
            &C4_ROOT_CONTEXT_OBJECT_INDICES[..C3_SYSTEM_ROOT_COUNT as usize],
            &[1, 5, 9, 13, 17, 21, 25]
        );
        assert_eq!(
            &C4_ROOT_HANDLE_OBJECT_INDICES[..C3_SYSTEM_ROOT_COUNT as usize],
            &[2, 6, 10, 14, 18, 22, 26]
        );
        assert_eq!(
            &C4_ROOT_IMAGE_OBJECT_INDICES[..C3_SYSTEM_ROOT_COUNT as usize],
            &[3, 7, 11, 15, 19, 23, 27]
        );
        assert!(C4_TOTAL_OBJECT_COUNT <= crate::boot_bundle::MAX_BOOT_OBJECTS);
        // Live seven-root assembler still uses its private 30-object layout.
        assert_ne!(
            C4_TOTAL_OBJECT_COUNT,
            C3_SYSTEM_ROOT_COUNT as usize * C4_OBJECTS_PER_ROOT as usize + 2
        );
        assert_ne!(
            C4_KERNEL_PLAN_OBJECT_INDEX,
            C3_SYSTEM_ROOT_COUNT * C4_OBJECTS_PER_ROOT
        );
    }

    #[test]
    fn c4_raw_store_domains_name_four_exclusive_ids_without_replacing_ready() {
        assert_eq!(PACKAGE_RAW_STORE_DOMAIN.raw(), 1);
        assert_eq!(IDENTITY_RAW_STORE_DOMAIN.raw(), 2);
        assert_eq!(CREDENTIAL_RAW_STORE_DOMAIN.raw(), 3);
        assert_eq!(ASSEMBLER_RAW_STORE_DOMAIN.raw(), 4);
        assert_eq!(
            C4_RAW_STORE_CLIENT_DOMAINS,
            [
                PACKAGE_RAW_STORE_DOMAIN,
                IDENTITY_RAW_STORE_DOMAIN,
                CREDENTIAL_RAW_STORE_DOMAIN,
                ASSEMBLER_RAW_STORE_DOMAIN,
            ]
        );
        #[cfg(feature = "boot-handoff")]
        {
            assert_eq!(C3_RAW_STORE_PROVIDER_DOMAINS, []);
            let mut expected_domains =
                C4_RAW_STORE_BOOT_DOMAIN_BINDINGS.map(|binding| binding.domain);
            expected_domains.sort_unstable_by_key(|domain| domain.raw());
            assert_eq!(C4_RAW_STORE_PROVIDER_DOMAINS, expected_domains);
            assert!(raw_store_provider_domains_are_canonical(
                &C4_RAW_STORE_PROVIDER_DOMAINS
            ));
        }
        assert_eq!(
            C4_RAW_STORE_CLIENT_COUNT,
            (C4_SYSTEM_ROOT_COUNT - C3_SYSTEM_ROOT_COUNT) as usize
        );
        assert_eq!(
            C4_RAW_STORE_CLIENT_ROOT_INDICES,
            [
                PACKAGE_ROOT_INDEX,
                IDENTITY_ROOT_INDEX,
                CREDENTIAL_ROOT_INDEX,
                ASSEMBLER_ROOT_INDEX,
            ]
        );
        assert_eq!(C4_RAW_STORE_CLIENT_ROLE_IDS, [8, 9, 10, 11]);
        for (index, root_index) in C4_RAW_STORE_CLIENT_ROOT_INDICES.iter().enumerate() {
            assert_eq!(*root_index, C3_SYSTEM_ROOT_COUNT as usize + index);
            assert_eq!(
                C4_RAW_STORE_CLIENT_ROLE_IDS[index],
                QEMU_VIRT_M1_ROOT_ROLE_IDS[*root_index]
            );
        }
        assert_eq!(QEMU_VIRT_M1_ROOT_ROLE_IDS[PACKAGE_ROOT_INDEX], 8);
        assert_eq!(QEMU_VIRT_M1_ROOT_ROLE_IDS[IDENTITY_ROOT_INDEX], 9);
        assert_eq!(QEMU_VIRT_M1_ROOT_ROLE_IDS[CREDENTIAL_ROOT_INDEX], 10);
        assert_eq!(QEMU_VIRT_M1_ROOT_ROLE_IDS[ASSEMBLER_ROOT_INDEX], 11);
        // Live seven-root Ready still binds no client domains.
        #[cfg(feature = "boot-handoff")]
        {
            assert!(C3_RAW_STORE_BOOT_DOMAIN_BINDINGS.is_empty());
            assert_eq!(C3_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT, 0);
            assert_eq!(C3_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT, 0);
            assert_eq!(C4_RAW_STORE_BOOT_DOMAIN_BINDINGS.len(), 4);
            assert_eq!(C4_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT, 4);
            assert_eq!(C4_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT, 256);
            assert!(raw_store_boot_domain_bindings_are_canonical(
                &C4_RAW_STORE_BOOT_DOMAIN_BINDINGS
            ));
            let expected_ops: [&[crate::kernel_abi::OperationId]; 4] = [
                &PACKAGE_RAW_READ_OPERATIONS,
                &IDENTITY_RAW_READ_OPERATIONS,
                &CREDENTIAL_RAW_READ_OPERATIONS,
                &ASSEMBLER_RAW_OPERATIONS,
            ];
            for (index, binding) in C4_RAW_STORE_BOOT_DOMAIN_BINDINGS.iter().enumerate() {
                assert_eq!(binding.root_role_id, C4_RAW_STORE_CLIENT_ROLE_IDS[index]);
                assert_eq!(binding.domain, C4_RAW_STORE_CLIENT_DOMAINS[index]);
                assert_eq!(
                    binding.operation_mask,
                    raw_store_boot_operation_mask(expected_ops[index]).unwrap()
                );
                for operation in RAW_STORE_SERVICE_OPERATIONS {
                    assert_eq!(
                        binding.allows_operation(operation),
                        expected_ops[index].contains(&operation)
                    );
                }
            }
            assert!(!ASSEMBLER_RAW_OPERATIONS
                .contains(&crate::raw_store_service::RAW_STORE_OPERATION_RELEASE_OBJECT));
            let mut live = blake3::Hasher::new();
            hash_raw_store_boot_domain_policy(&mut live, &C3_RAW_STORE_BOOT_DOMAIN_BINDINGS);
            let mut next = blake3::Hasher::new();
            hash_raw_store_boot_domain_policy(&mut next, &C4_RAW_STORE_BOOT_DOMAIN_BINDINGS);
            assert_ne!(*live.finalize().as_bytes(), *next.finalize().as_bytes());
            assert_eq!(
                C4_RAW_STORE_READY_CONTRACT_DOMAIN,
                b"ScriptOS Persistent RawStore ReadyContract v8\0"
            );
            let c4 = c4_raw_store_ready_contract_digest();
            assert_ne!(c4, raw_store_ready_contract_digest());
            assert_eq!(
                raw_store_ready_contract_digest(),
                raw_store_ready_contract_digest_with(
                    RAW_STORE_READY_CONTRACT_DOMAIN,
                    &C3_RAW_STORE_BOOT_DOMAIN_BINDINGS,
                    C3_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT,
                    C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
                    C3_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
                )
            );
            assert_ne!(
                c4,
                raw_store_ready_contract_digest_with(
                    RAW_STORE_READY_CONTRACT_DOMAIN,
                    &C4_RAW_STORE_BOOT_DOMAIN_BINDINGS,
                    C4_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT,
                    C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
                    C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
                )
            );
        }
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn m1_package_ready_binds_its_consumed_roles_and_raw_binding() {
        use crate::boot_policy::{
            M1RawStoreCallerBinding, M1RawStorePolicyProfile, M1_RAW_STORE_CALLERS,
        };
        let rows: [M1RawStoreCallerBinding; 9] =
            core::array::from_fn(|index| M1RawStoreCallerBinding {
                caller: M1_RAW_STORE_CALLERS[index],
                domain: RawStoreDomainId::new(100 + index as u64).unwrap(),
                operation_mask: if index == 0 { 7 } else { 1 << index },
            });
        let make = |rows: &[M1RawStoreCallerBinding; 9], roles: [u64; 4]| {
            M1RawStoreRootBuildProfile::new(
                M1RawStorePolicyProfile::new(rows).unwrap(),
                roles[0],
                roles[1],
                roles[2],
                roles[3],
                2,
                11,
            )
            .unwrap()
        };
        let original = m1_package_ready_contract_digest(make(&rows, [77, 83, 19, 41]));
        assert_ne!(original, [0; 32]);
        assert_ne!(original, package_ready_contract_digest());
        for (workspace, role) in [(3, 11), (2, 12)] {
            let changed = M1RawStoreRootBuildProfile::new(
                M1RawStorePolicyProfile::new(&rows).unwrap(), 77, 83, 19, 41, workspace, role,
            ).unwrap();
            assert_ne!(original, m1_package_ready_contract_digest(changed));
        }
        for roles in [[78, 83, 19, 41], [77, 83, 20, 41], [77, 83, 19, 42]] {
            assert_ne!(
                original,
                m1_package_ready_contract_digest(make(&rows, roles))
            );
        }
        let mut other = rows;
        other[0].domain = RawStoreDomainId::new(300).unwrap();
        assert_ne!(
            original,
            m1_package_ready_contract_digest(make(&other, [77, 83, 19, 41]))
        );
        other = rows;
        other[0].operation_mask = 3;
        assert_ne!(
            original,
            m1_package_ready_contract_digest(make(&other, [77, 83, 19, 41]))
        );
        // Unrelated RawStore consumers do not expand Package's local service contract.
        for index in 1..rows.len() {
            other = rows;
            other[index].domain = RawStoreDomainId::new(300).unwrap();
            other[index].operation_mask = 7;
            assert_eq!(
                original,
                m1_package_ready_contract_digest(make(&other, [77, 83, 19, 41]))
            );
        }
        assert_eq!(
            original,
            m1_package_ready_contract_digest(make(&rows, [77, 84, 19, 41]))
        );
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn m1_system_assembler_ready_binds_only_its_consumed_roles_and_raw_binding() {
        use crate::boot_policy::{
            M1RawStoreCallerBinding, M1RawStorePolicyProfile, M1_RAW_STORE_CALLERS,
        };
        let rows: [M1RawStoreCallerBinding; 9] =
            core::array::from_fn(|index| M1RawStoreCallerBinding {
                caller: M1_RAW_STORE_CALLERS[index],
                domain: RawStoreDomainId::new(100 + index as u64).unwrap(),
                operation_mask: if index == 3 { 511 } else { 1 },
            });
        let make = |rows: &[M1RawStoreCallerBinding; 9], roles: [u64; 4]| {
            M1RawStoreRootBuildProfile::new(
                M1RawStorePolicyProfile::new(rows).unwrap(),
                roles[0],
                roles[1],
                roles[2],
                roles[3],
                2,
                11,
            )
            .unwrap()
        };
        let original = m1_system_assembler_ready_contract_digest(make(&rows, [77, 83, 19, 41]));
        assert_ne!(original, [0; 32]);
        assert_ne!(original, assembler_ready_contract_digest());
        for roles in [[78, 83, 19, 41], [77, 83, 20, 41], [77, 83, 19, 42]] {
            assert_ne!(
                original,
                m1_system_assembler_ready_contract_digest(make(&rows, roles))
            );
        }
        for (domain, mask) in [(300, 511), (103, 255)] {
            let mut other = rows;
            other[3].domain = RawStoreDomainId::new(domain).unwrap();
            other[3].operation_mask = mask;
            assert_ne!(
                original,
                m1_system_assembler_ready_contract_digest(make(&other, [77, 83, 19, 41]))
            );
        }
        for index in 0..rows.len() {
            if index == 3 {
                continue;
            }
            let mut other = rows;
            other[index].domain = RawStoreDomainId::new(300).unwrap();
            other[index].operation_mask = 3;
            assert_eq!(
                original,
                m1_system_assembler_ready_contract_digest(make(&other, [77, 83, 19, 41]))
            );
        }
        assert_eq!(
            original,
            m1_system_assembler_ready_contract_digest(make(&rows, [77, 84, 19, 41]))
        );
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn m1_raw_store_ready_binds_pre_elf_roles_and_all_nine_caller_rows() {
        use crate::boot_policy::{
            M1RawStoreCallerBinding, M1RawStorePolicyProfile, M1RawStoreRootBuildProfile,
            M1_RAW_STORE_CALLERS,
        };
        use crate::raw_store::RawStoreDomainId;

        let raw_domains = [509, 731, 211, 907, 103, 613, 307, 809, 401];
        let rows: [M1RawStoreCallerBinding; 9] =
            core::array::from_fn(|index| M1RawStoreCallerBinding {
                caller: M1_RAW_STORE_CALLERS[index],
                domain: RawStoreDomainId::new(raw_domains[index]).unwrap(),
                operation_mask: 1 << index,
            });
        let make_profile = |bindings: &[M1RawStoreCallerBinding; 9],
                            provider: u64,
                            audit: u64,
                            package: u64,
                            assembler: u64| {
            M1RawStoreRootBuildProfile::new(
                M1RawStorePolicyProfile::new(bindings).unwrap(),
                provider,
                audit,
                package,
                assembler,
                2,
                11,
            )
            .unwrap()
        };
        let original_profile = make_profile(&rows, 77, 83, 19, 41);
        let original = m1_raw_store_ready_contract_digest(original_profile);
        assert_ne!(original, [0; 32]);
        assert_eq!(
            M1_RAW_STORE_READY_CONTRACT_DOMAIN,
            b"ScriptOS RawStore ReadyContract v10\0"
        );
        assert_eq!(M1RawStoreRootBuildProfile::STAGING_SLOT_COUNT, 9);
        assert_eq!(M1RawStoreRootBuildProfile::STAGING_PAGE_COUNT, 576);

        let mut expected = blake3::Hasher::new();
        expected.update(M1_RAW_STORE_READY_CONTRACT_DOMAIN);
        expected.update(&raw_store_ready_contract_digest_with(
            M1_RAW_STORE_READY_CONTRACT_DOMAIN,
            &original_profile.boot_bindings(),
            576,
            C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
            C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
        ));
        expected.update(&77u64.to_le_bytes());
        expected.update(&2u64.to_le_bytes());
        expected.update(&11u64.to_le_bytes());
        expected.update(&9u32.to_le_bytes());
        for binding in rows {
            expected.update(&[binding.caller as u8]);
            expected.update(&binding.domain.raw().to_le_bytes());
            expected.update(&binding.operation_mask.to_le_bytes());
        }
        assert_eq!(original, *expected.finalize().as_bytes());

        for (workspace, role) in [(3, 11), (2, 12)] {
            let changed = M1RawStoreRootBuildProfile::new(
                original_profile.raw_store(), 77, 83, 19, 41, workspace, role,
            ).unwrap();
            assert_ne!(original, m1_raw_store_ready_contract_digest(changed));
        }

        for roles in [
            [78, 83, 19, 41],
            [77, 84, 19, 41],
            [77, 83, 20, 41],
            [77, 83, 19, 42],
        ] {
            assert_ne!(
                original,
                m1_raw_store_ready_contract_digest(make_profile(
                    &rows, roles[0], roles[1], roles[2], roles[3]
                ))
            );
        }

        for index in 0..rows.len() {
            let mut changed_domain = rows;
            changed_domain[index].domain = RawStoreDomainId::new(1000 + index as u64).unwrap();
            assert_ne!(
                original,
                m1_raw_store_ready_contract_digest(make_profile(&changed_domain, 77, 83, 19, 41)),
                "domain row {index} must be Ready-bound"
            );

            let mut changed_mask = rows;
            changed_mask[index].operation_mask = 3;
            assert_ne!(
                original,
                m1_raw_store_ready_contract_digest(make_profile(&changed_mask, 77, 83, 19, 41)),
                "operation row {index} must be Ready-bound"
            );
        }
        assert_ne!(
            raw_store_ready_contract_digest(),
            c4_raw_store_ready_contract_digest()
        );
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn raw_store_ready_policy_binds_exact_role_domain_and_operations() {
        use crate::kernel_abi::OperationId;
        use crate::raw_store::RawStoreDomainId;
        let binding = RawStoreBootDomainBinding {
            root_role_id: 91,
            domain: RawStoreDomainId::new(2).unwrap(),
            operation_mask: raw_store_boot_operation_mask(&IDENTITY_RAW_READ_OPERATIONS).unwrap(),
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
                operation_mask: raw_store_boot_operation_mask(&[
                    OperationId(1),
                    OperationId(2),
                    OperationId(4),
                ])
                .unwrap(),
                ..binding
            },
            RawStoreBootDomainBinding {
                operation_mask: raw_store_boot_operation_mask(&RAW_STORE_SERVICE_OPERATIONS)
                    .unwrap(),
                ..binding
            },
        ] {
            assert_ne!(original, digest(&[changed]));
        }
        assert_ne!(original, digest(&[]));
        // Independent C4 preimage keeps the original domain policy wire order across the
        // pointer-free representation change: three read-only domains, then assembler 1..9.
        let mut c4_expected = blake3::Hasher::new();
        c4_expected.update(&2u32.to_le_bytes());
        c4_expected.update(&4u64.to_le_bytes());
        for (role, domain, count) in [(8u64, 1u64, 3u64), (9, 2, 3), (10, 3, 3), (11, 4, 9)] {
            for value in [role, domain, count] {
                c4_expected.update(&value.to_le_bytes());
            }
            for operation in 1..=count as u32 {
                c4_expected.update(&operation.to_le_bytes());
            }
        }
        assert_eq!(
            digest(&C4_RAW_STORE_BOOT_DOMAIN_BINDINGS),
            *c4_expected.finalize().as_bytes()
        );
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
            assert_eq!(C4_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT, 4);
            assert_eq!(C4_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT, 256);
        }
        assert_eq!(RAW_STORE_BLOCK_READ_PROFILE_KEY.raw(), 1);
        assert_eq!(RAW_STORE_BLOCK_WRITE_PROFILE_KEY.raw(), 2);
        assert_eq!(RAW_STORE_BLOCK_BUFFER_PAGE_COUNT, 15);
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
