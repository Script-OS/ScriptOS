//! D123 protected boot-store policy and authority core.
//!
//! This module does not discover hardware and never parses DTB.  D121 produces one immutable
//! resource inventory; [`BootMachinePolicy`] only selects and bounds an exact block-resource fact
//! from that inventory.  Disk bytes cannot construct or widen this policy.

#![allow(dead_code)]

use crate::boot_block::{
    BootBlockCompletion, BootBlockPoll, BootBlockRequestKind, BootBlockResourceFact,
};
use crate::boot_reservation::{
    prepare_source, BootSourceApertureBacking, BootSourceReservation, PreparedBootSourceClose,
};
use crate::device::{
    commit_bootstrap_retired, preflight_bootstrap_retired, BootstrapQuiescedReceipt,
    PreparedBootstrapRetired, ProtectedBootBlockAdapter,
};
use shared::boot_bundle::{
    BootBundleAuthenticityReceipt, BootBundleSourceLeaseReceipt, BootBundleSourceReleaseReceipt,
    BootBundleSourceRollbackReceipt, MAX_BOOT_BUNDLE_BYTES,
};
use shared::boot_control::{
    BootControlPage, BootControlState, BootSlotIdentity, InFlightSource, InFlightState,
    BOOT_CONTROL_RECORD_BYTES,
};
#[cfg(test)]
use shared::boot_kernel::KernelBootstrapPlacementWindow;
use shared::boot_kernel::{KernelBootstrapPlacementProfile, KernelDeviceApertureProfile};
use shared::boot_slot::{
    authenticate_boot_slot_header, verify_boot_slot_payload, BootSlotHeader, TrustedBootKey,
    TrustedBootRoster, BOOT_SLOT_BUNDLE_OFFSET, BOOT_SLOT_HEADER_BLOCK_BYTES,
};
#[cfg(test)]
use shared::build_provenance::TrustedProvenanceKey;
use shared::m1_boot_source::{
    M1BootSourcePolicy, M1_BOOT_SOURCE_HEADER_BLOCK_BYTES, M1_BOOT_SOURCE_SLOT_OFFSET,
    MAX_M1_BOOT_SOURCE_BYTES,
};
use shared::machine_generation::{
    MachineBootRange as BootBlockRange, MachineGenerationManifest, MachineGenerationManifestError,
};

#[path = "boot_store/m1.rs"]
pub(crate) mod m1;

/// The same admitted machine input selects one hard wire contract before protected I/O.
/// These are immutable manifest facts; disk bytes cannot select a branch or a placement.
#[derive(Clone, Copy, Debug)]
enum BootStoreSourceProfile {
    SingleKernel(KernelBootstrapPlacementProfile),
    M1 {
        topology_digest: [u8; 32],
        system_workspace_id: u64,
        normal_workspace_id: u64,
        kernel_placements: [KernelBootstrapPlacementProfile; 2],
        kernel_approvals: [m1::M1KernelApproval; 2],
    },
}

const BOOT_CONTROL_COMMIT_DIGEST_DOMAIN: &[u8] = b"SOS.boot-control-commit.v1\0";
const MIN_LOGICAL_BLOCK_BYTES: u32 = 512;
const MAX_LOGICAL_BLOCK_BYTES: u32 = 4096;
const CONTROL_PAGE_BYTES: u64 = 4096;
const _: () =
    assert!(shared::m1_boot_control::M1_BOOT_CONTROL_RECORD_BYTES == BOOT_CONTROL_RECORD_BYTES);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootStoreError {
    InvalidPolicy,
    InvalidTrustRoster,
    WrongResource,
    WrongLogicalBlockSize,
    DeviceRangeOverflow,
    ProtectedRangeOverlap,
    InvalidControlState,
    CounterOverflow,
    InvalidPhysicalSlot,
    SlotAuthenticationFailed,
    SlotIdentityMismatch,
    SlotIdentityAlias,
    NoBootableSlot,
    StaleTransition,
    InvalidSourceSeal,
    SourceBusy,
    ConflictingSourceClosure,
    SourceReclaimFailed,
    BootIoFailed,
}

/// Immutable machine-generation policy.  The resource digest and ranges are build/provisioning
/// inputs; they never come from the protected disk itself.
#[derive(Clone, Copy, Debug)]
pub struct BootMachinePolicy<'keys> {
    machine_policy_epoch: u64,
    block_resource_digest: [u8; 32],
    logical_block_bytes: u32,
    control_pages: [BootBlockRange; 2],
    slots: [BootBlockRange; 2],
    source_profile: BootStoreSourceProfile,
    kernel_device_aperture: KernelDeviceApertureProfile,
    candidate_attempt_ceiling: u32,
    trusted_keys: &'keys [TrustedBootKey],
    policy_digest: [u8; 32],
}

impl<'keys> BootMachinePolicy<'keys> {
    fn from_validated_manifest<'roots>(
        manifest: MachineGenerationManifest<'keys, 'roots>,
    ) -> Result<Self, BootStoreError> {
        let source_profile = if let Some(topology) = manifest.m1_boot_topology() {
            if !cfg!(feature = "c4-memory-import") {
                return Err(BootStoreError::InvalidPolicy);
            }
            BootStoreSourceProfile::M1 {
                topology_digest: topology.policy_digest(),
                system_workspace_id: topology.system().roots().roots()[0].system_workspace_id,
                normal_workspace_id: topology.normal().roots().roots()[0].system_workspace_id,
                kernel_placements: manifest
                    .m1_kernel_bootstrap_profiles()
                    .ok_or(BootStoreError::InvalidPolicy)?,
                kernel_approvals: [
                    m1::M1KernelApproval::from_workspace(topology.system()),
                    m1::M1KernelApproval::from_workspace(topology.normal()),
                ],
            }
        } else {
            let roots = manifest
                .boot_service_set_policy()
                .ok_or(BootStoreError::InvalidPolicy)?;
            // The original workspace owner binds the complete runtime journal before Frozen.
            // Reject a binary compiled without the matching import/journal contract.
            if roots.runtime_memory().is_some() && !cfg!(feature = "c4-memory-import") {
                return Err(BootStoreError::InvalidPolicy);
            }
            BootStoreSourceProfile::SingleKernel(
                manifest
                    .kernel_bootstrap_profile()
                    .ok_or(BootStoreError::InvalidPolicy)?,
            )
        };
        let machine_policy_epoch = manifest.machine_policy_epoch();
        let block_resource_digest = manifest.block_resource_digest();
        let logical_block_bytes = manifest.logical_block_bytes();
        let control_pages = manifest.control_pages();
        let slots = manifest.slots();
        let kernel_device_aperture = manifest.kernel_device_aperture();
        let candidate_attempt_ceiling = manifest.candidate_attempt_ceiling();
        let trusted_keys = manifest.trusted_keys();
        let policy_digest = manifest.policy_digest();
        if machine_policy_epoch == 0
            || digest_is_zero(&block_resource_digest)
            || candidate_attempt_ceiling == 0
            || !valid_logical_block_size(logical_block_bytes)
        {
            return Err(BootStoreError::InvalidPolicy);
        }
        TrustedBootRoster::new(machine_policy_epoch, trusted_keys)
            .map_err(|_| BootStoreError::InvalidTrustRoster)?;
        for range in control_pages {
            if range.bytes(logical_block_bytes) != Some(CONTROL_PAGE_BYTES) {
                return Err(BootStoreError::InvalidPolicy);
            }
        }
        let slot_bytes_a = slots[0]
            .bytes(logical_block_bytes)
            .ok_or(BootStoreError::InvalidPolicy)?;
        let slot_bytes_b = slots[1]
            .bytes(logical_block_bytes)
            .ok_or(BootStoreError::InvalidPolicy)?;
        let m1 = matches!(source_profile, BootStoreSourceProfile::M1 { .. });
        let minimum_payload_bytes = if m1 {
            M1_BOOT_SOURCE_HEADER_BLOCK_BYTES as u64
        } else {
            u64::from(logical_block_bytes)
        };
        let maximum_payload_bytes = if m1 {
            MAX_M1_BOOT_SOURCE_BYTES
        } else {
            MAX_BOOT_BUNDLE_BYTES as u64
        };
        let payload_offset = if m1 {
            M1_BOOT_SOURCE_SLOT_OFFSET
        } else {
            BOOT_SLOT_BUNDLE_OFFSET
        };
        let minimum_slot_bytes = payload_offset
            .checked_add(minimum_payload_bytes)
            .ok_or(BootStoreError::InvalidPolicy)?;
        let maximum_slot_bytes = payload_offset
            .checked_add(maximum_payload_bytes)
            .ok_or(BootStoreError::InvalidPolicy)?;
        if slot_bytes_a != slot_bytes_b
            || slot_bytes_a < minimum_slot_bytes
            || slot_bytes_a > maximum_slot_bytes
        {
            return Err(BootStoreError::InvalidPolicy);
        }
        let protected = [control_pages[0], control_pages[1], slots[0], slots[1]];
        for left in 0..protected.len() {
            for right in left + 1..protected.len() {
                if ranges_overlap(protected[left], protected[right]) {
                    return Err(BootStoreError::ProtectedRangeOverlap);
                }
            }
        }
        Ok(Self {
            machine_policy_epoch,
            block_resource_digest,
            logical_block_bytes,
            control_pages,
            slots,
            source_profile,
            kernel_device_aperture,
            candidate_attempt_ceiling,
            trusted_keys,
            policy_digest,
        })
    }

    /// Validate the single-kernel D125 input before policy exists.
    pub(crate) fn from_manifest<'roots>(
        manifest: MachineGenerationManifest<'keys, 'roots>,
    ) -> Result<Self, BootStoreError> {
        if manifest.m1_boot_topology().is_some() {
            return Err(BootStoreError::InvalidPolicy);
        }
        Self::validate_manifest(manifest)
    }

    /// M1 is selected from the complete machine input, never by probing a disk header.
    pub(crate) fn from_m1_manifest<'roots>(
        manifest: MachineGenerationManifest<'keys, 'roots>,
    ) -> Result<Self, BootStoreError> {
        if manifest.m1_boot_topology().is_none() {
            return Err(BootStoreError::InvalidPolicy);
        }
        Self::validate_manifest(manifest)
    }

    fn validate_manifest<'roots>(
        manifest: MachineGenerationManifest<'keys, 'roots>,
    ) -> Result<Self, BootStoreError> {
        manifest.validate().map_err(|error| match error {
            MachineGenerationManifestError::ResourceDigestMismatch => BootStoreError::InvalidPolicy,
            MachineGenerationManifestError::InvalidTrustRoster
            | MachineGenerationManifestError::InvalidProvenancePolicy => {
                BootStoreError::InvalidTrustRoster
            }
        })?;
        Self::from_validated_manifest(manifest)
    }

    pub const fn machine_policy_epoch(self) -> u64 {
        self.machine_policy_epoch
    }

    pub const fn block_resource_digest(self) -> [u8; 32] {
        self.block_resource_digest
    }

    pub const fn logical_block_bytes(self) -> u32 {
        self.logical_block_bytes
    }

    pub const fn control_page(self, index: usize) -> Option<BootBlockRange> {
        if index < self.control_pages.len() {
            Some(self.control_pages[index])
        } else {
            None
        }
    }

    pub const fn slot(self, index: usize) -> Option<BootBlockRange> {
        if index < self.slots.len() {
            Some(self.slots[index])
        } else {
            None
        }
    }

    pub const fn slot_bytes(self) -> u64 {
        self.slots[0].block_count() * self.logical_block_bytes as u64
    }

    pub const fn candidate_attempt_ceiling(self) -> u32 {
        self.candidate_attempt_ceiling
    }

    pub const fn kernel_bootstrap_profile(self) -> Option<KernelBootstrapPlacementProfile> {
        match self.source_profile {
            BootStoreSourceProfile::SingleKernel(profile) => Some(profile),
            BootStoreSourceProfile::M1 { .. } => None,
        }
    }

    pub const fn is_m1(self) -> bool {
        matches!(self.source_profile, BootStoreSourceProfile::M1 { .. })
    }

    pub const fn m1_kernel_bootstrap_profile(
        self,
        system: bool,
    ) -> Option<KernelBootstrapPlacementProfile> {
        match self.source_profile {
            BootStoreSourceProfile::M1 {
                kernel_placements, ..
            } => Some(kernel_placements[if system { 0 } else { 1 }]),
            BootStoreSourceProfile::SingleKernel(_) => None,
        }
    }

    pub fn m1_source_policy(self, generation_sequence: u64) -> Option<M1BootSourcePolicy> {
        let BootStoreSourceProfile::M1 {
            topology_digest,
            system_workspace_id,
            normal_workspace_id,
            ..
        } = self.source_profile
        else {
            return None;
        };
        if generation_sequence == 0 {
            return None;
        }
        Some(M1BootSourcePolicy {
            generation_sequence,
            topology_policy_digest: topology_digest,
            system_workspace_id,
            normal_workspace_id,
            protected_slot_bytes: self.slot_bytes(),
        })
    }

    pub(crate) fn m1_kernel_approval(self, system: bool) -> Option<m1::M1KernelApproval> {
        match self.source_profile {
            BootStoreSourceProfile::M1 {
                kernel_approvals, ..
            } => Some(kernel_approvals[if system { 0 } else { 1 }]),
            BootStoreSourceProfile::SingleKernel(_) => None,
        }
    }

    pub const fn kernel_device_aperture(self) -> KernelDeviceApertureProfile {
        self.kernel_device_aperture
    }

    pub const fn policy_digest(self) -> [u8; 32] {
        self.policy_digest
    }

    pub fn trusted_roster(self) -> TrustedBootRoster<'keys> {
        TrustedBootRoster::new(self.machine_policy_epoch, self.trusted_keys)
            .expect("BootMachinePolicy constructor validated its immutable roster")
    }

    /// Bind the policy to the exact D121/device-config fact before any protected I/O.
    pub fn admit_device(
        self,
        resource: BootBlockResourceFact,
    ) -> Result<AdmittedBootMachinePolicy<'keys>, BootStoreError> {
        if resource.resource_digest() != self.block_resource_digest {
            return Err(BootStoreError::WrongResource);
        }
        if resource.logical_block_bytes() != self.logical_block_bytes {
            return Err(BootStoreError::WrongLogicalBlockSize);
        }
        for range in [
            self.control_pages[0],
            self.control_pages[1],
            self.slots[0],
            self.slots[1],
        ] {
            if range.end_lba() > resource.capacity_blocks() {
                return Err(BootStoreError::DeviceRangeOverflow);
            }
        }
        Ok(AdmittedBootMachinePolicy {
            policy: self,
            resource,
        })
    }
}

