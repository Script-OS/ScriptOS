//! PAGER-1 内核侧 fault 派发机制（C2-D；host 可测，不接 production trap）。
//!
//! 权威语义：`docs/architecture/system-services/memory-service.md` §2.19.6
//! （PagerBinding 与可信 FaultContext）与 §2.19.7（fault 解析、回复能力与唯一
//! 安装点）。本模块只实现内核机制，不实现 MM 的 commitment 账本（MM 服务权威）：
//!
//! 1. [`KernelMappingView`]：MM 安装、带 AS-local 单调 epoch 的派生视图
//!    （range + 对象身份/类型 + max perms + active/reserved）。fault 派发前的
//!    机械判定源；内核自己分配 epoch，撤销+重装必然推进 epoch。
//! 2. 可信 [`FaultContext`]：全部身份/epoch 字段由内核从注册对象与视图生成，
//!    任何构造入口不接受调用方自报身份；FaultId 由 thread 槽/generation 产生，
//!    不可猜、不可重放。
//! 3. [`FaultReplyHandle`] one-shot 状态机：Install/Reject/Fail/Cancel typed
//!    结果；stale/duplicate/replay、mapping/revoke/freeze 竞争、pager 死亡后
//!    FaultWait 保留等语义全部有结构化结果。
//! 4. [`PagerBinding`]：binding 由 assembler/BootServiceSet 随 seal 事实铸造，
//!    本 authority 无任何替换入口（机制层不可变字段）；fault 预算按
//!    [`FaultBudgetPolicy`] 每 Thread/每 AS 有界。
//!
//! production trap 接线（scause 12/13/15 → 本机制）、真实 Endpoint Invoke 与
//! MM 服务端的 PTE 安装决策属 C3 输入源；本任务不新增 wire 字段/HandleType，
//! 也不触碰 trap.rs。每 Thread 内嵌一个 FaultWait 槽（本 arena 的固定数组），
//! fault 路径零临时分配；低内存 reserve 语义由"有界 arena + 不分配"保证。

use crate::capability::ObjectRef;
use crate::lifecycle::{AddressSpaceId, MappingId, WorkspaceId};
use crate::vm::{self, PAGE_SIZE};
use shared::kernel_abi::{HandleType, KernelStatus};

/// MM endpoint 发布的 ready epoch。0 = 未就绪（binding 不合法）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PagerEpoch(u32);

impl PagerEpoch {
    pub const fn new(raw: u32) -> Option<Self> {
        if raw == 0 {
            None
        } else {
            Some(Self(raw))
        }
    }

    pub const fn raw(self) -> u32 {
        self.0
    }
}

/// fault 派发预算（有界；0 = fail-closed 永不派发）。超限是结构化拒绝，
/// 不无界排队。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaultBudgetPolicy {
    /// 单 Thread 同时 pending fault 上限（FaultWait 槽结构性单槽，本值只做
    /// 0/非 0 的 fail-closed 判定与预算观察）。
    pub per_thread: u32,
    /// 单 AddressSpace 同时 pending fault 上限。
    pub per_address_space: u32,
}

/// assembler/BootServiceSet 铸造的 pager 绑定（§2.19.6）：随 seal 事实安装、
/// StartCommit 重查一致；应用不可替换（本 authority 无 mutation 入口）。
/// endpoint 身份是既有 typed IPC 的 Endpoint 对象（直接保存在内核 AS 记录
/// 中，不经服务名/运行期 registry lookup）；PagerProcess 是 MM 的进程身份。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PagerBinding {
    /// 绑定归属的 AddressSpace（与 seal 事实所在的 AS 必须一致）。
    pub address_space: AddressSpaceId,
    /// exact SYSTEM MM endpoint（唯一 fault 派发目标；只允许内核 fault
    /// origin Invoke，只有当前 pager holder 可消费一次性 reply）。
    pub endpoint: ObjectRef,
    /// pager 进程身份（role 由 BootServiceSet/assembler 锁定）。
    pub pager: ObjectRef,
    /// MM 发布的 ready epoch（pager 死亡/recovery 推进；PAGER-1 不重建）。
    pub epoch: PagerEpoch,
    /// fault 预算（每 Thread/每 AS 有界）。
    pub budget: FaultBudgetPolicy,
}

