#![no_std]

//! Authority-free virtual-layout placement mechanism.
//!
//! This crate checks Sv39 canonical ranges, alignment, permanent guards and
//! overlap, and derives bounded deterministic placement candidates. It does not
//! own an address space, mapping/object registry, entropy source or receipt,
//! commitment/charge state, page tables, policy, or a layout seal. A caller may
//! use a result only after its own authority has fixed the exact address-space
//! generation, allowed windows, constraints, and entropy quality.

/// ScriptOS VS user-page granule used by the current layout contract.
pub const PAGE_SIZE: u64 = 4096;

/// Region class requested by the authority that owns the layout registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionKind {
    Code,
    Deps,
    PrivateData,
    Heap,
    Stack,
    Shared,
    Device,
}

/// A placed page-aligned region and its permanent unmapped guards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacedRegion {
    kind: RegionKind,
    start: u64,
    size: u64,
    guard_low_size: u64,
    guard_high_size: u64,
}

impl PlacedRegion {
    pub const fn kind(&self) -> RegionKind {
        self.kind
    }

    pub const fn start(&self) -> u64 {
        self.start
    }

    pub const fn size(&self) -> u64 {
        self.size
    }

    pub const fn guard_low_size(&self) -> u64 {
        self.guard_low_size
    }

    pub const fn guard_high_size(&self) -> u64 {
        self.guard_high_size
    }

    pub const fn end(&self) -> u64 {
        self.start + self.size
    }

    pub const fn guard_start(&self) -> u64 {
        self.start - self.guard_low_size
    }

    pub const fn guard_end(&self) -> u64 {
        self.end() + self.guard_high_size
    }

    /// Whether either reserved region, including its guards, overlaps the other.
    pub const fn overlaps_with(&self, other: &Self) -> bool {
        self.guard_start() < other.guard_end() && other.guard_start() < self.guard_end()
    }
}

/// BLAKE3 keyed counter stream used only to choose placement candidates.
///
/// Cryptographic unpredictability depends entirely on the key supplied through
/// [`LayoutGenerator::from_entropy`]. Possessing this stream grants no mapping
/// or entropy authority.
pub struct LayoutRng {
    key: [u8; 32],
    counter: u64,
}

impl LayoutRng {
    const fn new(key: [u8; 32]) -> Self {
        Self { key, counter: 0 }
    }

    pub fn next_u64(&mut self) -> Option<u64> {
        let counter = self.counter;
        self.counter = self.counter.checked_add(1)?;
        let mut hasher = blake3::Hasher::new_keyed(&self.key);
        hasher.update(b"ScriptOS/VirtualLayoutRng/v1\0");
        hasher.update(&counter.to_le_bytes());
        let digest = hasher.finalize();
        Some(u64::from_le_bytes(
            digest.as_bytes()[..8]
                .try_into()
                .expect("BLAKE3 digest has at least eight bytes"),
        ))
    }

