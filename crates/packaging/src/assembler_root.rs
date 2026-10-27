//! Offline assembler artifact construction using the original boot objects and machine inputs.
//! The complete machine generation supplies runtime admission; this producer publishes none.

use shared::{
    boot_bundle::{boot_object_digest, BootObjectKind},
    boot_policy::{
        M1AssemblerRootBuildProfile, M1RawStoreCaller, M1RawStoreRootBuildProfile,
        MachineBootRootProfile, MachineBulkBufferWindowProfile, MachineInitialHandlePolicy,
    },
    boot_root::{
        BootExecutionContextPlan, InitialHandlePlanView, RootImagePlanView,
        ROOT_LOADER_POLICY_REVISION, ROOT_PAGE_BYTES, ROOT_STARTUP_ABI_REVISION,
    },
    bootstrap_catalog::CatalogBinding,
    build_provenance::{BuildProvenanceView, TrustedProvenanceKey, BUILD_PROVENANCE_BYTES},
    kernel_abi::{ExecutionClass, TrapAbiClass, KERNEL_ABI_REVISION},
    startup_abi::{EntryContractId, InitialBlueprintSelectionObjectId, StartupEnvironment},
    system_boot::{
        assembler_ready_contract_digest, m1_assembler_ready_contract_digest,
        ASSEMBLER_ENTRY_CONTRACT_ID, ASSEMBLER_GRANT_POLICY_REVISION,
        ASSEMBLER_INITIAL_HANDLE_COUNT, ASSEMBLER_ROOT_INDEX, ASSEMBLER_START_AFTER_MASK,
        C3_AUDIT_ROOT_INDEX, QEMU_VIRT_M1_ROOT_ROLE_IDS,
    },
};

