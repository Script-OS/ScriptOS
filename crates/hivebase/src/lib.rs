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
pub mod klog;
mod lifecycle;
mod mmu;
mod mp;
mod ram;
mod rpc;
mod sched;
mod trap;
mod vcon;
mod workspace;

#[cfg(target_arch = "riscv64")]
use console::{halt, putstr};
use context::{GuestContext, GuestState};

pub(crate) const HVIP_VSTIP_BIT: usize = 1 << 6;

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
    klog::boot_str("[hivebase] init HS hypervisor substrate\n");
    trap::configure_traps();
    console::uart_enable_fifo();

    ram::discover(dtb);
    alloc::init();
    frames::init();
    alloc::pt_slab_init();
    context::init_idle_ctxs();
    mp::bringup_secondary();
    if !rpc::serve_boot_ping() {
        klog::alert_str("[hivebase] PANIC: secondary hart RPC handshake timed out\n");
        halt();
    }
    mp::clear_ssip();
    lifecycle::snapshot_interactive_template();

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
fn has_live_init_guest() -> bool {
    let raw = workspace::snapshot();
    for (id, h) in raw.iter().copied().enumerate() {
        if h == usize::MAX || !workspace::sched_on_init_hart(id) {
            continue;
        }
        if lifecycle::ctx(h).is_some_and(|c| c.state.is_live()) {
            return true;
        }
    }
    false
}

/// 当主核交互工作区全部处于 `idle`/`frozen` 时，在 HS 态以 `wfi` 低功耗等待定时器或跨核 IPI/RPC 唤醒；
/// 若全部交互工作区均已终止则返回 `None` 触发有序关机。
#[cfg(target_arch = "riscv64")]
fn select_or_wait_init_guest(current: usize) -> Option<usize> {
    if let Some(next) = sched::rotate_to_next(current) {
        return Some(next);
    }
    if lifecycle::ctx(current).is_some_and(|c| sched::is_schedulable(&c)) {
        return Some(current);
    }
    loop {
        mp::clear_ssip();
        rpc::poll();
        if let Some(next) = sched::rotate_to_next(current) {
            return Some(next);
        }
        if lifecycle::ctx(current).is_some_and(|c| sched::is_schedulable(&c)) {
            return Some(current);
        }
        if !has_live_init_guest() {
            return None;
        }
        reprogram_host_timer();
        unsafe {
            core::arch::asm!(
                "csrc sstatus, {sie}",
                "wfi",
                sie = in(reg) 2usize,
                options(nomem, nostack)
            );
        }
        mp::clear_ssip();
        console::pump_uart_rx(workspace::foreground());
        let _ = console::take_hotkey_switched();
        let now = csr::read_time() as u64;
        inject_expired_timers(now);
    }
}

#[cfg(target_arch = "riscv64")]
unsafe fn run_rotation(initial_handle: usize) {
    let mut current = initial_handle;
    sched::mark_running(current, sched::this_hart_id());

    loop {
        rpc::poll();
        let code = {
            if let Some(ws_id) = workspace::ws_id_of_handle(current) {
                workspace::record_host_slice(ws_id, sched::this_hart_id() as usize);
            }
            let ctx = lifecycle::ctx_mut(current).expect("active guest ctx must exist");
            trap::run_guest(ctx)
        };

        match code {
            trap::TRAP_ROT_SET_TIMER => {
                reprogram_host_timer();
                match select_or_wait_init_guest(current) {
                    Some(next) => current = next,
                    None => break,
                }
            }
            trap::TRAP_ROT_STIP => {
                console::pump_uart_rx(workspace::foreground());
                let _ = console::take_hotkey_switched();
                let now = csr::read_time() as u64;
                inject_expired_timers(now);
                reprogram_host_timer();
                match select_or_wait_init_guest(current) {
                    Some(next) => current = next,
                    None => break,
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
                match select_or_wait_init_guest(current) {
                    Some(next) => current = next,
                    None => break,
                }
            }
        }
    }
}

/// 若 Guest 处于存活且未冻结状态、且其定时器截止时刻已到，注入挂起的 VS 定时器中断。
/// 冻结中的 Guest 绝不累积过期的 `HVIP_VSTIP`。
pub(crate) fn inject_expired_timer(c: &mut GuestContext, now: u64) -> bool {
    if c.state.is_live() && !c.frozen && now >= c.timer_deadline {
        c.saved_hvip = HVIP_VSTIP_BIT;
        c.timer_deadline = u64::MAX;
        true
    } else {
        false
    }
}

/// 计算单条 Guest 上下文对宿主最小定时器截止时刻的贡献（跳过已终止或已冻结的 Guest）。
#[inline]
pub(crate) fn consider_timer_deadline(min_deadline: &mut u64, c: &GuestContext) {
    if c.state.is_live() && !c.frozen && c.timer_deadline < *min_deadline {
        *min_deadline = c.timer_deadline;
    }
}

/// 纯函数：从一组 Guest 上下文计算下一宿主定时器截止时刻（冻结 Guest 贡献零时钟中断）。
#[cfg(test)]
pub(crate) fn compute_next_deadline<'a>(
    ctxs: impl IntoIterator<Item = &'a GuestContext>,
) -> u64 {
    let mut min_deadline = u64::MAX;
    for c in ctxs {
        consider_timer_deadline(&mut min_deadline, c);
    }
    min_deadline
}

#[cfg(target_arch = "riscv64")]
fn inject_expired_timers(now: u64) {
    let raw = workspace::snapshot();
    for (id, h) in raw.iter().copied().enumerate() {
        if h == usize::MAX || !workspace::sched_on_init_hart(id) {
            continue;
        }
        if let Some(c) = unsafe { lifecycle::ctx_mut(h) } {
            inject_expired_timer(c, now);
        }
    }
}

#[cfg(target_arch = "riscv64")]
pub(crate) fn reprogram_host_timer() {
    let mut min_deadline = u64::MAX;
    let raw = workspace::snapshot();
    for (id, h) in raw.iter().copied().enumerate() {
        if h == usize::MAX || !workspace::sched_on_init_hart(id) {
            continue;
        }
        if let Some(c) = lifecycle::ctx(h) {
            consider_timer_deadline(&mut min_deadline, &c);
        }
    }
    let _ = sbi_rt::set_timer(min_deadline);
}

#[cfg(not(target_arch = "riscv64"))]
pub(crate) fn reprogram_host_timer() {}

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
