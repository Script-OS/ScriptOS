//! 对称无绑定 SMP 注意力加权 `vtime` 调度器（受 `scx_rust_scheduler` / `scx_rustland` 启发）。
//!
//! 核心机制：
//! - **全核对称无绑定**：所有在线 hart（`0..MAX_HARTS`）共用同一全局 `HS_LOCK` 认领/归还队列，
//!   交互式工作区与计算工作区均可在任意空闲 hart 上并行执行与跨核迁移；
//! - **注意力加权 `vtime`**：前台人类聚焦工作区享有 `>= WEIGHT_FOREGROUND`（400，4× 基线）权重，
//!   后台交互工作区默认 100（短脉冲自愿让出时获平滑响应加权），计算工作区默认 50；
//!   每次执行按 `delta_vtime = exec_ticks * WEIGHT_DEFAULT / eff_weight` 推进，天然杜绝饥饿；
//! - **防囤积滞后钳制 & 切屏瞬时聚焦**：休眠/解冻工作区 `vtime` 钳制在 `global_min_vtime - SLICE_MAX_TICKS` 以上；
//!   `ws switch` 立即将新前台拉至 `global_min_vtime - SLICE_MIN_TICKS`，实现零延迟人机聚焦；
//! - **竞争自适应时间片**：`slice = max(SLICE_MAX_TICKS / (nr_waiting + 1), SLICE_MIN_TICKS)`；
//! - **缓存亲和 + 跨核 TLB 一致性**：`vtime` 接近时优先前台与 `last_hart == hart_id`，否则立即工作窃取，
//!   并在跨核迁移或同核切换工作区时向调用方要求执行 `hfence.gvma + hfence.vvma`。

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicUsize, Ordering};

use crate::context::{GuestContext, GuestState, MAX_HARTS};
use crate::lifecycle;
use crate::workspace::{self, WS_MAX};

pub const WEIGHT_MIN: u32 = 1;
pub const WEIGHT_MAX: u32 = 10_000;
pub const WEIGHT_DEFAULT: u32 = 100;
pub const WEIGHT_FOREGROUND: u32 = 400;
pub const WEIGHT_COMPUTE: u32 = 50;

/// 单核无竞争时的最大时间片（50 ms @ 10 MHz）。
pub const SLICE_MAX_TICKS: u64 = 500_000;
/// 高竞争下限时间片（5 ms @ 10 MHz）。
pub const SLICE_MIN_TICKS: u64 = 50_000;
/// `vtime` 近似平局窗口（用于前台优先与缓存亲和决胜，1.25 ms）。
pub const AFFINITY_TOLERANCE: u64 = SLICE_MIN_TICKS / 4;

/// 每个宿主 hart 当前持有的 Workspace ID（`usize::MAX` 表示空闲或未持载 Guest）。
static CURRENT_WS: [AtomicUsize; MAX_HARTS] = [const { AtomicUsize::new(usize::MAX) }; MAX_HARTS];

#[derive(Clone, Copy)]
struct SchedState {
    global_min_vtime: u64,
    prev_ws_on_hart: [usize; MAX_HARTS],
}

impl SchedState {
    const fn new() -> Self {
        Self {
            global_min_vtime: 0,
            prev_ws_on_hart: [usize::MAX; MAX_HARTS],
        }
    }
}

struct SchedStateCell(UnsafeCell<SchedState>);
// SAFETY：所有对 `SCHED_STATE` 的读写均在 `crate::mp::HS_LOCK` 保护下执行。
unsafe impl Sync for SchedStateCell {}

static SCHED_STATE: SchedStateCell = SchedStateCell(UnsafeCell::new(SchedState::new()));

/// 调度认领结果：立即在当前 hart 执行某个 Guest，或进入失醒免疫 HS `wfi` 休眠。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClaimResult {
    Run {
        ws_id: usize,
        handle: usize,
        slice_ticks: u64,
        nr_waiting: usize,
        next_deferred_deadline: Option<u64>,
        need_tlb_flush: bool,
        idle_harts_to_kick: usize,
    },
    Sleep {
        next_deadline: Option<u64>,
    },
}

/// 计算宿主 hart 进入 Guest 前编程 `stimecmp` 的目标截止时刻：
/// - 无竞争（`nr_waiting == 0`）且 Guest 已显式编程 VS 定时器（`guest_deadline != u64::MAX`）时，
///   不施加 50 ms 人为抢占上限，允许空闲 Guest 在 VS `wfi` 下无滴答深睡至 `guest_deadline`
///   （若有延后计算工作区未来截止时刻更早，则以其为上界）；
/// - 存在就绪竞争者（`nr_waiting > 0`）或 Guest 未设 VS 定时器（如计算工作区 `u64::MAX`）时，
///   严格按 `entry_now + slice_ticks` 施加时间片抢占保护。
#[inline]
pub fn compute_target_timer_deadline(
    entry_now: u64,
    guest_deadline: u64,
    slice_ticks: u64,
    nr_waiting: usize,
    next_deferred_deadline: Option<u64>,
) -> u64 {
    let deferred_cap = next_deferred_deadline.unwrap_or(u64::MAX);
    if nr_waiting == 0 && guest_deadline != u64::MAX {
        guest_deadline.min(deferred_cap)
    } else {
        let slice_end = entry_now.saturating_add(slice_ticks);
        guest_deadline.min(slice_end).min(deferred_cap)
    }
}

/// 计算有效注意力权重：
/// - 前台工作区：`base_weight.max(WEIGHT_FOREGROUND)`（至少 400，4× 默认权重）；
/// - 后台交互式工作区：以 `base_weight`（默认 100）为基线，近期短脉冲自愿让出（`nvcsw > 0` 且平均脉冲 `< SLICE_MAX_TICKS`）
///   给予最高 +25% 平滑响应加权；持续占满 CPU 时自动回落至 `base_weight`；
/// - 后台计算工作区：`base_weight`（默认 50）。
#[inline]
pub fn effective_weight(
    base_weight: u32,
    is_fg: bool,
    interactive: bool,
    nvcsw: u64,
    sum_exec_ticks: u64,
) -> u32 {
    let base = base_weight.clamp(WEIGHT_MIN, WEIGHT_MAX);
    if is_fg {
        base.max(WEIGHT_FOREGROUND)
    } else if interactive {
        let burst_bonus = if nvcsw > 0 {
            let avg_burst = sum_exec_ticks / nvcsw;
            if avg_burst < SLICE_MAX_TICKS {
                let max_bonus = (base / 4).min(50) as u64;
                ((SLICE_MAX_TICKS - avg_burst) * max_bonus / SLICE_MAX_TICKS) as u32
            } else {
                0
            }
        } else {
            0
        };
        base.saturating_add(burst_bonus).min(WEIGHT_MAX)
    } else {
        base
    }
}

/// 竞争自适应时间片（`scx_rust_scheduler` 公式）：`max(SLICE_MAX_TICKS / (nr_waiting + 1), SLICE_MIN_TICKS)`。
#[inline]
pub fn dynamic_slice_ticks(nr_waiting: usize) -> u64 {
    (SLICE_MAX_TICKS / (nr_waiting as u64 + 1)).max(SLICE_MIN_TICKS)
}

/// 无锁读取指定 hart 当前正在运行的 Workspace ID。
#[inline]
pub fn current_ws_on_hart(hart_id: usize) -> Option<usize> {
    if hart_id >= MAX_HARTS {
        return None;
    }
    let ws = CURRENT_WS[hart_id].load(Ordering::Acquire);
    if ws < WS_MAX {
        Some(ws)
    } else {
        None
    }
}

/// 读取全局单调最小虚拟时间 `global_min_vtime`。
pub fn global_min_vtime() -> u64 {
    crate::mp::with_hs_lock(|| unsafe { (*SCHED_STATE.0.get()).global_min_vtime })
}

/// 在已持有 `HS_LOCK` 时读取 `global_min_vtime`。
///
/// # Safety
/// 调用方必须已持有 `crate::mp::HS_LOCK`。
#[inline]
#[allow(dead_code)]
pub(crate) unsafe fn global_min_vtime_locked() -> u64 {
    (*SCHED_STATE.0.get()).global_min_vtime
}

/// 唤醒/解冻时的防囤积 `vtime` 下限钳制：最多保留 1 个最大时间片（`SLICE_MAX_TICKS`）的睡眠信用。
///
/// # Safety
/// 调用方必须已持有 `crate::mp::HS_LOCK`。
#[inline]
pub(crate) unsafe fn on_wakeup_vtime_locked(ctx: &mut GuestContext) {
    let min_v = (*SCHED_STATE.0.get()).global_min_vtime;
    let floor = min_v.saturating_sub(SLICE_MAX_TICKS);
    if ctx.vtime < floor {
        ctx.vtime = floor;
    }
}

/// 切屏至新前台工作区时立即赋予零延迟聚焦优势：`vtime = global_min_vtime - SLICE_MIN_TICKS`。
///
/// # Safety
/// 调用方必须已持有 `crate::mp::HS_LOCK`。
#[inline]
pub(crate) unsafe fn boost_foreground_locked(ctx: &mut GuestContext) {
    let min_v = (*SCHED_STATE.0.get()).global_min_vtime;
    ctx.vtime = min_v.saturating_sub(SLICE_MIN_TICKS);
}

