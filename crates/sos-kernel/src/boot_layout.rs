//! BootGeneration-only genesis placement for unpublished `BootWired` roots.
//!
//! The module is kernel-private and produces an intermediate placement plan, not
//! `MappingRecord`, page authority, capacity evidence, or `InitialLayoutSeal`.
//! It exists only to break the bootstrap cycle before SYSTEM MM is Ready. The
//! caller must still reserve and commit object/page/charge/PTE/lifecycle state,
//! and must hand the resulting root ledgers to SYSTEM MM before this sealer is
//! retired.

use layout_core::{LayoutError, LayoutGenerator, RegionKind, VirtualLayoutRegistry, PAGE_SIZE};
use shared::boot_bundle::BootObjectKind;
use shared::boot_policy::SV39_USER_HALF_END;
use shared::boot_root::{
    BootRootPlanError, RootImageMapping, RootImageMappingKind, MAX_ROOT_IMAGE_MAPPINGS,
    NO_MAPPING_INDEX, ROOT_PAGE_BYTES,
};

use crate::{
    boot_generation::{object_digest, BootRootMaterializationSource},
    lifecycle::{AddressSpaceId, BootGenerationId, RootRoleId},
};

const APPROVED_ROOT_KEY_DOMAIN: &[u8] = b"ScriptOS BootRootLayoutKey v1\0";
const DEGRADED_ROOT_SEED_DOMAIN: &[u8] = b"ScriptOS BootRootDegradedLayoutSeed v1\0";
const ENTROPY_BINDING_DOMAIN: &[u8] = b"ScriptOS BootRootLayoutEntropyBinding v1\0";
const PLACEMENT_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootRootPlacementPlan v1\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootRootLayoutError {
    InvalidGeneration,
    WrongRootSource,
    RootPlan(BootRootPlanError),
    Entropy(BootLayoutEntropyError),
    InvalidEntropyEvidence,
    Layout(LayoutError),
    ArithmeticOverflow,
    InvalidFinalPlacement,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootLayoutEntropyError {
    Unavailable,
    Retired,
}

impl From<BootRootPlanError> for BootRootLayoutError {
    fn from(error: BootRootPlanError) -> Self {
        Self::RootPlan(error)
    }
}

impl From<LayoutError> for BootRootLayoutError {
    fn from(error: LayoutError) -> Self {
        Self::Layout(error)
    }
}

/// Machine-policy-approved user window and stack-randomization requirement for
/// this exact boot transaction.
///
/// This type validates only the mechanical page bounds. Choosing the window and
/// excluding kernel/startup-reserved ranges remains boot policy authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootLayoutPolicy {
    start: u64,
    end: u64,
    max_stack_random_padding: u64,
}

impl BootLayoutPolicy {
    pub(crate) const fn new(start: u64, end: u64, max_stack_random_padding: u64) -> Option<Self> {
        if start >= end
            || end > SV39_USER_HALF_END
            || start & (PAGE_SIZE - 1) != 0
            || end & (PAGE_SIZE - 1) != 0
            || max_stack_random_padding < 16
            || max_stack_random_padding & 15 != 0
        {
            None
        } else {
            Some(Self {
                start,
                end,
                max_stack_random_padding,
            })
        }
    }

    pub(crate) const fn start(self) -> u64 {
        self.start
    }

    pub(crate) const fn end(self) -> u64 {
        self.end
    }
}

/// Exact domain presented to the boot entropy authority. It contains no key and
/// grants no right to claim that an entropy source is approved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootLayoutDomain {
    pub(crate) bundle_digest: [u8; 32],
    pub(crate) generation: BootGenerationId,
    pub(crate) root_index: u32,
    pub(crate) role: RootRoleId,
    pub(crate) root_image_plan_digest: [u8; 32],
    pub(crate) address_space: AddressSpaceId,
    pub(crate) layout_generation: u32,
}

/// A decision made by the real boot entropy authority.
///
/// The approved key never enters the placement plan, log, wire, or VU memory.
/// `DegradedNoEntropy` is an explicit operational mode, not an implicit fallback
/// performed after an approved source failed.
pub(crate) enum BootLayoutEntropyDecision {
    Approved {
        source_key: [u8; 32],
        entropy_quality: u32,
        receipt_digest: [u8; 32],
    },
    DegradedNoEntropy,
}

pub(crate) trait BootLayoutEntropySource {
    fn decide(
        &mut self,
        domain: BootLayoutDomain,
    ) -> Result<BootLayoutEntropyDecision, BootLayoutEntropyError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootMappingPlacement {
    mapping_index: u32,
    mapping: RootImageMapping,
    base: u64,
}

impl BootMappingPlacement {
    pub(crate) const fn mapping_index(self) -> u32 {
        self.mapping_index
    }

    pub(crate) const fn mapping(self) -> RootImageMapping {
        self.mapping
    }

    pub(crate) const fn base(self) -> u64 {
        self.base
    }
}

/// Final virtual placement facts for one unpublished root.
///
/// Copying this value does not copy authority. It becomes executable only after
/// the root materializer has minted exact MemoryObjects, installed resident
/// pages/PTEs, and sealed the resulting canonical MappingRecords.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootRootLayoutPlan {
    generation: BootGenerationId,
    root_index: u32,
    role: RootRoleId,
    address_space: AddressSpaceId,
    layout_generation: u32,
    layout_window_start: u64,
    layout_window_end: u64,
    entropy_quality: u32,
    entropy_binding_digest: [u8; 32],
    mappings: [Option<BootMappingPlacement>; MAX_ROOT_IMAGE_MAPPINGS],
    entry_va: u64,
    initial_sp_offset: u64,
    initial_sp: u64,
    tls_tp: Option<u64>,
    import_window: Option<(u64, u64)>,
    placement_digest: [u8; 32],
}

impl BootRootLayoutPlan {
    pub(crate) const fn generation(&self) -> BootGenerationId {
        self.generation
    }

