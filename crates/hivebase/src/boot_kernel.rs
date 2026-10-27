//! D123 raw-slot SoS kernel materialization authority.
//!
//! The shared decoder proves canonical signed intent. This module adds the HiveBase-only facts:
//! machine-policy placement, exact D121 backing, copy/zero content, Sv39x4 publication and the
//! sole execution record. It has no legacy loader, `GuestContext` or runtime dispatcher adapter.

#![allow(dead_code)]

use core::arch::global_asm;
use core::ptr::NonNull;
#[cfg(not(target_arch = "riscv64"))]
use core::sync::atomic::{compiler_fence, Ordering};

use shared::boot_bundle::{
    boot_bundle_digest, boot_object_digest, BootBundleError, BootBundleView, BootObjectKind,
    M1LocalSourceIdentity,
};
use shared::boot_kernel::{
    boot_generation_materialized_digest, kernel_bootstrap_binding_digest,
    KernelBootstrapEntryRegisters, KernelBootstrapMapping, KernelBootstrapMappingKind,
    KernelBootstrapPlacementProfile, KernelBootstrapPlacementWindow, KernelBootstrapPlanError,
    KernelBootstrapPlanHeader, KernelBootstrapPlanView, KernelDeviceApertureProfile,
    KERNEL_BOOTSTRAP_ENTRY_FEATURES_V1, KERNEL_BOOTSTRAP_ENTRY_VSSTATUS,
    KERNEL_BOOTSTRAP_MAX_MAPPINGS, KERNEL_BOOTSTRAP_PLACEMENT_GROUPS, KERNEL_PAGE_BYTES,
};
use shared::boot_private_handoff::{
    BOOT_PRIVATE_RESIDENT_ARENA_BASE, BOOT_PRIVATE_RESIDENT_ARENA_BYTES,
};
use shared::device_gateway::WorkspaceResourceIdentity;

use crate::boot_private_handoff::{
    commit_aperture, prepare_aperture, BootPrivateApertureError, BootPrivateApertureMap,
    BootWorkspaceGStageTables, PRIVATE_L0_TABLE_COUNT,
};
use crate::boot_reservation::{
    map_kernel_extent, BootHandoffControlBacking, BootHandoffPageReservation,
    BootResidentArenaReservation, BootSourceApertureBacking,
};
use crate::boot_store::{
    BootKernelMaterializationSource, BootSourceLeaseAuthority, BootSourcePresentation,
};
use crate::device_gstage::DeviceGStageTableTarget;
use crate::frame_ledger::{BootFrameLease, BootFrameLeasePurpose, FRAME_BYTES};

global_asm!(include_str!("boot_kernel_entry.S"));

extern "C" {
    fn _enter_formal_boot_kernel(frame: *mut BootKernelTrapFrame) -> !;
}

const PAGES_PER_EXTENT: usize = FRAME_BYTES / KERNEL_PAGE_BYTES as usize;
const MAX_RESIDENT_EXTENTS: usize = 64;
const MAX_STACK_EXTENTS: usize = 1;
const MAX_VS_TABLE_EXTENTS: usize = 2;
const MAX_GSTAGE_EXTENTS: usize = 1;
const MAX_GSTAGE_L1_TABLES: usize = 8;
const MAX_GSTAGE_L0_TABLES: usize = 128;
const GSTAGE_ROOT_PAGES: usize = 4;
const DEVICE_APERTURE_TABLE_PAGES: usize = 2;
const PRIVATE_APERTURE_L1_PAGES: usize = 1;
const ROOT_ENTRIES: usize = 2048;
const TABLE_ENTRIES: usize = 512;
const ROOT_BYTES: usize = 16 * 1024;
const TABLE_BYTES: usize = 4096;
const MAX_VMID: u16 = (1 << 14) - 1;
const MAX_PHYSICAL_EXCLUSIVE: usize = 1usize << 56;

const SYSTEM_BOOT_WORKSPACE_SLOT: u32 = 0;
const SYSTEM_BOOT_WORKSPACE_GENERATION: u32 =
    shared::boot_kernel::QEMU_VIRT_BOOT_WORKSPACE_GENERATION;
const SYSTEM_BOOT_VHART: u64 = shared::boot_kernel::QEMU_VIRT_BOOT_DECISION_VHART;
const SYSTEM_BOOT_VMID: u16 = shared::boot_kernel::QEMU_VIRT_BOOT_VMIDS[0];

const PTE_V: usize = 1 << 0;
const PTE_R: usize = 1 << 1;
const PTE_W: usize = 1 << 2;
const PTE_X: usize = 1 << 3;
const PTE_U: usize = 1 << 4;
const PTE_A: usize = 1 << 6;
const PTE_D: usize = 1 << 7;

const PLACEMENT_DOMAIN: &[u8] = b"ScriptOS HiveBaseKernelPlacement v1\0";
const MAPPING_CONTENT_DOMAIN: &[u8] = b"ScriptOS HiveBaseKernelMappingContent v1\0";
const RECEIPT_DOMAIN: &[u8] = b"ScriptOS HiveBaseKernelBootstrapReceipt v4\0";

