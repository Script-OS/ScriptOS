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
use crate::boot_policy::{BootServiceSetPolicyProfile, M1BootTopologyPolicyProfile};
use crate::boot_slot::{TrustedBootKey, TrustedBootRoster, MAX_TRUSTED_BOOT_KEYS};
use crate::bootstrap_catalog::CatalogBinding;
use crate::build_provenance::{
    verify_build_provenance_attestation, BuildProvenanceError, TrustedProvenanceKey,
    VerifiedBuildProvenanceFact, MAX_TRUSTED_PROVENANCE_KEYS,
};
use crate::m1_boot_source::{
    M1_BOOT_SOURCE_HEADER_BLOCK_BYTES, M1_BOOT_SOURCE_SLOT_OFFSET, MAX_M1_BOOT_SOURCE_BYTES,
};
use crate::platform_resource::{
    canonical_platform_resource_digest, PlatformResourceDigestInput, PlatformResourceDigestKind,
};

const MIN_LOGICAL_BLOCK_BYTES: u32 = 512;
const MAX_LOGICAL_BLOCK_BYTES: u32 = 4096;
const BOOT_SLOT_BUNDLE_OFFSET: u64 = 4096;
pub const BOOT_MACHINE_POLICY_DIGEST_DOMAIN: &[u8] = b"SOS.boot-machine-policy.v5\0";
pub const M1_BOOT_MACHINE_POLICY_DIGEST_DOMAIN: &[u8] = b"SOS.boot-machine-policy.v6\0";

/// Classification comes from the one provisioning input, never a disk header or runtime mode.
/// The M1 topology is the sole owner of both root profiles and kernel-pair approvals.
#[derive(Clone, Copy, Debug)]
enum MachineBootProfile<'roots> {
    SingleKernel(BootServiceSetPolicyProfile<'roots>),
    M1 {
        topology: M1BootTopologyPolicyProfile<'roots>,
        normal_kernel_bootstrap: KernelBootstrapPlacementProfile,
    },
}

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
    InvalidProvenancePolicy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProvenancePolicyError {
    Roster,
    Order,
    SigningRoleCollision,
    OutputTooSmall,
}

/// Checked provenance input owned by the same machine-generation manifest and
/// included in its complete v5 digest. It is not independent runtime authority.
#[derive(Clone, Copy, Debug)]
pub struct ProvenanceTrustPolicy<'keys> {
    epoch: u64,
    keys: &'keys [TrustedProvenanceKey],
}

