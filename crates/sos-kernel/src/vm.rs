//! MM-1：4KiB Sv39 VS 页表 primitive 与页表页池（`docs/roadmap/plan.md` §8）。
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
//! - 数据帧在本 slice 是池内单调分配的抽象帧身份（PTE PPN 字段），不是
//!   可解引用的物理帧；真实物理帧由 C3 MM 服务经 typed handle 注入。
//!   物理帧地址不进入任何公开接口或 wire（公共 ABI 只见 VA/权限位）。
//!
//! shootdown：单 hart 下 unmap/protect/整树释放都用全量 `sfence.vma`；
//! 可执行页物化/获得 X 权限后执行 `fence.i`。跨 hart shootdown 的
//! 请求/确认协议是 T5 扩展点，本 slice 不实现。
//!
//! host 与 RISC-V 同构：页池是静态数组 backing；`sfence.vma`/`fence.i`
//! 以 RISC-V asm 就位（`#[cfg(target_arch)]` 门控），host 路径为无副作用
//! 空实现（测试经 cfg(test) 计数器观察调用发生）。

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

/// PTE PPN 字段可容纳的最大抽象帧编号（Sv39 PPN 为 44 位）。
const MAX_ABSTRACT_FRAME: u64 = (1 << 44) - 1;

/// production 页表页池容量（`StartCommitAuthority` 的 const 泛型默认值）。
///
/// 推导：单个 AddressSpace 的最坏页表页数 = 1 个 L2 根 + 至多
/// `MAX_LAYOUT_MAPPINGS`(8) 个 L1（每条映射落在不同 1GiB 区域）+ 至多 8 个
/// L0（不同 2MiB 区域）= 17 页；production 并发 AddressSpace = 14
/// （`proc::MAX_PROCS`，`ADDRESS_SPACES`）；14 x 17 = 238，取整 240（余 2）。
/// 数据帧不占页池（抽象帧身份，见模块文档）。
pub const PRODUCTION_VM_POOL_PAGES: usize = 240;