const _: () = {
    assert!(PAGES_PER_EXTENT == 512);
    assert!(ROOT_BYTES == GSTAGE_ROOT_PAGES * TABLE_BYTES);
    assert!(KERNEL_BOOTSTRAP_PLACEMENT_GROUPS == 3);
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KernelBootstrapMaterializationError {
    InvalidMachineProfile,
    SourceIdentityMismatch,
    Bundle(BootBundleError),
    KernelPlan(KernelBootstrapPlanError),
    KernelObjectDigestMismatch,
    PlacementExhausted,
    ResourceProfileExceeded,
    BackingExhausted,
    BackingAuthorityMismatch,
    PageTableCapacityExceeded,
    PageTableConflict,
    AddressOverflow,
    ExecutionRecordConflict,
}

impl From<BootBundleError> for KernelBootstrapMaterializationError {
    fn from(error: BootBundleError) -> Self {
        Self::Bundle(error)
    }
}

impl From<KernelBootstrapPlanError> for KernelBootstrapMaterializationError {
    fn from(error: KernelBootstrapPlanError) -> Self {
        Self::KernelPlan(error)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum KernelPlacementQuality {
    DegradedNoEntropy = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KernelBootstrapMachineProfile {
    machine_policy_digest: [u8; 32],
    workspace: WorkspaceResourceIdentity,
    decision_hart: u64,
    decision_vhart: u64,
    vmid: u16,
    windows: [KernelBootstrapPlacementWindow; KERNEL_BOOTSTRAP_PLACEMENT_GROUPS as usize],
    device_aperture: Option<KernelDeviceApertureProfile>,
    placement_quality: KernelPlacementQuality,
    m1_route: Option<(
        M1LocalSourceIdentity,
        crate::boot_store::m1::M1KernelApproval,
    )>,
}

impl KernelBootstrapMachineProfile {
    pub(crate) const fn workspace(self) -> WorkspaceResourceIdentity {
        self.workspace
    }

    /// Construct the one QEMU M1 SYSTEM boot profile. Workspace/vHart/VMID are profile facts,
    /// never caller-selected aliases for a normal workspace.
    pub(crate) fn qemu_virt_m1_system_boot(
        machine_policy_digest: [u8; 32],
        decision_hart: u64,
        placement: KernelBootstrapPlacementProfile,
        device_aperture: KernelDeviceApertureProfile,
    ) -> Result<Self, KernelBootstrapMaterializationError> {
        let workspace = WorkspaceResourceIdentity::new(
            SYSTEM_BOOT_WORKSPACE_SLOT,
            SYSTEM_BOOT_WORKSPACE_GENERATION,
        )
        .expect("the QEMU M1 SYSTEM boot identity has a nonzero generation");
        if digest_is_zero(&machine_policy_digest) || SYSTEM_BOOT_VMID > MAX_VMID {
            return Err(KernelBootstrapMaterializationError::InvalidMachineProfile);
        }
        Ok(Self {
            machine_policy_digest,
            workspace,
            decision_hart,
            decision_vhart: SYSTEM_BOOT_VHART,
            vmid: SYSTEM_BOOT_VMID,
            windows: placement.windows(),
            device_aperture: Some(device_aperture),
            placement_quality: KernelPlacementQuality::DegradedNoEntropy,
            m1_route: None,
        })
    }

    /// Approved fixed local route, projected from the retained authenticated parent and the same
    /// complete machine policy. Neither a guest tuple nor a logical WorkspaceId selects a route.
    pub(crate) fn qemu_virt_m1_local_boot(
        source: &BootSourceLeaseAuthority,
        policy: crate::boot_store::BootMachinePolicy<'_>,
        system: bool,
    ) -> Result<Self, KernelBootstrapMaterializationError> {
        if crate::context::this_hart() != crate::mp::init_hart_id() {
            return Err(KernelBootstrapMaterializationError::InvalidMachineProfile);
        }
        let decision_hart = u64::try_from(crate::mp::init_hart_id())
            .map_err(|_| KernelBootstrapMaterializationError::InvalidMachineProfile)?;
        let index = if system { 0 } else { 1 };
        let workspace = WorkspaceResourceIdentity::new(
            index,
            shared::boot_kernel::QEMU_VIRT_BOOT_WORKSPACE_GENERATION,
        )
        .ok_or(KernelBootstrapMaterializationError::InvalidMachineProfile)?;
        let presentation = source
            .presentation_for(workspace)
            .ok_or(KernelBootstrapMaterializationError::SourceIdentityMismatch)?;
        let identity = presentation
            .lease()
            .m1_local_source()
            .ok_or(KernelBootstrapMaterializationError::SourceIdentityMismatch)?;
        if identity.is_system() != system
            || policy.policy_digest() != presentation.machine_policy_digest()
        {
            return Err(KernelBootstrapMaterializationError::SourceIdentityMismatch);
        }
        let placement = policy
            .m1_kernel_bootstrap_profile(system)
            .ok_or(KernelBootstrapMaterializationError::InvalidMachineProfile)?;
        let approval = policy
            .m1_kernel_approval(system)
            .ok_or(KernelBootstrapMaterializationError::InvalidMachineProfile)?;
        Ok(Self {
            machine_policy_digest: policy.policy_digest(),
            workspace,
            decision_hart,
            decision_vhart: shared::boot_kernel::QEMU_VIRT_BOOT_DECISION_VHART,
            vmid: shared::boot_kernel::QEMU_VIRT_BOOT_VMIDS[index as usize],
            windows: placement.windows(),
            device_aperture: system.then_some(policy.kernel_device_aperture()),
            placement_quality: KernelPlacementQuality::DegradedNoEntropy,
            m1_route: Some((identity, approval)),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum KernelBackingClass {
    Resident = 1,
    Stack = 2,
    VsPageTables = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PreparedKernelMapping {
    mapping: KernelBootstrapMapping,
    final_address: u64,
    backing_class: KernelBackingClass,
    first_backing_page: u32,
    page_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GStageL1Plan {
    root_index: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GStageL0Plan {
    root_index: u16,
    middle_index: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GStageTablePlan {
    l1: [Option<GStageL1Plan>; MAX_GSTAGE_L1_TABLES],
    l1_count: usize,
    l0: [Option<GStageL0Plan>; MAX_GSTAGE_L0_TABLES],
    l0_count: usize,
    total_pages: usize,
}

pub(crate) struct PreparedKernelBootstrap<'a> {
    presentation: BootSourcePresentation,
    header: KernelBootstrapPlanHeader,
    image_bytes: &'a [u8],
    kernel_plan_object_index: u32,
    kernel_plan_object_digest: [u8; 32],
    kernel_image_object_index: u32,
    kernel_image_object_digest: [u8; 32],
    kernel_binding_digest: [u8; 32],
    profile: KernelBootstrapMachineProfile,
    group_bases: [u64; KERNEL_BOOTSTRAP_PLACEMENT_GROUPS as usize],
    mappings: [Option<PreparedKernelMapping>; KERNEL_BOOTSTRAP_MAX_MAPPINGS as usize],
    mapping_count: usize,
    resident_pages: usize,
    stack_pages: usize,
    vs_table_pages: usize,
    gstage: GStageTablePlan,
    entry: u64,
    stack_pointer: u64,
    stack_padding: u16,
}

pub(crate) fn prepare_kernel_bootstrap<'a>(
    source: &BootKernelMaterializationSource<'a>,
    profile: KernelBootstrapMachineProfile,
) -> Result<PreparedKernelBootstrap<'a>, KernelBootstrapMaterializationError> {
    let presentation = source.presentation();
    let lease = presentation.lease();
    let bytes = source.bytes();
    // Only the original protected route constructor admits a complete authenticated local tuple.
    if lease.m1_local_source() != profile.m1_route.map(|(identity, _)| identity)
        || profile.machine_policy_digest != presentation.machine_policy_digest()
        || bytes.len() as u64 != lease.bundle_bytes()
        || boot_bundle_digest(bytes) != lease.bundle_digest()
    {
        return Err(KernelBootstrapMaterializationError::SourceIdentityMismatch);
    }

    let bundle = BootBundleView::parse(bytes)?;
    if bundle.header().generation_sequence != presentation.generation_sequence() {
        return Err(KernelBootstrapMaterializationError::SourceIdentityMismatch);
    }
    let plan_index = bundle.kernel_bootstrap_plan_object_index()?;
    let image_index = bundle.kernel_image_bytes_object_index()?;
    let plan_object = bundle.object(plan_index)?;
    let image_object = bundle.object(image_index)?;
    let plan_bytes = bundle.object_bytes(plan_index)?;
    let image_bytes = bundle.object_bytes(image_index)?;
    if boot_object_digest(BootObjectKind::KernelBootstrapPlan, plan_bytes) != plan_object.digest
        || boot_object_digest(BootObjectKind::KernelImageBytes, image_bytes) != image_object.digest
    {
        return Err(KernelBootstrapMaterializationError::KernelObjectDigestMismatch);
    }
    let plan = KernelBootstrapPlanView::parse(plan_bytes)?;
    plan.validate_image_object(image_index as u32, image_object.bytes)?;
    let header = plan.header();
    if let Some((_, approval)) = profile.m1_route {
        if !approval.matches_plan(
            plan_index as u32,
            image_index as u32,
            header.kernel_revision_digest,
            plan_object.digest,
            image_object.digest,
        ) {
            return Err(KernelBootstrapMaterializationError::SourceIdentityMismatch);
        }
    }

    let mut group_spans = [0u64; KERNEL_BOOTSTRAP_PLACEMENT_GROUPS as usize];
    let mut group_alignments = [KERNEL_PAGE_BYTES; KERNEL_BOOTSTRAP_PLACEMENT_GROUPS as usize];
    for index in 0..header.mapping_count as usize {
        let mapping = plan.mapping(index)?;
        let group = mapping.placement_group as usize;
        let end = mapping
            .relative_offset
            .checked_add(mapping.memory_bytes)
            .and_then(|value| value.checked_add(mapping.guard_high_bytes))
            .ok_or(KernelBootstrapMaterializationError::AddressOverflow)?;
        group_spans[group] = group_spans[group].max(end);
        group_alignments[group] = group_alignments[group].max(mapping.alignment);
    }

    let mut group_bases = [0u64; KERNEL_BOOTSTRAP_PLACEMENT_GROUPS as usize];
    for group in 0..group_bases.len() {
        group_bases[group] = choose_group_base(
            profile.windows[group],
            group_spans[group],
            group_alignments[group],
            group as u32,
            presentation,
        )?;
    }

    let mut mappings = [None; KERNEL_BOOTSTRAP_MAX_MAPPINGS as usize];
    let mut resident_pages = 0usize;
    let mut stack_pages = 0usize;
    let mut vs_table_pages = 0usize;
    for index in 0..header.mapping_count as usize {
        let mapping = plan.mapping(index)?;
        let page_count = usize::try_from(mapping.memory_bytes / KERNEL_PAGE_BYTES)
            .map_err(|_| KernelBootstrapMaterializationError::ResourceProfileExceeded)?;
        let (backing_class, first_page) = match mapping.kind {
            KernelBootstrapMappingKind::SealedImage
            | KernelBootstrapMappingKind::PrivateImage
            | KernelBootstrapMappingKind::ZeroedPrivate => {
                let first = resident_pages;
                resident_pages = resident_pages
                    .checked_add(page_count)
                    .ok_or(KernelBootstrapMaterializationError::ResourceProfileExceeded)?;
                (KernelBackingClass::Resident, first)
            }
            KernelBootstrapMappingKind::BootstrapStack => {
                let first = stack_pages;
                stack_pages = stack_pages
                    .checked_add(page_count)
                    .ok_or(KernelBootstrapMaterializationError::ResourceProfileExceeded)?;
                (KernelBackingClass::Stack, first)
            }
            KernelBootstrapMappingKind::BootstrapPageTables => {
                let first = vs_table_pages;
                vs_table_pages = vs_table_pages
                    .checked_add(page_count)
                    .ok_or(KernelBootstrapMaterializationError::ResourceProfileExceeded)?;
                (KernelBackingClass::VsPageTables, first)
            }
        };
        let final_address = group_bases[mapping.placement_group as usize]
            .checked_add(mapping.relative_offset)
            .ok_or(KernelBootstrapMaterializationError::AddressOverflow)?;
        mappings[index] = Some(PreparedKernelMapping {
            mapping,
            final_address,
            backing_class,
            first_backing_page: u32::try_from(first_page)
                .map_err(|_| KernelBootstrapMaterializationError::ResourceProfileExceeded)?,
            page_count: u32::try_from(page_count)
                .map_err(|_| KernelBootstrapMaterializationError::ResourceProfileExceeded)?,
        });
    }

    enforce_extent_ceiling(resident_pages, MAX_RESIDENT_EXTENTS)?;
    enforce_extent_ceiling(stack_pages, MAX_STACK_EXTENTS)?;
    enforce_extent_ceiling(vs_table_pages, MAX_VS_TABLE_EXTENTS)?;
    let gstage = derive_gstage_table_plan(
        &mappings[..header.mapping_count as usize],
        profile.device_aperture,
    )?;
    enforce_extent_ceiling(gstage.total_pages, MAX_GSTAGE_EXTENTS)?;

    let entry_mapping = mappings[header.entry_mapping_index as usize].ok_or(
        KernelBootstrapMaterializationError::KernelPlan(KernelBootstrapPlanError::InvalidEntry),
    )?;
    let entry = entry_mapping
        .final_address
        .checked_add(header.entry_offset)
        .ok_or(KernelBootstrapMaterializationError::AddressOverflow)?;
    let stack_mapping = mappings[header.stack_mapping_index as usize].ok_or(
        KernelBootstrapMaterializationError::KernelPlan(KernelBootstrapPlanError::InvalidStack),
    )?;
    let stack_padding = 16u16;
    let stack_pointer = stack_mapping
        .final_address
        .checked_add(header.initial_sp_top_offset)
        .and_then(|value| value.checked_sub(stack_padding as u64))
        .ok_or(KernelBootstrapMaterializationError::AddressOverflow)?;

    let kernel_binding_digest = kernel_bootstrap_binding_digest(
        lease.bundle_digest(),
        plan_index as u32,
        plan_object.digest,
        image_index as u32,
        image_object.digest,
        header,
    );
    Ok(PreparedKernelBootstrap {
        presentation,
        header,
        image_bytes,
        kernel_plan_object_index: plan_index as u32,
        kernel_plan_object_digest: plan_object.digest,
        kernel_image_object_index: image_index as u32,
        kernel_image_object_digest: image_object.digest,
        kernel_binding_digest,
        profile,
        group_bases,
        mappings,
        mapping_count: header.mapping_count as usize,
        resident_pages,
        stack_pages,
        vs_table_pages,
        gstage,
        entry,
        stack_pointer,
        stack_padding,
    })
}

fn choose_group_base(
    window: KernelBootstrapPlacementWindow,
    span: u64,
    alignment: u64,
    group: u32,
    presentation: BootSourcePresentation,
) -> Result<u64, KernelBootstrapMaterializationError> {
    if span == 0
        || alignment < KERNEL_PAGE_BYTES
        || !alignment.is_power_of_two()
        || window.start() >= window.end()
    {
        return Err(KernelBootstrapMaterializationError::PlacementExhausted);
    }
    let first = align_up_u64(window.start(), alignment)
        .ok_or(KernelBootstrapMaterializationError::AddressOverflow)?;
    let last_unaligned = window
        .end()
        .checked_sub(span)
        .ok_or(KernelBootstrapMaterializationError::PlacementExhausted)?;
    let last = align_down_u64(last_unaligned, alignment);
    if first > last {
        return Err(KernelBootstrapMaterializationError::PlacementExhausted);
    }
    let slot_count = last
        .checked_sub(first)
        .and_then(|bytes| bytes.checked_div(alignment))
        .and_then(|slots| slots.checked_add(1))
        .ok_or(KernelBootstrapMaterializationError::AddressOverflow)?;
    let lease = presentation.lease();
    let mut hasher = blake3::Hasher::new();
    hasher.update(PLACEMENT_DOMAIN);
    hasher.update(&presentation.machine_policy_digest());
    hasher.update(&lease.boot_attempt().to_le_bytes());
    hasher.update(&lease.source_lease_epoch().to_le_bytes());
    hasher.update(&presentation.generation_sequence().to_le_bytes());
    hasher.update(&group.to_le_bytes());
    hasher.update(&window.start().to_le_bytes());
    hasher.update(&window.end().to_le_bytes());
    hasher.update(&span.to_le_bytes());
    hasher.update(&alignment.to_le_bytes());
    let digest = hasher.finalize();
    let mut sample = [0u8; 8];
    sample.copy_from_slice(&digest.as_bytes()[..8]);
    let selected_slot = u64::from_le_bytes(sample) % slot_count;
    first
        .checked_add(
            selected_slot
                .checked_mul(alignment)
                .ok_or(KernelBootstrapMaterializationError::AddressOverflow)?,
        )
        .ok_or(KernelBootstrapMaterializationError::AddressOverflow)
}

fn enforce_extent_ceiling(
    pages: usize,
    ceiling: usize,
) -> Result<(), KernelBootstrapMaterializationError> {
    let extents = pages
        .checked_add(PAGES_PER_EXTENT - 1)
        .ok_or(KernelBootstrapMaterializationError::ResourceProfileExceeded)?
        / PAGES_PER_EXTENT;
    if pages == 0 || extents == 0 || extents > ceiling {
        return Err(KernelBootstrapMaterializationError::ResourceProfileExceeded);
    }
    Ok(())
}

fn derive_gstage_table_plan(
    mappings: &[Option<PreparedKernelMapping>],
    device_aperture: Option<KernelDeviceApertureProfile>,
) -> Result<GStageTablePlan, KernelBootstrapMaterializationError> {
    let mut plan = GStageTablePlan {
        l1: [None; MAX_GSTAGE_L1_TABLES],
        l1_count: 0,
        l0: [None; MAX_GSTAGE_L0_TABLES],
        l0_count: 0,
        total_pages: 0,
    };
    for prepared in mappings {
        let Some(prepared) = prepared else {
            return Err(KernelBootstrapMaterializationError::KernelPlan(
                KernelBootstrapPlanError::InvalidMapping,
            ));
        };
        let end = prepared
            .final_address
            .checked_add(prepared.mapping.memory_bytes)
            .ok_or(KernelBootstrapMaterializationError::AddressOverflow)?;
        let mut address = align_down_u64(prepared.final_address, FRAME_BYTES as u64);
        while address < end {
            let root_index = ((address >> 30) & (ROOT_ENTRIES as u64 - 1)) as u16;
            let middle_index = ((address >> 21) & (TABLE_ENTRIES as u64 - 1)) as u16;
            if !plan.l1[..plan.l1_count]
                .iter()
                .flatten()
                .any(|entry| entry.root_index == root_index)
            {
                if plan.l1_count == plan.l1.len() {
                    return Err(KernelBootstrapMaterializationError::PageTableCapacityExceeded);
                }
                plan.l1[plan.l1_count] = Some(GStageL1Plan { root_index });
                plan.l1_count += 1;
            }
            if !plan.l0[..plan.l0_count]
                .iter()
                .flatten()
                .any(|entry| entry.root_index == root_index && entry.middle_index == middle_index)
            {
                if plan.l0_count == plan.l0.len() {
                    return Err(KernelBootstrapMaterializationError::PageTableCapacityExceeded);
                }
                plan.l0[plan.l0_count] = Some(GStageL0Plan {
                    root_index,
                    middle_index,
                });
                plan.l0_count += 1;
            }
            address = address
                .checked_add(FRAME_BYTES as u64)
                .ok_or(KernelBootstrapMaterializationError::AddressOverflow)?;
        }
    }
    let private_root_index = ((shared::boot_private_handoff::BOOT_PRIVATE_SOURCE_WINDOW_BASE >> 30)
        & (ROOT_ENTRIES as u64 - 1)) as u16;
    let device_root_index =
        device_aperture.map(|profile| ((profile.start() >> 30) & (ROOT_ENTRIES as u64 - 1)) as u16);
    if device_root_index == Some(private_root_index)
        || plan.l1[..plan.l1_count].iter().flatten().any(|entry| {
            entry.root_index == private_root_index || Some(entry.root_index) == device_root_index
        })
    {
        return Err(KernelBootstrapMaterializationError::PageTableConflict);
    }
    plan.total_pages = GSTAGE_ROOT_PAGES
        .checked_add(plan.l1_count)
        .and_then(|pages| pages.checked_add(plan.l0_count))
        .and_then(|pages| {
            pages.checked_add(if device_aperture.is_some() {
                DEVICE_APERTURE_TABLE_PAGES
            } else {
                0
            })
        })
        .and_then(|pages| pages.checked_add(PRIVATE_APERTURE_L1_PAGES))
        .and_then(|pages| pages.checked_add(PRIVATE_L0_TABLE_COUNT))
        .ok_or(KernelBootstrapMaterializationError::PageTableCapacityExceeded)?;
    Ok(plan)
}

fn align_up_u64(value: u64, alignment: u64) -> Option<u64> {
    value
        .checked_add(alignment.checked_sub(1)?)
        .map(|sum| sum & !(alignment - 1))
}

const fn align_down_u64(value: u64, alignment: u64) -> u64 {
    value & !(alignment - 1)
}

const fn digest_is_zero(digest: &[u8; 32]) -> bool {
    let mut index = 0usize;
    let mut any = 0u8;
    while index < digest.len() {
        any |= digest[index];
        index += 1;
    }
    any == 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KernelBackingDisposition {
    Prepublication,
    Published,
}

struct KernelOwnedExtent {
    lease: BootFrameLease,
    base: NonNull<u8>,
}

struct KernelExtentSet<const N: usize> {
    purpose: BootFrameLeasePurpose,
    extents: [Option<KernelOwnedExtent>; N],
    count: usize,
}

impl<const N: usize> KernelExtentSet<N> {
    fn claim(
        pages: usize,
        purpose: BootFrameLeasePurpose,
        epoch: u64,
    ) -> Result<Self, KernelBootstrapMaterializationError> {
        let count = pages
            .checked_add(PAGES_PER_EXTENT - 1)
            .ok_or(KernelBootstrapMaterializationError::ResourceProfileExceeded)?
            / PAGES_PER_EXTENT;
        if pages == 0 || count == 0 || count > N {
            return Err(KernelBootstrapMaterializationError::ResourceProfileExceeded);
        }
        let mut leases: [Option<BootFrameLease>; N] = core::array::from_fn(|_| None);
        for index in 0..count {
            let ordinal = u16::try_from(index)
                .map_err(|_| KernelBootstrapMaterializationError::ResourceProfileExceeded)?;
            let Some(lease) = crate::frames::claim_boot_extent(1, purpose, epoch, ordinal) else {
                release_unwritten_leases(&mut leases);
                return Err(KernelBootstrapMaterializationError::BackingExhausted);
            };
            leases[index] = Some(lease);
        }

        let mut extents: [Option<KernelOwnedExtent>; N] = core::array::from_fn(|_| None);
        for index in 0..count {
            let lease = leases[index]
                .take()
                .expect("claim loop populated every requested extent");
            let base = match map_kernel_extent(&lease, purpose) {
                Ok(base) => base,
                Err(_) => {
                    let _ = crate::frames::release_boot_extent(&lease);
                    release_unwritten_leases(&mut leases);
                    release_unwritten_extents(&mut extents);
                    return Err(KernelBootstrapMaterializationError::BackingAuthorityMismatch);
                }
            };
            extents[index] = Some(KernelOwnedExtent { lease, base });
        }
        Ok(Self {
            purpose,
            extents,
            count,
        })
    }

    fn page_ptr(&self, page: usize) -> Result<NonNull<u8>, KernelBootstrapMaterializationError> {
        let extent_index = page / PAGES_PER_EXTENT;
        let page_in_extent = page % PAGES_PER_EXTENT;
        let extent = self
            .extents
            .get(extent_index)
            .and_then(Option::as_ref)
            .ok_or(KernelBootstrapMaterializationError::BackingAuthorityMismatch)?;
        let byte_offset = page_in_extent
            .checked_mul(KERNEL_PAGE_BYTES as usize)
            .ok_or(KernelBootstrapMaterializationError::AddressOverflow)?;
        // SAFETY: the page index is bounded by the exact 2MiB lease above.
        Ok(unsafe { NonNull::new_unchecked(extent.base.as_ptr().add(byte_offset)) })
    }

    fn scrub_all(&mut self) {
        for extent in self.extents[..self.count].iter_mut().flatten() {
            // SAFETY: each base is the exact exclusive CPU mapping for one live 2MiB lease.
            unsafe { core::ptr::write_bytes(extent.base.as_ptr(), 0, FRAME_BYTES) };
        }
        mapping_release_fence();
    }

    fn update_identity_digest(&self, hasher: &mut blake3::Hasher) {
        hasher.update(&(self.purpose as u8).to_le_bytes());
        hasher.update(&(self.count as u32).to_le_bytes());
        for extent in self.extents[..self.count].iter().flatten() {
            hasher.update(&extent.lease.epoch().to_le_bytes());
            hasher.update(&extent.lease.ordinal().to_le_bytes());
            hasher.update(&(extent.lease.extent().start as u64).to_le_bytes());
            hasher.update(&(extent.lease.extent().end as u64).to_le_bytes());
        }
    }

    fn all_owned(&self, epoch: u64) -> bool {
        self.extents[..self.count].iter().flatten().all(|extent| {
            extent.lease.epoch() == epoch
                && extent.lease.purpose() == self.purpose
                && crate::frames::owns_boot_extent(&extent.lease)
        })
    }

    fn release_all(&mut self) {
        for extent in &mut self.extents[..self.count] {
            if let Some(extent) = extent.take() {
                if !crate::frames::release_boot_extent(&extent.lease) {
                    let _ = crate::frames::quarantine_boot_extent(&extent.lease);
                }
            }
        }
    }

    fn quarantine_all(&mut self) {
        for extent in &mut self.extents[..self.count] {
            if let Some(extent) = extent.take() {
                let _ = crate::frames::quarantine_boot_extent(&extent.lease);
            }
        }
    }
}

fn release_unwritten_leases<const N: usize>(leases: &mut [Option<BootFrameLease>; N]) {
    for lease in leases.iter_mut().filter_map(Option::take) {
        let _ = crate::frames::release_boot_extent(&lease);
    }
}

fn release_unwritten_extents<const N: usize>(extents: &mut [Option<KernelOwnedExtent>; N]) {
    for extent in extents.iter_mut().filter_map(Option::take) {
        let _ = crate::frames::release_boot_extent(&extent.lease);
    }
}

struct KernelBootstrapBacking {
    resident: KernelExtentSet<MAX_RESIDENT_EXTENTS>,
    stack: KernelExtentSet<MAX_STACK_EXTENTS>,
    vs_tables: KernelExtentSet<MAX_VS_TABLE_EXTENTS>,
    gstage: KernelExtentSet<MAX_GSTAGE_EXTENTS>,
    disposition: KernelBackingDisposition,
    allocation_epoch: u64,
}

impl KernelBootstrapBacking {
    fn claim(
        prepared: &PreparedKernelBootstrap<'_>,
        control: &BootHandoffPageReservation,
    ) -> Result<Self, KernelBootstrapMaterializationError> {
        let epoch = control
            .kernel_allocation_epoch(prepared.profile.workspace)
            .map_err(|_| KernelBootstrapMaterializationError::BackingAuthorityMismatch)?;
        let resident = KernelExtentSet::claim(
            prepared.resident_pages,
            BootFrameLeasePurpose::KernelResident,
            epoch,
        )?;
        let stack = match KernelExtentSet::claim(
            prepared.stack_pages,
            BootFrameLeasePurpose::KernelStack,
            epoch,
        ) {
            Ok(value) => value,
            Err(error) => {
                let mut resident = resident;
                resident.release_all();
                return Err(error);
            }
        };
        let vs_tables = match KernelExtentSet::claim(
            prepared.vs_table_pages,
            BootFrameLeasePurpose::KernelVsPageTables,
            epoch,
        ) {
            Ok(value) => value,
            Err(error) => {
                let mut resident = resident;
                let mut stack = stack;
                resident.release_all();
                stack.release_all();
                return Err(error);
            }
        };
        let gstage = match KernelExtentSet::claim(
            prepared.gstage.total_pages,
            BootFrameLeasePurpose::KernelGStageTables,
            epoch,
        ) {
            Ok(value) => value,
            Err(error) => {
                let mut resident = resident;
                let mut stack = stack;
                let mut vs_tables = vs_tables;
                resident.release_all();
                stack.release_all();
                vs_tables.release_all();
                return Err(error);
            }
        };
        Ok(Self {
            resident,
            stack,
            vs_tables,
            gstage,
            disposition: KernelBackingDisposition::Prepublication,
            allocation_epoch: epoch,
        })
    }

    fn page_ptr(
        &self,
        class: KernelBackingClass,
        page: usize,
    ) -> Result<NonNull<u8>, KernelBootstrapMaterializationError> {
        match class {
            KernelBackingClass::Resident => self.resident.page_ptr(page),
            KernelBackingClass::Stack => self.stack.page_ptr(page),
            KernelBackingClass::VsPageTables => self.vs_tables.page_ptr(page),
        }
    }

    fn gstage_page_ptr(
        &self,
        page: usize,
    ) -> Result<NonNull<u8>, KernelBootstrapMaterializationError> {
        self.gstage.page_ptr(page)
    }

    fn scrub_all(&mut self) {
        self.resident.scrub_all();
        self.stack.scrub_all();
        self.vs_tables.scrub_all();
        self.gstage.scrub_all();
    }

    fn update_identity_digest(&self, hasher: &mut blake3::Hasher) {
        self.resident.update_identity_digest(hasher);
        self.stack.update_identity_digest(hasher);
        self.vs_tables.update_identity_digest(hasher);
        self.gstage.update_identity_digest(hasher);
    }

    fn all_owned(&self) -> bool {
        self.resident.all_owned(self.allocation_epoch)
            && self.stack.all_owned(self.allocation_epoch)
            && self.vs_tables.all_owned(self.allocation_epoch)
            && self.gstage.all_owned(self.allocation_epoch)
    }

    fn mark_published(&mut self) {
        self.disposition = KernelBackingDisposition::Published;
    }
}

impl Drop for KernelBootstrapBacking {
    fn drop(&mut self) {
        match self.disposition {
            KernelBackingDisposition::Prepublication => {
                self.scrub_all();
                self.resident.release_all();
                self.stack.release_all();
                self.vs_tables.release_all();
                self.gstage.release_all();
            }
            KernelBackingDisposition::Published => {
                self.resident.quarantine_all();
                self.stack.quarantine_all();
                self.vs_tables.quarantine_all();
                self.gstage.quarantine_all();
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct KernelMappingFact {
    kind: KernelBootstrapMappingKind,
    permissions: u16,
    placement_group: u32,
    final_address: u64,
    memory_bytes: u64,
    alignment: u64,
    source_offset: u64,
    source_bytes: u64,
    guard_low_bytes: u64,
    guard_high_bytes: u64,
    backing_class: KernelBackingClass,
    first_backing_page: u32,
    page_count: u32,
    source_image_content_digest: [u8; 32],
}

/// Fully copied kernel workspace which is still unpublished and therefore safely reclaimable.
/// The private branch and any SYSTEM Device branch must be moved into the composite handoff
/// owner before finalization. NORMAL has no Device target.
#[must_use = "an unpublished kernel workspace must be finalized or reclaimed"]
pub(crate) struct PreparedKernelExecution {
    presentation: BootSourcePresentation,
    header: KernelBootstrapPlanHeader,
    kernel_plan_object_index: u32,
    kernel_plan_object_digest: [u8; 32],
    kernel_image_object_index: u32,
    kernel_image_object_digest: [u8; 32],
    kernel_binding_digest: [u8; 32],
    profile: KernelBootstrapMachineProfile,
    group_bases: [u64; KERNEL_BOOTSTRAP_PLACEMENT_GROUPS as usize],
    mappings: [Option<KernelMappingFact>; KERNEL_BOOTSTRAP_MAX_MAPPINGS as usize],
    mapping_count: usize,
    backing: KernelBootstrapBacking,
    gstage_root: NonNull<usize>,
    device_tables: Option<(NonNull<usize>, NonNull<usize>)>,
    private_mid: NonNull<usize>,
    private_l0: NonNull<usize>,
    gstage_table_pages: usize,
    entry: u64,
    stack_pointer: u64,
    stack_padding: u16,
    device_tables_moved: bool,
    private_tables_moved: bool,
}

/// Unique bridge between unpublished kernel backing and the live private aperture. Its custom
/// destruction order always revokes the aperture before reclaiming the G-stage extent.
#[must_use = "a prepared kernel handoff must be published or reclaimed in aperture-first order"]
pub(crate) struct PreparedKernelHandoff {
    aperture: Option<BootPrivateApertureMap>,
    device_tables: Option<DeviceGStageTableTarget>,
    kernel: Option<PreparedKernelExecution>,
}

pub(crate) fn prepare_kernel_handoff(
    mut kernel: PreparedKernelExecution,
    source: BootSourceApertureBacking,
    control: BootHandoffControlBacking,
    resident: BootResidentArenaReservation,
    source_owner: &mut BootSourceLeaseAuthority,
) -> Result<PreparedKernelHandoff, KernelBootstrapMaterializationError> {
    if source_owner
        .aperture_backing_for(kernel.profile.workspace)
        .ok()
        != Some(source)
        || kernel.backing.allocation_epoch != control.reservation_epoch()
    {
        return Err(KernelBootstrapMaterializationError::SourceIdentityMismatch);
    }
    let loan = source_owner
        .preflight_aperture_publication(
            kernel.presentation,
            kernel.profile.workspace,
            kernel.gstage_root.as_ptr() as usize,
        )
        .map_err(|_| KernelBootstrapMaterializationError::SourceIdentityMismatch)?;
    let device_tables = kernel.take_device_gstage_tables()?;
    let private_tables = kernel.take_private_gstage_tables()?;
    let prepared =
        prepare_aperture(private_tables, source, control, resident).map_err(map_aperture_error)?;
    let aperture = commit_aperture(prepared);
    source_owner.commit_aperture_publication(loan);
    Ok(PreparedKernelHandoff {
        aperture: Some(aperture),
        device_tables,
        kernel: Some(kernel),
    })
}

impl PreparedKernelHandoff {
    pub(crate) fn aperture(&self) -> &BootPrivateApertureMap {
        self.aperture
            .as_ref()
            .expect("prepared handoff retains its private aperture")
    }

    fn device_tables(&self) -> Option<&DeviceGStageTableTarget> {
        self.device_tables.as_ref()
    }

    pub(crate) fn finalize(
        self,
        source: &BootSourceLeaseAuthority,
        inventory_digest: [u8; 32],
        resource_operation_floor: u64,
        inventory_transition_sequence: u64,
    ) -> Result<
        (
            BootPrivateApertureMap,
            Option<DeviceGStageTableTarget>,
            KernelBootstrapExecutionRecord,
        ),
        KernelBootstrapMaterializationError,
    > {
        let receipt = self
            .kernel
            .as_ref()
            .expect("prepared handoff retains its kernel backing")
            .preflight_finalize(
                self.aperture(),
                self.device_tables(),
                source,
                inventory_digest,
                resource_operation_floor,
                inventory_transition_sequence,
            )?;
        Ok(self.commit(receipt))
    }

    fn commit(
        mut self,
        receipt: KernelBootstrapReceipt,
    ) -> (
        BootPrivateApertureMap,
        Option<DeviceGStageTableTarget>,
        KernelBootstrapExecutionRecord,
    ) {
        let aperture = self
            .aperture
            .take()
            .expect("preflight retained the aperture");
        let device_tables = self.device_tables.take();
        let kernel = self
            .kernel
            .take()
            .expect("preflight retained the kernel")
            .commit_finalize(receipt);
        (aperture, device_tables, kernel)
    }
}

impl Drop for PreparedKernelHandoff {
    fn drop(&mut self) {
        // Revocation must happen while the exact G-stage backing is still live. Kernel backing
        // then scrubs and returns through its ordinary prepublication drop path.
        drop(self.aperture.take());
        drop(self.device_tables.take());
        drop(self.kernel.take());
    }
}

pub(crate) fn materialize_kernel_bootstrap(
    prepared: PreparedKernelBootstrap<'_>,
    control: &BootHandoffPageReservation,
) -> Result<PreparedKernelExecution, KernelBootstrapMaterializationError> {
    let mut backing = KernelBootstrapBacking::claim(&prepared, control)?;
    backing.scrub_all();

    let mut facts = [None; KERNEL_BOOTSTRAP_MAX_MAPPINGS as usize];
    for index in 0..prepared.mapping_count {
        let mapping =
            prepared.mappings[index].ok_or(KernelBootstrapMaterializationError::KernelPlan(
                KernelBootstrapPlanError::InvalidMapping,
            ))?;
        materialize_mapping(&backing, prepared.image_bytes, mapping)?;
        let source_image_content_digest =
            source_image_content_digest(&backing, index as u32, mapping)?;
        facts[index] = Some(KernelMappingFact {
            kind: mapping.mapping.kind,
            permissions: mapping.mapping.permissions.bits(),
            placement_group: mapping.mapping.placement_group,
            final_address: mapping.final_address,
            memory_bytes: mapping.mapping.memory_bytes,
            alignment: mapping.mapping.alignment,
            source_offset: mapping.mapping.source_offset,
            source_bytes: mapping.mapping.source_bytes,
            guard_low_bytes: mapping.mapping.guard_low_bytes,
            guard_high_bytes: mapping.mapping.guard_high_bytes,
            backing_class: mapping.backing_class,
            first_backing_page: mapping.first_backing_page,
            page_count: mapping.page_count,
            source_image_content_digest,
        });
    }

    let (gstage_root, device_tables, private_mid, private_l0) =
        build_gstage_tables(&backing, &prepared)?;
    verify_gstage_tables(
        &backing,
        &prepared,
        gstage_root,
        device_tables,
        private_mid,
        private_l0,
    )?;
    Ok(PreparedKernelExecution {
        presentation: prepared.presentation,
        header: prepared.header,
        kernel_plan_object_index: prepared.kernel_plan_object_index,
        kernel_plan_object_digest: prepared.kernel_plan_object_digest,
        kernel_image_object_index: prepared.kernel_image_object_index,
        kernel_image_object_digest: prepared.kernel_image_object_digest,
        kernel_binding_digest: prepared.kernel_binding_digest,
        profile: prepared.profile,
        group_bases: prepared.group_bases,
        mappings: facts,
        mapping_count: prepared.mapping_count,
        backing,
        gstage_root,
        device_tables,
        private_mid,
        private_l0,
        gstage_table_pages: prepared.gstage.total_pages,
        entry: prepared.entry,
        stack_pointer: prepared.stack_pointer,
        stack_padding: prepared.stack_padding,
        device_tables_moved: false,
        private_tables_moved: false,
    })
}

fn materialize_mapping(
    backing: &KernelBootstrapBacking,
    image: &[u8],
    prepared: PreparedKernelMapping,
) -> Result<(), KernelBootstrapMaterializationError> {
    let source = if prepared.mapping.source_bytes == 0 {
        None
    } else {
        let start = usize::try_from(prepared.mapping.source_offset)
            .map_err(|_| KernelBootstrapMaterializationError::AddressOverflow)?;
        let bytes = usize::try_from(prepared.mapping.source_bytes)
            .map_err(|_| KernelBootstrapMaterializationError::AddressOverflow)?;
        let end = start
            .checked_add(bytes)
            .ok_or(KernelBootstrapMaterializationError::AddressOverflow)?;
        Some(
            image
                .get(start..end)
                .ok_or(KernelBootstrapMaterializationError::KernelPlan(
                    KernelBootstrapPlanError::InvalidSourcePacking,
                ))?,
        )
    };
    for page in 0..prepared.page_count as usize {
        let backing_page = prepared.first_backing_page as usize + page;
        let destination = backing.page_ptr(prepared.backing_class, backing_page)?;
        let page_offset = page
            .checked_mul(KERNEL_PAGE_BYTES as usize)
            .ok_or(KernelBootstrapMaterializationError::AddressOverflow)?;
        if let Some(source) = source {
            let source_page = source
                .get(page_offset..page_offset + KERNEL_PAGE_BYTES as usize)
                .ok_or(KernelBootstrapMaterializationError::KernelPlan(
                    KernelBootstrapPlanError::InvalidSourcePacking,
                ))?;
            // SAFETY: source and the exact unpublished destination page are disjoint and 4KiB.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    source_page.as_ptr(),
                    destination.as_ptr(),
                    KERNEL_PAGE_BYTES as usize,
                );
            }
            mapping_release_fence();
            // SAFETY: the destination remains exclusively owned by this materialization.
            let actual = unsafe {
                core::slice::from_raw_parts(destination.as_ptr(), KERNEL_PAGE_BYTES as usize)
            };
            if actual != source_page {
                return Err(KernelBootstrapMaterializationError::BackingAuthorityMismatch);
            }
        } else {
            // SAFETY: the whole extent was scrubbed immediately before mapping materialization.
            let actual = unsafe {
                core::slice::from_raw_parts(destination.as_ptr(), KERNEL_PAGE_BYTES as usize)
            };
            if actual.iter().any(|byte| *byte != 0) {
                return Err(KernelBootstrapMaterializationError::BackingAuthorityMismatch);
            }
        }
    }
    Ok(())
}

fn source_image_content_digest(
    backing: &KernelBootstrapBacking,
    index: u32,
    prepared: PreparedKernelMapping,
) -> Result<[u8; 32], KernelBootstrapMaterializationError> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(MAPPING_CONTENT_DOMAIN);
    hasher.update(&index.to_le_bytes());
    hasher.update(&(prepared.mapping.kind as u16).to_le_bytes());
    hasher.update(&prepared.mapping.permissions.bits().to_le_bytes());
    hasher.update(&prepared.final_address.to_le_bytes());
    hasher.update(&prepared.mapping.memory_bytes.to_le_bytes());
    for page in 0..prepared.page_count as usize {
        let pointer = backing.page_ptr(
            prepared.backing_class,
            prepared.first_backing_page as usize + page,
        )?;
        // SAFETY: the exact materialized page remains owned and mapped for this readback.
        let bytes =
            unsafe { core::slice::from_raw_parts(pointer.as_ptr(), KERNEL_PAGE_BYTES as usize) };
        hasher.update(bytes);
    }
    Ok(*hasher.finalize().as_bytes())
}

fn build_gstage_tables(
    backing: &KernelBootstrapBacking,
    prepared: &PreparedKernelBootstrap<'_>,
) -> Result<
    (
        NonNull<usize>,
        Option<(NonNull<usize>, NonNull<usize>)>,
        NonNull<usize>,
        NonNull<usize>,
    ),
    KernelBootstrapMaterializationError,
> {
    let root = backing.gstage_page_ptr(0)?.cast::<usize>();
    if root.as_ptr() as usize % ROOT_BYTES != 0 {
        return Err(KernelBootstrapMaterializationError::BackingAuthorityMismatch);
    }
    for page in 0..prepared.gstage.total_pages {
        if !physical_page_valid(backing.gstage_page_ptr(page)?.as_ptr() as usize) {
            return Err(KernelBootstrapMaterializationError::BackingAuthorityMismatch);
        }
    }
    let branch_page = GSTAGE_ROOT_PAGES
        .checked_add(prepared.gstage.l1_count)
        .and_then(|page| page.checked_add(prepared.gstage.l0_count))
        .ok_or(KernelBootstrapMaterializationError::PageTableCapacityExceeded)?;
    let device_tables = if prepared.profile.device_aperture.is_some() {
        Some((
            backing.gstage_page_ptr(branch_page)?.cast::<usize>(),
            backing.gstage_page_ptr(branch_page + 1)?.cast::<usize>(),
        ))
    } else {
        None
    };
    let private_page = branch_page
        .checked_add(if device_tables.is_some() {
            DEVICE_APERTURE_TABLE_PAGES
        } else {
            0
        })
        .ok_or(KernelBootstrapMaterializationError::PageTableCapacityExceeded)?;
    let private_mid = backing.gstage_page_ptr(private_page)?.cast::<usize>();
    let private_l0_page = private_page
        .checked_add(PRIVATE_APERTURE_L1_PAGES)
        .ok_or(KernelBootstrapMaterializationError::PageTableCapacityExceeded)?;
    let private_l0 = backing.gstage_page_ptr(private_l0_page)?.cast::<usize>();
    for page in 0..PRIVATE_L0_TABLE_COUNT {
        let expected = (private_l0.as_ptr() as usize)
            .checked_add(page * TABLE_BYTES)
            .ok_or(KernelBootstrapMaterializationError::AddressOverflow)?;
        if backing.gstage_page_ptr(private_l0_page + page)?.as_ptr() as usize != expected {
            return Err(KernelBootstrapMaterializationError::BackingAuthorityMismatch);
        }
    }

    for mapping in prepared.mappings[..prepared.mapping_count].iter().flatten() {
        for page in 0..mapping.page_count as usize {
            let address = mapping
                .final_address
                .checked_add((page as u64) * KERNEL_PAGE_BYTES)
                .ok_or(KernelBootstrapMaterializationError::AddressOverflow)?;
            let host_page = backing.page_ptr(
                mapping.backing_class,
                mapping.first_backing_page as usize + page,
            )?;
            if !physical_page_valid(host_page.as_ptr() as usize) {
                return Err(KernelBootstrapMaterializationError::BackingAuthorityMismatch);
            }
            let root_index = ((address >> 30) & (ROOT_ENTRIES as u64 - 1)) as u16;
            let middle_index = ((address >> 21) & (TABLE_ENTRIES as u64 - 1)) as u16;
            let leaf_index = ((address >> 12) & (TABLE_ENTRIES as u64 - 1)) as usize;
            let l0_index = find_l0_index(&prepared.gstage, root_index, middle_index)?;
            let l0_page = GSTAGE_ROOT_PAGES
                .checked_add(prepared.gstage.l1_count)
                .and_then(|base| base.checked_add(l0_index))
                .ok_or(KernelBootstrapMaterializationError::PageTableCapacityExceeded)?;
            let l0 = backing.gstage_page_ptr(l0_page)?.cast::<usize>();
            // SAFETY: every plan mapping is disjoint and the G-stage extent is unpublished.
            unsafe {
                let slot = l0.as_ptr().add(leaf_index);
                if slot.read() != 0 {
                    return Err(KernelBootstrapMaterializationError::PageTableConflict);
                }
                slot.write(leaf_pte(
                    host_page.as_ptr() as usize,
                    mapping_leaf_flags(mapping.mapping),
                ));
            }
        }
    }
    mapping_release_fence();

    for l0_index in 0..prepared.gstage.l0_count {
        let l0_plan = prepared.gstage.l0[l0_index]
            .ok_or(KernelBootstrapMaterializationError::PageTableCapacityExceeded)?;
        let l1_index = find_l1_index(&prepared.gstage, l0_plan.root_index)?;
        let l1 = backing
            .gstage_page_ptr(GSTAGE_ROOT_PAGES + l1_index)?
            .cast::<usize>();
        let l0 = backing
            .gstage_page_ptr(GSTAGE_ROOT_PAGES + prepared.gstage.l1_count + l0_index)?
            .cast::<usize>();
        // SAFETY: duplicate middle keys were rejected while deriving the table plan.
        unsafe {
            let slot = l1.as_ptr().add(l0_plan.middle_index as usize);
            if slot.read() != 0 {
                return Err(KernelBootstrapMaterializationError::PageTableConflict);
            }
            slot.write(table_pte(l0.as_ptr() as usize));
        }
    }
    mapping_release_fence();

    for l1_index in 0..prepared.gstage.l1_count {
        let l1_plan = prepared.gstage.l1[l1_index]
            .ok_or(KernelBootstrapMaterializationError::PageTableCapacityExceeded)?;
        let l1 = backing
            .gstage_page_ptr(GSTAGE_ROOT_PAGES + l1_index)?
            .cast::<usize>();
        // SAFETY: root publication is last and each root key is unique.
        unsafe {
            let slot = root.as_ptr().add(l1_plan.root_index as usize);
            if slot.read() != 0 {
                return Err(KernelBootstrapMaterializationError::PageTableConflict);
            }
            slot.write(table_pte(l1.as_ptr() as usize));
        }
    }
    mapping_release_fence();
    Ok((root, device_tables, private_mid, private_l0))
}

fn verify_gstage_tables(
    backing: &KernelBootstrapBacking,
    prepared: &PreparedKernelBootstrap<'_>,
    root: NonNull<usize>,
    device_tables: Option<(NonNull<usize>, NonNull<usize>)>,
    private_mid: NonNull<usize>,
    private_l0: NonNull<usize>,
) -> Result<(), KernelBootstrapMaterializationError> {
    let private_root_index = ((shared::boot_private_handoff::BOOT_PRIVATE_SOURCE_WINDOW_BASE >> 30)
        & (ROOT_ENTRIES as u64 - 1)) as usize;
    // SAFETY: all pointers refer to exclusive, mapped G-stage table pages.
    unsafe {
        match (prepared.profile.device_aperture, device_tables) {
            (Some(profile), Some((l1, l0))) => {
                let index = ((profile.start() >> 30) & (ROOT_ENTRIES as u64 - 1)) as usize;
                if root.as_ptr().add(index).read() != 0 {
                    return Err(KernelBootstrapMaterializationError::PageTableConflict);
                }
                for index in 0..TABLE_ENTRIES {
                    if l1.as_ptr().add(index).read() != 0 || l0.as_ptr().add(index).read() != 0 {
                        return Err(KernelBootstrapMaterializationError::PageTableConflict);
                    }
                }
            }
            (None, None) => {}
            _ => return Err(KernelBootstrapMaterializationError::BackingAuthorityMismatch),
        }
        if root.as_ptr().add(private_root_index).read() != 0 {
            return Err(KernelBootstrapMaterializationError::PageTableConflict);
        }
        for index in 0..TABLE_ENTRIES {
            if private_mid.as_ptr().add(index).read() != 0 {
                return Err(KernelBootstrapMaterializationError::PageTableConflict);
            }
        }
        for index in 0..PRIVATE_L0_TABLE_COUNT * TABLE_ENTRIES {
            if private_l0.as_ptr().add(index).read() != 0 {
                return Err(KernelBootstrapMaterializationError::PageTableConflict);
            }
        }
    }
    for mapping in prepared.mappings[..prepared.mapping_count].iter().flatten() {
        for page in 0..mapping.page_count as usize {
            let address = mapping
                .final_address
                .checked_add((page as u64) * KERNEL_PAGE_BYTES)
                .ok_or(KernelBootstrapMaterializationError::AddressOverflow)?;
            let host_page = backing.page_ptr(
                mapping.backing_class,
                mapping.first_backing_page as usize + page,
            )?;
            let root_index = ((address >> 30) & (ROOT_ENTRIES as u64 - 1)) as u16;
            let middle_index = ((address >> 21) & (TABLE_ENTRIES as u64 - 1)) as u16;
            let leaf_index = ((address >> 12) & (TABLE_ENTRIES as u64 - 1)) as usize;
            let l1_index = find_l1_index(&prepared.gstage, root_index)?;
            let l0_index = find_l0_index(&prepared.gstage, root_index, middle_index)?;
            let l1 = backing
                .gstage_page_ptr(GSTAGE_ROOT_PAGES + l1_index)?
                .cast::<usize>();
            let l0 = backing
                .gstage_page_ptr(GSTAGE_ROOT_PAGES + prepared.gstage.l1_count + l0_index)?
                .cast::<usize>();
            // SAFETY: the plan indexes select exact entries in exclusive table pages.
            unsafe {
                if root.as_ptr().add(root_index as usize).read() != table_pte(l1.as_ptr() as usize)
                    || l1.as_ptr().add(middle_index as usize).read()
                        != table_pte(l0.as_ptr() as usize)
                    || l0.as_ptr().add(leaf_index).read()
                        != leaf_pte(
                            host_page.as_ptr() as usize,
                            mapping_leaf_flags(mapping.mapping),
                        )
                {
                    return Err(KernelBootstrapMaterializationError::PageTableConflict);
                }
            }
        }
    }
    Ok(())
}

fn gstage_table_digest(
    backing: &KernelBootstrapBacking,
    pages: usize,
) -> Result<[u8; 32], KernelBootstrapMaterializationError> {
    let bytes = pages
        .checked_mul(TABLE_BYTES)
        .ok_or(KernelBootstrapMaterializationError::AddressOverflow)?;
    let base = backing.gstage_page_ptr(0)?;
    // SAFETY: the M1 ceiling keeps all used G-stage pages inside one exact contiguous extent.
    let tables = unsafe { core::slice::from_raw_parts(base.as_ptr(), bytes) };
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ScriptOS HiveBaseKernelGStage v1\0");
    hasher.update(&(pages as u32).to_le_bytes());
    hasher.update(tables);
    Ok(*hasher.finalize().as_bytes())
}

fn find_l1_index(
    plan: &GStageTablePlan,
    root_index: u16,
) -> Result<usize, KernelBootstrapMaterializationError> {
    plan.l1[..plan.l1_count]
        .iter()
        .position(|entry| entry.is_some_and(|entry| entry.root_index == root_index))
        .ok_or(KernelBootstrapMaterializationError::PageTableCapacityExceeded)
}

fn find_l0_index(
    plan: &GStageTablePlan,
    root_index: u16,
    middle_index: u16,
) -> Result<usize, KernelBootstrapMaterializationError> {
    plan.l0[..plan.l0_count]
        .iter()
        .position(|entry| {
            entry.is_some_and(|entry| {
                entry.root_index == root_index && entry.middle_index == middle_index
            })
        })
        .ok_or(KernelBootstrapMaterializationError::PageTableCapacityExceeded)
}

fn mapping_leaf_flags(mapping: KernelBootstrapMapping) -> usize {
    let mut flags = PTE_V | PTE_U | PTE_A;
    if mapping.permissions.read() {
        flags |= PTE_R;
    }
    if mapping.permissions.write() {
        flags |= PTE_W | PTE_D;
    }
    if mapping.permissions.execute() {
        flags |= PTE_X;
    }
    flags
}

fn leaf_pte(address: usize, flags: usize) -> usize {
    ((address >> 12) << 10) | flags
}

fn table_pte(address: usize) -> usize {
    ((address >> 12) << 10) | PTE_V
}

fn physical_page_valid(address: usize) -> bool {
    address != 0
        && address % KERNEL_PAGE_BYTES as usize == 0
        && address
            .checked_add(KERNEL_PAGE_BYTES as usize)
            .is_some_and(|end| end <= MAX_PHYSICAL_EXCLUSIVE)
}

#[cfg(target_arch = "riscv64")]
fn mapping_release_fence() {
    // SAFETY: orders table/content stores before a later root publication or execution handoff.
    unsafe { core::arch::asm!("fence rw, rw", options(nostack, preserves_flags)) }
}

#[cfg(not(target_arch = "riscv64"))]
fn mapping_release_fence() {
    compiler_fence(Ordering::SeqCst);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KernelBootstrapReceipt {
    boot_attempt: u64,
    physical_slot_generation: u64,
    source_lease_epoch: u64,
    bundle_digest: [u8; 32],
    m1_local_source: Option<M1LocalSourceIdentity>,
    machine_policy_digest: [u8; 32],
    block_resource_digest: [u8; 32],
    inventory_digest: [u8; 32],
    kernel_binding_digest: [u8; 32],
    // Already in the original receipt preimage; retain the exact approved plan observation.
    kernel_revision_digest: [u8; 32],
    receipt_digest: [u8; 32],
    workspace: WorkspaceResourceIdentity,
    hgatp_root: usize,
    gstage_root_generation: u64,
    vmid: u16,
    decision_hart: u64,
    entry_registers: KernelBootstrapEntryRegisters,
    entry: u64,
    stack_pointer: u64,
    source_window_id: u64,
    source_window_bytes: u64,
    control_reservation_epoch: u64,
    resident_reservation_epoch: u64,
    resident_backing_start: usize,
    resident_arena_base: u64,
    resident_arena_bytes: u64,
    resource_operation_floor: u64,
    inventory_transition_sequence: u64,
}

impl KernelBootstrapReceipt {
    pub(crate) const fn m1_local_source(self) -> Option<M1LocalSourceIdentity> {
        self.m1_local_source
    }

    pub(crate) fn matches_bound(&self, bound: crate::platform::InventoryBoundReceipt) -> bool {
        bound.m1_local_source() == self.m1_local_source
            && bound.boot_attempt() == self.boot_attempt
            && bound.physical_slot_generation() == self.physical_slot_generation
            && bound.source_lease_epoch() == self.source_lease_epoch
            && bound.bundle_digest() == self.bundle_digest
            && bound.machine_policy_digest() == self.machine_policy_digest
            && bound.block_resource_digest() == self.block_resource_digest
            && bound.discovered_inventory_digest() == self.inventory_digest
            && bound.resource_operation_floor() == self.resource_operation_floor
            && self.inventory_transition_sequence.checked_add(1)
                == Some(bound.transition_sequence())
    }

    pub(crate) const fn kernel_binding_digest(self) -> [u8; 32] {
        self.kernel_binding_digest
    }

    pub(crate) const fn kernel_revision_digest(self) -> [u8; 32] {
        self.kernel_revision_digest
    }

    pub(crate) const fn control_reservation_epoch(self) -> u64 {
        self.control_reservation_epoch
    }

    /// Projection from the original kernel receipt, InventoryBound and retained machine root
    /// profile. Logical generation never comes from the physical HS slot or source lease epoch.
    pub(crate) fn local_channel_request(
        self,
        bound: crate::platform::InventoryBoundReceipt,
        admission: crate::workspace_memory::WorkspaceMemoryBinding,
    ) -> Option<shared::local_workspace_channel::binding::BindingRequest> {
        use shared::local_workspace_channel::{binding::BindingRequest, KernelInstance};
        let local = self.m1_local_source?;
        if !self.matches_bound(bound)
            || admission.physical_workspace != self.workspace
            || admission.logical_workspace_id != local.workspace_id()
            || admission.machine_policy_epoch != bound.trust_policy_epoch()
            || admission.boot_service_set_policy_digest == [0; 32]
            || local.is_system() != (self.workspace.slot() == 0)
            || self.control_reservation_epoch == 0
        {
            return None;
        }
        let request = BindingRequest { local_startup_checkpoint: None,
            machine_epoch: admission.machine_policy_epoch,
            local: KernelInstance {
                workspace_id: admission.logical_workspace_id,
                workspace_generation: admission.logical_workspace_generation,
                kernel_generation: bound.boot_generation(),
                kernel_revision: self.kernel_revision_digest,
            },
            inventory_binding: bound.binding_digest(),
            local_exports: shared::local_workspace_channel::binding::NO_ADVERTISEMENTS,
        };
        request.validate().ok()?;
        Some(request)
    }

    pub(crate) const fn receipt_digest(self) -> [u8; 32] {
        self.receipt_digest
    }

    pub(crate) const fn workspace(self) -> WorkspaceResourceIdentity {
        self.workspace
    }

    pub(crate) const fn hgatp_root(self) -> usize {
        self.hgatp_root
    }

    pub(crate) fn hgatp_value(self) -> usize {
        formal_hgatp_value(self.hgatp_root, self.vmid)
    }

    pub(crate) const fn gstage_root_generation(self) -> u64 {
        self.gstage_root_generation
    }

    pub(crate) const fn vmid(self) -> u16 {
        self.vmid
    }

    pub(crate) const fn decision_hart(self) -> u64 {
        self.decision_hart
    }

    pub(crate) const fn entry(self) -> u64 {
        self.entry
    }

    pub(crate) const fn stack_pointer(self) -> u64 {
        self.stack_pointer
    }

    pub(crate) const fn entry_registers(self) -> KernelBootstrapEntryRegisters {
        self.entry_registers
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KernelExecutionState {
    Published,
    Entered,
}

const FORMAL_TIME_EXTENSION: u64 = 0x5449_4d45;
const FORMAL_RFENCE_EXTENSION: u64 = 0x5246_4e43;
const FORMAL_TIME_FUNCTION: usize = 0;
const FORMAL_VS_ECALL: usize = 10;
const FORMAL_STIP: usize = (1usize << (usize::BITS - 1)) | 5;
const FORMAL_SEIP: usize = (1usize << (usize::BITS - 1)) | 9;
const HVIP_VSTIP: usize = 1 << 6;
const HVIP_VSSIP: usize = 1 << 2;
const HVIP_VSEIP: usize = 1 << 10;
const FORMAL_HVIP_BITS: usize = HVIP_VSTIP | HVIP_VSEIP | HVIP_VSSIP;

pub(crate) const fn restore_formal_pending(saved: usize, current: usize) -> usize {
    (current & !FORMAL_HVIP_BITS) | (saved & FORMAL_HVIP_BITS)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FormalTimerPlanError {
    InvalidProvenance,
    InvalidRequest,
    AddressOverflow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FormalTimerPlan {
    Time {
        deadline: usize,
        continuation: usize,
    },
    Stip,
}

fn exact_formal_trap_provenance(
    frame: &BootKernelTrapFrame,
    sepc: usize,
    current_hart: usize,
    current_hgatp: usize,
) -> Result<WorkspaceResourceIdentity, FormalTimerPlanError> {
    let workspace = WorkspaceResourceIdentity::from_packed(frame.workspace_packed)
        .ok_or(FormalTimerPlanError::InvalidProvenance)?;
    if frame.hgatp_root == 0
        || frame.hgatp_value == 0
        || sepc != frame.sepc
        || current_hart != frame.decision_hart
        || current_hgatp != frame.hgatp_value
    {
        return Err(FormalTimerPlanError::InvalidProvenance);
    }
    Ok(workspace)
}

fn prepare_formal_timer_plan(
    frame: &BootKernelTrapFrame,
    scause: usize,
    sepc: usize,
    current_hart: usize,
    current_hgatp: usize,
) -> Result<FormalTimerPlan, FormalTimerPlanError> {
    exact_formal_trap_provenance(frame, sepc, current_hart, current_hgatp)?;
    match scause {
        FORMAL_VS_ECALL
            if frame.regs[17] as u64 == FORMAL_TIME_EXTENSION
                && frame.regs[16] == FORMAL_TIME_FUNCTION =>
        {
            let continuation = sepc
                .checked_add(4)
                .ok_or(FormalTimerPlanError::AddressOverflow)?;
            Ok(FormalTimerPlan::Time {
                deadline: frame.regs[10],
                continuation,
            })
        }
        FORMAL_STIP => Ok(FormalTimerPlan::Stip),
        FORMAL_VS_ECALL => Err(FormalTimerPlanError::InvalidRequest),
        _ => Err(FormalTimerPlanError::InvalidRequest),
    }
}

const fn clear_vstip(pending: usize) -> usize {
    pending & !HVIP_VSTIP
}

const fn set_vstip(pending: usize) -> usize {
    pending | HVIP_VSTIP
}

const fn clear_vseip(pending: usize) -> usize {
    pending & !HVIP_VSEIP
}

const fn set_vseip(pending: usize) -> usize {
    pending | HVIP_VSEIP
}

fn commit_formal_timer_frame(frame: &mut BootKernelTrapFrame, plan: FormalTimerPlan) {
    if let FormalTimerPlan::Time { continuation, .. } = plan {
        frame.regs[10] = 0;
        frame.regs[11] = 0;
        frame.sepc = continuation;
    }
}

fn commit_formal_rfence_frame(
    frame: &mut BootKernelTrapFrame,
    result: Result<usize, usize>,
    continuation: usize,
) {
    frame.regs[10] = result.err().unwrap_or(0);
    // The acknowledged host-hart mask is private transport evidence, not an SBI value.
    frame.regs[11] = 0;
    frame.sepc = continuation;
}

fn commit_formal_transport_reply<const N: usize>(
    frame: &mut BootKernelTrapFrame,
    words: [u64; N],
    continuation: usize,
    pending: usize,
) {
    for (index, word) in words.into_iter().enumerate() {
        frame.regs[10 + index] = word as usize;
    }
    frame.sepc = continuation;
    // Device ACK may clear VSEIP in the live CSR. Preserve that original owner effect
    // when the assembly return restores this local's pending state.
    frame.saved_hvip = pending;
}

/// Dedicated stopped-state frame for the formal boot kernel. It is embedded in the execution
/// record and is neither a schedulable `GuestContext` nor visible through G-stage mappings.
#[repr(C, align(64))]
pub(crate) struct BootKernelTrapFrame {
    regs: [usize; 32],
    sepc: usize,
    vsstatus: usize,
    vsatp: usize,
    vstvec: usize,
    vsie: usize,
    vsscratch: usize,
    vsepc: usize,
    workspace_packed: u64,
    hgatp_root: usize,
    hgatp_value: usize,
    decision_hart: usize,
    host: [usize; 17],
    /// Hardware HS sstatus.SPP captured before restoring the host continuation; never guest VS SPP.
    guest_spp: usize,
    /// Logical TIME deadline owned by this execution record, not the physical comparator.
    timer_deadline: usize,
    /// This local's pending virtual interrupts; saved by the actual stopped trap entry.
    saved_hvip: usize,
    /// Guest trap metadata, distinct from the HS trap's scause/stval.
    vscause: usize,
    vstval: usize,
    /// These supervisor CSRs have no VS replicas; swap guest values with the HS continuation.
    scounteren: usize,
    senvcfg: usize,
    host_scounteren: usize,
    host_senvcfg: usize,
}

/// Copyable host continuation captured before the stopped frame's containing owner is borrowed.
#[derive(Clone, Copy)]
pub(crate) struct FormalHostContinuation {
    host: [usize; 17],
    scounteren: usize,
    senvcfg: usize,
}

impl BootKernelTrapFrame {
    fn host_continuation(&self) -> FormalHostContinuation {
        FormalHostContinuation {
            host: self.host,
            scounteren: self.host_scounteren,
            senvcfg: self.host_senvcfg,
        }
    }

    const fn empty() -> Self {
        Self {
            regs: [0; 32],
            sepc: 0,
            vsstatus: 0,
            vsatp: 0,
            vstvec: 0,
            vsie: 0,
            vsscratch: 0,
            vsepc: 0,
            workspace_packed: 0,
            hgatp_root: 0,
            hgatp_value: 0,
            decision_hart: 0,
            host: [0; 17],
            guest_spp: 0,
            timer_deadline: usize::MAX,
            saved_hvip: 0,
            vscause: 0,
            vstval: 0,
            scounteren: 0,
            senvcfg: 0,
            host_scounteren: 0,
            host_senvcfg: 0,
        }
    }

    fn initialize(&mut self, receipt: KernelBootstrapReceipt) {
        *self = Self::empty();
        self.vsstatus = KERNEL_BOOTSTRAP_ENTRY_VSSTATUS as usize;
        self.guest_spp = 0x100; // The first entry is VS; later traps capture the interrupted mode.
        self.regs[2] = receipt.stack_pointer as usize;
        let entry_words = receipt.entry_registers.words();
        for (index, word) in entry_words.into_iter().enumerate() {
            self.regs[10 + index] = word as usize;
        }
        self.sepc = receipt.entry as usize;
        self.workspace_packed = receipt.workspace.packed();
        self.hgatp_root = receipt.hgatp_root;
        self.hgatp_value = receipt.hgatp_value();
        self.decision_hart = receipt.decision_hart as usize;
    }

    fn commit_time(&mut self, plan: FormalTimerPlan) {
        if let FormalTimerPlan::Time { deadline, .. } = plan {
            self.timer_deadline = deadline;
            self.saved_hvip = clear_vstip(self.saved_hvip);
            commit_formal_timer_frame(self, plan);
        }
    }

    fn expire_timer(&mut self, now: usize) {
        if self.timer_deadline != usize::MAX && self.timer_deadline <= now {
            self.timer_deadline = usize::MAX;
            self.saved_hvip = set_vstip(self.saved_hvip);
        }
    }
}

const _: () = {
    assert!(core::mem::offset_of!(BootKernelTrapFrame, regs) == 0x000);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, sepc) == 0x100);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, vsstatus) == 0x108);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, vsatp) == 0x110);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, vstvec) == 0x118);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, vsie) == 0x120);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, vsscratch) == 0x128);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, vsepc) == 0x130);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, workspace_packed) == 0x138);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, hgatp_root) == 0x140);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, hgatp_value) == 0x148);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, decision_hart) == 0x150);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, host) == 0x158);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, guest_spp) == 0x1e0);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, timer_deadline) == 0x1e8);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, saved_hvip) == 0x1f0);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, vscause) == 0x1f8);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, vstval) == 0x200);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, scounteren) == 0x208);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, senvcfg) == 0x210);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, host_scounteren) == 0x218);
    assert!(core::mem::offset_of!(BootKernelTrapFrame, host_senvcfg) == 0x220);
    assert!(core::mem::size_of::<BootKernelTrapFrame>() == 576);
};

