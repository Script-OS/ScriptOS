//! Formal SoS kernel bootstrap entry validation and one-shot Sv39 root construction.
//!
//! This module is a consumer of the D123/D126 machine contract, not a placement or memory
//! authority. HiveBase has already materialized every guest page coordinate and retains the backing owner. The SoS
//! kernel independently validates the private source, canonical plan, entry state and machine
//! windows, then uses only the plan-owned zeroed page-table arena to build one identity-mapped
//! bootstrap root. Ordinary AddressSpace roots must never copy its source/control branch.

use shared::boot_bundle::{BootBundleAuthenticityReceipt, BootBundleError};
use shared::boot_kernel::{
    kernel_bootstrap_binding_digest, KernelBootstrapEntryRegisters, KernelBootstrapMappingKind,
    KernelBootstrapPlacementProfile, KernelBootstrapPlanError, KernelBootstrapPlanView,
    KERNEL_BOOTSTRAP_IDENTITY_ADDRESS_END, KERNEL_BOOTSTRAP_MAX_MAPPINGS,
    KERNEL_BOOTSTRAP_PLACEMENT_GROUPS, KERNEL_PAGE_BYTES,
};
use shared::boot_private_handoff::{
    BootPrivateHandoffError, BootPrivateHandoffPage, HandoffOperation, HandoffOwner, HandoffStatus,
    BOOT_PRIVATE_CONTROL_WINDOW_BASE, BOOT_PRIVATE_DMA_CONTROL_BASE,
    BOOT_PRIVATE_DMA_CONTROL_BYTES, BOOT_PRIVATE_HANDOFF_PAGE_BYTES,
    BOOT_PRIVATE_SOURCE_WINDOW_BASE, BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES,
};

use crate::boot_generation::{
    verify_authenticated_boot_bundle, AuthenticatedBootBundle, BootGenerationVerificationError,
};

const MAX_BOOTSTRAP_RANGES: usize = KERNEL_BOOTSTRAP_MAX_MAPPINGS as usize + 2;
const MAX_BOOTSTRAP_PAGE_TABLE_PAGES: usize = 1024;
const SV39_MODE: u64 = 8;
const PTE_V: u64 = 1 << 0;
const PTE_R: u64 = 1 << 1;
const PTE_W: u64 = 1 << 2;
const PTE_X: u64 = 1 << 3;
const PTE_U: u64 = 1 << 4;
const PTE_A: u64 = 1 << 6;
const PTE_D: u64 = 1 << 7;
const STACK_PADDING_MIN: u64 = 16;
const STACK_PADDING_MAX: u64 = 256;
const TABLE_DIGEST_DOMAIN: &[u8] = b"ScriptOS SoSBootstrapVsRoot v1\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormalBootstrapError {
    InvalidEntryRegisters,
    NotVsBare,
    InterruptStateNotQuiescent,
    TrapStateNotQuiescent,
    Handoff(BootPrivateHandoffError),
    WrongHandoffState,
    MachinePolicyMismatch,
    InvalidSourceWindow,
    SourceLengthMismatch,
    Bundle(BootGenerationVerificationError),
    BundleStructure(BootBundleError),
    KernelPlan(KernelBootstrapPlanError),
    KernelImageObjectMismatch,
    PlacementOutsideMachinePolicy,
    AddressOverflow,
    EntryMismatch,
    StackMismatch,
    MappingOverlap,
    PageTableArenaInvalid,
    PageTableArenaNotZero,
    PageTableConflict,
}

impl From<BootPrivateHandoffError> for FormalBootstrapError {
    fn from(error: BootPrivateHandoffError) -> Self {
        Self::Handoff(error)
    }
}

impl From<BootBundleError> for FormalBootstrapError {
    fn from(error: BootBundleError) -> Self {
        Self::BundleStructure(error)
    }
}

impl From<KernelBootstrapPlanError> for FormalBootstrapError {
    fn from(error: KernelBootstrapPlanError) -> Self {
        Self::KernelPlan(error)
    }
}

/// Exact observable VS state at the first formal SoS instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormalBootstrapMachineState {
    pub registers: KernelBootstrapEntryRegisters,
    pub current_pc: u64,
    pub current_sp: u64,
    pub current_vsatp: u64,
    pub current_vsstatus: u64,
    pub current_vsie: u64,
    pub current_vstvec: u64,
    pub current_vsscratch: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BootstrapMappingRange {
    start: u64,
    bytes: u64,
    pte_flags: u64,
}

impl BootstrapMappingRange {
    fn end(self) -> Result<u64, FormalBootstrapError> {
        self.start
            .checked_add(self.bytes)
            .ok_or(FormalBootstrapError::AddressOverflow)
    }
}

