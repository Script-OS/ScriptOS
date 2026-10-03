
#![allow(dead_code, unused_variables)]
extern crate shared;
use std::collections::BTreeMap;
use std::cell::RefCell;
pub fn mode_normal()->bool { true }
pub fn mode_clean()->bool { true }
pub fn hs_note()->bool { false }
#[no_mangle] static guest_w_start:u8=0;
#[no_mangle] static guest_w_end:u8=0;
mod console { pub fn putstr(_: &str){} pub fn putdec(_:usize){} pub fn puthex(_:usize){} }
mod mp { pub fn secondary_started()->usize{0} }
mod frames { pub const FRAME:usize=2*1024*1024; pub fn mark_used(_:usize,_:usize){} pub fn mark_free(_:usize,_:usize){} }
mod context {
 #[derive(Clone,Copy,Debug)] pub enum GuestState{Ready,Running{hart:u8},Dead,Done}
 impl GuestState{pub fn is_live(self)->bool{matches!(self,Self::Ready|Self::Running{..})} pub fn visible_code(self)->usize{match self{Self::Ready|Self::Running{..}=>0,Self::Dead=>1,Self::Done=>2}}}
 #[derive(Clone,Copy)] pub struct GuestContext{pub state:GuestState,pub region_start:usize,pub region_size:usize,pub prefix_size:usize,pub hgatp_root:usize,pub extra_n:u8,pub extra_hpa:[usize;16],pub name:&'static str}
 impl GuestContext{pub const fn new()->Self{Self{state:GuestState::Ready,region_start:0,region_size:0,prefix_size:0,hgatp_root:0,extra_n:0,extra_hpa:[0;16],name:""}} pub fn name_str(&self)->&str{self.name}}
 pub fn current_guest_ptr()->usize{unsafe{crate::lifecycle::ctx_mut(0).unwrap() as *mut GuestContext as usize}}
 pub const PAGE_TABLE_POOL_START: usize = 0x8100_0000;
pub const B_CLONE_SIZE: usize = 0x0020_0000;
pub const B_CLONE_START: usize = 0x8E00_0000;
pub const B_GUEST_SIZE: usize = 0x0200_0000;
pub const B_GUEST_START: usize = 0x8700_0000;
pub const B_RAMDISK_SIZE: usize = 0x0200_0000;
pub const B_RAMDISK_START: usize = 0x8C00_0000;
pub const KERNEL_GUEST_SIZE: usize = 0x0200_0000;
pub const KERNEL_GUEST_START: usize = 0x8500_0000;
pub const PT_SLAB_START: usize = PAGE_TABLE_POOL_START + 0x0020_0000;
pub const RAMDISK_SIZE: usize = 0x0200_0000;
pub const RAMDISK_START: usize = 0x8A00_0000;
pub const SHARED_CACHE_SIZE: usize = 0x0100_0000;
pub const SHARED_CACHE_START: usize = 0x8900_0000;
}
mod mmu{
 thread_local!{static MAPS:std::cell::RefCell<std::collections::BTreeMap<(usize,usize),usize>>=Default::default();}
 pub unsafe fn extend_identity_map(root:usize,mid:usize,start:usize,size:usize){for off in (0..size).step_by(crate::frames::FRAME){map_frame(root,mid,start+off,start+off)}}
 pub unsafe fn map_frame(root:usize,mid:usize,gpa:usize,hpa:usize){MAPS.with(|m|{m.borrow_mut().insert((root,gpa),hpa);});}
 pub unsafe fn unmap_frame(mid:usize,gpa:usize){MAPS.with(|m|{m.borrow_mut().remove(&(mid-crate::alloc::PT_GROUP_MID_OFF,gpa));});}
 pub unsafe fn shrink_identity_map(root:usize,mid:usize,start:usize,size:usize){for off in (0..size).step_by(crate::frames::FRAME){unmap_frame(mid,start+off)}}
 pub unsafe fn build_shared_map(_:usize,_:usize,_:usize,_:usize){}
 pub unsafe fn hfence_gvma(){}
 pub fn lookup(root:usize,gpa:usize)->usize{MAPS.with(|m|*m.borrow().get(&(root,gpa)).unwrap_or(&0))}
 pub fn drop_root(root:usize){MAPS.with(|m|m.borrow_mut().retain(|(r,_),_|*r!=root))}
}
mod lifecycle{
 use crate::context::{GuestContext,GuestState};
 pub const MAX_GUESTS:usize=8;
 struct Store(std::cell::UnsafeCell<[(bool,GuestContext);8]>); unsafe impl Sync for Store{}
 static STORE:Store=Store(std::cell::UnsafeCell::new([(false,GuestContext::new());8]));
 pub unsafe fn ctx_mut(h:usize)->Option<&'static mut GuestContext>{let s=(&mut *STORE.0.get()).get_mut(h)?;if s.0{Some(&mut s.1)}else{None}}
 pub fn ctx(h:usize)->Option<GuestContext>{unsafe{ctx_mut(h).copied()}}
 pub fn fixture(name:&'static str,start:usize)->usize{install(name,start,crate::frames::FRAME)}
 fn install(name:&'static str,start:usize,size:usize)->usize{unsafe{let h=(&*STORE.0.get()).iter().position(|s|!s.0).unwrap();let(root,mid)=crate::alloc::pt_alloc().unwrap();let c=GuestContext{region_start:start,region_size:size,prefix_size:size,hgatp_root:root,name,..GuestContext::new()};(&mut *STORE.0.get())[h]=(true,c);crate::mmu::extend_identity_map(root,mid,start,size);h}}
 pub fn create(name:&'static str,size:usize,_:*const u8,_:*const u8)->Result<usize,()>{let(start,actual)=crate::alloc::region_alloc(size).map_err(|_|())?;Ok(install(name,start,actual))}
 pub fn create_workspace_b_fixture(name:&'static str)->Result<usize,()>{Ok(fixture(name,crate::context::B_GUEST_START))}
 pub fn destroy(h:usize)->Result<(),()>{unsafe{let c=ctx_mut(h).ok_or(())?;if matches!(c.state,GuestState::Running{..}){return Err(())}for i in 0..c.extra_n as usize{crate::alloc::region_free(c.extra_hpa[i],crate::frames::FRAME);}crate::alloc::region_free(c.region_start,c.region_size);crate::alloc::pt_free(c.hgatp_root);crate::mmu::drop_root(c.hgatp_root);(&mut *STORE.0.get())[h].0=false;}Ok(())}
}

mod alloc {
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
//!    reserved 空隙，不抢 REGION first-fit）。每组仍 32KiB（16KiB root + 4KiB
//!    mid + 12KiB 填充，root 16KiB 对齐）。64 组。8 组写死池退役。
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
    SHARED_CACHE_SIZE, SHARED_CACHE_START,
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

/// 每组步长：32KiB。root 必须 16KiB 对齐，而 root(16KiB)+mid(4KiB)=20KiB
/// 不能对齐下一组 root，故取 32KiB（每组 12KiB 填充）。
pub const PT_GROUP_STRIDE: usize = 0x8000;
/// 组内中间表偏移（root + 0x4000）。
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

}
mod workspace {
//! Task W1：workspace id 空间 + 动态 guest 操作（list/status/create/destroy/
//! restart；syscall 12 → 内核 VS ecall a7=0x57533132 转发 HS 的分发面）。
//!
//! **ws id 空间**（用户可见；与 guest 表句柄分离）：
//! - ws 0 = kernel guest A（固定注册，scenario 建 kernel fixture 后注册）；
//! - ws 1 = B2（F2 偏移映射探针 guest，固定注册）；
//! - ws 2..7 = 动态 guest（first-fit 分配/回收；上限 = MAX_GUESTS=8）。
//! 句柄（guest 表槽下标）经本表映射；**轮转循环以本表为动态 guest 集**
//! （kernel + B2 + 动态——F2 的固定次序 A↔B2 扩为动态集，见 lib.rs
//! `run_rotation`）。
//!
//! 生命周期语义（D28 职责在 HiveBase，内核只转发）：
//! - create = 区域分配器（0x84000000..0x8FE00000，B2 的分配器）取空闲
//!   2MiB 区块 + 页表池组 + guest 槽 + 恒等映射 + **共享 cache 区 R|X
//!   追加映射（与 B2 同款的 G 阶段装配面；探针本身不再读模式字节——
//!   W2-FIX 起恒 spin，见 guest_w.S 头注释）** + memcpy ws 探针
//!   （guest_w.S，恒等映射 PC-relative，entry = region_start）+
//!   注册进 ws 表（轮转集）——复用 B2 的 lifecycle::create 原语，
//!   零新分配路径；
//! - destroy = **真实回收**（区域归还分配器、页表组归还池、槽释放、
//!   ws id 释放）——first-fit 记录序保证「destroy 后立即 create 落同
//!   HPA」（行级核算见下），地址复用证据；
//! - restart = destroy-if-occupied + create（同区重建——destroy 释放的
//!   记录序在数组前部、后续 create 的 first-fit 命中同一记录；回复新
//!   ws id（first-fit = 原 id））。
//!
//! **W2-FIX（2026-08-17，用户实测缺陷修复）**：
//! - 探针恒 spin（guest_w.S 模式门控自杀移除）——`ws create` 后 guest
//!   保持 Running（status 可见）；switch 目标校验负责拒绝「把非交互
//!   探针设为前台」（前台死 guest = 交互冻结的根因）。
//! - **交互标志**：per-ws-id 静态位（INTERACTIVE）——内核装配域 guest
//!   （ws 0 kernel A、NORMAL ws 1 = B workspace 内核、VERIFY ws 2 =
//!   SRST 收口相位的 WB 内核）在注册处显式 mark；动态探针（ws 2..7）
//!   与 F2 探针（VERIFY ws 1）不 mark = 非交互。release() 清除——防止
//!   destroy 内核 guest 后同 ws id 复用的探针继承交互位。
//! - **ws_switch 三重校验**：(a) 在册、(b) Ready 或 Running{hart}（对外
//!   仍报 Running）、(c) 交互——任一不满足 → InvalidArg + HS 结构化诊断行
//!   + **前台不变**。
//! - **self 诊断行与 B 创建的一次性门控**：NORMAL 下 shell 的空闲段
//!   周期性重查 op 6（前台跳变检测，service_shell.rs）——诊断行
//!   per-ws-id 首次打印后静默（既有判定锚点全锚定首次调用）；A 的
//!   B workspace 创建只由 A 的**首次** op 6 触发（无门控时 `ws destroy
//!   1` 后 B 会被周期性查询静默复活）。
//!
//! **first-fit 记录序行级核算**（alloc.rs init 布局；W2 更新）：
//! 记录 0 = 0x84000000..0x85000000（B2 的 C/D 区，D 未销毁 → in-use）、
//! 记录 7 = 0x8E200000..0x8FE00000（30MiB 自由——W2 的 B-ramdisk
//! （0x8C000000..0x8E000000）与 B-clone（0x8E000000..0x8E200000）in-use
//! 预留把自由区起点自 W1 时代的 0x8C000000 迁至 0x8E200000）——ws create
//! 2MiB 命中记录 7（start 0x8E200000），余量 28MiB 拆入新记录槽（数组
//! 后部）；destroy 释放记录 7 → 下次 create 的 first-fit 从数组头部扫描
//! 先命中记录 7 → 同 HPA 0x8E200000（地址复用机制不变，地址值迁移——
//! run.sh/PLAN 判定锚点同步迁移）。restart 的同区重建依赖同一事实
//! （destroy 与 create 之间无其它分配者——单 hart trap 上下文顺序执行）。
//!
//! destroy 语义扩展（对 B2 的 lifecycle::destroy）：ws destroy 允许
//! Running guest——先把状态置 Dead（= 终止 + 回收）。安全依据：ws ops
//! 只在**活动 guest**（当前 trap 中的 guest）的执行流内被处理，目标 guest
//! 必非活动 guest；活动 guest 不可销毁由 id 0 拒绝 + 纵深防御指针比较
//! 双重覆盖。轮转集内 Dead/Done guest 天然跳过（!is_live）。
//!
//! 并发说明：全部操作在 HS trap 上下文执行（单 hart 顺序模型），与
//! lifecycle/alloc 相同的 UnsafeCell 承载 + `unsafe impl Sync` 论证。
//! S0 R1：本模块全部可变全局 = (c) hart0 独占（R9/R10：ws 表/前台/交互
//! 位不随形态转移；S2 执行 hart 经 RPC）。禁止新增「全局可变 + 单 hart
//! 论证」第四形态。

use core::cell::UnsafeCell;

use crate::console::{putdec, puthex, putstr};
use crate::context::{current_guest_ptr, GuestState};
use shared::device_gateway::WorkspaceResourceIdentity;

// 探针镜像（context.rs global_asm 嵌入的独立 section；create 时 memcpy）。
extern "C" {
    static guest_w_start: u8;
    static guest_w_end: u8;
}

/// ws id 空间容量（= guest 表容量 MAX_GUESTS=8；ws 0/1 固定占用）。
pub const WS_MAX: usize = crate::lifecycle::MAX_GUESTS;

/// 动态 guest 区域大小（2MiB = 区域分配粒度；探针 < 1KiB）。
pub const WS_REGION_SIZE: usize = 2 * 1024 * 1024;

/// shared::Error 数值（hivebase 无 shared 依赖——契约面见 crates/shared/
/// src/lib.rs 的 `Error` 枚举，两处数值必须一致；只追加新码）。
const ERR_SUCCESS: usize = 0; // Error::Success
const ERR_INVALID_ARG: usize = 4; // Error::InvalidArg
const ERR_NOSPACE: usize = 9; // Error::NoSpace（Task W1 追加）

/// workspace op 编号（shared WS_OP_* 同值；两处必须一致）。
const WS_OP_LIST: usize = 0;
const WS_OP_STATUS: usize = 1;
const WS_OP_CREATE: usize = 2;
const WS_OP_DESTROY: usize = 3;
const WS_OP_RESTART: usize = 4;
/// W2：控制台前台切换（`ws switch <n>`——前台 guest 独占控制台输入）。
const WS_OP_SWITCH: usize = 5;
/// W2：自身 ws id + 是否前台查询（shell 提示符 [A]/[B] 的身份来源；B
/// workspace 的首次调用 = B 静默 boot 完成的信号，VERIFY SRST 收口相位用）。
const WS_OP_SELF: usize = 6;
/// MEM-1：把动态 guest 的 HPA 区域向高地址扩 `reserved` 个 2MiB。
const WS_OP_GROW: usize = 7;
/// MEM-5：查询 region 大小（字节）。
const WS_OP_QUOTA: usize = 8;
/// MEM-6：从高地址收回 `reserved` 个 2MiB。
const WS_OP_SHRINK: usize = 9;

/// W2：控制台前台 ws id（默认 0 = kernel guest A）。getchar 转发只向前台
/// guest 的内核交付真实字符；后台 guest 的 getchar 一律 NoData（-1）。
/// 输出（putchar）不受前台限制——仅输入路由。
static FOREGROUND: Foreground = Foreground(UnsafeCell::new(0));

/// B workspace 静默 boot 完成信号（B 的 shell 首次 op 6 identity 查询置位；
/// VERIFY 的 SRST 收口相位以之为「B 已 boot」的确定性信号——比固定轮转
/// 计数更稳、可证伪）。NORMAL 下同样置位（无消费方，无害）。
static B_READY: BReady = BReady(UnsafeCell::new(false));

/// 动态 guest 诊断名池（ws id 2..7 → 下标 id-2）。
const WS_NAMES: [&str; 6] = ["W2", "W3", "W4", "W5", "W6", "W7"];

/// 未用哨兵（usize::MAX；句柄空间 0..8 永不取此值）。
const WS_FREE: usize = usize::MAX;

#[derive(Clone, Copy)]
struct WsSlot {
    /// guest 表句柄（WS_FREE = 未用）。
    handle: usize,
    /// 资源身份代际；0 表示耗尽退役，不能重新注册。
    generation: u32,
}

/// 单 hart 固件全局（与 lifecycle/alloc 相同并发论证：非 pub、单 hart
/// 顺序执行、无中断路由；UnsafeCell 仅承载内部可变性）。
/// R1 (c) hart0 独占。
struct WsTable(UnsafeCell<[WsSlot; WS_MAX]>);
/// SAFETY：`WsTable` 非 pub（仅本 crate）；本 crate 运行于单 hart 顺序
/// 执行模型，所有访问点（unsafe 块）都在同一执行流内顺序发生。
/// R1 (c) hart0 独占（S2 经决策 hart RPC）。
unsafe impl Sync for WsTable {}

static WS: WsTable = WsTable(UnsafeCell::new(
    [WsSlot {
        handle: WS_FREE,
        generation: 1,
    }; WS_MAX],
));

/// W2-FIX：per-ws-id 交互标志（内核装配域 guest = 交互、动态探针 =
/// 非交互）。ws_switch 三重校验第 (c) 项；release() 清除。
struct Interactive(UnsafeCell<[bool; WS_MAX]>);
/// SAFETY：同 WsTable（非 pub、单 hart 顺序执行）。R1 (c) hart0 独占。
unsafe impl Sync for Interactive {}

static INTERACTIVE: Interactive = Interactive(UnsafeCell::new([false; WS_MAX]));

/// W2-FIX：per-ws-id 的 self 诊断行一次性门控（NORMAL 下 shell 空闲段
/// 周期性 op 6 重查——逐次打印 = 日志洪水；既有判定锚点全锚定首次调用）。
struct SelfPrinted(UnsafeCell<[bool; WS_MAX]>);
/// SAFETY：同 WsTable（非 pub、单 hart 顺序执行）。R1 (c) hart0 独占。
unsafe impl Sync for SelfPrinted {}

static SELF_PRINTED: SelfPrinted = SelfPrinted(UnsafeCell::new([false; WS_MAX]));

/// 标记 ws id 为交互式（内核装配域 guest 的注册点调用：ws 0 = kernel A、
/// NORMAL ws 1 = B workspace 内核、VERIFY ws 2 = SRST 收口相位的 WB）。
pub fn mark_interactive(ws_id: usize) {
    if ws_id >= WS_MAX {
        return;
    }
    // SAFETY：单 hart 顺序执行。
    unsafe { (&mut *INTERACTIVE.0.get())[ws_id] = true }
}

/// 交互式判定（ws_switch 三重校验第 (c) 项）。
fn is_interactive(ws_id: usize) -> bool {
    if ws_id >= WS_MAX {
        return false;
    }
    // SAFETY：单 hart 顺序执行。
    unsafe { (&*INTERACTIVE.0.get())[ws_id] }
}

/// self 诊断行是否已为该 ws id 打印过（一次性门控）。
fn self_printed(ws_id: usize) -> bool {
    if ws_id >= WS_MAX {
        return true;
    }
    // SAFETY：单 hart 顺序执行。
    unsafe { (&*SELF_PRINTED.0.get())[ws_id] }
}

fn mark_self_printed(ws_id: usize) {
    if ws_id >= WS_MAX {
        return;
    }
    // SAFETY：单 hart 顺序执行。
    unsafe { (&mut *SELF_PRINTED.0.get())[ws_id] = true }
}

/// W2：前台 ws id 承载（默认 0）。单 hart 顺序执行（同 WsTable 论证）。
struct Foreground(UnsafeCell<usize>);
/// SAFETY：同 WsTable（非 pub、单 hart 顺序执行）。R1 (c) hart0 独占。
unsafe impl Sync for Foreground {}

/// W2：B workspace boot 完成信号（同 WsTable 论证）。
struct BReady(UnsafeCell<bool>);
/// SAFETY：同 WsTable（非 pub、单 hart 顺序执行）。R1 (c) hart0 独占。
unsafe impl Sync for BReady {}

/// 当前前台 ws id（getchar 路由判定源）。
pub fn foreground() -> usize {
    // SAFETY：单 hart 顺序执行。R1 (c) hart0 独占。
    unsafe { *FOREGROUND.0.get() }
}

/// 前台 ws 的 guest 句柄（S4 `pick_next_fg`；未在册 → None）。
pub fn foreground_handle() -> Option<usize> {
    handle_of(foreground())
}

/// R8：本 hart 是否前台 guest 的宿主。
/// S1 单 hart：等价于 `current_ws_id() == Some(foreground())`。
pub fn is_foreground_host_hart() -> bool {
    current_ws_id() == Some(foreground())
}

/// R8：本 hart 可否碰 UART（poke + getchar）。
/// `-smp 1` 恒 true（唯一 hart 仍 poke 以 re-arm）。有副 hart 时仅前台宿主。
/// `inline(never)`：避免 release 把恒 true 内联后判 else 不可达。
#[inline(never)]
pub fn this_hart_may_touch_uart() -> bool {
    if crate::mp::secondary_started() == 0 {
        true
    } else {
        is_foreground_host_hart()
    }
}

pub(crate) fn set_foreground(id: usize) {
    // SAFETY：单 hart 顺序执行。
    unsafe { *FOREGROUND.0.get() = id }
}

/// B workspace 静默 boot 完成？
pub fn b_ready() -> bool {
    // SAFETY：单 hart 顺序执行。
    unsafe { *B_READY.0.get() }
}

/// 置位 B 静默 boot 完成信号（B 的 shell 首次 op 6 时调用）。
fn mark_b_ready() {
    // SAFETY：单 hart 顺序执行。
    unsafe { *B_READY.0.get() = true }
}

/// 当前活动 guest 的 ws id（按 ctx 指针与 CURRENT_GUESTS[tp] 比对——trap 上下文
/// 的当前 guest 即 syscall 12 的发出者）。不在 ws 表 → None（防御）。
pub fn current_ws_id() -> Option<usize> {
    for id in 0..WS_MAX {
        if let Some(h) = handle_of(id) {
            // SAFETY：单 hart trap 上下文顺序执行；仅指针比对，无跨界借用。
            unsafe {
                if let Some(c) = crate::lifecycle::ctx_mut(h) {
                    if (c as *mut crate::context::GuestContext as usize) == current_guest_ptr() {
                        return Some(id);
                    }
                }
            }
        }
    }
    None
}

/// 当前 guest 的 HiveBase resource identity。主体只能从活动 GuestContext 反查，
/// gateway 不接受 guest 寄存器自报 workspace/generation。
#[allow(dead_code)]
pub fn current_resource_identity() -> Option<WorkspaceResourceIdentity> {
    resource_identity(current_ws_id()?)
}

#[allow(dead_code)]
pub fn resource_identity(ws_id: usize) -> Option<WorkspaceResourceIdentity> {
    if ws_id >= WS_MAX {
        return None;
    }
    // SAFETY：单 hart trap/decision gate 内只读 workspace 表。
    unsafe {
        let slot = (&*WS.0.get())[ws_id];
        if slot.handle == WS_FREE || slot.generation == 0 {
            None
        } else {
            WorkspaceResourceIdentity::new(ws_id as u32, slot.generation)
        }
    }
}

fn slot_available(ws_id: usize) -> bool {
    if ws_id >= WS_MAX {
        return false;
    }
    // SAFETY：单 hart顺序模型。
    unsafe {
        let slot = (&*WS.0.get())[ws_id];
        slot.handle == WS_FREE && slot.generation != 0
    }
}

/// 固定注册（scenario：kernel guest = ws 0、B2 = ws 1）。
pub fn register(ws_id: usize, handle: usize) {
    // SAFETY：单 hart 顺序执行（模块头注释）。
    unsafe {
        let slot = &mut (&mut *WS.0.get())[ws_id];
        assert!(slot.handle == WS_FREE && slot.generation != 0);
        slot.handle = handle;
    }
}

/// 轮转循环的 guest 集快照：ws id → 句柄（WS_FREE = 未用）。
/// 返回 Copy 数组（单 hart 顺序模型下无并发读风险）。
pub fn snapshot() -> [usize; WS_MAX] {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let mut out = [WS_FREE; WS_MAX];
        for (i, s) in (&*WS.0.get()).iter().enumerate() {
            out[i] = s.handle;
        }
        out
    }
}

fn handle_of(ws_id: usize) -> Option<usize> {
    if ws_id >= WS_MAX {
        return None;
    }
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let h = (&*WS.0.get())[ws_id].handle;
        if h == WS_FREE {
            None
        } else {
            Some(h)
        }
    }
}

/// 释放 ws id（destroy 路径）。W2-FIX：交互标志一并清除——destroy 内核
/// guest 后同 ws id 可能被 first-fit 复用于动态探针，交互位不得残留。
fn release(ws_id: usize) {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let slot = &mut (&mut *WS.0.get())[ws_id];
        slot.handle = WS_FREE;
        slot.generation = slot.generation.checked_add(1).unwrap_or(0);
        (&mut *INTERACTIVE.0.get())[ws_id] = false;
    }
}

/// workspace op 分发（trap.rs ecall 0x57533132 条目调用；单 hart trap 上下文）。
/// 返回 (err, data)——字段表见 shared/ SYSCALL_WORKSPACE 契约。
/// MEM-1/6：op 7 grow / op 9 shrink 的 `reserved` = 2MiB 单位数（必须 ≥1）；
/// 其余 op 仍要求 reserved=0。
pub fn ws_dispatch(op: usize, id: usize, reserved: usize) -> (usize, usize) {
    if op == WS_OP_GROW {
        return ws_grow(id, reserved);
    }
    if op == WS_OP_SHRINK {
        return ws_shrink(id, reserved);
    }
    if reserved != 0 {
        // 内核侧已校验 reserved=0（op ≠ 7/9）；本检查为 HS 纵深防御。
        return (ERR_INVALID_ARG, 0);
    }
    match op {
        WS_OP_LIST => ws_list(),
        WS_OP_STATUS => ws_status(id),
        WS_OP_CREATE => ws_create(),
        WS_OP_DESTROY => ws_destroy(id),
        WS_OP_RESTART => ws_restart(id),
        WS_OP_SWITCH => ws_switch(id),
        WS_OP_SELF => ws_self(),
        WS_OP_QUOTA => ws_quota(id),
        _ => (ERR_INVALID_ARG, 0),
    }
}

/// switch(id)：控制台前台切换（W2）——前台 guest 独占 getchar 真实字符，
/// 后台一律 NoData。**W2-FIX 三重校验**（用户实测缺陷 1/2：switch 到死
/// guest/探针 = 前台死 guest → getchar 路由无处可去 → 交互冻结）：
/// 目标必须 (a) 在册、(b) Running、(c) 交互式——任一不满足 → InvalidArg
/// + HS 结构化诊断行 + **前台不变**（原语义「Dead/Done 也允许」废除：
/// 切换权归用户但死 guest 无输入语义，只会制造冻结）。HS 侧证据行原子
/// （putstr 在单 trap 执行流内完成，轮转只在 trap 边界发生——run.sh
/// 判定锚点纪律）。
fn ws_switch(id: usize) -> (usize, usize) {
    // 纯净面：B 不随 boot 自检创建；用户显式 switch 1 才懒装配。
    if id == 1 && handle_of(1).is_none() && crate::mode_clean() {
        let _ = ensure_workspace_b(false);
    }
    let handle = match handle_of(id) {
        Some(h) => h,
        None => {
            putstr("[hivebase] ws op: switch id ");
            putdec(id);
            putstr(" DENIED: out of range / not occupied (InvalidArg)\n");
            return (ERR_INVALID_ARG, 0);
        }
    };
    let ctx = crate::lifecycle::ctx(handle).expect("ws ctx must exist");
    // Ready 或 Running{hart} 均可切换（Ready = 可运行未上 hart）。
    if !ctx.state.is_live() {
        putstr("[hivebase] ws op: switch id ");
        putdec(id);
        putstr(" DENIED: guest not running (state = ");
        putdec(ctx.state.visible_code());
        putstr(") (InvalidArg)\n");
        return (ERR_INVALID_ARG, 0);
    }
    if !is_interactive(id) {
        putstr("[hivebase] ws op: switch id ");
        putdec(id);
        putstr(" DENIED: guest not interactive (dynamic probe) (InvalidArg)\n");
        return (ERR_INVALID_ARG, 0);
    }
    set_foreground(id);
    if crate::hs_note() {
        putstr("[hivebase] ws op: switch -> foreground ws id ");
        putdec(id);
        putstr(" (guest '");
        putstr(ctx.name_str());
        putstr("')\n");
    }
    (ERR_SUCCESS, 0)
}

/// 若 ws 1 空缺则装配 B 内核 guest。`'N'` 不在 boot 自检拉 B——只在
/// 用户 `ws switch 1` 时懒创建。`'D'` 仍由 A 首次 op 6 预创建（判定锚点）。
fn ensure_workspace_b(from_boot: bool) -> Option<usize> {
    if let Some(h) = handle_of(1) {
        return Some(h);
    }
    if !slot_available(1) {
        return None;
    }
    match crate::lifecycle::create_workspace_b_fixture("B2") {
        Ok(h) => {
            register(1, h);
            mark_interactive(1);
            if crate::hs_note() {
                if from_boot {
                    putstr("[hivebase] W2: A workspace boot complete (shell identity op 6) — B workspace created: ws id 1 (guest 'B2', handle ");
                } else {
                    putstr("[hivebase] W2: B workspace created: ws id 1 (guest 'B2', handle ");
                }
                putdec(h);
                putstr("), entry GPA 0x85000000 offset-mapped -> HPA 0x87000000, B-clone + shared cache + B-ramdisk (quiet NORMAL boot follows)\n");
            }
            Some(h)
        }
        Err(_) => {
            if crate::hs_note() {
                putstr("[hivebase] W2: B workspace create FAILED (see diagnostic above) — ws 1 remains unoccupied\n");
            }
            None
        }
    }
}

/// self()：自身 ws id + 是否前台（W2）——a1 = id | (前台?1:0)<<8。当前
/// guest 不在 ws 表 → InvalidArg（防御；syscall 12 只来自 ws 注册 guest）。
/// 副作用：非 0 ws id 的调用置 B_READY（B 静默 boot 完成信号）；ws 0 的
/// **首次**调用在 NORMAL 下触发 B workspace 创建（A boot 完成 → B 相位
/// 错开启动，避免双栈 boot 日志互切污染 A 判定——见 lib.rs W2 注释）。
/// **W2-FIX 门控**：诊断行 per-ws-id 首次打印后静默（NORMAL 下 shell
/// 空闲段周期重查 op 6 做前台跳变检测——逐次打印 = 日志洪水；既有判定
/// 锚点全锚定首次调用）；B 创建只在 A 的首次 op 6 触发（无门控时周期
/// 重查会在 `ws destroy 1` 后静默复活 B）。VERIFY 路径零变化（mode_normal
/// = false 恒不创建；WB 的 shell op 6 首行打印、后续静默）。
fn ws_self() -> (usize, usize) {
    let self_id = match current_ws_id() {
        Some(i) => i,
        None => {
            putstr("[hivebase] ws op: self DENIED: current guest not in ws table (InvalidArg)\n");
            return (ERR_INVALID_ARG, 0);
        }
    };
    let fg = if foreground() == self_id { 1 } else { 0 };
    let first = !self_printed(self_id);
    if first {
        if crate::hs_note() {
            putstr("[hivebase] ws op: self -> ws id ");
            putdec(self_id);
            putstr(" (foreground ");
            putdec(fg);
            putstr(")\n");
        }
        mark_self_printed(self_id);
    }
    if self_id != 0 {
        // B workspace 的 shell 已 GO——静默 boot 完成（VERIFY SRST 收口
        // 相位的确定性信号；NORMAL 下无害）。周期重查重复置位为幂等。
        mark_b_ready();
    } else if crate::mode_normal() && !crate::mode_clean() && first && handle_of(1).is_none() {
        // 'D'：A boot 完成（首次 op 6）→ 预创建 B（判定锚点 / 相位错开）。
        // 'N'：不自检拉 B——见 ws_switch 懒创建。
        let _ = ensure_workspace_b(true);
    }
    (ERR_SUCCESS, self_id | (fg << 8))
}

/// list：a1 = count | (bitmap << 8)（bit i = ws id i 在位）。
/// 附带 HS 侧证据行（架构师 review 2026-08-16：run.sh NORMAL 判定计数
/// 锚点必须是 HS 侧行——HS putstr 在单次 trap 执行流内完成、轮转只在
/// trap 边界发生，HS 行原子不可切分；app（VU）侧 putstr 可被轮转在任意
/// 字节切分，计数锚点会被切碎误报）。
fn ws_list() -> (usize, usize) {
    let mut count = 0usize;
    let mut bitmap = 0usize;
    for id in 0..WS_MAX {
        if handle_of(id).is_some() {
            count += 1;
            bitmap |= 1 << id;
        }
    }
    if crate::hs_note() {
        putstr("[hivebase] ws op: list -> ");
        putdec(count);
        putstr(" guests, bitmap ");
        puthex(bitmap);
        putstr("\n");
    }
    (ERR_SUCCESS, count | (bitmap << 8))
}

/// status(id)：a1 = state | (region_start << 8)（对外码 Running=0/Dead=1/
/// Done=2；Ready 与 Running{hart} 都报 0）。id 越界/不在位 → InvalidArg。
fn ws_status(id: usize) -> (usize, usize) {
    let handle = match handle_of(id) {
        Some(h) => h,
        None => {
            putstr("[hivebase] ws op: status id ");
            putdec(id);
            putstr(" DENIED: out of range / not occupied (InvalidArg)\n");
            return (ERR_INVALID_ARG, 0);
        }
    };
    let ctx = match crate::lifecycle::ctx(handle) {
        Some(c) => c,
        None => return (ERR_INVALID_ARG, 0),
    };
    let state = ctx.state.visible_code();
    (ERR_SUCCESS, state | (ctx.region_start << 8))
}

/// quota(id)：回复 region_size 字节（MEM-5）。不改 status 打包。
fn ws_quota(id: usize) -> (usize, usize) {
    let handle = match handle_of(id) {
        Some(h) => h,
        None => {
            putstr("[hivebase] ws op: quota id ");
            putdec(id);
            putstr(" DENIED: out of range / not occupied (InvalidArg)\n");
            return (ERR_INVALID_ARG, 0);
        }
    };
    let ctx = match crate::lifecycle::ctx(handle) {
        Some(c) => c,
        None => return (ERR_INVALID_ARG, 0),
    };
    if crate::hs_note() {
        putstr("[hivebase] ws op: quota -> ws id ");
        putdec(id);
        putstr(", size ");
        putdec(ctx.region_size >> 20);
        putstr(" MiB\n");
    }
    (ERR_SUCCESS, ctx.region_size)
}

/// create：区域分配器取 2MiB 区块 + 页表组 + guest 槽 → 恒等映射 + 探针
/// memcpy → ws 表注册（轮转集接入）。回复新 ws id。任一资源耗尽 →
/// NoSpace 结构化拒绝。
fn ws_create() -> (usize, usize) {
    // 第一个空闲 ws id（first-fit；0/1 已固定注册）。
    let ws_id = match (0..WS_MAX).find(|&i| slot_available(i)) {
        Some(i) => i,
        None => {
            putstr("[hivebase] ws op: create DENIED: ws id space exhausted (NoSpace)\n");
            return (ERR_NOSPACE, 0);
        }
    };
    if ws_id < 2 {
        // 不可达防御：ws 0/1 在 run_rotation 前恒已固定注册（syscall 12
        // 本身来自 kernel guest 的运行期——注册必已发生）。
        putstr("[hivebase] ws op: create DENIED: fixed ws ids 0/1 not registered (NoSpace)\n");
        return (ERR_NOSPACE, 0);
    }
    let name = WS_NAMES[ws_id - 2];
    let handle = match crate::lifecycle::create(
        name,
        WS_REGION_SIZE,
        &raw const guest_w_start,
        &raw const guest_w_end,
    ) {
        Ok(h) => h,
        Err(_) => {
            // lifecycle::create 内部已打印结构化诊断（区域/页表/表满）。
            return (ERR_NOSPACE, 0);
        }
    };
    // 追加共享包 cache 区 R|X 映射（B2 同款 G 阶段装配面；探针本身不再
    // 读模式字节——W2-FIX 起恒 spin，见 guest_w.S 头注释；映射保留为
    // 动态 guest 与 B2 一致的标准 G 阶段形态）。cache 区（0x89000000）与
    // ws 区域（0x8E200000，W2 起——B-ramdisk/B-clone 预留前移）同属
    // root 索引 2、共用同一中间表——追加不零化（build_identity_map 已
    // 零化并建好区域条目）。
    let ctx0 = crate::lifecycle::ctx(handle).expect("ws guest ctx must exist");
    let mid = ctx0.hgatp_root + crate::alloc::PT_GROUP_MID_OFF;
    unsafe {
        crate::mmu::build_shared_map(
            ctx0.hgatp_root,
            mid,
            crate::context::SHARED_CACHE_START,
            crate::context::SHARED_CACHE_SIZE,
        );
    }
    register(ws_id, handle);
    let ctx = crate::lifecycle::ctx(handle).expect("ws guest ctx must exist");
    if crate::hs_note() {
        putstr("[hivebase] ws op: create -> ws id ");
        putdec(ws_id);
        putstr(" (guest '");
        putstr(name);
        putstr("', handle ");
        putdec(handle);
        putstr("), region ");
        puthex(ctx.region_start);
        putstr("..");
        puthex(ctx.region_start + ctx.region_size);
        putstr(" (2 MiB, identity probe loaded, joined rotation)\n");
    }
    (ERR_SUCCESS, ws_id)
}

/// destroy(id)：真实回收（区域/页表组/槽/ws id）。id 0 = kernel guest →
/// InvalidArg；越界/不在位 → InvalidArg。Running guest 先置 Dead（终止 +
/// 回收——目标 guest 必非活动 guest，见模块头论证）。
fn ws_destroy(id: usize) -> (usize, usize) {
    match ws_destroy_impl(id) {
        Ok(()) => {
            if crate::hs_note() {
                putstr("[hivebase] ws op: destroy -> ws id ");
                putdec(id);
                putstr(" reclaimed (region freed, reusable)\n");
            }
            (ERR_SUCCESS, 0)
        }
        Err(e) => (e, 0),
    }
}

/// destroy 无日志实现（restart 复用；失败时不打印——由调用方打印）。
fn ws_destroy_impl(id: usize) -> Result<(), usize> {
    if id == 0 {
        putstr(
            "[hivebase] ws op: destroy id 0 DENIED: kernel guest is not destroyable (InvalidArg)\n",
        );
        return Err(ERR_INVALID_ARG);
    }
    let handle = handle_of(id).ok_or(ERR_INVALID_ARG)?;
    // SAFETY：单 hart trap 上下文顺序执行；handle 在界内且占用。
    unsafe {
        let ctx = crate::lifecycle::ctx_mut(handle).ok_or(ERR_INVALID_ARG)?;
        // 纵深防御：活动 guest（当前 trap 中的 guest）不可销毁——ws ops
        // 只从活动 guest A 发出且 id 0 已拒，本检查理论不可达，保留为
        // 边界守卫。
        if (ctx as *mut crate::context::GuestContext as usize) == current_guest_ptr() {
            putstr("[hivebase] ws op: destroy DENIED: active guest (InvalidArg)\n");
            return Err(ERR_INVALID_ARG);
        }
        if ctx.state.is_live() {
            // ws destroy = 终止 + 回收（B2 的 Running 拒绝守卫针对活动
            // guest 的抢占语义；ws 语义下目标 guest 已静止，Ready 亦同）。
            ctx.state = GuestState::Dead;
        }
    }
    crate::lifecycle::destroy(handle).map_err(|_| ERR_INVALID_ARG)?;
    release(id);
    Ok(())
}

/// restart(id)：destroy-if-occupied + create（同区重建——first-fit 记录序
/// 保证，见模块头行级核算）。回复新 ws id（first-fit = 原 id）。id 0 →
/// InvalidArg；创建资源耗尽 → NoSpace。
fn ws_restart(id: usize) -> (usize, usize) {
    if id == 0 {
        putstr(
            "[hivebase] ws op: restart id 0 DENIED: kernel guest is not restartable (InvalidArg)\n",
        );
        return (ERR_INVALID_ARG, 0);
    }
    if id >= WS_MAX {
        putstr("[hivebase] ws op: restart id ");
        putdec(id);
        putstr(" DENIED: out of range (InvalidArg)\n");
        return (ERR_INVALID_ARG, 0);
    }
    if handle_of(id).is_some() {
        if let Err(e) = ws_destroy_impl(id) {
            return (e, 0);
        }
    }
    let (err, new_id) = ws_create();
    if err == ERR_SUCCESS {
        if crate::hs_note() {
            let ctx = crate::lifecycle::ctx(handle_of(new_id).expect("ws ctx"))
                .expect("ws guest ctx must exist");
            putstr("[hivebase] ws op: restart -> ws id ");
            putdec(new_id);
            putstr(" recreated (destroy + create), region ");
            puthex(ctx.region_start);
            putstr("\n");
        }
    }
    (err, new_id)
}

/// grow(id, units)：把动态 guest 的 HPA 区域向高地址扩 `units` 个 2MiB
/// （MEM-1）。id 0/1 不可 grow（kernel A / B2 两侧都是 in-use 预留，
/// 即便允许也会 NoSpace——显式 InvalidArg 比静默失败清楚）；units=0
/// 或溢出 → InvalidArg；无紧邻空闲 → NoSpace。成功 data = 新 size 字节。
/// create 默认仍 2MiB：grow 后 destroy 的记录变大，下次 create first-fit
/// 仍命中同一 start（W1 复用起点不变量）。
fn ws_grow(id: usize, units: usize) -> (usize, usize) {
    if id < 2 || id >= WS_MAX {
        putstr("[hivebase] ws op: grow id ");
        putdec(id);
        putstr(" DENIED: id 0/1 / out of range (InvalidArg)\n");
        return (ERR_INVALID_ARG, 0);
    }
    let extra = match units.checked_mul(WS_REGION_SIZE) {
        Some(e) if e > 0 => e,
        _ => {
            putstr("[hivebase] ws op: grow id ");
            putdec(id);
            putstr(" DENIED: units must be >= 1 (InvalidArg)\n");
            return (ERR_INVALID_ARG, 0);
        }
    };
    let handle = match handle_of(id) {
        Some(h) => h,
        None => {
            putstr("[hivebase] ws op: grow id ");
            putdec(id);
            putstr(" DENIED: not occupied (InvalidArg)\n");
            return (ERR_INVALID_ARG, 0);
        }
    };
    // SAFETY：单 hart trap 上下文；handle 在册。
    let (start, old_size, root) = unsafe {
        match crate::lifecycle::ctx_mut(handle) {
            Some(ctx) => (ctx.region_start, ctx.region_size, ctx.hgatp_root),
            None => return (ERR_INVALID_ARG, 0),
        }
    };
    let mid = root + crate::alloc::PT_GROUP_MID_OFF;
    // 先吃紧邻（MEM-1）。失败则 PT-3 散帧：GPA 窗口向高长、HPA 可非邻。
    if let Ok(new_size) = crate::alloc::region_grow(start, extra) {
        unsafe {
            crate::mmu::extend_identity_map(root, mid, start + old_size, extra);
            crate::mmu::hfence_gvma();
            if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
                ctx.region_size = new_size;
                ctx.prefix_size = new_size;
            }
        }
        if crate::hs_note() {
            putstr("[hivebase] ws op: grow -> ws id ");
            putdec(id);
            putstr(", region ");
            puthex(start);
            putstr(" size ");
            putdec(new_size >> 20);
            putstr(" MiB\n");
        }
        return (ERR_SUCCESS, new_size);
    }
    let units_n = extra / WS_REGION_SIZE;
    let extra_n = unsafe {
        crate::lifecycle::ctx_mut(handle)
            .map(|c| c.extra_n as usize)
            .unwrap_or(0)
    };
    if extra_n + units_n > 16 {
        putstr("[hivebase] ws op: grow id ");
        putdec(id);
        putstr(" DENIED: scatter slot exhausted (NoSpace)\n");
        return (ERR_NOSPACE, 0);
    }
    let mut got: [usize; 16] = [0; 16];
    let mut n = 0usize;
    while n < units_n {
        match crate::alloc::region_alloc(WS_REGION_SIZE) {
            Ok((hpa, _)) => {
                got[n] = hpa;
                n += 1;
            }
            Err(_) => {
                for i in 0..n {
                    let _ = crate::alloc::region_free(got[i], WS_REGION_SIZE);
                }
                putstr("[hivebase] ws op: grow id ");
                putdec(id);
                putstr(" DENIED: no free frame (NoSpace)\n");
                return (ERR_NOSPACE, 0);
            }
        }
    }
    unsafe {
        if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
            let mut gpa = start + ctx.region_size;
            for i in 0..n {
                crate::mmu::map_frame(root, mid, gpa, got[i]);
                let slot = ctx.extra_n as usize;
                ctx.extra_hpa[slot] = got[i];
                ctx.extra_n = ctx.extra_n.saturating_add(1);
                if crate::hs_note() {
                    putstr("[hivebase] PT-3 scatter: ws id ");
                    putdec(id);
                    putstr(" GPA ");
                    puthex(gpa);
                    putstr(" -> HPA ");
                    puthex(got[i]);
                    putstr("\n");
                }
                gpa += WS_REGION_SIZE;
            }
            ctx.region_size = ctx.region_size + extra;
            crate::mmu::hfence_gvma();
        }
    }
    let new_size = old_size + extra;
    if crate::hs_note() {
        putstr("[hivebase] ws op: grow -> ws id ");
        putdec(id);
        putstr(", region ");
        puthex(start);
        putstr(" size ");
        putdec(new_size >> 20);
        putstr(" MiB (scatter)\n");
    }
    (ERR_SUCCESS, new_size)
}

