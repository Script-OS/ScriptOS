//! Offline producer for the ScriptOS Entropy SYSTEM root.
//!
//! This module deliberately stops at an artifact contract.  It does not add the root to a
//! generation manifest, publish an endpoint, materialize pages, or start a process.  The only
//! executable input is the already selected ELF; machine publication facts are supplied by the
//! machine module and are borrowed when a `MachineBootRootProfile` is requested.

use shared::{
    boot_bundle::{boot_object_digest, BootObjectKind},
    boot_policy::{
        MachineBootRootProfile, MachineBulkBufferMode, MachineBulkBufferWindowProfile,
        MachineInitialHandlePolicy,
    },
    boot_root::{
        BootExecutionContextPlan, InitialHandlePlanView, RootImageMappingKind, RootImagePlanView,
        ROOT_LOADER_POLICY_REVISION, ROOT_PAGE_BYTES, ROOT_STARTUP_ABI_REVISION,
    },
    build_provenance::{BuildProvenanceView, BUILD_PROVENANCE_BYTES},
    kernel_abi::{ExecutionClass, TrapAbiClass, KERNEL_ABI_REVISION},
    memory_security::MemorySecurityClass,
    system_boot::{
        c4_entropy_ready_contract_digest, entropy_ready_contract_digest, C3_AUDIT_ROOT_INDEX,
        C3_ENTROPY_ROOT_INDEX, C3_RNG_DRIVER_ROOT_INDEX, ENTROPY_ENTRY_CONTRACT_ID,
        ENTROPY_GRANT_POLICY_REVISION, ENTROPY_INITIAL_HANDLE_COUNT,
        ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS, ENTROPY_SOURCE_BULK_OPERATION_BUDGET,
        ENTROPY_SOURCE_BULK_PAGE_COUNT, ENTROPY_SOURCE_BULK_PROFILE_KEY,
        ENTROPY_SOURCE_CLIENT_SLOT, QEMU_VIRT_M1_ROOT_ROLE_IDS,
    },
};

use crate::{
    boot_root::{encode_execution_context, encode_initial_handle_plan, BootRootEncodeError},
    root_elf::{build_entropy_root_elf_artifact, EntropyRootElfBuildPolicy, RootElfBuildError},
    system_root_package::{
        build_provenance_attestation, system_root_package_revision_digest,
        SystemRootBuildProvenance, SystemRootPackageBuildError,
    },
};

use crate::qemu_virt_m1_c3;

/// Inputs controlled by package selection and the workspace generation, not by the machine
/// policy. Launch timeout is deliberately absent: it is supplied only by the machine adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntropyRootBuildPolicy {
    pub root_image_bytes_object: u32,
    pub stack_bytes: u64,
    pub system_workspace_id: u64,
    pub workspace_generation: u32,
    pub identity_policy_revision: u32,
    pub charge_policy_revision: u32,
}

/// Complete offline object set for one entropy root.  The fields are immutable build output and
/// carry no authority by themselves; in particular this type is not accepted by runtime boot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntropyRootArtifact {
    package_revision_digest: [u8; 32],
    plan: Vec<u8>,
    image: Vec<u8>,
    execution_context: Vec<u8>,
    initial_handle_plan: Vec<u8>,
    build_provenance_attestation: [u8; BUILD_PROVENANCE_BYTES],
    ready_contract_digest: [u8; 32],
    launch_timeout_ticks: u64,
    start_after_mask: u16,
    machine_handles: [MachineInitialHandlePolicy; ENTROPY_INITIAL_HANDLE_COUNT],
    source_bulk_profile: MachineBulkBufferWindowProfile,
    entropy_mapping_indices: [u32; 3],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntropyRootBuildError {
    InvalidPolicy,
    InvalidMachineProfile,
    InvalidReadyContract,
    InvalidPlan,
    InvalidMapping,
    InvalidHandlePlan,
    InvalidProvenance,
    Root(RootElfBuildError),
    Encode(BootRootEncodeError),
    Package(SystemRootPackageBuildError),
}

impl From<RootElfBuildError> for EntropyRootBuildError {
    fn from(error: RootElfBuildError) -> Self {
        Self::Root(error)
    }
}
impl From<BootRootEncodeError> for EntropyRootBuildError {
    fn from(error: BootRootEncodeError) -> Self {
        Self::Encode(error)
    }
}
impl From<SystemRootPackageBuildError> for EntropyRootBuildError {
    fn from(error: SystemRootPackageBuildError) -> Self {
        Self::Package(error)
    }
}

