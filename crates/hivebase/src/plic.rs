//! QEMU `virt` RISC-V PLIC 外部硬件中断驱动（UART0 RX IRQ 10 -> HS `SEIE` / `INTR_CAUSE_SEXT`）。
//!
//! 架构契约：
//! - PLIC MMIO 区域（`0x0C00_0000`）仅由 HS 物理地址空间（`satp == 0`）直接访问，
//!   在所有 Guest 的 G 阶段 `hgatp` 页表中完全未映射；
//! - 将 QEMU `virt` UART0（IRQ 10）定向路由到 `init_hart` 的 S/HS 上下文（`2 * hart + 1`），
//!   避免多核惊群争抢同一外部中断；
//! - 无论 `init_hart` 处于 `_enter_guest` 执行态还是 `hs_wfi_sleep(None)` 真无滴答休眠态，
//!   按键 / `Ctrl-C` / `Ctrl-]` 抵达后立即认领 IRQ 10、排空 16550a RX FIFO、唤醒前台工作区
//!   （原地注入 `HVIP_VSTIP` 或跨核 IPI 唤醒正在他核 VS `wfi` 休眠的前台工作区）并完成 IRQ 10。

use core::sync::atomic::{AtomicU64, Ordering};

#[cfg(any(target_arch = "riscv64", test))]
use crate::console::UartPumpReport;
#[cfg(any(target_arch = "riscv64", test))]
use crate::workspace::FgWakeOutcome;

/// QEMU `-M virt` 标准 RISC-V PLIC MMIO 物理基址。
pub const PLIC_BASE: usize = 0x0C00_0000;
/// QEMU `-M virt` 16550a UART0 外部中断号。
pub const UART0_IRQ: u32 = 10;

const PLIC_ENABLE_OFFSET: usize = 0x2000;
const PLIC_ENABLE_STRIDE: usize = 0x80;
const PLIC_CONTEXT_BASE_OFFSET: usize = 0x20_0000;
const PLIC_CONTEXT_STRIDE: usize = 0x1000;
const PLIC_CLAIM_OFFSET: usize = 0x0004;

/// 累计由 PLIC 真实硬件中断路径处理的 UART0 RX 中断次数。
static UART_IRQS: AtomicU64 = AtomicU64::new(0);

/// 单次 PLIC 外部中断分发的行为摘要。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExternalIrqOutcome {
    /// 本次外部中断是否经 `Ctrl-]` 热键真实切换了前台工作区。
    pub switched: bool,
    /// 前台工作区是否因本次 UART RX 输入被唤醒。
    pub fg_woken: bool,
    /// 本次调用是否实际认领并处理了至少 1 个非零 PLIC 中断。
    pub handled: bool,
}

/// 返回 QEMU `virt` 平台上指定 hart 的 S/HS 模式 PLIC 上下文编号（每核 M=2h、S/HS=2h+1）。
#[inline]
pub const fn s_context(hart_id: usize) -> usize {
    hart_id * 2 + 1
}

/// 返回中断源 `irq` 的 32 位优先级寄存器物理地址。
#[inline]
pub const fn priority_addr(irq: u32) -> usize {
    PLIC_BASE + (irq as usize) * 4
}

/// 返回 PLIC 上下文 `ctx` 针对中断源 `irq` 所在的 32 位使能字物理地址。
#[inline]
pub const fn enable_addr(ctx: usize, irq: u32) -> usize {
    PLIC_BASE + PLIC_ENABLE_OFFSET + ctx * PLIC_ENABLE_STRIDE + ((irq as usize) / 32) * 4
}

/// 返回中断源 `irq` 在其 32 位使能字中的位掩码。
#[inline]
pub const fn enable_bit(irq: u32) -> u32 {
    1u32 << (irq % 32)
}

/// 返回 PLIC 上下文 `ctx` 的 32 位优先级阈值寄存器物理地址。
#[inline]
pub const fn threshold_addr(ctx: usize) -> usize {
    PLIC_BASE + PLIC_CONTEXT_BASE_OFFSET + ctx * PLIC_CONTEXT_STRIDE
}

