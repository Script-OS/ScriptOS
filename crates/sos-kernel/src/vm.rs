//! MM-1：4KiB Sv39 VS 页表 primitive 与页表页池（`openspec/changes/poc-to-target-cutover/plan.md` §8）。
//!
//! 本模块只实现 VS 侧机制：Sv39 三级（L2/L1/L0）遍历、逐 4KiB leaf 的
//! map/unmap/protect、canonical/overflow 校验、PTE 编码（V/R/W/X/U/A/D）、
//! 页表页池（Wired+Pinned 语义，M1 表达为静态保留页池）与 ASID 分配。
//! G-stage 2MiB extent 属 HiveBase（memory-service §2.19.3），本模块不涉及。
//!
//! 分层边界（memory-service §2.19.2）：微内核拥有 AddressSpace 与 VS PTE，
//! 但 backing/commitment 决策属 SYSTEM MM；因此
//! - 本 primitive 不提供合并 2MiB huge leaf 的入口（一致性合并属 MM-2），
//!   L1/L2 出现 leaf 一律按结构化错误处理；对 2MiB 对齐区间的映射按逐
//!   4KiB 页处理（见 `map_4k`）。
//! - leaf 只接受内核已经解析并校验过的 [`ResolvedResidentPage`]。VS PTE
//!   编码 workspace `gpa` 的 PPN，同时以内核私有 attachment 保存驻留页代际；
//!   `hpa` 只属于 HiveBase，普通 provider/wire 也看不到 `gpa`。
//!
//! shootdown：AddressSpace 的 ASID authority 同时保存 exact active/resident
//! hart 集。调度切入先登记 resident，切出只清 active；PTE mutation 经标准
//! SBI RFENCE 请求 exact resident 集完成 ASID/range 失效，确认后才把 resident
//! 集收敛为仍 active 的集合并允许页/ASID 复用。可执行页物化/获得 X 权限后，
//! 同一集合还要完成 `fence.i`。底层失败为完整性失效，M1 fail-stop，不在已经
//! 清 PTE 后伪造可重试成功。
//!
//! host 与 RISC-V 同构：页池是静态数组 backing；`sfence.vma`/`fence.i`
//! 以 RISC-V asm 就位（`#[cfg(target_arch)]` 门控），host 路径为无副作用
//! 空实现（测试经 cfg(test) 计数器观察调用发生）。

use crate::formal_bootstrap::BootstrapSupervisorBranchSeal;

/// 4KiB 页大小（VS 标准进程页）。
pub const PAGE_SIZE: u64 = 4096;

/// L0 表覆盖的 VA 跨度（一页）。
pub const L0_SPAN: u64 = PAGE_SIZE;

/// L1 表覆盖的 VA 跨度 = 512 个 L0 span（由 PAGE_SIZE 推导，不写死字面量）。
pub const L1_SPAN: u64 = L0_SPAN * 512;

/// L2（根）表覆盖的 VA 跨度 = 512 个 L1 span。
pub const L2_SPAN: u64 = L1_SPAN * 512;

/// 每级页表的表项数（Sv39 固定）。
const PT_ENTRIES: usize = 512;

// Sv39 PTE 编码位。
const PTE_V: u64 = 1 << 0;
const PTE_R: u64 = 1 << 1;
const PTE_W: u64 = 1 << 2;
const PTE_X: u64 = 1 << 3;
const PTE_U: u64 = 1 << 4;
const PTE_A: u64 = 1 << 6;
const PTE_D: u64 = 1 << 7;
/// R/W/X 位集合：非零即 leaf（L1/L2 出现 leaf = huge leaf，本 primitive 拒绝）。
const PTE_PERM_MASK: u64 = PTE_R | PTE_W | PTE_X;

/// Sv39 PTE PPN 字段宽度（44 位）。
const MAX_PPN: u64 = (1 << 44) - 1;

/// M1 同时 live 的 ASID ledger 上限。ASID 数值仍使用完整 16 位硬件命名空间；
/// 这里只稀疏记录当前 live 集，而不是为 65536 个可能值常驻一张位图。
pub const PRODUCTION_VM_ACTIVE_ASIDS: usize = 256;

/// host 没有可发布给硬件的 `gpa`。测试仍使用对齐且可逆的确定性地址来验证
/// PTE 编码；RISC-V production 初始化时改为页池 backing 的真实恒等映射地址。
#[cfg(not(target_arch = "riscv64"))]
const HOST_TABLE_POOL_GPA_BASE: u64 = 0x0000_0080_0000_0000;

/// production 页表页池容量（`StartCommitAuthority` 的 const 泛型默认值）。
///
/// M1 profile 预算：每个 AddressSpace 预留 1 个 L2 根与 16 个常用中间表页，
/// production 并发 AddressSpace = 14，因此 14 x 17 = 238，取整 240（余 2）。
/// 这不是任意 MappingRecord 尺寸的数学最坏界；跨越更多 2MiB/1GiB 区域会
/// 得到结构化 `PoolExhausted`，C3 必须根据正式 layout ceiling 重新核算容量。
/// 数据页不占本页表池；它们由 page authority 以
/// ResidentPageId + workspace `gpa` 解析后挂接。
#[cfg(not(feature = "c4-memory-import"))]
pub const PRODUCTION_VM_POOL_PAGES: usize = 240;
/// One additional 64MiB anonymous workspace can cross 33 L0 tables and two L1
/// regions at an arbitrary page-aligned placement; its existing AS keeps the same L2 root.
#[cfg(feature = "c4-memory-import")]
pub const PRODUCTION_VM_POOL_PAGES: usize = 240 + 33 + 2;

/// M1 production 同时有效的 4KiB leaf attachment 上限。
///
/// 这是 resident PTE 数量上限，不是页表覆盖范围上限。页表页与 leaf 数量没有
/// `POOL_PAGES * 512` 的对应关系：只有带 R/W/X 的有效 PTE 才需要保存 exact
/// [`ResidentPageId`]，Device MMIO 和 prepare 中的 provider alias 也各占一项。
/// 该索引独立于 HS 物理 arena，临时 import 页也计入峰值。耗尽时在任何
/// leaf/PTE 发布前返回结构化错误。prepare 可以建立可逆的空页表路径，但必须由
/// commit/abort 消耗。BootGeneration 仍须联合核算实际 boot、transport 和运行期
/// alias/resident 峰值，物理 arena 大小本身不授予额外 leaf 或 commitment。
#[cfg(not(feature = "c4-memory-import"))]
pub const PRODUCTION_VM_LEAF_ATTACHMENTS: usize = 1024;
/// Preserve the existing device/alias/import peak and add the full 64MiB anonymous
/// workspace. The physical arena and machine quota remain separate admission gates.
#[cfg(feature = "c4-memory-import")]
pub const PRODUCTION_VM_LEAF_ATTACHMENTS: usize = 4096 + 16384;

/// Sv39 canonical VA 判定：bits 63..39 必须全部等于 bit 38。
pub const fn is_canonical_va(va: u64) -> bool {
    let top = va >> 39;
    if (va >> 38) & 1 == 1 {
        top == (1 << 25) - 1
    } else {
        top == 0
    }
}

/// 两个 canonical VA 是否位于 Sv39 的同一连续半区。只看首尾
/// canonical 不足以证明中间区间可表示：下半区到上半区之间
/// 存在巨大的 non-canonical hole。
pub const fn same_canonical_half(first: u64, last: u64) -> bool {
    is_canonical_va(first) && is_canonical_va(last) && ((first >> 38) & 1) == ((last >> 38) & 1)
}

/// 页区间良构校验：非零、4KiB 对齐、无 u64 溢出、两端 canonical。
/// 非 canonical 与溢出是不同结构化错误（MM-1 gate：canonical/overflow）。
pub fn validate_page_range(base: u64, size: u64) -> Result<(), VmError> {
    if size == 0 || base & (PAGE_SIZE - 1) != 0 || size & (PAGE_SIZE - 1) != 0 {
        return Err(VmError::MalformedRange);
    }
    if !is_canonical_va(base) {
        return Err(VmError::NonCanonical);
    }
    let end = base.checked_add(size).ok_or(VmError::Overflow)?;
    if !same_canonical_half(base, end - PAGE_SIZE) {
        return Err(VmError::NonCanonical);
    }
    Ok(())
}

/// 单页权限位（R/W/X）。U/A/D 由编码统一置位，不进入公开接口。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PagePerms {
    pub read: bool,
    pub write: bool,
    pub execute: bool,
}

impl PagePerms {
    pub const fn is_empty(self) -> bool {
        !self.read && !self.write && !self.execute
    }

    /// PTE 权限位（含 U/A/D：用户页、已访问/已写脏位在安装时置位，
    /// 避免依赖硬件 A/D fault 的策略差异）。
    const fn pte_bits(self) -> u64 {
        let mut bits = PTE_U | PTE_A;
        if self.read {
            bits |= PTE_R;
        }
        if self.write {
            bits |= PTE_W | PTE_D;
        }
        if self.execute {
            bits |= PTE_X;
        }
        bits
    }
}

/// 页表 primitive 的结构化错误。生命周期层负责映射到 `KernelStatus`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VmError {
    /// 空权限（V=1 且无 R/W/X 的 leaf 是 Sv39 保留编码，禁止安装）。
    InvalidPerms,
    /// W+X 一律拒绝（MM-1 gate：W^X）。
    WxForbidden,
    /// VA 非 canonical 或未按 4KiB 对齐。
    NonCanonical,
    /// 零长度/未对齐区间等良构错误。
    MalformedRange,
    /// 区间加法溢出。
    Overflow,
    /// 目标页已映射（不静默覆盖）。
    AlreadyMapped,
    /// 目标页未映射。
    NotMapped,
    /// 页表页池耗尽。
    PoolExhausted,
    /// 有效 leaf 的 resident attachment ledger 耗尽。
    AttachmentExhausted,
    /// 所有非零 ASID 都仍由 live AddressSpace 持有。
    AsidExhausted,
    /// BootGeneration 尚未安装可信 schedulable-hart domain。
    HartDomainUninitialized,
    /// hart 不属于该 BootGeneration 的 schedulable set，或同一 hart 被重复绑定。
    InvalidHart,
    /// AddressSpace 仍在一个或多个 hart 上 active，不能释放 root/ASID。
    AddressSpaceActive,
    /// ResidentPageHandle 解析出的 workspace `gpa`/代际不合法或落入页表页池。
    InvalidResidentPage,
    /// 仍有 leaf attachment；调用方必须先按 owner domain 拆除并归还引用。
    LeafAttached,
    /// 调用路径与 leaf owner domain 不一致（例如 pager 尝试接管 MMIO leaf）。
    LeafOwnerMismatch,
    /// 页表句柄 generation 失效（页池复用防 ABA）。
    StaleTable,
    /// L1/L2 出现 leaf（2MiB/1GiB huge leaf，本 primitive 不创建不解释）。
    HugeLeaf,
    /// kernel-incarnation supervisor branch 所在的 L2 slot 不属于普通 AddressSpace。
    ReservedSupervisorRange,
    /// 页树内部不一致（防御性；正常路径不可达）。
    Corrupt,
}

/// 页池中一个页表页的分配状态。generation 在每次分配/释放时推进，
/// 使旧 [`TableRef`] 在页复用后永不重新匹配（防 ABA）。
#[derive(Clone, Copy)]
struct PoolPageMeta {
    generation: u32,
    allocated: bool,
}

/// 页表页句柄（池内 index + 分配时的 generation）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableRef {
    index: u16,
    generation: u32,
}

impl TableRef {
    /// Kernel-authority identity projection for lifecycle digests. This is the page-table pool
    /// slot, not a guest or host physical address, and is never exposed through the ABI.
    pub(crate) const fn slot_for_authority(self) -> u16 {
        self.index
    }

    pub(crate) const fn generation_for_authority(self) -> u32 {
        self.generation
    }
}

/// ASID 的完整内核私有绑定。`resident_harts` 表示自上一次成功 shootdown 后
/// 可能仍缓存该 ASID 翻译的 hart；切出不能清它。只有 exact target 全部确认后，
/// 才能把它收敛为仍在执行该 AddressSpace 的 `active_harts`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AsidBinding {
    asid: u16,
    root: Option<TableRef>,
    active_harts: u64,
    resident_harts: u64,
}

impl AsidBinding {
    const EMPTY: Self = Self {
        asid: 0,
        root: None,
        active_harts: 0,
        resident_harts: 0,
    };
}

/// guest-physical backing 存在前对 exact page-table path 与 sparse leaf-ledger slot 的线性预留。
/// 它不实现 Copy/Clone、不置 PTE `V`，必须在同一 outer mutation transaction 中绑定
/// exact `ResolvedResidentPage`、abort 或转存原 leaf ledger 的 retained phase。
/// 多个 boot mapping/root 逐页持有这些 token 时，
/// 后续 reservation 会自然看见前序真实 path/slot，不依赖 free-count snapshot。
#[must_use = "a resident leaf reservation must be bound, aborted or retained by its owner"]
pub(crate) struct PreparedLeafReservation {
    root: TableRef,
    va: u64,
    leaf_table: usize,
    leaf_slot: usize,
    resident: ResidentPageId,
    perms: PagePerms,
    attachment_index: usize,
}

/// address-space mutation lock 内的短生命 InstallPrepared plan。它由
/// `PreparedLeafReservation + ResolvedResidentPage` 绑定形成，且不实现 Copy/Clone；
/// commit 或 abort 消耗 plan，不可重放。计划不携带裸露给 wire 的 `gpa`。
#[must_use = "a prepared page mapping must be committed or aborted in the same mutation gate"]
pub(crate) struct PreparedPageMap {
    root: TableRef,
    va: u64,
    leaf_table: usize,
    leaf_slot: usize,
    page: ResolvedResidentPage,
    perms: PagePerms,
    /// prepare 时已转换为 Reserved 的 exact sparse-ledger slot。调用方必须在同一
    /// mutation gate 中二选一调用 commit/abort；plan 不可 Copy/Clone，不能重放。
    attachment_index: usize,
}

/// address-space mutation gate 内对一个已发布 resident leaf 的精确撤销计划。
/// prepare 只把 exact attachment 转为 Retiring，PTE 与 owner 事实仍然可见；
/// commit 才以 PTE 失效为第一个发布动作，并在 shootdown 确认后归还 ledger/页表页。
/// token 不实现 Copy/Clone，必须在同一 mutation gate 内 commit 或 abort。
#[must_use = "a prepared resident unmap must be committed or aborted in the same mutation gate"]
pub(crate) struct PreparedPageUnmap {
    root: TableRef,
    va: u64,
    path: LeafPath,
    resident: ResidentPageId,
    pte: u64,
    attachment_index: usize,
}

impl PreparedPageUnmap {
    pub(crate) const fn va(&self) -> u64 {
        self.va
    }

    pub(crate) const fn resident(&self) -> ResidentPageId {
        self.resident
    }
}

/// address-space mutation gate 内对一个已发布 resident leaf 的精确权限变更计划。
/// prepare 只把 exact attachment 置为 Retiring，PTE 仍保持原权限；因此外层可以先把
/// 整批 owner/provider leaf、resident attachment 与 handle capacity 全部预检完成，再
/// 选择 commit 或逐项 abort。token 不实现 Copy/Clone，不能跨 mutation gate 保存。
#[must_use = "a prepared resident protect must be committed or aborted in the same mutation gate"]
pub(crate) struct PreparedPageProtect {
    root: TableRef,
    va: u64,
    leaf_table: usize,
    leaf_slot: usize,
    resident: ResidentPageId,
    old_pte: u64,
    new_perms: PagePerms,
    attachment_index: usize,
}

impl PreparedPageProtect {
    pub(crate) const fn va(&self) -> u64 {
        self.va
    }

    pub(crate) const fn resident(&self) -> ResidentPageId {
        self.resident
    }
}

/// D130 local whole-root detach 的 effect-free VM plan。它只证明某个 exact
/// root/ASID 当前可以一次性撤销全部 resident 4KiB leaf，且目标 hart 集与
/// canonical leaf 集已经冻结；commit 仍必须重新核对这些事实后才做首个 PTE
/// effect。token 不实现 Copy/Clone，不能跨 mutation gate 保存或重放。
#[must_use = "a prepared resident root detach must be committed in the same mutation gate"]
pub(crate) struct PreparedResidentRootDetach {
    root: TableRef,
    asid: u16,
    target_harts: u64,
    leaf_count: u32,
    leaf_digest: [u8; 32],
}

impl PreparedResidentRootDetach {
    pub(crate) const fn root(&self) -> TableRef {
        self.root
    }

    pub(crate) const fn asid(&self) -> u16 {
        self.asid
    }

    pub(crate) const fn target_harts(&self) -> u64 {
        self.target_harts
    }

    pub(crate) const fn leaf_count(&self) -> u32 {
        self.leaf_count
    }

    pub(crate) const fn leaf_digest(&self) -> [u8; 32] {
        self.leaf_digest
    }
}

/// D130 local whole-root detach 成功后的只读事实。它只证明 exact resident
/// leaf 集已从这个 root 的 VS PTE 与 sparse leaf ledger 中一起撤下，并已完成
/// 同一批 target harts 的 whole-root closure；root、ASID 与中间表仍保持占用。
pub(crate) struct ResidentRootDetachFact {
    root: TableRef,
    asid: u16,
    target_harts: u64,
    leaf_count: u32,
    leaf_digest: [u8; 32],
}

impl ResidentRootDetachFact {
    pub(crate) const fn root(&self) -> TableRef {
        self.root
    }

    pub(crate) const fn asid(&self) -> u16 {
        self.asid
    }

    pub(crate) const fn target_harts(&self) -> u64 {
        self.target_harts
    }

    pub(crate) const fn leaf_count(&self) -> u32 {
        self.leaf_count
    }

    pub(crate) const fn leaf_digest(&self) -> [u8; 32] {
        self.leaf_digest
    }
}

/// Device authority 为一个 device-only PTE attachment 铸造的 owner identity。
/// 它只在内核 mutation gate 中流动，不是 Handle、wire 或物理地址。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DevicePteOwner {
    attachment_slot: u32,
    attachment_generation: u32,
    mapping: u64,
}

impl DevicePteOwner {
    pub(crate) const fn new(
        attachment_slot: u32,
        attachment_generation: u32,
        mapping: u64,
    ) -> Option<Self> {
        if attachment_generation == 0 || mapping == 0 {
            None
        } else {
            Some(Self {
                attachment_slot,
                attachment_generation,
                mapping,
            })
        }
    }

    const fn is_valid(self) -> bool {
        self.attachment_generation != 0 && self.mapping != 0
    }
}

/// AddressSpace prepare 后、HiveBase aperture commit 前的 device PTE plan。
/// 它预留页表路径和 exact leaf-ledger slot，但不发布 V 位，也不含 guest-physical address。
#[must_use = "a prepared device mapping must be committed or aborted in the same mutation gate"]
pub(crate) struct PreparedDevicePageMap {
    root: TableRef,
    va: u64,
    leaf_table: usize,
    leaf_slot: usize,
    owner: DevicePteOwner,
    writable: bool,
    attachment_index: usize,
}

/// HiveBase 已提交的 workspace aperture 中一个页的内核私有解析结果。
/// 构造时完成全部可失败 guest-physical address 校验，PTE commit 因而只剩不可失败发布。
#[derive(Clone, Copy)]
pub(crate) struct ResolvedDevicePage {
    owner: DevicePteOwner,
    gpa: u64,
}

impl ResolvedDevicePage {
    pub(crate) const fn new(owner: DevicePteOwner, gpa: u64) -> Option<Self> {
        if !owner.is_valid() || gpa == 0 || gpa & (PAGE_SIZE - 1) != 0 || (gpa >> 12) > MAX_PPN {
            None
        } else {
            Some(Self { owner, gpa })
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LeafPath {
    root: usize,
    l2: usize,
    mid: usize,
    l1: usize,
    leaf_table: usize,
    l0: usize,
}

/// 内核页 authority 分配的驻留页身份。generation=0 永远无效；字段私有，
/// 普通代码不能从 slot 数字自行构造页能力。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct ResidentPageId {
    slot: u32,
    generation: u32,
}

/// 有效 leaf 的派生执行索引。`location` 把页表池 index 与 L0 slot 压成一个
/// u32；ResidentPage 的唯一所有权/claims 仍在 page authority，这里只保存 PTE
/// 拆除与一致性核对所需的 exact identity。
///
/// 采用稀疏 ledger，而不是给每个页表页的 512 个槽都预留 owner。后者会把
/// “可能成为 leaf table”错误放大成 `POOL_PAGES * 512` 个常驻 owner，既不对应
/// resident budget，也会无谓扩大 kernel wired image。
#[derive(Clone, Copy)]
#[repr(C)]
struct LeafAttachment {
    owner: LeafOwner,
    location: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LeafOwner {
    Empty,
    Resident(ResidentPageId),
    Device(DevicePteOwner),
}

impl LeafOwner {
    const fn is_valid(self) -> bool {
        match self {
            Self::Empty => false,
            Self::Resident(owner) => owner.is_valid(),
            Self::Device(owner) => owner.is_valid(),
        }
    }
}

impl LeafAttachment {
    /// location 的高位标识 prepare 已占用但尚未发布 PTE；实际 table/slot 仍在
    /// 低 25 位，因 table index 最大 u16、slot 只需 9 位。
    const RESERVED_BIT: u32 = 1 << 31;
    /// PTE 仍 live，但 exact leaf 已被一个线性 unmap token 独占。
    const RETIRING_BIT: u32 = 1 << 30;
    /// Reserved capacity owned across calls by the original anonymous transaction.
    const RETAINED_BIT: u32 = 1 << 29;
    /// A short install token currently owns the retained slot.
    const RESUMED_BIT: u32 = 1 << 28;
    const STATE_MASK: u32 =
        Self::RESERVED_BIT | Self::RETIRING_BIT | Self::RETAINED_BIT | Self::RESUMED_BIT;
    const EMPTY_LOCATION: u32 = u32::MAX;
    const EMPTY: Self = Self {
        owner: LeafOwner::Empty,
        location: Self::EMPTY_LOCATION,
    };

    const fn location(table: usize, slot: usize) -> u32 {
        debug_assert!(table <= u16::MAX as usize);
        debug_assert!(slot < PT_ENTRIES);
        ((table as u32) << 9) | slot as u32
    }

    const fn is_empty(self) -> bool {
        self.location == Self::EMPTY_LOCATION && matches!(self.owner, LeafOwner::Empty)
    }

    const fn is_reserved(self) -> bool {
        !self.is_empty() && self.location & Self::RESERVED_BIT != 0
    }

    const fn is_retiring(self) -> bool {
        !self.is_empty() && self.location & Self::RETIRING_BIT != 0
    }

    const fn is_retained(self) -> bool {
        !self.is_empty() && self.location & Self::RETAINED_BIT != 0
    }

    const fn is_resumed(self) -> bool {
        !self.is_empty() && self.location & Self::RESUMED_BIT != 0
    }

    const fn reserve(owner: LeafOwner, table: usize, slot: usize) -> Self {
        Self {
            owner,
            location: Self::location(table, slot) | Self::RESERVED_BIT,
        }
    }

    const fn publish(self) -> Self {
        debug_assert!(
            self.is_reserved() && !self.is_retiring() && (!self.is_retained() || self.is_resumed())
        );
        Self {
            owner: self.owner,
            location: self.location & !Self::STATE_MASK,
        }
    }

    const fn retire(self) -> Self {
        debug_assert!(!self.is_empty() && !self.is_reserved() && !self.is_retiring());
        Self {
            owner: self.owner,
            location: self.location | Self::RETIRING_BIT,
        }
    }

    const fn resume(self) -> Self {
        debug_assert!(self.is_retiring() && !self.is_reserved());
        Self {
            owner: self.owner,
            location: self.location & !Self::STATE_MASK,
        }
    }

    const fn table(self) -> usize {
        ((self.location & !Self::STATE_MASK) >> 9) as usize
    }

    const fn slot(self) -> usize {
        (self.location & 0x1ff) as usize
    }

    const fn matches(self, table: usize, slot: usize) -> bool {
        (self.location & !Self::STATE_MASK) == Self::location(table, slot)
    }
}

impl ResidentPageId {
    #[allow(dead_code)] // C3 page authority 是 production 铸造方，当前 C2 只有 host fixture。
    pub(crate) const fn new(slot: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            None
        } else {
            Some(Self { slot, generation })
        }
    }

    const fn is_valid(self) -> bool {
        self.generation != 0
    }

    pub(crate) const fn slot_for_authority(self) -> u32 {
        self.slot
    }

    pub(crate) const fn generation_for_authority(self) -> u32 {
        self.generation
    }
}

/// ResidentPageHandle 经内核 authority 解析后的短生命周期视图。`gpa` 字段
/// 私有且不进入 wire；`hpa` 从不进入 SoS 微内核。
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ResolvedResidentPage {
    id: ResidentPageId,
    gpa: u64,
}

impl core::fmt::Debug for ResolvedResidentPage {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("ResolvedResidentPage")
            .field("id", &self.id)
            .field("gpa", &"<redacted>")
            .finish()
    }
}

impl ResolvedResidentPage {
    #[allow(dead_code)] // C3 ResidentPageHandle 解析 gate 将调用此构造器。
    pub(crate) const fn new(id: ResidentPageId, gpa: u64) -> Option<Self> {
        if !id.is_valid() || gpa == 0 || gpa & (PAGE_SIZE - 1) != 0 || (gpa >> 12) > MAX_PPN {
            None
        } else {
            Some(Self { id, gpa })
        }
    }

    pub const fn resident_id(self) -> ResidentPageId {
        self.id
    }

    pub(crate) const fn gpa_for_authority(self) -> u64 {
        self.gpa
    }

