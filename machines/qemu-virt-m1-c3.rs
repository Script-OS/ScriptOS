//! Canonical C3 test machine generation for QEMU `virt`.
//!
//! This file is deliberately a typed Rust input rather than a disk/runtime configuration. The
//! formal C3 artifact and the raw-image builder include this exact source. It contains only a
//! public test trust root; the matching signing key is an external builder input and must never be
//! committed or embedded.

use shared::boot_kernel::{
    KernelBootstrapPlacementProfile, KernelBootstrapPlacementWindow, KernelDeviceApertureProfile,
};
use shared::boot_policy::{
    MachineEndpointPolicyProfile, MachineFacetPolicyProfile, MachineHandlePublicationProfile,
    MachineInitialHandlePolicy,
};
use shared::boot_root::{BootHandleSourceKind, InitialHandleIntent, NO_ROOT_INDEX};
use shared::boot_slot::TrustedBootKey;
use shared::invocation_policy::{
    InvocationBudgetProfile, InvocationCallKind, InvocationPolicyDecisionProfile,
    InvocationPolicyRuleProfile,
};
use shared::kernel_abi::{
    InvokeMode, BOOT_MONOTONIC_CLOCK_INTERFACE_ID, BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
    BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID, CLOCK_RIGHT_READ_NOW,
    MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS, MEMORY_CONTROL_INTERFACE_ID,
    MEMORY_CONTROL_INTERFACE_REVISION, MEMORY_CONTROL_KNOWN_RIGHTS, MEMORY_CONTROL_PAGE_BYTES,
    PROCESS_KNOWN_RIGHTS, PROCESS_SELF_INTERFACE_ID, PROCESS_SELF_INTERFACE_REVISION,
};
use shared::machine_generation::{MachineBootRange, MachineGenerationManifest};
use shared::memory_service::{
    MM_DEVICE_LAYOUT_MAX_BYTES, MM_DRIVER_MEMORY_INTERFACE_ID, MM_DRIVER_MEMORY_INTERFACE_REVISION,
    MM_DRIVER_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
    MM_DRIVER_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT,
    MM_DRIVER_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT, MM_DRIVER_MEMORY_OPERATION_SET_ID,
};
use shared::platform_resource::{
    PlatformInterruptDigestInput, PlatformResourceDigestInput, PlatformResourceDigestKind,
};
use shared::system_boot::{
    C3_MM_ROOT_INDEX, MM_BOOT_CLOCK_SLOT, MM_BOOT_MEMORY_HANDOFF_SLOT,
    MM_DRIVER_MEMORY_ENDPOINT_SLOT, MM_MEMORY_CONTROL_SLOT, MM_PROCESS_SELF_SLOT,
    PM_BOOT_CLOCK_SLOT, PM_FIRST_CHILD_PERMIT_SLOT, PM_LAST_CHILD_PERMIT_SLOT,
    PM_PROCESS_SELF_SLOT,
};

pub const MACHINE_POLICY_EPOCH: u64 = 1;
pub const LOGICAL_BLOCK_BYTES: u32 = 512;
pub const CANDIDATE_ATTEMPT_CEILING: u32 = 3;

/// Exact deployment contract for the `mm-v3` initial table. These values are signed plan and
/// machine-policy inputs; they are not global Native ABI slots or runtime-minted authority.
pub const MM_GRANT_POLICY_REVISION: u32 = 2;
pub const MM_DRIVER_MEMORY_RESOURCE_KEY: u64 = 0x534f_534d_4452_5201;
pub const MM_DRIVER_MEMORY_ENDPOINT_QUEUE_UNITS: u32 = 4;
pub const MM_PROCESS_SELF_OPERATION_BUDGET: u64 =
    (MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS * core::mem::size_of::<u64>()) as u64;
pub const MM_MEMORY_CONTROL_OPERATION_BUDGET: u64 =
    MM_DEVICE_LAYOUT_MAX_BYTES / MEMORY_CONTROL_PAGE_BYTES;
