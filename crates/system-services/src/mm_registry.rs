//! SYSTEM MM's bounded, owned boot registry.
//!
//! The import window is only a temporary transport. This module copies the shared verifier's
//! compact owned records into the final MM container without heap allocation, retaining a slice or
//! constructing the maximum registry on the bootstrap stack.

use layout_core::{LayoutError, PlacedRegion, RegionKind, VirtualLayoutRegistry};
use shared::{
    boot_memory_import::{
        BootMemoryImportIdentity, BootMemoryImportObjectRecord, BootMemoryImportPageRecord,
        BootMemoryImportRootRecord, BootMemoryImportStreamHeader, BootMemoryImportStreamView,
    },
    system_boot::MM_LAYOUT_REGIONS_PER_ROOT,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmBootRegistryError {
    CapacityExceeded,
    InvalidRecord,
    WrongPhase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmBootRegistryPhase {
    Vacant,
    Candidate,
    Active,
}

/// SYSTEM MM's authority-owned layout index for one exact imported AddressSpace generation.
///
/// `layout-core` supplies only the bounded mechanism storage. The identities, approved window and
/// imported initial records remain facts of this SYSTEM MM container; a `PlacedRegion` returned by
/// observation is not a capability and cannot authorize a kernel projection.
pub struct MmAddressSpaceLayout {
    root_index: u32,
    address_space: BootMemoryImportIdentity,
    layout_generation: u32,
    window_start: u64,
    window_end: u64,
    initial_region_count: usize,
    regions: VirtualLayoutRegistry<MM_LAYOUT_REGIONS_PER_ROOT>,
}

impl MmAddressSpaceLayout {
    fn from_root(root: BootMemoryImportRootRecord) -> Self {
        Self {
            root_index: root.root_index,
            address_space: root.address_space,
            layout_generation: root.layout_generation,
            window_start: root.layout_window_start,
            window_end: root.layout_window_end,
            initial_region_count: 0,
            regions: VirtualLayoutRegistry::new(),
        }
    }

    fn seed_initial(
        &mut self,
        object: BootMemoryImportObjectRecord,
    ) -> Result<(), MmBootRegistryError> {
        if object.root_index != self.root_index
            || object.address_space != self.address_space
            || object.mapping_generation != self.layout_generation
        {
            return Err(MmBootRegistryError::InvalidRecord);
        }
        self.regions
            .reserve_exact(
                region_kind(object),
                object.base,
                object.size,
                object.alignment,
                object.guard_low_size,
                object.guard_high_size,
                self.window_start,
                self.window_end,
            )
            .map_err(mm_layout_error)?;
        self.initial_region_count += 1;
        Ok(())
    }

    pub const fn root_index(&self) -> u32 {
        self.root_index
    }

    pub const fn address_space(&self) -> BootMemoryImportIdentity {
        self.address_space
    }

    pub const fn layout_generation(&self) -> u32 {
        self.layout_generation
    }

    pub const fn window(&self) -> (u64, u64) {
        (self.window_start, self.window_end)
    }

    pub const fn initial_region_count(&self) -> usize {
        self.initial_region_count
    }

    pub fn regions(&self) -> impl Iterator<Item = PlacedRegion> + '_ {
        self.regions.regions()
    }
}

/// The final generation-local registry container owned by SYSTEM MM.
///
/// `stage` performs all fallible extraction before touching the initialized prefixes. Once the
/// phase reaches `Candidate`, ordinary Ready errors must retain these exact bytes and retry the
/// same Ready request; only the authorized process/generation teardown may destroy the container.
pub struct MmBootRegistry<const ROOTS: usize, const OBJECTS: usize, const PAGES: usize> {
    phase: MmBootRegistryPhase,
    header: Option<BootMemoryImportStreamHeader>,
    roots: [Option<BootMemoryImportRootRecord>; ROOTS],
    objects: [Option<BootMemoryImportObjectRecord>; OBJECTS],
    pages: [Option<BootMemoryImportPageRecord>; PAGES],
    layouts: [Option<MmAddressSpaceLayout>; ROOTS],
}

impl<const ROOTS: usize, const OBJECTS: usize, const PAGES: usize>
    MmBootRegistry<ROOTS, OBJECTS, PAGES>
{
    pub const fn new() -> Self {
        Self {
            phase: MmBootRegistryPhase::Vacant,
            header: None,
            roots: [None; ROOTS],
            objects: [None; OBJECTS],
            pages: [None; PAGES],
            layouts: [const { None }; ROOTS],
        }
    }

    /// Copy one fully verified import view into the final owned container.
    ///
    /// The first pass proves capacity, complete typed extraction and exact per-root layout rebuild.
    /// The second pass therefore has no error edge and publishes all three record prefixes plus the
    /// layout indexes together by changing `phase` last. No borrowed address from `view` is stored.
    pub fn stage(
        &mut self,
        view: BootMemoryImportStreamView<'_>,
    ) -> Result<(), MmBootRegistryError> {
        if self.phase != MmBootRegistryPhase::Vacant {
            return Err(MmBootRegistryError::WrongPhase);
        }
        let header = view.header();
        let root_count = header.root_count as usize;
        let object_count = header.object_count as usize;
        let page_count = header.resident_page_count as usize;
        if root_count > ROOTS || object_count > OBJECTS || page_count > PAGES {
            return Err(MmBootRegistryError::CapacityExceeded);
        }

        for index in 0..root_count {
            view.root_record(index)
                .ok_or(MmBootRegistryError::InvalidRecord)?;
        }
        for index in 0..object_count {
            view.object_record(index)
                .ok_or(MmBootRegistryError::InvalidRecord)?;
        }
        for index in 0..page_count {
            view.page_record(index)
                .ok_or(MmBootRegistryError::InvalidRecord)?;
        }
        for root_index in 0..root_count {
            let root = view
                .root_record(root_index)
                .ok_or(MmBootRegistryError::InvalidRecord)?;
            let mut layout = MmAddressSpaceLayout::from_root(root);
            for object_index in 0..object_count {
                let object = view
                    .object_record(object_index)
                    .ok_or(MmBootRegistryError::InvalidRecord)?;
                if object.root_index == root.root_index {
                    layout.seed_initial(object)?;
                }
            }
            if layout.initial_region_count != root.object_count as usize {
                return Err(MmBootRegistryError::InvalidRecord);
            }
        }

        for (index, slot) in self.roots.iter_mut().enumerate().take(root_count) {
            *slot = Some(
                view.root_record(index)
                    .expect("preflight fixed the complete root prefix"),
            );
        }
        for (index, slot) in self.objects.iter_mut().enumerate().take(object_count) {
            *slot = Some(
                view.object_record(index)
                    .expect("preflight fixed the complete object prefix"),
            );
        }
        for (index, slot) in self.pages.iter_mut().enumerate().take(page_count) {
            *slot = Some(
                view.page_record(index)
                    .expect("preflight fixed the complete page prefix"),
            );
        }
        for (root_index, slot) in self.layouts.iter_mut().enumerate().take(root_count) {
            let root = view
                .root_record(root_index)
                .expect("preflight fixed the complete root prefix");
            let mut layout = MmAddressSpaceLayout::from_root(root);
            for object_index in 0..object_count {
                let object = view
                    .object_record(object_index)
                    .expect("preflight fixed the complete object prefix");
                if object.root_index == root.root_index {
                    layout
                        .seed_initial(object)
                        .expect("preflight fixed the exact layout registry");
                }
            }
            *slot = Some(layout);
        }
        self.header = Some(header);
        self.phase = MmBootRegistryPhase::Candidate;
        Ok(())
    }

    /// Record the successful kernel handoff/Ready linearization. Re-observing the same success is
    /// exact-idempotent and does not copy or re-index the registry.
    pub fn mark_ready(&mut self) -> Result<(), MmBootRegistryError> {
        match self.phase {
            MmBootRegistryPhase::Candidate => {
                self.phase = MmBootRegistryPhase::Active;
                Ok(())
            }
            MmBootRegistryPhase::Active => Ok(()),
            MmBootRegistryPhase::Vacant => Err(MmBootRegistryError::WrongPhase),
        }
    }

    pub const fn phase(&self) -> MmBootRegistryPhase {
        self.phase
    }

    pub const fn header(&self) -> Option<BootMemoryImportStreamHeader> {
        self.header
    }

    pub fn root(&self, index: usize) -> Option<BootMemoryImportRootRecord> {
        self.header
            .filter(|header| index < header.root_count as usize)
            .and_then(|_| self.roots.get(index).copied().flatten())
    }

    pub fn object(&self, index: usize) -> Option<BootMemoryImportObjectRecord> {
        self.header
            .filter(|header| index < header.object_count as usize)
            .and_then(|_| self.objects.get(index).copied().flatten())
    }

    pub fn page(&self, index: usize) -> Option<BootMemoryImportPageRecord> {
        self.header
            .filter(|header| index < header.resident_page_count as usize)
            .and_then(|_| self.pages.get(index).copied().flatten())
    }

    pub fn layout(&self, root_index: usize) -> Option<&MmAddressSpaceLayout> {
        self.header
            .filter(|header| root_index < header.root_count as usize)
            .and_then(|_| self.layouts.get(root_index)?.as_ref())
    }
}

fn mm_layout_error(error: LayoutError) -> MmBootRegistryError {
    match error {
        LayoutError::CapacityExhausted => MmBootRegistryError::CapacityExceeded,
        LayoutError::MalformedRange
        | LayoutError::Overlap
        | LayoutError::RegionNotFound
        | LayoutError::PlacementExhausted
        | LayoutError::EntropyStreamExhausted => MmBootRegistryError::InvalidRecord,
    }
}

fn region_kind(object: BootMemoryImportObjectRecord) -> RegionKind {
    if object.kind == 1 {
        RegionKind::Stack
    } else if object.permissions & 0b100 != 0 {
        RegionKind::Code
    } else if object.kind == 2 {
        RegionKind::Deps
    } else {
        RegionKind::PrivateData
    }
}

impl<const ROOTS: usize, const OBJECTS: usize, const PAGES: usize> Default
    for MmBootRegistry<ROOTS, OBJECTS, PAGES>
{
    fn default() -> Self {
        Self::new()
    }
}

pub type C3MmBootRegistry = MmBootRegistry<
    { shared::boot_bundle::MAX_BOOT_ROOTS },
    { shared::system_boot::MM_BOOT_IMPORT_MAX_OBJECTS },
    { shared::system_boot::MM_BOOT_IMPORT_MAX_RESIDENT_PAGES },
>;

#[cfg(test)]
mod tests {
    extern crate std;

    use core::mem::size_of;

    use shared::{
        boot_memory_import::{
            compute_transfer_digest, expected_stream_words, BootMemoryImportIdentity,
            BootMemoryImportStreamView, BOOT_MEMORY_IMPORT_HEADER_WORDS,
            BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS, BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS,
            BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS, BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS,
            BOOT_MEMORY_IMPORT_STREAM_MAGIC, BOOT_MEMORY_IMPORT_STREAM_REVISION,
        },
        system_boot::MM_BOOT_IMPORT_MAX_BYTES,
    };

    use super::*;

    const ROOT_TAG: u64 = 1;
    const OBJECT_TAG: u64 = 2;
    const PAGE_TAG: u64 = 3;

    #[test]
    fn candidate_owns_records_and_activation_is_monotonic() {
        let mut registry = MmBootRegistry::<1, 1, 1>::new();
        {
            let words = fixture();
            let view = BootMemoryImportStreamView::parse(&words).unwrap();
            registry.stage(view).unwrap();
        }
        assert_eq!(registry.phase(), MmBootRegistryPhase::Candidate);
        assert_eq!(registry.header().unwrap().registry_digest, [0x22; 32]);
        assert_eq!(
            (
                registry.root(0).unwrap().layout_window_start,
                registry.root(0).unwrap().layout_window_end,
            ),
            (0x4000, 0x8000)
        );
        assert_eq!(
            registry.root(0).unwrap().address_space,
            BootMemoryImportIdentity {
                slot: 3,
                generation: 1,
            }
        );
        assert_eq!(registry.object(0).unwrap().package_instance, 4);
        assert_eq!(registry.page(0).unwrap().content_digest, [0x73; 32]);
        let layout = registry.layout(0).unwrap();
        assert_eq!(layout.root_index(), 0);
        assert_eq!(
            layout.address_space(),
            registry.root(0).unwrap().address_space
        );
        assert_eq!(layout.layout_generation(), 1);
        assert_eq!(layout.window(), (0x4000, 0x8000));
        assert_eq!(layout.initial_region_count(), 1);
        let initial = layout.regions().next().unwrap();
        assert_eq!(initial.kind(), RegionKind::PrivateData);
        assert_eq!((initial.start(), initial.size()), (0x4000, 4096));
        assert_eq!(
            registry.stage(BootMemoryImportStreamView::parse(&fixture()).unwrap()),
            Err(MmBootRegistryError::WrongPhase)
        );
        registry.mark_ready().unwrap();
        registry.mark_ready().unwrap();
        assert_eq!(registry.phase(), MmBootRegistryPhase::Active);
    }

    #[test]
    fn capacity_failure_is_effect_free_and_final_registry_is_not_a_stream_shadow() {
        let words = fixture();
        let view = BootMemoryImportStreamView::parse(&words).unwrap();
        let mut no_root_capacity = MmBootRegistry::<0, 1, 1>::new();
        assert_eq!(
            no_root_capacity.stage(view),
            Err(MmBootRegistryError::CapacityExceeded)
        );
        assert_eq!(no_root_capacity.phase(), MmBootRegistryPhase::Vacant);
        assert_eq!(no_root_capacity.header(), None);
        assert!(size_of::<C3MmBootRegistry>() < MM_BOOT_IMPORT_MAX_BYTES);
    }

    fn fixture() -> std::vec::Vec<u64> {
        let logical_words = expected_stream_words(1, 1, 1).unwrap();
        let mut words = std::vec![0u64; logical_words];
        words[0] = BOOT_MEMORY_IMPORT_STREAM_MAGIC;
        words[1] = BOOT_MEMORY_IMPORT_STREAM_REVISION as u64;
        words[2] = logical_words as u64;
        words[3] = pack(1, 1);
        words[4] = pack(1, 0);
        words[5] = 7;
        words[6] = 9;
        put_digest(&mut words, 7, [0x11; 32]);
        words[11] = pack(1, 1);
        words[12] = 2;
        words[13] = 2;
        put_digest(&mut words, 14, [0x22; 32]);

        let root_start = BOOT_MEMORY_IMPORT_HEADER_WORDS;
        put_record_header(
            &mut words,
            root_start,
            ROOT_TAG,
            BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS,
        );
        let root = &mut words[root_start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
            ..root_start
                + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
                + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS];
        root[1] = 2;
        root[2] = pack(3, 1);
        root[3] = 1;
        root[4] = 0x4000;
        root[5] = 0x8000;
        put_digest(root, 6, [0x61; 32]);
        root[10] = 1;
        root[11] = pack(0, 1);
        put_digest(root, 12, [0x62; 32]);

        let object_start = root_start
            + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
            + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS;
        put_record_header(
            &mut words,
            object_start,
            OBJECT_TAG,
            BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS,
        );
        let object = &mut words[object_start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
            ..object_start
                + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
                + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS];
        object[0] = 7;
        object[2] = pack(0, 1);
        object[3] = 1;
        object[4] = 1;
        object[5] = 1;
        object[6] = 3;
        put_charge_owner(object, 7);
        object[12] = 0b11 << 16;
        object[13] = 1;
        object[14] = 0x4000;
        object[15] = 4096;
        object[16] = 4096;
        object[26] = 1;
        object[27] = 1;
        object[28] = pack(0, 1);
        object[31] = 1;
        object[32] = 3;
        put_charge_owner(object, 33);
        object[38] = 0b11;
        object[39] = 0x4000;
        object[40] = 4096;
        object[42] = 4096;
        object[45] = pack(3, 1);

        let page_start = object_start
            + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
            + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS;
        put_record_header(
            &mut words,
            page_start,
            PAGE_TAG,
            BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS,
        );
        let page = &mut words[page_start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS..];
        page[2] = 0x4000;
        page[3] = 7;
        page[4] = 9;
        page[7] = pack(0, 1);
        page[8] = 71;
        page[9] = 72;
        put_digest(page, 10, [0x73; 32]);
        page[14] = 1;

        let transfer = compute_transfer_digest(&words);
        put_digest(&mut words, 18, transfer);
        words
    }

    fn put_record_header(words: &mut [u64], start: usize, tag: u64, payload_words: usize) {
        words[start] = tag;
        words[start + 2] = payload_words as u64;
    }

    fn put_charge_owner(words: &mut [u64], start: usize) {
        words[start] = 2;
        words[start + 1] = 7;
        words[start + 2] = 2;
        words[start + 3] = 3;
        words[start + 4] = 4;
    }

    fn put_digest(words: &mut [u64], start: usize, digest: [u8; 32]) {
        for (index, chunk) in digest.chunks_exact(8).enumerate() {
            words[start + index] = u64::from_le_bytes(chunk.try_into().unwrap());
        }
    }

    const fn pack(low: u32, high: u32) -> u64 {
        low as u64 | ((high as u64) << 32)
    }
}