/// shrink(id, units)：从高地址收回 `units` 个 2MiB（MEM-6）。id 0/1 不可；
/// 剩余必须 ≥ 2MiB；units=0 或溢出 → InvalidArg；不够削 / 无槽 → NoSpace。
fn ws_shrink(id: usize, units: usize) -> (usize, usize) {
    if id < 2 || id >= WS_MAX {
        putstr("[hivebase] ws op: shrink id ");
        putdec(id);
        putstr(" DENIED: id 0/1 / out of range (InvalidArg)\n");
        return (ERR_INVALID_ARG, 0);
    }
    let extra = match units.checked_mul(WS_REGION_SIZE) {
        Some(e) if e > 0 => e,
        _ => {
            putstr("[hivebase] ws op: shrink id ");
            putdec(id);
            putstr(" DENIED: units must be >= 1 (InvalidArg)\n");
            return (ERR_INVALID_ARG, 0);
        }
    };
    let handle = match handle_of(id) {
        Some(h) => h,
        None => {
            putstr("[hivebase] ws op: shrink id ");
            putdec(id);
            putstr(" DENIED: not occupied (InvalidArg)\n");
            return (ERR_INVALID_ARG, 0);
        }
    };
    // SAFETY：单 hart trap 上下文；handle 在册。
    let (start, old_size, root) = unsafe {
        match crate::lifecycle::ctx_mut(handle) {
            Some(ctx) => (ctx.region_start, ctx.region_size, ctx.hgatp_root),
            None => return (ERR_INVALID_ARG, 0),
        }
    };
    if extra >= old_size || old_size - extra < WS_REGION_SIZE {
        putstr("[hivebase] ws op: shrink id ");
        putdec(id);
        putstr(" DENIED: remaining must be >= 2 MiB (InvalidArg)\n");
        return (ERR_INVALID_ARG, 0);
    }
    let mid = root + crate::alloc::PT_GROUP_MID_OFF;
    let mut remain = extra;
    unsafe {
        if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
            while remain >= WS_REGION_SIZE && ctx.extra_n > 0 {
                let i = ctx.extra_n as usize - 1;
                let hpa = ctx.extra_hpa[i];
                let gpa = start + ctx.prefix_size + i * WS_REGION_SIZE;
                crate::mmu::unmap_frame(mid, gpa);
                let _ = crate::alloc::region_free(hpa, WS_REGION_SIZE);
                ctx.extra_hpa[i] = 0;
                ctx.extra_n -= 1;
                ctx.region_size -= WS_REGION_SIZE;
                remain -= WS_REGION_SIZE;
            }
        }
    }
    let new_size = if remain == 0 {
        old_size - extra
    } else {
        match crate::alloc::region_shrink(start, remain) {
            Ok(n) => n,
            Err(_) => {
                putstr("[hivebase] ws op: shrink id ");
                putdec(id);
                putstr(" DENIED: cannot return high end (NoSpace)\n");
                return (ERR_NOSPACE, 0);
            }
        }
    };
    unsafe {
        if remain > 0 {
            crate::mmu::shrink_identity_map(root, mid, start + new_size, remain);
            if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
                ctx.prefix_size = new_size;
                ctx.region_size = new_size;
            }
        }
        crate::mmu::hfence_gvma();
        if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
            ctx.region_size = new_size;
        }
    }
    if crate::hs_note() {
        putstr("[hivebase] ws op: shrink -> ws id ");
        putdec(id);
        putstr(", region ");
        puthex(start);
        putstr(" size ");
        putdec(new_size >> 20);
        putstr(" MiB\n");
    }
    (ERR_SUCCESS, new_size)
}

}