/// Sv39 canonical VA 判定：bits 63..39 必须全部等于 bit 38。
pub const fn is_canonical_va(va: u64) -> bool {
    let top = va >> 39;
    if (va >> 38) & 1 == 1 {
        top == (1 << 25) - 1
    } else {
        top == 0
    }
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
    if !is_canonical_va(end - PAGE_SIZE) {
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
        let mut bits = PTE_U | PTE_A | PTE_D;
        if self.read {
            bits |= PTE_R;
        }
        if self.write {
            bits |= PTE_W;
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
    /// 页表句柄 generation 失效（页池复用防 ABA）。
    StaleTable,
    /// L1/L2 出现 leaf（2MiB/1GiB huge leaf，本 primitive 不创建不解释）。
    HugeLeaf,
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

/// MM-1 页表页池 + ASID/抽象帧分配器。
///
/// Wired+Pinned 语义在 M1 表达为静态保留页池：页池 backing 是结构体内的
/// 静态数组（host 与 RISC-V 同构），不迁移、不换出；分配/释放有界。
/// 中间表项（L2->L1、L1->L0 的非 leaf 项）的 PPN 字段编码页池 index；
/// 页池页到硬件物理地址的绑定在 C2-B satp 安装时建立。
///
/// `repr(align(4096))`：`pages` 每个元素恰好 4096 字节，池基址 4KiB 对齐后
/// 每一页表页天然 4KiB 对齐，`root_hpa` 可直接编码进 Sv39 satp PPN
///（QEMU 内核区恒等映射下 VA 即硬件物理地址；真实物理帧分配器替换点见 `root_hpa`）。
#[repr(C, align(4096))]
pub struct VmCore<const POOL_PAGES: usize> {
    pages: [[u64; PT_ENTRIES]; POOL_PAGES],
    meta: [PoolPageMeta; POOL_PAGES],
    /// 抽象数据帧单调计数（0 保留为无效）。
    next_frame: u64,
    /// ASID 单调分配（0 保留；复用只发生在 65535 次分配后的回绕，且任何
    /// 复用前旧 AddressSpace 必然已经 free_root + 全量 sfence）。
    next_asid: u16,
    /// 本实例执行的 I-cache 同步次数（host 测试观察；实例字段使并行
    /// 测试互不干扰）。
    icache_syncs: u32,
    /// 本实例执行的全量 shootdown 次数（host 测试观察）。
    full_shootdowns: u32,
}

/// TLB 失效（单 hart：全量 `sfence.vma`；T5 跨 hart 扩展点）。
/// 观察计数由 [`VmCore`] 实例字段承载（并行测试互不干扰；本函数只执行 asm）。
#[cfg(target_arch = "riscv64")]
pub fn shootdown_all() {
    unsafe { core::arch::asm!("sfence.vma", options(nostack, preserves_flags)) };
}

/// TLB 失效：host 无副作用路径（无 TLB）。
#[cfg(not(target_arch = "riscv64"))]
pub fn shootdown_all() {}

/// I-cache 同步：可执行页物化/获得 X 权限后调用（单 hart）。
#[cfg(target_arch = "riscv64")]
pub fn icache_sync() {
    unsafe { core::arch::asm!("fence.i", options(nostack, preserves_flags)) };
}

/// I-cache 同步：host 无副作用路径。
#[cfg(not(target_arch = "riscv64"))]
pub fn icache_sync() {}

/// Sv39 页表根的 satp 编码（C2-B）：MODE=8、ASID、根页物理页号。
/// `ppn` 必须 4KiB 对齐（`root_hpa` 保证）；高位按规范掩码。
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

impl<const POOL_PAGES: usize> VmCore<POOL_PAGES> {
    /// host 测试构造；production 大容量实例必须经 [`Self::init_into`] 原地
    /// 初始化（避免按值大临时，见 `StartCommitAuthority::init_into` 纪律）。
    pub fn new() -> Self {
        let mut out = core::mem::MaybeUninit::<Self>::uninit();
        Self::init_into(unsafe { &mut *out.as_mut_ptr() });
        unsafe { out.assume_init() }
    }

    /// 原地初始化：逐页/逐字段写，不构造按值大临时。
    pub fn init_into(&mut self) {
        for page in self.pages.iter_mut() {
            *page = [0; PT_ENTRIES];
        }
        for meta in self.meta.iter_mut() {
            *meta = PoolPageMeta {
                generation: 0,
                allocated: false,
            };
        }
        self.next_frame = 1;
        self.next_asid = 1;
        self.icache_syncs = 0;
        self.full_shootdowns = 0;
    }

    /// 执行全量 shootdown 并递增本实例观察计数。
    fn shootdown(&mut self) {
        shootdown_all();
        self.full_shootdowns = self.full_shootdowns.wrapping_add(1);
    }

    /// 执行 I-cache 同步并递增本实例观察计数。
    fn sync_icache(&mut self) {
        icache_sync();
        self.icache_syncs = self.icache_syncs.wrapping_add(1);
    }

    /// host 测试观察：本实例全量 shootdown 次数。
    #[cfg(test)]
    pub fn test_full_shootdowns(&self) -> u32 {
        self.full_shootdowns
    }

    /// host 测试观察：本实例 I-cache 同步次数。
    #[cfg(test)]
    pub fn test_icache_syncs(&self) -> u32 {
        self.icache_syncs
    }

    /// 未分配页池页数（容量观察，测试/诊断）。
    pub fn free_pages(&self) -> usize {
        self.meta.iter().filter(|meta| !meta.allocated).count()
    }

    /// 分配根（L2）页表页。返回句柄携带分配时 generation。
    pub fn alloc_root(&mut self) -> Result<TableRef, VmError> {
        self.alloc_page()
    }

    /// 释放整棵页表树（叶子表先释放、根最后），随后全量 shootdown：
    /// 单 hart 下 stale TLB 项在页池/ASID 复用前全部失效。
    pub fn free_root(&mut self, root: TableRef) -> Result<(), VmError> {
        let root_index = self.page_index(root)?;
        self.free_table(root_index)?;
        self.shootdown();
        Ok(())
    }

    /// 安装一个 4KiB leaf。W+X / 空权限 / 非 canonical / 重复映射一律
    /// 结构化拒绝；目标为 2MiB 对齐区间时按逐 4KiB 页处理（调用方逐页
    /// 调用，本 primitive 不提供 huge leaf 入口）。
    pub fn map_4k(&mut self, root: TableRef, va: u64, perms: PagePerms) -> Result<(), VmError> {
        if perms.write && perms.execute {
            return Err(VmError::WxForbidden);
        }
        if perms.is_empty() {
            return Err(VmError::InvalidPerms);
        }
        if va & (PAGE_SIZE - 1) != 0 || !is_canonical_va(va) {
            return Err(VmError::NonCanonical);
        }
        let (table, slot) = self.walk_or_create(root, va)?;
        if self.pages[table][slot] & PTE_V != 0 {
            return Err(VmError::AlreadyMapped);
        }
        let frame = self.next_frame;
        if frame > MAX_ABSTRACT_FRAME {
            return Err(VmError::Overflow);
        }
        self.next_frame = frame + 1;
        self.pages[table][slot] = (frame << 10) | PTE_V | perms.pte_bits();
        if perms.execute {
            // RX 页物化后必须在可能执行它的 hart 上同步 I-cache。
            self.sync_icache();
        }
        Ok(())
    }

    /// 拆除一个 4KiB leaf（帧身份随之作废；未映射 = 结构化错误）。
    pub fn unmap_4k(&mut self, root: TableRef, va: u64) -> Result<(), VmError> {
        let (table, slot) = self.locate_leaf(root, va)?;
        if self.pages[table][slot] & PTE_V == 0 {
            return Err(VmError::NotMapped);
        }
        self.pages[table][slot] = 0;
        self.shootdown();
        Ok(())
    }

    /// 改写一个 4KiB leaf 的 R/W/X（帧身份不变）。W+X 一律拒绝。
    pub fn protect_4k(&mut self, root: TableRef, va: u64, perms: PagePerms) -> Result<(), VmError> {
        if perms.write && perms.execute {
            return Err(VmError::WxForbidden);
        }
        if perms.is_empty() {
            return Err(VmError::InvalidPerms);
        }
        let (table, slot) = self.locate_leaf(root, va)?;
        let entry = self.pages[table][slot];
        if entry & PTE_V == 0 {
            return Err(VmError::NotMapped);
        }
        let gained_execute = perms.execute && entry & PTE_X == 0;
        self.pages[table][slot] = (entry & !PTE_PERM_MASK) | perms.pte_bits();
        self.shootdown();
        if gained_execute {
            self.sync_icache();
        }
        Ok(())
    }

    /// 查询单页权限。返回 `Ok(None)` = 未映射（含未建立中间表）；
    /// 物理帧身份不外泄。
    pub fn query_perms(&self, root: TableRef, va: u64) -> Result<Option<PagePerms>, VmError> {
        let Some((table, slot)) = self.walk_read(root, va)? else {
            return Ok(None);
        };
        let entry = self.pages[table][slot];
        if entry & PTE_V == 0 {
            Ok(None)
        } else {
            Ok(Some(perms_of(entry)))
        }
    }

    /// 遍历全部 4KiB leaf（VA + 权限）。L1/L2 出现 leaf（huge leaf）或页树
    /// 不一致时结构化失败，不产出部分结果。
    pub fn for_each_4k_leaf(
        &self,
        root: TableRef,
        visit: &mut dyn FnMut(u64, PagePerms) -> Result<(), VmError>,
    ) -> Result<(), VmError> {
        let root_index = self.page_index(root)?;
        for l2 in 0..PT_ENTRIES {
            let entry2 = self.pages[root_index][l2];
            if entry2 & PTE_V == 0 {
                continue;
            }
            if entry2 & PTE_PERM_MASK != 0 {
                return Err(VmError::HugeLeaf);
            }
            let mid = self.live_child(entry2)?;
            for l1 in 0..PT_ENTRIES {
                let entry1 = self.pages[mid][l1];
                if entry1 & PTE_V == 0 {
                    continue;
                }
                if entry1 & PTE_PERM_MASK != 0 {
                    return Err(VmError::HugeLeaf);
                }
                let leaf_table = self.live_child(entry1)?;
                for l0 in 0..PT_ENTRIES {
                    let entry0 = self.pages[leaf_table][l0];
                    if entry0 & PTE_V == 0 {
                        continue;
                    }
                    visit(leaf_va(l2, l1, l0), perms_of(entry0))?;
                }
            }
        }
        Ok(())
    }

    /// 页池页的硬件物理地址（C2-B satp 绑定）。QEMU 内核区恒等映射下 VA 即
    /// 硬件物理地址；真实硬件/非恒等环境必须由物理帧分配器给出（C2-B 之后的替换点，
    /// 此处不引入物理帧抽象）。结果 4KiB 对齐。
    pub fn root_hpa(&self, root: TableRef) -> Result<usize, VmError> {
        let index = self.page_index(root)?;
        Ok(self.pages.as_ptr() as usize + index * PT_ENTRIES * core::mem::size_of::<u64>())
    }

    /// 分配一个 ASID（1..=65535，永不 0；回绕复用前旧空间必然已
    /// free_root + 全量 shootdown，见模块文档）。
    pub fn alloc_asid(&mut self) -> u16 {
        let asid = self.next_asid;
        self.next_asid = if self.next_asid == u16::MAX {
            1
        } else {
            self.next_asid + 1
        };
        asid
    }

    /// host 测试：强制 ASID 计数位置（验证回绕跳过 0）。
    #[cfg(test)]
    pub fn set_next_asid_for_test(&mut self, next: u16) {
        self.next_asid = next;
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
            if !self.meta[index].allocated {
                let generation = self.meta[index].generation.wrapping_add(1);
                self.meta[index] = PoolPageMeta {
                    generation,
                    allocated: true,
                };
                // 分配即清零：释放页可能残留旧表项。
                self.pages[index] = [0; PT_ENTRIES];
                return Ok(TableRef {
                    index: index as u16,
                    generation,
                });
            }
        }
        Err(VmError::PoolExhausted)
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

    /// 非 leaf 中间表项指向的子表页池 index；V=0 返回 None。
    fn child_index(&self, entry: u64) -> Result<Option<usize>, VmError> {
        if entry & PTE_V == 0 {
            return Ok(None);
        }
        if entry & PTE_PERM_MASK != 0 {
            return Err(VmError::HugeLeaf);
        }
        Ok(Some(self.live_child(entry)?))
    }

    /// 非 leaf 表项指向且当前存活的子表 index（越界/未分配 = Corrupt）。
    fn live_child(&self, entry: u64) -> Result<usize, VmError> {
        let child = (entry >> 10) as usize;
        if child >= POOL_PAGES || !self.meta[child].allocated {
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

    /// 下降到 L0 表，缺表则从页池分配中间表并挂接（非 leaf 编码见模块文档）。
    fn walk_or_create(&mut self, root: TableRef, va: u64) -> Result<(usize, usize), VmError> {
        if va & (PAGE_SIZE - 1) != 0 || !is_canonical_va(va) {
            return Err(VmError::NonCanonical);
        }
        let root_index = self.page_index(root)?;
        let l2 = ((va >> 30) & 0x1FF) as usize;
        let mid = self.child_or_create(root_index, l2)?;
        let l1 = ((va >> 21) & 0x1FF) as usize;
        let leaf_table = self.child_or_create(mid, l1)?;
        let l0 = ((va >> 12) & 0x1FF) as usize;
        Ok((leaf_table, l0))
    }

    /// 表项为空时分配子表；表项为 leaf 时返回 HugeLeaf（本 primitive 在
    /// L1/L2 永不安装 leaf）。
    fn child_or_create(&mut self, table: usize, slot: usize) -> Result<usize, VmError> {
        let entry = self.pages[table][slot];
        if entry & PTE_V == 0 {
            let fresh = self.alloc_page()?;
            self.pages[table][slot] = ((fresh.index as u64) << 10) | PTE_V;
            return Ok(fresh.index as usize);
        }
        if entry & PTE_PERM_MASK != 0 {
            return Err(VmError::HugeLeaf);
        }
        self.live_child(entry)
    }

    /// 递归释放子表（先子后本）。页树由本模块独占写入：每个非 leaf 表项
    /// 指向唯一存活子表，无别名。
    fn free_table(&mut self, table: usize) -> Result<(), VmError> {
        for slot in 0..PT_ENTRIES {
            let entry = self.pages[table][slot];
            if entry & PTE_V != 0 && entry & PTE_PERM_MASK == 0 {
                let child = self.live_child(entry)?;
                self.free_table(child)?;
            }
        }
        let generation = self.meta[table].generation.wrapping_add(1);
        self.meta[table] = PoolPageMeta {
            generation,
            allocated: false,
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn map_query_unmap_protect_roundtrip_is_exact() {
        let mut core = Core::new();
        let root = core.alloc_root().unwrap();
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
        let root = core.alloc_root().unwrap();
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
        let root = core.alloc_root().unwrap();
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
        let root = core.alloc_root().unwrap();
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
        let root = core.alloc_root().unwrap();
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
        core.free_root(root).unwrap();
        assert_eq!(core.free_pages(), 3);
        let second = core.alloc_root().unwrap();
        core.map_4k(root, 0x4000_0000, RW).unwrap_err(); // 旧句柄已失效
        core.map_4k(second, 0x4000_0000, RW).unwrap();
    }

    #[test]
    fn stale_table_handle_is_rejected_after_free() {
        let mut core = Core::new();
        let root = core.alloc_root().unwrap();
        core.map_4k(root, 0x4000_0000, RW).unwrap();
        core.free_root(root).unwrap();
        // 旧句柄（generation 失配）不得再命中任何操作。
        assert_eq!(core.map_4k(root, 0x4000_1000, RW), Err(VmError::StaleTable));
        assert_eq!(
            core.query_perms(root, 0x4000_0000),
            Err(VmError::StaleTable)
        );
        // 复用后的新根是不同 generation。
        let fresh = core.alloc_root().unwrap();
        assert_ne!(fresh, root);
    }

    #[test]
    fn free_root_releases_whole_tree_and_shoots_down() {
        let mut core = Core::new();
        let before = core.free_pages();
        let root = core.alloc_root().unwrap();
        // 三个不同 1GiB 区域，各自需要 L1+L0 中间表。
        for base in [0x4000_0000u64, 0x8000_0000, 0xFFFF_FFC0_0000_0000] {
            core.map_4k(root, base, RW).unwrap();
            core.map_4k(root, base + PAGE_SIZE, RW).unwrap();
        }
        assert!(core.free_pages() < before - 1);
        let shootdowns = core.test_full_shootdowns();
        core.free_root(root).unwrap();
        assert_eq!(core.free_pages(), before);
        assert!(core.test_full_shootdowns() > shootdowns);
        // 释放后旧句柄失效。
        assert_eq!(
            core.query_perms(root, 0x4000_0000),
            Err(VmError::StaleTable)
        );
    }

    #[test]
    fn full_2mib_region_maps_as_512_4kib_leaves_without_huge_merge() {
        // MM-1 负向：2MiB 对齐区间按逐 4KiB 页处理；L1 表项必须保持非 leaf，
        // 本 primitive 不提供合并 huge leaf 的入口。
        let mut core = VmCore::<8>::new();
        let root = core.alloc_root().unwrap();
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
        let root = core.alloc_root().unwrap();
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
    fn asid_allocator_never_returns_zero_and_wraps() {
        let mut core = Core::new();
        assert_eq!(core.alloc_asid(), 1);
        assert_eq!(core.alloc_asid(), 2);
        core.set_next_asid_for_test(u16::MAX);
        assert_eq!(core.alloc_asid(), u16::MAX);
        assert_eq!(core.alloc_asid(), 1); // 回绕跳过 0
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
    fn root_hpa_is_4kib_aligned_and_generation_checked() {
        let mut core = Core::new();
        let root = core.alloc_root().unwrap();
        let hpa = core.root_hpa(root).unwrap();
        assert_eq!(hpa & 0xFFF, 0, "page table pages must be 4KiB aligned");
        assert_eq!(
            hpa,
            core.pages.as_ptr() as usize + root.index as usize * 4096
        );
        // 释放后旧 root 的物理地址查询 = 结构化拒绝（generation 失效）。
        core.free_root(root).unwrap();
        assert!(matches!(core.root_hpa(root), Err(VmError::StaleTable)));
    }

    #[test]
    fn executing_pages_sync_icache_and_mutations_shoot_down() {
        let mut core = Core::new();
        let root = core.alloc_root().unwrap();
        let va = 0x4000_0000;
        let icache_before = core.test_icache_syncs();
        let shootdowns_before = core.test_full_shootdowns();
        core.map_4k(root, va, RX).unwrap();
        assert!(core.test_icache_syncs() > icache_before);
        core.unmap_4k(root, va).unwrap();
        assert!(core.test_full_shootdowns() > shootdowns_before);
        // 非可执行安装不做 I-cache 同步。
        let icache = core.test_icache_syncs();
        core.map_4k(root, va, RW).unwrap();
        assert_eq!(core.test_icache_syncs(), icache);
    }
}
