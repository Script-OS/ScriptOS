//! Pure bounded 2MiB host-physical extent ledger used by the D121 runtime adapter.
//!
//! The ledger owns allocation state. `PlatformInventory` remains the hardware-fact authority;
//! this type is its resource-accounting consumer and never reparses or invents RAM.

use shared::device_gateway::WorkspaceResourceIdentity;

pub const FRAME_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_LEDGER_FRAMES: usize = 512;
pub const MAX_RAM_INTERVALS: usize = 96;
pub const MAX_RESERVATIONS: usize = 112;

pub const RES_FIRMWARE_DTB: u8 = 1 << 0;
pub const RES_LEGACY_BOOT_DOMAIN: u8 = 1 << 1;
pub const RES_LEGACY_IMAGE: u8 = 1 << 2;
pub const RES_LEGACY_HIGH_GUARD: u8 = 1 << 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interval {
    pub start: usize,
    pub end: usize,
}

impl Interval {
    pub const EMPTY: Self = Self { start: 0, end: 0 };

    pub const fn from_start_bytes(start: usize, bytes: usize) -> Option<Self> {
        match start.checked_add(bytes) {
            Some(end) if bytes != 0 => Some(Self { start, end }),
            _ => None,
        }
    }

    const fn bytes(self) -> usize {
        self.end - self.start
    }
}

#[derive(Clone, Copy)]
pub struct Reservation {
    pub range: Interval,
    pub reason: u8,
}

