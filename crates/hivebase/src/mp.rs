//! S2-1/S2-2：副 hart 唤醒链（HSM `hart_start` + SBI IPI）+ per-hart 锚定。
//!
//! 固件 boot hart 由 QEMU BootROM 竞速决定（PLAN D57 平台事实②），
//! 不一定是 hart 0。第一个进入 payload 的 hart 做全局 init（R11），
//! 再 HSM 拉起其余 hart。副 hart 进 HS 后证明本 hart 的 `HOST_FRAMES`
//! 槽可写再停靠——S2-3 才进 `run_rotation`（状态机 `Running(hart)` 未
//! 启用；双 hart 同跑同一 guest = K210 double-run）。
//! `-smp 1`：inventory 中没有 secondary，因而不发出 HSM 请求；不是把启动失败
//! 当作单 hart profile。

use crate::console::{putdec, puthex, putstr, putstr_record};
use crate::context::{this_hart, HOST_FRAMES, MAX_HARTS};
use crate::platform::PlatformInventory;
use core::sync::atomic::{AtomicUsize, Ordering};
use sbi_rt::HartMask;
const NONE: usize = usize::MAX;

static INIT_HART: AtomicUsize = AtomicUsize::new(NONE);
/// init hart 在 send_ipi 之后置位。QEMU 11 + Prototyper 实测：
/// `send_ipi` 返回 success，但副 hart 在 SIE=0 下读 sip.SSIP 恒 0
/// （开 SIE 需 stvec，属 S2-4）。S2-1 唤醒可见性 = 本旗 + entered 行。
static KICK: AtomicUsize = AtomicUsize::new(0);
static SECONDARY_STARTED: AtomicUsize = AtomicUsize::new(0);
/// D121 execution-profile projection of the immutable DTB enabled-hart set.
static ENABLED_HART_MASK: AtomicUsize = AtomicUsize::new(0);
/// Harts that have reached the HS per-hart frame path. The init hart is published at admission.
static ONLINE_HART_MASK: AtomicUsize = AtomicUsize::new(0);
/// S2-5：0=闲、1=演习停靠（ack 后继续 park）、2=真关机（ack 后 WFI）。
const HALT_IDLE: usize = 0;
const HALT_DRILL: usize = 1;
const HALT_REAL: usize = 2;
static HALT_REQ: AtomicUsize = AtomicUsize::new(HALT_IDLE);
static HALT_ACK: AtomicUsize = AtomicUsize::new(0);

extern "C" {
    fn _start_secondary();
}

/// 第一个调用者成为 init hart。其余（HSM 拉起）返回 false。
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

pub fn adopt_inventory(inventory: &PlatformInventory) -> Result<(), ()> {
    let init = init_hart_id();
    let mask = inventory
        .enabled_hart_mask(MAX_HARTS, init)
        .map_err(|_| ())?;
    ENABLED_HART_MASK
        .compare_exchange(0, mask, Ordering::AcqRel, Ordering::Acquire)
        .map_err(|_| ())?;
    ONLINE_HART_MASK.store(1usize << init, Ordering::Release);
    putstr("[hivebase] D121 hart inventory: ");
    putdec(mask.count_ones() as usize);
    putstr(" enabled, mask ");
    puthex(mask);
    putstr("\n");
    Ok(())
}

fn enabled_hart_mask() -> usize {
    ENABLED_HART_MASK.load(Ordering::Acquire)
}

fn expected_secondary_mask() -> usize {
    enabled_hart_mask() & !(1usize << init_hart_id())
}

pub fn online_complete() -> bool {
    let enabled = enabled_hart_mask();
    enabled != 0 && ONLINE_HART_MASK.load(Ordering::Acquire) == enabled
}

pub fn report_online() {
    let enabled = enabled_hart_mask();
    let online = ONLINE_HART_MASK.load(Ordering::Acquire);
    putstr("[hivebase] D121 hart online: ");
    putdec(online.count_ones() as usize);
    putstr("/");
    putdec(enabled.count_ones() as usize);
    putstr(", enabled mask ");
    puthex(enabled);
    putstr(", online mask ");
    puthex(online);
    putstr("\n");
}

/// R3：跨 hart 唤醒。本 hart 或非法 id = no-op。SIE=0 下 sip.SSIP 不可见，
/// 调用方另用共享旗/忙等（S2-1 KICK、S2-4 槽状态）。
pub fn kick_hart(hart: usize) {
    if hart == this_hart() || hart >= MAX_HARTS || enabled_hart_mask() & (1usize << hart) == 0 {
        return;
    }
    let _ = sbi_rt::send_ipi(HartMask::from_mask_base(1 << hart, 0));
}

