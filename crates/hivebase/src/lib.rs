//! `hivebase` —— HiveBase-H（RISC-V H 扩展虚拟化资源底座）。
//!
//! 职责：
//! - 物理 RAM 发现（DTB）与 2MiB 帧/区域配额管理；
//! - G 阶段（`hgatp` Sv39x4）地址隔离、跨 Workspace 只读包缓存共享与越界故障遏制；
//! - Workspace 生命周期（create / destroy / restart / switch / grow / shrink / quota）；
//! - 全核对称无绑定多核（SMP）注意力加权 `vtime` 工作窃取调度、跨核 TLB 一致性与每核独立定时器。

#![no_std]
#![cfg_attr(not(target_arch = "riscv64"), allow(dead_code))]

mod alloc;
mod channel;
pub mod console;
mod context;
#[cfg(target_arch = "riscv64")]
mod csr;
pub mod fdt;
mod frames;
pub mod klog;
mod lifecycle;
mod mmu;
mod mp;
pub mod plic;
mod ram;
mod rpc;
mod sched;
mod trap;
mod vcon;
mod workspace;

#[cfg(target_arch = "riscv64")]
use core::sync::atomic::{AtomicBool, Ordering};

#[cfg(target_arch = "riscv64")]
use console::{halt, putstr};
use context::GuestContext;
#[cfg(target_arch = "riscv64")]
use context::GuestState;

pub(crate) const HVIP_VSTIP_BIT: usize = 1 << 6;
pub(crate) const HVIP_VSEIP_BIT: usize = 1 << 10;

#[cfg(target_arch = "riscv64")]
static SHUTDOWN_REQ: AtomicBool = AtomicBool::new(false);

pub(crate) fn shutdown_requested() -> bool {
    #[cfg(target_arch = "riscv64")]
    {
        SHUTDOWN_REQ.load(Ordering::Acquire)
    }
    #[cfg(not(target_arch = "riscv64"))]
    {
        false
    }
}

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
    fdt::discover(dtb);
    ram::discover(dtb);
    plic::init_global();
    plic::init_hart(mp::init_hart_id());
    console::enable_rx_irq();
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
    workspace::register_interactive(0, ws_a);
    mp::mark_boot_ready();

    run_hart_scheduler(mp::init_hart_id(), true);

    mp::halt_secondaries();
    for id in 0..workspace::WS_MAX {
        fdt::quiesce_ws_devices(id);
    }
    if workspace::poweroff_draining() {
        let (drained, target) = workspace::poweroff_counts();
        putstr("[hivebase] graceful poweroff: drained ");
        console::putdec(drained);
        putstr("/");
        console::putdec(target);
        putstr(" interactive workspace(s)\n");
    }
    putstr("[hivebase] system shutdown (SBI SRST)\n");
    let _ = sbi_rt::system_reset(sbi_rt::Shutdown, sbi_rt::NoReason);
    halt();
}

#[cfg(target_arch = "riscv64")]
fn has_live_interactive_guest() -> bool {
    mp::with_hs_lock(|| unsafe {
        for id in 0..workspace::WS_MAX {
            if !workspace::is_interactive(id) {
                continue;
            }
            let Some(h) = workspace::handle_of_locked(id) else {
                continue;
            };
            if lifecycle::ctx(h).is_some_and(|c| c.state.is_live()) {
                return true;
            }
        }
        false
    })
}

