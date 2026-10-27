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
    raw_store::RawStoreDomainId,
    raw_store_service::{raw_store_operation_mask_is_canonical, RawStoreBootDomainBinding},
    resource_policy::MemoryPageLimits,
    startup_abi::EntryContractId,
};

#[cfg(feature = "boot-handoff")]
use crate::invocation_policy::encode_invocation_policy_rule;

#[cfg(feature = "boot-handoff")]
pub const BOOT_SERVICE_SET_POLICY_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootServiceSetPolicy v6\0";

#[cfg(feature = "boot-handoff")]
pub const BOOT_SERVICE_SET_MEMORY_POLICY_DIGEST_DOMAIN: &[u8] =
    b"ScriptOS BootServiceSetPolicy v7\0";

/// Lower canonical Sv39 user half.  A root's policy window may be any non-empty page-aligned
/// subrange in this half; the machine profile, rather than this ABI crate, chooses the subrange.
pub const SV39_USER_HALF_START: u64 = 0;
pub const SV39_USER_HALF_END: u64 = 1 << 38;
pub const ROOT_LAYOUT_PAGE_BYTES: u64 = 4096;

/// Domain for the M1 two-workspace policy preimage. A future signed machine header must bind
/// this digest explicitly; the C4 root-set digest assigns no Foundation/seed health semantics.
#[cfg(feature = "boot-handoff")]
pub const M1_BOOT_TOPOLOGY_POLICY_DIGEST_DOMAIN: &[u8] = b"ScriptOS M1BootTopologyPolicy v3\0";