/// init hart 在共享设备 init（trap + UART FIFO + 分配器）之后调用。
pub fn bringup_secondary() -> bool {
    let self_id = init_hart_id();
    let enabled = enabled_hart_mask();
    if enabled == 0 || self_id >= MAX_HARTS || enabled & (1usize << self_id) == 0 {
        return false;
    }
    let start = _start_secondary as usize;
    let mut started = 0usize;
    for h in 0..MAX_HARTS {
        if h == self_id || enabled & (1usize << h) == 0 {
            continue;
        }
        let ret = sbi_rt::hart_start(h, start, 0);
        if !ret.is_ok() {
            putstr("[hivebase] D121 enabled hart_start FAILED\n");
            return false;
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
    SECONDARY_STARTED.store(started, Ordering::Release);
    if started == 0 {
        putstr("[hivebase] S2-1 hart_start skipped (DTB enabled set contains only init hart)\n");
    }
    true
}

/// 副 hart：等 SSIP（忙等——QEMU WFI 在 SIE=0 时不因 pending SSIP 返回）→ 停靠。
pub fn start_secondary(hartid: usize) -> ! {
    if hartid >= MAX_HARTS || enabled_hart_mask() & (1usize << hartid) == 0 {
        putstr_record("[hivebase] D121 unexpected secondary hart FAILED\n");
        crate::console::halt();
    }
    match hartid {
        0 => putstr_record("[hivebase] hart 0: entered HS (S2-1)\n"),
        1 => putstr_record("[hivebase] hart 1: entered HS (S2-1)\n"),
        2 => putstr_record("[hivebase] hart 2: entered HS (S2-1)\n"),
        3 => putstr_record("[hivebase] hart 3: entered HS (S2-1)\n"),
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
                3 => putstr_record("[hivebase] hart 3: kick received (S2-1)\n"),
                _ => putstr_record("[hivebase] hart ?: kick received (S2-1)\n"),
            }
            break;
        }
        core::hint::spin_loop();
    }
    prove_host_frame();
    ONLINE_HART_MASK.fetch_or(1usize << hartid, Ordering::AcqRel);
    crate::rpc::prove_rpc(hartid);
    park_secondary(hartid);
}

/// 副 hart 停靠：忙等 HALT_REQ（SIE=0 下 WFI 看不到旗）。
fn park_secondary(hartid: usize) -> ! {
    let mut acked = false;
    loop {
        let req = HALT_REQ.load(Ordering::Acquire);
        if req == HALT_IDLE {
            acked = false;
        } else if !acked {
            match hartid {
                0 => putstr_record("[hivebase] S2-5 halt ack hart 0\n"),
                1 => putstr_record("[hivebase] S2-5 halt ack hart 1\n"),
                2 => putstr_record("[hivebase] S2-5 halt ack hart 2\n"),
                3 => putstr_record("[hivebase] S2-5 halt ack hart 3\n"),
                _ => putstr_record("[hivebase] S2-5 halt ack hart ?\n"),
            }
            // Publish only after the complete record is serialized. The init hart uses this bit
            // as a barrier before emitting the generation-level online/quorum evidence.
            HALT_ACK.fetch_or(1 << hartid, Ordering::AcqRel);
            acked = true;
        }
        if req == HALT_REAL {
            crate::console::halt();
        }
        core::hint::spin_loop();
    }
}

fn wait_halt_acks() -> bool {
    let need = expected_secondary_mask();
    if need == 0 {
        return true;
    }
    for _ in 0..4_000_000 {
        let ack = HALT_ACK.load(Ordering::Acquire);
        if ack & need == need {
            return true;
        }
        core::hint::spin_loop();
    }
    false
}

/// S2-5 演习：广播停靠、收齐 ack、清请求。不 SRST。`-smp 1` 直接返回。
pub fn prove_halt_quorum() -> bool {
    if secondary_started() == 0 {
        return online_complete();
    }
    HALT_ACK.store(0, Ordering::Release);
    HALT_REQ.store(HALT_DRILL, Ordering::Release);
    let expected = expected_secondary_mask();
    for h in 0..MAX_HARTS {
        if expected & (1usize << h) != 0 {
            kick_hart(h);
        }
    }
    if !wait_halt_acks() {
        return false;
    }
    HALT_REQ.store(HALT_IDLE, Ordering::Release);
    putstr_record("[hivebase] S2-5 halt quorum ok\n");
    true
}

/// 真关机前：广播 HALT_REAL，等副 hart ack，再由调用方 `system_reset`。
pub fn halt_secondaries_for_srst() {
    if secondary_started() == 0 {
        return;
    }
    HALT_ACK.store(0, Ordering::Release);
    HALT_REQ.store(HALT_REAL, Ordering::Release);
    let expected = expected_secondary_mask();
    for h in 0..MAX_HARTS {
        if expected & (1usize << h) != 0 {
            kick_hart(h);
        }
    }
    if !wait_halt_acks() {
        putstr_record("[hivebase] D121 secondary halt quorum FAILED\n");
        crate::console::halt();
    }
}

/// S2-2：写/回读本 hart 的 `HOST_FRAMES` 槽（words[16] 在未进 guest 时闲置）。
pub fn prove_host_frame() {
    let hartid = this_hart();
    if hartid >= MAX_HARTS {
        return;
    }
    let canary = 0x5322_F1A0usize.wrapping_add(hartid);
    let back = unsafe {
        HOST_FRAMES[hartid].words[16] = canary;
        HOST_FRAMES[hartid].words[16]
    };
    if back != canary {
        putstr_record("[hivebase] S2-2 host_frame FAIL\n");
        return;
    }
    match hartid {
        0 => putstr_record("[hivebase] S2-2 host_frame hart 0 ok\n"),
        1 => putstr_record("[hivebase] S2-2 host_frame hart 1 ok\n"),
        2 => putstr_record("[hivebase] S2-2 host_frame hart 2 ok\n"),
        3 => putstr_record("[hivebase] S2-2 host_frame hart 3 ok\n"),
        _ => putstr_record("[hivebase] S2-2 host_frame hart ? ok\n"),
    }
}
