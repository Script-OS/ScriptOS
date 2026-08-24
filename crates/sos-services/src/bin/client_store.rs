//! client-store —— E2b 场景客户端（Task E2b，well-known pid 7，D36）。
//!
//! VU 用户态进程：镜像 HPA 0x86400000（QEMU loader 装入，run.sh）、统一链接
//! VA 0x40000000、由 IPC-REG 经内核 process_create 原语创建（slot 7）。
//! **无堆**（不声明 global_allocator——只有 service-store 需要堆，见 lib.rs
//! bump 模块注释）；内容生成/校验全部原地进行。
//!
//! 场景（D36；与 service-store 的 store_protocol 互指）：
//! 等 go → MM alloc 内容块（VA 0x50000000）→ 生成 v1（256KiB 有模式内容）→
//! commit → R1 → branch create/switch "exp "（@ R1，当前 tip）→ 生成 v3
//! （v1 尾段修改）→ commit → R3 → 切回 "main" → 生成 v2（v1 中段修改）→
//! commit → R2 + 去重证据行 → checkout R1 逐字节校验 → history(main)/history(exp)
//! 分支独立校验 → done → E2b OK → **pm 退出协议**（F1 D43：exit_request →
//! pm 流程回收内容块 → 批准 → 内核 exit 为末步；不再直接 process_exit）。
//!
//! 数据面：内容与 revision/历史全部经 MM 区块共享映射（HPA 传递），
//! 禁止把内容塞进 IPC 消息流；信任模型见 service_store 模块头。

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::cell::UnsafeCell;
use core::panic::PanicInfo;

global_asm!(include_str!("../../entry.S"));

use shared::{Error, Message};
use sos_services::console::{putdec, puthex, puthex_bytes, putstr};
use sos_services::mm_protocol::CMD_ALLOC;
use sos_services::pm_protocol::PM_PID;
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::store_protocol::{
    BRANCH_CREATE, BRANCH_SWITCH, CMD_BRANCH, CMD_CHECKOUT, CMD_COMMIT, CMD_DONE, CMD_GO,
    CMD_HISTORY, ERR_SUCCESS, MAGIC_GO,
};
use sos_services::syscall;

/// MM 与 store 的 well-known pid。
const MM_PID: usize = 2;
/// 内容区块在本进程根的映射 VA（MM alloc 默认 VA）。
const BLOCK_VA: usize = 0x5000_0000;
/// 内容长度（256KiB；容量论证见 service_store/lib.rs bump 注释）。
const CONTENT_LEN: usize = 256 * 1024;
/// 中段修改区间（v2：中点 ±4KiB）。
const MID_START: usize = CONTENT_LEN / 2 - 4 * 1024;
const MID_LEN: usize = 8 * 1024;
/// 尾段修改区间（v3：末尾 8KiB）。
const TAIL_START: usize = CONTENT_LEN - 8 * 1024;
/// v1 内容的 xorshift64* 种子（v2/v3 = v1 加局部 XOR，块级前缀共享）。
const SEED_V1: u64 = 0xE2B1_0000_0000_0001;

/// recv 缓冲。
struct RecvBuf(UnsafeCell<Message>);
/// SAFETY：单 hart 顺序执行（VU 进程无多核、无并发路径）。
unsafe impl Sync for RecvBuf {}
static RECV: RecvBuf = RecvBuf(UnsafeCell::new(Message::new()));

/// 发送缓冲。
struct SendBuf(UnsafeCell<Message>);
/// SAFETY：同 RecvBuf。
unsafe impl Sync for SendBuf {}
static SEND: SendBuf = SendBuf(UnsafeCell::new(Message::new()));

