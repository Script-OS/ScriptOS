//! SYSTEM MM temporary boot import window 的唯一机械 journal。
//!
//! 本模块不创建第二套页权威：backing/content/attachment/recycle 全部进入
//! [`ResidentPageAuthority`]，PTE/ASID/fence 全部进入 [`StartCommitAuthority`] 内的
//! [`crate::vm::VmCore`]。它只拥有跨两者的线性 transaction token 与 late-bound
//! StartFact/handoff identity，确保 transport 不伪装成 MemoryObject/MappingRecord。

use core::mem::MaybeUninit;

use shared::kernel_abi::KernelStatus;

use crate::{
    boot_memory_handoff::BootMemoryHandoffArmedFact,
    capability::ObjectRef,
    fault::{
        BootTransportBackingReceipt, BootTransportContentReceipt, BootTransportPageFact,
        BootTransportPageIdentity, MaterializingBootTransportPage, PreparedBootTransportRetire,
        PreparedBootTransportSlot, ResidentPageAuthority, ResidentScrubRequest,
        ScrubbedResidentReceipt,
    },
    lifecycle::{
        AddressSpaceId, BootGenerationId, BootImportWindowProjection,
        PreparedBootImportWindowClose, PreparedBootUnpublishedDetach, ProcessHandleTableAccess,
        ProcessPublicationAccess, RootRoleId, StartCommitAuthority, StartFact,
    },
    vm,
};

const BINDING_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootImportWindowBinding v1\0";

#[inline(never)]
unsafe fn write_repeated<T: Copy, const N: usize>(destination: *mut [T; N], value: T) {
    let elements = destination.cast::<T>();
    for index in 0..N {
        // SAFETY: the destination is the uninitialized field and each element is written once.
        unsafe { elements.add(index).write(value) };
    }
}

#[inline(never)]
unsafe fn write_none<T, const N: usize>(destination: *mut [Option<T>; N]) {
    let elements = destination.cast::<Option<T>>();
    for index in 0..N {
        // SAFETY: the destination is the uninitialized field and each element is written once.
        unsafe { elements.add(index).write(None) };
    }
}

#[inline(never)]
unsafe fn write_uninit<T, const N: usize>(destination: *mut [MaybeUninit<T>; N]) {
    let elements = destination.cast::<MaybeUninit<T>>();
    for index in 0..N {
        // SAFETY: the destination is the uninitialized field and each element is written once.
        unsafe { elements.add(index).write(MaybeUninit::uninit()) };
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootImportWindowPhase {
    Vacant,
    Building,
    PagesLive,
    Sealed,
    Armed,
    ClosePrepared,
    /// PTE 已清除且 translation closure 已完成，等待 HiveBase scrub receipts。
    Closing,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BootImportWindowPagePhase {
    Empty,
    Reserved,
    Materializing,
    VmBoundMaterializing,
    Live,
    Closing,
    Recycled,
}

/// 在任何 backing/PTE mutation 前即可确定的 binding seed。它不包含晚于布局 seal
/// 才形成的 StartFact、InitialHandleTable snapshot 或 handoff object。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootImportWindowSeed {
    generation: BootGenerationId,
    bundle_digest: [u8; 32],
    source_lease_epoch: u64,
    mm_role: RootRoleId,
    mm_address_space: AddressSpaceId,
    gva: u64,
    exact_bytes: u64,
    schema_revision: u32,
    transfer_digest: [u8; 32],
}

impl BootImportWindowSeed {
    #[allow(clippy::too_many_arguments)]
    pub(crate) const fn new(
        generation: BootGenerationId,
        bundle_digest: [u8; 32],
        source_lease_epoch: u64,
        mm_role: RootRoleId,
        mm_address_space: AddressSpaceId,
        gva: u64,
        exact_bytes: u64,
        schema_revision: u32,
        transfer_digest: [u8; 32],
    ) -> Option<Self> {
        if generation.raw() == 0
            || digest_is_zero(&bundle_digest)
            || source_lease_epoch == 0
            || mm_role.raw() == 0
            || mm_address_space.generation == 0
            || gva == 0
            || gva & (vm::PAGE_SIZE - 1) != 0
            || exact_bytes == 0
            || schema_revision == 0
            || digest_is_zero(&transfer_digest)
        {
            None
        } else {
            Some(Self {
                generation,
                bundle_digest,
                source_lease_epoch,
                mm_role,
                mm_address_space,
                gva,
                exact_bytes,
                schema_revision,
                transfer_digest,
            })
        }
    }

    fn mapped_bytes(self) -> Option<u64> {
        self.exact_bytes
            .checked_add(vm::PAGE_SIZE - 1)
            .map(|rounded| rounded & !(vm::PAGE_SIZE - 1))
    }
}

/// gateway 完成整窗 explicit encoding、尾页清零、逐页 write-window revoke 与
/// aggregate digest 校验后返回的一次性 seal receipt。
pub(crate) struct BootImportWindowSealReceipt {
    binding_digest: [u8; 32],
    page_count: u32,
    transfer_digest: [u8; 32],
    source_seal_epoch: u64,
}

impl BootImportWindowSealReceipt {
    pub(crate) const fn from_hivebase(
        binding_digest: [u8; 32],
        page_count: u32,
        transfer_digest: [u8; 32],
        source_seal_epoch: u64,
    ) -> Option<Self> {
        // Both digests arrive from this kernel's own seal request — binding_digest was finalized
        // by blake3 over the seed and transfer_digest by the materializer over the same stream —
        // so they are not re-checked for zero here; the HiveBase-returned seal epoch stays a
        // hard check.
        if page_count == 0 || source_seal_epoch == 0 {
            None
        } else {
            Some(Self {
                binding_digest,
                page_count,
                transfer_digest,
                source_seal_epoch,
            })
        }
    }
}

/// gateway acquisition/write 的 exact page request。它不携带物理 backing 地址，也不给调用者
/// 选择 resident id；page identity 由本 journal 与 resident authority 联合铸造。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootImportWindowPageRequest {
    identity: BootTransportPageIdentity,
    page: vm::ResidentPageId,
    byte_offset: u64,
    source_bytes: u32,
}

impl BootImportWindowPageRequest {
    pub(crate) const fn identity(self) -> BootTransportPageIdentity {
        self.identity
    }

    pub(crate) const fn page(self) -> vm::ResidentPageId {
        self.page
    }

    pub(crate) const fn byte_offset(self) -> u64 {
        self.byte_offset
    }

    pub(crate) const fn source_bytes(self) -> u32 {
        self.source_bytes
    }
}

/// Backing 已进入唯一 resident authority、VM leaf 也已绑定后，trusted writer
/// 获得的 exact content binding。它只暴露 receipt 绑定所需的 operation identity，
/// 不暴露物理地址或写映射。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootImportWindowContentBinding {
    identity: BootTransportPageIdentity,
    page: vm::ResidentPageId,
    backing_operation: u64,
    byte_offset: u64,
    source_bytes: u32,
}

impl BootImportWindowContentBinding {
    pub(crate) const fn identity(self) -> BootTransportPageIdentity {
        self.identity
    }

    pub(crate) const fn page(self) -> vm::ResidentPageId {
        self.page
    }

    pub(crate) const fn backing_operation(self) -> u64 {
        self.backing_operation
    }

    pub(crate) const fn byte_offset(self) -> u64 {
        self.byte_offset
    }

    pub(crate) const fn source_bytes(self) -> u32 {
        self.source_bytes
    }
}

/// Whole-window writer seal 的 kernel-derived request。HiveBase 只能据此返回
/// [`BootImportWindowSealReceipt`]，不能自选 binding、page count 或 transfer digest。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootImportWindowSealRequest {
    binding_digest: [u8; 32],
    page_count: u32,
    transfer_digest: [u8; 32],
}

impl BootImportWindowSealRequest {
    pub(crate) const fn binding_digest(self) -> [u8; 32] {
        self.binding_digest
    }

    pub(crate) const fn page_count(self) -> u32 {
        self.page_count
    }

    pub(crate) const fn transfer_digest(self) -> [u8; 32] {
        self.transfer_digest
    }
}

/// `ImportWindowDescribe(1)` 的 kernel-derived 结果。它是数据描述，不是映射或
/// backing capability；每次调用仍须通过 exact current StartFact/handoff 重查。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootImportWindowDescription {
    pub(crate) gva: u64,
    pub(crate) exact_bytes: u64,
    pub(crate) schema_revision: u32,
}

#[must_use = "a prepared import-window close must be committed inside the same mutation gate"]
pub(crate) struct PreparedBootImportWindowCommit {
    lifecycle: PreparedBootImportWindowClose,
    retry_phase: BootImportWindowPhase,
    page_count: usize,
}

/// Whole-root detach coupling for a sealed MM import window. The VM root detach owns the PTE
/// mutation; this wrapper only retains the exact lifecycle projection while the transport
/// retirements remain in the window journal.
#[must_use = "a prepared root-detach window must be committed in the same gate"]
pub(crate) struct PreparedBootImportWindowRootDetach {
    lifecycle: PreparedBootImportWindowClose,
    page_count: usize,
    root: vm::TableRef,
    asid: u16,
    target_harts: u64,
    leaf_count: u32,
    leaf_digest: [u8; 32],
}