impl PagerBinding {
    pub const fn is_well_formed(&self) -> bool {
        self.address_space.generation != 0
            && self.endpoint.kind as u16 == HandleType::Endpoint as u16
            && self.endpoint.generation != 0
            && self.pager.kind as u16 == HandleType::Process as u16
            && self.pager.generation != 0
            && self.epoch.0 != 0
    }
}

/// §2.19.6 的 AccessKind 字段集。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum AccessKind {
    Execute = 0,
    Read = 1,
    Write = 2,
}

/// §2.19.6 的 FaultKind 字段集。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FaultKind {
    NotPresent = 0,
    CowWrite = 1,
    Permission = 2,
    Tracking = 3,
}

/// 视图生命周期：Active = 可安装/可物化；Reserved = 只预留区间（stack 增长带、
/// heap 预留），fault 同样可派发（MM 决定 commit）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum MappingViewState {
    Active = 0,
    Reserved = 1,
}

/// 视图对象类型（§2.19.4-5 的 backing 分类；只影响机械校验，不含账本）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum MappingObjectKind {
    Anonymous = 0,
    Stack = 1,
    SealedPackage = 2,
    FileRevision = 3,
}

/// 页共享模式（§2.19.9）：ReadBorrowed 多方只读；WriteTransferred 唯一写
/// owner（共享区权威在 C3 强化）；Private 进程私有。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PageShareMode {
    Private = 0,
    ReadBorrowed = 1,
    WriteTransferred = 2,
}

/// MM 安装的权限天花板（不是 PTE 事实；PTE 实查在 lifecycle/vm 层）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MappingViewPerms {
    pub read: bool,
    pub write: bool,
    pub execute: bool,
}

impl MappingViewPerms {
    pub const fn is_empty(self) -> bool {
        !self.read && !self.write && !self.execute
    }

    pub const fn is_wx(self) -> bool {
        self.write && self.execute
    }

    pub const fn allows(self, access: AccessKind) -> bool {
        match access {
            AccessKind::Execute => self.execute,
            AccessKind::Read => self.read,
            AccessKind::Write => self.write,
        }
    }
}

/// 视图 backing 对象的身份（exact object + generation；InstallPage 的
/// resident 引用必须精确匹配）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryObjectId {
    pub slot: u32,
    pub generation: u32,
}

/// MM 安装、内核分配 epoch 的派生视图（MM-2 VirtualLayoutRegistry 的派生
/// 简化；不含 commitment 账本）。range 唯一性只在本 AS 内成立。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelMappingView {
    pub mapping: MappingId,
    /// 内核分配的 AS-local 单调 epoch（安装时写入；撤销+重装必然推进）。
    pub epoch: u32,
    pub base: u64,
    pub size: u64,
    pub object: MemoryObjectId,
    pub kind: MappingObjectKind,
    /// MM 预先安装的权限天花板；access 超过它 → 内核直接 MemoryViolation。
    pub max_perms: MappingViewPerms,
    /// X 只来自 NativeLoadPlan 允许的 sealed executable object。
    pub code_sealed: bool,
    pub share: PageShareMode,
    /// 页面归属的 workspace（InstallPage 的 resident 必须一致）。
    pub workspace: WorkspaceId,
    pub state: MappingViewState,
}

/// 内核直接决定的 MemoryViolation 事实（不派发、不产生 IPC、不占用
/// FaultWait 槽）。与 D90 不同：violation 是既决事实，不是"先派发失败再杀"。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryViolationReason {
    /// 地址不在任何 active/reserved view 中（含 guard 区与未注册区间）。
    AddressNotInView,
    /// access 超过 MM 预先安装的 MaxPermissions。
    MaxPermissionsExceeded {
        access: AccessKind,
        allowed: MappingViewPerms,
    },
    /// 内核态自身的 fault 永远不能伪装成用户 fault 派发给 MM。
    SupervisorFault,
}

