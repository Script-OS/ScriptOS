//! service-mm —— Memory Manager 服务（Task D2，well-known pid 2，D34）。
//!
//! VU 用户态进程：独立 Sv39 根（E5）、VA 0x40000000 统一链接、镜像由 QEMU
//! loader 装配期装入 HPA 0x85200000（run.sh），内核 boot 时经 process_create
//! 原语创建（slot 2）。
//!
//! 职责（D34，分配策略在服务层、页表操作在内核原语）：
//! - 持有 2MiB 区块表：固定 6 块池 @0x85600000..0x86200000（2MiB 对齐、
//!   内核 guest 区域内、与内核镜像/进程映像无重叠）。
//! - alloc：选空闲块 → 调内核 syscall map_block（映射到请求方进程的
//!   请求 VA——payload[8..16]，0 = 默认 0x50000000；perm R|W）→ 回复
//!   Error + 块 VA + 块 HPA。
//! - free：校验块 HPA 在池内且已分配 → unmap_block → 置空闲 → 回复。
//! - map（E2b）：池内 HPA → 请求方进程自身指定 VA（共享读数据面）。
//! - ping：E6 场景填充（只记日志不回复，避免回复淹没客户端队列）。
//! - 每次 alloc/free 后打印块表状态（free 位图）。

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::cell::UnsafeCell;
use core::panic::PanicInfo;

global_asm!(include_str!("../../entry.S"));

use shared::{Error, Message};
use sos_services::console::{putdec, puthex, putstr};
use sos_services::mm_protocol::{CMD_ALLOC, CMD_FREE, CMD_MAP, CMD_PING, BLOCK_VA, PERM_RW};
use sos_services::syscall;

/// 区块池（D34：固定 6 块，2MiB 对齐、内核 guest 区域内）。
const BLOCK_POOL: [usize; 6] = [
    0x8560_0000,
    0x8580_0000,
    0x85A0_0000,
    0x85C0_0000,
    0x85E0_0000,
    0x8600_0000,
];

/// 区块占用位图（true = 已分配；单 hart 顺序执行）。
struct Blocks(UnsafeCell<[bool; 6]>);
/// SAFETY：单 hart 顺序执行（VU 进程无多核、无并发路径）。
unsafe impl Sync for Blocks {}
static BLOCKS: Blocks = Blocks(UnsafeCell::new([false; 6]));

/// recv 缓冲。
struct RecvBuf(UnsafeCell<Message>);
/// SAFETY：同 Blocks。
unsafe impl Sync for RecvBuf {}
static RECV: RecvBuf = RecvBuf(UnsafeCell::new(Message::new()));

/// 回复缓冲。
struct ReplyBuf(UnsafeCell<Message>);
/// SAFETY：同 Blocks。
unsafe impl Sync for ReplyBuf {}
static REPLY: ReplyBuf = ReplyBuf(UnsafeCell::new(Message::new()));

/// 服务入口（entry.S 清 bss 后调用；不返回）。
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    putstr("[sos-services] service-mm: boot at VA 0x40000000 (pid 2, well-known MM; own Sv39 root), block pool 6 x 2MiB @ 0x85600000..0x86200000\n");
    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        let err = syscall::ipc_recv(msg);
        if err != Error::Success {
            putstr("[sos-services] service-mm: recv error ");
            putdec(err as usize);
            putstr(" — continue\n");
            continue;
        }
        let sender = msg.sender as usize;
        match msg.payload[0] {
            CMD_ALLOC => handle_alloc(sender, msg),
            CMD_FREE => handle_free(sender, msg),
            CMD_MAP => handle_map(sender, msg),
            CMD_PING => {
                putstr("[sos-services] service-mm: ping drained (E6 reclaim)\n");
            }
            other => {
                putstr("[sos-services] service-mm: unknown command ");
                putdec(other as usize);
                putstr(" from pid ");
                putdec(sender);
                putstr(" — ignored\n");
            }
        }
    }
}

/// 命令 1：alloc —— 选空闲块 → map_block（请求方 VA = 请求 payload[8..16]，
/// 0/非法值 = 默认 BLOCK_VA；E2b 的 store 3 块不同 VA）→ 回复。
/// VA 校验（2MiB 对齐 + 用户区 0x40000000..0x80000000）：P1 汇编遗留请求
/// 的该字段为 D1 残留（如 0x86E00000），非法值回落默认 VA 并记日志——回落
/// 可见、不静默。合法 VA 原样透传内核 map_block（内核侧同样校验）。
fn handle_alloc(sender: usize, msg: &Message) {
    let va_raw = u64::from_le_bytes([
        msg.payload[8], msg.payload[9], msg.payload[10], msg.payload[11],
        msg.payload[12], msg.payload[13], msg.payload[14], msg.payload[15],
    ]) as usize;
    let va = if va_raw >= 0x4000_0000 && va_raw < 0x8000_0000 && va_raw % 0x20_0000 == 0 {
        va_raw
    } else {
        if va_raw != 0 {
            putstr("[sos-services] service-mm: alloc VA ");
            puthex(va_raw);
            putstr(" = invalid (not 2MiB-aligned user VA), fallback to default 0x50000000\n");
        }
        BLOCK_VA
    };
    let idx = {
        // SAFETY：单 hart 顺序执行。
        let blocks = unsafe { &*BLOCKS.0.get() };
        match blocks.iter().position(|used| !used) {
            Some(i) => i,
            None => {
                putstr("[sos-services] service-mm: alloc DENIED: all 6 blocks in use = NoFreeSlot\n");
                reply(sender, CMD_ALLOC, Error::NoFreeSlot, 0, 0);
                return;
            }
        }
    };
    let hpa = BLOCK_POOL[idx];
    let err = syscall::map_block(sender, va, hpa, PERM_RW);
    if err == Error::Success {
        // SAFETY：单 hart 顺序执行。
        unsafe { (&mut *BLOCKS.0.get())[idx] = true };
    }
    putstr("[sos-services] service-mm: alloc -> pid ");
    putdec(sender);
    putstr(", block ");
    puthex(hpa);
    putstr(" -> VA ");
    puthex(va);
    putstr(", err ");
    putdec(err as usize);
    putstr("\n");
    reply(sender, CMD_ALLOC, err, va, hpa);
    print_block_table();
}

