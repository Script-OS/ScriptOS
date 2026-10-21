//! MM-owned checked image geometry. This is metadata in the original operation,
//! not a kernel layout, an output object, a Source, or a mapping permit.
use super::*;
use crate::mm_ordinary_input::Error;
use package_native_core::native_load_plan::NativeLoadPlan;

// Mirror the original kernel initial-layout ceiling; this policy cannot enlarge it.
const MAX_MAPPINGS: usize = 16;
const PAGE: u64 = layout_core::PAGE_SIZE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ImageKind {
    // All final readonly pages, including relocated RELRO, are fresh outputs.
    // They require whole-page materialization + Cache Write + object Seal in the
    // original OrdinaryOutput owner. This never identifies an input Package Source.
    SealedOutput,
    PrivateImage,
    ZeroedPrivate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ImageWindow {
    pub(super) member: u16,
    pub(super) offset: u64,
    pub(super) bytes: u64,
    pub(super) flags: u32,
    pub(super) kind: ImageKind,
    // Hash of final, whole-page output bytes; never an input Package object hash.
    // Present only after placement for SealedOutput. This grants no kernel custody.
    pub(super) output_hash: Option<[u8; 32]>,
}

#[derive(Debug)]
pub(super) struct CheckedImageLayout {
    // Move the checker's existing complete projection, never encode another archive.
    pub(super) projection: Vec<u8>,
    pub(super) windows: Vec<ImageWindow>,
    pub(super) bases: Vec<u64>,
    pub(super) startup_bytes: usize,
    pub(super) startup_region: Option<PlacedRegion>,
    pub(super) startup_hash: Option<[u8; 32]>,
    /// The one page-sized buffer reserved before Begin. It is reused first for
    /// placement hashing and then for each creator Fill; no second page cache is
    /// retained by the operation.
    pub(super) staging: Vec<u8>,
    pub(super) placed: bool,
}

impl CheckedImageLayout {
    pub(super) fn startup_pages(&self) -> u64 {
        self.startup_bytes.div_ceil(PAGE as usize) as u64
    }

    /// Materialize one page from the operation's immutable input, including its zero tail.
    pub(super) fn stage_startup_page(&mut self, data: &[u8], page: u64) -> Result<(), Error> {
        if data.len() != self.startup_bytes
            || self.staging.len() != PAGE as usize
            || page >= self.startup_pages()
        {
            return Err(Error::Input);
        }
        let offset = page as usize * PAGE as usize;
        let bytes = core::cmp::min(PAGE as usize, data.len() - offset);
        self.staging.fill(0);
        self.staging[..bytes].copy_from_slice(&data[offset..offset + bytes]);
        Ok(())
    }

    /// Finish all storage reservations and exact window counting before Begin.
    /// Two slots remain for independent StartupData and Stack windows. No RP is acquired.
    pub(super) fn prepare(
        plan: &NativeLoadPlan<'_>,
        projection: Vec<u8>,
        startup_data: &[u8],
        staging: Vec<u8>,
    ) -> Result<Self, Error> {
        if plan.members().is_empty() || plan.members().len() >= MAX_MAPPINGS - 1 {
            return Err(Error::Capacity);
        }
        let startup = shared::startup_abi::StartupDataView::parse(startup_data)
            .map_err(|_| Error::Input)?;
        if startup.header().environment != shared::startup_abi::StartupEnvironment::NoEnvironment {
            return Err(Error::Input);
        }
        let mut out = Self {
            projection,
            windows: Vec::new(),
            bases: Vec::new(),
            startup_bytes: startup_data.len(),
            startup_region: None,
            startup_hash: None,
            staging,
            placed: false,
        };
        out.windows
            .try_reserve_exact(MAX_MAPPINGS - 2)
            .map_err(|_| Error::Capacity)?;
        out.bases
            .try_reserve_exact(plan.members().len())
            .map_err(|_| Error::Capacity)?;
        out.bases.resize(plan.members().len(), 0);
        for (index, member) in plan.members().iter().enumerate() {
            let recipe = member.recipe();
            for segment in recipe.segments() {
                let mut page = segment.address / PAGE * PAGE;
                let end = round_up(
                    segment
                        .address
                        .checked_add(segment.memory_bytes)
                        .ok_or(Error::Input)?,
                )?;
                let file_end = if segment.file_bytes == 0 {
                    page
                } else {
                    round_up(
                        segment
                            .address
                            .checked_add(segment.file_bytes)
                            .ok_or(Error::Input)?,
                    )?
                };
                while page < end {
                    let flags = recipe.final_page_flags(page).ok_or(Error::Input)?;
                    let mut initialized = page < file_end;
                    let mut next = end;
                    let (relro_start, relro_end) = recipe.relro_pages();
                    // Jump between permission/content boundaries, not every BSS page.
                    for boundary in [file_end, relro_start, relro_end] {
                        if boundary > page {
                            next = core::cmp::min(next, boundary);
                        }
                    }
                    for relocation in member.relocations() {
                        let start = relocation.offset / PAGE * PAGE;
                        let stop = round_up(relocation.offset.checked_add(8).ok_or(Error::Input)?)?;
                        initialized |= page >= start && page < stop;
                        for boundary in [start, stop] {
                            if boundary > page {
                                next = core::cmp::min(next, boundary);
                            }
                        }
                    }
                    // Final readonly does not mean already initialized or sealed.
                    // SealedOutput always requires writes, including for zero-only pages.
                    let kind = if flags & 2 == 0 {
                        ImageKind::SealedOutput
                    } else if initialized {
                        ImageKind::PrivateImage
                    } else {
                        ImageKind::ZeroedPrivate
                    };
                    out.push(ImageWindow {
                        member: index as u16,
                        offset: page,
                        bytes: next - page,
                        flags,
                        kind,
                        output_hash: None,
                    })?;
                    page = next;
                }
            }
        }
        // Every initial LOAD page, StartupData and Stack needs a resident page. Reject a
        // physically impossible image before Begin or page-by-page hashing;
        // this is the existing kernel RP slot ceiling, not an admission or free-space grant.
        let pages = out.windows.iter().try_fold(out.startup_pages() + INITIAL_STACK_PAGES, |pages, window| {
            pages
                .checked_add(window.bytes / PAGE)
                .ok_or(Error::Capacity)
        })?;
        if pages > shared::boot_private_handoff::BOOT_PRIVATE_RESIDENT_PAGE_SLOTS as u64 {
            return Err(Error::Capacity);
        }
        Ok(out)
    }

    pub(super) fn push(&mut self, window: ImageWindow) -> Result<(), Error> {
        if let Some(last) = self.windows.last_mut() {
            if last.member == window.member
                && last.offset + last.bytes == window.offset
                && last.flags == window.flags
                && last.kind == window.kind
            {
                last.bytes = last.bytes.checked_add(window.bytes).ok_or(Error::Input)?;
                return Ok(());
            }
        }
        if self.windows.len() == MAX_MAPPINGS - 2 {
            return Err(Error::Capacity);
        }
        self.windows.push(window);
        Ok(())
    }

    /// Place the exact full closure, StartupData and Stack in one metadata registry. Kernel views
    /// remain unchanged until the later joint initial-layout transaction is implemented.
    pub(super) fn place(
        &mut self,
        plan: &NativeLoadPlan<'_>,
        generator: &LayoutGenerator,
        startup_data: &[u8],
    ) -> Result<PlacedRegion, Error> {
        if self.placed
            || self.bases.len() != plan.members().len()
            || self.staging.len() != PAGE as usize
            || startup_data.len() != self.startup_bytes
        {
            return Err(Error::Input);
        }
        let mut registry = VirtualLayoutRegistry::<MAX_MAPPINGS>::new();
        let mut rng = generator.rng();
        for (index, member) in plan.members().iter().enumerate() {
            let alignment = member
                .recipe()
                .segments()
                .iter()
                .map(|s| s.alignment)
                .max()
                .ok_or(Error::Input)?;
            let region = registry
                .place(
                    if index == 0 {
                        RegionKind::Code
                    } else {
                        RegionKind::Deps
                    },
                    member.recipe().image_bytes(),
                    alignment,
                    0,
                    0,
                    PAGE,
                    shared::boot_policy::SV39_USER_HALF_END,
                    &mut rng,
                )
                .map_err(|_| Error::Input)?;
            self.bases[index] = region.start();
        }
        let stack = registry
            .place(
                RegionKind::Stack,
                INITIAL_STACK_PAGES * PAGE,
                PAGE,
                PAGE,
                PAGE,
                PAGE,
                shared::boot_policy::SV39_USER_HALF_END,
                &mut rng,
            )
            .map_err(|_| Error::Input)?;
        let startup = registry
            .place(
                RegionKind::PrivateData,
                self.startup_pages() * PAGE,
                PAGE,
                0,
                0,
                PAGE,
                shared::boot_policy::SV39_USER_HALF_END,
                &mut rng,
            )
            .map_err(|_| Error::Input)?;
        let mut startup_hasher = blake3::Hasher::new();
        startup_hasher.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
        startup_hasher.update(&(self.startup_pages() * PAGE).to_le_bytes());
        for page in 0..self.startup_pages() {
            self.stage_startup_page(startup_data, page)?;
            startup_hasher.update(&self.staging);
        }
        self.startup_hash = Some(*startup_hasher.finalize().as_bytes());
        self.startup_region = Some(startup);
        // The original plan owns alignment, member overlap and overflow validation.
        let placement = plan.place(&self.bases).map_err(|_| Error::Input)?;
        // Reuse that one checked placement and the caller's single page for all
        // readonly windows, without a second placement or member-sized buffer.
        for window in &mut self.windows {
            if window.kind != ImageKind::SealedOutput {
                continue;
            }
            let mut hash = blake3::Hasher::new();
            hash.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
            hash.update(&window.bytes.to_le_bytes());
            for offset in (window.offset..window.offset + window.bytes).step_by(PAGE as usize) {
                placement
                    .materialize_page(window.member, offset, &mut self.staging)
                    .map_err(|_| Error::Input)?;
                hash.update(&self.staging);
            }
            window.output_hash = Some(*hash.finalize().as_bytes());
        }
        self.placed = true;
        Ok(stack)
    }
}

fn round_up(value: u64) -> Result<u64, Error> {
    value
        .checked_add(PAGE - 1)
        .map(|v| v / PAGE * PAGE)
        .ok_or(Error::Input)
}
