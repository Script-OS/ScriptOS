//! SM S1 调度决策点（ARCHITECTURE §2.9 R2 / D61 / 饥饿 watchdog）。
//!
//! # pick_next 契约（hart 中立）
//! - 输入 = [`QueueSnapshot`]：本 hart 视角队列的**值语义**副本，不引用
//!   `workspace::snapshot()` 的全局迭代器或任何活引用。
//! - [`pick_next`] 只读快照 + `current` 句柄；策略代码多 hart 下零改动。
//! - 默认 [`pick_next_rr`]：从 `current` 在快照中的下一位置环形扫描，取第一个
//!   runnable（`Ready` 或 `Running { .. }`，且未 idle-disarm）。语义逐字等价
//!   原 `next_runnable`：
//!   - 两 guest 齐活 → 互转（F2 相位 / VERIFY kernel+B2）；
//!   - `{kernel, B2, W2}` 三者齐活 → kernel → B2 → W2 → kernel；
//!   - 单 guest 可运行 → `None`（停在当前，含 VERIFY SRST 相位 B 独占）。
//! - VERIFY 恒选 RR。S1 的 NORMAL 亦 RR（S4 才加前台优先）。
//! - 返回非法句柄 / Dead/Done → `[hivebase] pick_next: invalid handle … fallback RR`。
//!
//! # 状态机不变量（D61）
//! 每个 guest 恰在 {某 hart 的 `Running`, Ready 集, Dead/Done} 之一。
//! 切换（K210 `run_current_thread_later`）：执行 hart 先把 current 放回 Ready，
//! 再 `pick_next`，再把 next 标 `Running { hart }`。S1 hart id 恒 0。
//!
//! # 饥饿 watchdog
//! 每决策点：被选中清零，其余 Ready +1；≥ [`STARVE_THRESHOLD`] →
//! `[hivebase] starve: guest <name> skipped N` + 强制调度一次。
//! 不 halt、不静默。
//!
//! # idle disarm（HS 钩子）
//! [`idle_disarm`] / [`idle_rearm`] + `GuestContext.idle`。既有 VERIFY/NORMAL
//! guest 不调用 → 行为零变化。S2 再接 UART RX 唤醒（D60）；不改 sos-kernel。

use crate::console::{putdec, putstr};
use crate::context::GuestState;
use crate::lifecycle;
use crate::workspace;

/// 快照容量 = ws 表宽（occupied 序列，不含空槽）。
const SNAP_CAP: usize = workspace::WS_MAX;

/// S1 单 hart：执行 hart id 恒 0。S2 改为 per-hart 读。
pub const THIS_HART: u8 = 0;

/// 连续未被选中的轮转点上限。
///
/// Ceiling：公平 RR 下 skip ≤ `MAX_GUESTS - 1` = 7；VERIFY 现路径 2–3 guest
/// 时 skip ≤ 2。64 ≈ 8 倍全表轮转，远高于公平 RR，VERIFY 不误触发。
pub const STARVE_THRESHOLD: u32 = 64;

/// 本 hart 视角队列条目（值语义）。
#[derive(Clone, Copy)]
pub struct QueueEntry {
    pub handle: usize,
    /// Ready | Running{..} 且未 idle-disarm。
    pub runnable: bool,
}

/// 本 hart 视角可运行/在册 guest 句柄序列（值语义，R2）。
///
/// 含 occupied 槽（ws-id 序），含 Dead/Done（`runnable=false`）——current
/// 刚终止时仍要能从「下一位置」环形扫到下一个 live guest，与原
/// `next_runnable` 对 `workspace::snapshot()` 的扫描等价。空槽已省略
/// （原循环对 `usize::MAX` 一律 skip）。
#[derive(Clone, Copy)]
pub struct QueueSnapshot {
    entries: [QueueEntry; SNAP_CAP],
    len: usize,
}

