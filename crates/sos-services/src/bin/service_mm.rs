//! `service-mm` —— 统一 4 KiB 页帧与 2 MiB 连续块分配服务（4 KiB W^X PIE，固定根服务 PID 2）。
//!
//! 职责（机制在微内核、分配策略在用户态服务）：
//! - 统一管理 Workspace 内 `0x8520_0000..0x8900_0000` 物理窗口（最多 31 × 2 MiB 帧 = 15,872 × 4 KiB 页）；
//! - 启动时从 `BOOT_BUNDLE_GPA` (`0x8520_1000`) 读取 `total_boot_pages`，将帧 0 内 `idle`/`service-pm`/`service-mm`
//!   引导页标记为 `PAGE_BOOT` 永久钉住，其余页按需作为 4 KiB 页池分配；
//! - 动态感知交互式工作区在线扩容（`WS_OP_QUOTA`：32 MiB 基础 15 帧，在线 `ws grow` 最高扩展至 64 MiB / 31 帧），
//!   并通过 `CMD_MM_SHRINK` 在 `ws shrink` 前严格校验尾部待回收帧零活跃分配；
//! - 任一空闲 2 MiB 帧均可按需作为 2 MiB 大页数据块（`CMD_ALLOC`）或 512 × 4 KiB 细粒度页帧（`CMD_ALLOC_PAGE`），
//!   当某页帧内 4 KiB 页全部释放（`used_pages == 0`）时立即自动恢复为可分配 2 MiB 帧，零永久碎片；
//! - `CMD_RECLAIM`：进程退出或受监督服务崩溃重启时按 owner 批量解映射并回收名下全部 2 MiB 块与 4 KiB 页。

#![no_std]
#![no_main]

use core::cell::UnsafeCell;
use core::panic::PanicInfo;

use shared::boot_bundle::{BootBundleHeader, BOOT_BUNDLE_GPA, BOOT_BUNDLE_MAGIC};
use shared::{Error, Message, PAGE_PERM_R};
use sos_services::blk_protocol::BLK_PID;
use sos_services::console::{klog, klog_dec, klog_hex, putdec, putstr};
use sos_services::mm_protocol::{
    encode_mem_info_reply, MemInfo, ALLOC_PAGE_CONSUME_COMMIT, BLOCK_VA, CMD_ALLOC,
    CMD_ALLOC_PAGE, CMD_FREE, CMD_FREE_PAGE, CMD_LEASE_BIND, CMD_MAP, CMD_MEM_INFO, CMD_MM_COMMIT,
    CMD_MM_SHRINK, CMD_MM_STATS, CMD_RECLAIM, CMD_SHUTDOWN, COMMIT_OP_ADD, COMMIT_OP_QUERY,
    COMMIT_OP_SET, COMMIT_OP_SUB, MAX_PROC_COMMIT_PAGES, MM_MAP_OWNER_VERIFIED_PROXY, PAGE_SIZE,
    PERM_R, PERM_RW,
};
use sos_services::net_protocol::NET_PID;
use sos_services::pm_protocol::{MM_PID, PM_PID};
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::store_protocol::{ASM_PID, ST_PID};
use sos_services::syscall;
use sos_services::vfs_protocol::VFS_PID;

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
#[export_name = "_start"]
pub extern "C" fn __service_entry() -> ! {
    rust_main()
}

/// 统一物理池起点（内核独占 `0x8500_0000..0x8520_0000`；帧 0..31 覆盖 `0x8520_0000..0x8900_0000`）。
const POOL_BASE_GPA: usize = 0x8520_0000;
const MEGAPAGE: usize = 0x20_0000;
const PAGES_PER_FRAME: usize = MEGAPAGE / PAGE_SIZE; // 512
const BASE_FRAMES: usize = 15; // 32 MiB 基础配额减 2 MiB 内核帧 = 15 帧
const MAX_FRAMES: usize = 31; // 64 MiB 扩容上限减 2 MiB 内核帧 = 31 帧

const BLOCK_FREE: u8 = 0xFF;
const PAGE_BOOT: u8 = 0xFE;
const PAGE_FREE: u8 = 0xFF;

/// MM 内部清零 2 MiB 大页与 4 KiB 单页的专用瞬时映射窗口（互不重叠）。
const MM_CLEAR_BLOCK_VA: usize = 0x6000_0000;
const MM_SCRATCH_PAGE_VA: usize = 0x6200_0000;

#[inline]
const fn pack_page(owner: u8, va_pfn: u32) -> u32 {
    (owner as u32) | ((va_pfn & 0x00FF_FFFF) << 8)
}

#[inline]
const fn page_owner(entry: u32) -> u8 {
    (entry & 0xFF) as u8
}