/// 统一全核对称无绑定 SMP 调度主循环（主核与所有副核 `0..online_harts()` 共用同一实现）：
/// - 每核通过全局 `HS_LOCK` 原子认领最小注意力 `vtime` 的 `Ready` Workspace（交互或计算均无核绑定）；
/// - 按 `min(ctx.timer_deadline, now + slice_ticks)` 编程本核独立 `stimecmp`；
/// - 跨核迁移或同核切换工作区时由 `trap::run_guest` 执行 `hfence.gvma + hfence.vvma`；
/// - 无立即可运行工作区时进入失醒免疫 HS `wfi` 休眠，维持极低空载 CPU 占用。
#[cfg(target_arch = "riscv64")]
pub(crate) fn run_hart_scheduler(hart_id: usize, is_init_hart: bool) {
    loop {
        // 先清 SSIP 再检查停机/RPC/就绪池，确保检查与 `hs_wfi_sleep` 之间到达的 IPI 绝不丢失唤醒。
        mp::clear_ssip();
        if is_init_hart {
            rpc::poll();
        }
        if mp::halt_requested() {
            if !is_init_hart {
                mp::park_secondary_forever();
            }
            break;
        }
        let loop_now = csr::read_time() as u64;
        workspace::maybe_preempt_poweroff_stragglers(loop_now);
        if workspace::poweroff_deadline_expired(loop_now)
            && !SHUTDOWN_REQ.swap(true, Ordering::AcqRel)
        {
            klog::alert_str("[hivebase] graceful poweroff drain timeout — forcing remaining guests\n");
            close_out_all();
            mp::kick_other_harts(hart_id);
        }
        if SHUTDOWN_REQ.load(Ordering::Acquire) {
            if is_init_hart {
                break;
            }
            mp::hs_wfi_sleep(None);
            continue;
        }
        if !is_init_hart && !mp::boot_ready() {
            mp::hs_wfi_sleep(None);
            continue;
        }
        if is_init_hart && !has_live_interactive_guest() {
            SHUTDOWN_REQ.store(true, Ordering::Release);
            close_out_all();
            mp::kick_other_harts(hart_id);
            break;
        }

        let now = csr::read_time() as u64;
        sched::inject_expired_timers(now);

        match sched::claim_next_guest(hart_id, now) {
            sched::ClaimResult::Run {
                ws_id,
                handle,
                slice_ticks,
                nr_waiting,
                next_deferred_deadline,
                need_tlb_flush,
                idle_harts_to_kick,
            } => {
                if idle_harts_to_kick != 0 {
                    mp::kick_mask(idle_harts_to_kick);
                }

                let entry_now = csr::read_time() as u64;
                let guest_deadline = unsafe {
                    if let Some(c) = lifecycle::ctx_mut(handle) {
                        if c.timer_deadline <= entry_now {
                            c.saved_hvip |= HVIP_VSTIP_BIT;
                            c.timer_deadline = u64::MAX;
                        }
                        if plic::has_pending_ws_irqs(ws_id) {
                            c.saved_hvip |= HVIP_VSEIP_BIT;
                        }
                        c.timer_deadline
                    } else {
                        u64::MAX
                    }
                };
                let target_deadline = sched::compute_target_timer_deadline(
                    entry_now,
                    guest_deadline,
                    slice_ticks,
                    nr_waiting,
                    next_deferred_deadline,
                );
                let _ = sbi_rt::set_timer(target_deadline);

                let code = unsafe {
                    let ctx = lifecycle::ctx_mut(handle).expect("claimed guest ctx must exist");
                    trap::run_guest(ctx, need_tlb_flush)
                };

                let _ = sbi_rt::set_timer(u64::MAX);
                let exit_now = csr::read_time() as u64;
                let exec_ticks = exit_now.saturating_sub(entry_now);

                match code {
                    trap::TRAP_ROT_SRST => {
                        fdt::quiesce_ws_devices(ws_id);
                        mp::with_hs_lock(|| unsafe {
                            workspace::on_guest_srst_locked(ws_id, handle);
                        });
                        sched::release_guest(ws_id, handle, hart_id, exec_ticks, false);
                        if !has_live_interactive_guest() {
                            SHUTDOWN_REQ.store(true, Ordering::Release);
                            close_out_all();
                            mp::kick_other_harts(hart_id);
                            if is_init_hart {
                                break;
                            }
                            mp::kick_hart(mp::init_hart_id());
                        }
                    }
                    trap::TRAP_ROT_SET_TIMER => {
                        if workspace::poweroff_draining() && !workspace::is_interactive(ws_id) {
                            mp::with_hs_lock(|| unsafe {
                                workspace::on_guest_srst_locked(ws_id, handle);
                            });
                            sched::release_guest(ws_id, handle, hart_id, exec_ticks, false);
                        } else {
                            sched::release_guest(ws_id, handle, hart_id, exec_ticks, true);
                        }
                    }
                    trap::TRAP_ROT_STIP => {
                        if is_init_hart {
                            let _ = plic::poll_and_dispatch(hart_id);
                        }
                        let fg = workspace::foreground();
                        if ws_id == fg || is_init_hart {
                            console::pump_uart_rx(fg);
                        }
                        if workspace::poweroff_draining() && !workspace::is_interactive(ws_id) {
                            mp::with_hs_lock(|| unsafe {
                                workspace::on_guest_srst_locked(ws_id, handle);
                            });
                        }
                        sched::release_guest(ws_id, handle, hart_id, exec_ticks, false);
                        let after = csr::read_time() as u64;
                        sched::inject_expired_timers(after);
                    }
                    _ => {
                        // 当前 Guest 已终止（Dead/Done）：静默外设、摘除定时器并归还槽位；若无存活交互工作区则唤醒 init hart 关机。
                        fdt::quiesce_ws_devices(ws_id);
                        mp::with_hs_lock(|| unsafe {
                            workspace::on_guest_srst_locked(ws_id, handle);
                        });
                        sched::release_guest(ws_id, handle, hart_id, exec_ticks, false);
                        if !has_live_interactive_guest() {
                            mp::kick_hart(mp::init_hart_id());
                        }
                    }
                }
            }
            sched::ClaimResult::Sleep { next_deadline } => {
                let clamped = match (next_deadline, workspace::poweroff_deadline()) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (None, Some(b)) => Some(b),
                    (other, None) => other,
                };
                mp::hs_wfi_sleep(clamped);
                if is_init_hart {
                    let _ = plic::poll_and_dispatch(hart_id);
                }
            }
        }
    }
}

/// 若 Guest 处于存活且未冻结状态、且其定时器截止时刻已到，注入挂起的 VS 定时器中断。
/// 冻结中的 Guest 绝不累积过期的 `HVIP_VSTIP`。
pub(crate) fn inject_expired_timer(c: &mut GuestContext, now: u64) -> bool {
    if c.state.is_live() && !c.frozen && now >= c.timer_deadline {
        c.saved_hvip |= HVIP_VSTIP_BIT;
        c.timer_deadline = u64::MAX;
        true
    } else {
        false
    }
}

/// 计算单条 Guest 上下文对宿主最小定时器截止时刻的贡献（跳过已终止或已冻结的 Guest）。
#[cfg(test)]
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
fn close_out_all() {
    mp::with_hs_lock(|| unsafe {
        for id in 0..workspace::WS_MAX {
            let Some(h) = workspace::handle_of_locked(id) else {
                continue;
            };
            if let Some(c) = lifecycle::ctx_mut(h) {
                if c.state.is_live() {
                    c.state = GuestState::Done;
                }
                c.timer_deadline = u64::MAX;
                c.saved_hvip = 0;
            }
        }
    });
}
