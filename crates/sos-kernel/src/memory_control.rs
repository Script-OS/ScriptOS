//! SYSTEM MM 的 generation-local runtime memory-control authority（D127）。
//!
//! `MemoryControl` 与一次性 `BootMemoryHandoff` 是两个对象。materializer 只铸造并把它
//! staging 到 exact MM initial table；在 MM Ready 联合提交前，它始终是 `Prepared`，
//! 不能授权任何运行期 mutation。普通 capability retain/transfer/meta Close 均不能推进
//! 该状态机。

use security::{Deadline, GrantBounds, GrantCeiling, RevocationStamp, Rights};
use shared::{
    boot_bundle::MAX_BOOT_ROOTS,
    boot_memory_import::{BootMemoryImportBulkWindowRecord, BootMemoryImportIdentity},
    boot_policy::{
        MachineBulkBufferMode, MachineBulkBufferWindowProfile, MachineDriverDmaWindowProfile,
    },
    boot_root::MAX_ROOT_IMAGE_MAPPINGS,
    device_gateway::PinnedDmaKind,
    entropy_source::{
        ENTROPY_SOURCE_INTERFACE_ID, ENTROPY_SOURCE_INTERFACE_REVISION,
        ENTROPY_SOURCE_OPERATION_SET_ID,
    },
    kernel_abi::{
        BulkBufferProfileKey, CapInvokeRequest, HandleType, InvokeMode, KernelStatus,
        MemoryControlAddressSpaceIdentity, MemoryControlDeviceLayoutRequest,
        MemoryControlPublishBulkBufferWindowRequest, MemoryControlPublishPinnedDmaWindowRequest,
        OperationId, RawHandle, TrapResultWords, MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS,
        MEMORY_CONTROL_OPERATION_ACKNOWLEDGE_DEVICE_LAYOUT_RELEASE,
        MEMORY_CONTROL_OPERATION_CANCEL_DEVICE_LAYOUT,
        MEMORY_CONTROL_OPERATION_OBSERVE_DEVICE_LAYOUT,
        MEMORY_CONTROL_OPERATION_PROJECT_DEVICE_LAYOUT,
        MEMORY_CONTROL_OPERATION_PUBLISH_BULK_BUFFER_WINDOW,
        MEMORY_CONTROL_OPERATION_PUBLISH_PINNED_DMA_WINDOW,
        MEMORY_CONTROL_PROJECT_DESCRIPTOR_WORDS,
        MEMORY_CONTROL_PUBLISH_BULK_BUFFER_WINDOW_DESCRIPTOR_WORDS,
        MEMORY_CONTROL_PUBLISH_PINNED_DMA_WINDOW_DESCRIPTOR_WORDS,
        MEMORY_CONTROL_RESERVATION_DESCRIPTOR_WORDS,
        MEMORY_CONTROL_RIGHT_ACKNOWLEDGE_DEVICE_LAYOUT_RELEASE,
        MEMORY_CONTROL_RIGHT_CANCEL_DEVICE_LAYOUT, MEMORY_CONTROL_RIGHT_OBSERVE_DEVICE_LAYOUT,
        MEMORY_CONTROL_RIGHT_PROJECT_DEVICE_LAYOUT,
        MEMORY_CONTROL_RIGHT_PUBLISH_BULK_BUFFER_WINDOW,
        MEMORY_CONTROL_RIGHT_PUBLISH_PINNED_DMA_WINDOW,
    },
    memory_security::MemorySecurityClass,
    system_boot::{
        C3_ENTROPY_ROOT_INDEX, C3_RNG_DRIVER_ROOT_INDEX, C3_ROOT_ROLE_IDS,
        ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS, ENTROPY_SOURCE_BULK_MODE,
        ENTROPY_SOURCE_BULK_OPERATION_BUDGET, ENTROPY_SOURCE_BULK_PAGE_COUNT,
        ENTROPY_SOURCE_BULK_PROFILE_KEY, ENTROPY_SOURCE_CLIENT_SLOT,
    },
};

use crate::{
    boot_generation::{
        bulk_buffer_window_policy_projection_digest, driver_dma_window_policy_projection_digest,
        BootRootBlueprint, BootRootMaterializationSource,
    },
    boot_generation_ledger::BootGenerationLedger,
    boot_memory_handoff::BootMemoryHandoffArmedFact,
    capability::{
        map_grant_use_error, HandleTable, HandleTableSnapshotId, ObjectAccess, ObjectRef,
        BUFFER_BIND_DMA, BUFFER_READ, BUFFER_READ_WRITE,
    },
    device::{MmDmaPinPlan, DEVICE_BIND_DMA},
    device_gateway::{DeviceGatewayTransport, DeviceGenerationOwnerSlot, DmaControlPageAccess},
    endpoint::{EndpointAuthority, ENDPOINT_INVOKE},
    fault::{
        FaultDispatchAuthority, ResidentPageAuthority, ResidentPageSource,
        MAX_RESIDENT_DMA_PIN_PAGES,
    },
    lifecycle::{
        AddressSpaceId, BootGenerationId, ExecutionSubject, LifecycleEpoch,
        OrdinaryCreatorOperation, PageShareMode, PermitIssuer, ProcessHandleTableAccess,
        ProcessPublicationAccess, RootRoleId, StartCommitAuthority, StartFact, TerminationCause,
        TerminationFact, MAX_BULK_BUFFER_MAPPING_PAGES, ORDINARY_CREATOR_OPERATION_CAPACITY,
    },
    objects::ObjectAuthority,
};

#[cfg(feature = "c4-memory-import")]
#[path = "memory_control_anonymous.rs"]
mod anonymous;
#[cfg(all(test, feature = "c4-memory-import"))]
pub(crate) use anonymous::tests::probe_ordinary_namespace_interleaving;
#[cfg(all(test, feature = "c4-memory-import"))]
pub(crate) use anonymous::tests::{seed_ordinary_namespace_replay_prefix,replay_ordinary_namespace_prefix};
#[cfg(feature = "c4-memory-import")]
#[path = "memory_control_initial_stack.rs"]
pub(crate) mod initial_stack;
#[cfg(feature = "c4-memory-import")]
#[path = "memory_control_ordinary_output.rs"]
pub(crate) mod ordinary_output;
#[cfg(feature = "c4-memory-import")]
#[path = "memory_control_ordinary_private.rs"]
pub(crate) mod ordinary_private;
#[cfg(feature = "c4-memory-import")]
pub(crate) use initial_stack::{OrdinaryInitialStackSpec, OrdinaryInitialStackPage,
    OrdinaryInitialStackBackingReceipt, OrdinaryInitialStackStep};
#[cfg(all(test, feature = "c4-memory-import"))]
pub(crate) use anonymous::tests::{
    assert_unknown_memory_survives_binding_query, committed_fault_fixture, committed_fixture,
    committed_fixture_with_fault, committed_secret_input_fixture, transact_with_exchange,
    track_secret_bulk_publication, secret_bulk_publication_state,
};
#[cfg(feature = "c4-memory-import")]
pub(crate) use anonymous::CommittedAnonymousPage;
#[cfg(feature = "c4-memory-import")]
use anonymous::{AnonymousImportBinding, AnonymousOperation, ANONYMOUS_OPERATION_CAPACITY};
use crate::capability::hash_object_ref;
use shared::wire::digest_is_zero;

const MEMORY_CONTROL_SLOT: u32 = 0;
const MEMORY_CONTROL_REVOCATION_AUTHORITY: u64 = 0x534f_534d_454d_4354;
pub(crate) const MAX_MEMORY_CONTROL_BULK_PROFILES: usize = MAX_BOOT_ROOTS * MAX_ROOT_IMAGE_MAPPINGS
    + shared::boot_policy::MAX_ORDINARY_BULK_WINDOW_PROFILES;
pub(crate) const MAX_MEMORY_CONTROL_DMA_PROFILES: usize = MAX_BOOT_ROOTS * MAX_ROOT_IMAGE_MAPPINGS;
const MEMORY_CONTROL_BULK_PROFILE_DIGEST_DOMAIN: &[u8] =
    b"ScriptOS MemoryControl runtime bulk profiles v2\0";
const MEMORY_CONTROL_DMA_PROFILE_DIGEST_DOMAIN: &[u8] =
    b"ScriptOS MemoryControl runtime DMA profiles v2\0";

/// One complete DMA policy entry bound to the exact initial Device object while the boot source
/// is still live. The key is only a selector after activation; neither SYSTEM MM nor a runtime
/// policy callback may replace this binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MemoryControlDmaProfileBinding {
    owner_root_index: u32,
    profile: MachineDriverDmaWindowProfile,
    policy_set_digest: [u8; 32],
    device: ObjectRef,
    security_class: MemorySecurityClass,
}

impl MemoryControlDmaProfileBinding {
    pub(crate) fn from_materializer(
        root: BootRootMaterializationSource<'_>,
        profile: MachineDriverDmaWindowProfile,
        device: ObjectRef,
    ) -> Option<Self> {
        let owner_root_index = root.blueprint.root_index;
        let count = root.blueprint.driver_dma_window_count() as usize;
        let policy_set_digest = root.blueprint.driver_dma_window_policy_digest();
        if count == 0
            || driver_dma_window_policy_projection_digest(&root.driver_dma_window_profiles, count)
                != Some(policy_set_digest)
            || root.root_role_id != root.blueprint.role.raw()
            || !root.driver_dma_window_profiles[..count].contains(&Some(profile))
            || !crate::boot_generation::driver_dma_windows_match_root(
                owner_root_index,
                root.root_role_id,
                root.blueprint.entry_contract,
                root.image_plan,
                &[profile],
            )
            || owner_root_index >= MAX_BOOT_ROOTS as u32
            || profile.profile_key.raw() == 0
            || profile.mapping_index >= MAX_ROOT_IMAGE_MAPPINGS as u32
            || profile.page_count == 0
            || profile.page_count as usize > MAX_RESIDENT_DMA_PIN_PAGES
            || profile.kind != PinnedDmaKind::DriverPrivateBounce
            || profile.buffer_operation_budget == 0
            || profile.buffer_deadline_window_ticks == 0
            || digest_is_zero(&policy_set_digest)
            || device.kind != HandleType::Device
            || device.generation == 0
        {
            return None;
        }
        let security_class = root
            .image_plan
            .mapping(profile.mapping_index as usize)
            .ok()?
            .security_class;
        if security_class == MemorySecurityClass::SystemSecret && count != 1 {
            return None;
        }
        Some(Self {
            owner_root_index,
            profile,
            policy_set_digest,
            device,
            security_class,
        })
    }

    pub(crate) const fn security_class(self) -> MemorySecurityClass {
        self.security_class
    }

    pub(crate) const fn owner_root_index(self) -> u32 {
        self.owner_root_index
    }

    pub(crate) const fn profile_key(self) -> u64 {
        self.profile.profile_key.raw()
    }

    pub(crate) const fn profile(self) -> MachineDriverDmaWindowProfile {
        self.profile
    }

    pub(crate) const fn policy_set_digest(self) -> [u8; 32] {
        self.policy_set_digest
    }

    pub(crate) const fn device(self) -> ObjectRef {
        self.device
    }
}

/// Derived under the original MemoryControl mutation gate; this owns no resource.
pub(crate) struct ResolvedBulkWindow {
    pub(crate) generation: BootGenerationId,
    pub(crate) request_id: u64,
    pub(crate) profile_key: BulkBufferProfileKey,
    pub(crate) profile_index: Option<usize>,
    pub(crate) published_request_id: Option<u64>,
    pub(crate) operation_budget: u64,
    pub(crate) deadline_window_ticks: u64,
    pub(crate) owner_start: StartFact,
    pub(crate) owner_mapping: crate::lifecycle::MappingRecord,
    pub(crate) endpoint: ObjectRef,
    pub(crate) route: crate::endpoint::EndpointRoute,
    pub(crate) provider_start: StartFact,
    pub(crate) provider_reservation: shared::kernel_abi::VirtualLayoutReservationId,
    pub(crate) provider_mapping: crate::lifecycle::MappingRecord,
    pub(crate) mode: PageShareMode,
    #[cfg(feature = "c4-memory-import")]
    pub(crate) anonymous_source: Option<anonymous::CommittedAnonymousPage>,
}

