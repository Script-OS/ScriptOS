//! service-ipc-reg —— IPC 管理服务（Task D2，well-known pid 3，D34）。
//!
//! VU 用户态进程：独立 Sv39 根（E5）、VA 0x40000000 统一链接、镜像由 QEMU
//! loader 装配期装入 GPA 0x8F800000（A 恒等 HPA；B 映到 0x8FC00000），内核 boot 时经 process_create
//! 原语创建（slot 3）。
//!
//! 职责（D34，注册表在服务层——可见性语义的最小面）：
//! - 名字注册表：16 条（D2 为 8；F1 增量扩展——D42 条目类型 + E12 依赖边
//!   需要更多容量），4 字节名字标签 →（owner pid, kind）。
//! - register(name, pid)：进程 provider（kind=PROC、owner=pid）。重名覆盖；
//!   表满 NoFreeSlot。进程经 pm 退出协议死亡时条目自动注销（dereg-proc）。
//! - register-asm(name)：装配器条目 provider（kind=ASM_ENTRY、owner=发送方）。
//!   库绑定随装配图条目存活：装配器撤包/L-Raise 回滚经 dereg-asm 显式注销；
//!   装配器进程死亡时随 owner 自动注销（dereg-proc）。
//! - lookup(name)：命中回 pid + kind（Error::Success）；未注册回
//!   Error::NotFound（结构化可见性语义，禁止空结果吞没）。
//! - dereg-proc(pid)：注销该 pid 名下全部条目 + 从其余条目依赖表剔除该 pid，
//!   回复注销条目数与依赖者表（pm 退出流程步 ①，D43）。
//! - bind-dep(name, dep)：记录运行时依赖边（E12 系统级命中——装配器把
//!   d 键 → 进程 provider 的解析记成 committed view；provider 死亡时
//!   依赖者获 pm 的 withdraw 通知，D40①）。
//! - done：客户端 D2 校验完成 → 打印 D2 OK → **E2b 编排**（D36）：
//!   service-store 与 client-store 已由 service-pm 在 D1 done 时预创建
//!   （well-known pid 6/7——彼时槽 1/5 仍占用，避免内核槽复用导致身份漂移），
//!   本进程发 go 启动两者 → 等待 store 的 E2b bye。**F1 起收到 bye 不再
//!   退出**（D43）：发 go 启动 service-assembler（pid 8）→ 继续服务——
//!   本进程保持存活是内核 D2 终局条件的自然门闩（shutdown 条件含
//!   「IPC-REG 已退出」，本进程在 F1 完成后才经 pm 协议退出）。
//! - F1 terminal（装配器终局信号）：shutdown MM（等 ack）→ 本进程走 pm
//!   退出协议（exit_request → 批准 → 内核 exit）。**等待批准期间继续服务
//!   dereg-proc**（pm 终局级联会注销 "PM  " 条目，本进程彼时尚未退出）。

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::cell::UnsafeCell;
use core::panic::PanicInfo;

global_asm!(include_str!("../../entry.S"));

use shared::{Error, Message};
use sos_services::console::{putdec, puthex, putstr};
use sos_services::mm_protocol::CMD_SHUTDOWN;
use sos_services::pm_protocol::PM_PID;
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::quiet;
use sos_services::reg_protocol::MAGIC_P3_EXIT_GO;
use sos_services::reg_protocol::{
    CMD_BIND_DEP, CMD_DEREG_ASM, CMD_DEREG_PROC, CMD_DONE, CMD_LOOKUP, CMD_REGISTER,
    CMD_REGISTER_ASM, DEP_MAX, KIND_ASM_ENTRY, KIND_PROC,
};
use sos_services::store_protocol::{
    ASM_PID, CMD_GO, CS_PID, MAGIC_BYE_E2B, MAGIC_F1_TERMINAL, MAGIC_GO, MAGIC_GO_F1,
    MAGIC_STORE_READY, ST_PID,
};
use sos_services::syscall;

/// MM 的 well-known pid。
const MM_PID: usize = 2;
/// 注册表容量（D2 8 条 → F1 16 条，D42 增量扩展）。
const REG_CAP: usize = 16;

/// 注册表条目（F1：owner + kind + 依赖者表，D42）。
#[derive(Clone, Copy)]
struct Entry {
    name: u32,
    owner: u32,
    kind: u32,
    used: bool,
    deps: [u32; DEP_MAX],
    dep_count: u32,
}

