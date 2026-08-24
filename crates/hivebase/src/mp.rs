//! S2-1/S2-2：副 hart 唤醒链（HSM `hart_start` + SBI IPI）+ per-hart 锚定；
//! C2 remote fence request/ack closure。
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

/// RFENCE 槽只由全局 `RFENCE_BUSY` owner 发布；目标 hart 以 Acquire 读取完整
/// 请求，执行 fence 后 Release ACK。超时不清槽/不释放 owner，防止失败请求被
/// 后续请求覆盖并伪装成成功。
const RFENCE_IDLE: usize = 0;
const RFENCE_REQUESTED: usize = 1;
const RFENCE_ACKED: usize = 2;
const RFENCE_FENCE_I: usize = 1;
const RFENCE_VVMA: usize = 2;
const RFENCE_VVMA_ASID: usize = 3;
const PAGE_SIZE: usize = 4096;
const MAX_TARGETED_FENCE_PAGES: usize = 64;
const RFENCE_ERR_FAILED: usize = (-1isize) as usize;
const RFENCE_ERR_INVALID_PARAM: usize = (-3isize) as usize;
const RFENCE_ERR_INVALID_ADDRESS: usize = (-5isize) as usize;
const MAX_VS_ASID: usize = u16::MAX as usize;
static RFENCE_BUSY: AtomicUsize = AtomicUsize::new(0);

struct RemoteFenceSlot {
    state: AtomicUsize,
    kind: AtomicUsize,
    hgatp: AtomicUsize,
    start: AtomicUsize,
    size: AtomicUsize,
    asid: AtomicUsize,
}

impl RemoteFenceSlot {
    const fn idle() -> Self {
        Self {
            state: AtomicUsize::new(RFENCE_IDLE),
            kind: AtomicUsize::new(0),
            hgatp: AtomicUsize::new(0),
            start: AtomicUsize::new(0),
            size: AtomicUsize::new(0),
            asid: AtomicUsize::new(0),
        }
    }
}

static RFENCE_SLOTS: [RemoteFenceSlot; MAX_HARTS] = [
    RemoteFenceSlot::idle(),
    RemoteFenceSlot::idle(),
    RemoteFenceSlot::idle(),
    RemoteFenceSlot::idle(),
];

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

/// 当前 C2/M1 的 immutable virtual-hart route 是 DTB enabled identity route；
/// C3 BootGeneration 接线后由 workspace CPU binding 替换此来源，RFENCE 协议
/// 本身不接受 guest 临时扩大 route。
fn admitted_rfence_targets(mask: usize, base: usize) -> Option<usize> {
    let enabled = enabled_hart_mask();
    let online = ONLINE_HART_MASK.load(Ordering::Acquire);
    if enabled == 0 || online != enabled {
        return None;
    }
    if base == usize::MAX {
        return Some(enabled);
    }
    if base >= MAX_HARTS {
        return None;
    }

    let mut bits = mask;
    let mut targets = 0usize;
    while bits != 0 {
        let offset = bits.trailing_zeros() as usize;
        let hart = base.checked_add(offset)?;
        if hart >= MAX_HARTS {
            return None;
        }
        targets |= 1usize << hart;
        bits &= bits - 1;
    }
    if targets & !enabled != 0 {
        return None;
    }
    Some(targets)
}

fn full_fence_range(start: usize, size: usize) -> bool {
    (start == 0 && size == 0) || size == usize::MAX
}

/// Convert an arbitrary byte range from the SBI ABI into the exact set of pages
/// touched by HFENCE.VVMA. `None` means either the ABI's full-address-space form
/// or an overflowing invalid range; callers distinguish those with
/// `full_fence_range`.
fn targeted_fence_pages(start: usize, size: usize) -> Option<(usize, usize)> {
    if full_fence_range(start, size) {
        return None;
    }
    if size == 0 {
        return Some((start & !(PAGE_SIZE - 1), 0));
    }
    let end = start.checked_add(size)?;
    let first = start & !(PAGE_SIZE - 1);
    let last = (end - 1) & !(PAGE_SIZE - 1);
    Some((first, (last - first) / PAGE_SIZE + 1))
}

fn valid_fence_range(start: usize, size: usize) -> bool {
    full_fence_range(start, size) || targeted_fence_pages(start, size).is_some()
}