/// 失效所有 hart 上记录为 `ws_id` 的上一运行工作区缓存（用于 `ws_grow` / `ws_shrink` / 销毁复用后强制 TLB 刷新）。
///
/// # Safety
/// 调用方必须已持有 `crate::mp::HS_LOCK`。
#[inline]
pub(crate) unsafe fn invalidate_tlb_for_ws_locked(ws_id: usize) {
    let st = &mut *SCHED_STATE.0.get();
    for slot in &mut st.prev_ws_on_hart {
        if *slot == ws_id {
            *slot = usize::MAX;
        }
    }
}

/// 在已持有 `HS_LOCK` 时计算至多 `max_harts` 个处于空闲态的其他在线 hart 位掩码；
/// 若 `preferred_hart` 正空闲则优先唤醒它（保留缓存亲和、避免惊群）。
///
/// # Safety
/// 调用方必须已持有 `crate::mp::HS_LOCK`。
pub(crate) unsafe fn idle_other_harts_mask_locked(
    self_hart: usize,
    preferred_hart: Option<usize>,
    max_harts: usize,
) -> usize {
    if max_harts == 0 {
        return 0;
    }
    let online = crate::mp::online_mask();
    let self_bit = if self_hart < MAX_HARTS {
        1usize << self_hart
    } else {
        0
    };
    let candidates = online & !self_bit;
    if candidates == 0 {
        return 0;
    }

    let mut mask = 0usize;
    let mut picked = 0usize;

    if let Some(pref) = preferred_hart {
        if pref < MAX_HARTS
            && (candidates & (1usize << pref)) != 0
            && CURRENT_WS[pref].load(Ordering::Acquire) == usize::MAX
        {
            mask |= 1usize << pref;
            picked += 1;
            if picked >= max_harts {
                return mask;
            }
        }
    }

    for h in 0..MAX_HARTS {
        let bit = 1usize << h;
        if (candidates & bit) == 0 || (mask & bit) != 0 {
            continue;
        }
        if CURRENT_WS[h].load(Ordering::Acquire) == usize::MAX {
            mask |= bit;
            picked += 1;
            if picked >= max_harts {
                break;
            }
        }
    }
    mask
}

#[derive(Clone, Copy)]
struct Candidate {
    ws_id: usize,
    handle: usize,
    vtime: u64,
    is_fg: bool,
    is_affine: bool,
    last_hart: u32,
}

const EMPTY_CANDIDATE: Candidate = Candidate {
    ws_id: usize::MAX,
    handle: usize::MAX,
    vtime: u64::MAX,
    is_fg: false,
    is_affine: false,
    last_hart: u32::MAX,
};

#[inline]
fn candidate_better(a: &Candidate, b: &Candidate) -> bool {
    if a.is_fg != b.is_fg {
        return a.is_fg;
    }
    if a.is_affine != b.is_affine {
        return a.is_affine;
    }
    if a.vtime != b.vtime {
        return a.vtime < b.vtime;
    }
    a.ws_id < b.ws_id
}

/// 任意在线 hart 原子认领下一个可运行的 `Ready` Workspace（无核绑定 + 注意力 `vtime` + 缓存亲和决胜 + 工作窃取）：
/// - 计算工作区若未到 `timer_deadline` 且收件箱为空则延后执行并汇总最早未来截止时刻；
/// - 交互式工作区只要未冻结/未空闲即立即可运行；
/// - 返回动态时间片 `slice_ticks`、是否需执行 `hfence.gvma + hfence.vvma` 以及待唤醒空闲核掩码。
pub fn claim_next_guest(hart_id: usize, now: u64) -> ClaimResult {
    if hart_id >= MAX_HARTS {
        return ClaimResult::Sleep {
            next_deadline: None,
        };
    }

    crate::mp::with_hs_lock(|| unsafe {
        let st = &mut *SCHED_STATE.0.get();
        let fg = workspace::foreground();
        let floor = st.global_min_vtime.saturating_sub(SLICE_MAX_TICKS);

        let mut cands = [EMPTY_CANDIDATE; WS_MAX];
        let mut count = 0usize;
        let mut best_vtime = u64::MAX;
        let mut next_deadline: Option<u64> = None;

        for ws_id in 0..WS_MAX {
            if workspace::stop_requested(ws_id) {
                continue;
            }
            let Some(h) = workspace::handle_of_locked(ws_id) else {
                continue;
            };
            let Some(c) = lifecycle::ctx_mut(h) else {
                continue;
            };
            if !matches!(c.state, GuestState::Ready) || c.idle || c.frozen {
                continue;
            }

            let interactive = workspace::is_interactive(ws_id);
            if !interactive {
                let has_mail = crate::channel::has_pending_locked(ws_id);
                let timer_due = c.timer_deadline == u64::MAX || c.timer_deadline <= now;
                if !has_mail && !timer_due {
                    next_deadline = Some(match next_deadline {
                        Some(cur) => cur.min(c.timer_deadline),
                        None => c.timer_deadline,
                    });
                    continue;
                }
            }

            // 防囤积下限钳制：对正常活跃竞争者与前台聚焦 boost（min_v - SLICE_MIN）均无副作用。
            if c.vtime < floor {
                c.vtime = floor;
            }

            let cand = Candidate {
                ws_id,
                handle: h,
                vtime: c.vtime,
                is_fg: ws_id == fg,
                is_affine: c.last_hart == hart_id as u32,
                last_hart: c.last_hart,
            };
            if cand.vtime < best_vtime {
                best_vtime = cand.vtime;
            }
            cands[count] = cand;
            count += 1;
        }

        if count == 0 {
            return ClaimResult::Sleep { next_deadline };
        }

        // 第二遍：在 `[best_vtime, best_vtime + AFFINITY_TOLERANCE]` 窗口内按
        // 前台优先 -> 缓存亲和 -> 最小 vtime -> 最小 ws_id 确定性决胜。
        let window_limit = best_vtime.saturating_add(AFFINITY_TOLERANCE);
        let mut chosen_idx: Option<usize> = None;
        for (i, cand) in cands.iter().enumerate().take(count) {
            if cand.vtime > window_limit {
                continue;
            }
            chosen_idx = match chosen_idx {
                None => Some(i),
                Some(best_i) => {
                    if candidate_better(cand, &cands[best_i]) {
                        Some(i)
                    } else {
                        Some(best_i)
                    }
                }
            };
        }
        let chosen_idx = chosen_idx.expect("at least one candidate has best_vtime");
        let chosen = cands[chosen_idx];
        let nr_waiting = count - 1;
        let slice_ticks = dynamic_slice_ticks(nr_waiting);

        let ctx = lifecycle::ctx_mut(chosen.handle).expect("chosen guest ctx must exist");
        let migrated = ctx.last_hart != u32::MAX && ctx.last_hart != hart_id as u32;
        if migrated {
            ctx.migrations = ctx.migrations.saturating_add(1);
        }
        let switched_ws = st.prev_ws_on_hart[hart_id] != chosen.ws_id;
        let need_tlb_flush = migrated || switched_ws || ctx.last_hart == u32::MAX;

        ctx.state = GuestState::Running {
            hart: hart_id as u8,
        };
        ctx.last_hart = hart_id as u32;
        if !workspace::is_interactive(chosen.ws_id) {
            // 计算工作区使用 SBI_EID_TIME 作协作让出而非 VS 定时器中断，认领时清空旧截止时刻。
            ctx.timer_deadline = u64::MAX;
        }

        st.prev_ws_on_hart[hart_id] = chosen.ws_id;
        CURRENT_WS[hart_id].store(chosen.ws_id, Ordering::Release);
        workspace::record_hart_slice(chosen.ws_id, hart_id);

        // 若仍有其他就绪工作区等待且存在空闲在线 hart，唤醒至多 `nr_waiting` 个空闲 hart 并发窃取。
        let idle_harts_to_kick = if nr_waiting > 0 {
            let mut preferred = None;
            for (i, cand) in cands.iter().enumerate().take(count) {
                if i == chosen_idx {
                    continue;
                }
                if cand.last_hart != u32::MAX && cand.last_hart as usize != hart_id {
                    preferred = Some(cand.last_hart as usize);
                    break;
                }
            }
            idle_other_harts_mask_locked(hart_id, preferred, nr_waiting)
        } else {
            0
        };

        ClaimResult::Run {
            ws_id: chosen.ws_id,
            handle: chosen.handle,
            slice_ticks,
            nr_waiting,
            next_deferred_deadline: next_deadline,
            need_tlb_flush,
            idle_harts_to_kick,
        }
    })
}

