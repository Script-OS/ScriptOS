//! C3 boot-private G-stage aperture authority.
//!
//! The source and mailbox backing remain owned by `boot_reservation`; this module owns only the
//! exact page-table publication and removal facts for each fixed local boot workspace. It
//! has no legacy `GuestContext` adapter and is not reachable through the ordinary device gateway.

#![allow(dead_code)]

use core::ptr::NonNull;
#[cfg(not(target_arch = "riscv64"))]
use core::sync::atomic::{compiler_fence, Ordering};

use shared::boot_private_handoff::{
    boot_private_handoff_success_receipt_digest, BootPrivateHandoffFunction,
    BootPrivateHandoffPage, BootPrivateHandoffParts, HandoffOperation, HandoffOwner, HandoffStatus,
    BOOT_PRIVATE_CONTROL_BACKING_BYTES, BOOT_PRIVATE_CONTROL_MAPPED_BYTES,
    BOOT_PRIVATE_CONTROL_WINDOW_BASE, BOOT_PRIVATE_CONTROL_WRITABLE_BYTES,
    BOOT_PRIVATE_HANDOFF_PAGE_BYTES, BOOT_PRIVATE_RESIDENT_ARENA_BASE,
    BOOT_PRIVATE_RESIDENT_ARENA_BYTES, BOOT_PRIVATE_RESIDENT_PAGE_BYTES,
    BOOT_PRIVATE_SOURCE_WINDOW_BASE, BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES,
};
#[cfg(target_arch = "riscv64")]
use shared::boot_resident_gateway::{
    BootResidentGatewayPage, ResidentGatewayOwner, ResidentGatewayStatus,
    BOOT_RESIDENT_GATEWAY_PAGE_BYTES,
};
use shared::device_gateway::WorkspaceResourceIdentity;
#[cfg(target_arch = "riscv64")]
use shared::device_gateway::{
    DeviceGatewayFunction, DmaDeviceAddress, DmaDeviceBindingId, DmaDirection, DmaIsolation,
    PinnedDmaKind, DMA_CONTROL_PAGE_BYTES,
};

use crate::boot_kernel::{
    BootKernelTrapFrame, FormalHostContinuation, FormalTimerPlan, KernelBootstrapExecutionRecord,
    PreparedKernelHandoff,
};
use crate::boot_reservation::{
    BootHandoffControlBacking, BootHandoffPageReservation, BootResidentArenaBacking,
    BootResidentArenaReservation, BootSourceApertureBacking,
};
#[cfg(target_arch = "riscv64")]
use crate::boot_resident_gateway::{
    BootResidentDataPlane, BootResidentGatewayBinding, BootResidentGatewayFatal,
    BootResidentGatewaySource, ProductionBootResidentLedgerLease,
};
use crate::boot_store::{BootSourceLeaseAuthority, BootSourcePresentation};
#[cfg(target_arch = "riscv64")]
use crate::device::{
    DeviceAuthorityError, DmaBackingPinAuthority, DmaControlPageBackend, DmaDeviceBindingAuthority,
    DmaDeviceBindingBackend, ResolvedDmaDeviceBacking, ResolvedDmaDeviceLease,
};
#[cfg(target_arch = "riscv64")]
use crate::device_gstage::BootWorkspaceGStageOwner;
use crate::platform::{
    BootGenerationBindingRequest, InventoryBoundReceipt, InventoryFailedReceipt,
    InventoryFrozenReceipt,
};

const ROOT_ENTRIES: usize = 2048;
const MID_ENTRIES: usize = 512;
const ROOT_BYTES: usize = ROOT_ENTRIES * core::mem::size_of::<usize>();
const TABLE_BYTES: usize = MID_ENTRIES * core::mem::size_of::<usize>();
const MEGAPAGE_BYTES: usize = 2 * 1024 * 1024;
const MAX_HPA_EXCLUSIVE: usize = 1usize << 56;
// One decision hart must return to both entered locals even when their virtual timers are
// disabled or already pending. This is the physical scheduling interval, not a guest deadline.
const BOOT_LOCAL_TIME_SLICE_TICKS: usize = 500_000;

const PTE_V: usize = 1 << 0;
const PTE_R: usize = 1 << 1;
const PTE_W: usize = 1 << 2;
const PTE_X: usize = 1 << 3;
const PTE_U: usize = 1 << 4;
const PTE_A: usize = 1 << 6;
const PTE_D: usize = 1 << 7;
const PTE_SOURCE: usize = PTE_V | PTE_R | PTE_U | PTE_A;
const PTE_PRIVATE_RW: usize = PTE_V | PTE_R | PTE_W | PTE_U | PTE_A | PTE_D;
// The ordinary resident pool backs both sealed code and mutable data. Its G-stage leaf is
// intentionally RWX; VS-stage 4KiB mappings remain the W^X authority for guest execution.
const PTE_RESIDENT_RWX: usize = PTE_PRIVATE_RW | PTE_X;

const SOURCE_ROOT_INDEX: usize =
    (BOOT_PRIVATE_SOURCE_WINDOW_BASE as usize >> 30) & (ROOT_ENTRIES - 1);
const SOURCE_MID_INDEX: usize =
    (BOOT_PRIVATE_SOURCE_WINDOW_BASE as usize >> 21) & (MID_ENTRIES - 1);
const CONTROL_ROOT_INDEX: usize =
    (BOOT_PRIVATE_CONTROL_WINDOW_BASE as usize >> 30) & (ROOT_ENTRIES - 1);
const CONTROL_MID_INDEX: usize =
    (BOOT_PRIVATE_CONTROL_WINDOW_BASE as usize >> 21) & (MID_ENTRIES - 1);
const RESIDENT_ROOT_INDEX: usize =
    (BOOT_PRIVATE_RESIDENT_ARENA_BASE as usize >> 30) & (ROOT_ENTRIES - 1);
const RESIDENT_MID_INDEX: usize =
    (BOOT_PRIVATE_RESIDENT_ARENA_BASE as usize >> 21) & (MID_ENTRIES - 1);
const RESIDENT_LEAF_COUNT: usize = BOOT_PRIVATE_RESIDENT_ARENA_BYTES as usize / MEGAPAGE_BYTES;
pub(crate) const SOURCE_L0_TABLE_COUNT: usize =
    BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES as usize / MEGAPAGE_BYTES;
const SOURCE_PAGE_BYTES: usize = 4096;
const SOURCE_PAGE_CEILING: usize = SOURCE_L0_TABLE_COUNT * MID_ENTRIES;
// One additional lower table isolates the fixed control prefix from the rest of its lease.
pub(crate) const PRIVATE_L0_TABLE_COUNT: usize = SOURCE_L0_TABLE_COUNT + 1;
const PRIVATE_L0_ENTRIES: usize = PRIVATE_L0_TABLE_COUNT * MID_ENTRIES;
const PRIVATE_L0_TABLE_BYTES: usize = PRIVATE_L0_TABLE_COUNT * TABLE_BYTES;
const CONTROL_PAGE_COUNT: usize = BOOT_PRIVATE_CONTROL_MAPPED_BYTES as usize / SOURCE_PAGE_BYTES;
const CONTROL_WRITABLE_PAGE_COUNT: usize =
    BOOT_PRIVATE_CONTROL_WRITABLE_BYTES as usize / SOURCE_PAGE_BYTES;
#[cfg(target_arch = "riscv64")]
const BOOT_DMA_BACKING_SLOTS: usize = 16;
#[cfg(target_arch = "riscv64")]
const BOOT_DMA_WORKSPACE_SLOTS: usize = 1;
#[cfg(target_arch = "riscv64")]
const BOOT_DMA_BINDING_SLOTS: usize = 16;

