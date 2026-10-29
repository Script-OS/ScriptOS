//! MM-owned checked image geometry. This is metadata in the original operation,
//! not a kernel layout, an output object, a Source, or a mapping permit.
use super::*;
use crate::mm_ordinary_input::{Error, CheckedBulkWindow};
use shared::memory_security::MemorySecurityClass;
use shared::boot_policy::MAX_ORDINARY_BULK_WINDOW_PROFILES;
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
    pub(super) security_class: MemorySecurityClass,
    pub(super) kind: ImageKind,
    // Hash of final, whole-page output bytes; never an input Package object hash.
    // Present only after placement for SealedOutput. This grants no kernel custody.
    pub(super) output_hash: Option<[u8; 32]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ImageBulkWindow {
    pub(super) binding: CheckedBulkWindow,
    pub(super) window_slot: usize,
    pub(super) mapping_id: Option<u64>,
}

#[derive(Debug)]
pub(super) struct EnvironmentLayout{pub(super) view:shared::environment_service::View,pub(super) bytes:Vec<u8>,pub(super) region:Option<PlacedRegion>,pub(super) hash:Option<[u8;32]>}
#[derive(Debug)]
pub(super) struct CheckedImageLayout {
    // Move the checker's existing complete projection, never encode another archive.
    pub(super) projection: Vec<u8>,
    pub(super) windows: Vec<ImageWindow>,
    pub(super) bulk_windows: [Option<ImageBulkWindow>; MAX_ORDINARY_BULK_WINDOW_PROFILES],
    pub(super) memory_profile: Option<shared::boot_policy::MachineOrdinaryMemoryPolicyProfile>,
    pub(super) checked_source: shared::caller_source::CallerSource,
    pub(super) bases: Vec<u64>,
    pub(super) startup_bytes: usize,
    pub(super) startup_data:Vec<u8>,
    pub(super) environment:Option<EnvironmentLayout>,
    pub(super) startup_region: Option<PlacedRegion>,
    pub(super) startup_hash: Option<[u8; 32]>,
    /// The one page-sized buffer reserved before Begin. It is reused first for
    /// placement hashing and then for each creator Fill; no second page cache is
    /// retained by the operation.
    pub(super) staging: Vec<u8>,
    pub(super) placed: bool,
    pub(super) memory_limits: shared::resource_policy::MemoryPageLimits,
    pub(super) initial_regions: [Option<PlacedRegion>; MAX_MAPPINGS],
}