/// Opaque per-page witness minted only from a prepared window token and its retained retirement
/// entry. Callers cannot provide an arbitrary resident identity to lifecycle fact construction.
pub(crate) struct PreparedBootImportWindowRootDetachPage<'a> {
    prepared: &'a PreparedBootImportWindowRootDetach,
    index: u32,
    page: vm::ResidentPageId,
}

impl PreparedBootImportWindowRootDetachPage<'_> {
    pub(crate) const fn gate(&self) -> &PreparedBootImportWindowClose {
        &self.prepared.lifecycle
    }

    pub(crate) const fn index(&self) -> u32 {
        self.index
    }

    pub(crate) const fn page(&self) -> vm::ResidentPageId {
        self.page
    }
}

#[must_use = "a prepared pre-seal import-window abort must be committed immediately"]
struct PreparedBootImportWindowBuildingAbort {
    source_phase: BootImportWindowPhase,
    page_count: usize,
}

/// One transport page's scrub/recycle step.  Keeping this token per page makes a failed
/// HiveBase scrub resumable from the exact Closing page without moving a prefix of receipts into
/// a temporary `[Option<_>; PAGES]` that would be lost on the first error.
#[must_use = "a prepared import-window page recycle must be committed immediately"]
pub(crate) struct PreparedBootImportWindowPageRecycle {
    index: usize,
    scrubbed: ScrubbedResidentReceipt,
}

/// 单代、单 SYSTEM MM window journal。`PAGES` 是 boot profile ceiling，不是 ABI。
#[must_use = "a boot import window must be closed or rolled back explicitly"]
pub(crate) struct BootImportWindowAuthority<const PAGES: usize> {
    phase: BootImportWindowPhase,
    seed: Option<BootImportWindowSeed>,
    binding_digest: [u8; 32],
    projection: Option<BootImportWindowProjection>,
    armed: Option<BootMemoryHandoffArmedFact>,
    page_count: usize,
    reserved_count: usize,
    live_count: usize,
    page_phases: [BootImportWindowPagePhase; PAGES],
    reserved: [MaybeUninit<PreparedBootTransportSlot>; PAGES],
    leaf_reservations: [MaybeUninit<vm::PreparedLeafReservation>; PAGES],
    materializing: [MaybeUninit<MaterializingBootTransportPage>; PAGES],
    prepared_maps: [MaybeUninit<vm::PreparedPageMap>; PAGES],
    facts: [Option<BootTransportPageFact>; PAGES],
    retirements: [MaybeUninit<PreparedBootTransportRetire>; PAGES],
    closed_pages: [MaybeUninit<crate::lifecycle::BootImportWindowPageClosedFact>; PAGES],
}

impl<const PAGES: usize> BootImportWindowAuthority<PAGES> {
    pub(crate) const fn new() -> Self {
        Self {
            phase: BootImportWindowPhase::Vacant,
            seed: None,
            binding_digest: [0; 32],
            projection: None,
            armed: None,
            page_count: 0,
            reserved_count: 0,
            live_count: 0,
            page_phases: [BootImportWindowPagePhase::Empty; PAGES],
            reserved: [const { MaybeUninit::uninit() }; PAGES],
            leaf_reservations: [const { MaybeUninit::uninit() }; PAGES],
            materializing: [const { MaybeUninit::uninit() }; PAGES],
            prepared_maps: [const { MaybeUninit::uninit() }; PAGES],
            facts: [None; PAGES],
            retirements: [const { MaybeUninit::uninit() }; PAGES],
            closed_pages: [const { MaybeUninit::uninit() }; PAGES],
        }
    }

    /// Initialize directly in the materializer's final storage. The by-value `new` constructor
    /// would otherwise place every bounded page journal on the boot caller's stack first.
    pub(crate) fn init_in_place(out: &mut MaybeUninit<Self>) {
        let this = out.as_mut_ptr();
        // SAFETY: every field is written exactly once before the owner is published.
        unsafe {
            core::ptr::addr_of_mut!((*this).phase).write(BootImportWindowPhase::Vacant);
            core::ptr::addr_of_mut!((*this).seed).write(None);
            core::ptr::addr_of_mut!((*this).binding_digest).write([0; 32]);
            core::ptr::addr_of_mut!((*this).projection).write(None);
            core::ptr::addr_of_mut!((*this).armed).write(None);
            core::ptr::addr_of_mut!((*this).page_count).write(0);
            core::ptr::addr_of_mut!((*this).reserved_count).write(0);
            core::ptr::addr_of_mut!((*this).live_count).write(0);
            write_repeated(
                core::ptr::addr_of_mut!((*this).page_phases),
                BootImportWindowPagePhase::Empty,
            );
            write_uninit(core::ptr::addr_of_mut!((*this).reserved));
            write_uninit(core::ptr::addr_of_mut!((*this).leaf_reservations));
            write_uninit(core::ptr::addr_of_mut!((*this).materializing));
            write_uninit(core::ptr::addr_of_mut!((*this).prepared_maps));
            write_none(core::ptr::addr_of_mut!((*this).facts));
            write_uninit(core::ptr::addr_of_mut!((*this).retirements));
            write_uninit(core::ptr::addr_of_mut!((*this).closed_pages));
        }
    }

