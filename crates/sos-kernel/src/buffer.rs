//! 内核持有的不可变控制 Buffer 对象。
//!
//! 这是 [`ObjectRef`] 后面的第一个真实 typed object arena。每个槽拥有一个 exact
//! 授权字节窗口、object generation、revocation stamp 和 kernel reference count。
//! 字节在发布后不可变，因此 descriptor consumer 可以先校验长度再复制有界前缀，
//! 不与写者竞争。大块共享内存/DMA Buffer 后续仍复用 Buffer handle 契约，但必须由
//! MM backing 和显式 transfer state 支撑；不能把本控制面 snapshot 弱化成隐式共享写。

use crate::{
    capability::{map_grant_use_error, HandleTable, ObjectAccess, ObjectRef, BUFFER_READ},
    device::{DmaPinId, PinnedDmaBufferReceipt},
    lifecycle::{
        ProcessHandleTableAccess, ProcessPublicationAccess, StartCommitAuthority, StartFact,
    },
};
use security::{Deadline, GrantBounds, GrantCeiling, RevocationStamp, Rights};
use shared::kernel_abi::{
    CapInvokeRequest, HandleType, InvokeMode, KernelStatus, RawHandle,
    PROCESS_CONTROL_BUFFER_MAX_BYTES, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
    PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
};

#[derive(Clone, Copy)]
enum BufferContents<const BYTES: usize> {
    Control { bytes: [u8; BYTES], len: usize },
    DmaWindow { receipt: PinnedDmaBufferReceipt },
}

#[derive(Clone, Copy)]
enum BufferSlot<const BYTES: usize> {
    Vacant {
        next_generation: u32,
    },
    /// Kernel-private capacity reservation paired with one recoverable DMA pin journal. It has no
    /// ObjectRef or reference count and therefore cannot be observed through a HandleTable.
    DmaReserved {
        generation: u32,
        pin: DmaPinId,
    },
    Live {
        generation: u32,
        contents: BufferContents<BYTES>,
        references: u32,
        revocation: RevocationStamp,
        terminal_revoked: bool,
    },
    Retired,
}

/// Move-only witness for one invisible DMA Buffer slot. A retry may reconstruct this witness only
/// by presenting the same live pin generation retained in the arena journal.
#[must_use = "a DMA Buffer reservation must be committed or terminally aborted"]
pub(crate) struct PreparedDmaWindowPublication {
    slot: usize,
    generation: u32,
    pin: DmaPinId,
}