impl<'keys> ProvenanceTrustPolicy<'keys> {
    fn check(
        epoch: u64,
        keys: &'keys [TrustedProvenanceKey],
        boot_keys: &[TrustedBootKey],
    ) -> Result<Self, ProvenancePolicyError> {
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
            if boot_keys
                .iter()
                .any(|boot| boot.key_id() == key.key_id() || boot.public_key() == key.public_key())
            {
                return Err(ProvenancePolicyError::SigningRoleCollision);
            }
        }
        Ok(Self { epoch, keys })
    }
    pub const fn epoch(self) -> u64 {
        self.epoch
    }
    pub const fn keys(self) -> &'keys [TrustedProvenanceKey] {
        self.keys
    }

    /// Component of the complete v5 machine preimage, not a stand-alone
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
    provenance_policy: ProvenanceTrustPolicy<'keys>,
    boot_profile: MachineBootProfile<'roots>,
    bootstrap_catalog: CatalogBinding,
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
        provenance_trust_policy_epoch: u64,
        provenance_keys: &'keys [TrustedProvenanceKey],
        boot_service_set_policy: BootServiceSetPolicyProfile<'roots>,
        bootstrap_catalog: CatalogBinding,
    ) -> Option<Self> {
        Self::new_with_profile(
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
            provenance_trust_policy_epoch,
            provenance_keys,
            MachineBootProfile::SingleKernel(boot_service_set_policy),
            bootstrap_catalog,
        )
    }

    /// Construct the complete, post-ELF M1 machine input. `kernel_bootstrap` is ordered SYSTEM,
    /// normal. Both profiles describe GPA geometry in different VMs; their addresses may overlap.
    /// The device aperture belongs only to SYSTEM. This value is not a SoS compilation input:
    /// its topology approves both final kernel ELFs and their actual plan/image objects.
    #[allow(clippy::too_many_arguments)]
    pub fn new_m1(
        machine_policy_epoch: u64,
        boot_resource: PlatformResourceDigestInput,
        block_resource_digest: [u8; 32],
        logical_block_bytes: u32,
        control_pages: [MachineBootRange; 2],
        slots: [MachineBootRange; 2],
        kernel_bootstrap: [KernelBootstrapPlacementProfile; 2],
        system_device_aperture: KernelDeviceApertureProfile,
        candidate_attempt_ceiling: u32,
        trusted_keys: &'keys [TrustedBootKey],
        provenance_trust_policy_epoch: u64,
        provenance_keys: &'keys [TrustedProvenanceKey],
        topology: M1BootTopologyPolicyProfile<'roots>,
        bootstrap_catalog: CatalogBinding,
    ) -> Option<Self> {
        Self::new_with_profile(
            machine_policy_epoch,
            boot_resource,
            block_resource_digest,
            logical_block_bytes,
            control_pages,
            slots,
            kernel_bootstrap[0],
            system_device_aperture,
            candidate_attempt_ceiling,
            trusted_keys,
            provenance_trust_policy_epoch,
            provenance_keys,
            MachineBootProfile::M1 {
                topology,
                normal_kernel_bootstrap: kernel_bootstrap[1],
            },
            bootstrap_catalog,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn new_with_profile(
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
        provenance_trust_policy_epoch: u64,
        provenance_keys: &'keys [TrustedProvenanceKey],
        boot_profile: MachineBootProfile<'roots>,
        bootstrap_catalog: CatalogBinding,
    ) -> Option<Self> {
        let boot_profile_digest = match boot_profile {
            MachineBootProfile::SingleKernel(roots) => roots.policy_digest(),
            MachineBootProfile::M1 { topology, .. } => topology.policy_digest(),
        };
        if machine_policy_epoch == 0
            || !boot_resource.is_well_formed()
            || digest_is_zero(&block_resource_digest)
            || candidate_attempt_ceiling == 0
            || !valid_logical_block_size(logical_block_bytes)
            || trusted_keys.is_empty()
            || trusted_keys.len() > MAX_TRUSTED_BOOT_KEYS
            || boot_profile_digest == [0; 32]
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
        let (slot_offset, minimum_content, maximum_content) = match boot_profile {
            MachineBootProfile::SingleKernel(_) => (
                BOOT_SLOT_BUNDLE_OFFSET,
                u64::from(logical_block_bytes),
                MAX_BOOT_BUNDLE_BYTES as u64,
            ),
            MachineBootProfile::M1 { .. } => (
                M1_BOOT_SOURCE_SLOT_OFFSET,
                M1_BOOT_SOURCE_HEADER_BLOCK_BYTES as u64,
                MAX_M1_BOOT_SOURCE_BYTES,
            ),
        };
        let minimum_slot_bytes = match slot_offset.checked_add(minimum_content) {
            Some(bytes) => bytes,
            None => return None,
        };
        let maximum_slot_bytes = match slot_offset.checked_add(maximum_content) {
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
        let provenance_policy = ProvenanceTrustPolicy::check(
            provenance_trust_policy_epoch,
            provenance_keys,
            trusted_keys,
        )
        .ok()?;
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
            provenance_policy,
            boot_profile,
            bootstrap_catalog,
        })
    }

    /// Recheck generated digest and every Ed25519 public key before the target policy exists.
    pub fn validate(self) -> Result<(), MachineGenerationManifestError> {
        if canonical_platform_resource_digest(self.boot_resource) != self.block_resource_digest {
            return Err(MachineGenerationManifestError::ResourceDigestMismatch);
        }
        TrustedBootRoster::new(self.machine_policy_epoch, self.trusted_keys)
            .and_then(TrustedBootRoster::validate_verifying_keys)
            .map_err(|_| MachineGenerationManifestError::InvalidTrustRoster)?;
        ProvenanceTrustPolicy::check(
            self.provenance_policy.epoch(),
            self.provenance_policy.keys(),
            self.trusted_keys,
        )
        .map_err(|_| MachineGenerationManifestError::InvalidProvenancePolicy)?;
        Ok(())
    }

    pub const fn machine_policy_epoch(self) -> u64 {
        self.machine_policy_epoch
    }

    /// The sole provenance policy selected by this machine generation.
    pub const fn provenance_policy(self) -> ProvenanceTrustPolicy<'keys> {
        self.provenance_policy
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

    /// Single-kernel placement only. A M1 value cannot be interpreted as the old generation.
    pub const fn kernel_bootstrap_profile(self) -> Option<KernelBootstrapPlacementProfile> {
        match self.boot_profile {
            MachineBootProfile::SingleKernel(_) => Some(self.kernel_bootstrap_profile),
            MachineBootProfile::M1 { .. } => None,
        }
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

    /// The old unified root-set contract is absent for M1; callers must reject the wrong format.
    pub const fn boot_service_set_policy(self) -> Option<BootServiceSetPolicyProfile<'roots>> {
        match self.boot_profile {
            MachineBootProfile::SingleKernel(roots) => Some(roots),
            MachineBootProfile::M1 { .. } => None,
        }
    }

    pub const fn m1_boot_topology(self) -> Option<M1BootTopologyPolicyProfile<'roots>> {
        match self.boot_profile {
            MachineBootProfile::SingleKernel(_) => None,
            MachineBootProfile::M1 { topology, .. } => Some(topology),
        }
    }

    /// SYSTEM then normal, from the same machine input as the topology approval.
    pub const fn m1_kernel_bootstrap_profiles(
        self,
    ) -> Option<[KernelBootstrapPlacementProfile; 2]> {
        match self.boot_profile {
            MachineBootProfile::SingleKernel(_) => None,
            MachineBootProfile::M1 {
                normal_kernel_bootstrap,
                ..
            } => Some([self.kernel_bootstrap_profile, normal_kernel_bootstrap]),
        }
    }

    pub const fn bootstrap_catalog_binding(self) -> CatalogBinding {
        self.bootstrap_catalog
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
            self.provenance_policy,
            self.boot_profile,
            self.bootstrap_catalog,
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
    provenance_policy: ProvenanceTrustPolicy<'_>,
    boot_profile: MachineBootProfile<'_>,
    bootstrap_catalog: CatalogBinding,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    match boot_profile {
        MachineBootProfile::SingleKernel(_) => {
            hasher.update(BOOT_MACHINE_POLICY_DIGEST_DOMAIN);
        }
        MachineBootProfile::M1 { .. } => {
            hasher.update(M1_BOOT_MACHINE_POLICY_DIGEST_DOMAIN);
            hasher.update(&[2]);
        }
    }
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
    if let MachineBootProfile::M1 {
        normal_kernel_bootstrap,
        ..
    } = boot_profile
    {
        for window in normal_kernel_bootstrap.windows() {
            hasher.update(&window.start().to_le_bytes());
            hasher.update(&window.end().to_le_bytes());
        }
    }
    hasher.update(&kernel_device_aperture.start().to_le_bytes());
    hasher.update(&kernel_device_aperture.end().to_le_bytes());
    hasher.update(&candidate_attempt_ceiling.to_le_bytes());
    hasher.update(&(trusted_keys.len() as u32).to_le_bytes());
    for key in trusted_keys {
        hasher.update(&key.key_id());
        hasher.update(&key.public_key());
    }
    let mut provenance_bytes = [0; 16 + MAX_TRUSTED_PROVENANCE_KEYS * 64];
    let provenance_len = provenance_policy
        .write_preimage_component(&mut provenance_bytes)
        .expect("private checked provenance input fits its bounded preimage");
    hasher.update(&provenance_bytes[..provenance_len]);
    match boot_profile {
        MachineBootProfile::SingleKernel(roots) => {
            hasher.update(&roots.policy_digest());
        }
        MachineBootProfile::M1 { topology, .. } => {
            hasher.update(&topology.policy_digest());
        }
    }
    hasher.update(&bootstrap_catalog.to_bytes());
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
    use crate::build_provenance::TrustedProvenanceKey;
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

    fn provenance_keys() -> [TrustedProvenanceKey; 1] {
        let signing_key = SigningKey::from_bytes(&[0x53; 32]);
        [TrustedProvenanceKey::from_public_key(signing_key.verifying_key().to_bytes()).unwrap()]
    }

    fn catalog_binding() -> CatalogBinding {
        CatalogBinding::new([0x31; 32], [0x32; 32], 146, [0x33; 32]).unwrap()
    }

    fn manifest_with<'a>(
        keys: &'a [TrustedBootKey],
        provenance_trust_policy_epoch: u64,
        provenance_keys: &'a [TrustedProvenanceKey],
    ) -> Option<MachineGenerationManifest<'a, 'a>> {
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
            provenance_trust_policy_epoch,
            provenance_keys,
            boot_service_set_policy(),
            catalog_binding(),
        )
    }

    fn manifest<'a>(
        keys: &'a [TrustedBootKey],
        provenance_keys: &'a [TrustedProvenanceKey],
    ) -> MachineGenerationManifest<'a, 'a> {
        manifest_with(keys, 1, provenance_keys).unwrap()
    }

    fn provenance_key(seed: u8) -> TrustedProvenanceKey {
        let signing_key = SigningKey::from_bytes(&[seed; 32]);
        TrustedProvenanceKey::from_public_key(signing_key.verifying_key().to_bytes()).unwrap()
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
        let valid = provenance_key(11);
        let empty: [TrustedProvenanceKey; 0] = [];
        assert!(manifest_with(&boot, 0, &[valid]).is_none());
        assert!(manifest_with(&boot, 1, &empty).is_none());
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
        assert!(manifest_with(&boot, 1, &nine).is_none());

        let duplicate = [valid, valid];
        assert!(manifest_with(&boot, 1, &duplicate).is_none());
        let first = provenance_key(11);
        let second = provenance_key(12);
        let unsorted = if first.key_id() < second.key_id() {
            [second, first]
        } else {
            [first, second]
        };
        assert!(manifest_with(&boot, 1, &unsorted).is_none());

        let invalid_public = [0u8; 32];
        assert!(TrustedProvenanceKey::from_public_key(invalid_public).is_none());
        let invalid_public = [
            2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0,
        ];
        let invalid = TrustedProvenanceKey::from_public_key(invalid_public).unwrap();
        assert!(manifest_with(&boot, 1, &[invalid]).is_none());
    }

    #[test]
    fn provenance_policy_rejects_boot_role_collisions() {
        let provenance = provenance_key(11);
        let same_public_boot = [TrustedBootKey::new([9; 32], provenance.public_key()).unwrap()];
        assert!(manifest_with(&same_public_boot, 1, &[provenance]).is_none());
        let same_id_boot = [TrustedBootKey::new(provenance.key_id(), RFC8032_PUBLIC_KEY).unwrap()];
        assert!(manifest_with(&same_id_boot, 1, &[provenance]).is_none());
    }

    #[test]
    fn provenance_policy_preimage_and_machine_digest_are_complete_and_sensitive() {
        let boot = keys();
        let provenance_keys = provenance_keys();
        let canonical = manifest(&boot, &provenance_keys);
        let policy = canonical.provenance_policy();
        assert_eq!(policy.epoch(), 1);
        assert_eq!(policy.keys(), provenance_keys.as_slice());
        let mut expected_component = [0u8; 80];
        expected_component[..8].copy_from_slice(&1u64.to_le_bytes());
        expected_component[8..12].copy_from_slice(&1u32.to_le_bytes());
        expected_component[16..48].copy_from_slice(&policy.keys()[0].key_id());
        expected_component[48..80].copy_from_slice(&policy.keys()[0].public_key());
        let mut short = [0xa5; 79];
        assert_eq!(
            policy.write_preimage_component(&mut short),
            Err(ProvenancePolicyError::OutputTooSmall)
        );
        assert!(short.iter().all(|byte| *byte == 0xa5));
        let mut component = [0xa5; 87];
        assert_eq!(policy.write_preimage_component(&mut component), Ok(80));
        assert_eq!(&component[..80], expected_component.as_slice());
        assert!(component[80..].iter().all(|byte| *byte == 0xa5));
        assert_eq!(&expected_component[12..16], &[0, 0, 0, 0]);
        let maximum_keys = sorted_provenance_keys();
        let maximum_manifest = manifest_with(&boot, 1, &maximum_keys).unwrap();
        let mut maximum = [0xa5; 535];
        assert_eq!(
            maximum_manifest
                .provenance_policy()
                .write_preimage_component(&mut maximum),
            Ok(528)
        );
        assert!(maximum[528..].iter().all(|byte| *byte == 0xa5));
        assert_eq!(&maximum[8..12], &8u32.to_le_bytes());
        for (index, key) in maximum_keys.iter().enumerate() {
            let start = 16 + index * 64;
            assert_eq!(&maximum[start..start + 32], &key.key_id());
            assert_eq!(&maximum[start + 32..start + 64], &key.public_key());
        }

        let changed_epoch_keys = provenance_keys;
        let changed_epoch = manifest_with(&boot, 2, &changed_epoch_keys).unwrap();
        assert_ne!(canonical.policy_digest(), changed_epoch.policy_digest());
        let changed_public = [provenance_key(19)];
        let changed_roster = manifest_with(&boot, 1, &changed_public).unwrap();
        assert_ne!(canonical.policy_digest(), changed_roster.policy_digest());

        let mut preimage = [0u8; 4096];
        let mut cursor = 0usize;
        let mut push = |bytes: &[u8]| {
            let end = cursor + bytes.len();
            preimage[cursor..end].copy_from_slice(bytes);
            cursor = end;
        };
        push(BOOT_MACHINE_POLICY_DIGEST_DOMAIN);
        push(&canonical.machine_policy_epoch().to_le_bytes());
        push(&canonical.block_resource_digest());
        push(&canonical.logical_block_bytes().to_le_bytes());
        for range in canonical
            .control_pages()
            .into_iter()
            .chain(canonical.slots())
        {
            push(&range.start_lba().to_le_bytes());
            push(&range.block_count().to_le_bytes());
        }
        for window in canonical
            .kernel_bootstrap_profile()
            .expect("single-kernel test manifest")
            .windows()
        {
            push(&window.start().to_le_bytes());
            push(&window.end().to_le_bytes());
        }
        push(&canonical.kernel_device_aperture().start().to_le_bytes());
        push(&canonical.kernel_device_aperture().end().to_le_bytes());
        push(&canonical.candidate_attempt_ceiling().to_le_bytes());
        push(&(canonical.trusted_keys().len() as u32).to_le_bytes());
        for key in canonical.trusted_keys() {
            push(&key.key_id());
            push(&key.public_key());
        }
        // Independently assemble the v5 provenance component; this digest check must not
        // merely hash bytes emitted by write_preimage_component above.
        let mut provenance_component = [0u8; 80];
        provenance_component[..8].copy_from_slice(&policy.epoch().to_le_bytes());
        provenance_component[8..12].copy_from_slice(&(policy.keys().len() as u32).to_le_bytes());
        for (index, key) in policy.keys().iter().enumerate() {
            let start = 16 + index * 64;
            provenance_component[start..start + 32].copy_from_slice(&key.key_id());
            provenance_component[start + 32..start + 64].copy_from_slice(&key.public_key());
        }
        push(&provenance_component);
        push(
            &canonical
                .boot_service_set_policy()
                .expect("single-kernel test manifest")
                .policy_digest(),
        );
        push(&canonical.bootstrap_catalog_binding().to_bytes());
        let digest = blake3::hash(&preimage[..cursor]);
        assert_eq!(canonical.policy_digest(), *digest.as_bytes());
    }

    #[test]
    fn policy_digest_binds_each_bootstrap_catalog_binding_component() {
        let boot = keys();
        let provenance_keys = provenance_keys();
        let canonical = manifest(&boot, &provenance_keys);
        assert_eq!(canonical.bootstrap_catalog_binding(), catalog_binding());
        let changed_store = CatalogBinding::new([0x34; 32], [0x32; 32], 146, [0x33; 32]).unwrap();
        let changed_object = CatalogBinding::new([0x31; 32], [0x35; 32], 146, [0x33; 32]).unwrap();
        let changed_length = CatalogBinding::new([0x31; 32], [0x32; 32], 145, [0x33; 32]).unwrap();
        let changed_commitment =
            CatalogBinding::new([0x31; 32], [0x32; 32], 146, [0x36; 32]).unwrap();
        for changed in [
            changed_store,
            changed_object,
            changed_length,
            changed_commitment,
        ] {
            let altered = MachineGenerationManifest {
                bootstrap_catalog: changed,
                ..canonical
            };
            assert_ne!(canonical.policy_digest(), altered.policy_digest());
        }
    }

    #[test]
    fn generic_manifest_keeps_catalog_encoding_checked_without_c4_shape() {
        let boot = keys();
        let provenance_keys = provenance_keys();
        let canonical = manifest(&boot, &provenance_keys);
        assert_eq!(
            canonical
                .boot_service_set_policy()
                .expect("single-kernel test manifest")
                .roots()
                .len(),
            2
        );
        assert!(canonical
            .boot_service_set_policy()
            .expect("single-kernel test manifest")
            .runtime_memory()
            .is_none());
        assert_eq!(canonical.validate(), Ok(()));

        let encoded = canonical.bootstrap_catalog_binding().to_bytes();
        assert_eq!(
            encoded.len(),
            crate::bootstrap_catalog::CATALOG_BINDING_BYTES
        );
        assert_eq!(CatalogBinding::from_bytes(&encoded), Ok(catalog_binding()));
        assert!(CatalogBinding::from_bytes(&encoded[..encoded.len() - 1]).is_err());
    }

    #[test]
    fn canonical_manifest_validates_resource_and_roster() {
        let keys = keys();
        let provenance_keys = provenance_keys();
        assert_eq!(manifest(&keys, &provenance_keys).validate(), Ok(()));
        assert_eq!(
            manifest(&keys, &provenance_keys).normal_block_namespace_start_lba(),
            10_240
        );
    }

    #[test]
    fn policy_digest_binds_kernel_bootstrap_windows() {
        let keys = keys();
        let provenance_keys = provenance_keys();
        let canonical = manifest(&keys, &provenance_keys);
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
            1,
            &provenance_keys,
            boot_service_set_policy(),
            catalog_binding(),
        )
        .unwrap();
        assert_ne!(canonical.policy_digest(), shifted.policy_digest());
    }

    #[test]
    fn policy_digest_binds_device_aperture_and_reserves_its_root_branch() {
        let keys = keys();
        let provenance_keys = provenance_keys();
        let canonical = manifest(&keys, &provenance_keys);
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
            1,
            &provenance_keys,
            boot_service_set_policy(),
            catalog_binding(),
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
            1,
            &provenance_keys,
            boot_service_set_policy(),
            catalog_binding(),
        )
        .is_none());
    }

    #[test]
    fn policy_digest_binds_the_complete_boot_service_set_profile() {
        let keys = keys();
        let provenance_keys = provenance_keys();
        let canonical = manifest(&keys, &provenance_keys);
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
            1,
            &provenance_keys,
            altered,
            catalog_binding(),
        )
        .unwrap();
        assert_ne!(canonical.policy_digest(), shifted.policy_digest());
    }

    #[test]
    fn generated_resource_digest_drift_fails_closed() {
        let keys = keys();
        let provenance_keys = provenance_keys();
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
            1,
            &provenance_keys,
            boot_service_set_policy(),
            catalog_binding(),
        )
        .unwrap();
        assert_eq!(
            bad.validate(),
            Err(MachineGenerationManifestError::ResourceDigestMismatch)
        );
    }

    #[test]
    fn static_policy_shape_rejects_overlap_and_ambiguous_trust_roster() {
        let keys = keys();
        let provenance_keys = provenance_keys();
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
            1,
            &provenance_keys,
            boot_service_set_policy(),
            catalog_binding(),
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
            1,
            &provenance_keys,
            boot_service_set_policy(),
            catalog_binding(),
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
            1,
            &provenance_keys,
            boot_service_set_policy(),
            catalog_binding(),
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
            1,
            &provenance_keys,
            boot_service_set_policy(),
            catalog_binding(),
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