impl QueueSnapshot {
    /// 从 ws 表拷贝值快照。这是本决策点唯一读全局表的地方。
    pub fn capture() -> Self {
        let raw = workspace::snapshot();
        let mut entries = [QueueEntry { handle: usize::MAX, runnable: false }; SNAP_CAP];
        let mut len = 0;
        for h in raw {
            if h == usize::MAX {
                continue;
            }
            let runnable = match lifecycle::ctx(h) {
                Some(c) => c.state.is_live() && !c.idle,
                None => false,
            };
            entries[len] = QueueEntry { handle: h, runnable };
            len += 1;
        }
        QueueSnapshot { entries, len }
    }
}

/// 策略入口（hart 中立）。S1 / VERIFY 恒 RR。
pub fn pick_next(snap: &QueueSnapshot, current: usize) -> Option<usize> {
    pick_next_rr(snap, current)
}

/// 默认 RR：从 current 的下一位置环形扫描，取第一个 runnable。
///
/// 与原 `next_runnable` 逐字等价（跳过 current、跳过非 runnable、单 guest → None）。
pub fn pick_next_rr(snap: &QueueSnapshot, current: usize) -> Option<usize> {
    if snap.len == 0 {
        return None;
    }
    let start = match (0..snap.len).find(|&i| snap.entries[i].handle == current) {
        Some(i) => i,
        None => return None,
    };
    for off in 1..=snap.len {
        let e = snap.entries[(start + off) % snap.len];
        if e.handle == current {
            continue;
        }
        if e.runnable {
            return Some(e.handle);
        }
    }
    None
}

/// 负向测试一次性注入（生产恒 None）。R1 (c) hart0 独占。
static mut PICK_NEXT_INJECT: Option<usize> = None;

/// 注入下一次 `pick_next` 的返回值（非法句柄负向测试）。生产路径不调用。
#[allow(dead_code)]
pub unsafe fn inject_pick_next(handle: usize) {
    PICK_NEXT_INJECT = Some(handle);
}

fn take_inject() -> Option<usize> {
    // SAFETY：R1 (c) hart0 独占；S1 无并发写者。
    unsafe {
        let v = PICK_NEXT_INJECT;
        PICK_NEXT_INJECT = None;
        v
    }
}

fn is_valid_pick(h: usize) -> bool {
    if h == usize::MAX {
        return false;
    }
    match lifecycle::ctx(h) {
        Some(c) => c.state.is_live() && !c.idle,
        None => false,
    }
}

/// `pick_next` + 非法/死 guest 回退 RR。
fn decide_next(snap: &QueueSnapshot, current: usize) -> Option<usize> {
    let raw = match take_inject() {
        Some(h) => Some(h),
        None => pick_next(snap, current),
    };
    match raw {
        Some(h) if is_valid_pick(h) => Some(h),
        Some(h) => {
            putstr("[hivebase] pick_next: invalid handle ");
            putdec(h);
            putstr(" fallback RR\n");
            pick_next_rr(snap, current).filter(|&n| is_valid_pick(n))
        }
        None => None,
    }
}

/// 饥饿计数 + 超限强制调度。`picked` 为策略结果；`current` 在 `None` 且仍
/// live 时视为「留下继续跑」的选中者。
fn apply_starve(picked: Option<usize>, current: usize) -> Option<usize> {
    let selected = match picked {
        Some(h) => Some(h),
        None => match lifecycle::ctx(current) {
            Some(c) if c.state.is_live() && !c.idle => Some(current),
            _ => None,
        },
    };

    let mut force: Option<(usize, u32)> = None;
    let raw = workspace::snapshot();
    for h in raw {
        if h == usize::MAX {
            continue;
        }
        if let Some(c) = unsafe { lifecycle::ctx_mut(h) } {
            if Some(h) == selected {
                c.starve_skip = 0;
                continue;
            }
            if matches!(c.state, GuestState::Ready) {
                c.starve_skip = c.starve_skip.saturating_add(1);
                if c.starve_skip >= STARVE_THRESHOLD && force.is_none() {
                    force = Some((h, c.starve_skip));
                }
            }
        }
    }

    if let Some((h, n)) = force {
        let name = lifecycle::ctx(h).map(|c| c.name_str()).unwrap_or("?");
        putstr("[hivebase] starve: guest ");
        putstr(name);
        putstr(" skipped ");
        putdec(n as usize);
        putstr("\n");
        if let Some(c) = unsafe { lifecycle::ctx_mut(h) } {
            c.starve_skip = 0;
        }
        return Some(h);
    }
    picked
}

