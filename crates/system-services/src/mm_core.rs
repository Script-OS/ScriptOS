//! MM-2/PAGER-2 anonymous slice：SYSTEM MM 的 commitment 四态、匿名页与
//! per-Thread stack 纯模型
//!（`docs/architecture/system-services/memory-service.md` §2.19.1–2.19.4）。
//!
//! 由正式 SYSTEM 服务 crate 持有的 host 可测机制，**尚未接入生产 trap/IPC**。
//! Native MM 后续必须以 kernel-sealed caller 与 exact object/mapping 重查接入；
//! 本地计数、resident_binding 和 token 不提供 capability 或 backing receipt。
//! 内核只保留由 MM 安装并带 epoch 的派生 `KernelMappingView`。
//!
//! 不变量（可证伪，全部有测试）：
//! 1. 承诺无匿名 overcommit：Preserve commitment 与 resident/cache
//!    分账并分别受 ceiling 约束；
//! 2. 地址预留（VirtualReserved）不产生字节承诺；
//! 3. 匿名页首次物化使用线性 prepare/commit/abort；栈只向低地址逐页增长，
//!    commitment/resident 失败不推进 frontier，same-page fault 只合并 operation。
//!
//! canonical/guard/overlap 与域分离 placement 算法在无权威 `layout-core`
//! crate；本模块消费其结果，但不兼容重导出。SYSTEM MM 仍是普通进程 layout
//! registry、entropy approval 与 MappingRecord/seal 的唯一权威。

/// Complete ordinary input reconstruction. This remains a pure checker until the original
/// MM operation/creator path supplies independently provisioned inputs and actual Source custody.
#[cfg(any(all(target_os = "scriptos", feature = "package-verification"), test))]
#[path = "mm_ordinary_input.rs"]
pub mod ordinary_inputs;

/// Approve the actual MM bootstrap arena from the authenticated original import registry.
/// Caller supplies the current linker GVA; another AddressSpace may use that same GVA.
pub fn approve_boot_wired_heap<const ROOTS: usize, const OBJECTS: usize, const PAGES: usize>(
    registry: &crate::mm_registry::MmBootRegistry<ROOTS, OBJECTS, PAGES>,
    base: u64,
    source: Option<shared::boot_native_source::BootNativeSourceSelection>,
) -> Result<u64, shared::kernel_abi::KernelStatus> {
    use shared::{kernel_abi::KernelStatus, memory_security::MemorySecurityClass};
    const BYTES: u64 = shared::system_boot::MM_BOOT_WIRED_HEAP_BYTES as u64;
    let invalid = KernelStatus::InvalidDescriptor;
    let header = registry.header().ok_or(invalid)?;
    #[cfg(feature = "c4-memory-import")]
    if source.is_some_and(|source| {
        source.workspace() != header.memory_policy.system_workspace_id
            || source.workspace_generation() != header.memory_policy.workspace_generation
    }) {
        return Err(invalid);
    }
    #[cfg(not(feature = "c4-memory-import"))]
    if source.is_some() {
        return Err(invalid);
    }
    let root = registry
        .root(shared::system_boot::C3_MM_ROOT_INDEX as usize)
        .ok_or(invalid)?;
    if root.role
        != shared::system_boot::C3_ROOT_ROLE_IDS[shared::system_boot::C3_MM_ROOT_INDEX as usize]
        || base % mem::PAGE as u64 != 0
    {
        return Err(invalid);
    }
    let mut count = 0;
    for index in 0..header.object_count as usize {
        let object = registry.object(index).ok_or(invalid)?;
        if object.root_index != root.root_index || object.address_space != root.address_space {
            continue;
        }
        if object.base == base {
            if object.size != BYTES
                || object.alignment < mem::PAGE as u64
                || object.source_kind != 0
                || object.source_bytes != 0
                || object.source_offset != 0
                || object.content_sealed
                || object.guard_low_size != 0
                || object.guard_high_size != 0
                || object.permissions != 3
                || object.kind != 0
                || object.share != 0
                || object.population != 0
                || object.committed_size != 0
                || object.page_count != BYTES / 4096
                || object.security_class != MemorySecurityClass::Ordinary
            {
                return Err(invalid);
            }
            count += 1;
        }
    }
    if count != 1 {
        return Err(invalid);
    }
    // stage verified resident coverage and root/workspace accounting for FullyMapped imports.
    Ok(header.generation)
}

use core::sync::atomic::{AtomicU64, Ordering};

use layout_core::{PlacedRegion, RegionKind, PAGE_SIZE};

/// 每个 SYSTEM MM 进程内的 commitment ledger 代际。0 不使用，
/// 计数器耗尽后不回绕；MM 重启时旧 region 状态也已不可存活。
static NEXT_LEDGER_ID: AtomicU64 = AtomicU64::new(1);

/// MM-local logical object/operation identities. They are journal keys, not public
/// capabilities; exhaustion retires the authority rather than wrapping into ABA.
static NEXT_MEMORY_OBJECT_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_MATERIALIZATION_OPERATION_ID: AtomicU64 = AtomicU64::new(1);

/// Commitment 四态（MM-2）：表达"这段地址承诺了什么字节责任"。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitmentState {
    /// 只预留虚拟区间，无内容、无字节承诺（heap/stack 的预留上限区）。
    VirtualReserved,
    /// 已承诺且内容必须保留：不可丢弃、不可由外部重建（匿名已写页、
    /// 已增长的栈带）。
    PreserveCommitted,
    /// 已承诺且驻留，但允许受控迁移（demote 回 PreserveCommitted）。
    Resident,
    /// 已驻留但可从 sealed backing 精确重建（sealed Native image 页）；
    /// 丢弃后回到 VirtualReserved，不产生数据丢失。
    ReloadableResident,
}

/// 非法转换的结构化错误（转换表是权威，测试逐项锁定）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitmentError {
    /// 从当前状态到目标状态的转换不存在。
    InvalidTransition,
    /// 承诺对账失败：会超过 commitment ceiling（无匿名 overcommit）。
    OverCommitted,
    /// 释放量超过该状态当前持有量（对账破坏）。
    Underflow,
    /// 零长度或非 4KiB 整页区域。
    MalformedRegion,
    /// region 由另一个 ledger 铸造，不得跨计费权威迁移。
    ForeignRegion,
    /// ledger 代际空间耗尽；不回绕复用旧身份。
    LedgerIdentityExhausted,
}

/// 单个区域的 commitment 记录：状态 + 该状态持有的字节数。
///
/// 区域尺寸在 commit 时固定；状态转换只改变分类，不改变尺寸。
#[derive(Debug, PartialEq, Eq)]
pub struct RegionCommitment {
    ledger_id: u64,
    state: CommitmentState,
    bytes: u64,
}

impl RegionCommitment {
    pub const fn state(&self) -> CommitmentState {
        self.state
    }

    pub const fn bytes(&self) -> u64 {
        self.bytes
    }

    pub const fn is_reloadable(&self) -> bool {
        matches!(self.state, CommitmentState::ReloadableResident)
    }
}

