//! HS 级 Trap 分发（S-timer 虚拟化、VS 外部中断 `HVIP.VSEIP` 投递、VS SBI 控制台/时钟/关机转发、Workspace 操作与 G 阶段越界遏制）。

use crate::console::{halt, putchar};
use crate::context::{GuestContext, GuestState};
use crate::klog::{alert_dec, alert_hex, alert_str};
#[cfg(target_arch = "riscv64")]
use crate::context::{this_hart, CURRENT_GUESTS};
#[cfg(target_arch = "riscv64")]
use crate::csr;
#[cfg(target_arch = "riscv64")]
use crate::mmu::hgatp_value;

#[cfg(target_arch = "riscv64")]
extern "C" {
    fn _hs_trap_entry();
    fn _enter_guest(ctx: *mut GuestContext) -> usize;
}

const ECALL_CONSOLE_PUTCHAR: usize = 1;
const ECALL_CONSOLE_GETCHAR: usize = 2;
const ECALL_WS_OPS: usize = 0x5753_3132; // "WS12"

const SBI_EID_TIME: usize = 0x5449_4D45;
const SBI_EID_SRST: usize = 0x5352_5354;
const SBI_FID_SET_TIMER: usize = 0;
const SBI_FID_SRST_RESET: usize = 0;

const INTR_CAUSE_SSOFT: usize = 1;
const INTR_CAUSE_STIMER: usize = 5;
const INTR_CAUSE_SEXT: usize = 9;
const HVIP_VSTIP: usize = 1 << 6;
const HVIP_VSEIP: usize = 1 << 10;
const HVIP_MASK: usize = HVIP_VSTIP | HVIP_VSEIP;
pub(crate) const SIE_SSIE: usize = 1 << 1;
pub(crate) const SIE_STIE: usize = 1 << 5;
pub(crate) const SIE_SEIE: usize = 1 << 9;

pub const TRAP_TERMINATE: usize = 1;
pub const TRAP_ROT_SET_TIMER: usize = 2;
pub const TRAP_ROT_STIP: usize = 3;
pub const TRAP_ROT_SRST: usize = 4;

/// VU 非法指令(2)、VU ecall(8) 与 VS 页错误(12/13/15) 委派给 VS 微内核处理；
/// VS 定时器中断(bit6) 与 VS 外部外设中断(bit10, `VSEIP`) 经 hideleg 直接注入 VS 微内核。
const HEDELEG_DEFAULT: usize = (1 << 2) | (1 << 8) | (1 << 12) | (1 << 13) | (1 << 15);
const HIDELEG_DEFAULT: usize = HVIP_VSTIP | HVIP_VSEIP;

#[cfg(target_arch = "riscv64")]
pub fn configure_traps() {
    csr::write_stvec(_hs_trap_entry as *const () as usize);
    csr::write_stimecmp(usize::MAX);
    csr::write_hedeleg(HEDELEG_DEFAULT);
    csr::write_hideleg(HIDELEG_DEFAULT);
    csr::write_hvip(0);
    csr::write_hcounteren(1 << 1);
    // HS 运行于 V=0 时保持 sstatus.SIE=0（此时 sscratch=0，不可进入 _hs_trap_entry）；
    // _enter_guest/resume_guest 会置 SPIE=1 使 guest(V=1) 中开启 HS 中断，且 HS wfi 在 SIE=0 下由 sie 门控唤醒。
    csr::write_sstatus(csr::read_sstatus() & !0x2);
    unsafe {
        core::arch::asm!(
            "csrs sie, {mask}",
            mask = in(reg) (SIE_STIE | SIE_SSIE | SIE_SEIE),
            options(nomem, nostack, preserves_flags)
        );
    }
}

