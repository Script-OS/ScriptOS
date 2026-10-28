//! Exact 4KiB G-stage backend for Device MMIO apertures.
//!
//! This backend serves the authenticated formal private Device gateway. The
//! C3 boot owner moves the existing root plus pre-reserved L1/L0 pages and the generation-scoped
//! active/resident shootdown authority into one exact backend. The formal private Device gateway
//! can reach this owner only after record-derived trap provenance and Frozen inventory checks.

#![allow(dead_code)]

use core::ptr::NonNull;
#[cfg(not(target_arch = "riscv64"))]
use core::sync::atomic::{compiler_fence, Ordering};

use shared::boot_kernel::{KernelDeviceApertureProfile, KERNEL_PAGE_BYTES};
use shared::device_gateway::{DeviceApertureId, WorkspaceResourceIdentity, DEVICE_PAGE_BYTES};

#[cfg(target_arch = "riscv64")]
use crate::boot_kernel::KernelBootstrapReceipt;
use crate::device::{DeviceAuthorityError, GStageMmioBackend};
#[cfg(target_arch = "riscv64")]
use crate::mp::PreparedGStageShootdown;

const ROOT_ENTRIES: usize = 2048;
const TABLE_ENTRIES: usize = 512;
const ROOT_BYTES: usize = 16 * 1024;
const TABLE_BYTES: usize = 4096;
const MAX_PHYSICAL_EXCLUSIVE: u64 = 1u64 << 56;
const MAX_PAGES_PER_MAPPING: u32 = 16;
#[cfg(target_arch = "riscv64")]
pub(crate) const BOOT_DEVICE_APERTURE_SLOTS: usize = 32;

const PTE_V: usize = 1 << 0;
const PTE_R: usize = 1 << 1;
const PTE_W: usize = 1 << 2;
const PTE_X: usize = 1 << 3;
const PTE_U: usize = 1 << 4;
const PTE_A: usize = 1 << 6;
const PTE_D: usize = 1 << 7;

/// A fallible reservation followed by an infallible generation-scoped HFENCE.GVMA commit.
///
/// `prepare` must reserve every target-hart mailbox/ack resource without executing a fence.
/// `commit` runs only after the page-table stores are release-visible and may not fail or time out.
/// A real implementation therefore cannot wrap the legacy best-effort RFENCE loop directly.
pub(crate) trait GStageShootdownAuthority {
    type Prepared;

    fn prepare(
        &mut self,
        workspace: WorkspaceResourceIdentity,
        hgatp_root: usize,
        gpa_base: u64,
        page_count: u32,
    ) -> Result<Self::Prepared, DeviceAuthorityError>;

    fn commit(&mut self, prepared: Self::Prepared);

    fn abort(&mut self, prepared: Self::Prepared);
}

#[cfg(target_arch = "riscv64")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingGenerationShootdown {
    operation_sequence: u64,
    target_harts: usize,
    active_harts: usize,
    gpa_base: u64,
    page_count: u32,
}

/// Move-only joint proof that the generation residency set and the one HiveBase transport were
/// frozen before a G-stage PTE effect.
#[cfg(target_arch = "riscv64")]
pub(crate) struct PreparedGenerationGStageShootdown {
    workspace: WorkspaceResourceIdentity,
    root_generation: u64,
    hgatp_root: usize,
    vmid: u16,
    pending: PendingGenerationShootdown,
    transport: PreparedGStageShootdown,
}

/// One-shot proof for the first decision-hart activation of the formal kernel root.
#[cfg(target_arch = "riscv64")]
pub(crate) struct PreparedInitialGStageActivation {
    workspace: WorkspaceResourceIdentity,
    root_generation: u64,
    hgatp_root: usize,
    vmid: u16,
    hart: usize,
}

#[cfg(target_arch = "riscv64")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GStageRootPublicationState {
    Unpublished,
    ActivationPrepared,
    Published,
}

/// Generation-scoped authority for the host harts that may retain translations for one exact
/// workspace G-stage root. It owns the only source of Device shootdown target masks.
#[cfg(target_arch = "riscv64")]
pub(crate) struct GenerationGStageShootdownAuthority {
    workspace: WorkspaceResourceIdentity,
    root_generation: u64,
    hgatp_root: usize,
    vmid: u16,
    schedulable_harts: usize,
    active_harts: usize,
    resident_harts: usize,
    root_state: GStageRootPublicationState,
    next_operation_sequence: u64,
    pending: Option<PendingGenerationShootdown>,
}

#[cfg(target_arch = "riscv64")]
impl GenerationGStageShootdownAuthority {
    fn current_hart_bit() -> Option<usize> {
        let hart = crate::context::this_hart();
        (hart < usize::BITS as usize).then_some(1usize << hart)
    }

