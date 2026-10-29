//! Canonical eleven-root test machine generation for QEMU `virt`.
//!
//! This file is deliberately a typed Rust input rather than a disk/runtime configuration. The
//! formal C3 artifact and the raw-image builder include this exact source. It contains only a
//! public test trust root; the matching signing key is an external builder input and must never be
//! committed or embedded.

use shared::block_service::{
    BLOCK_SERVICE_INTERFACE_ID, BLOCK_SERVICE_INTERFACE_REVISION,
    BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE, BLOCK_SERVICE_OPERATION_FLUSH,
    BLOCK_SERVICE_OPERATION_READ, BLOCK_SERVICE_OPERATION_SET_ID, BLOCK_SERVICE_OPERATION_WRITE,
};
use shared::boot_kernel::{
    KernelBootstrapPlacementProfile, KernelBootstrapPlacementWindow, KernelDeviceApertureProfile,
};
use shared::boot_policy::{
    MachineBulkBufferMode, MachineBulkBufferWindowProfile, MachineDevicePolicyProfile,
    MachineDriverDmaWindowProfile, MachineEndpointPolicyProfile, MachineFacetPolicyProfile,
    MachineHandlePublicationProfile, MachineInitialHandlePolicy, MachineSystemLaunchIssuerProfile,
};
use shared::boot_root::{
    BootHandleSourceKind, InitialHandleIntent, MAX_ROOT_IMAGE_MAPPINGS, NO_ROOT_INDEX,
};
use shared::boot_slot::TrustedBootKey;
use shared::build_provenance::TrustedProvenanceKey;
use shared::device_gateway::{DeviceClass, DmaDirection, DmaIsolation, PinnedDmaKind};
use shared::entropy_source::{
    ENTROPY_SOURCE_INTERFACE_ID, ENTROPY_SOURCE_INTERFACE_REVISION,
    ENTROPY_SOURCE_OPERATION_FILL_BATCH, ENTROPY_SOURCE_OPERATION_SET_ID,
};
use shared::invocation_policy::{
    BulkTerminalDisposition, InvocationAttachmentPolicyProfile, InvocationBudgetProfile,
    InvocationCallKind, InvocationPolicyDecisionProfile, InvocationPolicyRuleProfile,
    InvocationTransferModeSet,
};
use shared::kernel_abi::{
    HandleType, InvokeMode, AUDIT_STREAM_INTERFACE_ID, AUDIT_STREAM_INTERFACE_REVISION,
    AUDIT_STREAM_KNOWN_RIGHTS, BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
    BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION, BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
    BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE, C3_MEMORY_CONTROL_INTERFACE_ID,
    C3_MEMORY_CONTROL_INTERFACE_REVISION, C3_MEMORY_CONTROL_KNOWN_RIGHTS,
    C4_MEMORY_CONTROL_INTERFACE_ID, C4_MEMORY_CONTROL_INTERFACE_REVISION,
    C4_MEMORY_CONTROL_KNOWN_RIGHTS, CLOCK_RIGHT_READ_NOW, ENDPOINT_RIGHT_RECEIVE,
    ENDPOINT_RIGHT_WAIT_RECEIVE, MEMORY_CONTROL_PAGE_BYTES, PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
    PROCESS_SELF_INTERFACE_ID, PROCESS_SELF_INTERFACE_REVISION,
};
use shared::machine_generation::{MachineBootRange, MachineGenerationManifest};
use shared::memory_service::{
    C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION, C3_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
    C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION, C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
    MM_DEVICE_LAYOUT_MAX_BYTES, MM_SYSTEM_MEMORY_INTERFACE_ID,
    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
    MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT,
    MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
};
use shared::platform_resource::{
    PlatformInterruptDigestInput, PlatformResourceDigestInput, PlatformResourceDigestKind,
};
use shared::random_service::{
    RANDOM_MAX_REQUEST_BYTES, RANDOM_SERVICE_INTERFACE_ID, RANDOM_SERVICE_INTERFACE_REVISION,
    RANDOM_SERVICE_OPERATION_DESCRIBE_STATE, RANDOM_SERVICE_OPERATION_FILL,
};
use shared::raw_store_service::{
    RAW_STORE_OPERATION_ABORT_OBJECT_PUT, RAW_STORE_OPERATION_BEGIN_OBJECT_PUT,
    RAW_STORE_OPERATION_COMMIT_OBJECT_PUT, RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF,
    RAW_STORE_OPERATION_DESCRIBE_CAPACITY, RAW_STORE_OPERATION_DESCRIBE_PHYSICAL_HEADROOM,
    RAW_STORE_OPERATION_DESCRIBE_SESSION, RAW_STORE_OPERATION_PROBE_READY,
    RAW_STORE_OPERATION_READ_OBJECT_RANGE, RAW_STORE_OPERATION_READ_REF,
    RAW_STORE_OPERATION_RELEASE_OBJECT, RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK,
    RAW_STORE_SERVICE_INTERFACE_ID, RAW_STORE_SERVICE_INTERFACE_REVISION,
    RAW_STORE_SERVICE_OPERATION_SET_ID,
};
use shared::system_boot::{
    AUDIT_BOOT_CLOCK_SLOT, AUDIT_INITIAL_HANDLE_COUNT, AUDIT_PROCESS_SELF_SLOT, AUDIT_STREAM_SLOT,
    BLOCK_DRIVER_BOOT_CLOCK_SLOT, BLOCK_DRIVER_DEVICE_RIGHTS, BLOCK_DRIVER_DEVICE_SLOT,
    BLOCK_DRIVER_MEMORY_CLIENT_RIGHTS, BLOCK_DRIVER_MEMORY_ENDPOINT_SLOT,
    BLOCK_DRIVER_PROCESS_SELF_SLOT, BLOCK_DRIVER_SERVICE_ENDPOINT_SLOT,
    BLOCK_DRIVER_SERVICE_PROVIDER_RIGHTS, C3_BLOCK_DRIVER_ROOT_INDEX, C3_ENTROPY_ROOT_INDEX,
    C3_MM_ROOT_INDEX, C3_RAW_STORE_ROOT_INDEX, C3_RNG_DRIVER_ROOT_INDEX, C4_PM_BOOT_CLOCK_SLOT,
    C4_PM_INITIAL_HANDLE_COUNT, C4_PM_LAST_CHILD_PERMIT_SLOT, ENTROPY_BOOT_CLOCK_SLOT,
    ENTROPY_INITIAL_HANDLE_COUNT, ENTROPY_MEMORY_CLIENT_RIGHTS, ENTROPY_MEMORY_CLIENT_SLOT,
    ENTROPY_PROCESS_SELF_RIGHTS, ENTROPY_PROCESS_SELF_SLOT, ENTROPY_RANDOM_BUFFER_RIGHTS,
    ENTROPY_RANDOM_CALL_DEADLINE_TICKS, ENTROPY_RANDOM_CPU_TICKS,
    ENTROPY_RANDOM_MAX_OPERATION_UNITS, ENTROPY_RANDOM_PROVIDER_RIGHTS,
    ENTROPY_RANDOM_PROVIDER_SLOT, ENTROPY_RANDOM_QUEUE_UNITS, ENTROPY_SOURCE_BATCH_DEADLINE_TICKS,
    ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS, ENTROPY_SOURCE_BULK_MODE,
    ENTROPY_SOURCE_BULK_OPERATION_BUDGET, ENTROPY_SOURCE_BULK_PAGE_COUNT,
    ENTROPY_SOURCE_BULK_PROFILE_KEY, ENTROPY_SOURCE_CLIENT_RIGHTS, ENTROPY_SOURCE_CLIENT_SLOT,
    ENTROPY_SOURCE_QUEUE_UNITS, MM_BOOT_CLOCK_SLOT, MM_BOOT_MEMORY_HANDOFF_SLOT,
    MM_MEMORY_CONTROL_SLOT, MM_PROCESS_SELF_SLOT, MM_SYSTEM_MEMORY_ENDPOINT_SLOT,
    PM_BOOT_CLOCK_SLOT, PM_FIRST_CHILD_PERMIT_SLOT, PM_LAST_CHILD_PERMIT_SLOT,
    PM_PROCESS_SELF_SLOT, RAW_STORE_BLOCK_CLIENT_RIGHTS, RAW_STORE_BLOCK_ENDPOINT_SLOT,
    RAW_STORE_BLOCK_READ_PROFILE_KEY, RAW_STORE_BLOCK_WRITE_PROFILE_KEY, RAW_STORE_BOOT_CLOCK_SLOT,
    RAW_STORE_INITIAL_HANDLE_COUNT, RAW_STORE_MEMORY_CLIENT_RIGHTS, RAW_STORE_MEMORY_ENDPOINT_SLOT,
    RAW_STORE_PROCESS_SELF_RIGHTS, RAW_STORE_PROCESS_SELF_SLOT, RAW_STORE_SERVICE_ENDPOINT_SLOT,
    RAW_STORE_SERVICE_PROVIDER_RIGHTS, RNG_DRIVER_BOOT_CLOCK_SLOT, RNG_DRIVER_DEVICE_RIGHTS,
    RNG_DRIVER_DEVICE_SLOT, RNG_DRIVER_MEMORY_CLIENT_RIGHTS, RNG_DRIVER_MEMORY_ENDPOINT_SLOT,
    RNG_DRIVER_PROCESS_SELF_SLOT, RNG_DRIVER_SOURCE_ENDPOINT_SLOT,
    RNG_DRIVER_SOURCE_PROVIDER_RIGHTS,
};
use shared::{
    identity_service as identity, package_catalog_service as package_catalog, system_boot as boot,
};

mod generated_profile {
    include!("qemu-virt-m1-profile.rs");
}

pub const MACHINE_POLICY_EPOCH: u64 = 8;
pub const LOGICAL_BLOCK_BYTES: u32 = 512;
/// The historical C3 image keeps its 31 MiB normal store.
pub const RAW_IMAGE_BYTES: u64 = 96 * 1024 * 1024;
/// M1's durable Audit and mixed Assembly/Selection history need room for a second boot.
/// The protected prefix and two 32 MiB slots are unchanged; normal RawStore gets 63 MiB.
pub const M1_RAW_IMAGE_BYTES: u64 = 128 * 1024 * 1024;
pub const CANDIDATE_ATTEMPT_CEILING: u32 = 3;
/// A finite 120-second window from the common launch seal through all eleven root admissions
/// (the same 4x step as C3's 10s to 30s). This covers Frozen and the PM/MM startup handshake;
/// individual StartCommit calls never refresh it. It is independent of MM's per-invocation
/// execution budget.
// §423 emulation launch-timeout widening x10 (user-authorized 2026-10-02).
pub const SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS: u64 = 12000 * BOOT_MONOTONIC_TICKS_PER_SECOND;
/// Per-root virtual-layout policy shared by every current C3 SYSTEM root.
pub const C3_LAYOUT_WINDOW_START: u64 = 0x0000_8000_0000;
pub const C3_LAYOUT_WINDOW_END: u64 = 0x0000_C000_0000;
pub const C3_MAX_STACK_RANDOM_PADDING: u64 = 0x100;

/// Exact deployment contract for the `mm-v4.1` initial table. These values are signed plan and
/// machine-policy inputs; they are not global Native ABI slots or runtime-minted authority.
pub const MM_GRANT_POLICY_REVISION: u32 = 4;
pub const AUDIT_GRANT_POLICY_REVISION: u32 = 1;
pub const AUDIT_PROCESS_SELF_OPERATION_BUDGET: u64 = 1;
pub const AUDIT_BOOT_CLOCK_OPERATION_BUDGET: u64 = 1;
pub const AUDIT_STREAM_OPERATION_BUDGET: u64 = 1;
pub const MM_SYSTEM_MEMORY_RESOURCE_KEY: u64 = 0x534f_534d_5052_5201;
pub const MM_SYSTEM_MEMORY_ENDPOINT_QUEUE_UNITS: u32 = 4;
pub const MM_PROCESS_SELF_OPERATION_BUDGET: u64 = 6 * core::mem::size_of::<u64>() as u64;
pub const MM_MEMORY_CONTROL_OPERATION_BUDGET: u64 =
    MM_DEVICE_LAYOUT_MAX_BYTES / MEMORY_CONTROL_PAGE_BYTES;
pub const MM_BOOT_CLOCK_OPERATION_BUDGET: u64 = 1;
pub const C4_MM_GRANT_POLICY_REVISION: u32 = 5;
pub const C4_MM_PROCESS_SELF_OPERATION_BUDGET: u64 = 120;
pub const C4_MM_MEMORY_CONTROL_OPERATION_BUDGET: u64 = 1 << 26;
pub const PM_GRANT_POLICY_REVISION: u32 = 2;
/// Ten child permits and the relocated clock use the eleven-root grant-table revision.
/// This is not a PM Ready domain bump:
/// `pm_ready_contract_digest` still hashes only the v1 domain.
pub const C4_PM_GRANT_POLICY_REVISION: u32 = 3;
const _: () = assert!(C4_PM_GRANT_POLICY_REVISION != PM_GRANT_POLICY_REVISION);
/// The four/nine-root M1 PM table has a different signed shape from both earlier tables.
pub const M1_PM_GRANT_POLICY_REVISION: u32 = 4;
/// QEMU formal startup keeps the existing finite launch window for each local PM generation.
pub const M1_PM_LAUNCH_TIMEOUT_TICKS: u64 = 12000 * BOOT_MONOTONIC_TICKS_PER_SECOND;
pub const M1_PM_HANDLE_DEADLINE_WINDOW_TICKS: u64 = u64::MAX / 2;
const _: () = assert!(
    M1_PM_GRANT_POLICY_REVISION != C4_PM_GRANT_POLICY_REVISION
        && M1_PM_GRANT_POLICY_REVISION != PM_GRANT_POLICY_REVISION
        && M1_PM_LAUNCH_TIMEOUT_TICKS != 0
        && M1_PM_HANDLE_DEADLINE_WINDOW_TICKS != 0
);
pub const PM_PROCESS_SELF_OPERATION_BUDGET: u64 = 1;
pub const PM_BOOT_CLOCK_OPERATION_BUDGET: u64 = 1;
pub const MM_SYSTEM_MEMORY_PROVIDER_OPERATION_BUDGET: u64 = 1;
pub const BLOCK_DRIVER_GRANT_POLICY_REVISION: u32 = 2;
pub const BLOCK_DRIVER_SERVICE_RESOURCE_KEY: u64 = 0x534f_5342_4c4b_5201;
pub const BLOCK_DRIVER_DEVICE_RESOURCE_KEY: u64 = 0x534f_5342_4c4b_4401;
pub use shared::system_boot::BLOCK_DRIVER_SERVICE_ENDPOINT_QUEUE_UNITS;
pub const BLOCK_DRIVER_PROCESS_SELF_OPERATION_BUDGET: u64 = 1;
pub const BLOCK_DRIVER_SERVICE_PROVIDER_OPERATION_BUDGET: u64 = 1;
pub const BLOCK_DRIVER_BOOT_CLOCK_OPERATION_BUDGET: u64 = 1;
pub const BLOCK_DRIVER_DEVICE_OPERATION_BUDGET: u64 = 1;
pub const BLOCK_DRIVER_MEMORY_CLIENT_OPERATION_BUDGET: u64 = 1;
pub const BLOCK_DRIVER_DEVICE_ACTIVATION_POLICY_REVISION: u64 = 1;
pub use shared::system_boot::{
    BLOCK_DRIVER_DMA_BUFFER_DEADLINE_WINDOW_TICKS, BLOCK_DRIVER_DMA_BUFFER_OPERATION_BUDGET,
};
pub const RNG_DRIVER_GRANT_POLICY_REVISION: u32 = 2;
pub const RNG_DRIVER_SOURCE_RESOURCE_KEY: u64 = 0x534f_5345_4e54_5201;
pub const RNG_DRIVER_DEVICE_RESOURCE_KEY: u64 = 0x534f_5352_4e47_4401;
pub const RNG_DRIVER_SOURCE_ENDPOINT_QUEUE_UNITS: u32 = 2;
pub const RNG_DRIVER_PROCESS_SELF_OPERATION_BUDGET: u64 = 1;
pub const RNG_DRIVER_SOURCE_PROVIDER_OPERATION_BUDGET: u64 = 1;
pub const RNG_DRIVER_BOOT_CLOCK_OPERATION_BUDGET: u64 = 1;
pub const RNG_DRIVER_DEVICE_OPERATION_BUDGET: u64 = 1;
pub const RNG_DRIVER_MEMORY_CLIENT_OPERATION_BUDGET: u64 = 1;
pub const RNG_DRIVER_DEVICE_ACTIVATION_POLICY_REVISION: u64 = 1;
pub const RNG_DRIVER_DMA_BUFFER_OPERATION_BUDGET: u64 = 1;
pub const RNG_DRIVER_DMA_BUFFER_DEADLINE_WINDOW_TICKS: u64 =
    SYSTEM_ROOT_HANDLE_DEADLINE_WINDOW_TICKS;
pub const RAW_STORE_GRANT_POLICY_REVISION: u32 = 2;
pub const RAW_STORE_SERVICE_RESOURCE_KEY: u64 = 0x534f_5352_4157_5201;
pub use shared::system_boot::RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS;
pub const RAW_STORE_PROCESS_SELF_OPERATION_BUDGET: u64 = 1;
pub const RAW_STORE_SERVICE_PROVIDER_OPERATION_BUDGET: u64 = 1;
pub const RAW_STORE_BOOT_CLOCK_OPERATION_BUDGET: u64 = 1;
pub const RAW_STORE_BLOCK_CLIENT_OPERATION_BUDGET: u64 = 1;
pub const RAW_STORE_MEMORY_CLIENT_OPERATION_BUDGET: u64 = 1;
pub use shared::system_boot::{
    RAW_STORE_BLOCK_BUFFER_DEADLINE_WINDOW_TICKS, RAW_STORE_BLOCK_BUFFER_OPERATION_BUDGET,
};

pub const MM_SYSTEM_MEMORY_INVOCATION_POLICY_ID: u64 = 0x534f_534d_5052_5001;
pub const MM_SYSTEM_MEMORY_TRAMPOLINE_ID: u64 = 0x534f_534d_5052_5401;
pub const PM_START_RESOURCE_KEY: u64 = 0x534f_5350_5253_5201;
pub const PM_START_INVOCATION_POLICY_ID: u64 = 0x534f_5350_5253_5001;
pub const PM_START_TRAMPOLINE_ID: u64 = 0x534f_5350_5253_5401;
pub const PM_START_ENDPOINT_QUEUE_UNITS: u32 = 1;
pub const NAMESPACE_SERVICE_RESOURCE_KEY: u64 = 0x534f_534e_5350_5201;
pub const NAMESPACE_INVOCATION_POLICY_ID: u64 = 0x534f_534e_5350_5001;
pub const NAMESPACE_TRAMPOLINE_ID: u64 = 0x534f_534e_5350_5401;
pub const NAMESPACE_ENDPOINT_QUEUE_UNITS: u32 = 1;
pub const NAMESPACE_MAX_CALL_TICKS: u64 = shared::namespace::MAX_CALL_TICKS;
pub const NAMESPACE_CPU_RESERVATION_TICKS: u64 = 25_000_000_000;
pub const BLOCK_DRIVER_SERVICE_INVOCATION_POLICY_ID: u64 = 0x534f_5342_4c4b_5001;
pub const BLOCK_DRIVER_SERVICE_TRAMPOLINE_ID: u64 = 0x534f_5342_4c4b_5401;
pub const RNG_DRIVER_SOURCE_INVOCATION_POLICY_ID: u64 = 0x534f_5352_4e47_5001;
pub const RNG_DRIVER_SOURCE_TRAMPOLINE_ID: u64 = 0x534f_5352_4e47_5401;
pub const RAW_STORE_SERVICE_INVOCATION_POLICY_ID: u64 = 0x534f_5352_4157_5001;
pub const RAW_STORE_SERVICE_TRAMPOLINE_ID: u64 = 0x534f_5352_4157_5401;
pub const BOOT_CLOCK_FACET_POLICY_ID: u64 = 0x534f_5343_4c4b_4601;

/// Eleven-root artifact inputs. The generated profile below binds their complete projection.
pub const IDENTITY_SERVICE_RESOURCE_KEY: u64 = 0x534f_5349_4445_5201;
pub const IDENTITY_INVOCATION_POLICY_ID: u64 = 0x534f_5349_4445_5001;
pub const IDENTITY_TRAMPOLINE_ID: u64 = 0x534f_5349_4445_5401;
pub static IDENTITY_ENDPOINT_POLICY: MachineEndpointPolicyProfile = MachineEndpointPolicyProfile {
    operation_set_id: identity::OPERATION_SET_ID,
    invocation_policy_id: IDENTITY_INVOCATION_POLICY_ID,
    trampoline_id: IDENTITY_TRAMPOLINE_ID,
    rules: &boot::IDENTITY_INVOCATION_RULES,
};
pub const IDENTITY_INITIAL_HANDLE_INTENTS: [InitialHandleIntent;
    boot::IDENTITY_INITIAL_HANDLE_COUNT] = [
    InitialHandleIntent {
        target_slot: boot::IDENTITY_PROCESS_SELF_SLOT,
        source_kind: BootHandleSourceKind::ProcessSelf,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: PROCESS_SELF_INTERFACE_REVISION,
        rights: boot::IDENTITY_PROCESS_SELF_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: PROCESS_SELF_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: boot::IDENTITY_PROVIDER_SLOT,
        source_kind: BootHandleSourceKind::EndpointProvider,
        resource_key: IDENTITY_SERVICE_RESOURCE_KEY,
        source_root_index: boot::IDENTITY_ROOT_INDEX as u32,
        interface_revision: identity::INTERFACE_REVISION,
        rights: boot::IDENTITY_PROVIDER_RIGHTS,
        operation_budget: boot::IDENTITY_QUEUE_UNITS as u64,
        delegation_depth: 0,
        resource_units: boot::IDENTITY_QUEUE_UNITS,
        interface_id: identity::INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: boot::IDENTITY_CLOCK_SLOT,
        source_kind: BootHandleSourceKind::BootMonotonicClock,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
        rights: CLOCK_RIGHT_READ_NOW,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: boot::IDENTITY_RAW_CLIENT_SLOT,
        source_kind: BootHandleSourceKind::EndpointClient,
        resource_key: RAW_STORE_SERVICE_RESOURCE_KEY,
        source_root_index: C3_RAW_STORE_ROOT_INDEX,
        interface_revision: RAW_STORE_SERVICE_INTERFACE_REVISION,
        rights: boot::IDENTITY_CLIENT_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS,
        interface_id: RAW_STORE_SERVICE_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: boot::IDENTITY_MEMORY_CLIENT_SLOT,
        source_kind: BootHandleSourceKind::EndpointClient,
        resource_key: MM_SYSTEM_MEMORY_RESOURCE_KEY,
        source_root_index: C3_MM_ROOT_INDEX,
        interface_revision: C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        rights: boot::IDENTITY_CLIENT_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: MM_SYSTEM_MEMORY_ENDPOINT_QUEUE_UNITS,
        interface_id: MM_SYSTEM_MEMORY_INTERFACE_ID,
    },
];