#[inline]
fn execute_vvma(start: usize, size: usize, asid: Option<usize>) {
    let targeted = targeted_fence_pages(start, size);
    if full_fence_range(start, size)
        || targeted
            .map(|(_, pages)| pages > MAX_TARGETED_FENCE_PAGES)
            .unwrap_or(true)
    {
        unsafe {
            match asid {
                // LLVM's baseline riscv64 target omits +H and rejects the mnemonic. Keep
                // fixed a0/a1 operands explicit and encode the architected instruction:
                // HFENCE.VVMA base 0x22000073; rs2=a1 selects one VS ASID.
                Some(value) => core::arch::asm!(
                    ".word 0x22b00073",
                    in("a1") value,
                    options(nostack)
                ),
                None => core::arch::asm!(".word 0x22000073", options(nostack)),
            }
        }
        return;
    }
    let (mut address, pages) = targeted.unwrap();
    for page in 0..pages {
        unsafe {
            match asid {
                Some(value) => core::arch::asm!(
                    ".word 0x22b50073",
                    in("a0") address,
                    in("a1") value,
                    options(nostack)
                ),
                None => core::arch::asm!(
                    ".word 0x22050073",
                    in("a0") address,
                    options(nostack)
                ),
            }
        }
        if page + 1 != pages {
            address += PAGE_SIZE;
        }
    }
}

fn execute_remote_fence(kind: usize, hgatp: usize, start: usize, size: usize, asid: usize) {
    match kind {
        RFENCE_FENCE_I => unsafe { core::arch::asm!("fence.i", options(nostack)) },
        RFENCE_VVMA | RFENCE_VVMA_ASID => {
            let previous = crate::csr::read_hgatp();
            crate::csr::write_hgatp(hgatp);
            execute_vvma(
                start,
                size,
                if kind == RFENCE_VVMA_ASID {
                    Some(asid)
                } else {
                    None
                },
            );
            crate::csr::write_hgatp(previous);
        }
        _ => crate::console::halt(),
    }
}

/// 停靠 hart 的高优先级服务点。ACK 只能在 fence 指令完成以后发布。
fn service_remote_fence(hartid: usize) {
    let slot = &RFENCE_SLOTS[hartid];
    if slot.state.load(Ordering::Acquire) != RFENCE_REQUESTED {
        return;
    }
    execute_remote_fence(
        slot.kind.load(Ordering::Relaxed),
        slot.hgatp.load(Ordering::Relaxed),
        slot.start.load(Ordering::Relaxed),
        slot.size.load(Ordering::Relaxed),
        slot.asid.load(Ordering::Relaxed),
    );
    slot.state.store(RFENCE_ACKED, Ordering::Release);
}

/// 在 exact admitted target 上执行一个同步 remote fence。成功返回值是 exact
/// ack mask；对 SBI 调用者只返回 success/0，ack mask 仅用于平台自证。
fn remote_fence(
    mask: usize,
    base: usize,
    kind: usize,
    hgatp: usize,
    start: usize,
    size: usize,
    asid: usize,
) -> Result<usize, usize> {
    let targets = admitted_rfence_targets(mask, base).ok_or(RFENCE_ERR_INVALID_PARAM)?;
    if kind != RFENCE_FENCE_I && !valid_fence_range(start, size) {
        return Err(RFENCE_ERR_INVALID_ADDRESS);
    }
    if kind == RFENCE_VVMA_ASID && asid > MAX_VS_ASID {
        return Err(RFENCE_ERR_INVALID_PARAM);
    }
    if targets == 0 {
        return Ok(0);
    }
    let me = this_hart();
    if me >= MAX_HARTS || enabled_hart_mask() & (1usize << me) == 0 {
        return Err(RFENCE_ERR_INVALID_PARAM);
    }
    let mut owns_gate = false;
    for _ in 0..4_000_000 {
        if RFENCE_BUSY
            .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            owns_gate = true;
            break;
        }
        core::hint::spin_loop();
    }
    if !owns_gate {
        return Err(RFENCE_ERR_FAILED);
    }

    let remote = targets & !(1usize << me);
    for hart in 0..MAX_HARTS {
        if remote & (1usize << hart) == 0 {
            continue;
        }
        let slot = &RFENCE_SLOTS[hart];
        if slot.state.load(Ordering::Acquire) != RFENCE_IDLE {
            // Deliberately retain RFENCE_BUSY: ambiguous old work is terminal for this
            // runtime generation and must never be overwritten.
            return Err(RFENCE_ERR_FAILED);
        }
        slot.kind.store(kind, Ordering::Relaxed);
        slot.hgatp.store(hgatp, Ordering::Relaxed);
        slot.start.store(start, Ordering::Relaxed);
        slot.size.store(size, Ordering::Relaxed);
        slot.asid.store(asid, Ordering::Relaxed);
        slot.state.store(RFENCE_REQUESTED, Ordering::Release);
    }

    if targets & (1usize << me) != 0 {
        execute_remote_fence(kind, hgatp, start, size, asid);
    }
    for hart in 0..MAX_HARTS {
        if remote & (1usize << hart) != 0 {
            kick_hart(hart);
        }
    }

    for _ in 0..4_000_000 {
        let mut ack = targets & (1usize << me);
        for hart in 0..MAX_HARTS {
            if remote & (1usize << hart) != 0
                && RFENCE_SLOTS[hart].state.load(Ordering::Acquire) == RFENCE_ACKED
            {
                ack |= 1usize << hart;
            }
        }
        if ack == targets {
            for hart in 0..MAX_HARTS {
                if remote & (1usize << hart) != 0 {
                    RFENCE_SLOTS[hart]
                        .state
                        .store(RFENCE_IDLE, Ordering::Release);
                }
            }
            RFENCE_BUSY.store(0, Ordering::Release);
            return Ok(ack);
        }
        core::hint::spin_loop();
    }
    // No rollback: a missing acknowledgement makes translation state ambiguous.
    Err(RFENCE_ERR_FAILED)
}