/// Fully validated, still authority-free input for the one-shot page-table commit.
#[derive(Clone, Copy, Debug)]
pub struct PreparedFormalBootstrap<'source> {
    authenticated: AuthenticatedBootBundle<'source>,
    kernel_binding_digest: [u8; 32],
    group_bases: [u64; KERNEL_BOOTSTRAP_PLACEMENT_GROUPS as usize],
    ranges: [Option<BootstrapMappingRange>; MAX_BOOTSTRAP_RANGES],
    range_count: usize,
    page_table_base: u64,
    page_table_bytes: u64,
    required_table_pages: usize,
}

/// Non-authoritative execution fact for the root just built in HiveBase-owned backing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootstrapVsRootReceipt {
    root_gpa: u64,
    vsatp: u64,
    used_table_pages: u32,
    arena_bytes: u64,
    table_digest: [u8; 32],
}

impl BootstrapVsRootReceipt {
    pub const fn root_gpa(self) -> u64 {
        self.root_gpa
    }

    pub const fn vsatp(self) -> u64 {
        self.vsatp
    }

    pub const fn used_table_pages(self) -> u32 {
        self.used_table_pages
    }

    pub const fn arena_bytes(self) -> u64 {
        self.arena_bytes
    }

    pub const fn table_digest(self) -> [u8; 32] {
        self.table_digest
    }
}

impl<'source> PreparedFormalBootstrap<'source> {
    pub const fn authenticated_bundle(self) -> AuthenticatedBootBundle<'source> {
        self.authenticated
    }

    pub const fn kernel_binding_digest(self) -> [u8; 32] {
        self.kernel_binding_digest
    }

    pub const fn group_bases(self) -> [u64; KERNEL_BOOTSTRAP_PLACEMENT_GROUPS as usize] {
        self.group_bases
    }

    pub const fn required_table_pages(self) -> usize {
        self.required_table_pages
    }

    pub const fn page_table_bytes(self) -> u64 {
        self.page_table_bytes
    }

    /// Prove that an entry-local fact lies wholly inside signed writable kernel state rather than
    /// the stack, page-table arena, sealed image or a boot-private aperture.
    pub fn kernel_private_range_contains(self, start: u64, bytes: u64) -> bool {
        let Some(end) = start.checked_add(bytes) else {
            return false;
        };
        if bytes == 0 {
            return false;
        }
        let bundle = self.authenticated.view();
        let Ok(plan_index) = bundle.kernel_bootstrap_plan_object_index() else {
            return false;
        };
        let Ok(plan_bytes) = bundle.object_bytes(plan_index) else {
            return false;
        };
        let Ok(plan) = KernelBootstrapPlanView::parse(plan_bytes) else {
            return false;
        };
        for index in 0..plan.header().mapping_count as usize {
            let Ok(mapping) = plan.mapping(index) else {
                return false;
            };
            if !matches!(
                mapping.kind,
                KernelBootstrapMappingKind::PrivateImage
                    | KernelBootstrapMappingKind::ZeroedPrivate
            ) {
                continue;
            }
            let Some(mapping_start) = self.group_bases[0].checked_add(mapping.relative_offset)
            else {
                return false;
            };
            let Some(mapping_end) = mapping_start.checked_add(mapping.memory_bytes) else {
                return false;
            };
            if start >= mapping_start && end <= mapping_end {
                return true;
            }
        }
        false
    }

    /// Consume an exact view of the plan-owned arena. All fallible external validation and exact
    /// capacity calculation happened before this method; `vsatp` remains Bare until the caller
    /// publishes the returned value after a release fence and `sfence.vma`.
    pub fn commit_page_tables(
        self,
        arena_gpa: u64,
        arena_words: &mut [u64],
    ) -> Result<BootstrapVsRootReceipt, FormalBootstrapError> {
        let expected_words = usize::try_from(self.page_table_bytes / 8)
            .map_err(|_| FormalBootstrapError::PageTableArenaInvalid)?;
        if arena_gpa != self.page_table_base
            || arena_words.len() != expected_words
            || arena_gpa % KERNEL_PAGE_BYTES != 0
        {
            return Err(FormalBootstrapError::PageTableArenaInvalid);
        }
        if arena_words.iter().any(|word| *word != 0) {
            return Err(FormalBootstrapError::PageTableArenaNotZero);
        }

        let mut builder = BootstrapPageTableBuilder {
            arena_gpa,
            words: arena_words,
            next_page: 1,
        };
        let build_result = (|| {
            for range in self.ranges[..self.range_count].iter().flatten() {
                let end = range.end()?;
                let mut address = range.start;
                while address < end {
                    builder.map_identity_page(address, range.pte_flags)?;
                    address = address
                        .checked_add(KERNEL_PAGE_BYTES)
                        .ok_or(FormalBootstrapError::AddressOverflow)?;
                }
            }
            if builder.next_page != self.required_table_pages {
                return Err(FormalBootstrapError::PageTableConflict);
            }
            Ok(())
        })();
        if let Err(error) = build_result {
            builder.words.fill(0);
            return Err(error);
        }

        let used_table_pages = match u32::try_from(builder.next_page) {
            Ok(pages) => pages,
            Err(_) => {
                builder.words.fill(0);
                return Err(FormalBootstrapError::PageTableArenaInvalid);
            }
        };
        let mut hasher = blake3::Hasher::new();
        hasher.update(TABLE_DIGEST_DOMAIN);
        hasher.update(&arena_gpa.to_le_bytes());
        hasher.update(&self.page_table_bytes.to_le_bytes());
        hasher.update(&used_table_pages.to_le_bytes());
        for word in builder.words.iter() {
            hasher.update(&word.to_le_bytes());
        }
        let table_digest = *hasher.finalize().as_bytes();
        Ok(BootstrapVsRootReceipt {
            root_gpa: arena_gpa,
            vsatp: (SV39_MODE << 60) | (arena_gpa >> 12),
            used_table_pages,
            arena_bytes: self.page_table_bytes,
            table_digest,
        })
    }
}

