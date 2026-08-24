//! MM-2/PAGER-2 anonymous slice：SYSTEM MM 的 commitment 四态、
//! VirtualLayoutRegistry、匿名页与 per-Thread stack 纯模型
//!（`docs/architecture/system-services/memory-service.md` §2.19.1–2.19.4）。
//!
//! C2：host 可测机制，**不接生产 trap/IPC**。正式 MM 服务以后以 typed handle
//! 消费本模型；内核只保留由 MM 安装并带 epoch 的派生 `KernelMappingView`。
//!
//! 不变量（可证伪，全部有测试）：
//! 1. 承诺无匿名 overcommit：Preserve commitment 与 resident/cache
//!    分账并分别受 ceiling 约束；
//! 2. 地址预留（VirtualReserved）不产生字节承诺；
//! 3. 布局区 4KiB 对齐、canonical、两两互斥且双侧 guard 不可被覆盖；
//! 4. 同一 seed 的生成器是确定性的；跨地址空间不要求 GVA 唯一；
//! 5. 熵质量随生成记录（D115：熵不足显式记录，随机化不替代 capability/W^X）；
//! 6. 匿名页首次物化使用线性 prepare/commit/abort；栈只向低地址逐页增长，
//!    commitment/resident 失败不推进 frontier，same-page fault 只合并 operation。

use core::sync::atomic::{AtomicU64, Ordering};

pub const PAGE_SIZE: u64 = 4096;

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
        if next_ledger.committed_bytes() > next_ledger.preserve_ceiling
            || next_ledger.resident_bytes() > next_ledger.resident_ceiling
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

    pub fn commit_materialization(
        &mut self,
        prepared: PreparedAnonymousPage,
        resident_binding: u64,
    ) -> Result<(), AnonymousFaultError> {
        if resident_binding == 0 {
            return Err(AnonymousFaultError::InvalidResidentBinding);
        }
        let (index, _) = self.pending_for(&prepared)?;
        let page = self.pages[index]
            .as_mut()
            .expect("pending token fixed present anonymous page");
        if page.commitment.state() != CommitmentState::Resident || page.resident_binding.is_some() {
            return Err(AnonymousFaultError::CommitmentInvariantBroken);
        }
        page.resident_binding = Some(resident_binding);
        page.pending = None;
        Ok(())
    }

    pub fn abort_materialization(
        &mut self,
        prepared: PreparedAnonymousPage,
        ledger: &mut CommitmentLedger,
    ) -> Result<(), AnonymousFaultError> {
        let (index, pending) = self.pending_for(&prepared)?;
        let page = self.pages[index]
            .as_mut()
            .expect("pending token fixed present anonymous page");
        if page.resident_binding.is_some() {
            return Err(AnonymousFaultError::CommitmentInvariantBroken);
        }
        let result = match pending.prior {
            CommitmentState::PreserveCommitted => ledger.demote(&mut page.commitment),
            CommitmentState::VirtualReserved => ledger.rollback_new_preserve(&mut page.commitment),
            CommitmentState::Resident | CommitmentState::ReloadableResident => {
                return Err(AnonymousFaultError::CommitmentInvariantBroken);
            }
        };
        result.map_err(|_| AnonymousFaultError::CommitmentInvariantBroken)?;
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
/// 来自 VirtualLayoutRegistry；frontier 只在 fresh page install 成功后推进。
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
        let page_count = usize::try_from(region.size / PAGE_SIZE)
            .map_err(|_| StackFaultError::MalformedReservation)?;
        if region.kind != RegionKind::Stack
            || region.size == 0
            || region.size & (PAGE_SIZE - 1) != 0
            || region.guard_low_size < PAGE_SIZE
            || region.guard_high_size < PAGE_SIZE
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
            .start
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
        (self.region.start, self.region.end())
    }

    pub const fn guard_low_range(&self) -> (u64, u64) {
        (self.region.guard_start(), self.region.start)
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
        if (fault_page_gva >= self.region.guard_start() && fault_page_gva < self.region.start)
            || (fault_page_gva >= self.region.end() && fault_page_gva < self.region.guard_end())
        {
            return Err(StackFaultError::MemoryViolation(
                StackViolationReason::GuardPage,
            ));
        }
        if fault_page_gva < self.region.start || fault_page_gva >= self.region.end() {
            return Err(StackFaultError::MemoryViolation(
                StackViolationReason::OutsideReservation,
            ));
        }
        let page_index = usize::try_from((fault_page_gva - self.region.start) / PAGE_SIZE)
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
    ) -> Result<(), StackFaultError> {
        let operation = prepared.operation_id();
        let growth = self.pending_growth == Some(operation);
        let next_frontier = if growth {
            Some(
                self.committed_frontier
                    .checked_sub(PAGE_SIZE)
                    .ok_or(StackFaultError::CommitmentInvariantBroken)?,
            )
        } else {
            None
        };
        self.object
            .commit_materialization(prepared, resident_binding)
            .map_err(map_stack_anonymous_error)?;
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
    ) -> Result<(), StackFaultError> {
        let operation = prepared.operation_id();
        let growth = self.pending_growth == Some(operation);
        self.object
            .abort_materialization(prepared, ledger)
            .map_err(map_stack_anonymous_error)?;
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

/// 布局区域类别（MM-2：code/deps/private data/heap/stack 由 SYSTEM MM 在
/// 每个 AddressSpace 内独立随机分配；跨进程不要求 GVA 唯一）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionKind {
    Code,
    Deps,
    PrivateData,
    Heap,
    Stack,
}

