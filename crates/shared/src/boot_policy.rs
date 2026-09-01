//! Authority-free D125 BootServiceSet machine-policy profile.
//!
//! These values are compile-time allowlist facts, not signed bundle claims, capabilities or
//! runtime receipts. A target authority may use a validated profile to decide whether canonical
//! root bytes match one machine generation; validation alone grants no launch or resource access.

use crate::{
    boot_bundle::MAX_BOOT_ROOTS,
    boot_root::{MAX_INITIAL_HANDLE_ENTRIES, MAX_ROOT_IMAGE_MAPPINGS},
    device_gateway::{
        DeviceClass, DmaDirection, DmaIsolation, PinnedDmaKind, DEVICE_KNOWN_RIGHTS,
        DEVICE_RIGHT_BIND_DMA,
    },
    invocation_policy::{invocation_policy_rules_are_canonical, InvocationPolicyRuleProfile},
    kernel_abi::{BulkBufferProfileKey, DmaWindowProfileKey, ExecutionClass, TrapAbiClass},
    startup_abi::EntryContractId,
};

#[cfg(feature = "boot-handoff")]
use crate::invocation_policy::encode_invocation_policy_rule;

#[cfg(feature = "boot-handoff")]
pub const BOOT_SERVICE_SET_POLICY_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootServiceSetPolicy v6\0";

/// Lower canonical Sv39 user half.  A root's policy window may be any non-empty page-aligned
/// subrange in this half; the machine profile, rather than this ABI crate, chooses the subrange.
pub const SV39_USER_HALF_START: u64 = 0;
pub const SV39_USER_HALF_END: u64 = 1 << 38;
pub const ROOT_LAYOUT_PAGE_BYTES: u64 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineEndpointPolicyProfile {
    pub operation_set_id: u64,
    pub invocation_policy_id: u64,
    pub trampoline_id: u64,
    /// Complete machine-owned canonical rule set. Machine manifests are compile-time immutable,
    /// so the profile deliberately borrows only static records.
    pub rules: &'static [InvocationPolicyRuleProfile],
}

