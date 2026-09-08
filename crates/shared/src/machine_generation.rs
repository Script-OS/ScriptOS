//! Authority-free typed input for one D125 machine generation.
//!
//! Trust comes from embedding one validated value in a formal boot artifact. This module neither
//! selects a disk nor grants I/O authority; it gives the host manifest compiler and HiveBase one
//! exact field model so policy and raw-image provisioning cannot drift.

use crate::boot_bundle::MAX_BOOT_BUNDLE_BYTES;
use crate::boot_control::BOOT_CONTROL_RECORD_BYTES;
#[cfg(test)]
use crate::boot_kernel::KernelBootstrapPlacementWindow;
use crate::boot_kernel::{KernelBootstrapPlacementProfile, KernelDeviceApertureProfile};
use crate::boot_policy::BootServiceSetPolicyProfile;
use crate::boot_slot::{TrustedBootKey, TrustedBootRoster, MAX_TRUSTED_BOOT_KEYS};
use crate::build_provenance::{
    verify_build_provenance_attestation, BuildProvenanceError, TrustedProvenanceKey,
    VerifiedBuildProvenanceFact, MAX_TRUSTED_PROVENANCE_KEYS,
};
use crate::platform_resource::{
    canonical_platform_resource_digest, PlatformResourceDigestInput, PlatformResourceDigestKind,
};

const MIN_LOGICAL_BLOCK_BYTES: u32 = 512;
const MAX_LOGICAL_BLOCK_BYTES: u32 = 4096;
const BOOT_SLOT_BUNDLE_OFFSET: u64 = 4096;
pub const BOOT_MACHINE_POLICY_DIGEST_DOMAIN: &[u8] = b"SOS.boot-machine-policy.v3\0";

/// Exact logical-block interval owned by one machine-generation protected boot policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineBootRange {
    start_lba: u64,
    block_count: u64,
}

impl MachineBootRange {
    pub const fn new(start_lba: u64, block_count: u64) -> Option<Self> {
        if block_count == 0 || start_lba.checked_add(block_count).is_none() {
            None
        } else {
            Some(Self {
                start_lba,
                block_count,
            })
        }
    }

    pub const fn start_lba(self) -> u64 {
        self.start_lba
    }

    pub const fn block_count(self) -> u64 {
        self.block_count
    }

    pub const fn end_lba(self) -> u64 {
        self.start_lba + self.block_count
    }