/// Build an entropy root from exact machine inputs.  This function is intentionally not called
/// from bundle generation or any runtime path; `c3_system_boot` is the narrow machine-specific
/// adapter which supplies the five canonical intents and policies.
pub(crate) fn build_entropy_root_objects(
    elf: &[u8],
    policy: EntropyRootBuildPolicy,
    intents: &[shared::boot_root::InitialHandleIntent; ENTROPY_INITIAL_HANDLE_COUNT],
    machine_handles: [MachineInitialHandlePolicy; ENTROPY_INITIAL_HANDLE_COUNT],
    source_bulk_profile: MachineBulkBufferWindowProfile,
    machine_launch_timeout_ticks: u64,
    provenance: SystemRootBuildProvenance<'_>,
    ready_contract_digest: [u8; 32],
    start_after_mask: u16,
    startup_data: Option<&[u8]>,
) -> Result<EntropyRootArtifact, EntropyRootBuildError> {
    validate_policy(policy)?;
    if machine_launch_timeout_ticks == 0 {
        return Err(EntropyRootBuildError::InvalidMachineProfile);
    }
    if intents.len() != ENTROPY_INITIAL_HANDLE_COUNT
        || intents[ENTROPY_SOURCE_CLIENT_SLOT as usize].target_slot != ENTROPY_SOURCE_CLIENT_SLOT
    {
        return Err(EntropyRootBuildError::InvalidHandlePlan);
    }
    let initial_handle_plan = encode_initial_handle_plan(ENTROPY_GRANT_POLICY_REVISION, intents)?;
    let initial_handle_plan_digest =
        boot_object_digest(BootObjectKind::InitialHandlePlan, &initial_handle_plan);
    if initial_handle_plan_digest == [0; 32]
        || machine_handles.iter().enumerate().any(|(index, handle)| {
            // `machine_handles` has at most nine elements, so the enumerate index always
            // fits in u32.
            handle.handle_index != index as u32
                || handle.initial_handle_plan_digest != initial_handle_plan_digest
        })
    {
        return Err(EntropyRootBuildError::InvalidMachineProfile);
    }

    if ready_contract_digest == [0; 32] {
        return Err(EntropyRootBuildError::InvalidReadyContract);
    }
    let package_revision_digest =
        system_root_package_revision_digest(elf, ENTROPY_ENTRY_CONTRACT_ID, ready_contract_digest)?;
    let elf_artifact = build_entropy_root_elf_artifact(
        elf,
        EntropyRootElfBuildPolicy {
            root_image_bytes_object: policy.root_image_bytes_object,
            stack_bytes: policy.stack_bytes,
            package_revision_digest,
            entry_contract: ENTROPY_ENTRY_CONTRACT_ID,
        },
        startup_data,
    )?;
    let build_provenance_attestation =
        build_provenance_attestation(package_revision_digest, provenance)?;
    let entropy_mapping_indices = elf_artifact
        .entropy_mapping_indices
        .ok_or(EntropyRootBuildError::InvalidMapping)?;
    let execution_context = encode_execution_context(BootExecutionContextPlan {
        root_role_id: QEMU_VIRT_M1_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize],
        system_workspace_id: policy.system_workspace_id,
        workspace_generation: policy.workspace_generation,
        identity_policy_revision: policy.identity_policy_revision,
        charge_policy_revision: policy.charge_policy_revision,
        package_revision_digest,
    })?;
    let plan_view = RootImagePlanView::parse(&elf_artifact.plan)
        .map_err(|_| EntropyRootBuildError::InvalidPlan)?;
    validate_entropy_mappings(plan_view, entropy_mapping_indices)?;
    let source_profile = MachineBulkBufferWindowProfile {
        owner_mapping_index: entropy_mapping_indices[1],
        ..source_bulk_profile
    };
    if source_profile.profile_key != ENTROPY_SOURCE_BULK_PROFILE_KEY
        || source_profile.endpoint_client_slot != ENTROPY_SOURCE_CLIENT_SLOT
        || source_profile.owner_mapping_index != entropy_mapping_indices[1]
        || source_profile.page_count != ENTROPY_SOURCE_BULK_PAGE_COUNT
        || source_profile.mode != MachineBulkBufferMode::WriteTransferred
        || source_profile.buffer_operation_budget != ENTROPY_SOURCE_BULK_OPERATION_BUDGET
        || source_profile.buffer_deadline_window_ticks
            != ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS
    {
        return Err(EntropyRootBuildError::InvalidMachineProfile);
    }
    let artifact = EntropyRootArtifact {
        package_revision_digest,
        plan: elf_artifact.plan,
        image: elf_artifact.image,
        execution_context,
        initial_handle_plan,
        build_provenance_attestation,
        ready_contract_digest,
        launch_timeout_ticks: machine_launch_timeout_ticks,
        start_after_mask,
        machine_handles,
        source_bulk_profile: source_profile,
        entropy_mapping_indices,
    };
    artifact.machine_boot_root_profile_for(ready_contract_digest, start_after_mask)?;
    Ok(artifact)
}

impl EntropyRootArtifact {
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
    pub fn ready_contract_digest(&self) -> [u8; 32] {
        self.ready_contract_digest
    }
    pub fn build_provenance_attestation(&self) -> &[u8; BUILD_PROVENANCE_BYTES] {
        &self.build_provenance_attestation
    }
    pub fn entry_contract(&self) -> shared::startup_abi::EntryContractId {
        ENTROPY_ENTRY_CONTRACT_ID
    }
    pub fn launch_timeout_ticks(&self) -> u64 {
        self.launch_timeout_ticks
    }
    pub fn start_after_mask(&self) -> u16 {
        self.start_after_mask
    }
    pub fn machine_handles(&self) -> &[MachineInitialHandlePolicy] {
        &self.machine_handles
    }
    pub fn source_bulk_profile(&self) -> MachineBulkBufferWindowProfile {
        self.source_bulk_profile
    }
    pub fn entropy_mapping_indices(&self) -> [u32; 3] {
        self.entropy_mapping_indices
    }

