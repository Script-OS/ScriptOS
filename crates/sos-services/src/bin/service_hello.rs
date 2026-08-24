//! service-hello —— Task J 包启动验证的 hello app（D48）。
//!
//! 运行形态（D48「包内容 = 真实可执行平铺二进制，与 client-test 同构」）：
//! 普通 no_std 服务进程——entry.S + 统一链接 VA 0x40000000；映像由 QEMU
//! loader 装入共享包 cache 区 0x89800000（run.sh），assembler 在 J prep
//! 阶段经内核共享中间表 U=1 R 直读提交到 service-store（包内容 revision）；
//! `run hello` 时 launch 把内容 checkout 物化到空闲 MM 区块（RWX）并
//! process_create(VA 0x40000000)——「运行期从存储装载程序」路径（D46 打通）
//! 的包启动实例。
//!
//! 行为：打印 boot + HELLO → 走 pm 退出协议（exit_request → 批准 → 内核
//! exit）——退出回收证据在 pm 侧（exit protocol pid 5 序列 + 区块释放）。
//! 崩溃路径（非法指令等）由 F1b 死亡转换接管（crash app 验证同一 launch
//! 通道的崩溃语义，见 service-assembler j_prep 的 64 零字节内容）。

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::cell::UnsafeCell;
use core::panic::PanicInfo;

global_asm!(include_str!("../../entry.S"));

use shared::{Error, Message};
use sos_services::console::{putdec, putstr};
use sos_services::pm_protocol::PM_PID;
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::quiet;
use sos_services::syscall;

/// recv 缓冲（单 hart 顺序执行；UnsafeCell 承载运行期写入，理由同其它服务）。
struct RecvBuf(UnsafeCell<Message>);
/// SAFETY：单 hart 顺序执行（VU 进程无多核、无并发路径）。
unsafe impl Sync for RecvBuf {}
static RECV: RecvBuf = RecvBuf(UnsafeCell::new(Message::new()));

/// 服务入口（entry.S 清 bss 后调用；不返回）。
/// Task N1（2026-08-16）：协议步骤行（boot / exit requested / exit_request
/// sent / exit granted）包 `if !quiet()` gate——NORMAL 下 `run hello` 全程
/// = 命令回显 + HELLO 输出 + 提示符三行（run.sh 三行断言）；HELLO 输出
/// 是应用输出，不得 gate。
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] service-hello: boot at VA 0x40000000 (J package app, launched from store checkout via assembler launch, D48)\n");
    }
    putstr("HELLO from package launch (D48)\n");
    if !quiet() {
        putstr("[sos-services] service-hello: exit requested via pm protocol (D43)\n");
    }

    let mut req = Message::new();
    req.payload[0] = CMD_EXIT_REQUEST;
    let send_err = syscall::ipc_send(PM_PID, &req);
    if !quiet() {
        putstr("[sos-services] service-hello: exit_request sent to service-pm (pid 1), err ");
        putdec(send_err as usize);
        putstr("\n");
    }

    loop {
        let msg = unsafe { &mut *RECV.0.get() };
        let err = syscall::ipc_recv(msg);
        // 批准判别含 sender==pm（防御性加固：编号空间与服务命令正交）。
        if err == Error::Success
            && msg.sender as usize == PM_PID
            && msg.payload[0] == CMD_EXIT_REQUEST
        {
            break;
        }
    }
    if !quiet() {
        putstr("[sos-services] service-hello: exit granted by service-pm — kernel exit (pm protocol final step)\n");
    }
    syscall::process_exit();
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[sos-services] service-hello PANIC: ");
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
