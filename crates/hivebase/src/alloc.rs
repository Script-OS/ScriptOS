//! HPA 静态分配器（Task B2 授权复杂度：配额拒绝的最小实现）。
//!
//! 两个分配器均为「固定容量记录数组 + first-fit」，无动态内存（no_std 无 alloc）、
//! 无碎片整理（Deferred Concern，见 Coder Result）：
//!
//! 1. **guest 区域分配器**：2MiB 对齐（分配粒度 = 2MiB block），first-fit，
//!    32 条记录。可用范围 0x84000000..0x8FE00000（RAM 0x80000000..0x90000000
//!    扣除固件/HS 保留区/页表池后，上界取设备树区起点 0x8FE00000，恰为 2MiB 对齐）。
//!    记录数组初始化：第 0 条 = 整个自由范围，其余为空（size=0）。
//!    split 时若无空记录槽则不 split（整块分配，允许内部碎片）；
//!    释放只清 in_use 标志，不合并相邻块（碎片整理 Deferred）。
//!    MEM-1：`region_grow` 只吃紧邻空闲记录（不搬迁、不合并）。
//!    MEM-6：`region_shrink` 只削高地址（剩余 ≥ 2MiB）；紧邻空闲则向下
//!    延伸，否则新开空闲槽。
//!    MEM-7：`region_free` / `region_shrink` 之后合并紧邻空闲记录。
//!
//! 2. **页表 slab（PT-4）**：一帧 2MiB（`PT_SLAB_START` = 0x81200000，boot-land
//!    reserved 空隙，不抢 REGION first-fit）。每组仍 32KiB（16KiB root +
//!    RAM mid 4KiB + MMIO mid 4KiB + 8KiB 填充，root 16KiB 对齐）。
//!    64 组。8 组写死池退役。
//!
//! 并发说明：B2 单 hart 顺序执行、无中断路由（mideleg 未配置），所有访问点
//! 都是同一执行流内的顺序访问，无数据竞争。
//! 可变全局用 `UnsafeCell` 包装类型承载（`static` 要求 `Sync`，而 `UnsafeCell`
//! 本身 `!Sync`，故以非 pub 包装类型 + `unsafe impl Sync` 恢复，SAFETY 论证见
//! `Regions`/`PtGroups` 定义处），所有访问经 `unsafe { &*X.0.get() }`，
//! SAFETY 依据 = 单 hart 顺序模型（见各 unsafe 块注释）。
//! S0 R1：REGIONS / PT_GROUPS = (c) hart0 独占（R9：分配器永归决策 hart）。
//!
//! 耗尽时返回结构化错误（`AllocError`），由调用方打印诊断；绝不 panic、绝不静默。

use core::cell::UnsafeCell;

use crate::context::{
    B_CLONE_SIZE, B_CLONE_START, B_GUEST_SIZE, B_GUEST_START, B_RAMDISK_SIZE, B_RAMDISK_START,
    KERNEL_GUEST_SIZE, KERNEL_GUEST_START, PT_SLAB_START, RAMDISK_SIZE, RAMDISK_START,
    SERVICE_IMAGE_GPA_START, SHARED_CACHE_SIZE, SHARED_CACHE_START,
};

// ---------------------------------------------------------------------------
// guest 区域分配器
// ---------------------------------------------------------------------------

/// 区域分配起点（B1 静态 guest A/B 区域 0x82000000/0x83000000 位于其下，不参与分配）。
pub const REGION_ALLOC_BASE: usize = 0x8400_0000;
/// 区域分配终点：设备树区起点（RAM 末端 0x90000000 前的 DT；0x8FE00000 恰为 2MiB 对齐）。
pub const REGION_ALLOC_END: usize = 0x8FE0_0000;
/// 分配粒度（2MiB block，与 G 阶段大页对齐）。
pub const REGION_BLOCK: usize = 2 * 1024 * 1024;
/// 记录数组容量（固定，无动态内存）。
pub const REGION_MAX_RECORDS: usize = 32;

#[derive(Clone, Copy)]
struct RegionRecord {
    /// 区域起点（空记录 = 0）。
    start: usize,
    /// 区域大小（空记录 = 0；>= REGION_BLOCK）。
    size: usize,
    in_use: bool,
}

const EMPTY_RECORD: RegionRecord = RegionRecord {
    start: 0,
    size: 0,
    in_use: false,
};

