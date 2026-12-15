//! `service-mm` —— 统一 4 KiB 页帧、分级可丢弃缓存（E2）与 2 MiB 连续块分配服务（4 KiB W^X PIE，固定根服务 PID 2）。
//!
//! 职责（机制在微内核、分配与驱逐策略在用户态服务）：
//! - 统一管理 Workspace 内 `0x8520_0000..0x8900_0000` 物理窗口（最多 31 × 2 MiB 帧 = 15,872 × 4 KiB 页）；
//! - 启动时从 `BOOT_BUNDLE_GPA` (`0x8520_1000`) 读取 `total_boot_pages`，将帧 0 内 `idle`/`service-pm`/`service-mm`
//!   引导页标记为 `PAGE_BOOT` 永久钉住，其余页按需作为 4 KiB 页池分配；
//! - Phase 3 `E2` 分级可丢弃内存管理：物理页严格划分为 Pinned（计入 `ADR-T7` 承诺账本）与 Discardable（只读干净缓存页，
//!   零承诺占用），在 `CMD_ALLOC_PAGE`、`CMD_ALLOC`（2 MiB 整帧凝聚）与 `CMD_MM_SHRINK`（`ws shrink`）压力下自动无损驱逐；
//! - `CMD_RECLAIM`：进程退出或受监督服务崩溃重启时按 owner 批量解映射并回收名下全部 2 MiB 块、Pinned 页与 Discardable 缓存槽。

#![no_std]
#![no_main]

use core::cell::UnsafeCell;
use core::panic::PanicInfo;

