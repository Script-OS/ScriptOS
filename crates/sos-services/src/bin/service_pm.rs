//! service-pm —— 进程管理服务（Task D1，well-known pid 1，D33）。
//!
//! VU 用户态进程：独立 Sv39 根（E5）、VA 0x40000000 统一链接、镜像由 QEMU
//! loader 装配期装入 HPA 0x86C00000（run.sh），内核 boot 时经 process_create
//! 原语创建（slot 1）。
//!
//! 行为：recv 循环（空队列 → Blocked，被调度器跳过——Xous 式「未工作进程
//! 休眠」）→ 收到请求后处理：
//! - 命令 1（创建进程）：调内核 syscall process_create（分配策略在 MM 服务，
//!   D2；本步内核提供原语）→ 回复结果消息（Error + pid）。
//! - 命令 2（done，客户端校验完成）：打印 D1 OK → **E2b/F1 预创建**
//!   （D36/D44）：service-store、client-store、service-assembler——此刻槽
//!   1-5 全部占用（本进程 + P3 尚未退出），内核 process_create 取首个
//!   Exited 槽 → 三进程确定性落入 slot 6/7/8 = well-known pid 6/7/8
//!   （ST_PID/CS_PID/ASM_PID；若在 D2 done 后才创建，槽 1/5 已被 PM/P3
//!   让出会被复用，pid 身份漂移）。**F1 起本进程不再退出**——D43：pm 是
//!   唯一退出服务，常驻至终局（E6 后池满，pm 无法重建）。
//! - 命令 3（exit_request，F1 D43）：服务请求退出 → pm 执行退出流程：
//!   ① 通知 IPC-REG 注销其全部条目（拿回依赖者表）→ ② 逐依赖者发
//!   withdraw 通知并**阻塞等 ack**（D40① 依赖者先撤、提供者后回收）→
//!   ③ 通知 MM 回收其区块 → ④ 回复批准——请求方收到批准后自行调内核
//!   process_exit = pm 流程末步（syscall 契约无「代退」语义）。IPC-REG
//!   （pid 3）的退出请求触发终局级联：先完成 pm 自身清理（注销 "PM  "
//!   条目——IP 仍存活可服务），再批准 IP，最后 pm 自退（内核 D2 终局
//!   条件 PM+IP 均退出 → SRST shutdown）。
//!
//! 并发防护（F1）：退出流程内的阻塞等待只接受预期回复；非预期消息
//! （如并发到达的其它 exit_request）暂存进 pending 队列，当前流程结束后
//! 按序处理——单 hart 顺序执行下 reply 与并发请求的交错不会丢消息。
//!
//! 负向验证（Verification Tier 3）：非法参数 process_create（VA 未对齐）
//! → InvalidArg 结构化打印；map_block 非法 pid → InvalidPid。

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::cell::UnsafeCell;
use core::panic::PanicInfo;

global_asm!(include_str!("../../entry.S"));

use shared::{Error, Message};
use sos_services::console::{putdec, puthex, putstr};
use sos_services::mm_protocol::CMD_RECLAIM;
use sos_services::pm_protocol::{IP_PID, MAGIC_WITHDRAW, MAGIC_WITHDRAW_ACK, PM_PID};
use sos_services::protocol::{CMD_CREATE, CMD_DONE, CMD_EXIT_REQUEST};
use sos_services::reg_protocol::CMD_DEREG_PROC;
use sos_services::store_protocol::{ASM_HPA, ASM_PID, CLIENT_HPA, CS_PID, IMAGE_VA, MEGAPAGE, STORE_HPA, ST_PID};
use sos_services::syscall;

/// MM 的 well-known pid（回收区块请求的目标）。
const MM_PID: usize = 2;
/// pending 暂存上限（并发 exit_request 交错防护；场景峰值 ~3，8 为裕量）。
const PENDING_MAX: usize = 8;