    #[cfg(test)]
    pub(crate) fn for_test(sequence: u64) -> Self {
        let slot = sequence as u32;
        let generation = ((sequence >> 32) as u32)
            .checked_add(1)
            .expect("Sv39 test sequence generation must remain non-zero");
        let id = ResidentPageId::new(slot, generation).expect("test generation is non-zero");
        let gpa = 0x0000_0001_0000_0000u64
            .checked_add((slot as u64) * PAGE_SIZE)
            .expect("test resident guest-physical address must not overflow");
        Self::new(id, gpa).expect("test resident page must be representable")
    }
}

/// MM-1 页表页池 + ASID authority。
///
/// Wired+Pinned 语义在 M1 表达为静态保留页池：页池 backing 是结构体内的
/// 静态数组（host 与 RISC-V 同构），不迁移、不换出；分配/释放有界。
/// 中间表项和 leaf 的 PPN 都编码 workspace `gpa`。`leaf_attachments` 是仅对有效
/// leaf 建项的稀疏派生索引；PTE 在位而 attachment 为空属于损坏。
///
/// `repr(align(4096))`：`pages` 每个元素恰好 4096 字节，池基址 4KiB 对齐后
/// 每一页表页天然 4KiB 对齐，`root_gpa` 可直接编码进 VS Sv39 satp PPN。
/// G-stage 是否恒等映射不改变此值，`hpa` 由 HiveBase 单独解释。
#[repr(C, align(4096))]
pub struct VmCore<
    const POOL_PAGES: usize,
    const LEAF_ATTACHMENTS: usize = PRODUCTION_VM_LEAF_ATTACHMENTS,
    const ACTIVE_ASIDS: usize = PRODUCTION_VM_ACTIVE_ASIDS,
> {
    pages: [[u64; PT_ENTRIES]; POOL_PAGES],
    leaf_attachments: [LeafAttachment; LEAF_ATTACHMENTS],
    /// Next starting point for the bounded sparse-slot scan; EMPTY remains authoritative.
    leaf_attachment_hint: usize,
    /// Maximum occupied probe distance, retained across deletion so holes need no tombstones.
    leaf_probe_span: usize,
    meta: [PoolPageMeta; POOL_PAGES],
    /// 页表池的 workspace `gpa` 基址；中间表项必须可逆地解析回本池唯一页。
    page_pool_gpa_base: u64,
    /// ASID 是内核权威资源：sparse binding 同时保存 exact root 与 hart
    /// residency；AddressSpace 回收并完成全量 shootdown 前绝不清除。
    asid_bindings: [AsidBinding; ACTIVE_ASIDS],
    next_asid_hint: u16,
    /// C3 由 BootGeneration 的 CPU profile 一次安装；0 表示尚未接线，不能
    /// 把任意整数 hart id 登记进 AddressSpace。
    schedulable_harts: u64,
    /// 每个 hart 当前 active 的 ASID。一个 hart 同时只能执行一个 AddressSpace；
    /// 0 表示 kernel/idle domain。
    hart_active_asids: [u16; 64],
    /// 本实例执行的 I-cache 同步次数（host 测试观察；实例字段使并行
    /// 测试互不干扰）。
    icache_syncs: u32,
    /// 本实例完成的 translation closure 次数（range 与 full 都计；host 观察）。
    translation_closures: u32,
    /// 最近一次 translation/I-cache closure 的 exact target（诊断/host gate）。
    last_shootdown_harts: u64,
    last_icache_harts: u64,
    /// One adopted bootstrap supervisor view. It is external to this page-table pool and is never
    /// represented as a local `TableRef` or released by a process teardown.
    supervisor_branch: Option<BootstrapSupervisorBranchSeal>,
}

/// Move-only scheduler/VM token produced by a read-only ASID switch preflight.
///
/// It is deliberately kernel-private and contains only bounded array coordinates already
/// authenticated against this [`VmCore`].  The caller must retain the VM mutation gate until
/// [`VmCore::commit_prepared_asid_switch`]; commit performs no lookup and cannot return an error.
pub(crate) struct PreparedAsidSwitch {
    old_asid: Option<u16>,
    target_asid: Option<u16>,
    old_slot: Option<usize>,
    target_slot: Option<usize>,
    hart: usize,
    bit: u64,
}

#[cfg(target_arch = "riscv64")]
const SBI_EID_RFNC: usize = 0x5246_4e43;
#[cfg(target_arch = "riscv64")]
const SBI_RFNC_REMOTE_FENCE_I: usize = 0;
#[cfg(target_arch = "riscv64")]
const SBI_RFNC_REMOTE_SFENCE_VMA_ASID: usize = 2;

/// 标准 SBI RFENCE：VS kernel 提交 virtual-hart mask；HiveBase 根据当前
/// workspace CPU binding 转成 host hart 集，并用 `HFENCE.VVMA` 完成确认。
/// 返回只表示全部目标已经闭合；任何错误都不能继续释放 PTE backing。
#[cfg(target_arch = "riscv64")]
fn remote_sfence_vma_asid(harts: u64, start: u64, size: u64, asid: u16) -> bool {
    if harts == 0 {
        return true;
    }
    let mut error = harts as usize;
    let value: usize;
    unsafe {
        core::arch::asm!(
            "ecall",
            inlateout("a0") error,
            inlateout("a1") 0usize => value,
            in("a2") start as usize,
            in("a3") size as usize,
            in("a4") asid as usize,
            in("a6") SBI_RFNC_REMOTE_SFENCE_VMA_ASID,
            in("a7") SBI_EID_RFNC,
            options(nostack)
        );
    }
    error == 0 && value == 0
}

#[cfg(not(target_arch = "riscv64"))]
fn remote_sfence_vma_asid(_harts: u64, _start: u64, _size: u64, _asid: u16) -> bool {
    true
}

#[cfg(target_arch = "riscv64")]
fn remote_fence_i(harts: u64) -> bool {
    if harts == 0 {
        return true;
    }
    let mut error = harts as usize;
    let value: usize;
    unsafe {
        core::arch::asm!(
            "ecall",
            inlateout("a0") error,
            inlateout("a1") 0usize => value,
            in("a6") SBI_RFNC_REMOTE_FENCE_I,
            in("a7") SBI_EID_RFNC,
            options(nostack)
        );
    }
    error == 0 && value == 0
}

#[cfg(not(target_arch = "riscv64"))]
fn remote_fence_i(_harts: u64) -> bool {
    true
}

#[cold]
fn translation_sync_failed() -> ! {
    // Production binary's panic handler emits the fatal location then halts. Keeping this
    // mechanism crate independent of the binary console also preserves host-test parity.
    panic!("exact-hart translation closure failed")
}

/// Sv39 页表根的 VS `satp` 编码（C2-B）：MODE=8、ASID、
/// 根页 workspace `gpa` 页号（后续 G-stage 再解析 `hpa`）。
/// `ppn` 由 4KiB 对齐的 `root_gpa` 导出；高位按规范掩码。
pub const fn satp_encode(asid: u16, ppn: usize) -> usize {
    const SATP_MODE_SV39: usize = 8;
    const SATP_ASID_SHIFT: usize = 44;
    const SATP_PPN_MASK: usize = 0x0FFF_FFFF_FFFF;
    (SATP_MODE_SV39 << 60) | ((asid as usize) << SATP_ASID_SHIFT) | (ppn & SATP_PPN_MASK)
}

/// 由三级下标重建 leaf VA（bit 38 置位时符号扩展 bits 63..39）。
const fn leaf_va(l2: usize, l1: usize, l0: usize) -> u64 {
    let mut va = ((l2 as u64) << 30) | ((l1 as u64) << 21) | ((l0 as u64) << 12);
    if l2 & 0x100 != 0 {
        va |= u64::MAX << 39;
    }
    va
}

/// 从 leaf PTE 解码 R/W/X。
const fn perms_of(entry: u64) -> PagePerms {
    PagePerms {
        read: entry & PTE_R != 0,
        write: entry & PTE_W != 0,
        execute: entry & PTE_X != 0,
    }
}

/// L0 entry 的唯一合法空值是全零；live leaf 必须 V=1、至少一个 R/X，且
/// 不能出现 Sv39 保留的 W=1/R=0 编码。正常 API 只会生成这些状态，任何其它
/// 编码都说明内核页表状态已损坏，不能被解释成“未映射”。
fn leaf_pte_is_live(entry: u64) -> Result<bool, VmError> {
    if entry == 0 {
        return Ok(false);
    }
    if entry & PTE_V == 0
        || entry & PTE_PERM_MASK == 0
        || (entry & PTE_W != 0 && entry & PTE_R == 0)
    {
        return Err(VmError::Corrupt);
    }
    Ok(true)
}

impl<const POOL_PAGES: usize, const LEAF_ATTACHMENTS: usize, const ACTIVE_ASIDS: usize>
    VmCore<POOL_PAGES, LEAF_ATTACHMENTS, ACTIVE_ASIDS>
{
    /// host 测试构造；production 大容量实例必须经 [`Self::init_into`] 原地
    /// 初始化（避免按值大临时，见 `StartCommitAuthority::init_into` 纪律）。
    pub fn new() -> Self {
        let mut out = core::mem::MaybeUninit::<Self>::uninit();
        Self::init_into(&mut out);
        unsafe { out.assume_init() }
    }

    /// 原地初始化：逐页/逐字段写，不构造按值大临时。
    pub fn init_into(out: &mut core::mem::MaybeUninit<Self>) {
        // SAFETY：`out` 尚未初始化且由调用方独占；init_at 恰写全部字段。
        unsafe { Self::init_at(out.as_mut_ptr()) }
    }

    /// 为外层聚合对象提供不产生大临时的 raw-place 初始化。
    ///
    /// # Safety
    /// `out` 必须指向一块对齐、可写、尚未初始化的 `Self` 存储；调用者在本
    /// 函数返回前不得把它作为 `Self` 引用或读取。
    pub(crate) unsafe fn init_at(out: *mut Self) {
        let pages = core::ptr::addr_of_mut!((*out).pages).cast::<[u64; PT_ENTRIES]>();
        for index in 0..POOL_PAGES {
            pages.add(index).write([0; PT_ENTRIES]);
        }
        let attachments = core::ptr::addr_of_mut!((*out).leaf_attachments).cast::<LeafAttachment>();
        for index in 0..LEAF_ATTACHMENTS {
            attachments.add(index).write(LeafAttachment::EMPTY);
        }
        core::ptr::addr_of_mut!((*out).leaf_attachment_hint).write(0);
        core::ptr::addr_of_mut!((*out).leaf_probe_span).write(0);
        let meta = core::ptr::addr_of_mut!((*out).meta).cast::<PoolPageMeta>();
        for index in 0..POOL_PAGES {
            meta.add(index).write(PoolPageMeta {
                generation: 0,
                allocated: false,
            });
        }
        #[cfg(target_arch = "riscv64")]
        let page_pool_gpa_base = pages as u64;
        #[cfg(not(target_arch = "riscv64"))]
        let page_pool_gpa_base = HOST_TABLE_POOL_GPA_BASE;
        debug_assert_eq!(page_pool_gpa_base & (PAGE_SIZE - 1), 0);
        core::ptr::addr_of_mut!((*out).page_pool_gpa_base).write(page_pool_gpa_base);
        core::ptr::addr_of_mut!((*out).asid_bindings).write([AsidBinding::EMPTY; ACTIVE_ASIDS]);
        core::ptr::addr_of_mut!((*out).next_asid_hint).write(1);
        core::ptr::addr_of_mut!((*out).schedulable_harts).write(0);
        core::ptr::addr_of_mut!((*out).hart_active_asids).write([0; 64]);
        core::ptr::addr_of_mut!((*out).icache_syncs).write(0);
        core::ptr::addr_of_mut!((*out).translation_closures).write(0);
        core::ptr::addr_of_mut!((*out).last_shootdown_harts).write(0);
        core::ptr::addr_of_mut!((*out).last_icache_harts).write(0);
        core::ptr::addr_of_mut!((*out).supervisor_branch).write(None);
    }

    /// 由可信 BootGeneration 一次安装本 kernel instance 可调度的 virtual-hart
    /// domain。调用方不能以 PTE mutation 参数临时扩大集合。
    pub fn adopt_schedulable_harts(&mut self, harts: u64) -> Result<(), VmError> {
        if harts == 0 || self.schedulable_harts != 0 {
            return Err(VmError::Corrupt);
        }
        self.schedulable_harts = harts;
        Ok(())
    }

    /// Install the one kernel-incarnation supervisor branch before any AddressSpace exists.
    /// This does not acquire ownership of bootstrap backing and is deliberately one-shot.
    pub(crate) fn adopt_bootstrap_supervisor_branch(
        &mut self,
        seal: BootstrapSupervisorBranchSeal,
    ) -> Result<(), VmError> {
        if self.supervisor_branch.is_some()
            || self.meta.iter().any(|meta| meta.allocated)
            || self
                .leaf_attachments
                .iter()
                .any(|attachment| !attachment.is_empty())
            || self
                .asid_bindings
                .iter()
                .any(|binding| *binding != AsidBinding::EMPTY)
            || self.hart_active_asids.iter().any(|asid| *asid != 0)
            || !seal.verify_for_adoption()
        {
            return Err(VmError::Corrupt);
        }
        self.supervisor_branch = Some(seal);
        Ok(())
    }

    /// 在唯一 scheduler/VM mutation gate 内完成一次 exact-hart ASID 切换。
    ///
    /// 目标 translation 与 I-cache closure 在硬件切换前完成；`switch_hardware`
    /// 返回后不再执行任何可失败操作，而是立即把该 hart 的 active
    /// 归属从 `old_asid` 一次性改为 `target_asid`。`None` 表示 kernel/idle
    /// domain；它不是 ASID 0 的可执行 AddressSpace。
    ///
    /// 不能把这条边拆成公开 activate/deactivate：那会在旧 `satp` 尚在执行
    /// 时提前清 active，或伪造“一个 hart 同时 active 于两个 ASID”。调用方
    /// 必须持有排他 gate，且 closure 只能不可失败地写入已预检的
    /// `satp`（或 kernel root）。
    pub(crate) fn preflight_asid_switch(
        &self,
        old_asid: Option<u16>,
        target_asid: Option<u16>,
        hart: u8,
    ) -> Result<PreparedAsidSwitch, VmError> {
        if self.schedulable_harts == 0 {
            return Err(VmError::HartDomainUninitialized);
        }
        let bit = 1u64.checked_shl(hart as u32).ok_or(VmError::InvalidHart)?;
        if self.schedulable_harts & bit == 0 {
            return Err(VmError::InvalidHart);
        }

        let current = self.hart_active_asids[hart as usize];
        let old_slot = match old_asid {
            Some(asid) => {
                let slot = self.asid_live_slot(asid)?.ok_or(VmError::Corrupt)?;
                if current != asid || self.asid_bindings[slot].active_harts & bit == 0 {
                    return Err(VmError::InvalidHart);
                }
                Some(slot)
            }
            None if current == 0 => None,
            None => return Err(VmError::InvalidHart),
        };
        let target_slot = match target_asid {
            Some(asid) => Some(self.asid_live_slot(asid)?.ok_or(VmError::Corrupt)?),
            None => None,
        };
        // Validate both roots before a remote closure or hardware/ASID change. The shared
        // subtree was validated on adoption and remains exclusively kernel-owned.
        if let Some(slot) = old_slot {
            let root = self.asid_bindings[slot].root.ok_or(VmError::Corrupt)?;
            self.verify_root_supervisor_entry(self.page_index(root)?)?;
        }
        if let Some(slot) = target_slot {
            let root = self.asid_bindings[slot].root.ok_or(VmError::Corrupt)?;
            self.verify_root_supervisor_entry(self.page_index(root)?)?;
        }

        Ok(PreparedAsidSwitch {
            old_asid,
            target_asid,
            old_slot,
            target_slot,
            hart: hart as usize,
            bit,
        })
    }

    /// Commit one exact preflighted scheduler switch.  Remote translation/I-cache closure may
    /// fail-stop, but it cannot return a recoverable error.  After `switch_hardware` the remaining
    /// work is only fixed-size local ledger publication, keeping hardware truth and VM truth in
    /// one non-fallible tail.
    pub(crate) fn commit_prepared_asid_switch(
        &mut self,
        mut prepared: PreparedAsidSwitch,
        switch_hardware: impl FnOnce(),
    ) {
        self.commit_prepared_asid_switch_in_place(&mut prepared, switch_hardware);
    }

    /// In-place variant used by the formal terminal continuation. The switch proof is consumed
    /// from its stable slot and no aggregate is moved through the continuation stack.
    pub(crate) fn commit_prepared_asid_switch_in_place(
        &mut self,
        prepared: &mut PreparedAsidSwitch,
        switch_hardware: impl FnOnce(),
    ) {
        let old_asid = prepared.old_asid;
        let target_asid = prepared.target_asid;
        let old_slot = prepared.old_slot;
        let target_slot = prepared.target_slot;
        let hart = prepared.hart;
        let bit = prepared.bit;

        if old_asid == target_asid {
            return;
        }

        if let (Some(asid), Some(slot)) = (target_asid, target_slot) {
            if !remote_sfence_vma_asid(bit, 0, 0, asid) || !remote_fence_i(bit) {
                translation_sync_failed();
            }
            self.translation_closures = self.translation_closures.wrapping_add(1);
            self.icache_syncs = self.icache_syncs.wrapping_add(1);
            self.last_shootdown_harts = bit;
            self.last_icache_harts = bit;
            debug_assert_eq!(self.asid_bindings[slot].asid, asid);
        }

        switch_hardware();

        // Hardware 已离开 old satp。以下提交只做已预检的定长数组写入，
        // 不得再引入 Result/IPC/分配，否则会在硬件真值与 ledger 之间留下裂缝。
        if let Some(slot) = old_slot {
            self.asid_bindings[slot].active_harts &= !bit;
        }
        self.hart_active_asids[hart] = target_asid.unwrap_or(0);
        if let Some(slot) = target_slot {
            self.asid_bindings[slot].active_harts |= bit;
            self.asid_bindings[slot].resident_harts |= bit;
        }
    }

    pub(crate) fn switch_asid(
        &mut self,
        old_asid: Option<u16>,
        target_asid: Option<u16>,
        hart: u8,
        switch_hardware: impl FnOnce(),
    ) -> Result<(), VmError> {
        let prepared = self.preflight_asid_switch(old_asid, target_asid, hart)?;
        self.commit_prepared_asid_switch(prepared, switch_hardware);
        Ok(())
    }

    /// lifecycle 的跨AddressSpace mutation gate读取exact active set。返回值只在
    /// 同一kernel mutation lock内有效，不能进入wire或由调用payload覆盖。
    pub(crate) fn active_harts_for_root(&self, root: TableRef) -> Result<u64, VmError> {
        let slot = self.asid_slot_for_root(root)?.ok_or(VmError::Corrupt)?;
        Ok(self.asid_bindings[slot].active_harts)
    }

    /// Kernel teardown may run after every hart switched out while stale translations remain.
    /// This proves only absence of execution; resident_harts still belongs to typed shootdown.
    pub(crate) fn execution_inactive(&self) -> bool {
        self.asid_bindings
            .iter()
            .all(|binding| binding.active_harts == 0)
    }

    /// Gate-1 observer: before the first scheduler transition no AddressSpace may be active or
    /// retain a translation on any hart. This is read-only and grants no VM mutation authority.
    pub(crate) fn execution_closed(&self) -> bool {
        self.asid_bindings
            .iter()
            .all(|binding| binding.active_harts == 0 && binding.resident_harts == 0)
    }

    /// 对 root/ASID 的 exact resident set 执行同步 translation closure。RFENCE
    /// 返回前不得释放 attachment；确认后 inactive stale holders 被精确清除。
    fn shootdown(&mut self, root: TableRef, start: u64, size: u64) {
        let slot = self
            .asid_slot_for_root(root)
            .expect("ASID ledger must not be corrupt")
            .expect("live page-table root must retain its exact ASID binding");
        let binding = self.asid_bindings[slot];
        let targets = binding.resident_harts;
        if !remote_sfence_vma_asid(targets, start, size, binding.asid) {
            translation_sync_failed();
        }
        self.asid_bindings[slot].resident_harts = binding.active_harts;
        self.translation_closures = self.translation_closures.wrapping_add(1);
        self.last_shootdown_harts = targets;
    }

    /// 对当前仍可能执行该 AddressSpace 的 exact set 完成 I-cache closure。
    fn sync_icache(&mut self, root: TableRef) {
        let slot = self
            .asid_slot_for_root(root)
            .expect("ASID ledger must not be corrupt")
            .expect("executable mapping must retain its exact ASID binding");
        let targets = self.asid_bindings[slot].resident_harts;
        if !remote_fence_i(targets) {
            translation_sync_failed();
        }
        self.icache_syncs = self.icache_syncs.wrapping_add(1);
        self.last_icache_harts = targets;
    }

    /// host 测试观察：本实例完成的 translation closure 次数。
    #[cfg(test)]
    pub fn test_translation_closures(&self) -> u32 {
        self.translation_closures
    }

    /// host 测试观察：本实例 I-cache 同步次数。
    #[cfg(test)]
    pub fn test_icache_syncs(&self) -> u32 {
        self.icache_syncs
    }

    #[cfg(test)]
    pub fn test_last_shootdown_harts(&self) -> u64 {
        self.last_shootdown_harts
    }

    #[cfg(test)]
    pub fn test_last_icache_harts(&self) -> u64 {
        self.last_icache_harts
    }

    /// 未分配页池页数（容量观察，测试/诊断）。
    pub fn free_pages(&self) -> usize {
        (0..POOL_PAGES)
            .filter(|index| self.page_is_allocatable(*index))
            .count()
    }

    /// 稀疏 leaf ledger 的剩余容量（测试/诊断）。它与页表页池容量是两个
    /// 独立预算，任一耗尽都必须在 leaf/PTE 发布前失败。
    pub fn free_leaf_attachments(&self) -> usize {
        self.leaf_attachments
            .iter()
            .copied()
            .filter(|entry| entry.is_empty())
            .count()
    }

    /// 分配根（L2）页表页。返回句柄携带分配时 generation。
    pub fn alloc_root(&mut self) -> Result<TableRef, VmError> {
        let root = self.alloc_page()?;
        if let Some(seal) = &self.supervisor_branch {
            self.pages[root.index as usize][seal.l2_slot()] = seal.root_entry();
        }
        Ok(root)
    }

    /// 释放整棵空页表树（叶子表先释放、根最后）。预检阶段以有界队列发现整棵
    /// 本地树并拒绝 leaf/alias/cycle；随后先按反向队列清除所有本地 PTE，再对
    /// exact resident-hart 集执行全量 shootdown，确认后才释放页表页；ASID binding
    /// 仍由既有 owner 流程随后回收。
    /// 外部 supervisor branch 只清 root 的本地槽位，不遍历其 backing。
    pub fn free_root(&mut self, root: TableRef) -> Result<(), VmError> {
        let root_index = self.page_index(root)?;
        self.verify_root_supervisor_entry(root_index)?;
        let binding_slot = self.asid_slot_for_root(root)?;
        if let Some(slot) = binding_slot {
            if self.asid_bindings[slot].active_harts != 0 {
                return Err(VmError::AddressSpaceActive);
            }
        }
        let mut tables = [usize::MAX; POOL_PAGES];
        let table_count = self.verify_tree_has_no_leaves(root, &mut tables)?;
        // The complete tree is preflighted and parent entries are now retired in one
        // non-fallible pass. Every page remains allocated until the exact shootdown ACK.
        for table in tables[..table_count].iter().rev().copied() {
            self.pages[table].fill(0);
        }
        if binding_slot.is_some() {
            self.shootdown(root, 0, 0);
        }
        // PTEs were invalidated before the closure, but every table page remained allocated and
        // unreusable. Only the successful ACK makes storage release legal.
        for table in tables[..table_count].iter().rev().copied() {
            self.free_page_storage(table)
                .expect("preflighted page-table storage must be releasable");
        }
        Ok(())
    }

    /// D130 whole-root resident detach 的唯一可失败 VM 预检：固定 exact root/ASID、
    /// `resident_harts` snapshot 与 canonical resident leaf 集，但不改任何 PTE、
    /// attachment、root、ASID 或中间表。L1/L2 huge leaf、device leaf、corrupt
    /// attachment、active hart 均 fail closed。
    pub(crate) fn prepare_detach_resident_root(
        &self,
        root: TableRef,
    ) -> Result<PreparedResidentRootDetach, VmError> {
        let root_index = self.page_index(root)?;
        let binding_slot = self.asid_slot_for_root(root)?.ok_or(VmError::Corrupt)?;
        let binding = self.asid_bindings[binding_slot];
        if binding.root != Some(root) {
            return Err(VmError::Corrupt);
        }
        if binding.active_harts != 0 {
            return Err(VmError::AddressSpaceActive);
        }
        let asid = binding.asid;
        if asid == 0 {
            return Err(VmError::Corrupt);
        }
        let target_harts = binding.resident_harts;
        let (leaf_count, leaf_digest) =
            self.count_and_hash_detachable_root_leaves(root, root_index, asid, target_harts)?;
        Ok(PreparedResidentRootDetach {
            root,
            asid,
            target_harts,
            leaf_count,
            leaf_digest,
        })
    }

    /// whole-root detach 的不可失败半段。调用前必须在同一 mutation gate 中完成
    /// `prepare_detach_resident_root`；commit 先完整重查 exact root/ASID/target
    /// hart/leaf digest，再把全部 resident PTE 失效，执行一次 whole-root exact-hart
    /// shootdown，最后清对应 sparse leaf ledger。它不释放 root、ASID 或任何中间表。
    pub(crate) fn commit_prepared_detach_resident_root(
        &mut self,
        prepared: PreparedResidentRootDetach,
    ) -> ResidentRootDetachFact {
        let root_index = self
            .page_index(prepared.root)
            .expect("prepared detach root must remain exact");
        let binding_slot = self
            .asid_slot_for_root(prepared.root)
            .expect("prepared detach root binding lookup must stay well-formed")
            .expect("prepared detach root must keep an ASID binding");
        let binding = self.asid_bindings[binding_slot];
        assert_eq!(
            binding.root,
            Some(prepared.root),
            "prepared detach root binding must remain exact"
        );
        assert_eq!(
            binding.asid, prepared.asid,
            "prepared detach ASID must remain exact"
        );
        assert_eq!(
            binding.active_harts, 0,
            "prepared detach requires a fully inactive address space"
        );
        assert_eq!(
            binding.resident_harts, prepared.target_harts,
            "prepared detach target hart set must remain exact"
        );
        let (leaf_count, leaf_digest) = self
            .count_and_hash_detachable_root_leaves(
                prepared.root,
                root_index,
                prepared.asid,
                prepared.target_harts,
            )
            .expect("prepared detach leaf set must remain structurally exact");
        assert_eq!(
            leaf_count, prepared.leaf_count,
            "prepared detach leaf count must remain exact"
        );
        assert_eq!(
            leaf_digest, prepared.leaf_digest,
            "prepared detach canonical leaf digest must remain exact"
        );
        // The preceding count/hash is the final fallible structural and supervisor-branch
        // recheck. Once the first PTE is retired this commit cannot return an error.
        let retired = self.retire_root_resident_leaf_set(root_index);
        assert_eq!(
            retired, prepared.leaf_count,
            "prepared detach must retire the exact prepared leaf count"
        );
        self.shootdown(prepared.root, 0, 0);
        let cleared = self.clear_root_retiring_leaf_set(root_index);
        assert_eq!(
            cleared, prepared.leaf_count,
            "prepared detach must clear the exact prepared leaf count"
        );
        ResidentRootDetachFact {
            root: prepared.root,
            asid: prepared.asid,
            target_harts: prepared.target_harts,
            leaf_count: prepared.leaf_count,
            leaf_digest: prepared.leaf_digest,
        }
    }

    /// 安装一个 4KiB leaf。W+X / 空权限 / 非 canonical / 重复映射一律
    /// 结构化拒绝；目标为 2MiB 对齐区间时按逐 4KiB 页处理（调用方逐页
    /// 调用，本 primitive 不提供 huge leaf 入口）。
    pub fn map_resident_4k(
        &mut self,
        root: TableRef,
        va: u64,
        page: ResolvedResidentPage,
        perms: PagePerms,
    ) -> Result<(), VmError> {
        let prepared = self.prepare_map_resident_4k(root, va, page, perms)?;
        self.commit_prepared_map(prepared);
        Ok(())
    }

    /// fault install 的唯一可失败 VM 阶段：核对请求、PTE 空位、页表树一致性，
    /// 为缺失的中间表建立可回滚路径，并把 exact leaf-ledger 槽转换为 Reserved。
    /// 这些 mutation 尚未发布用户 leaf，失败或外层 authority prepare 失败时必须
    /// 调用 [`Self::abort_prepared_map`] 回滚；成功则在同一 address-space mutation
    /// gate 中调用 [`Self::commit_prepared_map`]。
    pub(crate) fn prepare_map_resident_4k(
        &mut self,
        root: TableRef,
        va: u64,
        page: ResolvedResidentPage,
        perms: PagePerms,
    ) -> Result<PreparedPageMap, VmError> {
        if !self.resident_page_is_valid(page) {
            return Err(VmError::InvalidResidentPage);
        }
        let reservation = self.reserve_resident_leaf(root, va, page.id, perms)?;
        match self.bind_resolved_page(reservation, page) {
            Ok(prepared) => Ok(prepared),
            Err((error, reservation)) => {
                self.abort_leaf_reservation(reservation);
                Err(error)
            }
        }
    }

    /// Boot/fault composite 的 backing-independent capacity 阶段。它真实建立缺失的
    /// page-table path 并占住 exact resident leaf-ledger slot，但不需要 guest-physical
    /// backing、不发布 owner，也不置 PTE `V`。返回 token 必须被 bind 或 abort。
    pub(crate) fn reserve_resident_leaf(
        &mut self,
        root: TableRef,
        va: u64,
        resident: ResidentPageId,
        perms: PagePerms,
    ) -> Result<PreparedLeafReservation, VmError> {
        if perms.write && perms.execute {
            return Err(VmError::WxForbidden);
        }
        if perms.is_empty() || (perms.write && !perms.read) {
            return Err(VmError::InvalidPerms);
        }
        if va & (PAGE_SIZE - 1) != 0 || !is_canonical_va(va) {
            return Err(VmError::NonCanonical);
        }
        if !resident.is_valid() {
            return Err(VmError::InvalidResidentPage);
        }
        let (leaf_table, leaf_slot, attachment_index) =
            self.prepare_leaf_slot(root, va, LeafOwner::Resident(resident))?;
        Ok(PreparedLeafReservation {
            root,
            va,
            leaf_table,
            leaf_slot,
            resident,
            perms,
            attachment_index,
        })
    }

    /// Persist the capacity in its original leaf ledger. No token is kept across an RPC,
    /// no backing is accepted, and no user PTE becomes valid.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn retain_resident_leaf(&mut self, reservation: PreparedLeafReservation) {
        let entry = self.leaf_attachments[reservation.attachment_index];
        assert!(entry.is_reserved() && !entry.is_retained());
        assert_eq!(entry.owner, LeafOwner::Resident(reservation.resident));
        assert!(entry.matches(reservation.leaf_table, reservation.leaf_slot));
        assert_eq!(self.pages[reservation.leaf_table][reservation.leaf_slot], 0);
        self.leaf_attachments[reservation.attachment_index].location |=
            LeafAttachment::RETAINED_BIT;
    }

