//! Formal SoS kernel bootstrap entry validation and one-shot Sv39 root construction.
//!
//! This module is a consumer of the D123/D126 machine contract, not a placement or memory
//! authority. HiveBase has already materialized every guest page coordinate and retains the backing owner. The SoS
//! kernel independently validates the private source, canonical plan, entry state and machine
//! windows, then uses only the plan-owned zeroed page-table arena to build the bootstrap root.
//! Kernel/source mappings are identity-mapped; control transport uses supervisor aliases.
//! Ordinary AddressSpace roots inherit only the sealed supervisor branch, never the source branch.

use shared::boot_bundle::{BootBundleAuthenticityReceipt, BootBundleError};
use shared::boot_kernel::{
    kernel_bootstrap_binding_digest, KernelBootstrapEntryRegisters, KernelBootstrapMappingKind,
    KernelBootstrapPlacementProfile, KernelBootstrapPlanError, KernelBootstrapPlanView,
    KERNEL_BOOTSTRAP_ENTRY_VSSTATUS, KERNEL_BOOTSTRAP_IDENTITY_ADDRESS_END,
    KERNEL_BOOTSTRAP_MAX_MAPPINGS, KERNEL_BOOTSTRAP_PLACEMENT_GROUPS, KERNEL_PAGE_BYTES,
};
use shared::boot_policy::BootServiceSetPolicyProfile;
use shared::boot_private_handoff::{
    BootPrivateHandoffError, BootPrivateHandoffPage, HandoffOperation, HandoffOwner, HandoffStatus,
    BOOT_PRIVATE_CONTROL_MAPPED_BYTES, BOOT_PRIVATE_CONTROL_VIRTUAL_BASE,
    BOOT_PRIVATE_CONTROL_WINDOW_BASE, BOOT_PRIVATE_CONTROL_WRITABLE_BYTES,
    BOOT_PRIVATE_HANDOFF_PAGE_BYTES, BOOT_PRIVATE_SOURCE_WINDOW_BASE,
    BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES,
};
#[cfg(test)]
use shared::boot_private_handoff::{BOOT_PRIVATE_DMA_CONTROL_BASE, BOOT_PRIVATE_DMA_CONTROL_BYTES};
use shared::boot_root::RootImagePlanView;

use crate::boot_generation::{
    verify_authenticated_boot_bundle, AuthenticatedBootBundle, BootGenerationVerificationError,
    BootRootPolicy, ManifestBootRootPolicy,
};

const MAX_BOOTSTRAP_RANGES: usize =
    KERNEL_BOOTSTRAP_MAX_MAPPINGS as usize + 2 + cfg!(feature = "c4-memory-import") as usize;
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
const SUPERVISOR_BRANCH_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootstrapSupervisorBranch v1\0";
const SUPERVISOR_L2_SLOT: usize = 1;
const SV39_PPN_MASK: u64 = ((1u64 << 44) - 1) << 10;
const FORMAL_RELA_BYTES: u64 = 24;
const FORMAL_RELA_MAX_ENTRIES: u64 = 4096;
const R_RISCV_RELATIVE: u64 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormalBootstrapError {
    InvalidEntryRegisters,
    NotVsBare,
    InterruptStateNotQuiescent,
    TrapStateNotQuiescent,
    Handoff(BootPrivateHandoffError),
    WrongHandoffState,
    MachinePolicyMismatch,
    InvalidCompiledInput,
    LocalSourceIdentityMismatch,
    LocalRootPolicyMismatch,
    LocalKernelBuildMismatch,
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

/// Immutable facts selected by the kernel binary before its ELF is built.
///
/// M1 deliberately has no final kernel revision, peer identity, or full machine digest: those
/// are approved by HiveBase after both actual ELFs exist. This input is neither that approval
/// nor a source loan. An actual PrivateSourcePresented consumer reuses the original authenticated
/// bootstrap planner after HiveBase has approved and published its local source.
#[derive(Clone, Copy, Debug)]
pub enum FormalKernelBootInput<'profile> {
    SingleKernel {
        trust_policy_epoch: u64,
        roots: BootServiceSetPolicyProfile<'profile>,
        machine_policy_digest: [u8; 32],
        placement: KernelBootstrapPlacementProfile,
    },
    M1Local {
        trust_policy_epoch: u64,
        system: bool,
        roots: BootServiceSetPolicyProfile<'profile>,
        placement: KernelBootstrapPlacementProfile,
        stack_bytes: u64,
        page_table_bytes: u64,
    },
}