/// recv 缓冲（单 hart 顺序执行；UnsafeCell 承载运行期写入，理由同内核静态）。
struct RecvBuf(UnsafeCell<Message>);
/// SAFETY：单 hart 顺序执行（VU 进程无多核、无并发路径）。
unsafe impl Sync for RecvBuf {}
static RECV: RecvBuf = RecvBuf(UnsafeCell::new(Message::new()));

/// 回复缓冲（send 后即用，无重入）。
struct ReplyBuf(UnsafeCell<Message>);
/// SAFETY：同 RecvBuf。
unsafe impl Sync for ReplyBuf {}
static REPLY: ReplyBuf = ReplyBuf(UnsafeCell::new(Message::new()));

/// 退出流程期间暂存的非预期消息（防 reply 与并发 exit_request 交错丢消息）。
struct Pending(UnsafeCell<[Message; PENDING_MAX]>);
/// SAFETY：同 RecvBuf。
unsafe impl Sync for Pending {}
static PENDING: Pending = Pending(UnsafeCell::new([Message::new(); PENDING_MAX]));
/// pending 计数。
struct PendingCount(UnsafeCell<usize>);
/// SAFETY：同 RecvBuf。
unsafe impl Sync for PendingCount {}
static PENDING_COUNT: PendingCount = PendingCount(UnsafeCell::new(0));

/// 服务入口（entry.S 清 bss 后调用；不返回）。
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    putstr("[sos-services] service-pm: boot at VA 0x40000000 (pid 1, well-known PM; own Sv39 root, satp printed kernel-side)\n");
    loop {
        let msg = next_msg();
        let sender = msg.sender as usize;
        match msg.payload[0] {
            CMD_CREATE => handle_create(sender, &msg),
            CMD_DONE => {
                // E2b/F1 预创建（D36/D44）：本进程退出前创建 service-store +
                // client-store + service-assembler——此刻槽 1-5 全部占用
                // （本进程 + P3 尚未退出），内核 process_create 取首个 Exited
                // 槽 → 三进程确定性落入 slot 6/7/8 = well-known pid 6/7/8
                // （ST_PID/CS_PID/ASM_PID）；若在 D2 done 后才创建，槽 1/5 已
                // 被 PM/P3 让出会被复用，pid 身份漂移。三进程创建后阻塞等 go
                // （IPC-REG 在 D2 done 后发送），store 的 boot alloc 延后到 go
                // ——P1 的 D2 alloc 先占块 0（0x85600000，p1.S 硬编码校验），
                // D2 证据不回归。F1 起本进程不再退出（D43：唯一退出服务，
                // 常驻至终局）。
                putstr("[sos-services] service-pm: E2b/F1 pre-create — service-store + client-store + service-assembler (well-known pid 6/7/8, D36/D44)\n");
                precreate(STORE_HPA, ST_PID, "service-store");
                precreate(CLIENT_HPA, CS_PID, "client-store");
                precreate(ASM_HPA, ASM_PID, "service-assembler");
                putstr("[sos-services] D1 OK: process-create via real IPC + per-process Sv39 roots + elastic IPC growth + service lifecycle verified\n");
                putstr("[sos-services] service-pm: staying alive as exit service (D43) — serving create/exit requests until final cascade\n");
            }
            CMD_EXIT_REQUEST => handle_exit_request(sender),
            other => {
                putstr("[sos-services] service-pm: unknown command ");
                putdec(other as usize);
                putstr(" from pid ");
                putdec(sender);
                putstr(" — ignored\n");
            }
        }
    }
}

/// 预创建单个进程并校验 well-known pid（漂移即 PANIC spin——证据可见）。
fn precreate(hpa: usize, expect_pid: usize, name: &str) {
    let (err, pid) = syscall::process_create(hpa, MEGAPAGE, IMAGE_VA);
    putstr("[sos-services] service-pm: process_create(");
    putstr(name);
    putstr(", HPA ");
    puthex(hpa);
    putstr(") -> pid ");
    putdec(pid);
    putstr(", err ");
    putdec(err as usize);
    putstr("\n");
    if err != Error::Success || pid != expect_pid {
        putstr("[sos-services] service-pm: PANIC: pre-create mismatch (");
        putstr(name);
        putstr("), spin\n");
        loop {}
    }
}