#[cfg(target_arch = "riscv64")]
pub unsafe fn run_guest(ctx: &mut GuestContext, need_tlb_flush: bool) -> usize {
    csr::write_hgatp(hgatp_value(ctx.hgatp_root));
    if need_tlb_flush {
        crate::mmu::hfence_all();
    }
    csr::write_hvip((csr::read_hvip() & !HVIP_MASK) | (ctx.saved_hvip & HVIP_MASK));
    let hart = this_hart();
    if hart < crate::context::MAX_HARTS {
        CURRENT_GUESTS[hart] = ctx as *mut GuestContext as usize;
        ctx.host_hart = hart;
    }
    let code = _enter_guest(ctx);
    ctx.saved_hvip = csr::read_hvip() & HVIP_MASK;
    if hart < crate::context::MAX_HARTS {
        CURRENT_GUESTS[hart] = 0;
    }
    code
}

#[no_mangle]
extern "C" fn hs_trap_handle(
    ctx: *mut GuestContext,
    scause: usize,
    sepc: usize,
    stval: usize,
    htval: usize,
) -> usize {
    let g = unsafe { &mut *ctx };

    if scause >> (usize::BITS - 1) == 1 {
        let cause = scause & !(1 << (usize::BITS - 1));
        if cause == INTR_CAUSE_STIMER {
            return TRAP_ROT_STIP;
        }
        if cause == INTR_CAUSE_SEXT {
            let hart_id = crate::context::this_hart();
            let cur_ws = crate::workspace::current_ws_id()
                .or_else(|| crate::workspace::ws_id_of_handle(g.handle));
            let outcome = crate::plic::handle_external_irq(hart_id);
            if outcome.switched {
                let _ = crate::console::take_hotkey_switched();
                return TRAP_ROT_STIP;
            }
            let mut injected_self = false;
            if let Some(ws_id) = cur_ws {
                if crate::plic::has_pending_ws_irqs(ws_id) {
                    g.saved_hvip |= HVIP_VSEIP;
                    #[cfg(target_arch = "riscv64")]
                    csr::write_hvip(csr::read_hvip() | HVIP_VSEIP);
                    injected_self = true;
                }
                if crate::workspace::take_fg_wake(ws_id) {
                    // 前台工作区正运行于本核（可能正休眠于 VS `wfi`）：直接写硬件 `hvip` 并原地恢复。
                    g.saved_hvip |= HVIP_VSTIP;
                    #[cfg(target_arch = "riscv64")]
                    csr::write_hvip(csr::read_hvip() | HVIP_VSTIP);
                    injected_self = true;
                }
            }
            if outcome.fg_woken && cur_ws != Some(crate::workspace::foreground()) {
                return TRAP_ROT_STIP;
            }
            if injected_self {
                return 0;
            }
            return 0;
        }
        if cause == INTR_CAUSE_SSOFT {
            crate::mp::clear_ssip();
            crate::rpc::poll();
            let cur_ws = crate::workspace::current_ws_id()
                .or_else(|| crate::workspace::ws_id_of_handle(g.handle));
            if let Some(ws_id) = cur_ws {
                let mut woke_in_place = false;
                if crate::plic::has_pending_ws_irqs(ws_id) {
                    g.saved_hvip |= HVIP_VSEIP;
                    #[cfg(target_arch = "riscv64")]
                    csr::write_hvip(csr::read_hvip() | HVIP_VSEIP);
                    if !crate::mp::halt_requested()
                        && !crate::shutdown_requested()
                        && crate::workspace::can_resume_ws_in_place(ws_id)
                    {
                        woke_in_place = true;
                    }
                }
                if crate::workspace::take_fg_wake(ws_id) {
                    // 另一核上的 init_hart 收到 UART0 IRQ 10 后发来跨核 IPI 唤醒本核前景工作区：
                    // 直接原地注入 `HVIP_VSTIP`，在无停机/冻结/切屏抢占时零轮转唤醒 VS `wfi`。
                    g.saved_hvip |= HVIP_VSTIP;
                    #[cfg(target_arch = "riscv64")]
                    csr::write_hvip(csr::read_hvip() | HVIP_VSTIP);
                    if !crate::mp::halt_requested()
                        && !crate::shutdown_requested()
                        && crate::workspace::can_resume_fg_in_place(ws_id)
                    {
                        woke_in_place = true;
                    } else {
                        woke_in_place = false;
                    }
                }
                if woke_in_place {
                    return 0;
                }
            }
            // 跨核 IPI 抢占（ws_freeze / ws_switch / ws_destroy / halt_secondaries）：立即退出重估调度。
            return TRAP_ROT_STIP;
        }
        alert_str("[hivebase] guest ");
        alert_str(g.name_str());
        alert_str(" unexpected interrupt cause=");
        alert_hex(cause);
        alert_str(" -> Dead\n");
        g.state = GuestState::Dead;
        return TRAP_TERMINATE;
    }

    match scause {
        20 | 21 | 23 => {
            alert_str("[hivebase] guest ");
            alert_str(g.name_str());
            alert_str(" G-stage page fault (scause=");
            alert_dec(scause);
            alert_str(", gpa=");
            alert_hex(htval << 2);
            alert_str(", sepc=");
            alert_hex(sepc);
            alert_str(") contained -> Dead\n");
            g.state = GuestState::Dead;
            TRAP_TERMINATE
        }
        10 => match g.regs[17] {
            ECALL_CONSOLE_PUTCHAR => {
                let ch = g.regs[10] as u8;
                let ws_id = crate::workspace::current_ws_id()
                    .or_else(|| crate::workspace::ws_id_of_handle(g.handle));
                if let Some(ws_id) = ws_id {
                    if crate::workspace::is_foreground_ws(ws_id) {
                        putchar(ch);
                    } else {
                        crate::vcon::push(ws_id, ch);
                    }
                } else {
                    putchar(ch);
                }
                g.sepc = sepc + 4;
                0
            }
            ECALL_CONSOLE_GETCHAR => {
                let prev_fg = crate::workspace::foreground();
                let ws_id = crate::workspace::current_ws_id()
                    .or_else(|| crate::workspace::ws_id_of_handle(g.handle));
                let c = match ws_id {
                    Some(id) if crate::workspace::is_foreground_ws(id) => {
                        crate::console::getchar_fg(id)
                    }
                    _ => usize::MAX,
                };
                g.regs[10] = c;
                g.sepc = sepc + 4;
                if crate::workspace::foreground() != prev_fg {
                    TRAP_ROT_STIP
                } else {
                    0
                }
            }
            ECALL_WS_OPS => {
                let op = g.regs[10];
                let prev_fg = crate::workspace::foreground();
                let (err, data) =
                    crate::workspace::ws_dispatch_full(op, g.regs[11], g.regs[12], g.regs[13]);
                g.regs[10] = err;
                g.regs[11] = data;
                g.sepc = sepc + 4;
                if crate::workspace::foreground() != prev_fg {
                    TRAP_ROT_STIP
                } else {
                    0
                }
            }
            SBI_EID_TIME if g.regs[16] == SBI_FID_SET_TIMER => {
                g.timer_deadline = g.regs[10] as u64;
                #[cfg(target_arch = "riscv64")]
                csr::write_hvip(csr::read_hvip() & !HVIP_VSTIP);
                g.sepc = sepc + 4;
                TRAP_ROT_SET_TIMER
            }
            SBI_EID_SRST if g.regs[16] == SBI_FID_SRST_RESET => TRAP_ROT_SRST,
            other => {
                alert_str("[hivebase] guest ");
                alert_str(g.name_str());
                alert_str(" unknown VS ecall a7=");
                alert_hex(other);
                alert_str(" -> Dead\n");
                g.state = GuestState::Dead;
                TRAP_TERMINATE
            }
        },
        other => {
            alert_str("[hivebase] guest ");
            alert_str(g.name_str());
            alert_str(" fatal trap scause=");
            alert_hex(other);
            alert_str(", sepc=");
            alert_hex(sepc);
            alert_str(", stval=");
            alert_hex(stval);
            alert_str(" -> Dead\n");
            g.state = GuestState::Dead;
            TRAP_TERMINATE
        }
    }
}