/// Sole live owner of the materialized SoS kernel workspace. Dropping it cannot release backing:
/// published extents are quarantined because stale execution or translation references may exist.
pub(crate) struct KernelBootstrapExecutionRecord {
    receipt: KernelBootstrapReceipt,
    backing: KernelBootstrapBacking,
    state: KernelExecutionState,
    trap_frame: BootKernelTrapFrame,
}

impl PreparedKernelExecution {
    pub(crate) const fn workspace(&self) -> WorkspaceResourceIdentity {
        self.profile.workspace
    }
    fn take_device_gstage_tables(
        &mut self,
    ) -> Result<Option<DeviceGStageTableTarget>, KernelBootstrapMaterializationError> {
        if self.device_tables_moved {
            return Err(KernelBootstrapMaterializationError::ExecutionRecordConflict);
        }
        let target = match (self.profile.device_aperture, self.device_tables) {
            (Some(profile), Some((l1, l0))) => {
                // SAFETY: the unpublished transaction owns the exact tables and its verifier
                // proved this SYSTEM-only branch empty and disjoint from every kernel mapping.
                Some(
                    unsafe {
                        DeviceGStageTableTarget::from_owned_empty_tables(
                            self.profile.workspace,
                            profile,
                            self.gstage_root,
                            l1,
                            l0,
                        )
                    }
                    .map_err(|_| KernelBootstrapMaterializationError::ExecutionRecordConflict)?,
                )
            }
            (None, None) => None,
            _ => return Err(KernelBootstrapMaterializationError::ExecutionRecordConflict),
        };
        self.device_tables_moved = true;
        Ok(target)
    }