impl<'profile> FormalKernelBootInput<'profile> {
    pub fn root_policy(self) -> Result<ManifestBootRootPolicy<'profile>, FormalBootstrapError> {
        let (epoch, roots, m1_system) = match self {
            Self::SingleKernel {
                trust_policy_epoch,
                roots,
                machine_policy_digest,
                ..
            } => {
                if machine_policy_digest == [0; 32] {
                    return Err(FormalBootstrapError::InvalidCompiledInput);
                }
                (trust_policy_epoch, roots, None)
            }
            Self::M1Local {
                trust_policy_epoch,
                system,
                roots,
                placement,
                stack_bytes,
                page_table_bytes,
            } => {
                let windows = placement.windows();
                if stack_bytes == 0
                    || stack_bytes % KERNEL_PAGE_BYTES != 0
                    || page_table_bytes == 0
                    || page_table_bytes % KERNEL_PAGE_BYTES != 0
                    || page_table_bytes / KERNEL_PAGE_BYTES > MAX_BOOTSTRAP_PAGE_TABLE_PAGES as u64
                    || stack_bytes
                        .checked_add(2 * KERNEL_PAGE_BYTES)
                        .is_none_or(|bytes| bytes > windows[1].end() - windows[1].start())
                    || page_table_bytes > windows[2].end() - windows[2].start()
                {
                    return Err(FormalBootstrapError::InvalidCompiledInput);
                }
                (trust_policy_epoch, roots, Some(system))
            }
        };
        match m1_system {
            Some(system) => ManifestBootRootPolicy::new_m1(epoch, system, roots),
            None => ManifestBootRootPolicy::new(epoch, roots),
        }
        .ok_or(FormalBootstrapError::InvalidCompiledInput)
    }

    /// Validate the immutable control snapshot before exposing its source window.
    pub fn check_presented(self, page: BootPrivateHandoffPage) -> Result<(), FormalBootstrapError> {
        if !crate::boot_runtime::is_canonical_source_presented(page) {
            return Err(FormalBootstrapError::WrongHandoffState);
        }
        self.root_policy()?;
        let epoch = match self {
            Self::SingleKernel {
                trust_policy_epoch, ..
            }
            | Self::M1Local {
                trust_policy_epoch, ..
            } => trust_policy_epoch,
        };
        if page.trust_policy_epoch() != epoch {
            return Err(FormalBootstrapError::MachinePolicyMismatch);
        }
        match self {
            Self::SingleKernel { .. } if page.m1_local_source().is_some() => {
                Err(FormalBootstrapError::WrongHandoffState)
            }
            Self::SingleKernel { .. } => Ok(()),
            Self::M1Local { system, roots, .. } => {
                let identity = page
                    .m1_local_source()
                    .ok_or(FormalBootstrapError::LocalSourceIdentityMismatch)?;
                if identity.is_system() != system
                    || identity.workspace_id() != roots.root(0).unwrap().system_workspace_id
                {
                    return Err(FormalBootstrapError::LocalSourceIdentityMismatch);
                }
                Ok(())
            }
        }
    }

    pub fn prepare<'source>(
        self,
        source_bytes: &'source [u8],
        control_page: &[u8],
        state: FormalBootstrapMachineState,
    ) -> Result<PreparedFormalBootstrap<'source>, FormalBootstrapError> {
        if control_page.len() != BOOT_PRIVATE_HANDOFF_PAGE_BYTES {
            return Err(FormalBootstrapError::Handoff(
                BootPrivateHandoffError::InvalidPageBytes,
            ));
        }
        let page = BootPrivateHandoffPage::parse_digest_verified(control_page)?.page();
        self.check_presented(page)?;
        match self {
            Self::SingleKernel {
                machine_policy_digest,
                placement,
                ..
            } => prepare_formal_bootstrap(
                source_bytes,
                control_page,
                state,
                machine_policy_digest,
                placement,
            ),
            Self::M1Local {
                roots,
                placement,
                stack_bytes,
                page_table_bytes,
                ..
            } => {
                let decision_vhart = validate_bootstrap_machine_state(state)?;
                if page.source_window_bytes() > BOOT_PRIVATE_SOURCE_WINDOW_CEILING_BYTES
                    || page.source_window_bytes() < page.bundle_bytes()
                    || page.source_window_bytes() % KERNEL_PAGE_BYTES != 0
                {
                    return Err(FormalBootstrapError::InvalidSourceWindow);
                }
                if u64::try_from(source_bytes.len()).ok() != Some(page.bundle_bytes()) {
                    return Err(FormalBootstrapError::SourceLengthMismatch);
                }
                let authenticity = BootBundleAuthenticityReceipt::from_m1_local(
                    page.m1_local_source()
                        .ok_or(FormalBootstrapError::LocalSourceIdentityMismatch)?,
                    page.trust_policy_epoch(),
                    page.generation_sequence(),
                )
                .ok_or(FormalBootstrapError::LocalSourceIdentityMismatch)?;
                let authenticated = verify_authenticated_boot_bundle(source_bytes, authenticity)
                    .map_err(FormalBootstrapError::Bundle)?;
                let bundle = authenticated.view();
                let plan_index = roots.roots().len() * 4;
                if bundle.header().object_count as usize != plan_index + 2
                    || bundle.kernel_bootstrap_plan_object_index()? != plan_index
                    || bundle.kernel_image_bytes_object_index()? != plan_index + 1
                    || !self.root_policy()?.allows_root_set(bundle)
                {
                    return Err(FormalBootstrapError::LocalRootPolicyMismatch);
                }
                for index in 0..roots.roots().len() {
                    let root = bundle.root(index)?;
                    if root.root_image_plan_object as usize != index * 4
                        || root.execution_context_object as usize != index * 4 + 1
                        || root.initial_handle_plan_object as usize != index * 4 + 2
                        || RootImagePlanView::parse(bundle.object_bytes(index * 4)?)
                            .map_err(|_| FormalBootstrapError::LocalRootPolicyMismatch)?
                            .header()
                            .root_image_bytes_object as usize
                            != index * 4 + 3
                    {
                        return Err(FormalBootstrapError::LocalRootPolicyMismatch);
                    }
                }
                // The original authenticator has already hashed every actual object byte and
                // checked the whole local source against its retained private identity.
                let plan = KernelBootstrapPlanView::parse(bundle.object_bytes(plan_index)?)?;
                let header = plan.header();
                if plan
                    .mapping(header.stack_mapping_index as usize)?
                    .memory_bytes
                    != stack_bytes
                    || plan
                        .mapping(header.page_table_mapping_index as usize)?
                        .memory_bytes
                        != page_table_bytes
                {
                    return Err(FormalBootstrapError::LocalKernelBuildMismatch);
                }
                // HiveBase published this exact local source through its approved route and
                // retained loan. Continue through the original validated page-table transaction.
                prepare_authenticated_formal_bootstrap(
                    authenticated,
                    page,
                    state,
                    placement,
                    decision_vhart,
                )
            }
        }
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
    gpa_start: u64,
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
#[derive(Debug)]
pub struct PreparedFormalBootstrap<'source> {
    authenticated: AuthenticatedBootBundle<'source>,
    kernel_binding_digest: [u8; 32],
    group_bases: [u64; KERNEL_BOOTSTRAP_PLACEMENT_GROUPS as usize],
    decision_vhart: u8,
    ranges: [Option<BootstrapMappingRange>; MAX_BOOTSTRAP_RANGES],
    range_count: usize,
    page_table_base: u64,
    page_table_bytes: u64,
    required_table_pages: usize,
}

/// Non-authoritative execution fact for the root just built in HiveBase-owned backing.
#[derive(Debug, PartialEq, Eq)]
pub struct BootstrapVsRootReceipt {
    root_gpa: u64,
    vsatp: u64,
    used_table_pages: u32,
    arena_bytes: u64,
    table_digest: [u8; 32],
    kernel_binding_digest: [u8; 32],
    group_bases: [u64; KERNEL_BOOTSTRAP_PLACEMENT_GROUPS as usize],
    decision_vhart: u8,
    supervisor_branch: BootstrapSupervisorBranchSeal,
}

/// One kernel-incarnation-only view of the bootstrap root's fixed supervisor subtree.
///
/// This is neither a Handle nor an owner of the table arena.  The arena remains bootstrap
/// backing for the whole kernel incarnation; a VM root may only copy the exact L2 entry after
/// validating this sealed projection.
#[derive(Debug, PartialEq, Eq)]
pub struct BootstrapSupervisorBranchSeal {
    root_gpa: u64,
    arena_gpa: u64,
    arena_bytes: u64,
    used_table_pages: u32,
    l2_slot: u16,
    root_entry: u64,
    kernel_binding_digest: [u8; 32],
    branch_digest: [u8; 32],
}

impl BootstrapSupervisorBranchSeal {
    pub(crate) const fn l2_slot(&self) -> usize {
        self.l2_slot as usize
    }

    pub(crate) const fn root_entry(&self) -> u64 {
        self.root_entry
    }