/// 一个已放置区域：kind + 4KiB 对齐区间 + 两侧永久 guard。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacedRegion {
    kind: RegionKind,
    start: u64,
    size: u64,
    guard_low_size: u64,
    guard_high_size: u64,
}

impl PlacedRegion {
    pub const fn kind(&self) -> RegionKind {
        self.kind
    }

    pub const fn start(&self) -> u64 {
        self.start
    }

    pub const fn size(&self) -> u64 {
        self.size
    }

    pub const fn guard_low_size(&self) -> u64 {
        self.guard_low_size
    }

    pub const fn guard_high_size(&self) -> u64 {
        self.guard_high_size
    }

    pub const fn end(&self) -> u64 {
        self.start + self.size
    }

    pub const fn guard_start(&self) -> u64 {
        self.start - self.guard_low_size
    }

    pub const fn guard_end(&self) -> u64 {
        self.end() + self.guard_high_size
    }

    /// 区间或 guard 与另一区域重叠（guard 是永久不可映射区，任何覆盖都非法）。
    pub const fn overlaps_with(&self, other: &Self) -> bool {
        self.guard_start() < other.guard_end() && other.guard_start() < self.guard_end()
    }
}

/// BLAKE3 keyed counter stream。安全性来自 kernel 注入的 256-bit boot entropy
/// key；确定性 fixture 使用独立 domain 派生 key，并显式标为 degraded。
pub struct LayoutRng {
    key: [u8; 32],
    counter: u64,
}

impl LayoutRng {
    const fn new(key: [u8; 32]) -> Self {
        Self { key, counter: 0 }
    }

    pub fn next_u64(&mut self) -> Option<u64> {
        let counter = self.counter;
        self.counter = self.counter.checked_add(1)?;
        let mut hasher = blake3::Hasher::new_keyed(&self.key);
        hasher.update(b"ScriptOS/VirtualLayoutRng/v1\0");
        hasher.update(&counter.to_le_bytes());
        let digest = hasher.finalize();
        Some(u64::from_le_bytes(
            digest.as_bytes()[..8]
                .try_into()
                .expect("BLAKE3 digest has at least eight bytes"),
        ))
    }