const EMPTY_ENTRY: Entry = Entry {
    name: 0,
    owner: 0,
    kind: 0,
    used: false,
    deps: [0; DEP_MAX],
    dep_count: 0,
};

/// 名字注册表（16 条；单 hart 顺序执行）。
struct Regs(UnsafeCell<[Entry; REG_CAP]>);
/// SAFETY：单 hart 顺序执行（VU 进程无多核、无并发路径）。
unsafe impl Sync for Regs {}
static REGS: Regs = Regs(UnsafeCell::new([EMPTY_ENTRY; REG_CAP]));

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
    putstr("[sos-services] service-ipc-reg: boot at VA 0x40000000 (pid 3, well-known IPC registry; own Sv39 root), 16 name slots (proc/asm-entry types, D42)\n");
    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        let err = syscall::ipc_recv(msg);
        if err != Error::Success {
            putstr("[sos-services] service-ipc-reg: recv error ");
            putdec(err as usize);
            putstr(" — continue\n");
            continue;
        }
        // Task K（NORMAL）：store 的 ready 信号（MAGIC_STORE_READY）在
        // NORMAL 下落入主循环（无 E2b 编排等待窗口）——识别并忽略，防
        // payload[0]=2 与 CMD_LOOKUP 撞车造成 IP↔store 无限 ping-pong
        // （协议语义零改动；VERIFY 下 ready 由 e2b_orchestrate 等待循环
        // 消费，本分支不可达）。
        if msg.payload[0..4] == MAGIC_STORE_READY.to_le_bytes() {
            if !quiet() {
                putstr("[sos-services] service-ipc-reg: store ready received (NORMAL mode) — service loop continues\n");
            }
            continue;
        }
        // E2b bye（store 完成后发送）在任何命令匹配之前检查：payload[0..4]
        // 是魔数而非单字节命令，避免落入 unknown 分支。F1 起不再退出——
        // 转 F1 阶段（go 装配器）并继续服务（D43）。
        if msg.payload[0..4] == MAGIC_BYE_E2B.to_le_bytes() {
            putstr("[sos-services] service-ipc-reg: E2b bye received from service-store — F1 phase begins (assembler go), staying alive as registry (D43)\n");
            f1_orchestrate();
            continue;
        }
        // F1 terminal（装配器终局信号）：shutdown MM → 本进程走 pm 退出协议。
        if msg.payload[0..4] == MAGIC_F1_TERMINAL.to_le_bytes() {
            if !quiet() {
                putstr("[sos-services] service-ipc-reg: F1 terminal received from assembler — final shutdown sequence (D43)\n");
            }
            final_shutdown();
        }
        match msg.payload[0] {
            CMD_REGISTER => handle_register(msg),
            CMD_LOOKUP => handle_lookup(msg),
            CMD_DONE => {
                putstr("[sos-services] D2 OK: MM alloc/map/free/reuse + IPC-REG register/lookup/NotFound + threshold pre-expand + E6 reclaim verified\n");
                e2b_orchestrate();
            }
            CMD_REGISTER_ASM => handle_register_asm(msg),
            CMD_DEREG_ASM => handle_dereg_asm(msg),
            CMD_DEREG_PROC => handle_dereg_proc(msg),
            CMD_BIND_DEP => handle_bind_dep(msg),
            other => {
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
/// **J4（D50，池 88 适配）**：先向 client-test（P3，pid 5）发退出信号
/// （MAGIC_P3_EXIT_GO）——P3 在 E6 洪水期间保持存活使池 88 下洪水动力学
/// 与 84 池世界逐字一致（其 bye 已先行、pm 批准已先行）；P3 收到后立即
/// process_exit（watch 已清 → 无死亡记录，F1b 计数不回归）。
fn e2b_orchestrate() {
    putstr("[sos-services] service-ipc-reg: E2b orchestration — go to service-store (pid 6) then client-store (pid 7)\n");
    // J4（D50）：P3 退出信号（D2 done）——P3 的 bye 已在洪水前发送、pm
    // 批准已先行，本信号只放行其内核 exit（洪水期间 P3 存活 = 池 88 的
    // E6 动力学与 84 池逐字一致的基座）。
    let mut p3_go = Message::new();
    p3_go.payload[0..4].copy_from_slice(&MAGIC_P3_EXIT_GO.to_le_bytes());
    let p3_err = syscall::ipc_send(5, &p3_go);
    putstr("[sos-services] service-ipc-reg: P3 exit signal sent (D2 done, J4 pool-88 adaptation), err ");
    putdec(p3_err as usize);
    putstr("\n");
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
        if err == Error::Success && msg.payload[0..4] == MAGIC_STORE_READY.to_le_bytes() {
            putstr(
                "[sos-services] service-ipc-reg: store ready received, releasing client-store\n",
            );
            break;
        }
    }
    let send_err = syscall::ipc_send(CS_PID, &go);
    putstr("[sos-services] service-ipc-reg: go signal sent to client-store (pid 7), err ");
    putdec(send_err as usize);
    putstr(" — waiting for E2b bye\n");
}

/// F1 编排（D43/D44）：E2b bye 后启动 service-assembler（pid 8，已由 pm
/// 预创建）。装配器自驱场景（图/包提交 → 装配 → 增量 → 撤包 → L-Raise →
/// E12 → 收敛 → F1 OK → 退出级联）。
fn f1_orchestrate() {
    let mut go = Message::new();
    go.payload[0..4].copy_from_slice(&MAGIC_GO_F1.to_le_bytes());
    let send_err = syscall::ipc_send(ASM_PID, &go);
    putstr("[sos-services] service-ipc-reg: F1 orchestration — go signal sent to service-assembler (pid 8), err ");
    putdec(send_err as usize);
    putstr("\n");
}

/// F1 终局：shutdown MM（等 ack）→ 本进程 exit_request → 等批准 → 内核 exit。
/// 批准等待期间继续服务 dereg-proc（pm 终局级联注销 "PM  " 条目时本进程
/// 仍存活，见模块头注释）。
fn final_shutdown() -> ! {
    let mut req = Message::new();
    req.payload[0] = CMD_SHUTDOWN;
    let send_err = syscall::ipc_send(MM_PID, &req);
    if !quiet() {
        putstr("[sos-services] service-ipc-reg: shutdown sent to service-mm (pid 2), err ");
        putdec(send_err as usize);
        putstr("\n");
    }
    // 等 MM 的 ack（MM 回 ack 后自行走 pm 退出协议）。ack 判别必须含
    // sender==MM：CMD_SHUTDOWN(6) 与 CMD_DEREG_PROC(6) 编号相同，pm 的
    // 注销请求与本 ack 同 payload[0]（实测死锁修正 2026-08-14）；非 ack
    // 消息按命令分发（pm 退出流程的 dereg-proc 可能先于 ack 到达）。
    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        let err = syscall::ipc_recv(msg);
        if err != Error::Success {
            continue;
        }
        if msg.sender as usize == MM_PID && msg.payload[0] == CMD_SHUTDOWN {
            break;
        }
        // 非 ack：按命令分发（注销请求等继续服务）
        match msg.payload[0] {
            CMD_REGISTER => handle_register(msg),
            CMD_LOOKUP => handle_lookup(msg),
            CMD_REGISTER_ASM => handle_register_asm(msg),
            CMD_DEREG_ASM => handle_dereg_asm(msg),
            CMD_DEREG_PROC => handle_dereg_proc(msg),
            CMD_BIND_DEP => handle_bind_dep(msg),
            other => {
                if !quiet() {
                    putstr("[sos-services] service-ipc-reg: command ");
                    putdec(other as usize);
                    putstr(" during shutdown wait — ignored\n");
                }
            }
        }
    }
    if !quiet() {
        putstr("[sos-services] service-ipc-reg: service-mm shutdown ack received — requesting own exit via pm protocol (D43)\n");
    }
    let mut req = Message::new();
    req.payload[0] = CMD_EXIT_REQUEST;
    let send_err = syscall::ipc_send(PM_PID, &req);
    if !quiet() {
        putstr("[sos-services] service-ipc-reg: exit_request sent to service-pm (pid 1), err ");
        putdec(send_err as usize);
        putstr("\n");
    }
    wait_exit_approval()
}

