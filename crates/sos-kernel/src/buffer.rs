//! generation-local Buffer 对象与普通 bulk custody ledger。
//!
//! 每个槽拥有 exact object generation、revocation stamp 和 kernel reference count。
//! 控制 snapshot 发布后不可变；DmaWindow 只保存 live pin receipt；普通 bulk view 则绑定
//! SYSTEM MM sealed 的 MemoryObject/provider 投影，并以显式 custody journal 阻止 handle
//! transfer 绕过 PTE/TLB 权限。真实页表 mutation 仍属于 lifecycle/VM outer gate；本模块
//! 不从 receipt、wire 或 Buffer bytes 猜测映射已经完成。

use core::mem::MaybeUninit;

use crate::{
    capability::{map_grant_use_error, HandleTable, ObjectAccess, ObjectRef, BUFFER_READ},
    device::{DmaPinId, PinnedDmaBufferReceipt},
    endpoint::EndpointPublication,
    invocation::{BulkTerminalDisposition, InvocationTerminalCause},
    lifecycle::{
        AddressSpaceId, BootGenerationId, MappingRecord, PageShareMode, ProcessHandleTableAccess,
        ProcessPublicationAccess, StartCommitAuthority, StartFact,
    },
    vm,
};
use security::{Deadline, GrantBounds, GrantCeiling, RevocationStamp, Rights};
use shared::kernel_abi::{
    BufferLocalWindowObservation, BulkBufferProfileKey, CapInvokeRequest, HandleType, InvokeMode,
    KernelStatus, RawHandle, VirtualLayoutReservationId, BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE,
    PROCESS_CONTROL_BUFFER_MAX_BYTES, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
    PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
};

/// SYSTEM MM 对一个普通 bulk Buffer 做出的单目标、同 workspace 投影。
///
/// 这是 KernelMappingView 的有界派生事实，不是第二份 placement 权威。一个 Buffer generation
/// 只绑定一个 exact provider；同一 MemoryObject window 若要授权给不同 provider，MM 必须分别
/// 铸造 Buffer view，避免调用时按服务名或“当前版本”动态选择目标。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BulkBufferBinding {
    generation: BootGenerationId,
    request_id: u64,
    profile_key: BulkBufferProfileKey,
    grant_deadline: Deadline,
    owner: ObjectRef,
    owner_space: AddressSpaceId,
    owner_mapping: MappingRecord,
    window_offset: u64,
    length: u64,
    endpoint: ObjectRef,
    endpoint_epoch: u64,
    publication: EndpointPublication,
    provider: ObjectRef,
    provider_space: AddressSpaceId,
    provider_reservation: VirtualLayoutReservationId,
    provider_mapping: MappingRecord,
    /// SYSTEM MM seals one exact invocation-lifetime access shape into this generation.
    mode: PageShareMode,
}

/// A boot-owned source window for an imported peer Endpoint. There is no provider Process,
/// AddressSpace, reservation or PTE in this kernel; the receiver creates its own local window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PeerBulkBufferBinding {
    generation: BootGenerationId,
    request_id: u64,
    profile_key: BulkBufferProfileKey,
    grant_deadline: Deadline,
    owner: ObjectRef,
    owner_space: AddressSpaceId,
    owner_mapping: MappingRecord,
    endpoint: ObjectRef,
    mode: PageShareMode,
}

impl PeerBulkBufferBinding {
    pub(crate) fn new(
        generation: BootGenerationId,
        request_id: u64,
        profile_key: BulkBufferProfileKey,
        grant_deadline: Deadline,
        owner: ObjectRef,
        owner_space: AddressSpaceId,
        owner_mapping: MappingRecord,
        endpoint: ObjectRef,
        mode: PageShareMode,
    ) -> Result<Self, KernelStatus> {
        if request_id == 0
            || grant_deadline.clock_epoch == 0
            || owner.kind != HandleType::Process
            || endpoint.kind != HandleType::Endpoint
            || owner_mapping.generation == 0
            || !owner_mapping.read
            || owner_mapping.execute
            || vm::validate_page_range(owner_mapping.base, owner_mapping.size).is_err()
            || owner_mapping.population != crate::lifecycle::MappingPopulation::FullyMapped
            || !matches!(mode, PageShareMode::ReadBorrowed | PageShareMode::WriteTransferred)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(Self {
            generation,
            request_id,
            profile_key,
            grant_deadline,
            owner,
            owner_space,
            owner_mapping,
            endpoint,
            mode,
        })
    }

    pub(crate) const fn grant_deadline(self) -> Deadline { self.grant_deadline }
    pub(crate) const fn owner_mapping(self) -> MappingRecord { self.owner_mapping }
    pub(crate) const fn mode(self) -> PageShareMode { self.mode }

    pub(crate) fn source_copy_address(
        self,
        generation: BootGenerationId,
        owner: ObjectRef,
        owner_space: AddressSpaceId,
        endpoint: ObjectRef,
        deadline: Deadline,
        offset: u64,
        bytes: u64,
    ) -> Result<u64, KernelStatus> {
        if self.generation != generation
            || self.owner != owner
            || self.owner_space != owner_space
            || self.endpoint != endpoint
            || self.mode != PageShareMode::WriteTransferred
            || deadline.clock_epoch != self.grant_deadline.clock_epoch
            || deadline.ticks > self.grant_deadline.ticks
            || offset.checked_add(bytes).is_none_or(|end| end > self.owner_mapping.size)
        {
            return Err(KernelStatus::StalePermit);
        }
        self.owner_mapping.base.checked_add(offset).ok_or(KernelStatus::StalePermit)
    }
}

/// Receiver-local view of one peer call. The provider binds its own writable window on the
/// first Describe while running in its AddressSpace; the source window is never mapped here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeerReceiveBufferBinding {
    invocation: ObjectRef,
    provider: ObjectRef,
    provider_space: AddressSpaceId,
    bytes: u64,
    window: Option<BufferLocalWindowObservation>,
}

impl PeerReceiveBufferBinding {
    pub(crate) fn new(
        invocation: ObjectRef,
        provider: ObjectRef,
        provider_space: AddressSpaceId,
        bytes: u64,
    ) -> Result<Self, KernelStatus> {
        if invocation.kind != HandleType::Invocation || provider.kind != HandleType::Process
            || bytes == 0 || bytes > shared::local_workspace_channel::MAX_COPY_BYTES as u64
        { return Err(KernelStatus::InvalidDescriptor); }
        Ok(Self { invocation, provider, provider_space, bytes, window: None })
    }

    pub(crate) const fn invocation(self) -> ObjectRef { self.invocation }
    pub(crate) const fn provider(self) -> ObjectRef { self.provider }
    pub(crate) fn validate_target(self, invocation: ObjectRef, provider: ObjectRef,
        provider_space: AddressSpaceId) -> Result<(), KernelStatus> {
        if self.invocation != invocation || self.provider != provider || self.provider_space != provider_space {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }
    pub(crate) const fn bytes(self) -> u64 { self.bytes }
    pub(crate) const fn window(self) -> Option<BufferLocalWindowObservation> { self.window }
}

impl BulkBufferBinding {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_mm_authority(
        generation: BootGenerationId,
        request_id: u64,
        profile_key: BulkBufferProfileKey,
        grant_deadline: Deadline,
        owner: ObjectRef,
        owner_space: AddressSpaceId,
        owner_mapping: MappingRecord,
        window_offset: u64,
        length: u64,
        endpoint: ObjectRef,
        endpoint_epoch: u64,
        publication: EndpointPublication,
        provider: ObjectRef,
        provider_space: AddressSpaceId,
        provider_reservation: VirtualLayoutReservationId,
        provider_mapping: MappingRecord,
        mode: PageShareMode,
    ) -> Result<Self, KernelStatus> {
        let window_start = owner_mapping
            .base
            .checked_add(window_offset)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let window_end = window_offset
            .checked_add(length)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let object_page_offset = window_offset / vm::PAGE_SIZE;
        let mapping_pages = owner_mapping.size / vm::PAGE_SIZE;
        let provider_alignment_valid = provider_mapping.alignment == 0
            || (provider_mapping.alignment >= vm::PAGE_SIZE
                && provider_mapping.alignment.is_power_of_two()
                && provider_mapping.base & (provider_mapping.alignment - 1) == 0);
        let expected_provider_object_page = owner_mapping
            .binding
            .object_page_base
            .checked_add(object_page_offset);
        #[cfg(feature = "c4-memory-import")]
        let anonymous_secret = owner_mapping.population == crate::lifecycle::MappingPopulation::AnonymousReserved
            && owner_mapping.binding.security_class == shared::memory_security::MemorySecurityClass::SystemSecret
            && owner_mapping.binding.kind == crate::lifecycle::MappingObjectKind::Anonymous
            && owner_mapping.size == vm::PAGE_SIZE && window_offset == 0 && length == vm::PAGE_SIZE
            && mode == PageShareMode::WriteTransferred;
        #[cfg(not(feature = "c4-memory-import"))]
        let anonymous_secret = false;
        if request_id == 0
            || grant_deadline.clock_epoch == 0
            || owner.kind != HandleType::Process
            || provider.kind != HandleType::Process
            || owner == provider
            || owner_space == provider_space
            || endpoint.kind != HandleType::Endpoint
            || endpoint_epoch == 0
            || owner_mapping.generation == 0
            || !owner_mapping.read
            || owner_mapping.execute
            || vm::validate_page_range(owner_mapping.base, owner_mapping.size).is_err()
            || !matches!(
                owner_mapping.population,
                crate::lifecycle::MappingPopulation::FullyMapped
            ) && !anonymous_secret
            || window_offset % vm::PAGE_SIZE != 0
            || window_end > owner_mapping.size
            || vm::validate_page_range(window_start, length).is_err()
            || owner_mapping.charge_owner.workspace != owner_mapping.binding.workspace
            || owner_mapping
                .binding
                .object_page_base
                .checked_add(mapping_pages)
                .is_none()
            || owner_mapping
                .binding
                .object_page_base
                .checked_add(object_page_offset)
                .and_then(|base| base.checked_add(length / vm::PAGE_SIZE))
                .is_none()
            || provider_mapping.id == owner_mapping.id
            || provider_mapping.generation == 0
            || !provider_mapping.read
            || provider_mapping.write != matches!(mode, PageShareMode::WriteTransferred)
            || provider_mapping.execute
            || provider_mapping.content_sealed != owner_mapping.content_sealed
            || provider_mapping.size != length
            || vm::validate_page_range(provider_mapping.base, provider_mapping.size).is_err()
            || !provider_alignment_valid
            || provider_mapping.guard_low_size != 0
            || provider_mapping.guard_high_size != 0
            || !matches!(
                provider_mapping.population,
                crate::lifecycle::MappingPopulation::CustodyLatent
            )
            || provider_mapping.binding.object != owner_mapping.binding.object
            || Some(provider_mapping.binding.object_page_base) != expected_provider_object_page
            || provider_mapping.binding.kind != owner_mapping.binding.kind
            || provider_mapping.binding.share != owner_mapping.binding.share
            || provider_mapping.binding.security_class != owner_mapping.binding.security_class
            || provider_mapping.binding.security_scope != owner_mapping.binding.security_scope
            || provider_mapping.binding.workspace != owner_mapping.binding.workspace
            || provider_mapping.charge_owner != owner_mapping.charge_owner
            || provider_mapping.charge_owner.workspace != provider_mapping.binding.workspace
            || matches!(mode, PageShareMode::Private)
            || (matches!(mode, PageShareMode::WriteTransferred) && !owner_mapping.write)
            || !publication.is_well_formed()
            || publication.workspace_id != [owner_mapping.binding.workspace.raw(), 0]
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(Self {
            generation,
            request_id,
            profile_key,
            grant_deadline,
            owner,
            owner_space,
            owner_mapping,
            window_offset,
            length,
            endpoint,
            endpoint_epoch,
            publication,
            provider,
            provider_space,
            provider_reservation,
            provider_mapping,
            mode,
        })
    }

    pub(crate) const fn owner(self) -> ObjectRef {
        self.owner
    }

    pub(crate) const fn generation(self) -> BootGenerationId {
        self.generation
    }

    pub(crate) const fn request_id(self) -> u64 {
        self.request_id
    }

    pub(crate) const fn profile_key(self) -> BulkBufferProfileKey {
        self.profile_key
    }

    pub(crate) const fn grant_deadline(self) -> Deadline {
        self.grant_deadline
    }

    pub(crate) const fn owner_space(self) -> AddressSpaceId {
        self.owner_space
    }

    pub(crate) const fn owner_mapping(self) -> MappingRecord {
        self.owner_mapping
    }

    pub(crate) const fn window_offset(self) -> u64 {
        self.window_offset
    }

    pub(crate) const fn length(self) -> u64 {
        self.length
    }

    pub(crate) const fn provider(self) -> ObjectRef {
        self.provider
    }

    pub(crate) const fn provider_space(self) -> AddressSpaceId {
        self.provider_space
    }

    pub(crate) const fn provider_reservation(self) -> VirtualLayoutReservationId {
        self.provider_reservation
    }

    pub(crate) const fn provider_mapping(self) -> MappingRecord {
        self.provider_mapping
    }

    pub(crate) const fn mode(self) -> PageShareMode {
        self.mode
    }

    pub(crate) const fn endpoint(self) -> ObjectRef {
        self.endpoint
    }