    pub(crate) const fn root_index(&self) -> u32 {
        self.root_index
    }

    pub(crate) const fn role(&self) -> RootRoleId {
        self.role
    }

    pub(crate) const fn address_space(&self) -> AddressSpaceId {
        self.address_space
    }

    pub(crate) const fn layout_generation(&self) -> u32 {
        self.layout_generation
    }

    pub(crate) const fn layout_window_start(&self) -> u64 {
        self.layout_window_start
    }

    pub(crate) const fn layout_window_end(&self) -> u64 {
        self.layout_window_end
    }

    pub(crate) const fn entropy_quality(&self) -> u32 {
        self.entropy_quality
    }

    pub(crate) const fn entropy_binding_digest(&self) -> [u8; 32] {
        self.entropy_binding_digest
    }

    pub(crate) fn mapping(&self, index: usize) -> Option<BootMappingPlacement> {
        self.mappings.get(index).copied().flatten()
    }

    pub(crate) const fn entry_va(&self) -> u64 {
        self.entry_va
    }

    pub(crate) const fn initial_sp_offset(&self) -> u64 {
        self.initial_sp_offset
    }

    pub(crate) const fn initial_sp(&self) -> u64 {
        self.initial_sp
    }

    pub(crate) const fn tls_tp(&self) -> Option<u64> {
        self.tls_tp
    }

    pub(crate) const fn import_window(&self) -> Option<(u64, u64)> {
        self.import_window
    }

    pub(crate) const fn placement_digest(&self) -> [u8; 32] {
        self.placement_digest
    }
}

#[derive(Clone, Copy)]
struct PlacementGroup {
    kind: RegionKind,
    size: u64,
    alignment: u64,
    guard_low_size: u64,
    guard_high_size: u64,
}

