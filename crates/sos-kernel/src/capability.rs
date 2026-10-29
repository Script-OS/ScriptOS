//! Per-Process typed generational handle table。
//!
//! `shared` 只定义 raw 位布局，`security` 只定义授权收窄规则；本模块拥有真正
//! 的 local slot、对象引用和 transfer 提交点。公开方法要求调用者已经独占相关
//! Process authority gate；当前单 hart 内核由 trap 临界区满足，SMP 阶段必须以
//! 同一 gate 加锁，不能另外实现一套并发路径。

use security::{
    Deadline, GrantBounds, GrantCeiling, GrantUseError, NarrowError, RevocationStamp, Rights,
};
use shared::kernel_abi::{
    CapInvokeRequest, GrantRestriction, HandleAttachment, HandleType, InvocationDescriptorHeader,
    KernelStatus, RawHandle, TransferMode, TrapResultWords, MAX_DESCRIPTOR_WORDS,
    MAX_HANDLE_ATTACHMENTS, MAX_INVOCATION_DESCRIPTOR_BYTES, META_OPERATION_CLOSE,
    META_OPERATION_DUPLICATE, META_OPERATION_RESTRICT,
};

/// 当前实现的 per-Process 容量参数，不属于 Native ABI。
pub const MAX_HANDLES_PER_PROCESS: usize = 32;

/// 对内核对象 arena 中 exact generation 的引用；不含裸指针或用户地址。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjectRef {
    pub kind: HandleType,
    pub slot: u32,
    pub generation: u32,
}

/// Content-addressed identity of one exact process-local HandleTable view.
///
/// This is provenance/audit evidence, not a capability and not a second mutable
/// table epoch. The digest covers every bounded slot including vacant next
/// generations, staging phases and retired slots, so rollback to the exact same
/// authority state intentionally reproduces the same identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandleTableSnapshotId([u8; 32]);

impl HandleTableSnapshotId {
    pub const fn bytes(self) -> [u8; 32] {
        self.0
    }
}

impl ObjectRef {
    pub const fn new(kind: HandleType, slot: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            return None;
        }
        Some(Self {
            kind,
            slot,
            generation,
        })
    }
}

/// HandleTable 与具体对象 arena 之间唯一的引用生命周期和 Buffer 数据边界。
///
/// 调用方必须在同一个 per-Process authority gate 与 object arena gate 下调用这些
/// 方法。`retain` 可以在 effect 发布前失败；一旦成功，随后 table publish 不再有
/// 可失败步骤。`release` 必须不可失败，即使 provider 已死或业务对象已终止也要
/// 消耗 exact object generation 的一个 kernel reference。
///
/// `buffer_len` 与 `read_buffer_exact` 操作已经由 BufferHandle 固定的授权窗口，不
/// 接受用户 VA。读取只允许从窗口起点复制 `output.len()` 的有界前缀；调用 schema
/// 必须先用 `buffer_len` 决定它要求“恰好等长”还是“至少覆盖”。这样 exact
/// GrantRestriction 和可带更大窗口的 WaitSpec 数组不会共享一个含混的长度规则。
/// Receipt minted only by the real result-publication commit. It is transient,
/// not a journal or a caller-supplied terminal/count observation.
#[must_use]
pub struct PublishedResultAttachments {
    invocation: ObjectRef,
    count: usize,
}
impl PublishedResultAttachments {
    pub const fn invocation(&self) -> ObjectRef { self.invocation }
    pub const fn count(&self) -> usize { self.count }
}

pub trait ObjectAccess {
    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus>;

    /// Validate final handle-reference consumption without consulting use-time revocation.
    /// Typed terminal authorities override this for objects whose live-use state is already
    /// revoked but whose exact references still need to be drained.
    fn preflight_final_reference_release(
        &self,
        _object: ObjectRef,
        _count: u32,
    ) -> Result<(), KernelStatus> {
        Err(KernelStatus::UnsupportedOperation)
    }

    /// Wait projection for non-IPC kinds routed under the original object authority gate.
    fn external_wait_source(&self, _object: ObjectRef, _rights: Rights, _interests: u32)
        -> Result<crate::wait::WaitSourceId, KernelStatus> {
        Err(KernelStatus::UnsupportedOperation)
    }

    fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus>;

    fn read_buffer_exact(&self, object: ObjectRef, output: &mut [u8]) -> Result<(), KernelStatus>;

    /// Classify whether this exact object generation is fully governed by the generic
    /// HandleTable transfer transaction. The default is deliberately fail-closed for Buffer:
    /// only the real Buffer authority may distinguish immutable control/DmaWindow objects from
    /// MM-backed bulk custody that requires a lifecycle/MM outer gate.
    fn preflight_generic_ipc_transfer(&self, object: ObjectRef) -> Result<(), KernelStatus> {
        if object.kind == HandleType::Buffer {
            Err(KernelStatus::UnsupportedOperation)
        } else {
            Ok(())
        }
    }

    /// Authorities without MM-backed bulk state have no match. The real ObjectAuthority
    /// overrides this classifier so generic terminal convenience paths cannot bypass the
    /// lifecycle/MM return transaction.
    fn ipc_bulk_buffer_for_invocation(
        &self,
        _invocation: ObjectRef,
    ) -> Result<Option<ObjectRef>, KernelStatus> {
        Ok(None)
    }

    /// Read the original receiver-local peer copy binding. It is never an MM bulk loan.
    fn ipc_peer_receive_buffer_binding(&self, _buffer: ObjectRef)
        -> Result<Option<crate::buffer::PeerReceiveBufferBinding>, KernelStatus> {
        Ok(None)
    }

    /// Called after the exact Move result batch is actually published, before
    /// terminal cleanup can release an abandoned result. Typed outer authorities
    /// finish their prevalidated ownership transfer here without fallible work.
    fn commit_result_attachment_publication(&mut self, _published: PublishedResultAttachments) {}

    /// A public Duplicate is distinct from an authority's internal retained custody reference.
    fn preflight_handle_duplicate(&self, _object: ObjectRef) -> Result<(), KernelStatus> { Ok(()) }

    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus>;

    fn release(&mut self, object: ObjectRef);

    /// Reference destruction for objects whose terminal state belongs to the shared WaitCore.
    /// The IPC composite owns that core; external arenas never retain an alias to it.
    fn release_with_wait_core<const T: usize, const S: usize, const R: usize>(
        &mut self, object: ObjectRef, _waits: &mut crate::wait::WaitCore<T, S, R>,
    ) -> [crate::wait::WakeBatch<T>; 2] {
        self.release(object);
        [crate::wait::WakeBatch::new(), crate::wait::WakeBatch::new()]
    }

    fn preflight_release_with_wait_core<const T: usize, const S: usize, const R: usize>(
        &self, object: ObjectRef, count: u32, _waits: &crate::wait::WaitCore<T, S, R>,
    ) -> Result<(), KernelStatus> {
        self.preflight_final_reference_release(object, count)
    }
}

/// Buffer interface revision 1 的 Read right。其位只在 Buffer domain 内解释。
pub const BUFFER_READ: Rights = Rights::from_bits(shared::kernel_abi::BUFFER_RIGHT_READ);
/// Buffer interface revision 1 的 Write right。普通bulk RW mapping必须同时携带Read，
/// 因为RISC-V不存在可用的write-only leaf。
pub const BUFFER_WRITE: Rights = Rights::from_bits(shared::kernel_abi::BUFFER_RIGHT_WRITE);
pub const BUFFER_READ_WRITE: Rights = Rights::from_bits(
    shared::kernel_abi::BUFFER_RIGHT_READ | shared::kernel_abi::BUFFER_RIGHT_WRITE,
);
/// Buffer interface revision 1 的 DMA-binding right。control snapshot永不拥有该right。
pub const BUFFER_BIND_DMA: Rights = Rights::from_bits(shared::kernel_abi::BUFFER_RIGHT_BIND_DMA);

/// Borrowed handle 的 invocation-local 生命周期键。零值不签发。
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BorrowScopeId(u64);

impl BorrowScopeId {
    pub const fn new(raw: u64) -> Option<Self> {
        if raw == 0 {
            None
        } else {
            Some(Self(raw))
        }
    }
}

/// Effect-free snapshot of every request reservation/BorrowScope entry that terminal cleanup may
/// remove for one exact Invocation. Move/Delegate handles already delivered to the provider are
/// intentionally absent: they are permanent capabilities, not invocation-lifetime loans.
#[must_use = "prepared request attachment cleanup must commit in the terminal IPC gate"]
#[derive(PartialEq, Eq)]
pub(crate) struct PreparedRequestAttachmentRelease {
    invocation: ObjectRef,
    expected_released: usize,
}

/// Opaque identity for the exact published ordinary StartPermit + Namespace Move pair owned by
/// an Invocation. The enclosing lifecycle/IPC composite closes the permit through its typed
/// terminal path; this token removes both provider reservations and releases the Namespace view.
#[must_use = "ordinary StartPermit reservation release must commit in its lifecycle terminal gate"]
pub(crate) struct OrdinaryStartPermitRequestCustody {
    invocation: ObjectRef,
    permit: ObjectRef,
    namespace: ObjectRef,
    namespace_grant: GrantCeiling,
    provider_snapshot: HandleTableSnapshotId,
    permit_slot: usize,
    permit_generation: u32,
    permit_source_slot: u32,
    permit_source_generation: u32,
    namespace_slot: usize,
    namespace_generation: u32,
    namespace_source_slot: u32,
    namespace_source_generation: u32,
    extras: [Option<OrdinaryInitialReservation>; shared::namespace::MAX_INITIAL_EXTRAS],
    extra_count: usize,
}

#[derive(Clone, Copy)]
struct OrdinaryInitialReservation {
    slot: usize,
    generation: u32,
    capability: Capability,
    source_slot: u32,
    source_generation: u32,
}

impl OrdinaryStartPermitRequestCustody {
    pub(crate) const fn invocation(&self) -> ObjectRef { self.invocation }
    pub(crate) const fn permit(&self) -> ObjectRef { self.permit }
    pub(crate) const fn namespace(&self) -> ObjectRef { self.namespace }
    pub(crate) const fn namespace_grant(&self) -> GrantCeiling { self.namespace_grant }
    pub(crate) const fn extra_count(&self) -> usize { self.extra_count }
    pub(crate) fn initial_attachments(&self) -> impl Iterator<Item = (RawHandle, ObjectRef, GrantCeiling)> + '_ {
        self.extras[..self.extra_count].iter().flatten().map(|entry| (
            RawHandle::new(entry.slot as u32, entry.generation, entry.capability.object.kind)
                .expect("validated initial reservation has a typed raw handle"),
            entry.capability.object, entry.capability.grant))
    }
    pub(crate) fn initial_grants(&self) -> impl Iterator<Item = (HandleType, GrantCeiling)> + '_ {
        self.extras[..self.extra_count].iter().flatten().map(|entry| (entry.capability.object.kind, entry.capability.grant))
    }
    pub(crate) const fn provider_snapshot(&self) -> HandleTableSnapshotId {
        self.provider_snapshot
    }
}

fn is_canonical_start_permit_observation_grant(grant: GrantCeiling) -> bool {
    grant.bounds.rights.bits() == 0
        && grant.bounds.deadline.ticks == 0
        && grant.bounds.deadline.clock_epoch == 0
        && grant.bounds.operation_budget_ceiling == 0
        && grant.bounds.delegation_depth == 0
        && grant.revocation == RevocationStamp::new(0, 0)
}

/// Effect-free snapshot of the published result reservations abandoned with the last
/// Invocation observation. Result attachments cannot be Borrowed, so this token covers only the
/// exact reserved slots owned by the Invocation operation.
#[must_use = "prepared result attachment cleanup must commit in the Invocation close gate"]
pub(crate) struct PreparedResultAttachmentRelease {
    invocation: ObjectRef,
    expected_released: usize,
}

impl PreparedResultAttachmentRelease {
    pub(crate) const fn count(&self) -> usize {
        self.expected_released
    }
}

impl PreparedRequestAttachmentRelease {
    pub(crate) const fn invocation(&self) -> ObjectRef {
        self.invocation
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.expected_released == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Retention {
    Owned,
    Borrowed(BorrowScopeId),
}

/// Handle-local Move 约束；不进入 wire。首次 InitialHandle staging 后，
/// lifecycle 把控制 StartPermit 标成 coordinator-pinned，所有 attachment
/// 入口据此拒绝再次 Move；Commit/Abort 清空 staging 后解除。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mobility {
    Movable,
    CoordinatorPinned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capability {
    pub object: ObjectRef,
    pub grant: GrantCeiling,
    retention: Retention,
    mobility: Mobility,
}

impl Capability {
    pub const fn is_borrowed(self) -> bool {
        matches!(self.retention, Retention::Borrowed(_))
    }

    pub(crate) fn borrowed_invocation(self) -> Result<Option<ObjectRef>, KernelStatus> {
        let Retention::Borrowed(scope) = self.retention else { return Ok(None); };
        let parts = RawHandle::from_raw_unchecked(scope.0).decode().ok_or(KernelStatus::StalePermit)?;
        if parts.kind != HandleType::Invocation { return Err(KernelStatus::StalePermit); }
        ObjectRef::new(HandleType::Invocation, parts.slot, parts.generation)
            .map(Some).ok_or(KernelStatus::StalePermit)
    }

    pub(crate) const fn is_coordinator_pinned(self) -> bool {
        matches!(self.mobility, Mobility::CoordinatorPinned)
    }

    pub(crate) const fn is_process_reclaim_coordinator(self) -> bool {
        matches!(self.object.kind, HandleType::Process)
            && self.grant.bounds.rights.bits() & shared::kernel_abi::PROCESS_RIGHT_COORDINATE_RECLAIM
                != 0
    }
}

/// Mechanical target observation. Its authority survives target finalization; it is never
/// checked against a recycled Process arena or consumed as a fresh service-use grant.
pub(crate) fn process_reclaim_coordinator_grant() -> GrantCeiling {
    GrantCeiling::new(
        GrantBounds::new(
            Rights::from_bits(shared::kernel_abi::PROCESS_RIGHT_COORDINATE_RECLAIM),
            Deadline::new(0, 0),
            0,
            0,
        ),
        RevocationStamp::new(0, 0),
    )
}

/// 这些 handle 的最后 observation 都必须和各自的 authority 状态机共同终结，
/// 不能由通用 HandleTable meta operation 独立释放或复制。
const fn requires_typed_terminal(kind: HandleType) -> bool {
    matches!(
        kind,
        HandleType::StartPermit
            | HandleType::BootMemoryHandoff
            | HandleType::MemoryControl
            | HandleType::AuditStream
            | HandleType::LaunchAuthority
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    /// `next_generation` 是下一次签发值；1 表示该槽从未签发。
    Vacant { next_generation: u32 },
    Occupied {
        generation: u32,
        capability: Capability,
    },
    /// StartCommit 前的 Move source；raw handle 暂不可使用，但 generation 尚未
    /// 消耗。abort 必须把同一 capability 原样恢复为 Occupied。
    Escrowed {
        generation: u32,
        capability: Capability,
        operation: ObjectRef,
    },
    /// 原子操作的目标槽。该 raw handle 从未发布；`published` 只表示所属
    /// Invocation 已进入 Endpoint FIFO，并不让 target Process 解析该 slot。
    /// StartCommit 不经过中间 publish phase，始终保持 false 直到直接转 Occupied。
    Reserved {
        generation: u32,
        capability: Capability,
        operation: ObjectRef,
        mode: TransferMode,
        source_slot: u32,
        source_generation: u32,
        published: bool,
    },
    /// BootServiceSet 的 typed producer 直接把一个 owned reservation 交给目标
    /// Process table；它没有、也不得伪造 caller/source table。raw handle 在 boot
    /// StartCommit 前从未发布，abort 必须把该 exact owned reference 交回 producer
    /// composite 的不可失败 release hook。
    BootStaged {
        generation: u32,
        capability: Capability,
        operation: ObjectRef,
    },
    /// Ordinary target-self observation from the exact lifecycle draft. It has no caller
    /// table source or transferable reservation. Only the same StartPermit may publish/abort it.
    KernelStaged {
        generation: u32,
        capability: Capability,
        operation: ObjectRef,
    },
    /// The current MM producer reserves capacity before Source has any public reference.
    /// This slot contains no capability and cannot be resolved or copied as an attachment.
    #[cfg(feature = "c4-memory-import")]
    SourceReserved {
        generation: u32,
        producer: SourceProducerKey,
    },
    /// generation 已用尽，当前 Process 生命周期内永不再签发。
    Retired,
}

impl Slot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

/// Selects one original MM/HS operation and incarnation. This is replay identity, not a grant;
/// the production composite still resolves the live MemoryControl and received request.
#[cfg(feature = "c4-memory-import")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SourceProducerKey {
    pub boot_generation: u64,
    pub control: ObjectRef,
    pub control_epoch: u64,
    pub process: ObjectRef,
    pub lifecycle_epoch: u64,
    pub operation_id: u64,
}

#[cfg(feature = "c4-memory-import")]
impl SourceProducerKey {
    pub(crate) fn validate(self) -> Result<(), KernelStatus> {
        if self.boot_generation == 0
            || self.control.kind != HandleType::MemoryControl
            || self.control.generation == 0
            || self.control_epoch == 0
            || self.process.kind != HandleType::Process
            || self.process.generation == 0
            || self.lifecycle_epoch == 0
            || self.operation_id == 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(())
    }
}

/// The producer keeps this unique token until seal adoption or physical cancellation.
/// It never exposes a raw handle before a real owned Source reference exists.
#[cfg(feature = "c4-memory-import")]
#[must_use = "the Source producer must adopt or cancel its reserved table slot"]
pub(crate) struct ReservedSourceHandle {
    slot: usize,
    generation: u32,
    producer: SourceProducerKey,
}

#[cfg(feature = "c4-memory-import")]
impl ReservedSourceHandle {
    pub(crate) const fn producer(&self) -> SourceProducerKey {
        self.producer
    }
}

/// raw handle 的解释域。相同整数放进另一张表时只可能解析到那张表自己的对象。
pub struct HandleTable<const N: usize> {
    slots: [Slot; N],
}

/// One exact HandleTable observation selected by a final-release preflight.  This is a
/// short-lived plan, not a second table: commit rechecks the table snapshot and removes this
/// exact slot from the table that remains the sole source of truth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PreparedHandleClose {
    slot: usize,
    generation: u32,
    capability: Capability,
    published_reservation: bool,
}

impl PreparedHandleClose {
    pub(crate) const fn object(self) -> ObjectRef {
        self.capability.object
    }
}

impl<const N: usize> HandleTable<N> {
    pub const fn new() -> Self {
        assert!(N <= RawHandle::SLOT_MASK as usize + 1);
        Self {
            slots: [Slot::fresh(); N],
        }
    }

    pub fn occupied(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| matches!(slot, Slot::Occupied { .. }))
            .count()
    }

    pub fn available(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| matches!(slot, Slot::Vacant { .. }))
            .count()
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn reserve_source_handle(
        &mut self,
        producer: SourceProducerKey,
    ) -> Result<ReservedSourceHandle, KernelStatus> {
        self.validate_new_source_producer(producer)?;
        let (slot, generation) = self
            .slots
            .iter()
            .enumerate()
            .find_map(|(index, state)| {
                if let Slot::Vacant { next_generation } = state {
                    Some((index, *next_generation))
                } else {
                    None
                }
            })
            .ok_or(KernelStatus::HandleTableFull)?;
        self.slots[slot] = Slot::SourceReserved {
            generation,
            producer,
        };
        Ok(ReservedSourceHandle {
            slot,
            generation,
            producer,
        })
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn validate_new_source_producer(
        &self,
        producer: SourceProducerKey,
    ) -> Result<(), KernelStatus> {
        producer.validate()?;
        if self.slots.iter().any(|slot| {
            matches!(slot,
            Slot::SourceReserved { producer: found, .. } if *found == producer)
        }) {
            // Replay must use the token retained by the original Source owner.
            return Err(KernelStatus::OperationDenied);
        }
        Ok(())
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn validate_source_handle_reservation(
        &self,
        reservation: &ReservedSourceHandle,
    ) -> Result<(), KernelStatus> {
        if self.slots.get(reservation.slot).is_some_and(|state| {
            matches!(state,
            Slot::SourceReserved { generation, producer }
                if *generation == reservation.generation && *producer == reservation.producer)
        }) {
            Ok(())
        } else {
            Err(KernelStatus::StalePermit)
        }
    }

    /// Validate the original cap-free slot before any Seal effect. Publication uses this
    /// exact generation and the initial reference; it does not allocate or retain again.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn preflight_source_publication(
        &self,
        reservation: &ReservedSourceHandle,
        object: ObjectRef,
        grant: GrantCeiling,
    ) -> Result<RawHandle, KernelStatus> {
        self.validate_source_handle_reservation(reservation)?;
        let id = crate::objects::SourceId::from_object(object)?;
        if grant.revocation != id.revocation()
            || grant.bounds.rights.bits() != shared::sealed_object::SOURCE_RIGHT_READ
            || grant.bounds.operation_budget_ceiling == 0 {
            return Err(KernelStatus::OperationDenied);
        }
        RawHandle::new(reservation.slot as u32, reservation.generation, HandleType::Source)
            .ok_or(KernelStatus::ResourceExhausted)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn commit_source_publication(
        &mut self,
        reservation: ReservedSourceHandle,
        object: ObjectRef,
        grant: GrantCeiling,
        raw: RawHandle,
    ) {
        assert_eq!(self.preflight_source_publication(&reservation, object, grant), Ok(raw));
        self.slots[reservation.slot] = Slot::Occupied {
            generation: reservation.generation,
            capability: Capability { object, grant, retention: Retention::Owned, mobility: Mobility::Movable },
        };
    }

    /// Physical cancellation is established by the Source owner before this local commit.
    /// An unpublished raw generation has not been spent and returns to the exact vacant state.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn cancel_source_handle_reservation(&mut self, reservation: ReservedSourceHandle) {
        self.validate_source_handle_reservation(&reservation)
            .expect("Source cancellation preflights its original MM table reservation");
        self.slots[reservation.slot] = Slot::Vacant {
            next_generation: reservation.generation,
        };
    }

    /// 当前 Process 表中引用 exact object generation 的用户可见 handle 数。
    /// reservation/escrow 不是观察权，不计入这个数字。
    pub(crate) fn object_handle_count(&self, object: ObjectRef) -> usize {
        self.slots
            .iter()
            .filter(|slot| {
                matches!(
                    slot,
                    Slot::Occupied { capability, .. } if capability.object == object
                )
            })
            .count()
    }

    /// StartCommit 前的 escrow/reservation 数量。它们不属于用户可见 occupied，
    /// 但 Process finalization 前必须由 exact LaunchOperation commit/abort 清零。
    pub fn pending(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| match slot {
                Slot::Escrowed { .. }
                | Slot::Reserved { .. }
                | Slot::BootStaged { .. }
                | Slot::KernelStaged { .. } => true,
                #[cfg(feature = "c4-memory-import")]
                Slot::SourceReserved { .. } => true,
                _ => false,
            })
            .count()
    }

    /// 尚未 commit/abort 的 Prepare。D90 freeze 必须先看到它并拒绝，
    /// 不能在局部 close 后再报错。已 publish 的 reservation 可以随 finalize
    /// `close_all` 释放。
    pub fn has_unpublished_staging(&self) -> bool {
        self.slots.iter().any(|slot| match slot {
            Slot::Escrowed { .. }
            | Slot::Reserved {
                published: false, ..
            }
            | Slot::BootStaged { .. }
            | Slot::KernelStaged { .. } => true,
            #[cfg(feature = "c4-memory-import")]
            Slot::SourceReserved { .. } => true,
            _ => false,
        })
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn source_reservation_count(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| matches!(slot, Slot::SourceReserved { .. }))
            .count()
    }