/// 转换表（唯一权威）：
///
/// ```text
/// VirtualReserved --commit_preserve--> PreserveCommitted
/// VirtualReserved --commit_reloadable--> ReloadableResident
/// PreserveCommitted --materialize--> Resident
/// Resident --demote--> PreserveCommitted
/// ReloadableResident --drop--> VirtualReserved
/// ```
/// 全局 commitment 对账：Virtual reservation、Preserve commitment 与
/// resident 是三笔独立账。ReloadableResident 只占 resident/cache ceiling，
/// 不冒充 Preserve commitment。
///
/// 只有 PreserveCommitted/Resident/ReloadableResident 计入承诺字节；
/// VirtualReserved 是纯地址预留，不计入。
#[derive(Debug, PartialEq, Eq)]
pub struct CommitmentLedger {
    id: u64,
    reserved_bytes: u64,
    preserve_bytes: u64,
    resident_preserve_bytes: u64,
    reloadable_resident_bytes: u64,
    preserve_ceiling: u64,
    resident_ceiling: u64,
}

impl CommitmentLedger {
    pub fn new(preserve_ceiling: u64, resident_ceiling: u64) -> Result<Self, CommitmentError> {
        let id = NEXT_LEDGER_ID
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                current.checked_add(1)
            })
            .map_err(|_| CommitmentError::LedgerIdentityExhausted)?;
        Ok(Self {
            id,
            reserved_bytes: 0,
            preserve_bytes: 0,
            resident_preserve_bytes: 0,
            reloadable_resident_bytes: 0,
            preserve_ceiling,
            resident_ceiling,
        })
    }

    pub fn committed_bytes(&self) -> u64 {
        self.preserve_bytes
            .checked_add(self.resident_preserve_bytes)
            .expect("private Preserve counters maintain a checked invariant")
    }

    pub fn resident_bytes(&self) -> u64 {
        self.resident_preserve_bytes
            .checked_add(self.reloadable_resident_bytes)
            .expect("private resident counters maintain a checked invariant")
    }

    pub const fn reserved_bytes(&self) -> u64 {
        self.reserved_bytes
    }

    fn snapshot(&self) -> Self {
        Self {
            id: self.id,
            reserved_bytes: self.reserved_bytes,
            preserve_bytes: self.preserve_bytes,
            resident_preserve_bytes: self.resident_preserve_bytes,
            reloadable_resident_bytes: self.reloadable_resident_bytes,
            preserve_ceiling: self.preserve_ceiling,
            resident_ceiling: self.resident_ceiling,
        }
    }

    /// Region 只能由唯一账本登记并返回；状态字段私有且 Region 非 Copy/Clone，
    /// 普通调用方不能先伪造/复制 Region 再要求账本追认。
    pub fn reserve(&mut self, bytes: u64) -> Result<RegionCommitment, CommitmentError> {
        if bytes == 0 || bytes & 0xfff != 0 {
            return Err(CommitmentError::MalformedRegion);
        }
        self.reserved_bytes = self
            .reserved_bytes
            .checked_add(bytes)
            .ok_or(CommitmentError::OverCommitted)?;
        Ok(RegionCommitment {
            ledger_id: self.id,
            state: CommitmentState::VirtualReserved,
            bytes,
        })
    }

    pub fn commit_preserve(
        &mut self,
        region: &mut RegionCommitment,
    ) -> Result<(), CommitmentError> {
        self.transition(
            region,
            CommitmentState::VirtualReserved,
            CommitmentState::PreserveCommitted,
        )
    }

    pub fn materialize(&mut self, region: &mut RegionCommitment) -> Result<(), CommitmentError> {
        self.transition(
            region,
            CommitmentState::PreserveCommitted,
            CommitmentState::Resident,
        )
    }

    pub fn demote(&mut self, region: &mut RegionCommitment) -> Result<(), CommitmentError> {
        self.transition(
            region,
            CommitmentState::Resident,
            CommitmentState::PreserveCommitted,
        )
    }

    pub fn commit_reloadable(
        &mut self,
        region: &mut RegionCommitment,
    ) -> Result<(), CommitmentError> {
        self.transition(
            region,
            CommitmentState::VirtualReserved,
            CommitmentState::ReloadableResident,
        )
    }

    pub fn drop_reloadable(
        &mut self,
        region: &mut RegionCommitment,
    ) -> Result<(), CommitmentError> {
        self.transition(
            region,
            CommitmentState::ReloadableResident,
            CommitmentState::VirtualReserved,
        )
    }

    /// 新匿名页首次物化的复合事务：只有 Preserve 与 resident 两个 ceiling
    /// 都能兑现时才把 exact page 从 VirtualReserved 直接推进到 Resident。
    /// 这是 prepare 阶段的内部复合边，不是第五种公开 commitment 状态。
    fn materialize_new_preserve(
        &mut self,
        region: &mut RegionCommitment,
    ) -> Result<(), CommitmentError> {
        self.transition(
            region,
            CommitmentState::VirtualReserved,
            CommitmentState::Resident,
        )
    }

    /// 仅允许撤销尚未经 kernel install 线性化的 fresh anonymous prepare。
    /// 已发布页必须走 unmap/D90 + scrub，不能调用本边。
    fn rollback_new_preserve(
        &mut self,
        region: &mut RegionCommitment,
    ) -> Result<(), CommitmentError> {
        self.transition(
            region,
            CommitmentState::Resident,
            CommitmentState::VirtualReserved,
        )
    }

    fn transition(
        &mut self,
        region: &mut RegionCommitment,
        expected: CommitmentState,
        target: CommitmentState,
    ) -> Result<(), CommitmentError> {
        if region.ledger_id != self.id {
            return Err(CommitmentError::ForeignRegion);
        }
        if region.state != expected {
            return Err(CommitmentError::InvalidTransition);
        }
        let mut next_ledger = self.snapshot();
        next_ledger.reserved_bytes = next_ledger
            .reserved_bytes
            .checked_sub(if expected == CommitmentState::VirtualReserved {
                region.bytes
            } else {
                0
            })
            .ok_or(CommitmentError::Underflow)?;
        next_ledger.preserve_bytes = next_ledger
            .preserve_bytes
            .checked_sub(if expected == CommitmentState::PreserveCommitted {
                region.bytes
            } else {
                0
            })
            .ok_or(CommitmentError::Underflow)?;
        next_ledger.resident_preserve_bytes = next_ledger
            .resident_preserve_bytes
            .checked_sub(if expected == CommitmentState::Resident {
                region.bytes
            } else {
                0
            })
            .ok_or(CommitmentError::Underflow)?;
        next_ledger.reloadable_resident_bytes = next_ledger
            .reloadable_resident_bytes
            .checked_sub(if expected == CommitmentState::ReloadableResident {
                region.bytes
            } else {
                0
            })
            .ok_or(CommitmentError::Underflow)?;
        next_ledger.reserved_bytes = next_ledger
            .reserved_bytes
            .checked_add(if target == CommitmentState::VirtualReserved {
                region.bytes
            } else {
                0
            })
            .ok_or(CommitmentError::OverCommitted)?;
        next_ledger.preserve_bytes = next_ledger
            .preserve_bytes
            .checked_add(if target == CommitmentState::PreserveCommitted {
                region.bytes
            } else {
                0
            })
            .ok_or(CommitmentError::OverCommitted)?;
        next_ledger.resident_preserve_bytes = next_ledger
            .resident_preserve_bytes
            .checked_add(if target == CommitmentState::Resident {
                region.bytes
            } else {
                0
            })
            .ok_or(CommitmentError::OverCommitted)?;
        next_ledger.reloadable_resident_bytes = next_ledger
            .reloadable_resident_bytes
            .checked_add(if target == CommitmentState::ReloadableResident {
                region.bytes
            } else {
                0
            })
            .ok_or(CommitmentError::OverCommitted)?;
        let committed_bytes = next_ledger
            .preserve_bytes
            .checked_add(next_ledger.resident_preserve_bytes)
            .ok_or(CommitmentError::OverCommitted)?;
        let resident_bytes = next_ledger
            .resident_preserve_bytes
            .checked_add(next_ledger.reloadable_resident_bytes)
            .ok_or(CommitmentError::OverCommitted)?;
        if committed_bytes > next_ledger.preserve_ceiling
            || resident_bytes > next_ledger.resident_ceiling
        {
            return Err(CommitmentError::OverCommitted);
        }
        *self = next_ledger;
        region.state = target;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingMaterialization {
    operation_id: u64,
    prior: CommitmentState,
}

#[derive(Debug, PartialEq, Eq)]
struct AnonymousPage {
    commitment: RegionCommitment,
    /// MM recovery journal/page-authority local key；不是可传递 page handle。
    resident_binding: Option<u64>,
    pending: Option<PendingMaterialization>,
}

/// 匿名页物化的 service-side 结构化错误。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnonymousFaultError {
    MalformedObject,
    InvalidPage,
    NotCommitted,
    CommitmentUnavailable,
    CommitmentInvariantBroken,
    IdentityExhausted,
    StaleOperation,
    InvalidResidentBinding,
}