    pub(crate) const fn endpoint_epoch(self) -> u64 {
        self.endpoint_epoch
    }

    pub(crate) const fn publication(self) -> EndpointPublication {
        self.publication
    }

    const fn owner_restored_access(self) -> BulkBufferMappingAccess {
        if self.owner_mapping.write {
            BulkBufferMappingAccess::ReadWrite
        } else {
            BulkBufferMappingAccess::ReadOnly
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BulkCustodyOperation {
    sequence: u64,
    invocation: ObjectRef,
    mode: PageShareMode,
    disposition: BulkTerminalDisposition,
    deadline: Deadline,
    revocation: RevocationStamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BulkTerminalAction {
    RestoreOwner,
    RevokeOwner,
}

fn bulk_terminal_action(
    disposition: BulkTerminalDisposition,
    cause: InvocationTerminalCause,
) -> Result<BulkTerminalAction, KernelStatus> {
    match disposition {
        BulkTerminalDisposition::NoBulk => Err(KernelStatus::OperationDenied),
        BulkTerminalDisposition::ReturnOnAnyTerminal => Ok(BulkTerminalAction::RestoreOwner),
        BulkTerminalDisposition::ConsumeOnAnyTerminal => Ok(BulkTerminalAction::RevokeOwner),
        BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke => Ok(match cause {
            InvocationTerminalCause::ProviderReply => BulkTerminalAction::RestoreOwner,
            InvocationTerminalCause::Cancel
            | InvocationTerminalCause::Deadline
            | InvocationTerminalCause::ProviderDeath
            | InvocationTerminalCause::OneWay
            | InvocationTerminalCause::TransportFailure => BulkTerminalAction::RevokeOwner,
        }),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BulkCustodyState {
    CallerOwned {
        next_sequence: u64,
    },
    Prepared(BulkCustodyOperation),
    Published(BulkCustodyOperation),
    Terminating {
        action: BulkTerminalAction,
        operation: BulkCustodyOperation,
    },
    TerminalClosed {
        action: BulkTerminalAction,
        operation: BulkCustodyOperation,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BulkBufferCustodyPhase {
    CallerOwned,
    Prepared,
    Published,
    Terminating,
    TerminalClosed,
    Revoked,
}

/// Mapping authority 对 custody PTE 状态的机械观察。它不是 Native ABI enum。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BulkBufferMappingAccess {
    Unmapped,
    ReadOnly,
    ReadWrite,
}

/// Prepare 已固定 exact Buffer/Invocation/provider route，但没有 PTE 或 handle 可见副作用。
/// token 不可复制；丢失后只能由同一 operation 的 arena journal 恢复。
#[derive(Debug, PartialEq, Eq)]
#[must_use = "prepared bulk Buffer custody must publish or abort"]
pub(crate) struct PreparedBulkBufferCustody {
    buffer: ObjectRef,
    binding: BulkBufferBinding,
    operation: BulkCustodyOperation,
}

impl PreparedBulkBufferCustody {
    pub(crate) const fn buffer(&self) -> ObjectRef {
        self.buffer
    }

    pub(crate) const fn binding(&self) -> BulkBufferBinding {
        self.binding
    }

    pub(crate) const fn invocation(&self) -> ObjectRef {
        self.operation.invocation
    }

    pub(crate) const fn operation_sequence(&self) -> u64 {
        self.operation.sequence
    }

    pub(crate) const fn mode(&self) -> PageShareMode {
        self.operation.mode
    }
}

/// Pre-effect reservation of the exact terminal action selected from the sealed disposition and
/// trusted terminal cause. It must be consumed by the mapping commit or explicitly aborted back
/// to the same Published journal before the outer authority gate returns an ordinary error.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "prepared bulk Buffer terminal must close its provider mapping"]
pub(crate) struct PreparedBulkBufferTerminal {
    buffer: ObjectRef,
    binding: BulkBufferBinding,
    operation: BulkCustodyOperation,
    action: BulkTerminalAction,
}

impl PreparedBulkBufferTerminal {
    pub(crate) const fn buffer(&self) -> ObjectRef {
        self.buffer
    }

    pub(crate) const fn binding(&self) -> BulkBufferBinding {
        self.binding
    }

    pub(crate) const fn invocation(&self) -> ObjectRef {
        self.operation.invocation
    }

    pub(crate) const fn operation_sequence(&self) -> u64 {
        self.operation.sequence
    }

    pub(crate) const fn mode(&self) -> PageShareMode {
        self.operation.mode
    }

    pub(crate) const fn action(&self) -> BulkTerminalAction {
        self.action
    }
}

/// Owner restriction/shootdown 与 provider mapping/shootdown 已由同一 live mapping authority
/// 完成的 move-only fact。它不能从 wire 或普通 Buffer bytes 解码。
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a bulk Buffer mapping publication receipt must be consumed exactly once"]
pub(crate) struct BulkBufferMappingPublicationReceipt {
    buffer: ObjectRef,
    operation: BulkCustodyOperation,
    owner_mapping: crate::lifecycle::MappingId,
    owner_mapping_generation: u32,
    provider_reservation: VirtualLayoutReservationId,
    owner_access: BulkBufferMappingAccess,
    provider_access: BulkBufferMappingAccess,
    page_count: u32,
    resident_set_digest: [u8; 32],
}

impl BulkBufferMappingPublicationReceipt {
    /// lifecycle/VM/resident composite 完成 exact-hart translation closure 后的唯一
    /// production 构造面。digest 绑定 canonical resident identity 顺序，不接受 wire
    /// 或 Buffer 内容提供的声明。
    pub(crate) fn from_lifecycle_mapping_closure(
        prepared: &PreparedBulkBufferCustody,
        page_count: u32,
        resident_set_digest: [u8; 32],
    ) -> Self {
        assert!(page_count > 0);
        assert!(resident_set_digest.iter().any(|byte| *byte != 0));
        let (owner_access, provider_access) = match prepared.operation.mode {
            PageShareMode::ReadBorrowed => (
                BulkBufferMappingAccess::ReadOnly,
                BulkBufferMappingAccess::ReadOnly,
            ),
            PageShareMode::WriteTransferred => (
                BulkBufferMappingAccess::Unmapped,
                BulkBufferMappingAccess::ReadWrite,
            ),
            PageShareMode::Private => {
                unreachable!("bulk custody Prepare rejects Private share mode")
            }
        };
        Self {
            buffer: prepared.buffer,
            operation: prepared.operation,
            owner_mapping: prepared.binding.owner_mapping.id,
            owner_mapping_generation: prepared.binding.owner_mapping.generation,
            provider_reservation: prepared.binding.provider_reservation,
            owner_access,
            provider_access,
            page_count,
            resident_set_digest,
        }
    }

    /// Host fixture 复用正式 receipt shape；production 只能调用上面的 lifecycle closure 构造面。
    #[cfg(test)]
    fn for_test_after_mapping_closure(prepared: &PreparedBulkBufferCustody) -> Self {
        Self::from_lifecycle_mapping_closure(
            prepared,
            (prepared.binding.length / vm::PAGE_SIZE) as u32,
            [0x5a; 32],
        )
    }
}

/// Provider mapping 已撤销并 shootdown，owner side access 已按 terminal action 固定后的
/// move-only fact。
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a bulk Buffer terminal receipt must be consumed exactly once"]
pub(crate) struct BulkBufferMappingTerminalReceipt {
    buffer: ObjectRef,
    operation: BulkCustodyOperation,
    action: BulkTerminalAction,
    owner_mapping: crate::lifecycle::MappingId,
    owner_mapping_generation: u32,
    provider_reservation: VirtualLayoutReservationId,
    owner_access: BulkBufferMappingAccess,
    provider_access: BulkBufferMappingAccess,
    page_count: u32,
    resident_set_digest: [u8; 32],
}

impl BulkBufferMappingTerminalReceipt {
    pub(crate) fn from_lifecycle_mapping_closure(
        prepared: &PreparedBulkBufferTerminal,
        page_count: u32,
        resident_set_digest: [u8; 32],
    ) -> Self {
        assert!(page_count > 0);
        assert!(resident_set_digest.iter().any(|byte| *byte != 0));
        Self {
            buffer: prepared.buffer,
            operation: prepared.operation,
            action: prepared.action,
            owner_mapping: prepared.binding.owner_mapping.id,
            owner_mapping_generation: prepared.binding.owner_mapping.generation,
            provider_reservation: prepared.binding.provider_reservation,
            owner_access: match prepared.action {
                BulkTerminalAction::RestoreOwner => prepared.binding.owner_restored_access(),
                BulkTerminalAction::RevokeOwner => BulkBufferMappingAccess::Unmapped,
            },
            provider_access: BulkBufferMappingAccess::Unmapped,
            page_count,
            resident_set_digest,
        }
    }

    /// Host-only state-machine witness; see the publication receipt above.
    #[cfg(test)]
    fn for_test_after_mapping_closure(prepared: &PreparedBulkBufferTerminal) -> Self {
        Self::from_lifecycle_mapping_closure(
            prepared,
            (prepared.binding.length / vm::PAGE_SIZE) as u32,
            [0xa5; 32],
        )
    }
}

/// Mapping closure 已完成、provider 已不可见，但 outer IPC gate 尚未发布返回 handle 或解除
/// owner 写冻结。持有的内部 reference 防止这条 crash-recovery 缝隙提前销毁 Buffer generation。
#[derive(Debug, PartialEq, Eq)]
#[must_use = "closed bulk Buffer terminal must finish after handle publication"]
pub(crate) struct ClosedBulkBufferTerminal {
    buffer: ObjectRef,
    operation: BulkCustodyOperation,
    action: BulkTerminalAction,
}

#[derive(Clone, Copy)]
enum BufferContents<const BYTES: usize> {
    Control {
        bytes: [u8; BYTES],
        len: usize,
    },
    DmaWindow {
        receipt: PinnedDmaBufferReceipt,
    },
    Bulk {
        binding: BulkBufferBinding,
        custody: BulkCustodyState,
    },
    PeerBulk { binding: PeerBulkBufferBinding },
    PeerReceive { binding: PeerReceiveBufferBinding },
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
    /// SYSTEM MM bulk composite 已预留 exact Buffer identity，但对象尚未发布。
    /// 同一 token 随后绑定唯一 runtime layout projection 并不可失败地提交 Live。
    BulkReserved {
        generation: u32,
        reservation: VirtualLayoutReservationId,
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

/// Move-only invisible bulk Buffer identity。Lifecycle runtime projection 必须引用
/// 这份 token 的 exact ObjectRef/reservation，而不能接受调用者自报 Buffer slot。
#[must_use = "a bulk Buffer reservation must be committed or aborted"]
pub(crate) struct PreparedBulkBufferPublication {
    slot: usize,
    generation: u32,
    reservation: VirtualLayoutReservationId,
    object: ObjectRef,
    revocation: RevocationStamp,
}

impl PreparedBulkBufferPublication {
    pub(crate) const fn object(&self) -> ObjectRef {
        self.object
    }

    pub(crate) const fn reservation(&self) -> VirtualLayoutReservationId {
        self.reservation
    }
}

impl<const BYTES: usize> BufferSlot<BYTES> {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

/// Buffer generation 与 custody journal 的固定容量 arena。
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
    if requested_deadline.ticks <= now.ticks {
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

    pub(crate) fn init_in_place(out: &mut MaybeUninit<Self>) {
        assert!(N <= RawHandle::SLOT_MASK as usize + 1);
        let this = out.as_mut_ptr();
        // SAFETY: each slot is initialized exactly once before publication.
        unsafe {
            let slots = core::ptr::addr_of_mut!((*this).slots).cast::<BufferSlot<BYTES>>();
            for index in 0..N {
                slots.add(index).write(BufferSlot::fresh());
            }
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

    fn allocate(&mut self, contents: BufferContents<BYTES>) -> Result<ObjectRef, KernelStatus> {
        let slot = self
            .slots
            .iter()
            .position(|slot| matches!(slot, BufferSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let generation = match self.slots[slot] {
            BufferSlot::Vacant { next_generation } => next_generation,
            BufferSlot::DmaReserved { .. }
            | BufferSlot::BulkReserved { .. }
            | BufferSlot::Live { .. }
            | BufferSlot::Retired => {
                unreachable!()
            }
        };
        let object = ObjectRef::new(HandleType::Buffer, slot as u32, generation)
            .expect("live Buffer generation must be non-zero");
        let revocation = RawHandle::new(object.slot, object.generation, object.kind)
            .map(|handle| RevocationStamp::new(handle.raw(), 1))
            .ok_or(KernelStatus::ResourceExhausted)?;
        self.slots[slot] = BufferSlot::Live {
            generation,
            contents,
            references: 1,
            revocation,
            terminal_revoked: false,
        };
        Ok(object)
    }

    /// 创建一个不可变授权窗口及其初始 owned reference。
    pub fn create(&mut self, bytes: &[u8]) -> Result<ObjectRef, KernelStatus> {
        if bytes.len() > BYTES {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut owned = [0u8; BYTES];
        owned[..bytes.len()].copy_from_slice(bytes);
        self.allocate(BufferContents::Control {
            bytes: owned,
            len: bytes.len(),
        })
    }

    /// 为 SYSTEM MM bulk composite 预留一个尚不可观察的 Buffer ObjectRef。reservation
    /// 已由同一 VirtualLayoutRegistry 产生；重复 reservation 即使占不同 Buffer 槽也拒绝。
    pub(crate) fn reserve_bulk(
        &mut self,
        reservation: VirtualLayoutReservationId,
    ) -> Result<PreparedBulkBufferPublication, KernelStatus> {
        if self.slots.iter().any(|slot| match slot {
            BufferSlot::BulkReserved {
                reservation: found, ..
            } => *found == reservation,
            BufferSlot::Live {
                contents: BufferContents::Bulk { binding, .. },
                ..
            } => binding.provider_reservation == reservation,
            _ => false,
        }) {
            return Err(KernelStatus::AlreadyCompleted);
        }
        let slot = self
            .slots
            .iter()
            .position(|slot| matches!(slot, BufferSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let generation = match self.slots[slot] {
            BufferSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!("selected bulk Buffer slot must be vacant"),
        };
        let object = ObjectRef::new(HandleType::Buffer, slot as u32, generation)
            .ok_or(KernelStatus::ResourceExhausted)?;
        let revocation = RawHandle::new(object.slot, object.generation, object.kind)
            .map(|handle| RevocationStamp::new(handle.raw(), 1))
            .ok_or(KernelStatus::ResourceExhausted)?;
        self.slots[slot] = BufferSlot::BulkReserved {
            generation,
            reservation,
        };
        Ok(PreparedBulkBufferPublication {
            slot,
            generation,
            reservation,
            object,
            revocation,
        })
    }

    /// Runtime layout projection 已绑定 exact reserved Buffer 后的不可失败发布。
    pub(crate) fn commit_bulk(
        &mut self,
        prepared: PreparedBulkBufferPublication,
        binding: BulkBufferBinding,
    ) -> ObjectRef {
        assert_eq!(binding.provider_reservation, prepared.reservation);
        assert!(matches!(
            self.slots[prepared.slot],
            BufferSlot::BulkReserved {
                generation,
                reservation,
            } if generation == prepared.generation && reservation == prepared.reservation
        ));
        self.slots[prepared.slot] = BufferSlot::Live {
            generation: prepared.generation,
            contents: BufferContents::Bulk {
                binding,
                custody: BulkCustodyState::CallerOwned { next_sequence: 1 },
            },
            references: 1,
            revocation: prepared.revocation,
            terminal_revoked: false,
        };
        prepared.object
    }

    /// Projection 明确失败且尚无外部 effect 时，归还同 generation 的 invisible slot。
    pub(crate) fn abort_bulk(&mut self, prepared: PreparedBulkBufferPublication) {
        assert!(matches!(
            self.slots[prepared.slot],
            BufferSlot::BulkReserved {
                generation,
                reservation,
            } if generation == prepared.generation && reservation == prepared.reservation
        ));
        self.slots[prepared.slot] = BufferSlot::Vacant {
            next_generation: prepared.generation,
        };
    }

    /// Host/mechanism helper：完整复用正式 reserve/commit primitive，不保留立即
    /// allocate 的第二条 bulk publication 路径。
    pub(crate) fn create_bulk(
        &mut self,
        binding: BulkBufferBinding,
    ) -> Result<ObjectRef, KernelStatus> {
        let prepared = self.reserve_bulk(binding.provider_reservation)?;
        Ok(self.commit_bulk(prepared, binding))
    }

    pub(crate) fn create_peer_bulk(
        &mut self,
        binding: PeerBulkBufferBinding,
    ) -> Result<ObjectRef, KernelStatus> {
        self.allocate(BufferContents::PeerBulk { binding })
    }

    pub(crate) fn create_peer_receive(
        &mut self,
        binding: PeerReceiveBufferBinding,
    ) -> Result<ObjectRef, KernelStatus> {
        self.allocate(BufferContents::PeerReceive { binding })
    }

    pub(crate) fn bind_peer_receive_window(
        &mut self,
        object: ObjectRef,
        provider: ObjectRef,
        provider_space: AddressSpaceId,
        gva: u64,
        length: u64,
    ) -> Result<BufferLocalWindowObservation, KernelStatus> {
        let slot = self.locate(object)?;
        let BufferSlot::Live {
            contents: BufferContents::PeerReceive { binding },
            terminal_revoked: false,
            ..
        } = &mut self.slots[slot] else { return Err(KernelStatus::WrongHandleType) };
        if binding.provider != provider || binding.provider_space != provider_space
            || length < binding.bytes
        { return Err(KernelStatus::OperationDenied); }
        let window = BufferLocalWindowObservation::new(
            gva, length, BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
        ).ok_or(KernelStatus::InvalidDescriptor)?;
        if binding.window.is_some_and(|existing| existing != window) {
            return Err(KernelStatus::StalePermit);
        }
        binding.window = Some(window);
        Ok(window)
    }

    pub(crate) fn peer_receive_binding(
        &self,
        object: ObjectRef,
    ) -> Result<PeerReceiveBufferBinding, KernelStatus> {
        let slot = self.locate(object)?;
        match self.slots[slot] {
            BufferSlot::Live { contents: BufferContents::PeerReceive { binding },
                terminal_revoked: false, .. } => Ok(binding),
            BufferSlot::Live { .. } => Err(KernelStatus::WrongHandleType),
            _ => unreachable!("located Buffer must be live"),
        }
    }

    pub(crate) fn peer_bulk_for_request(
        &self,
        generation: BootGenerationId,
        owner: ObjectRef,
        request_id: u64,
    ) -> Result<Option<(ObjectRef, PeerBulkBufferBinding)>, KernelStatus> {
        let mut found = None;
        for (slot, state) in self.slots.iter().copied().enumerate() {
            let BufferSlot::Live {
                generation: object_generation,
                contents: BufferContents::PeerBulk { binding },
                ..
            } = state else { continue };
            if binding.generation != generation
                || binding.owner != owner
                || binding.request_id != request_id
            {
                continue;
            }
            let object = ObjectRef::new(HandleType::Buffer, slot as u32, object_generation)
                .ok_or(KernelStatus::StalePermit)?;
            if found.replace((object, binding)).is_some() {
                return Err(KernelStatus::StalePermit);
            }
        }
        Ok(found)
    }

    pub(crate) fn peer_bulk_binding(
        &self,
        object: ObjectRef,
    ) -> Result<PeerBulkBufferBinding, KernelStatus> {
        let slot = self.locate(object)?;
        match self.slots[slot] {
            BufferSlot::Live { contents: BufferContents::PeerBulk { binding }, terminal_revoked: false, .. } => Ok(binding),
            BufferSlot::Live { contents: BufferContents::PeerBulk { .. }, .. } => Err(KernelStatus::OperationDenied),
            BufferSlot::Live { .. } => Err(KernelStatus::WrongHandleType),
            _ => unreachable!("located Buffer must be live"),
        }
    }

    pub(crate) fn bulk_custody_phase(
        &self,
        object: ObjectRef,
    ) -> Result<BulkBufferCustodyPhase, KernelStatus> {
        let slot = self.locate(object)?;
        match self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::Bulk { .. },
                terminal_revoked: true,
                ..
            } => Ok(BulkBufferCustodyPhase::Revoked),
            BufferSlot::Live {
                contents: BufferContents::Bulk { custody, .. },
                terminal_revoked: false,
                ..
            } => Ok(match custody {
                BulkCustodyState::CallerOwned { .. } => BulkBufferCustodyPhase::CallerOwned,
                BulkCustodyState::Prepared(_) => BulkBufferCustodyPhase::Prepared,
                BulkCustodyState::Published(_) => BulkBufferCustodyPhase::Published,
                BulkCustodyState::Terminating { .. } => BulkBufferCustodyPhase::Terminating,
                BulkCustodyState::TerminalClosed { .. } => BulkBufferCustodyPhase::TerminalClosed,
            }),
            BufferSlot::Live { .. } => Err(KernelStatus::WrongHandleType),
            BufferSlot::DmaReserved { .. }
            | BufferSlot::BulkReserved { .. }
            | BufferSlot::Vacant { .. }
            | BufferSlot::Retired => {
                unreachable!()
            }
        }
    }

    /// Return the sealed binding for a caller-owned bulk Buffer. This recovery-only witness
    /// leaves custody and references untouched; a terminally revoked caller-owned generation is
    /// still returned so an interrupted recovery can retry its exact release path.
    pub(crate) fn caller_owned_bulk_binding(
        &self,
        object: ObjectRef,
    ) -> Result<BulkBufferBinding, KernelStatus> {
        let slot = self.locate(object)?;
        match self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::Bulk { binding, custody },
                ..
            } => match custody {
                BulkCustodyState::CallerOwned { .. } => Ok(binding),
                BulkCustodyState::Prepared(_)
                | BulkCustodyState::Published(_)
                | BulkCustodyState::Terminating { .. }
                | BulkCustodyState::TerminalClosed { .. } => Err(KernelStatus::WrongState),
            },
            BufferSlot::Live { .. } => Err(KernelStatus::WrongHandleType),
            BufferSlot::DmaReserved { .. }
            | BufferSlot::BulkReserved { .. }
            | BufferSlot::Vacant { .. }
            | BufferSlot::Retired => unreachable!(),
        }
    }

    /// Mark an exact caller-owned bulk generation terminally revoked after its external mappings
    /// have already been torn down. This is idempotent for retries and preserves the Buffer
    /// reference until the normal owner release path consumes it.
    pub(crate) fn revoke_caller_owned_bulk(
        &mut self,
        object: ObjectRef,
        expected_binding: BulkBufferBinding,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(object)?;
        match &mut self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::Bulk { binding, custody },
                terminal_revoked,
                ..
            } if *binding == expected_binding => match custody {
                BulkCustodyState::CallerOwned { .. } => {
                    *terminal_revoked = true;
                    Ok(())
                }
                BulkCustodyState::Prepared(_)
                | BulkCustodyState::Published(_)
                | BulkCustodyState::Terminating { .. }
                | BulkCustodyState::TerminalClosed { .. } => Err(KernelStatus::WrongState),
            },
            BufferSlot::Live {
                contents: BufferContents::Bulk { .. },
                ..
            } => Err(KernelStatus::StalePermit),
            BufferSlot::Live { .. } => Err(KernelStatus::WrongHandleType),
            BufferSlot::DmaReserved { .. }
            | BufferSlot::BulkReserved { .. }
            | BufferSlot::Vacant { .. }
            | BufferSlot::Retired => unreachable!(),
        }
    }

    /// Describe the exact mapping already visible in the current provider AddressSpace.
    /// This does not acquire, extend or retain custody; callers must treat the returned GVA as
    /// invalid immediately after the invocation's terminal mapping closure begins.
    pub(crate) fn describe_local_bulk_window(
        &self,
        object: ObjectRef,
        provider: ObjectRef,
        provider_space: AddressSpaceId,
    ) -> Result<BufferLocalWindowObservation, KernelStatus> {
        let slot = self.locate(object)?;
        if let BufferSlot::Live {
            contents: BufferContents::PeerReceive { binding },
            terminal_revoked: false,
            ..
        } = self.slots[slot] {
            if binding.provider != provider || binding.provider_space != provider_space {
                return Err(KernelStatus::OperationDenied);
            }
            return binding.window.ok_or(KernelStatus::WrongState);
        }
        let (binding, custody, terminal_revoked) = match self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::Bulk { binding, custody },
                terminal_revoked,
                ..
            } => (binding, custody, terminal_revoked),
            BufferSlot::Live { .. } => return Err(KernelStatus::UnsupportedOperation),
            BufferSlot::DmaReserved { .. }
            | BufferSlot::BulkReserved { .. }
            | BufferSlot::Vacant { .. }
            | BufferSlot::Retired => unreachable!(),
        };
        if terminal_revoked {
            return Err(KernelStatus::StalePermit);
        }
        let BulkCustodyState::Published(operation) = custody else {
            return Err(KernelStatus::WrongState);
        };
        if provider != binding.provider() {
            return Err(KernelStatus::OperationDenied);
        }
        if provider_space != binding.provider_space() {
            return Err(KernelStatus::StalePermit);
        }
        if operation.mode != binding.mode() {
            return Err(KernelStatus::StalePermit);
        }
        let access = match operation.mode {
            PageShareMode::ReadBorrowed => BUFFER_RIGHT_READ,
            PageShareMode::WriteTransferred => BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
            PageShareMode::Private => return Err(KernelStatus::StalePermit),
        };
        let mapping = binding.provider_mapping();
        BufferLocalWindowObservation::new(mapping.base, binding.length(), access)
            .ok_or(KernelStatus::StalePermit)
    }

    /// Every retained participant binding matters, including unsubmitted and terminal rows.
    pub(crate) fn has_bulk_participant(&self, process: ObjectRef) -> Result<bool, KernelStatus> {
        if process.kind != HandleType::Process || process.generation == 0 {
            return Err(KernelStatus::WrongHandleType);
        }
        Ok(self.slots.iter().any(|slot| matches!(slot,
            BufferSlot::Live { contents: BufferContents::Bulk { binding, .. }, .. }
                if binding.owner == process || binding.provider == process)))
    }

    /// Locate the unique published/terminalizing bulk Buffer owned by one exact Invocation without
    /// exposing arena slots to IPC. M1 admits at most one; a second match is authority-state
    /// corruption and must fail closed before terminal or PTE effects.
    pub(crate) fn bulk_buffer_for_invocation(
        &self,
        invocation: ObjectRef,
    ) -> Result<Option<ObjectRef>, KernelStatus> {
        if invocation.kind != HandleType::Invocation || invocation.generation == 0 {
            return Err(KernelStatus::InvalidHandle);
        }
        let mut found = None;
        for (slot, state) in self.slots.iter().copied().enumerate() {
            let BufferSlot::Live {
                generation,
                contents: BufferContents::Bulk { custody, .. },
                ..
            } = state
            else {
                continue;
            };
            let operation = match custody {
                BulkCustodyState::Published(operation)
                | BulkCustodyState::Terminating { operation, .. }
                | BulkCustodyState::TerminalClosed { operation, .. }
                    if operation.invocation == invocation =>
                {
                    operation
                }
                BulkCustodyState::CallerOwned { .. }
                | BulkCustodyState::Prepared(_)
                | BulkCustodyState::Published(_)
                | BulkCustodyState::Terminating { .. }
                | BulkCustodyState::TerminalClosed { .. } => continue,
            };
            debug_assert_eq!(operation.invocation, invocation);
            let object = ObjectRef::new(HandleType::Buffer, slot as u32, generation)
                .expect("live Buffer generation is nonzero");
            if found.replace(object).is_some() {
                return Err(KernelStatus::OperationDenied);
            }
        }
        Ok(found)
    }

    /// The same original custody selection also supplies its immutable MM-created binding.
    pub(crate) fn bulk_binding_for_invocation(
        &self,
        invocation: ObjectRef,
    ) -> Result<Option<(ObjectRef, BulkBufferBinding)>, KernelStatus> {
        let Some(object) = self.bulk_buffer_for_invocation(invocation)? else { return Ok(None); };
        let slot = self.locate(object)?;
        let BufferSlot::Live { contents: BufferContents::Bulk { binding, .. }, .. } = self.slots[slot] else {
            return Err(KernelStatus::StalePermit);
        };
        Ok(Some((object, binding)))
    }

    /// Immediate Source reads require the original live Published custody, not the terminal
    /// selection used by cleanup. The sequence joins the lifecycle's exact published mapping.
    pub(crate) fn published_bulk_read_binding(
        &self,
        invocation: ObjectRef,
    ) -> Result<(ObjectRef, BulkBufferBinding, u64), KernelStatus> {
        let object = self.bulk_buffer_for_invocation(invocation)?
            .ok_or(KernelStatus::StalePermit)?;
        let slot = self.locate(object)?;
        match self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::Bulk {
                    binding,
                    custody: BulkCustodyState::Published(operation),
                },
                terminal_revoked: false,
                ..
            } if operation.invocation == invocation
                && operation.mode == PageShareMode::ReadBorrowed
                && binding.mode() == operation.mode => Ok((object, binding, operation.sequence)),
            _ => Err(KernelStatus::StalePermit),
        }
    }

    /// Recover the sole published object for one SYSTEM MM request identity. Profile, endpoint,
    /// provider layout and grant are compared by the outer op6 gate against the returned binding;
    /// a second match is authority corruption, not permission to choose one arbitrarily.
    pub(crate) fn bulk_buffer_for_request(
        &self,
        generation: BootGenerationId,
        owner: ObjectRef,
        request_id: u64,
    ) -> Result<Option<(ObjectRef, BulkBufferBinding)>, KernelStatus> {
        if owner.kind != HandleType::Process || request_id == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut found = None;
        for (slot, state) in self.slots.iter().copied().enumerate() {
            let BufferSlot::Live {
                generation: object_generation,
                contents: BufferContents::Bulk { binding, .. },
                ..
            } = state
            else {
                continue;
            };
            if binding.generation() != generation
                || binding.owner() != owner
                || binding.request_id() != request_id
            {
                continue;
            }
            let object = ObjectRef::new(HandleType::Buffer, slot as u32, object_generation)
                .expect("live Buffer generation is nonzero");
            if found.replace((object, binding)).is_some() {
                return Err(KernelStatus::OperationDenied);
            }
        }
        Ok(found)
    }

    /// Reserve the generation-local custody journal and one invisible internal reference. This
    /// method is effect-free with respect to PTEs and HandleTables; the outer IPC gate must reserve
    /// its target handle slot before calling it and abort both reservations together on failure.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_bulk_custody(
        &mut self,
        object: ObjectRef,
        caller: ObjectRef,
        caller_space: AddressSpaceId,
        invocation: ObjectRef,
        endpoint: ObjectRef,
        endpoint_epoch: u64,
        publication: EndpointPublication,
        provider: ObjectRef,
        provider_space: AddressSpaceId,
        disposition: BulkTerminalDisposition,
        deadline: Deadline,
        now: Deadline,
    ) -> Result<PreparedBulkBufferCustody, KernelStatus> {
        if invocation.kind != HandleType::Invocation || deadline.clock_epoch == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if deadline.clock_epoch != now.clock_epoch {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        if deadline.ticks <= now.ticks {
            return Err(KernelStatus::DeadlineExceeded);
        }
        let slot = self.locate(object)?;
        let (binding, revocation, custody, terminal_revoked) = match self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::Bulk { binding, custody },
                revocation,
                terminal_revoked,
                ..
            } => (binding, revocation, custody, terminal_revoked),
            BufferSlot::Live { .. } => return Err(KernelStatus::WrongHandleType),
            BufferSlot::DmaReserved { .. }
            | BufferSlot::BulkReserved { .. }
            | BufferSlot::Vacant { .. }
            | BufferSlot::Retired => {
                unreachable!()
            }
        };
        if terminal_revoked {
            return Err(KernelStatus::OperationDenied);
        }
        let mode = binding.mode();
        if disposition == BulkTerminalDisposition::ConsumeOnAnyTerminal
            && (mode != PageShareMode::WriteTransferred
                || binding.owner_mapping().binding.security_class != shared::memory_security::MemorySecurityClass::SystemSecret)
        { return Err(KernelStatus::OperationDenied); }
        if disposition == BulkTerminalDisposition::NoBulk
            || (disposition == BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke
                && mode != PageShareMode::WriteTransferred)
        {
            return Err(KernelStatus::OperationDenied);
        }
        if caller != binding.owner
            || caller_space != binding.owner_space
            || endpoint != binding.endpoint
            || endpoint_epoch != binding.endpoint_epoch
            || publication != binding.publication
            || provider != binding.provider
            || provider_space != binding.provider_space
        {
            return Err(KernelStatus::OperationDenied);
        }
        if let BulkCustodyState::Prepared(operation) = custody {
            if operation.invocation == invocation
                && operation.mode == mode
                && operation.disposition == disposition
                && operation.deadline == deadline
                && operation.revocation == revocation
            {
                return Ok(PreparedBulkBufferCustody {
                    buffer: object,
                    binding,
                    operation,
                });
            }
            return Err(KernelStatus::WrongState);
        }
        let BulkCustodyState::CallerOwned { next_sequence } = custody else {
            return Err(KernelStatus::WrongState);
        };
        if next_sequence == u64::MAX {
            return Err(KernelStatus::ResourceExhausted);
        }
        let operation = BulkCustodyOperation {
            sequence: next_sequence,
            invocation,
            mode,
            disposition,
            deadline,
            revocation,
        };
        match &mut self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::Bulk { custody, .. },
                references,
                ..
            } => {
                *references = references
                    .checked_add(1)
                    .ok_or(KernelStatus::ResourceExhausted)?;
                *custody = BulkCustodyState::Prepared(operation);
            }
            _ => unreachable!("located bulk Buffer must remain live"),
        }
        Ok(PreparedBulkBufferCustody {
            buffer: object,
            binding,
            operation,
        })
    }

    pub(crate) fn abort_bulk_custody(
        &mut self,
        prepared: PreparedBulkBufferCustody,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(prepared.buffer)?;
        match &mut self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::Bulk { binding, custody },
                ..
            } if *binding == prepared.binding
                && *custody == BulkCustodyState::Prepared(prepared.operation) =>
            {
                *custody = BulkCustodyState::CallerOwned {
                    next_sequence: prepared.operation.sequence + 1,
                };
            }
            BufferSlot::Live {
                contents: BufferContents::Bulk { .. },
                ..
            } => return Err(KernelStatus::StalePermit),
            BufferSlot::Live { .. } => return Err(KernelStatus::WrongHandleType),
            _ => unreachable!("located Buffer must remain live"),
        }
        self.release_reference(prepared.buffer)
    }

    /// Last fallible gate before owner PTE restriction/provider PTE publication. The outer
    /// transaction must hold the same generation-local mutation lock from this check through VM
    /// closure and `commit_bulk_custody_publication`.
    pub(crate) fn preflight_bulk_custody_publication(
        &self,
        prepared: &PreparedBulkBufferCustody,
        now: Deadline,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(prepared.buffer)?;
        if now.clock_epoch != prepared.operation.deadline.clock_epoch {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        if now.ticks >= prepared.operation.deadline.ticks {
            return Err(KernelStatus::DeadlineExceeded);
        }
        match self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::Bulk { binding, custody },
                revocation,
                terminal_revoked: false,
                ..
            } if binding == prepared.binding
                && custody == BulkCustodyState::Prepared(prepared.operation)
                && revocation == prepared.operation.revocation =>
            {
                Ok(())
            }
            BufferSlot::Live {
                contents: BufferContents::Bulk { .. },
                ..
            } => Err(KernelStatus::StalePermit),
            BufferSlot::Live { .. } => Err(KernelStatus::WrongHandleType),
            _ => unreachable!("located Buffer must remain live"),
        }
    }

