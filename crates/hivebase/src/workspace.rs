//! Workspace ID 空间与控制操作（list / status / create / destroy / restart / switch / self / grow / quota / shrink / freeze / thaw / daemon）。

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use shared::{
    Error, MAX_IRQS, WS_CREATE_COMPUTE, WS_CREATE_INTERACTIVE, WS_CREATE_QUARANTINE,
    WS_DESTROY_POWEROFF_ALL, WS_OP_CHAN_METRICS, WS_OP_CHAN_RECV, WS_OP_CHAN_SEND, WS_OP_CREATE,
    WS_OP_DAEMON, WS_OP_DESTROY, WS_OP_DEV_INFO, WS_OP_FG_EPOCH, WS_OP_FREEZE, WS_OP_GET_NAME,
    WS_OP_GPA_TO_HPA, WS_OP_GROW, WS_OP_IRQ_ACK, WS_OP_IRQ_CONSUME, WS_OP_KLOG_DUMP,
    WS_OP_KLOG_WRITE, WS_OP_LIST, WS_OP_QUOTA, WS_OP_RESTART, WS_OP_SCHED_INFO, WS_OP_SELF,
    WS_OP_SET_NAME, WS_OP_SET_WEIGHT, WS_OP_SHRINK, WS_OP_STATUS, WS_OP_SWITCH, WS_OP_TAKE_INTR,
    WS_OP_THAW, WS_OP_VCON_DUMP, WS_SELF_FLAG_FOREGROUND, WS_SELF_FLAG_POWEROFF, WS_STATE_FROZEN,
    WS_STATUS_FLAG_DAEMON, WS_STATUS_FLAG_FOREGROUND, WS_STATUS_FLAG_INTERACTIVE,
    WS_STATUS_FLAG_QUARANTINE,
};

use crate::context::{
    current_guest_ptr, GuestContext, GuestState, KERNEL_GUEST_SIZE, KERNEL_GUEST_START,
};
use crate::klog::{alert_dec, alert_str};

#[cfg(target_arch = "riscv64")]
extern "C" {
    static guest_w_start: u8;
    static guest_w_end: u8;
}

pub const WS_MAX: usize = crate::lifecycle::MAX_GUESTS;
pub const WS_REGION_SIZE: usize = 2 * 1024 * 1024;

const ERR_SUCCESS: usize = Error::Success as usize;
const ERR_INVALID_ARG: usize = Error::InvalidArg as usize;
const ERR_NOSPACE: usize = Error::NoSpace as usize;
const ERR_CAP_DENIED: usize = Error::CapDenied as usize;

const WS_NAMES: [&str; 6] = ["W2", "W3", "W4", "W5", "W6", "W7"];
const WS_FREE: usize = usize::MAX;
const WS_RESERVED: usize = usize::MAX - 1;

#[derive(Clone, Copy)]
struct WsSlot {
    handle: usize,
    generation: u32,
}

struct WsTable(UnsafeCell<[WsSlot; WS_MAX]>);
unsafe impl Sync for WsTable {}

static WS: WsTable = WsTable(UnsafeCell::new(
    [WsSlot {
        handle: WS_FREE,
        generation: 1,
    }; WS_MAX],
));

static INTERACTIVE: [AtomicBool; WS_MAX] = [const { AtomicBool::new(false) }; WS_MAX];
static QUARANTINE: [AtomicBool; WS_MAX] = [const { AtomicBool::new(false) }; WS_MAX];
static QUARANTINE_PARENT: [AtomicUsize; WS_MAX] = [const { AtomicUsize::new(WS_FREE) }; WS_MAX];
static QUARANTINE_DENIALS: [AtomicUsize; WS_MAX] = [const { AtomicUsize::new(0) }; WS_MAX];

#[inline]
pub fn is_quarantine_ws(ws_id: usize) -> bool {
    ws_id < WS_MAX && QUARANTINE[ws_id].load(Ordering::Acquire)
}

#[inline]
pub fn quarantine_parent_of(ws_id: usize) -> Option<usize> {
    if !is_quarantine_ws(ws_id) {
        return None;
    }
    let p = QUARANTINE_PARENT[ws_id].load(Ordering::Acquire);
    (p < WS_MAX).then_some(p)
}

/// Hypervisor 级检疫沙盒逃逸围栏：禁止检疫沙盒枚举其他宿主工作区、创建/销毁/切换工作区或读取宿主 FDT 设备表。
#[inline]
fn quarantine_fence(caller_ws: usize, op_u32: u32, a1: usize) -> Result<(), (usize, usize)> {
    if !is_quarantine_ws(caller_ws) {
        return Ok(());
    }
    match op_u32 {
        WS_OP_SELF
        | WS_OP_FG_EPOCH
        | WS_OP_GPA_TO_HPA
        | WS_OP_IRQ_CONSUME
        | WS_OP_IRQ_ACK
        | WS_OP_TAKE_INTR
        | WS_OP_KLOG_WRITE
        | WS_OP_CHAN_SEND
        | WS_OP_CHAN_RECV => Ok(()),
        WS_OP_DEV_INFO if a1 == (shared::dev_info::DEV_QUERY_WS_ASSIGN_BASE | caller_ws) => Ok(()),
        WS_OP_STATUS | WS_OP_QUOTA | WS_OP_GET_NAME | WS_OP_SCHED_INFO if a1 == caller_ws => {
            Ok(())
        }
        _ => {
            QUARANTINE_DENIALS[caller_ws].fetch_add(1, Ordering::Relaxed);
            Err((ERR_CAP_DENIED, 0))
        }
    }
}

/// 每 Workspace 自定义 ASCII 名称（NUL 填充，最长 16 字节，受 `HS_LOCK` 保护；全零表示默认 `ws<id>`）。
pub const WS_NAME_MAX: usize = 16;
struct NamesTable(UnsafeCell<[[u8; WS_NAME_MAX]; WS_MAX]>);
unsafe impl Sync for NamesTable {}
static NAMES: NamesTable = NamesTable(UnsafeCell::new([[0u8; WS_NAME_MAX]; WS_MAX]));

static FOREGROUND: AtomicUsize = AtomicUsize::new(0);
static FG_EPOCH: AtomicU64 = AtomicU64::new(1);

/// 全机多 Workspace 协同优雅下电状态机（0ms 软解冻唤醒刷盘 -> 150ms 阻塞前台作业抢占 -> 3s 硬兜底 @ 10MHz CLINT）。
pub const POWEROFF_PREEMPT_TICKS: u64 = 1_500_000;
pub const POWEROFF_TIMEOUT_TICKS: u64 = 30_000_000;
static POWEROFF_DRAINING: AtomicBool = AtomicBool::new(false);
static POWEROFF_PREEMPTED: AtomicBool = AtomicBool::new(false);
static POWEROFF_TARGET_WS: AtomicUsize = AtomicUsize::new(0);
static POWEROFF_DRAINED_WS: AtomicUsize = AtomicUsize::new(0);
static POWEROFF_PREEMPT_AT_TICKS: AtomicU64 = AtomicU64::new(u64::MAX);
static POWEROFF_DEADLINE_TICKS: AtomicU64 = AtomicU64::new(u64::MAX);

static STOP_REQ: [AtomicBool; WS_MAX] = [const { AtomicBool::new(false) }; WS_MAX];
static FG_RX_WAKE: [AtomicBool; WS_MAX] = [const { AtomicBool::new(false) }; WS_MAX];
static EXEC_SLICES: [AtomicU64; WS_MAX] = [const { AtomicU64::new(0) }; WS_MAX];
static LAST_HART: [AtomicUsize; WS_MAX] = [const { AtomicUsize::new(0) }; WS_MAX];

/// 硬件 UART0 RX 中断唤醒前台工作区的结果分类。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FgWakeOutcome {
    /// 无存活未冻结前台工作区可唤醒。
    None,
    /// 前台工作区处于 `Ready`：已清零 `timer_deadline`、注入 `HVIP_VSTIP` 并按需唤醒空闲 hart。
    ReadyWoken,
    /// 前台工作区正在当前 hart 运行：已置位 `FG_RX_WAKE`，由当前 trap 处理路径原地注入 `HVIP_VSTIP`。
    RunningSelf,
    /// 前台工作区正在另一 hart 运行：已置位 `FG_RX_WAKE` 并发送跨核 IPI 唤醒其退出 VS `wfi`。
    RunningRemote(usize),
}

/// 外设硬件中断唤醒归属工作区的结果分类。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrqWakeOutcome {
    None,
    ReadyWoken,
    RunningSelf,
    RunningRemote(usize),
}

/// 原子消费指定工作区的挂起前台串口唤醒标志。
#[inline]
pub fn take_fg_wake(ws_id: usize) -> bool {
    ws_id < WS_MAX && FG_RX_WAKE[ws_id].swap(false, Ordering::AcqRel)
}

/// 检查刚收到外设中断跨核 IPI 的工作区是否仍处于存活、未冻结且未请求停止状态，
/// 允许宿主 hart 直接原地注入 `HVIP_VSEIP` 并恢复 guest。
pub fn can_resume_ws_in_place(ws_id: usize) -> bool {
    if ws_id >= WS_MAX || stop_requested(ws_id) {
        return false;
    }
    crate::mp::with_hs_lock(|| unsafe {
        let Some(h) = handle_of_locked(ws_id) else {
            return false;
        };
        crate::lifecycle::ctx(h).is_some_and(|c| c.state.is_live() && !c.frozen && !c.idle)
    })
}

/// 检查刚消费 `FG_RX_WAKE` 的工作区是否仍为未冻结、未请求停止的前台工作区，
/// 允许宿主 hart 直接原地注入 `HVIP_VSTIP` 并恢复 guest（无需轮转退出）。
pub fn can_resume_fg_in_place(ws_id: usize) -> bool {
    ws_id == foreground() && can_resume_ws_in_place(ws_id)
}

#[cfg(test)]
pub fn mark_interactive(ws_id: usize) {
    if ws_id < WS_MAX {
        INTERACTIVE[ws_id].store(true, Ordering::Release);
    }
}

pub(crate) fn is_interactive(ws_id: usize) -> bool {
    ws_id < WS_MAX && INTERACTIVE[ws_id].load(Ordering::Acquire)
}

pub fn stop_requested(ws_id: usize) -> bool {
    ws_id < WS_MAX && STOP_REQ[ws_id].load(Ordering::Acquire)
}

pub fn record_hart_slice(ws_id: usize, hart: usize) {
    if ws_id < WS_MAX {
        EXEC_SLICES[ws_id].fetch_add(1, Ordering::Relaxed);
        LAST_HART[ws_id].store(hart, Ordering::Relaxed);
    }
}

#[inline]
fn now_ticks() -> u64 {
    #[cfg(target_arch = "riscv64")]
    {
        crate::csr::read_time() as u64
    }
    #[cfg(not(target_arch = "riscv64"))]
    {
        0
    }
}

pub fn ws_id_of_handle(handle: usize) -> Option<usize> {
    if handle == WS_FREE || handle == WS_RESERVED {
        return None;
    }
    crate::mp::with_hs_lock(|| unsafe { (&*WS.0.get()).iter().position(|s| s.handle == handle) })
}

pub fn compute_stats(ws_id: usize) -> (u64, usize) {
    if ws_id >= WS_MAX {
        return (0, 0);
    }
    (
        EXEC_SLICES[ws_id].load(Ordering::Relaxed),
        LAST_HART[ws_id].load(Ordering::Relaxed),
    )
}

pub fn foreground() -> usize {
    FOREGROUND.load(Ordering::Acquire)
}

#[inline]
pub fn is_foreground_ws(ws_id: usize) -> bool {
    ws_id == foreground()
}

pub(crate) fn set_foreground(id: usize) {
    FOREGROUND.store(id, Ordering::Release);
}

pub fn current_ws_id() -> Option<usize> {
    if let Some(ws_id) = crate::sched::current_ws_on_hart(crate::context::this_hart()) {
        return Some(ws_id);
    }
    let ptr = current_guest_ptr();
    if ptr == 0 {
        return None;
    }
    crate::mp::with_hs_lock(|| unsafe {
        for id in 0..WS_MAX {
            if let Some(h) = handle_of_locked(id) {
                if let Some(c) = crate::lifecycle::ctx_mut(h) {
                    if (c as *mut GuestContext as usize) == ptr {
                        return Some(id);
                    }
                }
            }
        }
        None
    })
}

#[inline]
unsafe fn slot_available_locked(ws_id: usize) -> bool {
    if ws_id >= WS_MAX {
        return false;
    }
    let slot = (&*WS.0.get())[ws_id];
    slot.handle == WS_FREE && slot.generation != 0
}

fn slot_available(ws_id: usize) -> bool {
    crate::mp::with_hs_lock(|| unsafe { slot_available_locked(ws_id) })
}

#[allow(dead_code)]
fn next_dynamic_slot() -> Option<usize> {
    crate::mp::with_hs_lock(|| unsafe { (2..WS_MAX).find(|&ws_id| slot_available_locked(ws_id)) })
}

#[cfg(target_arch = "riscv64")]
fn try_reserve_dynamic_slot() -> Option<usize> {
    crate::mp::with_hs_lock(|| unsafe {
        let ws_id = (2..WS_MAX).find(|&id| slot_available_locked(id))?;
        (&mut *WS.0.get())[ws_id].handle = WS_RESERVED;
        Some(ws_id)
    })
}

#[cfg(any(target_arch = "riscv64", test))]
fn try_reserve_specific_slot(ws_id: usize) -> bool {
    if !(2..WS_MAX).contains(&ws_id) {
        return false;
    }
    crate::mp::with_hs_lock(|| unsafe {
        if !slot_available_locked(ws_id) {
            return false;
        }
        (&mut *WS.0.get())[ws_id].handle = WS_RESERVED;
        true
    })
}

fn cancel_reserved(ws_id: usize) {
    if ws_id >= WS_MAX {
        return;
    }
    crate::mp::with_hs_lock(|| unsafe {
        let slot = &mut (&mut *WS.0.get())[ws_id];
        if slot.handle == WS_RESERVED {
            slot.handle = WS_FREE;
        }
    });
}