/// 等 pm 批准并退出；期间继续服务命令（pm 终局级联会注销 "PM  " 条目）。
fn wait_exit_approval() -> ! {
    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        let err = syscall::ipc_recv(msg);
        if err != Error::Success {
            putstr("[sos-services] service-ipc-reg: recv error ");
            putdec(err as usize);
            putstr(" — continue\n");
            continue;
        }
        // 批准判别含 sender==pm：CMD_EXIT_REQUEST(3) 与 CMD_DONE(3) 同值
        // （防御性加固，与 final_shutdown 的 ack 判别同因）。
        if msg.sender as usize == PM_PID && msg.payload[0] == CMD_EXIT_REQUEST {
            if !quiet() {
                putstr("[sos-services] service-ipc-reg: exit granted by service-pm — kernel exit (pm protocol final step)\n");
            }
            syscall::process_exit();
        }
        // 批准前继续服务（D43：本进程是注销流程的服务端）
        match msg.payload[0] {
            CMD_REGISTER => handle_register(msg),
            CMD_LOOKUP => handle_lookup(msg),
            CMD_REGISTER_ASM => handle_register_asm(msg),
            CMD_DEREG_ASM => handle_dereg_asm(msg),
            CMD_DEREG_PROC => handle_dereg_proc(msg),
            CMD_BIND_DEP => handle_bind_dep(msg),
            other => {
                if !quiet() {
                    putstr("[sos-services] service-ipc-reg: command ");
                    putdec(other as usize);
                    putstr(" during exit wait — ignored\n");
                }
            }
        }
    }
}