pub fn identity_initial_handle_policies(
    digest: [u8; 32],
) -> Option<[MachineInitialHandlePolicy; boot::IDENTITY_INITIAL_HANDLE_COUNT]> {
    if digest == [0; 32] {
        return None;
    }
    let mut handles = [MachineInitialHandlePolicy {
        initial_handle_plan_digest: digest,
        handle_index: 0,
        deadline_window_ticks: SYSTEM_ROOT_HANDLE_DEADLINE_WINDOW_TICKS,
        publication: MachineHandlePublicationProfile::None,
    }; boot::IDENTITY_INITIAL_HANDLE_COUNT];
    for (index, handle) in handles.iter_mut().enumerate() {
        handle.handle_index = index as u32;
    }
    handles[boot::IDENTITY_PROVIDER_SLOT as usize].publication =
        MachineHandlePublicationProfile::Endpoint(&IDENTITY_ENDPOINT_POLICY);
    handles[boot::IDENTITY_CLOCK_SLOT as usize].publication =
        MachineHandlePublicationProfile::MachineFacet(MachineFacetPolicyProfile {
            operation_set_id: BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
            facet_policy_id: BOOT_CLOCK_FACET_POLICY_ID,
        });
    Some(handles)
}

pub const fn identity_raw_bulk_profile(
    owner_mapping_index: u32,
) -> Option<MachineBulkBufferWindowProfile> {
    if owner_mapping_index >= MAX_ROOT_IMAGE_MAPPINGS as u32 {
        return None;
    }
    Some(MachineBulkBufferWindowProfile {
        profile_key: boot::IDENTITY_RAW_READ_PROFILE_KEY,
        owner_mapping_index,
        endpoint_client_slot: boot::IDENTITY_RAW_CLIENT_SLOT,
        page_count: boot::IDENTITY_RAW_READ_PAGE_COUNT,
        mode: MachineBulkBufferMode::WriteTransferred,
        buffer_operation_budget: boot::IDENTITY_BULK_OPERATION_BUDGET,
        buffer_deadline_window_ticks: boot::IDENTITY_RAW_READ_DEADLINE_WINDOW_TICKS,
    })
}

pub const PACKAGE_SERVICE_RESOURCE_KEY: u64 = 0x534f_5350_4b47_5201;
pub const PACKAGE_INVOCATION_POLICY_ID: u64 = 0x534f_5350_4b47_5001;
pub const PACKAGE_TRAMPOLINE_ID: u64 = 0x534f_5350_4b47_5401;
pub static PACKAGE_ENDPOINT_POLICY: MachineEndpointPolicyProfile = MachineEndpointPolicyProfile {
    operation_set_id: package_catalog::OPERATION_SET_ID,
    invocation_policy_id: PACKAGE_INVOCATION_POLICY_ID,
    trampoline_id: PACKAGE_TRAMPOLINE_ID,
    rules: &boot::PACKAGE_INVOCATION_RULES,
};

pub const PACKAGE_INITIAL_HANDLE_INTENTS: [InitialHandleIntent;
    boot::PACKAGE_INITIAL_HANDLE_COUNT] = [
    InitialHandleIntent {
        target_slot: boot::PACKAGE_PROCESS_SELF_SLOT,
        source_kind: BootHandleSourceKind::ProcessSelf,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: PROCESS_SELF_INTERFACE_REVISION,
        rights: boot::PACKAGE_PROCESS_SELF_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: PROCESS_SELF_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: boot::PACKAGE_PROVIDER_SLOT,
        source_kind: BootHandleSourceKind::EndpointProvider,
        resource_key: PACKAGE_SERVICE_RESOURCE_KEY,
        source_root_index: boot::PACKAGE_ROOT_INDEX as u32,
        interface_revision: package_catalog::INTERFACE_REVISION,
        rights: boot::PACKAGE_PROVIDER_RIGHTS,
        operation_budget: boot::PACKAGE_QUEUE_UNITS as u64,
        delegation_depth: 0,
        resource_units: boot::PACKAGE_QUEUE_UNITS,
        interface_id: package_catalog::INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: boot::PACKAGE_CLOCK_SLOT,
        source_kind: BootHandleSourceKind::BootMonotonicClock,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
        rights: boot::PACKAGE_CLOCK_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: boot::PACKAGE_RAW_CLIENT_SLOT,
        source_kind: BootHandleSourceKind::EndpointClient,
        resource_key: RAW_STORE_SERVICE_RESOURCE_KEY,
        source_root_index: C3_RAW_STORE_ROOT_INDEX,
        interface_revision: RAW_STORE_SERVICE_INTERFACE_REVISION,
        rights: boot::PACKAGE_CLIENT_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS,
        interface_id: RAW_STORE_SERVICE_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: boot::PACKAGE_MEMORY_CLIENT_SLOT,
        source_kind: BootHandleSourceKind::EndpointClient,
        resource_key: MM_SYSTEM_MEMORY_RESOURCE_KEY,
        source_root_index: C3_MM_ROOT_INDEX,
        interface_revision: C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        rights: boot::PACKAGE_CLIENT_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: MM_SYSTEM_MEMORY_ENDPOINT_QUEUE_UNITS,
        interface_id: MM_SYSTEM_MEMORY_INTERFACE_ID,
    },
];

pub fn package_initial_handle_policies(
    digest: [u8; 32],
) -> Option<[MachineInitialHandlePolicy; boot::PACKAGE_INITIAL_HANDLE_COUNT]> {
    if digest == [0; 32] {
        return None;
    }
    let mut handles = [MachineInitialHandlePolicy {
        initial_handle_plan_digest: digest,
        handle_index: 0,
        deadline_window_ticks: SYSTEM_ROOT_HANDLE_DEADLINE_WINDOW_TICKS,
        publication: MachineHandlePublicationProfile::None,
    }; boot::PACKAGE_INITIAL_HANDLE_COUNT];
    for (index, handle) in handles.iter_mut().enumerate() {
        handle.handle_index = index as u32;
    }
    handles[boot::PACKAGE_PROVIDER_SLOT as usize].publication =
        MachineHandlePublicationProfile::Endpoint(&PACKAGE_ENDPOINT_POLICY);
    handles[boot::PACKAGE_CLOCK_SLOT as usize].publication =
        MachineHandlePublicationProfile::MachineFacet(MachineFacetPolicyProfile {
            operation_set_id: BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
            facet_policy_id: BOOT_CLOCK_FACET_POLICY_ID,
        });
    Some(handles)
}

pub const fn package_raw_bulk_profile(
    owner_mapping_index: u32,
) -> Option<MachineBulkBufferWindowProfile> {
    if owner_mapping_index >= MAX_ROOT_IMAGE_MAPPINGS as u32 {
        return None;
    }
    Some(MachineBulkBufferWindowProfile {
        profile_key: boot::PACKAGE_RAW_READ_PROFILE_KEY,
        owner_mapping_index,
        endpoint_client_slot: boot::PACKAGE_RAW_CLIENT_SLOT,
        page_count: boot::PACKAGE_RAW_READ_PAGE_COUNT,
        mode: MachineBulkBufferMode::WriteTransferred,
        buffer_operation_budget: boot::PACKAGE_BULK_OPERATION_BUDGET,
        buffer_deadline_window_ticks: boot::PACKAGE_RAW_READ_DEADLINE_WINDOW_TICKS,
    })
}

pub const fn package_source_bulk_profile(
    owner_mapping_index: u32,
) -> Option<MachineBulkBufferWindowProfile> {
    if owner_mapping_index >= MAX_ROOT_IMAGE_MAPPINGS as u32 {
        return None;
    }
    Some(MachineBulkBufferWindowProfile {
        profile_key: boot::PACKAGE_SOURCE_PROFILE_KEY,
        owner_mapping_index,
        endpoint_client_slot: boot::PACKAGE_MEMORY_CLIENT_SLOT,
        page_count: boot::PACKAGE_SOURCE_PAGE_COUNT,
        mode: MachineBulkBufferMode::ReadBorrowed,
        buffer_operation_budget: boot::PACKAGE_BULK_OPERATION_BUDGET,
        buffer_deadline_window_ticks: boot::PACKAGE_RAW_READ_DEADLINE_WINDOW_TICKS,
    })
}

pub const CREDENTIAL_INITIAL_HANDLE_INTENTS: [InitialHandleIntent;
    boot::CREDENTIAL_INITIAL_HANDLE_COUNT] = [
    InitialHandleIntent {
        target_slot: boot::CREDENTIAL_PROCESS_SELF_SLOT,
        source_kind: BootHandleSourceKind::ProcessSelf,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: PROCESS_SELF_INTERFACE_REVISION,
        rights: boot::CREDENTIAL_PROCESS_SELF_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: PROCESS_SELF_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: boot::CREDENTIAL_CLOCK_SLOT,
        source_kind: BootHandleSourceKind::BootMonotonicClock,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
        rights: boot::CREDENTIAL_CLOCK_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: boot::CREDENTIAL_RAW_CLIENT_SLOT,
        source_kind: BootHandleSourceKind::EndpointClient,
        resource_key: RAW_STORE_SERVICE_RESOURCE_KEY,
        source_root_index: C3_RAW_STORE_ROOT_INDEX,
        interface_revision: RAW_STORE_SERVICE_INTERFACE_REVISION,
        rights: boot::CREDENTIAL_CLIENT_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS,
        interface_id: RAW_STORE_SERVICE_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: boot::CREDENTIAL_MEMORY_CLIENT_SLOT,
        source_kind: BootHandleSourceKind::EndpointClient,
        resource_key: MM_SYSTEM_MEMORY_RESOURCE_KEY,
        source_root_index: C3_MM_ROOT_INDEX,
        interface_revision: C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        rights: boot::CREDENTIAL_CLIENT_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: MM_SYSTEM_MEMORY_ENDPOINT_QUEUE_UNITS,
        interface_id: MM_SYSTEM_MEMORY_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: boot::CREDENTIAL_IDENTITY_CLIENT_SLOT,
        source_kind: BootHandleSourceKind::EndpointClient,
        resource_key: IDENTITY_SERVICE_RESOURCE_KEY,
        source_root_index: boot::IDENTITY_ROOT_INDEX as u32,
        interface_revision: identity::INTERFACE_REVISION,
        rights: boot::CREDENTIAL_CLIENT_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: boot::IDENTITY_QUEUE_UNITS,
        interface_id: identity::INTERFACE_ID,
    },
];

pub fn credential_initial_handle_policies(
    digest: [u8; 32],
) -> Option<[MachineInitialHandlePolicy; boot::CREDENTIAL_INITIAL_HANDLE_COUNT]> {
    if digest == [0; 32] {
        return None;
    }
    let mut handles = [MachineInitialHandlePolicy {
        initial_handle_plan_digest: digest,
        handle_index: 0,
        deadline_window_ticks: SYSTEM_ROOT_HANDLE_DEADLINE_WINDOW_TICKS,
        publication: MachineHandlePublicationProfile::None,
    }; boot::CREDENTIAL_INITIAL_HANDLE_COUNT];
    for (index, handle) in handles.iter_mut().enumerate() {
        handle.handle_index = index as u32;
    }
    handles[boot::CREDENTIAL_CLOCK_SLOT as usize].publication =
        MachineHandlePublicationProfile::MachineFacet(MachineFacetPolicyProfile {
            operation_set_id: BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
            facet_policy_id: BOOT_CLOCK_FACET_POLICY_ID,
        });
    Some(handles)
}

pub const fn credential_bulk_profiles(
    raw_mapping_index: u32,
    identity_mapping_index: u32,
) -> Option<[MachineBulkBufferWindowProfile; 2]> {
    if raw_mapping_index >= MAX_ROOT_IMAGE_MAPPINGS as u32
        || identity_mapping_index >= MAX_ROOT_IMAGE_MAPPINGS as u32
        || raw_mapping_index == identity_mapping_index
    {
        return None;
    }
    Some([
        MachineBulkBufferWindowProfile {
            profile_key: boot::CREDENTIAL_RAW_READ_PROFILE_KEY,
            owner_mapping_index: raw_mapping_index,
            endpoint_client_slot: boot::CREDENTIAL_RAW_CLIENT_SLOT,
            page_count: boot::CREDENTIAL_BULK_PAGE_COUNT,
            mode: MachineBulkBufferMode::WriteTransferred,
            buffer_operation_budget: boot::CREDENTIAL_BULK_OPERATION_BUDGET,
            buffer_deadline_window_ticks: boot::CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS,
        },
        MachineBulkBufferWindowProfile {
            profile_key: boot::CREDENTIAL_IDENTITY_PROFILE_KEY,
            owner_mapping_index: identity_mapping_index,
            endpoint_client_slot: boot::CREDENTIAL_IDENTITY_CLIENT_SLOT,
            page_count: boot::CREDENTIAL_BULK_PAGE_COUNT,
            mode: MachineBulkBufferMode::WriteTransferred,
            buffer_operation_budget: boot::CREDENTIAL_BULK_OPERATION_BUDGET,
            buffer_deadline_window_ticks: boot::CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS,
        },
    ])
}

pub const ASSEMBLER_INITIAL_HANDLE_INTENTS: [InitialHandleIntent;
    boot::ASSEMBLER_INITIAL_HANDLE_COUNT] = [
    InitialHandleIntent {
        target_slot: boot::ASSEMBLER_PROCESS_SELF_SLOT,
        source_kind: BootHandleSourceKind::ProcessSelf,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: PROCESS_SELF_INTERFACE_REVISION,
        rights: boot::ASSEMBLER_PROCESS_SELF_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: PROCESS_SELF_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: boot::ASSEMBLER_CLOCK_SLOT,
        source_kind: BootHandleSourceKind::BootMonotonicClock,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
        rights: boot::ASSEMBLER_CLOCK_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: boot::ASSEMBLER_PACKAGE_CLIENT_SLOT,
        source_kind: BootHandleSourceKind::EndpointClient,
        resource_key: PACKAGE_SERVICE_RESOURCE_KEY,
        source_root_index: boot::PACKAGE_ROOT_INDEX as u32,
        interface_revision: package_catalog::INTERFACE_REVISION,
        rights: boot::ASSEMBLER_CLIENT_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: boot::PACKAGE_QUEUE_UNITS,
        interface_id: package_catalog::INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: boot::ASSEMBLER_RAW_CLIENT_SLOT,
        source_kind: BootHandleSourceKind::EndpointClient,
        resource_key: RAW_STORE_SERVICE_RESOURCE_KEY,
        source_root_index: C3_RAW_STORE_ROOT_INDEX,
        interface_revision: RAW_STORE_SERVICE_INTERFACE_REVISION,
        rights: boot::ASSEMBLER_CLIENT_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS,
        interface_id: RAW_STORE_SERVICE_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: boot::ASSEMBLER_MEMORY_CLIENT_SLOT,
        source_kind: BootHandleSourceKind::EndpointClient,
        resource_key: MM_SYSTEM_MEMORY_RESOURCE_KEY,
        source_root_index: C3_MM_ROOT_INDEX,
        interface_revision: C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        rights: boot::ASSEMBLER_CLIENT_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: MM_SYSTEM_MEMORY_ENDPOINT_QUEUE_UNITS,
        interface_id: MM_SYSTEM_MEMORY_INTERFACE_ID,
    },
];

/// The ordinary Start lane always targets this workspace's local PM.
const ASSEMBLER_PM_START_CLIENT_INTENT: InitialHandleIntent = InitialHandleIntent {
    target_slot: boot::ASSEMBLER_PM_START_CLIENT_SLOT,
    source_kind: BootHandleSourceKind::EndpointClient,
    resource_key: PM_START_RESOURCE_KEY,
    source_root_index: 0,
    interface_revision: shared::process_service::INTERFACE_REVISION,
    rights: boot::ASSEMBLER_CLIENT_RIGHTS,
    operation_budget: 1,
    delegation_depth: 0,
    resource_units: PM_START_ENDPOINT_QUEUE_UNITS,
    interface_id: shared::process_service::INTERFACE_ID,
};

/// Same local slots and original provider contracts; NORMAL selects approved SYSTEM imports.
const NORMAL_ASSEMBLER_INITIAL_HANDLE_INTENTS: [InitialHandleIntent;
    boot::M1_NORMAL_ASSEMBLER_INITIAL_HANDLE_COUNT] = {
    let mut intents = [
        ASSEMBLER_INITIAL_HANDLE_INTENTS[0],
        ASSEMBLER_INITIAL_HANDLE_INTENTS[1],
        ASSEMBLER_INITIAL_HANDLE_INTENTS[2],
        ASSEMBLER_INITIAL_HANDLE_INTENTS[3],
        ASSEMBLER_INITIAL_HANDLE_INTENTS[4],
        ASSEMBLER_PM_START_CLIENT_INTENT,
        InitialHandleIntent {
            target_slot: boot::ASSEMBLER_NORMAL_SUPPORT_ISSUER_SLOT,
            source_kind: BootHandleSourceKind::SystemLaunchIssuer,
            resource_key: 0,
            source_root_index: NO_ROOT_INDEX,
            interface_revision: 0,
            interface_id: [0; 2],
            rights: shared::kernel_abi::LAUNCH_AUTHORITY_RIGHT_NARROW_SYSTEM,
            operation_budget: 1,
            delegation_depth: 0,
            resource_units: 0,
        },
        InitialHandleIntent {
            target_slot: boot::ASSEMBLER_NORMAL_SUPPORT_RAW_SLOT,
            ..ASSEMBLER_INITIAL_HANDLE_INTENTS[3]
        },
        InitialHandleIntent {
            target_slot: boot::ASSEMBLER_NORMAL_NAMESPACE_PROVIDER_SLOT,
            source_kind: BootHandleSourceKind::EndpointProvider,
            resource_key: NAMESPACE_SERVICE_RESOURCE_KEY,
            source_root_index: shared::boot_policy::M1_NORMAL_ROOT_COUNT - 1,
            interface_revision: shared::namespace::INTERFACE_REVISION,
            interface_id: shared::namespace::INTERFACE_ID,
            rights: ENDPOINT_RIGHT_RECEIVE | shared::kernel_abi::ENDPOINT_RIGHT_WAIT_RECEIVE,
            operation_budget: 1,
            delegation_depth: 0,
            resource_units: NAMESPACE_ENDPOINT_QUEUE_UNITS,
        },
        InitialHandleIntent {
            target_slot: boot::ASSEMBLER_NORMAL_SUPPORT_TERMINAL_SLOT,
            source_kind: BootHandleSourceKind::M1SystemEndpointClient,
            resource_key: 4,
            source_root_index: NO_ROOT_INDEX,
            interface_revision: shared::terminal_service::INTERFACE_REVISION,
            interface_id: shared::terminal_service::INTERFACE_ID,
            rights: shared::kernel_abi::ENDPOINT_RIGHT_INVOKE,
            operation_budget: 1,
            delegation_depth: 0,
            resource_units: 2,
        },
    ];
    intents[5].target_slot = 5;
    intents[7].source_kind = BootHandleSourceKind::M1SystemEndpointClient;
    intents[7].source_root_index = NO_ROOT_INDEX;
    intents[boot::ASSEMBLER_PROCESS_SELF_SLOT as usize].rights =
        boot::M1_NORMAL_ASSEMBLER_PROCESS_SELF_RIGHTS;
    let mut slot = boot::ASSEMBLER_PACKAGE_CLIENT_SLOT as usize;
    while slot <= boot::ASSEMBLER_RAW_CLIENT_SLOT as usize {
        intents[slot].source_kind = BootHandleSourceKind::M1SystemEndpointClient;
        intents[slot].source_root_index = NO_ROOT_INDEX;
        slot += 1;
    }
    intents
};

const SYSTEM_ASSEMBLER_INITIAL_HANDLE_INTENTS: [InitialHandleIntent;
    boot::M1_SYSTEM_ASSEMBLER_INITIAL_HANDLE_COUNT] = {
    let mut intents = [
        ASSEMBLER_INITIAL_HANDLE_INTENTS[0],
        ASSEMBLER_INITIAL_HANDLE_INTENTS[1],
        ASSEMBLER_INITIAL_HANDLE_INTENTS[2],
        ASSEMBLER_INITIAL_HANDLE_INTENTS[3],
        ASSEMBLER_INITIAL_HANDLE_INTENTS[4],
        InitialHandleIntent {
            target_slot: boot::ASSEMBLER_SYSTEM_ISSUER_SLOT,
            source_kind: BootHandleSourceKind::SystemLaunchIssuer,
            resource_key: 0,
            source_root_index: NO_ROOT_INDEX,
            interface_revision: 0,
            interface_id: [0, 0],
            rights: shared::kernel_abi::LAUNCH_AUTHORITY_RIGHT_NARROW_SYSTEM,
            operation_budget: 1,
            delegation_depth: 0,
            resource_units: 0,
        },
        ASSEMBLER_PM_START_CLIENT_INTENT,
        InitialHandleIntent {
            target_slot: boot::ASSEMBLER_NAMESPACE_PROVIDER_SLOT,
            source_kind: BootHandleSourceKind::EndpointProvider,
            resource_key: NAMESPACE_SERVICE_RESOURCE_KEY,
            source_root_index: (shared::boot_policy::M1_SYSTEM_ROOT_COUNT - 1) as u32,
            interface_revision: shared::namespace::INTERFACE_REVISION,
            rights: ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE,
            operation_budget: 1,
            delegation_depth: 0,
            resource_units: NAMESPACE_ENDPOINT_QUEUE_UNITS,
            interface_id: shared::namespace::INTERFACE_ID,
        },
        InitialHandleIntent {
            target_slot: boot::ASSEMBLER_ENTROPY_CLIENT_SLOT,
            source_kind: BootHandleSourceKind::EndpointClient,
            resource_key: ENTROPY_SERVICE_RESOURCE_KEY,
            source_root_index: C3_ENTROPY_ROOT_INDEX,
            interface_revision: RANDOM_SERVICE_INTERFACE_REVISION,
            rights: boot::ASSEMBLER_CLIENT_RIGHTS,
            operation_budget: boot::ENTROPY_RANDOM_MAX_OPERATION_UNITS,
            delegation_depth: 0,
            resource_units: ENTROPY_RANDOM_QUEUE_UNITS,
            interface_id: RANDOM_SERVICE_INTERFACE_ID,
        },
    ];
    intents[0].rights = boot::M1_SYSTEM_ASSEMBLER_PROCESS_SELF_RIGHTS;
    intents
};

pub const fn m1_assembler_initial_handle_intents(system: bool) -> &'static [InitialHandleIntent] {
    if system {
        &SYSTEM_ASSEMBLER_INITIAL_HANDLE_INTENTS
    } else {
        &NORMAL_ASSEMBLER_INITIAL_HANDLE_INTENTS
    }
}