impl<const BYTES: usize> BufferSlot<BYTES> {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

/// 不可变 Buffer 窗口的固定容量 arena。
///
/// `N` 与 `BYTES` 是 kernel resource-policy 参数，不是 Native ABI 字段。创建 Buffer
/// 同时建立第一个 owned reference；把该 reference 发布进 HandleTable 是转移而非再加
/// 一次引用。Duplicate/Borrow/Delegate 走 [`ObjectAccess`] retain hook，Close 与
/// lifecycle teardown 走不可失败的 release hook。
pub struct BufferArena<const N: usize, const BYTES: usize> {
    slots: [BufferSlot<BYTES>; N],
}

/// Trusted local-uaccess seam for `ProcessSelf::SnapshotControlBuffer`.
///
/// Production must validate the complete range against `fact.address_space` and its current
/// resident user PTEs before opening a bounded SUM window. The local address is consumed by this
/// call and must never be retained in an object or recovery journal.
#[doc(hidden)]
pub trait ControlBufferSnapshotSource {
    fn copy_control_snapshot(
        &mut self,
        fact: StartFact,
        local_va: u64,
        output: &mut [u8],
    ) -> Result<(), KernelStatus>;
}

/// Host-testable composite for the first immutable control Buffer.
///
/// The production binary may route this only through its Active-BootGeneration joint gate, with
/// the real generation-local Buffer arena and fault-safe current-AddressSpace uaccess installed
/// together. Public visibility exists solely because the mechanism library and kernel binary are
/// separate Rust crates; the required authority arguments keep this from becoming ambient API.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[doc(hidden)]
pub fn snapshot_control_buffer<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    const TABLE_HANDLES: usize,
    const BUFFERS: usize,
    const BUFFER_BYTES: usize,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
    SOURCE: ControlBufferSnapshotSource,
>(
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
    caller: ObjectRef,
    table: &mut HandleTable<TABLE_HANDLES>,
    objects: &mut crate::objects::ObjectAuthority<
        BUFFERS,
        BUFFER_BYTES,
        DEVICES,
        DEVICE_ATTACHMENTS,
    >,
    source: &mut SOURCE,
    request: CapInvokeRequest,
    now: Deadline,
) -> Result<[u64; 3], KernelStatus> {
    if request.control.operation() != PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER
        || request.control.mode() != InvokeMode::Blocking
        || request.control.inline_count() != 2
        || request.control.attachment_count() != 0
        || request.descriptor != RawHandle::INVALID
        || !request.deadline.is_well_formed()
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let local_va = request.inline_words[0];
    let length = request.inline_words[1];
    if local_va == 0
        || length == 0
        || length > PROCESS_CONTROL_BUFFER_MAX_BYTES
        || length > BUFFER_BYTES as u64
        || local_va.checked_add(length).is_none()
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let requested_deadline = Deadline::new(request.deadline.ticks, request.deadline.clock_epoch);
    if requested_deadline.clock_epoch == 0 {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if requested_deadline.clock_epoch != now.clock_epoch {
        return Err(KernelStatus::ClockEpochMismatch);
    }
    if requested_deadline.ticks < now.ticks {
        return Err(KernelStatus::DeadlineExceeded);
    }
    if table.available() == 0 {
        return Err(KernelStatus::HandleTableFull);
    }

    let required = Rights::from_bits(PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER);
    let target = *table.resolve(request.target, HandleType::Process, required)?;
    if target.object != caller {
        return Err(KernelStatus::OperationDenied);
    }
    let fact = lifecycle.start_fact(caller)?;
    target
        .grant
        .permits(
            required,
            requested_deadline,
            1,
            lifecycle.live_process_revocation(caller)?,
        )
        .map_err(map_grant_use_error)?;
    if objects.buffer_available() == 0 {
        return Err(KernelStatus::ResourceExhausted);
    }

    let length = usize::try_from(length).map_err(|_| KernelStatus::InvalidDescriptor)?;
    let mut snapshot = [0u8; PROCESS_CONTROL_BUFFER_MAX_BYTES as usize];
    if let Err(status) = source.copy_control_snapshot(fact, local_va, &mut snapshot[..length]) {
        snapshot.fill(0);
        return Err(status);
    }
    let object = match objects.mint_buffer(&snapshot[..length]) {
        Ok(object) => object,
        Err(status) => {
            snapshot.fill(0);
            return Err(status);
        }
    };
    snapshot.fill(0);
    let revocation = match objects.current_revocation(object) {
        Ok(revocation) => revocation,
        Err(status) => {
            objects.release(object);
            return Err(status);
        }
    };
    let grant = GrantCeiling::new(
        GrantBounds::new(BUFFER_READ, requested_deadline, 0, 0),
        revocation,
    );
    match table.issue(object, grant) {
        Ok(handle) => Ok([handle.raw(), length as u64, 0]),
        Err(status) => {
            objects.release(object);
            Err(status)
        }
    }
}

impl<const N: usize, const BYTES: usize> BufferArena<N, BYTES> {
    pub const fn new() -> Self {
        assert!(N <= RawHandle::SLOT_MASK as usize + 1);
        Self {
            slots: [BufferSlot::fresh(); N],
        }
    }

    /// 同一 object-authority gate 内可用于创建新 Buffer generation 的槽数。
    /// Retired 槽永不重新进入可用集合。
    pub(crate) fn available(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| matches!(slot, BufferSlot::Vacant { .. }))
            .count()
    }

    /// 创建一个不可变授权窗口及其初始 owned reference。
    pub fn create(&mut self, bytes: &[u8]) -> Result<ObjectRef, KernelStatus> {
        if bytes.len() > BYTES {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let slot = self
            .slots
            .iter()
            .position(|slot| matches!(slot, BufferSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let generation = match self.slots[slot] {
            BufferSlot::Vacant { next_generation } => next_generation,
            BufferSlot::DmaReserved { .. } | BufferSlot::Live { .. } | BufferSlot::Retired => {
                unreachable!()
            }
        };
        let mut owned = [0u8; BYTES];
        owned[..bytes.len()].copy_from_slice(bytes);
        let object = ObjectRef::new(HandleType::Buffer, slot as u32, generation)
            .expect("live Buffer generation must be non-zero");
        let revocation = RawHandle::new(object.slot, object.generation, object.kind)
            .map(|handle| RevocationStamp::new(handle.raw(), 1))
            .ok_or(KernelStatus::ResourceExhausted)?;
        self.slots[slot] = BufferSlot::Live {
            generation,
            contents: BufferContents::Control {
                bytes: owned,
                len: bytes.len(),
            },
            references: 1,
            revocation,
            terminal_revoked: false,
        };
        Ok(object)
    }

    /// Reserve publication capacity before any HiveBase pin effect. If an earlier transport
    /// outcome was uncertain, the exact same pin reconstructs the witness instead of consuming a
    /// second Buffer slot.
    pub(crate) fn reserve_dma_window(
        &mut self,
        pin: DmaPinId,
    ) -> Result<PreparedDmaWindowPublication, KernelStatus> {
        if pin.generation == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if let Some((slot, generation)) =
            self.slots
                .iter()
                .enumerate()
                .find_map(|(slot, state)| match state {
                    BufferSlot::DmaReserved {
                        generation,
                        pin: found,
                    } if *found == pin => Some((slot, *generation)),
                    _ => None,
                })
        {
            return Ok(PreparedDmaWindowPublication {
                slot,
                generation,
                pin,
            });
        }
        let slot = self
            .slots
            .iter()
            .position(|slot| matches!(slot, BufferSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let generation = match self.slots[slot] {
            BufferSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!("selected DMA Buffer slot must be vacant"),
        };
        self.slots[slot] = BufferSlot::DmaReserved { generation, pin };
        Ok(PreparedDmaWindowPublication {
            slot,
            generation,
            pin,
        })
    }

    /// Publish the exact live pin into its pre-reserved Buffer slot. All fallible arena checks were
    /// completed by `reserve_dma_window`; the external pin commit precedes this infallible local
    /// visibility point.
    pub(crate) fn commit_dma_window(
        &mut self,
        prepared: PreparedDmaWindowPublication,
        receipt: PinnedDmaBufferReceipt,
    ) -> ObjectRef {
        assert_eq!(receipt.pin(), prepared.pin);
        assert!(matches!(
            self.slots[prepared.slot],
            BufferSlot::DmaReserved { generation, pin }
                if generation == prepared.generation && pin == prepared.pin
        ));
        let object = ObjectRef::new(
            HandleType::Buffer,
            prepared.slot as u32,
            prepared.generation,
        )
        .expect("reserved Buffer identity was bounded at arena construction");
        let revocation = RawHandle::new(object.slot, object.generation, object.kind)
            .map(|handle| RevocationStamp::new(handle.raw(), 1))
            .expect("reserved Buffer generation fits the Native handle partition");
        self.slots[prepared.slot] = BufferSlot::Live {
            generation: prepared.generation,
            contents: BufferContents::DmaWindow { receipt },
            references: 1,
            revocation,
            terminal_revoked: false,
        };
        object
    }

    /// Release a reservation only after the paired pin journal proved terminal zero effect.
    pub(crate) fn abort_dma_window(&mut self, prepared: PreparedDmaWindowPublication) {
        assert!(matches!(
            self.slots[prepared.slot],
            BufferSlot::DmaReserved { generation, pin }
                if generation == prepared.generation && pin == prepared.pin
        ));
        self.slots[prepared.slot] = BufferSlot::Vacant {
            next_generation: prepared.generation,
        };
    }

    pub(crate) fn dma_window_object(
        &self,
        receipt: PinnedDmaBufferReceipt,
    ) -> Result<Option<ObjectRef>, KernelStatus> {
        let mut found = None;
        for (slot, state) in self.slots.iter().copied().enumerate() {
            let BufferSlot::Live {
                generation,
                contents: BufferContents::DmaWindow { receipt: existing },
                terminal_revoked: false,
                ..
            } = state
            else {
                continue;
            };
            if existing != receipt {
                continue;
            }
            let object = ObjectRef::new(HandleType::Buffer, slot as u32, generation)
                .ok_or(KernelStatus::StalePermit)?;
            if found.replace(object).is_some() {
                return Err(KernelStatus::OperationDenied);
            }
        }
        Ok(found)
    }

    pub(crate) fn dma_window_receipt(
        &self,
        object: ObjectRef,
    ) -> Result<PinnedDmaBufferReceipt, KernelStatus> {
        let slot = self.locate(object)?;
        match self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::DmaWindow { receipt },
                terminal_revoked: false,
                ..
            } => Ok(receipt),
            BufferSlot::Live {
                terminal_revoked: true,
                ..
            } => Err(KernelStatus::OperationDenied),
            BufferSlot::Live {
                contents: BufferContents::Control { .. },
                ..
            } => Err(KernelStatus::WrongHandleType),
            BufferSlot::DmaReserved { .. } | BufferSlot::Vacant { .. } | BufferSlot::Retired => {
                unreachable!()
            }
        }
    }

    #[cfg(test)]
    fn create_with_revocation_for_test(
        &mut self,
        bytes: &[u8],
        revocation: RevocationStamp,
    ) -> Result<ObjectRef, KernelStatus> {
        let object = self.create(bytes)?;
        let slot = self.locate(object)?;
        match &mut self.slots[slot] {
            BufferSlot::Live {
                revocation: found, ..
            } => *found = revocation,
            BufferSlot::DmaReserved { .. } | BufferSlot::Vacant { .. } | BufferSlot::Retired => {
                unreachable!()
            }
        }
        Ok(object)
    }

    /// 推进 exact object 的 revocation epoch，禁止回绕。
    pub fn revoke(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        let slot = self.locate(object)?;
        let (revocation, terminal_revoked) = match &mut self.slots[slot] {
            BufferSlot::Live {
                revocation,
                terminal_revoked,
                ..
            } => (revocation, terminal_revoked),
            BufferSlot::DmaReserved { .. } | BufferSlot::Vacant { .. } | BufferSlot::Retired => {
                unreachable!()
            }
        };
        if *terminal_revoked {
            return Ok(());
        }
        if revocation.epoch == u64::MAX {
            // 没有下一 epoch 可以区分旧 grant；进入只可 release 的 fail-closed
            // 终态，不能让 max-epoch grant 永久保持可用。
            *terminal_revoked = true;
            return Ok(());
        }
        revocation.epoch += 1;
        Ok(())
    }

    pub fn reference_count(&self, object: ObjectRef) -> Result<u32, KernelStatus> {
        let slot = self.locate(object)?;
        match self.slots[slot] {
            BufferSlot::Live { references, .. } => Ok(references),
            BufferSlot::DmaReserved { .. } | BufferSlot::Vacant { .. } | BufferSlot::Retired => {
                unreachable!()
            }
        }
    }

    fn locate(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
        if object.kind != HandleType::Buffer {
            return Err(KernelStatus::WrongHandleType);
        }
        let slot = object.slot as usize;
        if slot >= N {
            return Err(KernelStatus::InvalidHandle);
        }
        match self.slots[slot] {
            BufferSlot::Live { generation, .. } if generation == object.generation => Ok(slot),
            BufferSlot::Vacant { next_generation: 1 }
            | BufferSlot::DmaReserved { generation: 1, .. } => Err(KernelStatus::InvalidHandle),
            BufferSlot::DmaReserved { .. }
            | BufferSlot::Live { .. }
            | BufferSlot::Vacant { .. } => Err(KernelStatus::StaleHandle),
            BufferSlot::Retired => Err(KernelStatus::StaleHandle),
        }
    }

    fn release_reference(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        let slot = self.locate(object)?;
        let (generation, destroy) = match &mut self.slots[slot] {
            BufferSlot::Live {
                generation,
                contents,
                references,
                ..
            } => {
                assert!(*references != 0, "live Buffer cannot have zero references");
                *references -= 1;
                if *references == 0 {
                    if let BufferContents::Control { bytes, .. } = contents {
                        bytes.fill(0);
                    }
                }
                (*generation, *references == 0)
            }
            BufferSlot::DmaReserved { .. } | BufferSlot::Vacant { .. } | BufferSlot::Retired => {
                unreachable!()
            }
        };
        if destroy {
            self.slots[slot] = if generation as u64 == RawHandle::GENERATION_MASK {
                BufferSlot::Retired
            } else {
                BufferSlot::Vacant {
                    next_generation: generation + 1,
                }
            };
        }
        Ok(())
    }
}

impl<const N: usize, const BYTES: usize> ObjectAccess for BufferArena<N, BYTES> {
    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        let slot = self.locate(object)?;
        match self.slots[slot] {
            BufferSlot::Live {
                revocation,
                terminal_revoked: false,
                ..
            } => Ok(revocation),
            BufferSlot::Live {
                terminal_revoked: true,
                ..
            } => Err(KernelStatus::OperationDenied),
            BufferSlot::DmaReserved { .. } | BufferSlot::Vacant { .. } | BufferSlot::Retired => {
                unreachable!()
            }
        }
    }

    fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
        let slot = self.locate(object)?;
        match self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::Control { len, .. },
                terminal_revoked: false,
                ..
            } => Ok(len),
            BufferSlot::Live {
                contents: BufferContents::DmaWindow { .. },
                terminal_revoked: false,
                ..
            } => Err(KernelStatus::WrongHandleType),
            BufferSlot::Live {
                terminal_revoked: true,
                ..
            } => Err(KernelStatus::OperationDenied),
            BufferSlot::DmaReserved { .. } | BufferSlot::Vacant { .. } | BufferSlot::Retired => {
                unreachable!()
            }
        }
    }

