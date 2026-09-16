//! Offline Identity artifact construction using the original boot objects and machine inputs.
//! The complete eleven-root generation supplies runtime admission; this producer publishes none.

use shared::{
    boot_bundle::{boot_object_digest, BootObjectKind},
    boot_policy::{
        MachineBootRootProfile, MachineBulkBufferWindowProfile, MachineInitialHandlePolicy,
    },
    boot_root::{
        BootExecutionContextPlan, InitialHandlePlanView, RootImageMappingKind, RootImagePlanView,
        ROOT_LOADER_POLICY_REVISION, ROOT_PAGE_BYTES, ROOT_STARTUP_ABI_REVISION,
    },
    build_provenance::{BuildProvenanceView, BUILD_PROVENANCE_BYTES},
    kernel_abi::{ExecutionClass, TrapAbiClass, KERNEL_ABI_REVISION},
    memory_security::MemorySecurityClass,
    startup_abi::{EntryContractId, StartupEnvironment},
    system_boot::{
        identity_ready_contract_digest, IDENTITY_ENTRY_CONTRACT_ID, IDENTITY_GRANT_POLICY_REVISION,
        IDENTITY_INITIAL_HANDLE_COUNT, IDENTITY_ROOT_INDEX, IDENTITY_START_AFTER_MASK,
        QEMU_VIRT_M1_ROOT_ROLE_IDS,
    },
};