/// Proof that policy/device identity, block geometry and all protected ranges were checked before
/// I/O.  It is HiveBase-private and not a capability transferable to SoS/VU.
#[derive(Clone, Copy, Debug)]
pub struct AdmittedBootMachinePolicy<'keys> {
    policy: BootMachinePolicy<'keys>,
    resource: BootBlockResourceFact,
}

impl<'keys> AdmittedBootMachinePolicy<'keys> {
    pub const fn policy(self) -> BootMachinePolicy<'keys> {
        self.policy
    }

    pub const fn resource(self) -> BootBlockResourceFact {
        self.resource
    }
}

/// A canonical header authenticated against the machine roster and bound to the exact next
/// boot-attempt. It authorizes selection and bounded source reservation, but does not claim that
/// payload bytes match the signed digest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuthenticatedBootSlot {
    identity: BootSlotIdentity,
    header: BootSlotHeader,
    boot_attempt: u64,
    trust_policy_epoch: u64,
    machine_policy_digest: [u8; 32],
    resource: BootBlockResourceFact,
}

impl AuthenticatedBootSlot {
    pub const fn identity(self) -> BootSlotIdentity {
        self.identity
    }

    pub const fn boot_attempt(self) -> u64 {
        self.boot_attempt
    }

    pub const fn bundle_bytes(self) -> u64 {
        self.header.bundle_bytes
    }
}

/// The selected payload has been read after durable InFlight, matched to the authenticated header
/// and parsed as one canonical inner bundle. This is the first stage allowed to mint authenticity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VerifiedBootSlot {
    identity: BootSlotIdentity,
    authenticity: BootBundleAuthenticityReceipt,
    source_reservation_epoch: u64,
}

impl VerifiedBootSlot {
    pub const fn identity(self) -> BootSlotIdentity {
        self.identity
    }

    pub const fn authenticity(self) -> BootBundleAuthenticityReceipt {
        self.authenticity
    }
}

/// One prepared inactive-page write.  The selected receipt remains private until the full page
/// write and durable flush both succeed.
#[derive(Debug)]
#[must_use = "a prepared boot attempt must be durably committed or discarded"]
pub struct PreparedBootAttempt {
    base_page: u8,
    base_record_generation: u64,
    target_page: u8,
    next_state: BootControlState,
    page: [u8; BOOT_CONTROL_RECORD_BYTES],
    selected: AuthenticatedBootSlot,
}

#[derive(Debug)]
#[must_use = "an authorized source allocation must be consumed by boot reservation authority"]
pub(crate) struct AuthorizedBootSourceAllocation {
    visible_bytes: usize,
    maximum_bytes: usize,
}

impl AuthorizedBootSourceAllocation {
    #[cfg(test)]
    pub(crate) const fn for_test(visible_bytes: usize, maximum_bytes: usize) -> Self {
        Self {
            visible_bytes,
            maximum_bytes,
        }
    }

    pub(crate) const fn visible_bytes(&self) -> usize {
        self.visible_bytes
    }

    pub(crate) const fn maximum_bytes(&self) -> usize {
        self.maximum_bytes
    }
}

impl PreparedBootAttempt {
    pub const fn target_page(&self) -> u8 {
        self.target_page
    }

    pub const fn next_state(&self) -> BootControlState {
        self.next_state
    }

    fn authorize_source_allocation(
        &self,
    ) -> Result<AuthorizedBootSourceAllocation, BootStoreError> {
        let visible_bytes = usize::try_from(self.selected.identity.bundle_bytes())
            .map_err(|_| BootStoreError::InvalidSourceSeal)?;
        if visible_bytes == 0 || visible_bytes > MAX_BOOT_BUNDLE_BYTES {
            return Err(BootStoreError::InvalidSourceSeal);
        }
        Ok(AuthorizedBootSourceAllocation {
            visible_bytes,
            maximum_bytes: MAX_BOOT_BUNDLE_BYTES,
        })
    }

    fn control_commit_digest(
        &self,
        admitted: AdmittedBootMachinePolicy<'_>,
    ) -> Result<[u8; 32], BootStoreError> {
        let parsed =
            BootControlPage::parse(&self.page).map_err(|_| BootStoreError::InvalidControlState)?;
        let expected_generation = self
            .base_record_generation
            .checked_add(1)
            .ok_or(BootStoreError::CounterOverflow)?;
        if self.base_page > 1
            || self.target_page != (self.base_page ^ 1)
            || parsed.state() != self.next_state
            || self.next_state.record_generation != expected_generation
            || self.selected.resource != admitted.resource
            || self.selected.machine_policy_digest != admitted.policy.policy_digest
            || self.next_state.machine_policy_digest != admitted.policy.policy_digest
            || self.next_state.machine_policy_epoch != admitted.policy.machine_policy_epoch
            || self.next_state.in_flight.is_none_or(|in_flight| {
                in_flight.boot_attempt != self.selected.boot_attempt
                    || in_flight.identity != self.selected.identity
            })
        {
            return Err(BootStoreError::StaleTransition);
        }
        let identity = self.selected.identity;
        let mut hasher = blake3::Hasher::new();
        hasher.update(BOOT_CONTROL_COMMIT_DIGEST_DOMAIN);
        hasher.update(&admitted.resource.resource_digest());
        hasher.update(&admitted.policy.policy_digest);
        hasher.update(&[self.base_page, self.target_page]);
        hasher.update(&self.base_record_generation.to_le_bytes());
        hasher.update(&self.next_state.record_generation.to_le_bytes());
        hasher.update(&self.selected.boot_attempt.to_le_bytes());
        hasher.update(&self.selected.trust_policy_epoch.to_le_bytes());
        hasher.update(&[identity.physical_slot()]);
        hasher.update(&identity.physical_slot_generation().to_le_bytes());
        hasher.update(&identity.generation_sequence().to_le_bytes());
        hasher.update(&identity.bundle_bytes().to_le_bytes());
        hasher.update(&identity.bundle_digest());
        hasher.update(&self.page);
        Ok(*hasher.finalize().as_bytes())
    }
}

/// The only result that may cross from selection into source sealing.  Construction is impossible
/// before the attempt page's durable flush succeeds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommittedBootAttempt {
    state: BootControlState,
    selected: AuthenticatedBootSlot,
}

impl CommittedBootAttempt {
    pub const fn state(self) -> BootControlState {
        self.state
    }