#[inline]
const fn page_va(entry: u32) -> usize {
    ((entry >> 8) as usize) << 12
}

const EMPTY_PAGE_ENTRY: u32 = pack_page(PAGE_FREE, 0);

#[derive(Clone, Copy)]
struct FrameMeta {
    block_owner: u8,
    lease_holder: u8,
    used_pages: u16,
    block_va: usize,
    lease_va: usize,
    pages: [u32; PAGES_PER_FRAME],
}

impl FrameMeta {
    const EMPTY: Self = Self {
        block_owner: BLOCK_FREE,
        lease_holder: 0,
        used_pages: 0,
        block_va: 0,
        lease_va: 0,
        pages: [EMPTY_PAGE_ENTRY; PAGES_PER_FRAME],
    };
}

struct FramePool {
    active_frames: usize,
    boot_pages: usize,
    /// ADR-T7 每进程已承诺但尚未物化的匿名可写 4KiB 页配额（如 K2 64KiB 弹性栈懒加载余量或运行堆预留），
    /// 严格满足 `occupied_pages + sum(committed_reserve) <= active_frames * PAGES_PER_FRAME`（零无担保 Overcommit）。
    committed_reserve: [u16; shared::MAX_PROCS],
    frames: [FrameMeta; MAX_FRAMES],
}

impl FramePool {
    const fn new() -> Self {
        Self {
            active_frames: BASE_FRAMES,
            boot_pages: 0,
            committed_reserve: [0; shared::MAX_PROCS],
            frames: [FrameMeta::EMPTY; MAX_FRAMES],
        }
    }

    #[inline]
    fn capacity_pages(&self, active: usize) -> usize {
        active * PAGES_PER_FRAME
    }

    fn occupied_pages(&self, active: usize) -> usize {
        let mut used = 0usize;
        for f in 0..active {
            let fr = &self.frames[f];
            if fr.block_owner != BLOCK_FREE {
                used += PAGES_PER_FRAME;
            } else {
                used += fr.used_pages as usize;
            }
        }
        used
    }

    fn reserved_pages(&self) -> usize {
        let mut total = 0usize;
        for pid in 1..shared::MAX_PROCS {
            total += self.committed_reserve[pid] as usize;
        }
        total
    }

    #[inline]
    fn committed_pages(&self, active: usize) -> usize {
        self.occupied_pages(active).saturating_add(self.reserved_pages())
    }

    #[inline]
    fn avail_commit_pages(&self, active: usize) -> usize {
        self.capacity_pages(active)
            .saturating_sub(self.committed_pages(active))
    }
}

struct PoolCell(UnsafeCell<FramePool>);
unsafe impl Sync for PoolCell {}
static POOL: PoolCell = PoolCell(UnsafeCell::new(FramePool::new()));

struct MsgCell(UnsafeCell<Message>);
unsafe impl Sync for MsgCell {}
static RECV: MsgCell = MsgCell(UnsafeCell::new(Message::new()));
static REPLY: MsgCell = MsgCell(UnsafeCell::new(Message::new()));

#[inline]
fn frame_gpa(f: usize) -> usize {
    POOL_BASE_GPA + f * MEGAPAGE
}

#[inline]
fn frame_index(gpa: usize) -> Option<usize> {
    if gpa < POOL_BASE_GPA || (gpa - POOL_BASE_GPA) % MEGAPAGE != 0 {
        return None;
    }
    let idx = (gpa - POOL_BASE_GPA) / MEGAPAGE;
    (idx < MAX_FRAMES).then_some(idx)
}

fn init_pool() {
    let err = syscall::map_page(MM_PID, MM_SCRATCH_PAGE_VA, BOOT_BUNDLE_GPA, PAGE_PERM_R);
    if err != Error::Success {
        panic!("boot bundle header map failed");
    }
    let (magic, total_boot_pages) = unsafe {
        let hdr = &*(MM_SCRATCH_PAGE_VA as *const BootBundleHeader);
        let m = core::ptr::read_volatile(&hdr.magic);
        let t = core::ptr::read_volatile(&hdr.total_boot_pages) as usize;
        (m, t)
    };
    let _ = syscall::unmap_page(MM_PID, MM_SCRATCH_PAGE_VA);
    if magic != BOOT_BUNDLE_MAGIC || !(2..=PAGES_PER_FRAME).contains(&total_boot_pages) {
        panic!("invalid boot bundle header");
    }

    unsafe {
        let pool = &mut *POOL.0.get();
        pool.boot_pages = total_boot_pages;
        let f0 = &mut pool.frames[0];
        f0.block_owner = BLOCK_FREE;
        f0.used_pages = total_boot_pages as u16;
        for p in 0..total_boot_pages {
            f0.pages[p] = pack_page(PAGE_BOOT, 0);
        }
    }
    refresh_active_frames();
}