    fn from_boot_execution(receipt: KernelBootstrapReceipt) -> Result<Self, DeviceAuthorityError> {
        let decision_hart = usize::try_from(receipt.decision_hart())
            .map_err(|_| DeviceAuthorityError::InvalidSpec)?;
        let schedulable_harts = crate::mp::admit_boot_gstage_route(decision_hart)
            .ok_or(DeviceAuthorityError::InvalidSpec)?;
        if receipt.workspace().generation() == 0
            || receipt.gstage_root_generation() == 0
            || receipt.hgatp_root() == 0
            || receipt.hgatp_root() % ROOT_BYTES != 0
            || receipt.vmid() == 0
            || receipt.vmid() >= 1 << 14
        {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        Ok(Self {
            workspace: receipt.workspace(),
            root_generation: receipt.gstage_root_generation(),
            hgatp_root: receipt.hgatp_root(),
            vmid: receipt.vmid(),
            schedulable_harts,
            active_harts: 0,
            resident_harts: 0,
            root_state: GStageRootPublicationState::Unpublished,
            next_operation_sequence: 0,
            pending: None,
        })
    }

    fn matches_provenance(&self, workspace: WorkspaceResourceIdentity, hgatp_root: usize) -> bool {
        let current = Self::current_hart_bit().unwrap_or(0);
        workspace == self.workspace
            && hgatp_root == self.hgatp_root
            && self.root_generation != 0
            && self.vmid != 0
            && self.schedulable_harts != 0
            && self.root_state == GStageRootPublicationState::Published
            && self.active_harts & current != 0
            && self.active_harts & !self.resident_harts == 0
            && self.resident_harts & !self.schedulable_harts == 0
    }

    fn prepare_initial_activation(
        &mut self,
    ) -> Result<PreparedInitialGStageActivation, DeviceAuthorityError> {
        let hart = crate::context::this_hart();
        if self.root_state != GStageRootPublicationState::Unpublished
            || self.pending.is_some()
            || self.active_harts != 0
            || self.resident_harts != 0
            || hart >= usize::BITS as usize
            || self.schedulable_harts != 1usize << hart
        {
            return Err(DeviceAuthorityError::WrongState);
        }
        self.root_state = GStageRootPublicationState::ActivationPrepared;
        Ok(PreparedInitialGStageActivation {
            workspace: self.workspace,
            root_generation: self.root_generation,
            hgatp_root: self.hgatp_root,
            vmid: self.vmid,
            hart,
        })
    }

    fn commit_initial_activation(&mut self, prepared: PreparedInitialGStageActivation) {
        if self.root_state != GStageRootPublicationState::ActivationPrepared
            || self.pending.is_some()
            || self.active_harts != 0
            || self.resident_harts != 0
            || prepared.workspace != self.workspace
            || prepared.root_generation != self.root_generation
            || prepared.hgatp_root != self.hgatp_root
            || prepared.vmid != self.vmid
            || prepared.hart != crate::context::this_hart()
            || self.schedulable_harts != 1usize << prepared.hart
        {
            crate::console::halt();
        }
        crate::mp::commit_local_gstage_activation(self.vmid);
        self.active_harts = self.schedulable_harts;
        self.resident_harts = self.schedulable_harts;
        self.root_state = GStageRootPublicationState::Published;
    }

    fn abort_initial_activation(&mut self, prepared: PreparedInitialGStageActivation) {
        if self.root_state != GStageRootPublicationState::ActivationPrepared
            || self.pending.is_some()
            || self.active_harts != 0
            || self.resident_harts != 0
            || prepared.workspace != self.workspace
            || prepared.root_generation != self.root_generation
            || prepared.hgatp_root != self.hgatp_root
            || prepared.vmid != self.vmid
            || prepared.hart != crate::context::this_hart()
            || self.schedulable_harts != 1usize << prepared.hart
        {
            crate::console::halt();
        }
        self.root_state = GStageRootPublicationState::Unpublished;
    }

    fn next_operation_sequence(&self) -> Result<u64, DeviceAuthorityError> {
        self.next_operation_sequence
            .checked_add(1)
            .filter(|sequence| *sequence != 0)
            .ok_or(DeviceAuthorityError::GenerationRetired)
    }

    fn prepared_is_exact(&self, prepared: &PreparedGenerationGStageShootdown) -> bool {
        prepared.workspace == self.workspace
            && prepared.root_generation == self.root_generation
            && prepared.hgatp_root == self.hgatp_root
            && prepared.vmid == self.vmid
            && self.pending == Some(prepared.pending)
            && self.next_operation_sequence == prepared.pending.operation_sequence
            && self.active_harts == prepared.pending.active_harts
            && self.resident_harts == prepared.pending.target_harts
            && self.active_harts & !self.resident_harts == 0
            && self.resident_harts & !self.schedulable_harts == 0
    }
}

#[cfg(target_arch = "riscv64")]
impl GStageShootdownAuthority for GenerationGStageShootdownAuthority {
    type Prepared = PreparedGenerationGStageShootdown;

    fn prepare(
        &mut self,
        workspace: WorkspaceResourceIdentity,
        hgatp_root: usize,
        gpa_base: u64,
        page_count: u32,
    ) -> Result<Self::Prepared, DeviceAuthorityError> {
        let current = Self::current_hart_bit().unwrap_or(0);
        if self.root_state != GStageRootPublicationState::Published
            || workspace != self.workspace
            || hgatp_root != self.hgatp_root
            || self.pending.is_some()
            || self.active_harts & current == 0
            || self.active_harts & !self.resident_harts != 0
            || self.resident_harts & !self.schedulable_harts != 0
        {
            return Err(DeviceAuthorityError::WrongState);
        }
        let operation_sequence = self.next_operation_sequence()?;
        let pending = PendingGenerationShootdown {
            operation_sequence,
            target_harts: self.resident_harts,
            active_harts: self.active_harts,
            gpa_base,
            page_count,
        };
        let transport = crate::mp::prepare_gstage_shootdown(
            pending.target_harts,
            self.hgatp_root,
            gpa_base,
            page_count,
            self.vmid,
        )
        .map_err(|_| DeviceAuthorityError::ResourceExhausted)?;
        self.next_operation_sequence = operation_sequence;
        self.pending = Some(pending);
        Ok(PreparedGenerationGStageShootdown {
            workspace: self.workspace,
            root_generation: self.root_generation,
            hgatp_root: self.hgatp_root,
            vmid: self.vmid,
            pending,
            transport,
        })
    }