/// Runtime owner of one complete verified bulk profile. The MM-visible import record is only a
/// projection: before the materializer retires it moves the normalized typed policy, its complete
/// per-root set digest and the exact initial Endpoint ObjectRef into this one Prepared journal.
/// The binding never crosses Native ABI or becomes a capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MemoryControlBulkProfileBinding {
    BootRoot(MemoryControlBootBulkProfileBinding),
    Ordinary {
        profile: shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile,
        publication: Option<OrdinaryBulkPublication>,
        last_request_id: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryBulkPublication {
    request_id: u64,
    owner: ObjectRef,
    owner_address_space: AddressSpaceId,
    endpoint: ObjectRef,
    buffer: ObjectRef,
    reservation: Option<shared::kernel_abi::VirtualLayoutReservationId>,
    #[cfg(feature = "c4-memory-import")]
    anonymous_source: Option<crate::fault::AnonymousResidentPageIdentity>,
    projection_closed: bool,
    physical_close_operation: Option<u64>,
}

impl OrdinaryBulkPublication {
    fn matches(self, request_id: u64, owner: StartFact, endpoint: ObjectRef) -> bool {
        self.request_id == request_id && self.owner == owner.process
            && self.owner_address_space == owner.address_space && self.endpoint == endpoint
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MemoryControlBootBulkProfileBinding {
    owner_root_index: u32,
    profile: MachineBulkBufferWindowProfile,
    policy_set_digest: [u8; 32],
    endpoint: ObjectRef,
    // Generation-local publication fact; it survives source Close and Buffer reclamation.
    published_request_id: Option<u64>,
}

impl MemoryControlBulkProfileBinding {
    pub(crate) fn from_peer_materializer(
        owner_root_index: u32,
        profile: MachineBulkBufferWindowProfile,
        policy_set_digest: [u8; 32],
        endpoint: ObjectRef,
    ) -> Option<Self> {
        if owner_root_index >= MAX_BOOT_ROOTS as u32
            || endpoint.kind != HandleType::Endpoint
            || digest_is_zero(&policy_set_digest)
        {
            return None;
        }
        Some(Self::BootRoot(MemoryControlBootBulkProfileBinding {
            owner_root_index,
            profile,
            policy_set_digest,
            endpoint,
            published_request_id: None,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_materializer(
        record: BootMemoryImportBulkWindowRecord,
        owner_process: ObjectRef,
        owner_address_space: AddressSpaceId,
        endpoint: ObjectRef,
        provider_process: ObjectRef,
        provider_address_space: AddressSpaceId,
    ) -> Option<Self> {
        let owner_import = BootMemoryImportIdentity {
            slot: owner_address_space.slot,
            generation: owner_address_space.generation,
        };
        let provider_import = BootMemoryImportIdentity {
            slot: provider_address_space.slot,
            generation: provider_address_space.generation,
        };
        let profile_key = BulkBufferProfileKey::new(record.profile_key)?;
        let mode = match record.mode {
            x if x == MachineBulkBufferMode::ReadBorrowed as u8 => {
                MachineBulkBufferMode::ReadBorrowed
            }
            x if x == MachineBulkBufferMode::WriteTransferred as u8 => {
                MachineBulkBufferMode::WriteTransferred
            }
            _ => return None,
        };
        let profile = MachineBulkBufferWindowProfile {
            profile_key,
            owner_mapping_index: record.owner_mapping_index,
            endpoint_client_slot: record.endpoint_client_slot,
            page_count: record.page_count,
            mode,
            buffer_operation_budget: record.buffer_operation_budget,
            buffer_deadline_window_ticks: record.buffer_deadline_window_ticks,
        };
        if record.owner_root_index >= MAX_BOOT_ROOTS as u32
            || record.provider_root_index >= MAX_BOOT_ROOTS as u32
            || record.owner_root_index == record.provider_root_index
            || profile.owner_mapping_index >= MAX_ROOT_IMAGE_MAPPINGS as u32
            || profile.endpoint_client_slot as usize
                >= shared::boot_root::MAX_INITIAL_HANDLE_ENTRIES
            || profile.page_count == 0
            || profile.buffer_operation_budget == 0
            || profile.buffer_deadline_window_ticks == 0
            || record.owner_mapping_id == 0
            || owner_process.kind != HandleType::Process
            || provider_process.kind != HandleType::Process
            || endpoint.kind != HandleType::Endpoint
            || owner_process == provider_process
            || owner_address_space == provider_address_space
            || owner_address_space.generation == 0
            || provider_address_space.generation == 0
            || record.provider_address_space != provider_import
            || owner_import == provider_import
            || digest_is_zero(&record.policy_set_digest)
        {
            return None;
        }
        Some(Self::BootRoot(MemoryControlBootBulkProfileBinding {
            owner_root_index: record.owner_root_index,
            profile,
            policy_set_digest: record.policy_set_digest,
            endpoint,
            published_request_id: None,
        }))
    }

    pub(crate) const fn endpoint(self) -> ObjectRef {
        match self { Self::BootRoot(root) => root.endpoint,
            Self::Ordinary { .. } => unreachable!() }
    }

    pub(crate) const fn owner_root_index(self) -> u32 {
        match self { Self::BootRoot(root) => root.owner_root_index,
            Self::Ordinary { .. } => unreachable!() }
    }

    pub(crate) const fn profile_key(self) -> u64 {
        match self {
            Self::BootRoot(root) => root.profile.profile_key.raw(),
            Self::Ordinary { profile, .. } => profile.profile_key.raw(),
        }
    }

    pub(crate) const fn endpoint_client_slot(self) -> u32 {
        match self { Self::BootRoot(root) => root.profile.endpoint_client_slot,
            Self::Ordinary { .. } => unreachable!() }
    }

    pub(crate) const fn profile(self) -> MachineBulkBufferWindowProfile {
        match self { Self::BootRoot(root) => root.profile,
            Self::Ordinary { .. } => unreachable!() }
    }

    pub(crate) const fn policy_set_digest(self) -> [u8; 32] {
        match self { Self::BootRoot(root) => root.policy_set_digest,
            Self::Ordinary { .. } => unreachable!() }
    }

    pub(crate) const fn published_request_id(self) -> Option<u64> {
        match self {
            Self::BootRoot(root) => root.published_request_id,
            Self::Ordinary { publication, .. } => match publication {
                Some(published) => Some(published.request_id), None => None,
            },
        }
    }

    pub(crate) fn from_ordinary_machine_policy(
        profile: shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile,
    ) -> Option<Self> {
        profile.is_well_formed().then_some(Self::Ordinary { profile, publication: None, last_request_id: 0 })
    }

    fn sort_key(self) -> (u8, u32, [u8; 32], u16, u64) {
        match self {
            Self::BootRoot(root) => (0, root.owner_root_index, [0; 32], 0, root.profile.profile_key.raw()),
            Self::Ordinary { profile, .. } => (1, 0, profile.source_object_id, profile.instance, profile.profile_key.raw()),
        }
    }

    fn matches_boot_owner(self, root: u32) -> bool {
        matches!(self, Self::BootRoot(binding) if binding.owner_root_index == root)
    }

    fn commit_peer_publication(&mut self, request_id: u64) {
        let Self::BootRoot(root) = self else {
            unreachable!("peer publication resolved an exact boot profile")
        };
        assert_eq!(root.published_request_id, None);
        root.published_request_id = Some(request_id);
    }

    fn commit_publication(&mut self, request_id: u64, owner: StartFact, endpoint: ObjectRef,
        buffer: ObjectRef, reservation: Option<shared::kernel_abi::VirtualLayoutReservationId>,
        #[cfg(feature = "c4-memory-import")]
        anonymous_source: Option<crate::fault::AnonymousResidentPageIdentity>) {
        assert_eq!(self.published_request_id(), None);
        match self {
            Self::BootRoot(root) => root.published_request_id = Some(request_id),
            Self::Ordinary { publication, last_request_id, .. } => {
                assert!(request_id > *last_request_id);
                *last_request_id = request_id;
                // A Process generation has one immutable Live StartFact. Resolve rejoins that
                // fact and its original consumed NamespaceBirth before consulting this journal.
                *publication = Some(OrdinaryBulkPublication { request_id, owner: owner.process,
                    owner_address_space: owner.address_space, endpoint, buffer, reservation,
                    #[cfg(feature = "c4-memory-import")] anonymous_source, projection_closed: false, physical_close_operation: None });
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MemoryControlPhase {
    Vacant,
    Minted,
    Prepared,
    Active,
    Revoking,
    Retired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MemoryControlBinding {
    generation: BootGenerationId,
    root_index: u32,
    mm_role: RootRoleId,
    mm_process: ObjectRef,
    prepared_lifecycle_epoch: LifecycleEpoch,
    address_space: AddressSpaceId,
    registry_digest: [u8; 32],
    dma_profile_count: usize,
    bulk_profile_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MemoryControlSlot {
    Vacant {
        next_generation: u32,
    },
    Minted {
        object_generation: u32,
        binding: MemoryControlBinding,
    },
    Prepared {
        object_generation: u32,
        binding: MemoryControlBinding,
        initial_handle_table: HandleTableSnapshotId,
    },
    Active {
        object_generation: u32,
        binding: MemoryControlBinding,
        initial_handle_table: HandleTableSnapshotId,
        start: StartFact,
        control_epoch: u64,
        dma_profile_digest: [u8; 32],
        bulk_profile_digest: [u8; 32],
    },
    Revoking {
        object_generation: u32,
        binding: MemoryControlBinding,
        initial_handle_table: HandleTableSnapshotId,
        start: StartFact,
        control_epoch: u64,
        dma_profile_digest: [u8; 32],
        bulk_profile_digest: [u8; 32],
    },
    Retired,
}

/// Ready 联合门使用的 effect-free activation plan。它只证明 exact Prepared object、
/// initial table、Live StartFact 与 imported registry 是同一 MM root 的事实。
#[must_use = "a prepared MemoryControl activation must commit in the same Ready mutation gate"]
pub(crate) struct PreparedMemoryControlActivation {
    object: ObjectRef,
    object_generation: u32,
    binding: MemoryControlBinding,
    initial_handle_table: HandleTableSnapshotId,
    start: StartFact,
    control_epoch: u64,
    dma_profile_count: usize,
    dma_profile_digest: [u8; 32],
    bulk_profile_count: usize,
    bulk_profile_digest: [u8; 32],
}

impl PreparedMemoryControlActivation {
    pub(crate) const fn expected_fact(&self) -> ActiveMemoryControlFact {
        active_fact(
            self.object,
            self.binding,
            self.initial_handle_table,
            self.start,
            self.control_epoch,
            self.dma_profile_digest,
            self.bulk_profile_digest,
        )
    }
}

/// Effect-free proof that an unstarted MM table owns the exact Prepared control object.
/// The reverse BootStaged table abort performs the reference release; this token verifies that
/// the generation-wide PM termination is not releasing an arbitrary type-20 handle.
#[must_use = "a prepared MemoryControl abort must be consumed after the table abort"]
pub(crate) struct PreparedMemoryControlAbort {
    object: ObjectRef,
    object_generation: u32,
}

/// Exact Active -> Revoking plan used only by the generation-aware MM D90 gate.
#[must_use = "MemoryControl revocation must commit before MM lifecycle freeze"]
pub(crate) struct PreparedMemoryControlRevocation {
    object: ObjectRef,
    object_generation: u32,
    binding: MemoryControlBinding,
    initial_handle_table: HandleTableSnapshotId,
    start: StartFact,
    control_epoch: u64,
    dma_profile_digest: [u8; 32],
    bulk_profile_digest: [u8; 32],
}

/// Authority-owned Active observation。它不是 capability；调用机制仍须从 current
/// process table 解析 exact MemoryControl handle，并逐次重查本事实。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ActiveMemoryControlFact {
    object: ObjectRef,
    generation: BootGenerationId,
    root_index: u32,
    mm_role: RootRoleId,
    start: StartFact,
    initial_handle_table: HandleTableSnapshotId,
    registry_digest: [u8; 32],
    control_epoch: u64,
    dma_profile_digest: [u8; 32],
    bulk_profile_digest: [u8; 32],
}

impl ActiveMemoryControlFact {
    pub(crate) const fn object(self) -> ObjectRef {
        self.object
    }

    pub(crate) const fn generation(self) -> BootGenerationId {
        self.generation
    }

    pub(crate) const fn root_index(self) -> u32 {
        self.root_index
    }

    pub(crate) const fn mm_role(self) -> RootRoleId {
        self.mm_role
    }

    pub(crate) const fn start(self) -> StartFact {
        self.start
    }

    pub(crate) const fn initial_handle_table(self) -> HandleTableSnapshotId {
        self.initial_handle_table
    }

    pub(crate) const fn registry_digest(self) -> [u8; 32] {
        self.registry_digest
    }

    pub(crate) const fn control_epoch(self) -> u64 {
        self.control_epoch
    }

    pub(crate) const fn dma_profile_digest(self) -> [u8; 32] {
        self.dma_profile_digest
    }

    pub(crate) const fn bulk_profile_digest(self) -> [u8; 32] {
        self.bulk_profile_digest
    }

    /// Corrupt copies of an actual authority fact only for negative owner tests. No copy is
    /// installed into an authority or used to manufacture a successful Ready receipt.
    #[cfg(test)]
    pub(crate) fn ordinary_execution_negative_facts_for_test(self) -> [Self; 6] {
        let mut wrong = [self; 6];
        wrong[0].object.generation += 1;
        wrong[1].control_epoch += 1;
        wrong[2].start.process.generation += 1;
        wrong[3].start.lifecycle_epoch = LifecycleEpoch::new(self.start.lifecycle_epoch.raw() + 1).unwrap();
        wrong[4].registry_digest[0] ^= 1;
        wrong[5].dma_profile_digest[0] ^= 1;
        wrong
    }
}

#[cfg(feature = "c4-memory-import")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OrdinaryInitialPageIntent {
    Private(ordinary_private::OrdinaryPrivatePageIntent),
    Output(ordinary_output::OrdinaryOutputPageIntent),
}

/// M1 保持一个 generation-local control slot；未来 MM replacement 仍必须推进 object
/// generation/ControlEpoch，不能把当前对象原地改绑。
pub struct MemoryControlAuthority {
    slot: MemoryControlSlot,
    pub(crate) ordinary_creator_operations:
        [Option<OrdinaryCreatorOperation>; ORDINARY_CREATOR_OPERATION_CAPACITY],
    pub(crate) next_ordinary_creator_key: u64,
    last_boot_generation: Option<BootGenerationId>,
    dma_profiles: [Option<MemoryControlDmaProfileBinding>; MAX_MEMORY_CONTROL_DMA_PROFILES],
    dma_profile_count: usize,
    bulk_profiles: [Option<MemoryControlBulkProfileBinding>; MAX_MEMORY_CONTROL_BULK_PROFILES],
    bulk_profile_count: usize,
    #[cfg(feature = "c4-memory-import")]
    anonymous_import: Option<AnonymousImportBinding>,
    #[cfg(feature = "c4-memory-import")]
    anonymous_operations: [Option<AnonymousOperation>; ANONYMOUS_OPERATION_CAPACITY],
    #[cfg(feature = "c4-memory-import")]
    ordinary_page_intent: Option<OrdinaryInitialPageIntent>,
    #[cfg(feature = "c4-memory-import")]
    ordinary_page_bytes: [u8; 4096],
}

impl MemoryControlAuthority {
    /// 在空状态构造 generation-local control slot。
    ///
    /// 构造函数公开只为了让 production kernel binary 物理持有该机制；所有状态转换
    /// 仍是 crate-private，只能由受信 boot/ready composite 到达。导出 Rust 类型不会
    /// 产生 Native ABI 调用路径。
    pub const fn new() -> Self {
        Self {
            slot: MemoryControlSlot::Vacant { next_generation: 1 },
            ordinary_creator_operations: [const { None }; ORDINARY_CREATOR_OPERATION_CAPACITY],
            next_ordinary_creator_key: 1,
            last_boot_generation: None,
            dma_profiles: [None; MAX_MEMORY_CONTROL_DMA_PROFILES],
            dma_profile_count: 0,
            bulk_profiles: [None; MAX_MEMORY_CONTROL_BULK_PROFILES],
            bulk_profile_count: 0,
            #[cfg(feature = "c4-memory-import")]
            anonymous_import: None,
            #[cfg(feature = "c4-memory-import")]
            anonymous_operations: [None; ANONYMOUS_OPERATION_CAPACITY],
            #[cfg(feature = "c4-memory-import")]
            ordinary_page_intent: None,
            #[cfg(feature = "c4-memory-import")]
            ordinary_page_bytes: [0; 4096],
        }
    }

    /// Initialize large bounded authority storage without constructing a second aggregate on the
    /// caller's stack. Production runtime storage and host tests share this single constructor.
    pub(crate) fn init_into(target: &mut core::mem::MaybeUninit<Self>) {
        let this = target.as_mut_ptr();
        // SAFETY: the exclusive MaybeUninit borrow proves every field is uninitialized and no
        // observer can access the aggregate until all field writes complete.
        unsafe {
            core::ptr::addr_of_mut!((*this).slot)
                .write(MemoryControlSlot::Vacant { next_generation: 1 });
            let creators = core::ptr::addr_of_mut!((*this).ordinary_creator_operations)
                .cast::<Option<OrdinaryCreatorOperation>>();
            for index in 0..ORDINARY_CREATOR_OPERATION_CAPACITY {
                creators.add(index).write(None);
            }
            core::ptr::addr_of_mut!((*this).next_ordinary_creator_key).write(1);
            core::ptr::addr_of_mut!((*this).last_boot_generation).write(None);
            let dma = core::ptr::addr_of_mut!((*this).dma_profiles)
                .cast::<Option<MemoryControlDmaProfileBinding>>();
            for index in 0..MAX_MEMORY_CONTROL_DMA_PROFILES {
                dma.add(index).write(None);
            }
            core::ptr::addr_of_mut!((*this).dma_profile_count).write(0);
            let bulk = core::ptr::addr_of_mut!((*this).bulk_profiles)
                .cast::<Option<MemoryControlBulkProfileBinding>>();
            for index in 0..MAX_MEMORY_CONTROL_BULK_PROFILES {
                bulk.add(index).write(None);
            }
            core::ptr::addr_of_mut!((*this).bulk_profile_count).write(0);
            #[cfg(feature = "c4-memory-import")]
            {
                core::ptr::addr_of_mut!((*this).anonymous_import).write(None);
                core::ptr::addr_of_mut!((*this).ordinary_page_intent).write(None);
                core::ptr::addr_of_mut!((*this).ordinary_page_bytes).cast::<u8>().write_bytes(0, 4096);
                let entries = core::ptr::addr_of_mut!((*this).anonymous_operations)
                    .cast::<Option<AnonymousOperation>>();
                for index in 0..ANONYMOUS_OPERATION_CAPACITY {
                    entries.add(index).write(None);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn mint(
        &mut self,
        generation: BootGenerationId,
        root_index: u32,
        mm_role: RootRoleId,
        mm_process: ObjectRef,
        prepared_lifecycle_epoch: LifecycleEpoch,
        address_space: AddressSpaceId,
        registry_digest: [u8; 32],
        dma_profile_count: usize,
        bulk_profile_count: usize,
    ) -> Result<ObjectRef, KernelStatus> {
        if mm_process.kind != HandleType::Process {
            return Err(KernelStatus::WrongHandleType);
        }
        if root_index >= MAX_BOOT_ROOTS as u32
            || mm_process.generation == 0
            || address_space.generation == 0
            || digest_is_zero(&registry_digest)
            || dma_profile_count > MAX_MEMORY_CONTROL_DMA_PROFILES
            || bulk_profile_count > MAX_MEMORY_CONTROL_BULK_PROFILES
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if self
            .last_boot_generation
            .is_some_and(|previous| generation.raw() <= previous.raw())
        {
            return Err(KernelStatus::StalePermit);
        }
        let object_generation = match self.slot {
            MemoryControlSlot::Vacant { next_generation } => next_generation,
            MemoryControlSlot::Minted { .. }
            | MemoryControlSlot::Prepared { .. }
            | MemoryControlSlot::Active { .. }
            | MemoryControlSlot::Revoking { .. }
            | MemoryControlSlot::Retired => return Err(KernelStatus::ResourceExhausted),
        };
        let object = ObjectRef::new(
            HandleType::MemoryControl,
            MEMORY_CONTROL_SLOT,
            object_generation,
        )
        .expect("MemoryControl only mints a non-zero representable generation");
        self.slot = MemoryControlSlot::Minted {
            object_generation,
            binding: MemoryControlBinding {
                generation,
                root_index,
                mm_role,
                mm_process,
                prepared_lifecycle_epoch,
                address_space,
                registry_digest,
                dma_profile_count,
                bulk_profile_count,
            },
        };
        self.last_boot_generation = Some(generation);
        Ok(object)
    }

    /// Append one canonical DMA policy entry while the MemoryControl object is still Minted.
    /// The exact Device identity comes from the already prepared initial HandleTable journal.
    pub(crate) fn stage_dma_profile(
        &mut self,
        object: ObjectRef,
        profile: MemoryControlDmaProfileBinding,
    ) -> Result<(), KernelStatus> {
        let binding = match self.slot {
            MemoryControlSlot::Minted {
                object_generation,
                binding,
            } if matches_object(object, object_generation) => binding,
            MemoryControlSlot::Minted { .. } => return Err(KernelStatus::StalePermit),
            MemoryControlSlot::Prepared { .. }
            | MemoryControlSlot::Active { .. }
            | MemoryControlSlot::Revoking { .. } => return Err(KernelStatus::WrongState),
            MemoryControlSlot::Vacant { .. } | MemoryControlSlot::Retired => {
                return Err(KernelStatus::StaleHandle);
            }
        };
        if self.dma_profile_count >= binding.dma_profile_count
            || self.dma_profile_count >= self.dma_profiles.len()
        {
            return Err(KernelStatus::ResourceExhausted);
        }
        if let Some(previous) = self
            .dma_profile_count
            .checked_sub(1)
            .and_then(|index| self.dma_profiles.get(index).copied().flatten())
        {
            if (previous.owner_root_index(), previous.profile_key())
                >= (profile.owner_root_index(), profile.profile_key())
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
        }
        self.dma_profiles[self.dma_profile_count] = Some(profile);
        self.dma_profile_count += 1;
        Ok(())
    }

    /// Journal one exact initial Endpoint binding while MemoryControl is still unpublished. The
    /// materializer may append only the canonical prefix declared at mint; releasing this exact
    /// Minted/Prepared generation discards the complete journal with the object.
    pub(crate) fn stage_bulk_profile(
        &mut self,
        object: ObjectRef,
        profile: MemoryControlBulkProfileBinding,
    ) -> Result<(), KernelStatus> {
        let binding = match self.slot {
            MemoryControlSlot::Minted {
                object_generation,
                binding,
            } if matches_object(object, object_generation) => binding,
            MemoryControlSlot::Minted { .. } => return Err(KernelStatus::StalePermit),
            MemoryControlSlot::Prepared { .. }
            | MemoryControlSlot::Active { .. }
            | MemoryControlSlot::Revoking { .. } => return Err(KernelStatus::WrongState),
            MemoryControlSlot::Vacant { .. } | MemoryControlSlot::Retired => {
                return Err(KernelStatus::StaleHandle);
            }
        };
        if self.bulk_profile_count >= binding.bulk_profile_count
            || self.bulk_profile_count >= self.bulk_profiles.len()
        {
            return Err(KernelStatus::ResourceExhausted);
        }
        if let Some(previous) = self
            .bulk_profile_count
            .checked_sub(1)
            .and_then(|index| self.bulk_profiles.get(index).copied().flatten())
        {
            if previous.sort_key() >= profile.sort_key()
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
        }
        self.bulk_profiles[self.bulk_profile_count] = Some(profile);
        self.bulk_profile_count += 1;
        Ok(())
    }

    /// BootStaged commit 后的不可失败半段；snapshot 只能来自 exact target table。
    pub(crate) fn commit_initial_table_binding(
        &mut self,
        object: ObjectRef,
        initial_handle_table: HandleTableSnapshotId,
    ) {
        assert_ne!(initial_handle_table.bytes(), [0; 32]);
        let (object_generation, binding) = match self.slot {
            MemoryControlSlot::Minted {
                object_generation,
                binding,
            } if matches_object(object, object_generation) => (object_generation, binding),
            _ => unreachable!("boot staging must bind the exact freshly minted MemoryControl"),
        };
        self.slot = MemoryControlSlot::Prepared {
            object_generation,
            binding,
            initial_handle_table,
        };
    }

    /// Read-only admission for MM D90 before `BootRootReady`. The Armed handoff supplies the
    /// authority-owned Start/table/registry identity; this control must still be the exact
    /// corresponding Prepared object with a complete sealed profile journal.
    pub(crate) fn preflight_pre_ready_d90(
        &self,
        object: ObjectRef,
        root_index: u32,
        armed: BootMemoryHandoffArmedFact,
    ) -> Result<(), KernelStatus> {
        let (object_generation, binding, initial_handle_table) = match self.slot {
            MemoryControlSlot::Prepared {
                object_generation,
                binding,
                initial_handle_table,
            } => (object_generation, binding, initial_handle_table),
            MemoryControlSlot::Minted { .. } => return Err(KernelStatus::StalePermit),
            MemoryControlSlot::Active { .. } | MemoryControlSlot::Revoking { .. } => {
                return Err(KernelStatus::AlreadyCompleted);
            }
            MemoryControlSlot::Vacant { .. } | MemoryControlSlot::Retired => {
                return Err(KernelStatus::StaleHandle);
            }
        };
        let start = armed.start();
        if armed.object().kind != HandleType::BootMemoryHandoff
            || armed.object().generation == 0
            || digest_is_zero(&armed.registry_snapshot_digest())
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if !matches_object(object, object_generation)
            || binding.generation != armed.generation()
            || binding.root_index != root_index
            || binding.mm_role != armed.mm_role()
            || binding.mm_process != start.process
            || binding.mm_process != start.context.process
            || binding.prepared_lifecycle_epoch != start.lifecycle_epoch
            || binding.address_space != start.address_space
            || start.context.subject
                != (ExecutionSubject::BootRoot {
                    generation: binding.generation,
                    role: binding.mm_role,
                })
            || start.issuer
                != (PermitIssuer::BootServiceSet {
                    generation: binding.generation,
                })
            || initial_handle_table != armed.initial_handle_table()
            || binding.registry_digest != armed.registry_snapshot_digest()
            || self.dma_profile_count != binding.dma_profile_count
            || self.dma_profile_count > self.dma_profiles.len()
            || self.dma_profiles[self.dma_profile_count..]
                .iter()
                .any(Option::is_some)
            || self.bulk_profile_count != binding.bulk_profile_count
            || self.bulk_profile_count > self.bulk_profiles.len()
            || self.bulk_profiles[self.bulk_profile_count..]
                .iter()
                .any(Option::is_some)
        {
            return Err(KernelStatus::StalePermit);
        }
        let _ = memory_control_dma_profile_digest(
            binding.generation,
            binding.registry_digest,
            &self.dma_profiles[..self.dma_profile_count],
        )?;
        let _ = memory_control_bulk_profile_digest(
            binding.generation,
            binding.registry_digest,
            &self.bulk_profiles[..self.bulk_profile_count],
        )?;
        Ok(())
    }

    /// D115 Ready composite 的 effect-free前半。Ready gate必须先完成handoff consume、
    /// registry ownership transfer与materializer retirement，才可提交本计划。
    pub(crate) fn preflight_activate(
        &self,
        object: ObjectRef,
        start: StartFact,
        registry_digest: [u8; 32],
    ) -> Result<PreparedMemoryControlActivation, KernelStatus> {
        if digest_is_zero(&registry_digest) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let (object_generation, binding, initial_handle_table) = match self.slot {
            MemoryControlSlot::Prepared {
                object_generation,
                binding,
                initial_handle_table,
            } => (object_generation, binding, initial_handle_table),
            MemoryControlSlot::Active { .. } => return Err(KernelStatus::AlreadyCompleted),
            MemoryControlSlot::Revoking { .. } => return Err(KernelStatus::ProviderDead),
            MemoryControlSlot::Minted { .. } => return Err(KernelStatus::StalePermit),
            MemoryControlSlot::Vacant { .. } | MemoryControlSlot::Retired => {
                return Err(KernelStatus::StaleHandle);
            }
        };
        if !matches_object(object, object_generation)
            || registry_digest != binding.registry_digest
            || start.process != binding.mm_process
            || start.context.process != binding.mm_process
            || start.lifecycle_epoch != binding.prepared_lifecycle_epoch
            || start.address_space != binding.address_space
            || start.context.subject
                != (ExecutionSubject::BootRoot {
                    generation: binding.generation,
                    role: binding.mm_role,
                })
            || start.issuer
                != (PermitIssuer::BootServiceSet {
                    generation: binding.generation,
                })
            || binding.dma_profile_count != self.dma_profile_count
            || self.dma_profiles[self.dma_profile_count..]
                .iter()
                .any(Option::is_some)
            || binding.bulk_profile_count != self.bulk_profile_count
            || self.bulk_profiles[self.bulk_profile_count..]
                .iter()
                .any(Option::is_some)
        {
            return Err(KernelStatus::StalePermit);
        }
        let dma_profile_digest = memory_control_dma_profile_digest(
            binding.generation,
            binding.registry_digest,
            &self.dma_profiles[..self.dma_profile_count],
        )?;
        let bulk_profile_digest = memory_control_bulk_profile_digest(
            binding.generation,
            binding.registry_digest,
            &self.bulk_profiles[..self.bulk_profile_count],
        )?;
        Ok(PreparedMemoryControlActivation {
            object,
            object_generation,
            binding,
            initial_handle_table,
            start,
            // M1 has one generation-local slot and no in-place MM replacement. The kernel-owned
            // object generation is therefore the unique monotonic control epoch; a future
            // replacement protocol must advance both rather than accepting a caller epoch.
            control_epoch: u64::from(object_generation),
            dma_profile_count: self.dma_profile_count,
            dma_profile_digest,
            bulk_profile_count: self.bulk_profile_count,
            bulk_profile_digest,
        })
    }

    /// Preflight the only legal pre-activation rollback from an exact unstarted MM root.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn preflight_prepared_abort(
        &self,
        object: ObjectRef,
        generation: BootGenerationId,
        root_index: u32,
        mm_role: RootRoleId,
        mm_process: ObjectRef,
        prepared_lifecycle_epoch: LifecycleEpoch,
        address_space: AddressSpaceId,
        initial_handle_table: HandleTableSnapshotId,
    ) -> Result<PreparedMemoryControlAbort, KernelStatus> {
        let (object_generation, binding, found_table) = match self.slot {
            MemoryControlSlot::Prepared {
                object_generation,
                binding,
                initial_handle_table,
            } => (object_generation, binding, initial_handle_table),
            MemoryControlSlot::Active { .. } | MemoryControlSlot::Revoking { .. } => {
                return Err(KernelStatus::AlreadyCompleted);
            }
            MemoryControlSlot::Minted { .. } => return Err(KernelStatus::StalePermit),
            MemoryControlSlot::Vacant { .. } | MemoryControlSlot::Retired => {
                return Err(KernelStatus::StaleHandle);
            }
        };
        if !matches_object(object, object_generation)
            || binding.generation != generation
            || binding.root_index != root_index
            || binding.mm_role != mm_role
            || binding.mm_process != mm_process
            || binding.prepared_lifecycle_epoch != prepared_lifecycle_epoch
            || binding.address_space != address_space
            || found_table != initial_handle_table
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(PreparedMemoryControlAbort {
            object,
            object_generation,
        })
    }

    pub(crate) fn finish_prepared_abort(&self, plan: PreparedMemoryControlAbort) {
        assert_eq!(self.slot, next_vacant(plan.object_generation));
        debug_assert!(matches_object(plan.object, plan.object_generation));
    }

    pub(crate) fn commit_activate(
        &mut self,
        plan: PreparedMemoryControlActivation,
    ) -> ActiveMemoryControlFact {
        match self.slot {
            MemoryControlSlot::Prepared {
                object_generation,
                binding,
                initial_handle_table,
            } if object_generation == plan.object_generation
                && binding == plan.binding
                && initial_handle_table == plan.initial_handle_table
                && matches_object(plan.object, object_generation) => {}
            _ => unreachable!("MemoryControl activation preflight must stay in one Ready gate"),
        }
        assert_eq!(self.dma_profile_count, plan.dma_profile_count);
        assert_eq!(
            memory_control_dma_profile_digest(
                plan.binding.generation,
                plan.binding.registry_digest,
                &self.dma_profiles[..self.dma_profile_count],
            )
            .expect("activation preflight fixed canonical DMA profile bindings"),
            plan.dma_profile_digest
        );
        assert_eq!(self.bulk_profile_count, plan.bulk_profile_count);
        assert_eq!(
            memory_control_bulk_profile_digest(
                plan.binding.generation,
                plan.binding.registry_digest,
                &self.bulk_profiles[..self.bulk_profile_count],
            )
            .expect("activation preflight fixed canonical bulk profile bindings"),
            plan.bulk_profile_digest
        );
        self.slot = MemoryControlSlot::Active {
            object_generation: plan.object_generation,
            binding: plan.binding,
            initial_handle_table: plan.initial_handle_table,
            start: plan.start,
            control_epoch: plan.control_epoch,
            dma_profile_digest: plan.dma_profile_digest,
            bulk_profile_digest: plan.bulk_profile_digest,
        };
        active_fact(
            plan.object,
            plan.binding,
            plan.initial_handle_table,
            plan.start,
            plan.control_epoch,
            plan.dma_profile_digest,
            plan.bulk_profile_digest,
        )
    }

    /// 每个runtime operation使用同一current StartFact重新授权；descriptor中的
    /// AddressSpace identity只是selector，不能替代这个binding。
    pub(crate) fn active_fact(
        &self,
        object: ObjectRef,
        current_start: StartFact,
    ) -> Result<ActiveMemoryControlFact, KernelStatus> {
        match self.slot {
            MemoryControlSlot::Active {
                object_generation,
                binding,
                initial_handle_table,
                start,
                control_epoch,
                dma_profile_digest,
                bulk_profile_digest,
            } if matches_object(object, object_generation) && current_start == start => {
                Ok(active_fact(
                    object,
                    binding,
                    initial_handle_table,
                    start,
                    control_epoch,
                    dma_profile_digest,
                    bulk_profile_digest,
                ))
            }
            MemoryControlSlot::Active { .. } => Err(KernelStatus::StalePermit),
            MemoryControlSlot::Prepared { .. } | MemoryControlSlot::Minted { .. } => {
                Err(KernelStatus::WrongState)
            }
            MemoryControlSlot::Revoking { .. } => Err(KernelStatus::ProviderDead),
            MemoryControlSlot::Vacant { .. } | MemoryControlSlot::Retired => {
                Err(KernelStatus::StaleHandle)
            }
        }
    }

    /// Resolve the complete DMA profile and exact initial Device sealed at MM Ready. The runtime
    /// request contributes only the root and profile key selectors.
    pub(crate) fn dma_profile_binding(
        &self,
        active: ActiveMemoryControlFact,
        owner_root_index: u32,
        profile_key: shared::kernel_abi::DmaWindowProfileKey,
    ) -> Result<MemoryControlDmaProfileBinding, KernelStatus> {
        let (generation, digest) = match self.slot {
            MemoryControlSlot::Active {
                binding,
                dma_profile_digest,
                ..
            } => (binding.generation, dma_profile_digest),
            MemoryControlSlot::Prepared { .. } | MemoryControlSlot::Minted { .. } => {
                return Err(KernelStatus::WrongState);
            }
            MemoryControlSlot::Revoking { .. } => return Err(KernelStatus::ProviderDead),
            MemoryControlSlot::Vacant { .. } | MemoryControlSlot::Retired => {
                return Err(KernelStatus::StaleHandle);
            }
        };
        if active.generation() != generation || active.dma_profile_digest() != digest {
            return Err(KernelStatus::StalePermit);
        }
        let mut found = None;
        for binding in self.dma_profiles[..self.dma_profile_count]
            .iter()
            .copied()
            .flatten()
        {
            if binding.owner_root_index() != owner_root_index
                || binding.profile_key() != profile_key.raw()
            {
                continue;
            }
            if found.replace(binding).is_some() {
                return Err(KernelStatus::OperationDenied);
            }
        }
        found.ok_or(KernelStatus::OperationDenied)
    }

    /// Resolve the complete runtime profile sealed at MM Ready. MemoryControl is the sole trusted
    /// runtime owner; op6 never accepts a second policy resolver or MM-registry copy as authority.
    pub(crate) fn bulk_profile_binding(
        &self,
        active: ActiveMemoryControlFact,
        owner_root_index: u32,
        profile_key: BulkBufferProfileKey,
    ) -> Result<MemoryControlBulkProfileBinding, KernelStatus> {
        let (generation, digest) = match self.slot {
            MemoryControlSlot::Active {
                binding,
                bulk_profile_digest,
                ..
            } => (binding.generation, bulk_profile_digest),
            MemoryControlSlot::Prepared { .. } | MemoryControlSlot::Minted { .. } => {
                return Err(KernelStatus::WrongState);
            }
            MemoryControlSlot::Revoking { .. } => return Err(KernelStatus::ProviderDead),
            MemoryControlSlot::Vacant { .. } | MemoryControlSlot::Retired => {
                return Err(KernelStatus::StaleHandle);
            }
        };
        if active.generation() != generation || active.bulk_profile_digest() != digest {
            return Err(KernelStatus::StalePermit);
        }
        let mut found = None;
        for binding in self.bulk_profiles[..self.bulk_profile_count]
            .iter()
            .copied()
            .flatten()
        {
            if !binding.matches_boot_owner(owner_root_index)
                || binding.profile_key() != profile_key.raw()
            {
                continue;
            }
            if found.replace(binding).is_some() {
                return Err(KernelStatus::OperationDenied);
            }
        }
        found.ok_or(KernelStatus::OperationDenied)
    }

    fn private_bulk_mapping_matches_class(
        owner_mapping: crate::lifecycle::MappingRecord,
        class: MemorySecurityClass,
        page_count: u32,
    ) -> bool {
        owner_mapping.binding.security_class == class
            && owner_mapping.binding.kind == crate::lifecycle::MappingObjectKind::Anonymous
            && owner_mapping.binding.share == PageShareMode::Private
            && owner_mapping.population == crate::lifecycle::MappingPopulation::FullyMapped
            && owner_mapping.size == u64::from(page_count) * crate::vm::PAGE_SIZE
            && owner_mapping.read
            && owner_mapping.write
            && !owner_mapping.execute
            && !owner_mapping.content_sealed
            && owner_mapping.guard_low_size == 0
            && owner_mapping.guard_high_size == 0
    }

    fn exact_credential_bulk_owner(
        owner_blueprint: BootRootBlueprint,
        owner_mapping: crate::lifecycle::MappingRecord,
        sealed: MemoryControlBulkProfileBinding,
    ) -> Option<MemorySecurityClass> {
        use shared::system_boot::*;
        let profile = sealed.profile();
        if sealed.owner_root_index() != CREDENTIAL_ROOT_INDEX as u32
            || owner_blueprint.root_index != CREDENTIAL_ROOT_INDEX as u32
            || owner_blueprint.role.raw() != QEMU_VIRT_M1_ROOT_ROLE_IDS[CREDENTIAL_ROOT_INDEX]
            || owner_blueprint.entry_contract != CREDENTIAL_ENTRY_CONTRACT_ID
            || owner_blueprint.dependency_mask
                != ((1u16 << C3_ENTROPY_ROOT_INDEX) | (1u16 << IDENTITY_ROOT_INDEX))
            || owner_blueprint.bulk_buffer_window_count() != 2
            || owner_blueprint.bulk_buffer_window_policy_digest() != sealed.policy_set_digest()
            || profile.page_count != CREDENTIAL_BULK_PAGE_COUNT
            || profile.mode != MachineBulkBufferMode::WriteTransferred
            || profile.buffer_operation_budget != CREDENTIAL_BULK_OPERATION_BUDGET
            || profile.buffer_deadline_window_ticks != CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS
        {
            return None;
        }
        let class = if profile.profile_key == CREDENTIAL_RAW_READ_PROFILE_KEY
            && profile.endpoint_client_slot == CREDENTIAL_RAW_CLIENT_SLOT
        {
            MemorySecurityClass::SystemSecret
        } else if profile.profile_key == CREDENTIAL_IDENTITY_PROFILE_KEY
            && profile.endpoint_client_slot == CREDENTIAL_IDENTITY_CLIENT_SLOT
        {
            MemorySecurityClass::Ordinary
        } else {
            return None;
        };
        Self::private_bulk_mapping_matches_class(owner_mapping, class, profile.page_count)
            .then_some(class)
    }

    fn exact_credential_bulk_provider(
        profile: MachineBulkBufferWindowProfile,
        provider_blueprint: BootRootBlueprint,
        route: crate::endpoint::EndpointRoute,
    ) -> bool {
        use shared::{identity_service as identity, raw_store_service as raw, system_boot::*};
        let (index, entry, id, revision, operation_set) =
            if profile.profile_key == CREDENTIAL_RAW_READ_PROFILE_KEY {
                (
                    C3_RAW_STORE_ROOT_INDEX as usize,
                    RAW_STORE_ENTRY_CONTRACT_ID,
                    raw::RAW_STORE_SERVICE_INTERFACE_ID,
                    raw::RAW_STORE_SERVICE_INTERFACE_REVISION,
                    raw::RAW_STORE_SERVICE_OPERATION_SET_ID,
                )
            } else if profile.profile_key == CREDENTIAL_IDENTITY_PROFILE_KEY {
                (
                    IDENTITY_ROOT_INDEX,
                    IDENTITY_ENTRY_CONTRACT_ID,
                    identity::INTERFACE_ID,
                    identity::INTERFACE_REVISION,
                    identity::OPERATION_SET_ID,
                )
            } else {
                return false;
            };
        provider_blueprint.root_index == index as u32
            && provider_blueprint.role.raw() == QEMU_VIRT_M1_ROOT_ROLE_IDS[index]
            && provider_blueprint.entry_contract == entry
            && route.publication.interface_id == id
            && route.publication.interface_revision == revision
            && route.publication.operation_set_id == operation_set
    }

    fn exact_raw_secret_bulk_owner(
        owner_blueprint: BootRootBlueprint,
        owner_mapping: crate::lifecycle::MappingRecord,
        sealed: MemoryControlBulkProfileBinding,
    ) -> bool {
        use shared::system_boot::*;
        let profile = sealed.profile();
        Self::private_bulk_mapping_matches_class(
            owner_mapping, MemorySecurityClass::SystemSecret, profile.page_count,
        )
            && sealed.owner_root_index() == C3_RAW_STORE_ROOT_INDEX
            && owner_blueprint.root_index == C3_RAW_STORE_ROOT_INDEX
            && owner_blueprint.role.raw() == C3_ROOT_ROLE_IDS[C3_RAW_STORE_ROOT_INDEX as usize]
            && owner_blueprint.entry_contract == RAW_STORE_ENTRY_CONTRACT_ID
            && owner_blueprint.dependency_mask & (1u16 << C3_BLOCK_DRIVER_ROOT_INDEX) != 0
            && owner_blueprint.bulk_buffer_window_count() == 2
            && owner_blueprint.bulk_buffer_window_policy_digest() == sealed.policy_set_digest()
            && [
                RAW_STORE_BLOCK_READ_PROFILE_KEY,
                RAW_STORE_BLOCK_WRITE_PROFILE_KEY,
            ]
            .contains(&profile.profile_key)
            && profile.endpoint_client_slot == RAW_STORE_BLOCK_ENDPOINT_SLOT
            && profile.page_count == RAW_STORE_BLOCK_BUFFER_PAGE_COUNT
            && profile.mode == RAW_STORE_BLOCK_BUFFER_MODE
            && profile.buffer_operation_budget == RAW_STORE_BLOCK_BUFFER_OPERATION_BUDGET
            && profile.buffer_deadline_window_ticks == RAW_STORE_BLOCK_BUFFER_DEADLINE_WINDOW_TICKS
    }

    fn exact_raw_secret_bulk_provider(
        provider_blueprint: BootRootBlueprint,
        route: crate::endpoint::EndpointRoute,
    ) -> bool {
        use shared::{block_service::*, system_boot::*};
        provider_blueprint.root_index == C3_BLOCK_DRIVER_ROOT_INDEX
            && provider_blueprint.role.raw()
                == C3_ROOT_ROLE_IDS[C3_BLOCK_DRIVER_ROOT_INDEX as usize]
            && provider_blueprint.entry_contract == BLOCK_DRIVER_ENTRY_CONTRACT_ID
            && route.publication.interface_id == BLOCK_SERVICE_INTERFACE_ID
            && route.publication.interface_revision == BLOCK_SERVICE_INTERFACE_REVISION
            && route.publication.operation_set_id == BLOCK_SERVICE_OPERATION_SET_ID
    }

    fn exact_entropy_secret_bulk_owner(
        owner_blueprint: BootRootBlueprint,
        owner_mapping: crate::lifecycle::MappingRecord,
        sealed: MemoryControlBulkProfileBinding,
    ) -> bool {
        Self::private_bulk_mapping_matches_class(
            owner_mapping, MemorySecurityClass::SystemSecret, sealed.profile().page_count,
        )
            && sealed.owner_root_index() == C3_ENTROPY_ROOT_INDEX
            && owner_blueprint.root_index == C3_ENTROPY_ROOT_INDEX
            && owner_blueprint.role.raw() == C3_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize]
            && owner_blueprint.dependency_mask & (1u16 << C3_RNG_DRIVER_ROOT_INDEX) != 0
            && sealed.profile().profile_key == ENTROPY_SOURCE_BULK_PROFILE_KEY
            && sealed.profile().endpoint_client_slot == ENTROPY_SOURCE_CLIENT_SLOT
            && sealed.profile().page_count == ENTROPY_SOURCE_BULK_PAGE_COUNT
            && sealed.profile().mode == ENTROPY_SOURCE_BULK_MODE
            && sealed.profile().buffer_operation_budget == ENTROPY_SOURCE_BULK_OPERATION_BUDGET
            && sealed.profile().buffer_deadline_window_ticks
                == ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS
    }

    fn exact_entropy_secret_bulk_provider(
        provider_blueprint: BootRootBlueprint,
        route: crate::endpoint::EndpointRoute,
    ) -> bool {
        provider_blueprint.root_index == C3_RNG_DRIVER_ROOT_INDEX
            && provider_blueprint.role.raw() == C3_ROOT_ROLE_IDS[C3_RNG_DRIVER_ROOT_INDEX as usize]
            && route.publication.interface_id == ENTROPY_SOURCE_INTERFACE_ID
            && route.publication.interface_revision == ENTROPY_SOURCE_INTERFACE_REVISION
            && route.publication.operation_set_id == ENTROPY_SOURCE_OPERATION_SET_ID
    }

    /// MM may serve only its approved Package Source or local M1 assembler ordinary window.
    /// Publication and the MM result proof both validate the actual owner and sealed profile.
    pub(crate) fn validate_bulk_provider(
        &self,
        owner: ObjectRef,
        current_mm: ObjectRef,
        owner_blueprint: BootRootBlueprint,
        profile: MachineBulkBufferWindowProfile,
        route: crate::endpoint::EndpointRoute,
    ) -> Result<(), KernelStatus> {
        use shared::{memory_service as mm, system_boot as boot};
        if route.provider == owner {
            return Err(KernelStatus::OperationDenied);
        }
        if route.provider == current_mm {
            let package_source = owner_blueprint.entry_contract == boot::PACKAGE_ENTRY_CONTRACT_ID
                && profile.profile_key == boot::PACKAGE_SOURCE_PROFILE_KEY
                && profile.endpoint_client_slot == boot::PACKAGE_MEMORY_CLIENT_SLOT
                && profile.page_count == boot::PACKAGE_SOURCE_PAGE_COUNT
                && profile.mode == MachineBulkBufferMode::ReadBorrowed
                && profile.buffer_operation_budget == boot::PACKAGE_BULK_OPERATION_BUDGET
                && profile.buffer_deadline_window_ticks == boot::PACKAGE_RAW_READ_DEADLINE_WINDOW_TICKS;
            // The caller has already rejoined this local SYSTEM/NORMAL blueprint and profile
            // with the original generation/materialization/MemoryControl bindings.
            let assembler_ordinary = [shared::boot_policy::M1_SYSTEM_ROOT_COUNT-1,shared::boot_policy::M1_NORMAL_ROOT_COUNT-1].contains(&owner_blueprint.root_index)
                && owner_blueprint.role.raw() == boot::QEMU_VIRT_M1_ROOT_ROLE_IDS[boot::ASSEMBLER_ROOT_INDEX]
                && owner_blueprint.entry_contract == boot::ASSEMBLER_ENTRY_CONTRACT_ID
                && [boot::M1_SYSTEM_ASSEMBLER_INITIAL_HANDLE_COUNT as u32,boot::M1_NORMAL_ASSEMBLER_INITIAL_HANDLE_COUNT as u32].contains(&owner_blueprint.initial_handle_count)
                && (owner_blueprint.dependency_mask
                    == boot::M1_SYSTEM_ASSEMBLER_START_AFTER_MASK
                    || owner_blueprint.dependency_mask == (1 << boot::C3_AUDIT_ROOT_INDEX))
                && owner_blueprint.bulk_buffer_window_count() == if owner_blueprint.root_index == shared::boot_policy::M1_SYSTEM_ROOT_COUNT - 1 { 3 } else { 4 }
                && profile.profile_key == boot::ASSEMBLER_ORDINARY_PROFILE_KEY
                && profile.endpoint_client_slot == boot::ASSEMBLER_MEMORY_CLIENT_SLOT
                && profile.page_count == boot::ASSEMBLER_ORDINARY_PAGE_COUNT
                && profile.mode == MachineBulkBufferMode::ReadBorrowed
                && profile.buffer_operation_budget == boot::ASSEMBLER_BULK_OPERATION_BUDGET
                && profile.buffer_deadline_window_ticks == boot::ASSEMBLER_BULK_DEADLINE_WINDOW_TICKS;
            let memory_route = route.publication.interface_id == mm::MM_SYSTEM_MEMORY_INTERFACE_ID
                && route.publication.interface_revision == mm::C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION
                && route.publication.operation_set_id == mm::C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID;
            if !(memory_route && (package_source || assembler_ordinary)) {
                return Err(KernelStatus::OperationDenied);
            }
        }
        Ok(())
    }

    pub(crate) fn derive_bulk_provider_mapping_for_binding<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
    >(
        &self,
        lifecycle: &StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        owner_blueprint: BootRootBlueprint,
        owner_mapping: crate::lifecycle::MappingRecord,
        sealed: MemoryControlBulkProfileBinding,
        provider_blueprint: BootRootBlueprint,
        provider_start: StartFact,
        route: crate::endpoint::EndpointRoute,
        provider_reservation: shared::kernel_abi::VirtualLayoutReservationId,
        provider_gva: u64,
        mode: PageShareMode,
    ) -> Result<crate::lifecycle::MappingRecord, KernelStatus> {
        if sealed.owner_root_index() == shared::system_boot::CREDENTIAL_ROOT_INDEX as u32
            || owner_blueprint.root_index == shared::system_boot::CREDENTIAL_ROOT_INDEX as u32
            || owner_blueprint.entry_contract == shared::system_boot::CREDENTIAL_ENTRY_CONTRACT_ID
        {
            let class = Self::exact_credential_bulk_owner(owner_blueprint, owner_mapping, sealed)
                .ok_or(KernelStatus::OperationDenied)?;
            if mode != PageShareMode::WriteTransferred
                || !Self::exact_credential_bulk_provider(
                    sealed.profile(),
                    provider_blueprint,
                    route,
                )
                || route.provider != provider_start.process
            {
                return Err(KernelStatus::OperationDenied);
            }
            match class {
                MemorySecurityClass::SystemSecret => lifecycle
                    .derive_transferred_system_secret_provider_mapping(
                        provider_start,
                        owner_mapping,
                        provider_reservation,
                        provider_gva,
                    ),
                MemorySecurityClass::Ordinary => lifecycle.derive_bulk_provider_mapping(
                    provider_start,
                    owner_mapping,
                    provider_reservation,
                    provider_gva,
                    mode,
                ),
            }
        } else if sealed.owner_root_index() == shared::system_boot::C3_RAW_STORE_ROOT_INDEX
            || owner_blueprint.root_index == shared::system_boot::C3_RAW_STORE_ROOT_INDEX
            || owner_blueprint.entry_contract == shared::system_boot::RAW_STORE_ENTRY_CONTRACT_ID
        {
            if mode != PageShareMode::WriteTransferred
                || !Self::exact_raw_secret_bulk_owner(owner_blueprint, owner_mapping, sealed)
                || !Self::exact_raw_secret_bulk_provider(provider_blueprint, route)
                || route.provider != provider_start.process
            {
                return Err(KernelStatus::OperationDenied);
            }
            lifecycle.derive_transferred_system_secret_provider_mapping(
                provider_start,
                owner_mapping,
                provider_reservation,
                provider_gva,
            )
        } else if Self::exact_entropy_secret_bulk_owner(owner_blueprint, owner_mapping, sealed) {
            if mode != PageShareMode::WriteTransferred
                || !Self::exact_entropy_secret_bulk_provider(provider_blueprint, route)
            {
                return Err(KernelStatus::OperationDenied);
            }
            lifecycle.derive_transferred_system_secret_provider_mapping(
                provider_start,
                owner_mapping,
                provider_reservation,
                provider_gva,
            )
        } else {
            lifecycle.derive_bulk_provider_mapping(
                provider_start,
                owner_mapping,
                provider_reservation,
                provider_gva,
                mode,
            )
        }
    }

    /// Host-testable MemoryControl v3 layout mechanism used by the production trap composite. The
    /// caller must supply the Active ledger generation and current Live StartFact from the same
    /// outer runtime gate; this method then rebinds both to the exact active type-20 object before
    /// it reads the immutable descriptor Buffer.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub fn dispatch_device_layout<
        O: ObjectAccess,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const CALLER_HANDLES: usize,
        const FAULT_VIEWS: usize,
    >(
        &self,
        ledger: &BootGenerationLedger,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        current_start: StartFact,
        caller_table: &HandleTable<CALLER_HANDLES>,
        objects: &O,
        fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, FAULT_VIEWS>,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> TrapResultWords {
        let result = self.dispatch_device_layout_inner(
            lifecycle,
            current_start,
            caller_table,
            objects,
            fault,
            request,
            now,
            |active| ledger.validate_active_memory_control(active),
        );
        match result {
            Ok(words) => TrapResultWords {
                words: [KernelStatus::Success as u64, words[0], words[1], words[2]],
            },
            Err(status) => TrapResultWords {
                words: [status as u64, 0, 0, 0],
            },
        }
    }

    /// MemoryControl v3 `PublishPinnedDmaWindow`. This is deliberately a separate route from
    /// `dispatch_device_layout`: production may enter it only while the sealed DMA journal,
    /// resident owner and unique DeviceGenerationOwner are borrowed in the same runtime gate.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub(crate) fn publish_pinned_dma_window<
        T: DeviceGatewayTransport,
        P: DmaControlPageAccess,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const BUFFERS: usize,
        const BUFFER_BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const RESIDENTS: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &self,
        ledger: &BootGenerationLedger,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        current_start: StartFact,
        objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        resident: &mut ResidentPageAuthority<RESIDENTS, RESIDENT_ATTACHMENTS>,
        device_owner: &mut DeviceGenerationOwnerSlot<T, P>,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> TrapResultWords {
        match self.publish_pinned_dma_window_inner(
            ledger,
            lifecycle,
            current_start,
            objects,
            resident,
            device_owner,
            request,
            now,
        ) {
            Ok(words) => TrapResultWords {
                words: [KernelStatus::Success as u64, words[0], words[1], words[2]],
            },
            Err(status) => TrapResultWords {
                words: [status as u64, 0, 0, 0],
            },
        }
    }

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn publish_pinned_dma_window_inner<
        T: DeviceGatewayTransport,
        P: DmaControlPageAccess,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const BUFFERS: usize,
        const BUFFER_BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const RESIDENTS: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &self,
        ledger: &BootGenerationLedger,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        current_start: StartFact,
        objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        resident: &mut ResidentPageAuthority<RESIDENTS, RESIDENT_ATTACHMENTS>,
        device_owner: &mut DeviceGenerationOwnerSlot<T, P>,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> Result<[u64; 3], KernelStatus> {
        validate_request_shape(request, now)?;
        if request.control.operation() != MEMORY_CONTROL_OPERATION_PUBLISH_PINNED_DMA_WINDOW {
            return Err(KernelStatus::UnsupportedOperation);
        }
        let required = Rights::from_bits(MEMORY_CONTROL_RIGHT_PUBLISH_PINNED_DMA_WINDOW);
        let requested_deadline =
            Deadline::new(request.deadline.ticks, request.deadline.clock_epoch);
        let (control_capability, active, descriptor_words) = {
            let table = lifecycle.handles(current_start.process)?;
            let control_capability =
                *table.resolve(request.target, HandleType::MemoryControl, required)?;
            let current_revocation = self.current_revocation_for(control_capability.object)?;
            control_capability
                .grant
                .permits(required, requested_deadline, 0, current_revocation)
                .map_err(map_grant_use_error)?;
            let active = self.active_fact(control_capability.object, current_start)?;
            ledger.validate_active_memory_control(active)?;
            let words = read_descriptor_words(
                table,
                &*objects,
                request.descriptor,
                MEMORY_CONTROL_PUBLISH_PINNED_DMA_WINDOW_DESCRIPTOR_WORDS,
                now,
            )?;
            (control_capability, active, words)
        };
        let decoded = MemoryControlPublishPinnedDmaWindowRequest::decode(
            &descriptor_words[..MEMORY_CONTROL_PUBLISH_PINNED_DMA_WINDOW_DESCRIPTOR_WORDS],
        )?;
        let target = process_object(decoded.process())?;
        let target_address_space = address_space_id(decoded.address_space())?;
        let target_start = lifecycle.start_fact(target)?;
        if target_start.address_space != target_address_space || target == current_start.process {
            return Err(KernelStatus::OperationDenied);
        }
        let (root_blueprint, root_receipt) =
            ledger.active_pre_ready_root_runtime_facts(target_start)?;
        if root_receipt.address_space() != target_address_space {
            return Err(KernelStatus::StalePermit);
        }
        let profile_binding =
            self.dma_profile_binding(active, root_blueprint.root_index, decoded.profile_key())?;
        if profile_binding.policy_set_digest() != root_blueprint.driver_dma_window_policy_digest() {
            return Err(KernelStatus::StalePermit);
        }
        let profile = profile_binding.profile();
        let page_count =
            usize::try_from(profile.page_count).map_err(|_| KernelStatus::InvalidDescriptor)?;
        if page_count == 0 || page_count > MAX_RESIDENT_DMA_PIN_PAGES {
            return Err(KernelStatus::InvalidDescriptor);
        }
        control_capability
            .grant
            .permits(
                required,
                requested_deadline,
                u64::from(profile.page_count),
                self.current_revocation_for(control_capability.object)?,
            )
            .map_err(map_grant_use_error)?;
        let device_capability = lifecycle
            .handles(target)?
            .unique_occupied_capability(HandleType::Device, DEVICE_BIND_DMA)?;
        if device_capability.object != profile_binding.device() {
            return Err(KernelStatus::StalePermit);
        }
        let device_revocation = objects
            .devices()
            .current_revocation(device_capability.object)?;
        device_capability
            .grant
            .permits(DEVICE_BIND_DMA, now, 0, device_revocation)
            .map_err(map_grant_use_error)?;
        let device_binding = objects.devices().binding(device_capability.object)?;
        if device_binding.driver != target
            || device_binding.driver_lifecycle_epoch != target_start.lifecycle_epoch
            || device_binding.workspace != target_start.context.workspace.workspace
            || device_binding.address_space != target_address_space
        {
            return Err(KernelStatus::StalePermit);
        }

        let mut page_views = [None; MAX_RESIDENT_DMA_PIN_PAGES];
        let mapping = lifecycle.resolve_boot_owned_window(
            target_start,
            target_address_space,
            root_receipt.final_layout_digest(),
            profile.mapping_index,
            page_count,
            &mut page_views,
        )?;
        if mapping.binding.workspace != target_start.context.workspace.workspace {
            return Err(KernelStatus::StalePermit);
        }
        let first_resident = page_views[0].ok_or(KernelStatus::StalePermit)?;
        let first_page = resident
            .boot_fact(first_resident)
            .ok_or(KernelStatus::StalePermit)?
            .page();
        let mut resolved_pages = [first_page; MAX_RESIDENT_DMA_PIN_PAGES];
        for page_index in 0..page_count {
            let resident_id = page_views[page_index].ok_or(KernelStatus::StalePermit)?;
            let fact = resident
                .boot_fact(resident_id)
                .ok_or(KernelStatus::StalePermit)?;
            let resolved = fact.page();
            let identity = fact.identity();
            if resolved.resident_id() != resident_id
                || fact.source() != ResidentPageSource::OwnedInitialized
                || identity.generation() != root_receipt.generation()
                || identity.root_index() != root_blueprint.root_index
                || identity.mapping_index() != profile.mapping_index
                || identity.page_index() as usize != page_index
                || identity.source_lease_epoch() != root_receipt.source_lease_epoch()
            {
                return Err(KernelStatus::StalePermit);
            }
            resolved_pages[page_index] = resolved;
        }
        let object_offset = mapping
            .binding
            .object_page_base
            .checked_mul(crate::device::DEVICE_PAGE_SIZE)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let plan = MmDmaPinPlan::from_system_mm(
            root_receipt.generation(),
            decoded.request_id(),
            profile_binding,
            device_binding,
            mapping.binding.object,
            target,
            mapping.binding.workspace,
            mapping.binding.security_scope,
            mapping.binding.security_class,
            object_offset,
            mapping.size,
        )
        .ok_or(KernelStatus::InvalidDescriptor)?;
        let existing_source =
            match objects.existing_dma_window(plan, &resolved_pages[..page_count])? {
                Some((buffer, _)) => {
                    let buffer_revocation = objects.current_revocation(buffer)?;
                    let (handle, capability) = lifecycle
                        .handles(current_start.process)?
                        .unique_occupied_handle_for_object(buffer)?
                        .ok_or(KernelStatus::StalePermit)?;
                    if capability.is_borrowed()
                        || capability.is_coordinator_pinned()
                        || capability.grant.bounds.rights != BUFFER_BIND_DMA
                        || capability.grant.bounds.operation_budget_ceiling
                            != profile.buffer_operation_budget
                        || capability.grant.bounds.delegation_depth != 1
                    {
                        return Err(KernelStatus::StalePermit);
                    }
                    capability
                        .grant
                        .permits(
                            BUFFER_BIND_DMA,
                            now,
                            profile.buffer_operation_budget,
                            buffer_revocation,
                        )
                        .map_err(map_grant_use_error)?;
                    Some((buffer, handle))
                }
                None => None,
            };
        let fresh_deadline = if existing_source.is_none() {
            if lifecycle.handles(current_start.process)?.available() == 0 {
                return Err(KernelStatus::HandleTableFull);
            }
            Some(Deadline::new(
                now.ticks
                    .checked_add(profile.buffer_deadline_window_ticks)
                    .ok_or(KernelStatus::ResourceExhausted)?,
                now.clock_epoch,
            ))
        } else {
            None
        };
        let device_owner = device_owner.get_mut()?;
        let (buffer, fresh) = device_owner.publish_dma_window(
            objects,
            resident,
            plan,
            &resolved_pages[..page_count],
        )?;
        let buffer_revocation = objects
            .current_revocation(buffer)
            .expect("published DmaWindow must expose its exact revocation stamp");
        let handles = lifecycle
            .live_handles(current_start.process)
            .expect("DMA publication preflight fixed the live SYSTEM MM handle table");
        let handle = if fresh {
            assert!(
                existing_source.is_none(),
                "fresh DMA publication cannot follow an existing object preflight"
            );
            let grant = GrantCeiling::new(
                GrantBounds::new(
                    BUFFER_BIND_DMA,
                    fresh_deadline.expect("fresh publication preflight fixed the deadline"),
                    profile.buffer_operation_budget,
                    1,
                ),
                buffer_revocation,
            );
            handles
                .issue(buffer, grant)
                .expect("MM HandleTable capacity was fixed before the external pin effect")
        } else {
            // Lost-success recovery returns the first publication's exact local handle and grant.
            // Reissuing here would leak a table slot and rolling `now + window` would silently
            // renew machine authority. Missing or duplicated source state is therefore terminal
            // authority drift, never permission to mint a replacement.
            let (existing_buffer, handle) = existing_source
                .expect("idempotent DMA publication must preserve its preflighted source");
            assert_eq!(
                existing_buffer, buffer,
                "idempotent DMA publication changed its object generation"
            );
            assert!(
                fresh_deadline.is_none(),
                "idempotent DMA publication cannot preflight a new grant deadline"
            );
            handle
        };
        Ok([handle.raw(), mapping.base, mapping.size])
    }

    /// Host-testable MemoryControl v3 `PublishBulkBufferWindow` composite. Provisioning publishes
    /// only a latent provider MappingRecord, one ordinary Buffer generation and the MM-local
    /// provisioning handle; owner restriction and provider PTEs remain exclusively in the later
    /// Endpoint Invocation custody transaction.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub(crate) fn publish_bulk_buffer_window<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const WAIT_THREADS: usize,
        const WAIT_SOURCES: usize,
        const WAIT_REGISTRATIONS: usize,
        const BUFFERS: usize,
        const BUFFER_BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const RESIDENTS: usize,
        const RESIDENT_ATTACHMENTS: usize,
        const FAULT_VIEWS: usize,
    >(
        &mut self,
        ledger: &BootGenerationLedger,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        current_start: StartFact,
        endpoints: &mut EndpointAuthority<
            '_,
            ENDPOINTS,
            QUEUE,
            WAIT_THREADS,
            WAIT_SOURCES,
            WAIT_REGISTRATIONS,
        >,
        objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        resident: &ResidentPageAuthority<RESIDENTS, RESIDENT_ATTACHMENTS>,
        fault: &mut crate::fault::FaultDispatchAuthority<THREADS, ADDRESS_SPACES, FAULT_VIEWS>,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> TrapResultWords {
        match self.publish_bulk_buffer_window_inner(
            ledger,
            lifecycle,
            current_start,
            endpoints,
            objects,
            resident,
            fault,
            request,
            now,
        ) {
            Ok(words) => TrapResultWords {
                words: [KernelStatus::Success as u64, words[0], words[1], words[2]],
            },
            Err(status) => TrapResultWords {
                words: [status as u64, 0, 0, 0],
            },
        }
    }

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn publish_bulk_buffer_window_inner<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const WAIT_THREADS: usize,
        const WAIT_SOURCES: usize,
        const WAIT_REGISTRATIONS: usize,
        const BUFFERS: usize,
        const BUFFER_BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const RESIDENTS: usize,
        const RESIDENT_ATTACHMENTS: usize,
        const FAULT_VIEWS: usize,
    >(
        &mut self,
        ledger: &BootGenerationLedger,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        current_start: StartFact,
        endpoints: &mut EndpointAuthority<
            '_,
            ENDPOINTS,
            QUEUE,
            WAIT_THREADS,
            WAIT_SOURCES,
            WAIT_REGISTRATIONS,
        >,
        objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        resident: &ResidentPageAuthority<RESIDENTS, RESIDENT_ATTACHMENTS>,
        fault: &mut crate::fault::FaultDispatchAuthority<THREADS, ADDRESS_SPACES, FAULT_VIEWS>,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> Result<[u64; 3], KernelStatus> {
        validate_request_shape(request, now)?;
        if request.control.operation() != MEMORY_CONTROL_OPERATION_PUBLISH_BULK_BUFFER_WINDOW {
            return Err(KernelStatus::UnsupportedOperation);
        }
        let required = Rights::from_bits(MEMORY_CONTROL_RIGHT_PUBLISH_BULK_BUFFER_WINDOW);
        let requested_deadline =
            Deadline::new(request.deadline.ticks, request.deadline.clock_epoch);
        let (active, descriptor_words) = {
            let table = lifecycle.handles(current_start.process)?;
            let control_capability =
                *table.resolve(request.target, HandleType::MemoryControl, required)?;
            let current_revocation = self.current_revocation_for(control_capability.object)?;
            control_capability
                .grant
                .permits(required, requested_deadline, 0, current_revocation)
                .map_err(map_grant_use_error)?;
            let active = self.active_fact(control_capability.object, current_start)?;
            ledger.validate_active_memory_control(active)?;
            let words = read_descriptor_words(
                table,
                &*objects,
                request.descriptor,
                MEMORY_CONTROL_PUBLISH_BULK_BUFFER_WINDOW_DESCRIPTOR_WORDS,
                now,
            )?;
            (active, words)
        };
        let decoded = MemoryControlPublishBulkBufferWindowRequest::decode(
            &descriptor_words[..MEMORY_CONTROL_PUBLISH_BULK_BUFFER_WINDOW_DESCRIPTOR_WORDS],
        )?;
        let owner = process_object(decoded.owner_process())?;
        let owner_address_space = address_space_id(decoded.owner_address_space())?;
        let owner_start = lifecycle.start_fact(owner)?;
        if owner == current_start.process || owner_start.address_space != owner_address_space {
            return Err(KernelStatus::OperationDenied);
        }
        #[cfg(feature = "c4-memory-import")]
        if matches!(owner_start.context.subject, ExecutionSubject::System { .. } | ExecutionSubject::User { .. }) {
            if owner_start.address_space != owner_address_space {
                return Err(KernelStatus::StalePermit);
            }
            if decoded.is_peer_source() {
                let (profile, index, published, mapping, endpoint) = self.resolve_ordinary_peer_bulk_window(
                    ledger, lifecycle, current_start, active, endpoints, resident, fault, owner_start,
                    decoded.profile_key(), decoded.request_id(), now)?;
                let mode = match profile.mode {
                    MachineBulkBufferMode::ReadBorrowed => PageShareMode::ReadBorrowed,
                    MachineBulkBufferMode::WriteTransferred => PageShareMode::WriteTransferred,
                };
                let rights = if mode == PageShareMode::ReadBorrowed {BUFFER_READ} else {BUFFER_READ_WRITE};
                if let Some((buffer, found)) = objects.peer_bulk_buffer_for_request(
                    active.generation(), owner, decoded.request_id())? {
                    let expected = crate::buffer::PeerBulkBufferBinding::new(active.generation(),
                        decoded.request_id(), decoded.profile_key(), found.grant_deadline(), owner,
                        owner_address_space, mapping, endpoint, mode)?;
                    if expected != found || published != Some(decoded.request_id()) { return Err(KernelStatus::StalePermit); }
                    let (handle, cap) = lifecycle.handles(current_start.process)?.unique_occupied_handle_for_object(buffer)?
                        .ok_or(KernelStatus::StalePermit)?;
                    if cap.is_borrowed() || cap.is_coordinator_pinned() || cap.grant.bounds.rights != rights
                        || cap.grant.bounds.deadline != found.grant_deadline()
                        || cap.grant.bounds.operation_budget_ceiling != profile.operation_budget
                        || cap.grant.bounds.delegation_depth != 1 { return Err(KernelStatus::StalePermit); }
                    cap.grant.permits(rights, now, 0, objects.current_revocation(buffer)?).map_err(map_grant_use_error)?;
                    return Ok([handle.raw(),mapping.base,mapping.size]);
                }
                if published.is_some() { return Err(KernelStatus::StalePermit); }
                if lifecycle.handles(current_start.process)?.available() == 0 {return Err(KernelStatus::HandleTableFull);}
                if objects.buffer_available() == 0 {return Err(KernelStatus::ResourceExhausted);}
                let end = Deadline::new(now.ticks.checked_add(profile.deadline_window_ticks)
                    .ok_or(KernelStatus::ResourceExhausted)?,now.clock_epoch);
                let binding = crate::buffer::PeerBulkBufferBinding::new(active.generation(),decoded.request_id(),
                    decoded.profile_key(),end,owner,owner_address_space,mapping,endpoint,mode)?;
                let buffer = objects.create_peer_bulk_buffer(binding)?;
                let revocation = objects.current_revocation(buffer).expect("new peer Buffer revocation");
                let handle = lifecycle.live_handles(current_start.process).expect("checked MM handles")
                    .issue(buffer,GrantCeiling::new(GrantBounds::new(rights,end,profile.operation_budget,1),revocation))
                    .expect("checked MM handle capacity");
                self.bulk_profiles[index].as_mut().expect("checked ordinary profile")
                    .commit_publication(decoded.request_id(),owner_start,endpoint,buffer,None,None);
                return Ok([handle.raw(),mapping.base,mapping.size]);
            }
            let resolved = self.resolve_ordinary_bulk_window(ledger, lifecycle, current_start,
                active, endpoints, resident, fault, owner_start, decoded.profile_key(),
                decoded.request_id(), decoded.provider_reservation().ok_or(KernelStatus::OperationDenied)?,
                decoded.provider_gva(), now)?;
            return self.publish_local_bulk_window(lifecycle, current_start, objects, fault, now, resolved);
        }
        let (owner_blueprint, owner_receipt) =
            ledger.active_bulk_window_owner_runtime_facts_for_profile(owner_start, decoded.profile_key())?;
        if owner_receipt.address_space() != owner_address_space {
            return Err(KernelStatus::StalePermit);
        }
        let sealed =
            self.bulk_profile_binding(active, owner_blueprint.root_index, decoded.profile_key())?;
        if sealed.policy_set_digest() != owner_blueprint.bulk_buffer_window_policy_digest() {
            return Err(KernelStatus::StalePermit);
        }
        if sealed
            .published_request_id()
            .is_some_and(|published| published != decoded.request_id())
        {
            return Err(KernelStatus::StalePermit);
        }
        let profile = sealed.profile();
        let page_count =
            usize::try_from(profile.page_count).map_err(|_| KernelStatus::InvalidDescriptor)?;
        if page_count == 0 || page_count > MAX_BULK_BUFFER_MAPPING_PAGES {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let endpoint_capability = lifecycle.handles(owner)?.occupied_capability_at_slot(
            profile.endpoint_client_slot,
            HandleType::Endpoint,
            ENDPOINT_INVOKE,
        )?;
        if endpoint_capability.object != sealed.endpoint() {
            return Err(KernelStatus::StalePermit);
        }
        endpoint_capability
            .grant
            .permits(
                ENDPOINT_INVOKE,
                now,
                0,
                endpoints.current_revocation(endpoint_capability.object)?,
            )
            .map_err(map_grant_use_error)?;
        let mut resident_ids = [None; MAX_BULK_BUFFER_MAPPING_PAGES];
        let owner_mapping = lifecycle.resolve_boot_owned_window(
            owner_start,
            owner_address_space,
            owner_receipt.final_layout_digest(),
            profile.owner_mapping_index,
            page_count,
            &mut resident_ids,
        )?;
        for (page_index, resident_id) in resident_ids.iter().copied().take(page_count).enumerate() {
            let resident_id = resident_id.ok_or(KernelStatus::StalePermit)?;
            let fact = resident
                .boot_fact(resident_id)
                .ok_or(KernelStatus::StalePermit)?;
            let identity = fact.identity();
            if fact.page().resident_id() != resident_id
                || fact.source() != ResidentPageSource::OwnedInitialized
                || identity.generation() != owner_receipt.generation()
                || identity.root_index() != owner_blueprint.root_index
                || identity.mapping_index() != profile.owner_mapping_index
                || identity.page_index() as usize != page_index
                || identity.source_lease_epoch() != owner_receipt.source_lease_epoch()
            {
                return Err(KernelStatus::StalePermit);
            }
        }
        let mode = match profile.mode {
            MachineBulkBufferMode::ReadBorrowed => PageShareMode::ReadBorrowed,
            MachineBulkBufferMode::WriteTransferred => PageShareMode::WriteTransferred,
        };
        #[cfg(feature = "c4-memory-import")]
        if decoded.is_peer_source() {
            if endpoints.boot_peer_owner_binding(
                endpoint_capability.object,
                owner_start,
                owner_blueprint.root_index,
                owner_blueprint.initial_handle_plan_digest,
            )? {
                let rights = match mode {
                    PageShareMode::ReadBorrowed => BUFFER_READ,
                    PageShareMode::WriteTransferred => BUFFER_READ_WRITE,
                    PageShareMode::Private => unreachable!(),
                };
                if let Some((buffer, found)) = objects.peer_bulk_buffer_for_request(
                    owner_receipt.generation(), owner, decoded.request_id(),
                )? {
                    let expected = crate::buffer::PeerBulkBufferBinding::new(
                        owner_receipt.generation(), decoded.request_id(), decoded.profile_key(),
                        found.grant_deadline(), owner, owner_address_space, owner_mapping,
                        endpoint_capability.object, mode,
                    )?;
                    if sealed.published_request_id() != Some(decoded.request_id())
                        || expected != found
                    {
                        return Err(KernelStatus::StalePermit);
                    }
                    let (handle, capability) = lifecycle.handles(current_start.process)?
                        .unique_occupied_handle_for_object(buffer)?
                        .ok_or(KernelStatus::StalePermit)?;
                    if capability.is_borrowed()
                        || capability.is_coordinator_pinned()
                        || capability.grant.bounds.rights != rights
                        || capability.grant.bounds.deadline != found.grant_deadline()
                        || capability.grant.bounds.operation_budget_ceiling != profile.buffer_operation_budget
                        || capability.grant.bounds.delegation_depth != 1
                    {
                        return Err(KernelStatus::StalePermit);
                    }
                    capability.grant.permits(
                        rights, now, 0, objects.current_revocation(buffer)?,
                    ).map_err(map_grant_use_error)?;
                    return Ok([handle.raw(), owner_mapping.base, owner_mapping.size]);
                }
                if sealed.published_request_id().is_some() {
                    return Err(KernelStatus::StalePermit);
                }
                if lifecycle.handles(current_start.process)?.available() == 0 {
                    return Err(KernelStatus::HandleTableFull);
                }
                if objects.buffer_available() == 0 {
                    return Err(KernelStatus::ResourceExhausted);
                }
                let grant_deadline = Deadline::new(
                    now.ticks.checked_add(profile.buffer_deadline_window_ticks)
                        .ok_or(KernelStatus::ResourceExhausted)?,
                    now.clock_epoch,
                );
                let binding = crate::buffer::PeerBulkBufferBinding::new(
                    owner_receipt.generation(), decoded.request_id(), decoded.profile_key(),
                    grant_deadline, owner, owner_address_space, owner_mapping,
                    endpoint_capability.object, mode,
                )?;
                let buffer = objects.create_peer_bulk_buffer(binding)?;
                let revocation = objects.current_revocation(buffer)
                    .expect("new peer Buffer has a revocation stamp");
                let handle = lifecycle.live_handles(current_start.process)
                    .expect("preflighted MM handle table remains live")
                    .issue(buffer, GrantCeiling::new(
                        GrantBounds::new(rights, grant_deadline, profile.buffer_operation_budget, 1),
                        revocation,
                    ))
                    .expect("preflighted MM handle slot remains available");
                let profile = self.bulk_profiles[..self.bulk_profile_count]
                    .iter_mut()
                    .flatten()
                    .find(|binding| binding.matches_boot_owner(owner_blueprint.root_index)
                        && binding.profile_key() == decoded.profile_key().raw())
                    .expect("active peer profile was resolved above");
                // A peer source has no local provider projection or reservation. Only its
                // original boot profile/request publication is committed here.
                profile.commit_peer_publication(decoded.request_id());
                return Ok([handle.raw(), owner_mapping.base, owner_mapping.size]);
            }
            return Err(KernelStatus::OperationDenied);
        }
        #[cfg(feature = "c4-memory-import")]
        let provider_reservation = decoded
            .provider_reservation()
            .ok_or(KernelStatus::InvalidDescriptor)?;
        #[cfg(not(feature = "c4-memory-import"))]
        let provider_reservation = decoded.provider_reservation();
        let route = endpoints.route(endpoint_capability.object)?;
        self.validate_bulk_provider(
            owner,
            current_start.process,
            owner_blueprint,
            profile,
            route,
        )?;
        let provider_start = lifecycle.start_fact(route.provider)?;
        let (provider_blueprint, provider_receipt) =
            ledger.active_ready_root_runtime_facts(provider_start)?;
        if provider_receipt.address_space() != provider_start.address_space {
            return Err(KernelStatus::StalePermit);
        }
        let provider_mapping = self.derive_bulk_provider_mapping_for_binding(
            lifecycle,
            owner_blueprint,
            owner_mapping,
            sealed,
            provider_blueprint,
            provider_start,
            route,
            provider_reservation,
            decoded.provider_gva(),
            mode,
        )?;
        if provider_mapping.size != (profile.page_count as u64) * crate::vm::PAGE_SIZE {
            return Err(KernelStatus::StalePermit);
        }
        let profile_index = self.bulk_profiles[..self.bulk_profile_count].iter()
            .position(|binding| binding.is_some_and(|binding|
                binding.matches_boot_owner(owner_blueprint.root_index)
                    && binding.profile_key() == decoded.profile_key().raw()))
            .ok_or(KernelStatus::StalePermit)?;
        self.publish_local_bulk_window(lifecycle, current_start, objects, fault, now,
            ResolvedBulkWindow { generation: owner_receipt.generation(), request_id: decoded.request_id(),
                #[cfg(feature = "c4-memory-import")] anonymous_source: None,
                profile_key: decoded.profile_key(), profile_index:Some(profile_index),
                published_request_id: sealed.published_request_id(),
                operation_budget: profile.buffer_operation_budget,
                deadline_window_ticks: profile.buffer_deadline_window_ticks,
                owner_start, owner_mapping, endpoint: endpoint_capability.object, route,
                provider_start, provider_reservation, provider_mapping, mode })
    }

    #[cfg(feature = "c4-memory-import")]
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn resolve_ordinary_bulk_owner<
        const P: usize, const T: usize, const Q: usize, const H: usize,
        const AS: usize, const A: usize, PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize, const E: usize, const QUEUE: usize, const WT: usize,
        const WS: usize, const WR: usize, const RP: usize, const RA: usize, const F: usize,
    >(
        &self, ledger: &BootGenerationLedger,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>, current_mm: StartFact,
        active: ActiveMemoryControlFact,
        endpoints: &mut EndpointAuthority<'_, E, QUEUE, WT, WS, WR>,
        resident: &ResidentPageAuthority<RP, RA>, fault: &FaultDispatchAuthority<T, AS, F>,
        owner: StartFact, key: BulkBufferProfileKey, request_id: u64,
        now: Deadline,
    ) -> Result<(shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile, Option<usize>, Option<u64>,
        crate::lifecycle::MappingRecord, ObjectRef, Option<anonymous::CommittedAnonymousPage>), KernelStatus> {
        let generation = ledger.active_runtime_generation()?;
        ledger.validate_active_memory_control(active)?;
        if self.active_fact(active.object(), current_mm)? != active
            || active.generation() != generation
            || owner.process == current_mm.process
            || owner.context.workspace != current_mm.context.workspace
            || request_id == 0
        { return Err(KernelStatus::StalePermit); }
        self.preflight_ordinary_execution_owner(lifecycle, &owner, active)?;
        let profile = lifecycle.ordinary_bulk_window_policy(ledger, owner, key, now)?;
        let owner_table = lifecycle.handles(owner.process)?;
        let endpoint_capability = if profile.backing == shared::boot_policy::MachineOrdinaryBulkWindowBacking::CommittedAnonymous {
            owner_table.initial_capability_at_slot(profile.endpoint_client_slot, HandleType::Endpoint, ENDPOINT_INVOKE)?
        } else { owner_table.occupied_capability_at_slot(profile.endpoint_client_slot, HandleType::Endpoint, ENDPOINT_INVOKE)? };
        if endpoint_capability.is_borrowed() || endpoint_capability.is_coordinator_pinned() {
            return Err(KernelStatus::OperationDenied);
        }
        let endpoint = endpoint_capability.object;
        endpoint_capability.grant.permits(ENDPOINT_INVOKE, now, 0,
            endpoints.current_revocation(endpoint)?).map_err(map_grant_use_error)?;
        let mut selected = None;
        let mut published_request_id = None;
        for (index, binding) in self.bulk_profiles[..self.bulk_profile_count].iter().copied().enumerate() {
            if let Some(MemoryControlBulkProfileBinding::Ordinary { profile: approved, publication, last_request_id }) = binding {
                if approved != profile { continue; }
                if selected.replace(index).is_some() { return Err(KernelStatus::StalePermit); }
                published_request_id = publication.map(|published| published.request_id);
                if publication.is_none() && request_id <= last_request_id {
                    return Err(KernelStatus::StalePermit);
                }
                if publication.is_some_and(|published| !published.matches(request_id, owner, endpoint)) {
                    return Err(KernelStatus::StalePermit);
                }
            }
        }
        let profile_index = if matches!(owner.context.subject,ExecutionSubject::User{..}) {
            // User SourceId contains the actual LA user and cannot be a boot machine row.
            // Its live AS seal owns the projection; original Buffer bindings own replay.
            if selected.is_some(){return Err(KernelStatus::StalePermit);} None
        } else {Some(selected.ok_or(KernelStatus::OperationDenied)?)};
        let anonymous_source = match profile.backing {
            shared::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage { .. } => None,
            shared::boot_policy::MachineOrdinaryBulkWindowBacking::CommittedAnonymous =>
                Some(self.unique_committed_anonymous_bulk_page(lifecycle, resident, generation, owner,
                    |fact| ledger.validate_active_memory_control(fact))?),
        };
        let owner_mapping = if let Some(source) = &anonymous_source { source.mapping() } else {
            let mut pages = [None; MAX_BULK_BUFFER_MAPPING_PAGES];
            let mapping = lifecycle.resolve_ordinary_owned_bulk_window(owner, profile, current_mm.process, &mut pages)?;
            let view = fault.published_view_observation(owner.address_space, mapping.id)?;
            for (index, page) in pages.iter().copied().take(profile.page_count as usize).enumerate() {
                resident.validate_ordinary_bulk_owner_page(page.ok_or(KernelStatus::StalePermit)?,
                    generation, owner.address_space, mapping, view, index)?;
            }
            mapping
        };
        Ok((profile, profile_index, published_request_id, owner_mapping, endpoint, anonymous_source))
    }

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub(crate) fn resolve_ordinary_peer_bulk_window<
        const P: usize, const T: usize, const Q: usize, const H: usize,
        const AS: usize, const A: usize, PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize, const E: usize, const QUEUE: usize, const WT: usize,
        const WS: usize, const WR: usize, const RP: usize, const RA: usize, const F: usize,
    >(
        &self, ledger: &BootGenerationLedger,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>, current_mm: StartFact,
        active: ActiveMemoryControlFact,
        endpoints: &mut EndpointAuthority<'_, E, QUEUE, WT, WS, WR>,
        resident: &ResidentPageAuthority<RP, RA>, fault: &FaultDispatchAuthority<T, AS, F>,
        owner: StartFact, key: BulkBufferProfileKey, request_id: u64,
        now: Deadline,
    ) -> Result<(shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile, usize, Option<u64>,
        crate::lifecycle::MappingRecord, ObjectRef), KernelStatus> {
        let (profile, index, published, mapping, endpoint, anonymous) =
            self.resolve_ordinary_bulk_owner(ledger, lifecycle, current_mm, active, endpoints,
                resident, fault, owner, key, request_id, now)?;
        if anonymous.is_some() { return Err(KernelStatus::OperationDenied); }
        let assembler = lifecycle.ordinary_local_workspace_peer_owner(ledger, owner, endpoint)?;
        let (root, _) = ledger.active_ready_root_runtime_facts(assembler)?;
        if !endpoints.boot_peer_owner_binding(endpoint, assembler, root.root_index,
            root.initial_handle_plan_digest)? { return Err(KernelStatus::OperationDenied); }
        Ok((profile, index.ok_or(KernelStatus::OperationDenied)?, published, mapping, endpoint))
    }

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub(crate) fn resolve_ordinary_bulk_window<
        const P: usize, const T: usize, const Q: usize, const H: usize,
        const AS: usize, const A: usize, PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize, const E: usize, const QUEUE: usize, const WT: usize,
        const WS: usize, const WR: usize, const RP: usize, const RA: usize, const F: usize,
    >(
        &self, ledger: &BootGenerationLedger,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>, current_mm: StartFact,
        active: ActiveMemoryControlFact,
        endpoints: &mut EndpointAuthority<'_, E, QUEUE, WT, WS, WR>,
        resident: &ResidentPageAuthority<RP, RA>, fault: &FaultDispatchAuthority<T, AS, F>,
        owner: StartFact, key: BulkBufferProfileKey, request_id: u64,
        provider_reservation: shared::kernel_abi::VirtualLayoutReservationId,
        provider_gva: u64, now: Deadline,
    ) -> Result<ResolvedBulkWindow, KernelStatus> {
        let (profile, profile_index, published_request_id, owner_mapping, endpoint, anonymous_source) =
            self.resolve_ordinary_bulk_owner(ledger, lifecycle, current_mm, active, endpoints,
                resident, fault, owner, key, request_id, now)?;
        let generation = active.generation();
        let route = endpoints.route(endpoint)?;
        let provider_start = lifecycle.start_fact(route.provider)?;
        let provider_identity = lifecycle.sealed_caller(route.provider)?;
        let provider_matches = match provider_start.context.subject {
            ExecutionSubject::BootRoot { .. } => {
                let (blueprint, receipt) = ledger.active_ready_root_runtime_facts(provider_start)?;
                if anonymous_source.is_some() {
                    let (birth, _) = lifecycle.ordinary_live_namespace_birth(owner.process, owner.lifecycle_epoch)?
                        .ok_or(KernelStatus::StalePermit)?;
                    let assembler = lifecycle.start_fact(birth.source_owner)?;
                    let (assembler_blueprint, _) = ledger.active_started_root_runtime_facts(assembler)?;
                    if assembler_blueprint.root_index != shared::boot_policy::M1_SYSTEM_ROOT_COUNT - 1
                        || assembler.context.workspace != owner.context.workspace {
                        return Err(KernelStatus::OperationDenied);
                    }
                    // Rejoin the actual initial seed Endpoint retained by the original Assembler.
                    // Its object identity and ready provider own the route; interface names do not.
                    let seeds = lifecycle.handles(assembler.process)?;
                    let seed = (0..H as u32).any(|slot| seeds.initial_capability_at_slot(slot,
                        HandleType::Endpoint, ENDPOINT_INVOKE).is_ok_and(|cap| cap.object == endpoint));
                    let provider_table = lifecycle.handles(provider_start.process)?;
                    let receive = (0..H as u32).any(|slot| provider_table.initial_capability_at_slot(slot,
                        HandleType::Endpoint, crate::endpoint::ENDPOINT_RECEIVE).is_ok_and(|cap| cap.object == endpoint));
                    seed && receive && receipt.address_space() == provider_start.address_space
                        && blueprint.role == ledger.runtime_root_role(blueprint.root_index)?
                } else {
                    let raw = shared::system_boot::C3_RAW_STORE_ROOT_INDEX;
                    blueprint.root_index == raw && blueprint.role == ledger.runtime_root_role(raw)?
                        && receipt.address_space() == provider_start.address_space
                        && route.publication.interface_id == shared::raw_store_service::RAW_STORE_SERVICE_INTERFACE_ID
                        && route.publication.interface_revision == shared::raw_store_service::RAW_STORE_SERVICE_INTERFACE_REVISION
                        && route.publication.operation_set_id == shared::raw_store_service::RAW_STORE_SERVICE_OPERATION_SET_ID
                }
            }
            ExecutionSubject::System { .. } => {
                self.preflight_ordinary_execution_owner(lifecycle, &provider_start, active)?;
                let (birth, _) = lifecycle.ordinary_live_namespace_birth(provider_start.process, provider_start.lifecycle_epoch)?
                    .ok_or(KernelStatus::StalePermit)?;
                let (source, _) = birth.checked_target.ok_or(KernelStatus::OperationDenied)?;
                let table = lifecycle.handles(provider_start.process)?;
                let (handle, capability) = table.unique_occupied_handle_for_object(endpoint)?
                    .ok_or(KernelStatus::OperationDenied)?;
                let provider_slot = handle.decode().ok_or(KernelStatus::StalePermit)?.slot;
                let spec = (0..birth.plan.extra_count()).filter_map(|i| birth.plan.extra(i))
                    .find(|spec| spec.slot == provider_slot).ok_or(KernelStatus::OperationDenied)?;
                let user_owner=matches!(owner.context.subject,ExecutionSubject::User{..});
                let destination_matches = if user_owner {
                    let (owner_birth,_) = lifecycle.ordinary_live_namespace_birth(owner.process,owner.lifecycle_epoch)?
                        .ok_or(KernelStatus::StalePermit)?;
                    let expected=match profile.endpoint_client_slot {
                        6=>shared::vfs_service::interface(),7=>shared::environment_service::interface(),
                        _=>return Err(KernelStatus::OperationDenied),
                    };
                    birth.source_owner==owner_birth.source_owner && route.publication.interface_id==expected.interface_id
                        &&route.publication.interface_revision==expected.interface_revision
                } else {match profile.backing {
                    shared::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage { .. } =>
                        route.publication.interface_id == shared::identity_service::INTERFACE_ID
                            && route.publication.interface_revision == shared::identity_service::INTERFACE_REVISION
                            && route.publication.operation_set_id == shared::identity_service::OPERATION_SET_ID,
                    shared::boot_policy::MachineOrdinaryBulkWindowBacking::CommittedAnonymous => true,
                }};
                let original_provider = !anonymous_source.is_some() || handle.decode().is_some_and(|parts| parts.generation == 1);
                (user_owner || source == profile.source_object_id) && destination_matches && original_provider && spec.kind == HandleType::Endpoint
                    && spec.rights & shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE != 0
                    && capability.grant.bounds.rights == Rights::from_bits(spec.rights)
                    && !capability.is_borrowed() && !capability.is_coordinator_pinned()
            }
            _ => false,
        };
        if !provider_matches || route.provider == owner.process || route.provider == current_mm.process
            || provider_start.context.workspace != owner.context.workspace
            || route.publication.package_instance_id != [provider_identity.package_instance.raw(), 0]
            || route.publication.workspace_id != [provider_identity.workspace.workspace.raw(), 0]
            || route.endpoint_epoch == 0 || !route.publication.is_well_formed()
        { return Err(KernelStatus::OperationDenied); }
        let mode = match profile.mode {
            MachineBulkBufferMode::ReadBorrowed => PageShareMode::ReadBorrowed,
            MachineBulkBufferMode::WriteTransferred => PageShareMode::WriteTransferred,
        };
        let provider_mapping = lifecycle.derive_bulk_provider_mapping(provider_start, owner_mapping,
            provider_reservation, provider_gva, mode)?;
        Ok(ResolvedBulkWindow { generation, request_id, profile_key: key, profile_index, published_request_id,
            operation_budget: profile.operation_budget, deadline_window_ticks: profile.deadline_window_ticks,
            owner_start: owner, owner_mapping, endpoint, route, provider_start,
            provider_reservation, provider_mapping, mode, anonymous_source })
    }

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn publish_local_bulk_window<
        const P: usize, const T: usize, const Q: usize, const H: usize,
        const AS: usize, const A: usize, PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize, const B: usize, const BYTES: usize, const D: usize, const DA: usize,
        const F: usize,
    >(
        &mut self, lifecycle: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        current_start: StartFact, objects: &mut ObjectAuthority<B, BYTES, D, DA>,
        fault: &mut FaultDispatchAuthority<T, AS, F>, now: Deadline, resolved: ResolvedBulkWindow,
    ) -> Result<[u64; 3], KernelStatus> {
        let owner_start = resolved.owner_start;
        let owner = owner_start.process;
        let owner_address_space = owner_start.address_space;
        let owner_mapping = resolved.owner_mapping;
        let route = resolved.route;
        let provider_start = resolved.provider_start;
        let provider_reservation = resolved.provider_reservation;
        let provider_mapping = resolved.provider_mapping;
        let mode = resolved.mode;
        let rights = match mode {
            PageShareMode::ReadBorrowed => BUFFER_READ,
            PageShareMode::WriteTransferred => BUFFER_READ_WRITE,
            PageShareMode::Private => unreachable!("machine bulk profiles exclude Private"),
        };

        if let Some((buffer, found_binding)) = objects.bulk_buffer_for_request(
            resolved.generation,
            owner,
            resolved.request_id,
        )? {
            if resolved.profile_index.is_some() && resolved.published_request_id != Some(resolved.request_id) {
                return Err(KernelStatus::StalePermit);
            }
            let expected = crate::buffer::BulkBufferBinding::from_mm_authority(
                resolved.generation,
                resolved.request_id,
                resolved.profile_key,
                found_binding.grant_deadline(),
                owner,
                owner_address_space,
                owner_mapping,
                0,
                owner_mapping.size,
                resolved.endpoint,
                route.endpoint_epoch,
                route.publication,
                route.provider,
                provider_start.address_space,
                provider_reservation,
                provider_mapping,
                mode,
            )?;
            if expected != found_binding
                || lifecycle
                    .bulk_layout_reservation(buffer, provider_reservation)?
                    .provider_mapping()
                    != provider_mapping
            {
                return Err(KernelStatus::StalePermit);
            }
            let view = fault
                .published_view_observation(provider_start.address_space, provider_mapping.id)?;
            if !view.matches_record(provider_mapping)
                || view.state != crate::fault::MappingViewState::Active
            {
                return Err(KernelStatus::StalePermit);
            }
            let buffer_revocation = objects.current_revocation(buffer)?;
            let (handle, capability) = lifecycle
                .handles(current_start.process)?
                .unique_occupied_handle_for_object(buffer)?
                .ok_or(KernelStatus::StalePermit)?;
            if capability.is_borrowed()
                || capability.is_coordinator_pinned()
                || capability.grant.bounds.rights != rights
                || capability.grant.bounds.deadline != found_binding.grant_deadline()
                || capability.grant.bounds.operation_budget_ceiling
                    != resolved.operation_budget
                || capability.grant.bounds.delegation_depth != 1
            {
                return Err(KernelStatus::StalePermit);
            }
            capability
                .grant
                .permits(rights, now, 0, buffer_revocation)
                .map_err(map_grant_use_error)?;
            return Ok([handle.raw(), owner_mapping.base, owner_mapping.size]);
        }

        // A closed or reclaimed Buffer cannot turn the consumed profile into a fresh grant.
        if resolved.published_request_id.is_some() {
            return Err(KernelStatus::StalePermit);
        }

        if lifecycle.handles(current_start.process)?.available() == 0 {
            return Err(KernelStatus::HandleTableFull);
        }
        if objects.buffer_available() == 0 {
            return Err(KernelStatus::ResourceExhausted);
        }
        let grant_deadline = Deadline::new(
            now.ticks
                .checked_add(resolved.deadline_window_ticks)
                .ok_or(KernelStatus::ResourceExhausted)?,
            now.clock_epoch,
        );
        let binding = crate::buffer::BulkBufferBinding::from_mm_authority(
            resolved.generation,
            resolved.request_id,
            resolved.profile_key,
            grant_deadline,
            owner,
            owner_address_space,
            owner_mapping,
            0,
            owner_mapping.size,
            resolved.endpoint,
            route.endpoint_epoch,
            route.publication,
            route.provider,
            provider_start.address_space,
            provider_reservation,
            provider_mapping,
            mode,
        )?;
        let provider_view = fault.preflight_custody_latent_view_install(
            provider_start.address_space,
            provider_start.process,
            provider_mapping,
        )?;
        let prepared_buffer = objects
            .reserve_bulk_buffer(provider_reservation)
            .map_err(|status| {
                if status == KernelStatus::AlreadyCompleted {
                    KernelStatus::StalePermit
                } else {
                    status
                }
            })?;
        #[cfg(feature = "c4-memory-import")]
        let projected = if let Some(source) = &resolved.anonymous_source {
            lifecycle.project_committed_anonymous_bulk_reservation(fault, &prepared_buffer, binding, source)
        } else { lifecycle.project_bulk_layout_reservation(fault, &prepared_buffer, binding) };
        #[cfg(not(feature = "c4-memory-import"))]
        let projected = lifecycle.project_bulk_layout_reservation(fault, &prepared_buffer, binding);
        if let Err(status) = projected {
            objects.abort_bulk_buffer(prepared_buffer);
            return Err(if status == KernelStatus::AlreadyCompleted {
                KernelStatus::StalePermit
            } else {
                status
            });
        }
        // All fallible work is complete under the same runtime mutation gate. The lifecycle
        // projection checked both AS generations and mutation slots; this view is still PTE-free.
        fault.commit_dynamic_view_install(provider_view);
        let buffer = objects.commit_bulk_buffer(prepared_buffer, binding);
        let buffer_revocation = objects
            .current_revocation(buffer)
            .expect("committed bulk Buffer must expose its exact revocation stamp");
        let grant = GrantCeiling::new(
            GrantBounds::new(rights, grant_deadline, resolved.operation_budget, 1),
            buffer_revocation,
        );
        let handle = lifecycle
            .live_handles(current_start.process)
            .expect("bulk publication preflight fixed the live MM HandleTable")
            .issue(buffer, grant)
            .expect("bulk publication preflight fixed one MM HandleTable slot");
        if let Some(index)=resolved.profile_index {
            let profile = self.bulk_profiles[index].as_mut()
                .expect("bulk publication preflight fixed the active profile");
            profile.commit_publication(resolved.request_id, owner_start, resolved.endpoint, buffer,
                Some(provider_reservation), #[cfg(feature = "c4-memory-import")]
                resolved.anonymous_source.as_ref().map(|source| source.identity()));
        }
        Ok([handle.raw(), owner_mapping.base, owner_mapping.size])
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn preflight_source_factory_request<O: ObjectAccess, const H: usize>(
        &self,
        current_start: StartFact,
        table: &HandleTable<H>,
        objects: &O,
        request: CapInvokeRequest,
        now: Deadline,
        units: u64,
        validate_active: impl FnOnce(ActiveMemoryControlFact) -> Result<(), KernelStatus>,
    ) -> Result<
        (
            ActiveMemoryControlFact,
            shared::memory_control_source::MemoryControlSourceRequest,
        ),
        KernelStatus,
    > {
        let (active, words) = self.preflight_source_factory_words(
            current_start, table, objects, request, now, units, validate_active,
        )?;
        Ok((active, shared::memory_control_source::MemoryControlSourceRequest::from_words(&words)?))
    }

    /// Common current-MM capability/snapshot gate. New source subrequests share the original
    /// operation and its exact descriptor size; the typed caller decides what those words mean.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn preflight_source_factory_words<O: ObjectAccess, const H: usize>(
        &self, current_start: StartFact, table: &HandleTable<H>, objects: &O,
        request: CapInvokeRequest, now: Deadline, units: u64,
        validate_active: impl FnOnce(ActiveMemoryControlFact) -> Result<(), KernelStatus>,
    ) -> Result<(ActiveMemoryControlFact,
        [u64; shared::memory_control_source::MEMORY_CONTROL_SOURCE_DESCRIPTOR_WORDS]), KernelStatus> {
        validate_request_shape(request, now)?;
        if request.control.operation()
            != shared::kernel_abi::MEMORY_CONTROL_OPERATION_SOURCE_FACTORY
        {
            return Err(KernelStatus::UnsupportedOperation);
        }
        let (right, count) = operation_contract(request.control.operation())?;
        let capability = *table.resolve(request.target, HandleType::MemoryControl, right)?;
        let revocation = self.current_revocation_for(capability.object)?;
        let deadline = Deadline::new(request.deadline.ticks, request.deadline.clock_epoch);
        capability
            .grant
            .permits(right, deadline, units, revocation)
            .map_err(map_grant_use_error)?;
        let active = self.active_fact(capability.object, current_start)?;
        validate_active(active)?;
        let words = read_descriptor_words(table, objects, request.descriptor, count, now)?;
        Ok((active, words[..count].try_into().map_err(|_| KernelStatus::InvalidDescriptor)?))
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn preflight_ordinary_creator_request<O: ObjectAccess, const H: usize>(
        &self, current_start: StartFact, table: &HandleTable<H>, objects: &O,
        request: CapInvokeRequest, now: Deadline,
        validate_active: impl FnOnce(ActiveMemoryControlFact) -> Result<(), KernelStatus>,
    ) -> Result<(ActiveMemoryControlFact, shared::memory_control_ordinary::MemoryControlOrdinaryDescriptor), KernelStatus> {
        validate_request_shape(request, now)?;
        if request.control.operation() != shared::kernel_abi::MEMORY_CONTROL_OPERATION_ORDINARY_CREATOR {
            return Err(KernelStatus::UnsupportedOperation);
        }
        let (right, count) = operation_contract(request.control.operation())?;
        let cap = *table.resolve(request.target, HandleType::MemoryControl, right)?;
        cap.grant.permits(right, Deadline::new(request.deadline.ticks, request.deadline.clock_epoch),
            1, self.current_revocation_for(cap.object)?).map_err(map_grant_use_error)?;
        let active = self.active_fact(cap.object, current_start)?;
        validate_active(active)?;
        let words = read_descriptor_words(table, objects, request.descriptor, count, now)?;
        Ok((active, shared::memory_control_ordinary::MemoryControlOrdinaryDescriptor::from_words(&words[..count])?))
    }

    /// Recheck the already decoded immutable snapshot during a single creating gate.
    /// Output/cache mutation cannot modify this Buffer or its capability. Keeping this
    /// check independent of ObjectAuthority permits disjoint cache mutation without
    /// manufacturing an aliased whole-object borrow across an HS exchange.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn recheck_ordinary_creating_call<const H: usize>(
        &self,
        current_start: StartFact,
        table: &HandleTable<H>,
        request: CapInvokeRequest,
        descriptor: crate::capability::Capability,
        active: ActiveMemoryControlFact,
        now: Deadline,
    ) -> Result<(), KernelStatus> {
        validate_request_shape(request, now)?;
        if request.control.operation() != shared::kernel_abi::MEMORY_CONTROL_OPERATION_ORDINARY_CREATOR {
            return Err(KernelStatus::UnsupportedOperation);
        }
        let (right, _) = operation_contract(request.control.operation())?;
        let cap = table.resolve(request.target, HandleType::MemoryControl, right)?;
        cap.grant.permits(right,
            Deadline::new(request.deadline.ticks, request.deadline.clock_epoch), 1,
            self.current_revocation_for(cap.object)?).map_err(map_grant_use_error)?;
        if self.active_fact(cap.object, current_start)? != active
            || *table.resolve(request.descriptor, HandleType::Buffer, BUFFER_READ)? != descriptor
        {
            return Err(KernelStatus::StalePermit);
        }
        descriptor.grant.permits(BUFFER_READ, now, 0, descriptor.grant.revocation)
            .map_err(map_grant_use_error)
    }

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn dispatch_device_layout_inner<
        O: ObjectAccess,
        V: FnOnce(ActiveMemoryControlFact) -> Result<(), KernelStatus>,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const CALLER_HANDLES: usize,
        const FAULT_VIEWS: usize,
    >(
        &self,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        current_start: StartFact,
        caller_table: &HandleTable<CALLER_HANDLES>,
        objects: &O,
        fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, FAULT_VIEWS>,
        request: CapInvokeRequest,
        now: Deadline,
        validate_active: V,
    ) -> Result<[u64; 3], KernelStatus> {
        validate_request_shape(request, now)?;
        let (required_right, descriptor_words) = operation_contract(request.control.operation())?;
        let capability =
            *caller_table.resolve(request.target, HandleType::MemoryControl, required_right)?;
        let requested_deadline =
            Deadline::new(request.deadline.ticks, request.deadline.clock_epoch);
        let current_revocation = self.current_revocation_for(capability.object)?;
        capability
            .grant
            .permits(required_right, requested_deadline, 0, current_revocation)
            .map_err(map_grant_use_error)?;
        let active = self.active_fact(capability.object, current_start)?;
        validate_active(active)?;

        let words = read_descriptor_words(
            caller_table,
            objects,
            request.descriptor,
            descriptor_words,
            now,
        )?;
        if request.control.operation() == MEMORY_CONTROL_OPERATION_PUBLISH_PINNED_DMA_WINDOW {
            // The v3 wire and grant are intentionally live before the composite mutation. A
            // canonical descriptor still fails closed until the policy/import/resident/device
            // transaction can publish the Buffer atomically; no layout or pin effect occurred.
            MemoryControlPublishPinnedDmaWindowRequest::decode(&words[..descriptor_words])?;
            return Err(KernelStatus::UnsupportedOperation);
        }
        if request.control.operation() == MEMORY_CONTROL_OPERATION_PUBLISH_BULK_BUFFER_WINDOW {
            // The target projection has to come from SYSTEM MM's sealed profile import. Until
            // that bridge is wired into this production owner, canonical op6 remains effect-free.
            MemoryControlPublishBulkBufferWindowRequest::decode(&words[..descriptor_words])?;
            return Err(KernelStatus::UnsupportedOperation);
        }
        let decoded = MemoryControlDeviceLayoutRequest::decode(
            request.control.operation(),
            &words[..descriptor_words],
        )?;
        capability
            .grant
            .permits(
                required_right,
                requested_deadline,
                decoded.operation_units(),
                current_revocation,
            )
            .map_err(map_grant_use_error)?;

        match decoded {
            MemoryControlDeviceLayoutRequest::Project {
                address_space,
                reservation,
                gva,
                length,
                writable,
            } => {
                lifecycle.project_device_layout_reservation(
                    fault,
                    address_space_id(address_space)?,
                    reservation,
                    gva,
                    length,
                    writable,
                )?;
                Ok([0; 3])
            }
            MemoryControlDeviceLayoutRequest::Cancel {
                address_space,
                reservation,
            } => {
                lifecycle.release_unconsumed_device_layout_reservation(
                    address_space_id(address_space)?,
                    reservation,
                )?;
                Ok([0; 3])
            }
            MemoryControlDeviceLayoutRequest::Observe {
                address_space,
                reservation,
            } => Ok(lifecycle
                .observe_device_layout_reservation(address_space_id(address_space)?, reservation)?
                .to_result_words()),
            MemoryControlDeviceLayoutRequest::AcknowledgeRelease {
                address_space,
                reservation,
            } => {
                lifecycle.acknowledge_device_layout_release(
                    address_space_id(address_space)?,
                    reservation,
                )?;
                Ok([0; 3])
            }
        }
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn dispatch_device_layout_for_test<
        O: ObjectAccess,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const CALLER_HANDLES: usize,
        const FAULT_VIEWS: usize,
    >(
        &self,
        active_generation: BootGenerationId,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        current_start: StartFact,
        caller_table: &HandleTable<CALLER_HANDLES>,
        objects: &O,
        fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, FAULT_VIEWS>,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> TrapResultWords {
        let result = self.dispatch_device_layout_inner(
            lifecycle,
            current_start,
            caller_table,
            objects,
            fault,
            request,
            now,
            |active| {
                if active.generation() == active_generation {
                    Ok(())
                } else {
                    Err(KernelStatus::StalePermit)
                }
            },
        );
        match result {
            Ok(words) => TrapResultWords {
                words: [KernelStatus::Success as u64, words[0], words[1], words[2]],
            },
            Err(status) => TrapResultWords {
                words: [status as u64, 0, 0, 0],
            },
        }
    }

    pub(crate) fn preflight_revoke(
        &self,
        object: ObjectRef,
        current_start: StartFact,
    ) -> Result<PreparedMemoryControlRevocation, KernelStatus> {
        match self.slot {
            MemoryControlSlot::Active {
                object_generation,
                binding,
                initial_handle_table,
                start,
                control_epoch,
                dma_profile_digest,
                bulk_profile_digest,
            } if matches_object(object, object_generation) && current_start == start => {
                Ok(PreparedMemoryControlRevocation {
                    object,
                    object_generation,
                    binding,
                    initial_handle_table,
                    start,
                    control_epoch,
                    dma_profile_digest,
                    bulk_profile_digest,
                })
            }
            MemoryControlSlot::Active { .. } => Err(KernelStatus::StalePermit),
            MemoryControlSlot::Revoking { .. } => Err(KernelStatus::AlreadyCompleted),
            MemoryControlSlot::Prepared { .. } | MemoryControlSlot::Minted { .. } => {
                Err(KernelStatus::WrongState)
            }
            MemoryControlSlot::Vacant { .. } | MemoryControlSlot::Retired => {
                Err(KernelStatus::StaleHandle)
            }
        }
    }

    /// Ready-MM D90 admission for the exact MemoryControl fact retained by the generation ledger.
    /// Fresh may only cross Active -> Revoking; replay observes the identical historical Active
    /// fact already retained in Revoking and cannot produce another revocation plan.
    pub(crate) fn prepare_d90_revocation(
        &self,
        expected: ActiveMemoryControlFact,
        replay: bool,
    ) -> Result<Option<PreparedMemoryControlRevocation>, KernelStatus> {
        let (
            object_generation,
            binding,
            initial_handle_table,
            start,
            control_epoch,
            dma_profile_digest,
            bulk_profile_digest,
        ) = match (self.slot, replay) {
            (
                MemoryControlSlot::Active {
                    object_generation,
                    binding,
                    initial_handle_table,
                    start,
                    control_epoch,
                    dma_profile_digest,
                    bulk_profile_digest,
                },
                false,
            )
            | (
                MemoryControlSlot::Revoking {
                    object_generation,
                    binding,
                    initial_handle_table,
                    start,
                    control_epoch,
                    dma_profile_digest,
                    bulk_profile_digest,
                },
                true,
            ) => (
                object_generation,
                binding,
                initial_handle_table,
                start,
                control_epoch,
                dma_profile_digest,
                bulk_profile_digest,
            ),
            (MemoryControlSlot::Active { .. }, true) => return Err(KernelStatus::WrongState),
            (MemoryControlSlot::Revoking { .. }, false) => {
                return Err(KernelStatus::AlreadyCompleted);
            }
            (MemoryControlSlot::Prepared { .. } | MemoryControlSlot::Minted { .. }, _) => {
                return Err(KernelStatus::WrongState);
            }
            (MemoryControlSlot::Vacant { .. } | MemoryControlSlot::Retired, _) => {
                return Err(KernelStatus::StaleHandle);
            }
        };
        let object = ObjectRef::new(
            HandleType::MemoryControl,
            MEMORY_CONTROL_SLOT,
            object_generation,
        )
        .expect("active MemoryControl generation remains representable");
        let actual = active_fact(
            object,
            binding,
            initial_handle_table,
            start,
            control_epoch,
            dma_profile_digest,
            bulk_profile_digest,
        );
        if actual != expected {
            return Err(KernelStatus::StalePermit);
        }
        if replay {
            Ok(None)
        } else {
            self.preflight_revoke(expected.object(), expected.start())
                .map(Some)
        }
    }

    pub(crate) fn commit_begin_revocation(&mut self, plan: PreparedMemoryControlRevocation) {
        self.commit_begin_revocation_ref(&plan);
    }

    /// Formal D90 keeps the move-only plan in its original scratch until the outer composite
    /// consumes that scratch. Borrowing the validated fields avoids a second aggregate copy on
    /// the continuation stack; the exact Active comparison still precedes the only transition.
    pub(crate) fn commit_begin_revocation_ref(&mut self, plan: &PreparedMemoryControlRevocation) {
        match self.slot {
            MemoryControlSlot::Active {
                object_generation,
                binding,
                initial_handle_table,
                start,
                control_epoch,
                dma_profile_digest,
                bulk_profile_digest,
            } if object_generation == plan.object_generation
                && binding == plan.binding
                && initial_handle_table == plan.initial_handle_table
                && start == plan.start
                && control_epoch == plan.control_epoch
                && dma_profile_digest == plan.dma_profile_digest
                && bulk_profile_digest == plan.bulk_profile_digest
                && matches_object(plan.object, object_generation) => {}
            _ => unreachable!("MemoryControl revocation preflight must remain in one D90 gate"),
        }
        self.slot = MemoryControlSlot::Revoking {
            object_generation: plan.object_generation,
            binding: plan.binding,
            initial_handle_table: plan.initial_handle_table,
            start: plan.start,
            control_epoch: plan.control_epoch,
            dma_profile_digest: plan.dma_profile_digest,
            bulk_profile_digest: plan.bulk_profile_digest,
        };
    }

    pub(crate) const fn phase(&self) -> MemoryControlPhase {
        match self.slot {
            MemoryControlSlot::Vacant { .. } => MemoryControlPhase::Vacant,
            MemoryControlSlot::Minted { .. } => MemoryControlPhase::Minted,
            MemoryControlSlot::Prepared { .. } => MemoryControlPhase::Prepared,
            MemoryControlSlot::Active { .. } => MemoryControlPhase::Active,
            MemoryControlSlot::Revoking { .. } => MemoryControlPhase::Revoking,
            MemoryControlSlot::Retired => MemoryControlPhase::Retired,
        }
    }

    /// Validate removal of the exact MM observation after its D90 revocation closure.
    /// Revoking remains the authoritative generation fact; ordinary final close must not
    /// reinterpret Vacant or max-generation Retired as proof of that closure.
    pub(crate) fn preflight_final_observation_release(
        &self,
        object: ObjectRef,
        termination: &TerminationFact,
    ) -> Result<(), KernelStatus> {
        let (object_generation, start) = match self.slot {
            MemoryControlSlot::Revoking {
                object_generation,
                start,
                ..
            } => (object_generation, start),
            MemoryControlSlot::Minted { .. }
            | MemoryControlSlot::Prepared { .. }
            | MemoryControlSlot::Active { .. }
            | MemoryControlSlot::Vacant { .. }
            | MemoryControlSlot::Retired => return Err(KernelStatus::WrongState),
        };
        if !matches_object(object, object_generation)
            || termination.cause == TerminationCause::StartFailed
            || termination.process != start.process
            || termination.lifecycle_epoch != start.lifecycle_epoch
            || termination.address_space != Some(start.address_space)
            || termination.context != Some(start.context)
        {
            return Err(KernelStatus::StalePermit);
        }
        let count = termination.attachment_count as usize;
        if count > termination.attachments.len() {
            return Err(KernelStatus::StalePermit);
        }
        let exact_count = termination.attachments[..count]
            .iter()
            .flatten()
            .filter(|found| **found == object)
            .count();
        if exact_count != 1 {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// D127 terminal leaf admission. The retained Active fact is replayed through the existing
    /// Revoking proof, then the original canonical profile prefixes are rehashed before any
    /// profile storage is cleared. This proves only MemoryControl state retirement; physical
    /// DMA/Bulk closure remains owned by the surrounding final-release composite.
    pub(crate) fn preflight_retire(
        &self,
        expected: ActiveMemoryControlFact,
        termination: &TerminationFact,
    ) -> Result<(), KernelStatus> {
        if !self.ordinary_creator_retirement_ready() {
            return Err(KernelStatus::WouldBlock);
        }
        #[cfg(feature = "c4-memory-import")]
        if !self.anonymous_exit_complete() || self.cache_namespace_prepare_pending() {
            return Err(KernelStatus::WouldBlock);
        }
        if self.prepare_d90_revocation(expected, true)?.is_some() {
            return Err(KernelStatus::StalePermit);
        }
        self.preflight_final_observation_release(expected.object(), termination)?;
        let (binding, dma_profile_digest, bulk_profile_digest) = match self.slot {
            MemoryControlSlot::Revoking {
                binding,
                dma_profile_digest,
                bulk_profile_digest,
                ..
            } => (binding, dma_profile_digest, bulk_profile_digest),
            _ => return Err(KernelStatus::WrongState),
        };
        if self.dma_profile_count > self.dma_profiles.len()
            || self.bulk_profile_count > self.bulk_profiles.len()
            || self.dma_profile_count != binding.dma_profile_count
            || self.bulk_profile_count != binding.bulk_profile_count
            || self.dma_profiles[self.dma_profile_count..]
                .iter()
                .any(Option::is_some)
            || self.bulk_profiles[self.bulk_profile_count..]
                .iter()
                .any(Option::is_some)
        {
            return Err(KernelStatus::StalePermit);
        }
        let dma_digest = memory_control_dma_profile_digest(
            binding.generation,
            binding.registry_digest,
            &self.dma_profiles[..self.dma_profile_count],
        )?;
        let bulk_digest = memory_control_bulk_profile_digest(
            binding.generation,
            binding.registry_digest,
            &self.bulk_profiles[..self.bulk_profile_count],
        )?;
        if dma_digest != expected.dma_profile_digest()
            || dma_digest != dma_profile_digest
            || bulk_digest != expected.bulk_profile_digest()
            || bulk_digest != bulk_profile_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// Infallibly retire the exact Revoking observation after the outer final-release gate has
    /// proved all physical closures. The preflight above is repeated as the same-gate assertion.
    pub(crate) fn commit_retire(
        &mut self,
        expected: ActiveMemoryControlFact,
        termination: &TerminationFact,
    ) {
        assert!(self.preflight_retire(expected, termination).is_ok());
        self.dma_profiles.fill(None);
        self.dma_profile_count = 0;
        self.bulk_profiles.fill(None);
        self.bulk_profile_count = 0;
        for operation in &mut self.ordinary_creator_operations {
            *operation = None;
        }
        self.slot = MemoryControlSlot::Retired;
    }

    fn current_revocation_for(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        let object_generation = match self.slot {
            MemoryControlSlot::Minted {
                object_generation, ..
            }
            | MemoryControlSlot::Prepared {
                object_generation, ..
            }
            | MemoryControlSlot::Active {
                object_generation, ..
            } => object_generation,
            MemoryControlSlot::Revoking { .. }
            | MemoryControlSlot::Vacant { .. }
            | MemoryControlSlot::Retired => return Err(KernelStatus::StaleHandle),
        };
        if !matches_object(object, object_generation) {
            return Err(if object.kind == HandleType::MemoryControl {
                KernelStatus::StaleHandle
            } else {
                KernelStatus::WrongHandleType
            });
        }
        Ok(RevocationStamp::new(
            MEMORY_CONTROL_REVOCATION_AUTHORITY,
            u64::from(object_generation),
        ))
    }

    pub(crate) fn preflight_unpublished_return(
        &self,
        object: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let object_generation = match self.slot {
            MemoryControlSlot::Minted {
                object_generation, ..
            }
            | MemoryControlSlot::Prepared {
                object_generation, ..
            } => object_generation,
            MemoryControlSlot::Active { .. }
            | MemoryControlSlot::Revoking { .. }
            | MemoryControlSlot::Vacant { .. }
            | MemoryControlSlot::Retired => return Err(KernelStatus::WrongState),
        };
        if !matches_object(object, object_generation) {
            return Err(if object.kind == HandleType::MemoryControl {
                KernelStatus::StaleHandle
            } else {
                KernelStatus::WrongHandleType
            });
        }
        Ok(())
    }

    fn release_exact(&mut self, object: ObjectRef) {
        let discard_profiles = matches!(
            self.slot,
            MemoryControlSlot::Minted {
                object_generation,
                ..
            } | MemoryControlSlot::Prepared {
                object_generation,
                ..
            } if matches_object(object, object_generation)
        );
        self.slot = match self.slot {
            MemoryControlSlot::Minted {
                object_generation, ..
            }
            | MemoryControlSlot::Prepared {
                object_generation, ..
            } if matches_object(object, object_generation) => next_vacant(object_generation),
            MemoryControlSlot::Active {
                object_generation,
                binding,
                initial_handle_table,
                start,
                control_epoch,
                dma_profile_digest,
                bulk_profile_digest,
            } if matches_object(object, object_generation) => MemoryControlSlot::Revoking {
                object_generation,
                binding,
                initial_handle_table,
                start,
                control_epoch,
                dma_profile_digest,
                bulk_profile_digest,
            },
            current => current,
        };
        if discard_profiles {
            #[cfg(feature = "c4-memory-import")]
            {
                self.anonymous_import = None;
                assert!(self.anonymous_operations.iter().all(Option::is_none));
            }
            self.dma_profiles.fill(None);
            self.dma_profile_count = 0;
            self.bulk_profiles.fill(None);
            self.bulk_profile_count = 0;
        }
    }
}

fn validate_request_shape(request: CapInvokeRequest, now: Deadline) -> Result<(), KernelStatus> {
    if request.control.mode() != InvokeMode::Blocking
        || request.control.inline_count() != 0
        || request.control.attachment_count() != 0
        || request.inline_words != [0, 0]
        || request.descriptor == RawHandle::INVALID
        || !request.deadline.is_well_formed()
        || request.deadline.clock_epoch == 0
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if request.deadline.clock_epoch != now.clock_epoch {
        return Err(KernelStatus::ClockEpochMismatch);
    }
    if request.deadline.ticks <= now.ticks {
        return Err(KernelStatus::DeadlineExceeded);
    }
    Ok(())
}

fn operation_contract(operation: OperationId) -> Result<(Rights, usize), KernelStatus> {
    let (right, words) = match operation {
        MEMORY_CONTROL_OPERATION_PROJECT_DEVICE_LAYOUT => (
            MEMORY_CONTROL_RIGHT_PROJECT_DEVICE_LAYOUT,
            MEMORY_CONTROL_PROJECT_DESCRIPTOR_WORDS,
        ),
        MEMORY_CONTROL_OPERATION_CANCEL_DEVICE_LAYOUT => (
            MEMORY_CONTROL_RIGHT_CANCEL_DEVICE_LAYOUT,
            MEMORY_CONTROL_RESERVATION_DESCRIPTOR_WORDS,
        ),
        MEMORY_CONTROL_OPERATION_OBSERVE_DEVICE_LAYOUT => (
            MEMORY_CONTROL_RIGHT_OBSERVE_DEVICE_LAYOUT,
            MEMORY_CONTROL_RESERVATION_DESCRIPTOR_WORDS,
        ),
        MEMORY_CONTROL_OPERATION_ACKNOWLEDGE_DEVICE_LAYOUT_RELEASE => (
            MEMORY_CONTROL_RIGHT_ACKNOWLEDGE_DEVICE_LAYOUT_RELEASE,
            MEMORY_CONTROL_RESERVATION_DESCRIPTOR_WORDS,
        ),
        MEMORY_CONTROL_OPERATION_PUBLISH_PINNED_DMA_WINDOW => (
            MEMORY_CONTROL_RIGHT_PUBLISH_PINNED_DMA_WINDOW,
            MEMORY_CONTROL_PUBLISH_PINNED_DMA_WINDOW_DESCRIPTOR_WORDS,
        ),
        MEMORY_CONTROL_OPERATION_PUBLISH_BULK_BUFFER_WINDOW => (
            MEMORY_CONTROL_RIGHT_PUBLISH_BULK_BUFFER_WINDOW,
            MEMORY_CONTROL_PUBLISH_BULK_BUFFER_WINDOW_DESCRIPTOR_WORDS,
        ),
        #[cfg(feature = "c4-memory-import")]
        shared::kernel_abi::MEMORY_CONTROL_OPERATION_TRANSACT_ANONYMOUS => (
            shared::kernel_abi::MEMORY_CONTROL_RIGHT_TRANSACT_ANONYMOUS,
            shared::memory_control_anonymous::MEMORY_CONTROL_ANONYMOUS_DESCRIPTOR_WORDS,
        ),
        #[cfg(feature = "c4-memory-import")]
        shared::kernel_abi::MEMORY_CONTROL_OPERATION_SOURCE_FACTORY => (
            shared::kernel_abi::MEMORY_CONTROL_RIGHT_SOURCE_FACTORY,
            shared::memory_control_source::MEMORY_CONTROL_SOURCE_DESCRIPTOR_WORDS,
        ),
        #[cfg(feature = "c4-memory-import")]
        shared::kernel_abi::MEMORY_CONTROL_OPERATION_ORDINARY_CREATOR => (
            shared::kernel_abi::MEMORY_CONTROL_RIGHT_ORDINARY_CREATOR,
            shared::memory_control_ordinary::MEMORY_CONTROL_ORDINARY_DESCRIPTOR_WORDS,
        ),
        _ => return Err(KernelStatus::UnsupportedOperation),
    };
    Ok((Rights::from_bits(right), words))
}

pub(crate) fn read_descriptor_words<O: ObjectAccess, const HANDLES: usize>(
    table: &HandleTable<HANDLES>,
    objects: &O,
    descriptor_handle: RawHandle,
    descriptor_words: usize,
    now: Deadline,
) -> Result<[u64; MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS], KernelStatus> {
    if descriptor_words == 0 || descriptor_words > MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let descriptor = *table.resolve(descriptor_handle, HandleType::Buffer, BUFFER_READ)?;
    descriptor
        .grant
        .permits(
            BUFFER_READ,
            now,
            0,
            objects.current_revocation(descriptor.object)?,
        )
        .map_err(map_grant_use_error)?;
    let descriptor_bytes = descriptor_words
        .checked_mul(core::mem::size_of::<u64>())
        .ok_or(KernelStatus::InvalidDescriptor)?;
    if objects.buffer_len(descriptor.object)? != descriptor_bytes {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let mut bytes = [0u8; MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS * core::mem::size_of::<u64>()];
    objects.read_buffer_exact(descriptor.object, &mut bytes[..descriptor_bytes])?;
    let mut words = [0u64; MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS];
    for (index, chunk) in bytes[..descriptor_bytes].chunks_exact(8).enumerate() {
        words[index] = u64::from_le_bytes(
            chunk
                .try_into()
                .expect("MemoryControl descriptor words are exact 8-byte chunks"),
        );
    }
    Ok(words)
}

fn process_object(
    identity: shared::kernel_abi::MemoryControlProcessIdentity,
) -> Result<ObjectRef, KernelStatus> {
    ObjectRef::new(HandleType::Process, identity.slot(), identity.generation())
        .ok_or(KernelStatus::InvalidDescriptor)
}

fn address_space_id(
    identity: MemoryControlAddressSpaceIdentity,
) -> Result<AddressSpaceId, KernelStatus> {
    AddressSpaceId::new(identity.slot(), identity.generation())
        .ok_or(KernelStatus::InvalidDescriptor)
}

impl Default for MemoryControlAuthority {
    fn default() -> Self {
        Self::new()
    }
}

impl ObjectAccess for MemoryControlAuthority {
    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        self.current_revocation_for(object)
    }

    fn buffer_len(&self, _object: ObjectRef) -> Result<usize, KernelStatus> {
        Err(KernelStatus::WrongHandleType)
    }

    fn read_buffer_exact(
        &self,
        _object: ObjectRef,
        _output: &mut [u8],
    ) -> Result<(), KernelStatus> {
        Err(KernelStatus::WrongHandleType)
    }

    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        self.current_revocation_for(object)?;
        Err(KernelStatus::OperationDenied)
    }

    fn release(&mut self, object: ObjectRef) {
        self.release_exact(object);
    }
}

const fn active_fact(
    object: ObjectRef,
    binding: MemoryControlBinding,
    initial_handle_table: HandleTableSnapshotId,
    start: StartFact,
    control_epoch: u64,
    dma_profile_digest: [u8; 32],
    bulk_profile_digest: [u8; 32],
) -> ActiveMemoryControlFact {
    ActiveMemoryControlFact {
        object,
        generation: binding.generation,
        root_index: binding.root_index,
        mm_role: binding.mm_role,
        start,
        initial_handle_table,
        registry_digest: binding.registry_digest,
        control_epoch,
        dma_profile_digest,
        bulk_profile_digest,
    }
}

fn next_vacant(object_generation: u32) -> MemoryControlSlot {
    if object_generation == RawHandle::GENERATION_MASK as u32 {
        MemoryControlSlot::Retired
    } else {
        MemoryControlSlot::Vacant {
            next_generation: object_generation + 1,
        }
    }
}

fn matches_object(object: ObjectRef, generation: u32) -> bool {
    object.kind == HandleType::MemoryControl
        && object.slot == MEMORY_CONTROL_SLOT
        && object.generation == generation
}

fn memory_control_bulk_profile_digest(
    generation: BootGenerationId,
    registry_digest: [u8; 32],
    profiles: &[Option<MemoryControlBulkProfileBinding>],
) -> Result<[u8; 32], KernelStatus> {
    // Finish the field hasher before validating each per-root projection, whose
    // digest needs its own hasher workspace.
    let digest = memory_control_bulk_profile_field_digest(generation, registry_digest, profiles)?;
    validate_bulk_profile_projections(profiles)?;
    if digest_is_zero(&digest) {
        Err(KernelStatus::InvalidDescriptor)
    } else {
        Ok(digest)
    }
}

#[inline(never)]
fn memory_control_bulk_profile_field_digest(
    generation: BootGenerationId,
    registry_digest: [u8; 32],
    profiles: &[Option<MemoryControlBulkProfileBinding>],
) -> Result<[u8; 32], KernelStatus> {
    let mut previous = None;
    let mut hasher = blake3::Hasher::new();
    hasher.update(MEMORY_CONTROL_BULK_PROFILE_DIGEST_DOMAIN);
    hasher.update(&generation.raw().to_le_bytes());
    hasher.update(&registry_digest);
    hasher.update(&(profiles.len() as u64).to_le_bytes());
    for binding in profiles.iter().copied() {
        let binding = binding.ok_or(KernelStatus::InvalidDescriptor)?;
        let key = binding.sort_key();
        if previous.is_some_and(|found| found >= key) { return Err(KernelStatus::InvalidDescriptor); }
        previous = Some(key);
        if let MemoryControlBulkProfileBinding::Ordinary { profile, .. } = binding {
            if !profile.is_well_formed() { return Err(KernelStatus::InvalidDescriptor); }
            hasher.update(b"ScriptOS ordinary bulk profile v1\0");
            hasher.update(&profile.policy_digest());
            continue;
        }
        let profile = binding.profile();
        if binding.owner_root_index() >= MAX_BOOT_ROOTS as u32
            || binding.profile_key() == 0
            || profile.owner_mapping_index >= MAX_ROOT_IMAGE_MAPPINGS as u32
            || binding.endpoint_client_slot() as usize
                >= shared::boot_root::MAX_INITIAL_HANDLE_ENTRIES
            || profile.page_count == 0
            || profile.buffer_operation_budget == 0
            || profile.buffer_deadline_window_ticks == 0
            || binding.endpoint().kind != HandleType::Endpoint
            || binding.endpoint().generation == 0
            || digest_is_zero(&binding.policy_set_digest())
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        hasher.update(&binding.owner_root_index().to_le_bytes());
        hasher.update(&profile.profile_key.raw().to_le_bytes());
        hasher.update(&profile.owner_mapping_index.to_le_bytes());
        hasher.update(&profile.endpoint_client_slot.to_le_bytes());
        hasher.update(&profile.page_count.to_le_bytes());
        hasher.update(&[profile.mode as u8]);
        hasher.update(&profile.buffer_operation_budget.to_le_bytes());
        hasher.update(&profile.buffer_deadline_window_ticks.to_le_bytes());
        hasher.update(&binding.policy_set_digest());
        hash_object_ref(&mut hasher, binding.endpoint());
    }

    Ok(*hasher.finalize().as_bytes())
}

#[inline(never)]
fn validate_bulk_profile_projections(
    profiles: &[Option<MemoryControlBulkProfileBinding>],
) -> Result<(), KernelStatus> {
    // Prove that the journal owns each complete canonical per-root set rather than a valid-looking
    // subset. The set digest includes count and every machine field; one root cannot splice facts
    // from another root because owner_root_index partitions the already canonical global prefix.
    let mut cursor = 0usize;
    while cursor < profiles.len() {
        let first = profiles[cursor].ok_or(KernelStatus::InvalidDescriptor)?;
        if matches!(first, MemoryControlBulkProfileBinding::Ordinary { .. }) {
            cursor += 1;
            continue;
        }
        let owner_root_index = first.owner_root_index();
        let policy_set_digest = first.policy_set_digest();
        let mut projection = [None; MAX_ROOT_IMAGE_MAPPINGS];
        let mut count = 0usize;
        while cursor < profiles.len() {
            let binding = profiles[cursor].ok_or(KernelStatus::InvalidDescriptor)?;
            if !binding.matches_boot_owner(owner_root_index) {
                break;
            }
            if binding.policy_set_digest() != policy_set_digest || count >= projection.len() {
                return Err(KernelStatus::InvalidDescriptor);
            }
            projection[count] = Some(binding.profile());
            count += 1;
            cursor += 1;
        }
        if bulk_buffer_window_policy_projection_digest(&projection, count)
            != Some(policy_set_digest)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
    }
    Ok(())
}

fn memory_control_dma_profile_digest(
    generation: BootGenerationId,
    registry_digest: [u8; 32],
    profiles: &[Option<MemoryControlDmaProfileBinding>],
) -> Result<[u8; 32], KernelStatus> {
    let digest = memory_control_dma_profile_field_digest(generation, registry_digest, profiles)?;
    validate_dma_profile_projections(profiles)?;
    if digest_is_zero(&digest) {
        Err(KernelStatus::InvalidDescriptor)
    } else {
        Ok(digest)
    }
}

#[inline(never)]
fn memory_control_dma_profile_field_digest(
    generation: BootGenerationId,
    registry_digest: [u8; 32],
    profiles: &[Option<MemoryControlDmaProfileBinding>],
) -> Result<[u8; 32], KernelStatus> {
    let mut previous = None;
    let mut hasher = blake3::Hasher::new();
    hasher.update(MEMORY_CONTROL_DMA_PROFILE_DIGEST_DOMAIN);
    hasher.update(&generation.raw().to_le_bytes());
    hasher.update(&registry_digest);
    hasher.update(&(profiles.len() as u64).to_le_bytes());
    for binding in profiles.iter().copied() {
        let binding = binding.ok_or(KernelStatus::InvalidDescriptor)?;
        let profile = binding.profile();
        let key = (binding.owner_root_index(), binding.profile_key());
        if previous.is_some_and(|found| found >= key)
            || binding.owner_root_index() >= MAX_BOOT_ROOTS as u32
            || binding.profile_key() == 0
            || profile.mapping_index >= MAX_ROOT_IMAGE_MAPPINGS as u32
            || profile.page_count == 0
            || profile.page_count as usize > MAX_RESIDENT_DMA_PIN_PAGES
            || profile.kind != PinnedDmaKind::DriverPrivateBounce
            || profile.buffer_operation_budget == 0
            || profile.buffer_deadline_window_ticks == 0
            || binding.device().kind != HandleType::Device
            || binding.device().generation == 0
            || digest_is_zero(&binding.policy_set_digest())
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        previous = Some(key);
        hasher.update(&binding.owner_root_index().to_le_bytes());
        hasher.update(&profile.profile_key.raw().to_le_bytes());
        hasher.update(&profile.mapping_index.to_le_bytes());
        hasher.update(&profile.page_count.to_le_bytes());
        hasher.update(&[profile.kind as u8]);
        hasher.update(&[profile.allowed_direction as u8]);
        hasher.update(&profile.buffer_operation_budget.to_le_bytes());
        hasher.update(&profile.buffer_deadline_window_ticks.to_le_bytes());
        hasher.update(&binding.policy_set_digest());
        hash_object_ref(&mut hasher, binding.device());
        hasher.update(&[binding.security_class().raw()]);
    }
    Ok(*hasher.finalize().as_bytes())
}

#[inline(never)]
fn validate_dma_profile_projections(
    profiles: &[Option<MemoryControlDmaProfileBinding>],
) -> Result<(), KernelStatus> {
    let mut cursor = 0usize;
    while cursor < profiles.len() {
        let first = profiles[cursor].ok_or(KernelStatus::InvalidDescriptor)?;
        let owner_root_index = first.owner_root_index();
        let policy_set_digest = first.policy_set_digest();
        let mut projection = [None; MAX_ROOT_IMAGE_MAPPINGS];
        let mut count = 0usize;
        while cursor < profiles.len() {
            let binding = profiles[cursor].ok_or(KernelStatus::InvalidDescriptor)?;
            if binding.owner_root_index() != owner_root_index {
                break;
            }
            if binding.policy_set_digest() != policy_set_digest
                || binding.device() != first.device()
                || count >= projection.len()
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            projection[count] = Some(binding.profile());
            count += 1;
            cursor += 1;
        }
        if driver_dma_window_policy_projection_digest(&projection, count) != Some(policy_set_digest)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::{
        capability::{HandleTable, ObjectAccess, MAX_HANDLES_PER_PROCESS},
        lifecycle::{
            testutil, AssemblyRevision, BootRootLaunchSpec, BootStartPublicationEffects,
            BoundExecutionContext, ExitOperationId, InitialGrantDigest, InitialPagerMode,
            LaunchOperationId, MappingId, NoopPublication, PackageInstanceId, TerminationActor,
            WorkspaceId,
        },
        objects::ObjectAuthority,
    };
    use security::{GrantBounds, GrantCeiling};
    use shared::device_gateway::DmaDirection;
    use shared::kernel_abi::{
        AbsoluteDeadline, CapInvokeControl, DmaWindowProfileKey, ExecutionClass,
        MemoryControlDeviceLayoutObservation, MemoryControlDeviceLayoutPhase,
        MemoryControlProcessIdentity, MemoryControlPublishPinnedDmaWindowRequest,
        VirtualLayoutReservationId, MEMORY_CONTROL_KNOWN_RIGHTS, MEMORY_CONTROL_PAGE_BYTES,
    };

    const REGISTRY: [u8; 32] = [0x5a; 32];
    const ROOT_INDEX: u32 = 1;
    type Life = StartCommitAuthority<2, 2, 2, 4, 2, 2, NoopPublication, 34>;
    type Objects = ObjectAuthority<8, 64, 1, 1>;

    struct NoObjects;

    impl ObjectAccess for NoObjects {
        fn current_revocation(&self, _object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
            Ok(RevocationStamp::new(1, 0))
        }

        fn buffer_len(&self, _object: ObjectRef) -> Result<usize, KernelStatus> {
            Err(KernelStatus::WrongHandleType)
        }

        fn read_buffer_exact(
            &self,
            _object: ObjectRef,
            _output: &mut [u8],
        ) -> Result<(), KernelStatus> {
            Err(KernelStatus::WrongHandleType)
        }

        fn retain(&mut self, _object: ObjectRef) -> Result<(), KernelStatus> {
            Ok(())
        }

        fn release(&mut self, _object: ObjectRef) {}
    }

    fn boot_identity() -> (
        BootGenerationId,
        RootRoleId,
        ObjectRef,
        LifecycleEpoch,
        AddressSpaceId,
    ) {
        (
            BootGenerationId::new(7).unwrap(),
            RootRoleId::new(2).unwrap(),
            ObjectRef::new(HandleType::Process, 3, 4).unwrap(),
            LifecycleEpoch::new(9).unwrap(),
            AddressSpaceId::new(8, 3).unwrap(),
        )
    }

    fn start_fact(sequence: u64) -> StartFact {
        let (generation, role, process, lifecycle_epoch, address_space) = boot_identity();
        StartFact {
            process,
            thread: ObjectRef::new(HandleType::Thread, 5, 6).unwrap(),
            launch: LaunchOperationId::new(11).unwrap(),
            lifecycle_epoch,
            initial_grant_digest: InitialGrantDigest::from_bytes([0x31; 32]),
            initial_layout_seal_digest: [0x41; 32],
            address_space,
            issuer: PermitIssuer::BootServiceSet { generation },
            context: BoundExecutionContext {
                subject: ExecutionSubject::BootRoot { generation, role },
                workspace: crate::lifecycle::WorkspaceGeneration {
                    workspace: WorkspaceId::new(12).unwrap(),
                    generation: 1,
                },
                package_instance: PackageInstanceId::new(13).unwrap(),
                process,
            },
            abi_revision: shared::kernel_abi::KERNEL_ABI_REVISION,
            start_commit_sequence: sequence,
        }
    }

    fn prepared_authority() -> (MemoryControlAuthority, ObjectRef, HandleTableSnapshotId) {
        let (generation, role, process, lifecycle_epoch, address_space) = boot_identity();
        let mut authority = MemoryControlAuthority::new();
        let object = authority
            .mint(
                generation,
                ROOT_INDEX,
                role,
                process,
                lifecycle_epoch,
                address_space,
                REGISTRY,
                0,
                0,
            )
            .unwrap();
        let snapshot = HandleTable::<4>::new().snapshot_id();
        authority.commit_initial_table_binding(object, snapshot);
        (authority, object, snapshot)
    }

    fn armed_fact(
        start: StartFact,
        snapshot: HandleTableSnapshotId,
        registry_digest: [u8; 32],
    ) -> BootMemoryHandoffArmedFact {
        let (generation, role, _, _, _) = boot_identity();
        BootMemoryHandoffArmedFact::for_test(
            ObjectRef::new(HandleType::BootMemoryHandoff, 0, 1).unwrap(),
            generation,
            role,
            start,
            snapshot,
            registry_digest,
        )
    }

    fn bulk_profile_binding(
        owner_root_index: u32,
        profile_key: u64,
        endpoint_generation: u32,
    ) -> MemoryControlBulkProfileBinding {
        let owner = ObjectRef::new(HandleType::Process, 6, 1).unwrap();
        let provider = ObjectRef::new(HandleType::Process, 7, 1).unwrap();
        let owner_space = AddressSpaceId::new(6, 1).unwrap();
        let provider_space = AddressSpaceId::new(7, 1).unwrap();
        let profile = MachineBulkBufferWindowProfile {
            profile_key: BulkBufferProfileKey::new(profile_key).unwrap(),
            owner_mapping_index: 1,
            endpoint_client_slot: 2,
            page_count: 1,
            mode: MachineBulkBufferMode::ReadBorrowed,
            buffer_operation_budget: 4,
            buffer_deadline_window_ticks: 20,
        };
        let policy_set_digest =
            bulk_buffer_window_policy_projection_digest(&[Some(profile)], 1).unwrap();
        MemoryControlBulkProfileBinding::from_materializer(
            BootMemoryImportBulkWindowRecord {
                owner_root_index,
                provider_root_index: owner_root_index + 1,
                profile_key,
                owner_mapping_index: profile.owner_mapping_index,
                endpoint_client_slot: profile.endpoint_client_slot,
                page_count: profile.page_count,
                mode: profile.mode as u8,
                buffer_operation_budget: profile.buffer_operation_budget,
                buffer_deadline_window_ticks: profile.buffer_deadline_window_ticks,
                owner_mapping_id: 9,
                owner_object: BootMemoryImportIdentity {
                    slot: 11,
                    generation: 1,
                },
                provider_address_space: BootMemoryImportIdentity {
                    slot: provider_space.slot,
                    generation: provider_space.generation,
                },
                provider_layout_generation: 1,
                provider_layout_window_start: 0x4000_0000,
                provider_layout_window_end: 0x5000_0000,
                policy_set_digest,
            },
            owner,
            owner_space,
            ObjectRef::new(HandleType::Endpoint, 2, endpoint_generation).unwrap(),
            provider,
            provider_space,
        )
        .unwrap()
    }

    fn entropy_bulk_profile_binding(endpoint_generation: u32) -> MemoryControlBulkProfileBinding {
        let owner = ObjectRef::new(HandleType::Process, 6, 1).unwrap();
        let provider = ObjectRef::new(HandleType::Process, 7, 1).unwrap();
        let owner_space = AddressSpaceId::new(6, 1).unwrap();
        let provider_space = AddressSpaceId::new(7, 1).unwrap();
        let profile = MachineBulkBufferWindowProfile {
            profile_key: ENTROPY_SOURCE_BULK_PROFILE_KEY,
            owner_mapping_index: 1,
            endpoint_client_slot: ENTROPY_SOURCE_CLIENT_SLOT,
            page_count: ENTROPY_SOURCE_BULK_PAGE_COUNT,
            mode: ENTROPY_SOURCE_BULK_MODE,
            buffer_operation_budget: ENTROPY_SOURCE_BULK_OPERATION_BUDGET,
            buffer_deadline_window_ticks: ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS,
        };
        let policy_set_digest =
            bulk_buffer_window_policy_projection_digest(&[Some(profile)], 1).unwrap();
        MemoryControlBulkProfileBinding::from_materializer(
            BootMemoryImportBulkWindowRecord {
                owner_root_index: C3_ENTROPY_ROOT_INDEX,
                provider_root_index: C3_RNG_DRIVER_ROOT_INDEX,
                profile_key: ENTROPY_SOURCE_BULK_PROFILE_KEY.raw(),
                owner_mapping_index: profile.owner_mapping_index,
                endpoint_client_slot: profile.endpoint_client_slot,
                page_count: profile.page_count,
                mode: profile.mode as u8,
                buffer_operation_budget: profile.buffer_operation_budget,
                buffer_deadline_window_ticks: profile.buffer_deadline_window_ticks,
                owner_mapping_id: 9,
                owner_object: BootMemoryImportIdentity {
                    slot: 11,
                    generation: 1,
                },
                provider_address_space: BootMemoryImportIdentity {
                    slot: provider_space.slot,
                    generation: provider_space.generation,
                },
                provider_layout_generation: 1,
                provider_layout_window_start: 0x4000_0000,
                provider_layout_window_end: 0x5000_0000,
                policy_set_digest,
            },
            owner,
            owner_space,
            ObjectRef::new(HandleType::Endpoint, 2, endpoint_generation).unwrap(),
            provider,
            provider_space,
        )
        .unwrap()
    }

    fn blueprint(
        root_index: u32,
        role: u64,
        dependency_mask: u16,
        bulk_digest: [u8; 32],
    ) -> BootRootBlueprint {
        BootRootBlueprint {
            #[cfg(feature = "c4-memory-import")]
            memory_limits: crate::boot_generation::memory_limits_for_test(),
            root_index,
            role: RootRoleId::new(role).unwrap(),
            dependency_mask,
            root_image_plan_digest: [1; 32],
            execution_context_digest: [2; 32],
            initial_handle_plan_digest: [3; 32],
            root_image_bytes_digest: [4; 32],
            package_revision_digest: [5; 32],
            ready_contract_digest: [6; 32],
            entry_contract: shared::startup_abi::EntryContractId::new([7; 16]).unwrap(),
            launch_timeout_ticks: 1,
            layout_window_start: 0x4000_0000,
            layout_window_end: 0x5000_0000,
            max_stack_random_padding: 0,
            mapping_count: 1,
            startup_abi_revision: 1,
            startup_mapping_index: 0,
            startup_data_offset: 0,
            startup_data_bytes: 1,
            initial_handle_count: 1,
            immutable_image_pages: 0,
            private_image_pages: 0,
            zeroed_private_pages: 1,
            driver_dma_window_count: 0,
            driver_dma_window_policy_digest: [0; 32],
            bulk_buffer_window_count: 1,
            bulk_buffer_window_policy_digest: bulk_digest,
        }
    }

    fn dma_profile_binding(
        owner_root_index: u32,
        profile_key: u64,
        device_generation: u32,
    ) -> MemoryControlDmaProfileBinding {
        let profile = MachineDriverDmaWindowProfile {
            profile_key: DmaWindowProfileKey::new(profile_key).unwrap(),
            mapping_index: 1,
            page_count: 2,
            kind: PinnedDmaKind::DriverPrivateBounce,
            allowed_direction: DmaDirection::Bidirectional,
            buffer_operation_budget: 4,
            buffer_deadline_window_ticks: 20,
        };
        let policy_set_digest =
            driver_dma_window_policy_projection_digest(&[Some(profile)], 1).unwrap();
        MemoryControlDmaProfileBinding {
            owner_root_index,
            profile,
            policy_set_digest,
            device: ObjectRef::new(HandleType::Device, 2, device_generation).unwrap(),
            security_class: MemorySecurityClass::Ordinary,
        }
    }

    fn grant(rights: Rights, budget: u64, revocation: RevocationStamp) -> GrantCeiling {
        GrantCeiling::new(
            GrantBounds::new(rights, Deadline::new(200, 3), budget, 0),
            revocation,
        )
    }

    fn start_live_target(lifecycle: &mut Life, objects: &mut Objects) -> StartFact {
        let launch = LaunchOperationId::new(70).unwrap();
        let assembly = AssemblyRevision::new(71).unwrap();
        let authority = lifecycle
            .mint_launch_authority(testutil::fixture_scope(72))
            .unwrap();
        let space = lifecycle
            .mint_sealed_address_space(testutil::fixture_layout(launch, assembly))
            .unwrap();
        let words = testutil::fixture_words(launch, assembly, 72);
        let mut source = HandleTable::<4>::new();
        let prepared =
            testutil::prepare_launch(lifecycle, &mut source, authority, space, &words).unwrap();
        let permit =
            testutil::resolve_ref(&source, prepared.permit, HandleType::StartPermit).unwrap();
        let plan = lifecycle
            .start_commit_preflight(&mut source, permit, objects, Deadline::new(50, 3))
            .unwrap();
        lifecycle.commit_start(&mut source, plan);
        let process =
            testutil::resolve_ref(&source, prepared.process, HandleType::Process).unwrap();
        lifecycle.start_fact(process).unwrap()
    }

    fn start_boot_live_target(
        lifecycle: &mut Life,
        generation: BootGenerationId,
        role: RootRoleId,
        launch: LaunchOperationId,
    ) -> StartFact {
        let mut layout = testutil::fixture_boot_layout(launch, AssemblyRevision::new(71).unwrap());
        layout.seal.pager = InitialPagerMode::BootWired { generation, role };
        let space = lifecycle.address_space_begin().unwrap();
        let capacity = lifecycle
            .reserve_boot_root_launch_capacity(space, generation, role, 0)
            .unwrap();
        for record in layout.mappings.iter().flatten().copied() {
            lifecycle.address_space_map(space, record).unwrap();
        }
        lifecycle.address_space_seal(space, layout.seal).unwrap();
        let plan = lifecycle
            .prepare_boot_root_launch_draft(
                &capacity,
                BootRootLaunchSpec {
                    context: BoundExecutionContext {
                        subject: ExecutionSubject::BootRoot { generation, role },
                        workspace: crate::lifecycle::WorkspaceGeneration {
                            workspace: WorkspaceId::new(20).unwrap(),
                            generation: 1,
                        },
                        package_instance: PackageInstanceId::new(u64::from(role.raw())).unwrap(),
                        process: capacity.process(),
                    },
                    launch,
                    assembly: AssemblyRevision::new(71).unwrap(),
                    abi_revision: shared::kernel_abi::KERNEL_ABI_REVISION,
                    execution_class: ExecutionClass::NativeRv64Integer,
                    deadline: AbsoluteDeadline::new(150, 3),
                    entry: MappingId::new(testutil::FIXTURE_ENTRY).unwrap(),
                    entry_offset: testutil::FIXTURE_ENTRY_OFFSET,
                    stack: MappingId::new(testutil::FIXTURE_STACK).unwrap(),
                    initial_sp_offset: testutil::FIXTURE_SP_OFFSET,
                    tls: Some(MappingId::new(testutil::FIXTURE_TLS).unwrap()),
                    tls_offset: 0,
                    initial_handle_count: 0,
                },
            )
            .unwrap();
        let draft = lifecycle.commit_boot_root_launch_draft(capacity, plan);
        let commit = lifecycle
            .preflight_boot_start_commit(
                &draft,
                None,
                lifecycle.handles(draft.process()).unwrap().snapshot_id(),
                &NoObjects,
                Deadline::new(50, 3),
            )
            .unwrap();
        lifecycle.commit_boot_start_with(
            commit,
            BootStartPublicationEffects {
                provides_ipc: false,
                requires_device_reclaim: false,
            },
            |_, _| {},
        )
    }

    fn issue_descriptor<const N: usize>(
        objects: &mut Objects,
        table: &mut HandleTable<N>,
        request: MemoryControlDeviceLayoutRequest,
    ) -> RawHandle {
        let words = request.to_words();
        issue_descriptor_words(objects, table, &words[..request.word_count()])
    }

    fn issue_descriptor_words<const N: usize>(
        objects: &mut Objects,
        table: &mut HandleTable<N>,
        words: &[u64],
    ) -> RawHandle {
        let mut bytes = [0u8; MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS * 8];
        for (index, word) in words.iter().enumerate() {
            bytes[index * 8..index * 8 + 8].copy_from_slice(&word.to_le_bytes());
        }
        let object = objects.mint_buffer(&bytes[..words.len() * 8]).unwrap();
        let revocation = objects.current_revocation(object).unwrap();
        table
            .issue(object, grant(BUFFER_READ, 0, revocation))
            .unwrap()
    }

    fn invoke_request(
        target: RawHandle,
        descriptor: RawHandle,
        operation: OperationId,
    ) -> CapInvokeRequest {
        CapInvokeRequest {
            target,
            control: CapInvokeControl::new(operation, InvokeMode::Blocking, 0, 0).unwrap(),
            deadline: AbsoluteDeadline::new(100, 3),
            inline_words: [0, 0],
            descriptor,
        }
    }

    #[test]
    fn mint_is_bounded_and_the_prepared_object_is_not_runtime_authority() {
        let (generation, role, process, lifecycle_epoch, address_space) = boot_identity();
        let mut authority = MemoryControlAuthority::new();
        assert_eq!(
            authority.mint(
                generation,
                MAX_BOOT_ROOTS as u32,
                role,
                process,
                lifecycle_epoch,
                address_space,
                REGISTRY,
                0,
                0,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        let (mut authority, object, _) = prepared_authority();
        assert_eq!(authority.phase(), MemoryControlPhase::Prepared);
        assert_eq!(
            authority.active_fact(object, start_fact(1)),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(authority.retain(object), Err(KernelStatus::OperationDenied));
        assert!(authority.current_revocation(object).is_ok());
    }

    #[test]
    fn pre_ready_d90_admits_the_exact_prepared_control_without_effect() {
        let (authority, object, snapshot) = prepared_authority();
        let start = start_fact(17);
        let armed = armed_fact(start, snapshot, REGISTRY);

        assert_eq!(
            authority.preflight_pre_ready_d90(object, ROOT_INDEX, armed),
            Ok(())
        );
        assert_eq!(authority.phase(), MemoryControlPhase::Prepared);
        assert_eq!(
            authority.active_fact(object, start),
            Err(KernelStatus::WrongState)
        );
    }

    #[test]
    fn pre_ready_d90_rejects_wrong_binding_and_phase() {
        let (mut authority, object, snapshot) = prepared_authority();
        let start = start_fact(17);
        assert_eq!(
            authority.preflight_pre_ready_d90(
                object,
                ROOT_INDEX,
                armed_fact(start, snapshot, [0x7c; 32]),
            ),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            authority.preflight_pre_ready_d90(
                object,
                ROOT_INDEX + 1,
                armed_fact(start, snapshot, REGISTRY),
            ),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(authority.phase(), MemoryControlPhase::Prepared);

        let activation = authority
            .preflight_activate(object, start, REGISTRY)
            .unwrap();
        authority.commit_activate(activation);
        assert_eq!(
            authority.preflight_pre_ready_d90(
                object,
                ROOT_INDEX,
                armed_fact(start, snapshot, REGISTRY),
            ),
            Err(KernelStatus::AlreadyCompleted)
        );
    }

    #[test]
    fn activation_binds_the_exact_mm_start_registry_and_control_epoch() {
        let (mut authority, object, snapshot) = prepared_authority();
        let start = start_fact(17);
        let mut wrong_start = start;
        wrong_start.start_commit_sequence += 1;
        let mut wrong_binding = start;
        wrong_binding.process =
            ObjectRef::new(HandleType::Process, start.process.slot + 1, 1).unwrap();
        assert!(matches!(
            authority.preflight_activate(object, wrong_binding, REGISTRY),
            Err(KernelStatus::StalePermit)
        ));
        assert!(matches!(
            authority.preflight_activate(object, start, [0x6b; 32]),
            Err(KernelStatus::StalePermit)
        ));
        assert!(matches!(
            authority.preflight_activate(object, start, [0; 32]),
            Err(KernelStatus::InvalidDescriptor)
        ));
        assert_eq!(authority.phase(), MemoryControlPhase::Prepared);

        let plan = authority
            .preflight_activate(object, start, REGISTRY)
            .unwrap();
        let active = authority.commit_activate(plan);
        assert_eq!(authority.phase(), MemoryControlPhase::Active);
        assert_eq!(
            authority.preflight_unpublished_return(object),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(active.object(), object);
        assert_eq!(active.generation(), BootGenerationId::new(7).unwrap());
        assert_eq!(active.root_index(), ROOT_INDEX);
        assert_eq!(active.mm_role(), RootRoleId::new(2).unwrap());
        assert_eq!(active.start(), start);
        assert_eq!(active.initial_handle_table(), snapshot);
        assert_eq!(active.registry_digest(), REGISTRY);
        assert_eq!(active.control_epoch(), u64::from(object.generation));
        assert_eq!(authority.active_fact(object, start), Ok(active));
        assert_eq!(
            authority.active_fact(object, wrong_start),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn activation_seals_canonical_bulk_profiles_and_exact_endpoint_generation() {
        let (generation, role, process, lifecycle_epoch, address_space) = boot_identity();
        let mut authority = MemoryControlAuthority::new();
        let object = authority
            .mint(
                generation,
                ROOT_INDEX,
                role,
                process,
                lifecycle_epoch,
                address_space,
                REGISTRY,
                0,
                1,
            )
            .unwrap();
        let binding = bulk_profile_binding(2, 17, 3);
        authority.stage_bulk_profile(object, binding).unwrap();
        assert_eq!(
            authority.stage_bulk_profile(object, binding),
            Err(KernelStatus::ResourceExhausted)
        );
        authority.commit_initial_table_binding(object, HandleTable::<4>::new().snapshot_id());
        let plan = authority
            .preflight_activate(object, start_fact(17), REGISTRY)
            .unwrap();
        let active = authority.commit_activate(plan);
        assert_ne!(active.bulk_profile_digest(), [0; 32]);
        assert_eq!(
            authority
                .bulk_profile_binding(active, 2, BulkBufferProfileKey::new(17).unwrap())
                .unwrap(),
            binding
        );
        assert_eq!(
            authority.bulk_profile_binding(active, 2, BulkBufferProfileKey::new(18).unwrap(),),
            Err(KernelStatus::OperationDenied)
        );

        let mut changed = MemoryControlAuthority::new();
        let changed_object = changed
            .mint(
                generation,
                ROOT_INDEX,
                role,
                process,
                lifecycle_epoch,
                address_space,
                REGISTRY,
                0,
                1,
            )
            .unwrap();
        changed
            .stage_bulk_profile(changed_object, bulk_profile_binding(2, 17, 4))
            .unwrap();
        changed.commit_initial_table_binding(changed_object, HandleTable::<4>::new().snapshot_id());
        let changed_plan = changed
            .preflight_activate(changed_object, start_fact(17), REGISTRY)
            .unwrap();
        let changed_active = changed.commit_activate(changed_plan);
        assert_ne!(
            changed_active.bulk_profile_digest(),
            active.bulk_profile_digest()
        );

        let mut changed_profile = MemoryControlAuthority::new();
        let changed_profile_object = changed_profile
            .mint(
                generation,
                ROOT_INDEX,
                role,
                process,
                lifecycle_epoch,
                address_space,
                REGISTRY,
                0,
                1,
            )
            .unwrap();
        let mut changed_binding = bulk_profile_binding(2, 17, 3);
        let MemoryControlBulkProfileBinding::BootRoot(ref mut changed_root) = changed_binding else { unreachable!() };
        changed_root.profile.page_count = 2;
        changed_root.policy_set_digest =
            bulk_buffer_window_policy_projection_digest(&[Some(changed_root.profile)], 1)
                .unwrap();
        changed_profile
            .stage_bulk_profile(changed_profile_object, changed_binding)
            .unwrap();
        changed_profile.commit_initial_table_binding(
            changed_profile_object,
            HandleTable::<4>::new().snapshot_id(),
        );
        let changed_profile_plan = changed_profile
            .preflight_activate(changed_profile_object, start_fact(17), REGISTRY)
            .unwrap();
        let changed_profile_active = changed_profile.commit_activate(changed_profile_plan);
        assert_ne!(
            changed_profile_active.bulk_profile_digest(),
            active.bulk_profile_digest()
        );
    }

    #[test]
    fn ordinary_bulk_journal_keeps_the_active_policy_seal_after_exact_publication() {
        let profile = shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile {
            source_object_id: [0x42; 32], instance: 4,
            profile_key: BulkBufferProfileKey::new(1).unwrap(),
            backing: shared::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage { member: 0, offset: 0x22000 }, page_count: 1, endpoint_client_slot: 4,
            mode: MachineBulkBufferMode::WriteTransferred,
            security_class: MemorySecurityClass::Ordinary,
            operation_budget: 1, deadline_window_ticks: 1_000,
        };
        let (generation, role, process, epoch, space) = boot_identity();
        let mut control = MemoryControlAuthority::new();
        let object = control.mint(generation, ROOT_INDEX, role, process, epoch, space, REGISTRY, 0, 2).unwrap();
        let root = bulk_profile_binding(2, 17, 3);
        let ordinary = MemoryControlBulkProfileBinding::from_ordinary_machine_policy(profile).unwrap();
        control.stage_bulk_profile(object, root).unwrap();
        control.stage_bulk_profile(object, ordinary).unwrap();
        control.commit_initial_table_binding(object, HandleTable::<4>::new().snapshot_id());
        let plan = control.preflight_activate(object, start_fact(17), REGISTRY).unwrap();
        let active = control.commit_activate(plan);
        let before = memory_control_bulk_profile_digest(generation, REGISTRY,
            &control.bulk_profiles[..control.bulk_profile_count]).unwrap();
        let mut owner = start_fact(19);
        let assembly = crate::lifecycle::AssemblyRevision::new(9).unwrap();
        owner.issuer = PermitIssuer::Assembler { assembly };
        owner.context.subject = ExecutionSubject::System { assembly,
            package_instance: owner.context.package_instance };
        let endpoint = ObjectRef::new(HandleType::Endpoint, 9, 2).unwrap();
        control.bulk_profiles[1].as_mut().unwrap().commit_publication(7, owner, endpoint,
            ObjectRef::new(HandleType::Buffer, 1, 1).unwrap(),
            Some(shared::kernel_abi::VirtualLayoutReservationId::new(1, 1).unwrap()), #[cfg(feature = "c4-memory-import")] None);
        let after = memory_control_bulk_profile_digest(generation, REGISTRY,
            &control.bulk_profiles[..control.bulk_profile_count]).unwrap();
        assert_eq!(before, after);
        assert_eq!(control.active_fact(object, start_fact(17)).unwrap(), active);
        assert_eq!(control.bulk_profile_binding(active, 2, BulkBufferProfileKey::new(17).unwrap()).unwrap(), root);
        assert!(control.bulk_profile_binding(active, 4, profile.profile_key).is_err());
        let MemoryControlBulkProfileBinding::Ordinary { publication: Some(published), .. } =
            control.bulk_profiles[1].unwrap() else { panic!("original journal retains exact live publication"); };
        assert_eq!(published.request_id, 7);
        assert_eq!(published.owner, owner.process);
        assert_eq!(published.owner_address_space, owner.address_space);
        assert_eq!(published.endpoint, endpoint);
        assert!(published.matches(7, owner, endpoint));
        assert!(!published.matches(8, owner, endpoint));
        let mut recycled = owner;
        recycled.process.generation += 1;
        assert!(!published.matches(7, recycled, endpoint));
        let mut recycled = owner;
        recycled.address_space.generation += 1;
        assert!(!published.matches(7, recycled, endpoint));
        let mut recycled = endpoint;
        recycled.generation += 1;
        assert!(!published.matches(7, owner, recycled));
        let mut changed = profile;
        changed.instance += 1;
        assert_ne!(profile.policy_digest(), changed.policy_digest());
        std::println!("ordinary bulk profile bytes={}, original root profile bytes={}, table slots={}",
            core::mem::size_of::<MemoryControlBulkProfileBinding>(),
            core::mem::size_of::<MemoryControlBootBulkProfileBinding>(), MAX_MEMORY_CONTROL_BULK_PROFILES);
    }

    #[test]
    fn activation_seals_canonical_dma_profiles_and_exact_device_generation() {
        let (generation, role, process, lifecycle_epoch, address_space) = boot_identity();
        let mut authority = MemoryControlAuthority::new();
        let object = authority
            .mint(
                generation,
                ROOT_INDEX,
                role,
                process,
                lifecycle_epoch,
                address_space,
                REGISTRY,
                1,
                0,
            )
            .unwrap();
        let binding = dma_profile_binding(2, 17, 3);
        authority.stage_dma_profile(object, binding).unwrap();
        assert_eq!(
            authority.stage_dma_profile(object, binding),
            Err(KernelStatus::ResourceExhausted)
        );
        authority.commit_initial_table_binding(object, HandleTable::<4>::new().snapshot_id());
        let plan = authority
            .preflight_activate(object, start_fact(17), REGISTRY)
            .unwrap();
        let active = authority.commit_activate(plan);
        assert_ne!(active.dma_profile_digest(), [0; 32]);
        assert_eq!(
            authority
                .dma_profile_binding(active, 2, DmaWindowProfileKey::new(17).unwrap())
                .unwrap(),
            binding
        );
        assert_eq!(
            authority.dma_profile_binding(active, 2, DmaWindowProfileKey::new(18).unwrap()),
            Err(KernelStatus::OperationDenied)
        );

        let mut changed = MemoryControlAuthority::new();
        let changed_object = changed
            .mint(
                generation,
                ROOT_INDEX,
                role,
                process,
                lifecycle_epoch,
                address_space,
                REGISTRY,
                1,
                0,
            )
            .unwrap();
        changed
            .stage_dma_profile(changed_object, dma_profile_binding(2, 17, 4))
            .unwrap();
        changed.commit_initial_table_binding(changed_object, HandleTable::<4>::new().snapshot_id());
        let changed_plan = changed
            .preflight_activate(changed_object, start_fact(17), REGISTRY)
            .unwrap();
        let changed_active = changed.commit_activate(changed_plan);
        assert_ne!(
            changed_active.dma_profile_digest(),
            active.dma_profile_digest()
        );
    }

    #[test]
    fn dma_profile_digest_binds_the_captured_mapping_class() {
        let binding = dma_profile_binding(2, 17, 3);
        let mut changed = binding;
        changed.security_class = MemorySecurityClass::SystemSecret;
        let generation = BootGenerationId::new(1).unwrap();
        assert_ne!(
            memory_control_dma_profile_digest(generation, REGISTRY, &[Some(binding)]).unwrap(),
            memory_control_dma_profile_digest(generation, REGISTRY, &[Some(changed)]).unwrap(),
        );
    }

    #[test]
    fn dma_pin_preserves_sealed_block_class_through_resident_prepare_and_resume() {
        use crate::device::{
            DeviceBinding, DeviceClass, DeviceLeaseId, DmaIsolation, PhysicalDeviceId,
            WorkspaceResourceIdentity, DEVICE_PAGE_SIZE,
        };
        use crate::lifecycle::{MemoryObjectId, SecurityScopeId};
        let start = start_fact(17);
        let device = DeviceBinding {
            physical_device: PhysicalDeviceId::new(1, 1).unwrap(),
            lease: DeviceLeaseId::new(1, 1).unwrap(),
            lease_epoch: 1,
            resource_revision: 1,
            class: DeviceClass::Block,
            isolation: DmaIsolation::NoIommuBounce,
            hivebase_workspace: WorkspaceResourceIdentity::new(1, 1).unwrap(),
            driver: start.process,
            driver_lifecycle_epoch: start.lifecycle_epoch,
            workspace: start.context.workspace.workspace,
            address_space: start.address_space,
            interface_revision: 1,
        };
        // This fixture models an already captured binding. Source/role/shape approval is tested
        // at the boot semantic boundary; this test checks the separate live pin boundary.
        let mut binding =
            dma_profile_binding(shared::system_boot::C3_BLOCK_DRIVER_ROOT_INDEX, 1, 1);
        binding.profile = packaging::qemu_virt_m1_c3::block_driver_dma_window_profile(1).unwrap();
        binding.policy_set_digest =
            driver_dma_window_policy_projection_digest(&[Some(binding.profile)], 1).unwrap();
        let make_plan = |binding, device, class, bytes| {
            MmDmaPinPlan::from_system_mm(
                BootGenerationId::new(1).unwrap(),
                1,
                binding,
                device,
                MemoryObjectId::new(1, 1).unwrap(),
                start.process,
                start.context.workspace.workspace,
                SecurityScopeId::new(1).unwrap(),
                class,
                0,
                bytes,
            )
        };
        assert!(make_plan(
            binding,
            device,
            MemorySecurityClass::Ordinary,
            2 * DEVICE_PAGE_SIZE
        )
        .is_some());
        assert!(make_plan(
            binding,
            device,
            MemorySecurityClass::SystemSecret,
            2 * DEVICE_PAGE_SIZE
        )
        .is_none());
        binding.security_class = MemorySecurityClass::SystemSecret;
        let accepted = make_plan(
            binding,
            device,
            MemorySecurityClass::SystemSecret,
            2 * DEVICE_PAGE_SIZE,
        )
        .unwrap();
        assert!(make_plan(
            binding,
            device,
            MemorySecurityClass::Ordinary,
            2 * DEVICE_PAGE_SIZE
        )
        .is_none());
        assert!(make_plan(
            binding,
            device,
            MemorySecurityClass::SystemSecret,
            DEVICE_PAGE_SIZE
        )
        .is_none());
        assert!(make_plan(
            binding,
            DeviceBinding {
                class: DeviceClass::Entropy,
                ..device
            },
            MemorySecurityClass::SystemSecret,
            2 * DEVICE_PAGE_SIZE
        )
        .is_none());
        assert!(make_plan(
            binding,
            DeviceBinding {
                driver: ObjectRef::new(HandleType::Process, 99, 1).unwrap(),
                ..device
            },
            MemorySecurityClass::SystemSecret,
            2 * DEVICE_PAGE_SIZE
        )
        .is_none());
        assert!(make_plan(
            binding,
            DeviceBinding {
                workspace: WorkspaceId::new(99).unwrap(),
                ..device
            },
            MemorySecurityClass::SystemSecret,
            2 * DEVICE_PAGE_SIZE
        )
        .is_none());
        let mut changed = binding;
        changed.profile.profile_key = DmaWindowProfileKey::new(2).unwrap();
        assert_ne!(
            accepted,
            make_plan(
                changed,
                device,
                MemorySecurityClass::SystemSecret,
                2 * DEVICE_PAGE_SIZE
            )
            .unwrap(),
            "plan identity derives the profile key from sealed policy"
        );

        // Continue through the actual resident boundary. A constructor-only test missed the
        // old blanket Secret rejection below the already approved Block policy.
        use crate::fault::{ResidentBackingReceipt, ResidentCapabilityKey};
        use crate::lifecycle::PageShareMode;
        let mut resident = ResidentPageAuthority::<3, 1>::new(ResidentCapabilityKey::for_test());
        let mut pages = [crate::vm::ResolvedResidentPage::for_test(1); 3];
        for (index, class) in [
            MemorySecurityClass::SystemSecret,
            MemorySecurityClass::SystemSecret,
            MemorySecurityClass::Ordinary,
        ]
        .into_iter()
        .enumerate()
        {
            let receipt = ResidentBackingReceipt::from_hivebase(
                start.context.workspace.workspace,
                device.hivebase_workspace,
                0x2000_0000 + index as u64 * DEVICE_PAGE_SIZE,
                ResidentPageSource::OwnedInitialized,
                100 + index as u64,
            )
            .unwrap();
            let (page, _) = resident
                .register_backing(
                    receipt,
                    MemoryObjectId::new(1, 1).unwrap(),
                    if index == 0 { 0 } else { 1 },
                    PageShareMode::Private,
                    class,
                    SecurityScopeId::new(1).unwrap(),
                )
                .unwrap();
            pages[index] = page;
        }
        let pin = crate::device::DmaPinId::new(0, 1).unwrap();
        assert_eq!(
            resident.prepare_dma_pin(pin, accepted, &pages[..1]).err(),
            Some(KernelStatus::InvalidDescriptor),
        );
        for wrong_pages in [
            [pages[0], pages[2]],
            [pages[1], pages[0]],
            [pages[0], pages[0]],
        ] {
            assert_eq!(
                resident.prepare_dma_pin(pin, accepted, &wrong_pages).err(),
                Some(KernelStatus::OperationDenied),
            );
        }
        let mut ordinary_binding = binding;
        ordinary_binding.security_class = MemorySecurityClass::Ordinary;
        let ordinary_plan = make_plan(
            ordinary_binding,
            device,
            MemorySecurityClass::Ordinary,
            2 * DEVICE_PAGE_SIZE,
        )
        .unwrap();
        assert_eq!(
            resident
                .prepare_dma_pin(pin, ordinary_plan, &pages[..2])
                .err(),
            Some(KernelStatus::OperationDenied),
        );
        // Failed whole-set preflights must leave the first valid page available. Losing the
        // local witness models an uncertain gateway return; recovery uses the same sealed plan.
        drop(
            resident
                .prepare_dma_pin(pin, accepted, &pages[..2])
                .unwrap(),
        );
        assert_eq!(
            resident
                .resume_prepared_dma_pin(pin, ordinary_plan, &pages[..2])
                .err(),
            Some(KernelStatus::OperationDenied),
        );
        assert_eq!(
            resident
                .resume_prepared_dma_pin(
                    crate::device::DmaPinId::new(0, 2).unwrap(),
                    accepted,
                    &pages[..2],
                )
                .err(),
            Some(KernelStatus::OperationDenied),
        );
        let resumed = resident
            .resume_prepared_dma_pin(pin, accepted, &pages[..2])
            .unwrap();
        resident.abort_dma_pin(resumed);
        let fresh = resident
            .prepare_dma_pin(pin, accepted, &pages[..2])
            .unwrap();
        resident.commit_dma_pin(fresh);
        assert_eq!(
            resident.prepare_dma_pin(pin, accepted, &pages[..2]).err(),
            Some(KernelStatus::OperationDenied),
        );
        assert_eq!(
            resident
                .resume_prepared_dma_pin(pin, accepted, &pages[..2])
                .err(),
            Some(KernelStatus::OperationDenied),
        );
        let page_ids = [pages[0].resident_id(), pages[1].resident_id()];
        assert_eq!(
            resident
                .prepare_dma_unpin(crate::device::DmaPinId::new(0, 2).unwrap(), &page_ids,)
                .err(),
            Some(KernelStatus::OperationDenied),
        );
        let unpin = resident.prepare_dma_unpin(pin, &page_ids).unwrap();
        resident.commit_dma_unpin(unpin);
        let next = resident
            .prepare_dma_pin(pin, accepted, &pages[..2])
            .unwrap();
        resident.abort_dma_pin(next);
    }

    #[test]
    fn activation_rejects_dma_profile_subset_or_policy_digest_drift() {
        let (generation, role, process, lifecycle_epoch, address_space) = boot_identity();
        let mut authority = MemoryControlAuthority::new();
        let object = authority
            .mint(
                generation,
                ROOT_INDEX,
                role,
                process,
                lifecycle_epoch,
                address_space,
                REGISTRY,
                1,
                0,
            )
            .unwrap();
        let mut binding = dma_profile_binding(2, 17, 3);
        let second = dma_profile_binding(2, 18, 3);
        binding.policy_set_digest = driver_dma_window_policy_projection_digest(
            &[Some(binding.profile), Some(second.profile)],
            2,
        )
        .unwrap();
        authority.stage_dma_profile(object, binding).unwrap();
        authority.commit_initial_table_binding(object, HandleTable::<4>::new().snapshot_id());
        assert!(matches!(
            authority.preflight_activate(object, start_fact(17), REGISTRY),
            Err(KernelStatus::InvalidDescriptor)
        ));
    }

    #[test]
    fn activation_rejects_bulk_profile_subset_or_policy_digest_drift() {
        let (generation, role, process, lifecycle_epoch, address_space) = boot_identity();
        let mut authority = MemoryControlAuthority::new();
        let object = authority
            .mint(
                generation,
                ROOT_INDEX,
                role,
                process,
                lifecycle_epoch,
                address_space,
                REGISTRY,
                0,
                1,
            )
            .unwrap();
        let mut binding = bulk_profile_binding(2, 17, 3);
        let second = bulk_profile_binding(2, 18, 4);
        let MemoryControlBulkProfileBinding::BootRoot(ref mut first_root) = binding else { unreachable!() };
        first_root.policy_set_digest = bulk_buffer_window_policy_projection_digest(
            &[Some(first_root.profile), Some(second.profile())],
            2,
        )
        .unwrap();
        authority.stage_bulk_profile(object, binding).unwrap();
        authority.commit_initial_table_binding(object, HandleTable::<4>::new().snapshot_id());
        assert!(matches!(
            authority.preflight_activate(object, start_fact(17), REGISTRY),
            Err(KernelStatus::InvalidDescriptor)
        ));
    }

    #[test]
    fn raw_secret_bulk_gate_preserves_class_and_rejects_binding_route_and_mapping_drift() {
        use shared::{block_service::*, system_boot::*};
        let mut lifecycle = Life::new(NoopPublication::new());
        let mut objects = Objects::new();
        let _owner_start = start_live_target(&mut lifecycle, &mut objects);
        let provider_start = start_boot_live_target(
            &mut lifecycle,
            BootGenerationId::new(91).unwrap(),
            RootRoleId::new(C3_ROOT_ROLE_IDS[C3_BLOCK_DRIVER_ROOT_INDEX as usize]).unwrap(),
            LaunchOperationId::new(502).unwrap(),
        );
        let layout = crate::lifecycle::testutil::fixture_layout(
            LaunchOperationId::new(70).unwrap(),
            AssemblyRevision::new(71).unwrap(),
        );
        let provider_layout = crate::lifecycle::testutil::fixture_boot_layout(
            LaunchOperationId::new(502).unwrap(),
            AssemblyRevision::new(71).unwrap(),
        );
        let mut owner_mapping = layout.mappings[2].unwrap();
        owner_mapping.binding.kind = crate::lifecycle::MappingObjectKind::Anonymous;
        owner_mapping.binding.security_class = MemorySecurityClass::SystemSecret;
        owner_mapping.binding.share = PageShareMode::Private;
        owner_mapping.population = crate::lifecycle::MappingPopulation::FullyMapped;
        owner_mapping.size = u64::from(RAW_STORE_BLOCK_BUFFER_PAGE_COUNT) * crate::vm::PAGE_SIZE;
        owner_mapping.read = true;
        owner_mapping.write = true;
        owner_mapping.execute = false;
        owner_mapping.content_sealed = false;
        owner_mapping.guard_low_size = 0;
        owner_mapping.guard_high_size = 0;
        let read_profile = MachineBulkBufferWindowProfile {
            profile_key: RAW_STORE_BLOCK_READ_PROFILE_KEY,
            owner_mapping_index: 3,
            endpoint_client_slot: RAW_STORE_BLOCK_ENDPOINT_SLOT,
            page_count: RAW_STORE_BLOCK_BUFFER_PAGE_COUNT,
            mode: RAW_STORE_BLOCK_BUFFER_MODE,
            buffer_operation_budget: RAW_STORE_BLOCK_BUFFER_OPERATION_BUDGET,
            buffer_deadline_window_ticks: RAW_STORE_BLOCK_BUFFER_DEADLINE_WINDOW_TICKS,
        };
        let write_profile = MachineBulkBufferWindowProfile {
            profile_key: RAW_STORE_BLOCK_WRITE_PROFILE_KEY,
            owner_mapping_index: 4,
            ..read_profile
        };
        let digest = bulk_buffer_window_policy_projection_digest(
            &[Some(read_profile), Some(write_profile)],
            2,
        )
        .unwrap();
        let mut owner_blueprint = blueprint(
            C3_RAW_STORE_ROOT_INDEX,
            C3_ROOT_ROLE_IDS[C3_RAW_STORE_ROOT_INDEX as usize],
            1 << C3_BLOCK_DRIVER_ROOT_INDEX,
            digest,
        );
        owner_blueprint.entry_contract = RAW_STORE_ENTRY_CONTRACT_ID;
        owner_blueprint.bulk_buffer_window_count = 2;
        let mut provider_blueprint = blueprint(
            C3_BLOCK_DRIVER_ROOT_INDEX,
            C3_ROOT_ROLE_IDS[C3_BLOCK_DRIVER_ROOT_INDEX as usize],
            0,
            [0; 32],
        );
        provider_blueprint.entry_contract = BLOCK_DRIVER_ENTRY_CONTRACT_ID;
        let route = crate::endpoint::EndpointRoute {
            provider: provider_start.process,
            endpoint_epoch: 5,
            publication: crate::endpoint::EndpointPublication {
                package_instance_id: [provider_start.context.package_instance.raw(), 0],
                workspace_id: [provider_start.context.workspace.workspace.raw(), 0],
                interface_id: BLOCK_SERVICE_INTERFACE_ID,
                interface_revision: BLOCK_SERVICE_INTERFACE_REVISION,
                operation_set_id: BLOCK_SERVICE_OPERATION_SET_ID,
                invocation_policy_id: 9,
            },
            policy_set_digest: crate::invocation::PolicySetDigest::from_authority([8; 32]),
        };
        let authority = MemoryControlAuthority::new();
        let derive = |owner, mapping, binding, provider, route, mode| {
            authority.derive_bulk_provider_mapping_for_binding(
                &lifecycle,
                owner,
                mapping,
                binding,
                provider,
                provider_start,
                route,
                VirtualLayoutReservationId::new(0, 1).unwrap(),
                provider_layout.seal.layout_window_start,
                mode,
            )
        };
        for profile in [read_profile, write_profile] {
            // This unit fixture represents the private binding after complete-set activation;
            // boot admission and materializer capture are verified independently.
            let sealed = MemoryControlBulkProfileBinding::BootRoot(MemoryControlBootBulkProfileBinding {
                owner_root_index: C3_RAW_STORE_ROOT_INDEX,
                profile,
                policy_set_digest: digest,
                endpoint: ObjectRef::new(HandleType::Endpoint, 2, 3).unwrap(),
                published_request_id: None,
            });
            let derived = derive(
                owner_blueprint,
                owner_mapping,
                sealed,
                provider_blueprint,
                route,
                PageShareMode::WriteTransferred,
            )
            .unwrap();
            assert_eq!(
                derived.binding.security_class,
                MemorySecurityClass::SystemSecret
            );
            // Secret provider memory stays private; WriteTransferred is the Buffer custody mode.
            assert_eq!(derived.binding.share, PageShareMode::Private);
            assert_eq!(derived.size, owner_mapping.size);
            assert!(derived.read && derived.write && !derived.execute);
            for variant in 0..7 {
                let mut wrong = owner_blueprint;
                match variant {
                    0 => wrong.root_index += 1,
                    1 => wrong.role = RootRoleId::new(wrong.role.raw() + 1).unwrap(),
                    2 => wrong.entry_contract = ENTROPY_ENTRY_CONTRACT_ID,
                    3 => wrong.dependency_mask = 0,
                    4 => wrong.bulk_buffer_window_count = 1,
                    5 => wrong.bulk_buffer_window_policy_digest[0] ^= 1,
                    // Full dependency equality is owned by Manifest admission. This leaf
                    // must reject a nonempty graph that lacks its direct Block edge.
                    _ => wrong.dependency_mask = 1 << C3_RNG_DRIVER_ROOT_INDEX,
                }
                assert_eq!(
                    derive(
                        wrong,
                        owner_mapping,
                        sealed,
                        provider_blueprint,
                        route,
                        PageShareMode::WriteTransferred
                    ),
                    Err(KernelStatus::OperationDenied)
                );
            }
            for variant in 0..7 {
                let mut wrong = sealed;
                let MemoryControlBulkProfileBinding::BootRoot(ref mut root) = wrong else { unreachable!() };
                match variant {
                    0 => root.owner_root_index += 1,
                    1 => root.profile.profile_key = BulkBufferProfileKey::new(9).unwrap(),
                    2 => root.profile.endpoint_client_slot += 1,
                    3 => root.profile.page_count = 2,
                    4 => root.profile.mode = MachineBulkBufferMode::ReadBorrowed,
                    5 => root.profile.buffer_operation_budget += 1,
                    _ => root.profile.buffer_deadline_window_ticks -= 1,
                }
                assert_eq!(
                    derive(
                        owner_blueprint,
                        owner_mapping,
                        wrong,
                        provider_blueprint,
                        route,
                        PageShareMode::WriteTransferred
                    ),
                    Err(KernelStatus::OperationDenied)
                );
            }
            for variant in 0..5 {
                let mut wrong = owner_mapping;
                match variant {
                    0 => wrong.binding.security_class = MemorySecurityClass::Ordinary,
                    1 => wrong.binding.share = PageShareMode::ReadBorrowed,
                    2 => wrong.size *= 2,
                    3 => wrong.write = false,
                    _ => wrong.guard_low_size = crate::vm::PAGE_SIZE,
                }
                assert_eq!(
                    derive(
                        owner_blueprint,
                        wrong,
                        sealed,
                        provider_blueprint,
                        route,
                        PageShareMode::WriteTransferred
                    ),
                    Err(KernelStatus::OperationDenied)
                );
            }
            for variant in 0..3 {
                let mut wrong = provider_blueprint;
                match variant {
                    0 => wrong.root_index = C3_RNG_DRIVER_ROOT_INDEX,
                    1 => wrong.role = RootRoleId::new(wrong.role.raw() + 1).unwrap(),
                    _ => wrong.entry_contract = RNG_DRIVER_ENTRY_CONTRACT_ID,
                }
                assert_eq!(
                    derive(
                        owner_blueprint,
                        owner_mapping,
                        sealed,
                        wrong,
                        route,
                        PageShareMode::WriteTransferred
                    ),
                    Err(KernelStatus::OperationDenied)
                );
            }
            for variant in 0..4 {
                let mut wrong = route;
                match variant {
                    0 => wrong.publication.interface_id = [0x1234, 0],
                    1 => wrong.publication.interface_revision -= 1,
                    2 => wrong.publication.operation_set_id += 1,
                    _ => wrong.provider.generation += 1,
                }
                assert_eq!(
                    derive(
                        owner_blueprint,
                        owner_mapping,
                        sealed,
                        provider_blueprint,
                        wrong,
                        PageShareMode::WriteTransferred
                    ),
                    Err(KernelStatus::OperationDenied)
                );
            }
            assert_eq!(
                derive(
                    owner_blueprint,
                    owner_mapping,
                    sealed,
                    provider_blueprint,
                    route,
                    PageShareMode::ReadBorrowed
                ),
                Err(KernelStatus::OperationDenied)
            );
        }
    }

    #[test]
    fn credential_bulk_gate_binds_raw_secret_and_identity_ordinary_profiles() {
        use shared::{identity_service as identity, raw_store_service as raw, system_boot::*};
        let mut lifecycle = Life::new(NoopPublication::new());
        let raw_start = start_boot_live_target(
            &mut lifecycle,
            BootGenerationId::new(91).unwrap(),
            RootRoleId::new(QEMU_VIRT_M1_ROOT_ROLE_IDS[C3_RAW_STORE_ROOT_INDEX as usize]).unwrap(),
            LaunchOperationId::new(502).unwrap(),
        );
        let identity_start = start_boot_live_target(
            &mut lifecycle,
            BootGenerationId::new(91).unwrap(),
            RootRoleId::new(QEMU_VIRT_M1_ROOT_ROLE_IDS[IDENTITY_ROOT_INDEX]).unwrap(),
            LaunchOperationId::new(503).unwrap(),
        );
        let layout = crate::lifecycle::testutil::fixture_layout(
            LaunchOperationId::new(70).unwrap(),
            AssemblyRevision::new(71).unwrap(),
        );
        let provider_layout = crate::lifecycle::testutil::fixture_boot_layout(
            LaunchOperationId::new(502).unwrap(),
            AssemblyRevision::new(71).unwrap(),
        );
        let mut owner_mapping = layout.mappings[2].unwrap();
        owner_mapping.binding.kind = crate::lifecycle::MappingObjectKind::Anonymous;
        owner_mapping.binding.share = PageShareMode::Private;
        owner_mapping.population = crate::lifecycle::MappingPopulation::FullyMapped;
        owner_mapping.size = crate::vm::PAGE_SIZE;
        owner_mapping.read = true;
        owner_mapping.write = true;
        owner_mapping.execute = false;
        owner_mapping.content_sealed = false;
        owner_mapping.guard_low_size = 0;
        owner_mapping.guard_high_size = 0;
        let profiles = [
            MachineBulkBufferWindowProfile {
                profile_key: CREDENTIAL_RAW_READ_PROFILE_KEY,
                owner_mapping_index: 3,
                endpoint_client_slot: CREDENTIAL_RAW_CLIENT_SLOT,
                page_count: 1,
                mode: MachineBulkBufferMode::WriteTransferred,
                buffer_operation_budget: 1,
                buffer_deadline_window_ticks: u64::MAX / 2,
            },
            MachineBulkBufferWindowProfile {
                profile_key: CREDENTIAL_IDENTITY_PROFILE_KEY,
                owner_mapping_index: 4,
                endpoint_client_slot: CREDENTIAL_IDENTITY_CLIENT_SLOT,
                page_count: 1,
                mode: MachineBulkBufferMode::WriteTransferred,
                buffer_operation_budget: 1,
                buffer_deadline_window_ticks: u64::MAX / 2,
            },
        ];
        let digest =
            bulk_buffer_window_policy_projection_digest(&[Some(profiles[0]), Some(profiles[1])], 2)
                .unwrap();
        let mut owner = blueprint(
            CREDENTIAL_ROOT_INDEX as u32,
            QEMU_VIRT_M1_ROOT_ROLE_IDS[CREDENTIAL_ROOT_INDEX],
            (1 << C3_ENTROPY_ROOT_INDEX) | (1 << IDENTITY_ROOT_INDEX),
            digest,
        );
        owner.entry_contract = CREDENTIAL_ENTRY_CONTRACT_ID;
        owner.bulk_buffer_window_count = 2;
        for (
            index,
            (profile, class, provider, start, entry, interface_id, revision, operation_set),
        ) in [
            (
                profiles[0],
                MemorySecurityClass::SystemSecret,
                C3_RAW_STORE_ROOT_INDEX as usize,
                raw_start,
                RAW_STORE_ENTRY_CONTRACT_ID,
                raw::RAW_STORE_SERVICE_INTERFACE_ID,
                raw::RAW_STORE_SERVICE_INTERFACE_REVISION,
                raw::RAW_STORE_SERVICE_OPERATION_SET_ID,
            ),
            (
                profiles[1],
                MemorySecurityClass::Ordinary,
                IDENTITY_ROOT_INDEX,
                identity_start,
                IDENTITY_ENTRY_CONTRACT_ID,
                identity::INTERFACE_ID,
                identity::INTERFACE_REVISION,
                identity::OPERATION_SET_ID,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            owner_mapping.binding.security_class = class;
            let provider_blueprint = {
                let mut b = blueprint(
                    provider as u32,
                    QEMU_VIRT_M1_ROOT_ROLE_IDS[provider],
                    0,
                    [0; 32],
                );
                b.entry_contract = entry;
                b
            };
            let route = crate::endpoint::EndpointRoute {
                provider: start.process,
                endpoint_epoch: 5,
                publication: crate::endpoint::EndpointPublication {
                    package_instance_id: [start.context.package_instance.raw(), 0],
                    workspace_id: [start.context.workspace.workspace.raw(), 0],
                    interface_id,
                    interface_revision: revision,
                    operation_set_id: operation_set,
                    invocation_policy_id: 9,
                },
                policy_set_digest: crate::invocation::PolicySetDigest::from_authority([8; 32]),
            };
            // Private post-activation fixture; full boot admission is tested separately.
            let sealed = MemoryControlBulkProfileBinding::BootRoot(MemoryControlBootBulkProfileBinding {
                owner_root_index: CREDENTIAL_ROOT_INDEX as u32,
                profile,
                policy_set_digest: digest,
                endpoint: ObjectRef::new(HandleType::Endpoint, 2 + index as u32, 3).unwrap(),
                published_request_id: None,
            });
            let derived = MemoryControlAuthority::new()
                .derive_bulk_provider_mapping_for_binding(
                    &lifecycle,
                    owner,
                    owner_mapping,
                    sealed,
                    provider_blueprint,
                    start,
                    route,
                    VirtualLayoutReservationId::new(0, 1).unwrap(),
                    provider_layout.seal.layout_window_start,
                    PageShareMode::WriteTransferred,
                )
                .unwrap();
            assert_eq!(derived.binding.security_class, class);
            assert_eq!(derived.size, crate::vm::PAGE_SIZE);
            assert!(derived.read && derived.write && !derived.execute);
            assert_eq!(derived.binding.share, PageShareMode::Private);

            let derive = |owner_blueprint, mapping, binding, provider_blueprint, route, mode| {
                MemoryControlAuthority::new().derive_bulk_provider_mapping_for_binding(
                    &lifecycle,
                    owner_blueprint,
                    mapping,
                    binding,
                    provider_blueprint,
                    start,
                    route,
                    VirtualLayoutReservationId::new(0, 1).unwrap(),
                    provider_layout.seal.layout_window_start,
                    mode,
                )
            };
            for variant in 0..7 {
                let mut wrong = owner;
                match variant {
                    0 => wrong.root_index += 1,
                    1 => wrong.role = RootRoleId::new(wrong.role.raw() + 1).unwrap(),
                    2 => wrong.entry_contract = IDENTITY_ENTRY_CONTRACT_ID,
                    3 => wrong.dependency_mask = 0,
                    4 => wrong.bulk_buffer_window_count = 1,
                    5 => wrong.bulk_buffer_window_policy_digest[0] ^= 1,
                    _ => wrong.dependency_mask |= 1 << C3_RAW_STORE_ROOT_INDEX,
                }
                assert_eq!(
                    derive(
                        wrong,
                        owner_mapping,
                        sealed,
                        provider_blueprint,
                        route,
                        PageShareMode::WriteTransferred
                    ),
                    Err(KernelStatus::OperationDenied),
                    "profile {index} owner variant {variant}"
                );
            }
            for variant in 0..7 {
                let mut wrong = sealed;
                let MemoryControlBulkProfileBinding::BootRoot(ref mut root) = wrong else { unreachable!() };
                match variant {
                    0 => root.owner_root_index += 1,
                    1 => root.profile.profile_key = BulkBufferProfileKey::new(9).unwrap(),
                    2 => root.profile.endpoint_client_slot += 1,
                    3 => root.profile.page_count = 2,
                    4 => root.profile.mode = MachineBulkBufferMode::ReadBorrowed,
                    5 => root.profile.buffer_operation_budget += 1,
                    _ => root.profile.buffer_deadline_window_ticks -= 1,
                }
                assert_eq!(
                    derive(
                        owner,
                        owner_mapping,
                        wrong,
                        provider_blueprint,
                        route,
                        PageShareMode::WriteTransferred
                    ),
                    Err(KernelStatus::OperationDenied),
                    "profile {index} sealed variant {variant}"
                );
            }
            for variant in 0..7 {
                let mut wrong = owner_mapping;
                match variant {
                    0 => {
                        wrong.binding.security_class = if class == MemorySecurityClass::SystemSecret
                        {
                            MemorySecurityClass::Ordinary
                        } else {
                            MemorySecurityClass::SystemSecret
                        }
                    }
                    1 => wrong.binding.share = PageShareMode::ReadBorrowed,
                    2 => wrong.size *= 2,
                    3 => wrong.write = false,
                    4 => wrong.execute = true,
                    5 => wrong.guard_low_size = crate::vm::PAGE_SIZE,
                    _ => wrong.content_sealed = true,
                }
                assert_eq!(
                    derive(
                        owner,
                        wrong,
                        sealed,
                        provider_blueprint,
                        route,
                        PageShareMode::WriteTransferred
                    ),
                    Err(KernelStatus::OperationDenied),
                    "profile {index} mapping variant {variant}"
                );
            }
            for variant in 0..3 {
                let mut wrong = provider_blueprint;
                match variant {
                    0 => wrong.root_index += 1,
                    1 => wrong.role = RootRoleId::new(wrong.role.raw() + 1).unwrap(),
                    _ => wrong.entry_contract = CREDENTIAL_ENTRY_CONTRACT_ID,
                }
                assert_eq!(
                    derive(
                        owner,
                        owner_mapping,
                        sealed,
                        wrong,
                        route,
                        PageShareMode::WriteTransferred
                    ),
                    Err(KernelStatus::OperationDenied),
                    "profile {index} provider variant {variant}"
                );
            }
            for variant in 0..4 {
                let mut wrong = route;
                match variant {
                    0 => wrong.publication.interface_id = [0x1234, 0],
                    1 => wrong.publication.interface_revision += 1,
                    2 => wrong.publication.operation_set_id += 1,
                    _ => wrong.provider.generation += 1,
                }
                assert_eq!(
                    derive(
                        owner,
                        owner_mapping,
                        sealed,
                        provider_blueprint,
                        wrong,
                        PageShareMode::WriteTransferred
                    ),
                    Err(KernelStatus::OperationDenied),
                    "profile {index} route variant {variant}"
                );
            }
            assert_eq!(
                derive(
                    owner,
                    owner_mapping,
                    sealed,
                    provider_blueprint,
                    route,
                    PageShareMode::ReadBorrowed
                ),
                Err(KernelStatus::OperationDenied),
                "profile {index} borrowed mode"
            );
        }
    }

    #[test]
    fn mm_bulk_provider_requires_the_actual_package_source_profile() {
        let owner = ObjectRef::new(HandleType::Process, 6, 1).unwrap();
        let mm = ObjectRef::new(HandleType::Process, 1, 1).unwrap();
        let mut package = blueprint(7, 8, 1 << 1, [2; 32]);
        package.entry_contract = shared::system_boot::PACKAGE_ENTRY_CONTRACT_ID;
        let profile = packaging::qemu_virt_m1_c3::package_source_bulk_profile(3).unwrap();
        let route = crate::endpoint::EndpointRoute {
            provider: mm,
            endpoint_epoch: 5,
            publication: crate::endpoint::EndpointPublication {
                package_instance_id: [1, 0],
                workspace_id: [1, 0],
                interface_id: shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_ID,
                interface_revision: shared::memory_service::C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
                operation_set_id: shared::memory_service::C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
                invocation_policy_id: 9,
            },
            policy_set_digest: crate::invocation::PolicySetDigest::from_authority([8; 32]),
        };
        let authority = MemoryControlAuthority::new();
        assert_eq!(
            authority.validate_bulk_provider(owner, mm, package, profile, route),
            Ok(())
        );
        let raw = packaging::qemu_virt_m1_c3::package_raw_bulk_profile(2).unwrap();
        assert_eq!(
            authority.validate_bulk_provider(owner, mm, package, raw, route),
            Err(KernelStatus::OperationDenied)
        );
        let mut wrong = profile;
        wrong.mode = MachineBulkBufferMode::WriteTransferred;
        assert_eq!(
            authority.validate_bulk_provider(owner, mm, package, wrong, route),
            Err(KernelStatus::OperationDenied)
        );
        let mut not_package = package;
        not_package.entry_contract = shared::system_boot::IDENTITY_ENTRY_CONTRACT_ID;
        assert_eq!(
            authority.validate_bulk_provider(owner, mm, not_package, profile, route),
            Err(KernelStatus::OperationDenied)
        );
        let mut self_route = route;
        self_route.provider = owner;
        assert_eq!(
            authority.validate_bulk_provider(owner, mm, package, profile, self_route),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn mm_bulk_provider_accepts_the_local_assembler_ordinary_window() {
        use shared::system_boot as boot;
        let owner = ObjectRef::new(HandleType::Process, 8, 1).unwrap();
        let mm = ObjectRef::new(HandleType::Process, 1, 1).unwrap();
        let mut assembler = blueprint(shared::boot_policy::M1_SYSTEM_ROOT_COUNT - 1,
            boot::QEMU_VIRT_M1_ROOT_ROLE_IDS[boot::ASSEMBLER_ROOT_INDEX],
            boot::M1_SYSTEM_ASSEMBLER_START_AFTER_MASK, [2; 32]);
        assembler.entry_contract = boot::ASSEMBLER_ENTRY_CONTRACT_ID;
        assembler.initial_handle_count = boot::M1_SYSTEM_ASSEMBLER_INITIAL_HANDLE_COUNT as u32;
        assembler.bulk_buffer_window_count = 3;
        let profile = MachineBulkBufferWindowProfile {
            profile_key: boot::ASSEMBLER_ORDINARY_PROFILE_KEY,
            owner_mapping_index: 5,
            endpoint_client_slot: boot::ASSEMBLER_MEMORY_CLIENT_SLOT,
            page_count: boot::ASSEMBLER_ORDINARY_PAGE_COUNT,
            mode: MachineBulkBufferMode::ReadBorrowed,
            buffer_operation_budget: boot::ASSEMBLER_BULK_OPERATION_BUDGET,
            buffer_deadline_window_ticks: boot::ASSEMBLER_BULK_DEADLINE_WINDOW_TICKS,
        };
        let route = crate::endpoint::EndpointRoute {
            provider: mm,
            endpoint_epoch: 5,
            publication: crate::endpoint::EndpointPublication {
                package_instance_id: [1, 0], workspace_id: [1, 0],
                interface_id: shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_ID,
                interface_revision: shared::memory_service::C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION,
                operation_set_id: shared::memory_service::C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID,
                invocation_policy_id: 9,
            },
            policy_set_digest: crate::invocation::PolicySetDigest::from_authority([8; 32]),
        };
        let authority = MemoryControlAuthority::new();
        assert_eq!(authority.validate_bulk_provider(owner, mm, assembler, profile, route), Ok(()));
        let mut normal = assembler;
        normal.root_index = shared::boot_policy::M1_NORMAL_ROOT_COUNT - 1;
        normal.initial_handle_count = boot::M1_NORMAL_ASSEMBLER_INITIAL_HANDLE_COUNT as u32;
        normal.dependency_mask = 1 << boot::C3_AUDIT_ROOT_INDEX;
        normal.bulk_buffer_window_count = 4;
        assert_eq!(authority.validate_bulk_provider(owner, mm, normal, profile, route), Ok(()));
        for variant in 0..8 {
            let mut wrong = assembler;
            match variant {
                0 => wrong.root_index = 3, // NORMAL ordinal with SYSTEM shape.
                1 => wrong.root_index = boot::ASSEMBLER_ROOT_INDEX as u32, // Legacy C4.
                2 => wrong.role = RootRoleId::new(8).unwrap(),
                3 => wrong.entry_contract = boot::IDENTITY_ENTRY_CONTRACT_ID,
                4 => wrong.bulk_buffer_window_count = 2,
                5 => wrong.initial_handle_count = boot::ASSEMBLER_INITIAL_HANDLE_COUNT as u32,
                6 => wrong.dependency_mask = 0,
                _ => wrong.entry_contract = boot::PACKAGE_ENTRY_CONTRACT_ID,
            }
            assert_eq!(authority.validate_bulk_provider(owner, mm, wrong, profile, route),
                Err(KernelStatus::OperationDenied), "owner variant {variant}");
        }
        for variant in 0..7 {
            let mut wrong = profile;
            match variant {
                0 => wrong.profile_key = boot::ASSEMBLER_CATALOG_PROFILE_KEY,
                1 => wrong.profile_key = boot::ASSEMBLER_RAW_PROFILE_KEY,
                2 => wrong.endpoint_client_slot = boot::ASSEMBLER_PACKAGE_CLIENT_SLOT,
                3 => wrong.page_count += 1,
                4 => wrong.mode = MachineBulkBufferMode::WriteTransferred,
                5 => wrong.buffer_operation_budget += 1,
                _ => wrong.buffer_deadline_window_ticks -= 1,
            }
            assert_eq!(authority.validate_bulk_provider(owner, mm, assembler, wrong, route),
                Err(KernelStatus::OperationDenied), "profile variant {variant}");
        }
        for variant in 0..4 {
            let mut wrong = route;
            match variant {
                0 => wrong.provider = owner,
                1 => wrong.publication.interface_id = shared::block_service::BLOCK_SERVICE_INTERFACE_ID,
                2 => wrong.publication.interface_revision += 1,
                _ => wrong.publication.operation_set_id = shared::block_service::BLOCK_SERVICE_OPERATION_SET_ID,
            }
            assert_eq!(authority.validate_bulk_provider(owner, mm, assembler, profile, wrong),
                Err(KernelStatus::OperationDenied), "route variant {variant}");
        }
    }

    #[test]
    fn entropy_secret_bulk_gate_requires_exact_root_provider_and_route() {
        let mut lifecycle = Life::new(NoopPublication::new());
        let mut objects = Objects::new();
        let _owner_start = start_live_target(&mut lifecycle, &mut objects);
        let provider_start = start_boot_live_target(
            &mut lifecycle,
            BootGenerationId::new(91).unwrap(),
            RootRoleId::new(C3_ROOT_ROLE_IDS[C3_RNG_DRIVER_ROOT_INDEX as usize]).unwrap(),
            LaunchOperationId::new(502).unwrap(),
        );
        let fixture_layout = crate::lifecycle::testutil::fixture_layout(
            LaunchOperationId::new(70).unwrap(),
            AssemblyRevision::new(71).unwrap(),
        );
        let owner_layout = fixture_layout;
        let provider_layout = crate::lifecycle::testutil::fixture_boot_layout(
            LaunchOperationId::new(502).unwrap(),
            AssemblyRevision::new(71).unwrap(),
        );
        let mut owner_mapping = owner_layout.mappings[2].unwrap();
        owner_mapping.binding.kind = crate::lifecycle::MappingObjectKind::Anonymous;
        owner_mapping.binding.security_class =
            shared::memory_security::MemorySecurityClass::SystemSecret;
        owner_mapping.size = crate::vm::PAGE_SIZE;
        owner_mapping.read = true;
        owner_mapping.write = true;
        owner_mapping.execute = false;
        owner_mapping.content_sealed = false;
        owner_mapping.guard_low_size = 0;
        owner_mapping.guard_high_size = 0;
        owner_mapping.population = crate::lifecycle::MappingPopulation::FullyMapped;

        let provider_base = provider_layout.seal.layout_window_start;
        let reservation = VirtualLayoutReservationId::new(0, 1).unwrap();
        let sealed = entropy_bulk_profile_binding(3);
        let owner_blueprint = blueprint(
            C3_ENTROPY_ROOT_INDEX,
            C3_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize],
            1u16 << C3_RNG_DRIVER_ROOT_INDEX,
            sealed.policy_set_digest(),
        );
        let provider_blueprint = blueprint(
            C3_RNG_DRIVER_ROOT_INDEX,
            C3_ROOT_ROLE_IDS[C3_RNG_DRIVER_ROOT_INDEX as usize],
            0,
            [0; 32],
        );
        let route = crate::endpoint::EndpointRoute {
            provider: provider_start.process,
            endpoint_epoch: 5,
            publication: crate::endpoint::EndpointPublication {
                package_instance_id: [provider_start.context.package_instance.raw(), 0],
                workspace_id: [provider_start.context.workspace.workspace.raw(), 0],
                interface_id: ENTROPY_SOURCE_INTERFACE_ID,
                interface_revision: ENTROPY_SOURCE_INTERFACE_REVISION,
                operation_set_id: ENTROPY_SOURCE_OPERATION_SET_ID,
                invocation_policy_id: 9,
            },
            policy_set_digest: crate::invocation::PolicySetDigest::from_authority([8; 32]),
        };
        let authority = MemoryControlAuthority::new();
        let derived = authority
            .derive_bulk_provider_mapping_for_binding(
                &lifecycle,
                owner_blueprint,
                owner_mapping,
                sealed,
                provider_blueprint,
                provider_start,
                route,
                reservation,
                provider_base,
                PageShareMode::WriteTransferred,
            )
            .unwrap();
        assert_eq!(
            derived.binding.security_class,
            shared::memory_security::MemorySecurityClass::SystemSecret
        );
        assert_eq!(derived.base, provider_base);
        assert_eq!(derived.size, crate::vm::PAGE_SIZE);
        assert!(derived.write);

        let mut wrong_dependency = owner_blueprint;
        wrong_dependency.dependency_mask = 0;
        assert_eq!(
            authority.derive_bulk_provider_mapping_for_binding(
                &lifecycle,
                wrong_dependency,
                owner_mapping,
                sealed,
                provider_blueprint,
                provider_start,
                route,
                reservation,
                provider_base,
                PageShareMode::WriteTransferred,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut wrong_owner_role = owner_blueprint;
        wrong_owner_role.role =
            RootRoleId::new(C3_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize] + 1).unwrap();
        assert_eq!(
            authority.derive_bulk_provider_mapping_for_binding(
                &lifecycle,
                wrong_owner_role,
                owner_mapping,
                sealed,
                provider_blueprint,
                provider_start,
                route,
                reservation,
                provider_base,
                PageShareMode::WriteTransferred,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut wrong_provider = provider_blueprint;
        wrong_provider.root_index = C3_RNG_DRIVER_ROOT_INDEX - 1;
        assert_eq!(
            authority.derive_bulk_provider_mapping_for_binding(
                &lifecycle,
                owner_blueprint,
                owner_mapping,
                sealed,
                wrong_provider,
                provider_start,
                route,
                reservation,
                provider_base,
                PageShareMode::WriteTransferred,
            ),
            Err(KernelStatus::OperationDenied)
        );
        let mut wrong_route = route;
        wrong_route.publication.interface_id = [0x4242, 0];
        assert_eq!(
            authority.derive_bulk_provider_mapping_for_binding(
                &lifecycle,
                owner_blueprint,
                owner_mapping,
                sealed,
                provider_blueprint,
                provider_start,
                wrong_route,
                reservation,
                provider_base,
                PageShareMode::WriteTransferred,
            ),
            Err(KernelStatus::OperationDenied)
        );
        let mut wrong_operation_set = route;
        wrong_operation_set.publication.operation_set_id += 1;
        assert_eq!(
            authority.derive_bulk_provider_mapping_for_binding(
                &lifecycle,
                owner_blueprint,
                owner_mapping,
                sealed,
                provider_blueprint,
                provider_start,
                wrong_operation_set,
                reservation,
                provider_base,
                PageShareMode::WriteTransferred,
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.derive_bulk_provider_mapping_for_binding(
                &lifecycle,
                owner_blueprint,
                owner_mapping,
                sealed,
                provider_blueprint,
                provider_start,
                route,
                reservation,
                provider_base,
                PageShareMode::ReadBorrowed,
            ),
            Err(KernelStatus::OperationDenied)
        );
    }

    // Host-only leaf integration: blueprint, activation binding and process publication are
    // explicit fixtures. Plan/handle mapping shape and provider intent come from captured M1.
    fn derive_actual_secret_bulk_case(
        name: &str,
        expected_object: u32,
        owner_root: u32,
        provider_root: u32,
        owner_role: u64,
        provider_role: u64,
        entry: shared::startup_abi::EntryContractId,
        provider_entry: shared::startup_abi::EntryContractId,
        provider_interface: [u64; 2],
        provider_revision: u32,
        provider_operation_set: u64,
        endpoint_slot: u32,
        profiles: &[MachineBulkBufferWindowProfile],
        dependencies: u16,
    ) {
        use shared::boot_root::{InitialHandlePlanView, RootImageMappingKind, RootImagePlanView};
        let dir = std::path::PathBuf::from(
            std::env::var_os("SCRIPTOS_B1_SYSTEM_ARTIFACT_DIR").expect("artifact input directory"),
        );
        let plan_bytes = std::fs::read(dir.join(std::format!("{name}.plan"))).unwrap();
        let handles_bytes = std::fs::read(dir.join(std::format!("{name}.handles"))).unwrap();
        let plan = RootImagePlanView::parse(&plan_bytes).unwrap();
        let handles = InitialHandlePlanView::parse(&handles_bytes).unwrap();
        assert_eq!(plan.header().root_image_bytes_object, expected_object);
        let image_bytes = std::fs::read(dir.join(std::format!("{name}.image"))).unwrap();
        plan.validate_image_bytes(expected_object, &image_bytes)
            .unwrap();
        let mut owner_mapping = crate::lifecycle::testutil::fixture_layout(
            LaunchOperationId::new(70).unwrap(),
            AssemblyRevision::new(71).unwrap(),
        )
        .mappings[2]
            .unwrap();
        for profile in profiles {
            let actual = plan.mapping(profile.owner_mapping_index as usize).unwrap();
            assert_eq!(actual.kind, RootImageMappingKind::ZeroedPrivate);
            assert_eq!(actual.security_class, MemorySecurityClass::SystemSecret);
            assert_eq!(actual.memory_bytes, crate::vm::PAGE_SIZE);
            assert_eq!(actual.permissions.bits(), 0b11);
            assert_eq!((actual.guard_low_bytes, actual.guard_high_bytes), (0, 0));
            let intent = handles
                .intent_at_slot(profile.endpoint_client_slot)
                .unwrap();
            assert_eq!(
                intent.source_kind,
                shared::boot_root::BootHandleSourceKind::EndpointClient
            );
            assert_eq!(intent.source_root_index, provider_root);
            assert_eq!(intent.interface_id, provider_interface);
            assert_eq!(intent.interface_revision, provider_revision);
            assert_eq!(profile.endpoint_client_slot, endpoint_slot);
        }
        let actual = plan
            .mapping(profiles[0].owner_mapping_index as usize)
            .unwrap();
        owner_mapping.binding.kind = crate::lifecycle::MappingObjectKind::Anonymous;
        owner_mapping.binding.security_class = actual.security_class;
        owner_mapping.binding.share = PageShareMode::Private;
        owner_mapping.population = crate::lifecycle::MappingPopulation::FullyMapped;
        owner_mapping.size = actual.memory_bytes;
        owner_mapping.read = actual.permissions.read();
        owner_mapping.write = actual.permissions.write();
        owner_mapping.execute = actual.permissions.execute();
        owner_mapping.content_sealed = false;
        owner_mapping.guard_low_size = actual.guard_low_bytes;
        owner_mapping.guard_high_size = actual.guard_high_bytes;

        let digest = bulk_buffer_window_policy_projection_digest(
            &profiles
                .iter()
                .copied()
                .map(Some)
                .collect::<std::vec::Vec<_>>(),
            profiles.len(),
        )
        .unwrap();
        let mut owner = blueprint(owner_root, owner_role, dependencies, digest);
        owner.entry_contract = entry;
        owner.bulk_buffer_window_count = profiles.len() as u32;
        let mut provider = blueprint(provider_root, provider_role, 0, [0; 32]);
        provider.entry_contract = provider_entry;

        let mut lifecycle = Life::new(NoopPublication::new());
        let mut objects = Objects::new();
        let _owner_start = start_live_target(&mut lifecycle, &mut objects);
        let provider_start = start_boot_live_target(
            &mut lifecycle,
            BootGenerationId::new(91).unwrap(),
            RootRoleId::new(provider_role).unwrap(),
            LaunchOperationId::new(502).unwrap(),
        );
        let provider_layout = crate::lifecycle::testutil::fixture_boot_layout(
            LaunchOperationId::new(502).unwrap(),
            AssemblyRevision::new(71).unwrap(),
        );
        let route = crate::endpoint::EndpointRoute {
            provider: provider_start.process,
            endpoint_epoch: 5,
            publication: crate::endpoint::EndpointPublication {
                package_instance_id: [provider_start.context.package_instance.raw(), 0],
                workspace_id: [provider_start.context.workspace.workspace.raw(), 0],
                interface_id: provider_interface,
                interface_revision: provider_revision,
                operation_set_id: provider_operation_set,
                invocation_policy_id: 9,
            },
            policy_set_digest: crate::invocation::PolicySetDigest::from_authority([8; 32]),
        };
        let authority = MemoryControlAuthority::new();
        for profile in profiles {
            let sealed = MemoryControlBulkProfileBinding::BootRoot(MemoryControlBootBulkProfileBinding {
                owner_root_index: owner_root,
                profile: *profile,
                policy_set_digest: digest,
                endpoint: ObjectRef::new(HandleType::Endpoint, 2, 3).unwrap(),
                published_request_id: None,
            });
            let derive = |owner, mapping, route, mode| {
                authority.derive_bulk_provider_mapping_for_binding(
                    &lifecycle,
                    owner,
                    mapping,
                    sealed,
                    provider,
                    provider_start,
                    route,
                    VirtualLayoutReservationId::new(0, 1).unwrap(),
                    provider_layout.seal.layout_window_start,
                    mode,
                )
            };
            let derived =
                derive(owner, owner_mapping, route, PageShareMode::WriteTransferred).unwrap();
            assert_eq!(derived.binding, owner_mapping.binding);
            assert_eq!(
                derived.binding.security_class,
                MemorySecurityClass::SystemSecret
            );
            assert_eq!(derived.binding.share, PageShareMode::Private);
            assert_eq!(
                derived.population,
                crate::lifecycle::MappingPopulation::CustodyLatent
            );
            assert_eq!(derived.base, provider_layout.seal.layout_window_start);
            assert_eq!(derived.size, crate::vm::PAGE_SIZE);
            assert!(derived.read && derived.write && !derived.execute);
            let mut no_provider_edge = owner;
            no_provider_edge.dependency_mask = 1 << shared::system_boot::C3_AUDIT_ROOT_INDEX;
            assert!(derive(
                no_provider_edge,
                owner_mapping,
                route,
                PageShareMode::WriteTransferred
            )
            .is_err());
            assert!(derive(owner, owner_mapping, route, PageShareMode::ReadBorrowed).is_err());
            let mut ordinary = owner_mapping;
            ordinary.binding.security_class = MemorySecurityClass::Ordinary;
            if owner_root == shared::system_boot::C3_RAW_STORE_ROOT_INDEX {
                assert_eq!(
                    derive(owner, ordinary, route, PageShareMode::WriteTransferred),
                    Err(KernelStatus::OperationDenied)
                );
            } else {
                // The Secret leaf rejects this class; the existing generic branch admits
                // Ordinary windows. Full admission has already frozen the actual plan class.
                assert!(!MemoryControlAuthority::exact_entropy_secret_bulk_owner(
                    owner, ordinary, sealed
                ));
                assert_eq!(
                    derive(owner, ordinary, route, PageShareMode::WriteTransferred)
                        .unwrap()
                        .binding
                        .security_class,
                    MemorySecurityClass::Ordinary
                );
            }
            let mut wrong_route = route;
            wrong_route.publication.interface_id = [0x4242, 0];
            assert!(derive(
                owner,
                owner_mapping,
                wrong_route,
                PageShareMode::WriteTransferred
            )
            .is_err());
        }
    }

    #[test]
    #[ignore = "requires captured M1 SYSTEM artifact parts in SCRIPTOS_B1_SYSTEM_ARTIFACT_DIR"]
    fn actual_m1_raw_store_secret_bulk_runtime_leaf() {
        use shared::{block_service::*, system_boot::*};
        let profiles = packaging::qemu_virt_m1_c3::raw_store_bulk_buffer_profiles(3, 4).unwrap();
        derive_actual_secret_bulk_case(
            "raw-store",
            23,
            C3_RAW_STORE_ROOT_INDEX,
            C3_BLOCK_DRIVER_ROOT_INDEX,
            C3_ROOT_ROLE_IDS[C3_RAW_STORE_ROOT_INDEX as usize],
            C3_ROOT_ROLE_IDS[C3_BLOCK_DRIVER_ROOT_INDEX as usize],
            RAW_STORE_ENTRY_CONTRACT_ID,
            BLOCK_DRIVER_ENTRY_CONTRACT_ID,
            BLOCK_SERVICE_INTERFACE_ID,
            BLOCK_SERVICE_INTERFACE_REVISION,
            BLOCK_SERVICE_OPERATION_SET_ID,
            RAW_STORE_BLOCK_ENDPOINT_SLOT,
            &profiles,
            (1 << C3_AUDIT_ROOT_INDEX) | (1 << C3_BLOCK_DRIVER_ROOT_INDEX),
        );
    }

    #[test]
    #[ignore = "requires captured M1 SYSTEM artifact parts in SCRIPTOS_B1_SYSTEM_ARTIFACT_DIR"]
    fn actual_m1_entropy_secret_bulk_runtime_leaf() {
        use shared::system_boot::*;
        let profile = packaging::qemu_virt_m1_c3::entropy_source_bulk_profile(3).unwrap();
        derive_actual_secret_bulk_case(
            "entropy",
            27,
            C3_ENTROPY_ROOT_INDEX,
            C3_RNG_DRIVER_ROOT_INDEX,
            C3_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize],
            C3_ROOT_ROLE_IDS[C3_RNG_DRIVER_ROOT_INDEX as usize],
            ENTROPY_ENTRY_CONTRACT_ID,
            RNG_DRIVER_ENTRY_CONTRACT_ID,
            ENTROPY_SOURCE_INTERFACE_ID,
            ENTROPY_SOURCE_INTERFACE_REVISION,
            ENTROPY_SOURCE_OPERATION_SET_ID,
            ENTROPY_SOURCE_CLIENT_SLOT,
            &[profile],
            (1 << C3_AUDIT_ROOT_INDEX) | (1 << C3_RNG_DRIVER_ROOT_INDEX),
        );
    }

    #[test]
    fn active_dispatch_projects_observes_cancels_and_acknowledges_exact_reservation() {
        let mut lifecycle = Life::new(NoopPublication::new());
        let mut objects = Objects::new();
        let target = start_live_target(&mut lifecycle, &mut objects);
        let fault = crate::lifecycle::testutil::fault_for_live_layouts(&lifecycle);
        let (mut control, object, _) = prepared_authority();
        let mm_start = start_fact(17);
        let activation = control
            .preflight_activate(object, mm_start, REGISTRY)
            .unwrap();
        control.commit_activate(activation);

        let mut table = HandleTable::<8>::new();
        let control_handle = table
            .issue(
                object,
                grant(
                    Rights::from_bits(MEMORY_CONTROL_KNOWN_RIGHTS),
                    8,
                    control.current_revocation(object).unwrap(),
                ),
            )
            .unwrap();
        let address_space = MemoryControlAddressSpaceIdentity::new(
            target.address_space.slot,
            target.address_space.generation,
        )
        .unwrap();
        let reservation = VirtualLayoutReservationId::new(0, 1).unwrap();
        let project = MemoryControlDeviceLayoutRequest::Project {
            address_space,
            reservation,
            gva: 0x5000_0000,
            length: MEMORY_CONTROL_PAGE_BYTES,
            writable: true,
        };
        let observe = MemoryControlDeviceLayoutRequest::Observe {
            address_space,
            reservation,
        };
        let observe_descriptor = issue_descriptor(&mut objects, &mut table, observe);
        assert_eq!(
            control
                .dispatch_device_layout_for_test(
                    BootGenerationId::new(7).unwrap(),
                    &mut lifecycle,
                    mm_start,
                    &table,
                    &objects,
                    &fault,
                    invoke_request(control_handle, observe_descriptor, observe.operation()),
                    Deadline::new(50, 3),
                )
                .words,
            [KernelStatus::StalePermit as u64, 0, 0, 0]
        );
        let project_descriptor = issue_descriptor(&mut objects, &mut table, project);
        let projected = control.dispatch_device_layout_for_test(
            BootGenerationId::new(7).unwrap(),
            &mut lifecycle,
            mm_start,
            &table,
            &objects,
            &fault,
            invoke_request(control_handle, project_descriptor, project.operation()),
            Deadline::new(50, 3),
        );
        assert_eq!(projected.words, [KernelStatus::Success as u64, 0, 0, 0]);

        let over_budget_reservation = VirtualLayoutReservationId::new(1, 1).unwrap();
        let over_budget = MemoryControlDeviceLayoutRequest::Project {
            address_space,
            reservation: over_budget_reservation,
            gva: 0x6000_0000,
            length: 9 * MEMORY_CONTROL_PAGE_BYTES,
            writable: false,
        };
        let over_budget_descriptor = issue_descriptor(&mut objects, &mut table, over_budget);
        assert_eq!(
            control
                .dispatch_device_layout_for_test(
                    BootGenerationId::new(7).unwrap(),
                    &mut lifecycle,
                    mm_start,
                    &table,
                    &objects,
                    &fault,
                    invoke_request(
                        control_handle,
                        over_budget_descriptor,
                        over_budget.operation()
                    ),
                    Deadline::new(50, 3),
                )
                .words[0],
            KernelStatus::OperationDenied as u64
        );
        assert_eq!(
            lifecycle
                .observe_device_layout_reservation(target.address_space, over_budget_reservation,),
            Err(KernelStatus::StalePermit)
        );
        let observed = control.dispatch_device_layout_for_test(
            BootGenerationId::new(7).unwrap(),
            &mut lifecycle,
            mm_start,
            &table,
            &objects,
            &fault,
            invoke_request(control_handle, observe_descriptor, observe.operation()),
            Deadline::new(50, 3),
        );
        assert_eq!(observed.words[0], KernelStatus::Success as u64);
        assert_eq!(
            MemoryControlDeviceLayoutObservation::from_result_words([
                observed.words[1],
                observed.words[2],
                observed.words[3],
            ])
            .unwrap()
            .phase,
            MemoryControlDeviceLayoutPhase::DeviceReserved
        );

        let cancel = MemoryControlDeviceLayoutRequest::Cancel {
            address_space,
            reservation,
        };
        let cancel_descriptor = issue_descriptor(&mut objects, &mut table, cancel);
        assert_eq!(
            control
                .dispatch_device_layout_for_test(
                    BootGenerationId::new(7).unwrap(),
                    &mut lifecycle,
                    mm_start,
                    &table,
                    &objects,
                    &fault,
                    invoke_request(control_handle, cancel_descriptor, cancel.operation()),
                    Deadline::new(50, 3),
                )
                .words,
            [KernelStatus::Success as u64, 0, 0, 0]
        );
        let released = control.dispatch_device_layout_for_test(
            BootGenerationId::new(7).unwrap(),
            &mut lifecycle,
            mm_start,
            &table,
            &objects,
            &fault,
            invoke_request(control_handle, observe_descriptor, observe.operation()),
            Deadline::new(50, 3),
        );
        assert_eq!(
            MemoryControlDeviceLayoutObservation::from_result_words([
                released.words[1],
                released.words[2],
                released.words[3],
            ])
            .unwrap()
            .phase,
            MemoryControlDeviceLayoutPhase::Released
        );

        let acknowledge = MemoryControlDeviceLayoutRequest::AcknowledgeRelease {
            address_space,
            reservation,
        };
        let acknowledge_descriptor = issue_descriptor(&mut objects, &mut table, acknowledge);
        assert_eq!(
            control
                .dispatch_device_layout_for_test(
                    BootGenerationId::new(7).unwrap(),
                    &mut lifecycle,
                    mm_start,
                    &table,
                    &objects,
                    &fault,
                    invoke_request(
                        control_handle,
                        acknowledge_descriptor,
                        acknowledge.operation(),
                    ),
                    Deadline::new(50, 3),
                )
                .words,
            [KernelStatus::Success as u64, 0, 0, 0]
        );
        let replay = control.dispatch_device_layout_for_test(
            BootGenerationId::new(7).unwrap(),
            &mut lifecycle,
            mm_start,
            &table,
            &objects,
            &fault,
            invoke_request(
                control_handle,
                acknowledge_descriptor,
                acknowledge.operation(),
            ),
            Deadline::new(50, 3),
        );
        assert_eq!(replay.words, [KernelStatus::Success as u64, 0, 0, 0]);
    }

    #[test]
    fn generic_layout_dispatcher_cannot_bypass_the_dma_composite() {
        let mut lifecycle = Life::new(NoopPublication::new());
        let mut objects = Objects::new();
        let target = start_live_target(&mut lifecycle, &mut objects);
        let fault = crate::lifecycle::testutil::fault_for_live_layouts(&lifecycle);
        let (mut control, object, _) = prepared_authority();
        let mm_start = start_fact(17);
        let activation = control
            .preflight_activate(object, mm_start, REGISTRY)
            .unwrap();
        control.commit_activate(activation);

        let mut table = HandleTable::<8>::new();
        let control_handle = table
            .issue(
                object,
                grant(
                    Rights::from_bits(MEMORY_CONTROL_KNOWN_RIGHTS),
                    8,
                    control.current_revocation(object).unwrap(),
                ),
            )
            .unwrap();
        let request = MemoryControlPublishPinnedDmaWindowRequest::new(
            MemoryControlAddressSpaceIdentity::new(
                target.address_space.slot,
                target.address_space.generation,
            )
            .unwrap(),
            MemoryControlProcessIdentity::new(target.process.slot, target.process.generation)
                .unwrap(),
            19,
            DmaWindowProfileKey::new(23).unwrap(),
        )
        .unwrap();
        let words = request.to_words();
        let descriptor = issue_descriptor_words(&mut objects, &mut table, &words);
        let result = control.dispatch_device_layout_for_test(
            BootGenerationId::new(7).unwrap(),
            &mut lifecycle,
            mm_start,
            &table,
            &objects,
            &fault,
            invoke_request(
                control_handle,
                descriptor,
                MEMORY_CONTROL_OPERATION_PUBLISH_PINNED_DMA_WINDOW,
            ),
            Deadline::new(50, 3),
        );
        assert_eq!(
            result.words,
            [KernelStatus::UnsupportedOperation as u64, 0, 0, 0]
        );

        let mut malformed = words;
        malformed[3] = 0;
        let malformed_descriptor = issue_descriptor_words(&mut objects, &mut table, &malformed);
        let malformed_result = control.dispatch_device_layout_for_test(
            BootGenerationId::new(7).unwrap(),
            &mut lifecycle,
            mm_start,
            &table,
            &objects,
            &fault,
            invoke_request(
                control_handle,
                malformed_descriptor,
                MEMORY_CONTROL_OPERATION_PUBLISH_PINNED_DMA_WINDOW,
            ),
            Deadline::new(50, 3),
        );
        assert_eq!(
            malformed_result.words,
            [KernelStatus::InvalidDescriptor as u64, 0, 0, 0]
        );

        let bulk = MemoryControlPublishBulkBufferWindowRequest::new(
            MemoryControlAddressSpaceIdentity::new(
                target.address_space.slot,
                target.address_space.generation,
            )
            .unwrap(),
            MemoryControlProcessIdentity::new(target.process.slot, target.process.generation)
                .unwrap(),
            29,
            shared::kernel_abi::BulkBufferProfileKey::new(31).unwrap(),
            VirtualLayoutReservationId::new(37, 41).unwrap(),
            0x6000_0000,
        )
        .unwrap();
        let bulk_words = bulk.to_words();
        let bulk_descriptor = issue_descriptor_words(&mut objects, &mut table, &bulk_words);
        let bulk_result = control.dispatch_device_layout_for_test(
            BootGenerationId::new(7).unwrap(),
            &mut lifecycle,
            mm_start,
            &table,
            &objects,
            &fault,
            invoke_request(
                control_handle,
                bulk_descriptor,
                MEMORY_CONTROL_OPERATION_PUBLISH_BULK_BUFFER_WINDOW,
            ),
            Deadline::new(50, 3),
        );
        assert_eq!(
            bulk_result.words,
            [KernelStatus::UnsupportedOperation as u64, 0, 0, 0]
        );

        let mut malformed_bulk = bulk_words;
        malformed_bulk[4] = 0;
        let malformed_bulk_descriptor =
            issue_descriptor_words(&mut objects, &mut table, &malformed_bulk);
        let malformed_bulk_result = control.dispatch_device_layout_for_test(
            BootGenerationId::new(7).unwrap(),
            &mut lifecycle,
            mm_start,
            &table,
            &objects,
            &fault,
            invoke_request(
                control_handle,
                malformed_bulk_descriptor,
                MEMORY_CONTROL_OPERATION_PUBLISH_BULK_BUFFER_WINDOW,
            ),
            Deadline::new(50, 3),
        );
        assert_eq!(
            malformed_bulk_result.words,
            [KernelStatus::InvalidDescriptor as u64, 0, 0, 0]
        );
    }

    #[test]
    fn dispatch_rejects_inactive_or_wrong_generation_before_descriptor_resolution() {
        let mut lifecycle = Life::new(NoopPublication::new());
        let mut objects = Objects::new();
        start_live_target(&mut lifecycle, &mut objects);
        let fault = crate::lifecycle::testutil::fault_for_live_layouts(&lifecycle);
        let (mut control, object, _) = prepared_authority();
        let mm_start = start_fact(17);
        let mut table = HandleTable::<4>::new();
        let control_handle = table
            .issue(
                object,
                grant(
                    Rights::from_bits(MEMORY_CONTROL_KNOWN_RIGHTS),
                    8,
                    control.current_revocation(object).unwrap(),
                ),
            )
            .unwrap();
        let absent_descriptor = RawHandle::new(3, 1, HandleType::Buffer).unwrap();
        let request = invoke_request(
            control_handle,
            absent_descriptor,
            MEMORY_CONTROL_OPERATION_OBSERVE_DEVICE_LAYOUT,
        );
        assert_eq!(
            control
                .dispatch_device_layout_for_test(
                    BootGenerationId::new(7).unwrap(),
                    &mut lifecycle,
                    mm_start,
                    &table,
                    &objects,
                    &fault,
                    request,
                    Deadline::new(50, 3),
                )
                .words[0],
            KernelStatus::WrongState as u64
        );

        let activation = control
            .preflight_activate(object, mm_start, REGISTRY)
            .unwrap();
        control.commit_activate(activation);
        assert_eq!(
            control
                .dispatch_device_layout_for_test(
                    BootGenerationId::new(8).unwrap(),
                    &mut lifecycle,
                    mm_start,
                    &table,
                    &objects,
                    &fault,
                    request,
                    Deadline::new(50, 3),
                )
                .words[0],
            KernelStatus::StalePermit as u64
        );

        let mut expired = request;
        expired.deadline = AbsoluteDeadline::new(49, 3);
        assert_eq!(
            control
                .dispatch_device_layout_for_test(
                    BootGenerationId::new(7).unwrap(),
                    &mut lifecycle,
                    mm_start,
                    &table,
                    &objects,
                    &fault,
                    expired,
                    Deadline::new(50, 3),
                )
                .words[0],
            KernelStatus::DeadlineExceeded as u64
        );

        expired.deadline = AbsoluteDeadline::new(50, 3);
        assert_eq!(
            control
                .dispatch_device_layout_for_test(
                    BootGenerationId::new(7).unwrap(),
                    &mut lifecycle,
                    mm_start,
                    &table,
                    &objects,
                    &fault,
                    expired,
                    Deadline::new(50, 3),
                )
                .words[0],
            KernelStatus::DeadlineExceeded as u64
        );

        let mut observe_only = HandleTable::<2>::new();
        let observe_handle = observe_only
            .issue(
                object,
                grant(
                    Rights::from_bits(MEMORY_CONTROL_RIGHT_OBSERVE_DEVICE_LAYOUT),
                    1,
                    control.current_revocation(object).unwrap(),
                ),
            )
            .unwrap();
        let unauthorized_project = invoke_request(
            observe_handle,
            absent_descriptor,
            MEMORY_CONTROL_OPERATION_PROJECT_DEVICE_LAYOUT,
        );
        assert_eq!(
            control
                .dispatch_device_layout_for_test(
                    BootGenerationId::new(7).unwrap(),
                    &mut lifecycle,
                    mm_start,
                    &observe_only,
                    &objects,
                    &fault,
                    unauthorized_project,
                    Deadline::new(50, 3),
                )
                .words[0],
            KernelStatus::OperationDenied as u64
        );
    }

    #[test]
    fn active_release_closes_new_operations_before_later_teardown() {
        let (mut authority, object, _) = prepared_authority();
        let start = start_fact(17);
        let plan = authority
            .preflight_activate(object, start, REGISTRY)
            .unwrap();
        authority.commit_activate(plan);
        let revoke = authority.preflight_revoke(object, start).unwrap();
        authority.commit_begin_revocation(revoke);
        assert_eq!(authority.phase(), MemoryControlPhase::Revoking);
        assert_eq!(
            authority.active_fact(object, start),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(
            authority.current_revocation(object),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn ready_mm_d90_revocation_prepares_without_effect_and_exactly_replays() {
        let (mut authority, object, _) = prepared_authority();
        let start = start_fact(17);
        let activation = authority
            .preflight_activate(object, start, REGISTRY)
            .unwrap();
        let active = authority.commit_activate(activation);

        let revoke = authority
            .prepare_d90_revocation(active, false)
            .unwrap()
            .expect("fresh Active MemoryControl must produce one revocation plan");
        assert_eq!(authority.phase(), MemoryControlPhase::Active);
        assert_eq!(authority.active_fact(object, start), Ok(active));

        authority.commit_begin_revocation(revoke);
        assert_eq!(authority.phase(), MemoryControlPhase::Revoking);
        assert!(authority
            .prepare_d90_revocation(active, true)
            .unwrap()
            .is_none());
        assert_eq!(authority.phase(), MemoryControlPhase::Revoking);
    }

    #[test]
    fn ready_mm_d90_revocation_rejects_wrong_fact_and_phase() {
        let (prepared, _, _) = prepared_authority();
        let (mut active_authority, object, _) = prepared_authority();
        let start = start_fact(17);
        let activation = active_authority
            .preflight_activate(object, start, REGISTRY)
            .unwrap();
        let active = active_authority.commit_activate(activation);

        assert!(matches!(
            prepared.prepare_d90_revocation(active, false),
            Err(KernelStatus::WrongState)
        ));
        assert!(matches!(
            active_authority.prepare_d90_revocation(active, true),
            Err(KernelStatus::WrongState)
        ));

        let mut wrong_epoch = active;
        wrong_epoch.control_epoch += 1;
        assert!(matches!(
            active_authority.prepare_d90_revocation(wrong_epoch, false),
            Err(KernelStatus::StalePermit)
        ));
        let mut wrong_profile = active;
        wrong_profile.dma_profile_digest[0] ^= 1;
        assert!(matches!(
            active_authority.prepare_d90_revocation(wrong_profile, false),
            Err(KernelStatus::StalePermit)
        ));
        assert_eq!(active_authority.phase(), MemoryControlPhase::Active);

        let revoke = active_authority
            .prepare_d90_revocation(active, false)
            .unwrap()
            .unwrap();
        active_authority.commit_begin_revocation(revoke);
        assert!(matches!(
            active_authority.prepare_d90_revocation(active, false),
            Err(KernelStatus::AlreadyCompleted)
        ));
        assert!(matches!(
            active_authority.prepare_d90_revocation(wrong_profile, true),
            Err(KernelStatus::StalePermit)
        ));
    }

    #[test]
    fn preactivation_abort_advances_object_generation_and_boot_highwater() {
        let (mut authority, object, _) = prepared_authority();
        authority.release(object);
        assert_eq!(authority.phase(), MemoryControlPhase::Vacant);
        let (generation, role, process, lifecycle_epoch, address_space) = boot_identity();
        assert_eq!(
            authority.mint(
                generation,
                ROOT_INDEX,
                role,
                process,
                lifecycle_epoch,
                address_space,
                REGISTRY,
                0,
                0,
            ),
            Err(KernelStatus::StalePermit)
        );
        let next = authority
            .mint(
                BootGenerationId::new(8).unwrap(),
                ROOT_INDEX,
                role,
                process,
                lifecycle_epoch,
                address_space,
                REGISTRY,
                0,
                0,
            )
            .unwrap();
        assert_eq!(next.generation, object.generation + 1);
    }

    #[test]
    fn final_observation_release_requires_revoking_exact_termination_and_attachment() {
        let (mut authority, object, _) = prepared_authority();
        let start = start_fact(17);
        let activation = authority
            .preflight_activate(object, start, REGISTRY)
            .unwrap();
        let active = authority.commit_activate(activation);
        assert_eq!(
            authority.preflight_final_observation_release(
                object,
                &TerminationFact {
                    process: start.process,
                    exit: ExitOperationId::new(90).unwrap(),
                    cause: TerminationCause::Fault,
                    actor: TerminationActor::Kernel,
                    status: 0,
                    lifecycle_epoch: start.lifecycle_epoch,
                    address_space: Some(start.address_space),
                    context: Some(start.context),
                    attachment_count: 1,
                    attachments: [Some(object); MAX_HANDLES_PER_PROCESS],
                }
            ),
            Err(KernelStatus::WrongState)
        );
        let revoke = authority
            .prepare_d90_revocation(active, false)
            .unwrap()
            .unwrap();
        authority.commit_begin_revocation(revoke);

        let mut termination = TerminationFact {
            process: start.process,
            exit: ExitOperationId::new(91).unwrap(),
            cause: TerminationCause::Fault,
            actor: TerminationActor::Kernel,
            status: 0,
            lifecycle_epoch: start.lifecycle_epoch,
            address_space: Some(start.address_space),
            context: Some(start.context),
            attachment_count: 1,
            attachments: [None; MAX_HANDLES_PER_PROCESS],
        };
        termination.attachments[0] = Some(object);
        assert_eq!(
            authority.preflight_final_observation_release(object, &termination),
            Ok(())
        );
        assert!(authority
            .prepare_d90_revocation(active, true)
            .unwrap()
            .is_none());
        assert_eq!(
            authority.current_revocation(object),
            Err(KernelStatus::StaleHandle)
        );

        termination.cause = TerminationCause::StartFailed;
        assert_eq!(
            authority.preflight_final_observation_release(object, &termination),
            Err(KernelStatus::StalePermit)
        );
        termination.cause = TerminationCause::Fault;
        termination.attachments[0] = None;
        assert_eq!(
            authority.preflight_final_observation_release(object, &termination),
            Err(KernelStatus::StalePermit)
        );
        termination.attachments[0] = Some(object);
        termination.attachments[1] = Some(object);
        termination.attachment_count = 2;
        assert_eq!(
            authority.preflight_final_observation_release(object, &termination),
            Err(KernelStatus::StalePermit)
        );
        termination.attachments[1] = None;
        termination.attachment_count = 1;
        termination.process = ObjectRef::new(
            HandleType::Process,
            start.process.slot,
            start.process.generation + 1,
        )
        .unwrap();
        assert_eq!(
            authority.preflight_final_observation_release(object, &termination),
            Err(KernelStatus::StalePermit)
        );
        termination.process = start.process;
        termination.lifecycle_epoch = LifecycleEpoch::new(start.lifecycle_epoch.raw() + 1).unwrap();
        assert_eq!(
            authority.preflight_final_observation_release(object, &termination),
            Err(KernelStatus::StalePermit)
        );
        termination.lifecycle_epoch = start.lifecycle_epoch;
        termination.address_space = Some(
            AddressSpaceId::new(start.address_space.slot, start.address_space.generation + 1)
                .unwrap(),
        );
        assert_eq!(
            authority.preflight_final_observation_release(object, &termination),
            Err(KernelStatus::StalePermit)
        );
        termination.address_space = Some(start.address_space);
        termination.context = None;
        assert_eq!(
            authority.preflight_final_observation_release(object, &termination),
            Err(KernelStatus::StalePermit)
        );

        let vacant = MemoryControlAuthority::new();
        assert_eq!(
            vacant.preflight_final_observation_release(object, &termination),
            Err(KernelStatus::WrongState)
        );
        let mut retired = MemoryControlAuthority::new();
        retired.slot = MemoryControlSlot::Retired;
        assert_eq!(
            retired.preflight_final_observation_release(object, &termination),
            Err(KernelStatus::WrongState)
        );
        termination.context = Some(start.context);
        assert_eq!(
            authority.preflight_final_observation_release(
                ObjectRef::new(
                    HandleType::MemoryControl,
                    MEMORY_CONTROL_SLOT,
                    object.generation + 1
                )
                .unwrap(),
                &termination,
            ),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn d127_retire_requires_revoking_identity_and_clears_profiles() {
        let (prepared, object, snapshot) = prepared_authority();
        let start = start_fact(17);
        let termination = TerminationFact {
            process: start.process,
            exit: ExitOperationId::new(91).unwrap(),
            cause: TerminationCause::Fault,
            actor: TerminationActor::Kernel,
            status: 0,
            lifecycle_epoch: start.lifecycle_epoch,
            address_space: Some(start.address_space),
            context: Some(start.context),
            attachment_count: 1,
            attachments: [Some(object); MAX_HANDLES_PER_PROCESS],
        };
        assert_eq!(
            prepared.preflight_retire(
                ActiveMemoryControlFact {
                    object,
                    generation: boot_identity().0,
                    root_index: ROOT_INDEX,
                    mm_role: boot_identity().1,
                    start,
                    initial_handle_table: snapshot,
                    registry_digest: REGISTRY,
                    control_epoch: u64::from(object.generation),
                    dma_profile_digest: [0; 32],
                    bulk_profile_digest: [0; 32],
                },
                &termination,
            ),
            Err(KernelStatus::WrongState)
        );
        let (mut vacant, vacant_object, _) = prepared_authority();
        vacant.release(vacant_object);
        assert_eq!(
            vacant.preflight_retire(
                ActiveMemoryControlFact {
                    object: vacant_object,
                    generation: boot_identity().0,
                    root_index: ROOT_INDEX,
                    mm_role: boot_identity().1,
                    start,
                    initial_handle_table: snapshot,
                    registry_digest: REGISTRY,
                    control_epoch: u64::from(vacant_object.generation),
                    dma_profile_digest: [0; 32],
                    bulk_profile_digest: [0; 32],
                },
                &termination,
            ),
            Err(KernelStatus::StaleHandle)
        );

        // Exercise actual nonempty policy journals, so clearing them is observable.
        let (generation, role, process, epoch, address_space) = boot_identity();
        let mut authority = MemoryControlAuthority::new();
        let object = authority
            .mint(
                generation,
                ROOT_INDEX,
                role,
                process,
                epoch,
                address_space,
                REGISTRY,
                1,
                1,
            )
            .unwrap();
        authority
            .stage_dma_profile(object, dma_profile_binding(2, 17, 3))
            .unwrap();
        authority
            .stage_bulk_profile(object, bulk_profile_binding(2, 17, 3))
            .unwrap();
        authority.commit_initial_table_binding(object, snapshot);
        let active = authority.commit_activate(
            authority
                .preflight_activate(object, start, REGISTRY)
                .unwrap(),
        );
        assert_eq!(
            authority.preflight_retire(active, &termination),
            Err(KernelStatus::WrongState)
        );
        let revoke = authority
            .prepare_d90_revocation(active, false)
            .unwrap()
            .unwrap();
        authority.commit_begin_revocation(revoke);
        if let MemoryControlSlot::Revoking {
            ref mut binding, ..
        } = authority.slot
        {
            binding.dma_profile_count += 1;
        } else {
            panic!("revocation must retain the binding");
        }
        assert_eq!(
            authority.preflight_retire(active, &termination),
            Err(KernelStatus::StalePermit)
        );
        if let MemoryControlSlot::Revoking {
            ref mut binding, ..
        } = authority.slot
        {
            binding.dma_profile_count -= 1;
        } else {
            panic!("revocation must retain the binding");
        }
        let original_profile = authority.dma_profiles[0].take().unwrap();
        assert!(authority.preflight_retire(active, &termination).is_err());
        assert_eq!(authority.phase(), MemoryControlPhase::Revoking);
        authority.dma_profiles[0] = Some(original_profile);
        assert!(authority.bulk_profiles[0].is_some());
        let mut wrong_epoch = active;
        wrong_epoch.control_epoch += 1;
        assert_eq!(
            authority.preflight_retire(wrong_epoch, &termination),
            Err(KernelStatus::StalePermit)
        );
        let mut wrong_profile = active;
        wrong_profile.dma_profile_digest[0] ^= 1;
        assert_eq!(
            authority.preflight_retire(wrong_profile, &termination),
            Err(KernelStatus::StalePermit)
        );
        let mut wrong_termination = termination;
        wrong_termination.process = ObjectRef::new(
            HandleType::Process,
            start.process.slot,
            start.process.generation + 1,
        )
        .unwrap();
        assert_eq!(
            authority.preflight_retire(active, &wrong_termination),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(authority.phase(), MemoryControlPhase::Revoking);
        authority.release(object);
        assert_eq!(authority.phase(), MemoryControlPhase::Revoking);
        assert_eq!(authority.preflight_retire(active, &termination), Ok(()));
        authority.commit_retire(active, &termination);
        assert_eq!(authority.phase(), MemoryControlPhase::Retired);
        assert!(authority.dma_profiles.iter().all(Option::is_none));
        assert!(authority.bulk_profiles.iter().all(Option::is_none));
        assert_eq!(authority.dma_profile_count, 0);
        assert_eq!(authority.bulk_profile_count, 0);
        assert_eq!(
            authority.preflight_retire(active, &termination),
            Err(KernelStatus::StaleHandle)
        );
        assert!(authority
            .mint(
                boot_identity().0,
                ROOT_INDEX,
                boot_identity().1,
                start.process,
                start.lifecycle_epoch,
                start.address_space,
                REGISTRY,
                0,
                0,
            )
            .is_err());
    }
}