impl MachineEndpointPolicyProfile {
    pub const fn is_well_formed(self) -> bool {
        self.operation_set_id != 0
            && self.invocation_policy_id != 0
            && self.trampoline_id != 0
            && invocation_policy_rules_are_canonical(self.rules)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineFacetPolicyProfile {
    pub operation_set_id: u64,
    pub facet_policy_id: u64,
}

/// Machine-owned half of one boot driver DeviceHandle publication.
///
/// The signed InitialHandlePlan fixes the symbolic resource key, interface and grant ceiling.
/// This profile independently selects an exact platform-resource identity and constrains the
/// physical class/isolation accepted from Frozen HiveBase inventory. It is not a lease, device
/// handle or runtime PhysicalDeviceId.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineDevicePolicyProfile {
    pub platform_resource_digest: [u8; 32],
    pub device_class: DeviceClass,
    pub isolation: DmaIsolation,
    pub grant_rights: u64,
    pub activation_policy_revision: u64,
    /// First physical LBA in the single normal-data suffix for a Block device. Zero for every
    /// other device class. This is derived from the D125 manifest, never from disk bytes.
    pub normal_block_start_lba: u64,
    /// Manifest-approved logical block bytes paired with `normal_block_start_lba`.
    pub logical_block_bytes: u32,
}

impl MachineDevicePolicyProfile {
    pub const fn is_well_formed(self) -> bool {
        let block_namespace_is_canonical = match self.device_class {
            DeviceClass::Block => {
                self.normal_block_start_lba != 0
                    && self.logical_block_bytes >= 512
                    && self.logical_block_bytes <= 4096
                    && self.logical_block_bytes.is_power_of_two()
            }
            _ => self.normal_block_start_lba == 0 && self.logical_block_bytes == 0,
        };
        !digest_is_zero(&self.platform_resource_digest)
            && self.grant_rights != 0
            && self.grant_rights & !DEVICE_KNOWN_RIGHTS == 0
            && self.activation_policy_revision != 0
            && block_namespace_is_canonical
    }
}

impl MachineFacetPolicyProfile {
    pub const fn is_well_formed(self) -> bool {
        self.operation_set_id != 0 && self.facet_policy_id != 0
    }
}

/// Non-disk publication behavior attached to one exact `(InitialHandlePlanDigest, index)`.
///
/// The complete signed [`crate::boot_root::InitialHandleIntent`] is deliberately not duplicated
/// here. The semantic verifier still parses and validates it from authenticated bytes, then uses
/// this profile only for the machine-owned behavior that cannot come from disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachineHandlePublicationProfile {
    None,
    Endpoint(&'static MachineEndpointPolicyProfile),
    MachineFacet(MachineFacetPolicyProfile),
    Device(MachineDevicePolicyProfile),
}

impl MachineHandlePublicationProfile {
    const fn is_well_formed(self) -> bool {
        match self {
            Self::None => true,
            Self::Endpoint(profile) => profile.is_well_formed(),
            Self::MachineFacet(profile) => profile.is_well_formed(),
            Self::Device(profile) => profile.is_well_formed(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineInitialHandlePolicy {
    pub initial_handle_plan_digest: [u8; 32],
    pub handle_index: u32,
    pub deadline_window_ticks: u64,
    pub publication: MachineHandlePublicationProfile,
}

impl MachineInitialHandlePolicy {
    const fn is_well_formed(self) -> bool {
        !digest_is_zero(&self.initial_handle_plan_digest)
            && self.handle_index < MAX_INITIAL_HANDLE_ENTRIES as u32
            && self.deadline_window_ticks != 0
            && self.publication.is_well_formed()
    }
}

/// Machine-owned approval for one exact boot-resident driver DMA window.
///
/// Root/package/image-plan and charge identities are inherited from the containing root profile;
/// repeating them here would create two authorities for the same fact. Revision 1 always denotes
/// the complete mapping and exactly one generation-local Buffer object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineDriverDmaWindowProfile {
    pub profile_key: DmaWindowProfileKey,
    pub mapping_index: u32,
    pub page_count: u32,
    pub kind: PinnedDmaKind,
    pub allowed_direction: DmaDirection,
    pub buffer_operation_budget: u64,
    pub buffer_deadline_window_ticks: u64,
}

impl MachineDriverDmaWindowProfile {
    fn is_well_formed(self) -> bool {
        self.mapping_index < MAX_ROOT_IMAGE_MAPPINGS as u32
            && self.page_count != 0
            && self.kind == PinnedDmaKind::DriverPrivateBounce
            && self.buffer_operation_budget != 0
            && self.buffer_deadline_window_ticks != 0
    }
}

/// Endpoint-bound custody mode for one ordinary bulk Buffer profile.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachineBulkBufferMode {
    ReadBorrowed = 1,
    WriteTransferred = 2,
}

/// Machine-owned approval for one boot-resident ordinary bulk Buffer window.
///
/// The owner mapping and exact Endpoint client are selectors into the same root's authenticated
/// RootImagePlan and InitialHandlePlan. The provider identity is therefore derived, not copied
/// into this profile or supplied by a caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineBulkBufferWindowProfile {
    pub profile_key: BulkBufferProfileKey,
    pub owner_mapping_index: u32,
    pub endpoint_client_slot: u32,
    pub page_count: u32,
    pub mode: MachineBulkBufferMode,
    pub buffer_operation_budget: u64,
    pub buffer_deadline_window_ticks: u64,
}

impl MachineBulkBufferWindowProfile {
    fn is_well_formed(self) -> bool {
        self.owner_mapping_index < MAX_ROOT_IMAGE_MAPPINGS as u32
            && self.endpoint_client_slot < MAX_INITIAL_HANDLE_ENTRIES as u32
            && self.page_count != 0
            && self.buffer_operation_budget != 0
            && self.buffer_deadline_window_ticks != 0
    }
}

/// Exact machine allowlist facts for one root at its canonical root-table index.
#[derive(Clone, Copy, Debug)]
pub struct MachineBootRootProfile<'handles> {
    pub root_role_id: u64,
    pub direct_dependency_mask: u16,
    pub pm_genesis: bool,
    pub memory_handoff_recipient: bool,
    pub root_image_plan_digest: [u8; 32],
    pub execution_context_digest: [u8; 32],
    pub initial_handle_plan_digest: [u8; 32],
    pub root_image_bytes_digest: [u8; 32],
    pub package_revision_digest: [u8; 32],
    /// Exact machine-approved ReadyContract for this root. A root is not ready merely because it
    /// reports any non-zero digest; the lifecycle fact must equal this value.
    pub ready_contract_digest: [u8; 32],
    pub entry_contract: EntryContractId,
    pub execution_class: ExecutionClass,
    pub kernel_abi_revision: u32,
    pub trap_abi_class: TrapAbiClass,
    pub startup_abi_revision: u16,
    pub loader_policy_revision: u32,
    pub system_workspace_id: u64,
    pub workspace_generation: u32,
    pub identity_policy_revision: u32,
    pub charge_policy_revision: u32,
    pub grant_policy_revision: u32,
    pub initial_handle_count: u32,
    pub launch_timeout_ticks: u64,
    /// Per-root address-space placement window.  This is policy, not a runtime reservation.
    pub layout_window_start: u64,
    pub layout_window_end: u64,
    /// Maximum random stack padding, in bytes; the layout algorithm samples 16-byte slots.
    pub max_stack_random_padding: u64,
    pub initial_handles: &'handles [MachineInitialHandlePolicy],
    pub driver_dma_windows: &'handles [MachineDriverDmaWindowProfile],
    pub bulk_buffer_windows: &'handles [MachineBulkBufferWindowProfile],
}

impl MachineBootRootProfile<'_> {
    fn is_well_formed(self) -> bool {
        if self.root_role_id == 0
            || digest_is_zero(&self.root_image_plan_digest)
            || digest_is_zero(&self.execution_context_digest)
            || digest_is_zero(&self.initial_handle_plan_digest)
            || digest_is_zero(&self.root_image_bytes_digest)
            || digest_is_zero(&self.package_revision_digest)
            || digest_is_zero(&self.ready_contract_digest)
            || self.execution_class != ExecutionClass::NativeRv64Integer
            || self.kernel_abi_revision == 0
            || self.startup_abi_revision == 0
            || self.loader_policy_revision == 0
            || self.system_workspace_id == 0
            || self.workspace_generation == 0
            || self.identity_policy_revision == 0
            || self.charge_policy_revision == 0
            || self.grant_policy_revision == 0
            || self.initial_handle_count as usize != self.initial_handles.len()
            || self.initial_handles.len() > MAX_INITIAL_HANDLE_ENTRIES
            || self.launch_timeout_ticks == 0
            || !layout_window_is_well_formed(
                self.layout_window_start,
                self.layout_window_end,
                self.max_stack_random_padding,
            )
        {
            return false;
        }
        let mut device_publications = 0usize;
        let mut dma_capable_device_publications = 0usize;
        for (index, handle) in self.initial_handles.iter().copied().enumerate() {
            if !handle.is_well_formed()
                || handle.handle_index != index as u32
                || !digest_equal(
                    &handle.initial_handle_plan_digest,
                    &self.initial_handle_plan_digest,
                )
            {
                return false;
            }
            if matches!(
                handle.publication,
                MachineHandlePublicationProfile::Device(_)
            ) {
                device_publications += 1;
                if matches!(
                    handle.publication,
                    MachineHandlePublicationProfile::Device(profile)
                        if profile.grant_rights & DEVICE_RIGHT_BIND_DMA != 0
                ) {
                    dma_capable_device_publications += 1;
                }
                if device_publications > 1 {
                    return false;
                }
            }
        }
        let mut previous_profile_key = 0u64;
        for (index, profile) in self.driver_dma_windows.iter().copied().enumerate() {
            if !profile.is_well_formed()
                || (index != 0 && profile.profile_key.raw() <= previous_profile_key)
                || self.driver_dma_windows[..index]
                    .iter()
                    .any(|previous| previous.mapping_index == profile.mapping_index)
            {
                return false;
            }
            previous_profile_key = profile.profile_key.raw();
        }
        if !self.driver_dma_windows.is_empty()
            && (self.pm_genesis
                || self.memory_handoff_recipient
                || device_publications != 1
                || dma_capable_device_publications != 1)
        {
            return false;
        }
        let mut previous_bulk_profile_key = 0u64;
        for (index, profile) in self.bulk_buffer_windows.iter().copied().enumerate() {
            if !profile.is_well_formed()
                || (index != 0 && profile.profile_key.raw() <= previous_bulk_profile_key)
                || self.bulk_buffer_windows[..index]
                    .iter()
                    .any(|previous| previous.owner_mapping_index == profile.owner_mapping_index)
                || self
                    .driver_dma_windows
                    .iter()
                    .any(|dma| dma.mapping_index == profile.owner_mapping_index)
            {
                return false;
            }
            previous_bulk_profile_key = profile.profile_key.raw();
        }
        if !self.bulk_buffer_windows.is_empty()
            && (self.pm_genesis || self.memory_handoff_recipient)
        {
            return false;
        }
        true
    }
}