/// Validate the exact D126 entry state, D123 SourcePresented page, bundle/kernel pair and machine
/// placement profile before writing the first bootstrap PTE.
pub fn prepare_formal_bootstrap<'source>(
    source_bytes: &'source [u8],
    control_page: &[u8],
    state: FormalBootstrapMachineState,
    expected_machine_policy_digest: [u8; 32],
    placement: KernelBootstrapPlacementProfile,
) -> Result<PreparedFormalBootstrap<'source>, FormalBootstrapError> {
    if KernelBootstrapEntryRegisters::from_words(state.registers.words()) != Some(state.registers) {
        return Err(FormalBootstrapError::InvalidEntryRegisters);
    }
    if state.current_vsatp != 0 {
        return Err(FormalBootstrapError::NotVsBare);
    }
    if state.current_vsstatus != 0 || state.current_vsie != 0 {
        return Err(FormalBootstrapError::InterruptStateNotQuiescent);
    }
    if state.current_vstvec != 0 || state.current_vsscratch != 0 {
        return Err(FormalBootstrapError::TrapStateNotQuiescent);
    }
    if control_page.len() != BOOT_PRIVATE_HANDOFF_PAGE_BYTES {
        return Err(FormalBootstrapError::Handoff(
            BootPrivateHandoffError::InvalidPageBytes,
        ));
    }
    let presented = BootPrivateHandoffPage::parse_digest_verified(control_page)?;
    let page = presented.page();
    if page.owner() != HandoffOwner::HiveBase
        || page.operation() != HandoffOperation::SourcePresented
        || page.status() != HandoffStatus::Success
    {
        return Err(FormalBootstrapError::WrongHandoffState);
    }
    if !constant_time_eq::constant_time_eq_32(
        &page.machine_policy_digest(),
        &expected_machine_policy_digest,
    ) {
        return Err(FormalBootstrapError::MachinePolicyMismatch);
    }
    if page.source_window_bytes() > BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES
        || page.source_window_bytes() < page.bundle_bytes()
        || page.source_window_bytes() % KERNEL_PAGE_BYTES != 0
    {
        return Err(FormalBootstrapError::InvalidSourceWindow);
    }
    if u64::try_from(source_bytes.len()).ok() != Some(page.bundle_bytes()) {
        return Err(FormalBootstrapError::SourceLengthMismatch);
    }

    let authenticity = BootBundleAuthenticityReceipt::new(
        page.boot_attempt(),
        page.physical_slot_generation(),
        page.trust_policy_epoch(),
        page.generation_sequence(),
        page.bundle_bytes(),
        page.bundle_digest(),
    )
    .ok_or(FormalBootstrapError::WrongHandoffState)?;
    let authenticated = verify_authenticated_boot_bundle(source_bytes, authenticity)
        .map_err(FormalBootstrapError::Bundle)?;
    let bundle = authenticated.view();
    let plan_index = bundle.kernel_bootstrap_plan_object_index()?;
    let image_index = bundle.kernel_image_bytes_object_index()?;
    let plan_object = bundle.object(plan_index)?;
    let image_object = bundle.object(image_index)?;
    let plan = KernelBootstrapPlanView::parse(bundle.object_bytes(plan_index)?)?;
    plan.validate_image_object(image_index as u32, image_object.bytes)
        .map_err(|_| FormalBootstrapError::KernelImageObjectMismatch)?;
    let header = plan.header();
    let kernel_binding_digest = kernel_bootstrap_binding_digest(
        page.bundle_digest(),
        plan_index as u32,
        plan_object.digest,
        image_index as u32,
        image_object.digest,
        header,
    );

    let group_bases = state.registers.group_bases();
    let mut group_spans = [0u64; KERNEL_BOOTSTRAP_PLACEMENT_GROUPS as usize];
    let mut group_alignments = [KERNEL_PAGE_BYTES; KERNEL_BOOTSTRAP_PLACEMENT_GROUPS as usize];
    for index in 0..header.mapping_count as usize {
        let mapping = plan.mapping(index)?;
        let group = mapping.placement_group as usize;
        let end = mapping
            .relative_offset
            .checked_add(mapping.memory_bytes)
            .and_then(|end| end.checked_add(mapping.guard_high_bytes))
            .ok_or(FormalBootstrapError::AddressOverflow)?;
        group_spans[group] = group_spans[group].max(end);
        group_alignments[group] = group_alignments[group].max(mapping.alignment);
    }
    for group in 0..group_bases.len() {
        let window = placement
            .window(group)
            .ok_or(FormalBootstrapError::PlacementOutsideMachinePolicy)?;
        let end = group_bases[group]
            .checked_add(group_spans[group])
            .ok_or(FormalBootstrapError::AddressOverflow)?;
        if group_bases[group] < window.start()
            || end > window.end()
            || group_bases[group] % group_alignments[group] != 0
        {
            return Err(FormalBootstrapError::PlacementOutsideMachinePolicy);
        }
    }

    let entry = plan.mapping(header.entry_mapping_index as usize)?;
    let expected_pc = group_bases[entry.placement_group as usize]
        .checked_add(entry.relative_offset)
        .and_then(|base| base.checked_add(header.entry_offset))
        .ok_or(FormalBootstrapError::AddressOverflow)?;
    if state.current_pc != expected_pc {
        return Err(FormalBootstrapError::EntryMismatch);
    }
    let stack = plan.mapping(header.stack_mapping_index as usize)?;
    let stack_start = group_bases[stack.placement_group as usize]
        .checked_add(stack.relative_offset)
        .ok_or(FormalBootstrapError::AddressOverflow)?;
    let stack_top = stack_start
        .checked_add(header.initial_sp_top_offset)
        .ok_or(FormalBootstrapError::AddressOverflow)?;
    let stack_padding = stack_top
        .checked_sub(state.current_sp)
        .ok_or(FormalBootstrapError::StackMismatch)?;
    if state.current_sp < stack_start
        || state.current_sp % 16 != 0
        || !(STACK_PADDING_MIN..=STACK_PADDING_MAX).contains(&stack_padding)
        || stack_padding % 16 != 0
    {
        return Err(FormalBootstrapError::StackMismatch);
    }

    let page_tables = plan.mapping(header.page_table_mapping_index as usize)?;
    let page_table_base = group_bases[page_tables.placement_group as usize]
        .checked_add(page_tables.relative_offset)
        .ok_or(FormalBootstrapError::AddressOverflow)?;
    let page_table_pages = usize::try_from(page_tables.memory_bytes / KERNEL_PAGE_BYTES)
        .map_err(|_| FormalBootstrapError::PageTableArenaInvalid)?;
    if page_table_base != group_bases[2]
        || page_table_pages == 0
        || page_table_pages > MAX_BOOTSTRAP_PAGE_TABLE_PAGES
    {
        return Err(FormalBootstrapError::PageTableArenaInvalid);
    }

    let mut ranges = [None; MAX_BOOTSTRAP_RANGES];
    let mut range_count = 0usize;
    for index in 0..header.mapping_count as usize {
        let mapping = plan.mapping(index)?;
        let start = group_bases[mapping.placement_group as usize]
            .checked_add(mapping.relative_offset)
            .ok_or(FormalBootstrapError::AddressOverflow)?;
        let mut pte_flags = PTE_V | PTE_A | PTE_R;
        pte_flags |= u64::from(mapping.permissions.write()) * (PTE_W | PTE_D);
        pte_flags |= u64::from(mapping.permissions.execute()) * PTE_X;
        push_range(
            &mut ranges,
            &mut range_count,
            BootstrapMappingRange {
                start,
                bytes: mapping.memory_bytes,
                pte_flags,
            },
        )?;
    }
    push_range(
        &mut ranges,
        &mut range_count,
        BootstrapMappingRange {
            start: BOOT_PRIVATE_SOURCE_WINDOW_BASE,
            bytes: page.source_window_bytes(),
            pte_flags: PTE_V | PTE_R | PTE_A,
        },
    )?;
    push_range(
        &mut ranges,
        &mut range_count,
        BootstrapMappingRange {
            start: BOOT_PRIVATE_CONTROL_WINDOW_BASE,
            bytes: BOOT_PRIVATE_DMA_CONTROL_BASE + BOOT_PRIVATE_DMA_CONTROL_BYTES
                - BOOT_PRIVATE_CONTROL_WINDOW_BASE,
            pte_flags: PTE_V | PTE_R | PTE_W | PTE_A | PTE_D,
        },
    )?;
    validate_ranges(&ranges[..range_count])?;
    let required_table_pages = required_table_pages(&ranges[..range_count])?;
    if required_table_pages > page_table_pages {
        return Err(FormalBootstrapError::PageTableArenaInvalid);
    }

    Ok(PreparedFormalBootstrap {
        authenticated,
        kernel_binding_digest,
        group_bases,
        ranges,
        range_count,
        page_table_base,
        page_table_bytes: page_tables.memory_bytes,
        required_table_pages,
    })
}