/// 服务入口（entry.S 清 bss 后调用；不返回）。
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    putstr("[sos-services] client-store: boot at VA 0x40000000 (pid 7, well-known store client; own Sv39 root)\n");

    // 等 go（IPC-REG 创建 store + client 后发送）。
    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        let err = syscall::ipc_recv(msg);
        if err == Error::Success
            && msg.payload[0] == CMD_GO
            && u32::from_le_bytes([
                msg.payload[4],
                msg.payload[5],
                msg.payload[6],
                msg.payload[7],
            ]) == MAGIC_GO
        {
            break;
        }
    }
    putstr("[sos-services] client-store: go received, starting E2b scenario\n");

    // 内容块：MM alloc（默认 VA 0x50000000）。
    let hpa = alloc_block();
    putstr("[sos-services] client-store: MM alloc -> HPA ");
    puthex(hpa);
    putstr(", VA 0x50000000 (content block)\n");

    // v1 → R1。
    write_pattern(BLOCK_VA, CONTENT_LEN, SEED_V1);
    let (r1, chunks_v1, _dedup_v1) = store_commit(hpa, CONTENT_LEN);
    putstr("[sos-services] client-store: commit v1 -> R1 ");
    puthex_bytes(&r1);
    putstr(" (chunks ");
    putdec(chunks_v1 as usize);
    putstr(")\n");

    // 分支 "exp " @ 当前 tip（= R1）→ v3 提交在 exp 上。
    store_branch(BRANCH_CREATE, 0x20707865); // "exp "
    store_branch(BRANCH_SWITCH, 0x20707865);
    write_pattern(BLOCK_VA, CONTENT_LEN, SEED_V1);
    modify_range(BLOCK_VA, TAIL_START, 8 * 1024, 0x5A);
    let (r3, chunks_v3, dedup_v3) = store_commit(hpa, CONTENT_LEN);
    putstr("[sos-services] client-store: commit v3 on exp -> R3 ");
    puthex_bytes(&r3);
    putstr(" (chunks ");
    putdec(chunks_v3 as usize);
    putstr(", deduplicated ");
    putdec(dedup_v3 as usize);
    putstr(")\n");
    if dedup_v3 == 0 {
        // 去重语义证据必须真实：v3 = v1 尾段修改，前缀块字节相同 → 必有去重。
        putstr("[sos-services] client-store: dedup FAIL (v3 zero deduplication)\n");
        loop {}
    }

    // 切回 main → v2（中段修改）→ R2 + 去重证据。
    store_branch(BRANCH_SWITCH, 0x6E69616D); // "main"
    write_pattern(BLOCK_VA, CONTENT_LEN, SEED_V1);
    modify_range(BLOCK_VA, MID_START, MID_LEN, 0xA5);
    let (r2, chunks_v2, dedup_v2) = store_commit(hpa, CONTENT_LEN);
    if dedup_v2 == 0 {
        // 去重语义证据必须真实：v2 = v1 中段修改，非修改块字节相同 → 必有去重。
        putstr("[sos-services] client-store: dedup FAIL (v2 zero deduplication)\n");
        loop {}
    }
    let delta = chunks_v2 - dedup_v2 + 2; // 新块 + manifest + commit
    let full = chunks_v2 + 2; // 全量重存 = 全部块 + manifest + commit
    putstr("[sos-services] client-store: dedup evidence — v2 commit stored +");
    putdec(delta as usize);
    putstr(" objects vs +");
    putdec(full as usize);
    putstr(" full re-store (");
    putdec(dedup_v2 as usize);
    putstr(" of ");
    putdec(chunks_v2 as usize);
    putstr(" chunks deduplicated)\n");

    // checkout R1 → 逐字节校验（256KiB 原地比对，无堆）。
    let len = store_checkout(hpa, &r1);
    if len != CONTENT_LEN {
        putstr("[sos-services] client-store: checkout R1 FAIL (len)\n");
        loop {}
    }
    if !verify_pattern(BLOCK_VA, CONTENT_LEN, SEED_V1) {
        putstr("[sos-services] client-store: checkout R1 FAIL (bytes differ)\n");
        loop {}
    }
    putstr("[sos-services] client-store: checkout R1 verified (262144 bytes, byte-exact)\n");

    // 分支独立：main 最新 = R2、exp 最新 = R3、共享祖先 R1。
    let main_latest = store_history(hpa, 0x6E69616D); // "main"
    let exp_latest = store_history(hpa, 0x20707865); // "exp "
    if main_latest != r2 || exp_latest != r3 {
        putstr("[sos-services] client-store: branch independence FAIL\n");
        loop {}
    }
    putstr("[sos-services] client-store: branch independent — main at R2, exp at R3 (shared parent R1)\n");

    // done → store（ack 后本进程退出；store 保留 3 块进入 F1 阶段）。
    store_done();
    putstr("[sos-services] E2b OK: commit/checkout/branch/dedup semantics verified end-to-end via shared-block data plane\n");
    // F1（D43）：退出走 pm 服务协议——exit_request → pm 流程（注销条目 →
    // 依赖者撤出 → MM 回收本进程内容块 → 批准）→ 内核 exit 为末步。
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_EXIT_REQUEST;
    let err = syscall::ipc_send(PM_PID, req);
    putstr("[sos-services] client-store: exit_request sent to service-pm (D43), err ");
    putdec(err as usize);
    putstr("\n");
    loop {
        let reply = recv_reply();
        // 批准判别含 sender==pm（防御性加固）。
        if reply.sender as usize == PM_PID && reply.payload[0] == CMD_EXIT_REQUEST {
            let reply_err = u32::from_le_bytes([
                reply.payload[4],
                reply.payload[5],
                reply.payload[6],
                reply.payload[7],
            ]);
            if reply_err != ERR_SUCCESS {
                putstr("[sos-services] client-store: exit approval FAIL err ");
                putdec(reply_err as usize);
                putstr("\n");
                loop {}
            }
            break;
        }
    }
    putstr("[sos-services] client-store: exit granted by service-pm — kernel exit (pm protocol final step)\n");
    syscall::process_exit();
}

