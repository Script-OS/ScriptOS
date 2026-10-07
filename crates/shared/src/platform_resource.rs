//! Authority-free canonical facts for a platform resource identity digest.
//!
//! HiveBase remains the authority that discovers and validates inventory facts.  This module only
//! owns the byte ordering of the digest so that another trusted producer cannot accidentally
//! implement a subtly different selector.

use blake3::Hasher;

pub const PLATFORM_RESOURCE_DIGEST_DOMAIN: &[u8] = b"SOS.platform-device-resource.v1\0";
pub const PLATFORM_RESOURCE_DIGEST_VERSION: u16 = 1;
pub const PLATFORM_INTERRUPT_CELL_LIMIT: usize = 32;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatformResourceDigestKind {
    Uart = 1,
    VirtioMmioTransport = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlatformInterruptDigestInput {
    parent_compatible_hash: u64,
    parent_resource_base: u64,
    parent_resource_bytes: u64,
    extended: bool,
    cell_count: u8,
    cells: [u32; PLATFORM_INTERRUPT_CELL_LIMIT],
}

impl PlatformInterruptDigestInput {
    pub const fn new(
        parent_compatible_hash: u64,
        parent_resource_base: u64,
        parent_resource_bytes: u64,
        extended: bool,
        cell_count: u8,
        cells: [u32; PLATFORM_INTERRUPT_CELL_LIMIT],
    ) -> Option<Self> {
        if cell_count as usize > PLATFORM_INTERRUPT_CELL_LIMIT {
            None
        } else {
            Some(Self {
                parent_compatible_hash,
                parent_resource_base,
                parent_resource_bytes,
                extended,
                cell_count,
                cells,
            })
        }
    }

    pub const fn parent_compatible_hash(self) -> u64 {
        self.parent_compatible_hash
    }

    pub const fn parent_resource_base(self) -> u64 {
        self.parent_resource_base
    }

    pub const fn parent_resource_bytes(self) -> u64 {
        self.parent_resource_bytes
    }

    pub const fn extended(self) -> bool {
        self.extended
    }

    pub const fn cell_count(self) -> u8 {
        self.cell_count
    }

    /// Complete canonical cell storage, including the zero tail checked by `is_well_formed`.
    pub const fn cells(self) -> [u32; PLATFORM_INTERRUPT_CELL_LIMIT] {
        self.cells
    }

    /// Whether this input has one canonical, bounded interpretation.
    pub const fn is_well_formed(self) -> bool {
        if self.parent_compatible_hash == 0
            || self.parent_resource_bytes == 0
            || self
                .parent_resource_base
                .checked_add(self.parent_resource_bytes)
                .is_none()
            || self.cell_count == 0
            || self.cell_count as usize > PLATFORM_INTERRUPT_CELL_LIMIT
        {
            return false;
        }
        let mut cell = self.cell_count as usize;
        while cell < self.cells.len() {
            if self.cells[cell] != 0 {
                return false;
            }
            cell += 1;
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlatformResourceDigestInput {
    kind: PlatformResourceDigestKind,
    compatible_hash: u64,
    resource_base: u64,
    resource_bytes: u64,
    interrupt: Option<PlatformInterruptDigestInput>,
}

impl PlatformResourceDigestInput {
    pub const fn new(
        kind: PlatformResourceDigestKind,
        compatible_hash: u64,
        resource_base: u64,
        resource_bytes: u64,
        interrupt: Option<PlatformInterruptDigestInput>,
    ) -> Self {
        Self {
            kind,
            compatible_hash,
            resource_base,
            resource_bytes,
            interrupt,
        }
    }

    pub const fn kind(self) -> PlatformResourceDigestKind {
        self.kind
    }

    pub const fn compatible_hash(self) -> u64 {
        self.compatible_hash
    }

    pub const fn resource_base(self) -> u64 {
        self.resource_base
    }

    pub const fn resource_bytes(self) -> u64 {
        self.resource_bytes
    }

    pub const fn interrupt(self) -> Option<PlatformInterruptDigestInput> {
        self.interrupt
    }

    /// Whether this descriptor is bounded and has one canonical digest representation.
    pub const fn is_well_formed(self) -> bool {
        if self.compatible_hash == 0
            || self.resource_bytes == 0
            || self
                .resource_base
                .checked_add(self.resource_bytes)
                .is_none()
        {
            return false;
        }
        match self.interrupt {
            Some(interrupt) => interrupt.is_well_formed(),
            None => true,
        }
    }
}

/// Hash one already validated platform-resource fact set using the D121 byte order.
pub fn canonical_platform_resource_digest(input: PlatformResourceDigestInput) -> [u8; 32] {
    let mut hasher = Hasher::new();
    hasher.update(PLATFORM_RESOURCE_DIGEST_DOMAIN);
    hasher.update(&PLATFORM_RESOURCE_DIGEST_VERSION.to_le_bytes());
    hasher.update(&[input.kind as u8]);
    hasher.update(&input.compatible_hash.to_le_bytes());
    hasher.update(&input.resource_base.to_le_bytes());
    hasher.update(&input.resource_bytes.to_le_bytes());
    match input.interrupt {
        Some(interrupt) => {
            hasher.update(&[1]);
            hasher.update(&interrupt.parent_compatible_hash.to_le_bytes());
            hasher.update(&interrupt.parent_resource_base.to_le_bytes());
            hasher.update(&interrupt.parent_resource_bytes.to_le_bytes());
            hasher.update(&[u8::from(interrupt.extended), interrupt.cell_count]);
            for cell in &interrupt.cells[..interrupt.cell_count as usize] {
                hasher.update(&cell.to_le_bytes());
            }
        }
        None => {
            hasher.update(&[0]);
        }
    }
    *hasher.finalize().as_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_is_deterministic_and_field_ordered() {
        let interrupt = PlatformInterruptDigestInput::new(
            0x0102_0304_0506_0708,
            0x1000,
            0x2000,
            false,
            2,
            [
                0x11, 0x22, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 0, 0, 0, 0, 0,
            ],
        )
        .unwrap();
        let input = PlatformResourceDigestInput::new(
            PlatformResourceDigestKind::VirtioMmioTransport,
            0x8877_6655_4433_2211,
            0x4000_1000,
            0x200,
            Some(interrupt),
        );
        let first = canonical_platform_resource_digest(input);
        assert_eq!(
            first,
            [
                0x65, 0x41, 0x36, 0xb8, 0x81, 0x1b, 0x1b, 0xa2, 0x8c, 0x6a, 0xc6, 0x37, 0xbb, 0x38,
                0x11, 0x35, 0x6b, 0x66, 0x89, 0x59, 0x87, 0x2d, 0x09, 0xec, 0x92, 0x05, 0x4f, 0xa6,
                0x39, 0x69, 0x83, 0x12,
            ]
        );
        assert_eq!(first, canonical_platform_resource_digest(input));
        assert_ne!(
            first,
            canonical_platform_resource_digest(PlatformResourceDigestInput::new(
                PlatformResourceDigestKind::Uart,
                0x8877_6655_4433_2211,
                0x4000_1000,
                0x200,
                Some(interrupt),
            ))
        );
    }

    #[test]
    fn interrupt_cell_count_is_bounded() {
        assert!(PlatformInterruptDigestInput::new(
            1,
            2,
            3,
            false,
            (PLATFORM_INTERRUPT_CELL_LIMIT + 1) as u8,
            [0; PLATFORM_INTERRUPT_CELL_LIMIT],
        )
        .is_none());
    }

    #[test]
    fn malformed_ranges_and_hidden_interrupt_cells_are_rejected() {
        assert!(!PlatformResourceDigestInput::new(
            PlatformResourceDigestKind::VirtioMmioTransport,
            1,
            u64::MAX,
            2,
            None,
        )
        .is_well_formed());

        let mut cells = [0; PLATFORM_INTERRUPT_CELL_LIMIT];
        cells[0] = 7;
        cells[1] = 9;
        let interrupt =
            PlatformInterruptDigestInput::new(1, 0x1000, 0x1000, false, 1, cells).unwrap();
        assert!(!interrupt.is_well_formed());
    }
}
