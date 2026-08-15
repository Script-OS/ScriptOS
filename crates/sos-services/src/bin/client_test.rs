//! client-test —— P3 客户端测试进程（Task D1）。
//!
//! VU 用户态进程：由 service-pm 经内核原语 process_create 创建（镜像 HPA
//! 0x86E00000，QEMU loader 装入；VA 0x40000000 统一链接），运行在**自己的
//! 独立 Sv39 根**下（E5 落地证据：内核在创建时打印新根 satp，与 P1/PM/P2
//! 互异；VU 无法读 satp——S 级 CSR 会触发 illegal-instruction）。
//!
//! 行为：打印标识 → 发一条消息给 P1（payload 魔数 0xD1D1D1D1）→
//! spin+yield 循环跨几片 → **F1（D43）退出协议迁移**：exit_request →
//! pm 流程（无条目/无依赖/无区块 → 批准）→ 发 bye（魔数 0xE6D3B7E5；
//! D2 场景用——P1 以它为「P3 即将退出」信号）→ **J4（D50，池 88 适配）**：
//! bye 后**不再立即 exit**——阻塞等 IPC-REG 的 MAGIC_P3_EXIT_GO（D2 done
//! 信号）后才 process_exit。本进程在 D2 E6 洪水期间保持存活（其 4 个
//! IPC 池槽被占用），使池 88 下洪水动力学与 84 池世界逐字一致（88 − 64
//! 驻留 = 24 空闲，与 84 − 60 = 24 逐槽一致，见 proc.rs IPC_POOL_TOTAL
//! 注释）。pm 批准已先行（watch 已清）→ 本进程最终 exit 不产生死亡记录
//! （F1b exactly-once 计数不回归）。

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::panic::PanicInfo;

global_asm!(include_str!("../../entry.S"));

use shared::{Error, Message};
use sos_services::console::{putdec, putstr};
use sos_services::pm_protocol::PM_PID;
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::reg_protocol::MAGIC_P3_EXIT_GO;
use sos_services::syscall;

/// P1 的 pid（proc.rs 槽 0）。
const P1_PID: usize = 0;
/// IPC-REG 的 well-known pid（J4 退出信号来源）。
const IP_PID: u32 = 3;
/// 发给 P1 的消息魔数（P1 侧 lwu 校验，p1.S 互指）。
const MAGIC_HELLO: u32 = 0xD1D1_D1D1;
/// bye 魔数（D2：P3 退出信号，P1 侧 lwu 校验，p1.S 互指）。
const MAGIC_BYE: u32 = 0xE6D3_B7E5;

/// recv 缓冲（等 pm 批准用）。
struct RecvBuf(core::cell::UnsafeCell<Message>);
/// SAFETY：单 hart 顺序执行（VU 进程无并发路径）。
unsafe impl Sync for RecvBuf {}
static RECV: RecvBuf = RecvBuf(core::cell::UnsafeCell::new(Message::new()));

/// 服务入口（entry.S 清 bss 后调用；不返回）。
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    putstr("[sos-services] client-test (P3): running in VU at VA 0x40000000 (independent Sv39 root mapped by service-pm)\n");

    let mut msg = Message::new();
    msg.payload[0..4].copy_from_slice(&MAGIC_HELLO.to_le_bytes());
    let err = syscall::ipc_send(P1_PID, &msg);
    putstr("[sos-services] client-test: hello sent to P1, err ");
    putdec(err as usize);
    putstr(" (Success expected)\n");

    // yield + 跨片 spin（与 P1/P2 相同的空转段手法：真实时间片轮转证据）
    for round in 0..3 {
        putstr("[sos-services] client-test: yield round ");
        putdec(round + 1);
        putstr("/3\n");
        spin(5_000_000);
        syscall::yield_now();
    }
    // F1（D43）：先走 pm 退出协议（本进程无条目/依赖/区块——流程为
    // 空步批准），批准后才发 bye——bye 后立即 exit 的池槽归还保证不变
    // （p1.S 的 D2 预扩容以 P3 已退为池余量前提）。
    let mut req = Message::new();
    req.payload[0] = CMD_EXIT_REQUEST;
    let req_err = syscall::ipc_send(PM_PID, &req);
    putstr("[sos-services] client-test: exit_request sent to service-pm (D43), err ");
    putdec(req_err as usize);
    putstr("\n");
    loop {
        let reply = unsafe { &mut *RECV.0.get() };
        let err = syscall::ipc_recv(reply);
        if err != Error::Success {
            continue;
        }
        // 批准判别含 sender==pm（防御性加固）。
        if reply.sender as usize == PM_PID && reply.payload[0] == CMD_EXIT_REQUEST {
            break;
        }
    }
    putstr("[sos-services] client-test: exit granted by service-pm — bye then kernel exit (pm protocol final step)\n");
    // D2：bye（退出信号，见模块头注释）——P1 的 D2 步骤 0 等待本信号；
    // **J4（D50，池 88 适配）**：bye 后不再立即 exit——阻塞等 IPC-REG 的
    // MAGIC_P3_EXIT_GO（D2 done 后发送）。本进程在 E6 洪水期间存活（4 池
    // 槽占用），池 88 下洪水动力学与 84 池世界逐字一致；pm 批准已先行
    // （watch 已清），最终 exit 无死亡记录（F1b 计数不回归）。
    let mut bye = Message::new();
    bye.payload[0..4].copy_from_slice(&MAGIC_BYE.to_le_bytes());
    let bye_err = syscall::ipc_send(P1_PID, &bye);
    putstr("[sos-services] client-test: bye sent to P1, err ");
    putdec(bye_err as usize);
    putstr("\n");
    loop {
        let reply = unsafe { &mut *RECV.0.get() };
        let err = syscall::ipc_recv(reply);
        if err != Error::Success {
            continue;
        }
        // volatile：内核在 ecall 期间写入（跨 ecall O2 误调度纪律）。
        let sender = unsafe { core::ptr::read_volatile(&reply.sender as *const u32) };
        let magic = unsafe { core::ptr::read_volatile(reply.payload.as_ptr() as *const u32) };
        if sender == IP_PID && magic == MAGIC_P3_EXIT_GO {
            break;
        }
    }
    putstr("[sos-services] client-test: exit go received from IPC-REG (D2 done, J4 pool-88 adaptation), calling process_exit\n");
    syscall::process_exit();
}

/// 空转（空 asm 防止被优化消除；跨时间片的空转段，同 p1.S/p2.S 手法）。
fn spin(n: usize) {
    for _ in 0..n {
        unsafe {
            core::arch::asm!("", options(nomem, nostack));
        }
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[sos-services] client-test PANIC: ");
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
