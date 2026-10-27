//! D114/C3 BootService bundle authenticity and object-integrity gate.
//!
//! The canonical decoder lives in `shared::boot_bundle` because HiveBase and SoS must agree on
//! exact bytes.  This module adds the SoS-owned checks: the private-handoff receipt must identify
//! these exact bytes, every object digest must match, and every root must target the running
//! kernel ABI. Success is deliberately *not* a BootGenerationId or StartPermit: root schemas and
//! their cross-root graph must pass machine policy here, then capacity/materialization and
//! lifecycle consumers must still complete before generation binding.

// Cargo feature unification must not select a wire revision without its local admission path.
const _: () = assert!(
    shared::boot_memory_import::BOOT_MEMORY_IMPORT_STREAM_REVISION
        == if cfg!(feature = "c4-memory-import") {
            6
        } else {
            5
        },
    "select c4-memory-import on the consumer crate, not only on shared"
);

#[cfg(feature = "c4-memory-import")]
use shared::{boot_memory_import::BootMemoryImportPolicy, resource_policy::MemoryPageLimits};

use core::marker::PhantomData;
use core::mem::MaybeUninit;
use shared::boot_bundle::{
    boot_bundle_digest, boot_object_digest, BootBundleAuthenticityReceipt, BootBundleError,
    BootBundleSourceLeaseReceipt, BootBundleView, BootObjectKind, MAX_BOOT_ROOTS,
};
use shared::boot_kernel::{
    kernel_bootstrap_binding_digest, KernelBootstrapPlanError, KernelBootstrapPlanView,
};
use shared::boot_policy::{
    BootServiceSetPolicyProfile, M1WorkspaceBootPolicyProfile, MachineBulkBufferWindowProfile,
    MachineDriverDmaWindowProfile, MachineEndpointPolicyProfile, MachineHandlePublicationProfile,
    MachineSystemLaunchIssuerProfile, M1_FOUNDATION_ROOT_COUNT,
};

use shared::block_service::{BLOCK_SERVICE_INTERFACE_ID, BLOCK_SERVICE_INTERFACE_REVISION};
use shared::boot_root::{
    BootExecutionContextPlan, BootHandleSourceKind, BootRootPlanError, InitialHandleIntent,
    InitialHandlePlanView, RootImageMappingKind, RootImagePlanHeader, RootImagePlanView,
    MAX_INITIAL_HANDLE_ENTRIES, MAX_ROOT_IMAGE_MAPPINGS, ROOT_PAGE_BYTES,
};
use shared::device_gateway::DEVICE_RIGHT_BIND_DMA;
use shared::entropy_source::{ENTROPY_SOURCE_INTERFACE_ID, ENTROPY_SOURCE_INTERFACE_REVISION};
use shared::identity_service::{
    INTERFACE_ID as IDENTITY_INTERFACE_ID, INTERFACE_REVISION as IDENTITY_INTERFACE_REVISION,
};
use shared::kernel_abi::{
    BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID, ENDPOINT_RIGHT_INVOKE, KERNEL_ABI_REVISION,
};
use shared::memory_service::{MM_SYSTEM_MEMORY_INTERFACE_ID, MM_SYSTEM_MEMORY_INTERFACE_REVISION};
use shared::raw_store_service::{
    RAW_STORE_SERVICE_INTERFACE_ID, RAW_STORE_SERVICE_INTERFACE_REVISION,
};
use shared::startup_abi::{EntryContractId, StartupDataHeader};
use shared::system_boot::{
    BLOCK_DRIVER_DMA_BUFFER_DEADLINE_WINDOW_TICKS, BLOCK_DRIVER_DMA_BUFFER_OPERATION_BUDGET,
    BLOCK_DRIVER_ENTRY_CONTRACT_ID, BLOCK_DRIVER_SERVICE_ENDPOINT_QUEUE_UNITS,
    C3_BLOCK_DRIVER_ROOT_INDEX, C3_ENTROPY_ROOT_INDEX, C3_RAW_STORE_ROOT_INDEX,
    C3_RNG_DRIVER_ROOT_INDEX, C3_ROOT_ROLE_IDS, CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS,
    CREDENTIAL_BULK_OPERATION_BUDGET, CREDENTIAL_BULK_PAGE_COUNT, CREDENTIAL_ENTRY_CONTRACT_ID,
    CREDENTIAL_IDENTITY_CLIENT_SLOT, CREDENTIAL_IDENTITY_PROFILE_KEY, CREDENTIAL_RAW_CLIENT_SLOT,
    CREDENTIAL_RAW_READ_PROFILE_KEY, CREDENTIAL_ROOT_INDEX,
    ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS, ENTROPY_SOURCE_BULK_MODE,
    ENTROPY_SOURCE_BULK_OPERATION_BUDGET, ENTROPY_SOURCE_BULK_PAGE_COUNT,
    ENTROPY_SOURCE_BULK_PROFILE_KEY, ENTROPY_SOURCE_CLIENT_RIGHTS, ENTROPY_SOURCE_CLIENT_SLOT,
    ENTROPY_SOURCE_QUEUE_UNITS, IDENTITY_QUEUE_UNITS, QEMU_VIRT_M1_ROOT_ROLE_IDS,
    RAW_STORE_BLOCK_BUFFER_DEADLINE_WINDOW_TICKS, RAW_STORE_BLOCK_BUFFER_MODE,
    RAW_STORE_BLOCK_BUFFER_OPERATION_BUDGET, RAW_STORE_BLOCK_BUFFER_PAGE_COUNT,
    RAW_STORE_BLOCK_CLIENT_RIGHTS, RAW_STORE_BLOCK_ENDPOINT_SLOT, RAW_STORE_BLOCK_READ_PROFILE_KEY,
    RAW_STORE_BLOCK_WRITE_PROFILE_KEY, RAW_STORE_ENTRY_CONTRACT_ID,
    RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS,
};

use crate::lifecycle::RootRoleId;

const DRIVER_DMA_WINDOW_POLICY_DIGEST_DOMAIN: &[u8] = b"ScriptOS DriverDmaWindowPolicy v1\0";
const BULK_BUFFER_WINDOW_POLICY_DIGEST_DOMAIN: &[u8] = b"ScriptOS BulkBufferWindowPolicy v1\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootGenerationVerificationError {
    Structure(BootBundleError),
    ReceiptLengthMismatch,
    ReceiptSequenceMismatch,
    ReceiptDigestMismatch,
    SourceLeaseAttemptMismatch,
    SourceLeaseSlotMismatch,
    SourceLeaseLengthMismatch,
    SourceLeaseDigestMismatch,
    SourceLeaseLocalIdentityMismatch,
    ObjectDigestMismatch {
        index: u32,
    },
    KernelPlan(KernelBootstrapPlanError),
    KernelImageObjectMismatch,
    KernelAbiMismatch {
        root_index: u32,
        found: u32,
    },
    RootPlan {
        root_index: u32,
        error: BootRootPlanError,
    },
    RootImageObjectMismatch {
        root_index: u32,
    },
    RootImagePolicyDenied {
        root_index: u32,
    },
    RootSetPolicyDenied,
    RootRoleMismatch {
        root_index: u32,
    },
    PackageRevisionMismatch {
        root_index: u32,
    },
    ExecutionContextPolicyDenied {
        root_index: u32,
    },
    HandlePlanPolicyDenied {
        root_index: u32,
    },
    InitialHandleGrantPolicyDenied {
        root_index: u32,
        handle_index: u32,
    },
    EndpointProfilePolicyDenied {
        root_index: u32,
        handle_index: u32,
    },
    MachineFacetProfilePolicyDenied {
        root_index: u32,
        handle_index: u32,
    },
    DeviceProfilePolicyDenied {
        root_index: u32,
        handle_index: u32,
    },
    DriverDmaWindowPolicyDenied {
        root_index: u32,
    },
    BulkBufferWindowPolicyDenied {
        root_index: u32,
    },
    LaunchTimeoutPolicyDenied {
        root_index: u32,
    },
    LayoutPolicyDenied {
        root_index: u32,
    },
    ReadyContractPolicyDenied {
        root_index: u32,
    },
    InvalidRootStartPermit {
        root_index: u32,
    },
    MissingRootStartPermit {
        root_index: u32,
    },
    InvalidBootMemoryHandoff {
        root_index: u32,
    },
    MissingBootMemoryHandoff,
    BootMemoryHandoffPolicyDenied {
        root_index: u32,
    },
    InvalidMemoryControl {
        root_index: u32,
    },
    MissingMemoryControl,
    MemoryControlPolicyDenied {
        root_index: u32,
    },
    MemoryControlRootMismatch {
        handoff_root_index: u32,
        control_root_index: u32,
    },
    DuplicateEndpointProvider {
        resource_key: u64,
    },
    MissingEndpointProvider {
        root_index: u32,
        resource_key: u64,
    },
    EndpointContractMismatch {
        root_index: u32,
        resource_key: u64,
    },
    EndpointDependencyMissing {
        root_index: u32,
        provider_index: u32,
    },
    BlueprintCapacityExceeded,
}

impl From<BootBundleError> for BootGenerationVerificationError {
    fn from(error: BootBundleError) -> Self {
        Self::Structure(error)
    }
}

/// Exact authenticated bytes with canonical root/object tables and verified object contents.
///
/// This value is intentionally borrowed from the boot-reserved buffer.  It cannot outlive or
/// silently substitute the bytes covered by the receipt.  It is not yet a generation authority.
#[derive(Clone, Copy, Debug)]
pub struct AuthenticatedBootBundle<'a> {
    view: BootBundleView<'a>,
    receipt: BootBundleAuthenticityReceipt,
}

/// Root plans, grant intents and their cross-root graph have passed SoS semantic policy.
///
/// This is still a borrowed proof over exact authenticated bytes, not a BootGenerationId. Runtime
/// capacity, resident ownership and object-generation allocation must all preflight afterward.
#[derive(Debug)]
pub struct SemanticallyVerifiedBootBundle<'a> {
    authenticated: AuthenticatedBootBundle<'a>,
    foundation_root_mask: u16,
    ordinary_device_policy: Option<shared::boot_policy::MachineDevicePolicyProfile>,
    ordinary_uart_target: Option<([u8; 32], u16)>,
    ordinary_identity_target: Option<([u8; 32], u16)>,
    ordinary_environment_target: Option<([u8;32],u16)>,
    ordinary_bulk_windows: [Option<shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile>; shared::boot_policy::MAX_ORDINARY_BULK_WINDOW_PROFILES],
    ordinary_memory_profiles: [Option<shared::boot_policy::MachineOrdinaryMemoryPolicyProfile>; shared::boot_policy::MAX_ORDINARY_MEMORY_PROFILES],
    ordinary_peer_export: Option<shared::boot_policy::MachineOrdinaryPeerExportProfile>,
    #[cfg(feature = "c4-memory-import")]
    memory_policy: BootMemoryImportPolicy,
    #[cfg(feature = "c4-memory-import")]
    memory_limits: [MemoryPageLimits; MAX_BOOT_ROOTS],
    layout_window_starts: [u64; MAX_BOOT_ROOTS],
    layout_window_ends: [u64; MAX_BOOT_ROOTS],
    max_stack_random_paddings: [u64; MAX_BOOT_ROOTS],
    launch_timeout_ticks: [u64; MAX_BOOT_ROOTS],
    initial_handle_deadline_windows: [[u64; MAX_INITIAL_HANDLE_ENTRIES]; MAX_BOOT_ROOTS],
    endpoint_profiles:
        [[Option<BootEndpointPolicyProfile>; MAX_INITIAL_HANDLE_ENTRIES]; MAX_BOOT_ROOTS],
    /// Zero means no approved peer import. Retained in the same source-lifetime proof as the
    /// signed intent; this subset cannot produce a local Endpoint or authenticate a live peer.
    peer_endpoint_operation_masks: [[u16; MAX_INITIAL_HANDLE_ENTRIES]; MAX_BOOT_ROOTS],
    machine_facet_profiles:
        [[Option<BootMachineFacetPolicyProfile>; MAX_INITIAL_HANDLE_ENTRIES]; MAX_BOOT_ROOTS],
    /// Boot-critical device ownership is one exact driver root per physical resource. A root may
    /// therefore carry at most one boot Device request; ordinary post-boot drivers are assembled
    /// through the resource-service activation path instead of inflating this source proof into
    /// a dense `roots × handles × device-profile` matrix.
    device_profiles: [Option<(u32, BootDevicePolicyProfile)>; MAX_BOOT_ROOTS],
    /// One independently approved factory per root, frozen in the original source proof.
    system_issuer_profiles: [Option<(u32, MachineSystemLaunchIssuerProfile)>; MAX_BOOT_ROOTS],
    driver_dma_window_counts: [u32; MAX_BOOT_ROOTS],
    driver_dma_window_policy_digests: [[u8; 32]; MAX_BOOT_ROOTS],
    driver_dma_window_profiles:
        [[Option<MachineDriverDmaWindowProfile>; MAX_ROOT_IMAGE_MAPPINGS]; MAX_BOOT_ROOTS],
    bulk_buffer_window_counts: [u32; MAX_BOOT_ROOTS],
    bulk_buffer_window_policy_digests: [[u8; 32]; MAX_BOOT_ROOTS],
    bulk_buffer_window_profiles:
        [[Option<MachineBulkBufferWindowProfile>; MAX_ROOT_IMAGE_MAPPINGS]; MAX_BOOT_ROOTS],
    /// Exact machine-approved ReadyContract digest for each canonical root. This is copied from
    /// policy before the source lease can be released and is the sole value accepted by ledger
    /// Ready admission.
    ready_contract_digests: [[u8; 32]; MAX_BOOT_ROOTS],
}

impl<'a> SemanticallyVerifiedBootBundle<'a> {
    pub const fn authenticated(&self) -> AuthenticatedBootBundle<'a> {
        self.authenticated
    }
}

/// Runtime-normalized, authority-free facts retained after the boot source is released.
///
/// This value deliberately contains no bundle offsets, executable bytes, runtime object
/// references, or locally minted BootGenerationId. The exact authenticated bundle digest remains
/// the identity of the signed input; this snapshot only makes bounded preflight possible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootGenerationBlueprint {
    #[cfg(feature = "c4-memory-import")]
    pub(crate) memory_policy: BootMemoryImportPolicy,
    pub bundle_digest: [u8; 32],
    pub kernel_binding_digest: [u8; 32],
    pub(crate) kernel_revision_digest: [u8; 32],
    pub kernel_plan_object_index: u32,
    pub kernel_plan_object_digest: [u8; 32],
    pub kernel_image_object_index: u32,
    pub kernel_image_object_digest: [u8; 32],
    pub boot_attempt: u64,
    pub physical_slot_generation: u64,
    pub trust_policy_epoch: u64,
    pub generation_sequence: u64,
    pub root_count: u32,
    pub pm_root_index: u32,
    pub mm_root_index: u32,
    /// Health classification approved by the same exact root policy, never by PM argv or role names.
    pub(crate) foundation_root_mask: u16,
    pub(crate) ordinary_device_policy: Option<shared::boot_policy::MachineDevicePolicyProfile>,
    pub(crate) ordinary_uart_target: Option<([u8; 32], u16)>,
    pub(crate) ordinary_identity_target: Option<([u8; 32], u16)>,
    pub(crate) ordinary_environment_target: Option<([u8;32],u16)>,
    pub(crate) ordinary_bulk_windows: [Option<shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile>; shared::boot_policy::MAX_ORDINARY_BULK_WINDOW_PROFILES],
    pub(crate) ordinary_memory_profiles: [Option<shared::boot_policy::MachineOrdinaryMemoryPolicyProfile>; shared::boot_policy::MAX_ORDINARY_MEMORY_PROFILES],
    pub(crate) ordinary_peer_export: Option<shared::boot_policy::MachineOrdinaryPeerExportProfile>,
    pub requirements: BootGenerationRequirements,
    roots: [Option<BootRootBlueprint>; MAX_BOOT_ROOTS],
}

/// Exact, semantically verified source retained for the whole root-materialization transaction.
///
/// The blueprint is only the bounded preflight projection; it deliberately contains no image
/// bytes or disk offsets and therefore can never be used as a second loader.  A materializer must
/// copy and seal every root through this borrowed value while the HiveBase boot-source lease is
/// still read-only, DMA-quiesced and live.  Only a later resident-materialization receipt may
/// replace this borrow and allow the source lease/boot reader to be released.
#[derive(Debug)]
pub struct BootGenerationMaterializationSource<'a> {
    semantic: SemanticallyVerifiedBootBundle<'a>,
    blueprint: BootGenerationBlueprint,
    source_lease: BootBundleSourceLeaseReceipt,
}

impl<'a> BootGenerationMaterializationSource<'a> {
    pub const fn blueprint(&self) -> BootGenerationBlueprint {
        self.blueprint
    }

    pub(crate) const fn blueprint_ref(&self) -> &BootGenerationBlueprint {
        &self.blueprint
    }

    pub const fn source_lease(&self) -> BootBundleSourceLeaseReceipt {
        self.source_lease
    }

    /// Obtain the exact authenticated objects for one root without preserving a disk address in
    /// runtime state.  All returned borrows are covered by the same bundle digest and source
    /// lifetime as this transaction.
    pub fn root(
        &self,
        root_index: usize,
    ) -> Result<BootRootMaterializationSource<'a>, BootGenerationVerificationError> {
        let view = self.semantic.authenticated().view();
        let blueprint = self
            .blueprint
            .root(root_index)
            .ok_or(BootGenerationVerificationError::BlueprintCapacityExceeded)?;
        let root = view.root(root_index)?;
        let image_plan = parse_image_plan(view, root_index)?;
        let execution_context = parse_execution_context(view, root_index)?;
        let initial_handles = parse_handle_plan(view, root_index)?;
        let image_bytes =
            view.object_bytes(image_plan.header().root_image_bytes_object as usize)?;
        Ok(BootRootMaterializationSource {
            blueprint,
            image_plan,
            execution_context,
            initial_handles,
            image_bytes,
            root_role_id: root.root_role_id,
            driver_dma_window_profiles: self.semantic.driver_dma_window_profiles[root_index],
            bulk_buffer_window_profiles: self.semantic.bulk_buffer_window_profiles[root_index],
        })
    }

    /// Recover the exact machine-policy approval for one signed intent while the protected
    /// source is still borrowed. The returned proof cannot outlive this source observation.
    pub(crate) fn initial_handle_approval(
        &self,
        root_index: usize,
        handle_index: usize,
    ) -> Result<BootInitialHandleGrantApproval<'_>, BootGenerationVerificationError> {
        let view = self.semantic.authenticated().view();
        let root = view.root(root_index)?;
        let blueprint = self
            .blueprint
            .root(root_index)
            .ok_or(BootGenerationVerificationError::BlueprintCapacityExceeded)?;
        if root.root_role_id != blueprint.role.raw() {
            return Err(BootGenerationVerificationError::BlueprintCapacityExceeded);
        }
        let handles = parse_handle_plan(view, root_index)?;
        let intent = handles.intent(handle_index).map_err(|error| {
            BootGenerationVerificationError::RootPlan {
                root_index: root_index as u32,
                error,
            }
        })?;
        let deadline_window_ticks =
            self.semantic.initial_handle_deadline_windows[root_index][handle_index];
        if deadline_window_ticks == 0 {
            return Err(
                BootGenerationVerificationError::InitialHandleGrantPolicyDenied {
                    root_index: root_index as u32,
                    handle_index: handle_index as u32,
                },
            );
        }
        Ok(BootInitialHandleGrantApproval {
            request: BootInitialHandleGrantRequest {
                bundle_digest: self.blueprint.bundle_digest,
                trust_policy_epoch: self.blueprint.trust_policy_epoch,
                root_index: root_index as u32,
                root_role: blueprint.role,
                initial_handle_plan_digest: blueprint.initial_handle_plan_digest,
                grant_policy_revision: handles.header().grant_policy_revision,
                handle_index: handle_index as u32,
                intent,
            },
            boot_attempt: self.source_lease.boot_attempt(),
            physical_slot_generation: self.source_lease.physical_slot_generation(),
            source_lease_epoch: self.source_lease.source_lease_epoch(),
            deadline_window_ticks,
            endpoint_profile: self.semantic.endpoint_profiles[root_index][handle_index],
            peer_endpoint_operation_mask: self.semantic.peer_endpoint_operation_masks[root_index]
                [handle_index],
            machine_facet_profile: self.semantic.machine_facet_profiles[root_index][handle_index],
            device_profile: self.semantic.device_profiles[root_index].and_then(
                |(approved_index, profile)| {
                    (approved_index as usize == handle_index).then_some(profile)
                },
            ),
            system_issuer_profile: self.semantic.system_issuer_profiles[root_index].and_then(
                |(approved_index, profile)| (approved_index as usize == handle_index).then_some(profile),
            ),
            _source: PhantomData,
        })
    }
}

/// Borrowed, exact input for one root materializer.  This value is neither a runtime image object
/// nor authority: it cannot outlive the protected boot source and contains no local object ids.
#[derive(Clone, Copy, Debug)]
pub struct BootRootMaterializationSource<'a> {
    pub blueprint: BootRootBlueprint,
    pub image_plan: RootImagePlanView<'a>,
    pub execution_context: BootExecutionContextPlan,
    pub initial_handles: InitialHandlePlanView<'a>,
    pub image_bytes: &'a [u8],
    pub root_role_id: u64,
    /// Source-lease-scoped canonical DMA policy accepted by semantic verification. Runtime
    /// publication authority is created only when the materializer binds these profiles to the
    /// exact initial Device ObjectRef inside MemoryControl's Prepared journal.
    pub driver_dma_window_profiles:
        [Option<MachineDriverDmaWindowProfile>; MAX_ROOT_IMAGE_MAPPINGS],
    /// Source-lease-scoped projection of the exact machine profiles accepted by semantic
    /// verification. Entries are canonical and dense up to
    /// `blueprint.bulk_buffer_window_count()`; they are data, not publication authority.
    pub bulk_buffer_window_profiles:
        [Option<MachineBulkBufferWindowProfile>; MAX_ROOT_IMAGE_MAPPINGS],
}

/// Complete authenticated context presented to machine policy for one signed initial handle.
/// This is a borrowed-verification input, not an authority, receipt or persistent boot object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootInitialHandleGrantRequest {
    pub bundle_digest: [u8; 32],
    pub trust_policy_epoch: u64,
    pub root_index: u32,
    pub root_role: RootRoleId,
    pub initial_handle_plan_digest: [u8; 32],
    pub grant_policy_revision: u32,
    pub handle_index: u32,
    pub intent: InitialHandleIntent,
}

/// Machine-approved immutable publication behavior for one provider intent. Identity fields,
/// interface and queue capacity remain in the exact grant request; this value supplies only the
/// non-disk operation/policy/trampoline facts needed by Endpoint publication.
/// Source-lease-scoped view of one immutable compile-time machine Endpoint profile. Keeping a
/// reference, rather than copying the profile into every `(root, handle)` semantic slot, also
/// prevents a second representation from drifting from the machine-policy digest input.
pub type BootEndpointPolicyProfile = &'static MachineEndpointPolicyProfile;

/// Machine-owned policy selected for one exact HiveBase/clock initial-handle intent.
///
/// The signed intent still fixes the interface, resource selector, rights and budget. This
/// profile supplies only machine-local behavior that must not be accepted from disk. It is an
/// authority-free semantic-verification result; the later machine-facet authority still binds an
/// actual root Process, lifecycle epoch, BootGeneration and ClockEpoch before minting an object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootMachineFacetPolicyProfile {
    pub operation_set_id: u64,
    pub facet_policy_id: u64,
}

/// Machine policy selected for one exact signed Device initial-handle intent. Runtime inventory
/// must still resolve the platform-resource digest to one Frozen PhysicalDeviceId and the device
/// gateway must return the exact class/isolation before a driver-local handle can be published.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootDevicePolicyProfile {
    pub platform_resource_digest: [u8; 32],
    pub device_class: shared::device_gateway::DeviceClass,
    pub isolation: shared::device_gateway::DmaIsolation,
    pub grant_rights: u64,
    pub activation_policy_revision: u64,
    pub normal_block_start_lba: u64,
    pub logical_block_bytes: u32,
}

impl BootDevicePolicyProfile {
    pub(crate) const fn is_well_formed(self) -> bool {
        let block_namespace_is_canonical = match self.device_class {
            shared::device_gateway::DeviceClass::Block => {
                self.normal_block_start_lba != 0
                    && self.logical_block_bytes >= 512
                    && self.logical_block_bytes <= 4096
                    && self.logical_block_bytes.is_power_of_two()
            }
            _ => self.normal_block_start_lba == 0 && self.logical_block_bytes == 0,
        };
        !digest_is_zero(self.platform_resource_digest)
            && self.grant_rights != 0
            && self.grant_rights & !shared::device_gateway::DEVICE_KNOWN_RIGHTS == 0
            && self.activation_policy_revision != 0
            && block_namespace_is_canonical
    }
}

impl BootMachineFacetPolicyProfile {
    pub(crate) const fn is_well_formed(self) -> bool {
        self.operation_set_id != 0 && self.facet_policy_id != 0
    }
}

const fn digest_is_zero(digest: [u8; 32]) -> bool {
    let mut index = 0;
    while index < digest.len() {
        if digest[index] != 0 {
            return false;
        }
        index += 1;
    }
    true
}

/// Machine-policy approval for one exact signed InitialHandleIntent.
///
/// This is neither a capability nor a lifetime-free receipt. Its lifetime is tied to the still
/// protected materialization source, while all signed identity fields are reconstructed from the
/// same authenticated bytes whose policy evaluation produced the deadline window. The typed
/// producer must still bind an exact runtime ObjectRef and the object's current RevocationStamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootInitialHandleGrantApproval<'source> {
    request: BootInitialHandleGrantRequest,
    boot_attempt: u64,
    physical_slot_generation: u64,
    source_lease_epoch: u64,
    deadline_window_ticks: u64,
    endpoint_profile: Option<BootEndpointPolicyProfile>,
    peer_endpoint_operation_mask: u16,
    machine_facet_profile: Option<BootMachineFacetPolicyProfile>,
    device_profile: Option<BootDevicePolicyProfile>,
    system_issuer_profile: Option<MachineSystemLaunchIssuerProfile>,
    _source: PhantomData<&'source ()>,
}

impl BootInitialHandleGrantApproval<'_> {
    pub(crate) const fn bundle_digest(&self) -> [u8; 32] {
        self.request.bundle_digest
    }

    pub(crate) const fn trust_policy_epoch(&self) -> u64 {
        self.request.trust_policy_epoch
    }

    pub(crate) const fn root_index(&self) -> u32 {
        self.request.root_index
    }

    pub(crate) const fn root_role(&self) -> RootRoleId {
        self.request.root_role
    }

    pub(crate) const fn initial_handle_plan_digest(&self) -> [u8; 32] {
        self.request.initial_handle_plan_digest
    }

    pub(crate) const fn grant_policy_revision(&self) -> u32 {
        self.request.grant_policy_revision
    }

    pub(crate) const fn handle_index(&self) -> u32 {
        self.request.handle_index
    }

    pub(crate) const fn intent(&self) -> InitialHandleIntent {
        self.request.intent
    }

    pub(crate) const fn boot_attempt(&self) -> u64 {
        self.boot_attempt
    }

    pub(crate) const fn physical_slot_generation(&self) -> u64 {
        self.physical_slot_generation
    }

    pub(crate) const fn source_lease_epoch(&self) -> u64 {
        self.source_lease_epoch
    }

    pub(crate) const fn deadline_window_ticks(&self) -> u64 {
        self.deadline_window_ticks
    }

    pub(crate) const fn endpoint_profile(&self) -> Option<BootEndpointPolicyProfile> {
        self.endpoint_profile
    }

    pub(crate) const fn peer_endpoint_operation_mask(&self) -> Option<u16> {
        if self.peer_endpoint_operation_mask == 0 {
            None
        } else {
            Some(self.peer_endpoint_operation_mask)
        }
    }

    pub(crate) const fn machine_facet_profile(&self) -> Option<BootMachineFacetPolicyProfile> {
        self.machine_facet_profile
    }

    pub(crate) const fn device_profile(&self) -> Option<BootDevicePolicyProfile> {
        self.device_profile
    }

    pub(crate) const fn system_issuer_profile(&self) -> Option<MachineSystemLaunchIssuerProfile> {
        self.system_issuer_profile
    }
}

impl BootGenerationBlueprint {
    #[cfg(all(test, feature = "source-caller-host"))]
    pub(crate) fn root_mut_for_caller_fault(&mut self, index: usize) -> &mut BootRootBlueprint {
        self.roots[index].as_mut().unwrap()
    }
    pub(crate) const fn root_is_foundation(&self, index: u32) -> bool {
        index < self.root_count
            && index < MAX_BOOT_ROOTS as u32
            && self.foundation_root_mask & (1u16 << index) != 0
    }

    pub fn root(&self, index: usize) -> Option<BootRootBlueprint> {
        self.roots.get(index).copied().flatten()
    }

    pub const fn driver_dma_window_count_total(self) -> Option<usize> {
        let mut root_index = 0usize;
        let mut total = 0usize;
        while root_index < self.root_count as usize {
            let Some(root) = self.roots[root_index] else {
                return None;
            };
            let Some(next) = total.checked_add(root.driver_dma_window_count as usize) else {
                return None;
            };
            total = next;
            root_index += 1;
        }
        Some(total)
    }

    pub const fn bulk_buffer_window_count_total(self) -> Option<usize> {
        let mut root_index = 0usize;
        let mut total = 0usize;
        while root_index < self.root_count as usize {
            let Some(root) = self.roots[root_index] else {
                return None;
            };
            let Some(next) = total.checked_add(root.bulk_buffer_window_count as usize) else {
                return None;
            };
            total = next;
            root_index += 1;
        }
        Some(total)
    }
}

#[cfg(all(test, feature = "c4-memory-import"))]
pub(crate) const fn memory_limits_for_test() -> MemoryPageLimits {
    MemoryPageLimits {
        virtual_pages: 1024,
        preserve_pages: 512,
        resident_pages: 256,
    }
}

#[cfg(all(test, feature = "c4-memory-import"))]
pub(crate) const fn memory_policy_for_test() -> BootMemoryImportPolicy {
    BootMemoryImportPolicy {
        machine_policy_epoch: 3,
        system_workspace_id: 7,
        workspace_generation: 1,
        boot_service_set_policy_digest: [0x95; 32],
        workspace_limits: memory_limits_for_test(),
        reserves: shared::boot_policy::MachineMemoryReserves {
            machine_pages: 16,
            workspace_pages: 8,
            pager_pages: 4,
            reclaim_pages: 4,
        },
    }
}

#[cfg(test)]
pub(crate) fn boot_generation_blueprint_for_test(
    bundle_digest: [u8; 32],
    root_count: u32,
    pm_root_index: u32,
    mm_root_index: u32,
    requirements: BootGenerationRequirements,
    roots: [Option<BootRootBlueprint>; MAX_BOOT_ROOTS],
) -> BootGenerationBlueprint {
    BootGenerationBlueprint {
        #[cfg(feature = "c4-memory-import")]
        memory_policy: memory_policy_for_test(),
        bundle_digest,
        kernel_binding_digest: [0x11; 32],
        kernel_revision_digest: [0x14; 32],
        kernel_plan_object_index: 1,
        kernel_plan_object_digest: [0x12; 32],
        kernel_image_object_index: 2,
        kernel_image_object_digest: [0x13; 32],
        boot_attempt: 1,
        physical_slot_generation: 1,
        trust_policy_epoch: 1,
        generation_sequence: 1,
        root_count,
        pm_root_index,
        mm_root_index,
        foundation_root_mask: if root_count >= MAX_BOOT_ROOTS as u32 {
            u16::MAX
        } else {
            ((1u32 << root_count) - 1) as u16
        },
        ordinary_device_policy: None,
        ordinary_uart_target: None,
        ordinary_identity_target: None,
        ordinary_environment_target: None,
        ordinary_bulk_windows: [None; shared::boot_policy::MAX_ORDINARY_BULK_WINDOW_PROFILES],
        ordinary_memory_profiles: [None; shared::boot_policy::MAX_ORDINARY_MEMORY_PROFILES],
        ordinary_peer_export: None,
        requirements,
        roots,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootRootBlueprint {
    #[cfg(feature = "c4-memory-import")]
    pub(crate) memory_limits: MemoryPageLimits,
    pub root_index: u32,
    pub role: RootRoleId,
    /// Direct StartAfter edges. Bit N names root-table index N; transitive readiness is enforced by
    /// the generation ledger, not expanded into this signed graph snapshot.
    pub dependency_mask: u16,
    pub root_image_plan_digest: [u8; 32],
    pub execution_context_digest: [u8; 32],
    pub initial_handle_plan_digest: [u8; 32],
    pub root_image_bytes_digest: [u8; 32],
    pub package_revision_digest: [u8; 32],
    /// Exact machine-policy-approved ReadyContract digest. A non-zero caller report is not enough
    /// to publish Ready; the ledger compares it with this source-independent fact.
    pub ready_contract_digest: [u8; 32],
    /// Exact machine-policy-approved EntryContract carried by canonical StartupData.
    pub entry_contract: EntryContractId,
    /// Machine policy approved relative BootMonotonic ceiling. The materializer snapshots one
    /// trusted clock epoch and checked-adds this value; it is never interpreted as an absolute
    /// disk-provided deadline.
    pub launch_timeout_ticks: u64,
    pub layout_window_start: u64,
    pub layout_window_end: u64,
    pub max_stack_random_padding: u64,
    pub mapping_count: u32,
    pub startup_abi_revision: u16,
    pub startup_mapping_index: u32,
    pub startup_data_offset: u32,
    pub startup_data_bytes: u32,
    pub initial_handle_count: u32,
    pub immutable_image_pages: u64,
    pub private_image_pages: u64,
    pub zeroed_private_pages: u64,
    /// Source-independent binding evidence for the canonical machine-policy set. This digest is
    /// not an authority: before source release the materializer must move the exact verified
    /// profiles and initial Device identity into MemoryControl and reproduce both fields.
    pub(crate) driver_dma_window_count: u32,
    pub(crate) driver_dma_window_policy_digest: [u8; 32],
    pub(crate) bulk_buffer_window_count: u32,
    pub(crate) bulk_buffer_window_policy_digest: [u8; 32],
}

impl BootRootBlueprint {
    pub const fn resident_pages(self) -> u64 {
        self.immutable_image_pages + self.private_image_pages + self.zeroed_private_pages
    }

    pub const fn driver_dma_window_count(self) -> u32 {
        self.driver_dma_window_count
    }

    pub const fn driver_dma_window_policy_digest(self) -> [u8; 32] {
        self.driver_dma_window_policy_digest
    }

    pub const fn bulk_buffer_window_count(self) -> u32 {
        self.bulk_buffer_window_count
    }

    pub const fn bulk_buffer_window_policy_digest(self) -> [u8; 32] {
        self.bulk_buffer_window_policy_digest
    }
}

/// Checked minimum demand derived from all canonical root plans.
///
/// Page-table pages and final virtual placement are intentionally absent: they depend on the
/// locally selected randomized bases and must be added by the materializer's exact capacity
/// reservation. Treating this value alone as a capacity permit is an architecture violation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BootGenerationRequirements {
    pub root_processes: u32,
    pub root_threads: u32,
    pub root_address_spaces: u32,
    pub root_start_permits: u32,
    pub root_launch_authorities: u32,
    pub system_issuer_authorities: u32,
    pub ordinary_child_authorities: u32,
    pub mapping_records: u32,
    pub memory_objects: u32,
    pub initial_handle_slots: u32,
    pub endpoint_objects: u32,
    pub device_objects: u32,
    pub immutable_image_pages: u64,
    pub private_image_pages: u64,
    pub zeroed_private_pages: u64,
}

impl BootGenerationRequirements {
    pub const fn launch_authority_slots(self) -> Option<u32> {
        match self.root_launch_authorities.checked_add(self.system_issuer_authorities) {
            Some(roots) => roots.checked_add(self.ordinary_child_authorities),
            None => None,
        }
    }
    pub const fn resident_pages(self) -> u64 {
        self.immutable_image_pages + self.private_image_pages + self.zeroed_private_pages
    }
}

/// Machine/kernel policy for signed root launch requirements.
///
/// Authentication proves provenance, not resource authority. The generic parser therefore cannot
/// approve loader revisions, SYSTEM workspace identities, accounting profiles, interface-local
/// rights, or HiveBase gateway facets. A production implementation must accept all three signed
/// requirement classes before semantic verification can succeed.
pub trait BootRootPolicy {
    fn ordinary_device_policy(&self) -> Option<shared::boot_policy::MachineDevicePolicyProfile> {
        None
    }
    fn ordinary_uart_target(&self) -> Option<([u8; 32], u16)> { None }
    fn ordinary_identity_target(&self) -> Option<([u8; 32], u16)> { None }
    fn ordinary_environment_target(&self)->Option<([u8;32],u16)> {None}
    fn ordinary_bulk_windows(&self) -> &[shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile] { &[] }
    fn ordinary_memory_profiles(&self) -> &[shared::boot_policy::MachineOrdinaryMemoryPolicyProfile] { &[] }
    fn ordinary_peer_exports(&self) -> &[shared::boot_policy::MachineOrdinaryPeerExportProfile] { &[] }
    /// Facts from the same sealed machine profile; omission rejects C4 admission.
    #[cfg(feature = "c4-memory-import")]
    fn runtime_memory_policy(&self) -> Option<BootMemoryImportPolicy> {
        None
    }

    #[cfg(feature = "c4-memory-import")]
    fn runtime_memory_limits(
        &self,
        _root_index: u32,
        _root_role_id: u64,
    ) -> Option<MemoryPageLimits> {
        None
    }

    fn allows_root_set(&self, bundle: BootBundleView<'_>) -> bool;

    /// Exact health closure for the approved root set. Omission or bits outside the set reject it.
    fn foundation_root_mask(&self, root_count: u32) -> Option<u16>;

    fn allows_image_plan(
        &self,
        root_index: u32,
        root_role_id: u64,
        plan: RootImagePlanHeader,
        startup: StartupDataHeader,
    ) -> bool;

    fn allows_execution_context(
        &self,
        root_index: u32,
        root_role_id: u64,
        context: BootExecutionContextPlan,
    ) -> bool;

    fn ready_contract_digest(&self, root_index: u32, root_role_id: u64) -> Option<[u8; 32]>;

    /// Validate the initial handle plan against the exact machine profile.
    fn allows_handle_plan(
        &self,
        root_index: u32,
        root_role_id: u64,
        plan: InitialHandlePlanView<'_>,
    ) -> bool;

    /// Approve one exact signed intent and return its finite relative BootMonotonic lifetime.
    ///
    /// Returning only a window is deliberate: rights, interface-local operation budget and
    /// delegation depth are exact-or-reject and remain the signed values. A later materializer
    /// snapshots trusted BootMonotonic once and checked-adds this window; neither this policy
    /// boundary nor the bundle may supply an absolute deadline or a RevocationStamp.
    fn initial_handle_deadline_window_ticks(
        &self,
        request: BootInitialHandleGrantRequest,
    ) -> Option<u64>;

    /// Resolve the non-disk publication behavior for one exact EndpointProvider request.
    /// `None` or any zero field rejects the whole generation. This result is frozen beside the
    /// grant window and may not be recomputed by the materializer.
    fn endpoint_profile(
        &self,
        request: BootInitialHandleGrantRequest,
    ) -> Option<BootEndpointPolicyProfile>;

    /// Resolve the finite machine-owned subset for an exact signed M1 SYSTEM peer import.
    /// No default policy may admit it. The result is frozen in the original borrowed proof.
    fn peer_endpoint_operation_mask(&self, _request: BootInitialHandleGrantRequest) -> Option<u16> {
        None
    }

    fn system_issuer_profile(&self, _request: BootInitialHandleGrantRequest) -> Option<MachineSystemLaunchIssuerProfile> {
        None
    }

    /// Resolve the machine-local operation/policy profile for an exact HiveBaseGateway or
    /// BootMonotonicClock request. Signed resource/interface fields remain exact-or-reject; this
    /// output is frozen in the semantic proof and cannot be recomputed during materialization.
    fn machine_facet_profile(
        &self,
        request: BootInitialHandleGrantRequest,
    ) -> Option<BootMachineFacetPolicyProfile>;

    /// Resolve the machine-owned physical-resource selector and activation constraints for one
    /// exact signed Device request. The returned digest is resolved only against Frozen inventory;
    /// neither disk bytes nor the VU may supply a PhysicalDeviceId.
    fn device_profile(
        &self,
        request: BootInitialHandleGrantRequest,
    ) -> Option<BootDevicePolicyProfile>;

    /// Return the complete canonical machine allowlist for boot-resident DMA windows of one root.
    /// The generic verifier binds every entry to the exact image and handle plans before copying
    /// it into the source-independent blueprint.
    fn driver_dma_windows(
        &self,
        root_index: u32,
        root_role_id: u64,
    ) -> &[MachineDriverDmaWindowProfile];

    /// Return the complete canonical machine allowlist for ordinary Endpoint-bound bulk Buffer
    /// windows of one root. The verifier binds owner mappings and exact Endpoint clients before
    /// retaining only count+digest in the source-independent blueprint.
    fn bulk_buffer_windows(
        &self,
        root_index: u32,
        root_role_id: u64,
    ) -> &[MachineBulkBufferWindowProfile];

    /// Return the finite relative BootMonotonic launch window approved for this exact root.
    /// `None` and zero fail semantic verification. Absolute time is deliberately unavailable at
    /// this boundary: it is supplied later by the trusted materialization gate.
    fn launch_timeout_ticks(&self, root_index: u32, root_role_id: u64) -> Option<u64>;

    /// Return the raw machine-approved layout window and stack-randomization ceiling for one root.
    /// The layout module validates the mechanical bounds when it constructs its local policy.
    fn layout_window(&self, root_index: u32, root_role_id: u64) -> Option<(u64, u64, u64)>;

    /// Approve the one root role that may receive the bootstrap memory authority transfer.
    /// Generic verification proves global uniqueness and excludes PM; machine policy supplies
    /// the semantic identity of SYSTEM MM without hard-coding a role number in the kernel.
    fn allows_memory_handoff_root(&self, root_index: u32, root_role_id: u64) -> bool;
}

/// Exact D125 machine-profile adapter used by production-shaped boot semantic verification.
///
/// The profile is authority-free immutable input embedded by the machine-generation build. This
/// adapter grants nothing: it only answers exact-or-reject questions before the materializer may
/// ask lifecycle, memory or machine-facet authorities to mint runtime objects.
#[derive(Clone, Copy, Debug)]
pub struct ManifestBootRootPolicy<'profile> {
    trust_policy_epoch: u64,
    profile: BootServiceSetPolicyProfile<'profile>,
    foundation_root_mask: u16,
    /// Static checked roster selection, independent of runtime source identity/Live admission.
    m1_system: Option<bool>,
}

impl<'profile> ManifestBootRootPolicy<'profile> {
    pub const fn new(
        trust_policy_epoch: u64,
        profile: BootServiceSetPolicyProfile<'profile>,
    ) -> Option<Self> {
        // The selected import contract must carry every policy fact. No revision probing.
        #[cfg(not(feature = "c4-memory-import"))]
        let wrong_revision = profile.runtime_memory().is_some();
        #[cfg(feature = "c4-memory-import")]
        let wrong_revision = profile.runtime_memory().is_none();
        if trust_policy_epoch == 0 || wrong_revision {
            None
        } else {
            Some(Self {
                trust_policy_epoch,
                profile,
                foundation_root_mask: u16::MAX >> (MAX_BOOT_ROOTS - profile.roots().len()),
                m1_system: None,
            })
        }
    }

    /// Same pre-ELF checked M1 local profile, with its three Foundation roots retained for health.
    /// This immutable policy adapter does not grant a source lease or runtime admission.
    pub fn new_m1(
        trust_policy_epoch: u64,
        system: bool,
        profile: BootServiceSetPolicyProfile<'profile>,
    ) -> Option<Self> {
        M1WorkspaceBootPolicyProfile::check_local_roots(system, profile)?;
        let mut policy = Self::new(trust_policy_epoch, profile)?;
        policy.foundation_root_mask = (1u16 << M1_FOUNDATION_ROOT_COUNT) - 1;
        policy.m1_system = Some(system);
        Some(policy)
    }

    pub const fn profile(self) -> BootServiceSetPolicyProfile<'profile> {
        self.profile
    }

    fn handle_policy(
        self,
        request: BootInitialHandleGrantRequest,
    ) -> Option<shared::boot_policy::MachineInitialHandlePolicy> {
        if request.trust_policy_epoch != self.trust_policy_epoch {
            return None;
        }
        let root = self.profile.root(request.root_index as usize)?;
        if root.root_role_id != request.root_role.raw()
            || root.initial_handle_plan_digest != request.initial_handle_plan_digest
            || root.grant_policy_revision != request.grant_policy_revision
        {
            return None;
        }
        let handle = root
            .initial_handles
            .get(request.handle_index as usize)
            .copied()?;
        (handle.handle_index == request.handle_index
            && handle.initial_handle_plan_digest == request.initial_handle_plan_digest)
            .then_some(handle)
    }
}

impl BootRootPolicy for ManifestBootRootPolicy<'_> {
    fn ordinary_device_policy(&self) -> Option<shared::boot_policy::MachineDevicePolicyProfile> {
        self.profile.ordinary_device_policy()
    }
    fn ordinary_uart_target(&self) -> Option<([u8; 32], u16)> { self.profile.ordinary_uart_target() }
    fn ordinary_identity_target(&self) -> Option<([u8; 32], u16)> { self.profile.ordinary_identity_target() }
    fn ordinary_environment_target(&self)->Option<([u8;32],u16)> {self.profile.ordinary_environment_target()}
    fn ordinary_bulk_windows(&self) -> &[shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile] { self.profile.ordinary_bulk_windows() }
    fn ordinary_memory_profiles(&self) -> &[shared::boot_policy::MachineOrdinaryMemoryPolicyProfile] { self.profile.ordinary_memory_profiles() }
    fn ordinary_peer_exports(&self) -> &[shared::boot_policy::MachineOrdinaryPeerExportProfile] { self.profile.ordinary_peer_exports() }
    fn foundation_root_mask(&self, root_count: u32) -> Option<u16> {
        (root_count as usize == self.profile.roots().len()).then_some(self.foundation_root_mask)
    }

    #[cfg(feature = "c4-memory-import")]
    fn runtime_memory_policy(&self) -> Option<BootMemoryImportPolicy> {
        let root = self.profile.root(0)?;
        let memory = self.profile.runtime_memory()?;
        Some(BootMemoryImportPolicy {
            machine_policy_epoch: self.trust_policy_epoch,
            system_workspace_id: root.system_workspace_id,
            workspace_generation: root.workspace_generation,
            boot_service_set_policy_digest: self.profile.policy_digest(),
            workspace_limits: memory.workspace,
            reserves: memory.reserves,
        })
    }

    #[cfg(feature = "c4-memory-import")]
    fn runtime_memory_limits(
        &self,
        root_index: u32,
        root_role_id: u64,
    ) -> Option<MemoryPageLimits> {
        let root = self
            .profile
            .runtime_memory()?
            .roots
            .get(root_index as usize)?;
        (root.root_role_id == root_role_id).then_some(root.limits)
    }

    fn allows_root_set(&self, bundle: BootBundleView<'_>) -> bool {
        if bundle.header().root_count as usize != self.profile.roots().len() {
            return false;
        }
        for root_index in 0..bundle.header().root_count as usize {
            let Ok(root) = bundle.root(root_index) else {
                return false;
            };
            let Some(profile) = self.profile.root(root_index) else {
                return false;
            };
            if root.root_role_id != profile.root_role_id
                || root.is_pm_genesis() != profile.pm_genesis
                || root.kernel_abi_revision != profile.kernel_abi_revision
            {
                return false;
            }
            let mut dependency_mask = 0u16;
            for local in 0..root.dependency_count as usize {
                let Ok(dependency) = bundle.dependency(root.first_dependency as usize + local)
                else {
                    return false;
                };
                let Some(bit) = 1u16.checked_shl(dependency) else {
                    return false;
                };
                dependency_mask |= bit;
            }
            if dependency_mask != profile.direct_dependency_mask {
                return false;
            }
            let Ok(image_plan_object) = bundle.object(root.root_image_plan_object as usize) else {
                return false;
            };
            let Ok(context_object) = bundle.object(root.execution_context_object as usize) else {
                return false;
            };
            let Ok(handle_object) = bundle.object(root.initial_handle_plan_object as usize) else {
                return false;
            };
            let Ok(image_plan) = RootImagePlanView::parse(
                match bundle.object_bytes(root.root_image_plan_object as usize) {
                    Ok(bytes) => bytes,
                    Err(_) => return false,
                },
            ) else {
                return false;
            };
            let Ok(image_object) =
                bundle.object(image_plan.header().root_image_bytes_object as usize)
            else {
                return false;
            };
            if image_plan_object.kind != BootObjectKind::RootImagePlan
                || context_object.kind != BootObjectKind::ExecutionContext
                || handle_object.kind != BootObjectKind::InitialHandlePlan
                || image_object.kind != BootObjectKind::RootImageBytes
                || image_plan_object.digest != profile.root_image_plan_digest
                || context_object.digest != profile.execution_context_digest
                || handle_object.digest != profile.initial_handle_plan_digest
                || image_object.digest != profile.root_image_bytes_digest
            {
                return false;
            }
        }
        true
    }

    fn allows_image_plan(
        &self,
        root_index: u32,
        root_role_id: u64,
        plan: RootImagePlanHeader,
        startup: StartupDataHeader,
    ) -> bool {
        self.profile
            .root(root_index as usize)
            .is_some_and(|profile| {
                profile.root_role_id == root_role_id
                    && plan.execution_class == profile.execution_class
                    && plan.kernel_abi_revision == profile.kernel_abi_revision
                    && plan.trap_abi_class == profile.trap_abi_class
                    && plan.startup_abi_revision == profile.startup_abi_revision
                    && plan.loader_policy_revision == profile.loader_policy_revision
                    && plan.package_revision_digest == profile.package_revision_digest
                    && startup.entry_contract == profile.entry_contract
            })
    }

    fn allows_execution_context(
        &self,
        root_index: u32,
        root_role_id: u64,
        context: BootExecutionContextPlan,
    ) -> bool {
        self.profile
            .root(root_index as usize)
            .is_some_and(|profile| {
                profile.root_role_id == root_role_id
                    && context.root_role_id == profile.root_role_id
                    && context.system_workspace_id == profile.system_workspace_id
                    && context.workspace_generation == profile.workspace_generation
                    && context.identity_policy_revision == profile.identity_policy_revision
                    && context.charge_policy_revision == profile.charge_policy_revision
                    && context.package_revision_digest == profile.package_revision_digest
            })
    }

    fn ready_contract_digest(&self, root_index: u32, root_role_id: u64) -> Option<[u8; 32]> {
        self.profile
            .root(root_index as usize)
            .filter(|profile| profile.root_role_id == root_role_id)
            .map(|profile| profile.ready_contract_digest)
    }

    fn allows_handle_plan(
        &self,
        root_index: u32,
        root_role_id: u64,
        plan: InitialHandlePlanView<'_>,
    ) -> bool {
        let Some(profile) = self.profile.root(root_index as usize) else {
            return false;
        };
        if profile.root_role_id != root_role_id
            || plan.header().grant_policy_revision != profile.grant_policy_revision
            || plan.header().entry_count != profile.initial_handle_count
        {
            return false;
        }
        for handle_index in 0..plan.header().entry_count as usize {
            let Ok(intent) = plan.intent(handle_index) else {
                return false;
            };
            let Some(handle) = profile.initial_handles.get(handle_index) else {
                return false;
            };
            let expected_publication = match intent.source_kind {
                BootHandleSourceKind::EndpointProvider => 1,
                BootHandleSourceKind::HiveBaseGateway
                | BootHandleSourceKind::BootMonotonicClock => 2,
                BootHandleSourceKind::Device => 3,
                BootHandleSourceKind::M1SystemEndpointClient => 4,
                BootHandleSourceKind::SystemLaunchIssuer => 5,
                _ => 0,
            };
            let actual_publication = match handle.publication {
                MachineHandlePublicationProfile::None => 0,
                MachineHandlePublicationProfile::Endpoint(_) => 1,
                MachineHandlePublicationProfile::MachineFacet(_) => 2,
                MachineHandlePublicationProfile::Device(_) => 3,
                MachineHandlePublicationProfile::SystemLaunchIssuer(_) => {
                    // Both M1 assemblers have an issuer. The semantic grant check below
                    // binds NORMAL's issuer to its approved source and workspace.
                    if self.m1_system.is_none() { return false; }
                    5
                }
                MachineHandlePublicationProfile::PeerEndpoint { operation_mask } => {
                    if self
                        .m1_system
                        .and_then(|system| {
                            shared::boot_policy::m1_system_endpoint_import_operations(
                                system,
                                root_index as usize,
                                intent,
                                operation_mask,
                            )
                        })
                        .is_none()
                    {
                        return false;
                    }
                    4
                }
            };
            if expected_publication != actual_publication {
                return false;
            }
        }
        true
    }

    fn initial_handle_deadline_window_ticks(
        &self,
        request: BootInitialHandleGrantRequest,
    ) -> Option<u64> {
        self.handle_policy(request)
            .map(|handle| handle.deadline_window_ticks)
    }

    fn endpoint_profile(
        &self,
        request: BootInitialHandleGrantRequest,
    ) -> Option<BootEndpointPolicyProfile> {
        match self.handle_policy(request)?.publication {
            MachineHandlePublicationProfile::Endpoint(profile) => Some(profile),
            _ => None,
        }
    }

    fn peer_endpoint_operation_mask(&self, request: BootInitialHandleGrantRequest) -> Option<u16> {
        let MachineHandlePublicationProfile::PeerEndpoint { operation_mask } =
            self.handle_policy(request)?.publication
        else {
            return None;
        };
        shared::boot_policy::m1_system_endpoint_import_operations(
            self.m1_system?,
            request.root_index as usize,
            request.intent,
            operation_mask,
        )
    }

    fn system_issuer_profile(&self, request: BootInitialHandleGrantRequest) -> Option<MachineSystemLaunchIssuerProfile> {
        if self.m1_system.is_none() || request.intent.source_kind != BootHandleSourceKind::SystemLaunchIssuer {
            return None;
        }
        match self.handle_policy(request)?.publication {
            MachineHandlePublicationProfile::SystemLaunchIssuer(profile) => Some(profile),
            _ => None,
        }
    }

    fn machine_facet_profile(
        &self,
        request: BootInitialHandleGrantRequest,
    ) -> Option<BootMachineFacetPolicyProfile> {
        match self.handle_policy(request)?.publication {
            MachineHandlePublicationProfile::MachineFacet(profile) => {
                Some(BootMachineFacetPolicyProfile {
                    operation_set_id: profile.operation_set_id,
                    facet_policy_id: profile.facet_policy_id,
                })
            }
            _ => None,
        }
    }

    fn device_profile(
        &self,
        request: BootInitialHandleGrantRequest,
    ) -> Option<BootDevicePolicyProfile> {
        match self.handle_policy(request)?.publication {
            MachineHandlePublicationProfile::Device(profile) => Some(BootDevicePolicyProfile {
                platform_resource_digest: profile.platform_resource_digest,
                device_class: profile.device_class,
                isolation: profile.isolation,
                grant_rights: profile.grant_rights,
                activation_policy_revision: profile.activation_policy_revision,
                normal_block_start_lba: profile.normal_block_start_lba,
                logical_block_bytes: profile.logical_block_bytes,
            }),
            _ => None,
        }
    }

    fn driver_dma_windows(
        &self,
        root_index: u32,
        root_role_id: u64,
    ) -> &[MachineDriverDmaWindowProfile] {
        self.profile
            .root(root_index as usize)
            .filter(|profile| profile.root_role_id == root_role_id)
            .map_or(&[], |profile| profile.driver_dma_windows)
    }

    fn bulk_buffer_windows(
        &self,
        root_index: u32,
        root_role_id: u64,
    ) -> &[MachineBulkBufferWindowProfile] {
        self.profile
            .root(root_index as usize)
            .filter(|profile| profile.root_role_id == root_role_id)
            .map_or(&[], |profile| profile.bulk_buffer_windows)
    }

    fn launch_timeout_ticks(&self, root_index: u32, root_role_id: u64) -> Option<u64> {
        self.profile
            .root(root_index as usize)
            .filter(|profile| profile.root_role_id == root_role_id)
            .map(|profile| profile.launch_timeout_ticks)
    }

    fn layout_window(&self, root_index: u32, root_role_id: u64) -> Option<(u64, u64, u64)> {
        self.profile
            .root(root_index as usize)
            .filter(|profile| profile.root_role_id == root_role_id)
            .map(|profile| {
                (
                    profile.layout_window_start,
                    profile.layout_window_end,
                    profile.max_stack_random_padding,
                )
            })
    }

    fn allows_memory_handoff_root(&self, root_index: u32, root_role_id: u64) -> bool {
        root_index == self.profile.memory_handoff_root_index()
            && self
                .profile
                .root(root_index as usize)
                .is_some_and(|profile| {
                    profile.root_role_id == root_role_id && profile.memory_handoff_recipient
                })
    }
}

impl<'a> AuthenticatedBootBundle<'a> {
    pub const fn view(self) -> BootBundleView<'a> {
        self.view
    }

    pub const fn receipt(self) -> BootBundleAuthenticityReceipt {
        self.receipt
    }
}

/// Consume a HiveBase private-handoff observation and prove that it covers this canonical bundle.
///
/// The caller remains responsible for enforcing the channel boundary: this function must not be
/// exposed through Native ABI or ordinary IPC, because an equal receipt-shaped value is not a
/// machine-trust observation.
pub fn verify_authenticated_boot_bundle(
    bytes: &[u8],
    receipt: BootBundleAuthenticityReceipt,
) -> Result<AuthenticatedBootBundle<'_>, BootGenerationVerificationError> {
    let view = BootBundleView::parse(bytes)?;
    let header = view.header();
    if receipt.bundle_bytes() != header.bundle_bytes {
        return Err(BootGenerationVerificationError::ReceiptLengthMismatch);
    }
    if receipt.generation_sequence() != header.generation_sequence {
        return Err(BootGenerationVerificationError::ReceiptSequenceMismatch);
    }

    let expected_bundle_digest = bundle_digest(bytes);
    if !constant_time_eq::constant_time_eq_32(&expected_bundle_digest, &receipt.bundle_digest()) {
        return Err(BootGenerationVerificationError::ReceiptDigestMismatch);
    }

    for index in 0..header.object_count as usize {
        let object = view.object(index)?;
        let object_bytes = view.object_bytes(index)?;
        let expected = object_digest(object.kind, object_bytes);
        if !constant_time_eq::constant_time_eq_32(&expected, &object.digest) {
            return Err(BootGenerationVerificationError::ObjectDigestMismatch {
                index: index as u32,
            });
        }
    }

    for index in 0..header.root_count as usize {
        let root = view.root(index)?;
        if root.kernel_abi_revision != KERNEL_ABI_REVISION {
            return Err(BootGenerationVerificationError::KernelAbiMismatch {
                root_index: index as u32,
                found: root.kernel_abi_revision,
            });
        }
    }

    Ok(AuthenticatedBootBundle { view, receipt })
}

/// Verify every versioned root object plus cross-root StartPermit/Endpoint invariants.
#[cfg(test)]
pub fn verify_boot_root_plans<'a, P: BootRootPolicy>(
    authenticated: AuthenticatedBootBundle<'a>,
    policy: &P,
) -> Result<SemanticallyVerifiedBootBundle<'a>, BootGenerationVerificationError> {
    let mut out = MaybeUninit::uninit();
    verify_boot_root_plans_into(authenticated, policy, &mut out)?;
    // SAFETY: the same production verifier published every field on success.
    Ok(unsafe { out.assume_init() })
}

fn verify_boot_root_plans_into<'a, P: BootRootPolicy>(
    authenticated: AuthenticatedBootBundle<'a>,
    policy: &P,
    out: &mut MaybeUninit<SemanticallyVerifiedBootBundle<'a>>,
) -> Result<(), BootGenerationVerificationError> {
    let view = authenticated.view();
    let header = view.header();
    if !policy.allows_root_set(view) {
        return Err(BootGenerationVerificationError::RootSetPolicyDenied);
    }
    let known_roots = u16::MAX >> (MAX_BOOT_ROOTS as u32 - header.root_count);
    let foundation_root_mask = policy
        .foundation_root_mask(header.root_count)
        .filter(|mask| *mask != 0 && *mask & !known_roots == 0)
        .ok_or(BootGenerationVerificationError::RootSetPolicyDenied)?;
    verify_kernel_bootstrap_plan(view)?;
    #[cfg(feature = "c4-memory-import")]
    let memory_policy = policy
        .runtime_memory_policy()
        .filter(|memory| {
            memory.is_well_formed()
                && memory.machine_policy_epoch == authenticated.receipt().trust_policy_epoch()
        })
        .ok_or(BootGenerationVerificationError::RootSetPolicyDenied)?;
    let ordinary_profiles = policy.ordinary_bulk_windows();
    if ordinary_profiles.len() > shared::boot_policy::MAX_ORDINARY_BULK_WINDOW_PROFILES
        || ordinary_profiles.iter().any(|profile| !profile.is_well_formed())
        || ordinary_profiles.windows(2).any(|pair| pair[0].key() >= pair[1].key())
    { return Err(BootGenerationVerificationError::RootSetPolicyDenied); }
    let mut ordinary_bulk_windows = [None; shared::boot_policy::MAX_ORDINARY_BULK_WINDOW_PROFILES];
    for (slot, profile) in ordinary_bulk_windows.iter_mut().zip(ordinary_profiles) {
        *slot = Some(*profile);
    }
    let memory_profiles = policy.ordinary_memory_profiles();
    if memory_profiles.len() > shared::boot_policy::MAX_ORDINARY_MEMORY_PROFILES
        || memory_profiles.iter().any(|profile| !profile.is_well_formed())
        || memory_profiles.windows(2).any(|pair| pair[0].key() >= pair[1].key())
    { return Err(BootGenerationVerificationError::RootSetPolicyDenied); }
    let mut ordinary_memory_profiles = [None; shared::boot_policy::MAX_ORDINARY_MEMORY_PROFILES];
    for (slot, profile) in ordinary_memory_profiles.iter_mut().zip(memory_profiles) {
        *slot = Some(*profile);
    }
    let peer_exports = policy.ordinary_peer_exports();
    if peer_exports.len() > shared::boot_policy::MAX_ORDINARY_PEER_EXPORTS
        || peer_exports.iter().any(|profile| !profile.is_well_formed())
    { return Err(BootGenerationVerificationError::BlueprintCapacityExceeded); }
    let ordinary_peer_export = peer_exports.first().copied();
    let mut root_permits = [false; MAX_BOOT_ROOTS];
    let mut memory_handoff_root = None;
    let mut memory_control_root = None;
    let ptr = out.as_mut_ptr();
    // SAFETY: initialize every semantic field in its final slot before borrowing it. The
    // slot remains unpublished on error; none of these authority-free fields owns a resource.
    unsafe {
        core::ptr::addr_of_mut!((*ptr).authenticated).write(authenticated);
        core::ptr::addr_of_mut!((*ptr).foundation_root_mask).write(foundation_root_mask);
        core::ptr::addr_of_mut!((*ptr).ordinary_device_policy).write(policy.ordinary_device_policy());
        core::ptr::addr_of_mut!((*ptr).ordinary_uart_target).write(policy.ordinary_uart_target());
        core::ptr::addr_of_mut!((*ptr).ordinary_identity_target).write(policy.ordinary_identity_target());
        core::ptr::addr_of_mut!((*ptr).ordinary_environment_target).write(policy.ordinary_environment_target());
        core::ptr::addr_of_mut!((*ptr).ordinary_bulk_windows).write(ordinary_bulk_windows);
        core::ptr::addr_of_mut!((*ptr).ordinary_memory_profiles).write(ordinary_memory_profiles);
        core::ptr::addr_of_mut!((*ptr).ordinary_peer_export).write(ordinary_peer_export);
        #[cfg(feature = "c4-memory-import")]
        {
            core::ptr::addr_of_mut!((*ptr).memory_policy).write(memory_policy);
            core::ptr::addr_of_mut!((*ptr).memory_limits).write(
                [MemoryPageLimits {
                    virtual_pages: 0,
                    preserve_pages: 0,
                    resident_pages: 0,
                }; MAX_BOOT_ROOTS],
            );
        }
        core::ptr::addr_of_mut!((*ptr).layout_window_starts).write([0u64; MAX_BOOT_ROOTS]);
        core::ptr::addr_of_mut!((*ptr).layout_window_ends).write([0u64; MAX_BOOT_ROOTS]);
        core::ptr::addr_of_mut!((*ptr).max_stack_random_paddings).write([0u64; MAX_BOOT_ROOTS]);
        core::ptr::addr_of_mut!((*ptr).launch_timeout_ticks).write([0u64; MAX_BOOT_ROOTS]);
        for row in 0..MAX_BOOT_ROOTS {
            core::ptr::addr_of_mut!((*ptr).initial_handle_deadline_windows)
                .cast::<[u64; MAX_INITIAL_HANDLE_ENTRIES]>()
                .add(row)
                .write([0u64; MAX_INITIAL_HANDLE_ENTRIES]);
        }
        for row in 0..MAX_BOOT_ROOTS {
            core::ptr::addr_of_mut!((*ptr).peer_endpoint_operation_masks)
                .cast::<[u16; MAX_INITIAL_HANDLE_ENTRIES]>()
                .add(row)
                .write([0u16; MAX_INITIAL_HANDLE_ENTRIES]);
        }
        for row in 0..MAX_BOOT_ROOTS {
            core::ptr::addr_of_mut!((*ptr).endpoint_profiles)
                .cast::<[Option<BootEndpointPolicyProfile>; MAX_INITIAL_HANDLE_ENTRIES]>()
                .add(row)
                .write([None; MAX_INITIAL_HANDLE_ENTRIES]);
        }
        for row in 0..MAX_BOOT_ROOTS {
            core::ptr::addr_of_mut!((*ptr).machine_facet_profiles)
                .cast::<[Option<BootMachineFacetPolicyProfile>; MAX_INITIAL_HANDLE_ENTRIES]>()
                .add(row)
                .write([None; MAX_INITIAL_HANDLE_ENTRIES]);
        }
        core::ptr::addr_of_mut!((*ptr).device_profiles).write([None; MAX_BOOT_ROOTS]);
        core::ptr::addr_of_mut!((*ptr).system_issuer_profiles).write([None; MAX_BOOT_ROOTS]);
        core::ptr::addr_of_mut!((*ptr).driver_dma_window_counts).write([0u32; MAX_BOOT_ROOTS]);
        for row in 0..MAX_BOOT_ROOTS {
            core::ptr::addr_of_mut!((*ptr).driver_dma_window_policy_digests)
                .cast::<[u8; 32]>()
                .add(row)
                .write([0u8; 32]);
        }
        for row in 0..MAX_BOOT_ROOTS {
            core::ptr::addr_of_mut!((*ptr).driver_dma_window_profiles)
                .cast::<[Option<MachineDriverDmaWindowProfile>; MAX_ROOT_IMAGE_MAPPINGS]>()
                .add(row)
                .write([None; MAX_ROOT_IMAGE_MAPPINGS]);
        }
        core::ptr::addr_of_mut!((*ptr).bulk_buffer_window_counts).write([0u32; MAX_BOOT_ROOTS]);
        for row in 0..MAX_BOOT_ROOTS {
            core::ptr::addr_of_mut!((*ptr).bulk_buffer_window_policy_digests)
                .cast::<[u8; 32]>()
                .add(row)
                .write([0u8; 32]);
        }
        for row in 0..MAX_BOOT_ROOTS {
            core::ptr::addr_of_mut!((*ptr).bulk_buffer_window_profiles)
                .cast::<[Option<MachineBulkBufferWindowProfile>; MAX_ROOT_IMAGE_MAPPINGS]>()
                .add(row)
                .write([None; MAX_ROOT_IMAGE_MAPPINGS]);
        }
        for row in 0..MAX_BOOT_ROOTS {
            core::ptr::addr_of_mut!((*ptr).ready_contract_digests)
                .cast::<[u8; 32]>()
                .add(row)
                .write([0u8; 32]);
        }
    }
    let result = unsafe { out.assume_init_mut() };
    let mut system_memory_provider_roots = [None; MAX_BOOT_ROOTS];

    for root_index in 0..header.root_count as usize {
        let root = view.root(root_index)?;
        let image_plan = parse_image_plan(view, root_index)?;
        if image_plan.header().kernel_abi_revision != root.kernel_abi_revision {
            return Err(BootGenerationVerificationError::KernelAbiMismatch {
                root_index: root_index as u32,
                found: image_plan.header().kernel_abi_revision,
            });
        }
        let image_object_index = image_plan.header().root_image_bytes_object;
        let image_object = view.object(image_object_index as usize).map_err(|_| {
            BootGenerationVerificationError::RootImageObjectMismatch {
                root_index: root_index as u32,
            }
        })?;
        if image_object.kind != BootObjectKind::RootImageBytes {
            return Err(BootGenerationVerificationError::RootImageObjectMismatch {
                root_index: root_index as u32,
            });
        }
        let startup = image_plan
            .validate_image_bytes(
                image_object_index,
                view.object_bytes(image_object_index as usize)?,
            )
            .map_err(
                |_| BootGenerationVerificationError::RootImageObjectMismatch {
                    root_index: root_index as u32,
                },
            )?;
        if !policy.allows_image_plan(
            root_index as u32,
            root.root_role_id,
            image_plan.header(),
            startup.header(),
        ) {
            return Err(BootGenerationVerificationError::RootImagePolicyDenied {
                root_index: root_index as u32,
            });
        }
        let root_dma_windows = policy.driver_dma_windows(root_index as u32, root.root_role_id);
        if !driver_dma_windows_match_root(
            root_index as u32,
            root.root_role_id,
            startup.header().entry_contract,
            image_plan,
            root_dma_windows,
        ) {
            return Err(
                BootGenerationVerificationError::DriverDmaWindowPolicyDenied {
                    root_index: root_index as u32,
                },
            );
        }
        result.driver_dma_window_counts[root_index] = root_dma_windows.len() as u32;
        result.driver_dma_window_policy_digests[root_index] =
            driver_dma_window_policy_digest(root_dma_windows);
        for (profile_index, profile) in root_dma_windows.iter().copied().enumerate() {
            result.driver_dma_window_profiles[root_index][profile_index] = Some(profile);
        }
        if !root_dma_windows.is_empty()
            && digest_is_zero(result.driver_dma_window_policy_digests[root_index])
        {
            return Err(
                BootGenerationVerificationError::DriverDmaWindowPolicyDenied {
                    root_index: root_index as u32,
                },
            );
        }
        let root_bulk_windows = policy.bulk_buffer_windows(root_index as u32, root.root_role_id);

        let context = parse_execution_context(view, root_index)?;
        #[cfg(feature = "c4-memory-import")]
        if context.system_workspace_id != memory_policy.system_workspace_id
            || context.workspace_generation != memory_policy.workspace_generation
        {
            return Err(
                BootGenerationVerificationError::ExecutionContextPolicyDenied {
                    root_index: root_index as u32,
                },
            );
        }
        if context.root_role_id != root.root_role_id {
            return Err(BootGenerationVerificationError::RootRoleMismatch {
                root_index: root_index as u32,
            });
        }
        if context.package_revision_digest != image_plan.header().package_revision_digest {
            return Err(BootGenerationVerificationError::PackageRevisionMismatch {
                root_index: root_index as u32,
            });
        }
        if !policy.allows_execution_context(root_index as u32, root.root_role_id, context) {
            return Err(
                BootGenerationVerificationError::ExecutionContextPolicyDenied {
                    root_index: root_index as u32,
                },
            );
        }
        let ready_contract_digest = policy
            .ready_contract_digest(root_index as u32, root.root_role_id)
            .filter(|digest| !digest_is_zero(*digest))
            .ok_or(BootGenerationVerificationError::ReadyContractPolicyDenied {
                root_index: root_index as u32,
            })?;
        result.ready_contract_digests[root_index] = ready_contract_digest;

        let handles = parse_handle_plan(view, root_index)?;
        let handle_plan_digest = view
            .object(root.initial_handle_plan_object as usize)?
            .digest;
        if !policy.allows_handle_plan(root_index as u32, root.root_role_id, handles) {
            return Err(BootGenerationVerificationError::HandlePlanPolicyDenied {
                root_index: root_index as u32,
            });
        }
        let timeout = policy
            .launch_timeout_ticks(root_index as u32, root.root_role_id)
            .filter(|ticks| *ticks != 0)
            .ok_or(BootGenerationVerificationError::LaunchTimeoutPolicyDenied {
                root_index: root_index as u32,
            })?;
        result.launch_timeout_ticks[root_index] = timeout;
        let (layout_window_start, layout_window_end, max_stack_random_padding) = policy
            .layout_window(root_index as u32, root.root_role_id)
            .ok_or(BootGenerationVerificationError::LayoutPolicyDenied {
                root_index: root_index as u32,
            })?;
        #[cfg(feature = "c4-memory-import")]
        {
            let limits = policy
                .runtime_memory_limits(root_index as u32, root.root_role_id)
                .filter(|limits| {
                    limits.is_well_formed()
                        && limits.fits_within(memory_policy.workspace_limits)
                        && layout_window_end
                            .checked_sub(layout_window_start)
                            .is_some_and(|bytes| limits.virtual_pages <= bytes / ROOT_PAGE_BYTES)
                })
                .ok_or(BootGenerationVerificationError::LayoutPolicyDenied {
                    root_index: root_index as u32,
                })?;
            result.memory_limits[root_index] = limits;
        }
        result.layout_window_starts[root_index] = layout_window_start;
        result.layout_window_ends[root_index] = layout_window_end;
        result.max_stack_random_paddings[root_index] = max_stack_random_padding;
        let mut system_memory_provider_root = None;
        for handle_index in 0..handles.header().entry_count as usize {
            let intent = handles.intent(handle_index).map_err(|error| {
                BootGenerationVerificationError::RootPlan {
                    root_index: root_index as u32,
                    error,
                }
            })?;
            let grant_request = BootInitialHandleGrantRequest {
                bundle_digest: authenticated.receipt().bundle_digest(),
                trust_policy_epoch: authenticated.receipt().trust_policy_epoch(),
                root_index: root_index as u32,
                root_role: RootRoleId::new(root.root_role_id)
                    .ok_or(BootGenerationVerificationError::BlueprintCapacityExceeded)?,
                initial_handle_plan_digest: handle_plan_digest,
                grant_policy_revision: handles.header().grant_policy_revision,
                handle_index: handle_index as u32,
                intent,
            };
            match intent.source_kind {
                BootHandleSourceKind::SystemLaunchIssuer => {
                    let denied = BootGenerationVerificationError::InitialHandleGrantPolicyDenied {
                        root_index: root_index as u32, handle_index: handle_index as u32,
                    };
                    let profile = policy.system_issuer_profile(grant_request).filter(|profile|
                        profile.is_well_formed() && profile.owner_role_id == root.root_role_id
                            && profile.workspace_id == context.system_workspace_id
                            && profile.workspace_generation == context.workspace_generation
                            && profile.kernel_abi_revision == KERNEL_ABI_REVISION
                            && authenticated.receipt().m1_local_source().is_some_and(|source|
                                source.workspace_id() == profile.workspace_id
                                    && (source.is_system() || profile.checked_source.is_some()))
                    ).ok_or(denied)?;
                    if result.system_issuer_profiles[root_index].replace((handle_index as u32, profile)).is_some() {
                        return Err(denied);
                    }
                }
                BootHandleSourceKind::RootStartPermit => {
                    let target = intent.source_root_index as usize;
                    if !root.is_pm_genesis()
                        || target >= header.root_count as usize
                        || target == root_index
                        || view.root(target)?.is_pm_genesis()
                        || root_permits[target]
                    {
                        return Err(BootGenerationVerificationError::InvalidRootStartPermit {
                            root_index: root_index as u32,
                        });
                    }
                    root_permits[target] = true;
                }
                BootHandleSourceKind::EndpointProvider => {
                    if intent.source_root_index as usize != root_index {
                        return Err(BootGenerationVerificationError::MissingEndpointProvider {
                            root_index: root_index as u32,
                            resource_key: intent.resource_key,
                        });
                    }
                    result.endpoint_profiles[root_index][handle_index] = Some(
                        policy
                            .endpoint_profile(grant_request)
                            .filter(|profile| profile.is_well_formed())
                            .ok_or(
                                BootGenerationVerificationError::EndpointProfilePolicyDenied {
                                    root_index: root_index as u32,
                                    handle_index: handle_index as u32,
                                },
                            )?,
                    );
                }
                BootHandleSourceKind::M1SystemEndpointClient => {
                    if authenticated
                        .receipt()
                        .m1_local_source()
                        .is_none_or(|source| {
                            source.is_system()
                                || source.workspace_id() != context.system_workspace_id
                        })
                    {
                        return Err(
                            BootGenerationVerificationError::InitialHandleGrantPolicyDenied {
                                root_index: root_index as u32,
                                handle_index: handle_index as u32,
                            },
                        );
                    }
                    result.peer_endpoint_operation_masks[root_index][handle_index] = policy
                        .peer_endpoint_operation_mask(grant_request)
                        .filter(|mask| {
                            shared::boot_policy::m1_system_endpoint_import_operations(
                                false, root_index, intent, *mask,
                            )
                            .is_some()
                        })
                        .ok_or(
                            BootGenerationVerificationError::InitialHandleGrantPolicyDenied {
                                root_index: root_index as u32,
                                handle_index: handle_index as u32,
                            },
                        )?;
                }
                BootHandleSourceKind::EndpointClient => {
                    if intent.source_root_index as usize >= header.root_count as usize
                        || intent.source_root_index as usize == root_index
                    {
                        return Err(BootGenerationVerificationError::MissingEndpointProvider {
                            root_index: root_index as u32,
                            resource_key: intent.resource_key,
                        });
                    }
                    if intent.interface_id == MM_SYSTEM_MEMORY_INTERFACE_ID
                        && intent.interface_revision == MM_SYSTEM_MEMORY_INTERFACE_REVISION
                    {
                        if intent.rights != ENDPOINT_RIGHT_INVOKE
                            || intent.delegation_depth != 0
                            || system_memory_provider_root
                                .replace(intent.source_root_index)
                                .is_some()
                        {
                            return Err(if !root_bulk_windows.is_empty() {
                                BootGenerationVerificationError::BulkBufferWindowPolicyDenied {
                                    root_index: root_index as u32,
                                }
                            } else if !root_dma_windows.is_empty() {
                                BootGenerationVerificationError::DriverDmaWindowPolicyDenied {
                                    root_index: root_index as u32,
                                }
                            } else {
                                BootGenerationVerificationError::HandlePlanPolicyDenied {
                                    root_index: root_index as u32,
                                }
                            });
                        }
                    }
                }
                BootHandleSourceKind::BootMemoryHandoff => {
                    if root.is_pm_genesis() || memory_handoff_root.is_some() {
                        return Err(BootGenerationVerificationError::InvalidBootMemoryHandoff {
                            root_index: root_index as u32,
                        });
                    }
                    if !policy.allows_memory_handoff_root(root_index as u32, root.root_role_id) {
                        return Err(
                            BootGenerationVerificationError::BootMemoryHandoffPolicyDenied {
                                root_index: root_index as u32,
                            },
                        );
                    }
                    memory_handoff_root = Some(root_index as u32);
                }
                BootHandleSourceKind::MemoryControl => {
                    if root.is_pm_genesis() || memory_control_root.is_some() {
                        return Err(BootGenerationVerificationError::InvalidMemoryControl {
                            root_index: root_index as u32,
                        });
                    }
                    if !policy.allows_memory_handoff_root(root_index as u32, root.root_role_id) {
                        return Err(BootGenerationVerificationError::MemoryControlPolicyDenied {
                            root_index: root_index as u32,
                        });
                    }
                    memory_control_root = Some(root_index as u32);
                }
                BootHandleSourceKind::HiveBaseGateway
                | BootHandleSourceKind::BootMonotonicClock => {
                    let profile = policy
                        .machine_facet_profile(grant_request)
                        .filter(|profile| profile.is_well_formed())
                        .filter(|profile| {
                            intent.source_kind != BootHandleSourceKind::BootMonotonicClock
                                || profile.operation_set_id == BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID
                        })
                        .ok_or(
                            BootGenerationVerificationError::MachineFacetProfilePolicyDenied {
                                root_index: root_index as u32,
                                handle_index: handle_index as u32,
                            },
                        )?;
                    result.machine_facet_profiles[root_index][handle_index] = Some(profile);
                }
                BootHandleSourceKind::Device => {
                    let profile = policy
                        .device_profile(grant_request)
                        .filter(|profile| profile.is_well_formed())
                        .filter(|profile| profile.grant_rights == intent.rights)
                        .ok_or(BootGenerationVerificationError::DeviceProfilePolicyDenied {
                            root_index: root_index as u32,
                            handle_index: handle_index as u32,
                        })?;
                    if result.device_profiles[root_index]
                        .replace((handle_index as u32, profile))
                        .is_some()
                    {
                        return Err(BootGenerationVerificationError::DeviceProfilePolicyDenied {
                            root_index: root_index as u32,
                            handle_index: handle_index as u32,
                        });
                    }
                }
                _ => {}
            }
            let deadline_window_ticks = policy
                .initial_handle_deadline_window_ticks(grant_request)
                .filter(|ticks| *ticks != 0)
                .ok_or(
                    BootGenerationVerificationError::InitialHandleGrantPolicyDenied {
                        root_index: root_index as u32,
                        handle_index: handle_index as u32,
                    },
                )?;
            result.initial_handle_deadline_windows[root_index][handle_index] =
                deadline_window_ticks;
        }
        if !root_dma_windows.is_empty() {
            let has_dma_device = result.device_profiles[root_index]
                .is_some_and(|(_, profile)| profile.grant_rights & DEVICE_RIGHT_BIND_DMA != 0);
            if !has_dma_device || system_memory_provider_root.is_none() {
                return Err(
                    BootGenerationVerificationError::DriverDmaWindowPolicyDenied {
                        root_index: root_index as u32,
                    },
                );
            }
            system_memory_provider_roots[root_index] = system_memory_provider_root;
        }
        let raw_bulk_identity = root_index as u32 == C3_RAW_STORE_ROOT_INDEX
            || startup.header().entry_contract == RAW_STORE_ENTRY_CONTRACT_ID;
        let credential_bulk_identity = root_index as u32 == CREDENTIAL_ROOT_INDEX as u32
            || startup.header().entry_contract == CREDENTIAL_ENTRY_CONTRACT_ID;
        let package_bulk_identity = root_index == shared::system_boot::PACKAGE_ROOT_INDEX
            || startup.header().entry_contract == shared::system_boot::PACKAGE_ENTRY_CONTRACT_ID;
        let m1_assembler_bulk_identity = startup.header().entry_contract == shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID
            && [shared::boot_policy::M1_SYSTEM_ROOT_COUNT - 1, shared::boot_policy::M1_NORMAL_ROOT_COUNT - 1]
                .contains(&(root_index as u32));
        if !root_bulk_windows.is_empty() || raw_bulk_identity || credential_bulk_identity
            || package_bulk_identity || m1_assembler_bulk_identity {
            let mut dependency_mask = 0u16;
            for local in 0..root.dependency_count as usize {
                let dependency = view.dependency(root.first_dependency as usize + local)?;
                dependency_mask |= 1u16
                    .checked_shl(u32::from(dependency))
                    .ok_or(BootGenerationVerificationError::RootSetPolicyDenied)?;
            }
            if system_memory_provider_root.is_none()
                || !bulk_buffer_windows_match_root(
                    root_index as u32,
                    root.root_role_id,
                    startup.header().entry_contract,
                    dependency_mask,
                    image_plan,
                    handles,
                    root_dma_windows,
                    root_bulk_windows,
                )
            {
                return Err(
                    BootGenerationVerificationError::BulkBufferWindowPolicyDenied {
                        root_index: root_index as u32,
                    },
                );
            }
            result.bulk_buffer_window_counts[root_index] = root_bulk_windows.len() as u32;
            result.bulk_buffer_window_policy_digests[root_index] =
                bulk_buffer_window_policy_digest(root_bulk_windows);
            for (profile_index, profile) in root_bulk_windows.iter().copied().enumerate() {
                result.bulk_buffer_window_profiles[root_index][profile_index] = Some(profile);
            }
            if digest_is_zero(result.bulk_buffer_window_policy_digests[root_index]) {
                return Err(
                    BootGenerationVerificationError::BulkBufferWindowPolicyDenied {
                        root_index: root_index as u32,
                    },
                );
            }
            system_memory_provider_roots[root_index] = system_memory_provider_root;
        }
    }

    let memory_handoff_root =
        memory_handoff_root.ok_or(BootGenerationVerificationError::MissingBootMemoryHandoff)?;
    let memory_control_root =
        memory_control_root.ok_or(BootGenerationVerificationError::MissingMemoryControl)?;
    if memory_handoff_root != memory_control_root {
        return Err(BootGenerationVerificationError::MemoryControlRootMismatch {
            handoff_root_index: memory_handoff_root,
            control_root_index: memory_control_root,
        });
    }

    for root_index in 0..header.root_count as usize {
        if result.driver_dma_window_counts[root_index] != 0
            && system_memory_provider_roots[root_index] != Some(memory_handoff_root)
        {
            return Err(
                BootGenerationVerificationError::DriverDmaWindowPolicyDenied {
                    root_index: root_index as u32,
                },
            );
        }
        if result.bulk_buffer_window_counts[root_index] != 0
            && system_memory_provider_roots[root_index] != Some(memory_handoff_root)
        {
            return Err(
                BootGenerationVerificationError::BulkBufferWindowPolicyDenied {
                    root_index: root_index as u32,
                },
            );
        }
    }

    for root_index in 0..header.root_count as usize {
        if !view.root(root_index)?.is_pm_genesis() && !root_permits[root_index] {
            return Err(BootGenerationVerificationError::MissingRootStartPermit {
                root_index: root_index as u32,
            });
        }
    }
    validate_endpoint_graph(view)?;
    Ok(())
}

pub(crate) fn driver_dma_window_policy_digest(
    profiles: &[MachineDriverDmaWindowProfile],
) -> [u8; 32] {
    if profiles.is_empty() {
        return [0; 32];
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(DRIVER_DMA_WINDOW_POLICY_DIGEST_DOMAIN);
    hasher.update(&(profiles.len() as u32).to_le_bytes());
    for profile in profiles {
        hasher.update(&profile.profile_key.raw().to_le_bytes());
        hasher.update(&profile.mapping_index.to_le_bytes());
        hasher.update(&profile.page_count.to_le_bytes());
        hasher.update(&[profile.kind as u8]);
        hasher.update(&[profile.allowed_direction as u8]);
        hasher.update(&profile.buffer_operation_budget.to_le_bytes());
        hasher.update(&profile.buffer_deadline_window_ticks.to_le_bytes());
    }
    *hasher.finalize().as_bytes()
}

pub(crate) fn driver_dma_window_policy_projection_digest(
    profiles: &[Option<MachineDriverDmaWindowProfile>],
    count: usize,
) -> Option<[u8; 32]> {
    if count > profiles.len()
        || profiles[..count].iter().any(Option::is_none)
        || profiles[count..].iter().any(Option::is_some)
    {
        return None;
    }
    if count == 0 {
        return Some([0; 32]);
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(DRIVER_DMA_WINDOW_POLICY_DIGEST_DOMAIN);
    hasher.update(&(count as u32).to_le_bytes());
    for profile in profiles[..count].iter().copied().flatten() {
        hasher.update(&profile.profile_key.raw().to_le_bytes());
        hasher.update(&profile.mapping_index.to_le_bytes());
        hasher.update(&profile.page_count.to_le_bytes());
        hasher.update(&[profile.kind as u8]);
        hasher.update(&[profile.allowed_direction as u8]);
        hasher.update(&profile.buffer_operation_budget.to_le_bytes());
        hasher.update(&profile.buffer_deadline_window_ticks.to_le_bytes());
    }
    Some(*hasher.finalize().as_bytes())
}

pub(crate) fn bulk_buffer_window_policy_digest(
    profiles: &[MachineBulkBufferWindowProfile],
) -> [u8; 32] {
    if profiles.is_empty() {
        return [0; 32];
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(BULK_BUFFER_WINDOW_POLICY_DIGEST_DOMAIN);
    hasher.update(&(profiles.len() as u32).to_le_bytes());
    for profile in profiles {
        hasher.update(&profile.profile_key.raw().to_le_bytes());
        hasher.update(&profile.owner_mapping_index.to_le_bytes());
        hasher.update(&profile.endpoint_client_slot.to_le_bytes());
        hasher.update(&profile.page_count.to_le_bytes());
        hasher.update(&[profile.mode as u8]);
        hasher.update(&profile.buffer_operation_budget.to_le_bytes());
        hasher.update(&profile.buffer_deadline_window_ticks.to_le_bytes());
    }
    *hasher.finalize().as_bytes()
}

pub(crate) fn bulk_buffer_window_policy_projection_digest(
    profiles: &[Option<MachineBulkBufferWindowProfile>],
    count: usize,
) -> Option<[u8; 32]> {
    if count > profiles.len()
        || profiles[..count].iter().any(Option::is_none)
        || profiles[count..].iter().any(Option::is_some)
    {
        return None;
    }
    if count == 0 {
        return Some([0; 32]);
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(BULK_BUFFER_WINDOW_POLICY_DIGEST_DOMAIN);
    hasher.update(&(count as u32).to_le_bytes());
    for profile in profiles[..count].iter().copied().flatten() {
        hasher.update(&profile.profile_key.raw().to_le_bytes());
        hasher.update(&profile.owner_mapping_index.to_le_bytes());
        hasher.update(&profile.endpoint_client_slot.to_le_bytes());
        hasher.update(&profile.page_count.to_le_bytes());
        hasher.update(&[profile.mode as u8]);
        hasher.update(&profile.buffer_operation_budget.to_le_bytes());
        hasher.update(&profile.buffer_deadline_window_ticks.to_le_bytes());
    }
    Some(*hasher.finalize().as_bytes())
}

pub(crate) fn driver_dma_windows_match_root(
    root_index: u32,
    root_role_id: u64,
    entry_contract: EntryContractId,
    image_plan: RootImagePlanView<'_>,
    profiles: &[MachineDriverDmaWindowProfile],
) -> bool {
    if profiles.len() > MAX_ROOT_IMAGE_MAPPINGS {
        return false;
    }
    let header = image_plan.header();
    let stack_is_system_secret = image_plan
        .mapping(header.stack_mapping_index as usize)
        .is_ok_and(|mapping| {
            mapping.security_class == shared::memory_security::MemorySecurityClass::SystemSecret
        });
    let is_system_secret = !profiles.is_empty()
        && (stack_is_system_secret
            || profiles.iter().any(|profile| {
                image_plan
                    .mapping(profile.mapping_index as usize)
                    .map(|mapping| {
                        mapping.security_class
                            == shared::memory_security::MemorySecurityClass::SystemSecret
                    })
                    .unwrap_or(false)
            }));
    if is_system_secret {
        let Some(expected_role) = C3_ROOT_ROLE_IDS
            .get(C3_BLOCK_DRIVER_ROOT_INDEX as usize)
            .copied()
        else {
            return false;
        };
        if root_index != C3_BLOCK_DRIVER_ROOT_INDEX
            || root_role_id != expected_role
            || entry_contract != BLOCK_DRIVER_ENTRY_CONTRACT_ID
            || profiles.len() != 1
            || !stack_is_system_secret
        {
            return false;
        }
        let profile = profiles[0];
        for index in 0..header.mapping_count {
            let expected = if index == profile.mapping_index || index == header.stack_mapping_index
            {
                shared::memory_security::MemorySecurityClass::SystemSecret
            } else {
                shared::memory_security::MemorySecurityClass::Ordinary
            };
            if !image_plan
                .mapping(index as usize)
                .is_ok_and(|mapping| mapping.security_class == expected)
            {
                return false;
            }
        }
        if profile.profile_key != shared::system_boot::BLOCK_DRIVER_DMA_PROFILE_KEY
            || profile.page_count != shared::system_boot::BLOCK_DRIVER_DMA_PAGE_COUNT
            || profile.kind != shared::device_gateway::PinnedDmaKind::DriverPrivateBounce
            || profile.allowed_direction != shared::device_gateway::DmaDirection::Bidirectional
            || profile.buffer_operation_budget != BLOCK_DRIVER_DMA_BUFFER_OPERATION_BUDGET
            || profile.buffer_deadline_window_ticks != BLOCK_DRIVER_DMA_BUFFER_DEADLINE_WINDOW_TICKS
        {
            return false;
        }
    }
    let mut previous_key = 0u64;
    for (index, profile) in profiles.iter().copied().enumerate() {
        if profile.page_count == 0
            || profile.buffer_operation_budget == 0
            || profile.buffer_deadline_window_ticks == 0
            || profile.kind != shared::device_gateway::PinnedDmaKind::DriverPrivateBounce
            || (index != 0 && profile.profile_key.raw() <= previous_key)
            || profiles[..index]
                .iter()
                .any(|previous| previous.mapping_index == profile.mapping_index)
            || !image_plan
                .boot_resident_window_mapping_matches(profile.mapping_index, profile.page_count)
        {
            return false;
        }
        previous_key = profile.profile_key.raw();
    }
    true
}

fn ordinary_bulk_buffer_window_matches_image(
    image_plan: RootImagePlanView<'_>,
    dma_profiles: &[MachineDriverDmaWindowProfile],
    profile: MachineBulkBufferWindowProfile,
) -> bool {
    let Ok(mapping) = image_plan.mapping(profile.owner_mapping_index as usize) else {
        return false;
    };
    mapping.security_class == shared::memory_security::MemorySecurityClass::Ordinary
        && !dma_profiles
            .iter()
            .any(|dma| dma.mapping_index == profile.owner_mapping_index)
        && image_plan
            .boot_resident_window_mapping_matches(profile.owner_mapping_index, profile.page_count)
}

fn ordinary_bulk_buffer_window_matches_handle(
    root_index: u32,
    handles: InitialHandlePlanView<'_>,
    profile: MachineBulkBufferWindowProfile,
) -> bool {
    let Ok(intent) = handles.intent_at_slot(profile.endpoint_client_slot) else {
        return false;
    };
    intent.source_kind == BootHandleSourceKind::EndpointClient
        && intent.source_root_index != root_index
        && intent.interface_id != MM_SYSTEM_MEMORY_INTERFACE_ID
        && intent.rights == ENDPOINT_RIGHT_INVOKE
        && intent.delegation_depth == 0
}

fn entropy_secret_bulk_window_matches_root(
    root_index: u32,
    root_role_id: u64,
    dependency_mask: u16,
    image_plan: RootImagePlanView<'_>,
    handles: InitialHandlePlanView<'_>,
    profile: MachineBulkBufferWindowProfile,
) -> bool {
    let Ok(mapping) = image_plan.mapping(profile.owner_mapping_index as usize) else {
        return false;
    };
    let Ok(intent) = handles.intent_at_slot(profile.endpoint_client_slot) else {
        return false;
    };
    let Some(expected_entropy_role) = C3_ROOT_ROLE_IDS
        .get(C3_ENTROPY_ROOT_INDEX as usize)
        .copied()
    else {
        return false;
    };
    root_index == C3_ENTROPY_ROOT_INDEX
        && root_role_id == expected_entropy_role
        && dependency_mask & (1u16 << C3_RNG_DRIVER_ROOT_INDEX) != 0
        && profile.profile_key == ENTROPY_SOURCE_BULK_PROFILE_KEY
        && profile.endpoint_client_slot == ENTROPY_SOURCE_CLIENT_SLOT
        && profile.page_count == ENTROPY_SOURCE_BULK_PAGE_COUNT
        && profile.mode == ENTROPY_SOURCE_BULK_MODE
        && profile.buffer_operation_budget == ENTROPY_SOURCE_BULK_OPERATION_BUDGET
        && profile.buffer_deadline_window_ticks == ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS
        && mapping.kind == RootImageMappingKind::ZeroedPrivate
        && mapping.security_class == shared::memory_security::MemorySecurityClass::SystemSecret
        && mapping.permissions.bits() == 0b11
        && !mapping.permissions.execute()
        && mapping.memory_bytes == ROOT_PAGE_BYTES
        && mapping.source_offset == 0
        && mapping.source_bytes == 0
        && mapping.guard_low_bytes == 0
        && mapping.guard_high_bytes == 0
        && profile.owner_mapping_index != image_plan.header().entry_mapping_index
        && profile.owner_mapping_index != image_plan.header().stack_mapping_index
        && profile.owner_mapping_index != image_plan.header().tls_mapping_index
        && profile.owner_mapping_index != image_plan.header().startup_mapping_index
        && profile.owner_mapping_index != image_plan.header().env_mapping_index
        && intent.source_kind == BootHandleSourceKind::EndpointClient
        && intent.source_root_index == C3_RNG_DRIVER_ROOT_INDEX
        && intent.interface_id == ENTROPY_SOURCE_INTERFACE_ID
        && intent.interface_revision == ENTROPY_SOURCE_INTERFACE_REVISION
        && intent.rights == ENTROPY_SOURCE_CLIENT_RIGHTS
        && intent.delegation_depth == 0
        && intent.resource_units == ENTROPY_SOURCE_QUEUE_UNITS
}

fn raw_store_secret_bulk_windows_match_root(
    root_index: u32,
    root_role_id: u64,
    entry_contract: EntryContractId,
    dependency_mask: u16,
    image_plan: RootImagePlanView<'_>,
    handles: InitialHandlePlanView<'_>,
    dma_profiles: &[MachineDriverDmaWindowProfile],
    profiles: &[MachineBulkBufferWindowProfile],
) -> bool {
    let Some(expected_role) = C3_ROOT_ROLE_IDS
        .get(C3_RAW_STORE_ROOT_INDEX as usize)
        .copied()
    else {
        return false;
    };
    if root_index != C3_RAW_STORE_ROOT_INDEX
        || root_role_id != expected_role
        || entry_contract != RAW_STORE_ENTRY_CONTRACT_ID
        || dependency_mask & (1u16 << C3_BLOCK_DRIVER_ROOT_INDEX) == 0
        || !dma_profiles.is_empty()
        || profiles.len() != 2
    {
        return false;
    }
    let Ok(intent) = handles.intent_at_slot(RAW_STORE_BLOCK_ENDPOINT_SLOT) else {
        return false;
    };
    if intent.source_kind != BootHandleSourceKind::EndpointClient
        || intent.source_root_index != C3_BLOCK_DRIVER_ROOT_INDEX
        || intent.interface_id != BLOCK_SERVICE_INTERFACE_ID
        || intent.interface_revision != BLOCK_SERVICE_INTERFACE_REVISION
        || intent.rights != RAW_STORE_BLOCK_CLIENT_RIGHTS
        || intent.delegation_depth != 0
        || intent.resource_units != BLOCK_DRIVER_SERVICE_ENDPOINT_QUEUE_UNITS
    {
        return false;
    }
    if profiles[0].profile_key != RAW_STORE_BLOCK_READ_PROFILE_KEY
        || profiles[1].profile_key != RAW_STORE_BLOCK_WRITE_PROFILE_KEY
    {
        return false;
    }
    if profiles.iter().any(|profile| {
        profile.endpoint_client_slot != RAW_STORE_BLOCK_ENDPOINT_SLOT
            || profile.page_count != RAW_STORE_BLOCK_BUFFER_PAGE_COUNT
            || profile.mode != RAW_STORE_BLOCK_BUFFER_MODE
            || profile.buffer_operation_budget != RAW_STORE_BLOCK_BUFFER_OPERATION_BUDGET
            || profile.buffer_deadline_window_ticks != RAW_STORE_BLOCK_BUFFER_DEADLINE_WINDOW_TICKS
    }) {
        return false;
    }
    if !shared::system_boot::raw_store_storage_security_classes_match(
        image_plan,
        [
            profiles[0].owner_mapping_index,
            profiles[1].owner_mapping_index,
        ],
    ) {
        return false;
    }
    profiles[0].owner_mapping_index != profiles[1].owner_mapping_index
}

fn credential_secret_bulk_windows_match_root(
    root_index: u32,
    root_role_id: u64,
    entry_contract: EntryContractId,
    dependency_mask: u16,
    image_plan: RootImagePlanView<'_>,
    handles: InitialHandlePlanView<'_>,
    dma_profiles: &[MachineDriverDmaWindowProfile],
    profiles: &[MachineBulkBufferWindowProfile],
) -> bool {
    if root_index != CREDENTIAL_ROOT_INDEX as u32
        || root_role_id != QEMU_VIRT_M1_ROOT_ROLE_IDS[CREDENTIAL_ROOT_INDEX]
        || entry_contract != CREDENTIAL_ENTRY_CONTRACT_ID
        || dependency_mask
            != ((1u16 << C3_ENTROPY_ROOT_INDEX)
                | (1u16 << shared::system_boot::IDENTITY_ROOT_INDEX))
        || !dma_profiles.is_empty()
        || profiles.len() != 2
    {
        return false;
    }
    let Ok(raw_intent) = handles.intent_at_slot(CREDENTIAL_RAW_CLIENT_SLOT) else {
        return false;
    };
    let Ok(identity_intent) = handles.intent_at_slot(CREDENTIAL_IDENTITY_CLIENT_SLOT) else {
        return false;
    };
    if raw_intent.source_kind != BootHandleSourceKind::EndpointClient
        || raw_intent.source_root_index != C3_RAW_STORE_ROOT_INDEX
        || raw_intent.interface_id != RAW_STORE_SERVICE_INTERFACE_ID
        || raw_intent.interface_revision != RAW_STORE_SERVICE_INTERFACE_REVISION
        || raw_intent.rights != shared::system_boot::CREDENTIAL_CLIENT_RIGHTS
        || raw_intent.delegation_depth != 0
        || raw_intent.resource_units != RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS
        || identity_intent.source_kind != BootHandleSourceKind::EndpointClient
        || identity_intent.source_root_index != shared::system_boot::IDENTITY_ROOT_INDEX as u32
        || identity_intent.interface_id != IDENTITY_INTERFACE_ID
        || identity_intent.interface_revision != IDENTITY_INTERFACE_REVISION
        || identity_intent.rights != shared::system_boot::CREDENTIAL_CLIENT_RIGHTS
        || identity_intent.delegation_depth != 0
        || identity_intent.resource_units != IDENTITY_QUEUE_UNITS
    {
        return false;
    }
    if profiles[0].profile_key != CREDENTIAL_RAW_READ_PROFILE_KEY
        || profiles[0].endpoint_client_slot != CREDENTIAL_RAW_CLIENT_SLOT
        || profiles[1].profile_key != CREDENTIAL_IDENTITY_PROFILE_KEY
        || profiles[1].endpoint_client_slot != CREDENTIAL_IDENTITY_CLIENT_SLOT
        || profiles.iter().any(|profile| {
            profile.page_count != CREDENTIAL_BULK_PAGE_COUNT
                || profile.mode != shared::boot_policy::MachineBulkBufferMode::WriteTransferred
                || profile.buffer_operation_budget != CREDENTIAL_BULK_OPERATION_BUDGET
                || profile.buffer_deadline_window_ticks != CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS
        })
    {
        return false;
    }
    shared::system_boot::credential_storage_mapping_indices(
        image_plan,
        profiles[0].owner_mapping_index,
        profiles[1].owner_mapping_index,
    )
    .is_some()
}

fn package_bulk_windows_match_root(
    root_index: u32,
    root_role_id: u64,
    entry_contract: EntryContractId,
    dependency_mask: u16,
    image_plan: RootImagePlanView<'_>,
    handles: InitialHandlePlanView<'_>,
    dma_profiles: &[MachineDriverDmaWindowProfile],
    profiles: &[MachineBulkBufferWindowProfile],
) -> bool {
    use shared::system_boot as boot;
    if root_index != boot::PACKAGE_ROOT_INDEX as u32
        || root_role_id != QEMU_VIRT_M1_ROOT_ROLE_IDS[boot::PACKAGE_ROOT_INDEX]
        || entry_contract != boot::PACKAGE_ENTRY_CONTRACT_ID
        // C4 and M1 retain their independently approved graph; M1 also depends on Audit.
        || ![boot::PACKAGE_START_AFTER_MASK,
            boot::PACKAGE_START_AFTER_MASK | (1 << boot::C3_AUDIT_ROOT_INDEX)]
            .contains(&dependency_mask)
        || !dma_profiles.is_empty()
        || profiles.len() != 2
    {
        return false;
    }
    let [raw, source] = [profiles[0], profiles[1]];
    if raw.profile_key != boot::PACKAGE_RAW_READ_PROFILE_KEY
        || raw.endpoint_client_slot != boot::PACKAGE_RAW_CLIENT_SLOT
        || raw.page_count != boot::PACKAGE_RAW_READ_PAGE_COUNT
        || raw.mode != shared::boot_policy::MachineBulkBufferMode::WriteTransferred
        || source.profile_key != boot::PACKAGE_SOURCE_PROFILE_KEY
        || source.endpoint_client_slot != boot::PACKAGE_MEMORY_CLIENT_SLOT
        || source.page_count != boot::PACKAGE_SOURCE_PAGE_COUNT
        || source.mode != shared::boot_policy::MachineBulkBufferMode::ReadBorrowed
        || raw.owner_mapping_index == source.owner_mapping_index
        || profiles.iter().any(|profile| {
            profile.buffer_operation_budget != boot::PACKAGE_BULK_OPERATION_BUDGET
                || profile.buffer_deadline_window_ticks != boot::PACKAGE_RAW_READ_DEADLINE_WINDOW_TICKS
                || !ordinary_bulk_buffer_window_matches_image(image_plan, dma_profiles, *profile)
        })
    {
        return false;
    }
    let Ok(raw_intent) = handles.intent_at_slot(raw.endpoint_client_slot) else {
        return false;
    };
    let Ok(mm_intent) = handles.intent_at_slot(source.endpoint_client_slot) else {
        return false;
    };
    // The complete initial plan is pinned by machine policy. The cross-root verifier also
    // matches each resource key/queue to its actual provider; this exception fixes the routes.
    raw_intent.source_kind == BootHandleSourceKind::EndpointClient
        && raw_intent.source_root_index == C3_RAW_STORE_ROOT_INDEX
        && raw_intent.interface_id == RAW_STORE_SERVICE_INTERFACE_ID
        && raw_intent.interface_revision == RAW_STORE_SERVICE_INTERFACE_REVISION
        && raw_intent.rights == boot::PACKAGE_CLIENT_RIGHTS
        && raw_intent.operation_budget == boot::PACKAGE_BULK_OPERATION_BUDGET
        && raw_intent.delegation_depth == 0
        && mm_intent.source_kind == BootHandleSourceKind::EndpointClient
        && mm_intent.source_root_index == boot::C3_MM_ROOT_INDEX
        && mm_intent.interface_id == MM_SYSTEM_MEMORY_INTERFACE_ID
        && mm_intent.interface_revision == shared::memory_service::C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION
        && mm_intent.rights == boot::PACKAGE_CLIENT_RIGHTS
        && mm_intent.operation_budget == boot::PACKAGE_BULK_OPERATION_BUDGET
        && mm_intent.delegation_depth == 0
}

fn system_assembler_ordinary_bulk_windows_match_root(
    root_index: u32,
    root_role_id: u64,
    entry_contract: EntryContractId,
    dependency_mask: u16,
    image_plan: RootImagePlanView<'_>,
    handles: InitialHandlePlanView<'_>,
    dma_profiles: &[MachineDriverDmaWindowProfile],
    profiles: &[MachineBulkBufferWindowProfile],
) -> bool {
    use shared::boot_policy::MachineBulkBufferMode;
    use shared::system_boot as boot;
    // This is the approved nine-root local SYSTEM ordinal, not the C4 ordinal ten.
    // NORMAL's ordinal three and imported MM routes cannot acquire this third window.
    if root_index != shared::boot_policy::M1_SYSTEM_ROOT_COUNT - 1
        || root_role_id != QEMU_VIRT_M1_ROOT_ROLE_IDS[boot::ASSEMBLER_ROOT_INDEX]
        || entry_contract != boot::ASSEMBLER_ENTRY_CONTRACT_ID
        || dependency_mask != boot::M1_SYSTEM_ASSEMBLER_START_AFTER_MASK
        || !dma_profiles.is_empty()
        || profiles.len() != 3
    {
        return false;
    }
    let expected = [
        (
            boot::ASSEMBLER_CATALOG_PROFILE_KEY,
            boot::ASSEMBLER_PACKAGE_CLIENT_SLOT,
            boot::ASSEMBLER_CATALOG_BULK_PAGE_COUNT,
            MachineBulkBufferMode::WriteTransferred,
        ),
        (
            boot::ASSEMBLER_RAW_PROFILE_KEY,
            boot::ASSEMBLER_RAW_CLIENT_SLOT,
            boot::ASSEMBLER_RAW_READ_PAGE_COUNT,
            MachineBulkBufferMode::WriteTransferred,
        ),
        (
            boot::ASSEMBLER_ORDINARY_PROFILE_KEY,
            boot::ASSEMBLER_MEMORY_CLIENT_SLOT,
            boot::ASSEMBLER_ORDINARY_PAGE_COUNT,
            MachineBulkBufferMode::ReadBorrowed,
        ),
    ];
    for (index, (&profile, &(key, slot, pages, mode))) in profiles.iter().zip(&expected).enumerate()
    {
        if profile.profile_key != key
            || profile.endpoint_client_slot != slot
            || profile.page_count != pages
            || profile.mode != mode
            || profile.buffer_operation_budget != boot::ASSEMBLER_BULK_OPERATION_BUDGET
            || profile.buffer_deadline_window_ticks != boot::ASSEMBLER_BULK_DEADLINE_WINDOW_TICKS
            || profiles[..index]
                .iter()
                .any(|previous| previous.owner_mapping_index == profile.owner_mapping_index)
            || !ordinary_bulk_buffer_window_matches_image(image_plan, dma_profiles, profile)
        {
            return false;
        }
    }
    let clients = [
        (
            boot::ASSEMBLER_PACKAGE_CLIENT_SLOT,
            boot::PACKAGE_ROOT_INDEX as u32,
            shared::package_catalog_service::INTERFACE_ID,
            shared::package_catalog_service::INTERFACE_REVISION,
            boot::PACKAGE_QUEUE_UNITS,
        ),
        (
            boot::ASSEMBLER_RAW_CLIENT_SLOT,
            C3_RAW_STORE_ROOT_INDEX,
            RAW_STORE_SERVICE_INTERFACE_ID,
            RAW_STORE_SERVICE_INTERFACE_REVISION,
            RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS,
        ),
        (
            boot::ASSEMBLER_MEMORY_CLIENT_SLOT,
            boot::C3_MM_ROOT_INDEX,
            MM_SYSTEM_MEMORY_INTERFACE_ID,
            shared::memory_service::C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
            4,
        ),
    ];
    // Resource keys are additionally matched to actual local providers by the complete
    // cross-root verifier; a changed key or queue cannot be independently reapproved here.
    clients
        .iter()
        .all(|&(slot, provider, interface, revision, queue)| {
            handles.intent_at_slot(slot).is_ok_and(|intent| {
                intent.source_kind == BootHandleSourceKind::EndpointClient
                    && intent.source_root_index == provider
                    && intent.resource_key != 0
                    && intent.interface_id == interface
                    && intent.interface_revision == revision
                    && intent.rights == boot::ASSEMBLER_CLIENT_RIGHTS
                    && intent.operation_budget == boot::ASSEMBLER_BULK_OPERATION_BUDGET
                    && intent.delegation_depth == 0
                    && intent.resource_units == queue
            })
        })
}

fn normal_assembler_peer_bulk_windows_match_root(
    root_index: u32,
    root_role_id: u64,
    entry_contract: EntryContractId,
    dependency_mask: u16,
    image_plan: RootImagePlanView<'_>,
    handles: InitialHandlePlanView<'_>,
    dma_profiles: &[MachineDriverDmaWindowProfile],
    profiles: &[MachineBulkBufferWindowProfile],
) -> bool {
    use shared::system_boot as boot;
    if root_index != shared::boot_policy::M1_NORMAL_ROOT_COUNT - 1
        || root_role_id != QEMU_VIRT_M1_ROOT_ROLE_IDS[boot::ASSEMBLER_ROOT_INDEX]
        || entry_contract != boot::ASSEMBLER_ENTRY_CONTRACT_ID
        || dependency_mask != 1 << boot::C3_AUDIT_ROOT_INDEX
        || !dma_profiles.is_empty()
        || profiles.len() != 4
        || profiles.iter().enumerate().any(|(index, profile)| profiles[..index].iter().any(|prior| prior.owner_mapping_index == profile.owner_mapping_index))
    {
        return false;
    }
    for (profile, key, slot, pages, deadline) in [
        (
            profiles[0],
            boot::ASSEMBLER_CATALOG_PROFILE_KEY,
            boot::ASSEMBLER_PACKAGE_CLIENT_SLOT,
            boot::ASSEMBLER_CATALOG_BULK_PAGE_COUNT,
            boot::ASSEMBLER_BULK_DEADLINE_WINDOW_TICKS,
        ),
        (
            profiles[1],
            boot::ASSEMBLER_RAW_PROFILE_KEY,
            boot::ASSEMBLER_RAW_CLIENT_SLOT,
            boot::ASSEMBLER_RAW_READ_PAGE_COUNT,
            boot::ASSEMBLER_RAW_READ_DEADLINE_WINDOW_TICKS,
        ),
    ] {
        if profile.profile_key != key
            || profile.endpoint_client_slot != slot
            || profile.page_count != pages
            || profile.mode != shared::boot_policy::MachineBulkBufferMode::WriteTransferred
            || profile.buffer_operation_budget != boot::ASSEMBLER_BULK_OPERATION_BUDGET
            || profile.buffer_deadline_window_ticks != deadline
            || !ordinary_bulk_buffer_window_matches_image(image_plan, dma_profiles, profile)
        {
            return false;
        }
    }
    // The third window is the signed MM source route; the fourth is Terminal Borrow I/O.
    let peers = [
        (
            boot::ASSEMBLER_PACKAGE_CLIENT_SLOT,
            0x534f_5350_4b47_5201,
            shared::package_catalog_service::INTERFACE_ID,
            shared::package_catalog_service::INTERFACE_REVISION,
            boot::PACKAGE_QUEUE_UNITS,
        ),
        (
            boot::ASSEMBLER_RAW_CLIENT_SLOT,
            0x534f_5352_4157_5201,
            RAW_STORE_SERVICE_INTERFACE_ID,
            RAW_STORE_SERVICE_INTERFACE_REVISION,
            RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS,
        ),
    ];
    peers
        .iter()
        .all(|&(slot, resource_key, interface, revision, queue)| {
            handles.intent_at_slot(slot).is_ok_and(|intent| {
                intent.source_kind == BootHandleSourceKind::M1SystemEndpointClient
                    && intent.source_root_index == shared::boot_root::NO_ROOT_INDEX
                    && intent.resource_key == resource_key
                    && intent.interface_id == interface
                    && intent.interface_revision == revision
                    && intent.rights == boot::ASSEMBLER_CLIENT_RIGHTS
                    && intent.operation_budget == boot::ASSEMBLER_BULK_OPERATION_BUDGET
                    && intent.delegation_depth == 0
                    && intent.resource_units == queue
            })
        })
        && handles
            .intent_at_slot(boot::ASSEMBLER_MEMORY_CLIENT_SLOT)
            .is_ok_and(|intent| {
                intent.source_kind == BootHandleSourceKind::EndpointClient
                    && intent.source_root_index == boot::C3_MM_ROOT_INDEX
                    && intent.resource_key != 0
                    && intent.interface_id == MM_SYSTEM_MEMORY_INTERFACE_ID
                    && intent.interface_revision
                        == shared::memory_service::C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION
                    && intent.rights == boot::ASSEMBLER_CLIENT_RIGHTS
                    && intent.operation_budget == boot::ASSEMBLER_BULK_OPERATION_BUDGET
                    && intent.delegation_depth == 0
                    && intent.resource_units == 4
            })
        && profiles[2].profile_key == boot::ASSEMBLER_ORDINARY_PROFILE_KEY
        && profiles[2].endpoint_client_slot == boot::ASSEMBLER_MEMORY_CLIENT_SLOT
        && profiles[2].page_count == boot::ASSEMBLER_ORDINARY_PAGE_COUNT
        && profiles[2].mode == shared::boot_policy::MachineBulkBufferMode::ReadBorrowed
        && profiles[2].buffer_operation_budget == boot::ASSEMBLER_BULK_OPERATION_BUDGET
        && profiles[2].buffer_deadline_window_ticks == boot::ASSEMBLER_BULK_DEADLINE_WINDOW_TICKS
        && ordinary_bulk_buffer_window_matches_image(image_plan, dma_profiles, profiles[2])
        && profiles[3].profile_key == boot::ASSEMBLER_TERMINAL_PROFILE_KEY
        && profiles[3].endpoint_client_slot == boot::ASSEMBLER_NORMAL_SUPPORT_TERMINAL_SLOT
        && profiles[3].page_count == boot::ASSEMBLER_TERMINAL_PAGE_COUNT
        && profiles[3].mode == shared::boot_policy::MachineBulkBufferMode::ReadBorrowed
        && profiles[3].buffer_operation_budget == 1
        && profiles[3].buffer_deadline_window_ticks == boot::ASSEMBLER_BULK_DEADLINE_WINDOW_TICKS
        && ordinary_bulk_buffer_window_matches_image(image_plan, dma_profiles, profiles[3])
        && handles.intent_at_slot(boot::ASSEMBLER_NORMAL_SUPPORT_TERMINAL_SLOT).is_ok_and(|intent| {
            intent.source_kind == BootHandleSourceKind::M1SystemEndpointClient
                && intent.source_root_index == shared::boot_root::NO_ROOT_INDEX
                && intent.resource_key == 4
                && intent.interface_id == shared::terminal_service::INTERFACE_ID
                && intent.interface_revision == shared::terminal_service::INTERFACE_REVISION
                && intent.rights == boot::ASSEMBLER_CLIENT_RIGHTS
                && intent.operation_budget == 1 && intent.delegation_depth == 0 && intent.resource_units == 2
        })
}

fn audit_peer_bulk_windows_match_root(
    root_index: u32,
    root_role_id: u64,
    entry_contract: EntryContractId,
    dependency_mask: u16,
    image_plan: RootImagePlanView<'_>,
    handles: InitialHandlePlanView<'_>,
    dma: &[MachineDriverDmaWindowProfile],
    profiles: &[MachineBulkBufferWindowProfile],
) -> bool {
    use shared::system_boot as boot;
    if !boot::m1_audit_post_ready_sink_owner(root_index, root_role_id, entry_contract)
        || dependency_mask != 1 << boot::C3_MM_ROOT_INDEX
        || !dma.is_empty()
        || profiles.len() != 1
    {
        return false;
    }
    let p = profiles[0];
    let raw = handles.intent_at_slot(boot::M1_AUDIT_RAW_CLIENT_SLOT);
    let mm = handles.intent_at_slot(boot::M1_AUDIT_MEMORY_CLIENT_SLOT);
    p.profile_key == boot::M1_AUDIT_RAW_PROFILE_KEY
        && p.endpoint_client_slot == boot::M1_AUDIT_RAW_CLIENT_SLOT
        && p.page_count == boot::M1_AUDIT_RAW_PAGE_COUNT
        && p.mode == shared::boot_policy::MachineBulkBufferMode::WriteTransferred
        && p.buffer_operation_budget == 1
        && p.buffer_deadline_window_ticks == u64::MAX / 2
        && ordinary_bulk_buffer_window_matches_image(image_plan, dma, p)
        && raw.is_ok_and(|r| {
            r.source_kind == BootHandleSourceKind::M1SystemEndpointClient
                && r.source_root_index == shared::boot_root::NO_ROOT_INDEX
                && r.resource_key == 0x534f_5352_4157_5201
                && r.interface_id == RAW_STORE_SERVICE_INTERFACE_ID
                && r.interface_revision == RAW_STORE_SERVICE_INTERFACE_REVISION
                && r.rights == ENDPOINT_RIGHT_INVOKE
                && r.operation_budget == 1
                && r.delegation_depth == 0
                && r.resource_units == shared::system_boot::RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS
        })
        && mm.is_ok_and(|m| {
            m.source_kind == BootHandleSourceKind::EndpointClient
                && m.source_root_index == boot::C3_MM_ROOT_INDEX
                && m.interface_id == MM_SYSTEM_MEMORY_INTERFACE_ID
                && m.interface_revision
                    == shared::memory_service::C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION
                && m.rights == ENDPOINT_RIGHT_INVOKE
                && m.operation_budget == 1
                && m.delegation_depth == 0
        })
}

fn bulk_buffer_windows_match_root(
    root_index: u32,
    root_role_id: u64,
    entry_contract: EntryContractId,
    dependency_mask: u16,
    image_plan: RootImagePlanView<'_>,
    handles: InitialHandlePlanView<'_>,
    dma_profiles: &[MachineDriverDmaWindowProfile],
    profiles: &[MachineBulkBufferWindowProfile],
) -> bool {
    if profiles.len() > MAX_ROOT_IMAGE_MAPPINGS {
        return false;
    }
    if handles.intent_at_slot(shared::system_boot::M1_AUDIT_RAW_CLIENT_SLOT)
        .is_ok_and(|intent|intent.source_kind==BootHandleSourceKind::M1SystemEndpointClient)
        && entry_contract==shared::system_boot::M1_AUDIT_ENTRY_CONTRACT_ID {
        return audit_peer_bulk_windows_match_root(root_index,root_role_id,entry_contract,
            dependency_mask,image_plan,handles,dma_profiles,profiles);
    }
    if root_index == shared::boot_policy::M1_NORMAL_ROOT_COUNT - 1
        && entry_contract == shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID
    {
        return normal_assembler_peer_bulk_windows_match_root(
            root_index, root_role_id, entry_contract, dependency_mask, image_plan, handles,
            dma_profiles, profiles,
        );
    }
    if entry_contract == shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID
        && ((root_index == shared::boot_policy::M1_SYSTEM_ROOT_COUNT - 1
             && root_role_id == QEMU_VIRT_M1_ROOT_ROLE_IDS[shared::system_boot::ASSEMBLER_ROOT_INDEX])
            || profiles.iter().any(|profile| profile.profile_key == shared::system_boot::ASSEMBLER_ORDINARY_PROFILE_KEY))
    {
        return system_assembler_ordinary_bulk_windows_match_root(
            root_index, root_role_id, entry_contract, dependency_mask, image_plan, handles,
            dma_profiles, profiles,
        );
    }
    if root_index == shared::system_boot::PACKAGE_ROOT_INDEX as u32
        || entry_contract == shared::system_boot::PACKAGE_ENTRY_CONTRACT_ID
    {
        return package_bulk_windows_match_root(
            root_index, root_role_id, entry_contract, dependency_mask, image_plan, handles,
            dma_profiles, profiles,
        );
    }
    let mut previous_key = 0u64;
    if root_index == C3_RAW_STORE_ROOT_INDEX || entry_contract == RAW_STORE_ENTRY_CONTRACT_ID {
        return raw_store_secret_bulk_windows_match_root(
            root_index,
            root_role_id,
            entry_contract,
            dependency_mask,
            image_plan,
            handles,
            dma_profiles,
            profiles,
        );
    }
    if root_index == CREDENTIAL_ROOT_INDEX as u32 || entry_contract == CREDENTIAL_ENTRY_CONTRACT_ID
    {
        return credential_secret_bulk_windows_match_root(
            root_index,
            root_role_id,
            entry_contract,
            dependency_mask,
            image_plan,
            handles,
            dma_profiles,
            profiles,
        );
    }
    for (index, profile) in profiles.iter().copied().enumerate() {
        if profile.page_count == 0
            || profile.buffer_operation_budget == 0
            || profile.buffer_deadline_window_ticks == 0
            || (index != 0 && profile.profile_key.raw() <= previous_key)
            || profiles[..index]
                .iter()
                .any(|previous| previous.owner_mapping_index == profile.owner_mapping_index)
            || !((ordinary_bulk_buffer_window_matches_image(image_plan, dma_profiles, profile)
                && ordinary_bulk_buffer_window_matches_handle(root_index, handles, profile))
                || entropy_secret_bulk_window_matches_root(
                    root_index,
                    root_role_id,
                    dependency_mask,
                    image_plan,
                    handles,
                    profile,
                ))
        {
            return false;
        }
        previous_key = profile.profile_key.raw();
    }
    true
}

/// Build the source proof in the caller's final transaction storage. Failed verification
/// leaves no published source and does not mutate the generation ledger or contact HiveBase.
pub(crate) fn prepare_verified_boot_generation_source_into<'a, P: BootRootPolicy>(
    authenticated: AuthenticatedBootBundle<'a>,
    source_lease: BootBundleSourceLeaseReceipt,
    policy: &P,
    out: &mut MaybeUninit<BootGenerationMaterializationSource<'a>>,
) -> Result<(), BootGenerationVerificationError> {
    let ptr = out.as_mut_ptr();
    // SAFETY: each field is disjoint aligned storage; no enclosing source reference exists
    // until both semantic verification and lease/blueprint checks have succeeded.
    let semantic = unsafe {
        &mut *core::ptr::addr_of_mut!((*ptr).semantic)
            .cast::<MaybeUninit<SemanticallyVerifiedBootBundle<'a>>>()
    };
    verify_boot_root_plans_into(authenticated, policy, semantic)?;
    let semantic = unsafe { semantic.assume_init_ref() };
    validate_source_lease(semantic.authenticated().receipt(), source_lease)?;
    let blueprint = derive_boot_generation_blueprint(semantic)?;
    unsafe {
        core::ptr::addr_of_mut!((*ptr).blueprint).write(blueprint);
        core::ptr::addr_of_mut!((*ptr).source_lease).write(source_lease);
    }
    Ok(())
}

/// Bind the bounded preflight projection to the exact borrowed source needed by materialization.
///
/// Keeping these values together prevents a caller from discarding the authenticated bytes and
/// later reloading an equal-looking image through an unauthenticated disk offset. The caller must
/// additionally keep the HiveBase boot-source lease live until resident materialization commits;
/// this Rust lifetime prevents ordinary memory reuse but does not itself stop device DMA.
#[cfg(test)]
pub fn prepare_boot_generation_materialization(
    semantic: SemanticallyVerifiedBootBundle<'_>,
    source_lease: BootBundleSourceLeaseReceipt,
) -> Result<BootGenerationMaterializationSource<'_>, BootGenerationVerificationError> {
    validate_source_lease(semantic.authenticated().receipt(), source_lease)?;
    let blueprint = derive_boot_generation_blueprint(&semantic)?;
    Ok(BootGenerationMaterializationSource {
        semantic,
        blueprint,
        source_lease,
    })
}

pub(crate) fn validate_source_lease(
    receipt: BootBundleAuthenticityReceipt,
    source_lease: BootBundleSourceLeaseReceipt,
) -> Result<(), BootGenerationVerificationError> {
    if source_lease.m1_local_source() != receipt.m1_local_source() {
        return Err(BootGenerationVerificationError::SourceLeaseLocalIdentityMismatch);
    }
    if source_lease.boot_attempt() != receipt.boot_attempt() {
        return Err(BootGenerationVerificationError::SourceLeaseAttemptMismatch);
    }
    if source_lease.physical_slot_generation() != receipt.physical_slot_generation() {
        return Err(BootGenerationVerificationError::SourceLeaseSlotMismatch);
    }
    if source_lease.bundle_bytes() != receipt.bundle_bytes() {
        return Err(BootGenerationVerificationError::SourceLeaseLengthMismatch);
    }
    if !constant_time_eq::constant_time_eq_32(
        &source_lease.bundle_digest(),
        &receipt.bundle_digest(),
    ) {
        return Err(BootGenerationVerificationError::SourceLeaseDigestMismatch);
    }
    Ok(())
}

/// Normalize the exact signed root graph and its minimum resource demand. The projection may
/// outlive the protected boot source only after materialization has produced resident ownership
/// receipts; by itself it cannot load a root image.
///
/// Semantic verification makes every parse below infallible for unchanged bytes, but this method
/// still propagates structured failures instead of relying on that assumption across module
/// boundaries. It does not reserve capacity or mint a generation identity.
fn derive_boot_generation_blueprint(
    semantic: &SemanticallyVerifiedBootBundle<'_>,
) -> Result<BootGenerationBlueprint, BootGenerationVerificationError> {
    let authenticated = semantic.authenticated();
    let view = authenticated.view();
    let header = view.header();
    let receipt = authenticated.receipt();
    let kernel_plan_object_index = view.kernel_bootstrap_plan_object_index()?;
    let kernel_image_object_index = view.kernel_image_bytes_object_index()?;
    let kernel_plan_object = view.object(kernel_plan_object_index)?;
    let kernel_image_object = view.object(kernel_image_object_index)?;
    let kernel_plan = parse_kernel_bootstrap_plan(view)?;
    let kernel_binding_digest = kernel_bootstrap_binding_digest(
        receipt.bundle_digest(),
        kernel_plan_object_index as u32,
        kernel_plan_object.digest,
        kernel_image_object_index as u32,
        kernel_image_object.digest,
        kernel_plan.header(),
    );
    let mut roots = [None; MAX_BOOT_ROOTS];
    let mut requirements = BootGenerationRequirements {
        root_processes: header.root_count,
        root_threads: header.root_count,
        root_address_spaces: header.root_count,
        root_start_permits: header.root_count,
        root_launch_authorities: header.root_count,
        ..BootGenerationRequirements::default()
    };
    let mut pm_root_index = None;
    let mut mm_root_index = None;
    #[cfg(feature = "c4-memory-import")]
    let mut workspace_usage = MemoryPageLimits {
        virtual_pages: 0,
        preserve_pages: 0,
        resident_pages: 0,
    };

    for root_index in 0..header.root_count as usize {
        let root = view.root(root_index)?;
        if root.is_pm_genesis() {
            pm_root_index = Some(root_index as u32);
        }
        let image_plan = parse_image_plan(view, root_index)?;
        let image_object = view.object(image_plan.header().root_image_bytes_object as usize)?;
        let startup = image_plan
            .validate_image_bytes(
                image_plan.header().root_image_bytes_object,
                view.object_bytes(image_plan.header().root_image_bytes_object as usize)?,
            )
            .map_err(|error| BootGenerationVerificationError::RootPlan {
                root_index: root_index as u32,
                error,
            })?;
        let handles = parse_handle_plan(view, root_index)?;
        let mut dependency_mask = 0u16;
        for local in 0..root.dependency_count as usize {
            let dependency = view.dependency(root.first_dependency as usize + local)?;
            dependency_mask |= 1u16
                .checked_shl(dependency)
                .ok_or(BootGenerationVerificationError::BlueprintCapacityExceeded)?;
        }

        let mut immutable_image_pages = 0u64;
        let mut private_image_pages = 0u64;
        let mut zeroed_private_pages = 0u64;
        for mapping_index in 0..image_plan.header().mapping_count as usize {
            let mapping = image_plan.mapping(mapping_index).map_err(|error| {
                BootGenerationVerificationError::RootPlan {
                    root_index: root_index as u32,
                    error,
                }
            })?;
            let pages = mapping.memory_bytes / ROOT_PAGE_BYTES;
            let counter = match mapping.kind {
                RootImageMappingKind::SealedImage => &mut immutable_image_pages,
                RootImageMappingKind::PrivateImage => &mut private_image_pages,
                RootImageMappingKind::ZeroedPrivate | RootImageMappingKind::Stack => {
                    &mut zeroed_private_pages
                }
            };
            *counter = counter
                .checked_add(pages)
                .ok_or(BootGenerationVerificationError::BlueprintCapacityExceeded)?;
        }

        #[cfg(feature = "c4-memory-import")]
        {
            let usage = image_plan
                .memory_page_usage()
                .map_err(|error| match error {
                    BootRootPlanError::CapacityExceeded => {
                        BootGenerationVerificationError::BlueprintCapacityExceeded
                    }
                    error => BootGenerationVerificationError::RootPlan {
                        root_index: root_index as u32,
                        error,
                    },
                })?;
            if !usage.fits_within(semantic.memory_limits[root_index]) {
                return Err(BootGenerationVerificationError::BlueprintCapacityExceeded);
            }
            checked_add_u64(&mut workspace_usage.virtual_pages, usage.virtual_pages)?;
            checked_add_u64(&mut workspace_usage.preserve_pages, usage.preserve_pages)?;
            checked_add_u64(&mut workspace_usage.resident_pages, usage.resident_pages)?;
            if !workspace_usage.fits_within(semantic.memory_policy.workspace_limits) {
                return Err(BootGenerationVerificationError::BlueprintCapacityExceeded);
            }
        }

        let mut endpoint_objects = 0u32;
        let mut device_objects = 0u32;
        for handle_index in 0..handles.header().entry_count as usize {
            let intent = handles.intent(handle_index).map_err(|error| {
                BootGenerationVerificationError::RootPlan {
                    root_index: root_index as u32,
                    error,
                }
            })?;
            if matches!(
                intent.source_kind,
                BootHandleSourceKind::EndpointProvider
                    | BootHandleSourceKind::M1SystemEndpointClient
            ) {
                endpoint_objects = endpoint_objects
                    .checked_add(1)
                    .ok_or(BootGenerationVerificationError::BlueprintCapacityExceeded)?;
            }
            if intent.source_kind == BootHandleSourceKind::BootMemoryHandoff {
                mm_root_index = Some(root_index as u32);
            }
            if intent.source_kind == BootHandleSourceKind::Device {
                device_objects = device_objects
                    .checked_add(1)
                    .ok_or(BootGenerationVerificationError::BlueprintCapacityExceeded)?;
            }
            if intent.source_kind == BootHandleSourceKind::SystemLaunchIssuer {
                let (_, profile) = semantic.system_issuer_profiles[root_index]
                    .filter(|(index, _)| *index as usize == handle_index)
                    .ok_or(BootGenerationVerificationError::BlueprintCapacityExceeded)?;
                checked_add_u32(&mut requirements.system_issuer_authorities, 1)?;
                checked_add_u32(&mut requirements.ordinary_child_authorities, profile.child_ceiling)?;
            }
        }

        checked_add_u32(
            &mut requirements.mapping_records,
            image_plan.header().mapping_count,
        )?;
        checked_add_u32(
            &mut requirements.initial_handle_slots,
            handles.header().entry_count,
        )?;
        checked_add_u32(&mut requirements.endpoint_objects, endpoint_objects)?;
        checked_add_u32(&mut requirements.device_objects, device_objects)?;
        checked_add_u64(
            &mut requirements.immutable_image_pages,
            immutable_image_pages,
        )?;
        checked_add_u64(&mut requirements.private_image_pages, private_image_pages)?;
        checked_add_u64(&mut requirements.zeroed_private_pages, zeroed_private_pages)?;

        let image_plan_object = view.object(root.root_image_plan_object as usize)?;
        let context_object = view.object(root.execution_context_object as usize)?;
        let handle_object = view.object(root.initial_handle_plan_object as usize)?;
        roots[root_index] = Some(BootRootBlueprint {
            #[cfg(feature = "c4-memory-import")]
            memory_limits: semantic.memory_limits[root_index],
            root_index: root_index as u32,
            role: RootRoleId::new(root.root_role_id)
                .ok_or(BootGenerationVerificationError::BlueprintCapacityExceeded)?,
            dependency_mask,
            root_image_plan_digest: image_plan_object.digest,
            execution_context_digest: context_object.digest,
            initial_handle_plan_digest: handle_object.digest,
            root_image_bytes_digest: image_object.digest,
            package_revision_digest: image_plan.header().package_revision_digest,
            ready_contract_digest: semantic.ready_contract_digests[root_index],
            entry_contract: startup.header().entry_contract,
            launch_timeout_ticks: semantic.launch_timeout_ticks[root_index],
            layout_window_start: semantic.layout_window_starts[root_index],
            layout_window_end: semantic.layout_window_ends[root_index],
            max_stack_random_padding: semantic.max_stack_random_paddings[root_index],
            mapping_count: image_plan.header().mapping_count,
            startup_abi_revision: image_plan.header().startup_abi_revision,
            startup_mapping_index: image_plan.header().startup_mapping_index,
            startup_data_offset: image_plan.header().startup_data_offset,
            startup_data_bytes: image_plan.header().startup_data_bytes,
            initial_handle_count: handles.header().entry_count,
            immutable_image_pages,
            private_image_pages,
            zeroed_private_pages,
            driver_dma_window_count: semantic.driver_dma_window_counts[root_index],
            driver_dma_window_policy_digest: semantic.driver_dma_window_policy_digests[root_index],
            bulk_buffer_window_count: semantic.bulk_buffer_window_counts[root_index],
            bulk_buffer_window_policy_digest: semantic.bulk_buffer_window_policy_digests
                [root_index],
        });
    }

    // D115 M1 deliberately forbids boot-time object deduplication: every mapping owns exactly
    // one locally minted object identity, even when two immutable mappings have equal bytes.
    requirements.memory_objects = requirements.mapping_records;
    requirements.launch_authority_slots()
        .ok_or(BootGenerationVerificationError::BlueprintCapacityExceeded)?;

    let pm_root_index =
        pm_root_index.ok_or(BootGenerationVerificationError::BlueprintCapacityExceeded)?;
    let mm_root_index =
        mm_root_index.ok_or(BootGenerationVerificationError::BlueprintCapacityExceeded)?;
    let foundation_core = (1u16 << pm_root_index) | (1u16 << mm_root_index);
    if semantic.foundation_root_mask & foundation_core != foundation_core {
        return Err(BootGenerationVerificationError::RootSetPolicyDenied);
    }

    Ok(BootGenerationBlueprint {
        #[cfg(feature = "c4-memory-import")]
        memory_policy: semantic.memory_policy,
        bundle_digest: receipt.bundle_digest(),
        kernel_binding_digest,
        kernel_revision_digest: kernel_plan.header().kernel_revision_digest,
        kernel_plan_object_index: kernel_plan_object_index as u32,
        kernel_plan_object_digest: kernel_plan_object.digest,
        kernel_image_object_index: kernel_image_object_index as u32,
        kernel_image_object_digest: kernel_image_object.digest,
        boot_attempt: receipt.boot_attempt(),
        physical_slot_generation: receipt.physical_slot_generation(),
        trust_policy_epoch: receipt.trust_policy_epoch(),
        generation_sequence: receipt.generation_sequence(),
        root_count: header.root_count,
        foundation_root_mask: semantic.foundation_root_mask,
        ordinary_device_policy: semantic.ordinary_device_policy,
        ordinary_uart_target: semantic.ordinary_uart_target,
        ordinary_identity_target: semantic.ordinary_identity_target,
        ordinary_environment_target: semantic.ordinary_environment_target,
        ordinary_bulk_windows: semantic.ordinary_bulk_windows,
        ordinary_memory_profiles: semantic.ordinary_memory_profiles,
        ordinary_peer_export: semantic.ordinary_peer_export,
        pm_root_index,
        mm_root_index,
        requirements,
        roots,
    })
}

fn parse_kernel_bootstrap_plan(
    view: BootBundleView<'_>,
) -> Result<KernelBootstrapPlanView<'_>, BootGenerationVerificationError> {
    let index = view.kernel_bootstrap_plan_object_index()?;
    KernelBootstrapPlanView::parse(view.object_bytes(index)?)
        .map_err(BootGenerationVerificationError::KernelPlan)
}

fn verify_kernel_bootstrap_plan(
    view: BootBundleView<'_>,
) -> Result<(), BootGenerationVerificationError> {
    let plan = parse_kernel_bootstrap_plan(view)?;
    let image_index = view.kernel_image_bytes_object_index()?;
    let image = view.object(image_index)?;
    if plan
        .validate_image_object(image_index as u32, image.bytes)
        .is_err()
    {
        return Err(BootGenerationVerificationError::KernelImageObjectMismatch);
    }
    Ok(())
}

fn checked_add_u32(target: &mut u32, value: u32) -> Result<(), BootGenerationVerificationError> {
    *target = target
        .checked_add(value)
        .ok_or(BootGenerationVerificationError::BlueprintCapacityExceeded)?;
    Ok(())
}

fn checked_add_u64(target: &mut u64, value: u64) -> Result<(), BootGenerationVerificationError> {
    *target = target
        .checked_add(value)
        .ok_or(BootGenerationVerificationError::BlueprintCapacityExceeded)?;
    Ok(())
}

fn parse_image_plan<'a>(
    view: BootBundleView<'a>,
    root_index: usize,
) -> Result<RootImagePlanView<'a>, BootGenerationVerificationError> {
    let root = view.root(root_index)?;
    RootImagePlanView::parse(view.object_bytes(root.root_image_plan_object as usize)?).map_err(
        |error| BootGenerationVerificationError::RootPlan {
            root_index: root_index as u32,
            error,
        },
    )
}

fn parse_execution_context(
    view: BootBundleView<'_>,
    root_index: usize,
) -> Result<BootExecutionContextPlan, BootGenerationVerificationError> {
    let root = view.root(root_index)?;
    BootExecutionContextPlan::parse(view.object_bytes(root.execution_context_object as usize)?)
        .map_err(|error| BootGenerationVerificationError::RootPlan {
            root_index: root_index as u32,
            error,
        })
}

fn parse_handle_plan<'a>(
    view: BootBundleView<'a>,
    root_index: usize,
) -> Result<InitialHandlePlanView<'a>, BootGenerationVerificationError> {
    let root = view.root(root_index)?;
    InitialHandlePlanView::parse(view.object_bytes(root.initial_handle_plan_object as usize)?)
        .map_err(|error| BootGenerationVerificationError::RootPlan {
            root_index: root_index as u32,
            error,
        })
}

fn validate_endpoint_graph(
    view: BootBundleView<'_>,
) -> Result<(), BootGenerationVerificationError> {
    use shared::boot_root::BootEndpointGraphError as Error;
    shared::boot_root::validate_boot_endpoint_graph(view).map_err(|error| match error {
        Error::Bundle(error) => error.into(),
        Error::RootPlan { root_index, error } => {
            BootGenerationVerificationError::RootPlan { root_index, error }
        }
        Error::DuplicateEndpointProvider { resource_key } => {
            BootGenerationVerificationError::DuplicateEndpointProvider { resource_key }
        }
        Error::MissingEndpointProvider {
            root_index,
            resource_key,
        } => BootGenerationVerificationError::MissingEndpointProvider {
            root_index,
            resource_key,
        },
        Error::EndpointContractMismatch {
            root_index,
            resource_key,
        } => BootGenerationVerificationError::EndpointContractMismatch {
            root_index,
            resource_key,
        },
        Error::EndpointDependencyMissing {
            root_index,
            provider_index,
        } => BootGenerationVerificationError::EndpointDependencyMissing {
            root_index,
            provider_index,
        },
    })
}

pub fn bundle_digest(bytes: &[u8]) -> [u8; 32] {
    boot_bundle_digest(bytes)
}

pub fn object_digest(kind: BootObjectKind, bytes: &[u8]) -> [u8; 32] {
    boot_object_digest(kind, bytes)
}

#[cfg(all(test, feature = "formal-c3"))]
#[allow(dead_code)]
#[path = "../../../machines/qemu-virt-m1-c3.rs"]
mod formal_test_machine;

#[cfg(test)]
#[cfg(feature = "c4-memory-import")]
#[path = "boot_generation_package_tests.rs"]
mod package_bulk_tests;

#[cfg(test)]
pub(crate) mod tests {
    #[cfg(feature = "source-caller-host")]
    pub(crate) mod m1_caller { include!("boot_generation_m1_caller_tests.rs"); }
    #[cfg(feature = "c4-memory-import")]
    mod source_death_tests { include!("boot_generation_source_tests.rs"); }

    extern crate std;

    use super::*;
    use crate::{
        boot_generation_ledger::{
            boot_pm_handoff_digest, boot_root_input_digest, BootCapacityReservationReceipt,
            BootGenerationLedger, BootGenerationLedgerError, BootGenerationMaterialization,
            BootGenerationPhase, BootGenerationRollbackReceipt, BootGenerationUnhealthyReason,
            BootPmHandoffReceipt, BootRootMaterializationReceipt, BootRootReadyFailureReceipt,
            BootRootReadyReceipt, DeviceGatewayOperationAuthority, PreparedPublishedRootClosure,
        },
        boot_import_window::{
            BootImportWindowPageRequest, BootImportWindowPhase, BootImportWindowSealReceipt,
            BootImportWindowSealRequest,
        },
        boot_layout::{
            prepare_boot_root_layout, BootLayoutDomain, BootLayoutEntropyDecision,
            BootLayoutEntropyError, BootLayoutEntropySource, BootLayoutPolicy, BootRootLayoutPlan,
        },
        boot_machine_facets::BootMachineFacetAuthority,
        boot_materializer::{
            BootBackingRequest, BootContentRequest, BootImportWindowWriteRequest,
            BootMaterializerCommitOutcome, BootMaterializerError, BootMaterializerRetryStage,
            BootMemoryImportCommitRequest, BootMemoryImportGateway, BootMemoryImportPrepareOutcome,
            BootMemoryObjectSource, BootMonotonicError, BootMonotonicSource,
            BootPublishedRollbackOutcome, BootResidentGateway, BootResidentScrubOutcome,
            BootRootMaterializer, PreparedBootMemoryImport,
        },
        boot_memory_handoff::{BootMemoryHandoffAuthority, BootMemoryHandoffPhase},
        boot_private_handoff::{
            BootInventoryBoundReceipt, BootInventoryFailedReceipt, BootInventoryFrozenReceipt,
            BootPrivateBindExchange,
        },
        boot_runtime::{
            acknowledge_production_device_interrupt, arm_production_device_generation,
            begin_production_device_lifecycle_revoke, bind_production_device_dma,
            close_production_inventory_rollback, finish_production_device_lifecycle_revoke,
            freeze_production_inventory, map_production_device_mmio,
            project_production_mm_device_layout, publish_production_boot_root_ready,
            publish_production_device_interrupt, unmap_production_device_dma,
            ProductionBootGenerationState, ProductionResidentPageState,
        },
        boot_start::{
            abandon_post_mm_root, commit_ordinary_boot_root_d90, observe_committed_boot_mm_ready,
            prepare_ordinary_boot_root_exit_d90, prepare_ordinary_boot_root_ready_failed_d90,
            start_post_mm_root, terminate_boot_mm, terminate_boot_pm, terminate_boot_root,
            terminate_boot_root_ready_failed, BootRootStartError, BootStartScratch,
        },
        capability::{
            HandleTable, ObjectAccess, ObjectRef, BUFFER_BIND_DMA, BUFFER_READ, BUFFER_READ_WRITE,
            MAX_HANDLES_PER_PROCESS,
        },
        device::{
            DeviceAuthority, DmaDeviceQuiesceReceipt, DEVICE_BIND_DMA, DEVICE_CONTROL,
            DEVICE_MAP_MMIO, DEVICE_PAGE_SIZE,
        },
        device_gateway::{
            activate_boot_reserved_device, DeviceGatewaySession, DeviceGatewayTransport,
            DeviceGenerationOwnerSlot, DmaControlPageAccess,
        },
        endpoint::{EndpointArena, EndpointAuthority, PublicationPermitArena},
        fault::{
            AddressSpaceFaultPhase, BootResidentBackingReceipt, BootResidentContentPolicy,
            BootTransportBackingReceipt, BootTransportContentReceipt, FaultDispatchAuthority,
            ResidentCapabilityKey, ResidentContentReceipt, ResidentPageAuthority,
            ResidentScrubRequest, ResidentTeardownKey, ScrubbedResidentReceipt,
        },
        invocation::{InvocationArena, InvocationRequest},
        ipc_core::{InvokeStartRequest, IpcAuthority, ReceiveResult, ReplyRequest},
        lifecycle::{
            AddressSpaceClosureKind, AddressSpaceId, AddressSpacePhase, BootGenerationId,
            BoundExecutionContext, CallerIdentityAccess, CompletionRecord, ExitOperationId,
            InitialGrantDigest, LaunchOperationId, LifecycleEpoch, MappingObjectKind,
            NoopPublication, PackageInstanceId, PageShareMode, PermitIssuer, ProcessLifecycle,
            SealedCaller, StartCommitAuthority, StartFact, TerminationActor, TerminationCause,
            TerminationFact, UserId, WorkspaceId,
        },
        memory_control::{MemoryControlAuthority, MemoryControlPhase},
        objects::ObjectAuthority,
        reply::ReplyArena,
        wait::{
            CancelCause, ThreadKey, WaitCommit, WaitCore, WaitObjectAccess, WaitSpec, WaitStart,
        },
    };
    use security::{Deadline, GrantBounds, GrantCeiling, RevocationStamp, Rights};
    use shared::boot_bundle::{
        BootBundleSourceReleaseReceipt, BootBundleSourceRollbackReceipt, BootObjectKind,
        BOOT_BUNDLE_HEADER_BYTES, BOOT_BUNDLE_MAGIC, BOOT_BUNDLE_VERSION,
        BOOT_DEPENDENCY_RECORD_BYTES, BOOT_OBJECT_ALIGNMENT, BOOT_OBJECT_RECORD_BYTES,
        BOOT_PAYLOAD_ALIGNMENT, BOOT_ROOT_RECORD_BYTES, ROOT_FLAG_PM_GENESIS,
    };
    use shared::boot_kernel::{
        KernelBootstrapMappingKind, KernelExecutionClass, HIVEBASE_KERNEL_LOADER_POLICY_REVISION,
        KERNEL_BOOTSTRAP_ABI_REVISION, KERNEL_BOOTSTRAP_FLAGS, KERNEL_BOOTSTRAP_MAPPING_BYTES,
        KERNEL_BOOTSTRAP_PLACEMENT_GROUPS, KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES,
        KERNEL_BOOTSTRAP_PLAN_MAGIC, KERNEL_BOOTSTRAP_PLAN_VERSION, KERNEL_PAGE_BYTES,
        SCRIPTOS_KERNEL_IMAGE_ABI_REVISION,
    };
    use shared::boot_memory_import::BootMemoryImportStreamView;
    use shared::boot_policy::{
        BootServiceSetPolicyProfile, MachineBootRootProfile, MachineDevicePolicyProfile,
        MachineEndpointPolicyProfile, MachineFacetPolicyProfile, MachineHandlePublicationProfile,
        MachineInitialHandlePolicy,
    };

    use shared::boot_private_handoff::{
        boot_private_handoff_success_receipt_digest, BootInventoryBindingFacts,
        BootPrivateHandoffPage, BootPrivateHandoffParts, HandoffOperation, HandoffOwner,
        HandoffStatus, BOOT_PRIVATE_HANDOFF_PAGE_BYTES,
    };
    use shared::boot_root::{
        BOOT_EXECUTION_CONTEXT_BYTES, BOOT_EXECUTION_CONTEXT_FLAG_SYSTEM_ROOT,
        BOOT_EXECUTION_CONTEXT_MAGIC, BOOT_EXECUTION_CONTEXT_VERSION,
        INITIAL_HANDLE_PLAN_HEADER_BYTES, INITIAL_HANDLE_PLAN_MAGIC, INITIAL_HANDLE_PLAN_VERSION,
        INITIAL_HANDLE_RECORD_BYTES, NO_MAPPING_INDEX, NO_ROOT_INDEX, ROOT_IMAGE_FLAG_WIRED_ONLY,
        ROOT_IMAGE_MAPPING_BYTES, ROOT_IMAGE_PLAN_HEADER_BYTES, ROOT_IMAGE_PLAN_MAGIC,
        ROOT_IMAGE_PLAN_VERSION, ROOT_LOADER_POLICY_REVISION, ROOT_PAGE_BYTES,
        ROOT_STARTUP_ABI_REVISION,
    };
    use shared::device_gateway::{
        DeviceApertureId, DeviceClass, DeviceGatewayFunction, DeviceGatewayOperationId,
        DeviceGatewayStatus, DeviceInterruptClaimGrant, DeviceInterruptRouteId, DeviceLeaseId,
        DmaBackingControlBlock, DmaBackingPinId, DmaDeviceAddress, DmaDeviceBindingId,
        DmaDirection, DmaIsolation, PhysicalDeviceId, PhysicalDeviceResolution,
        WorkspaceResourceIdentity, DMA_CONTROL_PAGE_BYTES,
    };
    use shared::invocation_policy::{
        BulkTerminalDisposition, InvocationBudgetProfile, InvocationCallKind,
        InvocationPolicyDecisionProfile, InvocationPolicyRuleProfile,
    };
    use shared::kernel_abi::HandleType;
    use shared::kernel_abi::{
        AbsoluteDeadline, BulkBufferProfileKey, CapInvokeControl, CapInvokeRequest,
        DeviceDmaBindDescriptor, DeviceMmioMapDescriptor, DmaWindowProfileKey, ExecutionClass,
        InvokeMode, KernelStatus, MemoryControlAddressSpaceIdentity,
        MemoryControlDeviceLayoutPhase, MemoryControlProcessIdentity,
        MemoryControlPublishBulkBufferWindowRequest, MemoryControlPublishPinnedDmaWindowRequest,
        MmInitializationFailureStage, OperationId, RawHandle, TrapAbiClass,
        VirtualLayoutReservationId, BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
        BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID, DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT,
        DEVICE_OPERATION_BIND_DMA, DEVICE_OPERATION_MAP_MMIO, DEVICE_OPERATION_UNMAP_MMIO,
        DEVICE_READY_INTERRUPT_PENDING, DEVICE_READY_TERMINAL, ENDPOINT_RIGHT_INVOKE,
        ENDPOINT_RIGHT_RECEIVE, ENDPOINT_RIGHT_WAIT_RECEIVE, MEMORY_CONTROL_INTERFACE_ID,
        MEMORY_CONTROL_INTERFACE_REVISION, MEMORY_CONTROL_KNOWN_RIGHTS,
        MEMORY_CONTROL_OPERATION_PUBLISH_BULK_BUFFER_WINDOW,
        MEMORY_CONTROL_OPERATION_PUBLISH_PINNED_DMA_WINDOW, PROCESS_KNOWN_RIGHTS,
        PROCESS_SELF_INTERFACE_ID, PROCESS_SELF_INTERFACE_REVISION,
        START_PERMIT_READY_COMMIT_ELIGIBLE, START_PERMIT_READY_MASK, START_PERMIT_READY_TERMINAL,
    };
    use shared::memory_service::{
        MmDeviceLayoutSpec, MmSystemMemoryRequestId, MM_SYSTEM_MEMORY_INTERFACE_ID,
        MM_SYSTEM_MEMORY_INTERFACE_REVISION, MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
    };
    use shared::startup_abi::{
        STARTUP_ARG_RECORD_BYTES, STARTUP_DATA_FLAG_NO_ENVIRONMENT, STARTUP_DATA_HEADER_BYTES,
        STARTUP_DATA_MAGIC,
    };
    use std::boxed::Box;
    use std::cell::RefCell;
    use std::mem::{ManuallyDrop, MaybeUninit};
    use std::rc::Rc;
    use std::vec;
    use std::vec::Vec;

    #[cfg(feature = "formal-c3")]
    #[test]
    fn formal_signed_raw_image_passes_kernel_root_semantics() {
        let Some(path) = std::env::var_os("SCRIPTOS_FORMAL_C3_RAW_IMAGE") else {
            return;
        };
        let image = std::fs::read(path).unwrap();
        let manifest = super::formal_test_machine::manifest();
        manifest.validate().unwrap();
        let slot = manifest.slots()[0];
        let block_bytes = manifest.logical_block_bytes() as usize;
        let slot_start = slot.start_lba() as usize * block_bytes;
        let roster = shared::boot_slot::TrustedBootRoster::new(
            manifest.machine_policy_epoch(),
            manifest.trusted_keys(),
        )
        .unwrap();
        let header = shared::boot_slot::authenticate_boot_slot_header(
            &image[slot_start..slot_start + shared::boot_slot::BOOT_SLOT_HEADER_BLOCK_BYTES],
            slot.bytes(manifest.logical_block_bytes()).unwrap(),
            roster,
        )
        .unwrap();
        let begin = slot_start + header.bundle_offset as usize;
        let bundle = &image[begin..begin + header.bundle_bytes as usize];
        shared::boot_slot::verify_boot_slot_payload(header, bundle).unwrap();
        // Host-only receipt for an authenticated fixture. This does not create a live boot attempt.
        let receipt = BootBundleAuthenticityReceipt::new(
            1,
            header.physical_slot_generation,
            manifest.machine_policy_epoch(),
            header.generation_sequence,
            header.bundle_bytes,
            header.bundle_digest,
        )
        .unwrap();
        let authenticated = verify_authenticated_boot_bundle(bundle, receipt).unwrap();
        let policy = ManifestBootRootPolicy::new(
            manifest.machine_policy_epoch(),
            manifest
                .boot_service_set_policy()
                .expect("single-kernel test manifest"),
        )
        .unwrap();
        verify_boot_root_plans(authenticated, &policy).unwrap();
    }

    fn new_boot_start_scratch<const PUBLICATION_PERMITS: usize>(
    ) -> BootStartScratch<PUBLICATION_PERMITS> {
        let mut storage = MaybeUninit::uninit();
        BootStartScratch::<PUBLICATION_PERMITS>::init_in_place(&mut storage);
        // SAFETY: init_in_place writes every scratch field before returning.
        unsafe { storage.assume_init() }
    }

    fn align_up(value: usize, alignment: usize) -> usize {
        (value + alignment - 1) & !(alignment - 1)
    }

    fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    #[derive(Clone, Copy)]
    struct TestIntent {
        slot: u32,
        kind: BootHandleSourceKind,
        key: u64,
        source_root: u32,
        units: u32,
    }

    fn root_image_plan(image_object: u32, package_digest: [u8; 32]) -> Vec<u8> {
        root_image_plan_with_dma(image_object, package_digest, false)
    }

    fn root_image_plan_with_dma(
        image_object: u32,
        package_digest: [u8; 32],
        include_dma: bool,
    ) -> Vec<u8> {
        let mapping_count = if include_dma { 4 } else { 3 };
        let stack_index = if include_dma { 3 } else { 2 };
        let mut bytes =
            vec![0u8; ROOT_IMAGE_PLAN_HEADER_BYTES + mapping_count * ROOT_IMAGE_MAPPING_BYTES];
        bytes[0..8].copy_from_slice(&ROOT_IMAGE_PLAN_MAGIC);
        put_u16(&mut bytes, 8, ROOT_IMAGE_PLAN_VERSION);
        put_u16(&mut bytes, 10, ROOT_IMAGE_PLAN_HEADER_BYTES as u16);
        put_u32(&mut bytes, 12, ROOT_IMAGE_FLAG_WIRED_ONLY);
        put_u16(&mut bytes, 16, ROOT_IMAGE_MAPPING_BYTES as u16);
        put_u16(&mut bytes, 18, ExecutionClass::NativeRv64Integer as u16);
        put_u32(&mut bytes, 20, KERNEL_ABI_REVISION);
        put_u16(&mut bytes, 24, TrapAbiClass::ScriptOsNative as u16);
        put_u16(&mut bytes, 26, ROOT_STARTUP_ABI_REVISION);
        put_u32(&mut bytes, 28, ROOT_LOADER_POLICY_REVISION);
        put_u32(&mut bytes, 32, mapping_count as u32);
        put_u32(&mut bytes, 36, image_object);
        put_u32(&mut bytes, 40, 0);
        put_u32(&mut bytes, 44, stack_index as u32);
        put_u32(&mut bytes, 48, NO_MAPPING_INDEX);
        put_u32(&mut bytes, 52, mapping_count as u32);
        put_u64(&mut bytes, 56, 2);
        put_u64(&mut bytes, 64, 0x3ff0);
        bytes[80..112].copy_from_slice(&package_digest);
        put_u32(&mut bytes, 112, 1);
        put_u32(&mut bytes, 116, NO_MAPPING_INDEX);
        put_u32(&mut bytes, 124, STARTUP_DATA_HEADER_BYTES as u32);

        let code = ROOT_IMAGE_PLAN_HEADER_BYTES;
        put_u16(&mut bytes, code, 1);
        put_u16(&mut bytes, code + 2, 1 | 4);
        put_u64(&mut bytes, code + 16, 0x2000);
        put_u64(&mut bytes, code + 24, ROOT_PAGE_BYTES);
        put_u64(&mut bytes, code + 40, 0x2000);

        let startup = code + ROOT_IMAGE_MAPPING_BYTES;
        put_u16(&mut bytes, startup, 1);
        put_u16(&mut bytes, startup + 2, 1);
        put_u32(&mut bytes, startup + 4, 1);
        put_u64(&mut bytes, startup + 16, ROOT_PAGE_BYTES);
        put_u64(&mut bytes, startup + 24, ROOT_PAGE_BYTES);
        put_u64(&mut bytes, startup + 32, 0x2000);
        put_u64(&mut bytes, startup + 40, ROOT_PAGE_BYTES);

        let stack = if include_dma {
            let dma = startup + ROOT_IMAGE_MAPPING_BYTES;
            put_u16(&mut bytes, dma, RootImageMappingKind::ZeroedPrivate as u16);
            put_u16(&mut bytes, dma + 2, 1 | 2);
            put_u32(&mut bytes, dma + 4, 2);
            put_u64(&mut bytes, dma + 16, 2 * ROOT_PAGE_BYTES);
            put_u64(&mut bytes, dma + 24, ROOT_PAGE_BYTES);
            dma + ROOT_IMAGE_MAPPING_BYTES
        } else {
            startup + ROOT_IMAGE_MAPPING_BYTES
        };
        put_u16(&mut bytes, stack, 4);
        put_u16(&mut bytes, stack + 2, 1 | 2);
        put_u32(&mut bytes, stack + 4, stack_index as u32);
        put_u64(&mut bytes, stack + 8, ROOT_PAGE_BYTES);
        put_u64(&mut bytes, stack + 16, 0x4000);
        put_u64(&mut bytes, stack + 24, ROOT_PAGE_BYTES);
        put_u64(&mut bytes, stack + 48, ROOT_PAGE_BYTES);
        put_u64(&mut bytes, stack + 56, ROOT_PAGE_BYTES);
        bytes
    }

    fn entropy_root_image_plan(image_object: u32, package_digest: [u8; 32]) -> Vec<u8> {
        let mut bytes = root_image_plan_with_dma(image_object, package_digest, true);
        let secret = ROOT_IMAGE_PLAN_HEADER_BYTES + 2 * ROOT_IMAGE_MAPPING_BYTES;
        put_u16(
            &mut bytes,
            secret + 2,
            ((shared::memory_security::MemorySecurityClass::SystemSecret.raw() as u16) << 8) | 0b11,
        );
        put_u64(&mut bytes, secret + 16, ROOT_PAGE_BYTES);
        put_u64(&mut bytes, secret + 24, ROOT_PAGE_BYTES);
        put_u64(&mut bytes, secret + 32, 0);
        put_u64(&mut bytes, secret + 40, 0);
        put_u64(&mut bytes, secret + 48, 0);
        put_u64(&mut bytes, secret + 56, 0);
        bytes
    }

    fn raw_store_root_image_plan() -> Vec<u8> {
        let base = root_image_plan_with_dma(11, [0xB6; 32], true);
        let old_mapping_bytes = ROOT_IMAGE_MAPPING_BYTES;
        let mut bytes = base;
        bytes.resize(ROOT_IMAGE_PLAN_HEADER_BYTES + 7 * old_mapping_bytes, 0);
        put_u32(&mut bytes, 32, 7);
        put_u32(&mut bytes, 44, 6);
        put_u32(&mut bytes, 52, 7);
        let template = bytes[ROOT_IMAGE_PLAN_HEADER_BYTES + 2 * old_mapping_bytes
            ..ROOT_IMAGE_PLAN_HEADER_BYTES + 3 * old_mapping_bytes]
            .to_vec();
        let stack_template = bytes[ROOT_IMAGE_PLAN_HEADER_BYTES + 3 * old_mapping_bytes
            ..ROOT_IMAGE_PLAN_HEADER_BYTES + 4 * old_mapping_bytes]
            .to_vec();
        for index in 2..=5 {
            let offset = ROOT_IMAGE_PLAN_HEADER_BYTES + index * old_mapping_bytes;
            bytes[offset..offset + old_mapping_bytes].copy_from_slice(&template);
            put_u16(
                &mut bytes,
                offset,
                RootImageMappingKind::ZeroedPrivate as u16,
            );
            put_u16(
                &mut bytes,
                offset + 2,
                if index == 5 {
                    0b11
                } else {
                    ((shared::memory_security::MemorySecurityClass::SystemSecret.raw() as u16) << 8)
                        | 0b11
                },
            );
            put_u32(&mut bytes, offset + 4, index as u32);
            put_u64(&mut bytes, offset + 16, ROOT_PAGE_BYTES);
            put_u64(&mut bytes, offset + 24, ROOT_PAGE_BYTES);
            put_u64(&mut bytes, offset + 32, 0);
            put_u64(&mut bytes, offset + 40, 0);
            put_u64(&mut bytes, offset + 48, 0);
            put_u64(&mut bytes, offset + 56, 0);
        }
        let stack_offset = ROOT_IMAGE_PLAN_HEADER_BYTES + 6 * old_mapping_bytes;
        bytes[stack_offset..stack_offset + old_mapping_bytes].copy_from_slice(&stack_template);
        put_u32(&mut bytes, stack_offset + 4, 6);
        put_u16(
            &mut bytes,
            stack_offset + 2,
            ((shared::memory_security::MemorySecurityClass::SystemSecret.raw() as u16) << 8) | 0b11,
        );
        bytes
    }

    fn credential_root_image_plan() -> Vec<u8> {
        let mut bytes = raw_store_root_image_plan();
        // state 2, raw 3, Identity 4; mapping 5 is an ordinary read-only extra page.
        let mapping = |index| ROOT_IMAGE_PLAN_HEADER_BYTES + index * ROOT_IMAGE_MAPPING_BYTES;
        put_u64(
            &mut bytes,
            mapping(2) + 16,
            u64::from(shared::system_boot::CREDENTIAL_STATE_PAGE_COUNT) * ROOT_PAGE_BYTES,
        );
        put_u16(&mut bytes, mapping(4) + 2, 0b11);
        put_u16(&mut bytes, mapping(5) + 2, 0b01);
        bytes
    }

    fn root_image_bytes(fill: u8) -> Vec<u8> {
        let mut bytes = vec![fill; 3 * ROOT_PAGE_BYTES as usize];
        let startup = 2 * ROOT_PAGE_BYTES as usize;
        bytes[startup..].fill(0);
        bytes[startup..startup + 8].copy_from_slice(&STARTUP_DATA_MAGIC);
        put_u16(&mut bytes, startup + 8, ROOT_STARTUP_ABI_REVISION);
        put_u16(&mut bytes, startup + 10, STARTUP_DATA_HEADER_BYTES as u16);
        put_u32(&mut bytes, startup + 12, STARTUP_DATA_FLAG_NO_ENVIRONMENT);
        put_u32(&mut bytes, startup + 16, STARTUP_DATA_HEADER_BYTES as u32);
        put_u16(&mut bytes, startup + 24, STARTUP_ARG_RECORD_BYTES as u16);
        put_u32(&mut bytes, startup + 28, STARTUP_DATA_HEADER_BYTES as u32);
        put_u32(&mut bytes, startup + 32, STARTUP_DATA_HEADER_BYTES as u32);
        bytes[startup + 40..startup + 56].fill(fill);
        bytes
    }

    fn kernel_bootstrap_plan(image_object: u32) -> Vec<u8> {
        let mut bytes =
            vec![0u8; KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES + 4 * KERNEL_BOOTSTRAP_MAPPING_BYTES];
        bytes[0..8].copy_from_slice(&KERNEL_BOOTSTRAP_PLAN_MAGIC);
        put_u16(&mut bytes, 8, KERNEL_BOOTSTRAP_PLAN_VERSION);
        put_u16(&mut bytes, 10, KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES as u16);
        put_u32(&mut bytes, 12, KERNEL_BOOTSTRAP_FLAGS);
        put_u16(&mut bytes, 16, KERNEL_BOOTSTRAP_MAPPING_BYTES as u16);
        put_u16(
            &mut bytes,
            18,
            KernelExecutionClass::NativeRv64Integer as u16,
        );
        put_u32(&mut bytes, 20, SCRIPTOS_KERNEL_IMAGE_ABI_REVISION);
        put_u32(&mut bytes, 24, KERNEL_BOOTSTRAP_ABI_REVISION);
        put_u32(&mut bytes, 28, HIVEBASE_KERNEL_LOADER_POLICY_REVISION);
        put_u32(&mut bytes, 32, 4);
        put_u32(&mut bytes, 36, image_object);
        put_u32(&mut bytes, 40, 0);
        put_u32(&mut bytes, 44, 2);
        put_u32(&mut bytes, 48, 3);
        put_u32(&mut bytes, 52, KERNEL_BOOTSTRAP_PLACEMENT_GROUPS);
        put_u64(&mut bytes, 56, 0x100);
        put_u64(&mut bytes, 64, KERNEL_PAGE_BYTES);
        bytes[80..112].fill(0xE1);

        let code = KERNEL_BOOTSTRAP_PLAN_HEADER_BYTES;
        put_u16(
            &mut bytes,
            code,
            KernelBootstrapMappingKind::SealedImage as u16,
        );
        put_u16(&mut bytes, code + 2, 1 | 4);
        put_u64(&mut bytes, code + 16, KERNEL_PAGE_BYTES);
        put_u64(&mut bytes, code + 24, KERNEL_PAGE_BYTES);
        put_u64(&mut bytes, code + 40, KERNEL_PAGE_BYTES);

        let zero = code + KERNEL_BOOTSTRAP_MAPPING_BYTES;
        put_u16(
            &mut bytes,
            zero,
            KernelBootstrapMappingKind::ZeroedPrivate as u16,
        );
        put_u16(&mut bytes, zero + 2, 1 | 2);
        put_u64(&mut bytes, zero + 8, KERNEL_PAGE_BYTES);
        put_u64(&mut bytes, zero + 16, KERNEL_PAGE_BYTES);
        put_u64(&mut bytes, zero + 24, KERNEL_PAGE_BYTES);

        let stack = zero + KERNEL_BOOTSTRAP_MAPPING_BYTES;
        put_u16(
            &mut bytes,
            stack,
            KernelBootstrapMappingKind::BootstrapStack as u16,
        );
        put_u16(&mut bytes, stack + 2, 1 | 2);
        put_u32(&mut bytes, stack + 4, 1);
        put_u64(&mut bytes, stack + 8, KERNEL_PAGE_BYTES);
        put_u64(&mut bytes, stack + 16, KERNEL_PAGE_BYTES);
        put_u64(&mut bytes, stack + 24, KERNEL_PAGE_BYTES);
        put_u64(&mut bytes, stack + 48, KERNEL_PAGE_BYTES);
        put_u64(&mut bytes, stack + 56, KERNEL_PAGE_BYTES);

        let tables = stack + KERNEL_BOOTSTRAP_MAPPING_BYTES;
        put_u16(
            &mut bytes,
            tables,
            KernelBootstrapMappingKind::BootstrapPageTables as u16,
        );
        put_u16(&mut bytes, tables + 2, 1 | 2);
        put_u32(&mut bytes, tables + 4, 2);
        put_u64(&mut bytes, tables + 16, 2 * KERNEL_PAGE_BYTES);
        put_u64(&mut bytes, tables + 24, KERNEL_PAGE_BYTES);
        bytes
    }

    fn execution_context(root_role_id: u64, package_digest: [u8; 32]) -> Vec<u8> {
        let mut bytes = vec![0u8; BOOT_EXECUTION_CONTEXT_BYTES];
        bytes[0..8].copy_from_slice(&BOOT_EXECUTION_CONTEXT_MAGIC);
        put_u16(&mut bytes, 8, BOOT_EXECUTION_CONTEXT_VERSION);
        put_u16(&mut bytes, 10, BOOT_EXECUTION_CONTEXT_BYTES as u16);
        put_u32(&mut bytes, 12, BOOT_EXECUTION_CONTEXT_FLAG_SYSTEM_ROOT);
        put_u64(&mut bytes, 16, root_role_id);
        put_u64(&mut bytes, 24, 7);
        put_u32(&mut bytes, 32, 1);
        put_u32(&mut bytes, 36, 1);
        put_u32(&mut bytes, 40, 1);
        bytes[48..80].copy_from_slice(&package_digest);
        bytes
    }

    const LAYOUT_ENDPOINT_KEY: u64 = 0x534f_534d_444c_5201;
    const ENTROPY_ENDPOINT_KEY: u64 = 0x534f_5345_4e54_5352;

    fn handle_plan(intents: &[TestIntent]) -> Vec<u8> {
        let mut bytes = vec![
            0u8;
            INITIAL_HANDLE_PLAN_HEADER_BYTES
                + intents.len() * INITIAL_HANDLE_RECORD_BYTES
        ];
        bytes[0..8].copy_from_slice(&INITIAL_HANDLE_PLAN_MAGIC);
        put_u16(&mut bytes, 8, INITIAL_HANDLE_PLAN_VERSION);
        put_u16(&mut bytes, 10, INITIAL_HANDLE_PLAN_HEADER_BYTES as u16);
        put_u16(&mut bytes, 16, INITIAL_HANDLE_RECORD_BYTES as u16);
        put_u32(&mut bytes, 20, intents.len() as u32);
        put_u32(&mut bytes, 24, 1);
        for (index, intent) in intents.iter().enumerate() {
            let record = INITIAL_HANDLE_PLAN_HEADER_BYTES + index * INITIAL_HANDLE_RECORD_BYTES;
            put_u32(&mut bytes, record, intent.slot);
            put_u16(&mut bytes, record + 4, intent.kind as u16);
            put_u64(&mut bytes, record + 8, intent.key);
            put_u32(&mut bytes, record + 16, intent.source_root);
            if !matches!(
                intent.kind,
                BootHandleSourceKind::RootStartPermit | BootHandleSourceKind::BootMemoryHandoff
            ) {
                put_u32(&mut bytes, record + 20, 1);
                put_u64(&mut bytes, record + 24, 1);
                put_u64(&mut bytes, record + 32, 8);
                put_u64(&mut bytes, record + 48, 1);
            }
            if intent.kind == BootHandleSourceKind::BootMonotonicClock {
                put_u64(
                    &mut bytes,
                    record + 48,
                    BOOT_MONOTONIC_CLOCK_INTERFACE_ID[0],
                );
                put_u64(
                    &mut bytes,
                    record + 56,
                    BOOT_MONOTONIC_CLOCK_INTERFACE_ID[1],
                );
            }
            if intent.kind == BootHandleSourceKind::ProcessSelf {
                put_u32(&mut bytes, record + 20, PROCESS_SELF_INTERFACE_REVISION);
                put_u64(&mut bytes, record + 24, PROCESS_KNOWN_RIGHTS);
                put_u64(&mut bytes, record + 48, PROCESS_SELF_INTERFACE_ID[0]);
                put_u64(&mut bytes, record + 56, PROCESS_SELF_INTERFACE_ID[1]);
            }
            if intent.kind == BootHandleSourceKind::SystemLaunchIssuer {
                put_u32(&mut bytes, record + 20, 0);
                put_u64(&mut bytes, record + 24, shared::kernel_abi::LAUNCH_AUTHORITY_RIGHT_NARROW_SYSTEM);
                put_u64(&mut bytes, record + 32, 1);
                put_u64(&mut bytes, record + 48, 0);
            }
            if intent.kind == BootHandleSourceKind::Device {
                put_u32(
                    &mut bytes,
                    record + 20,
                    shared::device_gateway::DEVICE_INTERFACE_REVISION,
                );
                put_u64(
                    &mut bytes,
                    record + 24,
                    shared::device_gateway::DEVICE_RIGHT_MAP_MMIO
                        | shared::device_gateway::DEVICE_RIGHT_BIND_DMA
                        | shared::device_gateway::DEVICE_RIGHT_CONTROL,
                );
                put_u64(
                    &mut bytes,
                    record + 48,
                    shared::device_gateway::DEVICE_INTERFACE_ID[0],
                );
                put_u64(
                    &mut bytes,
                    record + 56,
                    shared::device_gateway::DEVICE_INTERFACE_ID[1],
                );
            }
            if intent.kind == BootHandleSourceKind::MemoryControl {
                put_u32(&mut bytes, record + 20, MEMORY_CONTROL_INTERFACE_REVISION);
                put_u64(&mut bytes, record + 24, MEMORY_CONTROL_KNOWN_RIGHTS);
                put_u64(&mut bytes, record + 48, MEMORY_CONTROL_INTERFACE_ID[0]);
                put_u64(&mut bytes, record + 56, MEMORY_CONTROL_INTERFACE_ID[1]);
            }
            if matches!(
                intent.kind,
                BootHandleSourceKind::EndpointProvider | BootHandleSourceKind::EndpointClient
            ) && intent.key == LAYOUT_ENDPOINT_KEY
            {
                put_u32(&mut bytes, record + 20, MM_SYSTEM_MEMORY_INTERFACE_REVISION);
                put_u64(
                    &mut bytes,
                    record + 24,
                    if intent.kind == BootHandleSourceKind::EndpointProvider {
                        ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE
                    } else {
                        ENDPOINT_RIGHT_INVOKE
                    },
                );
                put_u64(&mut bytes, record + 48, MM_SYSTEM_MEMORY_INTERFACE_ID[0]);
                put_u64(&mut bytes, record + 56, MM_SYSTEM_MEMORY_INTERFACE_ID[1]);
            }
            if matches!(
                intent.kind,
                BootHandleSourceKind::EndpointProvider | BootHandleSourceKind::EndpointClient
            ) && intent.key == ENTROPY_ENDPOINT_KEY
            {
                put_u32(&mut bytes, record + 20, ENTROPY_SOURCE_INTERFACE_REVISION);
                put_u64(
                    &mut bytes,
                    record + 24,
                    if intent.kind == BootHandleSourceKind::EndpointProvider {
                        ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE
                    } else {
                        ENDPOINT_RIGHT_INVOKE
                    },
                );
                put_u64(&mut bytes, record + 48, ENTROPY_SOURCE_INTERFACE_ID[0]);
                put_u64(&mut bytes, record + 56, ENTROPY_SOURCE_INTERFACE_ID[1]);
            }
            put_u32(&mut bytes, record + 44, intent.units);
        }
        bytes
    }

    fn semantic_bundle(
        dependency: bool,
        include_permit: bool,
        child_context_role: u64,
        child_context_digest: [u8; 32],
    ) -> Vec<u8> {
        semantic_bundle_with_handoffs(
            dependency,
            include_permit,
            child_context_role,
            child_context_digest,
            false,
            true,
            false,
            true,
        )
    }

    fn semantic_bundle_with_handoffs(
        dependency: bool,
        include_permit: bool,
        child_context_role: u64,
        child_context_digest: [u8; 32],
        pm_handoff: bool,
        child_handoff: bool,
        pm_memory_control: bool,
        child_memory_control: bool,
    ) -> Vec<u8> {
        semantic_bundle_with_issuer(dependency, include_permit, child_context_role, child_context_digest,
            pm_handoff, child_handoff, pm_memory_control, child_memory_control, false)
    }

    fn semantic_bundle_with_issuer(
        dependency: bool, include_permit: bool, child_context_role: u64, child_context_digest: [u8; 32],
        pm_handoff: bool, child_handoff: bool, pm_memory_control: bool, child_memory_control: bool,
        system_issuer: bool,
    ) -> Vec<u8> {
        let package_digest = [0xA5; 32];
        let mut pm_intents = vec![TestIntent {
            slot: 0,
            kind: BootHandleSourceKind::ProcessSelf,
            key: 0,
            source_root: NO_ROOT_INDEX,
            units: 0,
        }];
        if include_permit {
            pm_intents.push(TestIntent {
                slot: 1,
                kind: BootHandleSourceKind::RootStartPermit,
                key: 0,
                source_root: 1,
                units: 0,
            });
        }
        pm_intents.push(TestIntent {
            slot: 2,
            kind: BootHandleSourceKind::EndpointProvider,
            key: 99,
            source_root: 0,
            units: 4,
        });
        pm_intents.push(TestIntent {
            slot: 3,
            kind: BootHandleSourceKind::HiveBaseGateway,
            key: 0x4842,
            source_root: NO_ROOT_INDEX,
            units: 0,
        });
        pm_intents.push(TestIntent {
            slot: 4,
            kind: BootHandleSourceKind::BootMonotonicClock,
            key: 0,
            source_root: NO_ROOT_INDEX,
            units: 0,
        });
        if pm_handoff {
            pm_intents.push(TestIntent {
                slot: 5,
                kind: BootHandleSourceKind::BootMemoryHandoff,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            });
        }
        if pm_memory_control {
            pm_intents.push(TestIntent {
                slot: 6,
                kind: BootHandleSourceKind::MemoryControl,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            });
        }
        let mut child_intents = vec![
            TestIntent {
                slot: 0,
                kind: BootHandleSourceKind::ProcessSelf,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            },
            TestIntent {
                slot: 1,
                kind: BootHandleSourceKind::EndpointClient,
                key: 99,
                source_root: 0,
                units: 4,
            },
        ];
        if child_handoff {
            child_intents.push(TestIntent {
                slot: 2,
                kind: BootHandleSourceKind::BootMemoryHandoff,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            });
        }
        if child_memory_control {
            child_intents.push(TestIntent {
                slot: 3,
                kind: BootHandleSourceKind::MemoryControl,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            });
        }
        if system_issuer {
            child_intents.push(TestIntent { slot: 4, kind: BootHandleSourceKind::SystemLaunchIssuer,
                key: 0, source_root: NO_ROOT_INDEX, units: 0 });
        }
        let objects = [
            root_image_plan(3, package_digest),
            execution_context(0x10, package_digest),
            handle_plan(&pm_intents),
            root_image_bytes(0xCC),
            root_image_plan(7, package_digest),
            execution_context(child_context_role, child_context_digest),
            handle_plan(&child_intents),
            root_image_bytes(0xDD),
            kernel_bootstrap_plan(9),
            vec![0xEE; KERNEL_PAGE_BYTES as usize],
        ];
        let kinds = [
            BootObjectKind::RootImagePlan,
            BootObjectKind::ExecutionContext,
            BootObjectKind::InitialHandlePlan,
            BootObjectKind::RootImageBytes,
            BootObjectKind::RootImagePlan,
            BootObjectKind::ExecutionContext,
            BootObjectKind::InitialHandlePlan,
            BootObjectKind::RootImageBytes,
            BootObjectKind::KernelBootstrapPlan,
            BootObjectKind::KernelImageBytes,
        ];
        let root_count = 2usize;
        let dependency_count = usize::from(dependency);
        let roots_offset = BOOT_BUNDLE_HEADER_BYTES;
        let dependencies_offset = roots_offset + root_count * BOOT_ROOT_RECORD_BYTES;
        let objects_offset = dependencies_offset + dependency_count * BOOT_DEPENDENCY_RECORD_BYTES;
        let payload_offset = align_up(
            objects_offset + objects.len() * BOOT_OBJECT_RECORD_BYTES,
            BOOT_PAYLOAD_ALIGNMENT,
        );
        let mut bytes = vec![0u8; payload_offset];
        let mut next_object = payload_offset;
        for (index, payload) in objects.iter().enumerate() {
            next_object = align_up(next_object, BOOT_OBJECT_ALIGNMENT);
            bytes.resize(next_object, 0);
            let record = objects_offset + index * BOOT_OBJECT_RECORD_BYTES;
            put_u16(&mut bytes, record, kinds[index].raw());
            put_u64(&mut bytes, record + 8, next_object as u64);
            put_u64(&mut bytes, record + 16, payload.len() as u64);
            bytes[record + 24..record + 56].copy_from_slice(&object_digest(kinds[index], payload));
            bytes.extend_from_slice(payload);
            next_object += payload.len();
        }
        bytes.resize(align_up(bytes.len(), BOOT_OBJECT_ALIGNMENT), 0);

        bytes[0..8].copy_from_slice(&BOOT_BUNDLE_MAGIC);
        put_u16(&mut bytes, 8, BOOT_BUNDLE_VERSION);
        put_u16(&mut bytes, 10, BOOT_BUNDLE_HEADER_BYTES as u16);
        let bundle_len = bytes.len() as u64;
        put_u64(&mut bytes, 16, bundle_len);
        put_u64(&mut bytes, 24, 9);
        put_u32(&mut bytes, 32, root_count as u32);
        put_u32(&mut bytes, 36, dependency_count as u32);
        put_u32(&mut bytes, 40, objects.len() as u32);
        put_u64(&mut bytes, 48, roots_offset as u64);
        put_u64(&mut bytes, 56, dependencies_offset as u64);
        put_u64(&mut bytes, 64, objects_offset as u64);
        put_u64(&mut bytes, 72, payload_offset as u64);
        put_u64(&mut bytes, 80, bundle_len - payload_offset as u64);

        put_u64(&mut bytes, roots_offset, 0x10);
        put_u32(&mut bytes, roots_offset + 8, ROOT_FLAG_PM_GENESIS);
        put_u32(&mut bytes, roots_offset + 12, KERNEL_ABI_REVISION);
        put_u32(&mut bytes, roots_offset + 16, 0);
        put_u32(&mut bytes, roots_offset + 20, 1);
        put_u32(&mut bytes, roots_offset + 24, 2);

        let child = roots_offset + BOOT_ROOT_RECORD_BYTES;
        put_u64(&mut bytes, child, 0x11);
        put_u32(&mut bytes, child + 12, KERNEL_ABI_REVISION);
        put_u32(&mut bytes, child + 16, 4);
        put_u32(&mut bytes, child + 20, 5);
        put_u32(&mut bytes, child + 24, 6);
        put_u32(&mut bytes, child + 32, dependency_count as u32);
        if dependency {
            put_u32(&mut bytes, dependencies_offset, 0);
        }
        bytes
    }

    fn semantic_three_root_bundle() -> Vec<u8> {
        semantic_three_root_bundle_with_device(false)
    }

    fn semantic_three_root_device_bundle() -> Vec<u8> {
        semantic_three_root_bundle_with_device(true)
    }

    fn semantic_three_root_bundle_with_device(include_device: bool) -> Vec<u8> {
        semantic_three_root_bundle_with_options(include_device, false, false, false)
    }

    fn semantic_three_root_layout_device_bundle() -> Vec<u8> {
        semantic_three_root_bundle_with_options(true, true, false, false)
    }

    fn semantic_three_root_dma_bundle() -> Vec<u8> {
        semantic_three_root_bundle_with_options(true, true, true, false)
    }

    fn semantic_three_root_bulk_bundle() -> Vec<u8> {
        semantic_three_root_bundle_with_options(true, true, true, true)
    }

    fn semantic_three_root_bundle_with_options(
        include_device: bool,
        include_layout: bool,
        include_dma_mapping: bool,
        include_bulk_client: bool,
    ) -> Vec<u8> {
        semantic_three_root_bundle_with_options_and_dependency(
            include_device,
            include_layout,
            include_dma_mapping,
            include_bulk_client,
            true,
        )
    }

    fn semantic_three_root_bundle_without_service_dependency() -> Vec<u8> {
        semantic_three_root_bundle_with_options_and_dependency(false, false, false, false, false)
    }

    fn semantic_three_root_bundle_with_options_and_dependency(
        include_device: bool,
        include_layout: bool,
        include_dma_mapping: bool,
        include_bulk_client: bool,
        service_dependency: bool,
    ) -> Vec<u8> {
        semantic_three_root_bundle_with_source_selector(include_device, include_layout,
            include_dma_mapping, include_bulk_client, service_dependency, false)
    }

    fn semantic_three_root_bundle_with_source_selector(
        include_device: bool,
        include_layout: bool,
        include_dma_mapping: bool,
        include_bulk_client: bool,
        service_dependency: bool,
        source_control_selector: bool,
    ) -> Vec<u8> {
        let package_digest = [0xA5; 32];
        let pm_intents = [
            TestIntent {
                slot: 0,
                kind: BootHandleSourceKind::ProcessSelf,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            },
            TestIntent {
                slot: 1,
                kind: BootHandleSourceKind::RootStartPermit,
                key: 0,
                source_root: 1,
                units: 0,
            },
            TestIntent {
                slot: 2,
                kind: BootHandleSourceKind::RootStartPermit,
                key: 0,
                source_root: 2,
                units: 0,
            },
            TestIntent {
                slot: 3,
                kind: BootHandleSourceKind::EndpointProvider,
                key: 99,
                source_root: 0,
                units: 4,
            },
            TestIntent {
                slot: 4,
                kind: BootHandleSourceKind::HiveBaseGateway,
                key: 0x4842,
                source_root: NO_ROOT_INDEX,
                units: 0,
            },
            TestIntent {
                slot: 5,
                kind: BootHandleSourceKind::BootMonotonicClock,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            },
        ];
        let mut mm_intents = vec![
            TestIntent {
                slot: 0,
                kind: BootHandleSourceKind::ProcessSelf,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            },
            TestIntent {
                slot: 1,
                kind: BootHandleSourceKind::EndpointClient,
                key: 99,
                source_root: 0,
                units: 4,
            },
            TestIntent {
                slot: 2,
                kind: BootHandleSourceKind::BootMemoryHandoff,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            },
            TestIntent {
                slot: 3,
                kind: BootHandleSourceKind::MemoryControl,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            },
        ];
        // Only the finite Source result fixture uses the production control selector. The
        // original bundle/materialization creates both grants at these slots; no live table
        // is rewritten. This does not claim a complete M1 MM table or Package caller policy.
        if source_control_selector {
            mm_intents[2].kind = BootHandleSourceKind::MemoryControl;
            mm_intents[3].kind = BootHandleSourceKind::BootMemoryHandoff;
            assert_eq!(mm_intents[2].slot, shared::system_boot::MM_MEMORY_CONTROL_SLOT);
        }
        if include_layout {
            mm_intents.push(TestIntent {
                slot: 4,
                kind: BootHandleSourceKind::EndpointProvider,
                key: LAYOUT_ENDPOINT_KEY,
                source_root: 1,
                units: 4,
            });
        }
        let mut service_intents = vec![
            TestIntent {
                slot: 0,
                kind: BootHandleSourceKind::ProcessSelf,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            },
            TestIntent {
                slot: 1,
                kind: BootHandleSourceKind::EndpointProvider,
                key: 100,
                source_root: 2,
                units: 4,
            },
            TestIntent {
                slot: 2,
                kind: BootHandleSourceKind::BootMonotonicClock,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            },
        ];
        if include_device {
            service_intents.push(TestIntent {
                slot: 3,
                kind: BootHandleSourceKind::Device,
                key: 0xD3,
                source_root: NO_ROOT_INDEX,
                units: 0,
            });
        }
        if include_layout {
            service_intents.push(TestIntent {
                slot: if include_device { 4 } else { 3 },
                kind: BootHandleSourceKind::EndpointClient,
                key: LAYOUT_ENDPOINT_KEY,
                source_root: 1,
                units: 4,
            });
        }
        if include_bulk_client {
            service_intents.push(TestIntent {
                slot: 5,
                kind: BootHandleSourceKind::EndpointClient,
                key: 99,
                source_root: 0,
                units: 4,
            });
        }
        let objects = [
            root_image_plan(3, package_digest),
            execution_context(0x10, package_digest),
            handle_plan(&pm_intents),
            root_image_bytes(0xCC),
            root_image_plan(7, package_digest),
            execution_context(0x11, package_digest),
            handle_plan(&mm_intents),
            root_image_bytes(0xDD),
            root_image_plan_with_dma(11, package_digest, include_dma_mapping),
            execution_context(0x12, package_digest),
            handle_plan(&service_intents),
            root_image_bytes(0xAB),
            kernel_bootstrap_plan(13),
            vec![0xEE; KERNEL_PAGE_BYTES as usize],
        ];
        let kinds = [
            BootObjectKind::RootImagePlan,
            BootObjectKind::ExecutionContext,
            BootObjectKind::InitialHandlePlan,
            BootObjectKind::RootImageBytes,
            BootObjectKind::RootImagePlan,
            BootObjectKind::ExecutionContext,
            BootObjectKind::InitialHandlePlan,
            BootObjectKind::RootImageBytes,
            BootObjectKind::RootImagePlan,
            BootObjectKind::ExecutionContext,
            BootObjectKind::InitialHandlePlan,
            BootObjectKind::RootImageBytes,
            BootObjectKind::KernelBootstrapPlan,
            BootObjectKind::KernelImageBytes,
        ];
        let root_count = 3usize;
        let dependency_count = if service_dependency { 2 } else { 1 };
        let roots_offset = BOOT_BUNDLE_HEADER_BYTES;
        let dependencies_offset = roots_offset + root_count * BOOT_ROOT_RECORD_BYTES;
        let objects_offset = dependencies_offset + dependency_count * BOOT_DEPENDENCY_RECORD_BYTES;
        let payload_offset = align_up(
            objects_offset + objects.len() * BOOT_OBJECT_RECORD_BYTES,
            BOOT_PAYLOAD_ALIGNMENT,
        );
        let mut bytes = vec![0u8; payload_offset];
        let mut next_object = payload_offset;
        for (index, payload) in objects.iter().enumerate() {
            next_object = align_up(next_object, BOOT_OBJECT_ALIGNMENT);
            bytes.resize(next_object, 0);
            let record = objects_offset + index * BOOT_OBJECT_RECORD_BYTES;
            put_u16(&mut bytes, record, kinds[index].raw());
            put_u64(&mut bytes, record + 8, next_object as u64);
            put_u64(&mut bytes, record + 16, payload.len() as u64);
            bytes[record + 24..record + 56].copy_from_slice(&object_digest(kinds[index], payload));
            bytes.extend_from_slice(payload);
            next_object += payload.len();
        }
        bytes.resize(align_up(bytes.len(), BOOT_OBJECT_ALIGNMENT), 0);

        bytes[0..8].copy_from_slice(&BOOT_BUNDLE_MAGIC);
        put_u16(&mut bytes, 8, BOOT_BUNDLE_VERSION);
        put_u16(&mut bytes, 10, BOOT_BUNDLE_HEADER_BYTES as u16);
        let bundle_len = bytes.len() as u64;
        put_u64(&mut bytes, 16, bundle_len);
        put_u64(&mut bytes, 24, 9);
        put_u32(&mut bytes, 32, root_count as u32);
        put_u32(&mut bytes, 36, dependency_count as u32);
        put_u32(&mut bytes, 40, objects.len() as u32);
        put_u64(&mut bytes, 48, roots_offset as u64);
        put_u64(&mut bytes, 56, dependencies_offset as u64);
        put_u64(&mut bytes, 64, objects_offset as u64);
        put_u64(&mut bytes, 72, payload_offset as u64);
        put_u64(&mut bytes, 80, bundle_len - payload_offset as u64);

        let root_specs = [
            (0x10, ROOT_FLAG_PM_GENESIS, 0u32, 0u32),
            (0x11, 0u32, 4u32, 1u32),
            (0x12, 0u32, 8u32, 2u32),
        ];
        for (root_index, (role, flags, first_object, dependency_prefix)) in
            root_specs.into_iter().enumerate()
        {
            let root = roots_offset + root_index * BOOT_ROOT_RECORD_BYTES;
            put_u64(&mut bytes, root, role);
            put_u32(&mut bytes, root + 8, flags);
            put_u32(&mut bytes, root + 12, KERNEL_ABI_REVISION);
            put_u32(&mut bytes, root + 16, first_object);
            put_u32(&mut bytes, root + 20, first_object + 1);
            put_u32(&mut bytes, root + 24, first_object + 2);
            if root_index != 0 {
                put_u32(&mut bytes, root + 28, dependency_prefix - 1);
                put_u32(
                    &mut bytes,
                    root + 32,
                    u32::from(root_index != 2 || service_dependency),
                );
            }
        }
        put_u32(&mut bytes, dependencies_offset, 0);
        if service_dependency {
            put_u32(
                &mut bytes,
                dependencies_offset + BOOT_DEPENDENCY_RECORD_BYTES,
                1,
            );
        }
        bytes
    }

    #[derive(Clone, Copy)]
    struct TestBootRootPolicy {
        #[cfg(feature = "c4-memory-import")]
        memory_policy: Option<BootMemoryImportPolicy>,
        #[cfg(feature = "c4-memory-import")]
        memory_limits: Option<MemoryPageLimits>,
        root_set: bool,
        foundation_roots: Option<u16>,
        image: bool,
        context: bool,
        handle: bool,
        endpoint_profile: Option<BootEndpointPolicyProfile>,
        machine_facet_profile: Option<BootMachineFacetPolicyProfile>,
        system_issuer: Option<([u8; 32], MachineSystemLaunchIssuerProfile)>,
        memory_handoff: bool,
        launch_timeout_ticks: Option<u64>,
        initial_handle_deadline_window_ticks: Option<u64>,
    }

    impl BootRootPolicy for TestBootRootPolicy {
        fn system_issuer_profile(&self, request: BootInitialHandleGrantRequest) -> Option<MachineSystemLaunchIssuerProfile> {
            let (digest, profile) = self.system_issuer?;
            (request.root_index == 1 && request.handle_index == 4
                && request.initial_handle_plan_digest == digest
                && request.intent.source_kind == BootHandleSourceKind::SystemLaunchIssuer).then_some(profile)
        }
        fn foundation_root_mask(&self, root_count: u32) -> Option<u16> {
            (root_count == 2).then_some(self.foundation_roots).flatten()
        }

        #[cfg(feature = "c4-memory-import")]
        fn runtime_memory_policy(&self) -> Option<BootMemoryImportPolicy> {
            self.memory_policy
        }

        #[cfg(feature = "c4-memory-import")]
        fn runtime_memory_limits(
            &self,
            root_index: u32,
            root_role_id: u64,
        ) -> Option<MemoryPageLimits> {
            (root_index < 2 && root_role_id == 0x10 + u64::from(root_index))
                .then_some(self.memory_limits)
                .flatten()
        }

        fn allows_root_set(&self, bundle: BootBundleView<'_>) -> bool {
            self.root_set && bundle.header().root_count == 2
        }

        fn allows_image_plan(
            &self,
            root_index: u32,
            _root_role_id: u64,
            plan: RootImagePlanHeader,
            startup: StartupDataHeader,
        ) -> bool {
            let expected_entry_contract = match root_index {
                0 => EntryContractId::new([0xCC; 16]).unwrap(),
                1 => EntryContractId::new([0xDD; 16]).unwrap(),
                _ => return false,
            };
            self.image
                && plan.startup_abi_revision == ROOT_STARTUP_ABI_REVISION
                && plan.loader_policy_revision == ROOT_LOADER_POLICY_REVISION
                && startup.entry_contract == expected_entry_contract
        }

        fn allows_execution_context(
            &self,
            _root_index: u32,
            _root_role_id: u64,
            context: BootExecutionContextPlan,
        ) -> bool {
            self.context
                && context.system_workspace_id == 7
                && context.workspace_generation == 1
                && context.identity_policy_revision == 1
                && context.charge_policy_revision == 1
        }

        fn ready_contract_digest(&self, root_index: u32, _root_role_id: u64) -> Option<[u8; 32]> {
            Some(if root_index == 1 {
                [0x73; 32]
            } else {
                [0xA6; 32]
            })
        }

        fn allows_handle_plan(
            &self,
            _root_index: u32,
            _root_role_id: u64,
            plan: InitialHandlePlanView<'_>,
        ) -> bool {
            self.handle && plan.header().grant_policy_revision == 1
        }

        fn initial_handle_deadline_window_ticks(
            &self,
            request: BootInitialHandleGrantRequest,
        ) -> Option<u64> {
            (request.trust_policy_epoch == 3
                && request.root_role.raw() != 0
                && request.grant_policy_revision == 1)
                .then_some(self.initial_handle_deadline_window_ticks)
                .flatten()
        }

        fn endpoint_profile(
            &self,
            request: BootInitialHandleGrantRequest,
        ) -> Option<BootEndpointPolicyProfile> {
            (request.intent.source_kind == BootHandleSourceKind::EndpointProvider)
                .then_some(self.endpoint_profile)
                .flatten()
        }

        fn machine_facet_profile(
            &self,
            request: BootInitialHandleGrantRequest,
        ) -> Option<BootMachineFacetPolicyProfile> {
            match request.intent.source_kind {
                BootHandleSourceKind::HiveBaseGateway => self.machine_facet_profile,
                BootHandleSourceKind::BootMonotonicClock => {
                    self.machine_facet_profile.map(|_| TEST_CLOCK_PROFILE)
                }
                _ => None,
            }
        }

        fn device_profile(
            &self,
            _request: BootInitialHandleGrantRequest,
        ) -> Option<BootDevicePolicyProfile> {
            None
        }

        fn driver_dma_windows(
            &self,
            _root_index: u32,
            _root_role_id: u64,
        ) -> &[MachineDriverDmaWindowProfile] {
            &[]
        }

        fn bulk_buffer_windows(
            &self,
            _root_index: u32,
            _root_role_id: u64,
        ) -> &[MachineBulkBufferWindowProfile] {
            &[]
        }

        fn launch_timeout_ticks(&self, _root_index: u32, _root_role_id: u64) -> Option<u64> {
            self.launch_timeout_ticks
        }

        fn layout_window(&self, _root_index: u32, _root_role_id: u64) -> Option<(u64, u64, u64)> {
            Some((0x0000_4000_0000, 0x0000_8000_0000, 0x100))
        }

        fn allows_memory_handoff_root(&self, root_index: u32, root_role_id: u64) -> bool {
            self.memory_handoff && root_index == 1 && root_role_id == 0x11
        }
    }

    struct ThreeRootPolicy {
        foundation_roots: u16,
        driver_dma_windows: &'static [MachineDriverDmaWindowProfile],
        bulk_buffer_windows: &'static [MachineBulkBufferWindowProfile],
        mm_endpoint: &'static MachineEndpointPolicyProfile,
    }

    impl BootRootPolicy for ThreeRootPolicy {
        fn foundation_root_mask(&self, root_count: u32) -> Option<u16> {
            (root_count == 3).then_some(self.foundation_roots)
        }

        #[cfg(feature = "c4-memory-import")]
        fn runtime_memory_policy(&self) -> Option<BootMemoryImportPolicy> {
            Some(memory_policy_for_test())
        }

        #[cfg(feature = "c4-memory-import")]
        fn runtime_memory_limits(
            &self,
            root_index: u32,
            root_role_id: u64,
        ) -> Option<MemoryPageLimits> {
            (root_index < 3 && root_role_id == 0x10 + u64::from(root_index))
                .then_some(memory_limits_for_test())
        }

        fn allows_root_set(&self, bundle: BootBundleView<'_>) -> bool {
            bundle.header().root_count == 3
        }

        fn allows_image_plan(
            &self,
            root_index: u32,
            _root_role_id: u64,
            plan: RootImagePlanHeader,
            startup: StartupDataHeader,
        ) -> bool {
            let expected_entry_contract = match root_index {
                0 => EntryContractId::new([0xCC; 16]).unwrap(),
                1 => EntryContractId::new([0xDD; 16]).unwrap(),
                2 => EntryContractId::new([0xAB; 16]).unwrap(),
                _ => return false,
            };
            plan.startup_abi_revision == ROOT_STARTUP_ABI_REVISION
                && plan.loader_policy_revision == ROOT_LOADER_POLICY_REVISION
                && startup.entry_contract == expected_entry_contract
        }

        fn allows_execution_context(
            &self,
            root_index: u32,
            root_role_id: u64,
            context: BootExecutionContextPlan,
        ) -> bool {
            ALLOW_ROOTS.allows_execution_context(root_index, root_role_id, context)
        }

        fn ready_contract_digest(&self, root_index: u32, root_role_id: u64) -> Option<[u8; 32]> {
            if root_index < 2 {
                ALLOW_ROOTS.ready_contract_digest(root_index, root_role_id)
            } else if root_index == 2 && root_role_id == 0x12 {
                Some([0xB7; 32])
            } else {
                None
            }
        }

        fn allows_handle_plan(
            &self,
            root_index: u32,
            root_role_id: u64,
            plan: InitialHandlePlanView<'_>,
        ) -> bool {
            ALLOW_ROOTS.allows_handle_plan(root_index, root_role_id, plan)
        }

        fn initial_handle_deadline_window_ticks(
            &self,
            request: BootInitialHandleGrantRequest,
        ) -> Option<u64> {
            ALLOW_ROOTS.initial_handle_deadline_window_ticks(request)
        }

        fn endpoint_profile(
            &self,
            request: BootInitialHandleGrantRequest,
        ) -> Option<BootEndpointPolicyProfile> {
            if request.root_index == 1
                && request.intent.source_kind == BootHandleSourceKind::EndpointProvider
            {
                Some(self.mm_endpoint)
            } else {
                ALLOW_ROOTS.endpoint_profile(request)
            }
        }

        fn machine_facet_profile(
            &self,
            request: BootInitialHandleGrantRequest,
        ) -> Option<BootMachineFacetPolicyProfile> {
            ALLOW_ROOTS.machine_facet_profile(request)
        }

        fn device_profile(
            &self,
            request: BootInitialHandleGrantRequest,
        ) -> Option<BootDevicePolicyProfile> {
            if request.root_index == 2
                && request.root_role == RootRoleId::new(0x12).unwrap()
                && request.intent.source_kind == BootHandleSourceKind::Device
            {
                Some(TEST_BOOT_DEVICE_PROFILE)
            } else {
                ALLOW_ROOTS.device_profile(request)
            }
        }

        fn driver_dma_windows(
            &self,
            root_index: u32,
            root_role_id: u64,
        ) -> &[MachineDriverDmaWindowProfile] {
            if root_index == 2 && root_role_id == 0x12 {
                self.driver_dma_windows
            } else {
                &[]
            }
        }

        fn bulk_buffer_windows(
            &self,
            root_index: u32,
            root_role_id: u64,
        ) -> &[MachineBulkBufferWindowProfile] {
            if root_index == 2 && root_role_id == 0x12 {
                self.bulk_buffer_windows
            } else {
                &[]
            }
        }

        fn launch_timeout_ticks(&self, root_index: u32, root_role_id: u64) -> Option<u64> {
            ALLOW_ROOTS.launch_timeout_ticks(root_index, root_role_id)
        }

        fn layout_window(&self, root_index: u32, root_role_id: u64) -> Option<(u64, u64, u64)> {
            if root_index < 2 {
                ALLOW_ROOTS.layout_window(root_index, root_role_id)
            } else if root_index == 2 && root_role_id == 0x12 {
                Some((0x0000_4000_0000, 0x0000_8000_0000, 0x100))
            } else {
                None
            }
        }

        fn allows_memory_handoff_root(&self, root_index: u32, root_role_id: u64) -> bool {
            root_index == 1 && root_role_id == 0x11
        }
    }

    const TEST_ENDPOINT_RULES: [InvocationPolicyRuleProfile; 1] = [InvocationPolicyRuleProfile {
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
            maximum_call_ticks: 100,
            reservation: InvocationBudgetProfile::new(1, 0, 0, 0),
            per_origin_outstanding_limit: 1,
            per_origin_budget_limit: InvocationBudgetProfile::new(1, 0, 0, 0),
            maximum_delegation_depth: 0,
            bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
        },
    }];

    const TEST_MACHINE_ENDPOINT_PROFILE: MachineEndpointPolicyProfile =
        MachineEndpointPolicyProfile {
            operation_set_id: 7,
            invocation_policy_id: 8,
            trampoline_id: 9,
            rules: &TEST_ENDPOINT_RULES,
        };
    const TEST_ENDPOINT_PROFILE: BootEndpointPolicyProfile = &TEST_MACHINE_ENDPOINT_PROFILE;
    const ZERO_ENDPOINT_PROFILE: MachineEndpointPolicyProfile = MachineEndpointPolicyProfile {
        invocation_policy_id: 0,
        ..TEST_MACHINE_ENDPOINT_PROFILE
    };

    const TEST_MACHINE_FACET_PROFILE: BootMachineFacetPolicyProfile =
        BootMachineFacetPolicyProfile {
            operation_set_id: 10,
            facet_policy_id: 11,
        };
    const TEST_CLOCK_PROFILE: BootMachineFacetPolicyProfile = BootMachineFacetPolicyProfile {
        operation_set_id: BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
        facet_policy_id: 12,
    };
    const TEST_BOOT_DEVICE_PROFILE: BootDevicePolicyProfile = BootDevicePolicyProfile {
        platform_resource_digest: [0xD4; 32],
        device_class: DeviceClass::Block,
        isolation: DmaIsolation::NoIommuBounce,
        grant_rights: shared::device_gateway::DEVICE_RIGHT_MAP_MMIO
            | shared::device_gateway::DEVICE_RIGHT_BIND_DMA
            | shared::device_gateway::DEVICE_RIGHT_CONTROL,
        activation_policy_revision: 3,
        normal_block_start_lba: 64,
        logical_block_bytes: 512,
    };
    const TEST_DRIVER_DMA_WINDOWS: [MachineDriverDmaWindowProfile; 1] =
        [MachineDriverDmaWindowProfile {
            profile_key: DmaWindowProfileKey::new(1).unwrap(),
            mapping_index: 2,
            page_count: 2,
            kind: shared::device_gateway::PinnedDmaKind::DriverPrivateBounce,
            allowed_direction: DmaDirection::Bidirectional,
            buffer_operation_budget: 8,
            buffer_deadline_window_ticks: 100,
        }];
    const WRONG_SIZE_DRIVER_DMA_WINDOWS: [MachineDriverDmaWindowProfile; 1] =
        [MachineDriverDmaWindowProfile {
            page_count: 3,
            ..TEST_DRIVER_DMA_WINDOWS[0]
        }];
    const TEST_BULK_BUFFER_WINDOWS: [MachineBulkBufferWindowProfile; 1] =
        [MachineBulkBufferWindowProfile {
            profile_key: BulkBufferProfileKey::new(17).unwrap(),
            owner_mapping_index: 2,
            endpoint_client_slot: 5,
            page_count: 2,
            mode: shared::boot_policy::MachineBulkBufferMode::WriteTransferred,
            buffer_operation_budget: 8,
            buffer_deadline_window_ticks: 100,
        }];

    const NO_DRIVER_DMA_WINDOWS: &[MachineDriverDmaWindowProfile] = &[];
    const NO_BULK_BUFFER_WINDOWS: &[MachineBulkBufferWindowProfile] = &[];
    const THREE_ROOT_POLICY: ThreeRootPolicy = ThreeRootPolicy {
        foundation_roots: 7,
        driver_dma_windows: NO_DRIVER_DMA_WINDOWS,
        bulk_buffer_windows: NO_BULK_BUFFER_WINDOWS,
        mm_endpoint: &packaging::qemu_virt_m1_c3::MM_SYSTEM_MEMORY_ENDPOINT_POLICY,
    };
    const THREE_ROOT_DMA_POLICY: ThreeRootPolicy = ThreeRootPolicy {
        foundation_roots: 7,
        driver_dma_windows: &TEST_DRIVER_DMA_WINDOWS,
        bulk_buffer_windows: NO_BULK_BUFFER_WINDOWS,
        mm_endpoint: &packaging::qemu_virt_m1_c3::MM_SYSTEM_MEMORY_ENDPOINT_POLICY,
    };
    const THREE_ROOT_BULK_POLICY: ThreeRootPolicy = ThreeRootPolicy {
        foundation_roots: 7,
        driver_dma_windows: NO_DRIVER_DMA_WINDOWS,
        bulk_buffer_windows: &TEST_BULK_BUFFER_WINDOWS,
        mm_endpoint: &packaging::qemu_virt_m1_c3::MM_SYSTEM_MEMORY_ENDPOINT_POLICY,
    };

    const ALLOW_ROOTS: TestBootRootPolicy = TestBootRootPolicy {
        #[cfg(feature = "c4-memory-import")]
        memory_policy: Some(memory_policy_for_test()),
        #[cfg(feature = "c4-memory-import")]
        memory_limits: Some(memory_limits_for_test()),
        root_set: true,
        foundation_roots: Some(3),
        image: true,
        context: true,
        handle: true,
        endpoint_profile: Some(TEST_ENDPOINT_PROFILE),
        machine_facet_profile: Some(TEST_MACHINE_FACET_PROFILE),
        system_issuer: None,
        memory_handoff: true,
        launch_timeout_ticks: Some(100),
        initial_handle_deadline_window_ticks: Some(250),
    };

    fn valid_bundle() -> Vec<u8> {
        let root_count = 1usize;
        let object_count = 6usize;
        let roots_offset = BOOT_BUNDLE_HEADER_BYTES;
        let dependencies_offset = roots_offset + BOOT_ROOT_RECORD_BYTES;
        let objects_offset = dependencies_offset;
        let payload_offset = align_up(
            objects_offset + object_count * BOOT_OBJECT_RECORD_BYTES,
            BOOT_PAYLOAD_ALIGNMENT,
        );
        let payloads: [&[u8]; 6] = [
            b"root image plan v1",
            b"execution context v1",
            b"initial handle plan v1",
            b"native image bytes",
            b"kernel bootstrap plan",
            b"kernel image bytes",
        ];
        let kinds = [
            BootObjectKind::RootImagePlan,
            BootObjectKind::ExecutionContext,
            BootObjectKind::InitialHandlePlan,
            BootObjectKind::RootImageBytes,
            BootObjectKind::KernelBootstrapPlan,
            BootObjectKind::KernelImageBytes,
        ];
        let mut bytes = vec![0u8; payload_offset];
        let mut next_object = payload_offset;
        for (index, payload) in payloads.iter().enumerate() {
            next_object = align_up(next_object, BOOT_OBJECT_ALIGNMENT);
            bytes.resize(next_object, 0);
            let record = objects_offset + index * BOOT_OBJECT_RECORD_BYTES;
            put_u16(&mut bytes, record, kinds[index].raw());
            put_u64(&mut bytes, record + 8, next_object as u64);
            put_u64(&mut bytes, record + 16, payload.len() as u64);
            let digest = object_digest(kinds[index], payload);
            bytes[record + 24..record + 56].copy_from_slice(&digest);
            bytes.extend_from_slice(payload);
            next_object += payload.len();
        }
        bytes.resize(align_up(bytes.len(), BOOT_OBJECT_ALIGNMENT), 0);

        bytes[0..8].copy_from_slice(&BOOT_BUNDLE_MAGIC);
        put_u16(&mut bytes, 8, BOOT_BUNDLE_VERSION);
        put_u16(&mut bytes, 10, BOOT_BUNDLE_HEADER_BYTES as u16);
        let bundle_len = bytes.len() as u64;
        put_u64(&mut bytes, 16, bundle_len);
        put_u64(&mut bytes, 24, 9);
        put_u32(&mut bytes, 32, root_count as u32);
        put_u32(&mut bytes, 36, 0);
        put_u32(&mut bytes, 40, object_count as u32);
        put_u64(&mut bytes, 48, roots_offset as u64);
        put_u64(&mut bytes, 56, dependencies_offset as u64);
        put_u64(&mut bytes, 64, objects_offset as u64);
        put_u64(&mut bytes, 72, payload_offset as u64);
        put_u64(&mut bytes, 80, bundle_len - payload_offset as u64);

        put_u64(&mut bytes, roots_offset, 0x10);
        put_u32(&mut bytes, roots_offset + 8, ROOT_FLAG_PM_GENESIS);
        put_u32(&mut bytes, roots_offset + 12, KERNEL_ABI_REVISION);
        put_u32(&mut bytes, roots_offset + 16, 0);
        put_u32(&mut bytes, roots_offset + 20, 1);
        put_u32(&mut bytes, roots_offset + 24, 2);
        bytes
    }

    fn receipt(bytes: &[u8]) -> BootBundleAuthenticityReceipt {
        BootBundleAuthenticityReceipt::new(1, 2, 3, 9, bytes.len() as u64, bundle_digest(bytes))
            .unwrap()
    }

    #[test]
    fn blueprint_root_accessor_borrows_the_generation_blueprint() {
        let _: fn(&BootGenerationBlueprint, usize) -> Option<BootRootBlueprint> =
            BootGenerationBlueprint::root;
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn c4_memory_policy_is_required_and_bound_to_machine_epoch_and_workspace() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let original = memory_policy_for_test();
        for memory in [
            None,
            Some(BootMemoryImportPolicy {
                machine_policy_epoch: 4,
                ..original
            }),
            Some(BootMemoryImportPolicy {
                system_workspace_id: 8,
                ..original
            }),
            Some(BootMemoryImportPolicy {
                workspace_generation: 2,
                ..original
            }),
        ] {
            let policy = TestBootRootPolicy {
                memory_policy: memory,
                ..ALLOW_ROOTS
            };
            assert!(verify_boot_root_plans(authenticated, &policy).is_err());
        }
        let policy = TestBootRootPolicy {
            memory_limits: None,
            ..ALLOW_ROOTS
        };
        assert!(verify_boot_root_plans(authenticated, &policy).is_err());
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn c4_initial_memory_demand_must_fit_each_root_and_actual_workspace_sum() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let root = source.root(0).unwrap();
        let plan = root.image_plan;
        let mut usage = MemoryPageLimits {
            virtual_pages: 0,
            preserve_pages: 0,
            resident_pages: 0,
        };
        for index in 0..plan.header().mapping_count as usize {
            let mapping = plan.mapping(index).unwrap();
            usage.virtual_pages +=
                (mapping.memory_bytes + mapping.guard_low_bytes + mapping.guard_high_bytes)
                    / ROOT_PAGE_BYTES;
            usage.resident_pages += mapping.memory_bytes / ROOT_PAGE_BYTES;
            if mapping.kind != RootImageMappingKind::SealedImage {
                usage.preserve_pages += mapping.memory_bytes / ROOT_PAGE_BYTES;
            }
        }
        assert!(usage.virtual_pages > usage.resident_pages); // Permanent stack guards are charged.
        for limits in [
            MemoryPageLimits {
                virtual_pages: usage.virtual_pages - 1,
                ..memory_limits_for_test()
            },
            MemoryPageLimits {
                preserve_pages: usage.preserve_pages - 1,
                ..memory_limits_for_test()
            },
            MemoryPageLimits {
                resident_pages: usage.resident_pages - 1,
                ..memory_limits_for_test()
            },
        ] {
            let policy = TestBootRootPolicy {
                memory_limits: Some(limits),
                ..ALLOW_ROOTS
            };
            let semantic = verify_boot_root_plans(authenticated, &policy).unwrap();
            assert_eq!(
                prepare_boot_generation_materialization(semantic, source_lease(&bytes))
                    .unwrap_err(),
                BootGenerationVerificationError::BlueprintCapacityExceeded
            );
        }
        // Both child ceilings individually fit. Only actual combined admission exceeds the parent.
        let policy = TestBootRootPolicy {
            memory_policy: Some(BootMemoryImportPolicy {
                workspace_limits: usage,
                ..memory_policy_for_test()
            }),
            memory_limits: Some(usage),
            ..ALLOW_ROOTS
        };
        let semantic = verify_boot_root_plans(authenticated, &policy).unwrap();
        assert_eq!(
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap_err(),
            BootGenerationVerificationError::BlueprintCapacityExceeded
        );
        // Overlapping ceilings are legal when the initial actual demand fits.
        let policy = TestBootRootPolicy {
            memory_policy: Some(BootMemoryImportPolicy {
                workspace_limits: MemoryPageLimits {
                    virtual_pages: usage.virtual_pages * 2,
                    preserve_pages: usage.preserve_pages * 2,
                    resident_pages: usage.resident_pages * 2,
                },
                ..memory_policy_for_test()
            }),
            memory_limits: Some(MemoryPageLimits {
                virtual_pages: usage.virtual_pages * 2,
                preserve_pages: usage.preserve_pages * 2,
                resident_pages: usage.resident_pages * 2,
            }),
            ..ALLOW_ROOTS
        };
        let semantic = verify_boot_root_plans(authenticated, &policy).unwrap();
        prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
    }

    #[test]
    fn manifest_policy_adapter_accepts_only_the_exact_compiled_root_profile() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let view = BootBundleView::parse(&bytes).unwrap();
        let root0_handle_digest = view.object(2).unwrap().digest;
        let root1_handle_digest = view.object(6).unwrap().digest;
        let endpoint = MachineHandlePublicationProfile::Endpoint(TEST_ENDPOINT_PROFILE);
        let machine = MachineHandlePublicationProfile::MachineFacet(MachineFacetPolicyProfile {
            operation_set_id: TEST_MACHINE_FACET_PROFILE.operation_set_id,
            facet_policy_id: TEST_MACHINE_FACET_PROFILE.facet_policy_id,
        });
        let clock_machine =
            MachineHandlePublicationProfile::MachineFacet(MachineFacetPolicyProfile {
                operation_set_id: TEST_CLOCK_PROFILE.operation_set_id,
                facet_policy_id: TEST_CLOCK_PROFILE.facet_policy_id,
            });
        let root0_handles = [
            MachineInitialHandlePolicy {
                initial_handle_plan_digest: root0_handle_digest,
                handle_index: 0,
                deadline_window_ticks: 250,
                publication: MachineHandlePublicationProfile::None,
            },
            MachineInitialHandlePolicy {
                initial_handle_plan_digest: root0_handle_digest,
                handle_index: 1,
                deadline_window_ticks: 250,
                publication: MachineHandlePublicationProfile::None,
            },
            MachineInitialHandlePolicy {
                initial_handle_plan_digest: root0_handle_digest,
                handle_index: 2,
                deadline_window_ticks: 250,
                publication: endpoint,
            },
            MachineInitialHandlePolicy {
                initial_handle_plan_digest: root0_handle_digest,
                handle_index: 3,
                deadline_window_ticks: 250,
                publication: machine,
            },
            MachineInitialHandlePolicy {
                initial_handle_plan_digest: root0_handle_digest,
                handle_index: 4,
                deadline_window_ticks: 250,
                publication: clock_machine,
            },
        ];
        let root1_handles = [
            MachineInitialHandlePolicy {
                initial_handle_plan_digest: root1_handle_digest,
                handle_index: 0,
                deadline_window_ticks: 250,
                publication: MachineHandlePublicationProfile::None,
            },
            MachineInitialHandlePolicy {
                initial_handle_plan_digest: root1_handle_digest,
                handle_index: 1,
                deadline_window_ticks: 250,
                publication: MachineHandlePublicationProfile::None,
            },
            MachineInitialHandlePolicy {
                initial_handle_plan_digest: root1_handle_digest,
                handle_index: 2,
                deadline_window_ticks: 250,
                publication: MachineHandlePublicationProfile::None,
            },
            MachineInitialHandlePolicy {
                initial_handle_plan_digest: root1_handle_digest,
                handle_index: 3,
                deadline_window_ticks: 250,
                publication: MachineHandlePublicationProfile::None,
            },
        ];
        let roots = [
            MachineBootRootProfile {
                root_role_id: 0x10,
                direct_dependency_mask: 0,
                pm_genesis: true,
                memory_handoff_recipient: false,
                root_image_plan_digest: view.object(0).unwrap().digest,
                execution_context_digest: view.object(1).unwrap().digest,
                initial_handle_plan_digest: root0_handle_digest,
                root_image_bytes_digest: view.object(3).unwrap().digest,
                package_revision_digest: [0xA5; 32],
                ready_contract_digest: [0xA6; 32],
                entry_contract: EntryContractId::new([0xCC; 16]).unwrap(),
                execution_class: ExecutionClass::NativeRv64Integer,
                kernel_abi_revision: KERNEL_ABI_REVISION,
                trap_abi_class: TrapAbiClass::ScriptOsNative,
                startup_abi_revision: ROOT_STARTUP_ABI_REVISION,
                loader_policy_revision: ROOT_LOADER_POLICY_REVISION,
                system_workspace_id: 7,
                workspace_generation: 1,
                identity_policy_revision: 1,
                charge_policy_revision: 1,
                grant_policy_revision: 1,
                initial_handle_count: root0_handles.len() as u32,
                launch_timeout_ticks: 100,
                layout_window_start: 0x0000_4000_0000,
                layout_window_end: 0x0000_8000_0000,
                max_stack_random_padding: 0x100,
                initial_handles: &root0_handles,
                driver_dma_windows: &[],
                bulk_buffer_windows: &[],
            },
            MachineBootRootProfile {
                root_role_id: 0x11,
                direct_dependency_mask: 1,
                pm_genesis: false,
                memory_handoff_recipient: true,
                root_image_plan_digest: view.object(4).unwrap().digest,
                execution_context_digest: view.object(5).unwrap().digest,
                initial_handle_plan_digest: root1_handle_digest,
                root_image_bytes_digest: view.object(7).unwrap().digest,
                package_revision_digest: [0xA5; 32],
                ready_contract_digest: [0x73; 32],
                entry_contract: EntryContractId::new([0xDD; 16]).unwrap(),
                execution_class: ExecutionClass::NativeRv64Integer,
                kernel_abi_revision: KERNEL_ABI_REVISION,
                trap_abi_class: TrapAbiClass::ScriptOsNative,
                startup_abi_revision: ROOT_STARTUP_ABI_REVISION,
                loader_policy_revision: ROOT_LOADER_POLICY_REVISION,
                system_workspace_id: 7,
                workspace_generation: 1,
                identity_policy_revision: 1,
                charge_policy_revision: 1,
                grant_policy_revision: 1,
                initial_handle_count: root1_handles.len() as u32,
                launch_timeout_ticks: 100,
                layout_window_start: 0x0000_4000_0000,
                layout_window_end: 0x0000_8000_0000,
                max_stack_random_padding: 0x100,
                initial_handles: &root1_handles,
                driver_dma_windows: &[],
                bulk_buffer_windows: &[],
            },
        ];
        let profile = BootServiceSetPolicyProfile::new(&roots).unwrap();
        #[cfg(not(feature = "c4-memory-import"))]
        let policy = ManifestBootRootPolicy::new(3, profile).unwrap();
        #[cfg(feature = "c4-memory-import")]
        assert!(ManifestBootRootPolicy::new(3, profile).is_none());
        let limits = shared::resource_policy::MemoryPageLimits {
            virtual_pages: 1024,
            preserve_pages: 512,
            resident_pages: 256,
        };
        let root_memory = roots.map(|root| shared::boot_policy::MachineBootRootMemoryPolicy {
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
            roots: &root_memory,
        };
        let future = BootServiceSetPolicyProfile::new_with_runtime_memory(&roots, &memory).unwrap();
        #[cfg(not(feature = "c4-memory-import"))]
        assert!(ManifestBootRootPolicy::new(3, future).is_none());
        #[cfg(feature = "c4-memory-import")]
        let policy = ManifestBootRootPolicy::new(3, future).unwrap();
        #[cfg(feature = "c4-memory-import")]
        {
            let imported = policy.runtime_memory_policy().unwrap();
            assert_eq!(imported.machine_policy_epoch, 3);
            assert_eq!(
                (imported.system_workspace_id, imported.workspace_generation),
                (7, 1)
            );
            assert_eq!(
                imported.boot_service_set_policy_digest,
                future.policy_digest()
            );
            assert_eq!(imported.workspace_limits, memory.workspace);
            assert_eq!(imported.reserves, memory.reserves);
            assert_eq!(policy.runtime_memory_limits(1, 0x11), Some(limits));
            assert_eq!(policy.runtime_memory_limits(1, 0x10), None);
        }
        assert_eq!(
            policy.layout_window(1, 0x11),
            Some((0x0000_4000_0000, 0x0000_8000_0000, 0x100))
        );
        assert_eq!(policy.layout_window(1, 0x10), None);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        assert!(verify_boot_root_plans(authenticated, &policy).is_ok());

        let make_profile = |roots| {
            #[cfg(not(feature = "c4-memory-import"))]
            {
                BootServiceSetPolicyProfile::new(roots).unwrap()
            }
            #[cfg(feature = "c4-memory-import")]
            {
                BootServiceSetPolicyProfile::new_with_runtime_memory(roots, &memory).unwrap()
            }
        };
        let mut wrong_dependency_roots = roots;
        wrong_dependency_roots[1].direct_dependency_mask = 0;
        let wrong_dependency_policy =
            ManifestBootRootPolicy::new(3, make_profile(&wrong_dependency_roots)).unwrap();
        assert_eq!(
            verify_boot_root_plans(authenticated, &wrong_dependency_policy).unwrap_err(),
            BootGenerationVerificationError::RootSetPolicyDenied
        );

        let mut wrong_plan_roots = roots;
        wrong_plan_roots[1].root_image_plan_digest[0] ^= 1;
        let wrong_plan_policy =
            ManifestBootRootPolicy::new(3, make_profile(&wrong_plan_roots)).unwrap();
        assert_eq!(
            verify_boot_root_plans(authenticated, &wrong_plan_policy).unwrap_err(),
            BootGenerationVerificationError::RootSetPolicyDenied
        );

        let mut wrong_roots = roots;
        wrong_roots[1].root_image_bytes_digest[0] ^= 1;
        let wrong = ManifestBootRootPolicy::new(3, make_profile(&wrong_roots)).unwrap();
        assert_eq!(
            verify_boot_root_plans(authenticated, &wrong).unwrap_err(),
            BootGenerationVerificationError::RootSetPolicyDenied
        );

        let mut wrong_root0_handles = root0_handles;
        wrong_root0_handles[2].publication = MachineHandlePublicationProfile::None;
        let mut wrong_handle_roots = roots;
        wrong_handle_roots[0].initial_handles = &wrong_root0_handles;
        let wrong_handle_policy =
            ManifestBootRootPolicy::new(3, make_profile(&wrong_handle_roots)).unwrap();
        assert_eq!(
            verify_boot_root_plans(authenticated, &wrong_handle_policy).unwrap_err(),
            BootGenerationVerificationError::HandlePlanPolicyDenied { root_index: 0 }
        );

        let mut wrong_clock_handles = root0_handles;
        wrong_clock_handles[4].publication = machine;
        let mut wrong_clock_roots = roots;
        wrong_clock_roots[0].initial_handles = &wrong_clock_handles;
        let wrong_clock_policy =
            ManifestBootRootPolicy::new(3, make_profile(&wrong_clock_roots)).unwrap();
        assert_eq!(
            verify_boot_root_plans(authenticated, &wrong_clock_policy).unwrap_err(),
            BootGenerationVerificationError::MachineFacetProfilePolicyDenied {
                root_index: 0,
                handle_index: 4,
            }
        );
    }

    #[test]
    fn manifest_policy_keeps_device_request_symbolic_and_machine_selected() {
        let plan_digest = [0x31; 32];
        let plan_bytes = handle_plan(&[TestIntent {
            slot: 0,
            kind: BootHandleSourceKind::Device,
            key: 0xD3,
            source_root: NO_ROOT_INDEX,
            units: 0,
        }]);
        let plan = InitialHandlePlanView::parse(&plan_bytes).unwrap();
        let intent = plan.intent(0).unwrap();
        let machine_device = MachineDevicePolicyProfile {
            platform_resource_digest: [0xD4; 32],
            device_class: shared::device_gateway::DeviceClass::Block,
            isolation: shared::device_gateway::DmaIsolation::NoIommuBounce,
            grant_rights: intent.rights,
            activation_policy_revision: 3,
            normal_block_start_lba: 64,
            logical_block_bytes: 512,
        };
        let pm_handles = [MachineInitialHandlePolicy {
            initial_handle_plan_digest: [0x30; 32],
            handle_index: 0,
            deadline_window_ticks: 10,
            publication: MachineHandlePublicationProfile::None,
        }];
        let mm_handles = [MachineInitialHandlePolicy {
            initial_handle_plan_digest: [0x32; 32],
            handle_index: 0,
            deadline_window_ticks: 10,
            publication: MachineHandlePublicationProfile::None,
        }];
        let driver_handles = [MachineInitialHandlePolicy {
            initial_handle_plan_digest: plan_digest,
            handle_index: 0,
            deadline_window_ticks: 10,
            publication: MachineHandlePublicationProfile::Device(machine_device),
        }];
        let entry = EntryContractId::new([0xC3; 16]).unwrap();
        let roots = [
            MachineBootRootProfile {
                root_role_id: 1,
                direct_dependency_mask: 0,
                pm_genesis: true,
                memory_handoff_recipient: false,
                root_image_plan_digest: [1; 32],
                execution_context_digest: [2; 32],
                initial_handle_plan_digest: [0x30; 32],
                root_image_bytes_digest: [4; 32],
                package_revision_digest: [5; 32],
                ready_contract_digest: [6; 32],
                entry_contract: entry,
                execution_class: ExecutionClass::NativeRv64Integer,
                kernel_abi_revision: KERNEL_ABI_REVISION,
                trap_abi_class: TrapAbiClass::ScriptOsNative,
                startup_abi_revision: ROOT_STARTUP_ABI_REVISION,
                loader_policy_revision: ROOT_LOADER_POLICY_REVISION,
                system_workspace_id: 1,
                workspace_generation: 1,
                identity_policy_revision: 1,
                charge_policy_revision: 1,
                grant_policy_revision: 1,
                initial_handle_count: 1,
                launch_timeout_ticks: 100,
                layout_window_start: 0x0000_4000_0000,
                layout_window_end: 0x0000_8000_0000,
                max_stack_random_padding: 0x100,
                initial_handles: &pm_handles,
                driver_dma_windows: &[],
                bulk_buffer_windows: &[],
            },
            MachineBootRootProfile {
                root_role_id: 2,
                direct_dependency_mask: 1,
                pm_genesis: false,
                memory_handoff_recipient: true,
                root_image_plan_digest: [6; 32],
                execution_context_digest: [7; 32],
                initial_handle_plan_digest: [0x32; 32],
                root_image_bytes_digest: [8; 32],
                package_revision_digest: [9; 32],
                ready_contract_digest: [10; 32],
                entry_contract: entry,
                execution_class: ExecutionClass::NativeRv64Integer,
                kernel_abi_revision: KERNEL_ABI_REVISION,
                trap_abi_class: TrapAbiClass::ScriptOsNative,
                startup_abi_revision: ROOT_STARTUP_ABI_REVISION,
                loader_policy_revision: ROOT_LOADER_POLICY_REVISION,
                system_workspace_id: 1,
                workspace_generation: 1,
                identity_policy_revision: 1,
                charge_policy_revision: 1,
                grant_policy_revision: 1,
                initial_handle_count: 1,
                launch_timeout_ticks: 100,
                layout_window_start: 0x0000_4000_0000,
                layout_window_end: 0x0000_8000_0000,
                max_stack_random_padding: 0x100,
                initial_handles: &mm_handles,
                driver_dma_windows: &[],
                bulk_buffer_windows: &[],
            },
            MachineBootRootProfile {
                root_role_id: 3,
                direct_dependency_mask: 2,
                pm_genesis: false,
                memory_handoff_recipient: false,
                root_image_plan_digest: [10; 32],
                execution_context_digest: [11; 32],
                initial_handle_plan_digest: plan_digest,
                root_image_bytes_digest: [12; 32],
                package_revision_digest: [13; 32],
                ready_contract_digest: [14; 32],
                entry_contract: entry,
                execution_class: ExecutionClass::NativeRv64Integer,
                kernel_abi_revision: KERNEL_ABI_REVISION,
                trap_abi_class: TrapAbiClass::ScriptOsNative,
                startup_abi_revision: ROOT_STARTUP_ABI_REVISION,
                loader_policy_revision: ROOT_LOADER_POLICY_REVISION,
                system_workspace_id: 1,
                workspace_generation: 1,
                identity_policy_revision: 1,
                charge_policy_revision: 1,
                grant_policy_revision: 1,
                initial_handle_count: 1,
                launch_timeout_ticks: 100,
                layout_window_start: 0x0000_4000_0000,
                layout_window_end: 0x0000_8000_0000,
                max_stack_random_padding: 0x100,
                initial_handles: &driver_handles,
                driver_dma_windows: &[],
                bulk_buffer_windows: &[],
            },
        ];
        #[cfg(feature = "c4-memory-import")]
        let memory_roots = roots.map(|root| shared::boot_policy::MachineBootRootMemoryPolicy {
            root_role_id: root.root_role_id,
            limits: memory_limits_for_test(),
        });
        #[cfg(feature = "c4-memory-import")]
        let memory = shared::boot_policy::BootServiceSetMemoryPolicyProfile {
            workspace: memory_limits_for_test(),
            reserves: memory_policy_for_test().reserves,
            roots: &memory_roots,
        };
        let make_profile = |roots| {
            #[cfg(not(feature = "c4-memory-import"))]
            {
                BootServiceSetPolicyProfile::new(roots).unwrap()
            }
            #[cfg(feature = "c4-memory-import")]
            {
                BootServiceSetPolicyProfile::new_with_runtime_memory(roots, &memory).unwrap()
            }
        };
        let profile = make_profile(&roots);
        let policy = ManifestBootRootPolicy::new(7, profile).unwrap();
        assert!(policy.allows_handle_plan(2, 3, plan));
        let approved = policy
            .device_profile(BootInitialHandleGrantRequest {
                bundle_digest: [0xB0; 32],
                trust_policy_epoch: 7,
                root_index: 2,
                root_role: RootRoleId::new(3).unwrap(),
                initial_handle_plan_digest: plan_digest,
                grant_policy_revision: 1,
                handle_index: 0,
                intent,
            })
            .unwrap();
        assert_eq!(approved.platform_resource_digest, [0xD4; 32]);
        assert_eq!(approved.grant_rights, intent.rights);

        let mut wrong_handles = driver_handles;
        wrong_handles[0].publication = MachineHandlePublicationProfile::None;
        let mut wrong_roots = roots;
        wrong_roots[2].initial_handles = &wrong_handles;
        let wrong = ManifestBootRootPolicy::new(7, make_profile(&wrong_roots)).unwrap();
        assert!(!wrong.allows_handle_plan(2, 3, plan));
    }

    #[test]
    fn driver_dma_profile_is_bound_to_exact_image_client_device_and_blueprint() {
        let bytes = semantic_three_root_dma_bundle();
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &THREE_ROOT_DMA_POLICY).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let driver = source.blueprint().root(2).unwrap();
        assert_eq!(driver.driver_dma_window_count(), 1);
        let root = source.root(2).unwrap();
        let device = ObjectRef::new(HandleType::Device, 1, 1).unwrap();
        let captured = crate::memory_control::MemoryControlDmaProfileBinding::from_materializer(
            root,
            TEST_DRIVER_DMA_WINDOWS[0],
            device,
        )
        .unwrap();
        assert_eq!(
            captured.security_class(),
            shared::memory_security::MemorySecurityClass::Ordinary
        );
        assert_eq!(captured.device(), device);
        assert_eq!(captured.profile(), TEST_DRIVER_DMA_WINDOWS[0]);
        let mut wrong_profile = TEST_DRIVER_DMA_WINDOWS[0];
        wrong_profile.mapping_index += 1;
        assert!(
            crate::memory_control::MemoryControlDmaProfileBinding::from_materializer(
                root,
                wrong_profile,
                device
            )
            .is_none()
        );

        assert_eq!(
            driver.driver_dma_window_policy_digest(),
            driver_dma_window_policy_digest(&TEST_DRIVER_DMA_WINDOWS)
        );
        let input_digest = boot_root_input_digest(driver);
        let mut changed_policy_binding = driver;
        changed_policy_binding.driver_dma_window_policy_digest[0] ^= 1;
        assert_ne!(
            boot_root_input_digest(changed_policy_binding),
            input_digest,
            "BootRootInput must bind the exact machine DMA policy set"
        );

        let wrong_size_policy = ThreeRootPolicy {
            driver_dma_windows: &WRONG_SIZE_DRIVER_DMA_WINDOWS,
            bulk_buffer_windows: NO_BULK_BUFFER_WINDOWS,
            ..THREE_ROOT_POLICY
        };
        assert_eq!(
            verify_boot_root_plans(authenticated, &wrong_size_policy).unwrap_err(),
            BootGenerationVerificationError::DriverDmaWindowPolicyDenied { root_index: 2 }
        );

        for malformed in [
            semantic_three_root_layout_device_bundle(),
            semantic_three_root_bundle_with_options(true, false, true, false),
            semantic_three_root_bundle_with_options(false, true, true, false),
        ] {
            let authenticated =
                verify_authenticated_boot_bundle(&malformed, receipt(&malformed)).unwrap();
            assert_eq!(
                verify_boot_root_plans(authenticated, &THREE_ROOT_DMA_POLICY).unwrap_err(),
                BootGenerationVerificationError::DriverDmaWindowPolicyDenied { root_index: 2 }
            );
        }
    }

    #[test]
    fn secret_driver_dma_requires_exact_block_root_and_secret_stack() {
        let mut bytes = root_image_plan_with_dma(11, [0xA6; 32], true);
        let secret = (shared::memory_security::MemorySecurityClass::SystemSecret.raw() as u16) << 8;
        let dma = ROOT_IMAGE_PLAN_HEADER_BYTES + 2 * ROOT_IMAGE_MAPPING_BYTES;
        let stack = ROOT_IMAGE_PLAN_HEADER_BYTES + 3 * ROOT_IMAGE_MAPPING_BYTES;
        put_u16(&mut bytes, dma + 2, secret | 0b11);
        put_u16(&mut bytes, stack + 2, secret | 0b11);
        let image = RootImagePlanView::parse(&bytes).unwrap();
        let profile = MachineDriverDmaWindowProfile {
            profile_key: shared::system_boot::BLOCK_DRIVER_DMA_PROFILE_KEY,
            mapping_index: 2,
            page_count: shared::system_boot::BLOCK_DRIVER_DMA_PAGE_COUNT,
            kind: shared::device_gateway::PinnedDmaKind::DriverPrivateBounce,
            allowed_direction: shared::device_gateway::DmaDirection::Bidirectional,
            buffer_operation_budget: BLOCK_DRIVER_DMA_BUFFER_OPERATION_BUDGET,
            buffer_deadline_window_ticks: BLOCK_DRIVER_DMA_BUFFER_DEADLINE_WINDOW_TICKS,
        };
        let role = C3_ROOT_ROLE_IDS[C3_BLOCK_DRIVER_ROOT_INDEX as usize];

        assert!(driver_dma_windows_match_root(
            C3_BLOCK_DRIVER_ROOT_INDEX,
            role,
            BLOCK_DRIVER_ENTRY_CONTRACT_ID,
            image,
            &[profile]
        ));
        assert!(!driver_dma_windows_match_root(
            C3_BLOCK_DRIVER_ROOT_INDEX - 1,
            role,
            BLOCK_DRIVER_ENTRY_CONTRACT_ID,
            image,
            &[profile]
        ));

        let mut wrong_profile = profile;
        wrong_profile.page_count += 1;
        assert!(!driver_dma_windows_match_root(
            C3_BLOCK_DRIVER_ROOT_INDEX,
            role,
            BLOCK_DRIVER_ENTRY_CONTRACT_ID,
            image,
            &[wrong_profile]
        ));

        for wrong_profile in [
            MachineDriverDmaWindowProfile {
                allowed_direction: shared::device_gateway::DmaDirection::DeviceReads,
                ..profile
            },
            MachineDriverDmaWindowProfile {
                profile_key: shared::kernel_abi::DmaWindowProfileKey::new(2).unwrap(),
                ..profile
            },
            MachineDriverDmaWindowProfile {
                buffer_operation_budget: BLOCK_DRIVER_DMA_BUFFER_OPERATION_BUDGET + 1,
                ..profile
            },
            MachineDriverDmaWindowProfile {
                buffer_deadline_window_ticks: BLOCK_DRIVER_DMA_BUFFER_DEADLINE_WINDOW_TICKS - 1,
                ..profile
            },
        ] {
            assert!(!driver_dma_windows_match_root(
                C3_BLOCK_DRIVER_ROOT_INDEX,
                role,
                BLOCK_DRIVER_ENTRY_CONTRACT_ID,
                image,
                &[wrong_profile]
            ));
        }

        assert!(!driver_dma_windows_match_root(
            C3_BLOCK_DRIVER_ROOT_INDEX,
            role + 1,
            BLOCK_DRIVER_ENTRY_CONTRACT_ID,
            image,
            &[profile]
        ));
        assert!(!driver_dma_windows_match_root(
            C3_BLOCK_DRIVER_ROOT_INDEX,
            role,
            BLOCK_DRIVER_ENTRY_CONTRACT_ID,
            image,
            &[profile, profile]
        ));
        assert!(
            driver_dma_windows_match_root(
                C3_ENTROPY_ROOT_INDEX,
                C3_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize],
                shared::system_boot::ENTROPY_ENTRY_CONTRACT_ID,
                image,
                &[]
            ),
            "a Secret stack without a DMA profile is not a DMA export"
        );

        let mut extra_control = bytes.clone();
        let extra_offset = extra_control.len();
        extra_control.extend_from_slice(&bytes[dma..dma + ROOT_IMAGE_MAPPING_BYTES]);
        put_u32(&mut extra_control, 32, 5);
        put_u32(&mut extra_control, 52, 5);
        put_u32(&mut extra_control, extra_offset + 4, 4);
        put_u16(&mut extra_control, extra_offset + 2, 0b11);
        assert!(driver_dma_windows_match_root(
            C3_BLOCK_DRIVER_ROOT_INDEX,
            role,
            BLOCK_DRIVER_ENTRY_CONTRACT_ID,
            RootImagePlanView::parse(&extra_control).unwrap(),
            &[profile]
        ));
        put_u16(&mut extra_control, extra_offset + 2, secret | 0b11);
        assert!(!driver_dma_windows_match_root(
            C3_BLOCK_DRIVER_ROOT_INDEX,
            role,
            BLOCK_DRIVER_ENTRY_CONTRACT_ID,
            RootImagePlanView::parse(&extra_control).unwrap(),
            &[profile]
        ));

        let mut ordinary_dma = bytes.clone();
        put_u16(&mut ordinary_dma, dma + 2, 0b11);
        let ordinary_dma_image = RootImagePlanView::parse(&ordinary_dma).unwrap();
        assert!(!driver_dma_windows_match_root(
            C3_BLOCK_DRIVER_ROOT_INDEX,
            role,
            BLOCK_DRIVER_ENTRY_CONTRACT_ID,
            ordinary_dma_image,
            &[profile]
        ));
        let mut ordinary_stack = bytes;
        put_u16(&mut ordinary_stack, stack + 2, 0b11);
        let ordinary_stack_image = RootImagePlanView::parse(&ordinary_stack).unwrap();
        assert!(!driver_dma_windows_match_root(
            C3_BLOCK_DRIVER_ROOT_INDEX,
            role,
            BLOCK_DRIVER_ENTRY_CONTRACT_ID,
            ordinary_stack_image,
            &[profile]
        ));
        assert!(driver_dma_windows_match_root(
            C3_BLOCK_DRIVER_ROOT_INDEX,
            role,
            BLOCK_DRIVER_ENTRY_CONTRACT_ID,
            ordinary_stack_image,
            &[]
        ));

        let ordinary_bytes = root_image_plan_with_dma(11, [0xA7; 32], true);
        let ordinary_image = RootImagePlanView::parse(&ordinary_bytes).unwrap();
        assert!(driver_dma_windows_match_root(
            C3_BLOCK_DRIVER_ROOT_INDEX,
            role,
            BLOCK_DRIVER_ENTRY_CONTRACT_ID,
            ordinary_image,
            &[profile]
        ));
    }

    #[test]
    fn bulk_profile_binds_owner_mapping_exact_non_mm_endpoint_and_root_input() {
        let image_bytes = root_image_plan_with_dma(11, [0xA5; 32], true);
        let image = RootImagePlanView::parse(&image_bytes).unwrap();
        let handle_bytes = handle_plan(&[
            TestIntent {
                slot: 0,
                kind: BootHandleSourceKind::ProcessSelf,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            },
            TestIntent {
                slot: 5,
                kind: BootHandleSourceKind::EndpointClient,
                key: 100,
                source_root: 0,
                units: 4,
            },
        ]);
        let handles = InitialHandlePlanView::parse(&handle_bytes).unwrap();
        let profiles = [MachineBulkBufferWindowProfile {
            profile_key: BulkBufferProfileKey::new(17).unwrap(),
            owner_mapping_index: 2,
            endpoint_client_slot: 5,
            page_count: 2,
            mode: shared::boot_policy::MachineBulkBufferMode::WriteTransferred,
            buffer_operation_budget: 8,
            buffer_deadline_window_ticks: 100,
        }];
        assert!(bulk_buffer_windows_match_root(
            2,
            3,
            EntryContractId::new([0xAA; 16]).unwrap(),
            0,
            image,
            handles,
            &[],
            &profiles
        ));
        assert_ne!(bulk_buffer_window_policy_digest(&profiles), [0; 32]);

        let mut wrong_handle = profiles;
        wrong_handle[0].endpoint_client_slot = 1;
        assert!(!bulk_buffer_windows_match_root(
            2,
            3,
            EntryContractId::new([0xAA; 16]).unwrap(),
            0,
            image,
            handles,
            &[],
            &wrong_handle
        ));

        let mm_handle_bytes = handle_plan(&[
            TestIntent {
                slot: 0,
                kind: BootHandleSourceKind::ProcessSelf,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            },
            TestIntent {
                slot: 1,
                kind: BootHandleSourceKind::EndpointClient,
                key: LAYOUT_ENDPOINT_KEY,
                source_root: 1,
                units: 4,
            },
        ]);
        assert!(!bulk_buffer_windows_match_root(
            2,
            3,
            EntryContractId::new([0xAA; 16]).unwrap(),
            0,
            image,
            InitialHandlePlanView::parse(&mm_handle_bytes).unwrap(),
            &[],
            &profiles
        ));
        assert!(!bulk_buffer_windows_match_root(
            2,
            3,
            EntryContractId::new([0xAA; 16]).unwrap(),
            0,
            image,
            handles,
            &TEST_DRIVER_DMA_WINDOWS,
            &profiles
        ));

        let bytes = semantic_three_root_dma_bundle();
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &THREE_ROOT_DMA_POLICY).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut blueprint = source.blueprint().root(2).unwrap();
        blueprint.bulk_buffer_window_count = 1;
        blueprint.bulk_buffer_window_policy_digest = bulk_buffer_window_policy_digest(&profiles);
        let input = boot_root_input_digest(blueprint);
        blueprint.bulk_buffer_window_policy_digest[0] ^= 1;
        assert_ne!(boot_root_input_digest(blueprint), input);
    }

    #[test]
    fn raw_store_secret_bulk_gate_requires_exact_profiles_and_storage_classes() {
        let image_bytes = raw_store_root_image_plan();
        let image = RootImagePlanView::parse(&image_bytes).unwrap();
        let mut handle_bytes = handle_plan(&[
            TestIntent {
                slot: 0,
                kind: BootHandleSourceKind::ProcessSelf,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            },
            TestIntent {
                slot: RAW_STORE_BLOCK_ENDPOINT_SLOT,
                kind: BootHandleSourceKind::EndpointClient,
                key: LAYOUT_ENDPOINT_KEY,
                source_root: C3_BLOCK_DRIVER_ROOT_INDEX,
                units: BLOCK_DRIVER_SERVICE_ENDPOINT_QUEUE_UNITS,
            },
        ]);
        let record = INITIAL_HANDLE_PLAN_HEADER_BYTES + INITIAL_HANDLE_RECORD_BYTES;
        put_u32(
            &mut handle_bytes,
            record + 20,
            BLOCK_SERVICE_INTERFACE_REVISION,
        );
        put_u64(
            &mut handle_bytes,
            record + 24,
            RAW_STORE_BLOCK_CLIENT_RIGHTS,
        );
        put_u64(
            &mut handle_bytes,
            record + 48,
            BLOCK_SERVICE_INTERFACE_ID[0],
        );
        put_u64(
            &mut handle_bytes,
            record + 56,
            BLOCK_SERVICE_INTERFACE_ID[1],
        );
        let handles = InitialHandlePlanView::parse(&handle_bytes).unwrap();
        let profiles = [
            MachineBulkBufferWindowProfile {
                profile_key: RAW_STORE_BLOCK_READ_PROFILE_KEY,
                owner_mapping_index: 2,
                endpoint_client_slot: RAW_STORE_BLOCK_ENDPOINT_SLOT,
                page_count: RAW_STORE_BLOCK_BUFFER_PAGE_COUNT,
                mode: RAW_STORE_BLOCK_BUFFER_MODE,
                buffer_operation_budget: RAW_STORE_BLOCK_BUFFER_OPERATION_BUDGET,
                buffer_deadline_window_ticks: RAW_STORE_BLOCK_BUFFER_DEADLINE_WINDOW_TICKS,
            },
            MachineBulkBufferWindowProfile {
                profile_key: RAW_STORE_BLOCK_WRITE_PROFILE_KEY,
                owner_mapping_index: 3,
                endpoint_client_slot: RAW_STORE_BLOCK_ENDPOINT_SLOT,
                page_count: RAW_STORE_BLOCK_BUFFER_PAGE_COUNT,
                mode: RAW_STORE_BLOCK_BUFFER_MODE,
                buffer_operation_budget: RAW_STORE_BLOCK_BUFFER_OPERATION_BUDGET,
                buffer_deadline_window_ticks: RAW_STORE_BLOCK_BUFFER_DEADLINE_WINDOW_TICKS,
            },
        ];
        let role = C3_ROOT_ROLE_IDS[C3_RAW_STORE_ROOT_INDEX as usize];
        let entry = RAW_STORE_ENTRY_CONTRACT_ID;
        assert!(raw_store_secret_bulk_windows_match_root(
            C3_RAW_STORE_ROOT_INDEX,
            role,
            entry,
            1u16 << C3_BLOCK_DRIVER_ROOT_INDEX,
            image,
            handles,
            &[],
            &profiles,
        ));
        assert!(bulk_buffer_windows_match_root(
            C3_RAW_STORE_ROOT_INDEX,
            role,
            entry,
            1u16 << C3_BLOCK_DRIVER_ROOT_INDEX,
            image,
            handles,
            &[],
            &profiles,
        ));
        assert!(bulk_buffer_windows_match_root(
            C3_RAW_STORE_ROOT_INDEX,
            role,
            entry,
            (1u16 << shared::system_boot::C3_AUDIT_ROOT_INDEX)
                | (1u16 << C3_BLOCK_DRIVER_ROOT_INDEX),
            image,
            handles,
            &[],
            &profiles,
        ));
        assert!(!bulk_buffer_windows_match_root(
            C3_RAW_STORE_ROOT_INDEX,
            role,
            entry,
            1u16 << shared::system_boot::C3_AUDIT_ROOT_INDEX,
            image,
            handles,
            &[],
            &profiles,
        ));

        for (mapping_index, class) in [(2usize, 0u16), (3, 0), (4, 0), (6, 0), (5, 1)] {
            let mut changed = image_bytes.clone();
            put_u16(
                &mut changed,
                ROOT_IMAGE_PLAN_HEADER_BYTES + mapping_index * ROOT_IMAGE_MAPPING_BYTES + 2,
                (class << 8) | 0b11,
            );
            let changed = RootImagePlanView::parse(&changed).unwrap();
            assert!(!raw_store_secret_bulk_windows_match_root(
                C3_RAW_STORE_ROOT_INDEX,
                role,
                entry,
                1u16 << C3_BLOCK_DRIVER_ROOT_INDEX,
                changed,
                handles,
                &[],
                &profiles,
            ));
        }
        for (bad_root, bad_role, bad_entry, bad_dependency) in [
            (
                C3_RAW_STORE_ROOT_INDEX + 1,
                role,
                entry,
                1u16 << C3_BLOCK_DRIVER_ROOT_INDEX,
            ),
            (
                C3_RAW_STORE_ROOT_INDEX,
                role + 1,
                entry,
                1u16 << C3_BLOCK_DRIVER_ROOT_INDEX,
            ),
            (
                C3_RAW_STORE_ROOT_INDEX,
                role,
                EntryContractId::new([0xAB; 16]).unwrap(),
                1u16 << C3_BLOCK_DRIVER_ROOT_INDEX,
            ),
            (C3_RAW_STORE_ROOT_INDEX, role, entry, 0),
        ] {
            assert!(!raw_store_secret_bulk_windows_match_root(
                bad_root,
                bad_role,
                bad_entry,
                bad_dependency,
                image,
                handles,
                &[],
                &profiles,
            ));
        }
        for bad_profiles in [
            [
                MachineBulkBufferWindowProfile {
                    profile_key: BulkBufferProfileKey::new(99).unwrap(),
                    ..profiles[0]
                },
                profiles[1],
            ],
            [
                MachineBulkBufferWindowProfile {
                    mode: shared::boot_policy::MachineBulkBufferMode::ReadBorrowed,
                    ..profiles[0]
                },
                profiles[1],
            ],
            [
                MachineBulkBufferWindowProfile {
                    buffer_operation_budget: 2,
                    ..profiles[0]
                },
                profiles[1],
            ],
            [
                MachineBulkBufferWindowProfile {
                    buffer_deadline_window_ticks: 2,
                    ..profiles[0]
                },
                profiles[1],
            ],
            [
                MachineBulkBufferWindowProfile {
                    owner_mapping_index: 3,
                    ..profiles[0]
                },
                profiles[1],
            ],
            [
                MachineBulkBufferWindowProfile {
                    endpoint_client_slot: RAW_STORE_BLOCK_ENDPOINT_SLOT + 1,
                    ..profiles[0]
                },
                profiles[1],
            ],
        ] {
            assert!(!raw_store_secret_bulk_windows_match_root(
                C3_RAW_STORE_ROOT_INDEX,
                role,
                entry,
                1u16 << C3_BLOCK_DRIVER_ROOT_INDEX,
                image,
                handles,
                &[],
                &bad_profiles,
            ));
        }
        assert!(!raw_store_secret_bulk_windows_match_root(
            C3_RAW_STORE_ROOT_INDEX,
            role,
            entry,
            1u16 << C3_BLOCK_DRIVER_ROOT_INDEX,
            image,
            handles,
            &TEST_DRIVER_DMA_WINDOWS,
            &profiles,
        ));
        for (offset, value) in [
            (record, u64::from(RAW_STORE_BLOCK_ENDPOINT_SLOT + 1)),
            (record + 20, u64::from(BLOCK_SERVICE_INTERFACE_REVISION + 1)),
            (
                record + 24,
                RAW_STORE_BLOCK_CLIENT_RIGHTS | ENDPOINT_RIGHT_RECEIVE,
            ),
            (record + 48, 0),
        ] {
            let mut bad_handles = handle_bytes.clone();
            if offset == record || offset == record + 20 {
                put_u32(&mut bad_handles, offset, value as u32);
            } else {
                put_u64(&mut bad_handles, offset, value);
            }
            let bad_handles = InitialHandlePlanView::parse(&bad_handles).unwrap();
            assert!(!raw_store_secret_bulk_windows_match_root(
                C3_RAW_STORE_ROOT_INDEX,
                role,
                entry,
                1u16 << C3_BLOCK_DRIVER_ROOT_INDEX,
                image,
                bad_handles,
                &[],
                &profiles,
            ));
        }
        for bad_profiles in [&profiles[..1], &[][..]] {
            assert!(!raw_store_secret_bulk_windows_match_root(
                C3_RAW_STORE_ROOT_INDEX,
                role,
                entry,
                1u16 << C3_BLOCK_DRIVER_ROOT_INDEX,
                image,
                handles,
                &[],
                bad_profiles,
            ));
        }
    }

    fn actual_m1_artifact_parts(name: &str, expected_object: u32) -> (Vec<u8>, Vec<u8>) {
        let directory = std::env::var_os("SCRIPTOS_B1_SYSTEM_ARTIFACT_DIR")
            .map(std::path::PathBuf::from)
            .expect("set SCRIPTOS_B1_SYSTEM_ARTIFACT_DIR to extracted artifact parts");
        let plan_bytes = std::fs::read(directory.join(std::format!("{name}.plan"))).unwrap();
        let image_bytes = std::fs::read(directory.join(std::format!("{name}.image"))).unwrap();
        let handle_bytes = std::fs::read(directory.join(std::format!("{name}.handles"))).unwrap();
        let plan = RootImagePlanView::parse(&plan_bytes).unwrap();
        assert_eq!(plan.header().root_image_bytes_object, expected_object);
        plan.validate_image_bytes(expected_object, &image_bytes)
            .unwrap();
        (plan_bytes, handle_bytes)
    }

    /// Uses producer-emitted M1 RawStore plan/handles. The current exact-graph Manifest gate
    /// owns full dependency equality; this leaf predicate only needs its provider edge.
    #[test]
    #[ignore = "requires captured M1 SYSTEM artifact parts in SCRIPTOS_B1_SYSTEM_ARTIFACT_DIR"]
    fn actual_m1_raw_store_artifact_bulk_control() {
        let (plan_bytes, handle_bytes) = actual_m1_artifact_parts("raw-store", 23);
        let plan = RootImagePlanView::parse(&plan_bytes).unwrap();
        let handles = InitialHandlePlanView::parse(&handle_bytes).unwrap();
        // These are the producer's exact owner indices in the retained SYSTEM9 artifact.
        let profiles = packaging::qemu_virt_m1_c3::raw_store_bulk_buffer_profiles(3, 4).unwrap();
        let root = C3_RAW_STORE_ROOT_INDEX;
        let role = C3_ROOT_ROLE_IDS[root as usize];
        let dependencies = (1u16 << shared::system_boot::C3_AUDIT_ROOT_INDEX)
            | (1u16 << C3_BLOCK_DRIVER_ROOT_INDEX);
        assert!(bulk_buffer_windows_match_root(
            root,
            role,
            RAW_STORE_ENTRY_CONTRACT_ID,
            dependencies,
            plan,
            handles,
            &[],
            &profiles,
        ));
        assert!(!bulk_buffer_windows_match_root(
            root,
            role,
            RAW_STORE_ENTRY_CONTRACT_ID,
            1u16 << shared::system_boot::C3_AUDIT_ROOT_INDEX,
            plan,
            handles,
            &[],
            &profiles,
        ));
        let record_index = (0..handles.header().entry_count as usize)
            .find(|index| {
                handles.intent(*index).unwrap().target_slot == RAW_STORE_BLOCK_ENDPOINT_SLOT
            })
            .unwrap();
        let record = INITIAL_HANDLE_PLAN_HEADER_BYTES + record_index * INITIAL_HANDLE_RECORD_BYTES;
        let mut wrong_origin = handle_bytes.clone();
        put_u32(&mut wrong_origin, record + 16, C3_RNG_DRIVER_ROOT_INDEX);
        assert!(!bulk_buffer_windows_match_root(
            root,
            role,
            RAW_STORE_ENTRY_CONTRACT_ID,
            dependencies,
            plan,
            InitialHandlePlanView::parse(&wrong_origin).unwrap(),
            &[],
            &profiles,
        ));
        let mut wrong_interface = handle_bytes.clone();
        put_u64(&mut wrong_interface, record + 48, 0);
        assert!(!bulk_buffer_windows_match_root(
            root,
            role,
            RAW_STORE_ENTRY_CONTRACT_ID,
            dependencies,
            plan,
            InitialHandlePlanView::parse(&wrong_interface).unwrap(),
            &[],
            &profiles,
        ));
        let mut ordinary_window = plan_bytes.clone();
        put_u16(
            &mut ordinary_window,
            ROOT_IMAGE_PLAN_HEADER_BYTES + 3 * ROOT_IMAGE_MAPPING_BYTES + 2,
            0b11,
        );
        assert!(!bulk_buffer_windows_match_root(
            root,
            role,
            RAW_STORE_ENTRY_CONTRACT_ID,
            dependencies,
            RootImagePlanView::parse(&ordinary_window).unwrap(),
            handles,
            &[],
            &profiles,
        ));
        let mut wrong_profiles = profiles;
        wrong_profiles[0].mode = shared::boot_policy::MachineBulkBufferMode::ReadBorrowed;
        assert!(!bulk_buffer_windows_match_root(
            root,
            role,
            RAW_STORE_ENTRY_CONTRACT_ID,
            dependencies,
            plan,
            handles,
            &[],
            &wrong_profiles,
        ));
    }

    /// Uses producer-emitted M1 Entropy plan/handles and its captured profile owner index.
    #[test]
    #[ignore = "requires captured M1 SYSTEM artifact parts in SCRIPTOS_B1_SYSTEM_ARTIFACT_DIR"]
    fn actual_m1_entropy_artifact_bulk_control() {
        let (plan_bytes, handle_bytes) = actual_m1_artifact_parts("entropy", 27);
        let plan = RootImagePlanView::parse(&plan_bytes).unwrap();
        let handles = InitialHandlePlanView::parse(&handle_bytes).unwrap();
        let profile = packaging::qemu_virt_m1_c3::entropy_source_bulk_profile(3).unwrap();
        let root = C3_ENTROPY_ROOT_INDEX;
        let role = C3_ROOT_ROLE_IDS[root as usize];
        let dependencies =
            (1u16 << shared::system_boot::C3_AUDIT_ROOT_INDEX) | (1u16 << C3_RNG_DRIVER_ROOT_INDEX);
        assert!(bulk_buffer_windows_match_root(
            root,
            role,
            shared::system_boot::ENTROPY_ENTRY_CONTRACT_ID,
            dependencies,
            plan,
            handles,
            &[],
            &[profile],
        ));
        assert!(!bulk_buffer_windows_match_root(
            root,
            role,
            shared::system_boot::ENTROPY_ENTRY_CONTRACT_ID,
            1u16 << shared::system_boot::C3_AUDIT_ROOT_INDEX,
            plan,
            handles,
            &[],
            &[profile],
        ));
        let record_index = (0..handles.header().entry_count as usize)
            .find(|index| handles.intent(*index).unwrap().target_slot == ENTROPY_SOURCE_CLIENT_SLOT)
            .unwrap();
        let record = INITIAL_HANDLE_PLAN_HEADER_BYTES + record_index * INITIAL_HANDLE_RECORD_BYTES;
        let mut wrong_origin = handle_bytes.clone();
        put_u32(&mut wrong_origin, record + 16, C3_BLOCK_DRIVER_ROOT_INDEX);
        assert!(!bulk_buffer_windows_match_root(
            root,
            role,
            shared::system_boot::ENTROPY_ENTRY_CONTRACT_ID,
            dependencies,
            plan,
            InitialHandlePlanView::parse(&wrong_origin).unwrap(),
            &[],
            &[profile],
        ));
        let mut wrong_interface = handle_bytes.clone();
        put_u64(&mut wrong_interface, record + 48, 0);
        assert!(!bulk_buffer_windows_match_root(
            root,
            role,
            shared::system_boot::ENTROPY_ENTRY_CONTRACT_ID,
            dependencies,
            plan,
            InitialHandlePlanView::parse(&wrong_interface).unwrap(),
            &[],
            &[profile],
        ));
        let mut ordinary_window = plan_bytes.clone();
        put_u16(
            &mut ordinary_window,
            ROOT_IMAGE_PLAN_HEADER_BYTES + 3 * ROOT_IMAGE_MAPPING_BYTES + 2,
            0b11,
        );
        // Full admission freezes the mapping class in the approved plan digest. The generic
        // dispatcher also admits ordinary windows; only this leaf defines the Secret contract.
        assert!(!entropy_secret_bulk_window_matches_root(
            root,
            role,
            dependencies,
            RootImagePlanView::parse(&ordinary_window).unwrap(),
            handles,
            profile,
        ));
        let mut wrong_profile = profile;
        wrong_profile.mode = shared::boot_policy::MachineBulkBufferMode::ReadBorrowed;
        assert!(!bulk_buffer_windows_match_root(
            root,
            role,
            shared::system_boot::ENTROPY_ENTRY_CONTRACT_ID,
            dependencies,
            plan,
            handles,
            &[],
            &[wrong_profile],
        ));
    }

    #[test]
    fn credential_secret_bulk_gate_requires_exact_raw_and_identity_inputs() {
        let image_bytes = credential_root_image_plan();
        let image = RootImagePlanView::parse(&image_bytes).unwrap();
        let mut handle_bytes = handle_plan(&[
            TestIntent {
                slot: 0,
                kind: BootHandleSourceKind::ProcessSelf,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            },
            TestIntent {
                slot: CREDENTIAL_RAW_CLIENT_SLOT,
                kind: BootHandleSourceKind::EndpointClient,
                key: LAYOUT_ENDPOINT_KEY,
                source_root: C3_RAW_STORE_ROOT_INDEX,
                units: RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS,
            },
            TestIntent {
                slot: CREDENTIAL_IDENTITY_CLIENT_SLOT,
                kind: BootHandleSourceKind::EndpointClient,
                key: LAYOUT_ENDPOINT_KEY,
                source_root: shared::system_boot::IDENTITY_ROOT_INDEX as u32,
                units: IDENTITY_QUEUE_UNITS,
            },
        ]);
        let raw_record = INITIAL_HANDLE_PLAN_HEADER_BYTES + INITIAL_HANDLE_RECORD_BYTES;
        let identity_record = raw_record + INITIAL_HANDLE_RECORD_BYTES;
        put_u32(
            &mut handle_bytes,
            raw_record + 20,
            RAW_STORE_SERVICE_INTERFACE_REVISION,
        );
        put_u64(
            &mut handle_bytes,
            raw_record + 24,
            shared::system_boot::CREDENTIAL_CLIENT_RIGHTS,
        );
        put_u64(
            &mut handle_bytes,
            raw_record + 48,
            RAW_STORE_SERVICE_INTERFACE_ID[0],
        );
        put_u64(
            &mut handle_bytes,
            raw_record + 56,
            RAW_STORE_SERVICE_INTERFACE_ID[1],
        );
        put_u32(
            &mut handle_bytes,
            identity_record + 20,
            IDENTITY_INTERFACE_REVISION,
        );
        put_u64(
            &mut handle_bytes,
            identity_record + 24,
            shared::system_boot::CREDENTIAL_CLIENT_RIGHTS,
        );
        put_u64(
            &mut handle_bytes,
            identity_record + 48,
            IDENTITY_INTERFACE_ID[0],
        );
        put_u64(
            &mut handle_bytes,
            identity_record + 56,
            IDENTITY_INTERFACE_ID[1],
        );
        let handles = InitialHandlePlanView::parse(&handle_bytes).unwrap();
        let profiles = [
            MachineBulkBufferWindowProfile {
                profile_key: CREDENTIAL_RAW_READ_PROFILE_KEY,
                owner_mapping_index: 3,
                endpoint_client_slot: CREDENTIAL_RAW_CLIENT_SLOT,
                page_count: CREDENTIAL_BULK_PAGE_COUNT,
                mode: shared::boot_policy::MachineBulkBufferMode::WriteTransferred,
                buffer_operation_budget: CREDENTIAL_BULK_OPERATION_BUDGET,
                buffer_deadline_window_ticks: CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS,
            },
            MachineBulkBufferWindowProfile {
                profile_key: CREDENTIAL_IDENTITY_PROFILE_KEY,
                owner_mapping_index: 4,
                endpoint_client_slot: CREDENTIAL_IDENTITY_CLIENT_SLOT,
                page_count: CREDENTIAL_BULK_PAGE_COUNT,
                mode: shared::boot_policy::MachineBulkBufferMode::WriteTransferred,
                buffer_operation_budget: CREDENTIAL_BULK_OPERATION_BUDGET,
                buffer_deadline_window_ticks: CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS,
            },
        ];
        let role = QEMU_VIRT_M1_ROOT_ROLE_IDS[CREDENTIAL_ROOT_INDEX];
        let dependency =
            (1u16 << C3_ENTROPY_ROOT_INDEX) | (1u16 << shared::system_boot::IDENTITY_ROOT_INDEX);
        assert!(bulk_buffer_windows_match_root(
            CREDENTIAL_ROOT_INDEX as u32,
            role,
            CREDENTIAL_ENTRY_CONTRACT_ID,
            dependency,
            image,
            handles,
            &[],
            &profiles
        ));
        for bad_profiles in [
            &profiles[..1],
            &profiles[1..],
            &[][..],
            &[profiles[0], profiles[1], profiles[1]][..],
        ] {
            assert!(!bulk_buffer_windows_match_root(
                CREDENTIAL_ROOT_INDEX as u32,
                role,
                CREDENTIAL_ENTRY_CONTRACT_ID,
                dependency,
                image,
                handles,
                &[],
                bad_profiles
            ));
        }
        for mapping_index in [2usize, 3, 6] {
            let mut downgraded = image_bytes.clone();
            put_u16(
                &mut downgraded,
                ROOT_IMAGE_PLAN_HEADER_BYTES + mapping_index * ROOT_IMAGE_MAPPING_BYTES + 2,
                0b11,
            );
            assert!(!bulk_buffer_windows_match_root(
                CREDENTIAL_ROOT_INDEX as u32,
                role,
                CREDENTIAL_ENTRY_CONTRACT_ID,
                dependency,
                RootImagePlanView::parse(&downgraded).unwrap(),
                handles,
                &[],
                &profiles
            ));
        }
        let mut identity_secret = image_bytes.clone();
        put_u16(
            &mut identity_secret,
            ROOT_IMAGE_PLAN_HEADER_BYTES + 4 * ROOT_IMAGE_MAPPING_BYTES + 2,
            (shared::memory_security::MemorySecurityClass::SystemSecret.raw() as u16) << 8 | 0b11,
        );
        assert!(!bulk_buffer_windows_match_root(
            CREDENTIAL_ROOT_INDEX as u32,
            role,
            CREDENTIAL_ENTRY_CONTRACT_ID,
            dependency,
            RootImagePlanView::parse(&identity_secret).unwrap(),
            handles,
            &[],
            &profiles
        ));
        for (root, bad_role, entry, deps) in [
            (8, role, CREDENTIAL_ENTRY_CONTRACT_ID, dependency),
            (9, role + 1, CREDENTIAL_ENTRY_CONTRACT_ID, dependency),
            (9, role, RAW_STORE_ENTRY_CONTRACT_ID, dependency),
            (
                9,
                role,
                CREDENTIAL_ENTRY_CONTRACT_ID,
                1u16 << C3_ENTROPY_ROOT_INDEX,
            ),
        ] {
            assert!(!bulk_buffer_windows_match_root(
                root,
                bad_role,
                entry,
                deps,
                image,
                handles,
                &[],
                &profiles
            ));
        }
        for position in 0..2 {
            for variant in 0..8 {
                let mut bad = profiles;
                let profile = &mut bad[position];
                match variant {
                    0 => profile.profile_key = BulkBufferProfileKey::new(9).unwrap(),
                    1 => profile.endpoint_client_slot = 3,
                    2 => profile.page_count = 2,
                    3 => profile.mode = shared::boot_policy::MachineBulkBufferMode::ReadBorrowed,
                    4 => profile.buffer_operation_budget += 1,
                    5 => profile.buffer_deadline_window_ticks -= 1,
                    6 => profile.owner_mapping_index = profiles[1 - position].owner_mapping_index,
                    _ => bad.swap(0, 1),
                }
                assert!(
                    !bulk_buffer_windows_match_root(
                        CREDENTIAL_ROOT_INDEX as u32,
                        role,
                        CREDENTIAL_ENTRY_CONTRACT_ID,
                        dependency,
                        image,
                        handles,
                        &[],
                        &bad
                    ),
                    "profile {position}, variant {variant}"
                );
            }
        }
        for record in [raw_record, identity_record] {
            for variant in 0..7 {
                let mut bad = handle_bytes.clone();
                match variant {
                    0 => put_u32(&mut bad, record + 16, C3_RNG_DRIVER_ROOT_INDEX),
                    1 => put_u32(&mut bad, record + 20, 99),
                    2 => put_u64(
                        &mut bad,
                        record + 24,
                        shared::system_boot::CREDENTIAL_CLIENT_RIGHTS | ENDPOINT_RIGHT_RECEIVE,
                    ),
                    3 => put_u64(&mut bad, record + 48, 0x1234),
                    4 => put_u32(&mut bad, record + 44, 3),
                    5 => put_u16(&mut bad, record + 40, 1),
                    _ => {
                        put_u16(
                            &mut bad,
                            record + 4,
                            BootHandleSourceKind::EndpointProvider as u16,
                        );
                    }
                }
                let parsed = InitialHandlePlanView::parse(&bad).unwrap_or_else(|error| {
                    panic!("record {record}, variant {variant}: {error:?}")
                });
                assert!(
                    !bulk_buffer_windows_match_root(
                        CREDENTIAL_ROOT_INDEX as u32,
                        role,
                        CREDENTIAL_ENTRY_CONTRACT_ID,
                        dependency,
                        image,
                        parsed,
                        &[],
                        &profiles
                    ),
                    "handle record {record}, variant {variant}"
                );
            }
        }
        for flags in [
            0b11,
            (u16::from(shared::memory_security::MemorySecurityClass::SystemSecret.raw()) << 8)
                | 0b11,
        ] {
            let mut bad = image_bytes.clone();
            put_u16(
                &mut bad,
                ROOT_IMAGE_PLAN_HEADER_BYTES + 5 * ROOT_IMAGE_MAPPING_BYTES + 2,
                flags,
            );
            let parsed = RootImagePlanView::parse(&bad).unwrap();
            assert!(
                !bulk_buffer_windows_match_root(
                    CREDENTIAL_ROOT_INDEX as u32,
                    role,
                    CREDENTIAL_ENTRY_CONTRACT_ID,
                    dependency,
                    parsed,
                    handles,
                    &[],
                    &profiles
                ),
                "extra writable mapping flags {flags}"
            );
        }
        assert!(!bulk_buffer_windows_match_root(
            CREDENTIAL_ROOT_INDEX as u32,
            role,
            CREDENTIAL_ENTRY_CONTRACT_ID,
            dependency,
            image,
            handles,
            &TEST_DRIVER_DMA_WINDOWS,
            &profiles
        ));
    }

    #[test]
    fn entropy_secret_bulk_profile_requires_provider_dependency_and_exact_handle_mapping() {
        let image_bytes = entropy_root_image_plan(11, [0xC7; 32]);
        let image = RootImagePlanView::parse(&image_bytes).unwrap();
        let handle_bytes = handle_plan(&[
            TestIntent {
                slot: 0,
                kind: BootHandleSourceKind::ProcessSelf,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            },
            TestIntent {
                slot: ENTROPY_SOURCE_CLIENT_SLOT,
                kind: BootHandleSourceKind::EndpointClient,
                key: ENTROPY_ENDPOINT_KEY,
                source_root: C3_RNG_DRIVER_ROOT_INDEX,
                units: ENTROPY_SOURCE_QUEUE_UNITS,
            },
        ]);
        let handles = InitialHandlePlanView::parse(&handle_bytes).unwrap();
        let profile = [MachineBulkBufferWindowProfile {
            profile_key: ENTROPY_SOURCE_BULK_PROFILE_KEY,
            owner_mapping_index: 2,
            endpoint_client_slot: ENTROPY_SOURCE_CLIENT_SLOT,
            page_count: ENTROPY_SOURCE_BULK_PAGE_COUNT,
            mode: ENTROPY_SOURCE_BULK_MODE,
            buffer_operation_budget: ENTROPY_SOURCE_BULK_OPERATION_BUDGET,
            buffer_deadline_window_ticks: ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS,
        }];
        assert!(bulk_buffer_windows_match_root(
            C3_ENTROPY_ROOT_INDEX,
            C3_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize],
            EntryContractId::new([0xAA; 16]).unwrap(),
            1u16 << C3_RNG_DRIVER_ROOT_INDEX,
            image,
            handles,
            &[],
            &profile
        ));
        assert!(bulk_buffer_windows_match_root(
            C3_ENTROPY_ROOT_INDEX,
            C3_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize],
            EntryContractId::new([0xAA; 16]).unwrap(),
            (1u16 << shared::system_boot::C3_AUDIT_ROOT_INDEX) | (1u16 << C3_RNG_DRIVER_ROOT_INDEX),
            image,
            handles,
            &[],
            &profile
        ));
        assert!(!bulk_buffer_windows_match_root(
            C3_ENTROPY_ROOT_INDEX,
            C3_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize],
            EntryContractId::new([0xAA; 16]).unwrap(),
            1u16 << shared::system_boot::C3_AUDIT_ROOT_INDEX,
            image,
            handles,
            &[],
            &profile
        ));
        assert!(!bulk_buffer_windows_match_root(
            C3_ENTROPY_ROOT_INDEX - 1,
            C3_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize],
            EntryContractId::new([0xAA; 16]).unwrap(),
            1u16 << C3_RNG_DRIVER_ROOT_INDEX,
            image,
            handles,
            &[],
            &profile
        ));
        assert!(!bulk_buffer_windows_match_root(
            C3_ENTROPY_ROOT_INDEX,
            C3_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize],
            EntryContractId::new([0xAA; 16]).unwrap(),
            0,
            image,
            handles,
            &[],
            &profile
        ));

        let mut wrong_profile = profile;
        wrong_profile[0].mode = shared::boot_policy::MachineBulkBufferMode::ReadBorrowed;
        assert!(!bulk_buffer_windows_match_root(
            C3_ENTROPY_ROOT_INDEX,
            C3_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize],
            EntryContractId::new([0xAA; 16]).unwrap(),
            1u16 << C3_RNG_DRIVER_ROOT_INDEX,
            image,
            handles,
            &[],
            &wrong_profile
        ));
        wrong_profile = profile;
        wrong_profile[0].page_count = 2;
        assert!(!bulk_buffer_windows_match_root(
            C3_ENTROPY_ROOT_INDEX,
            C3_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize],
            EntryContractId::new([0xAA; 16]).unwrap(),
            1u16 << C3_RNG_DRIVER_ROOT_INDEX,
            image,
            handles,
            &[],
            &wrong_profile
        ));

        let wrong_handle_bytes = handle_plan(&[
            TestIntent {
                slot: 0,
                kind: BootHandleSourceKind::ProcessSelf,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            },
            TestIntent {
                slot: ENTROPY_SOURCE_CLIENT_SLOT + 1,
                kind: BootHandleSourceKind::EndpointClient,
                key: ENTROPY_ENDPOINT_KEY,
                source_root: C3_RNG_DRIVER_ROOT_INDEX,
                units: ENTROPY_SOURCE_QUEUE_UNITS,
            },
        ]);
        assert!(!bulk_buffer_windows_match_root(
            C3_ENTROPY_ROOT_INDEX,
            C3_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize],
            EntryContractId::new([0xAA; 16]).unwrap(),
            1u16 << C3_RNG_DRIVER_ROOT_INDEX,
            image,
            InitialHandlePlanView::parse(&wrong_handle_bytes).unwrap(),
            &[],
            &profile
        ));
        let wrong_provider_bytes = handle_plan(&[
            TestIntent {
                slot: 0,
                kind: BootHandleSourceKind::ProcessSelf,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            },
            TestIntent {
                slot: ENTROPY_SOURCE_CLIENT_SLOT,
                kind: BootHandleSourceKind::EndpointClient,
                key: ENTROPY_ENDPOINT_KEY,
                source_root: C3_RNG_DRIVER_ROOT_INDEX - 1,
                units: ENTROPY_SOURCE_QUEUE_UNITS,
            },
        ]);
        assert!(!bulk_buffer_windows_match_root(
            C3_ENTROPY_ROOT_INDEX,
            C3_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize],
            EntryContractId::new([0xAA; 16]).unwrap(),
            1u16 << C3_RNG_DRIVER_ROOT_INDEX,
            image,
            InitialHandlePlanView::parse(&wrong_provider_bytes).unwrap(),
            &[],
            &profile
        ));
        let wrong_interface_bytes = handle_plan(&[
            TestIntent {
                slot: 0,
                kind: BootHandleSourceKind::ProcessSelf,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            },
            TestIntent {
                slot: ENTROPY_SOURCE_CLIENT_SLOT,
                kind: BootHandleSourceKind::EndpointClient,
                key: LAYOUT_ENDPOINT_KEY,
                source_root: C3_RNG_DRIVER_ROOT_INDEX,
                units: ENTROPY_SOURCE_QUEUE_UNITS,
            },
        ]);
        assert!(!bulk_buffer_windows_match_root(
            C3_ENTROPY_ROOT_INDEX,
            C3_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize],
            EntryContractId::new([0xAA; 16]).unwrap(),
            1u16 << C3_RNG_DRIVER_ROOT_INDEX,
            image,
            InitialHandlePlanView::parse(&wrong_interface_bytes).unwrap(),
            &[],
            &profile
        ));

        let mut ordinary_secret_image = image_bytes.clone();
        let secret = ROOT_IMAGE_PLAN_HEADER_BYTES + 2 * ROOT_IMAGE_MAPPING_BYTES;
        put_u16(
            &mut ordinary_secret_image,
            secret + 2,
            ((shared::memory_security::MemorySecurityClass::SystemSecret.raw() as u16) << 8) | 0b11,
        );
        let ordinary_secret = RootImagePlanView::parse(&ordinary_secret_image).unwrap();
        let ordinary_profile = [MachineBulkBufferWindowProfile {
            profile_key: BulkBufferProfileKey::new(17).unwrap(),
            owner_mapping_index: 2,
            endpoint_client_slot: 5,
            page_count: 1,
            mode: shared::boot_policy::MachineBulkBufferMode::WriteTransferred,
            buffer_operation_budget: 8,
            buffer_deadline_window_ticks: 100,
        }];
        let ordinary_handle_bytes = handle_plan(&[
            TestIntent {
                slot: 0,
                kind: BootHandleSourceKind::ProcessSelf,
                key: 0,
                source_root: NO_ROOT_INDEX,
                units: 0,
            },
            TestIntent {
                slot: 5,
                kind: BootHandleSourceKind::EndpointClient,
                key: 200,
                source_root: 1,
                units: 4,
            },
        ]);
        let ordinary_handles = InitialHandlePlanView::parse(&ordinary_handle_bytes).unwrap();
        assert!(!bulk_buffer_windows_match_root(
            2,
            3,
            EntryContractId::new([0xAA; 16]).unwrap(),
            0,
            ordinary_secret,
            ordinary_handles,
            &[],
            &ordinary_profile
        ));
    }

    fn source_lease(bytes: &[u8]) -> BootBundleSourceLeaseReceipt {
        source_lease_at(bytes, 4)
    }

    fn source_lease_at(bytes: &[u8], epoch: u64) -> BootBundleSourceLeaseReceipt {
        BootBundleSourceLeaseReceipt::new(1, 2, epoch, bytes.len() as u64, bundle_digest(bytes))
            .unwrap()
    }

    fn test_inventory_receipt(
        transaction: &BootGenerationMaterialization<'_, '_>,
        machine_policy_digest: [u8; 32],
    ) -> BootInventoryBoundReceipt {
        let blueprint = transaction.blueprint();
        let source = transaction.source_lease().unwrap();
        let facts = BootInventoryBindingFacts::new(
            transaction.generation().raw(),
            source.boot_attempt(),
            source.physical_slot_generation(),
            source.source_lease_epoch(),
            source.bundle_digest(),
            machine_policy_digest,
            [0x42; 32],
            [0x43; 32],
            1,
            2,
            1_000_003,
        )
        .unwrap()
        .with_m1_local_source(source.m1_local_source())
        .unwrap();
        BootInventoryBoundReceipt::from_test(
            facts,
            source.bundle_bytes(),
            blueprint.generation_sequence,
            blueprint.trust_policy_epoch,
        )
    }

    pub(crate) fn bind_test_inventory(transaction: &mut BootGenerationMaterialization<'_, '_>) {
        let receipt = test_inventory_receipt(transaction, [0x41; 32]);
        transaction.record_inventory_bound(receipt).unwrap();
    }

    fn source_release(
        resident: crate::boot_generation_ledger::BootResidentMaterializationReceipt,
    ) -> BootBundleSourceReleaseReceipt {
        BootBundleSourceReleaseReceipt::new(
            1,
            2,
            resident.source_lease_epoch(),
            resident.generation().raw(),
            resident.bundle_digest(),
            resident.materialized_operation_digest(),
        )
        .unwrap()
    }

    fn exact_inventory_frozen(ledger: &BootGenerationLedger) -> BootInventoryFrozenReceipt {
        let resident = ledger.pending_source_release().unwrap();
        let bound = ledger.inventory_bound_receipt().unwrap();
        let release = if let Some(local) = bound.facts().m1_local_source() {
            BootBundleSourceReleaseReceipt::from_m1_local(
                local,
                resident.generation().raw(),
                resident.materialized_operation_digest(),
                resident.root_set_digest(),
            )
            .unwrap()
        } else {
            source_release(resident)
        };
        BootInventoryFrozenReceipt::from_test(bound, release).unwrap()
    }

    fn acknowledge_exact_source(
        ledger: &mut BootGenerationLedger,
    ) -> Result<(), BootGenerationLedgerError> {
        let receipt = exact_inventory_frozen(ledger);
        ledger.acknowledge_inventory_frozen(receipt)
    }

    fn inventory_failed(
        ledger: &BootGenerationLedger,
        rollback: BootGenerationRollbackReceipt,
    ) -> BootInventoryFailedReceipt {
        let bound = ledger.inventory_bound_receipt().unwrap();
        let source = BootBundleSourceRollbackReceipt::new(
            1,
            2,
            rollback.source_lease_epoch(),
            rollback.generation().raw(),
            rollback.bundle_digest(),
            rollback.rollback_digest(),
        )
        .unwrap();
        BootInventoryFailedReceipt::from_test(bound, source).unwrap()
    }

    #[test]
    fn exact_receipt_and_all_object_digests_verify() {
        let bytes = valid_bundle();
        let verified = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        assert_eq!(verified.view().header().root_count, 1);
        assert_eq!(verified.receipt().trust_policy_epoch(), 3);
    }

    #[test]
    fn receipt_cannot_be_replayed_over_different_bytes_length_or_sequence() {
        let bytes = valid_bundle();
        let mut wrong_length = receipt(&bytes);
        wrong_length = BootBundleAuthenticityReceipt::new(
            wrong_length.boot_attempt(),
            wrong_length.physical_slot_generation(),
            wrong_length.trust_policy_epoch(),
            wrong_length.generation_sequence(),
            wrong_length.bundle_bytes() + 8,
            wrong_length.bundle_digest(),
        )
        .unwrap();
        assert_eq!(
            verify_authenticated_boot_bundle(&bytes, wrong_length).unwrap_err(),
            BootGenerationVerificationError::ReceiptLengthMismatch
        );

        let wrong_sequence = BootBundleAuthenticityReceipt::new(
            1,
            2,
            3,
            10,
            bytes.len() as u64,
            bundle_digest(&bytes),
        )
        .unwrap();
        assert_eq!(
            verify_authenticated_boot_bundle(&bytes, wrong_sequence).unwrap_err(),
            BootGenerationVerificationError::ReceiptSequenceMismatch
        );
    }

    #[test]
    fn equal_shaped_but_wrong_receipt_digest_fails_constant_time_gate() {
        let bytes = valid_bundle();
        let wrong =
            BootBundleAuthenticityReceipt::new(1, 2, 3, 9, bytes.len() as u64, [7; 32]).unwrap();
        assert_eq!(
            verify_authenticated_boot_bundle(&bytes, wrong).unwrap_err(),
            BootGenerationVerificationError::ReceiptDigestMismatch
        );
    }

    #[test]
    fn object_tamper_is_distinct_from_receipt_tamper() {
        let mut bytes = valid_bundle();
        let view = BootBundleView::parse(&bytes).unwrap();
        let payload = view.object(3).unwrap().offset as usize;
        bytes[payload] ^= 0x55;
        let authenticated_tamper = receipt(&bytes);
        assert_eq!(
            verify_authenticated_boot_bundle(&bytes, authenticated_tamper).unwrap_err(),
            BootGenerationVerificationError::ObjectDigestMismatch { index: 3 }
        );
    }

    #[test]
    fn root_abi_is_checked_after_authenticated_object_closure() {
        let mut bytes = valid_bundle();
        put_u32(
            &mut bytes,
            BOOT_BUNDLE_HEADER_BYTES + 12,
            KERNEL_ABI_REVISION + 1,
        );
        let exact_receipt = receipt(&bytes);
        assert_eq!(
            verify_authenticated_boot_bundle(&bytes, exact_receipt).unwrap_err(),
            BootGenerationVerificationError::KernelAbiMismatch {
                root_index: 0,
                found: KERNEL_ABI_REVISION + 1,
            }
        );
    }

    #[test]
    fn authenticated_root_requirements_and_cross_root_graph_verify() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let materialization =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let blueprint = materialization.blueprint();
        assert_eq!(materialization.source_lease().source_lease_epoch(), 4);
        assert_eq!(blueprint.root_count, 2);
        assert_eq!(blueprint.pm_root_index, 0);
        assert_eq!(blueprint.mm_root_index, 1);
        assert_eq!(blueprint.generation_sequence, 9);
        assert_eq!(blueprint.bundle_digest, bundle_digest(&bytes));
        assert_eq!(blueprint.kernel_plan_object_index, 8);
        assert_eq!(blueprint.kernel_image_object_index, 9);
        assert_ne!(blueprint.kernel_plan_object_digest, [0; 32]);
        assert_ne!(blueprint.kernel_image_object_digest, [0; 32]);
        assert_ne!(blueprint.kernel_binding_digest, [0; 32]);
        assert_eq!(blueprint.root(0).unwrap().role.raw(), 0x10);
        assert_eq!(blueprint.root(0).unwrap().dependency_mask, 0);
        assert_eq!(
            (
                blueprint.root(0).unwrap().layout_window_start,
                blueprint.root(0).unwrap().layout_window_end,
                blueprint.root(0).unwrap().max_stack_random_padding,
            ),
            (0x0000_4000_0000, 0x0000_8000_0000, 0x100)
        );
        assert_eq!(
            blueprint.root(0).unwrap().entry_contract,
            EntryContractId::new([0xCC; 16]).unwrap()
        );
        assert_eq!(blueprint.root(1).unwrap().role.raw(), 0x11);
        assert_eq!(blueprint.root(1).unwrap().dependency_mask, 1);
        assert_eq!(
            (
                blueprint.root(1).unwrap().layout_window_start,
                blueprint.root(1).unwrap().layout_window_end,
                blueprint.root(1).unwrap().max_stack_random_padding,
            ),
            (0x0000_4000_0000, 0x0000_8000_0000, 0x100)
        );
        assert_eq!(
            blueprint.root(1).unwrap().entry_contract,
            EntryContractId::new([0xDD; 16]).unwrap()
        );
        let mut changed_contract = blueprint.root(0).unwrap();
        let original_root_input = boot_root_input_digest(changed_contract);
        changed_contract.entry_contract = EntryContractId::new([0xEE; 16]).unwrap();
        assert_ne!(
            boot_root_input_digest(changed_contract),
            original_root_input
        );
        let mut changed_ready_contract = blueprint.root(0).unwrap();
        let original_ready_input = boot_root_input_digest(changed_ready_contract);
        changed_ready_contract.ready_contract_digest[0] ^= 1;
        assert_ne!(
            boot_root_input_digest(changed_ready_contract),
            original_ready_input
        );
        let mut changed_layout_window = blueprint.root(0).unwrap();
        let original_layout_input = boot_root_input_digest(changed_layout_window);
        changed_layout_window.layout_window_end += 0x1000;
        assert_ne!(
            boot_root_input_digest(changed_layout_window),
            original_layout_input
        );
        let mut changed_layout_padding = blueprint.root(0).unwrap();
        let original_padding_input = boot_root_input_digest(changed_layout_padding);
        changed_layout_padding.max_stack_random_padding += 0x10;
        assert_ne!(
            boot_root_input_digest(changed_layout_padding),
            original_padding_input
        );
        assert_eq!(blueprint.requirements.root_processes, 2);
        assert_eq!(blueprint.requirements.root_threads, 2);
        assert_eq!(blueprint.requirements.root_address_spaces, 2);
        assert_eq!(blueprint.requirements.root_start_permits, 2);
        assert_eq!(blueprint.requirements.root_launch_authorities, 2);
        assert_eq!(blueprint.requirements.mapping_records, 6);
        assert_eq!(blueprint.requirements.memory_objects, 6);
        assert_eq!(blueprint.requirements.initial_handle_slots, 9);
        assert_eq!(blueprint.requirements.endpoint_objects, 1);
        assert_eq!(blueprint.requirements.immutable_image_pages, 6);
        assert_eq!(blueprint.requirements.private_image_pages, 0);
        assert_eq!(blueprint.requirements.zeroed_private_pages, 8);
        assert_eq!(blueprint.requirements.resident_pages(), 14);
        assert_ne!(blueprint.root(0).unwrap().root_image_plan_digest, [0; 32]);
        assert_ne!(blueprint.root(1).unwrap().root_image_bytes_digest, [0; 32]);
        let pm_source = materialization.root(0).unwrap();
        assert_eq!(pm_source.root_role_id, 0x10);
        assert_eq!(pm_source.blueprint, blueprint.root(0).unwrap());
        assert_eq!(pm_source.image_bytes, root_image_bytes(0xCC));
        assert_eq!(pm_source.image_plan.header().mapping_count, 3);
        assert_eq!(pm_source.initial_handles.header().entry_count, 5);
        let child_source = materialization.root(1).unwrap();
        assert_eq!(child_source.image_bytes, root_image_bytes(0xDD));
        assert_eq!(child_source.execution_context.root_role_id, 0x11);
        assert_eq!(child_source.initial_handles.header().entry_count, 4);
    }

    #[test]
    fn kernel_plan_must_reference_the_unique_kernel_image_object() {
        let mut bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let view = BootBundleView::parse(&bytes).unwrap();
        let plan_index = view.kernel_bootstrap_plan_object_index().unwrap();
        let plan_record =
            view.header().object_table_offset as usize + plan_index * BOOT_OBJECT_RECORD_BYTES;
        let plan = view.object(plan_index).unwrap();
        let plan_offset = plan.offset as usize;
        let plan_bytes = plan.bytes as usize;
        put_u32(&mut bytes, plan_offset + 36, 7);
        let digest = object_digest(
            BootObjectKind::KernelBootstrapPlan,
            &bytes[plan_offset..plan_offset + plan_bytes],
        );
        bytes[plan_record + 24..plan_record + 56].copy_from_slice(&digest);

        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        assert_eq!(
            verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap_err(),
            BootGenerationVerificationError::KernelImageObjectMismatch
        );
    }

    #[test]
    fn boot_memory_handoff_is_unique_non_pm_and_machine_approved() {
        let missing =
            semantic_bundle_with_handoffs(true, true, 0x11, [0xA5; 32], false, false, false, true);
        let authenticated = verify_authenticated_boot_bundle(&missing, receipt(&missing)).unwrap();
        assert_eq!(
            verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap_err(),
            BootGenerationVerificationError::MissingBootMemoryHandoff
        );

        let on_pm =
            semantic_bundle_with_handoffs(true, true, 0x11, [0xA5; 32], true, false, true, false);
        let authenticated = verify_authenticated_boot_bundle(&on_pm, receipt(&on_pm)).unwrap();
        assert_eq!(
            verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap_err(),
            BootGenerationVerificationError::InvalidBootMemoryHandoff { root_index: 0 }
        );

        let denied = TestBootRootPolicy {
            root_set: true,
            image: true,
            context: true,
            handle: true,
            endpoint_profile: Some(TEST_ENDPOINT_PROFILE),
            machine_facet_profile: Some(TEST_MACHINE_FACET_PROFILE),
            memory_handoff: false,
            launch_timeout_ticks: Some(100),
            initial_handle_deadline_window_ticks: Some(250),
            ..ALLOW_ROOTS
        };
        let valid = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&valid, receipt(&valid)).unwrap();
        assert_eq!(
            verify_boot_root_plans(authenticated, &denied).unwrap_err(),
            BootGenerationVerificationError::BootMemoryHandoffPolicyDenied { root_index: 1 }
        );
    }

    #[test]
    fn memory_control_is_unique_non_pm_and_colocated_with_the_handoff() {
        let missing =
            semantic_bundle_with_handoffs(true, true, 0x11, [0xA5; 32], false, true, false, false);
        let authenticated = verify_authenticated_boot_bundle(&missing, receipt(&missing)).unwrap();
        assert_eq!(
            verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap_err(),
            BootGenerationVerificationError::MissingMemoryControl
        );

        let on_pm =
            semantic_bundle_with_handoffs(true, true, 0x11, [0xA5; 32], false, true, true, false);
        let authenticated = verify_authenticated_boot_bundle(&on_pm, receipt(&on_pm)).unwrap();
        assert_eq!(
            verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap_err(),
            BootGenerationVerificationError::InvalidMemoryControl { root_index: 0 }
        );

        let valid = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&valid, receipt(&valid)).unwrap();
        assert!(verify_boot_root_plans(authenticated, &ALLOW_ROOTS).is_ok());
    }

    #[test]
    fn materialization_source_requires_the_exact_live_source_lease() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();

        let wrong_attempt =
            BootBundleSourceLeaseReceipt::new(9, 2, 4, bytes.len() as u64, bundle_digest(&bytes))
                .unwrap();
        assert_eq!(
            prepare_boot_generation_materialization(semantic, wrong_attempt).unwrap_err(),
            BootGenerationVerificationError::SourceLeaseAttemptMismatch
        );

        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let distinct_exact_source_epoch =
            BootBundleSourceLeaseReceipt::new(1, 2, 5, bytes.len() as u64, bundle_digest(&bytes))
                .unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, distinct_exact_source_epoch).unwrap();
        assert_eq!(source.source_lease().source_lease_epoch(), 5);
        let approval = source.initial_handle_approval(0, 0).unwrap();
        let root = source.root(0).unwrap();
        let root_blueprint = source.blueprint().root(0).unwrap();
        assert_eq!(approval.bundle_digest(), source.blueprint().bundle_digest);
        assert_eq!(approval.trust_policy_epoch(), 3);
        assert_eq!(approval.root_index(), 0);
        assert_eq!(approval.root_role(), root_blueprint.role);
        assert_eq!(
            approval.initial_handle_plan_digest(),
            root_blueprint.initial_handle_plan_digest
        );
        assert_eq!(approval.grant_policy_revision(), 1);
        assert_eq!(approval.handle_index(), 0);
        assert_eq!(approval.intent(), root.initial_handles.intent(0).unwrap());
        assert_eq!(approval.boot_attempt(), 1);
        assert_eq!(approval.physical_slot_generation(), 2);
        assert_eq!(approval.source_lease_epoch(), 5);
        assert_eq!(approval.deadline_window_ticks(), 250);
        assert_eq!(approval.endpoint_profile(), None);
        assert_eq!(approval.machine_facet_profile(), None);
        assert_eq!(
            source
                .initial_handle_approval(0, 2)
                .unwrap()
                .endpoint_profile(),
            Some(TEST_ENDPOINT_PROFILE)
        );
        assert_eq!(
            source
                .initial_handle_approval(0, 3)
                .unwrap()
                .machine_facet_profile(),
            Some(TEST_MACHINE_FACET_PROFILE)
        );
        assert_eq!(
            source
                .initial_handle_approval(0, 4)
                .unwrap()
                .machine_facet_profile(),
            Some(TEST_CLOCK_PROFILE)
        );

        let mut ledger = BootGenerationLedger::new();
        let materialization = ledger.begin(source).unwrap();
        let transaction_approval = materialization.initial_handle_approval(1, 2).unwrap();
        assert_eq!(transaction_approval.root_index(), 1);
        assert_eq!(transaction_approval.handle_index(), 2);
        assert_eq!(
            transaction_approval.intent().source_kind,
            BootHandleSourceKind::BootMemoryHandoff
        );
        assert_eq!(transaction_approval.deadline_window_ticks(), 250);
        assert_eq!(transaction_approval.endpoint_profile(), None);
        let control_approval = materialization.initial_handle_approval(1, 3).unwrap();
        assert_eq!(control_approval.root_index(), 1);
        assert_eq!(control_approval.handle_index(), 3);
        assert_eq!(
            control_approval.intent().source_kind,
            BootHandleSourceKind::MemoryControl
        );
        assert_eq!(control_approval.deadline_window_ticks(), 250);
        assert_eq!(control_approval.endpoint_profile(), None);
    }

    fn object(kind: HandleType, slot: u32) -> ObjectRef {
        ObjectRef::new(kind, slot, 1).unwrap()
    }

    struct DegradedBootEntropy;

    impl BootLayoutEntropySource for DegradedBootEntropy {
        fn decide(
            &mut self,
            _domain: BootLayoutDomain,
        ) -> Result<BootLayoutEntropyDecision, BootLayoutEntropyError> {
            Ok(BootLayoutEntropyDecision::DegradedNoEntropy)
        }
    }

    fn materializer<const OBJECTS: usize, const PAGES: usize, const IMPORT_PAGES: usize>(
        transaction: &BootGenerationMaterialization<'_, '_>,
    ) -> Result<BootRootMaterializer<OBJECTS, PAGES, IMPORT_PAGES>, BootMaterializerError> {
        let mut out = MaybeUninit::uninit();
        BootRootMaterializer::init_from_transaction(&mut out, transaction)?;
        // SAFETY: successful initialization writes every field in place.
        Ok(unsafe { out.assume_init() })
    }

    /// Keep the unusually large boot journal out of the default libtest worker stack.  This is
    /// an allocation choice for these adversarial tests only; production initialization still
    /// uses the in-place materializer path above.
    pub(crate) fn boxed_materializer<const OBJECTS: usize, const PAGES: usize, const IMPORT_PAGES: usize>(
        transaction: &BootGenerationMaterialization<'_, '_>,
    ) -> Result<Box<BootRootMaterializer<OBJECTS, PAGES, IMPORT_PAGES>>, BootMaterializerError>
    {
        let mut out = Box::<BootRootMaterializer<OBJECTS, PAGES, IMPORT_PAGES>>::new_uninit();
        BootRootMaterializer::init_from_transaction(out.as_mut(), transaction)?;
        // SAFETY: successful initialization writes every field in the allocated journal.
        Ok(unsafe { out.assume_init() })
    }

    fn root_layout(
        transaction: &BootGenerationMaterialization<'_, '_>,
        root_index: usize,
        address_space: AddressSpaceId,
    ) -> BootRootLayoutPlan {
        let blueprint = transaction.blueprint();
        let root = transaction.root(root_index).unwrap();
        let import_window_bytes = (root_index as u32 == blueprint.mm_root_index).then(|| {
            let exact_bytes = shared::boot_memory_import::expected_stream_words(
                blueprint.root_count as usize,
                blueprint.requirements.memory_objects as usize,
                blueprint.requirements.resident_pages() as usize,
                blueprint.bulk_buffer_window_count_total().unwrap(),
            )
            .unwrap() as u64
                * core::mem::size_of::<u64>() as u64;
            (exact_bytes + crate::vm::PAGE_SIZE - 1) & !(crate::vm::PAGE_SIZE - 1)
        });
        prepare_boot_root_layout(
            transaction.generation(),
            blueprint.bundle_digest,
            address_space,
            1,
            BootLayoutPolicy::new(0x0000_4000_0000, 0x0000_8000_0000, 0x100).unwrap(),
            import_window_bytes,
            root,
            &mut DegradedBootEntropy,
        )
        .unwrap()
    }

    type MaterializerAuth = StartCommitAuthority<2, 2, 2, 8, 2, 2, NoopPublication<2, 8>, 34>;
    type ThreeRootMaterializerAuth =
        StartCommitAuthority<3, 3, 3, 8, 3, 3, NoopPublication<3, 8>, 51>;
    type SmallMaterializerAuth = StartCommitAuthority<1, 1, 1, 8, 2, 2, NoopPublication<1, 8>, 34>;
    type MaterializerPages = ResidentPageAuthority<16, 1>;
    type ThreeRootMaterializerPages = ResidentPageAuthority<24, 1>;
    /// BootMaterializer 的 fault 参数固定为 production 布局 ceiling，因此这些 fixture
    /// 必须跟随 `MAX_LAYOUT_MAPPINGS`，而不是曾经的 raw 镜像尺寸 8。
    type TestFaultAuthority<const THREADS: usize, const ADDRESS_SPACES: usize> =
        FaultDispatchAuthority<THREADS, ADDRESS_SPACES, { crate::lifecycle::MAX_LAYOUT_MAPPINGS }>;

    struct FixtureBootMonotonic {
        calls: usize,
        result: Result<Deadline, BootMonotonicError>,
    }

    struct FixtureNoopDeviceGateway;

    impl DeviceGatewayTransport for FixtureNoopDeviceGateway {
        fn call(&mut self, _function: DeviceGatewayFunction, _args: [u64; 6]) -> [u64; 8] {
            let mut words = [0; 8];
            words[0] = DeviceGatewayStatus::WrongState as u64;
            words
        }
    }

    struct FixtureDmaWire {
        page: Rc<RefCell<[u8; DMA_CONTROL_PAGE_BYTES]>>,
        backing: DmaBackingPinId,
        binding: DmaDeviceBindingId,
        device_address: DmaDeviceAddress,
        backing_live: bool,
        binding_operation: Option<DeviceGatewayOperationId>,
        live_binding: bool,
    }

    struct FixtureInterruptWire {
        pending: Option<DeviceInterruptClaimGrant>,
        completed: Option<DeviceInterruptClaimGrant>,
    }

    struct FixtureBootDeviceGateway {
        calls: std::rc::Rc<std::cell::Cell<usize>>,
        physical: PhysicalDeviceId,
        lease: DeviceLeaseId,
        workspace: WorkspaceResourceIdentity,
        aperture: DeviceApertureId,
        mmio_operation: u64,
        dma: Option<FixtureDmaWire>,
        interrupt: Option<FixtureInterruptWire>,
    }

    impl FixtureBootDeviceGateway {
        fn new() -> (Self, std::rc::Rc<std::cell::Cell<usize>>) {
            let calls = std::rc::Rc::new(std::cell::Cell::new(0));
            (
                Self {
                    calls: calls.clone(),
                    physical: PhysicalDeviceId::new(1, 2).unwrap(),
                    lease: DeviceLeaseId::new(2, 3).unwrap(),
                    workspace: WorkspaceResourceIdentity::new(4, 5).unwrap(),
                    aperture: DeviceApertureId::new(4, 5).unwrap(),
                    mmio_operation: 0,
                    dma: None,
                    interrupt: None,
                },
                calls,
            )
        }

        fn with_interrupt() -> (Self, std::rc::Rc<std::cell::Cell<usize>>) {
            let (mut gateway, calls) = Self::new();
            let claim = DeviceInterruptClaimGrant::new(
                DeviceInterruptRouteId::new(1, 1).unwrap(),
                gateway.physical,
                gateway.lease,
                7,
                1,
                1,
            )
            .unwrap();
            gateway.interrupt = Some(FixtureInterruptWire {
                pending: Some(claim),
                completed: None,
            });
            (gateway, calls)
        }

        fn with_dma(
            page: Rc<RefCell<[u8; DMA_CONTROL_PAGE_BYTES]>>,
        ) -> (Self, std::rc::Rc<std::cell::Cell<usize>>) {
            let (mut gateway, calls) = Self::new();
            gateway.dma = Some(FixtureDmaWire {
                page,
                backing: DmaBackingPinId::new(3, 1).unwrap(),
                binding: DmaDeviceBindingId::new(4, 1).unwrap(),
                device_address: DmaDeviceAddress::new(0x9000_0000).unwrap(),
                backing_live: false,
                binding_operation: None,
                live_binding: false,
            });
            (gateway, calls)
        }

        fn header(&self) -> [u64; 8] {
            [
                DeviceGatewayStatus::Success as u64,
                self.lease.packed(),
                7,
                11,
                self.physical.packed(),
                self.workspace.packed(),
                DeviceClass::Block as u64 | ((DmaIsolation::NoIommuBounce as u64) << 16),
                shared::device_gateway::DEVICE_INTERFACE_REVISION as u64,
            ]
        }
    }

    impl FixtureBootDeviceGateway {
        fn dma_call(&mut self, function: DeviceGatewayFunction, args: [u64; 6]) -> [u64; 8] {
            let Some(dma) = self.dma.as_mut() else {
                let mut words = [0; 8];
                words[0] = DeviceGatewayStatus::WrongState as u64;
                return words;
            };
            match function {
                DeviceGatewayFunction::PrepareDmaBacking => {
                    let request = DmaBackingControlBlock::decode_page(&dma.page.borrow()).unwrap();
                    let response = if dma.backing_live {
                        request.committed_response(dma.backing).unwrap()
                    } else {
                        request.prepared_response(dma.backing).unwrap()
                    };
                    response.encode_page(&mut dma.page.borrow_mut());
                    [0; 8]
                }
                DeviceGatewayFunction::CommitDmaBacking => {
                    let request = DmaBackingControlBlock::decode_page(&dma.page.borrow()).unwrap();
                    dma.backing_live = true;
                    request
                        .committed_response(dma.backing)
                        .unwrap()
                        .encode_page(&mut dma.page.borrow_mut());
                    [0; 8]
                }
                DeviceGatewayFunction::AbortDmaBacking => {
                    let request = DmaBackingControlBlock::decode_page(&dma.page.borrow()).unwrap();
                    dma.backing_live = false;
                    request
                        .terminal_aborted_response(dma.backing)
                        .unwrap()
                        .encode_page(&mut dma.page.borrow_mut());
                    [0; 8]
                }
                DeviceGatewayFunction::PrepareDmaBinding => {
                    dma.binding_operation = Some(DeviceGatewayOperationId::new(args[5]).unwrap());
                    if dma.live_binding {
                        [
                            DeviceGatewayStatus::Success as u64,
                            dma.binding.packed(),
                            self.lease.packed(),
                            7,
                            dma.backing.packed(),
                            args[5],
                            dma.device_address.raw(),
                            0,
                        ]
                    } else {
                        [
                            DeviceGatewayStatus::Success as u64,
                            dma.binding.packed(),
                            0,
                            0,
                            0,
                            0,
                            0,
                            0,
                        ]
                    }
                }
                DeviceGatewayFunction::CommitDmaBinding => {
                    dma.live_binding = true;
                    [
                        DeviceGatewayStatus::Success as u64,
                        dma.binding.packed(),
                        self.lease.packed(),
                        7,
                        dma.backing.packed(),
                        dma.binding_operation.unwrap().raw(),
                        dma.device_address.raw(),
                        0,
                    ]
                }
                DeviceGatewayFunction::AbortDmaBinding => {
                    dma.live_binding = false;
                    [0; 8]
                }
                DeviceGatewayFunction::UnmapDmaBinding => {
                    assert_eq!(args[0], dma.binding.packed());
                    dma.live_binding = false;
                    [
                        DeviceGatewayStatus::Success as u64,
                        dma.binding.packed(),
                        self.lease.packed(),
                        7,
                        dma.backing.packed(),
                        dma.binding_operation.unwrap().raw(),
                        args[1],
                        0,
                    ]
                }
                DeviceGatewayFunction::ReleaseDmaBinding => [0; 8],
                _ => {
                    let mut words = [0; 8];
                    words[0] = DeviceGatewayStatus::WrongState as u64;
                    words
                }
            }
        }

        fn interrupt_call(&mut self, function: DeviceGatewayFunction, args: [u64; 6]) -> [u64; 8] {
            let Some(interrupt) = self.interrupt.as_mut() else {
                let mut words = [0; 8];
                words[0] = DeviceGatewayStatus::WrongState as u64;
                return words;
            };
            match function {
                DeviceGatewayFunction::ReadInterruptClaim => {
                    assert_eq!(args, [0; 6]);
                    let Some(claim) = interrupt.pending else {
                        let mut words = [0; 8];
                        words[0] = DeviceGatewayStatus::Busy as u64;
                        return words;
                    };
                    [
                        DeviceGatewayStatus::Success as u64,
                        claim.route().packed(),
                        claim.physical_device().packed(),
                        claim.lease().packed(),
                        claim.lease_epoch(),
                        claim.route_epoch(),
                        claim.claim_sequence(),
                        0,
                    ]
                }
                DeviceGatewayFunction::CompleteInterruptClaim => {
                    let claim = interrupt.pending.or(interrupt.completed).unwrap();
                    assert_eq!(
                        args,
                        [
                            claim.route().packed(),
                            claim.physical_device().packed(),
                            claim.lease().packed(),
                            claim.lease_epoch(),
                            claim.route_epoch(),
                            claim.claim_sequence(),
                        ]
                    );
                    if interrupt.pending == Some(claim) {
                        interrupt.pending = None;
                        interrupt.completed = Some(claim);
                    }
                    [0; 8]
                }
                _ => {
                    let mut words = [0; 8];
                    words[0] = DeviceGatewayStatus::WrongState as u64;
                    words
                }
            }
        }
    }

    impl DeviceGatewayTransport for FixtureBootDeviceGateway {
        fn call(&mut self, function: DeviceGatewayFunction, args: [u64; 6]) -> [u64; 8] {
            self.calls.set(self.calls.get() + 1);
            match function {
                DeviceGatewayFunction::ResolveResource => {
                    let mut words = [0; 8];
                    words[1] = self.physical.packed();
                    words[2] = 11;
                    words[3] = DeviceClass::Block as u64
                        | ((DmaIsolation::NoIommuBounce as u64) << 16)
                        | ((shared::device_gateway::DEVICE_INTERFACE_REVISION as u64) << 32);
                    words[4..8].copy_from_slice(&args[..4]);
                    words
                }
                DeviceGatewayFunction::PrepareLease => {
                    assert_eq!(args[0], self.physical.packed());
                    let mut words = [0; 8];
                    words[1] = self.lease.packed();
                    words
                }
                DeviceGatewayFunction::CommitLease | DeviceGatewayFunction::ReadLiveGrant => {
                    self.header()
                }
                DeviceGatewayFunction::ReadWindow => {
                    let mut words = [0; 8];
                    words[4] = 7;
                    if args[1] == 0 {
                        words[1] = 0;
                        words[2] = 2;
                        words[3] = 1;
                    }
                    words
                }
                DeviceGatewayFunction::AbortLease => [0; 8],
                DeviceGatewayFunction::BeginRevoke => [
                    DeviceGatewayStatus::Success as u64,
                    args[0],
                    args[1],
                    0,
                    0,
                    0,
                    0,
                    0,
                ],
                DeviceGatewayFunction::StopAndReleaseDevice => [
                    DeviceGatewayStatus::Success as u64,
                    args[0],
                    args[1],
                    args[2],
                    args[3],
                    args[4],
                    0,
                    0,
                ],
                DeviceGatewayFunction::PrepareMmio => {
                    assert_eq!(args[0], self.lease.packed());
                    self.mmio_operation = args[5];
                    [0, self.aperture.packed(), 0, 0, 0, 0, 0, 0]
                }
                DeviceGatewayFunction::CommitMmio => [
                    0,
                    self.aperture.packed(),
                    self.lease.packed(),
                    7,
                    self.workspace.packed(),
                    args[1],
                    0x2000_0000,
                    1 | (1u64 << 32),
                ],
                DeviceGatewayFunction::AbortMmio | DeviceGatewayFunction::ReleaseMmio => [0; 8],
                DeviceGatewayFunction::UnmapMmio => [
                    0,
                    self.aperture.packed(),
                    self.lease.packed(),
                    7,
                    self.mmio_operation,
                    args[1],
                    0,
                    0,
                ],
                DeviceGatewayFunction::PrepareDmaBacking
                | DeviceGatewayFunction::CommitDmaBacking
                | DeviceGatewayFunction::AbortDmaBacking
                | DeviceGatewayFunction::PrepareDmaBinding
                | DeviceGatewayFunction::CommitDmaBinding
                | DeviceGatewayFunction::AbortDmaBinding => self.dma_call(function, args),
                DeviceGatewayFunction::ReadInterruptClaim
                | DeviceGatewayFunction::CompleteInterruptClaim => {
                    self.interrupt_call(function, args)
                }
                DeviceGatewayFunction::QuiesceDevice
                | DeviceGatewayFunction::UnpinDmaBacking
                | DeviceGatewayFunction::ReleaseDmaBacking => {
                    let mut words = [0; 8];
                    words[0] = DeviceGatewayStatus::WrongState as u64;
                    words
                }
                DeviceGatewayFunction::UnmapDmaBinding
                | DeviceGatewayFunction::ReleaseDmaBinding => self.dma_call(function, args),
            }
        }
    }

    impl BootMonotonicSource for FixtureBootMonotonic {
        fn snapshot(&mut self) -> Result<Deadline, BootMonotonicError> {
            self.calls += 1;
            self.result
        }
    }

    pub(crate) struct FixtureBootResidentGateway {
        workspace: WorkspaceResourceIdentity,
        next_operation: u64,
        backing_calls: usize,
        content_calls: usize,
        scrub_calls: usize,
        abort_acquired_calls: usize,
        abort_import_acquired_calls: usize,
        import_window_bytes: Vec<u8>,
        wrong_page_binding_on_call: Option<usize>,
        fail_content_on_call: Option<usize>,
        fail_scrub_on_call: Option<usize>,
        retry_scrub_on_call: Option<usize>,
    }

    impl FixtureBootResidentGateway {
        pub(crate) const fn new() -> Self {
            Self {
                workspace: WorkspaceResourceIdentity::new(1, 1).unwrap(),
                next_operation: 1,
                backing_calls: 0,
                content_calls: 0,
                scrub_calls: 0,
                abort_acquired_calls: 0,
                abort_import_acquired_calls: 0,
                import_window_bytes: Vec::new(),
                wrong_page_binding_on_call: None,
                fail_content_on_call: None,
                fail_scrub_on_call: None,
                retry_scrub_on_call: None,
            }
        }

        fn for_workspace(workspace: WorkspaceResourceIdentity) -> Self {
            Self {
                workspace,
                ..Self::new()
            }
        }

        fn with_wrong_page_binding(call: usize) -> Self {
            Self {
                wrong_page_binding_on_call: Some(call),
                ..Self::new()
            }
        }

        fn with_scrub_failure(call: usize) -> Self {
            Self {
                fail_scrub_on_call: Some(call),
                ..Self::new()
            }
        }

        fn with_content_failure(call: usize) -> Self {
            Self {
                fail_content_on_call: Some(call),
                ..Self::new()
            }
        }

        fn take_operation(&mut self) -> u64 {
            let operation = self.next_operation;
            self.next_operation += 1;
            operation
        }
    }

    impl BootResidentGateway for FixtureBootResidentGateway {
        fn acquire_backing(
            &mut self,
            request: BootBackingRequest,
        ) -> Result<BootResidentBackingReceipt, KernelStatus> {
            self.backing_calls += 1;
            let operation = self.take_operation();
            let receipt_page = if self.wrong_page_binding_on_call == Some(self.backing_calls) {
                crate::vm::ResidentPageId::new(
                    request.page().slot_for_authority(),
                    request.page().generation_for_authority() + 1,
                )
                .ok_or(KernelStatus::InvalidDescriptor)?
            } else {
                request.page()
            };
            let gpa = 0x0000_0003_0000_0000
                + (u64::from(request.page().slot_for_authority()) + 1) * ROOT_PAGE_BYTES;
            BootResidentBackingReceipt::from_hivebase(
                request.identity(),
                receipt_page,
                request.workspace(),
                self.workspace,
                gpa,
                operation,
            )
            .ok_or(KernelStatus::InvalidDescriptor)
        }

        fn abort_acquired_backing(
            &mut self,
            _receipt: BootResidentBackingReceipt,
        ) -> Result<(), (KernelStatus, BootResidentBackingReceipt)> {
            self.abort_acquired_calls += 1;
            Ok(())
        }

        fn initialize_content(
            &mut self,
            request: BootContentRequest<'_>,
        ) -> Result<ResidentContentReceipt, KernelStatus> {
            self.content_calls += 1;
            if self.fail_content_on_call == Some(self.content_calls) {
                return Err(KernelStatus::WrongState);
            }
            let operation = self.take_operation();
            let mut hasher = blake3::Hasher::new();
            hasher.update(b"ScriptOS FixtureBootContent v1\0");
            hasher.update(request.source_bytes());
            hasher.update(&operation.to_le_bytes());
            let digest = *hasher.finalize().as_bytes();
            match request.policy() {
                BootResidentContentPolicy::CopySealed { source_bytes, .. } => {
                    if request.source_bytes().len() != source_bytes as usize {
                        return Err(KernelStatus::InvalidDescriptor);
                    }
                    ResidentContentReceipt::verified_immutable(
                        request.identity(),
                        request.page(),
                        request.backing_operation(),
                        request.object(),
                        request.object_page_index(),
                        request.policy(),
                        operation,
                        digest,
                        operation,
                    )
                    .ok_or(KernelStatus::InvalidDescriptor)
                }
                BootResidentContentPolicy::CopyPrivate { source_bytes, .. } => {
                    if request.source_bytes().len() != source_bytes as usize {
                        return Err(KernelStatus::InvalidDescriptor);
                    }
                    ResidentContentReceipt::owned_initialized(
                        request.identity(),
                        request.page(),
                        request.backing_operation(),
                        request.object(),
                        request.object_page_index(),
                        request.policy(),
                        operation,
                        digest,
                    )
                    .ok_or(KernelStatus::InvalidDescriptor)
                }
                BootResidentContentPolicy::ZeroPrivate => {
                    if !request.source_bytes().is_empty() {
                        return Err(KernelStatus::InvalidDescriptor);
                    }
                    ResidentContentReceipt::owned_initialized(
                        request.identity(),
                        request.page(),
                        request.backing_operation(),
                        request.object(),
                        request.object_page_index(),
                        request.policy(),
                        operation,
                        digest,
                    )
                    .ok_or(KernelStatus::InvalidDescriptor)
                }
            }
        }

        fn scrub_backing(
            &mut self,
            request: ResidentScrubRequest,
        ) -> Result<BootResidentScrubOutcome, KernelStatus> {
            self.scrub_calls += 1;
            if self.retry_scrub_on_call == Some(self.scrub_calls) {
                self.retry_scrub_on_call = None;
                return Ok(BootResidentScrubOutcome::Retry(
                    crate::boot_materializer::BootResidentScrubRetry::from_uncertain_transport(
                        request,
                    ),
                ));
            }
            if self.fail_scrub_on_call == Some(self.scrub_calls) {
                self.fail_scrub_on_call = None;
                return Err(KernelStatus::ProviderDead);
            }
            ScrubbedResidentReceipt::from_hivebase(request.page(), request.backing_operation())
                .ok_or(KernelStatus::InvalidDescriptor)
                .map(BootResidentScrubOutcome::Complete)
        }

        fn acquire_import_window_backing(
            &mut self,
            request: BootImportWindowPageRequest,
        ) -> Result<BootTransportBackingReceipt, KernelStatus> {
            let operation = self.take_operation();
            let gpa = 0x0000_0004_0000_0000
                + (u64::from(request.page().slot_for_authority()) + 1) * ROOT_PAGE_BYTES;
            BootTransportBackingReceipt::from_hivebase(
                request.identity(),
                request.page(),
                gpa,
                operation,
            )
            .ok_or(KernelStatus::InvalidDescriptor)
        }

        fn abort_acquired_import_window_backing(
            &mut self,
            receipt: BootTransportBackingReceipt,
        ) -> Result<(), (KernelStatus, BootTransportBackingReceipt)> {
            if receipt.operation() == 0 {
                return Err((KernelStatus::InvalidDescriptor, receipt));
            }
            self.abort_import_acquired_calls += 1;
            Ok(())
        }

        fn initialize_import_window_content(
            &mut self,
            request: BootImportWindowWriteRequest<'_>,
        ) -> Result<BootTransportContentReceipt, KernelStatus> {
            let operation = self.take_operation();
            let binding = request.binding();
            let mut hasher = blake3::Hasher::new();
            hasher.update(b"ScriptOS FixtureBootImportWindowPage v1\0");
            let start = usize::try_from(binding.byte_offset())
                .map_err(|_| KernelStatus::InvalidDescriptor)?;
            let end = start
                .checked_add(crate::vm::PAGE_SIZE as usize)
                .ok_or(KernelStatus::ResourceExhausted)?;
            if self.import_window_bytes.len() < end {
                self.import_window_bytes.resize(end, 0);
            }
            for offset in 0..crate::vm::PAGE_SIZE as usize {
                let byte = request.byte(offset)?;
                self.import_window_bytes[start + offset] = byte;
                hasher.update(&[byte]);
            }
            BootTransportContentReceipt::from_hivebase(
                binding.identity(),
                binding.page(),
                binding.backing_operation(),
                operation,
                *hasher.finalize().as_bytes(),
                operation,
            )
            .ok_or(KernelStatus::InvalidDescriptor)
        }

        fn seal_import_window(
            &mut self,
            request: BootImportWindowSealRequest,
        ) -> Result<BootImportWindowSealReceipt, KernelStatus> {
            let seal_epoch = self.take_operation();
            BootImportWindowSealReceipt::from_hivebase(
                request.binding_digest(),
                request.page_count(),
                request.transfer_digest(),
                seal_epoch,
            )
            .ok_or(KernelStatus::InvalidDescriptor)
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct FixtureImportIdentity {
        generation: BootGenerationId,
        transfer_digest: [u8; 32],
        operation_digest: [u8; 32],
        ready_contract_digest: [u8; 32],
        root_count: usize,
        object_count: usize,
        page_count: usize,
        bulk_window_count: usize,
    }

    struct FixtureBootMemoryImportGateway {
        fail_prepare: bool,
        prepare_calls: usize,
        commit_calls: usize,
        retire_calls: usize,
        staged: Option<FixtureImportIdentity>,
        committed: Option<FixtureImportIdentity>,
    }

    impl FixtureBootMemoryImportGateway {
        const fn new() -> Self {
            Self {
                fail_prepare: false,
                prepare_calls: 0,
                commit_calls: 0,
                retire_calls: 0,
                staged: None,
                committed: None,
            }
        }

        const fn failing() -> Self {
            Self {
                fail_prepare: true,
                ..Self::new()
            }
        }
    }

    impl BootMemoryImportGateway for FixtureBootMemoryImportGateway {
        fn prepare_import(
            &mut self,
            request: BootMemoryImportCommitRequest,
        ) -> Result<BootMemoryImportPrepareOutcome, KernelStatus> {
            self.prepare_calls += 1;
            if self.fail_prepare {
                return Ok(BootMemoryImportPrepareOutcome::unavailable_before_staging(
                    request,
                ));
            }
            let fact = request.fact();
            if fact.generation().raw() == 0
                || fact.mm_process().kind != HandleType::Process
                || fact.start().context.process != fact.mm_process()
                || fact.initial_handle_table().bytes() == [0; 32]
                || fact.registry_snapshot_digest() == [0; 32]
                || fact.transfer_digest() == [0; 32]
                || fact.import_operation_digest() == [0; 32]
                || fact.ready_contract_digest() == [0; 32]
                || request.root_count() == 0
                || request.object_count() == 0
                || request.resident_page_count() == 0
                || request.bulk_buffer_window_count() > request.object_count()
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let identity = FixtureImportIdentity {
                generation: fact.generation(),
                transfer_digest: fact.transfer_digest(),
                operation_digest: fact.import_operation_digest(),
                ready_contract_digest: fact.ready_contract_digest(),
                root_count: request.root_count() as usize,
                object_count: request.object_count() as usize,
                page_count: request.resident_page_count() as usize,
                bulk_window_count: request.bulk_buffer_window_count() as usize,
            };
            if self.staged.is_some() || self.committed.is_some() {
                return Err(KernelStatus::AlreadyCompleted);
            }
            self.staged = Some(identity);
            Ok(BootMemoryImportPrepareOutcome::Complete(
                PreparedBootMemoryImport::from_trusted_gateway(request),
            ))
        }

        fn commit_import(&mut self, prepared: PreparedBootMemoryImport) {
            let request = prepared.request();
            let fact = request.fact();
            let identity = FixtureImportIdentity {
                generation: fact.generation(),
                transfer_digest: fact.transfer_digest(),
                operation_digest: fact.import_operation_digest(),
                ready_contract_digest: fact.ready_contract_digest(),
                root_count: request.root_count() as usize,
                object_count: request.object_count() as usize,
                page_count: request.resident_page_count() as usize,
                bulk_window_count: request.bulk_buffer_window_count() as usize,
            };
            assert_eq!(self.staged, Some(identity));
            assert_eq!(self.committed, None);
            self.staged = None;
            self.committed = Some(identity);
            self.commit_calls += 1;
        }

        fn retire_import(&mut self, prepared: PreparedBootMemoryImport) {
            let request = prepared.request();
            let fact = request.fact();
            let identity = FixtureImportIdentity {
                generation: fact.generation(),
                transfer_digest: fact.transfer_digest(),
                operation_digest: fact.import_operation_digest(),
                ready_contract_digest: fact.ready_contract_digest(),
                root_count: request.root_count() as usize,
                object_count: request.object_count() as usize,
                page_count: request.resident_page_count() as usize,
                bulk_window_count: request.bulk_buffer_window_count() as usize,
            };
            assert_eq!(self.staged, Some(identity));
            self.staged = None;
            self.retire_calls += 1;
        }
    }

    fn reserve_fixture_capacity<
        const OBJECTS: usize,
        const PAGES: usize,
        const IMPORT_PAGES: usize,
        const AUTHORITIES: usize,
    >(
        materializer: &mut BootRootMaterializer<OBJECTS, PAGES, IMPORT_PAGES>,
        transaction: &BootGenerationMaterialization<'_, '_>,
        lifecycle: &mut StartCommitAuthority<2, 2, 2, 8, 2, AUTHORITIES, NoopPublication<2, 8>, 34>,
        resident: &mut MaterializerPages,
    ) -> (BootRootLayoutPlan, BootRootLayoutPlan) {
        let root0_space = lifecycle.address_space_begin().unwrap();
        let root0_layout = root_layout(
            transaction,
            0,
            AddressSpaceId::new(root0_space.slot, root0_space.generation).unwrap(),
        );
        let root1_space = lifecycle.address_space_begin().unwrap();
        let root1_layout = root_layout(
            transaction,
            1,
            AddressSpaceId::new(root1_space.slot, root1_space.generation).unwrap(),
        );
        materializer
            .reserve_root_lifecycle_capacity(transaction, 0, root0_space, lifecycle)
            .unwrap();
        materializer
            .reserve_root_lifecycle_capacity(transaction, 1, root1_space, lifecycle)
            .unwrap();
        materializer
            .reserve_root_capacity(
                transaction,
                0,
                &root0_layout,
                root0_space,
                lifecycle,
                resident,
            )
            .unwrap();
        materializer
            .reserve_root_capacity(
                transaction,
                1,
                &root1_layout,
                root1_space,
                lifecycle,
                resident,
            )
            .unwrap();
        (root0_layout, root1_layout)
    }

    fn advance_fixture_to_install_prepared<const AUTHORITIES: usize>(
        materializer: &mut BootRootMaterializer<6, 14, 2>,
        transaction: &BootGenerationMaterialization<'_, '_>,
        fault: &mut TestFaultAuthority<2, 2>,
        lifecycle: &mut StartCommitAuthority<2, 2, 2, 8, 2, AUTHORITIES, NoopPublication<2, 8>, 34>,
        resident: &mut MaterializerPages,
        gateway: &mut FixtureBootResidentGateway,
    ) -> (BootRootLayoutPlan, BootRootLayoutPlan) {
        let layouts = reserve_fixture_capacity(materializer, transaction, lifecycle, resident);
        for (index, layout) in [layouts.0, layouts.1].iter().enumerate() {
            let prepared = materializer
                .prepare_root(transaction, index, layout)
                .unwrap();
            materializer.commit_root(prepared).unwrap();
        }
        materializer.complete_object_registry().unwrap();
        materializer.prepare_mapping_records(lifecycle).unwrap();
        materializer.prepare_initial_view_tokens(fault).unwrap();
        while !materializer
            .materialize_next_backing(transaction, gateway, resident)
            .unwrap()
        {}
        while !materializer
            .prepare_next_page_install(transaction, lifecycle, fault, gateway, resident)
            .unwrap()
        {}
        layouts
    }

    fn advance_fixture_to_launch_drafts<const AUTHORITIES: usize>(
        materializer: &mut BootRootMaterializer<6, 14, 2>,
        transaction: &mut BootGenerationMaterialization<'_, '_>,
        fault: &mut TestFaultAuthority<2, 2>,
        lifecycle: &mut StartCommitAuthority<2, 2, 2, 8, 2, AUTHORITIES, NoopPublication<2, 8>, 34>,
        resident: &mut MaterializerPages,
        gateway: &mut FixtureBootResidentGateway,
    ) {
        let (root0_layout, root1_layout) =
            reserve_fixture_capacity(materializer, transaction, lifecycle, resident);
        for (index, layout) in [root0_layout, root1_layout].iter().enumerate() {
            let prepared = materializer
                .prepare_root(transaction, index, layout)
                .unwrap();
            materializer.commit_root(prepared).unwrap();
        }
        materializer.complete_object_registry().unwrap();
        materializer.prepare_mapping_records(lifecycle).unwrap();
        materializer.prepare_initial_view_tokens(fault).unwrap();
        while !materializer
            .materialize_next_backing(transaction, gateway, resident)
            .unwrap()
        {}
        while !materializer
            .prepare_next_page_install(transaction, lifecycle, fault, gateway, resident)
            .unwrap()
        {}
        materializer
            .publish_prepared_pages(transaction, lifecycle, fault, resident)
            .unwrap();
        assert_eq!(
            transaction.phase(),
            BootGenerationPhase::RootViewsUnpublished
        );
        while !materializer
            .materialize_next_import_window(transaction, lifecycle, gateway, resident)
            .unwrap()
        {}
        materializer.seal_published_layouts(lifecycle).unwrap();
        materializer
            .seal_root_launch_drafts(
                transaction,
                &mut FixtureBootMonotonic {
                    calls: 0,
                    result: Ok(Deadline::new(1_000, 9)),
                },
                lifecycle,
            )
            .unwrap();
    }

    fn advance_three_root_fixture_to_launch_drafts(
        materializer: &mut BootRootMaterializer<9, 21, 3>,
        transaction: &mut BootGenerationMaterialization<'_, '_>,
        fault: &mut TestFaultAuthority<3, 3>,
        lifecycle: &mut ThreeRootMaterializerAuth,
        resident: &mut ThreeRootMaterializerPages,
        gateway: &mut FixtureBootResidentGateway,
    ) {
        let mut layouts = [None; 3];
        let mut spaces = [None; 3];
        for root_index in 0..3 {
            let space = lifecycle.address_space_begin().unwrap();
            let address_space = AddressSpaceId::new(space.slot, space.generation).unwrap();
            let layout = root_layout(transaction, root_index, address_space);
            materializer
                .reserve_root_lifecycle_capacity(transaction, root_index, space, lifecycle)
                .unwrap();
            spaces[root_index] = Some(space);
            layouts[root_index] = Some(layout);
        }
        for root_index in 0..3 {
            materializer
                .reserve_root_capacity(
                    transaction,
                    root_index,
                    layouts[root_index].as_ref().unwrap(),
                    spaces[root_index].unwrap(),
                    lifecycle,
                    resident,
                )
                .unwrap();
        }
        for (root_index, layout) in layouts.iter().flatten().enumerate() {
            let prepared = materializer
                .prepare_root(transaction, root_index, layout)
                .unwrap();
            materializer.commit_root(prepared).unwrap();
        }
        materializer.complete_object_registry().unwrap();
        materializer.prepare_mapping_records(lifecycle).unwrap();
        materializer.prepare_initial_view_tokens(fault).unwrap();
        while !materializer
            .materialize_next_backing(transaction, gateway, resident)
            .unwrap()
        {}
        while !materializer
            .prepare_next_page_install(transaction, lifecycle, fault, gateway, resident)
            .unwrap()
        {}
        materializer
            .publish_prepared_pages(transaction, lifecycle, fault, resident)
            .unwrap();
        assert_eq!(
            transaction.phase(),
            BootGenerationPhase::RootViewsUnpublished
        );
        while !materializer
            .materialize_next_import_window(transaction, lifecycle, gateway, resident)
            .unwrap()
        {}
        materializer.seal_published_layouts(lifecycle).unwrap();
        materializer
            .seal_root_launch_drafts(
                transaction,
                &mut FixtureBootMonotonic {
                    calls: 0,
                    result: Ok(Deadline::new(1_000, 9)),
                },
                lifecycle,
            )
            .unwrap();
    }

    fn root_completion_slots(ledger: &BootGenerationLedger) -> [u32; 2] {
        core::array::from_fn(|root_index| {
            ledger
                .root_completion_record(root_index)
                .unwrap()
                .expect("rollback must retain every exact root completion")
                .process
                .slot
        })
    }

    fn sample_same_generation_second_draft_rollback_completions(
        bytes: &[u8],
    ) -> [CompletionRecord; 2] {
        let mut audit_invocations = InvocationArena::<4>::new();
        let authenticated = verify_authenticated_boot_bundle(bytes, receipt(bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = Box::new(boxed_materializer::<6, 14, 2>(&transaction).unwrap());
        let mut lifecycle = Box::new(MaterializerAuth::new(NoopPublication::<2, 8>::new()));
        let mut resident = Box::new(MaterializerPages::new(ResidentCapabilityKey::for_test()));
        let mut gateway = Box::new(FixtureBootResidentGateway::new());
        let mut fault = Box::new(TestFaultAuthority::<2, 2>::armed_for_test());
        advance_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut gateway,
        );

        let mut endpoint_arena = EndpointArena::<1, 4>::new();
        let mut endpoint_waits = WaitCore::<2, 2, 0>::new();
        let mut no_publication_capacity = PublicationPermitArena::<0>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        {
            let mut endpoint_authority =
                EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
            assert_eq!(
                materializer.prepare_initial_handle_producers(
                    &mut transaction,
                    &mut lifecycle,
                    &mut endpoint_authority,
                    &mut no_publication_capacity,
                    &mut handoff,
                    &mut memory_control,
                    &mut machine_facets,
                    &mut DeviceAuthority::<0, 0>::new(),
                    &mut audit_invocations,
                ),
                Err(BootMaterializerError::AuthorityRejected(
                    KernelStatus::ResourceExhausted
                ))
            );
        }
        transaction
            .rollback_published_pages(
                &mut materializer,
                &mut lifecycle,
                &mut fault,
                &mut *gateway,
                &mut ObjectAuthority::<0, 0>::new(),
                &mut WaitCore::<2, 0, 0>::new(),
                &mut resident,
            )
            .unwrap()
            .retired_receipt()
            .unwrap();
        assert_eq!(transaction.phase(), BootGenerationPhase::InventoryBound);

        let mut retry_materializer = boxed_materializer::<6, 14, 2>(&transaction).unwrap();
        let mut retry_gateway = FixtureBootResidentGateway::new();
        advance_fixture_to_launch_drafts(
            &mut retry_materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut retry_gateway,
        );
        let mut retry_endpoint_arena = EndpointArena::<1, 4>::new();
        let mut retry_endpoint_waits = WaitCore::<2, 2, 0>::new();
        let mut retry_no_publication_capacity = PublicationPermitArena::<0>::new();
        let mut retry_handoff = BootMemoryHandoffAuthority::new();
        let mut retry_memory_control = heap_memory_control();
        let mut retry_machine_facets = BootMachineFacetAuthority::new();
        {
            let mut retry_endpoint_authority =
                EndpointAuthority::new(&mut retry_endpoint_arena, &mut retry_endpoint_waits);
            assert_eq!(
                retry_materializer.prepare_initial_handle_producers(
                    &mut transaction,
                    &mut lifecycle,
                    &mut retry_endpoint_authority,
                    &mut retry_no_publication_capacity,
                    &mut retry_handoff,
                    &mut retry_memory_control,
                    &mut retry_machine_facets,
                    &mut DeviceAuthority::<0, 0>::new(),
                    &mut audit_invocations,
                ),
                Err(BootMaterializerError::AuthorityRejected(
                    KernelStatus::ResourceExhausted
                ))
            );
        }
        let _rollback = transaction
            .rollback_published_pages(
                &mut retry_materializer,
                &mut lifecycle,
                &mut fault,
                &mut retry_gateway,
                &mut ObjectAuthority::<0, 0>::new(),
                &mut WaitCore::<2, 0, 0>::new(),
                &mut resident,
            )
            .unwrap()
            .retired_receipt()
            .unwrap();
        assert_eq!(transaction.phase(), BootGenerationPhase::InventoryBound);
        core::array::from_fn(|root_index| {
            transaction
                .root_completion_record(root_index)
                .unwrap()
                .expect("same-generation sample must retain the second completion")
        })
    }

    fn retry_ledger_owned_rollback_slots(
        ledger: &mut BootGenerationLedger,
        bytes: &[u8],
        lifecycle: &mut MaterializerAuth,
        fault: &mut TestFaultAuthority<2, 2>,
        resident: &mut MaterializerPages,
    ) -> [u32; 2] {
        let mut audit_invocations = InvocationArena::<4>::new();
        let authenticated = verify_authenticated_boot_bundle(bytes, receipt(bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease_at(bytes, 5)).unwrap();
        let mut retry = ledger.begin(source).unwrap();
        bind_test_inventory(&mut retry);
        let mut retry_materializer = boxed_materializer::<6, 14, 2>(&retry).unwrap();
        let mut retry_gateway = FixtureBootResidentGateway::new();
        advance_fixture_to_launch_drafts(
            &mut retry_materializer,
            &mut retry,
            fault,
            lifecycle,
            resident,
            &mut retry_gateway,
        );
        let mut retry_endpoint_arena = EndpointArena::<1, 4>::new();
        let mut retry_endpoint_waits = WaitCore::<2, 2, 0>::new();
        let mut retry_publication_permits = PublicationPermitArena::<1>::new();
        let mut retry_handoff = BootMemoryHandoffAuthority::new();
        let mut retry_memory_control = heap_memory_control();
        let mut retry_machine_facets = BootMachineFacetAuthority::new();
        {
            let mut retry_endpoint_authority =
                EndpointAuthority::new(&mut retry_endpoint_arena, &mut retry_endpoint_waits);
            retry_materializer
                .prepare_initial_handle_producers(
                    &mut retry,
                    lifecycle,
                    &mut retry_endpoint_authority,
                    &mut retry_publication_permits,
                    &mut retry_handoff,
                    &mut retry_memory_control,
                    &mut retry_machine_facets,
                    &mut DeviceAuthority::<0, 0>::new(),
                    &mut audit_invocations,
                )
                .unwrap();
            retry_materializer
                .stage_prepared_initial_handles(
                    lifecycle,
                    &mut retry_endpoint_authority,
                    &mut retry_publication_permits,
                    &mut retry_handoff,
                    &mut retry_memory_control,
                    &mut retry_machine_facets,
                    &mut DeviceAuthority::<0, 0>::new(),
                    &mut audit_invocations,
                )
                .unwrap();
            retry_materializer
                .commit_resident_receipts(&mut retry)
                .unwrap();
            retry_materializer
                .abort_initial_handle_staging(
                    lifecycle,
                    &mut retry_endpoint_authority,
                    &mut retry_publication_permits,
                    &mut retry_handoff,
                    &mut retry_memory_control,
                    &mut retry_machine_facets,
                    &mut DeviceAuthority::<0, 0>::new(),
                    &mut audit_invocations,
                )
                .unwrap();
        }
        drop(retry);
        let rollback = retry_materializer
            .rollback_published_pages(
                Some(ledger),
                lifecycle,
                fault,
                &mut retry_gateway,
                &mut ObjectAuthority::<0, 0>::new(),
                &mut WaitCore::<2, 0, 0>::new(),
                resident,
            )
            .unwrap()
            .retired_receipt()
            .expect(
                "second generation ledger-owned rollback must retire the complete materializer",
            );
        assert_eq!(rollback.released_root_launches(), 2);
        root_completion_slots(ledger)
    }

    #[test]
    fn pm_first_composite_publishes_auxiliary_facts_before_ready_thread() {
        let mut audit_invocations = InvocationArena::<4>::new();
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        // The next slice transfers this still-live owner to SYSTEM MM. Keep it deliberately alive
        // after PM StartCommit so this test does not pretend that PM publication retires it.
        let mut materializer = ManuallyDrop::new(materializer::<6, 14, 2>(&transaction).unwrap());
        let mut lifecycle = MaterializerAuth::new(NoopPublication::<2, 8>::new());
        let mut resident = MaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
        advance_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut gateway,
        );

        let mut endpoint_arena = EndpointArena::<1, 4>::new();
        let mut endpoint_waits = WaitCore::<2, 2, 0>::new();
        let mut publication_permits = PublicationPermitArena::<1>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        let mut endpoint_authority =
            EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        materializer
            .prepare_initial_handle_producers(
                &mut transaction,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        assert_eq!(
            transaction.invocation_policies().unwrap().installed_sets(),
            1
        );
        assert_eq!(
            transaction.invocation_policies().unwrap().installed_rules(),
            1
        );
        let pm_process = materializer.initial_handle_object(0, 0).unwrap();
        let child_permit = materializer.initial_handle_object(0, 1).unwrap();
        let endpoint = materializer.initial_handle_object(0, 2).unwrap();
        let gateway_facet = materializer.initial_handle_object(0, 3).unwrap();
        let clock_facet = materializer.initial_handle_object(0, 4).unwrap();
        assert_eq!(child_permit.kind, HandleType::StartPermit);
        materializer
            .stage_prepared_initial_handles(
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        let resident_receipt = materializer
            .commit_resident_receipts(&mut transaction)
            .unwrap();
        drop(transaction);
        assert_eq!(ledger.phase(), BootGenerationPhase::SourceReleasePending);
        assert!(ledger.unpublished_root_leases_ready_for_rollback());
        acknowledge_exact_source(&mut ledger).unwrap();
        assert_eq!(ledger.phase(), BootGenerationPhase::RootsMaterialized);
        assert!(ledger.unpublished_root_leases_ready_for_rollback());
        ledger
            .root_start_plan_for_unpublished_rollback(0)
            .and_then(|plan| ledger.preflight_terminal_root_view_lease(plan))
            .expect(
                "rollback predicate must retain every root lease before late wait-facet arming",
            );
        assert_eq!(
            endpoint_authority.publication(endpoint),
            Err(KernelStatus::OperationDenied)
        );

        let fact = materializer
            .start_pm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                Deadline::new(1_001, 9),
            )
            .unwrap();
        assert_eq!(fact.process, pm_process);
        assert_eq!(ledger.phase(), BootGenerationPhase::Active);
        assert_eq!(ledger.health().unwrap().started_mask, 1);
        assert!(endpoint_authority.publication(endpoint).is_ok());
        assert_eq!(
            machine_facets.active_start_sequence(gateway_facet),
            Some(fact.start_commit_sequence)
        );
        assert_eq!(
            machine_facets.active_start_sequence(clock_facet),
            Some(fact.start_commit_sequence)
        );
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Prepared);
        let caller = lifecycle.sealed_caller(pm_process).unwrap();
        assert_eq!(caller.process, pm_process);
        assert_eq!(
            caller.issuer,
            PermitIssuer::BootServiceSet {
                generation: resident_receipt.generation(),
            }
        );
    }

    #[test]
    fn mm_start_waits_for_typed_pm_ready_then_arms_handoff_before_thread_ready() {
        let mut audit_invocations = InvocationArena::<4>::new();
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = materializer::<6, 14, 2>(&transaction).unwrap();
        let mut lifecycle = MaterializerAuth::new(NoopPublication::<2, 8>::new());
        let mut resident = MaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
        advance_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut gateway,
        );

        let mut endpoint_arena = EndpointArena::<1, 4>::new();
        let mut endpoint_waits = WaitCore::<2, 2, 1>::new();
        let mut publication_permits = PublicationPermitArena::<1>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        let mut endpoint_authority =
            EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        materializer
            .prepare_initial_handle_producers(
                &mut transaction,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        let pm_process = materializer.initial_handle_object(0, 0).unwrap();
        let mm_permit = materializer.initial_handle_object(0, 1).unwrap();
        let mm_process = materializer.initial_handle_object(1, 0).unwrap();
        let handoff_object = materializer.initial_handle_object(1, 2).unwrap();
        let memory_control_object = materializer.initial_handle_object(1, 3).unwrap();
        assert_eq!(handoff_object.kind, HandleType::BootMemoryHandoff);
        assert_eq!(memory_control_object.kind, HandleType::MemoryControl);
        materializer
            .stage_prepared_initial_handles(
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        assert_eq!(memory_control.phase(), MemoryControlPhase::Prepared);
        materializer
            .commit_resident_receipts(&mut transaction)
            .unwrap();
        drop(transaction);
        acknowledge_exact_source(&mut ledger).unwrap();

        let pm_fact = materializer
            .start_pm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                Deadline::new(1_001, 9),
            )
            .unwrap();
        assert_eq!(pm_fact.process, pm_process);
        let admission_before = (
            ledger.phase(),
            ledger.health(),
            endpoint_authority.wait_core_mut().registration_count(),
        );
        let stale_mm_permit = ObjectRef::new(
            HandleType::StartPermit,
            mm_permit.slot,
            mm_permit.generation + 1,
        )
        .unwrap();
        for wrong in [pm_process, stale_mm_permit] {
            assert!(matches!(
                ledger.preflight_permit_start_with_wait(
                    pm_process,
                    wrong,
                    endpoint_authority.wait_core_mut(),
                ),
                Err(BootGenerationLedgerError::InvalidRootReceipt)
            ));
            assert_eq!(
                (
                    ledger.phase(),
                    ledger.health(),
                    endpoint_authority.wait_core_mut().registration_count(),
                ),
                admission_before
            );
        }
        assert_eq!(
            materializer
                .start_mm(
                    &mut ledger,
                    &mut lifecycle,
                    &mut endpoint_authority,
                    &mut publication_permits,
                    &mut handoff,
                    &mut memory_control,
                    &mut machine_facets,
                    &mut DeviceAuthority::<0, 0>::new(),
                    &mut fault,
                    &mut resident,
                    mm_permit,
                    Deadline::new(1_001, 9),
                    &mut new_boot_start_scratch::<1>(),
                )
                .unwrap_err()
                .error(),
            BootMaterializerError::LedgerRejected(BootGenerationLedgerError::DependencyNotReady)
        );
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Prepared);
        assert_eq!(
            lifecycle.process_lifecycle(mm_process),
            Ok(ProcessLifecycle::Prepared)
        );

        let dependency_source = ledger
            .resolve_start_permit_wait_source(mm_permit, START_PERMIT_READY_COMMIT_ELIGIBLE)
            .unwrap();
        let waiter = ThreadKey::new(0, 1).unwrap();
        endpoint_authority
            .wait_core_mut()
            .bind_thread(waiter)
            .unwrap();
        let wait = match endpoint_authority
            .wait_core_mut()
            .prepare_wait(
                waiter,
                &[WaitSpec {
                    source: dependency_source,
                    interests: START_PERMIT_READY_COMMIT_ELIGIBLE,
                    observed_sequence: 0,
                    user_key: 0x51,
                }],
                Deadline::new(1_100, 9),
                Deadline::new(1_001, 9),
            )
            .unwrap()
        {
            WaitStart::Prepared(wait) => wait,
            WaitStart::Immediate(_) => panic!("dependency is not ready before PM Ready"),
        };
        assert_eq!(
            endpoint_authority
                .wait_core_mut()
                .commit_wait(wait, Deadline::new(1_001, 9))
                .unwrap(),
            WaitCommit::Waiting
        );

        let pm_ready = lifecycle.preflight_boot_root_ready(pm_process).unwrap();
        let ready_commit = ledger
            .record_root_ready_from_lifecycle_with_wait(
                pm_ready,
                [0xA6; 32],
                endpoint_authority.wait_core_mut(),
            )
            .unwrap();
        let health = *ready_commit.value();
        assert_eq!(ready_commit.wakes().as_slice(), &[wait]);
        let ready_result = endpoint_authority
            .wait_core_mut()
            .take_result(wait)
            .unwrap();
        assert_eq!(ready_result.status, KernelStatus::Success);
        assert_eq!(ready_result.user_key, 0x51);
        assert_eq!(ready_result.readiness_sequence, 1);
        assert_eq!(health.ready_mask, 0b01);
        let mm_commit = materializer
            .start_mm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<1>(),
            )
            .unwrap();
        assert!(mm_commit.wakes().as_slice().is_empty());
        let mm_fact = *mm_commit.value();
        assert_eq!(mm_fact.process, mm_process);
        assert_eq!(ledger.health().unwrap().started_mask, 0b11);
        assert_eq!(ledger.health().unwrap().ready_mask, 0b01);
        // Ready routing must classify only exact started roots in the Active generation: PM is
        // ordinary, MM is the handoff root, and an unrelated process is never guessed ordinary.
        assert_eq!(ledger.active_runtime_root_is_mm(pm_process), Ok(false));
        assert_eq!(ledger.active_runtime_root_is_mm(mm_process), Ok(true));
        assert_eq!(
            ledger.active_runtime_root_is_mm(ObjectRef::new(HandleType::Process, 99, 1).unwrap()),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            BootGenerationLedger::new().active_runtime_root_is_mm(pm_process),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Armed);
        assert_eq!(memory_control.phase(), MemoryControlPhase::Prepared);
        assert_eq!(
            memory_control.active_fact(memory_control_object, mm_fact),
            Err(KernelStatus::WrongState)
        );
        handoff.verify_armed(handoff_object, mm_fact).unwrap();
        assert_eq!(lifecycle.start_fact(mm_process).unwrap(), mm_fact);
        assert_eq!(
            materializer.describe_mm_import_window(&handoff, mm_fact, memory_control_object,),
            Err(BootMaterializerError::WrongTransaction)
        );
        let import_description = materializer
            .describe_mm_import_window(&handoff, mm_fact, handoff_object)
            .unwrap();

        let logical_words =
            u64::from_le_bytes(gateway.import_window_bytes[16..24].try_into().unwrap()) as usize;
        let exact_bytes = logical_words * core::mem::size_of::<u64>();
        assert_eq!(import_description.exact_bytes as usize, exact_bytes);
        assert_ne!(import_description.gva, 0);
        assert_eq!(
            import_description.schema_revision,
            shared::boot_memory_import::BOOT_MEMORY_IMPORT_STREAM_REVISION
        );
        assert!(gateway.import_window_bytes[exact_bytes..]
            .iter()
            .all(|byte| *byte == 0));
        let words: Vec<u64> = gateway.import_window_bytes[..exact_bytes]
            .chunks_exact(core::mem::size_of::<u64>())
            .map(|word| u64::from_le_bytes(word.try_into().unwrap()))
            .collect();
        let stream = BootMemoryImportStreamView::parse(&words).unwrap();
        assert_eq!(stream.header().root_count, 2);
        assert_eq!(stream.header().object_count, 6);
        assert_eq!(stream.header().resident_page_count, 14);
        assert_eq!(
            stream.root_payload(0).unwrap().len(),
            shared::boot_memory_import::BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS
        );
        assert_eq!(stream.object_payload(5).unwrap().len(), 52);
        assert_eq!(stream.page_payload(13).unwrap().len(), 24);
        #[cfg(feature = "c4-memory-import")]
        {
            let mut registry =
                scriptos_system_services::mm_registry::MmBootRegistry::<2, 6, 14>::new();
            registry.stage(stream).unwrap();
            assert_eq!(
                registry.header().unwrap().memory_policy,
                memory_policy_for_test()
            );
            for index in 0..2 {
                assert_eq!(
                    registry.root(index).unwrap().memory_limits,
                    memory_limits_for_test()
                );
            }
            assert_eq!(
                registry.header().unwrap().registry_digest,
                stream.header().registry_digest
            );
            assert_eq!(
                registry.phase(),
                scriptos_system_services::mm_registry::MmBootRegistryPhase::Candidate
            );
        }

        let mut no_exit_objects = ObjectAuthority::<0, 0>::new();
        assert_eq!(
            terminate_boot_root(
                &mut ledger,
                &mut lifecycle,
                &mut no_exit_objects,
                endpoint_authority.wait_core_mut(),
                mm_process,
                ExitOperationId::new(0x8A).unwrap(),
                TerminationCause::Fault,
                TerminationActor::Kernel,
                0,
            )
            .unwrap_err(),
            crate::boot_start::BootRootExitError::LedgerRejected(
                BootGenerationLedgerError::InvalidFailureFact
            )
        );
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Armed);
        assert_eq!(
            lifecycle.process_lifecycle(mm_process),
            Ok(ProcessLifecycle::Live)
        );
        // PM loss while it remains current is now a valid generation-D90 edge even after MM has
        // started. The dedicated PM-loss test below owns that terminal path; this test continues
        // the healthy MM import path and therefore must not commit it here.
        assert_eq!(memory_control.phase(), MemoryControlPhase::Prepared);
        assert_eq!(
            ledger.record_root_ready_from_lifecycle(
                lifecycle.preflight_boot_root_ready(mm_process).unwrap(),
                [0x73; 32],
            ),
            Err(BootGenerationLedgerError::InvalidReadyReceipt)
        );

        let health_before_wrong_mm_ready = ledger.health().unwrap();
        let mut wrong_digest_import = FixtureBootMemoryImportGateway::new();
        assert_eq!(
            materializer.commit_boot_memory_handoff_and_mm_ready_outcome(
                &mut ledger,
                &mut handoff,
                &mut memory_control,
                &mut wrong_digest_import,
                lifecycle.preflight_boot_root_ready(mm_process).unwrap(),
                &mut lifecycle,
                &mut gateway,
                &mut resident,
                endpoint_authority.wait_core_mut(),
                handoff_object,
                [0x74; 32],
                &mut MaybeUninit::uninit(),
            ),
            Err(BootMaterializerError::LedgerRejected(
                BootGenerationLedgerError::InvalidReadyReceipt
            ))
        );
        assert_eq!(wrong_digest_import.prepare_calls, 0);
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Armed);
        assert_eq!(memory_control.phase(), MemoryControlPhase::Prepared);
        assert_eq!(ledger.health().unwrap(), health_before_wrong_mm_ready);
        assert_eq!(ledger.mm_handoff_digest(), [0; 32]);
        assert_eq!(ledger.mm_memory_control_digest(), [0; 32]);

        let mut failed_import = FixtureBootMemoryImportGateway::failing();
        assert_eq!(
            materializer.commit_boot_memory_handoff_and_mm_ready_outcome(
                &mut ledger,
                &mut handoff,
                &mut memory_control,
                &mut failed_import,
                lifecycle.preflight_boot_root_ready(mm_process).unwrap(),
                &mut lifecycle,
                &mut gateway,
                &mut resident,
                endpoint_authority.wait_core_mut(),
                handoff_object,
                [0x73; 32],
                &mut MaybeUninit::uninit(),
            ),
            Ok(BootMaterializerCommitOutcome::Retry {
                stage: BootMaterializerRetryStage::ImportPrepare,
                status: KernelStatus::ResourceExhausted,
            })
        );
        assert_eq!(failed_import.prepare_calls, 1);
        assert_eq!(failed_import.commit_calls, 0);
        assert!(failed_import.staged.is_none());
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Armed);
        assert_eq!(memory_control.phase(), MemoryControlPhase::Prepared);
        assert_eq!(ledger.health().unwrap().ready_mask, 0b01);
        assert_eq!(ledger.mm_handoff_digest(), [0; 32]);
        assert_eq!(ledger.mm_memory_control_digest(), [0; 32]);
        assert!(materializer.record(0, 0).is_some());
        assert_eq!(
            observe_committed_boot_mm_ready(
                &ledger,
                &handoff,
                &memory_control,
                mm_fact,
                lifecycle.handles(mm_process).unwrap(),
                [0x73; 32],
            ),
            Err(KernelStatus::WrongState)
        );

        let mut import_gateway = FixtureBootMemoryImportGateway::new();
        gateway.retry_scrub_on_call = Some(gateway.scrub_calls + 1);
        assert_eq!(
            materializer.commit_boot_memory_handoff_and_mm_ready_outcome(
                &mut ledger,
                &mut handoff,
                &mut memory_control,
                &mut import_gateway,
                lifecycle.preflight_boot_root_ready(mm_process).unwrap(),
                &mut lifecycle,
                &mut gateway,
                &mut resident,
                endpoint_authority.wait_core_mut(),
                handoff_object,
                [0x73; 32],
                &mut MaybeUninit::uninit(),
            ),
            Ok(BootMaterializerCommitOutcome::Retry {
                stage: BootMaterializerRetryStage::ResidentScrub,
                status: KernelStatus::WouldBlock,
            })
        );
        assert_eq!(
            materializer.import_window_phase(),
            BootImportWindowPhase::Closing
        );
        assert_eq!(import_gateway.prepare_calls, 1);
        assert_eq!(import_gateway.commit_calls, 0);
        assert!(import_gateway.staged.is_some());
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Armed);
        assert_eq!(memory_control.phase(), MemoryControlPhase::Prepared);
        assert_eq!(ledger.health().unwrap().ready_mask, 0b01);
        assert_eq!(ledger.mm_memory_control_digest(), [0; 32]);

        let mut commit_output = MaybeUninit::uninit();
        let health_outcome = materializer
            .commit_boot_memory_handoff_and_mm_ready_outcome(
                &mut ledger,
                &mut handoff,
                &mut memory_control,
                &mut import_gateway,
                lifecycle.preflight_boot_root_ready(mm_process).unwrap(),
                &mut lifecycle,
                &mut gateway,
                &mut resident,
                endpoint_authority.wait_core_mut(),
                handoff_object,
                [0x73; 32],
                &mut commit_output,
            )
            .unwrap();
        assert_eq!(health_outcome, BootMaterializerCommitOutcome::Committed);
        let health = unsafe { commit_output.assume_init_ref() };
        assert!(health.wakes().as_slice().is_empty());
        assert_eq!(health.value().started_mask, 0b11);
        assert_eq!(health.value().ready_mask, 0b11);
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Committed);
        assert_eq!(
            handoff.current_revocation(handoff_object),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(import_gateway.prepare_calls, 1);
        assert_eq!(import_gateway.commit_calls, 1);
        assert!(import_gateway.staged.is_none());
        assert!(import_gateway.committed.is_some());
        assert_ne!(ledger.mm_handoff_digest(), [0; 32]);
        assert_ne!(ledger.mm_memory_control_digest(), [0; 32]);
        let committed = handoff.committed_fact(handoff_object).unwrap();
        let active_control = memory_control
            .active_fact(memory_control_object, committed.start())
            .unwrap();
        assert_eq!(memory_control.phase(), MemoryControlPhase::Active);
        assert_eq!(
            materializer.describe_mm_import_window(&handoff, mm_fact, handoff_object),
            Err(BootMaterializerError::WrongPhase)
        );
        assert_eq!(
            ledger.validate_active_memory_control(active_control),
            Ok(())
        );
        assert_eq!(
            handoff.verify_committed(handoff_object, committed),
            Ok(committed)
        );
        assert_eq!(
            ledger
                .observe_mm_handoff_ready(committed, active_control)
                .unwrap(),
            *health.value()
        );
        assert_eq!(
            observe_committed_boot_mm_ready(
                &ledger,
                &handoff,
                &memory_control,
                mm_fact,
                lifecycle.handles(mm_process).unwrap(),
                [0x73; 32],
            ),
            Ok(*health.value())
        );
        assert_eq!(
            observe_committed_boot_mm_ready(
                &ledger,
                &handoff,
                &memory_control,
                mm_fact,
                lifecycle.handles(mm_process).unwrap(),
                [0x74; 32],
            ),
            Err(KernelStatus::StalePermit)
        );
        let grant = GrantCeiling::new(
            GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0),
            RevocationStamp::new(0, 0),
        );
        let wrong_handoff = ObjectRef::new(
            HandleType::BootMemoryHandoff,
            handoff_object.slot,
            handoff_object.generation + 1,
        )
        .unwrap();
        let mut wrong_table = HandleTable::<2>::new();
        wrong_table.issue(wrong_handoff, grant).unwrap();
        wrong_table.issue(memory_control_object, grant).unwrap();
        assert_eq!(
            observe_committed_boot_mm_ready(
                &ledger,
                &handoff,
                &memory_control,
                mm_fact,
                &wrong_table,
                [0x73; 32],
            ),
            Err(KernelStatus::StaleHandle)
        );
        let mut wrong_start = mm_fact;
        wrong_start.start_commit_sequence += 1;
        assert_eq!(
            observe_committed_boot_mm_ready(
                &ledger,
                &handoff,
                &memory_control,
                wrong_start,
                lifecycle.handles(mm_process).unwrap(),
                [0x73; 32],
            ),
            Err(KernelStatus::StalePermit)
        );

        // Retired materializer cannot expose a shadow registry or re-enter import.
        assert_eq!(materializer.initial_handle_object(1, 2), None);
        assert_eq!(materializer.record(0, 0), None);
        assert_eq!(
            materializer.root_context(0),
            Err(BootMaterializerError::WrongPhase)
        );
        let mut empty_objects = ObjectAuthority::<0, 0>::new();
        let mut empty_waits = WaitCore::<2, 0, 0>::new();
        assert_eq!(
            materializer.rollback_published_pages(
                None,
                &mut lifecycle,
                &mut TestFaultAuthority::<2, 2>::unarmed(),
                &mut gateway,
                &mut empty_objects,
                &mut empty_waits,
                &mut resident,
            ),
            Err(BootMaterializerError::WrongPhase)
        );
        assert_eq!(
            materializer.commit_boot_memory_handoff_and_mm_ready_outcome(
                &mut ledger,
                &mut handoff,
                &mut memory_control,
                &mut import_gateway,
                lifecycle.preflight_boot_root_ready(mm_process).unwrap(),
                &mut lifecycle,
                &mut gateway,
                &mut resident,
                endpoint_authority.wait_core_mut(),
                handoff_object,
                [0x73; 32],
                &mut MaybeUninit::uninit(),
            ),
            Err(BootMaterializerError::WrongPhase)
        );
        assert_eq!(import_gateway.prepare_calls, 1);
    }

    #[test]
    fn mm_initialization_failure_is_bounded_nonterminal_diagnostic() {
        let mut audit_invocations = InvocationArena::<4>::new();
        let bytes = semantic_three_root_bundle();
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &THREE_ROOT_POLICY).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = ManuallyDrop::new(materializer::<9, 21, 3>(&transaction).unwrap());
        let mut lifecycle = heap_three_root_lifecycle();
        let mut resident = ThreeRootMaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut resident_gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<3, 3>::armed_for_test();
        advance_three_root_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut resident_gateway,
        );

        let mut endpoint_arena = EndpointArena::<2, 4>::new();
        let mut endpoint_waits = WaitCore::<3, 6, 2>::new();
        let mut publication_permits = PublicationPermitArena::<2>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        let mut endpoint_authority =
            EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        materializer
            .prepare_initial_handle_producers(
                &mut transaction,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        let pm_process = materializer.initial_handle_object(0, 0).unwrap();
        let mm_permit = materializer.initial_handle_object(0, 1).unwrap();
        let mm_process = materializer.initial_handle_object(1, 0).unwrap();
        let handoff_object = materializer.initial_handle_object(1, 2).unwrap();
        let wrong_handoff = materializer.initial_handle_object(0, 0).unwrap();
        materializer
            .stage_prepared_initial_handles(
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        materializer
            .commit_resident_receipts(&mut transaction)
            .unwrap();
        drop(transaction);
        acknowledge_exact_source(&mut ledger).unwrap();

        materializer
            .start_pm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                Deadline::new(1_001, 9),
            )
            .unwrap();
        let _ = ledger
            .record_root_ready_from_lifecycle_with_wait(
                lifecycle.preflight_boot_root_ready(pm_process).unwrap(),
                [0xA6; 32],
                endpoint_authority.wait_core_mut(),
            )
            .unwrap();
        let mm_start = *materializer
            .start_mm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<2>(),
            )
            .unwrap()
            .value();

        let health_before = ledger.health().unwrap();
        let mut diagnostic_clock = FixtureBootMonotonic {
            calls: 0,
            result: Ok(Deadline::new(1_010, 9)),
        };
        let first = materializer
            .record_mm_initialization_failure(
                &mut ledger,
                &handoff,
                &mut diagnostic_clock,
                lifecycle.preflight_boot_root_ready(mm_process).unwrap(),
                handoff_object,
                MmInitializationFailureStage::ImportWindowVerify,
                KernelStatus::InvalidDescriptor,
                [0xB2; 32],
            )
            .unwrap();
        assert_eq!(first.start(), mm_start);
        assert_eq!(first.handoff_object(), handoff_object);
        assert_eq!(first.retry_count(), 1);
        assert_eq!(first.first_observed_at(), Deadline::new(1_010, 9));
        assert_eq!(first.last_observed_at(), Deadline::new(1_010, 9));

        diagnostic_clock.result = Ok(Deadline::new(1_011, 9));
        let replay = materializer
            .record_mm_initialization_failure(
                &mut ledger,
                &handoff,
                &mut diagnostic_clock,
                lifecycle.preflight_boot_root_ready(mm_process).unwrap(),
                handoff_object,
                MmInitializationFailureStage::ImportWindowVerify,
                KernelStatus::InvalidDescriptor,
                [0xB2; 32],
            )
            .unwrap();
        assert_eq!(replay, first);

        diagnostic_clock.result = Ok(Deadline::new(1_012, 9));
        let latest = materializer
            .record_mm_initialization_failure(
                &mut ledger,
                &handoff,
                &mut diagnostic_clock,
                lifecycle.preflight_boot_root_ready(mm_process).unwrap(),
                handoff_object,
                MmInitializationFailureStage::CandidateRegistryBuild,
                KernelStatus::UnsupportedOperation,
                [0xB3; 32],
            )
            .unwrap();
        assert_eq!(latest.retry_count(), 2);
        assert_eq!(latest.first_observed_at(), first.first_observed_at());
        assert_eq!(latest.last_observed_at(), Deadline::new(1_012, 9));
        assert_eq!(
            latest.stage(),
            MmInitializationFailureStage::CandidateRegistryBuild
        );
        assert_eq!(latest.status(), KernelStatus::UnsupportedOperation);
        assert_eq!(latest.failure_digest(), [0xB3; 32]);
        assert_eq!(latest.generation(), health_before.generation);
        assert_eq!(latest.root_index(), 1);

        assert_eq!(ledger.phase(), BootGenerationPhase::Active);
        assert_eq!(ledger.health(), Some(health_before));
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Armed);
        assert_eq!(
            lifecycle.process_lifecycle(mm_process),
            Ok(ProcessLifecycle::Live)
        );
        assert_eq!(
            materializer.record_mm_initialization_failure(
                &mut ledger,
                &handoff,
                &mut diagnostic_clock,
                lifecycle.preflight_boot_root_ready(mm_process).unwrap(),
                wrong_handoff,
                MmInitializationFailureStage::EntryContract,
                KernelStatus::InvalidDescriptor,
                [0xB4; 32],
            ),
            Err(BootMaterializerError::WrongTransaction)
        );
        diagnostic_clock.result = Err(BootMonotonicError::Unavailable);
        assert_eq!(
            materializer.record_mm_initialization_failure(
                &mut ledger,
                &handoff,
                &mut diagnostic_clock,
                lifecycle.preflight_boot_root_ready(mm_process).unwrap(),
                handoff_object,
                MmInitializationFailureStage::EntryContract,
                KernelStatus::InvalidDescriptor,
                [0xB4; 32],
            ),
            Err(BootMaterializerError::ClockUnavailable)
        );
        diagnostic_clock.result = Ok(Deadline::new(1_009, 9));
        assert_eq!(
            materializer.record_mm_initialization_failure(
                &mut ledger,
                &handoff,
                &mut diagnostic_clock,
                lifecycle.preflight_boot_root_ready(mm_process).unwrap(),
                handoff_object,
                MmInitializationFailureStage::EntryContract,
                KernelStatus::InvalidDescriptor,
                [0xB4; 32],
            ),
            Err(BootMaterializerError::LedgerRejected(
                BootGenerationLedgerError::InvalidFailureFact
            ))
        );
        assert_eq!(ledger.mm_initialization_diagnostic(), Some(latest));
        diagnostic_clock.result = Ok(Deadline::new(1_013, 9));
        assert_eq!(
            materializer.record_mm_initialization_failure(
                &mut ledger,
                &handoff,
                &mut diagnostic_clock,
                lifecycle.preflight_boot_root_ready(mm_process).unwrap(),
                handoff_object,
                MmInitializationFailureStage::EntryContract,
                KernelStatus::Success,
                [0xB4; 32],
            ),
            Err(BootMaterializerError::LedgerRejected(
                BootGenerationLedgerError::InvalidFailureFact
            ))
        );

        let mut import_gateway = FixtureBootMemoryImportGateway::new();
        let _ = materializer
            .commit_boot_memory_handoff_and_mm_ready_outcome(
                &mut ledger,
                &mut handoff,
                &mut memory_control,
                &mut import_gateway,
                lifecycle.preflight_boot_root_ready(mm_process).unwrap(),
                &mut lifecycle,
                &mut resident_gateway,
                &mut resident,
                endpoint_authority.wait_core_mut(),
                handoff_object,
                [0x73; 32],
                &mut MaybeUninit::uninit(),
            )
            .unwrap();
        assert_eq!(ledger.mm_initialization_diagnostic(), Some(latest));
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Committed);
    }

    #[test]
    fn post_mm_root_start_uses_ledger_and_authority_owned_producer_sets() {
        let mut audit_invocations = InvocationArena::<4>::new();
        let bytes = semantic_three_root_bundle_with_options(false, true, false, false);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &THREE_ROOT_POLICY).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = ManuallyDrop::new(materializer::<9, 21, 3>(&transaction).unwrap());
        let mut lifecycle = heap_three_root_lifecycle();
        let mut resident = ThreeRootMaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut resident_gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<3, 3>::armed_for_test();
        advance_three_root_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut resident_gateway,
        );

        let mut endpoint_arena = EndpointArena::<3, 4>::new();
        let mut endpoint_waits = WaitCore::<3, 6, 2>::new();
        let mut publication_permits = PublicationPermitArena::<3>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        let mut endpoint_authority =
            EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        materializer
            .prepare_initial_handle_producers(
                &mut transaction,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        let pm_process = materializer.initial_handle_object(0, 0).unwrap();
        let mm_permit = materializer.initial_handle_object(0, 1).unwrap();
        let service_permit = materializer.initial_handle_object(0, 2).unwrap();
        let mm_process = materializer.initial_handle_object(1, 0).unwrap();
        let mm_endpoint = materializer.initial_handle_object(1, 4).unwrap();
        let mm_client = materializer.initial_handle_object(1, 1).unwrap();
        let handoff_object = materializer.initial_handle_object(1, 2).unwrap();
        let service_process = materializer.initial_handle_object(2, 0).unwrap();
        let service_endpoint = materializer.initial_handle_object(2, 1).unwrap();
        let service_clock = materializer.initial_handle_object(2, 2).unwrap();
        materializer
            .stage_prepared_initial_handles(
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        materializer
            .commit_resident_receipts(&mut transaction)
            .unwrap();
        drop(transaction);
        acknowledge_exact_source(&mut ledger).unwrap();

        materializer
            .start_pm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                Deadline::new(1_001, 9),
            )
            .unwrap();
        let pm_ready = ledger
            .record_root_ready_from_lifecycle_with_wait(
                lifecycle.preflight_boot_root_ready(pm_process).unwrap(),
                [0xA6; 32],
                endpoint_authority.wait_core_mut(),
            )
            .unwrap();
        assert!(pm_ready.wakes().as_slice().is_empty());
        let wrong_root_before = (
            ledger.phase(),
            ledger.health(),
            endpoint_authority.wait_core_mut().registration_count(),
        );
        assert!(matches!(
            ledger.preflight_permit_start_with_wait(
                pm_process,
                service_permit,
                endpoint_authority.wait_core_mut(),
            ),
            Err(BootGenerationLedgerError::DependencyNotReady)
        ));
        assert_eq!(
            (
                ledger.phase(),
                ledger.health(),
                endpoint_authority.wait_core_mut().registration_count(),
            ),
            wrong_root_before
        );
        let mm_started = materializer
            .start_mm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<3>(),
            )
            .unwrap();
        assert!(mm_started.wakes().as_slice().is_empty());
        assert_eq!(ledger.health().unwrap().started_mask, 0b011);
        assert_eq!(ledger.health().unwrap().ready_mask, 0b001);
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Armed);
        assert_eq!(memory_control.phase(), MemoryControlPhase::Prepared);
        let mut import_gateway = FixtureBootMemoryImportGateway::new();
        let mut commit_output = MaybeUninit::uninit();
        let mm_ready_outcome = materializer
            .commit_boot_memory_handoff_and_mm_ready_outcome(
                &mut ledger,
                &mut handoff,
                &mut memory_control,
                &mut import_gateway,
                lifecycle.preflight_boot_root_ready(mm_process).unwrap(),
                &mut lifecycle,
                &mut resident_gateway,
                &mut resident,
                endpoint_authority.wait_core_mut(),
                handoff_object,
                [0x73; 32],
                &mut commit_output,
            )
            .unwrap();
        assert_eq!(mm_ready_outcome, BootMaterializerCommitOutcome::Committed);
        let mm_ready = unsafe { commit_output.assume_init_ref() };
        assert!(mm_ready.wakes().as_slice().is_empty());
        assert_eq!(materializer.initial_handle_object(2, 0), None);
        assert_eq!(ledger.health().unwrap().started_mask, 0b011);
        assert_eq!(ledger.health().unwrap().ready_mask, 0b011);

        let service_source = ledger
            .resolve_start_permit_wait_source(service_permit, START_PERMIT_READY_TERMINAL)
            .unwrap();
        let (service_sequence, service_readiness) = endpoint_authority
            .wait_core_mut()
            .source_snapshot(service_source)
            .unwrap();
        assert_eq!(service_readiness & START_PERMIT_READY_TERMINAL, 0);
        let pm_fact = lifecycle.start_fact(pm_process).unwrap();
        let service_observer =
            ThreadKey::new(pm_fact.thread.slot, pm_fact.thread.generation).unwrap();
        endpoint_authority
            .wait_core_mut()
            .bind_thread(service_observer)
            .unwrap();
        let service_wait = match endpoint_authority
            .wait_core_mut()
            .prepare_wait(
                service_observer,
                &[WaitSpec {
                    source: service_source,
                    interests: START_PERMIT_READY_TERMINAL,
                    observed_sequence: service_sequence,
                    user_key: 0xC4,
                }],
                Deadline::new(1_100, 9),
                Deadline::new(1_001, 9),
            )
            .unwrap()
        {
            WaitStart::Prepared(wait) => wait,
            WaitStart::Immediate(_) => panic!("an unstarted root is not terminal"),
        };
        assert_eq!(
            endpoint_authority
                .wait_core_mut()
                .commit_wait(service_wait, Deadline::new(1_001, 9)),
            Ok(WaitCommit::Waiting)
        );

        let mut device_operations = ledger.issue_device_gateway_operations().unwrap();
        let (started, device_started) = start_post_mm_root(
            &mut ledger,
            &mut lifecycle,
            &mut endpoint_authority,
            &mut publication_permits,
            &mut handoff,
            &mut audit_invocations,
            &mut machine_facets,
            &mut DeviceAuthority::<0, 0>::new(),
            &mut fault,
            &mut resident,
            &mut device_operations,
            &mut DeviceGatewaySession::new(FixtureNoopDeviceGateway),
            pm_process,
            service_permit,
            Deadline::new(1_001, 9),
            &mut new_boot_start_scratch::<3>(),
        )
        .unwrap();
        assert!(!device_started);
        assert_eq!(started.wakes().as_slice(), &[service_wait]);
        assert_eq!(started.value().process, service_process);
        assert_eq!(ledger.health().unwrap().started_mask, 0b111);
        let (terminal_sequence, terminal_readiness) = endpoint_authority
            .wait_core_mut()
            .source_snapshot(service_source)
            .unwrap();
        assert_eq!(terminal_sequence, u64::MAX);
        assert_eq!(terminal_readiness, START_PERMIT_READY_TERMINAL);
        let terminal_observation = endpoint_authority
            .wait_core_mut()
            .take_result(service_wait)
            .unwrap();
        assert_eq!(terminal_observation.status, KernelStatus::Success);
        assert_eq!(terminal_observation.readiness_sequence, terminal_sequence);
        assert_eq!(terminal_observation.readiness, START_PERMIT_READY_TERMINAL);
        assert!(endpoint_authority.publication(service_endpoint).is_ok());
        assert_eq!(
            machine_facets.active_start_sequence(service_clock),
            Some(started.value().start_commit_sequence)
        );
        assert_eq!(lifecycle.start_fact(service_process), Ok(*started.value()));

        let repeated_ledger_before = ledger.health().unwrap();
        let repeated_table_before = lifecycle
            .initial_handle_table_snapshot(service_process)
            .unwrap();
        let repeated_source_before = endpoint_authority
            .wait_core_mut()
            .source_snapshot(service_source)
            .unwrap();
        let repeated_endpoint_before = endpoint_authority.current_revocation(service_endpoint);
        let repeated_machine_before = machine_facets.current_revocation(service_clock);
        let repeated = start_post_mm_root(
            &mut ledger,
            &mut lifecycle,
            &mut endpoint_authority,
            &mut publication_permits,
            &mut handoff,
            &mut audit_invocations,
            &mut machine_facets,
            &mut DeviceAuthority::<0, 0>::new(),
            &mut fault,
            &mut resident,
            &mut device_operations,
            &mut DeviceGatewaySession::new(FixtureNoopDeviceGateway),
            pm_process,
            service_permit,
            Deadline::new(1_001, 9),
            &mut new_boot_start_scratch::<3>(),
        )
        .unwrap_err();
        assert_eq!(
            repeated.error(),
            crate::boot_start::BootRootStartError::LedgerRejected(
                BootGenerationLedgerError::RootAlreadyStarted
            )
        );
        assert!(repeated.wakes().as_slice().is_empty());
        assert_eq!(ledger.health().unwrap(), repeated_ledger_before);
        assert_eq!(
            lifecycle.initial_handle_table_snapshot(service_process),
            Ok(repeated_table_before)
        );
        assert_eq!(
            endpoint_authority
                .wait_core_mut()
                .source_snapshot(service_source),
            Ok(repeated_source_before)
        );
        assert_eq!(
            endpoint_authority.current_revocation(service_endpoint),
            repeated_endpoint_before
        );
        assert_eq!(
            machine_facets.current_revocation(service_clock),
            repeated_machine_before
        );

        let service_thread = ThreadKey::new(
            started.value().thread.slot,
            started.value().thread.generation,
        )
        .unwrap();
        let mm_thread = ThreadKey::new(
            mm_started.value().thread.slot,
            mm_started.value().thread.generation,
        )
        .unwrap();
        endpoint_authority
            .wait_core_mut()
            .bind_thread(service_thread)
            .unwrap();
        endpoint_authority
            .wait_core_mut()
            .bind_thread(mm_thread)
            .unwrap();

        // The ordinary loss adapter admits the same Active root without mutating any arena.
        // A WaitCore drift after prepare must then fail the final composite gate before ledger,
        // lifecycle, provider metadata or the already-drifted wait state changes again.
        let active_loss = prepare_ordinary_boot_root_exit_d90(
            &ledger,
            &lifecycle,
            &endpoint_authority,
            &fault,
            service_process,
            ExitOperationId::new(0x9D).unwrap(),
            TerminationCause::Fault,
            TerminationActor::Kernel,
            0xD90,
        )
        .unwrap();
        assert!(!active_loss.is_replay());
        assert_eq!(active_loss.root().process(), service_process);
        let drift_source = endpoint_authority.wait_core_mut().create_source().unwrap();
        let drift_wait = match endpoint_authority
            .wait_core_mut()
            .prepare_wait(
                service_thread,
                &[WaitSpec {
                    source: drift_source,
                    interests: 1,
                    observed_sequence: 0,
                    user_key: 0xD90,
                }],
                Deadline::new(1_100, 9),
                Deadline::new(1_001, 9),
            )
            .unwrap()
        {
            WaitStart::Prepared(wait) => wait,
            WaitStart::Immediate(_) => panic!("fresh drift source cannot be ready"),
        };
        let before_rejected_commit = (
            ledger.phase(),
            ledger.health(),
            lifecycle.process_lifecycle(service_process),
            fault.address_space_fault_phase(started.value().address_space),
            endpoint_authority.endpoint_epoch(service_endpoint),
            endpoint_authority.wait_core().source_snapshot(drift_source),
            endpoint_authority.wait_core().registration_count(),
        );
        assert_eq!(
            commit_ordinary_boot_root_d90(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut fault,
                active_loss,
            ),
            Err(crate::boot_start::BootRootExitError::AuthorityRejected(
                KernelStatus::StalePermit
            ))
        );
        assert_eq!(
            (
                ledger.phase(),
                ledger.health(),
                lifecycle.process_lifecycle(service_process),
                fault.address_space_fault_phase(started.value().address_space),
                endpoint_authority.endpoint_epoch(service_endpoint),
                endpoint_authority.wait_core().source_snapshot(drift_source),
                endpoint_authority.wait_core().registration_count(),
            ),
            before_rejected_commit
        );
        assert!(!endpoint_authority
            .wait_core_mut()
            .cancel_wait(drift_wait, CancelCause::Cancelled)
            .unwrap());
        assert_eq!(
            endpoint_authority
                .wait_core_mut()
                .take_result(drift_wait)
                .unwrap()
                .status,
            KernelStatus::Cancelled
        );
        assert!(endpoint_authority
            .wait_core_mut()
            .destroy_source(drift_source)
            .unwrap()
            .as_slice()
            .is_empty());

        let mut no_child_objects = ObjectAuthority::<0, 0>::new();
        assert_eq!(
            terminate_boot_root_ready_failed(
                &mut ledger,
                &mut lifecycle,
                &mut no_child_objects,
                endpoint_authority.wait_core_mut(),
                pm_process,
                ExitOperationId::new(0x9F).unwrap(),
                1,
                [0x91; 32],
            )
            .unwrap_err(),
            crate::boot_start::BootRootExitError::LedgerRejected(
                BootGenerationLedgerError::InvalidFailureFact
            )
        );
        assert_eq!(
            terminate_boot_root_ready_failed(
                &mut ledger,
                &mut lifecycle,
                &mut no_child_objects,
                endpoint_authority.wait_core_mut(),
                mm_process,
                ExitOperationId::new(0xA0).unwrap(),
                2,
                [0x92; 32],
            )
            .unwrap_err(),
            crate::boot_start::BootRootExitError::LedgerRejected(
                BootGenerationLedgerError::InvalidFailureFact
            )
        );
        assert_eq!(
            lifecycle.process_lifecycle(pm_process),
            Ok(ProcessLifecycle::Live)
        );
        assert_eq!(
            lifecycle.process_lifecycle(mm_process),
            Ok(ProcessLifecycle::Live)
        );
        assert_eq!(
            lifecycle.declare_exit_with_objects(
                service_process,
                ExitOperationId::new(0xA1).unwrap(),
                TerminationCause::Fault,
                TerminationActor::Kernel,
                0xDEAD,
                &mut no_child_objects,
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            terminate_boot_root(
                &mut ledger,
                &mut lifecycle,
                &mut no_child_objects,
                endpoint_authority.wait_core_mut(),
                service_process,
                ExitOperationId::new(0xA2).unwrap(),
                TerminationCause::InitializationFailed,
                TerminationActor::ProcessSelf,
                0xDEAD,
            )
            .unwrap_err(),
            crate::boot_start::BootRootExitError::AuthorityRejected(
                KernelStatus::InvalidDescriptor
            )
        );
        assert_eq!(
            terminate_boot_root_ready_failed(
                &mut ledger,
                &mut lifecycle,
                &mut no_child_objects,
                endpoint_authority.wait_core_mut(),
                service_process,
                ExitOperationId::new(0xA2).unwrap(),
                0xDEAD,
                [0; 32],
            )
            .unwrap_err(),
            crate::boot_start::BootRootExitError::LedgerRejected(
                BootGenerationLedgerError::InvalidFailureFact
            )
        );
        let service_d90 = prepare_ordinary_boot_root_ready_failed_d90(
            &ledger,
            &lifecycle,
            &endpoint_authority,
            &fault,
            service_process,
            ExitOperationId::new(0xA2).unwrap(),
            0xDEAD,
            [0xAD; 32],
        )
        .unwrap();
        assert!(!service_d90.is_replay());
        assert_eq!(service_d90.root().process(), service_process);
        assert_eq!(service_d90.threads(), &[service_thread]);
        assert!(service_d90.wait_preview().as_slice().is_empty());
        assert_eq!(
            service_d90.expected_fact().cause,
            TerminationCause::InitializationFailed
        );
        let service_endpoint_epoch = endpoint_authority.endpoint_epoch(service_endpoint).unwrap();
        let service_lost = commit_ordinary_boot_root_d90(
            &mut ledger,
            &mut lifecycle,
            &mut endpoint_authority,
            &mut fault,
            service_d90,
        )
        .unwrap();
        assert!(service_lost.wakes().as_slice().is_empty());
        assert_eq!(service_lost.value().process, service_process);
        assert_eq!(
            lifecycle.process_lifecycle(service_process),
            Ok(ProcessLifecycle::ExitPending)
        );
        assert_eq!(
            ledger.health().unwrap().unhealthy,
            Some(
                crate::boot_generation_ledger::BootGenerationFirstFailure::Root {
                    root_index: 2,
                    reason: BootGenerationUnhealthyReason::RootReadyFailed
                }
            )
        );
        assert_eq!(
            service_lost.value().cause,
            TerminationCause::InitializationFailed
        );
        assert_eq!(service_lost.value().actor, TerminationActor::ProcessSelf);
        assert_eq!(
            endpoint_authority.endpoint_epoch(service_endpoint),
            Ok(service_endpoint_epoch + 1)
        );
        assert_eq!(
            endpoint_authority.publication(service_endpoint),
            Err(KernelStatus::ProviderDead)
        );
        let repeated_service_d90 = prepare_ordinary_boot_root_ready_failed_d90(
            &ledger,
            &lifecycle,
            &endpoint_authority,
            &fault,
            service_process,
            ExitOperationId::new(0xA2).unwrap(),
            0xDEAD,
            [0xAD; 32],
        )
        .unwrap();
        assert!(repeated_service_d90.is_replay());
        assert!(repeated_service_d90.wait_preview().as_slice().is_empty());
        let repeated_service_loss = commit_ordinary_boot_root_d90(
            &mut ledger,
            &mut lifecycle,
            &mut endpoint_authority,
            &mut fault,
            repeated_service_d90,
        )
        .unwrap();
        assert_eq!(repeated_service_loss.value(), service_lost.value());
        assert!(repeated_service_loss.wakes().as_slice().is_empty());
        assert_eq!(
            endpoint_authority.endpoint_epoch(service_endpoint),
            Ok(service_endpoint_epoch + 1)
        );
        assert_eq!(
            terminate_boot_root_ready_failed(
                &mut ledger,
                &mut lifecycle,
                &mut no_child_objects,
                endpoint_authority.wait_core_mut(),
                service_process,
                ExitOperationId::new(0xA4).unwrap(),
                0xDEAD,
                [0xAD; 32],
            )
            .unwrap_err(),
            crate::boot_start::BootRootExitError::AuthorityRejected(KernelStatus::AlreadyCompleted)
        );
        assert_eq!(
            terminate_boot_root_ready_failed(
                &mut ledger,
                &mut lifecycle,
                &mut no_child_objects,
                endpoint_authority.wait_core_mut(),
                service_process,
                ExitOperationId::new(0xA2).unwrap(),
                0xDEAD,
                [0xBC; 32],
            )
            .unwrap_err(),
            crate::boot_start::BootRootExitError::LedgerRejected(
                BootGenerationLedgerError::InvalidFailureFact
            )
        );
        // Provider routing closes in the D90 linearization. Queued Invocation reclaim and the
        // machine-facet tail remain later typed work and are not forged by generation health.
        assert_eq!(
            endpoint_authority.publication(service_endpoint),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(
            machine_facets.active_start_sequence(service_clock),
            Some(started.value().start_commit_sequence)
        );

        assert_eq!(
            terminate_boot_root(
                &mut ledger,
                &mut lifecycle,
                &mut no_child_objects,
                endpoint_authority.wait_core_mut(),
                mm_process,
                ExitOperationId::new(0xA3).unwrap(),
                TerminationCause::Killed,
                TerminationActor::AuthorizedController,
                0,
            )
            .unwrap_err(),
            crate::boot_start::BootRootExitError::LedgerRejected(
                BootGenerationLedgerError::InvalidFailureFact
            )
        );
        assert_eq!(memory_control.phase(), MemoryControlPhase::Active);

        let mm_epoch = endpoint_authority.endpoint_epoch(mm_endpoint).unwrap();
        let mm_health = ledger.health().unwrap();
        let mm_plan = crate::boot_start::prepare_boot_mm_exit_d90(
            &ledger,
            &lifecycle,
            &memory_control,
            &no_child_objects,
            &handoff,
            &endpoint_authority,
            &fault,
            mm_process,
            ExitOperationId::new(0xA3).unwrap(),
            TerminationCause::Killed,
            TerminationActor::AuthorizedController,
            0,
        )
        .unwrap();
        assert_eq!(memory_control.phase(), MemoryControlPhase::Active);
        assert_eq!(ledger.health().unwrap(), mm_health);
        assert_eq!(
            lifecycle.process_lifecycle(mm_process),
            Ok(ProcessLifecycle::Live)
        );
        assert_eq!(
            fault.address_space_fault_phase(mm_started.value().address_space),
            Ok(AddressSpaceFaultPhase::Published)
        );
        assert_eq!(endpoint_authority.endpoint_epoch(mm_endpoint), Ok(mm_epoch));
        assert!(endpoint_authority.publication(mm_endpoint).is_ok());
        // A post-prepare waiter change must be rejected before MemoryControl is revoked.
        let mm_drift_source = endpoint_authority.wait_core_mut().create_source().unwrap();
        let WaitStart::Prepared(mm_drift_wait) = endpoint_authority
            .wait_core_mut()
            .prepare_wait(
                mm_thread,
                &[WaitSpec {
                    source: mm_drift_source,
                    interests: 1,
                    observed_sequence: 0,
                    user_key: 0xD91,
                }],
                Deadline::new(1_100, 9),
                Deadline::new(1_001, 9),
            )
            .unwrap()
        else {
            panic!("fresh source is not ready")
        };
        assert_eq!(
            crate::boot_start::commit_boot_mm_d90(
                &mut ledger,
                &mut lifecycle,
                &mut memory_control,
                &mut no_child_objects,
                &handoff,
                &mut endpoint_authority,
                &mut fault,
                mm_plan,
            ),
            Err(crate::boot_start::BootRootExitError::AuthorityRejected(
                KernelStatus::StalePermit
            ))
        );
        assert_eq!(memory_control.phase(), MemoryControlPhase::Active);
        assert_eq!(ledger.health().unwrap(), mm_health);
        assert_eq!(
            lifecycle.process_lifecycle(mm_process),
            Ok(ProcessLifecycle::Live)
        );
        assert_eq!(
            fault.address_space_fault_phase(mm_started.value().address_space),
            Ok(AddressSpaceFaultPhase::Published)
        );
        assert_eq!(endpoint_authority.endpoint_epoch(mm_endpoint), Ok(mm_epoch));
        assert!(!endpoint_authority
            .wait_core_mut()
            .cancel_wait(mm_drift_wait, CancelCause::Cancelled)
            .unwrap());
        assert_eq!(
            endpoint_authority
                .wait_core_mut()
                .take_result(mm_drift_wait)
                .unwrap()
                .status,
            KernelStatus::Cancelled
        );
        assert!(endpoint_authority
            .wait_core_mut()
            .destroy_source(mm_drift_source)
            .unwrap()
            .as_slice()
            .is_empty());
        let mm_plan = crate::boot_start::prepare_boot_mm_exit_d90(
            &ledger,
            &lifecycle,
            &memory_control,
            &no_child_objects,
            &handoff,
            &endpoint_authority,
            &fault,
            mm_process,
            ExitOperationId::new(0xA3).unwrap(),
            TerminationCause::Killed,
            TerminationActor::AuthorizedController,
            0,
        )
        .unwrap();
        let mut mm_plan = core::mem::MaybeUninit::new(mm_plan);
        let mm_plan_ref = unsafe { mm_plan.assume_init_ref() };
        assert!(!mm_plan_ref.is_pre_ready());
        assert!(mm_plan_ref.root_plan().wait_preview().as_slice().is_empty());
        crate::boot_start::revalidate_boot_mm_d90(
            &ledger,
            &lifecycle,
            &memory_control,
            &no_child_objects,
            &handoff,
            &endpoint_authority,
            &fault,
            mm_plan_ref,
        )
        .unwrap();
        unsafe {
            crate::boot_start::commit_prevalidated_boot_mm_d90_in_place(
                &mut ledger,
                &mut lifecycle,
                &mut memory_control,
                &mut no_child_objects,
                &mut endpoint_authority,
                &mut fault,
                mm_plan.as_mut_ptr(),
            );
        }
        let mm_lost = ledger.root_termination_fact(mm_process).unwrap().unwrap();
        assert_eq!(lifecycle.termination_fact(mm_process), Ok(mm_lost));
        assert_eq!(mm_lost.process, mm_process);
        assert_eq!(memory_control.phase(), MemoryControlPhase::Revoking);
        assert_eq!(
            fault.address_space_fault_phase(mm_started.value().address_space),
            Ok(AddressSpaceFaultPhase::Frozen)
        );
        assert_eq!(
            endpoint_authority.publication(mm_endpoint),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(
            endpoint_authority.endpoint_epoch(mm_endpoint),
            Ok(mm_epoch + 1)
        );
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Committed);
        assert!(endpoint_authority.publication(mm_client).is_ok());
        let mm_replay = terminate_boot_mm(
            &mut ledger,
            &mut lifecycle,
            &mut memory_control,
            &mut no_child_objects,
            &handoff,
            &mut endpoint_authority,
            &mut fault,
            mm_process,
            ExitOperationId::new(0xA3).unwrap(),
            TerminationCause::Killed,
            TerminationActor::AuthorizedController,
            0,
        )
        .unwrap();
        assert_eq!(
            terminate_boot_root(
                &mut ledger,
                &mut lifecycle,
                &mut no_child_objects,
                endpoint_authority.wait_core_mut(),
                mm_process,
                ExitOperationId::new(0xA3).unwrap(),
                TerminationCause::Killed,
                TerminationActor::AuthorizedController,
                0,
            ),
            Err(crate::boot_start::BootRootExitError::LedgerRejected(
                BootGenerationLedgerError::InvalidFailureFact
            ))
        );
        assert_eq!(mm_replay.value(), &mm_lost);
        assert!(mm_replay.wakes().as_slice().is_empty());
        assert_eq!(
            endpoint_authority.endpoint_epoch(mm_endpoint),
            Ok(mm_epoch + 1)
        );
        assert!(terminate_boot_mm(
            &mut ledger,
            &mut lifecycle,
            &mut memory_control,
            &mut no_child_objects,
            &handoff,
            &mut endpoint_authority,
            &mut fault,
            mm_process,
            ExitOperationId::new(0xA3).unwrap(),
            TerminationCause::Killed,
            TerminationActor::AuthorizedController,
            1,
        )
        .is_err());
        assert_eq!(
            lifecycle.process_lifecycle(mm_process),
            Ok(ProcessLifecycle::ExitPending)
        );
        assert_eq!(
            ledger.health().unwrap().unhealthy,
            Some(
                crate::boot_generation_ledger::BootGenerationFirstFailure::Root {
                    root_index: 2,
                    reason: BootGenerationUnhealthyReason::RootReadyFailed
                }
            )
        );
    }

    #[test]
    fn boot_device_survives_prepublication_crash_and_exact_start_retry() {
        boot_device_survives_prepublication_crash_and_exact_start_retry_case(false);
    }

    #[test]
    fn boot_device_armed_source_survives_prepublication_crash_and_exact_start_retry() {
        boot_device_survives_prepublication_crash_and_exact_start_retry_case(true);
    }

    fn boot_device_survives_prepublication_crash_and_exact_start_retry_case(
        arm_interrupt_source: bool,
    ) {
        let mut audit_invocations = InvocationArena::<4>::new();
        let bytes = semantic_three_root_device_bundle();
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &THREE_ROOT_POLICY).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        assert_eq!(source.blueprint().requirements.device_objects, 1);

        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = materializer::<9, 21, 3>(&transaction).unwrap();
        let mut lifecycle = heap_three_root_lifecycle();
        let mut resident = ThreeRootMaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut resident_gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<3, 3>::armed_for_test();
        advance_three_root_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut resident_gateway,
        );

        let mut endpoint_arena = EndpointArena::<2, 4>::new();
        let mut endpoint_waits = WaitCore::<3, 6, 2>::new();
        let mut publication_permits = PublicationPermitArena::<2>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        let mut devices = DeviceAuthority::<1, 0>::new();
        let mut endpoint_authority =
            EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        materializer
            .prepare_initial_handle_producers(
                &mut transaction,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut devices,
                &mut audit_invocations,
            )
            .unwrap();
        let pm_process = materializer.initial_handle_object(0, 0).unwrap();
        let mm_permit = materializer.initial_handle_object(0, 1).unwrap();
        let service_permit = materializer.initial_handle_object(0, 2).unwrap();
        let mm_process = materializer.initial_handle_object(1, 0).unwrap();
        let handoff_object = materializer.initial_handle_object(1, 2).unwrap();
        let service_process = materializer.initial_handle_object(2, 0).unwrap();
        let service_endpoint = materializer.initial_handle_object(2, 1).unwrap();
        let service_device = materializer.initial_handle_object(2, 3).unwrap();
        assert_eq!(service_device.kind, HandleType::Device);
        assert_eq!(
            devices.binding(service_device),
            Err(KernelStatus::StalePermit)
        );

        materializer
            .stage_prepared_initial_handles(
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut devices,
                &mut audit_invocations,
            )
            .unwrap();
        let service_table = materializer.initial_handle_snapshot(2).unwrap();
        assert_ne!(service_table.bytes(), [0; 32]);
        materializer
            .commit_resident_receipts(&mut transaction)
            .unwrap();
        drop(transaction);
        acknowledge_exact_source(&mut ledger).unwrap();

        materializer
            .start_pm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut devices,
                &mut fault,
                &mut resident,
                Deadline::new(1_001, 9),
            )
            .unwrap();
        let pm_ready = ledger
            .record_root_ready_from_lifecycle_with_wait(
                lifecycle.preflight_boot_root_ready(pm_process).unwrap(),
                [0xA6; 32],
                endpoint_authority.wait_core_mut(),
            )
            .unwrap();
        assert!(pm_ready.wakes().as_slice().is_empty());
        let mm_started = materializer
            .start_mm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut devices,
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<2>(),
            )
            .unwrap();
        assert!(mm_started.wakes().as_slice().is_empty());
        let mut commit_output = MaybeUninit::uninit();
        let mm_ready_outcome = materializer
            .commit_boot_memory_handoff_and_mm_ready_outcome(
                &mut ledger,
                &mut handoff,
                &mut memory_control,
                &mut FixtureBootMemoryImportGateway::new(),
                lifecycle.preflight_boot_root_ready(mm_process).unwrap(),
                &mut lifecycle,
                &mut resident_gateway,
                &mut resident,
                endpoint_authority.wait_core_mut(),
                handoff_object,
                [0x73; 32],
                &mut commit_output,
            )
            .unwrap();
        assert_eq!(mm_ready_outcome, BootMaterializerCommitOutcome::Committed);
        let mm_ready = unsafe { commit_output.assume_init_ref() };
        assert!(mm_ready.wakes().as_slice().is_empty());

        let (transport, calls) = FixtureBootDeviceGateway::new();
        let mut device_gateway = DeviceGatewaySession::new(transport);
        let mut device_operations = ledger.issue_device_gateway_operations().unwrap();
        assert_eq!(
            activate_boot_reserved_device(
                &mut device_gateway,
                &mut device_operations,
                &mut devices,
                service_device,
            ),
            Ok(service_device)
        );
        assert!(devices.boot_publication_pending(service_device).unwrap());
        let activation_binding = devices.binding(service_device).unwrap();
        let activation_spec = devices.boot_reservation_spec(service_device).unwrap();
        let interrupt_source = arm_interrupt_source.then(|| {
            let source = devices
                .arm_interrupt_wait_source(endpoint_authority.wait_core_mut(), service_device)
                .unwrap();
            assert_eq!(
                endpoint_authority.wait_core_mut().source_snapshot(source),
                Ok((0, 0))
            );
            // A replay with an already-armed facet must work even with no remaining source
            // capacity, proving it neither allocates nor replaces the retained source.
            while endpoint_authority.wait_core_mut().create_source().is_ok() {}
            source
        });
        let activation_calls = calls.get();
        assert_ne!(activation_calls, 0);

        assert_eq!(
            abandon_post_mm_root(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut audit_invocations,
                &mut machine_facets,
                &mut devices,
                &mut fault,
                &mut resident,
                pm_process,
                service_permit,
                &mut new_boot_start_scratch::<2>(),
            ),
            Err(crate::boot_start::BootRootStartError::DeviceReconciliationRequired)
        );

        let blocked_retry = start_post_mm_root(
            &mut ledger,
            &mut lifecycle,
            &mut endpoint_authority,
            &mut publication_permits,
            &mut handoff,
            &mut audit_invocations,
            &mut machine_facets,
            &mut devices,
            &mut fault,
            &mut resident,
            &mut device_operations,
            &mut device_gateway,
            pm_process,
            service_permit,
            Deadline::new(u64::MAX, 9),
            &mut new_boot_start_scratch::<2>(),
        )
        .unwrap_err();
        assert_eq!(
            blocked_retry.error(),
            crate::boot_start::BootRootStartError::DeviceReconciliationRequired
        );
        assert_eq!(calls.get(), activation_calls);
        assert!(devices.boot_publication_pending(service_device).unwrap());
        assert_eq!(devices.binding(service_device), Ok(activation_binding));
        assert_eq!(
            devices.boot_reservation_spec(service_device),
            Ok(activation_spec)
        );
        assert_eq!(ledger.root_termination_fact(service_process), Ok(None));
        if let Some(source) = interrupt_source {
            assert_eq!(
                endpoint_authority.wait_core_mut().source_snapshot(source),
                Ok((0, 0))
            );
        }

        let (started, device_started) = start_post_mm_root(
            &mut ledger,
            &mut lifecycle,
            &mut endpoint_authority,
            &mut publication_permits,
            &mut handoff,
            &mut audit_invocations,
            &mut machine_facets,
            &mut devices,
            &mut fault,
            &mut resident,
            &mut device_operations,
            &mut device_gateway,
            pm_process,
            service_permit,
            Deadline::new(1_001, 9),
            &mut new_boot_start_scratch::<2>(),
        )
        .unwrap();
        assert!(device_started);
        assert_eq!(calls.get(), activation_calls);
        assert_eq!(started.value().process, service_process);
        assert_eq!(ledger.health().unwrap().started_mask, 0b111);
        assert!(endpoint_authority.publication(service_endpoint).is_ok());
        assert_eq!(devices.boot_publication_pending(service_device), Ok(false));
        assert_eq!(devices.binding(service_device), Ok(activation_binding));
        assert_eq!(ledger.root_termination_fact(service_process), Ok(None));
        assert_eq!(devices.reference_count(service_device), Ok(1));
        if let Some(source) = interrupt_source {
            assert_eq!(
                devices.interrupt_wait_source(
                    service_device,
                    DEVICE_CONTROL,
                    DEVICE_READY_INTERRUPT_PENDING,
                ),
                Ok(source)
            );
            assert_eq!(
                endpoint_authority.wait_core_mut().source_snapshot(source),
                Ok((0, 0))
            );
        }
        assert_eq!(lifecycle.start_fact(service_process), Ok(*started.value()));
    }

    #[test]
    fn staged_boot_device_rollback_uses_typed_router_and_advances_generation() {
        let mut audit_invocations = InvocationArena::<4>::new();
        let bytes = semantic_three_root_device_bundle();
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &THREE_ROOT_POLICY).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = ManuallyDrop::new(materializer::<9, 21, 3>(&transaction).unwrap());
        let mut lifecycle = heap_three_root_lifecycle();
        let mut resident = ThreeRootMaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut resident_gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<3, 3>::armed_for_test();
        advance_three_root_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut resident_gateway,
        );

        let mut endpoint_arena = EndpointArena::<2, 4>::new();
        let mut endpoint_waits = WaitCore::<3, 6, 2>::new();
        let mut publication_permits = PublicationPermitArena::<2>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        let mut devices = DeviceAuthority::<1, 0>::new();
        let mut endpoint_authority =
            EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        materializer
            .prepare_initial_handle_producers(
                &mut transaction,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut devices,
                &mut audit_invocations,
            )
            .unwrap();
        let device = materializer.initial_handle_object(2, 3).unwrap();
        materializer
            .stage_prepared_initial_handles(
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut devices,
                &mut audit_invocations,
            )
            .unwrap();
        assert!(devices.current_revocation(device).is_ok());
        let service_endpoint = materializer.initial_handle_object(2, 1).unwrap();
        let table_before = lifecycle
            .boot_root_initial_handle_snapshot(materializer.root_launch_draft_for_test(2).unwrap())
            .unwrap();
        let endpoint_revocation_before = endpoint_authority
            .current_revocation(service_endpoint)
            .unwrap();

        let spec = devices.boot_reservation_spec(device).unwrap();
        let resolution = PhysicalDeviceResolution::new(
            spec.platform_resource_digest,
            PhysicalDeviceId::new(91, 1).unwrap(),
            1,
            spec.device_class,
            spec.isolation,
            spec.interface_revision,
        )
        .unwrap();
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(1).unwrap();
        let operation = operations.mint().unwrap();
        devices
            .bind_boot_activation_attempt(device, operation, resolution)
            .unwrap();

        assert_eq!(
            transaction.phase(),
            BootGenerationPhase::RootViewsUnpublished
        );
        drop(transaction);
        assert!(materializer
            .normalize_unpublished_initial_handle_state(
                &ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut devices,
                &mut audit_invocations,
            )
            .is_err());
        assert_eq!(
            devices.boot_activation_attempt(device),
            Ok(Some((operation, resolution)))
        );
        assert_eq!(
            lifecycle
                .boot_root_initial_handle_snapshot(
                    materializer.root_launch_draft_for_test(2).unwrap(),
                )
                .unwrap(),
            table_before
        );
        assert_eq!(
            endpoint_authority.current_revocation(service_endpoint),
            Ok(endpoint_revocation_before)
        );
        devices
            .clear_aborted_boot_activation_operation(device, operation)
            .unwrap();
        assert_eq!(
            materializer.normalize_unpublished_initial_handle_state(
                &ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut devices,
                &mut audit_invocations,
            ),
            Ok(true),
            "normal producer/staging failure must normalize while root-view leases remain ledger-owned"
        );
        assert_eq!(
            devices.current_revocation(device),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(materializer.initial_handle_object(2, 3), None);
    }

    #[test]
    fn post_mm_root_close_aborts_boot_staged_producers_and_poisons_generation() {
        let mut audit_invocations = InvocationArena::<4>::new();
        let bytes = semantic_three_root_bundle();
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &THREE_ROOT_POLICY).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = materializer::<9, 21, 3>(&transaction).unwrap();
        let mut lifecycle = heap_three_root_lifecycle();
        let mut resident = ThreeRootMaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut resident_gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<3, 3>::armed_for_test();
        advance_three_root_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut resident_gateway,
        );

        let mut endpoint_arena = EndpointArena::<2, 4>::new();
        let mut endpoint_waits = WaitCore::<3, 6, 2>::new();
        let mut publication_permits = PublicationPermitArena::<2>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        let mut endpoint_authority =
            EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        materializer
            .prepare_initial_handle_producers(
                &mut transaction,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        let pm_process = materializer.initial_handle_object(0, 0).unwrap();
        let mm_permit = materializer.initial_handle_object(0, 1).unwrap();
        let service_permit = materializer.initial_handle_object(0, 2).unwrap();
        let mm_process = materializer.initial_handle_object(1, 0).unwrap();
        let handoff_object = materializer.initial_handle_object(1, 2).unwrap();
        let service_process = materializer.initial_handle_object(2, 0).unwrap();
        let service_endpoint = materializer.initial_handle_object(2, 1).unwrap();
        let service_clock = materializer.initial_handle_object(2, 2).unwrap();
        materializer
            .stage_prepared_initial_handles(
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        materializer
            .commit_resident_receipts(&mut transaction)
            .unwrap();
        drop(transaction);
        acknowledge_exact_source(&mut ledger).unwrap();

        materializer
            .start_pm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                Deadline::new(1_001, 9),
            )
            .unwrap();
        let pm_ready = ledger
            .record_root_ready_from_lifecycle_with_wait(
                lifecycle.preflight_boot_root_ready(pm_process).unwrap(),
                [0xA6; 32],
                endpoint_authority.wait_core_mut(),
            )
            .unwrap();
        assert!(pm_ready.wakes().as_slice().is_empty());
        let mm_started = materializer
            .start_mm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<2>(),
            )
            .unwrap();
        assert!(mm_started.wakes().as_slice().is_empty());
        let mut import_gateway = FixtureBootMemoryImportGateway::new();
        let mut commit_output = MaybeUninit::uninit();
        let mm_ready_outcome = materializer
            .commit_boot_memory_handoff_and_mm_ready_outcome(
                &mut ledger,
                &mut handoff,
                &mut memory_control,
                &mut import_gateway,
                lifecycle.preflight_boot_root_ready(mm_process).unwrap(),
                &mut lifecycle,
                &mut resident_gateway,
                &mut resident,
                endpoint_authority.wait_core_mut(),
                handoff_object,
                [0x73; 32],
                &mut commit_output,
            )
            .unwrap();
        assert_eq!(mm_ready_outcome, BootMaterializerCommitOutcome::Committed);
        let mm_ready = unsafe { commit_output.assume_init_ref() };
        assert!(mm_ready.wakes().as_slice().is_empty());
        assert_eq!(ledger.health().unwrap().started_mask, 0b011);

        // Ordinary D90 knows only source-backed Escrowed/Reserved staging. It must reject the PM
        // while a BootServiceSet child remains Prepared instead of attempting that incompatible
        // rollback path. The generation-aware PM-loss batch is a separate composite.
        assert_eq!(
            lifecycle.declare_exit_with_objects(
                pm_process,
                ExitOperationId::new(0x91).unwrap(),
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                0,
                &mut endpoint_authority,
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            lifecycle.process_lifecycle(pm_process),
            Ok(ProcessLifecycle::Live)
        );

        let abandoned = abandon_post_mm_root(
            &mut ledger,
            &mut lifecycle,
            &mut endpoint_authority,
            &mut publication_permits,
            &mut handoff,
            &mut audit_invocations,
            &mut machine_facets,
            &mut DeviceAuthority::<0, 0>::new(),
            &mut fault,
            &mut resident,
            pm_process,
            service_permit,
            &mut new_boot_start_scratch::<2>(),
        )
        .unwrap();
        assert!(abandoned.wakes().as_slice().is_empty());
        assert_eq!(abandoned.value().process, service_process);
        assert_eq!(abandoned.value().cause, TerminationCause::StartFailed);
        assert_eq!(
            lifecycle.process_lifecycle(service_process),
            Ok(ProcessLifecycle::ExitPending)
        );
        assert_eq!(
            endpoint_authority.current_revocation(service_endpoint),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            machine_facets.current_revocation(service_clock),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(ledger.phase(), BootGenerationPhase::Unhealthy);
        assert_eq!(ledger.health().unwrap().started_mask, 0b011);
        assert_eq!(
            ledger.health().unwrap().unhealthy,
            Some(
                crate::boot_generation_ledger::BootGenerationFirstFailure::Root {
                    root_index: 2,
                    reason: BootGenerationUnhealthyReason::RootStartFailed
                }
            )
        );
        let source = ledger
            .resolve_start_permit_wait_source(
                service_permit,
                START_PERMIT_READY_COMMIT_ELIGIBLE | START_PERMIT_READY_TERMINAL,
            )
            .unwrap();
        let observer = ThreadKey::new(2, 1).unwrap();
        endpoint_authority
            .wait_core_mut()
            .bind_thread(observer)
            .unwrap();
        let observed = endpoint_authority
            .wait_core_mut()
            .prepare_wait(
                observer,
                &[WaitSpec {
                    source,
                    interests: START_PERMIT_READY_COMMIT_ELIGIBLE | START_PERMIT_READY_TERMINAL,
                    observed_sequence: 0,
                    user_key: 0x91,
                }],
                Deadline::new(1_100, 9),
                Deadline::new(1_002, 9),
            )
            .unwrap();
        let WaitStart::Immediate(observed) = observed else {
            panic!("abandoned StartPermit must remain terminally observable")
        };
        assert_eq!(observed.status, KernelStatus::Success);
        assert_eq!(observed.readiness, START_PERMIT_READY_TERMINAL);

        // A later PM exit must still use the generation-aware route. It records the PM's exact
        // D90 fact without overwriting the earlier root failure that made the generation
        // Unhealthy.
        let pm_thread = lifecycle.start_fact(pm_process).unwrap().thread;
        endpoint_authority
            .wait_core_mut()
            .bind_thread(ThreadKey::new(pm_thread.slot, pm_thread.generation).unwrap())
            .unwrap();
        let pm_exit = terminate_boot_pm(
            &mut ledger,
            &mut lifecycle,
            &mut endpoint_authority,
            &mut publication_permits,
            &mut handoff,
            &mut audit_invocations,
            &mut memory_control,
            &mut machine_facets,
            &mut DeviceAuthority::<0, 0>::new(),
            &mut fault,
            &mut resident,
            pm_process,
            ExitOperationId::new(0x92).unwrap(),
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0x55,
        )
        .unwrap();
        assert!(pm_exit.wakes().as_slice().is_empty());
        assert_eq!(pm_exit.value().process, pm_process);
        assert_eq!(
            lifecycle.process_lifecycle(pm_process),
            Ok(ProcessLifecycle::ExitPending)
        );
        assert_eq!(
            ledger.health().unwrap().unhealthy,
            Some(
                crate::boot_generation_ledger::BootGenerationFirstFailure::Root {
                    root_index: 2,
                    reason: BootGenerationUnhealthyReason::RootStartFailed
                }
            )
        );
        assert_eq!(
            fault.address_space_fault_phase(pm_exit.value().address_space.unwrap()),
            Ok(AddressSpaceFaultPhase::Frozen)
        );
        let mut split_fault = TestFaultAuthority::<3, 3>::armed_for_test();
        assert_eq!(
            terminate_boot_pm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut audit_invocations,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut split_fault,
                &mut resident,
                pm_process,
                ExitOperationId::new(0x92).unwrap(),
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                0x55,
            ),
            Err(
                crate::boot_start::BootPmTerminationError::AuthorityRejected(
                    KernelStatus::StaleHandle,
                ),
            )
        );
        assert_eq!(lifecycle.termination_fact(pm_process), Ok(*pm_exit.value()));
        assert_eq!(
            ledger.root_termination_fact(pm_process),
            Ok(Some(*pm_exit.value()))
        );
        let repeated_pm_exit = terminate_boot_pm(
            &mut ledger,
            &mut lifecycle,
            &mut endpoint_authority,
            &mut publication_permits,
            &mut handoff,
            &mut audit_invocations,
            &mut memory_control,
            &mut machine_facets,
            &mut DeviceAuthority::<0, 0>::new(),
            &mut fault,
            &mut resident,
            pm_process,
            ExitOperationId::new(0x92).unwrap(),
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0x55,
        )
        .unwrap();
        assert_eq!(repeated_pm_exit.value(), pm_exit.value());
        assert!(repeated_pm_exit.wakes().as_slice().is_empty());
    }

    #[test]
    fn generic_post_mm_close_requires_exact_started_root_and_only_releases_pm_observation() {
        let mut audit_invocations = InvocationArena::<4>::new();
        let bytes = semantic_three_root_bundle();
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &THREE_ROOT_POLICY).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = materializer::<9, 21, 3>(&transaction).unwrap();
        let mut lifecycle = heap_three_root_lifecycle();
        let mut resident = ThreeRootMaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut resident_gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<3, 3>::armed_for_test();
        advance_three_root_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut resident_gateway,
        );

        let mut endpoint_arena = EndpointArena::<2, 4>::new();
        let mut endpoint_waits = WaitCore::<3, 6, 2>::new();
        let mut publication_permits = PublicationPermitArena::<2>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        let mut endpoint_authority =
            EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        materializer
            .prepare_initial_handle_producers(
                &mut transaction,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        let pm_process = materializer.initial_handle_object(0, 0).unwrap();
        let mm_permit = materializer.initial_handle_object(0, 1).unwrap();
        let service_permit = materializer.initial_handle_object(0, 2).unwrap();
        let mm_process = materializer.initial_handle_object(1, 0).unwrap();
        let handoff_object = materializer.initial_handle_object(1, 2).unwrap();
        let service_process = materializer.initial_handle_object(2, 0).unwrap();
        materializer
            .stage_prepared_initial_handles(
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        materializer
            .commit_resident_receipts(&mut transaction)
            .unwrap();
        drop(transaction);
        acknowledge_exact_source(&mut ledger).unwrap();

        materializer
            .start_pm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                Deadline::new(1_001, 9),
            )
            .unwrap();
        let pm_ready = ledger
            .record_root_ready_from_lifecycle_with_wait(
                lifecycle.preflight_boot_root_ready(pm_process).unwrap(),
                [0xA6; 32],
                endpoint_authority.wait_core_mut(),
            )
            .unwrap();
        assert!(pm_ready.wakes().as_slice().is_empty());
        let _ = materializer
            .start_mm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<2>(),
            )
            .unwrap();
        let mut commit_output = MaybeUninit::uninit();
        let mm_ready_outcome = materializer
            .commit_boot_memory_handoff_and_mm_ready_outcome(
                &mut ledger,
                &mut handoff,
                &mut memory_control,
                &mut FixtureBootMemoryImportGateway::new(),
                lifecycle.preflight_boot_root_ready(mm_process).unwrap(),
                &mut lifecycle,
                &mut resident_gateway,
                &mut resident,
                endpoint_authority.wait_core_mut(),
                handoff_object,
                [0x73; 32],
                &mut commit_output,
            )
            .unwrap();
        assert_eq!(mm_ready_outcome, BootMaterializerCommitOutcome::Committed);
        let mm_ready = unsafe { commit_output.assume_init_ref() };
        assert!(mm_ready.wakes().as_slice().is_empty());

        let service_permit_raw = RawHandle::new(2, 1, HandleType::StartPermit).unwrap();
        assert_eq!(
            lifecycle
                .handles(pm_process)
                .unwrap()
                .resolve(service_permit_raw, HandleType::StartPermit, Rights::NONE)
                .unwrap()
                .object,
            service_permit
        );
        let root = ledger
            .published_root_plan_for_permit(pm_process, service_permit)
            .unwrap();
        let before_unstarted = lifecycle.handles(pm_process).unwrap().snapshot_id();
        assert!(matches!(
            lifecycle.preflight_close_terminal_boot_permit(pm_process, root, service_permit_raw),
            Err(KernelStatus::StalePermit)
        ));
        assert_eq!(
            lifecycle.handles(pm_process).unwrap().snapshot_id(),
            before_unstarted
        );

        let mut device_operations = ledger.issue_device_gateway_operations().unwrap();
        let (started, device_started) = start_post_mm_root(
            &mut ledger,
            &mut lifecycle,
            &mut endpoint_authority,
            &mut publication_permits,
            &mut handoff,
            &mut audit_invocations,
            &mut machine_facets,
            &mut DeviceAuthority::<0, 0>::new(),
            &mut fault,
            &mut resident,
            &mut device_operations,
            &mut DeviceGatewaySession::new(FixtureNoopDeviceGateway),
            pm_process,
            service_permit,
            Deadline::new(1_001, 9),
            &mut new_boot_start_scratch::<2>(),
        )
        .unwrap();
        assert!(!device_started);
        assert_eq!(started.value().process, service_process);

        let wrong_raw = RawHandle::new(1, 1, HandleType::StartPermit).unwrap();
        let before_wrong = lifecycle.handles(pm_process).unwrap().snapshot_id();
        assert!(matches!(
            lifecycle.preflight_close_terminal_boot_permit(pm_process, root, wrong_raw),
            Err(KernelStatus::StalePermit)
        ));
        assert_eq!(
            lifecycle.handles(pm_process).unwrap().snapshot_id(),
            before_wrong
        );

        let before_close = lifecycle.handles(pm_process).unwrap().snapshot_id();
        let prepared = lifecycle
            .preflight_close_terminal_boot_permit(pm_process, root, service_permit_raw)
            .unwrap();
        lifecycle.commit_close_terminal_boot_permit(prepared);
        assert_eq!(
            lifecycle.process_lifecycle(service_process),
            Ok(ProcessLifecycle::Live)
        );
        assert_eq!(lifecycle.start_fact(service_process), Ok(*started.value()));
        assert_eq!(
            lifecycle.handles(pm_process).unwrap().resolve(
                service_permit_raw,
                HandleType::StartPermit,
                Rights::NONE
            ),
            Err(KernelStatus::StaleHandle)
        );
        assert_ne!(
            lifecycle.handles(pm_process).unwrap().snapshot_id(),
            before_close
        );

        let after_close = lifecycle.handles(pm_process).unwrap().snapshot_id();
        assert!(matches!(
            lifecycle.preflight_close_terminal_boot_permit(pm_process, root, service_permit_raw),
            Err(KernelStatus::StaleHandle)
        ));
        assert_eq!(
            lifecycle.handles(pm_process).unwrap().snapshot_id(),
            after_close
        );
    }

    #[test]
    fn pre_ready_mm_loss_then_pm_loss_retains_exact_prepared_control_graph() {
        let mut source_objects = ObjectAuthority::<0, 0>::new();
        let mut audit_invocations = InvocationArena::<4>::new();
        let bytes = semantic_three_root_bundle();
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &THREE_ROOT_POLICY).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        // PM D90 deliberately hands the already-published MM graph to the later
        // published-generation teardown. This focused test stops at that ownership boundary;
        // `ManuallyDrop` must not be read as permission to drop a live materializer normally.
        let mut materializer = ManuallyDrop::new(materializer::<9, 21, 3>(&transaction).unwrap());
        let mut lifecycle = heap_three_root_lifecycle();
        let mut resident = ThreeRootMaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut resident_gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<3, 3>::armed_for_test();
        advance_three_root_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut resident_gateway,
        );

        let mut endpoint_arena = EndpointArena::<2, 4>::new();
        let mut endpoint_waits = WaitCore::<3, 6, 2>::new();
        let mut publication_permits = PublicationPermitArena::<2>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        let mut endpoint_authority =
            EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        materializer
            .prepare_initial_handle_producers(
                &mut transaction,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        let pm_process = materializer.initial_handle_object(0, 0).unwrap();
        let mm_permit = materializer.initial_handle_object(0, 1).unwrap();
        let _service_permit = materializer.initial_handle_object(0, 2).unwrap();
        let mm_process = materializer.initial_handle_object(1, 0).unwrap();
        let _service_process = materializer.initial_handle_object(2, 0).unwrap();
        let _service_endpoint = materializer.initial_handle_object(2, 1).unwrap();
        let _service_clock = materializer.initial_handle_object(2, 2).unwrap();
        materializer
            .stage_prepared_initial_handles(
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        materializer
            .commit_resident_receipts(&mut transaction)
            .unwrap();
        drop(transaction);
        acknowledge_exact_source(&mut ledger).unwrap();

        let pm_fact = materializer
            .start_pm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                Deadline::new(1_001, 9),
            )
            .unwrap();
        let pm_ready = ledger
            .record_root_ready_from_lifecycle_with_wait(
                lifecycle.preflight_boot_root_ready(pm_process).unwrap(),
                [0xA6; 32],
                endpoint_authority.wait_core_mut(),
            )
            .unwrap();
        assert!(pm_ready.wakes().as_slice().is_empty());
        let mm_fact = materializer
            .start_mm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<2>(),
            )
            .unwrap()
            .into_parts()
            .0;
        assert_eq!(ledger.health().unwrap().started_mask, 0b011);
        assert_eq!(ledger.health().unwrap().ready_mask, 0b001);
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Armed);
        assert_eq!(memory_control.phase(), MemoryControlPhase::Prepared);

        for fact in [pm_fact, mm_fact] {
            endpoint_authority
                .wait_core_mut()
                .bind_thread(ThreadKey::new(fact.thread.slot, fact.thread.generation).unwrap())
                .unwrap();
        }
        let handoff_object = materializer.initial_handle_object(1, 2).unwrap();
        let control_object = materializer.initial_handle_object(1, 3).unwrap();
        let armed = handoff.armed_fact(handoff_object, mm_fact).unwrap();
        let mut import_gateway = FixtureBootMemoryImportGateway::new();
        resident_gateway.retry_scrub_on_call = Some(resident_gateway.scrub_calls + 1);
        assert_eq!(
            materializer.commit_boot_memory_handoff_and_mm_ready_outcome(
                &mut ledger,
                &mut handoff,
                &mut memory_control,
                &mut import_gateway,
                lifecycle.preflight_boot_root_ready(mm_process).unwrap(),
                &mut lifecycle,
                &mut resident_gateway,
                &mut resident,
                endpoint_authority.wait_core_mut(),
                handoff_object,
                [0x73; 32],
                &mut MaybeUninit::uninit(),
            ),
            Ok(BootMaterializerCommitOutcome::Retry {
                stage: BootMaterializerRetryStage::ResidentScrub,
                status: KernelStatus::WouldBlock,
            })
        );
        assert_eq!(import_gateway.prepare_calls, 1);
        assert_eq!(import_gateway.commit_calls, 0);
        assert_eq!(import_gateway.retire_calls, 0);
        assert!(import_gateway.staged.is_some());
        assert_eq!(ledger.health().unwrap().ready_mask, 0b001);
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Armed);
        assert_eq!(memory_control.phase(), MemoryControlPhase::Prepared);
        assert_eq!(
            materializer.import_window_phase(),
            BootImportWindowPhase::Closing
        );
        let mm_exit = crate::boot_start::terminate_boot_mm(
            &mut ledger,
            &mut lifecycle,
            &mut memory_control,
            &mut source_objects,
            &handoff,
            &mut endpoint_authority,
            &mut fault,
            mm_process,
            ExitOperationId::new(0x96).unwrap(),
            TerminationCause::Fault,
            TerminationActor::Kernel,
            11,
        )
        .unwrap();
        assert_eq!(mm_exit.value().process, mm_process);
        assert_eq!(
            lifecycle.process_lifecycle(mm_process),
            Ok(ProcessLifecycle::ExitPending)
        );
        assert_eq!(
            fault.address_space_fault_phase(mm_fact.address_space),
            Ok(AddressSpaceFaultPhase::Frozen)
        );
        let first_cause = ledger.health().unwrap().unhealthy;
        assert_eq!(
            first_cause,
            Some(
                crate::boot_generation_ledger::BootGenerationFirstFailure::Root {
                    root_index: 1,
                    reason: BootGenerationUnhealthyReason::RootLost,
                }
            )
        );
        let pm_exit = terminate_boot_pm(
            &mut ledger,
            &mut lifecycle,
            &mut endpoint_authority,
            &mut publication_permits,
            &mut handoff,
            &mut audit_invocations,
            &mut memory_control,
            &mut machine_facets,
            &mut DeviceAuthority::<0, 0>::new(),
            &mut fault,
            &mut resident,
            pm_process,
            ExitOperationId::new(0x97).unwrap(),
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            7,
        )
        .unwrap();
        assert_eq!(pm_exit.value().process, pm_process);
        assert_eq!(
            lifecycle.process_lifecycle(pm_process),
            Ok(ProcessLifecycle::ExitPending)
        );
        assert_eq!(
            fault.address_space_fault_phase(pm_fact.address_space),
            Ok(AddressSpaceFaultPhase::Frozen)
        );
        assert_eq!(ledger.health().unwrap().unhealthy, first_cause);
        assert_eq!(ledger.health().unwrap().started_mask, 0b011);
        assert_eq!(ledger.health().unwrap().ready_mask, 0b001);
        assert_eq!(
            ledger.preflight_user_execution_admission(),
            Err(KernelStatus::ProcessExiting)
        );
        assert_eq!(handoff.armed_fact(handoff_object, mm_fact), Ok(armed));
        assert_eq!(memory_control.phase(), MemoryControlPhase::Prepared);
        assert_eq!(
            memory_control.active_fact(control_object, mm_fact),
            Err(KernelStatus::WrongState)
        );

        // The original window must close before registry retirement can even be prepared.
        // Identity rejection is checked separately below, after real close/scrub reaches Closed.
        let mm_termination = *mm_exit.value();
        assert!(matches!(
            materializer.prepare_terminal_registry_retirement(
                &ledger,
                armed,
                mm_termination,
                control_object,
            ),
            Err(BootMaterializerError::WrongTransaction)
        ));
        assert_eq!(
            materializer.import_window_phase(),
            BootImportWindowPhase::Closing
        );

        while materializer.import_window_phase() != BootImportWindowPhase::Closed {
            assert!(materializer
                .progress_terminal_import_window(
                    &ledger,
                    &mut lifecycle,
                    &mut resident_gateway,
                    &mut resident,
                    Some(armed),
                    mm_termination,
                )
                .unwrap());
        }
        let mut wrong_exit = mm_termination;
        wrong_exit.exit = ExitOperationId::new(0x98).unwrap();
        assert!(matches!(
            materializer.prepare_terminal_registry_retirement(
                &ledger,
                armed,
                wrong_exit,
                control_object,
            ),
            Err(BootMaterializerError::WrongTransaction)
        ));
        let wrong_control = ObjectRef::new(
            HandleType::MemoryControl,
            control_object.slot.saturating_add(1),
            control_object.generation,
        )
        .unwrap();
        assert!(matches!(
            materializer.prepare_terminal_registry_retirement(
                &ledger,
                armed,
                mm_termination,
                wrong_control,
            ),
            Err(BootMaterializerError::WrongTransaction)
        ));
        let prepared = materializer
            .prepare_terminal_registry_retirement(&ledger, armed, mm_termination, control_object)
            .unwrap();
        assert!(import_gateway.staged.is_some());
        assert_eq!(import_gateway.commit_calls, 0);
        assert_eq!(import_gateway.retire_calls, 0);
        let mut objects = ObjectAuthority::<0, 0>::new();
        let router = crate::boot_memory_handoff::BootObjectRouter::new_runtime_with_memory_control(
            &mut objects,
            &mut handoff,
            &mut memory_control,
            &mut machine_facets,
        );
        assert!(router
            .preflight_memory_handoff_final_release(handoff_object, &mm_termination)
            .is_err());
        assert!(router
            .preflight_memory_control_final_release(control_object, &mm_termination)
            .is_err());
        let router = router.with_terminal_registry_retirement(Some(&prepared));
        // Borrowing the original plan enables only the exact terminal MM observations.
        assert_eq!(
            router.preflight_memory_handoff_final_release(handoff_object, &mm_termination),
            Ok(())
        );
        assert_eq!(
            router.preflight_memory_control_final_release(control_object, &mm_termination),
            Ok(())
        );
        assert_eq!(
            router.preflight_memory_handoff_final_release(handoff_object, &wrong_exit),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            router.preflight_memory_control_final_release(control_object, &wrong_exit),
            Err(KernelStatus::StalePermit)
        );
        assert!(router
            .preflight_published_final_release(handoff_object, 1)
            .is_err());
        assert_eq!(
            router.preflight_published_final_release(control_object, 1),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            materializer.import_window_phase(),
            BootImportWindowPhase::Closed
        );
    }

    #[test]
    fn pm_loss_atomically_cleans_unstarted_roots_and_publishes_terminal_readiness() {
        pm_loss_provider_wait_fixture(true, false);
    }

    #[test]
    fn pm_loss_closes_provider_and_completes_endpoint_only_waiter() {
        pm_loss_provider_wait_fixture(false, false);
    }

    #[test]
    fn pm_loss_rejects_provider_closed_before_lifecycle_freeze() {
        pm_loss_provider_wait_fixture(true, true);
    }

    fn pm_loss_provider_wait_fixture(combined_wait: bool, already_closed: bool) {
        let mut source_objects = ObjectAuthority::<0, 0>::new();
        use crate::endpoint::{ENDPOINT_RECEIVE, ENDPOINT_WAIT_RECEIVE};
        use shared::kernel_abi::ENDPOINT_REQUEST_AVAILABLE;
        let mut audit_invocations = InvocationArena::<4>::new();
        let bytes = semantic_three_root_bundle();
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &THREE_ROOT_POLICY).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        // PM D90 deliberately hands the already-published MM graph to the later
        // published-generation teardown. This focused test stops at that ownership boundary;
        // `ManuallyDrop` must not be read as permission to drop a live materializer normally.
        let mut materializer = ManuallyDrop::new(materializer::<9, 21, 3>(&transaction).unwrap());
        let mut lifecycle = heap_three_root_lifecycle();
        let mut resident = ThreeRootMaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut resident_gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<3, 3>::armed_for_test();
        advance_three_root_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut resident_gateway,
        );

        let mut endpoint_arena = EndpointArena::<2, 4>::new();
        let mut endpoint_waits = WaitCore::<3, 6, 4>::new();
        let mut publication_permits = PublicationPermitArena::<2>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        let mut endpoint_authority =
            EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        materializer
            .prepare_initial_handle_producers(
                &mut transaction,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        let pm_process = materializer.initial_handle_object(0, 0).unwrap();
        let mm_permit = materializer.initial_handle_object(0, 1).unwrap();
        let service_permit = materializer.initial_handle_object(0, 2).unwrap();
        let mm_process = materializer.initial_handle_object(1, 0).unwrap();
        let service_process = materializer.initial_handle_object(2, 0).unwrap();
        let service_endpoint = materializer.initial_handle_object(2, 1).unwrap();
        let service_clock = materializer.initial_handle_object(2, 2).unwrap();
        materializer
            .stage_prepared_initial_handles(
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        materializer
            .commit_resident_receipts(&mut transaction)
            .unwrap();
        drop(transaction);
        acknowledge_exact_source(&mut ledger).unwrap();

        let pm_fact = materializer
            .start_pm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                Deadline::new(1_001, 9),
            )
            .unwrap();
        let pm_ready = ledger
            .record_root_ready_from_lifecycle_with_wait(
                lifecycle.preflight_boot_root_ready(pm_process).unwrap(),
                [0xA6; 32],
                endpoint_authority.wait_core_mut(),
            )
            .unwrap();
        assert!(pm_ready.wakes().as_slice().is_empty());
        let mm_fact = materializer
            .start_mm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<2>(),
            )
            .unwrap()
            .into_parts()
            .0;
        assert_eq!(ledger.health().unwrap().started_mask, 0b011);
        assert_eq!(ledger.health().unwrap().ready_mask, 0b001);
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Armed);
        assert_eq!(memory_control.phase(), MemoryControlPhase::Prepared);

        // Use the PM provider actually published by this boot fixture, including its
        // lifecycle IPC obligation and the MM client reference.
        let pm_endpoint = materializer.initial_handle_object(0, 3).unwrap();
        let pm_source = endpoint_authority
            .resolve_wait_source(
                pm_endpoint,
                Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                ENDPOINT_REQUEST_AVAILABLE,
            )
            .unwrap();
        let pm_endpoint_epoch = endpoint_authority.endpoint_epoch(pm_endpoint).unwrap();
        let pm_source_before = endpoint_authority
            .wait_core()
            .source_snapshot(pm_source)
            .unwrap();
        let pm_thread = ThreadKey::new(pm_fact.thread.slot, pm_fact.thread.generation).unwrap();
        endpoint_authority
            .wait_core_mut()
            .bind_thread(pm_thread)
            .unwrap();
        let observer = ThreadKey::new(mm_fact.thread.slot, mm_fact.thread.generation).unwrap();
        endpoint_authority
            .wait_core_mut()
            .bind_thread(observer)
            .unwrap();
        let source = ledger
            .resolve_start_permit_wait_source(service_permit, START_PERMIT_READY_TERMINAL)
            .unwrap();
        let specs = [
            WaitSpec {
                source,
                interests: START_PERMIT_READY_TERMINAL,
                observed_sequence: 0,
                user_key: 0x92,
            },
            WaitSpec {
                source: pm_source,
                interests: ENDPOINT_REQUEST_AVAILABLE,
                observed_sequence: 0,
                user_key: 0x93,
            },
        ];
        let WaitStart::Prepared(pm_wait) = endpoint_authority
            .wait_core_mut()
            .prepare_wait(
                pm_thread,
                &specs,
                Deadline::new(1_100, 9),
                Deadline::new(1_002, 9),
            )
            .unwrap()
        else {
            panic!("PM must wait before D90");
        };
        assert_eq!(
            endpoint_authority
                .wait_core_mut()
                .commit_wait(pm_wait, Deadline::new(1_003, 9)),
            Ok(WaitCommit::Waiting)
        );
        let WaitStart::Prepared(wait) = endpoint_authority
            .wait_core_mut()
            .prepare_wait(
                observer,
                if combined_wait { &specs } else { &specs[1..] },
                Deadline::new(1_100, 9),
                Deadline::new(1_002, 9),
            )
            .unwrap()
        else {
            panic!("the second poll must register against the current readiness sequence")
        };
        assert_eq!(
            endpoint_authority
                .wait_core_mut()
                .commit_wait(wait, Deadline::new(1_003, 9)),
            Ok(WaitCommit::Waiting)
        );

        // PM-loss must finish every child preflight before its first mutation, including the
        // exact PM fault-domain join. A live D130 owner reservation makes only that final PM join
        // fail; the complete child/table/permit/ledger/lifecycle state must remain unchanged.
        let d130_teardown = ResidentTeardownKey::new(
            pm_process,
            ExitOperationId::new(0x94).unwrap(),
            pm_fact.lifecycle_epoch,
            pm_fact.address_space,
        )
        .unwrap();
        let d130_digest = [0xD1; 32];
        fault.commit_d130_owner_reservation(
            pm_fact.address_space,
            pm_process,
            pm_fact.lifecycle_epoch,
            AddressSpaceFaultPhase::Published,
            d130_teardown,
            d130_digest,
        );
        let d130_reservation = fault.finish_d130_reservation(d130_teardown, d130_digest, 1);
        let phase_before_rejected_exit = ledger.phase();
        let health_before_rejected_exit = ledger.health().unwrap();
        let pm_table_before_rejected_exit =
            lifecycle.initial_handle_table_snapshot(pm_process).unwrap();
        let service_table_before_rejected_exit = lifecycle
            .initial_handle_table_snapshot(service_process)
            .unwrap();
        let service_endpoint_before_rejected_exit =
            endpoint_authority.current_revocation(service_endpoint);
        let service_clock_before_rejected_exit = machine_facets.current_revocation(service_clock);
        assert_eq!(
            terminate_boot_pm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut audit_invocations,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                pm_process,
                ExitOperationId::new(0x94).unwrap(),
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                0,
            ),
            Err(
                crate::boot_start::BootPmTerminationError::AuthorityRejected(
                    KernelStatus::WouldBlock,
                ),
            )
        );
        assert_eq!(ledger.phase(), phase_before_rejected_exit);
        assert_eq!(ledger.health().unwrap(), health_before_rejected_exit);
        assert_eq!(
            lifecycle.process_lifecycle(pm_process),
            Ok(ProcessLifecycle::Live)
        );
        assert_eq!(
            lifecycle.process_lifecycle(service_process),
            Ok(ProcessLifecycle::Prepared)
        );
        assert_eq!(
            lifecycle.initial_handle_table_snapshot(pm_process),
            Ok(pm_table_before_rejected_exit)
        );
        assert_eq!(
            lifecycle.initial_handle_table_snapshot(service_process),
            Ok(service_table_before_rejected_exit)
        );
        assert_eq!(
            endpoint_authority.current_revocation(service_endpoint),
            service_endpoint_before_rejected_exit
        );
        assert_eq!(
            machine_facets.current_revocation(service_clock),
            service_clock_before_rejected_exit
        );
        assert_eq!(
            fault.address_space_fault_phase(pm_fact.address_space),
            Ok(AddressSpaceFaultPhase::Published)
        );
        fault.release_d130_fault_reservation(d130_reservation);

        // The generic lifecycle route is forbidden even if a future table shape happens to have
        // no Prepared child. BootRoot death always needs the generation ledger.
        assert_eq!(
            lifecycle.declare_exit_with_objects(
                pm_process,
                ExitOperationId::new(0x93).unwrap(),
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                0,
                &mut endpoint_authority,
            ),
            Err(KernelStatus::OperationDenied)
        );

        assert_eq!(
            ledger.preflight_user_execution_admission(),
            Ok(ledger.generation().unwrap())
        );

        if already_closed {
            // An independent provider closure cannot be mistaken for a fresh joint PM D90.
            endpoint_authority
                .begin_provider_death(pm_endpoint, pm_process)
                .unwrap();
            assert_eq!(
                terminate_boot_pm(
                    &mut ledger,
                    &mut lifecycle,
                    &mut endpoint_authority,
                    &mut publication_permits,
                    &mut handoff,
                    &mut audit_invocations,
                    &mut memory_control,
                    &mut machine_facets,
                    &mut DeviceAuthority::<0, 0>::new(),
                    &mut fault,
                    &mut resident,
                    pm_process,
                    ExitOperationId::new(0x94).unwrap(),
                    TerminationCause::ExitDeclared,
                    TerminationActor::ProcessSelf,
                    0,
                ),
                Err(
                    crate::boot_start::BootPmTerminationError::AuthorityRejected(
                        KernelStatus::WrongState
                    )
                )
            );
            assert_eq!(ledger.health().unwrap(), health_before_rejected_exit);
            assert_eq!(
                lifecycle.process_lifecycle(service_process),
                Ok(ProcessLifecycle::Prepared)
            );
            assert_eq!(
                endpoint_authority.endpoint_epoch(pm_endpoint),
                Ok(pm_endpoint_epoch + 1)
            );
            assert_eq!(
                endpoint_authority.wait_core().source_snapshot(pm_source),
                Err(KernelStatus::StaleHandle)
            );
            return;
        }

        let mut prepared = core::mem::MaybeUninit::uninit();
        unsafe {
            crate::boot_start::prepare_boot_pm_termination_into(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut audit_invocations,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                pm_process,
                ExitOperationId::new(0x94).unwrap(),
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                0,
                None,
                prepared.as_mut_ptr(),
            )
            .unwrap()
        };

        // A prepared cross-stack token must leave all observed authorities untouched.
        let proof = unsafe { prepared.assume_init_ref() };
        assert!(!proof.is_replay());
        assert_eq!(
            endpoint_authority.endpoint_epoch(pm_endpoint),
            Ok(pm_endpoint_epoch)
        );
        assert_eq!(
            endpoint_authority.wait_core().source_snapshot(pm_source),
            Ok(pm_source_before)
        );
        assert_eq!(proof.pm_root().unwrap().process(), pm_process);
        assert_eq!(proof.threads().unwrap(), &[pm_thread]);
        assert_eq!(proof.ledger_plan().unwrap().pm_root().process(), pm_process);
        assert_eq!(ledger.health().unwrap(), health_before_rejected_exit);
        assert_eq!(
            lifecycle.process_lifecycle(pm_process),
            Ok(ProcessLifecycle::Live)
        );
        assert_eq!(
            lifecycle.process_lifecycle(service_process),
            Ok(ProcessLifecycle::Prepared)
        );
        assert_eq!(
            lifecycle.initial_handle_table_snapshot(pm_process),
            Ok(pm_table_before_rejected_exit)
        );
        assert_eq!(
            lifecycle.initial_handle_table_snapshot(service_process),
            Ok(service_table_before_rejected_exit)
        );
        assert_eq!(
            endpoint_authority.current_revocation(service_endpoint),
            service_endpoint_before_rejected_exit
        );
        assert_eq!(
            machine_facets.current_revocation(service_clock),
            service_clock_before_rejected_exit
        );
        assert_eq!(
            fault.address_space_fault_phase(pm_fact.address_space),
            Ok(AddressSpaceFaultPhase::Published)
        );
        let pm_exit = unsafe {
            crate::boot_start::commit_boot_pm_termination_in_place(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut audit_invocations,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                prepared.as_mut_ptr(),
            )
        };
        let consumed = unsafe { prepared.assume_init_ref() };
        assert!(consumed.pm_root().is_none());
        assert!(consumed.threads().is_none());
        assert!(consumed.ledger_plan().is_none());
        assert_eq!(pm_exit.wakes().as_slice(), &[wait]);
        assert_eq!(
            endpoint_authority.endpoint_epoch(pm_endpoint),
            Ok(pm_endpoint_epoch + 1)
        );
        assert_eq!(
            endpoint_authority.publication(pm_endpoint),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(
            endpoint_authority.wait_core().source_snapshot(pm_source),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            endpoint_authority
                .wait_core_mut()
                .take_result(pm_wait)
                .unwrap()
                .status,
            KernelStatus::ProcessExiting
        );
        assert_eq!(
            ledger.preflight_user_execution_admission(),
            Err(KernelStatus::ProcessExiting)
        );
        assert_eq!(pm_exit.value().process, pm_process);
        assert_eq!(pm_exit.value().cause, TerminationCause::ExitDeclared);
        assert_eq!(
            fault.address_space_fault_phase(pm_fact.address_space),
            Ok(AddressSpaceFaultPhase::Frozen)
        );
        assert_eq!(lifecycle.current_execution(), None);
        assert_eq!(
            lifecycle.process_lifecycle(pm_process),
            Ok(ProcessLifecycle::ExitPending)
        );
        assert_eq!(
            lifecycle.process_lifecycle(service_process),
            Ok(ProcessLifecycle::ExitPending)
        );
        assert_eq!(
            lifecycle.termination_fact(service_process).unwrap().cause,
            TerminationCause::StartFailed
        );
        assert_eq!(
            endpoint_authority.current_revocation(service_endpoint),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            machine_facets.current_revocation(service_clock),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(ledger.phase(), BootGenerationPhase::Unhealthy);
        assert_eq!(ledger.health().unwrap().started_mask, 0b011);
        assert_eq!(ledger.health().unwrap().ready_mask, 0b001);
        assert_eq!(
            ledger.health().unwrap().unhealthy,
            Some(
                crate::boot_generation_ledger::BootGenerationFirstFailure::Root {
                    root_index: 0,
                    reason: BootGenerationUnhealthyReason::PmLost
                }
            )
        );
        assert_eq!(
            ledger.exact_mm_start_failed_reply_facts(pm_fact),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(
            lifecycle.process_lifecycle(mm_process),
            Ok(ProcessLifecycle::Live)
        );
        assert_eq!(ledger.root_termination_fact(mm_process), Ok(None));
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Armed);
        assert_eq!(memory_control.phase(), MemoryControlPhase::Prepared);
        let observed = endpoint_authority
            .wait_core_mut()
            .take_result(wait)
            .unwrap();
        if combined_wait {
            assert_eq!(observed.status, KernelStatus::Success);
            assert_eq!(observed.readiness, START_PERMIT_READY_TERMINAL);
            assert_eq!(observed.user_key, 0x92);
        } else {
            assert_eq!(observed.status, KernelStatus::ProviderDead);
            assert_eq!(observed.user_key, 0);
        }

        let replay = terminate_boot_pm(
            &mut ledger,
            &mut lifecycle,
            &mut endpoint_authority,
            &mut publication_permits,
            &mut handoff,
            &mut audit_invocations,
            &mut memory_control,
            &mut machine_facets,
            &mut DeviceAuthority::<0, 0>::new(),
            &mut fault,
            &mut resident,
            pm_process,
            ExitOperationId::new(0x94).unwrap(),
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        assert_eq!(replay.value(), pm_exit.value());
        assert_eq!(
            endpoint_authority.endpoint_epoch(pm_endpoint),
            Ok(pm_endpoint_epoch + 1)
        );
        assert!(replay.wakes().as_slice().is_empty());
        assert_eq!(
            lifecycle.process_lifecycle(mm_process),
            Ok(ProcessLifecycle::Live)
        );
        assert_eq!(ledger.root_termination_fact(mm_process), Ok(None));
        // Kernel progress selects the actual remaining MM after PM closes user resumption;
        // the unstarted child was already terminalized and must never be selected again.
        assert_eq!(
            ledger
                .next_pm_terminated_root_d90()
                .unwrap()
                .unwrap()
                .process(),
            mm_process
        );
        let handoff_object = materializer.initial_handle_object(1, 2).unwrap();
        let control_object = materializer.initial_handle_object(1, 3).unwrap();
        let armed = handoff.armed_fact(handoff_object, mm_fact).unwrap();
        let mm_exit_id = ExitOperationId::new(0x95).unwrap();
        let prepared = crate::boot_start::prepare_pre_ready_boot_mm_exit_d90(
            &ledger,
            &lifecycle,
            &memory_control,
            &handoff,
            &endpoint_authority,
            &fault,
            mm_process,
            mm_exit_id,
            TerminationCause::Fault,
            TerminationActor::Kernel,
            11,
        )
        .unwrap();
        assert_eq!(
            lifecycle.process_lifecycle(mm_process),
            Ok(ProcessLifecycle::Live)
        );
        assert_eq!(memory_control.phase(), MemoryControlPhase::Prepared);
        assert!(crate::boot_start::prepare_boot_mm_exit_d90(
            &ledger,
            &lifecycle,
            &memory_control,
            &source_objects,
            &handoff,
            &endpoint_authority,
            &fault,
            mm_process,
            mm_exit_id,
            TerminationCause::Fault,
            TerminationActor::Kernel,
            11,
        )
        .is_err());
        // A different handoff authority between prepare and commit must reject before freeze.
        assert!(crate::boot_start::commit_boot_mm_d90(
            &mut ledger,
            &mut lifecycle,
            &mut memory_control,
            &mut source_objects,
            &BootMemoryHandoffAuthority::new(),
            &mut endpoint_authority,
            &mut fault,
            prepared,
        )
        .is_err());
        assert_eq!(
            lifecycle.process_lifecycle(mm_process),
            Ok(ProcessLifecycle::Live)
        );
        assert_eq!(ledger.root_termination_fact(mm_process), Ok(None));
        assert_eq!(memory_control.phase(), MemoryControlPhase::Prepared);
        assert_eq!(handoff.armed_fact(handoff_object, mm_fact), Ok(armed));
        let prepared = crate::boot_start::prepare_pre_ready_boot_mm_exit_d90(
            &ledger,
            &lifecycle,
            &memory_control,
            &handoff,
            &endpoint_authority,
            &fault,
            mm_process,
            mm_exit_id,
            TerminationCause::Fault,
            TerminationActor::Kernel,
            11,
        )
        .unwrap();
        let mut prepared = core::mem::MaybeUninit::new(prepared);
        let prepared_ref = unsafe { prepared.assume_init_ref() };
        assert!(prepared_ref.is_pre_ready());
        crate::boot_start::revalidate_boot_mm_d90(
            &ledger,
            &lifecycle,
            &memory_control,
            &source_objects,
            &handoff,
            &endpoint_authority,
            &fault,
            prepared_ref,
        )
        .unwrap();
        unsafe {
            crate::boot_start::commit_prevalidated_boot_mm_d90_in_place(
                &mut ledger,
                &mut lifecycle,
                &mut memory_control,
                &mut source_objects,
                &mut endpoint_authority,
                &mut fault,
                prepared.as_mut_ptr(),
            );
        }
        let mm_exit = ledger.root_termination_fact(mm_process).unwrap().unwrap();
        assert_eq!(lifecycle.termination_fact(mm_process), Ok(mm_exit));
        assert_eq!(
            lifecycle.process_lifecycle(mm_process),
            Ok(ProcessLifecycle::ExitPending)
        );
        assert_eq!(
            fault.address_space_fault_phase(mm_fact.address_space),
            Ok(AddressSpaceFaultPhase::Frozen)
        );
        assert_eq!(handoff.armed_fact(handoff_object, mm_fact), Ok(armed));
        assert_eq!(memory_control.phase(), MemoryControlPhase::Prepared);
        assert_eq!(
            memory_control.active_fact(control_object, mm_fact),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(ledger.health().unwrap().started_mask, 0b011);
        assert_eq!(ledger.health().unwrap().ready_mask, 0b001);
        assert_eq!(
            ledger.preflight_user_execution_admission(),
            Err(KernelStatus::ProcessExiting)
        );
        assert_eq!(
            ledger.health().unwrap().unhealthy,
            Some(
                crate::boot_generation_ledger::BootGenerationFirstFailure::Root {
                    root_index: 0,
                    reason: BootGenerationUnhealthyReason::PmLost,
                }
            )
        );
        let mm_replay = crate::boot_start::terminate_boot_mm(
            &mut ledger,
            &mut lifecycle,
            &mut memory_control,
            &mut source_objects,
            &handoff,
            &mut endpoint_authority,
            &mut fault,
            mm_process,
            mm_exit_id,
            TerminationCause::Fault,
            TerminationActor::Kernel,
            11,
        )
        .unwrap();
        assert_eq!(mm_replay.value(), &mm_exit);
        assert!(mm_replay.wakes().as_slice().is_empty());
        assert!(ledger.preflight_root_loss_state(mm_process).is_err());
        assert!(ledger.preflight_mm_loss_state(mm_process).is_err());
        assert_eq!(ledger.next_pm_terminated_root_d90(), Ok(None));
    }

    #[test]
    fn pm_ready_failure_records_first_cause_and_returns_all_unstarted_producers() {
        let mut audit_invocations = InvocationArena::<4>::new();
        let bytes = semantic_three_root_bundle();
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &THREE_ROOT_POLICY).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = ManuallyDrop::new(materializer::<9, 21, 3>(&transaction).unwrap());
        let mut lifecycle = heap_three_root_lifecycle();
        let mut resident = ThreeRootMaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut resident_gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<3, 3>::armed_for_test();
        advance_three_root_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut resident_gateway,
        );

        let mut endpoint_arena = EndpointArena::<2, 4>::new();
        let mut endpoint_waits = WaitCore::<3, 6, 2>::new();
        let mut publication_permits = PublicationPermitArena::<2>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        let mut endpoint_authority =
            EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        materializer
            .prepare_initial_handle_producers(
                &mut transaction,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        let pm_process = materializer.initial_handle_object(0, 0).unwrap();
        let mm_permit = materializer.initial_handle_object(0, 1).unwrap();
        let service_permit = materializer.initial_handle_object(0, 2).unwrap();
        let mm_process = materializer.initial_handle_object(1, 0).unwrap();
        let handoff_object = materializer.initial_handle_object(1, 2).unwrap();
        let service_process = materializer.initial_handle_object(2, 0).unwrap();
        let service_endpoint = materializer.initial_handle_object(2, 1).unwrap();
        let service_clock = materializer.initial_handle_object(2, 2).unwrap();
        materializer
            .stage_prepared_initial_handles(
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        materializer
            .commit_resident_receipts(&mut transaction)
            .unwrap();
        drop(transaction);
        acknowledge_exact_source(&mut ledger).unwrap();

        let pm_fact = materializer
            .start_pm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                Deadline::new(1_001, 9),
            )
            .unwrap();
        endpoint_authority
            .wait_core_mut()
            .bind_thread(ThreadKey::new(pm_fact.thread.slot, pm_fact.thread.generation).unwrap())
            .unwrap();
        assert_eq!(ledger.health().unwrap().started_mask, 0b001);
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Prepared);
        assert!(handoff.current_revocation(handoff_object).is_ok());

        // InitializationFailed is reserved for the typed ReadyFailed route. The generic PM-loss
        // entry cannot manufacture the failure classification or bypass its non-zero digest.
        assert_eq!(
            terminate_boot_pm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut audit_invocations,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                pm_process,
                ExitOperationId::new(0xA5).unwrap(),
                TerminationCause::InitializationFailed,
                TerminationActor::ProcessSelf,
                7,
            )
            .unwrap_err(),
            crate::boot_start::BootPmTerminationError::AuthorityRejected(
                KernelStatus::InvalidDescriptor
            )
        );
        assert_eq!(ledger.phase(), BootGenerationPhase::Active);
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Prepared);

        let failure_digest = [0xA6; 32];
        let failed = materializer
            .fail_pm_ready(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut audit_invocations,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                pm_process,
                ExitOperationId::new(0xA6).unwrap(),
                7,
                failure_digest,
            )
            .unwrap();
        assert!(failed.wakes().as_slice().is_empty());
        assert!(materializer.pm_ready_failure_cleanup_pending());
        assert_eq!(failed.value().process, pm_process);
        assert_eq!(failed.value().cause, TerminationCause::InitializationFailed);
        assert_eq!(failed.value().actor, TerminationActor::ProcessSelf);
        assert_eq!(failed.value().status, 7);
        assert_eq!(ledger.phase(), BootGenerationPhase::Unhealthy);
        assert_eq!(ledger.health().unwrap().started_mask, 0b001);
        assert_eq!(
            ledger.health().unwrap().unhealthy,
            Some(
                crate::boot_generation_ledger::BootGenerationFirstFailure::Root {
                    root_index: 0,
                    reason: BootGenerationUnhealthyReason::RootReadyFailed
                }
            )
        );
        assert_eq!(
            ledger.observe_root_ready_failure(pm_process, failure_digest),
            Ok(())
        );
        assert_eq!(
            lifecycle.process_lifecycle(pm_process),
            Ok(ProcessLifecycle::ExitPending)
        );
        assert_eq!(
            lifecycle.reclaim_requires_ipc(pm_process, ExitOperationId::new(0xA6).unwrap()),
            Ok(true)
        );
        for child in [mm_process, service_process] {
            assert_eq!(
                lifecycle.process_lifecycle(child),
                Ok(ProcessLifecycle::ExitPending)
            );
            assert_eq!(
                lifecycle.termination_fact(child).unwrap().cause,
                TerminationCause::StartFailed
            );
        }
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Vacant);
        assert_eq!(
            handoff.current_revocation(handoff_object),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            endpoint_authority.current_revocation(service_endpoint),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            machine_facets.current_revocation(service_clock),
            Err(KernelStatus::StaleHandle)
        );

        // Both still-unstarted permits become terminally observable, including the MM permit
        // whose private handoff object was returned in the same transaction.
        let observer = ThreadKey::new(2, 1).unwrap();
        endpoint_authority
            .wait_core_mut()
            .bind_thread(observer)
            .unwrap();
        for permit in [mm_permit, service_permit] {
            let source = ledger
                .resolve_start_permit_wait_source(permit, START_PERMIT_READY_TERMINAL)
                .unwrap();
            let WaitStart::Immediate(observed) = endpoint_authority
                .wait_core_mut()
                .prepare_wait(
                    observer,
                    &[WaitSpec {
                        source,
                        interests: START_PERMIT_READY_TERMINAL,
                        observed_sequence: 0,
                        user_key: 0xA6,
                    }],
                    Deadline::new(1_100, 9),
                    Deadline::new(1_002, 9),
                )
                .unwrap()
            else {
                panic!("PM ReadyFailed must terminalize every unstarted permit")
            };
            assert_eq!(observed.readiness, START_PERMIT_READY_TERMINAL);
        }

        let repeated = materializer
            .fail_pm_ready(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut audit_invocations,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                pm_process,
                ExitOperationId::new(0xA6).unwrap(),
                7,
                failure_digest,
            )
            .unwrap();
        assert_eq!(repeated.value(), failed.value());
        assert!(repeated.wakes().as_slice().is_empty());
        assert_eq!(
            materializer
                .fail_pm_ready(
                    &mut ledger,
                    &mut lifecycle,
                    &mut endpoint_authority,
                    &mut publication_permits,
                    &mut handoff,
                    &mut audit_invocations,
                    &mut memory_control,
                    &mut machine_facets,
                    &mut DeviceAuthority::<0, 0>::new(),
                    &mut fault,
                    &mut resident,
                    pm_process,
                    ExitOperationId::new(0xA6).unwrap(),
                    7,
                    [0xA7; 32],
                )
                .unwrap_err(),
            BootMaterializerError::LedgerRejected(BootGenerationLedgerError::InvalidFailureFact)
        );
        assert_eq!(
            materializer
                .fail_pm_ready(
                    &mut ledger,
                    &mut lifecycle,
                    &mut endpoint_authority,
                    &mut publication_permits,
                    &mut handoff,
                    &mut audit_invocations,
                    &mut memory_control,
                    &mut machine_facets,
                    &mut DeviceAuthority::<0, 0>::new(),
                    &mut fault,
                    &mut resident,
                    pm_process,
                    ExitOperationId::new(0xA6).unwrap(),
                    8,
                    failure_digest,
                )
                .unwrap_err(),
            BootMaterializerError::AuthorityRejected(KernelStatus::AlreadyCompleted)
        );
    }

    #[test]
    fn mm_start_recheck_failure_releases_handoff_and_unpins_pm_permit_terminally() {
        let mut audit_invocations = InvocationArena::<4>::new();
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = ManuallyDrop::new(materializer::<6, 14, 2>(&transaction).unwrap());
        let mut lifecycle = MaterializerAuth::new(NoopPublication::<2, 8>::new());
        let mut resident = MaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
        advance_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut gateway,
        );

        let mut endpoint_arena = EndpointArena::<1, 4>::new();
        let mut endpoint_waits = WaitCore::<2, 2, 1>::new();
        let mut publication_permits = PublicationPermitArena::<1>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        let mut endpoint_authority =
            EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        materializer
            .prepare_initial_handle_producers(
                &mut transaction,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        let pm_process = materializer.initial_handle_object(0, 0).unwrap();
        let mm_permit = materializer.initial_handle_object(0, 1).unwrap();
        let mm_process = materializer.initial_handle_object(1, 0).unwrap();
        let handoff_object = materializer.initial_handle_object(1, 2).unwrap();
        materializer
            .stage_prepared_initial_handles(
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        materializer
            .commit_resident_receipts(&mut transaction)
            .unwrap();
        drop(transaction);
        acknowledge_exact_source(&mut ledger).unwrap();
        let pm_fact = materializer
            .start_pm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                Deadline::new(1_001, 9),
            )
            .unwrap();
        let ready = ledger
            .record_root_ready_from_lifecycle_with_wait(
                lifecycle.preflight_boot_root_ready(pm_process).unwrap(),
                [0xA6; 32],
                endpoint_authority.wait_core_mut(),
            )
            .unwrap();
        assert!(ready.wakes().as_slice().is_empty());
        assert_eq!(
            ledger.exact_mm_start_failed_reply_facts(pm_fact),
            Err(KernelStatus::WrongState)
        );

        let terminal_source = ledger
            .resolve_start_permit_wait_source(mm_permit, START_PERMIT_READY_TERMINAL)
            .unwrap();
        let waiter = ThreadKey::new(0, 1).unwrap();
        endpoint_authority
            .wait_core_mut()
            .bind_thread(waiter)
            .unwrap();
        let terminal_wait = match endpoint_authority
            .wait_core_mut()
            .prepare_wait(
                waiter,
                &[WaitSpec {
                    source: terminal_source,
                    interests: START_PERMIT_READY_TERMINAL,
                    observed_sequence: 1,
                    user_key: 0x52,
                }],
                Deadline::new(1_100, 9),
                Deadline::new(1_001, 9),
            )
            .unwrap()
        {
            WaitStart::Prepared(wait) => wait,
            WaitStart::Immediate(_) => panic!("eligible permit is not terminal before StartCommit"),
        };
        assert_eq!(
            endpoint_authority
                .wait_core_mut()
                .commit_wait(terminal_wait, Deadline::new(1_001, 9))
                .unwrap(),
            WaitCommit::Waiting
        );

        assert_eq!(
            materializer.import_window_phase(),
            BootImportWindowPhase::Sealed
        );
        let closures_before_failure = lifecycle.test_translation_closures();
        let scrub_calls_before_failure = gateway.scrub_calls;
        let failure = materializer
            .start_mm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(u64::MAX, 9),
                &mut new_boot_start_scratch::<1>(),
            )
            .unwrap_err();
        assert_eq!(
            failure.error(),
            BootMaterializerError::AuthorityRejected(KernelStatus::DeadlineExceeded)
        );
        assert_eq!(failure.wakes().as_slice(), &[terminal_wait]);
        assert_eq!(ledger.phase(), BootGenerationPhase::Unhealthy);
        assert_eq!(ledger.health().unwrap().started_mask, 0b01);
        assert_eq!(ledger.health().unwrap().ready_mask, 0b01);
        assert_eq!(
            ledger.health().unwrap().unhealthy,
            Some(
                crate::boot_generation_ledger::BootGenerationFirstFailure::Root {
                    root_index: 1,
                    reason: BootGenerationUnhealthyReason::RootStartFailed
                }
            )
        );
        assert!(materializer.mm_start_failed());
        // The same whole-root fence closes both semantic and transport PTEs. The original
        // window retains its per-page scrub proofs without issuing another set of unmaps.
        assert_eq!(
            lifecycle.test_translation_closures(),
            closures_before_failure + 1
        );
        assert_eq!(
            materializer.import_window_phase(),
            BootImportWindowPhase::Closing
        );
        assert_eq!(gateway.scrub_calls, scrub_calls_before_failure);
        let (reply_pm, reply_mm, reply_termination) =
            ledger.exact_mm_start_failed_reply_facts(pm_fact).unwrap();
        assert_eq!(reply_pm.process(), pm_process);
        assert_eq!(reply_mm.process(), mm_process);
        assert_eq!(reply_termination.cause, TerminationCause::StartFailed);
        let mm_root_plan = ledger.root_start_plan_for_unpublished_rollback(1).unwrap();
        let mm_rollback = ledger
            .retained_terminal_root_fault_rollback(mm_root_plan)
            .unwrap();
        assert_eq!(mm_rollback.address_space(), reply_mm.address_space());
        assert!(ledger.preflight_root_view_lease(mm_root_plan).is_err());
        assert_eq!(
            crate::production_runtime::formal_mm_start_failure_status(reply_termination),
            Ok(KernelStatus::DeadlineExceeded)
        );
        let mut canonicalized = reply_termination;
        canonicalized.status = KernelStatus::OperationDenied as u64;
        for internal in [
            BootMaterializerError::WrongTransaction,
            BootMaterializerError::WrongPhase,
        ] {
            let remapped = crate::boot_runtime::materializer_status(internal);
            let from_fact =
                crate::production_runtime::formal_mm_start_failure_status(canonicalized).unwrap();
            assert_ne!(remapped, from_fact);
            assert_eq!(from_fact, KernelStatus::OperationDenied);
        }
        assert_eq!(
            lifecycle.termination_fact(mm_process),
            Ok(reply_termination)
        );
        let mut wrong_pm_fact = pm_fact;
        wrong_pm_fact.start_commit_sequence = wrong_pm_fact.start_commit_sequence.wrapping_add(1);
        assert_eq!(
            ledger.exact_mm_start_failed_reply_facts(wrong_pm_fact),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            lifecycle.process_lifecycle(pm_process),
            Ok(ProcessLifecycle::Live)
        );
        assert_eq!(
            lifecycle.process_lifecycle(mm_process),
            Ok(ProcessLifecycle::ExitPending)
        );
        let mm_address_space = ObjectRef::new(
            HandleType::AddressSpace,
            reply_mm.address_space().slot,
            reply_mm.address_space().generation,
        )
        .unwrap();
        assert_eq!(
            lifecycle.address_space_phase(mm_address_space),
            Ok(AddressSpacePhase::DetachedAwaitingScrub)
        );
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Vacant);
        assert_eq!(
            handoff.current_revocation(handoff_object),
            Err(KernelStatus::StaleHandle)
        );

        // The production progress path must reject a mismatched terminal fact without touching
        // the retained Closing request, then preserve the exact request across an uncertain
        // provider response and finish both pages through the same gate.
        let mut wrong_termination = reply_termination;
        wrong_termination.status = wrong_termination.status.wrapping_add(1);
        assert_eq!(
            materializer.progress_terminal_import_window(
                &ledger,
                &mut lifecycle,
                &mut gateway,
                &mut resident,
                None,
                wrong_termination,
            ),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            materializer.import_window_phase(),
            BootImportWindowPhase::Closing
        );
        assert!(matches!(
            materializer.prepare_start_failed_registry_retirement(&ledger, reply_termination),
            Err(BootMaterializerError::WrongPhase | BootMaterializerError::WrongTransaction)
        ));
        assert!(lifecycle.execution_inactive());
        assert_eq!(
            lifecycle.address_space_phase(mm_address_space),
            Ok(AddressSpacePhase::DetachedAwaitingScrub)
        );
        assert!(materializer
            .preflight_mm_start_failed_context(&ledger, reply_termination)
            .is_ok());
        gateway.retry_scrub_on_call = Some(gateway.scrub_calls + 1);
        assert_eq!(
            materializer.progress_terminal_import_window(
                &ledger,
                &mut lifecycle,
                &mut gateway,
                &mut resident,
                None,
                reply_termination,
            ),
            Err(KernelStatus::WouldBlock)
        );
        assert_eq!(
            materializer.import_window_phase(),
            BootImportWindowPhase::Closing
        );
        let first_request = {
            let window = materializer.import_window_for_test();
            assert_eq!(window.page_count(), 2);
            let request = window.scrub_request(0).unwrap();
            let stale = ScrubbedResidentReceipt::from_hivebase(
                request.page(),
                request.backing_operation() + 1,
            )
            .unwrap();
            assert!(matches!(
                window.prepare_recycle_page(0, stale, &resident),
                Err((KernelStatus::OperationDenied, _))
            ));
            assert_eq!(window.scrub_request(0), Ok(request));
            request
        };
        assert_eq!(
            materializer.import_window_for_test().scrub_request(0),
            Ok(first_request)
        );
        while materializer.import_window_phase() != BootImportWindowPhase::Closed {
            assert_eq!(
                materializer.progress_terminal_import_window(
                    &ledger,
                    &mut lifecycle,
                    &mut gateway,
                    &mut resident,
                    None,
                    reply_termination,
                ),
                Ok(true)
            );
        }
        assert_eq!(
            materializer.progress_terminal_import_window(
                &ledger,
                &mut lifecycle,
                &mut gateway,
                &mut resident,
                None,
                reply_termination,
            ),
            Ok(false)
        );
        let mut wrong_registry_termination = reply_termination;
        wrong_registry_termination.status = wrong_registry_termination.status.wrapping_add(1);
        assert!(matches!(
            materializer
                .prepare_start_failed_registry_retirement(&ledger, wrong_registry_termination,),
            Err(BootMaterializerError::WrongTransaction)
        ));
        let prepared_registry = materializer
            .prepare_start_failed_registry_retirement(&ledger, reply_termination)
            .unwrap();
        assert!(prepared_registry.started_mm().is_none());
        {
            let control_object = materializer.initial_handle_object(1, 3).unwrap();
            assert_eq!(control_object.kind, HandleType::MemoryControl);
            let mut devices = DeviceAuthority::<0, 0>::new();
            let router = crate::boot_memory_handoff::BootObjectRouter::new_with_memory_control(
                &mut endpoint_authority,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                Some(&mut devices),
            )
            .with_terminal_registry_retirement(Some(&prepared_registry));
            assert_eq!(
                router.preflight_memory_handoff_final_release(handoff_object, &reply_termination),
                Err(KernelStatus::OperationDenied)
            );
            assert_eq!(
                router.preflight_memory_control_final_release(control_object, &reply_termination),
                Err(KernelStatus::OperationDenied)
            );
        }
        assert_eq!(ledger.root_completion_record(1), Ok(None));
        assert_eq!(ledger.root_completion_acknowledged(1), Ok(false));
        drop(prepared_registry);
        assert_eq!(gateway.scrub_calls, scrub_calls_before_failure + 3);
        assert_eq!(
            lifecycle.test_translation_closures(),
            closures_before_failure + 1
        );
        assert_eq!(
            lifecycle.termination_fact(mm_process),
            Ok(reply_termination)
        );
        assert_eq!(
            lifecycle.process_lifecycle(pm_process),
            Ok(ProcessLifecycle::Live)
        );

        // MM StartCommit failure is a distinct partially published state: PM remains live and
        // its generation-local wait graph is still owned by the boot coordinator.  Unpublished
        // rollback must reject without changing any of those facts.
        let ledger_before = (ledger.phase(), ledger.health());
        let pm_lifecycle_before = lifecycle.process_lifecycle(pm_process);
        let mm_lifecycle_before = lifecycle.process_lifecycle(mm_process);
        let handoff_before = handoff.phase();
        let memory_control_before = memory_control.phase();
        let mm_wait_source_before =
            ledger.resolve_start_permit_wait_source(mm_permit, START_PERMIT_READY_TERMINAL);
        let rollback_pending_before = materializer.is_unpublished_rollback_pending();
        let mut rollback_objects = ObjectAuthority::<0, 0>::new();
        let mut rollback_waits = WaitCore::<2, 0, 0>::new();
        assert_eq!(
            materializer.rollback_published_pages(
                Some(&mut ledger),
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut rollback_objects,
                &mut rollback_waits,
                &mut resident,
            ),
            Err(BootMaterializerError::WrongPhase)
        );
        assert_eq!((ledger.phase(), ledger.health()), ledger_before);
        assert_eq!(lifecycle.process_lifecycle(pm_process), pm_lifecycle_before);
        assert_eq!(lifecycle.process_lifecycle(mm_process), mm_lifecycle_before);
        assert_eq!(handoff.phase(), handoff_before);
        assert_eq!(memory_control.phase(), memory_control_before);
        assert_eq!(
            ledger.resolve_start_permit_wait_source(mm_permit, START_PERMIT_READY_TERMINAL),
            mm_wait_source_before
        );
        assert_eq!(
            materializer.is_unpublished_rollback_pending(),
            rollback_pending_before
        );

        // The next PM trap is the sole terminal escape from this exact MM failure.  Reuse the
        // same production D90 composite: it must preserve MM's first cause while appending PM's
        // ProcessSelf/ExitDeclared fact, with no unpublished rollback interpretation.
        assert_eq!(endpoint_authority.wait_core_mut().registration_count(), 0);
        let mm_termination_before = lifecycle.termination_fact(mm_process).unwrap();
        let pm_exit = terminate_boot_pm(
            &mut ledger,
            &mut lifecycle,
            &mut endpoint_authority,
            &mut publication_permits,
            &mut handoff,
            &mut audit_invocations,
            &mut memory_control,
            &mut machine_facets,
            &mut DeviceAuthority::<0, 0>::new(),
            &mut fault,
            &mut resident,
            pm_process,
            ExitOperationId::new(0xA7).unwrap(),
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0x55,
        )
        .unwrap();
        assert!(pm_exit.wakes().as_slice().is_empty());
        assert_eq!(
            lifecycle.process_lifecycle(pm_process),
            Ok(ProcessLifecycle::ExitPending)
        );
        assert_eq!(
            lifecycle.termination_fact(mm_process),
            Ok(mm_termination_before)
        );
        let pm_termination = lifecycle.termination_fact(pm_process).unwrap();
        assert_eq!(pm_termination.cause, TerminationCause::ExitDeclared);
        assert_eq!(pm_termination.actor, TerminationActor::ProcessSelf);
        assert_eq!(pm_termination.status, 0x55);
        assert_eq!(
            ledger.root_termination_fact(pm_process),
            Ok(Some(pm_termination))
        );
        assert_eq!(
            ledger.health().unwrap().unhealthy,
            Some(
                crate::boot_generation_ledger::BootGenerationFirstFailure::Root {
                    root_index: 1,
                    reason: BootGenerationUnhealthyReason::RootStartFailed
                }
            )
        );
        assert_eq!(
            ledger
                .rolled_back_generation_roots()
                .unwrap()
                .map(|termination| termination.process)
                .collect::<Vec<_>>(),
            vec![mm_process]
        );

        let replay = terminate_boot_pm(
            &mut ledger,
            &mut lifecycle,
            &mut endpoint_authority,
            &mut publication_permits,
            &mut handoff,
            &mut audit_invocations,
            &mut memory_control,
            &mut machine_facets,
            &mut DeviceAuthority::<0, 0>::new(),
            &mut fault,
            &mut resident,
            pm_process,
            ExitOperationId::new(0xA7).unwrap(),
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0x55,
        )
        .unwrap();
        assert_eq!(replay.value(), &pm_termination);
        assert!(replay.wakes().as_slice().is_empty());
        assert!(matches!(
            terminate_boot_pm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut audit_invocations,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                pm_process,
                ExitOperationId::new(0xA7).unwrap(),
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                0x56,
            ),
            Err(
                crate::boot_start::BootPmTerminationError::AuthorityRejected(
                    KernelStatus::AlreadyCompleted
                )
            )
        ));
    }

    #[test]
    fn pm_start_recheck_failure_is_terminal_and_publishes_no_auxiliary_authority() {
        let mut audit_invocations = InvocationArena::<4>::new();
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = ManuallyDrop::new(materializer::<6, 14, 2>(&transaction).unwrap());
        let mut lifecycle = MaterializerAuth::new(NoopPublication::<2, 8>::new());
        let mut resident = MaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
        advance_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut gateway,
        );

        let mut endpoint_arena = EndpointArena::<1, 4>::new();
        let mut endpoint_waits = WaitCore::<2, 2, 0>::new();
        let mut publication_permits = PublicationPermitArena::<1>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        let mut endpoint_authority =
            EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        materializer
            .prepare_initial_handle_producers(
                &mut transaction,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        let pm_process = materializer.initial_handle_object(0, 0).unwrap();
        let mm_process = materializer.initial_handle_object(1, 0).unwrap();
        let mm_permit = materializer.initial_handle_object(0, 1).unwrap();
        let endpoint = materializer.initial_handle_object(0, 2).unwrap();
        let gateway_facet = materializer.initial_handle_object(0, 3).unwrap();
        let clock_facet = materializer.initial_handle_object(0, 4).unwrap();
        materializer
            .stage_prepared_initial_handles(
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        materializer
            .commit_resident_receipts(&mut transaction)
            .unwrap();
        drop(transaction);
        acknowledge_exact_source(&mut ledger).unwrap();

        assert_eq!(
            materializer.start_pm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                Deadline::new(u64::MAX, 9),
            ),
            Err(BootMaterializerError::AuthorityRejected(
                KernelStatus::DeadlineExceeded
            ))
        );
        assert_eq!(ledger.phase(), BootGenerationPhase::Unhealthy);
        assert_eq!(ledger.health().unwrap().started_mask, 0);
        assert_eq!(
            ledger.health().unwrap().unhealthy,
            Some(
                crate::boot_generation_ledger::BootGenerationFirstFailure::Root {
                    root_index: 0,
                    reason: BootGenerationUnhealthyReason::RootStartFailed
                }
            )
        );
        assert!(ledger.is_exact_pm_start_failed());
        assert!(!ledger.unpublished_root_leases_ready_for_rollback());
        assert_eq!(
            lifecycle.process_lifecycle(pm_process),
            Ok(ProcessLifecycle::ExitPending)
        );
        assert_eq!(
            endpoint_authority.publication(endpoint),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            machine_facets.current_revocation(gateway_facet),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            machine_facets.current_revocation(clock_facet),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Prepared);

        // A failed PM StartCommit still owns the non-PM staged producer graph.  It must not be
        // reinterpreted as an unpublished rollback; the rejection must leave every observable
        // generation and authority fact untouched.
        let ledger_before = (ledger.phase(), ledger.health());
        let pm_lifecycle_before = lifecycle.process_lifecycle(pm_process);
        let endpoint_before = endpoint_authority.publication(endpoint);
        let gateway_facet_before = machine_facets.current_revocation(gateway_facet);
        let clock_facet_before = machine_facets.current_revocation(clock_facet);
        let handoff_before = handoff.phase();
        let memory_control_before = memory_control.phase();
        let rollback_pending_before = materializer.is_unpublished_rollback_pending();
        let mut rollback_objects = ObjectAuthority::<0, 0>::new();
        let mut rollback_waits = WaitCore::<2, 0, 0>::new();
        assert_eq!(
            materializer.rollback_published_pages(
                Some(&mut ledger),
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut rollback_objects,
                &mut rollback_waits,
                &mut resident,
            ),
            Err(BootMaterializerError::WrongPhase)
        );
        assert_eq!((ledger.phase(), ledger.health()), ledger_before);
        assert_eq!(lifecycle.process_lifecycle(pm_process), pm_lifecycle_before);
        assert_eq!(endpoint_authority.publication(endpoint), endpoint_before);
        assert_eq!(
            machine_facets.current_revocation(gateway_facet),
            gateway_facet_before
        );
        assert_eq!(
            machine_facets.current_revocation(clock_facet),
            clock_facet_before
        );
        assert_eq!(handoff.phase(), handoff_before);
        assert_eq!(memory_control.phase(), memory_control_before);
        assert_eq!(
            materializer.is_unpublished_rollback_pending(),
            rollback_pending_before
        );

        // The PM failure terminal commit leaves every child StartPermit source in the exact
        // terminal state until the typed-child normalizer consumes it.  The normalizer must
        // destroy that source exactly once, then the ordinary D130 tail retires the materializer
        // resources while the failed ledger remains Unhealthy.  A replay is a no-op and cannot
        // advance any object generation a second time.
        let child_wait_source = ledger
            .resolve_start_permit_wait_source(mm_permit, START_PERMIT_READY_TERMINAL)
            .unwrap();
        assert!(ledger
            .preflight_pm_start_failed_normalization(
                ledger.health().unwrap().generation,
                endpoint_authority.wait_core_mut(),
            )
            .is_ok());
        assert_eq!(
            materializer.normalize_pm_start_failed_children(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            ),
            Ok(true)
        );
        assert_eq!(
            ledger.resolve_start_permit_wait_source(mm_permit, START_PERMIT_READY_TERMINAL),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            materializer.normalize_pm_start_failed_children(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            ),
            Ok(false)
        );
        assert_eq!(
            ledger.resolve_start_permit_wait_source(mm_permit, START_PERMIT_READY_TERMINAL),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            endpoint_authority
                .wait_core_mut()
                .source_snapshot(child_wait_source),
            Err(KernelStatus::StaleHandle)
        );
        let rollback = materializer
            .rollback_published_pages(
                Some(&mut ledger),
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut ObjectAuthority::<0, 0>::new(),
                endpoint_authority.wait_core_mut(),
                &mut resident,
            )
            .unwrap()
            .retired_receipt()
            .expect("typed PM child normalization must retire the local materializer journal");
        assert_eq!(ledger.phase(), BootGenerationPhase::Unhealthy);
        let mut forbidden = LostThenCorrelatingRollbackExchange::new();
        assert_eq!(
            close_production_inventory_rollback(&mut ledger, rollback, &mut forbidden),
            Err((KernelStatus::WrongState, rollback))
        );
        assert_eq!(
            forbidden.attempts, 0,
            "Unhealthy belongs to post-Frozen D90 and must never emit CommitRolledBack"
        );
        assert_eq!(
            lifecycle.process_lifecycle(mm_process),
            Ok(ProcessLifecycle::Completed)
        );
    }

    #[test]
    fn root_view_adoption_rejects_a_wrong_ledger_without_any_publication() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = boxed_materializer::<6, 14, 2>(&transaction).unwrap();
        let mut lifecycle = MaterializerAuth::new(NoopPublication::<2, 8>::new());
        let mut resident = MaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
        let (root0, root1) = advance_fixture_to_install_prepared(
            &mut materializer,
            &transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut gateway,
        );

        // Same semantic generation, but no inventory binding: ledger adoption must reject before
        // the first token, resident attachment, or PTE is committed.
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut rejected_ledger = BootGenerationLedger::new();
        let mut rejected_transaction = rejected_ledger.begin(source).unwrap();
        assert_eq!(
            rejected_transaction.phase(),
            BootGenerationPhase::BlueprintDerived
        );
        assert_eq!(
            materializer.publish_prepared_pages(
                &mut rejected_transaction,
                &mut lifecycle,
                &mut fault,
                &mut resident,
            ),
            Err(BootMaterializerError::LedgerRejected(
                BootGenerationLedgerError::WrongPhase
            ))
        );
        assert_eq!(transaction.phase(), BootGenerationPhase::InventoryBound);
        assert_eq!(
            rejected_transaction.phase(),
            BootGenerationPhase::BlueprintDerived
        );
        for layout in [root0, root1] {
            assert_eq!(
                fault.address_space_fault_phase(layout.address_space()),
                Ok(AddressSpaceFaultPhase::Staged)
            );
            let space = ObjectRef::new(
                HandleType::AddressSpace,
                layout.address_space().slot,
                layout.address_space().generation,
            )
            .unwrap();
            assert_eq!(
                lifecycle.address_space_phase(space),
                Ok(AddressSpacePhase::Building)
            );
        }

        materializer
            .publish_prepared_pages(&mut transaction, &mut lifecycle, &mut fault, &mut resident)
            .unwrap();
        assert_eq!(
            transaction.phase(),
            BootGenerationPhase::RootViewsUnpublished
        );
        drop(rejected_transaction);
        drop(transaction);
        let mut objects = ObjectAuthority::<0, 0>::new();
        let mut waits = WaitCore::<2, 0, 0>::new();
        materializer
            .rollback_published_pages(
                Some(&mut ledger),
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut objects,
                &mut waits,
                &mut resident,
            )
            .unwrap();
        assert_eq!(ledger.phase(), BootGenerationPhase::InventoryBound);
        for root_index in 0..2 {
            assert_eq!(ledger.root_completion_record(root_index), Ok(None));
            assert_eq!(ledger.root_completion_acknowledged(root_index), Ok(false));
        }
    }

    #[test]
    fn root_view_adoption_restores_every_token_after_late_fault_preflight_rejection() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = boxed_materializer::<6, 14, 2>(&transaction).unwrap();
        let mut lifecycle = MaterializerAuth::new(NoopPublication::<2, 8>::new());
        let mut resident = MaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
        let (root0, root1) = advance_fixture_to_install_prepared(
            &mut materializer,
            &transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut gateway,
        );

        // Reject the second preflight only.  The first staged token must be restored rather than
        // becoming an unpublished lease or allowing a prefix of PTE publication.
        fault
            .test_set_initial_view_preflight_pending(root1.address_space(), 1)
            .unwrap();
        assert_eq!(
            materializer.publish_prepared_pages(
                &mut transaction,
                &mut lifecycle,
                &mut fault,
                &mut resident,
            ),
            Err(BootMaterializerError::AuthorityRejected(
                KernelStatus::OperationDenied
            ))
        );
        assert_eq!(transaction.phase(), BootGenerationPhase::InventoryBound);
        for layout in [root0, root1] {
            assert_eq!(
                fault.address_space_fault_phase(layout.address_space()),
                Ok(AddressSpaceFaultPhase::Staged)
            );
            let space = ObjectRef::new(
                HandleType::AddressSpace,
                layout.address_space().slot,
                layout.address_space().generation,
            )
            .unwrap();
            assert_eq!(
                lifecycle.address_space_phase(space),
                Ok(AddressSpacePhase::Building)
            );
        }

        fault
            .test_set_initial_view_preflight_pending(root1.address_space(), 0)
            .unwrap();
        materializer
            .publish_prepared_pages(&mut transaction, &mut lifecycle, &mut fault, &mut resident)
            .unwrap();
        assert_eq!(
            transaction.phase(),
            BootGenerationPhase::RootViewsUnpublished
        );
        for layout in [root0, root1] {
            assert_eq!(
                fault.address_space_fault_phase(layout.address_space()),
                Ok(AddressSpaceFaultPhase::Unpublished)
            );
        }
        drop(transaction);
        let mut objects = ObjectAuthority::<0, 0>::new();
        let mut waits = WaitCore::<2, 0, 0>::new();
        materializer
            .rollback_published_pages(
                Some(&mut ledger),
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut objects,
                &mut waits,
                &mut resident,
            )
            .unwrap();
        assert_eq!(ledger.phase(), BootGenerationPhase::InventoryBound);
    }

    #[test]
    fn typed_producer_failure_reclaims_the_unpublished_endpoint_graph() {
        let mut audit_invocations = InvocationArena::<4>::new();
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = materializer::<6, 14, 2>(&transaction).unwrap();
        let mut lifecycle = MaterializerAuth::new(NoopPublication::<2, 8>::new());
        let mut resident = MaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
        advance_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut gateway,
        );

        let mut endpoint_arena = EndpointArena::<1, 4>::new();
        let mut endpoint_waits = WaitCore::<2, 2, 0>::new();
        let mut no_publication_capacity = PublicationPermitArena::<0>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        let endpoint = ObjectRef::new(HandleType::Endpoint, 0, 1).unwrap();
        {
            let mut endpoint_authority =
                EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
            assert_eq!(
                materializer.prepare_initial_handle_producers(
                    &mut transaction,
                    &mut lifecycle,
                    &mut endpoint_authority,
                    &mut no_publication_capacity,
                    &mut handoff,
                    &mut memory_control,
                    &mut machine_facets,
                    &mut DeviceAuthority::<0, 0>::new(),
                    &mut audit_invocations,
                ),
                Err(BootMaterializerError::AuthorityRejected(
                    KernelStatus::ResourceExhausted
                ))
            );
            assert_eq!(
                endpoint_authority.current_revocation(endpoint),
                Err(KernelStatus::StaleHandle)
            );
        }
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Vacant);
        assert_eq!(materializer.initial_handle_object(0, 0), None);
        drop(transaction);
        let mut objects = ObjectAuthority::<0, 0>::new();
        let mut waits = WaitCore::<2, 0, 0>::new();
        let rollback = materializer
            .rollback_published_pages(
                Some(&mut ledger),
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut objects,
                &mut waits,
                &mut resident,
            )
            .unwrap()
            .retired_receipt()
            .expect("prepublication rollback must retire the complete materializer");
        assert_eq!(rollback.released_root_launches(), 2);
        assert_eq!(rollback.released_address_spaces(), 2);
        assert_eq!(ledger.phase(), BootGenerationPhase::InventoryBound);
        assert_eq!(
            fault.address_space_fault_phase(
                AddressSpaceId::new(0, 1).expect("fixture root address space")
            ),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            fault.address_space_fault_phase(
                AddressSpaceId::new(1, 1).expect("fixture root address space")
            ),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn post_draft_scrub_failure_enters_root_views_rollback_pending_and_retries() {
        let mut audit_invocations = InvocationArena::<4>::new();
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = boxed_materializer::<6, 14, 2>(&transaction).unwrap();
        let mut lifecycle = MaterializerAuth::new(NoopPublication::<2, 8>::new());
        let mut resident = MaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
        advance_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut gateway,
        );

        // Fail typed producer preparation before any handle staging, leaving exact drafts for
        // the RootViews-owned rollback path.
        let mut endpoint_arena = EndpointArena::<1, 4>::new();
        let mut endpoint_waits = WaitCore::<2, 2, 0>::new();
        let mut no_publication_capacity = PublicationPermitArena::<0>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        {
            let mut endpoint_authority =
                EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
            assert_eq!(
                materializer.prepare_initial_handle_producers(
                    &mut transaction,
                    &mut lifecycle,
                    &mut endpoint_authority,
                    &mut no_publication_capacity,
                    &mut handoff,
                    &mut memory_control,
                    &mut machine_facets,
                    &mut DeviceAuthority::<0, 0>::new(),
                    &mut audit_invocations,
                ),
                Err(BootMaterializerError::AuthorityRejected(
                    KernelStatus::ResourceExhausted
                ))
            );
        }
        // The prestart import close scrubs two transport pages.  Fail the first subsequent
        // lifecycle resident scrub, after draft detach has consumed both view leases.
        gateway.fail_scrub_on_call = Some(3);
        let mut objects = ObjectAuthority::<0, 0>::new();
        let mut waits = WaitCore::<2, 1, 1>::new();
        assert_eq!(
            transaction.rollback_published_pages(
                &mut materializer,
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut objects,
                &mut waits,
                &mut resident,
            ),
            Err(BootMaterializerError::AuthorityRejected(
                KernelStatus::ProviderDead
            ))
        );
        assert_eq!(
            transaction.phase(),
            BootGenerationPhase::RootViewsRollbackPending
        );
        assert!(materializer.is_unpublished_rollback_pending());
        for root_index in 0..2 {
            assert_eq!(transaction.root_completion_record(root_index), Ok(None));
            assert_eq!(
                transaction.root_completion_acknowledged(root_index),
                Ok(false)
            );
        }
        for slot in 0..2 {
            let space = AddressSpaceId::new(slot, 1).unwrap();
            assert_eq!(
                fault.address_space_fault_phase(space),
                Err(KernelStatus::StaleHandle)
            );
            let object = ObjectRef::new(HandleType::AddressSpace, slot, 1).unwrap();
            assert_eq!(
                lifecycle.address_space_phase(object),
                Ok(AddressSpacePhase::DetachedAwaitingScrub)
            );
        }

        // All root final-release plans must be prepared before the first root commits.  An
        // active waiter on the later root therefore rejects the whole prepare pass without
        // recording a completion for root 0 or mutating its lifecycle.
        let blocked_draft = materializer.root_launch_draft_for_test(1).unwrap();
        let blocked_thread = ThreadKey::new(
            blocked_draft.thread().slot,
            blocked_draft.thread().generation,
        )
        .unwrap();
        waits.bind_thread(blocked_thread).unwrap();
        let blocked_source = waits.create_source().unwrap();
        let blocked_wait = match waits
            .prepare_wait(
                blocked_thread,
                &[crate::wait::WaitSpec {
                    source: blocked_source,
                    interests: 1,
                    observed_sequence: 0,
                    user_key: 0xD90,
                }],
                Deadline::new(100, 3),
                Deadline::new(1, 3),
            )
            .unwrap()
        {
            crate::wait::WaitStart::Prepared(wait) => wait,
            crate::wait::WaitStart::Immediate(_) => panic!("fresh source must not be ready"),
        };
        assert_eq!(
            waits.commit_wait(blocked_wait, Deadline::new(2, 3)),
            Ok(crate::wait::WaitCommit::Waiting)
        );
        assert_eq!(transaction.root_completion_record(0), Ok(None));
        let root_zero = materializer.root_launch_draft_for_test(0).unwrap();
        let root_zero_process = root_zero.process();
        let root_zero_address_space = ObjectRef::new(
            HandleType::AddressSpace,
            root_zero.address_space().slot,
            root_zero.address_space().generation,
        )
        .unwrap();
        let root_zero_as_phase = lifecycle
            .address_space_phase(root_zero_address_space)
            .unwrap();
        let root_zero_handle_snapshot = lifecycle.handles(root_zero_process).unwrap().snapshot_id();
        let root_zero_handles_quiescent =
            lifecycle.handles(root_zero_process).unwrap().is_quiescent();
        let root_zero_completion = transaction.root_completion_record(0).unwrap();
        let root_zero_ack = transaction.root_completion_acknowledged(0).unwrap();
        assert_eq!(
            lifecycle.process_lifecycle(root_zero_process),
            Ok(ProcessLifecycle::ExitPending)
        );
        assert_eq!(
            transaction.rollback_published_pages(
                &mut materializer,
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut objects,
                &mut waits,
                &mut resident,
            ),
            Err(BootMaterializerError::AuthorityRejected(
                KernelStatus::OperationDenied
            ))
        );
        assert_eq!(transaction.root_completion_record(0), Ok(None));
        assert_eq!(
            transaction.root_completion_record(0),
            Ok(root_zero_completion)
        );
        assert_eq!(
            transaction.root_completion_acknowledged(0),
            Ok(root_zero_ack)
        );
        assert_eq!(
            lifecycle.process_lifecycle(root_zero_process),
            Ok(ProcessLifecycle::ExitPending)
        );
        assert_eq!(
            lifecycle.address_space_phase(root_zero_address_space),
            Ok(root_zero_as_phase)
        );
        assert_eq!(
            lifecycle.handles(root_zero_process).unwrap().snapshot_id(),
            root_zero_handle_snapshot
        );
        assert_eq!(
            lifecycle.handles(root_zero_process).unwrap().is_quiescent(),
            root_zero_handles_quiescent
        );

        // Resolve the injected waiter and retry the same rollback.  The test below continues
        // through the normal exact completion path, proving the rejection did not poison it.
        waits.destroy_source(blocked_source).unwrap();
        assert_eq!(
            waits.take_result(blocked_wait).unwrap().status,
            KernelStatus::ProviderDead
        );

        let rollback = transaction
            .rollback_published_pages(
                &mut materializer,
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut objects,
                &mut waits,
                &mut resident,
            )
            .unwrap()
            .retired_receipt()
            .unwrap();
        assert_eq!(transaction.phase(), BootGenerationPhase::InventoryBound);
        assert_eq!(rollback.released_root_launches(), 2);
        assert_eq!(rollback.released_address_spaces(), 2);
        assert!(!materializer.is_unpublished_rollback_pending());
        let first_completions: [CompletionRecord; 2] = core::array::from_fn(|root_index| {
            assert_eq!(
                transaction.root_address_space_closure_fact(root_index),
                Ok(None)
            );
            let completion = transaction
                .root_completion_record(root_index)
                .unwrap()
                .expect("draft rollback must retain every exact root completion");
            assert_eq!(completion.termination.cause, TerminationCause::StartFailed);
            assert_eq!(completion.exit, completion.termination.exit);
            assert_eq!(
                completion.exit.raw(),
                completion.termination.lifecycle_epoch.raw()
            );
            assert_eq!(
                transaction.root_completion_acknowledged(root_index),
                Ok(true)
            );
            completion
        });
        for slot in 0..2 {
            assert_eq!(
                fault.address_space_fault_phase(AddressSpaceId::new(slot, 1).unwrap()),
                Err(KernelStatus::StaleHandle)
            );
        }

        let mut retry_materializer = boxed_materializer::<6, 14, 2>(&transaction).unwrap();
        let mut retry_gateway = FixtureBootResidentGateway::new();
        advance_fixture_to_launch_drafts(
            &mut retry_materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut retry_gateway,
        );
        let mut retry_endpoint_arena = EndpointArena::<1, 4>::new();
        let mut retry_endpoint_waits = WaitCore::<2, 2, 0>::new();
        let mut retry_no_publication_capacity = PublicationPermitArena::<0>::new();
        let mut retry_handoff = BootMemoryHandoffAuthority::new();
        let mut retry_memory_control = heap_memory_control();
        let mut retry_machine_facets = BootMachineFacetAuthority::new();
        {
            let mut retry_endpoint_authority =
                EndpointAuthority::new(&mut retry_endpoint_arena, &mut retry_endpoint_waits);
            assert_eq!(
                retry_materializer.prepare_initial_handle_producers(
                    &mut transaction,
                    &mut lifecycle,
                    &mut retry_endpoint_authority,
                    &mut retry_no_publication_capacity,
                    &mut retry_handoff,
                    &mut retry_memory_control,
                    &mut retry_machine_facets,
                    &mut DeviceAuthority::<0, 0>::new(),
                    &mut audit_invocations,
                ),
                Err(BootMaterializerError::AuthorityRejected(
                    KernelStatus::ResourceExhausted
                ))
            );
        }
        let second_rollback = transaction
            .rollback_published_pages(
                &mut retry_materializer,
                &mut lifecycle,
                &mut fault,
                &mut retry_gateway,
                &mut ObjectAuthority::<0, 0>::new(),
                &mut WaitCore::<2, 0, 0>::new(),
                &mut resident,
            )
            .unwrap()
            .retired_receipt()
            .unwrap();
        assert_eq!(transaction.phase(), BootGenerationPhase::InventoryBound);
        assert_eq!(second_rollback.released_root_launches(), 2);
        assert_eq!(second_rollback.released_address_spaces(), 2);
        let second_completions: [CompletionRecord; 2] = core::array::from_fn(|root_index| {
            assert_eq!(
                transaction.root_address_space_closure_fact(root_index),
                Ok(None)
            );
            let completion = transaction
                .root_completion_record(root_index)
                .unwrap()
                .expect("same-generation retry must atomically overwrite the retained tombstone");
            assert_eq!(
                transaction.root_completion_acknowledged(root_index),
                Ok(true)
            );
            completion
        });
        for root_index in 0..2 {
            let first = first_completions[root_index];
            let second = second_completions[root_index];
            assert_eq!(second.process.slot, first.process.slot);
            assert_eq!(second.process.generation, first.process.generation + 1);
            assert_eq!(
                second.address_space_closure.address_space().slot,
                first.address_space_closure.address_space().slot
            );
            assert_eq!(
                second.address_space_closure.address_space().generation,
                first.address_space_closure.address_space().generation + 1
            );
            assert_ne!(second.exit, first.exit);
        }
        drop(transaction);
        assert_eq!(ledger.phase(), BootGenerationPhase::InventoryBound);
    }

    #[test]
    fn same_generation_replacement_rejects_mismatched_current_facts_atomically() {
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let mut audit_invocations = InvocationArena::<4>::new();
                let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
                let sample_second_completion =
                    sample_same_generation_second_draft_rollback_completions(&bytes)[0];
                let authenticated =
                    verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
                let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
                let source =
                    prepare_boot_generation_materialization(semantic, source_lease(&bytes))
                        .unwrap();
                let mut ledger = BootGenerationLedger::new();
                let mut transaction = ledger.begin(source).unwrap();
                bind_test_inventory(&mut transaction);
                let mut materializer =
                    Box::new(boxed_materializer::<6, 14, 2>(&transaction).unwrap());
                let mut lifecycle = Box::new(MaterializerAuth::new(NoopPublication::<2, 8>::new()));
                let mut resident =
                    Box::new(MaterializerPages::new(ResidentCapabilityKey::for_test()));
                let mut gateway = Box::new(FixtureBootResidentGateway::new());
                let mut fault = Box::new(TestFaultAuthority::<2, 2>::armed_for_test());
                advance_fixture_to_launch_drafts(
                    &mut materializer,
                    &mut transaction,
                    &mut fault,
                    &mut lifecycle,
                    &mut resident,
                    &mut gateway,
                );
                let mut endpoint_arena = EndpointArena::<1, 4>::new();
                let mut endpoint_waits = WaitCore::<2, 2, 0>::new();
                let mut no_publication_capacity = PublicationPermitArena::<0>::new();
                let mut handoff = BootMemoryHandoffAuthority::new();
                let mut memory_control = heap_memory_control();
                let mut machine_facets = BootMachineFacetAuthority::new();
                {
                    let mut endpoint_authority =
                        EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
                    assert_eq!(
                        materializer.prepare_initial_handle_producers(
                            &mut transaction,
                            &mut lifecycle,
                            &mut endpoint_authority,
                            &mut no_publication_capacity,
                            &mut handoff,
                            &mut memory_control,
                            &mut machine_facets,
                            &mut DeviceAuthority::<0, 0>::new(),
                            &mut audit_invocations,
                        ),
                        Err(BootMaterializerError::AuthorityRejected(
                            KernelStatus::ResourceExhausted
                        ))
                    );
                }
                transaction
                    .rollback_published_pages(
                        &mut materializer,
                        &mut lifecycle,
                        &mut fault,
                        &mut *gateway,
                        &mut ObjectAuthority::<0, 0>::new(),
                        &mut WaitCore::<2, 0, 0>::new(),
                        &mut resident,
                    )
                    .unwrap()
                    .retired_receipt()
                    .unwrap();
                let first_completion = transaction
                    .root_completion_record(0)
                    .unwrap()
                    .expect("first same-generation rollback must retain completion");
                assert_eq!(transaction.root_completion_acknowledged(0), Ok(true));

                let mut retry_materializer = boxed_materializer::<6, 14, 2>(&transaction).unwrap();
                let mut retry_gateway = FixtureBootResidentGateway::new();
                advance_fixture_to_launch_drafts(
                    &mut retry_materializer,
                    &mut transaction,
                    &mut fault,
                    &mut lifecycle,
                    &mut resident,
                    &mut retry_gateway,
                );
                let mut retry_endpoint_arena = EndpointArena::<1, 4>::new();
                let mut retry_endpoint_waits = WaitCore::<2, 2, 0>::new();
                let mut retry_no_publication_capacity = PublicationPermitArena::<0>::new();
                let mut retry_handoff = BootMemoryHandoffAuthority::new();
                let mut retry_memory_control = heap_memory_control();
                let mut retry_machine_facets = BootMachineFacetAuthority::new();
                {
                    let mut retry_endpoint_authority = EndpointAuthority::new(
                        &mut retry_endpoint_arena,
                        &mut retry_endpoint_waits,
                    );
                    assert_eq!(
                        retry_materializer.prepare_initial_handle_producers(
                            &mut transaction,
                            &mut lifecycle,
                            &mut retry_endpoint_authority,
                            &mut retry_no_publication_capacity,
                            &mut retry_handoff,
                            &mut retry_memory_control,
                            &mut retry_machine_facets,
                            &mut DeviceAuthority::<0, 0>::new(),
                            &mut audit_invocations,
                        ),
                        Err(BootMaterializerError::AuthorityRejected(
                            KernelStatus::ResourceExhausted
                        ))
                    );
                }
                retry_gateway.fail_scrub_on_call = Some(3);
                let mut retry_objects = ObjectAuthority::<0, 0>::new();
                let mut retry_waits = WaitCore::<2, 0, 0>::new();
                assert_eq!(
                    transaction.rollback_published_pages(
                        &mut retry_materializer,
                        &mut lifecycle,
                        &mut fault,
                        &mut retry_gateway,
                        &mut retry_objects,
                        &mut retry_waits,
                        &mut resident,
                    ),
                    Err(BootMaterializerError::AuthorityRejected(
                        KernelStatus::ProviderDead
                    ))
                );
                assert_eq!(
                    transaction.phase(),
                    BootGenerationPhase::RootViewsRollbackPending
                );
                transaction
                    .force_unpublished_root_attempt_facts_for_test(
                        0,
                        first_completion.termination,
                        first_completion.address_space_closure,
                    )
                    .unwrap();
                let draft = retry_materializer.root_launch_draft_for_test(0).unwrap();
                let seal = retry_materializer.root_seal_digest_for_test(0).unwrap();
                assert_eq!(
                    transaction.record_root_views_rollback_completion(
                        0,
                        draft,
                        seal,
                        sample_second_completion,
                    ),
                    Err(BootGenerationLedgerError::InvalidFailureFact)
                );
                assert_eq!(
                    transaction.root_completion_record(0),
                    Ok(Some(first_completion))
                );
                assert_eq!(transaction.root_completion_acknowledged(0), Ok(true));
                assert_eq!(
                    transaction.acknowledge_unpublished_root_completion(
                        first_completion.process,
                        first_completion.exit
                    ),
                    Ok(())
                );
                transaction
                    .clear_unpublished_root_attempt_facts_for_test(0)
                    .unwrap();
                retry_gateway.fail_scrub_on_call = None;
                transaction
                    .rollback_published_pages(
                        &mut retry_materializer,
                        &mut lifecycle,
                        &mut fault,
                        &mut retry_gateway,
                        &mut retry_objects,
                        &mut retry_waits,
                        &mut resident,
                    )
                    .unwrap()
                    .retired_receipt()
                    .expect("retry rollback should retire cleanly after hostile validation");
                assert_eq!(transaction.phase(), BootGenerationPhase::InventoryBound);
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn same_generation_pure_early_rollback_preserves_latest_completion_tombstone() {
        let mut audit_invocations = InvocationArena::<4>::new();
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = boxed_materializer::<6, 14, 2>(&transaction).unwrap();
        let mut lifecycle = MaterializerAuth::new(NoopPublication::<2, 8>::new());
        let mut resident = MaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
        advance_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut gateway,
        );
        let mut endpoint_arena = EndpointArena::<1, 4>::new();
        let mut endpoint_waits = WaitCore::<2, 2, 0>::new();
        let mut no_publication_capacity = PublicationPermitArena::<0>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        {
            let mut endpoint_authority =
                EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
            assert_eq!(
                materializer.prepare_initial_handle_producers(
                    &mut transaction,
                    &mut lifecycle,
                    &mut endpoint_authority,
                    &mut no_publication_capacity,
                    &mut handoff,
                    &mut memory_control,
                    &mut machine_facets,
                    &mut DeviceAuthority::<0, 0>::new(),
                    &mut audit_invocations,
                ),
                Err(BootMaterializerError::AuthorityRejected(
                    KernelStatus::ResourceExhausted
                ))
            );
        }
        transaction
            .rollback_published_pages(
                &mut materializer,
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut ObjectAuthority::<0, 0>::new(),
                &mut WaitCore::<2, 0, 0>::new(),
                &mut resident,
            )
            .unwrap()
            .retired_receipt()
            .unwrap();
        let first_completions: [CompletionRecord; 2] = core::array::from_fn(|root_index| {
            transaction
                .root_completion_record(root_index)
                .unwrap()
                .expect("first rollback must retain canonical tombstones")
        });

        let mut retry_materializer = boxed_materializer::<6, 14, 2>(&transaction).unwrap();
        let mut retry_gateway = FixtureBootResidentGateway::new();
        advance_fixture_to_install_prepared(
            &mut retry_materializer,
            &transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut retry_gateway,
        );
        retry_materializer
            .publish_prepared_pages(&mut transaction, &mut lifecycle, &mut fault, &mut resident)
            .unwrap();
        assert_eq!(
            transaction.phase(),
            BootGenerationPhase::RootViewsUnpublished
        );
        transaction
            .rollback_published_pages(
                &mut retry_materializer,
                &mut lifecycle,
                &mut fault,
                &mut retry_gateway,
                &mut ObjectAuthority::<0, 0>::new(),
                &mut WaitCore::<2, 0, 0>::new(),
                &mut resident,
            )
            .unwrap()
            .retired_receipt()
            .unwrap();
        assert_eq!(transaction.phase(), BootGenerationPhase::InventoryBound);
        for root_index in 0..2 {
            assert_eq!(
                transaction.root_address_space_closure_fact(root_index),
                Ok(None)
            );
            assert_eq!(
                transaction.root_completion_record(root_index),
                Ok(Some(first_completions[root_index]))
            );
            assert_eq!(
                transaction.root_completion_acknowledged(root_index),
                Ok(true)
            );
        }
    }

    #[test]
    fn boot_materializer_mints_one_object_per_mapping_in_canonical_commit_order() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);

        assert!(matches!(
            materializer::<5, 14, 2>(&transaction),
            Err(BootMaterializerError::CapacityExceeded)
        ));
        assert!(matches!(
            materializer::<6, 13, 2>(&transaction),
            Err(BootMaterializerError::CapacityExceeded)
        ));
        let mut materializer = materializer::<6, 14, 2>(&transaction).unwrap();
        let mut lifecycle = MaterializerAuth::new(NoopPublication::<2, 8>::new());
        let mut resident = MaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
        let (root0_layout, root1_layout) = reserve_fixture_capacity(
            &mut materializer,
            &transaction,
            &mut lifecycle,
            &mut resident,
        );

        // Preparation is effect-free and may be scheduled out of order. Identity allocation may
        // not: an out-of-order commit fails without leaving an allocated record behind.
        let root1 = materializer
            .prepare_root(&transaction, 1, &root1_layout)
            .unwrap();
        assert_eq!(
            materializer.commit_root(root1).unwrap_err(),
            BootMaterializerError::WrongRoot
        );
        assert_eq!(materializer.record(1, 0), None);

        let root0 = materializer
            .prepare_root(&transaction, 0, &root0_layout)
            .unwrap();
        let root0_receipt = materializer.commit_root(root0).unwrap();
        assert_eq!(root0_receipt.first_object_slot(), 0);
        assert_eq!(root0_receipt.object_count(), 3);
        assert_eq!(
            materializer.complete_object_registry().unwrap_err(),
            BootMaterializerError::WrongPhase
        );

        let root1 = materializer
            .prepare_root(&transaction, 1, &root1_layout)
            .unwrap();
        let root1_receipt = materializer.commit_root(root1).unwrap();
        assert_eq!(root1_receipt.first_object_slot(), 3);
        assert_eq!(root1_receipt.object_count(), 3);
        assert_ne!(
            root0_receipt.security_scope(),
            root1_receipt.security_scope()
        );

        let root0_code = materializer.record(0, 0).unwrap();
        let root0_startup = materializer.record(0, 1).unwrap();
        let root0_stack = materializer.record(0, 2).unwrap();
        let root1_code = materializer.record(1, 0).unwrap();
        assert_eq!(
            (root0_code.root_index(), root0_code.mapping_index()),
            (0, 0)
        );
        assert_eq!(
            (root0_startup.root_index(), root0_startup.mapping_index()),
            (0, 1)
        );
        assert_eq!(root0_stack.mapping_index(), 2);
        assert_eq!(root0_code.security_scope(), root0_stack.security_scope());
        assert_ne!(root0_code.object(), root0_stack.object());
        assert_ne!(root0_code.object(), root1_code.object());
        assert_ne!(root0_code.mapping(), root0_stack.mapping());
        assert_eq!(root0_code.kind(), MappingObjectKind::SealedPackage);
        assert_eq!(root0_code.share(), PageShareMode::ReadBorrowed);
        assert!(matches!(
            root0_code.source(),
            BootMemoryObjectSource::RootImageSlice { .. }
        ));
        assert_eq!(root0_stack.kind(), MappingObjectKind::Stack);
        assert_eq!(root0_stack.share(), PageShareMode::Private);
        assert_eq!(root0_stack.source(), BootMemoryObjectSource::ZeroFill);

        let registry = materializer.complete_object_registry().unwrap();
        assert_eq!(registry.object_count(), 6);
        assert_ne!(registry.registry_digest(), [0; 32]);
        materializer
            .prepare_mapping_records(&mut lifecycle)
            .unwrap();
        materializer
            .prepare_initial_view_tokens(&mut fault)
            .unwrap();
        assert_eq!(
            materializer.complete_object_registry().unwrap_err(),
            BootMaterializerError::WrongPhase
        );
        while !materializer
            .materialize_next_backing(&transaction, &mut gateway, &mut resident)
            .unwrap()
        {}
        while !materializer
            .prepare_next_page_install(
                &transaction,
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut resident,
            )
            .unwrap()
        {}
        assert_eq!(gateway.backing_calls, 14);
        assert_eq!(gateway.content_calls, 14);
        let rollback = materializer
            .abort_prepublication(&mut lifecycle, &mut fault, &mut gateway, &mut resident)
            .unwrap();
        assert_eq!(gateway.scrub_calls, 14);
        assert_eq!(rollback.released_objects(), 6);
        assert_eq!(rollback.released_mappings(), 6);
        assert_eq!(rollback.released_pages(), 14);
        assert_eq!(rollback.released_root_launches(), 2);
        assert_eq!(rollback.released_address_spaces(), 2);
        assert_eq!(materializer.record(0, 0), None);
        assert_eq!(
            materializer
                .abort_prepublication(&mut lifecycle, &mut fault, &mut gateway, &mut resident)
                .unwrap_err(),
            BootMaterializerError::WrongPhase
        );
    }

    #[test]
    fn boot_materializer_binds_reserved_process_context_and_rejects_cross_root_layout() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = materializer::<6, 14, 2>(&transaction).unwrap();
        let mut lifecycle = MaterializerAuth::new(NoopPublication::<2, 8>::new());
        let mut resident = MaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
        let (root0_layout, root1_layout) = reserve_fixture_capacity(
            &mut materializer,
            &transaction,
            &mut lifecycle,
            &mut resident,
        );

        let root0_context = materializer.root_context(0).unwrap();
        let root1_context = materializer.root_context(1).unwrap();
        assert_eq!(root0_context.process.slot, 0);
        assert_eq!(root1_context.process.slot, 1);
        assert_eq!(
            root0_context.workspace.workspace,
            WorkspaceId::new(7).unwrap()
        );
        assert_eq!(
            root1_context.workspace.workspace,
            WorkspaceId::new(7).unwrap()
        );
        let root0_source = transaction.root(0).unwrap();
        let root1_source = transaction.root(1).unwrap();
        assert_eq!(
            root0_context.workspace.generation,
            root0_source.execution_context.workspace_generation
        );
        assert_eq!(
            root1_context.workspace.generation,
            root1_source.execution_context.workspace_generation
        );
        assert!(ALLOW_ROOTS.allows_execution_context(
            0,
            root0_source.blueprint.role.raw(),
            root0_source.execution_context,
        ));
        let mut generation_drift = root0_source.execution_context;
        generation_drift.workspace_generation += 1;
        assert!(!ALLOW_ROOTS.allows_execution_context(
            0,
            root0_source.blueprint.role.raw(),
            generation_drift,
        ));
        assert_eq!(
            root0_context.package_instance,
            PackageInstanceId::new(1).unwrap()
        );
        assert_eq!(
            root1_context.package_instance,
            PackageInstanceId::new(2).unwrap()
        );
        assert_ne!(root0_context.subject, root1_context.subject);
        assert!(matches!(
            materializer.prepare_root(&transaction, 0, &root1_layout),
            Err(BootMaterializerError::InvalidLayout)
        ));

        let drifted_root0 = prepare_boot_root_layout(
            transaction.generation(),
            transaction.blueprint().bundle_digest,
            root0_layout.address_space(),
            root0_layout.layout_generation(),
            BootLayoutPolicy::new(0x0000_8000_0000, 0x0000_c000_0000, 0x100).unwrap(),
            None,
            transaction.root(0).unwrap(),
            &mut DegradedBootEntropy,
        )
        .unwrap();
        assert_ne!(
            drifted_root0.placement_digest(),
            root0_layout.placement_digest()
        );
        assert!(matches!(
            materializer.prepare_root(&transaction, 0, &drifted_root0),
            Err(BootMaterializerError::InvalidLayout)
        ));
        materializer
            .abort_prepublication(&mut lifecycle, &mut fault, &mut gateway, &mut resident)
            .unwrap();
    }

    #[test]
    fn capacity_failure_is_terminal_and_whole_generation_abort_returns_exact_tokens() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        assert_eq!(transaction.blueprint().requirements.resident_pages(), 14);
        let mut materializer = materializer::<6, 14, 2>(&transaction).unwrap();
        let mut lifecycle = MaterializerAuth::new(NoopPublication::<2, 8>::new());
        let mut resident: ResidentPageAuthority<13, 1> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let mut gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();

        let root0_space = lifecycle.address_space_begin().unwrap();
        let root0_layout = root_layout(
            &transaction,
            0,
            AddressSpaceId::new(root0_space.slot, root0_space.generation).unwrap(),
        );
        let root1_space = lifecycle.address_space_begin().unwrap();
        let root1_layout = root_layout(
            &transaction,
            1,
            AddressSpaceId::new(root1_space.slot, root1_space.generation).unwrap(),
        );
        materializer
            .reserve_root_lifecycle_capacity(&transaction, 0, root0_space, &mut lifecycle)
            .unwrap();
        materializer
            .reserve_root_lifecycle_capacity(&transaction, 1, root1_space, &mut lifecycle)
            .unwrap();
        materializer
            .reserve_root_capacity(
                &transaction,
                0,
                &root0_layout,
                root0_space,
                &mut lifecycle,
                &mut resident,
            )
            .unwrap();
        assert_eq!(
            materializer.reserve_root_capacity(
                &transaction,
                1,
                &root1_layout,
                root1_space,
                &mut lifecycle,
                &mut resident,
            ),
            Err(BootMaterializerError::AuthorityRejected(
                shared::kernel_abi::KernelStatus::ResourceExhausted
            ))
        );
        assert_eq!(
            materializer.reserve_root_capacity(
                &transaction,
                1,
                &root1_layout,
                root1_space,
                &mut lifecycle,
                &mut resident,
            ),
            Err(BootMaterializerError::WrongPhase)
        );

        let rollback = materializer
            .abort_prepublication(&mut lifecycle, &mut fault, &mut gateway, &mut resident)
            .unwrap();
        assert_eq!(rollback.released_objects(), 0);
        assert_eq!(rollback.released_mappings(), 6);
        assert_eq!(rollback.released_pages(), 13);
        assert_eq!(rollback.released_root_launches(), 2);
        assert_eq!(rollback.released_address_spaces(), 2);
    }

    #[test]
    fn lifecycle_capacity_failure_precedes_mapping_and_resident_publication() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = materializer::<6, 14, 2>(&transaction).unwrap();
        let mut lifecycle = SmallMaterializerAuth::new(NoopPublication::<1, 8>::new());
        let mut resident = MaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<1, 2>::armed_for_test();

        let root0_space = lifecycle.address_space_begin().unwrap();
        let root1_space = lifecycle.address_space_begin().unwrap();
        materializer
            .reserve_root_lifecycle_capacity(&transaction, 0, root0_space, &mut lifecycle)
            .unwrap();
        assert_eq!(
            materializer.reserve_root_lifecycle_capacity(
                &transaction,
                1,
                root1_space,
                &mut lifecycle,
            ),
            Err(BootMaterializerError::AuthorityRejected(
                KernelStatus::ResourceExhausted
            ))
        );
        assert_eq!(
            materializer.reserve_root_lifecycle_capacity(
                &transaction,
                1,
                root1_space,
                &mut lifecycle,
            ),
            Err(BootMaterializerError::WrongPhase)
        );
        assert_eq!(
            lifecycle.address_space_phase(root0_space),
            Ok(AddressSpacePhase::Building)
        );
        assert_eq!(
            lifecycle.address_space_phase(root1_space),
            Ok(AddressSpacePhase::Building)
        );

        let rollback = materializer
            .abort_prepublication(&mut lifecycle, &mut fault, &mut gateway, &mut resident)
            .unwrap();
        assert_eq!(rollback.released_objects(), 0);
        assert_eq!(rollback.released_mappings(), 0);
        assert_eq!(rollback.released_pages(), 0);
        assert_eq!(rollback.released_root_launches(), 1);
        assert_eq!(rollback.released_address_spaces(), 2);
        assert_eq!(
            lifecycle.address_space_phase(root0_space),
            Ok(AddressSpacePhase::Reclaimed)
        );
        assert_eq!(
            lifecycle.address_space_phase(root1_space),
            Ok(AddressSpacePhase::Reclaimed)
        );
    }

    #[test]
    fn rejected_backing_receipt_is_retained_for_exact_gateway_abort() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = materializer::<6, 14, 2>(&transaction).unwrap();
        let mut lifecycle = MaterializerAuth::new(NoopPublication::<2, 8>::new());
        let mut resident = MaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut gateway = FixtureBootResidentGateway::with_wrong_page_binding(2);
        let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
        let (root0_layout, root1_layout) = reserve_fixture_capacity(
            &mut materializer,
            &transaction,
            &mut lifecycle,
            &mut resident,
        );
        for (index, layout) in [root0_layout, root1_layout].iter().enumerate() {
            let prepared = materializer
                .prepare_root(&transaction, index, layout)
                .unwrap();
            materializer.commit_root(prepared).unwrap();
        }
        materializer
            .prepare_mapping_records(&mut lifecycle)
            .unwrap();

        assert!(!materializer
            .materialize_next_backing(&transaction, &mut gateway, &mut resident)
            .unwrap());
        assert_eq!(
            materializer.materialize_next_backing(&transaction, &mut gateway, &mut resident,),
            Err(BootMaterializerError::AuthorityRejected(
                KernelStatus::InvalidDescriptor
            ))
        );
        let rollback = materializer
            .abort_prepublication(&mut lifecycle, &mut fault, &mut gateway, &mut resident)
            .unwrap();
        assert_eq!(gateway.abort_acquired_calls, 1);
        assert_eq!(gateway.scrub_calls, 1);
        assert_eq!(rollback.released_pages(), 14);
        assert_eq!(rollback.released_mappings(), 6);
        assert_eq!(rollback.released_objects(), 6);
        assert_ne!(rollback.rollback_digest(), [0; 32]);
    }

    #[test]
    fn initialize_failure_closes_all_materializing_backings_before_publication() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = materializer::<6, 14, 2>(&transaction).unwrap();
        let mut lifecycle = MaterializerAuth::new(NoopPublication::<2, 8>::new());
        let mut resident = MaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut gateway = FixtureBootResidentGateway::with_content_failure(1);
        let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
        let (root0_layout, root1_layout) = reserve_fixture_capacity(
            &mut materializer,
            &transaction,
            &mut lifecycle,
            &mut resident,
        );
        for (index, layout) in [root0_layout, root1_layout].iter().enumerate() {
            let prepared = materializer
                .prepare_root(&transaction, index, layout)
                .unwrap();
            materializer.commit_root(prepared).unwrap();
        }
        materializer
            .prepare_mapping_records(&mut lifecycle)
            .unwrap();
        materializer
            .prepare_initial_view_tokens(&mut fault)
            .unwrap();
        while !materializer
            .materialize_next_backing(&transaction, &mut gateway, &mut resident)
            .unwrap()
        {}
        assert_eq!(gateway.backing_calls, 14);
        assert_eq!(
            materializer.prepare_next_page_install(
                &transaction,
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut resident,
            ),
            Err(BootMaterializerError::AuthorityRejected(
                KernelStatus::WrongState
            ))
        );
        let rollback = materializer
            .abort_prepublication(&mut lifecycle, &mut fault, &mut gateway, &mut resident)
            .unwrap();
        assert_eq!(gateway.content_calls, 1);
        assert_eq!(gateway.scrub_calls, 14);
        assert_eq!(rollback.released_pages(), 14);
        assert_eq!(rollback.released_mappings(), 6);
        assert_eq!(rollback.released_objects(), 6);
    }

    #[test]
    fn rollback_retry_accumulates_the_complete_generation_digest_domain() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = materializer::<6, 14, 2>(&transaction).unwrap();
        let mut lifecycle = MaterializerAuth::new(NoopPublication::<2, 8>::new());
        let mut resident = MaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut gateway = FixtureBootResidentGateway::with_scrub_failure(3);
        let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
        let (root0_layout, root1_layout) = reserve_fixture_capacity(
            &mut materializer,
            &transaction,
            &mut lifecycle,
            &mut resident,
        );
        for (index, layout) in [root0_layout, root1_layout].iter().enumerate() {
            let prepared = materializer
                .prepare_root(&transaction, index, layout)
                .unwrap();
            materializer.commit_root(prepared).unwrap();
        }
        materializer
            .prepare_mapping_records(&mut lifecycle)
            .unwrap();
        materializer
            .prepare_initial_view_tokens(&mut fault)
            .unwrap();
        while !materializer
            .materialize_next_backing(&transaction, &mut gateway, &mut resident)
            .unwrap()
        {}
        while !materializer
            .prepare_next_page_install(
                &transaction,
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut resident,
            )
            .unwrap()
        {}

        assert_eq!(
            materializer.abort_prepublication(
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut resident,
            ),
            Err(BootMaterializerError::AuthorityRejected(
                KernelStatus::ProviderDead
            ))
        );
        let rollback = materializer
            .abort_prepublication(&mut lifecycle, &mut fault, &mut gateway, &mut resident)
            .unwrap();
        // The third semantic scrub fails; the two already recycled reverse slots are not
        // reconstructed, so retry consumes the remaining twelve pages exactly once.
        assert_eq!(gateway.scrub_calls, 15);
        assert_eq!(rollback.released_pages(), 14);
        assert_eq!(rollback.released_mappings(), 6);
        assert_eq!(rollback.released_objects(), 6);
    }

    #[test]
    fn early_dense_rollback_retains_root_views_until_scrub_retry() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = materializer::<6, 14, 2>(&transaction).unwrap();
        let mut lifecycle = MaterializerAuth::new(NoopPublication::<2, 8>::new());
        let mut resident = MaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut gateway = FixtureBootResidentGateway::with_scrub_failure(3);
        let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
        let mut objects = ObjectAuthority::<0, 0>::new();
        let mut waits = WaitCore::<2, 0, 0>::new();
        let (root0_layout, root1_layout) = reserve_fixture_capacity(
            &mut materializer,
            &transaction,
            &mut lifecycle,
            &mut resident,
        );
        for (index, layout) in [root0_layout, root1_layout].iter().enumerate() {
            let prepared = materializer
                .prepare_root(&transaction, index, layout)
                .unwrap();
            materializer.commit_root(prepared).unwrap();
        }
        materializer.complete_object_registry().unwrap();
        materializer
            .prepare_mapping_records(&mut lifecycle)
            .unwrap();
        materializer
            .prepare_initial_view_tokens(&mut fault)
            .unwrap();
        while !materializer
            .materialize_next_backing(&transaction, &mut gateway, &mut resident)
            .unwrap()
        {}
        while !materializer
            .prepare_next_page_install(
                &transaction,
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut resident,
            )
            .unwrap()
        {}
        materializer
            .publish_prepared_pages(&mut transaction, &mut lifecycle, &mut fault, &mut resident)
            .unwrap();

        assert!(!materializer
            .materialize_next_import_window(
                &transaction,
                &mut lifecycle,
                &mut gateway,
                &mut resident,
            )
            .unwrap());
        assert_eq!(
            materializer.import_window_phase(),
            BootImportWindowPhase::Building
        );
        drop(transaction);
        let scrub_calls_before = gateway.scrub_calls;
        assert_eq!(
            materializer.rollback_published_pages_step(
                Some(&mut ledger),
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut objects,
                &mut waits,
                &mut resident,
                1,
            ),
            Ok(BootPublishedRollbackOutcome::Progressed)
        );
        assert_eq!(gateway.scrub_calls - scrub_calls_before, 1);
        let scrub_calls_before = gateway.scrub_calls;
        assert_eq!(
            materializer.rollback_published_pages_step(
                Some(&mut ledger),
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut objects,
                &mut waits,
                &mut resident,
                1,
            ),
            Ok(BootPublishedRollbackOutcome::Progressed)
        );
        assert_eq!(gateway.scrub_calls - scrub_calls_before, 1);
        assert_eq!(
            materializer.rollback_published_pages_step(
                Some(&mut ledger),
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut objects,
                &mut waits,
                &mut resident,
                1,
            ),
            Err(BootMaterializerError::AuthorityRejected(
                KernelStatus::ProviderDead
            ))
        );
        // The provider failed before the linear lease-consumption tail.  No root view is lost:
        // retry begins from the same unpublished generation, not a partially pending tail.
        assert_eq!(ledger.phase(), BootGenerationPhase::RootViewsUnpublished);
        for layout in [root0_layout, root1_layout] {
            assert_eq!(
                fault.address_space_fault_phase(layout.address_space()),
                Ok(AddressSpaceFaultPhase::Unpublished)
            );
        }
        let rollback = materializer
            .rollback_published_pages(
                Some(&mut ledger),
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut objects,
                &mut waits,
                &mut resident,
            )
            .unwrap()
            .retired_receipt()
            .unwrap();
        assert_eq!(gateway.scrub_calls, 16);
        assert_eq!(rollback.released_pages(), 14);
        assert_eq!(rollback.released_mappings(), 6);
        assert_eq!(rollback.released_objects(), 6);
        assert_eq!(ledger.phase(), BootGenerationPhase::InventoryBound);
        for layout in [root0_layout, root1_layout] {
            assert_eq!(
                fault.address_space_fault_phase(layout.address_space()),
                Err(KernelStatus::StaleHandle)
            );
        }
        for root_index in 0..2 {
            assert_eq!(ledger.root_completion_record(root_index), Ok(None));
            assert_eq!(ledger.root_completion_acknowledged(root_index), Ok(false));
        }
    }

    #[test]
    fn published_pages_rollback_aborts_full_preflight_and_resumes_after_scrub_failure() {
        let mut audit_invocations = InvocationArena::<4>::new();
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = materializer::<6, 14, 2>(&transaction).unwrap();
        let mut lifecycle = MaterializerAuth::new(NoopPublication::<2, 8>::new());
        let mut resident = MaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut gateway = FixtureBootResidentGateway::with_scrub_failure(3);
        let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
        let mut objects = ObjectAuthority::<0, 0>::new();
        let mut waits = WaitCore::<2, 0, 0>::new();
        let (root0_layout, root1_layout) = reserve_fixture_capacity(
            &mut materializer,
            &transaction,
            &mut lifecycle,
            &mut resident,
        );
        for (index, layout) in [root0_layout, root1_layout].iter().enumerate() {
            let prepared = materializer
                .prepare_root(&transaction, index, layout)
                .unwrap();
            materializer.commit_root(prepared).unwrap();
        }
        materializer.complete_object_registry().unwrap();
        materializer
            .prepare_mapping_records(&mut lifecycle)
            .unwrap();
        materializer
            .prepare_initial_view_tokens(&mut fault)
            .unwrap();
        while !materializer
            .materialize_next_backing(&transaction, &mut gateway, &mut resident)
            .unwrap()
        {}
        while !materializer
            .prepare_next_page_install(
                &transaction,
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut resident,
            )
            .unwrap()
        {}
        materializer
            .publish_prepared_pages(&mut transaction, &mut lifecycle, &mut fault, &mut resident)
            .unwrap();
        assert_eq!(
            materializer
                .abort_prepublication(&mut lifecycle, &mut fault, &mut gateway, &mut resident)
                .unwrap_err(),
            BootMaterializerError::WrongPhase
        );

        let root0_space = ObjectRef::new(
            HandleType::AddressSpace,
            root0_layout.address_space().slot,
            root0_layout.address_space().generation,
        )
        .unwrap();
        let root1_space = ObjectRef::new(
            HandleType::AddressSpace,
            root1_layout.address_space().slot,
            root1_layout.address_space().generation,
        )
        .unwrap();

        // A missing ledger is rejected before any rollback observation or mutation.  In
        // particular, the exact PTE/resident/fault/materializer state remains untouched.
        let ledger_phase = transaction.phase();
        let import_phase = materializer.import_window_phase();
        let root0_fault_phase = fault.address_space_fault_phase(root0_layout.address_space());
        let root0_lifecycle_phase = lifecycle.address_space_phase(root0_space);
        assert_eq!(
            materializer.rollback_published_pages(
                None,
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut objects,
                &mut waits,
                &mut resident,
            ),
            Err(BootMaterializerError::LedgerRejected(
                BootGenerationLedgerError::WrongPhase
            ))
        );
        assert_eq!(transaction.phase(), ledger_phase);
        assert_eq!(materializer.import_window_phase(), import_phase);
        assert_eq!(
            fault.address_space_fault_phase(root0_layout.address_space()),
            root0_fault_phase
        );
        assert_eq!(
            lifecycle.address_space_phase(root0_space),
            root0_lifecycle_phase
        );

        let root0_code = materializer.record(0, 0).unwrap().mapping();
        let root1_code = materializer.record(1, 0).unwrap().mapping();

        // Drift a later mapping. Rollback prepares the earlier root's removals first, then must
        // return that entire prefix when the exact later record no longer matches.
        lifecycle
            .address_space_protect(root1_space, root1_code, true, false, false)
            .unwrap();
        assert_eq!(
            materializer.rollback_published_pages(
                None,
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut objects,
                &mut waits,
                &mut resident,
            ),
            Err(BootMaterializerError::LedgerRejected(
                BootGenerationLedgerError::WrongPhase
            ))
        );
        assert_eq!(gateway.scrub_calls, 0);
        lifecycle
            .address_space_protect(root0_space, root0_code, true, false, false)
            .expect("failed batch preflight must return every earlier removal reservation");
        lifecycle
            .address_space_protect(root0_space, root0_code, true, false, true)
            .unwrap();
        while !materializer
            .materialize_next_import_window(
                &transaction,
                &mut lifecycle,
                &mut gateway,
                &mut resident,
            )
            .unwrap()
        {}
        assert_eq!(
            materializer.seal_published_layouts(&mut lifecycle),
            Err(BootMaterializerError::AuthorityRejected(
                KernelStatus::StaleHandle
            ))
        );
        assert_eq!(
            lifecycle.address_space_phase(root0_space),
            Ok(AddressSpacePhase::Building)
        );
        assert_eq!(
            lifecycle.address_space_phase(root1_space),
            Ok(AddressSpacePhase::Building)
        );
        lifecycle
            .address_space_protect(root1_space, root1_code, true, false, true)
            .unwrap();

        materializer.seal_published_layouts(&mut lifecycle).unwrap();
        assert_eq!(
            lifecycle.address_space_phase(root0_space),
            Ok(AddressSpacePhase::InitialLayoutSealed)
        );
        assert_eq!(
            lifecycle.address_space_phase(root1_space),
            Ok(AddressSpacePhase::InitialLayoutSealed)
        );
        assert_eq!(
            lifecycle.address_space_protect(root0_space, root0_code, true, false, false),
            Err(KernelStatus::OperationDenied)
        );
        let mut unavailable_clock = FixtureBootMonotonic {
            calls: 0,
            result: Err(BootMonotonicError::Unavailable),
        };
        assert_eq!(
            materializer.seal_root_launch_drafts(
                &transaction,
                &mut unavailable_clock,
                &mut lifecycle,
            ),
            Err(BootMaterializerError::ClockUnavailable)
        );
        assert_eq!(unavailable_clock.calls, 1);
        let mut overflow_clock = FixtureBootMonotonic {
            calls: 0,
            result: Ok(Deadline::new(u64::MAX, 9)),
        };
        assert_eq!(
            materializer
                .seal_root_launch_drafts(&transaction, &mut overflow_clock, &mut lifecycle,),
            Err(BootMaterializerError::DeadlineOverflow)
        );
        assert_eq!(overflow_clock.calls, 1);
        assert_eq!(
            lifecycle.address_space_phase(root0_space),
            Ok(AddressSpacePhase::InitialLayoutSealed)
        );
        assert_eq!(
            lifecycle.address_space_phase(root1_space),
            Ok(AddressSpacePhase::InitialLayoutSealed)
        );
        let mut handle_overflow_clock = FixtureBootMonotonic {
            calls: 0,
            result: Ok(Deadline::new(u64::MAX - 200, 9)),
        };
        assert_eq!(
            materializer.seal_root_launch_drafts(
                &transaction,
                &mut handle_overflow_clock,
                &mut lifecycle,
            ),
            Err(BootMaterializerError::DeadlineOverflow)
        );
        assert_eq!(handle_overflow_clock.calls, 1);
        assert_eq!(
            lifecycle.address_space_phase(root0_space),
            Ok(AddressSpacePhase::InitialLayoutSealed)
        );
        assert_eq!(
            lifecycle.address_space_phase(root1_space),
            Ok(AddressSpacePhase::InitialLayoutSealed)
        );
        let mut clock = FixtureBootMonotonic {
            calls: 0,
            result: Ok(Deadline::new(1_000, 9)),
        };
        materializer
            .seal_root_launch_drafts(&transaction, &mut clock, &mut lifecycle)
            .unwrap();
        assert_eq!(clock.calls, 1);
        assert_eq!(
            materializer.initial_handle_deadline(0, 0),
            Ok(Deadline::new(1_250, 9))
        );
        assert_eq!(
            materializer.initial_handle_deadline(1, 2),
            Ok(Deadline::new(1_250, 9))
        );
        let mut endpoint_arena = EndpointArena::<1, 4>::new();
        let mut endpoint_waits = WaitCore::<2, 2, 0>::new();
        let mut publication_permits = PublicationPermitArena::<1>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        let endpoint;
        {
            let mut endpoint_authority =
                EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
            materializer
                .prepare_initial_handle_producers(
                    &mut transaction,
                    &mut lifecycle,
                    &mut endpoint_authority,
                    &mut publication_permits,
                    &mut handoff,
                    &mut memory_control,
                    &mut machine_facets,
                    &mut DeviceAuthority::<0, 0>::new(),
                    &mut audit_invocations,
                )
                .unwrap();
            endpoint = materializer.initial_handle_object(0, 2).unwrap();
            let provider = materializer.initial_handle_object(0, 0).unwrap();
            let old_publication_permit = materializer.endpoint_publication_permit(99).unwrap().2;
            assert_eq!(endpoint.kind, HandleType::Endpoint);
            assert_eq!(materializer.initial_handle_object(1, 1), Some(endpoint));
            let gateway_facet = materializer.initial_handle_object(0, 3).unwrap();
            let clock = materializer.initial_handle_object(0, 4).unwrap();
            assert_eq!(gateway_facet.kind, HandleType::HiveBaseGateway);
            assert_eq!(clock.kind, HandleType::Clock);
            assert_ne!(
                machine_facets
                    .current_revocation(gateway_facet)
                    .unwrap()
                    .authority,
                machine_facets.current_revocation(clock).unwrap().authority
            );
            assert_eq!(
                materializer.initial_handle_object(0, 0).unwrap().kind,
                HandleType::Process
            );
            assert_eq!(
                materializer.initial_handle_object(0, 1).unwrap().kind,
                HandleType::StartPermit
            );
            assert_eq!(
                materializer.initial_handle_object(1, 2).unwrap().kind,
                HandleType::BootMemoryHandoff
            );
            assert!(materializer.endpoint_publication_permit(99).is_some());
            assert_eq!(
                endpoint_authority.publication(endpoint),
                Err(KernelStatus::OperationDenied)
            );
            materializer
                .stage_prepared_initial_handles(
                    &mut lifecycle,
                    &mut endpoint_authority,
                    &mut publication_permits,
                    &mut handoff,
                    &mut memory_control,
                    &mut machine_facets,
                    &mut DeviceAuthority::<0, 0>::new(),
                    &mut audit_invocations,
                )
                .unwrap();
            assert_ne!(
                materializer.initial_handle_snapshot(0).unwrap().bytes(),
                [0; 32]
            );
            assert_ne!(
                materializer.initial_handle_snapshot(1).unwrap().bytes(),
                [0; 32]
            );
            assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Prepared);
            let resident_receipt = materializer
                .commit_resident_receipts(&mut transaction)
                .unwrap();
            assert_eq!(resident_receipt.source_lease_epoch(), 4);
            assert_ne!(resident_receipt.root_set_digest(), [0; 32]);
            assert_ne!(resident_receipt.materialized_operation_digest(), [0; 32]);
            assert_eq!(
                materializer
                    .commit_resident_receipts(&mut transaction)
                    .unwrap(),
                resident_receipt
            );
            assert_eq!(
                materializer.rollback_published_pages(
                    None,
                    &mut lifecycle,
                    &mut fault,
                    &mut gateway,
                    &mut objects,
                    &mut waits,
                    &mut resident,
                ),
                Err(BootMaterializerError::WrongPhase)
            );
            drop(transaction);
            assert_eq!(
                materializer.normalize_unpublished_initial_handle_state(
                    &ledger,
                    &mut lifecycle,
                    &mut endpoint_authority,
                    &mut publication_permits,
                    &mut handoff,
                    &mut memory_control,
                    &mut machine_facets,
                    &mut DeviceAuthority::<0, 0>::new(),
                    &mut audit_invocations,
                ),
                Ok(true)
            );
            assert_eq!(
                materializer.normalize_unpublished_initial_handle_state(
                    &ledger,
                    &mut lifecycle,
                    &mut endpoint_authority,
                    &mut publication_permits,
                    &mut handoff,
                    &mut memory_control,
                    &mut machine_facets,
                    &mut DeviceAuthority::<0, 0>::new(),
                    &mut audit_invocations,
                ),
                Ok(false),
                "same-generation retry must not abort permits or advance object generations twice"
            );
            assert_eq!(
                endpoint_authority.current_revocation(endpoint),
                Err(KernelStatus::StaleHandle)
            );
            assert_eq!(
                publication_permits.preflight_abort_prepared(
                    old_publication_permit,
                    endpoint,
                    provider,
                ),
                Err(KernelStatus::StaleHandle),
                "the completed normalization must advance the exact permit generation once and reject its stale id"
            );
            assert_eq!(
                machine_facets.current_revocation(gateway_facet),
                Err(KernelStatus::StaleHandle)
            );
            assert_eq!(
                machine_facets.current_revocation(clock),
                Err(KernelStatus::StaleHandle)
            );
        }
        assert_eq!(materializer.initial_handle_snapshot(0), None);
        assert_eq!(handoff.phase(), BootMemoryHandoffPhase::Vacant);
        assert_eq!(
            lifecycle.address_space_phase(root0_space),
            Ok(AddressSpacePhase::DraftBound)
        );
        assert_eq!(
            lifecycle.address_space_phase(root1_space),
            Ok(AddressSpacePhase::DraftBound)
        );

        // The next attempt completes the exact unmap/release commit, then stops at an external
        // scrub failure. The materializer first revokes both exact BootWired seals, then reuses
        // the same live cleanup. A retry resumes detached cleanup without reconstructing any PTE
        // token.
        assert_eq!(
            materializer.import_window_phase(),
            crate::boot_import_window::BootImportWindowPhase::Sealed
        );
        assert_eq!(
            materializer.rollback_published_pages(
                Some(&mut ledger),
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut objects,
                &mut waits,
                &mut resident,
            ),
            Err(BootMaterializerError::AuthorityRejected(
                KernelStatus::ProviderDead
            ))
        );
        for root_index in 0..2 {
            assert_eq!(ledger.root_address_space_closure_fact(root_index), Ok(None));
            assert_eq!(ledger.root_completion_record(root_index), Ok(None));
            assert_eq!(ledger.root_completion_acknowledged(root_index), Ok(false));
        }
        let rollback = materializer
            .rollback_published_pages(
                Some(&mut ledger),
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut objects,
                &mut waits,
                &mut resident,
            )
            .unwrap()
            .retired_receipt()
            .expect("prepublication rollback must retire the complete materializer");
        // The sealed import window consumes two scrub operations before the injected third-call
        // failure; retry then scrubs all fourteen semantic pages without reopening the window.
        assert_eq!(gateway.scrub_calls, 17);
        assert_eq!(rollback.released_pages(), 14);
        assert_eq!(rollback.released_mappings(), 6);
        assert_eq!(rollback.released_objects(), 6);
        assert_eq!(rollback.released_root_launches(), 2);
        assert_eq!(rollback.released_address_spaces(), 2);
        assert_ne!(rollback.rollback_digest(), [0; 32]);
        assert_eq!(materializer.record(0, 0), None);
        let generation_rollback = rollback.into_generation_rollback().unwrap();
        assert_eq!(ledger.phase(), BootGenerationPhase::InventoryBound);
        for root_index in 0..2 {
            assert_eq!(ledger.root_address_space_closure_fact(root_index), Ok(None));
            let completion = ledger
                .root_completion_record(root_index)
                .unwrap()
                .expect("ledger-owned rollback must retain the full completion record");
            let closure = completion.address_space_closure;
            assert_eq!(closure.kind(), AddressSpaceClosureKind::UnpublishedRollback);
            let details = closure
                .unpublished_rollback_details()
                .expect("unpublished rollback closure carries typed details");
            assert_eq!(details.root_index(), root_index as u32);
            assert_ne!(closure.closure_digest(), [0; 32]);
            assert_eq!(completion.termination.cause, TerminationCause::StartFailed);
            assert_eq!(completion.exit, completion.termination.exit);
            assert_eq!(ledger.root_completion_acknowledged(root_index), Ok(true));
        }
        // The exact local detach/rollback is complete; only the external source-release
        // acknowledgment remains, so the ledger is back at its inventory-bound phase.
        assert_eq!(ledger.phase(), BootGenerationPhase::InventoryBound);
        let bound = ledger.inventory_bound_receipt().unwrap();
        let mut wrong_digest = generation_rollback.rollback_digest();
        wrong_digest[0] ^= 1;
        let wrong_source = BootBundleSourceRollbackReceipt::new(
            1,
            2,
            generation_rollback.source_lease_epoch(),
            generation_rollback.generation().raw(),
            generation_rollback.bundle_digest(),
            wrong_digest,
        )
        .unwrap();
        let wrong = BootInventoryFailedReceipt::from_test(bound, wrong_source).unwrap();
        assert_eq!(
            ledger.acknowledge_inventory_failed(generation_rollback, wrong),
            Err(BootGenerationLedgerError::WrongSourceLease)
        );
        assert_eq!(ledger.phase(), BootGenerationPhase::InventoryBound);
        let failed = inventory_failed(&ledger, generation_rollback);
        ledger
            .acknowledge_inventory_failed(generation_rollback, failed)
            .unwrap();
        assert_eq!(ledger.phase(), BootGenerationPhase::Empty);

        assert_eq!(
            retry_ledger_owned_rollback_slots(
                &mut ledger,
                &bytes,
                &mut lifecycle,
                &mut fault,
                &mut resident,
            ),
            [0, 1]
        );
    }

    fn capacity_receipt(
        generation: crate::lifecycle::BootGenerationId,
        blueprint: BootGenerationBlueprint,
        source_epoch: u64,
    ) -> BootCapacityReservationReceipt {
        BootCapacityReservationReceipt::from_materializer(
            generation,
            blueprint.bundle_digest,
            source_epoch,
            blueprint.requirements,
            [0x31; 32],
        )
        .unwrap()
    }

    fn root_materialization_receipt(
        generation: crate::lifecycle::BootGenerationId,
        blueprint: BootGenerationBlueprint,
        root_index: usize,
        source_epoch: u64,
    ) -> BootRootMaterializationReceipt {
        let process = object(HandleType::Process, root_index as u32);
        try_root_materialization_receipt(
            generation,
            blueprint,
            root_index,
            source_epoch,
            process,
            object(HandleType::Thread, root_index as u32),
            AddressSpaceId::new(root_index as u32, 1).unwrap(),
            object(HandleType::LaunchAuthority, root_index as u32),
            object(HandleType::StartPermit, root_index as u32),
        )
        .unwrap()
    }

    #[allow(clippy::too_many_arguments)]
    fn try_root_materialization_receipt(
        generation: crate::lifecycle::BootGenerationId,
        blueprint: BootGenerationBlueprint,
        root_index: usize,
        source_epoch: u64,
        process: ObjectRef,
        thread: ObjectRef,
        address_space: AddressSpaceId,
        launch_authority: ObjectRef,
        start_permit: ObjectRef,
    ) -> Option<BootRootMaterializationReceipt> {
        let root = blueprint.root(root_index).unwrap();
        let table = HandleTable::<1>::new();
        BootRootMaterializationReceipt::from_materializer(
            generation,
            blueprint.bundle_digest,
            source_epoch,
            root_index as u32,
            root.role,
            boot_root_input_digest(root),
            process,
            thread,
            address_space,
            launch_authority,
            None,
            LaunchOperationId::new(generation.raw()).unwrap(),
            start_permit,
            BoundExecutionContext {
                subject: crate::lifecycle::ExecutionSubject::BootRoot {
                    generation,
                    role: root.role,
                },
                workspace: crate::lifecycle::WorkspaceGeneration {
                    workspace: WorkspaceId::new(7).unwrap(),
                    generation: 1,
                },
                package_instance: PackageInstanceId::new(9).unwrap(),
                process,
            },
            LifecycleEpoch::new(201 + root_index as u64).unwrap(),
            [0x40 + root_index as u8; 32],
            table.snapshot_id(),
            root.resident_pages(),
            root.resident_pages(),
            [0x50 + root_index as u8; 32],
        )
    }

    fn start_fact(
        generation: crate::lifecycle::BootGenerationId,
        receipt: BootRootMaterializationReceipt,
        role: RootRoleId,
        sequence: u64,
    ) -> StartFact {
        StartFact {
            process: receipt.process(),
            thread: receipt.thread(),
            launch: receipt.launch_operation(),
            lifecycle_epoch: LifecycleEpoch::new(200 + sequence).unwrap(),
            initial_grant_digest: InitialGrantDigest::from_bytes([0x61; 32]),
            initial_layout_seal_digest: [0x40 + receipt.process().slot as u8; 32],
            address_space: AddressSpaceId::new(receipt.process().slot, 1).unwrap(),
            issuer: PermitIssuer::BootServiceSet { generation },
            context: BoundExecutionContext {
                subject: crate::lifecycle::ExecutionSubject::BootRoot { generation, role },
                workspace: crate::lifecycle::WorkspaceGeneration {
                    workspace: WorkspaceId::new(7).unwrap(),
                    generation: 1,
                },
                package_instance: PackageInstanceId::new(9).unwrap(),
                process: receipt.process(),
            },
            abi_revision: KERNEL_ABI_REVISION,
            start_commit_sequence: sequence,
        }
    }

    fn termination_fact(
        generation: crate::lifecycle::BootGenerationId,
        receipt: BootRootMaterializationReceipt,
        role: RootRoleId,
        sequence: u64,
    ) -> TerminationFact {
        TerminationFact {
            process: receipt.process(),
            exit: ExitOperationId::new(300 + sequence).unwrap(),
            cause: TerminationCause::ExitDeclared,
            actor: TerminationActor::ProcessSelf,
            status: 0,
            lifecycle_epoch: LifecycleEpoch::new(200 + sequence).unwrap(),
            address_space: Some(AddressSpaceId::new(receipt.process().slot, 1).unwrap()),
            context: Some(BoundExecutionContext {
                subject: crate::lifecycle::ExecutionSubject::BootRoot { generation, role },
                workspace: crate::lifecycle::WorkspaceGeneration {
                    workspace: WorkspaceId::new(7).unwrap(),
                    generation: 1,
                },
                package_instance: PackageInstanceId::new(9).unwrap(),
                process: receipt.process(),
            }),
            attachment_count: 0,
            attachments: [None; MAX_HANDLES_PER_PROCESS],
        }
    }

    #[test]
    fn inventory_binding_is_a_mandatory_exact_gate_before_capacity() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let blueprint = source.blueprint();
        let mut ledger = BootGenerationLedger::new();
        let mut materialization = ledger.begin(source).unwrap();
        let generation = materialization.generation();
        assert_eq!(
            materialization.record_capacity_reserved(capacity_receipt(generation, blueprint, 4)),
            Err(BootGenerationLedgerError::WrongPhase)
        );

        let source = materialization.source_lease().unwrap();
        let wrong_facts = BootInventoryBindingFacts::new(
            generation.raw() + 1,
            source.boot_attempt(),
            source.physical_slot_generation(),
            source.source_lease_epoch(),
            source.bundle_digest(),
            [0x41; 32],
            [0x42; 32],
            [0x43; 32],
            1,
            2,
            1_000_003,
        )
        .unwrap();
        let wrong = BootInventoryBoundReceipt::from_test(
            wrong_facts,
            source.bundle_bytes(),
            blueprint.generation_sequence,
            blueprint.trust_policy_epoch,
        );
        assert_eq!(
            materialization.record_inventory_bound(wrong),
            Err(BootGenerationLedgerError::InvalidInventoryBinding)
        );

        let exact = test_inventory_receipt(&materialization, [0x41; 32]);
        materialization.record_inventory_bound(exact).unwrap();
        assert_eq!(materialization.boot_clock_epoch(), Ok(1));
        materialization.record_inventory_bound(exact).unwrap();
        let conflicting = test_inventory_receipt(&materialization, [0x44; 32]);
        assert_eq!(
            materialization.record_inventory_bound(conflicting),
            Err(BootGenerationLedgerError::InvalidInventoryBinding)
        );
        materialization
            .record_capacity_reserved(capacity_receipt(generation, blueprint, 4))
            .unwrap();
    }

    #[test]
    fn inventory_binding_rejects_boot_attempt_outside_clock_epoch_domain() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let boot_attempt = u64::from(u32::MAX) + 1;
        let authenticity = BootBundleAuthenticityReceipt::new(
            boot_attempt,
            2,
            3,
            9,
            bytes.len() as u64,
            bundle_digest(&bytes),
        )
        .unwrap();
        let authenticated = verify_authenticated_boot_bundle(&bytes, authenticity).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source_lease = BootBundleSourceLeaseReceipt::new(
            boot_attempt,
            2,
            boot_attempt,
            bytes.len() as u64,
            bundle_digest(&bytes),
        )
        .unwrap();
        let source = prepare_boot_generation_materialization(semantic, source_lease).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut materialization = ledger.begin(source).unwrap();
        let exact = test_inventory_receipt(&materialization, [0x41; 32]);
        assert_eq!(
            materialization.record_inventory_bound(exact),
            Err(BootGenerationLedgerError::InvalidInventoryBinding)
        );
        assert_eq!(
            materialization.boot_clock_epoch(),
            Err(BootGenerationLedgerError::WrongPhase)
        );
    }

    fn sealed_two_root_ledger() -> (
        BootGenerationLedger,
        BootGenerationBlueprint,
        crate::lifecycle::BootGenerationId,
        BootRootMaterializationReceipt,
        BootRootMaterializationReceipt,
    ) {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let blueprint = source.blueprint();
        let mut ledger = BootGenerationLedger::new();
        let mut materialization = ledger.begin(source).unwrap();
        bind_test_inventory(&mut materialization);
        let generation = materialization.generation();
        materialization
            .record_capacity_reserved(capacity_receipt(generation, blueprint, 4))
            .unwrap();
        let pm = root_materialization_receipt(generation, blueprint, 0, 4);
        let child = root_materialization_receipt(generation, blueprint, 1, 4);
        materialization.record_root_materialized(pm).unwrap();
        materialization.record_root_materialized(child).unwrap();
        materialization.complete_resident_materialization().unwrap();
        drop(materialization);
        acknowledge_exact_source(&mut ledger).unwrap();

        let table_snapshot = HandleTable::<1>::new().snapshot_id();
        let mut roots = [None; MAX_BOOT_ROOTS];
        roots[0] = Some(pm);
        roots[1] = Some(child);
        let handoff_digest = boot_pm_handoff_digest(
            generation,
            blueprint.bundle_digest,
            pm.process(),
            table_snapshot,
            0b10,
            &roots,
            blueprint.root_count,
            blueprint.pm_root_index,
        );
        ledger
            .seal_pm_handoff(
                BootPmHandoffReceipt::from_materializer(
                    generation,
                    blueprint.bundle_digest,
                    pm.process(),
                    table_snapshot,
                    0b10,
                    handoff_digest,
                )
                .unwrap(),
            )
            .unwrap();
        (ledger, blueprint, generation, pm, child)
    }

    fn active_two_root_wait_ledger() -> (
        BootGenerationLedger,
        BootGenerationBlueprint,
        BootGenerationId,
        BootRootMaterializationReceipt,
        BootRootMaterializationReceipt,
        WaitCore<1, 1, 0>,
    ) {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let blueprint = source.blueprint();
        let mut ledger = BootGenerationLedger::new();
        let mut materialization = ledger.begin(source).unwrap();
        bind_test_inventory(&mut materialization);
        let generation = materialization.generation();
        materialization
            .record_capacity_reserved(capacity_receipt(generation, blueprint, 4))
            .unwrap();
        let pm = root_materialization_receipt(generation, blueprint, 0, 4);
        let child = root_materialization_receipt(generation, blueprint, 1, 4);
        materialization.record_root_materialized(pm).unwrap();
        materialization.record_root_materialized(child).unwrap();
        materialization.complete_resident_materialization().unwrap();
        drop(materialization);
        acknowledge_exact_source(&mut ledger).unwrap();
        let mut waits = WaitCore::<1, 1, 0>::new();
        ledger.arm_start_permit_wait_facets(&mut waits).unwrap();

        let table_snapshot = HandleTable::<1>::new().snapshot_id();
        let mut roots = [None; MAX_BOOT_ROOTS];
        roots[0] = Some(pm);
        roots[1] = Some(child);
        let handoff_digest = boot_pm_handoff_digest(
            generation,
            blueprint.bundle_digest,
            pm.process(),
            table_snapshot,
            0b10,
            &roots,
            blueprint.root_count,
            blueprint.pm_root_index,
        );
        ledger
            .seal_pm_handoff(
                BootPmHandoffReceipt::from_materializer(
                    generation,
                    blueprint.bundle_digest,
                    pm.process(),
                    table_snapshot,
                    0b10,
                    handoff_digest,
                )
                .unwrap(),
            )
            .unwrap();
        let pm_plan = ledger.preflight_pm_publication(generation).unwrap();
        ledger.commit_root_started(
            pm_plan,
            start_fact(generation, pm, blueprint.root(0).unwrap().role, 1),
        );
        let pm_ready =
            BootRootReadyReceipt::from_ready_gate(generation, 0, pm.process(), 1, [0xA6; 32])
                .unwrap();
        let ready = ledger
            .record_root_ready_with_wait(pm_ready, &mut waits)
            .unwrap();
        assert!(ready.wakes().as_slice().is_empty());
        let child_plan = ledger
            .preflight_root_start_with_wait(generation, pm.process(), 1, &waits)
            .unwrap();
        let wakes = ledger.commit_root_started_with_wait(
            child_plan,
            start_fact(generation, child, blueprint.root(1).unwrap().role, 2),
            &mut waits,
        );
        assert!(wakes.as_slice().is_empty());
        (ledger, blueprint, generation, pm, child, waits)
    }

    fn materialized_three_root_ledger(
        bytes: Vec<u8>,
    ) -> (
        BootGenerationLedger,
        BootGenerationBlueprint,
        crate::lifecycle::BootGenerationId,
        BootRootMaterializationReceipt,
    ) {
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &THREE_ROOT_POLICY).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let blueprint = source.blueprint();
        let mut ledger = BootGenerationLedger::new();
        let mut materialization = ledger.begin(source).unwrap();
        bind_test_inventory(&mut materialization);
        let generation = materialization.generation();
        materialization
            .record_capacity_reserved(capacity_receipt(generation, blueprint, 4))
            .unwrap();
        for root_index in 0..blueprint.root_count as usize {
            materialization
                .record_root_materialized(root_materialization_receipt(
                    generation, blueprint, root_index, 4,
                ))
                .unwrap();
        }
        materialization.complete_resident_materialization().unwrap();
        drop(materialization);
        acknowledge_exact_source(&mut ledger).unwrap();
        (
            ledger,
            blueprint,
            generation,
            root_materialization_receipt(generation, blueprint, 0, 4),
        )
    }

    #[test]
    fn generation_ledger_holds_source_until_all_roots_are_resident() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let blueprint = source.blueprint();
        let mut ledger = BootGenerationLedger::new();
        let mut materialization = ledger.begin(source).unwrap();
        bind_test_inventory(&mut materialization);
        let generation = materialization.generation();
        let pm_source = materialization.root(0).unwrap();
        assert_eq!(pm_source.blueprint, blueprint.root(0).unwrap());
        assert_eq!(pm_source.image_bytes, root_image_bytes(0xCC));
        materialization
            .record_capacity_reserved(capacity_receipt(generation, blueprint, 4))
            .unwrap();
        let pm = root_materialization_receipt(generation, blueprint, 0, 4);
        let child = root_materialization_receipt(generation, blueprint, 1, 4);
        materialization.record_root_materialized(pm).unwrap();
        assert_eq!(
            materialization.complete_resident_materialization(),
            Err(BootGenerationLedgerError::WrongPhase)
        );
        materialization.record_root_materialized(child).unwrap();
        let resident = materialization.complete_resident_materialization().unwrap();
        assert_eq!(resident.source_lease_epoch(), 4);
        assert_eq!(resident.bundle_digest(), blueprint.bundle_digest);
        assert_ne!(resident.root_set_digest(), [0; 32]);
        assert_ne!(resident.materialized_operation_digest(), [0; 32]);
        assert_eq!(
            materialization.complete_resident_materialization().unwrap(),
            resident
        );
        drop(materialization);
        drop(bytes);
        assert_eq!(ledger.phase(), BootGenerationPhase::SourceReleasePending);
        assert_eq!(ledger.pending_source_release(), Some(resident));
        assert!(matches!(
            ledger.issue_device_gateway_operations(),
            Err(BootGenerationLedgerError::WrongPhase)
        ));
        // A failed ecall supplies no typed terminal receipt, so the ledger simply remains pending.
        assert_eq!(ledger.pending_source_release(), Some(resident));
        let wrong_release = BootBundleSourceReleaseReceipt::new(
            1,
            2,
            resident.source_lease_epoch(),
            resident.generation().raw(),
            resident.bundle_digest(),
            [0xE1; 32],
        )
        .unwrap();
        let wrong_frozen = BootInventoryFrozenReceipt::from_test(
            ledger.inventory_bound_receipt().unwrap(),
            wrong_release,
        )
        .unwrap();
        assert_eq!(
            ledger.acknowledge_inventory_frozen(wrong_frozen),
            Err(BootGenerationLedgerError::WrongSourceLease)
        );
        assert_eq!(ledger.pending_source_release(), Some(resident));
        let frozen = exact_inventory_frozen(&ledger);
        ledger.acknowledge_inventory_frozen(frozen).unwrap();
        ledger.acknowledge_inventory_frozen(frozen).unwrap();
        assert_eq!(ledger.phase(), BootGenerationPhase::RootsMaterialized);
        assert_eq!(ledger.pending_source_release(), None);
        let mut operations = ledger.issue_device_gateway_operations().unwrap();
        assert_eq!(operations.mint().unwrap().raw(), 1);
        assert_eq!(operations.mint().unwrap().raw(), 2);
        assert!(matches!(
            ledger.issue_device_gateway_operations(),
            Err(BootGenerationLedgerError::WrongPhase)
        ));
    }

    #[test]
    fn start_permit_wait_facets_are_all_or_nothing_and_exactly_typed() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let blueprint = source.blueprint();
        let mut ledger = BootGenerationLedger::new();
        let mut materialization = ledger.begin(source).unwrap();
        bind_test_inventory(&mut materialization);
        let generation = materialization.generation();
        materialization
            .record_capacity_reserved(capacity_receipt(generation, blueprint, 4))
            .unwrap();
        let pm = root_materialization_receipt(generation, blueprint, 0, 4);
        let child = root_materialization_receipt(generation, blueprint, 1, 4);
        materialization.record_root_materialized(pm).unwrap();
        materialization.record_root_materialized(child).unwrap();
        materialization.complete_resident_materialization().unwrap();
        drop(materialization);
        acknowledge_exact_source(&mut ledger).unwrap();

        let table_snapshot = HandleTable::<1>::new().snapshot_id();
        let mut no_capacity = WaitCore::<1, 0, 0>::new();
        let admission = ledger
            .preflight_pm_start_admission(generation, pm.process(), table_snapshot, 0b10)
            .unwrap();
        assert!(matches!(
            ledger.arm_pm_start_wait_facets(admission, &mut no_capacity),
            Err(BootGenerationLedgerError::WaitAuthorityRejected(
                KernelStatus::ResourceExhausted
            ))
        ));
        assert_eq!(ledger.phase(), BootGenerationPhase::RootsMaterialized);
        assert_eq!(
            ledger.resolve_start_permit_wait_source(
                child.start_permit(),
                START_PERMIT_READY_COMMIT_ELIGIBLE,
            ),
            Err(KernelStatus::OperationDenied)
        );

        let mut exact_capacity = WaitCore::<1, 1, 0>::new();
        let admission = ledger
            .preflight_pm_start_admission(generation, pm.process(), table_snapshot, 0b10)
            .unwrap();
        let replay_admission = ledger
            .preflight_pm_start_admission(generation, pm.process(), table_snapshot, 0b10)
            .unwrap();
        let plan = ledger
            .arm_pm_start_wait_facets(admission, &mut exact_capacity)
            .unwrap();
        assert_eq!(plan.root_start().process(), pm.process());
        let mut replay_waits = WaitCore::<1, 1, 0>::new();
        assert!(matches!(
            ledger.arm_pm_start_wait_facets(replay_admission, &mut replay_waits),
            Err(BootGenerationLedgerError::InvalidPmHandoff)
        ));
        let replacement = replay_waits.create_source().unwrap();
        assert_eq!(replacement.slot, 0);
        assert!(replay_waits
            .destroy_source(replacement)
            .unwrap()
            .as_slice()
            .is_empty());
        let source = ledger
            .resolve_start_permit_wait_source(
                child.start_permit(),
                START_PERMIT_READY_COMMIT_ELIGIBLE | START_PERMIT_READY_TERMINAL,
            )
            .unwrap();
        assert_eq!(exact_capacity.source_snapshot(source), Ok((0, 0)));
        assert!(exact_capacity.preflight_publish_readiness(source).is_ok());
        assert!(matches!(
            ledger.preflight_pm_start_admission(generation, pm.process(), table_snapshot, 0b10),
            Err(BootGenerationLedgerError::ResidentReceiptMissing)
        ));
        assert_eq!(
            ledger.resolve_start_permit_wait_source(child.start_permit(), 0),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            ledger.resolve_start_permit_wait_source(child.start_permit(), 1 << 31),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            ledger.resolve_start_permit_wait_source(
                object(HandleType::StartPermit, 15),
                START_PERMIT_READY_TERMINAL,
            ),
            Err(KernelStatus::InvalidHandle)
        );
        assert_eq!(
            ledger
                .resolve_start_permit_wait_source(pm.start_permit(), START_PERMIT_READY_TERMINAL,),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn late_pm_wait_arm_reclaims_created_prefix_before_capacity_failure() {
        let (mut ledger, blueprint, generation, pm) =
            materialized_three_root_ledger(semantic_three_root_bundle());
        let table_snapshot = HandleTable::<1>::new().snapshot_id();
        let admission = ledger
            .preflight_pm_start_admission(generation, pm.process(), table_snapshot, 0b110)
            .unwrap();
        let mut waits = WaitCore::<1, 1, 0>::new();
        assert!(matches!(
            ledger.arm_pm_start_wait_facets(admission, &mut waits),
            Err(BootGenerationLedgerError::WaitAuthorityRejected(
                KernelStatus::ResourceExhausted
            ))
        ));
        assert_eq!(ledger.phase(), BootGenerationPhase::RootsMaterialized);
        for root_index in 1..blueprint.root_count {
            let permit = object(HandleType::StartPermit, root_index);
            assert_eq!(
                ledger
                    .resolve_start_permit_wait_source(permit, START_PERMIT_READY_COMMIT_ELIGIBLE,),
                Err(KernelStatus::OperationDenied)
            );
        }
        let replacement = waits.create_source().unwrap();
        assert_eq!(replacement.slot, 0);
        assert!(waits
            .destroy_source(replacement)
            .unwrap()
            .as_slice()
            .is_empty());
    }

    #[test]
    fn late_pm_wait_arm_publishes_dependency_free_child_initial_readiness() {
        let (mut ledger, blueprint, generation, pm) =
            materialized_three_root_ledger(semantic_three_root_bundle_without_service_dependency());
        assert_eq!(blueprint.root(1).unwrap().dependency_mask, 1);
        assert_eq!(blueprint.root(2).unwrap().dependency_mask, 0);
        let table_snapshot = HandleTable::<1>::new().snapshot_id();
        let admission = ledger
            .preflight_pm_start_admission(generation, pm.process(), table_snapshot, 0b110)
            .unwrap();
        let mut waits = WaitCore::<1, 2, 0>::new();
        let _plan = ledger
            .arm_pm_start_wait_facets(admission, &mut waits)
            .unwrap();
        let root1_source = ledger
            .resolve_start_permit_wait_source(
                object(HandleType::StartPermit, 1),
                START_PERMIT_READY_COMMIT_ELIGIBLE,
            )
            .unwrap();
        let root2_source = ledger
            .resolve_start_permit_wait_source(
                object(HandleType::StartPermit, 2),
                START_PERMIT_READY_COMMIT_ELIGIBLE,
            )
            .unwrap();
        assert_eq!(waits.source_snapshot(root1_source), Ok((0, 0)));
        assert_eq!(
            waits.source_snapshot(root2_source),
            Ok((1, START_PERMIT_READY_COMMIT_ELIGIBLE))
        );
    }

    #[test]
    fn capacity_receipt_requires_exact_one_memory_object_per_mapping() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let blueprint = source.blueprint();
        let mut ledger = BootGenerationLedger::new();
        let mut materialization = ledger.begin(source).unwrap();
        bind_test_inventory(&mut materialization);
        let generation = materialization.generation();
        let mut wrong_requirements = blueprint.requirements;
        wrong_requirements.memory_objects += 1;
        let wrong = BootCapacityReservationReceipt::from_materializer(
            generation,
            blueprint.bundle_digest,
            4,
            wrong_requirements,
            [0x31; 32],
        )
        .unwrap();
        assert_eq!(
            materialization.record_capacity_reserved(wrong),
            Err(BootGenerationLedgerError::InvalidCapacityReceipt)
        );
        materialization
            .record_capacity_reserved(capacity_receipt(generation, blueprint, 4))
            .unwrap();
    }

    #[test]
    fn materializer_receipts_reject_zero_generation_object_identities() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let blueprint = source.blueprint();
        let generation = crate::lifecycle::BootGenerationId::new(1).unwrap();
        let forged_process = ObjectRef {
            kind: HandleType::Process,
            slot: 0,
            generation: 0,
        };
        assert!(try_root_materialization_receipt(
            generation,
            blueprint,
            0,
            4,
            forged_process,
            object(HandleType::Thread, 0),
            AddressSpaceId::new(0, 1).unwrap(),
            object(HandleType::LaunchAuthority, 0),
            object(HandleType::StartPermit, 0),
        )
        .is_none());
        assert!(try_root_materialization_receipt(
            generation,
            blueprint,
            0,
            4,
            object(HandleType::Process, 0),
            object(HandleType::Thread, 0),
            AddressSpaceId {
                slot: 0,
                generation: 0,
            },
            object(HandleType::LaunchAuthority, 0),
            object(HandleType::StartPermit, 0),
        )
        .is_none());
        let empty_table = HandleTable::<1>::new().snapshot_id();
        assert!(BootPmHandoffReceipt::from_materializer(
            generation,
            blueprint.bundle_digest,
            forged_process,
            empty_table,
            0,
            [1; 32],
        )
        .is_none());
        assert!(
            BootRootReadyReceipt::from_ready_gate(generation, 0, forged_process, 1, [1; 32],)
                .is_none()
        );
        assert!(BootRootReadyFailureReceipt::from_ready_gate(
            generation,
            0,
            forged_process,
            1,
            [1; 32],
        )
        .is_none());
    }

    #[test]
    fn start_and_ready_failures_require_their_exact_authority_facts() {
        let (mut ledger, blueprint, generation, pm, _) = sealed_two_root_ledger();
        let mut pm_start_failure =
            termination_fact(generation, pm, blueprint.root(0).unwrap().role, 1);
        pm_start_failure.cause = TerminationCause::StartFailed;
        let failed = ledger.mark_root_start_failed(pm_start_failure).unwrap();
        assert_eq!(
            failed.unhealthy,
            Some(
                crate::boot_generation_ledger::BootGenerationFirstFailure::Root {
                    root_index: 0,
                    reason: BootGenerationUnhealthyReason::RootStartFailed
                }
            )
        );
        assert_eq!(
            ledger.mark_root_start_failed(pm_start_failure).unwrap(),
            failed
        );
        assert!(ledger.is_exact_pm_start_failed());

        let (mut child_ledger, child_blueprint, child_generation, _pm, child, _) =
            active_two_root_wait_ledger();
        child_ledger
            .mark_root_lost(termination_fact(
                child_generation,
                child,
                child_blueprint.root(1).unwrap().role,
                2,
            ))
            .unwrap();
        assert!(!child_ledger.is_exact_pm_start_failed());

        let (mut ledger, _blueprint, generation, _pm, child, mut waits) =
            active_two_root_wait_ledger();
        let stale = BootRootReadyFailureReceipt::from_ready_gate(
            generation,
            1,
            child.process(),
            3,
            [0x74; 32],
        )
        .unwrap();
        assert_eq!(
            ledger.record_root_ready_failed_with_wait(stale, &mut waits),
            Err(BootGenerationLedgerError::InvalidFailureFact)
        );
        let exact = BootRootReadyFailureReceipt::from_ready_gate(
            generation,
            1,
            child.process(),
            2,
            [0x74; 32],
        )
        .unwrap();
        let failed = ledger
            .record_root_ready_failed_with_wait(exact, &mut waits)
            .unwrap();
        assert_eq!(
            failed.value().unhealthy,
            Some(
                crate::boot_generation_ledger::BootGenerationFirstFailure::Root {
                    root_index: 1,
                    reason: BootGenerationUnhealthyReason::RootReadyFailed
                }
            )
        );
        assert!(failed.wakes().as_slice().is_empty());
        let repeated = ledger
            .record_root_ready_failed_with_wait(exact, &mut waits)
            .unwrap();
        assert_eq!(repeated.value(), failed.value());
        assert!(repeated.wakes().as_slice().is_empty());

        let (mut ledger, blueprint, generation, _pm, child, mut waits) =
            active_two_root_wait_ledger();
        let lost = ledger
            .mark_root_lost_with_wait(
                termination_fact(generation, child, blueprint.root(1).unwrap().role, 2),
                &mut waits,
            )
            .unwrap();
        assert_eq!(
            lost.value().unhealthy,
            Some(
                crate::boot_generation_ledger::BootGenerationFirstFailure::Root {
                    root_index: 1,
                    reason: BootGenerationUnhealthyReason::RootLost
                }
            )
        );
        assert!(lost.wakes().as_slice().is_empty());
    }

    #[test]
    fn generation_rollback_requires_exact_source_and_advances_the_local_id() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let blueprint = source.blueprint();
        let mut ledger = BootGenerationLedger::new();
        let mut materialization = ledger.begin(source).unwrap();
        bind_test_inventory(&mut materialization);
        let generation = materialization.generation();
        assert_eq!(
            materialization.invocation_policies().map(|policies| (
                policies.generation(),
                policies.installed_sets(),
                policies.installed_rules(),
            )),
            Ok((generation, 0, 0))
        );
        drop(materialization);
        let wrong = BootGenerationRollbackReceipt::from_test(
            generation,
            blueprint.bundle_digest,
            5,
            [0x81; 32],
        )
        .unwrap();
        let exact = BootGenerationRollbackReceipt::from_test(
            generation,
            blueprint.bundle_digest,
            4,
            [0x82; 32],
        )
        .unwrap();
        let failed = inventory_failed(&ledger, exact);
        assert_eq!(
            ledger.acknowledge_inventory_failed(wrong, failed),
            Err(BootGenerationLedgerError::InvalidRollbackReceipt)
        );
        ledger.acknowledge_inventory_failed(exact, failed).unwrap();
        ledger.acknowledge_inventory_failed(exact, failed).unwrap();
        assert_eq!(ledger.phase(), BootGenerationPhase::Empty);
        assert_eq!(ledger.invocation_policy_state(), None);

        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let returned_source = match ledger.begin(source) {
            Err((BootGenerationLedgerError::StaleSourceLease, returned_source)) => returned_source,
            _ => panic!("a consumed source lease epoch must be rejected and returned"),
        };
        assert_eq!(returned_source.source_lease().source_lease_epoch(), 4);
        drop(returned_source);
        assert_eq!(ledger.invocation_policy_state(), None);

        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease_at(&bytes, 5)).unwrap();
        let next = ledger.begin(source).unwrap();
        assert_eq!(next.generation().raw(), generation.raw() + 1);
        assert_eq!(
            next.invocation_policies().map(|policies| (
                policies.generation(),
                policies.installed_sets(),
                policies.installed_rules(),
            )),
            Ok((next.generation(), 0, 0))
        );
    }

    #[test]
    fn rollback_terminal_admission_is_inventory_bound_only() {
        for stop_after_roots in [false, true] {
            let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
            let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
            let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
            let source =
                prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
            let blueprint = source.blueprint();
            let mut ledger = BootGenerationLedger::new();
            let mut transaction = ledger.begin(source).unwrap();
            bind_test_inventory(&mut transaction);
            let generation = transaction.generation();
            transaction
                .record_capacity_reserved(capacity_receipt(generation, blueprint, 4))
                .unwrap();
            if stop_after_roots {
                transaction
                    .record_root_materialized(root_materialization_receipt(
                        generation, blueprint, 0, 4,
                    ))
                    .unwrap();
                transaction
                    .record_root_materialized(root_materialization_receipt(
                        generation, blueprint, 1, 4,
                    ))
                    .unwrap();
            }
            let expected_phase = if stop_after_roots {
                BootGenerationPhase::RootReceiptsComplete
            } else {
                BootGenerationPhase::CapacityReserved
            };
            assert_eq!(transaction.phase(), expected_phase);
            drop(transaction);
            let rollback = BootGenerationRollbackReceipt::from_test(
                generation,
                blueprint.bundle_digest,
                4,
                [0x91; 32],
            )
            .unwrap();
            let failed = inventory_failed(&ledger, rollback);
            assert_eq!(
                ledger.acknowledge_inventory_failed(rollback, failed),
                Err(BootGenerationLedgerError::WrongPhase)
            );
            assert_eq!(ledger.phase(), expected_phase);
        }

        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let blueprint = source.blueprint();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let generation = transaction.generation();
        transaction
            .record_capacity_reserved(capacity_receipt(generation, blueprint, 4))
            .unwrap();
        transaction
            .record_root_materialized(root_materialization_receipt(generation, blueprint, 0, 4))
            .unwrap();
        transaction
            .record_root_materialized(root_materialization_receipt(generation, blueprint, 1, 4))
            .unwrap();
        transaction.complete_resident_materialization().unwrap();
        drop(transaction);
        let rollback = BootGenerationRollbackReceipt::from_test(
            generation,
            blueprint.bundle_digest,
            4,
            [0x92; 32],
        )
        .unwrap();
        let failed = inventory_failed(&ledger, rollback);
        assert_eq!(
            ledger.acknowledge_inventory_failed(rollback, failed),
            Err(BootGenerationLedgerError::WrongPhase)
        );
        assert_eq!(ledger.phase(), BootGenerationPhase::SourceReleasePending);
        acknowledge_exact_source(&mut ledger).unwrap();
        let failed = inventory_failed(&ledger, rollback);
        assert_eq!(
            ledger.acknowledge_inventory_failed(rollback, failed),
            Err(BootGenerationLedgerError::WrongPhase)
        );
        assert_eq!(ledger.phase(), BootGenerationPhase::RootsMaterialized);

        let (mut ledger, blueprint, generation, _pm, child, mut waits) =
            active_two_root_wait_ledger();
        let _ = ledger
            .mark_root_lost_with_wait(
                termination_fact(generation, child, blueprint.root(1).unwrap().role, 2),
                &mut waits,
            )
            .unwrap();
        let rollback = BootGenerationRollbackReceipt::from_test(
            generation,
            blueprint.bundle_digest,
            4,
            [0x93; 32],
        )
        .unwrap();
        let failed = inventory_failed(&ledger, rollback);
        assert_eq!(
            ledger.acknowledge_inventory_failed(rollback, failed),
            Err(BootGenerationLedgerError::WrongPhase)
        );
        assert_eq!(ledger.phase(), BootGenerationPhase::Unhealthy);
    }

    #[test]
    fn pm_first_publication_and_ready_dependencies_are_ledger_enforced() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let blueprint = source.blueprint();
        let mut ledger = BootGenerationLedger::new();
        let mut materialization = ledger.begin(source).unwrap();
        bind_test_inventory(&mut materialization);
        let generation = materialization.generation();
        materialization
            .record_capacity_reserved(capacity_receipt(generation, blueprint, 4))
            .unwrap();
        let pm = root_materialization_receipt(generation, blueprint, 0, 4);
        let child = root_materialization_receipt(generation, blueprint, 1, 4);
        materialization.record_root_materialized(pm).unwrap();
        materialization.record_root_materialized(child).unwrap();
        materialization.complete_resident_materialization().unwrap();
        drop(materialization);
        acknowledge_exact_source(&mut ledger).unwrap();
        let table = HandleTable::<1>::new();
        let table_snapshot = table.snapshot_id();
        let mut roots = [None; MAX_BOOT_ROOTS];
        roots[0] = Some(pm);
        roots[1] = Some(child);
        let handoff_digest = boot_pm_handoff_digest(
            generation,
            blueprint.bundle_digest,
            pm.process(),
            table_snapshot,
            0b10,
            &roots,
            blueprint.root_count,
            blueprint.pm_root_index,
        );
        assert_eq!(
            ledger.seal_pm_handoff(
                BootPmHandoffReceipt::from_materializer(
                    generation,
                    blueprint.bundle_digest,
                    pm.process(),
                    table_snapshot,
                    0b10,
                    [0x7A; 32],
                )
                .unwrap(),
            ),
            Err(BootGenerationLedgerError::InvalidPmHandoff)
        );
        ledger
            .seal_pm_handoff(
                BootPmHandoffReceipt::from_materializer(
                    generation,
                    blueprint.bundle_digest,
                    pm.process(),
                    table_snapshot,
                    0b10,
                    handoff_digest,
                )
                .unwrap(),
            )
            .unwrap();
        let pm_plan = ledger.preflight_pm_publication(generation).unwrap();
        assert_eq!(pm_plan.permit(), pm.start_permit());
        ledger.commit_root_started(
            pm_plan,
            start_fact(generation, pm, blueprint.root(0).unwrap().role, 1),
        );
        assert_eq!(ledger.phase(), BootGenerationPhase::Active);
        assert_eq!(
            ledger
                .preflight_root_start(generation, pm.process(), 1)
                .unwrap_err(),
            BootGenerationLedgerError::DependencyNotReady
        );
        let health_before_wrong_ready = ledger.health().unwrap();
        let wrong_pm_ready =
            BootRootReadyReceipt::from_ready_gate(generation, 0, pm.process(), 1, [0xA7; 32])
                .unwrap();
        assert_eq!(
            ledger.record_root_ready(wrong_pm_ready),
            Err(BootGenerationLedgerError::InvalidReadyReceipt)
        );
        assert_eq!(ledger.health().unwrap(), health_before_wrong_ready);
        let pm_ready =
            BootRootReadyReceipt::from_ready_gate(generation, 0, pm.process(), 1, [0xA6; 32])
                .unwrap();
        ledger.record_root_ready(pm_ready).unwrap();
        assert_eq!(ledger.record_root_ready(pm_ready).unwrap().ready_mask, 0b01);
        let forged_ready =
            BootRootReadyReceipt::from_ready_gate(generation, 0, pm.process(), 1, [0x7F; 32])
                .unwrap();
        assert_eq!(
            ledger.record_root_ready(forged_ready),
            Err(BootGenerationLedgerError::InvalidReadyReceipt)
        );
        assert_eq!(
            ledger
                .preflight_root_start(generation, object(HandleType::Process, 8), 1)
                .unwrap_err(),
            BootGenerationLedgerError::WrongCoordinator
        );
        let child_plan = ledger
            .preflight_root_start(generation, pm.process(), 1)
            .unwrap();
        ledger.commit_root_started(
            child_plan,
            start_fact(generation, child, blueprint.root(1).unwrap().role, 2),
        );
        assert_eq!(
            ledger.record_root_ready(
                BootRootReadyReceipt::from_ready_gate(
                    generation,
                    1,
                    child.process(),
                    2,
                    [0x73; 32],
                )
                .unwrap(),
            ),
            Err(BootGenerationLedgerError::InvalidReadyReceipt)
        );
        assert_eq!(ledger.health().unwrap().started_mask, 0b11);
        assert_eq!(ledger.health().unwrap().ready_mask, 0b01);
        assert_eq!(ledger.health().unwrap().unhealthy, None);
        let child_termination =
            termination_fact(generation, child, blueprint.root(1).unwrap().role, 2);
        let mut stale_termination = child_termination;
        stale_termination.lifecycle_epoch = LifecycleEpoch::new(999).unwrap();
        assert_eq!(
            ledger.mark_root_lost(stale_termination),
            Err(BootGenerationLedgerError::InvalidFailureFact)
        );
        let lost = ledger.mark_root_lost(child_termination).unwrap();
        assert_eq!(
            lost.unhealthy,
            Some(
                crate::boot_generation_ledger::BootGenerationFirstFailure::Root {
                    root_index: 1,
                    reason: BootGenerationUnhealthyReason::RootLost
                }
            )
        );
        assert_eq!(ledger.mark_root_lost(child_termination).unwrap(), lost);
        assert_eq!(ledger.record_root_ready(pm_ready).unwrap(), lost);
    }

    #[test]
    fn published_root_closure_preflight_classifies_ordinary_process() {
        let (ledger, _, _, _, _, _) = active_two_root_wait_ledger();
        let ordinary = object(HandleType::Process, 8);
        let ordinary_context = BoundExecutionContext {
            subject: crate::lifecycle::ExecutionSubject::User(UserId::new(10).unwrap()),
            workspace: crate::lifecycle::WorkspaceGeneration {
                workspace: WorkspaceId::new(20).unwrap(),
                generation: 1,
            },
            package_instance: PackageInstanceId::new(30).unwrap(),
            process: ordinary,
        };
        let classification = ledger
            .preflight_published_root_closure(
                ordinary,
                ExitOperationId::new(1).unwrap(),
                LifecycleEpoch::new(1).unwrap(),
                AddressSpaceId::new(ordinary.slot, 1).unwrap(),
                [0x55; 32],
                TerminationFact {
                    process: ordinary,
                    exit: ExitOperationId::new(1).unwrap(),
                    cause: TerminationCause::ExitDeclared,
                    actor: TerminationActor::ProcessSelf,
                    status: 0,
                    lifecycle_epoch: LifecycleEpoch::new(1).unwrap(),
                    address_space: Some(AddressSpaceId::new(ordinary.slot, 1).unwrap()),
                    context: Some(ordinary_context),
                    attachment_count: 0,
                    attachments: [None; MAX_HANDLES_PER_PROCESS],
                },
            )
            .unwrap();
        assert!(matches!(
            classification,
            PreparedPublishedRootClosure::OrdinaryProcess
        ));
    }

    #[test]
    fn published_root_completion_ledger_requires_exact_record_and_ack() {
        let (mut ledger, blueprint, generation, _pm, child, _waits) = active_two_root_wait_ledger();
        let termination = termination_fact(generation, child, blueprint.root(1).unwrap().role, 2);
        ledger.mark_root_lost(termination).unwrap();
        let snapshot = HandleTable::<1>::new().snapshot_id();
        let completion = crate::lifecycle::test_ledger_completion_fixture(
            termination,
            child.final_layout_digest(),
            snapshot,
        );

        // A closure alone must not stand in for the complete lifecycle result.
        ledger
            .force_unpublished_root_attempt_facts_for_test(
                1,
                termination,
                completion.address_space_closure,
            )
            .unwrap();
        assert_eq!(
            ledger.validate_published_root_completion(completion),
            Err(BootGenerationLedgerError::InvalidFailureFact)
        );
        assert_eq!(ledger.ensure_published_root_completion(completion), Ok(()));
        assert_eq!(ledger.root_completion_record(1), Ok(Some(completion)));
        assert_eq!(ledger.root_completion_acknowledged(1), Ok(false));
        assert_eq!(
            ledger.published_root_completion_acknowledged(completion),
            Ok(false)
        );

        let mut mismatch = completion;
        mismatch.finalized.threads_released = 1;
        // Model a missing closure with an already-retained record. A conflicting replay must
        // reject before repairing any part of that record set.
        ledger
            .clear_unpublished_root_attempt_facts_for_test(1)
            .unwrap();
        ledger.mark_root_lost(termination).unwrap();
        assert_eq!(
            ledger.ensure_published_root_completion(mismatch),
            Err(BootGenerationLedgerError::InvalidFailureFact)
        );
        assert_eq!(ledger.root_address_space_closure_fact(1), Ok(None));
        assert_eq!(ledger.root_completion_record(1), Ok(Some(completion)));
        assert_eq!(ledger.root_completion_acknowledged(1), Ok(false));
        assert_eq!(ledger.ensure_published_root_completion(completion), Ok(()));
        assert_eq!(ledger.ensure_published_root_completion(completion), Ok(()));
        assert_eq!(
            ledger.validate_published_root_completion(completion),
            Ok(())
        );

        assert_eq!(
            ledger.acknowledge_published_root_completion(completion.process, completion.exit,),
            Ok(())
        );
        assert_eq!(ledger.root_completion_acknowledged(1), Ok(true));
        assert_eq!(
            ledger.published_root_completion_acknowledged(completion),
            Ok(true)
        );
        assert_eq!(
            ledger.acknowledge_published_root_completion(completion.process, completion.exit,),
            Ok(())
        );
        assert_eq!(
            ledger.acknowledge_published_root_completion(
                completion.process,
                ExitOperationId::new(completion.exit.raw() + 1).unwrap(),
            ),
            Err(BootGenerationLedgerError::InvalidFailureFact)
        );
    }

    #[test]
    fn published_root_closure_preflight_rejects_boot_root_before_active_phase() {
        let (ledger, blueprint, generation, pm, _) = sealed_two_root_ledger();
        let termination = termination_fact(generation, pm, blueprint.root(0).unwrap().role, 1);
        assert!(matches!(
            ledger.preflight_published_root_closure(
                pm.process(),
                termination.exit,
                pm.prepared_lifecycle_epoch(),
                pm.address_space(),
                pm.final_layout_digest(),
                termination,
            ),
            Err(BootGenerationLedgerError::WrongPhase)
        ));
    }

    #[test]
    fn published_root_closure_preflight_rejects_drifted_boot_root_termination() {
        let (mut ledger, blueprint, generation, _pm, child, _) = active_two_root_wait_ledger();
        let termination = termination_fact(generation, child, blueprint.root(1).unwrap().role, 2);
        let lost = ledger.mark_root_lost(termination).unwrap();
        assert_eq!(
            lost.unhealthy,
            Some(
                crate::boot_generation_ledger::BootGenerationFirstFailure::Root {
                    root_index: 1,
                    reason: BootGenerationUnhealthyReason::RootLost
                }
            )
        );
        let mut drifted = termination;
        drifted.status = 9;
        assert!(matches!(
            ledger.preflight_published_root_closure(
                child.process(),
                termination.exit,
                child.prepared_lifecycle_epoch(),
                child.address_space(),
                child.final_layout_digest(),
                drifted,
            ),
            Err(BootGenerationLedgerError::InvalidFailureFact)
        ));
    }

    #[test]
    fn published_root_closure_preflight_rejects_unknown_boot_root_process() {
        let (ledger, blueprint, generation, _pm, _child, _) = active_two_root_wait_ledger();
        let unknown = object(HandleType::Process, 8);
        let termination = TerminationFact {
            process: unknown,
            exit: ExitOperationId::new(12).unwrap(),
            cause: TerminationCause::ExitDeclared,
            actor: TerminationActor::ProcessSelf,
            status: 0,
            lifecycle_epoch: LifecycleEpoch::new(22).unwrap(),
            address_space: Some(AddressSpaceId::new(unknown.slot, 1).unwrap()),
            context: Some(BoundExecutionContext {
                subject: crate::lifecycle::ExecutionSubject::BootRoot {
                    generation,
                    role: blueprint.root(1).unwrap().role,
                },
                workspace: crate::lifecycle::WorkspaceGeneration {
                    workspace: WorkspaceId::new(7).unwrap(),
                    generation: 1,
                },
                package_instance: PackageInstanceId::new(9).unwrap(),
                process: unknown,
            }),
            attachment_count: 0,
            attachments: [None; MAX_HANDLES_PER_PROCESS],
        };
        assert!(matches!(
            ledger.preflight_published_root_closure(
                unknown,
                termination.exit,
                termination.lifecycle_epoch,
                termination.address_space.unwrap(),
                [0x44; 32],
                termination,
            ),
            Err(BootGenerationLedgerError::UnknownRootProcess)
        ));
    }

    #[test]
    fn published_root_closure_preflight_rejects_boot_root_when_blueprint_is_absent() {
        let ledger = BootGenerationLedger::new();
        let process = object(HandleType::Process, 8);
        let generation = BootGenerationId::new(1).unwrap();
        let role = RootRoleId::new(1).unwrap();
        let termination = TerminationFact {
            process,
            exit: ExitOperationId::new(12).unwrap(),
            cause: TerminationCause::ExitDeclared,
            actor: TerminationActor::ProcessSelf,
            status: 0,
            lifecycle_epoch: LifecycleEpoch::new(22).unwrap(),
            address_space: Some(AddressSpaceId::new(process.slot, 1).unwrap()),
            context: Some(BoundExecutionContext {
                subject: crate::lifecycle::ExecutionSubject::BootRoot { generation, role },
                workspace: crate::lifecycle::WorkspaceGeneration {
                    workspace: WorkspaceId::new(7).unwrap(),
                    generation: 1,
                },
                package_instance: PackageInstanceId::new(9).unwrap(),
                process,
            }),
            attachment_count: 0,
            attachments: [None; MAX_HANDLES_PER_PROCESS],
        };
        assert!(matches!(
            ledger.preflight_published_root_closure(
                process,
                termination.exit,
                termination.lifecycle_epoch,
                termination.address_space.unwrap(),
                [0x44; 32],
                termination,
            ),
            Err(BootGenerationLedgerError::InvalidRootReceipt)
        ));
    }

    #[test]
    fn verified_foundation_classification_survives_the_original_source_projection() {
        let bytes = semantic_three_root_bundle();
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        for foundation_roots in [3, 7] {
            let policy = ThreeRootPolicy {
                foundation_roots,
                ..THREE_ROOT_POLICY
            };
            let mut output = MaybeUninit::uninit();
            prepare_verified_boot_generation_source_into(
                authenticated,
                source_lease(&bytes),
                &policy,
                &mut output,
            )
            .unwrap();
            let source = unsafe { output.assume_init() };
            let blueprint = source.blueprint();
            assert!(blueprint.root_is_foundation(blueprint.pm_root_index));
            assert!(blueprint.root_is_foundation(blueprint.mm_root_index));
            assert_eq!(blueprint.root_is_foundation(2), foundation_roots == 7);
            for index in [3, 16, u32::MAX] {
                assert!(!blueprint.root_is_foundation(index));
            }
            assert_eq!(
                blueprint.bundle_digest,
                authenticated.receipt().bundle_digest()
            );
            assert_eq!(source.source_lease(), source_lease(&bytes));
        }
    }

    #[test]
    fn verified_foundation_classification_rejects_missing_unknown_and_coreless_masks() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        for foundation_roots in [None, Some(0), Some(4), Some(u16::MAX)] {
            let policy = TestBootRootPolicy {
                foundation_roots,
                ..ALLOW_ROOTS
            };
            assert_eq!(
                verify_boot_root_plans(authenticated, &policy).unwrap_err(),
                BootGenerationVerificationError::RootSetPolicyDenied
            );
        }
        for foundation_roots in [1, 2] {
            let policy = TestBootRootPolicy {
                foundation_roots: Some(foundation_roots),
                ..ALLOW_ROOTS
            };
            let semantic = verify_boot_root_plans(authenticated, &policy).unwrap();
            assert_eq!(
                prepare_boot_generation_materialization(semantic, source_lease(&bytes))
                    .unwrap_err(),
                BootGenerationVerificationError::RootSetPolicyDenied
            );
            assert_eq!(
                prepare_verified_boot_generation_source_into(
                    authenticated,
                    source_lease(&bytes),
                    &policy,
                    &mut MaybeUninit::uninit(),
                ),
                Err(BootGenerationVerificationError::RootSetPolicyDenied)
            );
        }
    }

    #[test]
    fn signed_requirements_still_need_exact_machine_policy() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let denied_root_set = TestBootRootPolicy {
            root_set: false,
            image: true,
            context: true,
            handle: true,
            endpoint_profile: Some(TEST_ENDPOINT_PROFILE),
            machine_facet_profile: Some(TEST_MACHINE_FACET_PROFILE),
            memory_handoff: true,
            launch_timeout_ticks: Some(100),
            initial_handle_deadline_window_ticks: Some(250),
            ..ALLOW_ROOTS
        };
        assert_eq!(
            verify_boot_root_plans(authenticated, &denied_root_set).unwrap_err(),
            BootGenerationVerificationError::RootSetPolicyDenied
        );

        let denied_image = TestBootRootPolicy {
            root_set: true,
            image: false,
            context: true,
            handle: true,
            endpoint_profile: Some(TEST_ENDPOINT_PROFILE),
            machine_facet_profile: Some(TEST_MACHINE_FACET_PROFILE),
            memory_handoff: true,
            launch_timeout_ticks: Some(100),
            initial_handle_deadline_window_ticks: Some(250),
            ..ALLOW_ROOTS
        };
        assert_eq!(
            verify_boot_root_plans(authenticated, &denied_image).unwrap_err(),
            BootGenerationVerificationError::RootImagePolicyDenied { root_index: 0 }
        );

        let denied_context = TestBootRootPolicy {
            root_set: true,
            image: true,
            context: false,
            handle: true,
            endpoint_profile: Some(TEST_ENDPOINT_PROFILE),
            machine_facet_profile: Some(TEST_MACHINE_FACET_PROFILE),
            memory_handoff: true,
            launch_timeout_ticks: Some(100),
            initial_handle_deadline_window_ticks: Some(250),
            ..ALLOW_ROOTS
        };
        assert_eq!(
            verify_boot_root_plans(authenticated, &denied_context).unwrap_err(),
            BootGenerationVerificationError::ExecutionContextPolicyDenied { root_index: 0 }
        );

        let denied_handle = TestBootRootPolicy {
            root_set: true,
            image: true,
            context: true,
            handle: false,
            endpoint_profile: Some(TEST_ENDPOINT_PROFILE),
            machine_facet_profile: Some(TEST_MACHINE_FACET_PROFILE),
            memory_handoff: true,
            launch_timeout_ticks: Some(100),
            initial_handle_deadline_window_ticks: Some(250),
            ..ALLOW_ROOTS
        };
        assert_eq!(
            verify_boot_root_plans(authenticated, &denied_handle).unwrap_err(),
            BootGenerationVerificationError::HandlePlanPolicyDenied { root_index: 0 }
        );

        let missing_timeout = TestBootRootPolicy {
            root_set: true,
            image: true,
            context: true,
            handle: true,
            endpoint_profile: Some(TEST_ENDPOINT_PROFILE),
            machine_facet_profile: Some(TEST_MACHINE_FACET_PROFILE),
            memory_handoff: true,
            launch_timeout_ticks: None,
            initial_handle_deadline_window_ticks: Some(250),
            ..ALLOW_ROOTS
        };
        assert_eq!(
            verify_boot_root_plans(authenticated, &missing_timeout).unwrap_err(),
            BootGenerationVerificationError::LaunchTimeoutPolicyDenied { root_index: 0 }
        );
        let zero_timeout = TestBootRootPolicy {
            launch_timeout_ticks: Some(0),
            ..missing_timeout
        };
        assert_eq!(
            verify_boot_root_plans(authenticated, &zero_timeout).unwrap_err(),
            BootGenerationVerificationError::LaunchTimeoutPolicyDenied { root_index: 0 }
        );

        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let missing_handle_window = TestBootRootPolicy {
            launch_timeout_ticks: Some(100),
            initial_handle_deadline_window_ticks: None,
            ..zero_timeout
        };
        assert_eq!(
            verify_boot_root_plans(authenticated, &missing_handle_window).unwrap_err(),
            BootGenerationVerificationError::InitialHandleGrantPolicyDenied {
                root_index: 0,
                handle_index: 0,
            }
        );

        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let missing_endpoint_profile = TestBootRootPolicy {
            endpoint_profile: None,
            launch_timeout_ticks: Some(100),
            initial_handle_deadline_window_ticks: Some(250),
            ..missing_handle_window
        };
        assert_eq!(
            verify_boot_root_plans(authenticated, &missing_endpoint_profile).unwrap_err(),
            BootGenerationVerificationError::EndpointProfilePolicyDenied {
                root_index: 0,
                handle_index: 2,
            }
        );

        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let zero_endpoint_profile = TestBootRootPolicy {
            endpoint_profile: Some(&ZERO_ENDPOINT_PROFILE),
            ..missing_endpoint_profile
        };
        assert_eq!(
            verify_boot_root_plans(authenticated, &zero_endpoint_profile).unwrap_err(),
            BootGenerationVerificationError::EndpointProfilePolicyDenied {
                root_index: 0,
                handle_index: 2,
            }
        );

        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let missing_machine_facet_profile = TestBootRootPolicy {
            machine_facet_profile: None,
            ..ALLOW_ROOTS
        };
        assert_eq!(
            verify_boot_root_plans(authenticated, &missing_machine_facet_profile).unwrap_err(),
            BootGenerationVerificationError::MachineFacetProfilePolicyDenied {
                root_index: 0,
                handle_index: 3,
            }
        );

        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let zero_machine_facet_profile = TestBootRootPolicy {
            machine_facet_profile: Some(BootMachineFacetPolicyProfile {
                operation_set_id: 10,
                facet_policy_id: 0,
            }),
            ..ALLOW_ROOTS
        };
        assert_eq!(
            verify_boot_root_plans(authenticated, &zero_machine_facet_profile).unwrap_err(),
            BootGenerationVerificationError::MachineFacetProfilePolicyDenied {
                root_index: 0,
                handle_index: 3,
            }
        );
    }

    #[test]
    fn signed_nonzero_entry_contract_still_needs_exact_machine_policy() {
        let mut bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let view = BootBundleView::parse(&bytes).unwrap();
        let image = view.object(3).unwrap();
        let object_offset = image.offset as usize;
        let object_bytes = image.bytes as usize;
        let object_record =
            view.header().object_table_offset as usize + 3 * BOOT_OBJECT_RECORD_BYTES;
        let entry_contract = object_offset + 2 * ROOT_PAGE_BYTES as usize + 40;
        bytes[entry_contract..entry_contract + 16].fill(0xEE);
        let digest = object_digest(
            BootObjectKind::RootImageBytes,
            &bytes[object_offset..object_offset + object_bytes],
        );
        bytes[object_record + 24..object_record + 56].copy_from_slice(&digest);

        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        assert_eq!(
            verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap_err(),
            BootGenerationVerificationError::RootImagePolicyDenied { root_index: 0 }
        );
    }

    #[test]
    fn root_role_package_and_exact_pm_permit_fail_closed() {
        let role_bytes = semantic_bundle(true, true, 0x12, [0xA5; 32]);
        let authenticated =
            verify_authenticated_boot_bundle(&role_bytes, receipt(&role_bytes)).unwrap();
        assert_eq!(
            verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap_err(),
            BootGenerationVerificationError::RootRoleMismatch { root_index: 1 }
        );

        let package_bytes = semantic_bundle(true, true, 0x11, [0xB6; 32]);
        let authenticated =
            verify_authenticated_boot_bundle(&package_bytes, receipt(&package_bytes)).unwrap();
        assert_eq!(
            verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap_err(),
            BootGenerationVerificationError::PackageRevisionMismatch { root_index: 1 }
        );

        let permit_bytes = semantic_bundle(true, false, 0x11, [0xA5; 32]);
        let authenticated =
            verify_authenticated_boot_bundle(&permit_bytes, receipt(&permit_bytes)).unwrap();
        assert_eq!(
            verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap_err(),
            BootGenerationVerificationError::MissingRootStartPermit { root_index: 1 }
        );
    }

    #[test]
    fn endpoint_client_requires_provider_in_start_after_ancestry() {
        let bytes = semantic_bundle(false, true, 0x11, [0xA5; 32]);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        assert_eq!(
            verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap_err(),
            BootGenerationVerificationError::EndpointDependencyMissing {
                root_index: 1,
                provider_index: 0,
            }
        );
    }

    fn presented_page_for(bytes: &[u8]) -> [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES] {
        let lease = source_lease(bytes);
        let authenticity = receipt(bytes);
        BootPrivateHandoffPage::new(BootPrivateHandoffParts {
            owner: HandoffOwner::HiveBase,
            operation: HandoffOperation::SourcePresented,
            status: HandoffStatus::Success,
            sequence: 1,
            correlation_digest: [0; 32],
            boot_attempt: lease.boot_attempt(),
            physical_slot_generation: lease.physical_slot_generation(),
            source_lease_epoch: lease.source_lease_epoch(),
            bundle_bytes: lease.bundle_bytes(),
            generation_sequence: authenticity.generation_sequence(),
            trust_policy_epoch: authenticity.trust_policy_epoch(),
            m1_local_source: lease.m1_local_source(),
            source_window_id: 1,
            source_window_bytes: lease.bundle_bytes().next_multiple_of(4096),
            boot_generation: 0,
            resource_operation_floor: 9,
            inventory_transition_sequence: 10,
            timebase_frequency: 1_000_003,
            bundle_digest: lease.bundle_digest(),
            machine_policy_digest: [0x41; 32],
            block_resource_digest: [0x42; 32],
            inventory_digest: [0x43; 32],
            binding_digest: [0; 32],
            operation_digest: [0; 32],
            receipt_digest: [0; 32],
            failure_reason: 0,
            root_set_digest: [0; 32],
        })
        .unwrap()
        .encode()
        .unwrap()
    }

    struct CorrelatingBindExchange;

    impl BootPrivateBindExchange for CorrelatingBindExchange {
        fn exchange(
            &mut self,
            request: &[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        ) -> Option<[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES]> {
            let request_page = BootPrivateHandoffPage::parse_digest_verified(request)
                .ok()?
                .page();
            if request_page.owner() != HandoffOwner::SoS
                || request_page.operation() != HandoffOperation::BindGeneration
                || request_page.status() != HandoffStatus::Request
            {
                return None;
            }
            let facts = BootInventoryBindingFacts::new(
                request_page.boot_generation(),
                request_page.boot_attempt(),
                request_page.physical_slot_generation(),
                request_page.source_lease_epoch(),
                request_page.bundle_digest(),
                request_page.machine_policy_digest(),
                request_page.block_resource_digest(),
                request_page.inventory_digest(),
                request_page.resource_operation_floor(),
                request_page
                    .inventory_transition_sequence()
                    .checked_add(1)?,
                1_000_003,
            )?.with_m1_local_source(request_page.m1_local_source())?;
            let mut response = request_page.parts();
            response.owner = HandoffOwner::HiveBase;
            response.status = HandoffStatus::Success;
            response.correlation_digest = request_page.message_digest();
            response.inventory_transition_sequence = facts.inventory_transition_sequence();
            response.binding_digest = facts.binding_digest();
            response.receipt_digest = boot_private_handoff_success_receipt_digest(response)
                .unwrap()
                .bytes();
            BootPrivateHandoffPage::new(response).ok()?.encode().ok()
        }
    }

    struct OverwritingMailboxBindExchange {
        live_mailbox: [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        attempts: u32,
        first_correlation: Option<[u8; 32]>,
    }

    impl OverwritingMailboxBindExchange {
        fn new() -> Self {
            Self {
                live_mailbox: [0; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
                attempts: 0,
                first_correlation: None,
            }
        }
    }

    impl BootPrivateBindExchange for OverwritingMailboxBindExchange {
        fn exchange(
            &mut self,
            request: &[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        ) -> Option<[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES]> {
            self.live_mailbox.copy_from_slice(request);
            let request_page = BootPrivateHandoffPage::parse_digest_verified(request)
                .ok()?
                .page();
            let correlation = request_page.message_digest();
            self.live_mailbox.fill(0xEE);
            if self.attempts == 0 {
                self.first_correlation = Some(correlation);
                self.attempts = 1;
                return None;
            }
            assert_eq!(self.first_correlation, Some(correlation));
            self.attempts += 1;
            CorrelatingBindExchange.exchange(request)
        }
    }

    struct UncorrelatedBindExchange;

    impl BootPrivateBindExchange for UncorrelatedBindExchange {
        fn exchange(
            &mut self,
            request: &[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        ) -> Option<[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES]> {
            let request_page = BootPrivateHandoffPage::parse_digest_verified(request)
                .ok()?
                .page();
            let facts = BootInventoryBindingFacts::new(
                request_page.boot_generation(),
                request_page.boot_attempt(),
                request_page.physical_slot_generation(),
                request_page.source_lease_epoch(),
                request_page.bundle_digest(),
                request_page.machine_policy_digest(),
                request_page.block_resource_digest(),
                request_page.inventory_digest(),
                request_page.resource_operation_floor(),
                request_page
                    .inventory_transition_sequence()
                    .checked_add(1)?,
                1_000_003,
            )?;
            let mut response = request_page.parts();
            response.owner = HandoffOwner::HiveBase;
            response.status = HandoffStatus::Success;
            response.correlation_digest = request_page.message_digest();
            response.inventory_transition_sequence = facts.inventory_transition_sequence();
            response.binding_digest = facts.binding_digest();
            response.binding_digest[0] ^= 1;
            response.receipt_digest = boot_private_handoff_success_receipt_digest(response)
                .unwrap()
                .bytes();
            BootPrivateHandoffPage::new(response).ok()?.encode().ok()
        }
    }

    fn begin_production(
        bytes: &[u8],
        presented: &[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        policy: &TestBootRootPolicy,
        exchange: &mut impl BootPrivateBindExchange,
    ) -> (
        Box<BootGenerationLedger>,
        Box<ProductionBootGenerationState>,
        Box<ProductionResidentPageState>,
        Result<BootGenerationId, KernelStatus>,
    ) {
        let mut ledger = heap_ledger();
        let mut boot = ProductionBootGenerationState::heap_new();
        let mut resident = ProductionResidentPageState::heap_new();
        let result = {
            let result = boot.begin_production_generation_and_bind(
                &mut ledger,
                &mut resident,
                bytes,
                presented,
                policy,
                exchange,
            );
            let result = match result {
                Ok(transaction) => {
                    let generation = transaction.generation();
                    drop(transaction);
                    Ok(generation)
                }
                Err(status) => Err(status),
            };
            result
        };
        (ledger, boot, resident, result)
    }

    #[test]
    fn production_boot_in_place_rejects_then_retries_without_retaining_source() {
        let rejected = semantic_bundle(true, false, 0x11, [0xA5; 32]);
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let mut ledger = heap_ledger();
        let ledger_ptr = &mut *ledger as *mut BootGenerationLedger;
        let mut boot = ProductionBootGenerationState::heap_new();
        let mut slot = Box::<BootGenerationMaterialization<'_, '_>>::new_uninit();
        // Poison every byte so the test also detects reliance on BSS zeroing.
        unsafe {
            slot.as_mut_ptr()
                .cast::<u8>()
                .write_bytes(0xA5, core::mem::size_of_val(&*slot));
        }
        assert!(boot
            .begin_production_generation_into(
                unsafe { &mut *ledger_ptr },
                &rejected,
                &presented_page_for(&rejected),
                &ALLOW_ROOTS,
                &mut slot,
            )
            .is_err());
        assert!(unsafe {
            core::slice::from_raw_parts(slot.as_ptr().cast::<u8>(), core::mem::size_of_val(&*slot))
        }
        .iter()
        .all(|byte| *byte == 0));
        // SAFETY: the failed pass published no transaction; this raw reborrow mirrors the
        // formal composite and does not overlap any live ledger reference.
        // The failed semantic pass must leave the generation id available for this same slot.
        boot.begin_production_generation_into(
            unsafe { &mut *ledger_ptr },
            &bytes,
            &presented_page_for(&bytes),
            &ALLOW_ROOTS,
            &mut slot,
        )
        .unwrap();
        let transaction = unsafe { slot.assume_init_mut() };
        assert_eq!(transaction.generation().raw(), 1);
        assert_eq!(transaction.source_lease().unwrap(), source_lease(&bytes));
        assert_eq!(transaction.root(0).unwrap().root_role_id, 0x10);
        unsafe { slot.assume_init_drop() };
        let source = unsafe { BootGenerationMaterialization::source_slot(&mut slot) };
        assert!(unsafe {
            core::slice::from_raw_parts(
                source.as_ptr().cast::<u8>(),
                core::mem::size_of_val(source),
            )
        }
        .iter()
        .all(|byte| *byte == 0));
        // Dropping local storage does not fabricate a provider rollback or clear the live ledger.
        assert_eq!(ledger.phase(), BootGenerationPhase::BlueprintDerived);
        assert!(!boot.is_published());
    }

    #[test]
    fn production_boot_producer_binds_inventory_and_publishes_materializer() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let presented = presented_page_for(&bytes);
        let (ledger, boot, resident, result) = begin_production(
            &bytes,
            &presented,
            &ALLOW_ROOTS,
            &mut CorrelatingBindExchange,
        );
        let generation = result.expect("producer must bind one authenticated generation");
        assert_eq!(generation.raw(), 1);
        assert_eq!(ledger.phase(), BootGenerationPhase::InventoryBound);
        assert_eq!(resident.initialized_generation(), Some(generation));
        assert!(boot.is_published());
        core::mem::forget(boot);
        core::mem::forget(resident);
    }

    #[test]
    fn production_boot_producer_rejects_source_bytes_that_do_not_match_presented_digest() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let presented = presented_page_for(&bytes);
        let mut wrong = bytes.clone();
        let last = wrong.len() - 1;
        wrong[last] ^= 1;
        let (ledger, boot, resident, result) = begin_production(
            &wrong,
            &presented,
            &ALLOW_ROOTS,
            &mut CorrelatingBindExchange,
        );
        assert_eq!(result, Err(KernelStatus::StalePermit));
        assert_eq!(ledger.phase(), BootGenerationPhase::Empty);
        assert!(!boot.is_published());
        assert!(resident.initialized_generation().is_none());
    }

    #[test]
    fn production_boot_producer_rejects_policy_before_begin() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let presented = presented_page_for(&bytes);
        let deny = TestBootRootPolicy {
            root_set: false,
            ..ALLOW_ROOTS
        };
        let (ledger, boot, resident, result) =
            begin_production(&bytes, &presented, &deny, &mut CorrelatingBindExchange);
        assert_eq!(result, Err(KernelStatus::OperationDenied));
        assert_eq!(ledger.phase(), BootGenerationPhase::Empty);
        assert!(!boot.is_published());
        assert!(resident.initialized_generation().is_none());
    }

    #[test]
    fn production_boot_producer_bind_failure_keeps_transaction_retryable() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let presented = presented_page_for(&bytes);
        let mut ledger = heap_ledger();
        let mut boot = ProductionBootGenerationState::heap_new();
        let mut resident = ProductionResidentPageState::heap_new();
        let mut transaction = boot
            .begin_production_generation(&mut ledger, &bytes, &presented, &ALLOW_ROOTS)
            .unwrap();
        let mut exchange = OverwritingMailboxBindExchange::new();
        assert_eq!(
            boot.bind_production_generation(
                &mut transaction,
                &mut resident,
                &presented,
                &mut exchange,
            ),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(transaction.phase(), BootGenerationPhase::BlueprintDerived);
        assert!(!boot.is_published());
        assert!(resident.initialized_generation().is_none());

        boot.bind_production_generation(&mut transaction, &mut resident, &presented, &mut exchange)
            .expect("the same transaction must accept an exact retry");
        drop(transaction);
        assert_eq!(ledger.phase(), BootGenerationPhase::InventoryBound);
        assert!(boot.is_published());
        assert!(resident.initialized_generation().is_some());
        core::mem::forget(boot);
        core::mem::forget(resident);
    }

    #[test]
    fn production_boot_producer_rejects_uncorrelated_bind_response() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let presented = presented_page_for(&bytes);
        let (ledger, boot, _resident, result) = begin_production(
            &bytes,
            &presented,
            &ALLOW_ROOTS,
            &mut UncorrelatedBindExchange,
        );
        assert_eq!(result, Err(KernelStatus::StalePermit));
        assert_eq!(ledger.phase(), BootGenerationPhase::BlueprintDerived);
        assert!(!boot.is_published());
    }

    #[test]
    fn production_boot_producer_cannot_initialize_the_same_owner_twice() {
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let presented = presented_page_for(&bytes);
        let (ledger, mut boot, mut resident, result) = begin_production(
            &bytes,
            &presented,
            &ALLOW_ROOTS,
            &mut CorrelatingBindExchange,
        );
        let generation = result.unwrap();
        assert!(boot.is_published());

        let second_bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let mut second_ledger = heap_ledger();
        let second = boot.begin_production_generation_and_bind(
            &mut second_ledger,
            &mut resident,
            &second_bytes,
            &presented,
            &ALLOW_ROOTS,
            &mut CorrelatingBindExchange,
        );
        assert_eq!(second.err(), Some(KernelStatus::AlreadyCompleted));
        assert_eq!(resident.initialized_generation(), Some(generation));
        assert_eq!(ledger.phase(), BootGenerationPhase::InventoryBound);
        core::mem::forget(boot);
        core::mem::forget(resident);
    }

    struct CorrelatingFreezeExchange;

    impl BootPrivateBindExchange for CorrelatingFreezeExchange {
        fn exchange(
            &mut self,
            request: &[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        ) -> Option<[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES]> {
            let request_page = BootPrivateHandoffPage::parse_digest_verified(request)
                .ok()?
                .page();
            if request_page.owner() != HandoffOwner::SoS
                || request_page.operation() != HandoffOperation::CommitMaterialized
                || request_page.status() != HandoffStatus::Request
            {
                return None;
            }
            let mut response = request_page.parts();
            response.owner = HandoffOwner::HiveBase;
            response.status = HandoffStatus::Success;
            response.correlation_digest = request_page.message_digest();
            response.inventory_transition_sequence = request_page
                .inventory_transition_sequence()
                .checked_add(1)?;
            response.receipt_digest = boot_private_handoff_success_receipt_digest(response)
                .unwrap()
                .bytes();
            BootPrivateHandoffPage::new(response).ok()?.encode().ok()
        }
    }

    struct LostThenCorrelatingRollbackExchange {
        attempts: usize,
        first_request: Option<[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES]>,
    }

    impl LostThenCorrelatingRollbackExchange {
        const fn new() -> Self {
            Self {
                attempts: 0,
                first_request: None,
            }
        }
    }

    impl BootPrivateBindExchange for LostThenCorrelatingRollbackExchange {
        fn exchange(
            &mut self,
            request: &[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        ) -> Option<[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES]> {
            let request_page = BootPrivateHandoffPage::parse_digest_verified(request)
                .ok()?
                .page();
            if request_page.owner() != HandoffOwner::SoS
                || request_page.operation() != HandoffOperation::CommitRolledBack
                || request_page.status() != HandoffStatus::Request
                || request_page.root_set_digest() != [0; 32]
                || request_page.operation_digest() == [0; 32]
            {
                return None;
            }
            if let Some(first) = self.first_request {
                assert_eq!(first, *request, "rollback retry bytes must remain exact");
            } else {
                self.first_request = Some(*request);
            }
            self.attempts += 1;
            if self.attempts == 1 {
                return None;
            }
            let mut response = request_page.parts();
            response.owner = HandoffOwner::HiveBase;
            response.status = HandoffStatus::Success;
            response.correlation_digest = request_page.message_digest();
            response.inventory_transition_sequence = request_page
                .inventory_transition_sequence()
                .checked_add(1)?;
            response.receipt_digest = boot_private_handoff_success_receipt_digest(response)
                .unwrap()
                .bytes();
            BootPrivateHandoffPage::new(response).ok()?.encode().ok()
        }
    }

    fn heap_lifecycle() -> Box<MaterializerAuth> {
        let mut boxed = Box::<MaterializerAuth>::new_uninit();
        MaterializerAuth::init_into(&mut *boxed, NoopPublication::<2, 8>::new());
        unsafe { boxed.assume_init() }
    }

    fn heap_three_root_lifecycle() -> Box<ThreeRootMaterializerAuth> {
        let mut boxed = Box::<ThreeRootMaterializerAuth>::new_uninit();
        ThreeRootMaterializerAuth::init_into(&mut *boxed, NoopPublication::<3, 8>::new());
        unsafe { boxed.assume_init() }
    }

    pub(crate) fn heap_memory_control() -> Box<MemoryControlAuthority> {
        let mut boxed = Box::<MemoryControlAuthority>::new_uninit();
        MemoryControlAuthority::init_into(&mut boxed);
        // SAFETY: init_into writes every authority field exactly once.
        unsafe { boxed.assume_init() }
    }

    fn heap_ledger() -> Box<BootGenerationLedger> {
        let mut boxed = Box::<BootGenerationLedger>::new_uninit();
        BootGenerationLedger::init_into(&mut boxed);
        // SAFETY: init_into writes every ledger field exactly once.
        unsafe { boxed.assume_init() }
    }

    #[test]
    fn unpublished_boot_state_cannot_commit_residents() {
        let mut audit_invocations = crate::invocation::InvocationArena::<4>::new();
        let mut boot = ProductionBootGenerationState::heap_new();
        let mut resident = ProductionResidentPageState::heap_new();
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let presented = presented_page_for(&bytes);
        let mut ledger = heap_ledger();
        let mut transaction = boot
            .begin_production_generation_and_bind(
                &mut ledger,
                &mut resident,
                &bytes,
                &presented,
                &ALLOW_ROOTS,
                &mut CorrelatingBindExchange,
            )
            .unwrap();
        core::mem::forget(boot);
        let mut unpublished = ProductionBootGenerationState::heap_new();
        let mut lifecycle = heap_lifecycle();
        let mut endpoint_arena = EndpointArena::<1, 4>::new();
        let mut endpoint_waits = WaitCore::<2, 2, 0>::new();
        let mut publication_permits = PublicationPermitArena::<1>::new();
        let mut memory_control = heap_memory_control();
        let mut devices = DeviceAuthority::<0, 0>::new();
        let mut gateway = FixtureBootResidentGateway::new();
        let mut entropy = DegradedBootEntropy;
        let mut clock = FixtureBootMonotonic {
            calls: 0,
            result: Ok(Deadline::new(1_000, 9)),
        };
        let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        assert_eq!(
            unpublished.commit_production_residents_with_sources(
                &mut transaction,
                &mut resident,
                &mut TestFaultAuthority::<2, 2>::armed_for_test(),
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                &mut devices,
                &mut audit_invocations,
                &mut entropy,
                &mut clock,
                &mut gateway,
            ),
            Err(KernelStatus::WrongState)
        );
        drop(transaction);
        core::mem::forget(resident);
    }

    #[test]
    fn failed_production_materialization_keeps_transaction_until_exact_terminal_retry() {
        let mut audit_invocations = crate::invocation::InvocationArena::<4>::new();
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let presented = presented_page_for(&bytes);
        let mut ledger = heap_ledger();
        let mut boot = ProductionBootGenerationState::heap_new();
        let mut resident = ProductionResidentPageState::heap_new();
        let mut transaction = boot
            .begin_production_generation_and_bind(
                &mut ledger,
                &mut resident,
                &bytes,
                &presented,
                &ALLOW_ROOTS,
                &mut CorrelatingBindExchange,
            )
            .unwrap();
        let mut lifecycle = heap_lifecycle();
        let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
        let mut endpoint_arena = EndpointArena::<1, 4>::new();
        let mut endpoint_waits = WaitCore::<2, 2, 0>::new();
        let mut publication_permits = PublicationPermitArena::<1>::new();
        let mut memory_control = heap_memory_control();
        let mut objects = ObjectAuthority::<0, 0, 0, 0>::new();
        let mut gateway = FixtureBootResidentGateway::with_wrong_page_binding(2);
        let mut entropy = DegradedBootEntropy;
        let mut clock = FixtureBootMonotonic {
            calls: 0,
            result: Ok(Deadline::new(1_000, 9)),
        };
        {
            let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
            assert!(boot
                .commit_production_residents_with_sources(
                    &mut transaction,
                    &mut resident,
                    &mut fault,
                    lifecycle.as_mut(),
                    &mut endpoints,
                    &mut publication_permits,
                    &mut memory_control,
                    objects.devices_mut(),
                    &mut audit_invocations,
                    &mut entropy,
                    &mut clock,
                    &mut gateway,
                )
                .is_err());
        }
        assert_eq!(transaction.phase(), BootGenerationPhase::InventoryBound);

        gateway.fail_scrub_on_call = Some(gateway.scrub_calls + 1);
        {
            let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
            let pages = resident.authority_mut().unwrap();
            assert_eq!(
                boot.progress_failed_production_materialization_with_gateway(
                    &mut transaction,
                    lifecycle.as_mut(),
                    &mut fault,
                    &mut endpoints,
                    &mut publication_permits,
                    &mut audit_invocations,
                    &mut memory_control,
                    &mut objects,
                    pages,
                    &mut gateway,
                ),
                Err(BootMaterializerError::AuthorityRejected(
                    KernelStatus::ProviderDead
                ))
            );
        }
        assert_eq!(transaction.phase(), BootGenerationPhase::InventoryBound);
        let rollback = {
            let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
            let pages = resident.authority_mut().unwrap();
            boot.progress_failed_production_materialization_with_gateway(
                &mut transaction,
                lifecycle.as_mut(),
                &mut fault,
                &mut endpoints,
                &mut publication_permits,
                &mut audit_invocations,
                &mut memory_control,
                &mut objects,
                pages,
                &mut gateway,
            )
            .unwrap()
            .retired_receipt()
            .expect("retry must retire the exact failed materialization")
        };
        assert_eq!(rollback.source_lease_epoch(), 4);
        assert_eq!(transaction.phase(), BootGenerationPhase::InventoryBound);
        drop(transaction);
        assert_eq!(ledger.phase(), BootGenerationPhase::InventoryBound);

        // A committed resident set has crossed the source-release linearization point. Even an
        // otherwise exact retired receipt cannot turn that phase into CommitRolledBack; the only
        // legal action is exact freeze retry, and no rollback transport call may occur.
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &ALLOW_ROOTS).unwrap();
        let source =
            prepare_boot_generation_materialization(semantic, source_lease(&bytes)).unwrap();
        let blueprint = source.blueprint();
        let mut source_pending = BootGenerationLedger::new();
        let mut pending_transaction = source_pending.begin(source).unwrap();
        bind_test_inventory(&mut pending_transaction);
        let pending_generation = pending_transaction.generation();
        pending_transaction
            .record_capacity_reserved(capacity_receipt(pending_generation, blueprint, 4))
            .unwrap();
        pending_transaction
            .record_root_materialized(root_materialization_receipt(
                pending_generation,
                blueprint,
                0,
                4,
            ))
            .unwrap();
        pending_transaction
            .record_root_materialized(root_materialization_receipt(
                pending_generation,
                blueprint,
                1,
                4,
            ))
            .unwrap();
        pending_transaction
            .complete_resident_materialization()
            .unwrap();
        drop(pending_transaction);
        let mut forbidden = LostThenCorrelatingRollbackExchange::new();
        assert_eq!(
            close_production_inventory_rollback(&mut source_pending, rollback, &mut forbidden),
            Err((KernelStatus::WrongState, rollback))
        );
        assert_eq!(forbidden.attempts, 0);
        assert_eq!(
            source_pending.phase(),
            BootGenerationPhase::SourceReleasePending
        );
        freeze_production_inventory(&mut source_pending, &mut CorrelatingFreezeExchange)
            .expect("SourceReleasePending must retain the exact freeze retry");
        assert_eq!(
            source_pending.phase(),
            BootGenerationPhase::RootsMaterialized
        );
        assert_eq!(
            close_production_inventory_rollback(&mut source_pending, rollback, &mut forbidden),
            Err((KernelStatus::WrongState, rollback))
        );
        assert_eq!(forbidden.attempts, 0);

        let mut exchange = LostThenCorrelatingRollbackExchange::new();
        let returned = close_production_inventory_rollback(&mut ledger, rollback, &mut exchange)
            .expect_err("first response is deliberately lost")
            .1;
        assert_eq!(returned, rollback);
        assert_eq!(ledger.phase(), BootGenerationPhase::InventoryBound);
        close_production_inventory_rollback(&mut ledger, returned, &mut exchange)
            .expect("same receipt and exact request bytes must retry successfully");
        assert_eq!(ledger.phase(), BootGenerationPhase::Empty);
        assert_eq!(exchange.attempts, 2);
        assert_eq!(
            close_production_inventory_rollback(&mut ledger, rollback, &mut exchange),
            Err((KernelStatus::WrongState, rollback))
        );
        assert_eq!(
            exchange.attempts, 2,
            "ack replay must not issue a new terminal"
        );

        core::mem::forget(boot);
        core::mem::forget(resident);
    }

    #[test]
    fn published_page_failure_retries_bounded_cleanup_with_live_transaction() {
        let mut audit_invocations = crate::invocation::InvocationArena::<4>::new();
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let presented = presented_page_for(&bytes);
        let mut ledger = heap_ledger();
        let mut boot = ProductionBootGenerationState::heap_new();
        let mut resident = ProductionResidentPageState::heap_new();
        let mut transaction = boot
            .begin_production_generation_and_bind(
                &mut ledger,
                &mut resident,
                &bytes,
                &presented,
                &ALLOW_ROOTS,
                &mut CorrelatingBindExchange,
            )
            .unwrap();
        let mut lifecycle = heap_lifecycle();
        let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
        let mut endpoint_arena = EndpointArena::<1, 4>::new();
        let mut endpoint_waits = WaitCore::<2, 2, 0>::new();
        let mut publication_permits = PublicationPermitArena::<1>::new();
        let mut memory_control = heap_memory_control();
        let mut objects = ObjectAuthority::<0, 0, 0, 0>::new();
        let mut gateway = FixtureBootResidentGateway::new();
        let mut entropy = DegradedBootEntropy;
        let mut unavailable_clock = FixtureBootMonotonic {
            calls: 0,
            result: Err(BootMonotonicError::Unavailable),
        };
        {
            let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
            assert_eq!(
                boot.commit_production_residents_with_sources(
                    &mut transaction,
                    &mut resident,
                    &mut fault,
                    lifecycle.as_mut(),
                    &mut endpoints,
                    &mut publication_permits,
                    &mut memory_control,
                    objects.devices_mut(),
                    &mut audit_invocations,
                    &mut entropy,
                    &mut unavailable_clock,
                    &mut gateway,
                ),
                Err(KernelStatus::ProviderDead)
            );
        }
        assert_eq!(unavailable_clock.calls, 1);
        assert_eq!(
            transaction.phase(),
            BootGenerationPhase::RootViewsUnpublished
        );

        gateway.fail_scrub_on_call = Some(gateway.scrub_calls + 1);
        {
            let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
            let pages = resident.authority_mut().unwrap();
            assert_eq!(
                boot.progress_failed_production_materialization_with_gateway(
                    &mut transaction,
                    lifecycle.as_mut(),
                    &mut fault,
                    &mut endpoints,
                    &mut publication_permits,
                    &mut audit_invocations,
                    &mut memory_control,
                    &mut objects,
                    pages,
                    &mut gateway,
                ),
                Err(BootMaterializerError::AuthorityRejected(
                    KernelStatus::ProviderDead
                ))
            );
        }
        assert!(matches!(
            transaction.phase(),
            BootGenerationPhase::RootViewsUnpublished
                | BootGenerationPhase::RootViewsRollbackPending
        ));

        let rollback = (0..64)
            .find_map(|_| {
                let mut endpoints =
                    EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
                let pages = resident.authority_mut().unwrap();
                boot.progress_failed_production_materialization_with_gateway(
                    &mut transaction,
                    lifecycle.as_mut(),
                    &mut fault,
                    &mut endpoints,
                    &mut publication_permits,
                    &mut audit_invocations,
                    &mut memory_control,
                    &mut objects,
                    pages,
                    &mut gateway,
                )
                .unwrap()
                .retired_receipt()
            })
            .expect("bounded D130 re-entry must retire the exact published root views");
        assert_eq!(rollback.source_lease_epoch(), 4);
        assert_eq!(transaction.phase(), BootGenerationPhase::InventoryBound);
        drop(transaction);
        assert_eq!(ledger.phase(), BootGenerationPhase::InventoryBound);

        core::mem::forget(boot);
        core::mem::forget(resident);
    }

    #[test]
    fn freeze_without_resident_set_is_rejected() {
        let mut ledger = BootGenerationLedger::new();
        assert_eq!(
            freeze_production_inventory(&mut ledger, &mut CorrelatingFreezeExchange),
            Err(KernelStatus::WrongState)
        );
    }

    #[test]
    fn production_resident_commit_and_freeze_reach_roots_materialized() {
        let mut audit_invocations = crate::invocation::InvocationArena::<4>::new();
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let presented = presented_page_for(&bytes);
        let mut ledger = heap_ledger();
        let mut boot = ProductionBootGenerationState::heap_new();
        let mut resident = ProductionResidentPageState::heap_new();
        let mut transaction = boot
            .begin_production_generation_and_bind(
                &mut ledger,
                &mut resident,
                &bytes,
                &presented,
                &ALLOW_ROOTS,
                &mut CorrelatingBindExchange,
            )
            .unwrap();
        let mut lifecycle = heap_lifecycle();
        let mut endpoint_arena = EndpointArena::<1, 4>::new();
        let mut endpoint_waits = WaitCore::<2, 2, 0>::new();
        let mut publication_permits = PublicationPermitArena::<1>::new();
        let mut memory_control = heap_memory_control();
        let mut devices = DeviceAuthority::<0, 0>::new();
        let mut gateway = FixtureBootResidentGateway::new();
        let mut entropy = DegradedBootEntropy;
        let mut clock = FixtureBootMonotonic {
            calls: 0,
            result: Ok(Deadline::new(1_000, 9)),
        };
        let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        let receipt = boot
            .commit_production_residents_with_sources(
                &mut transaction,
                &mut resident,
                &mut TestFaultAuthority::<2, 2>::armed_for_test(),
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                &mut devices,
                &mut audit_invocations,
                &mut entropy,
                &mut clock,
                &mut gateway,
            )
            .expect("published materializer must commit the resident set");
        drop(transaction);
        assert_eq!(ledger.phase(), BootGenerationPhase::SourceReleasePending);
        assert_eq!(ledger.pending_source_release(), Some(receipt));
        freeze_production_inventory(&mut ledger, &mut CorrelatingFreezeExchange)
            .expect("Frozen must consume the exact pending resident receipt");
        assert_eq!(ledger.phase(), BootGenerationPhase::RootsMaterialized);
        assert_eq!(ledger.pending_source_release(), None);
        core::mem::forget(boot);
        core::mem::forget(resident);
    }

    struct FrozenProductionBoot {
        ledger: Box<BootGenerationLedger>,
        boot: Box<ProductionBootGenerationState>,
        resident: Box<ProductionResidentPageState>,
        fault: Box<TestFaultAuthority<2, 2>>,
        lifecycle: Box<MaterializerAuth>,
        endpoint_arena: EndpointArena<1, 4>,
        endpoint_waits: WaitCore<2, 2, 0>,
        publication_permits: PublicationPermitArena<1>,
        memory_control: Box<MemoryControlAuthority>,
        devices: DeviceAuthority<0, 0>,
    }

    fn freeze_production_boot() -> FrozenProductionBoot {
        let mut audit_invocations = InvocationArena::<4>::new();
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let presented = presented_page_for(&bytes);
        let mut ledger = heap_ledger();
        let mut boot = ProductionBootGenerationState::heap_new();
        let mut resident = ProductionResidentPageState::heap_new();
        let mut fault = Box::new(TestFaultAuthority::<2, 2>::armed_for_test());
        let mut transaction = boot
            .begin_production_generation_and_bind(
                &mut ledger,
                &mut resident,
                &bytes,
                &presented,
                &ALLOW_ROOTS,
                &mut CorrelatingBindExchange,
            )
            .unwrap();
        let mut lifecycle = heap_lifecycle();
        let mut endpoint_arena = EndpointArena::<1, 4>::new();
        let mut endpoint_waits = WaitCore::<2, 2, 0>::new();
        let mut publication_permits = PublicationPermitArena::<1>::new();
        let mut memory_control = heap_memory_control();
        let mut devices = DeviceAuthority::<0, 0>::new();
        let mut gateway = FixtureBootResidentGateway::new();
        let mut entropy = DegradedBootEntropy;
        let mut clock = FixtureBootMonotonic {
            calls: 0,
            result: Ok(Deadline::new(1_000, 9)),
        };
        {
            let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
            boot.commit_production_residents_with_sources(
                &mut transaction,
                &mut resident,
                fault.as_mut(),
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                &mut devices,
                &mut audit_invocations,
                &mut entropy,
                &mut clock,
                &mut gateway,
            )
            .expect("published materializer must commit the resident set");
        }
        drop(transaction);
        freeze_production_inventory(&mut ledger, &mut CorrelatingFreezeExchange)
            .expect("Frozen must consume the exact pending resident receipt");
        FrozenProductionBoot {
            ledger,
            boot,
            resident,
            fault,
            lifecycle,
            endpoint_arena,
            endpoint_waits,
            publication_permits,
            memory_control,
            devices,
        }
    }

    struct FrozenProductionThreeRootBoot {
        ledger: Box<BootGenerationLedger>,
        boot: Box<ProductionBootGenerationState>,
        resident: Box<ProductionResidentPageState>,
        fault: Box<TestFaultAuthority<3, 3>>,
        lifecycle: Box<ThreeRootMaterializerAuth>,
        endpoint_arena: EndpointArena<3, 4>,
        endpoint_waits: WaitCore<3, 12, 4>,
        publication_permits: PublicationPermitArena<3>,
        memory_control: Box<MemoryControlAuthority>,
        objects: Box<ObjectAuthority<4, 64, 1, 2>>,
    }

    impl ObjectAccess for Box<ObjectAuthority<4, 64, 1, 2>> {
        fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
            (**self).current_revocation(object)
        }

        fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
            (**self).buffer_len(object)
        }

        fn read_buffer_exact(
            &self,
            object: ObjectRef,
            output: &mut [u8],
        ) -> Result<(), KernelStatus> {
            (**self).read_buffer_exact(object, output)
        }

        fn preflight_generic_ipc_transfer(&self, object: ObjectRef) -> Result<(), KernelStatus> {
            (**self).preflight_generic_ipc_transfer(object)
        }

        fn ipc_bulk_buffer_for_invocation(
            &self,
            invocation: ObjectRef,
        ) -> Result<Option<ObjectRef>, KernelStatus> {
            (**self).ipc_bulk_buffer_for_invocation(invocation)
        }

        fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
            (**self).retain(object)
        }

        fn release(&mut self, object: ObjectRef) {
            (**self).release(object)
        }
    }

    fn freeze_production_three_root_boot() -> FrozenProductionThreeRootBoot {
        freeze_production_three_root_boot_with_dma(false)
    }

    fn freeze_production_three_root_dma_boot() -> FrozenProductionThreeRootBoot {
        freeze_production_three_root_boot_with_dma(true)
    }

    fn freeze_production_three_root_bulk_boot() -> FrozenProductionThreeRootBoot {
        freeze_production_three_root_boot_with_source(
            semantic_three_root_bulk_bundle(),
            &THREE_ROOT_BULK_POLICY,
            false,
        )
    }

    fn freeze_production_three_root_boot_with_dma(
        include_dma: bool,
    ) -> FrozenProductionThreeRootBoot {
        let (bytes, policy) = if include_dma {
            (semantic_three_root_dma_bundle(), &THREE_ROOT_DMA_POLICY)
        } else {
            (
                semantic_three_root_layout_device_bundle(),
                &THREE_ROOT_POLICY,
            )
        };
        freeze_production_three_root_boot_with_source(bytes, policy, include_dma)
    }

    fn freeze_production_three_root_boot_with_source(
        bytes: Vec<u8>,
        policy: &ThreeRootPolicy,
        dma_workspace: bool,
    ) -> FrozenProductionThreeRootBoot {
        let mut audit_invocations = InvocationArena::<4>::new();
        let presented = presented_page_for(&bytes);
        let mut ledger = heap_ledger();
        let mut boot = ProductionBootGenerationState::heap_new();
        let mut resident = ProductionResidentPageState::heap_new();
        let mut fault = Box::new(TestFaultAuthority::<3, 3>::armed_for_test());
        let mut transaction = boot
            .begin_production_generation_and_bind(
                &mut ledger,
                &mut resident,
                &bytes,
                &presented,
                policy,
                &mut CorrelatingBindExchange,
            )
            .unwrap();
        let mut lifecycle = heap_three_root_lifecycle();
        let mut endpoint_arena = EndpointArena::<3, 4>::new();
        let mut endpoint_waits = WaitCore::<3, 12, 4>::new();
        let mut publication_permits = PublicationPermitArena::<3>::new();
        let mut memory_control = heap_memory_control();
        let mut objects = Box::new(ObjectAuthority::<4, 64, 1, 2>::new());
        let mut gateway = if dma_workspace {
            FixtureBootResidentGateway::for_workspace(WorkspaceResourceIdentity::new(4, 5).unwrap())
        } else {
            FixtureBootResidentGateway::new()
        };
        let mut entropy = DegradedBootEntropy;
        let mut clock = FixtureBootMonotonic {
            calls: 0,
            result: Ok(Deadline::new(1_000, 9)),
        };
        {
            let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
            boot.commit_production_residents_with_sources(
                &mut transaction,
                &mut resident,
                fault.as_mut(),
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                objects.devices_mut(),
                &mut audit_invocations,
                &mut entropy,
                &mut clock,
                &mut gateway,
            )
            .expect("published three-root materializer must commit the resident set");
        }
        drop(transaction);
        freeze_production_inventory(&mut ledger, &mut CorrelatingFreezeExchange)
            .expect("Frozen must consume the exact pending resident receipt");
        FrozenProductionThreeRootBoot {
            ledger,
            boot,
            resident,
            fault,
            lifecycle,
            endpoint_arena,
            endpoint_waits,
            publication_permits,
            memory_control,
            objects,
        }
    }

    // Real materialization/StartCommit/MM import fixture, including the MM provider. The older
    // two-root fixture has only a PM client in MM and cannot establish a pager publication.
    fn ready_pager_boot(
        mm_ready: bool,
    ) -> (
        FrozenProductionThreeRootBoot,
        StartFact,
        StartFact,
        Option<StartFact>,
    ) {
        let policy = ThreeRootPolicy {
            mm_endpoint: if cfg!(feature = "c4-memory-import") {
                &packaging::qemu_virt_m1_c3::C4_MM_SYSTEM_MEMORY_ENDPOINT_POLICY
            } else {
                &packaging::qemu_virt_m1_c3::MM_SYSTEM_MEMORY_ENDPOINT_POLICY
            },
            ..THREE_ROOT_POLICY
        };
        let mut f = freeze_production_three_root_boot_with_source(
            semantic_three_root_bundle_with_options(false, true, false, false),
            &policy,
            false,
        );
        let pm = f.boot.initial_handle_object(0, 0).unwrap();
        let mm_permit = f.boot.initial_handle_object(0, 1).unwrap();
        let target_permit = f.boot.initial_handle_object(0, 2).unwrap();
        let mm = f.boot.initial_handle_object(1, 0).unwrap();
        let mut endpoints = EndpointAuthority::new(&mut f.endpoint_arena, &mut f.endpoint_waits);
        f.boot
            .start_production_pm(
                &mut f.ledger,
                f.lifecycle.as_mut(),
                &mut endpoints,
                &mut f.publication_permits,
                &mut f.memory_control,
                f.objects.devices_mut(),
                &mut f.fault,
                &mut f.resident,
                Deadline::new(1_001, 9),
            )
            .unwrap();
        let ready = publish_production_boot_root_ready(
            &mut f.ledger,
            f.lifecycle.as_ref(),
            endpoints.wait_core_mut(),
            pm,
            [0xA6; 32],
        )
        .unwrap();
        assert!(ready.wakes().as_slice().is_empty());
        let pm_start = f.lifecycle.start_fact(pm).unwrap();
        let mm_start = *f
            .boot
            .start_production_mm(
                &mut f.ledger,
                f.lifecycle.as_mut(),
                &mut endpoints,
                &mut f.publication_permits,
                &mut f.memory_control,
                f.objects.devices_mut(),
                &mut f.fault,
                &mut f.resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<3>(),
            )
            .unwrap()
            .value();
        let target_start = if mm_ready {
            let mut output = MaybeUninit::uninit();
            assert_eq!(
                f.boot
                    .commit_production_mm_ready_with_gateway_outcome(
                        &mut f.ledger,
                        f.lifecycle.as_mut(),
                        &mut f.resident,
                        &mut f.memory_control,
                        endpoints.wait_core_mut(),
                        &mut FixtureBootResidentGateway::new(),
                        mm,
                        [0x73; 32],
                        &mut output,
                    )
                    .unwrap(),
                BootMaterializerCommitOutcome::Committed
            );
            let mut device_owner = DeviceGenerationOwnerSlot::vacant();
            device_owner
                .arm(
                    f.ledger.generation().unwrap(),
                    f.ledger.issue_device_gateway_operations().unwrap(),
                    DeviceGatewaySession::new(FixtureNoopDeviceGateway),
                    SharedDmaControlPage(Rc::new(RefCell::new([0u8; DMA_CONTROL_PAGE_BYTES]))),
                )
                .unwrap();
            let start = *f
                .boot
                .start_production_post_mm_root(
                    &mut f.ledger,
                    f.lifecycle.as_mut(),
                    &mut endpoints,
                    &mut f.publication_permits,
                    &mut InvocationArena::<4>::new(),
                    f.objects.devices_mut(),
                    &mut f.fault,
                    &mut f.resident,
                    &mut device_owner,
                    pm,
                    target_permit,
                    Deadline::new(1_001, 9),
                    &mut new_boot_start_scratch::<3>(),
                )
                .unwrap()
                .value();
            assert_eq!(f.ledger.health().unwrap().ready_mask, 0b011);
            Some(start)
        } else {
            None
        };
        drop(endpoints);
        (f, pm_start, mm_start, target_start)
    }

    /// Production-sized owners with the caller's exact publication and Wait storage.
    /// Bundle/policy, resident gateway and fault key are finite test inputs. MM Ready comes
    /// from the original handoff/control transaction, never from a readiness-mask assignment.
    pub(crate) unsafe fn prepare_formal_ready_mm_runtime<PUB>(
        runtime: *mut crate::production_runtime::ProductionRuntimeAuthority<PUB>,
        foundation_roots: u16,
    ) -> [StartFact; 3]
    where
        PUB: crate::lifecycle::ProcessPublicationAccess
            + crate::lifecycle::ProcessHandleTableAccess<
                { crate::capability::MAX_HANDLES_PER_PROCESS },
            >,
    {
        unsafe { prepare_formal_ready_mm_runtime_with_source_selector(runtime, foundation_roots, false) }
    }

    /// Source result methods require the fixed production MM control selector. All ordinary
    /// three-root fixtures keep their original layout. The sole difference is an initial plan
    /// input, admitted by the same existing test policy and original materializer/Ready owners.
    pub(crate) unsafe fn prepare_formal_ready_mm_runtime_with_source_selector<PUB>(
        runtime: *mut crate::production_runtime::ProductionRuntimeAuthority<PUB>,
        foundation_roots: u16,
        source_control_selector: bool,
    ) -> [StartFact; 3]
    where
        PUB: crate::lifecycle::ProcessPublicationAccess
            + crate::lifecycle::ProcessHandleTableAccess<
                { crate::capability::MAX_HANDLES_PER_PROCESS },
            >,
    {
        use crate::production_runtime::{
            ProductionRuntimeAuthority as Runtime, PRODUCTION_PUBLICATION_PERMITS,
        };
        let policy = ThreeRootPolicy {
            foundation_roots,
            mm_endpoint: if cfg!(feature = "c4-memory-import") {
                &packaging::qemu_virt_m1_c3::C4_MM_SYSTEM_MEMORY_ENDPOINT_POLICY
            } else {
                &packaging::qemu_virt_m1_c3::MM_SYSTEM_MEMORY_ENDPOINT_POLICY
            },
            ..THREE_ROOT_POLICY
        };
        let bytes = semantic_three_root_bundle_with_source_selector(
            false, true, false, false, true, source_control_selector);
        let presented = presented_page_for(&bytes);
        // Disjoint fields of the caller's initialized, stable boxed runtime.
        let ledger = unsafe { &mut *Runtime::boot_generation_ptr(runtime) };
        let boot = unsafe { &mut *Runtime::boot_ptr(runtime) };
        let resident = unsafe { &mut *Runtime::resident_ptr(runtime) };
        let fault = unsafe { &mut *Runtime::fault_ptr(runtime) };
        let life = unsafe { &mut *Runtime::lifecycle_ptr(runtime) };
        let waits = unsafe { &mut *Runtime::waits_ptr(runtime) };
        let objects = unsafe { &mut *Runtime::objects_ptr(runtime) };
        let control = unsafe { &mut *Runtime::memory_control_ptr(runtime) };
        let arena = unsafe { &mut *Runtime::endpoints_ptr(runtime) };
        let publications = unsafe { &mut *Runtime::publication_permits_ptr(runtime) };
        let invocations = unsafe { &mut *Runtime::invocations_ptr(runtime) };
        *fault = crate::production_runtime::ProductionFaultAuthority::armed_for_test();
        let mut transaction = boot
            .begin_production_generation_and_bind(
                ledger,
                resident,
                &bytes,
                &presented,
                &policy,
                &mut CorrelatingBindExchange,
            )
            .unwrap();
        let mut gateway = FixtureBootResidentGateway::new();
        let mut clock = FixtureBootMonotonic {
            calls: 0,
            result: Ok(Deadline::new(1_000, 9)),
        };
        {
            let mut endpoints = EndpointAuthority::new(arena, waits);
            boot.commit_production_residents_with_sources(
                &mut transaction,
                resident,
                fault,
                life,
                &mut endpoints,
                publications,
                control,
                objects.devices_mut(),
                invocations,
                &mut DegradedBootEntropy,
                &mut clock,
                &mut gateway,
            )
            .unwrap();
        }
        drop(transaction);
        freeze_production_inventory(ledger, &mut CorrelatingFreezeExchange).unwrap();
        let pm = boot.initial_handle_object(0, 0).unwrap();
        let mm_permit = boot.initial_handle_object(0, 1).unwrap();
        let target_permit = boot.initial_handle_object(0, 2).unwrap();
        let mm = boot.initial_handle_object(1, 0).unwrap();
        let mut endpoints = EndpointAuthority::new(arena, waits);
        boot.start_production_pm(
            ledger,
            life,
            &mut endpoints,
            publications,
            control,
            objects.devices_mut(),
            fault,
            resident,
            Deadline::new(1_001, 9),
        )
        .unwrap();
        let ready = publish_production_boot_root_ready(
            ledger,
            life,
            endpoints.wait_core_mut(),
            pm,
            [0xA6; 32],
        )
        .unwrap();
        assert!(ready.wakes().as_slice().is_empty());
        let pm_start = life.start_fact(pm).unwrap();
        let mm_start = *boot
            .start_production_mm(
                ledger,
                life,
                &mut endpoints,
                publications,
                control,
                objects.devices_mut(),
                fault,
                resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<PRODUCTION_PUBLICATION_PERMITS>(),
            )
            .unwrap()
            .value();
        let mut output = MaybeUninit::uninit();
        assert_eq!(
            boot.commit_production_mm_ready_with_gateway_outcome(
                ledger,
                life,
                resident,
                control,
                endpoints.wait_core_mut(),
                &mut gateway,
                mm,
                [0x73; 32],
                &mut output,
            )
            .unwrap(),
            BootMaterializerCommitOutcome::Committed
        );
        let mut device_owner = DeviceGenerationOwnerSlot::vacant();
        device_owner
            .arm(
                ledger.generation().unwrap(),
                ledger.issue_device_gateway_operations().unwrap(),
                DeviceGatewaySession::new(FixtureNoopDeviceGateway),
                SharedDmaControlPage(Rc::new(RefCell::new([0; DMA_CONTROL_PAGE_BYTES]))),
            )
            .unwrap();
        let seed_start = *boot
            .start_production_post_mm_root(
                ledger,
                life,
                &mut endpoints,
                publications,
                invocations,
                objects.devices_mut(),
                fault,
                resident,
                &mut device_owner,
                pm,
                target_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<PRODUCTION_PUBLICATION_PERMITS>(),
            )
            .unwrap()
            .value();
        assert_eq!(ledger.health().unwrap().ready_mask, 0b011);
        assert_eq!(
            boot.handoff_phase(),
            crate::boot_memory_handoff::BootMemoryHandoffPhase::Committed
        );
        assert_eq!(control.phase(), MemoryControlPhase::Active);
        [pm_start, mm_start, seed_start]
    }

    #[test]
    fn pager_ready_requires_committed_mm_and_exact_non_mm_target() {
        use crate::boot_runtime::preflight_ready_boot_pager_activation as prepare;
        let (f, pm, mm, _) = ready_pager_boot(false);
        let mut f = ManuallyDrop::new(f);
        let f = &mut *f;
        let endpoints = EndpointAuthority::new(&mut f.endpoint_arena, &mut f.endpoint_waits);
        assert!(prepare(
            &f.ledger,
            f.lifecycle.as_ref(),
            &f.memory_control,
            &endpoints,
            &f.fault,
            pm,
            Deadline::new(1_002, 9)
        )
        .is_err());
        assert_eq!(f.memory_control.phase(), MemoryControlPhase::Prepared);
        assert_eq!(f.lifecycle.start_fact(mm.process).unwrap(), mm);
        assert_eq!(f.fault.address_space_pending(pm.address_space), Ok(0));

        let (f, _, mm, target) = ready_pager_boot(true);
        let mut f = ManuallyDrop::new(f);
        let f = &mut *f;
        let target = target.unwrap();
        let endpoints = EndpointAuthority::new(&mut f.endpoint_arena, &mut f.endpoint_waits);
        assert!(matches!(
            prepare(
                &f.ledger,
                f.lifecycle.as_ref(),
                &f.memory_control,
                &endpoints,
                &f.fault,
                mm,
                Deadline::new(1_002, 9)
            ),
            Err(KernelStatus::OperationDenied)
        ));
        let mut wrong = target;
        wrong.start_commit_sequence += 1;
        assert!(prepare(
            &f.ledger,
            f.lifecycle.as_ref(),
            &f.memory_control,
            &endpoints,
            &f.fault,
            wrong,
            Deadline::new(1_002, 9)
        )
        .is_err());
        assert!(prepare(
            &f.ledger,
            f.lifecycle.as_ref(),
            &f.memory_control,
            &endpoints,
            &f.fault,
            target,
            Deadline::new(1_002, 10)
        )
        .is_err());
        assert!(prepare(
            &f.ledger,
            f.lifecycle.as_ref(),
            &f.memory_control,
            &endpoints,
            &f.fault,
            target,
            Deadline::new(u64::MAX, 9)
        )
        .is_err());
        assert!(prepare(
            &f.ledger,
            f.lifecycle.as_ref(),
            &f.memory_control,
            &endpoints,
            &f.fault,
            target,
            Deadline::new(1_002, 9)
        )
        .is_ok());
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn anonymous_commit_publishes_with_ready_mm_then_captures_exact_fault() {
        use crate::boot_runtime::publish_ready_anonymous_layout;
        use crate::fault::{
            AccessKind, DispatchDecision, FaultKind, MappingViewState, MemoryViolationReason,
        };
        let (f, _, mm, target) = ready_pager_boot(true);
        let mut f = ManuallyDrop::new(f);
        let f = &mut *f;
        let target = target.unwrap();
        let request = crate::lifecycle::anonymous_test_request(target);
        let record = f
            .lifecycle
            .prepare_anonymous_layout(&mut f.fault, target, request)
            .unwrap();
        let held = f
            .fault
            .retained_anonymous_view(target, record.mapping())
            .unwrap();
        assert_eq!(held.state, MappingViewState::Prepared);
        assert_eq!(
            f.fault
                .classify_fault(target.address_space, request.gva, AccessKind::Write),
            Err(MemoryViolationReason::AddressNotInView)
        );
        // This fixture models the exact HS Committed boundary; real op7 calls this same local
        // publication from the original Committed MemoryControl journal before returning.
        f.lifecycle.commit_anonymous_layout(record);
        let endpoints = EndpointAuthority::new(&mut f.endpoint_arena, &mut f.endpoint_waits);
        assert!(publish_ready_anonymous_layout(
            &f.ledger,
            f.lifecycle.as_ref(),
            &f.memory_control,
            &endpoints,
            &mut f.fault,
            record,
            Deadline::new(u64::MAX, 9)
        )
        .is_err());
        assert_eq!(
            f.fault
                .retained_anonymous_view(target, record.mapping())
                .unwrap(),
            held
        );
        let now = Deadline::new(1_002, 9);
        publish_ready_anonymous_layout(
            &f.ledger,
            f.lifecycle.as_ref(),
            &f.memory_control,
            &endpoints,
            &mut f.fault,
            record,
            now,
        )
        .unwrap();
        let view = f
            .fault
            .published_view_observation(target.address_space, record.mapping().id)
            .unwrap();
        assert_eq!(view.state, MappingViewState::Reserved);
        assert_eq!(view.epoch, held.epoch);
        assert_eq!(f.lifecycle.start_fact(target.process), Ok(target));
        publish_ready_anonymous_layout(
            &f.ledger,
            f.lifecycle.as_ref(),
            &f.memory_control,
            &endpoints,
            &mut f.fault,
            record,
            now,
        )
        .unwrap();
        let thread = ThreadKey::new(target.thread.slot, target.thread.generation).unwrap();
        let DispatchDecision::Captured(id) = f.fault.dispatch_fault(
            thread,
            request.gva,
            0x4000,
            AccessKind::Write,
            FaultKind::NotPresent,
            false,
        ) else {
            panic!("published anonymous view must capture")
        };
        let endpoint = f
            .lifecycle
            .handles(mm.process)
            .unwrap()
            .resolve(
                shared::system_boot::mm_system_memory_endpoint_handle(),
                HandleType::Endpoint,
                Rights::from_bits(shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE),
            )
            .unwrap()
            .object;
        let delivery = f
            .fault
            .preflight_next_fault_delivery(
                endpoint,
                mm.process,
                crate::fault::PagerEpoch::new(1).unwrap(),
            )
            .unwrap();
        assert_eq!(delivery.context().fault, id);
        assert_eq!(delivery.context().mapping, record.mapping().id);
        assert_eq!(delivery.context().mapping_epoch, held.epoch);
        assert_ne!(
            held.epoch,
            record.mapping().generation,
            "kernel view epoch is independent of the sealed MM layout generation"
        );
        assert_eq!(
            delivery.context().charge_owner,
            record.mapping().charge_owner
        );
        assert_eq!(delivery.context().process, target.process);
        assert_eq!(f.fault.address_space_pending(target.address_space), Ok(1));
        assert_eq!(endpoints.queue_len(endpoint), Ok(0));
        // A later reservation reuses the same authenticated pager even while another view has
        // an undelivered fault; only the first BootWired activation requires an empty backlog.
        let second_request = shared::memory_control_anonymous::MemoryControlAnonymousRequest {
            reservation: shared::kernel_abi::VirtualLayoutReservationId::new(1, 1).unwrap(),
            object: shared::boot_memory_import::BootMemoryImportIdentity {
                slot: request.object.slot + 1,
                ..request.object
            },
            mapping_id: request.mapping_id + 1,
            gva: request.gva + 8 * crate::vm::PAGE_SIZE,
            ..request
        };
        let second = f
            .lifecycle
            .prepare_anonymous_layout(&mut f.fault, target, second_request)
            .unwrap();
        f.lifecycle.commit_anonymous_layout(second);
        publish_ready_anonymous_layout(
            &f.ledger,
            f.lifecycle.as_ref(),
            &f.memory_control,
            &endpoints,
            &mut f.fault,
            second,
            now,
        )
        .unwrap();
        assert_eq!(
            f.fault
                .published_view_observation(target.address_space, second.mapping().id)
                .unwrap()
                .state,
            MappingViewState::Reserved
        );
        assert_eq!(
            f.fault
                .preflight_next_fault_delivery(
                    endpoint,
                    mm.process,
                    crate::fault::PagerEpoch::new(1).unwrap()
                )
                .unwrap()
                .context(),
            delivery.context()
        );
        assert_eq!(f.fault.address_space_pending(target.address_space), Ok(1));
    }

    #[test]
    fn pager_ready_activates_pre_ready_root_once_without_touching_ordinary_ipc() {
        use crate::boot_runtime::{
            commit_ready_boot_pager_activation as commit,
            preflight_ready_boot_pager_activation as prepare,
        };
        let (f, _, mm, target) = ready_pager_boot(true);
        let mut f = ManuallyDrop::new(f);
        let f = &mut *f;
        let target = target.unwrap();
        let endpoints = EndpointAuthority::new(&mut f.endpoint_arena, &mut f.endpoint_waits);
        let endpoint = f
            .lifecycle
            .handles(mm.process)
            .unwrap()
            .resolve(
                shared::system_boot::mm_system_memory_endpoint_handle(),
                HandleType::Endpoint,
                Rights::from_bits(shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE),
            )
            .unwrap()
            .object;
        let route = endpoints.route(endpoint).unwrap();
        let table = f.lifecycle.handles(mm.process).unwrap().snapshot_id();
        let health = f.ledger.health();
        let binding = crate::fault::PagerBinding {
            address_space: target.address_space,
            endpoint,
            pager: mm.process,
            epoch: crate::fault::PagerEpoch::new(1).unwrap(),
            budget: crate::fault::FaultBudgetPolicy {
                per_thread: 1,
                per_address_space: 3,
            },
        };
        let now = Deadline::new(1_002, 9);
        let expired = prepare(
            &f.ledger,
            f.lifecycle.as_ref(),
            &f.memory_control,
            &endpoints,
            &f.fault,
            target,
            now,
        )
        .unwrap();
        assert!(commit(
            &f.ledger,
            f.lifecycle.as_ref(),
            &f.memory_control,
            &endpoints,
            &mut f.fault,
            expired,
            Deadline::new(u64::MAX, 9)
        )
        .is_err());
        let first = prepare(
            &f.ledger,
            f.lifecycle.as_ref(),
            &f.memory_control,
            &endpoints,
            &f.fault,
            target,
            now,
        )
        .unwrap();
        let second = prepare(
            &f.ledger,
            f.lifecycle.as_ref(),
            &f.memory_control,
            &endpoints,
            &f.fault,
            target,
            now,
        )
        .unwrap();
        assert_eq!(
            commit(
                &f.ledger,
                f.lifecycle.as_ref(),
                &f.memory_control,
                &endpoints,
                &mut f.fault,
                first,
                now
            ),
            Ok(())
        );
        assert_eq!(
            commit(
                &f.ledger,
                f.lifecycle.as_ref(),
                &f.memory_control,
                &endpoints,
                &mut f.fault,
                second,
                now
            ),
            Err(KernelStatus::AlreadyCompleted)
        );
        assert!(matches!(
            f.fault.preflight_boot_pager_activation(
                binding,
                target.process,
                target.lifecycle_epoch,
                crate::fault::FaultOrigin {
                    subject: target.context.subject,
                    workspace: target.context.workspace.workspace,
                    package_instance: target.context.package_instance,
                }
            ),
            Err(KernelStatus::AlreadyCompleted)
        ));
        assert_eq!(endpoints.route(endpoint), Ok(route));
        assert_eq!(endpoints.queue_len(endpoint), Ok(0));
        assert_eq!(f.fault.address_space_pending(target.address_space), Ok(0));
        assert_eq!(f.lifecycle.start_fact(target.process), Ok(target));
        assert_eq!(
            f.lifecycle.handles(mm.process).unwrap().snapshot_id(),
            table
        );
        assert_eq!(f.ledger.health(), health);
    }

    #[test]
    fn pager_ready_rechecks_current_capability_and_authority_before_commit() {
        use crate::boot_runtime::{
            commit_ready_boot_pager_activation as commit,
            preflight_ready_boot_pager_activation as prepare,
        };
        for change in 0..5 {
            let (f, _, mm, target) = ready_pager_boot(true);
            let mut f = ManuallyDrop::new(f);
            let f = &mut *f;
            let target = target.unwrap();
            let now = Deadline::new(1_002, 9);
            let mut endpoints =
                EndpointAuthority::new(&mut f.endpoint_arena, &mut f.endpoint_waits);
            let handle = shared::system_boot::mm_system_memory_endpoint_handle();
            let capability = *f
                .lifecycle
                .handles(mm.process)
                .unwrap()
                .resolve(handle, HandleType::Endpoint, Rights::from_bits(0))
                .unwrap();
            let plan = prepare(
                &f.ledger,
                f.lifecycle.as_ref(),
                &f.memory_control,
                &endpoints,
                &f.fault,
                target,
                now,
            )
            .unwrap();
            match change {
                0 => {
                    // Still-valid narrowed capability: only full prepared equality catches drift.
                    let mut bounds = capability.grant.bounds;
                    bounds.operation_budget_ceiling = 0;
                    f.lifecycle
                        .live_handles(mm.process)
                        .unwrap()
                        .restrict(handle, bounds)
                        .unwrap();
                    assert!(prepare(
                        &f.ledger,
                        f.lifecycle.as_ref(),
                        &f.memory_control,
                        &endpoints,
                        &f.fault,
                        target,
                        now
                    )
                    .is_ok());
                }
                1 => {
                    f.lifecycle
                        .live_handles(mm.process)
                        .unwrap()
                        .close(handle, &mut endpoints)
                        .unwrap();
                }
                2 => {
                    let active = f.ledger.active_mm_pager_owner(target).unwrap();
                    let revoke = f
                        .memory_control
                        .preflight_revoke(active.object(), mm)
                        .unwrap();
                    f.memory_control.commit_begin_revocation(revoke);
                }
                3 => {
                    let death = endpoints
                        .provider_died(capability.object, mm.process)
                        .unwrap();
                    assert!(death.invocations().is_empty());
                    assert!(death.wakes.as_slice().is_empty());
                }
                4 => {
                    f.fault.freeze_address_space(target.address_space).unwrap();
                }
                _ => unreachable!(),
            }
            assert!(
                commit(
                    &f.ledger,
                    f.lifecycle.as_ref(),
                    &f.memory_control,
                    &endpoints,
                    &mut f.fault,
                    plan,
                    now
                )
                .is_err(),
                "change {change}"
            );
            assert_eq!(f.fault.address_space_pending(target.address_space), Ok(0));
            assert_eq!(f.lifecycle.start_fact(target.process), Ok(target));
            if change == 0 {
                let retry = prepare(
                    &f.ledger,
                    f.lifecycle.as_ref(),
                    &f.memory_control,
                    &endpoints,
                    &f.fault,
                    target,
                    now,
                )
                .unwrap();
                assert_eq!(
                    commit(
                        &f.ledger,
                        f.lifecycle.as_ref(),
                        &f.memory_control,
                        &endpoints,
                        &mut f.fault,
                        retry,
                        now
                    ),
                    Ok(())
                );
            }
        }
    }

    #[test]
    fn pager_ready_rejects_historical_mm_ready_after_real_d90() {
        use crate::boot_runtime::{
            commit_ready_boot_pager_activation as commit,
            preflight_ready_boot_pager_activation as prepare,
        };
        let (f, _, mm, target) = ready_pager_boot(true);
        let mut f = ManuallyDrop::new(f);
        let f = &mut *f;
        let target = target.unwrap();
        let now = Deadline::new(1_002, 9);
        let mut endpoints = EndpointAuthority::new(&mut f.endpoint_arena, &mut f.endpoint_waits);
        let active = f.ledger.active_mm_pager_owner(target).unwrap();
        endpoints
            .wait_core_mut()
            .bind_thread(ThreadKey::new(mm.thread.slot, mm.thread.generation).unwrap())
            .unwrap();
        let plan = prepare(
            &f.ledger,
            f.lifecycle.as_ref(),
            &f.memory_control,
            &endpoints,
            &f.fault,
            target,
            now,
        )
        .unwrap();
        let terminated = terminate_boot_mm(
            &mut f.ledger,
            f.lifecycle.as_mut(),
            &mut f.memory_control,
            &mut f.objects,
            f.boot.handoff_authority(),
            &mut endpoints,
            &mut f.fault,
            mm.process,
            ExitOperationId::new(0x245).unwrap(),
            TerminationCause::Fault,
            TerminationActor::Kernel,
            0,
        )
        .unwrap();
        assert_eq!(terminated.value().process, mm.process);
        assert_eq!(f.ledger.phase(), BootGenerationPhase::Unhealthy);
        assert_eq!(f.memory_control.phase(), MemoryControlPhase::Revoking);
        assert_eq!(f.ledger.retained_mm_memory_control_fact(), Ok(active));
        assert!(f.ledger.active_mm_pager_owner(target).is_err());
        assert!(f.lifecycle.start_fact(mm.process).is_err());
        assert_eq!(f.lifecycle.start_fact(target.process), Ok(target));
        assert!(commit(
            &f.ledger,
            f.lifecycle.as_ref(),
            &f.memory_control,
            &endpoints,
            &mut f.fault,
            plan,
            now
        )
        .is_err());
        assert_eq!(
            f.fault.address_space_fault_phase(target.address_space),
            Ok(AddressSpaceFaultPhase::Published)
        );
        assert_eq!(f.fault.address_space_pending(target.address_space), Ok(0));
    }

    #[test]
    fn production_pm_start_before_frozen_is_rejected() {
        let mut audit_invocations = crate::invocation::InvocationArena::<4>::new();
        let bytes = semantic_bundle(true, true, 0x11, [0xA5; 32]);
        let presented = presented_page_for(&bytes);
        let mut ledger = heap_ledger();
        let mut boot = ProductionBootGenerationState::heap_new();
        let mut resident = ProductionResidentPageState::heap_new();
        let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
        let mut transaction = boot
            .begin_production_generation_and_bind(
                &mut ledger,
                &mut resident,
                &bytes,
                &presented,
                &ALLOW_ROOTS,
                &mut CorrelatingBindExchange,
            )
            .unwrap();
        let mut lifecycle = heap_lifecycle();
        let mut endpoint_arena = EndpointArena::<1, 4>::new();
        let mut endpoint_waits = WaitCore::<2, 2, 0>::new();
        let mut publication_permits = PublicationPermitArena::<1>::new();
        let mut memory_control = heap_memory_control();
        let mut devices = DeviceAuthority::<0, 0>::new();
        let mut gateway = FixtureBootResidentGateway::new();
        let mut entropy = DegradedBootEntropy;
        let mut clock = FixtureBootMonotonic {
            calls: 0,
            result: Ok(Deadline::new(1_000, 9)),
        };
        {
            let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
            boot.commit_production_residents_with_sources(
                &mut transaction,
                &mut resident,
                &mut fault,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                &mut devices,
                &mut audit_invocations,
                &mut entropy,
                &mut clock,
                &mut gateway,
            )
            .unwrap();
        }
        drop(transaction);
        let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        assert_eq!(
            boot.start_production_pm(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                &mut devices,
                &mut fault,
                &mut resident,
                Deadline::new(1_001, 9),
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(ledger.phase(), BootGenerationPhase::SourceReleasePending);
        core::mem::forget(boot);
        core::mem::forget(resident);
    }

    #[test]
    fn production_pm_first_start_publishes_pm_without_activating_memory_control() {
        let FrozenProductionBoot {
            mut ledger,
            mut boot,
            mut resident,
            mut fault,
            mut lifecycle,
            mut endpoint_arena,
            mut endpoint_waits,
            mut publication_permits,
            mut memory_control,
            mut devices,
        } = freeze_production_boot();
        let endpoint = boot.initial_handle_object(0, 2).unwrap();
        let gateway_facet = boot.initial_handle_object(0, 3).unwrap();
        let clock_facet = boot.initial_handle_object(0, 4).unwrap();
        let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        assert_eq!(
            endpoints.publication(endpoint),
            Err(KernelStatus::OperationDenied)
        );
        let fact = boot
            .start_production_pm(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                &mut devices,
                &mut fault,
                &mut resident,
                Deadline::new(1_001, 9),
            )
            .expect("Frozen generation must StartCommit PM first");
        let receipt = ledger.root_materialization_receipt(0).unwrap();
        let table = lifecycle.process_handle_table(fact.process).unwrap();
        assert_ne!(table.snapshot_id(), receipt.initial_handle_table());
        assert_eq!(
            table.validate_boot_publication(receipt.start_permit(), receipt.initial_handle_table()),
            Ok(())
        );
        assert_eq!(ledger.phase(), BootGenerationPhase::Active);
        assert_eq!(ledger.health().unwrap().started_mask, 1);
        assert_eq!(fact.process, boot.initial_handle_object(0, 0).unwrap());
        assert!(endpoints.publication(endpoint).is_ok());
        assert_eq!(
            boot.machine_facets().active_start_sequence(gateway_facet),
            Some(fact.start_commit_sequence)
        );
        assert_eq!(
            boot.machine_facets().active_start_sequence(clock_facet),
            Some(fact.start_commit_sequence)
        );
        assert_eq!(boot.handoff_phase(), BootMemoryHandoffPhase::Prepared);
        assert_eq!(memory_control.phase(), MemoryControlPhase::Prepared);
        let caller = lifecycle.sealed_caller(fact.process).unwrap();
        assert_eq!(caller.process, fact.process);
        assert_eq!(
            caller.issuer,
            PermitIssuer::BootServiceSet {
                generation: ledger.generation().unwrap(),
            }
        );
        assert_eq!(
            boot.start_production_pm(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                &mut devices,
                &mut fault,
                &mut resident,
                Deadline::new(1_002, 9),
            ),
            Err(KernelStatus::WrongState)
        );
        core::mem::forget(boot);
        core::mem::forget(resident);
    }

    #[test]
    fn production_pm_ready_then_mm_start_arms_handoff_without_activating_memory_control() {
        let FrozenProductionBoot {
            mut ledger,
            mut boot,
            mut resident,
            mut fault,
            mut lifecycle,
            mut endpoint_arena,
            mut endpoint_waits,
            mut publication_permits,
            mut memory_control,
            mut devices,
        } = freeze_production_boot();
        let pm_process = boot.initial_handle_object(0, 0).unwrap();
        let mm_permit = boot.initial_handle_object(0, 1).unwrap();
        let mm_process = boot.initial_handle_object(1, 0).unwrap();
        let handoff_object = boot.initial_handle_object(1, 2).unwrap();
        let memory_control_object = boot.initial_handle_object(1, 3).unwrap();
        assert_eq!(handoff_object.kind, HandleType::BootMemoryHandoff);
        assert_eq!(memory_control_object.kind, HandleType::MemoryControl);
        let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);

        assert_eq!(
            publish_production_boot_root_ready(
                &mut ledger,
                lifecycle.as_mut(),
                endpoints.wait_core_mut(),
                pm_process,
                [0xA6; 32],
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            boot.start_production_mm(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                &mut devices,
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<1>(),
            )
            .unwrap_err()
            .error(),
            BootMaterializerError::WrongPhase
        );

        let pm_fact = boot
            .start_production_pm(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                &mut devices,
                &mut fault,
                &mut resident,
                Deadline::new(1_001, 9),
            )
            .expect("Frozen generation must StartCommit PM first");
        assert_eq!(pm_fact.process, pm_process);
        assert_eq!(
            boot.start_production_mm(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                &mut devices,
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<1>(),
            )
            .unwrap_err()
            .error(),
            BootMaterializerError::LedgerRejected(BootGenerationLedgerError::DependencyNotReady)
        );
        assert_eq!(boot.handoff_phase(), BootMemoryHandoffPhase::Prepared);
        assert_eq!(memory_control.phase(), MemoryControlPhase::Prepared);
        assert_eq!(
            publish_production_boot_root_ready(
                &mut ledger,
                lifecycle.as_mut(),
                endpoints.wait_core_mut(),
                mm_process,
                [0xA6; 32],
            ),
            Err(KernelStatus::OperationDenied)
        );

        let ready = publish_production_boot_root_ready(
            &mut ledger,
            lifecycle.as_mut(),
            endpoints.wait_core_mut(),
            pm_process,
            [0xA6; 32],
        )
        .expect("Live PM must publish ordinary Ready");
        assert_eq!(ready.value().ready_mask, 0b01);
        assert!(ready.wakes().as_slice().is_empty());
        let ready_again = publish_production_boot_root_ready(
            &mut ledger,
            lifecycle.as_mut(),
            endpoints.wait_core_mut(),
            pm_process,
            [0xA6; 32],
        )
        .expect("identical Ready digest is idempotent");
        assert_eq!(ready_again.value().ready_mask, 0b01);
        assert_eq!(
            publish_production_boot_root_ready(
                &mut ledger,
                lifecycle.as_mut(),
                endpoints.wait_core_mut(),
                pm_process,
                [0x73; 32],
            ),
            Err(KernelStatus::OperationDenied)
        );

        let mm_commit = boot
            .start_production_mm(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                &mut devices,
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<1>(),
            )
            .expect("PM Ready must admit SYSTEM MM StartCommit");
        assert!(mm_commit.wakes().as_slice().is_empty());
        let mm_fact = *mm_commit.value();
        assert_eq!(mm_fact.process, mm_process);
        assert_eq!(ledger.health().unwrap().started_mask, 0b11);
        assert_eq!(ledger.health().unwrap().ready_mask, 0b01);
        assert_eq!(boot.handoff_phase(), BootMemoryHandoffPhase::Armed);
        assert_eq!(memory_control.phase(), MemoryControlPhase::Prepared);
        assert_eq!(
            memory_control.active_fact(memory_control_object, mm_fact),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(lifecycle.start_fact(mm_process).unwrap(), mm_fact);
        assert_eq!(
            publish_production_boot_root_ready(
                &mut ledger,
                lifecycle.as_mut(),
                endpoints.wait_core_mut(),
                mm_process,
                [0xA6; 32],
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            boot.start_production_mm(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                &mut devices,
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(1_002, 9),
                &mut new_boot_start_scratch::<1>(),
            )
            .unwrap_err()
            .error(),
            BootMaterializerError::WrongPhase
        );
        assert_eq!(memory_control.phase(), MemoryControlPhase::Prepared);
        core::mem::forget(boot);
        core::mem::forget(resident);
    }

    #[test]
    fn production_mm_ready_activates_root_pinned_memory_control() {
        let FrozenProductionBoot {
            mut ledger,
            mut boot,
            mut resident,
            mut fault,
            mut lifecycle,
            mut endpoint_arena,
            mut endpoint_waits,
            mut publication_permits,
            mut memory_control,
            mut devices,
        } = freeze_production_boot();
        let pm_process = boot.initial_handle_object(0, 0).unwrap();
        let mm_permit = boot.initial_handle_object(0, 1).unwrap();
        let mm_process = boot.initial_handle_object(1, 0).unwrap();
        let memory_control_object = boot.initial_handle_object(1, 3).unwrap();
        let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        boot.start_production_pm(
            &mut ledger,
            lifecycle.as_mut(),
            &mut endpoints,
            &mut publication_permits,
            &mut memory_control,
            &mut devices,
            &mut fault,
            &mut resident,
            Deadline::new(1_001, 9),
        )
        .unwrap();
        let pm_ready = publish_production_boot_root_ready(
            &mut ledger,
            lifecycle.as_mut(),
            endpoints.wait_core_mut(),
            pm_process,
            [0xA6; 32],
        )
        .unwrap();
        assert_eq!(pm_ready.value().ready_mask, 0b01);
        assert!(pm_ready.wakes().as_slice().is_empty());
        let mm_fact = *boot
            .start_production_mm(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                &mut devices,
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<1>(),
            )
            .unwrap()
            .value();
        assert_eq!(
            boot.observe_committed_mm_ready(
                &ledger,
                &memory_control,
                mm_fact,
                lifecycle.handles(mm_process).unwrap(),
                [0x73; 32],
            ),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(
            boot.commit_production_mm_ready_with_gateway_outcome(
                &mut ledger,
                lifecycle.as_mut(),
                &mut resident,
                &mut memory_control,
                endpoints.wait_core_mut(),
                &mut FixtureBootResidentGateway::new(),
                pm_process,
                [0x73; 32],
                &mut MaybeUninit::uninit(),
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            boot.commit_production_mm_ready_with_gateway_outcome(
                &mut ledger,
                lifecycle.as_mut(),
                &mut resident,
                &mut memory_control,
                endpoints.wait_core_mut(),
                &mut FixtureBootResidentGateway::new(),
                mm_process,
                [0; 32],
                &mut MaybeUninit::uninit(),
            ),
            Err(KernelStatus::InvalidDescriptor)
        );

        let mut commit_output = MaybeUninit::uninit();
        let health_outcome = boot
            .commit_production_mm_ready_with_gateway_outcome(
                &mut ledger,
                lifecycle.as_mut(),
                &mut resident,
                &mut memory_control,
                endpoints.wait_core_mut(),
                &mut FixtureBootResidentGateway::new(),
                mm_process,
                [0x73; 32],
                &mut commit_output,
            )
            .expect("Armed MM must first-commit Ready through the production import adapter");
        assert_eq!(health_outcome, BootMaterializerCommitOutcome::Committed);
        let health = unsafe { commit_output.assume_init_ref() };
        assert!(health.wakes().as_slice().is_empty());
        assert_eq!(health.value().started_mask, 0b11);
        assert_eq!(health.value().ready_mask, 0b11);
        assert_eq!(boot.handoff_phase(), BootMemoryHandoffPhase::Committed);
        assert_eq!(memory_control.phase(), MemoryControlPhase::Active);
        let active_control = memory_control
            .active_fact(memory_control_object, mm_fact)
            .unwrap();
        assert_eq!(
            ledger.validate_active_memory_control(active_control),
            Ok(())
        );
        assert_eq!(
            boot.observe_committed_mm_ready(
                &ledger,
                &memory_control,
                mm_fact,
                lifecycle.handles(mm_process).unwrap(),
                [0x73; 32],
            ),
            Ok(*health.value())
        );
        assert_eq!(
            boot.observe_committed_mm_ready(
                &ledger,
                &memory_control,
                mm_fact,
                lifecycle.handles(mm_process).unwrap(),
                [0x74; 32],
            ),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(boot.initial_handle_object(1, 0), None);
        assert_eq!(
            publish_production_boot_root_ready(
                &mut ledger,
                lifecycle.as_mut(),
                endpoints.wait_core_mut(),
                mm_process,
                [0x73; 32],
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            boot.commit_production_mm_ready_with_gateway_outcome(
                &mut ledger,
                lifecycle.as_mut(),
                &mut resident,
                &mut memory_control,
                endpoints.wait_core_mut(),
                &mut FixtureBootResidentGateway::new(),
                mm_process,
                [0x73; 32],
                &mut MaybeUninit::uninit(),
            ),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(memory_control.phase(), MemoryControlPhase::Active);
        core::mem::forget(boot);
        core::mem::forget(resident);
    }

    #[test]
    fn production_committed_mm_canonical_handles_allow_runtime_buffers() {
        let FrozenProductionBoot {
            mut ledger,
            mut boot,
            mut resident,
            mut fault,
            mut lifecycle,
            mut endpoint_arena,
            mut endpoint_waits,
            mut publication_permits,
            mut memory_control,
            mut devices,
        } = freeze_production_boot();
        let pm_process = boot.initial_handle_object(0, 0).unwrap();
        let mm_permit = boot.initial_handle_object(0, 1).unwrap();
        let mm_process = boot.initial_handle_object(1, 0).unwrap();
        let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        boot.start_production_pm(
            &mut ledger,
            lifecycle.as_mut(),
            &mut endpoints,
            &mut publication_permits,
            &mut memory_control,
            &mut devices,
            &mut fault,
            &mut resident,
            Deadline::new(1_001, 9),
        )
        .unwrap();
        let pm_ready = publish_production_boot_root_ready(
            &mut ledger,
            lifecycle.as_mut(),
            endpoints.wait_core_mut(),
            pm_process,
            [0xA6; 32],
        )
        .unwrap();
        assert!(pm_ready.wakes().as_slice().is_empty());
        let mm_fact = *boot
            .start_production_mm(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                &mut devices,
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<1>(),
            )
            .unwrap()
            .value();
        let mut commit_output = MaybeUninit::uninit();
        let mm_ready_outcome = boot
            .commit_production_mm_ready_with_gateway_outcome(
                &mut ledger,
                lifecycle.as_mut(),
                &mut resident,
                &mut memory_control,
                endpoints.wait_core_mut(),
                &mut FixtureBootResidentGateway::new(),
                mm_process,
                [0x73; 32],
                &mut commit_output,
            )
            .unwrap();
        assert_eq!(mm_ready_outcome, BootMaterializerCommitOutcome::Committed);
        assert!(unsafe { commit_output.assume_init_ref() }
            .wakes()
            .as_slice()
            .is_empty());

        let mm_table = lifecycle.handles(mm_process).unwrap();
        let pm_table = lifecycle.handles(pm_process).unwrap();
        let process = mm_table
            .unique_occupied_capability(HandleType::Process, Rights::NONE)
            .unwrap();
        let handoff = mm_table
            .unique_occupied_capability(HandleType::BootMemoryHandoff, Rights::NONE)
            .unwrap();
        let memory_control_capability = mm_table
            .unique_occupied_capability(HandleType::MemoryControl, Rights::NONE)
            .unwrap();
        let clock = pm_table
            .unique_occupied_capability(HandleType::Clock, Rights::NONE)
            .unwrap();
        let endpoint = pm_table
            .unique_occupied_capability(HandleType::Endpoint, Rights::NONE)
            .unwrap();
        let endpoint_grant = GrantCeiling::new(
            GrantBounds::new(
                Rights::from_bits(ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE),
                endpoint.grant.bounds.deadline,
                endpoint.grant.bounds.operation_budget_ceiling,
                endpoint.grant.bounds.delegation_depth,
            ),
            endpoints.current_revocation(endpoint.object).unwrap(),
        );
        let process_grant = GrantCeiling::new(
            GrantBounds::new(
                Rights::from_bits(shared::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER),
                process.grant.bounds.deadline,
                process.grant.bounds.operation_budget_ceiling,
                process.grant.bounds.delegation_depth,
            ),
            process.grant.revocation,
        );
        let canonical = [
            (process.object, process_grant),
            (handoff.object, handoff.grant),
            (
                memory_control_capability.object,
                memory_control_capability.grant,
            ),
            (clock.object, clock.grant),
            (endpoint.object, endpoint_grant),
        ];
        let build_table = |entries: &[(ObjectRef, GrantCeiling)]| {
            let mut table = HandleTable::<8>::new();
            for (object, grant) in entries {
                table.issue(*object, *grant).unwrap();
            }
            table
        };
        let canonical_table = build_table(&canonical);
        assert_eq!(
            boot.preflight_formal_c3_committed_mm_canonical_handles(
                &memory_control,
                mm_fact,
                &canonical_table,
            ),
            Ok(())
        );

        let mut with_buffers = build_table(&canonical);
        let extra_buffer = with_buffers
            .issue(
                object(HandleType::Buffer, 0xC3),
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(1_001, 9), 0, 0),
                    RevocationStamp::new(1, 1),
                ),
            )
            .unwrap();
        assert_eq!(extra_buffer.decode().unwrap().slot, 5);
        let second_buffer = with_buffers
            .issue(
                object(HandleType::Buffer, 0xC4),
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(1_001, 9), 0, 0),
                    RevocationStamp::new(1, 1),
                ),
            )
            .unwrap();
        assert_eq!(second_buffer.decode().unwrap().slot, 6);
        assert_eq!(
            boot.preflight_formal_c3_committed_mm_canonical_handles(
                &memory_control,
                mm_fact,
                &with_buffers,
            ),
            Ok(())
        );
        assert_eq!(
            boot.validate_formal_c3_committed_mm_current(
                &ledger,
                &memory_control,
                mm_fact,
                &with_buffers,
            ),
            Ok(())
        );

        #[cfg(feature = "c4-memory-import")]
        {
            let active = memory_control.active_fact(memory_control_capability.object, mm_fact).unwrap();
            let mut with_source = build_table(&canonical);
            let reservation = with_source.reserve_source_handle(crate::capability::SourceProducerKey {
                boot_generation: active.generation().raw(),
                control: active.object(),
                control_epoch: active.control_epoch(),
                process: mm_fact.process,
                lifecycle_epoch: mm_fact.lifecycle_epoch.raw(),
                operation_id: 1,
            }).unwrap();
            assert!(with_source.has_unpublished_staging());
            assert_eq!(boot.validate_formal_c3_committed_mm_current(
                &ledger, &memory_control, mm_fact, &with_source,
            ), Ok(()));
            with_source.validate_source_handle_reservation(&reservation).unwrap();
            with_source.cancel_source_handle_reservation(reservation);
            assert!(!with_source.has_unpublished_staging());
        }

        let missing_endpoint = build_table(&canonical[..4]);
        assert_eq!(
            boot.preflight_formal_c3_committed_mm_canonical_handles(
                &memory_control,
                mm_fact,
                &missing_endpoint,
            ),
            Err(KernelStatus::OperationDenied)
        );

        let mut wrong_rights_entries = canonical;
        wrong_rights_entries[3].1 = GrantCeiling::new(
            GrantBounds::new(Rights::NONE, Deadline::new(1_001, 9), 0, 0),
            RevocationStamp::new(1, 1),
        );
        let wrong_rights = build_table(&wrong_rights_entries);
        assert_eq!(
            boot.preflight_formal_c3_committed_mm_canonical_handles(
                &memory_control,
                mm_fact,
                &wrong_rights,
            ),
            Err(KernelStatus::OperationDenied)
        );

        let duplicate_object = [
            canonical[0],
            canonical[1],
            canonical[2],
            canonical[3],
            canonical[4],
            canonical[4],
        ];
        let duplicate_object_table = build_table(&duplicate_object);
        assert_eq!(
            boot.preflight_formal_c3_committed_mm_canonical_handles(
                &memory_control,
                mm_fact,
                &duplicate_object_table,
            ),
            Err(KernelStatus::OperationDenied)
        );
        core::mem::forget(boot);
        core::mem::forget(resident);
    }

    #[test]
    fn production_mm_ready_wakes_exact_pm_wait_once() {
        let FrozenProductionThreeRootBoot {
            mut ledger,
            mut boot,
            mut resident,
            mut fault,
            mut lifecycle,
            mut endpoint_arena,
            mut endpoint_waits,
            mut publication_permits,
            mut memory_control,
            mut objects,
        } = freeze_production_three_root_boot();
        let pm_process = boot.initial_handle_object(0, 0).unwrap();
        let mm_permit = boot.initial_handle_object(0, 1).unwrap();
        let block_permit = boot.initial_handle_object(0, 2).unwrap();
        let mm_process = boot.initial_handle_object(1, 0).unwrap();

        let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        let pm_fact = boot
            .start_production_pm(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                objects.devices_mut(),
                &mut fault,
                &mut resident,
                Deadline::new(1_001, 9),
            )
            .unwrap();
        let pm_ready = publish_production_boot_root_ready(
            &mut ledger,
            lifecycle.as_mut(),
            endpoints.wait_core_mut(),
            pm_process,
            [0xA6; 32],
        )
        .unwrap();
        assert_eq!(pm_ready.value().ready_mask, 0b001);

        boot.start_production_mm(
            &mut ledger,
            lifecycle.as_mut(),
            &mut endpoints,
            &mut publication_permits,
            &mut memory_control,
            objects.devices_mut(),
            &mut fault,
            &mut resident,
            mm_permit,
            Deadline::new(1_001, 9),
            &mut new_boot_start_scratch::<3>(),
        )
        .unwrap();

        let source = ledger
            .resolve_start_permit_wait_source(block_permit, START_PERMIT_READY_MASK)
            .unwrap();
        let (observed_sequence, readiness) =
            endpoints.wait_core_mut().source_snapshot(source).unwrap();
        assert_eq!(readiness & START_PERMIT_READY_MASK, 0);
        let waiter = ThreadKey::new(pm_fact.thread.slot, pm_fact.thread.generation).unwrap();
        endpoints.wait_core_mut().bind_thread(waiter).unwrap();
        let wait = match endpoints
            .wait_core_mut()
            .prepare_wait(
                waiter,
                &[WaitSpec {
                    source,
                    interests: START_PERMIT_READY_MASK,
                    observed_sequence,
                    user_key: 0xC3,
                }],
                Deadline::new(1_100, 9),
                Deadline::new(1_001, 9),
            )
            .unwrap()
        {
            WaitStart::Prepared(wait) => wait,
            WaitStart::Immediate(_) => panic!("the block permit is not ready before MM Ready"),
        };
        assert_eq!(
            endpoints
                .wait_core_mut()
                .commit_wait(wait, Deadline::new(1_001, 9))
                .unwrap(),
            WaitCommit::Waiting
        );
        assert_eq!(endpoints.wait_core_mut().registration_count(), 1);
        endpoints
            .wait_core_mut()
            .preflight_exact_waiting_registration(wait, source, START_PERMIT_READY_MASK)
            .unwrap();

        let mut commit_output = MaybeUninit::uninit();
        let mm_ready_outcome = boot
            .commit_production_mm_ready_with_gateway_outcome(
                &mut ledger,
                lifecycle.as_mut(),
                &mut resident,
                &mut memory_control,
                endpoints.wait_core_mut(),
                &mut FixtureBootResidentGateway::new(),
                mm_process,
                [0x73; 32],
                &mut commit_output,
            )
            .unwrap();
        assert_eq!(mm_ready_outcome, BootMaterializerCommitOutcome::Committed);
        let mm_ready = unsafe { commit_output.assume_init_ref() };
        assert_eq!(mm_ready.value().started_mask, 0b011);
        assert_eq!(mm_ready.value().ready_mask, 0b011);
        assert_eq!(mm_ready.wakes().as_slice(), &[wait]);

        let result = endpoints.wait_core_mut().take_result(wait).unwrap();
        assert_eq!(result.status, KernelStatus::Success);
        assert_eq!(result.spec_index, 0);
        assert_eq!(result.user_key, 0xC3);
        assert_ne!(result.readiness & START_PERMIT_READY_COMMIT_ELIGIBLE, 0);
        assert_eq!(result.readiness & START_PERMIT_READY_TERMINAL, 0);
        assert_eq!(
            endpoints.wait_core_mut().take_result(wait),
            Err(KernelStatus::StaleHandle)
        );

        assert_eq!(boot.handoff_phase(), BootMemoryHandoffPhase::Committed);
        assert_eq!(memory_control.phase(), MemoryControlPhase::Active);
        core::mem::forget(boot);
        core::mem::forget(resident);
    }

    #[test]
    fn production_post_mm_device_root_starts_after_mm_ready_without_driver_ready() {
        production_post_mm_device_root_start_case(false);
    }

    #[test]
    fn production_post_mm_device_start_wait_source_capacity_is_terminal_before_hs() {
        production_post_mm_device_root_start_case(true);
    }

    fn production_post_mm_device_root_start_case(exhaust_wait_sources: bool) {
        let FrozenProductionThreeRootBoot {
            mut ledger,
            mut boot,
            mut resident,
            mut fault,
            mut lifecycle,
            mut endpoint_arena,
            mut endpoint_waits,
            mut publication_permits,
            mut memory_control,
            mut objects,
        } = freeze_production_three_root_boot();
        let pm_process = boot.initial_handle_object(0, 0).unwrap();
        let mm_permit = boot.initial_handle_object(0, 1).unwrap();
        let driver_permit = boot.initial_handle_object(0, 2).unwrap();
        let mm_process = boot.initial_handle_object(1, 0).unwrap();
        let driver_process = boot.initial_handle_object(2, 0).unwrap();
        let driver_endpoint = boot.initial_handle_object(2, 1).unwrap();
        let driver_device = boot.initial_handle_object(2, 3).unwrap();
        assert_eq!(driver_permit.kind, HandleType::StartPermit);
        assert_eq!(driver_device.kind, HandleType::Device);
        assert_eq!(
            objects.devices().binding(driver_device),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            objects.resolve_wait_source(
                driver_device,
                DEVICE_CONTROL,
                DEVICE_READY_INTERRUPT_PENDING,
            ),
            Err(KernelStatus::StalePermit)
        );
        let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        let mut audit_invocations = InvocationArena::<4>::new();
        let (transport, calls) = FixtureBootDeviceGateway::new();
        let mut device_owner = DeviceGenerationOwnerSlot::vacant();
        device_owner
            .arm(
                ledger.generation().unwrap(),
                ledger.issue_device_gateway_operations().unwrap(),
                DeviceGatewaySession::new(transport),
                SharedDmaControlPage(Rc::new(RefCell::new([0u8; DMA_CONTROL_PAGE_BYTES]))),
            )
            .unwrap();

        assert_eq!(
            boot.start_production_post_mm_root(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut audit_invocations,
                objects.devices_mut(),
                &mut fault,
                &mut resident,
                &mut device_owner,
                pm_process,
                driver_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<3>(),
            )
            .unwrap_err()
            .error(),
            BootRootStartError::LedgerRejected(BootGenerationLedgerError::WrongPhase)
        );
        assert!(device_owner.is_armed());

        boot.start_production_pm(
            &mut ledger,
            lifecycle.as_mut(),
            &mut endpoints,
            &mut publication_permits,
            &mut memory_control,
            objects.devices_mut(),
            &mut fault,
            &mut resident,
            Deadline::new(1_001, 9),
        )
        .unwrap();
        let pm_ready = publish_production_boot_root_ready(
            &mut ledger,
            lifecycle.as_mut(),
            endpoints.wait_core_mut(),
            pm_process,
            [0xA6; 32],
        )
        .unwrap();
        assert_eq!(pm_ready.value().ready_mask, 0b001);
        let original_mm_plan = ledger
            .published_root_plan_for_permit(pm_process, mm_permit)
            .unwrap();
        let mm_fact = *boot
            .start_production_mm(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                objects.devices_mut(),
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<3>(),
            )
            .unwrap()
            .value();
        assert_eq!(
            boot.start_production_post_mm_root(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut audit_invocations,
                objects.devices_mut(),
                &mut fault,
                &mut resident,
                &mut device_owner,
                pm_process,
                driver_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<3>(),
            )
            .unwrap_err()
            .error(),
            BootRootStartError::LedgerRejected(BootGenerationLedgerError::DependencyNotReady)
        );
        assert!(device_owner.is_armed());

        let mut commit_output = MaybeUninit::uninit();
        let mm_ready_outcome = boot
            .commit_production_mm_ready_with_gateway_outcome(
                &mut ledger,
                lifecycle.as_mut(),
                &mut resident,
                &mut memory_control,
                endpoints.wait_core_mut(),
                &mut FixtureBootResidentGateway::new(),
                mm_process,
                [0x73; 32],
                &mut commit_output,
            )
            .unwrap();
        assert_eq!(mm_ready_outcome, BootMaterializerCommitOutcome::Committed);
        let mm_ready = unsafe { commit_output.assume_init_ref() };
        assert_eq!(mm_ready.value().ready_mask, 0b011);
        assert!(mm_ready.wakes().as_slice().is_empty());
        assert_eq!(boot.initial_handle_object(2, 0), None);
        assert_eq!(
            lifecycle.start_fact(mm_process).unwrap().process,
            mm_process
        );
        assert_eq!(mm_fact.process, mm_process);

        if exhaust_wait_sources {
            let original_root_plan = ledger
                .published_root_plan_for_permit(pm_process, driver_permit)
                .unwrap();
            let mut occupied_wait_sources = std::vec::Vec::new();
            while let Ok(source) = endpoints.wait_core_mut().create_source() {
                occupied_wait_sources.push(source);
            }
            assert!(!occupied_wait_sources.is_empty());
            assert_eq!(calls.get(), 0);

            let failure = boot
                .start_production_post_mm_root(
                    &mut ledger,
                    lifecycle.as_mut(),
                    &mut endpoints,
                    &mut publication_permits,
                    &mut audit_invocations,
                    objects.devices_mut(),
                    &mut fault,
                    &mut resident,
                    &mut device_owner,
                    pm_process,
                    driver_permit,
                    Deadline::new(1_001, 9),
                    &mut new_boot_start_scratch::<3>(),
                )
                .unwrap_err();
            assert_eq!(
                failure.error(),
                BootRootStartError::AuthorityRejected(KernelStatus::ResourceExhausted)
            );
            assert_eq!(calls.get(), 0);
            assert_eq!(ledger.phase(), BootGenerationPhase::Unhealthy);
            assert_eq!(
                ledger.health().unwrap().unhealthy,
                Some(
                    crate::boot_generation_ledger::BootGenerationFirstFailure::Root {
                        root_index: 2,
                        reason: BootGenerationUnhealthyReason::RootStartFailed
                    }
                )
            );
            let termination = lifecycle.termination_fact(driver_process).unwrap();
            assert_eq!(termination.cause, TerminationCause::StartFailed);
            assert_eq!(
                ledger.root_termination_fact(driver_process),
                Ok(Some(termination))
            );
            assert_eq!(
                objects.devices().current_revocation(driver_device),
                Err(KernelStatus::StaleHandle)
            );
            assert!(device_owner.is_armed());
            let original_error = failure.error();
            assert_eq!(
                crate::production_runtime::formal_post_mm_terminal_start_failure_status(
                    &ledger,
                    original_root_plan,
                    termination,
                    original_error,
                ),
                Ok(KernelStatus::ResourceExhausted)
            );
            let first_cause = ledger.health().unwrap().unhealthy;
            let rollback = ledger
                .retained_terminal_root_fault_rollback(original_root_plan)
                .unwrap();

            let mut drifted = termination;
            drifted.status = KernelStatus::WrongState as u64;
            assert_eq!(
                crate::production_runtime::formal_post_mm_terminal_start_failure_status(
                    &ledger,
                    original_root_plan,
                    drifted,
                    original_error,
                ),
                Err(KernelStatus::StalePermit)
            );
            let mut drifted = termination;
            drifted.address_space = None;
            assert_eq!(
                crate::production_runtime::formal_post_mm_terminal_start_failure_status(
                    &ledger,
                    original_root_plan,
                    drifted,
                    original_error,
                ),
                Err(KernelStatus::StalePermit)
            );
            let mut drifted = termination;
            drifted.context = None;
            assert_eq!(
                crate::production_runtime::formal_post_mm_terminal_start_failure_status(
                    &ledger,
                    original_root_plan,
                    drifted,
                    original_error,
                ),
                Err(KernelStatus::StalePermit)
            );
            let mut drifted = termination;
            drifted.actor = TerminationActor::ProcessSelf;
            assert_eq!(
                crate::production_runtime::formal_post_mm_terminal_start_failure_status(
                    &ledger,
                    original_root_plan,
                    drifted,
                    original_error,
                ),
                Err(KernelStatus::StalePermit)
            );
            for (plan, error) in [
                (original_mm_plan, original_error),
                (
                    original_root_plan,
                    BootRootStartError::AuthorityRejected(KernelStatus::Success),
                ),
                (
                    original_root_plan,
                    BootRootStartError::DeviceReconciliationRequired,
                ),
                (
                    original_root_plan,
                    BootRootStartError::AuthorityRejected(KernelStatus::WrongState),
                ),
            ] {
                assert_eq!(
                    crate::production_runtime::formal_post_mm_terminal_start_failure_status(
                        &ledger,
                        plan,
                        termination,
                        error,
                    ),
                    Err(KernelStatus::StalePermit)
                );
            }
            assert_eq!(ledger.health().unwrap().unhealthy, first_cause);
            assert_eq!(lifecycle.termination_fact(driver_process), Ok(termination));
            assert_eq!(
                ledger.root_termination_fact(driver_process),
                Ok(Some(termination))
            );
            assert_eq!(
                ledger.retained_terminal_root_fault_rollback(original_root_plan),
                Ok(rollback)
            );
            for source in occupied_wait_sources {
                endpoints.wait_core_mut().destroy_source(source).unwrap();
            }
            core::mem::forget(boot);
            core::mem::forget(resident);
            return;
        }

        let started = boot
            .start_production_post_mm_root(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut audit_invocations,
                objects.devices_mut(),
                &mut fault,
                &mut resident,
                &mut device_owner,
                pm_process,
                driver_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<3>(),
            )
            .expect("MM Ready must admit the post-MM Device root");
        assert!(device_owner.is_bound());
        assert!(started.wakes().as_slice().is_empty());
        assert_eq!(started.value().process, driver_process);
        assert_eq!(ledger.health().unwrap().started_mask, 0b111);
        assert_eq!(ledger.health().unwrap().ready_mask, 0b011);
        assert_eq!(boot.handoff_phase(), BootMemoryHandoffPhase::Committed);
        assert_eq!(memory_control.phase(), MemoryControlPhase::Active);
        assert!(endpoints.publication(driver_endpoint).is_ok());
        assert_eq!(
            objects.devices().boot_publication_pending(driver_device),
            Ok(false)
        );
        assert!(objects.devices().binding(driver_device).is_ok());
        assert_eq!(objects.devices().reference_count(driver_device), Ok(1));
        assert_eq!(
            objects.resolve_wait_source(
                driver_device,
                DEVICE_MAP_MMIO,
                DEVICE_READY_INTERRUPT_PENDING,
            ),
            Err(KernelStatus::OperationDenied)
        );
        let interrupt_source = objects
            .resolve_wait_source(
                driver_device,
                DEVICE_CONTROL,
                DEVICE_READY_INTERRUPT_PENDING,
            )
            .expect("Live Device must publish its interrupt WaitSource");
        let device_handle = RawHandle::new(3, 1, HandleType::Device).unwrap();
        let granted = *lifecycle
            .handles(driver_process)
            .unwrap()
            .resolve(device_handle, HandleType::Device, DEVICE_CONTROL)
            .unwrap();
        assert_eq!(granted.object, driver_device);
        assert_eq!(
            objects.resolve_wait_source(
                granted.object,
                granted.grant.bounds.rights,
                DEVICE_READY_INTERRUPT_PENDING,
            ),
            Ok(interrupt_source)
        );
        assert_eq!(
            lifecycle.start_fact(driver_process).unwrap(),
            *started.value()
        );
        assert_eq!(
            boot.start_production_post_mm_root(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut audit_invocations,
                objects.devices_mut(),
                &mut fault,
                &mut resident,
                &mut device_owner,
                pm_process,
                driver_permit,
                Deadline::new(1_002, 9),
                &mut new_boot_start_scratch::<3>(),
            )
            .unwrap_err()
            .error(),
            BootRootStartError::LedgerRejected(BootGenerationLedgerError::RootAlreadyStarted)
        );
        assert!(device_owner.is_bound());
        let (second_transport, _) = FixtureBootDeviceGateway::new();
        assert_eq!(
            device_owner
                .arm(
                    ledger.generation().unwrap(),
                    DeviceGatewayOperationAuthority::from_floor_for_test(1).unwrap(),
                    DeviceGatewaySession::new(second_transport),
                    SharedDmaControlPage(Rc::new(RefCell::new([0u8; DMA_CONTROL_PAGE_BYTES]))),
                )
                .err(),
            Some(KernelStatus::AlreadyCompleted)
        );
        assert_eq!(ledger.health().unwrap().ready_mask, 0b011);
        core::mem::forget(boot);
        core::mem::forget(resident);
    }

    #[test]
    fn frozen_generation_arms_the_exact_production_device_owner_once() {
        let FrozenProductionThreeRootBoot {
            mut ledger,
            boot,
            resident,
            ..
        } = freeze_production_three_root_boot();
        let generation = ledger.generation().unwrap();
        let mut owner = DeviceGenerationOwnerSlot::vacant();

        arm_production_device_generation(&mut ledger, &mut owner).unwrap();
        assert!(owner.is_armed());
        assert_eq!(
            arm_production_device_generation(&mut ledger, &mut owner),
            Err(KernelStatus::AlreadyCompleted)
        );
        assert_eq!(
            ledger.issue_device_gateway_operations().err(),
            Some(BootGenerationLedgerError::WrongPhase)
        );
        assert_eq!(ledger.generation(), Some(generation));
        core::mem::forget(boot);
        core::mem::forget(resident);
    }

    #[test]
    fn production_driver_interrupt_claim_publishes_and_acks_without_ready() {
        let FrozenProductionThreeRootBoot {
            mut ledger,
            mut boot,
            mut resident,
            mut fault,
            mut lifecycle,
            mut endpoint_arena,
            mut endpoint_waits,
            mut publication_permits,
            mut memory_control,
            mut objects,
        } = freeze_production_three_root_boot();
        let pm_process = boot.initial_handle_object(0, 0).unwrap();
        let mm_permit = boot.initial_handle_object(0, 1).unwrap();
        let driver_permit = boot.initial_handle_object(0, 2).unwrap();
        let mm_process = boot.initial_handle_object(1, 0).unwrap();
        let driver_process = boot.initial_handle_object(2, 0).unwrap();
        let driver_device = boot.initial_handle_object(2, 3).unwrap();
        let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        let mut audit_invocations = InvocationArena::<4>::new();
        let (transport, _calls) = FixtureBootDeviceGateway::with_interrupt();
        let mut device_owner = DeviceGenerationOwnerSlot::vacant();
        device_owner
            .arm(
                ledger.generation().unwrap(),
                ledger.issue_device_gateway_operations().unwrap(),
                DeviceGatewaySession::new(transport),
                SharedDmaControlPage(Rc::new(RefCell::new([0u8; DMA_CONTROL_PAGE_BYTES]))),
            )
            .unwrap();
        let _ = boot
            .start_production_pm(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                objects.devices_mut(),
                &mut fault,
                &mut resident,
                Deadline::new(1_001, 9),
            )
            .unwrap();
        let _ = publish_production_boot_root_ready(
            &mut ledger,
            lifecycle.as_mut(),
            endpoints.wait_core_mut(),
            pm_process,
            [0xA6; 32],
        )
        .unwrap();
        let _ = boot
            .start_production_mm(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                objects.devices_mut(),
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<3>(),
            )
            .unwrap();
        let _ = boot
            .commit_production_mm_ready_with_gateway_outcome(
                &mut ledger,
                lifecycle.as_mut(),
                &mut resident,
                &mut memory_control,
                endpoints.wait_core_mut(),
                &mut FixtureBootResidentGateway::new(),
                mm_process,
                [0x73; 32],
                &mut MaybeUninit::uninit(),
            )
            .unwrap();
        let _ = boot
            .start_production_post_mm_root(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut audit_invocations,
                objects.devices_mut(),
                &mut fault,
                &mut resident,
                &mut device_owner,
                pm_process,
                driver_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<3>(),
            )
            .unwrap();
        let source = objects
            .resolve_wait_source(
                driver_device,
                DEVICE_CONTROL,
                DEVICE_READY_INTERRUPT_PENDING,
            )
            .unwrap();
        assert_eq!(
            endpoints.wait_core_mut().source_snapshot(source),
            Ok((0, 0))
        );

        let mut owner = device_owner
            .get_mut()
            .expect("Live Device StartCommit must install the unique generation owner");
        let device_handle = RawHandle::new(3, 1, HandleType::Device).unwrap();
        let ack_before = acknowledge_production_device_interrupt(
            &mut owner,
            &*lifecycle,
            &mut objects,
            endpoints.wait_core_mut(),
            driver_process,
            lifecycle.handles(driver_process).unwrap(),
            CapInvokeRequest {
                target: device_handle,
                control: CapInvokeControl::new(
                    DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT,
                    InvokeMode::Blocking,
                    1,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [1, 0],
                descriptor: RawHandle::INVALID,
            },
        );
        assert_eq!(ack_before.words[0], KernelStatus::StalePermit as u64);

        let delivery = publish_production_device_interrupt(
            &mut owner,
            objects.devices_mut(),
            endpoints.wait_core_mut(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(delivery.device, driver_device);
        assert_eq!(delivery.source, source);
        assert!(!delivery.already_published);
        assert_eq!(
            endpoints.wait_core_mut().source_snapshot(source),
            Ok((1, DEVICE_READY_INTERRUPT_PENDING))
        );
        let replay = publish_production_device_interrupt(
            &mut owner,
            objects.devices_mut(),
            endpoints.wait_core_mut(),
        )
        .unwrap()
        .unwrap();
        assert!(replay.already_published);
        assert_eq!(
            endpoints.wait_core_mut().source_snapshot(source),
            Ok((1, DEVICE_READY_INTERRUPT_PENDING))
        );

        let acked = acknowledge_production_device_interrupt(
            &mut owner,
            &*lifecycle,
            &mut objects,
            endpoints.wait_core_mut(),
            driver_process,
            lifecycle.handles(driver_process).unwrap(),
            CapInvokeRequest {
                target: device_handle,
                control: CapInvokeControl::new(
                    DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT,
                    InvokeMode::Blocking,
                    1,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [1, 0],
                descriptor: RawHandle::INVALID,
            },
        );
        assert_eq!(acked.words[0], KernelStatus::Success as u64);
        assert_eq!(acked.words[1], 1);
        assert_eq!(acked.words[2], 0);
        assert_eq!(acked.words[3], 0);
        assert_eq!(
            endpoints.wait_core_mut().source_snapshot(source),
            Ok((1, 0))
        );
        assert_eq!(ledger.health().unwrap().ready_mask, 0b011);
        core::mem::forget(boot);
        core::mem::forget(resident);
    }

    #[test]
    fn production_driver_stop_releases_wait_source_without_ready() {
        let FrozenProductionThreeRootBoot {
            mut ledger,
            mut boot,
            mut resident,
            mut fault,
            mut lifecycle,
            mut endpoint_arena,
            mut endpoint_waits,
            mut publication_permits,
            mut memory_control,
            mut objects,
        } = freeze_production_three_root_boot();
        let pm_process = boot.initial_handle_object(0, 0).unwrap();
        let mm_permit = boot.initial_handle_object(0, 1).unwrap();
        let driver_permit = boot.initial_handle_object(0, 2).unwrap();
        let mm_process = boot.initial_handle_object(1, 0).unwrap();
        let driver_process = boot.initial_handle_object(2, 0).unwrap();
        let driver_device = boot.initial_handle_object(2, 3).unwrap();
        let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        let mut audit_invocations = InvocationArena::<4>::new();
        let (transport, _calls) = FixtureBootDeviceGateway::new();
        let mut device_owner = DeviceGenerationOwnerSlot::vacant();
        device_owner
            .arm(
                ledger.generation().unwrap(),
                ledger.issue_device_gateway_operations().unwrap(),
                DeviceGatewaySession::new(transport),
                SharedDmaControlPage(Rc::new(RefCell::new([0u8; DMA_CONTROL_PAGE_BYTES]))),
            )
            .unwrap();
        let _ = boot
            .start_production_pm(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                objects.devices_mut(),
                &mut fault,
                &mut resident,
                Deadline::new(1_001, 9),
            )
            .unwrap();
        let _ = publish_production_boot_root_ready(
            &mut ledger,
            lifecycle.as_mut(),
            endpoints.wait_core_mut(),
            pm_process,
            [0xA6; 32],
        )
        .unwrap();
        let _ = boot
            .start_production_mm(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                objects.devices_mut(),
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<3>(),
            )
            .unwrap();
        let _ = boot
            .commit_production_mm_ready_with_gateway_outcome(
                &mut ledger,
                lifecycle.as_mut(),
                &mut resident,
                &mut memory_control,
                endpoints.wait_core_mut(),
                &mut FixtureBootResidentGateway::new(),
                mm_process,
                [0x73; 32],
                &mut MaybeUninit::uninit(),
            )
            .unwrap();
        let _ = boot
            .start_production_post_mm_root(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut audit_invocations,
                objects.devices_mut(),
                &mut fault,
                &mut resident,
                &mut device_owner,
                pm_process,
                driver_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<3>(),
            )
            .unwrap();
        let source = objects
            .resolve_wait_source(
                driver_device,
                DEVICE_CONTROL,
                DEVICE_READY_INTERRUPT_PENDING,
            )
            .unwrap();
        let mut owner = device_owner
            .get_mut()
            .expect("Live Device StartCommit must install the unique generation owner");
        let exit = ExitOperationId::new(70).unwrap();
        assert_eq!(
            finish_production_device_lifecycle_revoke(
                &mut owner,
                objects.devices_mut(),
                endpoints.wait_core_mut(),
                driver_device,
                driver_process,
                exit,
            ),
            Err(KernelStatus::StalePermit)
        );

        let (_, wakes) = begin_production_device_lifecycle_revoke(
            &mut owner,
            objects.devices_mut(),
            endpoints.wait_core_mut(),
            driver_device,
            driver_process,
            exit,
        )
        .unwrap();
        assert!(wakes.as_slice().is_empty());
        assert_eq!(
            endpoints.wait_core_mut().source_snapshot(source),
            Ok((u64::MAX, DEVICE_READY_TERMINAL))
        );
        assert_eq!(
            objects.resolve_wait_source(
                driver_device,
                DEVICE_CONTROL,
                DEVICE_READY_INTERRUPT_PENDING,
            ),
            Err(KernelStatus::ProviderDead)
        );
        let device_handle = RawHandle::new(3, 1, HandleType::Device).unwrap();
        let acked = acknowledge_production_device_interrupt(
            &mut owner,
            &*lifecycle,
            &mut objects,
            endpoints.wait_core_mut(),
            driver_process,
            lifecycle.handles(driver_process).unwrap(),
            CapInvokeRequest {
                target: device_handle,
                control: CapInvokeControl::new(
                    DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT,
                    InvokeMode::Blocking,
                    1,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [1, 0],
                descriptor: RawHandle::INVALID,
            },
        );
        assert_eq!(acked.words[0], KernelStatus::ProviderDead as u64);

        finish_production_device_lifecycle_revoke(
            &mut owner,
            objects.devices_mut(),
            endpoints.wait_core_mut(),
            driver_device,
            driver_process,
            exit,
        )
        .unwrap();
        assert_eq!(
            endpoints.wait_core_mut().source_snapshot(source),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            objects.resolve_wait_source(
                driver_device,
                DEVICE_CONTROL,
                DEVICE_READY_INTERRUPT_PENDING,
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(
            objects
                .devices_mut()
                .finish_driver_revoke(driver_process, exit)
                .unwrap()
                .device_count(),
            1
        );
        assert_eq!(ledger.health().unwrap().ready_mask, 0b011);
        core::mem::forget(boot);
        core::mem::forget(resident);
    }

    struct SharedDmaControlPage(Rc<RefCell<[u8; DMA_CONTROL_PAGE_BYTES]>>);

    impl DmaControlPageAccess for SharedDmaControlPage {
        fn write_page(&mut self, page: &[u8; DMA_CONTROL_PAGE_BYTES]) -> Result<(), KernelStatus> {
            *self.0.borrow_mut() = *page;
            Ok(())
        }

        fn read_page(
            &mut self,
            page: &mut [u8; DMA_CONTROL_PAGE_BYTES],
        ) -> Result<(), KernelStatus> {
            *page = *self.0.borrow();
            Ok(())
        }

        fn scrub_page(&mut self) -> Result<(), KernelStatus> {
            self.0.borrow_mut().fill(0);
            Ok(())
        }
    }

    struct LayoutCallers {
        driver: SealedCaller,
        mm: SealedCaller,
    }

    impl CallerIdentityAccess for LayoutCallers {
        fn sealed_caller(&self, process: ObjectRef) -> Result<SealedCaller, KernelStatus> {
            [self.driver, self.mm]
                .into_iter()
                .find(|identity| identity.process == process)
                .ok_or(KernelStatus::InvalidHandle)
        }
    }

    #[test]
    fn production_bulk_window_publish_is_atomic_and_exactly_replayable() {
        let FrozenProductionThreeRootBoot {
            mut ledger,
            mut boot,
            mut resident,
            mut fault,
            mut lifecycle,
            mut endpoint_arena,
            mut endpoint_waits,
            mut publication_permits,
            mut memory_control,
            mut objects,
        } = freeze_production_three_root_bulk_boot();
        let generation = ledger.generation().unwrap();
        let pm_process = boot.initial_handle_object(0, 0).unwrap();
        let mm_permit = boot.initial_handle_object(0, 1).unwrap();
        let owner_permit = boot.initial_handle_object(0, 2).unwrap();
        let mm_process = boot.initial_handle_object(1, 0).unwrap();
        let owner_process = boot.initial_handle_object(2, 0).unwrap();
        let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        let mut audit_invocations = InvocationArena::<4>::new();
        let (transport, _calls) = FixtureBootDeviceGateway::new();
        let mut device_owner = DeviceGenerationOwnerSlot::vacant();
        device_owner
            .arm(
                generation,
                ledger.issue_device_gateway_operations().unwrap(),
                DeviceGatewaySession::new(transport),
                SharedDmaControlPage(Rc::new(RefCell::new([0u8; DMA_CONTROL_PAGE_BYTES]))),
            )
            .unwrap();

        boot.start_production_pm(
            &mut ledger,
            lifecycle.as_mut(),
            &mut endpoints,
            &mut publication_permits,
            &mut memory_control,
            objects.devices_mut(),
            &mut fault,
            &mut resident,
            Deadline::new(1_001, 9),
        )
        .unwrap();
        let _ = publish_production_boot_root_ready(
            &mut ledger,
            lifecycle.as_mut(),
            endpoints.wait_core_mut(),
            pm_process,
            [0xA6; 32],
        )
        .unwrap();
        let _ = boot
            .start_production_mm(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                objects.devices_mut(),
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<3>(),
            )
            .unwrap();
        let _ = boot
            .commit_production_mm_ready_with_gateway_outcome(
                &mut ledger,
                lifecycle.as_mut(),
                &mut resident,
                &mut memory_control,
                endpoints.wait_core_mut(),
                &mut FixtureBootResidentGateway::new(),
                mm_process,
                [0x73; 32],
                &mut MaybeUninit::uninit(),
            )
            .unwrap();
        let _ = boot
            .start_production_post_mm_root(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut audit_invocations,
                objects.devices_mut(),
                &mut fault,
                &mut resident,
                &mut device_owner,
                pm_process,
                owner_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<3>(),
            )
            .unwrap();

        let mm_start = lifecycle.start_fact(mm_process).unwrap();
        let owner_start = lifecycle.start_fact(owner_process).unwrap();
        let memory_control_handle = RawHandle::new(3, 1, HandleType::MemoryControl).unwrap();
        let reservation = VirtualLayoutReservationId::new(0, 1).unwrap();
        let provider_gva = 0x0000_6000_0000;
        let request = MemoryControlPublishBulkBufferWindowRequest::new(
            MemoryControlAddressSpaceIdentity::new(
                owner_start.address_space.slot,
                owner_start.address_space.generation,
            )
            .unwrap(),
            MemoryControlProcessIdentity::new(owner_process.slot, owner_process.generation)
                .unwrap(),
            1,
            BulkBufferProfileKey::new(17).unwrap(),
            reservation,
            provider_gva,
        )
        .unwrap();
        let encode = |request: MemoryControlPublishBulkBufferWindowRequest| {
            let mut bytes = [0u8; 48];
            for (encoded, word) in bytes.chunks_exact_mut(8).zip(request.to_words()) {
                encoded.copy_from_slice(&word.to_le_bytes());
            }
            bytes
        };
        let descriptor_object = objects.mint_buffer(&encode(request)).unwrap();
        let descriptor_revocation = objects.current_revocation(descriptor_object).unwrap();
        let descriptor = lifecycle
            .live_handles(mm_process)
            .unwrap()
            .issue(
                descriptor_object,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(1_100, 9), 0, 0),
                    descriptor_revocation,
                ),
            )
            .unwrap();
        let invoke = |descriptor| CapInvokeRequest {
            target: memory_control_handle,
            control: CapInvokeControl::new(
                MEMORY_CONTROL_OPERATION_PUBLISH_BULK_BUFFER_WINDOW,
                InvokeMode::Blocking,
                0,
                0,
            )
            .unwrap(),
            deadline: AbsoluteDeadline::new(1_100, 9),
            inline_words: [0, 0],
            descriptor,
        };

        let mut capacity_handles = [RawHandle::INVALID; 2];
        for (index, handle) in capacity_handles.iter_mut().enumerate() {
            let object = objects.mint_buffer(&[index as u8]).unwrap();
            let revocation = objects.current_revocation(object).unwrap();
            *handle = lifecycle
                .live_handles(mm_process)
                .unwrap()
                .issue(
                    object,
                    GrantCeiling::new(
                        GrantBounds::new(BUFFER_READ, Deadline::new(1_100, 9), 0, 0),
                        revocation,
                    ),
                )
                .unwrap();
        }
        assert_eq!(lifecycle.handles(mm_process).unwrap().available(), 0);
        let capacity_rejected = memory_control.publish_bulk_buffer_window(
            &ledger,
            lifecycle.as_mut(),
            mm_start,
            &mut endpoints,
            &mut objects,
            resident.authority_mut().unwrap(),
            &mut fault,
            invoke(descriptor),
            Deadline::new(1_050, 9),
        );
        assert_eq!(
            capacity_rejected.words[0],
            KernelStatus::HandleTableFull as u64
        );
        assert!(objects
            .bulk_buffer_for_request(generation, owner_process, 1)
            .unwrap()
            .is_none());
        for handle in capacity_handles {
            lifecycle
                .live_handles(mm_process)
                .unwrap()
                .close(handle, &mut objects)
                .unwrap();
        }

        let invalid_request = MemoryControlPublishBulkBufferWindowRequest::new(
            request.owner_address_space(),
            request.owner_process(),
            request.request_id(),
            request.profile_key(),
            {
                #[cfg(feature = "c4-memory-import")]
                { request.provider_reservation().unwrap() }
                #[cfg(not(feature = "c4-memory-import"))]
                { request.provider_reservation() }
            },
            crate::vm::PAGE_SIZE,
        )
        .unwrap();
        let invalid_object = objects.mint_buffer(&encode(invalid_request)).unwrap();
        let invalid_revocation = objects.current_revocation(invalid_object).unwrap();
        let invalid_descriptor = lifecycle
            .live_handles(mm_process)
            .unwrap()
            .issue(
                invalid_object,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(1_100, 9), 0, 0),
                    invalid_revocation,
                ),
            )
            .unwrap();
        let invalid = memory_control.publish_bulk_buffer_window(
            &ledger,
            lifecycle.as_mut(),
            mm_start,
            &mut endpoints,
            &mut objects,
            resident.authority_mut().unwrap(),
            &mut fault,
            invoke(invalid_descriptor),
            Deadline::new(1_050, 9),
        );
        assert_eq!(invalid.words[0], KernelStatus::OperationDenied as u64);
        assert!(objects
            .bulk_buffer_for_request(generation, owner_process, 1)
            .unwrap()
            .is_none());
        lifecycle
            .live_handles(mm_process)
            .unwrap()
            .close(invalid_descriptor, &mut objects)
            .unwrap();

        let provider_space = lifecycle.start_fact(pm_process).unwrap().address_space;
        let provider_mapping_id = crate::lifecycle::MappingId::from_runtime_layout(reservation);
        assert_eq!(
            fault.published_view_observation(provider_space, provider_mapping_id),
            Err(KernelStatus::InvalidHandle)
        );
        let mut missing_views = TestFaultAuthority::<3, 3>::unarmed();
        let missing = memory_control.publish_bulk_buffer_window(
            &ledger,
            lifecycle.as_mut(),
            mm_start,
            &mut endpoints,
            &mut objects,
            resident.authority_mut().unwrap(),
            &mut missing_views,
            invoke(descriptor),
            Deadline::new(1_050, 9),
        );
        assert_eq!(missing.words[0], KernelStatus::StaleHandle as u64);
        assert!(objects
            .bulk_buffer_for_request(generation, owner_process, 1)
            .unwrap()
            .is_none());

        let published = memory_control.publish_bulk_buffer_window(
            &ledger,
            lifecycle.as_mut(),
            mm_start,
            &mut endpoints,
            &mut objects,
            resident.authority_mut().unwrap(),
            &mut fault,
            invoke(descriptor),
            Deadline::new(1_050, 9),
        );
        assert_eq!(published.words[0], KernelStatus::Success as u64);
        assert_eq!(published.words[3], 2 * crate::vm::PAGE_SIZE);
        let provider_buffer_handle = RawHandle::from_raw_unchecked(published.words[1]);
        let provider_buffer_capability = *lifecycle
            .handles(mm_process)
            .unwrap()
            .resolve(
                provider_buffer_handle,
                HandleType::Buffer,
                BUFFER_READ_WRITE,
            )
            .unwrap();
        assert_eq!(
            provider_buffer_capability.grant.bounds.deadline,
            Deadline::new(1_150, 9)
        );
        assert_eq!(
            provider_buffer_capability
                .grant
                .bounds
                .operation_budget_ceiling,
            8
        );
        assert_eq!(provider_buffer_capability.grant.bounds.delegation_depth, 1);
        let (buffer, binding) = objects
            .bulk_buffer_for_request(generation, owner_process, 1)
            .unwrap()
            .unwrap();
        assert_eq!(buffer, provider_buffer_capability.object);
        assert_eq!(binding.owner_mapping().base, published.words[2]);
        assert_eq!(binding.provider_mapping().base, provider_gva);
        assert_eq!(binding.provider_reservation(), reservation);
        let projection = lifecycle
            .bulk_layout_reservation(buffer, reservation)
            .unwrap();
        assert_eq!(projection.owner_mapping().base, published.words[2]);
        assert_eq!(projection.provider_mapping().base, provider_gva);
        let provider_view = fault
            .published_view_observation(provider_space, provider_mapping_id)
            .unwrap();
        assert!(provider_view.matches_record(binding.provider_mapping()));
        assert_eq!(provider_view.state, crate::fault::MappingViewState::Active);
        assert!(
            matches!(
                fault.preflight_dynamic_view_install(
                    provider_space,
                    pm_process,
                    binding.provider_mapping(),
                    crate::fault::MappingViewState::Active,
                ),
                Err(KernelStatus::OperationDenied)
            ),
            "BootWired roots still reject ordinary dynamic view installation"
        );
        let mut non_latent = binding.provider_mapping();
        non_latent.population = crate::lifecycle::MappingPopulation::FullyMapped;
        assert!(matches!(
            fault.preflight_custody_latent_view_install(provider_space, pm_process, non_latent),
            Err(KernelStatus::InvalidDescriptor)
        ));

        let replay_filler_object = objects.mint_buffer(&[0x5a]).unwrap();
        let replay_filler_revocation = objects.current_revocation(replay_filler_object).unwrap();
        let replay_filler = lifecycle
            .live_handles(mm_process)
            .unwrap()
            .issue(
                replay_filler_object,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(1_100, 9), 0, 0),
                    replay_filler_revocation,
                ),
            )
            .unwrap();
        assert_eq!(lifecycle.handles(mm_process).unwrap().available(), 0);
        let occupied_before_replay = lifecycle.handles(mm_process).unwrap().occupied();
        let replayed = memory_control.publish_bulk_buffer_window(
            &ledger,
            lifecycle.as_mut(),
            mm_start,
            &mut endpoints,
            &mut objects,
            resident.authority_mut().unwrap(),
            &mut fault,
            invoke(descriptor),
            Deadline::new(1_060, 9),
        );
        assert_eq!(replayed.words, published.words);
        assert_eq!(
            fault.published_view_observation(provider_space, provider_mapping_id),
            Ok(provider_view)
        );
        assert_eq!(
            lifecycle.handles(mm_process).unwrap().occupied(),
            occupied_before_replay
        );
        lifecycle
            .live_handles(mm_process)
            .unwrap()
            .close(replay_filler, &mut objects)
            .unwrap();
        lifecycle
            .live_handles(mm_process)
            .unwrap()
            .close(descriptor, &mut objects)
            .unwrap();

        let drifted_request = MemoryControlPublishBulkBufferWindowRequest::new(
            request.owner_address_space(),
            request.owner_process(),
            request.request_id(),
            request.profile_key(),
            VirtualLayoutReservationId::new(1, 1).unwrap(),
            request.provider_gva(),
        )
        .unwrap();
        let drifted_object = objects.mint_buffer(&encode(drifted_request)).unwrap();
        let drifted_revocation = objects.current_revocation(drifted_object).unwrap();
        let drifted_descriptor = lifecycle
            .live_handles(mm_process)
            .unwrap()
            .issue(
                drifted_object,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(1_100, 9), 0, 0),
                    drifted_revocation,
                ),
            )
            .unwrap();
        let drifted = memory_control.publish_bulk_buffer_window(
            &ledger,
            lifecycle.as_mut(),
            mm_start,
            &mut endpoints,
            &mut objects,
            resident.authority_mut().unwrap(),
            &mut fault,
            invoke(drifted_descriptor),
            Deadline::new(1_060, 9),
        );
        assert_eq!(drifted.words[0], KernelStatus::StalePermit as u64);
        assert_eq!(
            objects
                .bulk_buffer_for_request(generation, owner_process, 1)
                .unwrap()
                .unwrap(),
            (buffer, binding)
        );
        lifecycle
            .live_handles(mm_process)
            .unwrap()
            .close(drifted_descriptor, &mut objects)
            .unwrap();

        // A distinct, otherwise placeable reservation cannot mint a second Buffer from the
        // same sealed profile, even with spare Buffer and source-handle capacity.
        let second_reservation = VirtualLayoutReservationId::new(1, 1).unwrap();
        let second_request = MemoryControlPublishBulkBufferWindowRequest::new(
            request.owner_address_space(),
            request.owner_process(),
            2,
            request.profile_key(),
            second_reservation,
            provider_gva + 2 * crate::vm::PAGE_SIZE,
        )
        .unwrap();
        let second_object = objects.mint_buffer(&encode(second_request)).unwrap();
        let second_revocation = objects.current_revocation(second_object).unwrap();
        let second_descriptor = lifecycle
            .live_handles(mm_process)
            .unwrap()
            .issue(
                second_object,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(1_100, 9), 0, 0),
                    second_revocation,
                ),
            )
            .unwrap();
        assert!(objects.buffer_available() > 0);
        assert!(lifecycle.handles(mm_process).unwrap().available() > 0);
        let occupied_before_second = lifecycle.handles(mm_process).unwrap().occupied();
        let second = memory_control.publish_bulk_buffer_window(
            &ledger,
            lifecycle.as_mut(),
            mm_start,
            &mut endpoints,
            &mut objects,
            resident.authority_mut().unwrap(),
            &mut fault,
            invoke(second_descriptor),
            Deadline::new(1_065, 9),
        );
        assert_eq!(second.words[0], KernelStatus::StalePermit as u64);
        assert_eq!(
            lifecycle.handles(mm_process).unwrap().occupied(),
            occupied_before_second
        );
        assert!(objects
            .bulk_buffer_for_request(generation, owner_process, 2)
            .unwrap()
            .is_none());
        assert_eq!(
            fault.published_view_observation(
                provider_space,
                crate::lifecycle::MappingId::from_runtime_layout(second_reservation),
            ),
            Err(KernelStatus::InvalidHandle)
        );
        assert_eq!(
            objects
                .bulk_buffer_for_request(generation, owner_process, 1)
                .unwrap()
                .unwrap(),
            (buffer, binding)
        );

        objects.revoke_caller_owned_bulk(buffer, binding).unwrap();
        let second_after_terminal = memory_control.publish_bulk_buffer_window(
            &ledger,
            lifecycle.as_mut(),
            mm_start,
            &mut endpoints,
            &mut objects,
            resident.authority_mut().unwrap(),
            &mut fault,
            invoke(second_descriptor),
            Deadline::new(1_068, 9),
        );
        assert_eq!(
            second_after_terminal.words[0],
            KernelStatus::StalePermit as u64
        );

        // Both the source descriptor and the original Buffer can be closed; neither closure
        // erases the generation-local profile consumption fact.
        lifecycle
            .live_handles(mm_process)
            .unwrap()
            .close(provider_buffer_handle, &mut objects)
            .unwrap();
        assert!(objects
            .bulk_buffer_for_request(generation, owner_process, 1)
            .unwrap()
            .is_none());
        let original_object = objects.mint_buffer(&encode(request)).unwrap();
        let original_revocation = objects.current_revocation(original_object).unwrap();
        let original_descriptor = lifecycle
            .live_handles(mm_process)
            .unwrap()
            .issue(
                original_object,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(1_100, 9), 0, 0),
                    original_revocation,
                ),
            )
            .unwrap();
        let retry_after_close = memory_control.publish_bulk_buffer_window(
            &ledger,
            lifecycle.as_mut(),
            mm_start,
            &mut endpoints,
            &mut objects,
            resident.authority_mut().unwrap(),
            &mut fault,
            invoke(original_descriptor),
            Deadline::new(1_070, 9),
        );
        assert_eq!(retry_after_close.words[0], KernelStatus::StalePermit as u64);
        assert!(objects
            .bulk_buffer_for_request(generation, owner_process, 1)
            .unwrap()
            .is_none());
        lifecycle
            .live_handles(mm_process)
            .unwrap()
            .close(original_descriptor, &mut objects)
            .unwrap();
        lifecycle
            .live_handles(mm_process)
            .unwrap()
            .close(second_descriptor, &mut objects)
            .unwrap();

        assert_eq!(ledger.health().unwrap().ready_mask, 0b011);
        core::mem::forget(boot);
        core::mem::forget(resident);
    }

    #[test]
    fn production_driver_maps_mmio_from_layout_reservation_without_ready() {
        let FrozenProductionThreeRootBoot {
            mut ledger,
            mut boot,
            mut resident,
            mut fault,
            mut lifecycle,
            mut endpoint_arena,
            mut endpoint_waits,
            mut publication_permits,
            mut memory_control,
            mut objects,
        } = freeze_production_three_root_dma_boot();
        let pm_process = boot.initial_handle_object(0, 0).unwrap();
        let mm_permit = boot.initial_handle_object(0, 1).unwrap();
        let driver_permit = boot.initial_handle_object(0, 2).unwrap();
        let mm_process = boot.initial_handle_object(1, 0).unwrap();
        let mm_layout_endpoint = boot.initial_handle_object(1, 4).unwrap();
        let driver_process = boot.initial_handle_object(2, 0).unwrap();
        let driver_device = boot.initial_handle_object(2, 3).unwrap();
        let driver_layout_client = boot.initial_handle_object(2, 4).unwrap();
        assert_eq!(mm_layout_endpoint.kind, HandleType::Endpoint);
        assert_eq!(driver_layout_client.kind, HandleType::Endpoint);
        assert_eq!(driver_device.kind, HandleType::Device);
        let mut endpoints = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        let mut audit_invocations = InvocationArena::<4>::new();
        let dma_page = Rc::new(RefCell::new([0u8; DMA_CONTROL_PAGE_BYTES]));
        let (transport, calls) = FixtureBootDeviceGateway::with_dma(dma_page.clone());
        let mut device_owner = DeviceGenerationOwnerSlot::vacant();
        device_owner
            .arm(
                ledger.generation().unwrap(),
                ledger.issue_device_gateway_operations().unwrap(),
                DeviceGatewaySession::new(transport),
                SharedDmaControlPage(dma_page),
            )
            .unwrap();
        boot.start_production_pm(
            &mut ledger,
            lifecycle.as_mut(),
            &mut endpoints,
            &mut publication_permits,
            &mut memory_control,
            objects.devices_mut(),
            &mut fault,
            &mut resident,
            Deadline::new(1_001, 9),
        )
        .unwrap();
        let pm_ready = publish_production_boot_root_ready(
            &mut ledger,
            lifecycle.as_mut(),
            endpoints.wait_core_mut(),
            pm_process,
            [0xA6; 32],
        )
        .unwrap();
        assert_eq!(pm_ready.value().ready_mask, 0b001);
        let mm_started = boot
            .start_production_mm(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut memory_control,
                objects.devices_mut(),
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<3>(),
            )
            .unwrap();
        assert_eq!(mm_started.value().process, mm_process);
        let mut commit_output = MaybeUninit::uninit();
        let mm_ready_outcome = boot
            .commit_production_mm_ready_with_gateway_outcome(
                &mut ledger,
                lifecycle.as_mut(),
                &mut resident,
                &mut memory_control,
                endpoints.wait_core_mut(),
                &mut FixtureBootResidentGateway::new(),
                mm_process,
                [0x73; 32],
                &mut commit_output,
            )
            .unwrap();
        assert_eq!(mm_ready_outcome, BootMaterializerCommitOutcome::Committed);
        let mm_ready = unsafe { commit_output.assume_init_ref() };
        assert_eq!(mm_ready.value().ready_mask, 0b011);
        let driver_started = boot
            .start_production_post_mm_root(
                &mut ledger,
                lifecycle.as_mut(),
                &mut endpoints,
                &mut publication_permits,
                &mut audit_invocations,
                objects.devices_mut(),
                &mut fault,
                &mut resident,
                &mut device_owner,
                pm_process,
                driver_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<3>(),
            )
            .unwrap();
        assert_eq!(driver_started.value().process, driver_process);
        drop(endpoints);

        let identities = LayoutCallers {
            driver: lifecycle.sealed_caller(driver_process).unwrap(),
            mm: lifecycle.sealed_caller(mm_process).unwrap(),
        };
        let driver_as = lifecycle.start_fact(driver_process).unwrap().address_space;
        let reservation = VirtualLayoutReservationId::new(0, 1).unwrap();
        let gva = 0x0000_6000_0000;
        let length = crate::vm::PAGE_SIZE;
        assert_eq!(
            project_production_mm_device_layout(
                &ledger,
                lifecycle.as_mut(),
                &fault,
                &memory_control,
                driver_process,
                driver_as,
                reservation,
                gva,
                length,
                true,
            ),
            Err(KernelStatus::OperationDenied)
        );

        let spec = MmDeviceLayoutSpec::new(1, 12, true).unwrap();
        let request_id = MmSystemMemoryRequestId::new(1).unwrap();
        let client_handle = RawHandle::new(4, 1, HandleType::Endpoint).unwrap();
        let provider_handle = RawHandle::new(4, 1, HandleType::Endpoint).unwrap();
        let mut invocations =
            InvocationArena::<2>::with_audit_capacity_for_test(64, &mut endpoint_waits);
        let mut replies = ReplyArena::<2>::new();
        let mut ipc_objects = ObjectAuthority::<4, 64, 0, 0>::new();
        let reply = {
            let mut ipc = IpcAuthority::new(
                &mut endpoint_arena,
                &mut invocations,
                &mut replies,
                &mut endpoint_waits,
            );
            let (driver_table, mm_table) = lifecycle
                .live_tables_mut(driver_process, mm_process)
                .unwrap();
            let started = ipc
                .invoke_start(
                    driver_table,
                    mm_table,
                    &mut ipc_objects,
                    &*ledger,
                    &identities,
                    InvokeStartRequest {
                        caller: driver_process,
                        endpoint: client_handle,
                        request: InvocationRequest {
                            expected_interface_revision: MM_SYSTEM_MEMORY_INTERFACE_REVISION,
                            operation: MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
                            inline_count: 2,
                            inline: [request_id.raw(), spec.to_word()],
                            descriptor_word_count: 0,
                            descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS
                                as usize],
                            attachment_count: 0,
                        },
                        descriptor: RawHandle::INVALID,
                        deadline: Deadline::new(1_100, 9),
                        invocation_revocation: RevocationStamp::new(1, 1),
                    },
                    Deadline::new(1_001, 9),
                )
                .expect("Live driver must Start Reserve on the MM DeviceLayout Endpoint");
            assert!(started.wakes.as_slice().is_empty());
            let received = ipc
                .receive(
                    mm_table,
                    &mut ipc_objects,
                    provider_handle,
                    mm_process,
                    Deadline::new(1_002, 9),
                    RevocationStamp::new(2, 1),
                )
                .unwrap();
            let ReceiveResult::Delivered { reply, .. } = received else {
                panic!("queued SystemMemory Reserve must be delivered to MM")
            };
            reply
        };
        project_production_mm_device_layout(
            &ledger,
            lifecycle.as_mut(),
            &fault,
            &memory_control,
            mm_process,
            driver_as,
            reservation,
            gva,
            length,
            true,
        )
        .expect("Active MemoryControl must project the driver layout reservation");
        let observed = lifecycle
            .observe_device_layout_reservation(driver_as, reservation)
            .unwrap();
        assert_eq!(
            observed.to_result_words()[0],
            MemoryControlDeviceLayoutPhase::DeviceReserved as u64
        );

        let mut ipc = IpcAuthority::new(
            &mut endpoint_arena,
            &mut invocations,
            &mut replies,
            &mut endpoint_waits,
        );
        let (driver_table, mm_table) = lifecycle
            .live_tables_mut(driver_process, mm_process)
            .unwrap();
        ipc.reply(
            mm_table,
            driver_table,
            &mut ipc_objects,
            reply,
            ReplyRequest {
                provider: mm_process,
                now: Deadline::new(1_003, 9),
                provider_status: 0,
                inline: [reservation.raw(), gva],
                descriptor: RawHandle::INVALID,
                attachment_count: 0,
            },
        )
        .unwrap();
        assert_eq!(ledger.health().unwrap().ready_mask, 0b011);

        let mut owner = device_owner
            .get_mut()
            .expect("Live Device StartCommit must install the unique generation owner");
        let descriptor =
            DeviceMmioMapDescriptor::new(0, 40, reservation, 0, gva, length, true).unwrap();
        let descriptor_object = objects.mint_buffer(&descriptor.to_le_bytes()).unwrap();
        let descriptor_revocation = objects.current_revocation(descriptor_object).unwrap();
        let descriptor_handle = {
            let table = lifecycle.live_handles(driver_process).unwrap();
            table
                .issue(
                    descriptor_object,
                    GrantCeiling::new(
                        GrantBounds::new(BUFFER_READ, Deadline::new(1_100, 9), 0, 0),
                        descriptor_revocation,
                    ),
                )
                .unwrap()
        };
        let device_handle = RawHandle::new(3, 1, HandleType::Device).unwrap();
        let mut scratch = HandleTable::<8>::new();
        let (scratch_device, scratch_descriptor) = {
            let table = lifecycle.handles(driver_process).unwrap();
            let device_cap = *table
                .resolve(device_handle, HandleType::Device, DEVICE_MAP_MMIO)
                .unwrap();
            let descriptor_cap = *table
                .resolve(descriptor_handle, HandleType::Buffer, BUFFER_READ)
                .unwrap();
            (
                scratch.issue(device_cap.object, device_cap.grant).unwrap(),
                scratch
                    .issue(descriptor_cap.object, descriptor_cap.grant)
                    .unwrap(),
            )
        };
        let mapped = map_production_device_mmio(
            &mut owner,
            lifecycle.as_mut(),
            &mut objects,
            driver_process,
            &scratch,
            CapInvokeRequest {
                target: scratch_device,
                control: CapInvokeControl::new(
                    DEVICE_OPERATION_MAP_MMIO,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(1_100, 9),
                inline_words: [0, 0],
                descriptor: scratch_descriptor,
            },
            Deadline::new(1_050, 9),
        );
        assert_eq!(mapped.words[0], KernelStatus::Success as u64);
        assert_eq!(mapped.words[1], 40);
        assert_eq!(mapped.words[2], gva);
        let live = lifecycle
            .observe_device_layout_reservation(driver_as, reservation)
            .unwrap();
        assert_eq!(
            live.to_result_words()[0],
            MemoryControlDeviceLayoutPhase::DeviceLive as u64
        );
        assert_eq!(ledger.health().unwrap().ready_mask, 0b011);
        assert!(objects
            .resolve_wait_source(
                driver_device,
                DEVICE_CONTROL,
                DEVICE_READY_INTERRUPT_PENDING,
            )
            .is_ok());
        let mm_fact = lifecycle.start_fact(mm_process).unwrap();
        let publish_request = MemoryControlPublishPinnedDmaWindowRequest::new(
            MemoryControlAddressSpaceIdentity::new(driver_as.slot, driver_as.generation).unwrap(),
            MemoryControlProcessIdentity::new(driver_process.slot, driver_process.generation)
                .unwrap(),
            1,
            DmaWindowProfileKey::new(1).unwrap(),
        )
        .unwrap();
        let mut publish_descriptor_bytes = [0u8; 32];
        for (encoded, word) in publish_descriptor_bytes
            .chunks_exact_mut(8)
            .zip(publish_request.to_words())
        {
            encoded.copy_from_slice(&word.to_le_bytes());
        }
        let publish_descriptor_object = objects.mint_buffer(&publish_descriptor_bytes).unwrap();
        let publish_descriptor_revocation = objects
            .current_revocation(publish_descriptor_object)
            .unwrap();
        let publish_descriptor = lifecycle
            .live_handles(mm_process)
            .unwrap()
            .issue(
                publish_descriptor_object,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(1_100, 9), 0, 0),
                    publish_descriptor_revocation,
                ),
            )
            .unwrap();
        let memory_control_handle = RawHandle::new(3, 1, HandleType::MemoryControl).unwrap();
        let publish_invoke = CapInvokeRequest {
            target: memory_control_handle,
            control: CapInvokeControl::new(
                MEMORY_CONTROL_OPERATION_PUBLISH_PINNED_DMA_WINDOW,
                InvokeMode::Blocking,
                0,
                0,
            )
            .unwrap(),
            deadline: AbsoluteDeadline::new(1_100, 9),
            inline_words: [0, 0],
            descriptor: publish_descriptor,
        };

        let mut capacity_handles = [RawHandle::INVALID; 2];
        for (index, handle) in capacity_handles.iter_mut().enumerate() {
            let object = objects.mint_buffer(&[index as u8]).unwrap();
            let revocation = objects.current_revocation(object).unwrap();
            *handle = lifecycle
                .live_handles(mm_process)
                .unwrap()
                .issue(
                    object,
                    GrantCeiling::new(
                        GrantBounds::new(BUFFER_READ, Deadline::new(1_100, 9), 0, 0),
                        revocation,
                    ),
                )
                .unwrap();
        }
        let capacity_calls = calls.get();
        let capacity_rejected = memory_control.publish_pinned_dma_window(
            &ledger,
            lifecycle.as_mut(),
            mm_fact,
            &mut objects,
            resident.authority_mut().unwrap(),
            &mut device_owner,
            publish_invoke,
            Deadline::new(1_050, 9),
        );
        assert_eq!(
            capacity_rejected.words[0],
            KernelStatus::HandleTableFull as u64
        );
        assert_eq!(calls.get(), capacity_calls);
        for handle in capacity_handles {
            lifecycle
                .live_handles(mm_process)
                .unwrap()
                .close(handle, &mut objects)
                .unwrap();
        }

        let wrong_profile_request = MemoryControlPublishPinnedDmaWindowRequest::new(
            MemoryControlAddressSpaceIdentity::new(driver_as.slot, driver_as.generation).unwrap(),
            MemoryControlProcessIdentity::new(driver_process.slot, driver_process.generation)
                .unwrap(),
            1,
            DmaWindowProfileKey::new(2).unwrap(),
        )
        .unwrap();
        let mut wrong_profile_bytes = [0u8; 32];
        for (encoded, word) in wrong_profile_bytes
            .chunks_exact_mut(8)
            .zip(wrong_profile_request.to_words())
        {
            encoded.copy_from_slice(&word.to_le_bytes());
        }
        let wrong_profile_object = objects.mint_buffer(&wrong_profile_bytes).unwrap();
        let wrong_profile_revocation = objects.current_revocation(wrong_profile_object).unwrap();
        let wrong_profile_descriptor = lifecycle
            .live_handles(mm_process)
            .unwrap()
            .issue(
                wrong_profile_object,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(1_100, 9), 0, 0),
                    wrong_profile_revocation,
                ),
            )
            .unwrap();
        let wrong_profile_calls = calls.get();
        let wrong_profile = memory_control.publish_pinned_dma_window(
            &ledger,
            lifecycle.as_mut(),
            mm_fact,
            &mut objects,
            resident.authority_mut().unwrap(),
            &mut device_owner,
            CapInvokeRequest {
                descriptor: wrong_profile_descriptor,
                ..publish_invoke
            },
            Deadline::new(1_050, 9),
        );
        assert_eq!(wrong_profile.words[0], KernelStatus::OperationDenied as u64);
        assert_eq!(calls.get(), wrong_profile_calls);
        lifecycle
            .live_handles(mm_process)
            .unwrap()
            .close(wrong_profile_descriptor, &mut objects)
            .unwrap();

        let calls_before_publish = calls.get();
        let published = memory_control.publish_pinned_dma_window(
            &ledger,
            lifecycle.as_mut(),
            mm_fact,
            &mut objects,
            resident.authority_mut().unwrap(),
            &mut device_owner,
            publish_invoke,
            Deadline::new(1_050, 9),
        );
        assert_eq!(published.words[0], KernelStatus::Success as u64);
        assert_eq!(calls.get(), calls_before_publish + 2);
        assert_eq!(published.words[3], 2 * DEVICE_PAGE_SIZE);
        let provider_dma_handle = RawHandle::from_raw_unchecked(published.words[1]);
        let provider_dma_capability = *lifecycle
            .handles(mm_process)
            .unwrap()
            .resolve(provider_dma_handle, HandleType::Buffer, BUFFER_BIND_DMA)
            .unwrap();
        let dma_window = provider_dma_capability.object;
        assert_eq!(
            objects.buffer_len(dma_window),
            Err(KernelStatus::WrongHandleType)
        );
        lifecycle
            .live_handles(mm_process)
            .unwrap()
            .close(publish_descriptor, &mut objects)
            .unwrap();

        let drift_request = MemoryControlPublishPinnedDmaWindowRequest::new(
            MemoryControlAddressSpaceIdentity::new(driver_as.slot, driver_as.generation).unwrap(),
            MemoryControlProcessIdentity::new(driver_process.slot, driver_process.generation)
                .unwrap(),
            2,
            DmaWindowProfileKey::new(1).unwrap(),
        )
        .unwrap();
        let mut drift_descriptor_bytes = [0u8; 32];
        for (encoded, word) in drift_descriptor_bytes
            .chunks_exact_mut(8)
            .zip(drift_request.to_words())
        {
            encoded.copy_from_slice(&word.to_le_bytes());
        }
        let drift_descriptor_object = objects.mint_buffer(&drift_descriptor_bytes).unwrap();
        let drift_descriptor_revocation =
            objects.current_revocation(drift_descriptor_object).unwrap();
        let drift_descriptor = lifecycle
            .live_handles(mm_process)
            .unwrap()
            .issue(
                drift_descriptor_object,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(1_100, 9), 0, 0),
                    drift_descriptor_revocation,
                ),
            )
            .unwrap();
        let drift_calls = calls.get();
        let drifted = memory_control.publish_pinned_dma_window(
            &ledger,
            lifecycle.as_mut(),
            mm_fact,
            &mut objects,
            resident.authority_mut().unwrap(),
            &mut device_owner,
            CapInvokeRequest {
                target: memory_control_handle,
                control: CapInvokeControl::new(
                    MEMORY_CONTROL_OPERATION_PUBLISH_PINNED_DMA_WINDOW,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(1_100, 9),
                inline_words: [0, 0],
                descriptor: drift_descriptor,
            },
            Deadline::new(1_050, 9),
        );
        assert_eq!(drifted.words[0], KernelStatus::OperationDenied as u64);
        assert_eq!(calls.get(), drift_calls);
        lifecycle
            .live_handles(mm_process)
            .unwrap()
            .close(drift_descriptor, &mut objects)
            .unwrap();

        let replay_descriptor_object = objects.mint_buffer(&publish_descriptor_bytes).unwrap();
        let replay_descriptor_revocation = objects
            .current_revocation(replay_descriptor_object)
            .unwrap();
        let replay_descriptor = lifecycle
            .live_handles(mm_process)
            .unwrap()
            .issue(
                replay_descriptor_object,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(1_100, 9), 0, 0),
                    replay_descriptor_revocation,
                ),
            )
            .unwrap();
        let replay_filler_object = objects.mint_buffer(&[0x5a]).unwrap();
        let replay_filler_revocation = objects.current_revocation(replay_filler_object).unwrap();
        let replay_filler = lifecycle
            .live_handles(mm_process)
            .unwrap()
            .issue(
                replay_filler_object,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(1_100, 9), 0, 0),
                    replay_filler_revocation,
                ),
            )
            .unwrap();
        assert_eq!(lifecycle.handles(mm_process).unwrap().available(), 0);
        let occupied_before_replay = lifecycle.handles(mm_process).unwrap().occupied();
        let replay_calls = calls.get();
        let replayed = memory_control.publish_pinned_dma_window(
            &ledger,
            lifecycle.as_mut(),
            mm_fact,
            &mut objects,
            resident.authority_mut().unwrap(),
            &mut device_owner,
            CapInvokeRequest {
                target: memory_control_handle,
                control: CapInvokeControl::new(
                    MEMORY_CONTROL_OPERATION_PUBLISH_PINNED_DMA_WINDOW,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(1_100, 9),
                inline_words: [0, 0],
                descriptor: replay_descriptor,
            },
            Deadline::new(1_050, 9),
        );
        assert_eq!(replayed.words[0], KernelStatus::Success as u64);
        assert_eq!(replayed.words[2..], published.words[2..]);
        assert_eq!(calls.get(), replay_calls);
        let replayed_dma_handle = RawHandle::from_raw_unchecked(replayed.words[1]);
        assert_eq!(replayed_dma_handle, provider_dma_handle);
        assert_eq!(
            lifecycle.handles(mm_process).unwrap().occupied(),
            occupied_before_replay
        );
        assert_eq!(
            *lifecycle
                .handles(mm_process)
                .unwrap()
                .resolve(replayed_dma_handle, HandleType::Buffer, BUFFER_BIND_DMA)
                .unwrap(),
            provider_dma_capability
        );
        lifecycle
            .live_handles(mm_process)
            .unwrap()
            .close(replay_descriptor, &mut objects)
            .unwrap();
        lifecycle
            .live_handles(mm_process)
            .unwrap()
            .close(replay_filler, &mut objects)
            .unwrap();

        let mut owner = device_owner
            .get_mut()
            .expect("DMA publication keeps the exact generation owner Live");

        let mut bind_scratch = HandleTable::<8>::new();
        let device_cap = *lifecycle
            .handles(driver_process)
            .unwrap()
            .resolve(device_handle, HandleType::Device, DEVICE_BIND_DMA)
            .unwrap();
        let scratch_bind_device = bind_scratch
            .issue(device_cap.object, device_cap.grant)
            .unwrap();
        let dma_window_cap = *lifecycle
            .handles(mm_process)
            .unwrap()
            .resolve(provider_dma_handle, HandleType::Buffer, BUFFER_BIND_DMA)
            .unwrap();
        let scratch_dma_window = bind_scratch
            .issue(dma_window_cap.object, dma_window_cap.grant)
            .unwrap();
        let bind_descriptor = DeviceDmaBindDescriptor::new(
            1,
            scratch_dma_window,
            0,
            DEVICE_PAGE_SIZE,
            DmaDirection::Bidirectional,
        )
        .unwrap();
        let bind_descriptor_object = objects.mint_buffer(&bind_descriptor.to_le_bytes()).unwrap();
        let bind_descriptor_revocation =
            objects.current_revocation(bind_descriptor_object).unwrap();
        let scratch_bind_descriptor = bind_scratch
            .issue(
                bind_descriptor_object,
                GrantCeiling::new(
                    GrantBounds::new(BUFFER_READ, Deadline::new(1_100, 9), 0, 0),
                    bind_descriptor_revocation,
                ),
            )
            .unwrap();
        let bound = bind_production_device_dma(
            &mut owner,
            lifecycle.as_mut(),
            &mut objects,
            driver_process,
            &bind_scratch,
            CapInvokeRequest {
                target: scratch_bind_device,
                control: CapInvokeControl::new(
                    DEVICE_OPERATION_BIND_DMA,
                    InvokeMode::Blocking,
                    0,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(1_100, 9),
                inline_words: [0, 0],
                descriptor: scratch_bind_descriptor,
            },
            Deadline::new(1_050, 9),
        );
        assert_eq!(bound.words[0], KernelStatus::Success as u64);
        assert_eq!(bound.words[1], 1);
        assert_eq!(bound.words[2], 0x9000_0000);
        assert_eq!(bound.words[3], DEVICE_PAGE_SIZE);
        assert_eq!(ledger.health().unwrap().ready_mask, 0b011);

        let driver_ready = publish_production_boot_root_ready(
            &mut ledger,
            lifecycle.as_mut(),
            &mut endpoint_waits,
            driver_process,
            [0xB7; 32],
        )
        .unwrap();
        assert_eq!(driver_ready.value().ready_mask, 0b111);
        let post_ready_dma = ledger
            .active_pre_ready_root_runtime_facts(lifecycle.start_fact(driver_process).unwrap());
        assert!(
            matches!(post_ready_dma, Err(KernelStatus::StalePermit)),
            "post-Ready DMA gate returned {post_ready_dma:?}"
        );

        let exit = ExitOperationId::new(70).unwrap();
        assert_eq!(
            finish_production_device_lifecycle_revoke(
                &mut owner,
                objects.devices_mut(),
                &mut endpoint_waits,
                driver_device,
                driver_process,
                exit,
            ),
            Err(KernelStatus::StalePermit)
        );

        let unmapped = map_production_device_mmio(
            &mut owner,
            lifecycle.as_mut(),
            &mut objects,
            driver_process,
            &scratch,
            CapInvokeRequest {
                target: scratch_device,
                control: CapInvokeControl::new(
                    DEVICE_OPERATION_UNMAP_MMIO,
                    InvokeMode::Blocking,
                    1,
                    0,
                )
                .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [mapped.words[1], 0],
                descriptor: RawHandle::INVALID,
            },
            Deadline::new(1_050, 9),
        );
        assert_eq!(unmapped.words[0], KernelStatus::Success as u64);
        assert_eq!(unmapped.words[1], mapped.words[1]);
        assert_eq!(unmapped.words[2], 0);
        assert_eq!(unmapped.words[3], 0);
        let closed = lifecycle
            .observe_device_layout_reservation(driver_as, reservation)
            .unwrap();
        assert_eq!(
            closed.to_result_words()[0],
            MemoryControlDeviceLayoutPhase::Released as u64
        );
        assert_eq!(
            finish_production_device_lifecycle_revoke(
                &mut owner,
                objects.devices_mut(),
                &mut endpoint_waits,
                driver_device,
                driver_process,
                exit,
            ),
            Err(KernelStatus::StalePermit)
        );

        let dma_attachment = objects
            .devices()
            .only_live_dma_attachment_for_test(driver_device)
            .unwrap();
        let dma = objects
            .devices()
            .live_dma_attachment(dma_attachment)
            .unwrap();
        let binding = objects.devices().binding(driver_device).unwrap();
        let quiesce = DmaDeviceQuiesceReceipt::from_trusted_device_service(
            driver_device,
            binding.lease,
            binding.lease_epoch,
            dma.dma_binding.unwrap(),
            dma.pin,
            1,
        )
        .unwrap();
        unmap_production_device_dma(&mut owner, &mut objects, dma_attachment, quiesce)
            .expect("lifecycle DMA unmap must run while the generation owner is Idle");
        assert_eq!(
            objects
                .devices()
                .only_live_dma_attachment_for_test(driver_device),
            Err(KernelStatus::StalePermit)
        );

        let (_, wakes) = begin_production_device_lifecycle_revoke(
            &mut owner,
            objects.devices_mut(),
            &mut endpoint_waits,
            driver_device,
            driver_process,
            exit,
        )
        .unwrap();
        assert!(wakes.as_slice().is_empty());
        finish_production_device_lifecycle_revoke(
            &mut owner,
            objects.devices_mut(),
            &mut endpoint_waits,
            driver_device,
            driver_process,
            exit,
        )
        .unwrap();
        assert_eq!(
            objects
                .devices_mut()
                .finish_driver_revoke(driver_process, exit)
                .unwrap()
                .device_count(),
            1
        );
        assert_eq!(ledger.health().unwrap().ready_mask, 0b111);
        core::mem::forget(boot);
        core::mem::forget(resident);
    }
    // Suggested additions inside `boot_generation.rs`'s existing `#[cfg(test)]` module.
    // Host-only shape; `normal_peer_endpoint_fixture` still uses an explicit synthetic M1-local
    // receipt/lease and does not stand in for a real NORMAL4 source, Live provider, or guest VM.
    // Requires the fixture extension described after these tests: signed root-2 local provider.

    #[cfg(feature = "c4-memory-import")]
    type FourRootMaterializerAuth =
        StartCommitAuthority<4, 4, 4, 8, 4, 4, NoopPublication<4, 8>, 68>;
    #[cfg(feature = "c4-memory-import")]
    type FourRootMaterializerPages = ResidentPageAuthority<32, 1>;

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn heap_four_root_lifecycle() -> Box<FourRootMaterializerAuth> {
        let mut boxed = Box::<FourRootMaterializerAuth>::new_uninit();
        FourRootMaterializerAuth::init_into(&mut *boxed, NoopPublication::<4, 8>::new());
        // SAFETY: init_into initializes every authority field.
        unsafe { boxed.assume_init() }
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn advance_four_root_fixture_to_launch_drafts<
        const OBJECTS: usize, const PAGES: usize, const IMPORT_PAGES: usize,
        const RESIDENT_PAGES: usize,
    >(
        materializer: &mut BootRootMaterializer<OBJECTS, PAGES, IMPORT_PAGES>,
        transaction: &mut BootGenerationMaterialization<'_, '_>,
        fault: &mut TestFaultAuthority<4, 4>,
        lifecycle: &mut FourRootMaterializerAuth,
        resident: &mut ResidentPageAuthority<RESIDENT_PAGES, 1>,
        gateway: &mut FixtureBootResidentGateway,
    ) {
        assert_eq!(transaction.blueprint().root_count, 4);
        let mut layouts = [None; 4];
        let mut spaces = [None; 4];

        for root_index in 0..4 {
            let space = lifecycle.address_space_begin().unwrap();
            let address_space = AddressSpaceId::new(space.slot, space.generation).unwrap();
            let layout = root_layout(transaction, root_index, address_space);
            materializer
                .reserve_root_lifecycle_capacity(transaction, root_index, space, lifecycle)
                .unwrap();
            spaces[root_index] = Some(space);
            layouts[root_index] = Some(layout);
        }
        for root_index in 0..4 {
            materializer
                .reserve_root_capacity(
                    transaction,
                    root_index,
                    layouts[root_index].as_ref().unwrap(),
                    spaces[root_index].unwrap(),
                    lifecycle,
                    resident,
                )
                .unwrap();
        }
        for (root_index, layout) in layouts.iter().flatten().enumerate() {
            let prepared = materializer
                .prepare_root(transaction, root_index, layout)
                .unwrap();
            materializer.commit_root(prepared).unwrap();
        }
        materializer.complete_object_registry().unwrap();
        materializer.prepare_mapping_records(lifecycle).unwrap();
        materializer.prepare_initial_view_tokens(fault).unwrap();
        while !materializer
            .materialize_next_backing(transaction, gateway, resident)
            .unwrap()
        {}
        while !materializer
            .prepare_next_page_install(transaction, lifecycle, fault, gateway, resident)
            .unwrap()
        {}
        materializer
            .publish_prepared_pages(transaction, lifecycle, fault, resident)
            .unwrap();
        assert_eq!(
            transaction.phase(),
            BootGenerationPhase::RootViewsUnpublished
        );
        while !materializer
            .materialize_next_import_window(transaction, lifecycle, gateway, resident)
            .unwrap()
        {}
        materializer.seal_published_layouts(lifecycle).unwrap();
        materializer
            .seal_root_launch_drafts(
                transaction,
                &mut FixtureBootMonotonic {
                    calls: 0,
                    result: Ok(Deadline::new(1_000, 9)),
                },
                lifecycle,
            )
            .unwrap();
    }

    #[test]
    #[cfg(feature = "c4-memory-import")]
    fn four_root_peer_producers_stage_then_normalize_and_rollback_before_any_start() {
        let mut audit_invocations = InvocationArena::<4>::new();
        let (bytes, policy, receipt, lease) =
            crate::formal_bootstrap::local_compiler_tests::normal_peer_endpoint_fixture(3);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &policy).unwrap();
        let source = prepare_boot_generation_materialization(semantic, lease).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        assert_eq!(transaction.blueprint().requirements.mapping_records, 12);
        assert_eq!(transaction.blueprint().requirements.resident_pages(), 28);
        assert_eq!(transaction.blueprint().requirements.endpoint_objects, 2);

        let mut materializer = boxed_materializer::<12, 28, 4>(&transaction).unwrap();
        let mut lifecycle = heap_four_root_lifecycle();
        let mut resident = FourRootMaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<4, 4>::armed_for_test();
        advance_four_root_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut gateway,
        );

        let mut endpoint_arena = EndpointArena::<2, 4>::new();
        let mut endpoint_waits = WaitCore::<4, 4, 0>::new();
        let mut publication_permits = PublicationPermitArena::<1>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        let mut endpoint_authority =
            EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);

        materializer
            .prepare_initial_handle_producers(
                &mut transaction,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        let provider_key = transaction
            .initial_handle_approval(2, 0)
            .unwrap()
            .intent()
            .resource_key;
        let peer = materializer.initial_handle_object(3, 0).unwrap();
        let provider = materializer.initial_handle_object(2, 0).unwrap();
        assert_eq!(materializer.initial_handle_object(3, 1), Some(provider));
        assert_ne!(provider, peer);
        let (provider_root, journal_provider, provider_permit) = materializer
            .endpoint_publication_permit(provider_key)
            .unwrap();
        assert_eq!(journal_provider, provider);
        let provider_process = materializer
            .root_launch_draft_for_test(provider_root as usize)
            .unwrap()
            .process();
        assert_eq!(
            endpoint_authority.publication(provider),
            Err(KernelStatus::OperationDenied)
        );

        materializer
            .stage_prepared_initial_handles(
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        materializer
            .commit_resident_receipts(&mut transaction)
            .unwrap();
        drop(transaction);
        assert_eq!(ledger.phase(), BootGenerationPhase::SourceReleasePending);

        // `abort_prepublication` rejects after page publication/staging. The existing typed path is
        // normalize staged producer/table state first, then let D130 roll back published pages.
        // A hidden import reference must reject the complete batch before any provider
        // permit or staged table is consumed; restoring the exact original set permits handback.
        let before_health = ledger.health();
        let before_provider = endpoint_authority.current_revocation(provider);
        let before_peer = endpoint_authority.current_revocation(peer);
        endpoint_authority.retain(peer).unwrap();
        assert_eq!(
            materializer.normalize_unpublished_initial_handle_state(
                &ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            ),
            Err(BootMaterializerError::AuthorityRejected(
                KernelStatus::StalePermit
            ))
        );
        assert_eq!(ledger.health(), before_health);
        assert_eq!(
            endpoint_authority.current_revocation(provider),
            before_provider
        );
        assert_eq!(endpoint_authority.current_revocation(peer), before_peer);
        assert_eq!(materializer.initial_handle_object(2, 0), Some(provider));
        assert_eq!(materializer.initial_handle_object(3, 0), Some(peer));
        assert_eq!(materializer.initial_handle_object(3, 1), Some(provider));
        assert!(publication_permits
            .preflight_abort_prepared(provider_permit, provider, provider_process)
            .is_ok());
        endpoint_authority.release(peer);

        assert_eq!(
            materializer.normalize_unpublished_initial_handle_state(
                &ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            ),
            Ok(true)
        );
        assert_eq!(materializer.initial_handle_object(2, 0), None);
        assert_eq!(materializer.initial_handle_object(3, 0), None);
        assert_eq!(materializer.endpoint_publication_permit(provider_key), None);
        assert_eq!(
            endpoint_authority.current_revocation(peer),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            endpoint_authority.current_revocation(provider),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            publication_permits.preflight_abort_prepared(
                provider_permit,
                provider,
                provider_process
            ),
            Err(KernelStatus::StaleHandle)
        );

        let rollback = materializer
            .rollback_published_pages(
                Some(&mut ledger),
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut ObjectAuthority::<0, 0>::new(),
                endpoint_authority.wait_core_mut(),
                &mut resident,
            )
            .unwrap()
            .retired_receipt()
            .unwrap();
        assert_eq!(rollback.released_objects(), 12);
        assert_eq!(rollback.released_pages(), 28);
        assert_eq!(ledger.phase(), BootGenerationPhase::InventoryBound);
        assert_eq!(
            endpoint_authority.current_revocation(peer),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            endpoint_authority.current_revocation(provider),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    #[cfg(feature = "c4-memory-import")]
    fn four_root_peer_provider_and_import_are_reclaimed_after_pm_start_failure() {
        let mut audit_invocations = InvocationArena::<4>::new();
        let (bytes, policy, receipt, lease) =
            crate::formal_bootstrap::local_compiler_tests::normal_peer_endpoint_fixture(3);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &policy).unwrap();
        let source = prepare_boot_generation_materialization(semantic, lease).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        assert_eq!(transaction.blueprint().requirements.endpoint_objects, 2);

        let mut materializer = boxed_materializer::<12, 28, 4>(&transaction).unwrap();
        let mut lifecycle = heap_four_root_lifecycle();
        let mut resident = FourRootMaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<4, 4>::armed_for_test();
        advance_four_root_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut gateway,
        );

        let mut endpoint_arena = EndpointArena::<2, 4>::new();
        let mut endpoint_waits = WaitCore::<4, 4, 0>::new();
        let mut publication_permits = PublicationPermitArena::<1>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        let mut endpoint_authority =
            EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);

        materializer
            .prepare_initial_handle_producers(
                &mut transaction,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        let provider_key = transaction
            .initial_handle_approval(2, 0)
            .unwrap()
            .intent()
            .resource_key;
        let peer = materializer.initial_handle_object(3, 0).unwrap();
        let provider = materializer.initial_handle_object(2, 0).unwrap();
        assert_eq!(materializer.initial_handle_object(3, 1), Some(provider));
        assert_ne!(provider, peer);
        let provider_process = materializer
            .root_launch_draft_for_test(2)
            .unwrap()
            .process();
        let pm_process = materializer.initial_handle_object(0, 0).unwrap();
        let (_, journal_provider, provider_permit) = materializer
            .endpoint_publication_permit(provider_key)
            .unwrap();
        assert_eq!(journal_provider, provider);
        assert_eq!(
            endpoint_authority.publication(provider),
            Err(KernelStatus::OperationDenied)
        );
        let mm_permit = materializer.initial_handle_object(0, 1).unwrap();
        let mm_process = materializer
            .root_launch_draft_for_test(1)
            .unwrap()
            .process();

        materializer
            .stage_prepared_initial_handles(
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        materializer
            .commit_resident_receipts(&mut transaction)
            .unwrap();
        drop(transaction);
        acknowledge_exact_source(&mut ledger).unwrap();

        assert_eq!(
            materializer.start_pm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                Deadline::new(u64::MAX, 9),
            ),
            Err(BootMaterializerError::AuthorityRejected(
                KernelStatus::DeadlineExceeded
            ))
        );
        assert!(ledger.is_exact_pm_start_failed());
        assert_eq!(ledger.health().unwrap().started_mask, 0);
        assert_eq!(
            lifecycle.process_lifecycle(pm_process),
            Ok(ProcessLifecycle::ExitPending)
        );

        // A hidden import reference must reject the complete batch before any provider
        // permit or staged table is consumed; restoring the exact original set permits handback.
        let before_health = ledger.health();
        let before_provider = endpoint_authority.current_revocation(provider);
        let before_peer = endpoint_authority.current_revocation(peer);
        endpoint_authority.retain(peer).unwrap();
        assert_eq!(
            materializer.normalize_pm_start_failed_children(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            ),
            Err(BootMaterializerError::AuthorityRejected(
                KernelStatus::StalePermit
            ))
        );
        assert_eq!(ledger.health(), before_health);
        assert_eq!(
            endpoint_authority.current_revocation(provider),
            before_provider
        );
        assert_eq!(endpoint_authority.current_revocation(peer), before_peer);
        assert_eq!(materializer.initial_handle_object(2, 0), Some(provider));
        assert_eq!(materializer.initial_handle_object(3, 0), Some(peer));
        assert_eq!(materializer.initial_handle_object(3, 1), Some(provider));
        assert!(publication_permits
            .preflight_abort_prepared(provider_permit, provider, provider_process)
            .is_ok());
        endpoint_authority.release(peer);

        assert_eq!(
            materializer.normalize_pm_start_failed_children(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            ),
            Ok(true)
        );
        assert_eq!(
            ledger.resolve_start_permit_wait_source(mm_permit, START_PERMIT_READY_TERMINAL),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(materializer.endpoint_publication_permit(provider_key), None);
        assert_eq!(
            endpoint_authority.current_revocation(peer),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            endpoint_authority.current_revocation(provider),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            publication_permits.preflight_abort_prepared(
                provider_permit,
                provider,
                provider_process,
            ),
            Err(KernelStatus::StaleHandle)
        );

        let rollback = materializer
            .rollback_published_pages(
                Some(&mut ledger),
                &mut lifecycle,
                &mut fault,
                &mut gateway,
                &mut ObjectAuthority::<0, 0>::new(),
                endpoint_authority.wait_core_mut(),
                &mut resident,
            )
            .unwrap()
            .retired_receipt()
            .unwrap();
        assert_eq!(rollback.released_objects(), 12);
        assert_eq!(rollback.released_pages(), 28);
        assert_eq!(ledger.phase(), BootGenerationPhase::Unhealthy);
        assert_eq!(
            lifecycle.process_lifecycle(mm_process),
            Ok(ProcessLifecycle::Completed)
        );
    }
    // Suggested additions inside boot_generation.rs's existing #[cfg(test)] module.
    // Host-only synthetic NORMAL-shaped fixture; this does not claim a real NORMAL4 producer,
    // guest VM, or trusted source authority. Reuses FourRootMaterializerAuth/Pages,
    // heap_four_root_lifecycle, advance_four_root_fixture_to_launch_drafts, and the existing
    // FixtureBootResidentGateway from the preceding four-root fixture tests.

    #[cfg(feature = "c4-memory-import")]
    #[derive(Clone, Copy)]
    enum FourRootConsumerAction {
        StartAndCheckPeerRoute,
        CheckPeerSourceEligibility { operation_mask: u16 },
        AbandonUnstartedConsumer,
        PmTerminationWithConsumerPending,
    }

    #[cfg(feature = "c4-memory-import")]
    fn four_root_peer_after_mm_ready(action: FourRootConsumerAction) {
        let operation_mask = match action {
            FourRootConsumerAction::CheckPeerSourceEligibility { operation_mask } => operation_mask,
            _ => 3,
        };
        let mut audit_invocations = InvocationArena::<4>::new();
        let (bytes, policy, receipt, lease) =
            crate::formal_bootstrap::local_compiler_tests::normal_peer_endpoint_fixture(
                operation_mask,
            );
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt).unwrap();
        let semantic = verify_boot_root_plans(authenticated, &policy).unwrap();
        let source = prepare_boot_generation_materialization(semantic, lease).unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        assert_eq!(transaction.blueprint().requirements.mapping_records, 12);
        assert_eq!(transaction.blueprint().requirements.resident_pages(), 28);
        assert_eq!(transaction.blueprint().requirements.endpoint_objects, 2);

        // Match the existing live-root fixtures: a failed host assertion must not unwind a
        // still-owned boot journal. On the successful path its original MM commit retires it.
        let mut materializer =
            ManuallyDrop::new(boxed_materializer::<12, 28, 4>(&transaction).unwrap());
        let ready_contracts: [[u8; 32]; 4] = core::array::from_fn(|index| {
            transaction
                .blueprint_ref()
                .root(index)
                .unwrap()
                .ready_contract_digest
        });
        let instance = shared::local_workspace_channel::KernelInstance {
            workspace_id: transaction
                .blueprint_ref()
                .memory_policy
                .system_workspace_id,
            workspace_generation: transaction
                .blueprint_ref()
                .memory_policy
                .workspace_generation,
            kernel_generation: transaction.generation().raw(),
            kernel_revision: transaction.blueprint_ref().kernel_revision_digest,
        };
        let peer_plan_digest = transaction
            .blueprint_ref()
            .root(3)
            .unwrap()
            .initial_handle_plan_digest;
        let mut lifecycle = heap_four_root_lifecycle();
        let mut resident = FourRootMaterializerPages::new(ResidentCapabilityKey::for_test());
        let mut resident_gateway = FixtureBootResidentGateway::new();
        let mut fault = TestFaultAuthority::<4, 4>::armed_for_test();
        advance_four_root_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut lifecycle,
            &mut resident,
            &mut resident_gateway,
        );

        let mut endpoint_arena = EndpointArena::<2, 4>::new();
        let mut endpoint_waits = WaitCore::<4, 4, 0>::new();
        let mut publication_permits = PublicationPermitArena::<1>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut memory_control = heap_memory_control();
        let mut machine_facets = BootMachineFacetAuthority::new();
        let mut endpoint_authority =
            EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        materializer
            .prepare_initial_handle_producers(
                &mut transaction,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();

        // PM slots: ProcessSelf, then permits for MM, Root2 provider, Root3 consumer.
        let pm_process = materializer.initial_handle_object(0, 0).unwrap();
        let mm_permit = materializer.initial_handle_object(0, 1).unwrap();
        let provider_permit = materializer.initial_handle_object(0, 2).unwrap();
        let consumer_permit = materializer.initial_handle_object(0, 3).unwrap();
        let mm_process = materializer
            .root_launch_draft_for_test(1)
            .unwrap()
            .process();
        // MM handles are handoff/control; the process identity comes from its original launch draft.
        let handoff_object = materializer.initial_handle_object(1, 0).unwrap();
        let _memory_control_object = materializer.initial_handle_object(1, 1).unwrap();
        let provider_process = materializer
            .root_launch_draft_for_test(2)
            .unwrap()
            .process();
        let consumer_process = materializer
            .root_launch_draft_for_test(3)
            .unwrap()
            .process();
        let provider = materializer.initial_handle_object(2, 0).unwrap();
        let peer = materializer.initial_handle_object(3, 0).unwrap();
        let local_alias = materializer.initial_handle_object(3, 1).unwrap();
        assert_ne!(peer, provider);
        assert_eq!(local_alias, provider);
        assert_eq!(
            endpoint_authority.publication(provider),
            Err(KernelStatus::OperationDenied),
            "the provider is prepared but not live/published before its actual start"
        );

        materializer
            .stage_prepared_initial_handles(
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut audit_invocations,
            )
            .unwrap();
        materializer
            .commit_resident_receipts(&mut transaction)
            .unwrap();
        drop(transaction);
        acknowledge_exact_source(&mut ledger).unwrap();

        materializer
            .start_pm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                Deadline::new(1_001, 9),
            )
            .unwrap();
        let pm_ready = ledger
            .record_root_ready_from_lifecycle_with_wait(
                lifecycle.preflight_boot_root_ready(pm_process).unwrap(),
                ready_contracts[0],
                endpoint_authority.wait_core_mut(),
            )
            .unwrap();
        assert!(pm_ready.wakes().as_slice().is_empty());

        let mm_started = materializer
            .start_mm(
                &mut ledger,
                &mut lifecycle,
                &mut endpoint_authority,
                &mut publication_permits,
                &mut handoff,
                &mut memory_control,
                &mut machine_facets,
                &mut DeviceAuthority::<0, 0>::new(),
                &mut fault,
                &mut resident,
                mm_permit,
                Deadline::new(1_001, 9),
                &mut new_boot_start_scratch::<1>(),
            )
            .unwrap();
        assert!(mm_started.wakes().as_slice().is_empty());
        let mut mm_ready_output = MaybeUninit::uninit();
        assert_eq!(
            materializer
                .commit_boot_memory_handoff_and_mm_ready_outcome(
                    &mut ledger,
                    &mut handoff,
                    &mut memory_control,
                    &mut FixtureBootMemoryImportGateway::new(),
                    lifecycle.preflight_boot_root_ready(mm_process).unwrap(),
                    &mut lifecycle,
                    &mut resident_gateway,
                    &mut resident,
                    endpoint_authority.wait_core_mut(),
                    handoff_object,
                    ready_contracts[1],
                    &mut mm_ready_output,
                )
                .unwrap(),
            BootMaterializerCommitOutcome::Committed
        );
        assert!(unsafe { mm_ready_output.assume_init_ref() }
            .wakes()
            .as_slice()
            .is_empty());

        // Start Root2's original local Package provider and record Ready before touching Root3.
        let mut device_operations = ledger.issue_device_gateway_operations().unwrap();
        let mut provider_gateway = DeviceGatewaySession::new(FixtureNoopDeviceGateway);
        let (provider_started, provider_device_started) = start_post_mm_root(
            &mut ledger,
            &mut lifecycle,
            &mut endpoint_authority,
            &mut publication_permits,
            &mut handoff,
            &mut audit_invocations,
            &mut machine_facets,
            &mut DeviceAuthority::<0, 0>::new(),
            &mut fault,
            &mut resident,
            &mut device_operations,
            &mut provider_gateway,
            pm_process,
            provider_permit,
            Deadline::new(1_001, 9),
            &mut new_boot_start_scratch::<1>(),
        )
        .unwrap();
        assert!(!provider_device_started);
        assert_eq!(provider_started.value().process, provider_process);
        assert!(endpoint_authority.publication(provider).is_ok());
        let provider_ready = ledger
            .record_root_ready_from_lifecycle_with_wait(
                lifecycle
                    .preflight_boot_root_ready(provider_process)
                    .unwrap(),
                ready_contracts[2],
                endpoint_authority.wait_core_mut(),
            )
            .unwrap();
        assert!(provider_ready.wakes().as_slice().is_empty());

        let peer_handle = RawHandle::new(0, 1, HandleType::Endpoint).unwrap();
        let mut request = shared::kernel_abi::CapInvokeRequest {
            target: peer_handle,
            control: shared::kernel_abi::CapInvokeControl::new(
                shared::package_catalog_service::DESCRIBE_CATALOG,
                shared::kernel_abi::InvokeMode::Start,
                0,
                1,
            )
            .unwrap(),
            deadline: shared::kernel_abi::AbsoluteDeadline {
                ticks: 1_001,
                clock_epoch: 9,
                reserved: 0,
            },
            inline_words: [0; 2],
            descriptor: RawHandle::INVALID,
        };
        if matches!(
            action,
            FourRootConsumerAction::CheckPeerSourceEligibility { .. }
        ) {
            drop(endpoint_authority);
            let table = lifecycle.handles(consumer_process).unwrap().snapshot_id();
            let stamp = endpoint_arena.current_revocation(peer).unwrap();
            assert_eq!(
                ledger.preflight_local_workspace_peer_source(
                    &*lifecycle,
                    &endpoint_arena,
                    Some(instance),
                    consumer_process,
                    request,
                ),
                Err(KernelStatus::OperationDenied),
                "staged capability does not make its owner Live"
            );
            assert_eq!(
                lifecycle.handles(consumer_process).unwrap().snapshot_id(),
                table
            );
            assert_eq!(endpoint_arena.current_revocation(peer), Ok(stamp));
            endpoint_authority = EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
        }

        match action {
            FourRootConsumerAction::StartAndCheckPeerRoute
            | FourRootConsumerAction::CheckPeerSourceEligibility { .. } => {
                let (consumer_started, consumer_device_started) = start_post_mm_root(
                    &mut ledger,
                    &mut lifecycle,
                    &mut endpoint_authority,
                    &mut publication_permits,
                    &mut handoff,
                    &mut audit_invocations,
                    &mut machine_facets,
                    &mut DeviceAuthority::<0, 0>::new(),
                    &mut fault,
                    &mut resident,
                    &mut device_operations,
                    &mut provider_gateway,
                    pm_process,
                    consumer_permit,
                    Deadline::new(1_001, 9),
                    &mut new_boot_start_scratch::<1>(),
                )
                .unwrap();
                assert!(!consumer_device_started);
                assert_eq!(consumer_started.value().process, consumer_process);
                if matches!(
                    action,
                    FourRootConsumerAction::CheckPeerSourceEligibility { .. }
                ) {
                    drop(endpoint_authority);
                    let start = lifecycle.start_fact(consumer_process).unwrap();
                    let table = lifecycle.handles(consumer_process).unwrap().snapshot_id();
                    let capability = *lifecycle
                        .handles(consumer_process)
                        .unwrap()
                        .resolve(
                            peer_handle,
                            HandleType::Endpoint,
                            crate::endpoint::ENDPOINT_INVOKE,
                        )
                        .unwrap();
                    request.deadline = shared::kernel_abi::AbsoluteDeadline {
                        ticks: capability.grant.bounds.deadline.ticks,
                        clock_epoch: capability.grant.bounds.deadline.clock_epoch,
                        reserved: 0,
                    };
                    let stamp = endpoint_arena.current_revocation(peer).unwrap();
                    let provider_wait = endpoint_arena
                        .resolve_wait_source(
                            provider,
                            security::Rights::from_bits(
                                shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE
                                    | shared::kernel_abi::ENDPOINT_RIGHT_WAIT_RECEIVE,
                            ),
                            crate::endpoint::ENDPOINT_REQUEST_AVAILABLE,
                        )
                        .unwrap();
                    let wait_snapshot = endpoint_waits.source_snapshot(provider_wait).unwrap();
                    let registrations = endpoint_waits.registration_count();
                    let health = ledger.health().unwrap();
                    assert_eq!(health.ready_mask, 0b0111);
                    let intent = ledger
                        .preflight_local_workspace_peer_source(
                            &*lifecycle,
                            &endpoint_arena,
                            Some(instance),
                            consumer_process,
                            request,
                        )
                        .unwrap()
                        .unwrap();
                    assert_eq!(
                        intent.interface_id,
                        shared::package_catalog_service::INTERFACE_ID
                    );
                    assert_eq!(
                        intent.source_kind,
                        BootHandleSourceKind::M1SystemEndpointClient
                    );
                    for wrong in [
                        shared::local_workspace_channel::KernelInstance {
                            workspace_id: instance.workspace_id + 1,
                            ..instance
                        },
                        shared::local_workspace_channel::KernelInstance {
                            workspace_generation: instance.workspace_generation + 1,
                            ..instance
                        },
                        shared::local_workspace_channel::KernelInstance {
                            kernel_generation: instance.kernel_generation + 1,
                            ..instance
                        },
                        shared::local_workspace_channel::KernelInstance {
                            kernel_revision: [0xFE; 32],
                            ..instance
                        },
                    ] {
                        assert_eq!(
                            ledger.preflight_local_workspace_peer_source(
                                &*lifecycle,
                                &endpoint_arena,
                                Some(wrong),
                                consumer_process,
                                request,
                            ),
                            Err(KernelStatus::StalePermit)
                        );
                    }
                    assert_eq!(
                        ledger.preflight_local_workspace_peer_source(
                            &*lifecycle,
                            &endpoint_arena,
                            None,
                            consumer_process,
                            request,
                        ),
                        Err(KernelStatus::StalePermit)
                    );
                    for operation in [0, 3, u32::MAX] {
                        let wrong = shared::kernel_abi::CapInvokeRequest {
                            control: shared::kernel_abi::CapInvokeControl::new(
                                shared::kernel_abi::OperationId(operation),
                                shared::kernel_abi::InvokeMode::Start,
                                0,
                                1,
                            )
                            .unwrap(),
                            ..request
                        };
                        assert_eq!(
                            ledger.preflight_local_workspace_peer_source(
                                &*lifecycle,
                                &endpoint_arena,
                                Some(instance),
                                consumer_process,
                                wrong,
                            ),
                            Err(KernelStatus::UnsupportedOperation)
                        );
                    }
                    let read = shared::kernel_abi::CapInvokeRequest {
                        control: shared::kernel_abi::CapInvokeControl::new(
                            shared::package_catalog_service::READ_CATALOG_RANGE,
                            shared::kernel_abi::InvokeMode::Start,
                            0,
                            1,
                        )
                        .unwrap(),
                        ..request
                    };
                    assert_eq!(
                        ledger.preflight_local_workspace_peer_source(
                            &*lifecycle,
                            &endpoint_arena,
                            Some(instance),
                            consumer_process,
                            read,
                        ),
                        if operation_mask & 2 != 0 {
                            Ok(Some(intent))
                        } else {
                            Err(KernelStatus::UnsupportedOperation)
                        }
                    );
                    let stale = shared::kernel_abi::CapInvokeRequest {
                        target: RawHandle::new(0, 2, HandleType::Endpoint).unwrap(),
                        ..request
                    };
                    assert_eq!(
                        ledger.preflight_local_workspace_peer_source(
                            &*lifecycle,
                            &endpoint_arena,
                            Some(instance),
                            consumer_process,
                            stale,
                        ),
                        Err(KernelStatus::StaleHandle)
                    );
                    for (deadline, expected) in [
                        (
                            shared::kernel_abi::AbsoluteDeadline {
                                ticks: request.deadline.ticks + 1,
                                ..request.deadline
                            },
                            KernelStatus::DeadlineExceeded,
                        ),
                        (
                            shared::kernel_abi::AbsoluteDeadline {
                                clock_epoch: request.deadline.clock_epoch + 1,
                                ..request.deadline
                            },
                            KernelStatus::ClockEpochMismatch,
                        ),
                    ] {
                        assert_eq!(
                            ledger.preflight_local_workspace_peer_source(
                                &*lifecycle,
                                &endpoint_arena,
                                Some(instance),
                                consumer_process,
                                shared::kernel_abi::CapInvokeRequest {
                                    deadline,
                                    ..request
                                },
                            ),
                            Err(expected)
                        );
                    }
                    let send = shared::kernel_abi::CapInvokeRequest {
                        control: shared::kernel_abi::CapInvokeControl::new(
                            shared::package_catalog_service::DESCRIBE_CATALOG,
                            shared::kernel_abi::InvokeMode::Send,
                            0,
                            1,
                        )
                        .unwrap(),
                        ..request
                    };
                    assert_eq!(
                        ledger.preflight_local_workspace_peer_source(
                            &*lifecycle,
                            &endpoint_arena,
                            Some(instance),
                            consumer_process,
                            send,
                        ),
                        Err(KernelStatus::UnsupportedOperation)
                    );
                    assert_eq!(
                        endpoint_arena.boot_peer_source_intent(
                            peer,
                            start,
                            2,
                            peer_plan_digest,
                            request.control.operation(),
                        ),
                        Err(KernelStatus::StalePermit)
                    );
                    assert_eq!(
                        endpoint_arena.boot_peer_source_intent(
                            peer,
                            start,
                            3,
                            [0xFE; 32],
                            request.control.operation(),
                        ),
                        Err(KernelStatus::StalePermit)
                    );
                    assert_eq!(
                        endpoint_arena.boot_peer_source_intent(
                            peer,
                            lifecycle.start_fact(provider_process).unwrap(),
                            3,
                            peer_plan_digest,
                            request.control.operation(),
                        ),
                        Err(KernelStatus::StalePermit)
                    );
                    // An actual local provider remains on its original route, even with no
                    // peer instance metadata. No foreign provider identity is reconstructed.
                    assert_eq!(
                        ledger.preflight_local_workspace_peer_source(
                            &*lifecycle,
                            &endpoint_arena,
                            None,
                            consumer_process,
                            shared::kernel_abi::CapInvokeRequest {
                                target: RawHandle::new(1, 1, HandleType::Endpoint).unwrap(),
                                ..request
                            },
                        ),
                        Ok(None)
                    );
                    assert_eq!(
                        lifecycle.handles(consumer_process).unwrap().snapshot_id(),
                        table
                    );
                    assert_eq!(
                        *lifecycle
                            .handles(consumer_process)
                            .unwrap()
                            .resolve(
                                peer_handle,
                                HandleType::Endpoint,
                                crate::endpoint::ENDPOINT_INVOKE,
                            )
                            .unwrap(),
                        capability
                    );
                    assert_eq!(endpoint_arena.current_revocation(peer), Ok(stamp));
                    assert_eq!(ledger.health(), Some(health));
                    let mut bounds = capability.grant.bounds;
                    bounds.operation_budget_ceiling = 1;
                    lifecycle
                        .live_handles(consumer_process)
                        .unwrap()
                        .restrict(peer_handle, bounds)
                        .unwrap();
                    assert_eq!(
                        ledger.preflight_local_workspace_peer_source(
                            &*lifecycle,
                            &endpoint_arena,
                            Some(instance),
                            consumer_process,
                            request,
                        ),
                        Ok(Some(intent))
                    );
                    bounds.operation_budget_ceiling = 0;
                    lifecycle
                        .live_handles(consumer_process)
                        .unwrap()
                        .restrict(peer_handle, bounds)
                        .unwrap();
                    let denied_table = lifecycle.handles(consumer_process).unwrap().snapshot_id();
                    assert_eq!(
                        ledger.preflight_local_workspace_peer_source(
                            &*lifecycle,
                            &endpoint_arena,
                            Some(instance),
                            consumer_process,
                            request,
                        ),
                        Err(KernelStatus::OperationDenied)
                    );
                    assert_eq!(
                        lifecycle.handles(consumer_process).unwrap().snapshot_id(),
                        denied_table
                    );
                    assert_eq!(endpoint_arena.current_revocation(peer), Ok(stamp));
                    assert_eq!(ledger.health(), Some(health));
                    assert_eq!(
                        endpoint_waits.source_snapshot(provider_wait),
                        Ok(wait_snapshot)
                    );
                    assert_eq!(endpoint_waits.registration_count(), registrations);
                    bounds.rights = security::Rights::NONE;
                    lifecycle
                        .live_handles(consumer_process)
                        .unwrap()
                        .restrict(peer_handle, bounds)
                        .unwrap();
                    let denied_table = lifecycle.handles(consumer_process).unwrap().snapshot_id();
                    assert_eq!(
                        ledger.preflight_local_workspace_peer_source(
                            &*lifecycle,
                            &endpoint_arena,
                            Some(instance),
                            consumer_process,
                            request,
                        ),
                        Err(KernelStatus::OperationDenied)
                    );
                    assert_eq!(
                        lifecycle.handles(consumer_process).unwrap().snapshot_id(),
                        denied_table
                    );
                    endpoint_authority =
                        EndpointAuthority::new(&mut endpoint_arena, &mut endpoint_waits);
                }
                let consumer_ready = ledger
                    .record_root_ready_from_lifecycle_with_wait(
                        lifecycle
                            .preflight_boot_root_ready(consumer_process)
                            .unwrap(),
                        ready_contracts[3],
                        endpoint_authority.wait_core_mut(),
                    )
                    .unwrap();
                assert!(consumer_ready.wakes().as_slice().is_empty());
                assert_eq!(ledger.health().unwrap().ready_mask, 0b1111);
                assert!(lifecycle.sealed_caller(consumer_process).is_ok());
                assert!(endpoint_authority.current_revocation(peer).is_ok());
                assert_eq!(
                    endpoint_authority.is_boot_provider(peer, consumer_process),
                    Ok(false)
                );
                // The typed peer observation is not a locally published Endpoint or route.
                assert_eq!(
                    endpoint_authority.route(peer),
                    Err(KernelStatus::OperationDenied)
                );
                assert!(endpoint_authority.publication(local_alias).is_ok());
            }
            FourRootConsumerAction::AbandonUnstartedConsumer => {
                let abandoned = abandon_post_mm_root(
                    &mut ledger,
                    &mut lifecycle,
                    &mut endpoint_authority,
                    &mut publication_permits,
                    &mut handoff,
                    &mut audit_invocations,
                    &mut machine_facets,
                    &mut DeviceAuthority::<0, 0>::new(),
                    &mut fault,
                    &mut resident,
                    pm_process,
                    consumer_permit,
                    &mut new_boot_start_scratch::<1>(),
                )
                .unwrap();
                assert_eq!(abandoned.value().cause, TerminationCause::StartFailed);
                assert_eq!(
                    endpoint_authority.current_revocation(peer),
                    Err(KernelStatus::StaleHandle)
                );
                assert!(endpoint_authority.publication(provider).is_ok());
            }
            FourRootConsumerAction::PmTerminationWithConsumerPending => {
                let pm_thread = lifecycle.start_fact(pm_process).unwrap().thread;
                endpoint_authority
                    .wait_core_mut()
                    .bind_thread(ThreadKey::new(pm_thread.slot, pm_thread.generation).unwrap())
                    .unwrap();
                let terminated = terminate_boot_pm(
                    &mut ledger,
                    &mut lifecycle,
                    &mut endpoint_authority,
                    &mut publication_permits,
                    &mut handoff,
                    &mut audit_invocations,
                    &mut memory_control,
                    &mut machine_facets,
                    &mut DeviceAuthority::<0, 0>::new(),
                    &mut fault,
                    &mut resident,
                    pm_process,
                    ExitOperationId::new(0xB3).unwrap(),
                    TerminationCause::ExitDeclared,
                    TerminationActor::ProcessSelf,
                    0xB3,
                )
                .unwrap();
                assert_eq!(terminated.value().process, pm_process);
                assert_eq!(
                    endpoint_authority.current_revocation(peer),
                    Err(KernelStatus::StaleHandle)
                );
                // PM loss sweeps pending children. The already Live provider remains owned by
                // its original lifecycle/D90; this test must not assert a foreign provider close.
                assert!(endpoint_authority.publication(provider).is_ok());
                assert_eq!(
                    lifecycle.process_lifecycle(provider_process),
                    Ok(ProcessLifecycle::Live)
                );
                assert_eq!(
                    lifecycle.process_lifecycle(consumer_process),
                    Ok(ProcessLifecycle::ExitPending)
                );
            }
        }
        drop(ManuallyDrop::into_inner(materializer));
    }

    #[test]
    #[cfg(feature = "c4-memory-import")]
    fn four_root_peer_source_eligibility_joins_live_owner_before_source_ready_without_effects() {
        four_root_peer_after_mm_ready(FourRootConsumerAction::CheckPeerSourceEligibility {
            operation_mask: 3,
        });
    }

    #[test]
    #[cfg(feature = "c4-memory-import")]
    fn four_root_peer_source_eligibility_honors_machine_approved_operation_subset() {
        four_root_peer_after_mm_ready(FourRootConsumerAction::CheckPeerSourceEligibility {
            operation_mask: 1,
        });
    }

    #[test]
    #[cfg(feature = "c4-memory-import")]
    fn four_root_peer_import_starts_after_original_provider_ready_but_remains_unroutable() {
        four_root_peer_after_mm_ready(FourRootConsumerAction::StartAndCheckPeerRoute);
    }

    #[test]
    #[cfg(feature = "c4-memory-import")]
    fn four_root_unstarted_peer_import_can_be_abandoned_after_mm_ready() {
        four_root_peer_after_mm_ready(FourRootConsumerAction::AbandonUnstartedConsumer);
    }

    #[test]
    #[cfg(feature = "c4-memory-import")]
    fn four_root_pending_peer_import_is_swept_by_pm_termination() {
        four_root_peer_after_mm_ready(FourRootConsumerAction::PmTerminationWithConsumerPending);
    }

    mod system_issuer_tests {
        use super::*;
        include!("boot_generation_system_issuer_tests.rs");
    }
}