pub fn assembler_initial_handle_policies(
    digest: [u8; 32],
    system: bool,
    ordinary_system_issuer: Option<MachineSystemLaunchIssuerProfile>,
) -> Option<[MachineInitialHandlePolicy; boot::M1_ASSEMBLER_MAX_INITIAL_HANDLE_COUNT]> {
    if digest == [0; 32] {
        return None;
    }
    let mut handles = [MachineInitialHandlePolicy {
        initial_handle_plan_digest: digest,
        handle_index: 0,
        deadline_window_ticks: SYSTEM_ROOT_HANDLE_DEADLINE_WINDOW_TICKS,
        publication: MachineHandlePublicationProfile::None,
    }; boot::M1_ASSEMBLER_MAX_INITIAL_HANDLE_COUNT];
    for (index, handle) in handles.iter_mut().enumerate() {
        handle.handle_index = index as u32;
    }
    handles[boot::ASSEMBLER_CLOCK_SLOT as usize].publication =
        MachineHandlePublicationProfile::MachineFacet(MachineFacetPolicyProfile {
            operation_set_id: BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
            facet_policy_id: BOOT_CLOCK_FACET_POLICY_ID,
        });
    if let Some(issuer) = ordinary_system_issuer {
        if !issuer.is_well_formed() || (!system && issuer.checked_source.is_none()) {
            return None;
        }
        handles[if system {
            boot::ASSEMBLER_SYSTEM_ISSUER_SLOT
        } else {
            boot::ASSEMBLER_NORMAL_SUPPORT_ISSUER_SLOT
        } as usize]
            .publication = MachineHandlePublicationProfile::SystemLaunchIssuer(issuer);
    }
    if system {
        handles[boot::ASSEMBLER_NAMESPACE_PROVIDER_SLOT as usize].publication =
            MachineHandlePublicationProfile::Endpoint(&NAMESPACE_ENDPOINT_POLICY);
    }
    if !system {
        handles[boot::ASSEMBLER_NORMAL_NAMESPACE_PROVIDER_SLOT as usize].publication =
            MachineHandlePublicationProfile::Endpoint(&NAMESPACE_ENDPOINT_POLICY);
        handles[boot::ASSEMBLER_NORMAL_SUPPORT_RAW_SLOT as usize].publication =
            MachineHandlePublicationProfile::PeerEndpoint {
                operation_mask: 375,
            };
        handles[boot::ASSEMBLER_NORMAL_SUPPORT_TERMINAL_SLOT as usize].publication =
            MachineHandlePublicationProfile::PeerEndpoint { operation_mask: 63 };
        handles[boot::ASSEMBLER_PACKAGE_CLIENT_SLOT as usize].publication =
            MachineHandlePublicationProfile::PeerEndpoint {
                operation_mask: shared::local_workspace_channel::PACKAGE_PEER_OPERATION_MASK as u16,
            };
        handles[boot::ASSEMBLER_RAW_CLIENT_SLOT as usize].publication =
            MachineHandlePublicationProfile::PeerEndpoint {
                operation_mask: 511,
            };
    }
    Some(handles)
}

/// Independent trusted build inputs, later sealed in the machine manifest. Signed root
/// context and source selectors must match this row; they never construct its approval.
pub const fn assembler_system_issuer_profile(
    workspace_id: u64,
    workspace_generation: u32,
    owner_role_id: u64,
) -> MachineSystemLaunchIssuerProfile {
    MachineSystemLaunchIssuerProfile {
        checked_source: None,
        workspace_id,
        workspace_generation,
        owner_role_id,
        kernel_abi_revision: shared::kernel_abi::KERNEL_ABI_REVISION,
        execution_class: shared::kernel_abi::ExecutionClass::NativeRv64Integer,
        child_ceiling: 1,
        // The loader and four required service nodes remain live together.
        draft_ceiling: 5,
        staged_ceiling: 16,
    }
}

pub fn assembler_normal_support_issuer_profile(
    workspace: u64,
    generation: u32,
    role: u64,
    source: [u8; 32],
) -> MachineSystemLaunchIssuerProfile {
    MachineSystemLaunchIssuerProfile {
        checked_source: Some(source),
        ..assembler_system_issuer_profile(workspace, generation, role)
    }
}

pub const fn assembler_bulk_profiles(
    catalog_mapping_index: u32,
    raw_mapping_index: u32,
) -> Option<[MachineBulkBufferWindowProfile; 2]> {
    if catalog_mapping_index >= MAX_ROOT_IMAGE_MAPPINGS as u32
        || raw_mapping_index >= MAX_ROOT_IMAGE_MAPPINGS as u32
        || catalog_mapping_index == raw_mapping_index
    {
        return None;
    }
    Some([
        MachineBulkBufferWindowProfile {
            profile_key: boot::ASSEMBLER_CATALOG_PROFILE_KEY,
            owner_mapping_index: catalog_mapping_index,
            endpoint_client_slot: boot::ASSEMBLER_PACKAGE_CLIENT_SLOT,
            page_count: boot::ASSEMBLER_CATALOG_BULK_PAGE_COUNT,
            mode: MachineBulkBufferMode::WriteTransferred,
            buffer_operation_budget: boot::ASSEMBLER_BULK_OPERATION_BUDGET,
            buffer_deadline_window_ticks: boot::ASSEMBLER_BULK_DEADLINE_WINDOW_TICKS,
        },
        MachineBulkBufferWindowProfile {
            profile_key: boot::ASSEMBLER_RAW_PROFILE_KEY,
            owner_mapping_index: raw_mapping_index,
            endpoint_client_slot: boot::ASSEMBLER_RAW_CLIENT_SLOT,
            page_count: boot::ASSEMBLER_RAW_READ_PAGE_COUNT,
            mode: MachineBulkBufferMode::WriteTransferred,
            buffer_operation_budget: boot::ASSEMBLER_BULK_OPERATION_BUDGET,
            buffer_deadline_window_ticks: boot::ASSEMBLER_RAW_READ_DEADLINE_WINDOW_TICKS,
        },
    ])
}

/// Third assembler window is approved only by the SYSTEM producer using the original MM route.
pub const fn assembler_ordinary_bulk_profile(index: u32) -> Option<MachineBulkBufferWindowProfile> {
    if index >= MAX_ROOT_IMAGE_MAPPINGS as u32 {
        return None;
    }
    Some(MachineBulkBufferWindowProfile {
        profile_key: boot::ASSEMBLER_ORDINARY_PROFILE_KEY,
        owner_mapping_index: index,
        endpoint_client_slot: boot::ASSEMBLER_MEMORY_CLIENT_SLOT,
        page_count: boot::ASSEMBLER_ORDINARY_PAGE_COUNT,
        mode: MachineBulkBufferMode::ReadBorrowed,
        buffer_operation_budget: 1,
        buffer_deadline_window_ticks: boot::ASSEMBLER_BULK_DEADLINE_WINDOW_TICKS,
    })
}

/// NORMAL Assembler's Terminal client uses its own Ordinary RW page and peer Endpoint slot.
pub const fn assembler_terminal_bulk_profile(index: u32) -> Option<MachineBulkBufferWindowProfile> {
    if index >= MAX_ROOT_IMAGE_MAPPINGS as u32 {
        return None;
    }
    Some(MachineBulkBufferWindowProfile {
        profile_key: boot::ASSEMBLER_TERMINAL_PROFILE_KEY,
        owner_mapping_index: index,
        endpoint_client_slot: boot::ASSEMBLER_NORMAL_SUPPORT_TERMINAL_SLOT,
        page_count: boot::ASSEMBLER_TERMINAL_PAGE_COUNT,
        mode: MachineBulkBufferMode::ReadBorrowed,
        buffer_operation_budget: 1,
        buffer_deadline_window_ticks: boot::ASSEMBLER_BULK_DEADLINE_WINDOW_TICKS,
    })
}

/// QEMU `virt` exposes a 10 MHz BootMonotonic source. Root grants use a finite generation-lifetime
/// ceiling rather than an operational timeout: generation revocation/D90 owns their normal end.
/// The half-range keeps `boot_now + window` representable for any realistic boot epoch without
/// inventing an unimplemented periodic root-grant renewal protocol.
pub const BOOT_MONOTONIC_TICKS_PER_SECOND: u64 = 10_000_000;
pub const SYSTEM_ROOT_HANDLE_DEADLINE_WINDOW_TICKS: u64 = u64::MAX / 2;
// §422 emulation widening x100000 (user-authorized 2026-10-02).
pub const MM_SYSTEM_MEMORY_MAX_CALL_TICKS: u64 = BOOT_MONOTONIC_TICKS_PER_SECOND * 10000;
pub const MM_SYSTEM_MEMORY_CPU_RESERVATION_TICKS: u64 = MM_SYSTEM_MEMORY_MAX_CALL_TICKS / 4;
const _: () = assert!(ENTROPY_SOURCE_BATCH_DEADLINE_TICKS <= MM_SYSTEM_MEMORY_MAX_CALL_TICKS);
const _: () = assert!(
    ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS == SYSTEM_ROOT_HANDLE_DEADLINE_WINDOW_TICKS
);
pub const BLOCK_DRIVER_MAX_CALL_TICKS: u64 = BOOT_MONOTONIC_TICKS_PER_SECOND * 100000;
pub const BLOCK_DRIVER_CPU_RESERVATION_TICKS: u64 = BLOCK_DRIVER_MAX_CALL_TICKS / 4;
pub const RNG_DRIVER_MAX_CALL_TICKS: u64 = BOOT_MONOTONIC_TICKS_PER_SECOND * 100000;
pub const RNG_DRIVER_CPU_RESERVATION_TICKS: u64 = RNG_DRIVER_MAX_CALL_TICKS / 4;
pub const RAW_STORE_MAX_CALL_TICKS: u64 = BOOT_MONOTONIC_TICKS_PER_SECOND * 100000;
pub const RAW_STORE_CPU_RESERVATION_TICKS: u64 = RAW_STORE_MAX_CALL_TICKS / 4;

pub const BLOCK_DRIVER_INITIAL_HANDLE_INTENTS: [InitialHandleIntent; 5] = [
    InitialHandleIntent {
        target_slot: BLOCK_DRIVER_PROCESS_SELF_SLOT,
        source_kind: BootHandleSourceKind::ProcessSelf,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: PROCESS_SELF_INTERFACE_REVISION,
        rights: PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
        operation_budget: BLOCK_DRIVER_PROCESS_SELF_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: PROCESS_SELF_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: BLOCK_DRIVER_SERVICE_ENDPOINT_SLOT,
        source_kind: BootHandleSourceKind::EndpointProvider,
        resource_key: BLOCK_DRIVER_SERVICE_RESOURCE_KEY,
        source_root_index: C3_BLOCK_DRIVER_ROOT_INDEX,
        interface_revision: BLOCK_SERVICE_INTERFACE_REVISION,
        rights: BLOCK_DRIVER_SERVICE_PROVIDER_RIGHTS,
        operation_budget: BLOCK_DRIVER_SERVICE_PROVIDER_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: BLOCK_DRIVER_SERVICE_ENDPOINT_QUEUE_UNITS,
        interface_id: BLOCK_SERVICE_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: BLOCK_DRIVER_BOOT_CLOCK_SLOT,
        source_kind: BootHandleSourceKind::BootMonotonicClock,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
        rights: CLOCK_RIGHT_READ_NOW,
        operation_budget: BLOCK_DRIVER_BOOT_CLOCK_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: BLOCK_DRIVER_DEVICE_SLOT,
        source_kind: BootHandleSourceKind::Device,
        resource_key: BLOCK_DRIVER_DEVICE_RESOURCE_KEY,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: shared::device_gateway::DEVICE_INTERFACE_REVISION,
        rights: BLOCK_DRIVER_DEVICE_RIGHTS,
        operation_budget: BLOCK_DRIVER_DEVICE_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: shared::device_gateway::DEVICE_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: BLOCK_DRIVER_MEMORY_ENDPOINT_SLOT,
        source_kind: BootHandleSourceKind::EndpointClient,
        resource_key: MM_SYSTEM_MEMORY_RESOURCE_KEY,
        source_root_index: C3_MM_ROOT_INDEX,
        interface_revision: C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        rights: BLOCK_DRIVER_MEMORY_CLIENT_RIGHTS,
        operation_budget: BLOCK_DRIVER_MEMORY_CLIENT_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: MM_SYSTEM_MEMORY_ENDPOINT_QUEUE_UNITS,
        interface_id: MM_SYSTEM_MEMORY_INTERFACE_ID,
    },
];

pub const C4_BLOCK_DRIVER_INITIAL_HANDLE_INTENTS: [InitialHandleIntent; 5] = {
    let mut intents = BLOCK_DRIVER_INITIAL_HANDLE_INTENTS;
    intents[BLOCK_DRIVER_MEMORY_ENDPOINT_SLOT as usize].interface_revision =
        C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION;
    intents
};

pub const RNG_DRIVER_INITIAL_HANDLE_INTENTS: [InitialHandleIntent; 5] = [
    InitialHandleIntent {
        target_slot: RNG_DRIVER_PROCESS_SELF_SLOT,
        source_kind: BootHandleSourceKind::ProcessSelf,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: PROCESS_SELF_INTERFACE_REVISION,
        rights: PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
        operation_budget: RNG_DRIVER_PROCESS_SELF_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: PROCESS_SELF_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: RNG_DRIVER_SOURCE_ENDPOINT_SLOT,
        source_kind: BootHandleSourceKind::EndpointProvider,
        resource_key: RNG_DRIVER_SOURCE_RESOURCE_KEY,
        source_root_index: C3_RNG_DRIVER_ROOT_INDEX,
        interface_revision: ENTROPY_SOURCE_INTERFACE_REVISION,
        rights: RNG_DRIVER_SOURCE_PROVIDER_RIGHTS,
        operation_budget: RNG_DRIVER_SOURCE_PROVIDER_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: RNG_DRIVER_SOURCE_ENDPOINT_QUEUE_UNITS,
        interface_id: ENTROPY_SOURCE_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: RNG_DRIVER_BOOT_CLOCK_SLOT,
        source_kind: BootHandleSourceKind::BootMonotonicClock,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
        rights: CLOCK_RIGHT_READ_NOW,
        operation_budget: RNG_DRIVER_BOOT_CLOCK_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: RNG_DRIVER_DEVICE_SLOT,
        source_kind: BootHandleSourceKind::Device,
        resource_key: RNG_DRIVER_DEVICE_RESOURCE_KEY,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: shared::device_gateway::DEVICE_INTERFACE_REVISION,
        rights: RNG_DRIVER_DEVICE_RIGHTS,
        operation_budget: RNG_DRIVER_DEVICE_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: shared::device_gateway::DEVICE_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: RNG_DRIVER_MEMORY_ENDPOINT_SLOT,
        source_kind: BootHandleSourceKind::EndpointClient,
        resource_key: MM_SYSTEM_MEMORY_RESOURCE_KEY,
        source_root_index: C3_MM_ROOT_INDEX,
        interface_revision: C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        rights: RNG_DRIVER_MEMORY_CLIENT_RIGHTS,
        operation_budget: RNG_DRIVER_MEMORY_CLIENT_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: MM_SYSTEM_MEMORY_ENDPOINT_QUEUE_UNITS,
        interface_id: MM_SYSTEM_MEMORY_INTERFACE_ID,
    },
];

pub const C4_RNG_DRIVER_INITIAL_HANDLE_INTENTS: [InitialHandleIntent; 5] = {
    let mut intents = RNG_DRIVER_INITIAL_HANDLE_INTENTS;
    intents[RNG_DRIVER_MEMORY_ENDPOINT_SLOT as usize].interface_revision =
        C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION;
    intents
};

pub const ENTROPY_SERVICE_RESOURCE_KEY: u64 = 0x534f_5352_414e_0001;
pub const ENTROPY_RANDOM_INVOCATION_POLICY_ID: u64 = 0x534f_5352_414e_5001;
pub const ENTROPY_RANDOM_TRAMPOLINE_ID: u64 = 0x534f_5352_414e_5401;

const ENTROPY_RANDOM_BUDGET: InvocationBudgetProfile =
    InvocationBudgetProfile::new(ENTROPY_RANDOM_CPU_TICKS, 0, RANDOM_MAX_REQUEST_BYTES, 1);
const fn entropy_random_rule(
    operation: shared::kernel_abi::OperationId,
    inline_words: u8,
    descriptor_words: u8,
    attachments: [InvocationAttachmentPolicyProfile; 8],
    attachment_count: u8,
    units: u64,
    disposition: BulkTerminalDisposition,
) -> InvocationPolicyRuleProfile {
    InvocationPolicyRuleProfile {
        ordinary_phase: 0,
        operation,
        mode: InvokeMode::Start,
        call_kind: InvocationCallKind::Own,
        minimum_inline_words: inline_words,
        maximum_inline_words: inline_words,
        minimum_descriptor_words: descriptor_words,
        maximum_descriptor_words: descriptor_words,
        attachment_count,
        attachments,
        decision: InvocationPolicyDecisionProfile {
            operation_units: units,
            maximum_call_ticks: ENTROPY_RANDOM_CALL_DEADLINE_TICKS,
            reservation: ENTROPY_RANDOM_BUDGET,
            per_origin_outstanding_limit: 1,
            per_origin_budget_limit: ENTROPY_RANDOM_BUDGET,
            maximum_delegation_depth: 0,
            bulk_terminal_disposition: disposition,
        },
    }
}
const ENTROPY_RANDOM_INVOCATION_RULES: [InvocationPolicyRuleProfile; 2] = {
    let empty = InvocationPolicyRuleProfile::empty_attachments();
    let mut fill = empty;
    fill[0] = InvocationAttachmentPolicyProfile::new(
        HandleType::Buffer,
        InvocationTransferModeSet::BORROW,
        ENTROPY_RANDOM_BUFFER_RIGHTS,
        0,
        0,
    );
    [
        entropy_random_rule(
            RANDOM_SERVICE_OPERATION_DESCRIBE_STATE,
            0,
            0,
            empty,
            0,
            1,
            BulkTerminalDisposition::NoBulk,
        ),
        entropy_random_rule(
            RANDOM_SERVICE_OPERATION_FILL,
            2,
            1,
            fill,
            1,
            ENTROPY_RANDOM_MAX_OPERATION_UNITS,
            BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke,
        ),
    ]
};
pub static ENTROPY_RANDOM_ENDPOINT_POLICY: MachineEndpointPolicyProfile =
    MachineEndpointPolicyProfile {
        operation_set_id: shared::random_service::RANDOM_SERVICE_OPERATION_SET_ID,
        invocation_policy_id: ENTROPY_RANDOM_INVOCATION_POLICY_ID,
        trampoline_id: ENTROPY_RANDOM_TRAMPOLINE_ID,
        rules: &ENTROPY_RANDOM_INVOCATION_RULES,
    };

pub const ENTROPY_INITIAL_HANDLE_INTENTS: [InitialHandleIntent; ENTROPY_INITIAL_HANDLE_COUNT] = [
    InitialHandleIntent {
        target_slot: ENTROPY_PROCESS_SELF_SLOT,
        source_kind: BootHandleSourceKind::ProcessSelf,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: PROCESS_SELF_INTERFACE_REVISION,
        rights: ENTROPY_PROCESS_SELF_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: PROCESS_SELF_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: ENTROPY_SOURCE_CLIENT_SLOT,
        source_kind: BootHandleSourceKind::EndpointClient,
        resource_key: RNG_DRIVER_SOURCE_RESOURCE_KEY,
        source_root_index: C3_RNG_DRIVER_ROOT_INDEX,
        interface_revision: ENTROPY_SOURCE_INTERFACE_REVISION,
        rights: ENTROPY_SOURCE_CLIENT_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: ENTROPY_SOURCE_QUEUE_UNITS,
        interface_id: ENTROPY_SOURCE_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: ENTROPY_BOOT_CLOCK_SLOT,
        source_kind: BootHandleSourceKind::BootMonotonicClock,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
        rights: CLOCK_RIGHT_READ_NOW,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: ENTROPY_RANDOM_PROVIDER_SLOT,
        source_kind: BootHandleSourceKind::EndpointProvider,
        resource_key: ENTROPY_SERVICE_RESOURCE_KEY,
        source_root_index: C3_ENTROPY_ROOT_INDEX,
        interface_revision: RANDOM_SERVICE_INTERFACE_REVISION,
        rights: ENTROPY_RANDOM_PROVIDER_RIGHTS,
        operation_budget: ENTROPY_RANDOM_QUEUE_UNITS as u64,
        delegation_depth: 0,
        resource_units: ENTROPY_RANDOM_QUEUE_UNITS,
        interface_id: RANDOM_SERVICE_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: ENTROPY_MEMORY_CLIENT_SLOT,
        source_kind: BootHandleSourceKind::EndpointClient,
        resource_key: MM_SYSTEM_MEMORY_RESOURCE_KEY,
        source_root_index: C3_MM_ROOT_INDEX,
        interface_revision: C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        rights: ENTROPY_MEMORY_CLIENT_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: MM_SYSTEM_MEMORY_ENDPOINT_QUEUE_UNITS,
        interface_id: MM_SYSTEM_MEMORY_INTERFACE_ID,
    },
];

pub const C4_ENTROPY_INITIAL_HANDLE_INTENTS: [InitialHandleIntent; ENTROPY_INITIAL_HANDLE_COUNT] = {
    let mut intents = ENTROPY_INITIAL_HANDLE_INTENTS;
    intents[ENTROPY_MEMORY_CLIENT_SLOT as usize].interface_revision =
        C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION;
    intents
};

pub const AUDIT_INITIAL_HANDLE_INTENTS: [InitialHandleIntent; AUDIT_INITIAL_HANDLE_COUNT] = [
    InitialHandleIntent {
        target_slot: AUDIT_PROCESS_SELF_SLOT,
        source_kind: BootHandleSourceKind::ProcessSelf,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: PROCESS_SELF_INTERFACE_REVISION,
        rights: shared::kernel_abi::PROCESS_RIGHT_DESCRIBE_BOOT_CONTEXT,
        operation_budget: AUDIT_PROCESS_SELF_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: PROCESS_SELF_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: AUDIT_BOOT_CLOCK_SLOT,
        source_kind: BootHandleSourceKind::BootMonotonicClock,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
        rights: CLOCK_RIGHT_READ_NOW,
        operation_budget: AUDIT_BOOT_CLOCK_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: AUDIT_STREAM_SLOT,
        source_kind: BootHandleSourceKind::AuditStream,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: AUDIT_STREAM_INTERFACE_REVISION,
        rights: AUDIT_STREAM_KNOWN_RIGHTS,
        operation_budget: AUDIT_STREAM_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: AUDIT_STREAM_INTERFACE_ID,
    },
];

pub fn audit_initial_handle_policies(
    initial_handle_plan_digest: [u8; 32],
) -> Option<[MachineInitialHandlePolicy; AUDIT_INITIAL_HANDLE_COUNT]> {
    if initial_handle_plan_digest == [0; 32] {
        return None;
    }
    let mut handles = [MachineInitialHandlePolicy {
        initial_handle_plan_digest,
        handle_index: 0,
        deadline_window_ticks: SYSTEM_ROOT_HANDLE_DEADLINE_WINDOW_TICKS,
        publication: MachineHandlePublicationProfile::None,
    }; AUDIT_INITIAL_HANDLE_COUNT];
    let mut index = 0;
    while index < handles.len() {
        handles[index].handle_index = index as u32;
        index += 1;
    }
    handles[shared::system_boot::AUDIT_BOOT_CLOCK_SLOT as usize].publication =
        MachineHandlePublicationProfile::MachineFacet(MachineFacetPolicyProfile {
            operation_set_id: BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
            facet_policy_id: BOOT_CLOCK_FACET_POLICY_ID,
        });
    Some(handles)
}

/// Both Audit instances retain the same five slots; NORMAL imports only its actual Raw peer.
pub const fn m1_audit_initial_handle_intents(
    system: bool,
) -> [InitialHandleIntent; boot::M1_AUDIT_INITIAL_HANDLE_COUNT] {
    let mut intents = [AUDIT_INITIAL_HANDLE_INTENTS[0]; boot::M1_AUDIT_INITIAL_HANDLE_COUNT];
    let mut index = 0;
    while index < boot::AUDIT_INITIAL_HANDLE_COUNT {
        intents[index] = AUDIT_INITIAL_HANDLE_INTENTS[index];
        index += 1;
    }
    intents[0].rights = shared::kernel_abi::PROCESS_KNOWN_RIGHTS;
    intents[boot::M1_AUDIT_RAW_CLIENT_SLOT as usize] = InitialHandleIntent {
        target_slot: boot::M1_AUDIT_RAW_CLIENT_SLOT,
        source_kind: BootHandleSourceKind::EndpointClient,
        resource_key: RAW_STORE_SERVICE_RESOURCE_KEY,
        source_root_index: C3_RAW_STORE_ROOT_INDEX,
        interface_revision: shared::raw_store_service::RAW_STORE_SERVICE_INTERFACE_REVISION,
        rights: shared::kernel_abi::ENDPOINT_RIGHT_INVOKE,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS,
        interface_id: shared::raw_store_service::RAW_STORE_SERVICE_INTERFACE_ID,
    };
    intents[boot::M1_AUDIT_MEMORY_CLIENT_SLOT as usize] = InitialHandleIntent {
        target_slot: boot::M1_AUDIT_MEMORY_CLIENT_SLOT,
        source_kind: BootHandleSourceKind::EndpointClient,
        resource_key: MM_SYSTEM_MEMORY_RESOURCE_KEY,
        source_root_index: C3_MM_ROOT_INDEX,
        interface_revision: C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        rights: shared::kernel_abi::ENDPOINT_RIGHT_INVOKE,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: MM_SYSTEM_MEMORY_ENDPOINT_QUEUE_UNITS,
        interface_id: MM_SYSTEM_MEMORY_INTERFACE_ID,
    };
    if !system {
        intents[boot::M1_AUDIT_RAW_CLIENT_SLOT as usize].source_kind =
            BootHandleSourceKind::M1SystemEndpointClient;
        intents[boot::M1_AUDIT_RAW_CLIENT_SLOT as usize].source_root_index =
            shared::boot_root::NO_ROOT_INDEX;
    }
    intents
}

