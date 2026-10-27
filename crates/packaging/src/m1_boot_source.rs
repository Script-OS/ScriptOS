//! Host-only canonical M1 source encoder and signed slot-header preparer.
//!
//! The caller supplies the machine-approved policy, trusted roster, and signing key. These
//! helpers produce bytes only; they do not select a physical device or grant boot authority.

use ed25519_dalek::{Signer, SigningKey};
use shared::{
    boot_bundle::{
        boot_bundle_digest, boot_object_digest, BootBundleError, BootBundleView, BootObjectKind,
        MAX_BOOT_BUNDLE_BYTES,
    },
    boot_policy::{M1BootEntryRole, M1WorkspaceBootPolicyProfile, MachineHandlePublicationProfile},
    boot_root::{
        BootExecutionContextPlan, BootHandleSourceKind, InitialHandlePlanView, RootImagePlanView,
    },
    boot_slot::TrustedBootRoster,
    build_provenance::BuildProvenanceError,
    m1_boot_control::M1SourceIdentity,
    m1_boot_slot::{
        authenticate_m1_boot_slot_header, verify_m1_boot_slot_payload, M1BootSlotError,
        M1_BOOT_SLOT_HEADER_BLOCK_BYTES, M1_BOOT_SLOT_HEADER_BYTES, M1_BOOT_SLOT_MAGIC,
        M1_BOOT_SLOT_SIGNATURE_ALGORITHM_ED25519, M1_BOOT_SLOT_SOURCE_OFFSET, M1_BOOT_SLOT_VERSION,
    },
    m1_boot_source::{
        m1_boot_source_digest, M1BootSourceError, M1BootSourcePolicy,
        M1_BOOT_SOURCE_HEADER_BLOCK_BYTES, M1_BOOT_SOURCE_HEADER_BYTES, M1_BOOT_SOURCE_MAGIC,
        M1_BOOT_SOURCE_SLOT_OFFSET, M1_BOOT_SOURCE_VERSION,
    },
    machine_generation::MachineGenerationManifest,
    resource_policy::MemoryPageLimits,
    startup_abi::StartupDataView,
};

