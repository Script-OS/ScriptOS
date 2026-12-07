//! Workspace 调度决策（前台优先 + 环形轮转 + 饥饿防线）。

use crate::console::{putdec, putstr};
use crate::context::GuestState;
use crate::lifecycle;
use crate::workspace;

const SNAP_CAP: usize = workspace::WS_MAX;
pub const STARVE_THRESHOLD: u32 = 64;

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
                Some(c) => c.state.is_live() && !c.idle,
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
    h != usize::MAX
        && lifecycle::ctx(h).is_some_and(|c| c.state.is_live() && !c.idle)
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
            .filter(|c| c.state.is_live() && !c.idle)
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
            if matches!(c.state, GuestState::Ready) && !c.idle {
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

/// 副核（Hart 1+）在动态计算池 `2..WS_MAX` 中按轮转顺序原子认领下一个 `Ready` Workspace。
pub fn claim_next_compute_guest(after_ws: usize, hart: u8) -> Option<(usize, usize)> {
    let raw = workspace::snapshot();
    let dyn_count = workspace::WS_MAX - 2;
    let base = if (2..workspace::WS_MAX).contains(&after_ws) {
        after_ws - 2 + 1
    } else {
        0
    };
    crate::mp::with_hs_lock(|| {
        for step in 0..dyn_count {
            let ws_id = 2 + ((base + step) % dyn_count);
            if workspace::is_interactive(ws_id) || workspace::stop_requested(ws_id) {
                continue;
            }
            let h = raw[ws_id];
            if h == usize::MAX {
                continue;
            }
            if let Some(c) = unsafe { lifecycle::ctx_mut(h) } {
                if matches!(c.state, GuestState::Ready) && !c.idle {
                    c.state = GuestState::Running { hart };
                    workspace::record_compute_slice(ws_id, hart as usize);
                    return Some((ws_id, h));
                }
            }
        }
        None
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
            if lifecycle::ctx(current).is_some_and(|c| c.state.is_live() && !c.idle) {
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
}
