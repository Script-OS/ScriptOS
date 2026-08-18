//! S2-1：副 hart 唤醒链（HSM `hart_start` + SBI IPI）。
//!
//! 固件 boot hart 由 QEMU BootROM 竞速决定（PLAN D57 平台事实②），
//! 不一定是 hart 0。第一个进入 payload 的 hart 做全局 init（R11），
//! 再 HSM 拉起其余 hart。副 hart 进 HS 后停靠——S2-2 才进
//! `run_rotation`（HOST_FRAME 尚未 per-hart）。
//! `-smp 1`：`hart_start` 失败 → 一行跳过，场景链零变化。

use crate::console::{putstr, putstr_record};
use core::sync::atomic::{AtomicUsize, Ordering};
use sbi_rt::HartMask;

const MAX_HARTS: usize = 4;
const NONE: usize = usize::MAX;

static INIT_HART: AtomicUsize = AtomicUsize::new(NONE);
/// init hart 在 send_ipi 之后置位。QEMU 11 + Prototyper 实测：
/// `send_ipi` 返回 success，但副 hart 在 SIE=0 下读 sip.SSIP 恒 0
/// （开 SIE 需 stvec，属 S2-4）。S2-1 唤醒可见性 = 本旗 + entered 行。
static KICK: AtomicUsize = AtomicUsize::new(0);

extern "C" {
    fn _start_secondary();
}

/// 第一个调用者成为 init hart。其余（HSM 拉起）返回 false。
pub fn claim_init_hart(hartid: usize) -> bool {
    INIT_HART
        .compare_exchange(NONE, hartid, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
}

fn init_hart_id() -> usize {
    INIT_HART.load(Ordering::Acquire)
}

/// init hart 在共享设备 init（trap + UART FIFO + 分配器）之后调用。
pub fn bringup_secondary() {
    let self_id = init_hart_id();
    let start = _start_secondary as usize;
    let mut started = 0usize;
    for h in 0..MAX_HARTS {
        if h == self_id {
            continue;
        }
        let ret = sbi_rt::hart_start(h, start, 0);
        if !ret.is_ok() {
            continue;
        }
        started += 1;
        if h == 1 {
            putstr_record("[hivebase] S2-1 hart_start hart 1 -> error 0\n");
        }
        let ipi = sbi_rt::send_ipi(HartMask::from_mask_base(1 << h, 0));
        KICK.store(h + 1, Ordering::Release);
        if ipi.is_ok() && h == 1 {
            putstr_record("[hivebase] S2-1 send_ipi hart 1 -> error 0\n");
        }
    }
    if started == 0 {
        putstr("[hivebase] S2-1 hart_start skipped (no secondary — -smp 1 or HSM rejected)\n");
    }
}

/// 副 hart：等 SSIP（忙等——QEMU WFI 在 SIE=0 时不因 pending SSIP 返回）→ 停靠。
pub fn start_secondary(hartid: usize) -> ! {
    match hartid {
        0 => putstr_record("[hivebase] hart 0: entered HS (S2-1)\n"),
        1 => putstr_record("[hivebase] hart 1: entered HS (S2-1)\n"),
        2 => putstr_record("[hivebase] hart 2: entered HS (S2-1)\n"),
        _ => putstr_record("[hivebase] hart ?: entered HS (S2-1)\n"),
    }
    loop {
        let sip: usize;
        unsafe {
            core::arch::asm!("csrr {s}, sip", s = out(reg) sip, options(nomem, nostack));
        }
        let kicked = KICK.load(Ordering::Acquire) != 0;
        if sip & 2 != 0 || kicked {
            if sip & 2 != 0 {
                unsafe {
                    core::arch::asm!("csrc sip, {b}", b = in(reg) 2, options(nomem, nostack));
                }
            }
            match hartid {
                0 => putstr_record("[hivebase] hart 0: kick received (S2-1)\n"),
                1 => putstr_record("[hivebase] hart 1: kick received (S2-1)\n"),
                2 => putstr_record("[hivebase] hart 2: kick received (S2-1)\n"),
                _ => putstr_record("[hivebase] hart ?: kick received (S2-1)\n"),
            }
            break;
        }
        core::hint::spin_loop();
    }
    crate::console::halt();
}