/// MM alloc（默认 VA）→ 返回区块 HPA。
fn alloc_block() -> usize {
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_ALLOC;
    let err = syscall::ipc_send(MM_PID, req);
    if err != Error::Success {
        putstr("[sos-services] client-store: alloc send failed\n");
        loop {}
    }
    let reply = recv_reply();
    let reply_err = u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]);
    if reply_err != 0 {
        putstr("[sos-services] client-store: alloc FAIL\n");
        loop {}
    }
    u64::from_le_bytes([
        reply.payload[16],
        reply.payload[17],
        reply.payload[18],
        reply.payload[19],
        reply.payload[20],
        reply.payload[21],
        reply.payload[22],
        reply.payload[23],
    ]) as usize
}

/// commit(hpa, len) → (revision 32B, chunks, deduplicated)。revision 由 store
/// 写回区块 offset 0。
fn store_commit(hpa: usize, len: usize) -> ([u8; 32], u64, u64) {
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_COMMIT;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    req.payload[12..16].copy_from_slice(&(len as u32).to_le_bytes());
    let err = syscall::ipc_send(6, req); // service-store well-known pid 6
    if err != Error::Success {
        putstr("[sos-services] client-store: commit send failed\n");
        loop {}
    }
    let reply = recv_reply();
    let reply_err = u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]);
    if reply_err != ERR_SUCCESS {
        putstr("[sos-services] client-store: commit FAIL err ");
        putdec(reply_err as usize);
        putstr("\n");
        loop {}
    }
    // SAFETY：BLOCK_VA 已映射本进程内容区块；store 已把 revision 写回 offset 0。
    let mut rev = [0u8; 32];
    unsafe {
        core::ptr::copy_nonoverlapping(BLOCK_VA as *const u8, rev.as_mut_ptr(), 32);
    }
    let chunks = u64::from_le_bytes([
        reply.payload[8],
        reply.payload[9],
        reply.payload[10],
        reply.payload[11],
        reply.payload[12],
        reply.payload[13],
        reply.payload[14],
        reply.payload[15],
    ]);
    let dedup = u64::from_le_bytes([
        reply.payload[16],
        reply.payload[17],
        reply.payload[18],
        reply.payload[19],
        reply.payload[20],
        reply.payload[21],
        reply.payload[22],
        reply.payload[23],
    ]);
    (rev, chunks, dedup)
}

/// branch(action, tag)。
fn store_branch(action: u32, tag: u32) {
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_BRANCH;
    req.payload[4..8].copy_from_slice(&action.to_le_bytes());
    req.payload[8..12].copy_from_slice(&tag.to_le_bytes());
    let err = syscall::ipc_send(6, req);
    if err != Error::Success {
        putstr("[sos-services] client-store: branch send failed\n");
        loop {}
    }
    let reply = recv_reply();
    let reply_err = u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]);
    if reply_err != ERR_SUCCESS {
        putstr("[sos-services] client-store: branch FAIL err ");
        putdec(reply_err as usize);
        putstr("\n");
        loop {}
    }
}

/// checkout(revision) → 内容长度（内容由 store 写回区块 offset 0）。
fn store_checkout(hpa: usize, revision: &[u8; 32]) -> usize {
    // revision 放入区块 offset 0（store 先读它）。
    // SAFETY：BLOCK_VA 已映射本进程内容区块。
    unsafe {
        core::ptr::copy_nonoverlapping(revision.as_ptr(), BLOCK_VA as *mut u8, 32);
    }
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_CHECKOUT;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    let err = syscall::ipc_send(6, req);
    if err != Error::Success {
        putstr("[sos-services] client-store: checkout send failed\n");
        loop {}
    }
    let reply = recv_reply();
    let reply_err = u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]);
    if reply_err != ERR_SUCCESS {
        putstr("[sos-services] client-store: checkout FAIL err ");
        putdec(reply_err as usize);
        putstr("\n");
        loop {}
    }
    u64::from_le_bytes([
        reply.payload[8],
        reply.payload[9],
        reply.payload[10],
        reply.payload[11],
        reply.payload[12],
        reply.payload[13],
        reply.payload[14],
        reply.payload[15],
    ]) as usize
}

