//! C3 boot-private G-stage aperture authority.
//!
//! The source and mailbox backing remain owned by `boot_reservation`; this module owns only the
//! exact page-table publication and removal facts for one SYSTEM boot workspace. It deliberately
//! has no legacy `GuestContext` adapter and is not reachable through the ordinary device gateway.

#![allow(dead_code)]

use core::ptr::NonNull;
#[cfg(not(target_arch = "riscv64"))]
use core::sync::atomic::{compiler_fence, Ordering};

use shared::boot_private_handoff::{
    BOOT_PRIVATE_CONTROL_BACKING_BYTES, BOOT_PRIVATE_CONTROL_WINDOW_BASE,
    BOOT_PRIVATE_SOURCE_WINDOW_BASE, BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES,
};
use shared::device_gateway::WorkspaceResourceIdentity;

use crate::boot_reservation::{BootHandoffControlBacking, BootSourceApertureBacking};

const ROOT_ENTRIES: usize = 2048;
const MID_ENTRIES: usize = 512;
const ROOT_BYTES: usize = ROOT_ENTRIES * core::mem::size_of::<usize>();
const TABLE_BYTES: usize = MID_ENTRIES * core::mem::size_of::<usize>();
const MEGAPAGE_BYTES: usize = 2 * 1024 * 1024;
const MAX_HPA_EXCLUSIVE: usize = 1usize << 56;

const PTE_V: usize = 1 << 0;
const PTE_R: usize = 1 << 1;
const PTE_W: usize = 1 << 2;
const PTE_X: usize = 1 << 3;
const PTE_U: usize = 1 << 4;
const PTE_A: usize = 1 << 6;
const PTE_D: usize = 1 << 7;
const PTE_SOURCE: usize = PTE_V | PTE_R | PTE_U | PTE_A;
const PTE_CONTROL: usize = PTE_V | PTE_R | PTE_W | PTE_U | PTE_A | PTE_D;

const SOURCE_ROOT_INDEX: usize =
    (BOOT_PRIVATE_SOURCE_WINDOW_BASE as usize >> 30) & (ROOT_ENTRIES - 1);
const SOURCE_MID_INDEX: usize =
    (BOOT_PRIVATE_SOURCE_WINDOW_BASE as usize >> 21) & (MID_ENTRIES - 1);
const CONTROL_ROOT_INDEX: usize =
    (BOOT_PRIVATE_CONTROL_WINDOW_BASE as usize >> 30) & (ROOT_ENTRIES - 1);
const CONTROL_MID_INDEX: usize =
    (BOOT_PRIVATE_CONTROL_WINDOW_BASE as usize >> 21) & (MID_ENTRIES - 1);
const SOURCE_LEAF_CEILING: usize =
    BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES as usize / MEGAPAGE_BYTES;