/// 单 hart 固件全局：B2 无多线程、无中断路由（mideleg 未配置），
/// 所有访问都在同一顺序执行流中，不存在并发访问路径；
/// `UnsafeCell` 仅承载内部可变性（`UnsafeCell` 本身 `!Sync`，本包装
/// 以 SAFETY 论证恢复 `Sync` 以满足 `static` 的类型约束）。
/// R1 (c) hart0 独占。
struct Regions(UnsafeCell<[RegionRecord; REGION_MAX_RECORDS]>);
/// SAFETY：`Regions` 非 pub（仅本 crate 内使用）；本 crate 运行于单 hart
/// 顺序执行模型（无线程、无中断路由），所有访问点（unsafe 块）都在同一
/// 执行流内顺序发生，不存在跨执行流共享或数据竞争。
/// R1 (c) hart0 独占（R9）。
unsafe impl Sync for Regions {}

static REGIONS: Regions = Regions(UnsafeCell::new([EMPTY_RECORD; REGION_MAX_RECORDS]));

/// 结构化拒绝原因（配额语义；调用方打印诊断后继续运行）。
#[derive(Debug, PartialEq, Eq)]
pub enum AllocError {
    /// 无满足请求的自由区域（含请求越界/对齐后溢出）。
    OutOfRegion,
    /// 页表池组耗尽。
    OutOfPageTables,
}

/// 启动时初始化：自由范围 + 内核 guest 预留（D29）+ 第二 guest B2 与共享
/// cache 区预留（F2/D44）+ RAM disk 区预留（J4/D50）放入记录数组。
///
/// 记录布局（B2 的 C/D 分配行为不回归）：
/// - 记录 0：0x84000000..0x85000000（16MiB，自由；B2 的 C/D 区域）
/// - 记录 1：0x85000000..0x87000000（32MiB，in-use；sos-kernel 内核 guest 预留）
/// - 记录 2：0x87000000..0x89000000（32MiB，in-use；F2 第二 guest B2 预留——
///   走正常配额语义，即本分配器的 in-use 记账，任何 create 都无法占用）
/// - 记录 3：0x89000000..0x8A000000（16MiB，in-use；F2 共享包 cache 区——
///   配额豁免：预留 in-use 使分配器永不分发，且不计入自由配额）
/// - 记录 4：0x8A000000..0x8C000000（32MiB，in-use；J4 RAM disk 块设备区——
///   D50：正常配额记账（与 B 区同款 in-use 预留），任何 create 都无法占用）
/// - 记录 5：0x8C000000..0x8E000000（32MiB，in-use；**W2 A2** B workspace
///   独立 RAM disk——B 的 vfs 藏匿/blk 数据面 per-workspace 隔离；任何
///   create 都无法占用）
/// - 记录 6：0x8E000000..0x8E200000（2MiB，in-use；**W2 A1** B-clone——
///   B 的 G 阶段 cache 首块改指本区（模式字节 'N' 落位）；任何 create 都
///   无法占用）
/// - 记录 7：0x8E200000..0x8F600000（20MiB，自由；W1 的 ws create
///   first-fit 仍从 0x8E200000 开始）
/// - 记录 8：0x8F600000..0x8FE00000（8MiB，in-use；A/B 各自的 MM/IPC
///   固定镜像，不能分发给动态 workspace）
pub fn init() {
    // SAFETY：单 hart 顺序执行（模块头注释），启动阶段无并发访问者。
    unsafe {
        (&mut *REGIONS.0.get())[0] = RegionRecord {
            start: REGION_ALLOC_BASE,
            size: KERNEL_GUEST_START - REGION_ALLOC_BASE,
            in_use: false,
        };
        (&mut *REGIONS.0.get())[1] = RegionRecord {
            start: KERNEL_GUEST_START,
            size: KERNEL_GUEST_SIZE,
            in_use: true,
        };
        (&mut *REGIONS.0.get())[2] = RegionRecord {
            start: B_GUEST_START,
            size: B_GUEST_SIZE,
            in_use: true,
        };
        (&mut *REGIONS.0.get())[3] = RegionRecord {
            start: SHARED_CACHE_START,
            size: SHARED_CACHE_SIZE,
            in_use: true,
        };
        (&mut *REGIONS.0.get())[4] = RegionRecord {
            start: RAMDISK_START,
            size: RAMDISK_SIZE,
            in_use: true,
        };
        (&mut *REGIONS.0.get())[5] = RegionRecord {
            start: B_RAMDISK_START,
            size: B_RAMDISK_SIZE,
            in_use: true,
        };
        (&mut *REGIONS.0.get())[6] = RegionRecord {
            start: B_CLONE_START,
            size: B_CLONE_SIZE,
            in_use: true,
        };
        (&mut *REGIONS.0.get())[7] = RegionRecord {
            start: B_CLONE_START + B_CLONE_SIZE,
            size: SERVICE_IMAGE_GPA_START - (B_CLONE_START + B_CLONE_SIZE),
            in_use: false,
        };
        (&mut *REGIONS.0.get())[8] = RegionRecord {
            start: SERVICE_IMAGE_GPA_START,
            size: REGION_ALLOC_END - SERVICE_IMAGE_GPA_START,
            in_use: true,
        };
    }
}

