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
//! - 命令 2（done，客户端校验完成）：打印 D1 OK → process_exit（内核 D1
//!   终局编排在 PM 退出 + P3 退出 + C1/C2 证据行齐备后 SRST shutdown）。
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
use sos_services::protocol::{CMD_CREATE, CMD_DONE};
use sos_services::store_protocol::{CLIENT_HPA, CS_PID, IMAGE_VA, MEGAPAGE, STORE_HPA, ST_PID};
use sos_services::syscall;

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

/// 服务入口（entry.S 清 bss 后调用；不返回）。
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    putstr("[sos-services] service-pm: boot at VA 0x40000000 (pid 1, well-known PM; own Sv39 root, satp printed kernel-side)\n");
    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        let err = syscall::ipc_recv(msg);
        if err != Error::Success {
            putstr("[sos-services] service-pm: recv error ");
            putdec(err as usize);
            putstr(" — continue\n");
            continue;
        }
        let sender = msg.sender as usize;
        match msg.payload[0] {
            CMD_CREATE => handle_create(sender, msg),
            CMD_DONE => {
                // E2b 预创建（D36）：本进程退出前创建 service-store + client-store
                // ——此刻槽 1-5 全部占用（本进程 + P3 尚未退出），内核 process_create
                // 取首个 Exited 槽 → 两进程确定性落入 slot 6/7 = well-known pid 6/7
                // （ST_PID/CS_PID）；若在 D2 done 后才创建，槽 1/5 已被 PM/P3 让出
                // 会被复用，pid 身份漂移。两进程创建后阻塞等 go（IPC-REG 在 D2
                // done 后发送），store 的 boot alloc 延后到 go——P1 的 D2 alloc
                // 先占块 0（0x85600000，p1.S 硬编码校验），D2 证据不回归。
                putstr("[sos-services] service-pm: E2b pre-create — service-store + client-store (well-known pid 6/7, D36)\n");
                let (err, st_pid) = syscall::process_create(STORE_HPA, MEGAPAGE, IMAGE_VA);
                putstr("[sos-services] service-pm: process_create(service-store, HPA ");
                puthex(STORE_HPA);
                putstr(") -> pid ");
                putdec(st_pid);
                putstr(", err ");
                putdec(err as usize);
                putstr("\n");
                if err != Error::Success || st_pid != ST_PID {
                    putstr("[sos-services] service-pm: PANIC: store pre-create mismatch, spin\n");
                    loop {}
                }
                let (err, cs_pid) = syscall::process_create(CLIENT_HPA, MEGAPAGE, IMAGE_VA);
                putstr("[sos-services] service-pm: process_create(client-store, HPA ");
                puthex(CLIENT_HPA);
                putstr(") -> pid ");
                putdec(cs_pid);
                putstr(", err ");
                putdec(err as usize);
                putstr("\n");
                if err != Error::Success || cs_pid != CS_PID {
                    putstr("[sos-services] service-pm: PANIC: client pre-create mismatch, spin\n");
                    loop {}
                }
                putstr("[sos-services] D1 OK: process-create via real IPC + per-process Sv39 roots + elastic IPC growth + service lifecycle verified\n");
                syscall::process_exit();
            }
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