/// 线性 prepare token。它不实现 Copy/Clone；exact object/page/operation
/// 必须由同一 MM authority commit 或 abort。
#[derive(Debug, PartialEq, Eq)]
pub struct PreparedAnonymousPage {
    object_id: u64,
    object_generation: u32,
    page_index: u32,
    operation_id: u64,
}

impl PreparedAnonymousPage {
    pub const fn object_id(&self) -> u64 {
        self.object_id
    }

    pub const fn object_generation(&self) -> u32 {
        self.object_generation
    }

    pub const fn page_index(&self) -> u32 {
        self.page_index
    }

    pub const fn operation_id(&self) -> u64 {
        self.operation_id
    }
}

/// MM 对一个匿名对象页 fault 的决定。Prepared 要求 page authority 提供
/// fresh exclusive page，随后 kernel 按 FreshAnonymousZero 机械清零；
/// Existing 只允许重装已经保存 bytes 的 exact resident binding。
#[derive(Debug, PartialEq, Eq)]
pub enum AnonymousFaultPlan {
    Prepared(PreparedAnonymousPage),
    Coalesced { operation_id: u64 },
    Existing { resident_binding: u64 },
}

/// 固定容量的匿名 MemoryObject 页账本。`N` 是服务实现上限；`page_count`
/// 是本对象的 exact 逻辑长度。每页独立持有四态 commitment，避免用一条
/// whole-range state 无法表达部分栈增长。
pub struct AnonymousMemoryObject<const N: usize> {
    id: u64,
    generation: u32,
    page_count: usize,
    pages: [Option<AnonymousPage>; N],
}

