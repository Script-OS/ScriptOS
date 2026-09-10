//! Canonical C3 test machine generation for QEMU `virt`.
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
    MachineHandlePublicationProfile, MachineInitialHandlePolicy,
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
    BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE, CLOCK_RIGHT_READ_NOW,
    MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS, MEMORY_CONTROL_INTERFACE_ID,
    MEMORY_CONTROL_INTERFACE_REVISION, MEMORY_CONTROL_KNOWN_RIGHTS, MEMORY_CONTROL_PAGE_BYTES,
    PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER, PROCESS_SELF_INTERFACE_ID,
    PROCESS_SELF_INTERFACE_REVISION,
};
use shared::machine_generation::{MachineBootRange, MachineGenerationManifest};
use shared::memory_service::{
    MM_DEVICE_LAYOUT_MAX_BYTES, MM_SYSTEM_MEMORY_INTERFACE_ID, MM_SYSTEM_MEMORY_INTERFACE_REVISION,
    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
    MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
    MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT,
    MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT, MM_SYSTEM_MEMORY_OPERATION_SET_ID,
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
    RAW_STORE_OPERATION_DESCRIBE_CAPACITY, RAW_STORE_OPERATION_DESCRIBE_SESSION,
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
    C3_MM_ROOT_INDEX, C3_RAW_STORE_ROOT_INDEX, C3_RNG_DRIVER_ROOT_INDEX, ENTROPY_BOOT_CLOCK_SLOT,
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
use shared::{identity_service as identity, system_boot as boot};

mod exact_seven_profile {
    include!("qemu-virt-m1-c3-exact-seven-profile.rs");
}

pub const MACHINE_POLICY_EPOCH: u64 = 5;
pub const LOGICAL_BLOCK_BYTES: u32 = 512;
pub const CANDIDATE_ATTEMPT_CEILING: u32 = 3;
/// A finite thirty-second window from the common launch seal through all seven root admissions.
/// This covers Frozen and the PM/MM startup handshake; individual StartCommit calls never
/// refresh it. It is independent of MM's per-invocation execution budget.
pub const SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS: u64 = 30 * BOOT_MONOTONIC_TICKS_PER_SECOND;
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
pub const MM_PROCESS_SELF_OPERATION_BUDGET: u64 =
    (MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS * core::mem::size_of::<u64>()) as u64;
pub const MM_MEMORY_CONTROL_OPERATION_BUDGET: u64 =
    MM_DEVICE_LAYOUT_MAX_BYTES / MEMORY_CONTROL_PAGE_BYTES;
pub const MM_BOOT_CLOCK_OPERATION_BUDGET: u64 = 1;
pub const PM_GRANT_POLICY_REVISION: u32 = 2;
pub const PM_PROCESS_SELF_OPERATION_BUDGET: u64 = 1;
pub const PM_BOOT_CLOCK_OPERATION_BUDGET: u64 = 1;
pub const MM_SYSTEM_MEMORY_PROVIDER_OPERATION_BUDGET: u64 = 1;
pub const BLOCK_DRIVER_GRANT_POLICY_REVISION: u32 = 2;
pub const BLOCK_DRIVER_SERVICE_RESOURCE_KEY: u64 = 0x534f_5342_4c4b_5201;
pub const BLOCK_DRIVER_DEVICE_RESOURCE_KEY: u64 = 0x534f_5342_4c4b_4401;
pub const BLOCK_DRIVER_SERVICE_ENDPOINT_QUEUE_UNITS: u32 = 4;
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
pub const RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS: u32 = 4;
pub const RAW_STORE_PROCESS_SELF_OPERATION_BUDGET: u64 = 1;
pub const RAW_STORE_SERVICE_PROVIDER_OPERATION_BUDGET: u64 = 1;
pub const RAW_STORE_BOOT_CLOCK_OPERATION_BUDGET: u64 = 1;
pub const RAW_STORE_BLOCK_CLIENT_OPERATION_BUDGET: u64 = 1;
pub const RAW_STORE_MEMORY_CLIENT_OPERATION_BUDGET: u64 = 1;
pub const RAW_STORE_BLOCK_BUFFER_OPERATION_BUDGET: u64 = 1;
pub const RAW_STORE_BLOCK_BUFFER_DEADLINE_WINDOW_TICKS: u64 =
    SYSTEM_ROOT_HANDLE_DEADLINE_WINDOW_TICKS;

pub const MM_SYSTEM_MEMORY_INVOCATION_POLICY_ID: u64 = 0x534f_534d_5052_5001;
pub const MM_SYSTEM_MEMORY_TRAMPOLINE_ID: u64 = 0x534f_534d_5052_5401;
pub const BLOCK_DRIVER_SERVICE_INVOCATION_POLICY_ID: u64 = 0x534f_5342_4c4b_5001;
pub const BLOCK_DRIVER_SERVICE_TRAMPOLINE_ID: u64 = 0x534f_5342_4c4b_5401;
pub const RNG_DRIVER_SOURCE_INVOCATION_POLICY_ID: u64 = 0x534f_5352_4e47_5001;
pub const RNG_DRIVER_SOURCE_TRAMPOLINE_ID: u64 = 0x534f_5352_4e47_5401;
pub const RAW_STORE_SERVICE_INVOCATION_POLICY_ID: u64 = 0x534f_5352_4157_5001;
pub const RAW_STORE_SERVICE_TRAMPOLINE_ID: u64 = 0x534f_5352_4157_5401;
pub const BOOT_CLOCK_FACET_POLICY_ID: u64 = 0x534f_5343_4c4b_4601;

/// C4 artifact inputs only. The complete active profile below remains seven roots until the
/// joint cutover; these declarations do not add a root or a raw-domain/MM authorization entry.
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
        interface_revision: MM_SYSTEM_MEMORY_INTERFACE_REVISION,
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
        interface_revision: MM_SYSTEM_MEMORY_INTERFACE_REVISION,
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

/// QEMU `virt` exposes a 10 MHz BootMonotonic source. Root grants use a finite generation-lifetime
/// ceiling rather than an operational timeout: generation revocation/D90 owns their normal end.
/// The half-range keeps `boot_now + window` representable for any realistic boot epoch without
/// inventing an unimplemented periodic root-grant renewal protocol.
pub const BOOT_MONOTONIC_TICKS_PER_SECOND: u64 = 10_000_000;
pub const SYSTEM_ROOT_HANDLE_DEADLINE_WINDOW_TICKS: u64 = u64::MAX / 2;
pub const MM_SYSTEM_MEMORY_MAX_CALL_TICKS: u64 = BOOT_MONOTONIC_TICKS_PER_SECOND / 10;
pub const MM_SYSTEM_MEMORY_CPU_RESERVATION_TICKS: u64 = MM_SYSTEM_MEMORY_MAX_CALL_TICKS / 4;
const _: () = assert!(ENTROPY_SOURCE_BATCH_DEADLINE_TICKS <= MM_SYSTEM_MEMORY_MAX_CALL_TICKS);
const _: () = assert!(
    ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS == SYSTEM_ROOT_HANDLE_DEADLINE_WINDOW_TICKS
);
pub const BLOCK_DRIVER_MAX_CALL_TICKS: u64 = BOOT_MONOTONIC_TICKS_PER_SECOND;
pub const BLOCK_DRIVER_CPU_RESERVATION_TICKS: u64 = BLOCK_DRIVER_MAX_CALL_TICKS / 4;
pub const RNG_DRIVER_MAX_CALL_TICKS: u64 = BOOT_MONOTONIC_TICKS_PER_SECOND;
pub const RNG_DRIVER_CPU_RESERVATION_TICKS: u64 = RNG_DRIVER_MAX_CALL_TICKS / 4;
pub const RAW_STORE_MAX_CALL_TICKS: u64 = BOOT_MONOTONIC_TICKS_PER_SECOND;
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
        interface_revision: MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        rights: BLOCK_DRIVER_MEMORY_CLIENT_RIGHTS,
        operation_budget: BLOCK_DRIVER_MEMORY_CLIENT_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: MM_SYSTEM_MEMORY_ENDPOINT_QUEUE_UNITS,
        interface_id: MM_SYSTEM_MEMORY_INTERFACE_ID,
    },
];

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
        interface_revision: MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        rights: RNG_DRIVER_MEMORY_CLIENT_RIGHTS,
        operation_budget: RNG_DRIVER_MEMORY_CLIENT_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: MM_SYSTEM_MEMORY_ENDPOINT_QUEUE_UNITS,
        interface_id: MM_SYSTEM_MEMORY_INTERFACE_ID,
    },
];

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
        interface_revision: MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        rights: ENTROPY_MEMORY_CLIENT_RIGHTS,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: MM_SYSTEM_MEMORY_ENDPOINT_QUEUE_UNITS,
        interface_id: MM_SYSTEM_MEMORY_INTERFACE_ID,
    },
];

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
        interface_revision: MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        rights: RAW_STORE_MEMORY_CLIENT_RIGHTS,
        operation_budget: RAW_STORE_MEMORY_CLIENT_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: MM_SYSTEM_MEMORY_ENDPOINT_QUEUE_UNITS,
        interface_id: MM_SYSTEM_MEMORY_INTERFACE_ID,
    },
];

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
        interface_revision: MEMORY_CONTROL_INTERFACE_REVISION,
        rights: MEMORY_CONTROL_KNOWN_RIGHTS,
        operation_budget: MM_MEMORY_CONTROL_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: 0,
        interface_id: MEMORY_CONTROL_INTERFACE_ID,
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
        interface_revision: MM_SYSTEM_MEMORY_INTERFACE_REVISION,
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
        operation_set_id: MM_SYSTEM_MEMORY_OPERATION_SET_ID,
        invocation_policy_id: MM_SYSTEM_MEMORY_INVOCATION_POLICY_ID,
        trampoline_id: MM_SYSTEM_MEMORY_TRAMPOLINE_ID,
        rules: &MM_SYSTEM_MEMORY_INVOCATION_RULES,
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
        0,
        0,
    );
    InvocationPolicyRuleProfile {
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

pub static RAW_STORE_SERVICE_INVOCATION_RULES: [InvocationPolicyRuleProfile; 10] = [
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
    raw_store_buffer_rule(
        RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK,
        2,
        2,
        BUFFER_RIGHT_READ,
    ),
    raw_store_scalar_rule(RAW_STORE_OPERATION_COMMIT_OBJECT_PUT, 1, 0),
    raw_store_scalar_rule(RAW_STORE_OPERATION_ABORT_OBJECT_PUT, 1, 0),
    raw_store_scalar_rule(RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF, 1, 13),
    raw_store_scalar_rule(RAW_STORE_OPERATION_RELEASE_OBJECT, 1, 4),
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

pub const CONTROL_PAGES: [MachineBootRange; 2] = [
    MachineBootRange::new(8, 8).unwrap(),
    MachineBootRange::new(16, 8).unwrap(),
];

// Each protected slot is 16 MiB. A/B here are durable boot slots, never workspace identities.
pub const BOOT_SLOTS: [MachineBootRange; 2] = [
    MachineBootRange::new(2_048, 32_768).unwrap(),
    MachineBootRange::new(34_816, 32_768).unwrap(),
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

pub fn boot_block_resource_digest() -> [u8; 32] {
    shared::platform_resource::canonical_platform_resource_digest(BOOT_BLOCK_RESOURCE)
}

pub const TEST_KEY_ID: [u8; 32] = [
    0xf6, 0x02, 0x72, 0x08, 0x8b, 0x5a, 0x81, 0xdb, 0xea, 0xe8, 0x98, 0x20, 0x7f, 0x4f, 0xe5, 0x42,
    0x01, 0x2b, 0xe7, 0xd5, 0xa1, 0x6a, 0x06, 0xac, 0xf8, 0x83, 0xa7, 0x71, 0x92, 0x68, 0x26, 0xf5,
];

pub const TEST_PUBLIC_KEY: [u8; 32] = [
    0xce, 0x63, 0x4f, 0x70, 0xe8, 0xaf, 0x55, 0xcf, 0x29, 0x11, 0x6c, 0xc9, 0x34, 0x2d, 0x43, 0x6f,
    0x69, 0x28, 0xf2, 0x39, 0xaa, 0xae, 0x16, 0x57, 0x8b, 0x07, 0xa9, 0xed, 0x47, 0x06, 0x81, 0x38,
];

pub static TRUSTED_KEYS: [TrustedBootKey; 1] = [TrustedBootKey::new(TEST_KEY_ID, TEST_PUBLIC_KEY)
    .expect("the C3 public trust root is structurally valid")];

// Explicit test-generation builder public key. Its private signing input stays
// outside the manifest; it is independent of the protected-boot signing key.
pub const PROVENANCE_TRUST_POLICY_EPOCH: u64 = 1;
pub static TRUSTED_PROVENANCE_KEYS: [TrustedProvenanceKey; 1] =
    [TrustedProvenanceKey::from_public_key([
        0xf8, 0x0c, 0xcc, 0xdc, 0xe4, 0xae, 0x1c, 0x07, 0xae, 0x20, 0x8a, 0x2a, 0xdf, 0x99, 0xa3,
        0x10, 0xae, 0x42, 0x07, 0xe0, 0x30, 0x6f, 0xa0, 0x23, 0x61, 0x10, 0xb0, 0x68, 0x27, 0xbb,
        0xb8, 0xd0,
    ])
    .expect("the test-generation provenance public key is nonzero")];

/// Rebuild and validate the exact typed input before any protected I/O authority can exist.
pub fn manifest() -> MachineGenerationManifest<'static, 'static> {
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
        exact_seven_profile::profile(),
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
        manifest.kernel_bootstrap_profile(),
    )
}