/// Canonical order for validating and hashing machine policy. This is not a runtime role index.
pub const M1_RAW_STORE_CALLERS: [M1RawStoreCaller; 9] = [
    M1RawStoreCaller::SystemPackage,
    M1RawStoreCaller::SystemIdentity,
    M1RawStoreCaller::SystemCredential,
    M1RawStoreCaller::SystemAssembler,
    M1RawStoreCaller::SystemAudit,
    M1RawStoreCaller::NormalAssembler,
    M1RawStoreCaller::NormalAudit,
    M1RawStoreCaller::NormalVfs,
    M1RawStoreCaller::NormalEnvironment,
];

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum M1RawStoreCaller {
    SystemPackage = 1,
    SystemIdentity = 2,
    SystemCredential = 3,
    SystemAssembler = 4,
    SystemAudit = 5,
    NormalAssembler = 6,
    NormalAudit = 7,
    NormalVfs = 8,
    NormalEnvironment = 9,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct M1RawStoreCallerBinding {
    pub caller: M1RawStoreCaller,
    pub domain: RawStoreDomainId,
    pub operation_mask: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct M1RawStorePolicyProfile {
    bindings: [M1RawStoreCallerBinding; 9],
}

impl M1RawStorePolicyProfile {
    pub const fn new(bindings: &[M1RawStoreCallerBinding]) -> Option<Self> {
        if bindings.len() != M1_RAW_STORE_CALLERS.len() {
            return None;
        }
        let mut canonical = [bindings[0]; 9];
        let mut index = 0;
        while index < bindings.len() {
            let binding = bindings[index];
            if binding.caller as u8 != M1_RAW_STORE_CALLERS[index] as u8
                || !raw_store_operation_mask_is_canonical(binding.operation_mask)
            {
                return None;
            }
            let mut prior = 0;
            while prior < index {
                if bindings[prior].domain.raw() == binding.domain.raw() {
                    return None;
                }
                prior += 1;
            }
            canonical[index] = binding;
            index += 1;
        }
        Some(Self {
            bindings: canonical,
        })
    }

    pub const fn bindings(self) -> [M1RawStoreCallerBinding; 9] {
        self.bindings
    }

    const fn binding(self, caller: M1RawStoreCaller) -> M1RawStoreCallerBinding {
        let index = match caller {
            M1RawStoreCaller::SystemPackage => 0,
            M1RawStoreCaller::SystemIdentity => 1,
            M1RawStoreCaller::SystemCredential => 2,
            M1RawStoreCaller::SystemAssembler => 3,
            M1RawStoreCaller::SystemAudit => 4,
            M1RawStoreCaller::NormalAssembler => 5,
            M1RawStoreCaller::NormalAudit => 6,
            M1RawStoreCaller::NormalVfs => 7,
            M1RawStoreCaller::NormalEnvironment => 8,
        };
        self.bindings[index]
    }

    /// Numeric provider-domain projection of this checked nine-caller policy. This is a
    /// pre-ELF business-value view only; it does not authorize runtime calls or select an image.
    pub const fn domains(self) -> [RawStoreDomainId; 9] {
        let mut domains = [self.bindings[0].domain; 9];
        let mut copy = 0;
        while copy < domains.len() {
            domains[copy] = self.bindings[copy].domain;
            copy += 1;
        }
        let mut index = 1;
        while index < domains.len() {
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
}

/// Pre-ELF RawStore root input derived from the same checked nine-caller policy used by M1.
/// This is an authority-free build profile; it does not select a final kernel or grant access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct M1RawStoreRootBuildProfile {
    raw_store: M1RawStorePolicyProfile,
    root_role_id: u64,
    audit_role_id: u64,
    package_role_id: u64,
    assembler_role_id: u64,
    normal_workspace_id: u64,
    normal_assembler_role_id: u64,
}

impl M1RawStoreRootBuildProfile {
    pub const STAGING_SLOT_COUNT: usize = 9;
    pub const STAGING_PAGE_COUNT: u32 = (Self::STAGING_SLOT_COUNT
        * crate::raw_store_service::RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT)
        as u32;
    pub const ELF_METADATA_BYTES: usize = 216;

    pub const fn new(
        raw_store: M1RawStorePolicyProfile,
        root_role_id: u64,
        audit_role_id: u64,
        package_role_id: u64,
        assembler_role_id: u64,
        normal_workspace_id: u64,
        normal_assembler_role_id: u64,
    ) -> Option<Self> {
        if root_role_id == 0
            || audit_role_id == 0
            || package_role_id == 0
            || assembler_role_id == 0
            || normal_workspace_id == 0
            || normal_assembler_role_id == 0
            || normal_assembler_role_id == audit_role_id
            || root_role_id == audit_role_id
            || root_role_id == package_role_id
            || root_role_id == assembler_role_id
            || audit_role_id == package_role_id
            || audit_role_id == assembler_role_id
            || package_role_id == assembler_role_id
        {
            return None;
        }
        Some(Self {
            raw_store,
            root_role_id,
            audit_role_id,
            package_role_id,
            assembler_role_id,
            normal_workspace_id,
            normal_assembler_role_id,
        })
    }

    pub const fn root_role_id(self) -> u64 {
        self.root_role_id
    }

    pub const fn raw_store(self) -> M1RawStorePolicyProfile {
        self.raw_store
    }

    pub const fn normal_workspace_id(self) -> u64 {
        self.normal_workspace_id
    }

    pub const fn normal_assembler_role_id(self) -> u64 {
        self.normal_assembler_role_id
    }

    /// Consume the actual kernel Receive observation. The destination kernel authenticates
    /// the current peer generation before minting this envelope; a foreign Process is never
    /// reconstructed here. NORMAL Audit and Assembler use their original exclusive rows.
    pub fn authorize_request(
        self,
        envelope: crate::kernel_abi::ReceivedInvocationEnvelope,
        active_boot_generation: u64,
        system_workspace_id: u64,
    ) -> Option<RawStoreDomainId> {
        use crate::kernel_abi::{ReceivedIssuerKind, ReceivedSubjectKind};
        let caller = envelope.origin;
        if caller.workspace_id == system_workspace_id {
            return crate::raw_store_service::authorize_raw_store_boot_request(
                envelope, active_boot_generation, system_workspace_id, &self.boot_bindings(),
            );
        }
        if active_boot_generation == 0
            || system_workspace_id == 0
            || self.normal_workspace_id == system_workspace_id
            || !envelope.is_well_formed()
            || !envelope.expects_reply
            || envelope.delegated
            || caller != envelope.current_sender
            || caller.subject_kind != ReceivedSubjectKind::BootRoot
            || caller.issuer_kind != ReceivedIssuerKind::BootServiceSet
            || caller.workspace_id != self.normal_workspace_id
        {
            return None;
        }
        let row = self.raw_store.binding(if caller.subject_role == self.normal_assembler_role_id {
            M1RawStoreCaller::NormalAssembler
        } else if caller.subject_role == self.audit_role_id {
            M1RawStoreCaller::NormalAudit
        } else {return None;});
        let binding = RawStoreBootDomainBinding {
            root_role_id: caller.subject_role,
            domain: row.domain,
            operation_mask: row.operation_mask,
        };
        binding.allows_operation(envelope.operation).then_some(row.domain)
    }

    pub const fn domains(self) -> [RawStoreDomainId; 9] {
        self.raw_store.domains()
    }

    /// One boot-only caller's actual role and exclusive RawStore domain. This projection
    /// carries build facts only; ordinary callers have no boot Receive row.
    pub const fn boot_binding(self, caller: M1RawStoreCaller) -> Option<RawStoreBootDomainBinding> {
        let root_role_id = match caller {
            M1RawStoreCaller::SystemAudit | M1RawStoreCaller::NormalAudit => self.audit_role_id,
            M1RawStoreCaller::SystemPackage => self.package_role_id,
            M1RawStoreCaller::SystemAssembler => self.assembler_role_id,
            _ => return None,
        };
        let binding = self.raw_store.binding(caller);
        Some(RawStoreBootDomainBinding {
            root_role_id,
            domain: binding.domain,
            operation_mask: binding.operation_mask,
        })
    }

    /// Existing boot-only Receive authorization rows, projected by semantic caller and actual role.
    pub const fn boot_bindings(self) -> [RawStoreBootDomainBinding; 3] {
        let audit = self.raw_store.binding(M1RawStoreCaller::SystemAudit);
        let package = self.raw_store.binding(M1RawStoreCaller::SystemPackage);
        let assembler = self.raw_store.binding(M1RawStoreCaller::SystemAssembler);
        let mut bindings = [
            RawStoreBootDomainBinding {
                root_role_id: self.audit_role_id,
                domain: audit.domain,
                operation_mask: audit.operation_mask,
            },
            RawStoreBootDomainBinding {
                root_role_id: self.package_role_id,
                domain: package.domain,
                operation_mask: package.operation_mask,
            },
            RawStoreBootDomainBinding {
                root_role_id: self.assembler_role_id,
                domain: assembler.domain,
                operation_mask: assembler.operation_mask,
            },
        ];
        let mut index = 1;
        while index < bindings.len() {
            let value = bindings[index];
            let mut insert = index;
            while insert > 0 && bindings[insert - 1].root_role_id > value.root_role_id {
                bindings[insert] = bindings[insert - 1];
                insert -= 1;
            }
            bindings[insert] = value;
            index += 1;
        }
        bindings
    }

    /// Encode the exact compile-time M1 RawStore profile consumed by the target ELF.
    pub const fn elf_metadata(self) -> [u8; Self::ELF_METADATA_BYTES] {
        let mut bytes = [0u8; Self::ELF_METADATA_BYTES];
        let magic = *b"SOSMRW01";
        let mut index = 0;
        while index < magic.len() {
            bytes[index] = magic[index];
            index += 1;
        }
        bytes[8] = 2;
        bytes[9] = 0;
        let offsets = [16, 24, 32, 40];
        let roles = [
            self.root_role_id,
            self.audit_role_id,
            self.package_role_id,
            self.assembler_role_id,
        ];
        index = 0;
        while index < roles.len() {
            let encoded = roles[index].to_le_bytes();
            let mut byte = 0;
            while byte < encoded.len() {
                bytes[offsets[index] + byte] = encoded[byte];
                byte += 1;
            }
            index += 1;
        }
        bytes[48] = 9;
        bytes[49] = 0;
        bytes[50] = 0;
        bytes[51] = 0;
        let bindings = self.raw_store.bindings();
        index = 0;
        while index < bindings.len() {
            let offset = 56 + index * 16;
            bytes[offset] = bindings[index].caller as u8;
            let mask = bindings[index].operation_mask.to_le_bytes();
            bytes[offset + 1] = mask[0];
            bytes[offset + 2] = mask[1];
            let domain = bindings[index].domain.raw().to_le_bytes();
            let mut byte = 0;
            while byte < domain.len() {
                bytes[offset + 8 + byte] = domain[byte];
                byte += 1;
            }
            index += 1;
        }
        let peer = [self.normal_workspace_id, self.normal_assembler_role_id];
        index = 0;
        while index < peer.len() {
            let value = peer[index].to_le_bytes();
            let mut byte = 0;
            while byte < value.len() {
                bytes[200 + index * 8 + byte] = value[byte];
                byte += 1;
            }
            index += 1;
        }
        bytes
    }
}

/// Authority-free, pre-ELF Assembler preparation input for one M1 workspace.
/// The local role is explicit machine input. NORMAL uses the peer Receive path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct M1AssemblerRootBuildProfile {
    raw_store: M1RawStoreRootBuildProfile,
    system: bool,
    root_role_id: u64,
    source: Option<crate::boot_native_source::BootNativeSourceSelection>,
}

impl M1AssemblerRootBuildProfile {
    pub const ELF_METADATA_BYTES: usize =
        24 + M1RawStoreRootBuildProfile::ELF_METADATA_BYTES + crate::boot_native_source::BYTES;

    pub const fn new(
        raw_store: M1RawStoreRootBuildProfile,
        system: bool,
        root_role_id: u64,
    ) -> Option<Self> {
        let caller = if system {
            M1RawStoreCaller::SystemAssembler
        } else {
            M1RawStoreCaller::NormalAssembler
        };
        let binding = raw_store.raw_store.binding(caller);
        let required = match crate::raw_store_service::raw_store_boot_operation_mask(
            &crate::system_boot::ASSEMBLER_RAW_OPERATIONS,
        ) {
            Some(mask) => mask,
            None => return None,
        };
        if root_role_id == 0
            || (system && root_role_id != raw_store.assembler_role_id)
            || binding.operation_mask != required
        {
            return None;
        }
        Some(Self {
            raw_store,
            system,
            root_role_id,
            source: None,
        })
    }

    pub const fn system(self) -> bool {
        self.system
    }
    pub const fn root_role_id(self) -> u64 {
        self.root_role_id
    }
    pub const fn raw_store_profile(self) -> M1RawStoreRootBuildProfile {
        self.raw_store
    }
    pub const fn with_source(
        mut self,
        source: crate::boot_native_source::BootNativeSourceSelection,
    ) -> Option<Self> {
        if source.domain().raw() != self.raw_binding().domain.raw() {
            return None;
        }
        self.source = Some(source);
        Some(self)
    }
    pub const fn source_selection(
        self,
    ) -> Option<crate::boot_native_source::BootNativeSourceSelection> {
        self.source
    }
    pub const fn raw_binding(self) -> M1RawStoreCallerBinding {
        self.raw_store.raw_store.binding(if self.system {
            M1RawStoreCaller::SystemAssembler
        } else {
            M1RawStoreCaller::NormalAssembler
        })
    }

    /// Inspectable compiler facts, not a grant or runtime instance identity.
    pub const fn elf_metadata(self) -> [u8; Self::ELF_METADATA_BYTES] {
        let mut bytes = [0u8; Self::ELF_METADATA_BYTES];
        let magic = *b"M1ASM002";
        let role = self.root_role_id.to_le_bytes();
        let raw = self.raw_store.elf_metadata();
        let mut index = 0;
        while index < 8 {
            bytes[index] = magic[index];
            bytes[16 + index] = role[index];
            index += 1;
        }
        bytes[8] = if self.system { 1 } else { 2 };
        index = 0;
        while index < raw.len() {
            bytes[24 + index] = raw[index];
            index += 1;
        }
        if let Some(source) = self.source {
            let selection = source.to_bytes();
            index = 0;
            while index < selection.len() {
                bytes[24 + raw.len() + index] = selection[index];
                index += 1;
            }
        }
        bytes
    }
}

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
pub struct MachineSystemLaunchIssuerProfile {
    pub workspace_id: u64,
    pub workspace_generation: u32,
    pub owner_role_id: u64,
    pub kernel_abi_revision: u32,
    pub execution_class: ExecutionClass,
    pub child_ceiling: u32,
    pub draft_ceiling: u32,
    pub staged_ceiling: u32,
    pub checked_source: Option<[u8; 32]>,
}

impl MachineSystemLaunchIssuerProfile {
    pub const fn is_well_formed(self) -> bool {
        self.workspace_id != 0
            && self.workspace_generation != 0
            && self.owner_role_id != 0
            && self.kernel_abi_revision == crate::kernel_abi::KERNEL_ABI_REVISION
            && matches!(self.execution_class, ExecutionClass::NativeRv64Integer)
            && match self.checked_source { None => true, Some(source) => !digest_is_zero(&source) }
            && self.child_ceiling != 0
            && self.draft_ceiling != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachineHandlePublicationProfile {
    None,
    Endpoint(&'static MachineEndpointPolicyProfile),
    MachineFacet(MachineFacetPolicyProfile),
    Device(MachineDevicePolicyProfile),
    /// Independent machine approval; a signed source intent cannot supply this scope.
    SystemLaunchIssuer(MachineSystemLaunchIssuerProfile),
    /// Exact-plan/index machine approval for an M1 SYSTEM peer import. This operation subset
    /// is hashed with the original profile; it is neither a provider publication nor an export.
    PeerEndpoint {
        operation_mask: u16,
    },
}

impl MachineHandlePublicationProfile {
    const fn is_well_formed(self) -> bool {
        match self {
            Self::None => true,
            Self::Endpoint(profile) => profile.is_well_formed(),
            Self::MachineFacet(profile) => profile.is_well_formed(),
            Self::Device(profile) => profile.is_well_formed(),
            Self::SystemLaunchIssuer(profile) => profile.is_well_formed(),
            Self::PeerEndpoint { operation_mask } => {
                operation_mask != 0
                    && operation_mask & !crate::raw_store_service::RAW_STORE_KNOWN_OPERATION_MASK
                        == 0
            }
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
        let mut system_issuers = 0usize;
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
            if let MachineHandlePublicationProfile::SystemLaunchIssuer(issuer) = handle.publication
            {
                system_issuers += 1;
                if system_issuers > 1
                    || issuer.owner_role_id != self.root_role_id
                    || issuer.workspace_id != self.system_workspace_id
                    || issuer.workspace_generation != self.workspace_generation
                    || issuer.kernel_abi_revision != self.kernel_abi_revision
                    || issuer.execution_class != self.execution_class
                {
                    return false;
                }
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

/// Protected reliable-capacity floors, expressed in 4KiB pages. These are disjoint budget
/// classes, not caller-selectable pools. The resource owner must account for actual backing,
/// metadata and extent rounding before admission; these values alone prove no free capacity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineMemoryReserves {
    pub machine_pages: u64,
    pub workspace_pages: u64,
    pub pager_pages: u64,
    pub reclaim_pages: u64,
}

impl MachineMemoryReserves {
    pub const fn total_pages(self) -> Option<u64> {
        let Some(total) = self.machine_pages.checked_add(self.workspace_pages) else {
            return None;
        };
        let Some(total) = total.checked_add(self.pager_pages) else {
            return None;
        };
        let Some(total) = total.checked_add(self.reclaim_pages) else {
            return None;
        };
        if total > u64::MAX / ROOT_LAYOUT_PAGE_BYTES {
            return None;
        }
        Some(total)
    }
}

/// Logical child ceilings for the matching existing BootRoot identity, not a synthetic user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineBootRootMemoryPolicy {
    pub root_role_id: u64,
    pub limits: MemoryPageLimits,
}

/// Memory component of the same BootServiceSet policy. Root entries must exactly follow its
/// canonical root order, including explicit zero ceilings for roots without runtime demand.
/// The workspace identity/generation come from that set, never a second caller-supplied name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootServiceSetMemoryPolicyProfile<'profile> {
    pub workspace: MemoryPageLimits,
    pub reserves: MachineMemoryReserves,
    pub roots: &'profile [MachineBootRootMemoryPolicy],
}

impl BootServiceSetMemoryPolicyProfile<'_> {
    fn matches_roots(self, roots: &[MachineBootRootProfile<'_>]) -> bool {
        self.workspace.is_well_formed()
            && self.reserves.total_pages().is_some()
            && self.roots.len() == roots.len()
            && self.roots.iter().zip(roots).all(|(memory, root)| {
                memory.root_role_id == root.root_role_id
                    && memory.limits.fits_within(self.workspace)
                    && memory.limits.virtual_pages
                        <= (root.layout_window_end - root.layout_window_start)
                            / ROOT_LAYOUT_PAGE_BYTES
            })
    }
}

/// Finite machine approval for an ordinary source instance's existing private bulk page.
/// This value identifies policy; live Process/AS, mapping and Endpoint facts stay kernel-owned.
pub const MAX_ORDINARY_BULK_WINDOW_PROFILES: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachineOrdinaryBulkWindowBacking {
    InitialImage { member: u16, offset: u64 },
    /// A fresh committed page from this caller's original anonymous owner. The approved
    /// checked initial client slot identifies the real destination Endpoint.
    CommittedAnonymous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineOrdinaryBulkWindowPolicyProfile {
    pub source_object_id: [u8; 32],
    pub instance: u16,
    pub profile_key: BulkBufferProfileKey,
    pub backing: MachineOrdinaryBulkWindowBacking,
    pub page_count: u32,
    pub endpoint_client_slot: u32,
    pub mode: MachineBulkBufferMode,
    pub security_class: crate::memory_security::MemorySecurityClass,
    pub operation_budget: u64,
    pub deadline_window_ticks: u64,
}

/// An optional image-member range and separate stack/anonymous classes for an ordinary source.
/// Uncovered image pages retain the Ordinary class; an empty range has zero member/offset and
/// the Ordinary image class, and classifies only stack and anonymous memory.
pub const MAX_ORDINARY_MEMORY_PROFILES: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineOrdinaryMemoryPolicyProfile {
    pub source_object_id: [u8; 32],
    pub instance: u16,
    pub image_member: u16,
    pub image_offset: u64,
    pub image_page_count: u32,
    pub image_security_class: crate::memory_security::MemorySecurityClass,
    pub stack_security_class: crate::memory_security::MemorySecurityClass,
    pub anonymous_security_class: crate::memory_security::MemorySecurityClass,
}

/// One machine-approved M1 cross-kernel ordinary provider export. Its selector names the exact
/// checked source object and instance plus the provider Endpoint slot inside that ordinary child;
/// it is never a provider identity or a capability on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineOrdinaryPeerExportProfile {
    pub export_id: u64,
    pub source_object_id: [u8; 32],
    pub instance: u16,
    pub provider_slot: u32,
    pub interface_id: [u64; 2],
    pub interface_revision: u32,
    pub operation_set_id: u64,
    pub operation_mask: u16,
}

pub const MAX_ORDINARY_PEER_EXPORTS: usize = 1;

impl MachineOrdinaryPeerExportProfile {
    pub fn is_well_formed(self) -> bool {
        self.export_id == 4
            && self.source_object_id != [0; 32]
            && self.provider_slot == 8
            && self.interface_id == crate::terminal_service::INTERFACE_ID
            && self.interface_revision == crate::terminal_service::INTERFACE_REVISION
            && self.operation_set_id == crate::terminal_service::OPERATION_SET_ID
            && self.operation_mask == 63
    }

    #[cfg(feature = "boot-handoff")]
    pub fn policy_digest(self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS ordinary peer provider export v1\0");
        hasher.update(&self.export_id.to_le_bytes());
        hasher.update(&self.source_object_id);
        hasher.update(&self.instance.to_le_bytes());
        hasher.update(&self.provider_slot.to_le_bytes());
        hasher.update(&self.interface_id[0].to_le_bytes());
        hasher.update(&self.interface_id[1].to_le_bytes());
        hasher.update(&self.interface_revision.to_le_bytes());
        hasher.update(&self.operation_set_id.to_le_bytes());
        hasher.update(&self.operation_mask.to_le_bytes());
        *hasher.finalize().as_bytes()
    }
}

impl MachineOrdinaryMemoryPolicyProfile {
    pub fn is_well_formed(self) -> bool {
        self.source_object_id != [0; 32]
            && if self.image_page_count == 0 {
                self.image_member == 0 && self.image_offset == 0
                    && self.image_security_class == crate::memory_security::MemorySecurityClass::Ordinary
            } else {
                self.image_member < MAX_ROOT_IMAGE_MAPPINGS as u16
                    && self.image_offset % ROOT_LAYOUT_PAGE_BYTES == 0
                    && u64::from(self.image_page_count)
                        .checked_mul(ROOT_LAYOUT_PAGE_BYTES)
                        .and_then(|bytes| self.image_offset.checked_add(bytes))
                        .is_some()
            }
    }

    pub const fn key(self) -> ([u8; 32], u16) {
        (self.source_object_id, self.instance)
    }

    #[cfg(feature = "boot-handoff")]
    pub fn policy_digest(self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS ordinary memory policy v1\0");
        hasher.update(&self.source_object_id);
        hasher.update(&self.instance.to_le_bytes());
        hasher.update(&self.image_member.to_le_bytes());
        hasher.update(&self.image_offset.to_le_bytes());
        hasher.update(&self.image_page_count.to_le_bytes());
        hasher.update(&[
            self.image_security_class.raw(),
            self.stack_security_class.raw(),
            self.anonymous_security_class.raw(),
        ]);
        *hasher.finalize().as_bytes()
    }
}

impl MachineOrdinaryBulkWindowPolicyProfile {
    pub fn is_well_formed(self) -> bool {
        self.source_object_id != [0; 32]
            && self.profile_key.raw() != 0
            && self.page_count == 1
            && match self.backing {
                MachineOrdinaryBulkWindowBacking::InitialImage { member, offset } =>
                    member < MAX_ROOT_IMAGE_MAPPINGS as u16 && offset % ROOT_LAYOUT_PAGE_BYTES == 0
                        && offset.checked_add(ROOT_LAYOUT_PAGE_BYTES).is_some(),
                MachineOrdinaryBulkWindowBacking::CommittedAnonymous =>
                    self.mode == MachineBulkBufferMode::WriteTransferred
                        && self.security_class == crate::memory_security::MemorySecurityClass::SystemSecret
                        && self.operation_budget == 1,
            }
            && self.endpoint_client_slot < MAX_INITIAL_HANDLE_ENTRIES as u32
            && self.operation_budget != 0
            && self.deadline_window_ticks != 0
    }

    pub const fn key(self) -> ([u8; 32], u16, u64) {
        (self.source_object_id, self.instance, self.profile_key.raw())
    }

    #[cfg(feature = "boot-handoff")]
    pub fn policy_digest(self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS ordinary bulk window policy v2\0");
        hasher.update(&self.source_object_id);
        hasher.update(&self.instance.to_le_bytes());
        hasher.update(&self.profile_key.raw().to_le_bytes());
        let (kind, member, offset) = match self.backing {
            MachineOrdinaryBulkWindowBacking::InitialImage { member, offset } => (0u8, member, offset),
            MachineOrdinaryBulkWindowBacking::CommittedAnonymous => (1, 0, 0),
        };
        hasher.update(&[kind]);
        hasher.update(&member.to_le_bytes());
        hasher.update(&offset.to_le_bytes());
        hasher.update(&self.page_count.to_le_bytes());
        hasher.update(&self.endpoint_client_slot.to_le_bytes());
        hasher.update(&[self.mode as u8, self.security_class.raw()]);
        hasher.update(&self.operation_budget.to_le_bytes());
        hasher.update(&self.deadline_window_ticks.to_le_bytes());
        *hasher.finalize().as_bytes()
    }
}

/// Validated canonical root order and exact machine-policy allowlist for one generation.
#[derive(Clone, Copy, Debug)]
pub struct BootServiceSetPolicyProfile<'profile> {
    roots: &'profile [MachineBootRootProfile<'profile>],
    pm_root_index: u32,
    memory_handoff_root_index: u32,
    runtime_memory: Option<&'profile BootServiceSetMemoryPolicyProfile<'profile>>,
    ordinary_device: Option<MachineDevicePolicyProfile>,
    ordinary_uart_target: Option<([u8; 32], u16)>,
    ordinary_identity_target: Option<([u8; 32], u16)>,
    ordinary_environment_target: Option<([u8; 32], u16)>,
    ordinary_bulk_windows: &'profile [MachineOrdinaryBulkWindowPolicyProfile],
    ordinary_memory_profiles: &'profile [MachineOrdinaryMemoryPolicyProfile],
    ordinary_peer_exports: &'profile [MachineOrdinaryPeerExportProfile],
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
            runtime_memory: None,
            ordinary_device: None,
            ordinary_uart_target: None,
            ordinary_identity_target: None,
            ordinary_environment_target: None,
            ordinary_bulk_windows: &[],
            ordinary_memory_profiles: &[],
            ordinary_peer_exports: &[],
        })
    }

    /// Explicit runtime-memory policy revision. Frozen C3 uses `new` and retains its v6 digest;
    /// C4 construction must supply this component before computing its machine policy digest.
    pub fn new_with_runtime_memory(
        roots: &'profile [MachineBootRootProfile<'profile>],
        memory: &'profile BootServiceSetMemoryPolicyProfile<'profile>,
    ) -> Option<Self> {
        let mut profile = Self::new(roots)?;
        if !memory.matches_roots(roots) {
            return None;
        }
        profile.runtime_memory = Some(memory);
        Some(profile)
    }

    pub const fn runtime_memory(
        self,
    ) -> Option<&'profile BootServiceSetMemoryPolicyProfile<'profile>> {
        self.runtime_memory
    }

    /// Machine approval for the ordinary UART activation adapter. This selects a resource;
    /// only the live lifecycle and Device authorities may turn it into a driver-local handle.
    pub fn with_ordinary_device_policy(mut self, policy: MachineDevicePolicyProfile) -> Option<Self> {
        if !policy.is_well_formed() || policy.device_class != DeviceClass::Uart
            || policy.grant_rights != crate::uart_driver::UART_DEVICE_RIGHTS
        { return None; }
        self.ordinary_device = Some(policy);
        Some(self)
    }

    pub const fn ordinary_device_policy(self) -> Option<MachineDevicePolicyProfile> {
        self.ordinary_device
    }

    /// Exact instance in the independently approved checked source, before runtime names exist.
    pub fn with_ordinary_uart_target(mut self, source: [u8; 32], instance: u16) -> Option<Self> {
        if self.ordinary_device.is_none() || source == [0; 32] { return None; }
        self.ordinary_uart_target = Some((source, instance));
        Some(self)
    }

    pub const fn ordinary_uart_target(self) -> Option<([u8; 32], u16)> {
        self.ordinary_uart_target
    }

    /// Exact checked Identity deployment approved for one-shot User admission.
    pub fn with_ordinary_identity_target(mut self, source: [u8; 32], instance: u16) -> Option<Self> {
        if source == [0; 32] { return None; }
        self.ordinary_identity_target = Some((source, instance)); Some(self)
    }
    pub const fn ordinary_identity_target(self) -> Option<([u8; 32], u16)> {
        self.ordinary_identity_target
    }

    /// Exact checked NORMAL Environment deployment approved before either kernel is built.
    pub fn with_ordinary_environment_target(mut self, source:[u8;32], instance:u16)->Option<Self> {
        if source==[0;32] {return None;} self.ordinary_environment_target=Some((source,instance));Some(self)
    }
    pub const fn ordinary_environment_target(self)->Option<([u8;32],u16)> {self.ordinary_environment_target}

    pub fn with_ordinary_bulk_windows(
        mut self, profiles: &'profile [MachineOrdinaryBulkWindowPolicyProfile],
    ) -> Option<Self> {
        if profiles.len() > MAX_ORDINARY_BULK_WINDOW_PROFILES
            || profiles.iter().any(|profile| !profile.is_well_formed())
            || profiles.windows(2).any(|pair| pair[0].key() >= pair[1].key())
        { return None; }
        self.ordinary_bulk_windows = profiles;
        Some(self)
    }

    pub const fn ordinary_bulk_windows(self) -> &'profile [MachineOrdinaryBulkWindowPolicyProfile] {
        self.ordinary_bulk_windows
    }

    pub fn with_ordinary_memory_profiles(
        mut self,
        profiles: &'profile [MachineOrdinaryMemoryPolicyProfile],
    ) -> Option<Self> {
        if profiles.len() > MAX_ORDINARY_MEMORY_PROFILES
            || profiles.iter().any(|profile| !profile.is_well_formed())
            || profiles.windows(2).any(|pair| pair[0].key() >= pair[1].key())
        {
            return None;
        }
        self.ordinary_memory_profiles = profiles;
        Some(self)
    }

    pub const fn ordinary_memory_profiles(self) -> &'profile [MachineOrdinaryMemoryPolicyProfile] {
        self.ordinary_memory_profiles
    }

    pub fn with_ordinary_peer_exports(
        mut self,
        profiles: &'profile [MachineOrdinaryPeerExportProfile],
    ) -> Option<Self> {
        if profiles.len() != MAX_ORDINARY_PEER_EXPORTS
            || profiles.iter().any(|profile| !profile.is_well_formed())
            || profiles.windows(2).any(|pair| pair[0].export_id >= pair[1].export_id)
        { return None; }
        self.ordinary_peer_exports = profiles;
        Some(self)
    }

    pub const fn ordinary_peer_exports(self) -> &'profile [MachineOrdinaryPeerExportProfile] {
        self.ordinary_peer_exports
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
        hasher.update(if self.runtime_memory.is_some() {
            BOOT_SERVICE_SET_MEMORY_POLICY_DIGEST_DOMAIN
        } else {
            BOOT_SERVICE_SET_POLICY_DIGEST_DOMAIN
        });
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
                    MachineHandlePublicationProfile::PeerEndpoint { operation_mask } => {
                        hasher.update(&[4]);
                        hasher.update(&operation_mask.to_le_bytes());
                    }
                    MachineHandlePublicationProfile::SystemLaunchIssuer(issuer) => {
                        hasher.update(&[5]);
                        hasher.update(&issuer.workspace_id.to_le_bytes());
                        hasher.update(&issuer.workspace_generation.to_le_bytes());
                        hasher.update(&issuer.owner_role_id.to_le_bytes());
                        hasher.update(&issuer.kernel_abi_revision.to_le_bytes());
                        hasher.update(&(issuer.execution_class as u16).to_le_bytes());
                        hasher.update(&issuer.child_ceiling.to_le_bytes());
                        hasher.update(&issuer.draft_ceiling.to_le_bytes());
                        hasher.update(&issuer.staged_ceiling.to_le_bytes());
                        hasher.update(&[u8::from(issuer.checked_source.is_some())]);
                        hasher.update(&issuer.checked_source.unwrap_or([0;32]));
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
        if let Some(memory) = self.runtime_memory {
            hash_memory_limits(&mut hasher, memory.workspace);
            hasher.update(&memory.reserves.machine_pages.to_le_bytes());
            hasher.update(&memory.reserves.workspace_pages.to_le_bytes());
            hasher.update(&memory.reserves.pager_pages.to_le_bytes());
            hasher.update(&memory.reserves.reclaim_pages.to_le_bytes());
            // Count/order are already fixed by the root table above. The explicit role closes
            // accidental positional rebinding when the construction source changes its roster.
            for root in memory.roots {
                hasher.update(&root.root_role_id.to_le_bytes());
                hash_memory_limits(&mut hasher, root.limits);
            }
        }
        if let Some(device) = self.ordinary_device {
            hasher.update(b"ScriptOS ordinary Device policy v1\0");
            hasher.update(&device.platform_resource_digest);
            hasher.update(&[device.device_class as u8, device.isolation as u8]);
            hasher.update(&device.grant_rights.to_le_bytes());
            hasher.update(&device.activation_policy_revision.to_le_bytes());
            hasher.update(&device.normal_block_start_lba.to_le_bytes());
            hasher.update(&device.logical_block_bytes.to_le_bytes());
        }
        if let Some((source, instance)) = self.ordinary_uart_target {
            hasher.update(b"ScriptOS ordinary UART checked target v1\0");
            hasher.update(&source);
            hasher.update(&instance.to_le_bytes());
        }
        if let Some((source, instance)) = self.ordinary_identity_target {
            hasher.update(b"ScriptOS ordinary Identity checked target v1\0");
            hasher.update(&source); hasher.update(&instance.to_le_bytes());
        }
        if let Some((source,instance))=self.ordinary_environment_target {
            hasher.update(b"ScriptOS ordinary Environment checked target v1\0");
            hasher.update(&source);hasher.update(&instance.to_le_bytes());
        }
        if !self.ordinary_bulk_windows.is_empty() {
            hasher.update(b"ScriptOS ordinary bulk windows v1\0");
            hasher.update(&(self.ordinary_bulk_windows.len() as u64).to_le_bytes());
            for profile in self.ordinary_bulk_windows {
                hasher.update(&profile.policy_digest());
            }
        }
        if !self.ordinary_memory_profiles.is_empty() {
            hasher.update(b"ScriptOS ordinary memory profiles v1\0");
            hasher.update(&(self.ordinary_memory_profiles.len() as u64).to_le_bytes());
            for profile in self.ordinary_memory_profiles {
                hasher.update(&profile.policy_digest());
            }
        }
        if !self.ordinary_peer_exports.is_empty() {
            hasher.update(b"ScriptOS ordinary peer provider exports v1\0");
            hasher.update(&(self.ordinary_peer_exports.len() as u64).to_le_bytes());
            for profile in self.ordinary_peer_exports {
                hasher.update(&profile.policy_digest());
            }
        }
        *hasher.finalize().as_bytes()
    }
}