    /// Resume exactly the retained path and slot, without allocation. A failed bind/install
    /// restores this promise through the usual token abort; only explicit release refunds it.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn prepare_retained_resident_leaf(
        &mut self,
        root: TableRef,
        va: u64,
        resident: ResidentPageId,
        perms: PagePerms,
    ) -> Result<PreparedLeafReservation, VmError> {
        if perms.write && perms.execute {
            return Err(VmError::WxForbidden);
        }
        if perms.is_empty() || (perms.write && !perms.read) {
            return Err(VmError::InvalidPerms);
        }
        let (leaf_table, leaf_slot, attachment_index) =
            self.retained_resident_leaf(root, va, resident)?;
        self.leaf_attachments[attachment_index].location |= LeafAttachment::RESUMED_BIT;
        Ok(PreparedLeafReservation {
            root,
            va,
            leaf_table,
            leaf_slot,
            resident,
            perms,
            attachment_index,
        })
    }

    #[cfg(feature = "c4-memory-import")]
    fn retained_resident_leaf(
        &self,
        root: TableRef,
        va: u64,
        resident: ResidentPageId,
    ) -> Result<(usize, usize, usize), VmError> {
        let path = self.locate_leaf_path(root, va)?;
        if self.pages[path.leaf_table][path.l0] != 0 {
            return Err(VmError::AlreadyMapped);
        }
        let (index, entry) = self
            .leaf_attachment(path.leaf_table, path.l0)?
            .ok_or(VmError::NotMapped)?;
        if !entry.is_retained()
            || entry.is_resumed()
            || entry.owner != LeafOwner::Resident(resident)
        {
            return Err(VmError::LeafOwnerMismatch);
        }
        Ok((path.leaf_table, path.l0, index))
    }

    /// Inspect the complete original retained leaf set of a zero-PTE root. The
    /// lifecycle caller supplies canonical mapping/perms and RP lineage checks;
    /// these mechanical VM facts alone confer no install authority.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn for_each_retained_resident_leaf(
        &self, root: TableRef,
        visit: &mut impl FnMut(u64, ResidentPageId) -> Result<(), VmError>,
    ) -> Result<u32, VmError> {
        let mut tables = [0; POOL_PAGES];
        let table_count = self.verify_local_table_topology(root, false, &mut tables)?;
        let root_index = self.page_index(root)?;
        let mut expected = 0u32;
        for entry in self.leaf_attachments.iter().copied() {
            self.validate_leaf_attachment(entry)?;
            if entry.is_empty() || !tables[..table_count].contains(&entry.table()) { continue; }
            if !entry.is_retained() || entry.is_resumed() || !entry.is_reserved()
                || entry.is_retiring() || !matches!(entry.owner, LeafOwner::Resident(_))
                || self.pages[entry.table()][entry.slot()] != 0
            { return Err(VmError::Corrupt); }
            expected = expected.checked_add(1).ok_or(VmError::Overflow)?;
        }
        let mut count = 0u32;
        for l2 in 0..PT_ENTRIES {
            if self.supervisor_branch.as_ref().is_some_and(|seal| seal.l2_slot() == l2) { continue; }
            let entry2 = self.pages[root_index][l2];
            if entry2 == 0 { continue; }
            let mid = self.live_child(entry2)?;
            for l1 in 0..PT_ENTRIES {
                let entry1 = self.pages[mid][l1];
                if entry1 == 0 { continue; }
                let table = self.live_child(entry1)?;
                for entry in self.leaf_attachments.iter().copied() {
                    if entry.is_empty() || entry.table() != table { continue; }
                    let LeafOwner::Resident(page) = entry.owner else { return Err(VmError::LeafOwnerMismatch); };
                    visit(leaf_va(l2, l1, entry.slot()), page)?;
                    count = count.checked_add(1).ok_or(VmError::Overflow)?;
                }
            }
        }
        if count != expected { return Err(VmError::Corrupt); }
        Ok(count)
    }

    /// 返回整个 leaf ledger 是否仍引用该 resident。各生命周期 phase 均纳入，
    /// 包括 retained/reserved/retiring；调用方据此确认 ReleasePending 已完全闭合。
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn has_resident_leaf(&self, resident: ResidentPageId) -> bool {
        self.leaf_attachments.iter().copied().any(|attachment| {
            !attachment.is_empty() && attachment.owner == LeafOwner::Resident(resident)
        })
    }

    /// C4 anonymous fault terminal 的 effect-free leaf closure preflight。mapped
    /// 分支复用 unmap 的完整只读校验；dormant 分支只接受 retained、未 resumed
    /// 的 exact leaf。整个 ledger 必须只有这一项 resident，避免另一 root 或
    /// retained alias 让一次 closure 错误地释放页 authority。
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn preflight_anonymous_leaf_release(
        &self,
        root: TableRef,
        va: u64,
        resident: ResidentPageId,
        mapped: bool,
    ) -> Result<(), VmError> {
        if !resident.is_valid() {
            return Err(VmError::InvalidResidentPage);
        }
        let (leaf_table, leaf_slot, attachment_index) = if mapped {
            let (path, index) = self.validate_unmap_resident_4k(root, va, resident)?;
            (path.leaf_table, path.l0, index)
        } else {
            self.retained_resident_leaf(root, va, resident)?
        };

        let mut count = 0usize;
        let mut exact = false;
        for (index, attachment) in self.leaf_attachments.iter().copied().enumerate() {
            self.validate_leaf_attachment(attachment)?;
            if attachment.owner != LeafOwner::Resident(resident) {
                continue;
            }
            if mapped {
                if attachment.is_reserved()
                    || attachment.is_retiring()
                    || attachment.is_retained()
                    || attachment.is_resumed()
                {
                    return Err(VmError::Corrupt);
                }
            } else if !attachment.is_retained()
                || attachment.is_resumed()
                || !attachment.is_reserved()
            {
                return Err(VmError::Corrupt);
            }
            count = count.checked_add(1).ok_or(VmError::Corrupt)?;
            if !attachment.matches(leaf_table, leaf_slot) {
                return Err(VmError::Corrupt);
            }
            exact |= index == attachment_index;
        }
        if count != 1 || !exact {
            return Err(VmError::Corrupt);
        }
        Ok(())
    }

    /// Exact resident-map replay: both the unique leaf owner and the full user PTE must match.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn validate_existing_anonymous_map(
        &self,
        root: TableRef,
        va: u64,
        page: ResolvedResidentPage,
        perms: PagePerms,
    ) -> Result<(), VmError> {
        self.preflight_anonymous_leaf_release(root, va, page.id, true)?;
        let path = self.locate_leaf_path(root, va)?;
        let expected = ((page.gpa >> 12) << 10) | PTE_V | perms.pte_bits();
        if self.pages[path.leaf_table][path.l0] != expected {
            return Err(VmError::Corrupt);
        }
        Ok(())
    }

    /// The caller has proved terminal abort/closure in the original operation journal.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn release_retained_resident_leaf(
        &mut self,
        root: TableRef,
        va: u64,
        resident: ResidentPageId,
    ) -> Result<(), VmError> {
        let (_, _, index) = self.retained_resident_leaf(root, va, resident)?;
        self.leaf_attachments[index] = LeafAttachment::EMPTY;
        self.prune_empty_path(root, va)
            .expect("retained empty page-table path must remain well-formed");
        Ok(())
    }

    /// Backing gateway 已经产生 `ResolvedResidentPage` 后，把 reservation 绑定成最终
    /// PTE plan。失败时把原 token 一并返回，调用方仍可精确 abort，不能靠 drop 泄漏槽。
    pub(crate) fn bind_resolved_page(
        &self,
        reservation: PreparedLeafReservation,
        page: ResolvedResidentPage,
    ) -> Result<PreparedPageMap, (VmError, PreparedLeafReservation)> {
        if !self.resident_page_is_valid(page) || page.id != reservation.resident {
            return Err((VmError::InvalidResidentPage, reservation));
        }
        let reserved = self.leaf_attachments[reservation.attachment_index];
        if self.pages[reservation.leaf_table][reservation.leaf_slot] != 0
            || !reserved.is_reserved()
            || (reserved.is_retained() && !reserved.is_resumed())
            || reserved.owner != LeafOwner::Resident(reservation.resident)
            || !reserved.matches(reservation.leaf_table, reservation.leaf_slot)
        {
            return Err((VmError::Corrupt, reservation));
        }
        Ok(PreparedPageMap {
            root: reservation.root,
            va: reservation.va,
            leaf_table: reservation.leaf_table,
            leaf_slot: reservation.leaf_slot,
            page,
            perms: reservation.perms,
            attachment_index: reservation.attachment_index,
        })
    }

    /// 放弃 backing-independent leaf reservation。短预留归还原槽并裁剪空路径；从
    /// retained phase 恢复的预留只归还独占权，保留原容量承诺。均没有 live PTE。
    pub(crate) fn abort_leaf_reservation(&mut self, reservation: PreparedLeafReservation) {
        assert_eq!(self.pages[reservation.leaf_table][reservation.leaf_slot], 0);
        let reserved = self.leaf_attachments[reservation.attachment_index];
        assert!(
            reserved.is_reserved()
                && (!reserved.is_retained() || reserved.is_resumed())
                && reserved.owner == LeafOwner::Resident(reservation.resident)
                && reserved.matches(reservation.leaf_table, reservation.leaf_slot),
            "aborted resident leaf reservation must remain exact"
        );
        if reserved.is_retained() {
            self.leaf_attachments[reservation.attachment_index].location &=
                !LeafAttachment::RESUMED_BIT;
            return;
        }
        self.leaf_attachments[reservation.attachment_index] = LeafAttachment::EMPTY;
        self.prune_empty_path(reservation.root, reservation.va)
            .expect("reserved empty page-table path must remain well-formed");
    }

    pub(crate) fn preflight_initial_leaf_abort(
        &self, reservation: &PreparedLeafReservation, root: TableRef, va: u64,
    ) -> Result<(), VmError> {
        let reserved = self.leaf_attachments[reservation.attachment_index];
        if reservation.root != root || reservation.va != va
            || self.pages[reservation.leaf_table][reservation.leaf_slot] != 0
            || !reserved.is_reserved() || reserved.is_retained() || reserved.is_resumed()
            || reserved.owner != LeafOwner::Resident(reservation.resident)
            || !reserved.matches(reservation.leaf_table, reservation.leaf_slot)
        { return Err(VmError::Corrupt); }
        Ok(())
    }

    /// 为 post-start DeviceHandle MMIO mapping 预留一个 device-only leaf。
    /// guest-physical address 只能在 HiveBase aperture commit 后由受信 composite 提供；prepare
    /// 阶段不会发布用户可达 PTE。设备页固定 R、按 grant 可选 W、永远 NX。
    pub(crate) fn prepare_map_device_4k(
        &mut self,
        root: TableRef,
        va: u64,
        owner: DevicePteOwner,
        writable: bool,
    ) -> Result<PreparedDevicePageMap, VmError> {
        if !owner.is_valid() {
            return Err(VmError::LeafOwnerMismatch);
        }
        if va & (PAGE_SIZE - 1) != 0 || !is_canonical_va(va) {
            return Err(VmError::NonCanonical);
        }
        let (leaf_table, leaf_slot, attachment_index) =
            self.prepare_leaf_slot(root, va, LeafOwner::Device(owner))?;
        Ok(PreparedDevicePageMap {
            root,
            va,
            leaf_table,
            leaf_slot,
            owner,
            writable,
            attachment_index,
        })
    }

    /// Resident/device 两个 domain 共用的无发布 leaf reservation。调用方已
    /// 分别校验 owner 语义；本函数只处理页表路径、location 唯一性与容量。
    fn prepare_leaf_slot(
        &mut self,
        root: TableRef,
        va: u64,
        owner: LeafOwner,
    ) -> Result<(usize, usize, usize), VmError> {
        if !owner.is_valid() || va & (PAGE_SIZE - 1) != 0 || !is_canonical_va(va) {
            return Err(VmError::Corrupt);
        }
        let root_index = self.page_index(root)?;
        // Resident and MMIO mutations must reject the reserved supervisor slot before
        // decoding a child or calculating capacity; the external subtree is never modified.
        self.verify_root_supervisor_entry(root_index)?;
        self.reject_supervisor_l2(va)?;
        let l2 = ((va >> 30) & 0x1ff) as usize;
        let mut required_tables = 0usize;
        let mid = match self.child_index(self.pages[root_index][l2])? {
            Some(mid) => {
                if self.leaf_attachment(root_index, l2)?.is_some() {
                    return Err(VmError::Corrupt);
                }
                Some(mid)
            }
            None => {
                if self.leaf_attachment(root_index, l2)?.is_some() {
                    return Err(VmError::Corrupt);
                }
                required_tables = 2;
                None
            }
        };
        if let Some(mid) = mid {
            let l1 = ((va >> 21) & 0x1ff) as usize;
            match self.child_index(self.pages[mid][l1])? {
                Some(leaf_table) => {
                    if self.leaf_attachment(mid, l1)?.is_some() {
                        return Err(VmError::Corrupt);
                    }
                    let l0 = ((va >> 12) & 0x1ff) as usize;
                    let leaf_entry = self.pages[leaf_table][l0];
                    if leaf_pte_is_live(leaf_entry)? {
                        if self.leaf_owner(leaf_table, l0)?.is_none() {
                            return Err(VmError::Corrupt);
                        }
                        return Err(VmError::AlreadyMapped);
                    }
                    if let Some((_, attachment)) = self.leaf_attachment(leaf_table, l0)? {
                        return if attachment.is_reserved() {
                            Err(VmError::AlreadyMapped)
                        } else {
                            Err(VmError::Corrupt)
                        };
                    }
                }
                None => {
                    if self.leaf_attachment(mid, l1)?.is_some() {
                        return Err(VmError::Corrupt);
                    }
                    required_tables = 1;
                }
            }
        }
        if self.free_pages() < required_tables {
            return Err(VmError::PoolExhausted);
        }
        let hint = self.leaf_attachment_hint;
        let _capacity_slot = self.leaf_attachments[hint..]
            .iter()
            .position(|entry| entry.is_empty())
            .map(|index| index + hint)
            .or_else(|| {
                self.leaf_attachments[..hint]
                    .iter()
                    .position(|entry| entry.is_empty())
            })
            .ok_or(VmError::AttachmentExhausted)?;
        // 所有普通失败已在 mutation 前完成。exclusive mutation gate 保证上面的
        // capacity proof 到这里不漂移；新建的空中间表由 abort 精确裁剪。
        let (leaf_table, leaf_slot) = self
            .walk_or_create(root, va)
            .expect("preflighted page-table capacity and path must remain stable");
        assert_eq!(self.pages[leaf_table][leaf_slot], 0);
        assert!(self
            .leaf_attachment(leaf_table, leaf_slot)
            .expect("preflighted leaf ledger must remain well-formed")
            .is_none());
        // Keep the original sparse bank and stable token slots. Location-directed placement
        // makes lookup proportional to collisions rather than the whole resident capacity.
        let bucket = Self::leaf_attachment_bucket(leaf_table, leaf_slot);
        let (distance, attachment_index) = (0..LEAF_ATTACHMENTS)
            .map(|distance| (distance, (bucket + distance) % LEAF_ATTACHMENTS))
            .find(|(_, index)| self.leaf_attachments[*index].is_empty())
            .expect("the same-gate capacity proof retained a vacant attachment slot");
        self.leaf_attachments[attachment_index] =
            LeafAttachment::reserve(owner, leaf_table, leaf_slot);
        self.leaf_attachment_hint = attachment_index + 1;
        self.leaf_probe_span = self.leaf_probe_span.max(distance + 1);
        Ok((leaf_table, leaf_slot, attachment_index))
    }

    /// InstallPrepared 提交：Prepared plan 已独占 exact path + ledger slot；提交
    /// 只把 Reserved 转 Live，并以 V 位作为最后的硬件发布点，不再分配资源。
    pub(crate) fn commit_prepared_map(&mut self, prepared: PreparedPageMap) {
        assert_eq!(
            self.pages[prepared.leaf_table][prepared.leaf_slot], 0,
            "prepared leaf must remain vacant"
        );
        let reserved = self.leaf_attachments[prepared.attachment_index];
        assert!(
            reserved.is_reserved()
                && (!reserved.is_retained() || reserved.is_resumed())
                && reserved.owner == LeafOwner::Resident(prepared.page.id)
                && reserved.matches(prepared.leaf_table, prepared.leaf_slot),
            "prepared leaf attachment reservation must remain exact"
        );
        // attachment 先写、V 位最后发布：硬件永远不会观察到缺少 owner 的 leaf。
        self.leaf_attachments[prepared.attachment_index] = reserved.publish();
        self.pages[prepared.leaf_table][prepared.leaf_slot] =
            ((prepared.page.gpa >> 12) << 10) | PTE_V | prepared.perms.pte_bits();
        // Invalid/negative translations may have been cached while this AddressSpace
        // was active. A newly valid PTE is not usable until the same exact-hart closure.
        self.shootdown(prepared.root, prepared.va, PAGE_SIZE);
        if prepared.perms.execute {
            self.sync_icache(prepared.root);
        }
    }

    /// 放弃尚未发布的 VM plan。retained 容量回到休眠；短预留释放原槽与空路径。
    /// 若清除了 parent PTE，shootdown 先于页表页复用。
    pub(crate) fn abort_prepared_map(&mut self, prepared: PreparedPageMap) {
        assert_eq!(self.pages[prepared.leaf_table][prepared.leaf_slot], 0);
        let reserved = self.leaf_attachments[prepared.attachment_index];
        assert!(
            reserved.is_reserved()
                && (!reserved.is_retained() || reserved.is_resumed())
                && reserved.owner == LeafOwner::Resident(prepared.page.id)
                && reserved.matches(prepared.leaf_table, prepared.leaf_slot),
            "aborted leaf attachment reservation must remain exact"
        );
        if reserved.is_retained() {
            self.leaf_attachments[prepared.attachment_index].location &=
                !LeafAttachment::RESUMED_BIT;
            return;
        }
        self.leaf_attachments[prepared.attachment_index] = LeafAttachment::EMPTY;
        self.prune_empty_path(prepared.root, prepared.va)
            .expect("prepared empty page-table path must remain well-formed");
    }

    /// HiveBase aperture 已提交且 [`ResolvedDevicePage`] 已完成 guest-address 校验后的
    /// 不可失败 VS 发布。owner ledger 先 Live，PTE V 位最后可见。
    pub(crate) fn commit_prepared_device_map(
        &mut self,
        prepared: PreparedDevicePageMap,
        page: ResolvedDevicePage,
    ) {
        assert_eq!(page.owner, prepared.owner);
        assert!(!self.gpa_is_in_page_pool(page.gpa));
        assert_eq!(self.pages[prepared.leaf_table][prepared.leaf_slot], 0);
        let reserved = self.leaf_attachments[prepared.attachment_index];
        assert!(
            reserved.is_reserved()
                && reserved.owner == LeafOwner::Device(prepared.owner)
                && reserved.matches(prepared.leaf_table, prepared.leaf_slot),
            "prepared device leaf reservation must remain exact"
        );
        self.leaf_attachments[prepared.attachment_index] = reserved.publish();
        let perms = PagePerms {
            read: true,
            write: prepared.writable,
            execute: false,
        };
        self.pages[prepared.leaf_table][prepared.leaf_slot] =
            ((page.gpa >> 12) << 10) | PTE_V | perms.pte_bits();
        self.shootdown(prepared.root, prepared.va, PAGE_SIZE);
    }

    pub(crate) fn abort_prepared_device_map(&mut self, prepared: PreparedDevicePageMap) {
        assert_eq!(self.pages[prepared.leaf_table][prepared.leaf_slot], 0);
        let reserved = self.leaf_attachments[prepared.attachment_index];
        assert!(
            reserved.is_reserved()
                && reserved.owner == LeafOwner::Device(prepared.owner)
                && reserved.matches(prepared.leaf_table, prepared.leaf_slot),
            "aborted device leaf reservation must remain exact"
        );
        self.leaf_attachments[prepared.attachment_index] = LeafAttachment::EMPTY;
        self.prune_empty_path(prepared.root, prepared.va)
            .expect("prepared device page-table path must remain well-formed");
    }

    /// host fixture convenience；production 不得凭 VA 合成 resident page。
    #[cfg(test)]
    pub fn map_4k(&mut self, root: TableRef, va: u64, perms: PagePerms) -> Result<(), VmError> {
        self.map_resident_4k(root, va, ResolvedResidentPage::for_test(va >> 12), perms)
    }

    /// 拆除一个 4KiB leaf，并在 shootdown 完成后归还其驻留页身份。调用方
    /// 只能在成功返回后释放 page ref/charge；未映射 = 结构化错误。
    pub fn unmap_4k(&mut self, root: TableRef, va: u64) -> Result<ResidentPageId, VmError> {
        let resident = self.query_resident(root, va)?.ok_or(VmError::NotMapped)?;
        let prepared = self.prepare_unmap_resident_4k(root, va, resident)?;
        Ok(self.commit_prepared_unmap(prepared))
    }

    /// 精确 resident leaf 撤销的唯一可失败阶段。它同时核对 root/VA/PTE/
    /// ResidentPageId/attachment slot，然后只将 ledger 状态转为 Retiring。
    /// 用户可见 PTE 仍然 live，因而整批 prepare 失败可以逐项 abort，不会留下
    /// 部分解映射。`expected` 禁止只凭 VA 撤销已换代的 resident 代际。
    pub(crate) fn prepare_unmap_resident_4k(
        &mut self,
        root: TableRef,
        va: u64,
        expected: ResidentPageId,
    ) -> Result<PreparedPageUnmap, VmError> {
        let (path, attachment_index) = self.validate_unmap_resident_4k(root, va, expected)?;
        let pte = self.pages[path.leaf_table][path.l0];
        let attachment = self.leaf_attachments[attachment_index];
        self.leaf_attachments[attachment_index] = attachment.retire();
        Ok(PreparedPageUnmap {
            root,
            va,
            path,
            resident: expected,
            pte,
            attachment_index,
        })
    }

    /// `prepare_unmap_resident_4k` 的完整只读校验。C4 anonymous leaf closure
    /// preflight 复用此处，不能通过 prepare/abort 模拟检查，因为那会改变
    /// attachment 的 Retiring 状态。
    fn validate_unmap_resident_4k(
        &self,
        root: TableRef,
        va: u64,
        expected: ResidentPageId,
    ) -> Result<(LeafPath, usize), VmError> {
        if !expected.is_valid() {
            return Err(VmError::InvalidResidentPage);
        }
        let path = self.locate_leaf_path(root, va)?;
        let pte = self.pages[path.leaf_table][path.l0];
        if !leaf_pte_is_live(pte)? {
            return Err(VmError::NotMapped);
        }
        let (attachment_index, attachment) = self
            .leaf_attachment(path.leaf_table, path.l0)?
            .ok_or(VmError::Corrupt)?;
        if attachment.is_reserved() || attachment.is_retiring() {
            return Err(VmError::Corrupt);
        }
        if attachment.owner != LeafOwner::Resident(expected) {
            return Err(VmError::LeafOwnerMismatch);
        }
        Ok((path, attachment_index))
    }

    /// 放弃尚未使 PTE 失效的撤销计划。exact PTE/owner/path 必须仍与
    /// prepare 时一致；不符合说明突破了 address-space mutation gate。
    pub(crate) fn abort_prepared_unmap(&mut self, prepared: PreparedPageUnmap) {
        assert_eq!(
            self.page_index(prepared.root),
            Ok(prepared.path.root),
            "prepared unmap root must remain exact"
        );
        assert_eq!(
            self.locate_leaf_path(prepared.root, prepared.va),
            Ok(prepared.path),
            "prepared unmap path must remain exact"
        );
        assert_eq!(
            self.pages[prepared.path.leaf_table][prepared.path.l0], prepared.pte,
            "aborted resident PTE must remain unchanged"
        );
        let retiring = self.leaf_attachments[prepared.attachment_index];
        assert!(
            retiring.is_retiring()
                && !retiring.is_reserved()
                && retiring.owner == LeafOwner::Resident(prepared.resident)
                && retiring.matches(prepared.path.leaf_table, prepared.path.l0),
            "aborted resident unmap must retain its exact attachment"
        );
        self.leaf_attachments[prepared.attachment_index] = retiring.resume();
    }

    /// 已预备 resident leaf 的无失败提交。所有结构化校验都已在
    /// prepare 完成；此处先撤 PTE/空 parent，完成 exact-hart shootdown，
    /// 最后才归还 attachment 与页表页。闭包失败按 kernel fail-stop 处理。
    pub(crate) fn commit_prepared_unmap(&mut self, prepared: PreparedPageUnmap) -> ResidentPageId {
        assert_eq!(
            self.page_index(prepared.root),
            Ok(prepared.path.root),
            "prepared unmap root must remain exact"
        );
        assert_eq!(
            self.locate_leaf_path(prepared.root, prepared.va),
            Ok(prepared.path),
            "prepared unmap path must remain exact"
        );
        assert_eq!(
            self.pages[prepared.path.leaf_table][prepared.path.l0], prepared.pte,
            "prepared resident PTE must remain exact"
        );
        let retiring = self.leaf_attachments[prepared.attachment_index];
        assert!(
            retiring.is_retiring()
                && !retiring.is_reserved()
                && retiring.owner == LeafOwner::Resident(prepared.resident)
                && retiring.matches(prepared.path.leaf_table, prepared.path.l0),
            "committed resident unmap must retain its exact attachment"
        );

        self.pages[prepared.path.leaf_table][prepared.path.l0] = 0;
        let free_leaf = self.table_is_empty(prepared.path.leaf_table)
            && !self
                .table_has_other_attachment(prepared.path.leaf_table, prepared.attachment_index)
                .expect("prepared leaf attachment ledger must remain well-formed");
        if free_leaf {
            self.pages[prepared.path.mid][prepared.path.l1] = 0;
        }
        let free_mid = free_leaf
            && self.table_is_empty(prepared.path.mid)
            && !self
                .table_has_leaf_attachment(prepared.path.mid)
                .expect("prepared intermediate attachment ledger must remain well-formed");
        if free_mid {
            self.pages[prepared.path.root][prepared.path.l2] = 0;
        }
        self.shootdown(prepared.root, prepared.va, PAGE_SIZE);
        self.leaf_attachments[prepared.attachment_index] = LeafAttachment::EMPTY;
        if free_leaf {
            self.free_page_storage(prepared.path.leaf_table)
                .expect("prepared empty leaf table must be releasable after shootdown");
        }
        if free_mid {
            self.free_page_storage(prepared.path.mid)
                .expect("prepared empty intermediate table must be releasable after shootdown");
        }
        prepared.resident
    }

    /// 设备撤销路径专用。普通 pager/unmap 无法拆除 device-only PTE；必须同时
    /// 匹配 exact Device attachment/mapping owner。
    pub(crate) fn unmap_device_4k(
        &mut self,
        root: TableRef,
        va: u64,
        expected: DevicePteOwner,
    ) -> Result<(), VmError> {
        self.unmap_leaf_owned(root, va, |owner| owner == LeafOwner::Device(expected))?;
        Ok(())
    }

    fn unmap_leaf_owned(
        &mut self,
        root: TableRef,
        va: u64,
        owner_matches: impl FnOnce(LeafOwner) -> bool,
    ) -> Result<LeafOwner, VmError> {
        let path = self.locate_leaf_path(root, va)?;
        if !leaf_pte_is_live(self.pages[path.leaf_table][path.l0])? {
            return Err(VmError::NotMapped);
        }
        let (attachment_index, owner) = self
            .leaf_owner(path.leaf_table, path.l0)?
            .ok_or(VmError::Corrupt)?;
        if self.leaf_attachments[attachment_index].is_retiring() {
            return Err(VmError::Corrupt);
        }
        if !owner_matches(owner) {
            return Err(VmError::LeafOwnerMismatch);
        }
        self.pages[path.leaf_table][path.l0] = 0;
        let free_leaf = self.table_is_empty(path.leaf_table)
            && !self.table_has_other_attachment(path.leaf_table, attachment_index)?;
        if free_leaf {
            self.pages[path.mid][path.l1] = 0;
        }
        let free_mid = free_leaf
            && self.table_is_empty(path.mid)
            && !self.table_has_leaf_attachment(path.mid)?;
        if free_mid {
            self.pages[path.root][path.l2] = 0;
        }
        // PTE 与所有可能指向空表的 parent 先失效，再 shootdown；之后才允许
        // 页表页/ResidentPage attachment 被复用。
        self.shootdown(root, va, PAGE_SIZE);
        self.leaf_attachments[attachment_index] = LeafAttachment::EMPTY;
        if free_leaf {
            self.free_page_storage(path.leaf_table)
                .expect("located empty leaf table must be releasable after shootdown");
        }
        if free_mid {
            self.free_page_storage(path.mid)
                .expect("located empty intermediate table must be releasable after shootdown");
        }
        Ok(owner)
    }

    /// 改写一个 4KiB leaf 的 R/W/X（帧身份不变）。ordinary 单页入口也复用
    /// prepare/commit primitive，不能保留绕过 Retiring reservation 的即时路径。
    pub fn protect_4k(&mut self, root: TableRef, va: u64, perms: PagePerms) -> Result<(), VmError> {
        let prepared = self.prepare_protect_resident_4k(root, va, None, perms)?;
        self.commit_prepared_protect(prepared);
        Ok(())
    }

    /// 权限变更的唯一可失败阶段。`expected=None` 供 lifecycle 已按 MappingRecord
    /// 锁定整条 mapping 的 ordinary protect 使用；跨 AddressSpace/Buffer composite
    /// 必须传 exact ResidentPageId，避免只凭 VA 改写错误 generation 的 leaf。
    pub(crate) fn prepare_protect_resident_4k(
        &mut self,
        root: TableRef,
        va: u64,
        expected: Option<ResidentPageId>,
        perms: PagePerms,
    ) -> Result<PreparedPageProtect, VmError> {
        if perms.write && perms.execute {
            return Err(VmError::WxForbidden);
        }
        if perms.is_empty() || (perms.write && !perms.read) {
            return Err(VmError::InvalidPerms);
        }
        let (table, slot) = self.locate_leaf(root, va)?;
        let entry = self.pages[table][slot];
        if !leaf_pte_is_live(entry)? {
            return Err(VmError::NotMapped);
        }
        let (attachment_index, resident) = match self.leaf_owner(table, slot)? {
            Some((index, LeafOwner::Resident(resident))) => (index, resident),
            Some((_, LeafOwner::Device(_))) => return Err(VmError::LeafOwnerMismatch),
            Some((_, LeafOwner::Empty)) | None => return Err(VmError::Corrupt),
        };
        if self.leaf_attachments[attachment_index].is_retiring() {
            return Err(VmError::Corrupt);
        }
        if expected.is_some_and(|expected| expected != resident) {
            return Err(VmError::LeafOwnerMismatch);
        }
        self.leaf_attachments[attachment_index] = self.leaf_attachments[attachment_index].retire();
        Ok(PreparedPageProtect {
            root,
            va,
            leaf_table: table,
            leaf_slot: slot,
            resident,
            old_pte: entry,
            new_perms: perms,
            attachment_index,
        })
    }

    /// effect-free prepare 的回滚。PTE 尚未变化，因此无需 shootdown。
    pub(crate) fn abort_prepared_protect(&mut self, prepared: PreparedPageProtect) {
        assert_eq!(
            self.pages[prepared.leaf_table][prepared.leaf_slot], prepared.old_pte,
            "aborted protect must still observe its exact original PTE"
        );
        let retiring = self.leaf_attachments[prepared.attachment_index];
        assert!(
            retiring.is_retiring()
                && retiring.owner == LeafOwner::Resident(prepared.resident)
                && retiring.matches(prepared.leaf_table, prepared.leaf_slot),
            "aborted protect must retain its exact resident attachment"
        );
        self.leaf_attachments[prepared.attachment_index] = retiring.resume();
    }

    /// 无失败提交：改写 PTE 后完成 exact resident-hart closure，最后才解除
    /// Retiring reservation。获得 X 权限还必须完成 I-cache closure。
    pub(crate) fn commit_prepared_protect(&mut self, prepared: PreparedPageProtect) {
        assert_eq!(
            self.pages[prepared.leaf_table][prepared.leaf_slot], prepared.old_pte,
            "prepared protect PTE drifted inside one mutation gate"
        );
        let retiring = self.leaf_attachments[prepared.attachment_index];
        assert!(
            retiring.is_retiring()
                && retiring.owner == LeafOwner::Resident(prepared.resident)
                && retiring.matches(prepared.leaf_table, prepared.leaf_slot),
            "prepared protect attachment drifted inside one mutation gate"
        );
        let gained_execute = prepared.new_perms.execute && prepared.old_pte & PTE_X == 0;
        self.pages[prepared.leaf_table][prepared.leaf_slot] =
            (prepared.old_pte & !PTE_PERM_MASK) | prepared.new_perms.pte_bits();
        self.shootdown(prepared.root, prepared.va, PAGE_SIZE);
        if gained_execute {
            self.sync_icache(prepared.root);
        }
        self.leaf_attachments[prepared.attachment_index] = retiring.resume();
    }

    /// 查询单页权限。返回 `Ok(None)` = 未映射（含未建立中间表）；
    /// ResidentPage/`gpa` 身份不外泄。
    pub fn query_perms(&self, root: TableRef, va: u64) -> Result<Option<PagePerms>, VmError> {
        let Some((table, slot)) = self.walk_read(root, va)? else {
            return Ok(None);
        };
        let entry = self.pages[table][slot];
        if !leaf_pte_is_live(entry)? {
            Ok(None)
        } else if self.leaf_owner(table, slot)?.is_none() {
            Err(VmError::Corrupt)
        } else {
            Ok(Some(perms_of(entry)))
        }
    }

    /// 查询 leaf 的内核驻留页 attachment；`gpa`/`hpa` 都不返回。
    pub fn query_resident(
        &self,
        root: TableRef,
        va: u64,
    ) -> Result<Option<ResidentPageId>, VmError> {
        let Some((table, slot)) = self.walk_read(root, va)? else {
            return Ok(None);
        };
        let entry = self.pages[table][slot];
        if !leaf_pte_is_live(entry)? {
            return Ok(None);
        }
        match self.leaf_owner(table, slot)? {
            Some((_, LeafOwner::Resident(owner))) => Ok(Some(owner)),
            Some((_, LeafOwner::Device(_))) => Err(VmError::LeafOwnerMismatch),
            Some((_, LeafOwner::Empty)) | None => Err(VmError::Corrupt),
        }
    }

    /// current-AddressSpace immediate uaccess 的单页联合查询。它必须在同一
    /// VM/lifecycle gate 中同时观察 U/R/W/X 与 exact ResidentPage owner；分开
    /// 查询后再拼接会给未来 SMP mutation 留出 TOCTOU 窗口。Device leaf、无 U
    /// leaf 与损坏的 attachment 都 fail closed，且不暴露任何物理地址。
    pub(crate) fn query_user_resident(
        &self,
        root: TableRef,
        va: u64,
    ) -> Result<Option<(PagePerms, ResidentPageId)>, VmError> {
        let Some((table, slot)) = self.walk_read(root, va)? else {
            return Ok(None);
        };
        let entry = self.pages[table][slot];
        if !leaf_pte_is_live(entry)? {
            return Ok(None);
        }
        if entry & PTE_U == 0 {
            return Err(VmError::InvalidPerms);
        }
        match self.leaf_owner(table, slot)? {
            Some((_, LeafOwner::Resident(owner))) => Ok(Some((perms_of(entry), owner))),
            Some((_, LeafOwner::Device(_))) => Err(VmError::LeafOwnerMismatch),
            Some((_, LeafOwner::Empty)) | None => Err(VmError::Corrupt),
        }
    }

    /// 查询 device-only leaf 的 exact owner。普通 pager 查询不能把设备页
    /// 解释成 ResidentPage；设备撤销 preflight 也不能只凭 VA 猜测归属。
    pub(crate) fn query_device_owner(
        &self,
        root: TableRef,
        va: u64,
    ) -> Result<Option<DevicePteOwner>, VmError> {
        let Some((table, slot)) = self.walk_read(root, va)? else {
            return Ok(None);
        };
        let entry = self.pages[table][slot];
        if !leaf_pte_is_live(entry)? {
            return Ok(None);
        }
        match self.leaf_owner(table, slot)? {
            Some((_, LeafOwner::Device(owner))) => Ok(Some(owner)),
            Some((_, LeafOwner::Resident(_))) => Err(VmError::LeafOwnerMismatch),
            Some((_, LeafOwner::Empty)) | None => Err(VmError::Corrupt),
        }
    }

    /// 遍历全部 4KiB leaf（VA + 权限）。L1/L2 出现 leaf（huge leaf）或页树
    /// 不一致时结构化失败，不产出部分结果。
    pub fn for_each_4k_leaf(
        &self,
        root: TableRef,
        visit: &mut impl FnMut(u64, PagePerms) -> Result<(), VmError>,
    ) -> Result<(), VmError> {
        self.for_each_4k_leaf_owned(root, &mut |va, perms, _| visit(va, perms))
    }

    /// 遍历 leaf 与 exact ResidentPage attachment（仍不暴露 `gpa`/`hpa`）。
    pub fn for_each_4k_leaf_resident(
        &self,
        root: TableRef,
        visit: &mut impl FnMut(u64, PagePerms, ResidentPageId) -> Result<(), VmError>,
    ) -> Result<(), VmError> {
        self.for_each_4k_leaf_owned(root, &mut |va, perms, owner| match owner {
            LeafOwner::Resident(resident) => visit(va, perms, resident),
            LeafOwner::Device(_) => Err(VmError::LeafOwnerMismatch),
            LeafOwner::Empty => Err(VmError::Corrupt),
        })
    }

    /// Visit Resident attachments in a root that may also contain Device leaves.
    /// Global RP reverse-closure scans need every Resident alias in every root; a
    /// typed Device owner is outside that RP set. Keep the strict all-Resident
    /// iterator above for target-root teardown and preserve all tree/owner checks.
    pub(crate) fn for_each_4k_resident_leaf(
        &self,
        root: TableRef,
        visit: &mut impl FnMut(u64, PagePerms, ResidentPageId) -> Result<(), VmError>,
    ) -> Result<(), VmError> {
        self.for_each_4k_leaf_owned(root, &mut |va, perms, owner| match owner {
            LeafOwner::Resident(resident) => visit(va, perms, resident),
            LeafOwner::Device(_) => Ok(()),
            LeafOwner::Empty => Err(VmError::Corrupt),
        })
    }

    fn for_each_4k_leaf_owned(
        &self,
        root: TableRef,
        visit: &mut impl FnMut(u64, PagePerms, LeafOwner) -> Result<(), VmError>,
    ) -> Result<(), VmError> {
        let root_index = self.page_index(root)?;
        self.verify_root_supervisor_entry(root_index)?;
        for l2 in 0..PT_ENTRIES {
            if self
                .supervisor_branch
                .as_ref()
                .is_some_and(|seal| seal.l2_slot() == l2)
            {
                continue;
            }
            let entry2 = self.pages[root_index][l2];
            if entry2 & PTE_V == 0 {
                if entry2 != 0 {
                    return Err(VmError::Corrupt);
                }
                continue;
            }
            if entry2 & PTE_PERM_MASK != 0 {
                return Err(VmError::HugeLeaf);
            }
            let mid = self.live_child(entry2)?;
            for l1 in 0..PT_ENTRIES {
                let entry1 = self.pages[mid][l1];
                if entry1 & PTE_V == 0 {
                    if entry1 != 0 {
                        return Err(VmError::Corrupt);
                    }
                    continue;
                }
                if entry1 & PTE_PERM_MASK != 0 {
                    return Err(VmError::HugeLeaf);
                }
                let leaf_table = self.live_child(entry1)?;
                for l0 in 0..PT_ENTRIES {
                    let entry0 = self.pages[leaf_table][l0];
                    if !leaf_pte_is_live(entry0)? {
                        continue;
                    }
                    let owner = self
                        .leaf_owner(leaf_table, l0)?
                        .map(|(_, owner)| owner)
                        .ok_or(VmError::Corrupt)?;
                    visit(leaf_va(l2, l1, l0), perms_of(entry0), owner)?;
                }
            }
        }
        Ok(())
    }

    /// D90 bounded drain helper：返回地址序最前的 leaf。调用方先全树 preflight，
    /// 再反复 unmap；每次 unmap 的 shootdown 完成后才归还 ResidentPageId。
    pub fn first_4k_leaf(&self, root: TableRef) -> Result<Option<(u64, ResidentPageId)>, VmError> {
        let mut found = None;
        self.for_each_4k_leaf_resident(root, &mut |va, _, resident| {
            if found.is_none() {
                found = Some((va, resident));
            }
            Ok(())
        })?;
        Ok(found)
    }

    /// 页池根的 workspace `gpa`（C2-B VS `satp` 绑定）。当前 SoS
    /// kernel `gva`→`gpa` 是恒等的，因而结构内页池地址的数值就是 `gpa`；
    /// workspace B 的 G-stage 可再把它平移到另一 `hpa`。这里绝不把
    /// kernel pointer 当作 `hpa`，结果只用于 VS PTE/`satp`。
    pub fn root_gpa(&self, root: TableRef) -> Result<usize, VmError> {
        let index = self.page_index(root)?;
        usize::try_from(self.table_gpa(index)?).map_err(|_| VmError::Overflow)
    }

    /// A sealed root must carry the exact adopted bootstrap entry before publication or a
    /// scheduler hardware edge.
    pub(crate) fn verify_supervisor_branch_for_root(&self, root: TableRef) -> Result<(), VmError> {
        self.verify_root_supervisor_entry(self.page_index(root)?)
    }

    /// Verify a kernel-private range in the adopted external supervisor subtree. Ordinary
    /// AddressSpace mappings are intentionally not searched here: formal trap state and stacks
    /// must remain in the one sealed branch and must never become ordinary user leaves.
    pub(crate) fn verify_formal_supervisor_range(
        &self,
        root: TableRef,
        start: u64,
        bytes: u64,
        read: bool,
        write: bool,
        execute: bool,
    ) -> Result<(), VmError> {
        self.verify_root_supervisor_entry(self.page_index(root)?)?;
        let seal = self.supervisor_branch.as_ref().ok_or(VmError::Corrupt)?;
        // The adopted branch is kernel-owned; verify the actual requested permissions.
        if seal.verify_range(start, bytes, read, write, execute) {
            Ok(())
        } else {
            Err(VmError::Corrupt)
        }
    }

    /// 分配一个当前未被任何 AddressSpace 持有的 ASID（1..=65535）。数值扫描
    /// 可以回绕，但 sparse live ledger 不会被覆盖；并发 live ceiling 或完整命名
    /// 空间任一耗尽时都结构化失败。
    pub fn alloc_asid(&mut self, root: TableRef) -> Result<u16, VmError> {
        let root_index = self.page_index(root)?;
        self.verify_root_supervisor_entry(root_index)?;
        if self
            .asid_bindings
            .iter()
            .any(|binding| binding.root == Some(root))
        {
            return Err(VmError::Corrupt);
        }
        let ledger_slot = self
            .asid_bindings
            .iter()
            .position(|binding| binding.asid == 0)
            .ok_or(VmError::AsidExhausted)?;
        let mut candidate = self.next_asid_hint.max(1);
        for _ in 0..u16::MAX {
            if self.asid_live_slot(candidate)?.is_none() {
                self.asid_bindings[ledger_slot] = AsidBinding {
                    asid: candidate,
                    root: Some(root),
                    active_harts: 0,
                    resident_harts: 0,
                };
                self.next_asid_hint = if candidate == u16::MAX {
                    1
                } else {
                    candidate + 1
                };
                return Ok(candidate);
            }
            candidate = if candidate == u16::MAX {
                1
            } else {
                candidate + 1
            };
        }
        Err(VmError::AsidExhausted)
    }

    /// AddressSpace 根已拆除后释放 ASID。free_root 已完成 exact-hart 全量
    /// shootdown；这里仅在 root 确实不可复用、active/resident 都为零时清 binding。
    pub fn release_asid(&mut self, asid: u16) -> Result<(), VmError> {
        let ledger_slot = self.asid_live_slot(asid)?.ok_or(VmError::Corrupt)?;
        let binding = self.asid_bindings[ledger_slot];
        let root = binding.root.ok_or(VmError::Corrupt)?;
        if binding.active_harts != 0 || binding.resident_harts != 0 {
            return Err(VmError::AddressSpaceActive);
        }
        let root_index = root.index as usize;
        if root_index >= POOL_PAGES || self.meta[root_index].allocated {
            return Err(VmError::Corrupt);
        }
        self.asid_bindings[ledger_slot] = AsidBinding::EMPTY;
        self.next_asid_hint = asid;
        Ok(())
    }

    pub fn preflight_release_asid(&self, asid: u16) -> Result<(), VmError> {
        let slot = self.asid_live_slot(asid)?.ok_or(VmError::Corrupt)?;
        if self.asid_bindings[slot].active_harts != 0 {
            Err(VmError::AddressSpaceActive)
        } else {
            Ok(())
        }
    }

    /// host 测试：强制 ASID 计数位置（验证回绕跳过 0）。
    #[cfg(test)]
    pub fn set_next_asid_for_test(&mut self, next: u16) {
        self.next_asid_hint = next.max(1);
    }

    /// host 测试：读取 L2/L1 表项原文（huge leaf 负向断言用）。
    #[cfg(test)]
    pub fn table_entries_for_test(&self, root: TableRef, va: u64) -> (u64, u64) {
        let root_index = self.page_index(root).expect("root must be live");
        let l2 = ((va >> 30) & 0x1FF) as usize;
        let entry2 = self.pages[root_index][l2];
        let mid = self.live_child(entry2).expect("L1 table must exist");
        let l1 = ((va >> 21) & 0x1FF) as usize;
        (entry2, self.pages[mid][l1])
    }

    fn alloc_page(&mut self) -> Result<TableRef, VmError> {
        for index in 0..POOL_PAGES {
            if self.page_is_allocatable(index) {
                let generation = self.meta[index].generation + 1;
                self.meta[index] = PoolPageMeta {
                    generation,
                    allocated: true,
                };
                // 分配即清零：释放页可能残留旧表项。
                self.pages[index] = [0; PT_ENTRIES];
                assert!(
                    !self
                        .table_has_leaf_attachment(index)
                        .expect("vacant page-table attachment ledger must be well-formed"),
                    "vacant page-table page must not retain a leaf attachment"
                );
                return Ok(TableRef {
                    index: index as u16,
                    generation,
                });
            }
        }
        Err(VmError::PoolExhausted)
    }

    fn page_is_allocatable(&self, index: usize) -> bool {
        index < POOL_PAGES
            && !self.meta[index].allocated
            && self.meta[index].generation != u32::MAX
            && index <= u16::MAX as usize
            && self.table_gpa(index).is_ok()
    }

    /// 校验句柄并返回页池 index（generation 失配 = StaleTable，防 ABA）。
    fn page_index(&self, table: TableRef) -> Result<usize, VmError> {
        let index = table.index as usize;
        if index >= POOL_PAGES {
            return Err(VmError::StaleTable);
        }
        match self.meta[index] {
            PoolPageMeta {
                generation,
                allocated: true,
            } if generation == table.generation => Ok(index),
            _ => Err(VmError::StaleTable),
        }
    }

    /// The adopted subtree is owned by this kernel incarnation and has no runtime writer.
    /// Check each root's copied entry without rehashing the same kernel-owned backing.
    fn verify_root_supervisor_entry(&self, root_index: usize) -> Result<(), VmError> {
        if let Some(seal) = &self.supervisor_branch {
            if root_index >= POOL_PAGES
                || self.pages[root_index][seal.l2_slot()] != seal.root_entry()
            {
                return Err(VmError::Corrupt);
            }
        }
        Ok(())
    }

    fn reject_supervisor_l2(&self, va: u64) -> Result<(), VmError> {
        let l2 = ((va >> 30) & 0x1ff) as usize;
        if self
            .supervisor_branch
            .as_ref()
            .is_some_and(|seal| seal.l2_slot() == l2)
        {
            return Err(VmError::ReservedSupervisorRange);
        }
        Ok(())
    }

    /// 非 leaf 中间表项指向的子表页池 index；V=0 返回 None。
    fn child_index(&self, entry: u64) -> Result<Option<usize>, VmError> {
        if entry & PTE_V == 0 {
            return if entry == 0 {
                Ok(None)
            } else {
                Err(VmError::Corrupt)
            };
        }
        if entry & PTE_PERM_MASK != 0 {
            return Err(VmError::HugeLeaf);
        }
        Ok(Some(self.live_child(entry)?))
    }

    /// 非 leaf 表项指向且当前存活的子表 index（越界/未分配 = Corrupt）。
    fn live_child(&self, entry: u64) -> Result<usize, VmError> {
        let gpa = (entry >> 10)
            .checked_mul(PAGE_SIZE)
            .ok_or(VmError::Corrupt)?;
        let offset = gpa
            .checked_sub(self.page_pool_gpa_base)
            .ok_or(VmError::Corrupt)?;
        if offset & (PAGE_SIZE - 1) != 0 {
            return Err(VmError::Corrupt);
        }
        let child = usize::try_from(offset / PAGE_SIZE).map_err(|_| VmError::Corrupt)?;
        if child >= POOL_PAGES || !self.meta[child].allocated || self.table_gpa(child)? != gpa {
            return Err(VmError::Corrupt);
        }
        Ok(child)
    }

    /// 只读下降到 L0 表；任一级未建立返回 None（= 未映射）。
    fn walk_read(&self, root: TableRef, va: u64) -> Result<Option<(usize, usize)>, VmError> {
        if va & (PAGE_SIZE - 1) != 0 || !is_canonical_va(va) {
            return Err(VmError::NonCanonical);
        }
        let root_index = self.page_index(root)?;
        // User walks check the root's copied entry and local user path. They never enter
        // the exclusively kernel-owned supervisor subtree.
        self.verify_root_supervisor_entry(root_index)?;
        self.reject_supervisor_l2(va)?;
        let l2 = ((va >> 30) & 0x1FF) as usize;
        let Some(mid) = self.child_index(self.pages[root_index][l2])? else {
            return Ok(None);
        };
        let l1 = ((va >> 21) & 0x1FF) as usize;
        let Some(leaf_table) = self.child_index(self.pages[mid][l1])? else {
            return Ok(None);
        };
        let l0 = ((va >> 12) & 0x1FF) as usize;
        Ok(Some((leaf_table, l0)))
    }

    /// 定位 leaf 槽（L0 表 index + 槽位）。
    fn locate_leaf(&self, root: TableRef, va: u64) -> Result<(usize, usize), VmError> {
        self.walk_read(root, va)?.ok_or(VmError::NotMapped)
    }

    fn locate_leaf_path(&self, root: TableRef, va: u64) -> Result<LeafPath, VmError> {
        if va & (PAGE_SIZE - 1) != 0 || !is_canonical_va(va) {
            return Err(VmError::NonCanonical);
        }
        let root = self.page_index(root)?;
        // Prepared commit/abort retains exact local path checks inside the mutation gate.
        self.verify_root_supervisor_entry(root)?;
        self.reject_supervisor_l2(va)?;
        let l2 = ((va >> 30) & 0x1FF) as usize;
        let mid = self
            .child_index(self.pages[root][l2])?
            .ok_or(VmError::NotMapped)?;
        let l1 = ((va >> 21) & 0x1FF) as usize;
        let leaf_table = self
            .child_index(self.pages[mid][l1])?
            .ok_or(VmError::NotMapped)?;
        let l0 = ((va >> 12) & 0x1FF) as usize;
        Ok(LeafPath {
            root,
            l2,
            mid,
            l1,
            leaf_table,
            l0,
        })
    }

    /// prepare-abort 后裁剪 exact 空路径。若同一表中还有其它 live/reserved
    /// attachment 或 PTE，保持路径不动；只有真正清除了 parent PTE 才执行
    /// shootdown，并在其后复用页表页。
    fn prune_empty_path(&mut self, root: TableRef, va: u64) -> Result<(), VmError> {
        let path = self.locate_leaf_path(root, va)?;
        if self.pages[path.leaf_table][path.l0] != 0 {
            return Err(VmError::Corrupt);
        }
        let free_leaf = self.table_is_empty(path.leaf_table)
            && !self.table_has_leaf_attachment(path.leaf_table)?;
        if !free_leaf {
            return Ok(());
        }
        self.pages[path.mid][path.l1] = 0;
        let free_mid =
            self.table_is_empty(path.mid) && !self.table_has_leaf_attachment(path.mid)?;
        if free_mid {
            self.pages[path.root][path.l2] = 0;
        }
        self.shootdown(root, 0, 0);
        self.free_page_storage(path.leaf_table)?;
        if free_mid {
            self.free_page_storage(path.mid)?;
        }
        Ok(())
    }

    /// 下降到 L0 表，缺表则从页池分配中间表并挂接（非 leaf 编码见模块文档）。
    fn walk_or_create(&mut self, root: TableRef, va: u64) -> Result<(usize, usize), VmError> {
        if va & (PAGE_SIZE - 1) != 0 || !is_canonical_va(va) {
            return Err(VmError::NonCanonical);
        }
        let root_index = self.page_index(root)?;
        // The external supervisor branch cannot be entered or changed by this walk.
        self.verify_root_supervisor_entry(root_index)?;
        self.reject_supervisor_l2(va)?;
        let l2 = ((va >> 30) & 0x1FF) as usize;
        let (mid, created_mid) = self.child_or_create(root_index, l2)?;
        let l1 = ((va >> 21) & 0x1FF) as usize;
        let leaf_table = match self.child_or_create(mid, l1) {
            Ok((table, _)) => table,
            Err(error) => {
                if created_mid {
                    self.pages[root_index][l2] = 0;
                    self.free_page_storage(mid)
                        .expect("fresh unattached page table must be releasable");
                }
                return Err(error);
            }
        };
        let l0 = ((va >> 12) & 0x1FF) as usize;
        Ok((leaf_table, l0))
    }

    /// 表项为空时分配子表；表项为 leaf 时返回 HugeLeaf（本 primitive 在
    /// L1/L2 永不安装 leaf）。
    fn child_or_create(&mut self, table: usize, slot: usize) -> Result<(usize, bool), VmError> {
        let entry = self.pages[table][slot];
        if entry == 0 {
            let fresh = self.alloc_page()?;
            let child = fresh.index as usize;
            let gpa = self.table_gpa(child)?;
            self.pages[table][slot] = ((gpa >> 12) << 10) | PTE_V;
            return Ok((child, true));
        }
        if entry & PTE_V == 0 {
            return Err(VmError::Corrupt);
        }
        if entry & PTE_PERM_MASK != 0 {
            return Err(VmError::HugeLeaf);
        }
        self.live_child(entry).map(|child| (child, false))
    }

    /// 预检整棵树不含 leaf，保证 `free_table` 不会中途发现 page attachment
    /// 后留下半释放状态。队列按发现顺序保存父表在子表之前，因此反向遍历
    /// 可以在 shootdown 前完成全部本地断链，而不依赖递归深度。
    fn verify_tree_has_no_leaves(
        &self,
        root: TableRef,
        tables: &mut [usize; POOL_PAGES],
    ) -> Result<usize, VmError> {
        let table_count = self.verify_local_table_topology(root, false, tables)?;
        for table in tables[..table_count].iter().copied() {
            // A leftover reservation or attachment must not be released with an empty table.
            for attachment in self.leaf_attachments.iter().copied() {
                self.validate_leaf_attachment(attachment)?;
                if !attachment.is_empty() && attachment.table() == table {
                    return if attachment.is_reserved() {
                        Err(VmError::Corrupt)
                    } else {
                        Err(VmError::LeafAttached)
                    };
                }
            }
        }
        Ok(table_count)
    }

    /// Verify that the local Sv39 tables form one exclusive three-level tree. The bounded
    /// traversal is also the free_root release order; external supervisor backing is not local.
    fn verify_local_table_topology(
        &self,
        root_ref: TableRef,
        allow_leaves: bool,
        tables: &mut [usize; POOL_PAGES],
    ) -> Result<usize, VmError> {
        let root = self.page_index(root_ref)?;
        let mut seen = [false; POOL_PAGES];
        let mut depths = [0u8; POOL_PAGES];
        tables[0] = root;
        seen[root] = true;
        let mut count = 1;
        let mut cursor = 0;
        while cursor < count {
            let table = tables[cursor];
            let depth = depths[table];
            cursor += 1;
            for slot in 0..PT_ENTRIES {
                if table == root
                    && self
                        .supervisor_branch
                        .as_ref()
                        .is_some_and(|seal| seal.l2_slot() == slot)
                {
                    continue;
                }
                let entry = self.pages[table][slot];
                if entry & PTE_V == 0 {
                    if entry != 0 {
                        return Err(VmError::Corrupt);
                    }
                    continue;
                }
                if entry & PTE_PERM_MASK != 0 {
                    if depth != 2 {
                        return Err(VmError::HugeLeaf);
                    }
                    leaf_pte_is_live(entry)?;
                    if !allow_leaves {
                        return Err(VmError::LeafAttached);
                    }
                    continue;
                }
                if depth == 2 {
                    return Err(VmError::Corrupt);
                }
                let child = self.live_child(entry)?;
                if seen[child] || count == POOL_PAGES {
                    return Err(VmError::Corrupt);
                }
                seen[child] = true;
                depths[child] = depth + 1;
                tables[count] = child;
                count += 1;
            }
        }
        // An ASID root is an owner edge, not a PTE edge. A child in this tree cannot also
        // remain the exact root of another AddressSpace, even if that peer is inactive.
        for binding in self.asid_bindings.iter().copied() {
            if let Some(bound_root) = binding.root {
                let index = bound_root.index as usize;
                if index < POOL_PAGES && seen[index] && bound_root != root_ref {
                    return Err(VmError::Corrupt);
                }
            }
        }
        // A table in this tree may not also be reached from another allocated local table,
        // including an inactive root or an otherwise orphaned allocated page.
        for parent in 0..POOL_PAGES {
            if !self.meta[parent].allocated || seen[parent] {
                continue;
            }
            for (slot, entry) in self.pages[parent].iter().copied().enumerate() {
                if self
                    .supervisor_branch
                    .as_ref()
                    .is_some_and(|seal| slot == seal.l2_slot() && entry == seal.root_entry())
                    || entry & PTE_V == 0
                    || entry & PTE_PERM_MASK != 0
                {
                    continue;
                }
                if seen[self.live_child(entry)?] {
                    return Err(VmError::Corrupt);
                }
            }
        }
        Ok(count)
    }

    fn free_page_storage(&mut self, table: usize) -> Result<(), VmError> {
        if table >= POOL_PAGES || !self.meta[table].allocated {
            return Err(VmError::Corrupt);
        }
        if !self.table_is_empty(table) || self.table_has_leaf_attachment(table)? {
            return Err(VmError::Corrupt);
        }
        let generation = self.meta[table].generation;
        self.meta[table] = PoolPageMeta {
            generation,
            allocated: false,
        };
        Ok(())
    }

    fn table_is_empty(&self, table: usize) -> bool {
        self.pages[table].iter().all(|entry| *entry == 0)
    }

    fn validate_leaf_attachment(&self, attachment: LeafAttachment) -> Result<(), VmError> {
        if attachment.is_empty() {
            return Ok(());
        }
        if !attachment.owner.is_valid()
            || attachment.location == LeafAttachment::EMPTY_LOCATION
            || (attachment.is_reserved() && attachment.is_retiring())
            || (attachment.is_resumed() && !attachment.is_retained())
            || (attachment.is_retained()
                && (!attachment.is_reserved()
                    || !matches!(attachment.owner, LeafOwner::Resident(_))))
            || attachment.table() >= POOL_PAGES
            || attachment.slot() >= PT_ENTRIES
        {
            Err(VmError::Corrupt)
        } else {
            Ok(())
        }
    }

    fn leaf_attachment_bucket(table: usize, slot: usize) -> usize {
        let mixed = u64::from(LeafAttachment::location(table, slot))
            .wrapping_mul(0x9e37_79b9_7f4a_7c15);
        ((mixed ^ (mixed >> 32)) % LEAF_ATTACHMENTS as u64) as usize
    }

    /// Return the exact location's live/reserved record. Deletion leaves the probe span
    /// intact, so lookup crosses holes and still rejects duplicate matching records.
    fn leaf_attachment(
        &self,
        table: usize,
        slot: usize,
    ) -> Result<Option<(usize, LeafAttachment)>, VmError> {
        if self.leaf_probe_span == 0 { return Ok(None); }
        let bucket = Self::leaf_attachment_bucket(table, slot);
        let mut found = None;
        for distance in 0..self.leaf_probe_span {
            let index = (bucket + distance) % LEAF_ATTACHMENTS;
            let attachment = self.leaf_attachments[index];
            if attachment.matches(table, slot) {
                self.validate_leaf_attachment(attachment)?;
                if attachment.is_empty() {
                    continue;
                }
                if found.is_some() {
                    return Err(VmError::Corrupt);
                }
                found = Some((index, attachment));
            }
        }
        Ok(found)
    }

    fn leaf_owner(&self, table: usize, slot: usize) -> Result<Option<(usize, LeafOwner)>, VmError> {
        match self.leaf_attachment(table, slot)? {
            Some((_, attachment)) if attachment.is_reserved() => Err(VmError::Corrupt),
            Some((index, attachment)) => Ok(Some((index, attachment.owner))),
            None => Ok(None),
        }
    }

    fn table_has_leaf_attachment(&self, table: usize) -> Result<bool, VmError> {
        for attachment in self.leaf_attachments.iter().copied() {
            if attachment.table() == table && !attachment.is_empty() {
                self.validate_leaf_attachment(attachment)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn table_has_other_attachment(&self, table: usize, excluded: usize) -> Result<bool, VmError> {
        for (index, attachment) in self.leaf_attachments.iter().copied().enumerate() {
            if index != excluded && attachment.table() == table && !attachment.is_empty() {
                self.validate_leaf_attachment(attachment)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn table_gpa(&self, index: usize) -> Result<u64, VmError> {
        if index >= POOL_PAGES {
            return Err(VmError::Corrupt);
        }
        let offset = (index as u64)
            .checked_mul(PAGE_SIZE)
            .ok_or(VmError::Overflow)?;
        let gpa = self
            .page_pool_gpa_base
            .checked_add(offset)
            .ok_or(VmError::Overflow)?;
        if gpa & (PAGE_SIZE - 1) != 0 || (gpa >> 12) > MAX_PPN {
            return Err(VmError::Overflow);
        }
        Ok(gpa)
    }

    fn resident_page_is_valid(&self, page: ResolvedResidentPage) -> bool {
        if !page.id.is_valid()
            || page.gpa == 0
            || page.gpa & (PAGE_SIZE - 1) != 0
            || (page.gpa >> 12) > MAX_PPN
        {
            return false;
        }
        !self.gpa_is_in_page_pool(page.gpa)
    }

    fn gpa_is_in_page_pool(&self, gpa: u64) -> bool {
        let Some(pool_size) = (POOL_PAGES as u64).checked_mul(PAGE_SIZE) else {
            return true;
        };
        let Some(pool_end) = self.page_pool_gpa_base.checked_add(pool_size) else {
            return true;
        };
        self.page_pool_gpa_base <= gpa && gpa < pool_end
    }

    pub(crate) fn resolve_device_page(
        &self,
        owner: DevicePteOwner,
        gpa: u64,
    ) -> Result<ResolvedDevicePage, VmError> {
        let page = ResolvedDevicePage::new(owner, gpa).ok_or(VmError::InvalidResidentPage)?;
        if self.gpa_is_in_page_pool(gpa) {
            Err(VmError::InvalidResidentPage)
        } else {
            Ok(page)
        }
    }

    fn asid_live_slot(&self, asid: u16) -> Result<Option<usize>, VmError> {
        if asid == 0 {
            return Ok(None);
        }
        let mut found = None;
        for (index, binding) in self.asid_bindings.iter().copied().enumerate() {
            if binding.asid == asid {
                if found.is_some() {
                    return Err(VmError::Corrupt);
                }
                if binding.root.is_none() {
                    return Err(VmError::Corrupt);
                }
                found = Some(index);
            } else if binding.asid == 0
                && (binding.root.is_some()
                    || binding.active_harts != 0
                    || binding.resident_harts != 0)
            {
                return Err(VmError::Corrupt);
            }
        }
        Ok(found)
    }

    fn asid_slot_for_root(&self, root: TableRef) -> Result<Option<usize>, VmError> {
        let mut found = None;
        for (index, binding) in self.asid_bindings.iter().copied().enumerate() {
            if binding.root == Some(root) {
                if binding.asid == 0 || found.is_some() {
                    return Err(VmError::Corrupt);
                }
                found = Some(index);
            }
        }
        Ok(found)
    }

    fn count_and_hash_detachable_root_leaves(
        &self,
        root: TableRef,
        root_index: usize,
        asid: u16,
        target_harts: u64,
    ) -> Result<(u32, [u8; 32]), VmError> {
        self.verify_root_supervisor_entry(root_index)?;
        let mut tables = [usize::MAX; POOL_PAGES];
        self.verify_local_table_topology(root, true, &mut tables)?;
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS Vm PreparedResidentRootDetach v1\0");
        hasher.update(&(root_index as u64).to_le_bytes());
        hasher.update(&root.generation.to_le_bytes());
        hasher.update(&asid.to_le_bytes());
        hasher.update(&target_harts.to_le_bytes());
        let mut leaf_count = 0u32;
        for l2 in 0..PT_ENTRIES {
            if self
                .supervisor_branch
                .as_ref()
                .is_some_and(|seal| seal.l2_slot() == l2)
            {
                continue;
            }
            let entry2 = self.pages[root_index][l2];
            if entry2 & PTE_V == 0 {
                if entry2 != 0 {
                    return Err(VmError::Corrupt);
                }
                continue;
            }
            if entry2 & PTE_PERM_MASK != 0 {
                return Err(VmError::HugeLeaf);
            }
            let mid = self.live_child(entry2)?;
            for l1 in 0..PT_ENTRIES {
                let entry1 = self.pages[mid][l1];
                if entry1 & PTE_V == 0 {
                    if entry1 != 0 {
                        return Err(VmError::Corrupt);
                    }
                    continue;
                }
                if entry1 & PTE_PERM_MASK != 0 {
                    return Err(VmError::HugeLeaf);
                }
                let leaf_table = self.live_child(entry1)?;
                for l0 in 0..PT_ENTRIES {
                    let entry0 = self.pages[leaf_table][l0];
                    let live = leaf_pte_is_live(entry0)?;
                    if !live {
                        // The reverse ledger walk below rejects every reachable attachment
                        // without a live PTE, including hidden reservations. Only live PTEs
                        // need the forward lookup for a missing or duplicate attachment.
                        continue;
                    }
                    let attachment = self.leaf_attachment(leaf_table, l0)?;
                    match (live, attachment) {
                        (false, None) => continue,
                        (true, Some((_, attachment)))
                            if !attachment.is_reserved() && !attachment.is_retiring() =>
                        {
                            let LeafOwner::Resident(resident) = attachment.owner else {
                                return Err(VmError::LeafOwnerMismatch);
                            };
                            leaf_count = leaf_count.checked_add(1).ok_or(VmError::Overflow)?;
                            let gva = leaf_va(l2, l1, l0);
                            let perms = perms_of(entry0);
                            hasher.update(&gva.to_le_bytes());
                            hasher.update(&[
                                perms.read as u8,
                                perms.write as u8,
                                perms.execute as u8,
                            ]);
                            hasher.update(&resident.slot.to_le_bytes());
                            hasher.update(&resident.generation.to_le_bytes());
                        }
                        (true, Some(_)) | (false, Some(_)) | (true, None) => {
                            return Err(VmError::Corrupt);
                        }
                    }
                }
            }
        }
        for attachment in self.leaf_attachments.iter().copied() {
            self.validate_leaf_attachment(attachment)?;
            if attachment.is_empty() {
                continue;
            }
            let (reachable, leaf_table) =
                self.table_membership_in_root(root_index, attachment.table())?;
            if !reachable {
                continue;
            }
            if !leaf_table
                || attachment.is_reserved()
                || attachment.is_retiring()
                || !matches!(attachment.owner, LeafOwner::Resident(_))
                || !leaf_pte_is_live(self.pages[attachment.table()][attachment.slot()])?
            {
                return Err(VmError::Corrupt);
            }
        }
        Ok((leaf_count, *hasher.finalize().as_bytes()))
    }

    /// Return whether `target` is reachable from this exact Sv39 root and, when it is,
    /// whether it is reached at the L0-table level where leaf attachments are legal.
    /// The walk is structurally bounded by Sv39's fixed depth and needs no pool-sized journal.
    /// Its sole caller, `count_and_hash_detachable_root_leaves`, verifies the supervisor
    /// branch once before the complete read-only walk. No callback or mutation occurs between
    /// that check and these membership queries; commit repeats the complete preflight.
    fn table_membership_in_root(
        &self,
        root_index: usize,
        target: usize,
    ) -> Result<(bool, bool), VmError> {
        if root_index >= POOL_PAGES || target >= POOL_PAGES {
            return Err(VmError::Corrupt);
        }
        if root_index == target {
            return Ok((true, false));
        }
        for l2 in 0..PT_ENTRIES {
            if self
                .supervisor_branch
                .as_ref()
                .is_some_and(|seal| seal.l2_slot() == l2)
            {
                continue;
            }
            let entry2 = self.pages[root_index][l2];
            if entry2 & PTE_V == 0 {
                if entry2 != 0 {
                    return Err(VmError::Corrupt);
                }
                continue;
            }
            if entry2 & PTE_PERM_MASK != 0 {
                return Err(VmError::HugeLeaf);
            }
            let mid = self.live_child(entry2)?;
            if mid == target {
                return Ok((true, false));
            }
            for l1 in 0..PT_ENTRIES {
                let entry1 = self.pages[mid][l1];
                if entry1 & PTE_V == 0 {
                    if entry1 != 0 {
                        return Err(VmError::Corrupt);
                    }
                    continue;
                }
                if entry1 & PTE_PERM_MASK != 0 {
                    return Err(VmError::HugeLeaf);
                }
                if self.live_child(entry1)? == target {
                    return Ok((true, true));
                }
            }
        }
        Ok((false, false))
    }

    /// Commit half of a preflighted resident detach.  The caller has already performed the
    /// complete fallible root/branch/tree/hash validation; this may therefore only fail-stop,
    /// never return after it has changed a leaf PTE.
    fn retire_root_resident_leaf_set(&mut self, root_index: usize) -> u32 {
        let mut retired = 0u32;
        for l2 in 0..PT_ENTRIES {
            if self
                .supervisor_branch
                .as_ref()
                .is_some_and(|seal| seal.l2_slot() == l2)
            {
                continue;
            }
            let entry2 = self.pages[root_index][l2];
            if entry2 & PTE_V == 0 {
                assert_eq!(
                    entry2, 0,
                    "prepared detach must retain exact empty L2 entries"
                );
                continue;
            }
            assert_eq!(
                entry2 & PTE_PERM_MASK,
                0,
                "prepared detach cannot contain L2 leaves"
            );
            let mid = self
                .live_child(entry2)
                .expect("prepared detach must retain exact L1 table");
            for l1 in 0..PT_ENTRIES {
                let entry1 = self.pages[mid][l1];
                if entry1 & PTE_V == 0 {
                    assert_eq!(
                        entry1, 0,
                        "prepared detach must retain exact empty L1 entries"
                    );
                    continue;
                }
                assert_eq!(
                    entry1 & PTE_PERM_MASK,
                    0,
                    "prepared detach cannot contain L1 leaves"
                );
                let leaf_table = self
                    .live_child(entry1)
                    .expect("prepared detach must retain exact L0 table");
                for l0 in 0..PT_ENTRIES {
                    let entry0 = self.pages[leaf_table][l0];
                    if !leaf_pte_is_live(entry0)
                        .expect("prepared detach must retain structurally valid leaf PTEs")
                    {
                        continue;
                    }
                    let (attachment_index, attachment) = self
                        .leaf_attachment(leaf_table, l0)
                        .expect("prepared detach must retain valid attachment ledger")
                        .expect("prepared detach must retain exact leaf attachment");
                    assert!(
                        !attachment.is_reserved()
                            && !attachment.is_retiring()
                            && matches!(attachment.owner, LeafOwner::Resident(_)),
                        "prepared detach must retain exact resident attachment"
                    );
                    self.leaf_attachments[attachment_index] = attachment.retire();
                    self.pages[leaf_table][l0] = 0;
                    retired = retired
                        .checked_add(1)
                        .expect("prepared detach leaf count was preflighted");
                }
            }
        }
        retired
    }

    /// Infallible tail of [`Self::retire_root_resident_leaf_set`].  It deliberately performs no
    /// external subtree walk after PTE retirement/shootdown: the local mutable state was preflighted
    /// before the first mutation and any impossible drift is a fail-stop invariant violation.
    fn clear_root_retiring_leaf_set(&mut self, root_index: usize) -> u32 {
        let mut cleared = 0u32;
        for l2 in 0..PT_ENTRIES {
            if self
                .supervisor_branch
                .as_ref()
                .is_some_and(|seal| seal.l2_slot() == l2)
            {
                continue;
            }
            let entry2 = self.pages[root_index][l2];
            if entry2 & PTE_V == 0 {
                assert_eq!(
                    entry2, 0,
                    "retired detach must retain exact empty L2 entries"
                );
                continue;
            }
            assert_eq!(
                entry2 & PTE_PERM_MASK,
                0,
                "retired detach cannot contain L2 leaves"
            );
            let mid = self
                .live_child(entry2)
                .expect("retired detach must retain exact L1 table");
            for l1 in 0..PT_ENTRIES {
                let entry1 = self.pages[mid][l1];
                if entry1 & PTE_V == 0 {
                    assert_eq!(
                        entry1, 0,
                        "retired detach must retain exact empty L1 entries"
                    );
                    continue;
                }
                assert_eq!(
                    entry1 & PTE_PERM_MASK,
                    0,
                    "retired detach cannot contain L1 leaves"
                );
                let leaf_table = self
                    .live_child(entry1)
                    .expect("retired detach must retain exact L0 table");
                assert!(
                    self.table_is_empty(leaf_table),
                    "retired detach must clear all leaf PTEs before attachment release"
                );
                for index in 0..LEAF_ATTACHMENTS {
                    let attachment = self.leaf_attachments[index];
                    self.validate_leaf_attachment(attachment)
                        .expect("retired detach must retain valid attachment ledger");
                    if attachment.is_empty() || attachment.table() != leaf_table {
                        continue;
                    }
                    assert!(
                        attachment.is_retiring()
                            && !attachment.is_reserved()
                            && matches!(attachment.owner, LeafOwner::Resident(_)),
                        "retired detach must retain exact retiring resident attachment"
                    );
                    self.leaf_attachments[index] = LeafAttachment::EMPTY;
                    cleared = cleared
                        .checked_add(1)
                        .expect("prepared detach leaf count was preflighted");
                }
            }
        }
        cleared
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use shared::boot_private_handoff::{
        BOOT_PRIVATE_CONTROL_VIRTUAL_BASE, BOOT_PRIVATE_CONTROL_WINDOW_BASE,
    };
    use std::boxed::Box;

    type Core = VmCore<32>;

    const RX: PagePerms = PagePerms {
        read: true,
        write: false,
        execute: true,
    };
    const RW: PagePerms = PagePerms {
        read: true,
        write: true,
        execute: false,
    };
    const RO: PagePerms = PagePerms {
        read: true,
        write: false,
        execute: false,
    };

    fn alloc_space<const POOL: usize, const ATTACHMENTS: usize, const ASIDS: usize>(
        core: &mut VmCore<POOL, ATTACHMENTS, ASIDS>,
    ) -> (TableRef, u16) {
        let root = core.alloc_root().unwrap();
        let asid = core.alloc_asid(root).unwrap();
        (root, asid)
    }

    /// The external bootstrap subtree is deliberately not a `VmCore` table.  Its backing must
    /// stay 4KiB-aligned so the production seal verifier exercises the same raw-PTE encoding.
    #[repr(C, align(4096))]
    struct TestSupervisorArena {
        pages: [[u64; PT_ENTRIES]; 3],
    }

    fn test_supervisor_branch() -> (Box<TestSupervisorArena>, BootstrapSupervisorBranchSeal) {
        let mut arena = Box::new(TestSupervisorArena {
            pages: [[0; PT_ENTRIES]; 3],
        });
        let base = arena.pages.as_ptr() as u64;
        let l1 = base.checked_add(PAGE_SIZE).unwrap();
        let l0 = l1.checked_add(PAGE_SIZE).unwrap();
        let root_entry = (l1 >> 2) | PTE_V;
        arena.pages[0][1] = root_entry;
        arena.pages[1][0] = (l0 >> 2) | PTE_V;
        arena.pages[2][0] =
            ((0x0000_0001_4000_0000u64 >> 12) << 10) | PTE_V | PTE_R | PTE_W | PTE_A | PTE_D;
        let words = unsafe {
            // `pages` is the first and only field of the C-layout aligned backing above.
            core::slice::from_raw_parts(arena.pages.as_ptr().cast::<u64>(), 3 * PT_ENTRIES)
        };
        let seal = BootstrapSupervisorBranchSeal::from_test_arena(words, 3, root_entry);
        (arena, seal)
    }

    fn test_control_supervisor_branch() -> (Box<TestSupervisorArena>, BootstrapSupervisorBranchSeal)
    {
        let mut arena = Box::new(TestSupervisorArena {
            pages: [[0; PT_ENTRIES]; 3],
        });
        let base = arena.pages.as_ptr() as u64;
        let l1 = base.checked_add(PAGE_SIZE).unwrap();
        let l0 = l1.checked_add(PAGE_SIZE).unwrap();
        let root_entry = (l1 >> 2) | PTE_V;
        arena.pages[0][1] = root_entry;
        arena.pages[1][511] = (l0 >> 2) | PTE_V;
        for page in 0..3 {
            let gpa = BOOT_PRIVATE_CONTROL_WINDOW_BASE + page as u64 * PAGE_SIZE;
            arena.pages[2][page] = ((gpa >> 12) << 10) | PTE_V | PTE_R | PTE_W | PTE_A | PTE_D;
        }
        let words = unsafe {
            // `pages` is the first and only field of the C-layout aligned backing above.
            core::slice::from_raw_parts(arena.pages.as_ptr().cast::<u64>(), 3 * PT_ENTRIES)
        };
        let seal = BootstrapSupervisorBranchSeal::from_test_arena(words, 3, root_entry);
        (arena, seal)
    }

    #[test]
    fn control_supervisor_branch_range_is_shared_by_roots_but_not_ordinary_mapping() {
        let (arena, seal) = test_control_supervisor_branch();
        for page in 0..3 {
            let pte = arena.pages[2][page];
            assert_eq!(
                (pte >> 10) << 12,
                BOOT_PRIVATE_CONTROL_WINDOW_BASE + page as u64 * PAGE_SIZE
            );
            assert_eq!(
                pte & (PTE_V | PTE_R | PTE_W | PTE_X | PTE_U),
                PTE_V | PTE_R | PTE_W
            );
        }
        let before = arena.pages;
        let root_entry = seal.root_entry();
        let mut core = Core::new();
        core.adopt_bootstrap_supervisor_branch(seal).unwrap();
        let first = core.alloc_root().unwrap();
        let second = core.alloc_root().unwrap();
        for root in [first, second] {
            let root_page = core.page_index(root).unwrap();
            assert_eq!(core.pages[root_page][1], root_entry);
            assert_eq!(
                core.verify_formal_supervisor_range(
                    root,
                    BOOT_PRIVATE_CONTROL_VIRTUAL_BASE,
                    3 * PAGE_SIZE,
                    true,
                    true,
                    false,
                ),
                Ok(())
            );
            assert_eq!(
                core.verify_formal_supervisor_range(
                    root,
                    BOOT_PRIVATE_CONTROL_VIRTUAL_BASE,
                    3 * PAGE_SIZE,
                    true,
                    true,
                    true,
                ),
                Err(VmError::Corrupt)
            );
            assert_eq!(
                core.verify_formal_supervisor_range(
                    root,
                    BOOT_PRIVATE_CONTROL_VIRTUAL_BASE + 3 * PAGE_SIZE,
                    PAGE_SIZE,
                    true,
                    true,
                    false,
                ),
                Err(VmError::Corrupt)
            );
        }

        assert_eq!(
            core.map_4k(first, BOOT_PRIVATE_CONTROL_VIRTUAL_BASE, RW),
            Err(VmError::ReservedSupervisorRange)
        );
        assert_eq!(
            core.query_perms(first, BOOT_PRIVATE_CONTROL_VIRTUAL_BASE),
            Err(VmError::ReservedSupervisorRange)
        );
        assert_eq!(
            core.protect_4k(first, BOOT_PRIVATE_CONTROL_VIRTUAL_BASE, RO),
            Err(VmError::ReservedSupervisorRange)
        );
        assert_eq!(
            core.unmap_4k(first, BOOT_PRIVATE_CONTROL_VIRTUAL_BASE),
            Err(VmError::ReservedSupervisorRange)
        );
        core.free_root(second).unwrap();

        let asid = core.alloc_asid(first).unwrap();
        let ordinary = 2 * L2_SPAN;
        core.map_4k(first, ordinary, RW).unwrap();
        let prepared = core.prepare_detach_resident_root(first).unwrap();
        assert_eq!(prepared.leaf_count(), 1);
        let fact = core.commit_prepared_detach_resident_root(prepared);
        assert_eq!(fact.leaf_count(), 1);
        assert_eq!(core.query_perms(first, ordinary), Ok(None));
        core.free_root(first).unwrap();
        core.release_asid(asid).unwrap();
        assert_eq!(
            arena.pages, before,
            "D130 and final root release may disconnect only local links"
        );
    }

    #[test]
    fn adopted_supervisor_branch_grafts_exact_entry_and_reserves_slot_one() {
        let (arena, seal) = test_supervisor_branch();
        let mut core = Core::new();
        core.adopt_bootstrap_supervisor_branch(seal).unwrap();
        let root = core.alloc_root().unwrap();
        let asid = core.alloc_asid(root).unwrap();
        let free_pages = core.free_pages();
        let reserved = L2_SPAN;

        assert_eq!(
            core.map_4k(root, reserved, RW),
            Err(VmError::ReservedSupervisorRange)
        );
        assert_eq!(
            core.query_perms(root, reserved),
            Err(VmError::ReservedSupervisorRange)
        );
        assert_eq!(
            core.protect_4k(root, reserved, RO),
            Err(VmError::ReservedSupervisorRange)
        );
        assert_eq!(
            core.unmap_4k(root, reserved),
            Err(VmError::ReservedSupervisorRange)
        );
        assert_eq!(
            core.free_pages(),
            free_pages,
            "reserved access may not allocate a table"
        );

        let ordinary = 2 * L2_SPAN;
        core.map_4k(root, ordinary, RW).unwrap();
        assert_eq!(core.query_perms(root, ordinary), Ok(Some(RW)));
        core.unmap_4k(root, ordinary).unwrap();
        core.free_root(root).unwrap();
        core.release_asid(asid).unwrap();
        assert_ne!(
            arena.pages[0][1], 0,
            "the test backing must stay live through root teardown"
        );
    }

    #[test]
    fn supervisor_branch_adoption_is_one_shot_and_rejects_dirty_vm_state() {
        let (mut first_arena, first_seal) = test_supervisor_branch();
        let mut dirty = Core::new();
        dirty.alloc_root().unwrap();
        assert_eq!(
            dirty.adopt_bootstrap_supervisor_branch(first_seal),
            Err(VmError::Corrupt)
        );

        let (second_arena, second_seal) = test_supervisor_branch();
        let mut core = Core::new();
        core.adopt_bootstrap_supervisor_branch(second_seal).unwrap();
        first_arena.pages[2][0] ^= PTE_A;
        let words = unsafe {
            core::slice::from_raw_parts(first_arena.pages.as_ptr().cast::<u64>(), 3 * PT_ENTRIES)
        };
        let replacement =
            BootstrapSupervisorBranchSeal::from_test_arena(words, 3, first_arena.pages[0][1]);
        assert_eq!(
            core.adopt_bootstrap_supervisor_branch(replacement),
            Err(VmError::Corrupt)
        );
        assert_ne!(
            second_arena.pages[0][1], 0,
            "the adopted backing must remain live"
        );
    }

    #[test]
    fn supervisor_branch_rejects_backing_drift_at_adoption() {
        let (mut arena, seal) = test_supervisor_branch();
        arena.pages[2][0] ^= PTE_A;
        let mut core = Core::new();
        let free_pages = core.free_pages();
        assert_eq!(core.adopt_bootstrap_supervisor_branch(seal), Err(VmError::Corrupt));
        assert_eq!(core.free_pages(), free_pages);
    }

    #[test]
    fn supervisor_root_entry_drift_blocks_user_access_and_mutation() {
        let (_arena, seal) = test_supervisor_branch();
        let mut core = Core::new();
        core.adopt_bootstrap_supervisor_branch(seal).unwrap();
        let (root, _) = alloc_space(&mut core);
        let ordinary = 2 * L2_SPAN;
        let page = ResolvedResidentPage::for_test(94);
        core.map_resident_4k(root, ordinary, page, RW).unwrap();
        assert_eq!(core.query_user_resident(root, ordinary), Ok(Some((RW, page.id))));
        let root_index = core.page_index(root).unwrap();
        core.pages[root_index][1] ^= 1 << 10;
        let before_pages = core.pages;
        let free_pages = core.free_pages();

        assert_eq!(core.verify_supervisor_branch_for_root(root), Err(VmError::Corrupt));
        assert_eq!(core.query_user_resident(root, ordinary), Err(VmError::Corrupt));
        assert_eq!(core.alloc_asid(root), Err(VmError::Corrupt));
        assert_eq!(core.map_4k(root, ordinary + PAGE_SIZE, RW), Err(VmError::Corrupt));
        assert_eq!(core.protect_4k(root, ordinary, RO), Err(VmError::Corrupt));
        assert_eq!(core.unmap_4k(root, ordinary), Err(VmError::Corrupt));
        assert_eq!(core.free_root(root), Err(VmError::Corrupt));
        assert_eq!(core.pages, before_pages);
        assert_eq!(core.free_pages(), free_pages);
    }

    #[test]
    fn supervisor_root_entry_drift_blocks_old_to_idle_before_hardware_or_closure() {
        let (_arena, seal) = test_supervisor_branch();
        let mut core = Core::new();
        core.adopt_bootstrap_supervisor_branch(seal).unwrap();
        core.adopt_schedulable_harts(1).unwrap();
        let (root, asid) = alloc_space(&mut core);
        core.switch_asid(None, Some(asid), 0, || {}).unwrap();
        let closures = core.test_translation_closures();
        let switched = core::cell::Cell::new(false);
        let root_index = core.page_index(root).unwrap();
        core.pages[root_index][1] ^= 1 << 10;

        assert_eq!(
            core.switch_asid(Some(asid), None, 0, || switched.set(true)),
            Err(VmError::Corrupt)
        );
        assert!(!switched.get(), "a mismatched old root may not reach the hardware edge");
        assert_eq!(core.test_translation_closures(), closures);
    }

    #[test]
    fn supervisor_root_entry_drift_blocks_detach_prepare_and_commit_before_mutation() {
        let (_arena, seal) = test_supervisor_branch();
        let mut core = Core::new();
        core.adopt_bootstrap_supervisor_branch(seal).unwrap();
        let (root, _) = alloc_space(&mut core);
        let ordinary = 2 * L2_SPAN;
        core.map_4k(root, ordinary, RW).unwrap();
        let root_index = core.page_index(root).unwrap();
        let before_attachments = core.leaf_attachments;
        let closures = core.test_translation_closures();

        core.pages[root_index][1] ^= 1 << 10;
        let drifted_pages = core.pages;
        assert!(matches!(core.prepare_detach_resident_root(root), Err(VmError::Corrupt)));
        assert_eq!(core.pages, drifted_pages);
        assert_eq!(core.test_translation_closures(), closures);

        core.pages[root_index][1] ^= 1 << 10;
        let prepared = core.prepare_detach_resident_root(root).unwrap();
        core.pages[root_index][1] ^= 1 << 10;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            core.commit_prepared_detach_resident_root(prepared);
        }));
        assert!(result.is_err(), "commit must recheck its exact root entry");
        assert_eq!(core.pages, drifted_pages);
        for (actual, before) in core.leaf_attachments.iter().zip(before_attachments) {
            assert_eq!(actual.owner, before.owner);
            assert_eq!(actual.location, before.location);
        }
        assert_eq!(core.test_translation_closures(), closures);

        core.pages[root_index][1] ^= 1 << 10;
        let prepared = core.prepare_detach_resident_root(root).unwrap();
        assert_eq!(prepared.leaf_count(), 1);
        core.commit_prepared_detach_resident_root(prepared);
        assert_eq!(core.query_perms(root, ordinary), Ok(None));
        assert_eq!(core.test_translation_closures(), closures + 1);
    }

    #[test]
    fn supervisor_branch_is_ignored_by_d130_detach_and_never_freed_with_root() {
        let (arena, seal) = test_supervisor_branch();
        let before = arena.pages;
        let mut core = Core::new();
        core.adopt_bootstrap_supervisor_branch(seal).unwrap();
        let root = core.alloc_root().unwrap();
        let asid = core.alloc_asid(root).unwrap();
        let ordinary = 2 * L2_SPAN;
        core.map_4k(root, ordinary, RW).unwrap();
        let prepared = core.prepare_detach_resident_root(root).unwrap();
        assert_eq!(prepared.leaf_count(), 1);
        let fact = core.commit_prepared_detach_resident_root(prepared);
        assert_eq!(fact.leaf_count(), 1);
        assert_eq!(core.query_perms(root, ordinary), Ok(None));
        core.free_root(root).unwrap();
        core.release_asid(asid).unwrap();
        assert_eq!(
            arena.pages, before,
            "root reclaim must only detach its local slot one link"
        );
    }

    #[test]
    fn map_query_unmap_protect_roundtrip_is_exact() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        let va = 0x4000_1000;
        assert_eq!(core.query_perms(root, va), Ok(None));
        core.map_4k(root, va, RW).unwrap();
        assert_eq!(core.query_perms(root, va), Ok(Some(RW)));
        // protect 改权限不改映射存在性；unmap 后回到未映射。
        core.protect_4k(
            root,
            va,
            PagePerms {
                read: true,
                write: false,
                execute: false,
            },
        )
        .unwrap();
        assert_eq!(
            core.query_perms(root, va),
            Ok(Some(PagePerms {
                read: true,
                write: false,
                execute: false
            }))
        );
        core.unmap_4k(root, va).unwrap();
        assert_eq!(core.query_perms(root, va), Ok(None));
        // 拆除后可重映射（页池仍在同表内复用 leaf 槽）。
        core.map_4k(root, va, RX).unwrap();
        assert_eq!(core.query_perms(root, va), Ok(Some(RX)));
    }

    #[test]
    fn canonical_and_overflow_are_structured_errors() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        // 高半 canonical 与低半 canonical 都合法（低半最高页 = 2^38 - 4KiB）。
        core.map_4k(root, 0x0000_003F_FFFF_F000, RW).unwrap();
        core.map_4k(root, 0xFFFF_FFC0_0000_0000, RW).unwrap();
        // bit 38=0 但高位不全 0：非 canonical（2^38 恰在边界外）。
        assert_eq!(
            core.map_4k(root, 0x0000_0040_0000_0000, RW),
            Err(VmError::NonCanonical)
        );
        // bit 38=1 但高位不全 1：非 canonical。
        assert_eq!(
            core.map_4k(root, 0x0000_003F_FFFF_F000 | (1 << 38), RW),
            Err(VmError::NonCanonical)
        );
        // 未对齐。
        assert_eq!(
            core.map_4k(root, 0x4000_0001, RW),
            Err(VmError::NonCanonical)
        );
        // 区间溢出：canonical 顶端页 + 2 页。
        assert_eq!(
            validate_page_range(0xFFFF_FFFF_FFFF_F000, PAGE_SIZE * 2),
            Err(VmError::Overflow)
        );
        // 区间两端跨越 canonical 半区。
        assert_eq!(
            validate_page_range(0x0000_003F_FFFF_F000, PAGE_SIZE * 2),
            Err(VmError::NonCanonical)
        );
        // 首尾各自 canonical 也不足够：跨越中间空洞的巨大区间
        // 必须同样拒绝。
        let crossing_size = 0xffff_ffc0_0000_1000u64
            .checked_sub(0x0000_003f_ffff_f000)
            .unwrap();
        assert_eq!(
            validate_page_range(0x0000_003f_ffff_f000, crossing_size),
            Err(VmError::NonCanonical)
        );
        // 良构区间通过。
        assert_eq!(validate_page_range(0x4000_0000, PAGE_SIZE * 3), Ok(()));
        assert_eq!(validate_page_range(0, PAGE_SIZE), Ok(()));
        // 零长度 / 未对齐。
        assert_eq!(
            validate_page_range(0x4000_0000, 0),
            Err(VmError::MalformedRange)
        );
        assert_eq!(
            validate_page_range(0x4000_1000, 0x800),
            Err(VmError::MalformedRange)
        );
    }

    #[test]
    fn wx_is_rejected_on_map_and_protect() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        let va = 0x4000_0000;
        let wx = PagePerms {
            read: true,
            write: true,
            execute: true,
        };
        assert_eq!(core.map_4k(root, va, wx), Err(VmError::WxForbidden));
        // 空权限（Sv39 保留编码）同样拒绝。
        assert_eq!(
            core.map_4k(root, va, PagePerms::default()),
            Err(VmError::InvalidPerms)
        );
        core.map_4k(root, va, RW).unwrap();
        // protect 路径：升 X 不许保留 W。
        assert_eq!(core.protect_4k(root, va, wx), Err(VmError::WxForbidden));
        // W->RX 合法（write seal）。
        core.protect_4k(root, va, RX).unwrap();
        assert_eq!(core.query_perms(root, va), Ok(Some(RX)));
    }

    #[test]
    fn duplicate_map_and_unmapped_access_are_structured_errors() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        core.map_4k(root, 0x4000_0000, RW).unwrap();
        assert_eq!(
            core.map_4k(root, 0x4000_0000, RW),
            Err(VmError::AlreadyMapped)
        );
        assert_eq!(core.unmap_4k(root, 0x4000_1000), Err(VmError::NotMapped));
        assert_eq!(
            core.protect_4k(root, 0x4000_1000, RW),
            Err(VmError::NotMapped)
        );
    }

    #[test]
    fn pool_exhaustion_is_structured_and_pages_reuse_after_free() {
        // 容量 3：根 + L1 + L0 恰好一页映射；第二区域需要新 L0 -> 耗尽。
        let mut core = VmCore::<3>::new();
        let (root, _) = alloc_space(&mut core);
        assert_eq!(core.free_pages(), 2);
        core.map_4k(root, 0x4000_0000, RW).unwrap();
        assert_eq!(core.free_pages(), 0);
        // 同一 2MiB 区域的第二页复用既有 L0，不新增页池页。
        core.map_4k(root, 0x4000_1000, RW).unwrap();
        assert_eq!(core.free_pages(), 0);
        // 不同 2MiB 区域需要新 L0：结构化拒绝。
        assert_eq!(
            core.map_4k(root, 0x4020_0000, RW),
            Err(VmError::PoolExhausted)
        );
        // 释放整树后页池页全部归还，可重新分配。
        core.unmap_4k(root, 0x4000_0000).unwrap();
        core.unmap_4k(root, 0x4000_1000).unwrap();
        core.free_root(root).unwrap();
        assert_eq!(core.free_pages(), 3);
        let (second, _) = alloc_space(&mut core);
        core.map_4k(root, 0x4000_0000, RW).unwrap_err(); // 旧句柄已失效
        core.map_4k(second, 0x4000_0000, RW).unwrap();
    }

    #[test]
    fn stale_table_handle_is_rejected_after_free() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        core.map_4k(root, 0x4000_0000, RW).unwrap();
        core.unmap_4k(root, 0x4000_0000).unwrap();
        core.free_root(root).unwrap();
        // 旧句柄（generation 失配）不得再命中任何操作。
        assert_eq!(core.map_4k(root, 0x4000_1000, RW), Err(VmError::StaleTable));
        assert_eq!(
            core.query_perms(root, 0x4000_0000),
            Err(VmError::StaleTable)
        );
        // 复用后的新根是不同 generation。
        let (fresh, _) = alloc_space(&mut core);
        assert_ne!(fresh, root);
    }

    #[test]
    fn free_root_releases_whole_tree_and_shoots_down() {
        let mut core = Core::new();
        let before = core.free_pages();
        let (root, _) = alloc_space(&mut core);
        // 三个不同 1GiB 区域，各自需要 L1+L0 中间表。
        for base in [0x4000_0000u64, 0x8000_0000, 0xFFFF_FFC0_0000_0000] {
            core.map_4k(root, base, RW).unwrap();
            core.map_4k(root, base + PAGE_SIZE, RW).unwrap();
        }
        assert!(core.free_pages() < before - 1);
        let shootdowns = core.test_translation_closures();
        for base in [0x4000_0000u64, 0x8000_0000, 0xFFFF_FFC0_0000_0000] {
            core.unmap_4k(root, base).unwrap();
            core.unmap_4k(root, base + PAGE_SIZE).unwrap();
        }
        core.free_root(root).unwrap();
        assert_eq!(core.free_pages(), before);
        assert!(core.test_translation_closures() > shootdowns);
        // 释放后旧句柄失效。
        assert_eq!(
            core.query_perms(root, 0x4000_0000),
            Err(VmError::StaleTable)
        );
    }

    #[test]
    fn free_root_releases_a_wide_tree_using_the_full_pool_capacity() {
        let mut core = VmCore::<32>::new();
        let (root, _) = alloc_space(&mut core);
        let root_index = core.page_index(root).unwrap();
        for slot in 0..31 {
            let child = core.alloc_page().unwrap();
            let gpa = core.table_gpa(child.index as usize).unwrap();
            core.pages[root_index][slot] = ((gpa >> 12) << 10) | PTE_V;
        }
        assert_eq!(core.free_pages(), 0);

        core.free_root(root).unwrap();

        assert_eq!(core.free_pages(), 32);
    }

    #[test]
    fn unpublished_root_without_asid_releases_its_exclusive_local_table() {
        let mut core = VmCore::<2, 1, 1>::new();
        let root = core.alloc_root().unwrap();
        let child = core.alloc_page().unwrap();
        let root_index = core.page_index(root).unwrap();
        let gpa = core.table_gpa(child.index as usize).unwrap();
        core.pages[root_index][0] = ((gpa >> 12) << 10) | PTE_V;
        let closures = core.test_translation_closures();

        core.free_root(root).unwrap();
        assert_eq!(core.free_pages(), 2);
        assert_eq!(core.test_translation_closures(), closures);
    }

    #[test]
    fn full_2mib_region_maps_as_512_4kib_leaves_without_huge_merge() {
        // MM-1 负向：2MiB 对齐区间按逐 4KiB 页处理；L1 表项必须保持非 leaf，
        // 本 primitive 不提供合并 huge leaf 的入口。
        let mut core = VmCore::<8>::new();
        let (root, _) = alloc_space(&mut core);
        let base = 0x4000_0000; // 2MiB 对齐
        for step in 0..512u64 {
            core.map_4k(root, base + step * PAGE_SIZE, RX).unwrap();
        }
        // 每页独立可查。
        for step in [0u64, 1, 255, 511] {
            assert_eq!(
                core.query_perms(root, base + step * PAGE_SIZE),
                Ok(Some(RX))
            );
        }
        // 逐页可单独拆除（huge leaf 不可拆分单页）。
        core.unmap_4k(root, base + 5 * PAGE_SIZE).unwrap();
        assert_eq!(core.query_perms(root, base + 5 * PAGE_SIZE), Ok(None));
        assert_eq!(core.query_perms(root, base + 6 * PAGE_SIZE), Ok(Some(RX)));
        // L1 表项是非 leaf（无 R/W/X 位）；L2 表项同样非 leaf。
        let (entry2, entry1) = core.table_entries_for_test(root, base);
        assert_ne!(entry2 & PTE_V, 0);
        assert_eq!(entry2 & PTE_PERM_MASK, 0);
        assert_eq!(entry1 & PTE_PERM_MASK, 0);
        assert_ne!(entry1 & PTE_V, 0);
        // 遍历计数 = 511 个存活 leaf。
        let mut count = 0usize;
        core.for_each_4k_leaf(root, &mut |_, _| {
            count += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(count, 511);
    }

    #[test]
    fn walk_visits_both_canonical_halves_with_reconstructed_va() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        let lower = 0x0000_003F_FFFF_F000u64;
        let upper = 0xFFFF_FFC0_0000_0000u64;
        core.map_4k(root, lower, RW).unwrap();
        core.map_4k(root, upper, RX).unwrap();
        let mut seen: [(u64, PagePerms); 2] = [(0, PagePerms::default()); 2];
        let mut count = 0usize;
        core.for_each_4k_leaf(root, &mut |va, perms| {
            seen[count] = (va, perms);
            count += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(count, 2);
        assert!(seen.contains(&(lower, RW)));
        assert!(seen.contains(&(upper, RX)));
    }

    #[test]
    fn asid_allocator_wraps_without_colliding_with_live_spaces() {
        let mut core = Core::new();
        let (root1, asid1) = alloc_space(&mut core);
        let (_, asid2) = alloc_space(&mut core);
        assert_eq!(asid1, 1);
        assert_eq!(asid2, 2);
        core.set_next_asid_for_test(u16::MAX);
        let (_, max) = alloc_space(&mut core);
        let (_, after_wrap) = alloc_space(&mut core);
        assert_eq!(max, u16::MAX);
        assert_eq!(after_wrap, 3); // 1/2 仍 live，回绕不得碰撞
        core.free_root(root1).unwrap();
        core.release_asid(1).unwrap();
        core.set_next_asid_for_test(1);
        let (_, reused) = alloc_space(&mut core);
        assert_eq!(reused, 1);
    }

    #[test]
    fn satp_encode_places_mode_asid_and_ppn() {
        // Sv39：MODE=8 于 bits 63..60、ASID 于 44..59、PPN 于低 44 位。
        let satp = satp_encode(0x1234, 0x8500_0000 >> 12);
        assert_eq!(satp >> 60, 8);
        assert_eq!((satp >> 44) & 0xFFFF, 0x1234);
        assert_eq!(satp & 0x0FFF_FFFF_FFFF, 0x8500_0000 >> 12);
        assert_ne!(satp_encode(1, 0x85000), 0);
    }

    #[test]
    fn root_gpa_is_4kib_aligned_and_generation_checked() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        let gpa = core.root_gpa(root).unwrap();
        assert_eq!(gpa & 0xFFF, 0, "page table pages must be 4KiB aligned");
        assert_eq!(gpa as u64, core.page_pool_gpa_base);
        // 释放后旧 root 的 `gpa` 查询 = 结构化拒绝（generation 失效）。
        core.free_root(root).unwrap();
        assert!(matches!(core.root_gpa(root), Err(VmError::StaleTable)));
    }

    #[test]
    fn executing_pages_sync_icache_and_mutations_shoot_down() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        let va = 0x4000_0000;
        let icache_before = core.test_icache_syncs();
        let shootdowns_before = core.test_translation_closures();
        core.map_4k(root, va, RX).unwrap();
        assert!(core.test_icache_syncs() > icache_before);
        core.unmap_4k(root, va).unwrap();
        assert!(core.test_translation_closures() > shootdowns_before);
        // 非可执行安装不做 I-cache 同步。
        let icache = core.test_icache_syncs();
        core.map_4k(root, va, RW).unwrap();
        assert_eq!(core.test_icache_syncs(), icache);
    }

    #[test]
    fn ptes_encode_workspace_gpa_and_keep_exact_resident_attachment() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        let va = 0x4000_0000;
        let page = ResolvedResidentPage::for_test(0x1234);
        core.map_resident_4k(root, va, page, RW).unwrap();

        let root_index = core.page_index(root).unwrap();
        let l2 = ((va >> 30) & 0x1ff) as usize;
        let mid = core.live_child(core.pages[root_index][l2]).unwrap();
        assert_eq!(
            (core.pages[root_index][l2] >> 10) << 12,
            core.table_gpa(mid).unwrap()
        );
        let l1 = ((va >> 21) & 0x1ff) as usize;
        let leaf_table = core.live_child(core.pages[mid][l1]).unwrap();
        assert_eq!(
            (core.pages[mid][l1] >> 10) << 12,
            core.table_gpa(leaf_table).unwrap()
        );
        let l0 = ((va >> 12) & 0x1ff) as usize;
        assert_eq!((core.pages[leaf_table][l0] >> 10) << 12, page.gpa);
        assert_eq!(
            core.leaf_owner(leaf_table, l0)
                .unwrap()
                .map(|(_, owner)| owner),
            Some(LeafOwner::Resident(page.id))
        );
        assert_eq!(core.unmap_4k(root, va), Ok(page.id));
    }

    #[test]
    fn sparse_leaf_attachment_exhaustion_is_effect_free_and_reusable() {
        let mut core = VmCore::<4, 2>::new();
        let (root, _) = alloc_space(&mut core);
        let first = 0x4000_0000;
        let second = first + PAGE_SIZE;
        let third = second + PAGE_SIZE;
        core.map_4k(root, first, RW).unwrap();
        core.map_4k(root, second, RW).unwrap();
        let free_tables = core.free_pages();
        assert_eq!(core.free_leaf_attachments(), 0);
        assert_eq!(
            core.map_4k(root, third, RW),
            Err(VmError::AttachmentExhausted)
        );
        assert_eq!(core.query_perms(root, third), Ok(None));
        assert_eq!(core.free_pages(), free_tables);

        core.unmap_4k(root, first).unwrap();
        assert_eq!(core.free_leaf_attachments(), 1);
        let page = ResolvedResidentPage::for_test(0x1234);
        let prepared = core
            .prepare_map_resident_4k(root, third, page, RW)
            .unwrap();
        core.abort_prepared_map(prepared);
        assert_eq!(core.free_leaf_attachments(), 1);

        core.map_4k(root, third, RW).unwrap();
        assert_eq!(core.query_perms(root, third), Ok(Some(RW)));
    }

    #[test]
    fn failed_prepare_is_effect_free_and_last_unmap_reclaims_intermediate_tables() {
        let mut core = VmCore::<2>::new();
        let (root, _) = alloc_space(&mut core);
        let free = core.free_pages();
        // 根之外只剩一页；InstallPrepared 需要 L1+L0 两页，
        // 必须在任何页表 mutation 前失败。
        assert_eq!(
            core.map_4k(root, 0x4000_0000, RW),
            Err(VmError::PoolExhausted)
        );
        assert_eq!(core.free_pages(), free);
        assert_eq!(core.query_perms(root, 0x4000_0000), Ok(None));

        let mut core = VmCore::<3>::new();
        let (root, _) = alloc_space(&mut core);
        core.map_4k(root, 0x4000_0000, RW).unwrap();
        assert_eq!(core.free_pages(), 0);
        core.unmap_4k(root, 0x4000_0000).unwrap();
        assert_eq!(core.free_pages(), 2, "last leaf must prune L0 and L1");
    }

    #[test]
    fn prepared_mapping_publishes_nothing_until_its_infallible_commit() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        let va = 0x4000_0000;
        let free = core.free_pages();
        let free_attachments = core.free_leaf_attachments();
        let prepared = core
            .prepare_map_resident_4k(root, va, ResolvedResidentPage::for_test(77), RX)
            .unwrap();
        assert_eq!(core.query_perms(root, va), Ok(None));
        assert_eq!(core.free_pages(), free - 2);
        assert_eq!(core.free_leaf_attachments(), free_attachments - 1);

        core.commit_prepared_map(prepared);
        assert_eq!(core.query_perms(root, va), Ok(Some(RX)));
        assert_eq!(core.free_pages(), free - 2);
        assert_eq!(core.free_leaf_attachments(), free_attachments - 1);
    }

    #[test]
    fn prepared_unmap_keeps_the_leaf_live_and_abort_restores_mutability() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        let va = 0x4000_0000;
        let page = ResolvedResidentPage::for_test(0x510);
        core.map_resident_4k(root, va, page, RW).unwrap();
        let free_pages = core.free_pages();
        let free_attachments = core.free_leaf_attachments();
        let shootdowns = core.test_translation_closures();

        let prepared = core.prepare_unmap_resident_4k(root, va, page.id).unwrap();
        assert_eq!(core.query_perms(root, va), Ok(Some(RW)));
        assert_eq!(core.query_resident(root, va), Ok(Some(page.id)));
        assert_eq!(core.free_pages(), free_pages);
        assert_eq!(core.free_leaf_attachments(), free_attachments);
        assert_eq!(core.protect_4k(root, va, RX), Err(VmError::Corrupt));
        assert_eq!(core.unmap_4k(root, va), Err(VmError::Corrupt));
        assert!(matches!(
            core.prepare_unmap_resident_4k(root, va, page.id),
            Err(VmError::Corrupt)
        ));

        core.abort_prepared_unmap(prepared);
        assert_eq!(core.test_translation_closures(), shootdowns);
        core.protect_4k(root, va, RX).unwrap();
        assert_eq!(core.query_perms(root, va), Ok(Some(RX)));
    }

    #[test]
    fn prepared_protect_is_identity_exact_effect_free_and_linear() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        let va = 0x4000_0000;
        let page = ResolvedResidentPage::for_test(0x518);
        core.map_resident_4k(root, va, page, RW).unwrap();
        let shootdowns = core.test_translation_closures();

        let prepared = core
            .prepare_protect_resident_4k(root, va, Some(page.id), RO)
            .unwrap();
        assert_eq!(prepared.va(), va);
        assert_eq!(prepared.resident(), page.id);
        assert_eq!(core.query_perms(root, va), Ok(Some(RW)));
        assert_eq!(core.test_translation_closures(), shootdowns);
        assert!(matches!(
            core.prepare_protect_resident_4k(root, va, Some(page.id), RX),
            Err(VmError::Corrupt)
        ));
        assert_eq!(core.unmap_4k(root, va), Err(VmError::Corrupt));

        core.abort_prepared_protect(prepared);
        assert_eq!(core.query_perms(root, va), Ok(Some(RW)));
        assert_eq!(core.test_translation_closures(), shootdowns);
        let wrong = ResolvedResidentPage::for_test(0x519);
        assert!(matches!(
            core.prepare_protect_resident_4k(root, va, Some(wrong.id), RO),
            Err(VmError::LeafOwnerMismatch)
        ));

        let prepared = core
            .prepare_protect_resident_4k(root, va, Some(page.id), RO)
            .unwrap();
        core.commit_prepared_protect(prepared);
        assert_eq!(core.query_perms(root, va), Ok(Some(RO)));
        assert_eq!(core.query_resident(root, va), Ok(Some(page.id)));
        assert_eq!(core.test_translation_closures(), shootdowns + 1);
    }

    #[test]
    fn prepared_unmap_is_generation_exact_and_commit_reclaims_the_path() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        let va = 0x4000_0000;
        let page = ResolvedResidentPage::for_test(0x520);
        core.map_resident_4k(root, va, page, RW).unwrap();
        let free_pages = core.free_pages();
        let free_attachments = core.free_leaf_attachments();
        let wrong = ResolvedResidentPage::for_test(0x521);

        assert!(matches!(
            core.prepare_unmap_resident_4k(root, va, wrong.id),
            Err(VmError::LeafOwnerMismatch)
        ));
        assert_eq!(core.query_resident(root, va), Ok(Some(page.id)));

        let prepared = core.prepare_unmap_resident_4k(root, va, page.id).unwrap();
        assert_eq!(core.commit_prepared_unmap(prepared), page.id);
        assert_eq!(core.query_perms(root, va), Ok(None));
        assert_eq!(core.free_pages(), free_pages + 2);
        assert_eq!(core.free_leaf_attachments(), free_attachments + 1);
    }

    #[test]
    fn a_batch_of_prepared_unmaps_reclaims_shared_tables_only_after_the_last_leaf() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        let first_va = 0x4000_0000;
        let second_va = first_va + PAGE_SIZE;
        let first_page = ResolvedResidentPage::for_test(0x530);
        let second_page = ResolvedResidentPage::for_test(0x531);
        core.map_resident_4k(root, first_va, first_page, RW)
            .unwrap();
        core.map_resident_4k(root, second_va, second_page, RW)
            .unwrap();
        let free_pages = core.free_pages();

        let first = core
            .prepare_unmap_resident_4k(root, first_va, first_page.id)
            .unwrap();
        let second = core
            .prepare_unmap_resident_4k(root, second_va, second_page.id)
            .unwrap();
        assert_eq!(core.commit_prepared_unmap(second), second_page.id);
        assert_eq!(core.free_pages(), free_pages);
        assert_eq!(core.query_resident(root, first_va), Ok(Some(first_page.id)));
        assert_eq!(core.commit_prepared_unmap(first), first_page.id);
        assert_eq!(core.free_pages(), free_pages + 2);
    }

    #[test]
    fn resident_leaf_capacity_is_real_before_backing_and_accumulates() {
        let mut core = VmCore::<3, 3, 2>::new();
        let (root, _) = alloc_space(&mut core);
        let first_va = 0x4000_0000;
        let first = ResolvedResidentPage::for_test(90);
        let second = ResolvedResidentPage::for_test(91);
        let free_pages = core.free_pages();
        let free_attachments = core.free_leaf_attachments();

        let first_leaf = core
            .reserve_resident_leaf(root, first_va, first.id, RW)
            .unwrap();
        assert_eq!(core.query_perms(root, first_va), Ok(None));
        assert_eq!(core.free_pages(), free_pages - 2);
        assert_eq!(core.free_leaf_attachments(), free_attachments - 1);

        // The second page sees and reuses the exact path reserved by the first. No table page is
        // left, but a same-L0 reservation still succeeds; a different 2MiB region cannot pretend
        // the original free-count snapshot is still available.
        let second_leaf = core
            .reserve_resident_leaf(root, first_va + PAGE_SIZE, second.id, RW)
            .unwrap();
        assert_eq!(core.free_pages(), 0);
        assert_eq!(core.free_leaf_attachments(), free_attachments - 2);
        assert_eq!(
            core.reserve_resident_leaf(root, first_va + L1_SPAN, first.id, RW)
                .err(),
            Some(VmError::PoolExhausted)
        );

        core.abort_leaf_reservation(second_leaf);
        core.abort_leaf_reservation(first_leaf);
        assert_eq!(core.free_pages(), free_pages);
        assert_eq!(core.free_leaf_attachments(), free_attachments);
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn retained_leaf_survives_capacity_exhaustion_and_failed_materialization() {
        let mut core = VmCore::<3, 2, 2>::new();
        let (root, _) = alloc_space(&mut core);
        let va = 0x4000_0000;
        let page = ResolvedResidentPage::for_test(92);
        let other = ResolvedResidentPage::for_test(93);
        let leaf = core.reserve_resident_leaf(root, va, page.id, RW).unwrap();
        core.retain_resident_leaf(leaf);
        let sibling = core
            .reserve_resident_leaf(root, va + PAGE_SIZE, other.id, RW)
            .unwrap();
        core.retain_resident_leaf(sibling);
        assert_eq!((core.free_pages(), core.free_leaf_attachments()), (0, 0));
        assert_eq!(core.query_perms(root, va), Ok(None));
        assert_eq!(core.query_resident(root, va), Ok(None));
        assert_eq!(core.free_root(root), Err(VmError::Corrupt));
        assert_eq!(
            core.reserve_resident_leaf(root, va, page.id, RW).err(),
            Some(VmError::AlreadyMapped)
        );
        assert_eq!(
            core.reserve_resident_leaf(root, va + 2 * PAGE_SIZE, page.id, RW)
                .err(),
            Some(VmError::AttachmentExhausted)
        );
        assert_eq!(
            core.prepare_retained_resident_leaf(root, va, other.id, RW)
                .err(),
            Some(VmError::LeafOwnerMismatch)
        );
        assert_eq!(
            core.release_retained_resident_leaf(root, va, other.id),
            Err(VmError::LeafOwnerMismatch)
        );
        let resumed = core
            .prepare_retained_resident_leaf(root, va, page.id, RW)
            .unwrap();
        assert_eq!(
            core.prepare_retained_resident_leaf(root, va, page.id, RW)
                .err(),
            Some(VmError::LeafOwnerMismatch)
        );
        assert_eq!(
            core.release_retained_resident_leaf(root, va, page.id),
            Err(VmError::LeafOwnerMismatch)
        );
        let (error, resumed) = match core.bind_resolved_page(resumed, other) {
            Err(failure) => failure,
            Ok(_) => panic!("wrong backing consumed a retained promise"),
        };
        assert_eq!(error, VmError::InvalidResidentPage);
        core.abort_leaf_reservation(resumed);
        assert_eq!((core.free_pages(), core.free_leaf_attachments()), (0, 0));
        let resumed = core
            .prepare_retained_resident_leaf(root, va, page.id, RW)
            .unwrap();
        let prepared = core
            .bind_resolved_page(resumed, page)
            .unwrap_or_else(|_| panic!("exact bind"));
        core.abort_prepared_map(prepared);
        assert_eq!((core.free_pages(), core.free_leaf_attachments()), (0, 0));
        let resumed = core
            .prepare_retained_resident_leaf(root, va, page.id, RW)
            .unwrap();
        let prepared = core
            .bind_resolved_page(resumed, page)
            .unwrap_or_else(|_| panic!("exact bind"));
        core.commit_prepared_map(prepared);
        assert_eq!(core.query_user_resident(root, va), Ok(Some((RW, page.id))));
        assert_eq!(
            core.release_retained_resident_leaf(root, va, page.id),
            Err(VmError::AlreadyMapped)
        );
        assert_eq!(core.unmap_4k(root, va), Ok(page.id));
        // The dormant sibling pins the same page-table path after live-page removal.
        assert_eq!((core.free_pages(), core.free_leaf_attachments()), (0, 1));
        core.release_retained_resident_leaf(root, va + PAGE_SIZE, other.id)
            .unwrap();
        assert_eq!((core.free_pages(), core.free_leaf_attachments()), (2, 2));
        core.free_root(root).unwrap();
        let replacement = core.alloc_root().unwrap();
        assert_ne!(root, replacement);
        assert_eq!(
            core.prepare_retained_resident_leaf(root, va, page.id, RW)
                .err(),
            Some(VmError::StaleTable)
        );
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn anonymous_leaf_release_preflight_is_exact_and_effect_free() {
        let mut core = VmCore::<4, 2, 2>::new();
        let (root, _) = alloc_space(&mut core);
        let va = 0x4000_0000;
        let page = ResolvedResidentPage::for_test(0x5a0);
        core.map_resident_4k(root, va, page, RW).unwrap();
        let pages = core.pages;
        let attachments = core
            .leaf_attachments
            .map(|attachment| (attachment.owner, attachment.location));
        let free_pages = core.free_pages();
        let free_attachments = core.free_leaf_attachments();
        let closures = core.test_translation_closures();

        assert_eq!(
            core.preflight_anonymous_leaf_release(root, va, page.id, true),
            Ok(())
        );
        assert!(core.has_resident_leaf(page.id));
        assert_eq!(core.pages, pages);
        assert_eq!(
            core.leaf_attachments
                .map(|attachment| (attachment.owner, attachment.location)),
            attachments
        );
        assert_eq!(core.free_pages(), free_pages);
        assert_eq!(core.free_leaf_attachments(), free_attachments);
        assert_eq!(core.test_translation_closures(), closures);
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn anonymous_leaf_release_preflight_rejects_retained_alias() {
        let mut core = VmCore::<6, 3, 3>::new();
        let (root, _) = alloc_space(&mut core);
        let (alias_root, _) = alloc_space(&mut core);
        let va = 0x4000_0000;
        let page = ResolvedResidentPage::for_test(0x5a1);
        let first = core.reserve_resident_leaf(root, va, page.id, RW).unwrap();
        core.retain_resident_leaf(first);
        let alias = core
            .reserve_resident_leaf(alias_root, va, page.id, RW)
            .unwrap();
        core.retain_resident_leaf(alias);
        let same_root_alias = core
            .reserve_resident_leaf(root, va + PAGE_SIZE, page.id, RW)
            .unwrap();
        core.retain_resident_leaf(same_root_alias);
        assert!(core.has_resident_leaf(page.id));
        let pages = core.pages;
        let attachments = core
            .leaf_attachments
            .map(|attachment| (attachment.owner, attachment.location));

        assert_eq!(
            core.preflight_anonymous_leaf_release(root, va, page.id, false),
            Err(VmError::Corrupt)
        );
        assert_eq!(core.pages, pages);
        assert_eq!(
            core.leaf_attachments
                .map(|attachment| (attachment.owner, attachment.location)),
            attachments
        );
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn anonymous_leaf_release_preflight_rejects_wrong_owner_and_resumed_leaf() {
        let mut core = VmCore::<4, 2, 2>::new();
        let (root, _) = alloc_space(&mut core);
        let va = 0x4000_0000;
        let page = ResolvedResidentPage::for_test(0x5a2);
        let wrong = ResolvedResidentPage::for_test(0x5a3);
        let reservation = core.reserve_resident_leaf(root, va, page.id, RW).unwrap();
        core.retain_resident_leaf(reservation);

        assert_eq!(
            core.preflight_anonymous_leaf_release(root, va, wrong.id, false),
            Err(VmError::LeafOwnerMismatch)
        );
        let resumed = core
            .prepare_retained_resident_leaf(root, va, page.id, RW)
            .unwrap();
        assert_eq!(
            core.preflight_anonymous_leaf_release(root, va, page.id, false),
            Err(VmError::LeafOwnerMismatch)
        );
        core.abort_leaf_reservation(resumed);
        assert_eq!(
            core.preflight_anonymous_leaf_release(root, va, page.id, false),
            Ok(())
        );
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn malformed_retained_phase_never_becomes_a_live_or_free_leaf() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        let va = 0x4000_0000;
        let page = ResolvedResidentPage::for_test(92);
        let leaf = core.reserve_resident_leaf(root, va, page.id, RW).unwrap();
        let index = leaf.attachment_index;
        core.retain_resident_leaf(leaf);
        let original = core.leaf_attachments[index];
        for location in [
            original.location & !LeafAttachment::RESERVED_BIT,
            (original.location & !LeafAttachment::RETAINED_BIT) | LeafAttachment::RESUMED_BIT,
            original.location | LeafAttachment::RETIRING_BIT,
        ] {
            core.leaf_attachments[index].location = location;
            assert_eq!(
                core.release_retained_resident_leaf(root, va, page.id),
                Err(VmError::Corrupt)
            );
            assert_eq!(core.free_root(root), Err(VmError::Corrupt));
        }
        core.leaf_attachments[index] = original;
        core.release_retained_resident_leaf(root, va, page.id)
            .unwrap();
    }

    #[test]
    fn wrong_resident_bind_returns_the_linear_reservation_for_abort() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        let va = 0x4000_0000;
        let expected = ResolvedResidentPage::for_test(92);
        let wrong = ResolvedResidentPage::for_test(93);
        let free_pages = core.free_pages();
        let free_attachments = core.free_leaf_attachments();
        let reservation = core
            .reserve_resident_leaf(root, va, expected.id, RX)
            .unwrap();

        let (error, reservation) = match core.bind_resolved_page(reservation, wrong) {
            Ok(_) => panic!("wrong ResidentPageId must not consume a reserved leaf"),
            Err(failure) => failure,
        };
        assert_eq!(error, VmError::InvalidResidentPage);
        assert_eq!(core.query_perms(root, va), Ok(None));
        core.abort_leaf_reservation(reservation);
        assert_eq!(core.free_pages(), free_pages);
        assert_eq!(core.free_leaf_attachments(), free_attachments);

        let reservation = core
            .reserve_resident_leaf(root, va, expected.id, RX)
            .unwrap();
        let prepared = match core.bind_resolved_page(reservation, expected) {
            Ok(prepared) => prepared,
            Err(_) => panic!("exact resident identity must bind its reserved leaf"),
        };
        core.commit_prepared_map(prepared);
        assert_eq!(core.query_perms(root, va), Ok(Some(RX)));
        assert_eq!(
            core.query_user_resident(root, va),
            Ok(Some((RX, expected.id)))
        );
        let (table, slot) = core.walk_read(root, va).unwrap().unwrap();
        core.pages[table][slot] &= !PTE_U;
        assert_eq!(
            core.query_user_resident(root, va),
            Err(VmError::InvalidPerms)
        );
    }

    #[test]
    fn resident_reverse_scan_visits_both_sides_of_a_device_leaf() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        let base = 0x5000_0000;
        let first = ResolvedResidentPage::for_test(91);
        let last = ResolvedResidentPage::for_test(92);
        core.map_resident_4k(root, base, first, RX).unwrap();
        let owner = DevicePteOwner::new(3, 7, 11).unwrap();
        let prepared = core.prepare_map_device_4k(root, base + PAGE_SIZE, owner, true).unwrap();
        let device = core.resolve_device_page(owner, 0x2000_0000).unwrap();
        core.commit_prepared_device_map(prepared, device);
        core.map_resident_4k(root, base + 2 * PAGE_SIZE, last, RX).unwrap();

        assert_eq!(core.for_each_4k_leaf_resident(root, &mut |_, _, _| Ok(())),
            Err(VmError::LeafOwnerMismatch));
        let mut found = std::vec::Vec::new();
        core.for_each_4k_resident_leaf(root, &mut |va, perms, page| {
            found.push((va, perms, page));
            Ok(())
        }).unwrap();
        assert_eq!(found, [(base, RX, first.id), (base + 2 * PAGE_SIZE, RX, last.id)]);
        assert_eq!(core.query_device_owner(root, base + PAGE_SIZE), Ok(Some(owner)));

        // The mixed-root traversal retains the original structural checks.
        let root_index = core.page_index(root).unwrap();
        core.pages[root_index][((base >> 30) & 511) as usize] |= PTE_R;
        assert_eq!(core.for_each_4k_resident_leaf(root, &mut |_, _, _| Ok(())),
            Err(VmError::HugeLeaf));
    }

    #[test]
    fn device_leaf_is_nx_owner_separated_and_exactly_revocable() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        let va = 0x5000_0000;
        let owner = DevicePteOwner::new(3, 7, 11).unwrap();
        let prepared = core.prepare_map_device_4k(root, va, owner, true).unwrap();
        assert_eq!(core.query_perms(root, va), Ok(None));
        let page = core.resolve_device_page(owner, 0x2000_0000).unwrap();
        core.commit_prepared_device_map(prepared, page);
        assert_eq!(
            core.query_perms(root, va),
            Ok(Some(PagePerms {
                read: true,
                write: true,
                execute: false,
            }))
        );
        assert_eq!(
            core.query_resident(root, va),
            Err(VmError::LeafOwnerMismatch)
        );
        assert_eq!(
            core.query_user_resident(root, va),
            Err(VmError::LeafOwnerMismatch)
        );
        assert_eq!(
            core.protect_4k(root, va, RX),
            Err(VmError::LeafOwnerMismatch)
        );
        assert_eq!(core.unmap_4k(root, va), Err(VmError::LeafOwnerMismatch));
        assert_eq!(
            core.unmap_device_4k(root, va, DevicePteOwner::new(3, 8, 11).unwrap()),
            Err(VmError::LeafOwnerMismatch)
        );
        assert_eq!(core.unmap_device_4k(root, va, owner), Ok(()));
        assert_eq!(core.query_perms(root, va), Ok(None));
    }

    #[test]
    fn device_prepare_abort_and_page_pool_alias_are_fail_closed() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        let va = 0x5000_0000;
        let owner = DevicePteOwner::new(1, 1, 1).unwrap();
        let free_pages = core.free_pages();
        let free_attachments = core.free_leaf_attachments();
        let prepared = core.prepare_map_device_4k(root, va, owner, false).unwrap();
        assert_eq!(core.query_perms(root, va), Ok(None));
        core.abort_prepared_device_map(prepared);
        assert_eq!(core.free_pages(), free_pages);
        assert_eq!(core.free_leaf_attachments(), free_attachments);
        assert_eq!(core.query_perms(root, va), Ok(None));

        assert_eq!(
            core.resolve_device_page(owner, core.page_pool_gpa_base)
                .err(),
            Some(VmError::InvalidResidentPage)
        );
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn c4_leaf_index_counts_devices_and_aliases_beyond_physical_resident_capacity() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        let resident_base = 0x4000_0000;
        let device_base = 0x4100_0000;
        let alias_base = 0x4120_0000;
        let first_resident = ResolvedResidentPage::for_test(0);

        for index in 0..2048usize {
            let page = ResolvedResidentPage::for_test(index as u64);
            core.map_resident_4k(root, resident_base + (index as u64) * PAGE_SIZE, page, RW)
                .unwrap();
        }
        assert_eq!(
            core.query_resident(root, resident_base),
            Ok(Some(first_resident.resident_id()))
        );

        for index in 0..256usize {
            let owner = DevicePteOwner::new(index as u32 + 1, 1, index as u64 + 1).unwrap();
            let va = device_base + (index as u64) * PAGE_SIZE;
            let prepared = core.prepare_map_device_4k(root, va, owner, true).unwrap();
            let page = core
                .resolve_device_page(owner, 0x2000_0000 + (index as u64) * PAGE_SIZE)
                .unwrap();
            core.commit_prepared_device_map(prepared, page);
        }
        let last_device = DevicePteOwner::new(256, 1, 256).unwrap();
        assert_eq!(
            core.query_device_owner(root, device_base + 255 * PAGE_SIZE),
            Ok(Some(last_device))
        );

        for index in 0..11usize {
            core.map_resident_4k(
                root,
                alias_base + (index as u64) * PAGE_SIZE,
                first_resident,
                RW,
            )
            .unwrap();
        }
        assert_eq!(
            core.query_resident(root, alias_base),
            Ok(Some(first_resident.resident_id()))
        );
        assert_eq!(
            core.free_leaf_attachments() as isize,
            PRODUCTION_VM_LEAF_ATTACHMENTS as isize - 2315
        );
    }

    #[test]
    fn aborting_prepared_mapping_restores_reserved_capacity_and_empty_path() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        let va = 0x4000_0000;
        let free = core.free_pages();
        let free_attachments = core.free_leaf_attachments();
        let shootdowns = core.test_translation_closures();
        let prepared = core
            .prepare_map_resident_4k(root, va, ResolvedResidentPage::for_test(78), RW)
            .unwrap();

        assert_eq!(core.query_perms(root, va), Ok(None));
        assert_eq!(core.free_pages(), free - 2);
        assert_eq!(core.free_leaf_attachments(), free_attachments - 1);

        core.abort_prepared_map(prepared);
        assert_eq!(core.query_perms(root, va), Ok(None));
        assert_eq!(core.free_pages(), free);
        assert_eq!(core.free_leaf_attachments(), free_attachments);
        assert_eq!(core.test_translation_closures(), shootdowns + 1);
    }

    #[test]
    fn distinct_prepared_mappings_reserve_distinct_slots_and_duplicate_target_is_rejected() {
        let mut core = VmCore::<5, 2>::new();
        let (root, _) = alloc_space(&mut core);
        let first_va = 0x4000_0000;
        let second_va = first_va + PAGE_SIZE;
        let first = core
            .prepare_map_resident_4k(root, first_va, ResolvedResidentPage::for_test(79), RW)
            .unwrap();
        let second = core
            .prepare_map_resident_4k(root, second_va, ResolvedResidentPage::for_test(80), RW)
            .unwrap();

        assert_eq!(core.free_leaf_attachments(), 0);
        assert!(matches!(
            core.prepare_map_resident_4k(root, first_va, ResolvedResidentPage::for_test(81), RW,),
            Err(VmError::AlreadyMapped)
        ));
        assert_eq!(core.query_perms(root, first_va), Ok(None));
        assert_eq!(core.query_perms(root, second_va), Ok(None));

        core.commit_prepared_map(second);
        core.commit_prepared_map(first);
        assert_eq!(core.query_perms(root, first_va), Ok(Some(RW)));
        assert_eq!(core.query_perms(root, second_va), Ok(Some(RW)));
    }

    #[test]
    fn attachment_exhaustion_does_not_build_an_unreserved_path() {
        let mut core = VmCore::<5, 1>::new();
        let (root, _) = alloc_space(&mut core);
        let first = core
            .prepare_map_resident_4k(root, 0x4000_0000, ResolvedResidentPage::for_test(82), RW)
            .unwrap();
        let free = core.free_pages();
        let unrelated_va = 0x8000_0000;

        assert!(matches!(
            core.prepare_map_resident_4k(
                root,
                unrelated_va,
                ResolvedResidentPage::for_test(83),
                RW,
            ),
            Err(VmError::AttachmentExhausted)
        ));
        assert_eq!(core.free_pages(), free);
        assert_eq!(core.query_perms(root, unrelated_va), Ok(None));

        core.abort_prepared_map(first);
    }

    #[test]
    fn retired_table_slots_are_not_reported_as_free_capacity() {
        let mut core = VmCore::<2>::new();
        core.meta[0].generation = u32::MAX;
        assert_eq!(core.free_pages(), 1);
        let (root, _) = alloc_space(&mut core);
        assert_eq!(root.index, 1);
        assert_eq!(core.free_pages(), 0);
        assert_eq!(core.alloc_root(), Err(VmError::PoolExhausted));
    }

    #[test]
    fn root_release_cannot_bypass_resident_attachment_gate() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        core.map_4k(root, 0x4000_0000, RW).unwrap();
        let free = core.free_pages();
        assert_eq!(core.free_root(root), Err(VmError::LeafAttached));
        assert_eq!(
            core.free_pages(),
            free,
            "failed release must be effect-free"
        );
        assert_eq!(core.query_perms(root, 0x4000_0000), Ok(Some(RW)));
    }

    #[test]
    fn prepare_detach_resident_root_accepts_empty_root_without_effect() {
        let mut core = Core::new();
        let (root, asid) = alloc_space(&mut core);
        let free_pages = core.free_pages();
        let free_attachments = core.free_leaf_attachments();
        let shootdowns = core.test_translation_closures();

        let prepared = core.prepare_detach_resident_root(root).unwrap();
        assert_eq!(prepared.root(), root);
        assert_eq!(prepared.asid(), asid);
        assert_eq!(prepared.target_harts(), 0);
        assert_eq!(prepared.leaf_count(), 0);
        assert_ne!(prepared.leaf_digest(), [0; 32]);
        assert_eq!(core.free_pages(), free_pages);
        assert_eq!(core.free_leaf_attachments(), free_attachments);
        assert_eq!(core.test_translation_closures(), shootdowns);

        let fact = core.commit_prepared_detach_resident_root(prepared);
        assert_eq!(fact.root(), root);
        assert_eq!(fact.asid(), asid);
        assert_eq!(fact.target_harts(), 0);
        assert_eq!(fact.leaf_count(), 0);
        assert_ne!(fact.leaf_digest(), [0; 32]);
        assert_eq!(core.first_4k_leaf(root), Ok(None));
        assert_eq!(core.test_translation_closures(), shootdowns + 1);
        assert_eq!(core.test_last_shootdown_harts(), 0);
        core.free_root(root).unwrap();
        core.release_asid(asid).unwrap();
    }

    #[test]
    fn commit_prepared_detach_resident_root_closes_all_leaves_with_one_shootdown() {
        let mut core = Core::new();
        let (root, asid) = alloc_space(&mut core);
        core.adopt_schedulable_harts(0b0101).unwrap();
        assert!(core.execution_inactive());
        assert!(core.execution_closed());
        core.switch_asid(None, Some(asid), 0, || {}).unwrap();
        core.switch_asid(None, Some(asid), 2, || {}).unwrap();
        assert!(!core.execution_inactive());
        let first = 0x4000_0000;
        let second = first + PAGE_SIZE;
        let third = second + PAGE_SIZE;
        core.map_4k(root, first, RW).unwrap();
        core.map_4k(root, second, RO).unwrap();
        core.map_4k(root, third, RX).unwrap();
        core.switch_asid(Some(asid), None, 0, || {}).unwrap();
        core.switch_asid(Some(asid), None, 2, || {}).unwrap();
        let map_shootdowns = core.test_translation_closures();

        let prepared = core.prepare_detach_resident_root(root).unwrap();
        assert_eq!(prepared.asid(), asid);
        assert_eq!(prepared.target_harts(), 0b0101);
        assert_eq!(prepared.leaf_count(), 3);
        let prepared_digest = prepared.leaf_digest();
        assert_eq!(core.query_perms(root, first), Ok(Some(RW)));
        assert_eq!(core.query_perms(root, second), Ok(Some(RO)));
        assert_eq!(core.query_perms(root, third), Ok(Some(RX)));

        let fact = core.commit_prepared_detach_resident_root(prepared);
        assert_eq!(fact.root(), root);
        assert_eq!(fact.asid(), asid);
        assert_eq!(fact.target_harts(), 0b0101);
        assert_eq!(fact.leaf_count(), 3);
        assert_eq!(fact.leaf_digest(), prepared_digest);
        assert_eq!(core.query_perms(root, first), Ok(None));
        assert_eq!(core.query_perms(root, second), Ok(None));
        assert_eq!(core.query_perms(root, third), Ok(None));
        assert_eq!(core.first_4k_leaf(root), Ok(None));
        assert_eq!(core.test_translation_closures(), map_shootdowns + 1);
        assert_eq!(core.test_last_shootdown_harts(), 0b0101);
        assert_eq!(core.asid_bindings[0].resident_harts, 0);
        core.free_root(root).unwrap();
        core.release_asid(asid).unwrap();
    }

    #[test]
    fn prepare_detach_resident_root_rejects_active_address_space() {
        let mut core = Core::new();
        let (root, asid) = alloc_space(&mut core);
        core.adopt_schedulable_harts(0b1).unwrap();
        core.switch_asid(None, Some(asid), 0, || {}).unwrap();
        core.map_4k(root, 0x4000_0000, RW).unwrap();
        let shootdowns = core.test_translation_closures();

        assert!(matches!(
            core.prepare_detach_resident_root(root),
            Err(VmError::AddressSpaceActive)
        ));
        assert_eq!(core.query_perms(root, 0x4000_0000), Ok(Some(RW)));
        assert_eq!(core.test_translation_closures(), shootdowns);

        core.switch_asid(Some(asid), None, 0, || {}).unwrap();
        assert!(core.execution_inactive());
        assert!(!core.execution_closed());
        assert_eq!(core.asid_bindings[0].resident_harts, 0b0001);
        core.unmap_4k(root, 0x4000_0000).unwrap();
        core.free_root(root).unwrap();
        core.release_asid(asid).unwrap();
    }

    #[test]
    fn prepare_detach_resident_root_rejects_hidden_leaf_reservation() {
        let mut core = Core::new();
        let (root, asid) = alloc_space(&mut core);
        let resident = ResolvedResidentPage::for_test(0x5d0);
        let reservation = core
            .reserve_resident_leaf(root, 0x4000_0000, resident.id, RW)
            .unwrap();
        let free_pages = core.free_pages();
        let free_attachments = core.free_leaf_attachments();

        assert!(matches!(
            core.prepare_detach_resident_root(root),
            Err(VmError::Corrupt)
        ));
        assert_eq!(core.query_perms(root, 0x4000_0000), Ok(None));
        assert_eq!(core.free_pages(), free_pages);
        assert_eq!(core.free_leaf_attachments(), free_attachments);

        core.abort_leaf_reservation(reservation);
        core.free_root(root).unwrap();
        core.release_asid(asid).unwrap();
    }

    #[test]
    fn prepare_detach_resident_root_fails_closed_on_device_leaf() {
        let mut core = Core::new();
        let (root, asid) = alloc_space(&mut core);
        let owner = DevicePteOwner::new(1, 1, 1).unwrap();
        let prepared = core
            .prepare_map_device_4k(root, 0x4000_0000, owner, true)
            .unwrap();
        let page = ResolvedDevicePage::new(owner, 0x9000_0000).unwrap();
        core.commit_prepared_device_map(prepared, page);
        let shootdowns = core.test_translation_closures();

        assert!(matches!(
            core.prepare_detach_resident_root(root),
            Err(VmError::LeafOwnerMismatch)
        ));
        assert_eq!(core.query_device_owner(root, 0x4000_0000), Ok(Some(owner)));
        assert_eq!(core.test_translation_closures(), shootdowns);

        core.unmap_device_4k(root, 0x4000_0000, owner).unwrap();
        core.free_root(root).unwrap();
        core.release_asid(asid).unwrap();
    }

    #[test]
    fn prepare_detach_resident_root_fails_closed_on_corrupt_attachment() {
        let mut core = Core::new();
        let (root, asid) = alloc_space(&mut core);
        let va = 0x4000_0000;
        core.map_4k(root, va, RW).unwrap();
        let shootdowns = core.test_translation_closures();
        let (table, slot) = core.walk_read(root, va).unwrap().unwrap();
        let (index, original) = core.leaf_attachment(table, slot).unwrap().unwrap();
        core.leaf_attachments[index].location = LeafAttachment::EMPTY_LOCATION;

        assert!(matches!(
            core.prepare_detach_resident_root(root),
            Err(VmError::Corrupt)
        ));
        assert_eq!(core.query_resident(root, va), Err(VmError::Corrupt));
        assert_eq!(core.test_translation_closures(), shootdowns);

        core.leaf_attachments[index] = original;
        assert!(core.leaf_attachments[index].matches(table, slot));
        core.unmap_4k(root, va).unwrap();
        core.free_root(root).unwrap();
        core.release_asid(asid).unwrap();
    }

    #[test]
    fn exact_hart_residency_survives_switch_out_until_acknowledged_shootdown() {
        let mut core = Core::new();
        let (root, asid) = alloc_space(&mut core);

        assert_eq!(
            core.switch_asid(None, Some(asid), 0, || {}),
            Err(VmError::HartDomainUninitialized)
        );
        assert_eq!(core.adopt_schedulable_harts(0b0101), Ok(()));
        assert_eq!(core.adopt_schedulable_harts(0b0101), Err(VmError::Corrupt));
        assert_eq!(
            core.switch_asid(None, Some(asid), 1, || {}),
            Err(VmError::InvalidHart)
        );

        core.switch_asid(None, Some(asid), 0, || {}).unwrap();
        core.switch_asid(None, Some(asid), 2, || {}).unwrap();
        assert_eq!(core.asid_bindings[0].active_harts, 0b0101);
        assert_eq!(core.asid_bindings[0].resident_harts, 0b0101);
        assert_eq!(core.free_root(root), Err(VmError::AddressSpaceActive));

        core.switch_asid(Some(asid), None, 2, || {}).unwrap();
        assert_eq!(core.asid_bindings[0].active_harts, 0b0001);
        assert_eq!(
            core.asid_bindings[0].resident_harts, 0b0101,
            "switch-out must not erase possible stale translations"
        );

        core.map_4k(root, 0x4000_0000, RW).unwrap();
        assert_eq!(core.test_last_shootdown_harts(), 0b0101);
        assert_eq!(
            core.asid_bindings[0].resident_harts, 0b0001,
            "successful acknowledgement closes inactive residency only"
        );

        core.switch_asid(Some(asid), None, 0, || {}).unwrap();
        core.unmap_4k(root, 0x4000_0000).unwrap();
        assert_eq!(core.test_last_shootdown_harts(), 0b0001);
        assert_eq!(core.asid_bindings[0].resident_harts, 0);
        core.free_root(root).unwrap();
        core.release_asid(asid).unwrap();
    }

    #[test]
    fn direct_asid_switch_has_one_hardware_edge_and_one_active_owner() {
        let mut core = Core::new();
        let (first_root, first_asid) = alloc_space(&mut core);
        let (second_root, second_asid) = alloc_space(&mut core);
        core.adopt_schedulable_harts(0b1).unwrap();

        let mut hardware_edges = 0;
        core.switch_asid(None, Some(first_asid), 0, || hardware_edges += 1)
            .unwrap();
        assert_eq!(hardware_edges, 1);
        assert_eq!(core.hart_active_asids[0], first_asid);

        core.switch_asid(Some(first_asid), Some(second_asid), 0, || {
            hardware_edges += 1
        })
        .unwrap();
        assert_eq!(hardware_edges, 2);
        let first_slot = core.asid_live_slot(first_asid).unwrap().unwrap();
        let second_slot = core.asid_live_slot(second_asid).unwrap().unwrap();
        assert_eq!(core.asid_bindings[first_slot].active_harts, 0);
        assert_eq!(core.asid_bindings[first_slot].resident_harts, 0b1);
        assert_eq!(core.asid_bindings[second_slot].active_harts, 0b1);
        assert_eq!(core.asid_bindings[second_slot].resident_harts, 0b1);
        assert_eq!(core.hart_active_asids[0], second_asid);

        assert_eq!(
            core.switch_asid(Some(first_asid), None, 0, || hardware_edges += 1),
            Err(VmError::InvalidHart)
        );
        assert_eq!(hardware_edges, 2, "failed preflight must not touch satp");
        core.switch_asid(Some(second_asid), Some(second_asid), 0, || {
            hardware_edges += 1
        })
        .unwrap();
        assert_eq!(
            hardware_edges, 2,
            "same-AS Thread switch does not rewrite satp"
        );

        core.switch_asid(Some(second_asid), None, 0, || hardware_edges += 1)
            .unwrap();
        assert_eq!(hardware_edges, 3);
        assert_eq!(core.hart_active_asids[0], 0);
        core.free_root(first_root).unwrap();
        core.release_asid(first_asid).unwrap();
        core.free_root(second_root).unwrap();
        core.release_asid(second_asid).unwrap();
    }

    #[test]
    fn prepared_asid_switch_is_read_only_until_one_infallible_commit() {
        let mut core = Core::new();
        let (first_root, first_asid) = alloc_space(&mut core);
        let (second_root, second_asid) = alloc_space(&mut core);
        core.adopt_schedulable_harts(0b1).unwrap();
        core.switch_asid(None, Some(first_asid), 0, || {}).unwrap();

        let first_slot = core.asid_live_slot(first_asid).unwrap().unwrap();
        let second_slot = core.asid_live_slot(second_asid).unwrap().unwrap();
        let before = (
            core.hart_active_asids,
            core.asid_bindings[first_slot],
            core.asid_bindings[second_slot],
            core.translation_closures,
            core.icache_syncs,
        );
        let prepared = core
            .preflight_asid_switch(Some(first_asid), Some(second_asid), 0)
            .unwrap();
        assert_eq!(
            (
                core.hart_active_asids,
                core.asid_bindings[first_slot],
                core.asid_bindings[second_slot],
                core.translation_closures,
                core.icache_syncs,
            ),
            before,
            "preflight must not publish VM or scheduler truth"
        );

        let mut hardware_edges = 0;
        core.commit_prepared_asid_switch(prepared, || hardware_edges += 1);
        assert_eq!(hardware_edges, 1);
        assert_eq!(core.hart_active_asids[0], second_asid);
        assert_eq!(core.asid_bindings[first_slot].active_harts, 0);
        assert_eq!(core.asid_bindings[second_slot].active_harts, 0b1);

        core.switch_asid(Some(second_asid), None, 0, || {}).unwrap();
        core.free_root(first_root).unwrap();
        core.release_asid(first_asid).unwrap();
        core.free_root(second_root).unwrap();
        core.release_asid(second_asid).unwrap();
    }

    #[test]
    fn executable_publication_and_first_activation_close_exact_icache_targets() {
        let mut core = Core::new();
        let (root, asid) = alloc_space(&mut core);
        core.adopt_schedulable_harts(0b0101).unwrap();

        // No hart has run this AddressSpace yet, so mapping publication has an empty
        // target set. First activation must still fence the entering hart.
        core.map_4k(root, 0x4000_0000, RX).unwrap();
        assert_eq!(core.test_last_icache_harts(), 0);
        core.switch_asid(None, Some(asid), 2, || {}).unwrap();
        assert_eq!(core.test_last_icache_harts(), 0b0100);

        core.switch_asid(Some(asid), None, 2, || {}).unwrap();
        core.protect_4k(root, 0x4000_0000, RW).unwrap();
        assert_eq!(core.test_last_shootdown_harts(), 0b0100);
        core.unmap_4k(root, 0x4000_0000).unwrap();
        core.free_root(root).unwrap();
        core.release_asid(asid).unwrap();
    }

    #[test]
    fn resident_gpa_cannot_alias_the_page_table_pool() {
        let mut core = Core::new();
        let (root, _) = alloc_space(&mut core);
        let id = ResidentPageId::new(1, 1).unwrap();
        let page = ResolvedResidentPage::new(id, core.page_pool_gpa_base).unwrap();
        assert_eq!(
            core.map_resident_4k(root, 0x4000_0000, page, RW),
            Err(VmError::InvalidResidentPage)
        );
        assert_eq!(
            core.free_pages(),
            31,
            "invalid page must not allocate tables"
        );
    }

    #[test]
    fn exhausted_active_asid_ledger_never_reuses_a_live_identifier() {
        let mut core = VmCore::<3, 1, 2>::new();
        let _ = alloc_space(&mut core);
        core.set_next_asid_for_test(u16::MAX);
        let _ = alloc_space(&mut core);
        let root = core.alloc_root().unwrap();
        let before = core.asid_bindings;
        // 命名空间仍有空值，但 bounded live ledger 已满；不得覆盖任一 live ASID。
        assert_eq!(core.alloc_asid(root), Err(VmError::AsidExhausted));
        assert_eq!(core.asid_bindings, before);
        assert_eq!(core.free_root(root), Ok(()));
    }

    #[test]
    fn duplicate_active_asid_is_corruption_and_has_no_release_effect() {
        let mut core = VmCore::<3, 1, 3>::new();
        let root0 = core.alloc_root().unwrap();
        let root1 = core.alloc_root().unwrap();
        let candidate = core.alloc_root().unwrap();
        core.asid_bindings = [
            AsidBinding {
                asid: 7,
                root: Some(root0),
                active_harts: 0,
                resident_harts: 0,
            },
            AsidBinding {
                asid: 7,
                root: Some(root1),
                active_harts: 0,
                resident_harts: 0,
            },
            AsidBinding::EMPTY,
        ];
        core.next_asid_hint = 7;
        let before = core.asid_bindings;
        let shootdowns = core.test_translation_closures();

        assert_eq!(core.preflight_release_asid(7), Err(VmError::Corrupt));
        assert_eq!(core.release_asid(7), Err(VmError::Corrupt));
        assert_eq!(core.alloc_asid(candidate), Err(VmError::Corrupt));
        assert_eq!(core.asid_bindings, before);
        assert_eq!(core.test_translation_closures(), shootdowns);
    }

    #[test]
    fn aliased_or_cyclic_page_table_tree_cannot_partially_release_storage() {
        let mut aliased = VmCore::<3, 1, 1>::new();
        let (root, _) = alloc_space(&mut aliased);
        let child = aliased.alloc_page().unwrap();
        let child_gpa = aliased.table_gpa(child.index as usize).unwrap();
        let entry = ((child_gpa >> 12) << 10) | PTE_V;
        let root_index = aliased.page_index(root).unwrap();
        aliased.pages[root_index][0] = entry;
        aliased.pages[root_index][1] = entry;
        let free = aliased.free_pages();
        let pages = aliased.pages;
        let allocated = aliased.meta.map(|meta| meta.allocated);
        let shootdowns = aliased.test_translation_closures();
        assert_eq!(aliased.free_root(root), Err(VmError::Corrupt));
        assert_eq!(
            aliased.free_pages(),
            free,
            "preflight failure is effect-free"
        );
        assert_eq!(aliased.pages, pages);
        assert_eq!(aliased.meta.map(|meta| meta.allocated), allocated);
        assert_eq!(aliased.test_translation_closures(), shootdowns);

        let mut cyclic = VmCore::<1, 1, 1>::new();
        let (root, _) = alloc_space(&mut cyclic);
        let root_index = cyclic.page_index(root).unwrap();
        let root_gpa = cyclic.table_gpa(root_index).unwrap();
        cyclic.pages[root_index][0] = ((root_gpa >> 12) << 10) | PTE_V;
        let pages = cyclic.pages;
        let allocated = cyclic.meta.map(|meta| meta.allocated);
        let shootdowns = cyclic.test_translation_closures();
        assert_eq!(cyclic.free_root(root), Err(VmError::Corrupt));
        assert_eq!(cyclic.free_pages(), 0);
        assert_eq!(cyclic.pages, pages);
        assert_eq!(cyclic.meta.map(|meta| meta.allocated), allocated);
        assert_eq!(cyclic.test_translation_closures(), shootdowns);
    }

    #[test]
    fn leaf_location_probes_survive_collision_holes_and_slot_reuse() {
        let mut core = VmCore::<4, 8>::new();
        let (root, _) = alloc_space(&mut core);
        let first = 0x4000_0000;
        core.map_4k(root, first, RW).unwrap();
        let (table, slot) = core.walk_read(root, first).unwrap().unwrap();
        let bucket = VmCore::<4, 8>::leaf_attachment_bucket(table, slot);
        let other = (1..PT_ENTRIES).find(|candidate|
            VmCore::<4, 8>::leaf_attachment_bucket(table, *candidate) == bucket).unwrap();
        let second = first + other as u64 * PAGE_SIZE;
        core.map_4k(root, second, RW).unwrap();
        let expected = core.query_resident(root, second).unwrap();
        assert!(core.leaf_probe_span >= 2);
        core.unmap_4k(root, first).unwrap();
        assert_eq!(core.query_resident(root, second), Ok(expected));
        core.map_4k(root, first, RW).unwrap();
        assert_eq!(core.query_resident(root, second), Ok(expected));
        assert_eq!(core.map_4k(root, second, RW), Err(VmError::AlreadyMapped));
    }

    #[test]
    fn duplicate_or_malformed_leaf_attachment_fails_closed() {
        let mut duplicate = VmCore::<4, 2>::new();
        let (root, _) = alloc_space(&mut duplicate);
        let va = 0x4000_0000;
        duplicate.map_4k(root, va, RW).unwrap();
        let (table, slot) = duplicate.walk_read(root, va).unwrap().unwrap();
        let (_, attachment) = duplicate.leaf_attachment(table, slot).unwrap().unwrap();
        let spare = duplicate
            .leaf_attachments
            .iter()
            .position(|candidate| candidate.is_empty())
            .unwrap();
        duplicate.leaf_attachments[spare] = attachment;
        // Include both injected records in the corrupted location index.
        duplicate.leaf_probe_span = duplicate.leaf_attachments.len();
        assert_eq!(duplicate.query_resident(root, va), Err(VmError::Corrupt));

        let mut malformed = VmCore::<4, 1>::new();
        let (root, _) = alloc_space(&mut malformed);
        malformed.map_4k(root, va, RW).unwrap();
        malformed.leaf_attachments[0].location = LeafAttachment::EMPTY_LOCATION;
        assert_eq!(malformed.query_resident(root, va), Err(VmError::Corrupt));

        // A query checks its own mapping; unrelated kernel metadata is not its input.
        // Full root teardown still validates every mapping it is about to retire.
        let mut isolated = VmCore::<4, 2>::new();
        let (root, _) = alloc_space(&mut isolated);
        isolated.map_4k(root, va, RW).unwrap();
        isolated.map_4k(root, va + PAGE_SIZE, RW).unwrap();
        let first = isolated.query_resident(root, va).unwrap();
        let (table, slot) = isolated.walk_read(root, va + PAGE_SIZE).unwrap().unwrap();
        let (index, _) = isolated.leaf_attachment(table, slot).unwrap().unwrap();
        isolated.leaf_attachments[index].owner = LeafOwner::Empty;
        assert_eq!(isolated.query_resident(root, va), Ok(first));
        assert_eq!(isolated.query_resident(root, va + PAGE_SIZE), Err(VmError::Corrupt));
        let before_pages = isolated.pages;
        assert!(matches!(isolated.prepare_detach_resident_root(root), Err(VmError::Corrupt)));
        assert_eq!(isolated.pages, before_pages);
    }

    #[test]
    fn same_root_table_alias_rejects_detach_before_any_effect() {
        let mut core = VmCore::<8, 4, 2>::new();
        let (root, _) = alloc_space(&mut core);
        let va = 0x4000;
        core.map_4k(root, va, RW).unwrap();
        let root_index = core.page_index(root).unwrap();
        let mid = core.live_child(core.pages[root_index][0]).unwrap();
        core.pages[mid][1] = core.pages[mid][0];
        let pages = core.pages;
        let attachments = core.leaf_attachments.map(|a| (a.owner, a.location));
        let closures = core.test_translation_closures();

        assert!(matches!(
            core.prepare_detach_resident_root(root),
            Err(VmError::Corrupt)
        ));
        assert_eq!(core.pages, pages);
        assert_eq!(
            core.leaf_attachments.map(|a| (a.owner, a.location)),
            attachments
        );
        assert_eq!(core.test_translation_closures(), closures);
        assert_eq!(core.query_perms(root, va), Ok(Some(RW)));
        assert_eq!(core.query_perms(root, va + L1_SPAN), Ok(Some(RW)));
    }

    #[test]
    fn independent_tables_may_map_the_same_resident_page() {
        let mut core = VmCore::<8, 4, 2>::new();
        let (root, _) = alloc_space(&mut core);
        let va = 0x4000;
        let page = ResolvedResidentPage::for_test(0x5d0);
        core.map_resident_4k(root, va, page, RW).unwrap();
        core.map_resident_4k(root, va + L1_SPAN, page, RW).unwrap();

        let prepared = core.prepare_detach_resident_root(root).unwrap();
        assert_eq!(prepared.leaf_count(), 2);
        let fact = core.commit_prepared_detach_resident_root(prepared);
        assert_eq!(fact.leaf_count(), 2);
        assert_eq!(core.query_perms(root, va), Ok(None));
        assert_eq!(core.query_perms(root, va + L1_SPAN), Ok(None));
    }

    #[test]
    fn detach_commit_rechecks_table_topology_before_retiring_a_leaf() {
        let mut core = VmCore::<8, 4, 2>::new();
        let (root, _) = alloc_space(&mut core);
        let va = 0x4000;
        core.map_4k(root, va, RW).unwrap();
        let prepared = core.prepare_detach_resident_root(root).unwrap();
        let root_index = core.page_index(root).unwrap();
        let mid = core.live_child(core.pages[root_index][0]).unwrap();
        core.pages[mid][1] = core.pages[mid][0];
        let pages = core.pages;
        let attachments = core.leaf_attachments.map(|a| (a.owner, a.location));
        let closures = core.test_translation_closures();

        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            core.commit_prepared_detach_resident_root(prepared);
        }));
        assert!(failed.is_err());
        assert_eq!(core.pages, pages);
        assert_eq!(
            core.leaf_attachments.map(|a| (a.owner, a.location)),
            attachments
        );
        assert_eq!(core.test_translation_closures(), closures);
        assert_eq!(core.query_perms(root, va), Ok(Some(RW)));
    }

    #[test]
    fn cross_root_table_alias_rejects_detach_without_changing_active_peer() {
        let mut core = VmCore::<8, 4, 2>::new();
        core.adopt_schedulable_harts(1).unwrap();
        let (target, _) = alloc_space(&mut core);
        let (peer, peer_asid) = alloc_space(&mut core);
        let va = 0x4000;
        core.map_4k(peer, va, RW).unwrap();
        core.switch_asid(None, Some(peer_asid), 0, || {}).unwrap();
        let target_index = core.page_index(target).unwrap();
        let peer_index = core.page_index(peer).unwrap();
        core.pages[target_index][0] = core.pages[peer_index][0];
        let pages = core.pages;
        let attachments = core.leaf_attachments.map(|a| (a.owner, a.location));
        let closures = core.test_translation_closures();

        assert!(matches!(
            core.prepare_detach_resident_root(target),
            Err(VmError::Corrupt)
        ));
        assert_eq!(core.pages, pages);
        assert_eq!(
            core.leaf_attachments.map(|a| (a.owner, a.location)),
            attachments
        );
        assert_eq!(core.query_perms(peer, va), Ok(Some(RW)));
        assert_eq!(core.active_harts_for_root(peer), Ok(1));
        assert_eq!(core.test_translation_closures(), closures);
    }

    #[test]
    fn cross_root_empty_table_alias_rejects_free_before_storage_release() {
        let mut core = VmCore::<8, 4, 2>::new();
        core.adopt_schedulable_harts(1).unwrap();
        let (target, _) = alloc_space(&mut core);
        let (peer, peer_asid) = alloc_space(&mut core);
        let child = core.alloc_page().unwrap();
        let entry = ((core.table_gpa(child.index as usize).unwrap() >> 12) << 10) | PTE_V;
        let target_index = core.page_index(target).unwrap();
        let peer_index = core.page_index(peer).unwrap();
        core.pages[target_index][0] = entry;
        core.pages[peer_index][0] = entry;
        core.switch_asid(None, Some(peer_asid), 0, || {}).unwrap();
        let pages = core.pages;
        let free = core.free_pages();
        let closures = core.test_translation_closures();

        assert_eq!(core.free_root(target), Err(VmError::Corrupt));
        assert_eq!(core.pages, pages);
        assert_eq!(core.free_pages(), free);
        assert_eq!(core.query_perms(peer, 0x4000), Ok(None));
        assert_eq!(core.active_harts_for_root(peer), Ok(1));
        assert_eq!(core.test_translation_closures(), closures);
    }

    fn bound_peer_root_as_child_is_rejected(peer_active: bool) {
        let mut core = VmCore::<4, 1, 2>::new();
        core.adopt_schedulable_harts(1).unwrap();
        let (target, target_asid) = alloc_space(&mut core);
        let (peer, peer_asid) = alloc_space(&mut core);
        core.switch_asid(None, Some(peer_asid), 0, || {}).unwrap();
        if !peer_active {
            core.switch_asid(Some(peer_asid), None, 0, || {}).unwrap();
        }
        let target_index = core.page_index(target).unwrap();
        let peer_index = core.page_index(peer).unwrap();
        let peer_gpa = core.table_gpa(peer_index).unwrap();
        core.pages[target_index][0] = ((peer_gpa >> 12) << 10) | PTE_V;
        let pages = core.pages;
        let meta = core.meta.map(|page| (page.generation, page.allocated));
        let bindings = core.asid_bindings;
        let free = core.free_pages();
        let closures = core.test_translation_closures();
        let last_harts = core.test_last_shootdown_harts();

        assert!(matches!(
            core.prepare_detach_resident_root(target),
            Err(VmError::Corrupt)
        ));
        assert_eq!(core.free_root(target), Err(VmError::Corrupt));
        assert_eq!(core.pages, pages);
        assert_eq!(
            core.meta.map(|page| (page.generation, page.allocated)),
            meta
        );
        assert_eq!(core.asid_bindings, bindings);
        assert_eq!(core.free_pages(), free);
        assert_eq!(core.test_translation_closures(), closures);
        assert_eq!(core.test_last_shootdown_harts(), last_harts);
        assert_eq!(core.page_index(peer), Ok(peer_index));
        assert_eq!(core.active_harts_for_root(peer), Ok(u64::from(peer_active)));
        assert_eq!(core.query_perms(peer, 0x4000), Ok(None));

        // Independent bound roots remain valid after the corrupt link is removed. Reclaiming
        // target must not close the peer's active or resident translation set.
        core.pages[target_index][0] = 0;
        let peer_binding = core.asid_bindings[core.asid_slot_for_root(peer).unwrap().unwrap()];
        let prepared = core.prepare_detach_resident_root(target).unwrap();
        core.commit_prepared_detach_resident_root(prepared);
        core.free_root(target).unwrap();
        core.release_asid(target_asid).unwrap();
        assert_eq!(
            core.asid_bindings[core.asid_slot_for_root(peer).unwrap().unwrap()],
            peer_binding
        );
        assert_eq!(core.page_index(peer), Ok(peer_index));
    }

    #[test]
    fn active_peer_root_binding_cannot_become_a_local_child() {
        bound_peer_root_as_child_is_rejected(true);
    }

    #[test]
    fn inactive_resident_peer_root_binding_cannot_become_a_local_child() {
        bound_peer_root_as_child_is_rejected(false);
    }

    #[test]
    fn stale_peer_root_binding_at_a_local_child_index_fails_closed() {
        let mut core = VmCore::<4, 1, 2>::new();
        let (target, _) = alloc_space(&mut core);
        let child = core.alloc_page().unwrap();
        let target_index = core.page_index(target).unwrap();
        let child_gpa = core.table_gpa(child.index as usize).unwrap();
        core.pages[target_index][0] = ((child_gpa >> 12) << 10) | PTE_V;
        core.asid_bindings[1] = AsidBinding {
            asid: 2,
            root: Some(TableRef {
                index: child.index,
                generation: child.generation + 1,
            }),
            active_harts: 0,
            resident_harts: 0,
        };
        let pages = core.pages;
        let meta = core.meta.map(|page| (page.generation, page.allocated));
        let bindings = core.asid_bindings;

        assert!(matches!(
            core.prepare_detach_resident_root(target),
            Err(VmError::Corrupt)
        ));
        assert_eq!(core.free_root(target), Err(VmError::Corrupt));
        assert_eq!(core.pages, pages);
        assert_eq!(
            core.meta.map(|page| (page.generation, page.allocated)),
            meta
        );
        assert_eq!(core.asid_bindings, bindings);
    }

    #[test]
    fn detach_commit_rechecks_peer_root_binding_before_any_effect() {
        let mut core = VmCore::<4, 1, 2>::new();
        let (target, _) = alloc_space(&mut core);
        let (peer, _) = alloc_space(&mut core);
        let prepared = core.prepare_detach_resident_root(target).unwrap();
        let target_index = core.page_index(target).unwrap();
        let peer_index = core.page_index(peer).unwrap();
        let peer_gpa = core.table_gpa(peer_index).unwrap();
        core.pages[target_index][0] = ((peer_gpa >> 12) << 10) | PTE_V;
        let pages = core.pages;
        let meta = core.meta.map(|page| (page.generation, page.allocated));
        let bindings = core.asid_bindings;
        let closures = core.test_translation_closures();

        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            core.commit_prepared_detach_resident_root(prepared);
        }));
        assert!(failed.is_err());
        assert_eq!(core.pages, pages);
        assert_eq!(
            core.meta.map(|page| (page.generation, page.allocated)),
            meta
        );
        assert_eq!(core.asid_bindings, bindings);
        assert_eq!(core.test_translation_closures(), closures);
        assert_eq!(core.page_index(peer), Ok(peer_index));
    }

    #[test]
    fn fourth_level_local_table_is_not_an_sv39_tree() {
        let mut core = VmCore::<4, 1, 1>::new();
        let (root, _) = alloc_space(&mut core);
        let mid = core.alloc_page().unwrap();
        let leaf = core.alloc_page().unwrap();
        let extra = core.alloc_page().unwrap();
        let root_index = core.page_index(root).unwrap();
        for (parent, child) in [
            (root_index, mid),
            (mid.index as usize, leaf),
            (leaf.index as usize, extra),
        ] {
            let gpa = core.table_gpa(child.index as usize).unwrap();
            core.pages[parent][0] = ((gpa >> 12) << 10) | PTE_V;
        }
        let pages = core.pages;
        assert!(matches!(
            core.prepare_detach_resident_root(root),
            Err(VmError::Corrupt)
        ));
        assert_eq!(core.free_root(root), Err(VmError::Corrupt));
        assert_eq!(core.pages, pages);
    }

    #[test]
    fn nonzero_invalid_pte_is_not_treated_as_an_empty_slot() {
        let mut core = VmCore::<3, 1>::new();
        let (root, _) = alloc_space(&mut core);
        let root_index = core.page_index(root).unwrap();
        let free = core.free_pages();
        core.pages[root_index][0] = PTE_R;

        assert_eq!(core.query_perms(root, 0), Err(VmError::Corrupt));
        assert_eq!(core.free_root(root), Err(VmError::Corrupt));
        assert_eq!(core.free_pages(), free);
        assert_eq!(core.page_index(root), Ok(root_index));
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn retained_resident_leaf_walk_is_root_scoped_and_effect_free() {
        let mut core = VmCore::<12, 8, 4>::new();
        let (root, _) = alloc_space(&mut core);
        let (other_root, _) = alloc_space(&mut core);
        let first_va = 0x4000_0000;
        let second_va = first_va + PAGE_SIZE;
        let other_va = first_va + 2 * L1_SPAN;
        let first = ResolvedResidentPage::for_test(0x5b0);
        let second = ResolvedResidentPage::for_test(0x5b1);
        let other = ResolvedResidentPage::for_test(0x5b2);
        for (target_root, va, page) in [
            (root, first_va, first),
            (root, second_va, second),
            (other_root, other_va, other),
        ] {
            let reservation = core.reserve_resident_leaf(target_root, va, page.id, RW).unwrap();
            core.retain_resident_leaf(reservation);
        }

        let pages = core.pages;
        let metadata = core.meta.map(|page| (page.generation, page.allocated));
        let bindings = core.asid_bindings;
        let free_pages = core.free_pages();
        let free_attachments = core.free_leaf_attachments();
        for (target_root, va, _) in [
            (root, first_va, first),
            (root, second_va, second),
            (other_root, other_va, other),
        ] {
            assert_eq!(core.query_perms(target_root, va), Ok(None));
            assert_eq!(core.query_resident(target_root, va), Ok(None));
        }

        let mut seen = std::vec::Vec::new();
        assert_eq!(
            core.for_each_retained_resident_leaf(root, &mut |va, page| {
                seen.push((va, page));
                Ok(())
            }),
            Ok(2)
        );
        assert_eq!(seen.len(), 2);
        assert!(seen.contains(&(first_va, first.id)));
        assert!(seen.contains(&(second_va, second.id)));
        assert_eq!(core.pages, pages);
        assert_eq!(core.meta.map(|page| (page.generation, page.allocated)), metadata);
        assert_eq!(core.asid_bindings, bindings);
        assert_eq!(core.free_pages(), free_pages);
        assert_eq!(core.free_leaf_attachments(), free_attachments);
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn retained_resident_leaf_walk_rejects_unretained_resumed_and_live_entries() {
        let mut core = VmCore::<8, 8, 2>::new();
        let (root, _) = alloc_space(&mut core);
        let va = 0x4000_0000;
        let sibling_va = va + PAGE_SIZE;
        let retained = ResolvedResidentPage::for_test(0x5b3);
        let transient = ResolvedResidentPage::for_test(0x5b4);
        let live = ResolvedResidentPage::for_test(0x5b5);
        let retained_leaf = core.reserve_resident_leaf(root, va, retained.id, RW).unwrap();
        core.retain_resident_leaf(retained_leaf);

        let transient_leaf = core
            .reserve_resident_leaf(root, sibling_va, transient.id, RW)
            .unwrap();
        assert_eq!(
            core.for_each_retained_resident_leaf(root, &mut |_, _| Ok(())),
            Err(VmError::Corrupt)
        );
        core.abort_leaf_reservation(transient_leaf);
        assert_eq!(
            core.for_each_retained_resident_leaf(root, &mut |_, _| Ok(())),
            Ok(1)
        );

        let resumed = core
            .prepare_retained_resident_leaf(root, va, retained.id, RW)
            .unwrap();
        assert_eq!(
            core.for_each_retained_resident_leaf(root, &mut |_, _| Ok(())),
            Err(VmError::Corrupt)
        );
        core.abort_leaf_reservation(resumed);
        assert_eq!(
            core.for_each_retained_resident_leaf(root, &mut |_, _| Ok(())),
            Ok(1)
        );

        core.map_resident_4k(root, sibling_va, live, RW).unwrap();
        assert_eq!(
            core.for_each_retained_resident_leaf(root, &mut |_, _| Ok(())),
            Err(VmError::LeafAttached)
        );
        assert_eq!(core.query_perms(root, sibling_va), Ok(Some(RW)));
        assert_eq!(core.unmap_4k(root, sibling_va), Ok(live.id));
        assert_eq!(
            core.for_each_retained_resident_leaf(root, &mut |_, _| Ok(())),
            Ok(1)
        );
    }
}