/// 分配区域（2MiB 对齐 first-fit）。返回 (start, 实际分配大小)。
pub fn region_alloc(size: usize) -> Result<(usize, usize), AllocError> {
    let req = align_up(size, REGION_BLOCK);
    if req == 0 || req > REGION_ALLOC_END - REGION_ALLOC_BASE {
        return Err(AllocError::OutOfRegion);
    }
    // 第一步：只读扫描找 first-fit 记录（借用在块内结束）。
    // SAFETY：单 hart 顺序执行。
    let idx = unsafe {
        (&*REGIONS.0.get())
            .iter()
            .position(|r| !r.in_use && r.size >= req)
    };
    let idx = match idx {
        Some(i) => i,
        None => return Err(AllocError::OutOfRegion),
    };
    // 第二步：写入（与读取分阶段，避免对同一内存的重叠借用）。
    // SAFETY：单 hart 顺序执行；idx 来自上面的扫描且期间无其他写入者。
    unsafe {
        let (start, old_size) = {
            let r = &(&*REGIONS.0.get())[idx];
            (r.start, r.size)
        };
        let remainder = old_size - req;
        let new_size = if remainder >= REGION_BLOCK {
            // split：余量够一个 block 才拆；无空记录槽则不拆（整块分配，
            // 允许内部碎片 —— 碎片整理是 Deferred Concern）。
            match free_record_slot() {
                Some(slot) => {
                    (&mut *REGIONS.0.get())[slot] = RegionRecord {
                        start: start + req,
                        size: remainder,
                        in_use: false,
                    };
                    req
                }
                None => old_size,
            }
        } else {
            old_size
        };
        let r = &mut (&mut *REGIONS.0.get())[idx];
        r.size = new_size;
        r.in_use = true;
        crate::frames::mark_used(start, new_size);
        Ok((start, new_size))
    }
}

/// 释放区域。找到后合并紧邻空闲（MEM-7）。未找到返回 false。
pub fn region_free(start: usize, _size: usize) -> bool {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        for r in (&mut *REGIONS.0.get()).iter_mut() {
            if r.in_use && r.start == start {
                let sz = r.size;
                r.in_use = false;
                crate::frames::mark_free(start, sz);
                coalesce_free();
                return true;
            }
        }
    }
    false
}

/// 把 `start` 处的 in-use 记录向高地址扩 `extra` 字节（2MiB 对齐）。
/// 只吃**紧邻**的一条空闲记录（`free.start == start + used.size`）；
/// 不搬迁、不合并不跨越 in-use。相邻空闲不足 / 找不到 → `OutOfRegion`。
/// MEM-1：workspace grow 的 HPA 面；create 默认仍 2MiB。
pub fn region_grow(start: usize, extra: usize) -> Result<usize, AllocError> {
    let extra = align_up(extra, REGION_BLOCK);
    if extra == 0 || extra > REGION_ALLOC_END - REGION_ALLOC_BASE {
        return Err(AllocError::OutOfRegion);
    }
    // SAFETY：单 hart 顺序执行。
    let used_idx = unsafe {
        (&*REGIONS.0.get())
            .iter()
            .position(|r| r.in_use && r.start == start)
    };
    let used_idx = match used_idx {
        Some(i) => i,
        None => return Err(AllocError::OutOfRegion),
    };
    let (used_start, used_size) = unsafe {
        let r = &(&*REGIONS.0.get())[used_idx];
        (r.start, r.size)
    };
    let need_at = used_start + used_size;
    let adj_idx = unsafe {
        (&*REGIONS.0.get())
            .iter()
            .position(|r| !r.in_use && r.size > 0 && r.start == need_at)
    };
    let adj_idx = match adj_idx {
        Some(i) => i,
        None => return Err(AllocError::OutOfRegion),
    };
    let adj_size = unsafe { (&*REGIONS.0.get())[adj_idx].size };
    if adj_size < extra {
        return Err(AllocError::OutOfRegion);
    }
    // SAFETY：单 hart；idx 来自上方扫描且期间无其他写入者。
    unsafe {
        (&mut *REGIONS.0.get())[used_idx].size = used_size + extra;
        if adj_size == extra {
            (&mut *REGIONS.0.get())[adj_idx] = EMPTY_RECORD;
        } else {
            let adj = &mut (&mut *REGIONS.0.get())[adj_idx];
            adj.start = need_at + extra;
            adj.size = adj_size - extra;
        }
    }
    crate::frames::mark_used(need_at, extra);
    Ok(used_size + extra)
}