#[no_mangle]
extern "C" fn hs_unexpected_trap(scause: usize, sepc: usize) -> ! {
    alert_str("[hivebase] PANIC: unexpected HS trap scause=");
    alert_hex(scause);
    alert_str(", sepc=");
    alert_hex(sepc);
    alert_str("\n");
    halt();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::MAX_HARTS;
    use crate::lifecycle;
    use crate::sched;
    use crate::workspace;

    const INTR_BIT: usize = 1 << (usize::BITS - 1);

    struct TrapTestEnv {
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

    impl TrapTestEnv {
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
    }

    impl Drop for TrapTestEnv {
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
    fn hs_trap_handles_ssoft_fg_wake_in_place_and_sext_cleanly() {
        workspace::with_test_lock(|| {
            let _env = TrapTestEnv::enter();

            let mut ctx = GuestContext::new();
            ctx.handle = 0;
            ctx.state = GuestState::Running { hart: 0 };
            ctx.name_ptr = b"ws-a".as_ptr();
            ctx.name_len = 4;
            lifecycle::test_set_slot(0, true, ctx);
            workspace::register(0, 0);
            workspace::mark_interactive(0);
            workspace::set_foreground(0);

            let g_ptr = unsafe { lifecycle::ctx_mut(0).unwrap() as *mut GuestContext };

            // 1. Cross-hart UART RX wake via SSOFT: injects HVIP_VSTIP and resumes guest in place (0).
            assert_eq!(
                workspace::wake_foreground_for_rx(1),
                workspace::FgWakeOutcome::RunningRemote(0)
            );
            let ret_wake = hs_trap_handle(g_ptr, INTR_BIT | INTR_CAUSE_SSOFT, 0x8500_1000, 0, 0);
            assert_eq!(ret_wake, 0);
            assert_eq!(lifecycle::ctx(0).unwrap().saved_hvip & HVIP_VSTIP, HVIP_VSTIP);
            assert_eq!(
                lifecycle::ctx(0).unwrap().state,
                GuestState::Running { hart: 0 }
            );

            // 2. Ordinary preemption IPI (no FG_RX_WAKE) still rotates with TRAP_ROT_STIP.
            let ret_preempt = hs_trap_handle(g_ptr, INTR_BIT | INTR_CAUSE_SSOFT, 0x8500_1000, 0, 0);
            assert_eq!(ret_preempt, TRAP_ROT_STIP);

            // 3. Concurrent freeze racing with FG_RX_WAKE forces TRAP_ROT_STIP (never misses preemption).
            assert_eq!(
                workspace::wake_foreground_for_rx(1),
                workspace::FgWakeOutcome::RunningRemote(0)
            );
            unsafe {
                (*g_ptr).frozen = true;
                (*g_ptr).saved_hvip = 0;
            }
            let ret_frozen = hs_trap_handle(g_ptr, INTR_BIT | INTR_CAUSE_SSOFT, 0x8500_1000, 0, 0);
            assert_eq!(ret_frozen, TRAP_ROT_STIP);
            assert_eq!(lifecycle::ctx(0).unwrap().saved_hvip & HVIP_VSTIP, HVIP_VSTIP);
            unsafe {
                (*g_ptr).frozen = false;
                (*g_ptr).saved_hvip = 0;
            }

            // 4. INTR_CAUSE_SEXT (cause 9) is recognized cleanly (never kills guest) and injects HVIP_VSTIP when woken.
            assert_eq!(
                workspace::wake_foreground_for_rx(0),
                workspace::FgWakeOutcome::RunningSelf
            );
            let ret_sext = hs_trap_handle(g_ptr, INTR_BIT | INTR_CAUSE_SEXT, 0x8500_1000, 0, 0);
            assert_eq!(ret_sext, 0);
            assert_eq!(lifecycle::ctx(0).unwrap().saved_hvip & HVIP_VSTIP, HVIP_VSTIP);
            assert_eq!(
                lifecycle::ctx(0).unwrap().state,
                GuestState::Running { hart: 0 }
            );
        });
    }
}