/// 命令 3：退出请求（D43）。流程：注销条目 → 依赖者撤出（等 ack）→
/// MM 回收区块 → 批准（请求方内核 exit 为末步）。IPC-REG 的请求触发
/// pm 自身清理 + 终局自退级联。
fn handle_exit_request(sender: usize) {
    putstr("[sos-services] service-pm: exit protocol pid ");
    putdec(sender);
    putstr(": request received\n");

    // ① 通知 IPC-REG 注销其条目（返回依赖者表）
    let (entry_count, dep_count, deps) = dereg_entries(sender);
    putstr("[sos-services] service-pm: exit protocol pid ");
    putdec(sender);
    putstr(": registry dereg — ");
    putdec(entry_count);
    putstr(" entries, ");
    putdec(dep_count);
    putstr(" dependents\n");

    // ② 依赖者撤出（D40①：依赖者先撤、提供者后回收；阻塞等 ack 保证日志顺序）
    for i in 0..dep_count {
        notify_withdraw(sender, deps[i]);
    }

    // ③ 通知 MM 回收其区块
    let blocks = reclaim_blocks(sender);
    putstr("[sos-services] service-pm: exit protocol pid ");
    putdec(sender);
    putstr(": MM reclaim - ");
    putdec(blocks);
    putstr(" blocks freed\n");

    // ④ IPC-REG 退出 = 终局级联：pm 自身清理（IP 仍存活可服务注销）
    if sender == IP_PID {
        self_cleanup();
    }

    // ⑤ 批准——请求方内核 exit = pm 流程末步
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_EXIT_REQUEST;
    reply.payload[4..8].copy_from_slice(&(Error::Success as u32).to_le_bytes());
    let send_err = syscall::ipc_send(sender, reply);
    putstr("[sos-services] service-pm: exit protocol pid ");
    putdec(sender);
    putstr(": exit granted (kernel exit follows), reply err ");
    putdec(send_err as usize);
    putstr("\n");

    if sender == IP_PID {
        putstr("[sos-services] service-pm: all services exited via pm protocol — final self-exit (D43)\n");
        syscall::process_exit();
    }
}

/// pm 自身清理（IP 终局级联内）：注销 "PM  " 条目（IP 仍存活）、依赖者
/// 撤出（期望无）、MM 已退出 → 区块回收跳过。
fn self_cleanup() {
    let (entry_count, dep_count, deps) = dereg_entries(PM_PID);
    putstr("[sos-services] service-pm: self cleanup — registry entry 'PM  ' deregistered (");
    putdec(entry_count);
    putstr(" entries, ");
    putdec(dep_count);
    putstr(" dependents)\n");
    for i in 0..dep_count {
        notify_withdraw(PM_PID, deps[i]);
    }
    let blocks = reclaim_blocks(PM_PID);
    putstr("[sos-services] service-pm: self cleanup — MM reclaim (");
    putdec(blocks);
    putstr(" blocks; MM already exited = skip)\n");
}

/// 通知依赖者撤出并阻塞等 ack（依赖者已死 → 记日志跳过，不阻塞）。
fn notify_withdraw(provider: usize, dep: usize) {
    let notify = unsafe { &mut *REPLY.0.get() };
    *notify = Message::new();
    notify.payload[0..4].copy_from_slice(&MAGIC_WITHDRAW.to_le_bytes());
    notify.payload[4..8].copy_from_slice(&(provider as u32).to_le_bytes());
    let send_err = syscall::ipc_send(dep, notify);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: dependent ");
        putdec(dep);
        putstr(" already exited — withdraw skipped\n");
        return;
    }
    putstr("[sos-services] service-pm: exit protocol pid ");
    putdec(provider);
    putstr(": dependent ");
    putdec(dep);
    putstr(" withdraw notified\n");
    let ack = wait_msg(is_withdraw_ack);
    putstr("[sos-services] service-pm: exit protocol pid ");
    putdec(provider);
    putstr(": dependent ");
    putdec(dep);
    putstr(" withdrawn (ack, magic ");
    puthex(u32::from_le_bytes([ack.payload[0], ack.payload[1], ack.payload[2], ack.payload[3]]) as usize);
    putstr(")\n");
}