use shared::boot_bundle::{BootBundleHeader, BOOT_BUNDLE_GPA, BOOT_BUNDLE_MAGIC};
use shared::{Error, Message, PAGE_PERM_R};
use sos_services::blk_protocol::BLK_PID;
use sos_services::console::{klog, klog_dec, klog_hex, putdec, putstr};
use sos_services::mm_protocol::{
    encode_mem_info_reply, encode_tier_stats_reply, ALLOC_PAGE_CONSUME_COMMIT, BLOCK_VA,
    CACHE_DROP_ALL, CACHE_DROP_SELF, CACHE_OP_DROP, CACHE_OP_GET, CACHE_OP_PUT, CACHE_OP_STATS,
    CMD_ALLOC, CMD_ALLOC_PAGE, CMD_FREE, CMD_FREE_PAGE, CMD_LEASE_BIND, CMD_MAP, CMD_MEM_INFO,
    CMD_MM_CACHE, CMD_MM_COMMIT, CMD_MM_SHRINK, CMD_MM_STATS, CMD_RECLAIM, CMD_SHUTDOWN,
    CMD_THREAD_STACK, COMMIT_OP_ADD, COMMIT_OP_QUERY, COMMIT_OP_SET, COMMIT_OP_SUB,
    MAX_PROC_COMMIT_PAGES, MM_MAP_OWNER_VERIFIED_PROXY, PAGE_SIZE, PERM_R, PERM_RW,
    THREAD_STACK_OP_ALLOC, THREAD_STACK_OP_FREE,
};
use sos_services::mm_tier::{
    frame_gpa, frame_index, is_page_discardable, page_owner, pinned_page_va, TieredFramePool,
    BLOCK_FREE, EMPTY_PAGE_ENTRY, MAX_FRAMES, MEGAPAGE, PAGES_PER_FRAME, PAGE_BOOT, PAGE_FREE,
    POOL_BASE_GPA,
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

/// MM 内部清零 2 MiB 大页、4 KiB 单页以及拷贝客户端 DMA 块缓存页的专用瞬时映射窗口（互不重叠）。
const MM_CLEAR_BLOCK_VA: usize = 0x6000_0000;
const MM_SCRATCH_PAGE_VA: usize = 0x6200_0000;
const MM_CLIENT_BLOCK_VA: usize = 0x6400_0000;

struct PoolCell(UnsafeCell<TieredFramePool>);
unsafe impl Sync for PoolCell {}
static POOL: PoolCell = PoolCell(UnsafeCell::new(TieredFramePool::new()));

struct PageBufCell(UnsafeCell<[u8; PAGE_SIZE]>);
unsafe impl Sync for PageBufCell {}
static CACHE_IO_BUF: PageBufCell = PageBufCell(UnsafeCell::new([0u8; PAGE_SIZE]));

struct MsgCell(UnsafeCell<Message>);
unsafe impl Sync for MsgCell {}
static RECV: MsgCell = MsgCell(UnsafeCell::new(Message::new()));
static REPLY: MsgCell = MsgCell(UnsafeCell::new(Message::new()));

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
        (&mut *POOL.0.get()).init_boot_pages(total_boot_pages);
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
    klog("[service-mm] ready (tiered 4KiB/2MiB pool, ");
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
        CMD_MM_CACHE => handle_mm_cache(sender, msg),
        CMD_THREAD_STACK => handle_thread_stack(sender, msg),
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
    let idx = unsafe { (&mut *POOL.0.get()).plan_alloc_2m_frame(active) };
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

/// ADR-T4：按请求服务优先级解析调用方持有的 2MiB 工作块租约。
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

fn verify_owned_block(owner: usize, raw_gpa: usize, active: usize) -> Result<usize, Error> {
    if raw_gpa == 0 {
        resolve_caller_lease(MM_PID, owner, active).ok_or(Error::NotFound)
    } else {
        let f = frame_index(raw_gpa)
            .filter(|&i| i < active)
            .ok_or(Error::InvalidArg)?;
        let (b_owner, l_holder) = unsafe {
            let fr = &(&*POOL.0.get()).frames[f];
            (fr.block_owner, fr.lease_holder)
        };
        if b_owner == BLOCK_FREE {
            return Err(Error::InvalidArg);
        }
        if b_owner as usize != owner && l_holder as usize != owner {
            return Err(Error::CapDenied);
        }
        Ok(raw_gpa)
    }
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

    if expected_owner == 0 {
        reply(sender, CMD_MAP, Error::CapDenied, 0, 0);
        return;
    }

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
        match verify_owned_block(owner, gpa, active) {
            Ok(valid) => valid,
            Err(err) => {
                reply(sender, CMD_MAP, err, 0, 0);
                return;
            }
        }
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
    let consume_commit = (flags & ALLOC_PAGE_CONSUME_COMMIT) != 0;
    if consume_commit
        && (shared::THREAD_STACK_ARENA_BASE_VA..shared::THREAD_STACK_ARENA_END_VA)
            .contains(&target_va)
        && !unsafe { (&*POOL.0.get()).valid_child_stack_fault_va(target_pid, target_va) }
    {
        reply(sender, CMD_ALLOC_PAGE, Error::InvalidArg, 0, 0);
        return;
    }
    let found = unsafe {
        (&mut *POOL.0.get()).plan_alloc_pinned_page(active, target_pid, consume_commit)
    };
    let Some((f, p, use_reserved)) = found else {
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
        (&mut *POOL.0.get()).commit_pinned_page(f, p, target_pid, target_va, use_reserved);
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
        if is_page_discardable(entry) {
            reply(sender, CMD_FREE_PAGE, Error::InvalidArg, 0, 0);
            return;
        }
        let owner = page_owner(entry);
        if owner == PAGE_FREE || owner == PAGE_BOOT {
            reply(sender, CMD_FREE_PAGE, Error::InvalidArg, 0, 0);
            return;
        }
        if sender != PM_PID && sender != owner as usize {
            reply(sender, CMD_FREE_PAGE, Error::CapDenied, 0, 0);
            return;
        }
        let va = pinned_page_va(entry);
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
    match unsafe { (&mut *POOL.0.get()).try_shrink(active, units) } {
        Ok(new_active) => reply(sender, CMD_MM_SHRINK, Error::Success, new_active, 0),
        Err(err) => reply(sender, CMD_MM_SHRINK, err, active, 0),
    }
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
    let (free_blocks, used_pages) = unsafe { (&*POOL.0.get()).snapshot_mm_stats(active) };
    reply(sender, CMD_MM_STATS, Error::Success, free_blocks, used_pages);
}

fn handle_mem_info(sender: usize) {
    let active = refresh_active_frames();
    let info = unsafe { (&*POOL.0.get()).snapshot_mem_info(active) };
    let rep = unsafe { &mut *REPLY.0.get() };
    *rep = Message::new();
    encode_mem_info_reply(&mut rep.payload, Error::Success, Some(&info));
    let _ = syscall::ipc_send(sender, rep);
}

fn handle_mm_cache(sender: usize, msg: &Message) {
    let op = msg.payload[1];
    let active = refresh_active_frames();
    match op {
        CACHE_OP_STATS => {
            let stats = unsafe { (&*POOL.0.get()).snapshot_tier_stats(active) };
            let rep = unsafe { &mut *REPLY.0.get() };
            *rep = Message::new();
            encode_tier_stats_reply(&mut rep.payload, Error::Success, Some(&stats));
            let _ = syscall::ipc_send(sender, rep);
        }
        CACHE_OP_PUT => {
            if !matches!(sender, PM_PID | VFS_PID | ST_PID | ASM_PID) {
                reply(sender, CMD_MM_CACHE, Error::CapDenied, 0, 0);
                return;
            }
            let data_len = u16::from_le_bytes([msg.payload[2], msg.payload[3]]) as usize;
            let io_off = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap()) as usize;
            let raw_gpa = u64::from_le_bytes(msg.payload[8..16].try_into().unwrap()) as usize;
            let key_lo = u64::from_le_bytes(msg.payload[16..24].try_into().unwrap());
            let key_hi = u64::from_le_bytes(msg.payload[24..32].try_into().unwrap());
            if !(1..=PAGE_SIZE).contains(&data_len)
                || io_off
                    .checked_add(data_len)
                    .is_none_or(|end| end > MEGAPAGE)
            {
                reply(sender, CMD_MM_CACHE, Error::InvalidArg, 0, 0);
                return;
            }
            let block_gpa = match verify_owned_block(sender, raw_gpa, active) {
                Ok(gpa) => gpa,
                Err(err) => {
                    reply(sender, CMD_MM_CACHE, err, 0, 0);
                    return;
                }
            };
            let merr = syscall::map_block(MM_PID, MM_CLIENT_BLOCK_VA, block_gpa, PERM_R);
            if merr != Error::Success {
                reply(sender, CMD_MM_CACHE, merr, 0, 0);
                return;
            }
            let buf = unsafe { &mut *CACHE_IO_BUF.0.get() };
            unsafe {
                core::ptr::copy_nonoverlapping(
                    (MM_CLIENT_BLOCK_VA + io_off) as *const u8,
                    buf.as_mut_ptr(),
                    data_len,
                );
            }
            if data_len < PAGE_SIZE {
                buf[data_len..].fill(0);
            }
            let _ = syscall::unmap_block(MM_PID, MM_CLIENT_BLOCK_VA);

            let Some((slot_idx, f, p)) = (unsafe {
                (&mut *POOL.0.get()).put_discardable_slot(
                    active,
                    sender as u8,
                    key_lo,
                    key_hi,
                    data_len as u16,
                )
            }) else {
                reply(sender, CMD_MM_CACHE, Error::NoFreeSlot, 0, 0);
                return;
            };

            let page_gpa = frame_gpa(f) + p * PAGE_SIZE;
            let perr = syscall::map_page(MM_PID, MM_SCRATCH_PAGE_VA, page_gpa, PERM_RW);
            if perr != Error::Success {
                reply(sender, CMD_MM_CACHE, perr, 0, 0);
                return;
            }
            unsafe {
                core::ptr::copy_nonoverlapping(
                    buf.as_ptr(),
                    MM_SCRATCH_PAGE_VA as *mut u8,
                    PAGE_SIZE,
                );
            }
            let _ = syscall::unmap_page(MM_PID, MM_SCRATCH_PAGE_VA);
            reply(sender, CMD_MM_CACHE, Error::Success, slot_idx, page_gpa);
        }
        CACHE_OP_GET => {
            if !matches!(sender, PM_PID | VFS_PID | ST_PID | ASM_PID) {
                reply(sender, CMD_MM_CACHE, Error::CapDenied, 0, 0);
                return;
            }
            let max_len = u16::from_le_bytes([msg.payload[2], msg.payload[3]]) as usize;
            let io_off = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap()) as usize;
            let raw_gpa = u64::from_le_bytes(msg.payload[8..16].try_into().unwrap()) as usize;
            let key_lo = u64::from_le_bytes(msg.payload[16..24].try_into().unwrap());
            let key_hi = u64::from_le_bytes(msg.payload[24..32].try_into().unwrap());
            if !(1..=PAGE_SIZE).contains(&max_len)
                || io_off
                    .checked_add(max_len)
                    .is_none_or(|end| end > MEGAPAGE)
            {
                reply(sender, CMD_MM_CACHE, Error::InvalidArg, 0, 0);
                return;
            }
            let block_gpa = match verify_owned_block(sender, raw_gpa, active) {
                Ok(gpa) => gpa,
                Err(err) => {
                    reply(sender, CMD_MM_CACHE, err, 0, 0);
                    return;
                }
            };
            let hit = unsafe {
                (&mut *POOL.0.get()).lookup_discardable_slot(active, sender as u8, key_lo, key_hi)
            };
            let Some((f, p, data_len_u16)) = hit else {
                reply(sender, CMD_MM_CACHE, Error::NotFound, 0, 0);
                return;
            };
            let data_len = data_len_u16 as usize;
            if data_len > max_len {
                reply(sender, CMD_MM_CACHE, Error::NoSpace, data_len, 0);
                return;
            }
            let page_gpa = frame_gpa(f) + p * PAGE_SIZE;
            let perr = syscall::map_page(MM_PID, MM_SCRATCH_PAGE_VA, page_gpa, PERM_R);
            if perr != Error::Success {
                reply(sender, CMD_MM_CACHE, perr, 0, 0);
                return;
            }
            let merr = syscall::map_block(MM_PID, MM_CLIENT_BLOCK_VA, block_gpa, PERM_RW);
            if merr != Error::Success {
                let _ = syscall::unmap_page(MM_PID, MM_SCRATCH_PAGE_VA);
                reply(sender, CMD_MM_CACHE, merr, 0, 0);
                return;
            }
            unsafe {
                core::ptr::copy_nonoverlapping(
                    MM_SCRATCH_PAGE_VA as *const u8,
                    (MM_CLIENT_BLOCK_VA + io_off) as *mut u8,
                    data_len,
                );
            }
            let _ = syscall::unmap_block(MM_PID, MM_CLIENT_BLOCK_VA);
            let _ = syscall::unmap_page(MM_PID, MM_SCRATCH_PAGE_VA);
            reply(sender, CMD_MM_CACHE, Error::Success, data_len, page_gpa);
        }
        CACHE_OP_DROP => {
            let mode = msg.payload[2];
            match mode {
                CACHE_DROP_SELF => {
                    if !matches!(sender, PM_PID | VFS_PID | ST_PID | ASM_PID) {
                        reply(sender, CMD_MM_CACHE, Error::CapDenied, 0, 0);
                        return;
                    }
                    let dropped =
                        unsafe { (&mut *POOL.0.get()).drop_owner_discardable(sender as u8) };
                    reply(sender, CMD_MM_CACHE, Error::Success, dropped, 0);
                }
                CACHE_DROP_ALL => {
                    if sender != PM_PID {
                        reply(sender, CMD_MM_CACHE, Error::CapDenied, 0, 0);
                        return;
                    }
                    let dropped = unsafe { (&mut *POOL.0.get()).drop_all_discardable() };
                    reply(sender, CMD_MM_CACHE, Error::Success, dropped, 0);
                }
                _ => reply(sender, CMD_MM_CACHE, Error::InvalidArg, 0, 0),
            }
        }
        _ => reply(sender, CMD_MM_CACHE, Error::InvalidArg, 0, 0),
    }
}

