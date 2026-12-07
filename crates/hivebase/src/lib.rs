//! `hivebase` —— HiveBase-H（RISC-V H 扩展虚拟化资源底座）。
//!
//! 职责：
//! - 物理 RAM 发现（DTB）与 2MiB 帧/区域配额管理；
//! - G 阶段（`hgatp` Sv39x4）地址隔离、跨 Workspace 只读包缓存共享与越界故障遏制；
//! - Workspace 生命周期（create / destroy / restart / switch / grow / shrink / quota）；
//! - 多核（SMP）初始化与前台优先的多 Workspace 时间片轮转。

#![no_std]
#![cfg_attr(not(target_arch = "riscv64"), allow(dead_code))]

mod alloc;
mod channel;
pub mod console;
mod context;
#[cfg(target_arch = "riscv64")]
mod csr;
mod frames;
mod lifecycle;
mod mmu;
mod mp;
mod ram;
mod rpc;
mod sched;
mod trap;
mod workspace;

#[cfg(target_arch = "riscv64")]
use console::{halt, putstr};
use context::GuestState;

#[cfg(target_arch = "riscv64")]
const HVIP_VSTIP_BIT: usize = 1 << 6;

pub fn claim_init_hart(hartid: usize) -> bool {
    mp::claim_init_hart(hartid)
}

pub fn panic_try_own(hartid: usize) -> bool {
    console::panic_try_own(hartid)
}

pub fn putstr_emergency(s: &str) {
    console::putstr_emergency(s);
}

pub fn putdec_emergency(n: usize) {
    console::putdec_emergency(n);
}

pub fn this_hart() -> usize {
    context::this_hart()
}

#[cfg(target_arch = "riscv64")]
pub fn start_secondary(hartid: usize) -> ! {
    mp::start_secondary(hartid);
}

#[cfg(target_arch = "riscv64")]
pub fn start_with_dtb(dtb: usize) -> ! {
    putstr("[hivebase] init HS hypervisor substrate\n");
    trap::configure_traps();
    console::uart_enable_fifo();

    ram::discover(dtb);
    alloc::init();
    frames::init();
    alloc::pt_slab_init();
    context::init_idle_ctxs();
    mp::bringup_secondary();
    if !rpc::serve_boot_ping() {
        putstr("[hivebase] PANIC: secondary hart RPC handshake timed out\n");
        halt();
    }

    let ws_a = lifecycle::create_workspace_a("ws-a").expect("workspace A must be created");
    workspace::register(0, ws_a);
    workspace::mark_interactive(0);

    unsafe {
        run_rotation(ws_a);
    }

    mp::halt_secondaries();
    putstr("[hivebase] system shutdown (SBI SRST)\n");
    let _ = sbi_rt::system_reset(sbi_rt::Shutdown, sbi_rt::NoReason);
    halt();
}

#[cfg(target_arch = "riscv64")]
unsafe fn run_rotation(initial_handle: usize) {
    let mut current = initial_handle;
    sched::mark_running(current, sched::this_hart_id());

    loop {
        rpc::poll();
        let code = {
            let ctx = lifecycle::ctx_mut(current).expect("active guest ctx must exist");
            trap::run_guest(ctx)
        };

        match code {
            trap::TRAP_ROT_SET_TIMER => {
                reprogram_host_timer();
                if let Some(next) = sched::rotate_to_next(current) {
                    current = next;
                }
            }
            trap::TRAP_ROT_STIP => {
                let now = csr::read_time() as u64;
                let raw = workspace::snapshot();
                for (id, h) in raw.iter().copied().enumerate() {
                    if h == usize::MAX || !workspace::sched_on_init_hart(id) {
                        continue;
                    }
                    if let Some(c) = lifecycle::ctx_mut(h) {
                        if c.state.is_live() && now >= c.timer_deadline {
                            c.saved_hvip = HVIP_VSTIP_BIT;
                            c.timer_deadline = u64::MAX;
                        }
                    }
                }
                reprogram_host_timer();
                if let Some(next) = sched::rotate_to_next(current) {
                    current = next;
                }
            }
            trap::TRAP_ROT_SRST => {
                close_out_all();
                break;
            }
            _ => {
                // 当前 Guest 已终止（Dead/Done）：摘除其定时器并切往下一存活 Guest；若无存活 Guest 则关机退出。
                if let Some(c) = lifecycle::ctx_mut(current) {
                    c.timer_deadline = u64::MAX;
                    c.saved_hvip = 0;
                }
                reprogram_host_timer();
                match sched::rotate_to_next(current) {
                    Some(next) => current = next,
                    None => break,
                }
            }
        }
    }
}

#[cfg(target_arch = "riscv64")]
fn reprogram_host_timer() {
    let mut min_deadline = u64::MAX;
    let raw = workspace::snapshot();
    for (id, h) in raw.iter().copied().enumerate() {
        if h == usize::MAX || !workspace::sched_on_init_hart(id) {
            continue;
        }
        if let Some(c) = lifecycle::ctx(h) {
            if c.state.is_live() && c.timer_deadline < min_deadline {
                min_deadline = c.timer_deadline;
            }
        }
    }
    let _ = sbi_rt::set_timer(min_deadline);
}

fn close_out_all() {
    for h in workspace::snapshot() {
        if h == usize::MAX {
            continue;
        }
        if let Some(c) = unsafe { lifecycle::ctx_mut(h) } {
            if c.state.is_live() {
                c.state = GuestState::Done;
            }
            c.timer_deadline = u64::MAX;
            c.saved_hvip = 0;
        }
    }
}