    pub const fn bytes(self, logical_block_bytes: u32) -> Option<u64> {
        self.block_count.checked_mul(logical_block_bytes as u64)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachineGenerationManifestError {
    ResourceDigestMismatch,
    InvalidTrustRoster,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProvenancePolicyError {
    Machine(MachineGenerationManifestError),
    Roster,
    Order,
    SigningRoleCollision,
    OutputTooSmall,
}

/// Checked C4 policy input component. This does not extend or authenticate the
/// frozen C3 machine digest, and is not another MachineGenerationManifest.
/// Its future embedding and all consumers must migrate together.
#[derive(Clone, Copy, Debug)]
pub struct ProvenanceTrustPolicy<'keys> {
    epoch: u64,
    keys: &'keys [TrustedProvenanceKey],
}

impl<'keys> ProvenanceTrustPolicy<'keys> {
    pub const fn epoch(self) -> u64 {
        self.epoch
    }
    pub const fn keys(self) -> &'keys [TrustedProvenanceKey] {
        self.keys
    }

    /// Component of the future complete machine preimage, not a stand-alone
    /// wire record: LE epoch:u64, count:u32, reserved:u32=0, then key-id/public
    /// key pairs (64 bytes each) in strictly increasing key-id byte order.
    /// No attestation, private key or build observations are encoded.
    pub fn write_preimage_component(
        self,
        output: &mut [u8],
    ) -> Result<usize, ProvenancePolicyError> {
        let len = 16 + self.keys.len() * 64;
        let bytes = output
            .get_mut(..len)
            .ok_or(ProvenancePolicyError::OutputTooSmall)?;
        bytes.fill(0);
        bytes[..8].copy_from_slice(&self.epoch.to_le_bytes());
        bytes[8..12].copy_from_slice(&(self.keys.len() as u32).to_le_bytes());
        for (key, row) in self.keys.iter().zip(bytes[16..].chunks_exact_mut(64)) {
            row[..32].copy_from_slice(&key.key_id());
            row[32..].copy_from_slice(&key.public_key());
        }
        Ok(len)
    }

    /// Consume policy-selected epoch/keys with the existing exact-revision fact.
    /// Callers must derive expected_revision from the rechecked self contents;
    /// neither this policy value nor a verified signature grants execution.
    pub fn verify(
        self,
        bytes: &[u8],
        expected_revision: [u8; 32],
    ) -> Result<VerifiedBuildProvenanceFact, BuildProvenanceError> {
        verify_build_provenance_attestation(bytes, expected_revision, self.epoch, self.keys)
    }
}

/// Canonical build-time facts embedded into one formal boot artifact.
///
/// The expected resource digest is emitted by the manifest compiler alongside the descriptor.
/// HiveBase recomputes it before constructing `BootMachinePolicy`, making generated-source drift
/// fail closed before protected I/O.
#[derive(Clone, Copy, Debug)]
pub struct MachineGenerationManifest<'keys, 'roots> {
    machine_policy_epoch: u64,
    boot_resource: PlatformResourceDigestInput,
    block_resource_digest: [u8; 32],
    logical_block_bytes: u32,
    control_pages: [MachineBootRange; 2],
    slots: [MachineBootRange; 2],
    kernel_bootstrap_profile: KernelBootstrapPlacementProfile,
    kernel_device_aperture: KernelDeviceApertureProfile,
    candidate_attempt_ceiling: u32,
    trusted_keys: &'keys [TrustedBootKey],
    boot_service_set_policy: BootServiceSetPolicyProfile<'roots>,
}

impl<'keys, 'roots> MachineGenerationManifest<'keys, 'roots> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        machine_policy_epoch: u64,
        boot_resource: PlatformResourceDigestInput,
        block_resource_digest: [u8; 32],
        logical_block_bytes: u32,
        control_pages: [MachineBootRange; 2],
        slots: [MachineBootRange; 2],
        kernel_bootstrap_profile: KernelBootstrapPlacementProfile,
        kernel_device_aperture: KernelDeviceApertureProfile,
        candidate_attempt_ceiling: u32,
        trusted_keys: &'keys [TrustedBootKey],
        boot_service_set_policy: BootServiceSetPolicyProfile<'roots>,
    ) -> Option<Self> {
        if machine_policy_epoch == 0
            || !boot_resource.is_well_formed()
            || digest_is_zero(&block_resource_digest)
            || candidate_attempt_ceiling == 0
            || !valid_logical_block_size(logical_block_bytes)
            || trusted_keys.is_empty()
            || trusted_keys.len() > MAX_TRUSTED_BOOT_KEYS
            || boot_service_set_policy.policy_digest() == [0; 32]
        {
            return None;
        }
        match boot_resource.kind() {
            PlatformResourceDigestKind::VirtioMmioTransport => {}
            PlatformResourceDigestKind::Uart => return None,
        }
        match control_pages[0].bytes(logical_block_bytes) {
            Some(bytes) if bytes == BOOT_CONTROL_RECORD_BYTES as u64 => {}
            _ => return None,
        }
        match control_pages[1].bytes(logical_block_bytes) {
            Some(bytes) if bytes == BOOT_CONTROL_RECORD_BYTES as u64 => {}
            _ => return None,
        }
        let slot_bytes_a = match slots[0].bytes(logical_block_bytes) {
            Some(bytes) => bytes,
            None => return None,
        };
        let slot_bytes_b = match slots[1].bytes(logical_block_bytes) {
            Some(bytes) => bytes,
            None => return None,
        };
        let minimum_slot_bytes =
            match BOOT_SLOT_BUNDLE_OFFSET.checked_add(logical_block_bytes as u64) {
                Some(bytes) => bytes,
                None => return None,
            };
        let maximum_slot_bytes =
            match BOOT_SLOT_BUNDLE_OFFSET.checked_add(MAX_BOOT_BUNDLE_BYTES as u64) {
                Some(bytes) => bytes,
                None => return None,
            };
        if slot_bytes_a != slot_bytes_b
            || slot_bytes_a < minimum_slot_bytes
            || slot_bytes_a > maximum_slot_bytes
        {
            return None;
        }
        let aperture_start = kernel_device_aperture.gstage_root_branch_start();
        let aperture_end = kernel_device_aperture.gstage_root_branch_end();
        let placement_windows = kernel_bootstrap_profile.windows();
        let mut window = 0;
        while window < placement_windows.len() {
            if ranges_overlap_addresses(
                aperture_start,
                aperture_end,
                placement_windows[window].start(),
                placement_windows[window].end(),
            ) {
                return None;
            }
            window += 1;
        }
        let protected = [control_pages[0], control_pages[1], slots[0], slots[1]];
        let mut left = 0;
        while left < protected.len() {
            let mut right = left + 1;
            while right < protected.len() {
                if ranges_overlap(protected[left], protected[right]) {
                    return None;
                }
                right += 1;
            }
            left += 1;
        }
        let mut key = 0;
        while key < trusted_keys.len() {
            let mut previous = 0;
            while previous < key {
                if digest_equal(
                    &trusted_keys[key].key_id(),
                    &trusted_keys[previous].key_id(),
                ) || digest_equal(
                    &trusted_keys[key].public_key(),
                    &trusted_keys[previous].public_key(),
                ) {
                    return None;
                }
                previous += 1;
            }
            key += 1;
        }
        Some(Self {
            machine_policy_epoch,
            boot_resource,
            block_resource_digest,
            logical_block_bytes,
            control_pages,
            slots,
            kernel_bootstrap_profile,
            kernel_device_aperture,
            candidate_attempt_ceiling,
            trusted_keys,
            boot_service_set_policy,
        })
    }

    /// Recheck generated digest and every Ed25519 public key before the target policy exists.
    pub fn validate(self) -> Result<(), MachineGenerationManifestError> {
        if canonical_platform_resource_digest(self.boot_resource) != self.block_resource_digest {
            return Err(MachineGenerationManifestError::ResourceDigestMismatch);
        }
        TrustedBootRoster::new(self.machine_policy_epoch, self.trusted_keys)
            .and_then(TrustedBootRoster::validate_verifying_keys)
            .map_err(|_| MachineGenerationManifestError::InvalidTrustRoster)
    }

    pub const fn machine_policy_epoch(self) -> u64 {
        self.machine_policy_epoch
    }

    /// Check the proposed provenance input against this exact boot roster. The
    /// resulting component is not included in policy_digest() until the joint
    /// C4 manifest/producer/target cutover; no C3 admission path consumes it.
    pub fn check_provenance_policy<'provenance>(
        self,
        epoch: u64,
        keys: &'provenance [TrustedProvenanceKey],
    ) -> Result<ProvenanceTrustPolicy<'provenance>, ProvenancePolicyError> {
        self.validate().map_err(ProvenancePolicyError::Machine)?;
        if epoch == 0 || keys.is_empty() || keys.len() > MAX_TRUSTED_PROVENANCE_KEYS {
            return Err(ProvenancePolicyError::Roster);
        }
        if keys
            .windows(2)
            .any(|pair| pair[0].key_id() >= pair[1].key_id())
        {
            return Err(ProvenancePolicyError::Order);
        }
        for key in keys {
            ed25519_dalek::VerifyingKey::from_bytes(&key.public_key())
                .map_err(|_| ProvenancePolicyError::Roster)?;
            if self
                .trusted_keys
                .iter()
                .any(|boot| boot.key_id() == key.key_id() || boot.public_key() == key.public_key())
            {
                return Err(ProvenancePolicyError::SigningRoleCollision);
            }
        }
        Ok(ProvenanceTrustPolicy { epoch, keys })
    }

    pub const fn boot_resource(self) -> PlatformResourceDigestInput {
        self.boot_resource
    }

    pub const fn block_resource_digest(self) -> [u8; 32] {
        self.block_resource_digest
    }

    pub const fn logical_block_bytes(self) -> u32 {
        self.logical_block_bytes
    }

    pub const fn control_pages(self) -> [MachineBootRange; 2] {
        self.control_pages
    }

    pub const fn slots(self) -> [MachineBootRange; 2] {
        self.slots
    }

    /// M1 exports one contiguous normal-data suffix. The complete prefix through the highest
    /// protected boot range is charged as SYSTEM reserved, including alignment gaps; this avoids
    /// exposing a sparse physical-LBA map to a VU driver or duplicating protected ranges outside
    /// the canonical manifest.
    pub const fn normal_block_namespace_start_lba(self) -> u64 {
        let protected = [
            self.control_pages[0],
            self.control_pages[1],
            self.slots[0],
            self.slots[1],
        ];
        let mut index = 0;
        let mut start = 0;
        while index < protected.len() {
            if protected[index].end_lba() > start {
                start = protected[index].end_lba();
            }
            index += 1;
        }
        start
    }

    pub const fn kernel_bootstrap_profile(self) -> KernelBootstrapPlacementProfile {
        self.kernel_bootstrap_profile
    }

    pub const fn kernel_device_aperture(self) -> KernelDeviceApertureProfile {
        self.kernel_device_aperture
    }

    pub const fn candidate_attempt_ceiling(self) -> u32 {
        self.candidate_attempt_ceiling
    }

    pub const fn trusted_keys(self) -> &'keys [TrustedBootKey] {
        self.trusted_keys
    }

    pub const fn boot_service_set_policy(self) -> BootServiceSetPolicyProfile<'roots> {
        self.boot_service_set_policy
    }

    pub fn policy_digest(self) -> [u8; 32] {
        canonical_machine_policy_digest(
            self.machine_policy_epoch,
            self.block_resource_digest,
            self.logical_block_bytes,
            self.control_pages,
            self.slots,
            self.kernel_bootstrap_profile,
            self.kernel_device_aperture,
            self.candidate_attempt_ceiling,
            self.trusted_keys,
            self.boot_service_set_policy,
        )
    }
}