/// Produce the final GVA placement for one exact, still-borrowed root image.
///
/// The caller must obtain `root` from the same live
/// `BootGenerationMaterialization` whose bundle digest is supplied here. This
/// function deliberately cannot create a capacity or materialization receipt.
#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_boot_root_layout<E: BootLayoutEntropySource>(
    generation: BootGenerationId,
    bundle_digest: [u8; 32],
    address_space: AddressSpaceId,
    layout_generation: u32,
    policy: BootLayoutPolicy,
    import_window_bytes: Option<u64>,
    root: BootRootMaterializationSource<'_>,
    entropy: &mut E,
) -> Result<BootRootLayoutPlan, BootRootLayoutError> {
    if generation.raw() == 0 || layout_generation == 0 || digest_is_zero(&bundle_digest) {
        return Err(BootRootLayoutError::InvalidGeneration);
    }
    if root.blueprint.role.raw() != root.root_role_id
        || root.execution_context.root_role_id != root.root_role_id
        || root.execution_context.package_revision_digest != root.blueprint.package_revision_digest
        || root.image_plan.header().package_revision_digest
            != root.blueprint.package_revision_digest
        || root.image_plan.header().mapping_count != root.blueprint.mapping_count
        || root.initial_handles.header().entry_count != root.blueprint.initial_handle_count
        || root.image_plan.expected_image_bytes() != root.image_bytes.len() as u64
        || object_digest(BootObjectKind::RootImageBytes, root.image_bytes)
            != root.blueprint.root_image_bytes_digest
        || digest_is_zero(&root.blueprint.root_image_plan_digest)
        || digest_is_zero(&root.blueprint.execution_context_digest)
        || digest_is_zero(&root.blueprint.initial_handle_plan_digest)
        || digest_is_zero(&root.blueprint.package_revision_digest)
    {
        return Err(BootRootLayoutError::WrongRootSource);
    }
    validate_blueprint_page_counts(root)?;

    let domain = BootLayoutDomain {
        bundle_digest,
        generation,
        root_index: root.blueprint.root_index,
        role: root.blueprint.role,
        root_image_plan_digest: root.blueprint.root_image_plan_digest,
        address_space,
        layout_generation,
    };
    let decision = entropy
        .decide(domain)
        .map_err(BootRootLayoutError::Entropy)?;
    let (generator, entropy_binding_digest) = derive_generator(domain, decision)?;
    let entropy_quality = generator.entropy_quality();
    let mut rng = generator.rng();

    let header = root.image_plan.header();
    let mut groups = [None; MAX_ROOT_IMAGE_MAPPINGS];
    for mapping_index in 0..header.mapping_count as usize {
        let mapping = root.image_plan.mapping(mapping_index)?;
        let group_index = mapping.placement_group as usize;
        let reservation_start = mapping
            .relative_offset
            .checked_sub(mapping.guard_low_bytes)
            .ok_or(BootRootLayoutError::ArithmeticOverflow)?;
        let reservation_end = mapping
            .relative_offset
            .checked_add(mapping.memory_bytes)
            .and_then(|end| end.checked_add(mapping.guard_high_bytes))
            .ok_or(BootRootLayoutError::ArithmeticOverflow)?;
        match groups[group_index] {
            None => {
                if reservation_start != 0 {
                    return Err(BootRootLayoutError::InvalidFinalPlacement);
                }
                groups[group_index] = Some(if mapping.kind == RootImageMappingKind::Stack {
                    PlacementGroup {
                        kind: RegionKind::Stack,
                        size: mapping.memory_bytes,
                        alignment: mapping.alignment,
                        guard_low_size: mapping.guard_low_bytes,
                        guard_high_size: mapping.guard_high_bytes,
                    }
                } else {
                    PlacementGroup {
                        kind: mapping_region_kind(mapping),
                        size: reservation_end,
                        alignment: mapping.alignment,
                        guard_low_size: 0,
                        guard_high_size: 0,
                    }
                });
            }
            Some(mut group) => {
                if mapping.kind == RootImageMappingKind::Stack
                    || group.kind == RegionKind::Stack
                    || mapping.guard_low_bytes != 0
                    || mapping.guard_high_bytes != 0
                {
                    return Err(BootRootLayoutError::InvalidFinalPlacement);
                }
                group.size = group.size.max(reservation_end);
                group.alignment = group.alignment.max(mapping.alignment);
                group.kind = merge_region_kind(group.kind, mapping_region_kind(mapping));
                groups[group_index] = Some(group);
            }
        }
    }

    let mut registry = VirtualLayoutRegistry::<{ MAX_ROOT_IMAGE_MAPPINGS + 1 }>::new();
    let mut placed_groups = [None; MAX_ROOT_IMAGE_MAPPINGS];
    for group_index in 0..header.placement_group_count as usize {
        let group = groups[group_index].ok_or(BootRootLayoutError::InvalidFinalPlacement)?;
        placed_groups[group_index] = Some(registry.place(
            group.kind,
            group.size,
            group.alignment,
            group.guard_low_size,
            group.guard_high_size,
            policy.start,
            policy.end,
            &mut rng,
        )?);
    }

    let mut mappings = [None; MAX_ROOT_IMAGE_MAPPINGS];
    for mapping_index in 0..header.mapping_count as usize {
        let mapping = root.image_plan.mapping(mapping_index)?;
        let group = placed_groups[mapping.placement_group as usize]
            .ok_or(BootRootLayoutError::InvalidFinalPlacement)?;
        let base = group
            .guard_start()
            .checked_add(mapping.relative_offset)
            .ok_or(BootRootLayoutError::ArithmeticOverflow)?;
        let end = base
            .checked_add(mapping.memory_bytes)
            .ok_or(BootRootLayoutError::ArithmeticOverflow)?;
        if base % mapping.alignment != 0 || base < group.guard_start() || end > group.guard_end() {
            return Err(BootRootLayoutError::InvalidFinalPlacement);
        }
        mappings[mapping_index] = Some(BootMappingPlacement {
            mapping_index: mapping_index as u32,
            mapping,
            base,
        });
    }

    let entry_mapping = required_mapping(&mappings, header.entry_mapping_index)?;
    let stack_mapping = required_mapping(&mappings, header.stack_mapping_index)?;
    let entry_va = entry_mapping
        .base
        .checked_add(header.entry_offset)
        .ok_or(BootRootLayoutError::ArithmeticOverflow)?;
    if header.initial_sp_top_offset <= policy.max_stack_random_padding {
        return Err(BootRootLayoutError::InvalidFinalPlacement);
    }
    let random_padding = rng
        .sample_below(policy.max_stack_random_padding / 16)
        .ok_or(BootRootLayoutError::Layout(
            LayoutError::EntropyStreamExhausted,
        ))?
        .checked_add(1)
        .and_then(|slots| slots.checked_mul(16))
        .ok_or(BootRootLayoutError::ArithmeticOverflow)?;
    let initial_sp_offset = header
        .initial_sp_top_offset
        .checked_sub(random_padding)
        .ok_or(BootRootLayoutError::ArithmeticOverflow)?;
    let initial_sp = stack_mapping
        .base
        .checked_add(initial_sp_offset)
        .ok_or(BootRootLayoutError::ArithmeticOverflow)?;
    let tls_tp = match header.tls_mapping_index {
        NO_MAPPING_INDEX => None,
        index => Some(
            required_mapping(&mappings, index)?
                .base
                .checked_add(header.tls_offset)
                .ok_or(BootRootLayoutError::ArithmeticOverflow)?,
        ),
    };
    let import_window = match import_window_bytes {
        None => None,
        Some(bytes) => {
            if bytes == 0 || bytes & (PAGE_SIZE - 1) != 0 {
                return Err(BootRootLayoutError::InvalidFinalPlacement);
            }
            let placed = registry.place(
                RegionKind::PrivateData,
                bytes,
                PAGE_SIZE,
                0,
                0,
                policy.start,
                policy.end,
                &mut rng,
            )?;
            Some((placed.start(), bytes))
        }
    };
    let placement_digest = placement_digest(
        domain,
        policy,
        entropy_quality,
        entropy_binding_digest,
        &mappings,
        entry_va,
        initial_sp,
        tls_tp,
        import_window,
    );
    if digest_is_zero(&placement_digest) {
        return Err(BootRootLayoutError::InvalidFinalPlacement);
    }

    Ok(BootRootLayoutPlan {
        generation,
        root_index: root.blueprint.root_index,
        role: root.blueprint.role,
        address_space,
        layout_generation,
        layout_window_start: policy.start(),
        layout_window_end: policy.end(),
        entropy_quality,
        entropy_binding_digest,
        mappings,
        entry_va,
        initial_sp_offset,
        initial_sp,
        tls_tp,
        import_window,
        placement_digest,
    })
}

fn validate_blueprint_page_counts(
    root: BootRootMaterializationSource<'_>,
) -> Result<(), BootRootLayoutError> {
    let mut immutable = 0u64;
    let mut private = 0u64;
    let mut zeroed = 0u64;
    for index in 0..root.image_plan.header().mapping_count as usize {
        let mapping = root.image_plan.mapping(index)?;
        let pages = mapping.memory_bytes / ROOT_PAGE_BYTES;
        let counter = match mapping.kind {
            RootImageMappingKind::SealedImage => &mut immutable,
            RootImageMappingKind::PrivateImage => &mut private,
            RootImageMappingKind::ZeroedPrivate | RootImageMappingKind::Stack => &mut zeroed,
        };
        *counter = counter
            .checked_add(pages)
            .ok_or(BootRootLayoutError::ArithmeticOverflow)?;
    }
    if immutable != root.blueprint.immutable_image_pages
        || private != root.blueprint.private_image_pages
        || zeroed != root.blueprint.zeroed_private_pages
    {
        Err(BootRootLayoutError::WrongRootSource)
    } else {
        Ok(())
    }
}

