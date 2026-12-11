//! 多核（SMP）副 hart 唤醒、HS 自旋临界区、跨核 IPI 广播与低功耗 `wfi` 休眠（SBI HSM + IPI）。

use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
#[cfg(target_arch = "riscv64")]
use sbi_rt::HartMask;

#[cfg(target_arch = "riscv64")]
use crate::klog::{boot_dec, boot_str};
use crate::context::{this_hart, MAX_HARTS};
#[cfg(target_arch = "riscv64")]
use crate::context::HOST_FRAMES;

const NONE: usize = usize::MAX;

static INIT_HART: AtomicUsize = AtomicUsize::new(NONE);
static KICK: AtomicUsize = AtomicUsize::new(0);
static SECONDARY_STARTED: AtomicUsize = AtomicUsize::new(0);
static SECONDARY_MASK: AtomicUsize = AtomicUsize::new(0);
static ONLINE_MASK: AtomicUsize = AtomicUsize::new(0);
static SECONDARY_ONLINE: AtomicUsize = AtomicUsize::new(0);
static BOOT_READY: AtomicBool = AtomicBool::new(false);
static HALT_REAL: AtomicUsize = AtomicUsize::new(0);
static HALT_ACK: AtomicUsize = AtomicUsize::new(0);
static HS_LOCK: AtomicBool = AtomicBool::new(false);

/// HS 元数据短临界区锁（中断关闭以防同 hart 重入，绝不跨 `_enter_guest` 持有）。
#[inline]
pub fn with_hs_lock<R>(f: impl FnOnce() -> R) -> R {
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
    while HS_LOCK
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop();
    }
    let out = f();
    HS_LOCK.store(false, Ordering::Release);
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

#[cfg(target_arch = "riscv64")]
extern "C" {
    fn _start_secondary();
}

pub fn claim_init_hart(hartid: usize) -> bool {
    let claimed = INIT_HART
        .compare_exchange(NONE, hartid, Ordering::AcqRel, Ordering::Acquire)
        .is_ok();
    if claimed && hartid < MAX_HARTS {
        ONLINE_MASK.fetch_or(1usize << hartid, Ordering::AcqRel);
    }
    claimed
}

pub fn init_hart_id() -> usize {
    INIT_HART.load(Ordering::Acquire)
}

pub fn secondary_started() -> usize {
    SECONDARY_STARTED.load(Ordering::Acquire)
}

pub fn online_mask() -> usize {
    ONLINE_MASK.load(Ordering::Acquire)
}

pub fn online_harts() -> usize {
    (ONLINE_MASK.load(Ordering::Acquire).count_ones() as usize).max(1)
}

pub fn online_complete() -> bool {
    SECONDARY_ONLINE.load(Ordering::Acquire) >= SECONDARY_STARTED.load(Ordering::Acquire)
}

pub fn boot_ready() -> bool {
    BOOT_READY.load(Ordering::Acquire)
}

pub fn mark_boot_ready() {
    BOOT_READY.store(true, Ordering::Release);
}

pub fn halt_requested() -> bool {
    HALT_REAL.load(Ordering::Acquire) != 0
}

pub fn kick_mask(mask: usize) {
    if mask == 0 {
        return;
    }
    #[cfg(target_arch = "riscv64")]
    {
        let _ = sbi_rt::send_ipi(HartMask::from_mask_base(mask, 0));
    }
    #[cfg(not(target_arch = "riscv64"))]
    let _ = mask;
}

pub fn kick_hart(hart: usize) {
    if hart == this_hart() || hart >= MAX_HARTS {
        return;
    }
    kick_mask(1usize << hart);
}

/// 向除 `self_hart` 外的全部在线 hart 发送 S 态 IPI（双向对称唤醒，副核亦可唤醒主核）。
pub fn kick_other_harts(self_hart: usize) {
    let self_bit = if self_hart < usize::BITS as usize {
        1usize << self_hart
    } else {
        0
    };
    let mask = ONLINE_MASK.load(Ordering::Acquire) & !self_bit;
    kick_mask(mask);
}

/// 向全部已启动的在线副核发送 S 态 IPI（用于有序关机停靠）。
pub fn kick_secondaries() {
    let me = this_hart();
    let self_bit = if me < usize::BITS as usize {
        1usize << me
    } else {
        0
    };
    let mask = SECONDARY_MASK.load(Ordering::Acquire) & !self_bit;
    kick_mask(mask);
}

#[cfg(test)]
pub(crate) fn test_set_online_mask(mask: usize) -> usize {
    ONLINE_MASK.swap(mask, Ordering::AcqRel)
}

/// 清除当前 hart 挂起的 S 态软件中断（`sip.SSIP`）。
#[inline]
pub fn clear_ssip() {
    #[cfg(target_arch = "riscv64")]
    unsafe {
        core::arch::asm!(
            "csrc sip, {b}",
            b = in(reg) crate::trap::SIE_SSIE,
            options(nomem, nostack)
        );
    }
}