/// 把 `start` 处的 in-use 记录从高地址收回 `extra` 字节（2MiB 对齐）。
/// 剩余必须 ≥ [`REGION_BLOCK`]。紧邻空闲（`free.start == start + old`）
/// 则向下延伸；否则新开空闲槽。无槽 / 不够削 → `OutOfRegion`。
/// MEM-6：workspace shrink 的 HPA 面。
pub fn region_shrink(start: usize, extra: usize) -> Result<usize, AllocError> {
    let extra = align_up(extra, REGION_BLOCK);
    if extra == 0 {
        return Err(AllocError::OutOfRegion);
    }
    // SAFETY：单 hart 顺序执行。
    let used_idx = unsafe {
        (&*REGIONS.0.get())
            .iter()
            .position(|r| r.in_use && r.start == start)
    };
    let used_idx = match used_idx {
        Some(i) => i,
        None => return Err(AllocError::OutOfRegion),
    };
    let (used_start, used_size) = unsafe {
        let r = &(&*REGIONS.0.get())[used_idx];
        (r.start, r.size)
    };
    if extra >= used_size || used_size - extra < REGION_BLOCK {
        return Err(AllocError::OutOfRegion);
    }
    let new_size = used_size - extra;
    let release_at = used_start + new_size;
    let old_end = used_start + used_size;
    let adj_idx = unsafe {
        (&*REGIONS.0.get())
            .iter()
            .position(|r| !r.in_use && r.size > 0 && r.start == old_end)
    };
    // SAFETY：单 hart；idx 来自上方扫描且期间无其他写入者。
    unsafe {
        if let Some(adj) = adj_idx {
            let r = &mut (&mut *REGIONS.0.get())[adj];
            r.start = release_at;
            r.size += extra;
        } else {
            match free_record_slot() {
                Some(slot) => {
                    (&mut *REGIONS.0.get())[slot] = RegionRecord {
                        start: release_at,
                        size: extra,
                        in_use: false,
                    };
                }
                None => return Err(AllocError::OutOfRegion),
            }
        }
        (&mut *REGIONS.0.get())[used_idx].size = new_size;
        crate::frames::mark_free(release_at, extra);
        coalesce_free();
    }
    Ok(new_size)
}

/// 合并所有 `A.start + A.size == B.start` 的空闲对（MEM-7）。
/// 返回合并次数；`hs_note` 时打一行诊断（'D'/'V'）。
fn coalesce_free() -> usize {
    let mut n = 0usize;
    loop {
        let found = unsafe {
            let regs = &*REGIONS.0.get();
            let mut hit = None;
            'outer: for i in 0..REGION_MAX_RECORDS {
                if regs[i].in_use || regs[i].size == 0 {
                    continue;
                }
                for j in 0..REGION_MAX_RECORDS {
                    if i == j || regs[j].in_use || regs[j].size == 0 {
                        continue;
                    }
                    if regs[i].start.wrapping_add(regs[i].size) == regs[j].start {
                        hit = Some((i, j));
                        break 'outer;
                    }
                }
            }
            hit
        };
        match found {
            Some((keep, drop)) => {
                unsafe {
                    let add = (&*REGIONS.0.get())[drop].size;
                    (&mut *REGIONS.0.get())[keep].size += add;
                    (&mut *REGIONS.0.get())[drop] = EMPTY_RECORD;
                }
                n += 1;
            }
            None => break,
        }
    }
    if n > 0 && crate::hs_note() {
        // 取刚合并后的最大空闲块作锚点（W1 区在 0x8e200000）。
        let (start, size) = unsafe {
            let mut best = (0usize, 0usize);
            for r in (&*REGIONS.0.get()).iter() {
                if !r.in_use && r.size > best.1 {
                    best = (r.start, r.size);
                }
            }
            best
        };
        crate::console::putstr("[hivebase] region coalesce: ");
        crate::console::putdec(n);
        crate::console::putstr(" merge(s), largest free ");
        crate::console::putdec(size >> 20);
        crate::console::putstr(" MiB @ ");
        crate::console::puthex(start);
        crate::console::putstr("\n");
    }
    n
}