pub fn m1_audit_initial_handle_policies(
    digest: [u8; 32],
    system: bool,
) -> Option<[MachineInitialHandlePolicy; boot::M1_AUDIT_INITIAL_HANDLE_COUNT]> {
    let collector = audit_initial_handle_policies(digest)?;
    let mut handles = [collector[0]; boot::M1_AUDIT_INITIAL_HANDLE_COUNT];
    handles[..collector.len()].copy_from_slice(&collector);
    for (index, handle) in handles.iter_mut().enumerate() {
        handle.handle_index = index as u32;
    }
    if !system {
        handles[boot::M1_AUDIT_RAW_CLIENT_SLOT as usize].publication =
            MachineHandlePublicationProfile::PeerEndpoint {
                operation_mask: shared::raw_store_service::raw_store_boot_operation_mask(
                    &boot::M1_AUDIT_RAW_OPERATIONS,
                )?,
            };
    }
    Some(handles)
}

pub const fn m1_audit_raw_bulk_profile(
    owner_mapping_index: u32,
) -> Option<MachineBulkBufferWindowProfile> {
    if owner_mapping_index >= MAX_ROOT_IMAGE_MAPPINGS as u32 {
        return None;
    }
    Some(MachineBulkBufferWindowProfile {
        profile_key: boot::M1_AUDIT_RAW_PROFILE_KEY,
        owner_mapping_index,
        endpoint_client_slot: boot::M1_AUDIT_RAW_CLIENT_SLOT,
        page_count: boot::M1_AUDIT_RAW_PAGE_COUNT,
        mode: MachineBulkBufferMode::WriteTransferred,
        buffer_operation_budget: 1,
        buffer_deadline_window_ticks: u64::MAX / 2,
    })
}

pub fn entropy_initial_handle_policies(
    initial_handle_plan_digest: [u8; 32],
) -> Option<[MachineInitialHandlePolicy; ENTROPY_INITIAL_HANDLE_COUNT]> {
    if initial_handle_plan_digest == [0; 32] {
        return None;
    }
    let mut handles = [MachineInitialHandlePolicy {
        initial_handle_plan_digest,
        handle_index: 0,
        deadline_window_ticks: SYSTEM_ROOT_HANDLE_DEADLINE_WINDOW_TICKS,
        publication: MachineHandlePublicationProfile::None,
    }; ENTROPY_INITIAL_HANDLE_COUNT];
    let mut index = 0;
    while index < handles.len() {
        handles[index].handle_index = index as u32;
        index += 1;
    }
    handles[ENTROPY_BOOT_CLOCK_SLOT as usize].publication =
        MachineHandlePublicationProfile::MachineFacet(MachineFacetPolicyProfile {
            operation_set_id: BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
            facet_policy_id: BOOT_CLOCK_FACET_POLICY_ID,
        });
    handles[ENTROPY_RANDOM_PROVIDER_SLOT as usize].publication =
        MachineHandlePublicationProfile::Endpoint(&ENTROPY_RANDOM_ENDPOINT_POLICY);
    Some(handles)
}

pub const fn entropy_source_bulk_profile(
    owner_mapping_index: u32,
) -> Option<MachineBulkBufferWindowProfile> {
    if owner_mapping_index >= MAX_ROOT_IMAGE_MAPPINGS as u32 {
        return None;
    }
    Some(MachineBulkBufferWindowProfile {
        profile_key: ENTROPY_SOURCE_BULK_PROFILE_KEY,
        owner_mapping_index,
        endpoint_client_slot: ENTROPY_SOURCE_CLIENT_SLOT,
        page_count: ENTROPY_SOURCE_BULK_PAGE_COUNT,
        mode: ENTROPY_SOURCE_BULK_MODE,
        buffer_operation_budget: ENTROPY_SOURCE_BULK_OPERATION_BUDGET,
        buffer_deadline_window_ticks: ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS,
    })
}

pub const RAW_STORE_INITIAL_HANDLE_INTENTS: [InitialHandleIntent; RAW_STORE_INITIAL_HANDLE_COUNT] = [
    InitialHandleIntent {
        target_slot: RAW_STORE_PROCESS_SELF_SLOT,
        source_kind: BootHandleSourceKind::ProcessSelf,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: PROCESS_SELF_INTERFACE_REVISION,
        rights: RAW_STORE_PROCESS_SELF_RIGHTS,
        operation_budget: RAW_STORE_PROCESS_SELF_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: PROCESS_SELF_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: RAW_STORE_SERVICE_ENDPOINT_SLOT,
        source_kind: BootHandleSourceKind::EndpointProvider,
        resource_key: RAW_STORE_SERVICE_RESOURCE_KEY,
        source_root_index: C3_RAW_STORE_ROOT_INDEX,
        interface_revision: RAW_STORE_SERVICE_INTERFACE_REVISION,
        rights: RAW_STORE_SERVICE_PROVIDER_RIGHTS,
        operation_budget: RAW_STORE_SERVICE_PROVIDER_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS,
        interface_id: RAW_STORE_SERVICE_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: RAW_STORE_BOOT_CLOCK_SLOT,
        source_kind: BootHandleSourceKind::BootMonotonicClock,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
        rights: CLOCK_RIGHT_READ_NOW,
        operation_budget: RAW_STORE_BOOT_CLOCK_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: RAW_STORE_BLOCK_ENDPOINT_SLOT,
        source_kind: BootHandleSourceKind::EndpointClient,
        resource_key: BLOCK_DRIVER_SERVICE_RESOURCE_KEY,
        source_root_index: C3_BLOCK_DRIVER_ROOT_INDEX,
        interface_revision: BLOCK_SERVICE_INTERFACE_REVISION,
        rights: RAW_STORE_BLOCK_CLIENT_RIGHTS,
        operation_budget: RAW_STORE_BLOCK_CLIENT_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: BLOCK_DRIVER_SERVICE_ENDPOINT_QUEUE_UNITS,
        interface_id: BLOCK_SERVICE_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: RAW_STORE_MEMORY_ENDPOINT_SLOT,
        source_kind: BootHandleSourceKind::EndpointClient,
        resource_key: MM_SYSTEM_MEMORY_RESOURCE_KEY,
        source_root_index: C3_MM_ROOT_INDEX,
        interface_revision: C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        rights: RAW_STORE_MEMORY_CLIENT_RIGHTS,
        operation_budget: RAW_STORE_MEMORY_CLIENT_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: MM_SYSTEM_MEMORY_ENDPOINT_QUEUE_UNITS,
        interface_id: MM_SYSTEM_MEMORY_INTERFACE_ID,
    },
];

pub const C4_RAW_STORE_INITIAL_HANDLE_INTENTS: [InitialHandleIntent;
    RAW_STORE_INITIAL_HANDLE_COUNT] = {
    let mut intents = RAW_STORE_INITIAL_HANDLE_INTENTS;
    intents[RAW_STORE_MEMORY_ENDPOINT_SLOT as usize].interface_revision =
        C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION;
    intents
};

pub const MM_INITIAL_HANDLE_INTENTS: [InitialHandleIntent; 5] = [
    InitialHandleIntent {
        target_slot: MM_PROCESS_SELF_SLOT,
        source_kind: BootHandleSourceKind::ProcessSelf,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: PROCESS_SELF_INTERFACE_REVISION,
        rights: PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
        operation_budget: MM_PROCESS_SELF_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: PROCESS_SELF_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: MM_BOOT_MEMORY_HANDOFF_SLOT,
        source_kind: BootHandleSourceKind::BootMemoryHandoff,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: 0,
        rights: 0,
        operation_budget: 0,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: [0, 0],
    },
    InitialHandleIntent {
        target_slot: MM_MEMORY_CONTROL_SLOT,
        source_kind: BootHandleSourceKind::MemoryControl,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: C3_MEMORY_CONTROL_INTERFACE_REVISION,
        rights: C3_MEMORY_CONTROL_KNOWN_RIGHTS,
        operation_budget: MM_MEMORY_CONTROL_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: C3_MEMORY_CONTROL_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: MM_BOOT_CLOCK_SLOT,
        source_kind: BootHandleSourceKind::BootMonotonicClock,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
        rights: CLOCK_RIGHT_READ_NOW,
        operation_budget: MM_BOOT_CLOCK_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: MM_SYSTEM_MEMORY_ENDPOINT_SLOT,
        source_kind: BootHandleSourceKind::EndpointProvider,
        resource_key: MM_SYSTEM_MEMORY_RESOURCE_KEY,
        source_root_index: C3_MM_ROOT_INDEX,
        interface_revision: C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        rights: shared::system_boot::MM_SYSTEM_MEMORY_PROVIDER_RIGHTS,
        operation_budget: MM_SYSTEM_MEMORY_PROVIDER_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: MM_SYSTEM_MEMORY_ENDPOINT_QUEUE_UNITS,
        interface_id: MM_SYSTEM_MEMORY_INTERFACE_ID,
    },
];

/// C4 MM's explicit grant table.  The live C3 table above remains byte-stable when the C4
/// feature is unified into the workspace.
pub const C4_MM_INITIAL_HANDLE_INTENTS: [InitialHandleIntent; 5] = [
    InitialHandleIntent {
        target_slot: MM_PROCESS_SELF_SLOT,
        source_kind: BootHandleSourceKind::ProcessSelf,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: PROCESS_SELF_INTERFACE_REVISION,
        rights: PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
        operation_budget: C4_MM_PROCESS_SELF_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: PROCESS_SELF_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: MM_BOOT_MEMORY_HANDOFF_SLOT,
        source_kind: BootHandleSourceKind::BootMemoryHandoff,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: 0,
        rights: 0,
        operation_budget: 0,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: [0, 0],
    },
    InitialHandleIntent {
        target_slot: MM_MEMORY_CONTROL_SLOT,
        source_kind: BootHandleSourceKind::MemoryControl,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: C4_MEMORY_CONTROL_INTERFACE_REVISION,
        rights: C4_MEMORY_CONTROL_KNOWN_RIGHTS,
        operation_budget: C4_MM_MEMORY_CONTROL_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: C4_MEMORY_CONTROL_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: MM_BOOT_CLOCK_SLOT,
        source_kind: BootHandleSourceKind::BootMonotonicClock,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
        rights: CLOCK_RIGHT_READ_NOW,
        operation_budget: MM_BOOT_CLOCK_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
    },
    InitialHandleIntent {
        target_slot: MM_SYSTEM_MEMORY_ENDPOINT_SLOT,
        source_kind: BootHandleSourceKind::EndpointProvider,
        resource_key: MM_SYSTEM_MEMORY_RESOURCE_KEY,
        source_root_index: C3_MM_ROOT_INDEX,
        interface_revision: C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        rights: shared::system_boot::MM_SYSTEM_MEMORY_PROVIDER_RIGHTS,
        operation_budget: MM_SYSTEM_MEMORY_PROVIDER_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: MM_SYSTEM_MEMORY_ENDPOINT_QUEUE_UNITS,
        interface_id: MM_SYSTEM_MEMORY_INTERFACE_ID,
    },
];

const MM_SYSTEM_MEMORY_BUDGET: InvocationBudgetProfile =
    InvocationBudgetProfile::new(MM_SYSTEM_MEMORY_CPU_RESERVATION_TICKS, 0, 0, 0);

const fn mm_system_memory_rule(
    operation: shared::kernel_abi::OperationId,
) -> InvocationPolicyRuleProfile {
    InvocationPolicyRuleProfile {
        ordinary_phase: 0,
        operation,
        mode: InvokeMode::Start,
        call_kind: InvocationCallKind::Own,
        minimum_inline_words: 2,
        maximum_inline_words: 2,
        minimum_descriptor_words: 0,
        maximum_descriptor_words: 0,
        attachment_count: 0,
        attachments: InvocationPolicyRuleProfile::empty_attachments(),
        decision: InvocationPolicyDecisionProfile {
            operation_units: 1,
            maximum_call_ticks: MM_SYSTEM_MEMORY_MAX_CALL_TICKS,
            reservation: MM_SYSTEM_MEMORY_BUDGET,
            per_origin_outstanding_limit: 1,
            per_origin_budget_limit: MM_SYSTEM_MEMORY_BUDGET,
            maximum_delegation_depth: 0,
            bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
        },
    }
}

pub static MM_SYSTEM_MEMORY_INVOCATION_RULES: [InvocationPolicyRuleProfile; 4] = [
    mm_system_memory_rule(MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT),
    mm_system_memory_rule(MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT),
    mm_system_memory_rule(MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW),
    mm_system_memory_rule(MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW),
];

pub static MM_SYSTEM_MEMORY_ENDPOINT_POLICY: MachineEndpointPolicyProfile =
    MachineEndpointPolicyProfile {
        operation_set_id: C3_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
        invocation_policy_id: MM_SYSTEM_MEMORY_INVOCATION_POLICY_ID,
        trampoline_id: MM_SYSTEM_MEMORY_TRAMPOLINE_ID,
        rules: &MM_SYSTEM_MEMORY_INVOCATION_RULES,
    };

/// A local PM accepts one direct, owned StartPermit Move from its machine-approved
/// Assembler client. This adds no MM-backed bulk or delegated call surface.
const fn pm_start_rule() -> InvocationPolicyRuleProfile {
    let mut rule = mm_system_memory_rule(shared::process_service::START_ORDINARY);
    rule.minimum_inline_words = 1;
    rule.maximum_inline_words = 1;
    rule.minimum_descriptor_words = shared::namespace::CORE_INITIAL_PLAN_WORDS as u8;
    rule.maximum_descriptor_words = shared::namespace::CORE_INITIAL_PLAN_WORDS as u8;
    rule.attachment_count = 2;
    rule.attachments[0] = InvocationAttachmentPolicyProfile::new(
        HandleType::StartPermit,
        InvocationTransferModeSet::MOVE,
        0,
        0,
        0,
    );
    rule.attachments[1] = InvocationAttachmentPolicyProfile::new(
        HandleType::Namespace,
        InvocationTransferModeSet::MOVE,
        shared::namespace::RIGHT_READ
            | shared::namespace::RIGHT_REPORT_HANDOFF
            | shared::namespace::RIGHT_LAUNCH_NODE
            | shared::namespace::RIGHT_STOP_NODE
            | shared::namespace::RIGHT_REPORT_NODE_READY
            | shared::namespace::RIGHT_OBSERVE_NODE,
        1,
        0,
    );
    rule
}
const fn pm_endpoint_start_rule(count: u8) -> InvocationPolicyRuleProfile {
    let mut rule = pm_start_rule();
    rule.ordinary_phase =
        shared::invocation_policy::PM_ORDINARY_ENDPOINT_DISCRIMINATOR_BASE + count;
    rule.attachment_count = 2 + count;
    let mut index = 2;
    while index < rule.attachment_count as usize {
        rule.attachments[index] = InvocationAttachmentPolicyProfile::new(
            HandleType::Endpoint,
            InvocationTransferModeSet::MOVE,
            shared::kernel_abi::ENDPOINT_RIGHT_INVOKE
                | shared::kernel_abi::ENDPOINT_RIGHT_SEND
                | shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE
                | shared::kernel_abi::ENDPOINT_RIGHT_WAIT_RECEIVE,
            boot::ENTROPY_RANDOM_MAX_OPERATION_UNITS,
            0,
        );
        index += 1;
    }
    rule
}
const fn pm_user_start_rule(shell: bool) -> InvocationPolicyRuleProfile {
    let mut rule = pm_start_rule();
    rule.ordinary_phase = if shell {
        shared::invocation_policy::PM_ORDINARY_SHELL_DISCRIMINATOR
    } else {
        shared::invocation_policy::PM_ORDINARY_FILE_DISCRIMINATOR
    };
    rule.attachment_count = 8;
    rule.attachments[1].maximum_rights = shared::namespace::RIGHT_READ
        | shared::namespace::RIGHT_REPORT_NODE_READY
        | if shell {
            shared::namespace::RIGHT_USER_ACTION
        } else {
            0
        };
    rule.attachments[2] = InvocationAttachmentPolicyProfile::new(
        HandleType::ByteSource,
        InvocationTransferModeSet::MOVE,
        shared::byte_stream::BYTE_SOURCE_KNOWN_RIGHTS,
        1,
        0,
    );
    rule.attachments[3] = InvocationAttachmentPolicyProfile::new(
        HandleType::ByteSink,
        InvocationTransferModeSet::MOVE,
        shared::byte_stream::BYTE_SINK_KNOWN_RIGHTS,
        1,
        0,
    );
    rule.attachments[4] = rule.attachments[3];
    rule.attachments[5] = InvocationAttachmentPolicyProfile::new(
        HandleType::Endpoint,
        InvocationTransferModeSet::MOVE,
        shared::kernel_abi::ENDPOINT_RIGHT_INVOKE,
        1,
        0,
    );
    rule.attachments[6] = rule.attachments[5];
    rule.attachments[7] = if shell {
        rule.attachments[5]
    } else {
        InvocationAttachmentPolicyProfile::new(
            HandleType::ServiceReference,
            InvocationTransferModeSet::MOVE,
            3,
            1,
            0,
        )
    };
    rule
}
pub static PM_START_INVOCATION_RULES: [InvocationPolicyRuleProfile; 14] = [
    pm_start_rule(),
    {
        let mut rule = pm_start_rule();
        rule.ordinary_phase = shared::invocation_policy::PM_ORDINARY_UART_DISCRIMINATOR;
        rule.attachment_count = 5;
        rule.attachments[1].maximum_rights =
            shared::namespace::RIGHT_READ | shared::namespace::RIGHT_REPORT_NODE_READY;
        rule.attachments[2] = InvocationAttachmentPolicyProfile::new(
            HandleType::Endpoint,
            InvocationTransferModeSet::MOVE,
            shared::kernel_abi::ENDPOINT_RIGHT_INVOKE,
            1,
            0,
        );
        rule.attachments[3] = InvocationAttachmentPolicyProfile::new(
            HandleType::ByteSink,
            InvocationTransferModeSet::MOVE,
            shared::byte_stream::BYTE_SINK_KNOWN_RIGHTS,
            1,
            0,
        );
        rule.attachments[4] = InvocationAttachmentPolicyProfile::new(
            HandleType::ByteSource,
            InvocationTransferModeSet::MOVE,
            shared::byte_stream::BYTE_SOURCE_KNOWN_RIGHTS,
            1,
            0,
        );
        rule
    },
    {
        let mut rule = pm_start_rule();
        rule.ordinary_phase = shared::invocation_policy::PM_ORDINARY_TERMINAL_DISCRIMINATOR;
        rule.attachment_count = 8;
        rule.attachments[1].maximum_rights =
            shared::namespace::RIGHT_READ | shared::namespace::RIGHT_REPORT_NODE_READY;
        rule.attachments[2] = InvocationAttachmentPolicyProfile::new(
            HandleType::ByteSource,
            InvocationTransferModeSet::MOVE,
            shared::byte_stream::BYTE_SOURCE_KNOWN_RIGHTS,
            1,
            0,
        );
        rule.attachments[3] = InvocationAttachmentPolicyProfile::new(
            HandleType::ByteSink,
            InvocationTransferModeSet::MOVE,
            shared::byte_stream::BYTE_SINK_KNOWN_RIGHTS,
            1,
            0,
        );
        rule.attachments[4] = InvocationAttachmentPolicyProfile::new(
            HandleType::Endpoint,
            InvocationTransferModeSet::MOVE,
            shared::kernel_abi::ENDPOINT_RIGHT_INVOKE,
            1,
            0,
        );
        rule.attachments[5] = rule.attachments[4];
        rule.attachments[6] = rule.attachments[4];
        rule.attachments[7] = InvocationAttachmentPolicyProfile::new(
            HandleType::Endpoint,
            InvocationTransferModeSet::MOVE,
            ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE,
            1,
            0,
        );
        rule
    },
    pm_endpoint_start_rule(1),
    pm_endpoint_start_rule(2),
    pm_endpoint_start_rule(3),
    pm_endpoint_start_rule(4),
    pm_endpoint_start_rule(5),
    pm_endpoint_start_rule(6),
    pm_user_start_rule(true),
    pm_user_start_rule(false),
    {
        let mut rule = mm_system_memory_rule(shared::process_service::FETCH_COMPLETION);
        rule.minimum_inline_words = 2;
        rule.maximum_inline_words = 2;
        rule
    },
    {
        let mut rule = mm_system_memory_rule(shared::process_service::CONFIRM_COMPLETION);
        rule.minimum_inline_words = 2;
        rule.maximum_inline_words = 2;
        rule.minimum_descriptor_words = 4;
        rule.maximum_descriptor_words = 4;
        rule
    },
    {
        let mut rule = mm_system_memory_rule(shared::process_service::STOP_ORDINARY);
        rule.minimum_inline_words = 2;
        rule.maximum_inline_words = 2;
        rule
    },
];
pub static PM_START_ENDPOINT_POLICY: MachineEndpointPolicyProfile = MachineEndpointPolicyProfile {
    operation_set_id: shared::process_service::OPERATION_SET_ID,
    invocation_policy_id: PM_START_INVOCATION_POLICY_ID,
    trampoline_id: PM_START_TRAMPOLINE_ID,
    rules: &PM_START_INVOCATION_RULES,
};

const NAMESPACE_READ_BUDGET: InvocationBudgetProfile =
    InvocationBudgetProfile::new(NAMESPACE_CPU_RESERVATION_TICKS, 0, 0, 0);