fn commit_reserved_full(
    ws_id: usize,
    handle: usize,
    interactive: bool,
    quarantine_parent: Option<usize>,
    name: [u8; WS_NAME_MAX],
) {
    STOP_REQ[ws_id].store(false, Ordering::Release);
    FG_RX_WAKE[ws_id].store(false, Ordering::Release);
    EXEC_SLICES[ws_id].store(0, Ordering::Relaxed);
    LAST_HART[ws_id].store(0, Ordering::Relaxed);
    QUARANTINE_DENIALS[ws_id].store(0, Ordering::Release);
    crate::channel::reset_ws(ws_id);
    crate::vcon::clear(ws_id);
    crate::console::clear_intr(ws_id);
    crate::plic::clear_ws_irqs(ws_id);
    crate::mp::with_hs_lock(|| unsafe {
        let slot = &mut (&mut *WS.0.get())[ws_id];
        assert!(slot.handle == WS_RESERVED && slot.generation != 0);
        INTERACTIVE[ws_id].store(interactive, Ordering::Release);
        match quarantine_parent {
            Some(parent_ws) => {
                QUARANTINE_PARENT[ws_id].store(parent_ws, Ordering::Release);
                QUARANTINE[ws_id].store(true, Ordering::Release);
            }
            None => {
                QUARANTINE[ws_id].store(false, Ordering::Release);
                QUARANTINE_PARENT[ws_id].store(WS_FREE, Ordering::Release);
            }
        }
        let names = &mut *NAMES.0.get();
        let mut chosen = name;
        if quarantine_parent.is_some() && chosen == [0u8; WS_NAME_MAX] && ws_id < 10 {
            let mut def = [0u8; WS_NAME_MAX];
            def[..5].copy_from_slice(b"qbox-");
            def[5] = b'0' + (ws_id as u8);
            let taken = names
                .iter()
                .enumerate()
                .any(|(other, n)| other != ws_id && handle_of_locked(other).is_some() && *n == def);
            if !taken {
                chosen = def;
            }
        }
        names[ws_id] = chosen;
        slot.handle = handle;
    });
}

fn commit_reserved_with_name(
    ws_id: usize,
    handle: usize,
    interactive: bool,
    name: [u8; WS_NAME_MAX],
) {
    commit_reserved_full(ws_id, handle, interactive, None, name);
}

#[cfg(any(target_arch = "riscv64", test))]
fn commit_reserved_quarantine(
    ws_id: usize,
    handle: usize,
    parent_ws: usize,
    name: [u8; WS_NAME_MAX],
) {
    commit_reserved_full(ws_id, handle, true, Some(parent_ws), name);
}

fn commit_reserved(ws_id: usize, handle: usize, interactive: bool) {
    commit_reserved_with_name(ws_id, handle, interactive, [0u8; WS_NAME_MAX]);
}

#[cfg(any(target_arch = "riscv64", test))]
fn restore_ws_name(ws_id: usize, name: [u8; WS_NAME_MAX]) {
    if ws_id >= WS_MAX || name == [0u8; WS_NAME_MAX] {
        return;
    }
    crate::mp::with_hs_lock(|| unsafe {
        if handle_of_locked(ws_id).is_some() {
            (&mut *NAMES.0.get())[ws_id] = name;
        }
    });
}

#[cfg(test)]
pub fn register(ws_id: usize, handle: usize) {
    STOP_REQ[ws_id].store(false, Ordering::Release);
    FG_RX_WAKE[ws_id].store(false, Ordering::Release);
    EXEC_SLICES[ws_id].store(0, Ordering::Relaxed);
    LAST_HART[ws_id].store(0, Ordering::Relaxed);
    crate::channel::reset_ws(ws_id);
    crate::vcon::clear(ws_id);
    crate::console::clear_intr(ws_id);
    crate::plic::clear_ws_irqs(ws_id);
    crate::mp::with_hs_lock(|| unsafe {
        let slot = &mut (&mut *WS.0.get())[ws_id];
        assert!(slot.handle == WS_FREE && slot.generation != 0);
        (&mut *NAMES.0.get())[ws_id] = [0u8; WS_NAME_MAX];
        slot.handle = handle;
    });
}

#[cfg(target_arch = "riscv64")]
pub fn register_interactive(ws_id: usize, handle: usize) {
    STOP_REQ[ws_id].store(false, Ordering::Release);
    FG_RX_WAKE[ws_id].store(false, Ordering::Release);
    EXEC_SLICES[ws_id].store(0, Ordering::Relaxed);
    LAST_HART[ws_id].store(0, Ordering::Relaxed);
    crate::channel::reset_ws(ws_id);
    crate::vcon::clear(ws_id);
    crate::console::clear_intr(ws_id);
    crate::plic::clear_ws_irqs(ws_id);
    crate::mp::with_hs_lock(|| unsafe {
        let slot = &mut (&mut *WS.0.get())[ws_id];
        assert!(slot.handle == WS_FREE && slot.generation != 0);
        INTERACTIVE[ws_id].store(true, Ordering::Release);
        (&mut *NAMES.0.get())[ws_id] = [0u8; WS_NAME_MAX];
        slot.handle = handle;
    });
}

pub(crate) fn handle_of(ws_id: usize) -> Option<usize> {
    if ws_id >= WS_MAX {
        return None;
    }
    crate::mp::with_hs_lock(|| unsafe { handle_of_locked(ws_id) })
}

/// 在调用方已持有 `HS_LOCK` 的临界区内读取 Workspace 槽位句柄。
///
/// # Safety
/// 调用方必须已持有 `crate::mp::HS_LOCK`。
#[inline]
pub(crate) unsafe fn handle_of_locked(ws_id: usize) -> Option<usize> {
    if ws_id >= WS_MAX {
        return None;
    }
    let h = (&*WS.0.get())[ws_id].handle;
    if h == WS_FREE || h == WS_RESERVED {
        None
    } else {
        Some(h)
    }
}

/// 唤醒存活未冻结的目标 Workspace（新邮件抵达或解冻后钳制防囤积 `vtime`，计算工作区清零延迟截止时刻，
/// 并精准唤醒 1 个空闲在线 hart，优先其 `last_hart`）。冻结工作区绝不被唤醒，保持 0 CPU 切片。
fn wake_workspace(ws_id: usize) {
    let self_hart = crate::context::this_hart();
    let idle_mask = crate::mp::with_hs_lock(|| unsafe {
        if ws_id >= WS_MAX || stop_requested(ws_id) {
            return 0;
        }
        let Some(h) = handle_of_locked(ws_id) else {
            return 0;
        };
        let Some(ctx) = crate::lifecycle::ctx_mut(h) else {
            return 0;
        };
        if !matches!(ctx.state, GuestState::Ready) || ctx.idle || ctx.frozen {
            return 0;
        }
        crate::sched::on_wakeup_vtime_locked(ctx);
        if !is_interactive(ws_id) {
            ctx.timer_deadline = 0;
        }
        let pref = if ctx.last_hart != u32::MAX {
            Some(ctx.last_hart as usize)
        } else {
            None
        };
        crate::sched::idle_other_harts_mask_locked(self_hart, pref, 1)
    });
    if idle_mask != 0 {
        crate::mp::kick_mask(idle_mask);
    }
}

/// 硬件 UART0 RX 中断到达时立即唤醒前台工作区（< 1 ms 响应键盘输入与 `Ctrl-C`）：
/// - 若前台工作区处于 `Ready`（未冻结、未空闲）：清零 `timer_deadline = 0`、注入 `HVIP_VSTIP`，
///   并唤醒 1 个空闲在线 hart（优先 `last_hart`）尽快认领执行；
/// - 若前台工作区正在某个 hart 上 `Running { hart }`：置位 `FG_RX_WAKE[fg] = true`；
///   若 `hart != self_hart` 则立即发送跨核 IPI 唤醒其退出 VS `wfi`；
///   若 `hart == self_hart` 则由调用方 `hs_trap_handle` 直接向当前 guest 注入 `HVIP_VSTIP`。
pub fn wake_foreground_for_rx(self_hart: usize) -> FgWakeOutcome {
    let (outcome, idle_mask) = crate::mp::with_hs_lock(|| unsafe {
        let fg = foreground();
        if fg >= WS_MAX || stop_requested(fg) {
            return (FgWakeOutcome::None, 0usize);
        }
        let Some(h) = handle_of_locked(fg) else {
            return (FgWakeOutcome::None, 0usize);
        };
        let Some(ctx) = crate::lifecycle::ctx_mut(h) else {
            return (FgWakeOutcome::None, 0usize);
        };
        if !ctx.state.is_live() || ctx.frozen || ctx.idle {
            return (FgWakeOutcome::None, 0usize);
        }
        match ctx.state {
            GuestState::Ready => {
                crate::sched::on_wakeup_vtime_locked(ctx);
                ctx.timer_deadline = 0;
                ctx.saved_hvip |= crate::HVIP_VSTIP_BIT;
                let pref = if ctx.last_hart != u32::MAX {
                    Some(ctx.last_hart as usize)
                } else {
                    None
                };
                let mask = crate::sched::idle_other_harts_mask_locked(self_hart, pref, 1);
                (FgWakeOutcome::ReadyWoken, mask)
            }
            GuestState::Running { hart } => {
                let running_hart = hart as usize;
                FG_RX_WAKE[fg].store(true, Ordering::Release);
                if running_hart == self_hart {
                    (FgWakeOutcome::RunningSelf, 0usize)
                } else {
                    (FgWakeOutcome::RunningRemote(running_hart), 0usize)
                }
            }
            GuestState::Dead | GuestState::Done => (FgWakeOutcome::None, 0usize),
        }
    });

    match outcome {
        FgWakeOutcome::RunningRemote(target_hart) => {
            crate::mp::kick_hart(target_hart);
        }
        FgWakeOutcome::ReadyWoken if idle_mask != 0 => {
            crate::mp::kick_mask(idle_mask);
        }
        _ => {}
    }
    outcome
}

/// 外设硬件中断（VirtIO-blk / VirtIO-net）到达时唤醒归属工作区并注入 `HVIP_VSEIP`：
/// - 若工作区处于 `Ready`（未冻结、未空闲）：清零 `timer_deadline = 0`、置位 `HVIP_VSEIP_BIT`，并唤醒 1 个空闲 hart；
/// - 若工作区正在他核 `Running { hart }`：发送跨核 IPI，由目标核原地注入 `HVIP_VSEIP`；
/// - 若工作区正在本核 `Running`：由调用方 `hs_trap_handle` 原地注入 `HVIP_VSEIP`。
pub fn wake_workspace_for_irq(ws_id: usize, self_hart: usize) -> IrqWakeOutcome {
    let (outcome, idle_mask) = crate::mp::with_hs_lock(|| unsafe {
        if ws_id >= WS_MAX || stop_requested(ws_id) {
            return (IrqWakeOutcome::None, 0usize);
        }
        let Some(h) = handle_of_locked(ws_id) else {
            return (IrqWakeOutcome::None, 0usize);
        };
        let Some(ctx) = crate::lifecycle::ctx_mut(h) else {
            return (IrqWakeOutcome::None, 0usize);
        };
        if !ctx.state.is_live() || ctx.frozen || ctx.idle {
            return (IrqWakeOutcome::None, 0usize);
        }
        match ctx.state {
            GuestState::Ready => {
                crate::sched::on_wakeup_vtime_locked(ctx);
                if !is_interactive(ws_id) {
                    ctx.timer_deadline = 0;
                }
                ctx.saved_hvip |= crate::HVIP_VSEIP_BIT;
                let pref = if ctx.last_hart != u32::MAX {
                    Some(ctx.last_hart as usize)
                } else {
                    None
                };
                let mask = crate::sched::idle_other_harts_mask_locked(self_hart, pref, 1);
                (IrqWakeOutcome::ReadyWoken, mask)
            }
            GuestState::Running { hart } => {
                let running_hart = hart as usize;
                if running_hart == self_hart {
                    (IrqWakeOutcome::RunningSelf, 0usize)
                } else {
                    (IrqWakeOutcome::RunningRemote(running_hart), 0usize)
                }
            }
            GuestState::Dead | GuestState::Done => (IrqWakeOutcome::None, 0usize),
        }
    });

    match outcome {
        IrqWakeOutcome::RunningRemote(target_hart) => {
            crate::mp::kick_hart(target_hart);
        }
        IrqWakeOutcome::ReadyWoken if idle_mask != 0 => {
            crate::mp::kick_mask(idle_mask);
        }
        _ => {}
    }
    outcome
}

fn release(ws_id: usize) {
    crate::mp::with_hs_lock(|| unsafe {
        let slot = &mut (&mut *WS.0.get())[ws_id];
        slot.handle = WS_FREE;
        slot.generation = slot.generation.checked_add(1).unwrap_or(0);
        INTERACTIVE[ws_id].store(false, Ordering::Release);
        QUARANTINE[ws_id].store(false, Ordering::Release);
        QUARANTINE_PARENT[ws_id].store(WS_FREE, Ordering::Release);
        QUARANTINE_DENIALS[ws_id].store(0, Ordering::Release);
        (&mut *NAMES.0.get())[ws_id] = [0u8; WS_NAME_MAX];
        crate::sched::invalidate_tlb_for_ws_locked(ws_id);
    });
    STOP_REQ[ws_id].store(false, Ordering::Release);
    FG_RX_WAKE[ws_id].store(false, Ordering::Release);
    EXEC_SLICES[ws_id].store(0, Ordering::Relaxed);
    LAST_HART[ws_id].store(0, Ordering::Relaxed);
    crate::channel::reset_ws(ws_id);
    crate::vcon::clear(ws_id);
    crate::klog::clear(ws_id);
    crate::console::clear_intr(ws_id);
    crate::plic::clear_ws_irqs(ws_id);
}