/// 注销 pid 全部条目（IPC-REG roundtrip）→ (条目数, 依赖者表)。
fn dereg_entries(pid: usize) -> (usize, usize, [usize; 4]) {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_DEREG_PROC;
    req.payload[4..12].copy_from_slice(&(pid as u64).to_le_bytes());
    let send_err = syscall::ipc_send(IP_PID, req);
    if send_err != Error::Success {
        // IPC-REG 已死（正常路径不可达：IP 是最后退出的服务；防御性诊断）
        putstr("[sos-services] service-pm: registry dereg send failed err ");
        putdec(send_err as usize);
        putstr(" — treating as 0 entries/0 dependents\n");
        return (0, 0, [0; 4]);
    }
    let reply = wait_msg(is_dereg_reply);
    let entry_count = u32::from_le_bytes([
        reply.payload[8], reply.payload[9], reply.payload[10], reply.payload[11],
    ]) as usize;
    let dep_count = u32::from_le_bytes([
        reply.payload[12], reply.payload[13], reply.payload[14], reply.payload[15],
    ]) as usize;
    let mut deps = [0usize; 4];
    for (i, dep) in deps.iter_mut().enumerate() {
        let off = 16 + i * 4;
        *dep = u32::from_le_bytes([
            reply.payload[off], reply.payload[off + 1], reply.payload[off + 2], reply.payload[off + 3],
        ]) as usize;
    }
    (entry_count, dep_count.min(4), deps)
}

/// 通知 MM 回收 pid 名下全部区块 → 回收块数（MM 已死 → 0 + 日志）。
fn reclaim_blocks(pid: usize) -> usize {
    let req = unsafe { &mut *REPLY.0.get() };
    *req = Message::new();
    req.payload[0] = CMD_RECLAIM;
    req.payload[4..12].copy_from_slice(&(pid as u64).to_le_bytes());
    let send_err = syscall::ipc_send(MM_PID, req);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: MM reclaim send failed err ");
        putdec(send_err as usize);
        putstr(" (MM exited) — skip, 0 blocks\n");
        return 0;
    }
    let reply = wait_msg(is_reclaim_reply);
    u64::from_le_bytes([
        reply.payload[8], reply.payload[9], reply.payload[10], reply.payload[11],
        reply.payload[12], reply.payload[13], reply.payload[14], reply.payload[15],
    ]) as usize
}

