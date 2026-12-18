//! 进程级注意力 `vtime` 调度器与同步 IPC 注意力继承纯算法（`no_std` 单一事实源）。
//!
//! 灵感源自 `scx_rust_scheduler` / EEVDF：
//! - 前台交互进程（`SHELL_PID`、活跃前台命令及流水线阶段）默认权重 `WEIGHT_PROC_FG = 400`；
//! - 常驻系统服务（`1..=SERVICE_PID_MAX`）基础权重 `WEIGHT_PROC_NORMAL = 100`，但在收到高权重进程的同步 IPC 时
//!   瞬态继承 `max(base_weight, sender_eff_weight)` 直至再次在 `ipc_recv` 阻塞，且向用户态进程回包时不反向传导继承权重，彻底消除优先级反转；
//! - 后台 `&` 作业权重 `WEIGHT_PROC_BG = 50`，通过 `vtime` 滞后钳位保证公平推进，永不饿死也不抢占前台响应。

/// 前台交互/用户聚焦进程权重。
pub const WEIGHT_PROC_FG: u32 = 400;
/// 常驻系统服务默认基础权重。
pub const WEIGHT_PROC_NORMAL: u32 = 100;
/// 后台 `&` 作业基础权重。
pub const WEIGHT_PROC_BG: u32 = 50;
/// 允许设置的最小进程基础权重。
pub const WEIGHT_PROC_MIN: u32 = 1;
/// 允许设置的最大进程基础权重。
pub const WEIGHT_PROC_MAX: u32 = 10_000;

/// 虚拟时间归一化基数（等于 `WEIGHT_PROC_NORMAL`）。
pub const VTIME_WEIGHT_BASE: u64 = WEIGHT_PROC_NORMAL as u64;
/// 唤醒/继承时的最大负滞后钳位（1 个 50ms 时间片 @ 10MHz）。
pub const VTIME_LAG_CLAMP: u64 = 500_000;

/// 每进程注意力调度状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchedState {
    pub vtime: u64,
    pub base_weight: u32,
    pub inherited_weight: u32,
    pub sum_exec_ticks: u64,
    pub nvcsw: u64,
    pub last_start_tick: u64,
}

impl SchedState {
    pub const VACANT: Self = Self {
        vtime: 0,
        base_weight: WEIGHT_PROC_NORMAL,
        inherited_weight: 0,
        sum_exec_ticks: 0,
        nvcsw: 0,
        last_start_tick: 0,
    };

    pub const fn new(base_weight: u32, init_vtime: u64) -> Self {
        let clamped = if base_weight < WEIGHT_PROC_MIN {
            WEIGHT_PROC_MIN
        } else if base_weight > WEIGHT_PROC_MAX {
            WEIGHT_PROC_MAX
        } else {
            base_weight
        };
        Self {
            vtime: init_vtime,
            base_weight: clamped,
            inherited_weight: 0,
            sum_exec_ticks: 0,
            nvcsw: 0,
            last_start_tick: 0,
        }
    }

    #[inline]
    pub const fn effective_weight(&self) -> u32 {
        let w = if self.base_weight >= self.inherited_weight {
            self.base_weight
        } else {
            self.inherited_weight
        };
        if w == 0 {
            1
        } else {
            w
        }
    }

    #[inline]
    pub fn set_base_weight(&mut self, weight: u32) {
        self.base_weight = weight.clamp(WEIGHT_PROC_MIN, WEIGHT_PROC_MAX);
    }

    /// 按生效权重向离核进程记账虚拟时间与累计执行 ticks。
    /// `force_min_step` 为 `true` 时（例如显式 `SYSCALL_YIELD(0)`），即使 `elapsed == 0`
    /// 也推进至少 1 单位 `vtime`，确保同权对等进程公平让出。
    pub fn charge(&mut self, now: u64, force_min_step: bool) {
        let elapsed = if self.last_start_tick != 0 {
            now.saturating_sub(self.last_start_tick)
        } else {
            0
        };
        self.sum_exec_ticks = self.sum_exec_ticks.saturating_add(elapsed);
        let eff = self.effective_weight() as u64;
        let scaled = elapsed.saturating_mul(VTIME_WEIGHT_BASE) / eff;
        let delta = if elapsed > 0 || force_min_step {
            scaled.max(1)
        } else {
            0
        };
        self.vtime = self.vtime.saturating_add(delta);
        self.last_start_tick = now;
    }

    /// 进程重新入核运行前记录起始时钟。
    #[inline]
    pub fn mark_start(&mut self, now: u64) {
        self.last_start_tick = now;
    }

    /// 进程从阻塞/休眠唤醒时钳制最大负滞后，防止长期休眠任务囤积无限信用。
    #[inline]
    pub fn clamp_on_wake(&mut self, global_min_vtime: u64) {
        let floor = global_min_vtime.saturating_sub(VTIME_LAG_CLAMP);
        if self.vtime < floor {
            self.vtime = floor;
        }
    }