    fn take_private_gstage_tables(
        &mut self,
    ) -> Result<BootWorkspaceGStageTables, KernelBootstrapMaterializationError> {
        if self.private_tables_moved {
            return Err(KernelBootstrapMaterializationError::ExecutionRecordConflict);
        }
        // SAFETY: this unpublished transaction owns the whole G-stage extent. The returned table
        // target moves only publication authority; backing ownership remains in the transaction.
        let tables = unsafe {
            BootWorkspaceGStageTables::from_owned_tables(
                self.profile.workspace,
                self.gstage_root,
                self.private_mid,
                self.private_l0,
            )
        }
        .map_err(map_aperture_error)?;
        self.private_tables_moved = true;
        Ok(tables)
    }

    #[allow(clippy::too_many_arguments)]
    fn preflight_finalize(
        &self,
        aperture: &BootPrivateApertureMap,
        device_tables: Option<&DeviceGStageTableTarget>,
        source: &BootSourceLeaseAuthority,
        inventory_digest: [u8; 32],
        resource_operation_floor: u64,
        inventory_transition_sequence: u64,
    ) -> Result<KernelBootstrapReceipt, KernelBootstrapMaterializationError> {
        let current = source
            .presentation_for(self.profile.workspace)
            .ok_or(KernelBootstrapMaterializationError::SourceIdentityMismatch)?;
        let resident = aperture.resident_backing().map_err(map_aperture_error)?;
        let device_matches = match (
            self.profile.device_aperture,
            self.device_tables,
            device_tables,
        ) {
            (Some(profile), Some((l1, l0)), Some(target)) => {
                target.workspace() == self.profile.workspace
                    && target.profile() == profile
                    && target.hgatp_root() == self.gstage_root.as_ptr() as usize
                    && target.l1_hpa() == l1.as_ptr() as usize
                    && target.l0_hpa() == l0.as_ptr() as usize
                    && target.topology_is_exact()
            }
            (None, None, None) => true,
            _ => false,
        };
        if !self.private_tables_moved
            || !self.device_tables_moved
            || current != self.presentation
            || aperture.m1_local_identity() != current.lease().m1_local_source()
            || digest_is_zero(&inventory_digest)
            || resource_operation_floor == 0
            || inventory_transition_sequence == 0
            || self.backing.allocation_epoch != aperture.control_reservation_epoch()
            || !self.backing.all_owned()
            || aperture.workspace() != self.profile.workspace
            || aperture.hgatp_root() != self.gstage_root.as_ptr() as usize
            || !device_matches
            || aperture.visible_source_bytes() != self.presentation.lease().bundle_bytes()
            || !aperture
                .matches_trap_provenance(self.profile.workspace, self.gstage_root.as_ptr() as usize)
        {
            return Err(KernelBootstrapMaterializationError::ExecutionRecordConflict);
        }
        let gstage_table_digest = gstage_table_digest(&self.backing, self.gstage_table_pages)?;
        let entry_registers = KernelBootstrapEntryRegisters::new(
            self.profile.decision_vhart,
            self.group_bases[0],
            self.group_bases[1],
            self.group_bases[2],
            self.header.bootstrap_abi_revision as u64,
            KERNEL_BOOTSTRAP_ENTRY_FEATURES_V1,
            0,
            0,
        )
        .ok_or(KernelBootstrapMaterializationError::ExecutionRecordConflict)?;
        let receipt_digest = self.receipt_digest(
            aperture,
            device_tables,
            gstage_table_digest,
            inventory_digest,
            resource_operation_floor,
            inventory_transition_sequence,
            entry_registers,
        );
        let lease = self.presentation.lease();
        Ok(KernelBootstrapReceipt {
            boot_attempt: lease.boot_attempt(),
            physical_slot_generation: lease.physical_slot_generation(),
            source_lease_epoch: lease.source_lease_epoch(),
            bundle_digest: lease.bundle_digest(),
            m1_local_source: lease.m1_local_source(),
            machine_policy_digest: self.presentation.machine_policy_digest(),
            block_resource_digest: self.presentation.block_resource_digest(),
            inventory_digest,
            kernel_binding_digest: self.kernel_binding_digest,
            kernel_revision_digest: self.header.kernel_revision_digest,
            receipt_digest,
            workspace: self.profile.workspace,
            hgatp_root: self.gstage_root.as_ptr() as usize,
            gstage_root_generation: lease.source_lease_epoch(),
            vmid: self.profile.vmid,
            decision_hart: self.profile.decision_hart,
            entry_registers,
            entry: self.entry,
            stack_pointer: self.stack_pointer,
            source_window_id: aperture.source_window_id(),
            source_window_bytes: aperture.source_window_bytes(),
            control_reservation_epoch: aperture.control_reservation_epoch(),
            resident_reservation_epoch: resident.reservation_epoch(),
            resident_backing_start: resident.host_start(),
            resident_arena_base: BOOT_PRIVATE_RESIDENT_ARENA_BASE,
            resident_arena_bytes: BOOT_PRIVATE_RESIDENT_ARENA_BYTES,
            resource_operation_floor,
            inventory_transition_sequence,
        })
    }