/// 返回 PLIC 上下文 `ctx` 的 32 位 Claim/Complete 寄存器物理地址。
#[inline]
pub const fn claim_addr(ctx: usize) -> usize {
    PLIC_BASE + PLIC_CONTEXT_BASE_OFFSET + ctx * PLIC_CONTEXT_STRIDE + PLIC_CLAIM_OFFSET
}

/// 读取累计已处理的真实硬件 UART0 PLIC 中断次数。
#[inline]
pub fn uart_irq_count() -> u64 {
    UART_IRQS.load(Ordering::Relaxed)
}

#[cfg(target_arch = "riscv64")]
#[inline]
pub fn set_priority(irq: u32, priority: u32) {
    unsafe {
        core::ptr::write_volatile(priority_addr(irq) as *mut u32, priority);
    }
}

#[cfg(target_arch = "riscv64")]
#[inline]
pub fn set_threshold(ctx: usize, threshold: u32) {
    unsafe {
        core::ptr::write_volatile(threshold_addr(ctx) as *mut u32, threshold);
    }
}

#[cfg(target_arch = "riscv64")]
#[inline]
pub fn enable_irq(ctx: usize, irq: u32) {
    let addr = enable_addr(ctx, irq) as *mut u32;
    unsafe {
        let cur = core::ptr::read_volatile(addr);
        core::ptr::write_volatile(addr, cur | enable_bit(irq));
    }
}

#[cfg(target_arch = "riscv64")]
#[inline]
pub fn disable_irq(ctx: usize, irq: u32) {
    let addr = enable_addr(ctx, irq) as *mut u32;
    unsafe {
        let cur = core::ptr::read_volatile(addr);
        core::ptr::write_volatile(addr, cur & !enable_bit(irq));
    }
}

#[cfg(target_arch = "riscv64")]
#[inline]
pub fn claim(ctx: usize) -> u32 {
    unsafe { core::ptr::read_volatile(claim_addr(ctx) as *const u32) }
}

#[cfg(target_arch = "riscv64")]
#[inline]
pub fn complete(ctx: usize, irq: u32) {
    if irq != 0 {
        unsafe {
            core::ptr::write_volatile(claim_addr(ctx) as *mut u32, irq);
        }
    }
}

/// 全局 PLIC 初始化（由 `init_hart` 在启动副核前调用一次）：
/// 设置 `priority(UART0_IRQ) = 1`，并清空所有 hart S 上下文的 UART0 使能位。
#[cfg(target_arch = "riscv64")]
pub fn init_global() {
    set_priority(UART0_IRQ, 1);
    for h in 0..crate::context::MAX_HARTS {
        disable_irq(s_context(h), UART0_IRQ);
    }
}

/// 每核 PLIC 初始化：将本核 S/HS 上下文阈值设为 0，仅在 `init_hart` 使能 UART0 IRQ 10。
#[cfg(target_arch = "riscv64")]
pub fn init_hart(hart_id: usize) {
    let ctx = s_context(hart_id);
    set_threshold(ctx, 0);
    if hart_id == crate::mp::init_hart_id() {
        enable_irq(ctx, UART0_IRQ);
        crate::klog::boot_str("[hivebase] plic: uart0 irq 10 enabled on hart ");
        crate::klog::boot_dec(hart_id);
        crate::klog::boot_str(" (s-ctx ");
        crate::klog::boot_dec(ctx);
        crate::klog::boot_str(")\n");
    } else {
        disable_irq(ctx, UART0_IRQ);
    }
}

#[cfg(any(target_arch = "riscv64", test))]
fn dispatch_irq_loop(
    hart_id: usize,
    mut claim_fn: impl FnMut() -> u32,
    mut complete_fn: impl FnMut(u32),
    mut pump_fn: impl FnMut(usize) -> UartPumpReport,
) -> ExternalIrqOutcome {
    let mut outcome = ExternalIrqOutcome::default();
    for _ in 0..8 {
        let irq = claim_fn();
        if irq == 0 {
            break;
        }
        outcome.handled = true;
        if irq == UART0_IRQ {
            UART_IRQS.fetch_add(1, Ordering::Relaxed);
            let fg = crate::workspace::foreground();
            let report = pump_fn(fg);
            if report.switched {
                outcome.switched = true;
                outcome.fg_woken = true;
            } else if report.rx_bytes > 0 {
                let wake = crate::workspace::wake_foreground_for_rx(hart_id);
                if wake != FgWakeOutcome::None {
                    outcome.fg_woken = true;
                }
            }
        }
        complete_fn(irq);
        // 若热键刚切换了前台工作区，立即交由调用方轮转调度；硬件 FIFO 若仍有余字，PLIC 会在 complete 后重触发并归属新前台。
        if outcome.switched {
            break;
        }
    }
    outcome
}

