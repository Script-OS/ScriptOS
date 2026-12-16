//! QEMU `virt` RISC-V PLIC 外部硬件中断驱动（UART0 RX + VirtIO 外设 IRQ -> HS `SEIE` / `HVIP.VSEIP`）。
//!
//! 架构契约（ADR-T9 四级中断投递第 1-2 级）：
//! - PLIC MMIO 区域（`0x0C00_0000`）仅由 HS 物理地址空间（`satp == 0`）直接访问，
//!   在所有 Guest 的 G 阶段 `hgatp` 页表中完全未映射；
//! - 将 UART0（IRQ 10）与 FDT 发现的全部已分配外设中断（如 VirtIO-blk IRQ 4..7、VirtIO-net IRQ 8）
//!   定向路由到 `init_hart` 的 S/HS 上下文（`2 * hart + 1`），避免多核惊群争抢；
//! - 对于电平触发（level-triggered）外设中断（`irq != UART0_IRQ`）：
//!   HS 在 `claim` 后**立即在 PLIC 使能字中遮罩该 `irq`**，累加 `DEVICE_IRQ_COUNTS[irq]`，
//!   置位 `WS_PENDING_IRQS[owner_ws] |= 1 << irq`，向归属工作区注入 `HVIP.VSEIP` 并调用 `complete`；
//!   待 VU 用户态驱动写外设 `INTERRUPT_ACK` 解除电平断言后，再经 `WS_OP_IRQ_ACK` 重新取消 PLIC 遮罩；
//! - 对于电平触发的 `UART0_IRQ(10)`：当 `UART_RX_RING`（4 KiB）满环触发硬件 16550a FIFO 反压时，
//!   在 `complete(10)` 前临时遮罩 PLIC `UART0_IRQ` 杜绝中断风暴，并通过 `SeqCst` Dekker 双检与
//!   `ensure_uart_rx_unmasked()` 在前景消费出队后无竞态恢复使能。

use core::sync::atomic::{fence, AtomicBool, AtomicU64, Ordering};

use shared::MAX_IRQS;

#[cfg(any(target_arch = "riscv64", test))]
use crate::console::UartPumpReport;
use crate::workspace::WS_MAX;
#[cfg(any(target_arch = "riscv64", test))]
use crate::workspace::{FgWakeOutcome, IrqWakeOutcome};

/// QEMU `-M virt` 标准 RISC-V PLIC MMIO 物理基址。
pub const PLIC_BASE: usize = 0x0C00_0000;
/// QEMU `-M virt` 16550a UART0 外部中断号。
pub const UART0_IRQ: u32 = 10;

const PLIC_ENABLE_OFFSET: usize = 0x2000;
const PLIC_ENABLE_STRIDE: usize = 0x80;
const PLIC_CONTEXT_BASE_OFFSET: usize = 0x20_0000;
const PLIC_CONTEXT_STRIDE: usize = 0x1000;
const PLIC_CLAIM_OFFSET: usize = 0x0004;

/// 保护跨核共享 32 位 PLIC Enable MMIO 字（`init_hart` 遮罩 vs 任意核 `WS_OP_IRQ_ACK` / `getchar_fg` 重使能）的自旋锁。
static PLIC_ENABLE_LOCK: AtomicBool = AtomicBool::new(false);

/// 标记 `UART0_IRQ(10)` 当前是否因 `UART_RX_RING` 满环反压而在 PLIC 中被临时遮罩。
static UART_RX_IRQ_MASKED: AtomicBool = AtomicBool::new(false);

/// 累计由 PLIC 真实硬件中断路径处理的 UART0 RX 中断次数。
static UART_IRQS: AtomicU64 = AtomicU64::new(0);

/// 每条外部中断线（`0..MAX_IRQS`）累计硬件中断计数（供 `WS_OP_DEV_INFO` 与 `/bin/lsdev` 查询）。
static DEVICE_IRQ_COUNTS: [AtomicU64; MAX_IRQS] = [const { AtomicU64::new(0) }; MAX_IRQS];