/// 解析寄存器打包的 16 字节 Workspace 名称（小端 lo8 + hi8）：
/// - 在首个 NUL 处截断，拒绝 NUL 之后的非零尾随字节；
/// - 允许空串（清除名称恢复默认 `ws<id>`）；
/// - 非空串仅允许 `[a-zA-Z0-9_-]`，禁止纯数字串（不遮蔽数字 ID `0..7`），
///   亦禁止抢占其他槽位的默认名 `ws<other>`。
fn decode_ws_name(id: usize, lo: usize, hi: usize) -> Option<([u8; WS_NAME_MAX], usize)> {
    let mut raw = [0u8; WS_NAME_MAX];
    raw[0..8].copy_from_slice(&(lo as u64).to_le_bytes());
    raw[8..16].copy_from_slice(&(hi as u64).to_le_bytes());
    let len = raw.iter().position(|&b| b == 0).unwrap_or(WS_NAME_MAX);
    if raw[len..].iter().any(|&b| b != 0) {
        return None;
    }
    if len == 0 {
        return Some((raw, 0));
    }
    let slice = &raw[..len];
    if !slice
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return None;
    }
    if slice.iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if slice.len() == 3
        && slice[0] == b'w'
        && slice[1] == b's'
        && (b'0'..=b'7').contains(&slice[2])
        && usize::from(slice[2] - b'0') != id
    {
        return None;
    }
    Some((raw, len))
}

fn ws_set_name(id: usize, lo: usize, hi: usize) -> (usize, usize) {
    if id >= WS_MAX {
        return (ERR_INVALID_ARG, 0);
    }
    if is_quarantine_ws(id) {
        return (ERR_CAP_DENIED, 0);
    }
    let Some((raw, len)) = decode_ws_name(id, lo, hi) else {
        return (ERR_INVALID_ARG, 0);
    };
    let ok = crate::mp::with_hs_lock(|| unsafe {
        if handle_of_locked(id).is_none() {
            return false;
        }
        let names = &mut *NAMES.0.get();
        if len > 0 {
            for (other, slot_name) in names.iter().enumerate() {
                if other != id && handle_of_locked(other).is_some() && *slot_name == raw {
                    return false;
                }
            }
        }
        names[id] = raw;
        true
    });
    if ok {
        (ERR_SUCCESS, 0)
    } else {
        (ERR_INVALID_ARG, 0)
    }
}

fn ws_get_name(id: usize, half: usize) -> (usize, usize) {
    if id >= WS_MAX || half > 1 {
        return (ERR_INVALID_ARG, 0);
    }
    let word = crate::mp::with_hs_lock(|| unsafe {
        if handle_of_locked(id).is_none() {
            return 0u64;
        }
        let raw = (&*NAMES.0.get())[id];
        if half == 0 {
            u64::from_le_bytes([
                raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
            ])
        } else {
            u64::from_le_bytes([
                raw[8], raw[9], raw[10], raw[11], raw[12], raw[13], raw[14], raw[15],
            ])
        }
    });
    (ERR_SUCCESS, word as usize)
}

/// 在调用方已持有 `HS_LOCK` 的临界区内复制自定义名称长度与字节。
#[inline]
unsafe fn copy_name_locked(ws_id: usize, out: &mut [u8; WS_NAME_MAX]) -> usize {
    if ws_id >= WS_MAX {
        return 0;
    }
    let raw = (&*NAMES.0.get())[ws_id];
    let len = raw.iter().position(|&b| b == 0).unwrap_or(WS_NAME_MAX);
    out[..len].copy_from_slice(&raw[..len]);
    len
}

/// HiveBase 全局热键 `Ctrl-]` + `0..7` 快速切换交互工作区（绝不可在持有 `RX_LOCK` 时调用）。
/// 返回 `true` 表示前台工作区已真实切换，调用方需触发 `TRAP_ROT_STIP` 立即轮转主核。
pub fn hotkey_switch(target: usize) -> bool {
    if target >= WS_MAX {
        crate::console::putstr("\r\n[hotkey] ws");
        crate::console::putdec(target);
        crate::console::putstr(" is not an interactive workspace\r\n");
        return false;
    }
    if target == 1 && handle_of(1).is_none() && slot_available(1) {
        let _ = ensure_workspace_b(true);
    }
    let can_switch = crate::mp::with_hs_lock(|| unsafe {
        let Some(h) = handle_of_locked(target) else {
            return false;
        };
        is_interactive(target)
            && !is_quarantine_ws(target)
            && crate::lifecycle::ctx(h).is_some_and(|c| c.state.is_live())
    });
    if !can_switch {
        crate::console::putstr("\r\n[hotkey] ws");
        crate::console::putdec(target);
        crate::console::putstr(" is not an interactive workspace\r\n");
        return false;
    }
    let prev_fg = foreground();
    if prev_fg == target {
        return false;
    }
    crate::console::putstr("\r\n");
    let (err, _) = ws_switch(target);
    err == ERR_SUCCESS && foreground() != prev_fg
}

/// HiveBase 全局热键 `Ctrl-]` + `l`：向 UART 打印紧凑单行工作区实时摘要（锁外输出，不阻塞调度）。
pub fn hotkey_list() {
    #[derive(Clone, Copy)]
    struct SummaryRow {
        occupied: bool,
        standby: bool,
        fg: bool,
        state: &'static str,
        name: [u8; WS_NAME_MAX],
        name_len: usize,
    }
    const EMPTY_ROW: SummaryRow = SummaryRow {
        occupied: false,
        standby: false,
        fg: false,
        state: "",
        name: [0; WS_NAME_MAX],
        name_len: 0,
    };

    let fg = foreground();
    let mut rows = [EMPTY_ROW; WS_MAX];
    crate::mp::with_hs_lock(|| unsafe {
        for (id, row) in rows.iter_mut().enumerate() {
            if let Some(h) = handle_of_locked(id) {
                let state = match crate::lifecycle::ctx(h) {
                    Some(_) if id == fg => "FG",
                    Some(c) if c.state.is_live() && is_quarantine_ws(id) => "QBX",
                    Some(c) if c.state.is_live() && c.frozen => "FRZ",
                    Some(c) if c.state.is_live() && c.daemon => "DMN",
                    Some(c) if c.state.is_live() => "RUN",
                    Some(c) if matches!(c.state, GuestState::Done) => "DON",
                    _ => "DED",
                };
                row.occupied = true;
                row.fg = id == fg;
                row.state = state;
                row.name_len = copy_name_locked(id, &mut row.name);
            } else if id == 1 && slot_available_locked(1) {
                row.standby = true;
                row.state = "STBY";
            }
        }
    });

    crate::console::putstr("\r\n[workspaces]");
    let mut first = true;
    for (id, row) in rows.iter().enumerate() {
        if !row.occupied && !row.standby {
            continue;
        }
        crate::console::putstr(if first { " " } else { "  " });
        first = false;
        if row.fg {
            crate::console::putchar(b'*');
        }
        crate::console::putdec(id);
        crate::console::putchar(b':');
        if row.name_len > 0 {
            for &b in &row.name[..row.name_len] {
                crate::console::putchar(b);
            }
        } else {
            crate::console::putstr("ws");
            crate::console::putdec(id);
        }
        crate::console::putchar(b'(');
        crate::console::putstr(row.state);
        crate::console::putchar(b')');
    }
    crate::console::putstr("\r\n");
}

#[inline]
pub fn poweroff_draining() -> bool {
    POWEROFF_DRAINING.load(Ordering::Acquire)
}

#[inline]
pub fn poweroff_counts() -> (usize, usize) {
    (
        POWEROFF_DRAINED_WS.load(Ordering::Acquire),
        POWEROFF_TARGET_WS.load(Ordering::Acquire),
    )
}

#[inline]
pub fn poweroff_deadline() -> Option<u64> {
    if poweroff_draining() {
        let hard = POWEROFF_DEADLINE_TICKS.load(Ordering::Acquire);
        if !POWEROFF_PREEMPTED.load(Ordering::Acquire) {
            Some(hard.min(POWEROFF_PREEMPT_AT_TICKS.load(Ordering::Acquire)))
        } else {
            Some(hard)
        }
    } else {
        None
    }
}

#[inline]
pub fn poweroff_deadline_expired(now_ticks: u64) -> bool {
    poweroff_draining() && now_ticks >= POWEROFF_DEADLINE_TICKS.load(Ordering::Acquire)
}

/// 第二阶段（150ms 软宽限期满）：若仍有存活交互工作区被前台长耗时作业阻塞未自行退出，
/// 向其注入 `CTRL_C_PENDING` + `HVIP_VSTIP` 触发 `service-pm` `MAGIC_INTERRUPT` 强制排空。
pub fn maybe_preempt_poweroff_stragglers(now_ticks: u64) {
    if !poweroff_draining()
        || POWEROFF_PREEMPTED.load(Ordering::Acquire)
        || now_ticks < POWEROFF_PREEMPT_AT_TICKS.load(Ordering::Acquire)
    {
        return;
    }
    if POWEROFF_PREEMPTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let running_harts = crate::mp::with_hs_lock(|| unsafe {
        let mut running_mask = 0usize;
        for id in 0..WS_MAX {
            if !is_interactive(id) {
                continue;
            }
            let Some(h) = handle_of_locked(id) else {
                continue;
            };
            let Some(ctx) = crate::lifecycle::ctx_mut(h) else {
                continue;
            };
            if !ctx.state.is_live() {
                continue;
            }
            ctx.saved_hvip |= crate::HVIP_VSTIP_BIT;
            crate::console::arm_ws_intr(id);
            match ctx.state {
                GuestState::Running { hart } => {
                    FG_RX_WAKE[id].store(true, Ordering::Release);
                    running_mask |= 1usize << (hart as usize);
                }
                GuestState::Ready => {
                    ctx.timer_deadline = 0;
                }
                _ => {}
            }
        }
        running_mask
    });
    #[cfg(target_arch = "riscv64")]
    {
        let self_hart = crate::context::this_hart();
        let kick = running_harts & !(1usize << self_hart);
        if kick != 0 {
            crate::mp::kick_mask(kick);
        }
    }
    #[cfg(not(target_arch = "riscv64"))]
    let _ = running_harts;
}

#[inline]
fn read_now_ticks() -> u64 {
    #[cfg(target_arch = "riscv64")]
    {
        crate::csr::read_time() as u64
    }
    #[cfg(not(target_arch = "riscv64"))]
    {
        0
    }
}

/// 启动全机多 Workspace 协同优雅下电（幂等）：
/// - 立即停止无持久化存储的计算/检疫工作区；
/// - 自动解冻（Thaw）全部存活交互工作区（`ws 0..7`），并向非发起方注入 `HVIP_VSTIP` 与 `CTRL_C_PENDING`，
///   唤醒其顶层 Shell（刷写 `.history`）或 `service-pm`（中止前台作业并执行服务有序刷盘下线）；
/// - 唤醒全部在线 SMP 副核并发排空。
pub fn begin_graceful_poweroff(initiator: Option<usize>, now_ticks: u64) -> usize {
    let (target_cnt, running_harts) = crate::mp::with_hs_lock(|| unsafe {
        let mut running_mask = 0usize;
        if !POWEROFF_DRAINING.load(Ordering::Acquire) {
            let mut interactive_cnt = 0usize;
            for id in 0..WS_MAX {
                if !is_interactive(id) {
                    continue;
                }
                if let Some(h) = handle_of_locked(id) {
                    if crate::lifecycle::ctx(h).is_some_and(|c| c.state.is_live()) {
                        interactive_cnt += 1;
                    }
                }
            }
            POWEROFF_TARGET_WS.store(interactive_cnt, Ordering::Release);
            POWEROFF_DRAINED_WS.store(0, Ordering::Release);
            POWEROFF_PREEMPTED.store(false, Ordering::Release);
            POWEROFF_PREEMPT_AT_TICKS.store(
                now_ticks.saturating_add(POWEROFF_PREEMPT_TICKS),
                Ordering::Release,
            );
            POWEROFF_DEADLINE_TICKS.store(
                now_ticks.saturating_add(POWEROFF_TIMEOUT_TICKS),
                Ordering::Release,
            );
            POWEROFF_DRAINING.store(true, Ordering::Release);
        }

        for id in 0..WS_MAX {
            let Some(h) = handle_of_locked(id) else {
                continue;
            };
            let Some(ctx) = crate::lifecycle::ctx_mut(h) else {
                continue;
            };
            if !ctx.state.is_live() {
                continue;
            }
            if !is_interactive(id) {
                STOP_REQ[id].store(true, Ordering::Release);
                match ctx.state {
                    GuestState::Running { hart } => {
                        running_mask |= 1usize << (hart as usize);
                    }
                    _ => {
                        ctx.state = GuestState::Done;
                        ctx.timer_deadline = u64::MAX;
                        ctx.saved_hvip = 0;
                    }
                }
                continue;
            }
            thaw_ctx_locked(ctx, id, now_ticks);
            if Some(id) != initiator {
                ctx.saved_hvip |= crate::HVIP_VSTIP_BIT;
                match ctx.state {
                    GuestState::Running { hart } => {
                        FG_RX_WAKE[id].store(true, Ordering::Release);
                        running_mask |= 1usize << (hart as usize);
                    }
                    GuestState::Ready => {
                        ctx.timer_deadline = 0;
                    }
                    _ => {}
                }
            }
        }
        (POWEROFF_TARGET_WS.load(Ordering::Acquire), running_mask)
    });

    #[cfg(target_arch = "riscv64")]
    {
        let self_hart = crate::context::this_hart();
        let kick = running_harts & !(1usize << self_hart);
        if kick != 0 {
            crate::mp::kick_mask(kick);
        }
        crate::mp::kick_other_harts(self_hart);
    }
    #[cfg(not(target_arch = "riscv64"))]
    let _ = running_harts;

    target_cnt
}