    pub const fn selected(self) -> AuthenticatedBootSlot {
        self.selected
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BootReadTarget {
    ControlPage(u8),
    SlotHeader(u8),
    SelectedPayload {
        identity: BootSlotIdentity,
        boot_attempt: u64,
        source_reservation_epoch: u64,
        source_offset: u64,
        payload_bytes: u32,
    },
    M1SelectedPayload {
        identity: shared::m1_boot_control::M1SourceIdentity,
        boot_attempt: u64,
        source_reservation_epoch: u64,
        source_offset: u64,
        payload_bytes: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AuthorizedBootRead {
    logical_lba: u64,
    logical_blocks: u32,
    transfer_bytes: u32,
    target: BootReadTarget,
}

impl AuthorizedBootRead {
    pub(crate) const fn logical_lba(&self) -> u64 {
        self.logical_lba
    }

    pub(crate) const fn logical_blocks(&self) -> u32 {
        self.logical_blocks
    }
}

#[derive(Debug)]
#[must_use = "an authorized control-page write must enter the exact D124 request journal"]
pub(crate) struct AuthorizedBootControlWrite<'page> {
    logical_lba: u64,
    logical_blocks: u32,
    page: &'page [u8; BOOT_CONTROL_RECORD_BYTES],
}

impl AuthorizedBootControlWrite<'_> {
    pub(crate) const fn logical_lba(&self) -> u64 {
        self.logical_lba
    }

    pub(crate) const fn page(&self) -> &[u8; BOOT_CONTROL_RECORD_BYTES] {
        self.page
    }

    pub(crate) const fn logical_blocks(&self) -> u32 {
        self.logical_blocks
    }
}

#[derive(Debug)]
#[must_use = "a flush authorization must enter the same D124 request journal after WRITE retire"]
pub(crate) struct AuthorizedBootControlFlush {
    commit_digest: [u8; 32],
    queue_reservation_epoch: u64,
    write_request_id: u64,
}

#[derive(Debug)]
#[must_use = "a control write ticket must be completed and retired before FLUSH"]
struct BootControlWriteTicket {
    request_id: u64,
    queue_reservation_epoch: u64,
    logical_lba: u64,
    logical_blocks: u32,
    commit_digest: [u8; 32],
}

#[derive(Debug)]
#[must_use = "a control flush ticket must be completed and retired before authority commit"]
struct BootControlFlushTicket {
    request_id: u64,
    queue_reservation_epoch: u64,
    write_request_id: u64,
    commit_digest: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BootControlDurabilityReceipt {
    queue_reservation_epoch: u64,
    write_request_id: u64,
    flush_request_id: u64,
    commit_digest: [u8; 32],
}

#[derive(Debug)]
enum BootControlCommitPhase<Committed = CommittedBootAttempt> {
    WritePending(BootControlWriteTicket),
    FlushReady(AuthorizedBootControlFlush),
    FlushPending(BootControlFlushTicket),
    Completed {
        committed: Committed,
        receipt: BootControlDurabilityReceipt,
    },
}

#[derive(Debug)]
#[must_use = "a boot control commit must reach a durability receipt or retain the bootstrap owner"]
pub(crate) struct BootControlCommit {
    prepared: PreparedBootAttempt,
    phase: BootControlCommitPhase,
}

#[derive(Debug)]
#[must_use = "a policy-bound read ticket must be polled and retired before quiesce"]
pub(crate) struct BootReadTicket {
    request_id: u64,
    queue_reservation_epoch: u64,
    plan: AuthorizedBootRead,
}

/// D123 policy projection over the sole D124 request journal. It can read only the two control
/// pages, two canonical slot headers or durably selected payload chunks, and can write only the
/// exact opposite control page followed by the same-queue flush. No arbitrary LBA method exists.
#[must_use = "protected boot I/O must be quiesced before source sealing or driver handoff"]
pub(crate) struct PolicyBoundBootStoreIo<'keys> {
    admitted: AdmittedBootMachinePolicy<'keys>,
    adapter: ProtectedBootBlockAdapter,
    pending_control_commit: Option<[u8; 32]>,
}

impl<'keys> PolicyBoundBootStoreIo<'keys> {
    pub(crate) fn new(
        admitted: AdmittedBootMachinePolicy<'keys>,
        adapter: ProtectedBootBlockAdapter,
    ) -> Result<Self, (BootStoreError, ProtectedBootBlockAdapter)> {
        if adapter.resource_fact() != admitted.resource {
            return Err((BootStoreError::WrongResource, adapter));
        }
        Ok(Self {
            admitted,
            adapter,
            pending_control_commit: None,
        })
    }

    pub(crate) fn begin_control_page_read(
        &mut self,
        page: u8,
    ) -> Result<BootReadTicket, BootStoreError> {
        let range = self
            .admitted
            .policy
            .control_page(page as usize)
            .ok_or(BootStoreError::InvalidControlState)?;
        let plan = fixed_read_plan(
            range,
            self.admitted.policy.logical_block_bytes,
            BootReadTarget::ControlPage(page),
        )?;
        self.begin_read(plan)
    }

    pub(crate) fn reserve_selected_source(
        &self,
        prepared: &PreparedBootAttempt,
    ) -> Result<BootSourceReservation, BootStoreError> {
        if prepared.selected.resource != self.admitted.resource
            || prepared.selected.machine_policy_digest != self.admitted.policy.policy_digest
        {
            return Err(BootStoreError::InvalidSourceSeal);
        }
        prepare_source(prepared.authorize_source_allocation()?)
            .map_err(|_| BootStoreError::SourceReclaimFailed)
    }

    pub(crate) fn begin_slot_header_read(
        &mut self,
        physical_slot: u8,
    ) -> Result<BootReadTicket, BootStoreError> {
        let slot = self
            .admitted
            .policy
            .slot(physical_slot as usize)
            .ok_or(BootStoreError::InvalidPhysicalSlot)?;
        let header_blocks = u64::try_from(BOOT_SLOT_HEADER_BLOCK_BYTES)
            .ok()
            .and_then(|bytes| {
                bytes.checked_div(u64::from(self.admitted.policy.logical_block_bytes))
            })
            .filter(|blocks| *blocks != 0)
            .and_then(|blocks| u32::try_from(blocks).ok())
            .ok_or(BootStoreError::InvalidPolicy)?;
        let plan = AuthorizedBootRead {
            logical_lba: slot.start_lba(),
            logical_blocks: header_blocks,
            transfer_bytes: BOOT_SLOT_HEADER_BLOCK_BYTES as u32,
            target: BootReadTarget::SlotHeader(physical_slot),
        };
        self.begin_read(plan)
    }

    pub(crate) fn begin_selected_payload_read(
        &mut self,
        committed: CommittedBootAttempt,
        source: &BootSourceReservation,
        source_offset: u64,
    ) -> Result<BootReadTicket, BootStoreError> {
        validate_single_kernel_committed(self.admitted, committed)?;
        if !source.is_prepared()
            || source.epoch() == 0
            || u64::try_from(source.visible_bytes()).ok()
                != Some(committed.selected.identity.bundle_bytes())
        {
            return Err(BootStoreError::InvalidSourceSeal);
        }
        let plan = payload_read_plan_with_epoch(
            self.admitted.policy,
            committed.selected,
            source.epoch(),
            source_offset,
        )?;
        self.begin_read(plan)
    }

    fn reserve_m1_selected_source(
        &self,
        prepared: &m1::M1PreparedBootAttempt,
    ) -> Result<BootSourceReservation, BootStoreError> {
        if !self.admitted.policy.is_m1() || !prepared.matches_admitted(self.admitted) {
            return Err(BootStoreError::InvalidSourceSeal);
        }
        prepare_source(prepared.authorize_source_allocation()?)
            .map_err(|_| BootStoreError::SourceReclaimFailed)
    }

    fn begin_m1_selected_payload_read(
        &mut self,
        committed: m1::M1CommittedBootAttempt,
        source: &BootSourceReservation,
        source_offset: u64,
    ) -> Result<BootReadTicket, BootStoreError> {
        validate_m1_committed_for_policy(self.admitted, committed)?;
        if committed.queue_reservation_epoch() != self.adapter.queue_reservation_epoch() {
            return Err(BootStoreError::StaleTransition);
        }
        let identity = committed.selected().identity();
        if !source.is_prepared()
            || source.epoch() == 0
            || u64::try_from(source.visible_bytes()).ok() != Some(identity.source_bytes())
        {
            return Err(BootStoreError::InvalidSourceSeal);
        }
        let plan = m1_payload_read_plan(
            self.admitted.policy,
            committed.selected(),
            source.epoch(),
            source_offset,
        )?;
        self.begin_read(plan)
    }

    fn begin_read(&mut self, plan: AuthorizedBootRead) -> Result<BootReadTicket, BootStoreError> {
        if self.pending_control_commit.is_some() {
            return Err(BootStoreError::BootIoFailed);
        }
        let request_id = self
            .adapter
            .submit_boot_read(&plan)
            .map_err(|_| BootStoreError::BootIoFailed)?;
        Ok(BootReadTicket {
            request_id,
            queue_reservation_epoch: self.adapter.queue_reservation_epoch(),
            plan,
        })
    }

    /// Return false while the sole transport request remains pending. Completion is revalidated
    /// against the policy ticket even though the transport already checked its private journal.
    pub(crate) fn poll_read(&mut self, ticket: &BootReadTicket) -> Result<bool, BootStoreError> {
        match self
            .adapter
            .poll_boot_completion(ticket.request_id)
            .map_err(|_| BootStoreError::BootIoFailed)?
        {
            BootBlockPoll::Pending => Ok(false),
            BootBlockPoll::Completed(completion) => {
                validate_read_completion(ticket, completion)?;
                Ok(true)
            }
        }
    }

    pub(crate) fn finish_fixed_read(
        &mut self,
        ticket: BootReadTicket,
        destination: &mut [u8; BOOT_CONTROL_RECORD_BYTES],
    ) -> Result<(), BootStoreError> {
        if !matches!(
            ticket.plan.target,
            BootReadTarget::ControlPage(_) | BootReadTarget::SlotHeader(_)
        ) || ticket.plan.transfer_bytes as usize != destination.len()
            || !self.poll_read(&ticket)?
        {
            return Err(BootStoreError::BootIoFailed);
        }
        self.adapter
            .copy_boot_read(ticket.request_id, destination)
            .map_err(|_| BootStoreError::BootIoFailed)?;
        let completion = self
            .adapter
            .retire_boot_completion(ticket.request_id)
            .map_err(|_| BootStoreError::BootIoFailed)?;
        validate_read_completion(&ticket, completion)
    }

    /// Copy one complete device transfer through caller-owned 4KiB scratch, then publish only the
    /// signed payload prefix into the exact selected-source reservation. The final disk block may
    /// contain untrusted tail bytes; they never enter the source view.
    pub(crate) fn finish_selected_payload_read(
        &mut self,
        ticket: BootReadTicket,
        committed: CommittedBootAttempt,
        source: &mut BootSourceReservation,
        scratch: &mut [u8; BOOT_CONTROL_RECORD_BYTES],
    ) -> Result<u32, BootStoreError> {
        validate_single_kernel_committed(self.admitted, committed)?;
        let BootReadTarget::SelectedPayload {
            identity,
            boot_attempt,
            source_reservation_epoch,
            source_offset,
            payload_bytes,
        } = ticket.plan.target
        else {
            return Err(BootStoreError::BootIoFailed);
        };
        if !source.is_prepared()
            || identity != committed.selected.identity
            || boot_attempt != committed.selected.boot_attempt
            || source_reservation_epoch != source.epoch()
            || source_reservation_epoch == 0
            || u64::try_from(source.visible_bytes()).ok() != Some(identity.bundle_bytes())
        {
            return Err(BootStoreError::InvalidSourceSeal);
        }
        self.finish_payload_read(ticket, source_offset, payload_bytes, source, scratch)
    }

    fn finish_m1_selected_payload_read(
        &mut self,
        ticket: BootReadTicket,
        committed: m1::M1CommittedBootAttempt,
        source: &mut BootSourceReservation,
        scratch: &mut [u8; BOOT_CONTROL_RECORD_BYTES],
    ) -> Result<u32, BootStoreError> {
        validate_m1_committed_for_policy(self.admitted, committed)?;
        if committed.queue_reservation_epoch() != self.adapter.queue_reservation_epoch() {
            return Err(BootStoreError::StaleTransition);
        }
        let BootReadTarget::M1SelectedPayload {
            identity,
            boot_attempt,
            source_reservation_epoch,
            source_offset,
            payload_bytes,
        } = ticket.plan.target
        else {
            return Err(BootStoreError::BootIoFailed);
        };
        if !source.is_prepared()
            || identity != committed.selected().identity()
            || boot_attempt != committed.selected().boot_attempt()
            || source_reservation_epoch != source.epoch()
            || source_reservation_epoch == 0
            || u64::try_from(source.visible_bytes()).ok() != Some(identity.source_bytes())
        {
            return Err(BootStoreError::InvalidSourceSeal);
        }
        self.finish_payload_read(ticket, source_offset, payload_bytes, source, scratch)
    }

    fn finish_payload_read(
        &mut self,
        ticket: BootReadTicket,
        source_offset: u64,
        payload_bytes: u32,
        source: &mut BootSourceReservation,
        scratch: &mut [u8; BOOT_CONTROL_RECORD_BYTES],
    ) -> Result<u32, BootStoreError> {
        if ticket.plan.transfer_bytes as usize > scratch.len()
            || payload_bytes == 0
            || payload_bytes > ticket.plan.transfer_bytes
            || !self.poll_read(&ticket)?
        {
            return Err(BootStoreError::BootIoFailed);
        }
        let transfer = ticket.plan.transfer_bytes as usize;
        self.adapter
            .copy_boot_read(ticket.request_id, &mut scratch[..transfer])
            .map_err(|_| BootStoreError::BootIoFailed)?;
        let completion = self
            .adapter
            .retire_boot_completion(ticket.request_id)
            .map_err(|_| BootStoreError::BootIoFailed)?;
        validate_read_completion(&ticket, completion)?;
        let start = usize::try_from(source_offset).map_err(|_| BootStoreError::BootIoFailed)?;
        let end = start
            .checked_add(payload_bytes as usize)
            .filter(|end| *end <= source.visible_bytes())
            .ok_or(BootStoreError::BootIoFailed)?;
        source.bytes_mut()[start..end].copy_from_slice(&scratch[..payload_bytes as usize]);
        Ok(payload_bytes)
    }

    fn begin_control_page_write(
        &mut self,
        prepared: &PreparedBootAttempt,
        commit_digest: [u8; 32],
    ) -> Result<BootControlWriteTicket, BootStoreError> {
        if prepared.control_commit_digest(self.admitted)? != commit_digest {
            return Err(BootStoreError::StaleTransition);
        }
        self.begin_checked_control_page_write(prepared.target_page, &prepared.page, commit_digest)
    }

    /// Only the exact control authority may call this after checking its prepared transition.
    /// Both hard formats use this same D124 write/flush owner; no arbitrary LBA is accepted.
    fn begin_checked_control_page_write(
        &mut self,
        target_page: u8,
        page: &[u8; BOOT_CONTROL_RECORD_BYTES],
        commit_digest: [u8; 32],
    ) -> Result<BootControlWriteTicket, BootStoreError> {
        if self.pending_control_commit.is_some() || digest_is_zero(&commit_digest) {
            return Err(BootStoreError::StaleTransition);
        }
        let policy = self.admitted.policy;
        let (epoch, digest) = if policy.is_m1() {
            let state =
                shared::m1_boot_control::M1BootControlPage::parse(page, policy.slot_bytes())
                    .map_err(|_| BootStoreError::InvalidControlState)?
                    .state();
            (state.machine_policy_epoch, state.machine_policy_digest)
        } else {
            let state = BootControlPage::parse(page)
                .map_err(|_| BootStoreError::InvalidControlState)?
                .state();
            (state.machine_policy_epoch, state.machine_policy_digest)
        };
        if epoch != policy.machine_policy_epoch || digest != policy.policy_digest {
            return Err(BootStoreError::StaleTransition);
        }
        let range = self
            .admitted
            .policy
            .control_page(target_page as usize)
            .ok_or(BootStoreError::InvalidControlState)?;
        range
            .bytes(self.admitted.policy.logical_block_bytes)
            .filter(|bytes| *bytes == CONTROL_PAGE_BYTES)
            .ok_or(BootStoreError::InvalidPolicy)?;
        let logical_blocks =
            u32::try_from(range.block_count()).map_err(|_| BootStoreError::InvalidPolicy)?;
        let authorization = AuthorizedBootControlWrite {
            logical_lba: range.start_lba(),
            logical_blocks,
            page,
        };
        let request_id = self
            .adapter
            .submit_boot_control_write(&authorization)
            .map_err(|_| BootStoreError::BootIoFailed)?;
        self.pending_control_commit = Some(commit_digest);
        Ok(BootControlWriteTicket {
            request_id,
            queue_reservation_epoch: self.adapter.queue_reservation_epoch(),
            logical_lba: authorization.logical_lba,
            logical_blocks: authorization.logical_blocks,
            commit_digest,
        })
    }

    fn poll_control_page_write(
        &mut self,
        ticket: &BootControlWriteTicket,
    ) -> Result<bool, BootStoreError> {
        match self
            .adapter
            .poll_boot_completion(ticket.request_id)
            .map_err(|_| BootStoreError::BootIoFailed)?
        {
            BootBlockPoll::Pending => Ok(false),
            BootBlockPoll::Completed(completion) => {
                validate_control_write_completion(ticket, completion)?;
                Ok(true)
            }
        }
    }

    fn finish_control_page_write(
        &mut self,
        ticket: &BootControlWriteTicket,
    ) -> Result<AuthorizedBootControlFlush, BootStoreError> {
        let completion = self
            .adapter
            .retire_boot_completion(ticket.request_id)
            .map_err(|_| BootStoreError::BootIoFailed)?;
        validate_control_write_completion(ticket, completion)?;
        Ok(AuthorizedBootControlFlush {
            commit_digest: ticket.commit_digest,
            queue_reservation_epoch: ticket.queue_reservation_epoch,
            write_request_id: ticket.request_id,
        })
    }

    fn begin_control_flush(
        &mut self,
        authorization: &AuthorizedBootControlFlush,
    ) -> Result<BootControlFlushTicket, BootStoreError> {
        if self.pending_control_commit != Some(authorization.commit_digest)
            || authorization.queue_reservation_epoch != self.adapter.queue_reservation_epoch()
            || authorization.write_request_id == 0
            || digest_is_zero(&authorization.commit_digest)
        {
            return Err(BootStoreError::BootIoFailed);
        }
        let request_id = self
            .adapter
            .submit_boot_control_flush(authorization)
            .map_err(|_| BootStoreError::BootIoFailed)?;
        Ok(BootControlFlushTicket {
            request_id,
            queue_reservation_epoch: authorization.queue_reservation_epoch,
            write_request_id: authorization.write_request_id,
            commit_digest: authorization.commit_digest,
        })
    }

    fn poll_control_flush(
        &mut self,
        ticket: &BootControlFlushTicket,
    ) -> Result<bool, BootStoreError> {
        match self
            .adapter
            .poll_boot_completion(ticket.request_id)
            .map_err(|_| BootStoreError::BootIoFailed)?
        {
            BootBlockPoll::Pending => Ok(false),
            BootBlockPoll::Completed(completion) => {
                validate_control_flush_completion(ticket, completion)?;
                Ok(true)
            }
        }
    }

    fn finish_control_flush(
        &mut self,
        ticket: &BootControlFlushTicket,
    ) -> Result<BootControlDurabilityReceipt, BootStoreError> {
        let completion = self
            .adapter
            .retire_boot_completion(ticket.request_id)
            .map_err(|_| BootStoreError::BootIoFailed)?;
        validate_control_flush_completion(ticket, completion)?;
        Ok(BootControlDurabilityReceipt {
            queue_reservation_epoch: ticket.queue_reservation_epoch,
            write_request_id: ticket.write_request_id,
            flush_request_id: ticket.request_id,
            commit_digest: ticket.commit_digest,
        })
    }

    fn preflight_control_durability(
        &self,
        receipt: BootControlDurabilityReceipt,
    ) -> Result<(), BootStoreError> {
        if self.pending_control_commit != Some(receipt.commit_digest)
            || receipt.queue_reservation_epoch != self.adapter.queue_reservation_epoch()
            || receipt.write_request_id == 0
            || receipt.write_request_id.checked_add(1) != Some(receipt.flush_request_id)
        {
            Err(BootStoreError::BootIoFailed)
        } else {
            Ok(())
        }
    }

    fn commit_control_durability(&mut self, receipt: BootControlDurabilityReceipt) {
        assert_eq!(self.pending_control_commit, Some(receipt.commit_digest));
        assert_eq!(
            receipt.queue_reservation_epoch,
            self.adapter.queue_reservation_epoch()
        );
        self.pending_control_commit = None;
    }

    fn matches_completed_durability(&self, receipt: BootControlDurabilityReceipt) -> bool {
        self.pending_control_commit.is_none()
            && receipt.queue_reservation_epoch == self.adapter.queue_reservation_epoch()
            && receipt.write_request_id != 0
            && receipt.write_request_id.checked_add(1) == Some(receipt.flush_request_id)
    }

    fn matches_admitted(&self, admitted: AdmittedBootMachinePolicy<'_>) -> bool {
        self.admitted.resource == admitted.resource
            && self.admitted.policy.policy_digest == admitted.policy.policy_digest
    }

    pub(crate) fn begin_quiesce(&mut self) -> Result<(), BootStoreError> {
        if self.pending_control_commit.is_some() {
            return Err(BootStoreError::BootIoFailed);
        }
        self.adapter
            .begin_quiesce()
            .map_err(|_| BootStoreError::BootIoFailed)
    }

    pub(crate) fn finish_quiesce(&mut self) -> Result<BootstrapQuiescedReceipt, BootStoreError> {
        self.adapter
            .finish_quiesce()
            .map_err(|_| BootStoreError::BootIoFailed)
    }
}

fn fixed_read_plan(
    range: BootBlockRange,
    logical_block_bytes: u32,
    target: BootReadTarget,
) -> Result<AuthorizedBootRead, BootStoreError> {
    let transfer_bytes = range
        .bytes(logical_block_bytes)
        .filter(|bytes| *bytes == CONTROL_PAGE_BYTES)
        .ok_or(BootStoreError::InvalidPolicy)?;
    Ok(AuthorizedBootRead {
        logical_lba: range.start_lba(),
        logical_blocks: u32::try_from(range.block_count())
            .map_err(|_| BootStoreError::InvalidPolicy)?,
        transfer_bytes: transfer_bytes as u32,
        target,
    })
}

#[cfg(test)]
fn payload_read_plan(
    policy: BootMachinePolicy<'_>,
    selected: AuthenticatedBootSlot,
    source_offset: u64,
) -> Result<AuthorizedBootRead, BootStoreError> {
    payload_read_plan_with_epoch(policy, selected, 0, source_offset)
}

fn payload_read_plan_with_epoch(
    policy: BootMachinePolicy<'_>,
    selected: AuthenticatedBootSlot,
    source_reservation_epoch: u64,
    source_offset: u64,
) -> Result<AuthorizedBootRead, BootStoreError> {
    let (logical_lba, logical_blocks, transfer_bytes, payload_bytes) = payload_read_geometry(
        policy,
        selected.identity.physical_slot(),
        BOOT_SLOT_BUNDLE_OFFSET,
        selected.identity.bundle_bytes(),
        source_offset,
    )?;
    Ok(AuthorizedBootRead {
        logical_lba,
        logical_blocks,
        transfer_bytes,
        target: BootReadTarget::SelectedPayload {
            identity: selected.identity,
            boot_attempt: selected.boot_attempt,
            source_reservation_epoch,
            source_offset,
            payload_bytes,
        },
    })
}

fn m1_payload_read_plan(
    policy: BootMachinePolicy<'_>,
    selected: m1::M1AuthenticatedBootSlot,
    source_reservation_epoch: u64,
    source_offset: u64,
) -> Result<AuthorizedBootRead, BootStoreError> {
    let identity = selected.identity();
    let (logical_lba, logical_blocks, transfer_bytes, payload_bytes) = payload_read_geometry(
        policy,
        identity.physical_slot(),
        selected.source_offset(),
        identity.source_bytes(),
        source_offset,
    )?;
    Ok(AuthorizedBootRead {
        logical_lba,
        logical_blocks,
        transfer_bytes,
        target: BootReadTarget::M1SelectedPayload {
            identity,
            boot_attempt: selected.boot_attempt(),
            source_reservation_epoch,
            source_offset,
            payload_bytes,
        },
    })
}

fn payload_read_geometry(
    policy: BootMachinePolicy<'_>,
    physical_slot: u8,
    slot_source_offset: u64,
    source_bytes: u64,
    source_offset: u64,
) -> Result<(u64, u32, u32, u32), BootStoreError> {
    let block_bytes = u64::from(policy.logical_block_bytes);
    if block_bytes == 0 || source_offset >= source_bytes || source_offset % block_bytes != 0 {
        return Err(BootStoreError::InvalidSourceSeal);
    }
    let payload_bytes = core::cmp::min(
        source_bytes - source_offset,
        BOOT_CONTROL_RECORD_BYTES as u64,
    );
    let transfer_bytes = payload_bytes
        .checked_add(block_bytes - 1)
        .map(|bytes| bytes / block_bytes * block_bytes)
        .filter(|bytes| *bytes <= BOOT_CONTROL_RECORD_BYTES as u64)
        .ok_or(BootStoreError::InvalidSourceSeal)?;
    let slot = policy
        .slot(physical_slot as usize)
        .ok_or(BootStoreError::InvalidPhysicalSlot)?;
    let slot_byte_offset = slot_source_offset
        .checked_add(source_offset)
        .ok_or(BootStoreError::InvalidSourceSeal)?;
    slot_byte_offset
        .checked_add(transfer_bytes)
        .filter(|end| *end <= policy.slot_bytes())
        .ok_or(BootStoreError::InvalidSourceSeal)?;
    let logical_lba = slot
        .start_lba()
        .checked_add(slot_byte_offset / block_bytes)
        .ok_or(BootStoreError::InvalidSourceSeal)?;
    Ok((
        logical_lba,
        u32::try_from(transfer_bytes / block_bytes)
            .map_err(|_| BootStoreError::InvalidSourceSeal)?,
        u32::try_from(transfer_bytes).map_err(|_| BootStoreError::InvalidSourceSeal)?,
        u32::try_from(payload_bytes).map_err(|_| BootStoreError::InvalidSourceSeal)?,
    ))
}

fn validate_single_kernel_committed(
    admitted: AdmittedBootMachinePolicy<'_>,
    committed: CommittedBootAttempt,
) -> Result<(), BootStoreError> {
    let policy = admitted.policy();
    let selected = committed.selected;
    let flight = committed.state.in_flight;
    if policy.is_m1()
        || selected.resource != admitted.resource()
        || selected.machine_policy_digest != policy.policy_digest()
        || selected.trust_policy_epoch != policy.machine_policy_epoch()
        || committed.state.machine_policy_epoch != policy.machine_policy_epoch()
        || committed.state.machine_policy_digest != policy.policy_digest()
        || committed.state.last_boot_attempt != selected.boot_attempt
        || flight.is_none_or(|flight| {
            flight.boot_attempt != selected.boot_attempt || flight.identity != selected.identity
        })
        || selected.identity.physical_slot_generation() != selected.header.physical_slot_generation
        || selected.identity.generation_sequence() != selected.header.generation_sequence
        || selected.identity.bundle_bytes() != selected.header.bundle_bytes
        || selected.identity.bundle_digest() != selected.header.bundle_digest
    {
        return Err(BootStoreError::StaleTransition);
    }
    Ok(())
}

fn validate_m1_committed_for_policy(
    admitted: AdmittedBootMachinePolicy<'_>,
    committed: m1::M1CommittedBootAttempt,
) -> Result<(), BootStoreError> {
    if m1::committed_matches_policy(admitted, committed) {
        Ok(())
    } else {
        Err(BootStoreError::StaleTransition)
    }
}

fn validate_read_completion(
    ticket: &BootReadTicket,
    completion: BootBlockCompletion,
) -> Result<(), BootStoreError> {
    if completion.request_id() != ticket.request_id
        || completion.queue_reservation_epoch() != ticket.queue_reservation_epoch
        || completion.kind() != BootBlockRequestKind::Read
        || completion.logical_lba() != ticket.plan.logical_lba
        || completion.logical_blocks() != ticket.plan.logical_blocks
        || completion.transferred_bytes() != ticket.plan.transfer_bytes
    {
        Err(BootStoreError::BootIoFailed)
    } else {
        Ok(())
    }
}

fn validate_control_write_completion(
    ticket: &BootControlWriteTicket,
    completion: BootBlockCompletion,
) -> Result<(), BootStoreError> {
    if completion.request_id() != ticket.request_id
        || completion.queue_reservation_epoch() != ticket.queue_reservation_epoch
        || completion.kind() != BootBlockRequestKind::Write
        || completion.logical_lba() != ticket.logical_lba
        || completion.logical_blocks() != ticket.logical_blocks
        || completion.transferred_bytes() != BOOT_CONTROL_RECORD_BYTES as u32
    {
        Err(BootStoreError::BootIoFailed)
    } else {
        Ok(())
    }
}

fn validate_control_flush_completion(
    ticket: &BootControlFlushTicket,
    completion: BootBlockCompletion,
) -> Result<(), BootStoreError> {
    if completion.request_id() != ticket.request_id
        || completion.queue_reservation_epoch() != ticket.queue_reservation_epoch
        || completion.kind() != BootBlockRequestKind::Flush
        || completion.logical_lba() != 0
        || completion.logical_blocks() != 0
        || completion.transferred_bytes() != 0
    {
        Err(BootStoreError::BootIoFailed)
    } else {
        Ok(())
    }
}

/// Policy-bound recovery, authentication and attempt-transition authority.
pub struct BootControlAuthority<'keys> {
    admitted: AdmittedBootMachinePolicy<'keys>,
    active_page: u8,
    state: BootControlState,
    pending_commit_digest: Option<[u8; 32]>,
}

impl<'keys> BootControlAuthority<'keys> {
    /// Recover the unique newest page that is both wire-valid and bound to this exact policy.
    pub fn recover(
        admitted: AdmittedBootMachinePolicy<'keys>,
        first: &[u8],
        second: &[u8],
    ) -> Result<Self, BootStoreError> {
        let policy = admitted.policy;
        if policy.is_m1() {
            return Err(BootStoreError::InvalidPolicy);
        }
        let left = BootControlPage::parse(first)
            .ok()
            .map(BootControlPage::state)
            .filter(|state| control_state_matches_policy(*state, policy));
        let right = BootControlPage::parse(second)
            .ok()
            .map(BootControlPage::state)
            .filter(|state| control_state_matches_policy(*state, policy));
        let (active_page, state) = match (left, right) {
            (Some(state), None) => (0, state),
            (None, Some(state)) => (1, state),
            (Some(left), Some(right)) => match left.record_generation.cmp(&right.record_generation)
            {
                core::cmp::Ordering::Greater => (0, left),
                core::cmp::Ordering::Less => (1, right),
                core::cmp::Ordering::Equal => return Err(BootStoreError::InvalidControlState),
            },
            (None, None) => return Err(BootStoreError::InvalidControlState),
        };
        Ok(Self {
            admitted,
            active_page,
            state,
            pending_commit_digest: None,
        })
    }