/// 每个交互式 Workspace 待由 VS 微内核 `WS_OP_IRQ_CONSUME` 消费的挂起外设中断位掩码。
static WS_PENDING_IRQS: [AtomicU64; WS_MAX] = [const { AtomicU64::new(0) }; WS_MAX];

/// 单次 PLIC 外部中断分发的行为摘要。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExternalIrqOutcome {
    /// 本次外部中断是否经 `Ctrl-]` 热键真实切换了前台工作区。
    pub switched: bool,
    /// 前台工作区是否因本次 UART RX 输入被唤醒。
    pub fg_woken: bool,
    /// 本次外设中断唤醒的工作区位掩码（`bit ws_id`）。
    pub dev_woken_ws_mask: u8,
    /// 本次调用是否实际认领并处理了至少 1 个非零 PLIC 中断。
    pub handled: bool,
}

#[inline]
fn with_plic_enable_lock<R>(f: impl FnOnce() -> R) -> R {
    let sie: usize;
    #[cfg(target_arch = "riscv64")]
    unsafe {
        core::arch::asm!(
            "csrrc {s}, sstatus, {b}",
            s = out(reg) sie,
            b = in(reg) 2,
            options(nomem, nostack)
        );
    }
    #[cfg(not(target_arch = "riscv64"))]
    {
        sie = 0;
    }
    while PLIC_ENABLE_LOCK
        .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop();
    }
    let out = f();
    PLIC_ENABLE_LOCK.store(false, Ordering::Release);
    #[cfg(target_arch = "riscv64")]
    if (sie & 2) != 0 {
        unsafe {
            core::arch::asm!("csrs sstatus, {b}", b = in(reg) 2, options(nomem, nostack));
        }
    }
    #[cfg(not(target_arch = "riscv64"))]
    let _ = sie;
    out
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

/// 读取指定外部中断线 `irq` 的累计硬件触发次数。
#[inline]
pub fn device_irq_count(irq: u32) -> u64 {
    let idx = irq as usize;
    if idx == UART0_IRQ as usize {
        uart_irq_count()
    } else if idx < MAX_IRQS {
        DEVICE_IRQ_COUNTS[idx].load(Ordering::Relaxed)
    } else {
        0
    }
}

/// 检查指定工作区是否存在尚未由 VS 微内核消费的挂起外设中断。
#[inline]
pub fn has_pending_ws_irqs(ws_id: usize) -> bool {
    ws_id < WS_MAX && WS_PENDING_IRQS[ws_id].load(Ordering::Acquire) != 0
}

/// 原子取出并清零指定工作区的挂起外设中断 64 位掩码（`WS_OP_IRQ_CONSUME`）。
#[inline]
pub fn take_pending_ws_irqs(ws_id: usize) -> u64 {
    if ws_id < WS_MAX {
        WS_PENDING_IRQS[ws_id].swap(0, Ordering::AcqRel)
    } else {
        0
    }
}

