//! D124 boot-private queue/source reservations backed by the sole D121 physical-extent ledger.
//!
//! This module owns boot byte-view lifecycle and platform mapping facts. It does not own a second
//! frame database: every live or quarantined reservation remains accounted by `FrameLedger`.

#![allow(dead_code)]

use core::cell::UnsafeCell;
use core::ptr::NonNull;
#[cfg(not(target_arch = "riscv64"))]
use core::sync::atomic::{compiler_fence, Ordering};

use shared::boot_bundle::M1LocalSourceIdentity;
use shared::boot_bundle::MAX_BOOT_BUNDLE_BYTES;
use shared::device_gateway::WorkspaceResourceIdentity;
use shared::m1_boot_source::MAX_M1_BOOT_SOURCE_BYTES;

use crate::boot_store::AuthorizedBootSourceAllocation;
use crate::frame_ledger::{
    BootFrameLease, BootFrameLeasePurpose, Interval, WorkspaceFrameLease, FRAME_BYTES,
};
use crate::platform::{PlatformInventory, RangeKind, ResourceKind};

pub(crate) const BOOT_QUEUE_VISIBLE_BYTES: usize = 8 * 1024;
const BOOT_LOCAL_SLOTS: usize = shared::boot_kernel::QEMU_VIRT_BOOT_VMIDS.len();
const BOOT_HANDOFF_PAGE_BYTES: usize =
    shared::boot_private_handoff::BOOT_PRIVATE_HANDOFF_PAGE_BYTES;
const BOOT_RESIDENT_ARENA_BYTES: usize =
    shared::boot_private_handoff::BOOT_PRIVATE_RESIDENT_ARENA_BYTES as usize;

const _: () =
    assert!(BOOT_RESIDENT_ARENA_BYTES != 0 && BOOT_RESIDENT_ARENA_BYTES % FRAME_BYTES == 0);
const _: () = assert!(BOOT_LOCAL_SLOTS == 2);

fn local_slot(workspace: WorkspaceResourceIdentity) -> Result<usize, BootReservationError> {
    let slot = usize::try_from(workspace.slot())
        .map_err(|_| BootReservationError::BackingAuthorityMismatch)?;
    if slot >= BOOT_LOCAL_SLOTS
        || workspace.generation() != shared::boot_kernel::QEMU_VIRT_BOOT_WORKSPACE_GENERATION
    {
        return Err(BootReservationError::BackingAuthorityMismatch);
    }
    Ok(slot)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootReservationError {
    NotInitialized,
    WrongHart,
    UnsupportedPlatformMemoryProfile,
    Busy,
    Exhausted,
    EpochRetired,
    InvalidSize,
    BackingAuthorityMismatch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReservationState {
    Vacant,
    Prepared,
    Live,
    Sealed,
    Quarantined,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ReservationRecord {
    state: ReservationState,
    epoch: u64,
    backing: Interval,
    visible_bytes: usize,
    workspace: Option<WorkspaceResourceIdentity>,
}

impl ReservationRecord {
    const VACANT: Self = Self {
        state: ReservationState::Vacant,
        epoch: 0,
        backing: Interval::EMPTY,
        visible_bytes: 0,
        workspace: None,
    };

    fn matches(
        self,
        state: ReservationState,
        epoch: u64,
        backing: Interval,
        visible_bytes: usize,
    ) -> bool {
        self.state == state
            && self.epoch == epoch
            && self.backing == backing
            && self.visible_bytes == visible_bytes
    }

    fn matches_local(
        self,
        state: ReservationState,
        epoch: u64,
        backing: Interval,
        visible_bytes: usize,
        workspace: WorkspaceResourceIdentity,
    ) -> bool {
        self.matches(state, epoch, backing, visible_bytes) && self.workspace == Some(workspace)
    }
}

struct BootReservationAuthority {
    initialized: bool,
    profile: Option<BootPlatformMemoryProfile>,
    next_epoch: u64,
    queue: ReservationRecord,
    source: ReservationRecord,
    handoff: [ReservationRecord; 2],
    resident: [ReservationRecord; 2],
}

impl BootReservationAuthority {
    const fn new() -> Self {
        Self {
            initialized: false,
            profile: None,
            next_epoch: 1,
            queue: ReservationRecord::VACANT,
            source: ReservationRecord::VACANT,
            handoff: [ReservationRecord::VACANT; 2],
            resident: [ReservationRecord::VACANT; 2],
        }
    }

    fn candidate_epoch(&self) -> Result<u64, BootReservationError> {
        if !self.initialized || self.profile.is_none() {
            return Err(BootReservationError::NotInitialized);
        }
        if self.next_epoch == u64::MAX {
            return Err(BootReservationError::EpochRetired);
        }
        Ok(self.next_epoch)
    }

    fn consume_epoch(&mut self) {
        self.next_epoch = self
            .next_epoch
            .checked_add(1)
            .expect("candidate_epoch rejected the retired epoch");
    }
}

struct AuthorityCell(UnsafeCell<BootReservationAuthority>);

// SAFETY: D124 boot reservation mutation is serialized on the HiveBase init/decision hart. The
// future interrupt completion path observes request state but does not allocate or close backing.
unsafe impl Sync for AuthorityCell {}

static AUTHORITY: AuthorityCell = AuthorityCell(UnsafeCell::new(BootReservationAuthority::new()));

/// The only admitted D124 address-space relation for the current platform target. This is a
/// platform authority, not a property inferred by the VirtIO transport or by a physical address.
#[derive(Clone, Copy)]
enum BootPlatformMemoryProfile {
    QemuVirtHsBareCoherent,
}

#[derive(Clone, Copy)]
struct BootCpuMapping {
    base: NonNull<u8>,
}

#[derive(Clone, Copy)]
struct BootCpuDmaMapping {
    cpu: BootCpuMapping,
    device_base: u64,
}

/// Exact sealed-source backing admitted to the boot-private G-stage mapper. The host-physical
/// address never leaves HiveBase and cannot be reconstructed from the public source-window
/// identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootSourceApertureBacking {
    reservation_epoch: u64,
    hpa_start: usize,
    window_bytes: usize,
    visible_bytes: usize,
    m1_local_identity: Option<M1LocalSourceIdentity>,
}

impl BootSourceApertureBacking {
    #[cfg(test)]
    pub(crate) const fn for_test(
        reservation_epoch: u64,
        hpa_start: usize,
        window_bytes: usize,
        visible_bytes: usize,
    ) -> Self {
        Self {
            reservation_epoch,
            hpa_start,
            window_bytes,
            visible_bytes,
            m1_local_identity: None,
        }
    }

    #[cfg(test)]
    pub(crate) const fn for_test_m1(
        identity: M1LocalSourceIdentity,
        hpa_start: usize,
        window_bytes: usize,
    ) -> Self {
        Self {
            reservation_epoch: identity.source_lease_epoch(),
            hpa_start,
            window_bytes,
            visible_bytes: identity.local_bytes() as usize,
            m1_local_identity: Some(identity),
        }
    }

    pub(crate) const fn m1_local_identity(self) -> Option<M1LocalSourceIdentity> {
        self.m1_local_identity
    }

    pub(crate) const fn source_window_id(self) -> u64 {
        self.reservation_epoch
    }

    pub(crate) const fn hpa_start(self) -> usize {
        self.hpa_start
    }

    pub(crate) const fn window_bytes(self) -> usize {
        self.window_bytes
    }

    pub(crate) const fn visible_bytes(self) -> usize {
        self.visible_bytes
    }
}

/// Dedicated zeroed backing for the alternating handoff mailbox. It is deliberately distinct
/// from the source extent: the source can be revoked while the final response remains readable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootHandoffControlBacking {
    reservation_epoch: u64,
    hpa_start: usize,
    backing_bytes: usize,
}

/// Exact typed backing admitted to the formal resident-arena G-stage mapper. The copyable value
/// is only a placement fact; [`BootResidentArenaReservation`] remains the sole move-only owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootResidentArenaBacking {
    workspace: WorkspaceResourceIdentity,
    reservation_epoch: u64,
    host_start: usize,
    backing_bytes: usize,
}

impl BootResidentArenaBacking {
    #[cfg(test)]
    pub(crate) const fn for_test(
        workspace: WorkspaceResourceIdentity,
        reservation_epoch: u64,
        host_start: usize,
        backing_bytes: usize,
    ) -> Self {
        Self {
            workspace,
            reservation_epoch,
            host_start,
            backing_bytes,
        }
    }

    pub(crate) const fn workspace(self) -> WorkspaceResourceIdentity {
        self.workspace
    }

    pub(crate) const fn reservation_epoch(self) -> u64 {
        self.reservation_epoch
    }

    pub(crate) const fn host_start(self) -> usize {
        self.host_start
    }

    pub(crate) const fn backing_bytes(self) -> usize {
        self.backing_bytes
    }
}

impl BootHandoffControlBacking {
    #[cfg(test)]
    pub(crate) const fn for_test(
        reservation_epoch: u64,
        hpa_start: usize,
        backing_bytes: usize,
    ) -> Self {
        Self {
            reservation_epoch,
            hpa_start,
            backing_bytes,
        }
    }

    pub(crate) const fn reservation_epoch(self) -> u64 {
        self.reservation_epoch
    }

    pub(crate) const fn hpa_start(self) -> usize {
        self.hpa_start
    }

    pub(crate) const fn backing_bytes(self) -> usize {
        self.backing_bytes
    }
}