fn push_range(
    ranges: &mut [Option<BootstrapMappingRange>; MAX_BOOTSTRAP_RANGES],
    count: &mut usize,
    range: BootstrapMappingRange,
) -> Result<(), FormalBootstrapError> {
    if range.bytes == 0
        || range.start % KERNEL_PAGE_BYTES != 0
        || range.bytes % KERNEL_PAGE_BYTES != 0
        || range.end()? > KERNEL_BOOTSTRAP_IDENTITY_ADDRESS_END
        || *count >= ranges.len()
    {
        return Err(FormalBootstrapError::PageTableArenaInvalid);
    }
    ranges[*count] = Some(range);
    *count += 1;
    Ok(())
}

fn validate_ranges(ranges: &[Option<BootstrapMappingRange>]) -> Result<(), FormalBootstrapError> {
    for (left_index, left) in ranges.iter().enumerate() {
        let left = left.ok_or(FormalBootstrapError::PageTableArenaInvalid)?;
        if left.pte_flags & PTE_U != 0 || left.pte_flags & PTE_R == 0 {
            return Err(FormalBootstrapError::PageTableArenaInvalid);
        }
        let left_end = left.end()?;
        for right in ranges.iter().skip(left_index + 1) {
            let right = right.ok_or(FormalBootstrapError::PageTableArenaInvalid)?;
            if left.start < right.end()? && right.start < left_end {
                return Err(FormalBootstrapError::MappingOverlap);
            }
        }
    }
    Ok(())
}

