//! Host-only canonical BootServiceSet root-plan v3 encoders.
//!
//! These functions serialize already-selected root image, execution-context and initial-handle
//! requirements, then immediately pass the result through the shared authority-free decoder.
//! They do not choose root roles, workspace identities, grants, package revisions or policy.

use shared::{
    boot_root::{
        BootExecutionContextPlan, BootRootPlanError, InitialHandleIntent, InitialHandlePlanView,
        RootImageMappingKind, RootImagePlanView, BOOT_EXECUTION_CONTEXT_BYTES,
        BOOT_EXECUTION_CONTEXT_FLAG_SYSTEM_ROOT, BOOT_EXECUTION_CONTEXT_MAGIC,
        BOOT_EXECUTION_CONTEXT_VERSION, INITIAL_HANDLE_PLAN_HEADER_BYTES,
        INITIAL_HANDLE_PLAN_MAGIC, INITIAL_HANDLE_PLAN_VERSION, INITIAL_HANDLE_RECORD_BYTES,
        MAX_INITIAL_HANDLE_ENTRIES, MAX_ROOT_IMAGE_MAPPINGS, ROOT_IMAGE_FLAG_WIRED_ONLY,
        ROOT_IMAGE_MAPPING_BYTES, ROOT_IMAGE_PLAN_HEADER_BYTES, ROOT_IMAGE_PLAN_MAGIC,
        ROOT_IMAGE_PLAN_VERSION,
    },
    bootstrap_catalog::CatalogBinding,
    kernel_abi::{ExecutionClass, TrapAbiClass},
    memory_security::MemorySecurityClass,
    startup_abi::{
        EntryContractId, StartupDataView, STARTUP_ABI_REVISION, STARTUP_ARG_RECORD_BYTES,
        STARTUP_DATA_FLAG_NO_ENVIRONMENT, STARTUP_DATA_HEADER_BYTES, STARTUP_DATA_MAGIC,
        STARTUP_PROVISIONING_KIND_ASSEMBLER, STARTUP_PROVISIONING_KIND_PACKAGE,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootImageMappingSpec {
    pub kind: RootImageMappingKind,
    pub security_class: MemorySecurityClass,
    pub read: bool,
    pub write: bool,
    pub execute: bool,
    pub placement_group: u32,
    pub relative_offset: u64,
    pub memory_bytes: u64,
    pub alignment: u64,
    pub source_offset: u64,
    pub source_bytes: u64,
    pub guard_low_bytes: u64,
    pub guard_high_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootImagePlanSpec {
    pub kernel_abi_revision: u32,
    pub trap_abi_class: TrapAbiClass,
    pub startup_abi_revision: u16,
    pub loader_policy_revision: u32,
    pub root_image_bytes_object: u32,
    pub entry_mapping_index: u32,
    pub stack_mapping_index: u32,
    pub tls_mapping_index: u32,
    pub entry_offset: u64,
    pub initial_sp_top_offset: u64,
    pub tls_offset: u64,
    pub startup_mapping_index: u32,
    pub env_mapping_index: u32,
    pub startup_data_offset: u32,
    pub startup_data_bytes: u32,
    pub package_revision_digest: [u8; 32],
    pub mappings: Vec<RootImageMappingSpec>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BootRootEncodeError {
    SizeOverflow,
    Decode(BootRootPlanError),
}

/// Encode the only StartupData shape accepted by the headless C3 BootServiceSet roots.
/// Revision 2 with an explicit absent provisioning region; argv_count remains 0.
pub fn encode_no_environment_startup_data(
    entry_contract: EntryContractId,
) -> Result<Vec<u8>, BootRootEncodeError> {
    encode_no_environment_startup_data_with_provisioning(entry_contract, &[], 0, &[])
}

/// M1 PM's one machine-approved local-roster argument. The argument is data in RootImageBytes;
/// the local bundle digest and machine profile approve it before the PM process can run.
pub fn encode_m1_pm_startup_data(system: bool) -> Result<Vec<u8>, BootRootEncodeError> {
    let argument = if system {
        shared::system_boot::M1_PM_SYSTEM_ARGUMENT
    } else {
        shared::system_boot::M1_PM_NORMAL_ARGUMENT
    };
    let payload_offset = STARTUP_DATA_HEADER_BYTES + STARTUP_ARG_RECORD_BYTES;
    let total_bytes = payload_offset + argument.len();
    let mut bytes = vec![0u8; total_bytes];
    bytes[0..8].copy_from_slice(&STARTUP_DATA_MAGIC);
    put_u16(&mut bytes, 8, STARTUP_ABI_REVISION);
    put_u16(&mut bytes, 10, STARTUP_DATA_HEADER_BYTES as u16);
    put_u32(&mut bytes, 12, STARTUP_DATA_FLAG_NO_ENVIRONMENT);
    put_u32(&mut bytes, 16, total_bytes as u32);
    put_u32(&mut bytes, 20, 1);
    put_u16(&mut bytes, 24, STARTUP_ARG_RECORD_BYTES as u16);
    put_u32(&mut bytes, 28, STARTUP_DATA_HEADER_BYTES as u32);
    put_u32(&mut bytes, 32, payload_offset as u32);
    put_u32(&mut bytes, 36, argument.len() as u32);
    bytes[40..56].copy_from_slice(&shared::system_boot::PM_ENTRY_CONTRACT_ID.bytes());
    put_u32(&mut bytes, STARTUP_DATA_HEADER_BYTES, payload_offset as u32);
    put_u32(
        &mut bytes,
        STARTUP_DATA_HEADER_BYTES + 4,
        argument.len() as u32,
    );
    bytes[payload_offset..].copy_from_slice(argument.as_bytes());
    StartupDataView::parse(&bytes)
        .map_err(|_| BootRootEncodeError::Decode(BootRootPlanError::InvalidStartupData))?;
    Ok(bytes)
}

/// Package BootRoot selector: CatalogBinding followed by the provenance-trust preimage.
pub fn encode_package_boot_provisioning_startup_data(
    entry_contract: EntryContractId,
    binding: CatalogBinding,
    provenance_trust_preimage: &[u8],
) -> Result<Vec<u8>, BootRootEncodeError> {
    let mut payload = binding.to_bytes().to_vec();
    payload.extend_from_slice(provenance_trust_preimage);
    encode_no_environment_startup_data_with_provisioning(
        entry_contract,
        &[],
        STARTUP_PROVISIONING_KIND_PACKAGE,
        &payload,
    )
}

/// Assembler input: catalog binding, optional exact source, optional initial Selection ObjectId,
/// then the same complete current provenance policy supplied independently to Package.
pub fn encode_assembler_boot_provisioning_startup_data(
    entry_contract: EntryContractId,
    binding: CatalogBinding,
    provenance_trust_preimage: &[u8],
) -> Result<Vec<u8>, BootRootEncodeError> {
    encode_assembler_boot_provisioning_with_source(
        entry_contract,
        binding,
        None,
        None,
        &[],
        provenance_trust_preimage,
    )
}

pub fn encode_assembler_boot_provisioning_with_source(
    entry_contract: EntryContractId,
    binding: CatalogBinding,
    source: Option<shared::boot_native_source::BootNativeSourceSelection>,
    initial_selection: Option<shared::startup_abi::InitialBlueprintSelectionObjectId>,
    arguments: &[&str],
    provenance_trust_preimage: &[u8],
) -> Result<Vec<u8>, BootRootEncodeError> {
    let mut payload = binding.to_bytes().to_vec();
    payload.extend_from_slice(
        &source
            .map(|s| s.to_bytes())
            .unwrap_or([0; shared::boot_native_source::BYTES]),
    );
    payload.extend_from_slice(
        &initial_selection
            .map(|id| id.bytes())
            .unwrap_or([0; shared::startup_abi::INITIAL_BLUEPRINT_SELECTION_OBJECT_ID_BYTES]),
    );
    payload.extend_from_slice(provenance_trust_preimage);
    encode_no_environment_startup_data_with_provisioning(
        entry_contract,
        arguments,
        STARTUP_PROVISIONING_KIND_ASSEMBLER,
        &payload,
    )
}

/// MM independently approves the canonical package inputs under its own startup kind.
pub fn encode_mm_boot_provisioning_with_source(
    entry_contract: EntryContractId,
    binding: CatalogBinding,
    source: Option<shared::boot_native_source::BootNativeSourceSelection>,
    provenance_trust_preimage: &[u8],
) -> Result<Vec<u8>, BootRootEncodeError> {
    let mut payload = binding.to_bytes().to_vec();
    payload.extend_from_slice(
        &source
            .map(|s| s.to_bytes())
            .unwrap_or([0; shared::boot_native_source::BYTES]),
    );
    payload.extend_from_slice(provenance_trust_preimage);
    encode_no_environment_startup_data_with_provisioning(
        entry_contract,
        &[],
        shared::startup_abi::STARTUP_PROVISIONING_KIND_MM,
        &payload,
    )
}

/// Canonical public trust input shared by the Package and Assembler root builders.
pub(crate) fn encode_provenance_trust_preimage(
    epoch: u64,
    keys: &[shared::build_provenance::TrustedProvenanceKey],
) -> Result<Vec<u8>, BootRootEncodeError> {
    if epoch == 0
        || keys.is_empty()
        || keys.len() > shared::build_provenance::MAX_TRUSTED_PROVENANCE_KEYS
        || keys
            .windows(2)
            .any(|pair| pair[0].key_id() >= pair[1].key_id())
    {
        return Err(BootRootEncodeError::Decode(
            BootRootPlanError::InvalidStartupData,
        ));
    }
    let mut bytes = vec![0u8; 16 + keys.len() * 64];
    bytes[..8].copy_from_slice(&epoch.to_le_bytes());
    bytes[8..12].copy_from_slice(&(keys.len() as u32).to_le_bytes());
    for (key, row) in keys.iter().zip(bytes[16..].chunks_exact_mut(64)) {
        row[..32].copy_from_slice(&key.key_id());
        row[32..].copy_from_slice(&key.public_key());
    }
    Ok(bytes)
}

fn encode_no_environment_startup_data_with_provisioning(
    entry_contract: EntryContractId,
    arguments: &[&str],
    provisioning_kind: u32,
    payload: &[u8],
) -> Result<Vec<u8>, BootRootEncodeError> {
    let startup_bytes = shared::startup_abi::no_environment_startup_bytes(arguments)
        .map_err(|_| BootRootEncodeError::Decode(BootRootPlanError::InvalidStartupData))?;
    let total_bytes = startup_bytes
        .checked_add(payload.len())
        .ok_or(BootRootEncodeError::SizeOverflow)?;
    if total_bytes > shared::boot_root::ROOT_PAGE_BYTES as usize {
        return Err(BootRootEncodeError::Decode(BootRootPlanError::InvalidStartupData));
    }
    let mut bytes = vec![0u8; total_bytes];
    shared::startup_abi::encode_no_environment_arguments(entry_contract, arguments, &mut bytes)
        .map_err(|_| BootRootEncodeError::Decode(BootRootPlanError::InvalidStartupData))?;
    put_u32(&mut bytes, 16, total_bytes as u32);
    if provisioning_kind == 0 {
        if !payload.is_empty() {
            return Err(BootRootEncodeError::Decode(
                BootRootPlanError::InvalidStartupData,
            ));
        }
    } else {
        let length = u16::try_from(payload.len()).map_err(|_| BootRootEncodeError::SizeOverflow)?;
        put_u32(&mut bytes, 120, provisioning_kind);
        put_u16(&mut bytes, 124, startup_bytes as u16);
        put_u16(&mut bytes, 126, length);
        bytes[startup_bytes..].copy_from_slice(payload);
    }
    StartupDataView::parse(&bytes)
        .map_err(|_| BootRootEncodeError::Decode(BootRootPlanError::InvalidStartupData))?;
    Ok(bytes)
}

/// Encode one fully Wired Native RV64 root image plan.
///
/// `placement_group_count` is derived from the canonical ordered mapping list. It is not a second
/// caller-controlled value that could disagree with the records.
pub fn encode_root_image_plan(spec: &RootImagePlanSpec) -> Result<Vec<u8>, BootRootEncodeError> {
    if spec.mappings.len() > MAX_ROOT_IMAGE_MAPPINGS {
        return Err(BootRootEncodeError::Decode(
            BootRootPlanError::CapacityExceeded,
        ));
    }
    let mapping_bytes = spec
        .mappings
        .len()
        .checked_mul(ROOT_IMAGE_MAPPING_BYTES)
        .ok_or(BootRootEncodeError::SizeOverflow)?;
    let plan_bytes = ROOT_IMAGE_PLAN_HEADER_BYTES
        .checked_add(mapping_bytes)
        .ok_or(BootRootEncodeError::SizeOverflow)?;
    let mapping_count =
        u32::try_from(spec.mappings.len()).map_err(|_| BootRootEncodeError::SizeOverflow)?;
    let placement_group_count = spec
        .mappings
        .last()
        .and_then(|mapping| mapping.placement_group.checked_add(1))
        .ok_or(BootRootEncodeError::Decode(
            BootRootPlanError::InvalidPlacementOrder,
        ))?;

    let mut bytes = vec![0u8; plan_bytes];
    bytes[0..8].copy_from_slice(&ROOT_IMAGE_PLAN_MAGIC);
    put_u16(&mut bytes, 8, ROOT_IMAGE_PLAN_VERSION);
    put_u16(&mut bytes, 10, ROOT_IMAGE_PLAN_HEADER_BYTES as u16);
    put_u32(&mut bytes, 12, ROOT_IMAGE_FLAG_WIRED_ONLY);
    put_u16(&mut bytes, 16, ROOT_IMAGE_MAPPING_BYTES as u16);
    put_u16(&mut bytes, 18, ExecutionClass::NativeRv64Integer as u16);
    put_u32(&mut bytes, 20, spec.kernel_abi_revision);
    put_u16(&mut bytes, 24, spec.trap_abi_class as u16);
    put_u16(&mut bytes, 26, spec.startup_abi_revision);
    put_u32(&mut bytes, 28, spec.loader_policy_revision);
    put_u32(&mut bytes, 32, mapping_count);
    put_u32(&mut bytes, 36, spec.root_image_bytes_object);
    put_u32(&mut bytes, 40, spec.entry_mapping_index);
    put_u32(&mut bytes, 44, spec.stack_mapping_index);
    put_u32(&mut bytes, 48, spec.tls_mapping_index);
    put_u32(&mut bytes, 52, placement_group_count);
    put_u64(&mut bytes, 56, spec.entry_offset);
    put_u64(&mut bytes, 64, spec.initial_sp_top_offset);
    put_u64(&mut bytes, 72, spec.tls_offset);
    bytes[80..112].copy_from_slice(&spec.package_revision_digest);
    put_u32(&mut bytes, 112, spec.startup_mapping_index);
    put_u32(&mut bytes, 116, spec.env_mapping_index);
    put_u32(&mut bytes, 120, spec.startup_data_offset);
    put_u32(&mut bytes, 124, spec.startup_data_bytes);

    for (index, mapping) in spec.mappings.iter().enumerate() {
        let offset = ROOT_IMAGE_PLAN_HEADER_BYTES + index * ROOT_IMAGE_MAPPING_BYTES;
        let permissions = u16::from(mapping.read)
            | (u16::from(mapping.write) << 1)
            | (u16::from(mapping.execute) << 2)
            | (u16::from(mapping.security_class.raw()) << 8);
        put_u16(&mut bytes, offset, mapping.kind as u16);
        put_u16(&mut bytes, offset + 2, permissions);
        put_u32(&mut bytes, offset + 4, mapping.placement_group);
        put_u64(&mut bytes, offset + 8, mapping.relative_offset);
        put_u64(&mut bytes, offset + 16, mapping.memory_bytes);
        put_u64(&mut bytes, offset + 24, mapping.alignment);
        put_u64(&mut bytes, offset + 32, mapping.source_offset);
        put_u64(&mut bytes, offset + 40, mapping.source_bytes);
        put_u64(&mut bytes, offset + 48, mapping.guard_low_bytes);
        put_u64(&mut bytes, offset + 56, mapping.guard_high_bytes);
    }

    RootImagePlanView::parse(&bytes).map_err(BootRootEncodeError::Decode)?;
    Ok(bytes)
}

pub fn encode_execution_context(
    plan: BootExecutionContextPlan,
) -> Result<Vec<u8>, BootRootEncodeError> {
    let mut bytes = vec![0u8; BOOT_EXECUTION_CONTEXT_BYTES];
    bytes[0..8].copy_from_slice(&BOOT_EXECUTION_CONTEXT_MAGIC);
    put_u16(&mut bytes, 8, BOOT_EXECUTION_CONTEXT_VERSION);
    put_u16(&mut bytes, 10, BOOT_EXECUTION_CONTEXT_BYTES as u16);
    put_u32(&mut bytes, 12, BOOT_EXECUTION_CONTEXT_FLAG_SYSTEM_ROOT);
    put_u64(&mut bytes, 16, plan.root_role_id);
    put_u64(&mut bytes, 24, plan.system_workspace_id);
    put_u32(&mut bytes, 32, plan.workspace_generation);
    put_u32(&mut bytes, 36, plan.identity_policy_revision);
    put_u32(&mut bytes, 40, plan.charge_policy_revision);
    bytes[48..80].copy_from_slice(&plan.package_revision_digest);
    BootExecutionContextPlan::parse(&bytes).map_err(BootRootEncodeError::Decode)?;
    Ok(bytes)
}

pub fn encode_initial_handle_plan(
    grant_policy_revision: u32,
    intents: &[InitialHandleIntent],
) -> Result<Vec<u8>, BootRootEncodeError> {
    if intents.len() > MAX_INITIAL_HANDLE_ENTRIES {
        return Err(BootRootEncodeError::Decode(
            BootRootPlanError::CapacityExceeded,
        ));
    }
    let records_bytes = intents
        .len()
        .checked_mul(INITIAL_HANDLE_RECORD_BYTES)
        .ok_or(BootRootEncodeError::SizeOverflow)?;
    let plan_bytes = INITIAL_HANDLE_PLAN_HEADER_BYTES
        .checked_add(records_bytes)
        .ok_or(BootRootEncodeError::SizeOverflow)?;
    let entry_count =
        u32::try_from(intents.len()).map_err(|_| BootRootEncodeError::SizeOverflow)?;

    let mut bytes = vec![0u8; plan_bytes];
    bytes[0..8].copy_from_slice(&INITIAL_HANDLE_PLAN_MAGIC);
    put_u16(&mut bytes, 8, INITIAL_HANDLE_PLAN_VERSION);
    put_u16(&mut bytes, 10, INITIAL_HANDLE_PLAN_HEADER_BYTES as u16);
    put_u16(&mut bytes, 16, INITIAL_HANDLE_RECORD_BYTES as u16);
    put_u32(&mut bytes, 20, entry_count);
    put_u32(&mut bytes, 24, grant_policy_revision);

    for (index, intent) in intents.iter().enumerate() {
        let offset = INITIAL_HANDLE_PLAN_HEADER_BYTES + index * INITIAL_HANDLE_RECORD_BYTES;
        put_u32(&mut bytes, offset, intent.target_slot);
        put_u16(&mut bytes, offset + 4, intent.source_kind as u16);
        put_u64(&mut bytes, offset + 8, intent.resource_key);
        put_u32(&mut bytes, offset + 16, intent.source_root_index);
        put_u32(&mut bytes, offset + 20, intent.interface_revision);
        put_u64(&mut bytes, offset + 24, intent.rights);
        put_u64(&mut bytes, offset + 32, intent.operation_budget);
        bytes[offset + 40] = intent.delegation_depth;
        put_u32(&mut bytes, offset + 44, intent.resource_units);
        put_u64(&mut bytes, offset + 48, intent.interface_id[0]);
        put_u64(&mut bytes, offset + 56, intent.interface_id[1]);
    }

    InitialHandlePlanView::parse(&bytes).map_err(BootRootEncodeError::Decode)?;
    Ok(bytes)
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

#[cfg(test)]
mod tests {
    use super::*;
    use shared::{
        boot_root::{
            BootHandleSourceKind, NO_MAPPING_INDEX, NO_ROOT_INDEX, ROOT_LOADER_POLICY_REVISION,
            ROOT_PAGE_BYTES, ROOT_STARTUP_ABI_REVISION,
        },
        kernel_abi::KERNEL_ABI_REVISION,
    };

    fn image_spec() -> RootImagePlanSpec {
        RootImagePlanSpec {
            kernel_abi_revision: KERNEL_ABI_REVISION,
            trap_abi_class: TrapAbiClass::ScriptOsNative,
            startup_abi_revision: ROOT_STARTUP_ABI_REVISION,
            loader_policy_revision: ROOT_LOADER_POLICY_REVISION,
            root_image_bytes_object: 3,
            entry_mapping_index: 0,
            stack_mapping_index: 2,
            tls_mapping_index: NO_MAPPING_INDEX,
            entry_offset: 2,
            initial_sp_top_offset: 0x3ff0,
            tls_offset: 0,
            startup_mapping_index: 1,
            env_mapping_index: NO_MAPPING_INDEX,
            startup_data_offset: 0,
            startup_data_bytes: 128,
            package_revision_digest: [0xA5; 32],
            mappings: vec![
                RootImageMappingSpec {
                    kind: RootImageMappingKind::SealedImage,
                    security_class: MemorySecurityClass::Ordinary,
                    read: true,
                    write: false,
                    execute: true,
                    placement_group: 0,
                    relative_offset: 0,
                    memory_bytes: 2 * ROOT_PAGE_BYTES,
                    alignment: ROOT_PAGE_BYTES,
                    source_offset: 0,
                    source_bytes: 2 * ROOT_PAGE_BYTES,
                    guard_low_bytes: 0,
                    guard_high_bytes: 0,
                },
                RootImageMappingSpec {
                    kind: RootImageMappingKind::SealedImage,
                    security_class: MemorySecurityClass::Ordinary,
                    read: true,
                    write: false,
                    execute: false,
                    placement_group: 1,
                    relative_offset: 0,
                    memory_bytes: ROOT_PAGE_BYTES,
                    alignment: ROOT_PAGE_BYTES,
                    source_offset: 2 * ROOT_PAGE_BYTES,
                    source_bytes: ROOT_PAGE_BYTES,
                    guard_low_bytes: 0,
                    guard_high_bytes: 0,
                },
                RootImageMappingSpec {
                    kind: RootImageMappingKind::Stack,
                    security_class: MemorySecurityClass::Ordinary,
                    read: true,
                    write: true,
                    execute: false,
                    placement_group: 2,
                    relative_offset: ROOT_PAGE_BYTES,
                    memory_bytes: 4 * ROOT_PAGE_BYTES,
                    alignment: ROOT_PAGE_BYTES,
                    source_offset: 0,
                    source_bytes: 0,
                    guard_low_bytes: ROOT_PAGE_BYTES,
                    guard_high_bytes: ROOT_PAGE_BYTES,
                },
            ],
        }
    }

    #[test]
    fn mm_provisioning_has_an_independent_role_decoder_and_original_inputs() {
        let binding = crate::qemu_virt_m1_c3::bootstrap_catalog_binding();
        let trust = encode_provenance_trust_preimage(
            crate::qemu_virt_m1_c3::PROVENANCE_TRUST_POLICY_EPOCH,
            &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
        )
        .unwrap();
        let bytes = encode_mm_boot_provisioning_with_source(
            shared::system_boot::MM_ENTRY_CONTRACT_ID,
            binding,
            None,
            &trust,
        )
        .unwrap();
        let view = StartupDataView::parse(&bytes).unwrap();
        let approved = view.mm_boot_provisioning().unwrap();
        assert_eq!(approved.binding(), binding);
        assert_eq!(approved.package_inputs().trust_roster(), &trust[16..]);
        assert_eq!(approved.source_selection(), None);
        let selection = crate::qemu_virt_m1_c3::m1_system_native_source_selection();
        let selected = encode_mm_boot_provisioning_with_source(
            shared::system_boot::MM_ENTRY_CONTRACT_ID,
            binding,
            Some(selection),
            &trust,
        )
        .unwrap();
        assert_eq!(
            StartupDataView::parse(&selected)
                .unwrap()
                .mm_boot_provisioning()
                .unwrap()
                .source_selection(),
            Some(selection)
        );
        assert!(view.assembler_boot_provisioning().is_err());
        assert!(view.package_boot_provisioning().is_err());
        assert!(view.require_absent_provisioning().is_err());
    }

    #[test]
    fn all_three_root_objects_round_trip_through_the_shared_decoder() {
        let image = encode_root_image_plan(&image_spec()).unwrap();
        let image = RootImagePlanView::parse(&image).unwrap();
        assert_eq!(image.expected_image_bytes(), 3 * ROOT_PAGE_BYTES);
        assert_eq!(image.header().placement_group_count, 3);

        let context = BootExecutionContextPlan {
            root_role_id: 7,
            system_workspace_id: 9,
            workspace_generation: 1,
            identity_policy_revision: 2,
            charge_policy_revision: 3,
            package_revision_digest: [0xA5; 32],
        };
        let encoded = encode_execution_context(context).unwrap();
        assert_eq!(BootExecutionContextPlan::parse(&encoded).unwrap(), context);

        let process_self = InitialHandleIntent {
            target_slot: 0,
            source_kind: BootHandleSourceKind::ProcessSelf,
            resource_key: 0,
            source_root_index: NO_ROOT_INDEX,
            interface_revision: shared::kernel_abi::PROCESS_SELF_INTERFACE_REVISION,
            rights: shared::kernel_abi::PROCESS_KNOWN_RIGHTS,
            operation_budget: 1,
            delegation_depth: 0,
            resource_units: 0,
            interface_id: shared::kernel_abi::PROCESS_SELF_INTERFACE_ID,
        };
        let encoded = encode_initial_handle_plan(1, &[process_self]).unwrap();
        let handles = InitialHandlePlanView::parse(&encoded).unwrap();
        assert_eq!(handles.header().entry_count, 1);
        assert_eq!(handles.intent(0).unwrap(), process_self);
    }

    #[test]
    fn invalid_mapping_or_handle_order_produces_no_artifact() {
        let mut wx = image_spec();
        wx.mappings[0].write = true;
        assert_eq!(
            encode_root_image_plan(&wx),
            Err(BootRootEncodeError::Decode(
                BootRootPlanError::InvalidMapping
            ))
        );

        let intent = InitialHandleIntent {
            target_slot: 1,
            source_kind: BootHandleSourceKind::BootMemoryHandoff,
            resource_key: 0,
            source_root_index: NO_ROOT_INDEX,
            interface_revision: 0,
            rights: 0,
            operation_budget: 0,
            delegation_depth: 0,
            resource_units: 0,
            interface_id: [0, 0],
        };
        assert_eq!(
            encode_initial_handle_plan(1, &[intent, intent]),
            Err(BootRootEncodeError::Decode(
                BootRootPlanError::InvalidHandleOrder
            ))
        );
    }

    fn test_entry() -> EntryContractId {
        EntryContractId::new(*b"SOS.PKG.BOOT.v1!").unwrap()
    }

    fn test_binding() -> CatalogBinding {
        CatalogBinding::new([1; 32], [2; 32], 146, [3; 32]).unwrap()
    }

    fn test_policy_preimage() -> Vec<u8> {
        let mut bytes = vec![0u8; 16 + 64];
        bytes[..8].copy_from_slice(&7u64.to_le_bytes());
        bytes[8..12].copy_from_slice(&1u32.to_le_bytes());
        bytes[16..48].fill(0x11);
        bytes[48..80].fill(0x22);
        bytes
    }

    #[test]
    fn c3_startup_data_is_revision_two_with_absent_provisioning() {
        let bytes = encode_no_environment_startup_data(test_entry()).unwrap();
        let view = StartupDataView::parse(&bytes).unwrap();
        assert_eq!(view.header().argv_count, 0);
        view.require_absent_provisioning().unwrap();
        assert_eq!(
            encode_package_boot_provisioning_startup_data(test_entry(), test_binding(), &[])
                .unwrap_err(),
            BootRootEncodeError::Decode(BootRootPlanError::InvalidStartupData)
        );
    }

    #[test]
    fn package_and_assembler_startup_data_carry_typed_selectors() {
        let binding = test_binding();
        let package = encode_package_boot_provisioning_startup_data(
            test_entry(),
            binding,
            &test_policy_preimage(),
        )
        .unwrap();
        let view = StartupDataView::parse(&package).unwrap();
        let provisioned = view.package_boot_provisioning().unwrap();
        assert_eq!(provisioned.binding(), binding);
        assert_eq!(provisioned.trust_policy_epoch(), 7);

        let assembler = encode_assembler_boot_provisioning_startup_data(
            test_entry(),
            binding,
            &test_policy_preimage(),
        )
        .unwrap();
        assert_eq!(
            StartupDataView::parse(&assembler)
                .unwrap()
                .assembler_boot_provisioning()
                .unwrap()
                .binding(),
            binding
        );

        let selection_id =
            shared::startup_abi::InitialBlueprintSelectionObjectId::new([0x5a; 32]).unwrap();
        let source = crate::qemu_virt_m1_c3::m1_system_native_source_selection();
        let selected = encode_assembler_boot_provisioning_with_source(
            test_entry(),
            binding,
            Some(source),
            Some(selection_id),
            &[],
            &test_policy_preimage(),
        )
        .unwrap();
        let approved = StartupDataView::parse(&selected)
            .unwrap()
            .assembler_boot_provisioning()
            .unwrap();
        assert_eq!(approved.source_selection(), Some(source));
        assert_eq!(approved.initial_selection_object_id(), Some(selection_id));
    }
}