fn refresh_active_frames() -> usize {
    let ws_id = syscall::my_ws_id() as usize;
    let (err, qbytes) = syscall::workspace(shared::WS_OP_QUOTA as usize, ws_id, 0);
    unsafe {
        let pool = &mut *POOL.0.get();
        if err == Error::Success && qbytes >= 2 * MEGAPAGE {
            let qframes = (qbytes / MEGAPAGE).saturating_sub(1).clamp(1, MAX_FRAMES);
            pool.active_frames = qframes;
        }
        pool.active_frames
    }
}

pub fn rust_main() -> ! {
    init_pool();
    let active = unsafe { (&*POOL.0.get()).active_frames };
    klog("[service-mm] ready (unified 4KiB/2MiB pool, ");
    klog_dec(active);
    klog(" active frames)\n");

    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        if syscall::ipc_recv(msg) != Error::Success {
            continue;
        }
        let sender = msg.sender as usize;
        if msg.payload[0] == CMD_SHUTDOWN {
            if sender != PM_PID {
                reply(sender, CMD_SHUTDOWN, Error::CapDenied, 0, 0);
                continue;
            }
            reply(sender, CMD_SHUTDOWN, Error::Success, 0, 0);
            let mut req = Message::new();
            req.payload[0] = CMD_EXIT_REQUEST;
            let _ = syscall::ipc_send(PM_PID, &req);
            wait_exit_approval();
        }
        dispatch_cmd(sender, msg);
    }
}

fn dispatch_cmd(sender: usize, msg: &Message) {
    match msg.payload[0] {
        CMD_ALLOC => handle_alloc(sender, msg),
        CMD_FREE => handle_free(sender, msg),
        CMD_MAP => handle_map(sender, msg),
        CMD_RECLAIM => handle_reclaim(sender, msg),
        CMD_ALLOC_PAGE => handle_alloc_page(sender, msg),
        CMD_FREE_PAGE => handle_free_page(sender, msg),
        CMD_MM_STATS => handle_mm_stats(sender),
        CMD_MEM_INFO => handle_mem_info(sender),
        CMD_MM_SHRINK => handle_mm_shrink(sender, msg),
        CMD_MM_COMMIT => handle_mm_commit(sender, msg),
        CMD_LEASE_BIND => handle_lease_bind(sender, msg),
        CMD_SHUTDOWN => {
            if sender != PM_PID {
                reply(sender, CMD_SHUTDOWN, Error::CapDenied, 0, 0);
            }
        }
        other => {
            klog("[service-mm] unknown command ");
            klog_dec(other as usize);
            klog(" from pid ");
            klog_dec(sender);
            klog("\n");
        }
    }
}

fn wait_exit_approval() -> ! {
    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        if syscall::ipc_recv(msg) != Error::Success {
            continue;
        }
        if msg.sender as usize == PM_PID && msg.payload[0] == CMD_EXIT_REQUEST {
            syscall::process_exit();
        }
        dispatch_cmd(msg.sender as usize, msg);
    }
}

fn app_work_block(owner: usize) -> Option<usize> {
    let active = refresh_active_frames();
    let pool = unsafe { &*POOL.0.get() };
    (0..active)
        .find(|&f| {
            pool.frames[f].block_owner as usize == owner
                && pool.frames[f].block_va == shared::app_fs::WORK_VA
        })
        .map(frame_gpa)
}

