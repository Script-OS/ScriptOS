//! D121 physical-memory consumer and transitional 2MiB extent allocator.
//!
//! Every enabled DTB RAM range is projected into one bounded sparse physical-extent ledger. Static POC
//! regions are explicit reservation requests, not RAM boundaries. The old contiguous region
//! allocator remains an adapter over a subset of this ledger until C7.

use core::cell::UnsafeCell;
use shared::device_gateway::WorkspaceResourceIdentity;

use crate::alloc::{REGION_ALLOC_BASE, REGION_ALLOC_END};
use crate::console::{putdec, puthex, putstr};
use crate::context::{
    B_CLONE_SIZE, B_CLONE_START, B_GUEST_SIZE, B_GUEST_START, KERNEL_GUEST_SIZE,
    KERNEL_GUEST_START, SERVICE_IMAGE_GPA_START, SHARED_CACHE_START,
};
use crate::frame_ledger::{
    BootFrameLease, BootFrameLeasePurpose, FrameLedger, Interval, LedgerError, Reservation,
    WorkspaceFrameLease, MAX_RAM_INTERVALS, MAX_RESERVATIONS, RES_FIRMWARE_DTB,
    RES_LEGACY_BOOT_DOMAIN, RES_LEGACY_HIGH_GUARD, RES_LEGACY_IMAGE,
};
use crate::platform::{PlatformInventory, RangeKind};

pub use crate::frame_ledger::FRAME_BYTES as FRAME;

const LEGACY_RESERVATIONS: [Reservation; 6] = [
    Reservation {
        range: Interval {
            start: 0x8000_0000,
            end: REGION_ALLOC_BASE,
        },
        reason: RES_LEGACY_BOOT_DOMAIN,
    },
    Reservation {
        range: Interval {
            start: KERNEL_GUEST_START,
            end: KERNEL_GUEST_START + KERNEL_GUEST_SIZE,
        },
        reason: RES_LEGACY_IMAGE,
    },
    Reservation {
        range: Interval {
            start: B_GUEST_START,
            end: B_GUEST_START + B_GUEST_SIZE,
        },
        reason: RES_LEGACY_IMAGE,
    },
    Reservation {
        range: Interval {
            start: SHARED_CACHE_START,
            end: B_CLONE_START + B_CLONE_SIZE,
        },
        reason: RES_LEGACY_IMAGE,
    },
    Reservation {
        range: Interval {
            start: SERVICE_IMAGE_GPA_START,
            end: REGION_ALLOC_END,
        },
        reason: RES_LEGACY_IMAGE,
    },
    Reservation {
        range: Interval {
            start: REGION_ALLOC_END,
            end: 0x9000_0000,
        },
        reason: RES_LEGACY_HIGH_GUARD,
    },
];

struct Pool(UnsafeCell<FrameLedger>);

// SAFETY: the decision/init hart is the sole allocator writer in the current runtime. Secondary
// harts consume only their preallocated per-hart state.
unsafe impl Sync for Pool {}

static POOL: Pool = Pool(UnsafeCell::new(FrameLedger::empty()));

/// Install real host-owned memory for serialized physical-owner tests.
///
/// # Safety
/// The caller must exclude all other ledger users, retain every supplied byte until all owners
/// are closed, and never use an old lease after replacing the test ledger.
#[cfg(test)]
pub(crate) unsafe fn install_test_ledger(ram: &[Interval]) {
    *POOL.0.get() = if ram.is_empty() {
        FrameLedger::empty()
    } else {
        FrameLedger::build(ram, &[]).expect("valid test RAM")
    };
}

