//! `sos-kernel` —— SoS 极简微内核（VS 模式 guest，Task C1+C2 + Task D1）。
//!
//! 运行形态（`docs/architecture/index.md` D29）：本内核是 hivebase 的 VS 级 guest
//! （G 阶段恒等映射，区域 0x85000000..0x87000000，镜像由 QEMU `-device loader`
//! 装配期装入）；用户进程为 VU 模式；内核自建 VS 级 Sv39 页表（内核页 U=0、
//! 进程页 U=1）。
//!
//! 时间片（D30）：SBI TIME set_timer（ecall → HS 转发 M）→ M 定时器 →
//! STIP → HS 注入 hvip.VSTIP → hideleg(bit6) → 内核 VS 定时器中断 → 轮转。
//!
//! 特权组件仅四样（IPC/调度/分页/中断）的最小面。
//! D1 扩展（D33/E5/E6，特权组件仍仅四样，只加原语）：
//! - 动态进程表 8 槽；每进程独立 Sv39 根（内核区共享 U=0、用户区独立 U=1）
//! - syscall 5-8：process_create / map_block / unmap_block / process_exit
//!   （2MiB 区块；分配策略在 MM 服务，D2）
//! - IPC 队列弹性扩容（初始 4，占满从内核池翻倍；池耗尽 QueueFull）
//! D2 扩展（D34）：well-known pid 2=service-mm、3=service-ipc-reg（boot
//! 创建）；IPC 阈值预扩容（count ≥ cap/2，日志 "pre-expanded"）与 E6
//! 归因统计（按 sender 计数，排空打印归因行）——仍不扩大特权组件。
//!
//! 不实现：文件/网络/驱动（一律用户态，非内核职责）、行为审计（D22，Task D）、
//! 区块分配策略与注册表（MM/IPC 服务，D2 服务层）。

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

use console::{halt, puthex, putstr};

// Formal ABI 数值只从 shared::kernel_abi 注入汇编；entry.S 的 `.equ` 不再
// 手抄第二份编号。当前 POC dispatcher 尚未激活这些入口，见 PLAN ABI-1。
global_asm!(
    include_str!("entry.S"),
    sos_kernel_abi_revision = const shared::kernel_abi::KERNEL_ABI_REVISION,
    sos_native_trap_abi = const shared::kernel_abi::SCRIPTOS_NATIVE_TRAP_ABI,
    sos_call_cap_invoke = const shared::kernel_abi::KernelCall::CapInvoke as u32,
    sos_call_wait_control = const shared::kernel_abi::KernelCall::WaitControl as u32,
    sos_call_current_execution = const shared::kernel_abi::KernelCall::CurrentExecution as u32,
    sos_handle_slot_bits = const shared::kernel_abi::RawHandle::SLOT_BITS,
    sos_handle_generation_bits = const shared::kernel_abi::RawHandle::GENERATION_BITS,
);
global_asm!(include_str!("p1.S"));
global_asm!(include_str!("p2.S"));
// S1（docs/roadmap/milestones/closed-world-cutover.md §15.1）：new-ABI 自测程序（'A' 模式装载；ClockEpoch 经
// proc::PRODUCTION_CLOCK_EPOCH 单一来源注入，不手抄第二份）。
global_asm!(
    include_str!("abi_probe.S"),
    sos_probe_clock_epoch = const crate::proc::PRODUCTION_CLOCK_EPOCH,
);

// 进程映像（PIC 汇编嵌入内核镜像，内核复制到用户 HPA；服务二进制由
// QEMU -device loader 装配期装入，不经此处复制）
extern "C" {
    static p1_start: u8;
    static p1_end: u8;
    static p2_start: u8;
    static p2_end: u8;
    static abi_probe_start: u8;
    static abi_probe_end: u8;
    static abi_probe_time: u8;
}