    /// 同步 IPC / 管道注意力继承：高权重调用方瞬态将自身生效权重捐赠给接收方，
    /// 并将接收方 `vtime` 下钳至不晚于 `global_min_vtime`（同时受负滞后底界保护），
    /// 消除系统服务替前台进程干活时的优先级反转。
    #[inline]
    pub fn inherit_from(
        &mut self,
        sender_eff_weight: u32,
        sender_vtime: u64,
        global_min_vtime: u64,
    ) {
        if sender_eff_weight > self.inherited_weight {
            self.inherited_weight = sender_eff_weight;
        }
        if sender_eff_weight > self.base_weight {
            let floor = global_min_vtime.saturating_sub(VTIME_LAG_CLAMP);
            let target = sender_vtime.min(global_min_vtime).max(floor);
            if self.vtime > target {
                self.vtime = target;
            }
        }
    }

    /// 服务完成当前请求并在 `SYSCALL_IPC_RECV` 空队列阻塞时，清空瞬态继承权重并递增 `nvcsw`。
    #[inline]
    pub fn on_ipc_block(&mut self) {
        self.inherited_weight = 0;
        self.nvcsw = self.nvcsw.saturating_add(1);
    }

    /// 其他自愿阻塞/休眠路径（管道阻塞、显式定时让出）记录 `nvcsw`。
    #[inline]
    pub fn record_voluntary_switch(&mut self) {
        self.nvcsw = self.nvcsw.saturating_add(1);
    }
}

/// 按 PID 槽位分配默认基础注意力权重：
/// - `pid == 0` (`idle`)：`1`
/// - `pid in 1..=SERVICE_PID_MAX`（常驻系统服务 `1..=8`）：`WEIGHT_PROC_NORMAL (100)`
/// - `pid >= FIRST_NON_SERVICE_PID`（`SHELL_PID(9)` 与前台应用，后台 `&` 作业由 `PM_PID` 下调至 `50`）：`WEIGHT_PROC_FG (400)`
#[inline]
pub const fn default_base_weight(pid: usize) -> u32 {
    match pid {
        0 => WEIGHT_PROC_MIN,
        1..=crate::SERVICE_PID_MAX => WEIGHT_PROC_NORMAL,
        _ => WEIGHT_PROC_FG,
    }
}