/// HiveBase 全局硬件电源热键 `Ctrl-] P`：触发全机所有交互工作区优雅刷盘与有序级联关机。
pub fn hotkey_poweroff() {
    let cnt = begin_graceful_poweroff(None, read_now_ticks());
    crate::console::putstr("\r\n[hotkey] Ctrl-] P -> graceful poweroff draining ");
    crate::console::putdec(cnt);
    crate::console::putstr(" interactive workspace(s)\r\n");
}

/// 单个 Guest 执行 `SBI SRST`（`TRAP_ROT_SRST`）完成自身用户态级联停机后，在 `HS_LOCK` 内标记该工作区已排空。
pub(crate) unsafe fn on_guest_srst_locked(ws_id: usize, handle: usize) {
    let was_live = if let Some(c) = crate::lifecycle::ctx_mut(handle) {
        let live = c.state.is_live();
        if live {
            c.state = GuestState::Done;
        }
        c.timer_deadline = u64::MAX;
        c.saved_hvip = 0;
        live
    } else {
        false
    };
    if was_live && ws_id < WS_MAX && is_interactive(ws_id) && poweroff_draining() {
        POWEROFF_DRAINED_WS.fetch_add(1, Ordering::AcqRel);
    }
    if !poweroff_draining() && foreground() == ws_id {
        for alt in 0..WS_MAX {
            if alt != ws_id && is_interactive(alt) {
                if let Some(ah) = handle_of_locked(alt) {
                    if let Some(ac) = crate::lifecycle::ctx_mut(ah) {
                        if ac.state.is_live() {
                            thaw_ctx_locked(ac, alt, read_now_ticks());
                            set_foreground(alt);
                            break;
                        }
                    }
                }
            }
        }
    }
}

/// 可在任意宿主 hart 上本地直调的无阻塞 Workspace 操作（依赖调用方 hart 的 `CURRENT_GUESTS[tp]`）。
pub fn ws_dispatch_local(op: usize, a1: usize, a2: usize, a3: usize) -> Option<(usize, usize)> {
    let Ok(op_u32) = u32::try_from(op) else {
        return Some((ERR_INVALID_ARG, 0));
    };
    if let Some(caller_ws) = current_ws_id() {
        if let Err(denied) = quarantine_fence(caller_ws, op_u32, a1) {
            return Some(denied);
        }
    }
    match op_u32 {
        WS_OP_SELF if a2 == 0 => Some(ws_self()),
        WS_OP_FG_EPOCH if a1 == 0 && a2 == 0 => {
            Some((ERR_SUCCESS, FG_EPOCH.load(Ordering::Acquire) as usize))
        }
        WS_OP_SET_NAME => Some(ws_set_name(a1, a2, a3)),
        WS_OP_GET_NAME => Some(ws_get_name(a1, a2)),
        WS_OP_SET_WEIGHT => {
            if is_quarantine_ws(a1) {
                return Some((ERR_CAP_DENIED, 0));
            }
            Some(match crate::sched::set_weight(a1, a2) {
                Ok(()) => (ERR_SUCCESS, 0),
                Err(e) => (e as usize, 0),
            })
        }
        WS_OP_SCHED_INFO => Some(match crate::sched::sched_info(a1, a2) {
            Ok(v) => (ERR_SUCCESS, v),
            Err(e) => (e as usize, 0),
        }),
        WS_OP_GPA_TO_HPA if a2 == 0 => {
            let Some(caller_ws) = current_ws_id() else {
                return Some((ERR_INVALID_ARG, 0));
            };
            let translated = crate::mp::with_hs_lock(|| unsafe {
                let handle = handle_of_locked(caller_ws)?;
                let ctx = crate::lifecycle::ctx(handle)?;
                crate::mmu::translate_gpa(ctx.hgatp_root, a1)
            });
            Some(match translated {
                Some(hpa) => (ERR_SUCCESS, hpa),
                None => (ERR_INVALID_ARG, 0),
            })
        }
        WS_OP_DEV_INFO if a2 == 0 => Some(match crate::fdt::query_dev_info(a1) {
            Ok(word) => (ERR_SUCCESS, word as usize),
            Err(e) => (e as usize, 0),
        }),
        WS_OP_IRQ_CONSUME if a1 == 0 && a2 == 0 => {
            let Some(caller_ws) = current_ws_id() else {
                return Some((ERR_INVALID_ARG, 0));
            };
            // 先清 `HVIP_VSEIP_BIT` 再原子交换挂起位并在尾声复检，彻底消除多核并发投递下的丢唤醒窗口。
            let g_ptr = current_guest_ptr();
            if g_ptr != 0 {
                unsafe {
                    (*(g_ptr as *mut GuestContext)).saved_hvip &= !crate::HVIP_VSEIP_BIT;
                }
            }
            #[cfg(target_arch = "riscv64")]
            crate::csr::write_hvip(crate::csr::read_hvip() & !crate::HVIP_VSEIP_BIT);
            let mask = crate::plic::take_pending_ws_irqs(caller_ws);
            if crate::plic::has_pending_ws_irqs(caller_ws) {
                if g_ptr != 0 {
                    unsafe {
                        (*(g_ptr as *mut GuestContext)).saved_hvip |= crate::HVIP_VSEIP_BIT;
                    }
                }
                #[cfg(target_arch = "riscv64")]
                crate::csr::write_hvip(crate::csr::read_hvip() | crate::HVIP_VSEIP_BIT);
            }
            Some((ERR_SUCCESS, mask as usize))
        }
        WS_OP_IRQ_ACK if a2 == 0 => {
            let Some(caller_ws) = current_ws_id() else {
                return Some((ERR_INVALID_ARG, 0));
            };
            if a1 == 0
                || a1 >= MAX_IRQS
                || a1 == crate::plic::UART0_IRQ as usize
                || crate::fdt::irq_owner_ws(a1 as u32) != Some(caller_ws)
            {
                return Some((ERR_INVALID_ARG, 0));
            }
            crate::plic::unmask_device_irq(a1 as u32);
            Some((ERR_SUCCESS, 0))
        }
        WS_OP_TAKE_INTR if a1 == 0 && a2 == 0 => {
            let Some(caller_ws) = current_ws_id() else {
                return Some((ERR_INVALID_ARG, 0));
            };
            let is_fg = caller_ws == foreground();
            let hit = crate::console::take_intr(caller_ws, is_fg);
            Some((ERR_SUCCESS, usize::from(hit)))
        }
        WS_OP_KLOG_WRITE => {
            let Some(caller_ws) = current_ws_id() else {
                return Some((ERR_INVALID_ARG, 0));
            };
            if !(1..=8).contains(&a2) {
                return Some((ERR_INVALID_ARG, 0));
            }
            crate::klog::push_packed(caller_ws, a1 as u64, a2);
            Some((ERR_SUCCESS, a2))
        }
        WS_OP_KLOG_DUMP => {
            if a1 > 1 || a2 != 0 {
                return Some((ERR_INVALID_ARG, 0));
            }
            let Some(caller_ws) = current_ws_id() else {
                return Some((ERR_INVALID_ARG, 0));
            };
            let n = crate::klog::dump_to_uart(caller_ws, a1 != 0);
            Some((ERR_SUCCESS, n))
        }
        WS_OP_CHAN_SEND => {
            let Some(src_ws) = current_ws_id() else {
                return Some((ERR_INVALID_ARG, 0));
            };
            let dst_ws = a1 & 0xFF;
            // Hypervisor 检疫通道围栏：检疫沙盒仅可与其创建父工作区双向通信，严禁与兄弟工作区互通或触发 Workspace B 实例化。
            if is_quarantine_ws(src_ws) && quarantine_parent_of(src_ws) != Some(dst_ws) {
                QUARANTINE_DENIALS[src_ws].fetch_add(1, Ordering::Relaxed);
                return Some((ERR_CAP_DENIED, 0));
            }
            if dst_ws < WS_MAX
                && is_quarantine_ws(dst_ws)
                && quarantine_parent_of(dst_ws) != Some(src_ws)
            {
                return Some((ERR_CAP_DENIED, 0));
            }
            if dst_ws == 1 && handle_of(1).is_none() {
                let _ = ensure_workspace_b(false);
            }
            let occupied = handle_of(dst_ws).is_some();
            let res = crate::channel::chan_send(src_ws, a1, a2 as u64, occupied);
            let commit = ((a1 >> 24) & 1) != 0;
            if commit && res.0 == ERR_SUCCESS {
                wake_workspace(dst_ws);
            }
            Some(res)
        }
        WS_OP_CHAN_RECV => {
            let Some(dst_ws) = current_ws_id() else {
                return Some((ERR_INVALID_ARG, 0));
            };
            Some(crate::channel::chan_recv(dst_ws, a1))
        }
        WS_OP_CHAN_METRICS => {
            if handle_of(a1).is_none() {
                return Some((ERR_INVALID_ARG, 0));
            }
            if a2 == 3 {
                return Some((ERR_SUCCESS, QUARANTINE_DENIALS[a1].load(Ordering::Acquire)));
            }
            let (slices, last_h) = compute_stats(a1);
            Some(crate::channel::chan_metrics(a1, a2, slices, last_h))
        }
        _ => None,
    }
}

pub fn ws_dispatch(op: usize, id: usize, reserved: usize) -> (usize, usize) {
    ws_dispatch_full(op, id, reserved, 0)
}

/// 线程安全全核统一 Workspace 操作入口（任意在线 hart 均可直调，无需转发至 init hart）。
pub fn ws_dispatch_full(op: usize, a1: usize, a2: usize, a3: usize) -> (usize, usize) {
    let Ok(op_u32) = u32::try_from(op) else {
        return (ERR_INVALID_ARG, 0);
    };
    if let Some(caller_ws) = current_ws_id() {
        if let Err(denied) = quarantine_fence(caller_ws, op_u32, a1) {
            return denied;
        }
    }
    if let Some(res) = ws_dispatch_local(op, a1, a2, a3) {
        return res;
    }
    if op_u32 == WS_OP_GROW {
        return ws_grow(a1, a2);
    }
    if op_u32 == WS_OP_SHRINK {
        return ws_shrink(a1, a2);
    }
    if op_u32 == WS_OP_DAEMON {
        return ws_daemon(a1, a2);
    }
    if op_u32 == WS_OP_VCON_DUMP {
        return ws_vcon_dump(a1, a2);
    }
    if a2 != 0 {
        return (ERR_INVALID_ARG, 0);
    }
    match op_u32 {
        WS_OP_LIST => ws_list(),
        WS_OP_STATUS => ws_status(a1),
        WS_OP_CREATE => ws_create(a1),
        WS_OP_DESTROY => ws_destroy(a1),
        WS_OP_RESTART => ws_restart(a1),
        WS_OP_SWITCH => ws_switch(a1),
        WS_OP_SELF => ws_self(),
        WS_OP_QUOTA => ws_quota(a1),
        WS_OP_FREEZE => ws_freeze(a1),
        WS_OP_THAW => ws_thaw(a1),
        WS_OP_FG_EPOCH if a1 == 0 => (ERR_SUCCESS, FG_EPOCH.load(Ordering::Acquire) as usize),
        _ => (ERR_INVALID_ARG, 0),
    }
}

/// 在已持有 `HS_LOCK` 时解冻目标上下文，钳制防囤积 `vtime` 并重装唤醒定时。
unsafe fn thaw_ctx_locked(ctx: &mut GuestContext, ws_id: usize, now: u64) {
    if ctx.frozen {
        ctx.frozen = false;
        crate::sched::on_wakeup_vtime_locked(ctx);
        if crate::plic::has_pending_ws_irqs(ws_id) {
            ctx.saved_hvip |= crate::HVIP_VSEIP_BIT;
        }
        if matches!(ctx.state, GuestState::Ready) {
            if !is_interactive(ws_id) {
                ctx.timer_deadline = 0;
            } else if ctx.timer_deadline != u64::MAX
                || (ctx.vsie != 0 && ctx.saved_hvip == 0)
            {
                ctx.timer_deadline = now;
            }
        }
    }
}

fn ws_switch(id: usize) -> (usize, usize) {
    if id >= WS_MAX {
        return (ERR_INVALID_ARG, 0);
    }
    if is_quarantine_ws(id) {
        return (ERR_CAP_DENIED, 0);
    }
    // 切换到 ws 1 时若尚未实例化，按需启动第二完整工作区 Workspace B。
    if id == 1 && handle_of(1).is_none() {
        let _ = ensure_workspace_b(true);
    }
    if handle_of(id).is_none() {
        alert_str("[hivebase] ws switch ");
        alert_dec(id);
        alert_str(" DENIED: not occupied\n");
        return (ERR_INVALID_ARG, 0);
    }
    let now = now_ticks();
    let switched = crate::mp::with_hs_lock(|| unsafe {
        let Some(handle) = handle_of_locked(id) else {
            return Err(());
        };
        let Some(ctx) = crate::lifecycle::ctx_mut(handle) else {
            return Err(());
        };
        if !ctx.state.is_live() || !is_interactive(id) {
            return Err(());
        }
        let prev_fg = foreground();
        thaw_ctx_locked(ctx, id, now);
        if prev_fg != id {
            // 立即赋予新前台工作区最低 `vtime` 聚焦优先级，并唤醒其 VS `wfi` 以零延迟重绘提示符。
            crate::sched::boost_foreground_locked(ctx);
            match ctx.state {
                GuestState::Ready => {
                    ctx.timer_deadline = now;
                    ctx.saved_hvip |= crate::HVIP_VSTIP_BIT;
                }
                GuestState::Running { .. } => {
                    FG_RX_WAKE[id].store(true, Ordering::Release);
                }
                GuestState::Dead | GuestState::Done => {}
            }
            if let Some(ph) = handle_of_locked(prev_fg) {
                if let Some(pctx) = crate::lifecycle::ctx_mut(ph) {
                    if pctx.state.is_live() && !pctx.daemon {
                        pctx.frozen = true;
                    }
                }
            }
            set_foreground(id);
            FG_EPOCH.fetch_add(1, Ordering::Release);
            Ok(true)
        } else {
            Ok(false)
        }
    });
    match switched {
        Err(()) => {
            alert_str("[hivebase] ws switch ");
            alert_dec(id);
            alert_str(" DENIED: target not live/interactive\n");
            (ERR_INVALID_ARG, 0)
        }
        Ok(changed) => {
            if changed {
                crate::vcon::flush_on_switch(id);
                crate::mp::kick_other_harts(crate::context::this_hart());
            }
            (ERR_SUCCESS, 0)
        }
    }
}

