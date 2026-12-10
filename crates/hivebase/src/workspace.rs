//! Workspace ID 空间与控制操作（list / status / create / destroy / restart / switch / self / grow / quota / shrink / freeze / thaw / daemon）。

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use shared::{
    Error, WS_CREATE_COMPUTE, WS_CREATE_INTERACTIVE, WS_OP_CHAN_METRICS, WS_OP_CHAN_RECV,
    WS_OP_CHAN_SEND, WS_OP_CREATE, WS_OP_DAEMON, WS_OP_DESTROY, WS_OP_FG_EPOCH, WS_OP_FREEZE,
    WS_OP_GROW, WS_OP_LIST, WS_OP_QUOTA, WS_OP_RESTART, WS_OP_SELF, WS_OP_SHRINK, WS_OP_STATUS,
    WS_OP_SWITCH, WS_OP_TAKE_INTR, WS_OP_THAW, WS_OP_VCON_DUMP, WS_STATE_FROZEN,
    WS_STATUS_FLAG_DAEMON, WS_STATUS_FLAG_FOREGROUND, WS_STATUS_FLAG_INTERACTIVE,
};

use crate::console::{putdec, putstr};
use crate::context::{current_guest_ptr, GuestContext, GuestState};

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

const WS_NAMES: [&str; 6] = ["W2", "W3", "W4", "W5", "W6", "W7"];
const WS_FREE: usize = usize::MAX;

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

struct Interactive(UnsafeCell<[bool; WS_MAX]>);
unsafe impl Sync for Interactive {}
static INTERACTIVE: Interactive = Interactive(UnsafeCell::new([false; WS_MAX]));

static FOREGROUND: AtomicUsize = AtomicUsize::new(0);
static FG_EPOCH: AtomicU64 = AtomicU64::new(1);

static STOP_REQ: [AtomicBool; WS_MAX] = [const { AtomicBool::new(false) }; WS_MAX];
static EXEC_SLICES: [AtomicU64; WS_MAX] = [const { AtomicU64::new(0) }; WS_MAX];
static LAST_HART: [AtomicUsize; WS_MAX] = [const { AtomicUsize::new(0) }; WS_MAX];

pub fn mark_interactive(ws_id: usize) {
    if ws_id < WS_MAX {
        unsafe { (&mut *INTERACTIVE.0.get())[ws_id] = true };
    }
}

pub(crate) fn is_interactive(ws_id: usize) -> bool {
    ws_id < WS_MAX && unsafe { (&*INTERACTIVE.0.get())[ws_id] }
}

/// 当副核在线时，全部交互式工作区（`is_interactive(ws_id)`，含 `ws 0`、`ws 1` 及动态创建的 `ws 2..7`）
/// 固定由主核（Hart 0）调度；无 MMIO 并行计算工作区（`!is_interactive(ws_id)`）交由副核（Hart 1）并发执行。
pub fn sched_on_init_hart(ws_id: usize) -> bool {
    crate::mp::secondary_started() == 0 || is_interactive(ws_id)
}

pub fn stop_requested(ws_id: usize) -> bool {
    ws_id < WS_MAX && STOP_REQ[ws_id].load(Ordering::Acquire)
}

pub fn record_compute_slice(ws_id: usize, hart: usize) {
    if ws_id < WS_MAX {
        EXEC_SLICES[ws_id].fetch_add(1, Ordering::Relaxed);
        LAST_HART[ws_id].store(hart, Ordering::Relaxed);
    }
}

