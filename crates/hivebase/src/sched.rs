//! Workspace 调度决策（前台优先 + 环形轮转 + 饥饿防线）。

use crate::console::{putdec, putstr};
use crate::context::{GuestContext, GuestState};
use crate::lifecycle;
use crate::workspace;

const SNAP_CAP: usize = workspace::WS_MAX;
pub const STARVE_THRESHOLD: u32 = 64;

#[inline]
pub(crate) fn is_schedulable(c: &GuestContext) -> bool {
    c.state.is_live() && !c.idle && !c.frozen
}

pub fn this_hart_id() -> u8 {
    let h = crate::context::this_hart();
    if h >= crate::context::MAX_HARTS {
        0
    } else {
        h as u8
    }
}

#[derive(Clone, Copy)]
pub struct QueueEntry {
    pub handle: usize,
    pub runnable: bool,
}

#[derive(Clone, Copy)]
pub struct QueueSnapshot {
    entries: [QueueEntry; SNAP_CAP],
    len: usize,
    pub fg: Option<usize>,
}

impl QueueSnapshot {
    pub fn capture() -> Self {
        let raw = workspace::snapshot();
        let mut entries = [QueueEntry {
            handle: usize::MAX,
            runnable: false,
        }; SNAP_CAP];
        let mut len = 0;
        for (ws_id, h) in raw.iter().copied().enumerate() {
            if h == usize::MAX || !workspace::sched_on_init_hart(ws_id) {
                continue;
            }
            let runnable = match lifecycle::ctx(h) {
                Some(c) => is_schedulable(&c),
                None => false,
            };
            entries[len] = QueueEntry {
                handle: h,
                runnable,
            };
            len += 1;
        }
        QueueSnapshot {
            entries,
            len,
            fg: workspace::foreground_handle(),
        }
    }
}

pub fn pick_next(snap: &QueueSnapshot, current: usize) -> Option<usize> {
    pick_next_fg(snap, current)
}

fn snap_runnable(snap: &QueueSnapshot, handle: usize) -> bool {
    (0..snap.len).any(|i| snap.entries[i].handle == handle && snap.entries[i].runnable)
}

pub fn pick_next_fg(snap: &QueueSnapshot, current: usize) -> Option<usize> {
    if let Some(fg) = snap.fg {
        if current != fg && snap_runnable(snap, fg) {
            return Some(fg);
        }
    }
    pick_next_rr(snap, current)
}

pub fn pick_next_rr(snap: &QueueSnapshot, current: usize) -> Option<usize> {
    if snap.len == 0 {
        return None;
    }
    let start = (0..snap.len).find(|&i| snap.entries[i].handle == current)?;
    for off in 1..=snap.len {
        let e = snap.entries[(start + off) % snap.len];
        if e.handle != current && e.runnable {
            return Some(e.handle);
        }
    }
    None
}

fn is_valid_pick(h: usize) -> bool {
    h != usize::MAX && lifecycle::ctx(h).is_some_and(|c| is_schedulable(&c))
}

fn decide_next(snap: &QueueSnapshot, current: usize) -> Option<usize> {
    match pick_next(snap, current) {
        Some(h) if is_valid_pick(h) => Some(h),
        Some(h) => panic!("[hivebase] pick_next: invalid handle {}", h),
        None => None,
    }
}

fn apply_starve(picked: Option<usize>, current: usize) -> Option<usize> {
    let selected = match picked {
        Some(h) => Some(h),
        None => lifecycle::ctx(current)
            .filter(is_schedulable)
            .map(|_| current),
    };

    let mut force: Option<(usize, u32)> = None;
    for (ws_id, h) in workspace::snapshot().iter().copied().enumerate() {
        if h == usize::MAX || !workspace::sched_on_init_hart(ws_id) {
            continue;
        }
        if let Some(c) = unsafe { lifecycle::ctx_mut(h) } {
            if Some(h) == selected {
                c.starve_skip = 0;
                continue;
            }
            if matches!(c.state, GuestState::Ready) && !c.idle && !c.frozen {
                c.starve_skip = c.starve_skip.saturating_add(1);
                if c.starve_skip >= STARVE_THRESHOLD && force.is_none() {
                    force = Some((h, c.starve_skip));
                }
            } else {
                c.starve_skip = 0;
            }
        }
    }

    if let Some((h, n)) = force {
        if crate::context::this_hart() == crate::mp::init_hart_id() {
            let name = lifecycle::ctx(h).map(|c| c.name_str()).unwrap_or("?");
            putstr("[hivebase] starve: guest ");
            putstr(name);
            putstr(" skipped ");
            putdec(n as usize);
            putstr("\n");
        }
        if let Some(c) = unsafe { lifecycle::ctx_mut(h) } {
            c.starve_skip = 0;
        }
        return Some(h);
    }
    picked
}