    pub const fn state(&self) -> BootControlState {
        self.state
    }

    pub fn next_boot_attempt(&self) -> Result<u64, BootStoreError> {
        let next = self
            .state
            .last_boot_attempt
            .checked_add(1)
            .ok_or(BootStoreError::CounterOverflow)?;
        // Clock v1 deliberately reuses the durable boot-attempt sequence as its machine
        // generation epoch. ClockEpoch is u32 on the Native ABI, so wrapping, truncating or
        // keeping a second volatile counter would make old deadlines valid again. The last
        // representable attempt is valid; the following attempt fails before authentication or
        // source handoff can be minted.
        if next > u64::from(u32::MAX) {
            Err(BootStoreError::CounterOverflow)
        } else {
            Ok(next)
        }
    }

    /// Authenticate one exact 4KiB header for the next attempt. No payload buffer exists here and
    /// no bundle authenticity receipt can be minted before selection is durably InFlight.
    pub fn authenticate_slot_header(
        &self,
        physical_slot: u8,
        header_block: &[u8],
    ) -> Result<AuthenticatedBootSlot, BootStoreError> {
        let slot_range = self
            .admitted
            .policy
            .slot(physical_slot as usize)
            .ok_or(BootStoreError::InvalidPhysicalSlot)?;
        let slot_bytes = slot_range
            .bytes(self.admitted.policy.logical_block_bytes)
            .ok_or(BootStoreError::InvalidPolicy)?;
        let boot_attempt = self.next_boot_attempt()?;
        let header = authenticate_boot_slot_header(
            header_block,
            slot_bytes,
            self.admitted.policy.trusted_roster(),
        )
        .map_err(|_| BootStoreError::SlotAuthenticationFailed)?;
        let identity = BootSlotIdentity::new(
            physical_slot,
            header.physical_slot_generation,
            header.generation_sequence,
            header.bundle_bytes,
            header.bundle_digest,
        )
        .ok_or(BootStoreError::SlotAuthenticationFailed)?;
        Ok(AuthenticatedBootSlot {
            identity,
            header,
            boot_attempt,
            trust_policy_epoch: self.admitted.policy.machine_policy_epoch,
            machine_policy_digest: self.admitted.policy.policy_digest,
            resource: self.admitted.resource,
        })
    }