/// 命令 1：创建进程（协议布局见 lib.rs protocol 与 p1.S 注释互指）。
fn handle_create(sender: usize, req: &Message) {
    let size = u32::from_le_bytes([req.payload[4], req.payload[5], req.payload[6], req.payload[7]]) as usize;
    let hpa = u64::from_le_bytes([
        req.payload[8], req.payload[9], req.payload[10], req.payload[11],
        req.payload[12], req.payload[13], req.payload[14], req.payload[15],
    ]) as usize;
    let va = u64::from_le_bytes([
        req.payload[16], req.payload[17], req.payload[18], req.payload[19],
        req.payload[20], req.payload[21], req.payload[22], req.payload[23],
    ]) as usize;
    putstr("[sos-services] service-pm: create request from pid ");
    putdec(sender);
    putstr(" (image ");
    puthex(hpa);
    putstr(", size ");
    putdec(size);
    putstr(", VA ");
    puthex(va);
    putstr(")\n");

    let (err, pid) = syscall::process_create(hpa, size, va);
    putstr("[sos-services] service-pm: process_create -> err ");
    putdec(err as usize);
    putstr(", pid ");
    putdec(pid);
    putstr("\n");

    // 负向验证（Tier 3 第 7 项）：非法 VA 的 process_create → 结构化错误；
    // 非法 pid 的 map_block → InvalidPid（内核侧打印证据行）。
    let (err2, _) = syscall::process_create(hpa, size, 0x4010_0000);
    putstr("[sos-services] service-pm: negative process_create (VA 0x40100000, unaligned) -> err ");
    putdec(err2 as usize);
    putstr(" (InvalidArg expected)\n");
    let err3 = syscall::map_block(999, va, hpa, 0x7);
    putstr("[sos-services] service-pm: negative map_block (pid 999) -> err ");
    putdec(err3 as usize);
    putstr(" (InvalidPid expected)\n");

    // 回复：payload[0]=命令回显、[4..8]=Error、[8..16]=pid
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_CREATE;
    reply.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&(pid as u64).to_le_bytes());
    let send_err = syscall::ipc_send(sender, reply);
    if send_err != Error::Success {
        putstr("[sos-services] service-pm: reply send failed err ");
        putdec(send_err as usize);
        putstr("\n");
    }
}

/// 主循环取消息：pending 先于 recv（退出流程暂存的消息按序回流）。
fn next_msg() -> Message {
    match pop_pending() {
        Some(m) => m,
        None => recv_msg(),
    }
}

/// 阻塞 recv 一条消息。
fn recv_msg() -> Message {
    let msg = unsafe { &mut *RECV.0.get() };
    let err = syscall::ipc_recv(msg);
    if err != Error::Success {
        putstr("[sos-services] service-pm: recv error ");
        putdec(err as usize);
        putstr(" — continue\n");
    }
    *msg
}

/// 等待预期消息；非预期消息暂存 pending（退出流程的 reply 与并发请求
/// 交错防护——单 hart 顺序执行下消息不丢、顺序不乱）。
fn wait_msg(pred: fn(&Message) -> bool) -> Message {
    loop {
        let msg = recv_msg();
        if pred(&msg) {
            return msg;
        }
        putstr("[sos-services] service-pm: unexpected message stashed during exit flow (payload[0]=");
        putdec(msg.payload[0] as usize);
        putstr(", sender pid ");
        putdec(msg.sender as usize);
        putstr(")\n");
        if !stash(&msg) {
            putstr("[sos-services] service-pm: PANIC: pending overflow, spin\n");
            loop {}
        }
    }
}

fn is_dereg_reply(msg: &Message) -> bool {
    msg.payload[0] == CMD_DEREG_PROC
}

fn is_reclaim_reply(msg: &Message) -> bool {
    msg.payload[0] == CMD_RECLAIM
}

fn is_withdraw_ack(msg: &Message) -> bool {
    msg.payload[0..4] == MAGIC_WITHDRAW_ACK.to_le_bytes()
}

/// 暂存消息到 pending（FIFO 语义：count 游标）。
fn stash(msg: &Message) -> bool {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let count = *PENDING_COUNT.0.get();
        if count >= PENDING_MAX {
            return false;
        }
        (&mut *PENDING.0.get())[count] = *msg;
        *PENDING_COUNT.0.get() = count + 1;
    }
    true
}

/// 取走 pending 队首消息（FIFO）。
fn pop_pending() -> Option<Message> {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let count = *PENDING_COUNT.0.get();
        if count == 0 {
            return None;
        }
        let msg = (&*PENDING.0.get())[0];
        // 前移（FIFO：保留到达顺序）
        let pending = &mut *PENDING.0.get();
        for i in 0..count - 1 {
            pending[i] = pending[i + 1];
        }
        *PENDING_COUNT.0.get() = count - 1;
        Some(msg)
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[sos-services] service-pm PANIC: ");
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