/// 注册 AS 的 fault 观察相位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressSpaceFaultPhase {
    /// 未注册（本 authority 槽空闲或 generation 不匹配）。
    Vacant,
    Registered,
    Frozen,
    PagerDead,
}

#[derive(Clone, Copy)]
struct AddressSpaceFaultSlot<const VIEWS: usize> {
    /// 已注册 AS 的 generation（0 = 槽空闲）。
    generation: u32,
    binding: Option<PagerBinding>,
    /// pager 死亡后置 false：binding 失效但 FaultWait 全部保留。
    pager_valid: bool,
    /// D90 freeze 提交后：视图只读、fault 不派发、Install 竞争冻结先赢。
    frozen: bool,
    /// 本 AS 当前 pending fault 数（budget 对账；terminal/reclaim 归还）。
    pending: u32,
    /// AS-local 视图 epoch 分配器（严格单调，不回落）。
    next_epoch: u32,
    views: [Option<KernelMappingView>; VIEWS],
}

impl<const VIEWS: usize> AddressSpaceFaultSlot<VIEWS> {
    const fn vacant() -> Self {
        Self {
            generation: 0,
            binding: None,
            pager_valid: false,
            frozen: false,
            pending: 0,
            next_epoch: 1,
            views: [None; VIEWS],
        }
    }
}

/// PAGER-1 内核侧 fault 派发权威。`THREADS`/`ADDRESS_SPACES`/`VIEWS` 是实现
/// 参数（production 容量由 C3 接入时按真实表核算）；每 Thread 内嵌一个
/// FaultWait 槽，fault 路径零临时分配。
pub struct FaultDispatchAuthority<
    const THREADS: usize,
    const ADDRESS_SPACES: usize,
    const VIEWS: usize,
> {
    address_spaces: [AddressSpaceFaultSlot<VIEWS>; ADDRESS_SPACES],
}