    /// Choose Candidate or LastGood only after exact control/slot reconciliation, then prepare the
    /// next canonical full-state page.  No receipt leaves the authority at this stage.
    pub fn prepare_boot_attempt(
        &self,
        authenticated: [Option<AuthenticatedBootSlot>; 2],
    ) -> Result<PreparedBootAttempt, BootStoreError> {
        let boot_attempt = self.next_boot_attempt()?;
        validate_authenticated_slots(
            authenticated,
            boot_attempt,
            self.admitted.policy.machine_policy_epoch,
            self.admitted.policy.policy_digest,
            self.admitted.resource,
        )?;
        if authenticated_payloads_alias(authenticated) {
            return Err(BootStoreError::SlotIdentityAlias);
        }

        let candidate = self
            .state
            .candidate
            .and_then(|identity| resolve_identity(authenticated, identity));
        let last_good = self
            .state
            .last_good
            .and_then(|identity| resolve_identity(authenticated, identity));
        let (selected, source) = if self.state.candidate_attempts_started
            < self.admitted.policy.candidate_attempt_ceiling
        {
            match candidate {
                Some(slot) => (slot, InFlightSource::Candidate),
                None => (
                    last_good.ok_or(BootStoreError::NoBootableSlot)?,
                    InFlightSource::LastGood,
                ),
            }
        } else {
            (
                last_good.ok_or(BootStoreError::NoBootableSlot)?,
                InFlightSource::LastGood,
            )
        };

        let candidate_attempts_started = match source {
            InFlightSource::Candidate => self
                .state
                .candidate_attempts_started
                .checked_add(1)
                .filter(|attempts| *attempts <= self.admitted.policy.candidate_attempt_ceiling)
                .ok_or(BootStoreError::CounterOverflow)?,
            InFlightSource::LastGood => self.state.candidate_attempts_started,
        };
        let next_state = BootControlState {
            record_generation: self
                .state
                .record_generation
                .checked_add(1)
                .ok_or(BootStoreError::CounterOverflow)?,
            machine_policy_epoch: self.admitted.policy.machine_policy_epoch,
            machine_policy_digest: self.admitted.policy.policy_digest,
            last_boot_attempt: boot_attempt,
            candidate_attempts_started,
            last_good: self.state.last_good,
            candidate: self.state.candidate,
            in_flight: Some(InFlightState {
                boot_attempt,
                identity: selected.identity,
                source,
            }),
        };
        let page = next_state
            .encode()
            .map_err(|_| BootStoreError::InvalidControlState)?;
        Ok(PreparedBootAttempt {
            base_page: self.active_page,
            base_record_generation: self.state.record_generation,
            target_page: self.active_page ^ 1,
            next_state,
            page,
            selected,
        })
    }

    /// Start the only production control commit. The authority and I/O owner both retain the
    /// exact digest until WRITE and same-queue FLUSH have produced one durability receipt.
    pub(crate) fn begin_boot_attempt_commit(
        &mut self,
        prepared: PreparedBootAttempt,
        io: &mut PolicyBoundBootStoreIo<'keys>,
    ) -> Result<BootControlCommit, BootStoreError> {
        if self.pending_commit_digest.is_some()
            || !io.matches_admitted(self.admitted)
            || self.active_page != prepared.base_page
            || self.state.record_generation != prepared.base_record_generation
            || prepared.target_page != (prepared.base_page ^ 1)
        {
            return Err(BootStoreError::StaleTransition);
        }
        let commit_digest = prepared.control_commit_digest(self.admitted)?;
        let ticket = io.begin_control_page_write(&prepared, commit_digest)?;
        self.pending_commit_digest = Some(commit_digest);
        Ok(BootControlCommit {
            prepared,
            phase: BootControlCommitPhase::WritePending(ticket),
        })
    }

    /// Advance at most one semantic commit stage. Descriptor and completion state remain solely
    /// inside D124; this transaction only carries typed request facts between stages.
    pub(crate) fn poll_boot_attempt_commit(
        &mut self,
        transaction: &mut BootControlCommit,
        io: &mut PolicyBoundBootStoreIo<'keys>,
    ) -> Result<Option<CommittedBootAttempt>, BootStoreError> {
        if let BootControlCommitPhase::Completed { committed, receipt } = transaction.phase {
            let commit_digest = transaction.prepared.control_commit_digest(self.admitted)?;
            if self.pending_commit_digest.is_none()
                && io.matches_admitted(self.admitted)
                && io.matches_completed_durability(receipt)
                && receipt.commit_digest == commit_digest
                && self.active_page == transaction.prepared.target_page
                && self.state == transaction.prepared.next_state
                && committed.state == self.state
                && committed.selected == transaction.prepared.selected
            {
                return Ok(Some(committed));
            }
            return Err(BootStoreError::StaleTransition);
        }
        let commit_digest = transaction.prepared.control_commit_digest(self.admitted)?;
        if self.pending_commit_digest != Some(commit_digest)
            || !io.matches_admitted(self.admitted)
            || self.active_page != transaction.prepared.base_page
            || self.state.record_generation != transaction.prepared.base_record_generation
        {
            return Err(BootStoreError::StaleTransition);
        }

        match &transaction.phase {
            BootControlCommitPhase::WritePending(ticket) => {
                if !io.poll_control_page_write(ticket)? {
                    return Ok(None);
                }
                let flush = io.finish_control_page_write(ticket)?;
                transaction.phase = BootControlCommitPhase::FlushReady(flush);
                Ok(None)
            }
            BootControlCommitPhase::FlushReady(authorization) => {
                let ticket = io.begin_control_flush(authorization)?;
                transaction.phase = BootControlCommitPhase::FlushPending(ticket);
                Ok(None)
            }
            BootControlCommitPhase::FlushPending(ticket) => {
                if !io.poll_control_flush(ticket)? {
                    return Ok(None);
                }
                let receipt = io.finish_control_flush(ticket)?;
                if receipt.commit_digest != commit_digest {
                    return Err(BootStoreError::StaleTransition);
                }
                io.preflight_control_durability(receipt)?;
                let committed = CommittedBootAttempt {
                    state: transaction.prepared.next_state,
                    selected: transaction.prepared.selected,
                };
                self.active_page = transaction.prepared.target_page;
                self.state = transaction.prepared.next_state;
                self.pending_commit_digest = None;
                io.commit_control_durability(receipt);
                transaction.phase = BootControlCommitPhase::Completed { committed, receipt };
                Ok(Some(committed))
            }
            BootControlCommitPhase::Completed { .. } => unreachable!(),
        }
    }

    /// Verify only the durably selected payload. The authenticated header fixes the exact source
    /// length/digest before allocation; this stage checks bytes and inner sequence, then mints the
    /// authenticity receipt bound to the committed attempt.
    pub fn verify_committed_payload(
        &self,
        committed: CommittedBootAttempt,
        source: &BootSourceReservation,
    ) -> Result<VerifiedBootSlot, BootStoreError> {
        if u64::try_from(source.visible_bytes()).ok()
            != Some(committed.selected.identity.bundle_bytes())
        {
            return Err(BootStoreError::InvalidSourceSeal);
        }
        let authenticity =
            self.verify_committed_payload_bytes(committed, source.prepared_bytes())?;
        Ok(VerifiedBootSlot {
            identity: committed.selected.identity,
            authenticity,
            source_reservation_epoch: source.epoch(),
        })
    }

    fn verify_committed_payload_bytes(
        &self,
        committed: CommittedBootAttempt,
        bundle: &[u8],
    ) -> Result<BootBundleAuthenticityReceipt, BootStoreError> {
        if self.state != committed.state
            || self.state.in_flight.is_none_or(|in_flight| {
                in_flight.boot_attempt != committed.selected.boot_attempt
                    || in_flight.identity != committed.selected.identity
            })
        {
            return Err(BootStoreError::StaleTransition);
        }
        verify_boot_slot_payload(committed.selected.header, bundle)
            .map_err(|_| BootStoreError::SlotAuthenticationFailed)?;
        BootBundleAuthenticityReceipt::new(
            committed.selected.boot_attempt,
            committed.selected.identity.physical_slot_generation(),
            committed.selected.trust_policy_epoch,
            committed.selected.identity.generation_sequence(),
            committed.selected.identity.bundle_bytes(),
            committed.selected.identity.bundle_digest(),
        )
        .ok_or(BootStoreError::SlotAuthenticationFailed)
    }
}

fn control_state_matches_policy(state: BootControlState, policy: BootMachinePolicy<'_>) -> bool {
    state.machine_policy_epoch == policy.machine_policy_epoch
        && state.machine_policy_digest == policy.policy_digest
        && state.candidate_attempts_started <= policy.candidate_attempt_ceiling
}

fn validate_authenticated_slots(
    authenticated: [Option<AuthenticatedBootSlot>; 2],
    boot_attempt: u64,
    trust_policy_epoch: u64,
    machine_policy_digest: [u8; 32],
    resource: BootBlockResourceFact,
) -> Result<(), BootStoreError> {
    for (index, slot) in authenticated.into_iter().enumerate() {
        let Some(slot) = slot else { continue };
        if slot.identity.physical_slot() as usize != index
            || slot.boot_attempt != boot_attempt
            || slot.trust_policy_epoch != trust_policy_epoch
            || slot.machine_policy_digest != machine_policy_digest
            || slot.resource != resource
            || slot.header.physical_slot_generation != slot.identity.physical_slot_generation()
            || slot.header.generation_sequence != slot.identity.generation_sequence()
            || slot.header.bundle_bytes != slot.identity.bundle_bytes()
            || slot.header.bundle_digest != slot.identity.bundle_digest()
        {
            return Err(BootStoreError::SlotIdentityMismatch);
        }
    }
    Ok(())
}

fn resolve_identity(
    authenticated: [Option<AuthenticatedBootSlot>; 2],
    identity: BootSlotIdentity,
) -> Option<AuthenticatedBootSlot> {
    authenticated
        .get(identity.physical_slot() as usize)
        .copied()
        .flatten()
        .filter(|slot| slot.identity == identity)
}

fn authenticated_payloads_alias(authenticated: [Option<AuthenticatedBootSlot>; 2]) -> bool {
    let (Some(left), Some(right)) = (authenticated[0], authenticated[1]) else {
        return false;
    };
    left.identity.generation_sequence() == right.identity.generation_sequence()
        && left.identity.bundle_bytes() == right.identity.bundle_bytes()
        && left.identity.bundle_digest() == right.identity.bundle_digest()
}

/// Internal proof that the selected source buffer is read-only, VU-invisible and no longer
/// reachable by device DMA.  Only the trusted boot I/O adapter may construct it.
#[derive(Debug)]
#[must_use = "a sealed boot source must be leased or explicitly reclaimed"]
pub struct BootSourceBufferSeal {
    resource_digest: [u8; 32],
    queue_reservation_epoch: u64,
    verified: VerifiedBootSlot,
    backing: BootSourceBacking,
    quiesced: BootQuiescedBacking,
}

#[derive(Debug)]
enum BootSourceBacking {
    Reserved(BootSourceReservation),
    #[cfg(test)]
    Synthetic,
}

#[derive(Debug)]
enum BootQuiescedBacking {
    Receipt(BootstrapQuiescedReceipt),
    #[cfg(test)]
    Synthetic,
}

#[derive(Debug)]
enum PreparedBootSourceBackingClose {
    Reserved(PreparedBootSourceClose),
    #[cfg(test)]
    Synthetic,
}

#[derive(Debug)]
enum PreparedBootDeviceSourceClose {
    Receipt(PreparedBootstrapRetired),
    #[cfg(test)]
    Synthetic,
}

#[derive(Debug)]
struct PreparedBootSourceClosure {
    backing: PreparedBootSourceBackingClose,
    device: PreparedBootDeviceSourceClose,
}

impl BootSourceBufferSeal {
    pub(crate) fn from_quiesced_reader(
        quiesced: BootstrapQuiescedReceipt,
        verified: VerifiedBootSlot,
        mut source: BootSourceReservation,
    ) -> Result<
        Self,
        (
            BootStoreError,
            BootstrapQuiescedReceipt,
            BootSourceReservation,
        ),
    > {
        let resource_digest = quiesced.resource_digest();
        if digest_is_zero(&resource_digest)
            || verified.authenticity.boot_attempt() == 0
            || u64::try_from(source.visible_bytes()).ok() != Some(verified.identity.bundle_bytes())
            || source.epoch() != verified.source_reservation_epoch
        {
            return Err((BootStoreError::InvalidSourceSeal, quiesced, source));
        }
        if source.seal().is_err() {
            return Err((BootStoreError::SourceReclaimFailed, quiesced, source));
        }
        Ok(Self {
            resource_digest,
            queue_reservation_epoch: quiesced.queue_reservation_epoch(),
            verified,
            backing: BootSourceBacking::Reserved(source),
            quiesced: BootQuiescedBacking::Receipt(quiesced),
        })
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        match &self.backing {
            BootSourceBacking::Reserved(source) => source.bytes(),
            #[cfg(test)]
            BootSourceBacking::Synthetic => &[],
        }
    }

    fn aperture_backing(&self) -> Result<BootSourceApertureBacking, BootStoreError> {
        match &self.backing {
            BootSourceBacking::Reserved(source) => source
                .aperture_backing()
                .map_err(|_| BootStoreError::InvalidSourceSeal),
            #[cfg(test)]
            BootSourceBacking::Synthetic => Err(BootStoreError::InvalidSourceSeal),
        }
    }

    fn preflight_closure(&self) -> Result<PreparedBootSourceClosure, BootStoreError> {
        let backing = match &self.backing {
            BootSourceBacking::Reserved(source) => source
                .preflight_close_sealed()
                .map(PreparedBootSourceBackingClose::Reserved)
                .map_err(|_| BootStoreError::SourceReclaimFailed),
            #[cfg(test)]
            BootSourceBacking::Synthetic => Ok(PreparedBootSourceBackingClose::Synthetic),
        }?;
        let device = match &self.quiesced {
            BootQuiescedBacking::Receipt(receipt) => preflight_bootstrap_retired(receipt)
                .map(PreparedBootDeviceSourceClose::Receipt)
                .map_err(|_| BootStoreError::InvalidSourceSeal),
            #[cfg(test)]
            BootQuiescedBacking::Synthetic => Ok(PreparedBootDeviceSourceClose::Synthetic),
        }?;
        Ok(PreparedBootSourceClosure { backing, device })
    }