    fn commit(&mut self, prepared: Self::Prepared) {
        if !self.prepared_is_exact(&prepared) {
            crate::console::halt();
        }
        crate::mp::commit_gstage_shootdown(prepared.transport);
        self.resident_harts = self.active_harts;
        self.pending = None;
    }

    fn abort(&mut self, prepared: Self::Prepared) {
        if !self.prepared_is_exact(&prepared) {
            crate::console::halt();
        }
        crate::mp::abort_gstage_shootdown(prepared.transport);
        self.pending = None;
    }
}

/// Move-only ownership of the root branch, L1 table and one L0 table reserved for Device MMIO.
/// Table backing remains owned by the enclosing kernel-execution record.
pub(crate) struct DeviceGStageTableTarget {
    workspace: WorkspaceResourceIdentity,
    profile: KernelDeviceApertureProfile,
    root: NonNull<usize>,
    l1: NonNull<usize>,
    l0: NonNull<usize>,
    root_index: usize,
    middle_index: usize,
}

impl DeviceGStageTableTarget {
    /// # Safety
    ///
    /// The caller must own three live, mutually disjoint HS-addressable table allocations. The
    /// supplied G-stage root must still be unpublished/stopped, and no other authority may mutate
    /// the selected root/L1/L0 branch for the lifetime of the returned target.
    pub(crate) unsafe fn from_owned_empty_tables(
        workspace: WorkspaceResourceIdentity,
        profile: KernelDeviceApertureProfile,
        root: NonNull<usize>,
        l1: NonNull<usize>,
        l0: NonNull<usize>,
    ) -> Result<Self, DeviceAuthorityError> {
        let root_address = root.as_ptr() as usize;
        let l1_address = l1.as_ptr() as usize;
        let l0_address = l0.as_ptr() as usize;
        if workspace.generation() == 0
            || root_address % ROOT_BYTES != 0
            || l1_address % TABLE_BYTES != 0
            || l0_address % TABLE_BYTES != 0
            || !physical_range_valid(root_address as u64, ROOT_BYTES as u64)
            || !physical_range_valid(l1_address as u64, TABLE_BYTES as u64)
            || !physical_range_valid(l0_address as u64, TABLE_BYTES as u64)
            || ranges_overlap(root_address, ROOT_BYTES, l1_address, TABLE_BYTES)
            || ranges_overlap(root_address, ROOT_BYTES, l0_address, TABLE_BYTES)
            || ranges_overlap(l1_address, TABLE_BYTES, l0_address, TABLE_BYTES)
        {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        let root_index = ((profile.start() >> 30) & (ROOT_ENTRIES as u64 - 1)) as usize;
        let middle_index = ((profile.start() >> 21) & (TABLE_ENTRIES as u64 - 1)) as usize;
        if root.as_ptr().add(root_index).read() != 0
            || (0..TABLE_ENTRIES).any(|index| l1.as_ptr().add(index).read() != 0)
            || (0..TABLE_ENTRIES).any(|index| l0.as_ptr().add(index).read() != 0)
        {
            return Err(DeviceAuthorityError::AlreadyLeased);
        }

        // Child topology is installed while every leaf is invalid and before this root may run.
        // Publishing the root entry last prevents a walker from observing a partial table chain.
        l1.as_ptr().add(middle_index).write(table_pte(l0_address));
        mapping_release_fence();
        root.as_ptr().add(root_index).write(table_pte(l1_address));
        mapping_release_fence();
        Ok(Self {
            workspace,
            profile,
            root,
            l1,
            l0,
            root_index,
            middle_index,
        })
    }

    pub(crate) const fn workspace(&self) -> WorkspaceResourceIdentity {
        self.workspace
    }

    pub(crate) fn hgatp_root(&self) -> usize {
        self.root.as_ptr() as usize
    }

    pub(crate) const fn profile(&self) -> KernelDeviceApertureProfile {
        self.profile
    }

    pub(crate) fn l1_hpa(&self) -> usize {
        self.l1.as_ptr() as usize
    }

    pub(crate) fn l0_hpa(&self) -> usize {
        self.l0.as_ptr() as usize
    }

    pub(crate) fn topology_is_exact(&self) -> bool {
        // SAFETY: the move-only target retains exclusive ownership of these exact table entries.
        unsafe {
            if self.root.as_ptr().add(self.root_index).read()
                != table_pte(self.l1.as_ptr() as usize)
            {
                return false;
            }
            for index in 0..TABLE_ENTRIES {
                let expected = if index == self.middle_index {
                    table_pte(self.l0.as_ptr() as usize)
                } else {
                    0
                };
                if self.l1.as_ptr().add(index).read() != expected {
                    return false;
                }
            }
            true
        }
    }

    fn leaf_table_is_empty(&self) -> bool {
        // SAFETY: the move-only target retains exclusive ownership of the dedicated L0 table.
        unsafe { (0..TABLE_ENTRIES).all(|index| self.l0.as_ptr().add(index).read() == 0) }
    }
}

#[derive(Clone, Copy)]
struct DeviceGStageMapping {
    aperture: DeviceApertureId,
    gpa_base: u64,
    host_page_start: u64,
    page_count: u32,
    writable: bool,
}

impl DeviceGStageMapping {
    fn bytes(self) -> u64 {
        u64::from(self.page_count) * DEVICE_PAGE_BYTES
    }

