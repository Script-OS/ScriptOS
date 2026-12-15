//! `sos-kernel` —— ScriptOS 极简微内核（VS 模式）。
//!
//! 微内核回归“CPU & MMU Driver”本质，仅包含四项机制：
//! 1. **IPC**：定长消息投递、线程级阻塞/唤醒、弹性池扩容与调用方归因；
//! 2. **调度**：Process/Thread 解耦两级注意力 `vtime` 抢占调度 + Futex + 空闲让出（idle）；
//! 3. **分页**：每进程独立 Sv39 地址空间原语（分配策略在用户态 `service-mm`）；
//! 4. **中断与异常**：VS 定时器与外设中断、28 个正交原语系统调用与用户态异常死亡转换/缺页上调。

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::panic::PanicInfo;

mod console;
mod csr;
mod ipc;
mod mmu;
mod pipe;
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
    pipe::init();
    proc::init_idle(mmu::IDLE_GPA, mmu::USER_VBASE);

    // 自预重定位 4 KiB W^X 引导包（0x8520_1000）启动根服务 PM(1) 与 MM(2)，微内核零 ELF 解析器；
    // 其余常驻系统服务（ipc-reg/store/blk/vfs/assembler/net）与应用均由用户态 PM 按 4 KiB W^X PIE 装载并监督。
    let (pm, mm) = unsafe { bootstrap_root_services() };
    assert!(pm == 1 && mm == 2);
    proc::set_kernel_caps(
        pm,
        proc::KCAP_PROC | proc::KCAP_MAP | proc::KCAP_DEV_MAP | proc::KCAP_MINT_GRANT,
    );
    proc::set_kernel_caps(mm, proc::KCAP_MAP | proc::KCAP_MINT_GRANT);
    proc::print_boot_summary(2);

    csr::write_stvec(&raw const _kernel_trap as usize);
    // 使能 VS 级定时器中断（sie.STIE = bit 5）与 VS 级外部外设中断（sie.SEIE = bit 9）
    csr::write_sie(csr::read_sie() | (1 << 5) | (1 << 9));
    // 清理返回态 SPP=0（VU）、置 SPIE=1（sret 后开启用户态中断）
    let sstatus = (csr::read_sstatus() & !(1 << 8)) | (1 << 5);
    csr::write_sstatus(sstatus);

    proc::switch_to_tid(proc::main_tid_of(pm));
    trap::arm_next_slice();
    unsafe { _enter_user() }
}

unsafe fn bootstrap_proc(desc: &shared::boot_bundle::BootProcDesc, total_boot_pages: usize) -> usize {
    let entry_va = desc.entry_va as usize;
    let user_sp = desc.user_sp as usize;
    let page_count = desc.page_count as usize;
    assert!(
        page_count > 0 && page_count <= shared::boot_bundle::BOOT_MAX_PAGES,
        "invalid boot bundle page_count"
    );
    let pid = proc::create_process(0, 0, entry_va).expect("bootstrap create_process");
    for page in &desc.pages[..page_count] {
        let idx = page.gpa_page_idx as usize;
        assert!(
            idx >= 2 && idx < total_boot_pages,
            "boot bundle gpa_page_idx out of bounds"
        );
        let gpa = mmu::IDLE_GPA + idx * mmu::PAGE_SIZE;
        let err = mmu::map_page(pid, page.va as usize, gpa, page.perm as usize, false);
        assert!(err == shared::Error::Success, "bootstrap map_page failed");
    }
    let err = proc::start_process(pid, entry_va, user_sp);
    assert!(err == shared::Error::Success, "bootstrap start_process failed");
    pid
}

unsafe fn bootstrap_root_services() -> (usize, usize) {
    let hdr = &*(mmu::BOOT_BUNDLE_GPA as *const shared::boot_bundle::BootBundleHeader);
    assert!(
        hdr.magic == shared::boot_bundle::BOOT_BUNDLE_MAGIC,
        "invalid boot-services.bin magic"
    );
    let total_pages = hdr.total_boot_pages as usize;
    assert!(
        total_pages >= 4 && total_pages * mmu::PAGE_SIZE <= mmu::MEGAPAGE,
        "boot-services.bin total_boot_pages out of bounds"
    );
    let pm = bootstrap_proc(&hdr.pm, total_pages);
    let mm = bootstrap_proc(&hdr.mm, total_pages);
    (pm, mm)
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