    fn commit_finalize(
        mut self,
        receipt: KernelBootstrapReceipt,
    ) -> KernelBootstrapExecutionRecord {
        assert!(self.private_tables_moved);
        assert!(self.device_tables_moved);
        assert_eq!(receipt.kernel_binding_digest, self.kernel_binding_digest);
        assert_eq!(receipt.hgatp_root, self.gstage_root.as_ptr() as usize);
        self.backing.mark_published();
        KernelBootstrapExecutionRecord {
            receipt,
            backing: self.backing,
            state: KernelExecutionState::Published,
            trap_frame: BootKernelTrapFrame::empty(),
        }
    }

    fn receipt_digest(
        &self,
        aperture: &BootPrivateApertureMap,
        device_tables: Option<&DeviceGStageTableTarget>,
        gstage_table_digest: [u8; 32],
        inventory_digest: [u8; 32],
        resource_operation_floor: u64,
        inventory_transition_sequence: u64,
        entry_registers: KernelBootstrapEntryRegisters,
    ) -> [u8; 32] {
        let lease = self.presentation.lease();
        let mut hasher = blake3::Hasher::new();
        hasher.update(RECEIPT_DOMAIN);
        hasher.update(&lease.boot_attempt().to_le_bytes());
        hasher.update(&lease.physical_slot_generation().to_le_bytes());
        hasher.update(&lease.source_lease_epoch().to_le_bytes());
        hasher.update(&lease.bundle_bytes().to_le_bytes());
        hasher.update(&lease.bundle_digest());
        update_kernel_source_identity(&mut hasher, lease.m1_local_source());
        hasher.update(&self.presentation.machine_policy_digest());
        hasher.update(&self.presentation.block_resource_digest());
        hasher.update(&inventory_digest);
        hasher.update(&resource_operation_floor.to_le_bytes());
        hasher.update(&inventory_transition_sequence.to_le_bytes());
        hasher.update(&self.kernel_plan_object_index.to_le_bytes());
        hasher.update(&self.kernel_plan_object_digest);
        hasher.update(&self.kernel_image_object_index.to_le_bytes());
        hasher.update(&self.kernel_image_object_digest);
        hasher.update(&self.header.kernel_revision_digest);
        hasher.update(&self.header.kernel_abi_revision.to_le_bytes());
        hasher.update(&self.header.bootstrap_abi_revision.to_le_bytes());
        hasher.update(&self.header.loader_policy_revision.to_le_bytes());
        hasher.update(&self.kernel_binding_digest);
        hasher.update(&self.profile.workspace.packed().to_le_bytes());
        hasher.update(&self.profile.decision_hart.to_le_bytes());
        hasher.update(&self.profile.vmid.to_le_bytes());
        hasher.update(&(self.profile.placement_quality as u8).to_le_bytes());
        for word in entry_registers.words() {
            hasher.update(&word.to_le_bytes());
        }
        hasher.update(&self.entry.to_le_bytes());
        hasher.update(&self.stack_pointer.to_le_bytes());
        hasher.update(&self.stack_padding.to_le_bytes());
        hasher.update(&(self.mapping_count as u32).to_le_bytes());
        for (index, fact) in self.mappings[..self.mapping_count].iter().enumerate() {
            let fact = fact.expect("materialization populated every canonical mapping fact");
            hasher.update(&(index as u32).to_le_bytes());
            hasher.update(&(fact.kind as u16).to_le_bytes());
            hasher.update(&fact.permissions.to_le_bytes());
            hasher.update(&fact.placement_group.to_le_bytes());
            hasher.update(&fact.final_address.to_le_bytes());
            hasher.update(&fact.memory_bytes.to_le_bytes());
            hasher.update(&fact.alignment.to_le_bytes());
            hasher.update(&fact.source_offset.to_le_bytes());
            hasher.update(&fact.source_bytes.to_le_bytes());
            hasher.update(&fact.guard_low_bytes.to_le_bytes());
            hasher.update(&fact.guard_high_bytes.to_le_bytes());
            hasher.update(&(fact.backing_class as u8).to_le_bytes());
            hasher.update(&fact.first_backing_page.to_le_bytes());
            hasher.update(&fact.page_count.to_le_bytes());
            hasher.update(&fact.source_image_content_digest);
        }
        self.backing.update_identity_digest(&mut hasher);
        hasher.update(&(self.gstage_root.as_ptr() as u64).to_le_bytes());
        hasher.update(&lease.source_lease_epoch().to_le_bytes());
        hasher.update(&gstage_table_digest);
        if let Some(target) = device_tables {
            hasher.update(&target.profile().start().to_le_bytes());
            hasher.update(&target.profile().end().to_le_bytes());
            hasher.update(&(target.l1_hpa() as u64).to_le_bytes());
            hasher.update(&(target.l0_hpa() as u64).to_le_bytes());
        } else {
            // An absent device branch cannot alias the nonzero profile and owned table HPAs.
            hasher.update(&[0; 32]);
        }
        hasher.update(&aperture.source_window_id().to_le_bytes());
        hasher.update(&aperture.source_window_bytes().to_le_bytes());
        hasher.update(&aperture.control_reservation_epoch().to_le_bytes());
        let resident = aperture
            .resident_backing()
            .expect("finalization preflight retained the exact resident authority");
        hasher.update(&resident.reservation_epoch().to_le_bytes());
        hasher.update(&(resident.host_start() as u64).to_le_bytes());
        hasher.update(&BOOT_PRIVATE_RESIDENT_ARENA_BASE.to_le_bytes());
        hasher.update(&BOOT_PRIVATE_RESIDENT_ARENA_BYTES.to_le_bytes());
        *hasher.finalize().as_bytes()
    }
}

