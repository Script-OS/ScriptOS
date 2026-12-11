//! HS 级 Trap 分发（S-timer 虚拟化、VS SBI 控制台/时钟/关机转发、Workspace 操作与 G 阶段越界遏制）。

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
const HVIP_VSTIP: usize = 1 << 6;
pub(crate) const SIE_SSIE: usize = 1 << 1;
pub(crate) const SIE_STIE: usize = 1 << 5;

pub const TRAP_TERMINATE: usize = 1;
pub const TRAP_ROT_SET_TIMER: usize = 2;
pub const TRAP_ROT_STIP: usize = 3;
pub const TRAP_ROT_SRST: usize = 4;

/// VU 非法指令(2)、VU ecall(8) 与 VS 页错误(12/13/15) 委派给 VS 微内核处理；
/// VS 定时器中断(bit6) 经 hideleg 注入 VS。
const HEDELEG_DEFAULT: usize = (1 << 2) | (1 << 8) | (1 << 12) | (1 << 13) | (1 << 15);
const HIDELEG_DEFAULT: usize = 1 << 6;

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
            mask = in(reg) (SIE_STIE | SIE_SSIE),
            options(nomem, nostack, preserves_flags)
        );
    }
}

#[cfg(target_arch = "riscv64")]
pub unsafe fn run_guest(ctx: &mut GuestContext) -> usize {
    csr::write_hgatp(hgatp_value(ctx.hgatp_root));
    csr::write_hvip((csr::read_hvip() & !HVIP_VSTIP) | ctx.saved_hvip);
    let hart = this_hart();
    if hart < crate::context::MAX_HARTS {
        CURRENT_GUESTS[hart] = ctx as *mut GuestContext as usize;
        ctx.host_hart = hart;
    }
    let code = _enter_guest(ctx);
    ctx.saved_hvip = csr::read_hvip() & HVIP_VSTIP;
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
        if cause == INTR_CAUSE_SSOFT {
            crate::mp::clear_ssip();
            crate::rpc::poll();
            return 0;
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
                if let Some(ws_id) = crate::workspace::ws_id_of_handle(g.handle) {
                    if ws_id == crate::workspace::foreground() {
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
                let c = if crate::workspace::this_hart_may_touch_uart()
                    && crate::workspace::is_foreground_host_hart()
                {
                    crate::console::getchar_fg(crate::workspace::foreground())
                } else {
                    usize::MAX
                };
                g.regs[10] = c;
                g.sepc = sepc + 4;
                if crate::console::take_hotkey_switched() {
                    TRAP_ROT_STIP
                } else {
                    0
                }
            }
            ECALL_WS_OPS => {
                let op = g.regs[10];
                let prev_fg = crate::workspace::foreground();
                let (err, data) = if let Some(local) =
                    crate::workspace::ws_dispatch_local(op, g.regs[11], g.regs[12], g.regs[13])
                {
                    local
                } else {
                    crate::rpc::call(crate::rpc::OP_WS, op, g.regs[11], g.regs[12])
                };
                g.regs[10] = err;
                g.regs[11] = data;
                g.sepc = sepc + 4;
                let hotkey_switched = crate::console::take_hotkey_switched();
                if hotkey_switched
                    || (op == shared::WS_OP_SWITCH as usize
                        && err == shared::Error::Success as usize
                        && crate::workspace::foreground() != prev_fg)
                {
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