fn handle_alloc(sender: usize, msg: &Message) {
    if sender == 0 || sender >= shared::MAX_PROCS {
        reply(sender, CMD_ALLOC, Error::InvalidPid, 0, 0);
        return;
    }
    let va_raw = u64::from_le_bytes(msg.payload[8..16].try_into().unwrap()) as usize;
    let va = if (0x4000_0000..0x8000_0000).contains(&va_raw) && va_raw % MEGAPAGE == 0 {
        va_raw
    } else {
        BLOCK_VA
    };
    if va == shared::app_fs::WORK_VA {
        if let Some(gpa) = app_work_block(sender) {
            reply(sender, CMD_ALLOC, Error::Success, va, gpa);
            return;
        }
    }

    let active = refresh_active_frames();
    let idx = unsafe {
        let pool = &*POOL.0.get();
        if pool.avail_commit_pages(active) < PAGES_PER_FRAME {
            None
        } else {
            (1..active).find(|&f| {
                pool.frames[f].block_owner == BLOCK_FREE && pool.frames[f].used_pages == 0
            })
        }
    };
    let Some(f) = idx else {
        klog("[service-mm] alloc denied: no uncommitted 2MiB frame\n");
        reply(sender, CMD_ALLOC, Error::NoFreeSlot, 0, 0);
        return;
    };

    let gpa = frame_gpa(f);
    let err = syscall::map_block(MM_PID, MM_CLEAR_BLOCK_VA, gpa, PERM_RW);
    if err != Error::Success {
        reply(sender, CMD_ALLOC, err, 0, 0);
        return;
    }
    unsafe { core::ptr::write_bytes(MM_CLEAR_BLOCK_VA as *mut u8, 0, MEGAPAGE) };
    let err = syscall::unmap_block(MM_PID, MM_CLEAR_BLOCK_VA);
    if err != Error::Success {
        reply(sender, CMD_ALLOC, err, 0, 0);
        return;
    }

    let err = syscall::map_block(sender, va, gpa, PERM_RW);
    if err == Error::Success {
        unsafe {
            let frame = &mut (&mut *POOL.0.get()).frames[f];
            frame.block_owner = sender as u8;
            frame.block_va = va;
            frame.lease_holder = sender as u8;
            frame.lease_va = va;
        }
        reply(sender, CMD_ALLOC, Error::Success, va, gpa);
    } else {
        reply(sender, CMD_ALLOC, err, 0, 0);
    }
}

fn handle_free(sender: usize, msg: &Message) {
    let gpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let active = refresh_active_frames();
    let Some(f) = frame_index(gpa).filter(|&i| i < active) else {
        klog("[service-mm] free invalid GPA ");
        klog_hex(gpa);
        klog("\n");
        reply(sender, CMD_FREE, Error::InvalidArg, 0, 0);
        return;
    };

    let (owner, va) = unsafe {
        let frame = &(&*POOL.0.get()).frames[f];
        (frame.block_owner, frame.block_va)
    };
    if owner == BLOCK_FREE {
        reply(sender, CMD_FREE, Error::InvalidArg, 0, 0);
        return;
    }
    let owner_pid = owner as usize;
    if sender != PM_PID && sender != owner_pid {
        reply(sender, CMD_FREE, Error::CapDenied, 0, 0);
        return;
    }
    let err = syscall::unmap_block(owner_pid, va);
    if err == Error::Success || err == Error::InvalidPid {
        unsafe {
            let frame = &mut (&mut *POOL.0.get()).frames[f];
            frame.block_owner = BLOCK_FREE;
            frame.block_va = 0;
            frame.lease_holder = 0;
            frame.lease_va = 0;
        }
        reply(sender, CMD_FREE, Error::Success, 0, 0);
    } else {
        reply(sender, CMD_FREE, err, 0, 0);
    }
}

/// ADR-T4：按请求服务优先级解析调用方持有的 2MiB 工作块租约：
/// - `service-net` 优先匹配网络数据面 `0x4060_0000`（保证 `curl -o` 同时持有 VFS 与 NET 双块时互不干扰）；
/// - `service-vfs` / `service-blk` / `service-assembler` / `service-store` 优先匹配 `WORK_VA` (`0x7000_0000`) 与 `SHELL_W_VA` (`0x4040_0000`)。
fn resolve_caller_lease(sender_service: usize, owner: usize, active: usize) -> Option<usize> {
    const SHELL_OR_APP_W_VA: usize = 0x4040_0000;
    const NET_TOOL_W_VA: usize = 0x4060_0000;
    const PM_TOOL_W_VA: usize = 0x5300_0000;
    let pref_vas = if sender_service == NET_PID {
        [NET_TOOL_W_VA, SHELL_OR_APP_W_VA, shared::app_fs::WORK_VA]
    } else if sender_service == PM_PID {
        [PM_TOOL_W_VA, SHELL_OR_APP_W_VA, shared::app_fs::WORK_VA]
    } else {
        [shared::app_fs::WORK_VA, SHELL_OR_APP_W_VA, NET_TOOL_W_VA]
    };
    let pool = unsafe { &*POOL.0.get() };
    for va in pref_vas {
        if let Some(f) = (0..active).find(|&f| {
            let fr = &pool.frames[f];
            fr.block_owner != BLOCK_FREE
                && ((fr.block_owner as usize == owner && fr.block_va == va)
                    || (fr.lease_holder as usize == owner && fr.lease_va == va))
        }) {
            return Some(frame_gpa(f));
        }
    }
    (0..active)
        .find(|&f| {
            let fr = &pool.frames[f];
            fr.block_owner != BLOCK_FREE
                && (fr.block_owner as usize == owner || fr.lease_holder as usize == owner)
        })
        .map(frame_gpa)
}