    pub(crate) fn begin(&mut self, seed: BootImportWindowSeed) -> Result<(), KernelStatus> {
        if self.phase != BootImportWindowPhase::Vacant {
            return Err(KernelStatus::AlreadyCompleted);
        }
        let mapped_bytes = seed
            .mapped_bytes()
            .filter(|bytes| *bytes != 0)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let page_count = usize::try_from(mapped_bytes / vm::PAGE_SIZE)
            .map_err(|_| KernelStatus::ResourceExhausted)?;
        if page_count == 0 || page_count > PAGES || !vm::is_canonical_va(seed.gva) {
            return Err(KernelStatus::ResourceExhausted);
        }
        seed.gva
            .checked_add(mapped_bytes - 1)
            .filter(|value| vm::is_canonical_va(*value))
            .ok_or(KernelStatus::InvalidDescriptor)?;
        self.binding_digest = binding_digest(seed);
        self.seed = Some(seed);
        self.page_count = page_count;
        self.phase = BootImportWindowPhase::Building;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn reserve_next_page<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
        space: ObjectRef,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    ) -> Result<BootImportWindowPageRequest, KernelStatus> {
        if self.phase != BootImportWindowPhase::Building || self.reserved_count >= self.page_count {
            return Err(KernelStatus::OperationDenied);
        }
        let seed = self.seed.ok_or(KernelStatus::StalePermit)?;
        if space.slot != seed.mm_address_space.slot
            || space.generation != seed.mm_address_space.generation
        {
            return Err(KernelStatus::StalePermit);
        }
        let page_index = self.reserved_count;
        let identity = BootTransportPageIdentity::new(
            seed.generation,
            seed.source_lease_epoch,
            seed.mm_address_space,
            page_index as u32,
            self.binding_digest,
        )
        .ok_or(KernelStatus::InvalidDescriptor)?;
        let reserved = resident.reserve_boot_transport_page(identity)?;
        let mapped_bytes = seed
            .mapped_bytes()
            .expect("Building seed retains a representable mapped size");
        let leaf = match lifecycle.reserve_boot_import_window_leaf(
            space,
            seed.gva,
            mapped_bytes,
            page_index as u32,
            reserved.page(),
        ) {
            Ok(leaf) => leaf,
            Err(status) => {
                resident.abort_reserved_boot_transport_page(reserved);
                return Err(status);
            }
        };
        let offset = page_index as u64 * vm::PAGE_SIZE;
        let source_bytes = core::cmp::min(seed.exact_bytes - offset, vm::PAGE_SIZE) as u32;
        let page = reserved.page();
        self.reserved[page_index].write(reserved);
        self.leaf_reservations[page_index].write(leaf);
        self.page_phases[page_index] = BootImportWindowPagePhase::Reserved;
        self.reserved_count += 1;
        Ok(BootImportWindowPageRequest {
            identity,
            page,
            byte_offset: offset,
            source_bytes,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn bind_reserved_page_backing<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
        page_index: usize,
        backing: BootTransportBackingReceipt,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    ) -> Result<BootImportWindowContentBinding, (KernelStatus, Option<BootTransportBackingReceipt>)>
    {
        if self.phase != BootImportWindowPhase::Building
            || page_index >= self.reserved_count
            || self.page_phases[page_index] != BootImportWindowPagePhase::Reserved
        {
            return Err((KernelStatus::OperationDenied, Some(backing)));
        }
        // SAFETY: Reserved phase owns both exact tokens.
        let reserved = unsafe { self.reserved[page_index].assume_init_ref() };
        if let Err(status) = resident.preflight_boot_transport_backing(reserved, &backing) {
            return Err((status, Some(backing)));
        }
        let reserved = unsafe { self.reserved[page_index].assume_init_read() };
        let materializing = resident.commit_boot_transport_backing(reserved, backing);
        self.materializing[page_index].write(materializing);
        self.page_phases[page_index] = BootImportWindowPagePhase::Materializing;

        // SAFETY: Materializing owns both tokens; failed bind restores the leaf token and
        // retains the materializing backing for explicit scrub/retry.
        let materializing = unsafe { self.materializing[page_index].assume_init_ref() };
        let leaf = unsafe { self.leaf_reservations[page_index].assume_init_read() };
        let prepared_map =
            match lifecycle.bind_boot_import_window_leaf(leaf, materializing.resolved()) {
                Ok(prepared) => prepared,
                Err((status, leaf)) => {
                    self.leaf_reservations[page_index].write(leaf);
                    return Err((status, None));
                }
            };
        self.prepared_maps[page_index].write(prepared_map);
        self.page_phases[page_index] = BootImportWindowPagePhase::VmBoundMaterializing;
        self.content_binding(page_index)
            .map_err(|status| (status, None))
    }

    /// VM leaf bind 的 exact retry。第一次 bind 遇到可恢复的 authority拒绝时，fresh
    /// backing仍由journal中的Materializing token拥有，调用者不能再次提交另一份backing。
    pub(crate) fn resume_page_vm_binding<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
    >(
        &mut self,
        page_index: usize,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
    ) -> Result<BootImportWindowContentBinding, KernelStatus> {
        if self.phase != BootImportWindowPhase::Building
            || page_index >= self.reserved_count
            || self.page_phases[page_index] != BootImportWindowPagePhase::Materializing
        {
            return Err(KernelStatus::OperationDenied);
        }
        let materializing = unsafe { self.materializing[page_index].assume_init_ref() };
        let leaf = unsafe { self.leaf_reservations[page_index].assume_init_read() };
        let prepared_map =
            match lifecycle.bind_boot_import_window_leaf(leaf, materializing.resolved()) {
                Ok(prepared) => prepared,
                Err((status, leaf)) => {
                    self.leaf_reservations[page_index].write(leaf);
                    return Err(status);
                }
            };
        self.prepared_maps[page_index].write(prepared_map);
        self.page_phases[page_index] = BootImportWindowPagePhase::VmBoundMaterializing;
        self.content_binding(page_index)
    }

    /// backing+VM plan 已固定后的可重试 content/seal publication。typed content
    /// receipt失败不会消费materializing token或PTE plan；成功后commit半段不再失败。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn publish_bound_page<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
        page_index: usize,
        content: BootTransportContentReceipt,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    ) -> Result<bool, KernelStatus> {
        if self.phase != BootImportWindowPhase::Building
            || page_index >= self.reserved_count
            || self.page_phases[page_index] != BootImportWindowPagePhase::VmBoundMaterializing
        {
            return Err(KernelStatus::OperationDenied);
        }
        // SAFETY: VmBoundMaterializing retains both exact tokens until successful commit.
        let materializing = unsafe { self.materializing[page_index].assume_init_ref() };
        let prepared_content = resident.prepare_boot_transport_content(materializing, content)?;
        let materializing = unsafe { self.materializing[page_index].assume_init_read() };
        let seed = self.seed.expect("Building retains exact seed");
        let gva = seed.gva + page_index as u64 * vm::PAGE_SIZE;
        let fact = resident.commit_boot_transport_content_attached(
            materializing,
            prepared_content,
            seed.mm_address_space,
            gva,
            self.binding_digest,
        );
        let prepared_map = unsafe { self.prepared_maps[page_index].assume_init_read() };
        lifecycle.commit_boot_import_window_page_map(prepared_map);
        self.facts[page_index] = Some(fact);
        self.page_phases[page_index] = BootImportWindowPagePhase::Live;
        self.live_count += 1;
        let complete = self.live_count == self.page_count;
        if complete {
            self.phase = BootImportWindowPhase::PagesLive;
        }
        Ok(complete)
    }

    pub(crate) fn seal(
        &mut self,
        receipt: BootImportWindowSealReceipt,
    ) -> Result<BootImportWindowProjection, KernelStatus> {
        if self.phase != BootImportWindowPhase::PagesLive
            || self.page_count != self.reserved_count
            || self.page_count != self.live_count
            || receipt.binding_digest != self.binding_digest
            || receipt.page_count as usize != self.page_count
        {
            return Err(KernelStatus::OperationDenied);
        }
        let seed = self.seed.ok_or(KernelStatus::StalePermit)?;
        if receipt.transfer_digest != seed.transfer_digest || receipt.source_seal_epoch == 0 {
            return Err(KernelStatus::OperationDenied);
        }
        let projection = BootImportWindowProjection {
            generation: seed.generation,
            role: seed.mm_role,
            gva: seed.gva,
            exact_bytes: seed.exact_bytes,
            schema_revision: seed.schema_revision,
            source_lease_epoch: seed.source_lease_epoch,
            source_seal_epoch: receipt.source_seal_epoch,
            transfer_digest: seed.transfer_digest,
        };
        self.projection = Some(projection);
        self.phase = BootImportWindowPhase::Sealed;
        Ok(projection)
    }

    pub(crate) fn seal_request(&self) -> Result<BootImportWindowSealRequest, KernelStatus> {
        if self.phase != BootImportWindowPhase::PagesLive
            || self.page_count == 0
            || self.page_count != self.reserved_count
            || self.page_count != self.live_count
        {
            return Err(KernelStatus::OperationDenied);
        }
        let seed = self.seed.ok_or(KernelStatus::StalePermit)?;
        Ok(BootImportWindowSealRequest {
            binding_digest: self.binding_digest,
            page_count: u32::try_from(self.page_count)
                .map_err(|_| KernelStatus::ResourceExhausted)?,
            transfer_digest: seed.transfer_digest,
        })
    }

    pub(crate) fn arm<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
    >(
        &mut self,
        fact: BootMemoryHandoffArmedFact,
        lifecycle: &StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
    ) -> Result<(), KernelStatus> {
        if self.phase != BootImportWindowPhase::Sealed {
            return Err(KernelStatus::OperationDenied);
        }
        let seed = self.seed.ok_or(KernelStatus::StalePermit)?;
        let projection = self.projection.ok_or(KernelStatus::StalePermit)?;
        let start = fact.start();
        if fact.generation() != seed.generation
            || fact.mm_role() != seed.mm_role
            || start.address_space != seed.mm_address_space
            || start.context.process != start.process
        {
            return Err(KernelStatus::StalePermit);
        }
        if lifecycle.start_fact(start.process)? != start {
            return Err(KernelStatus::StalePermit);
        }
        lifecycle.verify_boot_import_window_open(seed.mm_address_space, projection)?;
        self.armed = Some(fact);
        self.phase = BootImportWindowPhase::Armed;
        Ok(())
    }

    pub(crate) fn describe(
        &self,
        handoff: ObjectRef,
        start: StartFact,
    ) -> Result<BootImportWindowDescription, KernelStatus> {
        if self.phase != BootImportWindowPhase::Armed {
            return Err(KernelStatus::StalePermit);
        }
        let fact = self.armed.ok_or(KernelStatus::StalePermit)?;
        let projection = self.projection.ok_or(KernelStatus::StalePermit)?;
        if fact.object() != handoff || fact.start() != start {
            return Err(KernelStatus::StalePermit);
        }
        Ok(BootImportWindowDescription {
            gva: projection.gva,
            exact_bytes: projection.exact_bytes,
            schema_revision: projection.schema_revision,
        })
    }

    /// Retain exact arming identity across terminal close/scrub retries. Closed keeps this
    /// binding until its owning registry is retired; it is not another Describe admission.
    pub(crate) fn preflight_terminal_binding(
        &self,
        armed: BootMemoryHandoffArmedFact,
    ) -> Result<(), KernelStatus> {
        if !matches!(
            self.phase,
            BootImportWindowPhase::Armed
                | BootImportWindowPhase::Closing
                | BootImportWindowPhase::Closed
        ) {
            return Err(KernelStatus::WrongState);
        }
        if self.armed != Some(armed) {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// Bind the terminal MM-start-failure scrub to the original sealed window.  This path has
    /// no handoff Armed fact: root detach already consumed the address-space layout, so only the
    /// immutable seed and the retained Closing journal may authorize page progress.
    pub(crate) fn preflight_terminal_root_binding(
        &self,
        generation: BootGenerationId,
        role: RootRoleId,
        address_space: AddressSpaceId,
    ) -> Result<(), KernelStatus> {
        if !matches!(
            self.phase,
            BootImportWindowPhase::Closing | BootImportWindowPhase::Closed
        ) || self.armed.is_some()
        {
            return Err(KernelStatus::WrongState);
        }
        let seed = self.seed.ok_or(KernelStatus::StalePermit)?;
        if seed.generation != generation
            || seed.mm_role != role
            || seed.mm_address_space != address_space
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    pub(crate) fn has_nonlive_building_tail(&self) -> bool {
        self.phase == BootImportWindowPhase::Building && self.reserved_count > self.live_count
    }

    /// Return the exact scrub request for the one canonical non-live tail page. A merely Reserved
    /// page has no backing and therefore returns `None`; materializing phases must be scrubbed
    /// before their resident generation can advance.
    pub(crate) fn building_tail_scrub_request(
        &self,
    ) -> Result<Option<ResidentScrubRequest>, KernelStatus> {
        if !self.has_nonlive_building_tail() {
            return Err(KernelStatus::OperationDenied);
        }
        let index = self.reserved_count - 1;
        match self.page_phases[index] {
            BootImportWindowPagePhase::Reserved => Ok(None),
            BootImportWindowPagePhase::Materializing
            | BootImportWindowPagePhase::VmBoundMaterializing => {
                // SAFETY: both phases own the exact materializing prefix token.
                let page = unsafe { self.materializing[index].assume_init_ref() };
                Ok(Some(
                    ResidentScrubRequest::new(page.page(), page.backing_operation())
                        .ok_or(KernelStatus::InvalidDescriptor)?,
                ))
            }
            _ => Err(KernelStatus::OperationDenied),
        }
    }

    /// Remove the single canonical non-live tail. The caller must obtain the exact scrub receipt
    /// first when backing already exists; all resident/VM authority tokens are consumed together.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn abort_building_tail<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
        scrubbed: Option<ScrubbedResidentReceipt>,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    ) -> Result<bool, KernelStatus> {
        if !self.has_nonlive_building_tail() {
            return Err(KernelStatus::OperationDenied);
        }
        let index = self.reserved_count - 1;
        match self.page_phases[index] {
            BootImportWindowPagePhase::Reserved => {
                if scrubbed.is_some() {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                // SAFETY: Reserved owns both exact tokens and no backing/PTE was published.
                let leaf = unsafe { self.leaf_reservations[index].assume_init_read() };
                lifecycle.abort_boot_import_window_leaf(leaf);
                let reserved = unsafe { self.reserved[index].assume_init_read() };
                resident.abort_reserved_boot_transport_page(reserved);
            }
            BootImportWindowPagePhase::Materializing
            | BootImportWindowPagePhase::VmBoundMaterializing => {
                let scrubbed = scrubbed.ok_or(KernelStatus::InvalidDescriptor)?;
                // SAFETY: both phases retain the exact materializing token until this commit.
                let materializing = unsafe { self.materializing[index].assume_init_ref() };
                let prepared = resident
                    .prepare_abort_boot_transport_materializing(materializing, &scrubbed)?;
                match self.page_phases[index] {
                    BootImportWindowPagePhase::Materializing => {
                        let leaf = unsafe { self.leaf_reservations[index].assume_init_read() };
                        lifecycle.abort_boot_import_window_leaf(leaf);
                    }
                    BootImportWindowPagePhase::VmBoundMaterializing => {
                        let map = unsafe { self.prepared_maps[index].assume_init_read() };
                        lifecycle.abort_boot_import_window_page_map(map);
                    }
                    _ => unreachable!("tail phase was fixed above"),
                }
                let materializing = unsafe { self.materializing[index].assume_init_read() };
                resident.commit_abort_boot_transport_materializing(
                    materializing,
                    prepared,
                    scrubbed,
                );
            }
            _ => return Err(KernelStatus::OperationDenied),
        }
        self.page_phases[index] = BootImportWindowPagePhase::Empty;
        self.reserved_count -= 1;
        Ok(self.reserved_count == self.live_count)
    }

    /// Prepare the complete live prefix, then commit its removal under the same mutation gate.
    /// Borrowing the original materializer scratch avoids returning/copying full page arrays
    /// through the bootstrap stack. No page is unpublished before every preflight succeeds;
    /// this terminal-only path cannot manufacture an InitialLayoutSeal projection.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn abort_building<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        resident: &ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        prepared_page_unmaps: &mut [MaybeUninit<vm::PreparedPageUnmap>],
    ) -> Result<(), KernelStatus> {
        if !matches!(
            self.phase,
            BootImportWindowPhase::Building
                | BootImportWindowPhase::PagesLive
                | BootImportWindowPhase::Sealed
        ) || self.reserved_count != self.live_count
            || self.live_count == 0
        {
            return Err(KernelStatus::OperationDenied);
        }
        // The original materializer owns these slots, just as for prepare_close. It proves
        // they do not overlap a live published rollback before borrowing them here.
        if prepared_page_unmaps.len() < self.live_count {
            return Err(KernelStatus::ResourceExhausted);
        }
        let seed = self.seed.ok_or(KernelStatus::StalePermit)?;
        let plan = PreparedBootImportWindowBuildingAbort {
            source_phase: self.phase,
            page_count: self.live_count,
        };
        let mut prepared_count = 0usize;
        for index in 0..self.live_count {
            let Some(fact) = self.facts[index] else {
                abort_close_prefix(
                    lifecycle,
                    prepared_page_unmaps,
                    &mut self.retirements,
                    prepared_count,
                );
                return Err(KernelStatus::StalePermit);
            };
            let gva = seed.gva + index as u64 * vm::PAGE_SIZE;
            let retire = match resident.prepare_boot_transport_retire(
                fact,
                seed.mm_address_space,
                gva,
                self.binding_digest,
            ) {
                Ok(retire) => retire,
                Err(status) => {
                    abort_close_prefix(
                        lifecycle,
                        prepared_page_unmaps,
                        &mut self.retirements,
                        prepared_count,
                    );
                    return Err(status);
                }
            };
            let unmap = match lifecycle.prepare_boot_import_window_building_page_unmap(
                seed.mm_address_space,
                gva,
                fact.page().resident_id(),
            ) {
                Ok(unmap) => unmap,
                Err(status) => {
                    let _ = retire;
                    abort_close_prefix(
                        lifecycle,
                        prepared_page_unmaps,
                        &mut self.retirements,
                        prepared_count,
                    );
                    return Err(status);
                }
            };
            self.retirements[index].write(retire);
            prepared_page_unmaps[index].write(unmap);
            prepared_count += 1;
        }
        assert_eq!(self.phase, plan.source_phase);
        assert_eq!(self.live_count, plan.page_count);
        let seed = self
            .seed
            .expect("prepared building abort retains exact seed");
        for index in 0..plan.page_count {
            let gva = seed.gva + index as u64 * vm::PAGE_SIZE;
            let unmap = unsafe { prepared_page_unmaps[index].assume_init_read() };
            prepared_page_unmaps[index] = MaybeUninit::uninit();
            let closed = lifecycle.commit_boot_import_window_building_page_unmap(
                seed.mm_address_space,
                gva,
                unmap,
            );
            self.closed_pages[index].write(closed);
            self.page_phases[index] = BootImportWindowPagePhase::Closing;
        }
        self.page_count = self.live_count;
        self.reserved_count = self.live_count;
        self.phase = BootImportWindowPhase::Closing;
        Ok(())
    }

    pub(crate) fn close_empty_build(&mut self) -> Result<(), KernelStatus> {
        if self.phase != BootImportWindowPhase::Building
            || self.reserved_count != 0
            || self.live_count != 0
        {
            return Err(KernelStatus::OperationDenied);
        }
        self.page_count = 0;
        self.phase = BootImportWindowPhase::Closed;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_close<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
        handoff: ObjectRef,
        start: StartFact,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        resident: &ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        prepared_page_unmaps: &mut [MaybeUninit<vm::PreparedPageUnmap>],
    ) -> Result<PreparedBootImportWindowCommit, KernelStatus> {
        self.describe(handoff, start)?;
        self.prepare_close_current(lifecycle, resident, prepared_page_unmaps)
    }

    /// MM 尚未 StartCommit 时的 authorized teardown gate。它只接受已进入
    /// `InitialLayoutSeal` 的 exact Sealed window；不伪造 StartFact/handoff identity。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_prestart_close<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        resident: &ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        prepared_page_unmaps: &mut [MaybeUninit<vm::PreparedPageUnmap>],
    ) -> Result<PreparedBootImportWindowCommit, KernelStatus> {
        if self.phase != BootImportWindowPhase::Sealed {
            return Err(KernelStatus::OperationDenied);
        }
        self.prepare_close_current(lifecycle, resident, prepared_page_unmaps)
    }

    /// Read-only failure-boundary admission for a sealed window whose PTEs will be removed by
    /// the exact unpublished root-detach plan. No window phase, VM reservation or resident slot
    /// is changed, so the healthy MM Start path can run this observation safely.
    pub(crate) fn preflight_root_detach_close<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &self,
        lifecycle: &StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        resident: &ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        detach: &PreparedBootUnpublishedDetach,
    ) -> Result<(), KernelStatus> {
        let prepared = self.prepare_root_detach_observation(lifecycle, resident, detach)?;
        let _ = prepared;
        Ok(())
    }

    /// Prepare the window half for the terminal MM failure. The VM root detach remains
    /// the sole PTE mutation; this token only reserves the exact transport retirements and moves
    /// the window to ClosePrepared after every page has passed preflight.
    pub(crate) fn prepare_prestart_root_detach<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
        lifecycle: &StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        resident: &ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        detach: &PreparedBootUnpublishedDetach,
    ) -> Result<PreparedBootImportWindowRootDetach, KernelStatus> {
        let prepared = self.prepare_root_detach_observation(lifecycle, resident, detach)?;
        let page_count = prepared.page_count;
        let seed = self.seed.ok_or(KernelStatus::StalePermit)?;
        for index in 0..page_count {
            let fact = match self.facts[index] {
                Some(fact) => fact,
                None => {
                    for slot in &mut self.retirements[..index] {
                        *slot = MaybeUninit::uninit();
                    }
                    return Err(KernelStatus::StalePermit);
                }
            };
            let gva = match seed.gva.checked_add(index as u64 * vm::PAGE_SIZE) {
                Some(gva) => gva,
                None => {
                    for slot in &mut self.retirements[..index] {
                        *slot = MaybeUninit::uninit();
                    }
                    return Err(KernelStatus::InvalidDescriptor);
                }
            };
            let retire = match resident.prepare_boot_transport_retire(
                fact,
                seed.mm_address_space,
                gva,
                self.binding_digest,
            ) {
                Ok(retire) => retire,
                Err(status) => {
                    for slot in &mut self.retirements[..index] {
                        *slot = MaybeUninit::uninit();
                    }
                    return Err(status);
                }
            };
            self.retirements[index].write(retire);
        }
        self.phase = BootImportWindowPhase::ClosePrepared;
        Ok(prepared)
    }

