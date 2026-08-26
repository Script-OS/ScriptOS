//! Pure bounded 2MiB host-physical extent ledger used by the D121 runtime adapter.
//!
//! The ledger owns allocation state. `PlatformInventory` remains the hardware-fact authority;
//! this type is its resource-accounting consumer and never reparses or invents RAM.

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
    FormalResidentArena = 8,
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
}

#[derive(Clone, Copy)]
pub struct FrameLedger {
    frames: [FrameRecord; MAX_LEDGER_FRAMES],
    frame_count: usize,
    source_ram_ranges: usize,
    raw_ram_bytes: u64,
    alignment_tail_bytes: u64,
}

impl FrameLedger {
    pub const fn empty() -> Self {
        Self {
            frames: [FrameRecord::EMPTY; MAX_LEDGER_FRAMES],
            frame_count: 0,
            source_ram_ranges: 0,
            raw_ram_bytes: 0,
            alignment_tail_bytes: 0,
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
        for frame in &self.frames[..self.frame_count] {
            reserved += if frame.reservation_reasons != 0 { 1 } else { 0 };
            // `allocated` is the complete non-Free owner count, including typed boot
            // reservations and quarantined boot frames.  `reserved` is a separate physical
            // reservation mask (firmware/legacy protected ranges), and never overlaps an owner.
            allocated += if frame.is_allocated() { 1 } else { 0 };
        }
        LedgerStats {
            source_ram_ranges: self.source_ram_ranges,
            raw_ram_bytes: self.raw_ram_bytes,
            alignment_tail_bytes: self.alignment_tail_bytes,
            frames: self.frame_count,
            reserved,
            allocated,
            free: self.frame_count - reserved - allocated,
        }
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
                    for claimed in &mut self.frames[run_start..index + 1] {
                        claimed.owner = FrameOwner::Boot {
                            lease: id,
                            extent: range,
                        };
                    }
                    return Some(BootFrameLease { id, extent: range });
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
}