pub static NAMESPACE_INVOCATION_RULES: [InvocationPolicyRuleProfile; 10] = [
    {
        let mut attachments = InvocationPolicyRuleProfile::empty_attachments();
        attachments[0] = InvocationAttachmentPolicyProfile::new(
            HandleType::Buffer,
            InvocationTransferModeSet::BORROW,
            BUFFER_RIGHT_READ,
            0,
            0,
        );
        attachments[1] = InvocationAttachmentPolicyProfile::new(
            HandleType::Namespace,
            InvocationTransferModeSet::BORROW,
            0,
            0,
            0,
        );
        InvocationPolicyRuleProfile {
            ordinary_phase: 0,
            operation: shared::namespace::READ,
            mode: InvokeMode::Start,
            call_kind: InvocationCallKind::Own,
            minimum_inline_words: 2,
            maximum_inline_words: 2,
            minimum_descriptor_words: 1,
            maximum_descriptor_words: 1,
            attachment_count: 2,
            attachments,
            decision: InvocationPolicyDecisionProfile {
                operation_units: 1,
                maximum_call_ticks: NAMESPACE_MAX_CALL_TICKS,
                reservation: NAMESPACE_READ_BUDGET,
                per_origin_outstanding_limit: 1,
                per_origin_budget_limit: NAMESPACE_READ_BUDGET,
                maximum_delegation_depth: 0,
                bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
            },
        }
    },
    {
        let mut attachments = InvocationPolicyRuleProfile::empty_attachments();
        attachments[0] = InvocationAttachmentPolicyProfile::new(
            HandleType::Namespace,
            InvocationTransferModeSet::BORROW,
            0,
            0,
            0,
        );
        InvocationPolicyRuleProfile {
            ordinary_phase: 0,
            operation: shared::namespace::REPORT_HANDOFF,
            mode: InvokeMode::Start,
            call_kind: InvocationCallKind::Own,
            minimum_inline_words: 0,
            maximum_inline_words: 0,
            minimum_descriptor_words: 0,
            maximum_descriptor_words: 0,
            attachment_count: 1,
            attachments,
            decision: InvocationPolicyDecisionProfile {
                operation_units: 1,
                maximum_call_ticks: NAMESPACE_MAX_CALL_TICKS,
                reservation: NAMESPACE_READ_BUDGET,
                per_origin_outstanding_limit: 1,
                per_origin_budget_limit: NAMESPACE_READ_BUDGET,
                maximum_delegation_depth: 0,
                bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
            },
        }
    },
    {
        let mut attachments = InvocationPolicyRuleProfile::empty_attachments();
        attachments[0] = InvocationAttachmentPolicyProfile::new(
            HandleType::Namespace,
            InvocationTransferModeSet::BORROW,
            0,
            0,
            0,
        );
        InvocationPolicyRuleProfile {
            ordinary_phase: 0,
            operation: shared::namespace::LAUNCH_NODE,
            mode: InvokeMode::Start,
            call_kind: InvocationCallKind::Own,
            minimum_inline_words: 1,
            maximum_inline_words: 1,
            minimum_descriptor_words: 0,
            maximum_descriptor_words: 0,
            attachment_count: 1,
            attachments,
            decision: InvocationPolicyDecisionProfile {
                operation_units: 1,
                maximum_call_ticks: NAMESPACE_MAX_CALL_TICKS,
                reservation: NAMESPACE_READ_BUDGET,
                per_origin_outstanding_limit: 1,
                per_origin_budget_limit: NAMESPACE_READ_BUDGET,
                maximum_delegation_depth: 0,
                bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
            },
        }
    },
    {
        let mut attachments = InvocationPolicyRuleProfile::empty_attachments();
        attachments[0] = InvocationAttachmentPolicyProfile::new(
            HandleType::Namespace,
            InvocationTransferModeSet::BORROW,
            0,
            0,
            0,
        );
        InvocationPolicyRuleProfile {
            ordinary_phase: 0,
            operation: shared::namespace::STOP_NODE,
            mode: InvokeMode::Start,
            call_kind: InvocationCallKind::Own,
            minimum_inline_words: 2,
            maximum_inline_words: 2,
            minimum_descriptor_words: 0,
            maximum_descriptor_words: 0,
            attachment_count: 1,
            attachments,
            decision: InvocationPolicyDecisionProfile {
                operation_units: 1,
                maximum_call_ticks: NAMESPACE_MAX_CALL_TICKS,
                reservation: NAMESPACE_READ_BUDGET,
                per_origin_outstanding_limit: 1,
                per_origin_budget_limit: NAMESPACE_READ_BUDGET,
                maximum_delegation_depth: 0,
                bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
            },
        }
    },
    {
        let mut attachments = InvocationPolicyRuleProfile::empty_attachments();
        attachments[0] = InvocationAttachmentPolicyProfile::new(
            HandleType::Namespace,
            InvocationTransferModeSet::BORROW,
            0,
            0,
            0,
        );
        InvocationPolicyRuleProfile {
            ordinary_phase: 0,
            operation: shared::namespace::REPORT_NODE_READY,
            mode: InvokeMode::Start,
            call_kind: InvocationCallKind::Own,
            minimum_inline_words: 0,
            maximum_inline_words: 0,
            minimum_descriptor_words: 0,
            maximum_descriptor_words: 0,
            attachment_count: 1,
            attachments,
            decision: InvocationPolicyDecisionProfile {
                operation_units: 1,
                maximum_call_ticks: NAMESPACE_MAX_CALL_TICKS,
                reservation: NAMESPACE_READ_BUDGET,
                per_origin_outstanding_limit: 1,
                per_origin_budget_limit: NAMESPACE_READ_BUDGET,
                maximum_delegation_depth: 0,
                bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
            },
        }
    },
    {
        let mut attachments = InvocationPolicyRuleProfile::empty_attachments();
        attachments[0] = InvocationAttachmentPolicyProfile::new(
            HandleType::Namespace,
            InvocationTransferModeSet::BORROW,
            0,
            0,
            0,
        );
        InvocationPolicyRuleProfile {
            ordinary_phase: 0,
            operation: shared::namespace::OBSERVE_NODE,
            mode: InvokeMode::Start,
            call_kind: InvocationCallKind::Own,
            minimum_inline_words: 2,
            maximum_inline_words: 2,
            minimum_descriptor_words: 0,
            maximum_descriptor_words: 0,
            attachment_count: 1,
            attachments,
            decision: InvocationPolicyDecisionProfile {
                operation_units: 1,
                maximum_call_ticks: NAMESPACE_MAX_CALL_TICKS,
                reservation: NAMESPACE_READ_BUDGET,
                per_origin_outstanding_limit: 1,
                per_origin_budget_limit: NAMESPACE_READ_BUDGET,
                maximum_delegation_depth: 0,
                bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
            },
        }
    },
    namespace_user_action_rule(shared::namespace::USER_LOOKUP, true, false),
    namespace_user_action_rule(shared::namespace::USER_LAUNCH, true, true),
    namespace_user_action_rule(shared::namespace::USER_OBSERVE, false, false),
    namespace_user_action_rule(shared::namespace::USER_STOP, false, false),
];
const fn namespace_user_action_rule(
    operation: shared::kernel_abi::OperationId,
    body: bool,
    launch: bool,
) -> InvocationPolicyRuleProfile {
    let mut attachments = InvocationPolicyRuleProfile::empty_attachments();
    attachments[0] = InvocationAttachmentPolicyProfile::new(
        HandleType::Namespace,
        InvocationTransferModeSet::BORROW,
        0,
        0,
        0,
    );
    if body {
        attachments[1] = InvocationAttachmentPolicyProfile::new(
            HandleType::Buffer,
            InvocationTransferModeSet::BORROW,
            BUFFER_RIGHT_READ,
            1,
            0,
        );
    }
    if launch {
        attachments[2] = InvocationAttachmentPolicyProfile::new(
            HandleType::ByteSource,
            InvocationTransferModeSet::MOVE,
            shared::byte_stream::BYTE_SOURCE_KNOWN_RIGHTS,
            1,
            0,
        );
        attachments[3] = InvocationAttachmentPolicyProfile::new(
            HandleType::ByteSink,
            InvocationTransferModeSet::MOVE,
            shared::byte_stream::BYTE_SINK_KNOWN_RIGHTS,
            1,
            0,
        );
        attachments[4] = attachments[3];
        attachments[5] = InvocationAttachmentPolicyProfile::new(
            HandleType::ServiceReference,
            InvocationTransferModeSet::MOVE,
            3,
            1,
            0,
        );
    }
    InvocationPolicyRuleProfile {
        ordinary_phase: 0,
        operation,
        mode: InvokeMode::Start,
        call_kind: InvocationCallKind::Own,
        minimum_inline_words: 2,
        maximum_inline_words: 2,
        minimum_descriptor_words: 0,
        maximum_descriptor_words: 0,
        attachment_count: if launch {
            6
        } else if body {
            2
        } else {
            1
        },
        attachments,
        decision: InvocationPolicyDecisionProfile {
            operation_units: 1,
            maximum_call_ticks: NAMESPACE_MAX_CALL_TICKS,
            reservation: NAMESPACE_READ_BUDGET,
            per_origin_outstanding_limit: 1,
            per_origin_budget_limit: NAMESPACE_READ_BUDGET,
            maximum_delegation_depth: 0,
            bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
        },
    }
}

pub static NAMESPACE_ENDPOINT_POLICY: MachineEndpointPolicyProfile = MachineEndpointPolicyProfile {
    operation_set_id: shared::namespace::OPERATION_SET_ID,
    invocation_policy_id: NAMESPACE_INVOCATION_POLICY_ID,
    trampoline_id: NAMESPACE_TRAMPOLINE_ID,
    rules: &NAMESPACE_INVOCATION_RULES,
};

/// Exact phase rules bind both admission and the original retained terminal request.
const fn mm_ordinary_rule(phase: u8) -> InvocationPolicyRuleProfile {
    let mut rule =
        mm_system_memory_rule(shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_ORDINARY_BEGIN);
    rule.ordinary_phase = phase;
    rule.minimum_descriptor_words = 3;
    rule.maximum_descriptor_words = 3;
    rule.attachment_count = 1;
    rule.attachments[0] = InvocationAttachmentPolicyProfile::new(
        HandleType::Buffer,
        InvocationTransferModeSet::BORROW,
        BUFFER_RIGHT_READ,
        0,
        0,
    );
    if (phase >= 2 && phase <= 5) || phase == 8 || phase == 10 {
        rule.attachment_count = 2;
        rule.attachments[1] = InvocationAttachmentPolicyProfile::new(
            HandleType::Buffer,
            InvocationTransferModeSet::BORROW,
            BUFFER_RIGHT_READ,
            1,
            0,
        );
        rule.decision.bulk_terminal_disposition = BulkTerminalDisposition::ReturnOnAnyTerminal;
    } else if phase == 9 {
        rule.attachment_count = 2;
        rule.attachments[1] = InvocationAttachmentPolicyProfile::new(
            HandleType::ServiceReference,
            InvocationTransferModeSet::BORROW,
            1,
            1,
            0,
        );
    } else if phase == 6 {
        rule.attachment_count = 2;
        rule.attachments[1] = InvocationAttachmentPolicyProfile::new(
            HandleType::Source,
            InvocationTransferModeSet::MOVE,
            0,
            0,
            0,
        );
    }
    rule
}

pub static C4_MM_SYSTEM_MEMORY_INVOCATION_RULES: [InvocationPolicyRuleProfile;
    shared::invocation_policy::MAX_INVOCATION_POLICY_RULES_PER_SET] = {
    let mut commit =
        mm_system_memory_rule(shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS);
    commit.minimum_descriptor_words = 2;
    commit.maximum_descriptor_words = 2;
    let mut decommit = commit;
    decommit.operation = shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS;
    let mut begin_source =
        mm_system_memory_rule(shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_BEGIN_SOURCE);
    begin_source.attachment_count = 1;
    begin_source.attachments[0] = InvocationAttachmentPolicyProfile::new(
        HandleType::Buffer,
        InvocationTransferModeSet::BORROW,
        BUFFER_RIGHT_READ,
        0,
        0,
    );
    let mut write_source = begin_source;
    write_source.operation = shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_WRITE_SOURCE;
    write_source.attachments[0].maximum_operation_budget = 1;
    write_source.minimum_descriptor_words = 2;
    write_source.maximum_descriptor_words = 2;
    write_source.decision.bulk_terminal_disposition = BulkTerminalDisposition::ReturnOnAnyTerminal;
    [
        mm_system_memory_rule(MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT),
        mm_system_memory_rule(MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT),
        mm_system_memory_rule(MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW),
        mm_system_memory_rule(MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW),
        mm_system_memory_rule(shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS),
        commit,
        decommit,
        mm_system_memory_rule(shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS),
        begin_source,
        write_source,
        mm_system_memory_rule(shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_SEAL_SOURCE),
        mm_system_memory_rule(shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_QUERY_SOURCE),
        mm_system_memory_rule(shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_CANCEL_SOURCE),
        mm_ordinary_rule(1),
        mm_ordinary_rule(2),
        mm_ordinary_rule(3),
        mm_ordinary_rule(4),
        mm_ordinary_rule(5),
        mm_ordinary_rule(6),
        mm_ordinary_rule(7),
        mm_ordinary_rule(8),
        mm_ordinary_rule(9),
        mm_ordinary_rule(10),
        mm_system_memory_rule(shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_ORDINARY_QUERY),
        mm_system_memory_rule(shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_ORDINARY_CANCEL),
    ]
};

pub static C4_MM_SYSTEM_MEMORY_ENDPOINT_POLICY: MachineEndpointPolicyProfile =
    MachineEndpointPolicyProfile {
        operation_set_id: C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
        invocation_policy_id: MM_SYSTEM_MEMORY_INVOCATION_POLICY_ID,
        trampoline_id: MM_SYSTEM_MEMORY_TRAMPOLINE_ID,
        rules: &C4_MM_SYSTEM_MEMORY_INVOCATION_RULES,
    };

const BLOCK_DRIVER_IO_BUDGET: InvocationBudgetProfile = InvocationBudgetProfile::new(
    BLOCK_DRIVER_CPU_RESERVATION_TICKS,
    0,
    shared::system_boot::BLOCK_DRIVER_MAX_TRANSFER_BYTES,
    1,
);
const BLOCK_DRIVER_FLUSH_BUDGET: InvocationBudgetProfile =
    InvocationBudgetProfile::new(BLOCK_DRIVER_CPU_RESERVATION_TICKS, 0, 0, 1);

const fn block_driver_io_rule(
    operation: shared::kernel_abi::OperationId,
    maximum_buffer_rights: u64,
) -> InvocationPolicyRuleProfile {
    let mut attachments = InvocationPolicyRuleProfile::empty_attachments();
    attachments[0] = InvocationAttachmentPolicyProfile::new(
        HandleType::Buffer,
        InvocationTransferModeSet::BORROW,
        maximum_buffer_rights,
        1,
        0,
    );
    InvocationPolicyRuleProfile {
        ordinary_phase: 0,
        operation,
        mode: InvokeMode::Start,
        call_kind: InvocationCallKind::Own,
        minimum_inline_words: 2,
        maximum_inline_words: 2,
        minimum_descriptor_words: 1,
        maximum_descriptor_words: 1,
        attachment_count: 1,
        attachments,
        decision: InvocationPolicyDecisionProfile {
            operation_units: 1,
            maximum_call_ticks: BLOCK_DRIVER_MAX_CALL_TICKS,
            reservation: BLOCK_DRIVER_IO_BUDGET,
            per_origin_outstanding_limit: 1,
            per_origin_budget_limit: BLOCK_DRIVER_IO_BUDGET,
            maximum_delegation_depth: 0,
            bulk_terminal_disposition: BulkTerminalDisposition::ReturnOnAnyTerminal,
        },
    }
}

const fn block_driver_scalar_rule(
    operation: shared::kernel_abi::OperationId,
) -> InvocationPolicyRuleProfile {
    InvocationPolicyRuleProfile {
        ordinary_phase: 0,
        operation,
        mode: InvokeMode::Start,
        call_kind: InvocationCallKind::Own,
        minimum_inline_words: 0,
        maximum_inline_words: 0,
        minimum_descriptor_words: 0,
        maximum_descriptor_words: 0,
        attachment_count: 0,
        attachments: InvocationPolicyRuleProfile::empty_attachments(),
        decision: InvocationPolicyDecisionProfile {
            operation_units: 1,
            maximum_call_ticks: BLOCK_DRIVER_MAX_CALL_TICKS,
            reservation: BLOCK_DRIVER_FLUSH_BUDGET,
            per_origin_outstanding_limit: 1,
            per_origin_budget_limit: BLOCK_DRIVER_FLUSH_BUDGET,
            maximum_delegation_depth: 0,
            bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
        },
    }
}

pub static BLOCK_DRIVER_SERVICE_INVOCATION_RULES: [InvocationPolicyRuleProfile; 4] = [
    block_driver_io_rule(
        BLOCK_SERVICE_OPERATION_READ,
        BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
    ),
    block_driver_io_rule(
        BLOCK_SERVICE_OPERATION_WRITE,
        BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
    ),
    block_driver_scalar_rule(BLOCK_SERVICE_OPERATION_FLUSH),
    block_driver_scalar_rule(BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE),
];

pub static BLOCK_DRIVER_SERVICE_ENDPOINT_POLICY: MachineEndpointPolicyProfile =
    MachineEndpointPolicyProfile {
        operation_set_id: BLOCK_SERVICE_OPERATION_SET_ID,
        invocation_policy_id: BLOCK_DRIVER_SERVICE_INVOCATION_POLICY_ID,
        trampoline_id: BLOCK_DRIVER_SERVICE_TRAMPOLINE_ID,
        rules: &BLOCK_DRIVER_SERVICE_INVOCATION_RULES,
    };

const RNG_DRIVER_SOURCE_BUDGET: InvocationBudgetProfile = InvocationBudgetProfile::new(
    RNG_DRIVER_CPU_RESERVATION_TICKS,
    0,
    shared::entropy_source::ENTROPY_SOURCE_BATCH_BYTES,
    1,
);

const RNG_DRIVER_SOURCE_RULE: InvocationPolicyRuleProfile = {
    let mut attachments = InvocationPolicyRuleProfile::empty_attachments();
    attachments[0] = InvocationAttachmentPolicyProfile::new(
        HandleType::Buffer,
        InvocationTransferModeSet::BORROW,
        BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
        ENTROPY_SOURCE_BULK_OPERATION_BUDGET,
        0,
    );
    InvocationPolicyRuleProfile {
        ordinary_phase: 0,
        operation: ENTROPY_SOURCE_OPERATION_FILL_BATCH,
        mode: InvokeMode::Start,
        call_kind: InvocationCallKind::Own,
        minimum_inline_words: 0,
        maximum_inline_words: 0,
        minimum_descriptor_words: 1,
        maximum_descriptor_words: 1,
        attachment_count: 1,
        attachments,
        decision: InvocationPolicyDecisionProfile {
            operation_units: 1,
            maximum_call_ticks: RNG_DRIVER_MAX_CALL_TICKS,
            reservation: RNG_DRIVER_SOURCE_BUDGET,
            per_origin_outstanding_limit: 1,
            per_origin_budget_limit: RNG_DRIVER_SOURCE_BUDGET,
            maximum_delegation_depth: 0,
            bulk_terminal_disposition: BulkTerminalDisposition::ReturnOnAnyTerminal,
        },
    }
};

pub static RNG_DRIVER_SOURCE_INVOCATION_RULES: [InvocationPolicyRuleProfile; 1] =
    [RNG_DRIVER_SOURCE_RULE];

pub static RNG_DRIVER_SOURCE_ENDPOINT_POLICY: MachineEndpointPolicyProfile =
    MachineEndpointPolicyProfile {
        operation_set_id: ENTROPY_SOURCE_OPERATION_SET_ID,
        invocation_policy_id: RNG_DRIVER_SOURCE_INVOCATION_POLICY_ID,
        trampoline_id: RNG_DRIVER_SOURCE_TRAMPOLINE_ID,
        rules: &RNG_DRIVER_SOURCE_INVOCATION_RULES,
    };

const RAW_STORE_BUFFER_BUDGET: InvocationBudgetProfile = InvocationBudgetProfile::new(
    RAW_STORE_CPU_RESERVATION_TICKS,
    0,
    shared::raw_store_service::RAW_STORE_SERVICE_MAX_CHUNK_BYTES,
    1,
);
const RAW_STORE_SCALAR_BUDGET: InvocationBudgetProfile =
    InvocationBudgetProfile::new(RAW_STORE_CPU_RESERVATION_TICKS, 0, 0, 0);

const fn raw_store_buffer_rule(
    operation: shared::kernel_abi::OperationId,
    inline_words: u8,
    descriptor_words: u8,
    maximum_buffer_rights: u64,
) -> InvocationPolicyRuleProfile {
    let mut attachments = InvocationPolicyRuleProfile::empty_attachments();
    attachments[0] = InvocationAttachmentPolicyProfile::new(
        HandleType::Buffer,
        InvocationTransferModeSet::BORROW,
        maximum_buffer_rights,
        1,
        0,
    );
    InvocationPolicyRuleProfile {
        ordinary_phase: 0,
        operation,
        mode: InvokeMode::Start,
        call_kind: InvocationCallKind::Own,
        minimum_inline_words: inline_words,
        maximum_inline_words: inline_words,
        minimum_descriptor_words: descriptor_words,
        maximum_descriptor_words: descriptor_words,
        attachment_count: 1,
        attachments,
        decision: InvocationPolicyDecisionProfile {
            operation_units: 1,
            maximum_call_ticks: RAW_STORE_MAX_CALL_TICKS,
            reservation: RAW_STORE_BUFFER_BUDGET,
            per_origin_outstanding_limit: 1,
            per_origin_budget_limit: RAW_STORE_BUFFER_BUDGET,
            maximum_delegation_depth: 0,
            bulk_terminal_disposition: BulkTerminalDisposition::ReturnOnAnyTerminal,
        },
    }
}

const fn raw_store_scalar_rule(
    operation: shared::kernel_abi::OperationId,
    inline_words: u8,
    descriptor_words: u8,
) -> InvocationPolicyRuleProfile {
    InvocationPolicyRuleProfile {
        ordinary_phase: 0,
        operation,
        mode: InvokeMode::Start,
        call_kind: InvocationCallKind::Own,
        minimum_inline_words: inline_words,
        maximum_inline_words: inline_words,
        minimum_descriptor_words: descriptor_words,
        maximum_descriptor_words: descriptor_words,
        attachment_count: 0,
        attachments: InvocationPolicyRuleProfile::empty_attachments(),
        decision: InvocationPolicyDecisionProfile {
            operation_units: 1,
            maximum_call_ticks: RAW_STORE_MAX_CALL_TICKS,
            reservation: RAW_STORE_SCALAR_BUDGET,
            per_origin_outstanding_limit: 1,
            per_origin_budget_limit: RAW_STORE_SCALAR_BUDGET,
            maximum_delegation_depth: 0,
            bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
        },
    }
}

pub static RAW_STORE_SERVICE_INVOCATION_RULES: [InvocationPolicyRuleProfile; 12] = [
    raw_store_buffer_rule(
        RAW_STORE_OPERATION_DESCRIBE_SESSION,
        0,
        1,
        BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
    ),
    raw_store_buffer_rule(
        RAW_STORE_OPERATION_READ_OBJECT_RANGE,
        0,
        7,
        BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
    ),
    raw_store_buffer_rule(
        RAW_STORE_OPERATION_READ_REF,
        0,
        5,
        BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
    ),
    raw_store_scalar_rule(RAW_STORE_OPERATION_DESCRIBE_CAPACITY, 0, 0),
    raw_store_scalar_rule(RAW_STORE_OPERATION_BEGIN_OBJECT_PUT, 2, 4),
    // §433: the attachment maximum must equal the assembler raw window's sealed
    // WriteTransferred custody rights (Read|Write). The bulk custody gate requires the
    // requested descriptor rights to match the sealed share mode exactly, so a Read-only
    // maximum made every assembler WriteObjectChunk invoke fail with OperationDenied(7).
    raw_store_buffer_rule(
        RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK,
        2,
        2,
        BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
    ),
    raw_store_scalar_rule(RAW_STORE_OPERATION_COMMIT_OBJECT_PUT, 1, 0),
    raw_store_scalar_rule(RAW_STORE_OPERATION_ABORT_OBJECT_PUT, 1, 0),
    raw_store_scalar_rule(RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF, 1, 13),
    raw_store_scalar_rule(RAW_STORE_OPERATION_RELEASE_OBJECT, 1, 4),
    raw_store_scalar_rule(RAW_STORE_OPERATION_PROBE_READY, 0, 0),
    raw_store_scalar_rule(RAW_STORE_OPERATION_DESCRIBE_PHYSICAL_HEADROOM, 0, 0),
];