impl<const N: usize> AnonymousMemoryObject<N> {
    pub fn new_reserved(
        page_count: usize,
        ledger: &mut CommitmentLedger,
    ) -> Result<Self, AnonymousFaultError> {
        let id = NEXT_MEMORY_OBJECT_ID
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                current.checked_add(1)
            })
            .map_err(|_| AnonymousFaultError::IdentityExhausted)?;
        if page_count == 0 || page_count > N {
            return Err(AnonymousFaultError::MalformedObject);
        }
        let page_count_u64 =
            u64::try_from(page_count).map_err(|_| AnonymousFaultError::MalformedObject)?;
        let bytes = page_count_u64
            .checked_mul(PAGE_SIZE)
            .ok_or(AnonymousFaultError::MalformedObject)?;
        let mut next_ledger = ledger.snapshot();
        next_ledger.reserved_bytes = next_ledger
            .reserved_bytes
            .checked_add(bytes)
            .ok_or(AnonymousFaultError::CommitmentUnavailable)?;
        let mut pages: [Option<AnonymousPage>; N] = core::array::from_fn(|_| None);
        for page in pages.iter_mut().take(page_count) {
            *page = Some(AnonymousPage {
                commitment: RegionCommitment {
                    ledger_id: ledger.id,
                    state: CommitmentState::VirtualReserved,
                    bytes: PAGE_SIZE,
                },
                resident_binding: None,
                pending: None,
            });
        }
        *ledger = next_ledger;
        Ok(Self {
            id,
            generation: 1,
            page_count,
            pages,
        })
    }

    pub fn new_committed(
        page_count: usize,
        ledger: &mut CommitmentLedger,
    ) -> Result<Self, AnonymousFaultError> {
        let mut next_ledger = ledger.snapshot();
        let mut object = Self::new_reserved(page_count, &mut next_ledger)?;
        object.commit_range(0, page_count, &mut next_ledger)?;
        *ledger = next_ledger;
        Ok(object)
    }

    pub const fn id(&self) -> u64 {
        self.id
    }

    pub const fn generation(&self) -> u32 {
        self.generation
    }

    pub const fn page_count(&self) -> usize {
        self.page_count
    }

    pub fn page_state(&self, page_index: usize) -> Option<CommitmentState> {
        self.pages
            .get(page_index)
            .and_then(Option::as_ref)
            .map(|page| page.commitment.state())
    }

    /// 同步扩大 heap/linear-memory 可见范围或建立初始 stack commitment。
    /// 全 range 预检后一次改账；失败不留下半 commit。
    pub fn commit_range(
        &mut self,
        first_page: usize,
        page_count: usize,
        ledger: &mut CommitmentLedger,
    ) -> Result<(), AnonymousFaultError> {
        let end = first_page
            .checked_add(page_count)
            .ok_or(AnonymousFaultError::InvalidPage)?;
        if page_count == 0 || end > self.page_count {
            return Err(AnonymousFaultError::InvalidPage);
        }
        for index in first_page..end {
            let page = self.pages[index]
                .as_ref()
                .ok_or(AnonymousFaultError::CommitmentInvariantBroken)?;
            if page.pending.is_some()
                || page.resident_binding.is_some()
                || page.commitment.state() != CommitmentState::VirtualReserved
                || page.commitment.ledger_id != ledger.id
            {
                return Err(AnonymousFaultError::CommitmentInvariantBroken);
            }
        }
        let bytes = u64::try_from(page_count)
            .ok()
            .and_then(|count| count.checked_mul(PAGE_SIZE))
            .ok_or(AnonymousFaultError::CommitmentUnavailable)?;
        let new_committed = ledger
            .committed_bytes()
            .checked_add(bytes)
            .ok_or(AnonymousFaultError::CommitmentUnavailable)?;
        if new_committed > ledger.preserve_ceiling {
            return Err(AnonymousFaultError::CommitmentUnavailable);
        }
        let mut next_ledger = ledger.snapshot();
        next_ledger.reserved_bytes = next_ledger
            .reserved_bytes
            .checked_sub(bytes)
            .ok_or(AnonymousFaultError::CommitmentInvariantBroken)?;
        next_ledger.preserve_bytes = next_ledger
            .preserve_bytes
            .checked_add(bytes)
            .ok_or(AnonymousFaultError::CommitmentUnavailable)?;
        for index in first_page..end {
            self.pages[index]
                .as_mut()
                .expect("preflight fixed present anonymous page")
                .commitment
                .state = CommitmentState::PreserveCommitted;
        }
        *ledger = next_ledger;
        Ok(())
    }

    /// 已经 PreserveCommitted 的普通匿名页首次物化。VirtualReserved 页必须先由
    /// heap/memory.grow 的同步 commit 扩大可见范围，不能借 fault 隐式 overcommit。
    pub fn prepare_fault(
        &mut self,
        page_index: usize,
        ledger: &mut CommitmentLedger,
    ) -> Result<AnonymousFaultPlan, AnonymousFaultError> {
        self.prepare_zero(page_index, false, ledger)
    }

    fn prepare_zero(
        &mut self,
        page_index: usize,
        allow_new_commitment: bool,
        ledger: &mut CommitmentLedger,
    ) -> Result<AnonymousFaultPlan, AnonymousFaultError> {
        let page = self
            .pages
            .get_mut(page_index)
            .and_then(Option::as_mut)
            .ok_or(AnonymousFaultError::InvalidPage)?;
        if page.commitment.ledger_id != ledger.id {
            return Err(AnonymousFaultError::CommitmentInvariantBroken);
        }
        if let Some(pending) = page.pending {
            return Ok(AnonymousFaultPlan::Coalesced {
                operation_id: pending.operation_id,
            });
        }
        if page.commitment.state() == CommitmentState::Resident {
            return page
                .resident_binding
                .map(|resident_binding| AnonymousFaultPlan::Existing { resident_binding })
                .ok_or(AnonymousFaultError::CommitmentInvariantBroken);
        }
        let prior = page.commitment.state();
        if prior == CommitmentState::VirtualReserved && !allow_new_commitment {
            return Err(AnonymousFaultError::NotCommitted);
        }
        if !matches!(
            prior,
            CommitmentState::VirtualReserved | CommitmentState::PreserveCommitted
        ) {
            return Err(AnonymousFaultError::CommitmentInvariantBroken);
        }
        let page_index_u32 =
            u32::try_from(page_index).map_err(|_| AnonymousFaultError::InvalidPage)?;
        let operation_id = NEXT_MATERIALIZATION_OPERATION_ID
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                current.checked_add(1)
            })
            .map_err(|_| AnonymousFaultError::IdentityExhausted)?;
        let transition = if prior == CommitmentState::VirtualReserved {
            ledger.materialize_new_preserve(&mut page.commitment)
        } else {
            ledger.materialize(&mut page.commitment)
        };
        if let Err(error) = transition {
            return Err(match (prior, error) {
                (CommitmentState::VirtualReserved, CommitmentError::OverCommitted) => {
                    AnonymousFaultError::CommitmentUnavailable
                }
                _ => AnonymousFaultError::CommitmentInvariantBroken,
            });
        }
        page.pending = Some(PendingMaterialization {
            operation_id,
            prior,
        });
        Ok(AnonymousFaultPlan::Prepared(PreparedAnonymousPage {
            object_id: self.id,
            object_generation: self.generation,
            page_index: page_index_u32,
            operation_id,
        }))
    }

    fn pending_for(
        &self,
        prepared: &PreparedAnonymousPage,
    ) -> Result<(usize, PendingMaterialization), AnonymousFaultError> {
        if prepared.object_id != self.id || prepared.object_generation != self.generation {
            return Err(AnonymousFaultError::StaleOperation);
        }
        let index = prepared.page_index as usize;
        let page = self
            .pages
            .get(index)
            .and_then(Option::as_ref)
            .ok_or(AnonymousFaultError::StaleOperation)?;
        let pending = page
            .pending
            .filter(|pending| pending.operation_id == prepared.operation_id)
            .ok_or(AnonymousFaultError::StaleOperation)?;
        Ok((index, pending))
    }

    /// 只在成功时消费 prepare token；验证失败时交还同一 token，调用者仍可
    /// 重试或在 kernel install 尚未提交的前提下 abort，不得丢弃 pending 账。
    pub fn commit_materialization(
        &mut self,
        prepared: PreparedAnonymousPage,
        resident_binding: u64,
    ) -> Result<(), (AnonymousFaultError, PreparedAnonymousPage)> {
        if resident_binding == 0 {
            return Err((AnonymousFaultError::InvalidResidentBinding, prepared));
        }
        let (index, _) = match self.pending_for(&prepared) {
            Ok(pending) => pending,
            Err(error) => return Err((error, prepared)),
        };
        let page = self.pages[index]
            .as_mut()
            .expect("pending token fixed present anonymous page");
        if page.commitment.state() != CommitmentState::Resident || page.resident_binding.is_some() {
            return Err((AnonymousFaultError::CommitmentInvariantBroken, prepared));
        }
        page.resident_binding = Some(resident_binding);
        page.pending = None;
        Ok(())
    }

    /// 失败不消费 token，也不改变 object/ledger；不能把 foreign ledger 或
    /// stale object 的拒绝变成原 authority 永远无法完成的 pending operation。
    pub fn abort_materialization(
        &mut self,
        prepared: PreparedAnonymousPage,
        ledger: &mut CommitmentLedger,
    ) -> Result<(), (AnonymousFaultError, PreparedAnonymousPage)> {
        let (index, pending) = match self.pending_for(&prepared) {
            Ok(pending) => pending,
            Err(error) => return Err((error, prepared)),
        };
        let page = self.pages[index]
            .as_mut()
            .expect("pending token fixed present anonymous page");
        if page.resident_binding.is_some() {
            return Err((AnonymousFaultError::CommitmentInvariantBroken, prepared));
        }
        let result = match pending.prior {
            CommitmentState::PreserveCommitted => ledger.demote(&mut page.commitment),
            CommitmentState::VirtualReserved => ledger.rollback_new_preserve(&mut page.commitment),
            CommitmentState::Resident | CommitmentState::ReloadableResident => {
                return Err((AnonymousFaultError::CommitmentInvariantBroken, prepared));
            }
        };
        if result.is_err() {
            return Err((AnonymousFaultError::CommitmentInvariantBroken, prepared));
        }
        page.pending = None;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StackViolationReason {
    OutsideReservation,
    GuardPage,
    GrowthGap,
    UnalignedFaultPage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StackFaultError {
    MalformedReservation,
    MemoryViolation(StackViolationReason),
    StackLimitExceeded,
    CommitmentInvariantBroken,
    IdentityExhausted,
    StaleOperation,
    InvalidResidentBinding,
}

/// 向低地址、逐 4KiB 页增长的 per-Thread stack authority。range 与双 guard
/// 来自 SYSTEM MM 以 `layout-core` 机制生成的 registry；frontier 只在 fresh
/// page install 成功后推进。
pub struct ThreadStackReservation<const N: usize> {
    region: PlacedRegion,
    object: AnonymousMemoryObject<N>,
    committed_frontier: u64,
    pending_growth: Option<u64>,
}

impl<const N: usize> ThreadStackReservation<N> {
    pub fn new(
        region: PlacedRegion,
        initial_committed_pages: usize,
        ledger: &mut CommitmentLedger,
    ) -> Result<Self, StackFaultError> {
        let page_count = usize::try_from(region.size() / PAGE_SIZE)
            .map_err(|_| StackFaultError::MalformedReservation)?;
        if region.kind() != RegionKind::Stack
            || region.size() == 0
            || region.size() & (PAGE_SIZE - 1) != 0
            || region.guard_low_size() < PAGE_SIZE
            || region.guard_high_size() < PAGE_SIZE
            || initial_committed_pages == 0
            || initial_committed_pages > page_count
            || page_count > N
        {
            return Err(StackFaultError::MalformedReservation);
        }
        let mut next_ledger = ledger.snapshot();
        let mut object = AnonymousMemoryObject::new_reserved(page_count, &mut next_ledger)
            .map_err(map_stack_anonymous_error)?;
        let first = page_count - initial_committed_pages;
        object
            .commit_range(first, initial_committed_pages, &mut next_ledger)
            .map_err(map_stack_anonymous_error)?;
        let committed_frontier = region
            .start()
            .checked_add(
                u64::try_from(first)
                    .ok()
                    .and_then(|pages| pages.checked_mul(PAGE_SIZE))
                    .ok_or(StackFaultError::MalformedReservation)?,
            )
            .ok_or(StackFaultError::MalformedReservation)?;
        *ledger = next_ledger;
        Ok(Self {
            region,
            object,
            committed_frontier,
            pending_growth: None,
        })
    }

    pub const fn committed_frontier(&self) -> u64 {
        self.committed_frontier
    }

    pub const fn reserved_range(&self) -> (u64, u64) {
        (self.region.start(), self.region.end())
    }

    pub const fn guard_low_range(&self) -> (u64, u64) {
        (self.region.guard_start(), self.region.start())
    }

    pub const fn guard_high_range(&self) -> (u64, u64) {
        (self.region.end(), self.region.guard_end())
    }

    pub const fn object_id(&self) -> u64 {
        self.object.id()
    }

    pub fn page_state(&self, page_index: usize) -> Option<CommitmentState> {
        self.object.page_state(page_index)
    }

    pub fn prepare_fault(
        &mut self,
        fault_page_gva: u64,
        ledger: &mut CommitmentLedger,
    ) -> Result<AnonymousFaultPlan, StackFaultError> {
        if fault_page_gva & (PAGE_SIZE - 1) != 0 {
            return Err(StackFaultError::MemoryViolation(
                StackViolationReason::UnalignedFaultPage,
            ));
        }
        if (fault_page_gva >= self.region.guard_start() && fault_page_gva < self.region.start())
            || (fault_page_gva >= self.region.end() && fault_page_gva < self.region.guard_end())
        {
            return Err(StackFaultError::MemoryViolation(
                StackViolationReason::GuardPage,
            ));
        }
        if fault_page_gva < self.region.start() || fault_page_gva >= self.region.end() {
            return Err(StackFaultError::MemoryViolation(
                StackViolationReason::OutsideReservation,
            ));
        }
        let page_index = usize::try_from((fault_page_gva - self.region.start()) / PAGE_SIZE)
            .map_err(|_| StackFaultError::MalformedReservation)?;
        if fault_page_gva < self.committed_frontier {
            let next_growth = self
                .committed_frontier
                .checked_sub(PAGE_SIZE)
                .ok_or(StackFaultError::CommitmentInvariantBroken)?;
            if fault_page_gva != next_growth {
                return Err(StackFaultError::MemoryViolation(
                    StackViolationReason::GrowthGap,
                ));
            }
            if self
                .pending_growth
                .is_some_and(|operation| operation != pending_operation(&self.object, page_index))
            {
                return Err(StackFaultError::CommitmentInvariantBroken);
            }
            let plan = self
                .object
                .prepare_zero(page_index, true, ledger)
                .map_err(map_stack_anonymous_error)?;
            if let AnonymousFaultPlan::Prepared(prepared) = &plan {
                self.pending_growth = Some(prepared.operation_id());
            }
            return Ok(plan);
        }
        self.object
            .prepare_zero(page_index, false, ledger)
            .map_err(map_stack_anonymous_error)
    }

    pub fn commit_materialization(
        &mut self,
        prepared: PreparedAnonymousPage,
        resident_binding: u64,
    ) -> Result<(), (StackFaultError, PreparedAnonymousPage)> {
        let operation = prepared.operation_id();
        let growth = self.pending_growth == Some(operation);
        let next_frontier = if growth {
            let Some(frontier) = self.committed_frontier.checked_sub(PAGE_SIZE) else {
                return Err((StackFaultError::CommitmentInvariantBroken, prepared));
            };
            Some(frontier)
        } else {
            None
        };
        self.object
            .commit_materialization(prepared, resident_binding)
            .map_err(|(error, prepared)| (map_stack_anonymous_error(error), prepared))?;
        if let Some(next_frontier) = next_frontier {
            self.committed_frontier = next_frontier;
            self.pending_growth = None;
        }
        Ok(())
    }

    pub fn abort_materialization(
        &mut self,
        prepared: PreparedAnonymousPage,
        ledger: &mut CommitmentLedger,
    ) -> Result<(), (StackFaultError, PreparedAnonymousPage)> {
        let operation = prepared.operation_id();
        let growth = self.pending_growth == Some(operation);
        self.object
            .abort_materialization(prepared, ledger)
            .map_err(|(error, prepared)| (map_stack_anonymous_error(error), prepared))?;
        if growth {
            self.pending_growth = None;
        }
        Ok(())
    }
}

fn pending_operation<const N: usize>(object: &AnonymousMemoryObject<N>, page: usize) -> u64 {
    object
        .pages
        .get(page)
        .and_then(Option::as_ref)
        .and_then(|page| page.pending)
        .map_or(0, |pending| pending.operation_id)
}

fn map_stack_anonymous_error(error: AnonymousFaultError) -> StackFaultError {
    match error {
        AnonymousFaultError::MalformedObject | AnonymousFaultError::InvalidPage => {
            StackFaultError::MalformedReservation
        }
        AnonymousFaultError::NotCommitted => StackFaultError::CommitmentInvariantBroken,
        AnonymousFaultError::CommitmentUnavailable => StackFaultError::StackLimitExceeded,
        AnonymousFaultError::CommitmentInvariantBroken => {
            StackFaultError::CommitmentInvariantBroken
        }
        AnonymousFaultError::IdentityExhausted => StackFaultError::IdentityExhausted,
        AnonymousFaultError::StaleOperation => StackFaultError::StaleOperation,
        AnonymousFaultError::InvalidResidentBinding => StackFaultError::InvalidResidentBinding,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use layout_core::{LayoutGenerator, VirtualLayoutRegistry};

    const MIB: u64 = 1024 * 1024;

    #[test]
    fn four_state_transitions_follow_the_table() {
        let mut ledger = CommitmentLedger::new(4096, 4096).unwrap();
        let mut region = ledger.reserve(4096).unwrap();
        // Reserved 只能 commit（preserve 或 reloadable）。
        assert_eq!(
            ledger.materialize(&mut region),
            Err(CommitmentError::InvalidTransition)
        );
        assert_eq!(
            ledger.demote(&mut region),
            Err(CommitmentError::InvalidTransition)
        );
        assert_eq!(
            ledger.drop_reloadable(&mut region),
            Err(CommitmentError::InvalidTransition)
        );
        // preserve 链：Reserved -> PreserveCommitted -> Resident -> demote。
        ledger.commit_preserve(&mut region).unwrap();
        assert_eq!(region.state(), CommitmentState::PreserveCommitted);
        ledger.materialize(&mut region).unwrap();
        assert_eq!(region.state(), CommitmentState::Resident);
        ledger.demote(&mut region).unwrap();
        assert_eq!(region.state(), CommitmentState::PreserveCommitted);
        // PreserveCommitted 不可丢弃。
        assert_eq!(
            ledger.drop_reloadable(&mut region),
            Err(CommitmentError::InvalidTransition)
        );
        // reloadable 链：Reserved -> ReloadableResident -> drop 回 Reserved。
        let mut reloadable_ledger = CommitmentLedger::new(0, 4096).unwrap();
        let mut reloadable = reloadable_ledger.reserve(4096).unwrap();
        reloadable_ledger
            .commit_reloadable(&mut reloadable)
            .unwrap();
        assert!(reloadable.is_reloadable());
        assert_eq!(
            reloadable_ledger.commit_preserve(&mut reloadable),
            Err(CommitmentError::InvalidTransition)
        );
        reloadable_ledger.drop_reloadable(&mut reloadable).unwrap();
        assert_eq!(reloadable.state(), CommitmentState::VirtualReserved);
        assert!(!reloadable.is_reloadable());
    }

    #[test]
    fn ledger_enforces_no_anonymous_overcommit() {
        let mut ledger = CommitmentLedger::new(2 * 4096, 2 * 4096).unwrap();
        let mut region = ledger.reserve(4096).unwrap();
        ledger.commit_preserve(&mut region).unwrap();
        assert_eq!(ledger.committed_bytes(), 4096);

        let mut second = ledger.reserve(4096).unwrap();
        ledger.commit_preserve(&mut second).unwrap();
        assert_eq!(ledger.committed_bytes(), 2 * 4096);

        // 第三个 4KiB 承诺 = overcommit 拒绝，且 Region/账本均保持原状。
        let mut third = ledger.reserve(4096).unwrap();
        let committed_before = ledger.committed_bytes();
        let reserved_before = ledger.reserved_bytes();
        assert_eq!(
            ledger.commit_preserve(&mut third),
            Err(CommitmentError::OverCommitted)
        );
        assert_eq!(third.state(), CommitmentState::VirtualReserved);
        assert_eq!(ledger.committed_bytes(), committed_before);
        assert_eq!(ledger.reserved_bytes(), reserved_before);

        // 地址预留不计入承诺。
        let mut roomy = CommitmentLedger::new(4096, 4096).unwrap();
        let reserved_only = roomy.reserve(MIB).unwrap();
        assert_eq!(roomy.committed_bytes(), 0);
        assert_eq!(roomy.reserved_bytes(), MIB);
        assert_eq!(reserved_only.bytes(), MIB);
    }

    #[test]
    fn reloadable_drop_releases_commitment() {
        // clean exact-backing cache 只占 resident，不消耗 Preserve commitment。
        let mut ledger = CommitmentLedger::new(0, 4096).unwrap();
        let mut region = ledger.reserve(4096).unwrap();
        ledger.commit_reloadable(&mut region).unwrap();
        assert_eq!(ledger.committed_bytes(), 0);
        assert_eq!(ledger.resident_bytes(), 4096);
        ledger.drop_reloadable(&mut region).unwrap();
        assert_eq!(ledger.committed_bytes(), 0);
        assert_eq!(ledger.resident_bytes(), 0);
        assert_eq!(ledger.reserved_bytes(), 4096);
    }

    #[test]
    fn resident_ceiling_failure_is_atomic_and_distinct_from_preserve() {
        let mut ledger = CommitmentLedger::new(2 * 4096, 4096).unwrap();
        let mut first = ledger.reserve(4096).unwrap();
        let mut second = ledger.reserve(4096).unwrap();
        ledger.commit_preserve(&mut first).unwrap();
        ledger.commit_preserve(&mut second).unwrap();
        assert_eq!(ledger.committed_bytes(), 2 * 4096);
        ledger.materialize(&mut first).unwrap();
        assert_eq!(ledger.resident_bytes(), 4096);
        assert_eq!(
            ledger.materialize(&mut second),
            Err(CommitmentError::OverCommitted)
        );
        assert_eq!(second.state(), CommitmentState::PreserveCommitted);
        assert_eq!(ledger.committed_bytes(), 2 * 4096);
        assert_eq!(ledger.resident_bytes(), 4096);
    }

    #[test]
    fn commitment_regions_must_be_nonzero_whole_pages() {
        let mut ledger = CommitmentLedger::new(u64::MAX, u64::MAX).unwrap();
        assert_eq!(ledger.reserve(0), Err(CommitmentError::MalformedRegion));
        assert_eq!(ledger.reserve(4097), Err(CommitmentError::MalformedRegion));
        assert_eq!(ledger.reserved_bytes(), 0);
    }

    #[test]
    fn preserve_candidate_aggregate_overflow_is_rejected_atomically() {
        let half = 1_u64 << 63;
        let mut ledger = CommitmentLedger::new(u64::MAX, u64::MAX).unwrap();
        let mut first = ledger.reserve(half).unwrap();
        ledger.commit_preserve(&mut first).unwrap();
        let mut second = ledger.reserve(half).unwrap();
        let ledger_before = ledger.snapshot();

        assert_eq!(
            ledger.materialize_new_preserve(&mut second),
            Err(CommitmentError::OverCommitted)
        );
        assert_eq!(ledger, ledger_before);
        assert_eq!(second.state(), CommitmentState::VirtualReserved);
    }

    #[test]
    fn resident_candidate_aggregate_overflow_is_rejected_atomically() {
        let half = 1_u64 << 63;
        let mut ledger = CommitmentLedger::new(u64::MAX, u64::MAX).unwrap();
        let mut first = ledger.reserve(half).unwrap();
        ledger.materialize_new_preserve(&mut first).unwrap();
        let mut second = ledger.reserve(half).unwrap();
        let ledger_before = ledger.snapshot();

        assert_eq!(
            ledger.commit_reloadable(&mut second),
            Err(CommitmentError::OverCommitted)
        );
        assert_eq!(ledger, ledger_before);
        assert_eq!(second.state(), CommitmentState::VirtualReserved);
    }

    #[test]
    fn aggregate_at_page_aligned_u64_boundary_is_accepted() {
        let first_bytes = (1_u64 << 63) - PAGE_SIZE;
        let second_bytes = 1_u64 << 63;
        let mut ledger = CommitmentLedger::new(u64::MAX, u64::MAX).unwrap();
        let mut first = ledger.reserve(first_bytes).unwrap();
        ledger.commit_preserve(&mut first).unwrap();
        let mut second = ledger.reserve(second_bytes).unwrap();

        ledger.materialize_new_preserve(&mut second).unwrap();

        assert_eq!(ledger.committed_bytes(), first_bytes + second_bytes);
        assert_eq!(ledger.resident_bytes(), second_bytes);
        assert_eq!(second.state(), CommitmentState::Resident);
    }

    #[test]
    fn commitment_region_cannot_cross_ledger_authority() {
        let mut first = CommitmentLedger::new(4096, 4096).unwrap();
        let mut second = CommitmentLedger::new(4096, 4096).unwrap();
        let mut first_region = first.reserve(4096).unwrap();
        let _second_region = second.reserve(4096).unwrap();

        assert_eq!(
            second.commit_preserve(&mut first_region),
            Err(CommitmentError::ForeignRegion)
        );
        assert_eq!(first_region.state(), CommitmentState::VirtualReserved);
        assert_eq!(first.reserved_bytes(), 4096);
        assert_eq!(second.reserved_bytes(), 4096);
        assert_eq!(second.committed_bytes(), 0);
    }

    #[test]
    fn committed_anonymous_zero_prepare_commit_abort_and_coalesce_are_exact() {
        let mut ledger = CommitmentLedger::new(2 * PAGE_SIZE, 2 * PAGE_SIZE).unwrap();
        let mut object = AnonymousMemoryObject::<4>::new_committed(2, &mut ledger).unwrap();
        assert_eq!(ledger.committed_bytes(), 2 * PAGE_SIZE);
        assert_eq!(ledger.resident_bytes(), 0);

        let prepared = match object.prepare_fault(0, &mut ledger).unwrap() {
            AnonymousFaultPlan::Prepared(prepared) => prepared,
            other => panic!("unexpected first anonymous plan: {other:?}"),
        };
        let operation = prepared.operation_id();
        assert_eq!(prepared.object_id(), object.id());
        assert_eq!(prepared.page_index(), 0);
        assert_eq!(object.page_state(0), Some(CommitmentState::Resident));
        assert_eq!(ledger.resident_bytes(), PAGE_SIZE);
        assert_eq!(
            object.prepare_fault(0, &mut ledger).unwrap(),
            AnonymousFaultPlan::Coalesced {
                operation_id: operation
            }
        );

        object.abort_materialization(prepared, &mut ledger).unwrap();
        assert_eq!(
            object.page_state(0),
            Some(CommitmentState::PreserveCommitted)
        );
        assert_eq!(ledger.committed_bytes(), 2 * PAGE_SIZE);
        assert_eq!(ledger.resident_bytes(), 0);

        let prepared = match object.prepare_fault(0, &mut ledger).unwrap() {
            AnonymousFaultPlan::Prepared(prepared) => prepared,
            other => panic!("unexpected retried anonymous plan: {other:?}"),
        };
        object.commit_materialization(prepared, 0x77).unwrap();
        assert_eq!(
            object.prepare_fault(0, &mut ledger).unwrap(),
            AnonymousFaultPlan::Existing {
                resident_binding: 0x77
            }
        );
        assert_eq!(
            object.prepare_fault(2, &mut ledger),
            Err(AnonymousFaultError::InvalidPage)
        );
    }

    #[test]
    fn rejected_materialization_returns_the_exact_token_for_retry() {
        let mut ledger = CommitmentLedger::new(PAGE_SIZE, PAGE_SIZE).unwrap();
        let mut object = AnonymousMemoryObject::<1>::new_committed(1, &mut ledger).unwrap();
        let AnonymousFaultPlan::Prepared(prepared) = object.prepare_fault(0, &mut ledger).unwrap()
        else {
            panic!("expected a fresh anonymous operation");
        };
        let identity = (
            prepared.object_id(),
            prepared.object_generation(),
            prepared.page_index(),
            prepared.operation_id(),
        );
        let before = ledger.snapshot();
        let (error, prepared) = object.commit_materialization(prepared, 0).unwrap_err();
        assert_eq!(error, AnonymousFaultError::InvalidResidentBinding);
        assert_eq!(
            (
                prepared.object_id(),
                prepared.object_generation(),
                prepared.page_index(),
                prepared.operation_id()
            ),
            identity
        );
        assert_eq!(ledger, before);
        assert_eq!(
            object.prepare_fault(0, &mut ledger),
            Ok(AnonymousFaultPlan::Coalesced {
                operation_id: identity.3
            })
        );
        object.commit_materialization(prepared, 0x77).unwrap();
        assert_eq!(
            object.prepare_fault(0, &mut ledger),
            Ok(AnonymousFaultPlan::Existing {
                resident_binding: 0x77
            })
        );
    }

    #[test]
    fn wrong_object_or_ledger_cannot_strand_a_prepared_page() {
        let mut ledger = CommitmentLedger::new(2 * PAGE_SIZE, 2 * PAGE_SIZE).unwrap();
        let mut owner = AnonymousMemoryObject::<1>::new_committed(1, &mut ledger).unwrap();
        let mut other = AnonymousMemoryObject::<1>::new_committed(1, &mut ledger).unwrap();
        let before_prepare = ledger.snapshot();
        let AnonymousFaultPlan::Prepared(prepared) = owner.prepare_fault(0, &mut ledger).unwrap()
        else {
            panic!("expected a fresh anonymous operation");
        };
        let operation = prepared.operation_id();
        let prepared_ledger = ledger.snapshot();
        let (error, prepared) = other.commit_materialization(prepared, 0x88).unwrap_err();
        assert_eq!(error, AnonymousFaultError::StaleOperation);
        let (error, prepared) = other
            .abort_materialization(prepared, &mut ledger)
            .unwrap_err();
        assert_eq!(error, AnonymousFaultError::StaleOperation);
        let mut foreign = CommitmentLedger::new(2 * PAGE_SIZE, 2 * PAGE_SIZE).unwrap();
        let foreign_before = foreign.snapshot();
        let (error, prepared) = owner
            .abort_materialization(prepared, &mut foreign)
            .unwrap_err();
        assert_eq!(error, AnonymousFaultError::CommitmentInvariantBroken);
        assert_eq!(prepared.operation_id(), operation);
        assert_eq!(ledger, prepared_ledger);
        assert_eq!(foreign, foreign_before);
        assert_eq!(
            other.page_state(0),
            Some(CommitmentState::PreserveCommitted)
        );
        assert_eq!(
            owner.prepare_fault(0, &mut ledger),
            Ok(AnonymousFaultPlan::Coalesced {
                operation_id: operation
            })
        );
        owner.abort_materialization(prepared, &mut ledger).unwrap();
        assert_eq!(ledger, before_prepare);
        assert_eq!(
            owner.page_state(0),
            Some(CommitmentState::PreserveCommitted)
        );
    }

    #[test]
    fn range_commit_rejects_a_bad_tail_without_changing_the_prefix_or_ledger() {
        let mut ledger = CommitmentLedger::new(3 * PAGE_SIZE, 3 * PAGE_SIZE).unwrap();
        let mut object = AnonymousMemoryObject::<4>::new_reserved(4, &mut ledger).unwrap();
        object.commit_range(2, 1, &mut ledger).unwrap();
        let before = ledger.snapshot();
        assert_eq!(
            object.commit_range(0, 3, &mut ledger),
            Err(AnonymousFaultError::CommitmentInvariantBroken)
        );
        assert_eq!(ledger, before);
        for page in [0, 1, 3] {
            assert_eq!(
                object.page_state(page),
                Some(CommitmentState::VirtualReserved)
            );
        }
        assert_eq!(
            object.page_state(2),
            Some(CommitmentState::PreserveCommitted)
        );
        object.commit_range(0, 2, &mut ledger).unwrap();
        let at_capacity = ledger.snapshot();
        assert_eq!(
            object.commit_range(3, 1, &mut ledger),
            Err(AnonymousFaultError::CommitmentUnavailable)
        );
        assert_eq!(ledger, at_capacity);
        assert_eq!(object.page_state(3), Some(CommitmentState::VirtualReserved));
    }

    fn test_stack_region() -> PlacedRegion {
        let mut registry = VirtualLayoutRegistry::<2>::new();
        registry
            .place(
                RegionKind::Stack,
                4 * PAGE_SIZE,
                PAGE_SIZE,
                PAGE_SIZE,
                PAGE_SIZE,
                0x0000_5000_0000,
                0x0000_5001_0000,
                &mut LayoutGenerator::deterministic(0x51ac).rng(),
            )
            .unwrap()
    }

    #[test]
    fn rejected_stack_growth_can_abort_then_retry_without_moving_frontier() {
        let region = test_stack_region();
        let mut ledger = CommitmentLedger::new(4 * PAGE_SIZE, 4 * PAGE_SIZE).unwrap();
        let mut stack = ThreadStackReservation::<4>::new(region, 1, &mut ledger).unwrap();
        let initial = ledger.snapshot();
        let frontier = stack.committed_frontier();
        let fault_page = frontier - PAGE_SIZE;
        let AnonymousFaultPlan::Prepared(prepared) =
            stack.prepare_fault(fault_page, &mut ledger).unwrap()
        else {
            panic!("expected stack growth");
        };
        let operation = prepared.operation_id();
        let pending = ledger.snapshot();
        let (error, prepared) = stack.commit_materialization(prepared, 0).unwrap_err();
        assert_eq!(error, StackFaultError::InvalidResidentBinding);
        let mut foreign = CommitmentLedger::new(4 * PAGE_SIZE, 4 * PAGE_SIZE).unwrap();
        let foreign_before = foreign.snapshot();
        let (error, prepared) = stack
            .abort_materialization(prepared, &mut foreign)
            .unwrap_err();
        assert_eq!(error, StackFaultError::CommitmentInvariantBroken);
        assert_eq!(foreign, foreign_before);
        assert_eq!(ledger, pending);
        assert_eq!(stack.committed_frontier(), frontier);
        assert_eq!(
            stack.prepare_fault(fault_page, &mut ledger),
            Ok(AnonymousFaultPlan::Coalesced {
                operation_id: operation
            })
        );
        stack.abort_materialization(prepared, &mut ledger).unwrap();
        assert_eq!(ledger, initial);
        assert_eq!(stack.committed_frontier(), frontier);
        let AnonymousFaultPlan::Prepared(prepared) =
            stack.prepare_fault(fault_page, &mut ledger).unwrap()
        else {
            panic!("expected a fresh retry after abort");
        };
        assert!(prepared.operation_id() > operation);
        stack.commit_materialization(prepared, 0x99).unwrap();
        assert_eq!(stack.committed_frontier(), fault_page);
        assert_eq!(ledger.committed_bytes(), 2 * PAGE_SIZE);
        assert_eq!(ledger.resident_bytes(), PAGE_SIZE);
    }

    #[test]
    fn stack_grows_down_one_page_only_after_materialization_commit() {
        let region = test_stack_region();
        let mut ledger = CommitmentLedger::new(4 * PAGE_SIZE, 4 * PAGE_SIZE).unwrap();
        let mut stack = ThreadStackReservation::<4>::new(region, 1, &mut ledger).unwrap();
        let initial_frontier = region.end() - PAGE_SIZE;
        assert_eq!(stack.committed_frontier(), initial_frontier);
        assert_eq!(ledger.committed_bytes(), PAGE_SIZE);

        // 已 commit 顶页先做 ordinary anonymous-zero，不推进 frontier。
        let top = match stack.prepare_fault(initial_frontier, &mut ledger).unwrap() {
            AnonymousFaultPlan::Prepared(prepared) => prepared,
            other => panic!("unexpected initial stack plan: {other:?}"),
        };
        stack.commit_materialization(top, 1).unwrap();
        assert_eq!(stack.committed_frontier(), initial_frontier);

        let next_page = initial_frontier - PAGE_SIZE;
        let growth = match stack.prepare_fault(next_page, &mut ledger).unwrap() {
            AnonymousFaultPlan::Prepared(prepared) => prepared,
            other => panic!("unexpected growth plan: {other:?}"),
        };
        let growth_operation = growth.operation_id();
        assert_eq!(stack.committed_frontier(), initial_frontier);
        assert_eq!(ledger.committed_bytes(), 2 * PAGE_SIZE);
        assert_eq!(
            stack.prepare_fault(next_page, &mut ledger).unwrap(),
            AnonymousFaultPlan::Coalesced {
                operation_id: growth_operation
            }
        );
        stack.commit_materialization(growth, 2).unwrap();
        assert_eq!(stack.committed_frontier(), next_page);

        let skipped = next_page - 2 * PAGE_SIZE;
        assert_eq!(
            stack.prepare_fault(skipped, &mut ledger),
            Err(StackFaultError::MemoryViolation(
                StackViolationReason::GrowthGap
            ))
        );
        assert_eq!(
            stack.prepare_fault(region.guard_start(), &mut ledger),
            Err(StackFaultError::MemoryViolation(
                StackViolationReason::GuardPage
            ))
        );
        assert_eq!(
            stack.prepare_fault(region.end(), &mut ledger),
            Err(StackFaultError::MemoryViolation(
                StackViolationReason::GuardPage
            ))
        );
    }

    #[test]
    fn stack_growth_failure_and_abort_leave_frontier_and_accounts_unchanged() {
        let region = test_stack_region();
        let mut ledger = CommitmentLedger::new(PAGE_SIZE, 2 * PAGE_SIZE).unwrap();
        let mut stack = ThreadStackReservation::<4>::new(region, 1, &mut ledger).unwrap();
        let frontier = stack.committed_frontier();
        let committed = ledger.committed_bytes();
        let resident = ledger.resident_bytes();
        assert_eq!(
            stack.prepare_fault(frontier - PAGE_SIZE, &mut ledger),
            Err(StackFaultError::StackLimitExceeded)
        );
        assert_eq!(stack.committed_frontier(), frontier);
        assert_eq!(ledger.committed_bytes(), committed);
        assert_eq!(ledger.resident_bytes(), resident);
        assert_eq!(stack.page_state(2), Some(CommitmentState::VirtualReserved));

        let mut rollback_ledger = CommitmentLedger::new(4 * PAGE_SIZE, 4 * PAGE_SIZE).unwrap();
        let mut rollback =
            ThreadStackReservation::<4>::new(region, 1, &mut rollback_ledger).unwrap();
        let frontier = rollback.committed_frontier();
        let growth = match rollback
            .prepare_fault(frontier - PAGE_SIZE, &mut rollback_ledger)
            .unwrap()
        {
            AnonymousFaultPlan::Prepared(prepared) => prepared,
            other => panic!("unexpected rollback plan: {other:?}"),
        };
        rollback
            .abort_materialization(growth, &mut rollback_ledger)
            .unwrap();
        assert_eq!(rollback.committed_frontier(), frontier);
        assert_eq!(rollback_ledger.committed_bytes(), PAGE_SIZE);
        assert_eq!(rollback_ledger.resident_bytes(), 0);
        assert_eq!(
            rollback.page_state(2),
            Some(CommitmentState::VirtualReserved)
        );
    }

    #[test]
    fn committed_zero_materialization_shortage_is_an_invariant_breach() {
        let region = test_stack_region();
        let mut ledger = CommitmentLedger::new(PAGE_SIZE, 0).unwrap();
        let mut stack = ThreadStackReservation::<4>::new(region, 1, &mut ledger).unwrap();
        let frontier = stack.committed_frontier();
        assert_eq!(
            stack.prepare_fault(frontier, &mut ledger),
            Err(StackFaultError::CommitmentInvariantBroken)
        );
        assert_eq!(
            stack.page_state(3),
            Some(CommitmentState::PreserveCommitted)
        );
        assert_eq!(ledger.committed_bytes(), PAGE_SIZE);
        assert_eq!(ledger.resident_bytes(), 0);
    }
}