    fn read_buffer_exact(&self, object: ObjectRef, output: &mut [u8]) -> Result<(), KernelStatus> {
        let slot = self.locate(object)?;
        match &self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::Control { bytes, len, .. },
                terminal_revoked: false,
                ..
            } => {
                if output.len() > *len {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                output.copy_from_slice(&bytes[..output.len()]);
                Ok(())
            }
            BufferSlot::Live {
                contents: BufferContents::DmaWindow { .. },
                terminal_revoked: false,
                ..
            } => Err(KernelStatus::WrongHandleType),
            BufferSlot::Live {
                terminal_revoked: true,
                ..
            } => Err(KernelStatus::OperationDenied),
            BufferSlot::DmaReserved { .. } | BufferSlot::Vacant { .. } | BufferSlot::Retired => {
                unreachable!()
            }
        }
    }

    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        let slot = self.locate(object)?;
        match &mut self.slots[slot] {
            BufferSlot::Live {
                references,
                terminal_revoked: false,
                ..
            } => {
                *references = references
                    .checked_add(1)
                    .ok_or(KernelStatus::ResourceExhausted)?;
                Ok(())
            }
            BufferSlot::Live {
                terminal_revoked: true,
                ..
            } => Err(KernelStatus::OperationDenied),
            BufferSlot::DmaReserved { .. } | BufferSlot::Vacant { .. } | BufferSlot::Retired => {
                unreachable!()
            }
        }
    }

    fn release(&mut self, object: ObjectRef) {
        self.release_reference(object)
            .expect("ObjectAccess::release requires one exact live kernel reference");
    }
}