fn handle_lease_bind(sender: usize, msg: &Message) {
    if sender != PM_PID {
        reply(sender, CMD_LEASE_BIND, Error::CapDenied, 0, 0);
        return;
    }
    let tenant_pid = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap()) as usize;
    let gpa = u64::from_le_bytes(msg.payload[8..16].try_into().unwrap()) as usize;
    let tenant_va = u64::from_le_bytes(msg.payload[16..24].try_into().unwrap()) as usize;
    let active = refresh_active_frames();
    let valid_va = tenant_pid == 0
        || ((0x4000_0000..0x8000_0000).contains(&tenant_va) && tenant_va % MEGAPAGE == 0);
    if tenant_pid >= shared::MAX_PROCS || !valid_va {
        reply(sender, CMD_LEASE_BIND, Error::InvalidArg, 0, 0);
        return;
    }
    let Some(f) = frame_index(gpa).filter(|&i| i < active) else {
        reply(sender, CMD_LEASE_BIND, Error::InvalidArg, 0, 0);
        return;
    };
    unsafe {
        let fr = &mut (&mut *POOL.0.get()).frames[f];
        if fr.block_owner != PM_PID as u8 {
            reply(sender, CMD_LEASE_BIND, Error::InvalidArg, 0, 0);
            return;
        }
        fr.lease_holder = tenant_pid as u8;
        fr.lease_va = if tenant_pid == 0 { 0 } else { tenant_va };
    }
    reply(sender, CMD_LEASE_BIND, Error::Success, tenant_pid, gpa);
}

fn handle_map(sender: usize, msg: &Message) {
    if !matches!(sender, PM_PID | VFS_PID | ST_PID | BLK_PID | ASM_PID | NET_PID) {
        reply(sender, CMD_MAP, Error::CapDenied, 0, 0);
        return;
    }
    let gpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let va = u64::from_le_bytes(msg.payload[12..20].try_into().unwrap()) as usize;
    let perm = u64::from_le_bytes(msg.payload[20..28].try_into().unwrap()) as usize;
    let expected_owner = u32::from_le_bytes(msg.payload[28..32].try_into().unwrap());
    if (perm != PERM_R && perm != PERM_RW)
        || !(0x4000_0000..0x8000_0000).contains(&va)
        || va % MEGAPAGE != 0
    {
        reply(sender, CMD_MAP, Error::InvalidArg, 0, 0);
        return;
    }
    let active = refresh_active_frames();

    // Fail-closed：严禁缺失归属主体的裸 HPA 映射请求。
    if expected_owner == 0 {
        reply(sender, CMD_MAP, Error::CapDenied, 0, 0);
        return;
    }

    // 仅允许 `service-store` 在响应已于边缘验权的 `VFS_PID` / `ASM_PID` 内部转发时使用已验权代理哨兵。
    if expected_owner == MM_MAP_OWNER_VERIFIED_PROXY {
        if sender != ST_PID || gpa == 0 {
            reply(sender, CMD_MAP, Error::CapDenied, 0, 0);
            return;
        }
        let valid_block = frame_index(gpa).is_some_and(|f| {
            f < active && unsafe { (&*POOL.0.get()).frames[f].block_owner != BLOCK_FREE }
        });
        if !valid_block {
            reply(sender, CMD_MAP, Error::InvalidArg, 0, 0);
            return;
        }
        let err = syscall::map_block(sender, va, gpa, perm);
        let mapped = if err == Error::Success { gpa } else { 0 };
        reply(sender, CMD_MAP, err, 0, mapped);
        return;
    }

    let owner = expected_owner as usize;
    if owner >= shared::MAX_PROCS {
        reply(sender, CMD_MAP, Error::InvalidPid, 0, 0);
        return;
    }
    let (lerr, slot) = syscall::handle_mint(owner, shared::HANDLE_RIGHT_SEND);
    if lerr != Error::Success {
        reply(sender, CMD_MAP, lerr, 0, 0);
        return;
    }
    let _ = syscall::handle_drop(slot);

    let target_gpa = if gpa == 0 {
        let Some(found) = resolve_caller_lease(sender, owner, active) else {
            reply(sender, CMD_MAP, Error::NotFound, 0, 0);
            return;
        };
        found
    } else {
        let Some(f) = frame_index(gpa).filter(|&i| i < active) else {
            reply(sender, CMD_MAP, Error::InvalidArg, 0, 0);
            return;
        };
        let (b_owner, l_holder) = unsafe {
            let fr = &(&*POOL.0.get()).frames[f];
            (fr.block_owner, fr.lease_holder)
        };
        if b_owner == BLOCK_FREE {
            reply(sender, CMD_MAP, Error::InvalidArg, 0, 0);
            return;
        }
        if b_owner as usize != owner && l_holder as usize != owner {
            reply(sender, CMD_MAP, Error::CapDenied, 0, 0);
            return;
        }
        gpa
    };

    let err = syscall::map_block(sender, va, target_gpa, perm);
    let mapped = if err == Error::Success { target_gpa } else { 0 };
    reply(sender, CMD_MAP, err, 0, mapped);
}