// Complete authority-free identity, in the original kernel receipt preimage. An M1 VM kind is
// always nonzero, so the explicit zero extension cannot alias any canonical local tuple.
fn update_kernel_source_identity(
    hasher: &mut blake3::Hasher,
    identity: Option<M1LocalSourceIdentity>,
) {
    hasher.update(&identity.map_or([0; 120], M1LocalSourceIdentity::canonical_bytes));
}

impl KernelBootstrapExecutionRecord {
    pub(crate) const fn receipt(&self) -> KernelBootstrapReceipt {
        self.receipt
    }

    // Entered retains the move-only backing until this execution record is torn down.
    // The complete lease set is checked at publication/entry and exact release, not each trap.
    pub(crate) fn matches_trap_frame(&self, frame: NonNull<BootKernelTrapFrame>) -> bool {
        self.state == KernelExecutionState::Entered
            && core::ptr::eq(&self.trap_frame, frame.as_ptr())
    }

    pub(crate) fn mark_external_interrupt(
        &mut self,
    ) -> Result<NonNull<BootKernelTrapFrame>, KernelBootstrapMaterializationError> {
        if self.state != KernelExecutionState::Entered {
            return Err(KernelBootstrapMaterializationError::ExecutionRecordConflict);
        }
        self.trap_frame.saved_hvip = set_vseip(self.trap_frame.saved_hvip);
        Ok(NonNull::from(&mut self.trap_frame))
    }