fn required_table_pages(
    ranges: &[Option<BootstrapMappingRange>],
) -> Result<usize, FormalBootstrapError> {
    let mut pages = 1usize;
    for root_index in 0..512u64 {
        let root_start = root_index << 30;
        let root_end = root_start + (1 << 30);
        if !ranges_intersect(ranges, root_start, root_end)? {
            continue;
        }
        pages = pages
            .checked_add(1)
            .ok_or(FormalBootstrapError::PageTableArenaInvalid)?;
        for middle_index in 0..512u64 {
            let middle_start = root_start + (middle_index << 21);
            let middle_end = middle_start + (1 << 21);
            if ranges_intersect(ranges, middle_start, middle_end)? {
                pages = pages
                    .checked_add(1)
                    .ok_or(FormalBootstrapError::PageTableArenaInvalid)?;
            }
        }
    }
    Ok(pages)
}

fn ranges_intersect(
    ranges: &[Option<BootstrapMappingRange>],
    start: u64,
    end: u64,
) -> Result<bool, FormalBootstrapError> {
    for range in ranges {
        let range = range.ok_or(FormalBootstrapError::PageTableArenaInvalid)?;
        if range.start < end && start < range.end()? {
            return Ok(true);
        }
    }
    Ok(false)
}

struct BootstrapPageTableBuilder<'arena> {
    arena_gpa: u64,
    words: &'arena mut [u64],
    next_page: usize,
}