    /// Prove that every page in a kernel-private range is covered by this exact external
    /// supervisor branch with the requested permissions.  The range is deliberately checked
    /// against the sealed arena itself; callers cannot substitute a root, slot, or backing view.
    pub(crate) fn verify_range(
        &self,
        start: u64,
        bytes: u64,
        read: bool,
        write: bool,
        execute: bool,
    ) -> bool {
        if bytes == 0 {
            return false;
        }
        let end = match start.checked_add(bytes) {
            Some(end) if end > start => end,
            _ => return false,
        };
        let canonical = |va: u64| {
            let upper = va >> 39;
            if (va >> 38) & 1 == 0 {
                upper == 0
            } else {
                upper == (1 << 25) - 1
            }
        };
        let last_byte = end - 1;
        if !canonical(start)
            || !canonical(last_byte)
            || ((start >> 38) & 1) != ((last_byte >> 38) & 1)
        {
            return false;
        }
        let first = start & !(KERNEL_PAGE_BYTES - 1);
        let last = last_byte & !(KERNEL_PAGE_BYTES - 1);
        let words = match usize::try_from(self.arena_bytes / 8) {
            Ok(words) if self.arena_bytes != 0 && self.arena_bytes % KERNEL_PAGE_BYTES == 0 => {
                words
            }
            _ => return false,
        };
        // SAFETY: bootstrap construction and one-shot VM adoption validate this kernel-owned
        // arena. No runtime API can mutate the external subtree or replace its backing;
        // this read-only permission walk never returns an arena address to its caller.
        let arena = unsafe { core::slice::from_raw_parts(self.arena_gpa as *const u64, words) };
        let expected = (if read { PTE_R } else { 0 })
            | (if write { PTE_W } else { 0 })
            | (if execute { PTE_X } else { 0 });
        let mut va = first;
        loop {
            let l2 = ((va >> 30) & 0x1ff) as usize;
            if l2 != self.l2_slot() {
                return false;
            }
            let l1_entry = arena[l2];
            let l1 = match branch_table_index(l1_entry, self.arena_gpa, self.used_table_pages) {
                Some(index) => index,
                None => return false,
            };
            let l1_slot = ((va >> 21) & 0x1ff) as usize;
            let l0_entry = arena[l1 * 512 + l1_slot];
            let l0 = match branch_table_index(l0_entry, self.arena_gpa, self.used_table_pages) {
                Some(index) => index,
                None => return false,
            };
            let pte = arena[l0 * 512 + ((va >> 12) & 0x1ff) as usize];
            if (pte & (PTE_V | PTE_R | PTE_W | PTE_X)) != (PTE_V | expected)
                || pte & PTE_U != 0
                || (pte & PTE_W != 0 && pte & PTE_X != 0)
            {
                return false;
            }
            if va == last {
                return true;
            }
            va = match va.checked_add(KERNEL_PAGE_BYTES) {
                Some(next) => next,
                None => return false,
            };
        }
    }

    /// Validate the bootstrap-to-VM ownership handoff once, before any local root exists.
    pub(crate) fn verify_for_adoption(&self) -> bool {
        let Ok(words) = usize::try_from(self.arena_bytes / 8) else {
            return false;
        };
        if self.arena_bytes == 0
            || self.arena_bytes % KERNEL_PAGE_BYTES != 0
            || self.arena_gpa % KERNEL_PAGE_BYTES != 0
            || self.root_gpa != self.arena_gpa
            || words == 0
        {
            return false;
        }
        // SAFETY: only a seal created from the formal bootstrap's identity-mapped,
        // kernel-incarnation-owned arena reaches this method.  No VU/MM API can construct a
        // seal or choose this address; callers use this solely for fail-closed revalidation.
        let arena = unsafe { core::slice::from_raw_parts(self.arena_gpa as *const u64, words) };
        supervisor_branch_digest(
            self.root_gpa,
            self.arena_gpa,
            self.arena_bytes,
            self.used_table_pages,
            self.l2_slot as usize,
            self.root_entry,
            self.kernel_binding_digest,
            arena,
        )
        .is_some_and(|digest| digest == self.branch_digest)
    }

    #[cfg(test)]
    pub(crate) fn from_test_arena(arena: &[u64], used_table_pages: u32, root_entry: u64) -> Self {
        let arena_gpa = arena.as_ptr() as u64;
        let arena_bytes = (arena.len() * core::mem::size_of::<u64>()) as u64;
        let kernel_binding_digest = [0x5a; 32];
        let branch_digest = supervisor_branch_digest(
            arena_gpa,
            arena_gpa,
            arena_bytes,
            used_table_pages,
            SUPERVISOR_L2_SLOT,
            root_entry,
            kernel_binding_digest,
            arena,
        )
        .expect("test arena must form an exact supervisor branch");
        Self {
            root_gpa: arena_gpa,
            arena_gpa,
            arena_bytes,
            used_table_pages,
            l2_slot: SUPERVISOR_L2_SLOT as u16,
            root_entry,
            kernel_binding_digest,
            branch_digest,
        }
    }
}

impl BootstrapVsRootReceipt {
    pub const fn root_gpa(&self) -> u64 {
        self.root_gpa
    }

    pub const fn vsatp(&self) -> u64 {
        self.vsatp
    }

    pub const fn used_table_pages(&self) -> u32 {
        self.used_table_pages
    }

    pub const fn arena_bytes(&self) -> u64 {
        self.arena_bytes
    }

    pub const fn table_digest(&self) -> [u8; 32] {
        self.table_digest
    }

    pub const fn kernel_binding_digest(&self) -> [u8; 32] {
        self.kernel_binding_digest
    }

    pub const fn group_bases(&self) -> [u64; KERNEL_BOOTSTRAP_PLACEMENT_GROUPS as usize] {
        self.group_bases
    }

    pub const fn decision_vhart(&self) -> u8 {
        self.decision_vhart
    }

    fn into_supervisor_branch_seal(self) -> BootstrapSupervisorBranchSeal {
        self.supervisor_branch
    }
}

/// Linear proof that the entry assembly validated and applied the complete sealed RELA table,
/// and that Rust observed every target containing the expected load-base-relative value.
///
/// The wrapper deliberately carries no new digest: the existing kernel binding and exact image
/// group base uniquely determine every `R_RISCV_RELATIVE` result. Its private constructor keeps
/// the proof sequence local to this module.
#[derive(Debug)]
pub struct RelocatedBootstrapReceipt(BootstrapVsRootReceipt);

impl RelocatedBootstrapReceipt {
    pub const fn root_gpa(&self) -> u64 {
        self.0.root_gpa()
    }

    pub const fn vsatp(&self) -> u64 {
        self.0.vsatp()
    }

    pub const fn used_table_pages(&self) -> u32 {
        self.0.used_table_pages()
    }

    pub const fn arena_bytes(&self) -> u64 {
        self.0.arena_bytes()
    }

    pub const fn table_digest(&self) -> [u8; 32] {
        self.0.table_digest()
    }

    pub const fn kernel_binding_digest(&self) -> [u8; 32] {
        self.0.kernel_binding_digest()
    }

    pub const fn group_bases(&self) -> [u64; KERNEL_BOOTSTRAP_PLACEMENT_GROUPS as usize] {
        self.0.group_bases()
    }

    pub const fn decision_vhart(&self) -> u8 {
        self.0.decision_vhart()
    }

    pub(crate) fn into_supervisor_branch_seal(self) -> BootstrapSupervisorBranchSeal {
        self.0.into_supervisor_branch_seal()
    }