/// 处理当前 hart 的 PLIC Supervisor External Interrupt（`INTR_CAUSE_SEXT = 9` 或 `wfi` 唤醒后的 `sip.SEIP`）。
pub fn handle_external_irq(hart_id: usize) -> ExternalIrqOutcome {
    #[cfg(target_arch = "riscv64")]
    {
        let ctx = s_context(hart_id);
        dispatch_irq_loop(
            hart_id,
            || claim(ctx),
            |irq| complete(ctx, irq),
            crate::console::pump_uart_rx_report,
        )
    }
    #[cfg(not(target_arch = "riscv64"))]
    {
        let _ = hart_id;
        ExternalIrqOutcome::default()
    }
}

/// 当且仅当 `sip.SEIP` 挂起时轮询分发 PLIC 外部中断（用于 `hs_wfi_sleep` 唤醒后与调度器检查点）。
#[inline]
pub fn poll_and_dispatch(hart_id: usize) -> ExternalIrqOutcome {
    #[cfg(target_arch = "riscv64")]
    {
        if (crate::csr::read_sip() & crate::trap::SIE_SEIE) != 0 {
            return handle_external_irq(hart_id);
        }
    }
    #[cfg(not(target_arch = "riscv64"))]
    let _ = hart_id;
    ExternalIrqOutcome::default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{GuestContext, GuestState, MAX_HARTS};
    use crate::lifecycle;
    use crate::sched;
    use crate::workspace::{self, FgWakeOutcome};

    struct PlicTestEnv {
        ws_handles: [usize; workspace::WS_MAX],
        ws_gens: [u32; workspace::WS_MAX],
        ws_interactive: [bool; workspace::WS_MAX],
        ws_fg: usize,
        guests: [(bool, GuestContext); lifecycle::MAX_GUESTS],
        sched_min_vtime: u64,
        sched_prev_ws: [usize; MAX_HARTS],
        sched_cur_ws: [usize; MAX_HARTS],
        online_mask: usize,
    }

    impl PlicTestEnv {
        fn enter() -> Self {
            let (ws_handles, ws_gens, ws_interactive, ws_fg) = workspace::test_snapshot_state();
            let (sched_min_vtime, sched_prev_ws, sched_cur_ws) = sched::test_snapshot_state();
            let online_mask = crate::mp::test_set_online_mask(0b1111);
            let mut guests = [(false, GuestContext::new()); lifecycle::MAX_GUESTS];
            for (h, slot) in guests.iter_mut().enumerate() {
                *slot = lifecycle::test_get_slot(h);
            }
            workspace::test_clear_all();
            sched::test_reset_all();
            for h in 0..lifecycle::MAX_GUESTS {
                lifecycle::test_set_slot(h, false, GuestContext::new());
            }
            Self {
                ws_handles,
                ws_gens,
                ws_interactive,
                ws_fg,
                guests,
                sched_min_vtime,
                sched_prev_ws,
                sched_cur_ws,
                online_mask,
            }
        }

        fn install_fg_ws0(&self, state: GuestState) {
            let mut ctx = GuestContext::new();
            ctx.handle = 0;
            ctx.state = state;
            ctx.region_start = 0x8500_0000;
            ctx.timer_deadline = 999_999;
            ctx.saved_hvip = 0;
            lifecycle::test_set_slot(0, true, ctx);
            workspace::register(0, 0);
            workspace::mark_interactive(0);
            workspace::set_foreground(0);
        }
    }

    impl Drop for PlicTestEnv {
        fn drop(&mut self) {
            for (h, (in_use, ctx)) in self.guests.iter().enumerate() {
                lifecycle::test_set_slot(h, *in_use, *ctx);
            }
            workspace::test_restore_state(
                self.ws_handles,
                self.ws_gens,
                self.ws_interactive,
                self.ws_fg,
            );
            sched::test_restore_state(self.sched_min_vtime, self.sched_prev_ws, self.sched_cur_ws);
            let _ = crate::mp::test_set_online_mask(self.online_mask);
        }
    }

    #[test]
    fn plic_virt_register_address_math() {
        // QEMU virt S/HS-mode PLIC context = 2 * hart_id + 1 for harts 0..4.
        assert_eq!(s_context(0), 1);
        assert_eq!(s_context(1), 3);
        assert_eq!(s_context(2), 5);
        assert_eq!(s_context(3), 7);

        // Priority register for UART0 IRQ 10: 0x0C00_0000 + 10 * 4 = 0x0C00_0028.
        assert_eq!(priority_addr(UART0_IRQ), 0x0C00_0028);
        assert_eq!(priority_addr(1), 0x0C00_0004);

        // Enable register for ctx 1 (Hart 0 S-mode), IRQ 10: 0x0C00_2000 + 1 * 0x80 + 0 = 0x0C00_2080.
        assert_eq!(enable_addr(s_context(0), UART0_IRQ), 0x0C00_2080);
        assert_eq!(enable_bit(UART0_IRQ), 1u32 << 10);
        // Word boundary check for IRQ >= 32 and secondary hart context.
        assert_eq!(enable_addr(s_context(0), 32), 0x0C00_2084);
        assert_eq!(enable_bit(32), 1u32);
        assert_eq!(enable_addr(s_context(1), UART0_IRQ), 0x0C00_2180);

        // Priority threshold & Claim/Complete registers for ctx 1 and ctx 3.
        assert_eq!(threshold_addr(s_context(0)), 0x0C20_1000);
        assert_eq!(claim_addr(s_context(0)), 0x0C20_1004);
        assert_eq!(threshold_addr(s_context(1)), 0x0C20_3000);
        assert_eq!(claim_addr(s_context(1)), 0x0C20_3004);
    }

    #[test]
    fn fg_rx_wake_state_transitions_and_release_race_fold() {
        workspace::with_test_lock(|| {
            let env = PlicTestEnv::enter();

            // 1. Ready foreground workspace: clears timer_deadline = 0 and injects HVIP_VSTIP.
            env.install_fg_ws0(GuestState::Ready);
            assert_eq!(workspace::wake_foreground_for_rx(0), FgWakeOutcome::ReadyWoken);
            let ctx = lifecycle::ctx(0).unwrap();
            assert_eq!(ctx.timer_deadline, 0);
            assert_eq!(ctx.saved_hvip & crate::HVIP_VSTIP_BIT, crate::HVIP_VSTIP_BIT);
            assert!(!workspace::take_fg_wake(0));

            // 2. Running on self_hart (Hart 0): marks FG_RX_WAKE[0] = true for in-place injection.
            unsafe {
                let c = lifecycle::ctx_mut(0).unwrap();
                c.state = GuestState::Running { hart: 0 };
                c.timer_deadline = 500_000;
                c.saved_hvip = 0;
            }
            assert_eq!(
                workspace::wake_foreground_for_rx(0),
                FgWakeOutcome::RunningSelf
            );
            assert!(workspace::can_resume_fg_in_place(0));
            assert!(workspace::take_fg_wake(0));
            assert!(!workspace::take_fg_wake(0));

            // 3. Running on remote hart (Hart 2 while IRQ fires on Hart 0): marks FG_RX_WAKE[0] & targets Hart 2.
            unsafe {
                let c = lifecycle::ctx_mut(0).unwrap();
                c.state = GuestState::Running { hart: 2 };
                c.timer_deadline = 700_000;
                c.saved_hvip = 0;
            }
            assert_eq!(
                workspace::wake_foreground_for_rx(0),
                FgWakeOutcome::RunningRemote(2)
            );
            // Simulate exit-window race: Hart 2 calls release_guest before taking the IPI!
            // release_guest MUST consume FG_RX_WAKE[0] and fold it into timer_deadline = 0 + HVIP_VSTIP!
            sched::release_guest(0, 0, 2, 10_000, true);
            assert!(!workspace::take_fg_wake(0));
            let after_release = lifecycle::ctx(0).unwrap();
            assert_eq!(after_release.state, GuestState::Ready);
            assert_eq!(after_release.timer_deadline, 0);
            assert_eq!(
                after_release.saved_hvip & crate::HVIP_VSTIP_BIT,
                crate::HVIP_VSTIP_BIT
            );

            // 4. Frozen or Dead foreground workspace is never woken or resumed in place.
            unsafe {
                let c = lifecycle::ctx_mut(0).unwrap();
                c.frozen = true;
                c.timer_deadline = 888_888;
                c.saved_hvip = 0;
            }
            assert_eq!(workspace::wake_foreground_for_rx(0), FgWakeOutcome::None);
            assert!(!workspace::can_resume_fg_in_place(0));
            assert_eq!(lifecycle::ctx(0).unwrap().timer_deadline, 888_888);
            assert_eq!(lifecycle::ctx(0).unwrap().saved_hvip, 0);

            unsafe {
                let c = lifecycle::ctx_mut(0).unwrap();
                c.frozen = false;
                c.state = GuestState::Dead;
            }
            assert_eq!(workspace::wake_foreground_for_rx(0), FgWakeOutcome::None);
            assert!(!workspace::can_resume_fg_in_place(0));
        });
    }

    #[test]
    fn plic_dispatch_loop_claims_drains_wakes_counts_and_completes() {
        workspace::with_test_lock(|| {
            let env = PlicTestEnv::enter();
            env.install_fg_ws0(GuestState::Running { hart: 2 });

            let base_count = uart_irq_count();

            // Case 1: Spurious claim (0) -> no complete, no count bump, not handled.
            let mut completed = [0u32; 8];
            let mut comp_n = 0usize;
            let out_spurious = dispatch_irq_loop(
                0,
                || 0,
                |irq| {
                    completed[comp_n] = irq;
                    comp_n += 1;
                },
                |_| unreachable!("pump must not run on spurious irq 0"),
            );
            assert_eq!(
                out_spurious,
                ExternalIrqOutcome {
                    switched: false,
                    fg_woken: false,
                    handled: false,
                }
            );
            assert_eq!(comp_n, 0);
            assert_eq!(uart_irq_count(), base_count);

            // Case 2: Non-UART IRQ (15) followed by UART0 IRQ 10 with 1 keystroke -> completes both,
            // increments UART_IRQS once, and sets FG_RX_WAKE[0] for Hart 2!
            let irqs = [15u32, UART0_IRQ, 0];
            let mut idx = 0usize;
            let mut pumped_fg = usize::MAX;
            let out_rx = dispatch_irq_loop(
                0,
                || {
                    let v = irqs[idx];
                    idx += 1;
                    v
                },
                |irq| {
                    completed[comp_n] = irq;
                    comp_n += 1;
                },
                |fg| {
                    pumped_fg = fg;
                    UartPumpReport {
                        rx_bytes: 1,
                        switched: false,
                    }
                },
            );
            assert_eq!(
                out_rx,
                ExternalIrqOutcome {
                    switched: false,
                    fg_woken: true,
                    handled: true,
                }
            );
            assert_eq!(pumped_fg, 0);
            assert_eq!(&completed[..comp_n], &[15, UART0_IRQ]);
            assert_eq!(uart_irq_count(), base_count + 1);
            assert!(workspace::take_fg_wake(0));

            // Case 3: UART0 IRQ 10 triggers Ctrl-] workspace switch -> completes 10 and breaks immediately
            // (leaving any queued trailing IRQ for the next dispatch under the new foreground).
            let sw_irqs = [UART0_IRQ, UART0_IRQ];
            let mut sw_idx = 0usize;
            comp_n = 0;
            let out_sw = dispatch_irq_loop(
                0,
                || {
                    let v = sw_irqs[sw_idx];
                    sw_idx += 1;
                    v
                },
                |irq| {
                    completed[comp_n] = irq;
                    comp_n += 1;
                },
                |_| UartPumpReport {
                    rx_bytes: 0,
                    switched: true,
                },
            );
            assert_eq!(
                out_sw,
                ExternalIrqOutcome {
                    switched: true,
                    fg_woken: true,
                    handled: true,
                }
            );
            assert_eq!(sw_idx, 1);
            assert_eq!(&completed[..comp_n], &[UART0_IRQ]);
            assert_eq!(uart_irq_count(), base_count + 2);
        });
    }
}