/// 内核入口（VS 模式，hivebase sret 进入；镜像已由 QEMU loader 装入）。
#[no_mangle]
pub extern "C" fn rust_main(_hartid: usize, _opaque: usize) -> ! {
    putstr("[sos-kernel] boot: VS-mode kernel @ 0x85000000 (D29), building Sv39 page tables\n");

    // 先复制进程映像到用户 HPA（此时 satp 尚未启用、内核处于 Bare 直写阶段；
    // 启用页表后用户页 U=1，内核无 SUM 权限写用户页会 store page fault）。
    // service-pm 与 client-test 镜像已由 QEMU -device loader 装入（run.sh）。
    //
    // S1（docs/roadmap/milestones/closed-world-cutover.md §15.1）：'A' = ABI 锚点模式--只装载 new-ABI 自测程序（旧
    // 路径哑载体：内核镜像内嵌 -> copy_image -> 旧 create_process 原语），
    // 不启动任何旧世界服务/演示进程；QEMU 由 harness 外部 timeout + pkill
    // 退出（S1-S6 纪律，POWER 完整形态留 S7）。
    if mmu::boot_mode_byte() == b'A' {
        unsafe {
            copy_image(
                mmu::ABI_PROBE_HPA,
                &raw const abi_probe_start,
                &raw const abi_probe_end,
            );
            // 探针进程无 time 视图 handle（空 handle table），内核在镜像内
            // 固定 slot 写入 boot 时刻 mtime 快照，供其构造绝对 deadline。
            let time_slot = (mmu::ABI_PROBE_HPA
                + (&raw const abi_probe_time as usize - &raw const abi_probe_start as usize))
                as *mut u64;
            core::ptr::write_volatile(time_slot, csr::rdtime() as u64);
        }
        putstr("[sos-kernel] ABI probe image copied to ");
        puthex(mmu::ABI_PROBE_HPA);
        putstr(" (native ABI v1, 'A' anchor mode)\n");
    } else {
        unsafe {
            copy_image(mmu::P1_HPA, &raw const p1_start, &raw const p1_end);
            copy_image(mmu::P2_HPA, &raw const p2_start, &raw const p2_end);
        }
        putstr("[sos-kernel] process images copied: P1 -> ");
        puthex(mmu::P1_HPA);
        putstr(" (VA ");
        puthex(mmu::P1_VBASE);
        putstr("), P2 -> ");
        puthex(mmu::P2_HPA);
        putstr(" (VA ");
        puthex(mmu::P2_VBASE);
        putstr(")\n");
    }

    mmu::init();
    proc::init();
    putstr("[sos-kernel] satp = ");
    puthex(csr::read_satp());
    putstr(" (Sv39 active: kernel U=0, user U=1)\n");

    // S1（docs/roadmap/milestones/closed-world-cutover.md §15.1）：'A' 模式只创建 new-ABI 自测进程（空 handle table，
    // ecall 进 formal dispatcher；D112 双 dispatcher 窗口的 QEMU 锚点）。
    if mmu::mode_abi() {
        proc::create_process_native(
            mmu::ABI_PROBE_HPA,
            image_len(&raw const abi_probe_start, &raw const abi_probe_end),
            mmu::ABI_PROBE_VBASE,
        )
        .expect("ABI probe must be created");
        putstr("[sos-kernel] scheduler: ABI probe (native ABI v1, slot 0) @ ");
        puthex(mmu::ABI_PROBE_VBASE);
        putstr(", entering via sret (kernel idle WFI after sleep-until)\n");
        trap::start_scheduler(); // 不返回
    }

    // 创建 P1（slot 0）、service-pm（slot 1 = well-known pid 1，D33）、
    // service-mm（slot 2 = well-known pid 2，D34）、service-ipc-reg
    // （slot 3 = well-known pid 3，D34）、P2（slot 4；D2 起 P2/P3 为
    // well-known 服务让位）。每进程独立 Sv39 根（E5 落地）；服务与 P2 的
    // HPA 镜像由 QEMU loader / 内核复制装配，创建路径与 process_create
    // 同一原语。
    proc::create_process(
        mmu::P1_HPA,
        image_len(&raw const p1_start, &raw const p1_end),
        mmu::P1_VBASE,
    )
    .expect("P1 must be created");
    proc::create_process(mmu::PM_HPA, mmu::MEGAPAGE, mmu::PM_VBASE)
        .expect("service-pm must be created");
    proc::create_process(mmu::MM_HPA, mmu::MEGAPAGE, mmu::MM_VBASE)
        .expect("service-mm must be created");
    proc::create_process(mmu::IP_HPA, mmu::MEGAPAGE, mmu::IP_VBASE)
        .expect("service-ipc-reg must be created");
    proc::create_process(
        mmu::P2_HPA,
        image_len(&raw const p2_start, &raw const p2_end),
        mmu::P2_VBASE,
    )
    .expect("P2 must be created");
    putstr("[sos-kernel] per-process Sv39 roots (E5): P1 satp ");
    puthex(mmu::proc_satp(proc::SLOT_P1));
    putstr(", PM satp ");
    puthex(mmu::proc_satp(proc::SLOT_PM));
    putstr(", MM satp ");
    puthex(mmu::proc_satp(proc::SLOT_MM));
    putstr(", IP satp ");
    puthex(mmu::proc_satp(proc::SLOT_IP));
    putstr(", P2 satp ");
    puthex(mmu::proc_satp(proc::SLOT_P2));
    putstr(" — distinct roots, kernel region shared (VU cannot read satp: S-level CSR)\n");

    trap::start_scheduler(); // 不返回（进程轮转至 D1 终局 SRST shutdown）
}

unsafe fn copy_image(dst: usize, start: *const u8, end: *const u8) {
    let len = end as usize - start as usize;
    let dst = dst as *mut u8;
    for i in 0..len {
        *dst.add(i) = *start.add(i);
    }
}

fn image_len(start: *const u8, end: *const u8) -> usize {
    end as usize - start as usize
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[sos-kernel] PANIC: ");
    if let Some(location) = info.location() {
        putstr(location.file());
        putstr(":");
        putstr(console::putdec_str(location.line() as usize));
    } else {
        putstr("unknown location");
    }
    putstr(" — halting\n");
    halt();
}