/// Fixed M1 boot entries. The role is machine policy, not a role string supplied by a package.
/// The first three entries of each workspace are the only Foundation health closure.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum M1BootEntryRole {
    ProcessManager = 1,
    MemoryManager = 2,
    Audit = 3,
    Block = 4,
    Rng = 5,
    RawStore = 6,
    Entropy = 7,
    Package = 8,
    Assembler = 9,
}

impl M1BootEntryRole {
    pub const fn is_foundation(self) -> bool {
        matches!(
            self,
            Self::ProcessManager | Self::MemoryManager | Self::Audit
        )
    }
}

/// Validate the machine-owned subset for a parsed M1 peer intent in the checked local roster.
/// Caller coordinates are local structural selectors, not live Process identities. The only
/// target is the approved SYSTEM peer; runtime pairing/export/provider/Raw domain remain gates.
pub fn m1_system_endpoint_import_operations(
    system: bool,
    root_index: usize,
    intent: crate::boot_root::InitialHandleIntent,
    operation_mask: u16,
) -> Option<u16> {
    use crate::boot_root::{BootHandleSourceKind, NO_ROOT_INDEX};
    let role = if system {
        M1_SYSTEM_BOOT_ROLES.get(root_index)
    } else {
        M1_NORMAL_BOOT_ROLES.get(root_index)
    }?;
    let allowed = if intent.interface_id == crate::package_catalog_service::INTERFACE_ID
        && intent.interface_revision == crate::package_catalog_service::INTERFACE_REVISION
        && *role == M1BootEntryRole::Assembler
    {
        crate::local_workspace_channel::PACKAGE_PEER_OPERATION_MASK as u16
    } else if intent.interface_id == crate::raw_store_service::RAW_STORE_SERVICE_INTERFACE_ID
        && intent.interface_revision
            == crate::raw_store_service::RAW_STORE_SERVICE_INTERFACE_REVISION
    {
        match role {
            M1BootEntryRole::Audit => crate::raw_store_service::raw_store_boot_operation_mask(
                &crate::system_boot::M1_AUDIT_RAW_OPERATIONS,
            )?,
            M1BootEntryRole::Assembler if !system
                && intent.target_slot == crate::system_boot::ASSEMBLER_NORMAL_SUPPORT_RAW_SLOT =>
                375,
            M1BootEntryRole::Assembler => crate::raw_store_service::raw_store_boot_operation_mask(
                &crate::system_boot::ASSEMBLER_RAW_OPERATIONS,
            )?,
            _ => return None,
        }
    } else if !system
        && *role == M1BootEntryRole::Assembler
        && intent.target_slot == crate::system_boot::ASSEMBLER_NORMAL_SUPPORT_TERMINAL_SLOT
        && intent.interface_id == crate::terminal_service::INTERFACE_ID
        && intent.interface_revision == crate::terminal_service::INTERFACE_REVISION
    {
        63
    } else {
        return None;
    };
    (!system
        && intent.source_kind == BootHandleSourceKind::M1SystemEndpointClient
        && intent.source_root_index == NO_ROOT_INDEX
        && intent.resource_key != 0
        && intent.rights == crate::kernel_abi::ENDPOINT_RIGHT_INVOKE
        && intent.operation_budget != 0
        && intent.delegation_depth == 0
        && (intent.interface_id != crate::terminal_service::INTERFACE_ID
            || intent.resource_key == 4)
        && (1..=crate::boot_root::MAX_BOOT_ENDPOINT_QUEUE_UNITS).contains(&intent.resource_units)
        && operation_mask != 0
        && operation_mask & !allowed == 0)
        .then_some(operation_mask)
}