    fn prepare_root_detach_observation<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &self,
        lifecycle: &StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        resident: &ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        detach: &PreparedBootUnpublishedDetach,
    ) -> Result<PreparedBootImportWindowRootDetach, KernelStatus> {
        if self.phase != BootImportWindowPhase::Sealed {
            return Err(KernelStatus::OperationDenied);
        }
        let seed = self.seed.ok_or(KernelStatus::StalePermit)?;
        let projection = self.projection.ok_or(KernelStatus::StalePermit)?;
        if detach.address_space() != seed.mm_address_space {
            return Err(KernelStatus::StalePermit);
        }
        let gate = lifecycle.prepare_boot_import_window_close(seed.mm_address_space, projection)?;
        if detach.root() != gate.root() {
            return Err(KernelStatus::StalePermit);
        }
        let mapped_bytes = projection
            .mapped_bytes()
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if self.page_count == 0 || self.page_count * vm::PAGE_SIZE as usize != mapped_bytes as usize
        {
            return Err(KernelStatus::OperationDenied);
        }
        for index in 0..self.page_count {
            let fact = self.facts[index].ok_or(KernelStatus::StalePermit)?;
            let gva = seed
                .gva
                .checked_add(index as u64 * vm::PAGE_SIZE)
                .ok_or(KernelStatus::InvalidDescriptor)?;
            lifecycle.preflight_boot_import_window_page_detach(
                &gate,
                index as u32,
                fact.page().resident_id(),
            )?;
            let _retire = resident.prepare_boot_transport_retire(
                fact,
                seed.mm_address_space,
                gva,
                self.binding_digest,
            )?;
        }
        Ok(PreparedBootImportWindowRootDetach {
            lifecycle: gate,
            page_count: self.page_count,
            root: detach.root(),
            asid: detach.asid(),
            target_harts: detach.target_harts(),
            leaf_count: detach.vm_leaf_count(),
            leaf_digest: detach.vm_leaf_digest(),
        })
    }

    fn prepared_root_detach_page<'a>(
        &self,
        prepared: &'a PreparedBootImportWindowRootDetach,
        index: usize,
    ) -> PreparedBootImportWindowRootDetachPage<'a> {
        assert_eq!(self.phase, BootImportWindowPhase::ClosePrepared);
        assert_eq!(prepared.page_count, self.page_count);
        assert!(index < prepared.page_count);
        let retire = unsafe { self.retirements[index].assume_init_ref() };
        PreparedBootImportWindowRootDetachPage {
            prepared,
            index: index as u32,
            page: retire.page(),
        }
    }

    pub(crate) fn commit_root_detach<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
        prepared: PreparedBootImportWindowRootDetach,
        detached: &vm::ResidentRootDetachFact,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    ) {
        assert_eq!(self.phase, BootImportWindowPhase::ClosePrepared);
        assert_eq!(prepared.page_count, self.page_count);
        assert_eq!(Some(prepared.lifecycle.projection()), self.projection);
        assert_eq!(
            prepared.lifecycle.address_space(),
            self.seed
                .expect("prepared window retains its original seed")
                .mm_address_space
        );
        assert_eq!(prepared.root, detached.root());
        assert_eq!(prepared.asid, detached.asid());
        assert_eq!(prepared.target_harts, detached.target_harts());
        assert_eq!(prepared.leaf_count, detached.leaf_count());
        assert_eq!(prepared.leaf_digest, detached.leaf_digest());
        assert_eq!(prepared.lifecycle.root(), detached.root());
        for index in 0..prepared.page_count {
            let witness = self.prepared_root_detach_page(&prepared, index);
            let retire = unsafe { self.retirements[index].assume_init_ref() };
            let closed = lifecycle.commit_boot_import_window_page_detach(&witness, detached);
            self.closed_pages[index].write(closed);
            resident.commit_boot_transport_detach(*retire);
            self.page_phases[index] = BootImportWindowPagePhase::Closing;
        }
        self.phase = BootImportWindowPhase::Closing;
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_close_current<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        resident: &ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        prepared_page_unmaps: &mut [MaybeUninit<vm::PreparedPageUnmap>],
    ) -> Result<PreparedBootImportWindowCommit, KernelStatus> {
        let seed = self.seed.ok_or(KernelStatus::StalePermit)?;
        let projection = self.projection.ok_or(KernelStatus::StalePermit)?;
        assert!(self.page_count <= PAGES);
        if prepared_page_unmaps.len() < self.page_count {
            return Err(KernelStatus::ResourceExhausted);
        }
        let lifecycle_gate =
            lifecycle.prepare_boot_import_window_close(seed.mm_address_space, projection)?;
        let plan = PreparedBootImportWindowCommit {
            lifecycle: lifecycle_gate,
            retry_phase: self.phase,
            page_count: self.page_count,
        };
        let mut prepared_count = 0usize;
        for index in 0..self.page_count {
            let Some(fact) = self.facts[index] else {
                abort_close_prefix(
                    lifecycle,
                    prepared_page_unmaps,
                    &mut self.retirements,
                    prepared_count,
                );
                return Err(KernelStatus::StalePermit);
            };
            let gva = seed.gva + index as u64 * vm::PAGE_SIZE;
            let retire = match resident.prepare_boot_transport_retire(
                fact,
                seed.mm_address_space,
                gva,
                self.binding_digest,
            ) {
                Ok(retire) => retire,
                Err(status) => {
                    abort_close_prefix(
                        lifecycle,
                        prepared_page_unmaps,
                        &mut self.retirements,
                        prepared_count,
                    );
                    return Err(status);
                }
            };
            let unmap = match lifecycle.prepare_boot_import_window_page_unmap(
                &plan.lifecycle,
                index as u32,
                fact.page().resident_id(),
            ) {
                Ok(unmap) => unmap,
                Err(status) => {
                    abort_close_prefix(
                        lifecycle,
                        prepared_page_unmaps,
                        &mut self.retirements,
                        prepared_count,
                    );
                    return Err(status);
                }
            };
            prepared_page_unmaps[index].write(unmap);
            self.retirements[index].write(retire);
            prepared_count += 1;
        }
        if prepared_count != self.page_count {
            abort_close_prefix(
                lifecycle,
                prepared_page_unmaps,
                &mut self.retirements,
                prepared_count,
            );
            return Err(KernelStatus::InvalidDescriptor);
        }
        for phase in self.page_phases.iter_mut().take(self.page_count) {
            *phase = BootImportWindowPagePhase::Closing;
        }
        self.phase = BootImportWindowPhase::ClosePrepared;
        Ok(plan)
    }

    /// Ready composite 放弃 effect-free close plan 时恢复全部 VM reservations。
    pub(crate) fn abort_prepared_close<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
    >(
        &mut self,
        prepared: PreparedBootImportWindowCommit,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        prepared_page_unmaps: &mut [MaybeUninit<vm::PreparedPageUnmap>],
    ) {
        assert_eq!(self.phase, BootImportWindowPhase::ClosePrepared);
        assert_eq!(prepared.page_count, self.page_count);
        assert!(prepared_page_unmaps.len() >= prepared.page_count);
        abort_close_prefix(
            lifecycle,
            prepared_page_unmaps,
            &mut self.retirements,
            prepared.page_count,
        );
        for phase in self.page_phases.iter_mut().take(self.page_count) {
            *phase = BootImportWindowPagePhase::Live;
        }
        self.phase = prepared.retry_phase;
    }

    /// 不可失败地清除整窗 PTE 并完成每页 translation closure。此后 window 已对 MM
    /// 永久关闭，但 resident backing 仍保留 exact attachment，等待 HiveBase scrub。
    pub(crate) fn commit_close<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
        prepared: PreparedBootImportWindowCommit,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        prepared_page_unmaps: &mut [MaybeUninit<vm::PreparedPageUnmap>],
    ) {
        assert_eq!(self.phase, BootImportWindowPhase::ClosePrepared);
        assert_eq!(prepared.page_count, self.page_count);
        assert!(prepared_page_unmaps.len() >= prepared.page_count);
        for index in 0..prepared.page_count {
            // PTE V clear + exact resident-hart fence precede any scrub/recycle request.
            let unmap = unsafe { prepared_page_unmaps[index].assume_init_read() };
            prepared_page_unmaps[index] = MaybeUninit::uninit();
            let closed = lifecycle.commit_boot_import_window_page_unmap(
                &prepared.lifecycle,
                index as u32,
                unmap,
            );
            let retire = unsafe { self.retirements[index].assume_init_ref() };
            assert_eq!(retire.page(), closed.page());
            assert_eq!(
                closed.page(),
                self.facts[index]
                    .expect("Closing retains page fact")
                    .page()
                    .resident_id()
            );
            self.closed_pages[index].write(closed);
        }
        lifecycle.commit_boot_import_window_close(prepared.lifecycle);
        for index in 0..prepared.page_count {
            // The PTE closure above is the first effect; resident transport truth now advances
            // monotonically to Detached and cannot be reopened if scrub later fails.
            // SAFETY: Closing retains the retirement token until its exact scrub/recycle commit.
            let retire = unsafe { self.retirements[index].assume_init_ref() };
            resident.commit_boot_transport_detach(*retire);
        }
        self.phase = BootImportWindowPhase::Closing;
    }

    /// HiveBase 只能在 phase=Closing（全部 PTE 已关闭）后取得 scrub identity。
    pub(crate) fn scrub_request(
        &self,
        page_index: usize,
    ) -> Result<ResidentScrubRequest, KernelStatus> {
        if self.phase != BootImportWindowPhase::Closing || page_index >= self.page_count {
            return Err(KernelStatus::OperationDenied);
        }
        if self.page_phases[page_index] != BootImportWindowPagePhase::Closing {
            return Err(KernelStatus::AlreadyCompleted);
        }
        let fact = self.facts[page_index].ok_or(KernelStatus::StalePermit)?;
        ResidentScrubRequest::new(fact.page().resident_id(), fact.backing_operation())
            .ok_or(KernelStatus::InvalidDescriptor)
    }

    /// Prepare one exact Closing page. Earlier pages may already be Recycled; they are never
    /// revisited and their receipts do not need to remain on the caller's stack.
    pub(crate) fn prepare_recycle_page<const RESIDENTS: usize, const ATTACHMENTS: usize>(
        &self,
        index: usize,
        scrubbed: ScrubbedResidentReceipt,
        resident: &ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    ) -> Result<PreparedBootImportWindowPageRecycle, (KernelStatus, ScrubbedResidentReceipt)> {
        if self.phase != BootImportWindowPhase::Closing
            || index >= self.page_count
            || self.page_phases[index] != BootImportWindowPagePhase::Closing
        {
            return Err((KernelStatus::OperationDenied, scrubbed));
        }
        let fact = match self.facts[index] {
            Some(fact) => fact,
            None => return Err((KernelStatus::StalePermit, scrubbed)),
        };
        // SAFETY: a Closing page owns its exact retirement and PTE-closure facts.
        let retire = unsafe { self.retirements[index].assume_init_ref() };
        let closed = unsafe { self.closed_pages[index].assume_init_ref() };
        if let Err(status) = resident.preflight_boot_transport_recycle(retire, closed, &scrubbed) {
            return Err((status, scrubbed));
        }
        if retire.page() != fact.page().resident_id() {
            return Err((KernelStatus::OperationDenied, scrubbed));
        }
        Ok(PreparedBootImportWindowPageRecycle { index, scrubbed })
    }

    /// Commit one exact transport page after its PTE closure and scrub receipt were checked.
    /// The window reaches Closed only after every canonical page has crossed this point.
    pub(crate) fn commit_recycle_page<const RESIDENTS: usize, const ATTACHMENTS: usize>(
        &mut self,
        prepared: PreparedBootImportWindowPageRecycle,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    ) {
        assert_eq!(self.phase, BootImportWindowPhase::Closing);
        let index = prepared.index;
        assert!(index < self.page_count);
        assert_eq!(self.page_phases[index], BootImportWindowPagePhase::Closing);
        // SAFETY: prepare_recycle_page initialized and retained these exact tokens.
        let retire = unsafe { self.retirements[index].assume_init_read() };
        let closed = unsafe { self.closed_pages[index].assume_init_read() };
        resident.commit_boot_transport_retire(retire, closed, prepared.scrubbed);
        self.page_phases[index] = BootImportWindowPagePhase::Recycled;
        self.facts[index] = None;
        if self.page_phases[..self.page_count]
            .iter()
            .all(|phase| *phase == BootImportWindowPagePhase::Recycled)
        {
            self.phase = BootImportWindowPhase::Closed;
        }
    }

    /// MM has consumed the imported generation. Clear this authority in place only after every
    /// page has been recycled; a live or merely Closing window can never be reopened by reset.
    pub(crate) fn reset_after_mm_import(&mut self) {
        assert_eq!(self.phase, BootImportWindowPhase::Closed);
        assert_eq!(self.reserved_count, self.page_count);
        assert_eq!(self.live_count, self.page_count);
        assert!(self.page_count <= PAGES);
        assert!(self.page_phases[..self.page_count]
            .iter()
            .all(|phase| *phase == BootImportWindowPagePhase::Recycled));
        assert!(self.facts.iter().all(Option::is_none));

        self.page_phases.fill(BootImportWindowPagePhase::Empty);
        self.facts.fill(None);
        for slot in &mut self.reserved {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.leaf_reservations {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.materializing {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.prepared_maps {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.retirements {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.closed_pages {
            *slot = MaybeUninit::uninit();
        }
        self.phase = BootImportWindowPhase::Vacant;
        self.seed = None;
        self.binding_digest = [0; 32];
        self.projection = None;
        self.armed = None;
        self.page_count = 0;
        self.reserved_count = 0;
        self.live_count = 0;
    }

    pub(crate) fn page_needs_scrub(&self, index: usize) -> bool {
        index < self.page_count && self.page_phases[index] == BootImportWindowPagePhase::Closing
    }

    pub(crate) const fn phase(&self) -> BootImportWindowPhase {
        self.phase
    }

    pub(crate) const fn binding_digest(&self) -> [u8; 32] {
        self.binding_digest
    }

    pub(crate) const fn page_count(&self) -> usize {
        self.page_count
    }

    pub(crate) const fn live_page_count(&self) -> usize {
        self.live_count
    }

    fn content_binding(
        &self,
        page_index: usize,
    ) -> Result<BootImportWindowContentBinding, KernelStatus> {
        if self.phase != BootImportWindowPhase::Building
            || page_index >= self.reserved_count
            || self.page_phases[page_index] != BootImportWindowPagePhase::VmBoundMaterializing
        {
            return Err(KernelStatus::OperationDenied);
        }
        // SAFETY: VmBoundMaterializing owns the initialized token until content publication.
        let materializing = unsafe { self.materializing[page_index].assume_init_ref() };
        let seed = self.seed.ok_or(KernelStatus::StalePermit)?;
        let byte_offset = page_index as u64 * vm::PAGE_SIZE;
        Ok(BootImportWindowContentBinding {
            identity: materializing.identity(),
            page: materializing.page(),
            backing_operation: materializing.backing_operation(),
            byte_offset,
            source_bytes: core::cmp::min(seed.exact_bytes - byte_offset, vm::PAGE_SIZE) as u32,
        })
    }
}

impl<const PAGES: usize> Default for BootImportWindowAuthority<PAGES> {
    fn default() -> Self {
        Self::new()
    }
}

fn abort_close_prefix<
    const PAGES: usize,
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
>(
    lifecycle: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    unmaps: &mut [MaybeUninit<vm::PreparedPageUnmap>],
    retirements: &mut [MaybeUninit<PreparedBootTransportRetire>; PAGES],
    count: usize,
) {
    assert!(count <= unmaps.len());
    assert!(count <= PAGES);
    for index in (0..count).rev() {
        // SAFETY: caller passes only the initialized canonical prefix in both output slots.
        let unmap = unsafe { unmaps[index].assume_init_read() };
        unmaps[index] = MaybeUninit::uninit();
        lifecycle.abort_boot_import_window_page_unmap(unmap);
        unsafe { retirements[index].assume_init_drop() };
        retirements[index] = MaybeUninit::uninit();
    }
}

fn binding_digest(seed: BootImportWindowSeed) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(BINDING_DIGEST_DOMAIN);
    hasher.update(&seed.generation.raw().to_le_bytes());
    hasher.update(&seed.bundle_digest);
    hasher.update(&seed.source_lease_epoch.to_le_bytes());
    hasher.update(&seed.mm_role.raw().to_le_bytes());
    hasher.update(&seed.mm_address_space.slot.to_le_bytes());
    hasher.update(&seed.mm_address_space.generation.to_le_bytes());
    hasher.update(&seed.gva.to_le_bytes());
    hasher.update(&seed.exact_bytes.to_le_bytes());
    hasher.update(&seed.schema_revision.to_le_bytes());
    hasher.update(&seed.transfer_digest);
    *hasher.finalize().as_bytes()
}

const fn digest_is_zero(digest: &[u8; 32]) -> bool {
    let mut nonzero = 0u8;
    let mut index = 0usize;
    while index < digest.len() {
        nonzero |= digest[index];
        index += 1;
    }
    nonzero == 0
}

#[cfg(test)]
mod tests {
    use security::{Deadline, RevocationStamp};
    use shared::kernel_abi::{AbsoluteDeadline, ExecutionClass, HandleType, KERNEL_ABI_REVISION};

    use super::*;
    use crate::{
        boot_memory_handoff::BootMemoryHandoffArmedFact,
        capability::{ObjectAccess, PreparedBootInitialHandle},
        fault::{ResidentCapabilityKey, ResidentPageAuthority},
        lifecycle::{
            testutil, AssemblyRevision, BootRootLaunchSpec, BootStartPublicationEffects,
            BoundExecutionContext, ExecutionSubject, LaunchOperationId, MappingId, NoopPublication,
            PackageInstanceId, WorkspaceId,
        },
    };

    type Life = StartCommitAuthority<2, 2, 2, 4, 2, 2, NoopPublication, 96>;

    struct NoObjects;

    impl ObjectAccess for NoObjects {
        fn current_revocation(&self, _object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
            Ok(RevocationStamp::new(1, 0))
        }

        fn buffer_len(&self, _object: ObjectRef) -> Result<usize, KernelStatus> {
            Err(KernelStatus::WrongHandleType)
        }

        fn read_buffer_exact(
            &self,
            _object: ObjectRef,
            _output: &mut [u8],
        ) -> Result<(), KernelStatus> {
            Err(KernelStatus::WrongHandleType)
        }

        fn retain(&mut self, _object: ObjectRef) -> Result<(), KernelStatus> {
            Ok(())
        }

        fn release(&mut self, _object: ObjectRef) {}
    }

    #[test]
    fn building_abort_reuses_scratch_and_preserves_prefix_and_pending_token_custody() {
        const GVA: u64 = 0x0000_1000_0000;
        let mut lifecycle = Life::new(NoopPublication::new());
        let mut resident = ResidentPageAuthority::<4, 1>::new(ResidentCapabilityKey::for_test());
        let mut window = BootImportWindowAuthority::<2>::new();
        let space = lifecycle.address_space_begin().unwrap();
        let address_space = AddressSpaceId::new(space.slot, space.generation).unwrap();
        window
            .begin(
                BootImportWindowSeed::new(
                    BootGenerationId::new(70).unwrap(),
                    [0x21; 32],
                    7,
                    RootRoleId::new(1).unwrap(),
                    address_space,
                    GVA,
                    vm::PAGE_SIZE + 17,
                    1,
                    [0x31; 32],
                )
                .unwrap(),
            )
            .unwrap();
        for index in 0..2 {
            let request = window
                .reserve_next_page(space, &mut lifecycle, &mut resident)
                .unwrap();
            let backing = BootTransportBackingReceipt::from_hivebase(
                request.identity(),
                request.page(),
                0x0000_2000_0000 + index as u64 * vm::PAGE_SIZE,
                100 + index as u64,
            )
            .unwrap();
            let content = BootTransportContentReceipt::from_hivebase(
                request.identity(),
                request.page(),
                100 + index as u64,
                200 + index as u64,
                [0x40 + index as u8; 32],
                300 + index as u64,
            )
            .unwrap();
            assert!(window
                .bind_reserved_page_backing(index, backing, &mut lifecycle, &mut resident)
                .is_ok());
            window
                .publish_bound_page(index, content, &mut lifecycle, &mut resident)
                .unwrap();
        }
        let closures = lifecycle.test_translation_closures();
        let mut short = [const { MaybeUninit::<vm::PreparedPageUnmap>::uninit() }; 1];
        assert_eq!(
            window.abort_building(&mut lifecycle, &resident, &mut short),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(window.phase(), BootImportWindowPhase::PagesLive);
        assert_eq!(lifecycle.test_translation_closures(), closures);
        let mut scratch = [const { MaybeUninit::<vm::PreparedPageUnmap>::uninit() }; 2];
        let second = window.facts[1].take().unwrap();
        assert_eq!(
            window.abort_building(&mut lifecycle, &resident, &mut scratch),
            Err(KernelStatus::StalePermit)
        );
        window.facts[1] = Some(second);
        assert_eq!(window.phase(), BootImportWindowPhase::PagesLive);
        assert_eq!(lifecycle.test_translation_closures(), closures);
        // A late-page reservation is owned by its original caller. Refusal must unwind only
        // the newly prepared first page, preserving the unrelated token and both live PTEs.
        let pending = lifecycle
            .prepare_boot_import_window_building_page_unmap(
                address_space,
                GVA + vm::PAGE_SIZE,
                second.page().resident_id(),
            )
            .unwrap();
        assert!(window
            .abort_building(&mut lifecycle, &resident, &mut scratch)
            .is_err());
        assert_eq!(window.phase(), BootImportWindowPhase::PagesLive);
        assert_eq!(lifecycle.test_translation_closures(), closures);
        let first = window.facts[0].unwrap();
        let first_probe = lifecycle
            .prepare_boot_import_window_building_page_unmap(
                address_space,
                GVA,
                first.page().resident_id(),
            )
            .unwrap();
        lifecycle.abort_boot_import_window_page_unmap(first_probe);
        lifecycle.abort_boot_import_window_page_unmap(pending);
        window
            .abort_building(&mut lifecycle, &resident, &mut scratch)
            .unwrap();
        assert_eq!(window.phase(), BootImportWindowPhase::Closing);
        assert_eq!(lifecycle.test_translation_closures(), closures + 2);
        assert_eq!(
            window.abort_building(&mut lifecycle, &resident, &mut scratch),
            Err(KernelStatus::OperationDenied)
        );
        for index in 0..2 {
            let request = window.scrub_request(index).unwrap();
            let wrong = ScrubbedResidentReceipt::from_hivebase(
                request.page(),
                request.backing_operation() + 1,
            )
            .unwrap();
            assert!(window
                .prepare_recycle_page(index, wrong, &resident)
                .is_err());
            assert_eq!(window.phase(), BootImportWindowPhase::Closing);
            let scrubbed =
                ScrubbedResidentReceipt::from_hivebase(request.page(), request.backing_operation())
                    .unwrap();
            let recycle = window
                .prepare_recycle_page(index, scrubbed, &resident)
                .unwrap();
            window.commit_recycle_page(recycle, &mut resident);
        }
        assert_eq!(window.phase(), BootImportWindowPhase::Closed);
    }

    #[test]
    fn sealed_window_is_ro_nx_late_bound_and_closed_before_recycle() {
        const WINDOW_GVA: u64 = 0x0000_1000_0000;
        const EXACT_BYTES: u64 = vm::PAGE_SIZE + 17;
        let generation = BootGenerationId::new(70).unwrap();
        let role = RootRoleId::new(1).unwrap();
        let launch = LaunchOperationId::new(50).unwrap();
        let assembly = AssemblyRevision::new(9).unwrap();

        let mut lifecycle = Life::new(NoopPublication::new());
        let mut resident = ResidentPageAuthority::<4, 1>::new(ResidentCapabilityKey::for_test());
        let mut window = BootImportWindowAuthority::<2>::new();
        let space = lifecycle.address_space_begin().unwrap();
        let address_space = AddressSpaceId::new(space.slot, space.generation).unwrap();
        let capacity = lifecycle
            .reserve_boot_root_launch_capacity(space, generation, role, 0)
            .unwrap();

        let mut layout = testutil::fixture_boot_layout(launch, assembly);
        for record in layout.mappings.iter().flatten().copied() {
            lifecycle.address_space_map(space, record).unwrap();
        }

        let seed = BootImportWindowSeed::new(
            generation,
            [0x21; 32],
            7,
            role,
            address_space,
            WINDOW_GVA,
            EXACT_BYTES,
            1,
            [0x31; 32],
        )
        .unwrap();
        window.begin(seed).unwrap();
        assert_eq!(window.begin(seed), Err(KernelStatus::AlreadyCompleted));
        let mut backing_operations = [0u64; 2];
        for index in 0..2 {
            let request = window
                .reserve_next_page(space, &mut lifecycle, &mut resident)
                .unwrap();
            assert_eq!(request.byte_offset(), index as u64 * vm::PAGE_SIZE);
            assert_eq!(
                request.source_bytes(),
                if index == 0 { vm::PAGE_SIZE as u32 } else { 17 }
            );
            let operation = 100 + index as u64;
            backing_operations[index] = operation;
            let backing = BootTransportBackingReceipt::from_hivebase(
                request.identity(),
                request.page(),
                0x0000_2000_0000 + index as u64 * vm::PAGE_SIZE,
                operation,
            )
            .unwrap();
            if index == 0 {
                let wrong_identity = BootTransportPageIdentity::new(
                    generation,
                    8,
                    address_space,
                    index as u32,
                    window.binding_digest(),
                )
                .unwrap();
                let rejected = BootTransportBackingReceipt::from_hivebase(
                    wrong_identity,
                    request.page(),
                    0x0000_3000_0000,
                    99,
                )
                .unwrap();
                match window.bind_reserved_page_backing(
                    index,
                    rejected,
                    &mut lifecycle,
                    &mut resident,
                ) {
                    Err((KernelStatus::InvalidDescriptor, Some(returned))) => {
                        assert_eq!(returned.operation(), 99);
                    }
                    _ => panic!("wrong transport identity must return the intact receipt"),
                }
            }
            let content = BootTransportContentReceipt::from_hivebase(
                request.identity(),
                request.page(),
                operation,
                200 + index as u64,
                [0x40 + index as u8; 32],
                300 + index as u64,
            )
            .unwrap();
            let _binding = match window.bind_reserved_page_backing(
                index,
                backing,
                &mut lifecycle,
                &mut resident,
            ) {
                Ok(binding) => binding,
                Err(_) => panic!("fixture backing must bind"),
            };
            assert_eq!(
                window
                    .publish_bound_page(index, content, &mut lifecycle, &mut resident)
                    .unwrap(),
                index == 1
            );
        }
        assert_eq!(window.phase(), BootImportWindowPhase::PagesLive);
        assert_eq!(
            window.seal(
                BootImportWindowSealReceipt::from_hivebase(
                    window.binding_digest(),
                    2,
                    [0x32; 32],
                    400,
                )
                .unwrap(),
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(window.phase(), BootImportWindowPhase::PagesLive);
        let projection = window
            .seal(
                BootImportWindowSealReceipt::from_hivebase(
                    window.binding_digest(),
                    2,
                    [0x31; 32],
                    400,
                )
                .unwrap(),
            )
            .unwrap();
        layout.seal.boot_import_window = Some(projection);
        lifecycle.address_space_seal(space, layout.seal).unwrap();

        // The whole-root failure coupling observes each transport leaf without reserving an
        // unmap token. A mismatched resident is rejected while the sealed window and PTEs stay
        // untouched; the exact retained page identity then passes the same read-only gate.
        let detach_gate = lifecycle
            .prepare_boot_import_window_close(address_space, projection)
            .unwrap();
        let first_page = window.facts[0].expect("fixture retains first transport fact");
        assert_eq!(
            lifecycle.preflight_boot_import_window_page_detach(
                &detach_gate,
                0,
                window.facts[1]
                    .expect("fixture retains second transport fact")
                    .page()
                    .resident_id(),
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(window.phase(), BootImportWindowPhase::Sealed);
        lifecycle
            .preflight_boot_import_window_page_detach(
                &detach_gate,
                0,
                first_page.page().resident_id(),
            )
            .unwrap();
        assert_eq!(
            lifecycle.preflight_boot_import_window_page_detach(
                &detach_gate,
                2,
                first_page.page().resident_id(),
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut wrong_projection = projection;
        wrong_projection.gva += vm::PAGE_SIZE;
        assert!(matches!(
            lifecycle.prepare_boot_import_window_close(address_space, wrong_projection),
            Err(KernelStatus::StalePermit)
        ));
        assert_eq!(window.phase(), BootImportWindowPhase::Sealed);

        // transport 不在 MappingSet 中，但缺页、W/X 或额外 leaf 任一都会使 seal 失败；
        // successful seal 因而同时证明 exact 两页均为 RO+NX。
        assert!(layout.mappings.iter().flatten().all(|record| {
            let end = record.base + record.size;
            WINDOW_GVA + 2 * vm::PAGE_SIZE <= record.base || WINDOW_GVA >= end
        }));

        let spec = BootRootLaunchSpec {
            context: BoundExecutionContext {
                subject: ExecutionSubject::BootRoot { generation, role },
                workspace: crate::lifecycle::WorkspaceGeneration {
                    workspace: WorkspaceId::new(20).unwrap(),
                    generation: 1,
                },
                package_instance: PackageInstanceId::new(1).unwrap(),
                process: capacity.process(),
            },
            launch,
            assembly,
            abi_revision: KERNEL_ABI_REVISION,
            execution_class: ExecutionClass::NativeRv64Integer,
            deadline: AbsoluteDeadline::new(150, 3),
            entry: MappingId::new(testutil::FIXTURE_ENTRY).unwrap(),
            entry_offset: testutil::FIXTURE_ENTRY_OFFSET,
            stack: MappingId::new(testutil::FIXTURE_STACK).unwrap(),
            initial_sp_offset: testutil::FIXTURE_SP_OFFSET,
            tls: Some(MappingId::new(testutil::FIXTURE_TLS).unwrap()),
            tls_offset: 0,
            initial_handle_count: 0,
        };
        let draft_plan = lifecycle
            .prepare_boot_root_launch_draft(&capacity, spec)
            .unwrap();
        let draft = lifecycle.commit_boot_root_launch_draft(capacity, draft_plan);
        let mut no_handles: [Option<PreparedBootInitialHandle>; 0] = [];
        let handle_plan = lifecycle
            .prepare_boot_root_handle_staging(&draft, &no_handles)
            .unwrap();
        let table = lifecycle.commit_boot_root_handle_staging(&draft, handle_plan, &mut no_handles);
        let start_plan = lifecycle
            .preflight_boot_start_commit(&draft, None, table, &NoObjects, Deadline::new(100, 3))
            .unwrap();
        let start = lifecycle.commit_boot_start_with(
            start_plan,
            BootStartPublicationEffects {
                provides_ipc: false,
                requires_device_reclaim: false,
            },
            |_, _| {},
        );
        let handoff = ObjectRef::new(HandleType::BootMemoryHandoff, 0, 1).unwrap();
        let armed = BootMemoryHandoffArmedFact::for_test(
            handoff, generation, role, start, table, [0x55; 32],
        );
        let wrong_armed = BootMemoryHandoffArmedFact::for_test(
            handoff, generation, role, start, table, [0x56; 32],
        );
        assert_eq!(
            window.preflight_terminal_binding(armed),
            Err(KernelStatus::WrongState)
        );
        window.arm(armed, &lifecycle).unwrap();
        assert_eq!(window.preflight_terminal_binding(armed), Ok(()));
        assert_eq!(
            window.preflight_terminal_binding(wrong_armed),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            window.describe(handoff, start).unwrap(),
            BootImportWindowDescription {
                gva: WINDOW_GVA,
                exact_bytes: EXACT_BYTES,
                schema_revision: 1,
            }
        );
        let wrong_handoff = ObjectRef::new(HandleType::BootMemoryHandoff, 0, 2).unwrap();
        assert_eq!(
            window.describe(wrong_handoff, start),
            Err(KernelStatus::StalePermit)
        );

        let mut prepared_page_unmaps =
            [const { MaybeUninit::<vm::PreparedPageUnmap>::uninit() }; 2];
        let abandoned_close = window
            .prepare_close(
                handoff,
                start,
                &mut lifecycle,
                &resident,
                &mut prepared_page_unmaps,
            )
            .unwrap();
        assert_eq!(window.phase(), BootImportWindowPhase::ClosePrepared);
        assert_eq!(
            window.preflight_terminal_binding(armed),
            Err(KernelStatus::WrongState)
        );
        window.abort_prepared_close(abandoned_close, &mut lifecycle, &mut prepared_page_unmaps);
        assert_eq!(window.phase(), BootImportWindowPhase::Armed);
        assert_eq!(window.preflight_terminal_binding(armed), Ok(()));
        assert_eq!(
            window.preflight_terminal_binding(wrong_armed),
            Err(KernelStatus::StalePermit)
        );
        assert!(lifecycle
            .verify_boot_import_window_open(address_space, projection)
            .is_ok());
        let second_fact = window.facts[1]
            .take()
            .expect("fixture has second page fact");
        assert!(matches!(
            window.prepare_close(
                handoff,
                start,
                &mut lifecycle,
                &resident,
                &mut prepared_page_unmaps,
            ),
            Err(KernelStatus::StalePermit)
        ));
        assert_eq!(window.phase(), BootImportWindowPhase::Armed);
        window.facts[1] = Some(second_fact);
        let close = window
            .prepare_close(
                handoff,
                start,
                &mut lifecycle,
                &resident,
                &mut prepared_page_unmaps,
            )
            .unwrap();
        let closures = lifecycle.test_translation_closures();
        window.commit_close(
            close,
            &mut lifecycle,
            &mut resident,
            &mut prepared_page_unmaps,
        );
        assert_eq!(lifecycle.test_translation_closures(), closures + 2);
        assert_eq!(window.phase(), BootImportWindowPhase::Closing);
        assert_eq!(window.preflight_terminal_binding(armed), Ok(()));
        assert_eq!(
            window.preflight_terminal_binding(wrong_armed),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            lifecycle.verify_boot_import_window_open(address_space, projection),
            Err(KernelStatus::StalePermit)
        );
        let request0 = window.scrub_request(0).unwrap();
        let request1 = window.scrub_request(1).unwrap();
        assert_eq!(request0.backing_operation(), backing_operations[0]);
        assert_eq!(request1.backing_operation(), backing_operations[1]);
        let wrong_scrubbed =
            ScrubbedResidentReceipt::from_hivebase(request0.page(), backing_operations[0] + 1)
                .unwrap();
        let status = match window.prepare_recycle_page(0, wrong_scrubbed, &resident) {
            Err((status, _)) => status,
            Ok(_) => panic!("wrong scrub operation must fail closed"),
        };
        assert_eq!(status, KernelStatus::OperationDenied);
        assert_eq!(window.phase(), BootImportWindowPhase::Closing);
        let recycle = window
            .prepare_recycle_page(
                0,
                ScrubbedResidentReceipt::from_hivebase(request0.page(), backing_operations[0])
                    .unwrap(),
                &resident,
            )
            .unwrap();
        window.commit_recycle_page(recycle, &mut resident);
        let recycle = window
            .prepare_recycle_page(
                1,
                ScrubbedResidentReceipt::from_hivebase(request1.page(), backing_operations[1])
                    .unwrap(),
                &resident,
            )
            .unwrap();
        window.commit_recycle_page(recycle, &mut resident);
        assert_eq!(window.phase(), BootImportWindowPhase::Closed);
        assert_eq!(window.preflight_terminal_binding(armed), Ok(()));
        assert_eq!(
            window.preflight_terminal_binding(wrong_armed),
            Err(KernelStatus::StalePermit)
        );
        window.reset_after_mm_import();
        assert_eq!(window.phase(), BootImportWindowPhase::Vacant);
        assert_eq!(
            window.preflight_terminal_binding(armed),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(window.page_count(), 0);
        assert_eq!(window.binding_digest(), [0; 32]);
        assert_eq!(window.scrub_request(0), Err(KernelStatus::OperationDenied));
        assert_eq!(
            window.describe(handoff, start),
            Err(KernelStatus::StalePermit)
        );
        let stale_scrubbed =
            ScrubbedResidentReceipt::from_hivebase(request0.page(), backing_operations[0]).unwrap();
        assert!(matches!(
            window.prepare_recycle_page(0, stale_scrubbed, &resident),
            Err((KernelStatus::OperationDenied, _))
        ));
    }
}