/// Validated canonical root order and exact machine-policy allowlist for one generation.
#[derive(Clone, Copy, Debug)]
pub struct BootServiceSetPolicyProfile<'profile> {
    roots: &'profile [MachineBootRootProfile<'profile>],
    pm_root_index: u32,
    memory_handoff_root_index: u32,
}

impl<'profile> BootServiceSetPolicyProfile<'profile> {
    pub fn new(roots: &'profile [MachineBootRootProfile<'profile>]) -> Option<Self> {
        if roots.is_empty() || roots.len() > MAX_BOOT_ROOTS {
            return None;
        }
        let system_workspace_id = roots[0].system_workspace_id;
        let workspace_generation = roots[0].workspace_generation;
        let mut pm_root_index = None;
        let mut memory_handoff_root_index = None;
        for (index, root) in roots.iter().copied().enumerate() {
            let allowed_dependency_bits = if index == 0 { 0 } else { (1u16 << index) - 1 };
            if !root.is_well_formed()
                || root.system_workspace_id != system_workspace_id
                || root.workspace_generation != workspace_generation
                || root.direct_dependency_mask & !allowed_dependency_bits != 0
                || roots[..index]
                    .iter()
                    .any(|previous| previous.root_role_id == root.root_role_id)
                || (root.pm_genesis || root.memory_handoff_recipient)
                    && root.initial_handles.iter().any(|handle| {
                        matches!(
                            handle.publication,
                            MachineHandlePublicationProfile::Device(_)
                        )
                    })
            {
                return None;
            }
            if root.pm_genesis {
                if index != 0 || pm_root_index.replace(index as u32).is_some() {
                    return None;
                }
            }
            if root.memory_handoff_recipient
                && memory_handoff_root_index.replace(index as u32).is_some()
            {
                return None;
            }
        }
        let pm_root_index = pm_root_index?;
        let memory_handoff_root_index = memory_handoff_root_index?;
        if pm_root_index == memory_handoff_root_index {
            return None;
        }
        Some(Self {
            roots,
            pm_root_index,
            memory_handoff_root_index,
        })
    }

    pub const fn roots(self) -> &'profile [MachineBootRootProfile<'profile>] {
        self.roots
    }

    pub fn root(self, index: usize) -> Option<MachineBootRootProfile<'profile>> {
        self.roots.get(index).copied()
    }

    pub const fn pm_root_index(self) -> u32 {
        self.pm_root_index
    }

    pub const fn memory_handoff_root_index(self) -> u32 {
        self.memory_handoff_root_index
    }

    #[cfg(feature = "boot-handoff")]
    pub fn policy_digest(self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(BOOT_SERVICE_SET_POLICY_DIGEST_DOMAIN);
        hasher.update(&(self.roots.len() as u32).to_le_bytes());
        for (root_index, root) in self.roots.iter().copied().enumerate() {
            hasher.update(&(root_index as u32).to_le_bytes());
            hasher.update(&root.root_role_id.to_le_bytes());
            hasher.update(&root.direct_dependency_mask.to_le_bytes());
            hasher.update(&[root.pm_genesis as u8, root.memory_handoff_recipient as u8]);
            hasher.update(&root.root_image_plan_digest);
            hasher.update(&root.execution_context_digest);
            hasher.update(&root.initial_handle_plan_digest);
            hasher.update(&root.root_image_bytes_digest);
            hasher.update(&root.package_revision_digest);
            hasher.update(&root.ready_contract_digest);
            hasher.update(&root.entry_contract.bytes());
            hasher.update(&(root.execution_class as u32).to_le_bytes());
            hasher.update(&root.kernel_abi_revision.to_le_bytes());
            hasher.update(&(root.trap_abi_class as u16).to_le_bytes());
            hasher.update(&root.startup_abi_revision.to_le_bytes());
            hasher.update(&root.loader_policy_revision.to_le_bytes());
            hasher.update(&root.system_workspace_id.to_le_bytes());
            hasher.update(&root.workspace_generation.to_le_bytes());
            hasher.update(&root.identity_policy_revision.to_le_bytes());
            hasher.update(&root.charge_policy_revision.to_le_bytes());
            hasher.update(&root.grant_policy_revision.to_le_bytes());
            hasher.update(&root.initial_handle_count.to_le_bytes());
            hasher.update(&root.launch_timeout_ticks.to_le_bytes());
            hasher.update(&root.layout_window_start.to_le_bytes());
            hasher.update(&root.layout_window_end.to_le_bytes());
            hasher.update(&root.max_stack_random_padding.to_le_bytes());
            for handle in root.initial_handles {
                hasher.update(&handle.initial_handle_plan_digest);
                hasher.update(&handle.handle_index.to_le_bytes());
                hasher.update(&handle.deadline_window_ticks.to_le_bytes());
                match handle.publication {
                    MachineHandlePublicationProfile::None => {
                        hasher.update(&[0]);
                    }
                    MachineHandlePublicationProfile::Endpoint(profile) => {
                        hasher.update(&[1]);
                        hasher.update(&profile.operation_set_id.to_le_bytes());
                        hasher.update(&profile.invocation_policy_id.to_le_bytes());
                        hasher.update(&profile.trampoline_id.to_le_bytes());
                        hasher.update(&(profile.rules.len() as u32).to_le_bytes());
                        for rule in profile.rules {
                            let encoded = encode_invocation_policy_rule(*rule)
                                .expect("validated machine endpoint rule must encode");
                            hasher.update(&encoded);
                        }
                    }
                    MachineHandlePublicationProfile::MachineFacet(profile) => {
                        hasher.update(&[2]);
                        hasher.update(&profile.operation_set_id.to_le_bytes());
                        hasher.update(&profile.facet_policy_id.to_le_bytes());
                    }
                    MachineHandlePublicationProfile::Device(profile) => {
                        hasher.update(&[3]);
                        hasher.update(&profile.platform_resource_digest);
                        hasher.update(&(profile.device_class as u16).to_le_bytes());
                        hasher.update(&(profile.isolation as u16).to_le_bytes());
                        hasher.update(&profile.grant_rights.to_le_bytes());
                        hasher.update(&profile.activation_policy_revision.to_le_bytes());
                        hasher.update(&profile.normal_block_start_lba.to_le_bytes());
                        hasher.update(&profile.logical_block_bytes.to_le_bytes());
                    }
                }
            }
            hasher.update(&(root.driver_dma_windows.len() as u32).to_le_bytes());
            for profile in root.driver_dma_windows {
                hasher.update(&profile.profile_key.raw().to_le_bytes());
                hasher.update(&profile.mapping_index.to_le_bytes());
                hasher.update(&profile.page_count.to_le_bytes());
                hasher.update(&[profile.kind as u8]);
                hasher.update(&[profile.allowed_direction as u8]);
                hasher.update(&profile.buffer_operation_budget.to_le_bytes());
                hasher.update(&profile.buffer_deadline_window_ticks.to_le_bytes());
            }
            hasher.update(&(root.bulk_buffer_windows.len() as u32).to_le_bytes());
            for profile in root.bulk_buffer_windows {
                hasher.update(&profile.profile_key.raw().to_le_bytes());
                hasher.update(&profile.owner_mapping_index.to_le_bytes());
                hasher.update(&profile.endpoint_client_slot.to_le_bytes());
                hasher.update(&profile.page_count.to_le_bytes());
                hasher.update(&[profile.mode as u8]);
                hasher.update(&profile.buffer_operation_budget.to_le_bytes());
                hasher.update(&profile.buffer_deadline_window_ticks.to_le_bytes());
            }
        }
        *hasher.finalize().as_bytes()
    }
}