/// 命令 2：free —— 校验块 HPA → unmap_block → 置空闲 → 回复。
fn handle_free(sender: usize, msg: &Message) {
    let hpa = u64::from_le_bytes([
        msg.payload[4], msg.payload[5], msg.payload[6], msg.payload[7],
        msg.payload[8], msg.payload[9], msg.payload[10], msg.payload[11],
    ]) as usize;
    let idx = BLOCK_POOL.iter().position(|b| *b == hpa);
    match idx {
        Some(i) => {
            // SAFETY：单 hart 顺序执行。
            let used = unsafe { (&*BLOCKS.0.get())[i] };
            if !used {
                putstr("[sos-services] service-mm: free block ");
                puthex(hpa);
                putstr(" = InvalidArg (not allocated)\n");
                reply(sender, CMD_FREE, Error::InvalidArg, 0, 0);
                return;
            }
            let err = syscall::unmap_block(sender, BLOCK_VA);
            if err == Error::Success {
                // SAFETY：单 hart 顺序执行。
                unsafe { (&mut *BLOCKS.0.get())[i] = false };
            }
            putstr("[sos-services] service-mm: free -> pid ");
            putdec(sender);
            putstr(", block ");
            puthex(hpa);
            putstr(" unmapped, err ");
            putdec(err as usize);
            putstr("\n");
            reply(sender, CMD_FREE, err, 0, 0);
            print_block_table();
        }
        None => {
            putstr("[sos-services] service-mm: free block ");
            puthex(hpa);
            putstr(" = InvalidArg (not in pool)\n");
            reply(sender, CMD_FREE, Error::InvalidArg, 0, 0);
        }
    }
}

/// 命令 4：map（E2b 共享读数据面）——把池内区块 HPA 映射到**请求方进程自身**
/// 的指定 VA（内核 map_block 原语；请求方 = sender）。信任模型：client 把
/// 区块 HPA 交给 store 属 POC 内部信任（CAP 权限管控归 Task G），本命令只
/// 允许池内 HPA 且映射进请求方自己的根，不跨进程写入。
fn handle_map(sender: usize, msg: &Message) {
    let hpa = u64::from_le_bytes([
        msg.payload[4], msg.payload[5], msg.payload[6], msg.payload[7],
        msg.payload[8], msg.payload[9], msg.payload[10], msg.payload[11],
    ]) as usize;
    let va = u64::from_le_bytes([
        msg.payload[12], msg.payload[13], msg.payload[14], msg.payload[15],
        msg.payload[16], msg.payload[17], msg.payload[18], msg.payload[19],
    ]) as usize;
    let perm = u64::from_le_bytes([
        msg.payload[20], msg.payload[21], msg.payload[22], msg.payload[23],
        msg.payload[24], msg.payload[25], msg.payload[26], msg.payload[27],
    ]) as usize;
    if !BLOCK_POOL.contains(&hpa) {
        putstr("[sos-services] service-mm: map block ");
        puthex(hpa);
        putstr(" = InvalidArg (not in pool)\n");
        reply(sender, CMD_MAP, Error::InvalidArg, 0, 0);
        return;
    }
    let err = syscall::map_block(sender, va, hpa, perm);
    putstr("[sos-services] service-mm: map HPA ");
    puthex(hpa);
    putstr(" -> pid ");
    putdec(sender);
    putstr(", VA ");
    puthex(va);
    putstr(", perm ");
    puthex(perm);
    putstr(", err ");
    putdec(err as usize);
    putstr("\n");
    reply(sender, CMD_MAP, err, 0, 0);
}

/// 回复：payload[0]=命令回显、[4..8]=Error、[8..16]=块 VA、[16..24]=块 HPA。
fn reply(sender: usize, cmd: u8, err: Error, va: usize, hpa: usize) {
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = cmd;
    reply.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&(va as u64).to_le_bytes());
    reply.payload[16..24].copy_from_slice(&(hpa as u64).to_le_bytes());
    let send_err = syscall::ipc_send(sender, reply);
    if send_err != Error::Success {
        putstr("[sos-services] service-mm: reply send failed err ");
        putdec(send_err as usize);
        putstr("\n");
    }
}

/// 块表状态打印（'1' = free、'0' = used；分配策略证据）。
fn print_block_table() {
    // SAFETY：单 hart 顺序执行。
    let blocks = unsafe { &*BLOCKS.0.get() };
    putstr("[sos-services] service-mm: block table free=");
    for used in blocks.iter() {
        syscall::putchar(if *used { b'0' } else { b'1' });
    }
    putstr(" (1=free, 0=used)\n");
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[sos-services] service-mm PANIC: ");
    if let Some(location) = info.location() {
        putstr(location.file());
        putstr(":");
        putdec(location.line() as usize);
    } else {
        putstr("unknown location");
    }
    putstr(" — spin (visible via watchdog)\n");
    loop {}
}