pub static RAW_STORE_SERVICE_ENDPOINT_POLICY: MachineEndpointPolicyProfile =
    MachineEndpointPolicyProfile {
        operation_set_id: RAW_STORE_SERVICE_OPERATION_SET_ID,
        invocation_policy_id: RAW_STORE_SERVICE_INVOCATION_POLICY_ID,
        trampoline_id: RAW_STORE_SERVICE_TRAMPOLINE_ID,
        rules: &RAW_STORE_SERVICE_INVOCATION_RULES,
    };

pub fn block_driver_initial_handle_policies(
    initial_handle_plan_digest: [u8; 32],
) -> Option<[MachineInitialHandlePolicy; 5]> {
    if initial_handle_plan_digest == [0; 32] {
        return None;
    }
    let mut handles = [MachineInitialHandlePolicy {
        initial_handle_plan_digest,
        handle_index: 0,
        deadline_window_ticks: SYSTEM_ROOT_HANDLE_DEADLINE_WINDOW_TICKS,
        publication: MachineHandlePublicationProfile::None,
    }; 5];
    let mut index = 0;
    while index < handles.len() {
        handles[index].handle_index = index as u32;
        index += 1;
    }
    handles[BLOCK_DRIVER_SERVICE_ENDPOINT_SLOT as usize].publication =
        MachineHandlePublicationProfile::Endpoint(&BLOCK_DRIVER_SERVICE_ENDPOINT_POLICY);
    handles[BLOCK_DRIVER_BOOT_CLOCK_SLOT as usize].publication =
        MachineHandlePublicationProfile::MachineFacet(MachineFacetPolicyProfile {
            operation_set_id: BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
            facet_policy_id: BOOT_CLOCK_FACET_POLICY_ID,
        });
    handles[BLOCK_DRIVER_DEVICE_SLOT as usize].publication =
        MachineHandlePublicationProfile::Device(MachineDevicePolicyProfile {
            platform_resource_digest: boot_block_resource_digest(),
            device_class: DeviceClass::Block,
            isolation: DmaIsolation::NoIommuBounce,
            grant_rights: BLOCK_DRIVER_DEVICE_RIGHTS,
            activation_policy_revision: BLOCK_DRIVER_DEVICE_ACTIVATION_POLICY_REVISION,
            normal_block_start_lba: normal_block_namespace_start_lba(),
            logical_block_bytes: LOGICAL_BLOCK_BYTES,
        });
    Some(handles)
}

/// Derive the machine-owned DMA approval from the mapping index proven by the root ELF producer.
/// The caller still has to bind this profile to the exact root/package/plan in the complete
/// BootServiceSet policy; this value alone is not authority.
pub const fn block_driver_dma_window_profile(
    mapping_index: u32,
) -> Option<MachineDriverDmaWindowProfile> {
    if mapping_index >= MAX_ROOT_IMAGE_MAPPINGS as u32 {
        return None;
    }
    Some(MachineDriverDmaWindowProfile {
        profile_key: shared::system_boot::BLOCK_DRIVER_DMA_PROFILE_KEY,
        mapping_index,
        page_count: shared::system_boot::BLOCK_DRIVER_DMA_PAGE_COUNT,
        kind: PinnedDmaKind::DriverPrivateBounce,
        allowed_direction: DmaDirection::Bidirectional,
        buffer_operation_budget: BLOCK_DRIVER_DMA_BUFFER_OPERATION_BUDGET,
        buffer_deadline_window_ticks: BLOCK_DRIVER_DMA_BUFFER_DEADLINE_WINDOW_TICKS,
    })
}

pub fn rng_driver_initial_handle_policies(
    initial_handle_plan_digest: [u8; 32],
) -> Option<[MachineInitialHandlePolicy; 5]> {
    if initial_handle_plan_digest == [0; 32] {
        return None;
    }
    let mut handles = [MachineInitialHandlePolicy {
        initial_handle_plan_digest,
        handle_index: 0,
        deadline_window_ticks: SYSTEM_ROOT_HANDLE_DEADLINE_WINDOW_TICKS,
        publication: MachineHandlePublicationProfile::None,
    }; 5];
    let mut index = 0;
    while index < handles.len() {
        handles[index].handle_index = index as u32;
        index += 1;
    }
    handles[RNG_DRIVER_SOURCE_ENDPOINT_SLOT as usize].publication =
        MachineHandlePublicationProfile::Endpoint(&RNG_DRIVER_SOURCE_ENDPOINT_POLICY);
    handles[RNG_DRIVER_BOOT_CLOCK_SLOT as usize].publication =
        MachineHandlePublicationProfile::MachineFacet(MachineFacetPolicyProfile {
            operation_set_id: BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
            facet_policy_id: BOOT_CLOCK_FACET_POLICY_ID,
        });
    handles[RNG_DRIVER_DEVICE_SLOT as usize].publication =
        MachineHandlePublicationProfile::Device(MachineDevicePolicyProfile {
            platform_resource_digest: rng_resource_digest(),
            device_class: DeviceClass::Entropy,
            isolation: DmaIsolation::NoIommuBounce,
            grant_rights: RNG_DRIVER_DEVICE_RIGHTS,
            activation_policy_revision: RNG_DRIVER_DEVICE_ACTIVATION_POLICY_REVISION,
            normal_block_start_lba: 0,
            logical_block_bytes: 0,
        });
    Some(handles)
}

pub fn raw_store_initial_handle_policies(
    initial_handle_plan_digest: [u8; 32],
) -> Option<[MachineInitialHandlePolicy; RAW_STORE_INITIAL_HANDLE_COUNT]> {
    if initial_handle_plan_digest == [0; 32] {
        return None;
    }
    let mut handles = [MachineInitialHandlePolicy {
        initial_handle_plan_digest,
        handle_index: 0,
        deadline_window_ticks: SYSTEM_ROOT_HANDLE_DEADLINE_WINDOW_TICKS,
        publication: MachineHandlePublicationProfile::None,
    }; RAW_STORE_INITIAL_HANDLE_COUNT];
    let mut index = 0;
    while index < handles.len() {
        handles[index].handle_index = index as u32;
        index += 1;
    }
    handles[RAW_STORE_SERVICE_ENDPOINT_SLOT as usize].publication =
        MachineHandlePublicationProfile::Endpoint(&RAW_STORE_SERVICE_ENDPOINT_POLICY);
    handles[RAW_STORE_BOOT_CLOCK_SLOT as usize].publication =
        MachineHandlePublicationProfile::MachineFacet(MachineFacetPolicyProfile {
            operation_set_id: BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
            facet_policy_id: BOOT_CLOCK_FACET_POLICY_ID,
        });
    Some(handles)
}

pub const fn raw_store_bulk_buffer_profiles(
    read_mapping_index: u32,
    write_mapping_index: u32,
) -> Option<[MachineBulkBufferWindowProfile; 2]> {
    if read_mapping_index >= MAX_ROOT_IMAGE_MAPPINGS as u32
        || write_mapping_index >= MAX_ROOT_IMAGE_MAPPINGS as u32
        || read_mapping_index == write_mapping_index
    {
        return None;
    }
    Some([
        MachineBulkBufferWindowProfile {
            profile_key: RAW_STORE_BLOCK_READ_PROFILE_KEY,
            owner_mapping_index: read_mapping_index,
            endpoint_client_slot: RAW_STORE_BLOCK_ENDPOINT_SLOT,
            page_count: shared::system_boot::RAW_STORE_BLOCK_BUFFER_PAGE_COUNT,
            mode: shared::system_boot::RAW_STORE_BLOCK_BUFFER_MODE,
            buffer_operation_budget: RAW_STORE_BLOCK_BUFFER_OPERATION_BUDGET,
            buffer_deadline_window_ticks: RAW_STORE_BLOCK_BUFFER_DEADLINE_WINDOW_TICKS,
        },
        MachineBulkBufferWindowProfile {
            profile_key: RAW_STORE_BLOCK_WRITE_PROFILE_KEY,
            owner_mapping_index: write_mapping_index,
            endpoint_client_slot: RAW_STORE_BLOCK_ENDPOINT_SLOT,
            page_count: shared::system_boot::RAW_STORE_BLOCK_BUFFER_PAGE_COUNT,
            mode: shared::system_boot::RAW_STORE_BLOCK_BUFFER_MODE,
            buffer_operation_budget: RAW_STORE_BLOCK_BUFFER_OPERATION_BUDGET,
            buffer_deadline_window_ticks: RAW_STORE_BLOCK_BUFFER_DEADLINE_WINDOW_TICKS,
        },
    ])
}

pub const fn rng_driver_dma_window_profile(
    mapping_index: u32,
) -> Option<MachineDriverDmaWindowProfile> {
    if mapping_index >= MAX_ROOT_IMAGE_MAPPINGS as u32 {
        return None;
    }
    Some(MachineDriverDmaWindowProfile {
        profile_key: shared::system_boot::RNG_DRIVER_DMA_PROFILE_KEY,
        mapping_index,
        page_count: shared::system_boot::RNG_DRIVER_DMA_PAGE_COUNT,
        kind: PinnedDmaKind::DriverPrivateBounce,
        allowed_direction: DmaDirection::DeviceWrites,
        buffer_operation_budget: RNG_DRIVER_DMA_BUFFER_OPERATION_BUDGET,
        buffer_deadline_window_ticks: RNG_DRIVER_DMA_BUFFER_DEADLINE_WINDOW_TICKS,
    })
}

/// Complete machine-owned half of the five exact `mm-v4.1` initial grants. The caller must pass the
/// BootObject digest of the canonical plan bytes; a zero digest is rejected before profile use.
pub fn mm_initial_handle_policies(
    initial_handle_plan_digest: [u8; 32],
) -> Option<[MachineInitialHandlePolicy; 5]> {
    if initial_handle_plan_digest == [0; 32] {
        return None;
    }
    let mut handles = [MachineInitialHandlePolicy {
        initial_handle_plan_digest,
        handle_index: 0,
        deadline_window_ticks: SYSTEM_ROOT_HANDLE_DEADLINE_WINDOW_TICKS,
        publication: MachineHandlePublicationProfile::None,
    }; 5];
    let mut index = 0;
    while index < handles.len() {
        handles[index].handle_index = index as u32;
        index += 1;
    }
    handles[MM_BOOT_CLOCK_SLOT as usize].publication =
        MachineHandlePublicationProfile::MachineFacet(MachineFacetPolicyProfile {
            operation_set_id: BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
            facet_policy_id: BOOT_CLOCK_FACET_POLICY_ID,
        });
    handles[MM_SYSTEM_MEMORY_ENDPOINT_SLOT as usize].publication =
        MachineHandlePublicationProfile::Endpoint(&MM_SYSTEM_MEMORY_ENDPOINT_POLICY);
    Some(handles)
}

pub fn c4_mm_initial_handle_policies(
    initial_handle_plan_digest: [u8; 32],
) -> Option<[MachineInitialHandlePolicy; 5]> {
    if initial_handle_plan_digest == [0; 32] {
        return None;
    }
    let mut handles = mm_initial_handle_policies(initial_handle_plan_digest)?;
    handles[MM_SYSTEM_MEMORY_ENDPOINT_SLOT as usize].publication =
        MachineHandlePublicationProfile::Endpoint(&C4_MM_SYSTEM_MEMORY_ENDPOINT_POLICY);
    Some(handles)
}

pub const PM_INITIAL_HANDLE_INTENTS: [InitialHandleIntent; PM_BOOT_CLOCK_SLOT as usize + 1] = {
    let mut intents = [InitialHandleIntent {
        target_slot: PM_PROCESS_SELF_SLOT,
        source_kind: BootHandleSourceKind::RootStartPermit,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: 0,
        rights: 0,
        operation_budget: 0,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: [0, 0],
    }; PM_BOOT_CLOCK_SLOT as usize + 1];
    intents[PM_PROCESS_SELF_SLOT as usize] = InitialHandleIntent {
        target_slot: PM_PROCESS_SELF_SLOT,
        source_kind: BootHandleSourceKind::ProcessSelf,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: PROCESS_SELF_INTERFACE_REVISION,
        rights: PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
        operation_budget: PM_PROCESS_SELF_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: PROCESS_SELF_INTERFACE_ID,
    };
    let mut root = PM_FIRST_CHILD_PERMIT_SLOT;
    while root <= PM_LAST_CHILD_PERMIT_SLOT {
        intents[root as usize] = InitialHandleIntent {
            target_slot: root,
            source_kind: BootHandleSourceKind::RootStartPermit,
            resource_key: 0,
            source_root_index: root,
            interface_revision: 0,
            rights: 0,
            operation_budget: 0,
            delegation_depth: 0,
            resource_units: 0,
            interface_id: [0, 0],
        };
        root += 1;
    }
    intents[PM_BOOT_CLOCK_SLOT as usize] = InitialHandleIntent {
        target_slot: PM_BOOT_CLOCK_SLOT,
        source_kind: BootHandleSourceKind::BootMonotonicClock,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
        rights: CLOCK_RIGHT_READ_NOW,
        operation_budget: PM_BOOT_CLOCK_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
    };
    intents
};

pub fn pm_initial_handle_policies(
    initial_handle_plan_digest: [u8; 32],
) -> Option<[MachineInitialHandlePolicy; PM_BOOT_CLOCK_SLOT as usize + 1]> {
    if initial_handle_plan_digest == [0; 32] {
        return None;
    }
    let mut handles = [MachineInitialHandlePolicy {
        initial_handle_plan_digest,
        handle_index: 0,
        deadline_window_ticks: SYSTEM_ROOT_HANDLE_DEADLINE_WINDOW_TICKS,
        publication: MachineHandlePublicationProfile::None,
    }; PM_BOOT_CLOCK_SLOT as usize + 1];
    let mut index = 0;
    while index < handles.len() {
        handles[index].handle_index = index as u32;
        index += 1;
    }
    handles[PM_BOOT_CLOCK_SLOT as usize].publication =
        MachineHandlePublicationProfile::MachineFacet(MachineFacetPolicyProfile {
            operation_set_id: BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
            facet_policy_id: BOOT_CLOCK_FACET_POLICY_ID,
        });
    Some(handles)
}

/// Construction input only. Live [`PM_INITIAL_HANDLE_INTENTS`] stays at seven roots;
/// 5.6 generation replaces that table atomically with ten permits, a relocated clock,
/// and [`C4_PM_GRANT_POLICY_REVISION`].
pub const C4_PM_INITIAL_HANDLE_INTENTS: [InitialHandleIntent; C4_PM_INITIAL_HANDLE_COUNT] = {
    let mut intents = [InitialHandleIntent {
        target_slot: PM_PROCESS_SELF_SLOT,
        source_kind: BootHandleSourceKind::RootStartPermit,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: 0,
        rights: 0,
        operation_budget: 0,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: [0, 0],
    }; C4_PM_INITIAL_HANDLE_COUNT];
    intents[PM_PROCESS_SELF_SLOT as usize] = InitialHandleIntent {
        target_slot: PM_PROCESS_SELF_SLOT,
        source_kind: BootHandleSourceKind::ProcessSelf,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: PROCESS_SELF_INTERFACE_REVISION,
        rights: PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
        operation_budget: PM_PROCESS_SELF_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: PROCESS_SELF_INTERFACE_ID,
    };
    let mut root = PM_FIRST_CHILD_PERMIT_SLOT;
    while root <= C4_PM_LAST_CHILD_PERMIT_SLOT {
        intents[root as usize] = InitialHandleIntent {
            target_slot: root,
            source_kind: BootHandleSourceKind::RootStartPermit,
            resource_key: 0,
            source_root_index: root,
            interface_revision: 0,
            rights: 0,
            operation_budget: 0,
            delegation_depth: 0,
            resource_units: 0,
            interface_id: [0, 0],
        };
        root += 1;
    }
    intents[C4_PM_BOOT_CLOCK_SLOT as usize] = InitialHandleIntent {
        target_slot: C4_PM_BOOT_CLOCK_SLOT,
        source_kind: BootHandleSourceKind::BootMonotonicClock,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
        rights: CLOCK_RIGHT_READ_NOW,
        operation_budget: PM_BOOT_CLOCK_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
    };
    intents
};

pub fn c4_pm_initial_handle_policies(
    initial_handle_plan_digest: [u8; 32],
) -> Option<[MachineInitialHandlePolicy; C4_PM_INITIAL_HANDLE_COUNT]> {
    if initial_handle_plan_digest == [0; 32] {
        return None;
    }
    let mut handles = [MachineInitialHandlePolicy {
        initial_handle_plan_digest,
        handle_index: 0,
        deadline_window_ticks: SYSTEM_ROOT_HANDLE_DEADLINE_WINDOW_TICKS,
        publication: MachineHandlePublicationProfile::None,
    }; C4_PM_INITIAL_HANDLE_COUNT];
    let mut index = 0;
    while index < handles.len() {
        handles[index].handle_index = index as u32;
        index += 1;
    }
    handles[C4_PM_BOOT_CLOCK_SLOT as usize].publication =
        MachineHandlePublicationProfile::MachineFacet(MachineFacetPolicyProfile {
            operation_set_id: BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
            facet_policy_id: BOOT_CLOCK_FACET_POLICY_ID,
        });
    Some(handles)
}

/// The two M1 PM tables are fixed local windows and require no allocator in machine input.
const fn m1_pm_intents<const N: usize>() -> [InitialHandleIntent; N] {
    assert!(
        N == shared::boot_policy::M1_SYSTEM_ROOT_COUNT as usize + 2
            || N == shared::boot_policy::M1_NORMAL_ROOT_COUNT as usize + 2
    );
    let root_count = N as u32 - 2;
    let mut intents = [InitialHandleIntent {
        target_slot: 0,
        source_kind: BootHandleSourceKind::RootStartPermit,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: 0,
        rights: 0,
        operation_budget: 0,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: [0, 0],
    }; N];
    intents[0] = InitialHandleIntent {
        target_slot: PM_PROCESS_SELF_SLOT,
        source_kind: BootHandleSourceKind::ProcessSelf,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: PROCESS_SELF_INTERFACE_REVISION,
        rights: PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
        operation_budget: PM_PROCESS_SELF_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: PROCESS_SELF_INTERFACE_ID,
    };
    let mut root = PM_FIRST_CHILD_PERMIT_SLOT;
    while root < root_count {
        intents[root as usize].target_slot = root;
        intents[root as usize].source_root_index = root;
        root += 1;
    }
    intents[root_count as usize] = InitialHandleIntent {
        target_slot: root_count,
        source_kind: BootHandleSourceKind::BootMonotonicClock,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
        rights: CLOCK_RIGHT_READ_NOW,
        operation_budget: PM_BOOT_CLOCK_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
    };
    intents[root_count as usize + 1] = InitialHandleIntent {
        target_slot: root_count + 1,
        source_kind: BootHandleSourceKind::EndpointProvider,
        resource_key: PM_START_RESOURCE_KEY,
        source_root_index: 0,
        interface_revision: shared::process_service::INTERFACE_REVISION,
        rights: shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE
            | shared::kernel_abi::ENDPOINT_RIGHT_WAIT_RECEIVE,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: PM_START_ENDPOINT_QUEUE_UNITS,
        interface_id: shared::process_service::INTERFACE_ID,
    };
    intents
}

pub const M1_SYSTEM_PM_INITIAL_HANDLE_INTENTS: [InitialHandleIntent; 11] = m1_pm_intents();
pub const M1_NORMAL_PM_INITIAL_HANDLE_INTENTS: [InitialHandleIntent; 6] = m1_pm_intents();

pub const fn m1_pm_initial_handle_intents(system: bool) -> &'static [InitialHandleIntent] {
    if system {
        &M1_SYSTEM_PM_INITIAL_HANDLE_INTENTS
    } else {
        &M1_NORMAL_PM_INITIAL_HANDLE_INTENTS
    }
}

/// Return one machine-approved publication record for the local PM table.
pub fn m1_pm_initial_handle_policy(
    initial_handle_plan_digest: [u8; 32],
    system: bool,
    index: u32,
) -> Option<MachineInitialHandlePolicy> {
    let root_count = if system {
        shared::boot_policy::M1_SYSTEM_ROOT_COUNT
    } else {
        shared::boot_policy::M1_NORMAL_ROOT_COUNT
    };
    if initial_handle_plan_digest == [0; 32] || index > root_count + 1 {
        return None;
    }
    let publication = if index == root_count {
        MachineHandlePublicationProfile::MachineFacet(MachineFacetPolicyProfile {
            operation_set_id: BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
            facet_policy_id: BOOT_CLOCK_FACET_POLICY_ID,
        })
    } else if index == root_count + 1 {
        MachineHandlePublicationProfile::Endpoint(&PM_START_ENDPOINT_POLICY)
    } else {
        MachineHandlePublicationProfile::None
    };
    Some(MachineInitialHandlePolicy {
        initial_handle_plan_digest,
        handle_index: index,
        deadline_window_ticks: M1_PM_HANDLE_DEADLINE_WINDOW_TICKS,
        publication,
    })
}

#[cfg(test)]
mod m1_pm_initial_handle_tests {
    use super::*;

    #[test]
    fn assembler_import_cache_fits_beside_live_heap_and_windows() {
        // Actual gen39 NORMAL MM admission: 1496 Virtual / 845 Preserve / 1076 Resident
        // pages before importing the 147312-byte Environment ELF.
        let baseline = shared::resource_policy::MemoryPageLimits {
            virtual_pages: 1496, preserve_pages: 845, resident_pages: 1076,
        };
        let rows = m1_root_memory(M1_NORMAL_ROLES);
        let assembler_role = boot::QEMU_VIRT_M1_ROOT_ROLE_IDS[boot::ASSEMBLER_ROOT_INDEX];
        let limits = rows.iter().find(|row| row.root_role_id == assembler_role).unwrap().limits;
        for bytes in [147312, shared::memory_service::MM_SOURCE_MAX_BYTES] {
            let pages = bytes.div_ceil(shared::boot_root::ROOT_PAGE_BYTES);
            let importing = shared::resource_policy::MemoryPageLimits {
                virtual_pages: baseline.virtual_pages + pages,
                resident_pages: baseline.resident_pages + pages,
                ..baseline
            };
            assert!(importing.fits_within(limits));
        }
    }

    #[test]
    fn m1_pm_windows_have_exact_local_slots_and_clock_facet() {
        for (system, root_count) in [
            (true, shared::boot_policy::M1_SYSTEM_ROOT_COUNT),
            (false, shared::boot_policy::M1_NORMAL_ROOT_COUNT),
        ] {
            let intents = m1_pm_initial_handle_intents(system);
            assert_eq!(intents.len(), root_count as usize + 2);
            assert_eq!(intents[0].source_kind, BootHandleSourceKind::ProcessSelf);
            for root in 1..root_count {
                let intent = intents[root as usize];
                assert_eq!(intent.target_slot, root);
                assert_eq!(intent.source_kind, BootHandleSourceKind::RootStartPermit);
                assert_eq!(intent.source_root_index, root);
                assert_eq!(
                    m1_pm_initial_handle_policy([1; 32], system, root)
                        .unwrap()
                        .publication,
                    MachineHandlePublicationProfile::None
                );
            }
            let clock = intents[root_count as usize];
            assert_eq!(clock.target_slot, root_count);
            assert_eq!(clock.source_kind, BootHandleSourceKind::BootMonotonicClock);
            assert!(matches!(
                m1_pm_initial_handle_policy([1; 32], system, root_count)
                    .unwrap()
                    .publication,
                MachineHandlePublicationProfile::MachineFacet(MachineFacetPolicyProfile {
                    operation_set_id: BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
                    facet_policy_id: BOOT_CLOCK_FACET_POLICY_ID,
                })
            ));
            assert!(m1_pm_initial_handle_policy([0; 32], system, 0).is_none());
            let endpoint = intents[root_count as usize + 1];
            assert_eq!(endpoint.target_slot, root_count + 1);
            assert_eq!(endpoint.source_kind, BootHandleSourceKind::EndpointProvider);
            assert_eq!(endpoint.source_root_index, 0);
            assert_eq!(endpoint.interface_id, shared::process_service::INTERFACE_ID);
            assert_eq!(
                m1_pm_initial_handle_policy([1; 32], system, root_count + 1)
                    .unwrap()
                    .publication,
                MachineHandlePublicationProfile::Endpoint(&PM_START_ENDPOINT_POLICY)
            );
            assert!(m1_pm_initial_handle_policy([1; 32], system, root_count + 2).is_none());
        }
        assert_ne!(
            m1_pm_initial_handle_intents(true),
            m1_pm_initial_handle_intents(false)
        );
    }