/// HS 态低功耗 `wfi` 休眠（要求 `sstatus.SIE == 0`、`sscratch == 0`）：
/// - `Some(deadline)`：设置 HS S-timer 至 `deadline`，由 `STIP`、`SSIP`（IPI）或 `init_hart` 上的 `SEIP`（PLIC UART0 IRQ 10）唤醒；
/// - `None`：真无滴答休眠（`stimecmp == u64::MAX` 且屏蔽 `SIE_STIE`），仅保留 `SIE_SSIE`（以及 `init_hart` 的 `SIE_SEIE`），
///   空闲 0 时钟中断并在按键抵达时 < 1 ms 瞬时唤醒。
///
/// 调用方必须在检查唤醒条件**之前**先执行 [`clear_ssip`]，从而在检查与 `wfi` 之间并发到达的
/// IPI 保持在 `sip.SSIP` 中使 `wfi` 立即作为 NOP 返回，杜绝 lost-wakeup；
/// `SEIP` 为 PLIC 电平触发，在 `sstatus.SIE == 0` 下同样直接唤醒 `wfi` 并在返回前由本函数完成认领、排空与完成。
#[cfg(target_arch = "riscv64")]
pub fn hs_wfi_sleep(timer_deadline: Option<u64>) {
    let hart_id = this_hart();
    let is_init = hart_id == init_hart_id();
    let ext_bit = if is_init { crate::trap::SIE_SEIE } else { 0 };
    unsafe {
        core::arch::asm!(
            "csrc sstatus, {sie}",
            sie = in(reg) 2usize,
            options(nomem, nostack)
        );
    }
    match timer_deadline.filter(|&d| d != u64::MAX) {
        Some(deadline) => {
            let _ = sbi_rt::set_timer(deadline);
            unsafe {
                core::arch::asm!(
                    "csrs sie, {mask}",
                    "wfi",
                    mask = in(reg) (crate::trap::SIE_STIE | crate::trap::SIE_SSIE | ext_bit),
                    options(nomem, nostack)
                );
            }
            let _ = sbi_rt::set_timer(u64::MAX);
        }
        None => {
            let _ = sbi_rt::set_timer(u64::MAX);
            unsafe {
                core::arch::asm!(
                    "csrc sie, {stie}",
                    "csrs sie, {wake}",
                    "wfi",
                    "csrs sie, {stie}",
                    stie = in(reg) crate::trap::SIE_STIE,
                    wake = in(reg) (crate::trap::SIE_SSIE | ext_bit),
                    options(nomem, nostack)
                );
            }
        }
    }
    clear_ssip();
    if is_init && (crate::csr::read_sip() & crate::trap::SIE_SEIE) != 0 {
        let _ = crate::plic::handle_external_irq(hart_id);
    }
}

#[cfg(target_arch = "riscv64")]
pub fn bringup_secondary() {
    let self_id = init_hart_id();
    let start = _start_secondary as *const () as usize;
    let mut started = 0usize;
    let mut mask = 0usize;
    for h in 0..MAX_HARTS {
        if h == self_id {
            continue;
        }
        if sbi_rt::hart_start(h, start, 0).is_ok() {
            started += 1;
            mask |= 1 << h;
            let _ = sbi_rt::send_ipi(HartMask::from_mask_base(1 << h, 0));
            KICK.store(h + 1, Ordering::Release);
        }
    }
    SECONDARY_MASK.store(mask, Ordering::Release);
    let self_bit = if self_id < MAX_HARTS {
        1usize << self_id
    } else {
        0
    };
    ONLINE_MASK.store(mask | self_bit, Ordering::Release);
    SECONDARY_STARTED.store(started, Ordering::Release);
    boot_str("[hivebase] smp: init hart ");
    boot_dec(self_id);
    boot_str(", secondary started = ");
    boot_dec(started);
    boot_str(", online harts = ");
    boot_dec(online_harts());
    boot_str("\n");
}

#[cfg(target_arch = "riscv64")]
pub fn park_secondary_forever() -> ! {
    let _ = sbi_rt::set_timer(u64::MAX);
    unsafe {
        core::arch::asm!(
            "csrc sstatus, {sie}",
            "csrw sie, zero",
            sie = in(reg) 2usize,
            options(nomem, nostack)
        );
    }
    HALT_ACK.fetch_add(1, Ordering::AcqRel);
    loop {
        unsafe {
            core::arch::asm!("wfi", options(nomem, nostack));
        }
    }
}

#[cfg(target_arch = "riscv64")]
pub fn start_secondary(hartid: usize) -> ! {
    loop {
        let sip: usize;
        unsafe {
            core::arch::asm!("csrr {s}, sip", s = out(reg) sip, options(nomem, nostack));
        }
        if sip & 2 != 0 || KICK.load(Ordering::Acquire) != 0 {
            if sip & 2 != 0 {
                unsafe {
                    core::arch::asm!("csrc sip, {b}", b = in(reg) 2, options(nomem, nostack));
                }
            }
            break;
        }
        core::hint::spin_loop();
    }
    crate::plic::init_hart(hartid);
    crate::trap::configure_traps();
    if hartid < MAX_HARTS {
        unsafe {
            HOST_FRAMES[hartid].words[3] = hartid;
        }
    }
    SECONDARY_ONLINE.fetch_add(1, Ordering::AcqRel);
    crate::rpc::prove_rpc(hartid);
    crate::run_hart_scheduler(hartid, false);
    park_secondary_forever()
}

pub fn halt_secondaries() {
    let need = secondary_started();
    if need == 0 {
        return;
    }
    HALT_REAL.store(1, Ordering::Release);
    kick_secondaries();
    for _ in 0..8_000_000 {
        if HALT_ACK.load(Ordering::Acquire) >= need {
            break;
        }
        core::hint::spin_loop();
    }
}
