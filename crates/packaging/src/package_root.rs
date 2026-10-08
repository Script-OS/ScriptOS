//! Offline Package artifact construction using the original boot objects and machine inputs.
//! The complete machine generation supplies runtime admission; this producer publishes none.

use shared::{
    boot_bundle::{boot_object_digest, BootObjectKind},
    boot_policy::{
        M1RawStoreCaller, M1RawStoreRootBuildProfile, MachineBootRootProfile,
        MachineBulkBufferWindowProfile, MachineInitialHandlePolicy,
    },
    boot_root::{
        BootExecutionContextPlan, InitialHandlePlanView, RootImageMappingKind, RootImagePlanView,
        ROOT_LOADER_POLICY_REVISION, ROOT_PAGE_BYTES, ROOT_STARTUP_ABI_REVISION,
    },
    bootstrap_catalog::CatalogBinding,
    build_provenance::{
        BuildProvenanceView, TrustedProvenanceKey, BUILD_PROVENANCE_BYTES,
        MAX_TRUSTED_PROVENANCE_KEYS,
    },
    kernel_abi::{ExecutionClass, TrapAbiClass, KERNEL_ABI_REVISION},
    memory_security::MemorySecurityClass,
    startup_abi::{EntryContractId, StartupEnvironment},
    system_boot::{
        m1_package_ready_contract_digest, package_ready_contract_digest, C3_AUDIT_ROOT_INDEX,
        PACKAGE_ENTRY_CONTRACT_ID, PACKAGE_GRANT_POLICY_REVISION, PACKAGE_INITIAL_HANDLE_COUNT,
        PACKAGE_RAW_READ_OPERATIONS, PACKAGE_ROOT_INDEX, PACKAGE_START_AFTER_MASK,
        QEMU_VIRT_M1_ROOT_ROLE_IDS,
    },
};