    /// Borrow the immutable artifact facts as the existing machine-policy profile.  No runtime
    /// object, capability or publication is created by this conversion.
    pub fn machine_boot_root_profile(
        &self,
    ) -> Result<MachineBootRootProfile<'_>, EntropyRootBuildError> {
        self.machine_boot_root_profile_for(
            entropy_ready_contract_digest(),
            1u16 << C3_RNG_DRIVER_ROOT_INDEX,
        )
    }

    pub fn c4_machine_boot_root_profile(
        &self,
    ) -> Result<MachineBootRootProfile<'_>, EntropyRootBuildError> {
        self.machine_boot_root_profile_for(
            c4_entropy_ready_contract_digest(),
            1u16 << C3_RNG_DRIVER_ROOT_INDEX,
        )
    }

    /// Revalidate the QEMU SYSTEM seed's local objects and dependencies. This borrows facts;
    /// admission still requires the complete checked M1 machine/source and detached provenance.
    pub fn m1_machine_boot_root_profile(
        &self,
    ) -> Result<MachineBootRootProfile<'_>, EntropyRootBuildError> {
        let profile = self.machine_boot_root_profile_for(
            c4_entropy_ready_contract_digest(),
            (1u16 << C3_AUDIT_ROOT_INDEX) | (1u16 << C3_RNG_DRIVER_ROOT_INDEX),
        )?;
        let plan =
            RootImagePlanView::parse(&self.plan).map_err(|_| EntropyRootBuildError::InvalidPlan)?;
        let startup = plan
            .validate_image_bytes(C3_ENTROPY_ROOT_INDEX * 4 + 3, &self.image)
            .map_err(|_| EntropyRootBuildError::InvalidPlan)?;
        let service_valid = startup
            .service_provisioning()
            .ok()
            .is_some_and(|bytes| shared::caller_source::CallerSource::decode(bytes).is_some());
        if startup.header().argv_count != 0
            || startup.header().environment
                != shared::startup_abi::StartupEnvironment::NoEnvironment
            || (!service_valid && startup.require_absent_provisioning().is_err())
        {
            return Err(EntropyRootBuildError::InvalidPlan);
        }
        Ok(profile)
    }

    fn machine_boot_root_profile_for(
        &self,
        expected_ready: [u8; 32],
        expected_start_after_mask: u16,
    ) -> Result<MachineBootRootProfile<'_>, EntropyRootBuildError> {
        let plan =
            RootImagePlanView::parse(&self.plan).map_err(|_| EntropyRootBuildError::InvalidPlan)?;
        let context = BootExecutionContextPlan::parse(&self.execution_context)
            .map_err(|_| EntropyRootBuildError::InvalidPlan)?;
        let handles = InitialHandlePlanView::parse(&self.initial_handle_plan)
            .map_err(|_| EntropyRootBuildError::InvalidHandlePlan)?;
        let provenance = BuildProvenanceView::parse(&self.build_provenance_attestation)
            .map_err(|_| EntropyRootBuildError::InvalidProvenance)?;
        let root_image_plan_digest = boot_object_digest(BootObjectKind::RootImagePlan, &self.plan);
        let execution_context_digest =
            boot_object_digest(BootObjectKind::ExecutionContext, &self.execution_context);
        let initial_handle_plan_digest =
            boot_object_digest(BootObjectKind::InitialHandlePlan, &self.initial_handle_plan);
        let root_image_bytes_digest =
            boot_object_digest(BootObjectKind::RootImageBytes, &self.image);
        validate_entropy_mappings(plan, self.entropy_mapping_indices)?;
        let expected_handles =
            qemu_virt_m1_c3::entropy_initial_handle_policies(initial_handle_plan_digest)
                .ok_or(EntropyRootBuildError::InvalidMachineProfile)?;
        let expected_intents = if expected_ready == c4_entropy_ready_contract_digest() {
            &qemu_virt_m1_c3::C4_ENTROPY_INITIAL_HANDLE_INTENTS
        } else {
            &qemu_virt_m1_c3::ENTROPY_INITIAL_HANDLE_INTENTS
        };
        let expected_source =
            qemu_virt_m1_c3::entropy_source_bulk_profile(self.entropy_mapping_indices[1])
                .ok_or(EntropyRootBuildError::InvalidMachineProfile)?;
        if plan.header().package_revision_digest != self.package_revision_digest
            || context.package_revision_digest != self.package_revision_digest
            || context.root_role_id != QEMU_VIRT_M1_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize]
            || context.system_workspace_id == 0
            || context.workspace_generation == 0
            || context.identity_policy_revision == 0
            || context.charge_policy_revision == 0
            || provenance.payload().package_revision_digest != self.package_revision_digest
            || self.ready_contract_digest != expected_ready
            || handles.header().grant_policy_revision != ENTROPY_GRANT_POLICY_REVISION
            || handles.header().entry_count as usize != ENTROPY_INITIAL_HANDLE_COUNT
            || self.machine_handles != expected_handles
            || self.source_bulk_profile != expected_source
            || root_image_plan_digest == [0; 32]
            || execution_context_digest == [0; 32]
            || initial_handle_plan_digest == [0; 32]
            || root_image_bytes_digest == [0; 32]
            || self.launch_timeout_ticks != qemu_virt_m1_c3::SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS
            || self.start_after_mask != expected_start_after_mask
            || self.source_bulk_profile.profile_key != ENTROPY_SOURCE_BULK_PROFILE_KEY
            || self.source_bulk_profile.endpoint_client_slot != ENTROPY_SOURCE_CLIENT_SLOT
            || self.source_bulk_profile.owner_mapping_index != self.entropy_mapping_indices[1]
            || self.source_bulk_profile.page_count != ENTROPY_SOURCE_BULK_PAGE_COUNT
            || self.source_bulk_profile.mode != MachineBulkBufferMode::WriteTransferred
            || self.source_bulk_profile.buffer_operation_budget
                != ENTROPY_SOURCE_BULK_OPERATION_BUDGET
            || self.source_bulk_profile.buffer_deadline_window_ticks
                != ENTROPY_SOURCE_BUFFER_DEADLINE_WINDOW_TICKS
            || plan.header().execution_class != ExecutionClass::NativeRv64Integer
            || plan.header().kernel_abi_revision != KERNEL_ABI_REVISION
            || plan.header().trap_abi_class != TrapAbiClass::ScriptOsNative
            || plan.header().startup_abi_revision != ROOT_STARTUP_ABI_REVISION
            || plan.header().loader_policy_revision != ROOT_LOADER_POLICY_REVISION
        {
            return Err(EntropyRootBuildError::InvalidMachineProfile);
        }
        for index in 0..handles.header().entry_count as usize {
            if handles
                .intent(index)
                .map_err(|_| EntropyRootBuildError::InvalidHandlePlan)?
                != expected_intents[index]
            {
                return Err(EntropyRootBuildError::InvalidHandlePlan);
            }
        }
        let startup = plan
            .validate_image_bytes(plan.header().root_image_bytes_object, &self.image)
            .map_err(|_| EntropyRootBuildError::InvalidPlan)?;
        let provisioning_valid = if expected_start_after_mask
            == ((1u16 << C3_AUDIT_ROOT_INDEX) | (1u16 << C3_RNG_DRIVER_ROOT_INDEX))
        {
            startup
                .service_provisioning()
                .ok()
                .is_some_and(|bytes| shared::caller_source::CallerSource::decode(bytes).is_some())
        } else {
            startup.require_absent_provisioning().is_ok()
        };
        if startup.header().entry_contract != ENTROPY_ENTRY_CONTRACT_ID || !provisioning_valid {
            return Err(EntropyRootBuildError::InvalidPlan);
        }
        Ok(MachineBootRootProfile {
            root_role_id: context.root_role_id,
            direct_dependency_mask: self.start_after_mask,
            pm_genesis: false,
            memory_handoff_recipient: false,
            root_image_plan_digest,
            execution_context_digest,
            initial_handle_plan_digest,
            root_image_bytes_digest,
            package_revision_digest: self.package_revision_digest,
            ready_contract_digest: self.ready_contract_digest,
            execution_class: ExecutionClass::NativeRv64Integer,
            kernel_abi_revision: plan.header().kernel_abi_revision,
            trap_abi_class: TrapAbiClass::ScriptOsNative,
            startup_abi_revision: plan.header().startup_abi_revision,
            loader_policy_revision: plan.header().loader_policy_revision,
            system_workspace_id: context.system_workspace_id,
            workspace_generation: context.workspace_generation,
            identity_policy_revision: context.identity_policy_revision,
            charge_policy_revision: context.charge_policy_revision,
            grant_policy_revision: ENTROPY_GRANT_POLICY_REVISION,
            initial_handle_count: ENTROPY_INITIAL_HANDLE_COUNT as u32,
            launch_timeout_ticks: self.launch_timeout_ticks,
            layout_window_start: qemu_virt_m1_c3::C3_LAYOUT_WINDOW_START,
            layout_window_end: qemu_virt_m1_c3::C3_LAYOUT_WINDOW_END,
            max_stack_random_padding: qemu_virt_m1_c3::C3_MAX_STACK_RANDOM_PADDING,
            initial_handles: &self.machine_handles,
            driver_dma_windows: &[],
            bulk_buffer_windows: core::slice::from_ref(&self.source_bulk_profile),
            entry_contract: ENTROPY_ENTRY_CONTRACT_ID,
        })
    }
}