fn ws_vcon_dump(id: usize, clear: usize) -> (usize, usize) {
    if id >= WS_MAX || clear > 1 {
        return (ERR_INVALID_ARG, 0);
    }
    let Some(handle) = handle_of(id) else {
        return (ERR_INVALID_ARG, 0);
    };
    let live = crate::mp::with_hs_lock(|| {
        crate::lifecycle::ctx(handle).is_some_and(|c| c.state.is_live())
    });
    if !live {
        return (ERR_INVALID_ARG, 0);
    }
    let n = crate::vcon::dump_to_uart(id, clear != 0);
    (ERR_SUCCESS, n)
}

fn ws_freeze(id: usize) -> (usize, usize) {
    if id >= WS_MAX || id == foreground() || current_ws_id() == Some(id) {
        return (ERR_INVALID_ARG, 0);
    }
    if is_quarantine_ws(id) {
        return (ERR_CAP_DENIED, 0);
    }
    let self_ctx = current_guest_ptr();
    let res = crate::mp::with_hs_lock(|| unsafe {
        let Some(handle) = handle_of_locked(id) else {
            return Err(ERR_INVALID_ARG);
        };
        let Some(ctx) = crate::lifecycle::ctx_mut(handle) else {
            return Err(ERR_INVALID_ARG);
        };
        if !ctx.state.is_live() || (ctx as *mut GuestContext as usize) == self_ctx {
            return Err(ERR_INVALID_ARG);
        }
        ctx.frozen = true;
        let running_hart = match ctx.state {
            GuestState::Running { hart } => Some(hart as usize),
            _ => None,
        };
        Ok((handle, running_hart))
    });
    let (handle, running_hart) = match res {
        Ok(v) => v,
        Err(e) => return (e, 0),
    };
    // 若目标工作区（交互或计算）正在其他 hart 上运行，立即发 IPI 抢占并锁外等待其归还，确保返回后立即 0 CPU 切片。
    if let Some(h) = running_hart {
        crate::mp::kick_hart(h);
        for iter in 0..8_000_000usize {
            let still_on = crate::mp::with_hs_lock(|| match crate::lifecycle::ctx(handle) {
                Some(ctx) => match ctx.state {
                    GuestState::Running { hart } => Some(hart as usize),
                    _ => None,
                },
                None => None,
            });
            match still_on {
                None => break,
                Some(other) => {
                    if (iter & 0xFFF) == 0xFFF {
                        crate::mp::kick_hart(other);
                    }
                    core::hint::spin_loop();
                }
            }
        }
    }
    (ERR_SUCCESS, 0)
}

fn ws_thaw(id: usize) -> (usize, usize) {
    if id >= WS_MAX {
        return (ERR_INVALID_ARG, 0);
    }
    if is_quarantine_ws(id) {
        return (ERR_CAP_DENIED, 0);
    }
    let now = now_ticks();
    let self_hart = crate::context::this_hart();
    let res = crate::mp::with_hs_lock(|| unsafe {
        let Some(handle) = handle_of_locked(id) else {
            return Err(ERR_INVALID_ARG);
        };
        let Some(ctx) = crate::lifecycle::ctx_mut(handle) else {
            return Err(ERR_INVALID_ARG);
        };
        if !ctx.state.is_live() {
            return Err(ERR_INVALID_ARG);
        }
        let was_frozen = ctx.frozen;
        thaw_ctx_locked(ctx, id, now);
        let idle_mask = if was_frozen {
            let pref = if ctx.last_hart != u32::MAX {
                Some(ctx.last_hart as usize)
            } else {
                None
            };
            crate::sched::idle_other_harts_mask_locked(self_hart, pref, 1)
        } else {
            0
        };
        Ok(idle_mask)
    });
    match res {
        Ok(idle_mask) => {
            if idle_mask != 0 {
                crate::mp::kick_mask(idle_mask);
            }
            (ERR_SUCCESS, 0)
        }
        Err(e) => (e, 0),
    }
}

fn ws_daemon(id: usize, on: usize) -> (usize, usize) {
    if id >= WS_MAX || on > 1 {
        return (ERR_INVALID_ARG, 0);
    }
    if is_quarantine_ws(id) {
        return (ERR_CAP_DENIED, 0);
    }
    let enable = on != 0;
    let now = now_ticks();
    let self_hart = crate::context::this_hart();
    let res = crate::mp::with_hs_lock(|| unsafe {
        let Some(handle) = handle_of_locked(id) else {
            return Err(ERR_INVALID_ARG);
        };
        let Some(ctx) = crate::lifecycle::ctx_mut(handle) else {
            return Err(ERR_INVALID_ARG);
        };
        if !ctx.state.is_live() {
            return Err(ERR_INVALID_ARG);
        }
        ctx.daemon = enable;
        let idle_mask = if enable && ctx.frozen {
            thaw_ctx_locked(ctx, id, now);
            let pref = if ctx.last_hart != u32::MAX {
                Some(ctx.last_hart as usize)
            } else {
                None
            };
            crate::sched::idle_other_harts_mask_locked(self_hart, pref, 1)
        } else {
            0
        };
        Ok(idle_mask)
    });
    match res {
        Ok(idle_mask) => {
            if idle_mask != 0 {
                crate::mp::kick_mask(idle_mask);
            }
            (ERR_SUCCESS, 0)
        }
        Err(e) => (e, 0),
    }
}

fn ensure_workspace_b(start_frozen: bool) -> Option<usize> {
    enum ReserveOutcome {
        Existing(usize),
        Wait,
        Reserved,
        Unavailable,
    }
    loop {
        let outcome = crate::mp::with_hs_lock(|| unsafe {
            let slot = &mut (&mut *WS.0.get())[1];
            if slot.handle == WS_RESERVED {
                ReserveOutcome::Wait
            } else if slot.handle != WS_FREE {
                ReserveOutcome::Existing(slot.handle)
            } else if slot.generation == 0 {
                ReserveOutcome::Unavailable
            } else {
                slot.handle = WS_RESERVED;
                ReserveOutcome::Reserved
            }
        });
        match outcome {
            ReserveOutcome::Existing(h) => return Some(h),
            ReserveOutcome::Wait => {
                core::hint::spin_loop();
            }
            ReserveOutcome::Unavailable => return None,
            ReserveOutcome::Reserved => match crate::lifecycle::create_workspace_b("ws-b", start_frozen) {
                Ok(h) => {
                    commit_reserved(1, h, true);
                    if !start_frozen {
                        let self_hart = crate::context::this_hart();
                        let idle = crate::mp::with_hs_lock(|| unsafe {
                            crate::sched::idle_other_harts_mask_locked(self_hart, None, 1)
                        });
                        if idle != 0 {
                            crate::mp::kick_mask(idle);
                        }
                    }
                    return Some(h);
                }
                Err(_) => {
                    cancel_reserved(1);
                    return None;
                }
            },
        }
    }
}

fn ws_self() -> (usize, usize) {
    let Some(self_id) = current_ws_id() else {
        return (ERR_INVALID_ARG, 0);
    };
    let fg_bit = if foreground() == self_id {
        WS_SELF_FLAG_FOREGROUND
    } else {
        0
    };
    let pwr_bit = if poweroff_draining() {
        WS_SELF_FLAG_POWEROFF
    } else {
        0
    };
    (ERR_SUCCESS, self_id | fg_bit | pwr_bit)
}

fn ws_list() -> (usize, usize) {
    let mut count = 0usize;
    let mut bitmap = 0usize;
    crate::mp::with_hs_lock(|| unsafe {
        for id in 0..WS_MAX {
            if handle_of_locked(id).is_some() {
                count += 1;
                bitmap |= 1 << id;
            }
        }
    });
    (ERR_SUCCESS, count | (bitmap << 8))
}

fn ws_status(id: usize) -> (usize, usize) {
    if id >= WS_MAX {
        return (ERR_INVALID_ARG, 0);
    }
    crate::mp::with_hs_lock(|| unsafe {
        let Some(handle) = handle_of_locked(id) else {
            return (ERR_INVALID_ARG, 0);
        };
        let Some(ctx) = crate::lifecycle::ctx(handle) else {
            return (ERR_INVALID_ARG, 0);
        };
        let state_code = if ctx.state.is_live() && ctx.frozen {
            WS_STATE_FROZEN as usize
        } else {
            ctx.state.visible_code()
        };
        let daemon_bit = if ctx.daemon { WS_STATUS_FLAG_DAEMON } else { 0 };
        let interactive_bit = if is_interactive(id) {
            WS_STATUS_FLAG_INTERACTIVE
        } else {
            0
        };
        let foreground_bit = if foreground() == id {
            WS_STATUS_FLAG_FOREGROUND
        } else {
            0
        };
        let quarantine_bit = if is_quarantine_ws(id) {
            WS_STATUS_FLAG_QUARANTINE
        } else {
            0
        };
        (
            ERR_SUCCESS,
            (state_code & 0x0f)
                | daemon_bit
                | interactive_bit
                | foreground_bit
                | quarantine_bit
                | (ctx.region_start << 8),
        )
    })
}

fn ws_quota(id: usize) -> (usize, usize) {
    if id >= WS_MAX {
        return (ERR_INVALID_ARG, 0);
    }
    crate::mp::with_hs_lock(|| unsafe {
        let Some(handle) = handle_of_locked(id) else {
            return (ERR_INVALID_ARG, 0);
        };
        let Some(ctx) = crate::lifecycle::ctx(handle) else {
            return (ERR_INVALID_ARG, 0);
        };
        (ERR_SUCCESS, ctx.region_size)
    })
}

#[cfg(target_arch = "riscv64")]
fn finish_reserved_dynamic_create(
    ws_id: usize,
    mode: usize,
    saved_name: [u8; WS_NAME_MAX],
) -> (usize, usize) {
    let name = WS_NAMES[ws_id - 2];
    match mode {
        WS_CREATE_INTERACTIVE => {
            let Ok(handle) = crate::lifecycle::create_interactive(name) else {
                cancel_reserved(ws_id);
                return (ERR_NOSPACE, 0);
            };
            commit_reserved_with_name(ws_id, handle, true, saved_name);
            (ERR_SUCCESS, ws_id)
        }
        WS_CREATE_QUARANTINE => {
            let parent_ws = current_ws_id().unwrap_or(0);
            if is_quarantine_ws(parent_ws) {
                cancel_reserved(ws_id);
                return (ERR_CAP_DENIED, 0);
            }
            let Ok(handle) = crate::lifecycle::create_interactive(name) else {
                cancel_reserved(ws_id);
                return (ERR_NOSPACE, 0);
            };
            crate::mp::with_hs_lock(|| unsafe {
                if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
                    ctx.frozen = false;
                    ctx.daemon = true;
                    ctx.timer_deadline = 0;
                }
            });
            commit_reserved_quarantine(ws_id, handle, parent_ws, saved_name);
            let self_hart = crate::context::this_hart();
            let idle = crate::mp::with_hs_lock(|| unsafe {
                crate::sched::idle_other_harts_mask_locked(self_hart, None, 1)
            });
            if idle != 0 {
                crate::mp::kick_mask(idle);
            }
            (ERR_SUCCESS, ws_id)
        }
        WS_CREATE_COMPUTE => {
            let Ok(handle) = crate::lifecycle::create(
                name,
                WS_REGION_SIZE,
                &raw const guest_w_start,
                &raw const guest_w_end,
            ) else {
                cancel_reserved(ws_id);
                return (ERR_NOSPACE, 0);
            };
            let ctx0 = crate::lifecycle::ctx(handle).expect("ws guest ctx must exist");
            let mid = ctx0.hgatp_root + crate::alloc::PT_GROUP_MID_OFF;
            unsafe {
                crate::mmu::build_shared_map(
                    ctx0.hgatp_root,
                    mid,
                    crate::context::SHARED_CACHE_START,
                    crate::context::SHARED_CACHE_SIZE,
                );
            }
            commit_reserved_with_name(ws_id, handle, false, saved_name);
            let self_hart = crate::context::this_hart();
            let idle = crate::mp::with_hs_lock(|| unsafe {
                crate::sched::idle_other_harts_mask_locked(self_hart, None, 1)
            });
            if idle != 0 {
                crate::mp::kick_mask(idle);
            }
            (ERR_SUCCESS, ws_id)
        }
        _ => {
            cancel_reserved(ws_id);
            (ERR_INVALID_ARG, 0)
        }
    }
}

#[cfg(target_arch = "riscv64")]
fn ws_create_in_slot(
    ws_id: usize,
    mode: usize,
    saved_name: [u8; WS_NAME_MAX],
) -> (usize, usize) {
    if ws_id == 1 {
        if mode != WS_CREATE_INTERACTIVE {
            return (ERR_INVALID_ARG, 0);
        }
        return match ensure_workspace_b(true) {
            Some(_) => {
                restore_ws_name(1, saved_name);
                (ERR_SUCCESS, 1)
            }
            None => (ERR_NOSPACE, 0),
        };
    }
    if !matches!(mode, WS_CREATE_INTERACTIVE | WS_CREATE_COMPUTE) {
        return (ERR_INVALID_ARG, 0);
    }
    if !try_reserve_specific_slot(ws_id) {
        return (ERR_NOSPACE, 0);
    }
    finish_reserved_dynamic_create(ws_id, mode, saved_name)
}