/// Hash the exact policy facts shared by the target authority and the host image builder.
///
/// This function grants no authority and does not replace [`MachineGenerationManifest::validate`].
fn canonical_machine_policy_digest(
    machine_policy_epoch: u64,
    block_resource_digest: [u8; 32],
    logical_block_bytes: u32,
    control_pages: [MachineBootRange; 2],
    slots: [MachineBootRange; 2],
    kernel_bootstrap_profile: KernelBootstrapPlacementProfile,
    kernel_device_aperture: KernelDeviceApertureProfile,
    candidate_attempt_ceiling: u32,
    trusted_keys: &[TrustedBootKey],
    boot_service_set_policy: BootServiceSetPolicyProfile<'_>,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(BOOT_MACHINE_POLICY_DIGEST_DOMAIN);
    hasher.update(&machine_policy_epoch.to_le_bytes());
    hasher.update(&block_resource_digest);
    hasher.update(&logical_block_bytes.to_le_bytes());
    for range in control_pages.into_iter().chain(slots) {
        hasher.update(&range.start_lba().to_le_bytes());
        hasher.update(&range.block_count().to_le_bytes());
    }
    for window in kernel_bootstrap_profile.windows() {
        hasher.update(&window.start().to_le_bytes());
        hasher.update(&window.end().to_le_bytes());
    }
    hasher.update(&kernel_device_aperture.start().to_le_bytes());
    hasher.update(&kernel_device_aperture.end().to_le_bytes());
    hasher.update(&candidate_attempt_ceiling.to_le_bytes());
    hasher.update(&(trusted_keys.len() as u32).to_le_bytes());
    for key in trusted_keys {
        hasher.update(&key.key_id());
        hasher.update(&key.public_key());
    }
    hasher.update(&boot_service_set_policy.policy_digest());
    *hasher.finalize().as_bytes()
}