fn validate_policy(policy: EntropyRootBuildPolicy) -> Result<(), EntropyRootBuildError> {
    if policy.stack_bytes < ROOT_PAGE_BYTES
        || policy.stack_bytes % ROOT_PAGE_BYTES != 0
        || policy.system_workspace_id == 0
        || policy.workspace_generation == 0
        || policy.identity_policy_revision == 0
        || policy.charge_policy_revision == 0
    {
        return Err(EntropyRootBuildError::InvalidPolicy);
    }
    Ok(())
}

fn validate_entropy_mappings(
    plan: RootImagePlanView<'_>,
    indices: [u32; 3],
) -> Result<(), EntropyRootBuildError> {
    let mut seen = [u32::MAX; 3];
    for (position, index) in indices.into_iter().enumerate() {
        let mapping = plan
            .mapping(index as usize)
            .map_err(|_| EntropyRootBuildError::InvalidMapping)?;
        if seen[..position].contains(&index) || mapping.kind != RootImageMappingKind::ZeroedPrivate
        {
            return Err(EntropyRootBuildError::InvalidMapping);
        }
        seen[position] = index;
        if mapping.memory_bytes != ROOT_PAGE_BYTES
            || mapping.source_bytes != 0
            || mapping.source_offset != 0
            || mapping.permissions.bits() != 0b11
            || mapping.security_class
                != if position < 2 {
                    MemorySecurityClass::SystemSecret
                } else {
                    MemorySecurityClass::Ordinary
                }
        {
            return Err(EntropyRootBuildError::InvalidMapping);
        }
    }
    let stack_mapping_index = plan.header().stack_mapping_index;
    for index in 0..plan.header().mapping_count {
        let mapping = plan
            .mapping(index as usize)
            .map_err(|_| EntropyRootBuildError::InvalidMapping)?;
        if mapping.permissions.write() && !indices.contains(&index) && index != stack_mapping_index
        {
            return Err(EntropyRootBuildError::InvalidMapping);
        }
    }
    let stack = plan
        .mapping(stack_mapping_index as usize)
        .map_err(|_| EntropyRootBuildError::InvalidMapping)?;
    if stack.kind != RootImageMappingKind::Stack
        || stack.security_class != MemorySecurityClass::SystemSecret
        || !stack.permissions.read()
        || !stack.permissions.write()
        || stack.permissions.execute()
        || stack.memory_bytes == 0
        || stack.memory_bytes % ROOT_PAGE_BYTES != 0
        || stack.source_bytes != 0
    {
        return Err(EntropyRootBuildError::InvalidMapping);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use ed25519_dalek::SigningKey;
    use shared::system_boot::{
        C3_ROOT_ROLE_IDS, ENTROPY_BOOT_CLOCK_SLOT, ENTROPY_MEMORY_CLIENT_SLOT,
        ENTROPY_RANDOM_PROVIDER_SLOT,
    };

    use super::*;

    fn provenance<'a>(signing_key: &'a SigningKey) -> SystemRootBuildProvenance<'a> {
        SystemRootBuildProvenance {
            source_revision_digest: [0x81; 32],
            source_content_digest: [0x82; 32],
            native_build: crate::system_root_package::NativeBuildContract {
                compiler: b"rustc exact",
                target_spec: b"target exact",
                cargo: b"cargo exact",
                codegen: b"codegen exact",
                linker_script: b"link exact",
            },
            build_environment_digest: [0x83; 32],
            builder_identity: [0x84; 32],
            trust_policy_epoch: 7,
            signing_key,
        }
    }

    fn build_c3_entropy_artifact(elf: &[u8]) -> EntropyRootArtifact {
        let signing_key = SigningKey::from_bytes(&[0x80; 32]);
        crate::c3_system_boot::build_entropy_root_artifact(
            elf,
            EntropyRootBuildPolicy {
                root_image_bytes_object: C3_ENTROPY_ROOT_INDEX + 1,
                stack_bytes: 64 * 1024,
                system_workspace_id: 1,
                workspace_generation: 1,
                identity_policy_revision: 1,
                charge_policy_revision: 1,
            },
            provenance(&signing_key),
        )
        .unwrap()
    }

    /// The formal verifier supplies the just-built ScriptOS ELF at runtime. Ordinary host test
    /// runs have no such artifact and exercise the deterministic malformed/canonical fixture
    /// corpus below instead.
    #[test]
    fn formal_real_elf_reaches_the_complete_entropy_producer() {
        let Some(path) = std::env::var_os("SCRIPTOS_FORMAL_ENTROPY_ELF") else {
            return;
        };
        let elf = std::fs::read(path).expect("formal entropy ELF must remain readable");
        let artifact = build_c3_entropy_artifact(&elf);
        let profile = artifact.machine_boot_root_profile().unwrap();
        let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
        plan.validate_image_bytes(plan.header().root_image_bytes_object, artifact.image())
            .unwrap();
        assert_eq!(
            profile.root_role_id,
            C3_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize]
        );
        assert_eq!(
            profile.direct_dependency_mask,
            1u16 << C3_RNG_DRIVER_ROOT_INDEX
        );
        assert_eq!(
            profile.initial_handle_count as usize,
            ENTROPY_INITIAL_HANDLE_COUNT
        );
        assert_eq!(profile.bulk_buffer_windows.len(), 1);
        assert_eq!(artifact.entropy_mapping_indices().len(), 3);
    }

    #[test]
    fn c3_entropy_producer_is_one_exact_offline_contract() {
        let elf = crate::root_elf::tests::entropy_fixture_elf();
        let signing_key = SigningKey::from_bytes(&[0x80; 32]);
        let artifact = crate::c3_system_boot::build_entropy_root_artifact(
            &elf,
            EntropyRootBuildPolicy {
                root_image_bytes_object: 3,
                stack_bytes: 64 * 1024,
                system_workspace_id: 1,
                workspace_generation: 1,
                identity_policy_revision: 1,
                charge_policy_revision: 1,
            },
            provenance(&signing_key),
        )
        .unwrap();
        assert_eq!(
            artifact.package_revision_digest(),
            system_root_package_revision_digest(
                &elf,
                ENTROPY_ENTRY_CONTRACT_ID,
                artifact.ready_contract_digest(),
            )
            .unwrap()
        );
        assert_eq!(artifact.entry_contract(), ENTROPY_ENTRY_CONTRACT_ID);
        let profile = artifact.machine_boot_root_profile().unwrap();
        assert_eq!(
            profile.direct_dependency_mask,
            1u16 << C3_RNG_DRIVER_ROOT_INDEX
        );
        assert_eq!(
            profile.launch_timeout_ticks,
            crate::qemu_virt_m1_c3::SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS
        );
        assert_eq!(profile.initial_handles.len(), ENTROPY_INITIAL_HANDLE_COUNT);
        for (index, handle) in profile.initial_handles.iter().enumerate() {
            assert_eq!(handle.handle_index, index as u32);
            assert_eq!(
                handle.initial_handle_plan_digest,
                profile.initial_handle_plan_digest
            );
            assert_eq!(
                handle.deadline_window_ticks,
                crate::qemu_virt_m1_c3::SYSTEM_ROOT_HANDLE_DEADLINE_WINDOW_TICKS
            );
        }
        let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
        let [state, source, control] = artifact.entropy_mapping_indices();
        assert_eq!(
            plan.mapping(state as usize).unwrap().security_class,
            MemorySecurityClass::SystemSecret
        );
        assert_eq!(
            plan.mapping(source as usize).unwrap().security_class,
            MemorySecurityClass::SystemSecret
        );
        assert_eq!(
            plan.mapping(control as usize).unwrap().security_class,
            MemorySecurityClass::Ordinary
        );
        assert_eq!(
            plan.mapping(plan.header().stack_mapping_index as usize)
                .unwrap()
                .security_class,
            MemorySecurityClass::SystemSecret
        );
        assert_eq!(artifact.source_bulk_profile().owner_mapping_index, source);
        assert_eq!(profile.entry_contract, ENTROPY_ENTRY_CONTRACT_ID);
        assert_ne!(
            system_root_package_revision_digest(
                &elf,
                shared::startup_abi::EntryContractId::new(*b"SOS.ENT.BOOT.v2!").unwrap(),
                artifact.ready_contract_digest(),
            )
            .unwrap(),
            artifact.package_revision_digest()
        );
    }

    #[test]
    fn entropy_profile_revalidation_rejects_provenance_and_machine_fact_drift() {
        let elf = crate::root_elf::tests::entropy_fixture_elf();
        let signing_key = SigningKey::from_bytes(&[0x85; 32]);
        let artifact = crate::c3_system_boot::build_entropy_root_artifact(
            &elf,
            EntropyRootBuildPolicy {
                root_image_bytes_object: 3,
                stack_bytes: 64 * 1024,
                system_workspace_id: 1,
                workspace_generation: 1,
                identity_policy_revision: 1,
                charge_policy_revision: 1,
            },
            provenance(&signing_key),
        )
        .unwrap();

        let mut wrong_provenance = artifact.clone();
        wrong_provenance.build_provenance_attestation[24] ^= 1;
        assert!(wrong_provenance.machine_boot_root_profile().is_err());

        let mut wrong_ready = artifact.clone();
        wrong_ready.ready_contract_digest[0] ^= 1;
        assert!(wrong_ready.machine_boot_root_profile().is_err());

        let mut wrong_handle = artifact.clone();
        wrong_handle.machine_handles[0].deadline_window_ticks ^= 1;
        assert!(wrong_handle.machine_boot_root_profile().is_err());

        let mut wrong_context = artifact.clone();
        wrong_context.execution_context[16] ^= 1;
        assert!(wrong_context.machine_boot_root_profile().is_err());

        let mut wrong_abi = artifact.clone();
        wrong_abi.plan[20] = 0;
        assert!(wrong_abi.machine_boot_root_profile().is_err());

        let mut wrong_bulk = artifact.clone();
        wrong_bulk.source_bulk_profile.buffer_operation_budget ^= 1;
        assert!(wrong_bulk.machine_boot_root_profile().is_err());

        let mut wrong_mapping_security = artifact.clone();
        let control = wrong_mapping_security.entropy_mapping_indices[2] as usize;
        let offset = shared::boot_root::ROOT_IMAGE_PLAN_HEADER_BYTES
            + control * shared::boot_root::ROOT_IMAGE_MAPPING_BYTES
            + 3;
        wrong_mapping_security.plan[offset] = MemorySecurityClass::SystemSecret.raw();
        assert!(wrong_mapping_security.machine_boot_root_profile().is_err());

        let mut extra_writable = artifact;
        let stack = RootImagePlanView::parse(extra_writable.plan())
            .unwrap()
            .header();
        let extra = stack.entry_mapping_index as usize;
        let offset = shared::boot_root::ROOT_IMAGE_PLAN_HEADER_BYTES
            + extra * shared::boot_root::ROOT_IMAGE_MAPPING_BYTES
            + 2;
        extra_writable.plan[offset] |= 0x02;
        assert!(extra_writable.machine_boot_root_profile().is_err());
    }

    fn m1_entropy_artifact(elf: &[u8]) -> EntropyRootArtifact {
        let signing_key = SigningKey::from_bytes(&[0x89; 32]);
        crate::c3_system_boot::build_m1_entropy_root_artifact(
            elf,
            EntropyRootBuildPolicy {
                root_image_bytes_object: 27,
                stack_bytes: 64 * 1024,
                system_workspace_id: 9,
                workspace_generation: 7,
                identity_policy_revision: 2,
                charge_policy_revision: 3,
            },
            provenance(&signing_key),
            None,
        )
        .unwrap()
    }

    #[test]
    fn m1_entropy_artifact_revalidates_its_complete_offline_contract() {
        let elf = crate::root_elf::tests::entropy_fixture_elf();
        let artifact = m1_entropy_artifact(&elf);
        let profile = artifact.m1_machine_boot_root_profile().unwrap();
        assert_eq!(
            profile.root_role_id,
            QEMU_VIRT_M1_ROOT_ROLE_IDS[C3_ENTROPY_ROOT_INDEX as usize]
        );
        assert_eq!(
            profile.direct_dependency_mask,
            (1 << C3_AUDIT_ROOT_INDEX) | (1 << C3_RNG_DRIVER_ROOT_INDEX)
        );
        assert_eq!(
            profile.ready_contract_digest,
            c4_entropy_ready_contract_digest()
        );
        assert_eq!(profile.initial_handles.len(), 5);
        assert_eq!(profile.bulk_buffer_windows.len(), 1);
        assert_eq!(
            profile.bulk_buffer_windows[0].mode,
            MachineBulkBufferMode::WriteTransferred
        );
        assert_eq!(
            profile.bulk_buffer_windows[0].page_count,
            ENTROPY_SOURCE_BULK_PAGE_COUNT
        );
        let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
        assert_eq!(plan.header().root_image_bytes_object, 27);
        assert_eq!(plan.header().kernel_abi_revision, KERNEL_ABI_REVISION);
        let [state, source, control] = artifact.entropy_mapping_indices();
        for index in [state, source] {
            assert_eq!(
                plan.mapping(index as usize).unwrap().security_class,
                MemorySecurityClass::SystemSecret
            );
        }
        assert_eq!(
            plan.mapping(control as usize).unwrap().security_class,
            MemorySecurityClass::Ordinary
        );
        assert_eq!(
            artifact.machine_boot_root_profile().unwrap_err(),
            EntropyRootBuildError::InvalidMachineProfile
        );
        assert_eq!(
            artifact.c4_machine_boot_root_profile().unwrap_err(),
            EntropyRootBuildError::InvalidMachineProfile
        );
        let signing_key = SigningKey::from_bytes(&[0x89; 32]);
        let c3 = crate::c3_system_boot::build_entropy_root_artifact(
            &elf,
            EntropyRootBuildPolicy {
                root_image_bytes_object: 27,
                stack_bytes: 64 * 1024,
                system_workspace_id: 9,
                workspace_generation: 7,
                identity_policy_revision: 2,
                charge_policy_revision: 3,
            },
            provenance(&signing_key),
        )
        .unwrap();
        let c4 = crate::c3_system_boot::build_c4_entropy_root_artifact(
            &elf,
            EntropyRootBuildPolicy {
                root_image_bytes_object: 27,
                stack_bytes: 64 * 1024,
                system_workspace_id: 9,
                workspace_generation: 7,
                identity_policy_revision: 2,
                charge_policy_revision: 3,
            },
            provenance(&signing_key),
        )
        .unwrap();
        assert!(c3.m1_machine_boot_root_profile().is_err());
        assert!(c4.m1_machine_boot_root_profile().is_err());
    }

    #[test]
    fn m1_entropy_rejects_wrong_object_before_elf_parsing_and_contract_drift() {
        let signing_key = SigningKey::from_bytes(&[0x89; 32]);
        let policy = EntropyRootBuildPolicy {
            root_image_bytes_object: 26,
            stack_bytes: 64 * 1024,
            system_workspace_id: 9,
            workspace_generation: 7,
            identity_policy_revision: 2,
            charge_policy_revision: 3,
        };
        assert_eq!(
            crate::c3_system_boot::build_m1_entropy_root_artifact(
                &[],
                policy,
                provenance(&signing_key),
                None,
            )
            .unwrap_err(),
            EntropyRootBuildError::InvalidPolicy,
        );

        let original = m1_entropy_artifact(&crate::root_elf::tests::entropy_fixture_elf());
        let mut cases = Vec::new();
        let mut missing_audit = original.clone();
        missing_audit.start_after_mask &= !(1 << C3_AUDIT_ROOT_INDEX);
        cases.push(missing_audit);
        let mut missing_rng = original.clone();
        missing_rng.start_after_mask &= !(1 << C3_RNG_DRIVER_ROOT_INDEX);
        cases.push(missing_rng);
        let mut extra_edge = original.clone();
        extra_edge.start_after_mask |= 1 << C3_ENTROPY_ROOT_INDEX;
        cases.push(extra_edge);
        let mut wrong_role = original.clone();
        wrong_role.execution_context[16] ^= 1;
        cases.push(wrong_role);
        let mut wrong_ready = original.clone();
        wrong_ready.ready_contract_digest[0] ^= 1;
        cases.push(wrong_ready);
        let mut wrong_mm_revision = original.clone();
        let mm_record = shared::boot_root::INITIAL_HANDLE_PLAN_HEADER_BYTES
            + ENTROPY_MEMORY_CLIENT_SLOT as usize * shared::boot_root::INITIAL_HANDLE_RECORD_BYTES;
        wrong_mm_revision.initial_handle_plan[mm_record + 20] ^= 1;
        let changed_handle_digest = boot_object_digest(
            BootObjectKind::InitialHandlePlan,
            &wrong_mm_revision.initial_handle_plan,
        );
        wrong_mm_revision.machine_handles =
            qemu_virt_m1_c3::entropy_initial_handle_policies(changed_handle_digest).unwrap();
        cases.push(wrong_mm_revision);
        let mut wrong_source_mapping = original.clone();
        wrong_source_mapping.source_bulk_profile.owner_mapping_index ^= 1;
        cases.push(wrong_source_mapping);
        for slot in [ENTROPY_BOOT_CLOCK_SLOT, ENTROPY_RANDOM_PROVIDER_SLOT] {
            let mut unpublished = original.clone();
            unpublished.machine_handles[slot as usize].publication =
                shared::boot_policy::MachineHandlePublicationProfile::None;
            cases.push(unpublished);
        }
        let mut wrong_bulk = original.clone();
        wrong_bulk.source_bulk_profile.buffer_operation_budget ^= 1;
        cases.push(wrong_bulk);
        let mut wrong_provenance = original;
        wrong_provenance.build_provenance_attestation[24] ^= 1;
        cases.push(wrong_provenance);
        assert!(cases
            .into_iter()
            .all(|artifact| artifact.m1_machine_boot_root_profile().is_err()));
    }

    /// Supplies the three selected Native ELFs for the formal entropy artifact preservation run.
    #[test]
    #[ignore = "requires the selected C3, C4, and M1 Native entropy ELFs"]
    fn formal_c3_c4_m1_entropy_artifacts_reach_the_complete_producers() {
        let c3_elf = std::fs::read(
            std::env::var_os("SCRIPTOS_ENTROPY_ROOT_ELF").expect("SCRIPTOS_ENTROPY_ROOT_ELF"),
        )
        .unwrap();
        let c4_elf = std::fs::read(
            std::env::var_os("SCRIPTOS_C4_ENTROPY_ROOT_ELF").expect("SCRIPTOS_C4_ENTROPY_ROOT_ELF"),
        )
        .unwrap();
        let m1_elf = std::fs::read(
            std::env::var_os("SCRIPTOS_M1_ENTROPY_ROOT_ELF").expect("SCRIPTOS_M1_ENTROPY_ROOT_ELF"),
        )
        .unwrap();
        let signing_key = SigningKey::from_bytes(&[0x80; 32]);
        let policy = EntropyRootBuildPolicy {
            root_image_bytes_object: 27,
            stack_bytes: 64 * 1024,
            system_workspace_id: 1,
            workspace_generation: 1,
            identity_policy_revision: 1,
            charge_policy_revision: 1,
        };
        let c3 = crate::c3_system_boot::build_entropy_root_artifact(
            &c3_elf,
            policy,
            provenance(&signing_key),
        )
        .unwrap();
        let c4 = crate::c3_system_boot::build_c4_entropy_root_artifact(
            &c4_elf,
            policy,
            provenance(&signing_key),
        )
        .unwrap();
        let m1 = crate::c3_system_boot::build_m1_entropy_root_artifact(
            &m1_elf,
            policy,
            provenance(&signing_key),
            None,
        )
        .unwrap();
        let c3_profile = c3.machine_boot_root_profile().unwrap();
        let c4_profile = c4.c4_machine_boot_root_profile().unwrap();
        let m1_profile = m1.m1_machine_boot_root_profile().unwrap();
        assert_eq!(
            c4_profile.ready_contract_digest,
            m1_profile.ready_contract_digest
        );
        assert_eq!(c4.initial_handle_plan(), m1.initial_handle_plan());
        assert_eq!(c4.entropy_mapping_indices(), m1.entropy_mapping_indices());
        assert_eq!(c4.source_bulk_profile(), m1.source_bulk_profile());
        assert_eq!(
            c3_profile.direct_dependency_mask,
            1 << C3_RNG_DRIVER_ROOT_INDEX
        );
        assert_eq!(
            c4_profile.direct_dependency_mask,
            1 << C3_RNG_DRIVER_ROOT_INDEX
        );
        assert_eq!(
            m1_profile.direct_dependency_mask,
            (1 << C3_AUDIT_ROOT_INDEX) | (1 << C3_RNG_DRIVER_ROOT_INDEX)
        );
        if let Some(directory) = std::env::var_os("SCRIPTOS_ENTROPY_ARTIFACT_DIR") {
            let directory = std::path::PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            for (name, artifact, profile) in [
                ("c3", &c3, c3_profile),
                ("c4", &c4, c4_profile),
                ("m1", &m1, m1_profile),
            ] {
                let prefix = directory.join(name);
                std::fs::write(prefix.with_extension("plan"), artifact.plan()).unwrap();
                std::fs::write(prefix.with_extension("image"), artifact.image()).unwrap();
                std::fs::write(
                    prefix.with_extension("context"),
                    artifact.execution_context(),
                )
                .unwrap();
                std::fs::write(
                    prefix.with_extension("handles"),
                    artifact.initial_handle_plan(),
                )
                .unwrap();
                std::fs::write(
                    prefix.with_extension("provenance"),
                    artifact.build_provenance_attestation(),
                )
                .unwrap();
                let bulk = artifact.source_bulk_profile();
                let facts = format!(
                    "role={}\ndependency_mask={}\nready={:02x?}\npackage_revision={:02x?}\nimage_object={}\nhandle_count={}\nsource_mappings={:?}\nbulk_profile={}\nbulk_owner_mapping={}\nbulk_pages={}\nbulk_mode={:?}\nlaunch_timeout_ticks={}\n",
                    profile.root_role_id,
                    profile.direct_dependency_mask,
                    profile.ready_contract_digest,
                    profile.package_revision_digest,
                    RootImagePlanView::parse(artifact.plan()).unwrap().header().root_image_bytes_object,
                    profile.initial_handle_count,
                    artifact.entropy_mapping_indices(),
                    bulk.profile_key.raw(),
                    bulk.owner_mapping_index,
                    bulk.page_count,
                    bulk.mode,
                    profile.launch_timeout_ticks,
                );
                std::fs::write(prefix.with_extension("facts"), facts).unwrap();
            }
        }
    }
}
