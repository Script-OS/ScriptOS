//! `service-mm` —— 用户态物理区块与 4KiB 细粒度页分配服务（固定 PID 2）。
//!
//! 职责（机制在微内核、分配策略在用户态服务）：
//! - 管理 Workspace 内连续 9 × 2MiB 区块池（`0x85E0_0000..0x8700_0000`）；
//! - 按需将空闲 2MiB 块切分为 512 × 4KiB 细粒度页 Slab（清零初始化，全空时自动归还 2MiB 块池）；
//! - `CMD_ALLOC` / `CMD_FREE` / `CMD_MAP`：2MiB 数据面区块分配、释放与零拷贝共享映射；
//! - `CMD_ALLOC_PAGE` / `CMD_FREE_PAGE` / `CMD_MM_STATS`：4KiB 页分配（支持 W^X 装载瞬时映射）、释放与水位统计；
//! - `CMD_RECLAIM`：进程退出/崩溃时按 owner 批量解除映射并回收名下 2MiB 区块与 4KiB 页；
//! - `CMD_SHUTDOWN`：关机级联时通过 PM 退出协议有序退出。

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::cell::UnsafeCell;
use core::panic::PanicInfo;

global_asm!(include_str!("../../entry.S"));

use shared::{Error, Message};
use sos_services::blk_protocol::BLK_PID;
use sos_services::console::{klog, klog_dec, klog_hex, putdec, putstr};
use sos_services::mm_protocol::{
    encode_mem_info_reply, MemInfo, BLOCK_VA, CMD_ALLOC, CMD_ALLOC_PAGE, CMD_FREE, CMD_FREE_PAGE,
    CMD_MAP, CMD_MEM_INFO, CMD_MM_STATS, CMD_RECLAIM, CMD_SHUTDOWN, PAGE_SIZE, PERM_RW, POOL_SIZE,
};
use sos_services::pm_protocol::{MM_PID, PM_PID};
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::store_protocol::{ASM_PID, ST_PID};
use sos_services::syscall;
use sos_services::vfs_protocol::{SCRATCH_VA, VFS_PID};

/// 连续 9 × 2MiB 区块池（`0x85E0_0000..0x8700_0000`，共 18 MiB）。
const BLOCK_POOL: [usize; POOL_SIZE] = [
    0x85E0_0000,
    0x8600_0000,
    0x8620_0000,
    0x8640_0000,
    0x8660_0000,
    0x8680_0000,
    0x86A0_0000,
    0x86C0_0000,
    0x86E0_0000,
];

const MEGAPAGE: usize = 0x20_0000;
const PAGES_PER_SLAB: usize = MEGAPAGE / PAGE_SIZE; // 512
const MAX_SLABS: usize = 2;
const SLAB_OWNER: usize = usize::MAX - 1;
const PAGE_FREE: u16 = u16::MAX;
const MM_SLAB_VAS: [usize; MAX_SLABS] = [0x6000_0000, 0x6020_0000];
const MM_CLEAR_VA: usize = 0x6040_0000;

#[derive(Clone, Copy)]
struct PageSlot {
    owner: u16,
    va_pfn: u32,
}

impl PageSlot {
    const EMPTY: Self = Self {
        owner: PAGE_FREE,
        va_pfn: 0,
    };
}

#[derive(Clone, Copy)]
struct PageSlab {
    active: bool,
    block_idx: usize,
    used: usize,
    pages: [PageSlot; PAGES_PER_SLAB],
}

impl PageSlab {
    const EMPTY: Self = Self {
        active: false,
        block_idx: 0,
        used: 0,
        pages: [PageSlot::EMPTY; PAGES_PER_SLAB],
    };
}

struct Blocks(UnsafeCell<[bool; POOL_SIZE]>);
unsafe impl Sync for Blocks {}
static BLOCKS: Blocks = Blocks(UnsafeCell::new([false; POOL_SIZE]));

struct Owners(UnsafeCell<[usize; POOL_SIZE]>);
unsafe impl Sync for Owners {}
static OWNERS: Owners = Owners(UnsafeCell::new([usize::MAX; POOL_SIZE]));