    pub(crate) fn entered_trap_frame(&mut self) -> Option<NonNull<BootKernelTrapFrame>> {
        (self.state == KernelExecutionState::Entered)
            .then(|| NonNull::from(&mut self.trap_frame))
    }

    pub(crate) fn mark_channel_interrupt(
        &mut self,
    ) -> Result<NonNull<BootKernelTrapFrame>, KernelBootstrapMaterializationError> {
        let frame = self.entered_trap_frame()
            .ok_or(KernelBootstrapMaterializationError::ExecutionRecordConflict)?;
        self.trap_frame.saved_hvip |= HVIP_VSSIP;
        Ok(frame)
    }

    pub(crate) fn install_host_continuation(&mut self, continuation: FormalHostContinuation) {
        assert_eq!(self.state, KernelExecutionState::Entered);
        self.trap_frame.host = continuation.host;
        self.trap_frame.host_scounteren = continuation.scounteren;
        self.trap_frame.host_senvcfg = continuation.senvcfg;
    }

    pub(crate) fn commit_time(&mut self, plan: FormalTimerPlan) {
        self.trap_frame.commit_time(plan);
    }

    pub(crate) fn expire_timer(&mut self, now: usize) {
        if self.state == KernelExecutionState::Entered {
            self.trap_frame.expire_timer(now);
        }
    }

    pub(crate) fn timer_deadline(&self) -> usize {
        if self.state == KernelExecutionState::Entered {
            self.trap_frame.timer_deadline
        } else {
            usize::MAX
        }
    }

    pub(crate) fn has_pending_interrupt(&self) -> bool {
        self.trap_frame.saved_hvip & FORMAL_HVIP_BITS != 0
    }

    pub(crate) fn saved_hvip(&self) -> usize {
        self.trap_frame.saved_hvip
    }

    pub(crate) fn commit_formal_entry(
        &mut self,
    ) -> Result<NonNull<BootKernelTrapFrame>, KernelBootstrapMaterializationError> {
        if self.state != KernelExecutionState::Published
            || crate::context::this_hart() as u64 != self.receipt.decision_hart
            || !self.backing.all_owned()
        {
            return Err(KernelBootstrapMaterializationError::ExecutionRecordConflict);
        }
        self.trap_frame.initialize(self.receipt);
        self.state = KernelExecutionState::Entered;
        Ok(NonNull::from(&mut self.trap_frame))
    }

    pub(crate) fn matches_trap_provenance(
        &self,
        workspace: WorkspaceResourceIdentity,
        hgatp_root: usize,
    ) -> bool {
        self.state == KernelExecutionState::Entered
            && workspace == self.receipt.workspace
            && hgatp_root == self.receipt.hgatp_root
            && self.trap_frame.workspace_packed == workspace.packed()
            && self.trap_frame.hgatp_root == hgatp_root
    }

    pub(crate) fn matches_bound(&self, bound: crate::platform::InventoryBoundReceipt) -> bool {
        self.receipt.matches_bound(bound)
    }

    pub(crate) fn validate_materialized_operation(
        &self,
        boot_generation: u64,
        root_set_digest: [u8; 32],
        operation_digest: [u8; 32],
    ) -> Result<(), KernelBootstrapMaterializationError> {
        if self.state != KernelExecutionState::Entered
            || digest_is_zero(&root_set_digest)
            || boot_generation_materialized_digest(
                boot_generation,
                self.receipt.kernel_binding_digest,
                root_set_digest,
            ) != Some(operation_digest)
        {
            return Err(KernelBootstrapMaterializationError::ExecutionRecordConflict);
        }
        Ok(())
    }
}

fn map_aperture_error(error: BootPrivateApertureError) -> KernelBootstrapMaterializationError {
    match error {
        BootPrivateApertureError::InvalidWorkspace
        | BootPrivateApertureError::InvalidTableOwnership
        | BootPrivateApertureError::InvalidBacking
        | BootPrivateApertureError::AddressOverflow => {
            KernelBootstrapMaterializationError::BackingAuthorityMismatch
        }
        BootPrivateApertureError::MappingConflict
        | BootPrivateApertureError::MappingCorrupt
        | BootPrivateApertureError::WrongState => {
            KernelBootstrapMaterializationError::PageTableConflict
        }
    }
}