    /// Only the original Source owner's opaque proof may cover cap-free slots for MM D90.
    /// All capability staging retains its ordinary rejection, including child launches.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn preflight_source_death_retention(
        &self,
        coverage: &crate::objects::SourceD90Coverage,
        process: ObjectRef,
        epoch: crate::lifecycle::LifecycleEpoch,
    ) -> Result<(), KernelStatus> {
        coverage.validate_table(self.snapshot_id(), process, epoch)?;
        if self.slots.iter().any(|slot| {
            matches!(
                slot,
                Slot::Escrowed { .. }
                    | Slot::Reserved {
                        published: false,
                        ..
                    }
                    | Slot::BootStaged { .. }
                    | Slot::KernelStaged { .. }
            )
        }) {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// freeze commit 固定的只读 attachment 快照。只包含已安装 Occupied 和
    /// 已 publish 的 reservation，不含 escrow/未发布 Prepare。
    pub fn snapshot_attachments(&self, out: &mut [Option<ObjectRef>]) -> usize {
        let mut count = 0;
        for slot in &self.slots {
            let object = match slot {
                Slot::Occupied { capability, .. } => capability.object,
                Slot::Reserved {
                    capability,
                    published: true,
                    ..
                } => capability.object,
                _ => continue,
            };
            if count < out.len() {
                out[count] = Some(object);
            }
            count += 1;
        }
        count
    }

    pub fn is_quiescent(&self) -> bool {
        self.slots
            .iter()
            .all(|slot| matches!(slot, Slot::Vacant { .. } | Slot::Retired))
    }

    /// Fixed-cost provenance snapshot used by IPC dispatch. It never replaces
    /// live handle resolution or revocation checks.
    pub fn snapshot_id(&self) -> HandleTableSnapshotId {
        self.snapshot_id_projected(Ok)
            .expect("the identity projection cannot reject a slot")
    }

    /// Project the exact PM source after its already-authenticated whole initial-abort set.
    /// This does not authorize cleanup: the caller must first validate every source/target
    /// pair and both ordinary and Boot control sets in the same mutation gate. The original
    /// slot fold binds the complete after table, including attachments restored from Move.
    pub(crate) fn snapshot_after_initial_abort(
        &self,
        ordinary: impl Fn(ObjectRef) -> bool,
        boot: &[Option<ObjectRef>],
    ) -> Result<HandleTableSnapshotId, KernelStatus> {
        self.snapshot_id_projected(|slot| match slot {
            Slot::Escrowed { generation, mut capability, operation } if ordinary(operation) => {
                if capability.object.kind == HandleType::StartPermit && (ordinary(capability.object) || boot.contains(&Some(capability.object))) {
                    capability.mobility = Mobility::Movable;
                }
                Ok(Slot::Occupied { generation, capability })
            }
            Slot::Occupied { generation, mut capability } => {
                if capability.object.kind == HandleType::StartPermit && (ordinary(capability.object) || boot.contains(&Some(capability.object))) {
                    capability.mobility = Mobility::Movable;
                }
                Ok(Slot::Occupied { generation, capability })
            }
            Slot::Reserved { generation, mut capability, operation, mode,
                source_slot, source_generation, published: true } => {
                if capability.object.kind == HandleType::StartPermit && (ordinary(capability.object) || boot.contains(&Some(capability.object))) {
                    capability.mobility = Mobility::Movable;
                }
                Ok(Slot::Reserved { generation, capability, operation, mode,
                    source_slot, source_generation, published: true })
            }
            Slot::Vacant { .. } | Slot::Retired => Ok(slot),
            // No PM source-only coverage can authorize another transaction's hidden slot,
            // or borrow MM's opaque SourceReserved custody for a dynamic child.
            _ => Err(KernelStatus::StalePermit),
        })
    }

    /// Verify the exact boot publication transform against the sealed BootStaged table.
    /// This does not change the current table's identity or authorize any handle use. Only
    /// Occupied slots may be projected back, and every StartPermit must already be pinned.
    pub(crate) fn validate_boot_publication(
        &self,
        operation: ObjectRef,
        staged_snapshot: HandleTableSnapshotId,
    ) -> Result<(), KernelStatus> {
        validate_initial_operation(operation)?;
        let projected = self.snapshot_id_projected(|slot| match slot {
            Slot::Occupied {
                generation,
                mut capability,
            } => {
                let expected_mobility = if capability.object.kind == HandleType::StartPermit {
                    Mobility::CoordinatorPinned
                } else {
                    Mobility::Movable
                };
                if capability.mobility != expected_mobility
                    || capability.retention != Retention::Owned
                {
                    return Err(KernelStatus::StalePermit);
                }
                capability.mobility = Mobility::Movable;
                Ok(Slot::BootStaged {
                    generation,
                    capability,
                    operation,
                })
            }
            Slot::Vacant { .. } | Slot::Retired => Ok(slot),
            _ => Err(KernelStatus::StalePermit),
        })?;
        if projected != staged_snapshot {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    fn snapshot_id_projected(
        &self,
        project: impl Fn(Slot) -> Result<Slot, KernelStatus>,
    ) -> Result<HandleTableSnapshotId, KernelStatus> {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS HandleTableSnapshot v2\0");
        hasher.update(&(N as u64).to_le_bytes());
        for (index, slot) in self.slots.iter().enumerate() {
            hasher.update(&(index as u64).to_le_bytes());
            match project(*slot)? {
                Slot::Vacant { next_generation } => {
                    hasher.update(&[0]);
                    hasher.update(&next_generation.to_le_bytes());
                }
                Slot::Occupied {
                    generation,
                    capability,
                } => {
                    hasher.update(&[1]);
                    hasher.update(&generation.to_le_bytes());
                    hash_capability(&mut hasher, capability);
                }
                Slot::Escrowed {
                    generation,
                    capability,
                    operation,
                } => {
                    hasher.update(&[2]);
                    hasher.update(&generation.to_le_bytes());
                    hash_capability(&mut hasher, capability);
                    hash_object_ref(&mut hasher, operation);
                }
                Slot::Reserved {
                    generation,
                    capability,
                    operation,
                    mode,
                    source_slot,
                    source_generation,
                    published,
                } => {
                    hasher.update(&[3]);
                    hasher.update(&generation.to_le_bytes());
                    hash_capability(&mut hasher, capability);
                    hash_object_ref(&mut hasher, operation);
                    hasher.update(&[mode as u8]);
                    hasher.update(&source_slot.to_le_bytes());
                    hasher.update(&source_generation.to_le_bytes());
                    hasher.update(&[published as u8]);
                }
                Slot::BootStaged {
                    generation,
                    capability,
                    operation,
                } => {
                    hasher.update(&[4]);
                    hasher.update(&generation.to_le_bytes());
                    hash_capability(&mut hasher, capability);
                    hash_object_ref(&mut hasher, operation);
                }
                Slot::KernelStaged {
                    generation,
                    capability,
                    operation,
                } => {
                    hasher.update(&[6]);
                    hasher.update(&generation.to_le_bytes());
                    hash_capability(&mut hasher, capability);
                    hash_object_ref(&mut hasher, operation);
                }
                #[cfg(feature = "c4-memory-import")]
                Slot::SourceReserved {
                    generation,
                    producer,
                } => {
                    hasher.update(&[7]);
                    hasher.update(&generation.to_le_bytes());
                    hasher.update(&producer.boot_generation.to_le_bytes());
                    hash_object_ref(&mut hasher, producer.control);
                    hasher.update(&producer.control_epoch.to_le_bytes());
                    hash_object_ref(&mut hasher, producer.process);
                    hasher.update(&producer.lifecycle_epoch.to_le_bytes());
                    hasher.update(&producer.operation_id.to_le_bytes());
                }
                Slot::Retired => {
                    hasher.update(&[5]);
                }
            }
        }
        Ok(HandleTableSnapshotId(*hasher.finalize().as_bytes()))
    }

    /// Freeze every releasable observation for a typed final release.  Unpublished staging is
    /// intentionally rejected before any other authority mutates.
    pub(crate) fn prepare_final_close_plan(
        &self,
        out: &mut [Option<PreparedHandleClose>],
    ) -> Result<(HandleTableSnapshotId, usize), KernelStatus> {
        if self.has_unpublished_staging() {
            return Err(KernelStatus::StalePermit);
        }
        let mut count = 0usize;
        for (slot, state) in self.slots.iter().enumerate() {
            let (generation, capability, published_reservation) = match *state {
                Slot::Occupied {
                    generation,
                    capability,
                } => (generation, capability, false),
                Slot::Reserved {
                    generation,
                    capability,
                    published: true,
                    ..
                } => (generation, capability, true),
                Slot::Vacant { .. } | Slot::Retired => continue,
                #[cfg(feature = "c4-memory-import")]
                Slot::SourceReserved { .. } => return Err(KernelStatus::StalePermit),
                Slot::Escrowed { .. }
                | Slot::BootStaged { .. }
                | Slot::KernelStaged { .. }
                | Slot::Reserved {
                    published: false, ..
                } => return Err(KernelStatus::StalePermit),
            };
            let Some(entry) = out.get_mut(count) else {
                return Err(KernelStatus::ResourceExhausted);
            };
            *entry = Some(PreparedHandleClose {
                slot,
                generation,
                capability,
                published_reservation,
            });
            count += 1;
        }
        Ok((self.snapshot_id(), count))
    }

    /// Project only Source references after original IPC/D130 closure. The whole table
    /// remains canonical, including MM control and any owner-proven SourceReserved slots.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn prepare_source_reference_close_plan(
        &self,
        process: ObjectRef,
        epoch: crate::lifecycle::LifecycleEpoch,
        coverage: Option<&crate::objects::SourceD90Coverage>,
        out: &mut [Option<PreparedHandleClose>],
    ) -> Result<(HandleTableSnapshotId, usize), KernelStatus> {
        if let Some(coverage) = coverage {
            self.preflight_source_death_retention(coverage, process, epoch)?;
        } else if self.has_unpublished_staging() {
            return Err(KernelStatus::StalePermit);
        }
        let mut count = 0;
        for (slot, state) in self.slots.iter().enumerate() {
            let (generation, capability, published_reservation) = match *state {
                Slot::Occupied { generation, capability } => (generation, capability, false),
                Slot::Reserved { generation, capability, published: true, .. } => (generation, capability, true),
                _ => continue,
            };
            if capability.object.kind != HandleType::Source { continue }
            if capability.retention != Retention::Owned { return Err(KernelStatus::StalePermit) }
            *out.get_mut(count).ok_or(KernelStatus::ResourceExhausted)? = Some(PreparedHandleClose {
                slot, generation, capability, published_reservation,
            });
            count += 1;
        }
        Ok((self.snapshot_id(), count))
    }

    /// Verify that no observation selected by final-release preflight drifted before the commit
    /// tail starts.  It is deliberately effect-free.
    pub(crate) fn validate_final_close_plan(
        &self,
        snapshot: HandleTableSnapshotId,
        plans: &[Option<PreparedHandleClose>],
        count: usize,
    ) -> Result<(), KernelStatus> {
        if count > plans.len() || self.snapshot_id() != snapshot {
            return Err(KernelStatus::StalePermit);
        }
        for plan in plans[..count].iter().flatten() {
            let matches = match self.slots.get(plan.slot) {
                Some(Slot::Occupied {
                    generation,
                    capability,
                }) => {
                    !plan.published_reservation
                        && *generation == plan.generation
                        && *capability == plan.capability
                }
                Some(Slot::Reserved {
                    generation,
                    capability,
                    published: true,
                    ..
                }) => {
                    plan.published_reservation
                        && *generation == plan.generation
                        && *capability == plan.capability
                }
                _ => false,
            };
            if !matches {
                return Err(KernelStatus::StalePermit);
            }
        }
        Ok(())
    }

    /// Infallible commit half of [`Self::validate_final_close_plan`].  The caller owns typed
    /// routing and therefore performs the corresponding release after this observation removal.
    pub(crate) fn commit_final_close(&mut self, plan: PreparedHandleClose) -> ObjectRef {
        let state = self.slots[plan.slot];
        let matches = match state {
            Slot::Occupied {
                generation,
                capability,
            } => {
                !plan.published_reservation
                    && generation == plan.generation
                    && capability == plan.capability
            }
            Slot::Reserved {
                generation,
                capability,
                published: true,
                ..
            } => {
                plan.published_reservation
                    && generation == plan.generation
                    && capability == plan.capability
            }
            _ => false,
        };
        assert!(matches, "final-release preflight fixed HandleTable slot");
        // Occupied entries were observable raw handles, so their generation must advance exactly
        // like `take_slot`; published reservations deliberately retain the pre-existing
        // `close_all` semantics because no raw handle was ever issued for that target slot.
        self.slots[plan.slot] = if plan.published_reservation {
            Slot::Vacant {
                next_generation: plan.generation,
            }
        } else {
            vacated_after(plan.generation)
        };
        plan.capability.object
    }

    /// 首次 StartStageHandles 的纯预检：控制 permit 必须仍是本表唯一可见的
    /// exact-generation handle。Escrowed/Reserved 状态不能冒充当前控制权。
    pub(crate) fn preflight_pin_start_permit(&self, permit: ObjectRef) -> Result<(), KernelStatus> {
        if permit.kind != HandleType::StartPermit {
            return Err(KernelStatus::WrongHandleType);
        }
        let found = self
            .slots
            .iter()
            .filter(|slot| {
                matches!(
                    slot,
                    Slot::Occupied { capability, .. } if capability.object == permit
                )
            })
            .count();
        if found == 1 {
            Ok(())
        } else {
            Err(KernelStatus::StalePermit)
        }
    }

    /// [`Self::preflight_pin_start_permit`] 后的不可失败提交。
    pub(crate) fn commit_pin_start_permit(&mut self, permit: ObjectRef) {
        let capability = self
            .slots
            .iter_mut()
            .find_map(|slot| match slot {
                Slot::Occupied { capability, .. } if capability.object == permit => {
                    Some(capability)
                }
                _ => None,
            })
            .expect("pin preflight fixed the exact StartPermit handle");
        capability.mobility = Mobility::CoordinatorPinned;
    }

    /// Commit/Abort 的不可失败终态步骤。observation 可以继续线性 Move/Close，
    /// 但 terminal permit 不会因此重新获得启动权。
    pub(crate) fn commit_unpin_start_permit(&mut self, permit: ObjectRef) {
        for slot in &mut self.slots {
            let capability = match slot {
                Slot::Occupied { capability, .. }
                | Slot::Escrowed { capability, .. }
                | Slot::Reserved { capability, .. }
                    if capability.object == permit =>
                {
                    capability
                }
                _ => continue,
            };
            capability.mobility = Mobility::Movable;
        }
    }

    /// D90 的有界 StartPermit 所有权闭包。Occupied 是当前 observation；
    /// Escrowed 会在父 launch abort 后恢复；Reserved 是 transfer 已持有但尚未
    /// delivery 的 observation。三者都必须在退出提交前纳入。
    pub(crate) fn snapshot_owned_start_permits(
        &self,
        out: &mut [Option<ObjectRef>],
    ) -> Result<usize, KernelStatus> {
        let mut count = 0usize;
        for slot in &self.slots {
            let capability = match slot {
                Slot::Occupied { capability, .. }
                | Slot::Escrowed { capability, .. }
                | Slot::Reserved { capability, .. }
                | Slot::BootStaged { capability, .. }
                | Slot::KernelStaged { capability, .. } => capability,
                #[cfg(feature = "c4-memory-import")]
                Slot::SourceReserved { .. } => continue,
                Slot::Vacant { .. } | Slot::Retired => continue,
            };
            if capability.object.kind != HandleType::StartPermit {
                continue;
            }
            if out[..count].contains(&Some(capability.object)) {
                return Err(KernelStatus::StalePermit);
            }
            let Some(target) = out.get_mut(count) else {
                return Err(KernelStatus::ResourceExhausted);
            };
            *target = Some(capability.object);
            count += 1;
        }
        Ok(count)
    }

    /// D90 preflight：当前表里每个未发布 escrow/reservation 都必须属于本次
    /// 将被 terminal-abort 的 exact StartPermit。普通 Invocation prepare 或
    /// 未纳入闭包的 launch 一律拒绝，不能在退出中被局部清理。
    pub(crate) fn preflight_unpublished_staging_covered_by(
        &self,
        permits: &[Option<ObjectRef>],
    ) -> Result<(), KernelStatus> {
        for slot in &self.slots {
            let operation = match slot {
                Slot::Escrowed { operation, .. }
                | Slot::Reserved {
                    operation,
                    published: false,
                    ..
                }
                | Slot::BootStaged { operation, .. }
                | Slot::KernelStaged { operation, .. } => *operation,
                #[cfg(feature = "c4-memory-import")]
                Slot::SourceReserved { .. } => return Err(KernelStatus::StalePermit),
                _ => continue,
            };
            if operation.kind != HandleType::StartPermit || !permits.contains(&Some(operation)) {
                return Err(KernelStatus::StalePermit);
            }
        }
        Ok(())
    }

    pub(crate) fn start_permit_is_coordinator_pinned(
        &self,
        permit: ObjectRef,
    ) -> Result<bool, KernelStatus> {
        let mut found = None;
        for slot in &self.slots {
            let capability = match slot {
                Slot::Occupied { capability, .. }
                | Slot::Escrowed { capability, .. }
                | Slot::Reserved { capability, .. }
                | Slot::BootStaged { capability, .. }
                | Slot::KernelStaged { capability, .. }
                    if capability.object == permit =>
                {
                    *capability
                }
                _ => continue,
            };
            if found.replace(capability.is_coordinator_pinned()).is_some() {
                return Err(KernelStatus::StalePermit);
            }
        }
        found.ok_or(KernelStatus::StalePermit)
    }

    /// Predict the first publication entry without consuming its generation. The caller
    /// must keep this exact table under its original mutation gate through issue().
    pub(crate) fn preflight_issue(&self, kind: HandleType) -> Result<RawHandle, KernelStatus> {
        let (slot, generation) = self.slots.iter().enumerate().find_map(|(slot, state)| {
            if let Slot::Vacant { next_generation } = state { Some((slot, *next_generation)) } else { None }
        }).ok_or(KernelStatus::HandleTableFull)?;
        RawHandle::new(slot as u32, generation, kind).ok_or(KernelStatus::ResourceExhausted)
    }

    pub fn issue(
        &mut self,
        object: ObjectRef,
        grant: GrantCeiling,
    ) -> Result<RawHandle, KernelStatus> {
        let slot = self
            .slots
            .iter()
            .position(|slot| matches!(slot, Slot::Vacant { .. }))
            .ok_or(KernelStatus::HandleTableFull)?;
        self.install_at(
            slot,
            Capability {
                object,
                grant,
                retention: Retention::Owned,
                mobility: Mobility::Movable,
            },
        )
    }

    /// Reserve two local slots before creating the channel. The caller holds this table's
    /// mutation gate through `issue_byte_channel_pair`.
    pub(crate) fn preflight_issue_byte_channel_pair(
        &self,
    ) -> Result<(RawHandle, RawHandle), KernelStatus> {
        let mut vacant = self.slots.iter().enumerate().filter_map(|(slot, state)| {
            if let Slot::Vacant { next_generation } = state { Some((slot, *next_generation)) }
            else { None }
        });
        let (source_slot, source_generation) = vacant.next().ok_or(KernelStatus::HandleTableFull)?;
        let (sink_slot, sink_generation) = vacant.next().ok_or(KernelStatus::HandleTableFull)?;
        let source_handle = RawHandle::new(source_slot as u32, source_generation, HandleType::ByteSource)
            .ok_or(KernelStatus::ResourceExhausted)?;
        let sink_handle = RawHandle::new(sink_slot as u32, sink_generation, HandleType::ByteSink)
            .ok_or(KernelStatus::ResourceExhausted)?;
        Ok((source_handle, sink_handle))
    }

    /// Publish both owned ends of one already-created ByteChannel or neither.
    pub(crate) fn issue_byte_channel_pair(
        &mut self,
        source: ObjectRef,
        source_grant: GrantCeiling,
        sink: ObjectRef,
        sink_grant: GrantCeiling,
    ) -> Result<(RawHandle, RawHandle), KernelStatus> {
        if source.kind != HandleType::ByteSource || sink.kind != HandleType::ByteSink {
            return Err(KernelStatus::WrongHandleType);
        }
        if source.slot != sink.slot || source.generation != sink.generation {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let (source_handle, sink_handle) = self.preflight_issue_byte_channel_pair()?;
        let source_parts = source_handle.decode().expect("preflighted handle");
        let sink_parts = sink_handle.decode().expect("preflighted handle");
        let source_slot = source_parts.slot as usize;
        let sink_slot = sink_parts.slot as usize;
        let source_generation = source_parts.generation;
        let sink_generation = sink_parts.generation;
        self.slots[source_slot] = Slot::Occupied {
            generation: source_generation,
            capability: Capability { object: source, grant: source_grant,
                retention: Retention::Owned, mobility: Mobility::Movable },
        };
        self.slots[sink_slot] = Slot::Occupied {
            generation: sink_generation,
            capability: Capability { object: sink, grant: sink_grant,
                retention: Retention::Owned, mobility: Mobility::Movable },
        };
        Ok((source_handle, sink_handle))
    }

    /// 查表和 rights 检查，不检查 object arena/endpoint/revocation/deadline。
    /// 后者必须在 effect 发布前由相应 authority 继续完成。
    pub fn resolve(
        &self,
        handle: RawHandle,
        expected: HandleType,
        required: Rights,
    ) -> Result<&Capability, KernelStatus> {
        let (_, capability) = self.locate(handle)?;
        if capability.object.kind != expected {
            return Err(KernelStatus::WrongHandleType);
        }
        if !capability.grant.bounds.rights.contains(required) {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(capability)
    }

    /// Resolve the one user-visible capability of a given type/right in this table without
    /// accepting a caller-selected raw handle. Boot policy uses this only where semantic
    /// verification already proved exact cardinality (for example, one DMA-capable Device in a
    /// driver root); absence or a second matching capability is authority drift.
    pub(crate) fn unique_occupied_capability(
        &self,
        expected: HandleType,
        required: Rights,
    ) -> Result<Capability, KernelStatus> {
        let mut found = None;
        for slot in &self.slots {
            let Slot::Occupied { capability, .. } = slot else {
                continue;
            };
            if capability.object.kind != expected
                || !capability.grant.bounds.rights.contains(required)
            {
                continue;
            }
            if found.replace(*capability).is_some() {
                return Err(KernelStatus::OperationDenied);
            }
        }
        found.ok_or(KernelStatus::OperationDenied)
    }

    /// Resolve the exact current local slot selected by sealed machine policy. This does not
    /// accept a raw handle from the caller and admits only a user-visible Occupied capability;
    /// closing and later reusing the slot therefore cannot preserve the original ObjectRef.
    /// A live ordinary checked client may use only its original initial slot. Closing that
    /// handle permanently advances the generation, so a later IPC attachment cannot replace it.
    pub(crate) fn initial_capability_at_slot(&self, slot: u32, expected: HandleType,
        required: Rights) -> Result<Capability, KernelStatus> {
        let capability = self.occupied_capability_at_slot(slot, expected, required)?;
        match self.slots.get(slot as usize) {
            Some(Slot::Occupied { generation: 1, .. }) => Ok(capability),
            _ => Err(KernelStatus::OperationDenied),
        }
    }

    pub(crate) fn occupied_capability_at_slot(
        &self,
        slot: u32,
        expected: HandleType,
        required: Rights,
    ) -> Result<Capability, KernelStatus> {
        let slot = usize::try_from(slot).map_err(|_| KernelStatus::InvalidDescriptor)?;
        let capability = match self.slots.get(slot) {
            Some(Slot::Occupied { capability, .. }) => *capability,
            Some(
                Slot::Escrowed { .. }
                | Slot::Reserved { .. }
                | Slot::BootStaged { .. }
                | Slot::KernelStaged { .. }
                | Slot::Vacant { .. }
                | Slot::Retired,
            ) => return Err(KernelStatus::OperationDenied),
            #[cfg(feature = "c4-memory-import")]
            Some(Slot::SourceReserved { .. }) => return Err(KernelStatus::OperationDenied),
            None => return Err(KernelStatus::InvalidDescriptor),
        };
        if capability.object.kind != expected {
            return Err(KernelStatus::WrongHandleType);
        }
        if !capability.grant.bounds.rights.contains(required) {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(capability)
    }

    /// Recover the sole user-visible handle for an exact object generation. Typed lost-success
    /// paths use this only after the first commit fixed the local grant. Absence never authorizes
    /// reissue, and duplicate handles prove authority-state corruption.
    pub(crate) fn unique_occupied_handle_for_object(
        &self,
        object: ObjectRef,
    ) -> Result<Option<(RawHandle, Capability)>, KernelStatus> {
        let mut found = None;
        for (slot, state) in self.slots.iter().enumerate() {
            let Slot::Occupied {
                generation,
                capability,
            } = state
            else {
                continue;
            };
            if capability.object != object {
                continue;
            }
            let handle = RawHandle::new(slot as u32, *generation, object.kind)
                .expect("occupied HandleTable slots always encode canonical handles");
            if found.replace((handle, *capability)).is_some() {
                return Err(KernelStatus::StalePermit);
            }
        }
        Ok(found)
    }

    /// Recover only the canonical mechanical reclaim facet. Other Process observations
    /// may coexist; duplicate or malformed reclaim facets are authority-state corruption.
    pub(crate) fn unique_process_reclaim_coordinator_for_object(
        &self,
        object: ObjectRef,
    ) -> Result<Option<RawHandle>, KernelStatus> {
        let mut found = None;
        let grant = process_reclaim_coordinator_grant();
        for (slot, state) in self.slots.iter().enumerate() {
            let Slot::Occupied { generation, capability } = state else { continue; };
            if capability.object != object || !capability.is_process_reclaim_coordinator() {
                continue;
            }
            if capability.is_borrowed() || capability.grant != grant {
                return Err(KernelStatus::StalePermit);
            }
            let handle = RawHandle::new(slot as u32, *generation, HandleType::Process)
                .expect("occupied HandleTable slots always encode canonical handles");
            if found.replace(handle).is_some() { return Err(KernelStatus::StalePermit); }
        }
        Ok(found)
    }

    /// 本地关闭只摘除 exact slot/generation；不查询 provider/object 存活性。
    /// table mutation 与不可失败的 kernel-local release hook 位于同一 authority
    /// gate，调用成功后不会留下“handle 已消失但引用未释放”的中间状态。
    pub fn close<O: ObjectAccess>(
        &mut self,
        handle: RawHandle,
        objects: &mut O,
    ) -> Result<(), KernelStatus> {
        let (slot, capability) = self.locate(handle)?;
        let object = capability.object;
        // Prepared StartPermit、BootMemoryHandoff 与 root-pinned MemoryControl 的最后 observation 都必须先和
        // 各自 terminal state 同一线性化。通用 Close 不持这些 authority。
        if requires_typed_terminal(object.kind) || capability.is_process_reclaim_coordinator() {
            return Err(KernelStatus::OperationDenied);
        }
        // Result reservations 与 exact Invocation 观察权绑定。最后一个
        // InvocationHandle 即使经过通用 meta Close，也必须先放弃未领取
        // result；Close 不会 Cancel Pending invocation。
        if object.kind == HandleType::Invocation && self.object_handle_count(object) == 1 {
            self.release_published_reservations(object, objects);
        }
        let released = self
            .take_slot(slot)
            .expect("located slot must remain occupied");
        objects.release(released.object);
        Ok(())
    }

    /// PM's typed Close releases only this local observation. Like the original zero-right
    /// Process observers, it owns no arena reference and cannot change the target's lifetime.
    pub(crate) fn close_process_reclaim_coordinator(
        &mut self,
        handle: RawHandle,
    ) -> Result<(), KernelStatus> {
        let (slot, capability) = self.locate(handle)?;
        if !capability.is_process_reclaim_coordinator()
            || capability.is_borrowed()
            || capability.grant != process_reclaim_coordinator_grant()
        {
            return Err(KernelStatus::OperationDenied);
        }
        self.take_slot(slot)
            .expect("typed Process observation close fixed the local generation");
        Ok(())
    }

    /// lifecycle 已把 exact StartPermit 推进到 Consumed/Aborted 后的机械
    /// observation release。本入口不可供通用 meta dispatcher 调用。
    pub(crate) fn close_terminal_start_permit_observation<O: ObjectAccess>(
        &mut self,
        handle: RawHandle,
        objects: &mut O,
    ) -> Result<(), KernelStatus> {
        let (slot, capability) = self.locate(handle)?;
        if capability.object.kind != HandleType::StartPermit {
            return Err(KernelStatus::WrongHandleType);
        }
        let released = self
            .take_slot(slot)
            .expect("located terminal StartPermit observation must remain occupied");
        objects.release(released.object);
        Ok(())
    }

    /// The original lifecycle authority already preflighted the exact LA terminal action.
    pub(crate) fn take_launch_authority_observation(
        &mut self,
        handle: RawHandle,
    ) -> Result<ObjectRef, KernelStatus> {
        let (slot, capability) = self.locate(handle)?;
        if capability.object.kind != HandleType::LaunchAuthority {
            return Err(KernelStatus::WrongHandleType);
        }
        Ok(self
            .take_slot(slot)
            .expect("typed LA close fixed the local slot")
            .object)
    }

    /// 原地收窄。raw handle 不变，因为同一 slot 中的权限只会减少。
    /// 线性系统 authority 唯一所有权：Restrict 在 HandleTable 最终授权入口拒绝，
    /// 不依赖外层 dispatcher wrapper。
    pub fn restrict(
        &mut self,
        handle: RawHandle,
        requested: GrantBounds,
    ) -> Result<(), KernelStatus> {
        let (slot, capability) = self.locate(handle)?;
        if requires_typed_terminal(capability.object.kind) || capability.is_process_reclaim_coordinator() {
            return Err(KernelStatus::OperationDenied);
        }
        let narrowed = capability
            .grant
            .restrict(requested)
            .map_err(map_narrow_error)?;
        match &mut self.slots[slot] {
            Slot::Occupied { capability, .. } => capability.grant = narrowed,
            _ => unreachable!(),
        }
        Ok(())
    }

    /// same-process Duplicate；borrowed source 的副本保留相同 BorrowScope，不能
    /// 通过 duplicate 逃出 invocation 生命周期。线性系统 authority 唯一所有权：
    /// Duplicate 在 HandleTable 最终授权入口拒绝，不依赖外层 dispatcher wrapper。
    pub fn duplicate<O: ObjectAccess>(
        &mut self,
        handle: RawHandle,
        requested: GrantBounds,
        objects: &mut O,
    ) -> Result<RawHandle, KernelStatus> {
        let (_, source) = self.locate(handle)?;
        if requires_typed_terminal(source.object.kind) || source.object.kind == HandleType::ServiceReference
            || source.is_process_reclaim_coordinator() {
            return Err(KernelStatus::OperationDenied);
        }
        objects.preflight_handle_duplicate(source.object)?;
        let duplicate = Capability {
            object: source.object,
            grant: source.grant.restrict(requested).map_err(map_narrow_error)?,
            retention: source.retention,
            mobility: source.mobility,
        };
        let slot = self
            .slots
            .iter()
            .position(|slot| matches!(slot, Slot::Vacant { .. }))
            .ok_or(KernelStatus::HandleTableFull)?;
        // retain 是最后一个可失败步骤；slot 已预留，publish 不再失败。
        objects.retain(duplicate.object)?;
        Ok(self
            .install_at(slot, duplicate)
            .expect("preflighted duplicate slot must commit"))
    }

    /// invocation 终止时清除该 scope 的全部 borrowed entries。
    pub fn release_borrows<O: ObjectAccess>(
        &mut self,
        scope: BorrowScopeId,
        objects: &mut O,
    ) -> usize {
        let mut released = 0;
        for slot in 0..N {
            let matches_scope = matches!(
                self.slots[slot],
                Slot::Occupied {
                    capability: Capability {
                        retention: Retention::Borrowed(found),
                        ..
                    },
                    ..
                } if found == scope
            );
            if matches_scope {
                let capability = self
                    .take_slot(slot)
                    .expect("matched borrow slot must remain occupied");
                objects.release(capability.object);
                released += 1;
            }
        }
        released
    }

    /// Process finalization 使用；关闭不依赖 provider，因此死亡对象也能清理。
    pub fn close_all<O: ObjectAccess>(&mut self, objects: &mut O) -> Result<usize, KernelStatus> {
        // D90 必须先中止未发布 Prepare；已发布但尚未领取的
        // request/result reservation 已不可回滚，可以在本地无条件释放。
        if self.has_unpublished_staging() {
            return Err(KernelStatus::StalePermit);
        }
        let mut closed = 0;
        for slot in 0..N {
            let (generation, capability) = match self.slots[slot] {
                Slot::Reserved {
                    generation,
                    capability,
                    published: true,
                    ..
                } => (generation, capability),
                _ => continue,
            };
            self.slots[slot] = Slot::Vacant {
                next_generation: generation,
            };
            objects.release(capability.object);
            closed += 1;
        }
        for slot in 0..N {
            if matches!(self.slots[slot], Slot::Occupied { .. }) {
                let capability = self
                    .take_slot(slot)
                    .expect("occupied slot must remain occupied");
                objects.release(capability.object);
                closed += 1;
            }
        }
        Ok(closed)
    }

    fn release_published_reservations<O: ObjectAccess>(
        &mut self,
        operation: ObjectRef,
        objects: &mut O,
    ) -> usize {
        let mut released = 0;
        for slot in 0..N {
            let (generation, capability) = match self.slots[slot] {
                Slot::Reserved {
                    generation,
                    capability,
                    operation: found,
                    published: true,
                    ..
                } if found == operation => (generation, capability),
                _ => continue,
            };
            self.slots[slot] = Slot::Vacant {
                next_generation: generation,
            };
            objects.release(capability.object);
            released += 1;
        }
        released
    }

    fn locate(&self, handle: RawHandle) -> Result<(usize, &Capability), KernelStatus> {
        let parts = handle.decode().ok_or(KernelStatus::InvalidHandle)?;
        let slot = parts.slot as usize;
        if slot >= N {
            return Err(KernelStatus::InvalidHandle);
        }
        match &self.slots[slot] {
            Slot::Occupied {
                generation,
                capability,
            } => {
                if parts.generation != *generation {
                    return Err(KernelStatus::StaleHandle);
                }
                if parts.kind != capability.object.kind {
                    return Err(KernelStatus::WrongHandleType);
                }
                Ok((slot, capability))
            }
            Slot::Escrowed {
                generation,
                capability,
                ..
            } => {
                if parts.generation != *generation {
                    return Err(KernelStatus::StaleHandle);
                }
                if parts.kind != capability.object.kind {
                    return Err(KernelStatus::WrongHandleType);
                }
                Err(KernelStatus::OperationDenied)
            }
            // A spent raw generation stays stale while a later cross-table reservation
            // reuses its slot. This reveals no capability from the new unpublished raw.
            Slot::Reserved { generation, .. } if parts.generation < *generation => {
                Err(KernelStatus::StaleHandle)
            }
            // Reserved raw values 从未发布，不能通过猜测观察 Prepared target。
            Slot::Reserved { .. }
            | Slot::BootStaged { .. }
            | Slot::KernelStaged { .. }
            | Slot::Vacant { next_generation: 1 } => Err(KernelStatus::InvalidHandle),
            Slot::Vacant { .. } | Slot::Retired => Err(KernelStatus::StaleHandle),
            #[cfg(feature = "c4-memory-import")]
            Slot::SourceReserved { .. } => Err(KernelStatus::InvalidHandle),
        }
    }

    fn install_at(
        &mut self,
        slot: usize,
        capability: Capability,
    ) -> Result<RawHandle, KernelStatus> {
        let generation = match self.slots[slot] {
            Slot::Vacant { next_generation } => next_generation,
            Slot::Occupied { .. }
            | Slot::Escrowed { .. }
            | Slot::Reserved { .. }
            | Slot::BootStaged { .. }
            | Slot::KernelStaged { .. }
            | Slot::Retired => return Err(KernelStatus::HandleTableFull),
            #[cfg(feature = "c4-memory-import")]
            Slot::SourceReserved { .. } => return Err(KernelStatus::HandleTableFull),
        };
        let raw = RawHandle::new(slot as u32, generation, capability.object.kind)
            .ok_or(KernelStatus::ResourceExhausted)?;
        self.slots[slot] = Slot::Occupied {
            generation,
            capability,
        };
        Ok(raw)
    }

    fn take_slot(&mut self, slot: usize) -> Option<Capability> {
        let (generation, capability) = match self.slots[slot] {
            Slot::Occupied {
                generation,
                capability,
            } => (generation, capability),
            Slot::Vacant { .. }
            | Slot::Escrowed { .. }
            | Slot::Reserved { .. }
            | Slot::BootStaged { .. }
            | Slot::KernelStaged { .. }
            | Slot::Retired => return None,
            #[cfg(feature = "c4-memory-import")]
            Slot::SourceReserved { .. } => return None,
        };
        self.slots[slot] = vacated_after(generation);
        Some(capability)
    }

    /// 消费一个 Occupied 槽（generation 推进），不调用 object hook。
    /// StartPrepare 的 AddressSpace Move 使用：所有权转入 arena 的
    /// DraftBound 状态，不 release；abort 也不返还给 assembler。
    pub(crate) fn consume_without_release(
        &mut self,
        handle: RawHandle,
    ) -> Result<(), KernelStatus> {
        let parts = handle.decode().ok_or(KernelStatus::InvalidHandle)?;
        let slot = parts.slot as usize;
        if slot >= N {
            return Err(KernelStatus::InvalidHandle);
        }
        match &self.slots[slot] {
            Slot::Occupied { generation, .. } if *generation == parts.generation => {}
            Slot::Occupied { .. } | Slot::Escrowed { .. } => return Err(KernelStatus::StaleHandle),
            Slot::Reserved { .. }
            | Slot::BootStaged { .. }
            | Slot::KernelStaged { .. }
            | Slot::Vacant { next_generation: 1 } => return Err(KernelStatus::InvalidHandle),
            Slot::Vacant { .. } | Slot::Retired => return Err(KernelStatus::StaleHandle),
            #[cfg(feature = "c4-memory-import")]
            Slot::SourceReserved { .. } => return Err(KernelStatus::InvalidHandle),
        }
        self.slots[slot] = vacated_after(parts.generation);
        Ok(())
    }
}

pub(crate) fn hash_object_ref(hasher: &mut blake3::Hasher, object: ObjectRef) {
    hasher.update(&(object.kind as u16).to_le_bytes());
    hasher.update(&object.slot.to_le_bytes());
    hasher.update(&object.generation.to_le_bytes());
}

fn hash_grant_ceiling(hasher: &mut blake3::Hasher, grant: GrantCeiling) {
    hasher.update(&grant.bounds.rights.bits().to_le_bytes());
    hasher.update(&grant.bounds.deadline.ticks.to_le_bytes());
    hasher.update(&grant.bounds.deadline.clock_epoch.to_le_bytes());
    hasher.update(&grant.bounds.operation_budget_ceiling.to_le_bytes());
    hasher.update(&[grant.bounds.delegation_depth]);
    hasher.update(&grant.revocation.authority.to_le_bytes());
    hasher.update(&grant.revocation.epoch.to_le_bytes());
}

fn hash_capability(hasher: &mut blake3::Hasher, capability: Capability) {
    hash_object_ref(hasher, capability.object);
    hash_grant_ceiling(hasher, capability.grant);
    match capability.retention {
        Retention::Owned => {
            hasher.update(&[0]);
        }
        Retention::Borrowed(scope) => {
            hasher.update(&[1]);
            hasher.update(&scope.0.to_le_bytes());
        }
    }
    hasher.update(&[match capability.mobility {
        Mobility::Movable => 0,
        Mobility::CoordinatorPinned => 1,
    }]);
}

const fn vacated_after(generation: u32) -> Slot {
    if generation as u64 >= RawHandle::GENERATION_MASK {
        Slot::Retired
    } else {
        Slot::Vacant {
            next_generation: generation + 1,
        }
    }
}

impl<const N: usize> Default for HandleTable<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// 一次跨 Process attachment 的全部预期约束。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransferRequest {
    pub source: RawHandle,
    pub mode: TransferMode,
    pub requested: GrantBounds,
}

impl TransferRequest {
    const EMPTY: Self = Self {
        source: RawHandle::INVALID,
        mode: TransferMode::Move,
        requested: GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0),
    };

    /// 只把已经复制进 kernel-owned memory 的 wire record 转成机械 transfer
    /// 请求。source object/interface revision 的一致性仍由调用 schema 在 batch
    /// publish 前校验；budget 数值不能跨 interface domain 比较。
    pub fn from_wire(attachment: HandleAttachment) -> Result<Self, KernelStatus> {
        if !attachment.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(Self {
            source: attachment.handle,
            mode: match TransferMode::from_raw(attachment.transfer_mode) {
                Some(mode) => mode,
                None => return Err(KernelStatus::InvalidDescriptor),
            },
            requested: GrantBounds::new(
                Rights::from_bits(attachment.rights),
                Deadline::new(attachment.deadline_ticks, attachment.deadline_epoch),
                attachment.operation_budget_ceiling,
                attachment.delegation_depth,
            ),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParsedInvocationDescriptor {
    delegation_parent: Option<RawHandle>,
    own_guard: Option<RawHandle>,
    words: [u64; MAX_DESCRIPTOR_WORDS as usize],
    word_count: usize,
    attachments: [TransferRequest; MAX_HANDLE_ATTACHMENTS as usize],
    attachment_count: usize,
}

impl ParsedInvocationDescriptor {
    pub fn delegation_parent(&self) -> Option<RawHandle> {
        self.delegation_parent
    }

    pub fn own_guard(&self) -> Option<RawHandle> {
        self.own_guard
    }

    pub fn words(&self) -> &[u64] {
        &self.words[..self.word_count]
    }

    pub fn attachments(&self) -> &[TransferRequest] {
        &self.attachments[..self.attachment_count]
    }
}

/// 从当前 Process 的 immutable BufferHandle 一次复制并解析 canonical invocation
/// descriptor。header/offset/count/records 全部通过以前不返回任何 attachment request，
/// 后续 staging 因此不再访问用户 buffer。
pub fn read_invocation_descriptor<O: ObjectAccess, const N: usize>(
    table: &HandleTable<N>,
    objects: &O,
    descriptor: RawHandle,
    expected_attachment_count: u8,
    now: Deadline,
) -> Result<ParsedInvocationDescriptor, KernelStatus> {
    read_invocation_descriptor_inner(
        table,
        objects,
        descriptor,
        Some(expected_attachment_count),
        now,
    )
}

/// StartStageHandles 的变长 descriptor 读取：接受 `0..=MAX_HANDLE_ATTACHMENTS`
/// 的 attachment_count（wire §4.3：`attachment_count = 1..=8`，由路由层校验
/// 非零与 word_count 匹配）。解码语义与 [`read_invocation_descriptor`] 一致。
pub fn read_invocation_descriptor_variable<O: ObjectAccess, const N: usize>(
    table: &HandleTable<N>,
    objects: &O,
    descriptor: RawHandle,
    now: Deadline,
) -> Result<ParsedInvocationDescriptor, KernelStatus> {
    read_invocation_descriptor_inner(table, objects, descriptor, None, now)
}

/// 共用的 canonical descriptor 解码。`expected=None` 时不要求 attachment_count
/// 与期望值相等，只校验固定字段（含 `<= MAX_HANDLE_ATTACHMENTS`）。
fn read_invocation_descriptor_inner<O: ObjectAccess, const N: usize>(
    table: &HandleTable<N>,
    objects: &O,
    descriptor: RawHandle,
    expected_attachment_count: Option<u8>,
    now: Deadline,
) -> Result<ParsedInvocationDescriptor, KernelStatus> {
    if let Some(expected) = expected_attachment_count {
        if expected > MAX_HANDLE_ATTACHMENTS {
            return Err(KernelStatus::InvalidDescriptor);
        }
    }
    let capability = *table.resolve(descriptor, HandleType::Buffer, BUFFER_READ)?;
    let current_revocation = objects.current_revocation(capability.object)?;
    capability
        .grant
        .permits(BUFFER_READ, now, 0, current_revocation)
        .map_err(map_grant_use_error)?;
    let byte_count = objects.buffer_len(capability.object)?;
    if byte_count < InvocationDescriptorHeader::BYTE_LEN
        || byte_count > MAX_INVOCATION_DESCRIPTOR_BYTES as usize
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let mut bytes = [0u8; MAX_INVOCATION_DESCRIPTOR_BYTES as usize];
    objects.read_buffer_exact(capability.object, &mut bytes[..byte_count])?;
    let mut header_bytes = [0u8; InvocationDescriptorHeader::BYTE_LEN];
    header_bytes.copy_from_slice(&bytes[..InvocationDescriptorHeader::BYTE_LEN]);
    let header = InvocationDescriptorHeader::from_le_bytes(header_bytes);
    if !header.has_valid_fixed_fields() || header.total_bytes as usize != byte_count {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if let Some(expected) = expected_attachment_count {
        if header.attachment_count != expected as u16 {
            return Err(KernelStatus::InvalidDescriptor);
        }
    }

    let word_bytes = (header.word_count as usize)
        .checked_mul(core::mem::size_of::<u64>())
        .ok_or(KernelStatus::InvalidDescriptor)?;
    let expected_words_offset = if header.word_count == 0 {
        0
    } else {
        InvocationDescriptorHeader::BYTE_LEN
    };
    let after_words = InvocationDescriptorHeader::BYTE_LEN
        .checked_add(word_bytes)
        .ok_or(KernelStatus::InvalidDescriptor)?;
    let attachment_bytes = (header.attachment_count as usize)
        .checked_mul(HandleAttachment::BYTE_LEN)
        .ok_or(KernelStatus::InvalidDescriptor)?;
    let expected_attachments_offset = if header.attachment_count == 0 {
        0
    } else {
        after_words
    };
    let expected_total = after_words
        .checked_add(attachment_bytes)
        .ok_or(KernelStatus::InvalidDescriptor)?;
    if header.words_offset as usize != expected_words_offset
        || header.attachments_offset as usize != expected_attachments_offset
        || header.total_bytes as usize != expected_total
    {
        return Err(KernelStatus::InvalidDescriptor);
    }

    let mut parsed = ParsedInvocationDescriptor {
        delegation_parent: header.delegation_parent(),
        own_guard: header.own_guard(),
        words: [0; MAX_DESCRIPTOR_WORDS as usize],
        word_count: header.word_count as usize,
        attachments: [TransferRequest::EMPTY; MAX_HANDLE_ATTACHMENTS as usize],
        attachment_count: header.attachment_count as usize,
    };
    for (index, word) in parsed.words[..parsed.word_count].iter_mut().enumerate() {
        let offset = expected_words_offset + index * core::mem::size_of::<u64>();
        let mut encoded = [0u8; core::mem::size_of::<u64>()];
        encoded.copy_from_slice(&bytes[offset..offset + core::mem::size_of::<u64>()]);
        *word = u64::from_le_bytes(encoded);
    }
    for index in 0..parsed.attachment_count {
        let offset = expected_attachments_offset + index * HandleAttachment::BYTE_LEN;
        let mut encoded = [0u8; HandleAttachment::BYTE_LEN];
        encoded.copy_from_slice(&bytes[offset..offset + HandleAttachment::BYTE_LEN]);
        let request = TransferRequest::from_wire(HandleAttachment::from_le_bytes(encoded))?;
        let source_slot = request
            .source
            .decode()
            .ok_or(KernelStatus::InvalidHandle)?
            .slot;
        if parsed.attachments[..index].iter().any(|previous| {
            previous
                .source
                .decode()
                .is_some_and(|parts| parts.slot == source_slot)
        }) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        parsed.attachments[index] = request;
    }
    Ok(parsed)
}

/// 把 exact 32-byte meta-operation record 转成同一套 GrantBounds。
///
/// BufferHandle 的长度、读权限和“恰好 32 bytes”由 uaccess/dispatcher 在调用本
/// 函数前验证；这里仅拒绝 reserved bits 并完成无副作用解释。
pub fn decode_grant_restriction(
    restriction: GrantRestriction,
) -> Result<GrantBounds, KernelStatus> {
    if !restriction.is_well_formed() {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(GrantBounds::new(
        Rights::from_bits(restriction.rights),
        Deadline::new(restriction.deadline_ticks, restriction.deadline_epoch),
        restriction.operation_budget_ceiling,
        restriction.delegation_depth,
    ))
}

/// 为 StartCommit 原子准备 InitialHandleTable。
///
/// 初始长期 handle 只接受 `Move` 与受限 `Delegate`：invocation-local `Borrow` 的
/// 生命周期在 StartCommit 返回时结束，不能被伪装成进程初始能力。Move source 进入
/// 不可用 escrow；Delegate source 保持可用，但在任何 table mutation 前增加一个
/// exact object reference。两类 target 都先进入不可见 reservation。
///
/// `operation` 是 kernel 内部 exact generational StartPermit object。全部
/// source、Grant 收窄、重复 slot、目标容量和 Delegate retain 先验证；任一步失败
/// 时两张 table 逐字不变，已 retain 前缀被精确 release 回滚。
pub fn prepare_initial_handles<O: ObjectAccess, const S: usize, const T: usize>(
    source: &mut HandleTable<S>,
    target: &mut HandleTable<T>,
    requests: &[TransferRequest],
    operation: ObjectRef,
    objects: &mut O,
) -> Result<usize, KernelStatus> {
    validate_initial_operation(operation)?;
    prepare_handle_reservations(
        source, target, requests, operation, None, None, false, None, objects,
    )
}

fn transfer_grant(capability: Capability, request: TransferRequest) -> Result<GrantCeiling, KernelStatus> {
    match request.mode {
        #[cfg(feature = "c4-memory-import")]
        TransferMode::Move if matches!(capability.object.kind, HandleType::Source | HandleType::AddressSpace) => {
            // Source's grant is opaque. Zero marks an exact Move of the original ceiling,
            // not a requested deadline/rights reduction or an additional reference.
            if request.requested != GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0) {
                return Err(KernelStatus::InvalidDescriptor);
            }
            Ok(capability.grant)
        }
        TransferMode::Borrow | TransferMode::Move => capability.grant
            .restrict(request.requested).map_err(map_narrow_error),
        TransferMode::Delegate => capability.grant
            .delegate(request.requested).map_err(map_narrow_error),
        TransferMode::DelegateExact => capability.grant
            .delegate_exact().map_err(map_narrow_error),
    }
}

/// StartStageHandles 的 InitialHandle staging：`words[i]` 指定 attachments[i] 的
/// 目标 local slot。目标必须在本批与既有 staging 中唯一且小于 target 容量；
/// 可多次累积 staging（`allow_accumulate`），单次失败恢复该批全部 mutation，
/// 既有成功 staging 不变。
pub fn prepare_initial_handles_at<O: ObjectAccess, const S: usize, const T: usize>(
    source: &mut HandleTable<S>,
    target: &mut HandleTable<T>,
    requests: &[TransferRequest],
    operation: ObjectRef,
    target_slots: &[u32],
    objects: &mut O,
) -> Result<usize, KernelStatus> {
    validate_initial_operation(operation)?;
    prepare_handle_reservations(
        source,
        target,
        requests,
        operation,
        None,
        Some(target_slots),
        true,
        None,
        objects,
    )
}

/// InitialHandle 与 invocation request 共用的不可见 reservation 机制。
/// `borrow_scope=None` 表示长期 InitialHandle，因而拒绝 Borrow；Invocation 传入
/// exact scope。`explicit_targets=Some` 时按 StartStageHandles 的 slot 语义
/// 使用指定目标并允许跨调用累积 staging；`None` 时自动选择首个空闲槽且同一
/// operation 重复 staging 返回 AlreadyCompleted。调用前由各自 wrapper 完成
/// operation kind 与时效校验。
#[allow(clippy::too_many_arguments)]
fn prepare_handle_reservations<O: ObjectAccess, const S: usize, const T: usize>(
    source: &mut HandleTable<S>,
    target: &mut HandleTable<T>,
    requests: &[TransferRequest],
    operation: ObjectRef,
    borrow_scope: Option<BorrowScopeId>,
    explicit_targets: Option<&[u32]>,
    allow_accumulate: bool,
    ordinary_start_permit: Option<&crate::lifecycle::PreparedOrdinaryStartPermitMove>,
    objects: &mut O,
) -> Result<usize, KernelStatus> {
    if requests.len() > MAX_HANDLE_ATTACHMENTS as usize {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if !allow_accumulate
        && (source.slots.iter().any(
            |slot| matches!(slot, Slot::Escrowed { operation: found, .. } if *found == operation),
        ) || target.slots.iter().any(
            |slot| matches!(slot, Slot::Reserved { operation: found, .. } if *found == operation),
        ))
    {
        return Err(KernelStatus::AlreadyCompleted);
    }

    let mut prepared: [Option<Capability>; MAX_HANDLE_ATTACHMENTS as usize] =
        [None; MAX_HANDLE_ATTACHMENTS as usize];
    let mut source_slots = [usize::MAX; MAX_HANDLE_ATTACHMENTS as usize];
    let mut target_slots = [usize::MAX; MAX_HANDLE_ATTACHMENTS as usize];

    for (index, request) in requests.iter().enumerate() {
        if operation.kind == HandleType::StartPermit
            && matches!(
                request.mode,
                TransferMode::Borrow | TransferMode::DelegateExact
            )
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let parts = request.source.decode().ok_or(KernelStatus::InvalidHandle)?;
        if source_slots[..index].contains(&(parts.slot as usize)) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let (source_slot, capability) = source.locate(request.source)?;
        if capability.object.kind == HandleType::LaunchAuthority
            && request.mode != TransferMode::Move
        {
            return Err(KernelStatus::OperationDenied);
        }
        if capability.is_borrowed() {
            return Err(KernelStatus::OperationDenied);
        }
        // AuditStream is a sole generation-local observation. It can only be consumed by its
        // typed Drain/Wait path; no table transfer may create a second consumer or owner.
        if capability.object.kind == HandleType::AuditStream || capability.is_process_reclaim_coordinator() {
            return Err(KernelStatus::OperationDenied);
        }
        // BootMemoryHandoff/MemoryControl 没有普通 table-to-table transfer 语义。它们只能由
        // generation-local typed producer 直接 BootStage 到 exact SYSTEM MM table。
        if matches!(
            capability.object.kind,
            HandleType::BootMemoryHandoff | HandleType::MemoryControl
        ) {
            return Err(KernelStatus::OperationDenied);
        }
        if operation.kind == HandleType::StartPermit && capability.object == operation {
            // 正在控制本次 StartCommit 的 exact StartPermit 不能被 escrow 到
            // 尚不可见的目标 InitialHandleTable，否则唯一提交/取消权会被锁进
            // 只有提交后才能访问的进程。其它 StartPermit 仍可 Move（D114：PM
            // 的 initial table 携带其余 root 的 exact permits）。
            return Err(KernelStatus::OperationDenied);
        }
        // StartPermit 只能作为 exact-generation Move attachment 转交唯一
        // 所有权；Delegate/Borrow 会在任何 transfer 路径上泄漏或复制观察权。
        if capability.object.kind == HandleType::StartPermit && request.mode != TransferMode::Move {
            return Err(KernelStatus::OperationDenied);
        }
        // production IPC 的 terminal cleanup 尚未与 lifecycle abort 组成同一
        // composite release gate。在该 gate 接通前，StartPermit 只能经
        // lifecycle-owned InitialHandle transaction 线性 Move，不得发布到
        // Invocation request/result reservation 后由通用 object release 静默丢弃。
        let typed_ordinary_start_permit = ordinary_start_permit.is_some_and(|proof| {
            proof.namespace_move().is_some()
                && operation.kind == HandleType::Invocation
                && requests.len() == 2 + proof.namespace_move().unwrap().plan().moved_extra_count()
                && index == 0
                && request.mode == TransferMode::Move
                && request.source == proof.source_handle()
                && capability.object == proof.permit()
        });
        if capability.object.kind == HandleType::StartPermit
            && operation.kind != HandleType::StartPermit
            && !typed_ordinary_start_permit
        {
            return Err(KernelStatus::OperationDenied);
        }
        if capability.object.kind == HandleType::AddressSpace && request.mode != TransferMode::Move {
            return Err(KernelStatus::OperationDenied);
        }
        // DeviceHandle 绑定 exact driver Process。它可以在同一 table 内
        // Close/Restrict/Duplicate，但不能借普通 Invocation attachment
        // Borrow/Move/Delegate/DelegateExact 到另一进程。DEV-1 post-start activation 由受信
        // resource gateway 直接安装进 exact live driver table，不经过这条路径。
        if capability.object.kind == HandleType::Device && operation.kind == HandleType::Invocation
        {
            return Err(KernelStatus::OperationDenied);
        }
        if capability.object.kind == HandleType::StartPermit && capability.is_coordinator_pinned() {
            return Err(KernelStatus::OperationDenied);
        }
        let grant = if typed_ordinary_start_permit {
            if request.requested
                != GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0)
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            // The exact opaque proof permits preservation of this one grant. It does not alter
            // the generic StartPermit or transfer-grant policy.
            capability.grant
        } else {
            transfer_grant(*capability, *request)?
        };
        let retention = match request.mode {
            TransferMode::Borrow => {
                Retention::Borrowed(borrow_scope.ok_or(KernelStatus::InvalidDescriptor)?)
            }
            TransferMode::Move | TransferMode::Delegate | TransferMode::DelegateExact => {
                Retention::Owned
            }
        };
        prepared[index] = Some(Capability {
            object: capability.object,
            grant,
            retention,
            mobility: capability.mobility,
        });
        source_slots[index] = source_slot;
    }

    let mut found = 0;
    if let Some(explicit) = explicit_targets {
        if explicit.len() != requests.len() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        for (index, slot) in explicit.iter().enumerate() {
            let slot = *slot as usize;
            // 目标必须在实现上限内、本批唯一，且不与本次/已有 staging 重叠
            // （Reserved/非 Vacant 一律拒绝）。
            if slot >= T {
                return Err(KernelStatus::InvalidDescriptor);
            }
            if target_slots[..index].contains(&slot) {
                return Err(KernelStatus::InvalidDescriptor);
            }
            if !matches!(target.slots[slot], Slot::Vacant { .. }) {
                return Err(KernelStatus::InvalidDescriptor);
            }
            target_slots[found] = slot;
            found += 1;
        }
    } else {
        for (slot, state) in target.slots.iter().enumerate() {
            if matches!(state, Slot::Vacant { .. }) && found < requests.len() {
                target_slots[found] = slot;
                found += 1;
            }
        }
        if found != requests.len() {
            return Err(KernelStatus::HandleTableFull);
        }
    }

    // Borrow/Delegate 在不可见 reservation 期间拥有独立 reference；Move 只把
    // source reference 暂存在 escrow，直到 operation publish 再转归 reservation。
    let mut retained = [false; MAX_HANDLE_ATTACHMENTS as usize];
    for (index, request) in requests.iter().enumerate() {
        if request.mode == TransferMode::Move {
            continue;
        }
        let object = prepared[index]
            .expect("prepared handle reservation must exist")
            .object;
        if let Err(error) = objects.retain(object) {
            for rollback in 0..index {
                if retained[rollback] {
                    objects.release(
                        prepared[rollback]
                            .expect("retained handle reservation must exist")
                            .object,
                    );
                }
            }
            return Err(error);
        }
        retained[index] = true;
    }

    // 以上是全部可失败步骤；以下只在同一双 table/object gate 内改状态。
    for index in 0..requests.len() {
        let source_slot = source_slots[index];
        let (source_generation, source_capability) = match source.slots[source_slot] {
            Slot::Occupied {
                generation,
                capability,
            } => (generation, capability),
            _ => unreachable!("validated source must remain occupied"),
        };
        let target_slot = target_slots[index];
        let target_generation = match target.slots[target_slot] {
            Slot::Vacant { next_generation } => next_generation,
            _ => unreachable!("preflighted target slot must remain vacant"),
        };

        if requests[index].mode == TransferMode::Move {
            source.slots[source_slot] = Slot::Escrowed {
                generation: source_generation,
                capability: source_capability,
                operation,
            };
        }
        target.slots[target_slot] = Slot::Reserved {
            generation: target_generation,
            capability: prepared[index].expect("prepared handle reservation must exist"),
            operation,
            mode: requests[index].mode,
            source_slot: source_slot as u32,
            source_generation,
            published: false,
        };
    }
    Ok(requests.len())
}

/// Stage the target's lifecycle-owned observation without fabricating a caller source.
/// The lifecycle owner supplies the exact Prepared target and current revocation stamp.
pub(crate) fn stage_process_self_initial_handle<const T: usize>(
    target: &mut HandleTable<T>,
    operation: ObjectRef,
    target_slot: u32,
    process: ObjectRef,
    grant: GrantCeiling,
) -> Result<(), KernelStatus> {
    validate_initial_operation(operation)?;
    if process.kind != HandleType::Process || process.generation == 0 {
        return Err(KernelStatus::WrongHandleType);
    }
    stage_kernel_initial_handle(target, operation, target_slot, process, grant)
}

pub(crate) fn preflight_kernel_initial_slot<const T: usize>(target: &HandleTable<T>,
    target_slot: u32, kind: HandleType) -> Result<u32, KernelStatus> {
    let Some(Slot::Vacant { next_generation }) = target.slots.get(target_slot as usize) else {
        return Err(KernelStatus::InvalidDescriptor);
    };
    RawHandle::new(target_slot, *next_generation, kind).ok_or(KernelStatus::ResourceExhausted)?;
    Ok(*next_generation)
}

pub(crate) fn stage_kernel_initial_handle<const T: usize>(target: &mut HandleTable<T>,
    operation: ObjectRef, target_slot: u32, object: ObjectRef, grant: GrantCeiling,
) -> Result<(), KernelStatus> {
    validate_initial_operation(operation)?;
    if !matches!(object.kind, HandleType::Process | HandleType::Clock) {
        return Err(KernelStatus::WrongHandleType);
    }
    let generation = preflight_kernel_initial_slot(target, target_slot, object.kind)?;
    let slot = target_slot as usize;
    target.slots[slot] = Slot::KernelStaged {
        generation,
        capability: Capability {
            object,
            grant,
            retention: Retention::Owned,
            mobility: Mobility::Movable,
        },
        operation,
    };
    Ok(())
}

/// StartCommit 前失败/取消使用：撤销全部 target reservation；Move source 恢复为
/// 原 `Occupied(slot,generation,capability)`，Delegate reservation 持有的引用精确
/// release。没有 Close/重签发，Move raw handle 与 generation 逐字恢复。
pub fn abort_initial_handles<O: ObjectAccess, const S: usize, const T: usize>(
    source: &mut HandleTable<S>,
    target: &mut HandleTable<T>,
    operation: ObjectRef,
    objects: &mut O,
) -> Result<usize, KernelStatus> {
    let count = preflight_abort_initial_handles(source, target, operation)?;
    Ok(commit_abort_initial_handles(
        source, target, operation, count, objects,
    ))
}

/// InitialHandle abort 的纯只读半段。D90 用它先验证同一 coordinator
/// HandleTable 上的全部 child launch，再与 wait freeze 一次提交。
pub(crate) fn preflight_abort_initial_handles<const S: usize, const T: usize>(
    source: &HandleTable<S>,
    target: &HandleTable<T>,
    operation: ObjectRef,
) -> Result<usize, KernelStatus> {
    validate_initial_operation(operation)?;
    let mut source_slots = [usize::MAX; T];
    let mut target_slots = [usize::MAX; T];
    let mut modes = [None; T];
    collect_initial_handle_staging(
        source,
        target,
        operation,
        &mut source_slots,
        &mut target_slots,
        &mut modes,
    )
}

/// [`preflight_abort_initial_handles`] 后的不可失败半段。Move exact slot /
/// generation 恢复与 Delegate release 同属一个 lifecycle gate。
pub(crate) fn commit_abort_initial_handles<O: ObjectAccess, const S: usize, const T: usize>(
    source: &mut HandleTable<S>,
    target: &mut HandleTable<T>,
    operation: ObjectRef,
    expected_count: usize,
    objects: &mut O,
) -> usize {
    let mut source_slots = [usize::MAX; T];
    let mut target_slots = [usize::MAX; T];
    let mut modes = [None; T];
    let count = collect_initial_handle_staging(
        source,
        target,
        operation,
        &mut source_slots,
        &mut target_slots,
        &mut modes,
    )
    .expect("abort preflight fixed the exact InitialHandle staging");
    assert_eq!(
        count, expected_count,
        "abort staging count cannot change inside the lifecycle gate"
    );

    for index in 0..count {
        if modes[index] != Some(TransferMode::Move) {
            continue;
        }
        let source_slot = source_slots[index];
        let (generation, capability) = match source.slots[source_slot] {
            Slot::Escrowed {
                generation,
                capability,
                ..
            } => (generation, capability),
            _ => unreachable!("validated source escrow must remain escrowed"),
        };
        source.slots[source_slot] = Slot::Occupied {
            generation,
            capability,
        };
    }
    for index in 0..count {
        let target_slot = target_slots[index];
        let (generation, capability) = match target.slots[target_slot] {
            Slot::Reserved {
                generation,
                capability,
                ..
            }
            | Slot::KernelStaged {
                generation,
                capability,
                ..
            } => (generation, capability),
            _ => unreachable!("validated target reservation must remain reserved"),
        };
        target.slots[target_slot] = Slot::Vacant {
            next_generation: generation,
        };
        if matches!(
            modes[index],
            Some(TransferMode::Delegate | TransferMode::DelegateExact)
        ) || (modes[index].is_none() && capability.object.kind == HandleType::Clock) {
            objects.release(capability.object);
        }
    }
    count
}

fn validate_initial_operation(operation: ObjectRef) -> Result<(), KernelStatus> {
    // InitialHandle staging 的 operation key 只接受 exact StartPermit；
    // PublicationPermit 与其它对象一律 WrongHandleType，不能错型调用。
    if operation.kind != HandleType::StartPermit {
        return Err(KernelStatus::WrongHandleType);
    }
    Ok(())
}

/// 一个 typed boot producer 已经取得、但尚未安装进目标 Process table 的 owned
/// capability reservation。该值没有 RawHandle/source slot；只有 boot lifecycle composite
/// 能把它提交为 [`Slot::BootStaged`]，或在提交前把 owned reference 交回 producer。
#[must_use = "a prepared boot initial handle must be staged or returned to its producer"]
pub(crate) struct PreparedBootInitialHandle {
    target_slot: u32,
    capability: Capability,
}

impl PreparedBootInitialHandle {
    /// 调用方必须已经通过对应 object authority 把 signed intent 解析为 exact object/grant。
    /// 本构造器只做 capability-table 机制边界的良构性检查，不审批 boot policy。
    pub(crate) fn from_typed_producer(
        target_slot: u32,
        object: ObjectRef,
        grant: GrantCeiling,
    ) -> Result<Self, KernelStatus> {
        if object.generation == 0
            || u64::from(object.slot) > RawHandle::SLOT_MASK
            || u64::from(object.generation) > RawHandle::GENERATION_MASK
            || u64::from(target_slot) > RawHandle::SLOT_MASK
        {
            return Err(KernelStatus::InvalidHandle);
        }
        Ok(Self {
            target_slot,
            capability: Capability {
                object,
                grant,
                retention: Retention::Owned,
                mobility: Mobility::Movable,
            },
        })
    }

    pub(crate) const fn object(&self) -> ObjectRef {
        self.capability.object
    }

    /// Whole-generation producer preflight 失败时把尚未 staging 的 owned reference 原样交回
    /// 其 typed authority。该路径不接触目标 table，也不能恢复已经进入 BootStaged 的项。
    pub(crate) fn return_to_producer<O: ObjectAccess>(self, objects: &mut O) {
        objects.release(self.capability.object);
    }
}

/// 对一个 root 的完整 typed producer 结果做无副作用 table preflight。目标 slots 必须
/// 严格递增且仍为 Vacant；目标表中不能混入普通 InitialHandle/Invocation staging。
pub(crate) fn preflight_boot_initial_handles<const T: usize>(
    target: &HandleTable<T>,
    operation: ObjectRef,
    prepared: &[Option<PreparedBootInitialHandle>],
) -> Result<(), KernelStatus> {
    validate_initial_operation(operation)?;
    if !target.is_quiescent() {
        return Err(KernelStatus::StalePermit);
    }
    let mut previous = None;
    for item in prepared {
        let item = item.as_ref().ok_or(KernelStatus::InvalidDescriptor)?;
        let slot =
            usize::try_from(item.target_slot).map_err(|_| KernelStatus::InvalidDescriptor)?;
        if slot >= T || previous.is_some_and(|found| item.target_slot <= found) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if !matches!(target.slots[slot], Slot::Vacant { .. }) {
            return Err(KernelStatus::StalePermit);
        }
        previous = Some(item.target_slot);
    }
    Ok(())
}

/// [`preflight_boot_initial_handles`] 后的不可失败提交。prepared owned references 被逐项
/// 移入 target table；从此只有 boot StartCommit publish 或 typed boot abort 可以消费。
pub(crate) fn commit_boot_initial_handles<const T: usize>(
    target: &mut HandleTable<T>,
    operation: ObjectRef,
    prepared: &mut [Option<PreparedBootInitialHandle>],
) -> usize {
    for item in prepared.iter_mut() {
        let item = item
            .take()
            .expect("boot initial-handle preflight fixed the complete prepared set");
        let slot = item.target_slot as usize;
        let generation = match target.slots[slot] {
            Slot::Vacant { next_generation } => next_generation,
            _ => unreachable!("boot initial-handle preflight fixed every target slot"),
        };
        target.slots[slot] = Slot::BootStaged {
            generation,
            capability: item.capability,
            operation,
        };
    }
    prepared.len()
}

/// Boot prepublication rollback 的只读半段。整张 unpublished table 必须只包含 exact
/// operation 的 BootStaged prefix；普通 staging/occupied handle 不能被该路径吞掉。
pub(crate) fn preflight_abort_boot_initial_handles<const T: usize>(
    target: &HandleTable<T>,
    operation: ObjectRef,
    expected_count: usize,
) -> Result<(), KernelStatus> {
    validate_initial_operation(operation)?;
    let mut count = 0usize;
    for slot in &target.slots {
        match slot {
            Slot::BootStaged {
                operation: found, ..
            } if *found == operation => count += 1,
            Slot::Vacant { .. } | Slot::Retired => {}
            _ => return Err(KernelStatus::StalePermit),
        }
    }
    if count == expected_count {
        Ok(())
    } else {
        Err(KernelStatus::StalePermit)
    }
}

/// [`preflight_abort_boot_initial_handles`] 后的不可失败半段。slot generation 因从未公开
/// 而保持不变；producer-owned references 按 target slot 逆序移出，交给上层 typed
/// composite 解释。这里不能直接调用一个 generic object router：ProcessSelf 与尚未发布的
/// RootStartPermit 需要 lifecycle authority 在同一 gate 中执行不同的归还语义。
pub(crate) fn take_aborted_boot_initial_handles<const T: usize>(
    target: &mut HandleTable<T>,
    operation: ObjectRef,
    expected_count: usize,
    released_objects: &mut [Option<ObjectRef>; T],
) -> usize {
    let mut released = 0usize;
    for slot in target.slots.iter_mut().rev() {
        let (generation, capability) = match *slot {
            Slot::BootStaged {
                generation,
                capability,
                operation: found,
            } if found == operation => (generation, capability),
            _ => continue,
        };
        *slot = Slot::Vacant {
            next_generation: generation,
        };
        released_objects[released] = Some(capability.object);
        released += 1;
    }
    assert_eq!(
        released, expected_count,
        "boot initial-handle abort preflight fixed the exact staging set"
    );
    released
}

/// Boot StartCommit 的只读 grant recheck。该路径不需要、也不接受一个伪 source table。
#[cfg(test)]
pub(crate) fn preflight_boot_staged_grants<O: ObjectAccess, const T: usize>(
    target: &HandleTable<T>,
    operation: ObjectRef,
    objects: &O,
    now: Deadline,
) -> Result<usize, KernelStatus> {
    validate_initial_operation(operation)?;
    let mut count = 0usize;
    for slot in &target.slots {
        let capability = match slot {
            Slot::BootStaged {
                capability,
                operation: found,
                ..
            } if *found == operation => *capability,
            Slot::BootStaged { .. } => return Err(KernelStatus::StalePermit),
            _ => continue,
        };
        let current_revocation = objects.current_revocation(capability.object)?;
        capability
            .grant
            .permits(Rights::NONE, now, 0, current_revocation)
            .map_err(map_grant_use_error)?;
        count += 1;
    }
    Ok(count)
}

/// Boot StartCommit 的不可失败 table publish。全部 handle 在 Process Live 线性化点前仍不可见。
pub(crate) fn publish_boot_initial_handles<const T: usize>(
    target: &mut HandleTable<T>,
    operation: ObjectRef,
    output: &mut [RawHandle],
) -> usize {
    let expected = target
        .slots
        .iter()
        .filter(
            |slot| matches!(slot, Slot::BootStaged { operation: found, .. } if *found == operation),
        )
        .count();
    assert!(output.len() >= expected);
    let mut published = 0usize;
    for (target_slot, slot) in target.slots.iter_mut().enumerate() {
        let (generation, capability) = match *slot {
            Slot::BootStaged {
                generation,
                capability,
                operation: found,
            } if found == operation => (generation, capability),
            _ => continue,
        };
        output[published] = RawHandle::new(target_slot as u32, generation, capability.object.kind)
            .expect("boot-staged target raw handle must be representable");
        *slot = Slot::Occupied {
            generation,
            capability,
        };
        published += 1;
    }
    assert_eq!(published, expected);
    published
}

/// PM boot StartCommit 的不可失败准备步骤：仍不可见的 non-PM StartPermit
/// observations 在发布成 RawHandle 前先固定为 exact coordinator-owned。调用方已经逐项
/// 核对 lifecycle 的 `BootReserved { owner = PM }`，这里仅改变同一 target table 中
/// capability 的 mobility，不铸造或复制 observation。
pub(crate) fn pin_boot_staged_start_permits<const T: usize>(
    target: &mut HandleTable<T>,
    operation: ObjectRef,
) -> usize {
    let mut pinned = 0usize;
    for slot in &mut target.slots {
        let capability = match slot {
            Slot::BootStaged {
                capability,
                operation: found,
                ..
            } if *found == operation && capability.object.kind == HandleType::StartPermit => {
                capability
            }
            _ => continue,
        };
        assert!(
            !capability.is_coordinator_pinned(),
            "boot StartCommit preflight must reject an already-pinned staged permit"
        );
        capability.mobility = Mobility::CoordinatorPinned;
        pinned += 1;
    }
    pinned
}

/// StartCommit digest 收集用的只读 staging 视图（不发布任何 mutation）。
/// `target_generation` 是目标槽在该次 staging 预留时的 generation——digest
/// 因此携带 exact 目标槽身份（当前 v11.1 继承 native-abi-v9.1.md §4.3 canonical 字节格式）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StagedGrantView {
    pub target_slot: u32,
    pub target_generation: u32,
    pub mode: Option<TransferMode>,
    pub capability: Capability,
}

/// 按目标 slot 升序遍历 operation 的全部 initial staging。`visit` 失败即
/// 中止并返回该错误，不产生 mutation。StartCommit preflight 用它计算
/// InitialGrantDigest。
pub fn for_each_staged_grant<const T: usize>(
    target: &HandleTable<T>,
    operation: ObjectRef,
    mut visit: impl FnMut(StagedGrantView) -> Result<(), KernelStatus>,
) -> Result<usize, KernelStatus> {
    validate_initial_operation(operation)?;
    let mut count = 0;
    for (target_slot, state) in target.slots.iter().enumerate() {
        let (generation, capability, found, mode) = match state {
            Slot::Reserved {
                generation,
                capability,
                operation: found,
                mode,
                published,
                ..
            } => {
                if *published {
                    return Err(KernelStatus::StalePermit);
                }
                (*generation, *capability, *found, Some(*mode))
            }
            Slot::BootStaged {
                generation,
                capability,
                operation: found,
            } => (*generation, *capability, *found, Some(TransferMode::Move)),
            Slot::KernelStaged {
                generation,
                capability,
                operation: found,
            } => (*generation, *capability, *found, None),
            _ => continue,
        };
        if found != operation {
            continue;
        }
        visit(StagedGrantView {
            target_slot: target_slot as u32,
            target_generation: generation,
            mode,
            capability,
        })?;
        count += 1;
    }
    Ok(count)
}

/// StartCommit 的 staging 全量 preflight：收集 operation 的全部 initial
/// staging 并重查当前对象权威（revocation/deadline/budget）。只读，不产生
/// 任何 mutation；StartCommit 必须在任何发布 mutation 前完成本检查。
/// 失败时既有 staging 逐字不变。
pub fn preflight_initial_handles<O: ObjectAccess, const S: usize, const T: usize>(
    source: &HandleTable<S>,
    target: &HandleTable<T>,
    operation: ObjectRef,
    objects: &O,
    now: Deadline,
) -> Result<usize, KernelStatus> {
    preflight_initial_handles_for_process(source, target, operation, objects, now, None)
}

/// Only lifecycle may supply the exact Prepared process/epoch for target-self validation.
pub(crate) fn preflight_initial_handles_for_process<
    O: ObjectAccess,
    const S: usize,
    const T: usize,
>(
    source: &HandleTable<S>,
    target: &HandleTable<T>,
    operation: ObjectRef,
    objects: &O,
    now: Deadline,
    process_self: Option<(ObjectRef, RevocationStamp)>,
) -> Result<usize, KernelStatus> {
    validate_initial_operation(operation)?;
    let mut source_slots = [usize::MAX; T];
    let mut target_slots = [usize::MAX; T];
    let mut modes = [None; T];
    let count = collect_initial_handle_staging(
        source,
        target,
        operation,
        &mut source_slots,
        &mut target_slots,
        &mut modes,
    )?;
    for target_slot in &target_slots[..count] {
        let (capability, current_revocation) = match target.slots[*target_slot] {
            Slot::Reserved { capability, .. } => {
                (capability, objects.current_revocation(capability.object)?)
            }
            Slot::KernelStaged { capability, .. } if capability.object.kind == HandleType::Clock => {
                (capability, objects.current_revocation(capability.object)?)
            }
            Slot::KernelStaged { capability, .. } => {
                let (process, revocation) = process_self.ok_or(KernelStatus::OperationDenied)?;
                if capability.object != process
                    || capability.grant.bounds.rights.bits()
                        & !(shared::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER
                            | shared::kernel_abi::PROCESS_RIGHT_CREATE_BYTE_CHANNEL
                            | shared::kernel_abi::PROCESS_RIGHT_OBSERVE_NORMAL_WORKSPACE)
                        != 0
                    || capability.grant.bounds.operation_budget_ceiling == 0
                    || capability.grant.bounds.delegation_depth != 0
                {
                    return Err(KernelStatus::OperationDenied);
                }
                (capability, revocation)
            }
            _ => unreachable!("validated target reservation must remain staged"),
        };
        capability
            .grant
            .permits(Rights::NONE, now, 0, current_revocation)
            .map_err(map_grant_use_error)?;
    }
    Ok(count)
}

/// StartCommit 线性化点的 infallible 发布：把全部 reserved target handles 一次
/// 转 Occupied，并永久消费 Move source escrow；Delegate source 不变，prepare
/// 时取得的引用从 reservation 转为 target entry 所有。返回的新 raw handles
/// 此前从未对目标 Process 可见。
///
/// 不返回 `Result`：所有可失败校验（收集、revocation/deadline 重查）由
/// [`preflight_initial_handles`] 在任意 mutation 前完成；本函数只做
/// preflight 保证的机械提交，内部 `expect` 不可达。
pub fn publish_initial_handles<const S: usize, const T: usize>(
    source: &mut HandleTable<S>,
    target: &mut HandleTable<T>,
    operation: ObjectRef,
    output: &mut [RawHandle],
) -> usize {
    let mut source_slots = [usize::MAX; T];
    let mut target_slots = [usize::MAX; T];
    let mut modes = [None; T];
    let count = collect_initial_handle_staging(
        source,
        target,
        operation,
        &mut source_slots,
        &mut target_slots,
        &mut modes,
    )
    .expect("preflight must have validated initial handle staging");
    assert!(
        output.len() >= count,
        "publish buffer must be sized by preflight"
    );

    for index in 0..count {
        let target_slot = target_slots[index];
        let (generation, capability) = match target.slots[target_slot] {
            Slot::Reserved {
                generation,
                capability,
                ..
            }
            | Slot::KernelStaged {
                generation,
                capability,
                ..
            } => (generation, capability),
            _ => unreachable!("validated target reservation must remain reserved"),
        };
        output[index] = RawHandle::new(target_slot as u32, generation, capability.object.kind)
            .expect("reserved target raw handle must be representable");
        target.slots[target_slot] = Slot::Occupied {
            generation,
            capability,
        };
    }
    for index in 0..count {
        if modes[index] != Some(TransferMode::Move) {
            continue;
        }
        let source_slot = source_slots[index];
        let generation = match source.slots[source_slot] {
            Slot::Escrowed { generation, .. } => generation,
            _ => unreachable!("validated source escrow must remain escrowed"),
        };
        source.slots[source_slot] = vacated_after(generation);
    }
    count
}

fn collect_initial_handle_staging<const S: usize, const T: usize>(
    source: &HandleTable<S>,
    target: &HandleTable<T>,
    operation: ObjectRef,
    source_slots: &mut [usize; T],
    target_slots: &mut [usize; T],
    modes: &mut [Option<TransferMode>; T],
) -> Result<usize, KernelStatus> {
    let mut count = 0;
    for (target_slot, state) in target.slots.iter().enumerate() {
        if let Slot::KernelStaged {
            operation: found, ..
        } = state
        {
            if *found != operation {
                return Err(KernelStatus::StalePermit);
            }
            target_slots[count] = target_slot;
            count += 1;
            continue;
        }
        let Slot::Reserved {
            capability,
            operation: found,
            mode,
            source_slot,
            source_generation,
            published,
            ..
        } = state
        else {
            continue;
        };
        if *found != operation {
            continue;
        }
        if *published {
            return Err(KernelStatus::StalePermit);
        }
        if count == T || *source_slot as usize >= S {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if source_slots[..count].contains(&(*source_slot as usize)) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if *mode == TransferMode::Borrow || capability.is_borrowed() {
            return Err(KernelStatus::StalePermit);
        }
        if *mode == TransferMode::Move {
            match source.slots[*source_slot as usize] {
                Slot::Escrowed {
                    generation,
                    capability: source_capability,
                    operation: source_operation,
                } if generation == *source_generation
                    && source_operation == operation
                    && source_capability.object == capability.object => {}
                _ => return Err(KernelStatus::StalePermit),
            }
        }
        source_slots[count] = *source_slot as usize;
        target_slots[count] = target_slot;
        modes[count] = Some(*mode);
        count += 1;
    }

    let source_count = source
        .slots
        .iter()
        .filter(
            |slot| matches!(slot, Slot::Escrowed { operation: found, .. } if *found == operation),
        )
        .count();
    let move_count = modes[..count]
        .iter()
        .filter(|mode| **mode == Some(TransferMode::Move))
        .count();
    if count == 0 || source_count != move_count {
        return Err(KernelStatus::StalePermit);
    }
    Ok(count)
}

/// 为 exact Invocation 准备 request attachments。当前 grant 的 revocation/deadline
/// 在任何 escrow/retain/table mutation 前核对；descriptor/schema 必须已经由上层完成
/// 一次复制和类型校验。
pub fn prepare_request_attachments<O: ObjectAccess, const S: usize, const T: usize>(
    source: &mut HandleTable<S>,
    target: &mut HandleTable<T>,
    requests: &[TransferRequest],
    invocation: ObjectRef,
    objects: &mut O,
    now: Deadline,
) -> Result<usize, KernelStatus> {
    validate_invocation_operation(invocation)?;
    if requests.len() > MAX_HANDLE_ATTACHMENTS as usize {
        return Err(KernelStatus::InvalidDescriptor);
    }
    for request in requests {
        let (_, capability) = source.locate(request.source)?;
        if capability.is_process_reclaim_coordinator() { return Err(KernelStatus::OperationDenied); }
        let current_revocation = objects.current_revocation(capability.object)?;
        capability
            .grant
            .permits(Rights::NONE, now, 0, current_revocation)
            .map_err(map_grant_use_error)?;
    }
    prepare_handle_reservations(
        source,
        target,
        requests,
        invocation,
        Some(borrow_scope_for(invocation)?),
        None,
        false,
        None,
        objects,
    )
}

/// Reserve a Buffer reference created by a trusted peer producer directly in the receiver's
/// table. The producer transfers its existing initial reference to this unpublished Borrow slot;
/// no sender HandleTable or synthetic RawHandle is involved. On success, terminal cleanup owns
/// the reference and will release it exactly once.
pub(crate) fn reserve_peer_request_borrow<O: ObjectAccess, const T: usize>(
    target: &mut HandleTable<T>,
    invocation: ObjectRef,
    object: ObjectRef,
    grant: GrantCeiling,
    objects: &O,
    now: Deadline,
) -> Result<RawHandle, KernelStatus> {
    validate_invocation_operation(invocation)?;
    if object.kind != HandleType::Buffer || grant.bounds.operation_budget_ceiling == 0 {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let current_revocation = objects.current_revocation(object)?;
    grant.permits(Rights::NONE, now, 0, current_revocation)
        .map_err(map_grant_use_error)?;
    let scope = borrow_scope_for(invocation)?;
    if target.slots.iter().any(|slot| matches!(slot,
        Slot::Reserved { operation, .. } if *operation == invocation)
        || matches!(slot, Slot::Occupied { capability: Capability {
            retention: Retention::Borrowed(found), .. }, .. } if *found == scope)) {
        return Err(KernelStatus::AlreadyCompleted);
    }
    let (slot, generation) = target.slots.iter().enumerate().find_map(|(index, state)| {
        if let Slot::Vacant { next_generation } = state { Some((index, *next_generation)) } else { None }
    }).ok_or(KernelStatus::HandleTableFull)?;
    let raw = RawHandle::new(slot as u32, generation, HandleType::Buffer)
        .ok_or(KernelStatus::ResourceExhausted)?;
    target.slots[slot] = Slot::Reserved {
        generation,
        capability: Capability {
            object,
            grant,
            retention: Retention::Borrowed(scope),
            mobility: Mobility::Movable,
        },
        operation: invocation,
        mode: TransferMode::Borrow,
        source_slot: u32::MAX,
        source_generation: 0,
        published: false,
    };
    Ok(raw)
}

/// Publish the exact peer reservation once its Invocation is committed to the receiver FIFO.
pub(crate) fn publish_peer_request_borrow<const T: usize>(
    target: &mut HandleTable<T>,
    invocation: ObjectRef,
) -> Result<RawHandle, KernelStatus> {
    validate_invocation_operation(invocation)?;
    let mut found = None;
    for (index, state) in target.slots.iter().enumerate() {
        if let Slot::Reserved { generation, capability, operation, mode, source_slot,
            source_generation, published, .. } = state {
            if *operation != invocation { continue; }
            if found.is_some() || *mode != TransferMode::Borrow || *published
                || *source_slot != u32::MAX || *source_generation != 0
                || capability.retention != Retention::Borrowed(borrow_scope_for(invocation)?)
                || capability.object.kind != HandleType::Buffer {
                return Err(KernelStatus::StalePermit);
            }
            found = Some((index, *generation));
        }
    }
    let (index, generation) = found.ok_or(KernelStatus::StalePermit)?;
    let raw = RawHandle::new(index as u32, generation, HandleType::Buffer)
        .ok_or(KernelStatus::ResourceExhausted)?;
    if let Slot::Reserved { published, .. } = &mut target.slots[index] { *published = true; }
    Ok(raw)
}

/// Abort a peer Borrow before FIFO publication. The reservation owns the producer's initial
/// Buffer reference, so removing it consumes that reference through the infallible release hook.
#[cfg(test)]
pub(crate) fn abort_peer_request_borrow<O: ObjectAccess, const T: usize>(
    target: &mut HandleTable<T>,
    invocation: ObjectRef,
    objects: &mut O,
) -> Result<ObjectRef, KernelStatus> {
    validate_invocation_operation(invocation)?;
    let scope = borrow_scope_for(invocation)?;
    let mut found = None;
    for (index, state) in target.slots.iter().enumerate() {
        let Slot::Reserved { generation, capability, operation, mode, source_slot,
            source_generation, published, .. } = state else { continue; };
        if *operation != invocation { continue; }
        if found.is_some() || *mode != TransferMode::Borrow || *published
            || *source_slot != u32::MAX || *source_generation != 0
            || capability.retention != Retention::Borrowed(scope)
            || capability.object.kind != HandleType::Buffer {
            return Err(KernelStatus::StalePermit);
        }
        found = Some((index, *generation, capability.object));
    }
    let (index, generation, object) = found.ok_or(KernelStatus::StalePermit)?;
    target.slots[index] = Slot::Vacant { next_generation: generation };
    objects.release(object);
    Ok(object)
}

/// Lifecycle-authorized ordinary Start request pair: exact StartPermit and initial Namespace
/// Move. The permit keeps its canonical zero grant; Namespace uses the ordinary Move escrow and
/// target reservation path after the proof binds its exact source object and finite grant.
pub(crate) fn prepare_ordinary_start_permit_request_attachments<
    O: ObjectAccess,
    const S: usize,
    const T: usize,
>(
    source: &mut HandleTable<S>,
    target: &mut HandleTable<T>,
    requests: &[TransferRequest],
    invocation: ObjectRef,
    destination: ObjectRef,
    proof: &crate::lifecycle::PreparedOrdinaryStartPermitMove,
    objects: &mut O,
    now: Deadline,
) -> Result<usize, KernelStatus> {
    validate_invocation_operation(invocation)?;
    let namespace_move = proof
        .namespace_move()
        .ok_or(KernelStatus::StalePermit)?;
    if requests.len() != 2 + namespace_move.plan().moved_extra_count()
        || requests[0].mode != TransferMode::Move
        || requests[0].requested
            != GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0)
        || requests[1].mode != TransferMode::Move
        || destination != proof.destination()
        || source.snapshot_id() != proof.source_table_snapshot()
        || requests[0].source != proof.source_handle()
        || requests[1].source != namespace_move.source_handle()
        || requests[1].requested != namespace_move.grant().bounds
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let (_, permit_capability) = source.locate(requests[0].source)?;
    if permit_capability.object != proof.permit()
        || permit_capability.object.kind != HandleType::StartPermit
        || permit_capability.is_coordinator_pinned()
        || !is_canonical_start_permit_observation_grant(permit_capability.grant)
    {
        return Err(KernelStatus::StalePermit);
    }
    let (_, namespace_capability) = source.locate(requests[1].source)?;
    let namespace_object = namespace_move.object();
    let namespace_grant = namespace_move.grant();
    let plan_deadline = namespace_move.plan().deadline();
    let namespace_deadline = Deadline::new(plan_deadline.ticks, plan_deadline.clock_epoch);
    if namespace_object.kind != HandleType::Namespace {
        return Err(KernelStatus::StalePermit);
    }
    let current_revocation = objects.current_revocation(namespace_object)?;
    if namespace_capability.object != namespace_object
        || namespace_capability.object.kind != HandleType::Namespace
        || namespace_capability.retention != Retention::Owned
        || namespace_capability.mobility != Mobility::Movable
        || namespace_capability.grant != namespace_grant
        || namespace_grant.bounds.rights != Rights::from_bits(namespace_move.plan().namespace_rights())
        || namespace_grant.bounds.deadline != namespace_deadline
        || namespace_grant.bounds.operation_budget_ceiling
            != namespace_move.plan().namespace_operation_budget_ceiling()
        || namespace_grant.bounds.delegation_depth != 0
        || namespace_grant
            .permits(
                Rights::from_bits(namespace_move.plan().namespace_rights()),
                now,
                1,
                current_revocation,
            )
            .is_err()
    {
        return Err(KernelStatus::StalePermit);
    }
    for (index, initial) in proof.initial_moves().enumerate() {
        let request = requests[index + 2];
        let (_, cap) = source.locate(request.source)?;
        if request.mode != TransferMode::Move || request.source != initial.source_handle
            || request.requested != initial.grant.bounds || cap.object != initial.object
            || cap.is_borrowed() || cap.grant.restrict(request.requested).map_err(map_narrow_error)? != initial.grant
        { return Err(KernelStatus::StalePermit); }
        cap.grant.permits(request.requested.rights, now, 1, objects.current_revocation(cap.object)?)
            .map_err(map_grant_use_error)?;
    }
    prepare_handle_reservations(
        source,
        target,
        requests,
        invocation,
        Some(borrow_scope_for(invocation)?),
        None,
        false,
        Some(proof),
        objects,
    )
}

/// Same-Process request attachment staging. A Process has one HandleTable, so this path must
/// never manufacture two mutable references to it merely to reuse the cross-Process helper.
/// Source slots are occupied at preflight and target slots are vacant, hence every selected pair
/// is disjoint; the single-table commit below preserves the same escrow/reservation transaction.
pub(crate) fn prepare_request_attachments_same<O: ObjectAccess, const N: usize>(
    table: &mut HandleTable<N>,
    requests: &[TransferRequest],
    invocation: ObjectRef,
    objects: &mut O,
    now: Deadline,
) -> Result<usize, KernelStatus> {
    validate_invocation_operation(invocation)?;
    if requests.len() > MAX_HANDLE_ATTACHMENTS as usize {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if table.slots.iter().any(|slot| {
        matches!(slot, Slot::Escrowed { operation, .. } if *operation == invocation)
            || matches!(slot, Slot::Reserved { operation, .. } if *operation == invocation)
    }) {
        return Err(KernelStatus::AlreadyCompleted);
    }

    let mut prepared: [Option<Capability>; MAX_HANDLE_ATTACHMENTS as usize] =
        [None; MAX_HANDLE_ATTACHMENTS as usize];
    let mut source_slots = [usize::MAX; MAX_HANDLE_ATTACHMENTS as usize];
    let mut target_slots = [usize::MAX; MAX_HANDLE_ATTACHMENTS as usize];
    let scope = borrow_scope_for(invocation)?;

    for (index, request) in requests.iter().enumerate() {
        let parts = request.source.decode().ok_or(KernelStatus::InvalidHandle)?;
        if source_slots[..index].contains(&(parts.slot as usize)) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let (source_slot, capability) = table.locate(request.source)?;
        if capability.object.kind == HandleType::LaunchAuthority
            && request.mode != TransferMode::Move
        {
            return Err(KernelStatus::OperationDenied);
        }
        if capability.is_borrowed()
            || capability.is_process_reclaim_coordinator()
            || matches!(
                capability.object.kind,
                HandleType::BootMemoryHandoff
                    | HandleType::MemoryControl
                    | HandleType::Device
                    | HandleType::StartPermit
                    | HandleType::AuditStream
            )
        {
            return Err(KernelStatus::OperationDenied);
        }
        let current_revocation = objects.current_revocation(capability.object)?;
        capability
            .grant
            .permits(Rights::NONE, now, 0, current_revocation)
            .map_err(map_grant_use_error)?;
        let grant = transfer_grant(*capability, *request)?;
        prepared[index] = Some(Capability {
            object: capability.object,
            grant,
            retention: match request.mode {
                TransferMode::Borrow => Retention::Borrowed(scope),
                TransferMode::Move | TransferMode::Delegate | TransferMode::DelegateExact => {
                    Retention::Owned
                }
            },
            mobility: capability.mobility,
        });
        source_slots[index] = source_slot;
    }

    let mut found = 0;
    for (slot, state) in table.slots.iter().enumerate() {
        if matches!(state, Slot::Vacant { .. }) && found < requests.len() {
            target_slots[found] = slot;
            found += 1;
        }
    }
    if found != requests.len() {
        return Err(KernelStatus::HandleTableFull);
    }

    let mut retained = [false; MAX_HANDLE_ATTACHMENTS as usize];
    for (index, request) in requests.iter().enumerate() {
        if request.mode == TransferMode::Move {
            continue;
        }
        let object = prepared[index]
            .expect("prepared same-table reservation must exist")
            .object;
        if let Err(error) = objects.retain(object) {
            for rollback in 0..index {
                if retained[rollback] {
                    objects.release(
                        prepared[rollback]
                            .expect("retained same-table reservation must exist")
                            .object,
                    );
                }
            }
            return Err(error);
        }
        retained[index] = true;
    }

    for index in 0..requests.len() {
        let source_slot = source_slots[index];
        let target_slot = target_slots[index];
        debug_assert_ne!(source_slot, target_slot);
        let (source_generation, source_capability) = match table.slots[source_slot] {
            Slot::Occupied {
                generation,
                capability,
            } => (generation, capability),
            _ => unreachable!("validated same-table source must remain occupied"),
        };
        let target_generation = match table.slots[target_slot] {
            Slot::Vacant { next_generation } => next_generation,
            _ => unreachable!("validated same-table target must remain vacant"),
        };
        if requests[index].mode == TransferMode::Move {
            table.slots[source_slot] = Slot::Escrowed {
                generation: source_generation,
                capability: source_capability,
                operation: invocation,
            };
        }
        table.slots[target_slot] = Slot::Reserved {
            generation: target_generation,
            capability: prepared[index].expect("prepared same-table reservation must exist"),
            operation: invocation,
            mode: requests[index].mode,
            source_slot: source_slot as u32,
            source_generation,
            published: false,
        };
    }
    Ok(requests.len())
}

/// Invoke 的线性化点调用。所有 target reservations 仍不可见；本函数只把它们标记为
/// 已随 Invocation/FIFO 发布，并永久消费 Move source generation。随后 terminal cleanup
/// 只能 release Move ownership，不能复活 sender slot。
pub fn publish_request_attachments<const S: usize, const T: usize>(
    source: &mut HandleTable<S>,
    target: &mut HandleTable<T>,
    invocation: ObjectRef,
) -> Result<usize, KernelStatus> {
    let count = preflight_publish_request_attachments(source, target, invocation)?;
    Ok(commit_publish_request_attachments(
        source, target, invocation, count,
    ))
}

/// Invoke outer transaction 的 attachment visibility 只读半段。它固定 exact
/// reservation/source escrow 集；成功后调用方必须保持两张 table 在同一 authority
/// gate 内，随后只能 commit 或走原 prepare abort。
pub(crate) fn preflight_publish_request_attachments<const S: usize, const T: usize>(
    source: &HandleTable<S>,
    target: &HandleTable<T>,
    invocation: ObjectRef,
) -> Result<usize, KernelStatus> {
    preflight_publish_invocation_attachments(source, target, invocation, true)
}

/// Revalidates the exact lifecycle-authorized StartPermit + Namespace pair immediately before
/// Invoke publication. The proof's source snapshot predates staging, so this verifies both exact
/// escrow/reservation lineages instead of comparing against the current full-table snapshot.
pub(crate) fn revalidate_ordinary_start_permit_request_attachments<const S: usize, const T: usize>(
    source: &HandleTable<S>, target: &HandleTable<T>, invocation: ObjectRef, destination: ObjectRef,
    proof: &crate::lifecycle::PreparedOrdinaryStartPermitMove,
) -> Result<(), KernelStatus> {
    let namespace = proof.namespace_move().ok_or(KernelStatus::StalePermit)?;
    if destination != proof.destination()
        || preflight_publish_request_attachments(source, target, invocation)? != 2 + namespace.plan().moved_extra_count()
    { return Err(KernelStatus::StalePermit); }
    let mut expected = [(RawHandle::INVALID, proof.permit(), None); MAX_HANDLE_ATTACHMENTS as usize];
    expected[0] = (proof.source_handle(), proof.permit(), None);
    expected[1] = (namespace.source_handle(), namespace.object(), Some(namespace.grant()));
    for (index, initial) in proof.initial_moves().enumerate() {
        expected[2 + index] = (initial.source_handle, initial.object, Some(initial.grant));
    }
    for (raw, object, grant) in expected[..2 + namespace.plan().moved_extra_count()].iter().copied() {
        let parts = raw.decode().ok_or(KernelStatus::InvalidHandle)?;
        let cap = match source.slots.get(parts.slot as usize) {
            Some(Slot::Escrowed { generation, capability, operation })
                if *generation == parts.generation && *operation == invocation
                    && capability.object == object => *capability,
            _ => return Err(KernelStatus::StalePermit),
        };
        let grant = grant.unwrap_or(cap.grant);
        if object == proof.permit() && !is_canonical_start_permit_observation_grant(grant) {
            return Err(KernelStatus::StalePermit);
        }
        let matching = target.slots.iter().filter(|state| matches!(state,
            Slot::Reserved { generation, capability, operation, mode: TransferMode::Move,
                source_slot, source_generation, published: false }
            if *generation != 0 && *operation == invocation && *source_slot == parts.slot
                && *source_generation == parts.generation && capability.object == object
                && capability.grant == grant && capability.retention == Retention::Owned
                && capability.mobility == cap.mobility)).count();
        if matching != 1 { return Err(KernelStatus::StalePermit); }
    }
    Ok(())
}

pub(crate) fn preflight_publish_request_attachments_same<const N: usize>(
    table: &HandleTable<N>,
    invocation: ObjectRef,
) -> Result<usize, KernelStatus> {
    validate_invocation_operation(invocation)?;
    let mut source_slots = [usize::MAX; MAX_HANDLE_ATTACHMENTS as usize];
    let mut target_slots = [usize::MAX; MAX_HANDLE_ATTACHMENTS as usize];
    let mut modes = [TransferMode::Move; MAX_HANDLE_ATTACHMENTS as usize];
    collect_invocation_reservations(
        table,
        table,
        invocation,
        false,
        true,
        (&mut source_slots, &mut target_slots, &mut modes),
    )
}

/// [`preflight_publish_request_attachments`] 后的不可失败发布半段。
/// `expected_count` 绑定外层 token 观察到的完整 reservation 集，避免静默提交
/// 一个被同 gate 内其它路径改写过的前缀。
pub(crate) fn commit_publish_request_attachments<const S: usize, const T: usize>(
    source: &mut HandleTable<S>,
    target: &mut HandleTable<T>,
    invocation: ObjectRef,
    expected_count: usize,
) -> usize {
    commit_publish_invocation_attachments(source, target, invocation, true, expected_count)
}

pub(crate) fn commit_publish_request_attachments_same<const N: usize>(
    table: &mut HandleTable<N>,
    invocation: ObjectRef,
    expected_count: usize,
) -> usize {
    validate_invocation_operation(invocation)
        .expect("request attachment preflight fixed the Invocation identity");
    let mut source_slots = [usize::MAX; MAX_HANDLE_ATTACHMENTS as usize];
    let mut target_slots = [usize::MAX; MAX_HANDLE_ATTACHMENTS as usize];
    let mut modes = [TransferMode::Move; MAX_HANDLE_ATTACHMENTS as usize];
    let count = collect_invocation_reservations(
        table,
        table,
        invocation,
        false,
        true,
        (&mut source_slots, &mut target_slots, &mut modes),
    )
    .expect("request attachment preflight fixed same-table reservations");
    assert_eq!(
        count, expected_count,
        "request attachment set changed inside the IPC authority gate"
    );
    for target_slot in &target_slots[..count] {
        match &mut table.slots[*target_slot] {
            Slot::Reserved { published, .. } => *published = true,
            _ => unreachable!("collected same-table reservation must remain reserved"),
        }
    }
    for index in 0..count {
        if modes[index] != TransferMode::Move {
            continue;
        }
        let source_slot = source_slots[index];
        let generation = match table.slots[source_slot] {
            Slot::Escrowed { generation, .. } => generation,
            _ => unreachable!("collected same-table Move must remain escrowed"),
        };
        table.slots[source_slot] = vacated_after(generation);
    }
    count
}

#[cfg(test)]
fn publish_invocation_attachments<const S: usize, const T: usize>(
    source: &mut HandleTable<S>,
    target: &mut HandleTable<T>,
    invocation: ObjectRef,
    allow_borrow: bool,
) -> Result<usize, KernelStatus> {
    let count = preflight_publish_invocation_attachments(source, target, invocation, allow_borrow)?;
    Ok(commit_publish_invocation_attachments(
        source,
        target,
        invocation,
        allow_borrow,
        count,
    ))
}

fn preflight_publish_invocation_attachments<const S: usize, const T: usize>(
    source: &HandleTable<S>,
    target: &HandleTable<T>,
    invocation: ObjectRef,
    allow_borrow: bool,
) -> Result<usize, KernelStatus> {
    validate_invocation_operation(invocation)?;
    let mut source_slots = [usize::MAX; MAX_HANDLE_ATTACHMENTS as usize];
    let mut target_slots = [usize::MAX; MAX_HANDLE_ATTACHMENTS as usize];
    let mut modes = [TransferMode::Move; MAX_HANDLE_ATTACHMENTS as usize];
    collect_invocation_reservations(
        source,
        target,
        invocation,
        false,
        allow_borrow,
        (&mut source_slots, &mut target_slots, &mut modes),
    )
}

fn commit_publish_invocation_attachments<const S: usize, const T: usize>(
    source: &mut HandleTable<S>,
    target: &mut HandleTable<T>,
    invocation: ObjectRef,
    allow_borrow: bool,
    expected_count: usize,
) -> usize {
    validate_invocation_operation(invocation)
        .expect("request attachment preflight fixed the Invocation identity");
    let mut source_slots = [usize::MAX; MAX_HANDLE_ATTACHMENTS as usize];
    let mut target_slots = [usize::MAX; MAX_HANDLE_ATTACHMENTS as usize];
    let mut modes = [TransferMode::Move; MAX_HANDLE_ATTACHMENTS as usize];
    let count = collect_invocation_reservations(
        source,
        target,
        invocation,
        false,
        allow_borrow,
        (&mut source_slots, &mut target_slots, &mut modes),
    )
    .expect("request attachment preflight fixed cross-table reservations");
    assert_eq!(
        count, expected_count,
        "request attachment set changed inside the IPC authority gate"
    );

    // 在同一 authority gate 中没有后续可失败步骤。先标记 reservation 已随
    // Invocation 发布，再把 Move source 的唯一 reference 转归 reservation。
    for target_slot in &target_slots[..count] {
        match &mut target.slots[*target_slot] {
            Slot::Reserved { published, .. } => *published = true,
            _ => unreachable!("collected request reservation must remain reserved"),
        }
    }
    for index in 0..count {
        if modes[index] != TransferMode::Move {
            continue;
        }
        let source_slot = source_slots[index];
        let generation = match source.slots[source_slot] {
            Slot::Escrowed { generation, .. } => generation,
            _ => unreachable!("collected Move source must remain escrowed"),
        };
        source.slots[source_slot] = vacated_after(generation);
    }
    count
}

/// Invoke 尚未发布时撤销 Prepare。Move 恢复 exact raw generation；Borrow/Delegate
/// reservation 的 retain 被 release，target generation 因从未公开而不推进。
pub fn abort_request_attachments<O: ObjectAccess, const S: usize, const T: usize>(
    source: &mut HandleTable<S>,
    target: &mut HandleTable<T>,
    invocation: ObjectRef,
    objects: &mut O,
) -> Result<usize, KernelStatus> {
    abort_invocation_attachments(source, target, invocation, true, objects)
}

pub(crate) fn abort_request_attachments_same<O: ObjectAccess, const N: usize>(
    table: &mut HandleTable<N>,
    invocation: ObjectRef,
    objects: &mut O,
) -> Result<usize, KernelStatus> {
    validate_invocation_operation(invocation)?;
    let mut source_slots = [usize::MAX; MAX_HANDLE_ATTACHMENTS as usize];
    let mut target_slots = [usize::MAX; MAX_HANDLE_ATTACHMENTS as usize];
    let mut modes = [TransferMode::Move; MAX_HANDLE_ATTACHMENTS as usize];
    let count = collect_invocation_reservations(
        table,
        table,
        invocation,
        false,
        true,
        (&mut source_slots, &mut target_slots, &mut modes),
    )?;
    for index in 0..count {
        if modes[index] != TransferMode::Move {
            continue;
        }
        let source_slot = source_slots[index];
        let (generation, capability) = match table.slots[source_slot] {
            Slot::Escrowed {
                generation,
                capability,
                ..
            } => (generation, capability),
            _ => unreachable!("collected same-table Move must remain escrowed"),
        };
        table.slots[source_slot] = Slot::Occupied {
            generation,
            capability,
        };
    }
    for index in 0..count {
        let target_slot = target_slots[index];
        let (generation, capability) = match table.slots[target_slot] {
            Slot::Reserved {
                generation,
                capability,
                ..
            } => (generation, capability),
            _ => unreachable!("collected same-table target must remain reserved"),
        };
        table.slots[target_slot] = Slot::Vacant {
            next_generation: generation,
        };
        if modes[index] != TransferMode::Move {
            objects.release(capability.object);
        }
    }
    Ok(count)
}

fn abort_invocation_attachments<O: ObjectAccess, const S: usize, const T: usize>(
    source: &mut HandleTable<S>,
    target: &mut HandleTable<T>,
    invocation: ObjectRef,
    allow_borrow: bool,
    objects: &mut O,
) -> Result<usize, KernelStatus> {
    validate_invocation_operation(invocation)?;
    let mut source_slots = [usize::MAX; MAX_HANDLE_ATTACHMENTS as usize];
    let mut target_slots = [usize::MAX; MAX_HANDLE_ATTACHMENTS as usize];
    let mut modes = [TransferMode::Move; MAX_HANDLE_ATTACHMENTS as usize];
    let count = collect_invocation_reservations(
        source,
        target,
        invocation,
        false,
        allow_borrow,
        (&mut source_slots, &mut target_slots, &mut modes),
    )?;

    for index in 0..count {
        if modes[index] != TransferMode::Move {
            continue;
        }
        let source_slot = source_slots[index];
        let (generation, capability) = match source.slots[source_slot] {
            Slot::Escrowed {
                generation,
                capability,
                ..
            } => (generation, capability),
            _ => unreachable!("collected Move source must remain escrowed"),
        };
        source.slots[source_slot] = Slot::Occupied {
            generation,
            capability,
        };
    }
    for index in 0..count {
        let target_slot = target_slots[index];
        let (generation, capability) = match target.slots[target_slot] {
            Slot::Reserved {
                generation,
                capability,
                ..
            } => (generation, capability),
            _ => unreachable!("collected target must remain reserved"),
        };
        target.slots[target_slot] = Slot::Vacant {
            next_generation: generation,
        };
        if modes[index] != TransferMode::Move {
            objects.release(capability.object);
        }
    }
    Ok(count)
}

/// exact provider Receive 的 delivery 点。所有 reservation 的 grant 在公开前重查；
/// 任一撤销/过期使全部 target handles 继续不可见，供 terminal cleanup 释放。
pub fn deliver_request_attachments<O: ObjectAccess, const T: usize>(
    target: &mut HandleTable<T>,
    invocation: ObjectRef,
    output: &mut [RawHandle],
    objects: &O,
    now: Deadline,
) -> Result<usize, KernelStatus> {
    preflight_request_attachment_delivery(target, invocation, objects, now)?;
    commit_request_attachment_delivery(target, invocation, output)
}

/// Composite Receive 在创建 Reply/弹出 FIFO 前使用；只验证，不公开 target slot。
pub(crate) fn preflight_request_attachment_delivery<O: ObjectAccess, const T: usize>(
    target: &HandleTable<T>,
    invocation: ObjectRef,
    objects: &O,
    now: Deadline,
) -> Result<usize, KernelStatus> {
    preflight_invocation_attachment_delivery(target, invocation, objects, now, true)
}

/// Return the exact RawHandles that a successful Receive commit will publish, without changing a
/// target slot. The caller must retain the same HandleTable/object authority gate until commit;
/// this preview exists so request-envelope encoding and copyout capacity can be preflighted before
/// FIFO or handle publication.
pub(crate) fn preview_request_attachment_delivery<O: ObjectAccess, const T: usize>(
    target: &HandleTable<T>,
    invocation: ObjectRef,
    output: &mut [RawHandle],
    objects: &O,
    now: Deadline,
) -> Result<usize, KernelStatus> {
    let count = preflight_request_attachment_delivery(target, invocation, objects, now)?;
    preview_invocation_attachment_delivery(target, invocation, output, count)
}

/// The unique Buffer transferred into a consuming invocation. Before Receive the original
/// Move reservation owns its reference; after delivery the same reference is invocation scoped.
pub(crate) fn consumed_buffer_request_attachment<const T: usize>(
    target: &HandleTable<T>, invocation: ObjectRef, object: ObjectRef,
) -> Result<(RawHandle, Rights), KernelStatus> {
    let scope = borrow_scope_for(invocation)?;
    let mut selected = None;
    for (index, state) in target.slots.iter().enumerate() {
        let (generation, capability) = match state {
            Slot::Reserved { generation, capability, operation, mode: TransferMode::Move,
                published: true, .. } if *operation == invocation
                    && capability.retention == Retention::Owned => (*generation, capability),
            Slot::Occupied { generation, capability }
                if capability.retention == Retention::Borrowed(scope) => (*generation, capability),
            _ => continue,
        };
        if capability.object != object || selected.is_some() {
            return Err(KernelStatus::StalePermit);
        }
        let handle = RawHandle::new(index as u32, generation, HandleType::Buffer)
            .ok_or(KernelStatus::StalePermit)?;
        if capability.object.kind != HandleType::Buffer { return Err(KernelStatus::StalePermit); }
        selected = Some((handle, capability.grant.bounds.rights));
    }
    selected.ok_or(KernelStatus::StalePermit)
}

/// Confine a preflighted Move to the already existing request scope at Receive commit. This
/// changes no reference count and never restores the sender generation consumed by Start.
pub(crate) fn confine_consumed_buffer_request<const T: usize>(
    target: &mut HandleTable<T>, invocation: ObjectRef, object: ObjectRef,
) {
    let (handle, _) = consumed_buffer_request_attachment(target, invocation, object)
        .expect("consuming Receive preflight fixed one exact Move");
    let parts = handle.decode().expect("preflighted Move handle");
    let scope = borrow_scope_for(invocation).expect("preflighted Invocation identity");
    match &mut target.slots[parts.slot as usize] {
        Slot::Reserved { capability, mode: TransferMode::Move, operation, published: true, .. }
            if *operation == invocation && capability.retention == Retention::Owned => {
                capability.retention = Retention::Borrowed(scope);
            }
        _ => panic!("consuming Receive reservation changed within the authority gate"),
    }
}

/// Bind the sole request attachment to its exact Borrow identity, independently of its current
/// revocation/deadline. Before delivery that identity is the published Borrow reservation; once a
/// bulk Receive delivered it, the same Borrow lives in an occupied slot, so Receive still needs
/// these identity facts after a successful delivery.
pub(crate) fn preflight_borrowed_request_attachment<const T: usize>(
    target: &HandleTable<T>,
    invocation: ObjectRef,
    object: ObjectRef,
) -> Result<(RawHandle, Rights), KernelStatus> {
    let (actual, handle, rights) = borrowed_request_attachment(target, invocation)?;
    if actual != object {
        return Err(KernelStatus::StalePermit);
    }
    Ok((handle, rights))
}

/// Inspect the sole published or delivered Borrow in the original Invocation scope. The actual
/// table supplies its object identity; providers cannot select another readable Buffer.
pub(crate) fn borrowed_request_attachment<const T: usize>(
    target: &HandleTable<T>,
    invocation: ObjectRef,
) -> Result<(ObjectRef, RawHandle, Rights), KernelStatus> {
    let scope = borrow_scope_for(invocation)?;
    let mut selected = None;
    for (index, slot) in target.slots.iter().enumerate() {
        match slot {
            Slot::Reserved {
                generation,
                capability,
                operation,
                mode,
                published,
                ..
            } if *operation == invocation => {
                if selected.is_some()
                    || !published
                    || *mode != TransferMode::Borrow
                    || capability.retention != Retention::Borrowed(scope)
                {
                    return Err(KernelStatus::StalePermit);
                }
                let handle = RawHandle::new(index as u32, *generation, capability.object.kind)
                    .ok_or(KernelStatus::StalePermit)?;
                selected = Some((capability.object, handle, capability.grant.bounds.rights));
            }
            Slot::Occupied {
                generation,
                capability,
            } if capability.retention == Retention::Borrowed(scope) =>
            {
                if selected.is_some() {
                    return Err(KernelStatus::StalePermit);
                }
                let handle = RawHandle::new(index as u32, *generation, capability.object.kind)
                    .ok_or(KernelStatus::StalePermit)?;
                selected = Some((capability.object, handle, capability.grant.bounds.rights));
            }
            _ => {}
        }
    }
    selected.ok_or(KernelStatus::StalePermit)
}

/// Select a unique real Borrow in the original Invocation scope by an object already
/// observed from the original bulk journal. The selector itself cannot create authority.
pub(crate) fn exact_borrowed_request_attachment<const T: usize>(
    target: &HandleTable<T>,
    invocation: ObjectRef,
    object: ObjectRef,
) -> Result<(RawHandle, Rights), KernelStatus> {
    let (_, handle, rights) =
        select_borrowed_request_attachment(target, invocation, |found| found == object)?;
    Ok((handle, rights))
}

/// An ordinary chunk's Header is the unique remaining Borrow after its actual retained
/// bulk object is excluded. Old single-Borrow Source operations keep the strict helper above.
pub(crate) fn borrowed_request_attachment_excluding<const T: usize>(
    target: &HandleTable<T>,
    invocation: ObjectRef,
    object: ObjectRef,
) -> Result<(ObjectRef, RawHandle, Rights), KernelStatus> {
    select_borrowed_request_attachment(target, invocation, |found| found != object)
}

/// The unique actual Namespace Borrow in this original request scope. Numeric
/// call selectors cannot create this entry or select a different view.
pub(crate) fn borrowed_namespace_request_attachment<const T: usize>(
    target: &HandleTable<T>, invocation: ObjectRef,
) -> Result<(ObjectRef, RawHandle, Rights), KernelStatus> {
    select_borrowed_request_attachment(target, invocation, |object| object.kind == HandleType::Namespace)
}

pub(crate) fn borrowed_control_request_attachment<const T: usize>(
    target: &HandleTable<T>,
    invocation: ObjectRef,
) -> Result<(ObjectRef, RawHandle, Rights), KernelStatus> {
    select_borrowed_request_attachment(target, invocation, |object| object.kind == HandleType::Buffer)
}

fn select_borrowed_request_attachment<const T: usize>(
    target: &HandleTable<T>,
    invocation: ObjectRef,
    select: impl Fn(ObjectRef) -> bool,
) -> Result<(ObjectRef, RawHandle, Rights), KernelStatus> {
    let scope = borrow_scope_for(invocation)?;
    let mut selected = None;
    for (index, slot) in target.slots.iter().enumerate() {
        let (generation, capability) = match slot {
            Slot::Reserved {
                generation,
                capability,
                operation,
                mode,
                published,
                ..
            } if *operation == invocation => {
                if !published {
                    return Err(KernelStatus::StalePermit);
                }
                if *mode == TransferMode::Move
                    && capability.retention == Retention::Owned
                {
                    continue;
                }
                if *mode != TransferMode::Borrow
                    || capability.retention != Retention::Borrowed(scope)
                {
                    return Err(KernelStatus::StalePermit);
                }
                (*generation, capability)
            }
            Slot::Occupied {
                generation,
                capability,
            } if capability.retention == Retention::Borrowed(scope) => (*generation, capability),
            _ => continue,
        };
        if !select(capability.object) {
            continue;
        }
        if selected.is_some() {
            return Err(KernelStatus::StalePermit);
        }
        let handle = RawHandle::new(index as u32, generation, capability.object.kind)
            .ok_or(KernelStatus::StalePermit)?;
        selected = Some((capability.object, handle, capability.grant.bounds.rights));
    }
    selected.ok_or(KernelStatus::StalePermit)
}

/// Read only this invocation's existing published reservations, in original reservation order.
/// Used by the narrow Namespace UserLaunch schema; no handle is installed here.
pub(crate) fn published_request_attachment_views<const T:usize>(target:&HandleTable<T>,invocation:ObjectRef,
    output:&mut [Option<(RawHandle,ObjectRef,GrantCeiling,TransferMode)>;MAX_HANDLE_ATTACHMENTS as usize])->Result<usize,KernelStatus>{
    let mut count=0;
    for (index,state) in target.slots.iter().enumerate(){
        if let Slot::Reserved{generation,capability,operation,mode,published:true,..}=state{
            if *operation!=invocation{continue;}
            if count==output.len(){return Err(KernelStatus::InvalidDescriptor);}
            output[count]=Some((RawHandle::new(index as u32,*generation,capability.object.kind).ok_or(KernelStatus::StalePermit)?,capability.object,capability.grant,*mode));count+=1;
        }
    }Ok(count)
}

/// Read original published request custody before Receive; this is grant metadata only.
/// A selector cannot turn an owned handle or another Invocation's reservation into delivery.
pub(crate) fn published_request_attachment_grant<const T: usize>(
    target: &HandleTable<T>,
    invocation: ObjectRef,
    handle: RawHandle,
    mode: TransferMode,
) -> Result<GrantCeiling, KernelStatus> {
    let parts = handle.decode().ok_or(KernelStatus::StalePermit)?;
    match target.slots.get(parts.slot as usize) {
        Some(Slot::Reserved {
            generation,
            capability,
            operation,
            mode: actual,
            published: true,
            ..
        }) if *generation == parts.generation
            && capability.object.kind == parts.kind
            && *operation == invocation
            && *actual == mode =>
        {
            Ok(capability.grant)
        }
        _ => Err(KernelStatus::StalePermit),
    }
}

/// Sole actual Source Move reserved by this Invocation's original transfer transaction.
pub(crate) fn moved_source_request_attachment<const T: usize>(
    target: &HandleTable<T>,
    invocation: ObjectRef,
) -> Result<RawHandle, KernelStatus> {
    let mut selected = None;
    for (index, slot) in target.slots.iter().enumerate() {
        if let Slot::Reserved {
            generation,
            capability,
            operation,
            mode: TransferMode::Move,
            published: true,
            ..
        } = slot
        {
            if *operation != invocation {
                continue;
            }
            if capability.object.kind != HandleType::Source
                || capability.retention != Retention::Owned
                || selected.is_some()
            {
                return Err(KernelStatus::StalePermit);
            }
            selected = Some(
                RawHandle::new(index as u32, *generation, HandleType::Source)
                    .ok_or(KernelStatus::StalePermit)?,
            );
        }
    }
    selected.ok_or(KernelStatus::StalePermit)
}

/// Return the exact RawHandles that a successful TakeResult commit will publish, without changing
/// a target slot. The caller must retain the same HandleTable/object authority gate until commit;
/// this preview exists so result-envelope encoding and copyout capacity can be fixed before the
/// one-shot terminal result is consumed.
pub(crate) fn preview_result_attachment_delivery<O: ObjectAccess, const T: usize>(
    target: &HandleTable<T>,
    invocation: ObjectRef,
    output: &mut [RawHandle],
    objects: &O,
    now: Deadline,
) -> Result<usize, KernelStatus> {
    let count = preflight_result_attachment_delivery(target, invocation, objects, now)?;
    preview_invocation_attachment_delivery(target, invocation, output, count)
}

fn preview_invocation_attachment_delivery<const T: usize>(
    target: &HandleTable<T>,
    invocation: ObjectRef,
    output: &mut [RawHandle],
    count: usize,
) -> Result<usize, KernelStatus> {
    validate_invocation_operation(invocation)?;
    if output.len() < count {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let mut index = 0;
    for (target_slot, state) in target.slots.iter().enumerate() {
        let Slot::Reserved {
            generation,
            capability,
            operation,
            published: true,
            ..
        } = state
        else {
            continue;
        };
        if *operation != invocation {
            continue;
        }
        output[index] = RawHandle::new(target_slot as u32, *generation, capability.object.kind)
            .expect("reserved target raw handle must be representable");
        index += 1;
    }
    debug_assert_eq!(index, count);
    Ok(count)
}

fn preflight_invocation_attachment_delivery<O: ObjectAccess, const T: usize>(
    target: &HandleTable<T>,
    invocation: ObjectRef,
    objects: &O,
    now: Deadline,
    allow_borrow: bool,
) -> Result<usize, KernelStatus> {
    validate_invocation_operation(invocation)?;
    let mut count = 0;
    for state in &target.slots {
        let Slot::Reserved {
            capability,
            operation,
            mode,
            published: true,
            ..
        } = state
        else {
            continue;
        };
        if *operation != invocation {
            continue;
        }
        if (!allow_borrow && *mode == TransferMode::Borrow)
            || (!allow_borrow && capability.is_borrowed())
        {
            return Err(KernelStatus::StalePermit);
        }
        if count == MAX_HANDLE_ATTACHMENTS as usize {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let current_revocation = objects.current_revocation(capability.object)?;
        capability
            .grant
            .permits(Rights::NONE, now, 0, current_revocation)
            .map_err(map_grant_use_error)?;
        count += 1;
    }
    if count == 0 {
        return Err(KernelStatus::StalePermit);
    }
    Ok(count)
}

/// `preflight_request_attachment_delivery` 成功且同一 authority gate 未释放后调用。
/// 没有对象查询、分配或其他可失败 effect；Result 只保留内部一致性检测。
pub(crate) fn commit_request_attachment_delivery<const T: usize>(
    target: &mut HandleTable<T>,
    invocation: ObjectRef,
    output: &mut [RawHandle],
) -> Result<usize, KernelStatus> {
    validate_invocation_operation(invocation)?;
    let mut target_slots = [usize::MAX; MAX_HANDLE_ATTACHMENTS as usize];
    let mut count = 0;
    for (target_slot, state) in target.slots.iter().enumerate() {
        let Slot::Reserved {
            operation,
            published: true,
            ..
        } = state
        else {
            continue;
        };
        if *operation != invocation {
            continue;
        }
        if count == MAX_HANDLE_ATTACHMENTS as usize {
            return Err(KernelStatus::InvalidDescriptor);
        }
        target_slots[count] = target_slot;
        count += 1;
    }
    if count == 0 {
        return Err(KernelStatus::StalePermit);
    }
    if output.len() < count {
        return Err(KernelStatus::InvalidDescriptor);
    }
    for index in 0..count {
        let target_slot = target_slots[index];
        let (generation, capability) = match target.slots[target_slot] {
            Slot::Reserved {
                generation,
                capability,
                ..
            } => (generation, capability),
            _ => unreachable!("preflighted delivery target must remain reserved"),
        };
        output[index] = RawHandle::new(target_slot as u32, generation, capability.object.kind)
            .expect("reserved target raw handle must be representable");
        target.slots[target_slot] = Slot::Occupied {
            generation,
            capability,
        };
    }
    Ok(count)
}

/// invocation 在 Receive 前 terminal 时释放 PublishedUndelivered reservations；若已
/// delivery，只撤销属于 exact BorrowScope 的 handles。Move/Delegate/DelegateExact delivered handles
/// 继续由 provider table 生命周期拥有。
pub fn release_request_attachments<O: ObjectAccess, const T: usize>(
    target: &mut HandleTable<T>,
    invocation: ObjectRef,
    objects: &mut O,
) -> Result<usize, KernelStatus> {
    let mut released = release_undelivered_invocation_attachments(target, invocation, objects)?;
    released += target.release_borrows(borrow_scope_for(invocation)?, objects);
    Ok(released)
}

/// Read-only half of terminal request-scope cleanup. It rejects unpublished staging and fixes the
/// exact number of undelivered reservations plus occupied BorrowScope entries before any outer
/// mapping or Invocation terminal effect occurs.
pub(crate) fn preflight_release_request_attachments<const T: usize>(
    target: &HandleTable<T>,
    invocation: ObjectRef,
) -> Result<PreparedRequestAttachmentRelease, KernelStatus> {
    let scope = borrow_scope_for(invocation)?;
    let mut expected_released = 0usize;
    for state in &target.slots {
        match state {
            Slot::Reserved {
                operation,
                published,
                ..
            } if *operation == invocation => {
                if !published {
                    return Err(KernelStatus::StalePermit);
                }
                expected_released = expected_released
                    .checked_add(1)
                    .ok_or(KernelStatus::ResourceExhausted)?;
            }
            Slot::Occupied {
                capability:
                    Capability {
                        retention: Retention::Borrowed(found),
                        ..
                    },
                ..
            } if *found == scope => {
                expected_released = expected_released
                    .checked_add(1)
                    .ok_or(KernelStatus::ResourceExhausted)?;
            }
            Slot::Vacant { .. }
            | Slot::Occupied { .. }
            | Slot::Escrowed { .. }
            | Slot::Reserved { .. }
            | Slot::BootStaged { .. }
            | Slot::KernelStaged { .. }
            | Slot::Retired => {}
            #[cfg(feature = "c4-memory-import")]
            Slot::SourceReserved { .. } => {}
        }
    }
    Ok(PreparedRequestAttachmentRelease {
        invocation,
        expected_released,
    })
}

/// Infallible terminal cleanup after the split preflight. The surrounding IPC/lifecycle runtime
/// gate must prevent table mutation between the two halves.
pub(crate) fn commit_release_request_attachments<O: ObjectAccess, const T: usize>(
    target: &mut HandleTable<T>,
    prepared: PreparedRequestAttachmentRelease,
    objects: &mut O,
) -> usize {
    let released = release_request_attachments(target, prepared.invocation, objects)
        .expect("request attachment release preflight fixed the exact Invocation scope");
    assert_eq!(
        released, prepared.expected_released,
        "request attachment scope changed inside the IPC terminal gate"
    );
    released
}

/// Read-only ordinary StartPermit close half. This only recognizes the exact published
/// StartPermit + Namespace Move pair that has not been received by the provider. The lifecycle
/// composite remains responsible for terminal observation closure; Namespace release is part
/// of the same final commit after its preflight.
pub(crate) fn prepare_release_ordinary_start_permit_request_attachments<const T: usize>(
    provider: &HandleTable<T>,
    original: &PreparedRequestAttachmentRelease,
) -> Result<Option<OrdinaryStartPermitRequestCustody>, KernelStatus> {
    let invocation = original.invocation;
    let mut permit = None;
    let mut namespace = None;
    let mut published_reservations = 0usize;
    let mut has_other_reservation = false;
    let mut extras = [None; shared::namespace::MAX_INITIAL_EXTRAS];
    let mut extra_count = 0;
    for (slot, state) in provider.slots.iter().enumerate() {
        match state {
            Slot::Reserved {
                generation,
                capability,
                operation,
                mode,
                source_slot,
                source_generation,
                published,
            } if *operation == invocation => {
                if !published {
                    if capability.object.kind == HandleType::StartPermit {
                        return Err(KernelStatus::StalePermit);
                    }
                    has_other_reservation = true;
                    continue;
                }
                published_reservations = published_reservations
                    .checked_add(1)
                    .ok_or(KernelStatus::ResourceExhausted)?;
                match capability.object.kind {
                    HandleType::StartPermit => {
                        if permit.is_some()
                            || *mode != TransferMode::Move
                            || !matches!(capability.retention, Retention::Owned)
                            || capability.is_coordinator_pinned()
                            || !is_canonical_start_permit_observation_grant(capability.grant)
                            || *generation == 0
                            || *source_generation == 0
                        {
                            return Err(KernelStatus::OperationDenied);
                        }
                        permit = Some((
                            slot,
                            *generation,
                            capability.object,
                            *source_slot,
                            *source_generation,
                        ));
                    }
                    HandleType::Namespace => {
                        if namespace.is_some() {
                            has_other_reservation = true;
                        } else {
                            namespace = Some((
                                slot,
                                *generation,
                                *capability,
                                *mode,
                                *source_slot,
                                *source_generation,
                            ));
                        }
                    }
                    HandleType::Clock | HandleType::Endpoint | HandleType::ByteSource | HandleType::ByteSink | HandleType::ServiceReference
                        if extra_count < extras.len() && *mode == TransferMode::Move
                            && capability.retention == Retention::Owned
                            && capability.mobility == Mobility::Movable => {
                        extras[extra_count] = Some(OrdinaryInitialReservation { slot, generation: *generation,
                            capability: *capability, source_slot: *source_slot, source_generation: *source_generation });
                        extra_count += 1;
                    }
                    _ => has_other_reservation = true,
                }
            }
            _ => {}
        }
    }
    let Some((permit_slot, permit_generation, permit, permit_source_slot, permit_source_generation)) = permit else {
        return Ok(None);
    };
    let Some((
        namespace_slot,
        namespace_generation,
        namespace_capability,
        namespace_mode,
        namespace_source_slot,
        namespace_source_generation,
    )) = namespace
    else {
        return Err(KernelStatus::OperationDenied);
    };
    let namespace_object = namespace_capability.object;
    let namespace_grant = namespace_capability.grant;
    let namespace_deadline = namespace_grant.bounds.deadline;
    if original.expected_released != 2 + extra_count
        || published_reservations != 2 + extra_count
        || has_other_reservation
        || permit_slot == namespace_slot
        || permit_source_slot == namespace_source_slot
        || namespace_mode != TransferMode::Move
        || !matches!(namespace_capability.retention, Retention::Owned)
        || namespace_capability.mobility != Mobility::Movable
        || namespace_object.kind != HandleType::Namespace
        || !shared::namespace::valid_initial_rights(namespace_grant.bounds.rights.bits())
        || namespace_deadline.ticks == 0
        || namespace_deadline.ticks == u64::MAX
        || namespace_deadline.clock_epoch == 0
        || namespace_grant.bounds.operation_budget_ceiling != 1
        || namespace_grant.bounds.delegation_depth != 0
        || namespace_generation == 0
        || namespace_source_generation == 0
    {
        return Err(KernelStatus::OperationDenied);
    }
    for entry in extras[..extra_count].iter().flatten() {
        let bounds = entry.capability.grant.bounds;
        if shared::namespace::InitialHandleSpec::new(0, entry.capability.object.kind, bounds.rights.bits()).is_none()
            || bounds.deadline != namespace_deadline || bounds.operation_budget_ceiling == 0
            || bounds.delegation_depth != 0 || entry.generation == 0 || entry.source_generation == 0
            || entry.source_slot == permit_source_slot || entry.source_slot == namespace_source_slot {
            return Err(KernelStatus::OperationDenied);
        }
    }
    Ok(Some(OrdinaryStartPermitRequestCustody {
        invocation,
        permit,
        namespace: namespace_object,
        namespace_grant,
        provider_snapshot: provider.snapshot_id(),
        permit_slot,
        permit_generation,
        permit_source_slot,
        permit_source_generation,
        namespace_slot,
        namespace_generation,
        namespace_source_slot,
        namespace_source_generation,
        extras,
        extra_count,
    }))
}

/// Validate both members of the original published pair against the exact provider snapshot.
/// The returned raws are provider-local reservations, not reconstructed sender handles.
fn validate_ordinary_start_permit_request_custody<const T: usize>(
    provider: &HandleTable<T>,
    custody: &OrdinaryStartPermitRequestCustody,
) -> Result<(RawHandle, RawHandle), KernelStatus> {
    if provider.snapshot_id() != custody.provider_snapshot
        || custody.invocation.kind != HandleType::Invocation
        || custody.permit.kind != HandleType::StartPermit
        || custody.namespace.kind != HandleType::Namespace
        || custody.permit_slot == custody.namespace_slot
        || custody.permit_slot >= T
        || custody.namespace_slot >= T
    {
        return Err(KernelStatus::StalePermit);
    }
    let reservation_count = provider.slots.iter().filter(|state| {
        matches!(state, Slot::Reserved { operation, .. } if *operation == custody.invocation)
    }).count();
    if reservation_count != 2 + custody.extra_count {
        return Err(KernelStatus::StalePermit);
    }
    let permit_generation = match provider.slots[custody.permit_slot] {
        Slot::Reserved {
            generation,
            capability,
            operation,
            mode: TransferMode::Move,
            source_slot,
            source_generation,
            published: true,
        } if generation == custody.permit_generation
            && generation != 0
            && operation == custody.invocation
            && source_slot == custody.permit_source_slot
            && source_generation == custody.permit_source_generation
            && capability.object == custody.permit
            && capability.object.kind == HandleType::StartPermit
            && matches!(capability.retention, Retention::Owned)
            && !capability.is_coordinator_pinned()
            && is_canonical_start_permit_observation_grant(capability.grant) => generation,
        _ => return Err(KernelStatus::StalePermit),
    };
    let namespace_generation = match provider.slots[custody.namespace_slot] {
        Slot::Reserved {
            generation,
            capability,
            operation,
            mode: TransferMode::Move,
            source_slot,
            source_generation,
            published: true,
        } if generation == custody.namespace_generation
            && generation != 0
            && operation == custody.invocation
            && source_slot == custody.namespace_source_slot
            && source_generation == custody.namespace_source_generation
            && capability.object == custody.namespace
            && capability.object.kind == HandleType::Namespace
            && capability.grant == custody.namespace_grant
            && matches!(capability.retention, Retention::Owned)
            && capability.mobility == Mobility::Movable
            && shared::namespace::valid_initial_rights(capability.grant.bounds.rights.bits())
            && capability.grant.bounds.deadline.ticks != 0
            && capability.grant.bounds.deadline.ticks != u64::MAX
            && capability.grant.bounds.deadline.clock_epoch != 0
            && capability.grant.bounds.operation_budget_ceiling == 1
            && capability.grant.bounds.delegation_depth == 0 => generation,
        _ => return Err(KernelStatus::StalePermit),
    };
    for extra in custody.extras[..custody.extra_count].iter().flatten() {
        if !matches!(provider.slots.get(extra.slot), Some(Slot::Reserved {
            generation, capability, operation, mode: TransferMode::Move, source_slot,
            source_generation, published: true }) if *generation == extra.generation
                && *capability == extra.capability && *operation == custody.invocation
                && *source_slot == extra.source_slot && *source_generation == extra.source_generation)
        { return Err(KernelStatus::StalePermit); }
    }
    Ok((
        RawHandle::new(custody.permit_slot as u32, permit_generation, HandleType::StartPermit)
            .ok_or(KernelStatus::InvalidHandle)?,
        RawHandle::new(
            custody.namespace_slot as u32,
            namespace_generation,
            HandleType::Namespace,
        )
        .ok_or(KernelStatus::InvalidHandle)?,
    ))
}

/// Typed, effect-free Receive preview for the permit in the exact published request pair.
pub(crate) fn preview_ordinary_start_permit_request_attachment<const T: usize>(
    provider: &HandleTable<T>,
    custody: &OrdinaryStartPermitRequestCustody,
) -> Result<RawHandle, KernelStatus> {
    validate_ordinary_start_permit_request_custody(provider, custody).map(|handles| handles.0)
}

/// Typed, effect-free Receive preview for the Namespace in the exact published request pair.
pub(crate) fn preview_ordinary_start_namespace_request_attachment<const T: usize>(
    provider: &HandleTable<T>,
    custody: &OrdinaryStartPermitRequestCustody,
) -> Result<RawHandle, KernelStatus> {
    validate_ordinary_start_permit_request_custody(provider, custody).map(|handles| handles.1)
}

/// Lifecycle-side revalidation for the original terminal request-release plan. It preserves the
/// same opaque custody through preflight and commit, checking the exact release count and full
/// provider table snapshot before the surrounding abort/terminal gate commits.
pub(crate) fn revalidate_ordinary_start_permit_request_custody<const T: usize>(
    provider: &HandleTable<T>,
    custody: &OrdinaryStartPermitRequestCustody,
    original: &PreparedRequestAttachmentRelease,
) -> Result<(), KernelStatus> {
    if original.invocation != custody.invocation || original.expected_released != 2 + custody.extra_count {
        return Err(KernelStatus::StalePermit);
    }
    validate_ordinary_start_permit_request_custody(provider, custody).map(|_| ())
}

/// Infallible mechanical removal after lifecycle's typed terminal gate has authenticated and
/// closed the exact permit observation. The Namespace view is released exactly once here.
pub(crate) fn commit_release_ordinary_start_permit_request_attachments<
    O: ObjectAccess,
    const T: usize,
>(
    provider: &mut HandleTable<T>,
    custody: OrdinaryStartPermitRequestCustody,
    original: PreparedRequestAttachmentRelease,
    objects: &mut O,
) {
    assert_eq!(original.invocation, custody.invocation);
    assert_eq!(original.expected_released, 2 + custody.extra_count);
    assert_ne!(custody.permit_slot, custody.namespace_slot);
    let permit = preview_ordinary_start_permit_request_attachment(provider, &custody)
        .expect("ordinary StartPermit request reservation changed inside terminal gate");
    let namespace = preview_ordinary_start_namespace_request_attachment(provider, &custody)
        .expect("ordinary Namespace request reservation changed inside terminal gate");
    let permit_parts = permit.decode().expect("permit preview must be a typed raw handle");
    let namespace_parts = namespace.decode().expect("Namespace preview must be a typed raw handle");
    assert_ne!(permit_parts.slot, namespace_parts.slot);
    assert_eq!(permit_parts.generation, custody.permit_generation);
    assert_eq!(namespace_parts.generation, custody.namespace_generation);
    provider.slots[custody.permit_slot] = vacated_after(custody.permit_generation);
    provider.slots[custody.namespace_slot] = vacated_after(custody.namespace_generation);
    objects.release(custody.namespace);
    for extra in custody.extras[..custody.extra_count].iter().flatten() {
        provider.slots[extra.slot] = vacated_after(extra.generation);
        objects.release(extra.capability.object);
    }
}

fn release_undelivered_invocation_attachments<O: ObjectAccess, const T: usize>(
    target: &mut HandleTable<T>,
    invocation: ObjectRef,
    objects: &mut O,
) -> Result<usize, KernelStatus> {
    validate_invocation_operation(invocation)?;
    Ok(target.release_published_reservations(invocation, objects))
}

/// provider result attachments 与 request 共用 exact Invocation reservation，但结果
/// 是长期 caller capability，只允许 Move/Delegate/DelegateExact，不存在 BorrowScope。
pub fn prepare_result_attachments<O: ObjectAccess, const S: usize, const T: usize>(
    source: &mut HandleTable<S>,
    target: &mut HandleTable<T>,
    requests: &[TransferRequest],
    invocation: ObjectRef,
    objects: &mut O,
    now: Deadline,
) -> Result<usize, KernelStatus> {
    validate_invocation_operation(invocation)?;
    if requests.is_empty() || requests.len() > MAX_HANDLE_ATTACHMENTS as usize {
        return Err(KernelStatus::InvalidDescriptor);
    }
    for request in requests {
        if request.mode == TransferMode::Borrow {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let (_, capability) = source.locate(request.source)?;
        if capability.is_process_reclaim_coordinator() { return Err(KernelStatus::OperationDenied); }
        let current_revocation = objects.current_revocation(capability.object)?;
        capability
            .grant
            .permits(Rights::NONE, now, 0, current_revocation)
            .map_err(map_grant_use_error)?;
    }
    prepare_handle_reservations(
        source, target, requests, invocation, None, None, false, None, objects,
    )
}

/// Reply 成为 Success terminal 后的线性化步骤。Move 在此处永久消耗，caller
/// reservation 只是已发布但仍不可解析，直到一次性 TakeResult。
#[cfg(test)]
pub(crate) fn publish_result_attachments<const S: usize, const T: usize>(
    source: &mut HandleTable<S>,
    target: &mut HandleTable<T>,
    invocation: ObjectRef,
) -> Result<usize, KernelStatus> {
    publish_invocation_attachments(source, target, invocation, false)
}

pub(crate) fn preflight_publish_result_attachments<const S: usize, const T: usize>(
    source: &HandleTable<S>,
    target: &HandleTable<T>,
    invocation: ObjectRef,
) -> Result<usize, KernelStatus> {
    preflight_publish_invocation_attachments(source, target, invocation, false)
}

/// Revalidate one exact Move result after preparation. Occupied lookup is intentionally
/// unavailable in this phase; the original source slot and caller reservation hold ownership.
#[cfg(feature = "c4-memory-import")]
pub(crate) fn preflight_exact_result_move<const S: usize, const T: usize>(
    source: &HandleTable<S>,
    target: &HandleTable<T>,
    invocation: ObjectRef,
    source_handle: RawHandle,
    expected: Capability,
) -> Result<(), KernelStatus> {
    if preflight_publish_result_attachments(source, target, invocation)? != 1 {
        return Err(KernelStatus::StalePermit);
    }
    preflight_exact_result_move_item(source, target, invocation, source_handle, expected)
}

/// Ordinary Prepared publishes exactly the unique AS and its immutable metadata.
/// Keep Source's singleton contract above; validate this batch once, then both
/// original escrow/reservation links without resolving an escrow as occupied.
#[cfg(feature = "c4-memory-import")]
pub(crate) fn preflight_exact_result_move_pair<const S: usize, const T: usize>(
    source: &HandleTable<S>,
    target: &HandleTable<T>,
    invocation: ObjectRef,
    expected: [(RawHandle, Capability); 2],
) -> Result<(), KernelStatus> {
    if preflight_publish_result_attachments(source, target, invocation)? != 2
        || expected[0].0 == expected[1].0
        || expected[0].1.object == expected[1].1.object
    {
        return Err(KernelStatus::StalePermit);
    }
    for (handle, capability) in expected {
        preflight_exact_result_move_item(source, target, invocation, handle, capability)?;
    }
    Ok(())
}

#[cfg(feature = "c4-memory-import")]
fn preflight_exact_result_move_item<const S: usize, const T: usize>(
    source: &HandleTable<S>, target: &HandleTable<T>, invocation: ObjectRef,
    source_handle: RawHandle, expected: Capability,
) -> Result<(), KernelStatus> {
    let parts = source_handle.decode().ok_or(KernelStatus::StalePermit)?;
    if parts.kind != expected.object.kind
        || !matches!(source.slots.get(parts.slot as usize),
            Some(Slot::Escrowed { generation, capability, operation })
                if *generation == parts.generation && *capability == expected && *operation == invocation)
    {
        return Err(KernelStatus::StalePermit);
    }
    if target.slots.iter().any(|state| matches!(state,
        Slot::Reserved { capability, operation, mode: TransferMode::Move,
            source_slot, source_generation, published: false, .. }
            if *capability == expected && *operation == invocation
                && *source_slot == parts.slot && *source_generation == parts.generation)) {
        Ok(())
    } else {
        Err(KernelStatus::StalePermit)
    }
}

pub(crate) fn commit_publish_result_attachments<const S: usize, const T: usize>(
    source: &mut HandleTable<S>,
    target: &mut HandleTable<T>,
    invocation: ObjectRef,
    expected_count: usize,
) -> usize {
    commit_publish_invocation_attachments(source, target, invocation, false, expected_count)
}

pub(crate) fn commit_publish_result_attachments_receipt<const S: usize, const T: usize>(
    source: &mut HandleTable<S>, target: &mut HandleTable<T>,
    invocation: ObjectRef, expected_count: usize,
) -> PublishedResultAttachments {
    let count = commit_publish_result_attachments(source, target, invocation, expected_count);
    assert_eq!(count, expected_count);
    assert!(count != 0);
    PublishedResultAttachments { invocation, count }
}

/// Reply 没有赢得 Success terminal 时撤销尚未发布的结果。Move source
/// 原 slot/generation 精确恢复，Delegate retain 精确释放。
pub(crate) fn abort_result_attachments<O: ObjectAccess, const S: usize, const T: usize>(
    source: &mut HandleTable<S>,
    target: &mut HandleTable<T>,
    invocation: ObjectRef,
    objects: &mut O,
) -> Result<usize, KernelStatus> {
    abort_invocation_attachments(source, target, invocation, false, objects)
}

pub(crate) fn preflight_result_attachment_delivery<O: ObjectAccess, const T: usize>(
    target: &HandleTable<T>,
    invocation: ObjectRef,
    objects: &O,
    now: Deadline,
) -> Result<usize, KernelStatus> {
    preflight_invocation_attachment_delivery(target, invocation, objects, now, false)
}

pub(crate) fn commit_result_attachment_delivery<const T: usize>(
    target: &mut HandleTable<T>,
    invocation: ObjectRef,
    output: &mut [RawHandle],
) -> Result<usize, KernelStatus> {
    commit_request_attachment_delivery(target, invocation, output)
}

/// 成功 Reply 已消耗 Move 后，caller 放弃或 TakeResult delivery 失败时
/// 释放未领取 reservation。发布过的 Move 绝不复活 provider source。
pub(crate) fn release_result_attachments<O: ObjectAccess, const T: usize>(
    target: &mut HandleTable<T>,
    invocation: ObjectRef,
    objects: &mut O,
) -> Result<usize, KernelStatus> {
    release_undelivered_invocation_attachments(target, invocation, objects)
}

pub(crate) fn preflight_release_result_attachments<const T: usize>(
    target: &HandleTable<T>,
    invocation: ObjectRef,
) -> Result<PreparedResultAttachmentRelease, KernelStatus> {
    validate_invocation_operation(invocation)?;
    let mut expected_released = 0usize;
    for state in &target.slots {
        if let Slot::Reserved {
            operation,
            published,
            ..
        } = state
        {
            if *operation != invocation {
                continue;
            }
            if !published {
                return Err(KernelStatus::StalePermit);
            }
            expected_released = expected_released
                .checked_add(1)
                .ok_or(KernelStatus::ResourceExhausted)?;
        }
    }
    Ok(PreparedResultAttachmentRelease {
        invocation,
        expected_released,
    })
}

pub(crate) fn commit_release_result_attachments<O: ObjectAccess, const T: usize>(
    target: &mut HandleTable<T>,
    prepared: PreparedResultAttachmentRelease,
    objects: &mut O,
) -> usize {
    let released = release_result_attachments(target, prepared.invocation, objects)
        .expect("result attachment release preflight fixed the exact Invocation reservations");
    assert_eq!(released, prepared.expected_released);
    released
}

fn validate_invocation_operation(operation: ObjectRef) -> Result<(), KernelStatus> {
    if operation.generation == 0 {
        return Err(KernelStatus::InvalidHandle);
    }
    if operation.kind != HandleType::Invocation {
        return Err(KernelStatus::WrongHandleType);
    }
    Ok(())
}

fn borrow_scope_for(invocation: ObjectRef) -> Result<BorrowScopeId, KernelStatus> {
    validate_invocation_operation(invocation)?;
    let raw = RawHandle::new(
        invocation.slot,
        invocation.generation,
        HandleType::Invocation,
    )
    .ok_or(KernelStatus::InvalidHandle)?;
    BorrowScopeId::new(raw.raw()).ok_or(KernelStatus::InvalidHandle)
}

fn collect_invocation_reservations<const S: usize, const T: usize>(
    source: &HandleTable<S>,
    target: &HandleTable<T>,
    invocation: ObjectRef,
    published: bool,
    allow_borrow: bool,
    staging: (
        &mut [usize; MAX_HANDLE_ATTACHMENTS as usize],
        &mut [usize; MAX_HANDLE_ATTACHMENTS as usize],
        &mut [TransferMode; MAX_HANDLE_ATTACHMENTS as usize],
    ),
) -> Result<usize, KernelStatus> {
    let (source_slots, target_slots, modes) = staging;
    let scope = borrow_scope_for(invocation)?;
    let mut count = 0;
    for (target_slot, state) in target.slots.iter().enumerate() {
        let Slot::Reserved {
            capability,
            operation,
            mode,
            source_slot,
            source_generation,
            published: found_published,
            ..
        } = state
        else {
            continue;
        };
        if *operation != invocation {
            continue;
        }
        if *found_published != published {
            return if *found_published {
                Err(KernelStatus::AlreadyCompleted)
            } else {
                Err(KernelStatus::StalePermit)
            };
        }
        let peer_borrow = *mode == TransferMode::Borrow
            && *source_slot == u32::MAX
            && *source_generation == 0;
        if count == MAX_HANDLE_ATTACHMENTS as usize
            || (!peer_borrow && *source_slot as usize >= S)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if !peer_borrow && source_slots[..count].contains(&(*source_slot as usize)) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if !allow_borrow && *mode == TransferMode::Borrow {
            return Err(KernelStatus::StalePermit);
        }
        match mode {
            TransferMode::Borrow if capability.retention != Retention::Borrowed(scope) => {
                return Err(KernelStatus::StalePermit)
            }
            TransferMode::Move | TransferMode::Delegate | TransferMode::DelegateExact
                if capability.retention != Retention::Owned =>
            {
                return Err(KernelStatus::StalePermit)
            }
            _ => {}
        }
        if *mode == TransferMode::Move && !published {
            match source.slots[*source_slot as usize] {
                Slot::Escrowed {
                    generation,
                    capability: source_capability,
                    operation,
                } if generation == *source_generation
                    && operation == invocation
                    && source_capability.object == capability.object => {}
                _ => return Err(KernelStatus::StalePermit),
            }
        }
        source_slots[count] = if peer_borrow { usize::MAX } else { *source_slot as usize };
        target_slots[count] = target_slot;
        modes[count] = *mode;
        count += 1;
    }
    if count == 0 {
        return Err(KernelStatus::StalePermit);
    }
    let source_count = source
        .slots
        .iter()
        .filter(|slot| matches!(slot, Slot::Escrowed { operation, .. } if *operation == invocation))
        .count();
    let move_count = modes[..count]
        .iter()
        .filter(|mode| **mode == TransferMode::Move)
        .count();
    if (!published && source_count != move_count) || (published && source_count != 0) {
        return Err(KernelStatus::StalePermit);
    }
    Ok(count)
}

/// 已完成 shared 第一阶段线级解码后的 formal `cap_invoke` 机制分发。
///
/// 当前纵切只提交所有 handle type 共有的 meta operations；非 meta operation
/// 明确返回 UnsupportedOperation，不能落回旧的进程号消息路径。调用方把返回的
/// 四个 word 原样写入 a0..a3，其余寄存器保持不变。
#[cfg(feature = "c4-memory-import")]
pub(crate) fn validate_source_meta_request(request: CapInvokeRequest) -> Result<(), KernelStatus> {
    if !request.target.decode().is_some_and(|parts| parts.kind == HandleType::Source) {
        return Err(KernelStatus::WrongHandleType);
    }
    if !matches!(request.control.operation(), META_OPERATION_CLOSE | META_OPERATION_RESTRICT | META_OPERATION_DUPLICATE) {
        return Err(KernelStatus::UnsupportedOperation);
    }
    if request.control.mode() != shared::kernel_abi::InvokeMode::Blocking
        || request.control.inline_count() != 0 || request.control.attachment_count() != 0
        || request.deadline != shared::kernel_abi::AbsoluteDeadline::new(0, 0)
        || request.inline_words != [0, 0]
        || (request.control.operation() == META_OPERATION_CLOSE && request.descriptor != RawHandle::INVALID)
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(())
}

/// Native Source meta leaf. The caller supplies its original current Process table. Close is
/// mechanical; only operations creating or changing a grant consult the live Source use gate.
#[cfg(feature = "c4-memory-import")]
pub(crate) fn dispatch_source_meta<O: ObjectAccess, const N: usize>(
    table: &mut HandleTable<N>, objects: &mut O, request: CapInvokeRequest, now: Deadline,
) -> Result<TrapResultWords, KernelStatus> {
    validate_source_meta_request(request)?;
    let capability = *table.resolve(request.target, HandleType::Source, Rights::NONE)?;
    if request.control.operation() != META_OPERATION_CLOSE {
        capability.grant.permits(Rights::NONE, now, 0, objects.current_revocation(capability.object)?)
            .map_err(map_grant_use_error)?;
    }
    Ok(dispatch_cap_invoke(table, objects, request, now))
}

pub fn dispatch_cap_invoke<O: ObjectAccess, const N: usize>(
    table: &mut HandleTable<N>,
    objects: &mut O,
    request: CapInvokeRequest,
    now: Deadline,
) -> TrapResultWords {
    let result = match request.control.operation().0 {
        operation if operation == META_OPERATION_CLOSE.0 => table
            .close(request.target, objects)
            .map(|()| RawHandle::INVALID),
        operation
            if operation == META_OPERATION_RESTRICT.0
                || operation == META_OPERATION_DUPLICATE.0 =>
        {
            match reject_linear_authority_meta(table, request.target) {
                Err(status) => Err(status),
                Ok(()) => {
                    if operation == META_OPERATION_RESTRICT.0 {
                        read_grant_restriction(table, objects, request.descriptor, now)
                            .and_then(|requested| table.restrict(request.target, requested))
                            .map(|()| RawHandle::INVALID)
                    } else {
                        read_grant_restriction(table, objects, request.descriptor, now).and_then(
                            |requested| table.duplicate(request.target, requested, objects),
                        )
                    }
                }
            }
        }
        _ => match table.locate(request.target) {
            Ok(_) => Err(KernelStatus::UnsupportedOperation),
            Err(status) => Err(status),
        },
    };

    match result {
        Ok(handle) => TrapResultWords {
            words: [KernelStatus::Success as u64, handle.raw(), 0, 0],
        },
        Err(status) => TrapResultWords {
            words: [status as u64, 0, 0, 0],
        },
    }
}

/// 线性系统 authority 唯一所有权：Restrict/Duplicate 一律拒绝，不读取 restriction
/// buffer（无副作用）。无法定位 target 时交给原路径产生错误。
fn reject_linear_authority_meta<const N: usize>(
    table: &HandleTable<N>,
    target: RawHandle,
) -> Result<(), KernelStatus> {
    match table.locate(target) {
        Ok((_, capability)) if requires_typed_terminal(capability.object.kind) => {
            Err(KernelStatus::OperationDenied)
        }
        Ok(_) | Err(_) => Ok(()),
    }
}

fn read_grant_restriction<O: ObjectAccess, const N: usize>(
    table: &HandleTable<N>,
    objects: &O,
    descriptor: RawHandle,
    now: Deadline,
) -> Result<GrantBounds, KernelStatus> {
    let capability = *table.resolve(descriptor, HandleType::Buffer, BUFFER_READ)?;
    let current_revocation = objects.current_revocation(capability.object)?;
    capability
        .grant
        .permits(BUFFER_READ, now, 0, current_revocation)
        .map_err(map_grant_use_error)?;

    let mut bytes = [0u8; core::mem::size_of::<GrantRestriction>()];
    if objects.buffer_len(capability.object)? != bytes.len() {
        return Err(KernelStatus::InvalidDescriptor);
    }
    objects.read_buffer_exact(capability.object, &mut bytes)?;
    decode_grant_restriction(GrantRestriction::from_le_bytes(bytes))
}

fn map_narrow_error(error: NarrowError) -> KernelStatus {
    match error {
        NarrowError::ClockEpochMismatch => KernelStatus::ClockEpochMismatch,
        NarrowError::RightsEscalation
        | NarrowError::DeadlineExtension
        | NarrowError::BudgetIncrease
        | NarrowError::DelegationDepthIncrease
        | NarrowError::DelegationExhausted => KernelStatus::OperationDenied,
    }
}

pub(crate) fn map_grant_use_error(error: GrantUseError) -> KernelStatus {
    match error {
        GrantUseError::ClockEpochMismatch => KernelStatus::ClockEpochMismatch,
        GrantUseError::DeadlineExceeded => KernelStatus::DeadlineExceeded,
        GrantUseError::RightsDenied | GrantUseError::BudgetExceeded | GrantUseError::Revoked => {
            KernelStatus::OperationDenied
        }
    }
}

/// Handle 类型与 generation 非零的统一引用校验。
///
/// `ObjectRef::new` 构造上拒绝 `generation == 0`，因此对一切合法构造的
/// 内部对象（含 sealed 对象）该检查不可能因 generation 失败。
pub(crate) fn validate_ref(object: ObjectRef, expected: HandleType) -> Result<(), KernelStatus> {
    if object.generation == 0 {
        return Err(KernelStatus::InvalidHandle);
    }
    if object.kind != expected {
        return Err(KernelStatus::WrongHandleType);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;
    use security::{Deadline, RevocationStamp};
    use shared::kernel_abi::{CapInvokeControl, InvokeMode};

    const READ: Rights = Rights::from_bits(1);
    const WRITE: Rights = Rights::from_bits(2);

    #[test]
    fn consuming_buffer_move_consumes_sender_and_confines_receiver_to_invocation() {
        let object = ObjectRef::new(HandleType::Buffer, 7, 1).unwrap();
        let invocation = ObjectRef::new(HandleType::Invocation, 5, 1).unwrap();
        let mut source = HandleTable::<4>::new();
        let mut target = HandleTable::<4>::new();
        let mut objects = FakeObjects::new();
        let grant = GrantCeiling::new(GrantBounds::new(BUFFER_READ_WRITE, Deadline::new(100, 1), 1, 0),
            RevocationStamp::new(11, 9));
        let original = source.issue(object, grant).unwrap();
        let request = TransferRequest { source: original, mode: TransferMode::Move, requested: grant.bounds };
        prepare_request_attachments(&mut source, &mut target, &[request], invocation, &mut objects, Deadline::new(1, 1)).unwrap();
        // Pre-publication abort restores the exact source generation and leaves no receiver.
        abort_request_attachments(&mut source, &mut target, invocation, &mut objects).unwrap();
        assert_eq!(source.resolve(original, HandleType::Buffer, BUFFER_READ_WRITE).unwrap().object, object);
        prepare_request_attachments(&mut source, &mut target, &[request], invocation, &mut objects, Deadline::new(1, 1)).unwrap();
        publish_request_attachments(&mut source, &mut target, invocation).unwrap();
        assert!(source.resolve(original, HandleType::Buffer, BUFFER_READ).is_err());
        let (handle, rights) = consumed_buffer_request_attachment(&target, invocation, object).unwrap();
        assert_eq!(rights, BUFFER_READ_WRITE);
        confine_consumed_buffer_request(&mut target, invocation, object);
        let mut handles = [RawHandle::INVALID; 4];
        assert_eq!(commit_request_attachment_delivery(&mut target, invocation, &mut handles), Ok(1));
        assert_eq!(handles[0], handle);
        let cap = *target.resolve(handle, HandleType::Buffer, BUFFER_READ_WRITE).unwrap();
        assert_eq!(cap.borrowed_invocation(), Ok(Some(invocation)));
        let transfer = TransferRequest { source: handle, ..request };
        assert_eq!(prepare_request_attachments(&mut target, &mut source, &[transfer],
            ObjectRef::new(HandleType::Invocation, 6, 1).unwrap(), &mut objects, Deadline::new(1, 1)), Err(KernelStatus::OperationDenied));
        assert_eq!(release_request_attachments(&mut target, invocation, &mut objects), Ok(1));
        assert!(target.resolve(handle, HandleType::Buffer, BUFFER_READ).is_err());
        assert!(source.resolve(original, HandleType::Buffer, BUFFER_READ).is_err());
    }

    #[test]
    fn byte_channel_pair_issue_is_atomic() {
        let source = object(HandleType::ByteSource, 3, 2);
        let sink = object(HandleType::ByteSink, 3, 2);
        let grant_value = grant(READ, 0);
        let mut one_slot = HandleTable::<1>::new();
        let before = one_slot.snapshot_id();
        assert_eq!(one_slot.preflight_issue_byte_channel_pair(),
            Err(KernelStatus::HandleTableFull));
        assert_eq!(one_slot.issue_byte_channel_pair(source, grant_value, sink, grant_value),
            Err(KernelStatus::HandleTableFull));
        assert_eq!(one_slot.snapshot_id(), before);

        let mut table = HandleTable::<2>::new();
        table.slots[1] = Slot::Vacant { next_generation: RawHandle::GENERATION_MASK as u32 + 1 };
        let before = table.snapshot_id();
        assert_eq!(table.preflight_issue_byte_channel_pair(),
            Err(KernelStatus::ResourceExhausted));
        assert_eq!(table.issue_byte_channel_pair(source, grant_value, sink, grant_value),
            Err(KernelStatus::ResourceExhausted));
        assert_eq!(table.snapshot_id(), before);
        assert_eq!(table.issue_byte_channel_pair(source,
            grant_value, object(HandleType::ByteSink, 4, 2), grant_value),
            Err(KernelStatus::InvalidDescriptor));
        assert_eq!(table.snapshot_id(), before);

        table.slots[1] = Slot::Vacant { next_generation: 1 };
        let predicted = table.preflight_issue_byte_channel_pair().unwrap();
        let (source_handle, sink_handle) = table
            .issue_byte_channel_pair(source, grant_value, sink, grant_value).unwrap();
        assert_eq!((source_handle, sink_handle), predicted);
        assert_eq!(table.resolve(source_handle, HandleType::ByteSource, READ).unwrap().object, source);
        assert_eq!(table.resolve(sink_handle, HandleType::ByteSink, READ).unwrap().object, sink);
    }

    #[test]
    fn reclaim_lookup_ignores_ordinary_observers_and_rejects_corrupt_facets() {
        let process = object(HandleType::Process, 4, 7);
        let canonical = process_reclaim_coordinator_grant();
        let mut table = HandleTable::<4>::new();
        for _ in 0..2 { table.issue(process, grant(Rights::NONE, 0)).unwrap(); }
        assert_eq!(table.unique_process_reclaim_coordinator_for_object(process), Ok(None));
        let handle = table.issue(process, canonical).unwrap();
        let original = table.slots;
        for case in 0..7 {
            table.slots = original;
            let Slot::Occupied { capability, .. } =
                &mut table.slots[handle.decode().unwrap().slot as usize] else { unreachable!() };
            match case {
                0 => capability.grant.bounds.rights = Rights::from_bits(
                    canonical.bounds.rights.bits() | READ.bits()),
                1 => capability.grant.bounds.deadline = Deadline::new(1, 3),
                2 => capability.grant.bounds.operation_budget_ceiling = 1,
                3 => capability.grant.bounds.delegation_depth = 1,
                4 => capability.grant.revocation = RevocationStamp::new(1, 3),
                5 => capability.retention = Retention::Borrowed(BorrowScopeId::new(1).unwrap()),
                6 => { table.issue(process, canonical).unwrap(); }
                _ => unreachable!(),
            }
            let before = table.snapshot_id();
            assert_eq!(table.unique_process_reclaim_coordinator_for_object(process),
                Err(KernelStatus::StalePermit));
            assert_eq!(table.snapshot_id(), before);
        }
        table.slots = original;
        table.issue(process, grant(Rights::NONE, 0)).unwrap();
        let before = table.snapshot_id();
        assert_eq!(table.unique_process_reclaim_coordinator_for_object(process), Ok(Some(handle)));
        assert_eq!(table.snapshot_id(), before);
    }

    struct FakeObjects {
        revocation: RevocationStamp,
        buffer_object: Option<ObjectRef>,
        buffer_bytes: [u8; MAX_INVOCATION_DESCRIPTOR_BYTES as usize],
        buffer_len: usize,
        fail_retain: Option<ObjectRef>,
        retains: usize,
        releases: usize,
        last_release: Option<ObjectRef>,
        reads: Cell<usize>,
    }

    impl FakeObjects {
        fn new() -> Self {
            Self {
                revocation: RevocationStamp::new(11, 9),
                buffer_object: None,
                buffer_bytes: [0; MAX_INVOCATION_DESCRIPTOR_BYTES as usize],
                buffer_len: 0,
                fail_retain: None,
                retains: 0,
                releases: 0,
                last_release: None,
                reads: Cell::new(0),
            }
        }

        fn with_buffer(object: ObjectRef, restriction: GrantRestriction) -> Self {
            let mut buffer_bytes = [0; MAX_INVOCATION_DESCRIPTOR_BYTES as usize];
            buffer_bytes[..GrantRestriction::BYTE_LEN].copy_from_slice(&restriction.to_le_bytes());
            Self {
                buffer_object: Some(object),
                buffer_bytes,
                buffer_len: GrantRestriction::BYTE_LEN,
                ..Self::new()
            }
        }

        fn with_descriptor(
            object: ObjectRef,
            words: &[u64],
            attachments: &[HandleAttachment],
        ) -> Self {
            let mut buffer_bytes = [0; MAX_INVOCATION_DESCRIPTOR_BYTES as usize];
            let words_offset = if words.is_empty() {
                0
            } else {
                InvocationDescriptorHeader::BYTE_LEN
            };
            let after_words = InvocationDescriptorHeader::BYTE_LEN + words.len() * 8;
            let attachments_offset = if attachments.is_empty() {
                0
            } else {
                after_words
            };
            let total = after_words + attachments.len() * HandleAttachment::BYTE_LEN;
            let header = InvocationDescriptorHeader {
                abi_revision: shared::kernel_abi::KERNEL_ABI_REVISION,
                header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
                flags: 0,
                word_count: words.len() as u16,
                attachment_count: attachments.len() as u16,
                words_offset: words_offset as u32,
                attachments_offset: attachments_offset as u32,
                total_bytes: total as u32,
                context_handle_low: 0,
                context_handle_high: 0,
            };
            buffer_bytes[..InvocationDescriptorHeader::BYTE_LEN]
                .copy_from_slice(&header.to_le_bytes());
            for (index, word) in words.iter().enumerate() {
                let offset = words_offset + index * 8;
                buffer_bytes[offset..offset + 8].copy_from_slice(&word.to_le_bytes());
            }
            for (index, attachment) in attachments.iter().enumerate() {
                let offset = attachments_offset + index * HandleAttachment::BYTE_LEN;
                buffer_bytes[offset..offset + HandleAttachment::BYTE_LEN]
                    .copy_from_slice(&attachment.to_le_bytes());
            }
            Self {
                buffer_object: Some(object),
                buffer_bytes,
                buffer_len: total,
                ..Self::new()
            }
        }
    }

    impl ObjectAccess for FakeObjects {
        fn current_revocation(&self, _object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
            Ok(self.revocation)
        }

        fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
            if self.buffer_object == Some(object) {
                Ok(self.buffer_len)
            } else {
                Err(KernelStatus::ProviderDead)
            }
        }

        fn read_buffer_exact(
            &self,
            object: ObjectRef,
            output: &mut [u8],
        ) -> Result<(), KernelStatus> {
            if self.buffer_object != Some(object) {
                return Err(KernelStatus::ProviderDead);
            }
            if output.len() > self.buffer_len {
                return Err(KernelStatus::InvalidDescriptor);
            }
            output.copy_from_slice(&self.buffer_bytes[..output.len()]);
            self.reads.set(self.reads.get() + 1);
            Ok(())
        }

        fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
            if self.fail_retain == Some(object) {
                return Err(KernelStatus::ProviderDead);
            }
            self.retains += 1;
            Ok(())
        }

        fn release(&mut self, object: ObjectRef) {
            self.releases += 1;
            self.last_release = Some(object);
        }
    }

    fn grant(rights: Rights, depth: u8) -> GrantCeiling {
        GrantCeiling::new(
            GrantBounds::new(rights, Deadline::new(100, 3), 64, depth),
            RevocationStamp::new(11, 9),
        )
    }

    fn bounds(rights: Rights, depth: u8) -> GrantBounds {
        GrantBounds::new(rights, Deadline::new(90, 3), 32, depth)
    }

    fn object(kind: HandleType, slot: u32, generation: u32) -> ObjectRef {
        ObjectRef::new(kind, slot, generation).unwrap()
    }

    fn ordinary_namespace_capability() -> Capability {
        Capability {
            object: object(HandleType::Namespace, 18, 2),
            grant: GrantCeiling::new(
                GrantBounds::new(
                    Rights::from_bits(shared::namespace::RIGHT_READ),
                    Deadline::new(90, 3),
                    1,
                    0,
                ),
                RevocationStamp::new(11, 9),
            ),
            retention: Retention::Owned,
            mobility: Mobility::Movable,
        }
    }

    fn ordinary_start_pair_provider(
        invocation: ObjectRef,
        permit: ObjectRef,
    ) -> HandleTable<4> {
        let permit_capability = Capability {
            object: permit,
            grant: GrantCeiling::new(
                GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0),
                RevocationStamp::new(0, 0),
            ),
            retention: Retention::Owned,
            mobility: Mobility::Movable,
        };
        let mut provider = HandleTable::new();
        provider.slots[0] = Slot::Retired;
        provider.slots[1] = Slot::Retired;
        provider.slots[2] = Slot::Reserved {
            generation: 9,
            capability: permit_capability,
            operation: invocation,
            mode: TransferMode::Move,
            source_slot: 5,
            source_generation: 8,
            published: true,
        };
        provider.slots[3] = Slot::Reserved {
            generation: 12,
            capability: ordinary_namespace_capability(),
            operation: invocation,
            mode: TransferMode::Move,
            source_slot: 6,
            source_generation: 4,
            published: true,
        };
        provider
    }

    #[cfg(feature = "c4-memory-import")]
    fn source_producer() -> SourceProducerKey {
        SourceProducerKey {
            boot_generation: 3,
            control: object(HandleType::MemoryControl, 0, 7),
            control_epoch: 11,
            process: object(HandleType::Process, 1, 13),
            lifecycle_epoch: 17,
            operation_id: 19,
        }
    }

    // Actual Source and original table Move reservations. The Invocation selector is a
    // fixture here; ipc_core tests separately exercise genuinely received/prepared Replies.
    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn source_result_move_rejects_escrow_and_reservation_link_drift_without_effect() {
        for case in 0..8 {
            let mut source = HandleTable::<2>::new();
            let mut target = HandleTable::<2>::new();
            let mut objects = crate::objects::ObjectAuthority::<2, 480>::new();
            let (id, raw) = crate::objects::sealed_source_reply_fixture(&mut objects, &mut source);
            let expected = *source.resolve(raw, HandleType::Source, Rights::NONE).unwrap();
            let observation = objects.source_observation(id).unwrap();
            let invocation = object(HandleType::Invocation, 30, 1);
            let other = object(HandleType::Invocation, 31, 1);
            let before = (source.snapshot_id(), target.snapshot_id());
            let request = TransferRequest { source: raw, mode: TransferMode::Move,
                requested: GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0) };
            assert_eq!(prepare_result_attachments(&mut source, &mut target, &[request],
                invocation, &mut objects, Deadline::new(1, 1)), Ok(1));
            preflight_exact_result_move(&source, &target, invocation, raw, expected).unwrap();
            let source_slot = raw.decode().unwrap().slot as usize;
            let target_slot = target.slots.iter().position(|state|
                matches!(state, Slot::Reserved { operation, .. } if *operation == invocation)).unwrap();
            let original_source = source.slots[source_slot];
            let original_target = target.slots[target_slot];
            if case == 0 || case == 6 {
                let Slot::Escrowed { operation, capability, .. } = &mut source.slots[source_slot]
                    else { panic!("actual Source escrow"); };
                if case == 0 { *operation = other; }
                else { capability.grant.revocation.epoch += 1; }
            } else {
                let Slot::Reserved { operation, source_slot, source_generation, published,
                    mode, capability, .. } = &mut target.slots[target_slot]
                    else { panic!("actual caller reservation"); };
                match case {
                    1 => *operation = other,
                    2 => *source_slot += 1,
                    3 => *source_generation += 1,
                    4 => *published = true,
                    5 => *mode = TransferMode::Delegate,
                    7 => capability.grant.revocation.epoch += 1,
                    _ => unreachable!(),
                }
            }
            let drift = (source.snapshot_id(), target.snapshot_id());
            let rejection = if case == 4 { KernelStatus::AlreadyCompleted }
                else { KernelStatus::StalePermit };
            assert_eq!(preflight_exact_result_move(&source, &target, invocation, raw, expected),
                Err(rejection), "Source reservation boundary {case}");
            assert_eq!((source.snapshot_id(), target.snapshot_id()), drift);
            assert_eq!(objects.source_observation(id).unwrap(), observation);
            source.slots[source_slot] = original_source;
            target.slots[target_slot] = original_target;
            assert_eq!(abort_result_attachments(&mut source, &mut target, invocation, &mut objects), Ok(1));
            assert_eq!((source.snapshot_id(), target.snapshot_id()), before);
            assert_eq!(*source.resolve(raw, HandleType::Source, Rights::NONE).unwrap(), expected);
            assert_eq!(target.pending(), 0);
            source.close(raw, &mut objects).unwrap();
            // The original cache keeper still owns its reference after the local Move lease drains.
            assert_eq!(objects.source_observation(id).unwrap(), observation);
            assert_eq!(objects.next_source_closure(), None);
            let keeper = objects.source_creation(id).unwrap().keeper;
            // Release only the fixture keeper to expose any leaked Move reference; no death/ACK claim.
            assert!(objects.close_source_keeper(keeper));
            assert_eq!(objects.source_observation(id), Err(KernelStatus::WrongState));
            assert_eq!(objects.next_source_closure(), Some(id));
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn source_producer_reserves_capacity_without_a_capability_and_aborts_exactly() {
        let mut table = HandleTable::<1>::new();
        table.slots[0] = Slot::Vacant { next_generation: 5 };
        let before = table.snapshot_id();
        let token = table.reserve_source_handle(source_producer()).unwrap();
        assert_eq!(token.producer(), source_producer());
        assert_eq!(table.validate_source_handle_reservation(&token), Ok(()));
        assert_ne!(table.snapshot_id(), before);
        assert_eq!(
            (table.occupied(), table.available(), table.pending()),
            (0, 0, 1)
        );
        assert!(table.has_unpublished_staging());
        assert!(!table.is_quiescent());
        let mut attachments = [None; 1];
        assert_eq!(table.snapshot_attachments(&mut attachments), 0);
        assert_eq!(attachments, [None]);
        let guessed = RawHandle::new(0, 5, HandleType::Buffer).unwrap();
        assert_eq!(
            table.resolve(guessed, HandleType::Buffer, READ),
            Err(KernelStatus::InvalidHandle)
        );
        assert_eq!(
            table.consume_without_release(guessed),
            Err(KernelStatus::InvalidHandle)
        );
        assert!(matches!(
            table.occupied_capability_at_slot(0, HandleType::Buffer, READ),
            Err(KernelStatus::OperationDenied)
        ));
        let staged = table.snapshot_id();
        assert!(matches!(
            table.reserve_source_handle(source_producer()),
            Err(KernelStatus::OperationDenied)
        ));
        assert_eq!(
            table.issue(object(HandleType::Buffer, 1, 1), grant(READ, 0)),
            Err(KernelStatus::HandleTableFull)
        );
        let mut plan = [None; 1];
        assert_eq!(
            table.prepare_final_close_plan(&mut plan),
            Err(KernelStatus::StalePermit)
        );
        let mut objects = FakeObjects::new();
        assert_eq!(
            table.close_all(&mut objects),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(objects.releases, 0);
        assert_eq!(table.snapshot_id(), staged);
        table.cancel_source_handle_reservation(token);
        assert_eq!(table.snapshot_id(), before);
        assert!(table.is_quiescent());
        assert_eq!(
            table
                .issue(object(HandleType::Buffer, 1, 1), grant(READ, 0))
                .unwrap()
                .decode()
                .unwrap()
                .generation,
            5
        );
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn source_reservation_snapshot_and_token_bind_every_incarnation_field() {
        let key = source_producer();
        let mut original = HandleTable::<1>::new();
        let token = original.reserve_source_handle(key).unwrap();
        let snapshot = original.snapshot_id();
        for changed in [
            SourceProducerKey {
                boot_generation: 4,
                ..key
            },
            SourceProducerKey {
                control: object(HandleType::MemoryControl, 0, 8),
                ..key
            },
            SourceProducerKey {
                control_epoch: 12,
                ..key
            },
            SourceProducerKey {
                process: object(HandleType::Process, 1, 14),
                ..key
            },
            SourceProducerKey {
                lifecycle_epoch: 18,
                ..key
            },
            SourceProducerKey {
                operation_id: 20,
                ..key
            },
        ] {
            let mut other = HandleTable::<1>::new();
            let other_token = other.reserve_source_handle(changed).unwrap();
            assert_ne!(other.snapshot_id(), snapshot);
            assert_eq!(
                other.validate_source_handle_reservation(&token),
                Err(KernelStatus::StalePermit)
            );
            assert_eq!(
                original.validate_source_handle_reservation(&other_token),
                Err(KernelStatus::StalePermit)
            );
            other.cancel_source_handle_reservation(other_token);
        }
        original.cancel_source_handle_reservation(token);
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn malformed_source_producer_cannot_reserve_or_change_a_table() {
        let key = source_producer();
        let mut table = HandleTable::<1>::new();
        let before = table.snapshot_id();
        for malformed in [
            SourceProducerKey {
                boot_generation: 0,
                ..key
            },
            SourceProducerKey {
                control: object(HandleType::Buffer, 0, 7),
                ..key
            },
            SourceProducerKey {
                control_epoch: 0,
                ..key
            },
            SourceProducerKey {
                process: object(HandleType::Buffer, 1, 13),
                ..key
            },
            SourceProducerKey {
                lifecycle_epoch: 0,
                ..key
            },
            SourceProducerKey {
                operation_id: 0,
                ..key
            },
        ] {
            assert!(matches!(
                table.reserve_source_handle(malformed),
                Err(KernelStatus::InvalidDescriptor)
            ));
            assert_eq!(table.snapshot_id(), before);
        }
    }

    #[test]
    fn final_close_plan_advances_occupied_generation_and_retires_maximum() {
        let mut table: HandleTable<1> = HandleTable::new();
        let handle = table
            .issue(object(HandleType::Buffer, 1, 1), grant(READ, 0))
            .unwrap();
        let mut plan = [None; 1];
        let (snapshot, count) = table.prepare_final_close_plan(&mut plan).unwrap();
        table
            .validate_final_close_plan(snapshot, &plan, count)
            .unwrap();
        assert_eq!(
            table.commit_final_close(plan[0].unwrap()),
            object(HandleType::Buffer, 1, 1)
        );
        let replacement = table
            .issue(object(HandleType::Buffer, 2, 1), grant(READ, 0))
            .unwrap();
        assert_eq!(
            replacement.decode().unwrap().generation,
            handle.decode().unwrap().generation + 1
        );

        table.slots[0] = Slot::Occupied {
            generation: RawHandle::GENERATION_MASK as u32,
            capability: Capability {
                object: object(HandleType::Buffer, 3, 1),
                grant: grant(READ, 0),
                retention: Retention::Owned,
                mobility: Mobility::Movable,
            },
        };
        let (snapshot, count) = table.prepare_final_close_plan(&mut plan).unwrap();
        table
            .validate_final_close_plan(snapshot, &plan, count)
            .unwrap();
        table.commit_final_close(plan[0].unwrap());
        assert!(matches!(table.slots[0], Slot::Retired));
    }

    #[test]
    fn final_close_plan_preserves_published_reservation_generation() {
        let mut table: HandleTable<1> = HandleTable::new();
        table.slots[0] = Slot::Reserved {
            generation: 7,
            capability: Capability {
                object: object(HandleType::Buffer, 3, 1),
                grant: grant(READ, 0),
                retention: Retention::Owned,
                mobility: Mobility::Movable,
            },
            operation: object(HandleType::Invocation, 9, 1),
            mode: TransferMode::Move,
            source_slot: 0,
            source_generation: 1,
            published: true,
        };
        let mut plan = [None; 1];
        let (snapshot, count) = table.prepare_final_close_plan(&mut plan).unwrap();
        table
            .validate_final_close_plan(snapshot, &plan, count)
            .unwrap();
        table.commit_final_close(plan[0].unwrap());
        assert!(matches!(
            table.slots[0],
            Slot::Vacant { next_generation: 7 }
        ));
    }

    fn meta_request(
        operation: shared::kernel_abi::OperationId,
        target: RawHandle,
        descriptor: RawHandle,
    ) -> CapInvokeRequest {
        CapInvokeRequest {
            target,
            control: CapInvokeControl::new(operation, InvokeMode::Blocking, 0, 0).unwrap(),
            deadline: shared::kernel_abi::AbsoluteDeadline::new(0, 0),
            inline_words: [0; 2],
            descriptor,
        }
    }

    fn launch_operation(slot: u32, generation: u32) -> ObjectRef {
        object(HandleType::StartPermit, slot, generation)
    }

    #[test]
    fn raw_value_is_scoped_to_one_process_table() {
        let mut a: HandleTable<2> = HandleTable::new();
        let mut b: HandleTable<2> = HandleTable::new();
        let handle = a
            .issue(object(HandleType::File, 7, 1), grant(READ, 0))
            .unwrap();
        assert_eq!(
            b.resolve(handle, HandleType::File, READ),
            Err(KernelStatus::InvalidHandle)
        );
        let local = b
            .issue(object(HandleType::File, 99, 1), grant(READ, 0))
            .unwrap();
        assert_eq!(local.raw(), handle.raw());
        assert_eq!(
            b.resolve(handle, HandleType::File, READ)
                .unwrap()
                .object
                .slot,
            99
        );
    }

    #[test]
    fn close_advances_generation_and_blocks_aba() {
        let mut table: HandleTable<1> = HandleTable::new();
        let mut objects = FakeObjects::new();
        let old = table
            .issue(object(HandleType::Process, 1, 1), grant(READ, 0))
            .unwrap();
        table.close(old, &mut objects).unwrap();
        let new = table
            .issue(object(HandleType::Process, 2, 1), grant(READ, 0))
            .unwrap();
        assert_ne!(old.raw(), new.raw());
        assert_eq!(
            table.resolve(old, HandleType::Process, READ),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn spent_reply_raw_stays_stale_when_cross_table_move_reserves_its_next_generation() {
        let mut source: HandleTable<1> = HandleTable::new();
        let mut target: HandleTable<1> = HandleTable::new();
        let mut objects = FakeObjects::new();
        // Obtain and spend the original visible generation through the real table APIs.
        let old_reply = target
            .issue(object(HandleType::Reply, 7, 1), grant(READ, 0))
            .unwrap();
        target.close(old_reply, &mut objects).unwrap();
        let old = old_reply.decode().unwrap();
        let moved_object = object(HandleType::File, 8, 1);
        let moved = source.issue(moved_object, grant(READ, 1)).unwrap();
        let invocation = object(HandleType::Invocation, 30, 1);
        let requests = [TransferRequest {
            source: moved,
            mode: TransferMode::Move,
            requested: bounds(READ, 1),
        }];
        assert_eq!(
            prepare_request_attachments(
                &mut source,
                &mut target,
                &requests,
                invocation,
                &mut objects,
                Deadline::new(50, 3)
            ),
            Ok(1)
        );
        let next_raw = RawHandle::new(old.slot, old.generation + 1, HandleType::File).unwrap();
        let next_wrong_kind = RawHandle::new(old.slot, old.generation + 1, HandleType::Reply).unwrap();
        let future_raw = RawHandle::new(old.slot, old.generation + 2, HandleType::File).unwrap();
        // Both actual unpublished and FIFO-published reservation states remain invisible.
        for publish in [false, true] {
            if publish {
                assert_eq!(
                    publish_request_attachments(&mut source, &mut target, invocation),
                    Ok(1)
                );
            }
            let snapshots = (source.snapshot_id(), target.snapshot_id());
            let releases = objects.releases;
            assert_eq!(
                target.resolve(old_reply, HandleType::Reply, Rights::NONE),
                Err(KernelStatus::StaleHandle)
            );
            assert_eq!(
                target.close(old_reply, &mut objects),
                Err(KernelStatus::StaleHandle)
            );
            assert_eq!(
                target.resolve(next_raw, HandleType::File, READ),
                Err(KernelStatus::InvalidHandle)
            );
            assert_eq!(
                target.resolve(next_wrong_kind, HandleType::Reply, Rights::NONE),
                Err(KernelStatus::InvalidHandle)
            );
            assert_eq!(
                target.resolve(future_raw, HandleType::File, READ),
                Err(KernelStatus::InvalidHandle)
            );
            assert_eq!(
                target.close(next_raw, &mut objects),
                Err(KernelStatus::InvalidHandle)
            );
            assert_eq!((source.snapshot_id(), target.snapshot_id()), snapshots);
            assert_eq!(objects.releases, releases);
            assert_eq!(target.pending(), 1);
            assert_eq!(target.occupied(), 0);
        }
        // The original reservation still delivers once and spends no extra generation.
        let mut delivered = [RawHandle::INVALID; 1];
        assert_eq!(
            deliver_request_attachments(
                &mut target,
                invocation,
                &mut delivered,
                &objects,
                Deadline::new(60, 3)
            ),
            Ok(1)
        );
        assert_eq!(delivered, [next_raw]);
        assert_eq!(
            target
                .resolve(next_raw, HandleType::File, READ)
                .unwrap()
                .object,
            moved_object
        );
        let delivered_snapshot = target.snapshot_id();
        assert_eq!(
            target.close(old_reply, &mut objects),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(target.snapshot_id(), delivered_snapshot);
        target.close(next_raw, &mut objects).unwrap();
        assert_eq!(objects.retains, 0);
        assert_eq!(
            objects.releases, 2,
            "only original Reply and delivered File observations released"
        );
    }

    #[test]
    fn sealed_slot_resolution_observes_exact_endpoint_generation_after_reuse() {
        let mut table: HandleTable<1> = HandleTable::new();
        let mut objects = FakeObjects::new();
        let initial_object = object(HandleType::Endpoint, 7, 1);
        let initial = table.issue(initial_object, grant(READ, 0)).unwrap();
        assert_eq!(
            table
                .occupied_capability_at_slot(0, HandleType::Endpoint, READ)
                .unwrap()
                .object,
            initial_object
        );

        table.close(initial, &mut objects).unwrap();
        let replacement_object = object(HandleType::Endpoint, 8, 1);
        table.issue(replacement_object, grant(READ, 0)).unwrap();
        let current = table
            .occupied_capability_at_slot(0, HandleType::Endpoint, READ)
            .unwrap();
        assert_eq!(current.object, replacement_object);
        assert_ne!(current.object, initial_object);
    }

    #[test]
    fn table_snapshot_tracks_exact_authority_state_and_transaction_rollback() {
        let mut source: HandleTable<2> = HandleTable::new();
        let mut target: HandleTable<2> = HandleTable::new();
        let mut objects = FakeObjects::new();
        let moved = source
            .issue(object(HandleType::File, 7, 1), grant(READ, 1))
            .unwrap();
        let source_before = source.snapshot_id();
        let target_before = target.snapshot_id();
        let invocation = object(HandleType::Invocation, 30, 1);
        let request = [TransferRequest {
            source: moved,
            mode: TransferMode::Move,
            requested: bounds(READ, 0),
        }];

        prepare_request_attachments(
            &mut source,
            &mut target,
            &request,
            invocation,
            &mut objects,
            Deadline::new(50, 3),
        )
        .unwrap();
        assert_ne!(source.snapshot_id(), source_before);
        assert_ne!(target.snapshot_id(), target_before);

        abort_request_attachments(&mut source, &mut target, invocation, &mut objects).unwrap();
        assert_eq!(source.snapshot_id(), source_before);
        assert_eq!(target.snapshot_id(), target_before);

        source.restrict(moved, bounds(READ, 0)).unwrap();
        assert_ne!(source.snapshot_id(), source_before);
        let restricted = source.snapshot_id();
        source.close(moved, &mut objects).unwrap();
        assert_ne!(source.snapshot_id(), restricted);
    }

    #[test]
    fn type_tag_cannot_confuse_the_occupied_object() {
        let mut table: HandleTable<1> = HandleTable::new();
        let handle = table
            .issue(object(HandleType::Thread, 1, 1), grant(READ, 0))
            .unwrap();
        let parts = handle.decode().unwrap();
        let forged = RawHandle::new(parts.slot, parts.generation, HandleType::Process).unwrap();
        assert_eq!(
            table.resolve(forged, HandleType::Process, READ),
            Err(KernelStatus::WrongHandleType)
        );
    }

    #[test]
    fn restrict_and_duplicate_never_expand_rights() {
        let mut table: HandleTable<3> = HandleTable::new();
        let mut objects = FakeObjects::new();
        let handle = table
            .issue(
                object(HandleType::Endpoint, 1, 1),
                grant(Rights::from_bits(READ.bits() | WRITE.bits()), 2),
            )
            .unwrap();
        assert_eq!(
            table.duplicate(
                handle,
                bounds(Rights::from_bits(READ.bits() | WRITE.bits() | 4), 1),
                &mut objects,
            ),
            Err(KernelStatus::OperationDenied)
        );
        let duplicate = table
            .duplicate(handle, bounds(READ, 1), &mut objects)
            .unwrap();
        assert_eq!(objects.retains, 1);
        assert!(table.resolve(duplicate, HandleType::Endpoint, READ).is_ok());
        assert_eq!(
            table.resolve(duplicate, HandleType::Endpoint, WRITE),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn wire_restrictions_preserve_operation_budget_ceiling() {
        let source = RawHandle::new(2, 3, HandleType::Endpoint).unwrap();
        let transfer = TransferRequest::from_wire(HandleAttachment {
            handle: source,
            rights: READ.bits(),
            deadline_ticks: 80,
            operation_budget_ceiling: 23,
            deadline_epoch: 3,
            transfer_mode: TransferMode::Delegate as u8,
            delegation_depth: 1,
            reserved: 0,
        })
        .unwrap();
        assert_eq!(transfer.source, source);
        assert_eq!(transfer.mode, TransferMode::Delegate);
        assert_eq!(transfer.requested.operation_budget_ceiling, 23);

        let restriction = decode_grant_restriction(GrantRestriction {
            rights: WRITE.bits(),
            deadline_ticks: 70,
            operation_budget_ceiling: 19,
            deadline_epoch: 3,
            delegation_depth: 0,
            reserved: [0; 3],
        })
        .unwrap();
        assert_eq!(restriction.rights, WRITE);
        assert_eq!(restriction.operation_budget_ceiling, 19);
        assert_eq!(restriction.deadline, Deadline::new(70, 3));
    }

    #[test]
    fn invocation_descriptor_is_copied_once_into_kernel_owned_records() {
        let mut table: HandleTable<1> = HandleTable::new();
        let descriptor_object = object(HandleType::Buffer, 90, 1);
        let descriptor = table
            .issue(descriptor_object, grant(BUFFER_READ, 0))
            .unwrap();
        let attachments = [
            HandleAttachment {
                handle: RawHandle::new(2, 3, HandleType::File).unwrap(),
                rights: READ.bits(),
                deadline_ticks: 80,
                operation_budget_ceiling: 23,
                deadline_epoch: 3,
                transfer_mode: TransferMode::Move as u8,
                delegation_depth: 0,
                reserved: 0,
            },
            HandleAttachment {
                handle: RawHandle::new(4, 5, HandleType::Directory).unwrap(),
                rights: READ.bits(),
                deadline_ticks: 70,
                operation_budget_ceiling: 19,
                deadline_epoch: 3,
                transfer_mode: TransferMode::Delegate as u8,
                delegation_depth: 1,
                reserved: 0,
            },
        ];
        let objects =
            FakeObjects::with_descriptor(descriptor_object, &[0x1122, 0x3344], &attachments);

        let parsed = read_invocation_descriptor(
            &table,
            &objects,
            descriptor,
            attachments.len() as u8,
            Deadline::new(50, 3),
        )
        .unwrap();

        assert_eq!(objects.reads.get(), 1);
        assert_eq!(parsed.delegation_parent(), None);
        assert_eq!(parsed.words(), &[0x1122, 0x3344]);
        assert_eq!(parsed.attachments().len(), 2);
        assert_eq!(parsed.attachments()[0].source, attachments[0].handle);
        assert_eq!(parsed.attachments()[0].mode, TransferMode::Move);
        assert_eq!(parsed.attachments()[1].source, attachments[1].handle);
        assert_eq!(parsed.attachments()[1].mode, TransferMode::Delegate);
        assert_eq!(
            parsed.attachments()[1].requested.operation_budget_ceiling,
            19
        );
    }

    #[test]
    fn invocation_descriptor_preserves_typed_delegation_parent_without_transferring_it() {
        let mut table: HandleTable<1> = HandleTable::new();
        let descriptor_object = object(HandleType::Buffer, 90, 1);
        let descriptor = table
            .issue(descriptor_object, grant(BUFFER_READ, 0))
            .unwrap();
        let parent = RawHandle::new(7, 9, HandleType::Reply).unwrap();
        let mut objects = FakeObjects::with_descriptor(descriptor_object, &[], &[]);
        objects.buffer_bytes[6..8]
            .copy_from_slice(&shared::kernel_abi::INVOCATION_DESCRIPTOR_DELEGATED.to_le_bytes());
        objects.buffer_bytes[24..32].copy_from_slice(&parent.raw().to_le_bytes());

        let parsed =
            read_invocation_descriptor_variable(&table, &objects, descriptor, Deadline::new(50, 3))
                .unwrap();
        assert_eq!(parsed.delegation_parent(), Some(parent));
        assert!(parsed.words().is_empty());
        assert!(parsed.attachments().is_empty());
        assert_eq!(objects.reads.get(), 1);
    }

    #[test]
    fn invocation_descriptor_rejects_noncanonical_layout_and_duplicate_sources() {
        let mut table: HandleTable<1> = HandleTable::new();
        let descriptor_object = object(HandleType::Buffer, 90, 1);
        let descriptor = table
            .issue(descriptor_object, grant(BUFFER_READ, 0))
            .unwrap();
        let source = RawHandle::new(2, 3, HandleType::File).unwrap();
        let attachment = HandleAttachment {
            handle: source,
            rights: READ.bits(),
            deadline_ticks: 80,
            operation_budget_ceiling: 23,
            deadline_epoch: 3,
            transfer_mode: TransferMode::Move as u8,
            delegation_depth: 0,
            reserved: 0,
        };
        let mut noncanonical =
            FakeObjects::with_descriptor(descriptor_object, &[0x1122], &[attachment]);
        noncanonical.buffer_bytes[16..20].copy_from_slice(&48u32.to_le_bytes());
        assert_eq!(
            read_invocation_descriptor(&table, &noncanonical, descriptor, 1, Deadline::new(50, 3),),
            Err(KernelStatus::InvalidDescriptor)
        );

        let mut duplicate = attachment;
        duplicate.handle = RawHandle::new(2, 4, HandleType::Directory).unwrap();
        let repeated =
            FakeObjects::with_descriptor(descriptor_object, &[], &[attachment, duplicate]);
        assert_eq!(
            read_invocation_descriptor(&table, &repeated, descriptor, 2, Deadline::new(50, 3),),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(table.occupied(), 1);
    }

    #[test]
    fn move_is_all_or_nothing_when_target_is_full() {
        let mut source: HandleTable<2> = HandleTable::new();
        let mut target: HandleTable<1> = HandleTable::new();
        let mut objects = FakeObjects::new();
        let moved = source
            .issue(object(HandleType::File, 1, 1), grant(READ, 1))
            .unwrap();
        target
            .issue(object(HandleType::File, 2, 1), grant(READ, 1))
            .unwrap();
        let request = [TransferRequest {
            source: moved,
            mode: TransferMode::Move,
            requested: bounds(READ, 1),
        }];
        assert_eq!(
            prepare_request_attachments(
                &mut source,
                &mut target,
                &request,
                object(HandleType::Invocation, 30, 1),
                &mut objects,
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::HandleTableFull)
        );
        assert!(source.resolve(moved, HandleType::File, READ).is_ok());
    }

    #[test]
    fn batch_rejects_duplicate_source_before_any_move() {
        let mut source: HandleTable<2> = HandleTable::new();
        let mut target: HandleTable<2> = HandleTable::new();
        let mut objects = FakeObjects::new();
        let moved = source
            .issue(object(HandleType::File, 1, 1), grant(READ, 1))
            .unwrap();
        let item = TransferRequest {
            source: moved,
            mode: TransferMode::Move,
            requested: bounds(READ, 1),
        };
        assert_eq!(
            prepare_request_attachments(
                &mut source,
                &mut target,
                &[item, item],
                object(HandleType::Invocation, 30, 1),
                &mut objects,
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(target.occupied(), 0);
        assert!(source.resolve(moved, HandleType::File, READ).is_ok());
    }

    #[test]
    fn delegate_consumes_depth_and_borrow_ends_with_scope() {
        let mut source: HandleTable<2> = HandleTable::new();
        let mut target: HandleTable<3> = HandleTable::new();
        let mut objects = FakeObjects::new();
        let parent = source
            .issue(object(HandleType::Directory, 4, 1), grant(READ, 2))
            .unwrap();
        let borrowed = source
            .issue(object(HandleType::File, 8, 1), grant(READ, 0))
            .unwrap();
        let requests = [
            TransferRequest {
                source: parent,
                mode: TransferMode::Delegate,
                requested: bounds(READ, 1),
            },
            TransferRequest {
                source: borrowed,
                mode: TransferMode::Borrow,
                requested: bounds(READ, 0),
            },
        ];
        let invocation = object(HandleType::Invocation, 30, 1);
        let mut output = [RawHandle::INVALID; 2];
        prepare_request_attachments(
            &mut source,
            &mut target,
            &requests,
            invocation,
            &mut objects,
            Deadline::new(50, 3),
        )
        .unwrap();
        assert_eq!(objects.retains, 2);
        assert_eq!(target.occupied(), 0);
        assert_eq!(target.pending(), 2);
        publish_request_attachments(&mut source, &mut target, invocation).unwrap();
        assert_eq!(target.occupied(), 0);
        deliver_request_attachments(
            &mut target,
            invocation,
            &mut output,
            &objects,
            Deadline::new(60, 3),
        )
        .unwrap();
        assert_eq!(
            target
                .resolve(output[0], HandleType::Directory, READ)
                .unwrap()
                .grant
                .bounds
                .delegation_depth,
            1
        );
        assert!(target.resolve(output[1], HandleType::File, READ).is_ok());
        let release = preflight_release_request_attachments(&target, invocation).unwrap();
        assert_eq!(release.invocation(), invocation);
        assert!(target.resolve(output[1], HandleType::File, READ).is_ok());
        assert_eq!(
            commit_release_request_attachments(&mut target, release, &mut objects),
            1
        );
        assert_eq!(objects.releases, 1);
        assert_eq!(
            target.resolve(output[1], HandleType::File, READ),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn borrowed_request_attachment_survives_delivery() {
        let mut source: HandleTable<2> = HandleTable::new();
        let mut target: HandleTable<3> = HandleTable::new();
        let mut objects = FakeObjects::new();
        // attachment 的身份是 exact object generation；Receive 之后必须继续可绑定。
        let borrowed_object = object(HandleType::Buffer, 40, 1);
        let borrowed = source.issue(borrowed_object, grant(READ, 0)).unwrap();
        let invocation = object(HandleType::Invocation, 30, 1);
        let unrelated = object(HandleType::Buffer, 41, 1);
        prepare_request_attachments(
            &mut source,
            &mut target,
            &[TransferRequest {
                source: borrowed,
                mode: TransferMode::Borrow,
                requested: bounds(READ, 0),
            }],
            invocation,
            &mut objects,
            Deadline::new(50, 3),
        )
        .unwrap();
        publish_request_attachments(&mut source, &mut target, invocation).unwrap();
        assert_eq!(target.occupied(), 0);
        assert_eq!(target.pending(), 1);

        // 交付前的 published reservation 只绑定 exact object；错误 object 与空表 fail-closed。
        assert_eq!(
            preflight_borrowed_request_attachment(&target, invocation, unrelated),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            preflight_borrowed_request_attachment(
                &HandleTable::<3>::new(),
                invocation,
                borrowed_object
            ),
            Err(KernelStatus::StalePermit)
        );
        let (reserved, reserved_rights) =
            preflight_borrowed_request_attachment(&target, invocation, borrowed_object).unwrap();
        assert_eq!(reserved_rights, READ);

        let mut output = [RawHandle::INVALID; 1];
        deliver_request_attachments(
            &mut target,
            invocation,
            &mut output,
            &objects,
            Deadline::new(60, 3),
        )
        .unwrap();
        assert_eq!(output[0], reserved);
        assert_eq!(target.occupied(), 1);
        assert_eq!(target.pending(), 0);

        // delivery 把 Borrow 变成 Occupied；identity 与 handle 不变，reply preflight 仍要绑定。
        let (delivered, delivered_rights) =
            preflight_borrowed_request_attachment(&target, invocation, borrowed_object).unwrap();
        assert_eq!(delivered, reserved);
        assert_eq!(delivered_rights, reserved_rights);
        assert!(target.resolve(delivered, HandleType::Buffer, READ).is_ok());
        assert_eq!(
            preflight_borrowed_request_attachment(&target, invocation, unrelated),
            Err(KernelStatus::StalePermit)
        );

        // 同 object 的 owned Occupied 不是这次 Borrow 的身份，不能凭 object 相等就绑定。
        let mut owned: HandleTable<1> = HandleTable::new();
        owned.issue(borrowed_object, grant(READ, 0)).unwrap();
        assert_eq!(
            preflight_borrowed_request_attachment(&owned, invocation, borrowed_object),
            Err(KernelStatus::StalePermit)
        );

        // 两个可接受槽使身份不再唯一；helper 必须 fail-closed 而不是任选一个。
        let Slot::Occupied {
            generation,
            capability,
        } = target.slots[0]
        else {
            panic!("delivered borrow must occupy the first reserved slot");
        };
        let mut ambiguous: HandleTable<2> = HandleTable::new();
        ambiguous.slots[0] = Slot::Occupied {
            generation,
            capability,
        };
        ambiguous.slots[1] = Slot::Occupied {
            generation,
            capability,
        };
        assert_eq!(
            preflight_borrowed_request_attachment(&ambiguous, invocation, borrowed_object),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn peer_borrow_reservation_delivers_and_releases_initial_reference() {
        let mut target: HandleTable<3> = HandleTable::new();
        let mut objects = FakeObjects::new();
        let invocation = object(HandleType::Invocation, 30, 1);
        let buffer = object(HandleType::Buffer, 40, 2);
        let exact_grant = grant(READ, 0);

        let reserved = reserve_peer_request_borrow(
            &mut target, invocation, buffer, exact_grant, &objects, Deadline::new(50, 3),
        ).unwrap();
        assert_eq!(target.pending(), 1);
        assert_eq!(target.occupied(), 0);
        assert_eq!(objects.retains, 0);
        assert_eq!(publish_peer_request_borrow(&mut target, invocation), Ok(reserved));

        let mut output = [RawHandle::INVALID; 1];
        assert_eq!(deliver_request_attachments(
            &mut target, invocation, &mut output, &objects, Deadline::new(60, 3),
        ), Ok(1));
        assert_eq!(output, [reserved]);
        assert_eq!(target.resolve(reserved, HandleType::Buffer, READ).unwrap().object, buffer);

        let release = preflight_release_request_attachments(&target, invocation).unwrap();
        assert_eq!(commit_release_request_attachments(&mut target, release, &mut objects), 1);
        assert_eq!(objects.releases, 1);
        assert_eq!(objects.last_release, Some(buffer));
        assert_eq!(target.resolve(reserved, HandleType::Buffer, READ), Err(KernelStatus::StaleHandle));
    }

    #[test]
    fn peer_borrow_abort_releases_initial_reference_once() {
        let mut target: HandleTable<2> = HandleTable::new();
        let mut objects = FakeObjects::new();
        let invocation = object(HandleType::Invocation, 30, 1);
        let buffer = object(HandleType::Buffer, 40, 2);
        reserve_peer_request_borrow(
            &mut target, invocation, buffer, grant(READ, 0), &objects, Deadline::new(50, 3),
        ).unwrap();
        assert_eq!(target.pending(), 1);
        assert_eq!(abort_peer_request_borrow(&mut target, invocation, &mut objects), Ok(buffer));
        assert_eq!(target.pending(), 0);
        assert!(target.is_quiescent());
        assert_eq!(objects.releases, 1);
        assert_eq!(objects.last_release, Some(buffer));
        assert_eq!(abort_peer_request_borrow(&mut target, invocation, &mut objects), Err(KernelStatus::StalePermit));
        assert_eq!(objects.releases, 1);
    }

    #[test]
    fn published_peer_borrow_releases_before_receive() {
        let mut target: HandleTable<2> = HandleTable::new();
        let mut objects = FakeObjects::new();
        let invocation = object(HandleType::Invocation, 30, 1);
        let buffer = object(HandleType::Buffer, 40, 2);
        let reserved = reserve_peer_request_borrow(
            &mut target, invocation, buffer, grant(READ, 0), &objects, Deadline::new(50, 3),
        ).unwrap();
        assert_eq!(publish_peer_request_borrow(&mut target, invocation), Ok(reserved));
        assert_eq!(target.pending(), 1);
        assert_eq!(target.occupied(), 0);

        let release = preflight_release_request_attachments(&target, invocation).unwrap();
        assert_eq!(commit_release_request_attachments(&mut target, release, &mut objects), 1);
        assert_eq!(target.pending(), 0);
        assert!(target.resolve(reserved, HandleType::Buffer, READ).is_err());
        assert_eq!(objects.releases, 1);
        assert_eq!(objects.last_release, Some(buffer));
    }

    #[test]
    fn exact_bulk_and_control_borrows_bind_only_the_original_invocation_objects() {
        let mut source:HandleTable<3>=HandleTable::new();
        let mut target:HandleTable<4>=HandleTable::new();
        let mut objects=FakeObjects::new();
        let control=object(HandleType::Buffer,40,1);
        let bulk=object(HandleType::Buffer,41,1);
        let control_handle=source.issue(control,grant(READ,0)).unwrap();
        let bulk_handle=source.issue(bulk,grant(READ,1)).unwrap();
        let invocation=object(HandleType::Invocation,30,1);
        prepare_request_attachments(&mut source,&mut target,&[
            TransferRequest{source:control_handle,mode:TransferMode::Borrow,requested:bounds(READ,0)},
            TransferRequest{source:bulk_handle,mode:TransferMode::Borrow,requested:bounds(READ,1)},
        ],invocation,&mut objects,Deadline::new(50,3)).unwrap();
        assert_eq!(exact_borrowed_request_attachment(&target,invocation,bulk),Err(KernelStatus::StalePermit));
        publish_request_attachments(&mut source,&mut target,invocation).unwrap();
        assert_eq!(borrowed_request_attachment(&target,invocation),Err(KernelStatus::StalePermit));
        let reserved=exact_borrowed_request_attachment(&target,invocation,bulk).unwrap();
        let header=borrowed_request_attachment_excluding(&target,invocation,bulk).unwrap();
        assert_eq!(header.0,control);assert_eq!(header.2,READ);
        assert_eq!(exact_borrowed_request_attachment(&target,object(HandleType::Invocation,31,1),bulk),Err(KernelStatus::StalePermit));
        assert_eq!(exact_borrowed_request_attachment(&target,invocation,object(HandleType::Buffer,41,2)),Err(KernelStatus::StalePermit));
        let mut output=[RawHandle::INVALID;2];
        deliver_request_attachments(&mut target,invocation,&mut output,&objects,Deadline::new(60,3)).unwrap();
        assert_eq!(exact_borrowed_request_attachment(&target,invocation,bulk),Ok(reserved));
        assert_eq!(borrowed_request_attachment_excluding(&target,invocation,bulk),Ok(header));
        // An independently owned equal ObjectRef is not Borrow custody for this Invocation.
        target.issue(bulk,grant(READ,1)).unwrap();
        assert_eq!(exact_borrowed_request_attachment(&target,invocation,bulk),Ok(reserved));
    }

    #[test]
    fn exact_delegate_preserves_the_opaque_ceiling_and_retains_the_source() {
        let mut source: HandleTable<2> = HandleTable::new();
        let mut target: HandleTable<2> = HandleTable::new();
        let mut objects = FakeObjects::new();
        let source_grant = GrantCeiling::new(
            GrantBounds::new(
                Rights::from_bits(READ.bits() | WRITE.bits()),
                Deadline::new(100, 3),
                57,
                2,
            ),
            RevocationStamp::new(11, 9),
        );
        let parent = source
            .issue(object(HandleType::Buffer, 4, 1), source_grant)
            .unwrap();
        let invocation = object(HandleType::Invocation, 30, 1);
        prepare_request_attachments(
            &mut source,
            &mut target,
            &[TransferRequest {
                source: parent,
                mode: TransferMode::DelegateExact,
                requested: GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0),
            }],
            invocation,
            &mut objects,
            Deadline::new(50, 3),
        )
        .unwrap();
        publish_request_attachments(&mut source, &mut target, invocation).unwrap();
        let mut output = [RawHandle::INVALID; 1];
        deliver_request_attachments(
            &mut target,
            invocation,
            &mut output,
            &objects,
            Deadline::new(60, 3),
        )
        .unwrap();

        assert_eq!(
            source
                .resolve(parent, HandleType::Buffer, READ)
                .unwrap()
                .grant,
            source_grant
        );
        assert_eq!(objects.retains, 1);
        assert_eq!(
            target
                .resolve(
                    output[0],
                    HandleType::Buffer,
                    Rights::from_bits(READ.bits() | WRITE.bits())
                )
                .unwrap()
                .grant,
            GrantCeiling::new(
                GrantBounds::new(
                    source_grant.bounds.rights,
                    source_grant.bounds.deadline,
                    source_grant.bounds.operation_budget_ceiling,
                    1,
                ),
                source_grant.revocation,
            )
        );
    }

    #[test]
    fn request_move_restores_before_publish_but_never_after_publish() {
        let mut source: HandleTable<2> = HandleTable::new();
        let mut target: HandleTable<2> = HandleTable::new();
        let moved = source
            .issue(object(HandleType::File, 4, 1), grant(READ, 1))
            .unwrap();
        let borrowed = source
            .issue(object(HandleType::Directory, 8, 1), grant(READ, 1))
            .unwrap();
        let requests = [
            TransferRequest {
                source: moved,
                mode: TransferMode::Move,
                requested: bounds(READ, 1),
            },
            TransferRequest {
                source: borrowed,
                mode: TransferMode::Borrow,
                requested: bounds(READ, 1),
            },
        ];
        let invocation = object(HandleType::Invocation, 30, 1);
        let mut objects = FakeObjects::new();

        prepare_request_attachments(
            &mut source,
            &mut target,
            &requests,
            invocation,
            &mut objects,
            Deadline::new(50, 3),
        )
        .unwrap();
        assert_eq!(
            source.resolve(moved, HandleType::File, READ),
            Err(KernelStatus::OperationDenied)
        );
        abort_request_attachments(&mut source, &mut target, invocation, &mut objects).unwrap();
        assert!(source.resolve(moved, HandleType::File, READ).is_ok());
        assert_eq!(target.pending(), 0);

        prepare_request_attachments(
            &mut source,
            &mut target,
            &requests,
            invocation,
            &mut objects,
            Deadline::new(50, 3),
        )
        .unwrap();
        publish_request_attachments(&mut source, &mut target, invocation).unwrap();
        assert_eq!(
            source.resolve(moved, HandleType::File, READ),
            Err(KernelStatus::StaleHandle)
        );
        let unpublished_target = RawHandle::new(0, 1, HandleType::File).unwrap();
        assert_eq!(
            target.resolve(unpublished_target, HandleType::File, READ),
            Err(KernelStatus::InvalidHandle)
        );
        objects.revocation = RevocationStamp::new(12, 9);
        let mut output = [RawHandle::INVALID; 2];
        assert_eq!(
            deliver_request_attachments(
                &mut target,
                invocation,
                &mut output,
                &objects,
                Deadline::new(60, 3),
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(output, [RawHandle::INVALID; 2]);
        assert_eq!(target.occupied(), 0);
        assert_eq!(target.pending(), 2);
        assert_eq!(
            release_request_attachments(&mut target, invocation, &mut objects).unwrap(),
            2
        );
        assert_eq!(target.pending(), 0);
        assert_eq!(
            source.resolve(moved, HandleType::File, READ),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(objects.retains, 2);
        assert_eq!(objects.releases, 3);
    }

    #[test]
    fn close_never_depends_on_object_liveness() {
        let mut table: HandleTable<1> = HandleTable::new();
        let mut objects = FakeObjects::new();
        let dead_provider_handle = table
            .issue(object(HandleType::Endpoint, 5, 99), grant(READ, 0))
            .unwrap();
        // Object arena 中是否还有 (5,99) 不参与 close。
        assert_eq!(table.close(dead_provider_handle, &mut objects), Ok(()));
        assert_eq!(objects.releases, 1);
    }

    #[test]
    fn generation_exhaustion_retires_slot() {
        let mut table: HandleTable<1> = HandleTable::new();
        let mut objects = FakeObjects::new();
        table.slots[0] = Slot::Vacant {
            next_generation: RawHandle::GENERATION_MASK as u32,
        };
        let last = table
            .issue(object(HandleType::Thread, 1, 1), grant(READ, 0))
            .unwrap();
        table.close(last, &mut objects).unwrap();
        assert_eq!(
            table.issue(object(HandleType::Thread, 2, 1), grant(READ, 0)),
            Err(KernelStatus::HandleTableFull)
        );
    }

    #[test]
    fn formal_meta_dispatch_reads_typed_buffer_and_runs_reference_hooks() {
        let mut table: HandleTable<4> = HandleTable::new();
        let target_object = object(HandleType::Endpoint, 3, 1);
        let target = table
            .issue(
                target_object,
                grant(Rights::from_bits(READ.bits() | WRITE.bits()), 2),
            )
            .unwrap();
        let buffer_object = object(HandleType::Buffer, 4, 1);
        let descriptor = table.issue(buffer_object, grant(BUFFER_READ, 0)).unwrap();
        let restriction = GrantRestriction {
            rights: READ.bits(),
            deadline_ticks: 90,
            operation_budget_ceiling: 32,
            deadline_epoch: 3,
            delegation_depth: 1,
            reserved: [0; 3],
        };
        let mut objects = FakeObjects::with_buffer(buffer_object, restriction);

        let restricted = dispatch_cap_invoke(
            &mut table,
            &mut objects,
            meta_request(META_OPERATION_RESTRICT, target, descriptor),
            Deadline::new(50, 3),
        );
        assert_eq!(restricted.words, [KernelStatus::Success as u64, 0, 0, 0]);
        assert_eq!(objects.reads.get(), 1);
        assert_eq!(
            table.resolve(target, HandleType::Endpoint, WRITE),
            Err(KernelStatus::OperationDenied)
        );

        let duplicated = dispatch_cap_invoke(
            &mut table,
            &mut objects,
            meta_request(META_OPERATION_DUPLICATE, target, descriptor),
            Deadline::new(50, 3),
        );
        assert_eq!(duplicated.words[0], KernelStatus::Success as u64);
        let duplicate = RawHandle::from_raw_unchecked(duplicated.words[1]);
        assert!(table.resolve(duplicate, HandleType::Endpoint, READ).is_ok());
        assert_eq!(objects.retains, 1);

        let closed = dispatch_cap_invoke(
            &mut table,
            &mut objects,
            meta_request(META_OPERATION_CLOSE, duplicate, RawHandle::INVALID),
            Deadline::new(200, 99),
        );
        assert_eq!(closed.words, [KernelStatus::Success as u64, 0, 0, 0]);
        assert_eq!(objects.releases, 1);
        assert_eq!(
            table.resolve(duplicate, HandleType::Endpoint, READ),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn start_permit_rejects_meta_restrict_duplicate_and_non_move_transfers() {
        let mut table: HandleTable<3> = HandleTable::new();
        let permit = table
            .issue(object(HandleType::StartPermit, 1, 1), grant(READ, 0))
            .unwrap();
        let mut objects = FakeObjects::new();

        // Restrict/Duplicate 不读 restriction buffer；通用 Close 不持 lifecycle
        // authority。三者都必须直接 OperationDenied。
        let restricted = dispatch_cap_invoke(
            &mut table,
            &mut objects,
            meta_request(META_OPERATION_RESTRICT, permit, RawHandle::INVALID),
            Deadline::new(50, 3),
        );
        assert_eq!(
            restricted.words,
            [KernelStatus::OperationDenied as u64, 0, 0, 0]
        );
        let duplicated = dispatch_cap_invoke(
            &mut table,
            &mut objects,
            meta_request(META_OPERATION_DUPLICATE, permit, RawHandle::INVALID),
            Deadline::new(50, 3),
        );
        assert_eq!(duplicated.words[0], KernelStatus::OperationDenied as u64);
        let closed = dispatch_cap_invoke(
            &mut table,
            &mut objects,
            meta_request(META_OPERATION_CLOSE, permit, RawHandle::INVALID),
            Deadline::new(50, 3),
        );
        assert_eq!(
            closed.words,
            [KernelStatus::OperationDenied as u64, 0, 0, 0]
        );
        assert_eq!(table.occupied(), 1);
        assert_eq!(objects.retains, 0);

        // Delegate 因 StartPermit object policy 拒绝；Borrow/DelegateExact 不是合法
        // InitialHandle mode，在任何 source/object 解析前按 descriptor shape 拒绝。
        let mut target: HandleTable<2> = HandleTable::new();
        assert_eq!(
            prepare_initial_handles(
                &mut table,
                &mut target,
                &[TransferRequest {
                    source: permit,
                    mode: TransferMode::Delegate,
                    requested: bounds(READ, 0),
                }],
                launch_operation(3, 1),
                &mut objects,
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            prepare_initial_handles(
                &mut table,
                &mut target,
                &[TransferRequest {
                    source: permit,
                    mode: TransferMode::DelegateExact,
                    requested: GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0),
                }],
                launch_operation(3, 1),
                &mut objects,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            prepare_initial_handles(
                &mut table,
                &mut target,
                &[TransferRequest {
                    source: permit,
                    mode: TransferMode::Borrow,
                    requested: bounds(READ, 0),
                }],
                launch_operation(3, 1),
                &mut objects,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(table.occupied(), 1);
        assert_eq!(target.occupied(), 0);
        // exact operation permit 不能被锁进它自己尚不可见的目标表。
        assert_eq!(
            prepare_initial_handles(
                &mut table,
                &mut target,
                &[TransferRequest {
                    source: permit,
                    mode: TransferMode::Move,
                    requested: bounds(READ, 0),
                }],
                launch_operation(1, 1),
                &mut objects,
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(table.occupied(), 1);
        assert_eq!(target.pending(), 0);
        // 其它 launch 的 StartPermit 可以 Move，供 PM/assembler 转交编排权。
        assert_eq!(
            prepare_initial_handles(
                &mut table,
                &mut target,
                &[TransferRequest {
                    source: permit,
                    mode: TransferMode::Move,
                    requested: bounds(READ, 0),
                }],
                launch_operation(3, 1),
                &mut objects,
            ),
            Ok(1)
        );
        assert_eq!(table.occupied(), 0);
        assert_eq!(table.pending(), 1);
        assert_eq!(target.pending(), 1);
    }

    #[test]
    fn process_coordinator_is_local_and_only_typed_close_releases_its_observation() {
        let mut table = HandleTable::<3>::new();
        let target = object(HandleType::Process, 71, 4);
        let ceiling = process_reclaim_coordinator_grant();
        let raw = table.issue(target, ceiling).unwrap();
        let mut objects = FakeObjects::new();
        let mut peer = HandleTable::<3>::new();
        let before = table.snapshot_id();
        let peer_before = peer.snapshot_id();
        let zero = GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0);
        assert_eq!(
            table.restrict(raw, zero),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            table.duplicate(raw, zero, &mut objects),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            table.close(raw, &mut objects),
            Err(KernelStatus::OperationDenied)
        );
        for mode in [
            TransferMode::Move,
            TransferMode::Borrow,
            TransferMode::Delegate,
            TransferMode::DelegateExact,
        ] {
            let request = TransferRequest {
                source: raw,
                mode,
                requested: zero,
            };
            assert_eq!(
                prepare_request_attachments(
                    &mut table,
                    &mut peer,
                    &[request],
                    object(HandleType::Invocation, 7, 1),
                    &mut objects,
                    Deadline::new(0, 0)
                ),
                Err(KernelStatus::OperationDenied)
            );
            assert_eq!(
                prepare_request_attachments_same(
                    &mut table,
                    &[request],
                    object(HandleType::Invocation, 7, 1),
                    &mut objects,
                    Deadline::new(0, 0)
                ),
                Err(KernelStatus::OperationDenied)
            );
            assert_eq!(table.snapshot_id(), before);
            assert_eq!(peer.snapshot_id(), peer_before);
        }
        assert_eq!((objects.retains, objects.releases), (0, 0));
        // No ObjectAccess callback or target liveness is needed for the typed local Close.
        assert_eq!(table.close_process_reclaim_coordinator(raw), Ok(()));
        assert_eq!(
            table.close_process_reclaim_coordinator(raw),
            Err(KernelStatus::StaleHandle)
        );
        let observer = table
            .issue(target, GrantCeiling::new(zero, RevocationStamp::new(0, 0)))
            .unwrap();
        assert_eq!(observer.decode().unwrap().slot, raw.decode().unwrap().slot);
        assert_ne!(
            observer.decode().unwrap().generation,
            raw.decode().unwrap().generation
        );
        assert_eq!(
            table.close_process_reclaim_coordinator(observer),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(table.restrict(observer, zero), Ok(()));
    }

    #[test]
    fn start_permit_rejects_restrict_and_duplicate_at_handle_table_methods() {
        // 安全不变量不依赖 dispatcher wrapper：HandleTable 最终授权入口直接
        // 拒绝 StartPermit 的 Restrict/Duplicate。
        let mut table: HandleTable<3> = HandleTable::new();
        let permit = table
            .issue(object(HandleType::StartPermit, 1, 1), grant(READ, 0))
            .unwrap();
        let mut objects = FakeObjects::new();
        assert_eq!(
            table.restrict(permit, bounds(READ, 0)),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            table.duplicate(permit, bounds(READ, 0), &mut objects),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            table.close(permit, &mut objects),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(table.occupied(), 1);
        assert_eq!(objects.retains, 0);
        assert_eq!(objects.releases, 0);
        // 非 StartPermit 的 Restrict/Duplicate 不受影响。
        let file = table
            .issue(
                object(HandleType::File, 2, 1),
                grant(Rights::from_bits(READ.bits() | WRITE.bits()), 0),
            )
            .unwrap();
        assert_eq!(table.restrict(file, bounds(READ, 0)), Ok(()));
        let dup = table
            .duplicate(file, bounds(READ, 0), &mut objects)
            .unwrap();
        assert!(table.resolve(dup, HandleType::File, READ).is_ok());
    }

    #[test]
    fn audit_stream_is_nontransferable_and_typed_terminal_only() {
        let mut table: HandleTable<3> = HandleTable::new();
        let audit = table
            .issue(object(HandleType::AuditStream, 0, 1), grant(READ, 0))
            .unwrap();
        let mut objects = FakeObjects::new();
        assert_eq!(
            table.restrict(audit, bounds(READ, 0)),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            table.duplicate(audit, bounds(READ, 0), &mut objects),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            table.close(audit, &mut objects),
            Err(KernelStatus::OperationDenied)
        );
        let mut target: HandleTable<2> = HandleTable::new();
        for mode in [
            TransferMode::Borrow,
            TransferMode::Move,
            TransferMode::Delegate,
            TransferMode::DelegateExact,
        ] {
            let expected = if matches!(mode, TransferMode::Borrow | TransferMode::DelegateExact) {
                KernelStatus::InvalidDescriptor
            } else {
                KernelStatus::OperationDenied
            };
            assert_eq!(
                prepare_initial_handles(
                    &mut table,
                    &mut target,
                    &[TransferRequest {
                        source: audit,
                        mode,
                        requested: bounds(READ, 0),
                    }],
                    launch_operation(3, 1),
                    &mut objects,
                ),
                Err(expected)
            );
            assert_eq!(
                prepare_request_attachments(
                    &mut table,
                    &mut target,
                    &[TransferRequest {
                        source: audit,
                        mode,
                        requested: bounds(READ, 0),
                    }],
                    object(HandleType::Invocation, 30, 1),
                    &mut objects,
                    Deadline::new(50, 3),
                ),
                Err(KernelStatus::OperationDenied)
            );
        }
        assert_eq!(table.occupied(), 1);
        assert_eq!(target.occupied(), 0);
        assert_eq!(objects.retains, 0);
    }

    #[test]
    fn boot_memory_handoff_is_only_reachable_through_typed_boot_staging() {
        let mut source: HandleTable<3> = HandleTable::new();
        let handoff = source
            .issue(
                object(HandleType::BootMemoryHandoff, 7, 1),
                grant(Rights::NONE, 0),
            )
            .unwrap();
        let mut objects = FakeObjects::new();

        assert_eq!(
            source.restrict(handoff, bounds(Rights::NONE, 0)),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            source.duplicate(handoff, bounds(Rights::NONE, 0), &mut objects),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            source.close(handoff, &mut objects),
            Err(KernelStatus::OperationDenied)
        );

        for mode in [
            TransferMode::Borrow,
            TransferMode::Move,
            TransferMode::Delegate,
            TransferMode::DelegateExact,
        ] {
            let mut target: HandleTable<1> = HandleTable::new();
            let expected = if matches!(mode, TransferMode::Borrow | TransferMode::DelegateExact) {
                KernelStatus::InvalidDescriptor
            } else {
                KernelStatus::OperationDenied
            };
            assert_eq!(
                prepare_initial_handles(
                    &mut source,
                    &mut target,
                    &[TransferRequest {
                        source: handoff,
                        mode,
                        requested: bounds(Rights::NONE, 0),
                    }],
                    launch_operation(9, 1),
                    &mut objects,
                ),
                Err(expected)
            );
            assert_eq!(target.pending(), 0);
        }
        assert_eq!(source.occupied(), 1);
        assert_eq!(objects.retains, 0);
        assert_eq!(objects.releases, 0);

        // 唯一合法的 prepublication 路径没有 source table：typed producer 直接
        // 形成 boot reservation，再由 exact root StartPermit 控制目标 slot。
        let operation = object(HandleType::StartPermit, 9, 1);
        let mut target: HandleTable<1> = HandleTable::new();
        let mut prepared = [Some(
            PreparedBootInitialHandle::from_typed_producer(
                0,
                object(HandleType::BootMemoryHandoff, 7, 1),
                grant(Rights::NONE, 0),
            )
            .unwrap(),
        )];
        preflight_boot_initial_handles(&target, operation, &prepared).unwrap();
        assert_eq!(
            commit_boot_initial_handles(&mut target, operation, &mut prepared),
            1
        );
        assert_eq!(target.pending(), 1);
        assert_eq!(target.occupied(), 0);
    }

    #[test]
    fn start_permit_ipc_transfer_is_closed_until_composite_release_exists() {
        let mut source: HandleTable<2> = HandleTable::new();
        let permit = source
            .issue(object(HandleType::StartPermit, 1, 1), grant(READ, 0))
            .unwrap();
        let request = [TransferRequest {
            source: permit,
            mode: TransferMode::Move,
            requested: bounds(READ, 0),
        }];
        let invocation = object(HandleType::Invocation, 30, 1);
        let mut request_target: HandleTable<2> = HandleTable::new();
        let mut result_target: HandleTable<2> = HandleTable::new();
        let mut objects = FakeObjects::new();

        assert_eq!(
            prepare_request_attachments(
                &mut source,
                &mut request_target,
                &request,
                invocation,
                &mut objects,
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            prepare_result_attachments(
                &mut source,
                &mut result_target,
                &request,
                invocation,
                &mut objects,
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert!(source
            .resolve(permit, HandleType::StartPermit, Rights::NONE)
            .is_ok());
        assert_eq!(source.pending(), 0);
        assert_eq!(request_target.pending(), 0);
        assert_eq!(result_target.pending(), 0);
        assert_eq!(objects.retains, 0);
        assert_eq!(objects.releases, 0);
    }

    #[test]
    fn ordinary_start_custody_preserves_nonunit_initial_budget() {
        let invocation = object(HandleType::Invocation, 30, 4);
        let permit = object(HandleType::StartPermit, 7, 3);
        for budget in [0, 16] {
            let mut provider = ordinary_start_pair_provider(invocation, permit);
            let mut extra = ordinary_namespace_capability();
            extra.object = object(HandleType::Endpoint, 12, 1);
            extra.grant.bounds.rights = Rights::from_bits(shared::kernel_abi::ENDPOINT_RIGHT_INVOKE);
            extra.grant.bounds.operation_budget_ceiling = budget;
            provider.slots[0] = Slot::Reserved {
                generation: 1,
                capability: extra,
                operation: invocation,
                mode: TransferMode::Move,
                source_slot: 9,
                source_generation: 2,
                published: true,
            };
            let before = provider.snapshot_id();
            let release = preflight_release_request_attachments(&provider, invocation).unwrap();
            let result = prepare_release_ordinary_start_permit_request_attachments(&provider, &release);
            if budget == 0 {
                assert!(matches!(result, Err(KernelStatus::OperationDenied)));
                assert_eq!(provider.snapshot_id(), before);
                continue;
            }
            let custody = result.unwrap().unwrap();
            let attachments: std::vec::Vec<_> = custody.initial_attachments().collect();
            assert_eq!(attachments, [(RawHandle::new(0, 1, HandleType::Endpoint).unwrap(), extra.object, extra.grant)]);
            assert_eq!(revalidate_ordinary_start_permit_request_custody(&provider, &custody, &release), Ok(()));
            assert_eq!(provider.snapshot_id(), before);
            let mut objects = FakeObjects::new();
            commit_release_ordinary_start_permit_request_attachments(&mut provider, custody, release, &mut objects);
            assert_eq!(provider.pending(), 0);
            assert_eq!(objects.releases, 2);
        }
    }

    #[test]
    fn ordinary_start_permit_request_custody_is_single_exact_published_move() {
        let invocation = object(HandleType::Invocation, 30, 4);
        let permit = object(HandleType::StartPermit, 7, 3);
        let namespace = ordinary_namespace_capability().object;
        let mut provider = ordinary_start_pair_provider(invocation, permit);

        let original = preflight_release_request_attachments(&provider, invocation).unwrap();
        let custody = prepare_release_ordinary_start_permit_request_attachments(
            &provider,
            &original,
        )
        .unwrap()
        .expect("sole published StartPermit Move must yield typed cleanup custody");
        assert_eq!(custody.invocation(), invocation);
        assert_eq!(custody.permit(), permit);
        assert_eq!(custody.namespace(), namespace);
        assert_eq!(custody.namespace_grant(), ordinary_namespace_capability().grant);
        assert_eq!(custody.provider_snapshot(), provider.snapshot_id());
        assert_eq!(
            preview_ordinary_start_permit_request_attachment(&provider, &custody),
            Ok(RawHandle::new(2, 9, HandleType::StartPermit).unwrap())
        );
        assert_eq!(
            preview_ordinary_start_namespace_request_attachment(&provider, &custody),
            Ok(RawHandle::new(3, 12, HandleType::Namespace).unwrap())
        );
        assert_eq!(revalidate_ordinary_start_permit_request_custody(&provider, &custody, &original), Ok(()));

        let mut objects = FakeObjects::new();
        commit_release_ordinary_start_permit_request_attachments(
            &mut provider,
            custody,
            original,
            &mut objects,
        );
        assert_eq!(provider.pending(), 0);
        assert_eq!(provider.occupied(), 0);
        assert_eq!(objects.retains, 0);
        assert_eq!(objects.releases, 1);
        assert_eq!(objects.last_release, Some(namespace));
        let replacement = provider
            .issue(object(HandleType::Endpoint, 20, 1), grant(READ, 0))
            .unwrap();
        assert_eq!(replacement.decode().unwrap().slot, 2);
        assert_eq!(replacement.decode().unwrap().generation, 10);
        let replacement = provider
            .issue(object(HandleType::Endpoint, 21, 1), grant(READ, 0))
            .unwrap();
        assert_eq!(replacement.decode().unwrap().slot, 3);
        assert_eq!(replacement.decode().unwrap().generation, 13);

        // No exact request reservation remains, so repeat preflight cannot mint a second token.
        let empty_release = preflight_release_request_attachments(&provider, invocation).unwrap();
        assert!(prepare_release_ordinary_start_permit_request_attachments(
            &provider,
            &empty_release,
        )
        .unwrap()
        .is_none());
    }

    #[test]
    fn ordinary_start_permit_request_custody_rejects_mixed_and_non_move_reservations() {
        let invocation = object(HandleType::Invocation, 31, 2);
        let permit = object(HandleType::StartPermit, 8, 2);
        let capability = Capability {
            object: permit,
            grant: GrantCeiling::new(
                GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0),
                RevocationStamp::new(0, 0),
            ),
            retention: Retention::Owned,
            mobility: Mobility::Movable,
        };

        let mut non_move: HandleTable<4> = HandleTable::new();
        non_move.slots[1] = Slot::Reserved {
            generation: 4,
            capability,
            operation: invocation,
            mode: TransferMode::Delegate,
            source_slot: 3,
            source_generation: 6,
            published: true,
        };
        let release = preflight_release_request_attachments(&non_move, invocation).unwrap();
        let before = non_move.snapshot_id();
        assert!(matches!(
            prepare_release_ordinary_start_permit_request_attachments(&non_move, &release),
            Err(KernelStatus::OperationDenied)
        ));
        assert_eq!(non_move.snapshot_id(), before);

        let mut mixed: HandleTable<4> = HandleTable::new();
        mixed.slots[1] = Slot::Reserved {
            generation: 4,
            capability,
            operation: invocation,
            mode: TransferMode::Move,
            source_slot: 3,
            source_generation: 6,
            published: true,
        };
        mixed.slots[2] = Slot::Reserved {
            generation: 5,
            capability: Capability {
                object: object(HandleType::Endpoint, 9, 1),
                grant: grant(READ, 0),
                retention: Retention::Owned,
                mobility: Mobility::Movable,
            },
            operation: invocation,
            mode: TransferMode::Move,
            source_slot: 4,
            source_generation: 7,
            published: true,
        };
        let release = preflight_release_request_attachments(&mixed, invocation).unwrap();
        let before = mixed.snapshot_id();
        assert!(matches!(
            prepare_release_ordinary_start_permit_request_attachments(&mixed, &release),
            Err(KernelStatus::OperationDenied)
        ));
        assert_eq!(mixed.snapshot_id(), before);

        let mut missing_namespace = ordinary_start_pair_provider(invocation, permit);
        missing_namespace.slots[3] = Slot::Vacant { next_generation: 12 };
        let before = missing_namespace.snapshot_id();
        let release = preflight_release_request_attachments(&missing_namespace, invocation).unwrap();
        assert!(matches!(
            prepare_release_ordinary_start_permit_request_attachments(&missing_namespace, &release),
            Err(KernelStatus::OperationDenied)
        ));
        assert_eq!(missing_namespace.snapshot_id(), before);

        let mut extra = ordinary_start_pair_provider(invocation, permit);
        extra.slots[0] = Slot::Reserved {
            generation: 1,
            capability: Capability {
                object: object(HandleType::Endpoint, 12, 1),
                grant: grant(READ, 0),
                retention: Retention::Owned,
                mobility: Mobility::Movable,
            },
            operation: invocation,
            mode: TransferMode::Move,
            source_slot: 9,
            source_generation: 2,
            published: true,
        };
        let before = extra.snapshot_id();
        let release = preflight_release_request_attachments(&extra, invocation).unwrap();
        assert!(matches!(
            prepare_release_ordinary_start_permit_request_attachments(&extra, &release),
            Err(KernelStatus::OperationDenied)
        ));
        assert_eq!(extra.snapshot_id(), before);

        let mut unpublished_namespace = ordinary_start_pair_provider(invocation, permit);
        let Slot::Reserved { capability, .. } = unpublished_namespace.slots[3] else {
            unreachable!();
        };
        unpublished_namespace.slots[3] = Slot::Reserved {
            generation: 12,
            capability,
            operation: invocation,
            mode: TransferMode::Move,
            source_slot: 6,
            source_generation: 4,
            published: false,
        };
        let before = unpublished_namespace.snapshot_id();
        let release = PreparedRequestAttachmentRelease {
            invocation,
            expected_released: 2,
        };
        assert!(matches!(
            prepare_release_ordinary_start_permit_request_attachments(
                &unpublished_namespace,
                &release,
            ),
            Err(KernelStatus::OperationDenied)
        ));
        assert_eq!(unpublished_namespace.snapshot_id(), before);

        let mut wrong_namespace_grant = ordinary_start_pair_provider(invocation, permit);
        let Slot::Reserved { mut capability, .. } = wrong_namespace_grant.slots[3] else {
            unreachable!();
        };
        capability.grant.bounds.rights = Rights::from_bits(
            shared::namespace::RIGHT_READ | (1 << 63),
        );
        wrong_namespace_grant.slots[3] = Slot::Reserved {
            generation: 12,
            capability,
            operation: invocation,
            mode: TransferMode::Move,
            source_slot: 6,
            source_generation: 4,
            published: true,
        };
        let before = wrong_namespace_grant.snapshot_id();
        let release = preflight_release_request_attachments(&wrong_namespace_grant, invocation).unwrap();
        assert!(matches!(
            prepare_release_ordinary_start_permit_request_attachments(
                &wrong_namespace_grant,
                &release,
            ),
            Err(KernelStatus::OperationDenied)
        ));
        assert_eq!(wrong_namespace_grant.snapshot_id(), before);

        let objects = FakeObjects::new();
        assert_eq!(objects.retains, 0);
        assert_eq!(objects.releases, 0);
    }

    #[test]
    fn ordinary_start_permit_request_preview_rejects_slot_or_generation_drift() {
        let invocation = object(HandleType::Invocation, 32, 1);
        let permit = object(HandleType::StartPermit, 10, 5);
        let mut wrong_generation = ordinary_start_pair_provider(invocation, permit);
        let Slot::Reserved { capability, .. } = wrong_generation.slots[2] else {
            unreachable!();
        };
        let release = preflight_release_request_attachments(&wrong_generation, invocation).unwrap();
        let custody = prepare_release_ordinary_start_permit_request_attachments(
            &wrong_generation,
            &release,
        )
        .unwrap()
        .unwrap();
        wrong_generation.slots[2] = Slot::Reserved {
            generation: 7,
            capability,
            operation: invocation,
            mode: TransferMode::Move,
            source_slot: 5,
            source_generation: 8,
            published: true,
        };
        assert!(matches!(
            preview_ordinary_start_permit_request_attachment(&wrong_generation, &custody),
            Err(KernelStatus::StalePermit)
        ));
        assert!(matches!(
            preview_ordinary_start_namespace_request_attachment(&wrong_generation, &custody),
            Err(KernelStatus::StalePermit)
        ));

        let mut wrong_slot = ordinary_start_pair_provider(invocation, permit);
        let release = preflight_release_request_attachments(&wrong_slot, invocation).unwrap();
        let custody = prepare_release_ordinary_start_permit_request_attachments(
            &wrong_slot,
            &release,
        )
        .unwrap()
        .unwrap();
        let namespace_reservation = wrong_slot.slots[3];
        wrong_slot.slots[3] = Slot::Vacant { next_generation: 13 };
        wrong_slot.slots[1] = namespace_reservation;
        assert!(matches!(
            preview_ordinary_start_permit_request_attachment(&wrong_slot, &custody),
            Err(KernelStatus::StalePermit)
        ));
        assert!(matches!(
            preview_ordinary_start_namespace_request_attachment(&wrong_slot, &custody),
            Err(KernelStatus::StalePermit)
        ));

        let mut wrong_source_generation = ordinary_start_pair_provider(invocation, permit);
        let release = preflight_release_request_attachments(&wrong_source_generation, invocation).unwrap();
        let custody = prepare_release_ordinary_start_permit_request_attachments(
            &wrong_source_generation,
            &release,
        )
        .unwrap()
        .unwrap();
        let Slot::Reserved { capability, .. } = wrong_source_generation.slots[3] else {
            unreachable!();
        };
        wrong_source_generation.slots[3] = Slot::Reserved {
            generation: 12,
            capability,
            operation: invocation,
            mode: TransferMode::Move,
            source_slot: 6,
            source_generation: 5,
            published: true,
        };
        assert!(matches!(
            revalidate_ordinary_start_permit_request_custody(
                &wrong_source_generation,
                &custody,
                &release,
            ),
            Err(KernelStatus::StalePermit)
        ));
    }

    #[test]
    fn device_handle_cannot_cross_process_through_invocation_attachments() {
        let mut source: HandleTable<3> = HandleTable::new();
        let device = source
            .issue(object(HandleType::Device, 1, 1), grant(READ, 1))
            .unwrap();
        let invocation = object(HandleType::Invocation, 30, 1);
        let mut target: HandleTable<3> = HandleTable::new();
        let mut objects = FakeObjects::new();

        for mode in [
            TransferMode::Borrow,
            TransferMode::Move,
            TransferMode::Delegate,
            TransferMode::DelegateExact,
        ] {
            assert_eq!(
                prepare_request_attachments(
                    &mut source,
                    &mut target,
                    &[TransferRequest {
                        source: device,
                        mode,
                        requested: bounds(READ, 0),
                    }],
                    invocation,
                    &mut objects,
                    Deadline::new(50, 3),
                ),
                Err(KernelStatus::OperationDenied)
            );
            assert!(source
                .resolve(device, HandleType::Device, Rights::NONE)
                .is_ok());
            assert_eq!(source.pending(), 0);
            assert_eq!(target.pending(), 0);
        }
        // same-process meta Duplicate remains a local reference to the same exact
        // driver-bound object and is therefore allowed.
        let duplicate = source
            .duplicate(device, bounds(READ, 0), &mut objects)
            .unwrap();
        assert!(source.resolve(duplicate, HandleType::Device, READ).is_ok());
    }

    #[test]
    fn formal_meta_dispatch_is_effect_free_on_bad_buffer_or_expired_grant() {
        let mut table: HandleTable<3> = HandleTable::new();
        let target = table
            .issue(object(HandleType::Endpoint, 3, 1), grant(READ, 1))
            .unwrap();
        let buffer_object = object(HandleType::Buffer, 4, 1);
        let descriptor = table.issue(buffer_object, grant(BUFFER_READ, 0)).unwrap();
        let restriction = GrantRestriction {
            rights: READ.bits(),
            deadline_ticks: 90,
            operation_budget_ceiling: 32,
            deadline_epoch: 3,
            delegation_depth: 0,
            reserved: [0; 3],
        };
        let mut objects = FakeObjects::with_buffer(buffer_object, restriction);
        for invalid_len in [31, 33] {
            objects.buffer_len = invalid_len;
            let invalid = dispatch_cap_invoke(
                &mut table,
                &mut objects,
                meta_request(META_OPERATION_DUPLICATE, target, descriptor),
                Deadline::new(50, 3),
            );
            assert_eq!(
                invalid.words,
                [KernelStatus::InvalidDescriptor as u64, 0, 0, 0]
            );
            assert_eq!(table.occupied(), 2);
            assert_eq!(objects.retains, 0);
        }

        objects.buffer_len = 32;
        let expired = dispatch_cap_invoke(
            &mut table,
            &mut objects,
            meta_request(META_OPERATION_DUPLICATE, target, descriptor),
            Deadline::new(101, 3),
        );
        assert_eq!(
            expired.words,
            [KernelStatus::DeadlineExceeded as u64, 0, 0, 0]
        );
        assert_eq!(table.occupied(), 2);
        assert_eq!(objects.retains, 0);
    }

    #[test]
    fn transfer_retain_failure_rolls_back_before_table_publish() {
        let mut source: HandleTable<2> = HandleTable::new();
        let mut target: HandleTable<2> = HandleTable::new();
        let first_object = object(HandleType::Directory, 1, 1);
        let second_object = object(HandleType::File, 2, 1);
        let first = source.issue(first_object, grant(READ, 2)).unwrap();
        let second = source.issue(second_object, grant(READ, 1)).unwrap();
        let requests = [
            TransferRequest {
                source: first,
                mode: TransferMode::Delegate,
                requested: bounds(READ, 1),
            },
            TransferRequest {
                source: second,
                mode: TransferMode::Borrow,
                requested: bounds(READ, 0),
            },
        ];
        let mut objects = FakeObjects::new();
        objects.fail_retain = Some(second_object);

        assert_eq!(
            prepare_request_attachments(
                &mut source,
                &mut target,
                &requests,
                object(HandleType::Invocation, 30, 1),
                &mut objects,
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(objects.retains, 1);
        assert_eq!(objects.releases, 1);
        assert_eq!(source.occupied(), 2);
        assert_eq!(target.occupied(), 0);
        assert!(source.resolve(first, HandleType::Directory, READ).is_ok());
        assert!(source.resolve(second, HandleType::File, READ).is_ok());
    }

    #[test]
    fn initial_handle_abort_restores_exact_move_source_generation() {
        let mut source: HandleTable<2> = HandleTable::new();
        let mut target: HandleTable<2> = HandleTable::new();
        let original = source
            .issue(
                object(HandleType::File, 7, 1),
                grant(Rights::from_bits(READ.bits() | WRITE.bits()), 1),
            )
            .unwrap();
        let request = [TransferRequest {
            source: original,
            mode: TransferMode::Move,
            requested: bounds(READ, 1),
        }];
        let operation = launch_operation(20, 4);
        let mut objects = FakeObjects::new();

        assert_eq!(
            prepare_initial_handles(&mut source, &mut target, &request, operation, &mut objects),
            Ok(1)
        );
        assert_eq!(
            source.resolve(original, HandleType::File, READ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(target.occupied(), 0);
        assert_eq!(source.pending(), 1);
        assert_eq!(target.pending(), 1);
        assert!(!source.is_quiescent());
        assert_eq!(
            source.close_all(&mut objects),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(objects.releases, 0);

        assert_eq!(
            abort_initial_handles(&mut source, &mut target, operation, &mut objects),
            Ok(1)
        );
        assert!(source.resolve(original, HandleType::File, READ).is_ok());
        assert!(source.resolve(original, HandleType::File, WRITE).is_ok());
        assert_eq!(source.pending(), 0);
        assert_eq!(target.pending(), 0);
        let later = target
            .issue(object(HandleType::File, 8, 1), grant(READ, 0))
            .unwrap();
        let later_parts = later.decode().unwrap();
        assert_eq!(later_parts.slot, 0);
        assert_eq!(later_parts.generation, 1);
    }

    #[test]
    fn initial_handle_commit_publishes_target_and_only_then_consumes_move_source() {
        let mut source: HandleTable<2> = HandleTable::new();
        let mut target: HandleTable<2> = HandleTable::new();
        let original = source
            .issue(
                object(HandleType::Directory, 9, 3),
                grant(Rights::from_bits(READ.bits() | WRITE.bits()), 2),
            )
            .unwrap();
        let request = [TransferRequest {
            source: original,
            mode: TransferMode::Move,
            requested: bounds(READ, 1),
        }];
        let operation = launch_operation(21, 5);
        let mut objects = FakeObjects::new();
        prepare_initial_handles(&mut source, &mut target, &request, operation, &mut objects)
            .unwrap();

        let guessed_target = RawHandle::new(0, 1, HandleType::Directory).unwrap();
        assert_eq!(
            target.resolve(guessed_target, HandleType::Directory, READ),
            Err(KernelStatus::InvalidHandle)
        );
        let mut output = [RawHandle::INVALID; 1];
        assert_eq!(
            preflight_initial_handles(&source, &target, operation, &objects, Deadline::new(50, 3),),
            Ok(1)
        );
        assert_eq!(
            publish_initial_handles(&mut source, &mut target, operation, &mut output),
            1
        );
        assert_eq!(output[0], guessed_target);
        assert!(target
            .resolve(output[0], HandleType::Directory, READ)
            .is_ok());
        assert_eq!(
            target.resolve(output[0], HandleType::Directory, WRITE),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            source.resolve(original, HandleType::Directory, READ),
            Err(KernelStatus::StaleHandle)
        );
        let next = source
            .issue(object(HandleType::Directory, 10, 1), grant(READ, 0))
            .unwrap();
        assert_eq!(next.decode().unwrap().generation, 2);
    }

    #[test]
    fn initial_handle_prepare_failure_has_no_partial_staging() {
        let mut source: HandleTable<2> = HandleTable::new();
        let mut target: HandleTable<1> = HandleTable::new();
        let first = source
            .issue(object(HandleType::File, 1, 1), grant(READ, 1))
            .unwrap();
        let second = source
            .issue(object(HandleType::File, 2, 1), grant(READ, 1))
            .unwrap();
        let requests = [
            TransferRequest {
                source: first,
                mode: TransferMode::Move,
                requested: bounds(READ, 1),
            },
            TransferRequest {
                source: second,
                mode: TransferMode::Move,
                requested: bounds(READ, 1),
            },
        ];

        let mut objects = FakeObjects::new();
        assert_eq!(
            prepare_initial_handles(
                &mut source,
                &mut target,
                &requests,
                launch_operation(22, 1),
                &mut objects,
            ),
            Err(KernelStatus::HandleTableFull)
        );
        assert!(source.resolve(first, HandleType::File, READ).is_ok());
        assert!(source.resolve(second, HandleType::File, READ).is_ok());
        assert_eq!(target.occupied(), 0);
    }

    #[test]
    fn initial_handle_mixed_move_and_delegate_commit_atomically() {
        let mut source: HandleTable<3> = HandleTable::new();
        let mut target: HandleTable<3> = HandleTable::new();
        let moved = source
            .issue(object(HandleType::File, 30, 1), grant(READ, 1))
            .unwrap();
        let delegated_object = object(HandleType::Directory, 31, 2);
        let delegated = source.issue(delegated_object, grant(READ, 2)).unwrap();
        let requests = [
            TransferRequest {
                source: moved,
                mode: TransferMode::Move,
                requested: bounds(READ, 1),
            },
            TransferRequest {
                source: delegated,
                mode: TransferMode::Delegate,
                requested: bounds(READ, 1),
            },
        ];
        let operation = launch_operation(23, 1);
        let mut objects = FakeObjects::new();

        assert_eq!(
            prepare_initial_handles(&mut source, &mut target, &requests, operation, &mut objects),
            Ok(2)
        );
        assert_eq!(objects.retains, 1);
        assert_eq!(target.occupied(), 0);
        assert_eq!(target.pending(), 2);
        assert_eq!(
            source.resolve(moved, HandleType::File, READ),
            Err(KernelStatus::OperationDenied)
        );
        assert!(source
            .resolve(delegated, HandleType::Directory, READ)
            .is_ok());

        let mut output = [RawHandle::INVALID; 2];
        assert_eq!(
            preflight_initial_handles(&source, &target, operation, &objects, Deadline::new(50, 3),),
            Ok(2)
        );
        assert_eq!(
            publish_initial_handles(&mut source, &mut target, operation, &mut output),
            2
        );
        assert_eq!(target.occupied(), 2);
        assert_eq!(target.pending(), 0);
        assert!(target.resolve(output[0], HandleType::File, READ).is_ok());
        assert_eq!(
            target
                .resolve(output[1], HandleType::Directory, READ)
                .unwrap()
                .object,
            delegated_object
        );
        assert_eq!(
            source.resolve(moved, HandleType::File, READ),
            Err(KernelStatus::StaleHandle)
        );
        assert!(source
            .resolve(delegated, HandleType::Directory, READ)
            .is_ok());
        assert_eq!(objects.releases, 0);
    }

    #[test]
    fn initial_handle_abort_releases_delegate_and_rejects_borrow() {
        let mut source: HandleTable<2> = HandleTable::new();
        let mut target: HandleTable<2> = HandleTable::new();
        let delegated = source
            .issue(object(HandleType::Directory, 40, 1), grant(READ, 2))
            .unwrap();
        let operation = launch_operation(24, 1);
        let delegate = [TransferRequest {
            source: delegated,
            mode: TransferMode::Delegate,
            requested: bounds(READ, 1),
        }];
        let mut objects = FakeObjects::new();
        prepare_initial_handles(&mut source, &mut target, &delegate, operation, &mut objects)
            .unwrap();
        assert_eq!(objects.retains, 1);
        assert_eq!(
            abort_initial_handles(&mut source, &mut target, operation, &mut objects),
            Ok(1)
        );
        assert_eq!(objects.releases, 1);
        assert!(source
            .resolve(delegated, HandleType::Directory, READ)
            .is_ok());
        assert_eq!(target.pending(), 0);

        let borrow = [TransferRequest {
            source: delegated,
            mode: TransferMode::Borrow,
            requested: bounds(READ, 1),
        }];
        assert_eq!(
            prepare_initial_handles(
                &mut source,
                &mut target,
                &borrow,
                launch_operation(25, 1),
                &mut objects,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(objects.retains, 1);
        assert_eq!(objects.releases, 1);
        assert_eq!(target.pending(), 0);
    }

    #[test]
    fn initial_handle_commit_rechecks_revocation_and_deadline_before_publish() {
        let mut source: HandleTable<1> = HandleTable::new();
        let mut target: HandleTable<1> = HandleTable::new();
        let delegated = source
            .issue(object(HandleType::Directory, 45, 1), grant(READ, 2))
            .unwrap();
        let request = [TransferRequest {
            source: delegated,
            mode: TransferMode::Delegate,
            requested: bounds(READ, 1),
        }];
        let operation = launch_operation(27, 1);
        let mut objects = FakeObjects::new();
        prepare_initial_handles(&mut source, &mut target, &request, operation, &mut objects)
            .unwrap();
        let output = [RawHandle::INVALID; 1];

        objects.revocation = RevocationStamp::new(11, 10);
        assert_eq!(
            preflight_initial_handles(&source, &target, operation, &objects, Deadline::new(50, 3),),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(output, [RawHandle::INVALID]);
        assert_eq!(target.occupied(), 0);
        assert_eq!(target.pending(), 1);

        objects.revocation = RevocationStamp::new(11, 9);
        assert_eq!(
            preflight_initial_handles(&source, &target, operation, &objects, Deadline::new(91, 3),),
            Err(KernelStatus::DeadlineExceeded)
        );
        assert_eq!(output, [RawHandle::INVALID]);
        assert_eq!(target.occupied(), 0);
        assert_eq!(target.pending(), 1);
        assert_eq!(
            abort_initial_handles(&mut source, &mut target, operation, &mut objects),
            Ok(1)
        );
        assert_eq!(objects.retains, 1);
        assert_eq!(objects.releases, 1);
    }

    #[test]
    fn initial_handle_delegate_retain_failure_rolls_back_before_staging() {
        let mut source: HandleTable<2> = HandleTable::new();
        let mut target: HandleTable<2> = HandleTable::new();
        let first_object = object(HandleType::Directory, 50, 1);
        let second_object = object(HandleType::File, 51, 1);
        let first = source.issue(first_object, grant(READ, 2)).unwrap();
        let second = source.issue(second_object, grant(READ, 2)).unwrap();
        let requests = [
            TransferRequest {
                source: first,
                mode: TransferMode::Delegate,
                requested: bounds(READ, 1),
            },
            TransferRequest {
                source: second,
                mode: TransferMode::Delegate,
                requested: bounds(READ, 1),
            },
        ];
        let mut objects = FakeObjects::new();
        objects.fail_retain = Some(second_object);

        assert_eq!(
            prepare_initial_handles(
                &mut source,
                &mut target,
                &requests,
                launch_operation(26, 1),
                &mut objects,
            ),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(objects.retains, 1);
        assert_eq!(objects.releases, 1);
        assert_eq!(source.occupied(), 2);
        assert_eq!(source.pending(), 0);
        assert_eq!(target.occupied(), 0);
        assert_eq!(target.pending(), 0);
    }

    #[test]
    fn boot_staging_needs_no_source_table_and_aborts_or_publishes_exactly() {
        let operation = object(HandleType::StartPermit, 70, 1);
        let process = object(HandleType::Process, 71, 1);
        let endpoint = object(HandleType::Endpoint, 72, 1);
        let mut target: HandleTable<4> = HandleTable::new();
        let empty_snapshot = target.snapshot_id();
        let mut prepared = [
            Some(
                PreparedBootInitialHandle::from_typed_producer(0, process, grant(READ, 0)).unwrap(),
            ),
            Some(
                PreparedBootInitialHandle::from_typed_producer(2, endpoint, grant(READ, 1))
                    .unwrap(),
            ),
        ];

        preflight_boot_initial_handles(&target, operation, &prepared).unwrap();
        assert_eq!(
            commit_boot_initial_handles(&mut target, operation, &mut prepared),
            2
        );
        assert!(prepared.iter().all(Option::is_none));
        assert_eq!(target.occupied(), 0);
        assert_eq!(target.pending(), 2);
        assert_ne!(target.snapshot_id(), empty_snapshot);
        let guessed = RawHandle::new(0, 1, HandleType::Process).unwrap();
        assert_eq!(
            target.resolve(guessed, HandleType::Process, Rights::NONE),
            Err(KernelStatus::InvalidHandle)
        );
        let mut objects = FakeObjects::new();
        assert_eq!(
            preflight_boot_staged_grants(&target, operation, &objects, Deadline::new(50, 3),),
            Ok(2)
        );
        assert_eq!(
            preflight_abort_boot_initial_handles(&target, operation, 1),
            Err(KernelStatus::StalePermit)
        );
        preflight_abort_boot_initial_handles(&target, operation, 2).unwrap();
        let mut released = [None; 4];
        assert_eq!(
            take_aborted_boot_initial_handles(&mut target, operation, 2, &mut released),
            2
        );
        for object in released[..2].iter().flatten().copied() {
            objects.release(object);
        }
        assert_eq!(released[0], Some(endpoint));
        assert_eq!(released[1], Some(process));
        assert_eq!(objects.releases, 2);
        assert!(target.is_quiescent());
        assert_eq!(target.snapshot_id(), empty_snapshot);

        let mut prepared = [Some(
            PreparedBootInitialHandle::from_typed_producer(1, process, grant(READ, 0)).unwrap(),
        )];
        preflight_boot_initial_handles(&target, operation, &prepared).unwrap();
        commit_boot_initial_handles(&mut target, operation, &mut prepared);
        let mut published = [RawHandle::INVALID; 1];
        assert_eq!(
            publish_boot_initial_handles(&mut target, operation, &mut published),
            1
        );
        assert_eq!(target.pending(), 0);
        assert_eq!(target.occupied(), 1);
        assert!(target
            .resolve(published[0], HandleType::Process, READ)
            .is_ok());
    }

    #[test]
    fn boot_publication_matches_only_the_exact_pin_and_publish_transform() {
        let operation = object(HandleType::StartPermit, 70, 1);
        let mut target: HandleTable<4> = HandleTable::new();
        let mut prepared = [
            Some(
                PreparedBootInitialHandle::from_typed_producer(
                    0,
                    object(HandleType::Process, 71, 1),
                    grant(READ, 0),
                )
                .unwrap(),
            ),
            Some(
                PreparedBootInitialHandle::from_typed_producer(
                    2,
                    object(HandleType::StartPermit, 72, 1),
                    grant(READ, 0),
                )
                .unwrap(),
            ),
        ];
        preflight_boot_initial_handles(&target, operation, &prepared).unwrap();
        commit_boot_initial_handles(&mut target, operation, &mut prepared);
        let staged = target.snapshot_id();
        assert_eq!(
            target.validate_boot_publication(operation, staged),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(pin_boot_staged_start_permits(&mut target, operation), 1);
        assert_eq!(
            target.validate_boot_publication(operation, staged),
            Err(KernelStatus::StalePermit)
        );
        let mut handles = [RawHandle::INVALID; 2];
        publish_boot_initial_handles(&mut target, operation, &mut handles);
        let published = target.snapshot_id();
        assert_ne!(published, staged);
        assert_eq!(target.validate_boot_publication(operation, staged), Ok(()));
        assert_eq!(target.snapshot_id(), published);
        assert_eq!(
            target.validate_boot_publication(operation, published),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            target.validate_boot_publication(object(HandleType::StartPermit, 70, 2), staged),
            Err(KernelStatus::StalePermit)
        );

        let original = target.slots;
        for mutation in 0..11 {
            target.slots = original;
            match mutation {
                0 => {
                    if let Slot::Occupied { capability, .. } = &mut target.slots[2] {
                        capability.mobility = Mobility::Movable;
                    }
                }
                1 => {
                    if let Slot::Occupied { capability, .. } = &mut target.slots[0] {
                        capability.object.generation += 1;
                    }
                }
                2 => {
                    if let Slot::Occupied { capability, .. } = &mut target.slots[0] {
                        capability.grant = grant(Rights::NONE, 0);
                    }
                }
                3 => {
                    if let Slot::Occupied { generation, .. } = &mut target.slots[0] {
                        *generation += 1;
                    }
                }
                4 => target.slots[0] = Slot::Vacant { next_generation: 2 },
                5 => target.slots.swap(0, 1),
                6 => target.slots[3] = Slot::Vacant { next_generation: 2 },
                7 => target.slots[3] = Slot::Retired,
                8 => target.slots[3] = original[0],
                9 => {
                    if let Slot::Occupied { capability, .. } = &mut target.slots[0] {
                        capability.retention = Retention::Borrowed(BorrowScopeId::new(1).unwrap());
                    }
                }
                10 => {
                    if let Slot::Occupied {
                        generation,
                        capability,
                    } = original[0]
                    {
                        target.slots[0] = Slot::BootStaged {
                            generation,
                            capability,
                            operation,
                        };
                    }
                }
                _ => unreachable!(),
            }
            let before = target.snapshot_id();
            assert_eq!(
                target.validate_boot_publication(operation, staged),
                Err(KernelStatus::StalePermit),
                "mutation {mutation}"
            );
            assert_eq!(target.snapshot_id(), before);
        }
    }

    #[test]
    fn last_invocation_meta_close_releases_published_result_reservation() {
        let mut provider: HandleTable<2> = HandleTable::new();
        let mut caller: HandleTable<3> = HandleTable::new();
        let invocation = object(HandleType::Invocation, 60, 1);
        let observer = caller.issue(invocation, grant(READ, 0)).unwrap();
        let moved = provider
            .issue(object(HandleType::File, 61, 1), grant(READ, 0))
            .unwrap();
        let requests = [TransferRequest {
            source: moved,
            mode: TransferMode::Move,
            requested: bounds(READ, 0),
        }];
        let mut objects = FakeObjects::new();

        assert_eq!(
            prepare_result_attachments(
                &mut provider,
                &mut caller,
                &requests,
                invocation,
                &mut objects,
                Deadline::new(50, 3),
            ),
            Ok(1)
        );
        assert_eq!(
            publish_result_attachments(&mut provider, &mut caller, invocation),
            Ok(1)
        );
        assert_eq!(caller.pending(), 1);
        assert_eq!(
            provider.resolve(moved, HandleType::File, READ),
            Err(KernelStatus::StaleHandle)
        );

        caller.close(observer, &mut objects).unwrap();
        assert_eq!(caller.pending(), 0);
        assert_eq!(objects.releases, 2);
    }
}