const _: () = {
    assert!(core::mem::size_of::<usize>() == 8);
    assert!(ROOT_BYTES == 16 * 1024);
    assert!(TABLE_BYTES == 4096);
    assert!(SOURCE_ROOT_INDEX == CONTROL_ROOT_INDEX);
    assert!(SOURCE_MID_INDEX == 0);
    assert!(CONTROL_MID_INDEX == SOURCE_LEAF_CEILING);
    assert!(CONTROL_MID_INDEX < MID_ENTRIES);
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

/// Move-only ownership of one new boot workspace's root and dedicated private L1 table.
///
/// The constructor is unsafe because only the future C3 boot workspace page-table owner can prove
/// these tables are live, exclusive, host-physical-addressable in HS-Bare, and absent from every
/// other root. Until this aperture is closed, that owner must also keep the boot workspace on the
/// decision hart and never install this root on another hart; local `hfence.gvma` is therefore the
/// complete residency fence for this M1 profile. No wire value or ordinary gateway request can
/// construct this target.
pub(crate) struct BootWorkspaceGStageTables {
    workspace: WorkspaceResourceIdentity,
    root: NonNull<usize>,
    private_mid: NonNull<usize>,
}

impl BootWorkspaceGStageTables {
    pub(crate) unsafe fn from_owned_tables(
        workspace: WorkspaceResourceIdentity,
        root: NonNull<usize>,
        private_mid: NonNull<usize>,
    ) -> Result<Self, BootPrivateApertureError> {
        let root_addr = root.as_ptr() as usize;
        let mid_addr = private_mid.as_ptr() as usize;
        if workspace.generation() == 0 {
            return Err(BootPrivateApertureError::InvalidWorkspace);
        }
        if root_addr % ROOT_BYTES != 0
            || mid_addr % TABLE_BYTES != 0
            || !physical_range_valid(root_addr, ROOT_BYTES)
            || !physical_range_valid(mid_addr, TABLE_BYTES)
            || ranges_overlap(root_addr, ROOT_BYTES, mid_addr, TABLE_BYTES)?
        {
            return Err(BootPrivateApertureError::InvalidTableOwnership);
        }
        Ok(Self {
            workspace,
            root,
            private_mid,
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
    source_leaf_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ApertureState {
    SourceLive,
    SourceClosed,
}

/// Live mapping authority retained by the boot-private handoff owner. The source mapping can move
/// only once to `SourceClosed`; the independent control mapping remains live for final response.
pub(crate) struct BootPrivateApertureMap {
    tables: BootWorkspaceGStageTables,
    source: BootSourceApertureBacking,
    control: BootHandoffControlBacking,
    source_leaf_count: usize,
    state: ApertureState,
}

#[must_use = "source closure preflight must be followed by the infallible local commit"]
pub(crate) struct PreparedBootPrivateSourceClose {
    source_window_id: u64,
    source_leaf_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootPrivateSourceApertureClosed {
    source_window_id: u64,
    source_window_bytes: u64,
}

impl BootPrivateSourceApertureClosed {
    pub(crate) const fn source_window_id(self) -> u64 {
        self.source_window_id
    }

    pub(crate) const fn source_window_bytes(self) -> u64 {
        self.source_window_bytes
    }
}

pub(crate) fn prepare_aperture(
    tables: BootWorkspaceGStageTables,
    source: BootSourceApertureBacking,
    control: BootHandoffControlBacking,
) -> Result<PreparedBootPrivateAperture, BootPrivateApertureError> {
    validate_backings(source, control)?;
    validate_table_backing_separation(&tables, source, control)?;
    validate_tables_empty(&tables)?;
    let source_leaf_count = source.window_bytes() / MEGAPAGE_BYTES;
    Ok(PreparedBootPrivateAperture {
        tables,
        source,
        control,
        source_leaf_count,
    })
}

pub(crate) fn commit_aperture(prepared: PreparedBootPrivateAperture) -> BootPrivateApertureMap {
    assert_eq!(validate_backings(prepared.source, prepared.control), Ok(()));
    assert_eq!(
        validate_table_backing_separation(&prepared.tables, prepared.source, prepared.control,),
        Ok(())
    );
    assert_eq!(validate_tables_empty(&prepared.tables), Ok(()));
    let root = prepared.tables.root.as_ptr();
    let mid = prepared.tables.private_mid.as_ptr();
    // SAFETY: the move-only target proves exclusive ownership. All leaf writes happen while the
    // root branch is invalid; publishing the root entry last is the only mapping linearization.
    unsafe {
        core::ptr::write_bytes(mid, 0, MID_ENTRIES);
        for index in 0..prepared.source_leaf_count {
            let hpa = prepared.source.hpa_start() + index * MEGAPAGE_BYTES;
            mid.add(SOURCE_MID_INDEX + index)
                .write(leaf_pte(hpa, PTE_SOURCE));
        }
        mid.add(CONTROL_MID_INDEX)
            .write(leaf_pte(prepared.control.hpa_start(), PTE_CONTROL));
        mapping_release_fence();
        root.add(SOURCE_ROOT_INDEX).write(table_pte(mid as usize));
        hfence_gvma();
    }
    BootPrivateApertureMap {
        tables: prepared.tables,
        source: prepared.source,
        control: prepared.control,
        source_leaf_count: prepared.source_leaf_count,
        state: ApertureState::SourceLive,
    }
}

impl BootPrivateApertureMap {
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
            source_window_id: self.source_window_id(),
            source_leaf_count: self.source_leaf_count,
        })
    }

    pub(crate) fn commit_close_source(
        &mut self,
        prepared: PreparedBootPrivateSourceClose,
    ) -> BootPrivateSourceApertureClosed {
        assert_eq!(self.state, ApertureState::SourceLive);
        assert_eq!(prepared.source_window_id, self.source_window_id());
        assert_eq!(prepared.source_leaf_count, self.source_leaf_count);
        assert_eq!(validate_live_mapping(self), Ok(()));
        let mid = self.tables.private_mid.as_ptr();
        // SAFETY: preflight captured every exact leaf and the boot decision hart excludes an
        // interleaving mapper. Clearing all source leaves precedes the mandatory G-stage fence;
        // the independent control leaf and root branch remain valid.
        unsafe {
            for index in 0..self.source_leaf_count {
                mid.add(SOURCE_MID_INDEX + index).write(0);
            }
            mapping_release_fence();
            hfence_gvma();
        }
        self.state = ApertureState::SourceClosed;
        BootPrivateSourceApertureClosed {
            source_window_id: self.source_window_id(),
            source_window_bytes: self.source_window_bytes(),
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
            mapping_release_fence();
        }
    }
}

fn validate_backings(
    source: BootSourceApertureBacking,
    control: BootHandoffControlBacking,
) -> Result<(), BootPrivateApertureError> {
    if source.source_window_id() == 0
        || control.reservation_epoch() == 0
        || source.source_window_id() == control.reservation_epoch()
        || source.hpa_start() % MEGAPAGE_BYTES != 0
        || control.hpa_start() % MEGAPAGE_BYTES != 0
        || !physical_range_valid(source.hpa_start(), source.window_bytes())
        || !physical_range_valid(control.hpa_start(), control.backing_bytes())
        || source.window_bytes() == 0
        || source.window_bytes() % MEGAPAGE_BYTES != 0
        || source.window_bytes() > BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES as usize
        || source.visible_bytes() == 0
        || source.visible_bytes() > source.window_bytes()
        || control.backing_bytes() != BOOT_PRIVATE_CONTROL_BACKING_BYTES as usize
    {
        return Err(BootPrivateApertureError::InvalidBacking);
    }
    if ranges_overlap(
        source.hpa_start(),
        source.window_bytes(),
        control.hpa_start(),
        control.backing_bytes(),
    )? {
        return Err(BootPrivateApertureError::InvalidBacking);
    }
    Ok(())
}

fn validate_tables_empty(
    tables: &BootWorkspaceGStageTables,
) -> Result<(), BootPrivateApertureError> {
    let root_addr = tables.root.as_ptr() as usize;
    let mid_addr = tables.private_mid.as_ptr() as usize;
    if ranges_overlap(root_addr, ROOT_BYTES, mid_addr, TABLE_BYTES)? {
        return Err(BootPrivateApertureError::InvalidTableOwnership);
    }
    // SAFETY: the target's constructor proves both table allocations are live and exclusive.
    unsafe {
        if tables.root.as_ptr().add(SOURCE_ROOT_INDEX).read() != 0 {
            return Err(BootPrivateApertureError::MappingConflict);
        }
        for index in 0..MID_ENTRIES {
            if tables.private_mid.as_ptr().add(index).read() != 0 {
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
) -> Result<(), BootPrivateApertureError> {
    let root = tables.root.as_ptr() as usize;
    let mid = tables.private_mid.as_ptr() as usize;
    if ranges_overlap(root, ROOT_BYTES, source.hpa_start(), source.window_bytes())?
        || ranges_overlap(
            root,
            ROOT_BYTES,
            control.hpa_start(),
            control.backing_bytes(),
        )?
        || ranges_overlap(mid, TABLE_BYTES, source.hpa_start(), source.window_bytes())?
        || ranges_overlap(
            mid,
            TABLE_BYTES,
            control.hpa_start(),
            control.backing_bytes(),
        )?
    {
        return Err(BootPrivateApertureError::InvalidTableOwnership);
    }
    Ok(())
}

fn validate_live_mapping(map: &BootPrivateApertureMap) -> Result<(), BootPrivateApertureError> {
    let root = map.tables.root.as_ptr();
    let mid = map.tables.private_mid.as_ptr();
    // SAFETY: the live map retains the move-only table target for the full mapping lifetime.
    unsafe {
        if root.add(SOURCE_ROOT_INDEX).read() != table_pte(mid as usize) {
            return Err(BootPrivateApertureError::MappingCorrupt);
        }
        for index in 0..map.source_leaf_count {
            let hpa = map.source.hpa_start() + index * MEGAPAGE_BYTES;
            if mid.add(SOURCE_MID_INDEX + index).read() != leaf_pte(hpa, PTE_SOURCE) {
                return Err(BootPrivateApertureError::MappingCorrupt);
            }
        }
        for index in map.source_leaf_count..SOURCE_LEAF_CEILING {
            if mid.add(SOURCE_MID_INDEX + index).read() != 0 {
                return Err(BootPrivateApertureError::MappingCorrupt);
            }
        }
        if mid.add(CONTROL_MID_INDEX).read() != leaf_pte(map.control.hpa_start(), PTE_CONTROL) {
            return Err(BootPrivateApertureError::MappingCorrupt);
        }
        for index in (CONTROL_MID_INDEX + 1)..MID_ENTRIES {
            if mid.add(index).read() != 0 {
                return Err(BootPrivateApertureError::MappingCorrupt);
            }
        }
    }
    Ok(())
}

fn validate_closed_mapping(map: &BootPrivateApertureMap) -> Result<(), BootPrivateApertureError> {
    let root = map.tables.root.as_ptr();
    let mid = map.tables.private_mid.as_ptr();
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
        if mid.add(CONTROL_MID_INDEX).read() != leaf_pte(map.control.hpa_start(), PTE_CONTROL) {
            return Err(BootPrivateApertureError::MappingCorrupt);
        }
        for index in (CONTROL_MID_INDEX + 1)..MID_ENTRIES {
            if mid.add(index).read() != 0 {
                return Err(BootPrivateApertureError::MappingCorrupt);
            }
        }
    }
    Ok(())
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
    #[cfg(target_arch = "riscv64")]
    core::arch::asm!("hfence.gvma", options(nomem, nostack, preserves_flags));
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
    struct Mid([usize; MID_ENTRIES]);

    fn workspace() -> WorkspaceResourceIdentity {
        WorkspaceResourceIdentity::new(0, 1).unwrap()
    }

    fn source() -> BootSourceApertureBacking {
        BootSourceApertureBacking::for_test(7, 0x1_0000_0000, 4 * 1024 * 1024, 3 * 1024 * 1024)
    }

    fn control() -> BootHandoffControlBacking {
        BootHandoffControlBacking::for_test(8, 0x2_0000_0000, MEGAPAGE_BYTES)
    }

    fn tables(root: &mut Root, mid: &mut Mid) -> BootWorkspaceGStageTables {
        // SAFETY: the aligned test arrays are unique for the returned move-only target.
        unsafe {
            BootWorkspaceGStageTables::from_owned_tables(
                workspace(),
                NonNull::new(root.0.as_mut_ptr()).unwrap(),
                NonNull::new(mid.0.as_mut_ptr()).unwrap(),
            )
            .unwrap()
        }
    }

    #[test]
    fn source_and_control_publish_on_one_private_branch_then_source_closes() {
        let mut root = Root([0; ROOT_ENTRIES]);
        let mut mid = Mid([0; MID_ENTRIES]);
        let prepared = prepare_aperture(tables(&mut root, &mut mid), source(), control()).unwrap();
        assert_eq!(root.0[SOURCE_ROOT_INDEX], 0);
        let mut live = commit_aperture(prepared);

        assert_eq!(live.source_window_id(), 7);
        assert_eq!(live.source_window_bytes(), 4 * 1024 * 1024);
        assert_eq!(live.visible_source_bytes(), 3 * 1024 * 1024);
        assert_eq!(
            root.0[SOURCE_ROOT_INDEX],
            table_pte(mid.0.as_ptr() as usize)
        );
        assert_eq!(mid.0[0], leaf_pte(source().hpa_start(), PTE_SOURCE));
        assert_eq!(
            mid.0[1],
            leaf_pte(source().hpa_start() + MEGAPAGE_BYTES, PTE_SOURCE)
        );
        assert_eq!(
            mid.0[CONTROL_MID_INDEX],
            leaf_pte(control().hpa_start(), PTE_CONTROL)
        );
        assert_eq!(mid.0[0] & (PTE_W | PTE_X | PTE_D), 0);
        assert_eq!(mid.0[CONTROL_MID_INDEX] & PTE_X, 0);
        assert_ne!(mid.0[CONTROL_MID_INDEX] & (PTE_W | PTE_D), 0);

        let close = live.preflight_close_source().unwrap();
        let receipt = live.commit_close_source(close);
        assert_eq!(receipt.source_window_id(), 7);
        assert_eq!(receipt.source_window_bytes(), 4 * 1024 * 1024);
        assert_eq!(mid.0[0], 0);
        assert_eq!(mid.0[1], 0);
        assert_ne!(root.0[SOURCE_ROOT_INDEX], 0);
        assert_ne!(mid.0[CONTROL_MID_INDEX], 0);
        assert!(matches!(
            live.preflight_close_source(),
            Err(BootPrivateApertureError::WrongState)
        ));
        assert!(live.matches_trap_provenance(workspace(), live.hgatp_root()));

        mid.0[CONTROL_MID_INDEX] ^= PTE_X;
        assert!(!live.matches_trap_provenance(workspace(), live.hgatp_root()));
        mid.0[CONTROL_MID_INDEX] ^= PTE_X;
        drop(live);
        assert_eq!(root.0[SOURCE_ROOT_INDEX], 0);
        assert!(mid.0.iter().all(|entry| *entry == 0));
    }

    #[test]
    fn conflict_or_corruption_never_partially_mutates_tables() {
        let mut root = Root([0; ROOT_ENTRIES]);
        let mut mid = Mid([0; MID_ENTRIES]);
        mid.0[9] = 0x55;
        let result = prepare_aperture(tables(&mut root, &mut mid), source(), control());
        assert!(matches!(
            result,
            Err(BootPrivateApertureError::MappingConflict)
        ));
        assert_eq!(root.0[SOURCE_ROOT_INDEX], 0);
        assert_eq!(mid.0[9], 0x55);

        mid.0[9] = 0;
        let live = commit_aperture(
            prepare_aperture(tables(&mut root, &mut mid), source(), control()).unwrap(),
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
        let mut mid = Mid([0; MID_ENTRIES]);
        let alias = BootHandoffControlBacking::for_test(
            8,
            source().hpa_start() + MEGAPAGE_BYTES,
            MEGAPAGE_BYTES,
        );
        assert!(matches!(
            prepare_aperture(tables(&mut root, &mut mid), source(), alias),
            Err(BootPrivateApertureError::InvalidBacking)
        ));

        let bad = BootSourceApertureBacking::for_test(
            7,
            source().hpa_start() + 4096,
            source().window_bytes(),
            source().visible_bytes(),
        );
        assert_eq!(
            validate_backings(bad, control()),
            Err(BootPrivateApertureError::InvalidBacking)
        );
        let oversized = BootSourceApertureBacking::for_test(
            7,
            source().hpa_start(),
            BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES as usize + MEGAPAGE_BYTES,
            1,
        );
        assert_eq!(
            validate_backings(oversized, control()),
            Err(BootPrivateApertureError::InvalidBacking)
        );
    }
}