use crate::{
    boot_root::{encode_execution_context, encode_initial_handle_plan, BootRootEncodeError},
    qemu_virt_m1_c3 as machine,
    root_elf::{build_identity_root_elf_artifact, IdentityRootElfBuildPolicy, RootElfBuildError},
    system_root_package::{
        build_provenance_attestation, system_root_package_revision_digest,
        SystemRootBuildProvenance, SystemRootPackageBuildError,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdentityRootBuildPolicy {
    pub root_image_bytes_object: u32,
    pub stack_bytes: u64,
    pub system_workspace_id: u64,
    pub workspace_generation: u32,
    pub identity_policy_revision: u32,
    pub charge_policy_revision: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentityRootArtifact {
    package_revision_digest: [u8; 32],
    plan: Vec<u8>,
    image: Vec<u8>,
    execution_context: Vec<u8>,
    initial_handle_plan: Vec<u8>,
    build_provenance_attestation: [u8; BUILD_PROVENANCE_BYTES],
    machine_handles: [MachineInitialHandlePolicy; IDENTITY_INITIAL_HANDLE_COUNT],
    raw_bulk_profile: MachineBulkBufferWindowProfile,
    raw_mapping_index: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdentityRootBuildError {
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

impl From<RootElfBuildError> for IdentityRootBuildError {
    fn from(value: RootElfBuildError) -> Self {
        Self::Root(value)
    }
}
impl From<BootRootEncodeError> for IdentityRootBuildError {
    fn from(value: BootRootEncodeError) -> Self {
        Self::Encode(value)
    }
}
impl From<SystemRootPackageBuildError> for IdentityRootBuildError {
    fn from(value: SystemRootPackageBuildError) -> Self {
        Self::Package(value)
    }
}

/// Build one independently reviewable root. Role, grants, Ready, publication and bulk policy
/// come from the machine contract; only artifact placement and workspace metadata are supplied.
pub fn build_identity_root_artifact(
    elf: &[u8],
    policy: IdentityRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
) -> Result<IdentityRootArtifact, IdentityRootBuildError> {
    if policy.stack_bytes < ROOT_PAGE_BYTES
        || policy.stack_bytes % ROOT_PAGE_BYTES != 0
        || policy.system_workspace_id == 0
        || policy.workspace_generation == 0
        || policy.identity_policy_revision == 0
        || policy.charge_policy_revision == 0
    {
        return Err(IdentityRootBuildError::InvalidPolicy);
    }
    let package_revision_digest = system_root_package_revision_digest(
        elf,
        IDENTITY_ENTRY_CONTRACT_ID,
        identity_ready_contract_digest(),
    )?;
    let root = build_identity_root_elf_artifact(
        elf,
        IdentityRootElfBuildPolicy {
            root_image_bytes_object: policy.root_image_bytes_object,
            stack_bytes: policy.stack_bytes,
            package_revision_digest,
            entry_contract: IDENTITY_ENTRY_CONTRACT_ID,
        },
    )?;
    let raw_mapping_index = root
        .identity_raw_mapping_index
        .ok_or(IdentityRootBuildError::InvalidMapping)?;
    let raw_bulk_profile = machine::identity_raw_bulk_profile(raw_mapping_index)
        .ok_or(IdentityRootBuildError::InvalidMachineProfile)?;
    let initial_handle_plan = encode_initial_handle_plan(
        IDENTITY_GRANT_POLICY_REVISION,
        &machine::IDENTITY_INITIAL_HANDLE_INTENTS,
    )?;
    let machine_handles = machine::identity_initial_handle_policies(boot_object_digest(
        BootObjectKind::InitialHandlePlan,
        &initial_handle_plan,
    ))
    .ok_or(IdentityRootBuildError::InvalidMachineProfile)?;
    let execution_context = encode_execution_context(BootExecutionContextPlan {
        root_role_id: QEMU_VIRT_M1_ROOT_ROLE_IDS[IDENTITY_ROOT_INDEX],
        system_workspace_id: policy.system_workspace_id,
        workspace_generation: policy.workspace_generation,
        identity_policy_revision: policy.identity_policy_revision,
        charge_policy_revision: policy.charge_policy_revision,
        package_revision_digest,
    })?;
    let artifact = IdentityRootArtifact {
        package_revision_digest,
        plan: root.plan,
        image: root.image,
        execution_context,
        initial_handle_plan,
        machine_handles,
        raw_bulk_profile,
        raw_mapping_index,
        build_provenance_attestation: build_provenance_attestation(
            package_revision_digest,
            provenance,
        )?,
    };
    artifact.machine_boot_root_profile()?;
    Ok(artifact)
}

impl IdentityRootArtifact {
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
        IDENTITY_ENTRY_CONTRACT_ID
    }
    pub fn ready_contract_digest(&self) -> [u8; 32] {
        identity_ready_contract_digest()
    }
    pub fn start_after_mask(&self) -> u16 {
        IDENTITY_START_AFTER_MASK
    }
    pub fn raw_mapping_index(&self) -> u32 {
        self.raw_mapping_index
    }
    pub fn raw_bulk_profile(&self) -> MachineBulkBufferWindowProfile {
        self.raw_bulk_profile
    }

    /// Recheck the original objects and borrow their facts. This does not authenticate a runtime
    /// generation; the bundle assembler still verifies provenance against its trusted roster.
    pub fn machine_boot_root_profile(
        &self,
    ) -> Result<MachineBootRootProfile<'_>, IdentityRootBuildError> {
        let plan = RootImagePlanView::parse(&self.plan)
            .map_err(|_| IdentityRootBuildError::InvalidPlan)?;
        let context = BootExecutionContextPlan::parse(&self.execution_context)
            .map_err(|_| IdentityRootBuildError::InvalidPlan)?;
        let handles = InitialHandlePlanView::parse(&self.initial_handle_plan)
            .map_err(|_| IdentityRootBuildError::InvalidHandlePlan)?;
        let provenance = BuildProvenanceView::parse(&self.build_provenance_attestation)
            .map_err(|_| IdentityRootBuildError::InvalidProvenance)?;
        let startup = plan
            .validate_image_bytes(plan.header().root_image_bytes_object, &self.image)
            .map_err(|_| IdentityRootBuildError::InvalidPlan)?;
        if startup.header().entry_contract != IDENTITY_ENTRY_CONTRACT_ID
            || startup.header().argv_count != 0
            || startup.header().environment != StartupEnvironment::NoEnvironment
            || startup.require_absent_provisioning().is_err()
        {
            return Err(IdentityRootBuildError::InvalidPlan);
        }
        let raw = plan
            .mapping(self.raw_mapping_index as usize)
            .map_err(|_| IdentityRootBuildError::InvalidMapping)?;
        if raw.kind != RootImageMappingKind::ZeroedPrivate
            || raw.source_offset != 0
            || raw.source_bytes != 0
            || raw.memory_bytes != ROOT_PAGE_BYTES
            || raw.permissions.bits() != 0b11
            || raw.alignment < ROOT_PAGE_BYTES
        {
            return Err(IdentityRootBuildError::InvalidMapping);
        }
        for index in 0..plan.header().mapping_count {
            if plan
                .mapping(index as usize)
                .map_err(|_| IdentityRootBuildError::InvalidMapping)?
                .security_class
                != MemorySecurityClass::Ordinary
            {
                return Err(IdentityRootBuildError::InvalidMapping);
            }
        }
        let initial_handle_plan_digest =
            boot_object_digest(BootObjectKind::InitialHandlePlan, &self.initial_handle_plan);
        if plan.header().package_revision_digest != self.package_revision_digest
            || context.package_revision_digest != self.package_revision_digest
            || provenance.payload().package_revision_digest != self.package_revision_digest
            || context.root_role_id != QEMU_VIRT_M1_ROOT_ROLE_IDS[IDENTITY_ROOT_INDEX]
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
                != machine::identity_initial_handle_policies(initial_handle_plan_digest)
            || Some(self.raw_bulk_profile)
                != machine::identity_raw_bulk_profile(self.raw_mapping_index)
        {
            return Err(IdentityRootBuildError::InvalidMachineProfile);
        }
        if handles.header().grant_policy_revision != IDENTITY_GRANT_POLICY_REVISION
            || handles.header().entry_count as usize != IDENTITY_INITIAL_HANDLE_COUNT
        {
            return Err(IdentityRootBuildError::InvalidHandlePlan);
        }
        for (index, expected) in machine::IDENTITY_INITIAL_HANDLE_INTENTS.iter().enumerate() {
            if handles
                .intent(index)
                .map_err(|_| IdentityRootBuildError::InvalidHandlePlan)?
                != *expected
            {
                return Err(IdentityRootBuildError::InvalidHandlePlan);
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
            grant_policy_revision: IDENTITY_GRANT_POLICY_REVISION,
            initial_handle_count: IDENTITY_INITIAL_HANDLE_COUNT as u32,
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

#[cfg(test)]
#[path = "identity_root_tests.rs"]
mod tests;