/// 命令 1：register（payload[4..8]=名字、[8..12]=pid）。进程 provider；
/// 重名覆盖。D2 语义不变（D42 仅加 kind/owner 字段）。
fn handle_register(msg: &Message) {
    let name = u32::from_le_bytes([
        msg.payload[4],
        msg.payload[5],
        msg.payload[6],
        msg.payload[7],
    ]);
    let pid = u32::from_le_bytes([
        msg.payload[8],
        msg.payload[9],
        msg.payload[10],
        msg.payload[11],
    ]);
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let regs = &mut *REGS.0.get();
        for e in regs.iter_mut() {
            if e.used && e.name == name {
                e.owner = pid;
                e.kind = KIND_PROC;
                e.dep_count = 0;
                if !quiet() {
                    putstr("[sos-services] service-ipc-reg: register name=");
                    puthex(name as usize);
                    putstr(" -> pid ");
                    putdec(pid as usize);
                    putstr(" (process provider, overwrite)\n");
                }
                reply(CMD_REGISTER, Error::Success, 0, 0);
                return;
            }
        }
        for e in regs.iter_mut() {
            if !e.used {
                e.name = name;
                e.owner = pid;
                e.kind = KIND_PROC;
                e.used = true;
                e.dep_count = 0;
                if !quiet() {
                    putstr("[sos-services] service-ipc-reg: register name=");
                    puthex(name as usize);
                    putstr(" -> pid ");
                    putdec(pid as usize);
                    putstr(" (process provider)\n");
                }
                reply(CMD_REGISTER, Error::Success, 0, 0);
                return;
            }
        }
    }
    putstr("[sos-services] service-ipc-reg: register table full = NoFreeSlot\n");
    reply(CMD_REGISTER, Error::NoFreeSlot, 0, 0);
}

/// 命令 4：register-asm（payload[4..8]=名字）。装配器条目 provider
/// （owner=发送方=装配器，库绑定随装配图条目存活）。
fn handle_register_asm(msg: &Message) {
    let name = u32::from_le_bytes([
        msg.payload[4],
        msg.payload[5],
        msg.payload[6],
        msg.payload[7],
    ]);
    let owner = msg.sender;
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let regs = &mut *REGS.0.get();
        for e in regs.iter_mut() {
            if e.used && e.name == name {
                e.owner = owner;
                e.kind = KIND_ASM_ENTRY;
                e.dep_count = 0;
                putstr("[sos-services] service-ipc-reg: register asm-entry name=");
                puthex(name as usize);
                putstr(" -> owner pid ");
                putdec(owner as usize);
                putstr(" (library binding, overwrite)\n");
                reply(CMD_REGISTER_ASM, Error::Success, 0, 0);
                return;
            }
        }
        for e in regs.iter_mut() {
            if !e.used {
                e.name = name;
                e.owner = owner;
                e.kind = KIND_ASM_ENTRY;
                e.used = true;
                e.dep_count = 0;
                putstr("[sos-services] service-ipc-reg: register asm-entry name=");
                puthex(name as usize);
                putstr(" -> owner pid ");
                putdec(owner as usize);
                putstr(" (library binding)\n");
                reply(CMD_REGISTER_ASM, Error::Success, 0, 0);
                return;
            }
        }
    }
    putstr("[sos-services] service-ipc-reg: register table full = NoFreeSlot\n");
    reply(CMD_REGISTER_ASM, Error::NoFreeSlot, 0, 0);
}