pub fn record_host_slice(ws_id: usize, hart: usize) {
    record_compute_slice(ws_id, hart);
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
    if handle == WS_FREE {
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

pub fn foreground_handle() -> Option<usize> {
    handle_of(foreground())
}

pub fn is_foreground_host_hart() -> bool {
    current_ws_id() == Some(foreground())
}

#[inline(never)]
pub fn this_hart_may_touch_uart() -> bool {
    if crate::mp::secondary_started() == 0 {
        true
    } else {
        is_foreground_host_hart()
    }
}

pub(crate) fn set_foreground(id: usize) {
    FOREGROUND.store(id, Ordering::Release);
}

pub fn current_ws_id() -> Option<usize> {
    for id in 0..WS_MAX {
        if let Some(h) = handle_of(id) {
            unsafe {
                if let Some(c) = crate::lifecycle::ctx_mut(h) {
                    if (c as *mut crate::context::GuestContext as usize) == current_guest_ptr() {
                        return Some(id);
                    }
                }
            }
        }
    }
    None
}

fn slot_available(ws_id: usize) -> bool {
    if ws_id >= WS_MAX {
        return false;
    }
    unsafe {
        let slot = (&*WS.0.get())[ws_id];
        slot.handle == WS_FREE && slot.generation != 0
    }
}

fn next_dynamic_slot() -> Option<usize> {
    (2..WS_MAX).find(|&ws_id| slot_available(ws_id))
}

pub fn register(ws_id: usize, handle: usize) {
    crate::mp::with_hs_lock(|| unsafe {
        let slot = &mut (&mut *WS.0.get())[ws_id];
        assert!(slot.handle == WS_FREE && slot.generation != 0);
        slot.handle = handle;
    });
    STOP_REQ[ws_id].store(false, Ordering::Release);
    EXEC_SLICES[ws_id].store(0, Ordering::Relaxed);
    LAST_HART[ws_id].store(0, Ordering::Relaxed);
    crate::channel::reset_ws(ws_id);
    crate::vcon::clear(ws_id);
    crate::console::clear_intr(ws_id);
}

pub fn snapshot() -> [usize; WS_MAX] {
    crate::mp::with_hs_lock(|| unsafe {
        let mut out = [WS_FREE; WS_MAX];
        for (i, s) in (&*WS.0.get()).iter().enumerate() {
            out[i] = s.handle;
        }
        out
    })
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
    if h == WS_FREE {
        None
    } else {
        Some(h)
    }
}

/// 唤醒副核上的存活未冻结计算 Workspace（清除其延迟截止时刻后发送 IPI）。
/// 冻结中的计算 Workspace 绝不被唤醒，保持 0 CPU 切片。
fn wake_compute_workspace(ws_id: usize) {
    let should_kick = crate::mp::with_hs_lock(|| unsafe {
        if ws_id >= WS_MAX || is_interactive(ws_id) {
            return false;
        }
        let Some(h) = handle_of_locked(ws_id) else {
            return false;
        };
        if let Some(ctx) = crate::lifecycle::ctx_mut(h) {
            if ctx.state.is_live() && !ctx.idle && !ctx.frozen {
                ctx.timer_deadline = 0;
                return true;
            }
        }
        false
    });
    if should_kick {
        crate::mp::kick_secondaries();
    }
}

fn release(ws_id: usize) {
    crate::mp::with_hs_lock(|| unsafe {
        let slot = &mut (&mut *WS.0.get())[ws_id];
        slot.handle = WS_FREE;
        slot.generation = slot.generation.checked_add(1).unwrap_or(0);
        (&mut *INTERACTIVE.0.get())[ws_id] = false;
    });
    STOP_REQ[ws_id].store(false, Ordering::Release);
    EXEC_SLICES[ws_id].store(0, Ordering::Relaxed);
    LAST_HART[ws_id].store(0, Ordering::Relaxed);
    crate::channel::reset_ws(ws_id);
    crate::vcon::clear(ws_id);
    crate::console::clear_intr(ws_id);
}

/// 可在任意宿主 hart 上本地直调的无阻塞 Workspace 操作（依赖调用方 hart 的 `CURRENT_GUESTS[tp]`）。
pub fn ws_dispatch_local(op: usize, a1: usize, a2: usize) -> Option<(usize, usize)> {
    let Ok(op_u32) = u32::try_from(op) else {
        return Some((ERR_INVALID_ARG, 0));
    };
    match op_u32 {
        WS_OP_SELF if a2 == 0 => Some(ws_self()),
        WS_OP_FG_EPOCH if a1 == 0 && a2 == 0 => {
            Some((ERR_SUCCESS, FG_EPOCH.load(Ordering::Acquire) as usize))
        }
        WS_OP_TAKE_INTR if a1 == 0 && a2 == 0 => {
            let Some(caller_ws) = current_ws_id() else {
                return Some((ERR_INVALID_ARG, 0));
            };
            let is_fg = caller_ws == foreground();
            let hit = crate::console::take_intr(caller_ws, is_fg);
            Some((ERR_SUCCESS, usize::from(hit)))
        }
        WS_OP_CHAN_SEND => {
            let Some(src_ws) = current_ws_id() else {
                return Some((ERR_INVALID_ARG, 0));
            };
            let dst_ws = a1 & 0xFF;
            if dst_ws == 1
                && handle_of(1).is_none()
                && crate::context::this_hart() == crate::mp::init_hart_id()
            {
                let _ = ensure_workspace_b(false);
            }
            let occupied = handle_of(dst_ws).is_some();
            let res = crate::channel::chan_send(src_ws, a1, a2 as u64, occupied);
            let commit = ((a1 >> 24) & 1) != 0;
            if commit && res.0 == ERR_SUCCESS && !sched_on_init_hart(dst_ws) {
                wake_compute_workspace(dst_ws);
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
            let (slices, last_h) = compute_stats(a1);
            Some(crate::channel::chan_metrics(a1, a2, slices, last_h))
        }
        _ => None,
    }
}

pub fn ws_dispatch(op: usize, id: usize, reserved: usize) -> (usize, usize) {
    if let Some(res) = ws_dispatch_local(op, id, reserved) {
        return res;
    }
    let Ok(op_u32) = u32::try_from(op) else {
        return (ERR_INVALID_ARG, 0);
    };
    if op_u32 == WS_OP_GROW {
        return ws_grow(id, reserved);
    }
    if op_u32 == WS_OP_SHRINK {
        return ws_shrink(id, reserved);
    }
    if op_u32 == WS_OP_DAEMON {
        return ws_daemon(id, reserved);
    }
    if op_u32 == WS_OP_VCON_DUMP {
        return ws_vcon_dump(id, reserved);
    }
    if reserved != 0 {
        return (ERR_INVALID_ARG, 0);
    }
    match op_u32 {
        WS_OP_LIST => ws_list(),
        WS_OP_STATUS => ws_status(id),
        WS_OP_CREATE => ws_create(id),
        WS_OP_DESTROY => ws_destroy(id),
        WS_OP_RESTART => ws_restart(id),
        WS_OP_SWITCH => ws_switch(id),
        WS_OP_SELF => ws_self(),
        WS_OP_QUOTA => ws_quota(id),
        WS_OP_FREEZE => ws_freeze(id),
        WS_OP_THAW => ws_thaw(id),
        WS_OP_FG_EPOCH if id == 0 => (ERR_SUCCESS, FG_EPOCH.load(Ordering::Acquire) as usize),
        _ => (ERR_INVALID_ARG, 0),
    }
}

fn thaw_ctx_locked(ctx: &mut GuestContext, now: u64) {
    if ctx.frozen {
        ctx.frozen = false;
        ctx.starve_skip = 0;
        if ctx.timer_deadline != u64::MAX || (ctx.vsie != 0 && ctx.saved_hvip == 0) {
            ctx.timer_deadline = now;
        }
    }
}

fn ws_switch(id: usize) -> (usize, usize) {
    // 切换到 ws 1 时若尚未实例化，按需启动第二完整工作区 Workspace B。
    if id == 1 && handle_of(1).is_none() {
        let _ = ensure_workspace_b(true);
    }
    let Some(handle) = handle_of(id) else {
        putstr("[hivebase] ws switch ");
        putdec(id);
        putstr(" DENIED: not occupied\n");
        return (ERR_INVALID_ARG, 0);
    };
    let prev_fg = foreground();
    let prev_handle = if prev_fg != id {
        handle_of(prev_fg)
    } else {
        None
    };
    let now = now_ticks();
    let ok = crate::mp::with_hs_lock(|| unsafe {
        let Some(ctx) = crate::lifecycle::ctx_mut(handle) else {
            return false;
        };
        if !ctx.state.is_live() || !is_interactive(id) {
            return false;
        }
        thaw_ctx_locked(ctx, now);
        // 若目标处于 daemon 未冻结且正休眠在 idle_wfi，立即到期唤醒以零延迟重绘前台提示符。
        if prev_fg != id && ctx.timer_deadline != u64::MAX {
            ctx.timer_deadline = now;
        }
        if let Some(ph) = prev_handle {
            if let Some(pctx) = crate::lifecycle::ctx_mut(ph) {
                if pctx.state.is_live() && !pctx.daemon {
                    pctx.frozen = true;
                }
            }
        }
        true
    });
    if !ok {
        putstr("[hivebase] ws switch ");
        putdec(id);
        putstr(" DENIED: target not live/interactive\n");
        return (ERR_INVALID_ARG, 0);
    }
    if prev_fg != id {
        set_foreground(id);
        FG_EPOCH.fetch_add(1, Ordering::Release);
        crate::vcon::flush_on_switch(id);
    }
    crate::reprogram_host_timer();
    (ERR_SUCCESS, 0)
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
    if id >= WS_MAX || id == foreground() {
        return (ERR_INVALID_ARG, 0);
    }
    let Some(handle) = handle_of(id) else {
        return (ERR_INVALID_ARG, 0);
    };
    let self_ctx = current_guest_ptr();
    let (settled, res) = crate::mp::with_hs_lock(|| unsafe {
        let Some(ctx) = crate::lifecycle::ctx_mut(handle) else {
            return (true, Err(ERR_INVALID_ARG));
        };
        if !ctx.state.is_live() || (ctx as *mut GuestContext as usize) == self_ctx {
            return (true, Err(ERR_INVALID_ARG));
        }
        ctx.frozen = true;
        let running = matches!(ctx.state, GuestState::Running { .. });
        (!running, Ok(()))
    });
    if let Err(e) = res {
        return (e, 0);
    }
    // 若目标动态计算工作区正在副核执行当前微时间片，等待其释放所有权后再返回，确保返回后立即 0 CPU 切片。
    if !settled {
        for _ in 0..8_000_000 {
            let done = crate::mp::with_hs_lock(|| {
                crate::lifecycle::ctx(handle)
                    .is_none_or(|ctx| !matches!(ctx.state, GuestState::Running { .. }))
            });
            if done {
                break;
            }
            core::hint::spin_loop();
        }
    }
    crate::reprogram_host_timer();
    if !sched_on_init_hart(id) {
        crate::mp::kick_secondaries();
    }
    (ERR_SUCCESS, 0)
}

fn ws_thaw(id: usize) -> (usize, usize) {
    let Some(handle) = handle_of(id) else {
        return (ERR_INVALID_ARG, 0);
    };
    let now = now_ticks();
    let compute_target = !sched_on_init_hart(id);
    let thawed = crate::mp::with_hs_lock(|| unsafe {
        let Some(ctx) = crate::lifecycle::ctx_mut(handle) else {
            return Err(ERR_INVALID_ARG);
        };
        if !ctx.state.is_live() {
            return Err(ERR_INVALID_ARG);
        }
        let was_frozen = ctx.frozen;
        thaw_ctx_locked(ctx, now);
        if was_frozen && compute_target {
            ctx.timer_deadline = 0;
        }
        Ok(was_frozen)
    });
    match thawed {
        Ok(was_frozen) => {
            if was_frozen {
                if !compute_target {
                    crate::reprogram_host_timer();
                } else {
                    crate::mp::kick_secondaries();
                }
            }
            (ERR_SUCCESS, 0)
        }
        Err(e) => (e, 0),
    }
}

fn ws_daemon(id: usize, on: usize) -> (usize, usize) {
    if on > 1 {
        return (ERR_INVALID_ARG, 0);
    }
    let Some(handle) = handle_of(id) else {
        return (ERR_INVALID_ARG, 0);
    };
    let enable = on != 0;
    let now = now_ticks();
    let compute_target = !sched_on_init_hart(id);
    let thawed = crate::mp::with_hs_lock(|| unsafe {
        let Some(ctx) = crate::lifecycle::ctx_mut(handle) else {
            return Err(ERR_INVALID_ARG);
        };
        if !ctx.state.is_live() {
            return Err(ERR_INVALID_ARG);
        }
        ctx.daemon = enable;
        let mut did_thaw = false;
        if enable && ctx.frozen {
            thaw_ctx_locked(ctx, now);
            if compute_target {
                ctx.timer_deadline = 0;
            }
            did_thaw = true;
        }
        Ok(did_thaw)
    });
    match thawed {
        Ok(did_thaw) => {
            if did_thaw {
                if !compute_target {
                    crate::reprogram_host_timer();
                } else {
                    crate::mp::kick_secondaries();
                }
            }
            (ERR_SUCCESS, 0)
        }
        Err(e) => (e, 0),
    }
}

fn ensure_workspace_b(start_frozen: bool) -> Option<usize> {
    if let Some(h) = handle_of(1) {
        return Some(h);
    }
    if !slot_available(1) {
        return None;
    }
    match crate::lifecycle::create_workspace_b("ws-b", start_frozen) {
        Ok(h) => {
            register(1, h);
            mark_interactive(1);
            Some(h)
        }
        Err(_) => None,
    }
}

fn ws_self() -> (usize, usize) {
    let Some(self_id) = current_ws_id() else {
        return (ERR_INVALID_ARG, 0);
    };
    let fg = usize::from(foreground() == self_id);
    (ERR_SUCCESS, self_id | (fg << 8))
}

fn ws_list() -> (usize, usize) {
    let mut count = 0usize;
    let mut bitmap = 0usize;
    for id in 0..WS_MAX {
        if handle_of(id).is_some() {
            count += 1;
            bitmap |= 1 << id;
        }
    }
    (ERR_SUCCESS, count | (bitmap << 8))
}

fn ws_status(id: usize) -> (usize, usize) {
    let Some(handle) = handle_of(id) else {
        return (ERR_INVALID_ARG, 0);
    };
    crate::mp::with_hs_lock(|| {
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
        (
            ERR_SUCCESS,
            (state_code & 0x0f)
                | daemon_bit
                | interactive_bit
                | foreground_bit
                | (ctx.region_start << 8),
        )
    })
}

fn ws_quota(id: usize) -> (usize, usize) {
    let Some(handle) = handle_of(id) else {
        return (ERR_INVALID_ARG, 0);
    };
    let Some(ctx) = crate::lifecycle::ctx(handle) else {
        return (ERR_INVALID_ARG, 0);
    };
    (ERR_SUCCESS, ctx.region_size)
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
            let Some(ws_id) = next_dynamic_slot() else {
                return (ERR_NOSPACE, 0);
            };
            let name = WS_NAMES[ws_id - 2];
            let Ok(handle) = crate::lifecycle::create_interactive(name) else {
                return (ERR_NOSPACE, 0);
            };
            register(ws_id, handle);
            mark_interactive(ws_id);
            (ERR_SUCCESS, ws_id)
        }
        WS_CREATE_COMPUTE => {
            let Some(ws_id) = next_dynamic_slot() else {
                return (ERR_NOSPACE, 0);
            };
            let name = WS_NAMES[ws_id - 2];
            let Ok(handle) = crate::lifecycle::create(
                name,
                WS_REGION_SIZE,
                &raw const guest_w_start,
                &raw const guest_w_end,
            ) else {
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
            register(ws_id, handle);
            crate::mp::kick_secondaries();
            (ERR_SUCCESS, ws_id)
        }
        _ => (ERR_INVALID_ARG, 0),
    }
}

#[cfg(not(target_arch = "riscv64"))]
fn ws_create(mode: usize) -> (usize, usize) {
    if mode != WS_CREATE_INTERACTIVE && mode != WS_CREATE_COMPUTE {
        return (ERR_INVALID_ARG, 0);
    }
    (ERR_NOSPACE, 0)
}

fn ws_destroy(id: usize) -> (usize, usize) {
    match ws_destroy_impl(id) {
        Ok(()) => (ERR_SUCCESS, 0),
        Err(e) => (e, 0),
    }
}

fn ws_destroy_impl(id: usize) -> Result<(), usize> {
    if id == 0 || id >= WS_MAX || id == foreground() {
        return Err(ERR_INVALID_ARG);
    }
    let handle = handle_of(id).ok_or(ERR_INVALID_ARG)?;
    let was_compute = !sched_on_init_hart(id);
    let self_ctx = current_guest_ptr();
    STOP_REQ[id].store(true, Ordering::Release);

    // 若目标动态计算工作区正在副核运行，等待当前微时间片退出并释放所有权。
    for _ in 0..8_000_000 {
        let settled = crate::mp::with_hs_lock(|| unsafe {
            let Some(ctx) = crate::lifecycle::ctx_mut(handle) else {
                return Err(ERR_INVALID_ARG);
            };
            if (ctx as *mut crate::context::GuestContext as usize) == self_ctx {
                return Err(ERR_INVALID_ARG);
            }
            if matches!(ctx.state, GuestState::Running { .. }) {
                Ok(false)
            } else {
                ctx.state = GuestState::Dead;
                Ok(true)
            }
        })?;
        if settled {
            break;
        }
        core::hint::spin_loop();
    }

    crate::mp::with_hs_lock(|| crate::lifecycle::destroy(handle)).map_err(|_| ERR_INVALID_ARG)?;
    release(id);
    if was_compute {
        crate::mp::kick_secondaries();
    } else {
        crate::reprogram_host_timer();
    }
    Ok(())
}

fn ws_restart(id: usize) -> (usize, usize) {
    if id == 0 || id >= WS_MAX {
        return (ERR_INVALID_ARG, 0);
    }
    let mode = if id == 1 || is_interactive(id) {
        WS_CREATE_INTERACTIVE
    } else {
        WS_CREATE_COMPUTE
    };
    if handle_of(id).is_some() {
        if let Err(e) = ws_destroy_impl(id) {
            return (e, 0);
        }
    }
    ws_create(mode)
}

fn ws_grow(id: usize, units: usize) -> (usize, usize) {
    if !(2..WS_MAX).contains(&id) || is_interactive(id) {
        return (ERR_INVALID_ARG, 0);
    }
    let Some(extra) = units.checked_mul(WS_REGION_SIZE).filter(|&e| e > 0) else {
        return (ERR_INVALID_ARG, 0);
    };
    let Some(handle) = handle_of(id) else {
        return (ERR_INVALID_ARG, 0);
    };
    let (start, old_size, root, extra_n) = unsafe {
        match crate::lifecycle::ctx_mut(handle) {
            Some(ctx) => (
                ctx.region_start,
                ctx.region_size,
                ctx.hgatp_root,
                ctx.extra_n as usize,
            ),
            None => return (ERR_INVALID_ARG, 0),
        }
    };
    let mid = root + crate::alloc::PT_GROUP_MID_OFF;
    if extra_n == 0 {
        if let Ok(new_size) = crate::alloc::region_grow(start, extra) {
            unsafe {
                crate::mmu::extend_identity_map(root, mid, start + old_size, extra);
                crate::mmu::hfence_gvma();
                if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
                    ctx.region_size = new_size;
                    ctx.prefix_size = new_size;
                }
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
            Ok((hpa, _)) => *slot_hpa = hpa,
            Err(_) => {
                for prev in got.iter().take(n) {
                    let _ = crate::alloc::region_free(*prev, WS_REGION_SIZE);
                }
                return (ERR_NOSPACE, 0);
            }
        }
    }
    unsafe {
        if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
            let mut gpa = start + ctx.region_size;
            for hpa in got.iter().take(units_n) {
                crate::mmu::map_frame(root, mid, gpa, *hpa);
                let slot = ctx.extra_n as usize;
                ctx.extra_hpa[slot] = *hpa;
                ctx.extra_n = ctx.extra_n.saturating_add(1);
                gpa += WS_REGION_SIZE;
            }
            ctx.region_size += extra;
            crate::mmu::hfence_gvma();
        }
    }
    (ERR_SUCCESS, old_size + extra)
}

fn ws_shrink(id: usize, units: usize) -> (usize, usize) {
    if !(2..WS_MAX).contains(&id) || is_interactive(id) {
        return (ERR_INVALID_ARG, 0);
    }
    let Some(extra) = units.checked_mul(WS_REGION_SIZE).filter(|&e| e > 0) else {
        return (ERR_INVALID_ARG, 0);
    };
    let Some(handle) = handle_of(id) else {
        return (ERR_INVALID_ARG, 0);
    };
    let (start, old_size, root, extra_n) = unsafe {
        match crate::lifecycle::ctx_mut(handle) {
            Some(ctx) => (
                ctx.region_start,
                ctx.region_size,
                ctx.hgatp_root,
                ctx.extra_n as usize,
            ),
            None => return (ERR_INVALID_ARG, 0),
        }
    };
    if extra >= old_size || old_size - extra < WS_REGION_SIZE {
        return (ERR_INVALID_ARG, 0);
    }
    let mid = root + crate::alloc::PT_GROUP_MID_OFF;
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
    unsafe {
        if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
            while remain >= WS_REGION_SIZE && ctx.extra_n > 0 {
                let i = ctx.extra_n as usize - 1;
                let hpa = ctx.extra_hpa[i];
                let gpa = start + ctx.prefix_size + i * WS_REGION_SIZE;
                crate::mmu::unmap_frame(mid, gpa);
                let _ = crate::alloc::region_free(hpa, WS_REGION_SIZE);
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
        if let Some(ctx) = crate::lifecycle::ctx_mut(handle) {
            ctx.region_size = old_size - extra;
        }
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
        for i in 0..WS_MAX {
            handles[i] = ws[i].handle;
            gens[i] = ws[i].generation;
        }
        (handles, gens, *INTERACTIVE.0.get(), foreground())
    }
}

#[cfg(test)]
pub(crate) fn test_restore_state(
    handles: [usize; WS_MAX],
    gens: [u32; WS_MAX],
    interactive: [bool; WS_MAX],
    fg: usize,
) {
    unsafe {
        let ws = &mut *WS.0.get();
        for i in 0..WS_MAX {
            ws[i].handle = handles[i];
            ws[i].generation = gens[i];
            STOP_REQ[i].store(false, Ordering::Release);
            EXEC_SLICES[i].store(0, Ordering::Relaxed);
            LAST_HART[i].store(0, Ordering::Relaxed);
        }
        *INTERACTIVE.0.get() = interactive;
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

    struct RestoreWs([WsSlot; WS_MAX]);
    impl Drop for RestoreWs {
        fn drop(&mut self) {
            unsafe { *WS.0.get() = self.0 };
        }
    }

    #[test]
    fn dynamic_slot_selection_ignores_reserved_occupancy_and_skips_retirement() {
        with_test_lock(|| {
            let original = unsafe { *WS.0.get() };
            let _restore = RestoreWs(original);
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
}