const fn valid_logical_block_size(bytes: u32) -> bool {
    bytes >= MIN_LOGICAL_BLOCK_BYTES
        && bytes <= MAX_LOGICAL_BLOCK_BYTES
        && bytes.is_power_of_two()
        && BOOT_CONTROL_RECORD_BYTES % bytes as usize == 0
}

const fn ranges_overlap(left: MachineBootRange, right: MachineBootRange) -> bool {
    left.start_lba < right.end_lba() && right.start_lba < left.end_lba()
}

const fn ranges_overlap_addresses(
    left_start: u64,
    left_end: u64,
    right_start: u64,
    right_end: u64,
) -> bool {
    left_start < right_end && right_start < left_end
}

const fn digest_is_zero(digest: &[u8; 32]) -> bool {
    let mut index = 0;
    while index < digest.len() {
        if digest[index] != 0 {
            return false;
        }
        index += 1;
    }
    true
}

const fn digest_equal(left: &[u8; 32], right: &[u8; 32]) -> bool {
    let mut index = 0;
    while index < left.len() {
        if left[index] != right[index] {
            return false;
        }
        index += 1;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boot_policy::MachineBootRootProfile;
    use crate::build_provenance::{provenance_signing_key_id, TrustedProvenanceKey};
    use crate::platform_resource::PlatformResourceDigestKind;
    use ed25519_dalek::SigningKey;

    const RFC8032_PUBLIC_KEY: [u8; 32] = [
        0xd7, 0x5a, 0x98, 0x01, 0x82, 0xb1, 0x0a, 0xb7, 0xd5, 0x4b, 0xfe, 0xd3, 0xc9, 0x64, 0x07,
        0x3a, 0x0e, 0xe1, 0x72, 0xf3, 0xda, 0xa6, 0x23, 0x25, 0xaf, 0x02, 0x1a, 0x68, 0xf7, 0x07,
        0x51, 0x1a,
    ];

    fn resource() -> PlatformResourceDigestInput {
        PlatformResourceDigestInput::new(
            PlatformResourceDigestKind::VirtioMmioTransport,
            7,
            0x1000_1000,
            0x1000,
            None,
        )
    }

    fn keys() -> [TrustedBootKey; 1] {
        [TrustedBootKey::new([1; 32], RFC8032_PUBLIC_KEY).unwrap()]
    }

    fn ranges() -> ([MachineBootRange; 2], [MachineBootRange; 2]) {
        (
            [
                MachineBootRange::new(8, 8).unwrap(),
                MachineBootRange::new(16, 8).unwrap(),
            ],
            [
                MachineBootRange::new(2048, 4096).unwrap(),
                MachineBootRange::new(6144, 4096).unwrap(),
            ],
        )
    }

    fn kernel_profile() -> KernelBootstrapPlacementProfile {
        KernelBootstrapPlacementProfile::new([
            KernelBootstrapPlacementWindow::new(0x4000_0000, 0x6000_0000).unwrap(),
            KernelBootstrapPlacementWindow::new(0x6000_0000, 0x7000_0000).unwrap(),
            KernelBootstrapPlacementWindow::new(0x7000_0000, 0x7800_0000).unwrap(),
        ])
        .unwrap()
    }

    fn device_aperture() -> KernelDeviceApertureProfile {
        KernelDeviceApertureProfile::new(0x2000_0000, 0x2020_0000).unwrap()
    }

    fn boot_service_set_policy() -> BootServiceSetPolicyProfile<'static> {
        static ROOTS: [MachineBootRootProfile<'static>; 2] = [
            MachineBootRootProfile {
                root_role_id: 1,
                direct_dependency_mask: 0,
                pm_genesis: true,
                memory_handoff_recipient: false,
                root_image_plan_digest: [1; 32],
                execution_context_digest: [2; 32],
                initial_handle_plan_digest: [3; 32],
                root_image_bytes_digest: [4; 32],
                package_revision_digest: [5; 32],
                ready_contract_digest: [6; 32],
                entry_contract: crate::startup_abi::EntryContractId::new([1; 16]).unwrap(),
                execution_class: crate::kernel_abi::ExecutionClass::NativeRv64Integer,
                kernel_abi_revision: 1,
                trap_abi_class: crate::kernel_abi::TrapAbiClass::ScriptOsNative,
                startup_abi_revision: 1,
                loader_policy_revision: 1,
                system_workspace_id: 1,
                workspace_generation: 1,
                identity_policy_revision: 1,
                charge_policy_revision: 1,
                grant_policy_revision: 1,
                initial_handle_count: 0,
                launch_timeout_ticks: 1,
                layout_window_start: 0x4000_0000,
                layout_window_end: 0x8000_0000,
                max_stack_random_padding: 0x100,
                initial_handles: &[],
                driver_dma_windows: &[],
                bulk_buffer_windows: &[],
            },
            MachineBootRootProfile {
                root_role_id: 2,
                direct_dependency_mask: 1,
                pm_genesis: false,
                memory_handoff_recipient: true,
                root_image_plan_digest: [7; 32],
                execution_context_digest: [8; 32],
                initial_handle_plan_digest: [9; 32],
                root_image_bytes_digest: [10; 32],
                package_revision_digest: [11; 32],
                ready_contract_digest: [12; 32],
                entry_contract: crate::startup_abi::EntryContractId::new([2; 16]).unwrap(),
                execution_class: crate::kernel_abi::ExecutionClass::NativeRv64Integer,
                kernel_abi_revision: 1,
                trap_abi_class: crate::kernel_abi::TrapAbiClass::ScriptOsNative,
                startup_abi_revision: 1,
                loader_policy_revision: 1,
                system_workspace_id: 1,
                workspace_generation: 1,
                identity_policy_revision: 1,
                charge_policy_revision: 1,
                grant_policy_revision: 1,
                initial_handle_count: 0,
                launch_timeout_ticks: 1,
                layout_window_start: 0x4000_0000,
                layout_window_end: 0x8000_0000,
                max_stack_random_padding: 0x100,
                initial_handles: &[],
                driver_dma_windows: &[],
                bulk_buffer_windows: &[],
            },
        ];
        BootServiceSetPolicyProfile::new(&ROOTS).unwrap()
    }

    fn manifest<'a>(keys: &'a [TrustedBootKey]) -> MachineGenerationManifest<'a, 'a> {
        let resource = resource();
        let (control, slots) = ranges();
        MachineGenerationManifest::new(
            7,
            resource,
            canonical_platform_resource_digest(resource),
            512,
            control,
            slots,
            kernel_profile(),
            device_aperture(),
            3,
            keys,
            boot_service_set_policy(),
        )
        .unwrap()
    }

    fn provenance_key(seed: u8) -> TrustedProvenanceKey {
        let signing_key = SigningKey::from_bytes(&[seed; 32]);
        let public_key = signing_key.verifying_key().to_bytes();
        TrustedProvenanceKey::new(provenance_signing_key_id(public_key), public_key).unwrap()
    }

    fn sorted_provenance_keys() -> [TrustedProvenanceKey; 8] {
        let mut result = [provenance_key(11); 8];
        for (index, key) in result.iter_mut().enumerate() {
            *key = provenance_key(11 + index as u8);
        }
        result.sort_by_key(|key| key.key_id());
        result
    }

    #[test]
    fn provenance_policy_rejects_roster_shape_and_invalid_keys() {
        let boot = keys();
        let canonical = manifest(&boot);
        let valid = provenance_key(11);
        assert!(matches!(
            canonical.check_provenance_policy(0, &[valid]),
            Err(ProvenancePolicyError::Roster)
        ));
        assert!(matches!(
            canonical.check_provenance_policy(1, &[]),
            Err(ProvenancePolicyError::Roster)
        ));
        let too_many = sorted_provenance_keys();
        let nine = [
            too_many[0],
            too_many[1],
            too_many[2],
            too_many[3],
            too_many[4],
            too_many[5],
            too_many[6],
            too_many[7],
            provenance_key(19),
        ];
        assert!(matches!(
            canonical.check_provenance_policy(1, &nine),
            Err(ProvenancePolicyError::Roster)
        ));

        let duplicate = [valid, valid];
        assert!(matches!(
            canonical.check_provenance_policy(1, &duplicate),
            Err(ProvenancePolicyError::Order)
        ));
        let first = provenance_key(11);
        let second = provenance_key(12);
        let unsorted = if first.key_id() < second.key_id() {
            [second, first]
        } else {
            [first, second]
        };
        assert!(matches!(
            canonical.check_provenance_policy(1, &unsorted),
            Err(ProvenancePolicyError::Order)
        ));

        let mut one_then_zero = [0u8; 32];
        one_then_zero[0] = 1;
        let mut two_then_zero = [0u8; 32];
        two_then_zero[0] = 2;
        let invalid_public = [[0xff; 32], [1; 32], [2; 32], one_then_zero, two_then_zero]
            .into_iter()
            .find(|bytes| ed25519_dalek::VerifyingKey::from_bytes(bytes).is_err())
            .unwrap();
        let invalid =
            TrustedProvenanceKey::new(provenance_signing_key_id(invalid_public), invalid_public)
                .unwrap();
        assert!(matches!(
            canonical.check_provenance_policy(1, &[invalid]),
            Err(ProvenancePolicyError::Roster)
        ));
    }

    #[test]
    fn provenance_policy_rejects_boot_role_collisions() {
        let provenance = provenance_key(11);
        let same_public_boot = [TrustedBootKey::new([9; 32], provenance.public_key()).unwrap()];
        assert!(matches!(
            manifest(&same_public_boot).check_provenance_policy(1, &[provenance]),
            Err(ProvenancePolicyError::SigningRoleCollision)
        ));

        let same_id_boot = [TrustedBootKey::new(provenance.key_id(), RFC8032_PUBLIC_KEY).unwrap()];
        assert!(matches!(
            manifest(&same_id_boot).check_provenance_policy(1, &[provenance]),
            Err(ProvenancePolicyError::SigningRoleCollision)
        ));
    }

    #[test]
    fn provenance_policy_preimage_is_canonical_bounded_and_sensitive() {
        let boot = keys();
        let all = sorted_provenance_keys();
        let selected = &all[..4];
        let policy = manifest(&boot)
            .check_provenance_policy(8, selected)
            .unwrap();
        assert_eq!(policy.epoch(), 8);
        assert_eq!(policy.keys(), selected);

        let length = 16 + selected.len() * 64;
        // Independent concatenation of the specified fields, without the
        // encoder's row slicing/offset arithmetic.
        let mut expected = [8u8, 0, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0].to_vec();
        for key in selected {
            expected.extend_from_slice(&key.key_id());
            expected.extend_from_slice(&key.public_key());
        }
        let mut short = [0xa5; 271];
        assert_eq!(
            policy.write_preimage_component(&mut short),
            Err(ProvenancePolicyError::OutputTooSmall)
        );
        assert!(short.iter().all(|byte| *byte == 0xa5));

        let mut output = [0xa5; 279];
        assert_eq!(policy.write_preimage_component(&mut output), Ok(length));
        assert_eq!(&output[..length], expected.as_slice());
        assert!(output[length..].iter().all(|byte| *byte == 0xa5));
        assert_eq!(&output[12..16], &[0, 0, 0, 0]);

        let epoch_changed = manifest(&boot)
            .check_provenance_policy(9, selected)
            .unwrap();
        let mut changed = [0u8; 272];
        epoch_changed
            .write_preimage_component(&mut changed)
            .unwrap();
        assert_ne!(changed.as_slice(), expected.as_slice());
        let replacement = provenance_key(19);
        let mut changed_keys = [selected[0], selected[1], selected[2], replacement];
        changed_keys.sort_by_key(|key| key.key_id());
        let key_changed = manifest(&boot)
            .check_provenance_policy(8, &changed_keys)
            .unwrap();
        key_changed.write_preimage_component(&mut changed).unwrap();
        assert_ne!(changed.as_slice(), expected.as_slice());

        let maximum = manifest(&boot).check_provenance_policy(1, &all).unwrap();
        let mut maximum_output = [0u8; 528];
        assert_eq!(
            maximum.write_preimage_component(&mut maximum_output),
            Ok(528)
        );
        assert_eq!(&maximum_output[8..12], &8u32.to_le_bytes());
    }

    #[test]
    fn canonical_manifest_validates_resource_and_roster() {
        let keys = keys();
        assert_eq!(manifest(&keys).validate(), Ok(()));
        assert_eq!(manifest(&keys).normal_block_namespace_start_lba(), 10_240);
    }

    #[test]
    fn policy_digest_binds_kernel_bootstrap_windows() {
        let keys = keys();
        let canonical = manifest(&keys);
        let resource = resource();
        let (control, slots) = ranges();
        let shifted_profile = KernelBootstrapPlacementProfile::new([
            KernelBootstrapPlacementWindow::new(0x4000_1000, 0x6000_0000).unwrap(),
            KernelBootstrapPlacementWindow::new(0x6000_0000, 0x7000_0000).unwrap(),
            KernelBootstrapPlacementWindow::new(0x7000_0000, 0x7800_0000).unwrap(),
        ])
        .unwrap();
        let shifted = MachineGenerationManifest::new(
            7,
            resource,
            canonical_platform_resource_digest(resource),
            512,
            control,
            slots,
            shifted_profile,
            device_aperture(),
            3,
            &keys,
            boot_service_set_policy(),
        )
        .unwrap();
        assert_ne!(canonical.policy_digest(), shifted.policy_digest());
    }

    #[test]
    fn policy_digest_binds_device_aperture_and_reserves_its_root_branch() {
        let keys = keys();
        let canonical = manifest(&keys);
        let resource = resource();
        let (control, slots) = ranges();
        let shifted_aperture = KernelDeviceApertureProfile::new(0x2040_0000, 0x2060_0000).unwrap();
        let shifted = MachineGenerationManifest::new(
            7,
            resource,
            canonical_platform_resource_digest(resource),
            512,
            control,
            slots,
            kernel_profile(),
            shifted_aperture,
            3,
            &keys,
            boot_service_set_policy(),
        )
        .unwrap();
        assert_ne!(canonical.policy_digest(), shifted.policy_digest());

        let shared_root_profile = KernelBootstrapPlacementProfile::new([
            KernelBootstrapPlacementWindow::new(0x3000_0000, 0x3800_0000).unwrap(),
            KernelBootstrapPlacementWindow::new(0x4000_0000, 0x5000_0000).unwrap(),
            KernelBootstrapPlacementWindow::new(0x5000_0000, 0x5800_0000).unwrap(),
        ])
        .unwrap();
        assert!(MachineGenerationManifest::new(
            7,
            resource,
            canonical_platform_resource_digest(resource),
            512,
            control,
            slots,
            shared_root_profile,
            device_aperture(),
            3,
            &keys,
            boot_service_set_policy(),
        )
        .is_none());
    }

    #[test]
    fn policy_digest_binds_the_complete_boot_service_set_profile() {
        let keys = keys();
        let canonical = manifest(&keys);
        let original = boot_service_set_policy();
        let mut roots = [original.root(0).unwrap(), original.root(1).unwrap()];
        roots[1].ready_contract_digest[0] ^= 1;
        let altered = BootServiceSetPolicyProfile::new(&roots).unwrap();
        let resource = resource();
        let (control, slots) = ranges();
        let shifted = MachineGenerationManifest::new(
            7,
            resource,
            canonical_platform_resource_digest(resource),
            512,
            control,
            slots,
            kernel_profile(),
            device_aperture(),
            3,
            &keys,
            altered,
        )
        .unwrap();
        assert_ne!(canonical.policy_digest(), shifted.policy_digest());
    }

    #[test]
    fn generated_resource_digest_drift_fails_closed() {
        let keys = keys();
        let (control, slots) = ranges();
        let bad = MachineGenerationManifest::new(
            7,
            resource(),
            [0x55; 32],
            512,
            control,
            slots,
            kernel_profile(),
            device_aperture(),
            3,
            &keys,
            boot_service_set_policy(),
        )
        .unwrap();
        assert_eq!(
            bad.validate(),
            Err(MachineGenerationManifestError::ResourceDigestMismatch)
        );
        assert!(matches!(
            bad.check_provenance_policy(1, &[provenance_key(11)]),
            Err(ProvenancePolicyError::Machine(
                MachineGenerationManifestError::ResourceDigestMismatch
            ))
        ));
    }

    #[test]
    fn static_policy_shape_rejects_overlap_and_ambiguous_trust_roster() {
        let keys = keys();
        let (control, slots) = ranges();
        let digest = canonical_platform_resource_digest(resource());
        assert!(MachineGenerationManifest::new(
            7,
            resource(),
            digest,
            512,
            [control[0], MachineBootRange::new(12, 8).unwrap()],
            slots,
            kernel_profile(),
            device_aperture(),
            3,
            &keys,
            boot_service_set_policy(),
        )
        .is_none());
        let duplicate = [keys[0], keys[0]];
        assert!(MachineGenerationManifest::new(
            7,
            resource(),
            digest,
            512,
            control,
            slots,
            kernel_profile(),
            device_aperture(),
            3,
            &duplicate,
            boot_service_set_policy(),
        )
        .is_none());

        let duplicate_public_key = [
            keys[0],
            TrustedBootKey::new([2; 32], RFC8032_PUBLIC_KEY).unwrap(),
        ];
        assert!(MachineGenerationManifest::new(
            7,
            resource(),
            digest,
            512,
            control,
            slots,
            kernel_profile(),
            device_aperture(),
            3,
            &duplicate_public_key,
            boot_service_set_policy(),
        )
        .is_none());

        let uart = PlatformResourceDigestInput::new(
            PlatformResourceDigestKind::Uart,
            7,
            0x1000_1000,
            0x1000,
            None,
        );
        assert!(MachineGenerationManifest::new(
            7,
            uart,
            canonical_platform_resource_digest(uart),
            512,
            control,
            slots,
            kernel_profile(),
            device_aperture(),
            3,
            &keys,
            boot_service_set_policy(),
        )
        .is_none());

        assert!(KernelBootstrapPlacementProfile::new([
            KernelBootstrapPlacementWindow::new(0x4000_0000, 0x6000_0000).unwrap(),
            KernelBootstrapPlacementWindow::new(0x5000_0000, 0x7000_0000).unwrap(),
            KernelBootstrapPlacementWindow::new(0x7000_0000, 0x7800_0000).unwrap(),
        ])
        .is_none());
        assert!(KernelBootstrapPlacementProfile::new([
            KernelBootstrapPlacementWindow::new(0x4000_0000, 0x6000_0000).unwrap(),
            KernelBootstrapPlacementWindow::new(0x6000_0000, 0x7000_0000).unwrap(),
            KernelBootstrapPlacementWindow::new(0xC000_0000, 0xC010_0000).unwrap(),
        ])
        .is_none());
        assert!(KernelBootstrapPlacementWindow::new(1 << 38, (1 << 38) + 4096).is_none());
        assert!(KernelDeviceApertureProfile::new(0xC800_0000, 0xC820_0000).is_none());
    }
}
