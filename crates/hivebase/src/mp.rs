//! 多核（SMP）副 hart 唤醒、HS 自旋临界区与并行计算 Workspace 调度执行（SBI HSM + IPI）。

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
static SECONDARY_ONLINE: AtomicUsize = AtomicUsize::new(0);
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
    INIT_HART
        .compare_exchange(NONE, hartid, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
}

pub fn init_hart_id() -> usize {
    INIT_HART.load(Ordering::Acquire)
}

pub fn secondary_started() -> usize {
    SECONDARY_STARTED.load(Ordering::Acquire)
}

pub fn online_complete() -> bool {
    SECONDARY_ONLINE.load(Ordering::Acquire) >= SECONDARY_STARTED.load(Ordering::Acquire)
}

pub fn kick_hart(hart: usize) {
    if hart == this_hart() || hart >= MAX_HARTS {
        return;
    }
    #[cfg(target_arch = "riscv64")]
    {
        let _ = sbi_rt::send_ipi(HartMask::from_mask_base(1 << hart, 0));
    }
}

/// 向全部已启动的在线副核发送 S 态 IPI（唤醒处于 HS `wfi` 休眠的副核工作循环）。
pub fn kick_secondaries() {
    let me = this_hart();
    let self_bit = if me < usize::BITS as usize {
        1usize << me
    } else {
        0
    };
    let mask = SECONDARY_MASK.load(Ordering::Acquire) & !self_bit;
    if mask == 0 {
        return;
    }
    #[cfg(target_arch = "riscv64")]
    {
        let _ = sbi_rt::send_ipi(HartMask::from_mask_base(mask, 0));
    }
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
/// - `Some(deadline)`：设置 HS S-timer 至 `deadline`，由 `STIP` 或 `SSIP`（IPI）唤醒；
/// - `None`：关闭 HS S-timer（`u64::MAX`）并仅保留 `SIE_SSIE`，纯由 IPI 唤醒。
///
/// 调用方必须在检查唤醒条件**之前**先执行 [`clear_ssip`]，从而在检查与 `wfi` 之间并发到达的
/// IPI 保持在 `sip.SSIP` 中使 `wfi` 立即作为 NOP 返回，杜绝 lost-wakeup。
#[cfg(target_arch = "riscv64")]
pub fn hs_wfi_sleep(timer_deadline: Option<u64>) {
    unsafe {
        core::arch::asm!(
            "csrc sstatus, {sie}",
            sie = in(reg) 2usize,
            options(nomem, nostack)
        );
    }
    match timer_deadline {
        Some(deadline) => {
            let _ = sbi_rt::set_timer(deadline);
            unsafe {
                core::arch::asm!(
                    "csrs sie, {mask}",
                    "wfi",
                    mask = in(reg) (crate::trap::SIE_STIE | crate::trap::SIE_SSIE),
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
                    "csrs sie, {ssie}",
                    "wfi",
                    "csrs sie, {stie}",
                    stie = in(reg) crate::trap::SIE_STIE,
                    ssie = in(reg) crate::trap::SIE_SSIE,
                    options(nomem, nostack)
                );
            }
        }
    }
    clear_ssip();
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
    SECONDARY_STARTED.store(started, Ordering::Release);
    boot_str("[hivebase] smp: init hart ");
    boot_dec(self_id);
    boot_str(", secondary started = ");
    boot_dec(started);
    boot_str("\n");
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
    crate::trap::configure_traps();
    if hartid < MAX_HARTS {
        unsafe {
            HOST_FRAMES[hartid].words[3] = hartid;
        }
    }
    SECONDARY_ONLINE.fetch_add(1, Ordering::AcqRel);
    crate::rpc::prove_rpc(hartid);
    run_secondary_worker(hartid)
}

/// 副核（Hart 1+）并行计算工作循环：认领非 MMIO 动态计算 Workspace（`ws 2..7`）并以 VS 模式并发执行；
/// 无立即可运行计算 Workspace 时按最早 `timer_deadline` 或纯 IPI 进入 HS `wfi` 休眠，消除空转。
#[cfg(target_arch = "riscv64")]
fn run_secondary_worker(hartid: usize) -> ! {
    let mut last_ws = 1usize;
    loop {
        // 先清 SSIP 再检查 HALT 与可运行池（Acquire/HS_LOCK 序列化），确保并发 IPI 绝不丢失唤醒。
        clear_ssip();
        if HALT_REAL.load(Ordering::Acquire) != 0 {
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
        let now = crate::csr::read_time() as u64;
        match crate::sched::claim_next_compute_guest(last_ws, hartid as u8, now) {
            crate::sched::ComputeSchedule::Run { ws_id, handle } => {
                let slice_deadline = (crate::csr::read_time() as u64).saturating_add(200_000);
                let _ = sbi_rt::set_timer(slice_deadline);
                unsafe {
                    if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
                        let _ = crate::trap::run_guest(ctx);
                    }
                }
                let _ = sbi_rt::set_timer(u64::MAX);
                crate::sched::release_compute_guest(ws_id, handle, hartid as u8);
                last_ws = ws_id;
            }
            crate::sched::ComputeSchedule::Sleep { next_deadline } => {
                hs_wfi_sleep(next_deadline);
            }
        }
    }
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