    #[test]
    fn m1_pm_start_contract_is_local_single_move_and_keeps_original_prefixes() {
        assert!(PM_START_ENDPOINT_POLICY.is_well_formed());
        let rule = PM_START_INVOCATION_RULES[0];
        assert_eq!(rule.operation, shared::process_service::START_ORDINARY);
        assert_eq!(
            (rule.mode, rule.call_kind),
            (InvokeMode::Start, InvocationCallKind::Own)
        );
        assert_eq!(
            (
                rule.minimum_inline_words,
                rule.maximum_inline_words,
                rule.minimum_descriptor_words,
                rule.maximum_descriptor_words
            ),
            (
                1,
                1,
                shared::namespace::CORE_INITIAL_PLAN_WORDS as u8,
                shared::namespace::CORE_INITIAL_PLAN_WORDS as u8
            )
        );
        assert_eq!(rule.attachment_count, 2);
        assert_eq!(
            rule.attachments[0],
            InvocationAttachmentPolicyProfile::new(
                HandleType::StartPermit,
                InvocationTransferModeSet::MOVE,
                0,
                0,
                0
            )
        );
        assert_eq!(
            rule.attachments[1],
            InvocationAttachmentPolicyProfile::new(
                HandleType::Namespace,
                InvocationTransferModeSet::MOVE,
                shared::namespace::RIGHT_READ
                    | shared::namespace::RIGHT_REPORT_HANDOFF
                    | shared::namespace::RIGHT_LAUNCH_NODE
                    | shared::namespace::RIGHT_STOP_NODE
                    | shared::namespace::RIGHT_REPORT_NODE_READY
                    | shared::namespace::RIGHT_OBSERVE_NODE,
                1,
                0
            )
        );
        assert!(rule.attachments[2..]
            .iter()
            .all(|attachment| *attachment == InvocationAttachmentPolicyProfile::EMPTY));
        assert_eq!(
            rule.decision.bulk_terminal_disposition,
            BulkTerminalDisposition::NoBulk
        );
        assert_eq!(rule.decision.maximum_delegation_depth, 0);
        assert_eq!(rule.decision.reservation, MM_SYSTEM_MEMORY_BUDGET);
        let uart = PM_START_INVOCATION_RULES[1];
        assert_eq!(
            uart.ordinary_phase,
            shared::invocation_policy::PM_ORDINARY_UART_DISCRIMINATOR
        );
        assert_eq!(uart.attachment_count, 5);
        assert_eq!(uart.attachments[2].kind, HandleType::Endpoint);
        assert_eq!(uart.attachments[3].kind, HandleType::ByteSink);
        assert_eq!(uart.attachments[4].kind, HandleType::ByteSource);
        let stop = PM_START_INVOCATION_RULES[13];
        assert_eq!(stop.operation, shared::process_service::STOP_ORDINARY);
        assert_eq!(
            (
                stop.minimum_inline_words,
                stop.maximum_inline_words,
                stop.minimum_descriptor_words,
                stop.maximum_descriptor_words,
                stop.attachment_count
            ),
            (2, 2, 0, 0, 0)
        );
        for system in [false, true] {
            let intents = m1_assembler_initial_handle_intents(system);
            assert_eq!(
                intents.len(),
                if system {
                    boot::M1_SYSTEM_ASSEMBLER_INITIAL_HANDLE_COUNT
                } else {
                    boot::M1_NORMAL_ASSEMBLER_INITIAL_HANDLE_COUNT
                }
            );
            assert_eq!(
                intents[0].rights,
                if system {
                    boot::M1_SYSTEM_ASSEMBLER_PROCESS_SELF_RIGHTS
                } else {
                    boot::M1_NORMAL_ASSEMBLER_PROCESS_SELF_RIGHTS
                }
            );
            let pm = intents[if system { 6 } else { 5 }];
            assert_eq!(
                pm.target_slot,
                boot::assembler_pm_start_handle_for(system)
                    .decode()
                    .unwrap()
                    .slot
            );
            assert_eq!(pm.source_kind, BootHandleSourceKind::EndpointClient);
            assert_eq!(pm.source_root_index, 0);
            assert_eq!(pm.resource_key, PM_START_RESOURCE_KEY);
            assert_eq!(pm.interface_id, shared::process_service::INTERFACE_ID);
            assert_eq!(pm.resource_units, PM_START_ENDPOINT_QUEUE_UNITS);
            assert_eq!(
                intents.iter().any(|intent| intent.target_slot == 5
                    && intent.source_kind == BootHandleSourceKind::SystemLaunchIssuer),
                system
            );
        }
        assert_eq!(
            ASSEMBLER_INITIAL_HANDLE_INTENTS.len(),
            5,
            "C3/C4 retain the original seed table"
        );
        assert_eq!(
            PM_INITIAL_HANDLE_INTENTS.len(),
            shared::system_boot::C3_SYSTEM_ROOT_COUNT as usize + 1
        );
        assert_eq!(
            C4_PM_INITIAL_HANDLE_INTENTS.len(),
            shared::system_boot::C4_SYSTEM_ROOT_COUNT as usize + 1
        );
    }

    #[test]
    fn m1_namespace_handoff_has_one_borrow_and_no_payload() {
        assert!(NAMESPACE_ENDPOINT_POLICY.is_well_formed());
        let rule = NAMESPACE_INVOCATION_RULES[1];
        assert_eq!(rule.operation, shared::namespace::REPORT_HANDOFF);
        assert_eq!(
            (rule.mode, rule.call_kind),
            (InvokeMode::Start, InvocationCallKind::Own)
        );
        assert_eq!(
            (
                rule.minimum_inline_words,
                rule.maximum_inline_words,
                rule.minimum_descriptor_words,
                rule.maximum_descriptor_words
            ),
            (0, 0, 0, 0)
        );
        assert_eq!(rule.attachment_count, 1);
        assert_eq!(
            rule.attachments[0],
            InvocationAttachmentPolicyProfile::new(
                HandleType::Namespace,
                InvocationTransferModeSet::BORROW,
                0,
                0,
                0
            )
        );
        assert!(rule.attachments[1..]
            .iter()
            .all(|attachment| *attachment == InvocationAttachmentPolicyProfile::EMPTY));
    }

    #[test]
    fn m1_namespace_node_ready_has_one_borrow_and_no_payload() {
        assert!(NAMESPACE_ENDPOINT_POLICY.is_well_formed());
        let rule = NAMESPACE_INVOCATION_RULES[4];
        assert_eq!(rule.operation, shared::namespace::REPORT_NODE_READY);
        assert_eq!(
            (rule.mode, rule.call_kind),
            (InvokeMode::Start, InvocationCallKind::Own)
        );
        assert_eq!(
            (
                rule.minimum_inline_words,
                rule.maximum_inline_words,
                rule.minimum_descriptor_words,
                rule.maximum_descriptor_words
            ),
            (0, 0, 0, 0)
        );
        assert_eq!(rule.attachment_count, 1);
        assert_eq!(
            rule.attachments[0],
            InvocationAttachmentPolicyProfile::new(
                HandleType::Namespace,
                InvocationTransferModeSet::BORROW,
                0,
                0,
                0
            )
        );
        assert_eq!(
            rule.decision.bulk_terminal_disposition,
            BulkTerminalDisposition::NoBulk
        );
        assert_eq!(rule.decision.reservation, NAMESPACE_READ_BUDGET);
        assert!(rule.attachments[1..]
            .iter()
            .all(|attachment| *attachment == InvocationAttachmentPolicyProfile::EMPTY));
    }

    #[test]
    fn m1_namespace_launch_node_has_one_inline_id_and_one_borrow() {
        assert!(NAMESPACE_ENDPOINT_POLICY.is_well_formed());
        let rule = NAMESPACE_INVOCATION_RULES[2];
        assert_eq!(rule.operation, shared::namespace::LAUNCH_NODE);
        assert_eq!(
            (rule.mode, rule.call_kind),
            (InvokeMode::Start, InvocationCallKind::Own)
        );
        assert_eq!(
            (
                rule.minimum_inline_words,
                rule.maximum_inline_words,
                rule.minimum_descriptor_words,
                rule.maximum_descriptor_words
            ),
            (1, 1, 0, 0)
        );
        assert_eq!(rule.attachment_count, 1);
        assert_eq!(
            rule.attachments[0],
            InvocationAttachmentPolicyProfile::new(
                HandleType::Namespace,
                InvocationTransferModeSet::BORROW,
                0,
                0,
                0
            )
        );
        assert_eq!(
            rule.decision.bulk_terminal_disposition,
            BulkTerminalDisposition::NoBulk
        );
        assert_eq!(rule.decision.reservation, NAMESPACE_READ_BUDGET);
        assert!(rule.attachments[1..]
            .iter()
            .all(|attachment| *attachment == InvocationAttachmentPolicyProfile::EMPTY));
        let stop = NAMESPACE_INVOCATION_RULES[3];
        assert_eq!(stop.operation, shared::namespace::STOP_NODE);
        assert_eq!(
            (
                stop.minimum_inline_words,
                stop.maximum_inline_words,
                stop.minimum_descriptor_words,
                stop.maximum_descriptor_words,
                stop.attachment_count
            ),
            (2, 2, 0, 0, 1)
        );
        assert_eq!(
            stop.attachments[0],
            InvocationAttachmentPolicyProfile::new(
                HandleType::Namespace,
                InvocationTransferModeSet::BORROW,
                0,
                0,
                0
            )
        );
    }

    #[test]
    fn m1_namespace_observe_node_uses_exact_epoch_and_one_borrow() {
        assert!(NAMESPACE_ENDPOINT_POLICY.is_well_formed());
        let rule = NAMESPACE_INVOCATION_RULES[5];
        assert_eq!(rule.operation, shared::namespace::OBSERVE_NODE);
        assert_eq!(
            (rule.mode, rule.call_kind),
            (InvokeMode::Start, InvocationCallKind::Own)
        );
        assert_eq!(
            (
                rule.minimum_inline_words,
                rule.maximum_inline_words,
                rule.minimum_descriptor_words,
                rule.maximum_descriptor_words,
                rule.attachment_count
            ),
            (2, 2, 0, 0, 1)
        );
        assert_eq!(
            rule.attachments[0],
            InvocationAttachmentPolicyProfile::new(
                HandleType::Namespace,
                InvocationTransferModeSet::BORROW,
                0,
                0,
                0
            )
        );
        assert_eq!(
            rule.decision.bulk_terminal_disposition,
            BulkTerminalDisposition::NoBulk
        );
    }
}

pub const CONTROL_PAGES: [MachineBootRange; 2] = [
    MachineBootRange::new(8, 8).unwrap(),
    MachineBootRange::new(16, 8).unwrap(),
];

// Each protected slot is 32 MiB. A/B here are durable boot slots, never workspace identities.
pub const BOOT_SLOTS: [MachineBootRange; 2] = [
    MachineBootRange::new(2_048, 65_536).unwrap(),
    MachineBootRange::new(67_584, 65_536).unwrap(),
];

pub const fn normal_block_namespace_start_lba() -> u64 {
    BOOT_SLOTS[1].end_lba()
}

pub const KERNEL_BOOTSTRAP_PROFILE: KernelBootstrapPlacementProfile =
    KernelBootstrapPlacementProfile::new([
        KernelBootstrapPlacementWindow::new(0x4000_0000, 0x6000_0000).unwrap(),
        KernelBootstrapPlacementWindow::new(0x6000_0000, 0x7000_0000).unwrap(),
        KernelBootstrapPlacementWindow::new(0x7000_0000, 0x7800_0000).unwrap(),
    ])
    .expect("the C3 kernel bootstrap windows are disjoint and page aligned");

/// One 2MiB guest-physical branch reserved for 32 x 16-page Device MMIO records. It is disjoint
/// from kernel placement, the boot-private source/control branch and host MMIO addresses.
pub const KERNEL_DEVICE_APERTURE: KernelDeviceApertureProfile =
    KernelDeviceApertureProfile::new(0x2000_0000, 0x2020_0000)
        .expect("the C3 Device aperture fits one exclusive 4KiB G-stage leaf table");

pub const BOOT_BLOCK_RESOURCE: PlatformResourceDigestInput = PlatformResourceDigestInput::new(
    PlatformResourceDigestKind::VirtioMmioTransport,
    0x59a9_6443_622a_5fa0,
    0x1000_1000,
    0x1000,
    Some(
        PlatformInterruptDigestInput::new(
            0x68a8_d79b_1ce8_f06a,
            0x0c00_0000,
            0x0060_0000,
            false,
            1,
            [
                1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 0, 0, 0,
            ],
        )
        .unwrap(),
    ),
);

/// Exact second modern VirtIO MMIO transport used by the C3 entropy driver. The future QEMU C3
/// harness must instantiate the device at this address/IRQ; HiveBase still recomputes the same
/// D121 digest from the live DTB before any lease can exist.
pub const RNG_RESOURCE: PlatformResourceDigestInput = PlatformResourceDigestInput::new(
    PlatformResourceDigestKind::VirtioMmioTransport,
    0x59a9_6443_622a_5fa0,
    0x1000_2000,
    0x1000,
    Some(
        PlatformInterruptDigestInput::new(
            0x68a8_d79b_1ce8_f06a,
            0x0c00_0000,
            0x0060_0000,
            false,
            1,
            [
                2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 0, 0, 0,
            ],
        )
        .unwrap(),
    ),
);

pub fn rng_resource_digest() -> [u8; 32] {
    shared::platform_resource::canonical_platform_resource_digest(RNG_RESOURCE)
}

/// Exact serial resource from the same QEMU virt DTB as the boot transports (IRQ 10).
pub fn ordinary_uart_device_policy() -> MachineDevicePolicyProfile {
    let resource = PlatformResourceDigestInput::new(
        PlatformResourceDigestKind::Uart,
        0x3414_95c9_f1cd_2368,
        0x1000_0000,
        0x100,
        Some(
            PlatformInterruptDigestInput::new(
                0x68a8_d79b_1ce8_f06a,
                0x0c00_0000,
                0x0060_0000,
                false,
                1,
                [
                    10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                    0, 0, 0, 0, 0, 0,
                ],
            )
            .unwrap(),
        ),
    );
    MachineDevicePolicyProfile {
        platform_resource_digest: shared::platform_resource::canonical_platform_resource_digest(
            resource,
        ),
        device_class: DeviceClass::Uart,
        isolation: DmaIsolation::NoIommuBounce,
        grant_rights: shared::uart_driver::UART_DEVICE_RIGHTS,
        activation_policy_revision: 1,
        normal_block_start_lba: 0,
        logical_block_bytes: 0,
    }
}

pub fn boot_block_resource_digest() -> [u8; 32] {
    shared::platform_resource::canonical_platform_resource_digest(BOOT_BLOCK_RESOURCE)
}

// Independent Native21 test boot key approved before ELF production on 2026-10-18.
// The PKCS#8 private input stays outside Git.
// Test key identity is SHA-256 of the raw Ed25519 public key.
pub const TEST_KEY_ID: [u8; 32] = [
    0x45, 0xe0, 0xb7, 0x40, 0xa6, 0x23, 0x81, 0xa8, 0x7a, 0xdc, 0x25, 0xdc, 0x7c, 0x55, 0x7e, 0x51,
    0x4e, 0xcd, 0x35, 0x19, 0xb0, 0x62, 0xd7, 0x03, 0x07, 0x2d, 0x2a, 0x0e, 0x96, 0x30, 0xbf, 0x61,
];

pub const TEST_PUBLIC_KEY: [u8; 32] = [
    0x4d, 0xe9, 0x71, 0x39, 0x93, 0x35, 0x7f, 0x54, 0x24, 0x43, 0xa7, 0x8f, 0x4b, 0x06, 0x76, 0x9c,
    0xf2, 0xd4, 0x9f, 0x9d, 0x98, 0x78, 0x04, 0x22, 0x8b, 0xb5, 0x73, 0xcc, 0x4a, 0x84, 0x85, 0x63,
];

pub static TRUSTED_KEYS: [TrustedBootKey; 1] = [TrustedBootKey::new(TEST_KEY_ID, TEST_PUBLIC_KEY)
    .expect("the C3 public trust root is structurally valid")];

// Explicit pre-ELF approval: independent machine builder and Native25.1 fixture (same approved key)
// builder, sorted by the original provenance-domain KeyId. Private inputs remain external.
pub const PROVENANCE_TRUST_POLICY_EPOCH: u64 = 1;
pub static TRUSTED_PROVENANCE_KEYS: [TrustedProvenanceKey; 2] = [
    TrustedProvenanceKey::from_public_key([
        0xff, 0x5b, 0x9f, 0x55, 0xe9, 0x94, 0xfb, 0x51, 0xd4, 0x92, 0xba, 0x08, 0x8f, 0xef, 0x4e,
        0xf3, 0xbd, 0x15, 0x3d, 0xea, 0x0e, 0x62, 0xb0, 0x12, 0xc3, 0x7d, 0x17, 0x90, 0x39, 0xf9,
        0x65, 0xbd,
    ])
    .expect("explicit Native21 pre-ELF approved public builder"),
    TrustedProvenanceKey::from_public_key([
        0xd0, 0x03, 0x8f, 0x30, 0x91, 0x5f, 0xde, 0x30, 0x75, 0x95, 0xd6, 0x66, 0x38, 0x3d, 0x34,
        0x66, 0xda, 0x66, 0x75, 0xad, 0x3e, 0x74, 0xb3, 0x44, 0xd1, 0xad, 0x37, 0x40, 0x70, 0x14,
        0x86, 0x96,
    ])
    .expect("explicit Native21 pre-ELF approved public builder"),
];

/// Independent deployment limits. Actual backing and metadata admission remain mandatory.
pub static ROOT_MEMORY_LIMITS: [shared::boot_policy::MachineBootRootMemoryPolicy; 11] = {
    let mut roots = [shared::boot_policy::MachineBootRootMemoryPolicy {
        root_role_id: 0,
        limits: shared::resource_policy::MemoryPageLimits {
            virtual_pages: 1024,
            preserve_pages: 1024,
            resident_pages: 1024,
        },
    }; 11];
    let mut index = 0;
    while index < roots.len() {
        roots[index].root_role_id = shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS[index];
        index += 1;
    }
    roots
};
pub static SYSTEM_MEMORY_POLICY: shared::boot_policy::BootServiceSetMemoryPolicyProfile<'static> =
    shared::boot_policy::BootServiceSetMemoryPolicyProfile {
        workspace: shared::resource_policy::MemoryPageLimits {
            virtual_pages: 4096,
            preserve_pages: 3584,
            resident_pages: 3584,
        },
        reserves: shared::boot_policy::MachineMemoryReserves {
            machine_pages: 512,
            workspace_pages: 512,
            pager_pages: 512,
            reclaim_pages: 512,
        },
        roots: &ROOT_MEMORY_LIMITS,
    };

// M1 offline deployment input, selected before any root or kernel ELF. These are policy
// choices, not inferred sizes or physical admission. SYSTEM includes the original finite
// Package and Assembler heap arenas; runtime backing and per-root ceilings remain mandatory.
// The ABI34 SYSTEM roots require 5280/4546/5260 pages with their complete heap allowances.
// This base also covers the existing 2048-page ordinary service budget; Credential's KDF
// allowance is added separately below. NORMAL shares the base for support and user processes.
pub const M1_WORKSPACE_MEMORY_LIMITS: shared::resource_policy::MemoryPageLimits =
    shared::resource_policy::MemoryPageLimits {
        virtual_pages: 8192,
        preserve_pages: 7680,
        resident_pages: 8192,
    };
/// SYSTEM alone owns the independently approved 64MiB Credential KDF workspace.
/// The two guard pages reserve VA but carry no Preserve or Resident charge.
pub const M1_SYSTEM_WORKSPACE_MEMORY_LIMITS: shared::resource_policy::MemoryPageLimits =
    shared::resource_policy::MemoryPageLimits {
        virtual_pages: M1_WORKSPACE_MEMORY_LIMITS.virtual_pages + 16384 + 2,
        preserve_pages: M1_WORKSPACE_MEMORY_LIMITS.preserve_pages + 16384,
        resident_pages: M1_WORKSPACE_MEMORY_LIMITS.resident_pages + 16384,
    };
pub const M1_SYSTEM_ROLES: [u64; 9] = [1, 2, 3, 4, 5, 6, 7, 8, 11];
pub const M1_NORMAL_ROLES: [u64; 4] = [1, 2, 3, 11];
pub const M1_SYSTEM_STACK_BYTES: [u64; 9] = [
    64 << 10,
    128 << 10,
    64 << 10,
    64 << 10,
    64 << 10,
    192 << 10,
    64 << 10,
    128 << 10,
    192 << 10,
];
pub const M1_NORMAL_STACK_BYTES: [u64; 4] = [64 << 10, 128 << 10, 64 << 10, 256 << 10];
pub const M1_WORKSPACE_IDS: [u64; 2] = [1, 2];
pub const M1_WORKSPACE_GENERATION: u32 = 1;
pub const M1_IDENTITY_POLICY_REVISION: u32 = 1;
pub const M1_CHARGE_POLICY_REVISION: u32 = 1;
pub const M1_KERNEL_STACK_BYTES: u64 = 64 << 10;
pub const M1_KERNEL_PAGE_TABLE_BYTES: u64 = 256 << 10;

/// Select each VM's root limits by semantic role from the original machine policy.
pub fn m1_root_memory<const N: usize>(
    roles: [u64; N],
) -> [shared::boot_policy::MachineBootRootMemoryPolicy; N] {
    roles.map(|role| {
        let mut row = *ROOT_MEMORY_LIMITS
            .iter()
            .find(|row| row.root_role_id == role)
            .expect("M1 role must have an independent machine memory limit");
        // Actual release-linked MM: 4MiB BootWired heap, 128KiB stack and startup.
        // Construction-input release adds one text page; the preserved heap is unchanged.
        // Assembler: actual NORMAL image, 256KiB stack, the catalog window and complete
        // 4MiB anonymous arena. Its original two unmapped guard pages consume VA only.
        if role == shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS[1] {
            row.limits = shared::resource_policy::MemoryPageLimits {
                virtual_pages: 1654,
                preserve_pages: 1453,
                resident_pages: 1652,
            };
        } else if role
            == shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS
                [shared::system_boot::ASSEMBLER_ROOT_INDEX]
        {
            let catalog_pages = u64::from(shared::system_boot::ASSEMBLER_CATALOG_BULK_PAGE_COUNT);
            // Keep one imported Source live alongside the existing heap and windows.
            // Cache reserves Virtual/Resident pages, with no Preserve promise.
            let source_cache_pages = shared::memory_service::MM_SOURCE_MAX_BYTES
                / shared::boot_root::ROOT_PAGE_BYTES;
            row.limits = shared::resource_policy::MemoryPageLimits {
                virtual_pages: 1490 + catalog_pages + source_cache_pages,
                preserve_pages: 1246 + catalog_pages,
                resident_pages: 1486 + catalog_pages + source_cache_pages,
            };
        }
        row
    })
}