/// history(tag) → 最新条目 revision（32B）。条目由 store 写回区块 offset 0：
/// `[u32 count][(u64 seq)(32B revision) × count]`。
fn store_history(hpa: usize, tag: u32) -> [u8; 32] {
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_HISTORY;
    req.payload[4..12].copy_from_slice(&(hpa as u64).to_le_bytes());
    req.payload[12..16].copy_from_slice(&tag.to_le_bytes());
    let err = syscall::ipc_send(6, req);
    if err != Error::Success {
        putstr("[sos-services] client-store: history send failed\n");
        loop {}
    }
    let reply = recv_reply();
    let reply_err = u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]);
    if reply_err != ERR_SUCCESS {
        putstr("[sos-services] client-store: history FAIL err ");
        putdec(reply_err as usize);
        putstr("\n");
        loop {}
    }
    // SAFETY：BLOCK_VA 已映射本进程内容区块；store 已写回条目。
    let count = u32::from_le_bytes(unsafe {
        [
            *(BLOCK_VA as *const u8),
            *((BLOCK_VA + 1) as *const u8),
            *((BLOCK_VA + 2) as *const u8),
            *((BLOCK_VA + 3) as *const u8),
        ]
    }) as usize;
    if count == 0 {
        putstr("[sos-services] client-store: history FAIL (empty)\n");
        loop {}
    }
    let mut latest = [0u8; 32];
    // 条目 0（最新）：offset 4 + 0*40 + 8（跳过 seq u64）。
    unsafe {
        core::ptr::copy_nonoverlapping((BLOCK_VA + 4 + 8) as *const u8, latest.as_mut_ptr(), 32);
    }
    latest
}

/// done → store（等 ack；store 随后释放区块并触发终局）。
fn store_done() {
    let req = unsafe { &mut *SEND.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_DONE;
    let err = syscall::ipc_send(6, req);
    if err != Error::Success {
        putstr("[sos-services] client-store: done send failed\n");
        loop {}
    }
    let reply = recv_reply();
    let reply_err = u32::from_le_bytes([
        reply.payload[4],
        reply.payload[5],
        reply.payload[6],
        reply.payload[7],
    ]);
    if reply_err != ERR_SUCCESS {
        putstr("[sos-services] client-store: done ack FAIL\n");
        loop {}
    }
}

/// 等待并返回回复消息（阻塞语义）。
fn recv_reply() -> Message {
    let reply = unsafe { &mut *RECV.0.get() };
    let err = syscall::ipc_recv(reply);
    if err != Error::Success {
        putstr("[sos-services] client-store: reply recv failed err ");
        putdec(err as usize);
        putstr("\n");
        loop {}
    }
    *reply
}

/// 生成有模式内容：xorshift64* 确定性伪随机流（seed 固定；类随机字节保证
/// gear 掩码切点真实命中——ramp 周期模式的掩码低 16 位会进入短循环、整段
/// 只有 max 强制切 1 块，去重永远不发生；实测修正 2026-08-14）。
fn write_pattern(base: usize, len: usize, seed: u64) {
    let mut state = seed | 1;
    let mut i = 0;
    while i < len {
        // xorshift64*
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let bytes = state.to_le_bytes();
        let n = if len - i < 8 { len - i } else { 8 };
        // SAFETY：base 已映射本进程内容区块（R|W），区间在区块内。
        unsafe {
            for b in &bytes[..n] {
                (base as *mut u8).add(i).write(*b);
                i += 1;
            }
        }
    }
}

/// 原地修改区间（XOR 掩码）。
fn modify_range(base: usize, start: usize, len: usize, mask: u8) {
    for i in 0..len {
        // SAFETY：base 已映射本进程内容区块（R|W），区间在区块内。
        unsafe {
            let p = (base as *mut u8).add(start + i);
            p.write(p.read() ^ mask);
        }
    }
}

/// 逐字节校验区块内容 == seed 的 xorshift64* 流（256KiB 原地比对，无堆）。
fn verify_pattern(base: usize, len: usize, seed: u64) -> bool {
    let mut state = seed | 1;
    let mut i = 0;
    while i < len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let bytes = state.to_le_bytes();
        let n = if len - i < 8 { len - i } else { 8 };
        // SAFETY：base 已映射本进程内容区块。
        for b in &bytes[..n] {
            let actual = unsafe { (base as *const u8).add(i).read() };
            if actual != *b {
                putstr("[sos-services] client-store: verify mismatch at offset ");
                putdec(i);
                putstr("\n");
                return false;
            }
            i += 1;
        }
    }
    true
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[sos-services] client-store PANIC: ");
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