/// 命令 5：dereg-asm（payload[4..8]=名字）。装配器撤包/L-Raise 回滚的
/// 显式注销。
fn handle_dereg_asm(msg: &Message) {
    let name = u32::from_le_bytes([
        msg.payload[4],
        msg.payload[5],
        msg.payload[6],
        msg.payload[7],
    ]);
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let regs = &mut *REGS.0.get();
        for e in regs.iter_mut() {
            if e.used && e.name == name && e.kind == KIND_ASM_ENTRY {
                e.used = false;
                e.dep_count = 0;
                putstr("[sos-services] service-ipc-reg: dereg asm-entry name=");
                puthex(name as usize);
                putstr(" (owner pid ");
                putdec(e.owner as usize);
                putstr(")\n");
                reply(CMD_DEREG_ASM, Error::Success, 0, 0);
                return;
            }
        }
    }
    putstr("[sos-services] service-ipc-reg: dereg asm-entry name=");
    puthex(name as usize);
    putstr(" -> NotFound\n");
    reply(CMD_DEREG_ASM, Error::NotFound, 0, 0);
}

/// 命令 6：dereg-proc（payload[4..12]=pid）。注销该 pid 名下全部条目 +
/// 从其余条目依赖表剔除该 pid；回复注销条目数与依赖者表（pm 退出流程
/// 步 ①）。依赖者表上限 DEP_MAX（POC 场景 1 个依赖者；超限按协议截断）。
fn handle_dereg_proc(msg: &Message) {
    let pid = u32::from_le_bytes([
        msg.payload[4],
        msg.payload[5],
        msg.payload[6],
        msg.payload[7],
    ]);
    let mut entry_count = 0usize;
    let mut deps = [0u32; DEP_MAX];
    let mut dep_count = 0usize;
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let regs = &mut *REGS.0.get();
        // ① 注销该 pid 名下条目并收集依赖者
        for e in regs.iter_mut() {
            if e.used && e.owner == pid {
                if !quiet() {
                    putstr("[sos-services] service-ipc-reg: dereg proc ");
                    putdec(pid as usize);
                    putstr(": entry ");
                    puthex(e.name as usize);
                    putstr(" (kind ");
                    putdec(e.kind as usize);
                    putstr(") removed\n");
                }
                for i in 0..e.dep_count as usize {
                    let dep = e.deps[i];
                    if !deps[..dep_count].contains(&dep) && dep_count < DEP_MAX {
                        deps[dep_count] = dep;
                        dep_count += 1;
                    }
                }
                *e = EMPTY_ENTRY;
                entry_count += 1;
            }
        }
        // ② 从其余条目依赖表剔除该 pid（其死亡使其依赖边失效）
        for e in regs.iter_mut() {
            if e.used {
                let mut w = 0usize;
                for r in 0..e.dep_count as usize {
                    if e.deps[r] != pid {
                        e.deps[w] = e.deps[r];
                        w += 1;
                    }
                }
                e.dep_count = w as u32;
            }
        }
    }
    if !quiet() {
        putstr("[sos-services] service-ipc-reg: dereg proc ");
        putdec(pid as usize);
        putstr(": ");
        putdec(entry_count);
        putstr(" entries removed, ");
        putdec(dep_count);
        putstr(" dependents\n");
    }
    let reply = unsafe { &mut *REPLY.0.get() };
    *reply = Message::new();
    reply.payload[0] = CMD_DEREG_PROC;
    reply.payload[4..8].copy_from_slice(&(Error::Success as u32).to_le_bytes());
    reply.payload[8..12].copy_from_slice(&(entry_count as u32).to_le_bytes());
    reply.payload[12..16].copy_from_slice(&(dep_count as u32).to_le_bytes());
    for (i, dep) in deps.iter().enumerate() {
        let off = 16 + i * 4;
        reply.payload[off..off + 4].copy_from_slice(&dep.to_le_bytes());
    }
    send_reply(CMD_DEREG_PROC);
}