use crate::kernel_elf::{KernelElfArtifact, KernelElfBuildError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum M1BootSourceEncodeError {
    InnerBundle(BootBundleError),
    Source(M1BootSourceError),
    KernelArtifact(KernelElfBuildError),
    ApprovalMismatch,
    InvalidProvenanceCount {
        system: bool,
        expected: usize,
        actual: usize,
    },
    InvalidProvenance {
        system: bool,
        root_index: usize,
        error: BuildProvenanceError,
    },
    SizeOverflow,
    SourceCapacityExceeded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum M1SignedSlotPrepareError {
    Source(M1BootSourceError),
    Slot(M1BootSlotError),
    InvalidPhysicalSlot,
    InvalidPhysicalSlotGeneration,
    InvalidSigningKeyId,
    InvalidIdentity,
}

impl From<M1BootSourceError> for M1SignedSlotPrepareError {
    fn from(error: M1BootSourceError) -> Self {
        Self::Source(error)
    }
}

impl From<M1BootSlotError> for M1SignedSlotPrepareError {
    fn from(error: M1BootSlotError) -> Self {
        Self::Slot(error)
    }
}

/// Prepared host-side signed header and the exact identity to place in future control2 state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct M1SignedSlotPreparation {
    pub header: [u8; M1_BOOT_SLOT_HEADER_BLOCK_BYTES],
    pub identity: M1SourceIdentity,
}

/// Validate and sign exact canonical M1 source bytes for one caller-selected physical slot.
/// This prepares bytes only; it performs no disk I/O and does not grant boot authority.
pub fn prepare_m1_signed_slot(
    source_bytes: &[u8],
    policy: M1BootSourcePolicy,
    physical_slot_generation: u64,
    physical_slot: u8,
    signing: &SigningKey,
    signing_key_id: [u8; 32],
    roster: TrustedBootRoster<'_>,
) -> Result<M1SignedSlotPreparation, M1SignedSlotPrepareError> {
    if physical_slot > 1 {
        return Err(M1SignedSlotPrepareError::InvalidPhysicalSlot);
    }
    if physical_slot_generation == 0 {
        return Err(M1SignedSlotPrepareError::InvalidPhysicalSlotGeneration);
    }
    if signing_key_id.iter().all(|byte| *byte == 0) {
        return Err(M1SignedSlotPrepareError::InvalidSigningKeyId);
    }

    let source_digest = m1_boot_source_digest(source_bytes);
    let source_len = u64::try_from(source_bytes.len())
        .map_err(|_| M1SignedSlotPrepareError::Source(M1BootSourceError::SourceCapacityExceeded))?;
    let mut header = [0u8; M1_BOOT_SLOT_HEADER_BLOCK_BYTES];
    header[0..8].copy_from_slice(&M1_BOOT_SLOT_MAGIC);
    put_u16(&mut header, 8, M1_BOOT_SLOT_VERSION);
    put_u16(&mut header, 10, M1_BOOT_SLOT_HEADER_BYTES as u16);
    put_u16(&mut header, 12, M1_BOOT_SLOT_SIGNATURE_ALGORITHM_ED25519);
    put_u64(&mut header, 16, policy.protected_slot_bytes);
    put_u64(&mut header, 24, physical_slot_generation);
    put_u64(&mut header, 32, policy.generation_sequence);
    put_u64(&mut header, 40, M1_BOOT_SLOT_SOURCE_OFFSET);
    put_u64(&mut header, 48, source_len);
    header[64..96].copy_from_slice(&signing_key_id);
    header[96..128].copy_from_slice(&source_digest);
    let signature = signing.sign(&header[..128]);
    header[128..192].copy_from_slice(&signature.to_bytes());

    let authenticated =
        authenticate_m1_boot_slot_header(&header, policy.protected_slot_bytes, roster)?;
    verify_m1_boot_slot_payload(authenticated, source_bytes, policy)?;
    let identity = M1SourceIdentity::new(
        physical_slot,
        physical_slot_generation,
        policy.generation_sequence,
        source_len,
        source_digest,
    )
    .ok_or(M1SignedSlotPrepareError::InvalidIdentity)?;
    Ok(M1SignedSlotPreparation { header, identity })
}

impl From<BootBundleError> for M1BootSourceEncodeError {
    fn from(error: BootBundleError) -> Self {
        Self::InnerBundle(error)
    }
}

impl From<KernelElfBuildError> for M1BootSourceEncodeError {
    fn from(error: KernelElfBuildError) -> Self {
        Self::KernelArtifact(error)
    }
}

impl From<M1BootSourceError> for M1BootSourceEncodeError {
    fn from(error: M1BootSourceError) -> Self {
        Self::Source(error)
    }
}

/// Encode the canonical SYSTEM-then-normal source from the already-parsed local bundles.
///
/// `protected_slot_bytes` is the complete protected slot size, including the slot header block.
pub fn encode_m1_boot_source(
    system_bundle: &BootBundleView<'_>,
    normal_bundle: &BootBundleView<'_>,
    system_bundle_bytes: &[u8],
    normal_bundle_bytes: &[u8],
    generation_sequence: u64,
    topology_policy_digest: [u8; 32],
    system_workspace_id: u64,
    normal_workspace_id: u64,
    protected_slot_bytes: u64,
) -> Result<Vec<u8>, M1BootSourceEncodeError> {
    if system_bundle.header().generation_sequence != generation_sequence
        || normal_bundle.header().generation_sequence != generation_sequence
    {
        return Err(M1BootSourceEncodeError::Source(
            M1BootSourceError::GenerationMismatch,
        ));
    }
    if system_bundle_bytes.is_empty()
        || normal_bundle_bytes.is_empty()
        || system_bundle_bytes.len() > MAX_BOOT_BUNDLE_BYTES
        || normal_bundle_bytes.len() > MAX_BOOT_BUNDLE_BYTES
    {
        return Err(M1BootSourceEncodeError::Source(
            M1BootSourceError::BundleRangeInvalid,
        ));
    }

    let system_offset = M1_BOOT_SOURCE_HEADER_BLOCK_BYTES;
    let system_end = system_offset
        .checked_add(system_bundle_bytes.len())
        .ok_or(M1BootSourceEncodeError::SizeOverflow)?;
    let normal_offset = system_end
        .checked_add(M1_BOOT_SOURCE_HEADER_BLOCK_BYTES - 1)
        .ok_or(M1BootSourceEncodeError::SizeOverflow)?
        & !(M1_BOOT_SOURCE_HEADER_BLOCK_BYTES - 1);
    let source_bytes = normal_offset
        .checked_add(normal_bundle_bytes.len())
        .ok_or(M1BootSourceEncodeError::SizeOverflow)?;
    let source_bytes_u64 =
        u64::try_from(source_bytes).map_err(|_| M1BootSourceEncodeError::SizeOverflow)?;
    let slot_end = M1_BOOT_SOURCE_SLOT_OFFSET
        .checked_add(source_bytes_u64)
        .ok_or(M1BootSourceEncodeError::SizeOverflow)?;
    if protected_slot_bytes < M1_BOOT_SOURCE_SLOT_OFFSET || slot_end > protected_slot_bytes {
        return Err(M1BootSourceEncodeError::SourceCapacityExceeded);
    }

    let mut bytes = vec![0u8; source_bytes];
    bytes[0..8].copy_from_slice(&M1_BOOT_SOURCE_MAGIC);
    put_u16(&mut bytes, 8, M1_BOOT_SOURCE_VERSION);
    put_u16(&mut bytes, 10, M1_BOOT_SOURCE_HEADER_BYTES as u16);
    put_u64(&mut bytes, 16, source_bytes_u64);
    put_u64(&mut bytes, 24, generation_sequence);
    bytes[32..64].copy_from_slice(&topology_policy_digest);
    put_u64(&mut bytes, 64, system_workspace_id);
    put_u64(&mut bytes, 72, normal_workspace_id);
    put_u64(&mut bytes, 80, system_offset as u64);
    put_u64(
        &mut bytes,
        88,
        u64::try_from(system_bundle_bytes.len())
            .map_err(|_| M1BootSourceEncodeError::SizeOverflow)?,
    );
    bytes[96..128].copy_from_slice(&boot_bundle_digest(system_bundle_bytes));
    put_u64(&mut bytes, 128, normal_offset as u64);
    put_u64(
        &mut bytes,
        136,
        u64::try_from(normal_bundle_bytes.len())
            .map_err(|_| M1BootSourceEncodeError::SizeOverflow)?,
    );
    bytes[144..176].copy_from_slice(&boot_bundle_digest(normal_bundle_bytes));
    bytes[system_offset..system_end].copy_from_slice(system_bundle_bytes);
    bytes[normal_offset..source_bytes].copy_from_slice(normal_bundle_bytes);
    Ok(bytes)
}

/// Reconcile both complete local bundles, detached root provenance and approved kernel
/// artifacts with the same checked machine manifest that owns topology, trust and protected
/// slot capacity. Each bundle is parsed exactly once here and passed to every downstream check.
/// Attestations follow each VM's canonical local root order. Expected package revisions come
/// from the rechecked bundle/profile; signatures never select their own epoch or trust roster.
/// This host function grants no authority and leaves detached provenance outside source bytes.
#[allow(clippy::too_many_arguments)]
pub fn encode_approved_m1_boot_source(
    system_bundle_bytes: &[u8],
    normal_bundle_bytes: &[u8],
    system_provenance: &[&[u8]],
    normal_provenance: &[&[u8]],
    system_kernel: &KernelElfArtifact,
    normal_kernel: &KernelElfArtifact,
    manifest: MachineGenerationManifest<'_, '_>,
    generation_sequence: u64,
) -> Result<Vec<u8>, M1BootSourceEncodeError> {
    let policy = M1BootSourcePolicy::from_manifest(manifest, generation_sequence)
        .ok_or(M1BootSourceEncodeError::ApprovalMismatch)?;
    let topology = manifest
        .m1_boot_topology()
        .ok_or(M1BootSourceEncodeError::ApprovalMismatch)?;
    let system = topology.system();
    let normal = topology.normal();
    let system_bundle = BootBundleView::parse(system_bundle_bytes)?;
    let normal_bundle = BootBundleView::parse(normal_bundle_bytes)?;
    validate_approved_local_bundle_view(
        &system_bundle,
        system,
        system_kernel,
        generation_sequence,
    )?;
    validate_approved_local_bundle_view(
        &normal_bundle,
        normal,
        normal_kernel,
        generation_sequence,
    )?;
    validate_approved_peer_endpoint_imports(&system_bundle, &normal_bundle, topology)?;
    for (approved, attestations) in [(system, system_provenance), (normal, normal_provenance)] {
        let roots = approved.roots().roots();
        if attestations.len() != roots.len() {
            return Err(M1BootSourceEncodeError::InvalidProvenanceCount {
                system: approved.is_system(),
                expected: roots.len(),
                actual: attestations.len(),
            });
        }
        for (root_index, (root, attestation)) in roots.iter().zip(attestations).enumerate() {
            manifest
                .provenance_policy()
                .verify(attestation, root.package_revision_digest)
                .map_err(|error| M1BootSourceEncodeError::InvalidProvenance {
                    system: approved.is_system(),
                    root_index,
                    error,
                })?;
        }
    }
    for (bundle, approved) in [(&system_bundle, system), (&normal_bundle, normal)] {
        validate_manifest_boot_provisioning(bundle, approved, manifest)?;
    }
    encode_m1_boot_source(
        &system_bundle,
        &normal_bundle,
        system_bundle_bytes,
        normal_bundle_bytes,
        generation_sequence,
        policy.topology_policy_digest,
        policy.system_workspace_id,
        policy.normal_workspace_id,
        policy.protected_slot_bytes,
    )
}

/// Reconcile actual consumer selectors after local objects and detached signatures pass.
/// The independently provisioned Manifest remains the only expected Catalog and trust policy.
fn validate_manifest_boot_provisioning(
    bundle: &BootBundleView<'_>,
    approved: M1WorkspaceBootPolicyProfile<'_>,
    manifest: MachineGenerationManifest<'_, '_>,
) -> Result<(), M1BootSourceEncodeError> {
    use shared::{
        build_provenance::MAX_TRUSTED_PROVENANCE_KEYS,
        startup_abi::{STARTUP_PROVENANCE_TRUST_HEADER_BYTES, STARTUP_PROVENANCE_TRUST_KEY_BYTES},
    };
    let mismatch = || M1BootSourceEncodeError::ApprovalMismatch;
    let policy = manifest.provenance_policy();
    let mut expected = [0; STARTUP_PROVENANCE_TRUST_HEADER_BYTES
        + MAX_TRUSTED_PROVENANCE_KEYS * STARTUP_PROVENANCE_TRUST_KEY_BYTES];
    let len = policy
        .write_preimage_component(&mut expected)
        .map_err(|_| mismatch())?;
    for (index, role) in approved.roles().iter().copied().enumerate() {
        if !matches!(
            role,
            M1BootEntryRole::Package | M1BootEntryRole::Assembler | M1BootEntryRole::MemoryManager
        ) {
            continue;
        }
        let plan =
            RootImagePlanView::parse(bundle.object_bytes(index * 4)?).map_err(|_| mismatch())?;
        let startup = plan
            .validate_image_bytes((index * 4 + 3) as u32, bundle.object_bytes(index * 4 + 3)?)
            .map_err(|_| mismatch())?;
        let input = match role {
            M1BootEntryRole::Package => {
                let input = startup
                    .package_boot_provisioning()
                    .map_err(|_| mismatch())?;
                input
            }
            M1BootEntryRole::MemoryManager => {
                if startup.header().entry_contract != shared::system_boot::MM_ENTRY_CONTRACT_ID {
                    return Err(mismatch());
                }
                let input = startup.mm_boot_provisioning().map_err(|_| mismatch())?;
                // Bind the MM's independently supplied selection to the already approved
                // machine Assembler contract, never to the Assembler's emitted startup/image.
                if let Some(source) = input.source_selection() {
                    let assembler_index = approved
                        .roles()
                        .iter()
                        .position(|role| *role == M1BootEntryRole::Assembler)
                        .ok_or_else(mismatch)?;
                    let root = approved
                        .roots()
                        .root(assembler_index)
                        .ok_or_else(mismatch)?;
                    let mut profile = shared::boot_policy::M1AssemblerRootBuildProfile::new(
                        manifest
                            .m1_boot_topology()
                            .ok_or_else(mismatch)?
                            .raw_store_root_build_profile(),
                        approved.is_system(),
                        root.root_role_id,
                    )
                    .ok_or_else(mismatch)?;
                    if source.workspace() != root.system_workspace_id
                        || source.workspace_generation() != root.workspace_generation
                    {
                        return Err(mismatch());
                    }
                    profile = profile.with_source(source).ok_or_else(mismatch)?;
                    if shared::system_boot::m1_assembler_ready_contract_digest(profile)
                        != root.ready_contract_digest
                    {
                        return Err(mismatch());
                    }
                }
                input.package_inputs()
            }
            M1BootEntryRole::Assembler => {
                let input = startup
                    .assembler_boot_provisioning()
                    .map_err(|_| mismatch())?;
                if let Some(source) = input.source_selection() {
                    let root = approved.roots().root(index).ok_or_else(mismatch)?;
                    if source.workspace() != root.system_workspace_id
                        || source.workspace_generation() != root.workspace_generation
                    {
                        return Err(mismatch());
                    }
                    let profile = shared::boot_policy::M1AssemblerRootBuildProfile::new(
                        manifest
                            .m1_boot_topology()
                            .ok_or_else(mismatch)?
                            .raw_store_root_build_profile(),
                        approved.is_system(),
                        root.root_role_id,
                    )
                    .and_then(|profile| profile.with_source(source))
                    .ok_or_else(mismatch)?;
                    if shared::system_boot::m1_assembler_ready_contract_digest(profile)
                        != root.ready_contract_digest
                    {
                        return Err(mismatch());
                    }
                }
                input.package_inputs()
            }
            _ => unreachable!(),
        };
        if input.binding() != manifest.bootstrap_catalog_binding()
            || input.trust_policy_epoch() != policy.epoch()
            || input.trust_roster() != &expected[STARTUP_PROVENANCE_TRUST_HEADER_BYTES..len]
        {
            return Err(mismatch());
        }
    }
    Ok(())
}

/// Parse-once convenience wrapper for tests that still hold the canonical bundle bytes.
#[cfg(test)]
fn validate_approved_local_bundle(
    bytes: &[u8],
    approved: M1WorkspaceBootPolicyProfile<'_>,
    kernel: &KernelElfArtifact,
    generation_sequence: u64,
) -> Result<(), M1BootSourceEncodeError> {
    validate_approved_local_bundle_view(
        &BootBundleView::parse(bytes)?,
        approved,
        kernel,
        generation_sequence,
    )
}

fn validate_approved_local_bundle_view(
    bundle_view: &BootBundleView<'_>,
    approved: M1WorkspaceBootPolicyProfile<'_>,
    kernel: &KernelElfArtifact,
    generation_sequence: u64,
) -> Result<(), M1BootSourceEncodeError> {
    let bundle = *bundle_view;
    // The manifest-owned profile stays the only approval: the caller-supplied artifact must
    // carry the approved kernel revision without any downstream re-conversion of the ELF.
    if kernel.kernel_revision_digest() != approved.kernel_revision_digest() {
        return Err(M1BootSourceEncodeError::ApprovalMismatch);
    }
    let roots = approved.roots().roots();
    let memory = approved
        .roots()
        .runtime_memory()
        .ok_or(M1BootSourceEncodeError::ApprovalMismatch)?;
    let mut workspace_usage = MemoryPageLimits {
        virtual_pages: 0,
        preserve_pages: 0,
        resident_pages: 0,
    };
    let header = bundle.header();
    if header.generation_sequence != generation_sequence
        || header.root_count as usize != roots.len()
        || header.object_count as usize != roots.len() * 4 + 2
        || bundle.kernel_bootstrap_plan_object_index()? as u32
            != approved.kernel_plan_object_index()
        || bundle.kernel_image_bytes_object_index()? as u32 != approved.kernel_image_object_index()
    {
        return Err(M1BootSourceEncodeError::ApprovalMismatch);
    }
    let mut dependency_index = 0usize;
    for (index, approved_root) in roots.iter().enumerate() {
        let root = bundle.root(index)?;
        if root.root_role_id != approved_root.root_role_id
            || root.is_pm_genesis() != approved_root.pm_genesis
            || root.kernel_abi_revision != approved_root.kernel_abi_revision
            || root.root_image_plan_object != (index * 4) as u32
            || root.execution_context_object != (index * 4 + 1) as u32
            || root.initial_handle_plan_object != (index * 4 + 2) as u32
            || root.first_dependency as usize != dependency_index
            || root.dependency_count != approved_root.direct_dependency_mask.count_ones()
        {
            return Err(M1BootSourceEncodeError::ApprovalMismatch);
        }
        for previous in 0..index {
            if approved_root.direct_dependency_mask & (1 << previous) != 0 {
                if bundle.dependency(dependency_index)? != previous as u32 {
                    return Err(M1BootSourceEncodeError::ApprovalMismatch);
                }
                dependency_index += 1;
            }
        }
        for (offset, kind, digest) in [
            (
                0,
                BootObjectKind::RootImagePlan,
                approved_root.root_image_plan_digest,
            ),
            (
                1,
                BootObjectKind::ExecutionContext,
                approved_root.execution_context_digest,
            ),
            (
                2,
                BootObjectKind::InitialHandlePlan,
                approved_root.initial_handle_plan_digest,
            ),
            (
                3,
                BootObjectKind::RootImageBytes,
                approved_root.root_image_bytes_digest,
            ),
        ] {
            validate_approved_object(bundle, index * 4 + offset, kind, digest, None)?;
        }
        let plan = RootImagePlanView::parse(bundle.object_bytes(index * 4)?)
            .map_err(|_| M1BootSourceEncodeError::ApprovalMismatch)?;
        let usage = plan
            .memory_page_usage()
            .map_err(|_| M1BootSourceEncodeError::ApprovalMismatch)?;
        let context = BootExecutionContextPlan::parse(bundle.object_bytes(index * 4 + 1)?)
            .map_err(|_| M1BootSourceEncodeError::ApprovalMismatch)?;
        let handles = InitialHandlePlanView::parse(bundle.object_bytes(index * 4 + 2)?)
            .map_err(|_| M1BootSourceEncodeError::ApprovalMismatch)?;
        let image = bundle.object_bytes(index * 4 + 3)?;
        let startup = plan
            .validate_image_bytes((index * 4 + 3) as u32, image)
            .map_err(|_| M1BootSourceEncodeError::ApprovalMismatch)?;
        let header = plan.header();
        if header.execution_class != approved_root.execution_class
            || header.kernel_abi_revision != approved_root.kernel_abi_revision
            || header.trap_abi_class != approved_root.trap_abi_class
            || header.startup_abi_revision != approved_root.startup_abi_revision
            || header.loader_policy_revision != approved_root.loader_policy_revision
            || header.package_revision_digest != approved_root.package_revision_digest
            || startup.header().entry_contract != approved_root.entry_contract
            || context.root_role_id != approved_root.root_role_id
            || context.system_workspace_id != approved_root.system_workspace_id
            || context.workspace_generation != approved_root.workspace_generation
            || context.identity_policy_revision != approved_root.identity_policy_revision
            || context.charge_policy_revision != approved_root.charge_policy_revision
            || context.package_revision_digest != approved_root.package_revision_digest
            || handles.header().grant_policy_revision != approved_root.grant_policy_revision
            || handles.header().entry_count != approved_root.initial_handle_count
        {
            return Err(M1BootSourceEncodeError::ApprovalMismatch);
        }
        // Use the semantic role from this already checked local roster and the actual
        // image selector. QEMU role IDs, caller ordinals and unvalidated payloads select none.
        let usage = minimum_startup_memory_usage(
            approved.is_system(),
            approved.roles()[index],
            usage,
            startup,
        )?;
        let add = |left: u64, right: u64| {
            left.checked_add(right)
                .ok_or(M1BootSourceEncodeError::SizeOverflow)
        };
        workspace_usage.virtual_pages = add(workspace_usage.virtual_pages, usage.virtual_pages)?;
        workspace_usage.preserve_pages = add(workspace_usage.preserve_pages, usage.preserve_pages)?;
        workspace_usage.resident_pages = add(workspace_usage.resident_pages, usage.resident_pages)?;
        if !usage.fits_within(memory.roots[index].limits)
            || !workspace_usage.fits_within(memory.workspace)
        {
            return Err(M1BootSourceEncodeError::ApprovalMismatch);
        }
        if index == 0 {
            // PM consumes the local permit prefix, clock, and its local ordinary Start endpoint.
            // A C3/C4 PM table can otherwise be signed into a four- or nine-root M1 bundle
            // while its executable waits on handles that this workspace never minted.
            if approved_root.entry_contract != shared::system_boot::PM_ENTRY_CONTRACT_ID
                || approved_root.ready_contract_digest
                    != shared::system_boot::pm_ready_contract_digest()
                || startup.header().argv_count != 1
                || startup.header().environment
                    != shared::startup_abi::StartupEnvironment::NoEnvironment
                || startup.require_absent_provisioning().is_err()
                || startup
                    .argument(0)
                    .ok()
                    .and_then(shared::system_boot::m1_pm_root_count)
                    != Some(roots.len() as u32)
                || handles.header().entry_count as usize != roots.len() + 2
            {
                return Err(M1BootSourceEncodeError::ApprovalMismatch);
            }
            for slot in 0..roots.len() + 2 {
                let intent = handles
                    .intent(slot)
                    .map_err(|_| M1BootSourceEncodeError::ApprovalMismatch)?;
                let expected_kind = if slot == 0 {
                    BootHandleSourceKind::ProcessSelf
                } else if slot == roots.len() {
                    BootHandleSourceKind::BootMonotonicClock
                } else if slot == roots.len() + 1 {
                    BootHandleSourceKind::EndpointProvider
                } else {
                    BootHandleSourceKind::RootStartPermit
                };
                if intent.target_slot != slot as u32
                    || intent.source_kind != expected_kind
                    || (slot > 0 && slot < roots.len() && intent.source_root_index != slot as u32)
                    || (slot == roots.len() + 1
                        && intent
                            != crate::qemu_virt_m1_c3::m1_pm_initial_handle_intents(
                                approved.is_system(),
                            )[slot])
                {
                    return Err(M1BootSourceEncodeError::ApprovalMismatch);
                }
            }
        }
        for handle_index in 0..handles.header().entry_count as usize {
            let intent = handles
                .intent(handle_index)
                .map_err(|_| M1BootSourceEncodeError::ApprovalMismatch)?;
            let publication = approved_root.initial_handles[handle_index].publication;
            // ProcessSelf uses the same interface ID in its distinct handle domain.
            // Constrain every endpoint-shaped use of this PM protocol, plus any
            // attempted use of its reserved resource key, without reclassifying ProcessSelf.
            if ((matches!(
                intent.source_kind,
                BootHandleSourceKind::EndpointProvider
                    | BootHandleSourceKind::EndpointClient
                    | BootHandleSourceKind::M1SystemEndpointClient
            ) && intent.interface_id == shared::process_service::INTERFACE_ID)
                || intent.resource_key == crate::qemu_virt_m1_c3::PM_START_RESOURCE_KEY)
                && !approved_pm_start_intent(approved, index, intent, publication)
            {
                return Err(M1BootSourceEncodeError::ApprovalMismatch);
            }
            if (intent.resource_key == crate::qemu_virt_m1_c3::NAMESPACE_SERVICE_RESOURCE_KEY
                || intent.interface_id == shared::namespace::INTERFACE_ID
                || publication
                    == MachineHandlePublicationProfile::Endpoint(
                        &crate::qemu_virt_m1_c3::NAMESPACE_ENDPOINT_POLICY,
                    ))
                && !approved_namespace_provider_intent(approved, index, intent, publication)
            {
                return Err(M1BootSourceEncodeError::ApprovalMismatch);
            }
            let matches_publication = match intent.source_kind {
                BootHandleSourceKind::EndpointProvider => {
                    matches!(publication, MachineHandlePublicationProfile::Endpoint(_))
                }
                BootHandleSourceKind::HiveBaseGateway
                | BootHandleSourceKind::BootMonotonicClock => {
                    matches!(
                        publication,
                        MachineHandlePublicationProfile::MachineFacet(_)
                    )
                }
                BootHandleSourceKind::Device => {
                    matches!(publication, MachineHandlePublicationProfile::Device(_))
                }
                BootHandleSourceKind::SystemLaunchIssuer => {
                    let system = approved.is_system();
                    let checked_source = if system {
                        None
                    } else {
                        startup
                            .assembler_boot_provisioning()
                            .ok()
                            .and_then(|input| input.source_selection())
                            .map(|source| source.action().source_object_id)
                    };
                    approved.roles()[index] == M1BootEntryRole::Assembler
                        && crate::qemu_virt_m1_c3::m1_assembler_initial_handle_intents(system)
                            .iter()
                            .find(|expected| {
                                expected.source_kind == BootHandleSourceKind::SystemLaunchIssuer
                            })
                            == Some(&intent)
                        && (system || checked_source.is_some())
                        && matches!(publication, MachineHandlePublicationProfile::SystemLaunchIssuer(profile)
                            if profile.is_well_formed()
                                && profile.owner_role_id == approved_root.root_role_id
                                && profile.workspace_id == approved_root.system_workspace_id
                                && profile.workspace_generation == approved_root.workspace_generation
                                && profile.kernel_abi_revision == approved_root.kernel_abi_revision
                                && profile.execution_class == approved_root.execution_class
                                && profile.checked_source == checked_source)
                }
                BootHandleSourceKind::M1SystemEndpointClient => match publication {
                    MachineHandlePublicationProfile::PeerEndpoint { operation_mask } => {
                        shared::boot_policy::m1_system_endpoint_import_operations(
                            approved.is_system(),
                            index,
                            intent,
                            operation_mask,
                        )
                        .is_some()
                    }
                    _ => false,
                },
                _ => matches!(publication, MachineHandlePublicationProfile::None),
            };
            if !matches_publication {
                return Err(M1BootSourceEncodeError::ApprovalMismatch);
            }
        }
        if !approved_bulk_windows_match_inputs(index, approved, plan, handles) {
            return Err(M1BootSourceEncodeError::ApprovalMismatch);
        }
    }
    if dependency_index != header.dependency_count as usize {
        return Err(M1BootSourceEncodeError::ApprovalMismatch);
    }
    shared::boot_root::validate_boot_endpoint_graph(bundle)
        .map_err(|_| M1BootSourceEncodeError::ApprovalMismatch)?;
    validate_approved_object(
        bundle,
        approved.kernel_plan_object_index() as usize,
        BootObjectKind::KernelBootstrapPlan,
        approved.kernel_plan_digest(),
        Some(kernel.plan()),
    )?;
    validate_approved_object(
        bundle,
        approved.kernel_image_object_index() as usize,
        BootObjectKind::KernelImageBytes,
        approved.kernel_image_digest(),
        Some(kernel.image()),
    )
}

/// Only the local, independently approved Assembler receives the local PM Start endpoint.
/// Peer imports and reapproved clients on other roles cannot widen this typed Move lane.
fn approved_pm_start_intent(
    approved: M1WorkspaceBootPolicyProfile<'_>,
    root_index: usize,
    intent: shared::boot_root::InitialHandleIntent,
    publication: MachineHandlePublicationProfile,
) -> bool {
    let roots = approved.roots().roots();
    let root = roots[root_index];
    let pm = roots[0];
    if root.system_workspace_id != pm.system_workspace_id
        || root.workspace_generation != pm.workspace_generation
    {
        return false;
    }
    match intent.source_kind {
        BootHandleSourceKind::EndpointProvider => {
            root_index == 0
                && intent
                    == crate::qemu_virt_m1_c3::m1_pm_initial_handle_intents(approved.is_system())
                        [roots.len() + 1]
                && publication
                    == MachineHandlePublicationProfile::Endpoint(
                        &crate::qemu_virt_m1_c3::PM_START_ENDPOINT_POLICY,
                    )
        }
        BootHandleSourceKind::EndpointClient => {
            let intents =
                crate::qemu_virt_m1_c3::m1_assembler_initial_handle_intents(approved.is_system());
            approved.roles()[root_index] == M1BootEntryRole::Assembler
                && intents.iter().find(|expected| {
                    expected.resource_key == crate::qemu_virt_m1_c3::PM_START_RESOURCE_KEY
                }) == Some(&intent)
                && publication == MachineHandlePublicationProfile::None
        }
        _ => false,
    }
}

/// Only the approved local Assembler may own its Namespace provider, with its exact slot,
/// immutable provider intent and machine publication policy.
fn approved_namespace_provider_intent(
    approved: M1WorkspaceBootPolicyProfile<'_>,
    root_index: usize,
    intent: shared::boot_root::InitialHandleIntent,
    publication: MachineHandlePublicationProfile,
) -> bool {
    let system = approved.is_system();
    let intents = crate::qemu_virt_m1_c3::m1_assembler_initial_handle_intents(system);
    approved.roles().get(root_index) == Some(&M1BootEntryRole::Assembler)
        && intents.get(shared::system_boot::assembler_namespace_provider_slot(system) as usize)
            == Some(&intent)
        && publication
            == MachineHandlePublicationProfile::Endpoint(
                &crate::qemu_virt_m1_c3::NAMESPACE_ENDPOINT_POLICY,
            )
}

/// Joint shape of the already approved profiles and actual local image/handle selectors.
/// Peer imports pass the existing typed input contract here; runtime peer custody remains separate.
fn approved_bulk_windows_match_inputs(
    root_index: usize,
    approved: M1WorkspaceBootPolicyProfile<'_>,
    plan: RootImagePlanView<'_>,
    handles: InitialHandlePlanView<'_>,
) -> bool {
    use shared::{
        kernel_abi::ENDPOINT_RIGHT_INVOKE, memory_security::MemorySecurityClass, system_boot::*,
    };
    let root = approved.roots().roots()[root_index];
    let profiles = root.bulk_buffer_windows;
    if profiles.is_empty() {
        return true;
    }
    let role = approved.roles()[root_index];
    let local_client = |slot, provider_role, interface, revision, queue| {
        let Some(provider) = approved
            .roles()
            .iter()
            .position(|role| *role == provider_role)
        else {
            return false;
        };
        handles.intent_at_slot(slot).is_ok_and(|intent| {
            root.direct_dependency_mask & (1 << provider) != 0
                && intent.source_kind == BootHandleSourceKind::EndpointClient
                && intent.source_root_index == provider as u32
                && intent.interface_id == interface
                && intent.interface_revision == revision
                && intent.rights == ENDPOINT_RIGHT_INVOKE
                && intent.delegation_depth == 0
                && intent.resource_units == queue
        })
    };
    match role {
        M1BootEntryRole::Package => {
            if root.entry_contract != PACKAGE_ENTRY_CONTRACT_ID
                || !root.driver_dma_windows.is_empty()
                || profiles.len() != 2
                || profiles[0].owner_mapping_index == profiles[1].owner_mapping_index
            {
                return false;
            }
            profiles[0]
                == match crate::qemu_virt_m1_c3::package_raw_bulk_profile(
                    profiles[0].owner_mapping_index,
                ) {
                    Some(profile) => profile,
                    None => return false,
                }
                && profiles[1]
                    == match crate::qemu_virt_m1_c3::package_source_bulk_profile(
                        profiles[1].owner_mapping_index,
                    ) {
                        Some(profile) => profile,
                        None => return false,
                    }
                && profiles.iter().all(|profile| {
                    plan.boot_resident_window_mapping_matches(
                        profile.owner_mapping_index,
                        profile.page_count,
                    ) && plan
                        .mapping(profile.owner_mapping_index as usize)
                        .is_ok_and(|mapping| {
                            mapping.security_class == MemorySecurityClass::Ordinary
                        })
                })
                && local_client(
                    PACKAGE_RAW_CLIENT_SLOT,
                    M1BootEntryRole::RawStore,
                    shared::raw_store_service::RAW_STORE_SERVICE_INTERFACE_ID,
                    shared::raw_store_service::RAW_STORE_SERVICE_INTERFACE_REVISION,
                    RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS,
                )
                // The original Package graph already reaches the MM foundation through
                // Audit/Raw. Match the sealed MM client without adding another StartAfter edge.
                && handles.intent_at_slot(PACKAGE_MEMORY_CLIENT_SLOT).is_ok_and(|intent| {
                    intent == crate::qemu_virt_m1_c3::PACKAGE_INITIAL_HANDLE_INTENTS[PACKAGE_MEMORY_CLIENT_SLOT as usize]
                })
        }
        M1BootEntryRole::RawStore => {
            if !approved.is_system()
                || root.entry_contract != RAW_STORE_ENTRY_CONTRACT_ID
                || !root.driver_dma_windows.is_empty()
                || profiles.len() != 2
            {
                return false;
            }
            let indices = [
                profiles[0].owner_mapping_index,
                profiles[1].owner_mapping_index,
            ];
            crate::qemu_virt_m1_c3::raw_store_bulk_buffer_profiles(indices[0], indices[1])
                .is_some_and(|expected| profiles == expected)
                && shared::system_boot::raw_store_storage_security_classes_match(plan, indices)
                && local_client(
                    RAW_STORE_BLOCK_ENDPOINT_SLOT,
                    M1BootEntryRole::Block,
                    shared::block_service::BLOCK_SERVICE_INTERFACE_ID,
                    shared::block_service::BLOCK_SERVICE_INTERFACE_REVISION,
                    BLOCK_DRIVER_SERVICE_ENDPOINT_QUEUE_UNITS,
                )
        }
        M1BootEntryRole::Entropy => {
            if !approved.is_system()
                || root.entry_contract != ENTROPY_ENTRY_CONTRACT_ID
                || !root.driver_dma_windows.is_empty()
                || profiles.len() != 1
            {
                return false;
            }
            let profile = profiles[0];
            crate::qemu_virt_m1_c3::entropy_source_bulk_profile(profile.owner_mapping_index)
                == Some(profile)
                && plan.boot_resident_window_mapping_matches(
                    profile.owner_mapping_index,
                    profile.page_count,
                )
                && plan
                    .mapping(profile.owner_mapping_index as usize)
                    .is_ok_and(|mapping| {
                        mapping.security_class == MemorySecurityClass::SystemSecret
                    })
                && local_client(
                    ENTROPY_SOURCE_CLIENT_SLOT,
                    M1BootEntryRole::Rng,
                    shared::entropy_source::ENTROPY_SOURCE_INTERFACE_ID,
                    shared::entropy_source::ENTROPY_SOURCE_INTERFACE_REVISION,
                    ENTROPY_SOURCE_QUEUE_UNITS,
                )
        }
        M1BootEntryRole::Assembler
            if profiles
                .iter()
                .any(|profile| profile.profile_key == ASSEMBLER_ORDINARY_PROFILE_KEY) =>
        {
            let normal = !approved.is_system();
            let expected_count = if normal { 4 } else { 3 };
            if root.entry_contract != ASSEMBLER_ENTRY_CONTRACT_ID
                || !root.driver_dma_windows.is_empty()
                || profiles.len() != expected_count
                || profiles.iter().enumerate().any(|(index, profile)| {
                    profiles[..index]
                        .iter()
                        .any(|previous| previous.owner_mapping_index == profile.owner_mapping_index)
                })
            {
                return false;
            }
            crate::qemu_virt_m1_c3::assembler_bulk_profiles(
                profiles[0].owner_mapping_index,
                profiles[1].owner_mapping_index,
            )
            .is_some_and(|expected| profiles[..2] == expected)
                && crate::qemu_virt_m1_c3::assembler_ordinary_bulk_profile(
                    profiles[2].owner_mapping_index,
                ) == Some(profiles[2])
                && (!normal
                    || crate::qemu_virt_m1_c3::assembler_terminal_bulk_profile(
                        profiles[3].owner_mapping_index,
                    ) == Some(profiles[3]))
                && profiles.iter().all(|profile| {
                    plan.boot_resident_window_mapping_matches(
                        profile.owner_mapping_index,
                        profile.page_count,
                    ) && plan
                        .mapping(profile.owner_mapping_index as usize)
                        .is_ok_and(|mapping| {
                            mapping.security_class == MemorySecurityClass::Ordinary
                        })
                })
                && (if normal {
                    [ASSEMBLER_PACKAGE_CLIENT_SLOT, ASSEMBLER_RAW_CLIENT_SLOT]
                        .into_iter()
                        .all(|slot| {
                            handles.intent_at_slot(slot).is_ok_and(|intent| {
                                intent
                                    == crate::qemu_virt_m1_c3::m1_assembler_initial_handle_intents(
                                        false,
                                    )[slot as usize]
                            })
                        })
                } else {
                    local_client(
                        ASSEMBLER_PACKAGE_CLIENT_SLOT,
                        M1BootEntryRole::Package,
                        shared::package_catalog_service::INTERFACE_ID,
                        shared::package_catalog_service::INTERFACE_REVISION,
                        PACKAGE_QUEUE_UNITS,
                    ) && local_client(
                        ASSEMBLER_RAW_CLIENT_SLOT,
                        M1BootEntryRole::RawStore,
                        shared::raw_store_service::RAW_STORE_SERVICE_INTERFACE_ID,
                        shared::raw_store_service::RAW_STORE_SERVICE_INTERFACE_REVISION,
                        RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS,
                    )
                })
                && handles
                    .intent_at_slot(ASSEMBLER_MEMORY_CLIENT_SLOT)
                    .is_ok_and(|intent| {
                        intent
                            == crate::qemu_virt_m1_c3::m1_assembler_initial_handle_intents(
                                approved.is_system(),
                            )[ASSEMBLER_MEMORY_CLIENT_SLOT as usize]
                    })
                && (!normal
                    || handles
                        .intent_at_slot(shared::system_boot::ASSEMBLER_NORMAL_SUPPORT_TERMINAL_SLOT)
                        .is_ok_and(|intent| {
                            intent
                                == crate::qemu_virt_m1_c3::m1_assembler_initial_handle_intents(
                                    false,
                                )
                                    [shared::system_boot::ASSEMBLER_NORMAL_SUPPORT_TERMINAL_SLOT
                                        as usize]
                        }))
        }
        _ => profiles.iter().all(|profile| {
            if !plan.boot_resident_window_mapping_matches(
                profile.owner_mapping_index,
                profile.page_count,
            ) || !plan
                .mapping(profile.owner_mapping_index as usize)
                .is_ok_and(|mapping| mapping.security_class == MemorySecurityClass::Ordinary)
                || root
                    .driver_dma_windows
                    .iter()
                    .any(|dma| dma.mapping_index == profile.owner_mapping_index)
            {
                return false;
            }
            let Ok(intent) = handles.intent_at_slot(profile.endpoint_client_slot) else {
                return false;
            };
            match intent.source_kind {
                BootHandleSourceKind::EndpointClient => {
                    intent.source_root_index != root_index as u32
                        && intent.interface_id
                            != shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_ID
                        && intent.rights == ENDPOINT_RIGHT_INVOKE
                        && intent.delegation_depth == 0
                }
                BootHandleSourceKind::M1SystemEndpointClient => {
                    // Policy rows use record indices; target slots may be sparse.
                    let Some(index) = (0..handles.header().entry_count as usize).find(|index| {
                        handles.intent(*index).is_ok_and(|candidate| {
                            candidate.target_slot == profile.endpoint_client_slot
                        })
                    }) else {
                        return false;
                    };
                    let handle = root.initial_handles[index];
                    let MachineHandlePublicationProfile::PeerEndpoint { operation_mask } =
                        handle.publication
                    else {
                        return false;
                    };
                    shared::boot_policy::m1_system_endpoint_import_operations(
                        approved.is_system(),
                        root_index,
                        intent,
                        operation_mask,
                    )
                    .is_some()
                }
                _ => false,
            }
        }),
    }
}

/// Reconcile stable imports only after both complete local bundles match their machine inputs.
/// No runtime generation or final peer ELF approval enters a pre-ELF initial plan. This check
/// does not approve live export, foreign caller admission, Raw domain use or local handle mint.
fn validate_approved_peer_endpoint_imports(
    system: &BootBundleView<'_>,
    normal: &BootBundleView<'_>,
    topology: shared::boot_policy::M1BootTopologyPolicyProfile<'_>,
) -> Result<(), M1BootSourceEncodeError> {
    use shared::boot_policy::M1RawStoreCaller;
    for root_index in 0..normal.header().root_count as usize {
        let root = normal.root(root_index)?;
        let handles = InitialHandlePlanView::parse(
            normal.object_bytes(root.initial_handle_plan_object as usize)?,
        )
        .map_err(|_| M1BootSourceEncodeError::ApprovalMismatch)?;
        for handle_index in 0..handles.header().entry_count as usize {
            let intent = handles
                .intent(handle_index)
                .map_err(|_| M1BootSourceEncodeError::ApprovalMismatch)?;
            if intent.source_kind != BootHandleSourceKind::M1SystemEndpointClient {
                continue;
            }
            let MachineHandlePublicationProfile::PeerEndpoint { operation_mask } =
                topology.normal().roots().roots()[root_index].initial_handles[handle_index]
                    .publication
            else {
                return Err(M1BootSourceEncodeError::ApprovalMismatch);
            };
            if intent.interface_id == shared::terminal_service::INTERFACE_ID {
                // Terminal is an ordinary checked provider, not a BootRoot Raw endpoint.
                // Both local kernel approvals name the same sealed export and SYSTEM Source.
                let export = topology
                    .system()
                    .roots()
                    .ordinary_peer_exports()
                    .iter()
                    .find(|export| export.export_id == intent.resource_key)
                    .ok_or(M1BootSourceEncodeError::ApprovalMismatch)?;
                let assembler_index = topology
                    .system()
                    .roles()
                    .iter()
                    .position(|role| *role == M1BootEntryRole::Assembler)
                    .ok_or(M1BootSourceEncodeError::ApprovalMismatch)?;
                let assembler = system.root(assembler_index)?;
                let plan = RootImagePlanView::parse(
                    system.object_bytes(assembler.root_image_plan_object as usize)?,
                )
                .map_err(|_| M1BootSourceEncodeError::ApprovalMismatch)?;
                let startup = plan
                    .validate_image_bytes(
                        (assembler_index * 4 + 3) as u32,
                        system.object_bytes(assembler_index * 4 + 3)?,
                    )
                    .map_err(|_| M1BootSourceEncodeError::ApprovalMismatch)?;
                let source = startup
                    .assembler_boot_provisioning()
                    .map_err(|_| M1BootSourceEncodeError::ApprovalMismatch)?
                    .source_selection()
                    .ok_or(M1BootSourceEncodeError::ApprovalMismatch)?;
                if !export.is_well_formed()
                    || !topology
                        .normal()
                        .roots()
                        .ordinary_peer_exports()
                        .contains(export)
                    || export.source_object_id != source.action().source_object_id
                    || intent
                        != crate::qemu_virt_m1_c3::m1_assembler_initial_handle_intents(false)
                            [shared::system_boot::ASSEMBLER_NORMAL_SUPPORT_TERMINAL_SLOT as usize]
                    || topology.normal().roles()[root_index] != M1BootEntryRole::Assembler
                    || export.interface_id != intent.interface_id
                    || export.interface_revision != intent.interface_revision
                    || operation_mask & !export.operation_mask != 0
                    || shared::boot_policy::m1_system_endpoint_import_operations(
                        false,
                        root_index,
                        intent,
                        operation_mask,
                    )
                    .is_none()
                {
                    return Err(M1BootSourceEncodeError::ApprovalMismatch);
                }
                continue;
            }
            let package = intent.interface_id == shared::package_catalog_service::INTERFACE_ID;
            let role = if package {
                M1BootEntryRole::Package
            } else {
                M1BootEntryRole::RawStore
            };
            let provider_index = topology
                .system()
                .roles()
                .iter()
                .position(|candidate| *candidate == role)
                .ok_or(M1BootSourceEncodeError::ApprovalMismatch)?;
            let provider = system.root(provider_index)?;
            let providers = InitialHandlePlanView::parse(
                system.object_bytes(provider.initial_handle_plan_object as usize)?,
            )
            .map_err(|_| M1BootSourceEncodeError::ApprovalMismatch)?;
            let canonical_slot = if package {
                shared::system_boot::PACKAGE_PROVIDER_SLOT
            } else {
                shared::system_boot::RAW_STORE_SERVICE_ENDPOINT_SLOT
            };
            let (provider_rights, provider_queue) = if package {
                (
                    shared::system_boot::PACKAGE_PROVIDER_RIGHTS,
                    shared::system_boot::PACKAGE_QUEUE_UNITS,
                )
            } else {
                (
                    shared::system_boot::RAW_STORE_SERVICE_PROVIDER_RIGHTS,
                    shared::system_boot::RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS,
                )
            };
            let expected_operations = if package {
                shared::package_catalog_service::OPERATION_SET_ID
            } else {
                shared::raw_store_service::RAW_STORE_SERVICE_OPERATION_SET_ID
            };
            let mut matched = false;
            for index in 0..providers.header().entry_count as usize {
                let candidate = providers
                    .intent(index)
                    .map_err(|_| M1BootSourceEncodeError::ApprovalMismatch)?;
                if candidate.source_kind == BootHandleSourceKind::EndpointProvider
                    && candidate.resource_key == intent.resource_key
                    && candidate.target_slot == canonical_slot
                    && candidate.rights == provider_rights
                    && candidate.delegation_depth == 0
                    && candidate.resource_units == provider_queue
                    && candidate.source_root_index as usize == provider_index
                    && candidate.interface_id == intent.interface_id
                    && candidate.interface_revision == intent.interface_revision
                    && candidate.resource_units == intent.resource_units
                {
                    let MachineHandlePublicationProfile::Endpoint(policy) =
                        topology.system().roots().roots()[provider_index].initial_handles[index]
                            .publication
                    else {
                        return Err(M1BootSourceEncodeError::ApprovalMismatch);
                    };
                    if policy.operation_set_id != expected_operations
                        || (1..=u16::BITS).any(|operation| {
                            operation_mask & (1 << (operation - 1)) != 0
                                && !policy.rules.iter().any(|rule| {
                                    rule.operation.0 == operation
                                        && rule.mode == shared::kernel_abi::InvokeMode::Start
                                        && rule.call_kind
                                            == shared::invocation_policy::InvocationCallKind::Own
                                })
                        })
                    {
                        return Err(M1BootSourceEncodeError::ApprovalMismatch);
                    }
                    matched = true;
                }
            }
            if !matched {
                return Err(M1BootSourceEncodeError::ApprovalMismatch);
            }
            if !package {
                let caller = match topology.normal().roles()[root_index] {
                    M1BootEntryRole::Audit => M1RawStoreCaller::NormalAudit,
                    M1BootEntryRole::Assembler => M1RawStoreCaller::NormalAssembler,
                    _ => return Err(M1BootSourceEncodeError::ApprovalMismatch),
                };
                let raw_binding = topology
                    .raw_store()
                    .bindings()
                    .into_iter()
                    .find(|binding| binding.caller == caller)
                    .ok_or(M1BootSourceEncodeError::ApprovalMismatch)?;
                if operation_mask & !raw_binding.operation_mask != 0 {
                    return Err(M1BootSourceEncodeError::ApprovalMismatch);
                }
            }
        }
    }
    Ok(())
}

fn validate_approved_object(
    bundle: BootBundleView<'_>,
    index: usize,
    kind: BootObjectKind,
    approved_digest: [u8; 32],
    expected_bytes: Option<&[u8]>,
) -> Result<(), M1BootSourceEncodeError> {
    let object = bundle.object(index)?;
    let bytes = bundle.object_bytes(index)?;
    if object.kind != kind
        || object.digest != approved_digest
        || object.digest != boot_object_digest(kind, bytes)
        || expected_bytes.is_some_and(|expected| expected != bytes)
    {
        return Err(M1BootSourceEncodeError::ApprovalMismatch);
    }
    Ok(())
}

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

/// Independently approved startup allowance, in the original ceiling units.
/// Package may commit its complete existing heap arena, including verifier temporaries.
/// Physical backing and MM transport admission remain separate mandatory gates.
pub(crate) fn minimum_startup_memory_usage(
    system: bool,
    role: M1BootEntryRole,
    mut usage: MemoryPageLimits,
    startup: StartupDataView<'_>,
) -> Result<MemoryPageLimits, M1BootSourceEncodeError> {
    use shared::{boot_root::ROOT_PAGE_BYTES, system_boot::*};
    const _: () = {
        assert!(mem::PAGE as u64 % ROOT_PAGE_BYTES == 0);
        assert!(PACKAGE_HEAP_ARENA_BYTES % mem::PAGE == 0);
    };
    let (reserved_bytes, committed_bytes) = match (system, role) {
        (true, M1BootEntryRole::Package) => {
            if startup.header().entry_contract != PACKAGE_ENTRY_CONTRACT_ID
                || startup.header().argv_count != 0
                || startup.header().environment
                    != shared::startup_abi::StartupEnvironment::NoEnvironment
            {
                return Err(M1BootSourceEncodeError::ApprovalMismatch);
            }
            startup
                .package_boot_provisioning()
                .map_err(|_| M1BootSourceEncodeError::ApprovalMismatch)?;
            // Verifier Vecs and allocator size classes coexist with the retained catalog,
            // record and mapping scratch. Approve the original finite arena rather than
            // treating those three explicit buffers as the entire physical demand.
            // Runtime commitment remains demand-driven through the original MM owner.
            (PACKAGE_HEAP_ARENA_BYTES, PACKAGE_HEAP_ARENA_BYTES)
        }
        (_, M1BootEntryRole::Assembler) => {
            if startup.header().entry_contract != ASSEMBLER_ENTRY_CONTRACT_ID
                || startup.header().environment
                    != shared::startup_abi::StartupEnvironment::NoEnvironment
            {
                return Err(M1BootSourceEncodeError::ApprovalMismatch);
            }
            let provision = startup
                .assembler_boot_provisioning()
                .map_err(|_| M1BootSourceEncodeError::ApprovalMismatch)?;
            // Callers already checked the exact root objects and independent profile.
            // Arguments do not change this owner's existing finite heap allowance.
            if startup.header().argv_count != 0
                && (!system || provision.source_selection().is_none())
            {
                return Err(M1BootSourceEncodeError::ApprovalMismatch);
            }
            // Recovery reserves and allocates the complete previous-Head codec ceiling,
            // independently of this Catalog's length; only exact Decommit/Release refunds it.
            let scratch = provision
                .source_selection()
                .map_or(0, |source| source.source_bytes() as usize)
                .max(if provision.source_selection().is_some() {
                    shared::package_record::MAX_BYTES
                } else {
                    shared::bootstrap_preparation::MAX_BYTES
                });
            let bytes = if provision.source_selection().is_some() {
                // The allocating consumer uses the original NativeHeap capacity. A
                // RawStore payload ceiling cannot account for retained inputs and each
                // verifier size-class pool page. Approve the complete finite arena;
                // actual Commit remains demand driven through the original MM owner.
                ASSEMBLER_HEAP_ARENA_BYTES
            } else {
                scratch.div_ceil(mem::PAGE) * mem::PAGE
            };
            // Anonymous Reserve accounts for both original guard pages in addition
            // to its payload. They consume no Preserve or Resident capacity.
            let reserved = bytes
                .checked_add(2 * ROOT_PAGE_BYTES as usize)
                .ok_or(M1BootSourceEncodeError::SizeOverflow)?;
            (reserved, bytes)
        }
        _ => return Ok(usage),
    };
    let add = |left: u64, bytes: usize| {
        left.checked_add(bytes as u64 / ROOT_PAGE_BYTES)
            .ok_or(M1BootSourceEncodeError::SizeOverflow)
    };
    usage.virtual_pages = add(usage.virtual_pages, reserved_bytes)?;
    usage.preserve_pages = add(usage.preserve_pages, committed_bytes)?;
    usage.resident_pages = add(usage.resident_pages, committed_bytes)?;
    Ok(usage)
}

#[cfg(test)]
pub(crate) mod tests {
    include!("m1_local_endpoint_tests.rs");
    include!("m1_peer_endpoint_tests.rs");
    include!("m1_provisioning_tests.rs");
    include!("m1_bulk_input_tests.rs");
    include!("m1_ordinary_assembler_input_tests.rs");

    use super::*;
    use crate::boot_bundle::{
        encode_boot_bundle, BootBundleObject, BootBundleRoot, BootBundleSpec,
    };
    use crate::boot_root::{
        encode_execution_context, encode_initial_handle_plan, encode_m1_pm_startup_data,
        encode_no_environment_startup_data, encode_root_image_plan, RootImageMappingSpec,
        RootImagePlanSpec,
    };
    use crate::kernel_elf::{build_kernel_elf_artifact, KernelElfBuildPolicy};
    use ed25519_dalek::{Signer, SigningKey};
    use shared::boot_bundle::BootObjectKind;
    use shared::boot_policy::{
        BootServiceSetMemoryPolicyProfile, BootServiceSetPolicyProfile,
        M1BootTopologyPolicyProfile, M1RawStoreCallerBinding, M1RawStorePolicyProfile,
        M1WorkspaceBootPolicyProfile, MachineBootRootMemoryPolicy, MachineBootRootProfile,
        MachineDevicePolicyProfile, MachineFacetPolicyProfile, MachineHandlePublicationProfile,
        MachineInitialHandlePolicy, MachineMemoryReserves, M1_RAW_STORE_CALLERS,
    };
    use shared::boot_root::{
        BootExecutionContextPlan, BootHandleSourceKind, InitialHandleIntent, RootImageMappingKind,
        NO_MAPPING_INDEX, NO_ROOT_INDEX, ROOT_PAGE_BYTES, ROOT_STARTUP_ABI_REVISION,
    };
    use shared::boot_slot::{TrustedBootKey, TrustedBootRoster};
    use shared::build_provenance::{
        encode_build_provenance_attestation, encode_build_provenance_signed_prefix,
        provenance_signing_key_id, BuildProvenanceError, BuildProvenancePayload,
        BUILD_PROVENANCE_BYTES, BUILD_PROVENANCE_SIGNATURE_OFFSET,
    };
    use shared::device_gateway::{DeviceClass, DmaIsolation, DEVICE_RIGHT_MAP_MMIO};
    use shared::kernel_abi::{
        ExecutionClass, TrapAbiClass, BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
        BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION, BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
        CLOCK_RIGHT_READ_NOW, KERNEL_ABI_REVISION,
    };
    use shared::m1_boot_control::{select_for_policy, M1BootControlState};
    use shared::m1_boot_source::M1BootSourceView;
    use shared::memory_security::MemorySecurityClass;
    use shared::raw_store::RawStoreDomainId;
    use shared::resource_policy::MemoryPageLimits;
    use shared::startup_abi::EntryContractId;

    fn test_root_objects(
        index: usize,
        workspace_id: u64,
        root_count: usize,
        device: bool,
    ) -> [Vec<u8>; 4] {
        let entry = if index == 0 {
            shared::system_boot::PM_ENTRY_CONTRACT_ID
        } else if index == 1 {
            shared::system_boot::MM_ENTRY_CONTRACT_ID
        } else if root_count == 9 && index == 7 {
            shared::system_boot::PACKAGE_ENTRY_CONTRACT_ID
        } else if (root_count == 9 && index == 8) || (root_count == 4 && index == 3) {
            shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID
        } else {
            EntryContractId::new([index as u8 + 1; 16]).unwrap()
        };
        let binding = crate::test_machine_manifest().bootstrap_catalog_binding();
        let startup = if index == 0 {
            encode_m1_pm_startup_data(root_count == 9).unwrap()
        } else if index == 1 {
            crate::boot_root::encode_mm_boot_provisioning_with_source(
                entry,
                binding,
                None,
                &crate::boot_root::encode_provenance_trust_preimage(
                    crate::qemu_virt_m1_c3::PROVENANCE_TRUST_POLICY_EPOCH,
                    crate::test_provenance_keys(),
                )
                .unwrap(),
            )
            .unwrap()
        } else if root_count == 9 && index == 7 {
            let mut trust = vec![0; shared::package_record::POLICY_MAX_BYTES];
            let len = crate::test_machine_manifest()
                .provenance_policy()
                .write_preimage_component(&mut trust)
                .unwrap();
            crate::boot_root::encode_package_boot_provisioning_startup_data(
                entry,
                binding,
                &trust[..len],
            )
            .unwrap()
        } else if (root_count == 9 && index == 8) || (root_count == 4 && index == 3) {
            crate::boot_root::encode_assembler_boot_provisioning_startup_data(
                entry,
                binding,
                &crate::boot_root::encode_provenance_trust_preimage(
                    crate::qemu_virt_m1_c3::PROVENANCE_TRUST_POLICY_EPOCH,
                    crate::test_provenance_keys(),
                )
                .unwrap(),
            )
            .unwrap()
        } else {
            encode_no_environment_startup_data(entry).unwrap()
        };
        test_root_objects_with_startup(index, workspace_id, root_count, device, startup)
    }

    fn test_root_objects_with_startup(
        index: usize,
        workspace_id: u64,
        root_count: usize,
        device: bool,
        startup: Vec<u8>,
    ) -> [Vec<u8>; 4] {
        let revision = [50 + index as u8; 32];
        let mut image = vec![0u8; (3 * ROOT_PAGE_BYTES) as usize];
        image[(2 * ROOT_PAGE_BYTES) as usize..(2 * ROOT_PAGE_BYTES) as usize + startup.len()]
            .copy_from_slice(&startup);
        let mapping =
            |kind, read, write, execute, group, memory_bytes, source_offset, source_bytes| {
                RootImageMappingSpec {
                    kind,
                    security_class: MemorySecurityClass::Ordinary,
                    read,
                    write,
                    execute,
                    placement_group: group,
                    relative_offset: if kind == RootImageMappingKind::Stack {
                        ROOT_PAGE_BYTES
                    } else {
                        0
                    },
                    memory_bytes,
                    alignment: ROOT_PAGE_BYTES,
                    source_offset,
                    source_bytes,
                    guard_low_bytes: if kind == RootImageMappingKind::Stack {
                        ROOT_PAGE_BYTES
                    } else {
                        0
                    },
                    guard_high_bytes: if kind == RootImageMappingKind::Stack {
                        ROOT_PAGE_BYTES
                    } else {
                        0
                    },
                }
            };
        let plan = encode_root_image_plan(&RootImagePlanSpec {
            kernel_abi_revision: KERNEL_ABI_REVISION,
            trap_abi_class: TrapAbiClass::ScriptOsNative,
            startup_abi_revision: ROOT_STARTUP_ABI_REVISION,
            loader_policy_revision: 1,
            root_image_bytes_object: (index * 4 + 3) as u32,
            entry_mapping_index: 0,
            stack_mapping_index: 2,
            tls_mapping_index: NO_MAPPING_INDEX,
            entry_offset: 2,
            initial_sp_top_offset: 0x3ff0,
            tls_offset: 0,
            startup_mapping_index: 1,
            env_mapping_index: NO_MAPPING_INDEX,
            startup_data_offset: 0,
            startup_data_bytes: startup.len() as u32,
            package_revision_digest: revision,
            mappings: vec![
                mapping(
                    RootImageMappingKind::SealedImage,
                    true,
                    false,
                    true,
                    0,
                    2 * ROOT_PAGE_BYTES,
                    0,
                    2 * ROOT_PAGE_BYTES,
                ),
                mapping(
                    RootImageMappingKind::SealedImage,
                    true,
                    false,
                    false,
                    1,
                    ROOT_PAGE_BYTES,
                    2 * ROOT_PAGE_BYTES,
                    ROOT_PAGE_BYTES,
                ),
                mapping(
                    RootImageMappingKind::Stack,
                    true,
                    true,
                    false,
                    2,
                    4 * ROOT_PAGE_BYTES,
                    0,
                    0,
                ),
            ],
        })
        .unwrap();
        let context = encode_execution_context(BootExecutionContextPlan {
            root_role_id: index as u64 + 1,
            system_workspace_id: workspace_id,
            workspace_generation: 1,
            identity_policy_revision: 1,
            charge_policy_revision: 1,
            package_revision_digest: revision,
        })
        .unwrap();
        let mut intents = if index == 0 {
            match root_count {
                4 | 9 => {
                    crate::qemu_virt_m1_c3::m1_pm_initial_handle_intents(root_count == 9).to_vec()
                }
                // Legacy negative controls must encode the actual original roster.
                7 => crate::qemu_virt_m1_c3::PM_INITIAL_HANDLE_INTENTS.to_vec(),
                11 => crate::qemu_virt_m1_c3::C4_PM_INITIAL_HANDLE_INTENTS.to_vec(),
                _ => panic!("unsupported PM fixture roster"),
            }
        } else if root_count == 9 && index == 8 {
            // This graph fixture approves only the issuer at its real local slot. The
            // complete machine producer separately approves all seven SYSTEM handles.
            vec![
                crate::qemu_virt_m1_c3::m1_assembler_initial_handle_intents(true)
                    [shared::system_boot::ASSEMBLER_SYSTEM_ISSUER_SLOT as usize],
            ]
        } else if device {
            vec![InitialHandleIntent {
                target_slot: 0,
                source_kind: BootHandleSourceKind::Device,
                resource_key: index as u64 + 1,
                source_root_index: NO_ROOT_INDEX,
                interface_revision: shared::device_gateway::DEVICE_INTERFACE_REVISION,
                rights: DEVICE_RIGHT_MAP_MMIO,
                operation_budget: 1,
                delegation_depth: 0,
                resource_units: 0,
                interface_id: shared::device_gateway::DEVICE_INTERFACE_ID,
            }]
        } else {
            vec![]
        };
        if index == 0 && device {
            intents[1] = InitialHandleIntent {
                target_slot: 1,
                source_kind: BootHandleSourceKind::Device,
                resource_key: 1,
                source_root_index: NO_ROOT_INDEX,
                interface_revision: shared::device_gateway::DEVICE_INTERFACE_REVISION,
                rights: DEVICE_RIGHT_MAP_MMIO,
                operation_budget: 1,
                delegation_depth: 0,
                resource_units: 0,
                interface_id: shared::device_gateway::DEVICE_INTERFACE_ID,
            };
        }
        let handles = encode_initial_handle_plan(1, &intents).unwrap();
        [plan, context, handles, image]
    }

    fn test_pm_machine_handles(
        digest: [u8; 32],
        root_count: usize,
    ) -> &'static [MachineInitialHandlePolicy] {
        Box::leak(
            (0..root_count + if matches!(root_count, 4 | 9) { 2 } else { 1 })
                .map(|slot| MachineInitialHandlePolicy {
                    initial_handle_plan_digest: digest,
                    handle_index: slot as u32,
                    deadline_window_ticks: 10,
                    publication: if slot == root_count {
                        MachineHandlePublicationProfile::MachineFacet(MachineFacetPolicyProfile {
                            operation_set_id: BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
                            facet_policy_id: crate::qemu_virt_m1_c3::BOOT_CLOCK_FACET_POLICY_ID,
                        })
                    } else if slot == root_count + 1 && matches!(root_count, 4 | 9) {
                        MachineHandlePublicationProfile::Endpoint(
                            &crate::qemu_virt_m1_c3::PM_START_ENDPOINT_POLICY,
                        )
                    } else {
                        MachineHandlePublicationProfile::None
                    },
                })
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        )
    }

    fn normal_roots() -> [MachineBootRootProfile<'static>; 4] {
        let empty: &'static [shared::boot_policy::MachineInitialHandlePolicy] = &[];
        let dma: &'static [shared::boot_policy::MachineDriverDmaWindowProfile] = &[];
        let bulk: &'static [shared::boot_policy::MachineBulkBufferWindowProfile] = &[];
        core::array::from_fn(|index| {
            let [plan, context, handles, image] = test_root_objects(index, 7, 4, false);
            let handle_digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &handles);
            let pm_handles: &'static [MachineInitialHandlePolicy] = if index == 0 {
                test_pm_machine_handles(handle_digest, 4)
            } else {
                empty
            };
            MachineBootRootProfile {
                root_role_id: index as u64 + 1,
                direct_dependency_mask: match index {
                    0 => 0,
                    1 => 1,
                    2 => 1 << 1,
                    _ => 1 << 2,
                },
                pm_genesis: index == 0,
                memory_handoff_recipient: index == 1,
                root_image_plan_digest: boot_object_digest(BootObjectKind::RootImagePlan, &plan),
                execution_context_digest: boot_object_digest(
                    BootObjectKind::ExecutionContext,
                    &context,
                ),
                initial_handle_plan_digest: handle_digest,
                root_image_bytes_digest: boot_object_digest(BootObjectKind::RootImageBytes, &image),
                package_revision_digest: [50 + index as u8; 32],
                ready_contract_digest: if index == 0 {
                    shared::system_boot::pm_ready_contract_digest()
                } else {
                    [60 + index as u8; 32]
                },
                entry_contract: if index == 0 {
                    shared::system_boot::PM_ENTRY_CONTRACT_ID
                } else if index == 1 {
                    shared::system_boot::MM_ENTRY_CONTRACT_ID
                } else if index == 3 {
                    shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID
                } else {
                    EntryContractId::new([index as u8 + 1; 16]).unwrap()
                },
                execution_class: ExecutionClass::NativeRv64Integer,
                kernel_abi_revision: KERNEL_ABI_REVISION,
                trap_abi_class: TrapAbiClass::ScriptOsNative,
                startup_abi_revision: ROOT_STARTUP_ABI_REVISION,
                loader_policy_revision: 1,
                system_workspace_id: 7,
                workspace_generation: 1,
                identity_policy_revision: 1,
                charge_policy_revision: 1,
                grant_policy_revision: 1,
                initial_handle_count: pm_handles.len() as u32,
                launch_timeout_ticks: 100,
                layout_window_start: 0x4000_0000,
                layout_window_end: 0x8000_0000,
                max_stack_random_padding: 0x100,
                initial_handles: pm_handles,
                driver_dma_windows: dma,
                bulk_buffer_windows: bulk,
            }
        })
    }

    struct NormalFixture {
        approved: M1WorkspaceBootPolicyProfile<'static>,
        kernel: KernelElfArtifact,
        bytes: Vec<u8>,
    }

    fn normal_fixture() -> NormalFixture {
        let roots = Box::leak(Box::new(normal_roots()));
        let limits = MemoryPageLimits {
            virtual_pages: 1024,
            preserve_pages: 512,
            resident_pages: 256,
        };
        let root_memory: &'static mut [MachineBootRootMemoryPolicy; 4] =
            Box::leak(Box::new(core::array::from_fn(|index| {
                MachineBootRootMemoryPolicy {
                    root_role_id: roots[index].root_role_id,
                    limits,
                }
            })));
        let memory = Box::leak(Box::new(BootServiceSetMemoryPolicyProfile {
            workspace: limits,
            reserves: MachineMemoryReserves {
                machine_pages: 512,
                workspace_pages: 512,
                pager_pages: 128,
                reclaim_pages: 64,
            },
            roots: root_memory,
        }));
        let root_set = BootServiceSetPolicyProfile::new_with_runtime_memory(roots, memory).unwrap();
        let elf = crate::elf_page_template::tests::formal_fixture();
        let kernel_policy = KernelElfBuildPolicy {
            kernel_image_bytes_object: 17,
            stack_bytes: 64 * 1024,
            page_table_bytes: 256 * 1024,
        };
        let kernel = build_kernel_elf_artifact(&elf, kernel_policy).unwrap();
        let plan_digest = boot_object_digest(BootObjectKind::KernelBootstrapPlan, kernel.plan());
        let image_digest = boot_object_digest(BootObjectKind::KernelImageBytes, kernel.image());
        let revision = shared::boot_kernel::KernelBootstrapPlanView::parse(kernel.plan())
            .unwrap()
            .header()
            .kernel_revision_digest;
        let approved =
            M1WorkspaceBootPolicyProfile::new(false, root_set, revision, plan_digest, image_digest)
                .unwrap();
        let bytes = local_bundle_bytes(approved, &kernel, 7, None);
        NormalFixture {
            approved,
            kernel,
            bytes,
        }
    }

    fn local_bundle_bytes(
        approved: M1WorkspaceBootPolicyProfile<'_>,
        kernel: &KernelElfArtifact,
        generation_sequence: u64,
        mutation: Option<(usize, BootObjectKind, Vec<u8>)>,
    ) -> Vec<u8> {
        let roots = approved.roots().roots();
        let mut objects = Vec::new();
        for (index, root) in roots.iter().enumerate() {
            let device = approved.roles().len() == 9 && (index == 3 || index == 4);
            let [plan, context, handles, image] =
                test_root_objects(index, root.system_workspace_id, roots.len(), device);
            for (kind, digest, bytes) in [
                (
                    BootObjectKind::RootImagePlan,
                    root.root_image_plan_digest,
                    plan,
                ),
                (
                    BootObjectKind::ExecutionContext,
                    root.execution_context_digest,
                    context,
                ),
                (
                    BootObjectKind::InitialHandlePlan,
                    root.initial_handle_plan_digest,
                    handles,
                ),
                (
                    BootObjectKind::RootImageBytes,
                    root.root_image_bytes_digest,
                    image,
                ),
            ] {
                if !mutation
                    .as_ref()
                    .is_some_and(|(object_index, _, _)| *object_index == objects.len())
                {
                    assert_eq!(boot_object_digest(kind, &bytes), digest);
                }
                objects.push(BootBundleObject { kind, bytes });
            }
        }
        objects.push(BootBundleObject {
            kind: BootObjectKind::KernelBootstrapPlan,
            bytes: kernel.plan().to_vec(),
        });
        objects.push(BootBundleObject {
            kind: BootObjectKind::KernelImageBytes,
            bytes: kernel.image().to_vec(),
        });
        if let Some((index, kind, bytes)) = mutation {
            objects[index] = BootBundleObject { kind, bytes };
        }
        local_bundle_from_objects(roots, generation_sequence, objects)
    }

    fn local_bundle_from_objects(
        roots: &[MachineBootRootProfile<'_>],
        generation_sequence: u64,
        objects: Vec<BootBundleObject>,
    ) -> Vec<u8> {
        encode_boot_bundle(&BootBundleSpec {
            generation_sequence,
            roots: roots
                .iter()
                .enumerate()
                .map(|(index, root)| BootBundleRoot {
                    root_role_id: root.root_role_id,
                    pm_genesis: root.pm_genesis,
                    kernel_abi_revision: root.kernel_abi_revision,
                    root_image_plan_object: (index * 4) as u32,
                    execution_context_object: (index * 4 + 1) as u32,
                    initial_handle_plan_object: (index * 4 + 2) as u32,
                    dependencies: (0..index)
                        .filter(|previous| root.direct_dependency_mask & (1 << previous) != 0)
                        .map(|previous| previous as u32)
                        .collect(),
                })
                .collect(),
            objects,
        })
        .unwrap()
    }

    #[test]
    fn normal_assembler_approval_uses_original_local_pm_and_namespace_intents() {
        use crate::qemu_virt_m1_c3 as machine;
        // This selector fixture needs the current NORMAL scoped issuer, unlike the
        // older empty-Assembler bundle fixture used by unrelated tests below.
        let mut roots = normal_roots();
        roots[3].initial_handles = Box::leak(Box::new([MachineInitialHandlePolicy {
            initial_handle_plan_digest: roots[3].initial_handle_plan_digest,
            handle_index: 0,
            deadline_window_ticks: 10,
            publication: MachineHandlePublicationProfile::SystemLaunchIssuer(
                machine::assembler_normal_support_issuer_profile(
                    7,
                    1,
                    roots[3].root_role_id,
                    [1; 32],
                ),
            ),
        }]));
        roots[3].initial_handle_count = 1;
        let roots = Box::leak(Box::new(roots));
        let limits = MemoryPageLimits {
            virtual_pages: 1024,
            preserve_pages: 512,
            resident_pages: 256,
        };
        let rows = Box::leak(Box::new(core::array::from_fn::<_, 4, _>(|index| {
            MachineBootRootMemoryPolicy {
                root_role_id: roots[index].root_role_id,
                limits,
            }
        })));
        let memory = Box::leak(Box::new(BootServiceSetMemoryPolicyProfile {
            workspace: limits,
            roots: rows,
            ..machine::SYSTEM_MEMORY_POLICY
        }));
        let approved = M1WorkspaceBootPolicyProfile::new(
            false,
            BootServiceSetPolicyProfile::new_with_runtime_memory(roots, memory).unwrap(),
            [1; 32],
            [2; 32],
            [3; 32],
        )
        .unwrap();
        let intents = machine::m1_assembler_initial_handle_intents(false);
        let pm = *intents
            .iter()
            .find(|intent| intent.resource_key == machine::PM_START_RESOURCE_KEY)
            .unwrap();
        assert!(approved_pm_start_intent(
            approved,
            3,
            pm,
            MachineHandlePublicationProfile::None
        ));
        let mut wrong = pm;
        wrong.target_slot = shared::system_boot::ASSEMBLER_NORMAL_SUPPORT_TERMINAL_SLOT;
        assert!(!approved_pm_start_intent(
            approved,
            3,
            wrong,
            MachineHandlePublicationProfile::None
        ));
        let namespace =
            intents[shared::system_boot::assembler_namespace_provider_slot(false) as usize];
        let publication =
            MachineHandlePublicationProfile::Endpoint(&machine::NAMESPACE_ENDPOINT_POLICY);
        assert!(approved_namespace_provider_intent(
            approved,
            3,
            namespace,
            publication
        ));
        let mut wrong = namespace;
        wrong.target_slot = shared::system_boot::assembler_namespace_provider_slot(true);
        assert!(!approved_namespace_provider_intent(
            approved,
            3,
            wrong,
            publication
        ));
        assert!(!approved_namespace_provider_intent(
            approved,
            2,
            namespace,
            publication
        ));
        let mut wrong = namespace;
        wrong.interface_revision += 1;
        assert!(!approved_namespace_provider_intent(
            approved,
            3,
            wrong,
            publication
        ));
    }

    #[test]
    fn validates_approved_normal_four_root_bundle() {
        let fixture = normal_fixture();
        assert_eq!(
            validate_approved_local_bundle(&fixture.bytes, fixture.approved, &fixture.kernel, 7),
            Ok(())
        );
    }

    fn approval_with_memory(
        approved: M1WorkspaceBootPolicyProfile<'static>,
        workspace: MemoryPageLimits,
        limits: Vec<MemoryPageLimits>,
    ) -> M1WorkspaceBootPolicyProfile<'static> {
        let roots = approved.roots().roots();
        assert_eq!(roots.len(), limits.len());
        let root_memory: &'static [MachineBootRootMemoryPolicy] = Box::leak(
            roots
                .iter()
                .zip(limits)
                .map(|(root, limits)| MachineBootRootMemoryPolicy {
                    root_role_id: root.root_role_id,
                    limits,
                })
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        );
        let prior = *approved.roots().runtime_memory().unwrap();
        let memory = Box::leak(Box::new(BootServiceSetMemoryPolicyProfile {
            workspace,
            reserves: prior.reserves,
            roots: root_memory,
        }));
        let root_set = BootServiceSetPolicyProfile::new_with_runtime_memory(roots, memory).unwrap();
        M1WorkspaceBootPolicyProfile::new(
            approved.is_system(),
            root_set,
            approved.kernel_revision_digest(),
            approved.kernel_plan_digest(),
            approved.kernel_image_digest(),
        )
        .unwrap()
    }

    // This is a canonical finite SYSTEM source fixture, not the actual nine ELF producer.
    // The real StartupData selectors and the original finite heap allowance are exercised.
    #[test]
    fn approved_local_bundle_rejects_static_only_startup_memory() {
        use crate::boot_root::{
            encode_assembler_boot_provisioning_startup_data,
            encode_package_boot_provisioning_startup_data,
        };
        use shared::{bootstrap_catalog::CatalogBinding, system_boot::*};
        let fixture = system_fixture();
        let kernel = build_kernel_elf_artifact(
            &crate::elf_page_template::tests::formal_fixture(),
            KernelElfBuildPolicy {
                kernel_image_bytes_object: 37,
                stack_bytes: 64 * 1024,
                page_table_bytes: 256 * 1024,
            },
        )
        .unwrap();
        let mut trust = vec![0; shared::package_record::POLICY_MAX_BYTES];
        let len = crate::test_machine_manifest()
            .provenance_policy()
            .write_preimage_component(&mut trust)
            .unwrap();
        trust.truncate(len);
        for (catalog_bytes, explicit_scratch_pages) in [(146, 64), (154_532, 96)] {
            let binding = CatalogBinding::new([1; 32], [2; 32], catalog_bytes, [3; 32]).unwrap();
            let source = BootBundleView::parse(&fixture.bytes).unwrap();
            let mut objects: Vec<_> = (0..source.header().object_count as usize)
                .map(|index| BootBundleObject {
                    kind: source.object(index).unwrap().kind,
                    bytes: source.object_bytes(index).unwrap().to_vec(),
                })
                .collect();
            let mut roots = fixture.root_set.roots().to_vec();
            for (index, entry, startup) in [
                (
                    7,
                    PACKAGE_ENTRY_CONTRACT_ID,
                    encode_package_boot_provisioning_startup_data(
                        PACKAGE_ENTRY_CONTRACT_ID,
                        binding,
                        &trust,
                    )
                    .unwrap(),
                ),
                (
                    8,
                    ASSEMBLER_ENTRY_CONTRACT_ID,
                    encode_assembler_boot_provisioning_startup_data(
                        ASSEMBLER_ENTRY_CONTRACT_ID,
                        binding,
                        &crate::boot_root::encode_provenance_trust_preimage(
                            crate::qemu_virt_m1_c3::PROVENANCE_TRUST_POLICY_EPOCH,
                            crate::test_provenance_keys(),
                        )
                        .unwrap(),
                    )
                    .unwrap(),
                ),
            ] {
                let bytes = test_root_objects_with_startup(index, 8, 9, false, startup);
                roots[index].entry_contract = entry;
                for (offset, bytes) in bytes.into_iter().enumerate() {
                    objects[index * 4 + offset].bytes = bytes;
                }
                let digest = |offset: usize| {
                    boot_object_digest(
                        objects[index * 4 + offset].kind,
                        &objects[index * 4 + offset].bytes,
                    )
                };
                roots[index].root_image_plan_digest = digest(0);
                roots[index].execution_context_digest = digest(1);
                roots[index].initial_handle_plan_digest = digest(2);
                roots[index].root_image_bytes_digest = digest(3);
            }
            let bytes = local_bundle_from_objects(&roots, 7, objects);
            let roots = Box::leak(roots.into_boxed_slice());
            let prior_memory = Box::leak(Box::new(*fixture.root_set.runtime_memory().unwrap()));
            let roots_set =
                BootServiceSetPolicyProfile::new_with_runtime_memory(roots, prior_memory).unwrap();
            let approved = M1WorkspaceBootPolicyProfile::new(
                true,
                roots_set,
                fixture.approved.kernel_revision_digest(),
                fixture.approved.kernel_plan_digest(),
                fixture.approved.kernel_image_digest(),
            )
            .unwrap();
            let bundle = BootBundleView::parse(&bytes).unwrap();
            let static_usage: Vec<_> = (0..9)
                .map(|index| {
                    RootImagePlanView::parse(bundle.object_bytes(index * 4).unwrap())
                        .unwrap()
                        .memory_page_usage()
                        .unwrap()
                })
                .collect();
            let mut static_total = MemoryPageLimits {
                virtual_pages: 0,
                preserve_pages: 0,
                resident_pages: 0,
            };
            for usage in static_usage.iter().copied() {
                add_memory_usage(&mut static_total, usage);
            }
            let static_only = approval_with_memory(approved, static_total, static_usage.clone());
            assert_eq!(
                validate_approved_local_bundle(&bytes, static_only, &kernel, 7),
                Err(M1BootSourceEncodeError::ApprovalMismatch),
                "static-only Catalog {catalog_bytes}"
            );
            let mut minimum = static_usage.clone();
            add_memory_usage(
                &mut minimum[7],
                MemoryPageLimits {
                    virtual_pages: 512,
                    preserve_pages: 512,
                    resident_pages: 512,
                },
            );
            add_memory_usage(
                &mut minimum[8],
                MemoryPageLimits {
                    virtual_pages: 40,
                    preserve_pages: 40,
                    resident_pages: 40,
                },
            );
            let mut total = MemoryPageLimits {
                virtual_pages: 0,
                preserve_pages: 0,
                resident_pages: 0,
            };
            for usage in minimum.iter().copied() {
                add_memory_usage(&mut total, usage);
            }
            let check = |workspace, limits| {
                validate_approved_local_bundle(
                    &bytes,
                    approval_with_memory(approved, workspace, limits),
                    &kernel,
                    7,
                )
            };
            assert_eq!(check(total, minimum.clone()), Ok(()));
            let mut scratch_only = minimum.clone();
            scratch_only[7].preserve_pages =
                static_usage[7].preserve_pages + explicit_scratch_pages;
            scratch_only[7].resident_pages =
                static_usage[7].resident_pages + explicit_scratch_pages;
            assert_eq!(
                check(total, scratch_only),
                Err(M1BootSourceEncodeError::ApprovalMismatch),
                "explicit scratch only, Catalog {catalog_bytes}"
            );
            for index in [7, 8] {
                for dimension in 0..3 {
                    let mut limits = minimum.clone();
                    lower_memory_dimension(&mut limits[index], dimension);
                    assert_eq!(
                        check(total, limits),
                        Err(M1BootSourceEncodeError::ApprovalMismatch),
                        "Catalog {catalog_bytes}, root {index}, dimension {dimension}"
                    );
                }
            }
            for dimension in 0..3 {
                let mut workspace = total;
                lower_memory_dimension(&mut workspace, dimension);
                assert_eq!(
                    check(workspace, minimum.clone()),
                    Err(M1BootSourceEncodeError::ApprovalMismatch),
                    "Catalog {catalog_bytes}, workspace dimension {dimension}"
                );
            }
            assert_eq!(check(total, vec![total; 9]), Ok(()));
        }
    }

    fn add_memory_usage(total: &mut MemoryPageLimits, usage: MemoryPageLimits) {
        total.virtual_pages += usage.virtual_pages;
        total.preserve_pages += usage.preserve_pages;
        total.resident_pages += usage.resident_pages;
    }

    fn lower_memory_dimension(limits: &mut MemoryPageLimits, dimension: usize) {
        let value = match dimension {
            0 => &mut limits.virtual_pages,
            1 => &mut limits.preserve_pages,
            _ => &mut limits.resident_pages,
        };
        *value = value.checked_sub(1).expect("fixture usage is nonzero");
    }

    #[test]
    fn approved_local_bundle_memory_usage_fits_root_and_workspace_limits() {
        let normal = normal_fixture();
        let system = system_fixture();
        let formal = crate::elf_page_template::tests::formal_fixture();
        let system_kernel = build_kernel_elf_artifact(
            &formal,
            KernelElfBuildPolicy {
                kernel_image_bytes_object: 37,
                stack_bytes: 64 * 1024,
                page_table_bytes: 256 * 1024,
            },
        )
        .unwrap();

        let check = |approved: M1WorkspaceBootPolicyProfile<'static>,
                     bytes: &[u8],
                     kernel: &KernelElfArtifact| {
            let bundle = BootBundleView::parse(bytes).unwrap();
            let mut usage: Vec<_> = (0..approved.roots().roots().len())
                .map(|index| {
                    RootImagePlanView::parse(bundle.object_bytes(index * 4).unwrap())
                        .unwrap()
                        .memory_page_usage()
                        .unwrap()
                })
                .collect();
            if approved.is_system() {
                add_memory_usage(
                    &mut usage[7],
                    MemoryPageLimits {
                        virtual_pages: 512,
                        preserve_pages: 512,
                        resident_pages: 512,
                    },
                );
            }
            add_memory_usage(
                &mut usage[if approved.is_system() { 8 } else { 3 }],
                MemoryPageLimits {
                    virtual_pages: 40,
                    preserve_pages: 40,
                    resident_pages: 40,
                },
            );
            let mut total = MemoryPageLimits {
                virtual_pages: 0,
                preserve_pages: 0,
                resident_pages: 0,
            };
            for item in usage.iter().copied() {
                add_memory_usage(&mut total, item);
            }
            assert_eq!(
                validate_approved_local_bundle(bytes, approved, kernel, 7),
                Ok(())
            );

            let exact = approval_with_memory(approved, total, usage.clone());
            assert_eq!(
                validate_approved_local_bundle(bytes, exact, kernel, 7),
                Ok(())
            );
            for root_index in 0..usage.len() {
                for dimension in 0..3 {
                    let mut limits = usage.clone();
                    lower_memory_dimension(&mut limits[root_index], dimension);
                    let approval = approval_with_memory(approved, total, limits);
                    assert_eq!(
                        validate_approved_local_bundle(bytes, approval, kernel, 7),
                        Err(M1BootSourceEncodeError::ApprovalMismatch),
                        "root {root_index}, memory dimension {dimension}"
                    );
                }
            }
            for dimension in 0..3 {
                let mut workspace = total;
                lower_memory_dimension(&mut workspace, dimension);
                let approval = approval_with_memory(approved, workspace, usage.clone());
                assert_eq!(
                    validate_approved_local_bundle(bytes, approval, kernel, 7),
                    Err(M1BootSourceEncodeError::ApprovalMismatch),
                    "workspace memory dimension {dimension}"
                );
            }

            // Child ceilings may overlap; admission sums plan plus necessary startup demand.
            let overlapping = vec![total; usage.len()];
            let approval = approval_with_memory(approved, total, overlapping);
            assert_eq!(
                validate_approved_local_bundle(bytes, approval, kernel, 7),
                Ok(())
            );
        };

        check(normal.approved, &normal.bytes, &normal.kernel);
        check(system.approved, &system.bytes, &system_kernel);
    }

    #[test]
    fn rejects_legacy_pm_grants_even_when_machine_profile_approves_their_digest() {
        let fixture = normal_fixture();
        let old_handles = test_root_objects(0, 7, 7, false)[2].clone();
        let digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &old_handles);
        let approval = normal_with_changed_root(&fixture, |root| {
            root.initial_handle_plan_digest = digest;
            root.initial_handle_count = 8;
            root.initial_handles = test_pm_machine_handles(digest, 7);
        });
        let bytes = local_bundle_bytes(
            approval,
            &fixture.kernel,
            7,
            Some((2, BootObjectKind::InitialHandlePlan, old_handles)),
        );
        assert!(BootBundleView::parse(&bytes).is_ok());
        assert_eq!(
            validate_approved_local_bundle(&bytes, approval, &fixture.kernel, 7),
            Err(M1BootSourceEncodeError::ApprovalMismatch)
        );
    }

    #[test]
    fn rejects_pm_permit_for_a_different_local_root() {
        let fixture = normal_fixture();
        let mut handles = test_root_objects(0, 7, 4, false)[2].clone();
        let source_root_index = shared::boot_root::INITIAL_HANDLE_PLAN_HEADER_BYTES
            + shared::boot_root::INITIAL_HANDLE_RECORD_BYTES
            + 16;
        handles[source_root_index..source_root_index + 4].copy_from_slice(&2u32.to_le_bytes());
        assert!(InitialHandlePlanView::parse(&handles).is_ok());
        let digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &handles);
        let approval = normal_with_changed_root(&fixture, |root| {
            root.initial_handle_plan_digest = digest;
            root.initial_handles = test_pm_machine_handles(digest, 4);
        });
        let bytes = local_bundle_bytes(
            approval,
            &fixture.kernel,
            7,
            Some((2, BootObjectKind::InitialHandlePlan, handles)),
        );
        assert_eq!(
            validate_approved_local_bundle(&bytes, approval, &fixture.kernel, 7),
            Err(M1BootSourceEncodeError::ApprovalMismatch)
        );
    }

    #[test]
    fn rejects_reapproved_pm_startup_for_the_other_workspace_roster() {
        let fixture = normal_fixture();
        let system_startup_image = test_root_objects(0, 7, 9, false)[3].clone();
        let digest = boot_object_digest(BootObjectKind::RootImageBytes, &system_startup_image);
        let approval = normal_with_changed_root(&fixture, |root| {
            root.root_image_bytes_digest = digest;
        });
        let bytes = local_bundle_bytes(
            approval,
            &fixture.kernel,
            7,
            Some((3, BootObjectKind::RootImageBytes, system_startup_image)),
        );
        assert!(BootBundleView::parse(&bytes).is_ok());
        assert_eq!(
            validate_approved_local_bundle(&bytes, approval, &fixture.kernel, 7),
            Err(M1BootSourceEncodeError::ApprovalMismatch)
        );
    }

    fn normal_with_changed_root(
        fixture: &NormalFixture,
        change: impl FnOnce(&mut MachineBootRootProfile<'static>),
    ) -> M1WorkspaceBootPolicyProfile<'static> {
        let roots = Box::leak(Box::new(normal_roots()));
        change(&mut roots[0]);
        let memory = fixture.approved.roots().runtime_memory().unwrap();
        let root_set = BootServiceSetPolicyProfile::new_with_runtime_memory(roots, memory).unwrap();
        M1WorkspaceBootPolicyProfile::new(
            false,
            root_set,
            fixture.approved.kernel_revision_digest(),
            fixture.approved.kernel_plan_digest(),
            fixture.approved.kernel_image_digest(),
        )
        .unwrap()
    }

    #[test]
    fn rejects_approved_root_metadata_that_disagrees_with_decoded_objects() {
        let fixture = normal_fixture();
        for approval in [
            normal_with_changed_root(&fixture, |root| root.package_revision_digest = [99; 32]),
            normal_with_changed_root(&fixture, |root| {
                root.entry_contract = EntryContractId::new([99; 16]).unwrap()
            }),
            normal_with_changed_root(&fixture, |root| root.identity_policy_revision = 2),
            normal_with_changed_root(&fixture, |root| root.grant_policy_revision = 2),
        ] {
            assert_eq!(
                validate_approved_local_bundle(&fixture.bytes, approval, &fixture.kernel, 7),
                Err(M1BootSourceEncodeError::ApprovalMismatch)
            );
        }
    }

    #[test]
    fn rejects_malformed_root_object_even_when_its_digest_is_approved() {
        let fixture = normal_fixture();
        let mut bad_plan = test_root_objects(0, 7, 4, false)[0].clone();
        bad_plan[0] ^= 1;
        let approval = normal_with_changed_root(&fixture, |root| {
            root.root_image_plan_digest =
                boot_object_digest(BootObjectKind::RootImagePlan, &bad_plan)
        });
        let bytes = local_bundle_bytes(
            approval,
            &fixture.kernel,
            7,
            Some((0, BootObjectKind::RootImagePlan, bad_plan)),
        );
        assert!(BootBundleView::parse(&bytes).is_ok());
        assert_eq!(
            validate_approved_local_bundle(&bytes, approval, &fixture.kernel, 7),
            Err(M1BootSourceEncodeError::ApprovalMismatch)
        );
    }

    #[test]
    fn rejects_handle_source_that_disagrees_with_approved_publication() {
        let fixture = normal_fixture();
        let device_handles = test_root_objects(0, 7, 4, true)[2].clone();
        let digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &device_handles);
        let approval = normal_with_changed_root(&fixture, |root| {
            root.initial_handle_plan_digest = digest;
            root.initial_handles = test_pm_machine_handles(digest, 4);
        });
        let bytes = local_bundle_bytes(
            approval,
            &fixture.kernel,
            7,
            Some((2, BootObjectKind::InitialHandlePlan, device_handles)),
        );
        assert!(BootBundleView::parse(&bytes).is_ok());
        assert_eq!(
            validate_approved_local_bundle(&bytes, approval, &fixture.kernel, 7),
            Err(M1BootSourceEncodeError::ApprovalMismatch)
        );
    }

    #[test]
    fn rejects_forged_normal_root_dependency_and_object_records() {
        let fixture = normal_fixture();
        for bytes in [
            local_bundle_bytes(
                fixture.approved,
                &fixture.kernel,
                7,
                Some((0, BootObjectKind::RootImagePlan, vec![0xaa])),
            ),
            local_bundle_bytes(
                fixture.approved,
                &fixture.kernel,
                7,
                Some((5, BootObjectKind::ExecutionContext, vec![0xbb])),
            ),
            local_bundle_bytes(
                fixture.approved,
                &fixture.kernel,
                7,
                Some((15, BootObjectKind::RootImageBytes, vec![0xcc])),
            ),
        ] {
            assert_eq!(
                validate_approved_local_bundle(&bytes, fixture.approved, &fixture.kernel, 7),
                Err(M1BootSourceEncodeError::ApprovalMismatch)
            );
        }
        let mut forged_root = fixture.bytes.clone();
        forged_root[shared::boot_bundle::BOOT_BUNDLE_HEADER_BYTES] = 5;
        assert_eq!(
            validate_approved_local_bundle(&forged_root, fixture.approved, &fixture.kernel, 7),
            Err(M1BootSourceEncodeError::ApprovalMismatch)
        );
        let view = BootBundleView::parse(&fixture.bytes).unwrap();
        let mut forged_digest = fixture.bytes.clone();
        let digest_offset = view.header().object_table_offset as usize + 24;
        forged_digest[digest_offset] ^= 0x80;
        assert!(validate_approved_local_bundle(
            &forged_digest,
            fixture.approved,
            &fixture.kernel,
            7
        )
        .is_err());
        let mut forged_dependency = fixture.bytes.clone();
        let dependency_offset = shared::boot_bundle::BOOT_BUNDLE_HEADER_BYTES
            + 4 * shared::boot_bundle::BOOT_ROOT_RECORD_BYTES;
        forged_dependency[dependency_offset..dependency_offset + 4]
            .copy_from_slice(&2u32.to_le_bytes());
        assert!(validate_approved_local_bundle(
            &forged_dependency,
            fixture.approved,
            &fixture.kernel,
            7
        )
        .is_err());
    }

    #[test]
    fn rejects_normal_kernel_pair_and_generation_mismatch() {
        let fixture = normal_fixture();
        let bytes = local_bundle_bytes(
            fixture.approved,
            &fixture.kernel,
            7,
            Some((17, BootObjectKind::KernelImageBytes, vec![0xdd])),
        );
        assert_eq!(
            validate_approved_local_bundle(&bytes, fixture.approved, &fixture.kernel, 7),
            Err(M1BootSourceEncodeError::ApprovalMismatch)
        );
        let wrong_generation = local_bundle_bytes(fixture.approved, &fixture.kernel, 8, None);
        assert_eq!(
            validate_approved_local_bundle(&wrong_generation, fixture.approved, &fixture.kernel, 7),
            Err(M1BootSourceEncodeError::ApprovalMismatch)
        );
    }

    fn system_roots() -> [MachineBootRootProfile<'static>; 9] {
        core::array::from_fn(|index| {
            let [plan, context, handle_bytes, image] =
                test_root_objects(index, 8, 9, index == 3 || index == 4);
            let initial_handle_plan_digest =
                boot_object_digest(BootObjectKind::InitialHandlePlan, &handle_bytes);
            let handles: &'static [MachineInitialHandlePolicy] = match index {
                0 => test_pm_machine_handles(initial_handle_plan_digest, 9),
                3 | 4 => {
                    let (device_class, normal_block_start_lba, logical_block_bytes) = if index == 3
                    {
                        (DeviceClass::Block, 1, 512)
                    } else {
                        (DeviceClass::Entropy, 0, 0)
                    };
                    Box::leak(Box::new([MachineInitialHandlePolicy {
                        initial_handle_plan_digest,
                        handle_index: 0,
                        deadline_window_ticks: 10,
                        publication: MachineHandlePublicationProfile::Device(
                            MachineDevicePolicyProfile {
                                platform_resource_digest: [0xb0 + index as u8; 32],
                                device_class,
                                isolation: DmaIsolation::NoIommuBounce,
                                grant_rights: DEVICE_RIGHT_MAP_MMIO,
                                activation_policy_revision: 1,
                                normal_block_start_lba,
                                logical_block_bytes,
                            },
                        ),
                    }]))
                }
                8 => Box::leak(Box::new([MachineInitialHandlePolicy {
                    initial_handle_plan_digest,
                    handle_index: 0,
                    deadline_window_ticks: 10,
                    publication: MachineHandlePublicationProfile::SystemLaunchIssuer(
                        crate::qemu_virt_m1_c3::assembler_system_issuer_profile(8, 1, 9),
                    ),
                }])),
                _ => &[],
            };
            let dependency_mask = match index {
                0 => 0,
                1 => 1,
                2 => 1 << 1,
                3 | 4 => 1 << 2,
                5 => (1 << 2) | (1 << 3),
                6 => (1 << 2) | (1 << 4),
                7 => (1 << 2) | (1 << 5),
                _ => (1 << 2) | (1 << 5) | (1 << 7),
            };
            MachineBootRootProfile {
                root_role_id: index as u64 + 1,
                direct_dependency_mask: dependency_mask,
                pm_genesis: index == 0,
                memory_handoff_recipient: index == 1,
                root_image_plan_digest: boot_object_digest(BootObjectKind::RootImagePlan, &plan),
                execution_context_digest: boot_object_digest(
                    BootObjectKind::ExecutionContext,
                    &context,
                ),
                initial_handle_plan_digest,
                root_image_bytes_digest: boot_object_digest(BootObjectKind::RootImageBytes, &image),
                package_revision_digest: [50 + index as u8; 32],
                ready_contract_digest: if index == 0 {
                    shared::system_boot::pm_ready_contract_digest()
                } else {
                    [0x60 + index as u8; 32]
                },
                entry_contract: match index {
                    0 => shared::system_boot::PM_ENTRY_CONTRACT_ID,
                    1 => shared::system_boot::MM_ENTRY_CONTRACT_ID,
                    7 => shared::system_boot::PACKAGE_ENTRY_CONTRACT_ID,
                    8 => shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID,
                    _ => EntryContractId::new([index as u8 + 1; 16]).unwrap(),
                },
                execution_class: ExecutionClass::NativeRv64Integer,
                kernel_abi_revision: KERNEL_ABI_REVISION,
                trap_abi_class: TrapAbiClass::ScriptOsNative,
                startup_abi_revision: ROOT_STARTUP_ABI_REVISION,
                loader_policy_revision: 1,
                system_workspace_id: 8,
                workspace_generation: 1,
                identity_policy_revision: 1,
                charge_policy_revision: 1,
                grant_policy_revision: 1,
                initial_handle_count: handles.len() as u32,
                launch_timeout_ticks: 100,
                layout_window_start: 0x4000_0000,
                layout_window_end: 0x8000_0000,
                max_stack_random_padding: 0x100,
                initial_handles: handles,
                driver_dma_windows: &[],
                bulk_buffer_windows: &[],
            }
        })
    }

    struct SystemFixture {
        root_set: BootServiceSetPolicyProfile<'static>,
        approved: M1WorkspaceBootPolicyProfile<'static>,
        kernel: KernelElfArtifact,
        bytes: Vec<u8>,
    }

    fn system_fixture() -> SystemFixture {
        let roots = Box::leak(Box::new(system_roots()));
        let limits = MemoryPageLimits {
            virtual_pages: 1024,
            preserve_pages: 1024,
            resident_pages: 1024,
        };
        let root_memory: &'static mut [MachineBootRootMemoryPolicy; 9] =
            Box::leak(Box::new(core::array::from_fn(|index| {
                MachineBootRootMemoryPolicy {
                    root_role_id: roots[index].root_role_id,
                    limits,
                }
            })));
        let memory = Box::leak(Box::new(BootServiceSetMemoryPolicyProfile {
            workspace: limits,
            reserves: MachineMemoryReserves {
                machine_pages: 512,
                workspace_pages: 512,
                pager_pages: 128,
                reclaim_pages: 64,
            },
            roots: root_memory,
        }));
        let root_set = BootServiceSetPolicyProfile::new_with_runtime_memory(roots, memory).unwrap();
        let elf = crate::elf_page_template::tests::formal_fixture();
        let kernel = build_kernel_elf_artifact(
            &elf,
            KernelElfBuildPolicy {
                kernel_image_bytes_object: 37,
                stack_bytes: 64 * 1024,
                page_table_bytes: 256 * 1024,
            },
        )
        .unwrap();
        let plan_digest = boot_object_digest(BootObjectKind::KernelBootstrapPlan, kernel.plan());
        let image_digest = boot_object_digest(BootObjectKind::KernelImageBytes, kernel.image());
        let revision = shared::boot_kernel::KernelBootstrapPlanView::parse(kernel.plan())
            .unwrap()
            .header()
            .kernel_revision_digest;
        let approved =
            M1WorkspaceBootPolicyProfile::new(true, root_set, revision, plan_digest, image_digest)
                .unwrap();
        let bytes = local_bundle_bytes(approved, &kernel, 7, None);
        SystemFixture {
            root_set,
            approved,
            kernel,
            bytes,
        }
    }

    fn make_topology(
        system: M1WorkspaceBootPolicyProfile<'static>,
        normal: M1WorkspaceBootPolicyProfile<'static>,
    ) -> M1BootTopologyPolicyProfile<'static> {
        let bindings: [M1RawStoreCallerBinding; 9] =
            core::array::from_fn(|index| M1RawStoreCallerBinding {
                caller: M1_RAW_STORE_CALLERS[index],
                domain: RawStoreDomainId::new(index as u64 + 1).unwrap(),
                operation_mask: 1,
            });
        M1BootTopologyPolicyProfile::new(
            system,
            normal,
            M1RawStorePolicyProfile::new(&bindings).unwrap(),
        )
        .unwrap()
    }

    // Only common physical/public provisioning data is reused from C4. The topology below is
    // synthetic host input, not a production M1 approval or immutable machine configuration.
    fn machine_with(
        topology: M1BootTopologyPolicyProfile<'static>,
        placement: [shared::boot_kernel::KernelBootstrapPlacementProfile; 2],
        slots: [shared::machine_generation::MachineBootRange; 2],
        aperture: shared::boot_kernel::KernelDeviceApertureProfile,
    ) -> Option<MachineGenerationManifest<'static, 'static>> {
        let common = crate::test_machine_manifest();
        MachineGenerationManifest::new_m1(
            common.machine_policy_epoch(),
            common.boot_resource(),
            common.block_resource_digest(),
            common.logical_block_bytes(),
            common.control_pages(),
            slots,
            placement,
            aperture,
            common.candidate_attempt_ceiling(),
            common.trusted_keys(),
            common.provenance_policy().epoch(),
            common.provenance_policy().keys(),
            topology,
            common.bootstrap_catalog_binding(),
        )
    }

    fn machine_for(
        topology: M1BootTopologyPolicyProfile<'static>,
    ) -> MachineGenerationManifest<'static, 'static> {
        let common = crate::test_machine_manifest();
        let placement = common.kernel_bootstrap_profile().unwrap();
        machine_with(
            topology,
            [placement; 2],
            common.slots(),
            common.kernel_device_aperture(),
        )
        .unwrap()
    }

    fn synthetic_root_provenance(
        package_revision_digest: [u8; 32],
        epoch: u64,
        signing: &SigningKey,
    ) -> [u8; BUILD_PROVENANCE_BYTES] {
        let payload = BuildProvenancePayload {
            trust_policy_epoch: epoch,
            package_revision_digest,
            source_revision_digest: [0x71; 32],
            source_content_digest: [0x72; 32],
            compiler_identity_digest: [0x73; 32],
            target_spec_digest: [0x74; 32],
            cargo_invocation_digest: [0x75; 32],
            codegen_flags_digest: [0x76; 32],
            linker_script_digest: [0x77; 32],
            build_environment_digest: [0x78; 32],
            builder_identity: [0x79; 32],
        };
        let key_id = provenance_signing_key_id(signing.verifying_key().to_bytes());
        let prefix = encode_build_provenance_signed_prefix(payload, key_id).unwrap();
        encode_build_provenance_attestation(prefix, signing.sign(&prefix).to_bytes()).unwrap()
    }

    fn synthetic_provenance_set(
        profile: M1WorkspaceBootPolicyProfile<'static>,
        epoch: u64,
        signing: &SigningKey,
    ) -> Vec<[u8; BUILD_PROVENANCE_BYTES]> {
        profile
            .roots()
            .roots()
            .iter()
            .map(|root| synthetic_root_provenance(root.package_revision_digest, epoch, signing))
            .collect()
    }

    pub(crate) fn approved_machine_fixture() -> MachineGenerationManifest<'static, 'static> {
        machine_for(make_topology(
            system_fixture().approved,
            normal_fixture().approved,
        ))
    }

    #[test]
    fn m1_machine_preimage_has_complete_v6_order_and_explicit_classification() {
        let manifest = approved_machine_fixture();
        manifest.validate().unwrap();
        assert!(manifest.boot_service_set_policy().is_none());
        assert!(manifest.kernel_bootstrap_profile().is_none());
        let topology = manifest.m1_boot_topology().unwrap();
        let placements = manifest.m1_kernel_bootstrap_profiles().unwrap();
        assert_eq!(placements[0], placements[1]); // Different VMs can use identical GPA geometry.
        let mut bytes = b"SOS.boot-machine-policy.v6\0".to_vec();
        bytes.push(2);
        bytes.extend_from_slice(&manifest.machine_policy_epoch().to_le_bytes());
        bytes.extend_from_slice(&manifest.block_resource_digest());
        bytes.extend_from_slice(&manifest.logical_block_bytes().to_le_bytes());
        for range in manifest.control_pages().into_iter().chain(manifest.slots()) {
            bytes.extend_from_slice(&range.start_lba().to_le_bytes());
            bytes.extend_from_slice(&range.block_count().to_le_bytes());
        }
        for placement in placements {
            for window in placement.windows() {
                bytes.extend_from_slice(&window.start().to_le_bytes());
                bytes.extend_from_slice(&window.end().to_le_bytes());
            }
        }
        bytes.extend_from_slice(&manifest.kernel_device_aperture().start().to_le_bytes());
        bytes.extend_from_slice(&manifest.kernel_device_aperture().end().to_le_bytes());
        bytes.extend_from_slice(&manifest.candidate_attempt_ceiling().to_le_bytes());
        bytes.extend_from_slice(&(manifest.trusted_keys().len() as u32).to_le_bytes());
        for key in manifest.trusted_keys() {
            bytes.extend_from_slice(&key.key_id());
            bytes.extend_from_slice(&key.public_key());
        }
        let provenance = manifest.provenance_policy();
        bytes.extend_from_slice(&provenance.epoch().to_le_bytes());
        bytes.extend_from_slice(&(provenance.keys().len() as u32).to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        for key in provenance.keys() {
            bytes.extend_from_slice(&key.key_id());
            bytes.extend_from_slice(&key.public_key());
        }
        bytes.extend_from_slice(&topology.policy_digest());
        bytes.extend_from_slice(&manifest.bootstrap_catalog_binding().to_bytes());
        assert_eq!(manifest.policy_digest(), *blake3::hash(&bytes).as_bytes());
        let first = M1BootSourcePolicy::from_manifest(manifest, 7).unwrap();
        let next = M1BootSourcePolicy::from_manifest(manifest, 8).unwrap();
        assert_eq!(first.topology_policy_digest, next.topology_policy_digest);
        assert_eq!(first.system_workspace_id, 8);
        assert_eq!(first.normal_workspace_id, 7);
        assert_eq!(
            first.protected_slot_bytes,
            manifest.slots()[0].bytes(512).unwrap()
        );
        assert!(M1BootSourcePolicy::from_manifest(manifest, 0).is_none());
        assert!(M1BootSourcePolicy::from_manifest(crate::test_machine_manifest(), 7).is_none());
    }

    #[test]
    fn m1_machine_binds_both_placements_and_topology_without_cross_vm_alias_rule() {
        use shared::boot_kernel::{
            KernelBootstrapPlacementProfile, KernelBootstrapPlacementWindow,
        };
        let manifest = approved_machine_fixture();
        let topology = manifest.m1_boot_topology().unwrap();
        let placements = manifest.m1_kernel_bootstrap_profiles().unwrap();
        let shifted = KernelBootstrapPlacementProfile::new([
            KernelBootstrapPlacementWindow::new(0x4000_1000, 0x6000_0000).unwrap(),
            placements[0].windows()[1],
            placements[0].windows()[2],
        ])
        .unwrap();
        for index in 0..2 {
            let mut changed = placements;
            changed[index] = shifted;
            let value = machine_with(
                topology,
                changed,
                manifest.slots(),
                manifest.kernel_device_aperture(),
            )
            .unwrap();
            assert_ne!(value.policy_digest(), manifest.policy_digest());
        }
        let aperture_overlap = KernelBootstrapPlacementProfile::new([
            KernelBootstrapPlacementWindow::new(0x2000_0000, 0x2020_0000).unwrap(),
            placements[0].windows()[1],
            placements[0].windows()[2],
        ])
        .unwrap();
        assert!(machine_with(
            topology,
            [aperture_overlap, placements[1]],
            manifest.slots(),
            manifest.kernel_device_aperture()
        )
        .is_none());
        assert!(machine_with(
            topology,
            [placements[0], aperture_overlap],
            manifest.slots(),
            manifest.kernel_device_aperture()
        )
        .is_some());
        for system in [true, false] {
            let original = if system {
                topology.system()
            } else {
                topology.normal()
            };
            let altered = M1WorkspaceBootPolicyProfile::new(
                system,
                original.roots(),
                [0x91; 32],
                original.kernel_plan_digest(),
                original.kernel_image_digest(),
            )
            .unwrap();
            let changed = if system {
                make_topology(altered, topology.normal())
            } else {
                make_topology(topology.system(), altered)
            };
            assert_ne!(
                machine_for(changed).policy_digest(),
                manifest.policy_digest()
            );
        }
        for index in 0..9 {
            for mask_change in [false, true] {
                let mut bindings = topology.raw_store().bindings();
                if mask_change {
                    bindings[index].operation_mask = 3;
                } else {
                    bindings[index].domain = RawStoreDomainId::new(100 + index as u64).unwrap();
                }
                let changed = M1BootTopologyPolicyProfile::new(
                    topology.system(),
                    topology.normal(),
                    M1RawStorePolicyProfile::new(&bindings).unwrap(),
                )
                .unwrap();
                assert_ne!(
                    machine_for(changed).policy_digest(),
                    manifest.policy_digest()
                );
            }
        }
    }

    #[test]
    fn m1_machine_slot_bound_uses_complete_source_capacity() {
        use shared::machine_generation::MachineBootRange;
        let manifest = approved_machine_fixture();
        let topology = manifest.m1_boot_topology().unwrap();
        let placements = manifest.m1_kernel_bootstrap_profiles().unwrap();
        let capacity =
            M1_BOOT_SOURCE_SLOT_OFFSET + shared::m1_boot_source::MAX_M1_BOOT_SOURCE_BYTES;
        let max_blocks = capacity / 512;
        let slots = |blocks| {
            [
                MachineBootRange::new(2048, blocks).unwrap(),
                MachineBootRange::new(2048 + blocks, blocks).unwrap(),
            ]
        };
        for blocks in [16, 128 * 1024 * 1024 / 512, max_blocks] {
            let value = machine_with(
                topology,
                placements,
                slots(blocks),
                manifest.kernel_device_aperture(),
            )
            .unwrap();
            value.validate().unwrap();
            assert_eq!(
                M1BootSourcePolicy::from_manifest(value, 7)
                    .unwrap()
                    .protected_slot_bytes,
                blocks * 512
            );
        }
        for blocks in [8, max_blocks + 1, u64::MAX / 512 + 1] {
            assert!(machine_with(
                topology,
                placements,
                slots(blocks),
                manifest.kernel_device_aperture()
            )
            .is_none());
        }
        let mut mismatched = slots(16);
        mismatched[1] = MachineBootRange::new(mismatched[1].start_lba(), 17).unwrap();
        assert!(machine_with(
            topology,
            placements,
            mismatched,
            manifest.kernel_device_aperture()
        )
        .is_none());
    }

    #[test]
    fn approved_m1_source_reconciles_system_and_normal_bundles() {
        let system = system_fixture();
        let normal = normal_fixture();
        let topology = make_topology(system.approved, normal.approved);
        // These root profiles and attestations are synthetic host fixtures. They exercise the
        // public encoder's complete manifest-owned verification path, not production provenance.
        let signing = SigningKey::from_bytes(&[0x53; 32]);
        let manifest = machine_for(topology);
        let provenance_epoch = manifest.provenance_policy().epoch();
        let system_records = synthetic_provenance_set(system.approved, provenance_epoch, &signing);
        let normal_records = synthetic_provenance_set(normal.approved, provenance_epoch, &signing);
        let system_provenance: Vec<&[u8]> = system_records
            .iter()
            .map(|record| record.as_slice())
            .collect();
        let normal_provenance: Vec<&[u8]> = normal_records
            .iter()
            .map(|record| record.as_slice())
            .collect();
        let elf = crate::elf_page_template::tests::formal_fixture();
        let system_policy = KernelElfBuildPolicy {
            kernel_image_bytes_object: 37,
            stack_bytes: 64 * 1024,
            page_table_bytes: 256 * 1024,
        };
        let source = encode_approved_m1_boot_source(
            &system.bytes,
            &normal.bytes,
            &system_provenance,
            &normal_provenance,
            &system.kernel,
            &normal.kernel,
            manifest,
            7,
        )
        .unwrap();
        assert_eq!(
            encode_approved_m1_boot_source(
                &[],
                &[],
                &system_provenance,
                &normal_provenance,
                &system.kernel,
                &normal.kernel,
                crate::test_machine_manifest(),
                7,
            )
            .unwrap_err(),
            M1BootSourceEncodeError::ApprovalMismatch
        );
        let digest = m1_boot_source_digest(&source);
        let parsed = M1BootSourceView::parse(
            &source,
            M1BootSourcePolicy {
                generation_sequence: 7,
                topology_policy_digest: topology.policy_digest(),
                system_workspace_id: 8,
                normal_workspace_id: 7,
                protected_slot_bytes: manifest.slots()[0]
                    .bytes(manifest.logical_block_bytes())
                    .unwrap(),
            },
            &digest,
        )
        .unwrap();
        assert_eq!(parsed.system_digest(), boot_bundle_digest(&system.bytes));
        assert_eq!(parsed.normal_digest(), boot_bundle_digest(&normal.bytes));

        let system_kernel = build_kernel_elf_artifact(&elf, system_policy).unwrap();
        let system_next = local_bundle_bytes(system.approved, &system_kernel, 8, None);
        let normal_next = local_bundle_bytes(normal.approved, &normal.kernel, 8, None);
        let next_source = encode_approved_m1_boot_source(
            &system_next,
            &normal_next,
            &system_provenance,
            &normal_provenance,
            &system.kernel,
            &normal.kernel,
            manifest,
            8,
        )
        .unwrap();
        assert_ne!(
            m1_boot_source_digest(&source),
            m1_boot_source_digest(&next_source)
        );
        M1BootSourceView::parse(
            &next_source,
            M1BootSourcePolicy {
                generation_sequence: 8,
                topology_policy_digest: topology.policy_digest(),
                system_workspace_id: 8,
                normal_workspace_id: 7,
                protected_slot_bytes: manifest.slots()[0]
                    .bytes(manifest.logical_block_bytes())
                    .unwrap(),
            },
            &m1_boot_source_digest(&next_source),
        )
        .unwrap();

        assert!(encode_approved_m1_boot_source(
            &normal.bytes,
            &system.bytes,
            &normal_provenance,
            &system_provenance,
            &system.kernel,
            &normal.kernel,
            manifest,
            7,
        )
        .is_err());
        let mut changed_elf = elf.clone();
        changed_elf[0x1001] ^= 1;
        assert!(encode_approved_m1_boot_source(
            &system.bytes,
            &normal.bytes,
            &system_provenance,
            &normal_provenance,
            &build_kernel_elf_artifact(&changed_elf, system_policy).unwrap(),
            &normal.kernel,
            manifest,
            7,
        )
        .is_err());
        assert!(encode_approved_m1_boot_source(
            &system.bytes,
            &normal.bytes,
            &system_provenance,
            &normal_provenance,
            &build_kernel_elf_artifact(
                &elf,
                KernelElfBuildPolicy {
                    kernel_image_bytes_object: 36,
                    ..system_policy
                },
            )
            .unwrap(),
            &normal.kernel,
            manifest,
            7,
        )
        .is_err());
        assert!(encode_approved_m1_boot_source(
            &system.bytes,
            &normal.bytes,
            &system_provenance,
            &normal_provenance,
            &system.kernel,
            &normal.kernel,
            machine_with(
                topology,
                manifest.m1_kernel_bootstrap_profiles().unwrap(),
                [
                    shared::machine_generation::MachineBootRange::new(2048, 16).unwrap(),
                    shared::machine_generation::MachineBootRange::new(2064, 16).unwrap()
                ],
                manifest.kernel_device_aperture(),
            )
            .unwrap(),
            7,
        )
        .is_err());
        let wrong_revision = M1WorkspaceBootPolicyProfile::new(
            true,
            system.root_set,
            [0x99; 32],
            system.approved.kernel_plan_digest(),
            system.approved.kernel_image_digest(),
        )
        .unwrap();
        let wrong_topology = make_topology(wrong_revision, normal.approved);
        assert!(encode_approved_m1_boot_source(
            &system.bytes,
            &normal.bytes,
            &system_provenance,
            &normal_provenance,
            &system.kernel,
            &normal.kernel,
            machine_for(wrong_topology),
            7,
        )
        .is_err());
    }

    #[test]
    fn approved_m1_encoder_verifies_every_root_provenance_for_its_package_revision() {
        let system = system_fixture();
        let normal = normal_fixture();
        let topology = make_topology(system.approved, normal.approved);
        let signing = SigningKey::from_bytes(&[0x53; 32]);
        let manifest = machine_for(topology);
        let epoch = manifest.provenance_policy().epoch();
        let system_records = synthetic_provenance_set(system.approved, epoch, &signing);
        let normal_records = synthetic_provenance_set(normal.approved, epoch, &signing);
        let system_provenance: Vec<&[u8]> = system_records
            .iter()
            .map(|record| record.as_slice())
            .collect();
        let normal_provenance: Vec<&[u8]> = normal_records
            .iter()
            .map(|record| record.as_slice())
            .collect();
        let check_error = |system_provenance: &[&[u8]],
                           normal_provenance: &[&[u8]],
                           expected: M1BootSourceEncodeError| {
            assert_eq!(
                encode_approved_m1_boot_source(
                    &system.bytes,
                    &normal.bytes,
                    system_provenance,
                    normal_provenance,
                    &system.kernel,
                    &normal.kernel,
                    manifest,
                    7,
                )
                .unwrap_err(),
                expected,
            );
        };

        // PackageRevision is workspace-neutral: the matching first four synthetic roots have
        // identical revisions, so their exact attestations are valid for either VM.
        assert_eq!(&system_provenance[..4], normal_provenance.as_slice());
        encode_approved_m1_boot_source(
            &system.bytes,
            &normal.bytes,
            &system_provenance,
            &system_provenance[..4],
            &system.kernel,
            &normal.kernel,
            manifest,
            7,
        )
        .unwrap();

        for (system_side, actual, expected) in [
            (true, system_provenance.as_slice(), system_records.len()),
            (false, normal_provenance.as_slice(), normal_records.len()),
        ] {
            let mut short = actual.to_vec();
            short.pop();
            let mut long = actual.to_vec();
            long.push(actual[0]);
            let (short_system, short_normal) = if system_side {
                (short.as_slice(), normal_provenance.as_slice())
            } else {
                (system_provenance.as_slice(), short.as_slice())
            };
            check_error(
                short_system,
                short_normal,
                M1BootSourceEncodeError::InvalidProvenanceCount {
                    system: system_side,
                    expected,
                    actual: expected - 1,
                },
            );
            let (long_system, long_normal) = if system_side {
                (long.as_slice(), normal_provenance.as_slice())
            } else {
                (system_provenance.as_slice(), long.as_slice())
            };
            check_error(
                long_system,
                long_normal,
                M1BootSourceEncodeError::InvalidProvenanceCount {
                    system: system_side,
                    expected,
                    actual: expected + 1,
                },
            );
            let (missing_system, missing_normal) = if system_side {
                (&[][..], normal_provenance.as_slice())
            } else {
                (system_provenance.as_slice(), &[][..])
            };
            check_error(
                missing_system,
                missing_normal,
                M1BootSourceEncodeError::InvalidProvenanceCount {
                    system: system_side,
                    expected,
                    actual: 0,
                },
            );
        }

        let mut reversed_system = system_provenance.clone();
        reversed_system.reverse();
        check_error(
            &reversed_system,
            &normal_provenance,
            M1BootSourceEncodeError::InvalidProvenance {
                system: true,
                root_index: 0,
                error: BuildProvenanceError::PackageRevisionMismatch,
            },
        );
        let mut reversed_normal = normal_provenance.clone();
        reversed_normal.reverse();
        check_error(
            &system_provenance,
            &reversed_normal,
            M1BootSourceEncodeError::InvalidProvenance {
                system: false,
                root_index: 0,
                error: BuildProvenanceError::PackageRevisionMismatch,
            },
        );

        let unknown_signing = SigningKey::from_bytes(&[0x54; 32]);
        for (system_side, records) in [(true, &system_records), (false, &normal_records)] {
            let roots = if system_side {
                system.approved.roots().roots()
            } else {
                normal.approved.roots().roots()
            };
            for root_index in 0..records.len() {
                let revision = roots[root_index].package_revision_digest;
                for invalid_kind in 0..6 {
                    let mut system_bytes: Vec<Vec<u8>> = system_records
                        .iter()
                        .map(|record| record.to_vec())
                        .collect();
                    let mut normal_bytes: Vec<Vec<u8>> = normal_records
                        .iter()
                        .map(|record| record.to_vec())
                        .collect();
                    let bytes = if system_side {
                        &mut system_bytes[root_index]
                    } else {
                        &mut normal_bytes[root_index]
                    };
                    let (bad_bytes, error) = match invalid_kind {
                        0 => {
                            *bytes = synthetic_root_provenance(revision, epoch, &unknown_signing)
                                .to_vec();
                            (None, BuildProvenanceError::UnknownSigningKey)
                        }
                        1 => {
                            *bytes =
                                synthetic_root_provenance(revision, epoch + 1, &signing).to_vec();
                            (None, BuildProvenanceError::TrustPolicyEpochMismatch)
                        }
                        2 => {
                            let mut different_revision = revision;
                            different_revision[0] ^= 1;
                            *bytes = synthetic_root_provenance(different_revision, epoch, &signing)
                                .to_vec();
                            (None, BuildProvenanceError::PackageRevisionMismatch)
                        }
                        3 => {
                            bytes[BUILD_PROVENANCE_SIGNATURE_OFFSET] ^= 1;
                            (None, BuildProvenanceError::SignatureMismatch)
                        }
                        4 => (
                            Some(BUILD_PROVENANCE_BYTES - 1),
                            BuildProvenanceError::InvalidLength,
                        ),
                        _ => {
                            bytes[448] = 1;
                            (None, BuildProvenanceError::NonZeroReserved)
                        }
                    };
                    if let Some(length) = bad_bytes {
                        bytes.truncate(length);
                    }
                    let system_slices: Vec<&[u8]> =
                        system_bytes.iter().map(Vec::as_slice).collect();
                    let normal_slices: Vec<&[u8]> =
                        normal_bytes.iter().map(Vec::as_slice).collect();
                    check_error(
                        &system_slices,
                        &normal_slices,
                        M1BootSourceEncodeError::InvalidProvenance {
                            system: system_side,
                            root_index,
                            error,
                        },
                    );
                }
            }
        }
    }

    fn bundle(generation_sequence: u64) -> Vec<u8> {
        let kinds = [
            BootObjectKind::RootImagePlan,
            BootObjectKind::ExecutionContext,
            BootObjectKind::InitialHandlePlan,
            BootObjectKind::RootImagePlan,
            BootObjectKind::ExecutionContext,
            BootObjectKind::InitialHandlePlan,
            BootObjectKind::RootImageBytes,
            BootObjectKind::KernelBootstrapPlan,
            BootObjectKind::KernelImageBytes,
        ];
        encode_boot_bundle(&BootBundleSpec {
            generation_sequence,
            roots: vec![
                BootBundleRoot {
                    root_role_id: 10,
                    pm_genesis: true,
                    kernel_abi_revision: 1,
                    root_image_plan_object: 0,
                    execution_context_object: 1,
                    initial_handle_plan_object: 2,
                    dependencies: vec![],
                },
                BootBundleRoot {
                    root_role_id: 20,
                    pm_genesis: false,
                    kernel_abi_revision: 1,
                    root_image_plan_object: 3,
                    execution_context_object: 4,
                    initial_handle_plan_object: 5,
                    dependencies: vec![0],
                },
            ],
            objects: kinds
                .into_iter()
                .enumerate()
                .map(|(index, kind)| BootBundleObject {
                    kind,
                    bytes: vec![index as u8 + 1],
                })
                .collect(),
        })
        .unwrap()
    }

    #[test]
    fn canonical_source_roundtrips_with_shared_parser() {
        let system = bundle(7);
        let normal = bundle(7);
        let topology = [9; 32];
        let source = encode_m1_boot_source(
            &BootBundleView::parse(&system).unwrap(),
            &BootBundleView::parse(&normal).unwrap(),
            &system,
            &normal,
            7,
            topology,
            11,
            12,
            1 << 20,
        )
        .unwrap();
        let digest = m1_boot_source_digest(&source);
        let parsed = M1BootSourceView::parse(
            &source,
            M1BootSourcePolicy {
                generation_sequence: 7,
                topology_policy_digest: topology,
                system_workspace_id: 11,
                normal_workspace_id: 12,
                protected_slot_bytes: 1 << 20,
            },
            &digest,
        )
        .unwrap();
        assert_eq!(parsed.bytes(), source);
        assert_eq!(parsed.system_digest(), boot_bundle_digest(&system));
        assert_eq!(parsed.normal_digest(), boot_bundle_digest(&normal));
    }

    #[test]
    fn rejects_generation_mismatch_and_insufficient_slot() {
        let system = bundle(7);
        let wrong_generation = bundle(8);
        assert_eq!(
            encode_m1_boot_source(
                &BootBundleView::parse(&system).unwrap(),
                &BootBundleView::parse(&wrong_generation).unwrap(),
                &system,
                &wrong_generation,
                7,
                [9; 32],
                11,
                12,
                1 << 20,
            ),
            Err(M1BootSourceEncodeError::Source(
                M1BootSourceError::GenerationMismatch
            ))
        );
        let normal = bundle(7);
        assert_eq!(
            encode_m1_boot_source(
                &BootBundleView::parse(&system).unwrap(),
                &BootBundleView::parse(&normal).unwrap(),
                &system,
                &normal,
                7,
                [9; 32],
                11,
                12,
                4096,
            ),
            Err(M1BootSourceEncodeError::SourceCapacityExceeded)
        );
    }

    fn signed_fixture() -> (
        Vec<u8>,
        M1BootSourcePolicy,
        SigningKey,
        [u8; 32],
        [TrustedBootKey; 1],
    ) {
        let system = bundle(7);
        let normal = bundle(7);
        let source = encode_m1_boot_source(
            &BootBundleView::parse(&system).unwrap(),
            &BootBundleView::parse(&normal).unwrap(),
            &system,
            &normal,
            7,
            [9; 32],
            11,
            12,
            1 << 20,
        )
        .unwrap();
        let signing = SigningKey::from_bytes(&[0x73; 32]);
        let key_id = [0x44; 32];
        let keys = [TrustedBootKey::new(key_id, signing.verifying_key().to_bytes()).unwrap()];
        (
            source,
            M1BootSourcePolicy {
                generation_sequence: 7,
                topology_policy_digest: [9; 32],
                system_workspace_id: 11,
                normal_workspace_id: 12,
                protected_slot_bytes: 1 << 20,
            },
            signing,
            key_id,
            keys,
        )
    }

    #[test]
    fn prepares_signed_slot_and_exact_control_identity() {
        let (source, policy, signing, key_id, keys) = signed_fixture();
        let roster = TrustedBootRoster::new(3, &keys).unwrap();
        let prepared =
            prepare_m1_signed_slot(&source, policy, 5, 1, &signing, key_id, roster).unwrap();
        let header =
            authenticate_m1_boot_slot_header(&prepared.header, policy.protected_slot_bytes, roster)
                .unwrap();
        assert_eq!(header.physical_slot_generation, 5);
        assert_eq!(prepared.identity.physical_slot(), 1);
        assert_eq!(prepared.identity.physical_slot_generation(), 5);
        assert_eq!(prepared.identity.generation_sequence(), 7);
        assert_eq!(prepared.identity.source_bytes(), source.len() as u64);
        assert_eq!(
            prepared.identity.source_digest(),
            m1_boot_source_digest(&source)
        );

        let page = M1BootControlState {
            record_generation: 1,
            machine_policy_epoch: 3,
            machine_policy_digest: [0x29; 32],
            last_boot_attempt: 0,
            candidate_attempts_started: 0,
            last_good: None,
            candidate: Some(prepared.identity),
            in_flight: None,
        }
        .encode(policy.protected_slot_bytes)
        .unwrap();
        let selected = select_for_policy(
            &page,
            &[0; 4096],
            policy.protected_slot_bytes,
            3,
            [0x29; 32],
            1,
        )
        .unwrap();
        let candidate = selected.state().candidate.unwrap();
        assert!(candidate.matches_slot_header(1, header));
        assert!(!candidate.matches_slot_header(0, header));
        for mismatched in [
            shared::m1_boot_slot::M1BootSlotHeader {
                physical_slot_generation: header.physical_slot_generation + 1,
                ..header
            },
            shared::m1_boot_slot::M1BootSlotHeader {
                generation_sequence: header.generation_sequence + 1,
                ..header
            },
            shared::m1_boot_slot::M1BootSlotHeader {
                source_bytes: header.source_bytes + 1,
                ..header
            },
            shared::m1_boot_slot::M1BootSlotHeader {
                source_digest: [0x42; 32],
                ..header
            },
        ] {
            assert!(!candidate.matches_slot_header(1, mismatched));
        }
    }

    #[test]
    fn rejects_untrusted_key_wrong_policy_oversize_and_tampered_source() {
        let (source, policy, signing, key_id, keys) = signed_fixture();
        let roster = TrustedBootRoster::new(3, &keys).unwrap();
        assert_eq!(
            prepare_m1_signed_slot(&source, policy, 5, 0, &signing, [0x55; 32], roster),
            Err(M1SignedSlotPrepareError::Slot(
                M1BootSlotError::UnknownSigningKey
            ))
        );
        let other_signing = SigningKey::from_bytes(&[0x74; 32]);
        assert_eq!(
            prepare_m1_signed_slot(&source, policy, 5, 0, &other_signing, key_id, roster),
            Err(M1SignedSlotPrepareError::Slot(
                M1BootSlotError::SignatureMismatch
            ))
        );

        let wrong_policy = M1BootSourcePolicy {
            topology_policy_digest: [0x33; 32],
            ..policy
        };
        // The parse now happens once inside verify_m1_boot_slot_payload, so the same
        // rejection surfaces through the slot error wrapper instead of the direct source one.
        assert!(matches!(
            prepare_m1_signed_slot(&source, wrong_policy, 5, 0, &signing, key_id, roster),
            Err(M1SignedSlotPrepareError::Slot(
                M1BootSlotError::InnerSource(M1BootSourceError::TopologyMismatch)
            ))
        ));

        let too_small = M1BootSourcePolicy {
            protected_slot_bytes: 8192,
            ..policy
        };
        assert!(matches!(
            prepare_m1_signed_slot(&source, too_small, 5, 0, &signing, key_id, roster),
            Err(M1SignedSlotPrepareError::Slot(_))
        ));

        let mut tampered = source;
        *tampered.last_mut().unwrap() ^= 1;
        assert!(matches!(
            prepare_m1_signed_slot(&tampered, policy, 5, 0, &signing, key_id, roster),
            Err(M1SignedSlotPrepareError::Slot(
                M1BootSlotError::InnerSource(M1BootSourceError::LocalDigestMismatch)
            ))
        ));
    }
}