impl BootstrapPageTableBuilder<'_> {
    fn map_identity_page(&mut self, address: u64, flags: u64) -> Result<(), FormalBootstrapError> {
        let root_index = ((address >> 30) & 0x1ff) as usize;
        let middle_index = ((address >> 21) & 0x1ff) as usize;
        let leaf_index = ((address >> 12) & 0x1ff) as usize;
        let middle_page = self.ensure_table(0, root_index)?;
        let leaf_page = self.ensure_table(middle_page, middle_index)?;
        let slot = leaf_page
            .checked_mul(512)
            .and_then(|base| base.checked_add(leaf_index))
            .ok_or(FormalBootstrapError::PageTableConflict)?;
        if self.words.get(slot).copied() != Some(0) {
            return Err(FormalBootstrapError::PageTableConflict);
        }
        self.words[slot] = (address >> 2) | flags;
        Ok(())
    }

    fn ensure_table(
        &mut self,
        parent_page: usize,
        entry: usize,
    ) -> Result<usize, FormalBootstrapError> {
        let slot = parent_page
            .checked_mul(512)
            .and_then(|base| base.checked_add(entry))
            .ok_or(FormalBootstrapError::PageTableConflict)?;
        let existing = *self
            .words
            .get(slot)
            .ok_or(FormalBootstrapError::PageTableConflict)?;
        if existing != 0 {
            if existing & (PTE_R | PTE_W | PTE_X) != 0 || existing & PTE_V == 0 {
                return Err(FormalBootstrapError::PageTableConflict);
            }
            let table_gpa = (existing >> 10) << 12;
            let offset = table_gpa
                .checked_sub(self.arena_gpa)
                .ok_or(FormalBootstrapError::PageTableConflict)?;
            let page = usize::try_from(offset / KERNEL_PAGE_BYTES)
                .map_err(|_| FormalBootstrapError::PageTableConflict)?;
            if page == 0 || page >= self.next_page {
                return Err(FormalBootstrapError::PageTableConflict);
            }
            return Ok(page);
        }
        let page = self.next_page;
        let first_word = page
            .checked_mul(512)
            .ok_or(FormalBootstrapError::PageTableConflict)?;
        if first_word
            .checked_add(512)
            .is_none_or(|end| end > self.words.len())
        {
            return Err(FormalBootstrapError::PageTableArenaInvalid);
        }
        let table_gpa = self
            .arena_gpa
            .checked_add(
                u64::try_from(page).map_err(|_| FormalBootstrapError::PageTableArenaInvalid)?
                    * KERNEL_PAGE_BYTES,
            )
            .ok_or(FormalBootstrapError::AddressOverflow)?;
        self.words[slot] = (table_gpa >> 2) | PTE_V;
        self.next_page += 1;
        Ok(page)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use packaging::boot_bundle::{
        encode_boot_bundle, BootBundleObject, BootBundleRoot, BootBundleSpec,
    };
    use packaging::kernel_bootstrap::{
        encode_kernel_bootstrap_plan, KernelBootstrapMappingSpec, KernelBootstrapPlanSpec,
    };
    use shared::boot_bundle::{boot_bundle_digest, BootObjectKind};
    use shared::boot_kernel::{KernelBootstrapMappingKind, KernelBootstrapPlacementWindow};
    use shared::boot_private_handoff::BootPrivateHandoffParts;
    use std::vec;
    use std::vec::Vec;

    const MACHINE_DIGEST: [u8; 32] = [0x41; 32];

    fn profile() -> KernelBootstrapPlacementProfile {
        KernelBootstrapPlacementProfile::new([
            KernelBootstrapPlacementWindow::new(0x4000_0000, 0x6000_0000).unwrap(),
            KernelBootstrapPlacementWindow::new(0x6000_0000, 0x7000_0000).unwrap(),
            KernelBootstrapPlacementWindow::new(0x7000_0000, 0x7800_0000).unwrap(),
        ])
        .unwrap()
    }

    fn bundle() -> Vec<u8> {
        let plan = encode_kernel_bootstrap_plan(&KernelBootstrapPlanSpec {
            kernel_image_bytes_object: 5,
            entry_mapping_index: 0,
            stack_mapping_index: 2,
            page_table_mapping_index: 3,
            entry_offset: 0,
            initial_sp_top_offset: 8192,
            kernel_revision_digest: [0x31; 32],
            mappings: vec![
                KernelBootstrapMappingSpec {
                    kind: KernelBootstrapMappingKind::SealedImage,
                    read: true,
                    write: false,
                    execute: true,
                    placement_group: 0,
                    relative_offset: 0,
                    memory_bytes: 4096,
                    alignment: 4096,
                    source_offset: 0,
                    source_bytes: 4096,
                    guard_low_bytes: 0,
                    guard_high_bytes: 0,
                },
                KernelBootstrapMappingSpec {
                    kind: KernelBootstrapMappingKind::PrivateImage,
                    read: true,
                    write: true,
                    execute: false,
                    placement_group: 0,
                    relative_offset: 4096,
                    memory_bytes: 4096,
                    alignment: 4096,
                    source_offset: 4096,
                    source_bytes: 4096,
                    guard_low_bytes: 0,
                    guard_high_bytes: 0,
                },
                KernelBootstrapMappingSpec {
                    kind: KernelBootstrapMappingKind::BootstrapStack,
                    read: true,
                    write: true,
                    execute: false,
                    placement_group: 1,
                    relative_offset: 4096,
                    memory_bytes: 8192,
                    alignment: 4096,
                    source_offset: 0,
                    source_bytes: 0,
                    guard_low_bytes: 4096,
                    guard_high_bytes: 4096,
                },
                KernelBootstrapMappingSpec {
                    kind: KernelBootstrapMappingKind::BootstrapPageTables,
                    read: true,
                    write: true,
                    execute: false,
                    placement_group: 2,
                    relative_offset: 0,
                    memory_bytes: 64 * 1024,
                    alignment: 4096,
                    source_offset: 0,
                    source_bytes: 0,
                    guard_low_bytes: 0,
                    guard_high_bytes: 0,
                },
            ],
        })
        .unwrap();
        encode_boot_bundle(&BootBundleSpec {
            generation_sequence: 9,
            roots: vec![BootBundleRoot {
                root_role_id: 10,
                pm_genesis: true,
                kernel_abi_revision: shared::kernel_abi::KERNEL_ABI_REVISION,
                root_image_plan_object: 0,
                execution_context_object: 1,
                initial_handle_plan_object: 2,
                dependencies: vec![],
            }],
            objects: vec![
                BootBundleObject {
                    kind: BootObjectKind::RootImagePlan,
                    bytes: vec![1; 8],
                },
                BootBundleObject {
                    kind: BootObjectKind::ExecutionContext,
                    bytes: vec![2; 8],
                },
                BootBundleObject {
                    kind: BootObjectKind::InitialHandlePlan,
                    bytes: vec![3; 8],
                },
                BootBundleObject {
                    kind: BootObjectKind::KernelBootstrapPlan,
                    bytes: plan,
                },
                BootBundleObject {
                    kind: BootObjectKind::RootImageBytes,
                    bytes: vec![4; 4096],
                },
                BootBundleObject {
                    kind: BootObjectKind::KernelImageBytes,
                    bytes: vec![5; 8192],
                },
            ],
        })
        .unwrap()
    }

    fn handoff(source: &[u8]) -> [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES] {
        BootPrivateHandoffPage::new(BootPrivateHandoffParts {
            owner: HandoffOwner::HiveBase,
            operation: HandoffOperation::SourcePresented,
            status: HandoffStatus::Success,
            sequence: 1,
            correlation_digest: [0; 32],
            boot_attempt: 11,
            physical_slot_generation: 12,
            source_lease_epoch: 11,
            bundle_bytes: source.len() as u64,
            generation_sequence: 9,
            trust_policy_epoch: 13,
            source_window_id: 14,
            source_window_bytes: 2 * 1024 * 1024,
            boot_generation: 0,
            resource_operation_floor: 15,
            inventory_transition_sequence: 1,
            bundle_digest: boot_bundle_digest(source),
            machine_policy_digest: MACHINE_DIGEST,
            block_resource_digest: [0x42; 32],
            inventory_digest: [0x43; 32],
            binding_digest: [0; 32],
            operation_digest: [0; 32],
            receipt_digest: [0; 32],
            failure_reason: 0,
            root_set_digest: [0; 32],
        })
        .unwrap()
        .encode()
        .unwrap()
    }

    fn state() -> FormalBootstrapMachineState {
        FormalBootstrapMachineState {
            registers: KernelBootstrapEntryRegisters::new(
                1,
                0x4000_0000,
                0x6000_0000,
                0x7000_0000,
                1,
                0,
                0,
                0,
            )
            .unwrap(),
            current_pc: 0x4000_0000,
            current_sp: 0x6000_2ff0,
            current_vsatp: 0,
            current_vsstatus: 0,
            current_vsie: 0,
            current_vstvec: 0,
            current_vsscratch: 0,
        }
    }

    fn leaf(arena: &[u64], arena_gpa: u64, address: u64) -> u64 {
        let root = ((address >> 30) & 0x1ff) as usize;
        let middle = ((address >> 21) & 0x1ff) as usize;
        let leaf = ((address >> 12) & 0x1ff) as usize;
        let middle_page = (((arena[root] >> 10) << 12) - arena_gpa) / 4096;
        let middle_slot = middle_page as usize * 512 + middle;
        let leaf_page = (((arena[middle_slot] >> 10) << 12) - arena_gpa) / 4096;
        arena[leaf_page as usize * 512 + leaf]
    }

    #[test]
    fn exact_entry_builds_one_kernel_only_identity_root() {
        let source = bundle();
        let control = handoff(&source);
        let prepared =
            prepare_formal_bootstrap(&source, &control, state(), MACHINE_DIGEST, profile())
                .unwrap();
        assert_eq!(
            prepared.group_bases(),
            [0x4000_0000, 0x6000_0000, 0x7000_0000]
        );
        assert_eq!(prepared.required_table_pages(), 8);
        assert!(prepared.kernel_private_range_contains(0x4000_1000, 128));
        assert!(!prepared.kernel_private_range_contains(0x4000_0000, 128));
        let mut arena = vec![0u64; 64 * 1024 / 8];
        let receipt = prepared
            .commit_page_tables(0x7000_0000, &mut arena)
            .unwrap();
        assert_eq!(receipt.used_table_pages(), 8);
        assert_eq!(receipt.vsatp(), (8u64 << 60) | (0x7000_0000 >> 12));
        assert_eq!(
            leaf(&arena, 0x7000_0000, 0x4000_0000) & (PTE_R | PTE_X),
            PTE_R | PTE_X
        );
        assert_eq!(leaf(&arena, 0x7000_0000, 0x4000_0000) & (PTE_W | PTE_U), 0);
        assert_eq!(
            leaf(&arena, 0x7000_0000, 0x6000_1000) & (PTE_R | PTE_W),
            PTE_R | PTE_W
        );
        assert_eq!(leaf(&arena, 0x7000_0000, 0x6000_0000), 0);
        assert_eq!(leaf(&arena, 0x7000_0000, 0x6000_3000), 0);
        assert_eq!(
            leaf(&arena, 0x7000_0000, BOOT_PRIVATE_SOURCE_WINDOW_BASE) & (PTE_R | PTE_W | PTE_U),
            PTE_R
        );
        assert_eq!(
            leaf(&arena, 0x7000_0000, BOOT_PRIVATE_CONTROL_WINDOW_BASE) & (PTE_R | PTE_W | PTE_U),
            PTE_R | PTE_W
        );
        assert_eq!(
            leaf(
                &arena,
                0x7000_0000,
                shared::boot_private_handoff::BOOT_PRIVATE_CONTROL_SCRATCH_BASE,
            ) & (PTE_R | PTE_W | PTE_X | PTE_U),
            PTE_R | PTE_W
        );
        assert_eq!(
            leaf(&arena, 0x7000_0000, BOOT_PRIVATE_DMA_CONTROL_BASE)
                & (PTE_R | PTE_W | PTE_X | PTE_U),
            PTE_R | PTE_W
        );
        assert_eq!(
            leaf(
                &arena,
                0x7000_0000,
                BOOT_PRIVATE_DMA_CONTROL_BASE + BOOT_PRIVATE_DMA_CONTROL_BYTES,
            ),
            0
        );
    }

    #[test]
    fn wrong_entry_policy_and_dirty_arena_fail_closed() {
        let source = bundle();
        let control = handoff(&source);
        let mut wrong_pc = state();
        wrong_pc.current_pc += 2;
        assert_eq!(
            prepare_formal_bootstrap(&source, &control, wrong_pc, MACHINE_DIGEST, profile())
                .unwrap_err(),
            FormalBootstrapError::EntryMismatch
        );
        assert_eq!(
            prepare_formal_bootstrap(&source, &control, state(), [0x99; 32], profile())
                .unwrap_err(),
            FormalBootstrapError::MachinePolicyMismatch
        );
        let prepared =
            prepare_formal_bootstrap(&source, &control, state(), MACHINE_DIGEST, profile())
                .unwrap();
        let mut arena = vec![0u64; 64 * 1024 / 8];
        arena[10] = 1;
        assert_eq!(
            prepared
                .commit_page_tables(0x7000_0000, &mut arena)
                .unwrap_err(),
            FormalBootstrapError::PageTableArenaNotZero
        );

        let mut inconsistent =
            prepare_formal_bootstrap(&source, &control, state(), MACHINE_DIGEST, profile())
                .unwrap();
        inconsistent.required_table_pages -= 1;
        let mut arena = vec![0u64; 64 * 1024 / 8];
        assert_eq!(
            inconsistent
                .commit_page_tables(0x7000_0000, &mut arena)
                .unwrap_err(),
            FormalBootstrapError::PageTableConflict
        );
        assert!(arena.iter().all(|word| *word == 0));
    }
}