// The validated ledger and RAM/reservation arrays are temporary initialization storage. Keep
// their frame out of the caller so it cannot overlap platform discovery or later boot admission.
#[inline(never)]
pub fn init(inventory: &PlatformInventory) -> Result<(), LedgerError> {
    let mut ram = [Interval::EMPTY; MAX_RAM_INTERVALS];
    let mut ram_count = 0usize;
    let mut reservations = [Reservation::EMPTY; MAX_RESERVATIONS];
    let mut reservation_count = 0usize;

    for range in inventory.ranges() {
        if !range.enabled {
            continue;
        }
        let start = usize::try_from(range.base).map_err(|_| LedgerError::AddressOverflow)?;
        let bytes = usize::try_from(range.bytes).map_err(|_| LedgerError::AddressOverflow)?;
        let interval =
            Interval::from_start_bytes(start, bytes).ok_or(LedgerError::AddressOverflow)?;
        match range.kind {
            RangeKind::Ram => {
                if ram_count >= ram.len() {
                    return Err(LedgerError::CapacityExceeded {
                        class: crate::frame_ledger::LedgerCapacity::RamInterval,
                        required: ram_count + 1,
                        ceiling: ram.len(),
                    });
                }
                ram[ram_count] = interval;
                ram_count += 1;
            }
            RangeKind::ReservedRam | RangeKind::FirmwareReservation => {
                if reservation_count >= reservations.len() {
                    return Err(LedgerError::CapacityExceeded {
                        class: crate::frame_ledger::LedgerCapacity::Reservation,
                        required: reservation_count + 1,
                        ceiling: reservations.len(),
                    });
                }
                reservations[reservation_count] = Reservation {
                    range: interval,
                    reason: RES_FIRMWARE_DTB,
                };
                reservation_count += 1;
            }
            RangeKind::Empty | RangeKind::Mmio => {}
        }
    }
    for reservation in LEGACY_RESERVATIONS {
        if reservation_count >= reservations.len() {
            return Err(LedgerError::CapacityExceeded {
                class: crate::frame_ledger::LedgerCapacity::Reservation,
                required: reservation_count + 1,
                ceiling: reservations.len(),
            });
        }
        reservations[reservation_count] = reservation;
        reservation_count += 1;
    }

    let ledger = FrameLedger::build(&ram[..ram_count], &reservations[..reservation_count])?;
    let stats = ledger.stats();
    // SAFETY: local construction and validation completed before this one-shot publication.
    unsafe {
        *POOL.0.get() = ledger;
    }

    putstr("[hivebase] D121 physical extent ledger: ");
    putdec(stats.source_ram_ranges);
    putstr(" RAM range(s), ");
    putdec((stats.raw_ram_bytes >> 20) as usize);
    putstr(" MiB raw, ");
    putdec(stats.frames);
    putstr(" managed extent(s), ");
    putdec(stats.reserved);
    putstr(" reserved, ");
    putdec(stats.free);
    putstr(" free, ");
    putdec(stats.alignment_tail_bytes as usize);
    putstr(" alignment-tail byte(s)\n");

    // Frozen pre-C7 evidence: allocated is zero during initialization, so reserved/free retain
    // their historical meaning while the underlying ledger now covers every RAM range.
    putstr("[hivebase] PT-2 frames: ");
    putdec(stats.frames);
    putstr(" total, ");
    putdec(stats.reserved);
    putstr(" reserved, ");
    putdec(stats.free);
    putstr(" free (2 MiB)\n");
    Ok(())
}

pub fn stats() -> (usize, usize, usize) {
    let stats = unsafe { &*POOL.0.get() }.stats();
    (stats.frames, stats.reserved + stats.allocated, stats.free)
}

/// Borrow the sole physical ledger for one serialized formal-owner transaction. The closure
/// cannot retain this borrow; it must not reenter another frame allocator wrapper.
#[cfg(target_arch = "riscv64")]
pub(crate) fn with_workspace_ledger<R>(operation: impl FnOnce(&mut FrameLedger) -> R) -> R {
    assert_eq!(crate::context::this_hart(), crate::mp::init_hart_id());
    // SAFETY: the formal composite owner and all physical allocation are decision-hart serialized.
    operation(unsafe { &mut *POOL.0.get() })
}

pub fn alloc_frame() -> Option<usize> {
    alloc_frame_at_or_above(0)
}

pub fn alloc_frame_at_or_above(minimum: usize) -> Option<usize> {
    // SAFETY: current runtime routes allocation decisions to the init hart.
    unsafe { &mut *POOL.0.get() }.allocate_at_or_above(minimum)
}

pub fn free_frame(hpa: usize) -> bool {
    // SAFETY: current runtime routes allocation decisions to the init hart.
    unsafe { &mut *POOL.0.get() }.free(hpa)
}