/// 归还当前 hart 持有的 Workspace 所有权，结算注意力加权 `vtime`、自愿让出计数与全局 `global_min_vtime`。
pub fn release_guest(
    ws_id: usize,
    handle: usize,
    hart_id: usize,
    exec_ticks: u64,
    voluntary: bool,
) {
    crate::mp::with_hs_lock(|| unsafe {
        if hart_id < MAX_HARTS {
            CURRENT_WS[hart_id].store(usize::MAX, Ordering::Release);
        }

        let fg = workspace::foreground();
        let mut released_live_vtime: Option<u64> = None;

        if let Some(ctx) = lifecycle::ctx_mut(handle) {
            ctx.sum_exec_ticks = ctx.sum_exec_ticks.saturating_add(exec_ticks);
            if voluntary {
                ctx.nvcsw = ctx.nvcsw.saturating_add(1);
            }
            let interactive = workspace::is_interactive(ws_id);
            let eff_w = effective_weight(
                ctx.base_weight,
                ws_id == fg,
                interactive,
                ctx.nvcsw,
                ctx.sum_exec_ticks,
            );
            let delta_vtime =
                exec_ticks.saturating_mul(WEIGHT_DEFAULT as u64) / (eff_w.max(1) as u64);
            ctx.vtime = ctx.vtime.saturating_add(delta_vtime.max(1));

            if ctx.state
                == (GuestState::Running {
                    hart: hart_id as u8,
                })
            {
                if workspace::stop_requested(ws_id) {
                    ctx.state = GuestState::Dead;
                } else {
                    ctx.state = GuestState::Ready;
                    // 若前台串口唤醒或外设硬件中断与 guest 退出竞态到达（IPI 将被下一轮 clear_ssip 吞掉），
                    // 在归还为 Ready 时立即折叠为挂起 VSTIP / VSEIP 与 0 截止时刻，杜绝 lost-wakeup。
                    if !ctx.frozen && !ctx.idle {
                        if workspace::take_fg_wake(ws_id) {
                            ctx.timer_deadline = 0;
                            ctx.saved_hvip |= crate::HVIP_VSTIP_BIT;
                        }
                        if crate::plic::has_pending_ws_irqs(ws_id) {
                            ctx.timer_deadline = 0;
                            ctx.saved_hvip |= crate::HVIP_VSEIP_BIT;
                        }
                    }
                }
            }
            if ctx.state.is_live() && !ctx.frozen && !ctx.idle {
                released_live_vtime = Some(ctx.vtime);
            }
        }

        // 单调推进 `global_min_vtime`：仅统计活跃竞争者（运行中或非休眠就绪工作区），
        // 避免沉睡中的延后计算工作区把全局基准死锁在旧值。
        let mut min_active: Option<u64> = None;
        for id in 0..WS_MAX {
            if workspace::stop_requested(id) {
                continue;
            }
            let Some(h) = workspace::handle_of_locked(id) else {
                continue;
            };
            let Some(c) = lifecycle::ctx(h) else {
                continue;
            };
            if !c.state.is_live() || c.frozen || c.idle {
                continue;
            }
            let active = matches!(c.state, GuestState::Running { .. })
                || workspace::is_interactive(id)
                || c.timer_deadline == u64::MAX
                || crate::channel::has_pending_locked(id);
            if active {
                min_active = Some(match min_active {
                    Some(cur) => cur.min(c.vtime),
                    None => c.vtime,
                });
            }
        }

        let st = &mut *SCHED_STATE.0.get();
        if let Some(m) = min_active.or(released_live_vtime) {
            if m > st.global_min_vtime {
                st.global_min_vtime = m;
            }
        }
    });
}

/// 计算所有存活未冻结 `Ready` 工作区中最早的未来 `timer_deadline`（供空闲 hart `hs_wfi_sleep` 定时唤醒）。
#[allow(dead_code)]
pub fn next_wake_deadline(now: u64) -> Option<u64> {
    crate::mp::with_hs_lock(|| unsafe {
        let mut earliest: Option<u64> = None;
        for ws_id in 0..WS_MAX {
            if workspace::stop_requested(ws_id) {
                continue;
            }
            let Some(h) = workspace::handle_of_locked(ws_id) else {
                continue;
            };
            let Some(c) = lifecycle::ctx(h) else {
                continue;
            };
            if !matches!(c.state, GuestState::Ready) || c.frozen || c.idle {
                continue;
            }
            if c.timer_deadline > now && c.timer_deadline != u64::MAX {
                earliest = Some(match earliest {
                    Some(cur) => cur.min(c.timer_deadline),
                    None => c.timer_deadline,
                });
            }
        }
        earliest
    })
}

/// 线程安全地为所有处于 `Ready`（非冻结、非正在他核运行）且已到期的 Guest 注入 `HVIP_VSTIP`。
pub fn inject_expired_timers(now: u64) {
    crate::mp::with_hs_lock(|| unsafe {
        for ws_id in 0..WS_MAX {
            let Some(h) = workspace::handle_of_locked(ws_id) else {
                continue;
            };
            if let Some(c) = lifecycle::ctx_mut(h) {
                if matches!(c.state, GuestState::Ready) {
                    crate::inject_expired_timer(c, now);
                }
            }
        }
    });
}

/// 在 `HS_LOCK` 保护下设置存活 Workspace 的基础注意力权重（`1..=10_000`）。
pub fn set_weight(ws_id: usize, weight: usize) -> Result<(), shared::Error> {
    if ws_id >= WS_MAX || !(WEIGHT_MIN as usize..=WEIGHT_MAX as usize).contains(&weight) {
        return Err(shared::Error::InvalidArg);
    }
    crate::mp::with_hs_lock(|| unsafe {
        let Some(handle) = workspace::handle_of_locked(ws_id) else {
            return Err(shared::Error::InvalidArg);
        };
        let Some(ctx) = lifecycle::ctx_mut(handle) else {
            return Err(shared::Error::InvalidArg);
        };
        if !ctx.state.is_live() {
            return Err(shared::Error::InvalidArg);
        }
        ctx.base_weight = weight as u32;
        Ok(())
    })
}

/// 在 `HS_LOCK` 保护下只读查询指定 Workspace 的注意力调度器遥测字段：
/// - `0`: `(base_weight & 0xffff) | ((eff_weight & 0xffff) << 16) | ((last_hart & 0xff) << 32)`
/// - `1`: `migrations`
/// - `2`: `nvcsw`
/// - `3`: `sum_exec_ticks`
/// - `4`: `plic::uart_irq_count`（全局 PLIC UART0 RX 硬件中断计数）
pub fn sched_info(ws_id: usize, field: usize) -> Result<usize, shared::Error> {
    if ws_id >= WS_MAX || field > 4 {
        return Err(shared::Error::InvalidArg);
    }
    crate::mp::with_hs_lock(|| unsafe {
        let Some(handle) = workspace::handle_of_locked(ws_id) else {
            return Err(shared::Error::InvalidArg);
        };
        let Some(ctx) = lifecycle::ctx(handle) else {
            return Err(shared::Error::InvalidArg);
        };
        match field {
            0 => {
                let fg = workspace::foreground();
                let interactive = workspace::is_interactive(ws_id);
                let eff = effective_weight(
                    ctx.base_weight,
                    ws_id == fg,
                    interactive,
                    ctx.nvcsw,
                    ctx.sum_exec_ticks,
                );
                let packed = ((ctx.base_weight as usize) & 0xffff)
                    | (((eff as usize) & 0xffff) << 16)
                    | (((ctx.last_hart as usize) & 0xff) << 32);
                Ok(packed)
            }
            1 => Ok(ctx.migrations as usize),
            2 => Ok(ctx.nvcsw as usize),
            3 => Ok(ctx.sum_exec_ticks as usize),
            4 => Ok(crate::plic::uart_irq_count() as usize),
            _ => Err(shared::Error::InvalidArg),
        }
    })
}

#[cfg(test)]
pub(crate) fn test_snapshot_state() -> (u64, [usize; MAX_HARTS], [usize; MAX_HARTS]) {
    crate::mp::with_hs_lock(|| unsafe {
        let st = *SCHED_STATE.0.get();
        let mut cur = [usize::MAX; MAX_HARTS];
        for (h, slot) in cur.iter_mut().enumerate() {
            *slot = CURRENT_WS[h].load(Ordering::Acquire);
        }
        (st.global_min_vtime, st.prev_ws_on_hart, cur)
    })
}

#[cfg(test)]
pub(crate) fn test_restore_state(
    global_min_vtime: u64,
    prev_ws_on_hart: [usize; MAX_HARTS],
    cur_ws: [usize; MAX_HARTS],
) {
    crate::mp::with_hs_lock(|| unsafe {
        let st = &mut *SCHED_STATE.0.get();
        st.global_min_vtime = global_min_vtime;
        st.prev_ws_on_hart = prev_ws_on_hart;
        for (h, &ws) in cur_ws.iter().enumerate() {
            CURRENT_WS[h].store(ws, Ordering::Release);
        }
    });
}