    fn contains(self, gpa: u64) -> bool {
        self.gpa_base <= gpa && gpa < self.gpa_base + self.bytes()
    }
}

enum DeviceGStageSlot<P> {
    Vacant,
    Prepared {
        mapping: DeviceGStageMapping,
        shootdown: P,
    },
    Live(DeviceGStageMapping),
    UnmapPrepared {
        mapping: DeviceGStageMapping,
        shootdown: P,
    },
}

impl<P> DeviceGStageSlot<P> {
    fn mapping(&self) -> Option<DeviceGStageMapping> {
        match self {
            Self::Prepared { mapping, .. }
            | Self::Live(mapping)
            | Self::UnmapPrepared { mapping, .. } => Some(*mapping),
            Self::Vacant => None,
        }
    }
}

/// Bounded Device aperture ledger coupled to real Sv39x4 4KiB leaf writes.
pub(crate) struct DeviceGStageBackend<S: GStageShootdownAuthority, const APERTURES: usize> {
    target: DeviceGStageTableTarget,
    shootdown: S,
    slots: [DeviceGStageSlot<S::Prepared>; APERTURES],
}

#[cfg(target_arch = "riscv64")]
pub(crate) enum BootWorkspaceGStageOwner {
    System {
        apertures: crate::device::MmioApertureAuthority<BOOT_DEVICE_APERTURE_SLOTS>,
        backend:
            DeviceGStageBackend<GenerationGStageShootdownAuthority, BOOT_DEVICE_APERTURE_SLOTS>,
    },
    Private(GenerationGStageShootdownAuthority),
}

impl<S: GStageShootdownAuthority, const APERTURES: usize> DeviceGStageBackend<S, APERTURES> {
    pub(crate) fn new(
        target: DeviceGStageTableTarget,
        shootdown: S,
    ) -> Result<Self, (DeviceAuthorityError, DeviceGStageTableTarget, S)> {
        if APERTURES == 0
            || APERTURES > u32::MAX as usize
            || !target.topology_is_exact()
            || !target.leaf_table_is_empty()
        {
            return Err((DeviceAuthorityError::InvalidSpec, target, shootdown));
        }
        Ok(Self {
            target,
            shootdown,
            slots: core::array::from_fn(|_| DeviceGStageSlot::Vacant),
        })
    }