pub fn remote_fence_i(mask: usize, base: usize) -> Result<usize, usize> {
    remote_fence(mask, base, RFENCE_FENCE_I, 0, 0, 0, 0)
}

pub fn remote_sfence_vma(
    mask: usize,
    base: usize,
    hgatp: usize,
    start: usize,
    size: usize,
) -> Result<usize, usize> {
    remote_fence(mask, base, RFENCE_VVMA, hgatp, start, size, 0)
}

pub fn remote_sfence_vma_asid(
    mask: usize,
    base: usize,
    hgatp: usize,
    start: usize,
    size: usize,
    asid: usize,
) -> Result<usize, usize> {
    remote_fence(mask, base, RFENCE_VVMA_ASID, hgatp, start, size, asid)
}

/// D121 resource-only QEMU proof: the same exact enabled mask must complete both
/// VS-stage translation and I-cache acknowledgement before normal boot continues.
pub fn prove_remote_fence() -> bool {
    let target = enabled_hart_mask();
    let hgatp = crate::csr::read_hgatp();
    let translation = remote_sfence_vma_asid(target, 0, hgatp, 0, 0, 1);
    let targeted = remote_sfence_vma_asid(target, 0, hgatp, 0x4000_0fff, 2, 1);
    let all_asids = remote_sfence_vma(target, 0, hgatp, 0x4000_0000, PAGE_SIZE);
    let all_harts = remote_fence_i(0, usize::MAX);
    let highest = usize::BITS as usize - 1 - target.leading_zeros() as usize;
    let based_hart = remote_fence_i(1, highest);
    let max_size = remote_sfence_vma_asid(target, 0, hgatp, 0x4000_0001, usize::MAX, 1);
    let invalid_hart = remote_fence_i(1, MAX_HARTS);
    let invalid_range = remote_sfence_vma(target, 0, hgatp, usize::MAX - PAGE_SIZE + 1, PAGE_SIZE);
    let invalid_asid = remote_sfence_vma_asid(target, 0, hgatp, 0, 0, MAX_VS_ASID + 1);
    let instruction = remote_fence_i(target, 0);
    let (
        Ok(translation_ack),
        Ok(targeted_ack),
        Ok(all_asids_ack),
        Ok(all_harts_ack),
        Ok(based_hart_ack),
        Ok(max_size_ack),
        Ok(instruction_ack),
    ) = (
        translation,
        targeted,
        all_asids,
        all_harts,
        based_hart,
        max_size,
        instruction,
    )
    else {
        return false;
    };
    if translation_ack != target
        || targeted_ack != target
        || all_asids_ack != target
        || all_harts_ack != target
        || based_hart_ack != 1usize << highest
        || max_size_ack != target
        || invalid_hart != Err(RFENCE_ERR_INVALID_PARAM)
        || invalid_range != Err(RFENCE_ERR_INVALID_ADDRESS)
        || invalid_asid != Err(RFENCE_ERR_INVALID_PARAM)
        || instruction_ack != target
    {
        return false;
    }
    putstr("[hivebase] D121 remote fence: target mask ");
    puthex(target);
    putstr(", translation ack mask ");
    puthex(translation_ack);
    putstr(", icache ack mask ");
    puthex(instruction_ack);
    putstr("\n");
    true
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
        service_remote_fence(hartid);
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