/// One local kernel's stable machine approval. The revision identifies the complete producer ELF;
/// the two object digests separately approve the exact load-ready plan and image that boot can
/// inspect without parsing that ELF. A Candidate and LastGood under one policy use this same pair.
/// The signed bundle and source identities remain generation-local facts.
#[derive(Clone, Copy, Debug)]
pub struct M1WorkspaceBootPolicyProfile<'profile> {
    roots: BootServiceSetPolicyProfile<'profile>,
    system: bool,
    kernel_revision_digest: [u8; 32],
    kernel_plan_digest: [u8; 32],
    kernel_image_digest: [u8; 32],
}

pub const M1_SYSTEM_ROOT_COUNT: u32 = 9;
pub const M1_NORMAL_ROOT_COUNT: u32 = 4;
pub const M1_FOUNDATION_ROOT_COUNT: u32 = 3;

const M1_SYSTEM_BOOT_ROLES: [M1BootEntryRole; M1_SYSTEM_ROOT_COUNT as usize] = [
    M1BootEntryRole::ProcessManager,
    M1BootEntryRole::MemoryManager,
    M1BootEntryRole::Audit,
    M1BootEntryRole::Block,
    M1BootEntryRole::Rng,
    M1BootEntryRole::RawStore,
    M1BootEntryRole::Entropy,
    M1BootEntryRole::Package,
    M1BootEntryRole::Assembler,
];
const M1_NORMAL_BOOT_ROLES: [M1BootEntryRole; M1_NORMAL_ROOT_COUNT as usize] = [
    M1BootEntryRole::ProcessManager,
    M1BootEntryRole::MemoryManager,
    M1BootEntryRole::Audit,
    M1BootEntryRole::Assembler,
];

impl<'profile> M1WorkspaceBootPolicyProfile<'profile> {
    /// `system` selects the only two M1 rosters; no ordinary package can add a seed entry.
    pub fn new(
        system: bool,
        roots: BootServiceSetPolicyProfile<'profile>,
        kernel_revision_digest: [u8; 32],
        kernel_plan_digest: [u8; 32],
        kernel_image_digest: [u8; 32],
    ) -> Option<Self> {
        let roots = Self::check_local_roots(system, roots)?;
        if digest_is_zero(&kernel_revision_digest)
            || digest_is_zero(&kernel_plan_digest)
            || digest_is_zero(&kernel_image_digest)
        {
            return None;
        }
        Some(Self {
            roots,
            system,
            kernel_revision_digest,
            kernel_plan_digest,
            kernel_image_digest,
        })
    }

    /// Check the existing local M1 roster before a kernel ELF exists.
    ///
    /// This returns the same authority-free root input, with no kernel approval or fallback
    /// digest. The final workspace constructor repeats this check before binding its actual
    /// ELF revision and plan/image digests; both stages therefore use one structural contract.
    pub fn check_local_roots(
        system: bool,
        roots: BootServiceSetPolicyProfile<'profile>,
    ) -> Option<BootServiceSetPolicyProfile<'profile>> {
        let expected: &[M1BootEntryRole] = if system {
            &M1_SYSTEM_BOOT_ROLES
        } else {
            &M1_NORMAL_BOOT_ROLES
        };
        if roots.roots().len() != expected.len() || roots.runtime_memory().is_none()
            || (!system && roots.ordinary_device_policy().is_some()) {
            return None;
        }
        for (index, root) in roots.roots().iter().enumerate() {
            if root.pm_genesis != (index == 0)
                || root.memory_handoff_recipient != (index == 1)
                || (index >= 3 && root.direct_dependency_mask & (1 << 2) == 0)
            {
                return None;
            }
            let issuer_count = root
                .initial_handles
                .iter()
                .filter(|handle| {
                    matches!(
                        handle.publication,
                        MachineHandlePublicationProfile::SystemLaunchIssuer(_)
                    )
                })
                .count();
            if issuer_count != usize::from(expected[index] == M1BootEntryRole::Assembler)
            {
                return None;
            }
            if root.initial_handles.iter().any(|handle| {
                matches!(
                    handle.publication,
                    MachineHandlePublicationProfile::PeerEndpoint { .. }
                ) && (system
                    || !matches!(
                        expected[index],
                        M1BootEntryRole::Audit | M1BootEntryRole::Assembler
                    ))
            }) {
                return None;
            }
            let device_class = match (system, expected[index]) {
                (true, M1BootEntryRole::Block) => Some(DeviceClass::Block),
                (true, M1BootEntryRole::Rng) => Some(DeviceClass::Entropy),
                _ => None,
            };
            let has_device_publication = root.initial_handles.iter().any(|handle| {
                matches!(
                    handle.publication,
                    MachineHandlePublicationProfile::Device(_)
                )
            });
            if (!root.driver_dma_windows.is_empty() && device_class.is_none())
                || has_device_publication != device_class.is_some()
                || root.initial_handles.iter().any(|handle| {
                    matches!(
                        handle.publication,
                        MachineHandlePublicationProfile::Device(device)
                            if Some(device.device_class) != device_class
                    )
                })
            {
                return None;
            }
        }
        let entries = roots.roots();
        if entries[1].direct_dependency_mask & 1 == 0
            || entries[2].direct_dependency_mask & (1 << 1) == 0
        {
            return None;
        }
        if system
            && (entries[5].direct_dependency_mask & (1 << 3) == 0
                || entries[6].direct_dependency_mask & (1 << 4) == 0
                || entries[7].direct_dependency_mask & (1 << 5) == 0
                || entries[8].direct_dependency_mask & (1 << 5 | 1 << 7) != (1 << 5 | 1 << 7))
        {
            return None;
        }
        Some(roots)
    }

    pub const fn roots(self) -> BootServiceSetPolicyProfile<'profile> {
        self.roots
    }

    pub const fn is_system(self) -> bool {
        self.system
    }

    pub const fn roles(self) -> &'static [M1BootEntryRole] {
        if self.system {
            &M1_SYSTEM_BOOT_ROLES
        } else {
            &M1_NORMAL_BOOT_ROLES
        }
    }

    pub const fn kernel_revision_digest(self) -> [u8; 32] {
        self.kernel_revision_digest
    }

    /// Canonical local bundle layout: four root objects followed by one kernel plan/image pair.
    pub const fn kernel_plan_object_index(self) -> u32 {
        (self.roles().len() * 4) as u32
    }

    pub const fn kernel_image_object_index(self) -> u32 {
        self.kernel_plan_object_index() + 1
    }

    pub const fn kernel_plan_digest(self) -> [u8; 32] {
        self.kernel_plan_digest
    }

    pub const fn kernel_image_digest(self) -> [u8; 32] {
        self.kernel_image_digest
    }
}

/// A distinct policy component for the two M1 local kernels. Existing C4 root sets are
/// structurally rejected; the machine manifest must bind this digest under a new header/version.
#[derive(Clone, Copy, Debug)]
pub struct M1BootTopologyPolicyProfile<'profile> {
    system: M1WorkspaceBootPolicyProfile<'profile>,
    normal: M1WorkspaceBootPolicyProfile<'profile>,
    raw_store: M1RawStorePolicyProfile,
}

impl<'profile> M1BootTopologyPolicyProfile<'profile> {
    pub fn new(
        system: M1WorkspaceBootPolicyProfile<'profile>,
        normal: M1WorkspaceBootPolicyProfile<'profile>,
        raw_store: M1RawStorePolicyProfile,
    ) -> Option<Self> {
        let system_id = system.roots().roots()[0];
        let normal_id = normal.roots().roots()[0];
        if !system.system
            || normal.system
            || system_id.system_workspace_id == normal_id.system_workspace_id
        {
            return None;
        }
        Some(Self {
            system,
            normal,
            raw_store,
        })
    }

