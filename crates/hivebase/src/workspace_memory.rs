//! HS parent quota and runtime backing, owned by the formal workspace owner.
//!
//! Prepared pages already hold exact leases in the one FrameLedger. This journal publishes no
//! address, mapping, resident charge or writable permission at Prepare/Commit. Materialize uses
//! that original commitment to zero and publish backing. Committed backing cannot be released
//! until the trusted SoS closes its PTE/TLB/fault/attachment domain and requests exact Release.
//! HS then scrubs/revokes through its original data plane before returning a terminal observation.

#![allow(dead_code)]

use core::{mem::MaybeUninit, ptr};

use shared::boot_policy::MachineMemoryReserves;
use shared::device_gateway::WorkspaceResourceIdentity;
use shared::resource_policy::MemoryPageLimits;

use crate::frame_ledger::{FrameLedger, WorkspaceFrameLease, FRAME_BYTES};

const PAGE_BYTES: u64 = 4096;
const PAGES_PER_EXTENT: u64 = FRAME_BYTES as u64 / PAGE_BYTES;
const MAX_PAGES: u64 = u64::MAX / PAGE_BYTES;
const _: () = assert!(PAGES_PER_EXTENT == 512);

/// The caller owns this exact mutable page and a disjoint immutable scratch snapshot. Kept
/// outside the aperture adapter so the same copy/tail initialization runs in the Host oracle.
pub(crate) fn write_cache_page_contents(destination: &mut [u8; 4096], bytes: &[u8]) {
    assert!(!bytes.is_empty() && bytes.len() <= destination.len());
    destination[..bytes.len()].copy_from_slice(bytes);
    destination[bytes.len()..].fill(0);
}