pub fn park_ready(handle: usize) {
    crate::mp::with_hs_lock(|| {
        if let Some(c) = unsafe { lifecycle::ctx_mut(handle) } {
            if matches!(c.state, GuestState::Running { .. }) {
                c.state = GuestState::Ready;
            }
        }
    });
}

pub fn mark_running(handle: usize, hart: u8) {
    crate::mp::with_hs_lock(|| {
        if let Some(c) = unsafe { lifecycle::ctx_mut(handle) } {
            c.state = GuestState::Running { hart };
            c.starve_skip = 0;
        }
    });
}

/// 副核（Hart 1+）计算调度结果：立即认领运行一个计算 Workspace，或进入 HS `wfi` 休眠。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ComputeSchedule {
    Run { ws_id: usize, handle: usize },
    Sleep { next_deadline: Option<u64> },
}

/// 副核（Hart 1+）在动态计算池 `2..WS_MAX` 中按轮转顺序原子认领下一个立即可运行的 `Ready` Workspace；
/// 若未到 `timer_deadline` 且收件箱为空则延后执行，并汇总存活未冻结计算 Workspace 中最早的未来截止时刻。
pub fn claim_next_compute_guest(after_ws: usize, hart: u8, now: u64) -> ComputeSchedule {
    let dyn_count = workspace::WS_MAX - 2;
    let base = if (2..workspace::WS_MAX).contains(&after_ws) {
        after_ws - 2 + 1
    } else {
        0
    };
    crate::mp::with_hs_lock(|| {
        let mut next_deadline: Option<u64> = None;
        for step in 0..dyn_count {
            let ws_id = 2 + ((base + step) % dyn_count);
            if workspace::is_interactive(ws_id) || workspace::stop_requested(ws_id) {
                continue;
            }
            let Some(h) = (unsafe { workspace::handle_of_locked(ws_id) }) else {
                continue;
            };
            if let Some(c) = unsafe { lifecycle::ctx_mut(h) } {
                if !matches!(c.state, GuestState::Ready) || c.idle || c.frozen {
                    continue;
                }
                let has_mail = unsafe { crate::channel::has_pending_locked(ws_id) };
                let timer_due = c.timer_deadline == u64::MAX || c.timer_deadline <= now;
                if has_mail || timer_due {
                    c.state = GuestState::Running { hart };
                    // 清空过期定时截止时刻：若后续由时间片上限抢占仍保持立即就绪，
                    // 若由 guest 协作 `SBI_EID_TIME` 让出则由 `hs_trap_handle` 写入新的未来截止时刻。
                    c.timer_deadline = u64::MAX;
                    workspace::record_compute_slice(ws_id, hart as usize);
                    return ComputeSchedule::Run { ws_id, handle: h };
                }
                next_deadline = Some(match next_deadline {
                    Some(cur) => cur.min(c.timer_deadline),
                    None => c.timer_deadline,
                });
            }
        }
        ComputeSchedule::Sleep { next_deadline }
    })
}

/// 副核完成一个计算微时间片后归还 Workspace 所有权（若收到销毁请求则置 `Dead`）。
pub fn release_compute_guest(ws_id: usize, handle: usize, hart: u8) {
    crate::mp::with_hs_lock(|| {
        if let Some(c) = unsafe { lifecycle::ctx_mut(handle) } {
            if c.state == (GuestState::Running { hart }) {
                if workspace::stop_requested(ws_id) {
                    c.state = GuestState::Dead;
                } else {
                    c.state = GuestState::Ready;
                }
            }
        }
    });
}