    fn commit_closure(&mut self, prepared: PreparedBootSourceClosure) {
        match (&mut self.backing, prepared.backing) {
            (
                BootSourceBacking::Reserved(source),
                PreparedBootSourceBackingClose::Reserved(close),
            ) => source.commit_close_sealed(close),
            #[cfg(test)]
            (BootSourceBacking::Synthetic, PreparedBootSourceBackingClose::Synthetic) => {}
            #[allow(unreachable_patterns)]
            _ => unreachable!("source backing preflight and commit variants must remain exact"),
        }
        match prepared.device {
            PreparedBootDeviceSourceClose::Receipt(device) => commit_bootstrap_retired(device),
            #[cfg(test)]
            PreparedBootDeviceSourceClose::Synthetic => {}
        }
    }

    #[cfg(test)]
    fn from_test_quiesced_reader(
        resource_digest: [u8; 32],
        verified: VerifiedBootSlot,
    ) -> Option<Self> {
        if digest_is_zero(&resource_digest) || verified.authenticity.boot_attempt() == 0 {
            return None;
        }
        Some(Self {
            resource_digest,
            queue_reservation_epoch: 1,
            verified,
            backing: BootSourceBacking::Synthetic,
            quiesced: BootQuiescedBacking::Synthetic,
        })
    }
}

enum BootSourceLeaseState {
    Available,
    Leased {
        source: BootSourceBufferSeal,
        presentation: BootSourcePresentation,
    },
    M1Sealed(m1::M1BootSourceBufferSeal),
    Materialized(BootBundleSourceReleaseReceipt),
    RolledBack(BootBundleSourceRollbackReceipt),
}

/// Exact authenticated facts published by `SourcePresented`. The source authority, rather than
/// the private mailbox caller, derives every field from the durably committed attempt and the
/// sealed payload. This value is a HiveBase-private observation, not a transferable capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootSourcePresentation {
    lease: BootBundleSourceLeaseReceipt,
    generation_sequence: u64,
    trust_policy_epoch: u64,
    machine_policy_digest: [u8; 32],
    block_resource_digest: [u8; 32],
}

impl BootSourcePresentation {
    pub(crate) const fn lease(self) -> BootBundleSourceLeaseReceipt {
        self.lease
    }

    pub(crate) const fn generation_sequence(self) -> u64 {
        self.generation_sequence
    }

    pub(crate) const fn trust_policy_epoch(self) -> u64 {
        self.trust_policy_epoch
    }

    pub(crate) const fn machine_policy_digest(self) -> [u8; 32] {
        self.machine_policy_digest
    }

    pub(crate) const fn block_resource_digest(self) -> [u8; 32] {
        self.block_resource_digest
    }

    #[cfg(test)]
    pub(crate) const fn from_test(
        lease: BootBundleSourceLeaseReceipt,
        generation_sequence: u64,
        trust_policy_epoch: u64,
        machine_policy_digest: [u8; 32],
        block_resource_digest: [u8; 32],
    ) -> Option<Self> {
        if generation_sequence == 0
            || trust_policy_epoch == 0
            || digest_is_zero(&machine_policy_digest)
            || digest_is_zero(&block_resource_digest)
        {
            None
        } else {
            Some(Self {
                lease,
                generation_sequence,
                trust_policy_epoch,
                machine_policy_digest,
                block_resource_digest,
            })
        }
    }
}

/// Exact sealed bytes and provenance borrowed by the sole HiveBase kernel materializer.
///
/// The borrow cannot outlive the source lease authority and carries no closure operation. It is
/// deliberately distinct from the copyable presentation used to populate the private mailbox.
pub(crate) struct BootKernelMaterializationSource<'a> {
    presentation: BootSourcePresentation,
    bytes: &'a [u8],
}

impl<'a> BootKernelMaterializationSource<'a> {
    pub(crate) const fn presentation(&self) -> BootSourcePresentation {
        self.presentation
    }

    pub(crate) const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    #[cfg(test)]
    pub(crate) const fn from_test(presentation: BootSourcePresentation, bytes: &'a [u8]) -> Self {
        Self {
            presentation,
            bytes,
        }
    }
}

#[must_use = "a materialized source preflight must commit after aperture revocation"]
#[derive(Debug)]
pub(crate) struct PreparedBootSourceMaterialized {
    lease: BootBundleSourceLeaseReceipt,
    receipt: BootBundleSourceReleaseReceipt,
    closure: PreparedBootSourceClosure,
}

impl PreparedBootSourceMaterialized {
    pub(crate) const fn receipt(&self) -> BootBundleSourceReleaseReceipt {
        self.receipt
    }
}

#[must_use = "a rolled-back source preflight must commit after aperture revocation"]
#[derive(Debug)]
pub(crate) struct PreparedBootSourceRolledBack {
    lease: BootBundleSourceLeaseReceipt,
    receipt: BootBundleSourceRollbackReceipt,
    closure: PreparedBootSourceClosure,
}

impl PreparedBootSourceRolledBack {
    pub(crate) const fn receipt(&self) -> BootBundleSourceRollbackReceipt {
        self.receipt
    }
}

/// Single-generation HiveBase source authority. v1 permits exactly one source lease per durably
/// committed boot attempt and uses that attempt as the source epoch. A closure failure keeps the
/// exact seal live and retryable.
pub(crate) struct BootSourceLeaseAuthority {
    resource_digest: [u8; 32],
    state: BootSourceLeaseState,
}

impl BootSourceLeaseAuthority {
    pub(crate) const fn new(resource_digest: [u8; 32]) -> Option<Self> {
        if digest_is_zero(&resource_digest) {
            None
        } else {
            Some(Self {
                resource_digest,
                state: BootSourceLeaseState::Available,
            })
        }
    }

    pub(crate) fn mint(
        &mut self,
        committed: CommittedBootAttempt,
        source: BootSourceBufferSeal,
    ) -> Result<BootBundleSourceLeaseReceipt, (BootStoreError, BootSourceBufferSeal)> {
        if !matches!(&self.state, BootSourceLeaseState::Available) {
            return Err((BootStoreError::SourceBusy, source));
        }
        let selected = committed.selected;
        let verified = source.verified;
        if source.resource_digest != self.resource_digest
            || source.resource_digest != selected.resource.resource_digest()
            || source.queue_reservation_epoch == 0
            || verified.authenticity.boot_attempt() != committed.state.last_boot_attempt
            || verified.identity != selected.identity
            || verified.authenticity.physical_slot_generation()
                != selected.identity.physical_slot_generation()
            || verified.authenticity.trust_policy_epoch() != selected.trust_policy_epoch
            || verified.authenticity.generation_sequence()
                != selected.identity.generation_sequence()
            || verified.authenticity.bundle_bytes() != selected.identity.bundle_bytes()
            || verified.authenticity.bundle_digest() != selected.identity.bundle_digest()
        {
            return Err((BootStoreError::InvalidSourceSeal, source));
        }
        let epoch = committed.state.last_boot_attempt;
        let receipt = BootBundleSourceLeaseReceipt::new(
            verified.authenticity.boot_attempt(),
            verified.identity.physical_slot_generation(),
            epoch,
            verified.identity.bundle_bytes(),
            verified.identity.bundle_digest(),
        )
        .expect("committed slot and sealed source were validated");
        let presentation = BootSourcePresentation {
            lease: receipt,
            generation_sequence: verified.authenticity.generation_sequence(),
            trust_policy_epoch: verified.authenticity.trust_policy_epoch(),
            machine_policy_digest: selected.machine_policy_digest,
            block_resource_digest: self.resource_digest,
        };
        self.state = BootSourceLeaseState::Leased {
            source,
            presentation,
        };
        Ok(receipt)
    }

    /// 唯一调用在测试区（`mod tests`）；生产路径不读。
    #[cfg(test)]
    pub(crate) fn current_lease(&self) -> Option<BootBundleSourceLeaseReceipt> {
        match &self.state {
            BootSourceLeaseState::Leased { presentation, .. } => Some(presentation.lease()),
            _ => None,
        }
    }

    pub(crate) fn current_presentation(&self) -> Option<BootSourcePresentation> {
        match &self.state {
            BootSourceLeaseState::Leased { presentation, .. } => Some(*presentation),
            _ => None,
        }
    }

    pub(crate) fn kernel_materialization_source(
        &self,
    ) -> Option<BootKernelMaterializationSource<'_>> {
        match &self.state {
            BootSourceLeaseState::Leased {
                source,
                presentation,
            } => Some(BootKernelMaterializationSource {
                presentation: *presentation,
                bytes: source.bytes(),
            }),
            BootSourceLeaseState::Available
            | BootSourceLeaseState::M1Sealed(_)
            | BootSourceLeaseState::Materialized(_)
            | BootSourceLeaseState::RolledBack(_) => None,
        }
    }

    pub(crate) fn current_aperture_backing(
        &self,
    ) -> Result<BootSourceApertureBacking, BootStoreError> {
        match &self.state {
            BootSourceLeaseState::Leased { source, .. } => source.aperture_backing(),
            BootSourceLeaseState::Available
            | BootSourceLeaseState::M1Sealed(_)
            | BootSourceLeaseState::Materialized(_)
            | BootSourceLeaseState::RolledBack(_) => Err(BootStoreError::InvalidSourceSeal),
        }
    }

    pub(crate) fn preflight_materialized(
        &self,
        boot_generation: u64,
        operation_digest: [u8; 32],
    ) -> Result<PreparedBootSourceMaterialized, BootStoreError> {
        let BootSourceLeaseState::Leased {
            source,
            presentation,
        } = &self.state
        else {
            return Err(
                if matches!(
                    &self.state,
                    BootSourceLeaseState::Materialized(_) | BootSourceLeaseState::RolledBack(_)
                ) {
                    BootStoreError::ConflictingSourceClosure
                } else {
                    BootStoreError::InvalidSourceSeal
                },
            );
        };
        let lease = presentation.lease();
        let receipt = BootBundleSourceReleaseReceipt::new(
            lease.boot_attempt(),
            lease.physical_slot_generation(),
            lease.source_lease_epoch(),
            boot_generation,
            lease.bundle_digest(),
            operation_digest,
        )
        .ok_or(BootStoreError::InvalidSourceSeal)?;
        let closure = source.preflight_closure()?;
        Ok(PreparedBootSourceMaterialized {
            lease,
            receipt,
            closure,
        })
    }

    pub(crate) fn commit_materialized(
        &mut self,
        prepared: PreparedBootSourceMaterialized,
    ) -> BootBundleSourceReleaseReceipt {
        let BootSourceLeaseState::Leased {
            source,
            presentation,
        } = &mut self.state
        else {
            panic!("source materialized preflight fixed a live exact lease");
        };
        assert_eq!(presentation.lease(), prepared.lease);
        source.commit_closure(prepared.closure);
        self.state = BootSourceLeaseState::Materialized(prepared.receipt);
        prepared.receipt
    }

    pub(crate) fn preflight_rolled_back(
        &self,
        boot_generation: u64,
        rollback_digest: [u8; 32],
    ) -> Result<PreparedBootSourceRolledBack, BootStoreError> {
        let BootSourceLeaseState::Leased {
            source,
            presentation,
        } = &self.state
        else {
            return Err(
                if matches!(
                    &self.state,
                    BootSourceLeaseState::Materialized(_) | BootSourceLeaseState::RolledBack(_)
                ) {
                    BootStoreError::ConflictingSourceClosure
                } else {
                    BootStoreError::InvalidSourceSeal
                },
            );
        };
        let lease = presentation.lease();
        let receipt = BootBundleSourceRollbackReceipt::new(
            lease.boot_attempt(),
            lease.physical_slot_generation(),
            lease.source_lease_epoch(),
            boot_generation,
            lease.bundle_digest(),
            rollback_digest,
        )
        .ok_or(BootStoreError::InvalidSourceSeal)?;
        let closure = source.preflight_closure()?;
        Ok(PreparedBootSourceRolledBack {
            lease,
            receipt,
            closure,
        })
    }

    pub(crate) fn commit_rolled_back(
        &mut self,
        prepared: PreparedBootSourceRolledBack,
    ) -> BootBundleSourceRollbackReceipt {
        let BootSourceLeaseState::Leased {
            source,
            presentation,
        } = &mut self.state
        else {
            panic!("source rollback preflight fixed a live exact lease");
        };
        assert_eq!(presentation.lease(), prepared.lease);
        source.commit_closure(prepared.closure);
        self.state = BootSourceLeaseState::RolledBack(prepared.receipt);
        prepared.receipt
    }
}

const fn valid_logical_block_size(bytes: u32) -> bool {
    bytes >= MIN_LOGICAL_BLOCK_BYTES
        && bytes <= MAX_LOGICAL_BLOCK_BYTES
        && bytes.is_power_of_two()
        && CONTROL_PAGE_BYTES % bytes as u64 == 0
}

const fn ranges_overlap(left: BootBlockRange, right: BootBlockRange) -> bool {
    left.start_lba() < right.end_lba() && right.start_lba() < left.end_lba()
}