use crate::{
    boot_root::{
        encode_execution_context, encode_initial_handle_plan,
        encode_package_boot_provisioning_startup_data, BootRootEncodeError,
    },
    qemu_virt_m1_c3 as machine,
    root_elf::{
        build_package_root_elf_artifact, check_m1_raw_store_elf_build_profile,
        PackageRootElfBuildPolicy, RootElfBuildError,
    },
    system_root_package::{
        build_provenance_attestation, system_root_package_revision_digest,
        SystemRootBuildProvenance, SystemRootPackageBuildError,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackageRootBuildPolicy {
    pub root_image_bytes_object: u32,
    pub stack_bytes: u64,
    pub system_workspace_id: u64,
    pub workspace_generation: u32,
    pub identity_policy_revision: u32,
    pub charge_policy_revision: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageRootArtifact {
    package_revision_digest: [u8; 32],
    ready_contract_digest: [u8; 32],
    start_after_mask: u16,
    m1_build_profile: Option<M1RawStoreRootBuildProfile>,
    plan: Vec<u8>,
    image: Vec<u8>,
    execution_context: Vec<u8>,
    initial_handle_plan: Vec<u8>,
    build_provenance_attestation: [u8; BUILD_PROVENANCE_BYTES],
    machine_handles: [MachineInitialHandlePolicy; PACKAGE_INITIAL_HANDLE_COUNT],
    raw_bulk_profile: MachineBulkBufferWindowProfile,
    raw_mapping_index: u32,
    catalog_binding: CatalogBinding,
    provenance_trust_epoch: u64,
    provenance_trust_roster: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackageRootBuildError {
    InvalidPolicy,
    InvalidPlan,
    InvalidMapping,
    InvalidHandlePlan,
    InvalidProvenance,
    InvalidMachineProfile,
    Root(RootElfBuildError),
    Encode(BootRootEncodeError),
    Package(SystemRootPackageBuildError),
}

impl From<RootElfBuildError> for PackageRootBuildError {
    fn from(value: RootElfBuildError) -> Self {
        Self::Root(value)
    }
}
impl From<BootRootEncodeError> for PackageRootBuildError {
    fn from(value: BootRootEncodeError) -> Self {
        Self::Encode(value)
    }
}
impl From<SystemRootPackageBuildError> for PackageRootBuildError {
    fn from(value: SystemRootPackageBuildError) -> Self {
        Self::Package(value)
    }
}

/// Build one independently reviewable root. Role, grants, Ready, publication and bulk policy
/// come from the machine contract; only artifact placement and workspace metadata are supplied.
pub fn build_package_root_artifact(
    elf: &[u8],
    policy: PackageRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
    catalog: CatalogBinding,
    provenance_keys: &[TrustedProvenanceKey],
) -> Result<PackageRootArtifact, PackageRootBuildError> {
    build_package_root_objects(elf, policy, provenance, catalog, provenance_keys, None)
}

/// Build the SYSTEM Package seed at local index 7 using its provider's checked pre-ELF input.
/// Complete machine admission, final topology reconciliation and runtime grants remain joint.
pub fn build_m1_package_root_artifact(
    elf: &[u8],
    policy: PackageRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
    catalog: CatalogBinding,
    provenance_keys: &[TrustedProvenanceKey],
    profile: M1RawStoreRootBuildProfile,
) -> Result<PackageRootArtifact, PackageRootBuildError> {
    if policy.root_image_bytes_object != PACKAGE_ROOT_INDEX as u32 * 4 + 3
        || profile
            .boot_binding(M1RawStoreCaller::SystemPackage)
            .unwrap()
            .operation_mask
            != shared::raw_store_service::raw_store_boot_operation_mask(
                &PACKAGE_RAW_READ_OPERATIONS,
            )
            .unwrap()
    {
        return Err(PackageRootBuildError::InvalidPolicy);
    }
    build_package_root_objects(
        elf,
        policy,
        provenance,
        catalog,
        provenance_keys,
        Some(profile),
    )
}

fn build_package_root_objects(
    elf: &[u8],
    policy: PackageRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
    catalog: CatalogBinding,
    provenance_keys: &[TrustedProvenanceKey],
    m1_profile: Option<M1RawStoreRootBuildProfile>,
) -> Result<PackageRootArtifact, PackageRootBuildError> {
    if policy.stack_bytes < ROOT_PAGE_BYTES
        || policy.stack_bytes % ROOT_PAGE_BYTES != 0
        || policy.system_workspace_id == 0
        || policy.workspace_generation == 0
        || policy.identity_policy_revision == 0
        || policy.charge_policy_revision == 0
    {
        return Err(PackageRootBuildError::InvalidPolicy);
    }
    check_m1_raw_store_elf_build_profile(elf, m1_profile)?;
    let (root_role_id, ready_contract_digest, start_after_mask) = match m1_profile {
        Some(profile) => (
            profile
                .boot_binding(M1RawStoreCaller::SystemPackage)
                .unwrap()
                .root_role_id,
            m1_package_ready_contract_digest(profile),
            PACKAGE_START_AFTER_MASK | (1 << C3_AUDIT_ROOT_INDEX),
        ),
        None => (
            QEMU_VIRT_M1_ROOT_ROLE_IDS[PACKAGE_ROOT_INDEX],
            package_ready_contract_digest(),
            PACKAGE_START_AFTER_MASK,
        ),
    };
    let provenance_trust_roster = provenance_trust_roster_bytes(provenance_keys)?;
    let startup_data = encode_package_boot_provisioning_startup_data(
        PACKAGE_ENTRY_CONTRACT_ID,
        catalog,
        &provenance_trust_preimage(provenance.trust_policy_epoch, &provenance_trust_roster)?,
    )?;
    let package_revision_digest =
        system_root_package_revision_digest(elf, PACKAGE_ENTRY_CONTRACT_ID, ready_contract_digest)?;
    let root = build_package_root_elf_artifact(
        elf,
        PackageRootElfBuildPolicy {
            root_image_bytes_object: policy.root_image_bytes_object,
            stack_bytes: policy.stack_bytes,
            package_revision_digest,
            entry_contract: PACKAGE_ENTRY_CONTRACT_ID,
        },
        &startup_data,
    )?;
    let raw_mapping_index = root
        .package_raw_mapping_index
        .ok_or(PackageRootBuildError::InvalidMapping)?;
    let raw_bulk_profile = machine::package_raw_bulk_profile(raw_mapping_index)
        .ok_or(PackageRootBuildError::InvalidMachineProfile)?;
    let initial_handle_plan = encode_initial_handle_plan(
        PACKAGE_GRANT_POLICY_REVISION,
        &machine::PACKAGE_INITIAL_HANDLE_INTENTS,
    )?;
    let machine_handles = machine::package_initial_handle_policies(boot_object_digest(
        BootObjectKind::InitialHandlePlan,
        &initial_handle_plan,
    ))
    .ok_or(PackageRootBuildError::InvalidMachineProfile)?;
    let execution_context = encode_execution_context(BootExecutionContextPlan {
        root_role_id,
        system_workspace_id: policy.system_workspace_id,
        workspace_generation: policy.workspace_generation,
        identity_policy_revision: policy.identity_policy_revision,
        charge_policy_revision: policy.charge_policy_revision,
        package_revision_digest,
    })?;
    let artifact = PackageRootArtifact {
        package_revision_digest,
        ready_contract_digest,
        start_after_mask,
        m1_build_profile: m1_profile,
        plan: root.plan,
        image: root.image,
        execution_context,
        initial_handle_plan,
        machine_handles,
        raw_bulk_profile,
        raw_mapping_index,
        catalog_binding: catalog,
        provenance_trust_epoch: provenance.trust_policy_epoch,
        provenance_trust_roster,
        build_provenance_attestation: build_provenance_attestation(
            package_revision_digest,
            provenance,
        )?,
    };
    match m1_profile {
        Some(profile) => {
            artifact.m1_machine_boot_root_profile(profile)?;
        }
        None => {
            artifact.machine_boot_root_profile()?;
        }
    }
    Ok(artifact)
}

impl PackageRootArtifact {
    pub fn package_revision_digest(&self) -> [u8; 32] {
        self.package_revision_digest
    }
    pub fn plan(&self) -> &[u8] {
        &self.plan
    }
    pub fn image(&self) -> &[u8] {
        &self.image
    }
    pub fn execution_context(&self) -> &[u8] {
        &self.execution_context
    }
    pub fn initial_handle_plan(&self) -> &[u8] {
        &self.initial_handle_plan
    }
    pub fn build_provenance_attestation(&self) -> &[u8; BUILD_PROVENANCE_BYTES] {
        &self.build_provenance_attestation
    }
    pub fn entry_contract(&self) -> EntryContractId {
        PACKAGE_ENTRY_CONTRACT_ID
    }
    pub fn ready_contract_digest(&self) -> [u8; 32] {
        self.ready_contract_digest
    }
    pub fn start_after_mask(&self) -> u16 {
        self.start_after_mask
    }
    pub fn raw_mapping_index(&self) -> u32 {
        self.raw_mapping_index
    }
    pub fn raw_bulk_profile(&self) -> MachineBulkBufferWindowProfile {
        self.raw_bulk_profile
    }
    pub fn catalog_binding(&self) -> CatalogBinding {
        self.catalog_binding
    }

    /// Recheck the original objects and borrow their facts. This does not authenticate a runtime
    /// generation; the bundle assembler still verifies provenance against its trusted roster.
    pub fn machine_boot_root_profile(
        &self,
    ) -> Result<MachineBootRootProfile<'_>, PackageRootBuildError> {
        if self.m1_build_profile.is_some() {
            return Err(PackageRootBuildError::InvalidMachineProfile);
        }
        self.machine_boot_root_profile_for(
            QEMU_VIRT_M1_ROOT_ROLE_IDS[PACKAGE_ROOT_INDEX],
            package_ready_contract_digest(),
            PACKAGE_START_AFTER_MASK,
            None,
        )
    }

    /// Recheck the complete local seed contract against the same checked build input.
    pub fn m1_machine_boot_root_profile(
        &self,
        profile: M1RawStoreRootBuildProfile,
    ) -> Result<MachineBootRootProfile<'_>, PackageRootBuildError> {
        if self.m1_build_profile != Some(profile) {
            return Err(PackageRootBuildError::InvalidMachineProfile);
        }
        let binding = profile
            .boot_binding(M1RawStoreCaller::SystemPackage)
            .unwrap();
        if binding.operation_mask
            != shared::raw_store_service::raw_store_boot_operation_mask(
                &PACKAGE_RAW_READ_OPERATIONS,
            )
            .unwrap()
        {
            return Err(PackageRootBuildError::InvalidMachineProfile);
        }
        self.machine_boot_root_profile_for(
            binding.root_role_id,
            m1_package_ready_contract_digest(profile),
            PACKAGE_START_AFTER_MASK | (1 << C3_AUDIT_ROOT_INDEX),
            Some(PACKAGE_ROOT_INDEX as u32 * 4 + 3),
        )
    }

    fn machine_boot_root_profile_for(
        &self,
        root_role_id: u64,
        ready_contract_digest: [u8; 32],
        start_after_mask: u16,
        image_object: Option<u32>,
    ) -> Result<MachineBootRootProfile<'_>, PackageRootBuildError> {
        let plan =
            RootImagePlanView::parse(&self.plan).map_err(|_| PackageRootBuildError::InvalidPlan)?;
        let context = BootExecutionContextPlan::parse(&self.execution_context)
            .map_err(|_| PackageRootBuildError::InvalidPlan)?;
        let handles = InitialHandlePlanView::parse(&self.initial_handle_plan)
            .map_err(|_| PackageRootBuildError::InvalidHandlePlan)?;
        let provenance = BuildProvenanceView::parse(&self.build_provenance_attestation)
            .map_err(|_| PackageRootBuildError::InvalidProvenance)?;
        let startup = plan
            .validate_image_bytes(
                image_object.unwrap_or(plan.header().root_image_bytes_object),
                &self.image,
            )
            .map_err(|_| PackageRootBuildError::InvalidPlan)?;
        if startup.header().entry_contract != PACKAGE_ENTRY_CONTRACT_ID
            || startup.header().argv_count != 0
            || startup.header().environment != StartupEnvironment::NoEnvironment
        {
            return Err(PackageRootBuildError::InvalidPlan);
        }
        let provisioned = startup
            .package_boot_provisioning()
            .map_err(|_| PackageRootBuildError::InvalidPlan)?;
        if provisioned.binding() != self.catalog_binding
            || provisioned.trust_policy_epoch() != self.provenance_trust_epoch
            || provisioned.trust_roster() != self.provenance_trust_roster.as_slice()
        {
            return Err(PackageRootBuildError::InvalidPlan);
        }
        let raw = plan
            .mapping(self.raw_mapping_index as usize)
            .map_err(|_| PackageRootBuildError::InvalidMapping)?;
        if raw.kind != RootImageMappingKind::ZeroedPrivate
            || raw.source_offset != 0
            || raw.source_bytes != 0
            || raw.memory_bytes != shared::system_boot::PACKAGE_RAW_READ_WINDOW_BYTES as u64
            || raw.permissions.bits() != 0b11
            || raw.alignment < ROOT_PAGE_BYTES
        {
            return Err(PackageRootBuildError::InvalidMapping);
        }
        for index in 0..plan.header().mapping_count {
            if plan
                .mapping(index as usize)
                .map_err(|_| PackageRootBuildError::InvalidMapping)?
                .security_class
                != MemorySecurityClass::Ordinary
            {
                return Err(PackageRootBuildError::InvalidMapping);
            }
        }
        let initial_handle_plan_digest =
            boot_object_digest(BootObjectKind::InitialHandlePlan, &self.initial_handle_plan);
        if plan.header().package_revision_digest != self.package_revision_digest
            || context.package_revision_digest != self.package_revision_digest
            || provenance.payload().package_revision_digest != self.package_revision_digest
            || context.root_role_id != root_role_id
            || self.ready_contract_digest != ready_contract_digest
            || self.start_after_mask != start_after_mask
            || context.system_workspace_id == 0
            || context.workspace_generation == 0
            || context.identity_policy_revision == 0
            || context.charge_policy_revision == 0
            || plan.header().execution_class != ExecutionClass::NativeRv64Integer
            || plan.header().kernel_abi_revision != KERNEL_ABI_REVISION
            || plan.header().trap_abi_class != TrapAbiClass::ScriptOsNative
            || plan.header().startup_abi_revision != ROOT_STARTUP_ABI_REVISION
            || plan.header().loader_policy_revision != ROOT_LOADER_POLICY_REVISION
            || Some(self.machine_handles)
                != machine::package_initial_handle_policies(initial_handle_plan_digest)
            || Some(self.raw_bulk_profile)
                != machine::package_raw_bulk_profile(self.raw_mapping_index)
        {
            return Err(PackageRootBuildError::InvalidMachineProfile);
        }
        if handles.header().grant_policy_revision != PACKAGE_GRANT_POLICY_REVISION
            || handles.header().entry_count as usize != PACKAGE_INITIAL_HANDLE_COUNT
        {
            return Err(PackageRootBuildError::InvalidHandlePlan);
        }
        for (index, expected) in machine::PACKAGE_INITIAL_HANDLE_INTENTS.iter().enumerate() {
            if handles
                .intent(index)
                .map_err(|_| PackageRootBuildError::InvalidHandlePlan)?
                != *expected
            {
                return Err(PackageRootBuildError::InvalidHandlePlan);
            }
        }
        Ok(MachineBootRootProfile {
            root_role_id: context.root_role_id,
            direct_dependency_mask: self.start_after_mask(),
            pm_genesis: false,
            memory_handoff_recipient: false,
            root_image_plan_digest: boot_object_digest(BootObjectKind::RootImagePlan, &self.plan),
            execution_context_digest: boot_object_digest(
                BootObjectKind::ExecutionContext,
                &self.execution_context,
            ),
            initial_handle_plan_digest,
            root_image_bytes_digest: boot_object_digest(
                BootObjectKind::RootImageBytes,
                &self.image,
            ),
            package_revision_digest: self.package_revision_digest,
            ready_contract_digest: self.ready_contract_digest(),
            execution_class: plan.header().execution_class,
            kernel_abi_revision: plan.header().kernel_abi_revision,
            trap_abi_class: plan.header().trap_abi_class,
            startup_abi_revision: plan.header().startup_abi_revision,
            loader_policy_revision: plan.header().loader_policy_revision,
            system_workspace_id: context.system_workspace_id,
            workspace_generation: context.workspace_generation,
            identity_policy_revision: context.identity_policy_revision,
            charge_policy_revision: context.charge_policy_revision,
            grant_policy_revision: PACKAGE_GRANT_POLICY_REVISION,
            initial_handle_count: PACKAGE_INITIAL_HANDLE_COUNT as u32,
            launch_timeout_ticks: machine::SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS,
            layout_window_start: machine::C3_LAYOUT_WINDOW_START,
            layout_window_end: machine::C3_LAYOUT_WINDOW_END,
            max_stack_random_padding: machine::C3_MAX_STACK_RANDOM_PADDING,
            initial_handles: &self.machine_handles,
            driver_dma_windows: &[],
            bulk_buffer_windows: core::slice::from_ref(&self.raw_bulk_profile),
            entry_contract: self.entry_contract(),
        })
    }
}

fn provenance_trust_roster_bytes(
    keys: &[TrustedProvenanceKey],
) -> Result<Vec<u8>, PackageRootBuildError> {
    if keys.is_empty()
        || keys.len() > MAX_TRUSTED_PROVENANCE_KEYS
        || keys
            .windows(2)
            .any(|pair| pair[0].key_id() >= pair[1].key_id())
    {
        return Err(PackageRootBuildError::InvalidPolicy);
    }
    let mut roster = vec![0u8; keys.len() * 64];
    for (key, row) in keys.iter().zip(roster.chunks_exact_mut(64)) {
        row[..32].copy_from_slice(&key.key_id());
        row[32..].copy_from_slice(&key.public_key());
    }
    Ok(roster)
}

fn provenance_trust_preimage(epoch: u64, roster: &[u8]) -> Result<Vec<u8>, PackageRootBuildError> {
    if epoch == 0 || roster.is_empty() || roster.len() % 64 != 0 {
        return Err(PackageRootBuildError::InvalidPolicy);
    }
    let count = roster.len() / 64;
    let mut bytes = vec![0u8; 16 + roster.len()];
    bytes[..8].copy_from_slice(&epoch.to_le_bytes());
    bytes[8..12].copy_from_slice(&(count as u32).to_le_bytes());
    bytes[16..].copy_from_slice(roster);
    Ok(bytes)
}

#[cfg(test)]
#[path = "package_root_tests.rs"]
mod tests;