const M:usize=2*1024*1024;
fn dispatch(op:usize,id:usize,n:usize)->(usize,usize){workspace::ws_dispatch(op,id,n)}
fn state(id:usize)->context::GuestContext{let h=workspace::snapshot()[id];lifecycle::ctx(h).unwrap()}
fn setup(b:bool){alloc::init();alloc::region_alloc(16*1024*1024).unwrap();let h=lifecycle::fixture("A",context::KERNEL_GUEST_START);workspace::register(0,h);workspace::mark_interactive(0);if b{let h=lifecycle::fixture("B",context::B_GUEST_START);workspace::register(1,h);workspace::mark_interactive(1)}}
fn pair()->(context::GuestContext,usize){assert_eq!(dispatch(2,0,0),(0,2));assert_eq!(dispatch(2,0,0),(0,3));(state(2),state(3).region_start)}
fn main(){let case=std::env::args().nth(1).unwrap();setup(case!="clean-create");match case.as_str(){
 "clean-create"=>{let free=alloc::region_free_total();let r=dispatch(2,0,0);println!("{{\"case\":\"{}\",\"err\":{},\"id\":{},\"free_bytes\":{},\"slot_1_free\":true}}",case,r.0,r.1,free);assert_eq!(r,(9,0));}
 "present-B-create"=>{let r=dispatch(2,0,0);println!("{{\"case\":\"{}\",\"err\":{},\"id\":{}}}",case,r.0,r.1);assert_eq!(r,(0,2));}
 "switch-probe"=>{assert_eq!(dispatch(2,0,0),(0,2));let r=dispatch(5,2,0);println!("{{\"case\":\"{}\",\"err\":{},\"foreground\":{}}}",case,r.0,workspace::foreground());assert_eq!(r.0,4);assert_eq!(workspace::foreground(),0);}
 "generation-reuse"=>{assert_eq!(dispatch(2,0,0),(0,2));let before=workspace::resource_identity(2).unwrap();assert_eq!(dispatch(3,2,0).0,0);assert_eq!(dispatch(2,0,0),(0,2));let after=workspace::resource_identity(2).unwrap();println!("{{\"case\":\"{}\",\"before\":{:?},\"after\":{:?},\"distinct\":{}}}",case,format!("{:?}",before),format!("{:?}",after),before!=after);assert_ne!(before,after);}
 "scatter-append"=>{pair();assert_eq!(dispatch(7,2,1).0,0);assert_eq!(dispatch(7,2,1).0,0);let c=state(2);let valid=c.region_size==c.prefix_size+c.extra_n as usize*M;println!("{{\"case\":\"{}\",\"total_mib\":{},\"prefix_mib\":{},\"scatter\":{},\"invariant\":{}}}",case,c.region_size>>20,c.prefix_size>>20,c.extra_n,valid);assert!(valid);}
 "scatter-then-contiguous"|"scatter-shrink-reuse"=>{let(first,neighbor)=pair();assert_eq!(dispatch(7,2,1).0,0);let scatter=state(2).extra_hpa[0];assert_eq!(dispatch(3,3,0).0,0);let r=dispatch(7,2,1);let c=state(2);let valid=c.region_size==c.prefix_size+c.extra_n as usize*M;if case=="scatter-then-contiguous"{println!("{{\"case\":\"{}\",\"err\":{},\"reported_mib\":{},\"prefix_mib\":{},\"scatter\":{},\"invariant\":{},\"old_scatter_gpa\":{},\"old_scatter_hpa\":{},\"new_tail_gpa\":{},\"new_tail_hpa\":{}}}",case,r.0,r.1>>20,c.prefix_size>>20,c.extra_n,valid,first.region_start+M,mmu::lookup(c.hgatp_root,first.region_start+M),first.region_start+2*M,mmu::lookup(c.hgatp_root,first.region_start+2*M));assert!(!valid);}else{let s=dispatch(9,2,1);let after=state(2);let stale=mmu::lookup(after.hgatp_root,first.region_start+M);let(reused,_)=alloc::region_alloc(M).unwrap();println!("{{\"case\":\"{}\",\"shrink_err\":{},\"reported_mib\":{},\"prefix_mib\":{},\"scatter\":{},\"stale_mapping_hpa\":{},\"reallocated_hpa\":{},\"mapping_points_to_reused\":{}}}",case,s.0,s.1>>20,after.prefix_size>>20,after.extra_n,stale,reused,stale==reused);assert_eq!(stale,scatter);assert_eq!(stale,reused);}}
 "restart-lower-hole"=>{pair();let before=state(3).region_start;assert_eq!(dispatch(3,2,0).0,0);let r=dispatch(4,3,0);let after=state(r.1).region_start;println!("{{\"case\":\"{}\",\"requested_id\":3,\"err\":{},\"returned_id\":{},\"before_hpa\":{},\"after_hpa\":{},\"same_hpa\":{}}}",case,r.0,r.1,before,after,before==after);}
 _=>panic!("unknown case")}}
