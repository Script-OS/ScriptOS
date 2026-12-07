//! 多核（SMP）副 hart 唤醒、HS 自旋临界区与并行计算 Workspace 调度执行（SBI HSM + IPI）。

use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
#[cfg(target_arch = "riscv64")]
use sbi_rt::HartMask;

#[cfg(target_arch = "riscv64")]
use crate::console::{putdec, putstr};
use crate::context::{this_hart, MAX_HARTS};
#[cfg(target_arch = "riscv64")]
use crate::context::HOST_FRAMES;

const NONE: usize = usize::MAX;

static INIT_HART: AtomicUsize = AtomicUsize::new(NONE);
static KICK: AtomicUsize = AtomicUsize::new(0);
static SECONDARY_STARTED: AtomicUsize = AtomicUsize::new(0);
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

#[cfg(target_arch = "riscv64")]
pub fn bringup_secondary() {
    let self_id = init_hart_id();
    let start = _start_secondary as *const () as usize;
    let mut started = 0usize;
    for h in 0..MAX_HARTS {
        if h == self_id {
            continue;
        }
        if sbi_rt::hart_start(h, start, 0).is_ok() {
            started += 1;
            let _ = sbi_rt::send_ipi(HartMask::from_mask_base(1 << h, 0));
            KICK.store(h + 1, Ordering::Release);
        }
    }
    SECONDARY_STARTED.store(started, Ordering::Release);
    putstr("[hivebase] smp: init hart ");
    putdec(self_id);
    putstr(", secondary started = ");
    putdec(started);
    putstr("\n");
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

/// 副核（Hart 1+）并行计算工作循环：认领非 MMIO 动态计算 Workspace（`ws 2..7`）并以 VS 模式并发执行。
#[cfg(target_arch = "riscv64")]
fn run_secondary_worker(hartid: usize) -> ! {
    let mut last_ws = 1usize;
    loop {
        if HALT_REAL.load(Ordering::Acquire) != 0 {
            let _ = sbi_rt::set_timer(u64::MAX);
            HALT_ACK.fetch_add(1, Ordering::AcqRel);
            loop {
                unsafe {
                    core::arch::asm!("wfi", options(nomem, nostack));
                }
            }
        }
        if let Some((ws_id, handle)) =
            crate::sched::claim_next_compute_guest(last_ws, hartid as u8)
        {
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
        } else {
            core::hint::spin_loop();
        }
    }
}

pub fn halt_secondaries() {
    let need = secondary_started();
    if need == 0 {
        return;
    }
    HALT_REAL.store(1, Ordering::Release);
    for h in 0..MAX_HARTS {
        if h != init_hart_id() {
            kick_hart(h);
        }
    }
    for _ in 0..8_000_000 {
        if HALT_ACK.load(Ordering::Acquire) >= need {
            break;
        }
        core::hint::spin_loop();
    }
}