    #[cfg(all(
        any(feature = "formal-c3", feature = "formal-m1"),
        target_arch = "riscv64"
    ))]
    fn new(receipt: BootstrapVsRootReceipt) -> Self {
        Self(receipt)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FormalRelocation {
    offset: u64,
    info: u64,
    addend: u64,
}

fn validate_relocation_record(
    relocation: FormalRelocation,
    previous_offset: Option<u64>,
    got_start: u64,
    got_end: u64,
    data_start: u64,
    data_end: u64,
    image_start: u64,
    image_end: u64,
    base: u64,
) -> Option<(u64, u64)> {
    if relocation.info >> 32 != 0
        || relocation.info & u32::MAX as u64 != R_RISCV_RELATIVE
        || relocation.offset & 7 != 0
        || previous_offset.is_some_and(|previous| relocation.offset <= previous)
        || relocation.addend < image_start
        || relocation.addend >= image_end
    {
        return None;
    }
    let target_in_got = relocation.offset > got_start
        && relocation
            .offset
            .checked_add(8)
            .is_some_and(|end| end <= got_end);
    let target_in_data = relocation.offset >= data_start
        && relocation
            .offset
            .checked_add(8)
            .is_some_and(|end| end <= data_end);
    if !target_in_got && !target_in_data {
        return None;
    }
    let target = base.checked_add(relocation.offset)?;
    let expected = base.checked_add(relocation.addend)?;
    Some((target, expected))
}

fn branch_table_index(entry: u64, arena_gpa: u64, used_table_pages: u32) -> Option<usize> {
    if entry & !SV39_PPN_MASK != PTE_V {
        return None;
    }
    let table_gpa = (entry >> 10).checked_mul(KERNEL_PAGE_BYTES)?;
    let offset = table_gpa.checked_sub(arena_gpa)?;
    if offset % KERNEL_PAGE_BYTES != 0 {
        return None;
    }
    let index = usize::try_from(offset / KERNEL_PAGE_BYTES).ok()?;
    if index == 0 || index >= used_table_pages as usize {
        return None;
    }
    Some(index)
}

/// Hash the same little-endian entry sequence without one tiny update per PTE.
/// This changes neither the authenticated bytes nor the live structural checks.
fn hash_supervisor_table_entries(hasher: &mut blake3::Hasher, entries: &[u64]) {
    #[cfg(target_endian = "little")]
    {
        // SAFETY: u64 has no padding and every byte is initialized. On little-endian
        // targets its representation is exactly the previous to_le_bytes sequence;
        // the byte view shares the original immutable borrow and cannot outlive it.
        let bytes = unsafe {
            core::slice::from_raw_parts(entries.as_ptr().cast::<u8>(), core::mem::size_of_val(entries))
        };
        hasher.update(bytes);
    }
    #[cfg(target_endian = "big")]
    for entry in entries {
        hasher.update(&entry.to_le_bytes());
    }
}

fn supervisor_branch_digest(
    root_gpa: u64,
    arena_gpa: u64,
    arena_bytes: u64,
    used_table_pages: u32,
    l2_slot: usize,
    root_entry: u64,
    kernel_binding_digest: [u8; 32],
    arena: &[u64],
) -> Option<[u8; 32]> {
    if l2_slot != SUPERVISOR_L2_SLOT
        || root_gpa != arena_gpa
        || arena_gpa % KERNEL_PAGE_BYTES != 0
        || arena_bytes == 0
        || arena_bytes % KERNEL_PAGE_BYTES != 0
        || arena_bytes / 8 != arena.len() as u64
        || used_table_pages == 0
        || used_table_pages as u64 > arena_bytes / KERNEL_PAGE_BYTES
        || used_table_pages as usize * 512 > arena.len()
        || arena.get(l2_slot).copied()? != root_entry
    {
        return None;
    }
    let l1 = branch_table_index(root_entry, arena_gpa, used_table_pages)?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(SUPERVISOR_BRANCH_DIGEST_DOMAIN);
    hasher.update(&root_gpa.to_le_bytes());
    hasher.update(&arena_gpa.to_le_bytes());
    hasher.update(&arena_bytes.to_le_bytes());
    hasher.update(&used_table_pages.to_le_bytes());
    hasher.update(&(l2_slot as u64).to_le_bytes());
    hasher.update(&root_entry.to_le_bytes());
    hasher.update(&kernel_binding_digest);
    hasher.update(&1u8.to_le_bytes());
    hasher.update(&((l2_slot as u64) << 30).to_le_bytes());
    let l1_gpa = arena_gpa.checked_add((l1 as u64).checked_mul(KERNEL_PAGE_BYTES)?)?;
    hasher.update(&l1_gpa.to_le_bytes());
    hash_supervisor_table_entries(&mut hasher, &arena[l1 * 512..(l1 + 1) * 512]);
    for l1_slot in 0..512usize {
        let entry = arena[l1 * 512 + l1_slot];
        if entry == 0 {
            continue;
        }
        let l0 = branch_table_index(entry, arena_gpa, used_table_pages)?;
        if l0 == l1 {
            return None;
        }
        for prior in 0..l1_slot {
            let prior_entry = arena[l1 * 512 + prior];
            if prior_entry != 0
                && branch_table_index(prior_entry, arena_gpa, used_table_pages)? == l0
            {
                return None;
            }
        }
        hasher.update(&0u8.to_le_bytes());
        hasher.update(&(((l2_slot as u64) << 30) | ((l1_slot as u64) << 21)).to_le_bytes());
        let l0_gpa = arena_gpa.checked_add((l0 as u64).checked_mul(KERNEL_PAGE_BYTES)?)?;
        hasher.update(&l0_gpa.to_le_bytes());
        hash_supervisor_table_entries(&mut hasher, &arena[l0 * 512..(l0 + 1) * 512]);
        for leaf in &arena[l0 * 512..(l0 + 1) * 512] {
            if *leaf == 0 {
                continue;
            }
            if leaf & !SV39_PPN_MASK & !(PTE_V | PTE_R | PTE_W | PTE_X | PTE_U | PTE_A | PTE_D) != 0
                || leaf & PTE_V == 0
                || leaf & (PTE_R | PTE_W | PTE_X) == 0
                || leaf & PTE_U != 0
                || leaf & PTE_W != 0 && leaf & PTE_R == 0
                || leaf & PTE_W != 0 && leaf & PTE_X != 0
            {
                return None;
            }
        }
    }
    Some(*hasher.finalize().as_bytes())
}

fn relocation_span_within_live_image(
    rela_start: u64,
    rela_end: u64,
    image_start: u64,
    image_end: u64,
) -> bool {
    rela_start <= rela_end && image_start <= rela_start && rela_end <= image_end
}

fn live_image_offset(symbol: u64, base: u64, image_start: u64, image_end: u64) -> Option<u64> {
    if image_start > image_end || symbol < image_start || symbol > image_end {
        return None;
    }
    let offset = symbol.checked_sub(base)?;
    if base.checked_add(offset)? != symbol {
        return None;
    }
    Some(offset)
}

#[cfg(all(
    any(feature = "formal-c3", feature = "formal-m1"),
    target_arch = "riscv64"
))]
unsafe fn read_formal_relocation(pointer: *const u8) -> FormalRelocation {
    // SAFETY: the entry assembly proved the sealed table is 8-byte aligned and each record is a
    // complete 24-byte Elf64_Rela before Rust reaches this function.
    unsafe {
        FormalRelocation {
            offset: pointer.cast::<u64>().read_volatile(),
            info: pointer.add(8).cast::<u64>().read_volatile(),
            addend: pointer.add(16).cast::<u64>().read_volatile(),
        }
    }
}