const fn digest_is_zero(digest: &[u8; 32]) -> bool {
    let mut index = 0;
    let mut nonzero = 0u8;
    while index < digest.len() {
        nonzero |= digest[index];
        index += 1;
    }
    nonzero == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::boot_policy::{BootServiceSetPolicyProfile, MachineBootRootProfile};
    use shared::platform_resource::{
        canonical_platform_resource_digest, PlatformResourceDigestInput, PlatformResourceDigestKind,
    };

    fn keys() -> [TrustedBootKey; 2] {
        [
            TrustedBootKey::new(
                [1; 32],
                [
                    0xd0, 0x4a, 0xb2, 0x32, 0x74, 0x2b, 0xb4, 0xab, 0x3a, 0x13, 0x68, 0xbd, 0x46,
                    0x15, 0xe4, 0xe6, 0xd0, 0x22, 0x4a, 0xb7, 0x1a, 0x01, 0x6b, 0xaf, 0x85, 0x20,
                    0xa3, 0x32, 0xc9, 0x77, 0x87, 0x37,
                ],
            )
            .unwrap(),
            TrustedBootKey::new(
                [2; 32],
                [
                    0xa0, 0x9a, 0xa5, 0xf4, 0x7a, 0x67, 0x59, 0x80, 0x2f, 0xf9, 0x55, 0xf8, 0xdc,
                    0x2d, 0x2a, 0x14, 0xa5, 0xc9, 0x9d, 0x23, 0xbe, 0x97, 0xf8, 0x64, 0x12, 0x7f,
                    0xf9, 0x38, 0x34, 0x55, 0xa4, 0xf0,
                ],
            )
            .unwrap(),
        ]
    }

    pub(super) fn ranges() -> ([BootBlockRange; 2], [BootBlockRange; 2]) {
        (
            [
                BootBlockRange::new(8, 8).unwrap(),
                BootBlockRange::new(16, 8).unwrap(),
            ],
            [
                BootBlockRange::new(2048, 4096).unwrap(),
                BootBlockRange::new(6144, 4096).unwrap(),
            ],
        )
    }

    pub(super) fn kernel_profile() -> KernelBootstrapPlacementProfile {
        KernelBootstrapPlacementProfile::new([
            KernelBootstrapPlacementWindow::new(0x4000_0000, 0x6000_0000).unwrap(),
            KernelBootstrapPlacementWindow::new(0x6000_0000, 0x7000_0000).unwrap(),
            KernelBootstrapPlacementWindow::new(0x7000_0000, 0x7800_0000).unwrap(),
        ])
        .unwrap()
    }

    pub(super) fn device_aperture() -> KernelDeviceApertureProfile {
        KernelDeviceApertureProfile::new(0x2000_0000, 0x2020_0000).unwrap()
    }

    pub(super) fn root(
        role: u64,
        dependency: u16,
        pm_genesis: bool,
        memory_handoff_recipient: bool,
        seed: u8,
    ) -> MachineBootRootProfile<'static> {
        MachineBootRootProfile {
            root_role_id: role,
            direct_dependency_mask: dependency,
            pm_genesis,
            memory_handoff_recipient,
            root_image_plan_digest: [seed; 32],
            execution_context_digest: [seed.wrapping_add(1); 32],
            initial_handle_plan_digest: [seed.wrapping_add(2); 32],
            root_image_bytes_digest: [seed.wrapping_add(3); 32],
            package_revision_digest: [seed.wrapping_add(4); 32],
            ready_contract_digest: [seed.wrapping_add(5); 32],
            entry_contract: shared::startup_abi::EntryContractId::new([seed; 16]).unwrap(),
            execution_class: shared::kernel_abi::ExecutionClass::NativeRv64Integer,
            kernel_abi_revision: 1,
            trap_abi_class: shared::kernel_abi::TrapAbiClass::ScriptOsNative,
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
        }
    }

    pub(super) fn machine_resource() -> PlatformResourceDigestInput {
        PlatformResourceDigestInput::new(
            PlatformResourceDigestKind::VirtioMmioTransport,
            7,
            0x1000_0000,
            0x1000,
            None,
        )
    }

    pub(super) fn provenance_keys() -> &'static [TrustedProvenanceKey; 1] {
        const PUBLIC_KEY: [u8; 32] = [
            0xd7, 0x5a, 0x98, 0x01, 0x82, 0xb1, 0x0a, 0xb7, 0xd5, 0x4b, 0xfe, 0xd3, 0xc9, 0x64,
            0x07, 0x3a, 0x0e, 0xe1, 0x72, 0xf3, 0xda, 0xa6, 0x23, 0x25, 0xaf, 0x02, 0x1a, 0x68,
            0xf7, 0x07, 0x51, 0x1a,
        ];
        static KEYS: [TrustedProvenanceKey; 1] =
            [TrustedProvenanceKey::from_public_key(PUBLIC_KEY).unwrap()];
        &KEYS
    }

    pub(super) fn policy<'a>(keys: &'a [TrustedBootKey]) -> BootMachinePolicy<'a> {
        let (control, slots) = ranges();
        let provenance_keys = provenance_keys();
        let roots = [root(1, 0, true, false, 1), root(2, 1, false, true, 7)];
        let profile = BootServiceSetPolicyProfile::new(&roots).unwrap();
        let manifest = MachineGenerationManifest::new(
            7,
            machine_resource(),
            canonical_platform_resource_digest(machine_resource()),
            512,
            control,
            slots,
            kernel_profile(),
            device_aperture(),
            3,
            keys,
            1,
            provenance_keys,
            profile,
            shared::bootstrap_catalog::CatalogBinding::new([1; 32], [2; 32], 32, [3; 32]).unwrap(),
        )
        .unwrap();
        BootMachinePolicy::from_manifest(manifest).unwrap()
    }

    fn slot_identity(slot: u8, sequence: u64, digest: [u8; 32]) -> BootSlotIdentity {
        BootSlotIdentity::new(slot, u64::from(slot) + 10, sequence, 4096, digest).unwrap()
    }

    fn authenticated(
        authority: &BootControlAuthority<'_>,
        identity: BootSlotIdentity,
        boot_attempt: u64,
    ) -> AuthenticatedBootSlot {
        AuthenticatedBootSlot {
            identity,
            header: BootSlotHeader {
                slot_bytes: 2 * 1024 * 1024,
                physical_slot_generation: identity.physical_slot_generation(),
                generation_sequence: identity.generation_sequence(),
                bundle_offset: BOOT_SLOT_BUNDLE_OFFSET,
                bundle_bytes: identity.bundle_bytes(),
                signing_key_id: [1; 32],
                bundle_digest: identity.bundle_digest(),
                signature: [2; 64],
            },
            boot_attempt,
            trust_policy_epoch: 7,
            machine_policy_digest: authority.admitted.policy.policy_digest,
            resource: authority.admitted.resource,
        }
    }

    fn verified(identity: BootSlotIdentity, boot_attempt: u64) -> VerifiedBootSlot {
        VerifiedBootSlot {
            identity,
            authenticity: BootBundleAuthenticityReceipt::new(
                boot_attempt,
                identity.physical_slot_generation(),
                7,
                identity.generation_sequence(),
                identity.bundle_bytes(),
                identity.bundle_digest(),
            )
            .unwrap(),
            source_reservation_epoch: 1,
        }
    }

    fn control_state(
        policy: BootMachinePolicy<'_>,
        candidate_attempts_started: u32,
    ) -> BootControlState {
        BootControlState {
            record_generation: 8,
            machine_policy_epoch: policy.machine_policy_epoch(),
            machine_policy_digest: policy.policy_digest(),
            last_boot_attempt: 12,
            candidate_attempts_started,
            last_good: Some(slot_identity(0, 20, [4; 32])),
            candidate: Some(slot_identity(1, 21, [5; 32])),
            in_flight: None,
        }
    }

    fn authority<'a>(
        keys: &'a [TrustedBootKey],
        candidate_attempts_started: u32,
    ) -> BootControlAuthority<'a> {
        let policy = policy(keys);
        let resource = BootBlockResourceFact::for_test(
            canonical_platform_resource_digest(machine_resource()),
            512,
            20_000,
        );
        let admitted = policy.admit_device(resource).unwrap();
        let first = control_state(policy, candidate_attempts_started)
            .encode()
            .unwrap();
        BootControlAuthority::recover(admitted, &first, &[0; BOOT_CONTROL_RECORD_BYTES]).unwrap()
    }

    struct MemoryControlIo {
        pages: [[u8; BOOT_CONTROL_RECORD_BYTES]; 2],
        fail_flush: bool,
    }

    impl MemoryControlIo {
        const fn new() -> Self {
            Self {
                pages: [[0; BOOT_CONTROL_RECORD_BYTES]; 2],
                fail_flush: false,
            }
        }
    }

    impl MemoryControlIo {
        fn write_control_page(
            &mut self,
            page: u8,
            bytes: &[u8; BOOT_CONTROL_RECORD_BYTES],
        ) -> Result<(), BootStoreError> {
            self.pages[page as usize] = *bytes;
            Ok(())
        }

        fn durable_flush(&mut self) -> Result<(), BootStoreError> {
            if self.fail_flush {
                Err(BootStoreError::BootIoFailed)
            } else {
                Ok(())
            }
        }
    }

    /// Authority-only semantic fixture. Production has no generic I/O injection point and uses
    /// only the typed policy-bound WRITE/FLUSH transaction above.
    fn commit_boot_attempt_for_test(
        authority: &mut BootControlAuthority<'_>,
        prepared: &PreparedBootAttempt,
        io: &mut MemoryControlIo,
    ) -> Result<CommittedBootAttempt, BootStoreError> {
        if authority.pending_commit_digest.is_some()
            || authority.active_page != prepared.base_page
            || authority.state.record_generation != prepared.base_record_generation
            || prepared.target_page != (prepared.base_page ^ 1)
        {
            return Err(BootStoreError::StaleTransition);
        }
        prepared.control_commit_digest(authority.admitted)?;
        io.write_control_page(prepared.target_page, &prepared.page)?;
        io.durable_flush()?;
        authority.active_page = prepared.target_page;
        authority.state = prepared.next_state;
        Ok(CommittedBootAttempt {
            state: authority.state,
            selected: prepared.selected,
        })
    }

    #[test]
    fn policy_binds_canonical_keys_ranges_and_digest() {
        let keys = keys();
        let provenance_keys = provenance_keys();
        let machine_policy = policy(&keys);
        assert_eq!(machine_policy.machine_policy_epoch(), 7);
        assert_eq!(machine_policy.logical_block_bytes(), 512);
        assert_eq!(machine_policy.slot_bytes(), 2 * 1024 * 1024);
        assert!(!digest_is_zero(&machine_policy.policy_digest()));
        assert_eq!(machine_policy.trusted_roster().key_count(), 2);

        let same = policy(&keys);
        assert_eq!(machine_policy.policy_digest(), same.policy_digest());
        let reordered = [keys[1], keys[0]];
        let (control, slots) = ranges();
        let roots = [root(1, 0, true, false, 1), root(2, 1, false, true, 7)];
        let profile = BootServiceSetPolicyProfile::new(&roots).unwrap();
        let reordered_manifest = MachineGenerationManifest::new(
            7,
            machine_resource(),
            canonical_platform_resource_digest(machine_resource()),
            512,
            control,
            slots,
            kernel_profile(),
            device_aperture(),
            3,
            &reordered,
            1,
            provenance_keys,
            profile,
            shared::bootstrap_catalog::CatalogBinding::new([1; 32], [2; 32], 32, [3; 32]).unwrap(),
        )
        .unwrap();
        let reordered = BootMachinePolicy::from_manifest(reordered_manifest).unwrap();
        assert_ne!(machine_policy.policy_digest(), reordered.policy_digest());

        let limits = shared::resource_policy::MemoryPageLimits {
            virtual_pages: 1024,
            preserve_pages: 512,
            resident_pages: 256,
        };
        let children = roots.map(|root| shared::boot_policy::MachineBootRootMemoryPolicy {
            root_role_id: root.root_role_id,
            limits,
        });
        let memory = shared::boot_policy::BootServiceSetMemoryPolicyProfile {
            workspace: limits,
            reserves: shared::boot_policy::MachineMemoryReserves {
                machine_pages: 512,
                workspace_pages: 512,
                pager_pages: 512,
                reclaim_pages: 512,
            },
            roots: &children,
        };
        let future = MachineGenerationManifest::new(
            7,
            machine_resource(),
            canonical_platform_resource_digest(machine_resource()),
            512,
            control,
            slots,
            kernel_profile(),
            device_aperture(),
            3,
            &keys,
            1,
            provenance_keys,
            BootServiceSetPolicyProfile::new_with_runtime_memory(&roots, &memory).unwrap(),
            shared::bootstrap_catalog::CatalogBinding::new([1; 32], [2; 32], 32, [3; 32]).unwrap(),
        )
        .unwrap();
        assert_eq!(future.validate(), Ok(()));
        let result = BootMachinePolicy::from_manifest(future);
        if cfg!(feature = "c4-memory-import") {
            assert_eq!(result.unwrap().policy_digest(), future.policy_digest());
        } else {
            assert!(matches!(result, Err(BootStoreError::InvalidPolicy)));
        }
    }

    #[test]
    fn policy_read_plans_cover_only_exact_fixed_regions_and_selected_payload_prefix() {
        let keys = keys();
        let machine_policy = policy(&keys);
        let control = fixed_read_plan(
            machine_policy.control_page(0).unwrap(),
            machine_policy.logical_block_bytes(),
            BootReadTarget::ControlPage(0),
        )
        .unwrap();
        assert_eq!(control.logical_lba, 8);
        assert_eq!(control.logical_blocks, 8);
        assert_eq!(control.transfer_bytes, 4096);

        let identity = BootSlotIdentity::new(1, 11, 21, 5000, [5; 32]).unwrap();
        let selected = AuthenticatedBootSlot {
            identity,
            header: BootSlotHeader {
                slot_bytes: machine_policy.slot_bytes(),
                physical_slot_generation: 11,
                generation_sequence: 21,
                bundle_offset: BOOT_SLOT_BUNDLE_OFFSET,
                bundle_bytes: 5000,
                signing_key_id: [1; 32],
                bundle_digest: [5; 32],
                signature: [2; 64],
            },
            boot_attempt: 13,
            trust_policy_epoch: 7,
            machine_policy_digest: machine_policy.policy_digest(),
            resource: BootBlockResourceFact::for_test(
                canonical_platform_resource_digest(machine_resource()),
                512,
                20_000,
            ),
        };
        let first = payload_read_plan(machine_policy, selected, 0).unwrap();
        assert_eq!(first.logical_lba, 6144 + 8);
        assert_eq!(first.logical_blocks, 8);
        assert_eq!(first.transfer_bytes, 4096);
        let last = payload_read_plan(machine_policy, selected, 4096).unwrap();
        assert_eq!(last.logical_lba, 6144 + 16);
        assert_eq!(last.logical_blocks, 2);
        assert_eq!(last.transfer_bytes, 1024);
        assert!(matches!(
            last.target,
            BootReadTarget::SelectedPayload {
                source_offset: 4096,
                payload_bytes: 904,
                ..
            }
        ));
        assert_eq!(
            payload_read_plan(machine_policy, selected, 1).unwrap_err(),
            BootStoreError::InvalidSourceSeal
        );
        assert_eq!(
            payload_read_plan(machine_policy, selected, 5000).unwrap_err(),
            BootStoreError::InvalidSourceSeal
        );
    }

    #[test]
    fn control_commit_digest_and_completion_facts_are_exact() {
        let keys = keys();
        let authority = authority(&keys, 0);
        let candidate = authenticated(&authority, authority.state().candidate.unwrap(), 13);
        let prepared = authority
            .prepare_boot_attempt([
                Some(authenticated(
                    &authority,
                    authority.state().last_good.unwrap(),
                    13,
                )),
                Some(candidate),
            ])
            .unwrap();
        let digest = prepared.control_commit_digest(authority.admitted).unwrap();
        assert!(!digest_is_zero(&digest));

        let write = BootControlWriteTicket {
            request_id: 7,
            queue_reservation_epoch: 11,
            logical_lba: 16,
            logical_blocks: 8,
            commit_digest: digest,
        };
        let completion = BootBlockCompletion::for_test(
            7,
            11,
            BootBlockRequestKind::Write,
            16,
            8,
            BOOT_CONTROL_RECORD_BYTES as u32,
        );
        assert_eq!(
            validate_control_write_completion(&write, completion),
            Ok(())
        );
        assert_eq!(
            validate_control_write_completion(
                &write,
                BootBlockCompletion::for_test(
                    7,
                    11,
                    BootBlockRequestKind::Read,
                    16,
                    8,
                    BOOT_CONTROL_RECORD_BYTES as u32,
                ),
            ),
            Err(BootStoreError::BootIoFailed)
        );

        let flush = BootControlFlushTicket {
            request_id: 8,
            queue_reservation_epoch: 11,
            write_request_id: 7,
            commit_digest: digest,
        };
        assert_eq!(
            validate_control_flush_completion(
                &flush,
                BootBlockCompletion::for_test(8, 11, BootBlockRequestKind::Flush, 0, 0, 0),
            ),
            Ok(())
        );
        assert_eq!(
            validate_control_flush_completion(
                &flush,
                BootBlockCompletion::for_test(8, 11, BootBlockRequestKind::Flush, 0, 0, 1),
            ),
            Err(BootStoreError::BootIoFailed)
        );
    }

    #[test]
    fn machine_manifest_rejects_overlap_wrong_geometry_and_unbounded_slots() {
        let keys = keys();
        let provenance_keys = provenance_keys();
        let (control, slots) = ranges();
        let roots = [root(1, 0, true, false, 1), root(2, 1, false, true, 7)];
        let profile = BootServiceSetPolicyProfile::new(&roots).unwrap();
        let resource = machine_resource();
        assert!(MachineGenerationManifest::new(
            7,
            resource,
            canonical_platform_resource_digest(resource),
            512,
            [control[0], BootBlockRange::new(12, 8).unwrap()],
            slots,
            kernel_profile(),
            device_aperture(),
            3,
            &keys,
            1,
            provenance_keys,
            profile,
            shared::bootstrap_catalog::CatalogBinding::new([1; 32], [2; 32], 32, [3; 32]).unwrap(),
        )
        .is_none());
        assert!(MachineGenerationManifest::new(
            7,
            resource,
            canonical_platform_resource_digest(resource),
            768,
            control,
            slots,
            kernel_profile(),
            device_aperture(),
            3,
            &keys,
            1,
            provenance_keys,
            profile,
            shared::bootstrap_catalog::CatalogBinding::new([1; 32], [2; 32], 32, [3; 32]).unwrap(),
        )
        .is_none());
        let overlapping_slot = [slots[0], BootBlockRange::new(6000, 4096).unwrap()];
        assert!(MachineGenerationManifest::new(
            7,
            resource,
            canonical_platform_resource_digest(resource),
            512,
            control,
            overlapping_slot,
            kernel_profile(),
            device_aperture(),
            3,
            &keys,
            1,
            provenance_keys,
            profile,
            shared::bootstrap_catalog::CatalogBinding::new([1; 32], [2; 32], 32, [3; 32]).unwrap(),
        )
        .is_none());
    }

    #[test]
    fn device_admission_is_exact_and_precedes_io() {
        let keys = keys();
        let policy = policy(&keys);
        let exact = BootBlockResourceFact::for_test(
            canonical_platform_resource_digest(machine_resource()),
            512,
            20_000,
        );
        let admitted = policy.admit_device(exact).unwrap();
        assert_eq!(admitted.resource(), exact);

        let wrong = BootBlockResourceFact::for_test([4; 32], 512, 20_000);
        assert_eq!(
            policy.admit_device(wrong).unwrap_err(),
            BootStoreError::WrongResource
        );
        let short = BootBlockResourceFact::for_test(
            canonical_platform_resource_digest(machine_resource()),
            512,
            9000,
        );
        assert_eq!(
            policy.admit_device(short).unwrap_err(),
            BootStoreError::DeviceRangeOverflow
        );
    }

    #[test]
    fn control_recovery_filters_policy_and_rejects_ambiguous_generation() {
        let keys = keys();
        let policy = policy(&keys);
        let admitted = policy
            .admit_device(BootBlockResourceFact::for_test(
                canonical_platform_resource_digest(machine_resource()),
                512,
                20_000,
            ))
            .unwrap();
        let first = control_state(policy, 0).encode().unwrap();
        let mut wrong_policy = control_state(policy, 0);
        wrong_policy.machine_policy_digest = [8; 32];
        let wrong_policy = wrong_policy.encode().unwrap();
        assert_eq!(
            BootControlAuthority::recover(admitted, &first, &wrong_policy)
                .unwrap()
                .state(),
            control_state(policy, 0)
        );
        assert!(matches!(
            BootControlAuthority::recover(admitted, &first, &first),
            Err(BootStoreError::InvalidControlState)
        ));
    }

    #[test]
    fn boot_attempt_never_wraps_the_native_clock_epoch() {
        let keys = keys();
        let policy = policy(&keys);
        let admitted = policy
            .admit_device(BootBlockResourceFact::for_test(
                canonical_platform_resource_digest(machine_resource()),
                512,
                20_000,
            ))
            .unwrap();

        let mut last_representable = control_state(policy, 0);
        last_representable.last_boot_attempt = u64::from(u32::MAX) - 1;
        let page = last_representable.encode().unwrap();
        let authority =
            BootControlAuthority::recover(admitted, &page, &[0; BOOT_CONTROL_RECORD_BYTES])
                .unwrap();
        assert_eq!(authority.next_boot_attempt().unwrap(), u64::from(u32::MAX));

        let mut exhausted = control_state(policy, 0);
        exhausted.last_boot_attempt = u64::from(u32::MAX);
        let page = exhausted.encode().unwrap();
        let authority =
            BootControlAuthority::recover(admitted, &page, &[0; BOOT_CONTROL_RECORD_BYTES])
                .unwrap();
        assert_eq!(
            authority.next_boot_attempt(),
            Err(BootStoreError::CounterOverflow)
        );
    }

    #[test]
    fn candidate_attempt_changes_only_after_durable_flush() {
        let keys = keys();
        let mut authority = authority(&keys, 0);
        let last_good = authenticated(&authority, authority.state().last_good.unwrap(), 13);
        let candidate = authenticated(&authority, authority.state().candidate.unwrap(), 13);
        let prepared = authority
            .prepare_boot_attempt([Some(last_good), Some(candidate)])
            .unwrap();
        assert_eq!(prepared.target_page(), 1);
        assert_eq!(prepared.next_state().last_boot_attempt, 13);
        assert_eq!(prepared.next_state().candidate_attempts_started, 1);
        assert_eq!(
            prepared.next_state().in_flight.unwrap().source,
            InFlightSource::Candidate
        );

        let mut io = MemoryControlIo::new();
        io.fail_flush = true;
        assert_eq!(
            commit_boot_attempt_for_test(&mut authority, &prepared, &mut io).unwrap_err(),
            BootStoreError::BootIoFailed
        );
        assert_eq!(authority.state().last_boot_attempt, 12);
    }

    #[test]
    fn exhausted_candidate_falls_back_and_payload_alias_fails_closed() {
        let keys = keys();
        let authority = authority(&keys, 3);
        let last_good = authenticated(&authority, authority.state().last_good.unwrap(), 13);
        let candidate = authenticated(&authority, authority.state().candidate.unwrap(), 13);
        let prepared = authority
            .prepare_boot_attempt([Some(last_good), Some(candidate)])
            .unwrap();
        assert_eq!(
            prepared.next_state().in_flight.unwrap().source,
            InFlightSource::LastGood
        );
        assert_eq!(prepared.next_state().candidate_attempts_started, 3);

        let alias_identity = slot_identity(
            1,
            last_good.identity().generation_sequence(),
            last_good.identity().bundle_digest(),
        );
        let alias = authenticated(&authority, alias_identity, 13);
        assert_eq!(
            authority
                .prepare_boot_attempt([Some(last_good), Some(alias)])
                .unwrap_err(),
            BootStoreError::SlotIdentityAlias
        );
    }

    #[test]
    fn payload_cannot_be_verified_before_durable_inflight_or_against_bad_bytes() {
        let keys = keys();
        let mut control = authority(&keys, 0);
        let candidate = authenticated(&control, control.state().candidate.unwrap(), 13);
        let prepared = control
            .prepare_boot_attempt([
                Some(authenticated(
                    &control,
                    control.state().last_good.unwrap(),
                    13,
                )),
                Some(candidate),
            ])
            .unwrap();
        let not_committed = CommittedBootAttempt {
            state: prepared.next_state(),
            selected: candidate,
        };
        assert_eq!(
            control
                .verify_committed_payload_bytes(not_committed, &[0; 64])
                .unwrap_err(),
            BootStoreError::StaleTransition
        );

        let committed =
            commit_boot_attempt_for_test(&mut control, &prepared, &mut MemoryControlIo::new())
                .unwrap();
        assert_eq!(
            control
                .verify_committed_payload_bytes(committed, &[0; 64])
                .unwrap_err(),
            BootStoreError::SlotAuthenticationFailed
        );
    }

    #[test]
    fn authenticated_header_cannot_cross_machine_policy_authority() {
        let keys = keys();
        let left = authority(&keys, 0);
        let candidate = authenticated(&left, left.state().candidate.unwrap(), 13);
        let last_good = authenticated(&left, left.state().last_good.unwrap(), 13);

        let reordered = [keys[1], keys[0]];
        let right = authority(&reordered, 0);
        assert_ne!(
            left.admitted.policy.policy_digest(),
            right.admitted.policy.policy_digest()
        );
        assert_eq!(
            right
                .prepare_boot_attempt([Some(last_good), Some(candidate)])
                .unwrap_err(),
            BootStoreError::SlotIdentityMismatch
        );
    }

    #[test]
    fn source_closure_preflight_is_effect_free_and_terminal_outcomes_are_disjoint() {
        let keys = keys();
        let mut control = authority(&keys, 0);
        let candidate = authenticated(&control, control.state().candidate.unwrap(), 13);
        let prepared = control
            .prepare_boot_attempt([
                Some(authenticated(
                    &control,
                    control.state().last_good.unwrap(),
                    13,
                )),
                Some(candidate),
            ])
            .unwrap();
        let committed =
            commit_boot_attempt_for_test(&mut control, &prepared, &mut MemoryControlIo::new())
                .unwrap();
        let verified = verified(
            committed.selected().identity(),
            committed.state().last_boot_attempt,
        );
        let seal = BootSourceBufferSeal::from_test_quiesced_reader(
            canonical_platform_resource_digest(machine_resource()),
            verified,
        )
        .unwrap();
        let mut source =
            BootSourceLeaseAuthority::new(canonical_platform_resource_digest(machine_resource()))
                .unwrap();
        let lease = source.mint(committed, seal).unwrap();
        assert_eq!(lease.source_lease_epoch(), 13);

        let prepared_release = source.preflight_materialized(70, [8; 32]).unwrap();
        let expected_release = prepared_release.receipt();
        assert_eq!(source.current_lease(), Some(lease));
        let released = source.commit_materialized(prepared_release);
        assert_eq!(released, expected_release);
        assert_eq!(released.source_lease_epoch(), 13);
        assert_eq!(
            source.preflight_materialized(70, [9; 32]).unwrap_err(),
            BootStoreError::ConflictingSourceClosure
        );
        assert_eq!(
            source.preflight_rolled_back(70, [7; 32]).unwrap_err(),
            BootStoreError::ConflictingSourceClosure
        );

        let rollback_seal = BootSourceBufferSeal::from_test_quiesced_reader(
            canonical_platform_resource_digest(machine_resource()),
            verified,
        )
        .unwrap();
        let mut rollback_source =
            BootSourceLeaseAuthority::new(canonical_platform_resource_digest(machine_resource()))
                .unwrap();
        rollback_source.mint(committed, rollback_seal).unwrap();
        let prepared_rollback = rollback_source.preflight_rolled_back(70, [7; 32]).unwrap();
        let expected_rollback = prepared_rollback.receipt();
        let rolled_back = rollback_source.commit_rolled_back(prepared_rollback);
        assert_eq!(rolled_back, expected_rollback);
        assert_eq!(
            rollback_source
                .preflight_rolled_back(70, [6; 32])
                .unwrap_err(),
            BootStoreError::ConflictingSourceClosure
        );
        assert_eq!(
            rollback_source
                .preflight_materialized(70, [8; 32])
                .unwrap_err(),
            BootStoreError::ConflictingSourceClosure
        );
    }
}