impl BootPlatformMemoryProfile {
    fn map_workspace_cpu(
        self,
        lease: &WorkspaceFrameLease,
    ) -> Result<BootCpuMapping, BootReservationError> {
        if !crate::frames::owns_workspace_extent(lease) {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        let extent = lease.extent();
        let base = NonNull::new(extent.start as *mut u8)
            .ok_or(BootReservationError::BackingAuthorityMismatch)?;
        Ok(BootCpuMapping { base })
    }

    fn map_cpu(self, lease: &BootFrameLease) -> Result<BootCpuMapping, BootReservationError> {
        let extent = lease.extent();
        if extent.end <= extent.start || extent.start % FRAME_BYTES != 0 {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        let base = NonNull::new(extent.start as *mut u8)
            .ok_or(BootReservationError::BackingAuthorityMismatch)?;
        Ok(BootCpuMapping { base })
    }

    fn map_queue(self, lease: &BootFrameLease) -> Result<BootCpuDmaMapping, BootReservationError> {
        let cpu = self.map_cpu(lease)?;
        let device_base = u64::try_from(lease.extent().start)
            .ok()
            .filter(|base| *base != 0)
            .ok_or(BootReservationError::BackingAuthorityMismatch)?;
        Ok(BootCpuDmaMapping { cpu, device_base })
    }
}

/// Resolve one exact typed kernel-workspace extent into the admitted HS-Bare CPU mapping.
///
/// This does not allocate, release or subdivide the lease. The kernel materializer may derive
/// only plan-indexed 4KiB views while the opaque whole-extent owner remains live in FrameLedger.
pub(crate) fn map_kernel_extent(
    lease: &BootFrameLease,
    expected: BootFrameLeasePurpose,
) -> Result<NonNull<u8>, BootReservationError> {
    if lease.purpose() != expected
        || !matches!(
            expected,
            BootFrameLeasePurpose::KernelResident
                | BootFrameLeasePurpose::KernelStack
                | BootFrameLeasePurpose::KernelVsPageTables
                | BootFrameLeasePurpose::KernelGStageTables
        )
        || !crate::frames::owns_boot_extent(lease)
    {
        return Err(BootReservationError::BackingAuthorityMismatch);
    }
    let authority = authority_mut()?;
    authority
        .profile
        .ok_or(BootReservationError::NotInitialized)?
        .map_cpu(lease)
        .map(|mapping| mapping.base)
}

/// Admit the QEMU `virt` M1 mapping profile after `frames::init`. The explicit target entry point,
/// HS-Bare check, coherent VirtIO inventory and decision-hart gate are the authority for equal
/// numeric CPU/device bases; no generic physical-address constructor exists.
pub(crate) fn init_qemu_virt(inventory: &PlatformInventory) -> Result<(), BootReservationError> {
    let authority = authority_mut()?;
    if authority.initialized {
        return Err(BootReservationError::Busy);
    }
    let has_ram = inventory
        .ranges()
        .iter()
        .any(|range| range.enabled && range.kind == RangeKind::Ram && range.bytes != 0);
    let has_virtio_mmio = inventory.nodes().iter().any(|node| {
        node.enabled
            && node.kind == ResourceKind::VirtioMmioTransport
            && inventory.ranges().iter().any(|range| {
                range.enabled
                    && range.kind == RangeKind::Mmio
                    && range.node == node.id
                    && range.bytes != 0
            })
    });
    if !has_ram || !has_virtio_mmio || crate::csr::read_satp() != 0 {
        return Err(BootReservationError::UnsupportedPlatformMemoryProfile);
    }
    authority.profile = Some(BootPlatformMemoryProfile::QemuVirtHsBareCoherent);
    authority.initialized = true;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QueueTokenState {
    Prepared,
    Live,
    Closed,
    Quarantined,
}

/// Move-only ownership of one exact 8KiB queue view and its hidden 2MiB backing extent.
#[must_use = "a boot queue reservation must be closed or quarantined"]
#[derive(Debug)]
pub(crate) struct BootQueueReservation {
    lease: BootFrameLease,
    backing: Interval,
    cpu_base: NonNull<u8>,
    device_base: u64,
    state: QueueTokenState,
}

impl BootQueueReservation {
    pub(crate) const fn epoch(&self) -> u64 {
        self.lease.epoch()
    }

    pub(crate) const fn visible_bytes(&self) -> usize {
        BOOT_QUEUE_VISIBLE_BYTES
    }

    pub(crate) const fn cpu_base(&self) -> NonNull<u8> {
        self.cpu_base
    }

    pub(crate) const fn device_base(&self) -> u64 {
        self.device_base
    }

    /// Commit the already active modern queue. The physical device must still be held in its
    /// exact `BootstrapPrepared` owner state, so no formal driver can race this transition.
    pub(crate) fn commit_live(&mut self) -> Result<(), BootReservationError> {
        if self.state != QueueTokenState::Prepared {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        let authority = authority_mut()?;
        if !authority.queue.matches(
            ReservationState::Prepared,
            self.lease.epoch(),
            self.backing,
            BOOT_QUEUE_VISIBLE_BYTES,
        ) {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        authority.queue.state = ReservationState::Live;
        self.state = QueueTokenState::Live;
        Ok(())
    }

    /// Close a prepared/live queue only after the transport has proved reset and QueueReady=0.
    /// The complete backing is scrubbed before its exact owner is released.
    pub(crate) fn close_after_reset(&mut self) -> Result<(), BootReservationError> {
        let expected = match self.state {
            QueueTokenState::Prepared => ReservationState::Prepared,
            QueueTokenState::Live => ReservationState::Live,
            QueueTokenState::Closed | QueueTokenState::Quarantined => {
                return Err(BootReservationError::BackingAuthorityMismatch);
            }
        };
        self.close(expected)
    }

    /// Abort a prepared reservation before any queue address has been given to the device.
    pub(crate) fn abort_unexposed(&mut self) -> Result<(), BootReservationError> {
        if self.state != QueueTokenState::Prepared {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        self.close(ReservationState::Prepared)
    }

    fn close(&mut self, expected: ReservationState) -> Result<(), BootReservationError> {
        let authority = authority_mut()?;
        if !authority.queue.matches(
            expected,
            self.lease.epoch(),
            self.backing,
            BOOT_QUEUE_VISIBLE_BYTES,
        ) {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        scrub_backing(self.cpu_base, self.backing);
        if !crate::frames::release_boot_extent(&self.lease) {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        authority.queue = ReservationRecord::VACANT;
        self.state = QueueTokenState::Closed;
        Ok(())
    }

    /// Retain the complete backing when reset or DMA closure is uncertain. Quarantine is
    /// exact-idempotent for this live token and never returns memory to the free pool.
    pub(crate) fn quarantine(&mut self) -> Result<(), BootReservationError> {
        if self.state == QueueTokenState::Quarantined {
            return Ok(());
        }
        let expected = match self.state {
            QueueTokenState::Prepared => ReservationState::Prepared,
            QueueTokenState::Live => ReservationState::Live,
            QueueTokenState::Closed => return Err(BootReservationError::BackingAuthorityMismatch),
            QueueTokenState::Quarantined => unreachable!(),
        };
        let authority = authority_mut()?;
        if !authority.queue.matches(
            expected,
            self.lease.epoch(),
            self.backing,
            BOOT_QUEUE_VISIBLE_BYTES,
        ) || !crate::frames::quarantine_boot_extent(&self.lease)
        {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        authority.queue.state = ReservationState::Quarantined;
        self.state = QueueTokenState::Quarantined;
        Ok(())
    }
}

impl Drop for BootQueueReservation {
    fn drop(&mut self) {
        if matches!(
            self.state,
            QueueTokenState::Prepared | QueueTokenState::Live
        ) {
            let _ = self.quarantine();
        }
    }
}

/// Reserve the exact queue view from one whole backing extent. The QEMU M1 adapter currently runs
/// HS Bare with coherent no-IOMMU DMA, so the authority publishes equal numeric CPU/device bases as
/// two distinct mapping facts; the transport is not allowed to infer that equality.
pub(crate) fn prepare_queue() -> Result<BootQueueReservation, BootReservationError> {
    let authority = authority_mut()?;
    if authority.queue.state != ReservationState::Vacant {
        return Err(BootReservationError::Busy);
    }
    let epoch = authority.candidate_epoch()?;
    let lease = crate::frames::claim_boot_extent(1, BootFrameLeasePurpose::Queue, epoch, 0)
        .ok_or(BootReservationError::Exhausted)?;
    let backing = lease.extent();
    let mapping = match authority.profile.unwrap().map_queue(&lease) {
        Ok(mapping) => mapping,
        Err(error) => {
            let _ = crate::frames::release_boot_extent(&lease);
            return Err(error);
        }
    };
    scrub_backing(mapping.cpu.base, backing);
    authority.queue = ReservationRecord {
        state: ReservationState::Prepared,
        epoch,
        backing,
        visible_bytes: BOOT_QUEUE_VISIBLE_BYTES,
        workspace: None,
    };
    authority.consume_epoch();
    Ok(BootQueueReservation {
        lease,
        backing,
        cpu_base: mapping.cpu.base,
        device_base: mapping.device_base,
        state: QueueTokenState::Prepared,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SourceTokenState {
    Prepared,
    Sealed,
    Closed,
    Quarantined,
}

#[derive(Debug)]
#[must_use = "a preflighted source close must commit after the external borrow closes"]
pub(crate) struct PreparedBootSourceClose {
    epoch: u64,
    backing: Interval,
    visible_bytes: usize,
}

/// Exact selected-source byte view. Its backing owner and epoch are independent from the queue;
/// the later D123 seal/lease transition will move this token rather than copy its address.
#[must_use = "a boot source reservation must be sealed, closed or quarantined"]
#[derive(Debug)]
pub(crate) struct BootSourceReservation {
    lease: BootFrameLease,
    backing: Interval,
    cpu_base: NonNull<u8>,
    visible_bytes: usize,
    state: SourceTokenState,
}

impl BootSourceReservation {
    pub(crate) fn is_prepared(&self) -> bool {
        self.state == SourceTokenState::Prepared
    }

    pub(crate) const fn epoch(&self) -> u64 {
        self.lease.epoch()
    }

    pub(crate) const fn visible_bytes(&self) -> usize {
        self.visible_bytes
    }

    /// The source is zeroed before publication and remains exclusively borrowed by this token.
    pub(crate) fn bytes_mut(&mut self) -> &mut [u8] {
        assert_eq!(
            self.state,
            SourceTokenState::Prepared,
            "sealed boot source has permanently lost mutable publication"
        );
        // SAFETY: the typed backing owner is live, exact and VU-unmapped; `&mut self` prevents a
        // second CPU writer, and the source is never entered in a VirtIO descriptor.
        unsafe { core::slice::from_raw_parts_mut(self.cpu_base.as_ptr(), self.visible_bytes) }
    }

    pub(crate) fn prepared_bytes(&self) -> &[u8] {
        assert_eq!(
            self.state,
            SourceTokenState::Prepared,
            "only the selected-source reader may inspect mutable-stage bytes"
        );
        // SAFETY: identical exact-backing proof to bytes_mut; the shared borrow prevents mutation
        // for the duration of payload verification.
        unsafe { core::slice::from_raw_parts(self.cpu_base.as_ptr(), self.visible_bytes) }
    }

    /// Permanently remove mutable access before the source enters D123 lease authority. The token
    /// remains move-only and continues to own its exact backing until source closure.
    pub(crate) fn seal(&mut self) -> Result<(), BootReservationError> {
        if self.state != SourceTokenState::Prepared {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        let authority = authority_mut()?;
        if !authority.source.matches(
            ReservationState::Prepared,
            self.lease.epoch(),
            self.backing,
            self.visible_bytes,
        ) {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        backing_release_fence();
        authority.source.state = ReservationState::Sealed;
        self.state = SourceTokenState::Sealed;
        Ok(())
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        assert_eq!(
            self.state,
            SourceTokenState::Sealed,
            "only a sealed source may publish read-only bytes"
        );
        // SAFETY: the exact typed backing remains live and VU-unmapped. Sealed state has removed
        // every mutable API and the source is never entered into a device descriptor.
        unsafe { core::slice::from_raw_parts(self.cpu_base.as_ptr(), self.visible_bytes) }
    }

    /// Produce the only mapping input accepted by the boot-private source aperture. This is a
    /// copyable fact inside HiveBase, not a release token; the move-only reservation retains the
    /// frame authority until the handoff owner closes it.
    pub(crate) fn aperture_backing(
        &self,
    ) -> Result<BootSourceApertureBacking, BootReservationError> {
        if self.state != SourceTokenState::Sealed {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        let authority = authority_mut()?;
        if !authority.source.matches(
            ReservationState::Sealed,
            self.lease.epoch(),
            self.backing,
            self.visible_bytes,
        ) || !crate::frames::owns_boot_extent(&self.lease)
        {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        let window_bytes = self
            .backing
            .end
            .checked_sub(self.backing.start)
            .filter(|bytes| *bytes != 0)
            .ok_or(BootReservationError::BackingAuthorityMismatch)?;
        Ok(BootSourceApertureBacking {
            reservation_epoch: self.lease.epoch(),
            hpa_start: self.backing.start,
            window_bytes,
            visible_bytes: self.visible_bytes,
            m1_local_identity: None,
        })
    }

    /// Derive exactly the canonical SYSTEM and normal windows, in that order, from this
    /// immutable parent. These are placement facts, not local loans or closure authority.
    /// The M1 seal supplies the committed attempt and physical slot generation. No caller-chosen
    /// range can mint a source aperture capability; each fact retains the complete local identity.
    pub(crate) fn m1_local_aperture_backings(
        &self,
        view: shared::m1_boot_source::M1BootSourceView<'_>,
        boot_attempt: u64,
        physical_slot_generation: u64,
    ) -> Result<[BootSourceApertureBacking; 2], BootReservationError> {
        use shared::m1_boot_source::M1_BOOT_SOURCE_HEADER_BLOCK_BYTES as PAGE_BYTES;

        let parent = self.aperture_backing()?;
        let bytes = self.bytes();
        if view.bytes().as_ptr() != bytes.as_ptr() || view.bytes().len() != bytes.len() {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        let mut backings = [parent; 2];
        let mut expected_offset = PAGE_BYTES;
        for (index, bundle) in [view.system_bundle(), view.normal_bundle()]
            .into_iter()
            .enumerate()
        {
            let identity = view
                .local_identity(
                    index == 0,
                    boot_attempt,
                    physical_slot_generation,
                    self.epoch(),
                )
                .ok_or(BootReservationError::BackingAuthorityMismatch)?;
            let local = bundle.bytes();
            let offset = (local.as_ptr() as usize)
                .checked_sub(bytes.as_ptr() as usize)
                .ok_or(BootReservationError::BackingAuthorityMismatch)?;
            let exact_end = offset
                .checked_add(local.len())
                .filter(|end| *end <= parent.visible_bytes)
                .ok_or(BootReservationError::BackingAuthorityMismatch)?;
            let window_bytes = local
                .len()
                .checked_add(PAGE_BYTES - 1)
                .map(|bytes| bytes & !(PAGE_BYTES - 1))
                .filter(|bytes| *bytes != 0 && *bytes <= MAX_BOOT_BUNDLE_BYTES)
                .ok_or(BootReservationError::InvalidSize)?;
            let mapped_end = offset
                .checked_add(window_bytes)
                .filter(|end| *end <= parent.window_bytes)
                .ok_or(BootReservationError::BackingAuthorityMismatch)?;
            if offset != expected_offset || (index == 1 && exact_end != parent.visible_bytes) {
                return Err(BootReservationError::BackingAuthorityMismatch);
            }
            let hpa_start = parent
                .hpa_start
                .checked_add(offset)
                .ok_or(BootReservationError::BackingAuthorityMismatch)?;
            // SYSTEM's mapped end is the canonical normal start. NORMAL's final page may
            // extend into the original scrubbed parent tail, which sealed state cannot mutate.
            expected_offset = mapped_end;
            backings[index] = BootSourceApertureBacking {
                reservation_epoch: parent.reservation_epoch,
                hpa_start,
                window_bytes,
                visible_bytes: local.len(),
                m1_local_identity: Some(identity),
            };
        }
        Ok(backings)
    }

    pub(crate) fn close_unleased(&mut self) -> Result<(), BootReservationError> {
        if self.state != SourceTokenState::Prepared {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        self.close(ReservationState::Prepared)
    }

    pub(crate) fn preflight_close_sealed(
        &self,
    ) -> Result<PreparedBootSourceClose, BootReservationError> {
        if self.state != SourceTokenState::Sealed {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        let authority = authority_mut()?;
        if !authority.source.matches(
            ReservationState::Sealed,
            self.lease.epoch(),
            self.backing,
            self.visible_bytes,
        ) || !crate::frames::owns_boot_extent(&self.lease)
        {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        Ok(PreparedBootSourceClose {
            epoch: self.lease.epoch(),
            backing: self.backing,
            visible_bytes: self.visible_bytes,
        })
    }

    pub(crate) fn commit_close_sealed(&mut self, prepared: PreparedBootSourceClose) {
        assert_eq!(self.state, SourceTokenState::Sealed);
        assert_eq!(prepared.epoch, self.lease.epoch());
        assert_eq!(prepared.backing, self.backing);
        assert_eq!(prepared.visible_bytes, self.visible_bytes);
        let authority = authority_mut()
            .expect("source-close preflight fixed decision-hart reservation authority");
        assert!(authority.source.matches(
            ReservationState::Sealed,
            prepared.epoch,
            prepared.backing,
            prepared.visible_bytes,
        ));
        assert!(crate::frames::owns_boot_extent(&self.lease));
        scrub_backing(self.cpu_base, self.backing);
        assert!(
            crate::frames::release_boot_extent(&self.lease),
            "source-close commit is infallible after exact preflight"
        );
        authority.source = ReservationRecord::VACANT;
        self.state = SourceTokenState::Closed;
    }

    fn close(&mut self, expected: ReservationState) -> Result<(), BootReservationError> {
        let authority = authority_mut()?;
        if !authority.source.matches(
            expected,
            self.lease.epoch(),
            self.backing,
            self.visible_bytes,
        ) {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        scrub_backing(self.cpu_base, self.backing);
        if !crate::frames::release_boot_extent(&self.lease) {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        authority.source = ReservationRecord::VACANT;
        self.state = SourceTokenState::Closed;
        Ok(())
    }

    pub(crate) fn quarantine(&mut self) -> Result<(), BootReservationError> {
        if self.state == SourceTokenState::Quarantined {
            return Ok(());
        }
        let expected = match self.state {
            SourceTokenState::Prepared => ReservationState::Prepared,
            SourceTokenState::Sealed => ReservationState::Sealed,
            SourceTokenState::Closed => return Err(BootReservationError::BackingAuthorityMismatch),
            SourceTokenState::Quarantined => unreachable!(),
        };
        let authority = authority_mut()?;
        if !authority.source.matches(
            expected,
            self.lease.epoch(),
            self.backing,
            self.visible_bytes,
        ) || !crate::frames::quarantine_boot_extent(&self.lease)
        {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        authority.source.state = ReservationState::Quarantined;
        self.state = SourceTokenState::Quarantined;
        Ok(())
    }
}

impl Drop for BootSourceReservation {
    fn drop(&mut self) {
        match self.state {
            SourceTokenState::Prepared => {
                if self.close_unleased().is_err() {
                    let _ = self.quarantine();
                }
            }
            // A sealed source may already be borrowed by SoS. Destruction is not a closure
            // receipt, so fail closed and permanently retain the extent rather than risk reuse.
            SourceTokenState::Sealed => {
                let _ = self.quarantine();
            }
            SourceTokenState::Closed | SourceTokenState::Quarantined => {}
        }
    }
}

/// Reserve the selected source's exact byte view. The current QEMU HS-Bare profile requires a
/// physically contiguous run so the authority can publish one contiguous CPU-private slice.
pub(crate) fn prepare_source(
    authorization: AuthorizedBootSourceAllocation,
) -> Result<BootSourceReservation, BootReservationError> {
    let visible_bytes = authorization.visible_bytes();
    let maximum_bytes = authorization.maximum_bytes();
    let m1_maximum_bytes =
        usize::try_from(MAX_M1_BOOT_SOURCE_BYTES).map_err(|_| BootReservationError::InvalidSize)?;
    if visible_bytes == 0
        || (maximum_bytes != MAX_BOOT_BUNDLE_BYTES && maximum_bytes != m1_maximum_bytes)
        || visible_bytes > maximum_bytes
    {
        return Err(BootReservationError::InvalidSize);
    }
    let frame_count = visible_bytes
        .checked_add(FRAME_BYTES - 1)
        .ok_or(BootReservationError::InvalidSize)?
        / FRAME_BYTES;
    let authority = authority_mut()?;
    if authority.source.state != ReservationState::Vacant {
        return Err(BootReservationError::Busy);
    }
    let epoch = authority.candidate_epoch()?;
    let lease =
        crate::frames::claim_boot_extent(frame_count, BootFrameLeasePurpose::Source, epoch, 0)
            .ok_or(BootReservationError::Exhausted)?;
    let backing = lease.extent();
    let mapping = match authority.profile.unwrap().map_cpu(&lease) {
        Ok(mapping) => mapping,
        Err(error) => {
            let _ = crate::frames::release_boot_extent(&lease);
            return Err(error);
        }
    };
    scrub_backing(mapping.base, backing);
    authority.source = ReservationRecord {
        state: ReservationState::Prepared,
        epoch,
        backing,
        visible_bytes,
        workspace: None,
    };
    authority.consume_epoch();
    Ok(BootSourceReservation {
        lease,
        backing,
        cpu_base: mapping.base,
        visible_bytes,
        state: SourceTokenState::Prepared,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HandoffTokenState {
    Live,
    Quarantined,
}

/// Move-only owner of the dedicated handoff mailbox backing. The full 2MiB extent stays typed and
/// accounted for the boot session. Mailbox, resident scratch, DMA and B3 copy regions are fixed
/// disjoint purposes inside that one extent; none of the copy regions is a queue or publication.
#[must_use = "a live handoff page must remain owned or be quarantined"]
pub(crate) struct BootHandoffPageReservation {
    lease: BootFrameLease,
    workspace: WorkspaceResourceIdentity,
    backing: Interval,
    cpu_base: NonNull<u8>,
    state: HandoffTokenState,
}

impl BootHandoffPageReservation {
    /// Take one coherent protocol snapshot without creating a Rust reference to memory that the
    /// guest mapping can modify. The handoff owner must already have proved that HiveBase owns the
    /// mailbox phase and that the calling trap stopped the sole boot-workspace execution hart.
    pub(crate) fn read_page_into(&self, destination: &mut [u8; BOOT_HANDOFF_PAGE_BYTES]) {
        assert_eq!(self.state, HandoffTokenState::Live);
        self.mapping_backing()
            .expect("handoff page access requires its exact local reservation");
        handoff_full_fence();
        for (offset, byte) in destination.iter_mut().enumerate() {
            // SAFETY: this reservation owns the exact live backing and `offset` is bounded by the
            // canonical page prefix. Volatile access prevents the compiler from treating guest
            // writes through the private mapping as impossible Rust aliasing.
            *byte = unsafe { self.cpu_base.as_ptr().add(offset).read_volatile() };
        }
    }

    /// Replace the complete canonical page, then publish it before returning to the boot kernel.
    /// Partial response writes and borrowed mutable slices are deliberately unavailable.
    pub(crate) fn write_page_from(&mut self, source: &[u8; BOOT_HANDOFF_PAGE_BYTES]) {
        assert_eq!(self.state, HandoffTokenState::Live);
        self.mapping_backing()
            .expect("handoff page access requires its exact local reservation");
        for (offset, byte) in source.iter().copied().enumerate() {
            // SAFETY: identical exact-prefix proof to `read_page_into`. The handoff phase makes
            // HiveBase the sole semantic writer; volatile stores model the externally visible
            // guest mapping without constructing an aliased `&mut`.
            unsafe { self.cpu_base.as_ptr().add(offset).write_volatile(byte) };
        }
        handoff_full_fence();
    }

    /// Snapshot the kernel-only scratch page after the stopped formal kernel has release-published
    /// it. The scratch page is disjoint from the mailbox and never returned as a borrowed slice.
    pub(crate) fn read_scratch_into(
        &self,
        destination: &mut [u8; BOOT_HANDOFF_PAGE_BYTES],
    ) -> Result<(), BootReservationError> {
        let backing = self.mapping_backing()?;
        if backing.backing_bytes() < 2 * BOOT_HANDOFF_PAGE_BYTES {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        handoff_full_fence();
        for (offset, byte) in destination.iter_mut().enumerate() {
            // SAFETY: the live control lease covers the second canonical page. Volatile reads are
            // required because the stopped guest wrote through its private G-stage projection.
            *byte = unsafe {
                self.cpu_base
                    .as_ptr()
                    .add(BOOT_HANDOFF_PAGE_BYTES + offset)
                    .read_volatile()
            };
        }
        Ok(())
    }

    /// Publish only the owner's authenticated Read snapshot through the original second page.
    pub(crate) fn write_scratch_from(
        &mut self,
        source: &[u8; BOOT_HANDOFF_PAGE_BYTES],
    ) -> Result<(), BootReservationError> {
        let backing = self.mapping_backing()?;
        if backing.backing_bytes() < 2 * BOOT_HANDOFF_PAGE_BYTES {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        for (offset, byte) in source.iter().enumerate() {
            // SAFETY: the live control lease covers this exact disjoint scratch page.
            unsafe {
                self.cpu_base
                    .as_ptr()
                    .add(BOOT_HANDOFF_PAGE_BYTES + offset)
                    .write_volatile(*byte)
            };
        }
        handoff_full_fence();
        Ok(())
    }

    /// Remove all dynamic payload bytes before returning ownership to the other side.
    pub(crate) fn scrub_scratch(&mut self) -> Result<(), BootReservationError> {
        let backing = self.mapping_backing()?;
        if backing.backing_bytes() < 2 * BOOT_HANDOFF_PAGE_BYTES {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        for offset in 0..BOOT_HANDOFF_PAGE_BYTES {
            // SAFETY: identical exact second-page ownership proof to `read_scratch_into`.
            unsafe {
                self.cpu_base
                    .as_ptr()
                    .add(BOOT_HANDOFF_PAGE_BYTES + offset)
                    .write_volatile(0)
            };
        }
        handoff_full_fence();
        Ok(())
    }

    /// Snapshot the one pre-bound DMA transport page. The caller cannot select an address and no
    /// borrowed view escapes the stopped formal-kernel exchange.
    pub(crate) fn read_dma_control_into(
        &self,
        destination: &mut [u8; shared::device_gateway::DMA_CONTROL_PAGE_BYTES],
    ) -> Result<(), BootReservationError> {
        const OFFSET: usize = 2 * BOOT_HANDOFF_PAGE_BYTES;
        let backing = self.mapping_backing()?;
        if backing.backing_bytes() < OFFSET + shared::device_gateway::DMA_CONTROL_PAGE_BYTES {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        handoff_full_fence();
        for (offset, byte) in destination.iter_mut().enumerate() {
            // SAFETY: the live control lease covers this exact third page; the trap has stopped
            // its sole guest writer and volatile access avoids aliased Rust references.
            *byte = unsafe { self.cpu_base.as_ptr().add(OFFSET + offset).read_volatile() };
        }
        Ok(())
    }

    /// Publish one complete DMA response page. Partial writes and arbitrary offsets are absent.
    pub(crate) fn write_dma_control_from(
        &mut self,
        source: &[u8; shared::device_gateway::DMA_CONTROL_PAGE_BYTES],
    ) -> Result<(), BootReservationError> {
        const OFFSET: usize = 2 * BOOT_HANDOFF_PAGE_BYTES;
        let backing = self.mapping_backing()?;
        if backing.backing_bytes() < OFFSET + shared::device_gateway::DMA_CONTROL_PAGE_BYTES {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        for (offset, byte) in source.iter().copied().enumerate() {
            // SAFETY: identical exact third-page ownership proof to `read_dma_control_into`.
            unsafe {
                self.cpu_base
                    .as_ptr()
                    .add(OFFSET + offset)
                    .write_volatile(byte)
            };
        }
        handoff_full_fence();
        Ok(())
    }

    /// Copy only the stopped local kernel's fixed transmit region. The caller must own the
    /// transport phase; this byte snapshot neither authenticates a request nor publishes it.
    /// No guest address, arbitrary extent offset or borrowed guest slice can enter this API.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn read_channel_tx_into(
        &self,
        destination: &mut [u8],
    ) -> Result<(), BootReservationError> {
        use shared::boot_private_handoff::BOOT_PRIVATE_CHANNEL_TX_BASE;
        let offset = self.channel_region_offset(BOOT_PRIVATE_CHANNEL_TX_BASE, destination.len())?;
        handoff_full_fence();
        for (index, byte) in destination.iter_mut().enumerate() {
            // SAFETY: the original live local lease owns the complete fixed region. The stopped
            // kernel is its sole writer and volatile accesses avoid aliased Rust references.
            *byte = unsafe { self.cpu_base.as_ptr().add(offset + index).read_volatile() };
        }
        Ok(())
    }

    /// Inspect a stable copy in the guest-unmapped tail of this same control lease. No 64KiB
    /// stack array or persistent copy owner is created; the callback cannot return a borrowed
    /// view. Normal return, including a callback Result::Err, scrubs the complete private region.
    ///
    /// # Safety
    /// The original actual trap/current ingress must have stopped this local kernel's sole
    /// writer, checked the exact G-stage control prefix and zero tail, and retained that phase
    /// throughout the callback. A cached peer receipt does not prove a stopped peer. The callback
    /// must not resume the guest or change/release this backing or its G-stage mapping. This is
    /// a byte primitive, not a safe current-owner or publication gate. Production panic aborts
    /// and does not resume a guest; this method does not promise cleanup during host unwinding.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) unsafe fn with_channel_tx_snapshot<R>(
        &mut self,
        bytes: usize,
        inspect: impl for<'snapshot> FnOnce(&'snapshot [u8]) -> R,
    ) -> Result<R, BootReservationError> {
        use shared::boot_private_handoff::{
            BOOT_PRIVATE_CHANNEL_FRAME_BYTES, BOOT_PRIVATE_CHANNEL_TX_BASE,
            BOOT_PRIVATE_CONTROL_BACKING_BYTES, BOOT_PRIVATE_CONTROL_MAPPED_BYTES,
        };
        const OFFSET: usize = BOOT_PRIVATE_CONTROL_MAPPED_BYTES as usize;
        const REGION_BYTES: usize = BOOT_PRIVATE_CHANNEL_FRAME_BYTES as usize;
        const _: () = {
            assert!(OFFSET % BOOT_HANDOFF_PAGE_BYTES == 0);
            assert!(OFFSET + REGION_BYTES <= BOOT_PRIVATE_CONTROL_BACKING_BYTES as usize);
        };
        let tx = self.channel_region_offset(BOOT_PRIVATE_CHANNEL_TX_BASE, bytes)?;
        if self.mapping_backing()?.backing_bytes() != BOOT_PRIVATE_CONTROL_BACKING_BYTES as usize {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        let base = self.cpu_base.as_ptr();
        handoff_full_fence();
        for index in 0..REGION_BYTES {
            let byte = if index < bytes {
                // SAFETY: exact live TX bounds above and the caller's stopped-writer proof.
                unsafe { base.add(tx + index).read_volatile() }
            } else {
                0
            };
            // SAFETY: the exact original control lease covers this fixed private tail. The
            // caller proved it unmapped by the guest; no Rust view exists during these stores.
            unsafe { base.add(OFFSET + index).write_volatile(byte) };
        }
        handoff_full_fence();
        // SAFETY: initialized, aligned u8 bytes exclusively retained in the private tail for the
        // callback. The HRTB keeps every safe borrowed view inside this inspection lifetime.
        let result = inspect(unsafe { core::slice::from_raw_parts(base.add(OFFSET), bytes) });
        for index in 0..REGION_BYTES {
            // SAFETY: callback returned and no safe borrowed view can escape; same exact range.
            unsafe { base.add(OFFSET + index).write_volatile(0) };
        }
        handoff_full_fence();
        Ok(result)
    }

    /// Retain one stopped writer's TX frame in the unmapped tail of its original control lease.
    /// The enclosing handoff owner keeps this lease and the single pending transfer until pickup.
    ///
    /// # Safety
    /// The caller owns the current stopped-kernel trap and transport phase. The private tail is
    /// unmapped from both guests and no previous staged frame remains live.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) unsafe fn stage_channel_tx(
        &mut self,
        bytes: usize,
    ) -> Result<(), BootReservationError> {
        use shared::boot_private_handoff::{
            BOOT_PRIVATE_CHANNEL_FRAME_BYTES, BOOT_PRIVATE_CHANNEL_TX_BASE,
            BOOT_PRIVATE_CONTROL_MAPPED_BYTES,
        };
        let tx = self.channel_region_offset(BOOT_PRIVATE_CHANNEL_TX_BASE, bytes)?;
        if self.mapping_backing()?.backing_bytes()
            != shared::boot_private_handoff::BOOT_PRIVATE_CONTROL_BACKING_BYTES as usize
        {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        let base = self.cpu_base.as_ptr();
        let private = BOOT_PRIVATE_CONTROL_MAPPED_BYTES as usize;
        handoff_full_fence();
        for index in 0..BOOT_PRIVATE_CHANNEL_FRAME_BYTES as usize {
            let byte = if index < bytes {
                unsafe { base.add(tx + index).read_volatile() }
            } else {
                0
            };
            unsafe { base.add(private + index).write_volatile(byte) };
        }
        handoff_full_fence();
        Ok(())
    }

    /// Inspect the retained frame without exposing the source guest's mutable TX bytes.
    ///
    /// # Safety
    /// The original owner must hold the pending phase and keep this lease live throughout the
    /// callback. Only that owner may clear the phase after a successful destination copy.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) unsafe fn with_staged_channel_frame<R>(
        &self,
        bytes: usize,
        inspect: impl for<'frame> FnOnce(&'frame [u8]) -> R,
    ) -> Result<R, BootReservationError> {
        use shared::boot_private_handoff::BOOT_PRIVATE_CONTROL_MAPPED_BYTES;
        self.channel_region_offset(
            shared::boot_private_handoff::BOOT_PRIVATE_CHANNEL_TX_BASE,
            bytes,
        )?;
        if self.mapping_backing()?.backing_bytes()
            != shared::boot_private_handoff::BOOT_PRIVATE_CONTROL_BACKING_BYTES as usize
        {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        let base = self.cpu_base.as_ptr();
        handoff_full_fence();
        Ok(inspect(unsafe {
            core::slice::from_raw_parts(base.add(BOOT_PRIVATE_CONTROL_MAPPED_BYTES as usize), bytes)
        }))
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn clear_staged_channel_frame(&mut self) -> Result<(), BootReservationError> {
        use shared::boot_private_handoff::{
            BOOT_PRIVATE_CHANNEL_FRAME_BYTES, BOOT_PRIVATE_CONTROL_MAPPED_BYTES,
        };
        if self.mapping_backing()?.backing_bytes()
            != shared::boot_private_handoff::BOOT_PRIVATE_CONTROL_BACKING_BYTES as usize
        {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        let base = self.cpu_base.as_ptr();
        for index in 0..BOOT_PRIVATE_CHANNEL_FRAME_BYTES as usize {
            unsafe {
                base.add(BOOT_PRIVATE_CONTROL_MAPPED_BYTES as usize + index)
                    .write_volatile(0)
            };
        }
        handoff_full_fence();
        Ok(())
    }

    /// Prove both terminal cleanup regions before the one-way ACK clears either local lease.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn preflight_channel_cleanup(&self) -> Result<(), BootReservationError> {
        self.channel_region_offset(
            shared::boot_private_handoff::BOOT_PRIVATE_CHANNEL_RX_BASE,
            0,
        )?;
        if self.mapping_backing()?.backing_bytes()
            != shared::boot_private_handoff::BOOT_PRIVATE_CONTROL_BACKING_BYTES as usize
        {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        Ok(())
    }

    /// Prepare local receive bytes and clear every unused byte, including page-rounding padding.
    /// All fallible checks precede stores. Publication/current-pair/admission belongs to the
    /// caller's original transport phase; the peer's reservation is never touched here.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn write_channel_rx_from(
        &mut self,
        source: &[u8],
    ) -> Result<(), BootReservationError> {
        use shared::boot_private_handoff::{
            BOOT_PRIVATE_CHANNEL_FRAME_BYTES, BOOT_PRIVATE_CHANNEL_RX_BASE,
        };
        let offset = self.channel_region_offset(BOOT_PRIVATE_CHANNEL_RX_BASE, source.len())?;
        for index in 0..BOOT_PRIVATE_CHANNEL_FRAME_BYTES as usize {
            let byte = source.get(index).copied().unwrap_or(0);
            // SAFETY: the checked original local lease covers the fixed receive region. HiveBase
            // owns this phase; no reference to guest-visible backing escapes.
            unsafe {
                self.cpu_base
                    .as_ptr()
                    .add(offset + index)
                    .write_volatile(byte)
            };
        }
        handoff_full_fence();
        Ok(())
    }

    /// Scrub both local copy regions after the caller closes its transport phase. This is not
    /// an ACK, cancellation or proof that the control mapping/lease can be released.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn scrub_channel_frames(&mut self) -> Result<(), BootReservationError> {
        use shared::boot_private_handoff::{
            BOOT_PRIVATE_CHANNEL_FRAME_BYTES, BOOT_PRIVATE_CHANNEL_RX_BASE,
            BOOT_PRIVATE_CHANNEL_TX_BASE,
        };
        let tx = self.channel_region_offset(BOOT_PRIVATE_CHANNEL_TX_BASE, 0)?;
        let rx = self.channel_region_offset(BOOT_PRIVATE_CHANNEL_RX_BASE, 0)?;
        for offset in [tx, rx] {
            for index in 0..BOOT_PRIVATE_CHANNEL_FRAME_BYTES as usize {
                // SAFETY: both original-lease region checks completed before the first store.
                unsafe { self.cpu_base.as_ptr().add(offset + index).write_volatile(0) };
            }
        }
        handoff_full_fence();
        Ok(())
    }

    #[cfg(feature = "c4-memory-import")]
    fn channel_region_offset(
        &self,
        base: u64,
        bytes: usize,
    ) -> Result<usize, BootReservationError> {
        use shared::boot_private_handoff::{
            BOOT_PRIVATE_CHANNEL_FRAME_BYTES, BOOT_PRIVATE_CONTROL_WINDOW_BASE,
        };
        if bytes > shared::local_workspace_channel::MAX_REQUEST_BYTES {
            return Err(BootReservationError::InvalidSize);
        }
        let backing = self.mapping_backing()?;
        let offset = base
            .checked_sub(BOOT_PRIVATE_CONTROL_WINDOW_BASE)
            .and_then(|value| usize::try_from(value).ok())
            .ok_or(BootReservationError::BackingAuthorityMismatch)?;
        if offset
            .checked_add(BOOT_PRIVATE_CHANNEL_FRAME_BYTES as usize)
            .filter(|end| *end <= backing.backing_bytes())
            .is_none()
        {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        Ok(offset)
    }

    pub(crate) fn mapping_backing(
        &self,
    ) -> Result<BootHandoffControlBacking, BootReservationError> {
        if self.state != HandoffTokenState::Live {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        let authority = authority_mut()?;
        let slot = local_slot(self.workspace)?;
        if !authority.handoff[slot].matches_local(
            ReservationState::Live,
            self.lease.epoch(),
            self.backing,
            BOOT_HANDOFF_PAGE_BYTES,
            self.workspace,
        ) || !crate::frames::owns_boot_extent(&self.lease)
        {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        let backing_bytes = self
            .backing
            .end
            .checked_sub(self.backing.start)
            .filter(|bytes| *bytes != 0)
            .ok_or(BootReservationError::BackingAuthorityMismatch)?;
        Ok(BootHandoffControlBacking {
            reservation_epoch: self.lease.epoch(),
            hpa_start: self.backing.start,
            backing_bytes,
        })
    }

    /// Borrow the exact local handoff reservation epoch for kernel allocation identities.
    /// The caller supplies the workspace it is admitting; it cannot choose an epoch.
    pub(crate) fn kernel_allocation_epoch(
        &self,
        expected_workspace: WorkspaceResourceIdentity,
    ) -> Result<u64, BootReservationError> {
        if expected_workspace != self.workspace {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        self.mapping_backing()?;
        Ok(self.lease.epoch())
    }

    pub(crate) fn quarantine(&mut self) -> Result<(), BootReservationError> {
        if self.state == HandoffTokenState::Quarantined {
            return Ok(());
        }
        let authority = authority_mut()?;
        let slot = local_slot(self.workspace)?;
        if !authority.handoff[slot].matches_local(
            ReservationState::Live,
            self.lease.epoch(),
            self.backing,
            BOOT_HANDOFF_PAGE_BYTES,
            self.workspace,
        ) || !crate::frames::quarantine_boot_extent(&self.lease)
        {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        authority.handoff[slot].state = ReservationState::Quarantined;
        self.state = HandoffTokenState::Quarantined;
        Ok(())
    }
}

impl Drop for BootHandoffPageReservation {
    fn drop(&mut self) {
        if self.state == HandoffTokenState::Live {
            // A published mailbox may still be reachable from the boot workspace. Object
            // destruction is never evidence that both G-stage and VS-stage mappings disappeared.
            let _ = self.quarantine();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResidentArenaState {
    Prepared,
    Published,
    Released,
    Quarantined,
}

/// Move-only owner of the formal resident arena. The D121 lease covers the profile's exact
/// contiguous run; the private G-stage mapper projects its constituent 2MiB frames at the
/// adjacent machine-profile guest addresses. Per-page operations never subdivide this lease.
#[must_use = "a resident arena must remain owned until the private branch is revoked"]
pub(crate) struct BootResidentArenaReservation {
    lease: Option<WorkspaceFrameLease>,
    workspace: WorkspaceResourceIdentity,
    reservation_epoch: u64,
    backing: Interval,
    cpu_base: NonNull<u8>,
    state: ResidentArenaState,
    #[cfg(test)]
    fixture: bool,
}

impl BootResidentArenaReservation {
    #[cfg(test)]
    pub(crate) fn for_test(backing: BootResidentArenaBacking) -> Self {
        let end = backing
            .host_start
            .checked_add(backing.backing_bytes)
            .expect("test resident backing range must not overflow");
        Self {
            lease: Some(WorkspaceFrameLease::for_test(
                backing.workspace,
                backing.reservation_epoch,
                Interval {
                    start: backing.host_start,
                    end,
                },
            )),
            workspace: backing.workspace,
            reservation_epoch: backing.reservation_epoch,
            backing: Interval {
                start: backing.host_start,
                end,
            },
            cpu_base: NonNull::dangling(),
            state: ResidentArenaState::Prepared,
            fixture: true,
        }
    }

    pub(crate) fn mapping_backing(&self) -> Result<BootResidentArenaBacking, BootReservationError> {
        #[cfg(test)]
        if self.fixture {
            return match self.state {
                ResidentArenaState::Prepared | ResidentArenaState::Published => {
                    Ok(BootResidentArenaBacking {
                        workspace: self
                            .lease
                            .as_ref()
                            .ok_or(BootReservationError::BackingAuthorityMismatch)?
                            .workspace(),
                        reservation_epoch: self.reservation_epoch,
                        host_start: self.backing.start,
                        backing_bytes: self.backing.end - self.backing.start,
                    })
                }
                ResidentArenaState::Released | ResidentArenaState::Quarantined => {
                    Err(BootReservationError::BackingAuthorityMismatch)
                }
            };
        }
        let lease = self
            .lease
            .as_ref()
            .ok_or(BootReservationError::BackingAuthorityMismatch)?;
        let slot = local_slot(self.workspace)?;
        let expected = match self.state {
            ResidentArenaState::Prepared => ReservationState::Prepared,
            ResidentArenaState::Published => ReservationState::Live,
            ResidentArenaState::Released | ResidentArenaState::Quarantined => {
                return Err(BootReservationError::BackingAuthorityMismatch);
            }
        };
        let authority = authority_mut()?;
        if lease.workspace() != self.workspace
            || lease.extent() != self.backing
            || !authority.resident[slot].matches_local(
                expected,
                self.reservation_epoch,
                self.backing,
                BOOT_RESIDENT_ARENA_BYTES,
                self.workspace,
            )
            || !crate::frames::owns_workspace_extent(lease)
        {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        Ok(BootResidentArenaBacking {
            workspace: lease.workspace(),
            reservation_epoch: self.reservation_epoch,
            host_start: self.backing.start,
            backing_bytes: self.backing.end - self.backing.start,
        })
    }

    pub(crate) fn commit_published(&mut self) {
        assert_eq!(self.state, ResidentArenaState::Prepared);
        #[cfg(test)]
        if self.fixture {
            self.state = ResidentArenaState::Published;
            return;
        }
        let backing = self
            .mapping_backing()
            .expect("resident publication preflight retained the exact typed lease");
        let authority =
            authority_mut().expect("resident publication remains serialized on the decision hart");
        let slot = local_slot(self.workspace)
            .expect("resident publication preflight retained the physical workspace slot");
        assert!(authority.resident[slot].matches_local(
            ReservationState::Prepared,
            backing.reservation_epoch,
            self.backing,
            BOOT_RESIDENT_ARENA_BYTES,
            self.workspace,
        ));
        authority.resident[slot].state = ReservationState::Live;
        self.state = ResidentArenaState::Published;
    }

    fn published_page_offset(&self, slot: usize) -> Result<usize, BootReservationError> {
        if self.state != ResidentArenaState::Published
            || slot >= shared::boot_private_handoff::BOOT_PRIVATE_RESIDENT_PAGE_SLOTS
        {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        self.mapping_backing()?;
        slot.checked_mul(BOOT_HANDOFF_PAGE_BYTES)
            .filter(|offset| {
                offset
                    .checked_add(BOOT_HANDOFF_PAGE_BYTES)
                    .is_some_and(|end| end <= self.backing.end - self.backing.start)
            })
            .ok_or(BootReservationError::BackingAuthorityMismatch)
    }

    pub(crate) fn zero_page(&mut self, slot: usize) -> Result<(), BootReservationError> {
        let base = self.published_page_offset(slot)?;
        for offset in 0..BOOT_HANDOFF_PAGE_BYTES {
            // SAFETY: `published_page_offset` proved the exact byte lies in the live resident
            // lease. The private gateway serializes all page operations on the decision hart.
            unsafe { self.cpu_base.as_ptr().add(base + offset).write_volatile(0) };
        }
        handoff_full_fence();
        Ok(())
    }

    pub(crate) fn write_page(
        &mut self,
        slot: usize,
        source: &[u8; BOOT_HANDOFF_PAGE_BYTES],
    ) -> Result<(), BootReservationError> {
        let base = self.published_page_offset(slot)?;
        for (offset, byte) in source.iter().copied().enumerate() {
            // SAFETY: identical exact-page proof to `zero_page`; no resident slice escapes.
            unsafe {
                self.cpu_base
                    .as_ptr()
                    .add(base + offset)
                    .write_volatile(byte)
            };
        }
        handoff_full_fence();
        Ok(())
    }

    pub(crate) fn read_page_word(
        &self,
        slot: usize,
        word: usize,
    ) -> Result<u64, BootReservationError> {
        let base = self.published_page_offset(slot)?;
        let byte_offset = word
            .checked_mul(core::mem::size_of::<u64>())
            .filter(|offset| *offset <= BOOT_HANDOFF_PAGE_BYTES - core::mem::size_of::<u64>())
            .ok_or(BootReservationError::BackingAuthorityMismatch)?;
        handoff_full_fence();
        let mut bytes = [0u8; 8];
        for (index, byte) in bytes.iter_mut().enumerate() {
            // SAFETY: the checked word range is wholly inside the exact published page.
            *byte = unsafe {
                self.cpu_base
                    .as_ptr()
                    .add(base + byte_offset + index)
                    .read_volatile()
            };
        }
        Ok(u64::from_le_bytes(bytes))
    }

    /// Complete final arena closure after the caller has revoked the whole private G-stage branch
    /// and executed the generation fence. This commit is infallible under the same decision-hart
    /// serialization as the preceding mapping removal.
    pub(crate) fn commit_release_after_aperture_revoke(&mut self) {
        self.close(ResidentArenaState::Published)
            .expect("resident release is infallible after exact branch-revoke preflight");
    }

    fn close(&mut self, expected: ResidentArenaState) -> Result<(), BootReservationError> {
        if self.state != expected {
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        self.mapping_backing()?;
        #[cfg(test)]
        if self.fixture {
            self.lease = None;
            self.state = ResidentArenaState::Released;
            return Ok(());
        }
        let slot = local_slot(self.workspace)?;
        let authority = authority_mut()?;
        scrub_backing(self.cpu_base, self.backing);
        let lease = self
            .lease
            .take()
            .ok_or(BootReservationError::BackingAuthorityMismatch)?;
        if let Err(lease) = crate::frames::release_workspace_extent(lease) {
            self.lease = Some(lease);
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        authority.resident[slot] = ReservationRecord::VACANT;
        self.state = ResidentArenaState::Released;
        Ok(())
    }

    fn quarantine(&mut self) -> Result<(), BootReservationError> {
        if self.state == ResidentArenaState::Quarantined {
            return Ok(());
        }
        self.mapping_backing()?;
        #[cfg(test)]
        if self.fixture {
            self.lease = None;
            self.state = ResidentArenaState::Quarantined;
            return Ok(());
        }
        let slot = local_slot(self.workspace)?;
        let authority = authority_mut()?;
        let lease = self
            .lease
            .take()
            .ok_or(BootReservationError::BackingAuthorityMismatch)?;
        if let Err(lease) = crate::frames::quarantine_workspace_extent(lease) {
            self.lease = Some(lease);
            return Err(BootReservationError::BackingAuthorityMismatch);
        }
        authority.resident[slot].state = ReservationState::Quarantined;
        self.state = ResidentArenaState::Quarantined;
        Ok(())
    }
}

impl Drop for BootResidentArenaReservation {
    fn drop(&mut self) {
        match self.state {
            ResidentArenaState::Prepared => {
                if self.close(ResidentArenaState::Prepared).is_err() {
                    let _ = self.quarantine();
                }
            }
            // A published arena can be released only by the aperture owner after exact branch
            // revoke + fence. Standalone destruction lacks that proof and therefore quarantines.
            ResidentArenaState::Published => {
                let _ = self.quarantine();
            }
            ResidentArenaState::Released | ResidentArenaState::Quarantined => {}
        }
    }
}

/// Claim and scrub one physical local's resident arena before any private G-stage leaf is published.
pub(crate) fn prepare_resident_arena(
    workspace: WorkspaceResourceIdentity,
) -> Result<BootResidentArenaReservation, BootReservationError> {
    if BOOT_RESIDENT_ARENA_BYTES == 0 || BOOT_RESIDENT_ARENA_BYTES % FRAME_BYTES != 0 {
        return Err(BootReservationError::InvalidSize);
    }
    let slot = local_slot(workspace)?;
    let authority = authority_mut()?;
    if authority.resident[slot].state != ReservationState::Vacant {
        return Err(BootReservationError::Busy);
    }
    let epoch = authority.candidate_epoch()?;
    let frame_count = BOOT_RESIDENT_ARENA_BYTES / FRAME_BYTES;
    let lease = crate::frames::claim_workspace_extent(frame_count, workspace)
        .ok_or(BootReservationError::Exhausted)?;
    let backing = lease.extent();
    let mapping = match authority.profile.unwrap().map_workspace_cpu(&lease) {
        Ok(mapping) => mapping,
        Err(error) => {
            if let Err(lease) = crate::frames::release_workspace_extent(lease) {
                let _ = crate::frames::quarantine_workspace_extent(lease);
                return Err(BootReservationError::BackingAuthorityMismatch);
            }
            return Err(error);
        }
    };
    scrub_backing(mapping.base, backing);
    authority.resident[slot] = ReservationRecord {
        state: ReservationState::Prepared,
        epoch,
        backing,
        visible_bytes: BOOT_RESIDENT_ARENA_BYTES,
        workspace: Some(workspace),
    };
    authority.consume_epoch();
    Ok(BootResidentArenaReservation {
        lease: Some(lease),
        workspace,
        reservation_epoch: epoch,
        backing,
        cpu_base: mapping.base,
        state: ResidentArenaState::Prepared,
        #[cfg(test)]
        fixture: false,
    })
}

/// Reserve and zero one local's page backing before it enters the private G-stage mapper. The
/// extent is not recycled as source memory.
pub(crate) fn prepare_handoff_page(
    workspace: WorkspaceResourceIdentity,
) -> Result<BootHandoffPageReservation, BootReservationError> {
    let slot = local_slot(workspace)?;
    let authority = authority_mut()?;
    if authority.handoff[slot].state != ReservationState::Vacant {
        return Err(BootReservationError::Busy);
    }
    let epoch = authority.candidate_epoch()?;
    let lease = crate::frames::claim_boot_extent(1, BootFrameLeasePurpose::Handoff, epoch, 0)
        .ok_or(BootReservationError::Exhausted)?;
    let backing = lease.extent();
    let mapping = match authority.profile.unwrap().map_cpu(&lease) {
        Ok(mapping) => mapping,
        Err(error) => {
            let _ = crate::frames::release_boot_extent(&lease);
            return Err(error);
        }
    };
    scrub_backing(mapping.base, backing);
    authority.handoff[slot] = ReservationRecord {
        state: ReservationState::Live,
        epoch,
        backing,
        visible_bytes: BOOT_HANDOFF_PAGE_BYTES,
        workspace: Some(workspace),
    };
    authority.consume_epoch();
    Ok(BootHandoffPageReservation {
        lease,
        workspace,
        backing,
        cpu_base: mapping.base,
        state: HandoffTokenState::Live,
    })
}

fn authority_mut() -> Result<&'static mut BootReservationAuthority, BootReservationError> {
    let init_hart = crate::mp::init_hart_id();
    if init_hart == usize::MAX || crate::context::this_hart() != init_hart {
        return Err(BootReservationError::WrongHart);
    }
    // SAFETY: the runtime check above admits only the init/decision hart. No other execution
    // context receives a mutable reference to this authority.
    Ok(unsafe { &mut *AUTHORITY.0.get() })
}

#[cfg(test)]
mod resident_tests {
    extern crate std;

    use super::*;

    #[test]
    fn workspace_arena_uses_real_lease_bytes_and_terminal_ownership() {
        let layout_bytes = 2 * BOOT_RESIDENT_ARENA_BYTES + 2 * FRAME_BYTES;
        let frame_count = layout_bytes / FRAME_BYTES;
        let resident_frame_count = BOOT_RESIDENT_ARENA_BYTES / FRAME_BYTES;
        let layout = std::alloc::Layout::from_size_align(layout_bytes, FRAME_BYTES).unwrap();
        let base = NonNull::new(unsafe { std::alloc::alloc(layout) }).unwrap();
        let range = Interval::from_start_bytes(base.as_ptr() as usize, layout.size()).unwrap();
        let workspace = WorkspaceResourceIdentity::new(
            0,
            shared::boot_kernel::QEMU_VIRT_BOOT_WORKSPACE_GENERATION,
        )
        .unwrap();
        let peer_workspace = WorkspaceResourceIdentity::new(
            1,
            shared::boot_kernel::QEMU_VIRT_BOOT_WORKSPACE_GENERATION,
        )
        .unwrap();
        let invalid_generation = WorkspaceResourceIdentity::new(0, 2).unwrap();
        // This module has one global-owner test. The host harness runs it serially; no fixture
        // path is enabled on any reservation below, so all ownership checks use the real POOL.
        unsafe {
            crate::frames::install_test_ledger(&[range]);
            *AUTHORITY.0.get() = BootReservationAuthority {
                initialized: true,
                profile: Some(BootPlatformMemoryProfile::QemuVirtHsBareCoherent),
                next_epoch: 37,
                ..BootReservationAuthority::new()
            };
            base.as_ptr().write_bytes(0xa5, layout.size());
        }
        let all_zero = || unsafe {
            core::slice::from_raw_parts(base.as_ptr(), layout.size())
                .iter()
                .all(|byte| *byte == 0)
        };

        // Both physical locals can own resident and handoff extents at once. Each token's kernel
        // allocation epoch comes from its move-only handoff lease and is distinct in the shared
        // authority sequence.
        let mut resident = prepare_resident_arena(workspace).unwrap();
        let mut peer_resident = prepare_resident_arena(peer_workspace).unwrap();
        let resident_backing = resident.mapping_backing().unwrap();
        let peer_resident_backing = peer_resident.mapping_backing().unwrap();
        assert_eq!(resident_backing.workspace(), workspace);
        assert_eq!(peer_resident_backing.workspace(), peer_workspace);
        assert_eq!(resident_backing.reservation_epoch(), 37);
        assert_eq!(peer_resident_backing.reservation_epoch(), 38);

        let mut handoff = prepare_handoff_page(workspace).unwrap();
        let mut peer_handoff = prepare_handoff_page(peer_workspace).unwrap();
        let handoff_backing = handoff.mapping_backing().unwrap();
        let peer_handoff_backing = peer_handoff.mapping_backing().unwrap();
        assert_eq!(handoff_backing.backing_bytes(), FRAME_BYTES);
        assert_eq!(peer_handoff_backing.backing_bytes(), FRAME_BYTES);
        assert_eq!(handoff.kernel_allocation_epoch(workspace), Ok(39));
        assert_eq!(peer_handoff.kernel_allocation_epoch(peer_workspace), Ok(40));
        assert_ne!(
            handoff.kernel_allocation_epoch(workspace),
            peer_handoff.kernel_allocation_epoch(peer_workspace)
        );
        let handoff_page = [0x31; BOOT_HANDOFF_PAGE_BYTES];
        let peer_handoff_page = [0x72; BOOT_HANDOFF_PAGE_BYTES];
        handoff.write_page_from(&handoff_page);
        peer_handoff.write_page_from(&peer_handoff_page);
        let ledger_before_invalid = crate::frames::stats();
        let records_before_invalid = unsafe {
            let authority = &*AUTHORITY.0.get();
            (authority.handoff, authority.resident)
        };
        let untouched_tail = unsafe { base.as_ptr().add(layout.size() - 1).read() };
        assert_eq!(
            handoff.kernel_allocation_epoch(peer_workspace),
            Err(BootReservationError::BackingAuthorityMismatch)
        );
        assert!(matches!(
            prepare_resident_arena(invalid_generation),
            Err(BootReservationError::BackingAuthorityMismatch)
        ));
        assert!(matches!(
            prepare_handoff_page(invalid_generation),
            Err(BootReservationError::BackingAuthorityMismatch)
        ));
        assert_eq!(crate::frames::stats(), ledger_before_invalid);
        unsafe {
            let authority = &*AUTHORITY.0.get();
            assert_eq!(
                (authority.handoff, authority.resident),
                records_before_invalid
            );
            assert_eq!(base.as_ptr().add(layout.size() - 1).read(), untouched_tail);
        }
        let mut observed_page = [0; BOOT_HANDOFF_PAGE_BYTES];
        handoff.read_page_into(&mut observed_page);
        assert_eq!(observed_page, handoff_page);
        peer_handoff.read_page_into(&mut observed_page);
        assert_eq!(observed_page, peer_handoff_page);

        #[cfg(feature = "c4-memory-import")]
        {
            use shared::boot_private_handoff::{
                BOOT_PRIVATE_CHANNEL_FRAME_BYTES, BOOT_PRIVATE_CHANNEL_RX_BASE,
                BOOT_PRIVATE_CHANNEL_TX_BASE, BOOT_PRIVATE_CONTROL_WINDOW_BASE,
            };
            let maximum = shared::local_workspace_channel::MAX_REQUEST_BYTES;
            let region_bytes = BOOT_PRIVATE_CHANNEL_FRAME_BYTES as usize;
            let tx = (BOOT_PRIVATE_CHANNEL_TX_BASE - BOOT_PRIVATE_CONTROL_WINDOW_BASE) as usize;
            let rx = (BOOT_PRIVATE_CHANNEL_RX_BASE - BOOT_PRIVATE_CONTROL_WINDOW_BASE) as usize;
            let pattern: std::vec::Vec<u8> = (0..maximum).map(|i| (i % 251) as u8).collect();
            // Host fixture models the stopped local kernel's TX publication only. No peer
            // mapping or authenticated request is constructed by these byte-copy controls.
            unsafe {
                handoff
                    .cpu_base
                    .as_ptr()
                    .add(tx)
                    .copy_from_nonoverlapping(pattern.as_ptr(), maximum);
                handoff
                    .cpu_base
                    .as_ptr()
                    .add(rx)
                    .write_bytes(0xa5, region_bytes);
                peer_handoff
                    .cpu_base
                    .as_ptr()
                    .add(tx)
                    .write_bytes(0x72, region_bytes);
                peer_handoff
                    .cpu_base
                    .as_ptr()
                    .add(rx)
                    .write_bytes(0x73, region_bytes);
            }
            let ledger_before_copy = crate::frames::stats();
            let authority_before_copy = unsafe {
                let owner = &*AUTHORITY.0.get();
                (owner.handoff, owner.resident)
            };
            let mut observed = std::vec![0xff; maximum];
            for bytes in [
                0,
                1,
                BOOT_HANDOFF_PAGE_BYTES,
                BOOT_HANDOFF_PAGE_BYTES + 1,
                maximum,
            ] {
                handoff
                    .read_channel_tx_into(&mut observed[..bytes])
                    .unwrap();
                assert_eq!(&observed[..bytes], &pattern[..bytes]);
            }
            // Real reservation/ledger bytes, all host-owned and stopped. This models private
            // copy stability and exact cleanup, not a production G-stage/current-trap proof.
            let private = shared::boot_private_handoff::BOOT_PRIVATE_CONTROL_MAPPED_BYTES as usize;
            let local_base = handoff.cpu_base.as_ptr();
            let before_private = unsafe { local_base.add(private - 1).read() };
            unsafe { local_base.add(private + region_bytes).write(0x7e) };
            for bytes in [0, 1, BOOT_HANDOFF_PAGE_BYTES + 1, maximum] {
                let result = unsafe {
                    handoff.with_channel_tx_snapshot(bytes, |snapshot| {
                        assert_eq!(snapshot, &pattern[..bytes]);
                        assert_eq!(snapshot.as_ptr(), local_base.add(private));
                        assert!(core::slice::from_raw_parts(
                            local_base.add(private + bytes),
                            region_bytes - bytes
                        )
                        .iter()
                        .all(|byte| *byte == 0));
                        // A deliberate host TX change after copying cannot mutate the private
                        // snapshot. This is not permission to run the source guest concurrently.
                        local_base.add(tx).write_volatile(0xee);
                        assert_eq!(snapshot, &pattern[..bytes]);
                        Err::<(), _>(7u8)
                    })
                };
                assert_eq!(result, Ok(Err(7)));
                unsafe {
                    assert!(
                        core::slice::from_raw_parts(local_base.add(private), region_bytes)
                            .iter()
                            .all(|byte| *byte == 0)
                    );
                    assert_eq!(local_base.add(private - 1).read(), before_private);
                    assert_eq!(local_base.add(private + region_bytes).read(), 0x7e);
                    local_base.add(tx).write(pattern[0]);
                }
            }
            let mut called = false;
            let rejected = unsafe {
                handoff.with_channel_tx_snapshot(maximum + 1, |_| {
                    called = true;
                })
            };
            assert_eq!(rejected, Err(BootReservationError::InvalidSize));
            assert!(!called);
            unsafe {
                assert!(
                    core::slice::from_raw_parts(local_base.add(private), region_bytes)
                        .iter()
                        .all(|byte| *byte == 0)
                );
                assert!(core::slice::from_raw_parts(
                    peer_handoff.cpu_base.as_ptr().add(private),
                    region_bytes
                )
                .iter()
                .all(|byte| *byte == 0));
                local_base.add(private + region_bytes).write(0);
            }
            assert_eq!(crate::frames::stats(), ledger_before_copy);

            // A staged request remains stable after the source TX changes, and the destination
            // receives only the bounded frame in its own original control lease.
            unsafe { handoff.stage_channel_tx(maximum).unwrap() };
            unsafe { local_base.add(tx).write_volatile(0xee) };
            unsafe {
                handoff
                    .with_staged_channel_frame(maximum, |staged| {
                        assert_eq!(staged, &pattern);
                        peer_handoff.write_channel_rx_from(staged).unwrap();
                    })
                    .unwrap();
            }
            let peer_received = unsafe {
                core::slice::from_raw_parts(peer_handoff.cpu_base.as_ptr().add(rx), region_bytes)
            };
            assert_eq!(&peer_received[..maximum], &pattern);
            assert!(peer_received[maximum..].iter().all(|byte| *byte == 0));
            handoff.clear_staged_channel_frame().unwrap();
            unsafe {
                assert!(
                    core::slice::from_raw_parts(local_base.add(private), region_bytes)
                        .iter()
                        .all(|byte| *byte == 0)
                );
                local_base.add(tx).write(pattern[0]);
            }

            handoff.write_channel_rx_from(&pattern).unwrap();
            let received = unsafe {
                core::slice::from_raw_parts(handoff.cpu_base.as_ptr().add(rx), region_bytes)
            };
            assert_eq!(&received[..maximum], &pattern);
            assert!(received[maximum..].iter().all(|byte| *byte == 0));
            handoff.write_channel_rx_from(&[0x29]).unwrap();
            let received = unsafe {
                core::slice::from_raw_parts(handoff.cpu_base.as_ptr().add(rx), region_bytes)
            };
            assert_eq!(received[0], 0x29);
            assert!(received[1..].iter().all(|byte| *byte == 0));
            let mut oversized = std::vec![0x44; maximum + 1];
            assert_eq!(
                handoff.read_channel_tx_into(&mut oversized),
                Err(BootReservationError::InvalidSize)
            );
            assert!(oversized.iter().all(|byte| *byte == 0x44));
            assert_eq!(
                handoff.write_channel_rx_from(&oversized),
                Err(BootReservationError::InvalidSize)
            );
            let received = unsafe {
                core::slice::from_raw_parts(handoff.cpu_base.as_ptr().add(rx), region_bytes)
            };
            assert_eq!(received[0], 0x29);
            assert!(received[1..].iter().all(|byte| *byte == 0));
            handoff.scrub_channel_frames().unwrap();
            for offset in [tx, rx] {
                let local = unsafe {
                    core::slice::from_raw_parts(handoff.cpu_base.as_ptr().add(offset), region_bytes)
                };
                assert!(local.iter().all(|byte| *byte == 0));
                let peer = unsafe {
                    core::slice::from_raw_parts(
                        peer_handoff.cpu_base.as_ptr().add(offset),
                        region_bytes,
                    )
                };
                assert!(peer
                    .iter()
                    .all(|byte| *byte == if offset == tx { 0x72 } else { 0x73 }));
            }
            handoff.read_page_into(&mut observed_page);
            assert_eq!(observed_page, handoff_page);
            peer_handoff.read_page_into(&mut observed_page);
            assert_eq!(observed_page, peer_handoff_page);
            assert_eq!(crate::frames::stats(), ledger_before_copy);
            unsafe {
                let owner = &*AUTHORITY.0.get();
                assert_eq!((owner.handoff, owner.resident), authority_before_copy);
                for offset in [BOOT_HANDOFF_PAGE_BYTES, 2 * BOOT_HANDOFF_PAGE_BYTES] {
                    assert!(core::slice::from_raw_parts(
                        handoff.cpu_base.as_ptr().add(offset),
                        BOOT_HANDOFF_PAGE_BYTES
                    )
                    .iter()
                    .all(|byte| *byte == 0));
                }
            }
        }

        // Remove the host-only peer sentinels before the fixture's later whole-RAM zero check.
        // Both locals are host-owned/stopped here; this is not a production source-trap scrub.
        #[cfg(feature = "c4-memory-import")]
        peer_handoff.scrub_channel_frames().unwrap();

        // Closing local 0 clears only its arena record and lease. Local 1's exact mapping remains
        // live and its bytes still belong to the original workspace lease.
        resident.close(ResidentArenaState::Prepared).unwrap();
        assert_eq!(peer_resident.mapping_backing(), Ok(peer_resident_backing));
        assert_eq!(crate::frames::stats().2, resident_frame_count);
        peer_resident.close(ResidentArenaState::Prepared).unwrap();
        assert_eq!(crate::frames::stats().2, 2 * resident_frame_count);
        drop(resident);
        drop(peer_resident);

        // Quarantining local 0 retains its exact ledger owner without changing local 1. The
        // quarantined slot cannot be minted again, while local 1 still validates independently.
        handoff.write_page_from(&[0; BOOT_HANDOFF_PAGE_BYTES]);
        handoff.quarantine().unwrap();
        #[cfg(feature = "c4-memory-import")]
        {
            let mut called = false;
            let snapshot = unsafe {
                handoff.with_channel_tx_snapshot(1, |_| {
                    called = true;
                })
            };
            assert_eq!(
                snapshot,
                Err(BootReservationError::BackingAuthorityMismatch)
            );
            assert!(!called);
            let mut untouched = [0x55; 1];
            assert_eq!(
                handoff.read_channel_tx_into(&mut untouched),
                Err(BootReservationError::BackingAuthorityMismatch)
            );
            assert_eq!(untouched, [0x55]);
            assert_eq!(
                handoff.write_channel_rx_from(&[0x55]),
                Err(BootReservationError::BackingAuthorityMismatch)
            );
            assert_eq!(
                handoff.scrub_channel_frames(),
                Err(BootReservationError::BackingAuthorityMismatch)
            );
        }
        assert_eq!(peer_handoff.mapping_backing(), Ok(peer_handoff_backing));
        assert_eq!(peer_handoff.kernel_allocation_epoch(peer_workspace), Ok(40));
        peer_handoff.read_page_into(&mut observed_page);
        assert_eq!(observed_page, peer_handoff_page);
        peer_handoff.write_page_from(&[0; BOOT_HANDOFF_PAGE_BYTES]);
        assert_eq!(
            prepare_handoff_page(workspace).err(),
            Some(BootReservationError::Busy)
        );
        assert_eq!(crate::frames::stats().2, 2 * resident_frame_count);
        unsafe {
            let authority = &*AUTHORITY.0.get();
            assert_eq!(authority.handoff[0].state, ReservationState::Quarantined);
            assert_eq!(authority.handoff[1].state, ReservationState::Live);
            assert_eq!(authority.handoff[0].workspace, Some(workspace));
            assert_eq!(authority.handoff[1].workspace, Some(peer_workspace));
        }
        drop(handoff);
        drop(peer_handoff);
        assert_eq!(crate::frames::stats().2, 2 * resident_frame_count);
        unsafe {
            assert_eq!(
                (*AUTHORITY.0.get()).handoff[1].state,
                ReservationState::Quarantined
            );
        }

        let prepared = prepare_resident_arena(workspace).unwrap();
        assert!(!prepared.fixture);
        let first = prepared.mapping_backing().unwrap();
        assert_eq!(first.workspace(), workspace);
        // Boot reservation identity is independent of the physical ledger's new lease epoch.
        assert_eq!(first.reservation_epoch(), 41);
        assert_eq!(first.host_start(), range.start);
        assert_eq!(
            crate::frames::stats(),
            (frame_count, 2 + resident_frame_count, resident_frame_count)
        );
        assert!(all_zero());
        assert!(matches!(
            prepare_resident_arena(workspace),
            Err(BootReservationError::Busy)
        ));
        drop(prepared);
        assert_eq!(crate::frames::stats().2, 2 * resident_frame_count);

        let mut live = prepare_resident_arena(workspace).unwrap();
        assert_eq!(live.mapping_backing().unwrap().reservation_epoch(), 42);
        live.commit_published();
        let page = [0x6d; BOOT_HANDOFF_PAGE_BYTES];
        let last_slot = shared::boot_private_handoff::BOOT_PRIVATE_RESIDENT_PAGE_SLOTS - 1;
        live.write_page(0, &page).unwrap();
        live.write_page(last_slot, &page).unwrap();
        assert_eq!(live.read_page_word(0, 0), Ok(u64::from_le_bytes([0x6d; 8])));
        assert_eq!(
            live.read_page_word(last_slot, 511),
            Ok(u64::from_le_bytes([0x6d; 8]))
        );
        for word in [512, usize::MAX / core::mem::size_of::<u64>(), usize::MAX] {
            assert_eq!(
                live.read_page_word(0, word),
                Err(BootReservationError::BackingAuthorityMismatch)
            );
        }
        assert_eq!(
            live.zero_page(last_slot + 1),
            Err(BootReservationError::BackingAuthorityMismatch)
        );

        // Corrupt the outer boot journal, then restore it: no error may consume the actual lease
        // or scrub bytes before the full cross-ledger preflight has succeeded.
        unsafe { (*AUTHORITY.0.get()).resident[0].epoch += 1 };
        assert_eq!(
            live.close(ResidentArenaState::Published),
            Err(BootReservationError::BackingAuthorityMismatch)
        );
        assert_eq!(
            live.quarantine(),
            Err(BootReservationError::BackingAuthorityMismatch)
        );
        assert!(live.lease.is_some());
        assert_eq!(crate::frames::stats().2, resident_frame_count);
        assert_eq!(unsafe { base.as_ptr().read() }, 0x6d);
        unsafe { (*AUTHORITY.0.get()).resident[0].epoch -= 1 };
        // This backing has never been installed in a G-stage table in the host test. Actual
        // aperture revoke/fence ordering is covered separately by the private-mapper tests.
        live.commit_release_after_aperture_revoke();
        assert!(live.lease.is_none());
        assert_eq!(
            live.mapping_backing(),
            Err(BootReservationError::BackingAuthorityMismatch)
        );
        assert_eq!(crate::frames::stats().2, 2 * resident_frame_count);
        assert!(all_zero());
        drop(live);

        // Retain the peer arena so the quarantine refusal is tested with no spare frames.
        let peer = prepare_resident_arena(peer_workspace).unwrap();
        let peer_backing = peer.mapping_backing().unwrap();
        let mut orphaned = prepare_resident_arena(workspace).unwrap();
        let orphaned_start = orphaned.mapping_backing().unwrap().host_start();
        orphaned.commit_published();
        orphaned.write_page(0, &page).unwrap();
        drop(orphaned);
        assert_eq!(crate::frames::stats().2, 0);
        assert!(!crate::frames::free_frame(orphaned_start));
        assert!(crate::frames::claim_workspace_extent(1, workspace).is_none());
        assert!(matches!(
            prepare_resident_arena(workspace),
            Err(BootReservationError::Busy)
        ));
        assert_eq!(unsafe { (orphaned_start as *const u8).read() }, 0x6d);
        assert_eq!(peer.mapping_backing(), Ok(peer_backing));
        drop(peer);
        assert_eq!(crate::frames::stats().2, resident_frame_count);
        // End the isolated test machine only after every Rust owner has gone away. Resetting
        // this fixture is not a production quarantine release operation.
        unsafe {
            crate::frames::install_test_ledger(&[]);
            *AUTHORITY.0.get() = BootReservationAuthority::new();
            std::alloc::dealloc(base.as_ptr(), layout);
        }
    }
}

fn scrub_backing(cpu_base: NonNull<u8>, backing: Interval) {
    let bytes = backing.end - backing.start;
    // SAFETY: the exact typed extent remains owned by this authority; `cpu_base` was minted only
    // by the admitted platform mapping profile. Scrub happens before ledger release.
    unsafe { core::ptr::write_bytes(cpu_base.as_ptr(), 0, bytes) }
    backing_release_fence();
}

#[inline]
fn backing_release_fence() {
    #[cfg(target_arch = "riscv64")]
    // SAFETY: the fence has no memory operand. Scrub stores must be globally ordered before the
    // backing owner is removed from the physical-extent ledger and a later consumer can claim it.
    unsafe {
        core::arch::asm!("fence rw, rw", options(nostack, preserves_flags));
    }
    #[cfg(not(target_arch = "riscv64"))]
    compiler_fence(Ordering::Release);
}

#[inline]
fn handoff_full_fence() {
    #[cfg(target_arch = "riscv64")]
    // SAFETY: the fence has no memory operand. It brackets a complete volatile mailbox snapshot or
    // response so neither compiler nor hardware can move page accesses across handoff ownership.
    unsafe {
        core::arch::asm!("fence rw, rw", options(nostack, preserves_flags));
    }
    #[cfg(not(target_arch = "riscv64"))]
    core::sync::atomic::compiler_fence(Ordering::SeqCst);
}

// Paste as `#[cfg(test)] mod source_tests` in boot_reservation.rs.
// Run the HiveBase host test binary with `--test-threads=1`: AUTHORITY and frames::POOL are global.
// These are host-owned aligned bytes behind the real FrameLedger / reservation authority. They do
// not model a device, DMA, or guest mapping; they exercise ownership, byte visibility and scrubbing.
#[cfg(test)]
mod source_tests {
    extern crate std;
    use super::*;
    use shared::{boot_bundle::MAX_BOOT_BUNDLE_BYTES, m1_boot_source::MAX_M1_BOOT_SOURCE_BYTES};
    use std::{
        alloc::{alloc, dealloc, Layout},
        ptr::NonNull,
    };

    use crate::boot_store::AuthorizedBootSourceAllocation;

    fn allocation(visible: usize, ceiling: usize) -> AuthorizedBootSourceAllocation {
        AuthorizedBootSourceAllocation::for_test(visible, ceiling)
    }

    unsafe fn install(base: NonNull<u8>, layout: Layout, epoch: u64) -> Interval {
        let range = Interval::from_start_bytes(base.as_ptr() as usize, layout.size()).unwrap();
        crate::frames::install_test_ledger(&[range]);
        *AUTHORITY.0.get() = BootReservationAuthority {
            initialized: true,
            profile: Some(BootPlatformMemoryProfile::QemuVirtHsBareCoherent),
            next_epoch: epoch,
            ..BootReservationAuthority::new()
        };
        base.as_ptr().write_bytes(0xa5, layout.size());
        range
    }

    #[test]
    fn m1_visible_source_uses_fixed_ceiling_and_real_rounded_owner_until_close() {
        // A v1 allocation remains limited to one bundle; a source byte just above that ceiling
        // cannot reach AUTHORITY or the ledger, even while the authority is uninitialized.
        assert_eq!(
            allocation(MAX_BOOT_BUNDLE_BYTES, MAX_BOOT_BUNDLE_BYTES).maximum_bytes(),
            MAX_BOOT_BUNDLE_BYTES
        );
        let above_v1 = MAX_BOOT_BUNDLE_BYTES + 1;
        assert!(MAX_M1_BOOT_SOURCE_BYTES as usize > MAX_BOOT_BUNDLE_BYTES);
        unsafe {
            crate::frames::install_test_ledger(&[]);
            *AUTHORITY.0.get() = BootReservationAuthority::new();
        }
        for (visible, maximum) in [
            (above_v1, MAX_BOOT_BUNDLE_BYTES),
            (0, MAX_BOOT_BUNDLE_BYTES),
            (1, MAX_BOOT_BUNDLE_BYTES + 1),
            (
                MAX_M1_BOOT_SOURCE_BYTES as usize + 1,
                MAX_M1_BOOT_SOURCE_BYTES as usize,
            ),
        ] {
            assert_eq!(
                prepare_source(allocation(visible, maximum)).unwrap_err(),
                BootReservationError::InvalidSize
            );
        }
        assert_eq!(crate::frames::stats(), (0, 0, 0));
        unsafe {
            assert!(!(*AUTHORITY.0.get()).initialized);
        }

        // The same visible length is authorized by the fixed M1 source ceiling. Its owner rounds
        // to exact whole frames while the public CPU slice remains exactly `above_v1` bytes.
        let m1_ceiling = MAX_M1_BOOT_SOURCE_BYTES as usize;
        let rounded = above_v1.checked_add(FRAME_BYTES - 1).unwrap() / FRAME_BYTES * FRAME_BYTES;
        let layout = Layout::from_size_align(rounded, FRAME_BYTES).unwrap();
        let base = NonNull::new(unsafe { alloc(layout) }).unwrap();
        let range = unsafe { install(base, layout, 37) };
        let zeroed = || unsafe {
            core::slice::from_raw_parts(base.as_ptr(), layout.size())
                .iter()
                .all(|b| *b == 0)
        };
        let mut source = prepare_source(allocation(above_v1, m1_ceiling)).unwrap();
        assert_eq!(source.visible_bytes(), above_v1);
        assert_eq!(source.backing, range);
        assert_eq!(source.backing.end - source.backing.start, rounded);
        assert_eq!(source.lease.epoch(), 37);
        assert_eq!(unsafe { (*AUTHORITY.0.get()).next_epoch }, 38);
        assert_eq!(
            unsafe { (*AUTHORITY.0.get()).source.state },
            ReservationState::Prepared
        );
        assert_eq!(
            crate::frames::stats(),
            (rounded / FRAME_BYTES, rounded / FRAME_BYTES, 0)
        );
        assert!(zeroed(), "allocation scrubs the complete rounded backing");

        source.bytes_mut()[..4].copy_from_slice(b"M1sr");
        assert_eq!(&source.prepared_bytes()[..4], b"M1sr");
        unsafe {
            (*AUTHORITY.0.get()).source.epoch += 1;
        }
        assert_eq!(
            source.seal(),
            Err(BootReservationError::BackingAuthorityMismatch)
        );
        assert_eq!(source.state, SourceTokenState::Prepared);
        assert_eq!(&source.prepared_bytes()[..4], b"M1sr");
        unsafe {
            (*AUTHORITY.0.get()).source.epoch -= 1;
        }
        source.seal().unwrap();
        assert_eq!(source.state, SourceTokenState::Sealed);
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = source.bytes_mut();
        }))
        .is_err());
        assert_eq!(&source.bytes()[..4], b"M1sr");
        assert_eq!(source.aperture_backing().unwrap().visible_bytes(), above_v1);

        let close = source.preflight_close_sealed().unwrap();
        // Preflight has no release side effect; only commit scrubs and releases the exact lease.
        assert_eq!(
            crate::frames::stats(),
            (rounded / FRAME_BYTES, rounded / FRAME_BYTES, 0)
        );
        source.commit_close_sealed(close);
        assert_eq!(source.state, SourceTokenState::Closed);
        assert_eq!(
            crate::frames::stats(),
            (rounded / FRAME_BYTES, 0, rounded / FRAME_BYTES)
        );
        assert!(
            zeroed(),
            "closure scrubs the complete rounded backing before release"
        );
        drop(source);
        unsafe {
            crate::frames::install_test_ledger(&[]);
            *AUTHORITY.0.get() = BootReservationAuthority::new();
            dealloc(base.as_ptr(), layout);
        }
    }

    #[test]
    fn canonical_m1_local_backings_use_exact_parent_slices_without_lending_or_releasing() {
        use shared::m1_boot_source::{
            m1_boot_source_digest, M1BootSourcePolicy, M1BootSourceView,
            M1_BOOT_SOURCE_HEADER_BLOCK_BYTES as PAGE_BYTES,
        };
        let policy = M1BootSourcePolicy {
            generation_sequence: 42,
            topology_policy_digest: [0x71; 32],
            system_workspace_id: 11,
            normal_workspace_id: 12,
            protected_slot_bytes: MAX_M1_BOOT_SOURCE_BYTES + PAGE_BYTES as u64,
        };
        // Canonical codec fixture, not approved kernel artifacts or a local loan.
        let bytes = crate::boot_store::m1::tests::source(policy);
        let digest = m1_boot_source_digest(&bytes);
        let layout = Layout::from_size_align(FRAME_BYTES, FRAME_BYTES).unwrap();
        let base = NonNull::new(unsafe { alloc(layout) }).unwrap();
        let range = unsafe { install(base, layout, 91) };
        let mut source =
            prepare_source(allocation(bytes.len(), MAX_M1_BOOT_SOURCE_BYTES as usize)).unwrap();
        source.bytes_mut().copy_from_slice(&bytes);
        let prepared_view =
            M1BootSourceView::parse(source.prepared_bytes(), policy, &digest).unwrap();
        assert_eq!(
            source.m1_local_aperture_backings(prepared_view, 51, 61),
            Err(BootReservationError::BackingAuthorityMismatch)
        );
        source.seal().unwrap();

        let view = M1BootSourceView::parse(source.bytes(), policy, &digest).unwrap();
        let foreign_view = M1BootSourceView::parse(&bytes, policy, &digest).unwrap();
        assert_eq!(
            source.m1_local_aperture_backings(foreign_view, 51, 61),
            Err(BootReservationError::BackingAuthorityMismatch)
        );
        for (attempt, slot) in [(0, 61), (51, 0)] {
            assert_eq!(
                source.m1_local_aperture_backings(view, attempt, slot),
                Err(BootReservationError::BackingAuthorityMismatch)
            );
        }
        let before = source.bytes().to_vec();
        let [system, normal] = source.m1_local_aperture_backings(view, 51, 61).unwrap();
        assert_eq!(
            source.m1_local_aperture_backings(view, 51, 61).unwrap(),
            [system, normal]
        );
        assert_eq!(
            (system.source_window_id(), normal.source_window_id()),
            (91, 91)
        );
        let system_identity = system.m1_local_identity().unwrap();
        let normal_identity = normal.m1_local_identity().unwrap();
        assert_eq!(
            system_identity,
            view.local_identity(true, 51, 61, 91).unwrap()
        );
        assert_eq!(
            normal_identity,
            view.local_identity(false, 51, 61, 91).unwrap()
        );
        assert_ne!(system_identity, normal_identity);
        assert_eq!(
            system_identity.local_digest(),
            normal_identity.local_digest()
        );
        assert_eq!(system_identity.local_bytes(), normal_identity.local_bytes());
        assert_eq!(source.aperture_backing().unwrap().m1_local_identity(), None);
        assert_eq!(system.hpa_start(), range.start + PAGE_BYTES);
        assert_eq!(system.visible_bytes(), view.system_bundle().bytes().len());
        assert_eq!(normal.visible_bytes(), view.normal_bundle().bytes().len());
        assert_eq!(
            system.hpa_start() + system.window_bytes(),
            normal.hpa_start()
        );
        assert_eq!(
            normal.hpa_start() + normal.visible_bytes(),
            range.start + bytes.len()
        );
        assert!(normal.hpa_start() + normal.window_bytes() > range.start + bytes.len());
        assert!(normal.hpa_start() + normal.window_bytes() <= range.end);
        for (local, bundle) in [
            (system, view.system_bundle()),
            (normal, view.normal_bundle()),
        ] {
            assert_eq!(local.hpa_start() % PAGE_BYTES, 0);
            assert_eq!(local.window_bytes() % PAGE_BYTES, 0);
            assert!(local.window_bytes() <= MAX_BOOT_BUNDLE_BYTES);
            assert_ne!(local.visible_bytes() % PAGE_BYTES, 0);
            let mapped = unsafe {
                core::slice::from_raw_parts(local.hpa_start() as *const u8, local.window_bytes())
            };
            assert_eq!(&mapped[..local.visible_bytes()], bundle.bytes());
            assert!(mapped[local.visible_bytes()..].iter().all(|b| *b == 0));
        }
        assert_eq!(source.bytes(), before);
        assert_eq!(crate::frames::stats(), (1, 1, 0));
        unsafe {
            (*AUTHORITY.0.get()).source.epoch += 1;
        }
        assert_eq!(
            source.m1_local_aperture_backings(view, 51, 61),
            Err(BootReservationError::BackingAuthorityMismatch)
        );
        assert_eq!(source.bytes(), before);
        assert_eq!(crate::frames::stats(), (1, 1, 0));
        unsafe {
            (*AUTHORITY.0.get()).source.epoch -= 1;
        }
        assert_eq!(
            source.m1_local_aperture_backings(view, 51, 61).unwrap(),
            [system, normal]
        );
        drop(source);
        assert_eq!(crate::frames::stats(), (1, 1, 0));
        assert!(!crate::frames::free_frame(range.start));
        assert_eq!(
            unsafe { core::slice::from_raw_parts(base.as_ptr(), bytes.len()) },
            bytes
        );
        unsafe {
            // No local mapping/loan was published. Teardown of this isolated test machine after
            // parent Drop is not a runtime parent-close permit or typed terminal receipt.
            crate::frames::install_test_ledger(&[]);
            *AUTHORITY.0.get() = BootReservationAuthority::new();
            dealloc(base.as_ptr(), layout);
        }
    }

    #[test]
    fn dropping_sealed_source_quarantines_without_scrub_or_early_free() {
        let visible = FRAME_BYTES + 1;
        let rounded = 2 * FRAME_BYTES;
        let layout = Layout::from_size_align(rounded, FRAME_BYTES).unwrap();
        let base = NonNull::new(unsafe { alloc(layout) }).unwrap();
        let _range = unsafe { install(base, layout, 73) };
        let mut source =
            prepare_source(allocation(visible, MAX_M1_BOOT_SOURCE_BYTES as usize)).unwrap();
        source.bytes_mut()[0] = 0x6d;
        source.seal().unwrap();
        let source_start = source.backing.start;
        assert!(crate::frames::owns_boot_extent(&source.lease));
        drop(source); // No external-borrow closure receipt: Drop quarantines the sealed owner.

        assert_eq!(crate::frames::stats(), (2, 2, 0));
        unsafe {
            assert_eq!(
                (*AUTHORITY.0.get()).source.state,
                ReservationState::Quarantined
            );
        }
        assert!(!crate::frames::free_frame(source_start));
        assert_eq!(unsafe { base.as_ptr().read() }, 0x6d); // quarantine does not scrub/reuse.
        unsafe {
            // Test teardown occurs after all source owners are gone; this is not a runtime release.
            crate::frames::install_test_ledger(&[]);
            *AUTHORITY.0.get() = BootReservationAuthority::new();
            dealloc(base.as_ptr(), layout);
        }
    }
}