/// Claim one exact physically contiguous run for the boot-reservation authority. The returned
/// interval is an internal backing fact, never a VU handle or caller-selected address.
pub(crate) fn claim_boot_extent(
    frame_count: usize,
    purpose: BootFrameLeasePurpose,
    epoch: u64,
    ordinal: u16,
) -> Option<BootFrameLease> {
    // SAFETY: boot reservation and legacy allocation decisions are serialized on the init hart.
    unsafe { &mut *POOL.0.get() }.claim_boot_extent(frame_count, purpose, epoch, ordinal)
}

/// Release an exact boot backing after its typed owner has proved safe closure and scrubbed it.
pub(crate) fn release_boot_extent(lease: &BootFrameLease) -> bool {
    // SAFETY: boot reservation and legacy allocation decisions are serialized on the init hart.
    unsafe { &mut *POOL.0.get() }.release_boot_extent(lease)
}

/// Preflight an exact boot backing without mutation. The decision-hart caller may use this to
/// freeze an infallible local release after an external source-closure acknowledgement.
pub(crate) fn owns_boot_extent(lease: &BootFrameLease) -> bool {
    // SAFETY: boot reservation and legacy allocation decisions are serialized on the init hart.
    unsafe { &*POOL.0.get() }.owns_boot_extent(lease)
}

/// Permanently retain an exact backing when reset/DMA closure is uncertain. Quarantine is an
/// accounting transition, not a release receipt.
pub(crate) fn quarantine_boot_extent(lease: &BootFrameLease) -> bool {
    // SAFETY: boot reservation and legacy allocation decisions are serialized on the init hart.
    unsafe { &mut *POOL.0.get() }.quarantine_boot_extent(lease)
}

/// Claim exact backing for the resource workspace selected by the enclosing machine authority.
pub(crate) fn claim_workspace_extent(
    frame_count: usize,
    workspace: WorkspaceResourceIdentity,
) -> Option<WorkspaceFrameLease> {
    // SAFETY: the decision hart serializes boot and workspace physical allocation.
    unsafe { &mut *POOL.0.get() }.claim_workspace_extent(frame_count, workspace)
}

pub(crate) fn owns_workspace_extent(lease: &WorkspaceFrameLease) -> bool {
    // SAFETY: the decision hart is the sole ledger writer.
    unsafe { &*POOL.0.get() }.owns_workspace_extent(lease)
}

/// The owner must close every mapping/reference and scrub before returning the exact lease.
pub(crate) fn release_workspace_extent(
    lease: WorkspaceFrameLease,
) -> Result<(), WorkspaceFrameLease> {
    // SAFETY: release and the preceding closure are serialized on the decision hart.
    unsafe { &mut *POOL.0.get() }.release_workspace_extent(lease)
}

pub(crate) fn quarantine_workspace_extent(
    lease: WorkspaceFrameLease,
) -> Result<(), WorkspaceFrameLease> {
    // SAFETY: the decision hart serializes this permanent capacity retention.
    unsafe { &mut *POOL.0.get() }.quarantine_workspace_extent(lease)
}

pub fn prove_roundtrip_at_or_above(minimum: usize) -> Option<usize> {
    let before = stats();
    let hpa = alloc_frame_at_or_above(minimum)?;
    if !free_frame(hpa) || stats() != before {
        putstr("[hivebase] D121 physical extent ledger roundtrip FAILED at ");
        puthex(hpa);
        putstr("\n");
        crate::console::halt();
    }
    Some(hpa)
}

pub fn mark_used(start: usize, size: usize) {
    let Some(range) = Interval::from_start_bytes(start, size) else {
        ledger_corrupt();
    };
    if !unsafe { &mut *POOL.0.get() }.mark_runtime(range, true) {
        ledger_corrupt();
    }
}

pub fn mark_free(start: usize, size: usize) {
    if size == 0 {
        return;
    }
    let Some(range) = Interval::from_start_bytes(start, size) else {
        ledger_corrupt();
    };
    if !unsafe { &mut *POOL.0.get() }.mark_runtime(range, false) {
        ledger_corrupt();
    }
}

fn ledger_corrupt() -> ! {
    putstr("[hivebase] D121 physical extent ledger runtime reconciliation FAILED\n");
    crate::console::halt()
}