fn handle_thread_stack(sender: usize, msg: &Message) {
    let op = msg.payload[1];
    let active = refresh_active_frames();
    match op {
        THREAD_STACK_OP_ALLOC => {
            let req_slot = msg.payload[2];
            let slot = match unsafe {
                (&*POOL.0.get()).can_alloc_thread_stack(active, sender, req_slot)
            } {
                Ok(s) => s,
                Err(err) => {
                    reply(sender, CMD_THREAD_STACK, err, 0, 0);
                    return;
                }
            };
            let stack_top = shared::thread_stack_top_va(slot);
            let vas = [stack_top - 2 * PAGE_SIZE, stack_top - PAGE_SIZE];
            let mut allocated: [(usize, usize, usize); 2] = [(0, 0, 0); 2];
            let mut ok_count = 0usize;
            for (idx, &va) in vas.iter().enumerate() {
                let found =
                    unsafe { (&mut *POOL.0.get()).plan_alloc_pinned_page(active, sender, false) };
                let Some((f, p, _)) = found else {
                    break;
                };
                let page_gpa = frame_gpa(f) + p * PAGE_SIZE;
                if syscall::map_page(MM_PID, MM_SCRATCH_PAGE_VA, page_gpa, PERM_RW)
                    != Error::Success
                {
                    break;
                }
                unsafe { core::ptr::write_bytes(MM_SCRATCH_PAGE_VA as *mut u8, 0, PAGE_SIZE) };
                let _ = syscall::unmap_page(MM_PID, MM_SCRATCH_PAGE_VA);
                if syscall::map_page(sender, va, page_gpa, PERM_RW) != Error::Success {
                    break;
                }
                unsafe {
                    (&mut *POOL.0.get()).commit_pinned_page(f, p, sender, va, false);
                }
                allocated[idx] = (f, p, va);
                ok_count += 1;
            }
            if ok_count < 2 {
                unsafe {
                    let pool = &mut *POOL.0.get();
                    for &(f, p, va) in &allocated[..ok_count] {
                        let _ = syscall::unmap_page(sender, va);
                        pool.frames[f].pages[p] = EMPTY_PAGE_ENTRY;
                        pool.frames[f].used_pages = pool.frames[f].used_pages.saturating_sub(1);
                    }
                }
                reply(sender, CMD_THREAD_STACK, Error::NoFreeSlot, 0, 0);
                return;
            }
            let _ = syscall::unmap_page(sender, shared::thread_stack_guard_va(slot));
            unsafe {
                let pool = &mut *POOL.0.get();
                pool.committed_reserve[sender] = pool.committed_reserve[sender]
                    .saturating_add(shared::THREAD_STACK_RESERVE_PAGES as u16);
                pool.thread_stack_mask[sender] |= 1u16 << slot;
            }
            reply(sender, CMD_THREAD_STACK, Error::Success, slot, stack_top);
        }
        THREAD_STACK_OP_FREE => {
            let slot = msg.payload[2] as usize;
            let raw_pid = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap()) as usize;
            let owner = if raw_pid == 0 { sender } else { raw_pid };
            if sender != owner && sender != PM_PID {
                reply(sender, CMD_THREAD_STACK, Error::CapDenied, 0, 0);
                return;
            }
            if owner == 0
                || owner >= shared::MAX_PROCS
                || slot >= shared::MAX_CHILD_THREAD_SLOTS
            {
                reply(sender, CMD_THREAD_STACK, Error::InvalidArg, 0, 0);
                return;
            }
            let min_va = shared::thread_stack_elastic_min_va(slot);
            let max_va = shared::thread_stack_top_va(slot);
            let mut freed_pages = 0usize;
            unsafe {
                let pool = &mut *POOL.0.get();
                if (pool.thread_stack_mask[owner] & (1u16 << slot)) == 0 {
                    reply(sender, CMD_THREAD_STACK, Error::NotFound, 0, 0);
                    return;
                }
                let target = owner as u8;
                for f in 0..active {
                    let fr = &mut pool.frames[f];
                    if fr.block_owner != BLOCK_FREE || fr.pinned_pages() == 0 {
                        continue;
                    }
                    for p in 0..PAGES_PER_FRAME {
                        let entry = fr.pages[p];
                        if !is_page_discardable(entry) && page_owner(entry) == target {
                            let va = pinned_page_va(entry);
                            if (min_va..max_va).contains(&va) {
                                let _ = syscall::unmap_page(owner, va);
                                fr.pages[p] = EMPTY_PAGE_ENTRY;
                                fr.used_pages = fr.used_pages.saturating_sub(1);
                                freed_pages += 1;
                            }
                        }
                    }
                }
                let unmaterialized = shared::THREAD_STACK_TOTAL_PAGES.saturating_sub(freed_pages);
                pool.committed_reserve[owner] =
                    pool.committed_reserve[owner].saturating_sub(unmaterialized as u16);
                pool.thread_stack_mask[owner] &= !(1u16 << slot);
            }
            reply(sender, CMD_THREAD_STACK, Error::Success, freed_pages, 0);
        }
        _ => reply(sender, CMD_THREAD_STACK, Error::InvalidArg, 0, 0),
    }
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
        pool.thread_stack_mask[pid] = 0;
        let _ = pool.drop_owner_discardable(target);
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
                if fr.pinned_pages() > 0 {
                    for p in 0..PAGES_PER_FRAME {
                        let entry = fr.pages[p];
                        if !is_page_discardable(entry) && page_owner(entry) == target {
                            let va = pinned_page_va(entry);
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