const _: () = {
    assert!(core::mem::size_of::<usize>() == 8);
    assert!(ROOT_BYTES == 16 * 1024);
    assert!(SOURCE_PAGE_BYTES == TABLE_BYTES);
    assert!(
        SOURCE_PAGE_CEILING * SOURCE_PAGE_BYTES
            == BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES as usize
    );
    assert!(TABLE_BYTES == 4096);
    assert!(BOOT_PRIVATE_CONTROL_MAPPED_BYTES as usize % SOURCE_PAGE_BYTES == 0);
    assert!(BOOT_PRIVATE_CONTROL_WRITABLE_BYTES as usize % SOURCE_PAGE_BYTES == 0);
    assert!(CONTROL_WRITABLE_PAGE_COUNT <= CONTROL_PAGE_COUNT);
    assert!(CONTROL_PAGE_COUNT <= MID_ENTRIES);
    assert!(SOURCE_ROOT_INDEX == CONTROL_ROOT_INDEX);
    assert!(SOURCE_ROOT_INDEX == RESIDENT_ROOT_INDEX);
    assert!(SOURCE_MID_INDEX == 0);
    assert!(CONTROL_MID_INDEX == SOURCE_L0_TABLE_COUNT);
    assert!(RESIDENT_MID_INDEX == CONTROL_MID_INDEX + 1);
    assert!(BOOT_PRIVATE_RESIDENT_ARENA_BYTES as usize % MEGAPAGE_BYTES == 0);
    assert!(RESIDENT_LEAF_COUNT != 0);
    assert!(RESIDENT_MID_INDEX + RESIDENT_LEAF_COUNT <= MID_ENTRIES);
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootPrivateApertureError {
    InvalidWorkspace,
    InvalidTableOwnership,
    InvalidBacking,
    AddressOverflow,
    MappingConflict,
    MappingCorrupt,
    WrongState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootPrivateHandoffOwnerError {
    WrongHart,
    InvalidProvenance,
    InvalidBacking,
    InvalidRequest,
    Conflict,
    SourceClosure,
    InventoryTransition,
    ResourceAccounting,
    KernelExecution,
    ResidentGateway,
}

/// Move-only publication ownership of one boot workspace's root, private L1 and contiguous source/control L0 tables.
///
/// The constructor is unsafe because the original prepared kernel execution must prove
/// these tables are live, exclusive, host-physical-addressable in HS-Bare, and absent from every
/// other root. The enclosing `BootWorkspaceGStageOwner` derives the current M1's sole decision-hart
/// residency from the machine inventory, so this aperture's local `hfence.gvma` is complete while
/// that exact route remains immutable. Any future multi-hart route must move source closure onto
/// the same prepared remote authority before admission. No wire value or ordinary gateway request
/// can construct this target.
pub(crate) struct BootWorkspaceGStageTables {
    workspace: WorkspaceResourceIdentity,
    root: NonNull<usize>,
    private_mid: NonNull<usize>,
    private_l0: NonNull<usize>,
}

impl BootWorkspaceGStageTables {
    pub(crate) unsafe fn from_owned_tables(
        workspace: WorkspaceResourceIdentity,
        root: NonNull<usize>,
        private_mid: NonNull<usize>,
        private_l0: NonNull<usize>,
    ) -> Result<Self, BootPrivateApertureError> {
        let root_addr = root.as_ptr() as usize;
        let mid_addr = private_mid.as_ptr() as usize;
        let private_l0_addr = private_l0.as_ptr() as usize;
        if workspace.generation() == 0 {
            return Err(BootPrivateApertureError::InvalidWorkspace);
        }
        if root_addr % ROOT_BYTES != 0
            || mid_addr % TABLE_BYTES != 0
            || !physical_range_valid(root_addr, ROOT_BYTES)
            || !physical_range_valid(mid_addr, TABLE_BYTES)
            || private_l0_addr % TABLE_BYTES != 0
            || !physical_range_valid(private_l0_addr, PRIVATE_L0_TABLE_BYTES)
            || ranges_overlap(root_addr, ROOT_BYTES, mid_addr, TABLE_BYTES)?
            || ranges_overlap(
                root_addr,
                ROOT_BYTES,
                private_l0_addr,
                PRIVATE_L0_TABLE_BYTES,
            )?
            || ranges_overlap(
                mid_addr,
                TABLE_BYTES,
                private_l0_addr,
                PRIVATE_L0_TABLE_BYTES,
            )?
        {
            return Err(BootPrivateApertureError::InvalidTableOwnership);
        }
        Ok(Self {
            workspace,
            root,
            private_mid,
            private_l0,
        })
    }

    pub(crate) const fn workspace(&self) -> WorkspaceResourceIdentity {
        self.workspace
    }

    pub(crate) fn hgatp_root(&self) -> usize {
        self.root.as_ptr() as usize
    }
}

#[must_use = "a prepared private aperture must be committed by the decision hart"]
pub(crate) struct PreparedBootPrivateAperture {
    tables: BootWorkspaceGStageTables,
    source: BootSourceApertureBacking,
    control: BootHandoffControlBacking,
    resident: BootResidentArenaReservation,
    source_leaf_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ApertureState {
    SourceLive,
    SourceClosed,
}

/// Live mapping authority retained by the boot-private handoff owner. The source mapping can move
/// only once to `SourceClosed`; the independent control and resident mappings remain live for the
/// final response and the rest of the formal kernel incarnation.
pub(crate) struct BootPrivateApertureMap {
    tables: BootWorkspaceGStageTables,
    source: BootSourceApertureBacking,
    control: BootHandoffControlBacking,
    resident: BootResidentArenaReservation,
    source_leaf_count: usize,
    state: ApertureState,
}

#[must_use = "source closure preflight must be followed by the infallible local commit"]
pub(crate) struct PreparedBootPrivateSourceClose {
    source: BootSourceApertureBacking,
    workspace: WorkspaceResourceIdentity,
    hgatp_root: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// Exact local mapping removal/fence fact. It grants no parent release and is not the M1
/// success/rollback terminal: the original loan, inventory and kernel receipts must join it.
pub(crate) struct BootPrivateSourceApertureClosed {
    source: BootSourceApertureBacking,
    workspace: WorkspaceResourceIdentity,
    hgatp_root: usize,
}

impl BootPrivateSourceApertureClosed {
    pub(crate) const fn source_window_id(self) -> u64 {
        self.source.source_window_id()
    }

    pub(crate) const fn source_window_bytes(self) -> u64 {
        self.source.window_bytes() as u64
    }

    pub(crate) const fn m1_local_identity(
        self,
    ) -> Option<shared::boot_bundle::M1LocalSourceIdentity> {
        self.source.m1_local_identity()
    }

    pub(crate) const fn workspace(self) -> WorkspaceResourceIdentity {
        self.workspace
    }

    pub(crate) const fn hgatp_root(self) -> usize {
        self.hgatp_root
    }
}

pub(crate) fn prepare_aperture(
    tables: BootWorkspaceGStageTables,
    source: BootSourceApertureBacking,
    control: BootHandoffControlBacking,
    resident: BootResidentArenaReservation,
) -> Result<PreparedBootPrivateAperture, BootPrivateApertureError> {
    let resident_backing = resident
        .mapping_backing()
        .map_err(|_| BootPrivateApertureError::InvalidBacking)?;
    validate_backings(source, control, resident_backing)?;
    validate_table_backing_separation(&tables, source, control, resident_backing)?;
    validate_tables_empty(&tables)?;
    let source_leaf_count = source.window_bytes() / SOURCE_PAGE_BYTES;
    Ok(PreparedBootPrivateAperture {
        tables,
        source,
        control,
        resident,
        source_leaf_count,
    })
}

pub(crate) fn commit_aperture(prepared: PreparedBootPrivateAperture) -> BootPrivateApertureMap {
    let resident_backing = prepared
        .resident
        .mapping_backing()
        .expect("prepared aperture retains the exact resident backing");
    assert_eq!(
        validate_backings(prepared.source, prepared.control, resident_backing),
        Ok(())
    );
    assert_eq!(
        validate_table_backing_separation(
            &prepared.tables,
            prepared.source,
            prepared.control,
            resident_backing,
        ),
        Ok(())
    );
    assert_eq!(validate_tables_empty(&prepared.tables), Ok(()));
    let root = prepared.tables.root.as_ptr();
    let mid = prepared.tables.private_mid.as_ptr();
    // SAFETY: the move-only target proves exclusive ownership. All leaf writes happen while the
    // root branch is invalid; publishing the root entry last is the only mapping linearization.
    unsafe {
        core::ptr::write_bytes(mid, 0, MID_ENTRIES);
        let lower = prepared.tables.private_l0.as_ptr();
        for index in 0..prepared.source_leaf_count {
            let hpa = prepared.source.hpa_start() + index * SOURCE_PAGE_BYTES;
            lower.add(index).write(leaf_pte(hpa, PTE_SOURCE));
        }
        for index in 0..prepared.source_leaf_count.div_ceil(MID_ENTRIES) {
            mid.add(SOURCE_MID_INDEX + index)
                .write(table_pte(lower.add(index * MID_ENTRIES) as usize));
        }
        let control_lower = lower.add(SOURCE_PAGE_CEILING);
        for index in 0..CONTROL_PAGE_COUNT {
            let hpa = prepared.control.hpa_start() + index * SOURCE_PAGE_BYTES;
            control_lower
                .add(index)
                .write(leaf_pte(hpa, control_page_permissions(index)));
        }
        mid.add(CONTROL_MID_INDEX)
            .write(table_pte(control_lower as usize));
        for index in 0..RESIDENT_LEAF_COUNT {
            let host = resident_backing.host_start() + index * MEGAPAGE_BYTES;
            mid.add(RESIDENT_MID_INDEX + index)
                .write(leaf_pte(host, PTE_RESIDENT_RWX));
        }
        mapping_release_fence();
        root.add(SOURCE_ROOT_INDEX).write(table_pte(mid as usize));
        hfence_gvma();
    }
    let mut resident = prepared.resident;
    resident.commit_published();
    BootPrivateApertureMap {
        tables: prepared.tables,
        source: prepared.source,
        control: prepared.control,
        resident,
        source_leaf_count: prepared.source_leaf_count,
        state: ApertureState::SourceLive,
    }
}

impl BootPrivateApertureMap {
    /// Copyable local identity of this exact mapped source capability; no loan or closure right.
    pub(crate) const fn m1_local_identity(
        &self,
    ) -> Option<shared::boot_bundle::M1LocalSourceIdentity> {
        self.source.m1_local_identity()
    }

    pub(crate) const fn workspace(&self) -> WorkspaceResourceIdentity {
        self.tables.workspace()
    }

    pub(crate) fn hgatp_root(&self) -> usize {
        self.tables.hgatp_root()
    }

    pub(crate) const fn source_window_id(&self) -> u64 {
        self.source.source_window_id()
    }

    pub(crate) fn source_window_bytes(&self) -> u64 {
        self.source.window_bytes() as u64
    }

    pub(crate) fn visible_source_bytes(&self) -> u64 {
        self.source.visible_bytes() as u64
    }

    pub(crate) const fn control_reservation_epoch(&self) -> u64 {
        self.control.reservation_epoch()
    }

    pub(crate) fn resident_backing(
        &self,
    ) -> Result<BootResidentArenaBacking, BootPrivateApertureError> {
        let backing = self
            .resident
            .mapping_backing()
            .map_err(|_| BootPrivateApertureError::InvalidBacking)?;
        if backing.workspace() != self.tables.workspace() {
            return Err(BootPrivateApertureError::InvalidBacking);
        }
        Ok(backing)
    }

    #[cfg(target_arch = "riscv64")]
    fn zero_resident_page(&mut self, slot: usize) -> Result<(), BootResidentGatewayFatal> {
        // This map retains the HS-only table/backing owners across source closure.
        // The resident authority checks this page; its data operation does not mutate PTEs.
        self.resident
            .zero_page(slot)
            .map_err(|_| BootResidentGatewayFatal::DataPlaneInvariant)
    }

    #[cfg(target_arch = "riscv64")]
    fn write_resident_page(
        &mut self,
        slot: usize,
        page: &[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), BootResidentGatewayFatal> {
        if self.state != ApertureState::SourceLive {
            return Err(BootResidentGatewayFatal::DataPlaneInvariant);
        }
        self.resident
            .write_page(slot, page)
            .map_err(|_| BootResidentGatewayFatal::DataPlaneInvariant)
    }

    #[cfg(target_arch = "riscv64")]
    fn read_resident_word(
        &self,
        slot: usize,
        word: usize,
    ) -> Result<u64, BootResidentGatewayFatal> {
        if self.state != ApertureState::SourceLive {
            return Err(BootResidentGatewayFatal::DataPlaneInvariant);
        }
        self.resident
            .read_page_word(slot, word)
            .map_err(|_| BootResidentGatewayFatal::DataPlaneInvariant)
    }

    pub(crate) fn matches_live_backings(
        &self,
        source: BootSourceApertureBacking,
        control: BootHandoffControlBacking,
    ) -> bool {
        self.state == ApertureState::SourceLive
            && self.source == source
            && self.control == control
            && validate_live_mapping(self) == Ok(())
    }

    pub(crate) fn matches_control_backing(&self, control: BootHandoffControlBacking) -> bool {
        self.control == control
            && match self.state {
                ApertureState::SourceLive => validate_live_mapping(self) == Ok(()),
                ApertureState::SourceClosed => validate_closed_mapping(self) == Ok(()),
            }
    }

    pub(crate) fn matches_trap_provenance(
        &self,
        workspace: WorkspaceResourceIdentity,
        hgatp_root: usize,
    ) -> bool {
        self.workspace() == workspace
            && self.hgatp_root() == hgatp_root
            && match self.state {
                ApertureState::SourceLive => validate_live_mapping(self) == Ok(()),
                ApertureState::SourceClosed => validate_closed_mapping(self) == Ok(()),
            }
    }

    pub(crate) fn preflight_close_source(
        &self,
    ) -> Result<PreparedBootPrivateSourceClose, BootPrivateApertureError> {
        if self.state != ApertureState::SourceLive {
            return Err(BootPrivateApertureError::WrongState);
        }
        validate_live_mapping(self)?;
        Ok(PreparedBootPrivateSourceClose {
            source: self.source,
            workspace: self.workspace(),
            hgatp_root: self.hgatp_root(),
        })
    }

    pub(crate) fn commit_close_source(
        &mut self,
        prepared: PreparedBootPrivateSourceClose,
    ) -> BootPrivateSourceApertureClosed {
        assert_eq!(self.state, ApertureState::SourceLive);
        assert_eq!(prepared.source, self.source);
        assert_eq!(prepared.workspace, self.workspace());
        assert_eq!(prepared.hgatp_root, self.hgatp_root());
        assert_eq!(validate_live_mapping(self), Ok(()));
        let mid = self.tables.private_mid.as_ptr();
        // SAFETY: preflight captured every exact leaf and the boot decision hart excludes an
        // interleaving mapper. Clearing all source leaves precedes the mandatory G-stage fence;
        // the independent control/resident leaves and root branch remain valid.
        unsafe {
            for index in 0..self.source_leaf_count.div_ceil(MID_ENTRIES) {
                mid.add(SOURCE_MID_INDEX + index).write(0);
            }
            for index in 0..self.source_leaf_count {
                self.tables.private_l0.as_ptr().add(index).write(0);
            }
            mapping_release_fence();
            hfence_gvma();
        }
        self.state = ApertureState::SourceClosed;
        BootPrivateSourceApertureClosed {
            source: self.source,
            workspace: self.workspace(),
            hgatp_root: self.hgatp_root(),
        }
    }
}

impl Drop for BootPrivateApertureMap {
    fn drop(&mut self) {
        let root = self.tables.root.as_ptr();
        let mid = self.tables.private_mid.as_ptr();
        // SAFETY: this map retains exclusive ownership of the dedicated root entry and L1 table.
        // Unexpected destruction revokes both windows fail-closed, but deliberately emits no
        // closure receipt: source backing must remain quarantined unless the composite owner has
        // separately completed its typed source-close transaction.
        unsafe {
            root.add(SOURCE_ROOT_INDEX).write(0);
            mapping_release_fence();
            hfence_gvma();
            core::ptr::write_bytes(mid, 0, MID_ENTRIES);
            core::ptr::write_bytes(self.tables.private_l0.as_ptr(), 0, PRIVATE_L0_ENTRIES);
            mapping_release_fence();
        }
        self.resident.commit_release_after_aperture_revoke();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BootPrivatePresentation {
    source: BootSourcePresentation,
    source_window_id: u64,
    source_window_bytes: u64,
    inventory_digest: [u8; 32],
    resource_operation_floor: u64,
    inventory_transition_sequence: u64,
    timebase_frequency: u64,
}

impl BootPrivatePresentation {
    fn new(
        source: BootSourcePresentation,
        aperture: &BootPrivateApertureMap,
        inventory_digest: [u8; 32],
        resource_operation_floor: u64,
        inventory_transition_sequence: u64,
        timebase_frequency: u64,
    ) -> Result<Self, BootPrivateHandoffOwnerError> {
        let lease = source.lease();
        if aperture.source.m1_local_identity() != lease.m1_local_source()
            || lease.bundle_bytes() != aperture.visible_source_bytes()
            || aperture.source_window_bytes() < aperture.visible_source_bytes()
            || inventory_digest == [0; 32]
            || resource_operation_floor == 0
            || inventory_transition_sequence == 0
            || timebase_frequency == 0
        {
            return Err(BootPrivateHandoffOwnerError::InvalidBacking);
        }
        Ok(Self {
            source,
            source_window_id: aperture.source_window_id(),
            source_window_bytes: aperture.source_window_bytes(),
            inventory_digest,
            resource_operation_floor,
            inventory_transition_sequence,
            timebase_frequency,
        })
    }

    fn source_presented_parts(self) -> BootPrivateHandoffParts {
        let lease = self.source.lease();
        BootPrivateHandoffParts {
            owner: HandoffOwner::HiveBase,
            operation: HandoffOperation::SourcePresented,
            status: HandoffStatus::Success,
            sequence: 1,
            correlation_digest: [0; 32],
            boot_attempt: lease.boot_attempt(),
            physical_slot_generation: lease.physical_slot_generation(),
            source_lease_epoch: lease.source_lease_epoch(),
            bundle_bytes: lease.bundle_bytes(),
            generation_sequence: self.source.generation_sequence(),
            trust_policy_epoch: self.source.trust_policy_epoch(),
            source_window_id: self.source_window_id,
            source_window_bytes: self.source_window_bytes,
            boot_generation: 0,
            resource_operation_floor: self.resource_operation_floor,
            inventory_transition_sequence: self.inventory_transition_sequence,
            timebase_frequency: self.timebase_frequency,
            bundle_digest: lease.bundle_digest(),
            machine_policy_digest: self.source.machine_policy_digest(),
            block_resource_digest: self.source.block_resource_digest(),
            inventory_digest: self.inventory_digest,
            binding_digest: [0; 32],
            operation_digest: [0; 32],
            receipt_digest: [0; 32],
            failure_reason: 0,
            root_set_digest: [0; 32],
            m1_local_source: lease.m1_local_source(),
        }
    }

    fn matches_common(self, page: BootPrivateHandoffPage) -> bool {
        let lease = self.source.lease();
        page.m1_local_source() == lease.m1_local_source()
            && page.boot_attempt() == lease.boot_attempt()
            && page.physical_slot_generation() == lease.physical_slot_generation()
            && page.source_lease_epoch() == lease.source_lease_epoch()
            && page.bundle_bytes() == lease.bundle_bytes()
            && page.generation_sequence() == self.source.generation_sequence()
            && page.trust_policy_epoch() == self.source.trust_policy_epoch()
            && page.source_window_id() == self.source_window_id
            && page.source_window_bytes() == self.source_window_bytes
            && page.resource_operation_floor() == self.resource_operation_floor
            && page.bundle_digest() == lease.bundle_digest()
            && page.machine_policy_digest() == self.source.machine_policy_digest()
            && page.block_resource_digest() == self.source.block_resource_digest()
            && page.inventory_digest() == self.inventory_digest
            && page.timebase_frequency() == self.timebase_frequency
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BootPrivateSessionState {
    Presented {
        response_message_digest: [u8; 32],
    },
    Bound {
        receipt: InventoryBoundReceipt,
        response_handoff_sequence: u64,
        response_message_digest: [u8; 32],
    },
    Frozen(InventoryFrozenReceipt),
    Failed(InventoryFailedReceipt),
}

struct BootPrivateExchangeTombstone {
    request: [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
    response: [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
}

struct BootPrivateSession {
    presentation: BootPrivatePresentation,
    state: BootPrivateSessionState,
    tombstone: Option<BootPrivateExchangeTombstone>,
}

impl BootPrivateSession {
    fn publish(
        presentation: BootPrivatePresentation,
    ) -> Result<(Self, [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES]), BootPrivateHandoffOwnerError> {
        let response = encode_handoff_page(presentation.source_presented_parts())?;
        let response_message_digest = encoded_message_digest(&response);
        Ok((
            Self {
                presentation,
                state: BootPrivateSessionState::Presented {
                    response_message_digest,
                },
                tombstone: None,
            },
            response,
        ))
    }

    fn source_is_live(&self) -> bool {
        matches!(
            self.state,
            BootPrivateSessionState::Presented { .. } | BootPrivateSessionState::Bound { .. }
        )
    }

    fn exact_retry(
        &self,
        request: &[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
    ) -> Option<[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES]> {
        self.tombstone
            .as_ref()
            .filter(|tombstone| tombstone.request == *request)
            .map(|tombstone| tombstone.response)
    }

    fn validate_bind_request(
        &self,
        request: BootPrivateHandoffPage,
    ) -> Result<BootGenerationBindingRequest, BootPrivateHandoffOwnerError> {
        let BootPrivateSessionState::Presented {
            response_message_digest,
        } = self.state
        else {
            return Err(BootPrivateHandoffOwnerError::Conflict);
        };
        if request.owner() != HandoffOwner::SoS
            || request.operation() != HandoffOperation::BindGeneration
            || request.status() != HandoffStatus::Request
            || request.sequence() != 2
            || request.correlation_digest() != response_message_digest
            || request.inventory_transition_sequence()
                != self.presentation.inventory_transition_sequence
            || !self.presentation.matches_common(request)
        {
            return Err(BootPrivateHandoffOwnerError::InvalidRequest);
        }
        BootGenerationBindingRequest::new(
            request.boot_generation(),
            request.boot_attempt(),
            request.physical_slot_generation(),
            request.source_lease_epoch(),
            request.bundle_digest(),
            request.machine_policy_digest(),
            request.block_resource_digest(),
            request.inventory_digest(),
            request.resource_operation_floor(),
            request.timebase_frequency(),
        )
        .and_then(|binding| {
            if request.m1_local_source().is_some() {
                binding.with_source_presentation(
                    request.bundle_bytes(),
                    self.presentation.source.generation_sequence(),
                    self.presentation.source.trust_policy_epoch(),
                )
            } else {
                Some(binding)
            }
        })
        .and_then(|binding| binding.with_m1_local_source(request.m1_local_source()))
        .ok_or(BootPrivateHandoffOwnerError::InvalidRequest)
    }

    fn commit_bound(
        &mut self,
        request_bytes: [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        request: BootPrivateHandoffPage,
        receipt: InventoryBoundReceipt,
    ) -> [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES] {
        assert!(self.presentation.matches_common(request));
        assert_eq!(receipt.boot_generation(), request.boot_generation());
        assert_eq!(receipt.boot_attempt(), request.boot_attempt());
        assert_eq!(
            receipt.physical_slot_generation(),
            request.physical_slot_generation()
        );
        assert_eq!(receipt.source_lease_epoch(), request.source_lease_epoch());
        assert_eq!(receipt.bundle_digest(), request.bundle_digest());
        assert_eq!(
            receipt.resource_operation_floor(),
            request.resource_operation_floor()
        );
        let mut parts = request.parts();
        parts.owner = HandoffOwner::HiveBase;
        parts.status = HandoffStatus::Success;
        parts.correlation_digest = request.message_digest();
        parts.inventory_transition_sequence = receipt.transition_sequence();
        parts.binding_digest = receipt.binding_digest();
        parts.receipt_digest = boot_private_handoff_success_receipt_digest(parts)
            .expect("validated Bound response has one canonical receipt")
            .bytes();
        let response = encode_handoff_page(parts)
            .expect("validated Bound receipt produces one canonical response");
        let response_message_digest = encoded_message_digest(&response);
        self.state = BootPrivateSessionState::Bound {
            receipt,
            response_handoff_sequence: request.sequence(),
            response_message_digest,
        };
        self.tombstone = Some(BootPrivateExchangeTombstone {
            request: request_bytes,
            response,
        });
        response
    }

    fn validate_terminal_request(
        &self,
        request: BootPrivateHandoffPage,
    ) -> Result<(InventoryBoundReceipt, HandoffOperation), BootPrivateHandoffOwnerError> {
        let BootPrivateSessionState::Bound {
            receipt,
            response_handoff_sequence,
            response_message_digest,
        } = self.state
        else {
            return Err(BootPrivateHandoffOwnerError::Conflict);
        };
        let expected_sequence = response_handoff_sequence
            .checked_add(1)
            .ok_or(BootPrivateHandoffOwnerError::Conflict)?;
        if request.owner() != HandoffOwner::SoS
            || request.status() != HandoffStatus::Request
            || !matches!(
                request.operation(),
                HandoffOperation::CommitMaterialized | HandoffOperation::CommitRolledBack
            )
            || request.sequence() != expected_sequence
            || request.correlation_digest() != response_message_digest
            || request.boot_generation() != receipt.boot_generation()
            || request.inventory_transition_sequence() != receipt.transition_sequence()
            || request.binding_digest() != receipt.binding_digest()
            || !self.presentation.matches_common(request)
        {
            return Err(BootPrivateHandoffOwnerError::InvalidRequest);
        }
        Ok((receipt, request.operation()))
    }

    fn terminal_response(
        &self,
        request: BootPrivateHandoffPage,
        terminal_transition_sequence: u64,
    ) -> Result<BootPrivateHandoffParts, BootPrivateHandoffOwnerError> {
        let mut parts = request.parts();
        parts.owner = HandoffOwner::HiveBase;
        parts.status = HandoffStatus::Success;
        parts.correlation_digest = request.message_digest();
        parts.inventory_transition_sequence = terminal_transition_sequence;
        parts.receipt_digest = boot_private_handoff_success_receipt_digest(parts)
            .ok_or(BootPrivateHandoffOwnerError::InvalidRequest)?
            .bytes();
        Ok(parts)
    }

    fn commit_frozen(
        &mut self,
        request: [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        response: [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        receipt: InventoryFrozenReceipt,
    ) {
        let BootPrivateSessionState::Bound { receipt: bound, .. } = self.state else {
            unreachable!("terminal preflight fixed a Bound session");
        };
        assert_eq!(receipt.bound(), bound);
        self.state = BootPrivateSessionState::Frozen(receipt);
        self.tombstone = Some(BootPrivateExchangeTombstone { request, response });
    }

    fn commit_failed(
        &mut self,
        request: [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        response: [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        receipt: InventoryFailedReceipt,
    ) {
        let BootPrivateSessionState::Bound { receipt: bound, .. } = self.state else {
            unreachable!("rollback preflight fixed a Bound session");
        };
        assert_eq!(receipt.bound(), bound);
        self.state = BootPrivateSessionState::Failed(receipt);
        self.tombstone = Some(BootPrivateExchangeTombstone { request, response });
    }
}

/// The sole production owner of the private mailbox, source aperture/lease and resident arena. It
/// is intentionally absent from ordinary IPC/device dispatch and admits no generic release
/// callback.
#[cfg(target_arch = "riscv64")]
struct BootPrivateLocalHandoff {
    page: BootHandoffPageReservation,
    aperture: BootPrivateApertureMap,
    gstage: BootWorkspaceGStageOwner,
    session: BootPrivateSession,
    resident_ledger: ProductionBootResidentLedgerLease,
    dma_backings: DmaBackingPinAuthority<BOOT_DMA_BACKING_SLOTS, BOOT_DMA_WORKSPACE_SLOTS>,
    dma_bindings: DmaDeviceBindingAuthority<BOOT_DMA_BINDING_SLOTS>,
    kernel: KernelBootstrapExecutionRecord,
    #[cfg(feature = "c4-memory-import")]
    channel_exports: shared::local_workspace_channel::binding::EndpointAdvertisements,
    channel_checkpoint: Option<shared::local_workspace_channel::binding::StartupCheckpoint>,
}

#[cfg(target_arch = "riscv64")]
struct BootPrivateDmaControl<'a> {
    page: &'a mut BootHandoffPageReservation,
}

#[cfg(target_arch = "riscv64")]
impl DmaControlPageBackend for BootPrivateDmaControl<'_> {
    fn read_page(
        &self,
        page: &mut [u8; DMA_CONTROL_PAGE_BYTES],
    ) -> Result<(), DeviceAuthorityError> {
        self.page
            .read_dma_control_into(page)
            .map_err(|_| DeviceAuthorityError::WrongState)
    }

    fn write_page(
        &mut self,
        page: &[u8; DMA_CONTROL_PAGE_BYTES],
    ) -> Result<(), DeviceAuthorityError> {
        self.page
            .write_dma_control_from(page)
            .map_err(|_| DeviceAuthorityError::WrongState)
    }
}

/// M1 no-IOMMU backend for the exact formal resident arena. Physical pin ownership remains in the
/// resident ledger; this stateless adapter only converts an already-pinned, contiguous private
/// bounce subrange into the device-visible address used by that one binding generation.
#[cfg(target_arch = "riscv64")]
struct BootPrivateNoIommuDmaBackend {
    resident: BootResidentArenaBacking,
}

#[cfg(target_arch = "riscv64")]
impl DmaDeviceBindingBackend for BootPrivateNoIommuDmaBackend {
    fn prepare_binding(
        &mut self,
        _binding: DmaDeviceBindingId,
        lease: ResolvedDmaDeviceLease,
        backing: ResolvedDmaDeviceBacking,
        direction: DmaDirection,
    ) -> Result<DmaDeviceAddress, DeviceAuthorityError> {
        if lease.workspace() != backing.workspace()
            || lease.isolation() != DmaIsolation::NoIommuBounce
            || backing.kind() != PinnedDmaKind::DriverPrivateBounce
            || !backing.allowed_direction().allows(direction)
            || backing.page_count() == 0
        {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        let first = backing.page(0).ok_or(DeviceAuthorityError::InvalidSpec)?;
        let first_offset = first
            .gpa()
            .checked_sub(BOOT_PRIVATE_RESIDENT_ARENA_BASE)
            .ok_or(DeviceAuthorityError::InvalidSpec)?;
        if first_offset % BOOT_PRIVATE_RESIDENT_PAGE_BYTES != 0 {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        for index in 0..backing.page_count() {
            let page = backing
                .page(index)
                .ok_or(DeviceAuthorityError::InvalidSpec)?;
            let expected = first
                .gpa()
                .checked_add(index as u64 * BOOT_PRIVATE_RESIDENT_PAGE_BYTES)
                .ok_or(DeviceAuthorityError::InvalidSpec)?;
            if page.gpa() != expected {
                return Err(DeviceAuthorityError::InvalidSpec);
            }
        }
        let length =
            usize::try_from(backing.length()).map_err(|_| DeviceAuthorityError::InvalidSpec)?;
        let host = self
            .resident
            .host_start()
            .checked_add(
                usize::try_from(first_offset).map_err(|_| DeviceAuthorityError::InvalidSpec)?,
            )
            .ok_or(DeviceAuthorityError::InvalidSpec)?;
        let end = host
            .checked_add(length)
            .ok_or(DeviceAuthorityError::InvalidSpec)?;
        let resident_end = self
            .resident
            .host_start()
            .checked_add(self.resident.backing_bytes())
            .ok_or(DeviceAuthorityError::InvalidSpec)?;
        if end > resident_end {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        DmaDeviceAddress::new(u64::try_from(host).map_err(|_| DeviceAuthorityError::InvalidSpec)?)
            .ok_or(DeviceAuthorityError::InvalidSpec)
    }

    fn commit_binding(&mut self, _binding: DmaDeviceBindingId) {}

    fn abort_binding(&mut self, _binding: DmaDeviceBindingId) {}

    fn preflight_unmap(&self, _binding: DmaDeviceBindingId) -> Result<(), DeviceAuthorityError> {
        Ok(())
    }

    fn commit_unmap(&mut self, _binding: DmaDeviceBindingId) {}
}

#[cfg(target_arch = "riscv64")]
struct BootPrivateResidentDataPlane<'a> {
    page: &'a mut BootHandoffPageReservation,
    aperture: &'a mut BootPrivateApertureMap,
}

#[cfg(target_arch = "riscv64")]
impl BootResidentDataPlane for BootPrivateResidentDataPlane<'_> {
    fn zero_resident_page(&mut self, slot: usize) -> Result<(), BootResidentGatewayFatal> {
        self.aperture.zero_resident_page(slot)
    }

    fn write_resident_page(
        &mut self,
        slot: usize,
        page: &[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), BootResidentGatewayFatal> {
        self.aperture.write_resident_page(slot, page)
    }

    fn read_resident_word(
        &self,
        slot: usize,
        word: usize,
    ) -> Result<u64, BootResidentGatewayFatal> {
        self.aperture.read_resident_word(slot, word)
    }

    fn read_scratch_page(
        &self,
        page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), BootResidentGatewayFatal> {
        self.page
            .read_scratch_into(page)
            .map_err(|_| BootResidentGatewayFatal::DataPlaneInvariant)
    }

    fn scrub_scratch_page(&mut self) -> Result<(), BootResidentGatewayFatal> {
        self.page
            .scrub_scratch()
            .map_err(|_| BootResidentGatewayFatal::DataPlaneInvariant)
    }
}

/// Pure projection of two already admitted original owner records. Control reservation epochs
/// are minted by the same parent reservation authority and identify its fixed mailbox pair.
/// This projection neither publishes an Endpoint nor admits a remote caller.
#[cfg(feature = "c4-memory-import")]
fn prepare_local_channel_pair(
    local: (
        shared::local_workspace_channel::binding::BindingRequest,
        shared::boot_bundle::M1LocalSourceIdentity,
        u64,
    ),
    peer: (
        shared::local_workspace_channel::binding::BindingRequest,
        shared::boot_bundle::M1LocalSourceIdentity,
        u64,
    ),
) -> Result<shared::local_workspace_channel::binding::ChannelBinding, BootPrivateHandoffOwnerError>
{
    let (request, source, epoch) = local;
    let (other, other_source, other_epoch) = peer;
    if request.validate().is_err()
        || other.validate().is_err()
        || request.machine_epoch != other.machine_epoch
        || source.boot_attempt() != other_source.boot_attempt()
        || source.physical_slot_generation() != other_source.physical_slot_generation()
        || source.source_lease_epoch() != other_source.source_lease_epoch()
        || source.source_digest() != other_source.source_digest()
        || source.is_system() == other_source.is_system()
        || source.workspace_id() != request.local.workspace_id
        || other_source.workspace_id() != other.local.workspace_id
        || epoch == 0
        || other_epoch == 0
        || epoch == other_epoch
    {
        return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
    }
    let binding = shared::local_workspace_channel::binding::ChannelBinding { peer_startup_checkpoint: None,
        machine_epoch: request.machine_epoch,
        channel_generation: epoch.max(other_epoch),
        local: request.local,
        peer: other.local,
        peer_exports: shared::local_workspace_channel::binding::NO_ADVERTISEMENTS,
    };
    binding
        .validate()
        .map_err(|_| BootPrivateHandoffOwnerError::InvalidProvenance)?;
    Ok(binding)
}

#[cfg(all(target_arch = "riscv64", feature = "c4-memory-import"))]
fn retained_channel_request_matches(
    normal: &BootPrivateLocalHandoff,
    bytes: usize,
    pair: shared::local_workspace_channel::binding::ChannelBinding,
) -> Result<(), BootPrivateHandoffOwnerError> {
    let binding = unsafe {
        normal.page.with_staged_channel_frame(bytes, |frame| {
            shared::local_workspace_channel::Request::decode(frame)
                .map(|request| request.binding)
                .map_err(|_| BootPrivateHandoffOwnerError::InvalidRequest)
        })
    }
    .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)??;
    if binding.machine_epoch != pair.machine_epoch
        || binding.channel_generation != pair.channel_generation
        || binding.source != pair.local
        || binding.destination != pair.peer
    {
        return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
    }
    Ok(())
}

/// Validate the next response of the retained request. Only the original owner advances this
/// cursor, after NORMAL acknowledges the currently delivered frame. No Source authority is
/// established here; the receiving kernel owns the actual MM import and final delivery.
#[cfg(feature = "c4-memory-import")]
fn validate_channel_response(
    frame: &[u8],
    request: &shared::local_workspace_channel::Request<'_>,
    progress: Option<(shared::sealed_object::ContentBinding, u64)>,
) -> Result<Option<(shared::sealed_object::ContentBinding, u64)>, BootPrivateHandoffOwnerError> {
    use shared::local_workspace_channel::{source::SourceChunk, terminal::Terminal};
    if frame.starts_with(&shared::local_workspace_channel::source::MAGIC) {
        let chunk = SourceChunk::decode(frame, request)
            .map_err(|_| BootPrivateHandoffOwnerError::InvalidRequest)?;
        chunk.check_continuation(request, progress)
            .map_err(|_| BootPrivateHandoffOwnerError::InvalidRequest)
    } else {
        Terminal::decode(frame, request)
            .map(|_| None)
            .map_err(|_| BootPrivateHandoffOwnerError::InvalidRequest)
    }
}

#[cfg(all(test, feature = "c4-memory-import"))]
#[path = "local_workspace_binding_tests.rs"]
mod local_workspace_binding_tests;

/// Data validation inside the original protected stopped-kernel owner gate. Only its own exact
/// admitted member may replace its observations; NORMAL has no Package/Raw provider in M1.
#[cfg(feature = "c4-memory-import")]
fn validate_local_channel_advertisement_request(
    expected: shared::local_workspace_channel::binding::BindingRequest,
    source: shared::boot_bundle::M1LocalSourceIdentity,
    request: shared::local_workspace_channel::binding::BindingRequest,
) -> Result<
    shared::local_workspace_channel::binding::EndpointAdvertisements,
    BootPrivateHandoffOwnerError,
> {
    use shared::local_workspace_channel::binding::NO_ADVERTISEMENTS;
    let mut identity = request;
    identity.local_exports = NO_ADVERTISEMENTS;
    identity.local_startup_checkpoint = None;
    if request.validate().is_err()
        || identity != expected
        || source.workspace_id() != expected.local.workspace_id
        || (!source.is_system() && request.local_exports.iter().any(Option::is_some))
    {
        return Err(BootPrivateHandoffOwnerError::InvalidRequest);
    }
    Ok(request.local_exports)
}

#[cfg(target_arch = "riscv64")]
impl BootPrivateLocalHandoff {
    #[cfg(feature = "c4-memory-import")]
    fn channel_member(
        &self,
        source_owner: &BootSourceLeaseAuthority,
    ) -> Result<
        (
            shared::local_workspace_channel::binding::BindingRequest,
            shared::boot_bundle::M1LocalSourceIdentity,
            u64,
        ),
        BootPrivateHandoffOwnerError,
    > {
        let kernel = self.kernel.receipt();
        // For a peer this proves the retained entered record and its owned backing, not a
        // fictitious second trap. Sender ingress was already authenticated by parts_mut.
        self.validate_trap_provenance(kernel.workspace(), kernel.hgatp_root(), source_owner)?;
        let bound = match self.session.state {
            BootPrivateSessionState::Bound { receipt, .. } => receipt,
            BootPrivateSessionState::Frozen(receipt)
                if crate::platform::frozen_receipt(kernel.workspace()) == Some(receipt) =>
            {
                receipt.bound()
            }
            _ => return Err(BootPrivateHandoffOwnerError::InventoryTransition),
        };
        let admission = self
            .resident_ledger
            .memory_admission_binding()
            .ok_or(BootPrivateHandoffOwnerError::InvalidBacking)?;
        let request = kernel
            .local_channel_request(bound, admission)
            .ok_or(BootPrivateHandoffOwnerError::InvalidProvenance)?;
        Ok((
            request,
            bound
                .m1_local_source()
                .ok_or(BootPrivateHandoffOwnerError::InvalidProvenance)?,
            kernel.control_reservation_epoch(),
        ))
    }

    #[cfg(feature = "c4-memory-import")]
    fn local_workspace_channel_binding(
        &mut self,
        source_owner: &BootSourceLeaseAuthority,
        peer: &Option<BootPrivateLocalState>,
    ) -> Result<(), BootPrivateHandoffOwnerError> {
        use shared::local_workspace_channel::binding::{decode_request, encode_reply};
        let local = self.channel_member(source_owner)?;
        let mut page = [0; BOOT_PRIVATE_HANDOFF_PAGE_BYTES];
        self.page.read_page_into(&mut page);
        let request =
            decode_request(&page).map_err(|_| BootPrivateHandoffOwnerError::InvalidRequest)?;
        let exports = validate_local_channel_advertisement_request(local.0, local.1, request)?;
        let binding = match peer {
            Some(BootPrivateLocalState::Published(peer))
                if matches!(
                    peer.session.state,
                    BootPrivateSessionState::Bound { .. } | BootPrivateSessionState::Frozen(_)
                ) =>
            {
                let other = peer.channel_member(source_owner)?;
                let mut binding = prepare_local_channel_pair(local, other)?;
                binding.peer_exports = peer.channel_exports;
                binding.peer_startup_checkpoint = peer.channel_checkpoint;
                binding
                    .validate()
                    .map_err(|_| BootPrivateHandoffOwnerError::InvalidProvenance)?;
                Some(binding)
            }
            // Delayed initial publication, failed boot or quarantine never produces a pair.
            _ => None,
        };
        encode_reply(request, binding, &mut page)
            .map_err(|_| BootPrivateHandoffOwnerError::InvalidRequest)?;
        // The original protected kernel instance is the producer. Retain observations only;
        // peer imports/RPC must revalidate current provider authority in that kernel.
        self.channel_exports = exports;
        self.channel_checkpoint = request.local_startup_checkpoint;
        self.page.write_page_from(&page);
        Ok(())
    }

    fn validate_memory_frozen(
        &self,
        workspace: WorkspaceResourceIdentity,
        hgatp_root: usize,
        source_owner: &BootSourceLeaseAuthority,
    ) -> Result<(), BootPrivateHandoffOwnerError> {
        self.validate_trap_provenance(workspace, hgatp_root, source_owner)?;
        let BootPrivateSessionState::Frozen(frozen) = self.session.state else {
            return Err(BootPrivateHandoffOwnerError::InventoryTransition);
        };
        if crate::platform::frozen_receipt(workspace) != Some(frozen)
            || !self.kernel.matches_bound(frozen.bound())
        {
            return Err(BootPrivateHandoffOwnerError::InventoryTransition);
        }
        self.aperture
            .resident_backing()
            .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
        Ok(())
    }

    /// Runtime promises use the original private mailbox and workspace journal. Frozen does
    /// not reopen resident Acquire/Initialize/Seal, nor accept any Native-supplied authority.
    #[cfg(feature = "c4-memory-import")]
    fn workspace_memory_exchange(
        &mut self,
        workspace: WorkspaceResourceIdentity,
        hgatp_root: usize,
        source_owner: &BootSourceLeaseAuthority,
    ) -> Result<(), BootPrivateHandoffOwnerError> {
        self.validate_memory_frozen(workspace, hgatp_root, source_owner)?;
        let mut page = [0u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES];
        self.page.read_page_into(&mut page);
        let mut scratch = [0u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES];
        let result = (|| {
            self.page
                .read_scratch_into(&mut scratch)
                .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
            // Consume the input snapshot before parsing. Even malformed requests cannot leave
            // a previous Read payload in shared scratch. Only an authenticated Read republishes it.
            self.page
                .scrub_scratch()
                .expect("private mailbox scratch must be erased");
            crate::frames::with_workspace_ledger(|ledger| {
                self.resident_ledger
                    .memory_mut()
                    .exchange_page_with_scratch(ledger, &mut page, &mut scratch, &mut self.aperture)
            })
            .map_err(|_| BootPrivateHandoffOwnerError::InvalidRequest)?;
            let response =
                shared::workspace_memory_gateway::WorkspaceMemoryPage::parse_digest_verified(&page)
                    .map_err(|_| BootPrivateHandoffOwnerError::InvalidRequest)?;
            if response.action() == shared::workspace_memory_gateway::WorkspaceMemoryAction::Read
                && response.status()
                    == shared::workspace_memory_gateway::WorkspaceMemoryStatus::Success
            {
                self.page
                    .write_scratch_from(&scratch)
                    .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
            }
            self.page.write_page_from(&page);
            Ok(())
        })();
        scratch.fill(0);
        result
    }

    fn publish(
        mut page: BootHandoffPageReservation,
        source: &BootSourceLeaseAuthority,
        kernel_handoff: PreparedKernelHandoff,
        resident_ledger: ProductionBootResidentLedgerLease,
        workspace: WorkspaceResourceIdentity,
        resource_operation_floor: u64,
    ) -> Result<Self, BootPrivateHandoffOwnerError> {
        let source_backing = source
            .aperture_backing_for(workspace)
            .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
        let control_backing = page
            .mapping_backing()
            .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
        let aperture = kernel_handoff.aperture();
        if !aperture.matches_live_backings(source_backing, control_backing) {
            return Err(BootPrivateHandoffOwnerError::InvalidBacking);
        }
        let source_presentation = source
            .presentation_for(workspace)
            .ok_or(BootPrivateHandoffOwnerError::InvalidBacking)?;
        let (inventory_digest, inventory_transition_sequence, timebase_frequency) =
            crate::platform::discovered_binding_facts(workspace)
                .map_err(|_| BootPrivateHandoffOwnerError::InventoryTransition)?;
        let presentation = BootPrivatePresentation::new(
            source_presentation,
            aperture,
            inventory_digest,
            resource_operation_floor,
            inventory_transition_sequence,
            timebase_frequency,
        )?;
        let (session, response) = BootPrivateSession::publish(presentation)?;
        let (aperture, device_tables, kernel) = kernel_handoff
            .finalize(
                source,
                inventory_digest,
                resource_operation_floor,
                inventory_transition_sequence,
            )
            .map_err(|_| BootPrivateHandoffOwnerError::KernelExecution)?;
        let gstage = BootWorkspaceGStageOwner::from_boot_execution(device_tables, kernel.receipt())
            .map_err(|_| BootPrivateHandoffOwnerError::KernelExecution)?;
        page.write_page_from(&response);
        Ok(Self {
            page,
            aperture,
            gstage,
            session,
            resident_ledger,
            dma_backings: DmaBackingPinAuthority::new(),
            dma_bindings: DmaDeviceBindingAuthority::new(),
            #[cfg(feature = "c4-memory-import")]
            channel_exports: shared::local_workspace_channel::binding::NO_ADVERTISEMENTS,
            channel_checkpoint: None,
            kernel,
        })
    }

    /// Linearize the one formal VS-Bare entry immediately before the assembly path installs the
    /// record-derived machine state. A failed or returning entry leaves the record terminally
    /// entered and therefore cannot be retried through a legacy context.
    pub(crate) fn commit_formal_kernel_entry(
        &mut self,
    ) -> Result<NonNull<BootKernelTrapFrame>, BootPrivateHandoffOwnerError> {
        if crate::context::this_hart() != crate::mp::init_hart_id() {
            return Err(BootPrivateHandoffOwnerError::WrongHart);
        }
        let activation = self
            .gstage
            .prepare_initial_activation()
            .map_err(|_| BootPrivateHandoffOwnerError::KernelExecution)?;
        let frame = match self.kernel.commit_formal_entry() {
            Ok(frame) => frame,
            Err(_) => {
                self.gstage.abort_initial_activation(activation);
                return Err(BootPrivateHandoffOwnerError::KernelExecution);
            }
        };
        self.gstage.commit_initial_activation(activation);
        Ok(frame)
    }

    /// Process the exact private Exchange doorbell after the trap path has stopped the sole boot
    /// workspace hart. Register arguments never reach this method.
    pub(crate) fn exchange(
        &mut self,
        workspace: WorkspaceResourceIdentity,
        hgatp_root: usize,
        source_owner: &mut BootSourceLeaseAuthority,
        peer: &mut Option<BootPrivateLocalState>,
    ) -> Result<(), BootPrivateHandoffOwnerError> {
        self.validate_trap_provenance(workspace, hgatp_root, source_owner)?;
        let mut request_bytes = [0u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES];
        self.page.read_page_into(&mut request_bytes);
        let request = BootPrivateHandoffPage::parse_digest_verified(&request_bytes)
            .map_err(|_| BootPrivateHandoffOwnerError::InvalidRequest)?
            .page();
        if request.owner() != HandoffOwner::SoS || request.status() != HandoffStatus::Request {
            return Err(BootPrivateHandoffOwnerError::InvalidRequest);
        }
        if let Some(response) = self.session.exact_retry(&request_bytes) {
            self.page.write_page_from(&response);
            return Ok(());
        }
        match request.operation() {
            HandoffOperation::BindGeneration => self.bind(request_bytes, request),
            HandoffOperation::CommitMaterialized | HandoffOperation::CommitRolledBack => {
                self.commit_terminal(request_bytes, request, source_owner, peer)
            }
            HandoffOperation::SourcePresented => Err(BootPrivateHandoffOwnerError::InvalidRequest),
        }
    }

    /// Bound permits materialization; Frozen permits only source-independent resident release.
    /// The response is written after all backing/scratch effects and ledger publication complete.
    pub(crate) fn resident_exchange(
        &mut self,
        workspace: WorkspaceResourceIdentity,
        hgatp_root: usize,
        source_owner: &BootSourceLeaseAuthority,
    ) -> Result<(), BootPrivateHandoffOwnerError> {
        self.validate_trap_provenance(workspace, hgatp_root, source_owner)?;
        let (bound, source) = match self.session.state {
            BootPrivateSessionState::Bound { receipt, .. } => {
                let source = source_owner
                    .materialization_source_for(workspace)
                    .ok_or(BootPrivateHandoffOwnerError::InvalidBacking)?;
                let lease = source.presentation().lease();
                if lease.m1_local_source() != receipt.m1_local_source()
                    || lease.boot_attempt() != receipt.boot_attempt()
                    || lease.physical_slot_generation() != receipt.physical_slot_generation()
                    || lease.source_lease_epoch() != receipt.source_lease_epoch()
                    || lease.bundle_digest() != receipt.bundle_digest()
                {
                    return Err(BootPrivateHandoffOwnerError::InvalidBacking);
                }
                let source = BootResidentGatewaySource::from_bound_lease(
                    lease.bundle_digest(),
                    lease.bundle_bytes(),
                    source.bytes(),
                )
                .ok_or(BootPrivateHandoffOwnerError::InvalidBacking)?;
                (receipt, Some(source))
            }
            BootPrivateSessionState::Frozen(receipt) => (receipt.bound(), None),
            BootPrivateSessionState::Presented { .. } | BootPrivateSessionState::Failed(_) => {
                return Err(BootPrivateHandoffOwnerError::InvalidRequest);
            }
        };
        let binding = BootResidentGatewayBinding::new(
            bound.boot_generation(),
            bound.source_lease_epoch(),
            bound.bundle_digest(),
            workspace,
        )
        .ok_or(BootPrivateHandoffOwnerError::ResidentGateway)?;
        let mut request_bytes = [0u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES];
        self.page.read_page_into(&mut request_bytes);
        let request = BootResidentGatewayPage::parse_digest_verified(&request_bytes)
            .map_err(|_| BootPrivateHandoffOwnerError::InvalidRequest)?
            .page();
        if request.parts().owner != ResidentGatewayOwner::SoS
            || request.parts().status != ResidentGatewayStatus::Request
        {
            return Err(BootPrivateHandoffOwnerError::InvalidRequest);
        }
        let mut data = BootPrivateResidentDataPlane {
            page: &mut self.page,
            aperture: &mut self.aperture,
        };
        let response = self
            .resident_ledger
            .exchange(
                request.parts(),
                request.message_digest(),
                binding,
                source,
                &mut data,
            )
            .map_err(|_| BootPrivateHandoffOwnerError::ResidentGateway)?;
        self.page.write_page_from(&response);
        Ok(())
    }

    /// Dispatch the one authenticated Device extension against the same formal workspace/root
    /// owner that carries the live G-stage backend. The operation payload cannot select another
    /// workspace, root, VMID or hart residency generation.
    pub(crate) fn device_gateway(
        &mut self,
        function: u64,
        arguments: [u64; 6],
        workspace: WorkspaceResourceIdentity,
        hgatp_root: usize,
        source_owner: &BootSourceLeaseAuthority,
    ) -> Result<[u64; 8], BootPrivateHandoffOwnerError> {
        self.validate_trap_provenance(workspace, hgatp_root, source_owner)?;
        let (device_apertures, gstage) = self
            .gstage
            .device_authorities_mut()
            .ok_or(BootPrivateHandoffOwnerError::InvalidRequest)?;
        let gateway_function = DeviceGatewayFunction::from_raw(function);
        if matches!(
            gateway_function,
            Some(
                DeviceGatewayFunction::PrepareDmaBacking
                    | DeviceGatewayFunction::CommitDmaBacking
                    | DeviceGatewayFunction::AbortDmaBacking
                    | DeviceGatewayFunction::UnpinDmaBacking
                    | DeviceGatewayFunction::ReleaseDmaBacking
                    | DeviceGatewayFunction::PrepareDmaBinding
                    | DeviceGatewayFunction::CommitDmaBinding
                    | DeviceGatewayFunction::AbortDmaBinding
                    | DeviceGatewayFunction::UnmapDmaBinding
                    | DeviceGatewayFunction::ReleaseDmaBinding
            )
        ) {
            let resident = self
                .aperture
                .resident_backing()
                .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
            let mut binding_backend = BootPrivateNoIommuDmaBackend { resident };
            let mut control = BootPrivateDmaControl {
                page: &mut self.page,
            };
            return Ok(crate::device::gateway_dispatch_formal_dma(
                gateway_function.expect("DMA branch parsed one known function"),
                arguments,
                workspace,
                &mut self.dma_backings,
                &mut self.resident_ledger,
                &mut self.dma_bindings,
                &mut binding_backend,
                &mut control,
            ));
        }
        Ok(crate::device::gateway_dispatch_formal(
            function,
            arguments,
            workspace,
            device_apertures,
            gstage,
        ))
    }

    pub(crate) fn external_interrupt(
        &mut self,
        workspace: WorkspaceResourceIdentity,
        hgatp_root: usize,
        source_owner: &BootSourceLeaseAuthority,
    ) -> Result<WorkspaceResourceIdentity, BootPrivateHandoffOwnerError> {
        self.validate_trap_provenance(workspace, hgatp_root, source_owner)?;
        crate::device::ingress_formal_external_interrupt()
            .map_err(|_| BootPrivateHandoffOwnerError::KernelExecution)
    }

    fn validate_trap_provenance(
        &self,
        workspace: WorkspaceResourceIdentity,
        hgatp_root: usize,
        source_owner: &BootSourceLeaseAuthority,
    ) -> Result<(), BootPrivateHandoffOwnerError> {
        if crate::context::this_hart() != crate::mp::init_hart_id() {
            return Err(BootPrivateHandoffOwnerError::WrongHart);
        }
        let control = self
            .page
            .mapping_backing()
            .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
        // The HS-only map retains exclusive ownership of these tables. Construction and
        // source closure validate the complete mapping; runtime edits validate their exact
        // target leaf. A trap authenticates its owner tuple, not every unrelated PTE/lease.
        let private_matches = self.aperture.workspace() == workspace
            && self.aperture.hgatp_root() == hgatp_root
            && self.aperture.control == control
            && (!matches!(self.session.state, BootPrivateSessionState::Frozen(_))
                || self.aperture.state == ApertureState::SourceClosed);
        if !private_matches {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        }
        if !self.gstage.matches_trap_provenance(workspace, hgatp_root) {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        }
        if !self.kernel.matches_trap_provenance(workspace, hgatp_root) {
            return Err(BootPrivateHandoffOwnerError::KernelExecution);
        }
        if self.session.source_is_live() {
            let source = source_owner
                .aperture_backing_for(workspace)
                .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
            if self.aperture.state != ApertureState::SourceLive
                || self.aperture.source != source
                || self.aperture.control != control
            {
                return Err(BootPrivateHandoffOwnerError::InvalidBacking);
            }
        }
        Ok(())
    }

    fn bind(
        &mut self,
        request_bytes: [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        request: BootPrivateHandoffPage,
    ) -> Result<(), BootPrivateHandoffOwnerError> {
        let binding = self.session.validate_bind_request(request)?;
        let receipt = crate::platform::bind_boot_generation(binding)
            .map_err(|_| BootPrivateHandoffOwnerError::InventoryTransition)?;
        let response = self.session.commit_bound(request_bytes, request, receipt);
        self.page.write_page_from(&response);
        Ok(())
    }

    fn commit_terminal(
        &mut self,
        request_bytes: [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        request: BootPrivateHandoffPage,
        source_owner: &mut BootSourceLeaseAuthority,
        peer: &mut Option<BootPrivateLocalState>,
    ) -> Result<(), BootPrivateHandoffOwnerError> {
        let (bound, operation) = self.session.validate_terminal_request(request)?;
        if !self.kernel.matches_bound(bound) {
            return Err(BootPrivateHandoffOwnerError::KernelExecution);
        }
        if operation == HandoffOperation::CommitMaterialized {
            self.kernel
                .validate_materialized_operation(
                    request.boot_generation(),
                    request.root_set_digest(),
                    request.operation_digest(),
                )
                .map_err(|_| BootPrivateHandoffOwnerError::KernelExecution)?;
        }
        let aperture = self
            .aperture
            .preflight_close_source()
            .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
        let terminal_sequence = crate::platform::terminal_sequence(bound)
            .map_err(|_| BootPrivateHandoffOwnerError::InventoryTransition)?;

        match operation {
            HandoffOperation::CommitMaterialized => {
                let source = PreparedBootLocalSourceTerminal::preflight(
                    source_owner,
                    bound,
                    self.kernel.receipt(),
                    request,
                    false,
                )
                .map_err(|_| BootPrivateHandoffOwnerError::SourceClosure)?;
                let response_parts = self.session.terminal_response(request, terminal_sequence)?;
                let inventory = crate::platform::preflight_frozen(
                    bound,
                    source.release_receipt(),
                    response_parts,
                )
                .map_err(|_| BootPrivateHandoffOwnerError::InventoryTransition)?;
                let resource_floor = crate::device::preflight_resource_operation_floor(
                    bound.resource_operation_floor(),
                )
                .map_err(|_| BootPrivateHandoffOwnerError::ResourceAccounting)?;
                let response = encode_handoff_page(response_parts)?;

                // This may claim protected recovery capacity. No fallible work follows it:
                // source closure, InventoryFrozen and the terminal response commit together.
                self.aperture
                    .resident_backing()
                    .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
                self.resident_ledger
                    .prepare_memory_frozen(bound)
                    .map_err(|_| BootPrivateHandoffOwnerError::ResidentGateway)?;

                let closed = self.aperture.commit_close_source(aperture);
                assert_eq!(closed.source_window_id(), request.source_window_id());
                assert_eq!(closed.source_window_bytes(), request.source_window_bytes());
                let source_receipt = source.commit(source_owner, closed).release_receipt();
                assert_eq!(
                    source_receipt.operation_digest(),
                    request.operation_digest()
                );
                crate::device::commit_resource_operation_floor(resource_floor);
                let frozen = crate::platform::commit_frozen(inventory);
                assert_eq!(frozen.source_release(), source_receipt);
                self.session.commit_frozen(request_bytes, response, frozen);
                self.page.write_page_from(&response);
                Ok(())
            }
            HandoffOperation::CommitRolledBack => {
                let abort_unused_normal = bound.m1_local_source().is_some()
                    && self.kernel.receipt().workspace().slot() == 0
                    && matches!(peer, Some(BootPrivateLocalState::Unpublished(_)));
                let source = PreparedBootLocalSourceTerminal::preflight(
                    source_owner,
                    bound,
                    self.kernel.receipt(),
                    request,
                    abort_unused_normal,
                )
                .map_err(|_| BootPrivateHandoffOwnerError::SourceClosure)?;
                let response_parts = self.session.terminal_response(request, terminal_sequence)?;
                let inventory = crate::platform::preflight_failed(
                    bound,
                    source.rollback_receipt(),
                    response_parts,
                )
                .map_err(|_| BootPrivateHandoffOwnerError::InventoryTransition)?;
                let response = encode_handoff_page(response_parts)?;

                // Every fallible preflight, including the joint parent release, completed above.
                // Normal has no published aperture: reclaim its kernel/resident backing and
                // quarantine its mailbox before the typed source/inventory/response commit tail.
                if abort_unused_normal {
                    drop(peer.take());
                }
                let closed = self.aperture.commit_close_source(aperture);
                assert_eq!(closed.source_window_id(), request.source_window_id());
                assert_eq!(closed.source_window_bytes(), request.source_window_bytes());
                let source_receipt = source.commit(source_owner, closed).rollback_receipt();
                assert_eq!(source_receipt.rollback_digest(), request.operation_digest());
                let failed = crate::platform::commit_failed(inventory);
                assert_eq!(failed.source_rollback(), source_receipt);
                self.session.commit_failed(request_bytes, response, failed);
                self.page.write_page_from(&response);
                Ok(())
            }
            HandoffOperation::SourcePresented | HandoffOperation::BindGeneration => {
                unreachable!("terminal validation admitted only terminal operations")
            }
        }
    }
}

#[cfg(target_arch = "riscv64")]
enum PreparedBootLocalSourceTerminal {
    Materialized(crate::boot_store::PreparedBootSourceMaterialized),
    RolledBack(crate::boot_store::PreparedBootSourceRolledBack),
    M1(crate::boot_store::m1::PreparedM1LocalSourceClose),
}

#[cfg(target_arch = "riscv64")]
impl PreparedBootLocalSourceTerminal {
    fn preflight(
        source: &BootSourceLeaseAuthority,
        bound: InventoryBoundReceipt,
        kernel: crate::boot_kernel::KernelBootstrapReceipt,
        request: BootPrivateHandoffPage,
        abort_unused_normal: bool,
    ) -> Result<Self, crate::boot_store::BootStoreError> {
        if bound.m1_local_source().is_some() {
            let prepared = source.preflight_m1_terminal(
                bound,
                kernel,
                request.operation() == HandoffOperation::CommitMaterialized,
                request.operation_digest(),
                request.root_set_digest(),
            )?;
            return if abort_unused_normal {
                prepared.include_unused_normal_abort(source).map(Self::M1)
            } else {
                Ok(Self::M1(prepared))
            };
        }
        match request.operation() {
            HandoffOperation::CommitMaterialized => source
                .preflight_materialized(request.boot_generation(), request.operation_digest())
                .map(Self::Materialized),
            HandoffOperation::CommitRolledBack => source
                .preflight_rolled_back(request.boot_generation(), request.operation_digest())
                .map(Self::RolledBack),
            _ => Err(crate::boot_store::BootStoreError::InvalidSourceSeal),
        }
    }
    fn release_receipt(&self) -> shared::boot_bundle::BootBundleSourceReleaseReceipt {
        match self {
            Self::Materialized(p) => p.receipt(),
            Self::M1(p) => match p.receipt() {
                crate::boot_store::m1::M1LocalTerminalReceipt::Materialized(r) => r,
                _ => unreachable!("validated materialized operation"),
            },
            _ => unreachable!("validated materialized operation"),
        }
    }
    fn rollback_receipt(&self) -> shared::boot_bundle::BootBundleSourceRollbackReceipt {
        match self {
            Self::RolledBack(p) => p.receipt(),
            Self::M1(p) => match p.receipt() {
                crate::boot_store::m1::M1LocalTerminalReceipt::RolledBack(r) => r,
                _ => unreachable!("validated rollback operation"),
            },
            _ => unreachable!("validated rollback operation"),
        }
    }
    fn commit(
        self,
        source: &mut BootSourceLeaseAuthority,
        closed: BootPrivateSourceApertureClosed,
    ) -> crate::boot_store::m1::M1LocalTerminalReceipt {
        match self {
            Self::Materialized(p) => crate::boot_store::m1::M1LocalTerminalReceipt::Materialized(
                source.commit_materialized(p),
            ),
            Self::RolledBack(p) => crate::boot_store::m1::M1LocalTerminalReceipt::RolledBack(
                source.commit_rolled_back(p),
            ),
            Self::M1(p) => source.commit_m1_terminal(p, closed),
        }
    }
}

#[cfg(target_arch = "riscv64")]
impl crate::boot_store::m1::M1LocalTerminalReceipt {
    fn release_receipt(self) -> shared::boot_bundle::BootBundleSourceReleaseReceipt {
        match self {
            Self::Materialized(r) => r,
            _ => unreachable!("exact materialized terminal"),
        }
    }
    fn rollback_receipt(self) -> shared::boot_bundle::BootBundleSourceRollbackReceipt {
        match self {
            Self::RolledBack(r) => r,
            _ => unreachable!("exact rollback terminal"),
        }
    }
}

#[cfg(target_arch = "riscv64")]
struct BootPrivateUnpublishedLocal {
    page: BootHandoffPageReservation,
    kernel: crate::boot_kernel::PreparedKernelExecution,
    resident: BootResidentArenaReservation,
    resident_ledger: ProductionBootResidentLedgerLease,
}

#[cfg(target_arch = "riscv64")]
enum BootPrivateLocalState {
    Unpublished(BootPrivateUnpublishedLocal),
    Published(BootPrivateLocalHandoff),
    Quarantined,
}

/// Original machine owner: one immutable parent, two fixed local slots. The delayed normal
/// local contains no published source aperture and remains Unused until its actual publication.
#[cfg(target_arch = "riscv64")]
pub(crate) struct BootPrivateHandoffOwner {
    locals: [Option<BootPrivateLocalState>; shared::boot_kernel::QEMU_VIRT_BOOT_VMIDS.len()],
    source: BootSourceLeaseAuthority,
    resource_operation_floor: u64,
    #[cfg(feature = "c4-memory-import")]
    pending_channel_bytes: Option<usize>,
    #[cfg(feature = "c4-memory-import")]
    channel_delivered: bool,
    #[cfg(feature = "c4-memory-import")]
    channel_request_acked: bool,
    #[cfg(feature = "c4-memory-import")]
    pending_terminal_bytes: Option<usize>,
    #[cfg(feature = "c4-memory-import")]
    terminal_delivered: bool,
    #[cfg(feature = "c4-memory-import")]
    channel_source_progress: Option<(shared::sealed_object::ContentBinding, u64)>,
    #[cfg(feature = "c4-memory-import")]
    last_channel_sequence: [u64; 2],
    #[cfg(feature = "c4-memory-import")]
    user_admission_pending: bool,
}

#[cfg(target_arch = "riscv64")]
impl BootPrivateHandoffOwner {
    fn preflight_installation() -> Result<(), BootPrivateHandoffOwnerError> {
        if crate::context::this_hart() != crate::mp::init_hart_id() {
            return Err(BootPrivateHandoffOwnerError::WrongHart);
        }
        if unsafe { *BOOT_PRIVATE_HANDOFF_OWNER.installed.get() } {
            return Err(BootPrivateHandoffOwnerError::Conflict);
        }
        Ok(())
    }

    /// Initialize the original cell field by field. Never construct/copy the two-slot owner on
    /// the bounded HS stack. Once installed, every later error retains the exact parent owner.
    fn install(
        source: BootSourceLeaseAuthority,
        floor: u64,
    ) -> Result<&'static mut Self, BootPrivateHandoffOwnerError> {
        Self::preflight_installation()?;
        let owner = unsafe { (&mut *BOOT_PRIVATE_HANDOFF_OWNER.owner.get()).as_mut_ptr() };
        // SAFETY: only the serialized decision hart reaches an uninstalled cell. Every field is
        // initialized before publication; each local starts empty without reading uninit bytes.
        unsafe {
            core::ptr::addr_of_mut!((*owner).source).write(source);
            core::ptr::addr_of_mut!((*owner).resource_operation_floor).write(floor);
            #[cfg(feature = "c4-memory-import")]
            core::ptr::addr_of_mut!((*owner).pending_channel_bytes).write(None);
            #[cfg(feature = "c4-memory-import")]
            core::ptr::addr_of_mut!((*owner).channel_delivered).write(false);
            #[cfg(feature = "c4-memory-import")]
            core::ptr::addr_of_mut!((*owner).channel_request_acked).write(false);
            #[cfg(feature = "c4-memory-import")]
            core::ptr::addr_of_mut!((*owner).pending_terminal_bytes).write(None);
            #[cfg(feature = "c4-memory-import")]
            core::ptr::addr_of_mut!((*owner).terminal_delivered).write(false);
            #[cfg(feature = "c4-memory-import")]
            core::ptr::addr_of_mut!((*owner).channel_source_progress).write(None);
            #[cfg(feature = "c4-memory-import")]
            core::ptr::addr_of_mut!((*owner).last_channel_sequence).write([0; 2]);
            #[cfg(feature = "c4-memory-import")]
            core::ptr::addr_of_mut!((*owner).user_admission_pending).write(false);
            for index in 0..shared::boot_kernel::QEMU_VIRT_BOOT_VMIDS.len() {
                core::ptr::addr_of_mut!((*owner).locals[index]).write(None);
            }
            *BOOT_PRIVATE_HANDOFF_OWNER.installed.get() = true;
            Ok(&mut *owner)
        }
    }

    pub(crate) fn prepare_and_install(
        page: BootHandoffPageReservation,
        source: BootSourceLeaseAuthority,
        kernel: crate::boot_kernel::PreparedKernelExecution,
        resident: BootResidentArenaReservation,
        manifest: shared::machine_generation::MachineGenerationManifest<'_, '_>,
    ) -> Result<(), BootPrivateHandoffOwnerError> {
        Self::preflight_installation()?;
        let workspace = WorkspaceResourceIdentity::new(
            0,
            shared::boot_kernel::QEMU_VIRT_BOOT_WORKSPACE_GENERATION,
        )
        .expect("fixed profile");
        if kernel.workspace() != workspace {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        }
        let roots = manifest
            .boot_service_set_policy()
            .ok_or(BootPrivateHandoffOwnerError::ResidentGateway)?;
        let source_view = source
            .materialization_source_for(workspace)
            .ok_or(BootPrivateHandoffOwnerError::InvalidBacking)?;
        if source_view
            .presentation()
            .lease()
            .m1_local_source()
            .is_some()
            || source_view.presentation().machine_policy_digest() != manifest.policy_digest()
        {
            return Err(BootPrivateHandoffOwnerError::ResidentGateway);
        }
        let memory_admission = crate::workspace_memory::boot_memory_admission(
            manifest.machine_policy_epoch(),
            roots,
            source_view.bytes(),
            workspace,
        )
        .map_err(|_| BootPrivateHandoffOwnerError::ResidentGateway)?;
        let ledger = ProductionBootResidentLedgerLease::claim(workspace, memory_admission)
            .map_err(|_| BootPrivateHandoffOwnerError::ResidentGateway)?;
        let floor = crate::device::candidate_resource_operation_floor()
            .map_err(|_| BootPrivateHandoffOwnerError::ResourceAccounting)?;
        let owner = Self::install(source, floor)?;
        owner.locals[0] = Some(BootPrivateLocalState::Unpublished(
            BootPrivateUnpublishedLocal {
                page,
                kernel,
                resident,
                resident_ledger: ledger,
            },
        ));
        Ok(())
    }

    pub(crate) fn prepare_m1_and_install(
        source: BootSourceLeaseAuthority,
        manifest: shared::machine_generation::MachineGenerationManifest<'_, '_>,
    ) -> Result<(), BootPrivateHandoffOwnerError> {
        Self::preflight_installation()?;
        let policy = crate::boot_store::BootMachinePolicy::from_m1_manifest(manifest)
            .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
        let topology = manifest
            .m1_boot_topology()
            .ok_or(BootPrivateHandoffOwnerError::InvalidBacking)?;
        let floor = crate::device::candidate_resource_operation_floor()
            .map_err(|_| BootPrivateHandoffOwnerError::ResourceAccounting)?;
        let owner = Self::install(source, floor)?;
        for (index, system) in [true, false].into_iter().enumerate() {
            let profile =
                crate::boot_kernel::KernelBootstrapMachineProfile::qemu_virt_m1_local_boot(
                    &owner.source,
                    policy,
                    system,
                )
                .map_err(|_| BootPrivateHandoffOwnerError::KernelExecution)?;
            let workspace = profile.workspace();
            let page = crate::boot_reservation::prepare_handoff_page(workspace)
                .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
            let source_view = owner
                .source
                .materialization_source_for(workspace)
                .ok_or(BootPrivateHandoffOwnerError::InvalidBacking)?;
            let prepared = crate::boot_kernel::prepare_kernel_bootstrap(&source_view, profile)
                .map_err(|_| BootPrivateHandoffOwnerError::KernelExecution)?;
            let kernel = crate::boot_kernel::materialize_kernel_bootstrap(prepared, &page)
                .map_err(|_| BootPrivateHandoffOwnerError::KernelExecution)?;
            let resident = crate::boot_reservation::prepare_resident_arena(workspace)
                .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
            let roots = if system {
                topology.system().roots()
            } else {
                topology.normal().roots()
            };
            let memory = crate::workspace_memory::boot_memory_admission(
                manifest.machine_policy_epoch(),
                roots,
                source_view.bytes(),
                workspace,
            )
            .map_err(|_| BootPrivateHandoffOwnerError::ResidentGateway)?;
            let resident_ledger = ProductionBootResidentLedgerLease::claim(workspace, memory)
                .map_err(|_| BootPrivateHandoffOwnerError::ResidentGateway)?;
            owner.locals[index] = Some(BootPrivateLocalState::Unpublished(
                BootPrivateUnpublishedLocal {
                    page,
                    kernel,
                    resident,
                    resident_ledger,
                },
            ));
        }
        crate::platform::enroll_m1_sources(&owner.source)
            .map_err(|_| BootPrivateHandoffOwnerError::InventoryTransition)?;
        // The preparation frame ends before the initial-entry path publishes SYSTEM. Normal
        // remains Unpublished, so no source aperture or Borrowed loan is fabricated for it.
        Ok(())
    }

    // This scratch frame must return before VS entry saves the persistent HS continuation sp.
    // Otherwise every later guest trap inherits publication scratch below the 128KiB stack top.
    #[inline(never)]
    fn publish_local(&mut self, index: usize) -> Result<(), BootPrivateHandoffOwnerError> {
        if !matches!(
            self.locals.get(index),
            Some(Some(BootPrivateLocalState::Unpublished(_)))
        ) {
            return Err(BootPrivateHandoffOwnerError::Conflict);
        }
        let Some(BootPrivateLocalState::Unpublished(local)) = self.locals[index].take() else {
            unreachable!("checked unpublished local under decision-hart serialization");
        };
        self.locals[index] = Some(BootPrivateLocalState::Quarantined);
        let workspace = local.kernel.workspace();
        let source = self
            .source
            .aperture_backing_for(workspace)
            .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
        let control = local
            .page
            .mapping_backing()
            .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
        let handoff = crate::boot_kernel::prepare_kernel_handoff(
            local.kernel,
            source,
            control,
            local.resident,
            &mut self.source,
        )
        .map_err(|_| BootPrivateHandoffOwnerError::KernelExecution)?;
        let published = BootPrivateLocalHandoff::publish(
            local.page,
            &self.source,
            handoff,
            local.resident_ledger,
            workspace,
            self.resource_operation_floor,
        )?;
        self.locals[index] = Some(BootPrivateLocalState::Published(published));
        Ok(())
    }

    fn parts_mut(
        &mut self,
        workspace: WorkspaceResourceIdentity,
        root: usize,
    ) -> Result<
        (
            &mut BootPrivateLocalHandoff,
            &mut BootSourceLeaseAuthority,
            &mut Option<BootPrivateLocalState>,
        ),
        BootPrivateHandoffOwnerError,
    > {
        if workspace.generation() != shared::boot_kernel::QEMU_VIRT_BOOT_WORKSPACE_GENERATION {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        }
        if workspace.slot() as usize >= self.locals.len() {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        }
        let (system, normal) = self.locals.split_at_mut(1);
        let (selected, peer) = if workspace.slot() == 0 {
            (&mut system[0], &mut normal[0])
        } else {
            (&mut normal[0], &mut system[0])
        };
        let Some(BootPrivateLocalState::Published(local)) = selected else {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        };
        local.validate_trap_provenance(workspace, root, &self.source)?;
        Ok((local, &mut self.source, peer))
    }

    /// The NORMAL writer is stopped at this exact trap. Its frame is retained in the unmapped
    /// portion of its existing control lease until SYSTEM takes it at its own trap boundary.
    #[cfg(feature = "c4-memory-import")]
    fn submit_channel_request(
        &mut self,
        workspace: WorkspaceResourceIdentity,
        root: usize,
        frame: NonNull<BootKernelTrapFrame>,
        bytes: usize,
    ) -> Result<(), BootPrivateHandoffOwnerError> {
        use shared::local_workspace_channel::Request;
        if workspace.slot() != 1 {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        }
        if self.pending_channel_bytes.is_some() {
            return Err(BootPrivateHandoffOwnerError::Conflict);
        }
        let last_sequence = self.last_channel_sequence[1];
        let (normal, source, peer) = self.parts_mut(workspace, root)?;
        if !normal.kernel.matches_trap_frame(frame) {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        }
        let Some(BootPrivateLocalState::Published(system)) = peer else {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        };
        let mut binding = prepare_local_channel_pair(
            normal.channel_member(source)?,
            system.channel_member(source)?,
        )?;
        binding.peer_exports = system.channel_exports;
        binding
            .validate()
            .map_err(|_| BootPrivateHandoffOwnerError::InvalidProvenance)?;
        // SAFETY: exact current trap stopped NORMAL's sole TX writer. Both guest mappings omit
        // the tail; the owner does not resume NORMAL during this call.
        unsafe { normal.page.stage_channel_tx(bytes) }
            .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
        let valid = unsafe {
            normal.page.with_staged_channel_frame(bytes, |snapshot| {
                let request = Request::decode(snapshot)
                    .map_err(|_| BootPrivateHandoffOwnerError::InvalidRequest)?;
                let export = binding
                    .peer_exports
                    .iter()
                    .flatten()
                    .find(|export| {
                        export.export_id == request.binding.export_id
                            && export.export_generation == request.binding.export_generation
                    })
                    .ok_or(BootPrivateHandoffOwnerError::InvalidRequest)?;
                if request.binding.machine_epoch != binding.machine_epoch
                    || request.binding.channel_generation != binding.channel_generation
                    || request.binding.source != binding.local
                    || request.binding.destination != binding.peer
                    || request.interface_id != export.interface_id
                    || request.interface_revision != export.interface_revision
                    || request.binding.sequence <= last_sequence
                {
                    return Err(BootPrivateHandoffOwnerError::InvalidRequest);
                }
                Ok(request.binding.sequence)
            })
        }
        .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
        let sequence = match valid {
            Ok(sequence) => sequence,
            Err(error) => {
                normal
                    .page
                    .clear_staged_channel_frame()
                    .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
                return Err(error);
            }
        };
        self.last_channel_sequence[1] = sequence;
        self.pending_channel_bytes = Some(bytes);
        Ok(())
    }

    /// SYSTEM's current trap stops its RX reader. The pending frame stays in the original
    /// NORMAL lease through the final terminal acknowledgement.
    #[cfg(feature = "c4-memory-import")]
    fn receive_channel_request(
        &mut self,
        workspace: WorkspaceResourceIdentity,
        root: usize,
        frame: NonNull<BootKernelTrapFrame>,
    ) -> Result<usize, BootPrivateHandoffOwnerError> {
        if workspace.slot() != 0 {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        }
        if self.user_admission_pending { return Ok(0); }
        let pending = self.pending_channel_bytes;
        let delivered = self.channel_delivered;
        let (system, source, peer) = self.parts_mut(workspace, root)?;
        if !system.kernel.matches_trap_frame(frame) {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        }
        let Some(bytes) = pending else {
            return Ok(0);
        };
        if delivered {
            return Ok(bytes);
        }
        let Some(BootPrivateLocalState::Published(normal)) = peer else {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        };
        prepare_local_channel_pair(
            system.channel_member(source)?,
            normal.channel_member(source)?,
        )?;
        // SAFETY: SYSTEM is stopped at its exact frame, NORMAL is not executing on the sole
        // decision hart, and the pending owner keeps its unmapped private tail live.
        unsafe {
            normal.page.with_staged_channel_frame(bytes, |staged| {
                system.page.write_channel_rx_from(staged)
            })
        }
        .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?
        .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
        self.channel_delivered = true;
        Ok(bytes)
    }

    /// SYSTEM confirms request receipt; both copies remain readable until terminal ACK.
    #[cfg(feature = "c4-memory-import")]
    fn acknowledge_channel_request(
        &mut self,
        workspace: WorkspaceResourceIdentity,
        root: usize,
        frame: NonNull<BootKernelTrapFrame>,
    ) -> Result<(), BootPrivateHandoffOwnerError> {
        if workspace.slot() != 0 || !self.channel_delivered || self.channel_request_acked {
            return Err(BootPrivateHandoffOwnerError::InvalidRequest);
        }
        let request_bytes = self.pending_channel_bytes.ok_or(BootPrivateHandoffOwnerError::InvalidRequest)?;
        let (system, source, peer) = self.parts_mut(workspace, root)?;
        if !system.kernel.matches_trap_frame(frame) {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        }
        let Some(BootPrivateLocalState::Published(normal)) = peer else {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        };
        let pair = prepare_local_channel_pair(normal.channel_member(source)?, system.channel_member(source)?)?;
        retained_channel_request_matches(normal, request_bytes, pair)?;
        // Keep both the receiver's read-only RX and the source's private snapshot until
        // terminal ACK. The provider can re-read the original request for terminal encoding;
        // the original single-in-flight owner prevents another request from replacing it.
        self.channel_request_acked = true;
        Ok(())
    }

    /// SYSTEM stages the sole terminal against the still-retained original request. A failed
    /// validation erases only the new stage; NORMAL's request remains pending for a valid result.
    #[cfg(feature = "c4-memory-import")]
    fn submit_channel_terminal(
        &mut self,
        workspace: WorkspaceResourceIdentity,
        root: usize,
        frame: NonNull<BootKernelTrapFrame>,
        bytes: usize,
    ) -> Result<(), BootPrivateHandoffOwnerError> {
        use shared::local_workspace_channel::Request;
        if workspace.slot() != 0 || !self.channel_request_acked {
            return Err(BootPrivateHandoffOwnerError::InvalidRequest);
        }
        if self.pending_terminal_bytes.is_some() {
            return Err(BootPrivateHandoffOwnerError::Conflict);
        }
        let request_bytes = self.pending_channel_bytes.ok_or(BootPrivateHandoffOwnerError::InvalidRequest)?;
        let progress = self.channel_source_progress;
        let (system, source, peer) = self.parts_mut(workspace, root)?;
        if !system.kernel.matches_trap_frame(frame) {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        }
        let Some(BootPrivateLocalState::Published(normal)) = peer else {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        };
        let pair = prepare_local_channel_pair(normal.channel_member(source)?, system.channel_member(source)?)?;
        retained_channel_request_matches(normal, request_bytes, pair)?;
        // The stopped SYSTEM owns TX. Both staged tails are private to this exact HS owner.
        unsafe { system.page.stage_channel_tx(bytes) }
            .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
        let valid = unsafe {
            normal.page.with_staged_channel_frame(request_bytes, |request_frame| {
                let request = Request::decode(request_frame)
                    .map_err(|_| BootPrivateHandoffOwnerError::InvalidRequest)?;
                system.page.with_staged_channel_frame(bytes, |terminal_frame| {
                    validate_channel_response(terminal_frame, &request, progress).map(|_| ())
                })
                .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?
            })
        }
        .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
        if let Err(error) = valid {
            system.page.clear_staged_channel_frame()
                .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
            return Err(error);
        }
        self.pending_terminal_bytes = Some(bytes);
        Ok(())
    }

    #[cfg(feature = "c4-memory-import")]
    fn receive_channel_terminal(
        &mut self,
        workspace: WorkspaceResourceIdentity,
        root: usize,
        frame: NonNull<BootKernelTrapFrame>,
    ) -> Result<usize, BootPrivateHandoffOwnerError> {
        if workspace.slot() != 1 {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        }
        let pending = self.pending_terminal_bytes;
        let delivered = self.terminal_delivered;
        let request_bytes = self.pending_channel_bytes;
        let (normal, source, peer) = self.parts_mut(workspace, root)?;
        if !normal.kernel.matches_trap_frame(frame) {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        }
        let Some(bytes) = pending else { return Ok(0); };
        if delivered { return Ok(bytes); }
        let Some(BootPrivateLocalState::Published(system)) = peer else {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        };
        let pair = prepare_local_channel_pair(normal.channel_member(source)?, system.channel_member(source)?)?;
        retained_channel_request_matches(normal, request_bytes.ok_or(BootPrivateHandoffOwnerError::InvalidRequest)?, pair)?;
        // NORMAL is stopped at its exact frame; SYSTEM's private stage remains stable until ACK.
        unsafe {
            system.page.with_staged_channel_frame(bytes, |staged| {
                normal.page.write_channel_rx_from(staged)
            })
        }
        .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?
        .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
        self.terminal_delivered = true;
        Ok(bytes)
    }

    #[cfg(feature = "c4-memory-import")]
    fn acknowledge_channel_terminal(
        &mut self,
        workspace: WorkspaceResourceIdentity,
        root: usize,
        frame: NonNull<BootKernelTrapFrame>,
    ) -> Result<(), BootPrivateHandoffOwnerError> {
        if workspace.slot() != 1 || !self.terminal_delivered {
            return Err(BootPrivateHandoffOwnerError::InvalidRequest);
        }
        let request_bytes = self.pending_channel_bytes.ok_or(BootPrivateHandoffOwnerError::InvalidRequest)?;
        let response_bytes = self.pending_terminal_bytes.ok_or(BootPrivateHandoffOwnerError::InvalidRequest)?;
        let progress = self.channel_source_progress;
        let (normal, source, peer) = self.parts_mut(workspace, root)?;
        if !normal.kernel.matches_trap_frame(frame) {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        }
        let Some(BootPrivateLocalState::Published(system)) = peer else {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        };
        let pair = prepare_local_channel_pair(normal.channel_member(source)?, system.channel_member(source)?)?;
        retained_channel_request_matches(normal, request_bytes, pair)?;
        let next = unsafe {
            normal.page.with_staged_channel_frame(request_bytes, |request_frame| {
                let request = shared::local_workspace_channel::Request::decode(request_frame)
                    .map_err(|_| BootPrivateHandoffOwnerError::InvalidRequest)?;
                system.page.with_staged_channel_frame(response_bytes, |response_frame| {
                    validate_channel_response(response_frame, &request, progress)
                }).map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?
            })
        }.map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)??;
        normal.page.preflight_channel_cleanup()
            .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
        system.page.preflight_channel_cleanup()
            .map_err(|_| BootPrivateHandoffOwnerError::InvalidBacking)?;
        // Both exact live leases and complete regions were checked before the first store.
        normal.page.write_channel_rx_from(&[])
            .expect("preflighted NORMAL RX cleanup");
        if next.is_none() {
            // A scalar terminal or the final Source block retires the complete request. A
            // middle-block ACK preserves both request copies and its original sequence.
            system.page.write_channel_rx_from(&[])
                .expect("preflighted SYSTEM RX cleanup");
            normal.page.clear_staged_channel_frame()
                .expect("preflighted NORMAL private cleanup");
        }
        system.page.clear_staged_channel_frame()
            .expect("preflighted SYSTEM private cleanup");
        if next.is_none() {
            self.pending_channel_bytes = None;
            self.channel_delivered = false;
            self.channel_request_acked = false;
        }
        self.channel_source_progress = next;
        self.pending_terminal_bytes = None;
        self.terminal_delivered = false;
        Ok(())
    }

    /// Reverse one-shot in the original single-in-flight channel. The source is the stopped
    /// SYSTEM kernel; public Native bytes never reach this private doorbell directly.
    #[cfg(feature = "c4-memory-import")]
    fn submit_user_admission(&mut self, workspace: WorkspaceResourceIdentity, root: usize,
        frame: NonNull<BootKernelTrapFrame>, bytes: usize) -> Result<(), BootPrivateHandoffOwnerError> {
        use shared::local_workspace_channel::user_admission::{UserAdmission, FRAME_BYTES};
        if workspace.slot()!=0 || bytes!=FRAME_BYTES { return Err(BootPrivateHandoffOwnerError::InvalidProvenance); }
        if self.pending_channel_bytes.is_some() { return Err(BootPrivateHandoffOwnerError::Conflict); }
        let last=self.last_channel_sequence[0];
        let (system,source,peer)=self.parts_mut(workspace,root)?;
        if !system.kernel.matches_trap_frame(frame) { return Err(BootPrivateHandoffOwnerError::InvalidProvenance); }
        let Some(BootPrivateLocalState::Published(normal))=peer else { return Err(BootPrivateHandoffOwnerError::InvalidProvenance); };
        let pair=prepare_local_channel_pair(system.channel_member(source)?,normal.channel_member(source)?)?;
        unsafe { system.page.stage_channel_tx(bytes) }.map_err(|_|BootPrivateHandoffOwnerError::InvalidBacking)?;
        let valid=unsafe { system.page.with_staged_channel_frame(bytes,|data| {
            let admission=UserAdmission::decode(data).and_then(|value|value.require_pair(pair,false))
                .map_err(|_|BootPrivateHandoffOwnerError::InvalidRequest)?;
            if admission.binding.sequence<=last { return Err(BootPrivateHandoffOwnerError::InvalidRequest); }
            Ok(admission.binding.sequence)
        }) }.map_err(|_|BootPrivateHandoffOwnerError::InvalidBacking)?;
        let sequence=match valid { Ok(value)=>value,Err(error)=> {
            system.page.clear_staged_channel_frame().map_err(|_|BootPrivateHandoffOwnerError::InvalidBacking)?;
            return Err(error);
        }};
        self.last_channel_sequence[0]=sequence;
        self.pending_channel_bytes=Some(bytes);
        self.user_admission_pending=true;
        Ok(())
    }

    /// Staging owns capacity but remains invisible until the source has revoked the retained
    /// admission. A physical timer switch between these two doorbells cannot expose authority.
    #[cfg(feature = "c4-memory-import")]
    fn commit_user_admission(&mut self, workspace: WorkspaceResourceIdentity, root: usize,
        frame: NonNull<BootKernelTrapFrame>) -> Result<(),BootPrivateHandoffOwnerError> {
        if workspace.slot()!=0 || !self.user_admission_pending || self.channel_request_acked {
            return Err(BootPrivateHandoffOwnerError::InvalidRequest);
        }
        let bytes=self.pending_channel_bytes.ok_or(BootPrivateHandoffOwnerError::InvalidRequest)?;
        let (system,source,peer)=self.parts_mut(workspace,root)?;
        if !system.kernel.matches_trap_frame(frame) { return Err(BootPrivateHandoffOwnerError::InvalidProvenance); }
        let Some(BootPrivateLocalState::Published(normal))=peer else { return Err(BootPrivateHandoffOwnerError::InvalidProvenance); };
        let pair=prepare_local_channel_pair(system.channel_member(source)?,normal.channel_member(source)?)?;
        unsafe { system.page.with_staged_channel_frame(bytes,|data| {
            shared::local_workspace_channel::user_admission::UserAdmission::decode(data)
                .and_then(|value|value.require_pair(pair,false)).map_err(|_|BootPrivateHandoffOwnerError::InvalidRequest)
        }) }.map_err(|_|BootPrivateHandoffOwnerError::InvalidBacking)??;
        self.channel_request_acked=true;
        Ok(())
    }

    #[cfg(feature = "c4-memory-import")]
    fn receive_user_admission(&mut self, workspace: WorkspaceResourceIdentity, root: usize,
        frame: NonNull<BootKernelTrapFrame>) -> Result<usize,BootPrivateHandoffOwnerError> {
        if workspace.slot()!=1 { return Err(BootPrivateHandoffOwnerError::InvalidProvenance); }
        if !self.user_admission_pending || !self.channel_request_acked { return Ok(0); }
        let bytes=self.pending_channel_bytes.ok_or(BootPrivateHandoffOwnerError::InvalidRequest)?;
        let delivered=self.channel_delivered;
        let (normal,source,peer)=self.parts_mut(workspace,root)?;
        if !normal.kernel.matches_trap_frame(frame) { return Err(BootPrivateHandoffOwnerError::InvalidProvenance); }
        let Some(BootPrivateLocalState::Published(system))=peer else { return Err(BootPrivateHandoffOwnerError::InvalidProvenance); };
        let pair=prepare_local_channel_pair(normal.channel_member(source)?,system.channel_member(source)?)?;
        unsafe { system.page.with_staged_channel_frame(bytes,|data| {
            shared::local_workspace_channel::user_admission::UserAdmission::decode(data)
                .and_then(|value|value.require_pair(pair,true)).map_err(|_|BootPrivateHandoffOwnerError::InvalidRequest)?;
            if !delivered { normal.page.write_channel_rx_from(data).map_err(|_|BootPrivateHandoffOwnerError::InvalidBacking)?; }
            Ok(())
        }) }.map_err(|_|BootPrivateHandoffOwnerError::InvalidBacking)??;
        self.channel_delivered=true;
        Ok(bytes)
    }

    #[cfg(feature = "c4-memory-import")]
    fn acknowledge_user_admission(&mut self, workspace: WorkspaceResourceIdentity, root: usize,
        frame: NonNull<BootKernelTrapFrame>) -> Result<(),BootPrivateHandoffOwnerError> {
        if workspace.slot()!=1 || !self.user_admission_pending || !self.channel_delivered {
            return Err(BootPrivateHandoffOwnerError::InvalidRequest);
        }
        // Revalidates the retained pair and exact staged message before releasing either copy.
        self.receive_user_admission(workspace,root,frame)?;
        let (normal,_,peer)=self.parts_mut(workspace,root)?;
        let Some(BootPrivateLocalState::Published(system))=peer else { return Err(BootPrivateHandoffOwnerError::InvalidProvenance); };
        normal.page.preflight_channel_cleanup().map_err(|_|BootPrivateHandoffOwnerError::InvalidBacking)?;
        system.page.preflight_channel_cleanup().map_err(|_|BootPrivateHandoffOwnerError::InvalidBacking)?;
        normal.page.write_channel_rx_from(&[]).expect("preflighted admission RX");
        system.page.clear_staged_channel_frame().expect("preflighted admission stage");
        self.pending_channel_bytes=None; self.channel_delivered=false; self.user_admission_pending=false;
        self.channel_request_acked=false;
        Ok(())
    }

    fn trap_local(
        &self,
        workspace: WorkspaceResourceIdentity,
        root: usize,
    ) -> Result<&BootPrivateLocalHandoff, BootPrivateHandoffOwnerError> {
        if workspace.generation() != shared::boot_kernel::QEMU_VIRT_BOOT_WORKSPACE_GENERATION {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        }
        let Some(Some(BootPrivateLocalState::Published(local))) =
            self.locals.get(workspace.slot() as usize)
        else {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        };
        local.validate_trap_provenance(workspace, root, &self.source)?;
        Ok(local)
    }

    pub(crate) fn commit_formal_kernel_entry(
        &mut self,
    ) -> Result<NonNull<BootKernelTrapFrame>, BootPrivateHandoffOwnerError> {
        let Some(BootPrivateLocalState::Published(local)) = self.locals[0].as_mut() else {
            return Err(BootPrivateHandoffOwnerError::Conflict);
        };
        local.commit_formal_kernel_entry()
    }

    fn activate_normal_after_exchange(
        &mut self,
        workspace: WorkspaceResourceIdentity,
        root: usize,
        frame: NonNull<BootKernelTrapFrame>,
        host_continuation: FormalHostContinuation,
    ) -> Result<Option<NonNull<BootKernelTrapFrame>>, BootPrivateHandoffOwnerError> {
        if workspace.slot() != 0 {
            return Ok(None);
        }
        let (system, source, peer) = self.parts_mut(workspace, root)?;
        if !system.kernel.matches_trap_frame(frame) {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        }
        if !matches!(peer, Some(BootPrivateLocalState::Unpublished(_)))
            || !matches!(system.session.state, BootPrivateSessionState::Frozen(_))
        {
            return Ok(None);
        }
        system.validate_memory_frozen(workspace, root, source)?;
        self.publish_local(1)?;
        let Some(BootPrivateLocalState::Published(normal)) = self.locals[1].as_mut() else {
            unreachable!("normal publication committed under decision-hart serialization");
        };
        let normal_frame = normal.commit_formal_kernel_entry()?;
        normal.kernel.install_host_continuation(host_continuation);
        Ok(Some(normal_frame))
    }

    fn commit_timer(
        &mut self,
        workspace: WorkspaceResourceIdentity,
        root: usize,
        frame: NonNull<BootKernelTrapFrame>,
        plan: FormalTimerPlan,
        now: usize,
    ) -> Result<(usize, NonNull<BootKernelTrapFrame>), BootPrivateHandoffOwnerError> {
        // Check the original aperture/source/execution owners and the exact embedded frame
        // before mutating either local. A copied workspace/root tuple is not a stopped frame.
        let (local, _, _) = self.parts_mut(workspace, root)?;
        if !local.kernel.matches_trap_frame(frame) {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        }
        if matches!(plan, FormalTimerPlan::Time { .. }) {
            local.kernel.commit_time(plan);
        }

        let mut next_deadline = usize::MAX;
        for slot in &mut self.locals {
            if let Some(BootPrivateLocalState::Published(local)) = slot {
                if plan == FormalTimerPlan::Stip {
                    // A physical STIP may belong to a stopped peer. Mark only local timers
                    // actually due; never inject VSTIP merely into the interrupted VM.
                    local.kernel.expire_timer(now);
                }
                next_deadline = next_deadline.min(local.kernel.timer_deadline());
            }
        }
        let other_slot = 1 - workspace.slot() as usize;
        if let Some(BootPrivateLocalState::Published(other)) = self.locals[other_slot].as_mut() {
            let receipt = other.kernel.receipt();
            other.validate_trap_provenance(
                receipt.workspace(),
                receipt.hgatp_root(),
                &self.source,
            )?;
            if let Some(resume) = other.kernel.entered_trap_frame() {
                // The formal kernel arms finite TIME only from resumable idle. A future
                // timer without a pending interrupt needs no CPU turn before that deadline.
                let peer_waiting = other.kernel.timer_deadline() != usize::MAX
                    && other.kernel.timer_deadline() > now
                    && !other.kernel.has_pending_interrupt();
                if !peer_waiting {
                    next_deadline = next_deadline.min(
                        crate::csr::read_time().saturating_add(BOOT_LOCAL_TIME_SLICE_TICKS),
                    );
                }
                // Acknowledge in place so this kernel can consume its wake batch. The physical
                // slice still returns to the peer, including when both virtual timers expired.
                let resume = if peer_waiting
                    || matches!(plan, FormalTimerPlan::Time { deadline: usize::MAX, .. }) {
                    frame
                } else {
                    resume
                };
                return Ok((next_deadline, resume));
            }
        }
        Ok((next_deadline, frame))
    }
}

#[cfg(target_arch = "riscv64")]
struct BootPrivateHandoffOwnerCell {
    owner: core::cell::UnsafeCell<core::mem::MaybeUninit<BootPrivateHandoffOwner>>,
    installed: core::cell::UnsafeCell<bool>,
}

#[cfg(target_arch = "riscv64")]
// SAFETY: installation, entry and every exchange are restricted to the init/decision hart.
unsafe impl Sync for BootPrivateHandoffOwnerCell {}

#[cfg(target_arch = "riscv64")]
static BOOT_PRIVATE_HANDOFF_OWNER: BootPrivateHandoffOwnerCell = BootPrivateHandoffOwnerCell {
    owner: core::cell::UnsafeCell::new(core::mem::MaybeUninit::uninit()),
    installed: core::cell::UnsafeCell::new(false),
};

#[cfg(target_arch = "riscv64")]
fn installed_owner_mut() -> Option<&'static mut BootPrivateHandoffOwner> {
    // SAFETY: all callers have already gated the serialized decision hart. No reference to the
    // uninitialized value escapes before the one-shot installed flag is set.
    unsafe {
        (*BOOT_PRIVATE_HANDOFF_OWNER.installed.get())
            .then(|| (&mut *BOOT_PRIVATE_HANDOFF_OWNER.owner.get()).assume_init_mut())
    }
}

#[cfg(target_arch = "riscv64")]
fn installed_owner() -> Option<&'static BootPrivateHandoffOwner> {
    unsafe {
        (*BOOT_PRIVATE_HANDOFF_OWNER.installed.get())
            .then(|| (&*BOOT_PRIVATE_HANDOFF_OWNER.owner.get()).assume_init_ref())
    }
}

/// Consume the one formal-entry transition from the installed composite owner. The returned state
/// is derived from the execution record; callers cannot provide pc, sp, VMID or virtual-hart data.
#[cfg(target_arch = "riscv64")]
pub(crate) fn enter_formal_kernel(within_attempt_deadline: impl Fn() -> bool) -> ! {
    if crate::context::this_hart() != crate::mp::init_hart_id() {
        crate::console::halt();
    }
    // SAFETY: the decision hart is the sole owner and formal entry is a one-shot record state.
    let owner = installed_owner_mut().unwrap_or_else(|| crate::console::halt());
    if !within_attempt_deadline() {
        crate::console::halt();
    }
    owner
        .publish_local(0)
        .unwrap_or_else(|_| crate::console::halt());
    if !within_attempt_deadline() {
        crate::console::halt();
    }
    let frame = owner
        .commit_formal_kernel_entry()
        .unwrap_or_else(|_| crate::console::halt());
    // SAFETY: the one-shot transition above initialized the record-embedded frame and terminally
    // marked the execution record Entered before any guest instruction can retire.
    unsafe { crate::boot_kernel::enter_formal_kernel(frame) }
}

/// Formal private doorbell endpoint for the future C3 boot-workspace trap. The legacy
/// `GuestContext` dispatcher is intentionally not a caller: workspace and hgatp must come from the
/// new stopped boot-workspace execution fact, never from a register payload.
fn validate_exchange_doorbell(
    function: u64,
    arguments: [u64; 6],
) -> Result<BootPrivateHandoffFunction, BootPrivateHandoffOwnerError> {
    let function = BootPrivateHandoffFunction::from_raw(function)
        .ok_or(BootPrivateHandoffOwnerError::InvalidRequest)?;
    let arguments_valid = match function {
        BootPrivateHandoffFunction::UserAdmissionSubmit => {
            arguments[0] == shared::local_workspace_channel::user_admission::FRAME_BYTES as u64
                && arguments[1..].iter().all(|word| *word == 0)
        }
        BootPrivateHandoffFunction::LocalWorkspaceChannelSubmit => {
            arguments[0] >= shared::local_workspace_channel::HEADER_BYTES as u64
                && arguments[0] <= shared::local_workspace_channel::MAX_REQUEST_BYTES as u64
                && arguments[1..].iter().all(|word| *word == 0)
        }
        BootPrivateHandoffFunction::LocalWorkspaceTerminalSubmit => {
            arguments[0] >= shared::local_workspace_channel::terminal::HEADER_BYTES as u64
                && arguments[0] <= shared::local_workspace_channel::MAX_REQUEST_BYTES as u64
                && arguments[1..].iter().all(|word| *word == 0)
        }
        _ => arguments == [0; 6],
    };
    if !arguments_valid
        || (matches!(
            function,
            BootPrivateHandoffFunction::WorkspaceMemoryExchange
                | BootPrivateHandoffFunction::LocalWorkspaceChannelBinding
                | BootPrivateHandoffFunction::LocalWorkspaceChannelSubmit
                | BootPrivateHandoffFunction::LocalWorkspaceChannelReceive
                | BootPrivateHandoffFunction::LocalWorkspaceChannelAcknowledge
                | BootPrivateHandoffFunction::LocalWorkspaceTerminalSubmit
                | BootPrivateHandoffFunction::LocalWorkspaceTerminalReceive
                | BootPrivateHandoffFunction::LocalWorkspaceTerminalAcknowledge
                | BootPrivateHandoffFunction::UserAdmissionSubmit
                | BootPrivateHandoffFunction::UserAdmissionReceive
                | BootPrivateHandoffFunction::UserAdmissionAcknowledge
                | BootPrivateHandoffFunction::UserAdmissionCommit
        ) && !cfg!(feature = "c4-memory-import"))
    {
        return Err(BootPrivateHandoffOwnerError::InvalidRequest);
    }
    Ok(function)
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
pub(crate) fn dispatch_exchange(
    function: u64,
    arguments: [u64; 6],
    workspace: WorkspaceResourceIdentity,
    hgatp_root: usize,
    frame: NonNull<BootKernelTrapFrame>,
) -> Result<[u64; 6], BootPrivateHandoffOwnerError> {
    if crate::context::this_hart() != crate::mp::init_hart_id() {
        return Err(BootPrivateHandoffOwnerError::WrongHart);
    }
    let function = validate_exchange_doorbell(function, arguments)?;
    // SAFETY: same decision-hart serialization as installation. `exchange` does not return until
    // the complete response page is release-published.
    let owner = installed_owner_mut().ok_or(BootPrivateHandoffOwnerError::Conflict)?;
    #[cfg(feature = "c4-memory-import")]
    match function {
        BootPrivateHandoffFunction::UserAdmissionSubmit => {
            match owner.submit_user_admission(workspace,hgatp_root,frame,arguments[0] as usize) {
                Ok(())=>return Ok([0;6]),
                Err(BootPrivateHandoffOwnerError::Conflict)=>return Ok([shared::kernel_abi::KernelStatus::WouldBlock as u64,0,0,0,0,0]),
                Err(error)=>return Err(error),
            }
        }
        BootPrivateHandoffFunction::UserAdmissionCommit => {
            owner.commit_user_admission(workspace,hgatp_root,frame)?; return Ok([0;6]);
        }
        BootPrivateHandoffFunction::UserAdmissionReceive => {
            let bytes=owner.receive_user_admission(workspace,hgatp_root,frame)?;
            return Ok([bytes as u64,0,0,0,0,0]);
        }
        BootPrivateHandoffFunction::UserAdmissionAcknowledge => {
            owner.acknowledge_user_admission(workspace,hgatp_root,frame)?; return Ok([0;6]);
        }
        BootPrivateHandoffFunction::LocalWorkspaceChannelSubmit => {
            match owner.submit_channel_request(workspace, hgatp_root, frame, arguments[0] as usize)
            {
                Ok(()) => {}
                Err(BootPrivateHandoffOwnerError::Conflict) => {
                    return Ok([
                        shared::kernel_abi::KernelStatus::WouldBlock as u64,
                        0,
                        0,
                        0,
                        0,
                        0,
                    ]);
                }
                Err(error) => return Err(error),
            }
            return Ok([0; 6]);
        }
        BootPrivateHandoffFunction::LocalWorkspaceChannelReceive => {
            let bytes = owner.receive_channel_request(workspace, hgatp_root, frame)?;
            return Ok([bytes as u64, 0, 0, 0, 0, 0]);
        }
        BootPrivateHandoffFunction::LocalWorkspaceChannelAcknowledge => {
            owner.acknowledge_channel_request(workspace, hgatp_root, frame)?;
            return Ok([0; 6]);
        }
        BootPrivateHandoffFunction::LocalWorkspaceTerminalSubmit => {
            match owner.submit_channel_terminal(workspace, hgatp_root, frame, arguments[0] as usize) {
                Ok(()) => {}
                Err(BootPrivateHandoffOwnerError::Conflict) => {
                    return Ok([shared::kernel_abi::KernelStatus::WouldBlock as u64, 0, 0, 0, 0, 0]);
                }
                Err(error) => return Err(error),
            }
            return Ok([0; 6]);
        }
        BootPrivateHandoffFunction::LocalWorkspaceTerminalReceive => {
            let bytes = owner.receive_channel_terminal(workspace, hgatp_root, frame)?;
            return Ok([bytes as u64, 0, 0, 0, 0, 0]);
        }
        BootPrivateHandoffFunction::LocalWorkspaceTerminalAcknowledge => {
            owner.acknowledge_channel_terminal(workspace, hgatp_root, frame)?;
            return Ok([0; 6]);
        }
        _ => {}
    }
    let (local, source, peer) = owner.parts_mut(workspace, hgatp_root)?;
    match function {
        BootPrivateHandoffFunction::Exchange => {
            local.exchange(workspace, hgatp_root, source, peer)?
        }
        BootPrivateHandoffFunction::ResidentExchange => {
            local.resident_exchange(workspace, hgatp_root, source)?
        }
        BootPrivateHandoffFunction::WorkspaceMemoryExchange => {
            #[cfg(feature = "c4-memory-import")]
            local.workspace_memory_exchange(workspace, hgatp_root, source)?;
            #[cfg(not(feature = "c4-memory-import"))]
            return Err(BootPrivateHandoffOwnerError::InvalidRequest);
        }
        BootPrivateHandoffFunction::LocalWorkspaceChannelBinding => {
            #[cfg(feature = "c4-memory-import")]
            local.local_workspace_channel_binding(source, peer)?;
            #[cfg(not(feature = "c4-memory-import"))]
            return Err(BootPrivateHandoffOwnerError::InvalidRequest);
        }
        BootPrivateHandoffFunction::LocalWorkspaceChannelSubmit
        | BootPrivateHandoffFunction::LocalWorkspaceChannelReceive
        | BootPrivateHandoffFunction::LocalWorkspaceChannelAcknowledge
        | BootPrivateHandoffFunction::LocalWorkspaceTerminalSubmit
        | BootPrivateHandoffFunction::LocalWorkspaceTerminalReceive
        | BootPrivateHandoffFunction::LocalWorkspaceTerminalAcknowledge
        | BootPrivateHandoffFunction::UserAdmissionSubmit
        | BootPrivateHandoffFunction::UserAdmissionReceive
        | BootPrivateHandoffFunction::UserAdmissionAcknowledge
        | BootPrivateHandoffFunction::UserAdmissionCommit => {
            return Err(BootPrivateHandoffOwnerError::InvalidRequest);
        }
    }
    Ok([0; 6])
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
pub(crate) fn activate_normal_after_exchange(
    workspace: WorkspaceResourceIdentity,
    root: usize,
    frame: NonNull<BootKernelTrapFrame>,
    host_continuation: FormalHostContinuation,
) -> Result<Option<NonNull<BootKernelTrapFrame>>, BootPrivateHandoffOwnerError> {
    if crate::context::this_hart() != crate::mp::init_hart_id() {
        return Err(BootPrivateHandoffOwnerError::WrongHart);
    }
    let owner = installed_owner_mut().ok_or(BootPrivateHandoffOwnerError::Conflict)?;
    owner.activate_normal_after_exchange(workspace, root, frame, host_continuation)
}

/// The submitting trap has committed its reply before yielding the decision hart. A pending
/// software interrupt makes the peer re-poll the protected channel when it enters idle.
#[cfg(all(target_arch = "riscv64", feature = "c4-memory-import"))]
pub(crate) fn handoff_channel_peer(
    workspace: WorkspaceResourceIdentity,
    root: usize,
    frame: NonNull<BootKernelTrapFrame>,
) -> Result<NonNull<BootKernelTrapFrame>, BootPrivateHandoffOwnerError> {
    let owner = installed_owner_mut().ok_or(BootPrivateHandoffOwnerError::Conflict)?;
    let (local, source, peer) = owner.parts_mut(workspace, root)?;
    if !local.kernel.matches_trap_frame(frame) {
        return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
    }
    let Some(BootPrivateLocalState::Published(peer)) = peer else {
        return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
    };
    let receipt = peer.kernel.receipt();
    peer.validate_trap_provenance(receipt.workspace(), receipt.hgatp_root(), source)?;
    peer.kernel.mark_channel_interrupt()
        .map_err(|_| BootPrivateHandoffOwnerError::KernelExecution)
}

/// Formal Device endpoint. Unlike the legacy router, this path reaches the Device G-stage backend
/// only through the installed boot-generation composite and its record-derived provenance.
#[cfg(target_arch = "riscv64")]
pub(crate) fn dispatch_device(
    function: u64,
    arguments: [u64; 6],
    workspace: WorkspaceResourceIdentity,
    hgatp_root: usize,
) -> Result<[u64; 8], BootPrivateHandoffOwnerError> {
    if crate::context::this_hart() != crate::mp::init_hart_id() {
        return Err(BootPrivateHandoffOwnerError::WrongHart);
    }
    // SAFETY: the exact provenance gate below and decision-hart serialization are shared with
    // private source handoff; no second G-stage/table owner can be installed.
    let owner = installed_owner_mut().ok_or(BootPrivateHandoffOwnerError::Conflict)?;
    let (local, source, _) = owner.parts_mut(workspace, hgatp_root)?;
    local.device_gateway(function, arguments, workspace, hgatp_root, source)
}

/// Standard VS RFENCE through the entered generation's immutable single-vHart route.
#[cfg(target_arch = "riscv64")]
pub(crate) fn dispatch_rfence(
    function: usize,
    arguments: [usize; 6],
    workspace: WorkspaceResourceIdentity,
    hgatp_root: usize,
) -> Result<Result<usize, usize>, BootPrivateHandoffOwnerError> {
    if crate::context::this_hart() != crate::mp::init_hart_id() {
        return Err(BootPrivateHandoffOwnerError::WrongHart);
    }
    // SAFETY: the decision hart owns this record; nested HS interrupts remain disabled.
    let owner = installed_owner().ok_or(BootPrivateHandoffOwnerError::Conflict)?;
    let local = owner.trap_local(workspace, hgatp_root)?;
    let receipt = local.kernel.receipt();
    Ok(crate::mp::boot_remote_fence(
        function,
        arguments,
        receipt.entry_registers().decision_vhart() as usize,
        receipt.decision_hart() as usize,
        receipt.hgatp_value(),
    ))
}

#[cfg(target_arch = "riscv64")]
pub(crate) fn ingress_external_interrupt(
    workspace: WorkspaceResourceIdentity,
    hgatp_root: usize,
    frame: NonNull<BootKernelTrapFrame>,
) -> Result<usize, BootPrivateHandoffOwnerError> {
    if crate::context::this_hart() != crate::mp::init_hart_id() {
        return Err(BootPrivateHandoffOwnerError::WrongHart);
    }
    let owner = installed_owner_mut().ok_or(BootPrivateHandoffOwnerError::Conflict)?;
    let (local, source, peer) = owner.parts_mut(workspace, hgatp_root)?;
    if !local.kernel.matches_trap_frame(frame) {
        return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
    }
    let target = local.external_interrupt(workspace, hgatp_root, source)?;
    let receiver = if target == workspace {
        local
    } else {
        let Some(BootPrivateLocalState::Published(other)) = peer else {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        };
        let receipt = other.kernel.receipt();
        if receipt.workspace() != target {
            return Err(BootPrivateHandoffOwnerError::InvalidProvenance);
        }
        other.validate_trap_provenance(target, receipt.hgatp_root(), source)?;
        other
    };
    receiver
        .kernel
        .mark_external_interrupt()
        .map(|frame| frame.as_ptr() as usize)
        .map_err(|_| BootPrivateHandoffOwnerError::KernelExecution)
}

/// The actual stopped trap calls this with no outstanding Rust borrow of its embedded frame.
/// The original composite owner serializes both local timer records and the physical comparator.
#[cfg(target_arch = "riscv64")]
pub(crate) fn dispatch_timer(
    workspace: WorkspaceResourceIdentity,
    root: usize,
    frame: NonNull<BootKernelTrapFrame>,
    plan: FormalTimerPlan,
) -> Result<usize, BootPrivateHandoffOwnerError> {
    if crate::context::this_hart() != crate::mp::init_hart_id() {
        return Err(BootPrivateHandoffOwnerError::WrongHart);
    }
    let owner = installed_owner_mut().ok_or(BootPrivateHandoffOwnerError::Conflict)?;
    let (deadline, resume) =
        owner.commit_timer(workspace, root, frame, plan, crate::csr::read_time())?;
    crate::csr::write_stimecmp(deadline);
    Ok(resume.as_ptr() as usize)
}

fn encode_handoff_page(
    parts: BootPrivateHandoffParts,
) -> Result<[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES], BootPrivateHandoffOwnerError> {
    BootPrivateHandoffPage::new(parts)
        .and_then(BootPrivateHandoffPage::encode)
        .map_err(|_| BootPrivateHandoffOwnerError::InvalidRequest)
}

fn encoded_message_digest(bytes: &[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES]) -> [u8; 32] {
    let mut digest = [0u8; 32];
    digest.copy_from_slice(&bytes[80..112]);
    digest
}

fn validate_backings(
    source: BootSourceApertureBacking,
    control: BootHandoffControlBacking,
    resident: BootResidentArenaBacking,
) -> Result<(), BootPrivateApertureError> {
    if source.source_window_id() == 0
        || control.reservation_epoch() == 0
        || source.source_window_id() == control.reservation_epoch()
        || resident.reservation_epoch() == 0
        || resident.reservation_epoch() == source.source_window_id()
        || resident.reservation_epoch() == control.reservation_epoch()
        || source.hpa_start() % SOURCE_PAGE_BYTES != 0
        || control.hpa_start() % MEGAPAGE_BYTES != 0
        || resident.host_start() % MEGAPAGE_BYTES != 0
        || !physical_range_valid(source.hpa_start(), source.window_bytes())
        || !physical_range_valid(control.hpa_start(), control.backing_bytes())
        || !physical_range_valid(resident.host_start(), resident.backing_bytes())
        || source.window_bytes() == 0
        || source.window_bytes() % SOURCE_PAGE_BYTES != 0
        || source.window_bytes() > BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES as usize
        || source.visible_bytes() == 0
        || source.visible_bytes() > source.window_bytes()
        || control.backing_bytes() != BOOT_PRIVATE_CONTROL_BACKING_BYTES as usize
        || resident.backing_bytes() != BOOT_PRIVATE_RESIDENT_ARENA_BYTES as usize
    {
        return Err(BootPrivateApertureError::InvalidBacking);
    }
    if ranges_overlap(
        source.hpa_start(),
        source.window_bytes(),
        control.hpa_start(),
        control.backing_bytes(),
    )? || ranges_overlap(
        source.hpa_start(),
        source.window_bytes(),
        resident.host_start(),
        resident.backing_bytes(),
    )? || ranges_overlap(
        control.hpa_start(),
        control.backing_bytes(),
        resident.host_start(),
        resident.backing_bytes(),
    )? {
        return Err(BootPrivateApertureError::InvalidBacking);
    }
    Ok(())
}

fn validate_tables_empty(
    tables: &BootWorkspaceGStageTables,
) -> Result<(), BootPrivateApertureError> {
    // SAFETY: the move-only constructor proves all table spans live, exclusive and disjoint.
    unsafe {
        if tables.root.as_ptr().add(SOURCE_ROOT_INDEX).read() != 0 {
            return Err(BootPrivateApertureError::MappingConflict);
        }
        for index in 0..MID_ENTRIES {
            if tables.private_mid.as_ptr().add(index).read() != 0 {
                return Err(BootPrivateApertureError::MappingConflict);
            }
        }
        for index in 0..PRIVATE_L0_ENTRIES {
            if tables.private_l0.as_ptr().add(index).read() != 0 {
                return Err(BootPrivateApertureError::MappingConflict);
            }
        }
    }
    Ok(())
}

fn validate_table_backing_separation(
    tables: &BootWorkspaceGStageTables,
    source: BootSourceApertureBacking,
    control: BootHandoffControlBacking,
    resident: BootResidentArenaBacking,
) -> Result<(), BootPrivateApertureError> {
    if resident.workspace() != tables.workspace() {
        return Err(BootPrivateApertureError::InvalidBacking);
    }
    for (table, table_bytes) in [
        (tables.root.as_ptr() as usize, ROOT_BYTES),
        (tables.private_mid.as_ptr() as usize, TABLE_BYTES),
        (tables.private_l0.as_ptr() as usize, PRIVATE_L0_TABLE_BYTES),
    ] {
        for (backing, bytes) in [
            (source.hpa_start(), source.window_bytes()),
            (control.hpa_start(), control.backing_bytes()),
            (resident.host_start(), resident.backing_bytes()),
        ] {
            if ranges_overlap(table, table_bytes, backing, bytes)? {
                return Err(BootPrivateApertureError::InvalidTableOwnership);
            }
        }
    }
    Ok(())
}

const fn control_page_permissions(index: usize) -> usize {
    if index < CONTROL_WRITABLE_PAGE_COUNT {
        PTE_PRIVATE_RW
    } else {
        PTE_SOURCE
    }
}

fn validate_control_mapping(
    tables: &BootWorkspaceGStageTables,
    control: BootHandoffControlBacking,
) -> Result<(), BootPrivateApertureError> {
    // SAFETY: the original table target owns all 33 contiguous lower pages, including this last
    // control table. Check every slot so an unmapped HS-only byte cannot acquire a guest alias.
    unsafe {
        let lower = tables.private_l0.as_ptr().add(SOURCE_PAGE_CEILING);
        if tables.private_mid.as_ptr().add(CONTROL_MID_INDEX).read() != table_pte(lower as usize) {
            return Err(BootPrivateApertureError::MappingCorrupt);
        }
        for index in 0..MID_ENTRIES {
            let expected = if index < CONTROL_PAGE_COUNT {
                leaf_pte(
                    control.hpa_start() + index * SOURCE_PAGE_BYTES,
                    control_page_permissions(index),
                )
            } else {
                0
            };
            if lower.add(index).read() != expected {
                return Err(BootPrivateApertureError::MappingCorrupt);
            }
        }
    }
    Ok(())
}

fn validate_live_mapping(map: &BootPrivateApertureMap) -> Result<(), BootPrivateApertureError> {
    let root = map.tables.root.as_ptr();
    let mid = map.tables.private_mid.as_ptr();
    let resident = map.resident_backing()?;
    // SAFETY: the live map retains the move-only table target for the full mapping lifetime.
    unsafe {
        if root.add(SOURCE_ROOT_INDEX).read() != table_pte(mid as usize) {
            return Err(BootPrivateApertureError::MappingCorrupt);
        }
        let lower = map.tables.private_l0.as_ptr();
        let lower_count = map.source_leaf_count.div_ceil(MID_ENTRIES);
        for index in 0..SOURCE_L0_TABLE_COUNT {
            let expected = if index < lower_count {
                table_pte(lower.add(index * MID_ENTRIES) as usize)
            } else {
                0
            };
            if mid.add(SOURCE_MID_INDEX + index).read() != expected {
                return Err(BootPrivateApertureError::MappingCorrupt);
            }
        }
        for index in 0..SOURCE_PAGE_CEILING {
            let expected = if index < map.source_leaf_count {
                leaf_pte(
                    map.source.hpa_start() + index * SOURCE_PAGE_BYTES,
                    PTE_SOURCE,
                )
            } else {
                0
            };
            if lower.add(index).read() != expected {
                return Err(BootPrivateApertureError::MappingCorrupt);
            }
        }
        validate_control_mapping(&map.tables, map.control)?;
        for index in 0..RESIDENT_LEAF_COUNT {
            let host = resident.host_start() + index * MEGAPAGE_BYTES;
            if mid.add(RESIDENT_MID_INDEX + index).read() != leaf_pte(host, PTE_RESIDENT_RWX) {
                return Err(BootPrivateApertureError::MappingCorrupt);
            }
        }
        for index in (RESIDENT_MID_INDEX + RESIDENT_LEAF_COUNT)..MID_ENTRIES {
            if mid.add(index).read() != 0 {
                return Err(BootPrivateApertureError::MappingCorrupt);
            }
        }
    }
    Ok(())
}

fn validate_closed_mapping(map: &BootPrivateApertureMap) -> Result<(), BootPrivateApertureError> {
    validate_closed_boot_mapping(map)?;
    // Boot-only callers still require every runtime slot to be absent.
    for index in (RESIDENT_MID_INDEX + RESIDENT_LEAF_COUNT)..MID_ENTRIES {
        if unsafe { map.tables.private_mid.as_ptr().add(index).read() } != 0 {
            return Err(BootPrivateApertureError::MappingCorrupt);
        }
    }
    Ok(())
}

fn validate_closed_boot_mapping(
    map: &BootPrivateApertureMap,
) -> Result<(), BootPrivateApertureError> {
    let root = map.tables.root.as_ptr();
    let mid = map.tables.private_mid.as_ptr();
    let resident = map.resident_backing()?;
    // SAFETY: the map retains the move-only table target after source closure so the control-page
    // mapping remains attributable to this exact authority.
    unsafe {
        if root.add(SOURCE_ROOT_INDEX).read() != table_pte(mid as usize) {
            return Err(BootPrivateApertureError::MappingCorrupt);
        }
        for index in SOURCE_MID_INDEX..CONTROL_MID_INDEX {
            if mid.add(index).read() != 0 {
                return Err(BootPrivateApertureError::MappingCorrupt);
            }
        }
        for index in 0..SOURCE_PAGE_CEILING {
            if map.tables.private_l0.as_ptr().add(index).read() != 0 {
                return Err(BootPrivateApertureError::MappingCorrupt);
            }
        }
        validate_control_mapping(&map.tables, map.control)?;
        for index in 0..RESIDENT_LEAF_COUNT {
            let host = resident.host_start() + index * MEGAPAGE_BYTES;
            if mid.add(RESIDENT_MID_INDEX + index).read() != leaf_pte(host, PTE_RESIDENT_RWX) {
                return Err(BootPrivateApertureError::MappingCorrupt);
            }
        }
    }
    Ok(())
}

#[cfg(any(test, feature = "c4-memory-import"))]
impl BootPrivateApertureMap {
    fn matches_runtime_backings<const OPS: usize, const EXTENTS: usize>(
        &self,
        workspace: WorkspaceResourceIdentity,
        hgatp_root: usize,
        control: BootHandoffControlBacking,
        memory: &crate::workspace_memory::WorkspaceMemoryJournal<OPS, EXTENTS>,
        ledger: &crate::frame_ledger::FrameLedger,
    ) -> bool {
        self.workspace() == workspace
            && self.hgatp_root() == hgatp_root
            && self.control == control
            && self.state == ApertureState::SourceClosed
            && self.validate_runtime_mapping(memory, ledger).is_ok()
    }

    fn validate_runtime_mapping<const OPS: usize, const EXTENTS: usize>(
        &self,
        memory: &crate::workspace_memory::WorkspaceMemoryJournal<OPS, EXTENTS>,
        ledger: &crate::frame_ledger::FrameLedger,
    ) -> Result<(), BootPrivateApertureError> {
        use shared::workspace_memory_gateway::{
            WORKSPACE_MEMORY_RESIDENT_BASE, WORKSPACE_MEMORY_RESIDENT_EXTENTS,
        };
        const START: usize = RESIDENT_MID_INDEX + RESIDENT_LEAF_COUNT;
        const _: () = {
            assert!(((WORKSPACE_MEMORY_RESIDENT_BASE >> 21) & 511) as usize == START);
            assert!(WORKSPACE_MEMORY_RESIDENT_BASE >> 30 == BOOT_PRIVATE_RESIDENT_ARENA_BASE >> 30);
            assert!(START + WORKSPACE_MEMORY_RESIDENT_EXTENTS <= MID_ENTRIES);
        };
        validate_closed_boot_mapping(self)?;
        for index in START..MID_ENTRIES {
            let lease = memory
                .mapped_extent(ledger, self.workspace(), index - START)
                .map_err(|_| BootPrivateApertureError::InvalidBacking)?;
            let expected = lease.map_or(0, |(lease, access)| {
                leaf_pte(lease.extent().start, workspace_extent_flags(access))
            });
            // SAFETY: the move-only aperture owns this entire live table. No unchecked tail is
            // introduced: holes and all slots outside the bounded runtime window require zero.
            if unsafe { self.tables.private_mid.as_ptr().add(index).read() } != expected {
                return Err(BootPrivateApertureError::MappingCorrupt);
            }
        }
        Ok(())
    }
}

fn workspace_extent_flags(access: crate::workspace_memory::WorkspaceExtentAccess) -> usize {
    match access {
        crate::workspace_memory::WorkspaceExtentAccess::Mutable => PTE_PRIVATE_RW,
        crate::workspace_memory::WorkspaceExtentAccess::Sealed { execute } => {
            PTE_SOURCE | if execute { PTE_X } else { 0 }
        }
    }
}

#[cfg(any(test, feature = "c4-memory-import"))]
impl BootPrivateApertureMap {
    fn preflight_runtime_leaf(
        &self,
        slot: usize,
        lease: &crate::frame_ledger::WorkspaceFrameLease,
        flags: usize,
    ) -> Result<(), crate::workspace_memory::WorkspaceMemoryError> {
        use crate::workspace_memory::WorkspaceMemoryError::LedgerInvariant;
        let extent = lease.extent();
        if self.state != ApertureState::SourceClosed
            || slot >= shared::workspace_memory_gateway::WORKSPACE_MEMORY_RESIDENT_EXTENTS
            || self.workspace() != lease.workspace()
            || extent.start % MEGAPAGE_BYTES != 0
            || extent.end.checked_sub(extent.start) != Some(MEGAPAGE_BYTES)
            || !physical_range_valid(extent.start, MEGAPAGE_BYTES)
        {
            return Err(LedgerInvariant);
        }
        let index = RESIDENT_MID_INDEX + RESIDENT_LEAF_COUNT + slot;
        let expected = if flags == 0 {
            0
        } else {
            leaf_pte(extent.start, flags)
        };
        if unsafe { self.tables.private_mid.as_ptr().add(index).read() } != expected {
            return Err(LedgerInvariant);
        }
        Ok(())
    }
}

#[cfg(any(test, feature = "c4-memory-import"))]
impl crate::workspace_memory::WorkspaceMemoryDataPlane for BootPrivateApertureMap {
    fn copy_cache_page(
        &self,
        _: usize,
        lease: &crate::frame_ledger::WorkspaceFrameLease,
        page: usize,
        destination: &mut [u8; 4096],
    ) {
        assert!(page < MEGAPAGE_BYTES / 4096);
        let host = lease.extent().start + page * 4096;
        // SAFETY: the original serialized journal just validated this exact owned resident
        // lease and sealed G-stage leaf. The stopped workspace cannot race the disjoint copy.
        unsafe { destination.copy_from_slice(&*(host as *const [u8; 4096])) };
    }

    fn commit_cache_write(
        &mut self,
        slot: usize,
        lease: &crate::frame_ledger::WorkspaceFrameLease,
        page_in_extent: usize,
        bytes: &[u8],
    ) {
        assert_eq!(self.preflight(slot, lease, true), Ok(()));
        assert!(page_in_extent < MEGAPAGE_BYTES / 4096 && !bytes.is_empty() && bytes.len() <= 4096);
        let host = lease.extent().start + page_in_extent * 4096;
        // SAFETY: the original journal proved this exact materialized, mutable, exclusive page
        // and the stopped-workspace private scratch snapshot. Their ranges are disjoint and
        // both remain owned through this infallible copy/zero/fence operation.
        unsafe {
            let destination = &mut *(host as *mut [u8; 4096]);
            crate::workspace_memory::write_cache_page_contents(destination, bytes);
            mapping_release_fence();
        }
    }

    fn preflight(
        &self,
        slot: usize,
        lease: &crate::frame_ledger::WorkspaceFrameLease,
        mapped: bool,
    ) -> Result<(), crate::workspace_memory::WorkspaceMemoryError> {
        self.preflight_runtime_leaf(slot, lease, if mapped { PTE_PRIVATE_RW } else { 0 })
    }

    fn preflight_sealed(
        &self,
        slot: usize,
        lease: &crate::frame_ledger::WorkspaceFrameLease,
        execute: bool,
    ) -> Result<(), crate::workspace_memory::WorkspaceMemoryError> {
        self.preflight_runtime_leaf(slot, lease, PTE_SOURCE | if execute { PTE_X } else { 0 })
    }

    fn commit_seal(
        &mut self,
        slot: usize,
        lease: &crate::frame_ledger::WorkspaceFrameLease,
        execute: bool,
    ) {
        assert_eq!(self.preflight(slot, lease, true), Ok(()));
        // SAFETY: this original stopped-workspace owner holds the exact exclusive lease and
        // leaf. All extents were preflighted before the first store. Revoke W before fencing;
        // executable visibility follows the source producer's complete content validation.
        unsafe {
            self.tables
                .private_mid
                .as_ptr()
                .add(RESIDENT_MID_INDEX + RESIDENT_LEAF_COUNT + slot)
                .write(leaf_pte(
                    lease.extent().start,
                    PTE_SOURCE | if execute { PTE_X } else { 0 },
                ));
            mapping_release_fence();
            hfence_gvma();
            #[cfg(target_arch = "riscv64")]
            if execute {
                core::arch::asm!("fence.i", options(nostack, preserves_flags));
            }
        }
    }

    fn commit_materialize(
        &mut self,
        slot: usize,
        lease: &crate::frame_ledger::WorkspaceFrameLease,
        page_in_extent: usize,
        mapped: bool,
    ) {
        assert_eq!(self.preflight(slot, lease, mapped), Ok(()));
        assert!(page_in_extent < MEGAPAGE_BYTES / 4096);
        let host = lease.extent().start;
        // SAFETY: the original journal checked this exact exclusive FrameLedger lease. The
        // formal decision hart has stopped its sole guest; the lease and table cannot change
        // between preflight and commit. First exposure sanitizes every visible 4KiB slot.
        // Later pages sanitize only their own slot, leaving existing Resident contents intact.
        unsafe {
            if mapped {
                core::ptr::write_bytes((host + page_in_extent * 4096) as *mut u8, 0, 4096);
                mapping_release_fence();
            } else {
                core::ptr::write_bytes(host as *mut u8, 0, MEGAPAGE_BYTES);
                mapping_release_fence();
                self.tables
                    .private_mid
                    .as_ptr()
                    .add(RESIDENT_MID_INDEX + RESIDENT_LEAF_COUNT + slot)
                    .write(leaf_pte(host, PTE_PRIVATE_RW));
                mapping_release_fence();
                hfence_gvma();
            }
        }
    }

    fn commit_release(
        &mut self,
        slot: usize,
        lease: &crate::frame_ledger::WorkspaceFrameLease,
        pages: core::ops::Range<usize>,
        was_mapped: bool,
        retain_mapping: bool,
        release_extent: bool,
    ) {
        assert!(pages.start < pages.end && pages.end <= MEGAPAGE_BYTES / 4096);
        assert!(!retain_mapping || was_mapped);
        assert!(!release_extent || !retain_mapping);
        // SAFETY: the original journal preflighted every touched lease/table before the first
        // data-plane write; this same stopped-workspace owner keeps them stable until commit.
        // VS PTE/TLB/fault/attachment closure is the trusted SoS sender's prerequisite. When
        // siblings remain resident the G-stage leaf stays, and only this operation's bytes are
        // scrubbed. An empty resident set removes the leaf before any physical extent reuse.
        unsafe {
            if was_mapped && !retain_mapping {
                self.tables
                    .private_mid
                    .as_ptr()
                    .add(RESIDENT_MID_INDEX + RESIDENT_LEAF_COUNT + slot)
                    .write(0);
                mapping_release_fence();
                hfence_gvma();
            }
            let host = lease.extent().start;
            let (offset, bytes) = if release_extent {
                (0, MEGAPAGE_BYTES)
            } else {
                (pages.start * 4096, (pages.end - pages.start) * 4096)
            };
            core::ptr::write_bytes((host + offset) as *mut u8, 0, bytes);
            mapping_release_fence();
        }
    }
}

fn ranges_overlap(
    left_start: usize,
    left_bytes: usize,
    right_start: usize,
    right_bytes: usize,
) -> Result<bool, BootPrivateApertureError> {
    let left_end = left_start
        .checked_add(left_bytes)
        .ok_or(BootPrivateApertureError::AddressOverflow)?;
    let right_end = right_start
        .checked_add(right_bytes)
        .ok_or(BootPrivateApertureError::AddressOverflow)?;
    Ok(left_start < right_end && right_start < left_end)
}

fn physical_range_valid(start: usize, bytes: usize) -> bool {
    bytes != 0
        && start < MAX_HPA_EXCLUSIVE
        && start
            .checked_add(bytes)
            .is_some_and(|end| end <= MAX_HPA_EXCLUSIVE)
}

const fn table_pte(table_hpa: usize) -> usize {
    (table_hpa >> 2) | PTE_V
}

const fn leaf_pte(hpa: usize, flags: usize) -> usize {
    (hpa >> 2) | flags
}

#[inline]
unsafe fn hfence_gvma() {
    // Keep the compiler memory clobber: PTE publication must precede this invalidation, and
    // subsequent table/backing cleanup must remain after it. The hardware fence alone does
    // not constrain compiler motion of the surrounding memory accesses.
    #[cfg(target_arch = "riscv64")]
    core::arch::asm!(
        ".option push",
        ".option arch,+h",
        "hfence.gvma",
        ".option pop",
        options(nostack, preserves_flags)
    );
}

#[inline]
fn mapping_release_fence() {
    #[cfg(target_arch = "riscv64")]
    // SAFETY: no memory operand; table stores must become visible before the branch/PTE owner is
    // published or removed.
    unsafe {
        core::arch::asm!("fence rw, rw", options(nostack, preserves_flags));
    }
    #[cfg(not(target_arch = "riscv64"))]
    compiler_fence(Ordering::Release);
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    #[repr(C, align(16384))]
    struct Root([usize; ROOT_ENTRIES]);

    #[repr(C, align(4096))]
    struct Mid([usize; MID_ENTRIES], [usize; PRIVATE_L0_ENTRIES]);

    fn workspace() -> WorkspaceResourceIdentity {
        WorkspaceResourceIdentity::new(0, 1).unwrap()
    }

    fn source() -> BootSourceApertureBacking {
        BootSourceApertureBacking::for_test(7, 0x1_0000_0000, 4 * 1024 * 1024, 3 * 1024 * 1024)
    }

    fn control() -> BootHandoffControlBacking {
        BootHandoffControlBacking::for_test(8, 0x2_0000_0000, MEGAPAGE_BYTES)
    }

    fn resident_backing() -> BootResidentArenaBacking {
        BootResidentArenaBacking::for_test(
            workspace(),
            9,
            0x3_0000_0000,
            BOOT_PRIVATE_RESIDENT_ARENA_BYTES as usize,
        )
    }

    fn resident() -> BootResidentArenaReservation {
        BootResidentArenaReservation::for_test(resident_backing())
    }

    fn session() -> (BootPrivateSession, [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES]) {
        let lease = shared::boot_bundle::BootBundleSourceLeaseReceipt::new(
            11,
            12,
            13,
            3 * 1024 * 1024,
            [0x21; 32],
        )
        .unwrap();
        let source =
            BootSourcePresentation::from_test(lease, 14, 15, [0x22; 32], [0x23; 32]).unwrap();
        BootPrivateSession::publish(BootPrivatePresentation {
            source,
            source_window_id: 7,
            source_window_bytes: 4 * 1024 * 1024,
            inventory_digest: [0x24; 32],
            resource_operation_floor: 16,
            inventory_transition_sequence: 1,
            timebase_frequency: 1_000_003,
        })
        .unwrap()
    }

    fn parsed(bytes: &[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES]) -> BootPrivateHandoffPage {
        BootPrivateHandoffPage::parse_digest_verified(bytes)
            .unwrap()
            .page()
    }

    fn bind_request(
        source_response: BootPrivateHandoffPage,
    ) -> [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES] {
        let mut parts = source_response.parts();
        parts.owner = HandoffOwner::SoS;
        parts.operation = HandoffOperation::BindGeneration;
        parts.status = HandoffStatus::Request;
        parts.sequence += 1;
        parts.correlation_digest = source_response.message_digest();
        parts.boot_generation = 70;
        encode_handoff_page(parts).unwrap()
    }

    fn m1_identity_variant(
        identity: shared::boot_bundle::M1LocalSourceIdentity,
        variant: usize,
    ) -> shared::boot_bundle::M1LocalSourceIdentity {
        use shared::boot_bundle::M1LocalSourceIdentity;

        let (system, workspace_id, mut source_digest, local_offset) = (
            identity.is_system(),
            identity.workspace_id(),
            identity.source_digest(),
            identity.local_offset(),
        );
        let (system, workspace_id, source_digest, local_offset) = match variant {
            0 => {
                let system = !system;
                let local_offset = if system { 4096 } else { 8192 };
                (system, workspace_id, source_digest, local_offset)
            }
            1 => (system, workspace_id + 1, source_digest, local_offset),
            2 => {
                source_digest[0] ^= 0x80;
                (system, workspace_id, source_digest, local_offset)
            }
            3 => (system, workspace_id, source_digest, local_offset + 4096),
            _ => unreachable!(),
        };
        M1LocalSourceIdentity::new(
            identity.boot_attempt(),
            identity.physical_slot_generation(),
            identity.source_lease_epoch(),
            source_digest,
            system,
            workspace_id,
            local_offset,
            identity.local_bytes(),
            identity.local_digest(),
        )
        .unwrap()
    }

    fn terminal_request(
        bound_response: BootPrivateHandoffPage,
        operation: HandoffOperation,
        operation_digest: [u8; 32],
        root_set_digest: [u8; 32],
    ) -> [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES] {
        let mut parts = bound_response.parts();
        parts.owner = HandoffOwner::SoS;
        parts.operation = operation;
        parts.status = HandoffStatus::Request;
        parts.sequence += 1;
        parts.correlation_digest = bound_response.message_digest();
        parts.operation_digest = operation_digest;
        parts.root_set_digest = root_set_digest;
        parts.receipt_digest = [0; 32];
        encode_handoff_page(parts).unwrap()
    }

    fn tables(root: &mut Root, mid: &mut Mid) -> BootWorkspaceGStageTables {
        // SAFETY: the aligned test arrays are unique for the returned move-only target.
        unsafe {
            BootWorkspaceGStageTables::from_owned_tables(
                workspace(),
                NonNull::new(root.0.as_mut_ptr()).unwrap(),
                NonNull::new(mid.0.as_mut_ptr()).unwrap(),
                NonNull::new(mid.1.as_mut_ptr()).unwrap(),
            )
            .unwrap()
        }
    }

    #[test]
    fn exact_page_source_maps_exclude_adjacent_parent_bytes_and_close_every_lower_leaf() {
        // Synthetic HPAs identify adjacent parent bytes; the actual page tables are owned
        // aligned host arrays. This tests original PTE publication/revoke, not hardware TLBs.
        let parent = 0x1_0000_0000usize;
        for pages in [1, 511, 512, 513, SOURCE_PAGE_CEILING] {
            let mut root = Root([0; ROOT_ENTRIES]);
            let mut mid = Mid([0; MID_ENTRIES], [0; PRIVATE_L0_ENTRIES]);
            let local = BootSourceApertureBacking::for_test(
                7,
                parent + SOURCE_PAGE_BYTES,
                pages * SOURCE_PAGE_BYTES,
                pages * SOURCE_PAGE_BYTES - 1,
            );
            let prepared =
                prepare_aperture(tables(&mut root, &mut mid), local, control(), resident())
                    .unwrap();
            assert_eq!(root.0[SOURCE_ROOT_INDEX], 0);
            assert!(mid.0.iter().chain(mid.1.iter()).all(|pte| *pte == 0));
            let mut map = commit_aperture(prepared);
            assert_eq!(map.m1_local_identity(), None);
            let root_target = (root.0[SOURCE_ROOT_INDEX] & !0x3ff) << 2;
            assert_eq!(root_target, mid.0.as_ptr() as usize);
            let mut seen = 0;
            for branch in 0..SOURCE_L0_TABLE_COUNT {
                let entry = mid.0[SOURCE_MID_INDEX + branch];
                if branch * MID_ENTRIES < pages {
                    assert_eq!(entry & 0x3ff, PTE_V); // A table, never a coarse source leaf.
                    assert_eq!(
                        (entry & !0x3ff) << 2,
                        mid.1.as_ptr() as usize + branch * TABLE_BYTES
                    );
                } else {
                    assert_eq!(entry, 0);
                }
            }
            for (index, entry) in mid.1[..SOURCE_PAGE_CEILING].iter().copied().enumerate() {
                if index < pages {
                    let hpa = (entry & !0x3ff) << 2;
                    assert_eq!(hpa, parent + (index + 1) * SOURCE_PAGE_BYTES);
                    assert_ne!(hpa, parent); // The parent header page is never a mapped leaf.
                    assert!(hpa < parent + (pages + 1) * SOURCE_PAGE_BYTES);
                    assert_eq!(entry & 0x3ff, PTE_SOURCE);
                    assert_eq!(entry & (PTE_W | PTE_X | PTE_D), 0);
                    seen += 1;
                } else {
                    assert_eq!(entry, 0);
                }
            }
            assert_eq!(seen, pages);
            assert!(map.matches_trap_provenance(workspace(), map.hgatp_root()));
            let control_before = mid.0[CONTROL_MID_INDEX];
            let resident_before = mid.0[RESIDENT_MID_INDEX];
            let close = map.preflight_close_source().unwrap();
            assert_eq!(
                seen,
                mid.1[..SOURCE_PAGE_CEILING]
                    .iter()
                    .filter(|pte| **pte != 0)
                    .count()
            );
            map.commit_close_source(close);
            assert!(mid.0[SOURCE_MID_INDEX..CONTROL_MID_INDEX]
                .iter()
                .all(|pte| *pte == 0));
            assert!(mid.1[..SOURCE_PAGE_CEILING].iter().all(|pte| *pte == 0));
            assert_eq!(mid.0[CONTROL_MID_INDEX], control_before);
            assert_eq!(mid.0[RESIDENT_MID_INDEX], resident_before);
            assert!(map.matches_trap_provenance(workspace(), map.hgatp_root()));
            drop(map);
            assert_eq!(root.0[SOURCE_ROOT_INDEX], 0);
        }
    }

    #[test]
    fn control_lower_pages_remain_exact_and_reject_corruption_after_source_close() {
        let mut root = Root([0; ROOT_ENTRIES]);
        let mut mid = Mid([0; MID_ENTRIES], [0; PRIVATE_L0_ENTRIES]);
        // A dirty slot in the extra control table must be rejected before publication.
        mid.1[PRIVATE_L0_ENTRIES - 1] = PTE_V;
        assert_eq!(
            prepare_aperture(tables(&mut root, &mut mid), source(), control(), resident()).err(),
            Some(BootPrivateApertureError::MappingConflict)
        );
        assert_eq!(root.0[SOURCE_ROOT_INDEX], 0);
        mid.1[PRIVATE_L0_ENTRIES - 1] = 0;
        let mut map = commit_aperture(
            prepare_aperture(tables(&mut root, &mut mid), source(), control(), resident()).unwrap(),
        );
        assert_eq!(mid.0[CONTROL_MID_INDEX] & 0x3ff, PTE_V);
        assert_eq!(
            (mid.0[CONTROL_MID_INDEX] & !0x3ff) << 2,
            mid.1.as_ptr() as usize + SOURCE_L0_TABLE_COUNT * TABLE_BYTES
        );
        #[cfg(feature = "c4-memory-import")]
        assert_eq!((CONTROL_WRITABLE_PAGE_COUNT, CONTROL_PAGE_COUNT), (20, 37));
        #[cfg(not(feature = "c4-memory-import"))]
        assert_eq!((CONTROL_WRITABLE_PAGE_COUNT, CONTROL_PAGE_COUNT), (3, 3));
        for index in 0..MID_ENTRIES {
            let entry = mid.1[SOURCE_PAGE_CEILING + index];
            if index < CONTROL_PAGE_COUNT {
                assert_eq!(
                    (entry & !0x3ff) << 2,
                    control().hpa_start() + index * SOURCE_PAGE_BYTES
                );
                let flags = if index < CONTROL_WRITABLE_PAGE_COUNT {
                    PTE_V | PTE_R | PTE_W | PTE_U | PTE_A | PTE_D
                } else {
                    PTE_V | PTE_R | PTE_U | PTE_A
                };
                assert_eq!(entry & 0x3ff, flags);
                assert_eq!(entry & PTE_X, 0);
            } else {
                assert_eq!(entry, 0);
            }
        }
        let original_control = mid.1[SOURCE_PAGE_CEILING..].to_vec();
        for source_closed in [false, true] {
            if source_closed {
                let close = map.preflight_close_source().unwrap();
                map.commit_close_source(close);
                assert!(mid.1[..SOURCE_PAGE_CEILING].iter().all(|pte| *pte == 0));
                assert_eq!(&mid.1[SOURCE_PAGE_CEILING..], original_control.as_slice());
            }
            for index in [
                0,
                CONTROL_WRITABLE_PAGE_COUNT - 1,
                CONTROL_PAGE_COUNT - 1,
                CONTROL_PAGE_COUNT,
                MID_ENTRIES - 1,
            ] {
                let slot = SOURCE_PAGE_CEILING + index;
                mid.1[slot] ^= PTE_W;
                assert!(!map.matches_trap_provenance(workspace(), map.hgatp_root()));
                if !source_closed {
                    assert_eq!(
                        map.preflight_close_source().err(),
                        Some(BootPrivateApertureError::MappingCorrupt)
                    );
                }
                mid.1[slot] ^= PTE_W;
                assert!(map.matches_trap_provenance(workspace(), map.hgatp_root()));
            }
        }
        drop(map);
        assert_eq!(root.0[SOURCE_ROOT_INDEX], 0);
        assert!(mid.0.iter().chain(mid.1.iter()).all(|pte| *pte == 0));
    }

    #[test]
    fn m1_identity_and_mapping_provenance_reject_foreign_close_without_effects() {
        use shared::m1_boot_source::{m1_boot_source_digest, M1BootSourcePolicy, M1BootSourceView};
        let policy = M1BootSourcePolicy {
            generation_sequence: 42,
            topology_policy_digest: [0x71; 32],
            system_workspace_id: 11,
            normal_workspace_id: 12,
            protected_slot_bytes: 64 * 1024,
        };
        let bytes = crate::boot_store::m1::tests::source(policy);
        let view = M1BootSourceView::parse(&bytes, policy, &m1_boot_source_digest(&bytes)).unwrap();
        let system_identity = view.local_identity(true, 51, 61, 7).unwrap();
        let normal_identity = view.local_identity(false, 51, 61, 7).unwrap();
        assert_eq!(
            system_identity.local_digest(),
            normal_identity.local_digest()
        );
        assert_eq!(system_identity.local_bytes(), normal_identity.local_bytes());
        // Test-only placement facts and synthetic HPAs; the production factory above the mapper
        // derives these bounds from the original sealed parent and committed attempt.
        let parent = 0x1_0000_0000;
        let window = (system_identity.local_bytes() as usize).div_ceil(SOURCE_PAGE_BYTES)
            * SOURCE_PAGE_BYTES;
        let system = BootSourceApertureBacking::for_test_m1(
            system_identity,
            parent + system_identity.local_offset() as usize,
            window,
        );
        let normal = BootSourceApertureBacking::for_test_m1(
            normal_identity,
            parent + normal_identity.local_offset() as usize,
            window,
        );
        let mut root_a = Root([0; ROOT_ENTRIES]);
        let mut mid_a = Mid([0; MID_ENTRIES], [0; PRIVATE_L0_ENTRIES]);
        let mut root_b = Root([0; ROOT_ENTRIES]);
        let mut mid_b = Mid([0; MID_ENTRIES], [0; PRIVATE_L0_ENTRIES]);
        let peer_workspace = WorkspaceResourceIdentity::new(1, 1).unwrap();
        let peer_tables = unsafe {
            BootWorkspaceGStageTables::from_owned_tables(
                peer_workspace,
                NonNull::new(root_b.0.as_mut_ptr()).unwrap(),
                NonNull::new(mid_b.0.as_mut_ptr()).unwrap(),
                NonNull::new(mid_b.1.as_mut_ptr()).unwrap(),
            )
            .unwrap()
        };
        let peer_resident =
            BootResidentArenaReservation::for_test(BootResidentArenaBacking::for_test(
                peer_workspace,
                19,
                0x4_0000_0000,
                BOOT_PRIVATE_RESIDENT_ARENA_BYTES as usize,
            ));
        let mut a = commit_aperture(
            prepare_aperture(
                tables(&mut root_a, &mut mid_a),
                system,
                control(),
                resident(),
            )
            .unwrap(),
        );
        let mut b = commit_aperture(
            prepare_aperture(
                peer_tables,
                normal,
                BootHandoffControlBacking::for_test(18, 0x5_0000_0000, MEGAPAGE_BYTES),
                peer_resident,
            )
            .unwrap(),
        );
        assert_eq!(a.m1_local_identity(), Some(system_identity));
        assert_eq!(b.m1_local_identity(), Some(normal_identity));
        let before_a = (root_a.0.to_vec(), mid_a.0.to_vec(), mid_a.1.to_vec());
        let before_b = (root_b.0.to_vec(), mid_b.0.to_vec(), mid_b.1.to_vec());
        // A legitimate peer token is rejected, and retaining HPA/length/parent epoch/local digest
        // while substituting only the complete semantic tag also fails before any PTE store.
        for variant in 0..4 {
            let mut prepared = if variant == 0 {
                b.preflight_close_source().unwrap()
            } else {
                a.preflight_close_source().unwrap()
            };
            match variant {
                0 => {}
                1 => {
                    prepared.source = BootSourceApertureBacking::for_test_m1(
                        normal_identity,
                        system.hpa_start(),
                        system.window_bytes(),
                    )
                }
                2 => prepared.workspace = peer_workspace,
                3 => prepared.hgatp_root = b.hgatp_root(),
                _ => unreachable!(),
            }
            assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                a.commit_close_source(prepared);
            }))
            .is_err());
            assert_eq!(
                (&root_a.0[..], &mid_a.0[..], &mid_a.1[..]),
                (&before_a.0[..], &before_a.1[..], &before_a.2[..])
            );
            assert_eq!(
                (&root_b.0[..], &mid_b.0[..], &mid_b.1[..]),
                (&before_b.0[..], &before_b.1[..], &before_b.2[..])
            );
            assert!(a.matches_live_backings(system, control()));
            assert!(b.matches_trap_provenance(peer_workspace, b.hgatp_root()));
        }
        // A plain lease cannot be paired with a backing tagged for an M1 local source.
        let lease = shared::boot_bundle::BootBundleSourceLeaseReceipt::new(
            51,
            61,
            7,
            system_identity.local_bytes(),
            system_identity.local_digest(),
        )
        .unwrap();
        let presentation =
            BootSourcePresentation::from_test(lease, 42, 15, [0x22; 32], [0x23; 32]).unwrap();
        assert_eq!(
            BootPrivatePresentation::new(presentation, &a, [0x24; 32], 16, 1, 1_000_003).err(),
            Some(BootPrivateHandoffOwnerError::InvalidBacking)
        );
        let root = a.hgatp_root();
        let prepared = a.preflight_close_source().unwrap();
        let closed = a.commit_close_source(prepared);
        assert_eq!(a.m1_local_identity(), Some(system_identity));
        assert_eq!(closed.m1_local_identity(), Some(system_identity));
        assert_eq!(closed.workspace(), workspace());
        assert_eq!(closed.hgatp_root(), root);
        assert_eq!(closed.source_window_id(), 7);
        assert_eq!(closed.source_window_bytes(), window as u64);
        assert!(mid_a.1[..SOURCE_PAGE_CEILING].iter().all(|pte| *pte == 0));
        assert_eq!(mid_a.0[CONTROL_MID_INDEX], before_a.1[CONTROL_MID_INDEX]);
        assert_eq!(mid_a.0[RESIDENT_MID_INDEX], before_a.1[RESIDENT_MID_INDEX]);
        assert_eq!(
            (&root_b.0[..], &mid_b.0[..], &mid_b.1[..]),
            (&before_b.0[..], &before_b.1[..], &before_b.2[..])
        );
        let prepared = b.preflight_close_source().unwrap();
        let peer_closed = b.commit_close_source(prepared);
        assert_eq!(b.m1_local_identity(), Some(normal_identity));
        assert_eq!(peer_closed.m1_local_identity(), Some(normal_identity));
        assert_eq!(peer_closed.workspace(), peer_workspace);
        assert_eq!(peer_closed.hgatp_root(), b.hgatp_root());
        assert_ne!(closed, peer_closed);
        assert!(mid_b.1[..SOURCE_PAGE_CEILING].iter().all(|pte| *pte == 0));
    }

    #[test]
    fn m1_local_source_presentation_and_bind_preserve_complete_identity() {
        use shared::m1_boot_source::{m1_boot_source_digest, M1BootSourcePolicy, M1BootSourceView};

        let policy = M1BootSourcePolicy {
            generation_sequence: 42,
            topology_policy_digest: [0x71; 32],
            system_workspace_id: 11,
            normal_workspace_id: 12,
            protected_slot_bytes: 64 * 1024,
        };
        let bytes = crate::boot_store::m1::tests::source(policy);
        let view = M1BootSourceView::parse(&bytes, policy, &m1_boot_source_digest(&bytes)).unwrap();

        for system in [true, false] {
            let identity = view.local_identity(system, 51, 61, 7).unwrap();
            let window =
                (identity.local_bytes() as usize).div_ceil(SOURCE_PAGE_BYTES) * SOURCE_PAGE_BYTES;
            let backing = BootSourceApertureBacking::for_test_m1(
                identity,
                0x1_0000_0000 + identity.local_offset() as usize,
                window,
            );
            let mut root = Root([0; ROOT_ENTRIES]);
            let mut mid = Mid([0; MID_ENTRIES], [0; PRIVATE_L0_ENTRIES]);
            let map = commit_aperture(
                prepare_aperture(tables(&mut root, &mut mid), backing, control(), resident())
                    .unwrap(),
            );
            let source = BootSourcePresentation::from_test(
                shared::boot_bundle::BootBundleSourceLeaseReceipt::from_m1_local(identity),
                policy.generation_sequence,
                15,
                [0x22; 32],
                [0x23; 32],
            )
            .unwrap();
            let presentation =
                BootPrivatePresentation::new(source, &map, [0x24; 32], 16, 1, 1_000_003).unwrap();
            let (mut session, response_bytes) = BootPrivateSession::publish(presentation).unwrap();
            let response = parsed(&response_bytes);
            assert_eq!(response.operation(), HandoffOperation::SourcePresented);
            assert_eq!(response.m1_local_source(), Some(identity));

            let request_bytes = bind_request(response);
            let request = BootPrivateHandoffPage::parse_digest_verified(&request_bytes)
                .unwrap()
                .page();
            assert_eq!(request.correlation_digest(), response.message_digest());
            assert_eq!(request.m1_local_source(), Some(identity));
            let binding = session.validate_bind_request(request).unwrap();
            assert_eq!(
                InventoryBoundReceipt::from_test(binding, 2)
                    .unwrap()
                    .m1_local_source(),
                Some(identity)
            );

            // These identities are each structurally legal and retain the mapped local digest,
            // while changing one semantic parent or placement fact.
            for variant in 0..if system { 3 } else { 4 } {
                let other = m1_identity_variant(identity, variant);
                assert_ne!(other, identity);
                let other_source = BootSourcePresentation::from_test(
                    shared::boot_bundle::BootBundleSourceLeaseReceipt::from_m1_local(other),
                    policy.generation_sequence,
                    15,
                    [0x22; 32],
                    [0x23; 32],
                )
                .unwrap();
                assert_eq!(
                    BootPrivatePresentation::new(other_source, &map, [0x24; 32], 16, 1, 1_000_003).err(),
                    Some(BootPrivateHandoffOwnerError::InvalidBacking)
                );

                let state_before = session.state;
                let mut changed = request.parts();
                changed.m1_local_source = Some(other);
                let changed_bytes = encode_handoff_page(changed).unwrap();
                let changed_request = BootPrivateHandoffPage::parse_digest_verified(&changed_bytes)
                    .unwrap()
                    .page();
                assert_eq!(
                    changed_request.correlation_digest(),
                    response.message_digest()
                );
                assert_eq!(
                    session.validate_bind_request(changed_request).err(),
                    Some(BootPrivateHandoffOwnerError::InvalidRequest)
                );
                assert_eq!(session.state, state_before);
            }

            let state_before = session.state;
            let mut downgraded = request.parts();
            downgraded.m1_local_source = None;
            let downgraded_bytes = encode_handoff_page(downgraded).unwrap();
            let downgraded_request =
                BootPrivateHandoffPage::parse_digest_verified(&downgraded_bytes)
                    .unwrap()
                    .page();
            assert_eq!(
                downgraded_request.correlation_digest(),
                response.message_digest()
            );
            assert_eq!(downgraded_request.m1_local_source(), None);
            assert_eq!(
                session.validate_bind_request(downgraded_request).err(),
                Some(BootPrivateHandoffOwnerError::InvalidRequest)
            );
            assert_eq!(session.state, state_before);
        }
    }

    #[test]
    fn lower_table_ownership_and_backing_aliases_reject_before_publication() {
        let mut root = Root([0; ROOT_ENTRIES]);
        let mut mid = Mid([0; MID_ENTRIES], [0; PRIVATE_L0_ENTRIES]);
        for address in [
            root.0.as_mut_ptr() as usize,
            mid.0.as_mut_ptr() as usize,
            mid.1.as_mut_ptr() as usize + 1,
            // The source-only 32-page prefix stops before root; its control page would alias it.
            root.0.as_mut_ptr() as usize - SOURCE_L0_TABLE_COUNT * TABLE_BYTES,
            MAX_HPA_EXCLUSIVE - PRIVATE_L0_TABLE_BYTES + TABLE_BYTES,
        ] {
            let result = unsafe {
                BootWorkspaceGStageTables::from_owned_tables(
                    workspace(),
                    NonNull::new(root.0.as_mut_ptr()).unwrap(),
                    NonNull::new(mid.0.as_mut_ptr()).unwrap(),
                    NonNull::new(address as *mut usize).unwrap(),
                )
            };
            assert_eq!(
                result.err(),
                Some(BootPrivateApertureError::InvalidTableOwnership)
            );
        }
        let aliased =
            BootSourceApertureBacking::for_test(7, mid.1.as_ptr() as usize, SOURCE_PAGE_BYTES, 1);
        assert_eq!(
            prepare_aperture(tables(&mut root, &mut mid), aliased, control(), resident()).err(),
            Some(BootPrivateApertureError::InvalidTableOwnership)
        );
        assert_eq!(root.0[SOURCE_ROOT_INDEX], 0);
        assert!(mid.0.iter().chain(mid.1.iter()).all(|pte| *pte == 0));
    }

    #[test]
    fn active_or_unused_lower_corruption_blocks_preflight_without_removing_other_pages() {
        let mut root = Root([0; ROOT_ENTRIES]);
        let mut mid = Mid([0; MID_ENTRIES], [0; PRIVATE_L0_ENTRIES]);
        mid.1[SOURCE_PAGE_CEILING - 1] = PTE_V;
        assert_eq!(
            prepare_aperture(tables(&mut root, &mut mid), source(), control(), resident()).err(),
            Some(BootPrivateApertureError::MappingConflict)
        );
        assert_eq!(root.0[SOURCE_ROOT_INDEX], 0);
        mid.1[SOURCE_PAGE_CEILING - 1] = 0;
        let mut map = commit_aperture(
            prepare_aperture(tables(&mut root, &mut mid), source(), control(), resident()).unwrap(),
        );
        for index in [0, 511, 512, SOURCE_PAGE_CEILING - 1] {
            let before = mid.1[index];
            mid.1[index] ^= PTE_W;
            assert_eq!(
                map.preflight_close_source().err(),
                Some(BootPrivateApertureError::MappingCorrupt)
            );
            assert_ne!(mid.0[SOURCE_MID_INDEX], 0);
            assert_ne!(mid.0[CONTROL_MID_INDEX], 0);
            assert_ne!(mid.1[1], 0);
            mid.1[index] = before;
        }
        let close = map.preflight_close_source().unwrap();
        map.commit_close_source(close);
        mid.1[0] = PTE_V;
        assert!(!map.matches_trap_provenance(workspace(), map.hgatp_root()));
        mid.1[0] = 0;
        assert!(map.matches_trap_provenance(workspace(), map.hgatp_root()));
    }

    #[test]
    fn runtime_materialization_zeros_whole_extent_once_and_revalidates_original_mapping() {
        use crate::frame_ledger::{FrameLedger, Interval};
        use crate::workspace_memory::*;
        use core::mem::MaybeUninit;
        use shared::resource_policy::MemoryPageLimits;
        use shared::workspace_memory_gateway::{
            WorkspaceMemoryAction, WorkspaceMemoryPage, WORKSPACE_MEMORY_RESIDENT_BASE,
        };
        use std::alloc::{alloc, dealloc, Layout};
        struct Ram(*mut u8, Layout);
        impl Drop for Ram {
            fn drop(&mut self) {
                unsafe { dealloc(self.0, self.1) }
            }
        }
        let layout = Layout::from_size_align(MEGAPAGE_BYTES, MEGAPAGE_BYTES).unwrap();
        let ram = Ram(unsafe { alloc(layout) }, layout);
        assert!(!ram.0.is_null());
        unsafe { core::ptr::write_bytes(ram.0, 0xa5, MEGAPAGE_BYTES) };
        let interval = Interval::from_start_bytes(ram.0 as usize, MEGAPAGE_BYTES).unwrap();
        let mut ledger = FrameLedger::build(&[interval], &[]).unwrap();
        let mut storage = MaybeUninit::<WorkspaceMemoryJournal<8, 2>>::uninit();
        let memory = WorkspaceMemoryJournal::init_in_place(&mut storage);
        memory
            .bind(
                &mut ledger,
                WorkspaceMemoryBinding {
                    machine_policy_epoch: 1,
                    boot_service_set_policy_digest: [1; 32],
                    boot_generation: 1,
                    logical_workspace_id: 1,
                    logical_workspace_generation: 1,
                    physical_workspace: workspace(),
                    limits: MemoryPageLimits {
                        virtual_pages: 1024,
                        preserve_pages: 4,
                        resident_pages: 4,
                    },
                    reserves: shared::boot_policy::MachineMemoryReserves {
                        machine_pages: 0,
                        workspace_pages: 0,
                        pager_pages: 0,
                        reclaim_pages: 0,
                    },
                },
                WorkspaceMemoryUsage {
                    virtual_pages: 1,
                    preserve_pages: 0,
                    resident_pages: 1,
                },
            )
            .unwrap();
        let reserve = MemoryOperationRequest {
            operation_id: 1,
            machine_policy_epoch: 1,
            boot_generation: 1,
            logical_workspace_id: 1,
            logical_workspace_generation: 1,
            workspace: workspace(),
            object: MemoryObjectIdentity {
                slot: 1,
                generation: 1,
            },
            mapping: MappingIdentity { id: 1, epoch: 1 },
            range: PageRange {
                base_page: 0,
                page_count: 512,
            },
            method: MemoryMethod::VirtualReserve {
                guard_low_pages: 0,
                guard_high_pages: 0,
            },
        };
        memory.prepare(&mut ledger, reserve).unwrap();
        memory.commit(&ledger, reserve).unwrap();
        let request = MemoryOperationRequest {
            operation_id: 2,
            range: PageRange {
                base_page: 7,
                page_count: 2,
            },
            method: MemoryMethod::PreserveCommit,
            ..reserve
        };
        memory.prepare(&mut ledger, request).unwrap();
        memory.commit(&ledger, request).unwrap();
        let mut root = Root([0; ROOT_ENTRIES]);
        let mut mid = Mid([0; MID_ENTRIES], [0; PRIVATE_L0_ENTRIES]);
        let mut map = commit_aperture(
            prepare_aperture(tables(&mut root, &mut mid), source(), control(), resident()).unwrap(),
        );
        assert_eq!(
            memory.materialize(&ledger, request, 7, &mut map),
            Err(WorkspaceMemoryError::LedgerInvariant)
        );
        assert_eq!(unsafe { ram.0.read() }, 0xa5);
        let close = map.preflight_close_source().unwrap();
        map.commit_close_source(close);
        assert!(map.matches_runtime_backings(
            workspace(),
            map.hgatp_root(),
            control(),
            memory,
            &ledger
        ));
        let sent = WorkspaceMemoryPage::materialization_request(request, 7).unwrap();
        let mut bytes = sent.encode().unwrap();
        memory
            .exchange_page(&mut ledger, &mut bytes, &mut map)
            .unwrap();
        let response = WorkspaceMemoryPage::parse_digest_verified(&bytes).unwrap();
        let backing = response.resident().unwrap();
        assert_eq!(response.correlation_digest(), sent.message_digest());
        assert_eq!(
            backing.guest_physical_address,
            WORKSPACE_MEMORY_RESIDENT_BASE + 7 * 4096
        );
        assert_ne!(backing.lease_epoch, 0);
        assert!(
            unsafe { core::slice::from_raw_parts(ram.0, MEGAPAGE_BYTES) }
                .iter()
                .all(|b| *b == 0)
        );
        assert_eq!(memory.usage().resident_pages, 2);
        let index = RESIDENT_MID_INDEX + RESIDENT_LEAF_COUNT;
        assert_eq!(mid.0[index], leaf_pte(ram.0 as usize, PTE_PRIVATE_RW));
        assert!(map.matches_runtime_backings(
            workspace(),
            map.hgatp_root(),
            control(),
            memory,
            &ledger
        ));
        assert!(!map.matches_trap_provenance(workspace(), map.hgatp_root())); // boot-only path remains strict
        unsafe {
            ram.0.add(7 * 4096).write(0x5a);
            ram.0.add(8 * 4096).write(0xff);
        }
        // A lost reply retries the original wire bytes; contents and resident charge survive.
        bytes = sent.encode().unwrap();
        memory
            .exchange_page(&mut ledger, &mut bytes, &mut map)
            .unwrap();
        assert_eq!(
            WorkspaceMemoryPage::parse_digest_verified(&bytes)
                .unwrap()
                .resident(),
            Some(backing)
        );
        assert_eq!(unsafe { ram.0.add(7 * 4096).read() }, 0x5a);
        assert_eq!(memory.usage().resident_pages, 2);
        memory.materialize(&ledger, request, 8, &mut map).unwrap();
        assert_eq!(unsafe { ram.0.add(7 * 4096).read() }, 0x5a);
        assert!(
            unsafe { core::slice::from_raw_parts(ram.0.add(8 * 4096), 4096) }
                .iter()
                .all(|b| *b == 0)
        );
        assert_eq!(memory.usage().resident_pages, 3);
        let neighbor = MemoryOperationRequest {
            operation_id: 3,
            range: PageRange {
                base_page: 9,
                page_count: 1,
            },
            ..request
        };
        memory.prepare(&mut ledger, neighbor).unwrap();
        memory.abort(&mut ledger, neighbor).unwrap();
        assert_eq!(ledger.stats().live_workspace_frames, 1);
        assert_eq!(memory.usage().preserve_pages, 2);
        assert_eq!(memory.usage().resident_pages, 3);
        assert_eq!(unsafe { ram.0.add(7 * 4096).read() }, 0x5a);
        let expected = mid.0[index];
        mid.0[index] |= PTE_X;
        assert!(!map.matches_runtime_backings(
            workspace(),
            map.hgatp_root(),
            control(),
            memory,
            &ledger
        ));
        assert_eq!(
            memory.materialize(&ledger, request, 7, &mut map),
            Err(WorkspaceMemoryError::LedgerInvariant)
        );
        assert_eq!(unsafe { ram.0.add(7 * 4096).read() }, 0x5a);
        mid.0[index] = expected;
        mid.0[MID_ENTRIES - 1] = expected;
        assert!(!map.matches_runtime_backings(
            workspace(),
            map.hgatp_root(),
            control(),
            memory,
            &ledger
        ));
        mid.0[MID_ENTRIES - 1] = 0;
        let stale_ledger = FrameLedger::build(&[interval], &[]).unwrap();
        assert!(!map.matches_runtime_backings(
            workspace(),
            map.hgatp_root(),
            control(),
            memory,
            &stale_ledger
        ));
        assert!(map.matches_runtime_backings(
            workspace(),
            map.hgatp_root(),
            control(),
            memory,
            &ledger
        ));
        assert_eq!(
            memory.abort(&mut ledger, request),
            Err(WorkspaceMemoryError::WrongState)
        );
        assert_eq!(ledger.stats().live_workspace_frames, 1);

        // Exercise the real original data plane on the full committed range. Corrupting the
        // G-stage leaf must fail before either bytes, parent charge or the physical lease move.
        let usage = memory.usage();
        mid.0[index] |= PTE_X;
        assert_eq!(
            memory.release(&mut ledger, request, &mut map),
            Err(WorkspaceMemoryError::LedgerInvariant)
        );
        assert_eq!(memory.usage(), usage);
        assert_eq!(unsafe { ram.0.add(7 * 4096).read() }, 0x5a);
        mid.0[index] = expected;
        let sibling = MemoryOperationRequest {
            operation_id: 4,
            ..neighbor
        };
        memory.prepare(&mut ledger, sibling).unwrap();
        memory.commit(&ledger, sibling).unwrap();
        memory.materialize(&ledger, sibling, 9, &mut map).unwrap();
        unsafe { ram.0.add(9 * 4096).write(0x33) };
        let sent_release =
            WorkspaceMemoryPage::request(WorkspaceMemoryAction::Release, request).unwrap();
        let mut reply = sent_release.encode().unwrap();
        memory
            .exchange_page(&mut ledger, &mut reply, &mut map)
            .unwrap();
        let released = WorkspaceMemoryPage::parse_digest_verified(&reply).unwrap();
        assert_eq!(released.state(), Some(MemoryOperationState::Released));
        assert_eq!(released.correlation_digest(), sent_release.message_digest());
        assert!(
            unsafe { core::slice::from_raw_parts(ram.0.add(7 * 4096), 2 * 4096) }
                .iter()
                .all(|b| *b == 0)
        );
        assert_eq!(unsafe { ram.0.add(9 * 4096).read() }, 0x33);
        assert_eq!(mid.0[index], expected); // the sibling still owns this G-stage leaf
        assert_eq!(memory.usage().preserve_pages, 1);
        assert_eq!(memory.usage().resident_pages, 2);
        assert!(map.matches_runtime_backings(
            workspace(),
            map.hgatp_root(),
            control(),
            memory,
            &ledger
        ));
        let replacement = MemoryOperationRequest {
            operation_id: 5,
            range: PageRange {
                base_page: 7,
                page_count: 1,
            },
            ..request
        };
        memory.prepare(&mut ledger, replacement).unwrap();
        memory.commit(&ledger, replacement).unwrap();
        memory
            .materialize(&ledger, replacement, 7, &mut map)
            .unwrap();
        unsafe { ram.0.add(7 * 4096).write(0x77) };
        reply = sent_release.encode().unwrap();
        memory
            .exchange_page(&mut ledger, &mut reply, &mut map)
            .unwrap();
        assert_eq!(
            WorkspaceMemoryPage::parse_digest_verified(&reply).unwrap(),
            released
        );
        assert_eq!(unsafe { ram.0.add(7 * 4096).read() }, 0x77); // old release cannot scrub the new range
        memory.release(&mut ledger, replacement, &mut map).unwrap();
        let dormant = MemoryOperationRequest {
            operation_id: 6,
            range: PageRange {
                base_page: 10,
                page_count: 1,
            },
            ..replacement
        };
        memory.prepare(&mut ledger, dormant).unwrap();
        memory.release(&mut ledger, sibling, &mut map).unwrap();
        // The last Resident disappears while a Prepared promise still owns the extent. Its
        // lease stays, but retaining its G-stage leaf would contradict the original journal.
        assert_eq!(mid.0[index], 0);
        assert_eq!(ledger.stats().live_workspace_frames, 1);
        assert_eq!(memory.usage().preserve_pages, 1);
        assert_eq!(memory.usage().resident_pages, 1);
        assert!(map.matches_runtime_backings(
            workspace(),
            map.hgatp_root(),
            control(),
            memory,
            &ledger
        ));
        memory.commit(&ledger, dormant).unwrap();
        memory.materialize(&ledger, dormant, 10, &mut map).unwrap();
        assert_eq!(mid.0[index], expected);
        memory.release(&mut ledger, dormant, &mut map).unwrap();
        assert_eq!(mid.0[index], 0);
        assert!(
            unsafe { core::slice::from_raw_parts(ram.0, MEGAPAGE_BYTES) }
                .iter()
                .all(|b| *b == 0)
        );
        assert_eq!(ledger.stats().live_workspace_frames, 0);
        assert_eq!(memory.usage().preserve_pages, 0);
        assert_eq!(memory.usage().resident_pages, 1);
        assert!(map.matches_runtime_backings(
            workspace(),
            map.hgatp_root(),
            control(),
            memory,
            &ledger
        ));
        let fresh = MemoryOperationRequest {
            operation_id: 7,
            ..replacement
        };
        memory.prepare(&mut ledger, fresh).unwrap();
        memory.commit(&ledger, fresh).unwrap();
        let new_backing = memory.materialize(&ledger, fresh, 7, &mut map).unwrap();
        assert_eq!(
            new_backing.guest_physical_address,
            backing.guest_physical_address
        );
        assert!(new_backing.lease_epoch > backing.lease_epoch);
        assert_eq!(
            memory.materialize(&ledger, request, 7, &mut map),
            Err(WorkspaceMemoryError::WrongState)
        );
        memory.release(&mut ledger, fresh, &mut map).unwrap();
        memory.release(&mut ledger, reserve, &mut map).unwrap();
        assert_eq!(
            memory.usage(),
            WorkspaceMemoryUsage {
                virtual_pages: 1,
                preserve_pages: 0,
                resident_pages: 1
            }
        );
        // The same actual aperture now serves a distinct clean-cache object. Retire only
        // terminal private receipts; cache residency must not inherit Preserve accounting.
        for old in [
            reserve,
            request,
            neighbor,
            sibling,
            replacement,
            dormant,
            fresh,
        ] {
            memory.acknowledge(&ledger, old).unwrap();
        }
        for (iteration, execute) in [false, true].into_iter().enumerate() {
            let parent = MemoryOperationRequest {
                operation_id: 8 + iteration as u64 * 2,
                object: MemoryObjectIdentity {
                    slot: 2 + iteration as u32,
                    generation: 1,
                },
                mapping: MappingIdentity {
                    id: 2 + iteration as u64,
                    epoch: 1,
                },
                range: PageRange {
                    base_page: 0,
                    page_count: 2,
                },
                ..reserve
            };
            memory.prepare(&mut ledger, parent).unwrap();
            memory.commit(&ledger, parent).unwrap();
            let cache = MemoryOperationRequest {
                operation_id: parent.operation_id + 1,
                method: MemoryMethod::CacheResident { execute },
                ..parent
            };
            memory.prepare(&mut ledger, cache).unwrap();
            memory.commit(&ledger, cache).unwrap();
            let first = memory.materialize(&ledger, cache, 0, &mut map).unwrap();
            assert_eq!(
                memory.seal(&ledger, cache, &mut map),
                Err(WorkspaceMemoryError::WrongState)
            );
            assert_eq!(mid.0[index], leaf_pte(ram.0 as usize, PTE_PRIVATE_RW));
            let second = memory.materialize(&ledger, cache, 1, &mut map).unwrap();
            let usage = memory.usage();
            for (page_index, backing, mut payload) in [(0, first, [0x91]), (1, second, [0x92])] {
                let write =
                    WorkspaceMemoryPage::cache_write_request(cache, page_index, backing, &payload)
                        .unwrap();
                let mut wire = write.encode().unwrap();
                memory
                    .exchange_page_with_scratch(&mut ledger, &mut wire, &mut payload, &mut map)
                    .unwrap();
                let response = WorkspaceMemoryPage::parse_digest_verified(&wire).unwrap();
                assert_eq!(
                    response.status(),
                    shared::workspace_memory_gateway::WorkspaceMemoryStatus::Success
                );
                assert_eq!(response.state(), Some(MemoryOperationState::Committed));
                // Replaying the exact copy is effect-idempotent and never recharges residency.
                wire = write.encode().unwrap();
                memory
                    .exchange_page_with_scratch(&mut ledger, &mut wire, &mut payload, &mut map)
                    .unwrap();
                assert_eq!(memory.usage(), usage);
                let actual = unsafe {
                    core::slice::from_raw_parts(ram.0.add(page_index as usize * 4096), 4096)
                };
                assert_eq!(actual[0], payload[0]);
                assert!(actual[1..].iter().all(|byte| *byte == 0));
                // A valid request page cannot authenticate different private scratch bytes.
                wire = write.encode().unwrap();
                memory
                    .exchange_page_with_scratch(&mut ledger, &mut wire, &mut [0xff], &mut map)
                    .unwrap();
                assert_ne!(
                    WorkspaceMemoryPage::parse_digest_verified(&wire)
                        .unwrap()
                        .status(),
                    shared::workspace_memory_gateway::WorkspaceMemoryStatus::Success
                );
                assert_eq!(actual[0], payload[0]);
            }
            let seal = WorkspaceMemoryPage::request(WorkspaceMemoryAction::Seal, cache).unwrap();
            let mut wire = seal.encode().unwrap();
            memory
                .exchange_page(&mut ledger, &mut wire, &mut map)
                .unwrap();
            let sealed = WorkspaceMemoryPage::parse_digest_verified(&wire).unwrap();
            assert_eq!(sealed.state(), Some(MemoryOperationState::Sealed));
            let readonly = leaf_pte(ram.0 as usize, PTE_SOURCE | if execute { PTE_X } else { 0 });
            assert_eq!(mid.0[index], readonly);
            assert_eq!(mid.0[index] & PTE_W, 0);
            for (page_index, backing, expected) in [(0, first, 0x91), (1, second, 0x92)] {
                let read =
                    WorkspaceMemoryPage::cache_read_request(cache, page_index, backing).unwrap();
                for _ in 0..2 {
                    let mut wire = read.encode().unwrap();
                    let mut scratch = [0xff; 4096];
                    memory
                        .exchange_page_with_scratch(&mut ledger, &mut wire, &mut scratch, &mut map)
                        .unwrap();
                    let response = WorkspaceMemoryPage::parse_digest_verified(&wire).unwrap();
                    assert_eq!(response.state(), Some(MemoryOperationState::Sealed));
                    assert_eq!(response.correlation_digest(), read.message_digest());
                    assert_eq!(response.resident(), Some(backing));
                    assert_eq!(scratch[0], expected);
                    assert!(scratch[1..].iter().all(|b| *b == 0));
                    assert_eq!(
                        response.payload_digest(),
                        shared::workspace_memory_gateway::cache_page_read_digest(&scratch)
                    );
                    assert_eq!(memory.usage(), usage);
                    assert_eq!(mid.0[index], readonly);
                }
            }
            let write = WorkspaceMemoryPage::cache_write_request(cache, 0, first, &[0xff]).unwrap();
            let mut rejected = write.encode().unwrap();
            memory
                .exchange_page_with_scratch(&mut ledger, &mut rejected, &mut [0xff], &mut map)
                .unwrap();
            assert_ne!(
                WorkspaceMemoryPage::parse_digest_verified(&rejected)
                    .unwrap()
                    .status(),
                shared::workspace_memory_gateway::WorkspaceMemoryStatus::Success
            );
            assert_eq!(unsafe { ram.0.read() }, 0x91);
            assert!(map.matches_runtime_backings(
                workspace(),
                map.hgatp_root(),
                control(),
                memory,
                &ledger
            ));
            assert_eq!(memory.usage().preserve_pages, 0);
            assert_eq!(memory.usage().resident_pages, 3);
            // Lost Seal/Commit/Materialize replies cannot regress permissions or zero bytes.
            wire = seal.encode().unwrap();
            memory
                .exchange_page(&mut ledger, &mut wire, &mut map)
                .unwrap();
            assert_eq!(
                WorkspaceMemoryPage::parse_digest_verified(&wire).unwrap(),
                sealed
            );
            assert_eq!(
                memory.commit(&ledger, cache).unwrap().state,
                MemoryOperationState::Sealed
            );
            assert_eq!(
                memory.materialize(&ledger, cache, 0, &mut map).unwrap(),
                first
            );
            assert_eq!(unsafe { ram.0.read() }, 0x91);
            assert_eq!(unsafe { ram.0.add(4096).read() }, 0x92);
            let before = memory.usage();
            let operation_before = memory.observe(cache).unwrap();
            let ledger_snapshot = |stats: crate::frame_ledger::LedgerStats| {
                (
                    stats.source_ram_ranges,
                    stats.raw_ram_bytes,
                    stats.alignment_tail_bytes,
                    stats.frames,
                    stats.reserved,
                    stats.allocated,
                    stats.free,
                    stats.legacy_runtime_frames,
                    stats.live_boot_frames,
                    stats.live_workspace_frames,
                    stats.quarantined_frames,
                )
            };
            let ledger_before = ledger_snapshot(ledger.stats());
            let lease_before = {
                let (lease, access) = memory
                    .mapped_extent(&ledger, workspace(), 0)
                    .unwrap()
                    .unwrap();
                (lease.extent(), lease.epoch(), lease.workspace(), access)
            };
            let ram_before =
                blake3::hash(unsafe { core::slice::from_raw_parts(ram.0, MEGAPAGE_BYTES) });
            mid.0[index] |= PTE_W;
            let read = WorkspaceMemoryPage::cache_read_request(cache, 0, first).unwrap();
            let mut wire = read.encode().unwrap();
            let mut scratch = [0xff; 4096];
            memory
                .exchange_page_with_scratch(&mut ledger, &mut wire, &mut scratch, &mut map)
                .unwrap();
            let response = WorkspaceMemoryPage::parse_digest_verified(&wire).unwrap();
            assert_eq!(
                response.status(),
                shared::workspace_memory_gateway::WorkspaceMemoryStatus::Failed
            );
            assert_eq!(response.payload_bytes(), 0);
            assert_eq!(response.payload_digest(), [0; 32]);
            assert!(scratch.iter().all(|byte| *byte == 0));
            assert_eq!(memory.observe(cache).unwrap(), operation_before);
            assert_eq!(memory.usage(), before);
            assert_eq!(ledger_snapshot(ledger.stats()), ledger_before);
            let (lease, access) = memory
                .mapped_extent(&ledger, workspace(), 0)
                .unwrap()
                .unwrap();
            assert_eq!(
                (lease.extent(), lease.epoch(), lease.workspace(), access),
                lease_before
            );
            assert_eq!(mid.0[index], readonly | PTE_W);
            assert_eq!(
                blake3::hash(unsafe { core::slice::from_raw_parts(ram.0, MEGAPAGE_BYTES) }),
                ram_before
            );
            assert_eq!(
                memory.release(&mut ledger, cache, &mut map),
                Err(WorkspaceMemoryError::LedgerInvariant)
            );
            assert_eq!(memory.usage(), before);
            assert_eq!(unsafe { ram.0.read() }, 0x91);
            mid.0[index] = readonly;
            wire = read.encode().unwrap();
            scratch.fill(0xff);
            memory
                .exchange_page_with_scratch(&mut ledger, &mut wire, &mut scratch, &mut map)
                .unwrap();
            let response = WorkspaceMemoryPage::parse_digest_verified(&wire).unwrap();
            assert_eq!(
                response.status(),
                shared::workspace_memory_gateway::WorkspaceMemoryStatus::Success
            );
            assert_eq!(
                response.payload_digest(),
                shared::workspace_memory_gateway::cache_page_read_digest(&scratch)
            );
            assert_eq!(scratch[0], 0x91);
            assert!(scratch[1..].iter().all(|byte| *byte == 0));
            assert_eq!(memory.observe(cache).unwrap(), operation_before);
            assert_eq!(memory.usage(), before);
            assert_eq!(ledger_snapshot(ledger.stats()), ledger_before);
            assert_eq!(mid.0[index], readonly);
            assert_eq!(
                memory.materialize(&ledger, cache, 0, &mut map).unwrap(),
                first
            );
            memory.release(&mut ledger, cache, &mut map).unwrap();
            assert_eq!(mid.0[index], 0);
            assert_eq!(ledger.stats().live_workspace_frames, 0);
            assert_eq!(memory.usage().resident_pages, 1);
            assert_eq!(memory.usage().preserve_pages, 0);
            assert!(
                unsafe { core::slice::from_raw_parts(ram.0, MEGAPAGE_BYTES) }
                    .iter()
                    .all(|byte| *byte == 0)
            );
            memory.release(&mut ledger, parent, &mut map).unwrap();
            memory.acknowledge(&ledger, cache).unwrap();
            memory.acknowledge(&ledger, parent).unwrap();
        }
    }

    #[test]
    fn real_aperture_partial_decommit_preserves_recommitted_hole() {
        use crate::frame_ledger::{FrameLedger, Interval};
        use crate::workspace_memory::*;
        use core::mem::MaybeUninit;
        use shared::resource_policy::MemoryPageLimits;
        use std::alloc::{alloc, dealloc, Layout};

        struct Ram(*mut u8, Layout);
        impl Drop for Ram {
            fn drop(&mut self) {
                unsafe { dealloc(self.0, self.1) }
            }
        }

        let layout = Layout::from_size_align(MEGAPAGE_BYTES, MEGAPAGE_BYTES).unwrap();
        let ram = Ram(unsafe { alloc(layout) }, layout);
        assert!(!ram.0.is_null());
        unsafe { core::ptr::write_bytes(ram.0, 0xa5, MEGAPAGE_BYTES) };
        let interval = Interval::from_start_bytes(ram.0 as usize, MEGAPAGE_BYTES).unwrap();
        let mut ledger = FrameLedger::build(&[interval], &[]).unwrap();
        let mut storage = MaybeUninit::<WorkspaceMemoryJournal<8, 2>>::uninit();
        let memory = WorkspaceMemoryJournal::init_in_place(&mut storage);
        memory
            .bind(
                &mut ledger,
                WorkspaceMemoryBinding {
                    machine_policy_epoch: 1,
                    boot_service_set_policy_digest: [1; 32],
                    boot_generation: 1,
                    logical_workspace_id: 1,
                    logical_workspace_generation: 1,
                    physical_workspace: workspace(),
                    limits: MemoryPageLimits {
                        virtual_pages: 1024,
                        preserve_pages: 16,
                        resident_pages: 4,
                    },
                    reserves: shared::boot_policy::MachineMemoryReserves {
                        machine_pages: 0,
                        workspace_pages: 0,
                        pager_pages: 0,
                        reclaim_pages: 0,
                    },
                },
                WorkspaceMemoryUsage {
                    virtual_pages: 1,
                    preserve_pages: 0,
                    resident_pages: 1,
                },
            )
            .unwrap();
        let reserve = MemoryOperationRequest {
            operation_id: 1,
            machine_policy_epoch: 1,
            boot_generation: 1,
            logical_workspace_id: 1,
            logical_workspace_generation: 1,
            workspace: workspace(),
            object: MemoryObjectIdentity {
                slot: 1,
                generation: 1,
            },
            mapping: MappingIdentity { id: 1, epoch: 1 },
            range: PageRange {
                base_page: 0,
                page_count: 512,
            },
            method: MemoryMethod::VirtualReserve {
                guard_low_pages: 0,
                guard_high_pages: 0,
            },
        };
        memory.prepare(&mut ledger, reserve).unwrap();
        memory.commit(&ledger, reserve).unwrap();
        let preserve = MemoryOperationRequest {
            operation_id: 2,
            range: PageRange {
                base_page: 7,
                page_count: 3,
            },
            method: MemoryMethod::PreserveCommit,
            ..reserve
        };
        memory.prepare(&mut ledger, preserve).unwrap();
        memory.commit(&ledger, preserve).unwrap();

        let mut root = Root([0; ROOT_ENTRIES]);
        let mut mid = Mid([0; MID_ENTRIES], [0; PRIVATE_L0_ENTRIES]);
        let mut map = commit_aperture(
            prepare_aperture(tables(&mut root, &mut mid), source(), control(), resident()).unwrap(),
        );
        let close = map.preflight_close_source().unwrap();
        map.commit_close_source(close);
        memory.materialize(&ledger, preserve, 7, &mut map).unwrap();
        memory.materialize(&ledger, preserve, 8, &mut map).unwrap();
        memory.materialize(&ledger, preserve, 9, &mut map).unwrap();
        unsafe {
            ram.0.add(7 * 4096).write(0x17);
            ram.0.add(8 * 4096).write(0x18);
            ram.0.add(9 * 4096).write(0x19);
        }
        let leaf = mid.0[RESIDENT_MID_INDEX + RESIDENT_LEAF_COUNT];

        let discard = MemoryOperationRequest {
            operation_id: 3,
            range: PageRange {
                base_page: 8,
                page_count: 1,
            },
            method: MemoryMethod::Decommit,
            ..preserve
        };
        memory.prepare(&mut ledger, discard).unwrap();
        memory
            .commit_decommit(&mut ledger, discard, &mut map)
            .unwrap();
        assert_eq!(unsafe { ram.0.add(7 * 4096).read() }, 0x17);
        assert!(
            unsafe { core::slice::from_raw_parts(ram.0.add(8 * 4096), 4096) }
                .iter()
                .all(|byte| *byte == 0)
        );
        assert_eq!(unsafe { ram.0.add(9 * 4096).read() }, 0x19);
        assert_eq!(mid.0[RESIDENT_MID_INDEX + RESIDENT_LEAF_COUNT], leaf);

        let replacement = MemoryOperationRequest {
            operation_id: 4,
            range: PageRange {
                base_page: 8,
                page_count: 1,
            },
            method: MemoryMethod::PreserveCommit,
            ..preserve
        };
        memory.prepare(&mut ledger, replacement).unwrap();
        memory.commit(&ledger, replacement).unwrap();
        memory
            .materialize(&ledger, replacement, 8, &mut map)
            .unwrap();
        unsafe { ram.0.add(8 * 4096).write(0x77) };

        memory.release(&mut ledger, preserve, &mut map).unwrap();
        assert!(
            unsafe { core::slice::from_raw_parts(ram.0.add(7 * 4096), 4096) }
                .iter()
                .all(|byte| *byte == 0)
        );
        assert_eq!(unsafe { ram.0.add(8 * 4096).read() }, 0x77);
        assert!(
            unsafe { core::slice::from_raw_parts(ram.0.add(9 * 4096), 4096) }
                .iter()
                .all(|byte| *byte == 0)
        );
        assert_eq!(mid.0[RESIDENT_MID_INDEX + RESIDENT_LEAF_COUNT], leaf);

        assert_eq!(
            memory
                .commit_decommit(&mut ledger, discard, &mut map)
                .unwrap()
                .state,
            MemoryOperationState::Committed
        );
        assert_eq!(unsafe { ram.0.add(8 * 4096).read() }, 0x77);
        memory.release(&mut ledger, replacement, &mut map).unwrap();
        memory.release(&mut ledger, reserve, &mut map).unwrap();
        assert_eq!(
            memory.usage(),
            WorkspaceMemoryUsage {
                virtual_pages: 1,
                preserve_pages: 0,
                resident_pages: 1,
            }
        );
        assert_eq!(mid.0[RESIDENT_MID_INDEX + RESIDENT_LEAF_COUNT], 0);
        assert_eq!(ledger.stats().live_workspace_frames, 0);
        assert!(
            unsafe { core::slice::from_raw_parts(ram.0, MEGAPAGE_BYTES) }
                .iter()
                .all(|byte| *byte == 0)
        );
    }

    #[test]
    fn resident_workspace_must_match_tables_before_any_leaf_is_published() {
        for wrong_workspace in [
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            WorkspaceResourceIdentity::new(0, 2).unwrap(),
        ] {
            let mut root = Root([0; ROOT_ENTRIES]);
            let mut mid = Mid([0; MID_ENTRIES], [0; PRIVATE_L0_ENTRIES]);
            let backing = BootResidentArenaBacking::for_test(
                wrong_workspace,
                resident_backing().reservation_epoch(),
                resident_backing().host_start(),
                resident_backing().backing_bytes(),
            );
            assert!(matches!(
                prepare_aperture(
                    tables(&mut root, &mut mid),
                    source(),
                    control(),
                    BootResidentArenaReservation::for_test(backing),
                ),
                Err(BootPrivateApertureError::InvalidBacking)
            ));
            assert!(root.0.iter().all(|entry| *entry == 0));
            assert!(mid.0.iter().all(|entry| *entry == 0));
            assert!(mid.1.iter().all(|entry| *entry == 0));
        }
    }

    #[test]
    fn resident_workspace_is_rechecked_before_and_after_source_closure() {
        let mut root = Root([0; ROOT_ENTRIES]);
        let mut mid = Mid([0; MID_ENTRIES], [0; PRIVATE_L0_ENTRIES]);
        let prepared =
            prepare_aperture(tables(&mut root, &mut mid), source(), control(), resident()).unwrap();
        let mut live = commit_aperture(prepared);
        for source_closed in [false, true] {
            if source_closed {
                let close = live.preflight_close_source().unwrap();
                live.commit_close_source(close);
            }
            let wrong = BootResidentArenaBacking::for_test(
                WorkspaceResourceIdentity::new(0, 2).unwrap(),
                resident_backing().reservation_epoch(),
                resident_backing().host_start(),
                resident_backing().backing_bytes(),
            );
            let mut wrong = BootResidentArenaReservation::for_test(wrong);
            wrong.commit_published();
            let owned = core::mem::replace(&mut live.resident, wrong);
            let root_before = root.0;
            let mid_before = mid.0;
            assert_eq!(
                live.resident_backing(),
                Err(BootPrivateApertureError::InvalidBacking)
            );
            assert!(!live.matches_trap_provenance(workspace(), root.0.as_ptr() as usize));
            assert_eq!(root.0, root_before);
            assert_eq!(mid.0, mid_before);
            live.resident = owned;
            assert!(live.matches_trap_provenance(workspace(), root.0.as_ptr() as usize));
        }
    }

    #[test]
    fn source_control_and_resident_publish_on_one_private_branch_then_source_closes() {
        let mut root = Root([0; ROOT_ENTRIES]);
        let mut mid = Mid([0; MID_ENTRIES], [0; PRIVATE_L0_ENTRIES]);
        let prepared =
            prepare_aperture(tables(&mut root, &mut mid), source(), control(), resident()).unwrap();
        assert_eq!(root.0[SOURCE_ROOT_INDEX], 0);
        let mut live = commit_aperture(prepared);

        assert_eq!(live.source_window_id(), 7);
        assert_eq!(live.source_window_bytes(), 4 * 1024 * 1024);
        assert_eq!(live.visible_source_bytes(), 3 * 1024 * 1024);
        assert_eq!(
            root.0[SOURCE_ROOT_INDEX],
            table_pte(mid.0.as_ptr() as usize)
        );
        assert_eq!(mid.0[0], table_pte(mid.1.as_ptr() as usize));
        assert_eq!(mid.0[1], table_pte(mid.1.as_ptr() as usize + TABLE_BYTES));
        assert_eq!(mid.1[0], leaf_pte(source().hpa_start(), PTE_SOURCE));
        assert_eq!(
            mid.1[1],
            leaf_pte(source().hpa_start() + SOURCE_PAGE_BYTES, PTE_SOURCE)
        );
        assert_eq!(
            mid.0[CONTROL_MID_INDEX],
            table_pte(mid.1.as_ptr() as usize + SOURCE_L0_TABLE_COUNT * TABLE_BYTES)
        );
        assert_eq!(mid.1[0] & (PTE_W | PTE_X | PTE_D), 0);
        assert_eq!(mid.0[CONTROL_MID_INDEX] & PTE_X, 0);
        assert_eq!(mid.0[CONTROL_MID_INDEX] & 0x3ff, PTE_V);
        assert_eq!(
            mid.1[SOURCE_PAGE_CEILING],
            leaf_pte(control().hpa_start(), PTE_PRIVATE_RW)
        );
        for index in 0..RESIDENT_LEAF_COUNT {
            assert_eq!(
                mid.0[RESIDENT_MID_INDEX + index],
                leaf_pte(
                    resident_backing().host_start() + index * MEGAPAGE_BYTES,
                    PTE_RESIDENT_RWX,
                )
            );
            assert_ne!(mid.0[RESIDENT_MID_INDEX + index] & PTE_X, 0);
            assert_ne!(mid.0[RESIDENT_MID_INDEX + index] & (PTE_W | PTE_D), 0);
        }

        let close = live.preflight_close_source().unwrap();
        let receipt = live.commit_close_source(close);
        assert_eq!(receipt.source_window_id(), 7);
        assert_eq!(receipt.source_window_bytes(), 4 * 1024 * 1024);
        assert_eq!(mid.0[0], 0);
        assert_eq!(mid.0[1], 0);
        assert_ne!(root.0[SOURCE_ROOT_INDEX], 0);
        assert_ne!(mid.0[CONTROL_MID_INDEX], 0);
        assert_ne!(mid.0[RESIDENT_MID_INDEX], 0);
        assert_ne!(mid.0[RESIDENT_MID_INDEX + 1], 0);
        assert!(matches!(
            live.preflight_close_source(),
            Err(BootPrivateApertureError::WrongState)
        ));
        assert!(live.matches_trap_provenance(workspace(), live.hgatp_root()));

        mid.0[CONTROL_MID_INDEX] ^= PTE_X;
        assert!(!live.matches_trap_provenance(workspace(), live.hgatp_root()));
        mid.0[CONTROL_MID_INDEX] ^= PTE_X;
        mid.0[RESIDENT_MID_INDEX + 1] ^= PTE_X;
        assert!(!live.matches_trap_provenance(workspace(), live.hgatp_root()));
        mid.0[RESIDENT_MID_INDEX + 1] ^= PTE_X;
        drop(live);
        assert_eq!(root.0[SOURCE_ROOT_INDEX], 0);
        assert!(mid.0.iter().all(|entry| *entry == 0));
        assert!(mid.1.iter().all(|entry| *entry == 0));
    }

    #[test]
    fn conflict_or_corruption_never_partially_mutates_tables() {
        let mut root = Root([0; ROOT_ENTRIES]);
        let mut mid = Mid([0; MID_ENTRIES], [0; PRIVATE_L0_ENTRIES]);
        mid.0[9] = 0x55;
        let result = prepare_aperture(tables(&mut root, &mut mid), source(), control(), resident());
        assert!(matches!(
            result,
            Err(BootPrivateApertureError::MappingConflict)
        ));
        assert_eq!(root.0[SOURCE_ROOT_INDEX], 0);
        assert_eq!(mid.0[9], 0x55);

        mid.0[9] = 0;
        let live = commit_aperture(
            prepare_aperture(tables(&mut root, &mut mid), source(), control(), resident()).unwrap(),
        );
        mid.0[0] ^= PTE_W;
        assert!(matches!(
            live.preflight_close_source(),
            Err(BootPrivateApertureError::MappingCorrupt)
        ));
        assert_ne!(mid.0[0], 0);
        assert_ne!(mid.0[CONTROL_MID_INDEX], 0);
    }

    #[test]
    fn backing_alias_misalignment_and_oversize_are_rejected() {
        let mut root = Root([0; ROOT_ENTRIES]);
        let mut mid = Mid([0; MID_ENTRIES], [0; PRIVATE_L0_ENTRIES]);
        let alias = BootHandoffControlBacking::for_test(
            8,
            source().hpa_start() + MEGAPAGE_BYTES,
            MEGAPAGE_BYTES,
        );
        assert!(matches!(
            prepare_aperture(tables(&mut root, &mut mid), source(), alias, resident()),
            Err(BootPrivateApertureError::InvalidBacking)
        ));

        let bad = BootSourceApertureBacking::for_test(
            7,
            source().hpa_start() + 1,
            source().window_bytes(),
            source().visible_bytes(),
        );
        assert_eq!(
            validate_backings(bad, control(), resident_backing()),
            Err(BootPrivateApertureError::InvalidBacking)
        );
        let oversized = BootSourceApertureBacking::for_test(
            7,
            source().hpa_start(),
            BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES as usize + MEGAPAGE_BYTES,
            1,
        );
        assert_eq!(
            validate_backings(oversized, control(), resident_backing()),
            Err(BootPrivateApertureError::InvalidBacking)
        );
        let resident_alias = BootResidentArenaBacking::for_test(
            workspace(),
            9,
            control().hpa_start(),
            BOOT_PRIVATE_RESIDENT_ARENA_BYTES as usize,
        );
        assert_eq!(
            validate_backings(source(), control(), resident_alias),
            Err(BootPrivateApertureError::InvalidBacking)
        );
        let resident_misaligned = BootResidentArenaBacking::for_test(
            workspace(),
            9,
            resident_backing().host_start() + 4096,
            BOOT_PRIVATE_RESIDENT_ARENA_BYTES as usize,
        );
        assert_eq!(
            validate_backings(source(), control(), resident_misaligned),
            Err(BootPrivateApertureError::InvalidBacking)
        );

        let resident_over_tables = BootResidentArenaBacking::for_test(
            workspace(),
            9,
            (root.0.as_ptr() as usize) & !(MEGAPAGE_BYTES - 1),
            BOOT_PRIVATE_RESIDENT_ARENA_BYTES as usize,
        );
        assert_eq!(
            validate_table_backing_separation(
                &tables(&mut root, &mut mid),
                source(),
                control(),
                resident_over_tables,
            ),
            Err(BootPrivateApertureError::InvalidTableOwnership)
        );
    }

    #[test]
    fn session_correlates_bind_terminal_and_returns_exact_retry_bytes() {
        let (mut session, source_bytes) = session();
        let source_response = parsed(&source_bytes);
        let bind_bytes = bind_request(source_response);
        let bind_page = parsed(&bind_bytes);
        let binding = session.validate_bind_request(bind_page).unwrap();
        let bound = InventoryBoundReceipt::from_test(binding, 2).unwrap();
        let bound_bytes = session.commit_bound(bind_bytes, bind_page, bound);

        assert_eq!(session.exact_retry(&bind_bytes), Some(bound_bytes));
        let bound_response = parsed(&bound_bytes);
        assert_eq!(
            bound_response.correlation_digest(),
            bind_page.message_digest()
        );
        assert_eq!(bound_response.binding_digest(), bound.binding_digest());

        let terminal_bytes = terminal_request(
            bound_response,
            HandoffOperation::CommitMaterialized,
            [0x31; 32],
            [0x32; 32],
        );
        let terminal_page = parsed(&terminal_bytes);
        assert_eq!(
            session.validate_terminal_request(terminal_page),
            Ok((bound, HandoffOperation::CommitMaterialized))
        );
        let terminal_parts = session.terminal_response(terminal_page, 3).unwrap();
        assert_eq!(terminal_parts.inventory_transition_sequence, 3);
        assert_eq!(
            terminal_parts.correlation_digest,
            terminal_page.message_digest()
        );
        assert_ne!(terminal_parts.receipt_digest, [0; 32]);
        assert_eq!(terminal_parts.root_set_digest, [0x32; 32]);
        assert!(BootPrivateHandoffPage::new(terminal_parts).is_ok());
    }

    #[test]
    fn session_rejects_uncorrelated_stale_and_cross_phase_requests() {
        let (mut session, source_bytes) = session();
        let source_response = parsed(&source_bytes);
        let mut uncorrelated = parsed(&bind_request(source_response)).parts();
        uncorrelated.correlation_digest[0] ^= 1;
        let uncorrelated = encode_handoff_page(uncorrelated).unwrap();
        assert_eq!(
            session.validate_bind_request(parsed(&uncorrelated)),
            Err(BootPrivateHandoffOwnerError::InvalidRequest)
        );

        let bind_bytes = bind_request(source_response);
        let bind_page = parsed(&bind_bytes);
        let binding = session.validate_bind_request(bind_page).unwrap();
        let bound = InventoryBoundReceipt::from_test(binding, 2).unwrap();
        let bound_bytes = session.commit_bound(bind_bytes, bind_page, bound);
        let bound_response = parsed(&bound_bytes);

        let mut stale = parsed(&terminal_request(
            bound_response,
            HandoffOperation::CommitRolledBack,
            [0x41; 32],
            [0; 32],
        ))
        .parts();
        stale.inventory_transition_sequence = 1;
        let stale = encode_handoff_page(stale).unwrap();
        assert_eq!(
            session.validate_terminal_request(parsed(&stale)),
            Err(BootPrivateHandoffOwnerError::InvalidRequest)
        );
        assert_eq!(
            session.validate_bind_request(bind_page),
            Err(BootPrivateHandoffOwnerError::Conflict)
        );
    }

    #[test]
    fn private_doorbell_functions_are_exact_and_restrict_register_payload() {
        assert_eq!(
            BootPrivateHandoffFunction::from_raw(BootPrivateHandoffFunction::Exchange.raw()),
            Some(BootPrivateHandoffFunction::Exchange)
        );
        assert_eq!(
            BootPrivateHandoffFunction::from_raw(
                BootPrivateHandoffFunction::ResidentExchange.raw()
            ),
            Some(BootPrivateHandoffFunction::ResidentExchange)
        );
        assert_eq!(
            validate_exchange_doorbell(2, [0; 6]),
            if cfg!(feature = "c4-memory-import") {
                Ok(BootPrivateHandoffFunction::WorkspaceMemoryExchange)
            } else {
                Err(BootPrivateHandoffOwnerError::InvalidRequest)
            }
        );
        assert_eq!(
            validate_exchange_doorbell(3, [0; 6]),
            if cfg!(feature = "c4-memory-import") {
                Ok(BootPrivateHandoffFunction::LocalWorkspaceChannelBinding)
            } else {
                Err(BootPrivateHandoffOwnerError::InvalidRequest)
            }
        );
        assert_eq!(
            validate_exchange_doorbell(4, [0; 6]),
            Err(BootPrivateHandoffOwnerError::InvalidRequest)
        );
        let mut submit = [0; 6];
        submit[0] = shared::local_workspace_channel::HEADER_BYTES as u64;
        assert_eq!(
            validate_exchange_doorbell(4, submit),
            if cfg!(feature = "c4-memory-import") {
                Ok(BootPrivateHandoffFunction::LocalWorkspaceChannelSubmit)
            } else {
                Err(BootPrivateHandoffOwnerError::InvalidRequest)
            }
        );
        for function in 5..=6 {
            assert_eq!(
                validate_exchange_doorbell(function, [0; 6]),
                if cfg!(feature = "c4-memory-import") {
                    Ok(BootPrivateHandoffFunction::from_raw(function).unwrap())
                } else {
                    Err(BootPrivateHandoffOwnerError::InvalidRequest)
                }
            );
        }
        for index in 0..6 {
            let mut arguments = [0; 6];
            arguments[index] = 1;
            for function in 0..=3 {
                assert_eq!(
                    validate_exchange_doorbell(function, arguments),
                    Err(BootPrivateHandoffOwnerError::InvalidRequest)
                );
            }
        }
    }
}