#[cfg(target_arch = "riscv64")]
fn ws_create(mode: usize) -> (usize, usize) {
    match mode {
        WS_CREATE_INTERACTIVE => {
            if handle_of(1).is_none() && slot_available(1) {
                return match ensure_workspace_b(true) {
                    Some(_) => (ERR_SUCCESS, 1),
                    None => (ERR_NOSPACE, 0),
                };
            }
            let Some(ws_id) = try_reserve_dynamic_slot() else {
                return (ERR_NOSPACE, 0);
            };
            finish_reserved_dynamic_create(ws_id, WS_CREATE_INTERACTIVE, [0u8; WS_NAME_MAX])
        }
        WS_CREATE_COMPUTE | WS_CREATE_QUARANTINE => {
            if mode == WS_CREATE_QUARANTINE && current_ws_id().is_some_and(is_quarantine_ws) {
                return (ERR_CAP_DENIED, 0);
            }
            let Some(ws_id) = try_reserve_dynamic_slot() else {
                return (ERR_NOSPACE, 0);
            };
            finish_reserved_dynamic_create(ws_id, mode, [0u8; WS_NAME_MAX])
        }
        _ => (ERR_INVALID_ARG, 0),
    }
}

#[cfg(not(target_arch = "riscv64"))]
#[allow(dead_code)]
fn ws_create(mode: usize) -> (usize, usize) {
    if !matches!(
        mode,
        WS_CREATE_INTERACTIVE | WS_CREATE_COMPUTE | WS_CREATE_QUARANTINE
    ) {
        return (ERR_INVALID_ARG, 0);
    }
    (ERR_NOSPACE, 0)
}

#[cfg(not(target_arch = "riscv64"))]
fn ws_create_in_slot(
    _ws_id: usize,
    mode: usize,
    _saved_name: [u8; WS_NAME_MAX],
) -> (usize, usize) {
    if mode != WS_CREATE_INTERACTIVE && mode != WS_CREATE_COMPUTE {
        return (ERR_INVALID_ARG, 0);
    }
    (ERR_NOSPACE, 0)
}

fn ws_destroy(id: usize) -> (usize, usize) {
    if id == WS_DESTROY_POWEROFF_ALL {
        let Some(caller_ws) = current_ws_id() else {
            return (ERR_CAP_DENIED, 0);
        };
        if !is_interactive(caller_ws) || is_quarantine_ws(caller_ws) {
            return (ERR_CAP_DENIED, 0);
        }
        let cnt = begin_graceful_poweroff(Some(caller_ws), read_now_ticks());
        return (ERR_SUCCESS, cnt);
    }
    match ws_destroy_impl(id) {
        Ok(()) => (ERR_SUCCESS, 0),
        Err(e) => (e, 0),
    }
}

fn ws_destroy_impl(id: usize) -> Result<(), usize> {
    if id == 0 || id >= WS_MAX || id == foreground() || current_ws_id() == Some(id) {
        return Err(ERR_INVALID_ARG);
    }
    let self_ctx = current_guest_ptr();
    let (handle, running_hart) = crate::mp::with_hs_lock(|| unsafe {
        let Some(handle) = handle_of_locked(id) else {
            return Err(ERR_INVALID_ARG);
        };
        let Some(ctx) = crate::lifecycle::ctx_mut(handle) else {
            return Err(ERR_INVALID_ARG);
        };
        if (ctx as *mut GuestContext as usize) == self_ctx {
            return Err(ERR_INVALID_ARG);
        }
        if STOP_REQ[id].swap(true, Ordering::AcqRel) {
            return Err(ERR_INVALID_ARG);
        }
        // 同步冻结禁止任何其他 hart 再次认领。
        ctx.frozen = true;
        match ctx.state {
            GuestState::Running { hart } => Ok((handle, Some(hart as usize))),
            _ => {
                ctx.state = GuestState::Dead;
                Ok((handle, None))
            }
        }
    })?;

    // 若目标工作区（交互或计算）正在其他 hart 运行，发送 IPI 立即抢占并在锁外等待其安全退出。
    if let Some(h) = running_hart {
        crate::mp::kick_hart(h);
        for iter in 0..8_000_000usize {
            let still_on = crate::mp::with_hs_lock(|| unsafe {
                let Some(ctx) = crate::lifecycle::ctx_mut(handle) else {
                    return None;
                };
                match ctx.state {
                    GuestState::Running { hart } => Some(hart as usize),
                    _ => {
                        ctx.state = GuestState::Dead;
                        None
                    }
                }
            });
            match still_on {
                None => break,
                Some(other) => {
                    if (iter & 0xFFF) == 0xFFF {
                        crate::mp::kick_hart(other);
                    }
                    core::hint::spin_loop();
                }
            }
        }
    }

    // 在释放或清零工作区物理内存前先复位其获配的 VirtIO MMIO 外设并恢复 PLIC 使能位。
    crate::fdt::quiesce_ws_devices(id);
    crate::lifecycle::destroy(handle).map_err(|_| ERR_INVALID_ARG)?;
    release(id);
    Ok(())
}

fn ws_restart(id: usize) -> (usize, usize) {
    if id == 0 || id >= WS_MAX || id == foreground() || current_ws_id() == Some(id) {
        return (ERR_INVALID_ARG, 0);
    }
    if is_quarantine_ws(id) {
        return (ERR_CAP_DENIED, 0);
    }
    let snap = crate::mp::with_hs_lock(|| unsafe {
        let occupied = handle_of_locked(id).is_some();
        if !occupied && id != 1 {
            return None;
        }
        let mode = if id == 1 || INTERACTIVE[id].load(Ordering::Acquire) {
            WS_CREATE_INTERACTIVE
        } else {
            WS_CREATE_COMPUTE
        };
        let saved_name = if occupied {
            (&*NAMES.0.get())[id]
        } else {
            [0u8; WS_NAME_MAX]
        };
        Some((occupied, mode, saved_name))
    });
    let Some((occupied, mode, saved_name)) = snap else {
        return (ERR_INVALID_ARG, 0);
    };
    if occupied {
        if let Err(e) = ws_destroy_impl(id) {
            return (e, 0);
        }
    }
    ws_create_in_slot(id, mode, saved_name)
}

fn ws_grow(id: usize, units: usize) -> (usize, usize) {
    if id >= WS_MAX {
        return (ERR_INVALID_ARG, 0);
    }
    if is_quarantine_ws(id) {
        return (ERR_CAP_DENIED, 0);
    }
    let interactive = is_interactive(id);
    if !interactive && id < 2 {
        return (ERR_INVALID_ARG, 0);
    }
    let Some(extra) = units.checked_mul(WS_REGION_SIZE).filter(|&e| e > 0) else {
        return (ERR_INVALID_ARG, 0);
    };
    let Some((handle, start, old_size, root, extra_n)) = crate::mp::with_hs_lock(|| unsafe {
        let handle = handle_of_locked(id)?;
        let ctx = crate::lifecycle::ctx(handle)?;
        if !ctx.state.is_live() || ctx.hgatp_root == 0 {
            return None;
        }
        Some((
            handle,
            ctx.region_start,
            ctx.region_size,
            ctx.hgatp_root,
            ctx.extra_n as usize,
        ))
    }) else {
        return (ERR_INVALID_ARG, 0);
    };
    let mid = root + crate::alloc::PT_GROUP_MID_OFF;
    if !interactive && extra_n == 0 {
        if let Ok(new_size) = crate::alloc::region_grow(start, extra) {
            let running_hart = crate::mp::with_hs_lock(|| unsafe {
                crate::mmu::extend_identity_map(root, mid, start + old_size, extra);
                crate::mmu::hfence_gvma();
                crate::sched::invalidate_tlb_for_ws_locked(id);
                if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
                    ctx.region_size = new_size;
                    ctx.prefix_size = new_size;
                    match ctx.state {
                        GuestState::Running { hart } => Some(hart as usize),
                        _ => None,
                    }
                } else {
                    None
                }
            });
            if let Some(h) = running_hart {
                crate::mp::kick_hart(h);
            }
            return (ERR_SUCCESS, new_size);
        }
    }
    let units_n = extra / WS_REGION_SIZE;
    if extra_n > 16 || units_n > 16 - extra_n {
        return (ERR_NOSPACE, 0);
    }
    let mut got = [0usize; 16];
    for (n, slot_hpa) in got.iter_mut().take(units_n).enumerate() {
        match crate::alloc::region_alloc(WS_REGION_SIZE) {
            Ok((hpa, _)) => {
                #[cfg(target_arch = "riscv64")]
                unsafe {
                    core::ptr::write_bytes(hpa as *mut u8, 0, WS_REGION_SIZE);
                }
                *slot_hpa = hpa;
            }
            Err(_) => {
                for prev in got.iter().take(n) {
                    let _ = crate::alloc::region_free(*prev, WS_REGION_SIZE);
                }
                return (ERR_NOSPACE, 0);
            }
        }
    }
    let running_hart = crate::mp::with_hs_lock(|| unsafe {
        let mut rh = None;
        if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
            let mut gpa = if interactive {
                KERNEL_GUEST_START + KERNEL_GUEST_SIZE + (ctx.extra_n as usize) * WS_REGION_SIZE
            } else {
                start + ctx.region_size
            };
            for hpa in got.iter().take(units_n) {
                crate::mmu::map_frame(root, mid, gpa, *hpa);
                let slot = ctx.extra_n as usize;
                ctx.extra_hpa[slot] = *hpa;
                ctx.extra_n = ctx.extra_n.saturating_add(1);
                gpa += WS_REGION_SIZE;
            }
            ctx.region_size += extra;
            crate::mmu::hfence_gvma();
            crate::sched::invalidate_tlb_for_ws_locked(id);
            if let GuestState::Running { hart } = ctx.state {
                rh = Some(hart as usize);
            }
        }
        rh
    });
    if let Some(h) = running_hart {
        crate::mp::kick_hart(h);
    }
    (ERR_SUCCESS, old_size + extra)
}

fn ws_shrink(id: usize, units: usize) -> (usize, usize) {
    if id >= WS_MAX {
        return (ERR_INVALID_ARG, 0);
    }
    if is_quarantine_ws(id) {
        return (ERR_CAP_DENIED, 0);
    }
    let interactive = is_interactive(id);
    if !interactive && id < 2 {
        return (ERR_INVALID_ARG, 0);
    }
    if interactive && current_ws_id().is_some_and(|caller| caller != id) {
        return (ERR_INVALID_ARG, 0);
    }
    let Some(extra) = units.checked_mul(WS_REGION_SIZE).filter(|&e| e > 0) else {
        return (ERR_INVALID_ARG, 0);
    };
    let Some((handle, start, old_size, root, extra_n)) = crate::mp::with_hs_lock(|| unsafe {
        let handle = handle_of_locked(id)?;
        let ctx = crate::lifecycle::ctx(handle)?;
        if !ctx.state.is_live() || ctx.hgatp_root == 0 {
            return None;
        }
        Some((
            handle,
            ctx.region_start,
            ctx.region_size,
            ctx.hgatp_root,
            ctx.extra_n as usize,
        ))
    }) else {
        return (ERR_INVALID_ARG, 0);
    };
    let mid = root + crate::alloc::PT_GROUP_MID_OFF;
    if interactive {
        if units == 0 || units > extra_n || old_size < KERNEL_GUEST_SIZE + extra {
            return (ERR_INVALID_ARG, 0);
        }
        let mut to_free = [0usize; 16];
        let mut to_free_n = 0usize;
        let running_hart = crate::mp::with_hs_lock(|| unsafe {
            let mut rh = None;
            if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
                let mut left = units;
                while left > 0 && ctx.extra_n > 0 {
                    let i = ctx.extra_n as usize - 1;
                    let hpa = ctx.extra_hpa[i];
                    let gpa = KERNEL_GUEST_START + KERNEL_GUEST_SIZE + i * WS_REGION_SIZE;
                    crate::mmu::unmap_frame(mid, gpa);
                    if to_free_n < to_free.len() {
                        to_free[to_free_n] = hpa;
                        to_free_n += 1;
                    }
                    ctx.extra_hpa[i] = 0;
                    ctx.extra_n -= 1;
                    ctx.region_size -= WS_REGION_SIZE;
                    left -= 1;
                }
                crate::mmu::hfence_gvma();
                crate::sched::invalidate_tlb_for_ws_locked(id);
                if let GuestState::Running { hart } = ctx.state {
                    rh = Some(hart as usize);
                }
            }
            rh
        });
        for &hpa in &to_free[..to_free_n] {
            let _ = crate::alloc::region_free(hpa, WS_REGION_SIZE);
        }
        if let Some(h) = running_hart {
            crate::mp::kick_hart(h);
        }
        return (ERR_SUCCESS, old_size - extra);
    }
    if extra >= old_size || old_size - extra < WS_REGION_SIZE {
        return (ERR_INVALID_ARG, 0);
    }
    let scatter_bytes = extra_n * WS_REGION_SIZE;
    let prefix_reclaim = extra.saturating_sub(scatter_bytes);
    let new_prefix = if prefix_reclaim == 0 {
        None
    } else {
        match crate::alloc::region_shrink(start, prefix_reclaim) {
            Ok(size) => Some(size),
            Err(_) => return (ERR_NOSPACE, 0),
        }
    };
    let mut remain = extra - prefix_reclaim;
    let mut to_free = [0usize; 16];
    let mut to_free_n = 0usize;
    let running_hart = crate::mp::with_hs_lock(|| unsafe {
        let mut rh = None;
        if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
            while remain >= WS_REGION_SIZE && ctx.extra_n > 0 {
                let i = ctx.extra_n as usize - 1;
                let hpa = ctx.extra_hpa[i];
                let gpa = start + ctx.prefix_size + i * WS_REGION_SIZE;
                crate::mmu::unmap_frame(mid, gpa);
                if to_free_n < to_free.len() {
                    to_free[to_free_n] = hpa;
                    to_free_n += 1;
                }
                ctx.extra_hpa[i] = 0;
                ctx.extra_n -= 1;
                ctx.region_size -= WS_REGION_SIZE;
                remain -= WS_REGION_SIZE;
            }
        }
        if let Some(size) = new_prefix {
            crate::mmu::shrink_identity_map(root, mid, start + size, prefix_reclaim);
            if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
                ctx.prefix_size = size;
            }
        }
        crate::mmu::hfence_gvma();
        crate::sched::invalidate_tlb_for_ws_locked(id);
        if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
            ctx.region_size = old_size - extra;
            if let GuestState::Running { hart } = ctx.state {
                rh = Some(hart as usize);
            }
        }
        rh
    });
    for &hpa in &to_free[..to_free_n] {
        let _ = crate::alloc::region_free(hpa, WS_REGION_SIZE);
    }
    if let Some(h) = running_hart {
        crate::mp::kick_hart(h);
    }
    (ERR_SUCCESS, old_size - extra)
}