impl CheckedImageLayout {
    pub(super) fn environment_pages(&self)->u64{u64::from(self.environment.is_some())}
    pub(super) fn stage_environment_page(&mut self)->Result<(),Error>{let env=self.environment.as_ref().ok_or(Error::Input)?;if self.staging.len()!=PAGE as usize{return Err(Error::Input);}self.staging.fill(0);self.staging[..env.bytes.len()].copy_from_slice(&env.bytes);Ok(())}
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
        let data=if self.startup_data.is_empty(){data}else{&self.startup_data};
        let offset = page as usize * PAGE as usize;
        let bytes = core::cmp::min(PAGE as usize, data.len() - offset);
        self.staging.fill(0);
        self.staging[..bytes].copy_from_slice(&data[offset..offset + bytes]);
        Ok(())
    }

    /// Finish all storage reservations and exact window counting before Begin.
    /// Reserve independent StartupData, Stack and optional EnvBlock slots before any RP.
    pub(super) fn prepare(
        plan: &NativeLoadPlan<'_>,
        projection: Vec<u8>,
        startup_data: &[u8],
        environment:Option<(shared::environment_service::View,&[u8])>,
        staging: Vec<u8>,
        memory_limits: shared::resource_policy::MemoryPageLimits,
        bulk_bindings: [Option<CheckedBulkWindow>; MAX_ORDINARY_BULK_WINDOW_PROFILES],
        memory_profile: Option<shared::boot_policy::MachineOrdinaryMemoryPolicyProfile>,
        checked_source: shared::caller_source::CallerSource,
    ) -> Result<Self, Error> {
        if plan.members().is_empty() || plan.members().len() >= MAX_MAPPINGS - 1 {
            return Err(Error::Capacity);
        }
        let startup = shared::startup_abi::StartupDataView::parse(startup_data)
            .map_err(|_| Error::Input)?;
        match(startup.header().environment,environment){
            (shared::startup_abi::StartupEnvironment::NoEnvironment,None)=>{},
            (shared::startup_abi::StartupEnvironment::EnvBlock{bytes,abi_revision:1,env_revision,view_digest,..},Some((view,block)))if bytes as usize==block.len()&&view.revision==env_revision&&view.object==view_digest=>{shared::environment_service::check_block(view,block).map_err(|_|Error::Input)?;},
            _=>return Err(Error::Input),
        }
        if environment.is_some()&&plan.members().len()>=MAX_MAPPINGS-2{return Err(Error::Capacity);}
        let environment=if let Some((view,bytes))=environment{let mut data=Vec::new();data.try_reserve_exact(bytes.len()).map_err(|_|Error::Capacity)?;data.extend_from_slice(bytes);Some(EnvironmentLayout{view,bytes:data,region:None,hash:None})}else{None};
        if bulk_bindings.iter().flatten().any(|binding| {
            if !binding.policy.is_well_formed() {
                return true;
            }
            match binding.policy.backing {
                shared::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage { member, .. } =>
                    usize::from(member) >= plan.members().len(),
                shared::boot_policy::MachineOrdinaryBulkWindowBacking::CommittedAnonymous => false,
            }
        }) || memory_profile.is_some_and(|profile| !profile.is_well_formed()
            || usize::from(profile.image_member) >= plan.members().len()) {
            return Err(Error::Input);
        }
        let mut out = Self {
            projection,
            windows: Vec::new(),
            bulk_windows: core::array::from_fn(|index| bulk_bindings[index].map(|binding| ImageBulkWindow { binding, window_slot: usize::MAX, mapping_id: None })),
            memory_profile,
            checked_source,
            bases: Vec::new(),
            startup_bytes: startup_data.len(),startup_data:Vec::new(),environment,
            startup_region: None,
            startup_hash: None,
            staging,
            placed: false,
            memory_limits,
            initial_regions: [None; MAX_MAPPINGS],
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
                    for binding in bulk_bindings.iter().flatten() {
                        let shared::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage { member, offset } = binding.policy.backing else { continue };
                        if usize::from(member) != index { continue; }
                        let bulk_end = offset.checked_add(PAGE).ok_or(Error::Input)?;
                        for boundary in [offset, bulk_end] {
                            if boundary > page { next = core::cmp::min(next, boundary); }
                        }
                    }
                    let mut security_class = MemorySecurityClass::Ordinary;
                    if let Some(profile) = memory_profile.filter(|profile| usize::from(profile.image_member) == index) {
                        let image_end = profile.image_offset.checked_add(u64::from(profile.image_page_count) * PAGE)
                            .ok_or(Error::Input)?;
                        for boundary in [profile.image_offset, image_end] {
                            if boundary > page { next = core::cmp::min(next, boundary); }
                        }
                        if page >= profile.image_offset && page < image_end { security_class = profile.image_security_class; }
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
                    if kind == ImageKind::SealedOutput && security_class != MemorySecurityClass::Ordinary { return Err(Error::Input); }
                    out.push(ImageWindow {
                        member: index as u16,
                        offset: page,
                        bytes: next - page,
                        flags,
                        security_class,
                        kind,
                        output_hash: None,
                    })?;
                    page = next;
                }
            }
        }
        if let Some(profile) = memory_profile {
            let covered = out.windows.iter().filter(|window| window.member == profile.image_member
                && window.offset >= profile.image_offset
                && window.offset < profile.image_offset + u64::from(profile.image_page_count) * PAGE)
                .map(|window| window.bytes).sum::<u64>();
            if covered != u64::from(profile.image_page_count) * PAGE {
                return Err(Error::Input);
            }
        }
        for (index, binding) in bulk_bindings.iter().copied().enumerate().filter_map(|(index, binding)| binding.map(|binding| (index, binding))) {
            let profile = binding.policy;
            let shared::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage { member, offset } = profile.backing else {
                // The caller's authenticated committed anonymous page is selected after Move,
                // when the live Process and its exact reservation are available.
                continue;
            };
            let mut matched = None;
            for (slot, window) in out.windows.iter().copied().enumerate() {
                if window.member != member || window.offset != offset { continue; }
                if matched.replace(slot).is_some() || window.bytes != PAGE || window.flags != 6
                    || window.kind != ImageKind::ZeroedPrivate || window.security_class != profile.security_class {
                    return Err(Error::Input);
                }
            }
            let window_slot = matched.ok_or(Error::Input)?;
            out.bulk_windows[index] = Some(ImageBulkWindow { binding, window_slot, mapping_id: None });
        }
        // Every initial LOAD page, StartupData and Stack needs a resident page. Reject a
        // physically impossible image before Begin or page-by-page hashing;
        // this is the existing kernel RP slot ceiling, not an admission or free-space grant.
        let pages = out.windows.iter().try_fold(out.startup_pages() + out.environment_pages() + INITIAL_STACK_PAGES, |pages, window| {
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
        let is_bulk_window = |candidate: ImageWindow| {
            self.bulk_windows.iter().flatten().any(|bulk| {
                matches!(bulk.binding.policy.backing,
                    shared::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage { member, offset }
                        if candidate.member == member && candidate.offset == offset && candidate.bytes == PAGE)
            })
        };
        if let Some(last) = self.windows.last_mut() {
            if !is_bulk_window(*last)
                && !is_bulk_window(window)
                && last.member == window.member
                && last.offset + last.bytes == window.offset
                && last.flags == window.flags
                && last.security_class == window.security_class
                && last.kind == window.kind
            {
                last.bytes = last.bytes.checked_add(window.bytes).ok_or(Error::Input)?;
                return Ok(());
            }
        }
        if self.windows.len() == MAX_MAPPINGS - 2-usize::from(self.environment.is_some()) {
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
                    ORDINARY_LAYOUT_START,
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
                ORDINARY_LAYOUT_START,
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
                ORDINARY_LAYOUT_START,
                shared::boot_policy::SV39_USER_HALF_END,
                &mut rng,
            )
            .map_err(|_| Error::Input)?;
        if let Some(env)=self.environment.as_mut(){
            let region=registry.place(RegionKind::PrivateData,PAGE,PAGE,0,0,ORDINARY_LAYOUT_START,shared::boot_policy::SV39_USER_HALF_END,&mut rng).map_err(|_|Error::Input)?;
            env.region=Some(region);
            self.staging.fill(0);self.staging[..env.bytes.len()].copy_from_slice(&env.bytes);
            let mut hash=blake3::Hasher::new();hash.update(shared::package_manifest::OBJECT_HASH_DOMAIN);hash.update(&PAGE.to_le_bytes());hash.update(&self.staging);env.hash=Some(*hash.finalize().as_bytes());
            self.startup_data.try_reserve_exact(startup_data.len()).map_err(|_|Error::Capacity)?;self.startup_data.extend_from_slice(startup_data);self.startup_data[56..64].copy_from_slice(&region.start().to_le_bytes());
        }
        let mut startup_hasher = blake3::Hasher::new();
        startup_hasher.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
        startup_hasher.update(&(self.startup_pages() * PAGE).to_le_bytes());
        for page in 0..self.startup_pages() {
            self.stage_startup_page(startup_data, page)?;
            startup_hasher.update(&self.staging);
        }
        self.startup_hash = Some(*startup_hasher.finalize().as_bytes());
        self.startup_region = Some(startup);
        for (slot, region) in self.initial_regions.iter_mut().zip(registry.regions()) {
            *slot = Some(region);
        }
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