#[cfg(test)]
pub(crate) fn test_reset_all() {
    test_restore_state(0, [usize::MAX; MAX_HARTS], [usize::MAX; MAX_HARTS]);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct SchedTestEnv {
        ws_handles: [usize; workspace::WS_MAX],
        ws_gens: [u32; workspace::WS_MAX],
        ws_interactive: [bool; workspace::WS_MAX],
        ws_fg: usize,
        guests: [(bool, GuestContext); lifecycle::MAX_GUESTS],
        sched_min_vtime: u64,
        sched_prev_ws: [usize; MAX_HARTS],
        sched_cur_ws: [usize; MAX_HARTS],
        online_mask: usize,
    }

    impl SchedTestEnv {
        fn enter() -> Self {
            let (ws_handles, ws_gens, ws_interactive, ws_fg) = workspace::test_snapshot_state();
            let (sched_min_vtime, sched_prev_ws, sched_cur_ws) = test_snapshot_state();
            let online_mask = crate::mp::test_set_online_mask(0b1111);
            let mut guests = [(false, GuestContext::new()); lifecycle::MAX_GUESTS];
            for (h, slot) in guests.iter_mut().enumerate() {
                *slot = lifecycle::test_get_slot(h);
            }
            workspace::test_clear_all();
            test_reset_all();
            for h in 0..lifecycle::MAX_GUESTS {
                lifecycle::test_set_slot(h, false, GuestContext::new());
            }
            Self {
                ws_handles,
                ws_gens,
                ws_interactive,
                ws_fg,
                guests,
                sched_min_vtime,
                sched_prev_ws,
                sched_cur_ws,
                online_mask,
            }
        }

        fn install_guest(
            &self,
            ws_id: usize,
            handle: usize,
            region_start: usize,
            interactive: bool,
        ) {
            let mut ctx = GuestContext::new();
            ctx.handle = handle;
            ctx.state = GuestState::Ready;
            ctx.region_start = region_start;
            ctx.timer_deadline = if interactive { 50_000 } else { u64::MAX };
            ctx.base_weight = if interactive {
                WEIGHT_DEFAULT
            } else {
                WEIGHT_COMPUTE
            };
            ctx.vtime = global_min_vtime();
            lifecycle::test_set_slot(handle, true, ctx);
            workspace::register(ws_id, handle);
            if interactive {
                workspace::mark_interactive(ws_id);
            }
        }
    }

    impl Drop for SchedTestEnv {
        fn drop(&mut self) {
            for (h, (in_use, ctx)) in self.guests.iter().enumerate() {
                lifecycle::test_set_slot(h, *in_use, *ctx);
            }
            workspace::test_restore_state(
                self.ws_handles,
                self.ws_gens,
                self.ws_interactive,
                self.ws_fg,
            );
            test_restore_state(self.sched_min_vtime, self.sched_prev_ws, self.sched_cur_ws);
            let _ = crate::mp::test_set_online_mask(self.online_mask);
        }
    }

    #[test]
    fn unpinned_symmetric_four_hart_claiming_and_parallel_execution() {
        workspace::with_test_lock(|| {
            let env = SchedTestEnv::enter();
            env.install_guest(0, 0, 0x8500_0000, true);
            env.install_guest(1, 1, 0x8700_0000, true);
            env.install_guest(2, 2, 0x8E00_0000, true);
            env.install_guest(3, 3, 0x8400_0000, false);
            workspace::set_foreground(0);

            // All 4 harts (0..4) claim concurrently without any hart pinning!
            // Hart 2 claims first -> foreground ws 0 runs freely on Hart 2!
            let r2 = claim_next_guest(2, 10_000);
            let ClaimResult::Run {
                ws_id: w2,
                handle: h2,
                slice_ticks: s2,
                nr_waiting: nw2,
                next_deferred_deadline: nd2,
                need_tlb_flush: f2,
                idle_harts_to_kick: k2,
            } = r2
            else {
                panic!("hart 2 must claim foreground ws 0");
            };
            assert_eq!((w2, h2), (0, 0));
            assert_eq!(s2, dynamic_slice_ticks(3));
            assert_eq!((nw2, nd2), (3, None));
            assert!(f2);
            assert_eq!(
                compute_target_timer_deadline(10_000, 50_000_000, SLICE_MAX_TICKS, 0, None),
                50_000_000
            );
            assert_eq!(
                compute_target_timer_deadline(10_000, 50_000_000, SLICE_MAX_TICKS, 0, Some(200_000)),
                200_000
            );
            assert_eq!(
                compute_target_timer_deadline(10_000, 50_000_000, 250_000, 1, None),
                260_000
            );
            assert_eq!(
                compute_target_timer_deadline(10_000, u64::MAX, SLICE_MAX_TICKS, 0, None),
                10_000 + SLICE_MAX_TICKS
            );
            // 3 waiting workspaces -> wakes all 3 other idle harts (0, 1, 3) = 0b1011.
            assert_eq!(k2, 0b1011);
            assert_eq!(
                lifecycle::ctx(0).unwrap().state,
                GuestState::Running { hart: 2 }
            );
            assert_eq!(current_ws_on_hart(2), Some(0));

            // Simultaneously Hart 0, Hart 1, Hart 3 claim the remaining interactive & compute workspaces!
            let ClaimResult::Run {
                ws_id: w0,
                handle: h0,
                ..
            } = claim_next_guest(0, 10_000)
            else {
                panic!("hart 0 must claim ws 1");
            };
            let ClaimResult::Run {
                ws_id: w1,
                handle: h1,
                ..
            } = claim_next_guest(1, 10_000)
            else {
                panic!("hart 1 must claim ws 2");
            };
            let ClaimResult::Run {
                ws_id: w3,
                handle: h3,
                slice_ticks: s3,
                idle_harts_to_kick: k3,
                ..
            } = claim_next_guest(3, 10_000)
            else {
                panic!("hart 3 must claim compute ws 3");
            };

            assert_eq!((w0, h0), (1, 1));
            assert_eq!((w1, h1), (2, 2));
            assert_eq!((w3, h3), (3, 3));
            assert_eq!(s3, SLICE_MAX_TICKS); // last ready ws -> nr_waiting == 0
            assert_eq!(k3, 0);

            // All 4 workspaces are simultaneously Running on 4 distinct harts!
            assert_eq!(
                lifecycle::ctx(0).unwrap().state,
                GuestState::Running { hart: 2 }
            );
            assert_eq!(
                lifecycle::ctx(1).unwrap().state,
                GuestState::Running { hart: 0 }
            );
            assert_eq!(
                lifecycle::ctx(2).unwrap().state,
                GuestState::Running { hart: 1 }
            );
            assert_eq!(
                lifecycle::ctx(3).unwrap().state,
                GuestState::Running { hart: 3 }
            );

            // Also verify compute ws 3 can run directly on Hart 0 once released!
            release_guest(w3, h3, 3, 50_000, false);
            release_guest(w0, h0, 0, 50_000, false);
            release_guest(w1, h1, 1, 50_000, false);
            release_guest(w2, h2, 2, 50_000, false);

            // Freeze ws 0..2 so only compute ws 3 is runnable; Hart 0 claims compute ws 3 directly!
            unsafe {
                lifecycle::ctx_mut(0).unwrap().frozen = true;
                lifecycle::ctx_mut(1).unwrap().frozen = true;
                lifecycle::ctx_mut(2).unwrap().frozen = true;
            }
            let ClaimResult::Run {
                ws_id: stolen,
                handle: stolen_h,
                need_tlb_flush,
                ..
            } = claim_next_guest(0, 20_000)
            else {
                panic!("hart 0 must work-steal compute ws 3");
            };
            assert_eq!(stolen, 3);
            assert!(need_tlb_flush);
            assert_eq!(lifecycle::ctx(3).unwrap().migrations, 1);
            assert_eq!(lifecycle::ctx(3).unwrap().last_hart, 0);
            release_guest(stolen, stolen_h, 0, 10_000, false);
        });
    }

    #[test]
    fn cross_hart_migration_tracking_and_tlb_flush_coherence() {
        workspace::with_test_lock(|| {
            let env = SchedTestEnv::enter();
            env.install_guest(0, 0, 0x8500_0000, true);
            workspace::set_foreground(0);

            // 1. First claim on Hart 0: initial entry requires TLB flush, 0 migrations.
            let ClaimResult::Run {
                need_tlb_flush: f1, ..
            } = claim_next_guest(0, 1_000)
            else {
                panic!("expected run");
            };
            assert!(f1);
            assert_eq!(lifecycle::ctx(0).unwrap().last_hart, 0);
            assert_eq!(lifecycle::ctx(0).unwrap().migrations, 0);
            assert_eq!(workspace::compute_stats(0), (1, 0));
            release_guest(0, 0, 0, 20_000, false);

            // 2. Re-claim same ws 0 on same Hart 0: no migration, no redundant TLB flush!
            let ClaimResult::Run {
                need_tlb_flush: f2, ..
            } = claim_next_guest(0, 21_000)
            else {
                panic!("expected run");
            };
            assert!(!f2);
            assert_eq!(lifecycle::ctx(0).unwrap().migrations, 0);
            release_guest(0, 0, 0, 20_000, false);

            // 3. Migrate ws 0 to Hart 1: migrations == 1, need_tlb_flush == true!
            let ClaimResult::Run {
                need_tlb_flush: f3, ..
            } = claim_next_guest(1, 41_000)
            else {
                panic!("expected run");
            };
            assert!(f3);
            assert_eq!(lifecycle::ctx(0).unwrap().last_hart, 1);
            assert_eq!(lifecycle::ctx(0).unwrap().migrations, 1);
            assert_eq!(workspace::compute_stats(0), (3, 1));
            release_guest(0, 0, 1, 20_000, false);

            // 4. A-B-A return to Hart 0: prev_ws_on_hart[0] is still 0, BUT ws 0 ran on Hart 1
            // in between -> MUST flush TLB on Hart 0 AND increment migrations to 2!
            let ClaimResult::Run {
                need_tlb_flush: f4, ..
            } = claim_next_guest(0, 61_000)
            else {
                panic!("expected run");
            };
            assert!(f4);
            assert_eq!(lifecycle::ctx(0).unwrap().last_hart, 0);
            assert_eq!(lifecycle::ctx(0).unwrap().migrations, 2);
            assert_eq!(workspace::compute_stats(0), (4, 0));
            release_guest(0, 0, 0, 20_000, false);
        });
    }

    #[test]
    fn attention_vtime_proportional_shares_fg_daemon_compute_zero_starvation() {
        workspace::with_test_lock(|| {
            let env = SchedTestEnv::enter();
            // ws 0: foreground interactive (eff weight = 400)
            // ws 1: background daemon interactive (eff weight = 100)
            // ws 2: background compute (eff weight = 50)
            env.install_guest(0, 0, 0x8500_0000, true);
            env.install_guest(1, 1, 0x8700_0000, true);
            env.install_guest(2, 2, 0x8400_0000, false);
            workspace::set_foreground(0);
            unsafe {
                lifecycle::ctx_mut(1).unwrap().daemon = true;
            }

            // Simulate 220 sustained CPU-bound slices (100_000 ticks each) on a contended core.
            let mut now = 0u64;
            let mut slices = [0u64; 3];
            for _ in 0..220 {
                let ClaimResult::Run {
                    ws_id,
                    handle,
                    slice_ticks,
                    ..
                } = claim_next_guest(0, now)
                else {
                    panic!("must always find runnable ws");
                };
                // Contention of 3 runnable guests -> nr_waiting == 2 -> slice = 500_000 / 3 = 166_666.
                assert_eq!(slice_ticks, SLICE_MAX_TICKS / 3);
                slices[ws_id] += 1;
                now += 100_000;
                release_guest(ws_id, handle, 0, 100_000, false);
            }

            // Expected shares for weights 400 : 100 : 50 = 8 : 2 : 1 -> out of 220 slices:
            // ws 0 ~ 160, ws 1 ~ 40, ws 2 ~ 20!
            assert!(
                (156..=164).contains(&slices[0]),
                "fg slices={} expected ~160 (4x)",
                slices[0]
            );
            assert!(
                (37..=43).contains(&slices[1]),
                "daemon slices={} expected ~40 (1x)",
                slices[1]
            );
            assert!(
                (18..=22).contains(&slices[2]),
                "compute slices={} expected ~20 (0.5x)",
                slices[2]
            );
            // Zero starvation & accurate sum_exec_ticks accounting.
            assert_eq!(lifecycle::ctx(0).unwrap().sum_exec_ticks, slices[0] * 100_000);
            assert_eq!(lifecycle::ctx(1).unwrap().sum_exec_ticks, slices[1] * 100_000);
            assert_eq!(lifecycle::ctx(2).unwrap().sum_exec_ticks, slices[2] * 100_000);
        });
    }

    #[test]
    fn ws_switch_boosts_foreground_vtime_and_min_vtime_clamps_sleep_hoarding() {
        use shared::{Error, WS_OP_DAEMON, WS_OP_FREEZE, WS_OP_SWITCH, WS_OP_THAW};
        const OK: usize = Error::Success as usize;

        workspace::with_test_lock(|| {
            let env = SchedTestEnv::enter();
            env.install_guest(0, 0, 0x8500_0000, true);
            env.install_guest(1, 1, 0x8700_0000, true);
            env.install_guest(2, 2, 0x8400_0000, false);
            workspace::set_foreground(0);

            // Freeze ws 1 and defer compute ws 2 far into the future.
            assert_eq!(workspace::ws_dispatch(WS_OP_FREEZE as usize, 1, 0), (OK, 0));
            unsafe {
                lifecycle::ctx_mut(2).unwrap().timer_deadline = 999_999_999;
            }

            // Run ws 0 heavily so global_min_vtime advances to 20_000_000 (way past 0).
            for step in 0..40u64 {
                let ClaimResult::Run { ws_id, handle, .. } = claim_next_guest(0, step * 500_000)
                else {
                    panic!("ws 0 must run");
                };
                assert_eq!(ws_id, 0);
                // 2_000_000 ticks at weight 400 -> +500_000 vtime per step -> 20_000_000 total!
                release_guest(ws_id, handle, 0, 2_000_000, false);
            }
            let min_v = global_min_vtime();
            assert_eq!(min_v, 20_000_000);

            // Thaw ws 1 (which slept at vtime = 0): anti-hoarding floor MUST clamp it to min_v - SLICE_MAX_TICKS!
            assert_eq!(workspace::ws_dispatch(WS_OP_THAW as usize, 1, 0), (OK, 0));
            assert_eq!(
                lifecycle::ctx(1).unwrap().vtime,
                min_v - SLICE_MAX_TICKS
            );

            // Even if ws 1 subsequently accumulates a very high vtime (far behind ws 0 in priority),
            // switching foreground to ws 1 MUST immediately boost ws 1 to min_v - SLICE_MIN_TICKS for instant dispatch!
            assert_eq!(workspace::ws_dispatch(WS_OP_DAEMON as usize, 0, 1), (OK, 0));
            unsafe {
                lifecycle::ctx_mut(1).unwrap().vtime = min_v + 5_000_000;
            }
            assert_eq!(workspace::ws_dispatch(WS_OP_SWITCH as usize, 1, 0), (OK, 0));
            assert_eq!(workspace::foreground(), 1);
            assert_eq!(lifecycle::ctx(1).unwrap().vtime, min_v - SLICE_MIN_TICKS);

            // Next claim MUST pick the newly focused foreground ws 1 immediately!
            let ClaimResult::Run { ws_id, handle, .. } = claim_next_guest(0, 30_000_000) else {
                panic!("newly focused ws 1 must be claimed immediately");
            };
            assert_eq!(ws_id, 1);
            release_guest(ws_id, handle, 0, 50_000, true);
            assert_eq!(lifecycle::ctx(1).unwrap().nvcsw, 1);
        });
    }

    #[test]
    fn dynamic_slice_tightens_under_contention_and_stays_max_alone() {
        assert_eq!(dynamic_slice_ticks(0), SLICE_MAX_TICKS);
        assert_eq!(dynamic_slice_ticks(1), 250_000);
        assert_eq!(dynamic_slice_ticks(2), 166_666);
        assert_eq!(dynamic_slice_ticks(3), 125_000);
        assert_eq!(dynamic_slice_ticks(9), SLICE_MIN_TICKS);
        assert_eq!(dynamic_slice_ticks(100), SLICE_MIN_TICKS);

        workspace::with_test_lock(|| {
            let env = SchedTestEnv::enter();
            env.install_guest(0, 0, 0x8500_0000, true);
            workspace::set_foreground(0);

            // Alone: full SLICE_MAX_TICKS (50 ms).
            let ClaimResult::Run {
                slice_ticks,
                idle_harts_to_kick,
                ..
            } = claim_next_guest(0, 0)
            else {
                panic!("ws 0 must run");
            };
            assert_eq!(slice_ticks, SLICE_MAX_TICKS);
            assert_eq!(idle_harts_to_kick, 0);
            release_guest(0, 0, 0, 10_000, false);

            // Add 2 more runnable workspaces -> 3 total (nr_waiting = 2) -> slice tightens to 166_666.
            env.install_guest(1, 1, 0x8700_0000, true);
            env.install_guest(2, 2, 0x8400_0000, false);
            let ClaimResult::Run {
                ws_id,
                handle,
                slice_ticks: s2,
                idle_harts_to_kick: k2,
                ..
            } = claim_next_guest(0, 10_000)
            else {
                panic!("ws 0 must run");
            };
            assert_eq!(s2, 166_666);
            // 2 waiting workspaces -> wakes exactly 2 idle harts (not all 3!).
            assert_eq!(k2.count_ones(), 2);
            release_guest(ws_id, handle, 0, 10_000, false);
        });
    }

    #[test]
    fn frozen_workspace_w4_zero_slices_across_all_four_harts() {
        use shared::{Error, WS_OP_FREEZE};
        const OK: usize = Error::Success as usize;

        workspace::with_test_lock(|| {
            let env = SchedTestEnv::enter();
            env.install_guest(0, 0, 0x8500_0000, true);
            env.install_guest(1, 1, 0x8700_0000, true);
            env.install_guest(2, 2, 0x8400_0000, false);
            workspace::set_foreground(0);

            assert_eq!(workspace::ws_dispatch(WS_OP_FREEZE as usize, 1, 0), (OK, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_FREEZE as usize, 2, 0), (OK, 0));

            // Even with vtime = 0, expired deadlines, and queued mail, frozen ws 1 & ws 2 MUST get 0 slices on all 4 harts!
            assert_eq!(
                crate::channel::chan_send(0, 2 | (4 << 16) | (1 << 24), 0x3132_3334, true).0,
                OK
            );
            unsafe {
                lifecycle::ctx_mut(1).unwrap().vtime = 0;
                lifecycle::ctx_mut(1).unwrap().timer_deadline = 1;
                lifecycle::ctx_mut(2).unwrap().vtime = 0;
                lifecycle::ctx_mut(2).unwrap().timer_deadline = 1;
            }

            // Hart 0 claims ws 0; Harts 1, 2, 3 must all see Sleep(None) and NEVER claim ws 1 or ws 2!
            let ClaimResult::Run { ws_id, handle, .. } = claim_next_guest(0, 100_000) else {
                panic!("ws 0 must run");
            };
            assert_eq!(ws_id, 0);
            for hart in 1..MAX_HARTS {
                assert_eq!(
                    claim_next_guest(hart, 100_000),
                    ClaimResult::Sleep {
                        next_deadline: None
                    }
                );
            }
            assert_eq!(next_wake_deadline(0), None);
            assert_eq!(workspace::compute_stats(1).0, 0);
            assert_eq!(workspace::compute_stats(2).0, 0);
            release_guest(ws_id, handle, 0, 100_000, false);
            crate::channel::reset_ws(2);
        });
    }

    #[test]
    fn switch_freezes_non_daemon_preserves_daemon_and_thaws_incoming() {
        use shared::{
            Error, WS_OP_DAEMON, WS_OP_FREEZE, WS_OP_STATUS, WS_OP_SWITCH, WS_OP_THAW,
            WS_STATE_FROZEN, WS_STATE_RUNNING, WS_STATUS_FLAG_DAEMON,
        };
        const OK: usize = Error::Success as usize;
        const INV: usize = Error::InvalidArg as usize;

        workspace::with_test_lock(|| {
            let env = SchedTestEnv::enter();
            env.install_guest(0, 0, 0x8500_0000, true);
            env.install_guest(1, 1, 0x8700_0000, true);
            workspace::set_foreground(0);

            // Foreground workspace cannot be frozen.
            assert_eq!(workspace::ws_dispatch(WS_OP_FREEZE as usize, 0, 0), (INV, 0));

            // Switch 0 -> 1: non-daemon ws 0 auto-freezes, ws 1 stays running.
            assert_eq!(workspace::ws_dispatch(WS_OP_SWITCH as usize, 1, 0), (OK, 0));
            assert_eq!(workspace::foreground(), 1);
            assert!(lifecycle::ctx(0).unwrap().frozen);
            assert!(!lifecycle::ctx(1).unwrap().frozen);

            let (e0, s0) = workspace::ws_dispatch(WS_OP_STATUS as usize, 0, 0);
            assert_eq!(e0, OK);
            assert_eq!((s0 & 0x0f) as u32, WS_STATE_FROZEN);
            assert_eq!(s0 & WS_STATUS_FLAG_DAEMON, 0);
            assert_eq!(s0 >> 8, 0x8500_0000);

            // Mark ws 1 as daemon, then switch 1 -> 0: ws 0 auto-thaws, ws 1 stays unfrozen & schedulable.
            assert_eq!(workspace::ws_dispatch(WS_OP_DAEMON as usize, 1, 1), (OK, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_SWITCH as usize, 0, 0), (OK, 0));
            assert_eq!(workspace::foreground(), 0);
            assert!(!lifecycle::ctx(0).unwrap().frozen);
            assert!(!lifecycle::ctx(1).unwrap().frozen);
            assert!(lifecycle::ctx(1).unwrap().daemon);

            let (e1, s1) = workspace::ws_dispatch(WS_OP_STATUS as usize, 1, 0);
            assert_eq!(e1, OK);
            assert_eq!((s1 & 0x0f) as u32, WS_STATE_RUNNING);
            assert_ne!(s1 & WS_STATUS_FLAG_DAEMON, 0);
            assert_eq!(s1 >> 8, 0x8700_0000);

            // Hart 0 claims ws 0 AND Hart 1 simultaneously claims daemon ws 1!
            let ClaimResult::Run { ws_id: w0, .. } = claim_next_guest(0, 10_000) else {
                panic!("hart 0 must claim ws 0");
            };
            let ClaimResult::Run { ws_id: w1, .. } = claim_next_guest(1, 10_000) else {
                panic!("hart 1 must claim daemon ws 1");
            };
            assert_eq!((w0, w1), (0, 1));
            release_guest(0, 0, 0, 10_000, false);
            release_guest(1, 1, 1, 10_000, false);

            // Disable daemon on ws 1, explicitly freeze it (idempotent), then re-enable daemon -> immediate thaw.
            assert_eq!(workspace::ws_dispatch(WS_OP_DAEMON as usize, 1, 0), (OK, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_FREEZE as usize, 1, 0), (OK, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_FREEZE as usize, 1, 0), (OK, 0));
            assert!(lifecycle::ctx(1).unwrap().frozen);

            let ClaimResult::Run { ws_id: w0b, .. } = claim_next_guest(0, 20_000) else {
                panic!("hart 0 must claim ws 0");
            };
            assert_eq!(w0b, 0);
            assert_eq!(
                claim_next_guest(1, 20_000),
                ClaimResult::Sleep {
                    next_deadline: None
                }
            );
            release_guest(0, 0, 0, 10_000, false);

            assert_eq!(workspace::ws_dispatch(WS_OP_DAEMON as usize, 1, 1), (OK, 0));
            assert!(!lifecycle::ctx(1).unwrap().frozen);
            assert!(lifecycle::ctx(1).unwrap().daemon);

            // Idempotent thaw + invalid arguments.
            assert_eq!(workspace::ws_dispatch(WS_OP_THAW as usize, 1, 0), (OK, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_DAEMON as usize, 1, 2), (INV, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_FREEZE as usize, 7, 0), (INV, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_THAW as usize, 7, 0), (INV, 0));
        });
    }

    #[test]
    fn compute_guest_claim_skips_frozen_and_resumes_on_thaw() {
        use shared::{Error, WS_OP_FREEZE, WS_OP_THAW};
        const OK: usize = Error::Success as usize;

        workspace::with_test_lock(|| {
            let env = SchedTestEnv::enter();
            env.install_guest(0, 0, 0x8500_0000, true);
            env.install_guest(2, 2, 0x8400_0000, false);
            workspace::set_foreground(0);

            // Occupy ws 0 on Hart 0 so Hart 1 only considers ws 2.
            let ClaimResult::Run { ws_id: w0, .. } = claim_next_guest(0, 1_000) else {
                panic!("ws 0 must run");
            };
            assert_eq!(w0, 0);

            assert_eq!(workspace::ws_dispatch(WS_OP_FREEZE as usize, 2, 0), (OK, 0));
            assert_eq!(
                claim_next_guest(1, 100_000),
                ClaimResult::Sleep {
                    next_deadline: None
                }
            );
            assert_eq!(workspace::compute_stats(2).0, 0);

            // Even with a queued inbound frame, a frozen compute guest must never be claimed or contribute a timer deadline.
            assert_eq!(
                crate::channel::chan_send(0, 2 | (4 << 16) | (1 << 24), 0x3132_3334, true).0,
                OK
            );
            assert_eq!(
                claim_next_guest(1, 100_000),
                ClaimResult::Sleep {
                    next_deadline: None
                }
            );
            assert_eq!(workspace::compute_stats(2).0, 0);

            assert_eq!(workspace::ws_dispatch(WS_OP_THAW as usize, 2, 0), (OK, 0));
            let ClaimResult::Run {
                ws_id: w2,
                handle: h2,
                ..
            } = claim_next_guest(1, 1_000)
            else {
                panic!("thawed ws 2 must be claimed");
            };
            assert_eq!((w2, h2), (2, 2));
            assert_eq!(workspace::compute_stats(2), (1, 1));
            release_guest(2, 2, 1, 10_000, false);
            assert_eq!(lifecycle::ctx(2).unwrap().state, GuestState::Ready);
            release_guest(0, 0, 0, 10_000, false);
            crate::channel::reset_ws(2);
        });
    }

    #[test]
    fn compute_guest_defers_until_timer_deadline_or_inbound_mail() {
        use shared::Error;
        const OK: usize = Error::Success as usize;

        workspace::with_test_lock(|| {
            let env = SchedTestEnv::enter();
            env.install_guest(0, 0, 0x8500_0000, true);
            env.install_guest(2, 2, 0x8400_0000, false);
            env.install_guest(3, 3, 0x8420_0000, false);
            workspace::set_foreground(0);

            // Hart 0 occupies interactive ws 0.
            let ClaimResult::Run { ws_id: w0, .. } = claim_next_guest(0, 50_000) else {
                panic!("ws 0 must run");
            };
            assert_eq!(w0, 0);

            unsafe {
                lifecycle::ctx_mut(2).unwrap().timer_deadline = 200_000;
                lifecycle::ctx_mut(3).unwrap().timer_deadline = 120_000;
            }

            // Both compute guests deferred across ALL idle harts: sleep until earliest deadline (120_000).
            for hart in 1..MAX_HARTS {
                assert_eq!(
                    claim_next_guest(hart, 50_000),
                    ClaimResult::Sleep {
                        next_deadline: Some(120_000)
                    }
                );
            }
            assert_eq!(next_wake_deadline(50_000), Some(120_000));
            assert_eq!(workspace::compute_stats(2).0, 0);
            assert_eq!(workspace::compute_stats(3).0, 0);

            // Inbound mail to ws 2 immediately overrides future timer_deadline on any hart (e.g. Hart 3).
            assert_eq!(
                crate::channel::chan_send(0, 2 | (4 << 16) | (1 << 24), 0x3536_3738, true).0,
                OK
            );
            let ClaimResult::Run {
                ws_id: w2,
                handle: h2,
                ..
            } = claim_next_guest(3, 50_000)
            else {
                panic!("ws 2 with mail must run immediately");
            };
            assert_eq!((w2, h2), (2, 2));
            assert_eq!(lifecycle::ctx(2).unwrap().timer_deadline, u64::MAX);
            release_guest(2, 2, 3, 10_000, true);
            crate::channel::reset_ws(2);
            unsafe {
                lifecycle::ctx_mut(2).unwrap().timer_deadline = 200_000;
            }

            // Once time reaches ws 3's deadline (120_000), ws 3 becomes runnable on any hart (e.g. Hart 2).
            let ClaimResult::Run {
                ws_id: w3,
                handle: h3,
                ..
            } = claim_next_guest(2, 120_000)
            else {
                panic!("ws 3 must run at deadline");
            };
            assert_eq!((w3, h3), (3, 3));
            release_guest(3, 3, 2, 10_000, true);
            unsafe {
                lifecycle::ctx_mut(3).unwrap().timer_deadline = 300_000;
            }

            // Next earliest deadline is now ws 2's 200_000.
            assert_eq!(
                claim_next_guest(1, 120_000),
                ClaimResult::Sleep {
                    next_deadline: Some(200_000)
                }
            );
            release_guest(0, 0, 0, 10_000, false);
        });
    }

    #[test]
    fn host_timer_deadline_and_expiry_skip_frozen_guests() {
        let mut live_fg = GuestContext::new();
        live_fg.state = GuestState::Running { hart: 0 };
        live_fg.timer_deadline = 5_000;

        let mut frozen_bg = GuestContext::new();
        frozen_bg.state = GuestState::Ready;
        frozen_bg.frozen = true;
        frozen_bg.timer_deadline = 100;

        let mut dead_bg = GuestContext::new();
        dead_bg.state = GuestState::Dead;
        dead_bg.timer_deadline = 50;

        assert_eq!(
            crate::compute_next_deadline([&live_fg, &frozen_bg, &dead_bg]),
            5_000
        );
        assert!(!crate::inject_expired_timer(&mut frozen_bg, 1_000));
        assert_eq!(frozen_bg.saved_hvip, 0);
        assert_eq!(frozen_bg.timer_deadline, 100);

        // Once thawed, its deadline is visible and expiry injects HVIP_VSTIP cleanly.
        frozen_bg.frozen = false;
        assert_eq!(
            crate::compute_next_deadline([&live_fg, &frozen_bg, &dead_bg]),
            100
        );
        assert!(crate::inject_expired_timer(&mut frozen_bg, 1_000));
        assert_eq!(frozen_bg.saved_hvip, crate::HVIP_VSTIP_BIT);
        assert_eq!(frozen_bg.timer_deadline, u64::MAX);
    }

    #[test]
    fn dynamic_interactive_ws2_schedules_symmetrically_updates_flags_and_fg_epoch() {
        use shared::{
            Error, WS_OP_FG_EPOCH, WS_OP_GROW, WS_OP_SHRINK, WS_OP_STATUS, WS_OP_SWITCH,
            WS_STATE_FROZEN, WS_STATE_RUNNING, WS_STATUS_FLAG_DAEMON, WS_STATUS_FLAG_FOREGROUND,
            WS_STATUS_FLAG_INTERACTIVE,
        };
        const OK: usize = Error::Success as usize;
        const INV: usize = Error::InvalidArg as usize;

        workspace::with_test_lock(|| {
            let env = SchedTestEnv::enter();
            env.install_guest(0, 0, 0x8500_0000, true);
            env.install_guest(2, 2, 0x8E00_0000, true);
            env.install_guest(3, 3, 0x8400_0000, false);
            workspace::set_foreground(0);
            unsafe {
                lifecycle::ctx_mut(2).unwrap().frozen = true;
            }

            let (ep_err, ep0) = workspace::ws_dispatch(WS_OP_FG_EPOCH as usize, 0, 0);
            assert_eq!(ep_err, OK);
            assert!(ep0 >= 1);

            // ws 0: interactive + foreground, ws 2: interactive + frozen, ws 3: compute
            let (_, s0) = workspace::ws_dispatch(WS_OP_STATUS as usize, 0, 0);
            assert_eq!((s0 & 0x0f) as u32, WS_STATE_RUNNING);
            assert_ne!(s0 & WS_STATUS_FLAG_INTERACTIVE, 0);
            assert_ne!(s0 & WS_STATUS_FLAG_FOREGROUND, 0);
            assert_eq!(s0 & WS_STATUS_FLAG_DAEMON, 0);

            let (_, s2) = workspace::ws_dispatch(WS_OP_STATUS as usize, 2, 0);
            assert_eq!((s2 & 0x0f) as u32, WS_STATE_FROZEN);
            assert_ne!(s2 & WS_STATUS_FLAG_INTERACTIVE, 0);
            assert_eq!(s2 & WS_STATUS_FLAG_FOREGROUND, 0);

            let (_, s3) = workspace::ws_dispatch(WS_OP_STATUS as usize, 3, 0);
            assert_eq!((s3 & 0x0f) as u32, WS_STATE_RUNNING);
            assert_eq!(s3 & WS_STATUS_FLAG_INTERACTIVE, 0);
            assert_eq!(s3 & WS_STATUS_FLAG_FOREGROUND, 0);

            // Dummy unmapped hgatp_root==0 or unexpanded base ws 2 rejects grow/shrink; compute ws 3 cannot be switched to.
            assert_eq!(workspace::ws_dispatch(WS_OP_GROW as usize, 2, 1), (INV, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_SHRINK as usize, 2, 1), (INV, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_SWITCH as usize, 3, 0), (INV, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_FG_EPOCH as usize, 0, 0), (OK, ep0));

            // Self-switch does not bump FG_EPOCH.
            assert_eq!(workspace::ws_dispatch(WS_OP_SWITCH as usize, 0, 0), (OK, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_FG_EPOCH as usize, 0, 0), (OK, ep0));

            // Switch 0 -> 2: bumps FG_EPOCH, thaws ws 2, freezes ws 0; ANY hart can claim ws 2 and ws 3 in parallel!
            assert_eq!(workspace::ws_dispatch(WS_OP_SWITCH as usize, 2, 0), (OK, 0));
            assert_eq!(workspace::foreground(), 2);
            assert_eq!(workspace::ws_dispatch(WS_OP_FG_EPOCH as usize, 0, 0), (OK, ep0 + 1));
            assert!(lifecycle::ctx(0).unwrap().frozen);
            assert!(!lifecycle::ctx(2).unwrap().frozen);
            let (_, s2_fg) = workspace::ws_dispatch(WS_OP_STATUS as usize, 2, 0);
            assert_ne!(s2_fg & WS_STATUS_FLAG_FOREGROUND, 0);
            assert_ne!(s2_fg & WS_STATUS_FLAG_INTERACTIVE, 0);

            let ClaimResult::Run { ws_id: w_fg, .. } = claim_next_guest(1, 100_000) else {
                panic!("hart 1 must claim foreground interactive ws 2");
            };
            let ClaimResult::Run { ws_id: w_cmp, .. } = claim_next_guest(0, 100_000) else {
                panic!("hart 0 must claim compute ws 3 in parallel");
            };
            assert_eq!(w_fg, 2);
            assert_eq!(w_cmp, 3);
            release_guest(2, 2, 1, 10_000, false);
            release_guest(3, 3, 0, 10_000, false);
        });
    }

    #[test]
    fn vcon_dump_and_switch_flush_validate_and_drain() {
        use shared::{Error, WS_OP_SWITCH, WS_OP_VCON_DUMP};
        const OK: usize = Error::Success as usize;
        const INV: usize = Error::InvalidArg as usize;

        workspace::with_test_lock(|| {
            let env = SchedTestEnv::enter();
            env.install_guest(0, 0, 0x8500_0000, true);
            env.install_guest(1, 1, 0x8700_0000, true);
            workspace::set_foreground(0);

            // Empty vcon returns 0 bytes.
            assert_eq!(workspace::ws_dispatch(WS_OP_VCON_DUMP as usize, 1, 0), (OK, 0));
            // Out-of-range id, unoccupied id, or invalid clear flag rejected.
            assert_eq!(workspace::ws_dispatch(WS_OP_VCON_DUMP as usize, 9, 0), (INV, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_VCON_DUMP as usize, 2, 0), (INV, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_VCON_DUMP as usize, 1, 2), (INV, 0));

            // Push background output into ws 1; peek (clear=0) preserves it, clear=1 drains it.
            for &b in b"daemon-output\n" {
                crate::vcon::push(1, b);
            }
            assert_eq!(workspace::ws_dispatch(WS_OP_VCON_DUMP as usize, 1, 0), (OK, 14));
            assert_eq!(crate::vcon::len(1), 14);
            assert_eq!(workspace::ws_dispatch(WS_OP_VCON_DUMP as usize, 1, 1), (OK, 14));
            assert_eq!(crate::vcon::len(1), 0);

            // Push again and switch foreground to ws 1 -> flush_on_switch drains it.
            for &b in b"on-switch\n" {
                crate::vcon::push(1, b);
            }
            assert_eq!(crate::vcon::len(1), 10);
            assert_eq!(workspace::ws_dispatch(WS_OP_SWITCH as usize, 1, 0), (OK, 0));
            assert_eq!(crate::vcon::len(1), 0);
        });
    }

    #[test]
    fn background_daemon_cannot_self_freeze_destroy_or_restart() {
        use shared::{Error, WS_OP_DESTROY, WS_OP_FREEZE, WS_OP_RESTART};
        const INV: usize = Error::InvalidArg as usize;

        workspace::with_test_lock(|| {
            let env = SchedTestEnv::enter();
            env.install_guest(0, 0, 0x8500_0000, true);
            env.install_guest(1, 1, 0x8700_0000, true);
            workspace::set_foreground(0);

            // Claim ws 0 on Hart 1, then claim background ws 1 on Hart 0 (host test this_hart() == 0).
            let ClaimResult::Run { ws_id: w0, .. } = claim_next_guest(1, 1_000) else {
                panic!("hart 1 must claim ws 0");
            };
            let ClaimResult::Run { ws_id: w1, .. } = claim_next_guest(0, 1_000) else {
                panic!("hart 0 must claim ws 1");
            };
            assert_eq!((w0, w1), (0, 1));
            assert_eq!(workspace::current_ws_id(), Some(1));

            // Background ws 1 running on this_hart() MUST NOT self-deadlock on freeze/destroy/restart!
            assert_eq!(workspace::ws_dispatch(WS_OP_FREEZE as usize, 1, 0), (INV, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_DESTROY as usize, 1, 0), (INV, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_RESTART as usize, 1, 0), (INV, 0));
            assert!(!lifecycle::ctx(1).unwrap().frozen);
            assert!(!workspace::stop_requested(1));

            release_guest(1, 1, 0, 10_000, false);
            release_guest(0, 0, 1, 10_000, false);
        });
    }

    #[test]
    fn effective_weight_attention_and_interactive_nvcsw_burst_decay() {
        // Foreground always receives at least WEIGHT_FOREGROUND (400), even if base_weight is lower.
        assert_eq!(
            effective_weight(WEIGHT_DEFAULT, true, true, 0, 0),
            WEIGHT_FOREGROUND
        );
        assert_eq!(
            effective_weight(WEIGHT_COMPUTE, true, false, 0, 0),
            WEIGHT_FOREGROUND
        );
        assert_eq!(effective_weight(800, true, true, 0, 0), 800);

        // Background interactive with 0 voluntary yields gets exact base weight (100).
        assert_eq!(
            effective_weight(WEIGHT_DEFAULT, false, true, 0, 1_000_000),
            WEIGHT_DEFAULT
        );
        // Bursty interactive background (short 50k avg burst per voluntary yield) gets smooth bounded boost (< fg).
        let bursty = effective_weight(WEIGHT_DEFAULT, false, true, 10, 500_000);
        assert!(bursty > WEIGHT_DEFAULT && bursty <= WEIGHT_DEFAULT + 25);
        assert!(bursty < WEIGHT_FOREGROUND);
        // Once it becomes CPU-bound (avg burst >= SLICE_MAX_TICKS), burst bonus cleanly decays back to 100.
        assert_eq!(
            effective_weight(WEIGHT_DEFAULT, false, true, 2, 2 * SLICE_MAX_TICKS),
            WEIGHT_DEFAULT
        );

        // Compute worker keeps base weight (50) regardless of nvcsw.
        assert_eq!(
            effective_weight(WEIGHT_COMPUTE, false, false, 100, 10_000),
            WEIGHT_COMPUTE
        );
    }

    #[test]
    fn ws_set_weight_and_sched_info_validate_bounds_and_report_live_telemetry() {
        use shared::{Error, WS_OP_SCHED_INFO, WS_OP_SET_WEIGHT};
        const OK: usize = Error::Success as usize;
        const INV: usize = Error::InvalidArg as usize;

        workspace::with_test_lock(|| {
            let env = SchedTestEnv::enter();
            env.install_guest(0, 0, 0x8500_0000, true);
            env.install_guest(1, 1, 0x8700_0000, true);
            env.install_guest(2, 2, 0x8400_0000, false);
            workspace::set_foreground(0);

            // Reject invalid weights (0, > 10_000), unoccupied ws, and out-of-range ws/field.
            assert_eq!(workspace::ws_dispatch(WS_OP_SET_WEIGHT as usize, 1, 0), (INV, 0));
            assert_eq!(
                workspace::ws_dispatch(WS_OP_SET_WEIGHT as usize, 1, 10_001),
                (INV, 0)
            );
            assert_eq!(workspace::ws_dispatch(WS_OP_SET_WEIGHT as usize, 5, 100), (INV, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_SET_WEIGHT as usize, 99, 100), (INV, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_SCHED_INFO as usize, 1, 4).0, OK);
            assert_eq!(workspace::ws_dispatch(WS_OP_SCHED_INFO as usize, 1, 5), (INV, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_SCHED_INFO as usize, 5, 0), (INV, 0));

            // Initial telemetry before first run: last_hart == 0xff (unassigned).
            let (e0, f0) = workspace::ws_dispatch(WS_OP_SCHED_INFO as usize, 0, 0);
            assert_eq!(e0, OK);
            assert_eq!(f0 & 0xffff, WEIGHT_DEFAULT as usize);
            assert_eq!((f0 >> 16) & 0xffff, WEIGHT_FOREGROUND as usize);
            assert_eq!((f0 >> 32) & 0xff, 0xff);

            // Set ws 1 weight to high (400), normal (100), custom (150), and max (10_000).
            assert_eq!(workspace::ws_dispatch(WS_OP_SET_WEIGHT as usize, 1, 400), (OK, 0));
            let (e1, f1) = workspace::ws_dispatch(WS_OP_SCHED_INFO as usize, 1, 0);
            assert_eq!(e1, OK);
            assert_eq!(f1 & 0xffff, 400);
            assert_eq!((f1 >> 16) & 0xffff, 400);
            assert_eq!(workspace::ws_dispatch(WS_OP_SET_WEIGHT as usize, 1, 150), (OK, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_SET_WEIGHT as usize, 1, 10_000), (OK, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_SET_WEIGHT as usize, 1, 150), (OK, 0));

            // Freeze ws 2 while exercising ws 1 cross-hart migration (hart 3 -> hart 1).
            unsafe {
                lifecycle::ctx_mut(2).unwrap().frozen = true;
            }
            // Run ws 1 on Hart 3 then migrate to Hart 1 with a voluntary yield; verify fields 0..=3.
            let ClaimResult::Run { ws_id: w_a, .. } = claim_next_guest(2, 1_000) else {
                panic!("claim fg ws 0");
            };
            assert_eq!(w_a, 0);
            let ClaimResult::Run { ws_id: w_b, .. } = claim_next_guest(3, 1_000) else {
                panic!("claim ws 1");
            };
            assert_eq!(w_b, 1);
            release_guest(1, 1, 3, 25_000, true);
            release_guest(0, 0, 2, 10_000, false);

            // Migrate ws 1 to Hart 1 by pinning ws 0 onto Hart 2 first.
            let ClaimResult::Run { ws_id: w_a2, .. } = claim_next_guest(2, 30_000) else {
                panic!("claim fg ws 0");
            };
            assert_eq!(w_a2, 0);
            let ClaimResult::Run { ws_id: w_b2, .. } = claim_next_guest(1, 30_000) else {
                panic!("migrate ws 1 to hart 1");
            };
            assert_eq!(w_b2, 1);
            release_guest(1, 1, 1, 35_000, false);
            release_guest(0, 0, 2, 10_000, false);

            let (ok0, info0) = workspace::ws_dispatch(WS_OP_SCHED_INFO as usize, 1, 0);
            let (ok1, migs) = workspace::ws_dispatch(WS_OP_SCHED_INFO as usize, 1, 1);
            let (ok2, nvcsw) = workspace::ws_dispatch(WS_OP_SCHED_INFO as usize, 1, 2);
            let (ok3, ticks) = workspace::ws_dispatch(WS_OP_SCHED_INFO as usize, 1, 3);
            assert_eq!((ok0, ok1, ok2, ok3), (OK, OK, OK, OK));
            assert_eq!(info0 & 0xffff, 150);
            assert!(((info0 >> 16) & 0xffff) >= 150);
            assert_eq!((info0 >> 32) & 0xff, 1);
            assert_eq!(migs, 1);
            assert_eq!(nvcsw, 1);
            assert_eq!(ticks, 60_000);

            // Dead workspace rejects set_weight.
            unsafe {
                lifecycle::ctx_mut(2).unwrap().state = GuestState::Dead;
            }
            assert_eq!(workspace::ws_dispatch(WS_OP_SET_WEIGHT as usize, 2, 200), (INV, 0));
        });
    }
}