    /// Samples `[0, upper)` without modulo bias.
    ///
    /// This only advances the caller-owned placement stream; it grants no
    /// authority to choose which policy quantity is being sampled.
    pub fn sample_below(&mut self, upper: u64) -> Option<u64> {
        if upper == 0 {
            return None;
        }
        let zone = u64::MAX - (u64::MAX % upper);
        loop {
            let sample = self.next_u64()?;
            if sample < zone {
                return Some(sample % upper);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutError {
    CapacityExhausted,
    MalformedRange,
    Overlap,
    RegionNotFound,
    PlacementExhausted,
    EntropyStreamExhausted,
}

/// Bounded placement registry for one caller-owned address-space generation.
///
/// The type carries no `AddressSpaceId` or generation because those are facts
/// of the owning authority. A registry must never be shared across such domains.
pub struct VirtualLayoutRegistry<const N: usize> {
    regions: [Option<PlacedRegion>; N],
    count: usize,
}

impl<const N: usize> VirtualLayoutRegistry<N> {
    pub const fn new() -> Self {
        Self {
            regions: [None; N],
            count: 0,
        }
    }

    pub fn regions(&self) -> impl Iterator<Item = PlacedRegion> + '_ {
        self.regions.iter().flatten().copied()
    }

    pub const fn len(&self) -> usize {
        self.count
    }

    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Registers an already-authoritative exact reservation.
    ///
    /// This is the import path for a caller such as SYSTEM MM after it has
    /// verified a sealed boot snapshot. It only proves the same mechanical
    /// window/alignment/guard/overlap properties as [`Self::place`]; it does
    /// not authenticate the source or grant permission to reserve the range.
    #[allow(clippy::too_many_arguments)]
    pub fn reserve_exact(
        &mut self,
        kind: RegionKind,
        start: u64,
        size: u64,
        alignment: u64,
        guard_low_size: u64,
        guard_high_size: u64,
        window_start: u64,
        window_end: u64,
    ) -> Result<PlacedRegion, LayoutError> {
        let (first_start, last_start) = placement_bounds(
            size,
            alignment,
            guard_low_size,
            guard_high_size,
            window_start,
            window_end,
        )?;
        if start < first_start || start > last_start || start & (alignment - 1) != 0 {
            return Err(LayoutError::MalformedRange);
        }
        let candidate = PlacedRegion {
            kind,
            start,
            size,
            guard_low_size,
            guard_high_size,
        };
        if self
            .regions
            .iter()
            .flatten()
            .any(|existing| candidate.overlaps_with(existing))
        {
            return Err(LayoutError::Overlap);
        }
        let slot = self
            .regions
            .iter()
            .position(Option::is_none)
            .ok_or(LayoutError::CapacityExhausted)?;
        self.regions[slot] = Some(candidate);
        self.count += 1;
        Ok(candidate)
    }

    /// Removes the exact mechanism record and makes its bounded storage slot
    /// reusable. The owning authority must separately prove that mappings,
    /// device attachments and other consumers have reached their terminal
    /// state before calling this method.
    pub fn release_exact(&mut self, region: PlacedRegion) -> Result<(), LayoutError> {
        let slot = self
            .regions
            .iter()
            .position(|candidate| *candidate == Some(region))
            .ok_or(LayoutError::RegionNotFound)?;
        self.regions[slot] = None;
        self.count -= 1;
        Ok(())
    }

    /// Places one region in the caller-approved window.
    ///
    /// Candidate exhaustion is a structured failure; the mechanism never
    /// weakens alignment, guard, canonical-address, or overlap constraints.
    pub fn place(
        &mut self,
        kind: RegionKind,
        size: u64,
        alignment: u64,
        guard_low_size: u64,
        guard_high_size: u64,
        window_start: u64,
        window_end: u64,
        rng: &mut LayoutRng,
    ) -> Result<PlacedRegion, LayoutError> {
        let (first_start, last_start) = placement_bounds(
            size,
            alignment,
            guard_low_size,
            guard_high_size,
            window_start,
            window_end,
        )?;
        let target_slot = self
            .regions
            .iter()
            .position(Option::is_none)
            .ok_or(LayoutError::CapacityExhausted)?;
        let slots = ((last_start - first_start) / alignment)
            .checked_add(1)
            .ok_or(LayoutError::MalformedRange)?;
        let mut candidate = PlacedRegion {
            kind,
            start: 0,
            size,
            guard_low_size,
            guard_high_size,
        };
        for _ in 0..256 {
            let slot = rng
                .sample_below(slots)
                .ok_or(LayoutError::EntropyStreamExhausted)?;
            candidate.start = first_start + slot * alignment;
            let free = self
                .regions
                .iter()
                .flatten()
                .all(|existing| !candidate.overlaps_with(existing));
            if free {
                self.regions[target_slot] = Some(candidate);
                self.count += 1;
                return Ok(candidate);
            }
        }
        Err(LayoutError::PlacementExhausted)
    }
}

impl<const N: usize> Default for VirtualLayoutRegistry<N> {
    fn default() -> Self {
        Self::new()
    }
}

fn placement_bounds(
    size: u64,
    alignment: u64,
    guard_low_size: u64,
    guard_high_size: u64,
    window_start: u64,
    window_end: u64,
) -> Result<(u64, u64), LayoutError> {
    if size == 0
        || size & (PAGE_SIZE - 1) != 0
        || alignment < PAGE_SIZE
        || !alignment.is_power_of_two()
        || guard_low_size & (PAGE_SIZE - 1) != 0
        || guard_high_size & (PAGE_SIZE - 1) != 0
        || window_start & (PAGE_SIZE - 1) != 0
        || window_end & (PAGE_SIZE - 1) != 0
        || window_start >= window_end
        || !is_sv39_canonical(window_start)
        || !is_sv39_canonical(window_end - 1)
        || ((window_start >> 38) & 1) != (((window_end - 1) >> 38) & 1)
    {
        return Err(LayoutError::MalformedRange);
    }
    let unaligned_first_start = window_start
        .checked_add(guard_low_size)
        .ok_or(LayoutError::MalformedRange)?;
    let unaligned_last_start = window_end
        .checked_sub(guard_high_size)
        .ok_or(LayoutError::MalformedRange)?
        .checked_sub(size)
        .ok_or(LayoutError::MalformedRange)?;
    let alignment_mask = alignment - 1;
    let first_start = unaligned_first_start
        .checked_add(alignment_mask)
        .ok_or(LayoutError::MalformedRange)?
        & !alignment_mask;
    let last_start = unaligned_last_start & !alignment_mask;
    if first_start > last_start {
        Err(LayoutError::MalformedRange)
    } else {
        Ok((first_start, last_start))
    }
}

/// Domain-separated generator plus the caller-supplied entropy-quality marker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutGenerator {
    key: [u8; 32],
    entropy_quality: u32,
}

impl LayoutGenerator {
    /// Creates a reproducible degraded stream.
    ///
    /// This is suitable for tests or an explicitly recorded
    /// `DegradedNoEntropy` boot. It never provides ASLR unpredictability.
    pub fn deterministic(seed: u64) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS/TestLayoutSeed/v1\0");
        hasher.update(&seed.to_le_bytes());
        Self {
            key: *hasher.finalize().as_bytes(),
            entropy_quality: 0,
        }
    }

    /// Derives a stream for one exact address-space/layout generation.
    ///
    /// The caller, not this crate, is responsible for proving that `boot_key`
    /// came from an approved source and that `entropy_quality` is truthful.
    pub fn from_entropy(
        boot_key: [u8; 32],
        entropy_quality: u32,
        address_space_id: u64,
        layout_generation: u32,
    ) -> Option<Self> {
        if entropy_quality == 0 {
            return None;
        }
        let mut nonzero = 0u8;
        let mut index = 0;
        while index < boot_key.len() {
            nonzero |= boot_key[index];
            index += 1;
        }
        if nonzero == 0 || address_space_id == 0 || layout_generation == 0 {
            None
        } else {
            let mut hasher = blake3::Hasher::new_keyed(&boot_key);
            hasher.update(b"ScriptOS/AddressSpaceLayoutKey/v1\0");
            hasher.update(&address_space_id.to_le_bytes());
            hasher.update(&layout_generation.to_le_bytes());
            Some(Self {
                key: *hasher.finalize().as_bytes(),
                entropy_quality,
            })
        }
    }

    pub const fn entropy_quality(&self) -> u32 {
        self.entropy_quality
    }

    pub const fn rng(&self) -> LayoutRng {
        LayoutRng::new(self.key)
    }
}

const fn is_sv39_canonical(va: u64) -> bool {
    let top = va >> 39;
    if (va >> 38) & 1 == 1 {
        top == (1 << 25) - 1
    } else {
        top == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_are_aligned_mutually_exclusive_and_guard_protected() {
        let mut registry = VirtualLayoutRegistry::<8>::new();
        let mut rng = LayoutGenerator::deterministic(0xC0FFEE).rng();
        let window_start = 0x0000_4000_0000;
        let window_end = 0x0000_8000_0000;
        let code = registry
            .place(
                RegionKind::Code,
                0x2000,
                PAGE_SIZE,
                0,
                0,
                window_start,
                window_end,
                &mut rng,
            )
            .unwrap();
        let stack = registry
            .place(
                RegionKind::Stack,
                0x4000,
                PAGE_SIZE,
                0x1000,
                0x1000,
                window_start,
                window_end,
                &mut rng,
            )
            .unwrap();
        let heap = registry
            .place(
                RegionKind::Heap,
                0x8000,
                PAGE_SIZE,
                0,
                0,
                window_start,
                window_end,
                &mut rng,
            )
            .unwrap();
        assert_eq!(code.start() & (PAGE_SIZE - 1), 0);
        let regions = [code, stack, heap];
        assert_eq!(registry.regions().count(), 3);
        for (index, first) in regions.iter().enumerate() {
            for second in regions.iter().skip(index + 1) {
                assert!(!first.overlaps_with(second));
            }
        }

        let mut tight = VirtualLayoutRegistry::<2>::new();
        let mut tight_rng = LayoutGenerator::deterministic(7).rng();
        let guarded = tight
            .place(
                RegionKind::Stack,
                0x1000,
                PAGE_SIZE,
                0x2000,
                0x2000,
                window_start,
                window_start + 0x8000,
                &mut tight_rng,
            )
            .unwrap();
        let placed = tight
            .place(
                RegionKind::PrivateData,
                0x1000,
                PAGE_SIZE,
                0,
                0,
                window_start,
                window_start + 0x8000,
                &mut tight_rng,
            )
            .unwrap();
        assert!(!placed.overlaps_with(&guarded));
    }

    #[test]
    fn exact_import_rejects_overlap_and_reuses_released_storage() {
        let window_start = 0x0000_4000_0000;
        let window_end = 0x0000_4001_0000;
        let mut registry = VirtualLayoutRegistry::<2>::new();
        let code = registry
            .reserve_exact(
                RegionKind::Code,
                window_start + PAGE_SIZE,
                PAGE_SIZE,
                PAGE_SIZE,
                PAGE_SIZE,
                0,
                window_start,
                window_end,
            )
            .unwrap();
        assert_eq!(registry.len(), 1);
        assert_eq!(
            registry.reserve_exact(
                RegionKind::PrivateData,
                window_start + PAGE_SIZE,
                PAGE_SIZE,
                PAGE_SIZE,
                0,
                0,
                window_start,
                window_end,
            ),
            Err(LayoutError::Overlap)
        );

        let data = registry
            .reserve_exact(
                RegionKind::PrivateData,
                window_start + 3 * PAGE_SIZE,
                PAGE_SIZE,
                PAGE_SIZE,
                0,
                0,
                window_start,
                window_end,
            )
            .unwrap();
        assert_eq!(registry.len(), 2);
        registry.release_exact(code).unwrap();
        assert_eq!(registry.len(), 1);
        assert_eq!(
            registry.release_exact(code),
            Err(LayoutError::RegionNotFound)
        );
        let replacement = registry
            .reserve_exact(
                RegionKind::Device,
                window_start,
                PAGE_SIZE,
                PAGE_SIZE,
                0,
                0,
                window_start,
                window_end,
            )
            .unwrap();
        assert_eq!(registry.len(), 2);
        assert_eq!(registry.regions().count(), 2);
        assert!(!replacement.overlaps_with(&data));
    }

    #[test]
    fn exact_import_requires_alignment_and_window_containment() {
        let mut registry = VirtualLayoutRegistry::<1>::new();
        let window_start = 0x0000_4000_0000;
        let window_end = window_start + 0x10_000;
        for start in [window_start - PAGE_SIZE, window_start + PAGE_SIZE] {
            assert_eq!(
                registry.reserve_exact(
                    RegionKind::Shared,
                    start,
                    PAGE_SIZE,
                    2 * PAGE_SIZE,
                    0,
                    0,
                    window_start,
                    window_end,
                ),
                Err(LayoutError::MalformedRange)
            );
        }
        assert!(registry.is_empty());
    }

    #[test]
    fn same_seed_is_deterministic_and_address_spaces_are_independent() {
        let generator = LayoutGenerator::deterministic(42);
        let first = generate_all(&generator);
        assert_eq!(first, generate_all(&generator));
        assert_ne!(first, generate_all(&LayoutGenerator::deterministic(43)));

        let mut first_registry = VirtualLayoutRegistry::<1>::new();
        let mut second_registry = VirtualLayoutRegistry::<1>::new();
        let first_region = place_exact_code(&mut first_registry, &generator);
        let second_region = place_exact_code(&mut second_registry, &generator);
        assert_eq!(first_region.start(), second_region.start());
    }

    #[test]
    fn declared_alignment_is_enforced_without_weakening_page_constraints() {
        let mut registry = VirtualLayoutRegistry::<1>::new();
        let placed = registry
            .place(
                RegionKind::Code,
                PAGE_SIZE,
                2 * 1024 * 1024,
                0,
                0,
                0x0000_4000_1000,
                0x0000_4080_0000,
                &mut LayoutGenerator::deterministic(0xa11).rng(),
            )
            .unwrap();
        assert_eq!(placed.start() % (2 * 1024 * 1024), 0);

        let mut malformed = VirtualLayoutRegistry::<1>::new();
        assert_eq!(
            malformed.place(
                RegionKind::Code,
                PAGE_SIZE,
                3 * PAGE_SIZE,
                0,
                0,
                0x0000_4000_0000,
                0x0000_4080_0000,
                &mut LayoutGenerator::deterministic(0xa12).rng(),
            ),
            Err(LayoutError::MalformedRange)
        );
    }

    fn place_exact_code(
        registry: &mut VirtualLayoutRegistry<1>,
        generator: &LayoutGenerator,
    ) -> PlacedRegion {
        registry
            .place(
                RegionKind::Code,
                PAGE_SIZE,
                PAGE_SIZE,
                0,
                0,
                0x0000_4000_0000,
                0x0000_4001_0000,
                &mut generator.rng(),
            )
            .unwrap()
    }

    fn generate_all(generator: &LayoutGenerator) -> [PlacedRegion; 3] {
        let mut registry = VirtualLayoutRegistry::<8>::new();
        let mut rng = generator.rng();
        let window_start = 0x0000_4000_0000;
        let window_end = 0x0000_8000_0000;
        let code = registry
            .place(
                RegionKind::Code,
                0x2000,
                PAGE_SIZE,
                0,
                0,
                window_start,
                window_end,
                &mut rng,
            )
            .unwrap();
        let stack = registry
            .place(
                RegionKind::Stack,
                0x4000,
                PAGE_SIZE,
                0x1000,
                0x1000,
                window_start,
                window_end,
                &mut rng,
            )
            .unwrap();
        let heap = registry
            .place(
                RegionKind::Heap,
                0x8000,
                PAGE_SIZE,
                0,
                0,
                window_start,
                window_end,
                &mut rng,
            )
            .unwrap();
        [code, stack, heap]
    }

    #[test]
    fn entropy_quality_and_domain_separation_are_explicit() {
        assert_eq!(LayoutGenerator::deterministic(1).entropy_quality(), 0);
        let seeded = LayoutGenerator::from_entropy([1; 32], 7, 10, 1).unwrap();
        assert_eq!(seeded.entropy_quality(), 7);
        assert!(LayoutGenerator::from_entropy([0; 32], 7, 10, 1).is_none());
        assert!(LayoutGenerator::from_entropy([1; 32], 0, 10, 1).is_none());
        assert!(LayoutGenerator::from_entropy([1; 32], 7, 0, 1).is_none());
        assert!(LayoutGenerator::from_entropy([1; 32], 7, 10, 0).is_none());

        let mut first = seeded.rng();
        let mut other_space = LayoutGenerator::from_entropy([1; 32], 7, 11, 1)
            .unwrap()
            .rng();
        let mut next_layout = LayoutGenerator::from_entropy([1; 32], 7, 10, 2)
            .unwrap()
            .rng();
        assert_ne!(first.next_u64(), other_space.next_u64());
        assert_ne!(seeded.rng().next_u64(), next_layout.next_u64());
    }

    #[test]
    fn malformed_and_overflowing_windows_are_rejected() {
        let mut registry = VirtualLayoutRegistry::<2>::new();
        let mut rng = LayoutGenerator::deterministic(9).rng();
        assert_eq!(
            registry.place(
                RegionKind::Stack,
                PAGE_SIZE,
                PAGE_SIZE,
                1,
                0,
                0x4000_0000,
                0x4001_0000,
                &mut rng,
            ),
            Err(LayoutError::MalformedRange)
        );
        assert_eq!(
            registry.place(
                RegionKind::Code,
                PAGE_SIZE,
                PAGE_SIZE,
                0,
                0,
                0x0000_0040_0000_0000,
                0x0000_0040_0001_0000,
                &mut rng,
            ),
            Err(LayoutError::MalformedRange)
        );
        assert_eq!(registry.regions().count(), 0);

        assert_eq!(
            registry.place(
                RegionKind::Stack,
                PAGE_SIZE,
                PAGE_SIZE,
                0x0000_8000_0000,
                PAGE_SIZE,
                0x0000_4000_0000,
                0x0000_8000_0000,
                &mut rng,
            ),
            Err(LayoutError::MalformedRange)
        );
        assert_eq!(
            registry.place(
                RegionKind::Stack,
                PAGE_SIZE,
                PAGE_SIZE,
                PAGE_SIZE,
                0x0000_8000_0000,
                0x0000_4000_0000,
                0x0000_8000_0000,
                &mut rng,
            ),
            Err(LayoutError::MalformedRange)
        );
    }

    #[test]
    fn exact_fit_is_accepted_and_sv39_hole_is_rejected() {
        let mut registry = VirtualLayoutRegistry::<1>::new();
        let exact = registry
            .place(
                RegionKind::Code,
                PAGE_SIZE,
                PAGE_SIZE,
                0,
                0,
                0x0000_2000_0000,
                0x0000_2000_1000,
                &mut LayoutGenerator::deterministic(11).rng(),
            )
            .unwrap();
        assert_eq!(exact.start(), 0x0000_2000_0000);

        let mut crossing = VirtualLayoutRegistry::<1>::new();
        assert_eq!(
            crossing.place(
                RegionKind::Code,
                PAGE_SIZE,
                PAGE_SIZE,
                0,
                0,
                0x0000_003f_ffff_f000,
                0xffff_ffc0_0000_1000,
                &mut LayoutGenerator::deterministic(12).rng(),
            ),
            Err(LayoutError::MalformedRange)
        );
    }

    #[test]
    fn range_overlap_catches_spanning_and_guard_only_intersections() {
        let guarded = PlacedRegion {
            kind: RegionKind::Stack,
            start: 0x5000,
            size: 0x1000,
            guard_low_size: 0x1000,
            guard_high_size: 0x1000,
        };
        let spanning = PlacedRegion {
            kind: RegionKind::Heap,
            start: 0x3000,
            size: 0x4000,
            guard_low_size: 0,
            guard_high_size: 0,
        };
        assert!(guarded.overlaps_with(&spanning));
        assert!(spanning.overlaps_with(&guarded));

        let inside_low_guard = PlacedRegion {
            kind: RegionKind::PrivateData,
            start: 0x4800,
            size: 0x1000,
            guard_low_size: 0,
            guard_high_size: 0,
        };
        let inside_high_guard = PlacedRegion {
            kind: RegionKind::PrivateData,
            start: 0x6000,
            size: 0x1000,
            guard_low_size: 0,
            guard_high_size: 0,
        };
        assert!(guarded.overlaps_with(&inside_low_guard));
        assert!(guarded.overlaps_with(&inside_high_guard));
    }
}
