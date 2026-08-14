//! service-ipc-reg —— IPC 管理服务（Task D2，well-known pid 3，D34）。
//!
//! VU 用户态进程：独立 Sv39 根（E5）、VA 0x40000000 统一链接、镜像由 QEMU
//! loader 装配期装入 HPA 0x85400000（run.sh），内核 boot 时经 process_create
//! 原语创建（slot 3）。
//!
//! 职责（D34，注册表在服务层——可见性语义的最小面）：
//! - 名字注册表：8 条，4 字节名字标签 → pid。
//! - register(name, pid)：注册（重名覆盖；表满 NoFreeSlot）。
//! - lookup(name)：命中回 pid（Error::Success + pid）；未注册回
//!   Error::NotFound（结构化可见性语义，禁止空结果吞没）。
//! - done：客户端 D2 校验完成 → 打印 D2 OK → **E2b 编排**（D36）：
//!   service-store 与 client-store 已由 service-pm 在 D1 done 时预创建
//!   （well-known pid 6/7——彼时槽 1/5 仍占用，避免内核槽复用导致身份漂移），
//!   本进程发 go 启动两者 → 等待 store 的 E2b bye → process_exit（内核终局
//!   SRST shutdown）。本进程保持存活是 D2 终局条件的自然门闩：内核 shutdown
//!   条件含「IPC-REG 已退出」，本进程在 E2b 完成后才退出 → D2 后不提前关机。

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::cell::UnsafeCell;
use core::panic::PanicInfo;

global_asm!(include_str!("../../entry.S"));

use shared::{Error, Message};
use sos_services::console::{putdec, puthex, putstr};
use sos_services::reg_protocol::{CMD_DONE, CMD_LOOKUP, CMD_REGISTER};
use sos_services::store_protocol::{CMD_GO, CS_PID, MAGIC_BYE_E2B, MAGIC_GO, MAGIC_STORE_READY, ST_PID};
use sos_services::syscall;

/// 注册表条目。
#[derive(Clone, Copy)]
struct Entry {
    name: u32,
    pid: u32,
    used: bool,
}

const EMPTY_ENTRY: Entry = Entry { name: 0, pid: 0, used: false };

/// 名字注册表（8 条；单 hart 顺序执行）。
struct Regs(UnsafeCell<[Entry; 8]>);
/// SAFETY：单 hart 顺序执行（VU 进程无多核、无并发路径）。
unsafe impl Sync for Regs {}
static REGS: Regs = Regs(UnsafeCell::new([EMPTY_ENTRY; 8]));

/// recv 缓冲。
struct RecvBuf(UnsafeCell<Message>);
/// SAFETY：同 Regs。
unsafe impl Sync for RecvBuf {}
static RECV: RecvBuf = RecvBuf(UnsafeCell::new(Message::new()));

/// 回复缓冲。
struct ReplyBuf(UnsafeCell<Message>);
/// SAFETY：同 Regs。
unsafe impl Sync for ReplyBuf {}
static REPLY: ReplyBuf = ReplyBuf(UnsafeCell::new(Message::new()));

/// 服务入口（entry.S 清 bss 后调用；不返回）。
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    putstr("[sos-services] service-ipc-reg: boot at VA 0x40000000 (pid 3, well-known IPC registry; own Sv39 root), 8 name slots\n");
    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        let err = syscall::ipc_recv(msg);
        if err != Error::Success {
            putstr("[sos-services] service-ipc-reg: recv error ");
            putdec(err as usize);
            putstr(" — continue\n");
            continue;
        }
        // E2b bye（store 完成后发送）在任何命令匹配之前检查：payload[0..4]
        // 是魔数而非单字节命令，避免落入 unknown 分支。
        if msg.payload[0..4] == MAGIC_BYE_E2B.to_le_bytes() {
            putstr("[sos-services] service-ipc-reg: E2b bye received from service-store — orchestration complete, exiting (kernel final SRST shutdown)\n");
            syscall::process_exit();
        }
        match msg.payload[0] {
            CMD_REGISTER => handle_register(msg),
            CMD_LOOKUP => handle_lookup(msg),
            CMD_DONE => {
                putstr("[sos-services] D2 OK: MM alloc/map/free/reuse + IPC-REG register/lookup/NotFound + threshold pre-expand + E6 reclaim verified\n");
                e2b_orchestrate();
            }            other => {
                putstr("[sos-services] service-ipc-reg: unknown command ");
                putdec(other as usize);
                putstr(" — ignored\n");
            }
        }
    }
}