    fn validate_mapping(
        &self,
        workspace: WorkspaceResourceIdentity,
        gpa_base: u64,
        host_page_start: u64,
        page_count: u32,
    ) -> Result<(), DeviceAuthorityError> {
        let bytes = u64::from(page_count)
            .checked_mul(DEVICE_PAGE_BYTES)
            .ok_or(DeviceAuthorityError::InvalidSpec)?;
        let gpa_end = gpa_base
            .checked_add(bytes)
            .ok_or(DeviceAuthorityError::InvalidSpec)?;
        if workspace != self.target.workspace
            || page_count == 0
            || page_count > MAX_PAGES_PER_MAPPING
            || gpa_base % DEVICE_PAGE_BYTES != 0
            || host_page_start % DEVICE_PAGE_BYTES != 0
            || gpa_base < self.target.profile.start()
            || gpa_end > self.target.profile.end()
            || !physical_range_valid(host_page_start, bytes)
            || ranges_overlap(
                host_page_start as usize,
                bytes as usize,
                self.target.root.as_ptr() as usize,
                ROOT_BYTES,
            )
            || ranges_overlap(
                host_page_start as usize,
                bytes as usize,
                self.target.l1.as_ptr() as usize,
                TABLE_BYTES,
            )
            || ranges_overlap(
                host_page_start as usize,
                bytes as usize,
                self.target.l0.as_ptr() as usize,
                TABLE_BYTES,
            )
        {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        if self
            .slots
            .iter()
            .filter_map(DeviceGStageSlot::mapping)
            .any(|mapping| ranges_overlap_u64(gpa_base, bytes, mapping.gpa_base, mapping.bytes()))
        {
            return Err(DeviceAuthorityError::AlreadyLeased);
        }
        if !self.target.topology_is_exact()
            || !self.leaf_table_is_exact()
            || !self.leaves_are_zero(gpa_base, page_count)
        {
            return Err(DeviceAuthorityError::AlreadyLeased);
        }
        Ok(())
    }

    fn locate(&self, aperture: DeviceApertureId) -> Result<usize, DeviceAuthorityError> {
        self.slots
            .iter()
            .position(|slot| {
                slot.mapping()
                    .is_some_and(|mapping| mapping.aperture == aperture)
            })
            .ok_or(DeviceAuthorityError::InvalidLease)
    }

    fn leaf_index(&self, gpa: u64) -> usize {
        ((gpa >> 12) & (TABLE_ENTRIES as u64 - 1)) as usize
    }

    fn leaves_are_zero(&self, gpa_base: u64, page_count: u32) -> bool {
        (0..page_count).all(|page| {
            let gpa = gpa_base + u64::from(page) * DEVICE_PAGE_BYTES;
            // SAFETY: the profile fits the exact L0 table retained by the target.
            unsafe { self.target.l0.as_ptr().add(self.leaf_index(gpa)).read() == 0 }
        })
    }

    fn leaves_match(&self, mapping: DeviceGStageMapping) -> bool {
        (0..mapping.page_count).all(|page| {
            let gpa = mapping.gpa_base + u64::from(page) * DEVICE_PAGE_BYTES;
            let host = mapping.host_page_start + u64::from(page) * DEVICE_PAGE_BYTES;
            // SAFETY: mapping validation bounded every index and host address.
            unsafe {
                self.target.l0.as_ptr().add(self.leaf_index(gpa)).read()
                    == leaf_pte(host, mapping.writable)
            }
        })
    }

    fn leaf_table_is_exact(&self) -> bool {
        let branch_base = self.target.profile.start() & !((1u64 << 21) - 1);
        (0..TABLE_ENTRIES).all(|index| {
            let gpa = branch_base + (index as u64) * DEVICE_PAGE_BYTES;
            let expected = self
                .slots
                .iter()
                .find_map(|slot| match slot {
                    DeviceGStageSlot::Live(mapping)
                    | DeviceGStageSlot::UnmapPrepared { mapping, .. }
                        if mapping.contains(gpa) =>
                    {
                        let host = mapping.host_page_start + (gpa - mapping.gpa_base);
                        Some(leaf_pte(host, mapping.writable))
                    }
                    DeviceGStageSlot::Prepared { mapping, .. } if mapping.contains(gpa) => Some(0),
                    _ => None,
                })
                .unwrap_or(0);
            // SAFETY: the index traverses the exact dedicated L0 table.
            unsafe { self.target.l0.as_ptr().add(index).read() == expected }
        })
    }
}

#[cfg(target_arch = "riscv64")]
impl BootWorkspaceGStageOwner {
    pub(crate) fn from_boot_execution(
        target: Option<DeviceGStageTableTarget>,
        receipt: KernelBootstrapReceipt,
    ) -> Result<Self, (DeviceAuthorityError, Option<DeviceGStageTableTarget>)> {
        let system = receipt
            .m1_local_source()
            .map_or(true, |identity| identity.is_system());
        if target.is_some() != system
            || target.as_ref().is_some_and(|target| {
                target.workspace() != receipt.workspace()
                    || target.hgatp_root() != receipt.hgatp_root()
            })
        {
            return Err((DeviceAuthorityError::InvalidSpec, target));
        }
        let shootdown = match GenerationGStageShootdownAuthority::from_boot_execution(receipt) {
            Ok(shootdown) => shootdown,
            Err(error) => return Err((error, target)),
        };
        match target {
            Some(target) => {
                let profile = target.profile();
                let backend = DeviceGStageBackend::new(target, shootdown)
                    .map_err(|(error, target, _)| (error, Some(target)))?;
                Ok(Self::System {
                    apertures: crate::device::MmioApertureAuthority::new(profile),
                    backend,
                })
            }
            None => Ok(Self::Private(shootdown)),
        }
    }

    pub(crate) fn matches_trap_provenance(
        &self,
        workspace: WorkspaceResourceIdentity,
        hgatp_root: usize,
    ) -> bool {
        match self {
            Self::System { backend, .. } => {
                backend.target.workspace() == workspace
                    && backend.target.hgatp_root() == hgatp_root
                    // This move-only HS owner validates its exclusive tables at construction
                    // and each map/unmap. Trap provenance authenticates the published owner;
                    // it does not rescan unrelated leaves on every Guest request.
                    && backend.shootdown.matches_provenance(workspace, hgatp_root)
            }
            Self::Private(shootdown) => shootdown.matches_provenance(workspace, hgatp_root),
        }
    }

    pub(crate) fn device_authorities_mut(
        &mut self,
    ) -> Option<(
        &mut crate::device::MmioApertureAuthority<BOOT_DEVICE_APERTURE_SLOTS>,
        &mut DeviceGStageBackend<GenerationGStageShootdownAuthority, BOOT_DEVICE_APERTURE_SLOTS>,
    )> {
        match self {
            Self::System { apertures, backend } => Some((apertures, backend)),
            Self::Private(_) => None,
        }
    }

    fn shootdown_mut(&mut self) -> &mut GenerationGStageShootdownAuthority {
        match self {
            Self::System { backend, .. } => &mut backend.shootdown,
            Self::Private(shootdown) => shootdown,
        }
    }

    pub(crate) fn prepare_initial_activation(
        &mut self,
    ) -> Result<PreparedInitialGStageActivation, DeviceAuthorityError> {
        self.shootdown_mut().prepare_initial_activation()
    }

    pub(crate) fn commit_initial_activation(&mut self, prepared: PreparedInitialGStageActivation) {
        self.shootdown_mut().commit_initial_activation(prepared);
    }