    pub const fn system(self) -> M1WorkspaceBootPolicyProfile<'profile> {
        self.system
    }

    pub const fn normal(self) -> M1WorkspaceBootPolicyProfile<'profile> {
        self.normal
    }

    pub const fn raw_store(self) -> M1RawStorePolicyProfile {
        self.raw_store
    }

    /// Rebuild the pre-ELF RawStore root input from values already approved by this topology.
    /// This accessor is post-ELF reconciliation only; build producers must construct the same
    /// profile from their original local provisioning input before compiling the kernel.
    pub fn raw_store_root_build_profile(self) -> M1RawStoreRootBuildProfile {
        let role_id = |role| {
            let index = self
                .system
                .roles()
                .iter()
                .position(|candidate| *candidate == role)
                .expect("checked M1 SYSTEM roster contains each RawStore role");
            self.system.roots().roots()[index].root_role_id
        };
        let normal_assembler = self.normal.roles().iter()
            .position(|role| *role == M1BootEntryRole::Assembler)
            .expect("checked M1 NORMAL roster contains its Assembler");
        M1RawStoreRootBuildProfile::new(
            self.raw_store,
            role_id(M1BootEntryRole::RawStore),
            role_id(M1BootEntryRole::Audit),
            role_id(M1BootEntryRole::Package),
            role_id(M1BootEntryRole::Assembler),
            self.normal.roots().roots()[0].system_workspace_id,
            self.normal.roots().roots()[normal_assembler].root_role_id,
        )
        .expect("checked M1 SYSTEM root roles are nonzero and unique")
    }

    /// Project the SYSTEM M1 boot-root callers onto the existing RawStore boot binding shape.
    ///
    /// This is a read-only reconciliation prelude over the fully checked topology, including its
    /// final kernel approval. It is not a kernel/ELF compilation input, capability grant, runtime
    /// table switch, or evidence that the RawStore provider consumes the projection.
    pub fn system_boot_raw_bindings(self) -> [RawStoreBootDomainBinding; 3] {
        self.raw_store_root_build_profile().boot_bindings()
    }

    #[cfg(feature = "boot-handoff")]
    pub fn policy_digest(self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(M1_BOOT_TOPOLOGY_POLICY_DIGEST_DOMAIN);
        for (kind, workspace) in [(1u8, self.system), (2u8, self.normal)] {
            hasher.update(&[kind]);
            hasher.update(&workspace.kernel_revision_digest);
            hasher.update(&workspace.kernel_plan_object_index().to_le_bytes());
            hasher.update(&workspace.kernel_plan_digest);
            hasher.update(&workspace.kernel_image_object_index().to_le_bytes());
            hasher.update(&workspace.kernel_image_digest);
            hasher.update(&workspace.roots.policy_digest());
            hasher.update(&(workspace.roles().len() as u32).to_le_bytes());
            for role in workspace.roles() {
                hasher.update(&[*role as u8]);
            }
        }
        hasher.update(&(self.raw_store.bindings.len() as u32).to_le_bytes());
        for binding in self.raw_store.bindings {
            hasher.update(&[binding.caller as u8]);
            hasher.update(&binding.domain.raw().to_le_bytes());
            hasher.update(&binding.operation_mask.to_le_bytes());
        }
        *hasher.finalize().as_bytes()
    }
}