/// 清空指定工作区的挂起外设中断位（用于工作区创建/销毁重置）。
#[inline]
pub fn clear_ws_irqs(ws_id: usize) {
    if ws_id < WS_MAX {
        WS_PENDING_IRQS[ws_id].store(0, Ordering::Release);
    }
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
fn enable_irq_unlocked(ctx: usize, irq: u32) {
    let addr = enable_addr(ctx, irq) as *mut u32;
    unsafe {
        let cur = core::ptr::read_volatile(addr);
        core::ptr::write_volatile(addr, cur | enable_bit(irq));
    }
}

#[cfg(target_arch = "riscv64")]
#[inline]
fn disable_irq_unlocked(ctx: usize, irq: u32) {
    let addr = enable_addr(ctx, irq) as *mut u32;
    unsafe {
        let cur = core::ptr::read_volatile(addr);
        core::ptr::write_volatile(addr, cur & !enable_bit(irq));
    }
}

#[cfg(target_arch = "riscv64")]
#[inline]
pub fn enable_irq(ctx: usize, irq: u32) {
    with_plic_enable_lock(|| {
        if irq == UART0_IRQ && ctx == s_context(crate::mp::init_hart_id()) {
            UART_RX_IRQ_MASKED.store(false, Ordering::Release);
        }
        enable_irq_unlocked(ctx, irq);
    });
}

#[cfg(target_arch = "riscv64")]
#[inline]
pub fn disable_irq(ctx: usize, irq: u32) {
    with_plic_enable_lock(|| {
        if irq == UART0_IRQ && ctx == s_context(crate::mp::init_hart_id()) {
            UART_RX_IRQ_MASKED.store(true, Ordering::Release);
        }
        disable_irq_unlocked(ctx, irq);
    });
}

/// 当 `UART_RX_RING` 出队腾出空间后调用：若 `UART0_IRQ` 此前因满环反压被临时遮罩，
/// 在 `PLIC_ENABLE_LOCK` 保护下无竞态重使能 `init_hart` 的 `UART0_IRQ`。
#[inline]
pub fn ensure_uart_rx_unmasked() {
    fence(Ordering::SeqCst);
    if !UART_RX_IRQ_MASKED.load(Ordering::Acquire) {
        return;
    }
    with_plic_enable_lock(|| {
        if UART_RX_IRQ_MASKED.swap(false, Ordering::AcqRel) {
            #[cfg(target_arch = "riscv64")]
            {
                let ctx = s_context(crate::mp::init_hart_id());
                enable_irq_unlocked(ctx, UART0_IRQ);
            }
        }
    });
}

/// 在 `init_hart` S/HS PLIC 上下文中重新使能已由 VU 用户态驱动完成 `INTERRUPT_ACK` 的外设中断线。
pub fn unmask_device_irq(irq: u32) {
    #[cfg(target_arch = "riscv64")]
    {
        if irq > 0 && (irq as usize) < MAX_IRQS && irq != UART0_IRQ {
            let ctx = s_context(crate::mp::init_hart_id());
            enable_irq(ctx, irq);
        }
    }
    #[cfg(not(target_arch = "riscv64"))]
    {
        let _ = irq;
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

/// 全局 PLIC 初始化（由 `init_hart` 在 `fdt::discover` 后、启动副核前调用一次）：
/// 为 `UART0_IRQ` 及所有 FDT 发现的外设中断配置优先级 1，并清空所有 hart S 上下文对应使能位。
#[cfg(target_arch = "riscv64")]
pub fn init_global() {
    let dev_mask = crate::fdt::assigned_device_irq_mask() | (1u64 << UART0_IRQ);
    for irq in 1..(MAX_IRQS as u32) {
        if (dev_mask & (1u64 << irq)) != 0 {
            set_priority(irq, 1);
            for h in 0..crate::context::MAX_HARTS {
                disable_irq(s_context(h), irq);
            }
        }
    }
}

/// 每核 PLIC 初始化：将本核 S/HS 上下文阈值设为 0，仅在 `init_hart` 使能 UART0 IRQ 10 与已分配外设中断。
#[cfg(target_arch = "riscv64")]
pub fn init_hart(hart_id: usize) {
    let ctx = s_context(hart_id);
    set_threshold(ctx, 0);
    let dev_mask = crate::fdt::assigned_device_irq_mask();
    if hart_id == crate::mp::init_hart_id() {
        enable_irq(ctx, UART0_IRQ);
        let mut dev_enabled = 0usize;
        for irq in 1..(MAX_IRQS as u32) {
            if (dev_mask & (1u64 << irq)) != 0 {
                enable_irq(ctx, irq);
                dev_enabled += 1;
            }
        }
        crate::klog::boot_str("[hivebase] plic: uart0 irq 10 enabled on hart ");
        crate::klog::boot_dec(hart_id);
        crate::klog::boot_str(" (s-ctx ");
        crate::klog::boot_dec(ctx);
        crate::klog::boot_str(", dev_irqs=");
        crate::klog::boot_dec(dev_enabled);
        crate::klog::boot_str(")\n");
    } else {
        disable_irq(ctx, UART0_IRQ);
        for irq in 1..(MAX_IRQS as u32) {
            if (dev_mask & (1u64 << irq)) != 0 {
                disable_irq(ctx, irq);
            }
        }
    }
}

#[cfg(any(target_arch = "riscv64", test))]
fn dispatch_irq_loop(
    hart_id: usize,
    mut claim_fn: impl FnMut() -> u32,
    mut mask_fn: impl FnMut(u32),
    mut unmask_fn: impl FnMut(u32),
    mut complete_fn: impl FnMut(u32),
    mut pump_fn: impl FnMut(usize) -> UartPumpReport,
    mut is_rx_full_fn: impl FnMut() -> bool,
) -> ExternalIrqOutcome {
    let mut outcome = ExternalIrqOutcome::default();
    for _ in 0..16 {
        let irq = claim_fn();
        if irq == 0 {
            break;
        }
        outcome.handled = true;
        if irq == UART0_IRQ {
            UART_IRQS.fetch_add(1, Ordering::Relaxed);
            let fg = crate::workspace::foreground();
            let report = pump_fn(fg);
            if report.rx_full {
                // 满环反压：complete 前在 PLIC 遮罩 UART0_IRQ，防止 16550a 保留未读 FIFO 字节期间重入中断风暴。
                with_plic_enable_lock(|| {
                    UART_RX_IRQ_MASKED.store(true, Ordering::Release);
                    mask_fn(UART0_IRQ);
                });
                fence(Ordering::SeqCst);
                // Dekker 二次校验：若另一核刚在遮罩前消费了字节，立即恢复使能，杜绝漏开中断。
                if !is_rx_full_fn() {
                    with_plic_enable_lock(|| {
                        if UART_RX_IRQ_MASKED.swap(false, Ordering::AcqRel) {
                            unmask_fn(UART0_IRQ);
                        }
                    });
                }
            }
            if report.switched {
                outcome.switched = true;
                outcome.fg_woken = true;
            } else if report.rx_bytes > 0 {
                let wake = crate::workspace::wake_foreground_for_rx(hart_id);
                if wake != FgWakeOutcome::None {
                    outcome.fg_woken = true;
                }
            }
        } else {
            // 电平触发外设中断：先遮罩 PLIC 使能位防止 complete 后重入风暴，再投递至归属 Workspace。
            with_plic_enable_lock(|| mask_fn(irq));
            if (irq as usize) < MAX_IRQS {
                DEVICE_IRQ_COUNTS[irq as usize].fetch_add(1, Ordering::Relaxed);
                if let Some(owner_ws) = crate::fdt::irq_owner_ws(irq) {
                    WS_PENDING_IRQS[owner_ws].fetch_or(1u64 << irq, Ordering::AcqRel);
                    let wake = crate::workspace::wake_workspace_for_irq(owner_ws, hart_id);
                    if wake != IrqWakeOutcome::None {
                        outcome.dev_woken_ws_mask |= 1u8 << owner_ws;
                    }
                }
            }
        }
        complete_fn(irq);
        // 若热键刚切换了前台工作区或触发了满环反压遮罩，立即交由调用方轮转调度。
        if outcome.switched || UART_RX_IRQ_MASKED.load(Ordering::Acquire) {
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
            |irq| disable_irq_unlocked(ctx, irq),
            |irq| enable_irq_unlocked(ctx, irq),
            |irq| complete(ctx, irq),
            crate::console::pump_uart_rx_report,
            crate::console::is_rx_full,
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
            UART_RX_IRQ_MASKED.store(false, Ordering::SeqCst);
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
            UART_RX_IRQ_MASKED.store(false, Ordering::SeqCst);
            for ws in 0..WS_MAX {
                clear_ws_irqs(ws);
            }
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
        assert_eq!(s_context(0), 1);
        assert_eq!(s_context(1), 3);
        assert_eq!(s_context(2), 5);
        assert_eq!(s_context(3), 7);

        assert_eq!(priority_addr(UART0_IRQ), 0x0C00_0028);
        assert_eq!(priority_addr(1), 0x0C00_0004);

        assert_eq!(enable_addr(s_context(0), UART0_IRQ), 0x0C00_2080);
        assert_eq!(enable_bit(UART0_IRQ), 1u32 << 10);
        assert_eq!(enable_addr(s_context(0), 32), 0x0C00_2084);
        assert_eq!(enable_bit(32), 1u32);
        assert_eq!(enable_addr(s_context(1), UART0_IRQ), 0x0C00_2180);

        assert_eq!(threshold_addr(s_context(0)), 0x0C20_1000);
        assert_eq!(claim_addr(s_context(0)), 0x0C20_1004);
        assert_eq!(threshold_addr(s_context(1)), 0x0C20_3000);
        assert_eq!(claim_addr(s_context(1)), 0x0C20_3004);
    }

    #[test]
    fn fg_rx_wake_state_transitions_and_release_race_fold() {
        workspace::with_test_lock(|| {
            let env = PlicTestEnv::enter();

            env.install_fg_ws0(GuestState::Ready);
            assert_eq!(workspace::wake_foreground_for_rx(0), FgWakeOutcome::ReadyWoken);
            let ctx = lifecycle::ctx(0).unwrap();
            assert_eq!(ctx.timer_deadline, 0);
            assert_eq!(ctx.saved_hvip & crate::HVIP_VSTIP_BIT, crate::HVIP_VSTIP_BIT);
            assert!(!workspace::take_fg_wake(0));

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
            sched::release_guest(0, 0, 2, 10_000, true);
            assert!(!workspace::take_fg_wake(0));
            let after_release = lifecycle::ctx(0).unwrap();
            assert_eq!(after_release.state, GuestState::Ready);
            assert_eq!(after_release.timer_deadline, 0);
            assert_eq!(
                after_release.saved_hvip & crate::HVIP_VSTIP_BIT,
                crate::HVIP_VSTIP_BIT
            );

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
    fn plic_dispatch_loop_masks_peripheral_irqs_and_uart_backpressure() {
        workspace::with_test_lock(|| {
            let env = PlicTestEnv::enter();
            env.install_fg_ws0(GuestState::Ready);

            let base_uart = uart_irq_count();
            let base_irq4 = device_irq_count(4);
            let base_irq8 = device_irq_count(8);

            // Case 1: Spurious claim (0).
            let mut completed = [0u32; 8];
            let mut masked = [0u32; 8];
            let mut unmasked = [0u32; 8];
            let mut comp_n = 0usize;
            let mut mask_n = 0usize;
            let mut unmask_n = 0usize;
            let out_spurious = dispatch_irq_loop(
                0,
                || 0,
                |irq| {
                    masked[mask_n] = irq;
                    mask_n += 1;
                },
                |irq| {
                    unmasked[unmask_n] = irq;
                    unmask_n += 1;
                },
                |irq| {
                    completed[comp_n] = irq;
                    comp_n += 1;
                },
                |_| unreachable!("pump must not run on spurious irq 0"),
                || false,
            );
            assert_eq!(out_spurious, ExternalIrqOutcome::default());
            assert_eq!((comp_n, mask_n, unmask_n), (0, 0, 0));

            // Case 2: VirtIO-blk IRQ 4 + VirtIO-net IRQ 8 (both owned by ws 0) + non-full UART0 IRQ 10!
            let irqs = [4u32, 8u32, UART0_IRQ, 0];
            let mut idx = 0usize;
            let out = dispatch_irq_loop(
                0,
                || {
                    let v = irqs[idx];
                    idx += 1;
                    v
                },
                |irq| {
                    masked[mask_n] = irq;
                    mask_n += 1;
                },
                |irq| {
                    unmasked[unmask_n] = irq;
                    unmask_n += 1;
                },
                |irq| {
                    completed[comp_n] = irq;
                    comp_n += 1;
                },
                |_| UartPumpReport {
                    rx_bytes: 1,
                    switched: false,
                    rx_full: false,
                },
                || false,
            );
            assert_eq!(
                out,
                ExternalIrqOutcome {
                    switched: false,
                    fg_woken: true,
                    dev_woken_ws_mask: 1 << 0,
                    handled: true,
                }
            );
            // Peripheral IRQs 4 & 8 were masked in PLIC, non-full UART0 IRQ 10 was NOT masked!
            assert_eq!(&masked[..mask_n], &[4, 8]);
            assert_eq!(unmask_n, 0);
            assert!(!UART_RX_IRQ_MASKED.load(Ordering::Acquire));
            assert_eq!(&completed[..comp_n], &[4, 8, UART0_IRQ]);
            assert_eq!(uart_irq_count(), base_uart + 1);
            assert_eq!(device_irq_count(4), base_irq4 + 1);
            assert_eq!(device_irq_count(8), base_irq8 + 1);
            assert!(has_pending_ws_irqs(0));
            assert_eq!(take_pending_ws_irqs(0), (1u64 << 4) | (1u64 << 8));
            assert!(!has_pending_ws_irqs(0));

            let ctx = lifecycle::ctx(0).unwrap();
            assert_eq!(ctx.timer_deadline, 0);
            assert_ne!(ctx.saved_hvip & crate::HVIP_VSEIP_BIT, 0);
            assert_ne!(ctx.saved_hvip & crate::HVIP_VSTIP_BIT, 0);

            // Case 3: UART0 IRQ 10 fills ring (rx_full = true, still full on Dekker re-check):
            // masks UART0_IRQ before complete, sets UART_RX_IRQ_MASKED, and ensure_uart_rx_unmasked() clears it.
            comp_n = 0;
            mask_n = 0;
            unmask_n = 0;
            let mut full_claims = [UART0_IRQ, UART0_IRQ];
            let mut fc_idx = 0usize;
            let out_full = dispatch_irq_loop(
                0,
                || {
                    let v = full_claims[fc_idx];
                    full_claims[fc_idx] = 0;
                    fc_idx = (fc_idx + 1).min(1);
                    v
                },
                |irq| {
                    masked[mask_n] = irq;
                    mask_n += 1;
                },
                |irq| {
                    unmasked[unmask_n] = irq;
                    unmask_n += 1;
                },
                |irq| {
                    completed[comp_n] = irq;
                    comp_n += 1;
                },
                |_| UartPumpReport {
                    rx_bytes: 64,
                    switched: false,
                    rx_full: true,
                },
                || true,
            );
            assert!(out_full.handled);
            assert_eq!(&masked[..mask_n], &[UART0_IRQ]);
            assert_eq!(unmask_n, 0);
            // Broke out immediately after masking UART0_IRQ so no storm occurs!
            assert_eq!(&completed[..comp_n], &[UART0_IRQ]);
            assert!(UART_RX_IRQ_MASKED.load(Ordering::Acquire));

            ensure_uart_rx_unmasked();
            assert!(!UART_RX_IRQ_MASKED.load(Ordering::Acquire));

            // Case 4: Dekker race recovery — pump reported rx_full=true, but consumer popped a byte
            // right before Dekker check (`is_rx_full_fn() == false`): immediately unmasks UART0_IRQ!
            comp_n = 0;
            mask_n = 0;
            unmask_n = 0;
            let race_claims = [UART0_IRQ, 0];
            let mut rc_idx = 0usize;
            let _ = dispatch_irq_loop(
                0,
                || {
                    let v = race_claims[rc_idx];
                    rc_idx += 1;
                    v
                },
                |irq| {
                    masked[mask_n] = irq;
                    mask_n += 1;
                },
                |irq| {
                    unmasked[unmask_n] = irq;
                    unmask_n += 1;
                },
                |irq| {
                    completed[comp_n] = irq;
                    comp_n += 1;
                },
                |_| UartPumpReport {
                    rx_bytes: 16,
                    switched: false,
                    rx_full: true,
                },
                || false,
            );
            assert_eq!(&masked[..mask_n], &[UART0_IRQ]);
            assert_eq!(&unmasked[..unmask_n], &[UART0_IRQ]);
            assert!(!UART_RX_IRQ_MASKED.load(Ordering::Acquire));
        });
    }
}