/// E2b 编排（D36）：service-store 与 client-store 已由 service-pm 在 D1 done
/// 时预创建（slot 6/7 = well-known pid 6/7——slot 1/5 彼时仍被 PM/P3 占用，
/// 避免内核槽复用导致 pid 身份漂移）。本进程只做启动信号：向 store 发 go
/// （触发其 boot alloc，P1 的 D2 alloc 已先占块 0，D2 证据不回归）与
/// client-store 发 go（场景启动），然后 recv 阻塞等待 store 的 bye。
fn e2b_orchestrate() {
    putstr("[sos-services] service-ipc-reg: E2b orchestration — go to service-store (pid 6) then client-store (pid 7)\n");
    let mut go = Message::new();
    go.payload[0] = CMD_GO;
    go.payload[4..8].copy_from_slice(&MAGIC_GO.to_le_bytes());
    let send_err = syscall::ipc_send(ST_PID, &go);
    putstr("[sos-services] service-ipc-reg: go signal sent to service-store (pid 6), err ");
    putdec(send_err as usize);
    putstr("\n");
    // 就绪握手：等 store 完成 3 块 boot alloc 后再放行 client（防其 commit
    // 与 store 的 boot alloc 回复竞态，D36 实测修正）。
    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        let err = syscall::ipc_recv(msg);
        if err == Error::Success
            && msg.payload[0..4] == MAGIC_STORE_READY.to_le_bytes()
        {
            putstr("[sos-services] service-ipc-reg: store ready received, releasing client-store\n");
            break;
        }
    }
    let send_err = syscall::ipc_send(CS_PID, &go);
    putstr("[sos-services] service-ipc-reg: go signal sent to client-store (pid 7), err ");
    putdec(send_err as usize);
    putstr(" — waiting for E2b bye\n");
}

/// 命令 1：register（payload[4..8]=名字、[8..12]=pid）。重名覆盖。
fn handle_register(msg: &Message) {
    let name = u32::from_le_bytes([msg.payload[4], msg.payload[5], msg.payload[6], msg.payload[7]]);
    let pid = u32::from_le_bytes([msg.payload[8], msg.payload[9], msg.payload[10], msg.payload[11]]);
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let regs = &mut *REGS.0.get();
        for e in regs.iter_mut() {
            if e.used && e.name == name {
                e.pid = pid;
                putstr("[sos-services] service-ipc-reg: register name=");
                puthex(name as usize);
                putstr(" -> pid ");
                putdec(pid as usize);
                putstr(" (overwrite)\n");
                reply(CMD_REGISTER, Error::Success, 0);
                return;
            }
        }
        for e in regs.iter_mut() {
            if !e.used {
                e.name = name;
                e.pid = pid;
                e.used = true;
                putstr("[sos-services] service-ipc-reg: register name=");
                puthex(name as usize);
                putstr(" -> pid ");
                putdec(pid as usize);
                putstr("\n");
                reply(CMD_REGISTER, Error::Success, 0);
                return;
            }
        }
    }
    putstr("[sos-services] service-ipc-reg: register table full = NoFreeSlot\n");
    reply(CMD_REGISTER, Error::NoFreeSlot, 0);
}

/// 命令 2：lookup（payload[4..8]=名字）。命中回 pid；未注册回 NotFound。
fn handle_lookup(msg: &Message) {
    let name = u32::from_le_bytes([msg.payload[4], msg.payload[5], msg.payload[6], msg.payload[7]]);
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let regs = &*REGS.0.get();
        for e in regs.iter() {
            if e.used && e.name == name {
                putstr("[sos-services] service-ipc-reg: lookup name=");
                puthex(name as usize);
                putstr(" -> pid ");
                putdec(e.pid as usize);
                putstr(" (hit)\n");
                reply(CMD_LOOKUP, Error::Success, e.pid as usize);
                return;
            }
        }
    }
    putstr("[sos-services] service-ipc-reg: lookup name=");
    puthex(name as usize);
    putstr(" -> NotFound (visibility semantics)\n");
    reply(CMD_LOOKUP, Error::NotFound, 0);
}

/// 回复：payload[0]=命令回显、[4..8]=Error、[8..16]=pid（命中时有效）。
fn reply(cmd: u8, err: Error, pid: usize) {
    let sender = {
        // SAFETY：单 hart 顺序执行。
        let msg = unsafe { &*RECV.0.get() };
        msg.sender as usize
    };
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = cmd;
    reply.payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    reply.payload[8..16].copy_from_slice(&(pid as u64).to_le_bytes());
    let send_err = syscall::ipc_send(sender, reply);
    if send_err != Error::Success {
        putstr("[sos-services] service-ipc-reg: reply send failed err ");
        putdec(send_err as usize);
        putstr("\n");
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[sos-services] service-ipc-reg PANIC: ");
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