#[cfg(feature = "boot-handoff")]
fn hash_memory_limits(hasher: &mut blake3::Hasher, limits: MemoryPageLimits) {
    hasher.update(&limits.virtual_pages.to_le_bytes());
    hasher.update(&limits.preserve_pages.to_le_bytes());
    hasher.update(&limits.resident_pages.to_le_bytes());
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

    const fn metadata_domain(raw: u64) -> RawStoreDomainId {
        match RawStoreDomainId::new(raw) {
            Some(domain) => domain,
            None => panic!("valid test domain"),
        }
    }

    const fn metadata_profile() -> M1RawStoreRootBuildProfile {
        let raw_domains = [509, 731, 211, 907, 103, 613, 307, 809, 401];
        let mut bindings = [M1RawStoreCallerBinding {
            caller: M1RawStoreCaller::SystemPackage,
            domain: metadata_domain(raw_domains[0]),
            operation_mask: 1,
        }; 9];
        let mut index = 0;
        while index < bindings.len() {
            bindings[index] = M1RawStoreCallerBinding {
                caller: M1_RAW_STORE_CALLERS[index],
                domain: metadata_domain(raw_domains[index]),
                operation_mask: 1 << index,
            };
            index += 1;
        }
        let raw_store = match M1RawStorePolicyProfile::new(&bindings) {
            Some(profile) => profile,
            None => panic!("valid test policy"),
        };
        match M1RawStoreRootBuildProfile::new(raw_store, 77, 83, 19, 41, 2, 11) {
            Some(profile) => profile,
            None => panic!("valid test roles"),
        }
    }

    const METADATA_PROFILE: M1RawStoreRootBuildProfile = metadata_profile();
    const METADATA_BYTES: [u8; M1RawStoreRootBuildProfile::ELF_METADATA_BYTES] =
        METADATA_PROFILE.elf_metadata();

    fn raw_store_policy() -> M1RawStorePolicyProfile {
        let bindings: [M1RawStoreCallerBinding; 9] =
            core::array::from_fn(|index| M1RawStoreCallerBinding {
                caller: M1_RAW_STORE_CALLERS[index],
                domain: RawStoreDomainId::new(index as u64 + 1).unwrap(),
                operation_mask: 1,
            });
        M1RawStorePolicyProfile::new(&bindings).unwrap()
    }

    const ENTRY: EntryContractId = EntryContractId::new([0xC3; 16]).unwrap();
    const HANDLES: [MachineInitialHandlePolicy; 1] = [MachineInitialHandlePolicy {
        initial_handle_plan_digest: [3; 32],
        handle_index: 0,
        deadline_window_ticks: 10,
        publication: MachineHandlePublicationProfile::None,
    }];
    const BLOCK_DEVICE_HANDLES: [MachineInitialHandlePolicy; 1] = [MachineInitialHandlePolicy {
        publication: MachineHandlePublicationProfile::Device(MachineDevicePolicyProfile {
            platform_resource_digest: [0xB1; 32],
            device_class: DeviceClass::Block,
            isolation: DmaIsolation::NoIommuBounce,
            grant_rights: crate::device_gateway::DEVICE_RIGHT_MAP_MMIO,
            activation_policy_revision: 1,
            normal_block_start_lba: 1,
            logical_block_bytes: 512,
        }),
        ..HANDLES[0]
    }];
    const ENTROPY_DEVICE_HANDLES: [MachineInitialHandlePolicy; 1] = [MachineInitialHandlePolicy {
        publication: MachineHandlePublicationProfile::Device(MachineDevicePolicyProfile {
            platform_resource_digest: [0xB2; 32],
            device_class: DeviceClass::Entropy,
            isolation: DmaIsolation::NoIommuBounce,
            grant_rights: crate::device_gateway::DEVICE_RIGHT_MAP_MMIO,
            activation_policy_revision: 1,
            normal_block_start_lba: 0,
            logical_block_bytes: 0,
        }),
        ..HANDLES[0]
    }];
    const ENDPOINT_RULES: [InvocationPolicyRuleProfile; 1] = [InvocationPolicyRuleProfile {
        ordinary_phase: 0,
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
    fn ordinary_uart_policy_is_explicit_and_digest_bound() {
        let roots = [root(1, 0, true, false), root(2, 1, false, true)];
        let original = BootServiceSetPolicyProfile::new(&roots).unwrap();
        let policy = MachineDevicePolicyProfile {
            platform_resource_digest: [0x43; 32], device_class: DeviceClass::Uart,
            isolation: DmaIsolation::NoIommuBounce,
            grant_rights: crate::uart_driver::UART_DEVICE_RIGHTS,
            activation_policy_revision: 1, normal_block_start_lba: 0, logical_block_bytes: 0,
        };
        let approved = original.with_ordinary_device_policy(policy).unwrap();
        assert_eq!(original.ordinary_device_policy(), None);
        assert_eq!(approved.ordinary_device_policy(), Some(policy));
        assert!(original.with_ordinary_uart_target([1; 32], 3).is_none());
        assert!(approved.with_ordinary_uart_target([0; 32], 3).is_none());
        let selected = approved.with_ordinary_uart_target([1; 32], 3).unwrap();
        assert_eq!(selected.ordinary_uart_target(), Some(([1; 32], 3)));
        assert!(original.with_ordinary_device_policy(MachineDevicePolicyProfile {
            grant_rights: policy.grant_rights | crate::device_gateway::DEVICE_RIGHT_BIND_DMA, ..policy
        }).is_none());
        #[cfg(feature = "boot-handoff")]
        {
            assert_ne!(original.policy_digest(), approved.policy_digest());
            assert_ne!(approved.policy_digest(), selected.policy_digest());
            assert_ne!(selected.policy_digest(), approved.with_ordinary_uart_target([1; 32], 2)
                .unwrap().policy_digest());
            let changed = original.with_ordinary_device_policy(MachineDevicePolicyProfile {
                platform_resource_digest: [0x44; 32], ..policy
            }).unwrap();
            assert_ne!(approved.policy_digest(), changed.policy_digest());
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

    const MEMORY_LIMITS: MemoryPageLimits = MemoryPageLimits {
        virtual_pages: 1024,
        preserve_pages: 512,
        resident_pages: 256,
    };
    const ROOT_MEMORY: [MachineBootRootMemoryPolicy; 2] = [
        MachineBootRootMemoryPolicy {
            root_role_id: 1,
            limits: MEMORY_LIMITS,
        },
        MachineBootRootMemoryPolicy {
            root_role_id: 2,
            limits: MEMORY_LIMITS,
        },
    ];
    const MEMORY_POLICY: BootServiceSetMemoryPolicyProfile<'static> =
        BootServiceSetMemoryPolicyProfile {
            workspace: MEMORY_LIMITS,
            reserves: MachineMemoryReserves {
                machine_pages: 512,
                workspace_pages: 512,
                pager_pages: 128,
                reclaim_pages: 64,
            },
            roots: &ROOT_MEMORY,
        };

    #[test]
    fn memory_policy_requires_exact_roots_and_finite_independent_ceilings() {
        let roots = [root(1, 0, true, false), root(2, 1, false, true)];
        // Each child may reach the parent ceiling; this does not reserve their sum.
        let set =
            BootServiceSetPolicyProfile::new_with_runtime_memory(&roots, &MEMORY_POLICY).unwrap();
        assert_eq!(set.runtime_memory(), Some(&MEMORY_POLICY));
        assert!(BootServiceSetPolicyProfile::new(&roots)
            .unwrap()
            .runtime_memory()
            .is_none());

        for count in [0, 1] {
            let policy = BootServiceSetMemoryPolicyProfile {
                roots: &ROOT_MEMORY[..count],
                ..MEMORY_POLICY
            };
            assert!(
                BootServiceSetPolicyProfile::new_with_runtime_memory(&roots, &policy).is_none()
            );
        }
        let mut wrong_roles = ROOT_MEMORY;
        wrong_roles.swap(0, 1);
        let policy = BootServiceSetMemoryPolicyProfile {
            roots: &wrong_roles,
            ..MEMORY_POLICY
        };
        assert!(BootServiceSetPolicyProfile::new_with_runtime_memory(&roots, &policy).is_none());

        for dimension in 0..3 {
            for value in [u64::MAX / 4096 + 1, u64::MAX] {
                let mut policy = MEMORY_POLICY;
                match dimension {
                    0 => policy.workspace.virtual_pages = value,
                    1 => policy.workspace.preserve_pages = value,
                    _ => policy.workspace.resident_pages = value,
                }
                assert!(
                    BootServiceSetPolicyProfile::new_with_runtime_memory(&roots, &policy).is_none()
                );
            }
            let mut children = ROOT_MEMORY;
            match dimension {
                0 => children[1].limits.virtual_pages += 1,
                1 => children[1].limits.preserve_pages += 1,
                _ => children[1].limits.resident_pages += 1,
            }
            let policy = BootServiceSetMemoryPolicyProfile {
                roots: &children,
                ..MEMORY_POLICY
            };
            assert!(
                BootServiceSetPolicyProfile::new_with_runtime_memory(&roots, &policy).is_none()
            );
        }
        let mut narrow = roots;
        narrow[1].layout_window_end = narrow[1].layout_window_start + 4096;
        assert!(
            BootServiceSetPolicyProfile::new_with_runtime_memory(&narrow, &MEMORY_POLICY).is_none()
        );

        let mut children = ROOT_MEMORY;
        children[1].limits.preserve_pages = 0; // Reloadable residency does not need Preserve.
        children[0].limits = MemoryPageLimits {
            virtual_pages: 0,
            preserve_pages: 0,
            resident_pages: 0,
        };
        let policy = BootServiceSetMemoryPolicyProfile {
            roots: &children,
            ..MEMORY_POLICY
        };
        assert!(BootServiceSetPolicyProfile::new_with_runtime_memory(&roots, &policy).is_some());
    }

    #[test]
    fn memory_reserves_reject_sum_and_byte_overflow() {
        let roots = [root(1, 0, true, false), root(2, 1, false, true)];
        assert_eq!(MEMORY_POLICY.reserves.total_pages(), Some(1216));
        for dimension in 0..4 {
            for value in [u64::MAX / 4096, u64::MAX] {
                let mut policy = MEMORY_POLICY;
                match dimension {
                    0 => policy.reserves.machine_pages = value,
                    1 => policy.reserves.workspace_pages = value,
                    2 => policy.reserves.pager_pages = value,
                    _ => policy.reserves.reclaim_pages = value,
                }
                assert!(
                    BootServiceSetPolicyProfile::new_with_runtime_memory(&roots, &policy).is_none()
                );
            }
        }
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn memory_policy_digest_binds_every_ceiling_reserve_and_charge_identity() {
        let roots = [root(1, 0, true, false), root(2, 1, false, true)];
        let live = BootServiceSetPolicyProfile::new(&roots)
            .unwrap()
            .policy_digest();
        let digest = BootServiceSetPolicyProfile::new_with_runtime_memory(&roots, &MEMORY_POLICY)
            .unwrap()
            .policy_digest();
        assert_ne!(digest, live);
        for dimension in 0..7 {
            let mut policy = MEMORY_POLICY;
            match dimension {
                0 => policy.workspace.virtual_pages += 1,
                1 => policy.workspace.preserve_pages += 1,
                2 => policy.workspace.resident_pages += 1,
                3 => policy.reserves.machine_pages += 1,
                4 => policy.reserves.workspace_pages += 1,
                5 => policy.reserves.pager_pages += 1,
                _ => policy.reserves.reclaim_pages += 1,
            }
            assert_ne!(
                digest,
                BootServiceSetPolicyProfile::new_with_runtime_memory(&roots, &policy)
                    .unwrap()
                    .policy_digest()
            );
        }
        for index in 0..ROOT_MEMORY.len() {
            for dimension in 0..3 {
                let mut children = ROOT_MEMORY;
                match dimension {
                    0 => children[index].limits.virtual_pages -= 1,
                    1 => children[index].limits.preserve_pages -= 1,
                    _ => children[index].limits.resident_pages -= 1,
                }
                let policy = BootServiceSetMemoryPolicyProfile {
                    roots: &children,
                    ..MEMORY_POLICY
                };
                assert_ne!(
                    digest,
                    BootServiceSetPolicyProfile::new_with_runtime_memory(&roots, &policy)
                        .unwrap()
                        .policy_digest()
                );
            }
        }
        for dimension in 0..3 {
            let mut changed = roots;
            for root in &mut changed {
                match dimension {
                    0 => root.system_workspace_id += 1,
                    1 => root.workspace_generation += 1,
                    _ => root.charge_policy_revision += 1,
                }
            }
            assert_ne!(
                digest,
                BootServiceSetPolicyProfile::new_with_runtime_memory(&changed, &MEMORY_POLICY)
                    .unwrap()
                    .policy_digest()
            );
        }
        assert_eq!(
            live,
            BootServiceSetPolicyProfile::new(&roots)
                .unwrap()
                .policy_digest()
        );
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

        let memory = [MachineOrdinaryMemoryPolicyProfile {
            source_object_id: [0x41; 32],
            instance: 2,
            image_member: 1,
            image_offset: 0x4000,
            image_page_count: 25,
            image_security_class: crate::memory_security::MemorySecurityClass::SystemSecret,
            stack_security_class: crate::memory_security::MemorySecurityClass::Ordinary,
            anonymous_security_class: crate::memory_security::MemorySecurityClass::SystemSecret,
        }];
        let with_memory = profile.with_ordinary_memory_profiles(&memory).unwrap();
        assert_eq!(with_memory.ordinary_memory_profiles(), memory.as_slice());
        let stack_only = MachineOrdinaryMemoryPolicyProfile {
            image_member: 0, image_offset: 0, image_page_count: 0,
            image_security_class: crate::memory_security::MemorySecurityClass::Ordinary,
            ..memory[0]
        };
        assert!(stack_only.is_well_formed());
        assert!(!MachineOrdinaryMemoryPolicyProfile { image_member: 1, ..stack_only }.is_well_formed());
        assert!(!MachineOrdinaryMemoryPolicyProfile { image_offset: 4096, ..stack_only }.is_well_formed());
        assert!(!MachineOrdinaryMemoryPolicyProfile {
            image_security_class: crate::memory_security::MemorySecurityClass::SystemSecret,
            ..stack_only
        }.is_well_formed());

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
            let mut changed_memory = memory;
            changed_memory[0].anonymous_security_class =
                crate::memory_security::MemorySecurityClass::Ordinary;
            let changed_memory = profile.with_ordinary_memory_profiles(&changed_memory).unwrap();
            assert_ne!(with_memory.policy_digest(), changed_memory.policy_digest());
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

    #[test]
    fn m1_boot_topology_validates_stages_and_kernel_revisions() {
        let mut system_roots = [
            root(1, 0, true, false),
            root(2, 1, false, true),
            root(3, 1 << 1, false, false),
            root(4, 1 << 2, false, false),
            root(5, 1 << 2, false, false),
            root(6, 1 << 2 | 1 << 3, false, false),
            root(7, 1 << 2 | 1 << 4, false, false),
            root(8, 1 << 2 | 1 << 5, false, false),
            root(11, 1 << 2 | 1 << 5 | 1 << 7, false, false),
        ];
        system_roots[3].initial_handles = &BLOCK_DEVICE_HANDLES;
        system_roots[4].initial_handles = &ENTROPY_DEVICE_HANDLES;
        const ASSEMBLER_HANDLES: [MachineInitialHandlePolicy;
            crate::system_boot::M1_SYSTEM_ASSEMBLER_INITIAL_HANDLE_COUNT] = {
            let mut handles =
                [HANDLES[0]; crate::system_boot::M1_SYSTEM_ASSEMBLER_INITIAL_HANDLE_COUNT];
            let mut index = 0;
            while index < handles.len() {
                handles[index].handle_index = index as u32;
                index += 1;
            }
            handles[5].publication = MachineHandlePublicationProfile::SystemLaunchIssuer(
                MachineSystemLaunchIssuerProfile {
        checked_source: None,
                    workspace_id: 1,
                    workspace_generation: 1,
                    owner_role_id: 11,
                    kernel_abi_revision: crate::kernel_abi::KERNEL_ABI_REVISION,
                    execution_class: ExecutionClass::NativeRv64Integer,
                    child_ceiling: 1,
                    draft_ceiling: 2,
                    staged_ceiling: 16,
                },
            );
            handles
        };
        system_roots[8].initial_handles = &ASSEMBLER_HANDLES;
        system_roots[8].initial_handle_count = ASSEMBLER_HANDLES.len() as u32;
        let mut normal_roots = [
            root(1, 0, true, false),
            root(2, 1, false, true),
            root(3, 1 << 1, false, false),
            root(11, 1 << 2, false, false),
        ];
        for entry in &mut normal_roots {
            entry.system_workspace_id = 2;
        }
        let system_memory_roots: [MachineBootRootMemoryPolicy; 9] =
            core::array::from_fn(|index| MachineBootRootMemoryPolicy {
                root_role_id: system_roots[index].root_role_id,
                limits: MEMORY_LIMITS,
            });
        let normal_memory_roots: [MachineBootRootMemoryPolicy; 4] =
            core::array::from_fn(|index| MachineBootRootMemoryPolicy {
                root_role_id: normal_roots[index].root_role_id,
                limits: MEMORY_LIMITS,
            });
        let system_memory = BootServiceSetMemoryPolicyProfile {
            roots: &system_memory_roots,
            ..MEMORY_POLICY
        };
        let normal_memory = BootServiceSetMemoryPolicyProfile {
            roots: &normal_memory_roots,
            ..MEMORY_POLICY
        };
        let system_set =
            BootServiceSetPolicyProfile::new_with_runtime_memory(&system_roots, &system_memory)
                .unwrap();
        let normal_set =
            BootServiceSetPolicyProfile::new_with_runtime_memory(&normal_roots, &normal_memory)
                .unwrap();
        assert!(M1WorkspaceBootPolicyProfile::check_local_roots(true, system_set).is_some());
        assert!(M1WorkspaceBootPolicyProfile::check_local_roots(false, normal_set).is_some());
        assert!(M1WorkspaceBootPolicyProfile::check_local_roots(false, system_set).is_none());
        assert!(M1WorkspaceBootPolicyProfile::check_local_roots(true, normal_set).is_none());
        let system =
            M1WorkspaceBootPolicyProfile::new(true, system_set, [0x11; 32], [0x12; 32], [0x13; 32])
                .unwrap();
        let normal = M1WorkspaceBootPolicyProfile::new(
            false, normal_set, [0x21; 32], [0x22; 32], [0x23; 32],
        )
        .unwrap();
        let raw_store = raw_store_policy();
        let topology = M1BootTopologyPolicyProfile::new(system, normal, raw_store).unwrap();
        let raw_build = topology.raw_store_root_build_profile();
        assert_eq!(raw_build.root_role_id(), 6);
        assert_eq!(raw_build.raw_store(), raw_store);
        assert_eq!(
            raw_build.boot_bindings(),
            topology.system_boot_raw_bindings()
        );
        let bindings = topology.system_boot_raw_bindings();
        assert_eq!(bindings.map(|binding| binding.root_role_id), [3, 8, 11]);
        assert_eq!(bindings.map(|binding| binding.domain.raw()), [5, 1, 4]);
        assert!(crate::raw_store_service::raw_store_boot_domain_bindings_are_canonical(&bindings));

        // Role IDs are machine values, not enum ordinals. Reorder them independently of roster
        // positions and verify the caller/domain/mask tuples remain paired after canonical sort.
        let reordered_ids = [41, 19, 83, 7, 66, 3, 28, 55, 12];
        let mut reordered_roots = system_roots;
        for (root, role) in reordered_roots.iter_mut().zip(reordered_ids) {
            root.root_role_id = role;
        }
        const REORDERED_ASSEMBLER_HANDLES: [MachineInitialHandlePolicy;
            crate::system_boot::M1_SYSTEM_ASSEMBLER_INITIAL_HANDLE_COUNT] = {
            let mut handles = ASSEMBLER_HANDLES;
            if let MachineHandlePublicationProfile::SystemLaunchIssuer(ref mut issuer) =
                handles[5].publication
            {
                issuer.owner_role_id = 12;
            }
            handles
        };
        reordered_roots[8].initial_handles = &REORDERED_ASSEMBLER_HANDLES;
        let reordered_memory_roots: [MachineBootRootMemoryPolicy; 9] =
            core::array::from_fn(|index| MachineBootRootMemoryPolicy {
                root_role_id: reordered_roots[index].root_role_id,
                limits: MEMORY_LIMITS,
            });
        let reordered_memory = BootServiceSetMemoryPolicyProfile {
            roots: &reordered_memory_roots,
            ..MEMORY_POLICY
        };
        let reordered_set = BootServiceSetPolicyProfile::new_with_runtime_memory(
            &reordered_roots,
            &reordered_memory,
        )
        .unwrap();
        let reordered_system = M1WorkspaceBootPolicyProfile::new(
            true,
            reordered_set,
            [0x31; 32],
            [0x32; 32],
            [0x33; 32],
        )
        .unwrap();

        let mut changed_raw_bindings = raw_store.bindings();
        changed_raw_bindings[0].domain = RawStoreDomainId::new(731).unwrap();
        changed_raw_bindings[0].operation_mask = 3;
        changed_raw_bindings[3].domain = RawStoreDomainId::new(211).unwrap();
        changed_raw_bindings[3].operation_mask = 5;
        changed_raw_bindings[4].domain = RawStoreDomainId::new(509).unwrap();
        changed_raw_bindings[4].operation_mask = 9;
        let changed_raw = M1RawStorePolicyProfile::new(&changed_raw_bindings).unwrap();
        let changed_topology =
            M1BootTopologyPolicyProfile::new(reordered_system, normal, changed_raw).unwrap();
        let changed_projection = changed_topology.system_boot_raw_bindings();
        assert_eq!(
            changed_projection.map(|binding| binding.root_role_id),
            [12, 55, 83]
        );
        assert_eq!(
            changed_projection.map(|binding| binding.domain.raw()),
            [211, 731, 509]
        );
        assert_eq!(
            changed_projection.map(|binding| binding.operation_mask),
            [5, 3, 9]
        );

        // The existing provider gate accepts only direct SYSTEM BootRoot identities represented
        // by this derived table. It does not infer a role from a caller enum or request payload.
        fn received(
            caller: crate::kernel_abi::ReceivedCallerIdentity,
        ) -> crate::kernel_abi::ReceivedInvocationEnvelope {
            use crate::kernel_abi::{
                AbsoluteDeadline, ReceivedInvocationEnvelope, MAX_DESCRIPTOR_WORDS,
                MAX_HANDLE_ATTACHMENTS,
            };
            ReceivedInvocationEnvelope {
                expects_reply: true,
                delegated: false,
                interface_revision: crate::raw_store_service::RAW_STORE_SERVICE_INTERFACE_REVISION,
                operation: crate::kernel_abi::OperationId(1),
                inline_count: 0,
                descriptor_word_count: 0,
                attachment_count: 0,
                delegation_depth: 0,
                deadline: AbsoluteDeadline::new(100, 3),
                call_slot: 1,
                call_generation: 1,
                audit_trace_epoch: 3,
                audit_trace_sequence: 1,
                endpoint_slot: 9,
                endpoint_generation: 1,
                endpoint_epoch: 1,
                origin: caller,
                current_sender: caller,
                inline_words: [0; 2],
                descriptor_words: [0; MAX_DESCRIPTOR_WORDS as usize],
                attachments: [crate::kernel_abi::RawHandle::INVALID;
                    MAX_HANDLE_ATTACHMENTS as usize],
            }
        }
        let boot_identity = |role: u64| crate::kernel_abi::ReceivedCallerIdentity {
            process_slot: 4,
            process_generation: 2,
            subject_kind: crate::kernel_abi::ReceivedSubjectKind::BootRoot,
            issuer_kind: crate::kernel_abi::ReceivedIssuerKind::BootServiceSet,
            workspace_generation: 1,
            subject_primary: 5,
            subject_role: role,
            workspace_id: 1,
            package_instance_id: role + 100,
            issuer_revision: 5,
        };
        for (index, role) in [3, 8, 11].into_iter().enumerate() {
            assert_eq!(
                crate::raw_store_service::authorize_raw_store_boot_request(
                    received(boot_identity(role)),
                    5,
                    1,
                    &bindings,
                ),
                Some(RawStoreDomainId::new([5, 1, 4][index]).unwrap())
            );
        }
        let mut request = received(boot_identity(55));
        request.operation = crate::kernel_abi::OperationId(2);
        assert_eq!(
            crate::raw_store_service::authorize_raw_store_boot_request(
                request,
                5,
                1,
                &changed_projection,
            ),
            Some(RawStoreDomainId::new(731).unwrap())
        );
        let mut request = received(boot_identity(12));
        request.operation = crate::kernel_abi::OperationId(3);
        assert_eq!(
            crate::raw_store_service::authorize_raw_store_boot_request(
                request,
                5,
                1,
                &changed_projection,
            ),
            Some(RawStoreDomainId::new(211).unwrap())
        );
        let mut request = received(boot_identity(83));
        request.operation = crate::kernel_abi::OperationId(2);
        assert_eq!(
            crate::raw_store_service::authorize_raw_store_boot_request(
                request,
                5,
                1,
                &changed_projection,
            ),
            None
        );
        for binding in changed_projection {
            for operation in 1..=10 {
                let mut request = received(boot_identity(binding.root_role_id));
                request.operation = crate::kernel_abi::OperationId(operation);
                let expected = if binding.operation_mask & (1 << (operation - 1)) != 0 {
                    Some(binding.domain)
                } else {
                    None
                };
                assert_eq!(
                    crate::raw_store_service::authorize_raw_store_boot_request(
                        request,
                        5,
                        1,
                        &changed_projection,
                    ),
                    expected,
                    "role {} operation {}",
                    binding.root_role_id,
                    operation
                );
            }
        }
        let mut denied = boot_identity(6); // SYSTEM RawStore provider is not its own client.
        assert_eq!(
            crate::raw_store_service::authorize_raw_store_boot_request(
                received(denied),
                5,
                1,
                &bindings
            ),
            None
        );
        denied = boot_identity(0); // Missing/invalid root role.
        assert_eq!(
            crate::raw_store_service::authorize_raw_store_boot_request(
                received(denied),
                5,
                1,
                &bindings
            ),
            None
        );
        denied = boot_identity(8);
        denied.subject_primary = 6;
        denied.issuer_revision = 6;
        assert_eq!(
            crate::raw_store_service::authorize_raw_store_boot_request(
                received(denied),
                5,
                1,
                &bindings
            ),
            None
        );
        denied = boot_identity(8);
        denied.issuer_kind = crate::kernel_abi::ReceivedIssuerKind::Assembler;
        assert_eq!(
            crate::raw_store_service::authorize_raw_store_boot_request(
                received(denied),
                5,
                1,
                &bindings
            ),
            None
        );
        denied = boot_identity(8);
        denied.subject_role = 10;
        assert_eq!(
            crate::raw_store_service::authorize_raw_store_boot_request(
                received(denied),
                5,
                1,
                &bindings
            ),
            None
        );
        denied = boot_identity(normal.roots().roots()[3].root_role_id);
        denied.workspace_id = 2; // Normal uses the same local role value in another workspace.
        assert!(received(denied).is_well_formed());
        assert_eq!(
            crate::raw_store_service::authorize_raw_store_boot_request(
                received(denied),
                5,
                1,
                &bindings
            ),
            None
        );
        let mut delegated = received(boot_identity(8));
        delegated.delegated = true;
        delegated.delegation_depth = 1;
        assert_eq!(
            crate::raw_store_service::authorize_raw_store_boot_request(delegated, 5, 1, &bindings),
            None
        );
        let mut sender_drift = received(boot_identity(8));
        sender_drift.current_sender = boot_identity(11);
        assert_eq!(
            crate::raw_store_service::authorize_raw_store_boot_request(
                sender_drift,
                5,
                1,
                &bindings
            ),
            None
        );
        let mut no_reply = received(boot_identity(8));
        no_reply.expects_reply = false;
        assert_eq!(
            crate::raw_store_service::authorize_raw_store_boot_request(no_reply, 5, 1, &bindings),
            None
        );
        let mut ordinary_user = boot_identity(8);
        ordinary_user.subject_kind = crate::kernel_abi::ReceivedSubjectKind::User;
        ordinary_user.issuer_kind = crate::kernel_abi::ReceivedIssuerKind::Assembler;
        ordinary_user.subject_primary = 77;
        ordinary_user.subject_role = 0;
        ordinary_user.issuer_revision = 5;
        assert!(received(ordinary_user).is_well_formed());
        assert_eq!(
            crate::raw_store_service::authorize_raw_store_boot_request(
                received(ordinary_user),
                5,
                1,
                &bindings
            ),
            None
        );
        denied = boot_identity(8);
        denied.subject_kind = crate::kernel_abi::ReceivedSubjectKind::System;
        denied.issuer_kind = crate::kernel_abi::ReceivedIssuerKind::Assembler;
        denied.package_instance_id = denied.subject_role;
        assert!(received(denied).is_well_formed());
        assert_eq!(
            crate::raw_store_service::authorize_raw_store_boot_request(
                received(denied),
                5,
                1,
                &bindings
            ),
            None
        );
        #[cfg(feature = "boot-handoff")]
        assert_eq!(
            topology.policy_digest(),
            [
                // Independently serialized from the fixture's complete policy fields:
                // ABI 24 -> 25 at 14 root/issuer fields, plus the SYSTEM Assembler
                // test table growing from seven to eight dummy slots. No real provider
                // or publication is implied by this policy digest fixture.
                153, 73, 11, 114, 21, 94, 64, 67, 109, 216, 49, 86, 183, 88, 144, 231, 212, 119,
                116, 109, 144, 166, 201, 218, 93, 210, 164, 90, 126, 55, 208, 90,
            ]
        );
        assert_eq!(
            (
                system.kernel_plan_object_index(),
                system.kernel_image_object_index()
            ),
            (36, 37)
        );
        assert_eq!(
            (
                normal.kernel_plan_object_index(),
                normal.kernel_image_object_index()
            ),
            (16, 17)
        );
        assert!(topology.system().roles()[..3]
            .iter()
            .all(|role| role.is_foundation()));
        assert!(topology.normal().roles()[3..]
            .iter()
            .all(|role| !role.is_foundation()));
        assert!(M1BootTopologyPolicyProfile::new(system, system, raw_store).is_none());
        assert!(M1WorkspaceBootPolicyProfile::new(
            false, system_set, [0x11; 32], [0x12; 32], [0x13; 32]
        )
        .is_none());
        for (revision, plan, image) in [
            ([0; 32], [0x12; 32], [0x13; 32]),
            ([0x11; 32], [0; 32], [0x13; 32]),
            ([0x11; 32], [0x12; 32], [0; 32]),
        ] {
            assert!(
                M1WorkspaceBootPolicyProfile::new(true, system_set, revision, plan, image)
                    .is_none()
            );
        }
        let mut missing_audit_dependency = system_roots;
        missing_audit_dependency[3].direct_dependency_mask = 0;
        let incomplete = BootServiceSetPolicyProfile::new_with_runtime_memory(
            &missing_audit_dependency,
            &system_memory,
        )
        .unwrap();
        assert!(M1WorkspaceBootPolicyProfile::new(
            true, incomplete, [0x11; 32], [0x12; 32], [0x13; 32]
        )
        .is_none());

        for missing_device_index in [3, 4] {
            let mut missing_device = system_roots;
            missing_device[missing_device_index].initial_handles = &HANDLES;
            let missing_device_set = BootServiceSetPolicyProfile::new_with_runtime_memory(
                &missing_device,
                &system_memory,
            )
            .unwrap();
            assert!(M1WorkspaceBootPolicyProfile::new(
                true,
                missing_device_set,
                [0x11; 32],
                [0x12; 32],
                [0x13; 32]
            )
            .is_none());
        }

        let normal_device_handles = [MachineInitialHandlePolicy {
            publication: MachineHandlePublicationProfile::Device(MachineDevicePolicyProfile {
                platform_resource_digest: [0xD3; 32],
                device_class: DeviceClass::Uart,
                isolation: DmaIsolation::NoIommuBounce,
                grant_rights: crate::device_gateway::DEVICE_RIGHT_MAP_MMIO,
                activation_policy_revision: 1,
                normal_block_start_lba: 0,
                logical_block_bytes: 0,
            }),
            ..HANDLES[0]
        }];
        let mut normal_with_device = normal_roots;
        normal_with_device[3].initial_handles = &normal_device_handles;
        let normal_device_set = BootServiceSetPolicyProfile::new_with_runtime_memory(
            &normal_with_device,
            &normal_memory,
        )
        .unwrap();
        assert!(M1WorkspaceBootPolicyProfile::new(
            false,
            normal_device_set,
            [0x21; 32],
            [0x22; 32],
            [0x23; 32]
        )
        .is_none());

        #[cfg(feature = "boot-handoff")]
        {
            assert_ne!(topology.policy_digest(), [0; 32]);
            for index in 0..9 {
                let mut changed_bindings = raw_store.bindings();
                changed_bindings[index].domain = RawStoreDomainId::new(index as u64 + 10).unwrap();
                let changed_policy = M1RawStorePolicyProfile::new(&changed_bindings).unwrap();
                assert_ne!(
                    topology.policy_digest(),
                    M1BootTopologyPolicyProfile::new(system, normal, changed_policy)
                        .unwrap()
                        .policy_digest()
                );
                changed_bindings = raw_store.bindings();
                changed_bindings[index].operation_mask = 3;
                let changed_policy = M1RawStorePolicyProfile::new(&changed_bindings).unwrap();
                assert_ne!(
                    topology.policy_digest(),
                    M1BootTopologyPolicyProfile::new(system, normal, changed_policy)
                        .unwrap()
                        .policy_digest()
                );
            }
            let changed = M1WorkspaceBootPolicyProfile::new(
                false, normal_set, [0x24; 32], [0x22; 32], [0x23; 32],
            )
            .unwrap();
            assert_ne!(
                topology.policy_digest(),
                M1BootTopologyPolicyProfile::new(system, changed, raw_store)
                    .unwrap()
                    .policy_digest()
            );
            for (system_plan, system_image, normal_plan, normal_image) in [
                ([0x14; 32], [0x13; 32], [0x22; 32], [0x23; 32]),
                ([0x12; 32], [0x14; 32], [0x22; 32], [0x23; 32]),
                ([0x12; 32], [0x13; 32], [0x24; 32], [0x23; 32]),
                ([0x12; 32], [0x13; 32], [0x22; 32], [0x24; 32]),
            ] {
                let changed_system = M1WorkspaceBootPolicyProfile::new(
                    true,
                    system_set,
                    [0x11; 32],
                    system_plan,
                    system_image,
                )
                .unwrap();
                let changed_normal = M1WorkspaceBootPolicyProfile::new(
                    false,
                    normal_set,
                    [0x21; 32],
                    normal_plan,
                    normal_image,
                )
                .unwrap();
                assert_ne!(
                    topology.policy_digest(),
                    M1BootTopologyPolicyProfile::new(changed_system, changed_normal, raw_store)
                        .unwrap()
                        .policy_digest()
                );
            }
        }
    }

    #[test]
    fn m1_raw_store_callers_are_ordered_unique_and_digest_bound() {
        let baseline = raw_store_policy();
        let mut duplicate_domain = baseline.bindings();
        duplicate_domain[1].domain = duplicate_domain[0].domain;
        assert!(M1RawStorePolicyProfile::new(&duplicate_domain).is_none());

        let mut wrong_order = baseline.bindings();
        wrong_order.swap(0, 1);
        assert!(M1RawStorePolicyProfile::new(&wrong_order).is_none());
        let mut repeated_caller = baseline.bindings();
        repeated_caller[8].caller = repeated_caller[0].caller;
        assert!(M1RawStorePolicyProfile::new(&repeated_caller).is_none());

        let mut unknown_mask = baseline.bindings();
        unknown_mask[0].operation_mask =
            1 << crate::raw_store_service::RAW_STORE_SERVICE_OPERATIONS.len();
        assert!(M1RawStorePolicyProfile::new(&unknown_mask).is_none());

        let mut zero_mask = baseline.bindings();
        zero_mask[0].operation_mask = 0;
        assert!(M1RawStorePolicyProfile::new(&zero_mask).is_none());
    }

    #[test]
    fn m1_provider_domain_projection_sorts_actual_values_without_losing_callers() {
        let mut bindings = raw_store_policy().bindings();
        let domains = [509, 731, 211, 907, 103, 613, 307, 809, 401];
        for (index, (binding, domain)) in bindings.iter_mut().zip(domains).enumerate() {
            binding.domain = RawStoreDomainId::new(domain).unwrap();
            binding.operation_mask = 1 << index;
        }
        let profile = M1RawStorePolicyProfile::new(&bindings).unwrap();
        assert_eq!(
            profile.domains().map(RawStoreDomainId::raw),
            [103, 211, 307, 401, 509, 613, 731, 809, 907]
        );
        assert_eq!(
            profile.bindings().map(|binding| binding.caller),
            M1_RAW_STORE_CALLERS
        );
        assert_eq!(
            profile.bindings().map(|binding| binding.operation_mask),
            [1, 2, 4, 8, 16, 32, 64, 128, 256]
        );
    }

    #[test]
    fn m1_raw_store_root_build_profile_pairs_actual_roles_with_semantic_callers() {
        let mut bindings = raw_store_policy().bindings();
        let domains = [509, 731, 211, 907, 103, 613, 307, 809, 401];
        let masks = [1, 2, 4, 8, 16, 32, 64, 128, 256];
        for index in 0..bindings.len() {
            bindings[index].domain = RawStoreDomainId::new(domains[index]).unwrap();
            bindings[index].operation_mask = masks[index];
        }
        let raw_store = M1RawStorePolicyProfile::new(&bindings).unwrap();
        let profile = M1RawStoreRootBuildProfile::new(raw_store, 77, 83, 19, 41, 2, 11).unwrap();
        assert_eq!(profile.root_role_id(), 77);
        assert_eq!(
            profile.domains().map(RawStoreDomainId::raw),
            [103, 211, 307, 401, 509, 613, 731, 809, 907]
        );
        let boot = profile.boot_bindings();
        assert_eq!(boot.map(|binding| binding.root_role_id), [19, 41, 83]);
        assert_eq!(boot.map(|binding| binding.domain.raw()), [509, 907, 103]);
        assert_eq!(boot.map(|binding| binding.operation_mask), [1, 8, 16]);
        for (caller, expected) in [
            (M1RawStoreCaller::SystemPackage, boot[0]),
            (M1RawStoreCaller::SystemAssembler, boot[1]),
            (M1RawStoreCaller::SystemAudit, boot[2]),
        ] {
            assert_eq!(profile.boot_binding(caller), Some(expected));
        }
        for caller in [
            M1RawStoreCaller::SystemIdentity,
            M1RawStoreCaller::SystemCredential,
            M1RawStoreCaller::NormalAssembler,
            M1RawStoreCaller::NormalVfs,
            M1RawStoreCaller::NormalEnvironment,
        ] {
            assert_eq!(profile.boot_binding(caller), None);
        }
        let normal_audit=profile.boot_binding(M1RawStoreCaller::NormalAudit).unwrap();
        assert_eq!((normal_audit.root_role_id,normal_audit.domain.raw(),normal_audit.operation_mask),(83,307,64));
        assert_eq!(M1RawStoreRootBuildProfile::STAGING_SLOT_COUNT, 9);
        assert_eq!(M1RawStoreRootBuildProfile::STAGING_PAGE_COUNT, 576);

        assert!(M1RawStoreRootBuildProfile::new(raw_store, 0, 83, 19, 41, 2, 11).is_none());
        assert!(M1RawStoreRootBuildProfile::new(raw_store, 77, 77, 19, 41, 2, 11).is_none());
        assert!(M1RawStoreRootBuildProfile::new(raw_store, 77, 83, 83, 41, 2, 11).is_none());
        assert!(M1RawStoreRootBuildProfile::new(raw_store, 77, 83, 19, 19, 2, 11).is_none());
    }

    #[test]
    fn m1_raw_store_elf_metadata_is_exact_and_zero_fills_reserved_bytes() {
        assert_eq!(&METADATA_BYTES[0..8], b"SOSMRW01");
        assert_eq!(&METADATA_BYTES[8..10], &[2, 0]);
        assert_eq!(&METADATA_BYTES[10..16], &[0; 6]);
        for (index, role) in [77u64, 83, 19, 41].into_iter().enumerate() {
            let offset = 16 + index * 8;
            assert_eq!(&METADATA_BYTES[offset..offset + 8], &role.to_le_bytes());
        }
        assert_eq!(&METADATA_BYTES[48..52], &9u32.to_le_bytes());
        assert_eq!(&METADATA_BYTES[52..56], &[0; 4]);
        assert_eq!(&METADATA_BYTES[200..208], &2u64.to_le_bytes());
        assert_eq!(&METADATA_BYTES[208..216], &11u64.to_le_bytes());

        let bindings = METADATA_PROFILE.raw_store().bindings();
        for (index, binding) in bindings.into_iter().enumerate() {
            let offset = 56 + index * 16;
            assert_eq!(METADATA_BYTES[offset], binding.caller as u8);
            assert_eq!(
                &METADATA_BYTES[offset + 1..offset + 3],
                &binding.operation_mask.to_le_bytes()
            );
            assert_eq!(&METADATA_BYTES[offset + 3..offset + 8], &[0; 5]);
            assert_eq!(
                &METADATA_BYTES[offset + 8..offset + 16],
                &binding.domain.raw().to_le_bytes()
            );
        }
    }

    // Metadata here is synthetic policy input, not an authenticated workspace pair or runtime grant.

    #[test]
    fn m1_peer_import_machine_subset_is_role_and_workspace_bounded() {
        use crate::boot_root::{BootHandleSourceKind, InitialHandleIntent, NO_ROOT_INDEX};
        let intent = |interface_id, interface_revision| InitialHandleIntent {
            target_slot: 0,
            source_kind: BootHandleSourceKind::M1SystemEndpointClient,
            resource_key: 0xA55A,
            source_root_index: NO_ROOT_INDEX,
            interface_revision,
            rights: crate::kernel_abi::ENDPOINT_RIGHT_INVOKE,
            operation_budget: 8,
            delegation_depth: 0,
            resource_units: 1,
            interface_id,
        };
        let package = intent(
            crate::package_catalog_service::INTERFACE_ID,
            crate::package_catalog_service::INTERFACE_REVISION,
        );
        let raw = intent(
            crate::raw_store_service::RAW_STORE_SERVICE_INTERFACE_ID,
            crate::raw_store_service::RAW_STORE_SERVICE_INTERFACE_REVISION,
        );

        assert_eq!(
            m1_system_endpoint_import_operations(false, 3, package, 3),
            Some(3)
        );
        assert_eq!(
            m1_system_endpoint_import_operations(false, 3, package, 31),
            Some(31)
        );
        assert_eq!(
            m1_system_endpoint_import_operations(false, 3, package, 4),
            Some(4)
        );
        assert_eq!(
            m1_system_endpoint_import_operations(false, 2, raw, 0x05f7),
            Some(0x05f7)
        );
        assert_eq!(
            m1_system_endpoint_import_operations(false, 2, package, 3),
            None
        );
        assert_eq!(
            m1_system_endpoint_import_operations(false, 3, package, 32),
            Some(32)
        );
        assert_eq!(
            m1_system_endpoint_import_operations(false, 3, package, 63),
            Some(63)
        );
        assert_eq!(
            m1_system_endpoint_import_operations(false, 3, package, 64),
            None
        );
        assert_eq!(
            m1_system_endpoint_import_operations(false, 3, package, 0),
            None
        );
        assert_eq!(
            m1_system_endpoint_import_operations(true, 3, package, 3),
            None
        );

        let mut old_local_kind = package;
        old_local_kind.source_kind = BootHandleSourceKind::EndpointClient;
        assert_eq!(
            m1_system_endpoint_import_operations(false, 3, old_local_kind, 3),
            None
        );
        let mut local_root_index = package;
        local_root_index.source_root_index = 2;
        assert_eq!(
            m1_system_endpoint_import_operations(false, 3, local_root_index, 3),
            None
        );
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn peer_endpoint_policy_digest_binds_variant_and_exact_operation_subset() {
        let digest_for = |publication| {
            let handles: &'static [MachineInitialHandlePolicy] =
                std::boxed::Box::leak(std::boxed::Box::new([MachineInitialHandlePolicy {
                    publication,
                    ..HANDLES[0]
                }]));
            let mut roots = [root(1, 0, true, false), root(2, 1, false, true)];
            roots[1].initial_handles = handles;
            BootServiceSetPolicyProfile::new(&roots)
                .unwrap()
                .policy_digest()
        };

        let none = digest_for(MachineHandlePublicationProfile::None);
        let package_subset =
            digest_for(MachineHandlePublicationProfile::PeerEndpoint { operation_mask: 3 });
        let narrower_subset =
            digest_for(MachineHandlePublicationProfile::PeerEndpoint { operation_mask: 1 });
        assert_ne!(none, package_subset);
        assert_ne!(package_subset, narrower_subset);
    }
}