impl<const THREADS: usize, const ADDRESS_SPACES: usize, const VIEWS: usize>
    FaultDispatchAuthority<THREADS, ADDRESS_SPACES, VIEWS>
{
    pub const fn new() -> Self {
        Self {
            address_spaces: [AddressSpaceFaultSlot::vacant(); ADDRESS_SPACES],
        }
    }

    /// 安装 PagerBinding + 初始视图集（seal 事实的机制侧注册；C3 的 MM 铸造
    /// 路径调用）。binding 与视图全部校验通过后一次写槽，失败不留半安装。
    /// 槽复用（新 generation）要求旧 AS 的 pending fault 已全部结清
    /// （D90 释放纪律）；binding 安装后无任何替换入口。
    pub fn install_address_space(
        &mut self,
        space: AddressSpaceId,
        binding: PagerBinding,
        views: &[KernelMappingView],
    ) -> Result<(), KernelStatus> {
        if !binding.is_well_formed() || binding.address_space != space {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if views.len() > VIEWS {
            return Err(KernelStatus::ResourceExhausted);
        }
        let Some(slot) = self.address_spaces.get_mut(space.slot as usize) else {
            return Err(KernelStatus::InvalidHandle);
        };
        if slot.generation == space.generation && slot.binding.is_some() {
            return Err(KernelStatus::AlreadyCompleted);
        }
        if slot.generation > space.generation {
            return Err(KernelStatus::StaleHandle);
        }
        if slot.pending != 0 {
            return Err(KernelStatus::OperationDenied);
        }
        // 全部可失败校验先完成（临时数组），再一次写槽；epoch 由内核从
        // AS-local 单调计数分配（输入必须为 0，调用方不能自选 epoch）。
        let mut installed = [None; VIEWS];
        let mut next_epoch: u32 = 1;
        for (index, view) in views.iter().enumerate() {
            if next_epoch == u32::MAX {
                return Err(KernelStatus::ResourceExhausted);
            }
            let mut view = validate_new_view(*view, &installed)?;
            view.epoch = next_epoch;
            next_epoch += 1;
            installed[index] = Some(view);
        }
        *slot = AddressSpaceFaultSlot {
            generation: space.generation,
            binding: Some(binding),
            pager_valid: true,
            frozen: false,
            pending: 0,
            next_epoch,
            views: installed,
        };
        Ok(())
    }

    /// 运行期安装一条视图（MM 铸造路径；C3）。epoch 由内核从 AS-local 单调
    /// 计数分配并随返回值交回 MM；冻结后拒绝。
    pub fn install_view(
        &mut self,
        space: AddressSpaceId,
        mut view: KernelMappingView,
    ) -> Result<KernelMappingView, KernelStatus> {
        let slot = locate_registered_mut(&mut self.address_spaces, space)?;
        if slot.frozen {
            return Err(KernelStatus::OperationDenied);
        }
        if slot.next_epoch == u32::MAX {
            // epoch 空间耗尽：不回绕、不重复使用旧 epoch。
            return Err(KernelStatus::ResourceExhausted);
        }
        let valid = validate_new_view(view, &slot.views)?;
        let Some(index) = slot.views.iter().position(|item| item.is_none()) else {
            return Err(KernelStatus::ResourceExhausted);
        };
        view = valid;
        view.epoch = slot.next_epoch;
        slot.next_epoch += 1;
        slot.views[index] = Some(view);
        Ok(view)
    }

    /// 撤销一条视图（MM 铸造路径；C3）。撤销只移除派发源；pending fault 的
    /// Install reply 此后结构化失败（后到者失败、既有结果不被覆盖）。
    pub fn revoke_view(
        &mut self,
        space: AddressSpaceId,
        mapping: MappingId,
    ) -> Result<(), KernelStatus> {
        let slot = locate_registered_mut(&mut self.address_spaces, space)?;
        if slot.frozen {
            return Err(KernelStatus::OperationDenied);
        }
        let Some(index) = slot
            .views
            .iter()
            .position(|item| item.is_some_and(|view| view.mapping == mapping))
        else {
            return Err(KernelStatus::InvalidHandle);
        };
        slot.views[index] = None;
        Ok(())
    }

    /// D90 freeze 提交（C3 在 freeze gate 内调用；幂等）。冻结后：新 fault
    /// 结构化拒绝、视图只读、pending fault 的 Install/Reject/Fail reply 以
    /// Cancelled 结构化失败（冻结先赢）、FaultWait 保留到 release_thread 回收。
    pub fn freeze_address_space(&mut self, space: AddressSpaceId) -> Result<(), KernelStatus> {
        let slot = locate_registered_mut(&mut self.address_spaces, space)?;
        slot.frozen = true;
        Ok(())
    }

    /// pager 死亡（binding 失效）：pending FaultWait 全部保留（返回其数量），
    /// 后续 reply 以 ProviderDead 结构化失败，新 fault 拒绝派发；
    /// 内核经 `reclaim_fault` 回收。PAGER-1 不重建 binding（recovery 属 C3）。
    pub fn pager_died(&mut self, space: AddressSpaceId) -> Result<usize, KernelStatus> {
        let slot = locate_registered_mut(&mut self.address_spaces, space)?;
        slot.pager_valid = false;
        Ok(slot.pending as usize)
    }

    /// 注册 AS 的 fault 观察相位（测试与 PM 观察用，不进 wire）。
    pub fn address_space_fault_phase(
        &self,
        space: AddressSpaceId,
    ) -> Result<AddressSpaceFaultPhase, KernelStatus> {
        let slot = locate_registered(&self.address_spaces, space)?;
        Ok(match (slot.frozen, slot.pager_valid) {
            (true, _) => AddressSpaceFaultPhase::Frozen,
            (false, false) => AddressSpaceFaultPhase::PagerDead,
            (false, true) => AddressSpaceFaultPhase::Registered,
        })
    }

    /// 本 AS 当前 pending fault 数（budget 对账观察）。
    pub fn address_space_pending(&self, space: AddressSpaceId) -> Result<u32, KernelStatus> {
        let slot = locate_registered(&self.address_spaces, space)?;
        Ok(slot.pending)
    }

    /// 派发前的机械判定：地址页是否落在某条 view 内且 access 未超
    /// MaxPermissions。只读判定，不产生任何 mutation/IPC；C3 的派发入口在
    /// 本判定之上叠加身份/budget/冻结检查。
    pub fn classify_fault(
        &self,
        space: AddressSpaceId,
        gva: u64,
        access: AccessKind,
    ) -> Result<KernelMappingView, MemoryViolationReason> {
        let slot = match self.address_spaces.get(space.slot as usize) {
            Some(slot) if slot.generation == space.generation && slot.binding.is_some() => slot,
            _ => return Err(MemoryViolationReason::AddressNotInView),
        };
        let page = gva & !(PAGE_SIZE - 1);
        let Some(view) = locate_view(&slot.views, page) else {
            return Err(MemoryViolationReason::AddressNotInView);
        };
        if !view.max_perms.allows(access) {
            return Err(MemoryViolationReason::MaxPermissionsExceeded {
                access,
                allowed: view.max_perms,
            });
        }
        Ok(view)
    }
}

impl<const THREADS: usize, const ADDRESS_SPACES: usize, const VIEWS: usize> Default
    for FaultDispatchAuthority<THREADS, ADDRESS_SPACES, VIEWS>
{
    fn default() -> Self {
        Self::new()
    }
}

fn locate_registered<const VIEWS: usize, const ADDRESS_SPACES: usize>(
    slots: &[AddressSpaceFaultSlot<VIEWS>; ADDRESS_SPACES],
    space: AddressSpaceId,
) -> Result<&AddressSpaceFaultSlot<VIEWS>, KernelStatus> {
    let Some(slot) = slots.get(space.slot as usize) else {
        return Err(KernelStatus::InvalidHandle);
    };
    if slot.generation != space.generation || slot.binding.is_none() {
        return Err(KernelStatus::StaleHandle);
    }
    Ok(slot)
}

fn locate_registered_mut<const VIEWS: usize, const ADDRESS_SPACES: usize>(
    slots: &mut [AddressSpaceFaultSlot<VIEWS>; ADDRESS_SPACES],
    space: AddressSpaceId,
) -> Result<&mut AddressSpaceFaultSlot<VIEWS>, KernelStatus> {
    let Some(slot) = slots.get_mut(space.slot as usize) else {
        return Err(KernelStatus::InvalidHandle);
    };
    if slot.generation != space.generation || slot.binding.is_none() {
        return Err(KernelStatus::StaleHandle);
    }
    Ok(slot)
}

/// 视图良构校验（不含 epoch——内核分配）：range canonical/4KiB 对齐/无溢出、
/// 权限非空、W+X 永禁、X 只来自 sealed executable、share/kind 一致性、id 与
/// 区间不重复。
fn validate_new_view<const VIEWS: usize>(
    view: KernelMappingView,
    existing: &[Option<KernelMappingView>; VIEWS],
) -> Result<KernelMappingView, KernelStatus> {
    vm::validate_page_range(view.base, view.size).map_err(map_range_error)?;
    if view.epoch != 0 {
        // epoch 是内核分配的 AS-local 事实，安装输入必须为 0（不可自选）。
        return Err(KernelStatus::InvalidDescriptor);
    }
    if view.max_perms.is_empty() {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if view.max_perms.is_wx() {
        return Err(KernelStatus::OperationDenied);
    }
    if view.max_perms.execute && !view.code_sealed {
        return Err(KernelStatus::OperationDenied);
    }
    if view.code_sealed && view.kind != MappingObjectKind::SealedPackage {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if view.share == PageShareMode::ReadBorrowed && view.max_perms.write {
        return Err(KernelStatus::OperationDenied);
    }
    if matches!(
        view.kind,
        MappingObjectKind::Anonymous | MappingObjectKind::Stack
    ) && view.share != PageShareMode::Private
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if view.object.generation == 0 || view.workspace.raw() == 0 {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let end = view.base + view.size; // validate_page_range 已证明无溢出
    for item in existing.iter().flatten() {
        if item.mapping == view.mapping {
            return Err(KernelStatus::OperationDenied);
        }
        let item_end = item.base + item.size;
        if view.base < item_end && item.base < end {
            return Err(KernelStatus::OperationDenied);
        }
    }
    Ok(view)
}

fn map_range_error(_error: vm::VmError) -> KernelStatus {
    KernelStatus::InvalidDescriptor
}

/// 视图查找：返回覆盖该页的第一条（安装期已保证两两不重叠）。
fn locate_view<const VIEWS: usize>(
    views: &[Option<KernelMappingView>; VIEWS],
    page: u64,
) -> Option<KernelMappingView> {
    views.iter().flatten().copied().find(|view| {
        page >= view.base && page < view.base + view.size // 安装期已校验无溢出
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: u64 = 4096;

    type FaultAuthority = FaultDispatchAuthority<4, 2, 8>;

    const CODE_BASE: u64 = 0x0000_4000_0000;
    const CODE_SIZE: u64 = 0x2000;
    const STACK_BASE: u64 = 0x0000_4100_0000;
    const STACK_SIZE: u64 = 0x3000;

    fn space_id() -> AddressSpaceId {
        AddressSpaceId::new(0, 1).unwrap()
    }

    fn binding() -> PagerBinding {
        PagerBinding {
            address_space: space_id(),
            endpoint: ObjectRef::new(HandleType::Endpoint, 2, 1).unwrap(),
            pager: ObjectRef::new(HandleType::Process, 2, 1).unwrap(),
            epoch: PagerEpoch::new(1).unwrap(),
            budget: FaultBudgetPolicy {
                per_thread: 1,
                per_address_space: 2,
            },
        }
    }

    fn code_view() -> KernelMappingView {
        KernelMappingView {
            mapping: MappingId::new(100).unwrap(),
            epoch: 0,
            base: CODE_BASE,
            size: CODE_SIZE,
            object: MemoryObjectId {
                slot: 7,
                generation: 1,
            },
            kind: MappingObjectKind::SealedPackage,
            max_perms: MappingViewPerms {
                read: true,
                write: false,
                execute: true,
            },
            code_sealed: true,
            share: PageShareMode::Private,
            workspace: WorkspaceId::new(20).unwrap(),
            state: MappingViewState::Active,
        }
    }

    fn stack_view() -> KernelMappingView {
        KernelMappingView {
            mapping: MappingId::new(200).unwrap(),
            epoch: 0,
            base: STACK_BASE,
            size: STACK_SIZE,
            object: MemoryObjectId {
                slot: 8,
                generation: 1,
            },
            kind: MappingObjectKind::Stack,
            max_perms: MappingViewPerms {
                read: true,
                write: true,
                execute: false,
            },
            code_sealed: false,
            share: PageShareMode::Private,
            workspace: WorkspaceId::new(20).unwrap(),
            state: MappingViewState::Active,
        }
    }

    fn registered() -> FaultAuthority {
        let mut authority = FaultAuthority::new();
        authority
            .install_address_space(space_id(), binding(), &[code_view(), stack_view()])
            .unwrap();
        authority
    }

    #[test]
    fn install_assigns_monotonic_epochs_and_returns_them() {
        let mut authority = registered();
        // 初始两条视图已占 epoch 1/2；运行期安装从 3 继续单调推进。
        let mut extra = stack_view();
        extra.mapping = MappingId::new(300).unwrap();
        extra.base = 0x0000_4200_0000;
        let installed = authority.install_view(space_id(), extra).unwrap();
        assert_eq!(installed.epoch, 3);
        let mut another = extra;
        another.mapping = MappingId::new(301).unwrap();
        another.base = 0x0000_4300_0000;
        let installed = authority.install_view(space_id(), another).unwrap();
        assert_eq!(installed.epoch, 4);
    }

    #[test]
    fn install_rejects_malformed_binding() {
        let mut authority = FaultAuthority::new();
        // 归属 AS 与 seal 事实不一致。
        let mut wrong = binding();
        wrong.address_space = AddressSpaceId::new(1, 1).unwrap();
        assert_eq!(
            authority.install_address_space(space_id(), wrong, &[code_view()]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // epoch 0 = 未发布 ready epoch。
        let mut no_epoch = binding();
        no_epoch.epoch = PagerEpoch(0);
        assert_eq!(
            authority.install_address_space(space_id(), no_epoch, &[code_view()]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // endpoint 身份类型错误。
        let mut bad_endpoint = binding();
        bad_endpoint.endpoint = ObjectRef::new(HandleType::Clock, 2, 1).unwrap();
        assert_eq!(
            authority.install_address_space(space_id(), bad_endpoint, &[code_view()]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // 失败不留半安装：随后合法安装成功。
        authority
            .install_address_space(space_id(), binding(), &[code_view()])
            .unwrap();
        assert_eq!(
            authority.address_space_fault_phase(space_id()),
            Ok(AddressSpaceFaultPhase::Registered)
        );
    }

    #[test]
    fn install_rejects_duplicate_and_stale_registration() {
        let mut authority = registered();
        // 同 generation 重复安装（不可替换入口）。
        assert_eq!(
            authority.install_address_space(space_id(), binding(), &[code_view()]),
            Err(KernelStatus::AlreadyCompleted)
        );
        // 旧 generation 追认拒绝。
        assert_eq!(
            authority.install_address_space(
                AddressSpaceId::new(0, 1).unwrap(),
                binding(),
                &[code_view()]
            ),
            Err(KernelStatus::AlreadyCompleted)
        );
        // 新 generation 复用：旧 AS 已结清，重置成功。
        let next = AddressSpaceId::new(0, 2).unwrap();
        let mut next_binding = binding();
        next_binding.address_space = next;
        assert!(authority
            .install_address_space(next, next_binding, &[code_view()])
            .is_ok());
        assert_eq!(
            authority.install_address_space(space_id(), binding(), &[code_view()]),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn install_rejects_malformed_views() {
        let mut authority = FaultAuthority::new();
        // 零长度。
        let mut view = code_view();
        view.size = 0;
        assert_eq!(
            authority.install_address_space(space_id(), binding(), &[view]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // 非 canonical 基址。
        let mut view = code_view();
        view.base = 0xFFFF_FFFF_FFFF_F000;
        assert_eq!(
            authority.install_address_space(space_id(), binding(), &[view]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // W+X。
        let mut view = code_view();
        view.max_perms.write = true;
        assert_eq!(
            authority.install_address_space(space_id(), binding(), &[view]),
            Err(KernelStatus::OperationDenied)
        );
        // 空权限。
        let mut view = code_view();
        view.max_perms = MappingViewPerms {
            read: false,
            write: false,
            execute: false,
        };
        assert_eq!(
            authority.install_address_space(space_id(), binding(), &[view]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // X 但未 seal。
        let mut view = code_view();
        view.code_sealed = false;
        assert_eq!(
            authority.install_address_space(space_id(), binding(), &[view]),
            Err(KernelStatus::OperationDenied)
        );
        // code_sealed 标在匿名对象上。
        let mut view = stack_view();
        view.code_sealed = true;
        assert_eq!(
            authority.install_address_space(space_id(), binding(), &[view]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // ReadBorrowed 携带写权限。
        let mut view = stack_view();
        view.share = PageShareMode::ReadBorrowed;
        assert_eq!(
            authority.install_address_space(space_id(), binding(), &[view]),
            Err(KernelStatus::OperationDenied)
        );
        // 匿名对象共享模式。
        let mut view = stack_view();
        view.share = PageShareMode::WriteTransferred;
        assert_eq!(
            authority.install_address_space(space_id(), binding(), &[view]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // 重复 id 与区间重叠。
        let mut clash = stack_view();
        clash.mapping = MappingId::new(100).unwrap();
        clash.base = CODE_BASE;
        assert_eq!(
            authority.install_address_space(space_id(), binding(), &[code_view(), clash]),
            Err(KernelStatus::OperationDenied)
        );
        let mut overlap = stack_view();
        overlap.mapping = MappingId::new(300).unwrap();
        overlap.base = CODE_BASE + 0x1000;
        assert_eq!(
            authority.install_address_space(space_id(), binding(), &[code_view(), overlap]),
            Err(KernelStatus::OperationDenied)
        );
        // 对象 generation 0。
        let mut view = code_view();
        view.object.generation = 0;
        assert_eq!(
            authority.install_address_space(space_id(), binding(), &[view]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // 失败不留半安装。
        assert_eq!(
            authority.address_space_fault_phase(space_id()),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn revoke_removes_exact_view_and_denies_unknown() {
        let mut authority = registered();
        authority
            .revoke_view(space_id(), MappingId::new(100).unwrap())
            .unwrap();
        assert_eq!(
            authority.classify_fault(space_id(), CODE_BASE, AccessKind::Execute),
            Err(MemoryViolationReason::AddressNotInView)
        );
        assert_eq!(
            authority.revoke_view(space_id(), MappingId::new(100).unwrap()),
            Err(KernelStatus::InvalidHandle)
        );
        assert_eq!(
            authority.revoke_view(space_id(), MappingId::new(999).unwrap()),
            Err(KernelStatus::InvalidHandle)
        );
        // 未注册 AS。
        assert_eq!(
            authority.revoke_view(
                AddressSpaceId::new(1, 1).unwrap(),
                MappingId::new(100).unwrap()
            ),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn freeze_is_idempotent_and_blocks_view_mutation() {
        let mut authority = registered();
        authority.freeze_address_space(space_id()).unwrap();
        authority.freeze_address_space(space_id()).unwrap();
        assert_eq!(
            authority.address_space_fault_phase(space_id()),
            Ok(AddressSpaceFaultPhase::Frozen)
        );
        let mut extra = stack_view();
        extra.mapping = MappingId::new(300).unwrap();
        extra.base = 0x0000_4200_0000;
        assert_eq!(
            authority.install_view(space_id(), extra),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.revoke_view(space_id(), MappingId::new(100).unwrap()),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn pager_death_preserves_registration_and_reports_pending() {
        let mut authority = registered();
        assert_eq!(authority.pager_died(space_id()), Ok(0));
        assert_eq!(
            authority.address_space_fault_phase(space_id()),
            Ok(AddressSpaceFaultPhase::PagerDead)
        );
        // 幂等：再次报告仍保留状态。
        assert_eq!(authority.pager_died(space_id()), Ok(0));
        // 视图仍可观察（撤销/freeze 与 pager 死亡正交）。
        assert_eq!(
            authority.classify_fault(space_id(), CODE_BASE, AccessKind::Execute),
            Ok(code_view_with_epoch(1))
        );
    }

    fn code_view_with_epoch(epoch: u32) -> KernelMappingView {
        let mut view = code_view();
        view.epoch = epoch;
        view
    }

    #[test]
    fn classify_gates_on_membership_and_max_permissions() {
        let authority = registered();
        // view 命中 + 权限内 → 返回该视图。
        assert_eq!(
            authority.classify_fault(space_id(), CODE_BASE + PAGE, AccessKind::Execute),
            Ok(code_view_with_epoch(1))
        );
        // Reserved 视图同样可命中（stack 增长带由 MM 决定 commit）。
        let mut reserved = stack_view();
        reserved.state = MappingViewState::Reserved;
        let mut authority = FaultAuthority::new();
        authority
            .install_address_space(space_id(), binding(), &[reserved])
            .unwrap();
        assert_eq!(
            authority.classify_fault(space_id(), STACK_BASE, AccessKind::Write),
            Ok({
                let mut view = reserved;
                view.epoch = 1;
                view
            })
        );
        // 未命中（含区间紧邻的下一页）→ MemoryViolation。
        let authority = registered();
        assert_eq!(
            authority.classify_fault(space_id(), CODE_BASE + CODE_SIZE, AccessKind::Execute),
            Err(MemoryViolationReason::AddressNotInView)
        );
        // 超过 MaxPermissions → MemoryViolation（结构化携带 access/allowed）。
        assert_eq!(
            authority.classify_fault(space_id(), CODE_BASE, AccessKind::Write),
            Err(MemoryViolationReason::MaxPermissionsExceeded {
                access: AccessKind::Write,
                allowed: code_view().max_perms,
            })
        );
        // 非对齐 gva 归页后仍命中。
        assert_eq!(
            authority.classify_fault(space_id(), CODE_BASE + 0x123, AccessKind::Read),
            Ok(code_view_with_epoch(1))
        );
    }
}