const fn layout_window_is_well_formed(start: u64, end: u64, max_stack_random_padding: u64) -> bool {
    start >= SV39_USER_HALF_START
        && end <= SV39_USER_HALF_END
        && start < end
        && start & (ROOT_LAYOUT_PAGE_BYTES - 1) == 0
        && end & (ROOT_LAYOUT_PAGE_BYTES - 1) == 0
        && max_stack_random_padding != 0
        && max_stack_random_padding & 15 == 0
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
    extern crate std;

    use super::*;
    use crate::{
        invocation_policy::{
            BulkTerminalDisposition, InvocationBudgetProfile, InvocationCallKind,
            InvocationPolicyDecisionProfile,
        },
        kernel_abi::{InvokeMode, OperationId},
    };

    const ENTRY: EntryContractId = EntryContractId::new([0xC3; 16]).unwrap();
    const HANDLES: [MachineInitialHandlePolicy; 1] = [MachineInitialHandlePolicy {
        initial_handle_plan_digest: [3; 32],
        handle_index: 0,
        deadline_window_ticks: 10,
        publication: MachineHandlePublicationProfile::None,
    }];
    const ENDPOINT_RULES: [InvocationPolicyRuleProfile; 1] = [InvocationPolicyRuleProfile {
        operation: OperationId(1),
        mode: InvokeMode::Start,
        call_kind: InvocationCallKind::Own,
        minimum_inline_words: 0,
        maximum_inline_words: 1,
        minimum_descriptor_words: 0,
        maximum_descriptor_words: 0,
        attachment_count: 0,
        attachments: InvocationPolicyRuleProfile::empty_attachments(),
        decision: InvocationPolicyDecisionProfile {
            operation_units: 1,
            maximum_call_ticks: 10,
            reservation: InvocationBudgetProfile::new(1, 0, 0, 0),
            per_origin_outstanding_limit: 1,
            per_origin_budget_limit: InvocationBudgetProfile::new(1, 0, 0, 0),
            maximum_delegation_depth: 0,
            bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
        },
    }];
    const CHANGED_ENDPOINT_RULES: [InvocationPolicyRuleProfile; 1] = {
        let mut rules = ENDPOINT_RULES;
        rules[0].decision.maximum_call_ticks = 11;
        rules
    };
    const ENDPOINT_PROFILE: MachineEndpointPolicyProfile = MachineEndpointPolicyProfile {
        operation_set_id: 1,
        invocation_policy_id: 2,
        trampoline_id: 3,
        rules: &ENDPOINT_RULES,
    };
    const EMPTY_ENDPOINT_PROFILE: MachineEndpointPolicyProfile = MachineEndpointPolicyProfile {
        rules: &[],
        ..ENDPOINT_PROFILE
    };
    const CHANGED_ENDPOINT_PROFILE: MachineEndpointPolicyProfile = MachineEndpointPolicyProfile {
        rules: &CHANGED_ENDPOINT_RULES,
        ..ENDPOINT_PROFILE
    };

    fn root(role: u64, dependency: u16, pm: bool, mm: bool) -> MachineBootRootProfile<'static> {
        MachineBootRootProfile {
            root_role_id: role,
            direct_dependency_mask: dependency,
            pm_genesis: pm,
            memory_handoff_recipient: mm,
            root_image_plan_digest: [1; 32],
            execution_context_digest: [2; 32],
            initial_handle_plan_digest: [3; 32],
            root_image_bytes_digest: [4; 32],
            package_revision_digest: [5; 32],
            ready_contract_digest: [6; 32],
            entry_contract: ENTRY,
            execution_class: ExecutionClass::NativeRv64Integer,
            kernel_abi_revision: crate::kernel_abi::KERNEL_ABI_REVISION,
            trap_abi_class: TrapAbiClass::ScriptOsNative,
            startup_abi_revision: 1,
            loader_policy_revision: 1,
            system_workspace_id: 1,
            workspace_generation: 1,
            identity_policy_revision: 1,
            charge_policy_revision: 1,
            grant_policy_revision: 1,
            initial_handle_count: 1,
            launch_timeout_ticks: 100,
            layout_window_start: 0x4000_0000,
            layout_window_end: 0x8000_0000,
            max_stack_random_padding: 0x100,
            initial_handles: &HANDLES,
            driver_dma_windows: &[],
            bulk_buffer_windows: &[],
        }
    }

    #[test]
    fn canonical_topological_profile_is_exact_and_digest_bound() {
        let roots = [root(1, 0, true, false), root(2, 1, false, true)];
        let profile = BootServiceSetPolicyProfile::new(&roots).unwrap();
        assert_eq!(profile.pm_root_index(), 0);
        assert_eq!(profile.memory_handoff_root_index(), 1);
        #[cfg(feature = "boot-handoff")]
        {
            assert_ne!(profile.policy_digest(), [0; 32]);

            let mut changed = roots;
            changed[1].launch_timeout_ticks += 1;
            assert_ne!(
                BootServiceSetPolicyProfile::new(&changed)
                    .unwrap()
                    .policy_digest(),
                profile.policy_digest()
            );

            let mut changed_layout = roots;
            changed_layout[1].layout_window_start += ROOT_LAYOUT_PAGE_BYTES;
            assert_ne!(
                BootServiceSetPolicyProfile::new(&changed_layout)
                    .unwrap()
                    .policy_digest(),
                profile.policy_digest()
            );

            let mut changed_ready = roots;
            changed_ready[1].ready_contract_digest[0] ^= 1;
            assert_ne!(
                BootServiceSetPolicyProfile::new(&changed_ready)
                    .unwrap()
                    .policy_digest(),
                profile.policy_digest()
            );
        }
    }

    #[test]
    fn root_layout_policy_is_page_aligned_bounded_and_padded() {
        let roots = [root(1, 0, true, false), root(2, 1, false, true)];
        assert!(BootServiceSetPolicyProfile::new(&roots).is_some());

        for (field, value) in [
            (0u8, SV39_USER_HALF_END),
            (1u8, SV39_USER_HALF_END + ROOT_LAYOUT_PAGE_BYTES),
            (2u8, 0x4000_0000 + 1),
            (3u8, 0),
            (4u8, 15),
        ] {
            let mut changed = roots;
            match field {
                0 => changed[1].layout_window_start = value,
                1 => changed[1].layout_window_end = value,
                2 => changed[1].layout_window_start = value,
                3 | 4 => changed[1].max_stack_random_padding = value,
                _ => unreachable!(),
            }
            assert!(BootServiceSetPolicyProfile::new(&changed).is_none());
        }
    }

    #[test]
    fn duplicate_roles_forward_edges_and_ambiguous_roots_fail_closed() {
        assert!(BootServiceSetPolicyProfile::new(&[
            root(1, 0, true, false),
            root(1, 1, false, true),
        ])
        .is_none());
        assert!(BootServiceSetPolicyProfile::new(&[
            root(1, 0, true, false),
            root(2, 2, false, true),
        ])
        .is_none());
        assert!(BootServiceSetPolicyProfile::new(&[
            root(1, 0, true, true),
            root(2, 1, false, false),
        ])
        .is_none());
    }

    #[test]
    fn roots_must_share_one_system_workspace_generation() {
        let roots = [root(1, 0, true, false), root(2, 1, false, true)];
        assert!(BootServiceSetPolicyProfile::new(&roots).is_some());

        let mut changed_workspace_id = roots;
        changed_workspace_id[1].system_workspace_id += 1;
        assert!(BootServiceSetPolicyProfile::new(&changed_workspace_id).is_none());

        let mut changed_generation = roots;
        changed_generation[1].workspace_generation += 1;
        assert!(BootServiceSetPolicyProfile::new(&changed_generation).is_none());
    }

    #[test]
    fn device_publication_binds_machine_resource_class_isolation_and_rights() {
        let device = MachineDevicePolicyProfile {
            platform_resource_digest: [0xD3; 32],
            device_class: DeviceClass::Block,
            isolation: DmaIsolation::NoIommuBounce,
            grant_rights: crate::device_gateway::DEVICE_RIGHT_MAP_MMIO
                | crate::device_gateway::DEVICE_RIGHT_BIND_DMA
                | crate::device_gateway::DEVICE_RIGHT_CONTROL,
            activation_policy_revision: 1,
            normal_block_start_lba: 64,
            logical_block_bytes: 512,
        };
        let handles = [MachineInitialHandlePolicy {
            initial_handle_plan_digest: [3; 32],
            handle_index: 0,
            deadline_window_ticks: 10,
            publication: MachineHandlePublicationProfile::Device(device),
        }];
        let mut roots = [
            root(1, 0, true, false),
            root(2, 1, false, true),
            root(3, 2, false, false),
        ];
        roots[2].initial_handles = &handles;
        roots[2].initial_handle_count = 1;
        let profile = BootServiceSetPolicyProfile::new(&roots).unwrap();
        assert_eq!(profile.root(2).unwrap().initial_handles, &handles);
        #[cfg(feature = "boot-handoff")]
        {
            let first = profile.policy_digest();
            let mut changed_device = device;
            changed_device.platform_resource_digest[0] ^= 1;
            let changed_handles = [MachineInitialHandlePolicy {
                publication: MachineHandlePublicationProfile::Device(changed_device),
                ..handles[0]
            }];
            let mut changed_roots = roots;
            changed_roots[2].initial_handles = &changed_handles;
            assert_ne!(
                first,
                BootServiceSetPolicyProfile::new(&changed_roots)
                    .unwrap()
                    .policy_digest()
            );
        }

        let zero_handles = [MachineInitialHandlePolicy {
            publication: MachineHandlePublicationProfile::Device(MachineDevicePolicyProfile {
                platform_resource_digest: [0; 32],
                ..device
            }),
            ..handles[0]
        }];
        let mut zero_roots = roots;
        zero_roots[2].initial_handles = &zero_handles;
        assert!(BootServiceSetPolicyProfile::new(&zero_roots).is_none());

        let mut privileged_roots = roots;
        privileged_roots[2].initial_handles = &HANDLES;
        privileged_roots[1].initial_handles = &handles;
        assert!(BootServiceSetPolicyProfile::new(&privileged_roots).is_none());

        let two_handles = [
            handles[0],
            MachineInitialHandlePolicy {
                handle_index: 1,
                ..handles[0]
            },
        ];
        let mut duplicate_device_roots = roots;
        duplicate_device_roots[2].initial_handles = &two_handles;
        duplicate_device_roots[2].initial_handle_count = 2;
        assert!(BootServiceSetPolicyProfile::new(&duplicate_device_roots).is_none());
    }

    #[test]
    fn driver_dma_profiles_are_canonical_device_bound_and_digest_exact() {
        let device = MachineDevicePolicyProfile {
            platform_resource_digest: [0xD3; 32],
            device_class: DeviceClass::Block,
            isolation: DmaIsolation::NoIommuBounce,
            grant_rights: crate::device_gateway::DEVICE_RIGHT_BIND_DMA,
            activation_policy_revision: 1,
            normal_block_start_lba: 64,
            logical_block_bytes: 512,
        };
        let handles = [MachineInitialHandlePolicy {
            initial_handle_plan_digest: [3; 32],
            handle_index: 0,
            deadline_window_ticks: 10,
            publication: MachineHandlePublicationProfile::Device(device),
        }];
        let windows = [MachineDriverDmaWindowProfile {
            profile_key: DmaWindowProfileKey::new(7).unwrap(),
            mapping_index: 2,
            page_count: 4,
            kind: PinnedDmaKind::DriverPrivateBounce,
            allowed_direction: DmaDirection::Bidirectional,
            buffer_operation_budget: 8,
            buffer_deadline_window_ticks: 20,
        }];
        let mut roots = [
            root(1, 0, true, false),
            root(2, 1, false, true),
            root(3, 2, false, false),
        ];
        roots[2].initial_handles = &handles;
        roots[2].driver_dma_windows = &windows;
        let profile = BootServiceSetPolicyProfile::new(&roots).unwrap();
        assert_eq!(profile.root(2).unwrap().driver_dma_windows, &windows);

        #[cfg(feature = "boot-handoff")]
        {
            let mut changed_windows = windows;
            changed_windows[0].buffer_operation_budget += 1;
            let mut changed_roots = roots;
            changed_roots[2].driver_dma_windows = &changed_windows;
            assert_ne!(
                profile.policy_digest(),
                BootServiceSetPolicyProfile::new(&changed_roots)
                    .unwrap()
                    .policy_digest()
            );
        }

        let mut missing_device = roots;
        missing_device[2].initial_handles = &HANDLES;
        assert!(BootServiceSetPolicyProfile::new(&missing_device).is_none());

        let non_dma_handles = [MachineInitialHandlePolicy {
            publication: MachineHandlePublicationProfile::Device(MachineDevicePolicyProfile {
                grant_rights: crate::device_gateway::DEVICE_RIGHT_MAP_MMIO,
                ..device
            }),
            ..handles[0]
        }];
        let mut non_dma_roots = roots;
        non_dma_roots[2].initial_handles = &non_dma_handles;
        assert!(BootServiceSetPolicyProfile::new(&non_dma_roots).is_none());

        let duplicate_mapping = [
            windows[0],
            MachineDriverDmaWindowProfile {
                profile_key: DmaWindowProfileKey::new(8).unwrap(),
                ..windows[0]
            },
        ];
        let mut duplicate_roots = roots;
        duplicate_roots[2].driver_dma_windows = &duplicate_mapping;
        assert!(BootServiceSetPolicyProfile::new(&duplicate_roots).is_none());

        let noncanonical_order = [
            MachineDriverDmaWindowProfile {
                profile_key: DmaWindowProfileKey::new(8).unwrap(),
                mapping_index: 3,
                ..windows[0]
            },
            windows[0],
        ];
        let mut noncanonical_roots = roots;
        noncanonical_roots[2].driver_dma_windows = &noncanonical_order;
        assert!(BootServiceSetPolicyProfile::new(&noncanonical_roots).is_none());

        let mut privileged = roots;
        privileged[1].driver_dma_windows = &windows;
        assert!(BootServiceSetPolicyProfile::new(&privileged).is_none());

        let mut invalid_kind = windows;
        invalid_kind[0].kind = PinnedDmaKind::TransferredBuffer;
        let mut invalid_roots = roots;
        invalid_roots[2].driver_dma_windows = &invalid_kind;
        assert!(BootServiceSetPolicyProfile::new(&invalid_roots).is_none());

        let bulk_collision = [MachineBulkBufferWindowProfile {
            profile_key: BulkBufferProfileKey::new(31).unwrap(),
            owner_mapping_index: windows[0].mapping_index,
            endpoint_client_slot: 0,
            page_count: 1,
            mode: MachineBulkBufferMode::ReadBorrowed,
            buffer_operation_budget: 1,
            buffer_deadline_window_ticks: 10,
        }];
        let mut collision_roots = roots;
        collision_roots[2].bulk_buffer_windows = &bulk_collision;
        assert!(BootServiceSetPolicyProfile::new(&collision_roots).is_none());
    }

    #[test]
    fn ordinary_bulk_profiles_are_canonical_digest_bound_and_non_privileged() {
        let windows = [
            MachineBulkBufferWindowProfile {
                profile_key: BulkBufferProfileKey::new(7).unwrap(),
                owner_mapping_index: 2,
                endpoint_client_slot: 0,
                page_count: 4,
                mode: MachineBulkBufferMode::WriteTransferred,
                buffer_operation_budget: 8,
                buffer_deadline_window_ticks: 20,
            },
            MachineBulkBufferWindowProfile {
                profile_key: BulkBufferProfileKey::new(8).unwrap(),
                owner_mapping_index: 3,
                endpoint_client_slot: 0,
                page_count: 4,
                mode: MachineBulkBufferMode::ReadBorrowed,
                buffer_operation_budget: 8,
                buffer_deadline_window_ticks: 20,
            },
        ];
        let mut roots = [
            root(1, 0, true, false),
            root(2, 1, false, true),
            root(3, 2, false, false),
        ];
        roots[2].bulk_buffer_windows = &windows;
        let profile = BootServiceSetPolicyProfile::new(&roots).unwrap();
        assert_eq!(profile.root(2).unwrap().bulk_buffer_windows, &windows);

        #[cfg(feature = "boot-handoff")]
        {
            let mut changed_windows = windows;
            changed_windows[0].buffer_operation_budget += 1;
            let mut changed_roots = roots;
            changed_roots[2].bulk_buffer_windows = &changed_windows;
            assert_ne!(
                profile.policy_digest(),
                BootServiceSetPolicyProfile::new(&changed_roots)
                    .unwrap()
                    .policy_digest()
            );
        }

        let duplicate_mapping = [
            windows[0],
            MachineBulkBufferWindowProfile {
                profile_key: BulkBufferProfileKey::new(9).unwrap(),
                ..windows[0]
            },
        ];
        let mut duplicate_roots = roots;
        duplicate_roots[2].bulk_buffer_windows = &duplicate_mapping;
        assert!(BootServiceSetPolicyProfile::new(&duplicate_roots).is_none());

        let noncanonical = [windows[1], windows[0]];
        let mut noncanonical_roots = roots;
        noncanonical_roots[2].bulk_buffer_windows = &noncanonical;
        assert!(BootServiceSetPolicyProfile::new(&noncanonical_roots).is_none());

        let mut pm = roots;
        pm[0].bulk_buffer_windows = &windows;
        assert!(BootServiceSetPolicyProfile::new(&pm).is_none());
        let mut mm = roots;
        mm[1].bulk_buffer_windows = &windows;
        assert!(BootServiceSetPolicyProfile::new(&mm).is_none());
    }

    #[test]
    fn endpoint_publication_requires_and_digests_complete_rules() {
        let endpoint_handles = [MachineInitialHandlePolicy {
            publication: MachineHandlePublicationProfile::Endpoint(&ENDPOINT_PROFILE),
            ..HANDLES[0]
        }];
        let mut roots = [root(1, 0, true, false), root(2, 1, false, true)];
        roots[0].initial_handles = &endpoint_handles;
        let profile = BootServiceSetPolicyProfile::new(&roots).unwrap();
        assert_eq!(profile.root(0).unwrap().initial_handles, &endpoint_handles);

        let empty_handles = [MachineInitialHandlePolicy {
            publication: MachineHandlePublicationProfile::Endpoint(&EMPTY_ENDPOINT_PROFILE),
            ..HANDLES[0]
        }];
        let mut empty_roots = roots;
        empty_roots[0].initial_handles = &empty_handles;
        assert!(BootServiceSetPolicyProfile::new(&empty_roots).is_none());

        #[cfg(feature = "boot-handoff")]
        {
            let changed_handles = [MachineInitialHandlePolicy {
                publication: MachineHandlePublicationProfile::Endpoint(&CHANGED_ENDPOINT_PROFILE),
                ..HANDLES[0]
            }];
            let mut changed_roots = roots;
            changed_roots[0].initial_handles = &changed_handles;
            assert_ne!(
                profile.policy_digest(),
                BootServiceSetPolicyProfile::new(&changed_roots)
                    .unwrap()
                    .policy_digest()
            );
        }
    }
}