fn handle_alloc_page(sender: usize, msg: &Message) {
    if sender != PM_PID {
        reply(sender, CMD_ALLOC_PAGE, Error::CapDenied, 0, 0);
        return;
    }
    let flags = msg.payload[1];
    let target_pid = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap()) as usize;
    let target_va = u64::from_le_bytes(msg.payload[8..16].try_into().unwrap()) as usize;
    let caller_va = u64::from_le_bytes(msg.payload[16..24].try_into().unwrap()) as usize;

    if target_pid == 0
        || target_pid >= shared::MAX_PROCS
        || (target_va != 0
            && (target_va % PAGE_SIZE != 0 || !(0x4000_0000..0x8000_0000).contains(&target_va)))
        || (caller_va != 0
            && (caller_va % PAGE_SIZE != 0 || !(0x4000_0000..0x8000_0000).contains(&caller_va)))
    {
        reply(sender, CMD_ALLOC_PAGE, Error::InvalidArg, 0, 0);
        return;
    }

    let active = refresh_active_frames();
    let use_reserved = unsafe {
        let pool = &*POOL.0.get();
        (flags & ALLOC_PAGE_CONSUME_COMMIT) != 0 && pool.committed_reserve[target_pid] > 0
    };
    let found = unsafe {
        let pool = &*POOL.0.get();
        if !use_reserved && pool.avail_commit_pages(active) < 1 {
            None
        } else {
            // 优先从已有活跃 4KiB 页的半满帧分配，凝聚碎片以保留完整 2MiB 帧池。
            let partial = (0..active).find_map(|f| {
                let fr = &pool.frames[f];
                if fr.block_owner == BLOCK_FREE
                    && fr.used_pages > 0
                    && (fr.used_pages as usize) < PAGES_PER_FRAME
                {
                    fr.pages
                        .iter()
                        .position(|&e| page_owner(e) == PAGE_FREE)
                        .map(|p| (f, p))
                } else {
                    None
                }
            });
            partial.or_else(|| {
                (0..active)
                    .find(|&f| {
                        pool.frames[f].block_owner == BLOCK_FREE && pool.frames[f].used_pages == 0
                    })
                    .map(|f| (f, 0))
            })
        }
    };

    let Some((f, p)) = found else {
        reply(sender, CMD_ALLOC_PAGE, Error::NoFreeSlot, 0, 0);
        return;
    };

    let page_gpa = frame_gpa(f) + p * PAGE_SIZE;
    let merr = syscall::map_page(MM_PID, MM_SCRATCH_PAGE_VA, page_gpa, PERM_RW);
    if merr != Error::Success {
        reply(sender, CMD_ALLOC_PAGE, merr, 0, 0);
        return;
    }
    unsafe { core::ptr::write_bytes(MM_SCRATCH_PAGE_VA as *mut u8, 0, PAGE_SIZE) };
    let _ = syscall::unmap_page(MM_PID, MM_SCRATCH_PAGE_VA);

    if caller_va != 0 {
        let cerr = syscall::map_page(sender, caller_va, page_gpa, PERM_RW);
        if cerr != Error::Success {
            reply(sender, CMD_ALLOC_PAGE, cerr, 0, 0);
            return;
        }
    }

    unsafe {
        let pool = &mut *POOL.0.get();
        let fr = &mut pool.frames[f];
        fr.pages[p] = pack_page(target_pid as u8, (target_va >> 12) as u32);
        fr.used_pages = fr.used_pages.saturating_add(1);
        if use_reserved {
            pool.committed_reserve[target_pid] =
                pool.committed_reserve[target_pid].saturating_sub(1);
        }
    }
    reply(sender, CMD_ALLOC_PAGE, Error::Success, target_va, page_gpa);
}