struct BlockVas(UnsafeCell<[usize; POOL_SIZE]>);
unsafe impl Sync for BlockVas {}
static BLOCK_VAS: BlockVas = BlockVas(UnsafeCell::new([0; POOL_SIZE]));

struct Slabs(UnsafeCell<[PageSlab; MAX_SLABS]>);
unsafe impl Sync for Slabs {}
static SLABS: Slabs = Slabs(UnsafeCell::new([PageSlab::EMPTY; MAX_SLABS]));

struct RecvBuf(UnsafeCell<Message>);
unsafe impl Sync for RecvBuf {}
static RECV: RecvBuf = RecvBuf(UnsafeCell::new(Message::new()));

struct ReplyBuf(UnsafeCell<Message>);
unsafe impl Sync for ReplyBuf {}
static REPLY: ReplyBuf = ReplyBuf(UnsafeCell::new(Message::new()));

#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    sos_services::schema::publish_schema(
        sos_services::reg_protocol::NAME_MM,
        MM_PID,
        sos_services::schema::MM_OPS,
    );
    klog("[service-mm] ready (9 x 2MiB pool)\n");
    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        let err = syscall::ipc_recv(msg);
        if err != Error::Success {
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

fn handle_alloc(sender: usize, msg: &Message) {
    let va_raw = u64::from_le_bytes(msg.payload[8..16].try_into().unwrap()) as usize;
    let va = if (0x4000_0000..0x8000_0000).contains(&va_raw) && va_raw % MEGAPAGE == 0 {
        va_raw
    } else {
        BLOCK_VA
    };
    if va == shared::app_fs::WORK_VA {
        if let Some(hpa) = app_work_block(sender) {
            reply(sender, CMD_ALLOC, Error::Success, va, hpa);
            return;
        }
    }
    let idx = {
        let blocks = unsafe { &*BLOCKS.0.get() };
        match blocks.iter().position(|used| !used) {
            Some(i) => i,
            None => {
                klog("[service-mm] alloc denied: all 9 blocks in use\n");
                reply(sender, CMD_ALLOC, Error::NoFreeSlot, 0, 0);
                return;
            }
        }
    };
    let hpa = BLOCK_POOL[idx];
    let err = syscall::map_block(MM_PID, MM_CLEAR_VA, hpa, PERM_RW);
    if err != Error::Success {
        reply(sender, CMD_ALLOC, err, 0, 0);
        return;
    }
    // 先在 MM 自己的临时窗口清零，再把可运行的申请方映射到该块。
    unsafe { core::ptr::write_bytes(MM_CLEAR_VA as *mut u8, 0, MEGAPAGE) };
    let err = syscall::unmap_block(MM_PID, MM_CLEAR_VA);
    if err != Error::Success {
        reply(sender, CMD_ALLOC, err, 0, 0);
        return;
    }
    let err = syscall::map_block(sender, va, hpa, PERM_RW);
    if err == Error::Success {
        unsafe {
            (&mut *BLOCKS.0.get())[idx] = true;
            (&mut *OWNERS.0.get())[idx] = sender;
            (&mut *BLOCK_VAS.0.get())[idx] = va;
        }
        reply(sender, CMD_ALLOC, err, va, hpa);
    } else {
        reply(sender, CMD_ALLOC, err, 0, 0);
    }
}

fn handle_free(sender: usize, msg: &Message) {
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let Some(i) = BLOCK_POOL.iter().position(|b| *b == hpa) else {
        klog("[service-mm] free invalid GPA ");
        klog_hex(hpa);
        klog("\n");
        reply(sender, CMD_FREE, Error::InvalidArg, 0, 0);
        return;
    };
    let used = unsafe { (&*BLOCKS.0.get())[i] };
    let owner = unsafe { (&*OWNERS.0.get())[i] };
    if !used || owner == SLAB_OWNER {
        reply(sender, CMD_FREE, Error::InvalidArg, 0, 0);
        return;
    }
    if sender != PM_PID && sender != owner {
        reply(sender, CMD_FREE, Error::CapDenied, 0, 0);
        return;
    }
    let va = unsafe { (&*BLOCK_VAS.0.get())[i] };
    let err = syscall::unmap_block(owner, va);
    if err == Error::Success || err == Error::InvalidPid {
        unsafe {
            (&mut *BLOCKS.0.get())[i] = false;
            (&mut *OWNERS.0.get())[i] = usize::MAX;
            (&mut *BLOCK_VAS.0.get())[i] = 0;
        }
        reply(sender, CMD_FREE, Error::Success, 0, 0);
    } else {
        reply(sender, CMD_FREE, err, 0, 0);
    }
}

fn app_work_block(owner: usize) -> Option<usize> {
    let owners = unsafe { &*OWNERS.0.get() };
    let vas = unsafe { &*BLOCK_VAS.0.get() };
    owners.iter().zip(vas).position(|(&pid, &va)| {
        pid == owner && va == shared::app_fs::WORK_VA
    }).map(|i| BLOCK_POOL[i])
}

fn handle_map(sender: usize, msg: &Message) {
    let hpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let va = u64::from_le_bytes(msg.payload[12..20].try_into().unwrap()) as usize;
    let perm = u64::from_le_bytes(msg.payload[20..28].try_into().unwrap()) as usize;
    if hpa == 0 {
        if sender != VFS_PID {
            reply(sender, CMD_MAP, Error::CapDenied, 0, 0);
            return;
        }
        let owner = u32::from_le_bytes(msg.payload[28..32].try_into().unwrap()) as usize;
        if va != SCRATCH_VA || perm != PERM_RW {
            reply(sender, CMD_MAP, Error::InvalidArg, 0, 0);
            return;
        }
        let Some(work) = app_work_block(owner) else {
            reply(sender, CMD_MAP, Error::NotFound, 0, 0);
            return;
        };
        let (err, slot) = syscall::handle_mint(owner, shared::HANDLE_RIGHT_SEND);
        if err != Error::Success {
            reply(sender, CMD_MAP, err, 0, 0);
            return;
        }
        let _ = syscall::handle_drop(slot);
        let err = syscall::map_block(sender, va, work, perm);
        let mapped = if err == Error::Success { work } else { 0 };
        reply(sender, CMD_MAP, err, 0, mapped);
        return;
    }
    if !matches!(sender, VFS_PID | ST_PID | BLK_PID | ASM_PID) {
        reply(sender, CMD_MAP, Error::CapDenied, 0, 0);
        return;
    }
    if !BLOCK_POOL.contains(&hpa) {
        reply(sender, CMD_MAP, Error::InvalidArg, 0, 0);
        return;
    }
    let err = syscall::map_block(sender, va, hpa, perm);
    reply(sender, CMD_MAP, err, 0, 0);
}

unsafe fn release_slab_if_empty(s: usize) {
    let slabs = &mut *SLABS.0.get();
    if slabs[s].active && slabs[s].used == 0 {
        let block_idx = slabs[s].block_idx;
        let _ = syscall::unmap_block(MM_PID, MM_SLAB_VAS[s]);
        (&mut *BLOCKS.0.get())[block_idx] = false;
        (&mut *OWNERS.0.get())[block_idx] = usize::MAX;
        (&mut *BLOCK_VAS.0.get())[block_idx] = 0;
        slabs[s].active = false;
        slabs[s].block_idx = 0;
    }
}

fn handle_alloc_page(sender: usize, msg: &Message) {
    if sender != PM_PID {
        reply(sender, CMD_ALLOC_PAGE, Error::CapDenied, 0, 0);
        return;
    }
    let target_pid = u32::from_le_bytes(msg.payload[4..8].try_into().unwrap()) as usize;
    let target_va = u64::from_le_bytes(msg.payload[8..16].try_into().unwrap()) as usize;
    let caller_va = u64::from_le_bytes(msg.payload[16..24].try_into().unwrap()) as usize;

    if target_pid == 0
        || target_pid >= 16
        || (target_va != 0
            && (target_va % PAGE_SIZE != 0 || !(0x4000_0000..0x8000_0000).contains(&target_va)))
        || (caller_va != 0
            && (caller_va % PAGE_SIZE != 0 || !(0x4000_0000..0x8000_0000).contains(&caller_va)))
    {
        reply(sender, CMD_ALLOC_PAGE, Error::InvalidArg, 0, 0);
        return;
    }

    unsafe {
        let slabs = &mut *SLABS.0.get();
        let mut found: Option<(usize, usize)> = None;
        for (s, slab) in slabs.iter().enumerate() {
            if slab.active && slab.used < PAGES_PER_SLAB {
                if let Some(p) = slab.pages.iter().position(|slot| slot.owner == PAGE_FREE) {
                    found = Some((s, p));
                    break;
                }
            }
        }

        if found.is_none() {
            let Some(s) = slabs.iter().position(|slab| !slab.active) else {
                reply(sender, CMD_ALLOC_PAGE, Error::NoFreeSlot, 0, 0);
                return;
            };
            let blocks = &mut *BLOCKS.0.get();
            let Some(block_idx) = blocks.iter().position(|used| !*used) else {
                reply(sender, CMD_ALLOC_PAGE, Error::NoFreeSlot, 0, 0);
                return;
            };
            let block_gpa = BLOCK_POOL[block_idx];
            let err = syscall::map_block(MM_PID, MM_SLAB_VAS[s], block_gpa, PERM_RW);
            if err != Error::Success {
                reply(sender, CMD_ALLOC_PAGE, err, 0, 0);
                return;
            }
            blocks[block_idx] = true;
            (&mut *OWNERS.0.get())[block_idx] = SLAB_OWNER;
            (&mut *BLOCK_VAS.0.get())[block_idx] = MM_SLAB_VAS[s];
            slabs[s] = PageSlab {
                active: true,
                block_idx,
                used: 0,
                pages: [PageSlot::EMPTY; PAGES_PER_SLAB],
            };
            found = Some((s, 0));
        }

        let (s, p) = found.unwrap();
        let page_mm_va = MM_SLAB_VAS[s] + p * PAGE_SIZE;
        core::slice::from_raw_parts_mut(page_mm_va as *mut u8, PAGE_SIZE).fill(0);

        let page_gpa = BLOCK_POOL[slabs[s].block_idx] + p * PAGE_SIZE;
        if caller_va != 0 {
            let err = syscall::map_page(sender, caller_va, page_gpa, PERM_RW);
            if err != Error::Success {
                release_slab_if_empty(s);
                reply(sender, CMD_ALLOC_PAGE, err, 0, 0);
                return;
            }
        }

        slabs[s].pages[p] = PageSlot {
            owner: target_pid as u16,
            va_pfn: (target_va >> 12) as u32,
        };
        slabs[s].used += 1;
        reply(sender, CMD_ALLOC_PAGE, Error::Success, target_va, page_gpa);
    }
}

fn handle_free_page(sender: usize, msg: &Message) {
    let page_gpa = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    if page_gpa % PAGE_SIZE != 0 {
        reply(sender, CMD_FREE_PAGE, Error::InvalidArg, 0, 0);
        return;
    }
    unsafe {
        let slabs = &mut *SLABS.0.get();
        for s in 0..MAX_SLABS {
            if !slabs[s].active {
                continue;
            }
            let base = BLOCK_POOL[slabs[s].block_idx];
            if page_gpa >= base && page_gpa < base + MEGAPAGE {
                let p = (page_gpa - base) / PAGE_SIZE;
                let slot = slabs[s].pages[p];
                if slot.owner == PAGE_FREE {
                    reply(sender, CMD_FREE_PAGE, Error::InvalidArg, 0, 0);
                    return;
                }
                if sender != PM_PID && sender != slot.owner as usize {
                    reply(sender, CMD_FREE_PAGE, Error::CapDenied, 0, 0);
                    return;
                }
                if slot.va_pfn != 0 {
                    let _ = syscall::unmap_page(slot.owner as usize, (slot.va_pfn as usize) << 12);
                }
                slabs[s].pages[p] = PageSlot::EMPTY;
                slabs[s].used = slabs[s].used.saturating_sub(1);
                release_slab_if_empty(s);
                reply(sender, CMD_FREE_PAGE, Error::Success, 0, 0);
                return;
            }
        }
    }
    reply(sender, CMD_FREE_PAGE, Error::InvalidArg, 0, 0);
}

fn handle_mm_stats(sender: usize) {
    let (free_blocks, used_pages) = unsafe {
        let free_blocks = (&*BLOCKS.0.get()).iter().filter(|&&u| !u).count();
        let used_pages: usize = (&*SLABS.0.get())
            .iter()
            .filter(|s| s.active)
            .map(|s| s.used)
            .sum();
        (free_blocks, used_pages)
    };
    reply(sender, CMD_MM_STATS, Error::Success, free_blocks, used_pages);
}

fn handle_mem_info(sender: usize) {
    let info = unsafe {
        let block_used = (&*BLOCKS.0.get()).iter().filter(|&&u| u).count() as u32;
        let slabs = &*SLABS.0.get();
        let active_slabs = slabs.iter().filter(|s| s.active).count();
        let page_used: usize = slabs.iter().filter(|s| s.active).map(|s| s.used).sum();
        MemInfo {
            block_total: POOL_SIZE as u32,
            block_used,
            page_total: (active_slabs * PAGES_PER_SLAB) as u32,
            page_used: page_used as u32,
            block_bytes_kib: (MEGAPAGE / 1024) as u32,
            page_bytes_kib: (PAGE_SIZE / 1024) as u32,
        }
    };
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    encode_mem_info_reply(&mut reply.payload, Error::Success, Some(&info));
    let _ = syscall::ipc_send(sender, reply);
}

fn handle_reclaim(sender: usize, msg: &Message) {
    if sender != PM_PID {
        reply(sender, CMD_RECLAIM, Error::CapDenied, 0, 0);
        return;
    }
    let pid = u64::from_le_bytes(msg.payload[4..12].try_into().unwrap()) as usize;
    let mut freed_blocks = 0usize;
    let mut freed_pages = 0usize;
    for i in 0..POOL_SIZE {
        let owner = unsafe { (&*OWNERS.0.get())[i] };
        if owner == pid {
            let va = unsafe { (&*BLOCK_VAS.0.get())[i] };
            let err = syscall::unmap_block(pid, va);
            if err == Error::Success || err == Error::InvalidPid {
                unsafe {
                    (&mut *BLOCKS.0.get())[i] = false;
                    (&mut *OWNERS.0.get())[i] = usize::MAX;
                    (&mut *BLOCK_VAS.0.get())[i] = 0;
                }
                freed_blocks += 1;
            }
        }
    }
    unsafe {
        let slabs = &mut *SLABS.0.get();
        for s in 0..MAX_SLABS {
            if !slabs[s].active {
                continue;
            }
            for p in 0..PAGES_PER_SLAB {
                let slot = slabs[s].pages[p];
                if slot.owner as usize == pid {
                    if slot.va_pfn != 0 {
                        let _ = syscall::unmap_page(pid, (slot.va_pfn as usize) << 12);
                    }
                    slabs[s].pages[p] = PageSlot::EMPTY;
                    slabs[s].used = slabs[s].used.saturating_sub(1);
                    freed_pages += 1;
                }
            }
            release_slab_if_empty(s);
        }
    }
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_RECLAIM;
    reply.payload[4..8].copy_from_slice(&(Error::Success as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&(freed_blocks as u64).to_le_bytes());
    reply.payload[16..24].copy_from_slice(&(freed_pages as u64).to_le_bytes());
    let _ = syscall::ipc_send(sender, reply);
}

fn reply(sender: usize, cmd: u8, err: Error, val0: usize, val1: usize) {
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = cmd;
    reply.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&(val0 as u64).to_le_bytes());
    reply.payload[16..24].copy_from_slice(&(val1 as u64).to_le_bytes());
    let _ = syscall::ipc_send(sender, reply);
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