fn derive_generator(
    domain: BootLayoutDomain,
    decision: BootLayoutEntropyDecision,
) -> Result<(LayoutGenerator, [u8; 32]), BootRootLayoutError> {
    match decision {
        BootLayoutEntropyDecision::Approved {
            source_key,
            entropy_quality,
            receipt_digest,
        } => {
            if entropy_quality == 0
                || digest_is_zero(&source_key)
                || digest_is_zero(&receipt_digest)
            {
                return Err(BootRootLayoutError::InvalidEntropyEvidence);
            }
            let mut key_hasher = blake3::Hasher::new_keyed(&source_key);
            key_hasher.update(APPROVED_ROOT_KEY_DOMAIN);
            hash_domain(&mut key_hasher, domain);
            key_hasher.update(&receipt_digest);
            let root_key = *key_hasher.finalize().as_bytes();
            let address_space_stream = (u64::from(address_space_slot(domain.address_space)) << 32)
                | u64::from(domain.address_space.generation);
            let generator = LayoutGenerator::from_entropy(
                root_key,
                entropy_quality,
                address_space_stream,
                domain.layout_generation,
            )
            .ok_or(BootRootLayoutError::InvalidEntropyEvidence)?;

            let mut binding_hasher = blake3::Hasher::new();
            binding_hasher.update(ENTROPY_BINDING_DOMAIN);
            hash_domain(&mut binding_hasher, domain);
            binding_hasher.update(&entropy_quality.to_le_bytes());
            binding_hasher.update(&receipt_digest);
            let binding_digest = *binding_hasher.finalize().as_bytes();
            if digest_is_zero(&binding_digest) {
                Err(BootRootLayoutError::InvalidEntropyEvidence)
            } else {
                Ok((generator, binding_digest))
            }
        }
        BootLayoutEntropyDecision::DegradedNoEntropy => {
            let mut hasher = blake3::Hasher::new();
            hasher.update(DEGRADED_ROOT_SEED_DOMAIN);
            hash_domain(&mut hasher, domain);
            let digest = *hasher.finalize().as_bytes();
            if digest_is_zero(&digest) {
                return Err(BootRootLayoutError::InvalidEntropyEvidence);
            }
            let seed = u64::from_le_bytes(
                digest[..8]
                    .try_into()
                    .expect("BLAKE3 digest has at least eight bytes"),
            );
            Ok((LayoutGenerator::deterministic(seed), digest))
        }
    }
}

const fn address_space_slot(address_space: AddressSpaceId) -> u32 {
    address_space.slot
}

fn mapping_region_kind(mapping: RootImageMapping) -> RegionKind {
    if mapping.kind == RootImageMappingKind::Stack {
        RegionKind::Stack
    } else if mapping.permissions.execute() {
        RegionKind::Code
    } else if mapping.kind == RootImageMappingKind::SealedImage {
        RegionKind::Deps
    } else {
        RegionKind::PrivateData
    }
}

fn merge_region_kind(first: RegionKind, second: RegionKind) -> RegionKind {
    if first == RegionKind::Code || second == RegionKind::Code {
        RegionKind::Code
    } else if first == RegionKind::Deps || second == RegionKind::Deps {
        RegionKind::Deps
    } else {
        RegionKind::PrivateData
    }
}

fn required_mapping(
    mappings: &[Option<BootMappingPlacement>; MAX_ROOT_IMAGE_MAPPINGS],
    index: u32,
) -> Result<BootMappingPlacement, BootRootLayoutError> {
    mappings
        .get(index as usize)
        .copied()
        .flatten()
        .ok_or(BootRootLayoutError::InvalidFinalPlacement)
}

#[allow(clippy::too_many_arguments)]
fn placement_digest(
    domain: BootLayoutDomain,
    policy: BootLayoutPolicy,
    entropy_quality: u32,
    entropy_binding_digest: [u8; 32],
    mappings: &[Option<BootMappingPlacement>; MAX_ROOT_IMAGE_MAPPINGS],
    entry_va: u64,
    initial_sp: u64,
    tls_tp: Option<u64>,
    import_window: Option<(u64, u64)>,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(PLACEMENT_DIGEST_DOMAIN);
    hash_domain(&mut hasher, domain);
    hasher.update(&policy.start.to_le_bytes());
    hasher.update(&policy.end.to_le_bytes());
    hasher.update(&policy.max_stack_random_padding.to_le_bytes());
    hasher.update(&entropy_quality.to_le_bytes());
    hasher.update(&entropy_binding_digest);
    for placement in mappings.iter().flatten() {
        let mapping = placement.mapping;
        hasher.update(&placement.mapping_index.to_le_bytes());
        hasher.update(&(mapping.kind as u16).to_le_bytes());
        hasher.update(&mapping.permissions.bits().to_le_bytes());
        hasher.update(&[mapping.security_class.raw()]);
        hasher.update(&mapping.placement_group.to_le_bytes());
        hasher.update(&mapping.relative_offset.to_le_bytes());
        hasher.update(&mapping.memory_bytes.to_le_bytes());
        hasher.update(&mapping.alignment.to_le_bytes());
        hasher.update(&mapping.source_offset.to_le_bytes());
        hasher.update(&mapping.source_bytes.to_le_bytes());
        hasher.update(&mapping.guard_low_bytes.to_le_bytes());
        hasher.update(&mapping.guard_high_bytes.to_le_bytes());
        hasher.update(&placement.base.to_le_bytes());
    }
    hasher.update(&entry_va.to_le_bytes());
    hasher.update(&initial_sp.to_le_bytes());
    match tls_tp {
        Some(tls) => {
            hasher.update(&[1]);
            hasher.update(&tls.to_le_bytes());
        }
        None => {
            hasher.update(&[0]);
        }
    }
    match import_window {
        Some((gva, bytes)) => {
            hasher.update(&[1]);
            hasher.update(&gva.to_le_bytes());
            hasher.update(&bytes.to_le_bytes());
        }
        None => {
            hasher.update(&[0]);
        }
    }
    *hasher.finalize().as_bytes()
}