fn handle_free_page(sender: usize, msg: &Message) {
    let page_gpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    if page_gpa < POOL_BASE_GPA || page_gpa % PAGE_SIZE != 0 {
        reply(sender, CMD_FREE_PAGE, Error::InvalidArg, 0, 0);
        return;
    }
    let active = refresh_active_frames();
    let rel = page_gpa - POOL_BASE_GPA;
    let f = rel / MEGAPAGE;
    let p = (rel % MEGAPAGE) / PAGE_SIZE;
    if f >= active {
        reply(sender, CMD_FREE_PAGE, Error::InvalidArg, 0, 0);
        return;
    }

    unsafe {
        let fr = &mut (&mut *POOL.0.get()).frames[f];
        if fr.block_owner != BLOCK_FREE {
            reply(sender, CMD_FREE_PAGE, Error::InvalidArg, 0, 0);
            return;
        }
        let entry = fr.pages[p];
        let owner = page_owner(entry);
        if owner == PAGE_FREE || owner == PAGE_BOOT {
            reply(sender, CMD_FREE_PAGE, Error::InvalidArg, 0, 0);
            return;
        }
        if sender != PM_PID && sender != owner as usize {
            reply(sender, CMD_FREE_PAGE, Error::CapDenied, 0, 0);
            return;
        }
        let va = page_va(entry);
        if va != 0 {
            let _ = syscall::unmap_page(owner as usize, va);
        }
        fr.pages[p] = EMPTY_PAGE_ENTRY;
        fr.used_pages = fr.used_pages.saturating_sub(1);
    }
    reply(sender, CMD_FREE_PAGE, Error::Success, 0, 0);
}

fn handle_mm_shrink(sender: usize, msg: &Message) {
    if sender != PM_PID {
        reply(sender, CMD_MM_SHRINK, Error::CapDenied, 0, 0);
        return;
    }
    let units = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap()) as usize;
    let active = refresh_active_frames();
    if units == 0 || active < BASE_FRAMES + units {
        reply(sender, CMD_MM_SHRINK, Error::InvalidArg, active, 0);
        return;
    }
    let new_active = active - units;
    let can_shrink = unsafe {
        let pool = &*POOL.0.get();
        let tail_free = (new_active..active)
            .all(|f| pool.frames[f].block_owner == BLOCK_FREE && pool.frames[f].used_pages == 0);
        tail_free && pool.committed_pages(active) <= pool.capacity_pages(new_active)
    };
    if !can_shrink {
        reply(sender, CMD_MM_SHRINK, Error::NoSpace, active, 0);
        return;
    }
    unsafe { (&mut *POOL.0.get()).active_frames = new_active };
    reply(sender, CMD_MM_SHRINK, Error::Success, new_active, 0);
}

fn handle_mm_commit(sender: usize, msg: &Message) {
    let op = msg.payload[1];
    let raw_pid = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap()) as usize;
    let target_pid = if raw_pid == 0 { sender } else { raw_pid };
    let pages = u32::from_le_bytes(msg.payload[8..12].try_into().unwrap()) as usize;
    if target_pid == 0 || target_pid >= shared::MAX_PROCS {
        reply(sender, CMD_MM_COMMIT, Error::InvalidPid, 0, 0);
        return;
    }
    let active = refresh_active_frames();
    unsafe {
        let pool = &mut *POOL.0.get();
        let cur = pool.committed_reserve[target_pid] as usize;
        let err = match op {
            COMMIT_OP_QUERY if pages == 0 => Error::Success,
            COMMIT_OP_SET => {
                if sender != PM_PID {
                    Error::CapDenied
                } else if pages > MAX_PROC_COMMIT_PAGES {
                    Error::InvalidArg
                } else if pages > cur && (pages - cur) > pool.avail_commit_pages(active) {
                    Error::NoSpace
                } else {
                    pool.committed_reserve[target_pid] = pages as u16;
                    Error::Success
                }
            }
            COMMIT_OP_ADD => {
                if sender != PM_PID && sender != target_pid {
                    Error::CapDenied
                } else {
                    match cur.checked_add(pages) {
                        Some(next) if next <= MAX_PROC_COMMIT_PAGES => {
                            if pages > pool.avail_commit_pages(active) {
                                Error::NoSpace
                            } else {
                                pool.committed_reserve[target_pid] = next as u16;
                                Error::Success
                            }
                        }
                        _ => {
                            if pages > pool.avail_commit_pages(active) {
                                Error::NoSpace
                            } else {
                                Error::InvalidArg
                            }
                        }
                    }
                }
            }
            COMMIT_OP_SUB => {
                if sender != PM_PID && sender != target_pid {
                    Error::CapDenied
                } else if pages > cur {
                    Error::InvalidArg
                } else {
                    pool.committed_reserve[target_pid] = (cur - pages) as u16;
                    Error::Success
                }
            }
            _ => Error::InvalidArg,
        };
        let proc_res = pool.committed_reserve[target_pid] as usize;
        let committed = pool.committed_pages(active);
        let capacity = pool.capacity_pages(active);
        let packed = (committed & 0xFFFF_FFFF) | ((capacity & 0xFFFF_FFFF) << 32);
        reply(sender, CMD_MM_COMMIT, err, proc_res, packed);
    }
}

