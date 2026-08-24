//! D121 RAM inventory evidence plus the explicitly transitional contiguous-runtime check.
//!
//! This module publishes no second RAM database. `platform::PlatformInventory` remains the sole
//! fact set, and `frames` consumes every enabled RAM range directly. The coverage check below
//! exists only to prove that the frozen pre-C7 fixed-address runtime still fits enabled RAM.

use crate::console::{putdec, puthex, putstr};
use crate::platform::{PlatformInventory, RangeKind};

pub fn adopt(inventory: &PlatformInventory) -> Result<(), ()> {
    let range = inventory.first_enabled_ram().ok_or(())?;
    let base = usize::try_from(range.base).map_err(|_| ())?;
    let size = usize::try_from(range.bytes).map_err(|_| ())?;
    base.checked_add(size).ok_or(())?;

    // Keep the frozen pre-C7 QEMU evidence anchor truthful while its harness remains the only
    // end-to-end regression path.  The source is the D121 inventory; this is not a fallback or a
    // second discovery path.
    putstr("[hivebase] PT-1 ram: ");
    puthex(base);
    putstr("..");
    puthex(base + size);
    putstr(" (");
    putdec(size >> 20);
    putstr(" MiB) via D121 inventory\n");

    putstr("[hivebase] D121 RAM inventory: ");
    let mut enabled_ranges = 0usize;
    let mut enabled_bytes = 0u64;
    for range in inventory.ranges() {
        if range.kind == RangeKind::Ram && range.enabled {
            let range_base = usize::try_from(range.base).map_err(|_| ())?;
            let range_bytes = usize::try_from(range.bytes).map_err(|_| ())?;
            range_base.checked_add(range_bytes).ok_or(())?;
            enabled_ranges += 1;
            enabled_bytes = enabled_bytes.checked_add(range.bytes).ok_or(())?;
        }
    }
    putdec(enabled_ranges);
    putstr(" enabled range(s), ");
    putdec((enabled_bytes >> 20) as usize);
    putstr(" MiB total; legacy allocator adapter uses ");
    puthex(base);
    putstr("..");
    puthex(base + size);
    putstr("\n");

    let covered = inventory.ranges().iter().any(|range| {
        if range.kind != RangeKind::Ram || !range.enabled {
            return false;
        }
        let Ok(range_base) = usize::try_from(range.base) else {
            return false;
        };
        let Ok(range_bytes) = usize::try_from(range.bytes) else {
            return false;
        };
        range_base <= crate::alloc::REGION_ALLOC_BASE
            && range_base
                .checked_add(range_bytes)
                .is_some_and(|end| end >= crate::alloc::REGION_ALLOC_END)
    });
    putstr("[hivebase] PT-1 legacy region: ");
    puthex(crate::alloc::REGION_ALLOC_BASE);
    putstr("..");
    puthex(crate::alloc::REGION_ALLOC_END);
    putstr(if covered {
        " covered by inventory RAM\n"
    } else {
        " NOT covered\n"
    });
    covered.then_some(()).ok_or(())
}