    pub(crate) fn abort_initial_activation(&mut self, prepared: PreparedInitialGStageActivation) {
        self.shootdown_mut().abort_initial_activation(prepared);
    }
}

impl<S: GStageShootdownAuthority, const APERTURES: usize> GStageMmioBackend
    for DeviceGStageBackend<S, APERTURES>
{
    fn prepare_map(
        &mut self,
        aperture: DeviceApertureId,
        workspace: WorkspaceResourceIdentity,
        gpa_base: u64,
        host_page_start: u64,
        page_count: u32,
        writable: bool,
    ) -> Result<(), DeviceAuthorityError> {
        if self.locate(aperture).is_ok() {
            return Err(DeviceAuthorityError::StaleOperation);
        }
        self.validate_mapping(workspace, gpa_base, host_page_start, page_count)?;
        let slot = self
            .slots
            .iter()
            .position(|slot| matches!(slot, DeviceGStageSlot::Vacant))
            .ok_or(DeviceAuthorityError::ResourceExhausted)?;
        let prepared =
            self.shootdown
                .prepare(workspace, self.target.hgatp_root(), gpa_base, page_count)?;
        self.slots[slot] = DeviceGStageSlot::Prepared {
            mapping: DeviceGStageMapping {
                aperture,
                gpa_base,
                host_page_start,
                page_count,
                writable,
            },
            shootdown: prepared,
        };
        Ok(())
    }

    fn commit_map(&mut self, aperture: DeviceApertureId) {
        let slot = self
            .locate(aperture)
            .expect("aperture authority commits only its exact prepared G-stage record");
        let (mapping, shootdown) =
            match core::mem::replace(&mut self.slots[slot], DeviceGStageSlot::Vacant) {
                DeviceGStageSlot::Prepared { mapping, shootdown } => (mapping, shootdown),
                state => {
                    self.slots[slot] = state;
                    panic!("Device G-stage map commit requires Prepared state")
                }
            };
        assert!(self.target.topology_is_exact());
        assert!(self.leaf_table_is_exact());
        assert!(self.leaves_are_zero(mapping.gpa_base, mapping.page_count));
        for page in 0..mapping.page_count {
            let gpa = mapping.gpa_base + u64::from(page) * DEVICE_PAGE_BYTES;
            let host = mapping.host_page_start + u64::from(page) * DEVICE_PAGE_BYTES;
            // SAFETY: prepare proved the exact leaf range is exclusive and invalid.
            unsafe {
                self.target
                    .l0
                    .as_ptr()
                    .add(self.leaf_index(gpa))
                    .write(leaf_pte(host, mapping.writable));
            }
        }
        mapping_release_fence();
        self.shootdown.commit(shootdown);
        self.slots[slot] = DeviceGStageSlot::Live(mapping);
        assert!(self.leaf_table_is_exact());
    }

    fn abort_map(&mut self, aperture: DeviceApertureId) {
        let slot = self
            .locate(aperture)
            .expect("aperture authority aborts only its exact prepared G-stage record");
        let (mapping, shootdown) =
            match core::mem::replace(&mut self.slots[slot], DeviceGStageSlot::Vacant) {
                DeviceGStageSlot::Prepared { mapping, shootdown } => (mapping, shootdown),
                state => {
                    self.slots[slot] = state;
                    panic!("Device G-stage map abort requires Prepared state")
                }
            };
        assert!(self.leaf_table_is_exact());
        assert!(self.leaves_are_zero(mapping.gpa_base, mapping.page_count));
        self.shootdown.abort(shootdown);
        self.slots[slot] = DeviceGStageSlot::Vacant;
        assert!(self.leaf_table_is_exact());
    }

    fn preflight_unmap(&mut self, aperture: DeviceApertureId) -> Result<(), DeviceAuthorityError> {
        let slot = self.locate(aperture)?;
        match &self.slots[slot] {
            DeviceGStageSlot::UnmapPrepared { mapping, .. }
                if self.target.topology_is_exact()
                    && self.leaf_table_is_exact()
                    && self.leaves_match(*mapping) =>
            {
                Ok(())
            }
            DeviceGStageSlot::UnmapPrepared { .. } => Err(DeviceAuthorityError::WrongState),
            DeviceGStageSlot::Live(mapping) => {
                let mapping = *mapping;
                if !self.target.topology_is_exact()
                    || !self.leaf_table_is_exact()
                    || !self.leaves_match(mapping)
                {
                    return Err(DeviceAuthorityError::WrongState);
                }
                let prepared = self.shootdown.prepare(
                    self.target.workspace,
                    self.target.hgatp_root(),
                    mapping.gpa_base,
                    mapping.page_count,
                )?;
                self.slots[slot] = DeviceGStageSlot::UnmapPrepared {
                    mapping,
                    shootdown: prepared,
                };
                Ok(())
            }
            DeviceGStageSlot::Vacant | DeviceGStageSlot::Prepared { .. } => {
                Err(DeviceAuthorityError::WrongState)
            }
        }
    }

    fn commit_unmap(&mut self, aperture: DeviceApertureId) {
        let slot = self
            .locate(aperture)
            .expect("aperture authority unmaps only its exact prepared G-stage record");
        // The accounting slot still describes live leaves until their stores are cleared.
        // Validate before moving its prepared token out; Vacant would incorrectly expect zeros.
        assert!(self.leaf_table_is_exact());
        let (mapping, shootdown) =
            match core::mem::replace(&mut self.slots[slot], DeviceGStageSlot::Vacant) {
                DeviceGStageSlot::UnmapPrepared { mapping, shootdown } => (mapping, shootdown),
                state => {
                    self.slots[slot] = state;
                    panic!("Device G-stage unmap commit requires prepared shootdown state")
                }
            };
        assert!(self.leaves_match(mapping));
        for page in 0..mapping.page_count {
            let gpa = mapping.gpa_base + u64::from(page) * DEVICE_PAGE_BYTES;
            // SAFETY: preflight proved every exact live leaf and retained the shootdown resource.
            unsafe {
                self.target.l0.as_ptr().add(self.leaf_index(gpa)).write(0);
            }
        }
        mapping_release_fence();
        self.shootdown.commit(shootdown);
        self.slots[slot] = DeviceGStageSlot::Vacant;
        assert!(self.leaf_table_is_exact());
    }
}

fn leaf_pte(host_page: u64, writable: bool) -> usize {
    let mut flags = PTE_V | PTE_R | PTE_U | PTE_A;
    if writable {
        flags |= PTE_W | PTE_D;
    }
    debug_assert_eq!(flags & PTE_X, 0);
    ((host_page as usize >> 12) << 10) | flags
}

fn table_pte(table: usize) -> usize {
    ((table >> 12) << 10) | PTE_V
}

fn physical_range_valid(start: u64, bytes: u64) -> bool {
    bytes != 0
        && start < MAX_PHYSICAL_EXCLUSIVE
        && start
            .checked_add(bytes)
            .is_some_and(|end| end <= MAX_PHYSICAL_EXCLUSIVE)
}

fn ranges_overlap(left: usize, left_bytes: usize, right: usize, right_bytes: usize) -> bool {
    left.checked_add(left_bytes)
        .zip(right.checked_add(right_bytes))
        .is_none_or(|(left_end, right_end)| left < right_end && right < left_end)
}

fn ranges_overlap_u64(left: u64, left_bytes: u64, right: u64, right_bytes: u64) -> bool {
    left.checked_add(left_bytes)
        .zip(right.checked_add(right_bytes))
        .is_none_or(|(left_end, right_end)| left < right_end && right < left_end)
}

#[cfg(target_arch = "riscv64")]
fn mapping_release_fence() {
    // SAFETY: orders child/table stores before root publication and leaf stores before the exact
    // generation-scoped shootdown commit.
    unsafe { core::arch::asm!("fence rw, rw", options(nostack, preserves_flags)) }
}

#[cfg(not(target_arch = "riscv64"))]
fn mapping_release_fence() {
    compiler_fence(Ordering::SeqCst);
}

const _: () = {
    assert!(core::mem::size_of::<usize>() == 8);
    assert!(DEVICE_PAGE_BYTES == KERNEL_PAGE_BYTES);
    assert!(TABLE_BYTES as u64 == DEVICE_PAGE_BYTES);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[repr(C, align(16384))]
    struct Root([usize; ROOT_ENTRIES]);

    #[repr(C, align(4096))]
    struct Table([usize; TABLE_ENTRIES]);

    #[derive(Default)]
    struct TestShootdown {
        next: u64,
        prepared: Option<u64>,
        committed: u32,
        aborted: u32,
        fail_prepare: bool,
    }

    impl GStageShootdownAuthority for TestShootdown {
        type Prepared = u64;

        fn prepare(
            &mut self,
            _workspace: WorkspaceResourceIdentity,
            _hgatp_root: usize,
            _gpa_base: u64,
            _page_count: u32,
        ) -> Result<Self::Prepared, DeviceAuthorityError> {
            if self.fail_prepare || self.prepared.is_some() {
                return Err(DeviceAuthorityError::ResourceExhausted);
            }
            self.next += 1;
            self.prepared = Some(self.next);
            Ok(self.next)
        }

        fn commit(&mut self, prepared: Self::Prepared) {
            assert_eq!(self.prepared.take(), Some(prepared));
            self.committed += 1;
        }

        fn abort(&mut self, prepared: Self::Prepared) {
            assert_eq!(self.prepared.take(), Some(prepared));
            self.aborted += 1;
        }
    }

    fn workspace() -> WorkspaceResourceIdentity {
        WorkspaceResourceIdentity::new(0, 1).unwrap()
    }

    fn profile() -> KernelDeviceApertureProfile {
        KernelDeviceApertureProfile::new(0x2000_0000, 0x2020_0000).unwrap()
    }

    fn backend<'a>(
        root: &'a mut Root,
        l1: &'a mut Table,
        l0: &'a mut Table,
    ) -> DeviceGStageBackend<TestShootdown, 2> {
        // SAFETY: fixtures are aligned, live, disjoint and exclusively borrowed by the backend.
        let target = unsafe {
            DeviceGStageTableTarget::from_owned_empty_tables(
                workspace(),
                profile(),
                NonNull::new(root.0.as_mut_ptr()).unwrap(),
                NonNull::new(l1.0.as_mut_ptr()).unwrap(),
                NonNull::new(l0.0.as_mut_ptr()).unwrap(),
            )
        }
        .unwrap();
        match DeviceGStageBackend::new(target, TestShootdown::default()) {
            Ok(backend) => backend,
            Err(_) => panic!("valid fixture must retain its exact Device G-stage authority"),
        }
    }

