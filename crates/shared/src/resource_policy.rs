//! Persistent ordinary resource ceilings, not reservations or actual usage.

/// Independent ceilings in 4KiB pages. Zero denies that resource; no value means unlimited.
/// This is a policy projection, never a commitment receipt or an actual-usage ledger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryPageLimits {
    pub virtual_pages: u64,
    pub preserve_pages: u64,
    pub resident_pages: u64,
}

impl MemoryPageLimits {
    /// Every ceiling must have a representable byte count at the resource boundary.
    pub const fn is_well_formed(self) -> bool {
        self.virtual_pages <= u64::MAX / 4096
            && self.preserve_pages <= u64::MAX / 4096
            && self.resident_pages <= u64::MAX / 4096
    }

    /// Child ceilings may overlap; their sum is not reserved by this check.
    pub const fn fits_within(self, parent: Self) -> bool {
        self.is_well_formed()
            && parent.is_well_formed()
            && self.virtual_pages <= parent.virtual_pages
            && self.preserve_pages <= parent.preserve_pages
            && self.resident_pages <= parent.resident_pages
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResourceLimits {
    /// Shared fixed CPU/I/O window duration, not an epoch or absolute deadline.
    pub period_ns: u64,
    /// Aggregate chargeable Running time per window, including parallel CPUs.
    pub cpu_time_ns: u64,
    /// Device data-plane bytes actually submitted per window.
    pub io_bytes: u64,
    /// Simultaneously reserved 4KiB virtual pages, including uncommitted ranges.
    pub virtual_pages: u64,
    /// Simultaneous commitments; independent of physical residency.
    pub preserve_pages: u64,
    pub resident_pages: u64,
    /// Stock ceilings below include prepared/unreclaimed objects, not just live work.
    pub io_queue_entries: u64,
    pub processes: u64,
    pub threads: u64,
    pub handle_entries: u64,
    /// Across all provider receiving slots and all origins in this domain.
    pub inbound_invocations: u64,
}

impl ResourceLimits {
    /// Project the existing ordinary ceilings without adding a second policy source.
    pub const fn memory_page_limits(self) -> MemoryPageLimits {
        MemoryPageLimits {
            virtual_pages: self.virtual_pages,
            preserve_pages: self.preserve_pages,
            resident_pages: self.resident_pages,
        }
    }

    /// Zero stock/I/O ceilings are valid denials; runnable selections must also
    /// satisfy their known minimum demands at the assembly/activation boundary.
    pub const fn is_well_formed(self) -> bool {
        self.period_ns != 0 && self.cpu_time_ns != 0
    }

    /// Equal periods preserve burst semantics. Child ceilings may overlap: this
    /// does not reserve their sum or waive the runtime parent's shared ceiling.
    pub const fn fits_within(self, parent: Self) -> bool {
        self.is_well_formed()
            && parent.is_well_formed()
            && self.period_ns == parent.period_ns
            && self.cpu_time_ns <= parent.cpu_time_ns
            && self.io_bytes <= parent.io_bytes
            && self.virtual_pages <= parent.virtual_pages
            && self.preserve_pages <= parent.preserve_pages
            && self.resident_pages <= parent.resident_pages
            && self.io_queue_entries <= parent.io_queue_entries
            && self.processes <= parent.processes
            && self.threads <= parent.threads
            && self.handle_entries <= parent.handle_entries
            && self.inbound_invocations <= parent.inbound_invocations
    }
}
