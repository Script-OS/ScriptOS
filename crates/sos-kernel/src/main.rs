//! `sos-kernel` —— ScriptOS 极简微内核（VS 模式）。
//!
//! 微内核回归“CPU & MMU Driver”本质，仅包含四项机制：
//! 1. **IPC**：定长消息投递、阻塞/唤醒、弹性池扩容与调用方归因；
//! 2. **调度**：本地时间片抢占轮转 + 空闲让出（idle）；
//! 3. **分页**：每进程独立 Sv39 地址空间原语（分配策略在用户态 `service-mm`）；
//! 4. **中断与异常**：VS 定时器中断、12 个最小原语系统调用与用户态异常死亡转换/观察通知。

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::panic::PanicInfo;

mod console;
mod csr;
mod ipc;
mod mmu;
mod proc;
mod trap;

use console::{halt, log_both_dec, log_both_str};

global_asm!(include_str!("entry.S"));

extern "C" {
    static _kernel_trap: u8;
    fn _enter_user() -> !;
    static _idle_user_start: u8;
    static _idle_user_end: u8;
}

#[no_mangle]
pub extern "C" fn rust_main(_hartid: usize, _opaque: usize) -> ! {
    // 在启用 VS Sv39 页表之前（Bare 模式），将 VU idle 桩写入 IDLE_GPA 帧起点。
    unsafe {
        let start = &raw const _idle_user_start;
        let end = &raw const _idle_user_end;
        let len = end as usize - start as usize;
        core::ptr::write_bytes(mmu::IDLE_GPA as *mut u8, 0, 4096);
        core::ptr::copy_nonoverlapping(start, mmu::IDLE_GPA as *mut u8, len);
        core::arch::asm!("fence.i", options(nomem, nostack, preserves_flags));
    }

    mmu::init();
    proc::init();
    proc::init_idle(mmu::IDLE_GPA, mmu::USER_VBASE);

    // 启动三个基础微内核根服务：PM (pid 1)、MM (pid 2)、IPC-REG (pid 3)；
    // 其余系统服务与应用均由用户态 PM 与 Assembler 拉起。
    let pm = proc::create_process(mmu::PM_GPA, mmu::MEGAPAGE, mmu::USER_VBASE)
        .expect("bootstrap service-pm");
    let mm = proc::create_process(mmu::MM_GPA, mmu::MEGAPAGE, mmu::USER_VBASE)
        .expect("bootstrap service-mm");
    let ip = proc::create_process(mmu::IP_GPA, mmu::MEGAPAGE, mmu::USER_VBASE)
        .expect("bootstrap service-ipc-reg");
    assert!(pm == 1 && mm == 2 && ip == 3);
    proc::set_kernel_caps(
        pm,
        proc::KCAP_PROC | proc::KCAP_MAP | proc::KCAP_DEV_MAP | proc::KCAP_MINT_GRANT,
    );
    proc::set_kernel_caps(mm, proc::KCAP_MAP | proc::KCAP_MINT_GRANT);
    proc::set_kernel_caps(ip, proc::KCAP_MINT_GRANT);
    proc::print_boot_summary(3);

    csr::write_stvec(&raw const _kernel_trap as usize);
    // 使能 VS 级定时器中断（sie.STIE = bit 5）
    csr::write_sie(csr::read_sie() | (1 << 5));
    // 清理返回态 SPP=0（VU）、置 SPIE=1（sret 后开启用户态中断）
    let sstatus = (csr::read_sstatus() & !(1 << 8)) | (1 << 5);
    csr::write_sstatus(sstatus);

    proc::switch_to(pm);
    trap::arm_next_slice();
    unsafe { _enter_user() }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    log_both_str("\n[sos-kernel] PANIC: ");
    if let Some(loc) = info.location() {
        log_both_str(loc.file());
        log_both_str(":");
        log_both_dec(loc.line() as usize);
    } else {
        log_both_str("unknown");
    }
    log_both_str("\n");
    halt();
}