    #[test]
    fn leaves_publish_and_revoke_only_with_reserved_shootdown() {
        let mut root = Root([0; ROOT_ENTRIES]);
        let mut l1 = Table([0; TABLE_ENTRIES]);
        let mut l0 = Table([0; TABLE_ENTRIES]);
        let mut backend = backend(&mut root, &mut l1, &mut l0);
        let aperture = DeviceApertureId::new(0, 1).unwrap();
        backend
            .prepare_map(aperture, workspace(), 0x2000_0000, 0x1000_1000, 2, true)
            .unwrap();
        assert_eq!(l0.0[0], 0);
        backend.commit_map(aperture);
        assert_eq!(backend.shootdown.committed, 1);
        assert_eq!(l0.0[0], leaf_pte(0x1000_1000, true));
        assert_eq!(l0.0[1], leaf_pte(0x1000_2000, true));
        assert_eq!(l0.0[0] & PTE_X, 0);

        backend.preflight_unmap(aperture).unwrap();
        assert_ne!(l0.0[0], 0);
        backend.commit_unmap(aperture);
        assert_eq!(backend.shootdown.committed, 2);
        assert_eq!(l0.0[0], 0);
        assert_eq!(l0.0[1], 0);
    }

    #[test]
    fn revoking_one_aperture_keeps_peer_leaves_accounted_and_owned() {
        let mut root = Root([0; ROOT_ENTRIES]);
        let mut l1 = Table([0; TABLE_ENTRIES]);
        let mut l0 = Table([0; TABLE_ENTRIES]);
        let mut backend = backend(&mut root, &mut l1, &mut l0);
        let first = DeviceApertureId::new(0, 1).unwrap();
        let peer = DeviceApertureId::new(1, 1).unwrap();
        backend
            .prepare_map(first, workspace(), 0x2000_0000, 0x1000_1000, 1, true)
            .unwrap();
        backend.commit_map(first);
        backend
            .prepare_map(peer, workspace(), 0x2000_1000, 0x1000_2000, 1, true)
            .unwrap();
        backend.commit_map(peer);
        backend.preflight_unmap(first).unwrap();
        backend.commit_unmap(first);
        assert_eq!(l0.0[0], 0);
        assert_eq!(l0.0[1], leaf_pte(0x1000_2000, true));
        assert!(backend.leaf_table_is_exact());
        assert!(backend.locate(first).is_err());
        assert!(backend.locate(peer).is_ok());
        backend.preflight_unmap(peer).unwrap();
        backend.commit_unmap(peer);
        assert_eq!(l0.0[1], 0);
        assert_eq!(backend.shootdown.committed, 4);
    }