pub fn rotate_to_next(current: usize) -> Option<usize> {
    park_ready(current);
    let snap = QueueSnapshot::capture();
    let picked = decide_next(&snap, current);
    let chosen = apply_starve(picked, current);
    match chosen {
        Some(h) => {
            mark_running(h, this_hart_id());
            Some(h)
        }
        None => {
            if lifecycle::ctx(current).is_some_and(|c| is_schedulable(&c)) {
                mark_running(current, this_hart_id());
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(handles: &[usize], run: &[bool]) -> QueueSnapshot {
        let mut entries = [QueueEntry {
            handle: usize::MAX,
            runnable: false,
        }; SNAP_CAP];
        for (i, (&h, &r)) in handles.iter().zip(run.iter()).enumerate() {
            entries[i] = QueueEntry {
                handle: h,
                runnable: r,
            };
        }
        QueueSnapshot {
            entries,
            len: handles.len(),
            fg: None,
        }
    }

    #[test]
    fn fg_from_background_returns_fg() {
        let mut s = snap(&[0, 1, 2], &[true, true, true]);
        s.fg = Some(0);
        assert_eq!(pick_next_rr(&s, 1), Some(2));
        assert_eq!(pick_next_fg(&s, 1), Some(0));
    }

    #[test]
    fn fg_from_fg_uses_rr() {
        let mut s = snap(&[0, 1, 2], &[true, true, true]);
        s.fg = Some(0);
        assert_eq!(pick_next_fg(&s, 0), Some(1));
    }

    #[test]
    fn fg_not_runnable_falls_back_rr() {
        let mut s = snap(&[0, 1, 2], &[false, true, true]);
        s.fg = Some(0);
        assert_eq!(pick_next_fg(&s, 1), Some(2));
    }

    #[test]
    fn rr_two_live_alternates() {
        let s = snap(&[0, 1], &[true, true]);
        assert_eq!(pick_next_rr(&s, 0), Some(1));
        assert_eq!(pick_next_rr(&s, 1), Some(0));
    }

    #[test]
    fn rr_dead_skipped() {
        let s = snap(&[0, 1, 2], &[true, false, true]);
        assert_eq!(pick_next_rr(&s, 0), Some(2));
        assert_eq!(pick_next_rr(&s, 2), Some(0));
    }

    #[test]
    fn rr_single_returns_none() {
        let s = snap(&[0], &[true]);
        assert_eq!(pick_next_rr(&s, 0), None);
    }

    struct SchedTestEnv {
        ws_handles: [usize; workspace::WS_MAX],
        ws_gens: [u32; workspace::WS_MAX],
        ws_interactive: [bool; workspace::WS_MAX],
        ws_fg: usize,
        guests: [(bool, GuestContext); lifecycle::MAX_GUESTS],
    }

    impl SchedTestEnv {
        fn enter() -> Self {
            let (ws_handles, ws_gens, ws_interactive, ws_fg) = workspace::test_snapshot_state();
            let mut guests = [(false, GuestContext::new()); lifecycle::MAX_GUESTS];
            for (h, slot) in guests.iter_mut().enumerate() {
                *slot = lifecycle::test_get_slot(h);
            }
            workspace::test_clear_all();
            for h in 0..lifecycle::MAX_GUESTS {
                lifecycle::test_set_slot(h, false, GuestContext::new());
            }
            Self {
                ws_handles,
                ws_gens,
                ws_interactive,
                ws_fg,
                guests,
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
            ctx.timer_deadline = 50_000;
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
        }
    }

    #[test]
    fn frozen_guest_never_picked_even_past_starve_threshold() {
        workspace::with_test_lock(|| {
            let env = SchedTestEnv::enter();
            env.install_guest(0, 0, 0x8500_0000, true);
            env.install_guest(1, 1, 0x8700_0000, true);
            workspace::set_foreground(0);

            // Pre-seed ws 1 with high starve_skip, then freeze it.
            unsafe {
                let c1 = lifecycle::ctx_mut(1).unwrap();
                c1.starve_skip = STARVE_THRESHOLD + 5;
                c1.frozen = true;
            }

            let snap = QueueSnapshot::capture();
            assert_eq!(pick_next(&snap, 0), None);
            assert!(!is_valid_pick(1));

            for _ in 0..(STARVE_THRESHOLD + 8) {
                assert_eq!(rotate_to_next(0), None);
                let c1 = lifecycle::ctx(1).unwrap();
                assert_eq!(c1.starve_skip, 0);
                assert!(c1.frozen);
            }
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
            assert_eq!(pick_next(&QueueSnapshot::capture(), 0), Some(1));

            // Disable daemon on ws 1, explicitly freeze it (idempotent), then re-enable daemon -> immediate thaw.
            assert_eq!(workspace::ws_dispatch(WS_OP_DAEMON as usize, 1, 0), (OK, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_FREEZE as usize, 1, 0), (OK, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_FREEZE as usize, 1, 0), (OK, 0));
            assert!(lifecycle::ctx(1).unwrap().frozen);
            assert_eq!(pick_next(&QueueSnapshot::capture(), 0), None);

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

            assert_eq!(workspace::ws_dispatch(WS_OP_FREEZE as usize, 2, 0), (OK, 0));
            assert_eq!(
                claim_next_compute_guest(1, 1, 100_000),
                ComputeSchedule::Sleep {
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
                claim_next_compute_guest(1, 1, 100_000),
                ComputeSchedule::Sleep {
                    next_deadline: None
                }
            );
            assert_eq!(workspace::compute_stats(2).0, 0);

            assert_eq!(workspace::ws_dispatch(WS_OP_THAW as usize, 2, 0), (OK, 0));
            assert_eq!(
                claim_next_compute_guest(1, 1, 1_000),
                ComputeSchedule::Run {
                    ws_id: 2,
                    handle: 2
                }
            );
            assert_eq!(workspace::compute_stats(2), (1, 1));
            release_compute_guest(2, 2, 1);
            assert_eq!(lifecycle::ctx(2).unwrap().state, GuestState::Ready);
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

            unsafe {
                lifecycle::ctx_mut(2).unwrap().timer_deadline = 200_000;
                lifecycle::ctx_mut(3).unwrap().timer_deadline = 120_000;
            }

            // Both compute guests deferred: sleep until earliest deadline (120_000).
            assert_eq!(
                claim_next_compute_guest(1, 1, 50_000),
                ComputeSchedule::Sleep {
                    next_deadline: Some(120_000)
                }
            );
            assert_eq!(workspace::compute_stats(2).0, 0);
            assert_eq!(workspace::compute_stats(3).0, 0);

            // Inbound mail to ws 2 immediately overrides future timer_deadline.
            assert_eq!(
                crate::channel::chan_send(0, 2 | (4 << 16) | (1 << 24), 0x3536_3738, true).0,
                OK
            );
            assert_eq!(
                claim_next_compute_guest(1, 1, 50_000),
                ComputeSchedule::Run {
                    ws_id: 2,
                    handle: 2
                }
            );
            assert_eq!(lifecycle::ctx(2).unwrap().timer_deadline, u64::MAX);
            release_compute_guest(2, 2, 1);
            crate::channel::reset_ws(2);
            unsafe {
                lifecycle::ctx_mut(2).unwrap().timer_deadline = 200_000;
            }

            // Once time reaches ws 3's deadline (120_000), ws 3 becomes runnable.
            assert_eq!(
                claim_next_compute_guest(2, 1, 120_000),
                ComputeSchedule::Run {
                    ws_id: 3,
                    handle: 3
                }
            );
            release_compute_guest(3, 3, 1);
            unsafe {
                lifecycle::ctx_mut(3).unwrap().timer_deadline = 300_000;
            }

            // Next earliest deadline is now ws 2's 200_000.
            assert_eq!(
                claim_next_compute_guest(3, 1, 120_000),
                ComputeSchedule::Sleep {
                    next_deadline: Some(200_000)
                }
            );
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
    fn dynamic_interactive_ws2_schedules_on_hart0_updates_flags_and_fg_epoch() {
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

            // Interactive ws 2 cannot be grown/shrunk; compute ws 3 cannot be switched to.
            assert_eq!(workspace::ws_dispatch(WS_OP_GROW as usize, 2, 1), (INV, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_SHRINK as usize, 2, 1), (INV, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_SWITCH as usize, 3, 0), (INV, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_FG_EPOCH as usize, 0, 0), (OK, ep0));

            // Self-switch does not bump FG_EPOCH.
            assert_eq!(workspace::ws_dispatch(WS_OP_SWITCH as usize, 0, 0), (OK, 0));
            assert_eq!(workspace::ws_dispatch(WS_OP_FG_EPOCH as usize, 0, 0), (OK, ep0));

            // Switch 0 -> 2: bumps FG_EPOCH, thaws ws 2, freezes ws 0, Hart 0 picks ws 2, Hart 1 skips ws 2 & claims ws 3.
            assert_eq!(workspace::ws_dispatch(WS_OP_SWITCH as usize, 2, 0), (OK, 0));
            assert_eq!(workspace::foreground(), 2);
            assert_eq!(workspace::ws_dispatch(WS_OP_FG_EPOCH as usize, 0, 0), (OK, ep0 + 1));
            assert!(lifecycle::ctx(0).unwrap().frozen);
            assert!(!lifecycle::ctx(2).unwrap().frozen);
            let (_, s2_fg) = workspace::ws_dispatch(WS_OP_STATUS as usize, 2, 0);
            assert_ne!(s2_fg & WS_STATUS_FLAG_FOREGROUND, 0);
            assert_ne!(s2_fg & WS_STATUS_FLAG_INTERACTIVE, 0);

            assert_eq!(
                claim_next_compute_guest(1, 1, 100_000),
                ComputeSchedule::Run {
                    ws_id: 3,
                    handle: 3
                }
            );
            release_compute_guest(3, 3, 1);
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
}