impl Reservation {
    pub const EMPTY: Self = Self {
        range: Interval::EMPTY,
        reason: 0,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LedgerCapacity {
    RamInterval,
    Reservation,
    Frame,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LedgerError {
    MissingRam,
    InvalidRange,
    AddressOverflow,
    OverlappingRam,
    ReservationOutsideRam,
    CapacityExceeded {
        class: LedgerCapacity,
        required: usize,
        ceiling: usize,
    },
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootFrameLeasePurpose {
    Queue = 1,
    Source = 2,
    Handoff = 3,
    KernelResident = 4,
    KernelStack = 5,
    KernelVsPageTables = 6,
    KernelGStageTables = 7,
}

/// A non-zero, typed authority-local owner identity for a boot extent.
///
/// The value is an accounting fact inside HiveBase, not a user-visible capability. It never
/// leaves this module; callers receive the opaque move-only lease below.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BootFrameLeaseId {
    purpose: BootFrameLeasePurpose,
    epoch: u64,
    ordinal: u16,
}

impl BootFrameLeaseId {
    const fn new(purpose: BootFrameLeasePurpose, epoch: u64, ordinal: u16) -> Option<Self> {
        if epoch == 0 {
            None
        } else {
            Some(Self {
                purpose,
                epoch,
                ordinal,
            })
        }
    }

    const fn epoch(self) -> u64 {
        self.epoch
    }

    const fn purpose(self) -> BootFrameLeasePurpose {
        self.purpose
    }

    const fn ordinal(self) -> u16 {
        self.ordinal
    }
}

/// Opaque move-only ownership of one exact run in this ledger. The private identity/range pairing
/// prevents callers from assembling a release request out of an address and a copied epoch.
#[derive(Debug)]
pub(crate) struct BootFrameLease {
    id: BootFrameLeaseId,
    extent: Interval,
}

impl BootFrameLease {
    #[cfg(test)]
    pub(crate) fn for_test(
        purpose: BootFrameLeasePurpose,
        epoch: u64,
        ordinal: u16,
        extent: Interval,
    ) -> Self {
        Self {
            id: BootFrameLeaseId::new(purpose, epoch, ordinal)
                .expect("test lease identity must be non-zero"),
            extent,
        }
    }

    pub(crate) const fn epoch(&self) -> u64 {
        self.id.epoch()
    }

    pub(crate) const fn extent(&self) -> Interval {
        self.extent
    }

    pub(crate) const fn purpose(&self) -> BootFrameLeasePurpose {
        self.id.purpose()
    }

    pub(crate) const fn ordinal(&self) -> u16 {
        self.id.ordinal()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WorkspaceFrameLeaseId {
    workspace: WorkspaceResourceIdentity,
    epoch: u64,
}

/// Move-only physical ownership within the single machine ledger. This is not a Preserve
/// commitment receipt: the resource transaction must separately bind its OperationId, quotas,
/// guest mappings and closure proofs to this lease. No caller can construct it from an address.
#[derive(Debug)]
pub(crate) struct WorkspaceFrameLease {
    id: WorkspaceFrameLeaseId,
    extent: Interval,
}

impl WorkspaceFrameLease {
    pub(crate) const fn epoch(&self) -> u64 {
        self.id.epoch
    }

    #[cfg(test)]
    pub(crate) fn for_test(
        workspace: WorkspaceResourceIdentity,
        epoch: u64,
        extent: Interval,
    ) -> Self {
        assert_ne!(epoch, 0);
        Self {
            id: WorkspaceFrameLeaseId { workspace, epoch },
            extent,
        }
    }

    pub(crate) const fn workspace(&self) -> WorkspaceResourceIdentity {
        self.id.workspace
    }

    pub(crate) const fn extent(&self) -> Interval {
        self.extent
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrameOwner {
    Free,
    LegacyRuntime,
    Boot {
        lease: BootFrameLeaseId,
        extent: Interval,
    },
    Quarantined {
        lease: BootFrameLeaseId,
        extent: Interval,
    },
    Workspace {
        lease: WorkspaceFrameLeaseId,
        extent: Interval,
    },
    WorkspaceQuarantined {
        lease: WorkspaceFrameLeaseId,
        extent: Interval,
    },
}

#[derive(Clone, Copy)]
struct FrameRecord {
    base: usize,
    reservation_reasons: u8,
    owner: FrameOwner,
}

impl FrameRecord {
    const EMPTY: Self = Self {
        base: 0,
        reservation_reasons: 0,
        owner: FrameOwner::Free,
    };

    const fn is_free(self) -> bool {
        self.reservation_reasons == 0 && matches!(self.owner, FrameOwner::Free)
    }

    const fn is_allocated(self) -> bool {
        !matches!(self.owner, FrameOwner::Free)
    }
}

#[derive(Clone, Copy)]
pub struct LedgerStats {
    pub source_ram_ranges: usize,
    pub raw_ram_bytes: u64,
    pub alignment_tail_bytes: u64,
    pub frames: usize,
    pub reserved: usize,
    pub allocated: usize,
    pub free: usize,
    /// Frames claimed by the legacy first-fit adapter.
    pub legacy_runtime_frames: usize,
    /// Frames held by live typed boot leases.
    pub live_boot_frames: usize,
    /// Frames held by live typed workspace leases.
    pub live_workspace_frames: usize,
    /// Frames permanently retained after an uncertain close.
    pub quarantined_frames: usize,
}

#[derive(Clone, Copy)]
pub struct FrameLedger {
    frames: [FrameRecord; MAX_LEDGER_FRAMES],
    frame_count: usize,
    source_ram_ranges: usize,
    raw_ram_bytes: u64,
    alignment_tail_bytes: u64,
    last_workspace_lease_epoch: u64,
}

impl FrameLedger {
    pub const fn empty() -> Self {
        Self {
            frames: [FrameRecord::EMPTY; MAX_LEDGER_FRAMES],
            frame_count: 0,
            source_ram_ranges: 0,
            raw_ram_bytes: 0,
            alignment_tail_bytes: 0,
            last_workspace_lease_epoch: 0,
        }
    }

    pub fn build(ram: &[Interval], reservations: &[Reservation]) -> Result<Self, LedgerError> {
        if ram.is_empty() {
            return Err(LedgerError::MissingRam);
        }
        if ram.len() > MAX_RAM_INTERVALS {
            return Err(capacity(
                LedgerCapacity::RamInterval,
                ram.len(),
                MAX_RAM_INTERVALS,
            ));
        }
        if reservations.len() > MAX_RESERVATIONS {
            return Err(capacity(
                LedgerCapacity::Reservation,
                reservations.len(),
                MAX_RESERVATIONS,
            ));
        }

        let mut sorted = [Interval::EMPTY; MAX_RAM_INTERVALS];
        sorted[..ram.len()].copy_from_slice(ram);
        insertion_sort(&mut sorted[..ram.len()]);
        for interval in &sorted[..ram.len()] {
            if interval.end <= interval.start {
                return Err(LedgerError::InvalidRange);
            }
        }

        let mut normalized = [Interval::EMPTY; MAX_RAM_INTERVALS];
        let mut normalized_count = 0usize;
        for interval in sorted[..ram.len()].iter().copied() {
            if normalized_count == 0 {
                normalized[0] = interval;
                normalized_count = 1;
                continue;
            }
            let previous = &mut normalized[normalized_count - 1];
            if interval.start < previous.end {
                return Err(LedgerError::OverlappingRam);
            }
            if interval.start == previous.end {
                previous.end = interval.end;
            } else {
                normalized[normalized_count] = interval;
                normalized_count += 1;
            }
        }

        let mut ledger = Self::empty();
        ledger.source_ram_ranges = ram.len();
        for interval in &normalized[..normalized_count] {
            ledger.raw_ram_bytes = ledger
                .raw_ram_bytes
                .checked_add(interval.bytes() as u64)
                .ok_or(LedgerError::AddressOverflow)?;
            let aligned_start = align_up(interval.start)?;
            let aligned_end = align_down(interval.end);
            if aligned_start >= aligned_end {
                ledger.alignment_tail_bytes = ledger
                    .alignment_tail_bytes
                    .checked_add(interval.bytes() as u64)
                    .ok_or(LedgerError::AddressOverflow)?;
                continue;
            }
            ledger.alignment_tail_bytes = ledger
                .alignment_tail_bytes
                .checked_add((aligned_start - interval.start) as u64)
                .and_then(|value| value.checked_add((interval.end - aligned_end) as u64))
                .ok_or(LedgerError::AddressOverflow)?;
            let required = ledger
                .frame_count
                .checked_add((aligned_end - aligned_start) / FRAME_BYTES)
                .ok_or(LedgerError::AddressOverflow)?;
            if required > MAX_LEDGER_FRAMES {
                return Err(capacity(LedgerCapacity::Frame, required, MAX_LEDGER_FRAMES));
            }
            let mut base = aligned_start;
            while base < aligned_end {
                ledger.frames[ledger.frame_count] = FrameRecord {
                    base,
                    reservation_reasons: 0,
                    owner: FrameOwner::Free,
                };
                ledger.frame_count += 1;
                base = base
                    .checked_add(FRAME_BYTES)
                    .ok_or(LedgerError::AddressOverflow)?;
            }
        }

        for reservation in reservations {
            if reservation.reason == 0 || reservation.range.end <= reservation.range.start {
                return Err(LedgerError::InvalidRange);
            }
            if !covered_by_ram(
                &normalized[..normalized_count],
                reservation.range.start,
                reservation.range.end,
            ) {
                return Err(LedgerError::ReservationOutsideRam);
            }
            for frame in &mut ledger.frames[..ledger.frame_count] {
                let frame_end = frame
                    .base
                    .checked_add(FRAME_BYTES)
                    .ok_or(LedgerError::AddressOverflow)?;
                if frame.base < reservation.range.end && reservation.range.start < frame_end {
                    frame.reservation_reasons |= reservation.reason;
                }
            }
        }
        Ok(ledger)
    }

    pub fn stats(&self) -> LedgerStats {
        let mut reserved = 0usize;
        let mut allocated = 0usize;
        let mut legacy_runtime_frames = 0usize;
        let mut live_boot_frames = 0usize;
        let mut live_workspace_frames = 0usize;
        let mut quarantined_frames = 0usize;
        for frame in &self.frames[..self.frame_count] {
            reserved += if frame.reservation_reasons != 0 { 1 } else { 0 };
            // `allocated` is the complete non-Free owner count, including typed boot/workspace
            // reservations and quarantined frames. `reserved` is a separate physical
            // reservation mask (firmware/legacy protected ranges), and never overlaps an owner.
            allocated += if frame.is_allocated() { 1 } else { 0 };
            match frame.owner {
                FrameOwner::LegacyRuntime => legacy_runtime_frames += 1,
                FrameOwner::Boot { .. } => live_boot_frames += 1,
                FrameOwner::Workspace { .. } => live_workspace_frames += 1,
                FrameOwner::Quarantined { .. } | FrameOwner::WorkspaceQuarantined { .. } => {
                    quarantined_frames += 1
                }
                FrameOwner::Free => {}
            }
        }
        LedgerStats {
            source_ram_ranges: self.source_ram_ranges,
            raw_ram_bytes: self.raw_ram_bytes,
            alignment_tail_bytes: self.alignment_tail_bytes,
            frames: self.frame_count,
            reserved,
            allocated,
            free: self.frame_count - reserved - allocated,
            legacy_runtime_frames,
            live_boot_frames,
            live_workspace_frames,
            quarantined_frames,
        }
    }

    /// Return the exact physical extent charge for one workspace identity.  Counts whole
    /// 2MiB frames and deliberately excludes logical 4KiB commitment or resident-slot state.
    pub(crate) fn workspace_frame_counts(
        &self,
        workspace: WorkspaceResourceIdentity,
    ) -> (usize, usize) {
        let mut live = 0usize;
        let mut quarantined = 0usize;
        for frame in &self.frames[..self.frame_count] {
            match frame.owner {
                FrameOwner::Workspace { lease, .. } if lease.workspace == workspace => live += 1,
                FrameOwner::WorkspaceQuarantined { lease, .. } if lease.workspace == workspace => {
                    quarantined += 1
                }
                _ => {}
            }
        }
        (live, quarantined)
    }

    #[cfg(test)]
    pub fn is_free(&self, hpa: usize) -> bool {
        self.frames[..self.frame_count]
            .iter()
            .find(|frame| frame.base == hpa)
            .is_some_and(|frame| frame.is_free())
    }

    pub fn allocate_at_or_above(&mut self, minimum: usize) -> Option<usize> {
        let frame = self.frames[..self.frame_count]
            .iter_mut()
            .find(|frame| frame.base >= minimum && frame.is_free())?;
        frame.owner = FrameOwner::LegacyRuntime;
        Some(frame.base)
    }

    pub fn free(&mut self, hpa: usize) -> bool {
        let Some(frame) = self.frames[..self.frame_count]
            .iter_mut()
            .find(|frame| frame.base == hpa)
        else {
            return false;
        };
        if frame.reservation_reasons != 0 || !matches!(frame.owner, FrameOwner::LegacyRuntime) {
            return false;
        }
        frame.owner = FrameOwner::Free;
        true
    }

    pub fn mark_runtime(&mut self, range: Interval, allocated: bool) -> bool {
        if range.end <= range.start
            || range.start % FRAME_BYTES != 0
            || range.end % FRAME_BYTES != 0
        {
            return false;
        }
        let needed = (range.end - range.start) / FRAME_BYTES;
        let mut matched = 0usize;
        for frame in &self.frames[..self.frame_count] {
            if range.start <= frame.base && frame.base < range.end {
                let valid_owner = if allocated {
                    frame.reservation_reasons == 0 && matches!(frame.owner, FrameOwner::Free)
                } else {
                    matches!(frame.owner, FrameOwner::LegacyRuntime)
                };
                if !valid_owner {
                    return false;
                }
                matched += 1;
            }
        }
        if matched != needed {
            return false;
        }
        for frame in &mut self.frames[..self.frame_count] {
            if range.start <= frame.base && frame.base < range.end {
                frame.owner = if allocated {
                    FrameOwner::LegacyRuntime
                } else {
                    FrameOwner::Free
                };
            }
        }
        true
    }

    /// Claim the first physically contiguous run of whole, unreserved 2MiB frames for a typed
    /// boot lease.  The search is performed completely before mutation, so a failed claim is
    /// observationally atomic.
    pub(crate) fn claim_boot_extent(
        &mut self,
        frame_count: usize,
        purpose: BootFrameLeasePurpose,
        epoch: u64,
        ordinal: u16,
    ) -> Option<BootFrameLease> {
        let id = BootFrameLeaseId::new(purpose, epoch, ordinal)?;
        if frame_count == 0
            || frame_count > self.frame_count
            || self.frames[..self.frame_count].iter().any(|frame| {
                matches!(
                    frame.owner,
                    FrameOwner::Boot { lease, .. } | FrameOwner::Quarantined { lease, .. }
                        if lease == id
                )
            })
        {
            return None;
        }
        let (start, end, extent) = self.free_extent_indices(frame_count)?;
        for claimed in &mut self.frames[start..end] {
            claimed.owner = FrameOwner::Boot { lease: id, extent };
        }
        Some(BootFrameLease { id, extent })
    }

    /// Charge real, exclusive backing to a workspace. This low-level allocation is not a
    /// retryable resource operation; its owner must retain the lease in that operation's journal.
    /// Failed allocation consumes neither frames nor an epoch. Exhaustion never wraps the epoch.
    pub(crate) fn claim_workspace_extent(
        &mut self,
        frame_count: usize,
        workspace: WorkspaceResourceIdentity,
    ) -> Option<WorkspaceFrameLease> {
        let epoch = self.last_workspace_lease_epoch.checked_add(1)?;
        let (start, end, extent) = self.free_extent_indices(frame_count)?;
        let id = WorkspaceFrameLeaseId { workspace, epoch };
        for claimed in &mut self.frames[start..end] {
            claimed.owner = FrameOwner::Workspace { lease: id, extent };
        }
        self.last_workspace_lease_epoch = epoch;
        Some(WorkspaceFrameLease { id, extent })
    }

    pub(crate) fn owns_workspace_extent(&self, lease: &WorkspaceFrameLease) -> bool {
        let Some((start, end)) = self.exact_extent_indices(lease.extent) else {
            return false;
        };
        self.frames[start..end].iter().all(|frame| {
            frame.reservation_reasons == 0
                && frame.owner
                    == (FrameOwner::Workspace {
                        lease: lease.id,
                        extent: lease.extent,
                    })
        })
    }

    /// Return physical backing only after the owner has closed translations/references and
    /// scrubbed it. This ledger does not perform or attest that closure, nor release commitment.
    /// Failed validation returns the same lease and leaves every frame charged.
    pub(crate) fn release_workspace_extent(
        &mut self,
        lease: WorkspaceFrameLease,
    ) -> Result<(), WorkspaceFrameLease> {
        if !self.owns_workspace_extent(&lease) {
            return Err(lease);
        }
        let (start, end) = self
            .exact_extent_indices(lease.extent)
            .expect("owns_workspace_extent validated the exact interval");
        for frame in &mut self.frames[start..end] {
            frame.owner = FrameOwner::Free;
        }
        Ok(())
    }

    /// Permanently retain backing when safe closure is uncertain. Quarantine consumes the lease
    /// without refunding physical capacity; no release path accepts the quarantined owner.
    pub(crate) fn quarantine_workspace_extent(
        &mut self,
        lease: WorkspaceFrameLease,
    ) -> Result<(), WorkspaceFrameLease> {
        if !self.owns_workspace_extent(&lease) {
            return Err(lease);
        }
        let (start, end) = self
            .exact_extent_indices(lease.extent)
            .expect("owns_workspace_extent validated the exact interval");
        for frame in &mut self.frames[start..end] {
            frame.owner = FrameOwner::WorkspaceQuarantined {
                lease: lease.id,
                extent: lease.extent,
            };
        }
        Ok(())
    }

    fn free_extent_indices(&self, frame_count: usize) -> Option<(usize, usize, Interval)> {
        if frame_count == 0 || frame_count > self.frame_count {
            return None;
        }
        let mut run_start = 0usize;
        let mut run_length = 0usize;
        let mut index = 0usize;
        while index < self.frame_count {
            let frame = self.frames[index];
            let physically_follows = index > 0
                && self.frames[index - 1].base.checked_add(FRAME_BYTES) == Some(frame.base);
            if frame.is_free() {
                if run_length == 0 || !physically_follows {
                    run_start = index;
                    run_length = 1;
                } else {
                    run_length += 1;
                }
                if run_length == frame_count {
                    let start = self.frames[run_start].base;
                    let bytes = frame_count.checked_mul(FRAME_BYTES)?;
                    let range = Interval::from_start_bytes(start, bytes)?;
                    return Some((run_start, index + 1, range));
                }
            } else {
                run_length = 0;
            }
            index += 1;
        }
        None
    }

    /// Check one complete boot run without mutation; partial or differently typed ownership never
    /// passes this preflight.
    pub(crate) fn owns_boot_extent(&self, lease: &BootFrameLease) -> bool {
        let range = lease.extent;
        let Some((start, end)) = self.exact_extent_indices(range) else {
            return false;
        };
        self.frames[start..end].iter().all(|frame| {
            frame.owner
                == (FrameOwner::Boot {
                    lease: lease.id,
                    extent: range,
                })
        })
    }

    /// Release exactly a previously claimed boot run. Every frame must match the exact typed
    /// owner; a wrong start, count, epoch, purpose, reservation or quarantine leaves the ledger
    /// unchanged.
    pub(crate) fn release_boot_extent(&mut self, lease: &BootFrameLease) -> bool {
        if !self.owns_boot_extent(lease) {
            return false;
        }
        let range = lease.extent;
        let (start, end) = self
            .exact_extent_indices(range)
            .expect("owns_boot_extent validated the exact interval");
        for frame in &mut self.frames[start..end] {
            frame.owner = FrameOwner::Free;
        }
        true
    }

    /// Permanently quarantine exactly a previously claimed boot run.  A quarantined frame is
    /// accounted as allocated forever in this ledger and cannot be returned by either legacy or
    /// typed release paths.
    pub(crate) fn quarantine_boot_extent(&mut self, lease: &BootFrameLease) -> bool {
        let range = lease.extent;
        let Some((start, end)) = self.exact_extent_indices(range) else {
            return false;
        };
        if self.frames[start..end].iter().any(|frame| {
            frame.owner
                != (FrameOwner::Boot {
                    lease: lease.id,
                    extent: range,
                })
        }) {
            return false;
        }
        for frame in &mut self.frames[start..end] {
            frame.owner = FrameOwner::Quarantined {
                lease: lease.id,
                extent: range,
            };
        }
        true
    }

    fn exact_extent_indices(&self, range: Interval) -> Option<(usize, usize)> {
        if range.end <= range.start
            || range.start % FRAME_BYTES != 0
            || range.end % FRAME_BYTES != 0
        {
            return None;
        }
        let frame_count = (range.end - range.start).checked_div(FRAME_BYTES)?;
        if frame_count == 0 {
            return None;
        }
        let start = self
            .frames
            .get(..self.frame_count)?
            .iter()
            .position(|frame| frame.base == range.start)?;
        let end = start.checked_add(frame_count)?;
        if end > self.frame_count
            || self.frames[end - 1].base.checked_add(FRAME_BYTES)? != range.end
        {
            return None;
        }
        for index in start..end {
            if index > start
                && self.frames[index - 1].base.checked_add(FRAME_BYTES)
                    != Some(self.frames[index].base)
            {
                return None;
            }
        }
        Some((start, end))
    }
}

fn insertion_sort(intervals: &mut [Interval]) {
    for index in 1..intervals.len() {
        let value = intervals[index];
        let mut cursor = index;
        while cursor > 0 && intervals[cursor - 1].start > value.start {
            intervals[cursor] = intervals[cursor - 1];
            cursor -= 1;
        }
        intervals[cursor] = value;
    }
}

fn covered_by_ram(ram: &[Interval], start: usize, end: usize) -> bool {
    let mut cursor = start;
    while cursor < end {
        let Some(interval) = ram
            .iter()
            .find(|interval| interval.start <= cursor && cursor < interval.end)
        else {
            return false;
        };
        cursor = core::cmp::min(interval.end, end);
    }
    true
}

fn align_up(value: usize) -> Result<usize, LedgerError> {
    value
        .checked_add(FRAME_BYTES - 1)
        .map(|aligned| aligned & !(FRAME_BYTES - 1))
        .ok_or(LedgerError::AddressOverflow)
}

const fn align_down(value: usize) -> usize {
    value & !(FRAME_BYTES - 1)
}

fn capacity(class: LedgerCapacity, required: usize, ceiling: usize) -> LedgerError {
    LedgerError::CapacityExceeded {
        class,
        required,
        ceiling,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn interval(start: usize, bytes: usize) -> Interval {
        Interval::from_start_bytes(start, bytes).unwrap()
    }

    #[test]
    fn multi_range_allocation_and_recovery_cross_the_old_boundary() {
        let ram = [
            interval(0x8000_0000, 0x1000_0000),
            interval(0xa000_0000, 0x0800_0000),
        ];
        let reservations = [Reservation {
            range: interval(0x8000_0000, 0x0400_0000),
            reason: RES_LEGACY_BOOT_DOMAIN,
        }];
        let mut ledger = FrameLedger::build(&ram, &reservations).unwrap();
        let before = ledger.stats();
        assert_eq!(before.source_ram_ranges, 2);
        let high = ledger.allocate_at_or_above(0x9000_0000).unwrap();
        assert!(high >= 0xa000_0000);
        assert!(ledger.free(high));
        let after = ledger.stats();
        assert_eq!(before.free, after.free);
        assert_eq!(before.allocated, after.allocated);
    }

    #[test]
    fn adjacent_ranges_merge_before_alignment_and_tails_are_accounted() {
        let ram = [
            interval(0x8000_1000, 0x000f_f000),
            interval(0x8010_0000, 0x0030_1000),
        ];
        let ledger = FrameLedger::build(&ram, &[]).unwrap();
        let stats = ledger.stats();
        assert_eq!(stats.raw_ram_bytes, 0x0040_0000);
        assert_eq!(stats.frames, 1);
        assert_eq!(stats.alignment_tail_bytes, 0x0020_0000);
    }

    #[test]
    fn reservations_round_to_extent_without_becoming_free_on_runtime_release() {
        let ram = [interval(0x8000_0000, 0x0080_0000)];
        let reservations = [Reservation {
            range: interval(0x8000_1000, 0x1000),
            reason: RES_FIRMWARE_DTB,
        }];
        let mut ledger = FrameLedger::build(&ram, &reservations).unwrap();
        assert!(!ledger.is_free(0x8000_0000));
        assert!(!ledger.mark_runtime(interval(0x8000_0000, FRAME_BYTES), true));
        assert!(!ledger.free(0x8000_0000));
    }

    #[test]
    fn capacity_overlap_and_outside_reservation_fail_closed() {
        let too_large = [interval(0x8000_0000, (MAX_LEDGER_FRAMES + 1) * FRAME_BYTES)];
        assert!(matches!(
            FrameLedger::build(&too_large, &[]),
            Err(LedgerError::CapacityExceeded {
                class: LedgerCapacity::Frame,
                required,
                ceiling: MAX_LEDGER_FRAMES,
            }) if required == MAX_LEDGER_FRAMES + 1
        ));

        let overlap = [
            interval(0x8000_0000, 0x0040_0000),
            interval(0x8020_0000, 0x0040_0000),
        ];
        assert!(matches!(
            FrameLedger::build(&overlap, &[]),
            Err(LedgerError::OverlappingRam)
        ));

        let ram = [interval(0x8000_0000, 0x0040_0000)];
        let outside = [Reservation {
            range: interval(0x9000_0000, FRAME_BYTES),
            reason: RES_LEGACY_IMAGE,
        }];
        assert!(matches!(
            FrameLedger::build(&ram, &outside),
            Err(LedgerError::ReservationOutsideRam)
        ));
    }

    #[test]
    fn boot_extent_roundtrip_counts_typed_owner_and_requires_exact_lease() {
        let ram = [interval(0x8000_0000, 8 * FRAME_BYTES)];
        let mut ledger = FrameLedger::build(&ram, &[]).unwrap();
        let lease = ledger
            .claim_boot_extent(3, BootFrameLeasePurpose::Queue, 11, 0)
            .unwrap();
        let range = lease.extent();
        assert_eq!(range, interval(0x8000_0000, 3 * FRAME_BYTES));
        assert_eq!(ledger.stats().allocated, 3);
        let stats = ledger.stats();
        assert_eq!(stats.legacy_runtime_frames, 0);
        assert_eq!(stats.live_boot_frames, 3);
        assert_eq!(stats.live_workspace_frames, 0);
        assert_eq!(stats.quarantined_frames, 0);
        assert!(ledger
            .claim_boot_extent(1, BootFrameLeasePurpose::Queue, 11, 0)
            .is_none());
        assert_eq!(ledger.stats().allocated, 3);
        assert!(ledger.owns_boot_extent(&lease));
        assert!(ledger.release_boot_extent(&lease));
        assert!(!ledger.owns_boot_extent(&lease));
        assert_eq!(ledger.stats().allocated, 0);
        assert!(ledger.is_free(range.start));
    }

    #[test]
    fn boot_claim_requires_one_physical_contiguous_run_and_does_not_cross_ram_gap() {
        let ram = [
            interval(0x8000_0000, 2 * FRAME_BYTES),
            interval(0x8060_0000, 2 * FRAME_BYTES),
        ];
        let mut ledger = FrameLedger::build(&ram, &[]).unwrap();
        let before = ledger.stats();
        assert!(ledger
            .claim_boot_extent(3, BootFrameLeasePurpose::Source, 1, 0)
            .is_none());
        assert_eq!(ledger.stats().allocated, before.allocated);
        let first = ledger
            .claim_boot_extent(2, BootFrameLeasePurpose::Source, 1, 0)
            .unwrap();
        assert_eq!(first.extent(), interval(0x8000_0000, 2 * FRAME_BYTES));
        let second = ledger
            .claim_boot_extent(2, BootFrameLeasePurpose::Source, 2, 0)
            .unwrap();
        assert_eq!(second.extent(), interval(0x8060_0000, 2 * FRAME_BYTES));
    }

    #[test]
    fn boot_claim_can_start_at_first_frame_after_a_physical_gap() {
        let ram = [
            interval(0x8000_0000, 2 * FRAME_BYTES),
            interval(0x8060_0000, 3 * FRAME_BYTES),
        ];
        let mut ledger = FrameLedger::build(&ram, &[]).unwrap();
        let legacy0 = ledger.allocate_at_or_above(0).unwrap();
        let legacy1 = ledger.allocate_at_or_above(0).unwrap();
        assert_eq!(legacy0, 0x8000_0000);
        assert_eq!(legacy1, 0x8020_0000);
        let lease = ledger
            .claim_boot_extent(3, BootFrameLeasePurpose::Source, 2, 0)
            .unwrap();
        assert_eq!(lease.extent(), interval(0x8060_0000, 3 * FRAME_BYTES));
    }

    #[test]
    fn quarantined_boot_extent_is_not_reclaimable_or_legacy_freeable() {
        let ram = [interval(0x8000_0000, 2 * FRAME_BYTES)];
        let mut ledger = FrameLedger::build(&ram, &[]).unwrap();
        let lease = ledger
            .claim_boot_extent(1, BootFrameLeasePurpose::Source, 9, 0)
            .unwrap();
        let range = lease.extent();
        assert!(ledger.quarantine_boot_extent(&lease));
        assert_eq!(ledger.stats().allocated, 1);
        assert_eq!(ledger.stats().quarantined_frames, 1);
        assert_eq!(ledger.stats().live_boot_frames, 0);
        assert!(!ledger.release_boot_extent(&lease));
        assert!(!ledger.free(range.start));
        assert!(ledger
            .claim_boot_extent(2, BootFrameLeasePurpose::Source, 10, 0)
            .is_none());
        assert_eq!(ledger.stats().allocated, 1);
    }

    #[test]
    fn kernel_extent_ordinals_allow_scatter_without_weakening_exact_release() {
        let ram = [interval(0x8000_0000, 5 * FRAME_BYTES)];
        let mut ledger = FrameLedger::build(&ram, &[]).unwrap();
        let separator = ledger.allocate_at_or_above(0x8020_0000).unwrap();
        assert_eq!(separator, 0x8020_0000);

        let first = ledger
            .claim_boot_extent(1, BootFrameLeasePurpose::KernelResident, 17, 0)
            .unwrap();
        let second = ledger
            .claim_boot_extent(1, BootFrameLeasePurpose::KernelResident, 17, 1)
            .unwrap();
        assert_eq!(first.purpose(), BootFrameLeasePurpose::KernelResident);
        assert_eq!(first.ordinal(), 0);
        assert_eq!(second.ordinal(), 1);
        assert_ne!(first.extent().end, second.extent().start);
        assert!(ledger
            .claim_boot_extent(1, BootFrameLeasePurpose::KernelResident, 17, 1)
            .is_none());
        assert!(ledger.release_boot_extent(&first));
        assert!(ledger.owns_boot_extent(&second));
        assert!(ledger.release_boot_extent(&second));
        assert!(ledger.free(separator));
        assert_eq!(ledger.stats().allocated, 0);
    }

    #[test]
    fn invalid_boot_claims_are_zero_mutation() {
        let ram = [interval(0x8000_0000, 2 * FRAME_BYTES)];
        let mut ledger = FrameLedger::build(&ram, &[]).unwrap();
        let before = ledger;
        assert!(ledger
            .claim_boot_extent(0, BootFrameLeasePurpose::Queue, 2, 0)
            .is_none());
        assert_eq!(ledger.stats().allocated, before.stats().allocated);
        assert!(ledger
            .claim_boot_extent(1, BootFrameLeasePurpose::Queue, 0, 0)
            .is_none());
        assert_eq!(ledger.stats().allocated, before.stats().allocated);
    }

    fn workspace(slot: u32, generation: u32) -> WorkspaceResourceIdentity {
        WorkspaceResourceIdentity::new(slot, generation).unwrap()
    }

    fn assert_allocation_unchanged(ledger: &FrameLedger, before: &FrameLedger) {
        assert_eq!(
            ledger.last_workspace_lease_epoch,
            before.last_workspace_lease_epoch
        );
        assert_eq!(ledger.frame_count, before.frame_count);
        for (actual, expected) in ledger.frames.iter().zip(&before.frames) {
            assert_eq!(actual.base, expected.base);
            assert_eq!(actual.reservation_reasons, expected.reservation_reasons);
            assert_eq!(actual.owner, expected.owner);
        }
    }

    #[test]
    fn workspace_leases_share_physical_accounting_with_boot_and_legacy_owners() {
        let ram = [interval(0x8000_0000, 8 * FRAME_BYTES)];
        let reservations = [Reservation {
            range: interval(0x8000_1000, 4096),
            reason: RES_FIRMWARE_DTB,
        }];
        let mut ledger = FrameLedger::build(&ram, &reservations).unwrap();
        let boot = ledger
            .claim_boot_extent(1, BootFrameLeasePurpose::Source, 1, 0)
            .unwrap();
        let legacy = ledger.allocate_at_or_above(0).unwrap();
        let first = ledger.claim_workspace_extent(2, workspace(1, 1)).unwrap();
        let second = ledger.claim_workspace_extent(1, workspace(2, 1)).unwrap();
        assert_eq!(first.workspace(), workspace(1, 1));
        assert_eq!(first.extent(), interval(0x8060_0000, 2 * FRAME_BYTES));
        assert_eq!(second.extent(), interval(0x80a0_0000, FRAME_BYTES));
        assert_eq!(ledger.stats().reserved, 1);
        assert_eq!(ledger.stats().allocated, 5);
        assert_eq!(ledger.stats().free, 2);
        let stats = ledger.stats();
        assert_eq!(stats.legacy_runtime_frames, 1);
        assert_eq!(stats.live_boot_frames, 1);
        assert_eq!(stats.live_workspace_frames, 3);
        assert_eq!(stats.quarantined_frames, 0);
        assert_eq!(ledger.workspace_frame_counts(workspace(1, 1)), (2, 0));
        assert_eq!(ledger.workspace_frame_counts(workspace(2, 1)), (1, 0));
        assert!(!ledger.free(first.extent().start));
        assert!(!ledger.mark_runtime(first.extent(), false));
        assert!(!ledger.mark_runtime(first.extent(), true));
        let forged_boot = BootFrameLease::for_test(
            BootFrameLeasePurpose::Source,
            first.id.epoch,
            0,
            first.extent(),
        );
        assert!(!ledger.release_boot_extent(&forged_boot));
        assert!(!ledger.quarantine_boot_extent(&forged_boot));
        ledger.release_workspace_extent(first).unwrap();
        assert!(ledger.owns_workspace_extent(&second));
        assert!(ledger.owns_boot_extent(&boot));
        assert!(ledger.free(legacy));
        assert!(ledger.release_boot_extent(&boot));
        ledger.release_workspace_extent(second).unwrap();
        assert_eq!(ledger.stats().free, 7);
        assert_eq!(ledger.stats().allocated, 0);
    }

    #[test]
    fn workspace_claims_do_not_cross_holes_or_consume_epochs_on_failure() {
        let ram = [
            interval(0x8000_0000, 2 * FRAME_BYTES),
            interval(0x8080_0000, 3 * FRAME_BYTES),
        ];
        let mut ledger = FrameLedger::build(&ram, &[]).unwrap();
        let before = ledger;
        for count in [0, 4, 6, usize::MAX] {
            assert!(ledger
                .claim_workspace_extent(count, workspace(1, 1))
                .is_none());
            assert_allocation_unchanged(&ledger, &before);
        }
        let lease = ledger.claim_workspace_extent(3, workspace(1, 1)).unwrap();
        assert_eq!(lease.extent(), interval(0x8080_0000, 3 * FRAME_BYTES));
        let separator = ledger.allocate_at_or_above(0x8020_0000).unwrap();
        let before = ledger;
        assert!(ledger.claim_workspace_extent(2, workspace(1, 1)).is_none());
        assert_allocation_unchanged(&ledger, &before);
        assert!(ledger.free(separator));
        let other = ledger.claim_workspace_extent(2, workspace(1, 1)).unwrap();
        assert_eq!(other.extent(), interval(0x8000_0000, 2 * FRAME_BYTES));
        assert_ne!(other.id.epoch, lease.id.epoch);
    }

    #[test]
    fn workspace_release_and_quarantine_validate_every_identity_and_extent_byte() {
        let ram = [interval(0x8000_0000, 3 * FRAME_BYTES)];
        let mut ledger = FrameLedger::build(&ram, &[]).unwrap();
        let lease = ledger.claim_workspace_extent(3, workspace(1, 2)).unwrap();
        let before = ledger;
        let bad_ids = [
            WorkspaceFrameLeaseId {
                workspace: workspace(2, 2),
                ..lease.id
            },
            WorkspaceFrameLeaseId {
                workspace: workspace(1, 3),
                ..lease.id
            },
            WorkspaceFrameLeaseId {
                epoch: lease.id.epoch + 1,
                ..lease.id
            },
        ];
        let bad_ranges = [
            interval(lease.extent.start, 2 * FRAME_BYTES),
            interval(lease.extent.start + FRAME_BYTES, 2 * FRAME_BYTES),
            interval(lease.extent.start + 4096, 2 * FRAME_BYTES),
            interval(lease.extent.start, 4 * FRAME_BYTES),
            Interval::EMPTY,
        ];
        for (id, extent) in bad_ids
            .into_iter()
            .map(|id| (id, lease.extent))
            .chain(bad_ranges.into_iter().map(|extent| (lease.id, extent)))
        {
            let returned = ledger
                .release_workspace_extent(WorkspaceFrameLease { id, extent })
                .unwrap_err();
            assert_eq!(returned.id, id);
            assert_eq!(returned.extent, extent);
            let returned = ledger.quarantine_workspace_extent(returned).unwrap_err();
            assert_eq!(returned.id, id);
            assert_eq!(returned.extent, extent);
            assert_allocation_unchanged(&ledger, &before);
        }
        ledger.release_workspace_extent(lease).unwrap();
    }

    #[test]
    fn workspace_late_frame_failure_retains_original_lease_and_all_earlier_frames() {
        let ram = [interval(0x8000_0000, 3 * FRAME_BYTES)];
        let mut ledger = FrameLedger::build(&ram, &[]).unwrap();
        let mut lease = ledger.claim_workspace_extent(3, workspace(1, 1)).unwrap();
        let original = ledger.frames[2];
        for corrupt_owner in [false, true] {
            if corrupt_owner {
                ledger.frames[2].owner = FrameOwner::LegacyRuntime;
            } else {
                ledger.frames[2].reservation_reasons = RES_FIRMWARE_DTB;
            }
            let before = ledger;
            lease = ledger.release_workspace_extent(lease).unwrap_err();
            lease = ledger.quarantine_workspace_extent(lease).unwrap_err();
            assert_allocation_unchanged(&ledger, &before);
            ledger.frames[2] = original;
        }
        ledger.release_workspace_extent(lease).unwrap();
        assert_eq!(ledger.stats().free, 3);
    }

    #[test]
    fn workspace_lease_epoch_prevents_release_after_same_address_reuse() {
        let ram = [interval(0x8000_0000, FRAME_BYTES)];
        let mut ledger = FrameLedger::build(&ram, &[]).unwrap();
        let first = ledger.claim_workspace_extent(1, workspace(1, 1)).unwrap();
        // Only this module's adversarial test can copy the private identity into a stale token.
        let stale = WorkspaceFrameLease {
            id: first.id,
            extent: first.extent,
        };
        ledger.release_workspace_extent(first).unwrap();
        let current = ledger.claim_workspace_extent(1, workspace(1, 1)).unwrap();
        assert_eq!(current.extent, stale.extent);
        assert_ne!(current.id.epoch, stale.id.epoch);
        let before = ledger;
        let stale = ledger.release_workspace_extent(stale).unwrap_err();
        assert!(ledger.quarantine_workspace_extent(stale).is_err());
        assert_allocation_unchanged(&ledger, &before);
        ledger.release_workspace_extent(current).unwrap();
    }

    #[test]
    fn quarantined_workspace_frames_never_refund_capacity() {
        let ram = [interval(0x8000_0000, FRAME_BYTES)];
        let mut ledger = FrameLedger::build(&ram, &[]).unwrap();
        let lease = ledger.claim_workspace_extent(1, workspace(1, 1)).unwrap();
        let stale = WorkspaceFrameLease {
            id: lease.id,
            extent: lease.extent,
        };
        ledger.quarantine_workspace_extent(lease).unwrap();
        assert_eq!(ledger.workspace_frame_counts(workspace(1, 1)), (0, 1));
        assert_eq!(ledger.stats().quarantined_frames, 1);
        let before = ledger;
        assert!(!ledger.owns_workspace_extent(&stale));
        assert!(!ledger.free(stale.extent.start));
        assert!(!ledger.mark_runtime(stale.extent, false));
        let stale = ledger.release_workspace_extent(stale).unwrap_err();
        assert!(ledger.quarantine_workspace_extent(stale).is_err());
        assert!(ledger.claim_workspace_extent(1, workspace(1, 2)).is_none());
        assert!(ledger
            .claim_boot_extent(1, BootFrameLeasePurpose::Source, 1, 0)
            .is_none());
        assert!(ledger.allocate_at_or_above(0).is_none());
        assert_allocation_unchanged(&ledger, &before);
        assert_eq!(ledger.stats().allocated, 1);
        assert_eq!(ledger.stats().free, 0);
    }

    #[test]
    fn stats_partition_every_owner_class_and_quarantine_kind() {
        let ram = [interval(0x8000_0000, 10 * FRAME_BYTES)];
        let reservations = [Reservation {
            range: interval(0x8000_1000, 4096),
            reason: RES_FIRMWARE_DTB,
        }];
        let mut ledger = FrameLedger::build(&ram, &reservations).unwrap();
        let queue = ledger
            .claim_boot_extent(1, BootFrameLeasePurpose::Queue, 1, 0)
            .unwrap();
        let source = ledger
            .claim_boot_extent(1, BootFrameLeasePurpose::Source, 1, 0)
            .unwrap();
        let stack = ledger
            .claim_boot_extent(1, BootFrameLeasePurpose::KernelStack, 1, 0)
            .unwrap();
        let tables = ledger
            .claim_boot_extent(1, BootFrameLeasePurpose::KernelVsPageTables, 1, 0)
            .unwrap();
        let resident = ledger
            .claim_boot_extent(1, BootFrameLeasePurpose::KernelResident, 1, 0)
            .unwrap();
        let gstage = ledger
            .claim_boot_extent(1, BootFrameLeasePurpose::KernelGStageTables, 1, 0)
            .unwrap();
        let workspace = workspace(7, 1);
        let live_workspace = ledger.claim_workspace_extent(1, workspace).unwrap();
        let quarantined_workspace = ledger.claim_workspace_extent(1, workspace).unwrap();
        let legacy = ledger.allocate_at_or_above(0).unwrap();
        assert!(ledger.quarantine_boot_extent(&source));
        ledger
            .quarantine_workspace_extent(quarantined_workspace)
            .unwrap();

        let stats = ledger.stats();
        assert_eq!(stats.reserved, 1);
        assert_eq!(stats.legacy_runtime_frames, 1);
        assert_eq!(stats.live_boot_frames, 5);
        assert_eq!(stats.live_workspace_frames, 1);
        assert_eq!(stats.quarantined_frames, 2);
        assert_eq!(stats.allocated, 9);
        assert_eq!(
            stats.allocated,
            stats.legacy_runtime_frames
                + stats.live_boot_frames
                + stats.live_workspace_frames
                + stats.quarantined_frames
        );
        assert_eq!(ledger.workspace_frame_counts(workspace), (1, 1));

        assert!(ledger.free(legacy));
        assert!(ledger.release_boot_extent(&queue));
        assert!(ledger.release_boot_extent(&stack));
        assert!(ledger.release_boot_extent(&tables));
        assert!(ledger.release_boot_extent(&resident));
        assert!(ledger.release_boot_extent(&gstage));
        ledger.release_workspace_extent(live_workspace).unwrap();
        assert_eq!(ledger.stats().allocated, 2);
        assert_eq!(ledger.stats().quarantined_frames, 2);
        assert_eq!(ledger.stats().free, 7);
    }

    #[test]
    fn workspace_epoch_exhaustion_does_not_wrap_or_block_existing_lease_release() {
        let ram = [interval(0x8000_0000, FRAME_BYTES)];
        let mut ledger = FrameLedger::build(&ram, &[]).unwrap();
        ledger.last_workspace_lease_epoch = u64::MAX - 1;
        let lease = ledger.claim_workspace_extent(1, workspace(1, 1)).unwrap();
        assert_eq!(lease.id.epoch, u64::MAX);
        ledger.release_workspace_extent(lease).unwrap();
        let before = ledger;
        assert!(ledger.claim_workspace_extent(1, workspace(2, 1)).is_none());
        assert_allocation_unchanged(&ledger, &before);
        assert_eq!(ledger.stats().free, 1);
        assert!(ledger
            .claim_boot_extent(1, BootFrameLeasePurpose::Source, 1, 0)
            .is_some());
    }

    #[test]
    fn workspace_identity_fits_existing_frame_record_budget() {
        // The 512-record ledger is built on the HS stack. Preserve its per-record footprint;
        // the only ledger growth is one u64 epoch, not a counter or operation journal per frame.
        assert!(
            core::mem::size_of::<WorkspaceFrameLeaseId>()
                <= core::mem::size_of::<BootFrameLeaseId>()
        );
        assert!(core::mem::size_of::<FrameRecord>() <= 56);
        assert!(core::mem::size_of::<FrameLedger>() <= MAX_LEDGER_FRAMES * 56 + 40);
    }

    #[test]
    fn workspace_memory_partial_claim_failure_preserves_old_commitment() {
        use crate::workspace_memory::*;
        let mut ledger = FrameLedger::build(
            &[Interval::from_start_bytes(0x8000_0000, 8 * FRAME_BYTES).unwrap()],
            &[],
        )
        .unwrap();
        let mut storage = core::mem::MaybeUninit::<WorkspaceMemoryJournal<8, 4>>::uninit();
        let journal = WorkspaceMemoryJournal::init_in_place(&mut storage);
        let ws = workspace(0, 1);
        journal
            .bind(
                &mut ledger,
                WorkspaceMemoryBinding {
                    machine_policy_epoch: 1,
                    boot_service_set_policy_digest: [1; 32],
                    boot_generation: 1,
                    logical_workspace_id: 7,
                    logical_workspace_generation: 1,
                    physical_workspace: ws,
                    limits: shared::resource_policy::MemoryPageLimits {
                        virtual_pages: 2048,
                        preserve_pages: 2048,
                        resident_pages: 2048,
                    },
                    reserves: shared::boot_policy::MachineMemoryReserves {
                        machine_pages: 0,
                        workspace_pages: 0,
                        pager_pages: 0,
                        reclaim_pages: 0,
                    },
                },
                WorkspaceMemoryUsage::default(),
            )
            .unwrap();
        let reserve = MemoryOperationRequest {
            operation_id: 1,
            machine_policy_epoch: 1,
            boot_generation: 1,
            logical_workspace_id: 7,
            logical_workspace_generation: 1,
            workspace: ws,
            object: MemoryObjectIdentity {
                slot: 0,
                generation: 1,
            },
            mapping: MappingIdentity { id: 1, epoch: 1 },
            range: PageRange {
                base_page: 0,
                page_count: 2048,
            },
            method: MemoryMethod::VirtualReserve {
                guard_low_pages: 0,
                guard_high_pages: 0,
            },
        };
        journal.prepare(&mut ledger, reserve).unwrap();
        journal.commit(&ledger, reserve).unwrap();
        let old = MemoryOperationRequest {
            operation_id: 2,
            range: PageRange {
                base_page: 1,
                page_count: 1,
            },
            method: MemoryMethod::PreserveCommit,
            ..reserve
        };
        journal.prepare(&mut ledger, old).unwrap();
        let committed = journal.commit(&ledger, old).unwrap();
        ledger.last_workspace_lease_epoch = u64::MAX - 1;
        let cross = MemoryOperationRequest {
            operation_id: 3,
            range: PageRange {
                base_page: 511,
                page_count: 1026,
            },
            ..old
        };
        let before = ledger.stats();
        assert_eq!(
            journal.prepare(&mut ledger, cross),
            Err(WorkspaceMemoryError::Capacity)
        );
        assert_eq!(ledger.stats().free, before.free);
        assert_eq!(ledger.stats().live_workspace_frames, 1);
        assert_eq!(journal.usage().preserve_pages, 1);
        assert_eq!(journal.observe(old), Ok(committed));
        assert_eq!(journal.observe(cross), Err(WorkspaceMemoryError::NotFound));
        // The successful but rolled-back claim still consumed its lease epoch; no ABA reuse.
        assert_eq!(ledger.last_workspace_lease_epoch, u64::MAX);
        assert_eq!(journal.commit(&ledger, old), Ok(committed));
    }

}