#[cfg(test)]
pub(crate) fn with_test_lock<R>(f: impl FnOnce() -> R) -> R {
    static TEST_LOCK: AtomicBool = AtomicBool::new(false);
    while TEST_LOCK
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop();
    }
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            TEST_LOCK.store(false, Ordering::Release);
        }
    }
    let _g = Guard;
    f()
}

#[cfg(test)]
pub(crate) fn test_snapshot_state() -> ([usize; WS_MAX], [u32; WS_MAX], [bool; WS_MAX], usize) {
    unsafe {
        let ws = &*WS.0.get();
        let mut handles = [WS_FREE; WS_MAX];
        let mut gens = [1u32; WS_MAX];
        let mut interactive = [false; WS_MAX];
        for i in 0..WS_MAX {
            handles[i] = ws[i].handle;
            gens[i] = ws[i].generation;
            interactive[i] = INTERACTIVE[i].load(Ordering::Acquire);
        }
        (handles, gens, interactive, foreground())
    }
}

#[cfg(test)]
pub(crate) fn test_restore_state(
    handles: [usize; WS_MAX],
    gens: [u32; WS_MAX],
    interactive: [bool; WS_MAX],
    fg: usize,
) {
    POWEROFF_DRAINING.store(false, Ordering::Release);
    POWEROFF_PREEMPTED.store(false, Ordering::Release);
    POWEROFF_TARGET_WS.store(0, Ordering::Release);
    POWEROFF_DRAINED_WS.store(0, Ordering::Release);
    POWEROFF_PREEMPT_AT_TICKS.store(u64::MAX, Ordering::Release);
    POWEROFF_DEADLINE_TICKS.store(u64::MAX, Ordering::Release);
    unsafe {
        let ws = &mut *WS.0.get();
        for i in 0..WS_MAX {
            ws[i].handle = handles[i];
            ws[i].generation = gens[i];
            INTERACTIVE[i].store(interactive[i], Ordering::Release);
            QUARANTINE[i].store(false, Ordering::Release);
            QUARANTINE_PARENT[i].store(WS_FREE, Ordering::Release);
            QUARANTINE_DENIALS[i].store(0, Ordering::Release);
            STOP_REQ[i].store(false, Ordering::Release);
            FG_RX_WAKE[i].store(false, Ordering::Release);
            EXEC_SLICES[i].store(0, Ordering::Relaxed);
            LAST_HART[i].store(0, Ordering::Relaxed);
        }
        *NAMES.0.get() = [[0u8; WS_NAME_MAX]; WS_MAX];
        set_foreground(fg);
    }
}