fn handle_mm_stats(sender: usize) {
    let active = refresh_active_frames();
    let (free_blocks, used_pages) = unsafe {
        let pool = &*POOL.0.get();
        let free_blocks = (1..active)
            .filter(|&f| pool.frames[f].block_owner == BLOCK_FREE && pool.frames[f].used_pages == 0)
            .count();
        let used_pages: usize = (0..active).map(|f| pool.frames[f].used_pages as usize).sum();
        (free_blocks, used_pages)
    };
    reply(sender, CMD_MM_STATS, Error::Success, free_blocks, used_pages);
}

fn handle_mem_info(sender: usize) {
    let active = refresh_active_frames();
    let info = unsafe {
        let pool = &*POOL.0.get();
        let mut block_used = 0u32;
        let mut page_frames = 0usize;
        let mut page_used = 0u32;
        for f in 0..active {
            let fr = &pool.frames[f];
            if fr.block_owner != BLOCK_FREE {
                block_used += 1;
            } else if fr.used_pages > 0 {
                page_frames += 1;
                page_used += fr.used_pages as u32;
            }
        }
        let block_total = active.saturating_sub(page_frames) as u32;
        let reserved_pages = pool.reserved_pages().min(u16::MAX as usize) as u16;
        let committed_pages = pool.committed_pages(active).min(u16::MAX as usize) as u16;
        let capacity_pages = pool.capacity_pages(active).min(u16::MAX as usize) as u16;
        MemInfo {
            block_total,
            block_used,
            page_total: (page_frames * PAGES_PER_FRAME) as u32,
            page_used,
            block_bytes_kib: (MEGAPAGE / 1024) as u32,
            page_bytes_kib: (PAGE_SIZE / 1024) as u32,
            reserved_pages,
            committed_pages,
            capacity_pages,
        }
    };
    let rep = unsafe { &mut *REPLY.0.get() };
    *rep = Message::new();
    encode_mem_info_reply(&mut rep.payload, Error::Success, Some(&info));
    let _ = syscall::ipc_send(sender, rep);
}

fn handle_reclaim(sender: usize, msg: &Message) {
    if sender != PM_PID {
        reply(sender, CMD_RECLAIM, Error::CapDenied, 0, 0);
        return;
    }
    let pid = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    if pid == 0 || pid >= shared::MAX_PROCS {
        reply(sender, CMD_RECLAIM, Error::Success, 0, 0);
        return;
    }
    let target = pid as u8;
    let active = refresh_active_frames();
    let mut freed_blocks = 0usize;
    let mut freed_pages = 0usize;

    unsafe {
        let pool = &mut *POOL.0.get();
        pool.committed_reserve[pid] = 0;
        for f in 0..active {
            let fr = &mut pool.frames[f];
            if fr.block_owner == target {
                let err = syscall::unmap_block(pid, fr.block_va);
                if err == Error::Success || err == Error::InvalidPid {
                    fr.block_owner = BLOCK_FREE;
                    fr.block_va = 0;
                    fr.lease_holder = 0;
                    fr.lease_va = 0;
                    freed_blocks += 1;
                }
            } else {
                if fr.lease_holder == target {
                    fr.lease_holder = 0;
                    fr.lease_va = 0;
                }
                if fr.used_pages > 0 {
                    for p in 0..PAGES_PER_FRAME {
                        let entry = fr.pages[p];
                        if page_owner(entry) == target {
                            let va = page_va(entry);
                            if va != 0 {
                                let _ = syscall::unmap_page(pid, va);
                            }
                            fr.pages[p] = EMPTY_PAGE_ENTRY;
                            fr.used_pages = fr.used_pages.saturating_sub(1);
                            freed_pages += 1;
                        }
                    }
                }
            }
        }
    }
    reply(sender, CMD_RECLAIM, Error::Success, freed_blocks, freed_pages);
}

fn reply(sender: usize, cmd: u8, err: Error, val0: usize, val1: usize) {
    let rep = unsafe { &mut *REPLY.0.get() };
    *rep = Message::new();
    rep.payload[0] = cmd;
    rep.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    rep.payload[8..16].copy_from_slice(&(val0 as u64).to_le_bytes());
    rep.payload[16..24].copy_from_slice(&(val1 as u64).to_le_bytes());
    let _ = syscall::ipc_send(sender, rep);
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[service-mm] PANIC: ");
    if let Some(loc) = info.location() {
        putstr(loc.file());
        putstr(":");
        putdec(loc.line() as usize);
    }
    putstr("\n");
    loop {}
}