/// 若 current 在本 hart 上 Running，放回 Ready（K210 run_current_thread_later）。
pub fn park_ready(handle: usize) {
    if let Some(c) = unsafe { lifecycle::ctx_mut(handle) } {
        if matches!(c.state, GuestState::Running { .. }) {
            c.state = GuestState::Ready;
        }
    }
}

/// 标 Running{hart}。S1 `hart` 恒 [`THIS_HART`]。
pub fn mark_running(handle: usize, hart: u8) {
    if let Some(c) = unsafe { lifecycle::ctx_mut(handle) } {
        c.state = GuestState::Running { hart };
        c.starve_skip = 0;
    }
}

/// 一轮决策：park current → 拍快照 → pick_next → 校验/回退 → watchdog → mark。
///
/// `Some(h)` = 切到 h（已标 Running）；`None` = 停在 current（若 current 仍
/// live 则重新标 Running，与原 `next_runnable` 返回 None 的「不换人」一致）。
pub fn rotate_to_next(current: usize) -> Option<usize> {
    park_ready(current);
    let snap = QueueSnapshot::capture();
    let picked = decide_next(&snap, current);
    let chosen = apply_starve(picked, current);
    match chosen {
        Some(h) => {
            mark_running(h, THIS_HART);
            Some(h)
        }
        None => {
            if let Some(c) = lifecycle::ctx(current) {
                if c.state.is_live() && !c.idle {
                    mark_running(current, THIS_HART);
                }
            }
            None
        }
    }
}

/// guest 自我报告空闲：deadline=MAX，不入 runnable 集。既有 guest 不调用。
#[allow(dead_code)]
pub fn idle_disarm(ctx: &mut crate::context::GuestContext) {
    ctx.timer_deadline = u64::MAX;
    ctx.idle = true;
}

/// 撤销 idle-disarm（S2 UART RX 唤醒用）。既有 guest 不调用。
#[allow(dead_code)]
pub fn idle_rearm(ctx: &mut crate::context::GuestContext) {
    ctx.idle = false;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(handles: &[usize], run: &[bool]) -> QueueSnapshot {
        let mut entries = [QueueEntry { handle: usize::MAX, runnable: false }; SNAP_CAP];
        let len = handles.len();
        for i in 0..len {
            entries[i] = QueueEntry { handle: handles[i], runnable: run[i] };
        }
        QueueSnapshot { entries, len }
    }

    #[test]
    fn rr_two_live_alternates() {
        let s = snap(&[0, 1], &[true, true]);
        assert_eq!(pick_next_rr(&s, 0), Some(1));
        assert_eq!(pick_next_rr(&s, 1), Some(0));
    }

    #[test]
    fn rr_three_live_kernel_b2_w2() {
        let s = snap(&[0, 1, 2], &[true, true, true]);
        assert_eq!(pick_next_rr(&s, 0), Some(1));
        assert_eq!(pick_next_rr(&s, 1), Some(2));
        assert_eq!(pick_next_rr(&s, 2), Some(0));
    }

    #[test]
    fn rr_dead_b2_skipped() {
        let s = snap(&[0, 1, 2], &[true, false, true]);
        assert_eq!(pick_next_rr(&s, 0), Some(2));
        assert_eq!(pick_next_rr(&s, 2), Some(0));
    }

    #[test]
    fn rr_single_returns_none() {
        let s = snap(&[0], &[true]);
        assert_eq!(pick_next_rr(&s, 0), None);
    }

    #[test]
    fn rr_current_dead_still_advances() {
        let s = snap(&[0, 1], &[false, true]);
        assert_eq!(pick_next_rr(&s, 0), Some(1));
    }
}