#[cfg(test)]
pub(crate) fn test_clear_all() {
    test_restore_state([WS_FREE; WS_MAX], [1; WS_MAX], [false; WS_MAX], 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct RestoreWs([WsSlot; WS_MAX], [[u8; WS_NAME_MAX]; WS_MAX]);
    impl Drop for RestoreWs {
        fn drop(&mut self) {
            unsafe {
                *WS.0.get() = self.0;
                *NAMES.0.get() = self.1;
            }
        }
    }

    fn pack_name(s: &[u8]) -> (usize, usize) {
        let mut raw = [0u8; 16];
        let n = s.len().min(16);
        raw[..n].copy_from_slice(&s[..n]);
        let lo = u64::from_le_bytes(raw[0..8].try_into().unwrap()) as usize;
        let hi = u64::from_le_bytes(raw[8..16].try_into().unwrap()) as usize;
        (lo, hi)
    }

    fn read_name(id: usize) -> [u8; 16] {
        let (e0, lo) = ws_dispatch_local(WS_OP_GET_NAME as usize, id, 0, 0).unwrap();
        let (e1, hi) = ws_dispatch_local(WS_OP_GET_NAME as usize, id, 1, 0).unwrap();
        assert_eq!(e0, ERR_SUCCESS);
        assert_eq!(e1, ERR_SUCCESS);
        let mut out = [0u8; 16];
        out[0..8].copy_from_slice(&(lo as u64).to_le_bytes());
        out[8..16].copy_from_slice(&(hi as u64).to_le_bytes());
        out
    }

    #[test]
    fn dynamic_slot_selection_ignores_reserved_occupancy_and_skips_retirement() {
        with_test_lock(|| {
            let original = unsafe { *WS.0.get() };
            let orig_names = unsafe { *NAMES.0.get() };
            let _restore = RestoreWs(original, orig_names);
            let mut slots = [WsSlot {
                handle: WS_FREE,
                generation: 1,
            }; WS_MAX];
            slots[0].handle = 10;
            unsafe { *WS.0.get() = slots };
            assert_eq!(next_dynamic_slot(), Some(2));

            slots[1].handle = 11;
            unsafe { *WS.0.get() = slots };
            assert_eq!(next_dynamic_slot(), Some(2));
            slots[1].handle = WS_FREE;
            unsafe { *WS.0.get() = slots };
            assert_eq!(next_dynamic_slot(), Some(2));

            slots[2].generation = 0;
            unsafe { *WS.0.get() = slots };
            assert_eq!(next_dynamic_slot(), Some(3));

            for (ws_id, slot) in slots.iter_mut().enumerate().skip(3) {
                slot.handle = ws_id;
            }
            unsafe { *WS.0.get() = slots };
            assert_eq!(next_dynamic_slot(), None);
        });
    }

    #[test]
    fn workspace_naming_validates_dedupes_roundtrips_and_clears_on_release() {
        with_test_lock(|| {
            let original = unsafe { *WS.0.get() };
            let orig_names = unsafe { *NAMES.0.get() };
            let _restore = RestoreWs(original, orig_names);
            let mut slots = [WsSlot {
                handle: WS_FREE,
                generation: 1,
            }; WS_MAX];
            slots[0].handle = 0;
            slots[2].handle = 2;
            unsafe {
                *WS.0.get() = slots;
                *NAMES.0.get() = [[0u8; WS_NAME_MAX]; WS_MAX];
            }

            // Default unset name returns zeros; invalid half/id rejected.
            assert_eq!(read_name(0), [0u8; 16]);
            assert_eq!(
                ws_dispatch_local(WS_OP_GET_NAME as usize, 0, 2, 0),
                Some((ERR_INVALID_ARG, 0))
            );
            assert_eq!(
                ws_dispatch_local(WS_OP_GET_NAME as usize, WS_MAX, 0, 0),
                Some((ERR_INVALID_ARG, 0))
            );

            // Set valid 3-byte and max 16-byte names on live workspaces.
            let (lo, hi) = pack_name(b"dev");
            assert_eq!(
                ws_dispatch_local(WS_OP_SET_NAME as usize, 2, lo, hi),
                Some((ERR_SUCCESS, 0))
            );
            assert_eq!(&read_name(2)[..4], b"dev\0");

            let (lo16, hi16) = pack_name(b"main_ws-01234567");
            assert_eq!(
                ws_dispatch_local(WS_OP_SET_NAME as usize, 0, lo16, hi16),
                Some((ERR_SUCCESS, 0))
            );
            assert_eq!(&read_name(0), b"main_ws-01234567");

            // Duplicate name across live workspaces rejected; renaming self to same name ok.
            assert_eq!(
                ws_dispatch_local(WS_OP_SET_NAME as usize, 0, lo, hi),
                Some((ERR_INVALID_ARG, 0))
            );
            assert_eq!(
                ws_dispatch_local(WS_OP_SET_NAME as usize, 2, lo, hi),
                Some((ERR_SUCCESS, 0))
            );

            // Unoccupied slot rejected.
            let (lo_lab, hi_lab) = pack_name(b"lab");
            assert_eq!(
                ws_dispatch_local(WS_OP_SET_NAME as usize, 3, lo_lab, hi_lab),
                Some((ERR_INVALID_ARG, 0))
            );

            // Digit-only names, invalid characters, other-slot default ws<k>, and non-zero trailing bytes rejected.
            for bad in [b"0".as_slice(), b"123", b"bad name", b"a/b", b"ws0", b"dev!"] {
                let (blo, bhi) = pack_name(bad);
                assert_eq!(
                    ws_dispatch_local(WS_OP_SET_NAME as usize, 2, blo, bhi),
                    Some((ERR_INVALID_ARG, 0)),
                    "should reject {:?}",
                    bad
                );
            }
            // Non-zero byte after NUL (e.g. "a\0b") must be rejected.
            let bad_trail_lo = u64::from_le_bytes(*b"a\0b\0\0\0\0\0") as usize;
            assert_eq!(
                ws_dispatch_local(WS_OP_SET_NAME as usize, 2, bad_trail_lo, 0),
                Some((ERR_INVALID_ARG, 0))
            );
            // Existing valid name remains untouched after failed attempts.
            assert_eq!(&read_name(2)[..4], b"dev\0");

            // Empty name clears custom name back to default.
            assert_eq!(
                ws_dispatch_local(WS_OP_SET_NAME as usize, 0, 0, 0),
                Some((ERR_SUCCESS, 0))
            );
            assert_eq!(read_name(0), [0u8; 16]);

            // Release (called by ws_destroy_impl) clears name automatically so another slot can reuse it.
            release(2);
            assert_eq!(read_name(2), [0u8; 16]);
            assert_eq!(
                ws_dispatch_local(WS_OP_SET_NAME as usize, 0, lo, hi),
                Some((ERR_SUCCESS, 0))
            );
            assert_eq!(&read_name(0)[..4], b"dev\0");
        });
    }

    #[repr(align(16384))]
    struct TestPtSlot([usize; crate::alloc::PT_GROUP_STRIDE / 8]);

    #[test]
    fn interactive_ws_grow_and_shrink_map_and_reclaim_expansion_window() {
        static mut PT_SLOT: TestPtSlot = TestPtSlot([0; crate::alloc::PT_GROUP_STRIDE / 8]);
        with_test_lock(|| {
            let snap = test_snapshot_state();
            let (prev_in_use, prev_ctx) = crate::lifecycle::test_get_slot(0);
            crate::alloc::init();
            let free_before = crate::alloc::region_free_total();

            let root = unsafe {
                let slot = &raw mut PT_SLOT;
                (*slot).0.fill(0);
                (*slot).0.as_mut_ptr() as usize
            };
            let mid = root + crate::alloc::PT_GROUP_MID_OFF;
            unsafe {
                crate::mmu::build_identity_map(root, mid, KERNEL_GUEST_START, KERNEL_GUEST_SIZE);
            }

            let mut ctx = GuestContext::new();
            ctx.handle = 0;
            ctx.state = GuestState::Ready;
            ctx.hgatp_root = root;
            ctx.region_start = KERNEL_GUEST_START;
            ctx.region_size = KERNEL_GUEST_SIZE;
            ctx.prefix_size = KERNEL_GUEST_SIZE;

            test_clear_all();
            crate::lifecycle::test_set_slot(0, true, ctx);
            register(0, 0);
            mark_interactive(0);

            // Cannot shrink below base 32 MiB.
            assert_eq!(ws_shrink(0, 1), (ERR_INVALID_ARG, 0));

            // Grow ws 0 by +4 frames (+8 MiB -> 40 MiB total).
            assert_eq!(ws_grow(0, 4), (ERR_SUCCESS, KERNEL_GUEST_SIZE + 4 * WS_REGION_SIZE));
            assert_eq!(ws_quota(0), (ERR_SUCCESS, KERNEL_GUEST_SIZE + 4 * WS_REGION_SIZE));
            assert_eq!(crate::alloc::region_free_total(), free_before - 4 * WS_REGION_SIZE);

            let grown_ctx = crate::lifecycle::ctx(0).unwrap();
            assert_eq!(grown_ctx.extra_n, 4);
            for i in 0..4 {
                let gpa = 0x8700_0000 + i * WS_REGION_SIZE + 0x1234;
                assert_eq!(
                    unsafe { crate::mmu::translate_gpa(root, gpa) },
                    Some(grown_ctx.extra_hpa[i] + 0x1234)
                );
            }
            assert_eq!(unsafe { crate::mmu::translate_gpa(root, 0x8780_0000) }, None);

            // Exceeding +16 frames (+32 MiB) returns NoSpace without partial leak.
            assert_eq!(ws_grow(0, 13), (ERR_NOSPACE, 0));
            assert_eq!(crate::alloc::region_free_total(), free_before - 4 * WS_REGION_SIZE);

            // Shrink top 2 frames -> 36 MiB total, unmapping 0x8740_0000..0x8780_0000.
            assert_eq!(ws_shrink(0, 2), (ERR_SUCCESS, KERNEL_GUEST_SIZE + 2 * WS_REGION_SIZE));
            assert_eq!(unsafe { crate::mmu::translate_gpa(root, 0x8740_0000) }, None);
            assert!(unsafe { crate::mmu::translate_gpa(root, 0x8720_0000) }.is_some());
            assert_eq!(crate::alloc::region_free_total(), free_before - 2 * WS_REGION_SIZE);

            // Shrink remaining 2 frames -> back to 32 MiB, 100% HPA pool reclaimed.
            assert_eq!(ws_shrink(0, 2), (ERR_SUCCESS, KERNEL_GUEST_SIZE));
            assert_eq!(crate::alloc::region_free_total(), free_before);
            assert_eq!(unsafe { crate::mmu::translate_gpa(root, 0x8700_0000) }, None);

            crate::lifecycle::test_set_slot(0, prev_in_use, prev_ctx);
            test_restore_state(snap.0, snap.1, snap.2, snap.3);
        });
    }

    #[test]
    fn ws_restart_rejects_unoccupied_dynamic_slot_and_preserves_exact_slot_and_name() {
        with_test_lock(|| {
            let snap = test_snapshot_state();
            test_clear_all();
            register(0, 0);

            // Restarting an unoccupied dynamic slot (2..7) must fail with InvalidArg rather than spawning slot 2.
            assert_eq!(ws_restart(3), (ERR_INVALID_ARG, 0));
            assert!(handle_of(2).is_none());
            assert!(handle_of(3).is_none());

            // Reserve specifically slot 3 while slot 2 is completely free, and commit with preserved custom name.
            assert!(slot_available(2));
            assert!(try_reserve_specific_slot(3));
            assert!(slot_available(2));
            assert!(!slot_available(3));
            let mut custom = [0u8; WS_NAME_MAX];
            custom[..9].copy_from_slice(b"tenant-c3");
            commit_reserved_with_name(3, 3, true, custom);
            assert!(handle_of(2).is_none());
            assert_eq!(handle_of(3), Some(3));
            assert!(is_interactive(3));
            assert_eq!(&read_name(3)[..9], b"tenant-c3");

            // Slot 1 name restoration helper preserves user-assigned label across ws 1 restart.
            register(1, 1);
            let mut b_name = [0u8; WS_NAME_MAX];
            b_name[..7].copy_from_slice(b"stage-b");
            restore_ws_name(1, b_name);
            assert_eq!(&read_name(1)[..7], b"stage-b");

            test_restore_state(snap.0, snap.1, snap.2, snap.3);
        });
    }

    #[test]
    fn quarantine_workspace_enforces_escape_and_channel_fences_and_host_isolation() {
        with_test_lock(|| {
            let snap = test_snapshot_state();
            let prev_g0 = crate::lifecycle::test_get_slot(0);
            let prev_g1 = crate::lifecycle::test_get_slot(1);
            let prev_g2 = crate::lifecycle::test_get_slot(2);
            let prev_cur = unsafe { crate::context::CURRENT_GUESTS[0] };

            test_clear_all();
            let mut ctx0 = GuestContext::new();
            ctx0.handle = 0;
            ctx0.state = GuestState::Ready;
            ctx0.region_size = KERNEL_GUEST_SIZE;
            crate::lifecycle::test_set_slot(0, true, ctx0);
            register(0, 0);
            mark_interactive(0);

            let mut ctx1 = GuestContext::new();
            ctx1.handle = 1;
            ctx1.state = GuestState::Ready;
            ctx1.region_size = KERNEL_GUEST_SIZE;
            crate::lifecycle::test_set_slot(1, true, ctx1);
            register(1, 1);
            mark_interactive(1);

            let mut ctx2 = GuestContext::new();
            ctx2.handle = 2;
            ctx2.state = GuestState::Ready;
            ctx2.daemon = true;
            ctx2.region_size = KERNEL_GUEST_SIZE;
            crate::lifecycle::test_set_slot(2, true, ctx2);
            assert!(try_reserve_specific_slot(2));
            commit_reserved_quarantine(2, 2, 0, [0u8; WS_NAME_MAX]);

            assert!(is_quarantine_ws(2));
            assert_eq!(quarantine_parent_of(2), Some(0));
            assert_eq!(&read_name(2)[..6], b"qbox-2");
            let (st_err, st_bits) = ws_status(2);
            assert_eq!(st_err, ERR_SUCCESS);
            assert_ne!(st_bits & WS_STATUS_FLAG_QUARANTINE, 0);
            assert_ne!(st_bits & WS_STATUS_FLAG_DAEMON, 0);

            // Host cannot switch foreground UART into, thaw/freeze/daemon-toggle, rename, restart, or resize a quarantine workspace.
            let ptr0 = unsafe { crate::lifecycle::ctx_mut(0).unwrap() as *mut GuestContext as usize };
            let ptr1 = unsafe { crate::lifecycle::ctx_mut(1).unwrap() as *mut GuestContext as usize };
            let ptr2 = unsafe { crate::lifecycle::ctx_mut(2).unwrap() as *mut GuestContext as usize };
            unsafe {
                crate::context::CURRENT_GUESTS[0] = ptr0;
            }
            assert_eq!(ws_switch(2), (ERR_CAP_DENIED, 0));
            assert_eq!(ws_freeze(2), (ERR_CAP_DENIED, 0));
            assert_eq!(ws_thaw(2), (ERR_CAP_DENIED, 0));
            assert_eq!(ws_daemon(2, 0), (ERR_CAP_DENIED, 0));
            assert_eq!(ws_grow(2, 1), (ERR_CAP_DENIED, 0));
            assert_eq!(ws_shrink(2, 1), (ERR_CAP_DENIED, 0));
            assert_eq!(ws_restart(2), (ERR_CAP_DENIED, 0));
            let (nlo, nhi) = pack_name(b"escape");
            assert_eq!(ws_set_name(2, nlo, nhi), (ERR_CAP_DENIED, 0));

            // Parent ws 0 -> quarantine ws 2 channel send succeeds; sibling ws 1 -> quarantine ws 2 is hard-denied.
            let chunk_to_2 = 2 | (0 << 8) | (8 << 16) | (1 << 24);
            assert_eq!(
                ws_dispatch_full(WS_OP_CHAN_SEND as usize, chunk_to_2, 0x1122_3344, 0),
                (ERR_SUCCESS, 8)
            );
            unsafe {
                crate::context::CURRENT_GUESTS[0] = ptr1;
            }
            assert_eq!(
                ws_dispatch_full(WS_OP_CHAN_SEND as usize, chunk_to_2, 0x5566_7788, 0),
                (ERR_CAP_DENIED, 0)
            );

            // Inside quarantine ws 2: self-scoped queries and channel send to parent ws 0 succeed,
            // while cross-workspace enumeration, lifecycle ops, FDT summary, and sibling channels are hard-denied.
            unsafe {
                crate::context::CURRENT_GUESTS[0] = ptr2;
            }
            assert_eq!(ws_dispatch_full(WS_OP_SELF as usize, 0, 0, 0), (ERR_SUCCESS, 2));
            assert_eq!(ws_dispatch_full(WS_OP_STATUS as usize, 2, 0, 0).0, ERR_SUCCESS);
            assert_eq!(
                ws_dispatch_full(WS_OP_QUOTA as usize, 2, 0, 0),
                (ERR_SUCCESS, KERNEL_GUEST_SIZE)
            );
            assert_eq!(
                ws_dispatch_full(WS_OP_CHAN_RECV as usize, 0, 0, 0),
                (ERR_SUCCESS, (8 << 8))
            );
            assert_eq!(
                ws_dispatch_full(WS_OP_CHAN_RECV as usize, 1, 0, 0),
                (ERR_SUCCESS, 0x1122_3344)
            );
            let chunk_to_0 = 0 | (0 << 8) | (8 << 16) | (1 << 24);
            assert_eq!(
                ws_dispatch_full(WS_OP_CHAN_SEND as usize, chunk_to_0, 0x99aa_bbcc, 0),
                (ERR_SUCCESS, 8)
            );
            let chunk_to_1 = 1 | (0 << 8) | (8 << 16) | (1 << 24);
            assert_eq!(
                ws_dispatch_full(WS_OP_CHAN_SEND as usize, chunk_to_1, 0x99aa_bbcc, 0),
                (ERR_CAP_DENIED, 0)
            );
            for &(op, arg1) in &[
                (WS_OP_LIST, 0),
                (WS_OP_CREATE, WS_CREATE_COMPUTE),
                (WS_OP_CREATE, WS_CREATE_QUARANTINE),
                (WS_OP_DESTROY, 1),
                (WS_OP_SWITCH, 0),
                (WS_OP_STATUS, 0),
                (WS_OP_QUOTA, 0),
                (WS_OP_GET_NAME, 0),
                (WS_OP_SCHED_INFO, 0),
                (WS_OP_CHAN_METRICS, 2),
                (WS_OP_DEV_INFO, shared::dev_info::DEV_QUERY_SUMMARY),
            ] {
                assert_eq!(
                    ws_dispatch_full(op as usize, arg1, 0, 0),
                    (ERR_CAP_DENIED, 0),
                    "quarantine escape op={} arg1={} must return CapDenied",
                    op,
                    arg1
                );
            }

            assert_eq!(
                ws_dispatch_full(WS_OP_DESTROY as usize, WS_DESTROY_POWEROFF_ALL, 0, 0),
                (ERR_CAP_DENIED, 0)
            );

            release(2);
            assert!(!is_quarantine_ws(2));
            assert_eq!(quarantine_parent_of(2), None);

            unsafe {
                crate::context::CURRENT_GUESTS[0] = prev_cur;
            }
            crate::lifecycle::test_set_slot(0, prev_g0.0, prev_g0.1);
            crate::lifecycle::test_set_slot(1, prev_g1.0, prev_g1.1);
            crate::lifecycle::test_set_slot(2, prev_g2.0, prev_g2.1);
            test_restore_state(snap.0, snap.1, snap.2, snap.3);
        });
    }

    #[test]
    fn graceful_poweroff_thaws_and_wakes_all_interactive_workspaces_and_fences_compute() {
        with_test_lock(|| {
            let snap = test_snapshot_state();
            let prev_g0 = crate::lifecycle::test_get_slot(0);
            let prev_g1 = crate::lifecycle::test_get_slot(1);
            let prev_g2 = crate::lifecycle::test_get_slot(2);
            let prev_cur = unsafe { crate::context::CURRENT_GUESTS[0] };

            test_clear_all();
            crate::console::clear_intr(0);
            crate::console::clear_intr(1);
            crate::console::clear_intr(2);

            let mut ctx0 = GuestContext::new();
            ctx0.handle = 0;
            ctx0.state = GuestState::Ready;
            crate::lifecycle::test_set_slot(0, true, ctx0);
            register(0, 0);
            mark_interactive(0);

            let mut ctx1 = GuestContext::new();
            ctx1.handle = 1;
            ctx1.state = GuestState::Ready;
            ctx1.frozen = true;
            ctx1.timer_deadline = u64::MAX;
            crate::lifecycle::test_set_slot(1, true, ctx1);
            register(1, 1);
            mark_interactive(1);

            let mut ctx2 = GuestContext::new();
            ctx2.handle = 2;
            ctx2.state = GuestState::Ready;
            crate::lifecycle::test_set_slot(2, true, ctx2);
            register(2, 2);

            let ptr0 = unsafe { crate::lifecycle::ctx_mut(0).unwrap() as *mut GuestContext as usize };
            let ptr1 = unsafe { crate::lifecycle::ctx_mut(1).unwrap() as *mut GuestContext as usize };
            let ptr2 = unsafe { crate::lifecycle::ctx_mut(2).unwrap() as *mut GuestContext as usize };

            // Compute workspace (ws 2) cannot initiate whole-machine graceful poweroff.
            unsafe {
                crate::context::CURRENT_GUESTS[0] = ptr2;
            }
            assert_eq!(
                ws_dispatch_full(WS_OP_DESTROY as usize, WS_DESTROY_POWEROFF_ALL, 0, 0),
                (ERR_CAP_DENIED, 0)
            );
            assert!(!poweroff_draining());

            // Interactive ws 0 initiates graceful poweroff: ws 2 (compute) closes immediately, ws 1 (frozen) thaws & wakes.
            unsafe {
                crate::context::CURRENT_GUESTS[0] = ptr0;
            }
            assert_eq!(
                ws_dispatch_full(WS_OP_DESTROY as usize, WS_DESTROY_POWEROFF_ALL, 0, 0),
                (ERR_SUCCESS, 2)
            );
            assert!(poweroff_draining());
            assert_eq!(poweroff_counts(), (0, 2));
            assert_eq!(
                ws_dispatch_full(WS_OP_SELF as usize, 0, 0, 0),
                (ERR_SUCCESS, 0 | WS_SELF_FLAG_FOREGROUND | WS_SELF_FLAG_POWEROFF)
            );
            unsafe {
                crate::context::CURRENT_GUESTS[0] = ptr1;
            }
            assert_eq!(
                ws_dispatch_full(WS_OP_SELF as usize, 0, 0, 0),
                (ERR_SUCCESS, 1 | WS_SELF_FLAG_POWEROFF)
            );
            let c1 = crate::lifecycle::ctx(1).unwrap();
            assert!(!c1.frozen);
            assert_ne!(c1.saved_hvip & crate::HVIP_VSTIP_BIT, 0);
            assert_eq!(c1.timer_deadline, 0);
            // Phase 1 (0..150ms) gives thawed ws 1 a soft grace window to finish exiting `ws switch` & flush `.history`.
            assert!(!crate::console::take_intr(1, false));
            // Phase 2 (>= 150ms) arms CTRL_C_PENDING to preempt any blocking foreground child.
            maybe_preempt_poweroff_stragglers(POWEROFF_PREEMPT_TICKS);
            assert!(crate::console::take_intr(1, false));
            let c2 = crate::lifecycle::ctx(2).unwrap();
            assert_eq!(c2.state, GuestState::Done);

            // Sequential SRST completion increments drained counter without premature termination of remaining ws.
            unsafe {
                on_guest_srst_locked(0, 0);
                assert_eq!(poweroff_counts(), (1, 2));
                assert!(crate::lifecycle::ctx(1).unwrap().state.is_live());
                on_guest_srst_locked(1, 1);
                assert_eq!(poweroff_counts(), (2, 2));
            }

            unsafe {
                crate::context::CURRENT_GUESTS[0] = prev_cur;
            }
            crate::lifecycle::test_set_slot(0, prev_g0.0, prev_g0.1);
            crate::lifecycle::test_set_slot(1, prev_g1.0, prev_g1.1);
            crate::lifecycle::test_set_slot(2, prev_g2.0, prev_g2.1);
            test_restore_state(snap.0, snap.1, snap.2, snap.3);
        });
    }
}