fn formal_hgatp_value(root: usize, vmid: u16) -> usize {
    const SV39X4_MODE: usize = 8;
    (SV39X4_MODE << 60) | ((vmid as usize) << 44) | (root >> 12)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_control_lower_table_is_counted_in_original_gstage_extent() {
        let device = KernelDeviceApertureProfile::new(0x7000_0000, 0x7020_0000).unwrap();
        let plan = derive_gstage_table_plan(&[], Some(device)).unwrap();
        assert_eq!(PRIVATE_L0_TABLE_COUNT, 33);
        assert_eq!(plan.total_pages, 40);
        assert_eq!(
            plan.total_pages,
            GSTAGE_ROOT_PAGES
                + DEVICE_APERTURE_TABLE_PAGES
                + PRIVATE_APERTURE_L1_PAGES
                + PRIVATE_L0_TABLE_COUNT
        );
        assert_eq!(
            enforce_extent_ceiling(plan.total_pages, MAX_GSTAGE_EXTENTS),
            Ok(())
        );
        assert_eq!(
            GSTAGE_ROOT_PAGES
                + MAX_GSTAGE_L1_TABLES
                + MAX_GSTAGE_L0_TABLES
                + DEVICE_APERTURE_TABLE_PAGES
                + PRIVATE_APERTURE_L1_PAGES
                + PRIVATE_L0_TABLE_COUNT,
            176
        );
    }

    fn frame() -> BootKernelTrapFrame {
        let mut frame = BootKernelTrapFrame::empty();
        frame.sepc = 0x8000;
        frame.workspace_packed = WorkspaceResourceIdentity::new(0, 1).unwrap().packed();
        frame.hgatp_root = 0x4000;
        frame.hgatp_value = 0x8000;
        frame.decision_hart = 1;
        frame
    }

    #[test]
    fn formal_time_plan_rejects_wrong_eid_fid_and_sepc_overflow_without_commit() {
        let mut wrong_eid = frame();
        wrong_eid.regs[17] = 0xBAD;
        wrong_eid.regs[16] = FORMAL_TIME_FUNCTION;
        assert_eq!(
            prepare_formal_timer_plan(&wrong_eid, FORMAL_VS_ECALL, wrong_eid.sepc, 1, 0x8000),
            Err(FormalTimerPlanError::InvalidRequest)
        );

        let mut wrong_fid = frame();
        wrong_fid.regs[17] = FORMAL_TIME_EXTENSION as usize;
        wrong_fid.regs[16] = 1;
        assert_eq!(
            prepare_formal_timer_plan(&wrong_fid, FORMAL_VS_ECALL, wrong_fid.sepc, 1, 0x8000),
            Err(FormalTimerPlanError::InvalidRequest)
        );

        let mut overflow = frame();
        overflow.regs[17] = FORMAL_TIME_EXTENSION as usize;
        overflow.regs[16] = FORMAL_TIME_FUNCTION;
        overflow.sepc = usize::MAX - 1;
        assert_eq!(
            prepare_formal_timer_plan(&overflow, FORMAL_VS_ECALL, overflow.sepc, 1, 0x8000),
            Err(FormalTimerPlanError::AddressOverflow)
        );

        let frame = frame();
        assert_eq!(
            prepare_formal_timer_plan(&frame, FORMAL_STIP, frame.sepc, 2, 0x8000),
            Err(FormalTimerPlanError::InvalidProvenance)
        );
        assert_eq!(
            prepare_formal_timer_plan(&frame, FORMAL_STIP, frame.sepc, 1, 0x9000),
            Err(FormalTimerPlanError::InvalidProvenance)
        );
    }

    #[test]
    fn stopped_formal_frame_rejects_same_root_peer_vmid_and_wrong_hart() {
        let mut frame = frame();
        frame.hgatp_value = formal_hgatp_value(
            frame.hgatp_root,
            shared::boot_kernel::QEMU_VIRT_BOOT_VMIDS[0],
        );
        let peer_hgatp = formal_hgatp_value(
            frame.hgatp_root,
            shared::boot_kernel::QEMU_VIRT_BOOT_VMIDS[1],
        );
        assert_eq!(
            exact_formal_trap_provenance(
                &frame,
                frame.sepc,
                frame.decision_hart,
                frame.hgatp_value
            ),
            WorkspaceResourceIdentity::from_packed(frame.workspace_packed)
                .ok_or(FormalTimerPlanError::InvalidProvenance)
        );
        let before = (
            frame.regs,
            frame.sepc,
            frame.workspace_packed,
            frame.hgatp_root,
            frame.hgatp_value,
        );
        for (hart, hgatp) in [
            (frame.decision_hart, peer_hgatp),
            (frame.decision_hart + 1, frame.hgatp_value),
        ] {
            assert_eq!(
                exact_formal_trap_provenance(&frame, frame.sepc, hart, hgatp),
                Err(FormalTimerPlanError::InvalidProvenance)
            );
            assert_eq!(
                (
                    frame.regs,
                    frame.sepc,
                    frame.workspace_packed,
                    frame.hgatp_root,
                    frame.hgatp_value
                ),
                before
            );
        }
    }

    #[test]
    fn formal_time_plan_has_canonical_reply_and_continuation() {
        let mut frame = frame();
        frame.regs[10] = 1234;
        frame.regs[11] = 5678;
        frame.regs[16] = FORMAL_TIME_FUNCTION;
        frame.regs[17] = FORMAL_TIME_EXTENSION as usize;
        let plan = prepare_formal_timer_plan(&frame, FORMAL_VS_ECALL, frame.sepc, 1, 0x8000);
        assert_eq!(
            plan,
            Ok(FormalTimerPlan::Time {
                deadline: 1234,
                continuation: 0x8004,
            })
        );
        // The actual CSR commit is target-only; this pure half locks its exact frame effects.
        commit_formal_timer_frame(&mut frame, plan.unwrap());
        assert_eq!(frame.regs[10], 0);
        assert_eq!(frame.regs[11], 0);
        assert_eq!(frame.sepc, 0x8004);
    }

    #[test]
    fn formal_rfence_reply_keeps_host_ack_private_and_preserves_other_registers() {
        for result in [Ok(1usize << 3), Err((-3isize) as usize)] {
            let mut frame = frame();
            frame.regs = [0xA5; 32];
            commit_formal_rfence_frame(&mut frame, result, 0x8004);
            assert_eq!(frame.regs[10], result.err().unwrap_or(0));
            assert_eq!(frame.regs[11], 0);
            assert_eq!(frame.sepc, 0x8004);
            for (index, value) in frame.regs.iter().enumerate() {
                if index != 10 && index != 11 {
                    assert_eq!(*value, 0xA5);
                }
            }
        }
    }

    #[test]
    fn formal_stip_plan_preserves_pc_and_rmw_helpers_touch_only_vstip() {
        let mut frame = frame();
        let before_sepc = frame.sepc;
        let before_regs = frame.regs;
        let plan = prepare_formal_timer_plan(&frame, FORMAL_STIP, frame.sepc, 1, 0x8000).unwrap();
        commit_formal_timer_frame(&mut frame, plan);
        assert_eq!(frame.sepc, before_sepc);
        assert_eq!(frame.regs, before_regs);
        assert_eq!(
            prepare_formal_timer_plan(&frame, FORMAL_STIP, frame.sepc, 1, 0x8000),
            Ok(FormalTimerPlan::Stip)
        );
        let pending = 0xA5usize;
        assert_eq!(clear_vstip(pending), pending & !HVIP_VSTIP);
        assert_eq!(set_vstip(pending), pending | HVIP_VSTIP);
        assert_eq!(clear_vstip(pending) & !HVIP_VSTIP, pending & !HVIP_VSTIP);
        assert_eq!(set_vstip(pending) & !HVIP_VSTIP, pending & !HVIP_VSTIP);
        assert_eq!(clear_vstip(pending) & HVIP_VSEIP, pending & HVIP_VSEIP);
        assert_eq!(set_vstip(pending) & HVIP_VSEIP, pending & HVIP_VSEIP);
        assert_eq!(clear_vseip(pending), pending & !HVIP_VSEIP);
        assert_eq!(set_vseip(pending), pending | HVIP_VSEIP);
        assert_eq!(clear_vseip(pending) & HVIP_VSTIP, pending & HVIP_VSTIP);
        assert_eq!(set_vseip(pending) & HVIP_VSTIP, pending & HVIP_VSTIP);
    }

    #[test]
    fn formal_timer_expiry_targets_each_local_deadline_and_preserves_its_reply() {
        let mut system = frame();
        let mut normal = frame();
        system.timer_deadline = 20;
        system.saved_hvip = HVIP_VSEIP;
        normal.timer_deadline = 10;
        normal.saved_hvip = 2;
        let system_regs = system.regs;
        let normal_regs = normal.regs;
        system.expire_timer(10);
        normal.expire_timer(10);
        assert_eq!(system.timer_deadline, 20);
        assert_eq!(system.saved_hvip, HVIP_VSEIP);
        assert_eq!(normal.timer_deadline, usize::MAX);
        assert_eq!(normal.saved_hvip, 2 | HVIP_VSTIP);
        assert_eq!(system.timer_deadline.min(normal.timer_deadline), 20);
        assert_eq!(system.regs, system_regs);
        assert_eq!(normal.regs, normal_regs);
        assert_eq!((system.sepc, normal.sepc), (0x8000, 0x8000));
        system.expire_timer(20);
        assert_eq!(system.saved_hvip, HVIP_VSEIP | HVIP_VSTIP);
        assert_eq!(system.timer_deadline, usize::MAX);
    }

    #[test]
    fn formal_time_rearm_and_disable_clear_only_local_vstip() {
        let mut frame = frame();
        frame.saved_hvip = HVIP_VSTIP | HVIP_VSEIP | 2;
        frame.commit_time(FormalTimerPlan::Time {
            deadline: 7,
            continuation: 0x8004,
        });
        assert_eq!(frame.timer_deadline, 7);
        assert_eq!(frame.saved_hvip, HVIP_VSEIP | 2);
        frame.expire_timer(6);
        assert_eq!(frame.saved_hvip, HVIP_VSEIP | 2);
        frame.expire_timer(7);
        assert_eq!(frame.saved_hvip, HVIP_VSEIP | HVIP_VSTIP | 2);
        frame.commit_time(FormalTimerPlan::Time {
            deadline: usize::MAX,
            continuation: 0x8008,
        });
        frame.expire_timer(usize::MAX);
        assert_eq!(frame.timer_deadline, usize::MAX);
        assert_eq!(frame.saved_hvip, HVIP_VSEIP | 2);
        assert_eq!(frame.sepc, 0x8008);
    }

    #[test]
    fn formal_pending_restore_preserves_unowned_live_bits_not_stale_saved_bits() {
        for saved in [0, HVIP_VSTIP, HVIP_VSEIP, HVIP_VSSIP, FORMAL_HVIP_BITS, usize::MAX] {
            for current in [0, 2, HVIP_VSEIP | 2, usize::MAX] {
                let restored = restore_formal_pending(saved, current);
                assert_eq!(restored & FORMAL_HVIP_BITS, saved & FORMAL_HVIP_BITS);
                assert_eq!(restored & !FORMAL_HVIP_BITS, current & !FORMAL_HVIP_BITS);
            }
        }
    }

    #[test]
    fn formal_transport_reply_keeps_device_ack_clear_and_exact_register_extent() {
        let mut frame = frame();
        frame.regs = [99; 32];
        frame.timer_deadline = 77;
        frame.saved_hvip = HVIP_VSTIP | HVIP_VSEIP;
        commit_formal_transport_reply(&mut frame, [0; 6], 0x8004, HVIP_VSTIP);
        assert_eq!(&frame.regs[10..16], &[0; 6]);
        assert_eq!(&frame.regs[16..], &[99; 16]);
        assert_eq!(frame.saved_hvip, HVIP_VSTIP);
        assert_eq!(frame.timer_deadline, 77);
        commit_formal_transport_reply(&mut frame, [1; 8], 0x8008, 0);
        assert_eq!(&frame.regs[10..18], &[1; 8]);
        assert_eq!(&frame.regs[..10], &[99; 10]);
        assert_eq!(&frame.regs[18..], &[99; 14]);
        assert_eq!(frame.saved_hvip, 0);
        assert_eq!(frame.sepc, 0x8008);
        assert_eq!(frame.timer_deadline, 77);
    }
}

/// Enter the formal kernel from the record-embedded frame. This function has no legacy return
/// path; only the authenticated formal SBI/private extensions and admitted interrupts may return.
/// The old rotation dispatcher is unreachable.
pub(crate) unsafe fn enter_formal_kernel(frame: NonNull<BootKernelTrapFrame>) -> ! {
    _enter_formal_boot_kernel(frame.as_ptr())
}

#[no_mangle]
extern "C" fn boot_kernel_trap_handle(
    frame: *mut BootKernelTrapFrame,
    scause: usize,
    sepc: usize,
    stval: usize,
    htval: usize,
) -> usize {
    let Some(mut frame) = NonNull::new(frame) else {
        crate::console::halt();
    };
    let current_hart = crate::context::this_hart();
    let current_hgatp = crate::csr::read_hgatp();
    // SAFETY: the actual assembly entry supplies the record-embedded stopped frame. End this
    // borrow before a dispatch borrows the containing composite owner; retain only copied facts
    // and the raw assembly pointer. Reply borrows start after that owner dispatch returns.
    let (workspace, root, extension, function, arguments, timer_plan, host_continuation) = {
        let stopped = unsafe { frame.as_ref() };
        let workspace = exact_formal_trap_provenance(stopped, sepc, current_hart, current_hgatp)
            .unwrap_or_else(|_| crate::console::halt());
        let extension = stopped.regs[17] as u64;
        let timer_plan = if scause == FORMAL_STIP
            || (scause == FORMAL_VS_ECALL && extension == FORMAL_TIME_EXTENSION)
        {
            Some(
                prepare_formal_timer_plan(stopped, scause, sepc, current_hart, current_hgatp)
                    .unwrap_or_else(|_| crate::console::halt()),
            )
        } else {
            None
        };
        (
            workspace,
            stopped.hgatp_root,
            extension,
            stopped.regs[16] as u64,
            core::array::from_fn::<_, 6, _>(|index| stopped.regs[10 + index] as u64),
            timer_plan,
            stopped.host_continuation(),
        )
    };

    if let Some(plan) = timer_plan {
        return crate::boot_private_handoff::dispatch_timer(workspace, root, frame, plan)
            .unwrap_or_else(|_| crate::console::halt());
    }

    if scause == FORMAL_SEIP {
        return crate::boot_private_handoff::ingress_external_interrupt(workspace, root, frame)
            .unwrap_or_else(|_| crate::console::halt());
    }

    if scause == FORMAL_VS_ECALL {
        // Check continuation before any private/device/fence effect, not after a successful call.
        let continuation = sepc
            .checked_add(4)
            .unwrap_or_else(|| crate::console::halt());
        if extension == FORMAL_RFENCE_EXTENSION {
            // Validate continuation before the first fence effect. Route/root facts come from
            // the entered execution record, never the guest mask or the legacy identity route.
            let result = crate::boot_private_handoff::dispatch_rfence(
                function as usize,
                arguments.map(|word| word as usize),
                workspace,
                root,
            )
            .unwrap_or_else(|_| crate::console::halt());
            // SAFETY: no owner/frame borrow crosses dispatch; only the exact reply is mutated.
            commit_formal_rfence_frame(unsafe { frame.as_mut() }, result, continuation);
            return frame.as_ptr() as usize;
        }
        let handled = match extension {
            shared::boot_private_handoff::BOOT_PRIVATE_HANDOFF_EXTENSION => {
                crate::boot_private_handoff::dispatch_exchange(
                    function, arguments, workspace, root, frame,
                )
                .and_then(|words| {
                    // SAFETY: owner dispatch ended without releasing this stopped frame.
                    commit_formal_transport_reply(
                        unsafe { frame.as_mut() },
                        words,
                        continuation,
                        crate::csr::read_hvip(),
                    );
                    if function
                        == shared::boot_private_handoff::BootPrivateHandoffFunction::Exchange.raw()
                    {
                        crate::boot_private_handoff::activate_normal_after_exchange(
                            workspace,
                            root,
                            frame,
                            host_continuation,
                        )
                        .map(|resume| resume.unwrap_or(frame))
                    } else {
                        #[cfg(feature = "c4-memory-import")]
                        if words[0] == 0 && matches!(
                            shared::boot_private_handoff::BootPrivateHandoffFunction::from_raw(function),
                            Some(shared::boot_private_handoff::BootPrivateHandoffFunction::LocalWorkspaceChannelSubmit
                                | shared::boot_private_handoff::BootPrivateHandoffFunction::LocalWorkspaceTerminalSubmit)
                        ) {
                            return crate::boot_private_handoff::handoff_channel_peer(workspace, root, frame);
                        }
                        Ok(frame)
                    }
                })
            }
            shared::device_gateway::DEVICE_GATEWAY_EXTENSION => {
                crate::boot_private_handoff::dispatch_device(function, arguments, workspace, root)
                    .map(|words| {
                        // SAFETY: owner dispatch ended without releasing this stopped frame.
                        commit_formal_transport_reply(
                            unsafe { frame.as_mut() },
                            words,
                            continuation,
                            crate::csr::read_hvip(),
                        );
                        frame
                    })
            }
            _ => Err(crate::boot_private_handoff::BootPrivateHandoffOwnerError::InvalidRequest),
        };
        if let Ok(resume) = handled {
            return resume.as_ptr() as usize;
        }
    }
    crate::console::putstr("[hivebase] formal kernel trap rejected: scause=");
    crate::console::puthex(scause);
    crate::console::putstr(", sepc=");
    crate::console::puthex(sepc);
    crate::console::putstr(", stval=");
    crate::console::puthex(stval);
    crate::console::putstr(", htval=");
    crate::console::puthex(htval);
    crate::console::putstr(" — boot attempt failed closed\n");
    crate::console::halt()
}

#[cfg(test)]
#[path = "boot_kernel_identity_tests.rs"]
mod kernel_identity_tests;