/// 从 `1..max_procs` 的立即可运行进程中选择最佳调度目标，同时单调推进 `global_min_vtime`。
///
/// 裁决序：
/// 1. 最小 `vtime`；
/// 2. 最高 `effective_weight()`；
/// 3. 最小 `pid`。
/// 无任何就绪用户进程时返回 `0`（`IDLE_PID`）。
pub fn pick_next_vtime<'a, F>(
    max_procs: usize,
    global_min_vtime: &mut u64,
    runnable: F,
) -> usize
where
    F: Fn(usize) -> Option<&'a SchedState>,
{
    let mut best_pid: usize = 0;
    let mut best_vtime: u64 = u64::MAX;
    let mut best_weight: u32 = 0;
    let mut min_vtime: u64 = u64::MAX;

    for pid in 1..max_procs {
        let Some(st) = runnable(pid) else {
            continue;
        };
        if st.vtime < min_vtime {
            min_vtime = st.vtime;
        }
        let eff = st.effective_weight();
        let better = if best_pid == 0 {
            true
        } else if st.vtime != best_vtime {
            st.vtime < best_vtime
        } else if eff != best_weight {
            eff > best_weight
        } else {
            pid < best_pid
        };
        if better {
            best_pid = pid;
            best_vtime = st.vtime;
            best_weight = eff;
        }
    }

    if best_pid != 0 && min_vtime > *global_min_vtime {
        *global_min_vtime = min_vtime;
    }
    best_pid
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreground_outschedules_background_8_to_1_without_starvation() {
        let mut min_vtime = 0u64;
        let mut procs = [SchedState::VACANT; 12];
        let mut ready = [false; 12];
        // pid 8 = foreground (400), pid 9 = background (50)
        procs[8] = SchedState::new(WEIGHT_PROC_FG, 0);
        procs[9] = SchedState::new(WEIGHT_PROC_BG, 0);
        ready[8] = true;
        ready[9] = true;

        let mut now = 1_000_000u64;
        let slice = 500_000u64;
        let mut fg_slices = 0usize;
        let mut bg_slices = 0usize;

        for _ in 0..90 {
            let pid = pick_next_vtime(12, &mut min_vtime, |p| ready[p].then_some(&procs[p]));
            assert!(pid == 8 || pid == 9);
            procs[pid].mark_start(now);
            now += slice;
            procs[pid].charge(now, false);
            if pid == 8 {
                fg_slices += 1;
            } else {
                bg_slices += 1;
            }
        }

        // Exact 400:50 = 8:1 share over 90 slices -> 80 FG vs 10 BG, zero starvation!
        assert_eq!(fg_slices, 80);
        assert_eq!(bg_slices, 10);
        assert_eq!(procs[8].sum_exec_ticks, 80 * slice);
        assert_eq!(procs[9].sum_exec_ticks, 10 * slice);
    }

    #[test]
    fn synchronous_ipc_attention_inheritance_eliminates_priority_inversion() {
        let mut min_vtime = 2_000_000u64;
        let mut procs = [SchedState::VACANT; 12];
        let mut ready = [false; 12];

        // pid 6 = VFS (base 100), pid 8 = FG shell (400), pid 9 = BG batch job (50)
        // Suppose VFS previously served a BG request and sits slightly behind in vtime.
        procs[6] = SchedState::new(WEIGHT_PROC_NORMAL, 2_300_000);
        procs[8] = SchedState::new(WEIGHT_PROC_FG, 2_000_000);
        procs[9] = SchedState::new(WEIGHT_PROC_BG, 2_000_000);
        ready[6] = false; // VFS waiting in ipc_recv
        ready[8] = true;
        ready[9] = true;

        // FG (pid 8) sends synchronous IPC to VFS (pid 6), then blocks waiting for reply.
        let sender_eff = procs[8].effective_weight();
        let sender_vtime = procs[8].vtime;
        procs[6].inherit_from(sender_eff, sender_vtime, min_vtime);
        procs[6].clamp_on_wake(min_vtime);
        ready[6] = true;
        ready[8] = false; // shell waits for VFS reply

        assert_eq!(procs[6].effective_weight(), WEIGHT_PROC_FG);

        // Next pick MUST select VFS (pid 6, eff 400) ahead of BG (pid 9, eff 50)!
        let picked = pick_next_vtime(12, &mut min_vtime, |p| ready[p].then_some(&procs[p]));
        assert_eq!(picked, 6);

        // VFS finishes request and blocks in ipc_recv again -> inherited weight cleared, nvcsw++.
        procs[6].on_ipc_block();
        ready[6] = false;
        assert_eq!(procs[6].inherited_weight, 0);
        assert_eq!(procs[6].effective_weight(), WEIGHT_PROC_NORMAL);
        assert_eq!(procs[6].nvcsw, 1);

        // With VFS blocked and FG still waiting, BG (pid 9) now runs cleanly.
        let next = pick_next_vtime(12, &mut min_vtime, |p| ready[p].then_some(&procs[p]));
        assert_eq!(next, 9);
    }

    #[test]
    fn wake_lag_clamping_gives_interactive_responsiveness_without_unbounded_hoarding() {
        let mut min_vtime = 50_000_000u64;
        let mut fg = SchedState::new(WEIGHT_PROC_FG, 0);
        let bg = SchedState::new(WEIGHT_PROC_BG, 50_000_000);

        // FG slept while BG ran for 50M vtime units.
        fg.clamp_on_wake(min_vtime);
        assert_eq!(fg.vtime, 50_000_000 - VTIME_LAG_CLAMP);

        // FG immediately preempts BG upon waking.
        let mut procs = [SchedState::VACANT; 12];
        procs[8] = fg;
        procs[9] = bg;
        let picked = pick_next_vtime(12, &mut min_vtime, |p| {
            (p == 8 || p == 9).then_some(&procs[p])
        });
        assert_eq!(picked, 8);

        // After at most 4 FG slices (4 * 125_000 = 500_000 vtime), FG catches up to BG.
        let mut now = 100_000_000u64;
        for _ in 0..4 {
            procs[8].mark_start(now);
            now += 500_000;
            procs[8].charge(now, false);
        }
        assert_eq!(procs[8].vtime, 50_000_000);
    }

    #[test]
    fn tie_breaking_orders_by_vtime_then_weight_then_lowest_pid() {
        let mut min_vtime = 1000u64;
        let mut procs = [SchedState::VACANT; 12];
        procs[4] = SchedState::new(WEIGHT_PROC_NORMAL, 1000);
        procs[8] = SchedState::new(WEIGHT_PROC_FG, 1000);
        procs[9] = SchedState::new(WEIGHT_PROC_FG, 1000);
        procs[10] = SchedState::new(WEIGHT_PROC_BG, 1000);

        // Same vtime: highest weight (400) wins; among pid 8 & 9, lowest pid (8) wins.
        let p = pick_next_vtime(12, &mut min_vtime, |id| {
            matches!(id, 4 | 8 | 9 | 10).then_some(&procs[id])
        });
        assert_eq!(p, 8);

        // Smaller vtime always beats higher weight.
        procs[10].vtime = 999;
        let p2 = pick_next_vtime(12, &mut min_vtime, |id| {
            matches!(id, 4 | 8 | 9 | 10).then_some(&procs[id])
        });
        assert_eq!(p2, 10);
    }
}
