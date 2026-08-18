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
//!
//! 2. **页表池分配器**：固定 8 组，每组 = 16KiB root（Sv39x4）+ 4KiB 中间表。
//!    池布局：组 i 基址 = 池起点 + i*0x8000（32KiB 步长）。root 必须 16KiB 对齐，
//!    root(16KiB)+mid(4KiB)=20KiB 无法让下一组 root 保持 16KiB 对齐，
//!    故取 32KiB 步长（每组 12KiB 填充，B2 不使用）。8 组 × 32KiB = 256KiB ≤ 池 1MiB。
//!    组 0/1 的 root/mid = 0x81000000/0x81004000 与 0x81008000/0x8100C000，
//!    与 B1 静态页表地址一致（A/B fixture 经本分配器 first-fit 恰好拿到组 0/1）。
//!    几何正确性由下方 const 断言承担（16KiB 对齐、容量不越池界）；
//!    B1 的 GUEST_A_ROOT 等常量已被本池布局取代（context.rs 注释）。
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
    KERNEL_GUEST_SIZE, KERNEL_GUEST_START, PAGE_TABLE_POOL_SIZE, PAGE_TABLE_POOL_START,
    RAMDISK_SIZE, RAMDISK_START, SHARED_CACHE_SIZE, SHARED_CACHE_START,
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

const EMPTY_RECORD: RegionRecord = RegionRecord { start: 0, size: 0, in_use: false };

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
/// - 记录 7：0x8E200000..0x8FE00000（30MiB，自由；剩余区——**W1 的 ws
///   create first-fit 自 W1 时代的 0x8C000000 迁至本区起点 0x8E200000**
///   （B-ramdisk/B-clone 前移所致；destroy→create 同区复用机制不变——
///   判定锚点迁移见 run.sh））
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
            size: REGION_ALLOC_END - (B_CLONE_START + B_CLONE_SIZE),
            in_use: false,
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
    let idx = unsafe { (&*REGIONS.0.get()).iter().position(|r| !r.in_use && r.size >= req) };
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
        Ok((start, new_size))
    }
}

/// 释放区域（不合并相邻块；碎片整理 Deferred）。未找到返回 false。
pub fn region_free(start: usize, _size: usize) -> bool {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        for r in (&mut *REGIONS.0.get()).iter_mut() {
            if r.in_use && r.start == start {
                r.in_use = false;
                return true;
            }
        }
    }
    false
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
// 页表池分配器
// ---------------------------------------------------------------------------

/// 每组步长：32KiB。root 必须 16KiB 对齐，而 root(16KiB)+mid(4KiB)=20KiB
/// 不能对齐下一组 root，故取 32KiB（每组 12KiB 填充）。
pub const PT_GROUP_STRIDE: usize = 0x8000;
/// 组内中间表偏移（root + 0x4000）。
pub const PT_GROUP_MID_OFF: usize = 0x4000;
/// 固定容量：8 组。
pub const PT_POOL_GROUPS: usize = 8;

/// 单 hart 固件全局（与 `Regions` 相同的并发论证，见其 SAFETY 注释）。
/// R1 (c) hart0 独占。
struct PtGroups(UnsafeCell<[bool; PT_POOL_GROUPS]>);
/// SAFETY：同 `Regions` —— 非 pub、单 hart 顺序执行模型、无并发访问路径。
/// R1 (c) hart0 独占（R9）。
unsafe impl Sync for PtGroups {}

static PT_GROUPS: PtGroups = PtGroups(UnsafeCell::new([false; PT_POOL_GROUPS]));

// 池几何编译期校验（16KiB 对齐 + 容量不越池界）。B1 的 GUEST_A_ROOT 等静态
// 页表常量已被本池布局取代（组 0/1 几何与 B1 一致），其正确性由此断言承担。
const _: () = {
    assert!(PT_GROUP_STRIDE % (16 * 1024) == 0); // root 16KiB 对齐
    assert!(PT_GROUP_MID_OFF == 0x4000);
    assert!(PT_POOL_GROUPS * PT_GROUP_STRIDE <= PAGE_TABLE_POOL_SIZE);
};

/// 分配一组页表（first-fit），返回 (root, mid)。
pub fn pt_alloc() -> Result<(usize, usize), AllocError> {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let groups = &mut *PT_GROUPS.0.get();
        for i in 0..PT_POOL_GROUPS {
            if !groups[i] {
                groups[i] = true;
                let base = PAGE_TABLE_POOL_START + i * PT_GROUP_STRIDE;
                return Ok((base, base + PT_GROUP_MID_OFF));
            }
        }
    }
    Err(AllocError::OutOfPageTables)
}

/// 释放一组页表（按 root 反查组号）。未找到/不在池内返回 false。
pub fn pt_free(root: usize) -> bool {
    let base = root.wrapping_sub(PAGE_TABLE_POOL_START);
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
        if groups[i] {
            groups[i] = false;
            return true;
        }
    }
    false
}

fn align_up(v: usize, align: usize) -> usize {
    v.checked_add(align - 1).map(|x| x & !(align - 1)).unwrap_or(0)
}