/// Recheck every live relocation target after the assembly pass. The table and all range symbols
/// are inside the same ET_DYN image; subtracting the exact image base converts them back to the
/// linker offsets authenticated by the kernel binding digest.
#[cfg(all(
    any(feature = "formal-c3", feature = "formal-m1"),
    target_arch = "riscv64"
))]
pub fn validate_live_relocations(
    receipt: BootstrapVsRootReceipt,
    rela_start_address: u64,
    rela_end_address: u64,
    got_start_address: u64,
    got_end_address: u64,
    data_start_address: u64,
    data_end_address: u64,
    image_start_address: u64,
    image_end_address: u64,
) -> Option<RelocatedBootstrapReceipt> {
    let base = receipt.group_bases()[0];
    let rela_start = rela_start_address;
    let rela_end = rela_end_address;
    if rela_start & 7 != 0
        || rela_end & 7 != 0
        || got_start_address & 7 != 0
        || got_end_address & 7 != 0
        || data_start_address & 7 != 0
        || data_end_address & 7 != 0
        || image_start_address & 7 != 0
        || image_end_address & 7 != 0
        || !relocation_span_within_live_image(
            rela_start,
            rela_end,
            image_start_address,
            image_end_address,
        )
        || (rela_end - rela_start) % FORMAL_RELA_BYTES != 0
        || (rela_end - rela_start) / FORMAL_RELA_BYTES > FORMAL_RELA_MAX_ENTRIES
    {
        return None;
    }
    live_image_offset(rela_start, base, image_start_address, image_end_address)?;
    live_image_offset(rela_end, base, image_start_address, image_end_address)?;
    let image_start = live_image_offset(
        image_start_address,
        base,
        image_start_address,
        image_end_address,
    )?;
    let image_end = live_image_offset(
        image_end_address,
        base,
        image_start_address,
        image_end_address,
    )?;
    let got_start = live_image_offset(
        got_start_address,
        base,
        image_start_address,
        image_end_address,
    )?;
    let got_end = live_image_offset(
        got_end_address,
        base,
        image_start_address,
        image_end_address,
    )?;
    let data_start = live_image_offset(
        data_start_address,
        base,
        image_start_address,
        image_end_address,
    )?;
    let data_end = live_image_offset(
        data_end_address,
        base,
        image_start_address,
        image_end_address,
    )?;
    if got_start > got_end
        || data_start > data_end
        || image_start > image_end
        || got_start < image_start
        || got_end > image_end
        || data_start < image_start
        || data_end > image_end
    {
        return None;
    }

    let mut pointer = rela_start as *const u8;
    let mut previous_offset = None;
    while (pointer as usize as u64) < rela_end {
        let relocation = unsafe { read_formal_relocation(pointer) };
        let (target, expected) = validate_relocation_record(
            relocation,
            previous_offset,
            got_start,
            got_end,
            data_start,
            data_end,
            image_start,
            image_end,
            base,
        )?;
        // SAFETY: the host validator and entry pass constrain target to the private writable
        // image sections, and the exact live mapping is still owned by this one decision vHart.
        if unsafe { (target as *const u64).read_volatile() } != expected {
            return None;
        }
        previous_offset = Some(relocation.offset);
        pointer = unsafe { pointer.add(FORMAL_RELA_BYTES as usize) };
    }
    Some(RelocatedBootstrapReceipt::new(receipt))
}

impl<'source> PreparedFormalBootstrap<'source> {
    /// Reuse the same immutable source authentication for generation materialization.
    pub fn authenticated_bundle(&self) -> AuthenticatedBootBundle<'source> {
        self.authenticated
    }
    pub const fn required_table_pages(&self) -> usize {
        self.required_table_pages
    }

    pub const fn page_table_base(&self) -> u64 {
        self.page_table_base
    }

    pub const fn page_table_bytes(&self) -> u64 {
        self.page_table_bytes
    }

    /// Prove that an entry-local fact lies wholly inside signed writable kernel state rather than
    /// the stack, page-table arena, sealed image or a boot-private aperture.
    pub fn kernel_private_range_contains(&self, start: u64, bytes: u64) -> bool {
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
                    let gpa = range.gpa_start + (address - range.start);
                    builder.map_page(address, gpa, range.pte_flags)?;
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
        let root_entry = builder.words[SUPERVISOR_L2_SLOT];
        let branch_digest = match supervisor_branch_digest(
            arena_gpa,
            arena_gpa,
            self.page_table_bytes,
            used_table_pages,
            SUPERVISOR_L2_SLOT,
            root_entry,
            self.kernel_binding_digest,
            builder.words,
        ) {
            Some(digest) => digest,
            None => {
                builder.words.fill(0);
                return Err(FormalBootstrapError::PageTableConflict);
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
            kernel_binding_digest: self.kernel_binding_digest,
            group_bases: self.group_bases,
            decision_vhart: self.decision_vhart,
            supervisor_branch: BootstrapSupervisorBranchSeal {
                root_gpa: arena_gpa,
                arena_gpa,
                arena_bytes: self.page_table_bytes,
                used_table_pages,
                l2_slot: SUPERVISOR_L2_SLOT as u16,
                root_entry,
                kernel_binding_digest: self.kernel_binding_digest,
                branch_digest,
            },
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
    let decision_vhart = validate_bootstrap_machine_state(state)?;
    if control_page.len() != BOOT_PRIVATE_HANDOFF_PAGE_BYTES {
        return Err(FormalBootstrapError::Handoff(
            BootPrivateHandoffError::InvalidPageBytes,
        ));
    }
    let presented = BootPrivateHandoffPage::parse_digest_verified(control_page)?;
    let page = presented.page();
    if page.m1_local_source().is_some()
        || page.owner() != HandoffOwner::HiveBase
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
    prepare_authenticated_formal_bootstrap(authenticated, page, state, placement, decision_vhart)
}

fn validate_bootstrap_machine_state(
    state: FormalBootstrapMachineState,
) -> Result<u8, FormalBootstrapError> {
    if KernelBootstrapEntryRegisters::from_words(state.registers.words()) != Some(state.registers) {
        return Err(FormalBootstrapError::InvalidEntryRegisters);
    }
    let decision_vhart = validate_decision_vhart(state.registers.decision_vhart())?;
    if state.current_vsatp != 0 {
        return Err(FormalBootstrapError::NotVsBare);
    }
    if state.current_vsstatus != KERNEL_BOOTSTRAP_ENTRY_VSSTATUS || state.current_vsie != 0 {
        return Err(FormalBootstrapError::InterruptStateNotQuiescent);
    }
    if state.current_vstvec != 0 || state.current_vsscratch != 0 {
        return Err(FormalBootstrapError::TrapStateNotQuiescent);
    }
    Ok(decision_vhart)
}

fn prepare_authenticated_formal_bootstrap<'source>(
    authenticated: AuthenticatedBootBundle<'source>,
    page: shared::boot_private_handoff::BootPrivateHandoffPage,
    state: FormalBootstrapMachineState,
    placement: KernelBootstrapPlacementProfile,
    decision_vhart: u8,
) -> Result<PreparedFormalBootstrap<'source>, FormalBootstrapError> {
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
            || (window.start()
                < BOOT_PRIVATE_CONTROL_VIRTUAL_BASE + BOOT_PRIVATE_CONTROL_MAPPED_BYTES
                && BOOT_PRIVATE_CONTROL_VIRTUAL_BASE < window.end())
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
                gpa_start: start,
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
            gpa_start: BOOT_PRIVATE_SOURCE_WINDOW_BASE,
            bytes: page.source_window_bytes(),
            pte_flags: PTE_V | PTE_R | PTE_A,
        },
    )?;
    push_range(
        &mut ranges,
        &mut range_count,
        BootstrapMappingRange {
            start: BOOT_PRIVATE_CONTROL_VIRTUAL_BASE,
            gpa_start: BOOT_PRIVATE_CONTROL_WINDOW_BASE,
            bytes: BOOT_PRIVATE_CONTROL_WRITABLE_BYTES,
            pte_flags: PTE_V | PTE_R | PTE_W | PTE_A | PTE_D,
        },
    )?;
    #[cfg(feature = "c4-memory-import")]
    push_range(
        &mut ranges,
        &mut range_count,
        BootstrapMappingRange {
            start: shared::boot_private_handoff::BOOT_PRIVATE_CHANNEL_RX_VIRTUAL_BASE,
            gpa_start: shared::boot_private_handoff::BOOT_PRIVATE_CHANNEL_RX_BASE,
            bytes: shared::boot_private_handoff::BOOT_PRIVATE_CHANNEL_FRAME_BYTES,
            pte_flags: PTE_V | PTE_R | PTE_A,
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
        decision_vhart,
        ranges,
        range_count,
        page_table_base,
        page_table_bytes: page_tables.memory_bytes,
        required_table_pages,
    })
}