impl<const N: usize, const BYTES: usize> Default for BufferArena<N, BYTES> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{dispatch_cap_invoke, HandleTable, BUFFER_READ};
    use crate::lifecycle::{
        AssemblyRevision, LaunchOperationId, NoopPublication, StartCommitAuthority,
    };
    use crate::objects::ObjectAuthority;
    use security::{Deadline, GrantBounds, GrantCeiling, Rights};
    use shared::kernel_abi::{
        AbsoluteDeadline, CapInvokeControl, CapInvokeRequest, GrantRestriction, InvokeMode,
        OperationId, RawHandle, META_OPERATION_CLOSE, META_OPERATION_DUPLICATE,
        META_OPERATION_RESTRICT,
    };

    type Arena = BufferArena<2, 64>;
    const READ: Rights = Rights::from_bits(1);
    const WRITE: Rights = Rights::from_bits(2);
    type Life = StartCommitAuthority<1, 1, 1, 4, 1, 1, NoopPublication, 17>;
    type Objects = ObjectAuthority<2, { PROCESS_CONTROL_BUFFER_MAX_BYTES as usize }>;

    fn grant(rights: Rights, stamp: RevocationStamp) -> GrantCeiling {
        GrantCeiling::new(
            GrantBounds::new(rights, Deadline::new(100, 7), 64, 1),
            stamp,
        )
    }

    fn request(
        operation: OperationId,
        target: RawHandle,
        descriptor: RawHandle,
    ) -> CapInvokeRequest {
        CapInvokeRequest {
            target,
            control: CapInvokeControl::new(operation, InvokeMode::Blocking, 0, 0).unwrap(),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0; 2],
            descriptor,
        }
    }

    fn start_live(life: &mut Life) -> ObjectRef {
        let authority = life
            .mint_launch_authority(crate::lifecycle::testutil::fixture_scope(30))
            .unwrap();
        let launch = LaunchOperationId::new(30).unwrap();
        let assembly = AssemblyRevision::new(60).unwrap();
        let space = life
            .mint_sealed_address_space(crate::lifecycle::testutil::fixture_layout(launch, assembly))
            .unwrap();
        let words = crate::lifecycle::testutil::fixture_words(launch, assembly, 30);
        let mut source: HandleTable<4> = HandleTable::new();
        let prepared =
            crate::lifecycle::testutil::prepare_launch(life, &mut source, authority, space, &words)
                .unwrap();
        let permit = crate::lifecycle::testutil::resolve_ref(
            &source,
            prepared.permit,
            HandleType::StartPermit,
        )
        .unwrap();
        let plan = life
            .start_commit_preflight(
                &mut source,
                permit,
                &mut Objects::new(),
                Deadline::new(50, 3),
            )
            .unwrap();
        life.commit_start(&mut source, plan);
        crate::lifecycle::testutil::resolve_ref(&source, prepared.process, HandleType::Process)
            .unwrap()
    }

    fn process_grant(life: &Life, process: ObjectRef) -> GrantCeiling {
        GrantCeiling::new(
            GrantBounds::new(
                Rights::from_bits(PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER),
                Deadline::new(100, 3),
                1,
                0,
            ),
            life.live_process_revocation(process).unwrap(),
        )
    }

    fn snapshot_request(target: RawHandle, local_va: u64, bytes: u64) -> CapInvokeRequest {
        CapInvokeRequest {
            target,
            control: CapInvokeControl::new(
                PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
                InvokeMode::Blocking,
                2,
                0,
            )
            .unwrap(),
            deadline: AbsoluteDeadline::new(90, 3),
            inline_words: [local_va, bytes],
            descriptor: RawHandle::INVALID,
        }
    }

    struct FakeSnapshotSource {
        bytes: [u8; 8],
        calls: usize,
        observed: Option<(StartFact, u64)>,
        failure: Option<KernelStatus>,
    }

    impl FakeSnapshotSource {
        const fn new(bytes: [u8; 8]) -> Self {
            Self {
                bytes,
                calls: 0,
                observed: None,
                failure: None,
            }
        }
    }

    impl ControlBufferSnapshotSource for FakeSnapshotSource {
        fn copy_control_snapshot(
            &mut self,
            fact: StartFact,
            local_va: u64,
            output: &mut [u8],
        ) -> Result<(), KernelStatus> {
            self.calls += 1;
            self.observed = Some((fact, local_va));
            if let Some(status) = self.failure {
                return Err(status);
            }
            let bytes = self
                .bytes
                .get(..output.len())
                .ok_or(KernelStatus::InvalidUserBuffer)?;
            output.copy_from_slice(bytes);
            Ok(())
        }
    }

    #[test]
    fn immutable_window_reads_bounded_prefix_and_rejects_overrun() {
        let mut arena = Arena::new();
        let object = arena.create(&[1, 2, 3, 4]).unwrap();
        assert_eq!(arena.buffer_len(object), Ok(4));
        let mut prefix = [0; 2];
        arena.read_buffer_exact(object, &mut prefix).unwrap();
        assert_eq!(prefix, [1, 2]);
        assert_eq!(
            arena.read_buffer_exact(object, &mut [0; 5]),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn last_release_advances_object_generation_and_blocks_stale_reference() {
        let mut arena: BufferArena<1, 8> = BufferArena::new();
        let old = arena.create(&[0xaa]).unwrap();
        arena.retain(old).unwrap();
        assert_eq!(arena.reference_count(old), Ok(2));
        arena.release(old);
        assert_eq!(arena.reference_count(old), Ok(1));
        arena.release(old);
        assert_eq!(arena.buffer_len(old), Err(KernelStatus::StaleHandle));

        let fresh = arena.create(&[0xbb]).unwrap();
        assert_eq!(fresh.slot, old.slot);
        assert_eq!(fresh.generation, old.generation + 1);
        assert_eq!(arena.buffer_len(old), Err(KernelStatus::StaleHandle));
    }

    #[test]
    fn buffer_revocation_authority_is_derived_from_exact_object_generation() {
        let mut arena: BufferArena<1, 8> = BufferArena::new();
        let old = arena.create(&[0xaa]).unwrap();
        let old_revocation = arena.current_revocation(old).unwrap();
        arena.release(old);

        let fresh = arena.create(&[0xbb]).unwrap();
        let fresh_revocation = arena.current_revocation(fresh).unwrap();
        assert_ne!(fresh_revocation.authority, old_revocation.authority);
        assert_eq!(fresh_revocation.epoch, 1);
        assert_eq!(
            arena.current_revocation(old),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn process_self_snapshot_copies_once_and_publishes_immutable_buffer() {
        let mut life = Life::new(NoopPublication::new());
        let process = start_live(&mut life);
        let expected_fact = life.start_fact(process).unwrap();
        let mut table: HandleTable<3> = HandleTable::new();
        let process_self = table.issue(process, process_grant(&life, process)).unwrap();
        let mut objects = Objects::new();
        let mut source = FakeSnapshotSource::new([1, 2, 3, 4, 5, 6, 7, 8]);

        let words = snapshot_control_buffer(
            &life,
            process,
            &mut table,
            &mut objects,
            &mut source,
            snapshot_request(process_self, 0x4000, 4),
            Deadline::new(50, 3),
        )
        .unwrap();

        assert_eq!(words[1..], [4, 0]);
        assert_eq!(source.calls, 1);
        assert_eq!(source.observed, Some((expected_fact, 0x4000)));
        let buffer_handle = RawHandle::from_raw_unchecked(words[0]);
        let buffer = table
            .resolve(buffer_handle, HandleType::Buffer, BUFFER_READ)
            .unwrap()
            .object;
        assert_eq!(objects.buffer_len(buffer), Ok(4));
        let mut copied = [0u8; 4];
        objects.read_buffer_exact(buffer, &mut copied).unwrap();
        assert_eq!(copied, [1, 2, 3, 4]);

        source.bytes[..4].copy_from_slice(&[9, 9, 9, 9]);
        objects.read_buffer_exact(buffer, &mut copied).unwrap();
        assert_eq!(copied, [1, 2, 3, 4]);
        assert_eq!(table.occupied(), 2);
    }

    #[test]
    fn process_self_snapshot_preflight_failures_publish_nothing() {
        let mut life = Life::new(NoopPublication::new());
        let process = start_live(&mut life);
        let mut table: HandleTable<2> = HandleTable::new();
        let process_self = table.issue(process, process_grant(&life, process)).unwrap();
        let mut objects: ObjectAuthority<1, { PROCESS_CONTROL_BUFFER_MAX_BYTES as usize }> =
            ObjectAuthority::new();
        let occupied = objects.mint_buffer(b"occupied").unwrap();
        let mut source = FakeSnapshotSource::new([1; 8]);

        assert_eq!(
            snapshot_control_buffer(
                &life,
                process,
                &mut table,
                &mut objects,
                &mut source,
                snapshot_request(process_self, 0x4000, 4),
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(source.calls, 0);
        assert_eq!(table.occupied(), 1);
        assert_eq!(objects.buffer_references(occupied), Ok(1));

        objects.release(occupied);
        source.failure = Some(KernelStatus::InvalidUserBuffer);
        assert_eq!(
            snapshot_control_buffer(
                &life,
                process,
                &mut table,
                &mut objects,
                &mut source,
                snapshot_request(process_self, 0x4000, 4),
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::InvalidUserBuffer)
        );
        assert_eq!(source.calls, 1);
        assert_eq!(table.occupied(), 1);

        source.failure = None;
        let words = snapshot_control_buffer(
            &life,
            process,
            &mut table,
            &mut objects,
            &mut source,
            snapshot_request(process_self, 0x4000, 4),
            Deadline::new(50, 3),
        )
        .unwrap();
        let buffer = table
            .resolve(
                RawHandle::from_raw_unchecked(words[0]),
                HandleType::Buffer,
                BUFFER_READ,
            )
            .unwrap()
            .object;
        assert_eq!(buffer.slot, 0);
        assert_eq!(buffer.generation, 2);
    }

    #[test]
    fn process_self_snapshot_rejects_foreign_expired_and_full_table_before_copy() {
        let mut life = Life::new(NoopPublication::new());
        let process = start_live(&mut life);
        let mut table: HandleTable<3> = HandleTable::new();
        let process_self = table.issue(process, process_grant(&life, process)).unwrap();
        let foreign = ObjectRef::new(HandleType::Process, 99, 1).unwrap();
        let foreign_handle = table.issue(foreign, process_grant(&life, process)).unwrap();
        let mut objects: ObjectAuthority<1, { PROCESS_CONTROL_BUFFER_MAX_BYTES as usize }> =
            ObjectAuthority::new();
        let mut source = FakeSnapshotSource::new([1; 8]);

        assert_eq!(
            snapshot_control_buffer(
                &life,
                process,
                &mut table,
                &mut objects,
                &mut source,
                snapshot_request(foreign_handle, 0x4000, 4),
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::OperationDenied)
        );
        let mut expired = snapshot_request(process_self, 0x4000, 4);
        expired.deadline = AbsoluteDeadline::new(49, 3);
        assert_eq!(
            snapshot_control_buffer(
                &life,
                process,
                &mut table,
                &mut objects,
                &mut source,
                expired,
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::DeadlineExceeded)
        );

        let mut full: HandleTable<1> = HandleTable::new();
        let full_self = full.issue(process, process_grant(&life, process)).unwrap();
        assert_eq!(
            snapshot_control_buffer(
                &life,
                process,
                &mut full,
                &mut objects,
                &mut source,
                snapshot_request(full_self, 0x4000, 4),
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::HandleTableFull)
        );
        assert_eq!(source.calls, 0);
        assert_eq!(objects.buffer_available(), 1);
    }

    #[test]
    fn revocation_changes_epoch_without_wrapping_or_destroying_object() {
        let mut arena = Arena::new();
        let object = arena
            .create_with_revocation_for_test(&[1], RevocationStamp::new(8, u64::MAX - 1))
            .unwrap();
        assert_eq!(arena.revoke(object), Ok(()));
        assert_eq!(
            arena.current_revocation(object),
            Ok(RevocationStamp::new(8, u64::MAX))
        );
        assert_eq!(arena.revoke(object), Ok(()));
        assert_eq!(
            arena.current_revocation(object),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(arena.retain(object), Err(KernelStatus::OperationDenied));
        assert_eq!(arena.revoke(object), Ok(()));
        assert_eq!(arena.reference_count(object), Ok(1));
    }

    #[test]
    fn generation_exhaustion_retires_buffer_slot() {
        let mut arena: BufferArena<1, 8> = BufferArena::new();
        arena.slots[0] = BufferSlot::Vacant {
            next_generation: RawHandle::GENERATION_MASK as u32,
        };
        let last = arena.create(&[1]).unwrap();
        arena.release(last);
        assert_eq!(arena.create(&[2]), Err(KernelStatus::ResourceExhausted));
    }

    #[test]
    fn real_buffer_arena_drives_formal_meta_dispatch_and_reference_hooks() {
        let restriction = GrantRestriction {
            rights: READ.bits(),
            deadline_ticks: 90,
            operation_budget_ceiling: 32,
            deadline_epoch: 7,
            delegation_depth: 0,
            reserved: [0; 3],
        };
        let mut arena = Arena::new();
        let target_object = arena.create(&[0x55]).unwrap();
        let descriptor_object = arena.create(&restriction.to_le_bytes()).unwrap();
        let target_stamp = arena.current_revocation(target_object).unwrap();
        let descriptor_stamp = arena.current_revocation(descriptor_object).unwrap();
        let mut table: HandleTable<4> = HandleTable::new();
        let target = table
            .issue(
                target_object,
                grant(Rights::from_bits(READ.bits() | WRITE.bits()), target_stamp),
            )
            .unwrap();
        let descriptor = table
            .issue(descriptor_object, grant(BUFFER_READ, descriptor_stamp))
            .unwrap();

        let restricted = dispatch_cap_invoke(
            &mut table,
            &mut arena,
            request(META_OPERATION_RESTRICT, target, descriptor),
            Deadline::new(10, 7),
        );
        assert_eq!(restricted.words, [KernelStatus::Success as u64, 0, 0, 0]);
        assert_eq!(
            table.resolve(target, HandleType::Buffer, WRITE),
            Err(KernelStatus::OperationDenied)
        );

        let duplicated = dispatch_cap_invoke(
            &mut table,
            &mut arena,
            request(META_OPERATION_DUPLICATE, target, descriptor),
            Deadline::new(10, 7),
        );
        assert_eq!(duplicated.words[0], KernelStatus::Success as u64);
        let duplicate = RawHandle::from_raw_unchecked(duplicated.words[1]);
        assert_eq!(arena.reference_count(target_object), Ok(2));

        for handle in [duplicate, target, descriptor] {
            let closed = dispatch_cap_invoke(
                &mut table,
                &mut arena,
                request(META_OPERATION_CLOSE, handle, RawHandle::INVALID),
                Deadline::new(999, 99),
            );
            assert_eq!(closed.words, [KernelStatus::Success as u64, 0, 0, 0]);
        }
        assert_eq!(
            arena.reference_count(target_object),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            arena.reference_count(descriptor_object),
            Err(KernelStatus::StaleHandle)
        );
    }
}