    /// Consume the already committed mapping closure and cross the sole provider-visibility state
    /// boundary. Every comparison below was performed by `preflight`; divergence under the same
    /// outer mutation lock is a kernel invariant failure, not a recoverable syscall error.
    pub(crate) fn commit_bulk_custody_publication(
        &mut self,
        prepared: PreparedBulkBufferCustody,
        receipt: BulkBufferMappingPublicationReceipt,
    ) {
        let slot = self
            .locate(prepared.buffer)
            .expect("preflighted bulk Buffer must remain live");
        let expected_mapping = prepared.binding.owner_mapping;
        assert_eq!(receipt.buffer, prepared.buffer);
        assert_eq!(receipt.operation, prepared.operation);
        assert_eq!(receipt.owner_mapping, expected_mapping.id);
        assert_eq!(
            receipt.owner_mapping_generation,
            expected_mapping.generation
        );
        assert_eq!(
            receipt.provider_reservation,
            prepared.binding.provider_reservation
        );
        let expected_access = match prepared.operation.mode {
            PageShareMode::ReadBorrowed => (
                BulkBufferMappingAccess::ReadOnly,
                BulkBufferMappingAccess::ReadOnly,
            ),
            PageShareMode::WriteTransferred => (
                BulkBufferMappingAccess::Unmapped,
                BulkBufferMappingAccess::ReadWrite,
            ),
            PageShareMode::Private => unreachable!("Prepare rejected Private custody"),
        };
        assert_eq!(
            (receipt.owner_access, receipt.provider_access),
            expected_access
        );
        assert_eq!(
            receipt.page_count as u64 * vm::PAGE_SIZE,
            prepared.binding.length
        );
        assert!(receipt.resident_set_digest.iter().any(|byte| *byte != 0));
        match &mut self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::Bulk { binding, custody },
                revocation,
                terminal_revoked: false,
                ..
            } if *binding == prepared.binding
                && *custody == BulkCustodyState::Prepared(prepared.operation)
                && *revocation == prepared.operation.revocation =>
            {
                *custody = BulkCustodyState::Published(prepared.operation);
            }
            _ => panic!("preflighted bulk publication drifted inside one mutation gate"),
        }
    }

    /// Enter the only legal post-publication cleanup path. Exact retry reconstructs the token;
    /// stale invocation identity cannot cancel another operation after slot reuse.
    pub(crate) fn prepare_bulk_buffer_terminal(
        &mut self,
        object: ObjectRef,
        invocation: ObjectRef,
        cause: InvocationTerminalCause,
    ) -> Result<PreparedBulkBufferTerminal, KernelStatus> {
        let slot = self.locate(object)?;
        match &mut self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::Bulk { binding, custody },
                ..
            } => {
                let operation = match *custody {
                    BulkCustodyState::Published(operation)
                        if operation.invocation == invocation =>
                    {
                        let action = bulk_terminal_action(operation.disposition, cause)?;
                        *custody = BulkCustodyState::Terminating { action, operation };
                        operation
                    }
                    BulkCustodyState::Terminating {
                        action: current_action,
                        operation,
                    } if operation.invocation == invocation
                        && current_action
                            == bulk_terminal_action(operation.disposition, cause)? =>
                    {
                        operation
                    }
                    _ => return Err(KernelStatus::WrongState),
                };
                Ok(PreparedBulkBufferTerminal {
                    buffer: object,
                    binding: *binding,
                    action: bulk_terminal_action(operation.disposition, cause)?,
                    operation,
                })
            }
            BufferSlot::Live { .. } => Err(KernelStatus::WrongHandleType),
            _ => unreachable!("located Buffer must remain live"),
        }
    }

    #[cfg(test)]
    pub(crate) fn prepare_bulk_buffer_terminal_for_test(
        &mut self,
        object: ObjectRef,
        invocation: ObjectRef,
        action: BulkTerminalAction,
    ) -> Result<PreparedBulkBufferTerminal, KernelStatus> {
        self.prepare_bulk_buffer_terminal_with_action(object, invocation, action)
    }

    fn prepare_bulk_buffer_terminal_with_action(
        &mut self,
        object: ObjectRef,
        invocation: ObjectRef,
        action: BulkTerminalAction,
    ) -> Result<PreparedBulkBufferTerminal, KernelStatus> {
        let slot = self.locate(object)?;
        match &mut self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::Bulk { binding, custody },
                ..
            } => {
                if action == BulkTerminalAction::RevokeOwner
                    && !matches!(binding.mode(), PageShareMode::WriteTransferred)
                {
                    return Err(KernelStatus::OperationDenied);
                }
                let operation = match *custody {
                    BulkCustodyState::Published(operation)
                        if operation.invocation == invocation =>
                    {
                        *custody = BulkCustodyState::Terminating { action, operation };
                        operation
                    }
                    BulkCustodyState::Terminating {
                        action: current_action,
                        operation,
                    } if current_action == action && operation.invocation == invocation => {
                        operation
                    }
                    _ => return Err(KernelStatus::WrongState),
                };
                Ok(PreparedBulkBufferTerminal {
                    buffer: object,
                    binding: *binding,
                    operation,
                    action,
                })
            }
            BufferSlot::Live { .. } => Err(KernelStatus::WrongHandleType),
            _ => unreachable!("located Buffer must remain live"),
        }
    }

    pub(crate) fn preflight_bulk_buffer_terminal(
        &self,
        prepared: &PreparedBulkBufferTerminal,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(prepared.buffer)?;
        match self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::Bulk { binding, custody },
                ..
            } if binding == prepared.binding
                && custody
                    == BulkCustodyState::Terminating {
                        action: prepared.action,
                        operation: prepared.operation,
                    } =>
            {
                Ok(())
            }
            BufferSlot::Live {
                contents: BufferContents::Bulk { .. },
                ..
            } => Err(KernelStatus::StalePermit),
            BufferSlot::Live { .. } => Err(KernelStatus::WrongHandleType),
            _ => unreachable!("located Buffer must remain live"),
        }
    }

    /// Terminal selection prepared but no mapping/PTE effect committed yet. Restore the exact
    /// Published journal so a later trusted terminal cause can re-select the owner action.
    pub(crate) fn abort_bulk_buffer_terminal(&mut self, prepared: PreparedBulkBufferTerminal) {
        let slot = self
            .locate(prepared.buffer)
            .expect("prepared bulk terminal Buffer must remain live until abort");
        match &mut self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::Bulk { binding, custody },
                ..
            } if *binding == prepared.binding
                && *custody
                    == BulkCustodyState::Terminating {
                        action: prepared.action,
                        operation: prepared.operation,
                    } =>
            {
                *custody = BulkCustodyState::Published(prepared.operation);
            }
            _ => panic!("prepared bulk terminal drifted before pre-effect abort"),
        }
    }

    /// Provider mapping is already gone and the exact terminal mapping result is fixed. Keep the
    /// internal reference until the outer IPC gate has closed the provider handle and published
    /// the terminal visibility result.
    pub(crate) fn commit_bulk_buffer_terminal(
        &mut self,
        prepared: PreparedBulkBufferTerminal,
        receipt: BulkBufferMappingTerminalReceipt,
    ) -> ClosedBulkBufferTerminal {
        let slot = self
            .locate(prepared.buffer)
            .expect("preflighted bulk Buffer must remain live");
        let expected_mapping = prepared.binding.owner_mapping;
        assert_eq!(receipt.buffer, prepared.buffer);
        assert_eq!(receipt.operation, prepared.operation);
        assert_eq!(receipt.action, prepared.action);
        assert_eq!(receipt.owner_mapping, expected_mapping.id);
        assert_eq!(
            receipt.owner_mapping_generation,
            expected_mapping.generation
        );
        assert_eq!(
            receipt.provider_reservation,
            prepared.binding.provider_reservation
        );
        let expected_owner_access = match prepared.action {
            BulkTerminalAction::RestoreOwner => prepared.binding.owner_restored_access(),
            BulkTerminalAction::RevokeOwner => BulkBufferMappingAccess::Unmapped,
        };
        assert_eq!(receipt.owner_access, expected_owner_access);
        assert_eq!(receipt.provider_access, BulkBufferMappingAccess::Unmapped);
        assert_eq!(
            receipt.page_count as u64 * vm::PAGE_SIZE,
            prepared.binding.length
        );
        assert!(receipt.resident_set_digest.iter().any(|byte| *byte != 0));
        match &mut self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::Bulk { binding, custody },
                ..
            } if *binding == prepared.binding
                && *custody
                    == BulkCustodyState::Terminating {
                        action: prepared.action,
                        operation: prepared.operation,
                    } =>
            {
                *custody = BulkCustodyState::TerminalClosed {
                    action: prepared.action,
                    operation: prepared.operation,
                };
            }
            _ => panic!("preflighted bulk terminal drifted inside one mutation gate"),
        }
        ClosedBulkBufferTerminal {
            buffer: prepared.buffer,
            operation: prepared.operation,
            action: prepared.action,
        }
    }

    pub(crate) fn preflight_close_bulk_buffer_terminal(
        &self,
        closed: &ClosedBulkBufferTerminal,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(closed.buffer)?;
        match self.slots[slot] {
            BufferSlot::Live {
                contents:
                    BufferContents::Bulk {
                        custody: BulkCustodyState::TerminalClosed { action, operation },
                        ..
                    },
                references,
                ..
            } if action == closed.action && operation == closed.operation && references != 0 => {
                Ok(())
            }
            BufferSlot::Live {
                contents: BufferContents::Bulk { .. },
                ..
            } => Err(KernelStatus::StalePermit),
            BufferSlot::Live { .. } => Err(KernelStatus::WrongHandleType),
            _ => unreachable!("located Buffer must remain live"),
        }
    }

    /// Final local step, called only after the generic capability transaction has published the
    /// terminal visibility result or removed the borrowed provider handle. This releases the
    /// invisible custody reference and advances the operation high-water without wrapping.
    pub(crate) fn close_bulk_buffer_terminal(&mut self, closed: ClosedBulkBufferTerminal) {
        let slot = self
            .locate(closed.buffer)
            .expect("preflighted terminal-closed Buffer must remain live");
        match &mut self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::Bulk { custody, .. },
                terminal_revoked,
                ..
            } if *custody
                == BulkCustodyState::TerminalClosed {
                    action: closed.action,
                    operation: closed.operation,
                } =>
            {
                *custody = BulkCustodyState::CallerOwned {
                    next_sequence: closed.operation.sequence + 1,
                };
                if closed.action == BulkTerminalAction::RevokeOwner {
                    *terminal_revoked = true;
                }
            }
            _ => panic!("preflighted terminal-closed Buffer drifted before final publication"),
        }
        self.release_reference(closed.buffer)
            .expect("terminal-closed bulk custody holds one exact internal reference");
    }

    /// Mapping mutation crossed a point whose teardown cannot yet be proved. New grants and new
    /// custody operations fail closed, while the exact in-flight journal and internal reference
    /// remain available to D90/provider-death recovery.
    pub(crate) fn quarantine_bulk_custody(
        &mut self,
        object: ObjectRef,
        invocation: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(object)?;
        match &mut self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::Bulk { custody, .. },
                terminal_revoked,
                ..
            } => match custody {
                BulkCustodyState::Prepared(operation)
                | BulkCustodyState::Published(operation)
                | BulkCustodyState::Terminating { operation, .. }
                | BulkCustodyState::TerminalClosed { operation, .. }
                    if operation.invocation == invocation =>
                {
                    *terminal_revoked = true;
                    Ok(())
                }
                _ => Err(KernelStatus::StalePermit),
            },
            BufferSlot::Live { .. } => Err(KernelStatus::WrongHandleType),
            _ => unreachable!("located Buffer must remain live"),
        }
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
                contents: BufferContents::Control { .. } | BufferContents::Bulk { .. }
                    | BufferContents::PeerBulk { .. } | BufferContents::PeerReceive { .. },
                ..
            } => Err(KernelStatus::WrongHandleType),
            BufferSlot::DmaReserved { .. }
            | BufferSlot::BulkReserved { .. }
            | BufferSlot::Vacant { .. }
            | BufferSlot::Retired => {
                unreachable!()
            }
        }
    }

    /// Find the first still-live DMA window owned by `driver`, while validating that every
    /// window owned by it belongs to the requested boot generation.  Terminal records remain in
    /// the arena until their last reference is released, so they must participate in the
    /// generation check even though they are not returned as candidates.
    pub(crate) fn custodian_dma_window_to_revoke(
        &self,
        generation: BootGenerationId,
        driver: ObjectRef,
    ) -> Result<Option<ObjectRef>, KernelStatus> {
        let mut candidate = None;
        for (slot, state) in self.slots.iter().copied().enumerate() {
            let BufferSlot::Live {
                generation: object_generation,
                contents: BufferContents::DmaWindow { receipt },
                terminal_revoked,
                ..
            } = state
            else {
                continue;
            };
            if receipt.custodian() != driver {
                continue;
            }
            if receipt.boot_generation() != generation {
                return Err(KernelStatus::StalePermit);
            }
            if terminal_revoked {
                continue;
            }
            let object = ObjectRef::new(HandleType::Buffer, slot as u32, object_generation)
                .ok_or(KernelStatus::StalePermit)?;
            if candidate.is_none() {
                candidate = Some(object);
            }
        }
        Ok(candidate)
    }

    /// Mark the exact DMA window receipt terminally revoked. Existing handles keep their
    /// references until ordinary table closure; the separate pin journal owns backing cleanup.
    pub(crate) fn revoke_dma_window(
        &mut self,
        object: ObjectRef,
        receipt: PinnedDmaBufferReceipt,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate(object)?;
        match &mut self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::DmaWindow { receipt: existing },
                terminal_revoked,
                ..
            } if *existing == receipt => {
                *terminal_revoked = true;
                Ok(())
            }
            BufferSlot::Live {
                contents: BufferContents::DmaWindow { .. },
                ..
            } => Err(KernelStatus::StalePermit),
            BufferSlot::Live { .. } => Err(KernelStatus::WrongHandleType),
            BufferSlot::DmaReserved { .. }
            | BufferSlot::BulkReserved { .. }
            | BufferSlot::Vacant { .. }
            | BufferSlot::Retired => unreachable!(),
        }
    }

    pub(crate) fn has_live_custodian_dma_window(&self, driver: ObjectRef) -> bool {
        self.slots.iter().any(|state| {
            matches!(
                state,
                BufferSlot::Live {
                    contents: BufferContents::DmaWindow { receipt },
                    terminal_revoked: false,
                    ..
                } if receipt.custodian() == driver
            )
        })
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
            BufferSlot::DmaReserved { .. }
            | BufferSlot::BulkReserved { .. }
            | BufferSlot::Vacant { .. }
            | BufferSlot::Retired => {
                unreachable!()
            }
        }
        Ok(object)
    }

    /// 推进 exact object 的 revocation epoch，禁止回绕。
    pub fn revoke(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        let slot = self.locate(object)?;
        if matches!(
            self.slots[slot],
            BufferSlot::Live {
                contents: BufferContents::Bulk {
                    custody: BulkCustodyState::Published(_)
                        | BulkCustodyState::Terminating { .. }
                        | BulkCustodyState::TerminalClosed { .. },
                    ..
                },
                terminal_revoked: false,
                ..
            }
        ) {
            // A raw mapping outlives handle resolution. Revoking only the grant epoch here would
            // falsely report closure while provider PTE/TLB access remains live. The caller must
            // enter the exact custody terminal/quarantine composite instead.
            return Err(KernelStatus::WrongState);
        }
        let (revocation, terminal_revoked) = match &mut self.slots[slot] {
            BufferSlot::Live {
                revocation,
                terminal_revoked,
                ..
            } => (revocation, terminal_revoked),
            BufferSlot::DmaReserved { .. }
            | BufferSlot::BulkReserved { .. }
            | BufferSlot::Vacant { .. }
            | BufferSlot::Retired => {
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
            BufferSlot::DmaReserved { .. }
            | BufferSlot::BulkReserved { .. }
            | BufferSlot::Vacant { .. }
            | BufferSlot::Retired => {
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
            | BufferSlot::DmaReserved { generation: 1, .. }
            | BufferSlot::BulkReserved { generation: 1, .. } => Err(KernelStatus::InvalidHandle),
            BufferSlot::DmaReserved { .. }
            | BufferSlot::BulkReserved { .. }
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
                    match contents {
                        BufferContents::Control { bytes, .. } => bytes.fill(0),
                        BufferContents::Bulk {
                            custody: BulkCustodyState::CallerOwned { .. },
                            ..
                        }
                        | BufferContents::PeerBulk { .. }
                        | BufferContents::PeerReceive { .. }
                        | BufferContents::DmaWindow { .. } => {}
                        BufferContents::Bulk { .. } => {
                            panic!("in-flight bulk custody must retain one internal reference")
                        }
                    }
                }
                (*generation, *references == 0)
            }
            BufferSlot::DmaReserved { .. }
            | BufferSlot::BulkReserved { .. }
            | BufferSlot::Vacant { .. }
            | BufferSlot::Retired => {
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
            BufferSlot::DmaReserved { .. }
            | BufferSlot::BulkReserved { .. }
            | BufferSlot::Vacant { .. }
            | BufferSlot::Retired => {
                unreachable!()
            }
        }
    }

    fn preflight_final_reference_release(
        &self,
        object: ObjectRef,
        count: u32,
    ) -> Result<(), KernelStatus> {
        if count == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let slot = self.locate(object)?;
        let BufferSlot::Live {
            contents,
            references,
            terminal_revoked,
            ..
        } = self.slots[slot]
        else {
            unreachable!("located Buffer must be live");
        };
        if references < count {
            return Err(KernelStatus::StalePermit);
        }
        match contents {
            BufferContents::Control { .. } if !terminal_revoked => Ok(()),
            BufferContents::DmaWindow { .. } if terminal_revoked => Ok(()),
            BufferContents::Bulk {
                custody: BulkCustodyState::CallerOwned { .. },
                ..
            } => Ok(()),
            BufferContents::PeerBulk { .. } | BufferContents::PeerReceive { .. } => Ok(()),
            BufferContents::Control { .. }
            | BufferContents::DmaWindow { .. }
            | BufferContents::Bulk { .. } => Err(KernelStatus::WrongState),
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
                contents: BufferContents::DmaWindow { .. } | BufferContents::Bulk { .. }
                    | BufferContents::PeerBulk { .. } | BufferContents::PeerReceive { .. },
                terminal_revoked: false,
                ..
            } => Err(KernelStatus::WrongHandleType),
            BufferSlot::Live {
                terminal_revoked: true,
                ..
            } => Err(KernelStatus::OperationDenied),
            BufferSlot::DmaReserved { .. }
            | BufferSlot::BulkReserved { .. }
            | BufferSlot::Vacant { .. }
            | BufferSlot::Retired => {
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
                contents: BufferContents::DmaWindow { .. } | BufferContents::Bulk { .. }
                    | BufferContents::PeerBulk { .. } | BufferContents::PeerReceive { .. },
                terminal_revoked: false,
                ..
            } => Err(KernelStatus::WrongHandleType),
            BufferSlot::Live {
                terminal_revoked: true,
                ..
            } => Err(KernelStatus::OperationDenied),
            BufferSlot::DmaReserved { .. }
            | BufferSlot::BulkReserved { .. }
            | BufferSlot::Vacant { .. }
            | BufferSlot::Retired => {
                unreachable!()
            }
        }
    }

    fn preflight_generic_ipc_transfer(&self, object: ObjectRef) -> Result<(), KernelStatus> {
        let slot = self.locate(object)?;
        match self.slots[slot] {
            BufferSlot::Live {
                contents: BufferContents::Control { .. } | BufferContents::DmaWindow { .. },
                terminal_revoked: false,
                ..
            } => Ok(()),
            BufferSlot::Live {
                contents: BufferContents::Bulk { .. } | BufferContents::PeerBulk { .. }
                    | BufferContents::PeerReceive { .. },
                terminal_revoked: false,
                ..
            } => Err(KernelStatus::UnsupportedOperation),
            BufferSlot::Live {
                terminal_revoked: true,
                ..
            } => Err(KernelStatus::OperationDenied),
            BufferSlot::DmaReserved { .. }
            | BufferSlot::BulkReserved { .. }
            | BufferSlot::Vacant { .. }
            | BufferSlot::Retired => unreachable!("located Buffer must be live"),
        }
    }

    fn preflight_handle_duplicate(&self, object: ObjectRef) -> Result<(), KernelStatus> {
        let slot = self.locate(object)?;
        if matches!(self.slots[slot], BufferSlot::Live {
            contents: BufferContents::Bulk { binding, .. }, ..
        } if binding.owner_mapping().binding.security_class == shared::memory_security::MemorySecurityClass::SystemSecret) {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(())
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
            BufferSlot::DmaReserved { .. }
            | BufferSlot::BulkReserved { .. }
            | BufferSlot::Vacant { .. }
            | BufferSlot::Retired => {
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
    use crate::device::{DmaPinId, DEVICE_PAGE_SIZE};
    use crate::invocation::{BulkTerminalDisposition, InvocationTerminalCause};
    use crate::lifecycle::{
        AssemblyRevision, LaunchOperationId, MemoryObjectId, NoopPublication, SecurityScopeId,
        StartCommitAuthority, WorkspaceId,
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
    const RETURN_ANY: BulkTerminalDisposition = BulkTerminalDisposition::ReturnOnAnyTerminal;
    const RESTORE_ON_REPLY: BulkTerminalDisposition =
        BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke;
    const REPLY_CAUSE: InvocationTerminalCause = InvocationTerminalCause::ProviderReply;

    fn dma_receipt(driver: ObjectRef, generation: u64, pin_slot: u32) -> PinnedDmaBufferReceipt {
        PinnedDmaBufferReceipt::from_mm_pin_authority(
            DmaPinId::new(pin_slot, 1).unwrap(),
            BootGenerationId::new(generation).unwrap(),
            pin_slot as u64 + 1,
            shared::kernel_abi::DmaWindowProfileKey::new(pin_slot as u64 + 1).unwrap(),
            MemoryObjectId {
                slot: pin_slot,
                generation: 1,
            },
            driver,
            WorkspaceId::new(9).unwrap(),
            SecurityScopeId::new(10).unwrap(),
            shared::memory_security::MemorySecurityClass::Ordinary,
            0,
            DEVICE_PAGE_SIZE,
            shared::device_gateway::PinnedDmaKind::TransferredBuffer,
            shared::device_gateway::DmaDirection::Bidirectional,
        )
        .unwrap()
    }

    fn publish_dma<const N: usize>(
        arena: &mut BufferArena<N, 8>,
        receipt: PinnedDmaBufferReceipt,
    ) -> ObjectRef {
        let prepared = arena.reserve_dma_window(receipt.pin()).unwrap();
        arena.commit_dma_window(prepared, receipt)
    }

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

    #[test]
    fn dma_window_revoke_blocks_use_but_preserves_release() {
        let driver = ObjectRef::new(HandleType::Process, 1, 1).unwrap();
        let receipt = dma_receipt(driver, 1, 1);
        let mut arena: BufferArena<1, 8> = BufferArena::new();
        let object = publish_dma(&mut arena, receipt);
        arena.retain(object).unwrap();

        assert_eq!(
            arena.preflight_final_reference_release(object, 1),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(arena.revoke_dma_window(object, receipt), Ok(()));
        assert_eq!(arena.revoke_dma_window(object, receipt), Ok(()));
        assert_eq!(
            arena.dma_window_receipt(object),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            arena.current_revocation(object),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(arena.retain(object), Err(KernelStatus::OperationDenied));
        assert_eq!(arena.reference_count(object), Ok(2));
        assert_eq!(arena.preflight_final_reference_release(object, 2), Ok(()));
        assert_eq!(
            arena.preflight_final_reference_release(object, 3),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            arena.preflight_final_reference_release(
                ObjectRef::new(HandleType::Buffer, object.slot, object.generation + 1).unwrap(),
                1,
            ),
            Err(KernelStatus::StaleHandle)
        );
        arena.release(object);
        assert_eq!(arena.reference_count(object), Ok(1));
        arena.release(object);
        assert_eq!(
            arena.reference_count(object),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn dma_window_revoke_rejects_wrong_receipt_without_mutation() {
        let driver = ObjectRef::new(HandleType::Process, 1, 1).unwrap();
        let receipt = dma_receipt(driver, 1, 1);
        let wrong = dma_receipt(driver, 1, 2);
        let mut arena: BufferArena<1, 8> = BufferArena::new();
        let object = publish_dma(&mut arena, receipt);

        assert_eq!(
            arena.revoke_dma_window(object, wrong),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(arena.dma_window_receipt(object), Ok(receipt));
        assert!(arena.has_live_custodian_dma_window(driver));
    }

    #[test]
    fn custodian_selector_skips_terminal_windows_and_keeps_first_live_candidate() {
        let driver = ObjectRef::new(HandleType::Process, 1, 1).unwrap();
        let generation = BootGenerationId::new(1).unwrap();
        let mut arena: BufferArena<3, 8> = BufferArena::new();
        let first = publish_dma(&mut arena, dma_receipt(driver, 1, 1));
        let second = publish_dma(&mut arena, dma_receipt(driver, 1, 2));
        let third = publish_dma(&mut arena, dma_receipt(driver, 1, 3));
        assert_eq!(
            arena.custodian_dma_window_to_revoke(generation, driver),
            Ok(Some(first))
        );
        arena
            .revoke_dma_window(first, dma_receipt(driver, 1, 1))
            .unwrap();
        assert_eq!(
            arena.custodian_dma_window_to_revoke(generation, driver),
            Ok(Some(second))
        );
        arena
            .revoke_dma_window(second, dma_receipt(driver, 1, 2))
            .unwrap();
        arena
            .revoke_dma_window(third, dma_receipt(driver, 1, 3))
            .unwrap();
        assert_eq!(
            arena.custodian_dma_window_to_revoke(generation, driver),
            Ok(None)
        );
        assert!(!arena.has_live_custodian_dma_window(driver));
        assert_eq!(arena.reference_count(first), Ok(1));
    }

    #[test]
    fn custodian_selector_validates_later_generation_and_ignores_unrelated_custody() {
        let driver = ObjectRef::new(HandleType::Process, 1, 1).unwrap();
        let unrelated = ObjectRef::new(HandleType::Process, 2, 1).unwrap();
        let mut arena: BufferArena<3, 8> = BufferArena::new();
        let first = publish_dma(&mut arena, dma_receipt(driver, 1, 1));
        let unrelated_object = publish_dma(&mut arena, dma_receipt(unrelated, 99, 2));
        let later_wrong_generation = publish_dma(&mut arena, dma_receipt(driver, 2, 3));
        arena
            .revoke_dma_window(later_wrong_generation, dma_receipt(driver, 2, 3))
            .unwrap();

        assert_eq!(
            arena.custodian_dma_window_to_revoke(BootGenerationId::new(1).unwrap(), driver),
            Err(KernelStatus::StalePermit)
        );
        assert!(arena.has_live_custodian_dma_window(unrelated));
        arena
            .revoke_dma_window(unrelated_object, dma_receipt(unrelated, 99, 2))
            .unwrap();
        assert!(!arena.has_live_custodian_dma_window(unrelated));
        assert!(arena.has_live_custodian_dma_window(driver));
        assert_eq!(
            arena.dma_window_receipt(first),
            Ok(dma_receipt(driver, 1, 1))
        );
        assert_eq!(
            arena.dma_window_receipt(later_wrong_generation),
            Err(KernelStatus::OperationDenied)
        );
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

    #[derive(Clone, Copy)]
    struct BulkFixture {
        owner: ObjectRef,
        owner_space: AddressSpaceId,
        endpoint: ObjectRef,
        publication: EndpointPublication,
        provider: ObjectRef,
        provider_space: AddressSpaceId,
        invocation: ObjectRef,
        deadline: Deadline,
        now: Deadline,
    }

    fn bulk_binding(mode: PageShareMode) -> (BulkBufferBinding, BulkFixture) {
        let owner = ObjectRef::new(HandleType::Process, 10, 1).unwrap();
        let provider = ObjectRef::new(HandleType::Process, 11, 1).unwrap();
        let endpoint = ObjectRef::new(HandleType::Endpoint, 12, 1).unwrap();
        let invocation = ObjectRef::new(HandleType::Invocation, 13, 1).unwrap();
        let owner_space = AddressSpaceId::new(0, 7).unwrap();
        let provider_space = AddressSpaceId::new(1, 9).unwrap();
        let publication = EndpointPublication {
            package_instance_id: [30, 0],
            workspace_id: [20, 0],
            interface_id: [0x4242, 0],
            interface_revision: 1,
            operation_set_id: 2,
            invocation_policy_id: 3,
        };
        let owner_mapping = crate::lifecycle::testutil::fixture_layout(
            LaunchOperationId::new(70).unwrap(),
            AssemblyRevision::new(80).unwrap(),
        )
        .mappings[2]
            .expect("fixture TLS is one fully mapped RW+NX page");
        let mut provider_mapping = owner_mapping;
        provider_mapping.id = crate::lifecycle::MappingId::new(0x900).unwrap();
        provider_mapping.generation = 3;
        provider_mapping.base = 0x5000_0000;
        provider_mapping.write = matches!(mode, PageShareMode::WriteTransferred);
        provider_mapping.alignment = vm::PAGE_SIZE;
        provider_mapping.guard_low_size = 0;
        provider_mapping.guard_high_size = 0;
        provider_mapping.population = crate::lifecycle::MappingPopulation::CustodyLatent;
        let binding = BulkBufferBinding::from_mm_authority(
            BootGenerationId::new(7).unwrap(),
            19,
            BulkBufferProfileKey::new(17).unwrap(),
            Deadline::new(100, 7),
            owner,
            owner_space,
            owner_mapping,
            0,
            owner_mapping.size,
            endpoint,
            5,
            publication,
            provider,
            provider_space,
            VirtualLayoutReservationId::new(0, 1).unwrap(),
            provider_mapping,
            mode,
        )
        .unwrap();
        (
            binding,
            BulkFixture {
                owner,
                owner_space,
                endpoint,
                publication,
                provider,
                provider_space,
                invocation,
                deadline: Deadline::new(90, 7),
                now: Deadline::new(10, 7),
            },
        )
    }

    fn prepare_bulk(
        arena: &mut Arena,
        object: ObjectRef,
        fixture: BulkFixture,
    ) -> PreparedBulkBufferCustody {
        prepare_bulk_with_disposition(arena, object, fixture, RETURN_ANY)
    }

    fn prepare_bulk_with_disposition(
        arena: &mut Arena,
        object: ObjectRef,
        fixture: BulkFixture,
        disposition: BulkTerminalDisposition,
    ) -> PreparedBulkBufferCustody {
        arena
            .prepare_bulk_custody(
                object,
                fixture.owner,
                fixture.owner_space,
                fixture.invocation,
                fixture.endpoint,
                5,
                fixture.publication,
                fixture.provider,
                fixture.provider_space,
                disposition,
                fixture.deadline,
                fixture.now,
            )
            .unwrap()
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
        assert_eq!(
            arena.describe_local_bulk_window(
                object,
                ObjectRef::new(HandleType::Process, 1, 1).unwrap(),
                AddressSpaceId::new(0, 1).unwrap(),
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
    }

    #[test]
    fn bulk_binding_is_single_target_page_exact_and_non_executable() {
        let (binding, fixture) = bulk_binding(PageShareMode::WriteTransferred);
        assert_eq!(binding.owner, fixture.owner);
        assert_eq!(binding.owner_space, fixture.owner_space);
        assert_eq!(binding.endpoint, fixture.endpoint);
        assert_eq!(binding.endpoint_epoch, 5);
        assert_eq!(binding.publication, fixture.publication);
        assert_eq!(binding.provider, fixture.provider);
        assert_eq!(binding.provider_space, fixture.provider_space);
        assert_eq!(binding.window_offset, 0);
        assert_eq!(binding.length, vm::PAGE_SIZE);

        // Address uniqueness is per AddressSpace. Equal owner/provider GVA is valid and must
        // not be rejected by a cross-process global-address assumption.
        let mut same_gva_provider = binding.provider_mapping;
        same_gva_provider.base = binding.owner_mapping.base;
        assert!(BulkBufferBinding::from_mm_authority(
            BootGenerationId::new(7).unwrap(),
            19,
            BulkBufferProfileKey::new(17).unwrap(),
            Deadline::new(100, 7),
            fixture.owner,
            fixture.owner_space,
            binding.owner_mapping,
            0,
            binding.length,
            fixture.endpoint,
            5,
            fixture.publication,
            fixture.provider,
            fixture.provider_space,
            binding.provider_reservation,
            same_gva_provider,
            PageShareMode::WriteTransferred,
        )
        .is_ok());

        let mut forged_object_page = binding.provider_mapping;
        forged_object_page.binding.object_page_base += 1;
        assert_eq!(
            BulkBufferBinding::from_mm_authority(
                BootGenerationId::new(7).unwrap(),
                19,
                BulkBufferProfileKey::new(17).unwrap(),
                Deadline::new(100, 7),
                fixture.owner,
                fixture.owner_space,
                binding.owner_mapping,
                0,
                binding.length,
                fixture.endpoint,
                5,
                fixture.publication,
                fixture.provider,
                fixture.provider_space,
                binding.provider_reservation,
                forged_object_page,
                PageShareMode::WriteTransferred,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );

        let mut wrong_workspace = fixture.publication;
        wrong_workspace.workspace_id = [21, 0];
        assert_eq!(
            BulkBufferBinding::from_mm_authority(
                BootGenerationId::new(7).unwrap(),
                19,
                BulkBufferProfileKey::new(17).unwrap(),
                Deadline::new(100, 7),
                fixture.owner,
                fixture.owner_space,
                binding.owner_mapping,
                0,
                binding.length,
                fixture.endpoint,
                5,
                wrong_workspace,
                fixture.provider,
                fixture.provider_space,
                binding.provider_reservation,
                binding.provider_mapping,
                PageShareMode::WriteTransferred,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );

        let mut executable = binding.owner_mapping;
        executable.execute = true;
        executable.write = false;
        assert_eq!(
            BulkBufferBinding::from_mm_authority(
                BootGenerationId::new(7).unwrap(),
                19,
                BulkBufferProfileKey::new(17).unwrap(),
                Deadline::new(100, 7),
                fixture.owner,
                fixture.owner_space,
                executable,
                0,
                executable.size,
                fixture.endpoint,
                5,
                fixture.publication,
                fixture.provider,
                fixture.provider_space,
                binding.provider_reservation,
                {
                    let mut provider = binding.provider_mapping;
                    provider.write = false;
                    provider
                },
                PageShareMode::ReadBorrowed,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            BulkBufferBinding::from_mm_authority(
                BootGenerationId::new(7).unwrap(),
                19,
                BulkBufferProfileKey::new(17).unwrap(),
                Deadline::new(100, 7),
                fixture.owner,
                fixture.owner_space,
                binding.owner_mapping,
                1,
                binding.length,
                fixture.endpoint,
                5,
                fixture.publication,
                fixture.provider,
                fixture.provider_space,
                binding.provider_reservation,
                binding.provider_mapping,
                PageShareMode::WriteTransferred,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );

        let mut prematurely_mapped = binding.provider_mapping;
        prematurely_mapped.population = crate::lifecycle::MappingPopulation::FullyMapped;
        assert_eq!(
            BulkBufferBinding::from_mm_authority(
                binding.generation,
                binding.request_id,
                binding.profile_key,
                binding.grant_deadline,
                fixture.owner,
                fixture.owner_space,
                binding.owner_mapping,
                0,
                binding.length,
                fixture.endpoint,
                5,
                fixture.publication,
                fixture.provider,
                fixture.provider_space,
                binding.provider_reservation,
                prematurely_mapped,
                PageShareMode::WriteTransferred,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn bulk_buffer_reservation_is_invisible_unique_and_abort_reuses_exact_generation() {
        let (binding, _) = bulk_binding(PageShareMode::ReadBorrowed);
        let mut arena = Arena::new();
        let first = arena.reserve_bulk(binding.provider_reservation).unwrap();
        assert_eq!(
            arena.reference_count(first.object()),
            Err(KernelStatus::InvalidHandle)
        );
        assert_eq!(
            arena.reserve_bulk(binding.provider_reservation).err(),
            Some(KernelStatus::AlreadyCompleted)
        );
        let first_object = first.object();
        arena.abort_bulk(first);

        let retry = arena.reserve_bulk(binding.provider_reservation).unwrap();
        assert_eq!(retry.object(), first_object);
        let object = arena.commit_bulk(retry, binding);
        assert_eq!(object, first_object);
        assert_eq!(arena.reference_count(object), Ok(1));
        assert_eq!(
            arena.bulk_buffer_for_request(binding.generation, binding.owner, binding.request_id),
            Ok(Some((object, binding)))
        );
        assert_eq!(
            arena.bulk_buffer_for_request(
                BootGenerationId::new(binding.generation.raw() + 1).unwrap(),
                binding.owner,
                binding.request_id,
            ),
            Ok(None)
        );
        assert_eq!(
            arena.bulk_buffer_for_request(
                binding.generation,
                binding.owner,
                binding.request_id + 1,
            ),
            Ok(None)
        );
    }

    #[test]
    fn caller_owned_bulk_recovery_revokes_exactly_and_preserves_release() {
        let (binding, fixture) = bulk_binding(PageShareMode::WriteTransferred);
        let mut arena = Arena::new();
        let object = arena.create_bulk(binding).unwrap();
        assert_eq!(arena.caller_owned_bulk_binding(object), Ok(binding));
        assert_eq!(arena.preflight_final_reference_release(object, 1), Ok(()));

        let mut wrong = binding;
        wrong.request_id += 1;
        assert_eq!(
            arena.revoke_caller_owned_bulk(object, wrong),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(arena.caller_owned_bulk_binding(object), Ok(binding));
        assert_eq!(arena.reference_count(object), Ok(1));

        arena.revoke_caller_owned_bulk(object, binding).unwrap();
        assert_eq!(arena.caller_owned_bulk_binding(object), Ok(binding));
        assert_eq!(arena.preflight_final_reference_release(object, 1), Ok(()));
        assert_eq!(arena.revoke_caller_owned_bulk(object, binding), Ok(()));
        assert_eq!(
            arena.preflight_generic_ipc_transfer(object),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(arena.retain(object), Err(KernelStatus::OperationDenied));
        assert_eq!(arena.reference_count(object), Ok(1));
        arena.release(object);
        assert_eq!(
            arena.reference_count(object),
            Err(KernelStatus::StaleHandle)
        );

        let second = arena.create_bulk(binding).unwrap();
        let prepared = prepare_bulk_with_disposition(&mut arena, second, fixture, RESTORE_ON_REPLY);
        assert_eq!(
            arena.preflight_final_reference_release(second, 1),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(
            arena.caller_owned_bulk_binding(second),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(
            arena.revoke_caller_owned_bulk(second, binding),
            Err(KernelStatus::WrongState)
        );
        arena.abort_bulk_custody(prepared);

        let prepared = prepare_bulk_with_disposition(&mut arena, second, fixture, RESTORE_ON_REPLY);
        arena
            .preflight_bulk_custody_publication(&prepared, fixture.now)
            .unwrap();
        let receipt =
            BulkBufferMappingPublicationReceipt::for_test_after_mapping_closure(&prepared);
        arena.commit_bulk_custody_publication(prepared, receipt);
        assert_eq!(
            arena.preflight_final_reference_release(second, 1),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(
            arena.caller_owned_bulk_binding(second),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(
            arena.revoke_caller_owned_bulk(second, binding),
            Err(KernelStatus::WrongState)
        );
    }

    #[test]
    fn bulk_prepare_is_effect_free_exact_retry_and_prepublish_abort_is_atomic() {
        let (binding, fixture) = bulk_binding(PageShareMode::ReadBorrowed);
        let mut arena = Arena::new();
        let object = arena.create_bulk(binding).unwrap();
        assert_eq!(arena.reference_count(object), Ok(1));

        let wrong_provider = ObjectRef::new(HandleType::Process, 99, 1).unwrap();
        assert_eq!(
            arena
                .prepare_bulk_custody(
                    object,
                    fixture.owner,
                    fixture.owner_space,
                    fixture.invocation,
                    fixture.endpoint,
                    5,
                    fixture.publication,
                    wrong_provider,
                    fixture.provider_space,
                    RETURN_ANY,
                    fixture.deadline,
                    fixture.now,
                )
                .err(),
            Some(KernelStatus::OperationDenied)
        );
        assert_eq!(arena.reference_count(object), Ok(1));
        assert_eq!(
            arena.bulk_custody_phase(object),
            Ok(BulkBufferCustodyPhase::CallerOwned)
        );

        let prepared = prepare_bulk(&mut arena, object, fixture);
        let recovered = prepare_bulk(&mut arena, object, fixture);
        assert_eq!(arena.reference_count(object), Ok(2));
        assert_eq!(
            arena.bulk_custody_phase(object),
            Ok(BulkBufferCustodyPhase::Prepared)
        );
        arena.abort_bulk_custody(prepared).unwrap();
        assert_eq!(arena.reference_count(object), Ok(1));
        assert_eq!(
            arena.abort_bulk_custody(recovered),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            arena.bulk_custody_phase(object),
            Ok(BulkBufferCustodyPhase::CallerOwned)
        );

        let prepared = prepare_bulk(&mut arena, object, fixture);
        arena.revoke(object).unwrap();
        assert_eq!(
            arena.preflight_bulk_custody_publication(&prepared, fixture.now),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            arena.bulk_custody_phase(object),
            Ok(BulkBufferCustodyPhase::Prepared)
        );
        arena.abort_bulk_custody(prepared).unwrap();
        assert_eq!(arena.reference_count(object), Ok(1));
    }

    #[test]
    fn read_borrowed_requires_ro_mapping_closure_and_returns_in_reverse_order() {
        let (binding, fixture) = bulk_binding(PageShareMode::ReadBorrowed);
        let mut arena = Arena::new();
        let object = arena.create_bulk(binding).unwrap();
        let unrelated_process = ObjectRef::new(HandleType::Process, 99, 1).unwrap();
        macro_rules! assert_retained_participants {
            () => {{
                assert_eq!(arena.has_bulk_participant(fixture.owner), Ok(true));
                assert_eq!(arena.has_bulk_participant(fixture.provider), Ok(true));
                assert_eq!(arena.has_bulk_participant(unrelated_process), Ok(false));
            }};
        }
        assert_retained_participants!();
        assert_eq!(
            arena.describe_local_bulk_window(object, fixture.provider, fixture.provider_space),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(
            arena.prepare_bulk_custody(
                object,
                fixture.owner,
                fixture.owner_space,
                fixture.invocation,
                fixture.endpoint,
                5,
                fixture.publication,
                fixture.provider,
                fixture.provider_space,
                RETURN_ANY,
                fixture.deadline,
                fixture.deadline,
            ),
            Err(KernelStatus::DeadlineExceeded)
        );
        assert_eq!(
            arena.bulk_custody_phase(object),
            Ok(BulkBufferCustodyPhase::CallerOwned)
        );
        let prepared = prepare_bulk(&mut arena, object, fixture);
        assert_eq!(arena.bulk_custody_phase(object), Ok(BulkBufferCustodyPhase::Prepared));
        assert_retained_participants!();
        assert_eq!(
            arena.preflight_bulk_custody_publication(&prepared, fixture.deadline),
            Err(KernelStatus::DeadlineExceeded)
        );
        assert_eq!(
            arena.preflight_bulk_custody_publication(
                &prepared,
                Deadline::new(fixture.deadline.ticks + 1, fixture.deadline.clock_epoch),
            ),
            Err(KernelStatus::DeadlineExceeded)
        );
        arena
            .preflight_bulk_custody_publication(&prepared, fixture.now)
            .unwrap();
        let publication =
            BulkBufferMappingPublicationReceipt::for_test_after_mapping_closure(&prepared);
        arena.commit_bulk_custody_publication(prepared, publication);
        assert_eq!(
            arena.bulk_custody_phase(object),
            Ok(BulkBufferCustodyPhase::Published)
        );
        assert_retained_participants!();
        assert_eq!(
            arena.bulk_buffer_for_invocation(fixture.invocation),
            Ok(Some(object))
        );
        let observation = arena
            .describe_local_bulk_window(object, fixture.provider, fixture.provider_space)
            .unwrap();
        assert_eq!(observation.gva(), binding.provider_mapping().base);
        assert_eq!(observation.length(), binding.length());
        assert_eq!(observation.access(), BUFFER_RIGHT_READ);
        assert_eq!(
            arena.describe_local_bulk_window(object, fixture.owner, fixture.provider_space),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            arena.describe_local_bulk_window(object, fixture.provider, fixture.owner_space),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            arena
                .prepare_bulk_buffer_terminal(
                    object,
                    ObjectRef::new(HandleType::Invocation, 99, 1).unwrap(),
                    REPLY_CAUSE,
                )
                .err(),
            Some(KernelStatus::WrongState)
        );

        let returning = arena
            .prepare_bulk_buffer_terminal(object, fixture.invocation, REPLY_CAUSE)
            .unwrap();
        let recovered = arena
            .prepare_bulk_buffer_terminal(object, fixture.invocation, REPLY_CAUSE)
            .unwrap();
        assert_eq!(
            arena.bulk_custody_phase(object),
            Ok(BulkBufferCustodyPhase::Terminating)
        );
        assert_retained_participants!();
        assert_eq!(
            arena.describe_local_bulk_window(object, fixture.provider, fixture.provider_space),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(returning.buffer, object);
        assert_eq!(returning.binding, binding);
        arena.preflight_bulk_buffer_terminal(&returning).unwrap();
        let receipt = BulkBufferMappingTerminalReceipt::for_test_after_mapping_closure(&returning);
        let closed = arena.commit_bulk_buffer_terminal(returning, receipt);
        assert_eq!(
            arena.bulk_custody_phase(object),
            Ok(BulkBufferCustodyPhase::TerminalClosed)
        );
        assert_retained_participants!();
        assert_eq!(
            arena.preflight_bulk_buffer_terminal(&recovered),
            Err(KernelStatus::StalePermit)
        );
        arena.preflight_close_bulk_buffer_terminal(&closed).unwrap();
        arena.close_bulk_buffer_terminal(closed);
        assert_eq!(arena.reference_count(object), Ok(1));
        assert_eq!(
            arena.bulk_custody_phase(object),
            Ok(BulkBufferCustodyPhase::CallerOwned)
        );
        assert_retained_participants!();
        assert_eq!(
            arena.bulk_buffer_for_invocation(fixture.invocation),
            Ok(None)
        );
        assert_eq!(arena.buffer_len(object), Err(KernelStatus::WrongHandleType));
    }

    #[test]
    fn revoke_terminal_rejects_read_borrowed_before_any_terminal_effect() {
        let (binding, fixture) = bulk_binding(PageShareMode::ReadBorrowed);
        let mut arena = Arena::new();
        let object = arena.create_bulk(binding).unwrap();
        let prepared = prepare_bulk(&mut arena, object, fixture);
        arena
            .preflight_bulk_custody_publication(&prepared, fixture.now)
            .unwrap();
        let publication =
            BulkBufferMappingPublicationReceipt::for_test_after_mapping_closure(&prepared);
        arena.commit_bulk_custody_publication(prepared, publication);
        let before_revocation = arena.current_revocation(object).unwrap();
        let published_references = arena.reference_count(object).unwrap();
        assert_eq!(
            arena.prepare_bulk_buffer_terminal_for_test(
                object,
                fixture.invocation,
                BulkTerminalAction::RevokeOwner,
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            arena.bulk_custody_phase(object),
            Ok(BulkBufferCustodyPhase::Published)
        );
        assert_eq!(arena.reference_count(object), Ok(published_references));
        assert_eq!(arena.current_revocation(object), Ok(before_revocation));
        assert_eq!(
            arena.bulk_buffer_for_invocation(fixture.invocation),
            Ok(Some(object))
        );
        let observation = arena
            .describe_local_bulk_window(object, fixture.provider, fixture.provider_space)
            .unwrap();
        assert_eq!(observation.gva(), binding.provider_mapping().base);
        assert_eq!(observation.length(), binding.length());
        assert_eq!(observation.access(), BUFFER_RIGHT_READ);
    }

    #[test]
    fn production_terminal_selector_uses_disposition_and_cause() {
        let (binding, fixture) = bulk_binding(PageShareMode::WriteTransferred);
        let mut arena = Arena::new();
        let object = arena.create_bulk(binding).unwrap();
        let prepared = prepare_bulk_with_disposition(&mut arena, object, fixture, RETURN_ANY);
        arena
            .preflight_bulk_custody_publication(&prepared, fixture.now)
            .unwrap();
        let publication =
            BulkBufferMappingPublicationReceipt::for_test_after_mapping_closure(&prepared);
        arena.commit_bulk_custody_publication(prepared, publication);

        let restore = arena
            .prepare_bulk_buffer_terminal(object, fixture.invocation, REPLY_CAUSE)
            .unwrap();
        assert_eq!(restore.action(), BulkTerminalAction::RestoreOwner);
        assert_eq!(
            arena.prepare_bulk_buffer_terminal_for_test(
                object,
                fixture.invocation,
                BulkTerminalAction::RevokeOwner,
            ),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(
            arena.bulk_custody_phase(object),
            Ok(BulkBufferCustodyPhase::Terminating)
        );
        let receipt = BulkBufferMappingTerminalReceipt::for_test_after_mapping_closure(&restore);
        let closed = arena.commit_bulk_buffer_terminal(restore, receipt);
        arena.preflight_close_bulk_buffer_terminal(&closed).unwrap();
        arena.close_bulk_buffer_terminal(closed);
        assert_eq!(
            arena.bulk_custody_phase(object),
            Ok(BulkBufferCustodyPhase::CallerOwned)
        );

        let prepared = prepare_bulk_with_disposition(&mut arena, object, fixture, RESTORE_ON_REPLY);
        arena
            .preflight_bulk_custody_publication(&prepared, fixture.now)
            .unwrap();
        let publication =
            BulkBufferMappingPublicationReceipt::for_test_after_mapping_closure(&prepared);
        arena.commit_bulk_custody_publication(prepared, publication);

        let revoke = arena
            .prepare_bulk_buffer_terminal(
                object,
                fixture.invocation,
                InvocationTerminalCause::Cancel,
            )
            .unwrap();
        assert_eq!(revoke.action(), BulkTerminalAction::RevokeOwner);
        assert_eq!(
            arena.prepare_bulk_buffer_terminal(object, fixture.invocation, REPLY_CAUSE),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(
            arena.prepare_bulk_buffer_terminal_for_test(
                object,
                fixture.invocation,
                BulkTerminalAction::RestoreOwner,
            ),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(
            arena.bulk_custody_phase(object),
            Ok(BulkBufferCustodyPhase::Terminating)
        );
        let receipt = BulkBufferMappingTerminalReceipt::for_test_after_mapping_closure(&revoke);
        let closed = arena.commit_bulk_buffer_terminal(revoke, receipt);
        arena.preflight_close_bulk_buffer_terminal(&closed).unwrap();
        arena.close_bulk_buffer_terminal(closed);
        assert_eq!(
            arena.bulk_custody_phase(object),
            Ok(BulkBufferCustodyPhase::Revoked)
        );
    }

    #[test]
    fn abort_terminal_prepare_restores_published_and_allows_cause_reselection() {
        let (binding, fixture) = bulk_binding(PageShareMode::WriteTransferred);
        let mut arena = Arena::new();
        let object = arena.create_bulk(binding).unwrap();
        let prepared = prepare_bulk_with_disposition(&mut arena, object, fixture, RESTORE_ON_REPLY);
        arena
            .preflight_bulk_custody_publication(&prepared, fixture.now)
            .unwrap();
        let publication =
            BulkBufferMappingPublicationReceipt::for_test_after_mapping_closure(&prepared);
        arena.commit_bulk_custody_publication(prepared, publication);

        let published_references = arena.reference_count(object).unwrap();
        let published_revocation = arena.current_revocation(object).unwrap();
        let restore = arena
            .prepare_bulk_buffer_terminal(object, fixture.invocation, REPLY_CAUSE)
            .unwrap();
        assert_eq!(restore.action(), BulkTerminalAction::RestoreOwner);
        let published_sequence = restore.operation_sequence();
        arena.abort_bulk_buffer_terminal(restore);

        assert_eq!(
            arena.bulk_custody_phase(object),
            Ok(BulkBufferCustodyPhase::Published)
        );
        assert_eq!(arena.reference_count(object), Ok(published_references));
        assert_eq!(arena.current_revocation(object), Ok(published_revocation));
        assert_eq!(
            arena.bulk_buffer_for_invocation(fixture.invocation),
            Ok(Some(object))
        );
        let observation = arena
            .describe_local_bulk_window(object, fixture.provider, fixture.provider_space)
            .unwrap();
        assert_eq!(observation.gva(), binding.provider_mapping().base);
        assert_eq!(observation.length(), binding.length());
        assert_eq!(observation.access(), BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE);

        let revoke = arena
            .prepare_bulk_buffer_terminal(
                object,
                fixture.invocation,
                InvocationTerminalCause::Deadline,
            )
            .unwrap();
        assert_eq!(revoke.action(), BulkTerminalAction::RevokeOwner);
        assert_eq!(revoke.operation_sequence(), published_sequence);
    }

    #[test]
    fn write_transfer_unmaps_owner_before_rw_provider_and_quarantine_blocks_reuse() {
        let (binding, fixture) = bulk_binding(PageShareMode::WriteTransferred);
        let mut arena = Arena::new();
        let object = arena.create_bulk(binding).unwrap();
        let prepared = prepare_bulk(&mut arena, object, fixture);
        arena
            .preflight_bulk_custody_publication(&prepared, fixture.now)
            .unwrap();
        let publication =
            BulkBufferMappingPublicationReceipt::for_test_after_mapping_closure(&prepared);
        arena.commit_bulk_custody_publication(prepared, publication);
        let observation = arena
            .describe_local_bulk_window(object, fixture.provider, fixture.provider_space)
            .unwrap();
        assert_eq!(observation.gva(), binding.provider_mapping().base);
        assert_eq!(observation.length(), binding.length());
        assert_eq!(observation.access(), BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE);
        let live_revocation = arena.current_revocation(object).unwrap();
        assert_eq!(arena.revoke(object), Err(KernelStatus::WrongState));
        assert_eq!(arena.current_revocation(object), Ok(live_revocation));
        arena
            .quarantine_bulk_custody(object, fixture.invocation)
            .unwrap();
        assert_eq!(
            arena.bulk_custody_phase(object),
            Ok(BulkBufferCustodyPhase::Revoked)
        );
        assert_eq!(
            arena.current_revocation(object),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            arena
                .prepare_bulk_custody(
                    object,
                    fixture.owner,
                    fixture.owner_space,
                    fixture.invocation,
                    fixture.endpoint,
                    5,
                    fixture.publication,
                    fixture.provider,
                    fixture.provider_space,
                    RETURN_ANY,
                    fixture.deadline,
                    fixture.now,
                )
                .err(),
            Some(KernelStatus::OperationDenied)
        );

        // Terminal revocation prevents new use but exact D90/provider-death cleanup remains live.
        let returning = arena
            .prepare_bulk_buffer_terminal(
                object,
                fixture.invocation,
                InvocationTerminalCause::ProviderDeath,
            )
            .unwrap();
        arena.preflight_bulk_buffer_terminal(&returning).unwrap();
        let receipt = BulkBufferMappingTerminalReceipt::for_test_after_mapping_closure(&returning);
        let closed = arena.commit_bulk_buffer_terminal(returning, receipt);
        arena.preflight_close_bulk_buffer_terminal(&closed).unwrap();
        arena.close_bulk_buffer_terminal(closed);
        assert_eq!(arena.reference_count(object), Ok(1));
        assert_eq!(
            arena.bulk_custody_phase(object),
            Ok(BulkBufferCustodyPhase::Revoked)
        );
        arena.release(object);
        assert_eq!(
            arena.reference_count(object),
            Err(KernelStatus::StaleHandle)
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
        expired.deadline = AbsoluteDeadline::new(50, 3);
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
    fn generic_ipc_classifier_admits_control_and_rejects_bulk() {
        let mut arena = Arena::new();
        let control = arena.create(&[1]).unwrap();
        let (binding, _) = bulk_binding(PageShareMode::ReadBorrowed);
        let bulk = arena.create_bulk(binding).unwrap();

        assert_eq!(arena.preflight_generic_ipc_transfer(control), Ok(()));
        assert_eq!(
            arena.preflight_generic_ipc_transfer(bulk),
            Err(KernelStatus::UnsupportedOperation)
        );
        arena.release(control);
        assert_eq!(
            arena.preflight_generic_ipc_transfer(control),
            Err(KernelStatus::StaleHandle)
        );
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