pub const MM_BOOT_CLOCK_OPERATION_BUDGET: u64 = 1;
pub const PM_GRANT_POLICY_REVISION: u32 = 1;
pub const PM_PROCESS_SELF_OPERATION_BUDGET: u64 = 1;
pub const PM_BOOT_CLOCK_OPERATION_BUDGET: u64 = 1;
pub const MM_DRIVER_MEMORY_PROVIDER_OPERATION_BUDGET: u64 = 1;

pub const MM_DRIVER_MEMORY_INVOCATION_POLICY_ID: u64 = 0x534f_534d_4452_5001;
pub const MM_DRIVER_MEMORY_TRAMPOLINE_ID: u64 = 0x534f_534d_4452_5401;
pub const BOOT_CLOCK_FACET_POLICY_ID: u64 = 0x534f_5343_4c4b_4601;

/// QEMU `virt` exposes a 10 MHz BootMonotonic source. Root grants use a finite generation-lifetime
/// ceiling rather than an operational timeout: generation revocation/D90 owns their normal end.
/// The half-range keeps `boot_now + window` representable for any realistic boot epoch without
/// inventing an unimplemented periodic root-grant renewal protocol.
pub const BOOT_MONOTONIC_TICKS_PER_SECOND: u64 = 10_000_000;
pub const SYSTEM_ROOT_HANDLE_DEADLINE_WINDOW_TICKS: u64 = u64::MAX / 2;
pub const MM_DRIVER_MEMORY_MAX_CALL_TICKS: u64 = BOOT_MONOTONIC_TICKS_PER_SECOND / 10;
pub const MM_DRIVER_MEMORY_CPU_RESERVATION_TICKS: u64 = MM_DRIVER_MEMORY_MAX_CALL_TICKS / 4;

pub const MM_INITIAL_HANDLE_INTENTS: [InitialHandleIntent; 5] = [
    InitialHandleIntent {
        target_slot: MM_PROCESS_SELF_SLOT,
        source_kind: BootHandleSourceKind::ProcessSelf,
        resource_key: 0,
        source_root_index: NO_ROOT_INDEX,
        interface_revision: PROCESS_SELF_INTERFACE_REVISION,
        rights: PROCESS_KNOWN_RIGHTS,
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
        target_slot: MM_DRIVER_MEMORY_ENDPOINT_SLOT,
        source_kind: BootHandleSourceKind::EndpointProvider,
        resource_key: MM_DRIVER_MEMORY_RESOURCE_KEY,
        source_root_index: C3_MM_ROOT_INDEX,
        interface_revision: MM_DRIVER_MEMORY_INTERFACE_REVISION,
        rights: shared::system_boot::MM_DRIVER_MEMORY_PROVIDER_RIGHTS,
        operation_budget: MM_DRIVER_MEMORY_PROVIDER_OPERATION_BUDGET,
        delegation_depth: 0,
        resource_units: MM_DRIVER_MEMORY_ENDPOINT_QUEUE_UNITS,
        interface_id: MM_DRIVER_MEMORY_INTERFACE_ID,
    },
];

const MM_DRIVER_MEMORY_BUDGET: InvocationBudgetProfile =
    InvocationBudgetProfile::new(MM_DRIVER_MEMORY_CPU_RESERVATION_TICKS, 0, 0, 0);

const fn mm_driver_memory_rule(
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
            maximum_call_ticks: MM_DRIVER_MEMORY_MAX_CALL_TICKS,
            reservation: MM_DRIVER_MEMORY_BUDGET,
            per_origin_outstanding_limit: 1,
            per_origin_budget_limit: MM_DRIVER_MEMORY_BUDGET,
            maximum_delegation_depth: 0,
        },
    }
}

pub static MM_DRIVER_MEMORY_INVOCATION_RULES: [InvocationPolicyRuleProfile; 3] = [
    mm_driver_memory_rule(MM_DRIVER_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT),
    mm_driver_memory_rule(MM_DRIVER_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT),
    mm_driver_memory_rule(MM_DRIVER_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW),
];