/// 命令 7：bind-dep（payload[4..8]=名字、[8..12]=依赖者 pid）。E12 系统级
/// 命中时装配器记录的运行时依赖边（committed view）。
fn handle_bind_dep(msg: &Message) {
    let name = u32::from_le_bytes([
        msg.payload[4],
        msg.payload[5],
        msg.payload[6],
        msg.payload[7],
    ]);
    let dep = u32::from_le_bytes([
        msg.payload[8],
        msg.payload[9],
        msg.payload[10],
        msg.payload[11],
    ]);
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let regs = &mut *REGS.0.get();
        for e in regs.iter_mut() {
            if e.used && e.name == name {
                for i in 0..e.dep_count as usize {
                    if e.deps[i] == dep {
                        putstr("[sos-services] service-ipc-reg: bind_dep name=");
                        puthex(name as usize);
                        putstr(" dep=pid ");
                        putdec(dep as usize);
                        putstr(" (already bound)\n");
                        reply(CMD_BIND_DEP, Error::Success, 0, 0);
                        return;
                    }
                }
                if e.dep_count as usize >= DEP_MAX {
                    putstr("[sos-services] service-ipc-reg: bind_dep table full = NoFreeSlot\n");
                    reply(CMD_BIND_DEP, Error::NoFreeSlot, 0, 0);
                    return;
                }
                e.deps[e.dep_count as usize] = dep;
                e.dep_count += 1;
                putstr("[sos-services] service-ipc-reg: bind_dep name=");
                puthex(name as usize);
                putstr(" dep=pid ");
                putdec(dep as usize);
                putstr(" (runtime dependency edge)\n");
                reply(CMD_BIND_DEP, Error::Success, 0, 0);
                return;
            }
        }
    }
    putstr("[sos-services] service-ipc-reg: bind_dep name=");
    puthex(name as usize);
    putstr(" -> NotFound\n");
    reply(CMD_BIND_DEP, Error::NotFound, 0, 0);
}

/// 命令 2：lookup（payload[4..8]=名字）。命中回 pid + kind；未注册回 NotFound。
fn handle_lookup(msg: &Message) {
    let name = u32::from_le_bytes([
        msg.payload[4],
        msg.payload[5],
        msg.payload[6],
        msg.payload[7],
    ]);
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let regs = &*REGS.0.get();
        for e in regs.iter() {
            if e.used && e.name == name {
                putstr("[sos-services] service-ipc-reg: lookup name=");
                puthex(name as usize);
                putstr(" -> pid ");
                putdec(e.owner as usize);
                putstr(" (hit, kind ");
                putdec(e.kind as usize);
                putstr(")\n");
                reply(
                    CMD_LOOKUP,
                    Error::Success,
                    e.owner as usize,
                    e.kind as usize,
                );
                return;
            }
        }
    }
    putstr("[sos-services] service-ipc-reg: lookup name=");
    puthex(name as usize);
    putstr(" -> NotFound (visibility semantics)\n");
    reply(CMD_LOOKUP, Error::NotFound, 0, 0);
}

/// 回复：payload[0]=命令回显、[4..8]=Error、[8..16]=pid、[16..20]=kind
/// （kind 为 F1 追加；D2 客户端只读 pid 不受影响）。
fn reply(cmd: u8, err: Error, pid: usize, kind: usize) {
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
    reply.payload[16..20].copy_from_slice(&(kind as u32).to_le_bytes());
    let send_err = syscall::ipc_send(sender, reply);
    if send_err != Error::Success {
        putstr("[sos-services] service-ipc-reg: reply send failed err ");
        putdec(send_err as usize);
        putstr("\n");
    }
}

/// dereg-proc 的专用回复（载荷 = 条目数/依赖者数/依赖者表，见 reg_protocol）。
fn send_reply(_cmd: u8) {
    let sender = {
        // SAFETY：单 hart 顺序执行。
        let msg = unsafe { &*RECV.0.get() };
        msg.sender as usize
    };
    let send_err = syscall::ipc_send(sender, unsafe { &*REPLY.0.get() });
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