/// Project the same protected BootServiceSet and authenticated source used by materialization.
/// The generation is filled from InventoryBound immediately before the owner's Frozen commit.
/// This is a boot projection, not an API accepting ordinary callers' ceilings or usage counters.
pub(crate) fn boot_memory_admission(
    machine_policy_epoch: u64,
    profile: shared::boot_policy::BootServiceSetPolicyProfile<'_>,
    source: &[u8],
    physical_workspace: WorkspaceResourceIdentity,
) -> Result<Option<(WorkspaceMemoryBinding, WorkspaceMemoryUsage)>, WorkspaceMemoryError> {
    use shared::boot_bundle::{boot_object_digest, BootBundleView, BootObjectKind};
    use shared::boot_root::{RootImageMappingKind, RootImagePlanView};

    let Some(memory) = profile.runtime_memory() else {
        return Ok(None);
    };
    let invalid = WorkspaceMemoryError::InvalidBinding;
    if machine_policy_epoch == 0 {
        return Err(invalid);
    }
    let view = BootBundleView::parse(source).map_err(|_| invalid)?;
    if view.header().root_count as usize != profile.roots().len() {
        return Err(invalid);
    }
    let mut total = WorkspaceMemoryUsage::default();
    for (index, root_policy) in profile.roots().iter().enumerate() {
        let root = view.root(index).map_err(|_| invalid)?;
        let object = view
            .object(root.root_image_plan_object as usize)
            .map_err(|_| invalid)?;
        let bytes = view
            .object_bytes(root.root_image_plan_object as usize)
            .map_err(|_| invalid)?;
        if root.root_role_id != root_policy.root_role_id
            || object.kind != BootObjectKind::RootImagePlan
            || object.digest != root_policy.root_image_plan_digest
            || boot_object_digest(object.kind, bytes) != object.digest
        {
            return Err(invalid);
        }
        let plan = RootImagePlanView::parse(bytes).map_err(|_| invalid)?;
        let mut usage = WorkspaceMemoryUsage::default();
        for index in 0..plan.header().mapping_count as usize {
            let mapping = plan.mapping(index).map_err(|_| invalid)?;
            let pages = mapping.memory_bytes / PAGE_BYTES;
            usage.virtual_pages = usage
                .virtual_pages
                .checked_add(pages)
                .and_then(|v| v.checked_add(mapping.guard_low_bytes / PAGE_BYTES))
                .and_then(|v| v.checked_add(mapping.guard_high_bytes / PAGE_BYTES))
                .ok_or(invalid)?;
            usage.resident_pages = usage.resident_pages.checked_add(pages).ok_or(invalid)?;
            if mapping.kind != RootImageMappingKind::SealedImage {
                usage.preserve_pages = usage.preserve_pages.checked_add(pages).ok_or(invalid)?;
            }
        }
        if !usage.fits(memory.roots[index].limits) {
            return Err(invalid);
        }
        total.virtual_pages = total
            .virtual_pages
            .checked_add(usage.virtual_pages)
            .ok_or(invalid)?;
        total.preserve_pages = total
            .preserve_pages
            .checked_add(usage.preserve_pages)
            .ok_or(invalid)?;
        total.resident_pages = total
            .resident_pages
            .checked_add(usage.resident_pages)
            .ok_or(invalid)?;
    }
    if !total.fits(memory.workspace) {
        return Err(invalid);
    }
    let root = profile.root(0).ok_or(invalid)?;
    Ok(Some((
        WorkspaceMemoryBinding {
            machine_policy_epoch,
            boot_service_set_policy_digest: profile.policy_digest(),
            boot_generation: 0,
            logical_workspace_id: root.system_workspace_id,
            logical_workspace_generation: root.workspace_generation,
            physical_workspace,
            limits: memory.workspace,
            reserves: memory.reserves,
        },
        total,
    )))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WorkspaceMemoryBinding {
    pub(crate) machine_policy_epoch: u64,
    pub(crate) boot_service_set_policy_digest: [u8; 32],
    pub(crate) boot_generation: u64,
    // Logical OS WorkspaceId and HS resource slot are distinct identity domains.
    pub(crate) logical_workspace_id: u64,
    pub(crate) logical_workspace_generation: u32,
    pub(crate) physical_workspace: WorkspaceResourceIdentity,
    pub(crate) limits: MemoryPageLimits,
    pub(crate) reserves: MachineMemoryReserves,
}

#[cfg(test)]
#[path = "workspace_memory_tests.rs"]
mod tests;

pub(crate) use shared::workspace_memory_gateway::{
    MappingIdentity, MemoryMethod, MemoryObjectIdentity, MemoryOperationRequest,
    MemoryOperationState, PageRange,
};

fn virtual_charge(request: MemoryOperationRequest) -> Option<u64> {
    match request.method {
        MemoryMethod::VirtualReserve {
            guard_low_pages,
            guard_high_pages,
        } => request
            .range
            .page_count
            .checked_add(guard_low_pages)?
            .checked_add(guard_high_pages),
        MemoryMethod::PreserveCommit
        | MemoryMethod::Decommit
        | MemoryMethod::CacheResident { .. } => Some(0),
    }
}

fn identity_pair_is_strictly_new(
    old_object: MemoryObjectIdentity,
    old_mapping: MappingIdentity,
    object: MemoryObjectIdentity,
    mapping: MappingIdentity,
) -> bool {
    // Locators are allocated across owners; a generation/epoch belongs to its own locator.
    // Comparing epochs first would reject a fresh id from a different, younger layout.
    (object.slot, object.generation) > (old_object.slot, old_object.generation)
        && (mapping.id, mapping.epoch) > (old_mapping.id, old_mapping.epoch)
}

fn extent_range(request: MemoryOperationRequest) -> core::ops::RangeInclusive<u64> {
    // Only called after checked non-empty page-range validation. Physical extent geometry
    // remains an HS implementation fact, outside the authority-free shared wire type.
    request.range.base_page / PAGES_PER_EXTENT
        ..=(request.range.base_page + request.range.page_count - 1) / PAGES_PER_EXTENT
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MemoryOperationReceipt {
    pub(crate) request: MemoryOperationRequest,
    pub(crate) state: MemoryOperationState,
}

// One compact initialization cursor in the original operation slot, never a page registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PrivateInitPhase {
    Idle,
    Intent,
    Applied,
    Acknowledged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MemoryOperationRecord {
    request: MemoryOperationRequest,
    state: MemoryOperationState,
    private_init_cursor: u64,
    private_init_nonce: [u8; 32],
    private_init_phase: PrivateInitPhase,
}
impl MemoryOperationRecord {
    fn receipt(self) -> MemoryOperationReceipt {
        MemoryOperationReceipt {
            request: self.request,
            state: self.state,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) struct WorkspaceMemoryUsage {
    pub(crate) virtual_pages: u64,
    pub(crate) preserve_pages: u64,
    pub(crate) resident_pages: u64,
}

impl WorkspaceMemoryUsage {
    fn fits(self, limits: MemoryPageLimits) -> bool {
        MemoryPageLimits {
            virtual_pages: self.virtual_pages,
            preserve_pages: self.preserve_pages,
            resident_pages: self.resident_pages,
        }
        .fits_within(limits)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorkspaceMemoryError {
    Unbound,
    InvalidBinding,
    InvalidRequest,
    Conflict,
    Stale,
    Capacity,
    JournalFull,
    Overlap,
    WrongState,
    NotFound,
    LedgerInvariant,
}

struct ExtentRecord {
    object: MemoryObjectIdentity,
    extent_base: u64,
    // Original operation slot + 1, zero for unowned. The referenced slot cannot retire while
    // any page retains it; the immutable request there supplies the full operation identity.
    // Unlike a presence bit, this distinguishes a later promise in a partially discarded range.
    owners: [u8; PAGES_PER_EXTENT as usize],
    // Exact 4KiB materializations. Nonempty also proves the whole private extent was zeroed
    // before its G-stage leaf was published. Release clears only the exact operation range.
    resident: [u64; 8],
    lease: WorkspaceFrameLease,
}

/// Trusted data plane of the original private G-stage owner. Preflight has no effects. The
/// following commit is infallible under that same serialized mutable borrow; an invariant
/// failure cannot return to the guest with a partially published mapping.
pub(crate) trait WorkspaceMemoryDataPlane {
    fn preflight(
        &self,
        slot: usize,
        lease: &WorkspaceFrameLease,
        mapped: bool,
    ) -> Result<(), WorkspaceMemoryError>;
    fn commit_materialize(
        &mut self,
        slot: usize,
        lease: &WorkspaceFrameLease,
        page_in_extent: usize,
        mapped: bool,
    );

    /// The stopped-workspace owner has verified the payload digest and exact materialized
    /// lease. Copy this private snapshot and zero the rest of that page before returning.
    fn commit_cache_write(
        &mut self,
        slot: usize,
        lease: &WorkspaceFrameLease,
        page_in_extent: usize,
        bytes: &[u8],
    );

    /// Same infallible exact mutable-page copy/zero/fence primitive. The journal, not this
    /// physical adapter, proves the separate Preserve initialization intent before this call.
    fn commit_initialized_private_page(
        &mut self,
        slot: usize,
        lease: &WorkspaceFrameLease,
        page: usize,
        bytes: &[u8],
    ) {
        self.commit_cache_write(slot, lease, page, bytes);
    }

    fn copy_cache_page(
        &self,
        slot: usize,
        lease: &WorkspaceFrameLease,
        page_in_extent: usize,
        destination: &mut [u8; 4096],
    );

    fn preflight_sealed(
        &self,
        slot: usize,
        lease: &WorkspaceFrameLease,
        execute: bool,
    ) -> Result<(), WorkspaceMemoryError>;

    /// Every touched exclusive extent passed the writable-leaf preflight. Revoke write and
    /// fence before the journal publishes Sealed. This proves permissions, not package policy.
    fn commit_seal(&mut self, slot: usize, lease: &WorkspaceFrameLease, execute: bool);

    /// All affected extents have passed `preflight` before the first call. The same serialized
    /// owner retains their exact leases. Remove/fence the leaf when no resident page remains,
    /// scrub the selected range (the whole extent before release), then return without failure.
    /// The trusted SoS has already closed its VS PTE/TLB/fault/attachment domain; this data
    /// plane does not accept a Native caller's claim of emptiness as that authority.
    fn commit_release(
        &mut self,
        slot: usize,
        lease: &WorkspaceFrameLease,
        pages: core::ops::Range<usize>,
        was_mapped: bool,
        retain_mapping: bool,
        release_extent: bool,
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorkspaceExtentAccess {
    Mutable,
    Sealed { execute: bool },
}

pub(crate) struct WorkspaceMemoryJournal<const OPS: usize, const EXTENTS: usize> {
    binding: Option<WorkspaceMemoryBinding>,
    usage: WorkspaceMemoryUsage,
    last_operation_id: u64,
    virtual_identity_high_water: Option<(MemoryObjectIdentity, MappingIdentity)>,
    ops: [Option<MemoryOperationRecord>; OPS],
    extents: [Option<ExtentRecord>; EXTENTS],
    // Fixed trusted classes: machine, workspace, pager, reclaim. Ordinary requests cannot name
    // or borrow these leases; each class accounts for its own physical extent rounding.
    recovery: [Option<WorkspaceFrameLease>; 4],
}

impl<const OPS: usize, const EXTENTS: usize> WorkspaceMemoryJournal<OPS, EXTENTS> {
    pub(crate) fn init_in_place(storage: &mut MaybeUninit<Self>) -> &mut Self {
        // SAFETY: write every field directly into unpublished storage. In particular, neither
        // array is materialized as an OPS/EXTENTS-sized temporary on the bounded HS stack.
        unsafe {
            let p = storage.as_mut_ptr();
            ptr::addr_of_mut!((*p).binding).write(None);
            ptr::addr_of_mut!((*p).usage).write(WorkspaceMemoryUsage::default());
            ptr::addr_of_mut!((*p).last_operation_id).write(0);
            ptr::addr_of_mut!((*p).virtual_identity_high_water).write(None);
            let ops = ptr::addr_of_mut!((*p).ops).cast::<Option<MemoryOperationRecord>>();
            for i in 0..OPS {
                ops.add(i).write(None);
            }
            let extents = ptr::addr_of_mut!((*p).extents).cast::<Option<ExtentRecord>>();
            for i in 0..EXTENTS {
                extents.add(i).write(None);
            }
            let recovery = ptr::addr_of_mut!((*p).recovery).cast::<Option<WorkspaceFrameLease>>();
            for i in 0..4 {
                recovery.add(i).write(None);
            }
            &mut *p
        }
    }

    /// Called once by the enclosing trusted owner, with verified boot usage. It must not enable
    /// ordinary dispatch until that same generation has reached InventoryFrozen.
    pub(crate) fn bind(
        &mut self,
        ledger: &mut FrameLedger,
        binding: WorkspaceMemoryBinding,
        initial_usage: WorkspaceMemoryUsage,
    ) -> Result<(), WorkspaceMemoryError> {
        if self.binding.is_some() {
            return Err(WorkspaceMemoryError::Conflict);
        }
        if OPS > u8::MAX as usize
            || binding.machine_policy_epoch == 0
            || EXTENTS > shared::workspace_memory_gateway::WORKSPACE_MEMORY_RESIDENT_EXTENTS
            || binding.boot_generation == 0
            || binding.logical_workspace_id == 0
            || binding.logical_workspace_generation == 0
            || binding.physical_workspace.generation() == 0
            || binding.boot_service_set_policy_digest == [0; 32]
            || !binding.limits.is_well_formed()
            || !initial_usage.fits(binding.limits)
            || binding.reserves.total_pages().is_none()
        {
            return Err(WorkspaceMemoryError::InvalidBinding);
        }
        let r = binding.reserves;
        let pages = [
            r.machine_pages,
            r.workspace_pages,
            r.pager_pages,
            r.reclaim_pages,
        ];
        let mut required = 0u64;
        for n in pages {
            required += n.div_ceil(PAGES_PER_EXTENT);
        }
        if required > ledger.stats().free as u64 {
            return Err(WorkspaceMemoryError::Capacity);
        }
        for (i, n) in pages.into_iter().enumerate() {
            if n == 0 {
                continue;
            }
            match ledger.claim_workspace_extent(
                n.div_ceil(PAGES_PER_EXTENT) as usize,
                binding.physical_workspace,
            ) {
                Some(lease) => self.recovery[i] = Some(lease),
                None => {
                    for lease in &mut self.recovery {
                        if let Some(lease) = lease.take() {
                            // Exact newly claimed, never exposed leases; sole mutable ledger
                            // borrow prevents any intervening owner transition.
                            assert!(ledger.release_workspace_extent(lease).is_ok());
                        }
                    }
                    return Err(WorkspaceMemoryError::Capacity);
                }
            }
        }
        self.binding = Some(binding);
        self.usage = initial_usage;
        Ok(())
    }

    pub(crate) fn usage(&self) -> WorkspaceMemoryUsage {
        self.usage
    }

    /// Only the original boot transport owner calls this after its PTE/fence/scrub transaction
    /// has closed these exact pages. It never releases anonymous commitment or an arena lease.
    /// Before Frozen admission (and for C3), no parent charge has been installed.
    pub(crate) fn release_boot_transport_pages(&mut self, pages: u64) {
        if self.binding.is_some() {
            self.usage.virtual_pages = self.usage.virtual_pages.checked_sub(pages).unwrap();
            self.usage.resident_pages = self.usage.resident_pages.checked_sub(pages).unwrap();
        }
    }

    pub(crate) fn observe(
        &self,
        request: MemoryOperationRequest,
    ) -> Result<MemoryOperationReceipt, WorkspaceMemoryError> {
        self.validate_request(request)?;
        self.find_op(request)
            .map(|i| self.ops[i].unwrap().receipt())
    }

    /// The owner authenticates the stopped workspace and Frozen inventory before this call.
    /// Parsing is effect-free; a response observes this original journal, never a wire counter.
    /// Errors carry no terminal state and therefore cannot authorize a caller-side refund.
    #[cfg(any(test, feature = "c4-memory-import"))]
    pub(crate) fn exchange_page<D: WorkspaceMemoryDataPlane>(
        &mut self,
        ledger: &mut FrameLedger,
        page: &mut [u8; shared::workspace_memory_gateway::WORKSPACE_MEMORY_GATEWAY_PAGE_BYTES],
        data: &mut D,
    ) -> Result<(), shared::workspace_memory_gateway::WorkspaceMemoryGatewayError> {
        self.exchange_page_with_scratch(ledger, page, &mut [], data)
    }

    pub(crate) fn exchange_page_with_scratch<D: WorkspaceMemoryDataPlane>(
        &mut self,
        ledger: &mut FrameLedger,
        page: &mut [u8; shared::workspace_memory_gateway::WORKSPACE_MEMORY_GATEWAY_PAGE_BYTES],
        scratch: &mut [u8],
        data: &mut D,
    ) -> Result<(), shared::workspace_memory_gateway::WorkspaceMemoryGatewayError> {
        use shared::boot_resident_gateway::ResidentGatewayOwner;
        use shared::workspace_memory_gateway::{
            WorkspaceMemoryAction, WorkspaceMemoryGatewayError, WorkspaceMemoryPage,
            WorkspaceMemoryStatus,
        };
        let request = WorkspaceMemoryPage::parse_digest_verified(page)?;
        if request.owner() != ResidentGatewayOwner::SoS
            || request.status() != WorkspaceMemoryStatus::Request
        {
            return Err(WorkspaceMemoryGatewayError::InvalidCombination);
        }
        let parts = request.request_parts();
        if request.action() == WorkspaceMemoryAction::Read {
            scratch.fill(0);
        }
        let mut resident = None;
        let result = match request.action() {
            WorkspaceMemoryAction::Prepare => self.prepare(ledger, parts),
            WorkspaceMemoryAction::Commit if parts.method == MemoryMethod::Decommit => {
                self.commit_decommit(ledger, parts, data)
            }
            WorkspaceMemoryAction::Commit => self.commit(ledger, parts),
            WorkspaceMemoryAction::Abort => self.abort(ledger, parts),
            WorkspaceMemoryAction::Observe => self.observe(parts),
            WorkspaceMemoryAction::Release => self.release(ledger, parts, data),
            WorkspaceMemoryAction::Seal => self.seal(ledger, parts, data),
            WorkspaceMemoryAction::Write => self.write_cache_page(ledger, request, scratch, data),
            WorkspaceMemoryAction::Read => self.read_cache_page(ledger, request, scratch, data),
            WorkspaceMemoryAction::InitializePrivatePage => {
                self.initialize_private_page(ledger, request, scratch, data)
            }
            WorkspaceMemoryAction::AcknowledgePrivatePage => {
                self.acknowledge_private_page(ledger, request, data)
            }
            WorkspaceMemoryAction::Acknowledge => {
                self.acknowledge(ledger, parts)
                    .map(|state| MemoryOperationReceipt {
                        request: parts,
                        state,
                    })
            }
            WorkspaceMemoryAction::Materialize => {
                let page_index = request.page_index();
                self.materialize(ledger, parts, page_index, data)
                    .map(|backing| {
                        resident = Some(backing);
                        MemoryOperationReceipt {
                            request: parts,
                            state: self.ops[self.find_op(parts).unwrap()].unwrap().state,
                        }
                    })
            }
        };
        let (status, state) = match result {
            Ok(receipt) => (WorkspaceMemoryStatus::Success, Some(receipt.state)),
            Err(error) => {
                let status = match error {
                    WorkspaceMemoryError::InvalidRequest => WorkspaceMemoryStatus::InvalidRequest,
                    WorkspaceMemoryError::Stale | WorkspaceMemoryError::NotFound => {
                        WorkspaceMemoryStatus::Stale
                    }
                    WorkspaceMemoryError::Unbound | WorkspaceMemoryError::WrongState => {
                        WorkspaceMemoryStatus::WrongState
                    }
                    WorkspaceMemoryError::Conflict | WorkspaceMemoryError::Overlap => {
                        WorkspaceMemoryStatus::Conflict
                    }
                    WorkspaceMemoryError::Capacity | WorkspaceMemoryError::JournalFull => {
                        WorkspaceMemoryStatus::ResourceExhausted
                    }
                    WorkspaceMemoryError::InvalidBinding
                    | WorkspaceMemoryError::LedgerInvariant => WorkspaceMemoryStatus::Failed,
                };
                (status, None)
            }
        };
        // The request remains in the journal if the reply is lost. Re-encoding a canonical
        // response changes no quota, lease or operation identity.
        *page = if request.action() == WorkspaceMemoryAction::Read
            && status == WorkspaceMemoryStatus::Success
        {
            WorkspaceMemoryPage::cache_read_response(
                request,
                (&*scratch)
                    .try_into()
                    .map_err(|_| WorkspaceMemoryGatewayError::InvalidLength)?,
            )?
        } else if let Some(backing) = resident {
            WorkspaceMemoryPage::materialized_response(request, backing, state.unwrap())?
        } else {
            WorkspaceMemoryPage::response(request, status, state)?
        }
        .encode()?;
        Ok(())
    }

    fn read_cache_page<D: WorkspaceMemoryDataPlane>(
        &self,
        ledger: &FrameLedger,
        page: shared::workspace_memory_gateway::WorkspaceMemoryPage,
        scratch: &mut [u8],
        data: &D,
    ) -> Result<MemoryOperationReceipt, WorkspaceMemoryError> {
        use shared::workspace_memory_gateway::{
            WorkspaceResidentPage, WORKSPACE_MEMORY_RESIDENT_BASE,
        };
        let request = page.request_parts();
        self.validate_request(request)?;
        let op = self.find_op(request)?;
        let MemoryMethod::CacheResident { execute } = request.method else {
            return Err(WorkspaceMemoryError::WrongState);
        };
        let index = page.page_index();
        if self.ops[op].unwrap().state != MemoryOperationState::Sealed
            || index >= request.range.page_count
        {
            return Err(WorkspaceMemoryError::WrongState);
        }
        let slot = self
            .extent_slot(request.object, index / PAGES_PER_EXTENT)
            .ok_or(WorkspaceMemoryError::LedgerInvariant)?;
        let extent = self.extents[slot].as_ref().unwrap();
        let within = (index % PAGES_PER_EXTENT) as usize;
        let actual = WorkspaceResidentPage {
            guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE
                + slot as u64 * FRAME_BYTES as u64
                + within as u64 * PAGE_BYTES,
            lease_epoch: extent.lease.epoch(),
        };
        if extent.owners[within] != (op + 1) as u8
            || extent.resident[within / 64] & (1 << (within % 64)) == 0
            || page.resident() != Some(actual)
        {
            return Err(WorkspaceMemoryError::Stale);
        }
        if !ledger.owns_workspace_extent(&extent.lease) {
            return Err(WorkspaceMemoryError::LedgerInvariant);
        }
        let destination = scratch
            .try_into()
            .map_err(|_| WorkspaceMemoryError::InvalidRequest)?;
        data.preflight_sealed(slot, &extent.lease, execute)?;
        data.copy_cache_page(slot, &extent.lease, within, destination);
        Ok(self.ops[op].unwrap().receipt())
    }

    pub(crate) fn prepare(
        &mut self,
        ledger: &mut FrameLedger,
        request: MemoryOperationRequest,
    ) -> Result<MemoryOperationReceipt, WorkspaceMemoryError> {
        self.validate_request(request)?;
        match self.find_op(request) {
            Ok(i) => {
                let receipt = self.ops[i].unwrap();
                return if matches!(
                    receipt.state,
                    MemoryOperationState::Released | MemoryOperationState::Acknowledged
                ) {
                    Err(WorkspaceMemoryError::WrongState)
                } else {
                    Ok(receipt.receipt())
                };
            }
            Err(WorkspaceMemoryError::NotFound) => {}
            Err(e) => return Err(e),
        }
        if request.operation_id <= self.last_operation_id {
            return Err(WorkspaceMemoryError::Stale);
        }
        let slot = self
            .ops
            .iter()
            .position(Option::is_none)
            .ok_or(WorkspaceMemoryError::JournalFull)?;
        let mut next = self.usage;
        match request.method {
            MemoryMethod::VirtualReserve { .. } => {
                if self
                    .virtual_identity_high_water
                    .is_some_and(|(old_object, old_mapping)| {
                        !identity_pair_is_strictly_new(
                            old_object,
                            old_mapping,
                            request.object,
                            request.mapping,
                        )
                    })
                {
                    return Err(WorkspaceMemoryError::Stale);
                }
                // A live reservation still owns its slot and mapping identity. Released
                // identities require generation/epoch advancement before a new reservation.
                if self.ops.iter().flatten().any(|op| {
                    op.state == MemoryOperationState::Released
                        && matches!(op.request.method, MemoryMethod::VirtualReserve { .. })
                        && ((op.request.object.slot == request.object.slot
                            && request.object.generation <= op.request.object.generation)
                            || (op.request.mapping.id == request.mapping.id
                                && request.mapping.epoch <= op.request.mapping.epoch))
                }) {
                    return Err(WorkspaceMemoryError::Stale);
                }
                if self.ops.iter().flatten().any(|op| {
                    matches!(
                        op.state,
                        MemoryOperationState::Prepared | MemoryOperationState::Committed
                    ) && matches!(op.request.method, MemoryMethod::VirtualReserve { .. })
                        && (op.request.object.slot == request.object.slot
                            || op.request.mapping.id == request.mapping.id)
                }) {
                    return Err(WorkspaceMemoryError::Conflict);
                }
                next.virtual_pages = next
                    .virtual_pages
                    .checked_add(virtual_charge(request).unwrap())
                    .ok_or(WorkspaceMemoryError::Capacity)?;
            }
            MemoryMethod::PreserveCommit | MemoryMethod::CacheResident { .. } => {
                if !self.has_committed_virtual(request) {
                    return Err(WorkspaceMemoryError::Conflict);
                }
                let cache = matches!(request.method, MemoryMethod::CacheResident { .. });
                if self.ops.iter().flatten().any(|op| {
                    op.request.object == request.object
                        && op.request.method.owns_backing()
                        && matches!(
                            op.state,
                            MemoryOperationState::Prepared
                                | MemoryOperationState::Committed
                                | MemoryOperationState::Sealed
                        )
                        && (cache
                            || matches!(op.request.method, MemoryMethod::CacheResident { .. }))
                }) || cache
                    && !self.ops.iter().flatten().any(|op| {
                        op.state == MemoryOperationState::Committed
                            && matches!(op.request.method, MemoryMethod::VirtualReserve { .. })
                            && op.request.object == request.object
                            && op.request.mapping == request.mapping
                            && op.request.range == request.range
                    })
                {
                    return Err(WorkspaceMemoryError::Conflict);
                }
                // Actual Resident already includes materialized runtime slots. Add only each
                // promise's still-owned, unmaterialized pages from the original extents.
                let mut resident_demand = self.usage.resident_pages;
                for extent in self.extents.iter().flatten() {
                    self.preflight_extent(ledger, extent)?;
                    let unmaterialized = extent
                        .owners
                        .iter()
                        .enumerate()
                        .filter(|(page, owner)| {
                            **owner != 0 && extent.resident[page / 64] & (1u64 << (page % 64)) == 0
                        })
                        .count() as u64;
                    resident_demand = resident_demand
                        .checked_add(unmaterialized)
                        .ok_or(WorkspaceMemoryError::Capacity)?;
                }
                resident_demand = resident_demand
                    .checked_add(request.range.page_count)
                    .ok_or(WorkspaceMemoryError::Capacity)?;
                if resident_demand > self.binding.unwrap().limits.resident_pages {
                    return Err(WorkspaceMemoryError::Capacity);
                }
                if request.method == MemoryMethod::PreserveCommit {
                    next.preserve_pages = next
                        .preserve_pages
                        .checked_add(request.range.page_count)
                        .ok_or(WorkspaceMemoryError::Capacity)?;
                }
            }
            MemoryMethod::Decommit => {
                self.preflight_decommit(ledger, request)?;
            }
        }
        if !next.fits(self.binding.unwrap().limits) {
            return Err(WorkspaceMemoryError::Capacity);
        }
        if request.method.owns_backing() {
            // Bound the work before scanning any pages; huge requests cannot run an unbounded
            // loop or allocate first and discover metadata exhaustion afterwards.
            let range = extent_range(request);
            if range.end() - range.start() + 1 > EXTENTS as u64 {
                return Err(WorkspaceMemoryError::JournalFull);
            }
            let mut needed = 0usize;
            for base in extent_range(request) {
                if let Some(i) = self.extent_slot(request.object, base) {
                    let e = self.extents[i].as_ref().unwrap();
                    self.preflight_extent(ledger, e)?;
                    if Self::bits_overlap(e, request) {
                        return Err(WorkspaceMemoryError::Overlap);
                    }
                } else {
                    needed += 1;
                }
            }
            if needed > self.extents.iter().filter(|e| e.is_none()).count() {
                return Err(WorkspaceMemoryError::JournalFull);
            }
            if needed > ledger.stats().free {
                return Err(WorkspaceMemoryError::Capacity);
            }
            for base in extent_range(request) {
                if self.extent_slot(request.object, base).is_some() {
                    continue;
                }
                let i = self.extents.iter().position(Option::is_none).unwrap();
                let Some(lease) = ledger.claim_workspace_extent(1, request.workspace) else {
                    // Empty owner arrays identify only new, unexposed claims: every existing record
                    // has at least one Prepared/Committed owner. Roll back all and only these.
                    for e in &mut self.extents {
                        if e.as_ref()
                            .is_some_and(|e| e.owners.iter().all(|owner| *owner == 0))
                        {
                            assert!(ledger
                                .release_workspace_extent(e.take().unwrap().lease)
                                .is_ok());
                        }
                    }
                    return Err(WorkspaceMemoryError::Capacity);
                };
                self.extents[i] = Some(ExtentRecord {
                    object: request.object,
                    extent_base: base,
                    owners: [0; PAGES_PER_EXTENT as usize],
                    resident: [0; 8],
                    lease,
                });
            }
            // Infallible local publication after all quota, metadata and physical prechecks.
            for base in extent_range(request) {
                let i = self.extent_slot(request.object, base).unwrap();
                Self::set_owners(self.extents[i].as_mut().unwrap(), request, (slot + 1) as u8);
            }
        }
        let receipt = MemoryOperationReceipt {
            request,
            state: MemoryOperationState::Prepared,
        };
        self.usage = next;
        self.ops[slot] = Some(MemoryOperationRecord {
            request,
            state: receipt.state,
            private_init_cursor: request.range.base_page,
            private_init_nonce: [0; 32],
            private_init_phase: PrivateInitPhase::Idle,
        });
        self.last_operation_id = request.operation_id;
        if matches!(request.method, MemoryMethod::VirtualReserve { .. }) {
            self.virtual_identity_high_water = Some((request.object, request.mapping));
        }
        Ok(receipt)
    }

    /// Retire a terminal operation after the external owner acknowledges it. Acknowledged is a
    /// transient wire state and is never stored in the bounded operation journal.
    pub(crate) fn acknowledge(
        &mut self,
        ledger: &FrameLedger,
        request: MemoryOperationRequest,
    ) -> Result<MemoryOperationState, WorkspaceMemoryError> {
        self.validate_request(request)?;
        let index = match self.find_op(request) {
            Ok(index) => index,
            Err(WorkspaceMemoryError::NotFound)
                if request.operation_id <= self.last_operation_id =>
            {
                return Ok(MemoryOperationState::Acknowledged)
            }
            Err(error) => return Err(error),
        };
        let receipt = self.ops[index].unwrap();
        if receipt.state == MemoryOperationState::Prepared
            || (receipt.state == MemoryOperationState::Committed
                && matches!(
                    request.method,
                    MemoryMethod::VirtualReserve { .. }
                        | MemoryMethod::PreserveCommit
                        | MemoryMethod::CacheResident { .. }
                ))
            || receipt.state == MemoryOperationState::Sealed
        {
            return Err(WorkspaceMemoryError::WrongState);
        }
        for extent in self.extents.iter().flatten() {
            self.preflight_extent(ledger, extent)?;
            if extent.owners.iter().any(|tag| *tag == (index + 1) as u8) {
                return Err(WorkspaceMemoryError::LedgerInvariant);
            }
        }
        self.ops[index] = None;
        Ok(MemoryOperationState::Acknowledged)
    }

    pub(crate) fn commit(
        &mut self,
        ledger: &FrameLedger,
        request: MemoryOperationRequest,
    ) -> Result<MemoryOperationReceipt, WorkspaceMemoryError> {
        self.validate_request(request)?;
        if request.method == MemoryMethod::Decommit {
            return Err(WorkspaceMemoryError::WrongState);
        }
        let i = self.find_op(request)?;
        if matches!(
            self.ops[i].unwrap().state,
            MemoryOperationState::Aborted | MemoryOperationState::Released
        ) {
            return Err(WorkspaceMemoryError::WrongState);
        }
        self.preflight_backing(ledger, request)?;
        if self.ops[i].unwrap().state == MemoryOperationState::Sealed {
            return Ok(self.ops[i].unwrap().receipt());
        }
        self.ops[i].as_mut().unwrap().state = MemoryOperationState::Committed;
        Ok(self.ops[i].unwrap().receipt())
    }

    pub(crate) fn abort(
        &mut self,
        ledger: &mut FrameLedger,
        request: MemoryOperationRequest,
    ) -> Result<MemoryOperationReceipt, WorkspaceMemoryError> {
        self.validate_request(request)?;
        let i = self.find_op(request)?;
        match self.ops[i].unwrap().state {
            MemoryOperationState::Committed
            | MemoryOperationState::Sealed
            | MemoryOperationState::Released => return Err(WorkspaceMemoryError::WrongState),
            MemoryOperationState::Aborted => return Ok(self.ops[i].unwrap().receipt()),
            MemoryOperationState::Prepared => {}
            MemoryOperationState::Acknowledged => return Err(WorkspaceMemoryError::WrongState),
        }
        self.preflight_backing(ledger, request)?;
        match request.method {
            MemoryMethod::VirtualReserve { .. } => {
                self.usage.virtual_pages -= virtual_charge(request).unwrap();
            }
            MemoryMethod::PreserveCommit | MemoryMethod::CacheResident { .. } => {
                for base in extent_range(request) {
                    let i = self.extent_slot(request.object, base).unwrap();
                    let e = self.extents[i].as_mut().unwrap();
                    Self::set_owners(e, request, 0);
                    if e.owners.iter().all(|owner| *owner == 0) {
                        // This extent contains only unexposed Prepared slots. Any surviving
                        // Committed slots retain their owners until the separate Release path.
                        assert!(ledger
                            .release_workspace_extent(self.extents[i].take().unwrap().lease)
                            .is_ok());
                    }
                }
                if request.method == MemoryMethod::PreserveCommit {
                    self.usage.preserve_pages -= request.range.page_count;
                }
            }
            MemoryMethod::Decommit => {}
        }
        self.ops[i].as_mut().unwrap().state = MemoryOperationState::Aborted;
        Ok(self.ops[i].unwrap().receipt())
    }

    /// Release one exact original commitment after the trusted caller has closed its VS
    /// access domain. This is not Abort: the Released tombstone survives lost replies and
    /// cannot authorize another materialization. No quota or lease changes before every
    /// affected extent and the final accounting values have passed preflight.
    pub(crate) fn release<D: WorkspaceMemoryDataPlane>(
        &mut self,
        ledger: &mut FrameLedger,
        request: MemoryOperationRequest,
        data: &mut D,
    ) -> Result<MemoryOperationReceipt, WorkspaceMemoryError> {
        self.validate_request(request)?;
        if request.method == MemoryMethod::Decommit {
            return Err(WorkspaceMemoryError::WrongState);
        }
        let op = self.find_op(request)?;
        match self.ops[op].unwrap().state {
            MemoryOperationState::Released => return Ok(self.ops[op].unwrap().receipt()),
            MemoryOperationState::Committed | MemoryOperationState::Sealed => {}
            _ => return Err(WorkspaceMemoryError::WrongState),
        }
        self.preflight_backing(ledger, request)?;
        match request.method {
            MemoryMethod::VirtualReserve { .. } => {
                if self.ops.iter().flatten().any(|other| {
                    (matches!(
                        other.state,
                        MemoryOperationState::Prepared
                            | MemoryOperationState::Committed
                            | MemoryOperationState::Sealed
                    ) && other.request.method.owns_backing()
                        || other.state == MemoryOperationState::Prepared
                            && other.request.method == MemoryMethod::Decommit)
                        && (other.request.object == request.object
                            || other.request.mapping == request.mapping)
                }) || self
                    .extents
                    .iter()
                    .flatten()
                    .any(|e| e.object == request.object)
                {
                    return Err(WorkspaceMemoryError::WrongState);
                }
                self.usage.virtual_pages = self
                    .usage
                    .virtual_pages
                    .checked_sub(virtual_charge(request).unwrap())
                    .ok_or(WorkspaceMemoryError::LedgerInvariant)?;
            }
            MemoryMethod::PreserveCommit | MemoryMethod::CacheResident { .. } => {
                if self.pending_decommit_overlaps(request, None, Some((op + 1) as u8)) {
                    return Err(WorkspaceMemoryError::WrongState);
                }
                self.release_owned_pages(ledger, request, Some((op + 1) as u8), data)?;
            }
            MemoryMethod::Decommit => unreachable!(),
        }
        self.ops[op].as_mut().unwrap().state = MemoryOperationState::Released;
        Ok(self.ops[op].unwrap().receipt())
    }

    /// Commit the original prepared discard after SoS has closed every VS access in the range.
    /// Its terminal Committed receipt records the discard, never a new Preserve promise.
    pub(crate) fn commit_decommit<D: WorkspaceMemoryDataPlane>(
        &mut self,
        ledger: &mut FrameLedger,
        request: MemoryOperationRequest,
        data: &mut D,
    ) -> Result<MemoryOperationReceipt, WorkspaceMemoryError> {
        self.validate_request(request)?;
        if request.method != MemoryMethod::Decommit {
            return Err(WorkspaceMemoryError::InvalidRequest);
        }
        let op = self.find_op(request)?;
        match self.ops[op].unwrap().state {
            MemoryOperationState::Committed => return Ok(self.ops[op].unwrap().receipt()),
            MemoryOperationState::Prepared => {}
            MemoryOperationState::Acknowledged => return Err(WorkspaceMemoryError::WrongState),
            _ => return Err(WorkspaceMemoryError::WrongState),
        }
        self.preflight_backing(ledger, request)?;
        let mut affected_sources = [0u64; 4];
        for e in self.extents.iter().flatten().filter(|e| {
            e.object == request.object && extent_range(request).contains(&e.extent_base)
        }) {
            for page in Self::bit_range(e, request) {
                let source = e.owners[page] as usize - 1;
                affected_sources[source / 64] |= 1u64 << (source % 64);
            }
        }
        self.release_owned_pages(ledger, request, None, data)?;
        // Empty source commitments are terminal; surviving sources keep their immutable range
        // and only their still-owned slots. Recommit can therefore reuse a discarded subrange.
        for index in 0..OPS {
            if affected_sources[index / 64] & (1u64 << (index % 64)) != 0
                && self.ops[index].is_some_and(|source| {
                    source.state == MemoryOperationState::Committed
                        && source.request.method == MemoryMethod::PreserveCommit
                })
                && !self
                    .extents
                    .iter()
                    .flatten()
                    .any(|e| e.owners.contains(&((index + 1) as u8)))
            {
                self.ops[index].as_mut().unwrap().state = MemoryOperationState::Released;
            }
        }
        self.ops[op].as_mut().unwrap().state = MemoryOperationState::Committed;
        Ok(self.ops[op].unwrap().receipt())
    }

    /// One complete preflight and one infallible data-plane pass. Source Release selects only
    /// its current owner tags; Decommit selects the entire prepared range across source ops.
    fn release_owned_pages<D: WorkspaceMemoryDataPlane>(
        &mut self,
        ledger: &mut FrameLedger,
        request: MemoryOperationRequest,
        owner: Option<u8>,
        data: &mut D,
    ) -> Result<(), WorkspaceMemoryError> {
        let mut released = 0u64;
        let mut resident_released = 0u64;
        for (slot, e) in self
            .extents
            .iter()
            .enumerate()
            .filter_map(|(i, e)| e.as_ref().map(|e| (i, e)))
        {
            if e.object != request.object || !extent_range(request).contains(&e.extent_base) {
                continue;
            }
            self.preflight_extent(ledger, e)?;
            let mut affected = false;
            for page in Self::bit_range(e, request)
                .filter(|page| owner.is_none_or(|tag| e.owners[*page] == tag))
            {
                if e.owners[page] == 0 {
                    return Err(WorkspaceMemoryError::LedgerInvariant);
                }
                released += 1;
                resident_released += u64::from(e.resident[page / 64] & (1u64 << (page % 64)) != 0);
                affected = true;
            }
            if affected {
                self.preflight_data(data, slot, e)?;
            }
        }
        if released == 0 || owner.is_none() && released != request.range.page_count {
            return Err(WorkspaceMemoryError::LedgerInvariant);
        }
        let next = WorkspaceMemoryUsage {
            virtual_pages: self.usage.virtual_pages,
            preserve_pages: self
                .usage
                .preserve_pages
                .checked_sub(
                    if matches!(request.method, MemoryMethod::CacheResident { .. }) {
                        0
                    } else {
                        released
                    },
                )
                .ok_or(WorkspaceMemoryError::LedgerInvariant)?,
            resident_pages: self
                .usage
                .resident_pages
                .checked_sub(resident_released)
                .ok_or(WorkspaceMemoryError::LedgerInvariant)?,
        };
        for slot in 0..EXTENTS {
            let Some(e) = self.extents[slot].as_ref() else {
                continue;
            };
            if e.object != request.object || !extent_range(request).contains(&e.extent_base) {
                continue;
            }
            let range = Self::bit_range(e, request);
            let selected = |page: usize| {
                range.contains(&page) && owner.is_none_or(|tag| e.owners[page] == tag)
            };
            if !range.clone().any(selected) {
                continue;
            }
            let mut remaining = e.owners;
            let mut resident = e.resident;
            for page in range.clone().filter(|page| selected(*page)) {
                remaining[page] = 0;
                resident[page / 64] &= !(1u64 << (page % 64));
            }
            let empty = remaining.iter().all(|tag| *tag == 0);
            let retain_mapping = resident != [0; 8];
            let mut mapped = e.resident != [0; 8];
            if empty {
                data.commit_release(slot, &e.lease, range, mapped, false, true);
            } else {
                // Partial decommit can leave holes owned by newer operations. Scrub each
                // contiguous selected run, never the enclosing original source range.
                let mut page = range.start;
                while page < range.end {
                    if !selected(page) {
                        page += 1;
                        continue;
                    }
                    let begin = page;
                    while page < range.end && selected(page) {
                        page += 1;
                    }
                    data.commit_release(slot, &e.lease, begin..page, mapped, retain_mapping, false);
                    mapped = retain_mapping;
                }
            }
            if empty {
                assert!(ledger
                    .release_workspace_extent(self.extents[slot].take().unwrap().lease)
                    .is_ok());
            } else {
                let e = self.extents[slot].as_mut().unwrap();
                e.owners = remaining;
                e.resident = resident;
            }
        }
        self.usage = next;
        Ok(())
    }

    /// Seal only one whole-object cache operation. Its extents cannot contain sibling owners;
    /// all admitted pages must be actually materialized. No content hash or Native execution
    /// policy is inferred here: the trusted source producer validates those before requesting it.
    pub(crate) fn seal<D: WorkspaceMemoryDataPlane>(
        &mut self,
        ledger: &FrameLedger,
        request: MemoryOperationRequest,
        data: &mut D,
    ) -> Result<MemoryOperationReceipt, WorkspaceMemoryError> {
        self.validate_request(request)?;
        let MemoryMethod::CacheResident { execute } = request.method else {
            return Err(WorkspaceMemoryError::InvalidRequest);
        };
        let op = self.find_op(request)?;
        let state = self.ops[op].unwrap().state;
        if !matches!(
            state,
            MemoryOperationState::Committed | MemoryOperationState::Sealed
        ) {
            return Err(WorkspaceMemoryError::WrongState);
        }
        self.preflight_backing(ledger, request)?;
        for base in extent_range(request) {
            let slot = self.extent_slot(request.object, base).unwrap();
            let extent = self.extents[slot].as_ref().unwrap();
            if extent
                .owners
                .iter()
                .any(|tag| *tag != 0 && *tag != (op + 1) as u8)
                || Self::bit_range(extent, request).any(|page| {
                    extent.owners[page] != (op + 1) as u8
                        || extent.resident[page / 64] & (1u64 << (page % 64)) == 0
                })
            {
                return Err(WorkspaceMemoryError::WrongState);
            }
            if state == MemoryOperationState::Sealed {
                data.preflight_sealed(slot, &extent.lease, execute)?;
            } else {
                data.preflight(slot, &extent.lease, true)?;
            }
        }
        if state == MemoryOperationState::Sealed {
            return Ok(self.ops[op].unwrap().receipt());
        }
        // All extents, resident pages and current writable leaves were fixed before the first
        // permission change. The infallible data plane fences before this sole state commit.
        for base in extent_range(request) {
            let slot = self.extent_slot(request.object, base).unwrap();
            data.commit_seal(slot, &self.extents[slot].as_ref().unwrap().lease, execute);
        }
        self.ops[op].as_mut().unwrap().state = MemoryOperationState::Sealed;
        Ok(self.ops[op].unwrap().receipt())
    }

    fn extent_access(&self, extent: &ExtentRecord) -> WorkspaceExtentAccess {
        let tag = *extent.owners.iter().find(|tag| **tag != 0).unwrap();
        let source = self.ops[tag as usize - 1].unwrap();
        match (source.state, source.request.method) {
            (MemoryOperationState::Sealed, MemoryMethod::CacheResident { execute }) => {
                WorkspaceExtentAccess::Sealed { execute }
            }
            _ => WorkspaceExtentAccess::Mutable,
        }
    }

    fn preflight_data<D: WorkspaceMemoryDataPlane>(
        &self,
        data: &D,
        slot: usize,
        extent: &ExtentRecord,
    ) -> Result<(), WorkspaceMemoryError> {
        match self.extent_access(extent) {
            WorkspaceExtentAccess::Mutable => {
                data.preflight(slot, &extent.lease, extent.resident != [0; 8])
            }
            WorkspaceExtentAccess::Sealed { execute } => {
                data.preflight_sealed(slot, &extent.lease, execute)
            }
        }
    }

    pub(crate) fn materialize<D: WorkspaceMemoryDataPlane>(
        &mut self,
        ledger: &FrameLedger,
        request: MemoryOperationRequest,
        page_index: u64,
        data: &mut D,
    ) -> Result<shared::workspace_memory_gateway::WorkspaceResidentPage, WorkspaceMemoryError> {
        use shared::workspace_memory_gateway::{
            WorkspaceResidentPage, WORKSPACE_MEMORY_RESIDENT_BASE,
        };
        self.validate_request(request)?;
        let op = self.find_op(request)?;
        if !request.method.owns_backing()
            || !matches!(
                self.ops[op].unwrap().state,
                MemoryOperationState::Committed | MemoryOperationState::Sealed
            )
        {
            return Err(WorkspaceMemoryError::WrongState);
        }
        if page_index < request.range.base_page
            || page_index >= request.range.base_page + request.range.page_count
        {
            return Err(WorkspaceMemoryError::InvalidRequest);
        }
        self.preflight_backing(ledger, request)?;
        let slot = self
            .extent_slot(request.object, page_index / PAGES_PER_EXTENT)
            .ok_or(WorkspaceMemoryError::LedgerInvariant)?;
        let extent = self.extents[slot].as_ref().unwrap();
        let page = (page_index % PAGES_PER_EXTENT) as usize;
        if extent.owners[page] != (op + 1) as u8
            || self.pending_decommit_overlaps(
                MemoryOperationRequest {
                    range: PageRange {
                        base_page: page_index,
                        page_count: 1,
                    },
                    ..request
                },
                None,
                None,
            )
        {
            return Err(WorkspaceMemoryError::WrongState);
        }
        let bit = 1u64 << (page % 64);
        let mapped = extent.resident != [0; 8];
        // Even replay must verify the actual owner/leaf, rather than return a stale observation.
        self.preflight_data(data, slot, extent)?;
        let result = WorkspaceResidentPage {
            guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE
                + slot as u64 * FRAME_BYTES as u64
                + page as u64 * PAGE_BYTES,
            lease_epoch: extent.lease.epoch(),
        };
        if extent.resident[page / 64] & bit != 0 {
            return Ok(result);
        }
        if self.ops[op].unwrap().state == MemoryOperationState::Sealed {
            return Err(WorkspaceMemoryError::LedgerInvariant);
        }
        let next = self
            .usage
            .resident_pages
            .checked_add(1)
            .filter(|n| *n <= self.binding.unwrap().limits.resident_pages)
            .ok_or(WorkspaceMemoryError::LedgerInvariant)?;
        // No allocation/quota decision remains after Preserve admission. Zero (whole extent on
        // first exposure, this page otherwise), publish G-stage, fence, then publish exact facts.
        data.commit_materialize(slot, &extent.lease, page, mapped);
        self.extents[slot].as_mut().unwrap().resident[page / 64] |= bit;
        self.usage.resident_pages = next;
        Ok(result)
    }

    /// Authenticate the original committed Preserve and exact materialized mutable page.
    /// HS proves physical ownership; Building/no exposed VS PTE remains the kernel's proof.
    fn private_init_page_location<D: WorkspaceMemoryDataPlane>(
        &self,
        ledger: &FrameLedger,
        page: shared::workspace_memory_gateway::WorkspaceMemoryPage,
        data: &D,
    ) -> Result<(usize, usize, usize), WorkspaceMemoryError> {
        use shared::workspace_memory_gateway::{
            WorkspaceResidentPage, WORKSPACE_MEMORY_RESIDENT_BASE,
        };
        let request = page.request_parts();
        self.validate_request(request)?;
        let op = self.find_op(request)?;
        let index = page.page_index();
        if request.method != MemoryMethod::PreserveCommit
            || self.ops[op].unwrap().state != MemoryOperationState::Committed
            || index < request.range.base_page
            || index >= request.range.base_page + request.range.page_count
        {
            return Err(WorkspaceMemoryError::WrongState);
        }
        self.preflight_backing(ledger, request)?;
        let slot = self
            .extent_slot(request.object, index / PAGES_PER_EXTENT)
            .ok_or(WorkspaceMemoryError::LedgerInvariant)?;
        let extent = self.extents[slot].as_ref().unwrap();
        let within = (index % PAGES_PER_EXTENT) as usize;
        let actual = WorkspaceResidentPage {
            guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE
                + slot as u64 * FRAME_BYTES as u64
                + within as u64 * PAGE_BYTES,
            lease_epoch: extent.lease.epoch(),
        };
        if extent.owners[within] != (op + 1) as u8
            || extent.resident[within / 64] & (1 << (within % 64)) == 0
            || page.resident() != Some(actual)
        {
            return Err(WorkspaceMemoryError::Stale);
        }
        if !ledger.owns_workspace_extent(&extent.lease) {
            return Err(WorkspaceMemoryError::LedgerInvariant);
        }
        data.preflight(slot, &extent.lease, true)?;
        Ok((op, slot, within))
    }

    fn initialize_private_page<D: WorkspaceMemoryDataPlane>(
        &mut self,
        ledger: &FrameLedger,
        page: shared::workspace_memory_gateway::WorkspaceMemoryPage,
        scratch: &[u8],
        data: &mut D,
    ) -> Result<MemoryOperationReceipt, WorkspaceMemoryError> {
        use shared::workspace_memory_gateway::{private_page_init_digest, WorkspaceMemoryAction};
        if page.action() != WorkspaceMemoryAction::InitializePrivatePage {
            return Err(WorkspaceMemoryError::InvalidRequest);
        }
        let bytes = scratch
            .get(..page.payload_bytes() as usize)
            .filter(|b| !b.is_empty() && b.len() <= PAGE_BYTES as usize)
            .ok_or(WorkspaceMemoryError::InvalidRequest)?;
        if private_page_init_digest(bytes) != page.payload_digest() {
            return Err(WorkspaceMemoryError::InvalidRequest);
        }
        let (op, slot, within) = self.private_init_page_location(ledger, page, data)?;
        let current = self.ops[op].as_mut().unwrap();
        if page.page_index() != current.private_init_cursor {
            return Err(WorkspaceMemoryError::WrongState);
        }
        match current.private_init_phase {
            PrivateInitPhase::Applied => {
                if current.private_init_nonce != page.message_digest() {
                    return Err(WorkspaceMemoryError::Conflict);
                }
                return Ok(current.receipt());
            }
            PrivateInitPhase::Intent => {
                // No recoverable return occurs between intent and the infallible copy. A
                // surviving Intent cannot be inferred Applied or rewritten with another body.
                return Err(WorkspaceMemoryError::WrongState);
            }
            PrivateInitPhase::Idle | PrivateInitPhase::Acknowledged => {}
        }
        current.private_init_nonce = page.message_digest();
        current.private_init_phase = PrivateInitPhase::Intent;
        let extent = self.extents[slot].as_ref().unwrap();
        data.commit_initialized_private_page(slot, &extent.lease, within, bytes);
        let current = self.ops[op].as_mut().unwrap();
        current.private_init_phase = PrivateInitPhase::Applied;
        Ok(current.receipt())
    }

    fn acknowledge_private_page<D: WorkspaceMemoryDataPlane>(
        &mut self,
        ledger: &FrameLedger,
        page: shared::workspace_memory_gateway::WorkspaceMemoryPage,
        data: &D,
    ) -> Result<MemoryOperationReceipt, WorkspaceMemoryError> {
        use shared::workspace_memory_gateway::WorkspaceMemoryAction;
        if page.action() != WorkspaceMemoryAction::AcknowledgePrivatePage {
            return Err(WorkspaceMemoryError::InvalidRequest);
        }
        let (op, _, _) = self.private_init_page_location(ledger, page, data)?;
        let current = self.ops[op].as_mut().unwrap();
        if current.private_init_nonce != page.payload_digest() {
            return Err(WorkspaceMemoryError::Conflict);
        }
        if current.private_init_phase == PrivateInitPhase::Acknowledged
            && page.page_index().checked_add(1) == Some(current.private_init_cursor)
        {
            return Ok(current.receipt());
        }
        if current.private_init_phase != PrivateInitPhase::Applied
            || page.page_index() != current.private_init_cursor
        {
            return Err(WorkspaceMemoryError::WrongState);
        }
        current.private_init_cursor += 1; // validated page range cannot overflow
        current.private_init_phase = PrivateInitPhase::Acknowledged;
        Ok(current.receipt())
    }

    /// Write only an exact live mutable cache page. This consumes no quota and allocates no
    /// frame; the original operation/extent owners keep all backing and closure obligations.
    fn write_cache_page<D: WorkspaceMemoryDataPlane>(
        &mut self,
        ledger: &FrameLedger,
        page: shared::workspace_memory_gateway::WorkspaceMemoryPage,
        scratch: &[u8],
        data: &mut D,
    ) -> Result<MemoryOperationReceipt, WorkspaceMemoryError> {
        use shared::workspace_memory_gateway::{
            cache_page_write_digest, WorkspaceMemoryAction, WorkspaceResidentPage,
            WORKSPACE_MEMORY_RESIDENT_BASE,
        };
        let request = page.request_parts();
        self.validate_request(request)?;
        let op = self.find_op(request)?;
        let index = page.page_index();
        if page.action() != WorkspaceMemoryAction::Write
            || !matches!(request.method, MemoryMethod::CacheResident { .. })
            || self.ops[op].unwrap().state != MemoryOperationState::Committed
            || index >= request.range.page_count
        {
            return Err(WorkspaceMemoryError::WrongState);
        }
        let bytes = scratch
            .get(..page.payload_bytes() as usize)
            .filter(|bytes| !bytes.is_empty() && bytes.len() <= PAGE_BYTES as usize)
            .ok_or(WorkspaceMemoryError::InvalidRequest)?;
        if cache_page_write_digest(bytes) != page.payload_digest() {
            return Err(WorkspaceMemoryError::InvalidRequest);
        }
        let slot = self
            .extent_slot(request.object, index / PAGES_PER_EXTENT)
            .ok_or(WorkspaceMemoryError::LedgerInvariant)?;
        let extent = self.extents[slot].as_ref().unwrap();
        let within = (index % PAGES_PER_EXTENT) as usize;
        let actual = WorkspaceResidentPage {
            guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE
                + slot as u64 * FRAME_BYTES as u64
                + within as u64 * PAGE_BYTES,
            lease_epoch: extent.lease.epoch(),
        };
        if extent.owners[within] != (op + 1) as u8
            || extent.resident[within / 64] & (1 << (within % 64)) == 0
            || page.resident() != Some(actual)
        {
            return Err(WorkspaceMemoryError::Stale);
        }
        if !ledger.owns_workspace_extent(&extent.lease) {
            return Err(WorkspaceMemoryError::LedgerInvariant);
        }
        data.preflight(slot, &extent.lease, true)?;
        data.commit_cache_write(slot, &extent.lease, within, bytes);
        Ok(self.ops[op].unwrap().receipt())
    }

    /// Read-only projection used by the original G-stage owner to authenticate every tail leaf.
    /// It exposes neither a copied lease nor mutation authority; empty slots still require zero.
    pub(crate) fn mapped_extent(
        &self,
        ledger: &FrameLedger,
        workspace: WorkspaceResourceIdentity,
        slot: usize,
    ) -> Result<Option<(&WorkspaceFrameLease, WorkspaceExtentAccess)>, WorkspaceMemoryError> {
        if self
            .binding
            .is_some_and(|b| b.physical_workspace != workspace)
        {
            return Err(WorkspaceMemoryError::Stale);
        }
        let Some(extent) = self.extents.get(slot).and_then(Option::as_ref) else {
            return Ok(None);
        };
        if self.binding.is_none()
            || extent.lease.workspace() != workspace
            || !ledger.owns_workspace_extent(&extent.lease)
            || self.preflight_extent(ledger, extent).is_err()
        {
            return Err(WorkspaceMemoryError::LedgerInvariant);
        }
        Ok((extent.resident != [0; 8]).then_some((&extent.lease, self.extent_access(extent))))
    }

    fn validate_request(&self, r: MemoryOperationRequest) -> Result<(), WorkspaceMemoryError> {
        let b = self.binding.ok_or(WorkspaceMemoryError::Unbound)?;
        if r.machine_policy_epoch != b.machine_policy_epoch
            || r.boot_generation != b.boot_generation
            || r.logical_workspace_id != b.logical_workspace_id
            || r.logical_workspace_generation != b.logical_workspace_generation
            || r.workspace != b.physical_workspace
        {
            return Err(WorkspaceMemoryError::Stale);
        }
        if r.operation_id == 0
            || r.object.generation == 0
            || r.mapping.id == 0
            || r.mapping.epoch == 0
            || r.range.page_count == 0
            || !r
                .range
                .base_page
                .checked_add(r.range.page_count)
                .is_some_and(|end| end <= MAX_PAGES)
            || !virtual_charge(r).is_some_and(|n| n <= MAX_PAGES)
            || matches!(r.method, MemoryMethod::CacheResident { .. }) && r.range.base_page != 0
        {
            return Err(WorkspaceMemoryError::InvalidRequest);
        }
        Ok(())
    }

    fn find_op(&self, r: MemoryOperationRequest) -> Result<usize, WorkspaceMemoryError> {
        let i = self
            .ops
            .iter()
            .position(|op| op.is_some_and(|op| op.request.operation_id == r.operation_id))
            .ok_or(WorkspaceMemoryError::NotFound)?;
        if self.ops[i].unwrap().request != r {
            return Err(WorkspaceMemoryError::Conflict);
        }
        Ok(i)
    }

    fn has_committed_virtual(&self, r: MemoryOperationRequest) -> bool {
        self.ops.iter().flatten().any(|op| {
            op.state == MemoryOperationState::Committed
                && matches!(op.request.method, MemoryMethod::VirtualReserve { .. })
                && op.request.object == r.object
                && op.request.mapping == r.mapping
                && op.request.range.base_page <= r.range.base_page
                && r.range.base_page + r.range.page_count
                    <= op.request.range.base_page + op.request.range.page_count
        })
    }

    fn extent_slot(&self, object: MemoryObjectIdentity, base: u64) -> Option<usize> {
        self.extents.iter().position(|e| {
            e.as_ref()
                .is_some_and(|e| e.object == object && e.extent_base == base)
        })
    }

    fn bit_range(e: &ExtentRecord, r: MemoryOperationRequest) -> core::ops::Range<usize> {
        let base = e.extent_base * PAGES_PER_EXTENT;
        let start = r.range.base_page.max(base) - base;
        let end = (r.range.base_page + r.range.page_count).min(base + PAGES_PER_EXTENT) - base;
        start as usize..end as usize
    }

    fn bits_overlap(e: &ExtentRecord, r: MemoryOperationRequest) -> bool {
        Self::bit_range(e, r).any(|page| e.owners[page] != 0)
    }

    fn set_owners(e: &mut ExtentRecord, r: MemoryOperationRequest, owner: u8) {
        for page in Self::bit_range(e, r) {
            e.owners[page] = owner;
        }
    }

    fn pending_decommit_overlaps(
        &self,
        request: MemoryOperationRequest,
        except: Option<u64>,
        owner: Option<u8>,
    ) -> bool {
        self.ops.iter().flatten().any(|op| {
            op.request.method == MemoryMethod::Decommit
                && op.state == MemoryOperationState::Prepared
                && Some(op.request.operation_id) != except
                && op.request.object == request.object
                && op.request.mapping == request.mapping
                && op.request.range.base_page < request.range.base_page + request.range.page_count
                && request.range.base_page
                    < op.request.range.base_page + op.request.range.page_count
                && owner.is_none_or(|tag| {
                    self.extents.iter().flatten().any(|e| {
                        e.object == request.object
                            && extent_range(op.request).contains(&e.extent_base)
                            && Self::bit_range(e, op.request).any(|page| e.owners[page] == tag)
                    })
                })
        })
    }

    fn preflight_extent(
        &self,
        ledger: &FrameLedger,
        e: &ExtentRecord,
    ) -> Result<(), WorkspaceMemoryError> {
        if !ledger.owns_workspace_extent(&e.lease)
            || e.lease.workspace()
                != self
                    .binding
                    .ok_or(WorkspaceMemoryError::Unbound)?
                    .physical_workspace
        {
            return Err(WorkspaceMemoryError::LedgerInvariant);
        }
        for (page, tag) in e.owners.iter().copied().enumerate() {
            let resident = e.resident[page / 64] & (1u64 << (page % 64)) != 0;
            if tag == 0 {
                if resident {
                    return Err(WorkspaceMemoryError::LedgerInvariant);
                }
                continue;
            }
            let source = self
                .ops
                .get(tag as usize - 1)
                .and_then(|source| *source)
                .ok_or(WorkspaceMemoryError::LedgerInvariant)?;
            let index = e.extent_base * PAGES_PER_EXTENT + page as u64;
            if !source.request.method.owns_backing()
                || !matches!(
                    source.state,
                    MemoryOperationState::Prepared
                        | MemoryOperationState::Committed
                        | MemoryOperationState::Sealed
                )
                || resident
                    && !matches!(
                        source.state,
                        MemoryOperationState::Committed | MemoryOperationState::Sealed
                    )
                || source.state == MemoryOperationState::Sealed
                    && (!matches!(source.request.method, MemoryMethod::CacheResident { .. })
                        || !resident
                        || e.owners.iter().any(|other| *other != 0 && *other != tag))
                || source.request.object != e.object
                || source.request.workspace != e.lease.workspace()
                || index < source.request.range.base_page
                || index >= source.request.range.base_page + source.request.range.page_count
            {
                return Err(WorkspaceMemoryError::LedgerInvariant);
            }
        }
        Ok(())
    }

    fn preflight_decommit(
        &self,
        ledger: &FrameLedger,
        r: MemoryOperationRequest,
    ) -> Result<(), WorkspaceMemoryError> {
        if !self.has_committed_virtual(r)
            || extent_range(r).end() - extent_range(r).start() + 1 > EXTENTS as u64
        {
            return Err(WorkspaceMemoryError::InvalidRequest);
        }
        if self.pending_decommit_overlaps(r, Some(r.operation_id), None) {
            return Err(WorkspaceMemoryError::Overlap);
        }
        for base in extent_range(r) {
            let i = self
                .extent_slot(r.object, base)
                .ok_or(WorkspaceMemoryError::WrongState)?;
            let e = self.extents[i].as_ref().unwrap();
            self.preflight_extent(ledger, e)?;
            for page in Self::bit_range(e, r) {
                let source = e.owners[page]
                    .checked_sub(1)
                    .and_then(|index| self.ops[index as usize])
                    .ok_or(WorkspaceMemoryError::WrongState)?;
                if source.state != MemoryOperationState::Committed
                    || source.request.method != MemoryMethod::PreserveCommit
                    || source.request.mapping != r.mapping
                {
                    return Err(WorkspaceMemoryError::WrongState);
                }
            }
        }
        Ok(())
    }

    fn preflight_backing(
        &self,
        ledger: &FrameLedger,
        r: MemoryOperationRequest,
    ) -> Result<(), WorkspaceMemoryError> {
        for lease in self.recovery.iter().flatten() {
            if !ledger.owns_workspace_extent(lease) {
                return Err(WorkspaceMemoryError::LedgerInvariant);
            }
        }
        if r.method == MemoryMethod::Decommit {
            return self.preflight_decommit(ledger, r);
        }
        if r.method.owns_backing() {
            let op = self.find_op(r)?;
            let mut owned = 0u64;
            for e in self.extents.iter().flatten() {
                if e.owners.contains(&((op + 1) as u8)) {
                    self.preflight_extent(ledger, e)?;
                    owned += e
                        .owners
                        .iter()
                        .filter(|tag| **tag == (op + 1) as u8)
                        .count() as u64;
                }
            }
            if owned == 0
                || owned > r.range.page_count
                || self.ops[op].unwrap().state == MemoryOperationState::Prepared
                    && owned != r.range.page_count
                || matches!(r.method, MemoryMethod::CacheResident { .. })
                    && owned != r.range.page_count
            {
                return Err(WorkspaceMemoryError::LedgerInvariant);
            }
        }
        Ok(())
    }
}