pub static MM_DRIVER_MEMORY_ENDPOINT_POLICY: MachineEndpointPolicyProfile =
    MachineEndpointPolicyProfile {
        operation_set_id: MM_DRIVER_MEMORY_OPERATION_SET_ID,
        invocation_policy_id: MM_DRIVER_MEMORY_INVOCATION_POLICY_ID,
        trampoline_id: MM_DRIVER_MEMORY_TRAMPOLINE_ID,
        rules: &MM_DRIVER_MEMORY_INVOCATION_RULES,
    };

/// Complete machine-owned half of the five exact `mm-v3` initial grants. The caller must pass the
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
    handles[MM_DRIVER_MEMORY_ENDPOINT_SLOT as usize].publication =
        MachineHandlePublicationProfile::Endpoint(&MM_DRIVER_MEMORY_ENDPOINT_POLICY);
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
        rights: PROCESS_KNOWN_RIGHTS,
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

pub const BOOT_BLOCK_RESOURCE_DIGEST: [u8; 32] = [
    0xab, 0x17, 0xb2, 0x4a, 0xff, 0x52, 0xdb, 0x07, 0x25, 0xd4, 0x05, 0x28, 0x10, 0x89, 0x02, 0x11,
    0x79, 0x68, 0xe0, 0x3f, 0x14, 0xad, 0xcf, 0x56, 0xab, 0xdc, 0x56, 0x53, 0xaa, 0xd4, 0xbd, 0x3b,
];

pub const TEST_KEY_ID: [u8; 32] = [
    0x22, 0x9d, 0x38, 0xc4, 0x77, 0x85, 0xdf, 0x1b, 0x94, 0x7f, 0x94, 0xe7, 0x98, 0x8d, 0x0f, 0x99,
    0x10, 0xa7, 0xc7, 0x60, 0x24, 0x94, 0x01, 0xc6, 0xde, 0xc9, 0x63, 0x08, 0xe7, 0x80, 0xb5, 0x91,
];

pub const TEST_PUBLIC_KEY: [u8; 32] = [
    0x49, 0xde, 0x2a, 0xc5, 0x2c, 0x89, 0x11, 0xca, 0x53, 0x53, 0x3d, 0x51, 0xf4, 0xe4, 0x80, 0xe8,
    0xc7, 0x9c, 0xc3, 0xd9, 0x10, 0x93, 0x1d, 0xa2, 0x28, 0x47, 0xf7, 0xbb, 0x95, 0x38, 0x44, 0xc4,
];

pub static TRUSTED_KEYS: [TrustedBootKey; 1] = [TrustedBootKey::new(TEST_KEY_ID, TEST_PUBLIC_KEY)
    .expect("the C3 public trust root is structurally valid")];

/// Rebuild and validate the exact typed input before any protected I/O authority can exist.
pub fn manifest() -> MachineGenerationManifest<'static> {
    let manifest = MachineGenerationManifest::new(
        MACHINE_POLICY_EPOCH,
        BOOT_BLOCK_RESOURCE,
        BOOT_BLOCK_RESOURCE_DIGEST,
        LOGICAL_BLOCK_BYTES,
        CONTROL_PAGES,
        BOOT_SLOTS,
        KERNEL_BOOTSTRAP_PROFILE,
        KERNEL_DEVICE_APERTURE,
        CANDIDATE_ATTEMPT_CEILING,
        &TRUSTED_KEYS,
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
    (
        shared::machine_generation::canonical_machine_policy_digest(
            MACHINE_POLICY_EPOCH,
            BOOT_BLOCK_RESOURCE_DIGEST,
            LOGICAL_BLOCK_BYTES,
            CONTROL_PAGES,
            BOOT_SLOTS,
            KERNEL_BOOTSTRAP_PROFILE,
            KERNEL_DEVICE_APERTURE,
            CANDIDATE_ATTEMPT_CEILING,
            &TRUSTED_KEYS,
        ),
        KERNEL_BOOTSTRAP_PROFILE,
    )
}