    /// 无 modulo bias 的 `[0, upper)` 取样；counter 耗尽结构化失败。
    fn uniform_below(&mut self, upper: u64) -> Option<u64> {
        if upper == 0 {
            return None;
        }
        let zone = u64::MAX - (u64::MAX % upper);
        loop {
            let sample = self.next_u64()?;
            if sample < zone {
                return Some(sample % upper);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutError {
    CapacityExhausted,
    MalformedRange,
    PlacementExhausted,
    EntropyStreamExhausted,
}

/// VirtualLayoutRegistry：一个 AddressSpace 的布局登记（MM-2 minimal）。
///
/// 空间范围与生成随机性由构造参数给定；区域放置只在此登记表内互斥。
pub struct VirtualLayoutRegistry<const N: usize> {
    regions: [Option<PlacedRegion>; N],
    cursor: usize,
}

impl<const N: usize> VirtualLayoutRegistry<N> {
    pub const fn new() -> Self {
        Self {
            regions: [None; N],
            cursor: 0,
        }
    }

    pub fn regions(&self) -> impl Iterator<Item = PlacedRegion> + '_ {
        self.regions.iter().flatten().copied()
    }

    /// 放置一个区域：从候选窗口随机选取一个不与其他区域（含 guard）重叠的
    /// 4KiB 对齐位置。尝试上限耗尽后返回 None（窗口碎片化 = 结构化失败，
    /// 不降低对齐或破坏互斥）。
    pub fn place(
        &mut self,
        kind: RegionKind,
        size: u64,
        guard_low_size: u64,
        guard_high_size: u64,
        window_start: u64,
        window_end: u64,
        rng: &mut LayoutRng,
    ) -> Result<PlacedRegion, LayoutError> {
        if self.cursor >= N {
            return Err(LayoutError::CapacityExhausted);
        }
        if size == 0
            || size & (PAGE_SIZE - 1) != 0
            || guard_low_size & (PAGE_SIZE - 1) != 0
            || guard_high_size & (PAGE_SIZE - 1) != 0
            || window_start & 0xfff != 0
            || window_end & 0xfff != 0
            || window_start >= window_end
            || !is_sv39_canonical(window_start)
            || !is_sv39_canonical(window_end - 1)
            || ((window_start >> 38) & 1) != (((window_end - 1) >> 38) & 1)
        {
            return Err(LayoutError::MalformedRange);
        }
        let first_start = window_start
            .checked_add(guard_low_size)
            .ok_or(LayoutError::MalformedRange)?;
        let last_start = window_end
            .checked_sub(guard_high_size)
            .ok_or(LayoutError::MalformedRange)?
            .checked_sub(size)
            .ok_or(LayoutError::MalformedRange)?;
        if first_start > last_start {
            return Err(LayoutError::MalformedRange);
        }
        let slots = ((last_start - first_start) >> 12)
            .checked_add(1)
            .ok_or(LayoutError::MalformedRange)?;
        let mut candidate = PlacedRegion {
            kind,
            start: 0,
            size,
            guard_low_size,
            guard_high_size,
        };
        for _ in 0..256 {
            let page = rng
                .uniform_below(slots)
                .ok_or(LayoutError::EntropyStreamExhausted)?;
            candidate.start = first_start + (page << 12);
            let free = self
                .regions
                .iter()
                .flatten()
                .all(|existing| !candidate.overlaps_with(existing));
            if free {
                self.regions[self.cursor] = Some(candidate);
                self.cursor += 1;
                return Ok(candidate);
            }
        }
        Err(LayoutError::PlacementExhausted)
    }
}

/// 布局生成器：seed + 熵质量（D115 显式记录；M1 的 fixture 用确定性 seed
/// 并把熵质量设为 Degraded 标记，不伪造 CryptoReady）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutGenerator {
    key: [u8; 32],
    /// 熵质量：0 = 完全确定性（fixture），非 0 = 由显式熵源注入的质量标记。
    entropy_quality: u32,
}

impl LayoutGenerator {
    pub fn deterministic(seed: u64) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS/TestLayoutSeed/v1\0");
        hasher.update(&seed.to_le_bytes());
        Self {
            key: *hasher.finalize().as_bytes(),
            entropy_quality: 0,
        }
    }

    /// 由 approved boot entropy 派生某个 exact AddressSpace/layout generation
    /// 的独立布局流。调用者不能直接复用 boot key 作为多个 AS 的 RNG key；
    /// domain 字段均非零，generation 复用前必须由上层 D90 推进。
    pub fn from_entropy(
        boot_key: [u8; 32],
        entropy_quality: u32,
        address_space_id: u64,
        layout_generation: u32,
    ) -> Option<Self> {
        if entropy_quality == 0 {
            return None;
        }
        let mut nonzero = 0u8;
        let mut index = 0;
        while index < boot_key.len() {
            nonzero |= boot_key[index];
            index += 1;
        }
        if nonzero == 0 || address_space_id == 0 || layout_generation == 0 {
            None
        } else {
            let mut hasher = blake3::Hasher::new_keyed(&boot_key);
            hasher.update(b"ScriptOS/AddressSpaceLayoutKey/v1\0");
            hasher.update(&address_space_id.to_le_bytes());
            hasher.update(&layout_generation.to_le_bytes());
            Some(Self {
                key: *hasher.finalize().as_bytes(),
                entropy_quality,
            })
        }
    }

    pub const fn entropy_quality(&self) -> u32 {
        self.entropy_quality
    }

    pub const fn rng(&self) -> LayoutRng {
        LayoutRng::new(self.key)
    }
}

const fn is_sv39_canonical(va: u64) -> bool {
    let top = va >> 39;
    if (va >> 38) & 1 == 1 {
        top == (1 << 25) - 1
    } else {
        top == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn test_stack_region() -> PlacedRegion {
        let mut registry = VirtualLayoutRegistry::<2>::new();
        registry
            .place(
                RegionKind::Stack,
                4 * PAGE_SIZE,
                PAGE_SIZE,
                PAGE_SIZE,
                0x0000_5000_0000,
                0x0000_5001_0000,
                &mut LayoutGenerator::deterministic(0x51ac).rng(),
            )
            .unwrap()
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

    #[test]
    fn regions_are_4kib_aligned_mutually_exclusive_and_guard_protected() {
        let mut registry = VirtualLayoutRegistry::<8>::new();
        let mut rng = LayoutGenerator::deterministic(0xC0FFEE).rng();
        let window_start = 0x0000_4000_0000;
        let window_end = 0x0000_8000_0000;
        let code = registry
            .place(
                RegionKind::Code,
                0x2000,
                0,
                0,
                window_start,
                window_end,
                &mut rng,
            )
            .unwrap();
        assert_eq!(code.start() & 0xFFF, 0);
        let stack = registry
            .place(
                RegionKind::Stack,
                0x4000,
                0x1000,
                0x1000,
                window_start,
                window_end,
                &mut rng,
            )
            .unwrap();
        let heap = registry
            .place(
                RegionKind::Heap,
                0x8000,
                0,
                0,
                window_start,
                window_end,
                &mut rng,
            )
            .unwrap();
        let regions: [PlacedRegion; 3] = [code, stack, heap];
        assert_eq!(registry.regions().count(), 3);
        for (i, a) in regions.iter().enumerate() {
            for b in regions.iter().skip(i + 1) {
                assert!(!a.overlaps_with(b), "{a:?} overlaps {b:?}");
            }
        }
        // guard 之下不可被任何区域覆盖：stack 的 guard 区间内不允许放置。
        assert!(stack.guard_start() >= window_start);
        assert!(stack.guard_end() <= window_end);
        let _ = (code, heap);
        // 尝试把区域放进 stack 的 guard 区间：放置器必须绕开（或失败，但
        // 不得产生重叠）。
        let mut tight = VirtualLayoutRegistry::<2>::new();
        let mut rng2 = LayoutGenerator::deterministic(7).rng();
        let s = tight
            .place(
                RegionKind::Stack,
                0x1000,
                0x2000,
                0x2000,
                window_start,
                window_start + 0x8000,
                &mut rng2,
            )
            .unwrap();
        let placed = tight
            .place(
                RegionKind::PrivateData,
                0x1000,
                0,
                0,
                window_start,
                window_start + 0x8000,
                &mut rng2,
            )
            .unwrap();
        assert!(!placed.overlaps_with(&s));
    }

    #[test]
    fn same_seed_is_deterministic_and_distinct_registries_may_collide() {
        // 同一 seed、同一窗口与序列 = 逐字节相同布局（确定性）。
        let gen = LayoutGenerator::deterministic(42);
        let layout_a = generate_all(&gen);
        let layout_b = generate_all(&gen);
        assert_eq!(layout_a, layout_b);
        // 不同 seed = 布局不同（概率性但 256 次尝试的窗口足够大）。
        let other = LayoutGenerator::deterministic(43);
        assert_ne!(layout_a, generate_all(&other));
        // 跨地址空间不要求 GVA 唯一：两个 registry 可以产出相同区间。
        let gen2 = LayoutGenerator::deterministic(42);
        let mut r1 = VirtualLayoutRegistry::<4>::new();
        let mut r2 = VirtualLayoutRegistry::<4>::new();
        let a = r1
            .place(
                RegionKind::Code,
                0x1000,
                0,
                0,
                0x0000_4000_0000,
                0x0000_4001_0000,
                &mut gen2.rng(),
            )
            .unwrap();
        let b = r2
            .place(
                RegionKind::Code,
                0x1000,
                0,
                0,
                0x0000_4000_0000,
                0x0000_4001_0000,
                &mut gen2.rng(),
            )
            .unwrap();
        assert_eq!(a.start, b.start);
    }

    fn generate_all(gen: &LayoutGenerator) -> [PlacedRegion; 3] {
        let mut registry = VirtualLayoutRegistry::<8>::new();
        let mut rng = gen.rng();
        let window_start = 0x0000_4000_0000;
        let window_end = 0x0000_8000_0000;
        let code = registry
            .place(
                RegionKind::Code,
                0x2000,
                0,
                0,
                window_start,
                window_end,
                &mut rng,
            )
            .unwrap();
        let stack = registry
            .place(
                RegionKind::Stack,
                0x4000,
                0x1000,
                0x1000,
                window_start,
                window_end,
                &mut rng,
            )
            .unwrap();
        let heap = registry
            .place(
                RegionKind::Heap,
                0x8000,
                0,
                0,
                window_start,
                window_end,
                &mut rng,
            )
            .unwrap();
        [code, stack, heap]
    }

    #[test]
    fn entropy_quality_is_recorded_explicitly() {
        let deterministic = LayoutGenerator::deterministic(1);
        assert_eq!(deterministic.entropy_quality(), 0);
        let seeded = LayoutGenerator::from_entropy([1; 32], 7, 10, 1).unwrap();
        assert_eq!(seeded.entropy_quality(), 7);
        assert!(LayoutGenerator::from_entropy([0; 32], 7, 10, 1).is_none());
        assert!(LayoutGenerator::from_entropy([1; 32], 0, 10, 1).is_none());
        assert!(LayoutGenerator::from_entropy([1; 32], 7, 0, 1).is_none());
        assert!(LayoutGenerator::from_entropy([1; 32], 7, 10, 0).is_none());

        let mut first = seeded.rng();
        let mut other_space = LayoutGenerator::from_entropy([1; 32], 7, 11, 1)
            .unwrap()
            .rng();
        let mut next_layout = LayoutGenerator::from_entropy([1; 32], 7, 10, 2)
            .unwrap()
            .rng();
        assert_ne!(first.next_u64(), other_space.next_u64());
        assert_ne!(seeded.rng().next_u64(), next_layout.next_u64());
    }

    #[test]
    fn guard_overflowing_the_window_is_rejected_not_wrapped() {
        // guard_low_size > window_start：place 必须结构化失败，不得让减法回绕。
        let mut registry = VirtualLayoutRegistry::<2>::new();
        let mut rng = LayoutGenerator::deterministic(3).rng();
        assert!(registry
            .place(
                RegionKind::Stack,
                0x1000,
                0x0000_8000_0000,
                0x1000,
                0x0000_4000_0000,
                0x0000_8000_0000,
                &mut rng,
            )
            .is_err());
        assert!(registry
            .place(
                RegionKind::Stack,
                0x1000,
                0x1000,
                0x0000_8000_0000,
                0x0000_4000_0000,
                0x0000_8000_0000,
                &mut rng,
            )
            .is_err());
    }

    #[test]
    fn layout_rejects_misaligned_noncanonical_and_overflowing_windows() {
        let mut registry = VirtualLayoutRegistry::<2>::new();
        let mut rng = LayoutGenerator::deterministic(9).rng();
        assert_eq!(
            registry.place(
                RegionKind::Stack,
                0x1000,
                1,
                0,
                0x4000_0000,
                0x4001_0000,
                &mut rng,
            ),
            Err(LayoutError::MalformedRange)
        );
        assert_eq!(
            registry.place(
                RegionKind::Code,
                0x1000,
                0,
                0,
                0x0000_0040_0000_0000,
                0x0000_0040_0001_0000,
                &mut rng,
            ),
            Err(LayoutError::MalformedRange)
        );
        assert_eq!(registry.regions().count(), 0);
    }

    #[test]
    fn layout_accepts_exact_fit_but_rejects_a_window_crossing_the_sv39_hole() {
        let mut registry = VirtualLayoutRegistry::<1>::new();
        let mut rng = LayoutGenerator::deterministic(11).rng();
        let exact = registry
            .place(
                RegionKind::Code,
                0x1000,
                0,
                0,
                0x0000_2000_0000,
                0x0000_2000_1000,
                &mut rng,
            )
            .unwrap();
        assert_eq!(exact.start(), 0x0000_2000_0000);

        let mut crossing = VirtualLayoutRegistry::<1>::new();
        assert_eq!(
            crossing.place(
                RegionKind::Code,
                0x1000,
                0,
                0,
                0x0000_003f_ffff_f000,
                0xffff_ffc0_0000_1000,
                &mut LayoutGenerator::deterministic(12).rng(),
            ),
            Err(LayoutError::MalformedRange)
        );
    }

    #[test]
    fn region_spanning_the_guard_is_caught_by_range_overlap() {
        // other 完全横跨 guard 与 range（start < guard_start < region.start
        // < region.end < other.end）必须判为重叠。
        let guarded = PlacedRegion {
            kind: RegionKind::Stack,
            start: 0x5000,
            size: 0x1000,
            guard_low_size: 0x1000,
            guard_high_size: 0x1000,
        };
        let spanning = PlacedRegion {
            kind: RegionKind::Heap,
            start: 0x3000,
            size: 0x4000,
            guard_low_size: 0,
            guard_high_size: 0,
        };
        assert!(guarded.overlaps_with(&spanning));
        assert!(spanning.overlaps_with(&guarded));
        // 只落在 guard 区间、不碰 range 的也判为重叠。
        let inside_guard = PlacedRegion {
            kind: RegionKind::PrivateData,
            start: 0x4800,
            size: 0x1000,
            guard_low_size: 0,
            guard_high_size: 0,
        };
        assert!(guarded.overlaps_with(&inside_guard));
        let inside_high_guard = PlacedRegion {
            kind: RegionKind::PrivateData,
            start: 0x6000,
            size: 0x1000,
            guard_low_size: 0,
            guard_high_size: 0,
        };
        assert!(guarded.overlaps_with(&inside_high_guard));
    }
}