    #[test]
    fn failed_shootdown_reservation_is_effect_free_and_abort_releases_it() {
        let mut root = Root([0; ROOT_ENTRIES]);
        let mut l1 = Table([0; TABLE_ENTRIES]);
        let mut l0 = Table([0; TABLE_ENTRIES]);
        let mut backend = backend(&mut root, &mut l1, &mut l0);
        let aperture = DeviceApertureId::new(0, 1).unwrap();
        backend.shootdown.fail_prepare = true;
        assert_eq!(
            backend.prepare_map(aperture, workspace(), 0x2000_0000, 0x1000_1000, 1, false,),
            Err(DeviceAuthorityError::ResourceExhausted)
        );
        assert_eq!(l0.0[0], 0);

        backend.shootdown.fail_prepare = false;
        backend
            .prepare_map(aperture, workspace(), 0x2000_0000, 0x1000_1000, 1, false)
            .unwrap();
        backend.abort_map(aperture);
        assert_eq!(backend.shootdown.aborted, 1);
        assert_eq!(l0.0[0], 0);
    }

    #[test]
    fn target_rejects_nonempty_topology() {
        let mut root = Root([0; ROOT_ENTRIES]);
        let mut l1 = Table([0; TABLE_ENTRIES]);
        let mut l0 = Table([0; TABLE_ENTRIES]);
        l0.0[0] = 1;
        // SAFETY: pointers are valid; the deliberately nonempty L0 must be rejected.
        assert!(unsafe {
            DeviceGStageTableTarget::from_owned_empty_tables(
                workspace(),
                profile(),
                NonNull::new(root.0.as_mut_ptr()).unwrap(),
                NonNull::new(l1.0.as_mut_ptr()).unwrap(),
                NonNull::new(l0.0.as_mut_ptr()).unwrap(),
            )
        }
        .is_err());
    }

    #[test]
    fn backend_rejects_unaccounted_leaf_corruption_without_overwriting_it() {
        let mut root = Root([0; ROOT_ENTRIES]);
        let mut l1 = Table([0; TABLE_ENTRIES]);
        let mut l0 = Table([0; TABLE_ENTRIES]);
        let mut backend = backend(&mut root, &mut l1, &mut l0);
        let corrupt = leaf_pte(0x1000_1000, false);
        // Deliberately violate the unsafe fixture's exclusivity contract to model memory
        // corruption outside the requested range. The backend must detect, not normalize, it.
        l0.0[TABLE_ENTRIES - 1] = corrupt;
        let aperture = DeviceApertureId::new(0, 1).unwrap();
        assert_eq!(
            backend.prepare_map(aperture, workspace(), 0x2000_0000, 0x1000_2000, 1, false,),
            Err(DeviceAuthorityError::AlreadyLeased)
        );
        assert_eq!(l0.0[TABLE_ENTRIES - 1], corrupt);
        assert_eq!(backend.shootdown.prepared, None);
    }
}
