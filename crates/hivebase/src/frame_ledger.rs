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

#[derive(Clone, Copy)]
struct FrameRecord {
    base: usize,
    reservation_reasons: u8,
    allocated: bool,
}

impl FrameRecord {
    const EMPTY: Self = Self {
        base: 0,
        reservation_reasons: 0,
        allocated: false,
    };

    const fn is_free(self) -> bool {
        self.reservation_reasons == 0 && !self.allocated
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
                    allocated: false,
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
            allocated += if frame.allocated { 1 } else { 0 };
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
        frame.allocated = true;
        Some(frame.base)
    }

    pub fn free(&mut self, hpa: usize) -> bool {
        let Some(frame) = self.frames[..self.frame_count]
            .iter_mut()
            .find(|frame| frame.base == hpa)
        else {
            return false;
        };
        if frame.reservation_reasons != 0 || !frame.allocated {
            return false;
        }
        frame.allocated = false;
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
                if frame.reservation_reasons != 0 || frame.allocated == allocated {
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
                frame.allocated = allocated;
            }
        }
        true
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
}