use crate::{
    boot_root::{
        encode_assembler_boot_provisioning_with_source, encode_execution_context,
        encode_initial_handle_plan, encode_provenance_trust_preimage, BootRootEncodeError,
    },
    qemu_virt_m1_c3 as machine,
    root_elf::{build_assembler_root_elf_artifact, AssemblerRootElfBuildPolicy, RootElfBuildError},
    system_root_package::{
        build_provenance_attestation, system_root_package_revision_digest,
        SystemRootBuildProvenance, SystemRootPackageBuildError,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssemblerRootBuildPolicy {
    pub root_image_bytes_object: u32,
    pub stack_bytes: u64,
    pub system_workspace_id: u64,
    pub workspace_generation: u32,
    pub identity_policy_revision: u32,
    pub charge_policy_revision: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssemblerRootArtifact {
    package_revision_digest: [u8; 32],
    ready_contract_digest: [u8; 32],
    start_after_mask: u16,
    m1_build_profile: Option<M1AssemblerRootBuildProfile>,
    initial_selection: Option<InitialBlueprintSelectionObjectId>,
    plan: Vec<u8>,
    image: Vec<u8>,
    execution_context: Vec<u8>,
    initial_handle_plan: Vec<u8>,
    build_provenance_attestation: [u8; BUILD_PROVENANCE_BYTES],
    machine_handles:
        [MachineInitialHandlePolicy; shared::system_boot::M1_ASSEMBLER_MAX_INITIAL_HANDLE_COUNT],
    bulk_profiles: Vec<MachineBulkBufferWindowProfile>,
    mapping_indices: [u32; 2],
    catalog_binding: CatalogBinding,
    provenance_trust_preimage: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssemblerRootBuildError {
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

impl From<RootElfBuildError> for AssemblerRootBuildError {
    fn from(value: RootElfBuildError) -> Self {
        Self::Root(value)
    }
}
impl From<BootRootEncodeError> for AssemblerRootBuildError {
    fn from(value: BootRootEncodeError) -> Self {
        Self::Encode(value)
    }
}
impl From<SystemRootPackageBuildError> for AssemblerRootBuildError {
    fn from(value: SystemRootPackageBuildError) -> Self {
        Self::Package(value)
    }
}

/// Build one independently reviewable root. Role, grants, Ready, publication and bulk policy
/// come from the machine contract; only artifact placement and workspace metadata are supplied.
pub fn build_assembler_root_artifact(
    elf: &[u8],
    policy: AssemblerRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
    catalog: CatalogBinding,
    provenance_keys: &[TrustedProvenanceKey],
) -> Result<AssemblerRootArtifact, AssemblerRootBuildError> {
    build_assembler_root_objects(
        elf,
        policy,
        provenance,
        catalog,
        provenance_keys,
        None,
        &[],
        None,
    )
}

/// Build the SYSTEM preparation seed at local index 8/object 35 from the same checked
/// pre-ELF input as RawStore and Package. Final machine admission and grants remain joint.
pub fn build_m1_system_assembler_root_artifact(
    elf: &[u8],
    policy: AssemblerRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
    catalog: CatalogBinding,
    provenance_keys: &[TrustedProvenanceKey],
    profile: M1RawStoreRootBuildProfile,
) -> Result<AssemblerRootArtifact, AssemblerRootBuildError> {
    let role = profile
        .boot_binding(M1RawStoreCaller::SystemAssembler)
        .unwrap()
        .root_role_id;
    let profile = M1AssemblerRootBuildProfile::new(profile, true, role)
        .ok_or(AssemblerRootBuildError::InvalidPolicy)?;
    build_m1_assembler_root_artifact(
        elf,
        policy,
        provenance,
        catalog,
        provenance_keys,
        profile,
        &[],
        None,
    )
}

/// Produce one SYSTEM or NORMAL preparation seed from explicit pre-kernel machine input.
/// NORMAL imports are values here; actual local handles/admission remain the kernel's authority.
pub fn build_m1_assembler_root_artifact(
    elf: &[u8],
    policy: AssemblerRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
    catalog: CatalogBinding,
    provenance_keys: &[TrustedProvenanceKey],
    profile: M1AssemblerRootBuildProfile,
    arguments: &[&str],
    initial_selection: Option<InitialBlueprintSelectionObjectId>,
) -> Result<AssemblerRootArtifact, AssemblerRootBuildError> {
    let index = if profile.system() { 8 } else { 3 };
    if policy.root_image_bytes_object != index * 4 + 3
        || (initial_selection.is_some()
            && !(profile.system() && profile.source_selection().is_some()))
    {
        return Err(AssemblerRootBuildError::InvalidPolicy);
    }
    build_assembler_root_objects(
        elf,
        policy,
        provenance,
        catalog,
        provenance_keys,
        Some(profile),
        arguments,
        initial_selection,
    )
}

fn build_assembler_root_objects(
    elf: &[u8],
    policy: AssemblerRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
    catalog: CatalogBinding,
    provenance_keys: &[TrustedProvenanceKey],
    m1_profile: Option<M1AssemblerRootBuildProfile>,
    arguments: &[&str],
    initial_selection: Option<InitialBlueprintSelectionObjectId>,
) -> Result<AssemblerRootArtifact, AssemblerRootBuildError> {
    if policy.stack_bytes < ROOT_PAGE_BYTES
        || policy.stack_bytes % ROOT_PAGE_BYTES != 0
        || policy.system_workspace_id == 0
        || policy.workspace_generation == 0
        || policy.identity_policy_revision == 0
        || policy.charge_policy_revision == 0
    {
        return Err(AssemblerRootBuildError::InvalidPolicy);
    }
    let source = m1_profile.and_then(|profile| profile.source_selection());
    if !arguments.is_empty()
        && !m1_profile
            .is_some_and(|profile| profile.system() && profile.source_selection().is_some())
    {
        return Err(AssemblerRootBuildError::InvalidPolicy);
    }
    if source.is_some_and(|source| {
        source.workspace() != policy.system_workspace_id
            || source.workspace_generation() != policy.workspace_generation
    }) {
        return Err(AssemblerRootBuildError::InvalidPolicy);
    }
    let (root_role_id, ready_contract_digest, start_after_mask) = match m1_profile {
        Some(profile) => (
            profile.root_role_id(),
            m1_assembler_ready_contract_digest(profile),
            if profile.system() {
                shared::system_boot::M1_SYSTEM_ASSEMBLER_START_AFTER_MASK
            } else {
                1 << C3_AUDIT_ROOT_INDEX
            },
        ),
        None => (
            QEMU_VIRT_M1_ROOT_ROLE_IDS[ASSEMBLER_ROOT_INDEX],
            assembler_ready_contract_digest(),
            ASSEMBLER_START_AFTER_MASK,
        ),
    };
    let provenance_trust_preimage =
        encode_provenance_trust_preimage(provenance.trust_policy_epoch, provenance_keys)
            .map_err(|_| AssemblerRootBuildError::InvalidPolicy)?;
    let startup_data = encode_assembler_boot_provisioning_with_source(
        ASSEMBLER_ENTRY_CONTRACT_ID,
        catalog,
        source,
        initial_selection,
        arguments,
        &provenance_trust_preimage,
    )?;
    let package_revision_digest = system_root_package_revision_digest(
        elf,
        ASSEMBLER_ENTRY_CONTRACT_ID,
        ready_contract_digest,
    )?;
    let root = build_assembler_root_elf_artifact(
        elf,
        AssemblerRootElfBuildPolicy {
            root_image_bytes_object: policy.root_image_bytes_object,
            stack_bytes: policy.stack_bytes,
            package_revision_digest,
            entry_contract: ASSEMBLER_ENTRY_CONTRACT_ID,
        },
        &startup_data,
        m1_profile,
    )?;
    let mapping_indices = root
        .assembler_mapping_indices
        .ok_or(AssemblerRootBuildError::InvalidMapping)?;
    let mut bulk_profiles =
        machine::assembler_bulk_profiles(mapping_indices[0], mapping_indices[1])
            .ok_or(AssemblerRootBuildError::InvalidMachineProfile)?
            .to_vec();
    if m1_profile.is_some() {
        let ordinary = root
            .assembler_ordinary_mapping_index
            .ok_or(AssemblerRootBuildError::InvalidMapping)?;
        bulk_profiles.push(
            machine::assembler_ordinary_bulk_profile(ordinary)
                .ok_or(AssemblerRootBuildError::InvalidMachineProfile)?,
        );
    } else if root.assembler_ordinary_mapping_index.is_some() {
        return Err(AssemblerRootBuildError::InvalidMapping);
    }
    if m1_profile.is_some_and(|profile| !profile.system()) {
        let terminal = root
            .assembler_terminal_mapping_index
            .ok_or(AssemblerRootBuildError::InvalidMapping)?;
        bulk_profiles.push(
            machine::assembler_terminal_bulk_profile(terminal)
                .ok_or(AssemblerRootBuildError::InvalidMachineProfile)?,
        );
    } else if root.assembler_terminal_mapping_index.is_some() {
        return Err(AssemblerRootBuildError::InvalidMapping);
    }
    let initial_handle_plan = encode_initial_handle_plan(
        ASSEMBLER_GRANT_POLICY_REVISION,
        m1_profile.map_or(
            machine::ASSEMBLER_INITIAL_HANDLE_INTENTS.as_slice(),
            |profile| machine::m1_assembler_initial_handle_intents(profile.system()),
        ),
    )?;
    let machine_handles = machine::assembler_initial_handle_policies(
        boot_object_digest(BootObjectKind::InitialHandlePlan, &initial_handle_plan),
        m1_profile.is_none_or(|profile| profile.system()),
        m1_profile.map(|profile| {
            let original = machine::assembler_system_issuer_profile(
                policy.system_workspace_id,
                policy.workspace_generation,
                root_role_id,
            );
            if profile.system() {
                original
            } else {
                machine::assembler_normal_support_issuer_profile(
                    policy.system_workspace_id,
                    policy.workspace_generation,
                    root_role_id,
                    profile
                        .source_selection()
                        .expect("NORMAL support Source is independently approved")
                        .action()
                        .source_object_id,
                )
            }
        }),
    )
    .ok_or(AssemblerRootBuildError::InvalidMachineProfile)?;
    let execution_context = encode_execution_context(BootExecutionContextPlan {
        root_role_id,
        system_workspace_id: policy.system_workspace_id,
        workspace_generation: policy.workspace_generation,
        identity_policy_revision: policy.identity_policy_revision,
        charge_policy_revision: policy.charge_policy_revision,
        package_revision_digest,
    })?;
    let artifact = AssemblerRootArtifact {
        package_revision_digest,
        ready_contract_digest,
        start_after_mask,
        m1_build_profile: m1_profile,
        initial_selection,
        plan: root.plan,
        image: root.image,
        execution_context,
        initial_handle_plan,
        machine_handles,
        bulk_profiles,
        mapping_indices,
        catalog_binding: catalog,
        provenance_trust_preimage,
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

impl AssemblerRootArtifact {
    pub fn provenance_trust_epoch(&self) -> u64 {
        u64::from_le_bytes(self.provenance_trust_preimage[..8].try_into().unwrap())
    }
    pub fn trust_roster(&self) -> &[u8] {
        &self.provenance_trust_preimage[16..]
    }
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
        ASSEMBLER_ENTRY_CONTRACT_ID
    }
    pub fn ready_contract_digest(&self) -> [u8; 32] {
        self.ready_contract_digest
    }
    pub fn start_after_mask(&self) -> u16 {
        self.start_after_mask
    }
    /// Exact catalog and raw indices recovered from the ELF.
    pub fn mapping_indices(&self) -> [u32; 2] {
        self.mapping_indices
    }
    pub fn bulk_profiles(&self) -> &[MachineBulkBufferWindowProfile] {
        &self.bulk_profiles
    }
    pub fn catalog_binding(&self) -> CatalogBinding {
        self.catalog_binding
    }

    /// Recheck the original objects and borrow their facts. This does not authenticate a runtime
    /// generation; the bundle assembler still verifies provenance against its trusted roster.
    pub fn machine_boot_root_profile(
        &self,
    ) -> Result<MachineBootRootProfile<'_>, AssemblerRootBuildError> {
        if self.m1_build_profile.is_some() {
            return Err(AssemblerRootBuildError::InvalidMachineProfile);
        }
        self.machine_boot_root_profile_for(
            QEMU_VIRT_M1_ROOT_ROLE_IDS[ASSEMBLER_ROOT_INDEX],
            assembler_ready_contract_digest(),
            ASSEMBLER_START_AFTER_MASK,
            None,
            true,
        )
    }

    /// Recheck the complete local seed contract against the exact same checked build input.
    pub fn m1_system_machine_boot_root_profile(
        &self,
        profile: M1RawStoreRootBuildProfile,
    ) -> Result<MachineBootRootProfile<'_>, AssemblerRootBuildError> {
        let role = profile
            .boot_binding(M1RawStoreCaller::SystemAssembler)
            .unwrap()
            .root_role_id;
        let profile = M1AssemblerRootBuildProfile::new(profile, true, role)
            .ok_or(AssemblerRootBuildError::InvalidMachineProfile)?;
        self.m1_machine_boot_root_profile(profile)
    }

    pub fn m1_machine_boot_root_profile(
        &self,
        profile: M1AssemblerRootBuildProfile,
    ) -> Result<MachineBootRootProfile<'_>, AssemblerRootBuildError> {
        if self.m1_build_profile != Some(profile) {
            return Err(AssemblerRootBuildError::InvalidMachineProfile);
        }
        self.machine_boot_root_profile_for(
            profile.root_role_id(),
            m1_assembler_ready_contract_digest(profile),
            if profile.system() {
                shared::system_boot::M1_SYSTEM_ASSEMBLER_START_AFTER_MASK
            } else {
                1 << C3_AUDIT_ROOT_INDEX
            },
            Some(if profile.system() { 35 } else { 15 }),
            profile.system(),
        )
    }

    fn machine_boot_root_profile_for(
        &self,
        root_role_id: u64,
        ready_contract_digest: [u8; 32],
        start_after_mask: u16,
        image_object: Option<u32>,
        system: bool,
    ) -> Result<MachineBootRootProfile<'_>, AssemblerRootBuildError> {
        let plan = RootImagePlanView::parse(&self.plan)
            .map_err(|_| AssemblerRootBuildError::InvalidPlan)?;
        let context = BootExecutionContextPlan::parse(&self.execution_context)
            .map_err(|_| AssemblerRootBuildError::InvalidPlan)?;
        let handles = InitialHandlePlanView::parse(&self.initial_handle_plan)
            .map_err(|_| AssemblerRootBuildError::InvalidHandlePlan)?;
        let provenance = BuildProvenanceView::parse(&self.build_provenance_attestation)
            .map_err(|_| AssemblerRootBuildError::InvalidProvenance)?;
        let startup = plan
            .validate_image_bytes(
                image_object.unwrap_or(plan.header().root_image_bytes_object),
                &self.image,
            )
            .map_err(|_| AssemblerRootBuildError::InvalidPlan)?;
        if startup.header().entry_contract != ASSEMBLER_ENTRY_CONTRACT_ID
            || (startup.header().argv_count != 0
                && !self.m1_build_profile.is_some_and(|profile| {
                    profile.system() && profile.source_selection().is_some()
                }))
            || startup.header().environment != StartupEnvironment::NoEnvironment
        {
            return Err(AssemblerRootBuildError::InvalidPlan);
        }
        let provisioned = startup
            .assembler_boot_provisioning()
            .map_err(|_| AssemblerRootBuildError::InvalidPlan)?;
        let package = provisioned.package_inputs();
        if provisioned.binding() != self.catalog_binding
            || package.trust_policy_epoch().to_le_bytes() != self.provenance_trust_preimage[..8]
            || package.trust_roster() != &self.provenance_trust_preimage[16..]
            || provisioned.source_selection()
                != self.m1_build_profile.and_then(|p| p.source_selection())
            || provisioned.initial_selection_object_id() != self.initial_selection
            || provisioned.source_selection().is_some_and(|source| {
                source.workspace() != context.system_workspace_id
                    || source.workspace_generation() != context.workspace_generation
            })
        {
            return Err(AssemblerRootBuildError::InvalidPlan);
        }
        let [catalog, raw] = shared::system_boot::assembler_storage_mapping_indices(
            plan,
            self.mapping_indices[0],
            self.mapping_indices[1],
        )
        .ok_or(AssemblerRootBuildError::InvalidMapping)?;
        if [catalog, raw] != self.mapping_indices {
            return Err(AssemblerRootBuildError::InvalidMapping);
        }
        let mut expected_bulk = machine::assembler_bulk_profiles(catalog, raw)
            .ok_or(AssemblerRootBuildError::InvalidMachineProfile)?
            .to_vec();
        if self.m1_build_profile.is_some() {
            let ordinary = self
                .bulk_profiles
                .get(2)
                .ok_or(AssemblerRootBuildError::InvalidMapping)?;
            let index = ordinary.owner_mapping_index;
            if [catalog, raw].contains(&index)
                || !plan.boot_resident_window_mapping_matches(
                    index,
                    shared::system_boot::ASSEMBLER_ORDINARY_PAGE_COUNT,
                )
            {
                return Err(AssemblerRootBuildError::InvalidMapping);
            }
            expected_bulk.push(
                machine::assembler_ordinary_bulk_profile(index)
                    .ok_or(AssemblerRootBuildError::InvalidMachineProfile)?,
            );
        }
        if self
            .m1_build_profile
            .is_some_and(|profile| !profile.system())
        {
            let terminal = self
                .bulk_profiles
                .get(3)
                .ok_or(AssemblerRootBuildError::InvalidMapping)?;
            let index = terminal.owner_mapping_index;
            if self.bulk_profiles[..3]
                .iter()
                .any(|profile| profile.owner_mapping_index == index)
                || !plan.boot_resident_window_mapping_matches(
                    index,
                    shared::system_boot::ASSEMBLER_TERMINAL_PAGE_COUNT,
                )
            {
                return Err(AssemblerRootBuildError::InvalidMapping);
            }
            expected_bulk.push(
                machine::assembler_terminal_bulk_profile(index)
                    .ok_or(AssemblerRootBuildError::InvalidMachineProfile)?,
            );
        } else if self
            .m1_build_profile
            .is_some_and(|profile| profile.system())
            && self.bulk_profiles.len() != 3
        {
            return Err(AssemblerRootBuildError::InvalidMapping);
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
                != machine::assembler_initial_handle_policies(
                    initial_handle_plan_digest,
                    system,
                    self.m1_build_profile.map(|profile| {
                        let original = machine::assembler_system_issuer_profile(
                            context.system_workspace_id,
                            context.workspace_generation,
                            root_role_id,
                        );
                        if profile.system() {
                            original
                        } else {
                            machine::assembler_normal_support_issuer_profile(
                                context.system_workspace_id,
                                context.workspace_generation,
                                root_role_id,
                                profile
                                    .source_selection()
                                    .expect("approved NORMAL support Source")
                                    .action()
                                    .source_object_id,
                            )
                        }
                    }),
                )
            || self.bulk_profiles != expected_bulk
        {
            return Err(AssemblerRootBuildError::InvalidMachineProfile);
        }
        if handles.header().grant_policy_revision != ASSEMBLER_GRANT_POLICY_REVISION
            || handles.header().entry_count as usize
                != self
                    .m1_build_profile
                    .map_or(ASSEMBLER_INITIAL_HANDLE_COUNT, |profile| {
                        if profile.system() {
                            shared::system_boot::M1_SYSTEM_ASSEMBLER_INITIAL_HANDLE_COUNT
                        } else {
                            shared::system_boot::M1_NORMAL_ASSEMBLER_INITIAL_HANDLE_COUNT
                        }
                    })
        {
            return Err(AssemblerRootBuildError::InvalidHandlePlan);
        }
        for (index, expected) in self
            .m1_build_profile
            .map_or(
                machine::ASSEMBLER_INITIAL_HANDLE_INTENTS.as_slice(),
                |profile| machine::m1_assembler_initial_handle_intents(profile.system()),
            )
            .iter()
            .enumerate()
        {
            if handles
                .intent(index)
                .map_err(|_| AssemblerRootBuildError::InvalidHandlePlan)?
                != *expected
            {
                return Err(AssemblerRootBuildError::InvalidHandlePlan);
            }
        }
        if let Some(selection) = provisioned.source_selection() {
            for source in selection.named_grants() {
                let intent = handles
                    .intent_at_slot(source.source_slot)
                    .map_err(|_| AssemblerRootBuildError::InvalidHandlePlan)?;
                let matches = match source.kind {
                    shared::kernel_abi::HandleType::Clock => {
                        intent.source_kind
                            == shared::boot_root::BootHandleSourceKind::BootMonotonicClock
                    }
                    // The complete exact machine table/publications were checked above.
                    // NORMAL's approved SYSTEM peer seed is an imported Endpoint client.
                    shared::kernel_abi::HandleType::Endpoint => (intent.source_kind
                        == shared::boot_root::BootHandleSourceKind::EndpointClient
                        || (!system
                            && intent.source_kind
                                == shared::boot_root::BootHandleSourceKind::M1SystemEndpointClient))
                        && intent.interface_id == source.interface_id
                        && intent.interface_revision == source.interface_revision,
                    _ => false,
                };
                if !matches {
                    return Err(AssemblerRootBuildError::InvalidHandlePlan);
                }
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
            grant_policy_revision: ASSEMBLER_GRANT_POLICY_REVISION,
            initial_handle_count: handles.header().entry_count,
            launch_timeout_ticks: machine::SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS,
            layout_window_start: machine::C3_LAYOUT_WINDOW_START,
            layout_window_end: machine::C3_LAYOUT_WINDOW_END,
            max_stack_random_padding: machine::C3_MAX_STACK_RANDOM_PADDING,
            initial_handles: &self.machine_handles[..handles.header().entry_count as usize],
            driver_dma_windows: &[],
            bulk_buffer_windows: &self.bulk_profiles,
            entry_contract: self.entry_contract(),
        })
    }
}

#[cfg(test)]
#[path = "assembler_root_tests.rs"]
pub(crate) mod tests;
