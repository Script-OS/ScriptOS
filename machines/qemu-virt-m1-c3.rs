//! Canonical C3 test machine generation for QEMU `virt`.
//!
//! This file is deliberately a typed Rust input rather than a disk/runtime configuration. The
//! formal C3 artifact and the raw-image builder include this exact source. It contains only a
//! public test trust root; the matching signing key is an external builder input and must never be
//! committed or embedded.

use shared::boot_kernel::{
    KernelBootstrapPlacementProfile, KernelBootstrapPlacementWindow, KernelDeviceApertureProfile,
};
use shared::boot_slot::TrustedBootKey;
use shared::machine_generation::{MachineBootRange, MachineGenerationManifest};
use shared::platform_resource::{
    PlatformInterruptDigestInput, PlatformResourceDigestInput, PlatformResourceDigestKind,
};

pub const MACHINE_POLICY_EPOCH: u64 = 1;
pub const LOGICAL_BLOCK_BYTES: u32 = 512;
pub const CANDIDATE_ATTEMPT_CEILING: u32 = 3;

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