/// All nine exclusive provider domains are fixed before Native compilation. Package,
/// Identity and Credential have their original read/Put/Head CAS subset; both Assemblers have the
/// preparation subset without ReleaseObject. VFS and Environment use the same bounded owner
/// protocol in their distinct domains; both Audit instances use their same durable subset.
pub fn m1_raw_store_root_profile() -> shared::boot_policy::M1RawStoreRootBuildProfile {
    use shared::boot_policy::{
        M1RawStoreCallerBinding, M1RawStorePolicyProfile, M1RawStoreRootBuildProfile,
        M1_RAW_STORE_CALLERS,
    };
    use shared::raw_store::RawStoreDomainId;
    use shared::raw_store_service::raw_store_boot_operation_mask;
    use shared::system_boot::{
        ASSEMBLER_RAW_OPERATIONS, M1_AUDIT_RAW_OPERATIONS, PACKAGE_RAW_READ_OPERATIONS,
    };
    let identity_credential_operations = [
        shared::raw_store_service::RAW_STORE_OPERATION_DESCRIBE_SESSION,
        shared::raw_store_service::RAW_STORE_OPERATION_READ_OBJECT_RANGE,
        shared::raw_store_service::RAW_STORE_OPERATION_READ_REF,
        shared::raw_store_service::RAW_STORE_OPERATION_BEGIN_OBJECT_PUT,
        shared::raw_store_service::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK,
        shared::raw_store_service::RAW_STORE_OPERATION_COMMIT_OBJECT_PUT,
        shared::raw_store_service::RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF,
    ];
    let masks = [
        raw_store_boot_operation_mask(&PACKAGE_RAW_READ_OPERATIONS).unwrap(),
        raw_store_boot_operation_mask(&identity_credential_operations).unwrap(),
        raw_store_boot_operation_mask(&identity_credential_operations).unwrap(),
        raw_store_boot_operation_mask(&ASSEMBLER_RAW_OPERATIONS).unwrap(),
        raw_store_boot_operation_mask(&M1_AUDIT_RAW_OPERATIONS).unwrap(),
        raw_store_boot_operation_mask(&ASSEMBLER_RAW_OPERATIONS).unwrap(),
        raw_store_boot_operation_mask(&M1_AUDIT_RAW_OPERATIONS).unwrap(),
        raw_store_boot_operation_mask(&identity_credential_operations).unwrap(),
        raw_store_boot_operation_mask(&identity_credential_operations).unwrap(),
    ];
    let rows = core::array::from_fn::<_, 9, _>(|index| M1RawStoreCallerBinding {
        caller: M1_RAW_STORE_CALLERS[index],
        domain: RawStoreDomainId::new(index as u64 + 1).unwrap(),
        operation_mask: masks[index],
    });
    M1RawStoreRootBuildProfile::new(
        M1RawStorePolicyProfile::new(&rows).unwrap(),
        6,
        3,
        8,
        11,
        M1_WORKSPACE_IDS[1],
        M1_NORMAL_ROLES[3],
    )
    .expect("checked QEMU M1 RawStore roles and domains")
}

/// Selected before root construction; never derived from observed Package StartupData or disk.
/// The checked catalog contains the signed loader, Ready reporter, UART and content closure.
pub const fn bootstrap_catalog_binding() -> shared::bootstrap_catalog::CatalogBinding {
    match shared::bootstrap_catalog::CatalogBinding::new(
        [
            0x69, 0x69, 0x69, 0x69, 0x69, 0x69, 0x69, 0x69, 0x69, 0x69, 0x69, 0x69, 0x69, 0x69,
            0x69, 0x69, 0x69, 0x69, 0x69, 0x69, 0x69, 0x69, 0x69, 0x69, 0x69, 0x69, 0x69, 0x69,
            0x69, 0x69, 0x69, 0x69,
        ],
        [
            0xb0, 0x86, 0x98, 0x1d, 0xaa, 0xe5, 0xed, 0x89, 0x1a, 0x64, 0x59, 0xeb, 0x41, 0xaa, 0x46, 0xa7,
            0xe3, 0x26, 0x22, 0x1e, 0xb2, 0x33, 0xda, 0xf4, 0x2e, 0x3d, 0xa5, 0x6b, 0x92, 0x65, 0xc0, 0x1b,
        ],
        2226,
        [
            0xad, 0xdd, 0x40, 0x93, 0xf7, 0x9c, 0x7b, 0x0d, 0xb0, 0x4f, 0x64, 0xc3, 0x09, 0xb6, 0x18, 0x51,
            0xc0, 0xe2, 0x58, 0x6c, 0xf6, 0x3f, 0xbc, 0x40, 0xe9, 0x59, 0x74, 0x7e, 0xc6, 0x3a, 0x43, 0x73,
        ],
    ) {
        Ok(binding) => binding,
        Err(_) => panic!("invalid checked QEMU catalog input"),
    }
}

/// Rebuild and validate the exact typed input before any protected I/O authority can exist.
pub fn manifest() -> MachineGenerationManifest<'static, 'static> {
    let profile = generated_profile::profile();
    assert!(
        profile.runtime_memory() == Some(&SYSTEM_MEMORY_POLICY),
        "generated memory policy differs from the independent machine input"
    );
    let manifest = MachineGenerationManifest::new(
        MACHINE_POLICY_EPOCH,
        BOOT_BLOCK_RESOURCE,
        boot_block_resource_digest(),
        LOGICAL_BLOCK_BYTES,
        CONTROL_PAGES,
        BOOT_SLOTS,
        KERNEL_BOOTSTRAP_PROFILE,
        KERNEL_DEVICE_APERTURE,
        CANDIDATE_ATTEMPT_CEILING,
        &TRUSTED_KEYS,
        PROVENANCE_TRUST_POLICY_EPOCH,
        &TRUSTED_PROVENANCE_KEYS,
        profile,
        bootstrap_catalog_binding(),
    )
    .expect("the canonical C3 machine generation is structurally valid");
    manifest
        .validate()
        .expect("the canonical C3 resource digest and public trust root are valid");
    manifest
}

/// Exact authority-free inputs needed by the formal SoS entry. This deliberately avoids running
/// the HiveBase trust-roster validator inside the kernel while still deriving the digest from the
/// same typed machine source.
pub fn kernel_bootstrap_policy() -> ([u8; 32], KernelBootstrapPlacementProfile) {
    let manifest = manifest();
    (
        manifest.policy_digest(),
        manifest
            .kernel_bootstrap_profile()
            .expect("the canonical C3 machine manifest has a single-kernel placement"),
    )
}

/// The selected loader receives its one typed LoaderStartBinding terminal argument.
pub const M1_SYSTEM_LAUNCH_ARGUMENTS: &[&str] = &[];

/// Independent pre-ELF machine selection for the first SYSTEM immutable source input.
/// Approves the complete seven-instance local SYSTEM Native window, all canonical packages under this
/// owner with user=None, and complete empty state/external inputs. The ObjectId is of the
/// original complete SOSNSEL2 bytes; it does not approve a runtime Assembly or grant launch authority.
pub const M1_SYSTEM_ORDINARY_SOURCE_ID: [u8; 32] = [
    0xed, 0xad, 0x8a, 0x0a, 0xbe, 0x8a, 0x39, 0xc3, 0x56, 0x10, 0xf8, 0xd2, 0xd0, 0x09, 0x24, 0x4d,
    0xc3, 0x89, 0x36, 0x06, 0xe7, 0x93, 0xc5, 0x7c, 0xed, 0xe8, 0x07, 0x25, 0x5b, 0xb3, 0x8e, 0xb8,
];

pub fn m1_system_native_source_selection() -> shared::boot_native_source::BootNativeSourceSelection
{
    shared::boot_native_source::BootNativeSourceSelection::new(
        shared::workspace_policy::WorkspacePolicy {
            workspace: M1_WORKSPACE_IDS[0],
            isolation: shared::workspace_policy::WorkspaceIsolation::VirtualMachine,
            assembler_deployment: "assembler",
            limits: shared::resource_policy::ResourceLimits {
                period_ns: 1_000_000_000,
                cpu_time_ns: 1_000_000_000,
                io_bytes: 0,
                virtual_pages: 2048 + 16384 + 2,
                preserve_pages: 2048 + 16384,
                resident_pages: 2048 + 16384,
                io_queue_entries: 0,
                processes: 7,
                threads: 7,
                handle_entries: 64,
                inbound_invocations: 3,
            },
        },
        1,
        shared::raw_store::RawStoreDomainId::new(4).unwrap(),
        30007,
        shared::native_action::NativeActionReference {
            source_object_id: M1_SYSTEM_ORDINARY_SOURCE_ID,
            realm: shared::native_action::DeploymentRealm::System,
            name: "loader",
        },
        shared::startup_abi::EntryContractId::new([0x78; 16]).unwrap(),
        shared::resource_policy::ResourceLimits {
            period_ns: 1_000_000_000,
            cpu_time_ns: 1_000_000_000,
            io_bytes: 0,
            virtual_pages: 512,
            preserve_pages: 512,
            resident_pages: 512,
            io_queue_entries: 0,
            processes: 1,
            threads: 1,
            handle_entries: 16,
            inbound_invocations: 0,
        },
        [
            0x10, 0xe1, 0x18, 0x3a, 0x1d, 0x7c, 0x1f, 0x49, 0x2e, 0x23, 0x71, 0x60, 0xe4, 0xd8, 0xff, 0x50,
            0xe9, 0xa6, 0x72, 0x81, 0x74, 0x77, 0x2d, 0x22, 0xbe, 0x6b, 0x41, 0xf9, 0xa2, 0x45, 0xc8, 0xba,
        ],
    )
    .expect("canonical independent machine source selection")
    .with_named_grants(&m1_ordinary_named_grant_sources())
    .expect("canonical source slots of the original SYSTEM Assembler")
    .with_ordinary_bulk_windows(&m1_ordinary_bulk_window_profiles(
        M1_SYSTEM_ORDINARY_SOURCE_ID,
        2,
    ))
    .expect("approved ordinary bulk windows")
    .with_ordinary_memory_profiles(&m1_ordinary_memory_profiles(
        M1_SYSTEM_ORDINARY_SOURCE_ID,
        1,
    ))
    .expect("approved ordinary private memory classification")
}

pub fn m1_ordinary_bulk_window_profiles(
    source_object_id: [u8; 32],
    instance: u16,
) -> [shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile; 5] {
    use shared::{
        boot_policy::{MachineBulkBufferMode, MachineOrdinaryBulkWindowPolicyProfile},
        memory_security::MemorySecurityClass,
    };
    let window = |instance, key, offset, slot, class| MachineOrdinaryBulkWindowPolicyProfile {
        source_object_id,
        instance,
        profile_key: key,
        backing: shared::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage {
            member: 0,
            offset,
        },
        page_count: 1,
        endpoint_client_slot: slot,
        mode: MachineBulkBufferMode::WriteTransferred,
        security_class: class,
        operation_budget: 1,
        deadline_window_ticks: boot::CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS,
    };
    // Canonical instance 1 is independently selected from this exact checked source.
    // The offsets are actual linker pages from the producer's Credential ELF, not Entry names.
    let mut identity = window(
        1,
        boot::CREDENTIAL_IDENTITY_PROFILE_KEY,
        0x5d000,
        5,
        MemorySecurityClass::Ordinary,
    );
    identity.operation_budget = 2;
    let anonymous = |instance, key, slot| MachineOrdinaryBulkWindowPolicyProfile {
        source_object_id,
        instance,
        profile_key: shared::kernel_abi::BulkBufferProfileKey::new(key).unwrap(),
        backing: shared::boot_policy::MachineOrdinaryBulkWindowBacking::CommittedAnonymous,
        page_count: 1,
        endpoint_client_slot: slot,
        mode: MachineBulkBufferMode::WriteTransferred,
        security_class: MemorySecurityClass::SystemSecret,
        operation_budget: 1,
        deadline_window_ticks: boot::CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS,
    };
    [
        window(
            1,
            boot::CREDENTIAL_RAW_READ_PROFILE_KEY,
            0x5c000,
            3,
            MemorySecurityClass::SystemSecret,
        ),
        identity,
        anonymous(1, 3, 6),
        window(
            instance,
            boot::IDENTITY_RAW_READ_PROFILE_KEY,
            0x29000,
            4,
            MemorySecurityClass::Ordinary,
        ),
        anonymous(5, 1, 6),
    ]
}

pub fn m1_ordinary_memory_profiles(
    source_object_id: [u8; 32],
    instance: u16,
) -> [shared::boot_policy::MachineOrdinaryMemoryPolicyProfile; 3] {
    use shared::{
        boot_policy::MachineOrdinaryMemoryPolicyProfile, memory_security::MemorySecurityClass,
    };
    let secret_stack = |instance, anonymous_security_class| MachineOrdinaryMemoryPolicyProfile {
        source_object_id,
        instance,
        image_member: 0,
        image_offset: 0,
        image_page_count: 0,
        image_security_class: MemorySecurityClass::Ordinary,
        stack_security_class: MemorySecurityClass::SystemSecret,
        anonymous_security_class,
    };
    [
        MachineOrdinaryMemoryPolicyProfile {
            source_object_id,
            instance,
            image_member: 0,
            image_offset: 0x44000,
            image_page_count: 25,
            image_security_class: MemorySecurityClass::SystemSecret,
            stack_security_class: MemorySecurityClass::SystemSecret,
            anonymous_security_class: MemorySecurityClass::SystemSecret,
        },
        // Canonical Terminal and UART input arrays stay on their original private stacks.
        secret_stack(5, MemorySecurityClass::SystemSecret),
        secret_stack(6, MemorySecurityClass::Ordinary),
    ]
}

/// Exact source bindings used by the current checked source. Raw and Random consumers add
/// their declared contract rows with that source's signed packages; the live clients already
/// occupy the machine's original Raw slot and explicit Random slot.
pub fn m1_ordinary_named_grant_sources() -> [shared::boot_native_source::NamedGrantSource; 4] {
    use shared::{
        boot_native_source::NamedGrantSource, kernel_abi::HandleType, system_boot as boot,
    };
    let endpoint =
        |grant,
         source_slot,
         provider,
         interface: shared::package_service_requirements::ServiceRequirement| {
            NamedGrantSource::new(
                grant,
                grant,
                source_slot,
                HandleType::Endpoint,
                interface.interface_id,
                interface.interface_revision,
                interface.contract_digest,
            )
            .unwrap()
            .with_provider_root(provider)
            .unwrap()
        };
    [
        NamedGrantSource::new(
            boot::ASSEMBLER_ORDINARY_CLOCK_GRANT,
            boot::ASSEMBLER_ORDINARY_CLOCK_GRANT,
            boot::ASSEMBLER_CLOCK_SLOT,
            HandleType::Clock,
            [0; 2],
            0,
            [0; 32],
        )
        .unwrap(),
        endpoint(
            boot::ASSEMBLER_ORDINARY_MEMORY_GRANT,
            boot::ASSEMBLER_MEMORY_CLIENT_SLOT,
            boot::C3_MM_ROOT_INDEX,
            shared::service_bindings::mm_bulk_interface(),
        ),
        endpoint(
            boot::ASSEMBLER_ORDINARY_RAW_GRANT,
            boot::ASSEMBLER_RAW_CLIENT_SLOT,
            boot::C3_RAW_STORE_ROOT_INDEX,
            shared::service_bindings::raw_recovery_interface(),
        ),
        endpoint(
            boot::ASSEMBLER_ORDINARY_ENTROPY_GRANT,
            boot::ASSEMBLER_ENTROPY_CLIENT_SLOT,
            boot::C3_ENTROPY_ROOT_INDEX,
            shared::service_bindings::random_interface(),
        ),
    ]
}

/// The NORMAL owner uses its original Clock/MM plus its separate ordinary-service Raw seed.
pub fn m1_normal_named_grant_sources() -> [shared::boot_native_source::NamedGrantSource; 3] {
    use shared::{boot_native_source::NamedGrantSource, kernel_abi::HandleType};
    [
        NamedGrantSource::new(1, 1, 1, HandleType::Clock, [0; 2], 0, [0; 32]).unwrap(),
        NamedGrantSource::new(
            2,
            2,
            4,
            HandleType::Endpoint,
            shared::service_bindings::mm_bulk_interface().interface_id,
            shared::service_bindings::mm_bulk_interface().interface_revision,
            shared::service_bindings::mm_bulk_interface().contract_digest,
        )
        .unwrap()
        .with_provider_root(1)
        .unwrap(),
        NamedGrantSource::new(
            3,
            3,
            7,
            HandleType::Endpoint,
            shared::service_bindings::raw_recovery_interface().interface_id,
            shared::service_bindings::raw_recovery_interface().interface_revision,
            shared::service_bindings::raw_recovery_interface().contract_digest,
        )
        .unwrap()
        .with_provider_root(5)
        .unwrap(),
    ]
}

// Independently approved from gen2026102937 actual signed packages and checked Source.
// Values below are inputs to later root production, never learned from Guest requests.
pub const M1_NORMAL_ORDINARY_SOURCE_ID: [u8; 32] = [
    0xa1, 0xc5, 0x4e, 0x0c, 0x3c, 0x59, 0xe9, 0xf5, 0xa5, 0xe2, 0x9c, 0xa7, 0x5e, 0x77, 0xdd, 0x6d,
    0x99, 0xfa, 0x16, 0x8f, 0xaa, 0x45, 0xb4, 0x41, 0xa5, 0xbb, 0xc1, 0xbd, 0x66, 0xf2, 0x92, 0xc1,
];
pub const M1_NORMAL_ENVIRONMENT_INSTANCE: u16 = 0;
pub const M1_NORMAL_VFS_INSTANCE: u16 = 1;
pub const M1_SYSTEM_TERMINAL_INSTANCE: u16 = 5;
pub const M1_NORMAL_SOURCE_BYTES: u64 = 15323;
pub const M1_NORMAL_COMPLETE_SELECTION_ID: [u8; 32] = [
    0x6e, 0xaf, 0x0c, 0x46, 0x3f, 0xf6, 0x2e, 0x4e, 0xf6, 0xee, 0x0d, 0x75, 0x88, 0x6f, 0xd7, 0x64,
    0xfe, 0x90, 0x15, 0x86, 0x06, 0xd0, 0x82, 0xa8, 0xca, 0x86, 0xd8, 0x3f, 0xb2, 0xdf, 0xed, 0x25,
];
pub const M1_ENVIRONMENT_RAW_PAGE_OFFSET: u64 = 0x1a000;
// Actual release-linked VFS image; renewed from the final signed producer before assembly.
pub const M1_VFS_RAW_PAGE_OFFSET: u64 = 0x75000;

pub fn m1_ordinary_peer_exports(
    source_object_id: [u8; 32],
    instance: u16,
) -> [shared::boot_policy::MachineOrdinaryPeerExportProfile; 1] {
    [shared::boot_policy::MachineOrdinaryPeerExportProfile {
        export_id: 4,
        source_object_id,
        instance,
        provider_slot: 8,
        interface_id: shared::terminal_service::INTERFACE_ID,
        interface_revision: shared::terminal_service::INTERFACE_REVISION,
        operation_set_id: shared::terminal_service::OPERATION_SET_ID,
        operation_mask: 63,
    }]
}

pub fn m1_normal_native_source_selection() -> shared::boot_native_source::BootNativeSourceSelection
{
    let limits = shared::resource_policy::ResourceLimits {
        period_ns: 1_000_000_000,
        cpu_time_ns: 1_000_000_000,
        io_bytes: 16 * 1024 * 1024,
        virtual_pages: 256,
        preserve_pages: 256,
        resident_pages: 256,
        io_queue_entries: 2,
        processes: 1,
        threads: 1,
        handle_entries: 16,
        inbound_invocations: 2,
    };
    // The selected Environment retains 256 pages. Its same checked Source also
    // owns VFS's complete gen212 image/stack/startup and original 2MiB arena.
    let owner_limits = shared::resource_policy::ResourceLimits {
        io_bytes: 32 * 1024 * 1024,
        virtual_pages: 897,
        preserve_pages: 893,
        resident_pages: 893,
        io_queue_entries: 4,
        processes: 2,
        threads: 2,
        handle_entries: 32,
        inbound_invocations: 4,
        ..limits
    };
    shared::boot_native_source::BootNativeSourceSelection::new(
        shared::workspace_policy::WorkspacePolicy {
            workspace: 2,
            isolation: shared::workspace_policy::WorkspaceIsolation::VirtualMachine,
            assembler_deployment: "assembler",
            limits: owner_limits,
        },
        1,
        shared::raw_store::RawStoreDomainId::new(6).unwrap(),
        M1_NORMAL_SOURCE_BYTES,
        shared::native_action::NativeActionReference {
            source_object_id: M1_NORMAL_ORDINARY_SOURCE_ID,
            realm: shared::native_action::DeploymentRealm::System,
            name: "environment",
        },
        shared::environment_service::ENTRY_ID,
        limits,
        M1_NORMAL_COMPLETE_SELECTION_ID,
    )
    .expect("independently approved NORMAL support selection")
    .with_named_grants(&m1_normal_named_grant_sources())
    .unwrap()
    .with_ordinary_bulk_windows(&m1_normal_bulk_window_profiles(
        M1_NORMAL_ORDINARY_SOURCE_ID,
        M1_NORMAL_ENVIRONMENT_INSTANCE,
        M1_NORMAL_VFS_INSTANCE,
    ))
    .unwrap()
    .with_ordinary_memory_profiles(&m1_normal_memory_profiles(
        M1_NORMAL_ORDINARY_SOURCE_ID,
        M1_NORMAL_VFS_INSTANCE,
    ))
    .unwrap()
}

pub fn m1_normal_bulk_window_profiles(
    source_object_id: [u8; 32],
    environment: u16,
    vfs: u16,
) -> [shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile; 2] {
    let window = |instance, profile_key, offset| {
        shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile {
            source_object_id,
            instance,
            profile_key,
            backing: shared::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage {
                member: 0,
                offset,
            },
            page_count: 1,
            endpoint_client_slot: 4,
            mode: shared::boot_policy::MachineBulkBufferMode::WriteTransferred,
            security_class: shared::memory_security::MemorySecurityClass::Ordinary,
            operation_budget: 1,
            deadline_window_ticks: boot::CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS,
        }
    };
    [
        window(
            environment,
            shared::environment_service::RAW_PROFILE,
            M1_ENVIRONMENT_RAW_PAGE_OFFSET,
        ),
        window(
            vfs,
            shared::vfs_service::RAW_PROFILE,
            M1_VFS_RAW_PAGE_OFFSET,
        ),
    ]
}

pub fn m1_normal_memory_profiles(
    source_object_id: [u8; 32],
    instance: u16,
) -> [shared::boot_policy::MachineOrdinaryMemoryPolicyProfile; 1] {
    use shared::memory_security::MemorySecurityClass::Ordinary;
    [shared::boot_policy::MachineOrdinaryMemoryPolicyProfile {
        source_object_id,
        instance,
        image_member: 0,
        image_offset: 0,
        image_page_count: 0,
        image_security_class: Ordinary,
        stack_security_class: Ordinary,
        anonymous_security_class: Ordinary,
    }]
}