fn validate_decision_vhart(decision_vhart: u64) -> Result<u8, FormalBootstrapError> {
    if !(1..=63).contains(&decision_vhart) {
        return Err(FormalBootstrapError::InvalidEntryRegisters);
    }
    Ok(decision_vhart as u8)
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
        if left.pte_flags & PTE_U != 0
            || left.pte_flags & PTE_R == 0
            || left.gpa_start % KERNEL_PAGE_BYTES != 0
            || left
                .gpa_start
                .checked_add(left.bytes)
                .is_none_or(|end| end > KERNEL_BOOTSTRAP_IDENTITY_ADDRESS_END)
        {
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
    fn map_page(&mut self, address: u64, gpa: u64, flags: u64) -> Result<(), FormalBootstrapError> {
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
        self.words[slot] = (gpa >> 2) | flags;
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

#[cfg(all(test, feature = "c4-memory-import"))]
#[path = "formal_bootstrap_tests.rs"]
pub(crate) mod local_compiler_tests;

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
    use std::boxed::Box;
    use std::vec;
    use std::vec::Vec;

    const MACHINE_DIGEST: [u8; 32] = [0x41; 32];

    #[repr(C, align(4096))]
    struct TestSupervisorArena {
        pages: [[u64; 512]; 3],
    }

    fn supervisor_test_digest(
        arena: &TestSupervisorArena,
        used_table_pages: u32,
    ) -> Option<[u8; 32]> {
        let base = arena.pages.as_ptr() as u64;
        let words = unsafe { core::slice::from_raw_parts(base as *const u64, 3 * 512) };
        supervisor_branch_digest(
            base,
            base,
            3 * KERNEL_PAGE_BYTES,
            used_table_pages,
            SUPERVISOR_L2_SLOT,
            arena.pages[0][SUPERVISOR_L2_SLOT],
            [0x5a; 32],
            words,
        )
    }

    fn test_supervisor_arena() -> Box<TestSupervisorArena> {
        let mut arena = Box::new(TestSupervisorArena {
            pages: [[0; 512]; 3],
        });
        let base = arena.pages.as_ptr() as u64;
        let l1 = base + KERNEL_PAGE_BYTES;
        let l0 = l1 + KERNEL_PAGE_BYTES;
        arena.pages[0][SUPERVISOR_L2_SLOT] = (l1 >> 2) | PTE_V;
        arena.pages[1][0] = (l0 >> 2) | PTE_V;
        arena.pages[2][0] = ((0x0000_0001_4000_0000u64 >> 12) << 10) | PTE_V | PTE_R | PTE_W;
        arena
    }

    #[test]
    fn supervisor_branch_digest_retains_original_fixed_preimage() {
        // Independently produced by the unmodified G algorithm, with fixed physical
        // names rather than this host allocation's address. The table walk is pure.
        let original = [
            0xd6, 0x81, 0x25, 0x53, 0x02, 0x3d, 0x2c, 0xca,
            0x22, 0x6c, 0xb6, 0x6e, 0x9c, 0x11, 0xd9, 0x14,
            0x78, 0xd8, 0x80, 0x5a, 0x9e, 0x32, 0x46, 0xd8,
            0xec, 0x9e, 0x56, 0xf6, 0x32, 0x00, 0xee, 0x1e,
        ];
        let mut arena = Box::new(TestSupervisorArena { pages: [[0; 512]; 3] });
        arena.pages[0][SUPERVISOR_L2_SLOT] = 0x801;
        arena.pages[1][0] = 0xc01;
        arena.pages[2][0] = 0x5000_0007;
        let digest = |arena: &TestSupervisorArena| {
            // SAFETY: the three initialized, adjacent arrays contain exactly 1536 u64s.
            let words = unsafe {
                core::slice::from_raw_parts(arena.pages.as_ptr().cast::<u64>(), 3 * 512)
            };
            supervisor_branch_digest(0x1000, 0x1000, 3 * KERNEL_PAGE_BYTES, 3,
                SUPERVISOR_L2_SLOT, 0x801, [0x5a; 32], words)
        };
        assert_eq!(digest(&arena), Some(original));
        // The zero tail is authenticated, and its last leaf retains the permission gate.
        arena.pages[2][511] = 0x5000_0007;
        assert_ne!(digest(&arena), Some(original));
        assert!(digest(&arena).is_some());
        arena.pages[2][511] |= PTE_U;
        assert_eq!(digest(&arena), None);
    }

    #[test]
    fn supervisor_branch_digest_binds_only_fixed_slot_one_subtree() {
        let mut arena = test_supervisor_arena();
        let digest = supervisor_test_digest(&arena, 3).unwrap();

        // Slot three belongs to the fixed private handoff aperture, not the shared supervisor
        // subtree. It must never become an accidental dependency of an ordinary root seal.
        arena.pages[0][3] = u64::MAX;
        assert_eq!(supervisor_test_digest(&arena, 3), Some(digest));
    }

    #[test]
    fn supervisor_branch_digest_rejects_noncanonical_or_unowned_subtrees() {
        let mut arena = test_supervisor_arena();
        assert!(supervisor_test_digest(&arena, 3).is_some());

        // A second L1 entry may not alias the same L0 backing.
        arena.pages[1][1] = arena.pages[1][0];
        assert_eq!(supervisor_test_digest(&arena, 3), None);
        arena.pages[1][1] = 0;

        // A non-leaf pointing to itself is a cycle, not a valid L0 table.
        arena.pages[1][0] = arena.pages[0][SUPERVISOR_L2_SLOT];
        assert_eq!(supervisor_test_digest(&arena, 3), None);
        let base = arena.pages.as_ptr() as u64;
        arena.pages[1][0] = ((base + 2 * KERNEL_PAGE_BYTES) >> 2) | PTE_V;

        // L1 huge leaves and any user/W+X L0 leaf are outside the supervisor branch contract.
        arena.pages[1][0] |= PTE_R;
        assert_eq!(supervisor_test_digest(&arena, 3), None);
        arena.pages[1][0] &= !PTE_R;
        arena.pages[2][0] |= PTE_U;
        assert_eq!(supervisor_test_digest(&arena, 3), None);
        arena.pages[2][0] &= !PTE_U;
        arena.pages[2][0] |= PTE_X;
        assert_eq!(supervisor_test_digest(&arena, 3), None);
        arena.pages[2][0] &= !PTE_X;

        // Page two is reachable, so shrinking the declared used arena is fail-closed.
        assert_eq!(supervisor_test_digest(&arena, 2), None);
    }

    #[test]
    fn supervisor_range_rejects_noncanonical_cross_half_and_overflow() {
        let arena = test_supervisor_arena();
        let words =
            unsafe { core::slice::from_raw_parts(arena.pages.as_ptr().cast::<u64>(), 3 * 512) };
        let seal = BootstrapSupervisorBranchSeal::from_test_arena(
            words,
            3,
            arena.pages[0][SUPERVISOR_L2_SLOT],
        );
        let mapped = 1u64 << 30;
        assert!(seal.verify_range(mapped, KERNEL_PAGE_BYTES, true, true, false));
        assert!(!seal.verify_range(mapped, KERNEL_PAGE_BYTES * 2, true, true, false));
        assert!(!seal.verify_range(1u64 << 39, KERNEL_PAGE_BYTES, true, true, false));
        assert!(!seal.verify_range(
            (1u64 << 38) - KERNEL_PAGE_BYTES,
            KERNEL_PAGE_BYTES * 2,
            true,
            true,
            false,
        ));
        assert!(!seal.verify_range(u64::MAX - 7, 8, true, true, false));
    }

    #[test]
    fn formal_relocation_record_requires_the_sealed_shape() {
        let valid = FormalRelocation {
            offset: 0x1008,
            info: R_RISCV_RELATIVE,
            addend: 0x200,
        };
        assert_eq!(
            validate_relocation_record(
                valid, None, 0x1000, 0x2000, 0x3000, 0x4000, 0, 0x8000, 0x8000,
            ),
            Some((0x9008, 0x8200))
        );
        assert_eq!(
            validate_relocation_record(
                FormalRelocation {
                    offset: 0x1000,
                    ..valid
                },
                None,
                0x1000,
                0x2000,
                0x3000,
                0x4000,
                0,
                0x8000,
                0x8000,
            ),
            None
        );
        for invalid in [
            FormalRelocation {
                info: (1u64 << 32) | R_RISCV_RELATIVE,
                ..valid
            },
            FormalRelocation { info: 4, ..valid },
            FormalRelocation {
                offset: 0x1004,
                ..valid
            },
            FormalRelocation {
                offset: 0x2000,
                ..valid
            },
            FormalRelocation {
                offset: 0x4000,
                ..valid
            },
            FormalRelocation {
                addend: 0x8000,
                ..valid
            },
        ] {
            assert_eq!(
                validate_relocation_record(
                    invalid,
                    Some(0x1008),
                    0x1000,
                    0x2000,
                    0x3000,
                    0x4000,
                    0,
                    0x8000,
                    0x8000,
                ),
                None
            );
        }
        assert_eq!(
            validate_relocation_record(
                valid,
                None,
                0x1000,
                0x2000,
                0x3000,
                0x4000,
                0,
                0x8000,
                u64::MAX,
            ),
            None
        );
    }

    #[test]
    fn live_relocation_symbols_must_stay_in_the_exact_image() {
        assert!(relocation_span_within_live_image(
            0x4000_2000,
            0x4000_2060,
            0x4000_0000,
            0x4000_8000,
        ));
        assert!(!relocation_span_within_live_image(
            0x3fff_fff8,
            0x4000_0010,
            0x4000_0000,
            0x4000_8000,
        ));
        assert!(!relocation_span_within_live_image(
            0x4000_7ff8,
            0x4000_8008,
            0x4000_0000,
            0x4000_8000,
        ));
        assert_eq!(
            live_image_offset(0x4000_3000, 0x4000_0000, 0x4000_0000, 0x4000_8000),
            Some(0x3000)
        );
        assert_eq!(
            live_image_offset(0x3fff_fff8, 0x4000_0000, 0x4000_0000, 0x4000_8000),
            None
        );
        assert_eq!(
            live_image_offset(0x4000_3000, 0x4000_0000, 0x4000_8000, 0x4000_0000),
            None
        );
    }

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
            timebase_frequency: 1_000_003,
            bundle_digest: boot_bundle_digest(source),
            machine_policy_digest: MACHINE_DIGEST,
            block_resource_digest: [0x42; 32],
            inventory_digest: [0x43; 32],
            binding_digest: [0; 32],
            operation_digest: [0; 32],
            receipt_digest: [0; 32],
            failure_reason: 0,
            root_set_digest: [0; 32],
            m1_local_source: None,
        })
        .unwrap()
        .encode()
        .unwrap()
    }

    fn state_with_decision_vhart(decision_vhart: u64) -> FormalBootstrapMachineState {
        FormalBootstrapMachineState {
            registers: KernelBootstrapEntryRegisters::new(
                decision_vhart,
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
            current_vsstatus: KERNEL_BOOTSTRAP_ENTRY_VSSTATUS,
            current_vsie: 0,
            current_vstvec: 0,
            current_vsscratch: 0,
        }
    }

    fn state() -> FormalBootstrapMachineState {
        state_with_decision_vhart(1)
    }

    fn leaf(arena: &[u64], arena_gpa: u64, address: u64) -> u64 {
        let root = ((address >> 30) & 0x1ff) as usize;
        let middle = ((address >> 21) & 0x1ff) as usize;
        let leaf = ((address >> 12) & 0x1ff) as usize;
        if arena[root] & PTE_V == 0 {
            return 0;
        }
        let middle_page = (((arena[root] >> 10) << 12) - arena_gpa) / 4096;
        let middle_slot = middle_page as usize * 512 + middle;
        if arena[middle_slot] & PTE_V == 0 {
            return 0;
        }
        let leaf_page = (((arena[middle_slot] >> 10) << 12) - arena_gpa) / 4096;
        arena[leaf_page as usize * 512 + leaf]
    }

    #[test]
    fn single_kernel_bootstrap_rejects_m1_before_preparing_page_table_commit() {
        let source = bundle();
        let mut parts = BootPrivateHandoffPage::parse_digest_verified(&handoff(&source))
            .unwrap()
            .page()
            .parts();
        let identity = shared::boot_bundle::M1LocalSourceIdentity::new(
            parts.boot_attempt,
            parts.physical_slot_generation,
            parts.source_lease_epoch,
            [0x71; 32],
            true,
            11,
            4096,
            parts.bundle_bytes,
            parts.bundle_digest,
        )
        .unwrap();
        parts.m1_local_source = Some(identity);
        parts.source_window_id = identity.source_lease_epoch();
        parts.source_window_bytes = parts.bundle_bytes.next_multiple_of(4096);
        let page = BootPrivateHandoffPage::new(parts)
            .unwrap()
            .encode()
            .unwrap();
        assert!(matches!(
            prepare_formal_bootstrap(&source, &page, state(), MACHINE_DIGEST, profile()),
            Err(FormalBootstrapError::WrongHandoffState)
        ));
    }

    #[test]
    fn exact_entry_builds_kernel_root_with_exact_supervisor_transport_aliases() {
        let source = bundle();
        let control = handoff(&source);
        let prepared =
            prepare_formal_bootstrap(&source, &control, state(), MACHINE_DIGEST, profile())
                .unwrap();
        assert_eq!(
            prepared.group_bases,
            [0x4000_0000, 0x6000_0000, 0x7000_0000]
        );
        assert_eq!(prepared.required_table_pages(), 8);
        assert!(prepared.kernel_private_range_contains(0x4000_1000, 128));
        assert!(!prepared.kernel_private_range_contains(0x4000_0000, 128));
        let kernel_binding_digest = prepared.kernel_binding_digest;
        let group_bases = prepared.group_bases;
        let mut arena = vec![0u64; 64 * 1024 / 8];
        let receipt = prepared
            .commit_page_tables(0x7000_0000, &mut arena)
            .unwrap();
        assert_eq!(receipt.used_table_pages(), 8);
        assert_eq!(receipt.vsatp(), (8u64 << 60) | (0x7000_0000 >> 12));
        assert_eq!(receipt.kernel_binding_digest(), kernel_binding_digest);
        assert_eq!(receipt.group_bases(), group_bases);
        assert_eq!(receipt.decision_vhart(), 1);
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
        for page in 0..BOOT_PRIVATE_CONTROL_MAPPED_BYTES / KERNEL_PAGE_BYTES {
            let va = BOOT_PRIVATE_CONTROL_VIRTUAL_BASE + page * KERNEL_PAGE_BYTES;
            let pte = leaf(&arena, 0x7000_0000, va);
            let expected_flags = if page * KERNEL_PAGE_BYTES < BOOT_PRIVATE_CONTROL_WRITABLE_BYTES {
                PTE_V | PTE_R | PTE_W
            } else {
                PTE_V | PTE_R
            };
            assert_eq!(
                pte & (PTE_V | PTE_R | PTE_W | PTE_X | PTE_U),
                expected_flags
            );
            assert_eq!(
                (pte >> 10) << 12,
                BOOT_PRIVATE_CONTROL_WINDOW_BASE + page * KERNEL_PAGE_BYTES
            );
            assert_eq!(
                leaf(
                    &arena,
                    0x7000_0000,
                    BOOT_PRIVATE_CONTROL_WINDOW_BASE + page * KERNEL_PAGE_BYTES
                ),
                0
            );
        }
        assert_eq!(
            leaf(
                &arena,
                0x7000_0000,
                BOOT_PRIVATE_CONTROL_VIRTUAL_BASE - KERNEL_PAGE_BYTES
            ),
            0
        );
        assert_eq!(
            leaf(
                &arena,
                0x7000_0000,
                BOOT_PRIVATE_CONTROL_VIRTUAL_BASE + BOOT_PRIVATE_CONTROL_MAPPED_BYTES
            ),
            0
        );
        assert_eq!(
            leaf(
                &arena,
                0x7000_0000,
                BOOT_PRIVATE_DMA_CONTROL_BASE + BOOT_PRIVATE_DMA_CONTROL_BYTES
            ),
            0
        );
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn channel_only_placement_overlap_is_rejected_before_page_table_commit() {
        use shared::boot_private_handoff::{
            BOOT_PRIVATE_CHANNEL_RX_VIRTUAL_BASE, BOOT_PRIVATE_CHANNEL_TX_VIRTUAL_BASE,
        };
        let source = bundle();
        let control = handoff(&source);
        for base in [
            BOOT_PRIVATE_CHANNEL_TX_VIRTUAL_BASE,
            BOOT_PRIVATE_CHANNEL_RX_VIRTUAL_BASE,
        ] {
            let placement = KernelBootstrapPlacementProfile::new([
                KernelBootstrapPlacementWindow::new(0x4000_0000, 0x6000_0000).unwrap(),
                KernelBootstrapPlacementWindow::new(0x6000_0000, 0x7000_0000).unwrap(),
                KernelBootstrapPlacementWindow::new(base, base + 64 * 1024).unwrap(),
            ])
            .unwrap();
            let mut entry = state();
            entry.registers =
                KernelBootstrapEntryRegisters::new(1, 0x4000_0000, 0x6000_0000, base, 1, 0, 0, 0)
                    .unwrap();
            assert_eq!(
                prepare_formal_bootstrap(&source, &control, entry, MACHINE_DIGEST, placement)
                    .unwrap_err(),
                FormalBootstrapError::PlacementOutsideMachinePolicy
            );
        }
    }

    #[test]
    fn decision_vhart_is_bounded_before_page_table_commit() {
        let arena = vec![0u64; 64 * 1024 / 8];
        assert_eq!(
            validate_decision_vhart(0),
            Err(FormalBootstrapError::InvalidEntryRegisters)
        );
        assert_eq!(
            validate_decision_vhart(64),
            Err(FormalBootstrapError::InvalidEntryRegisters)
        );
        assert_eq!(
            validate_decision_vhart(u64::MAX),
            Err(FormalBootstrapError::InvalidEntryRegisters)
        );

        let source = bundle();
        let control = handoff(&source);
        assert_eq!(
            prepare_formal_bootstrap(
                &source,
                &control,
                state_with_decision_vhart(64),
                MACHINE_DIGEST,
                profile(),
            )
            .unwrap_err(),
            FormalBootstrapError::InvalidEntryRegisters
        );
        assert!(arena.iter().all(|word| *word == 0));
    }

    #[test]
    fn bootstrap_status_requires_rv64_uxl_and_rejects_every_other_bit() {
        let source = bundle();
        let control = handoff(&source);
        assert!(
            prepare_formal_bootstrap(&source, &control, state(), MACHINE_DIGEST, profile()).is_ok()
        );
        // Covers UXL=0/32/reserved as well as interrupt, privilege, extension and unknown bits.
        for status in core::iter::once(0)
            .chain((0..64).map(|bit| KERNEL_BOOTSTRAP_ENTRY_VSSTATUS ^ (1u64 << bit)))
        {
            let mut invalid = state();
            invalid.current_vsstatus = status;
            assert_eq!(
                prepare_formal_bootstrap(&source, &control, invalid, MACHINE_DIGEST, profile())
                    .unwrap_err(),
                FormalBootstrapError::InterruptStateNotQuiescent,
                "status {status:#x} must be rejected before PTE preparation",
            );
        }
    }

    #[test]
    fn wrong_entry_policy_and_dirty_arena_fail_closed() {
        let source = bundle();
        let control = handoff(&source);
        let overlapping_profile = KernelBootstrapPlacementProfile::new([
            KernelBootstrapPlacementWindow::new(0x4000_0000, 0x6000_0000).unwrap(),
            KernelBootstrapPlacementWindow::new(0x6000_0000, 0x7000_0000).unwrap(),
            KernelBootstrapPlacementWindow::new(0x7000_0000, 0x8000_0000).unwrap(),
        ])
        .unwrap();
        assert_eq!(
            prepare_formal_bootstrap(
                &source,
                &control,
                state(),
                MACHINE_DIGEST,
                overlapping_profile
            )
            .unwrap_err(),
            FormalBootstrapError::PlacementOutsideMachinePolicy,
        );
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