fn hash_domain(hasher: &mut blake3::Hasher, domain: BootLayoutDomain) {
    hasher.update(&domain.bundle_digest);
    hasher.update(&domain.generation.raw().to_le_bytes());
    hasher.update(&domain.root_index.to_le_bytes());
    hasher.update(&domain.role.raw().to_le_bytes());
    hasher.update(&domain.root_image_plan_digest);
    hasher.update(&domain.address_space.slot.to_le_bytes());
    hasher.update(&domain.address_space.generation.to_le_bytes());
    hasher.update(&domain.layout_generation.to_le_bytes());
}

fn digest_is_zero(digest: &[u8; 32]) -> bool {
    digest.iter().fold(0u8, |acc, byte| acc | *byte) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boot_generation::BootRootBlueprint;
    use shared::{
        boot_root::{
            BootExecutionContextPlan, InitialHandlePlanView, RootImagePlanView,
            INITIAL_HANDLE_PLAN_HEADER_BYTES, INITIAL_HANDLE_PLAN_MAGIC,
            INITIAL_HANDLE_PLAN_VERSION, INITIAL_HANDLE_RECORD_BYTES, ROOT_IMAGE_FLAG_WIRED_ONLY,
            ROOT_IMAGE_MAPPING_BYTES, ROOT_IMAGE_PLAN_HEADER_BYTES, ROOT_IMAGE_PLAN_MAGIC,
            ROOT_IMAGE_PLAN_VERSION, ROOT_LOADER_POLICY_REVISION, ROOT_STARTUP_ABI_REVISION,
        },
        kernel_abi::{ExecutionClass, TrapAbiClass, KERNEL_ABI_REVISION},
        startup_abi::{
            EntryContractId, STARTUP_ARG_RECORD_BYTES, STARTUP_DATA_FLAG_NO_ENVIRONMENT,
            STARTUP_DATA_HEADER_BYTES, STARTUP_DATA_MAGIC,
        },
    };

    const BUNDLE_DIGEST: [u8; 32] = [0x51; 32];
    const PACKAGE_DIGEST: [u8; 32] = [0x61; 32];
    const IMAGE_BYTES: [u8; 0x4000] = image_bytes();

    const fn image_bytes() -> [u8; 0x4000] {
        let mut bytes = [0xa5; 0x4000];
        let startup = 0x3000;
        let mut index = startup;
        while index < 0x4000 {
            bytes[index] = 0;
            index += 1;
        }
        bytes[startup] = STARTUP_DATA_MAGIC[0];
        bytes[startup + 1] = STARTUP_DATA_MAGIC[1];
        bytes[startup + 2] = STARTUP_DATA_MAGIC[2];
        bytes[startup + 3] = STARTUP_DATA_MAGIC[3];
        bytes[startup + 4] = STARTUP_DATA_MAGIC[4];
        bytes[startup + 5] = STARTUP_DATA_MAGIC[5];
        bytes[startup + 6] = STARTUP_DATA_MAGIC[6];
        bytes[startup + 7] = STARTUP_DATA_MAGIC[7];
        bytes[startup + 8] = ROOT_STARTUP_ABI_REVISION as u8;
        bytes[startup + 10] = STARTUP_DATA_HEADER_BYTES as u8;
        bytes[startup + 12] = STARTUP_DATA_FLAG_NO_ENVIRONMENT as u8;
        bytes[startup + 16] = STARTUP_DATA_HEADER_BYTES as u8;
        bytes[startup + 24] = STARTUP_ARG_RECORD_BYTES as u8;
        bytes[startup + 28] = STARTUP_DATA_HEADER_BYTES as u8;
        bytes[startup + 32] = STARTUP_DATA_HEADER_BYTES as u8;
        index = startup + 40;
        while index < startup + 56 {
            bytes[index] = 0xC3;
            index += 1;
        }
        bytes
    }

    struct ApprovedEntropy;

    impl BootLayoutEntropySource for ApprovedEntropy {
        fn decide(
            &mut self,
            _domain: BootLayoutDomain,
        ) -> Result<BootLayoutEntropyDecision, BootLayoutEntropyError> {
            Ok(BootLayoutEntropyDecision::Approved {
                source_key: [0x71; 32],
                entropy_quality: 9,
                receipt_digest: [0x72; 32],
            })
        }
    }

    struct DegradedEntropy;

    impl BootLayoutEntropySource for DegradedEntropy {
        fn decide(
            &mut self,
            _domain: BootLayoutDomain,
        ) -> Result<BootLayoutEntropyDecision, BootLayoutEntropyError> {
            Ok(BootLayoutEntropyDecision::DegradedNoEntropy)
        }
    }

    struct InvalidApprovedEntropy;

    impl BootLayoutEntropySource for InvalidApprovedEntropy {
        fn decide(
            &mut self,
            _domain: BootLayoutDomain,
        ) -> Result<BootLayoutEntropyDecision, BootLayoutEntropyError> {
            Ok(BootLayoutEntropyDecision::Approved {
                source_key: [0; 32],
                entropy_quality: 9,
                receipt_digest: [0x72; 32],
            })
        }
    }

    struct FailingEntropy(BootLayoutEntropyError);

    impl BootLayoutEntropySource for FailingEntropy {
        fn decide(
            &mut self,
            _domain: BootLayoutDomain,
        ) -> Result<BootLayoutEntropyDecision, BootLayoutEntropyError> {
            Err(self.0)
        }
    }

    #[test]
    fn placement_groups_preserve_relative_offsets_alignment_and_stack_guards() {
        let image_plan_bytes = image_plan_bytes();
        let handle_plan_bytes = handle_plan_bytes();
        let root = root_source(&image_plan_bytes, &handle_plan_bytes, valid_blueprint());
        let plan = prepare_boot_root_layout(
            BootGenerationId::new(3).unwrap(),
            BUNDLE_DIGEST,
            AddressSpaceId::new(2, 4).unwrap(),
            1,
            BootLayoutPolicy::new(0x0000_4000_1000, 0x0000_8000_0000, 0x100).unwrap(),
            None,
            root,
            &mut ApprovedEntropy,
        )
        .unwrap();

        let code = plan.mapping(0).unwrap();
        let data = plan.mapping(1).unwrap();
        let stack = plan.mapping(3).unwrap();
        assert_eq!(code.mapping_index(), 0);
        assert_eq!(code.base() % (2 * 1024 * 1024), 0);
        assert_eq!(data.base() - code.base(), 0x2000);
        assert_eq!(stack.mapping().guard_low_bytes, PAGE_SIZE);
        assert_eq!(stack.mapping().guard_high_bytes, PAGE_SIZE);
        let group_end = data.base() + data.mapping().memory_bytes;
        let stack_guard_start = stack.base() - PAGE_SIZE;
        let stack_guard_end = stack.base() + stack.mapping().memory_bytes + PAGE_SIZE;
        assert!(group_end <= stack_guard_start || stack_guard_end <= code.base());
        assert_eq!(plan.entry_va(), code.base() + 0x100);
        assert_eq!(plan.initial_sp(), stack.base() + plan.initial_sp_offset());
        assert!(plan.initial_sp_offset() < 0x3ff0);
        assert!(plan.initial_sp_offset() >= 0x3ff0 - 0x100);
        assert_eq!(plan.initial_sp_offset() % 16, 0);
        assert_eq!(plan.tls_tp(), Some(data.base() + 0x100));
        assert_eq!(plan.entropy_quality(), 9);
        assert!(!digest_is_zero(&plan.entropy_binding_digest()));
        assert!(!digest_is_zero(&plan.placement_digest()));
        assert_eq!(plan.generation(), BootGenerationId::new(3).unwrap());
        assert_eq!(plan.root_index(), 0);
        assert_eq!(plan.role(), RootRoleId::new(9).unwrap());
        assert_eq!(plan.address_space(), AddressSpaceId::new(2, 4).unwrap());
        assert_eq!(plan.layout_generation(), 1);
        assert_eq!(plan.layout_window_start(), 0x0000_4000_1000);
        assert_eq!(plan.layout_window_end(), 0x0000_8000_0000);
    }

    #[test]
    fn exact_domain_is_deterministic_but_address_space_changes_the_digest() {
        let image_plan_bytes = image_plan_bytes();
        let handle_plan_bytes = handle_plan_bytes();
        let root = root_source(&image_plan_bytes, &handle_plan_bytes, valid_blueprint());
        let policy = BootLayoutPolicy::new(0x0000_4000_0000, 0x0000_8000_0000, 0x100).unwrap();
        let first = prepare_boot_root_layout(
            BootGenerationId::new(3).unwrap(),
            BUNDLE_DIGEST,
            AddressSpaceId::new(2, 4).unwrap(),
            1,
            policy,
            None,
            root,
            &mut ApprovedEntropy,
        )
        .unwrap();
        let replay = prepare_boot_root_layout(
            BootGenerationId::new(3).unwrap(),
            BUNDLE_DIGEST,
            AddressSpaceId::new(2, 4).unwrap(),
            1,
            policy,
            None,
            root,
            &mut ApprovedEntropy,
        )
        .unwrap();
        assert_eq!(first, replay);

        let other_space = prepare_boot_root_layout(
            BootGenerationId::new(3).unwrap(),
            BUNDLE_DIGEST,
            AddressSpaceId::new(3, 4).unwrap(),
            1,
            policy,
            None,
            root,
            &mut ApprovedEntropy,
        )
        .unwrap();
        assert_ne!(first.placement_digest(), other_space.placement_digest());
        assert_ne!(
            first.entropy_binding_digest(),
            other_space.entropy_binding_digest()
        );
    }

    #[test]
    fn import_window_is_system_placed_nonoverlapping_and_digest_bound() {
        let image_plan_bytes = image_plan_bytes();
        let handle_plan_bytes = handle_plan_bytes();
        let root = root_source(&image_plan_bytes, &handle_plan_bytes, valid_blueprint());
        let policy = BootLayoutPolicy::new(0x0000_4000_0000, 0x0000_8000_0000, 0x100).unwrap();
        let without = prepare_boot_root_layout(
            BootGenerationId::new(3).unwrap(),
            BUNDLE_DIGEST,
            AddressSpaceId::new(2, 4).unwrap(),
            1,
            policy,
            None,
            root,
            &mut ApprovedEntropy,
        )
        .unwrap();
        let with = prepare_boot_root_layout(
            BootGenerationId::new(3).unwrap(),
            BUNDLE_DIGEST,
            AddressSpaceId::new(2, 4).unwrap(),
            1,
            policy,
            Some(2 * PAGE_SIZE),
            root,
            &mut ApprovedEntropy,
        )
        .unwrap();
        let (window, bytes) = with.import_window().unwrap();
        assert_eq!(bytes, 2 * PAGE_SIZE);
        assert_eq!(window & (PAGE_SIZE - 1), 0);
        for placement in with.mappings.iter().flatten() {
            let record = placement.mapping();
            let start = placement.base() - record.guard_low_bytes;
            let end = placement.base() + record.memory_bytes + record.guard_high_bytes;
            assert!(window + bytes <= start || end <= window);
        }
        assert_ne!(without.placement_digest(), with.placement_digest());
        assert_eq!(without.import_window(), None);
        assert_eq!(
            prepare_boot_root_layout(
                BootGenerationId::new(3).unwrap(),
                BUNDLE_DIGEST,
                AddressSpaceId::new(2, 4).unwrap(),
                1,
                policy,
                Some(PAGE_SIZE + 1),
                root,
                &mut ApprovedEntropy,
            ),
            Err(BootRootLayoutError::InvalidFinalPlacement)
        );
    }

    #[test]
    fn degraded_mode_is_explicit_and_invalid_approved_evidence_fails_closed() {
        let image_plan_bytes = image_plan_bytes();
        let handle_plan_bytes = handle_plan_bytes();
        let root = root_source(&image_plan_bytes, &handle_plan_bytes, valid_blueprint());
        let args = (
            BootGenerationId::new(3).unwrap(),
            AddressSpaceId::new(2, 4).unwrap(),
            BootLayoutPolicy::new(0x0000_4000_0000, 0x0000_8000_0000, 0x100).unwrap(),
        );
        let degraded = prepare_boot_root_layout(
            args.0,
            BUNDLE_DIGEST,
            args.1,
            1,
            args.2,
            None,
            root,
            &mut DegradedEntropy,
        )
        .unwrap();
        assert_eq!(degraded.entropy_quality(), 0);
        assert!(!digest_is_zero(&degraded.entropy_binding_digest()));

        assert_eq!(
            prepare_boot_root_layout(
                args.0,
                BUNDLE_DIGEST,
                args.1,
                1,
                args.2,
                None,
                root,
                &mut InvalidApprovedEntropy,
            ),
            Err(BootRootLayoutError::InvalidEntropyEvidence)
        );
        assert_eq!(
            prepare_boot_root_layout(
                args.0,
                BUNDLE_DIGEST,
                args.1,
                1,
                args.2,
                None,
                root,
                &mut FailingEntropy(BootLayoutEntropyError::Unavailable),
            ),
            Err(BootRootLayoutError::Entropy(
                BootLayoutEntropyError::Unavailable
            ))
        );
        assert_eq!(
            prepare_boot_root_layout(
                args.0,
                BUNDLE_DIGEST,
                args.1,
                1,
                args.2,
                None,
                root,
                &mut FailingEntropy(BootLayoutEntropyError::Retired),
            ),
            Err(BootRootLayoutError::Entropy(
                BootLayoutEntropyError::Retired
            ))
        );
    }

    #[test]
    fn source_counts_and_alignment_capacity_are_rechecked_before_any_plan_exists() {
        assert!(BootLayoutPolicy::new(0x4000_0000, 0x8000_0000, 0).is_none());
        assert!(BootLayoutPolicy::new(0x4000_0000, 0x8000_0000, 17).is_none());
        assert!(
            BootLayoutPolicy::new(SV39_USER_HALF_END, SV39_USER_HALF_END + PAGE_SIZE, 0x100)
                .is_none()
        );
        assert!(BootLayoutPolicy::new(1 << 39, (1 << 39) + PAGE_SIZE, 0x100).is_none());
        let image_plan_bytes = image_plan_bytes();
        let handle_plan_bytes = handle_plan_bytes();
        let mut wrong = valid_blueprint();
        wrong.zeroed_private_pages += 1;
        let wrong_root = root_source(&image_plan_bytes, &handle_plan_bytes, wrong);
        assert_eq!(
            prepare_boot_root_layout(
                BootGenerationId::new(3).unwrap(),
                BUNDLE_DIGEST,
                AddressSpaceId::new(2, 4).unwrap(),
                1,
                BootLayoutPolicy::new(0x0000_4000_0000, 0x0000_8000_0000, 0x100).unwrap(),
                None,
                wrong_root,
                &mut ApprovedEntropy,
            ),
            Err(BootRootLayoutError::WrongRootSource)
        );

        let root = root_source(&image_plan_bytes, &handle_plan_bytes, valid_blueprint());
        assert!(matches!(
            prepare_boot_root_layout(
                BootGenerationId::new(3).unwrap(),
                BUNDLE_DIGEST,
                AddressSpaceId::new(2, 4).unwrap(),
                1,
                BootLayoutPolicy::new(0x0000_4000_1000, 0x0000_4010_0000, 0x100).unwrap(),
                None,
                root,
                &mut ApprovedEntropy,
            ),
            Err(BootRootLayoutError::Layout(LayoutError::MalformedRange))
        ));

        assert_eq!(
            prepare_boot_root_layout(
                BootGenerationId::new(3).unwrap(),
                BUNDLE_DIGEST,
                AddressSpaceId::new(2, 4).unwrap(),
                1,
                BootLayoutPolicy::new(0x0000_4000_0000, 0x0000_8000_0000, 0x4000).unwrap(),
                None,
                root,
                &mut ApprovedEntropy,
            ),
            Err(BootRootLayoutError::InvalidFinalPlacement)
        );
    }

    fn valid_blueprint() -> BootRootBlueprint {
        BootRootBlueprint {
            #[cfg(feature = "c4-memory-import")]
            memory_limits: crate::boot_generation::memory_limits_for_test(),
            root_index: 0,
            role: RootRoleId::new(9).unwrap(),
            dependency_mask: 0,
            root_image_plan_digest: [0x11; 32],
            execution_context_digest: [0x12; 32],
            initial_handle_plan_digest: [0x13; 32],
            root_image_bytes_digest: object_digest(BootObjectKind::RootImageBytes, &IMAGE_BYTES),
            package_revision_digest: PACKAGE_DIGEST,
            ready_contract_digest: [0x15; 32],
            entry_contract: EntryContractId::new([0xC3; 16]).unwrap(),
            launch_timeout_ticks: 100,
            layout_window_start: 0x0000_4000_0000,
            layout_window_end: 0x0000_8000_0000,
            max_stack_random_padding: 0x100,
            mapping_count: 4,
            startup_abi_revision: ROOT_STARTUP_ABI_REVISION,
            startup_mapping_index: 2,
            startup_data_offset: 0,
            startup_data_bytes: STARTUP_DATA_HEADER_BYTES as u32,
            initial_handle_count: 0,
            immutable_image_pages: 3,
            private_image_pages: 1,
            zeroed_private_pages: 4,
            driver_dma_window_count: 0,
            driver_dma_window_policy_digest: [0; 32],
            bulk_buffer_window_count: 0,
            bulk_buffer_window_policy_digest: [0; 32],
        }
    }

    fn root_source<'a>(
        image_plan_bytes: &'a [u8],
        handle_plan_bytes: &'a [u8],
        blueprint: BootRootBlueprint,
    ) -> BootRootMaterializationSource<'a> {
        BootRootMaterializationSource {
            blueprint,
            image_plan: RootImagePlanView::parse(image_plan_bytes).unwrap(),
            execution_context: BootExecutionContextPlan {
                root_role_id: 9,
                system_workspace_id: 4,
                workspace_generation: 2,
                identity_policy_revision: 3,
                charge_policy_revision: 5,
                package_revision_digest: PACKAGE_DIGEST,
            },
            initial_handles: InitialHandlePlanView::parse(handle_plan_bytes).unwrap(),
            image_bytes: &IMAGE_BYTES,
            root_role_id: 9,
            driver_dma_window_profiles: [None; MAX_ROOT_IMAGE_MAPPINGS],
            bulk_buffer_window_profiles: [None; MAX_ROOT_IMAGE_MAPPINGS],
        }
    }

    fn image_plan_bytes() -> [u8; ROOT_IMAGE_PLAN_HEADER_BYTES + 4 * ROOT_IMAGE_MAPPING_BYTES] {
        let mut bytes = [0u8; ROOT_IMAGE_PLAN_HEADER_BYTES + 4 * ROOT_IMAGE_MAPPING_BYTES];
        bytes[..8].copy_from_slice(&ROOT_IMAGE_PLAN_MAGIC);
        put_u16(&mut bytes, 8, ROOT_IMAGE_PLAN_VERSION);
        put_u16(&mut bytes, 10, ROOT_IMAGE_PLAN_HEADER_BYTES as u16);
        put_u32(&mut bytes, 12, ROOT_IMAGE_FLAG_WIRED_ONLY);
        put_u16(&mut bytes, 16, ROOT_IMAGE_MAPPING_BYTES as u16);
        put_u16(&mut bytes, 18, ExecutionClass::NativeRv64Integer as u16);
        put_u32(&mut bytes, 20, KERNEL_ABI_REVISION);
        put_u16(&mut bytes, 24, TrapAbiClass::ScriptOsNative as u16);
        put_u16(&mut bytes, 26, ROOT_STARTUP_ABI_REVISION);
        put_u32(&mut bytes, 28, ROOT_LOADER_POLICY_REVISION);
        put_u32(&mut bytes, 32, 4);
        put_u32(&mut bytes, 36, 0);
        put_u32(&mut bytes, 40, 0);
        put_u32(&mut bytes, 44, 3);
        put_u32(&mut bytes, 48, 1);
        put_u32(&mut bytes, 52, 3);
        put_u64(&mut bytes, 56, 0x100);
        put_u64(&mut bytes, 64, 0x3ff0);
        put_u64(&mut bytes, 72, 0x100);
        bytes[80..112].copy_from_slice(&PACKAGE_DIGEST);
        put_u32(&mut bytes, 112, 2);
        put_u32(&mut bytes, 116, NO_MAPPING_INDEX);
        put_u32(&mut bytes, 124, STARTUP_DATA_HEADER_BYTES as u32);

        put_mapping(
            &mut bytes,
            0,
            RootImageMappingKind::SealedImage,
            0b101,
            0,
            0,
            0x2000,
            2 * 1024 * 1024,
            0,
            0x2000,
            0,
            0,
        );
        put_mapping(
            &mut bytes,
            1,
            RootImageMappingKind::PrivateImage,
            0b011,
            0,
            0x2000,
            0x1000,
            PAGE_SIZE,
            0x2000,
            0x1000,
            0,
            0,
        );
        put_mapping(
            &mut bytes,
            2,
            RootImageMappingKind::SealedImage,
            0b001,
            1,
            0,
            PAGE_SIZE,
            PAGE_SIZE,
            0x3000,
            PAGE_SIZE,
            0,
            0,
        );
        put_mapping(
            &mut bytes,
            3,
            RootImageMappingKind::Stack,
            0b011,
            2,
            PAGE_SIZE,
            0x4000,
            PAGE_SIZE,
            0,
            0,
            PAGE_SIZE,
            PAGE_SIZE,
        );
        bytes
    }

    #[allow(clippy::too_many_arguments)]
    fn put_mapping(
        bytes: &mut [u8],
        index: usize,
        kind: RootImageMappingKind,
        permissions: u16,
        group: u32,
        relative_offset: u64,
        memory_bytes: u64,
        alignment: u64,
        source_offset: u64,
        source_bytes: u64,
        guard_low: u64,
        guard_high: u64,
    ) {
        let offset = ROOT_IMAGE_PLAN_HEADER_BYTES + index * ROOT_IMAGE_MAPPING_BYTES;
        put_u16(bytes, offset, kind as u16);
        put_u16(bytes, offset + 2, permissions);
        put_u32(bytes, offset + 4, group);
        put_u64(bytes, offset + 8, relative_offset);
        put_u64(bytes, offset + 16, memory_bytes);
        put_u64(bytes, offset + 24, alignment);
        put_u64(bytes, offset + 32, source_offset);
        put_u64(bytes, offset + 40, source_bytes);
        put_u64(bytes, offset + 48, guard_low);
        put_u64(bytes, offset + 56, guard_high);
    }

    fn handle_plan_bytes() -> [u8; INITIAL_HANDLE_PLAN_HEADER_BYTES] {
        let mut bytes = [0u8; INITIAL_HANDLE_PLAN_HEADER_BYTES];
        bytes[..8].copy_from_slice(&INITIAL_HANDLE_PLAN_MAGIC);
        put_u16(&mut bytes, 8, INITIAL_HANDLE_PLAN_VERSION);
        put_u16(&mut bytes, 10, INITIAL_HANDLE_PLAN_HEADER_BYTES as u16);
        put_u16(&mut bytes, 16, INITIAL_HANDLE_RECORD_BYTES as u16);
        put_u32(&mut bytes, 24, 1);
        bytes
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
}