fn free_record_slot() -> Option<usize> {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        for (i, r) in (&*REGIONS.0.get()).iter().enumerate() {
            if !r.in_use && r.size == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// 分配器当前自由总量（诊断打印用）。
pub fn region_free_total() -> usize {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        (&*REGIONS.0.get())
            .iter()
            .filter(|r| !r.in_use && r.size > 0)
            .map(|r| r.size)
            .sum()
    }
}

// ---------------------------------------------------------------------------
// 页表 slab（PT-4）：2MiB 帧切 32KiB 组。8 组写死池退役。
// ---------------------------------------------------------------------------

/// 每组步长：32KiB。root 16KiB + RAM 中间表 4KiB + MMIO 中间表 4KiB，
/// 余 8KiB 保持下一组 root 的 16KiB 对齐。
pub const PT_GROUP_STRIDE: usize = 0x8000;
/// 组内 RAM 中间表偏移（root + 0x4000）；MMIO 中间表紧随其后。
pub const PT_GROUP_MID_OFF: usize = 0x4000;
/// 一帧 2MiB / 32KiB = 64 组。
pub const PT_POOL_GROUPS: usize = crate::frames::FRAME / PT_GROUP_STRIDE;

/// 单 hart 固件全局（与 `Regions` 相同的并发论证，见其 SAFETY 注释）。
/// R1 (c) hart0 独占。
struct PtGroups(UnsafeCell<[u8; PT_POOL_GROUPS]>);
/// SAFETY：同 `Regions` —— 非 pub、单 hart 顺序执行模型、无并发访问路径。
/// R1 (c) hart0 独占（R9）。
unsafe impl Sync for PtGroups {}

static PT_GROUPS: PtGroups = PtGroups(UnsafeCell::new([0; PT_POOL_GROUPS]));

const _: () = {
    assert!(PT_GROUP_STRIDE % (16 * 1024) == 0);
    assert!(PT_GROUP_MID_OFF == 0x4000);
    assert!(PT_GROUP_MID_OFF + 2 * 0x1000 <= PT_GROUP_STRIDE);
    assert!(PT_POOL_GROUPS == 64);
    assert!(PT_SLAB_START % crate::frames::FRAME == 0);
};

/// 启动期登记 slab 基址（帧已在 PT-2 reserved）。打印 PT-4 行。
pub fn pt_slab_init() {
    use crate::console::{putdec, puthex, putstr};
    putstr("[hivebase] PT-4 slab: ");
    puthex(PT_SLAB_START);
    putstr(", ");
    putdec(PT_POOL_GROUPS);
    putstr(" groups (2 MiB frame)\n");
}

/// 分配一组页表（first-fit），返回 (root, mid)。
pub fn pt_alloc() -> Result<(usize, usize), AllocError> {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let groups = &mut *PT_GROUPS.0.get();
        for i in 0..PT_POOL_GROUPS {
            if groups[i] == 0 {
                groups[i] = 1;
                let base = PT_SLAB_START + i * PT_GROUP_STRIDE;
                return Ok((base, base + PT_GROUP_MID_OFF));
            }
        }
    }
    Err(AllocError::OutOfPageTables)
}

/// 释放一组页表（按 root 反查组号）。未找到/不在 slab 内返回 false。
pub fn pt_free(root: usize) -> bool {
    let base = root.wrapping_sub(PT_SLAB_START);
    if base % PT_GROUP_STRIDE != 0 {
        return false;
    }
    let i = base / PT_GROUP_STRIDE;
    if i >= PT_POOL_GROUPS {
        return false;
    }
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let groups = &mut *PT_GROUPS.0.get();
        if groups[i] != 0 {
            groups[i] = 0;
            return true;
        }
    }
    false
}

fn align_up(v: usize, align: usize) -> usize {
    v.checked_add(align - 1)
        .map(|x| x & !(align - 1))
        .unwrap_or(0)
}
