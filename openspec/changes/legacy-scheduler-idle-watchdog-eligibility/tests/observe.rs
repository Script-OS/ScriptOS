//! Host mechanism test of the original scheduler module. Run with --test-threads=1:
//! its adjacent lifecycle/workspace fixtures model the single owner of the old HS loop.
#![allow(dead_code)]

mod console {
    pub fn putstr(_: &str) {}
    pub fn putdec(_: usize) {}
}

mod context {
    pub const MAX_HARTS: usize = 1;
    pub fn this_hart() -> usize {
        0
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum GuestState {
        Ready,
        Running { hart: u8 },
        Dead,
        Done,
    }
    impl GuestState {
        pub fn is_live(self) -> bool {
            matches!(self, Self::Ready | Self::Running { .. })
        }
    }

    #[derive(Clone, Copy)]
    pub struct GuestContext {
        pub state: GuestState,
        pub idle: bool,
        pub timer_deadline: u64,
        pub starve_skip: u32,
    }
    impl GuestContext {
        pub fn name_str(&self) -> &'static str {
            "fixture"
        }
    }
}

mod lifecycle {
    use super::context::{GuestContext, GuestState};
    use std::cell::UnsafeCell;

    const EMPTY: GuestContext = GuestContext {
        state: GuestState::Done,
        idle: false,
        timer_deadline: u64::MAX,
        starve_skip: 0,
    };
    struct Slots(UnsafeCell<[GuestContext; 3]>);
    // Every test runs sequentially, matching the old single-hart scheduler owner.
    unsafe impl Sync for Slots {}
    static SLOTS: Slots = Slots(UnsafeCell::new([EMPTY; 3]));

    pub fn ctx(handle: usize) -> Option<GuestContext> {
        unsafe { (*SLOTS.0.get()).get(handle).copied() }
    }
    pub unsafe fn ctx_mut(handle: usize) -> Option<&'static mut GuestContext> {
        (&mut *SLOTS.0.get()).get_mut(handle)
    }
    pub fn reset() {
        unsafe {
            *SLOTS.0.get() = [EMPTY; 3];
            for handle in 0..3 {
                (*SLOTS.0.get())[handle].state = GuestState::Ready;
            }
            (*SLOTS.0.get())[0].state = GuestState::Running { hart: 0 };
        }
    }
}

mod workspace {
    pub const WS_MAX: usize = 3;
    pub fn snapshot() -> [usize; WS_MAX] {
        [0, 1, 2]
    }
    pub fn foreground_handle() -> Option<usize> {
        Some(0)
    }
    pub fn foreground() -> usize {
        0
    }
}

mod mp {
    pub fn init_hart_id() -> usize {
        0
    }
}

fn mode_normal() -> bool {
    true
}
fn hs_note() -> bool {
    false
}

#[path = "../../../../crates/hivebase/src/sched.rs"]
mod sched;

#[cfg(test)]
mod observations {
    use super::*;
    use context::GuestState;

    fn rotations(turns: u32, allow_third: bool) -> Option<u32> {
        let mut current = 0;
        for turn in 1..=turns {
            let next = sched::rotate_to_next(current).unwrap();
            if next == 2 {
                assert!(allow_third, "inactive guest was selected at turn {turn}");
                return Some(turn);
            }
            current = next;
        }
        None
    }

    #[test]
    fn idle_guest_remains_excluded_after_multiple_watchdog_thresholds() {
        lifecycle::reset();
        unsafe {
            let third = lifecycle::ctx_mut(2).unwrap();
            third.starve_skip = sched::STARVE_THRESHOLD - 1;
            sched::idle_disarm(third);
        }
        assert_eq!(rotations(2 * sched::STARVE_THRESHOLD, false), None);
        let third = lifecycle::ctx(2).unwrap();
        assert_eq!(third.state, GuestState::Ready);
        assert!(third.idle);
        assert_eq!(third.timer_deadline, u64::MAX);
        assert_eq!(third.starve_skip, 0);
    }

    #[test]
    fn rearm_starts_fresh_wait_then_watchdog_selects_eligible_ready() {
        lifecycle::reset();
        unsafe {
            let third = lifecycle::ctx_mut(2).unwrap();
            third.starve_skip = sched::STARVE_THRESHOLD - 1;
            sched::idle_disarm(third);
            sched::idle_rearm(third);
        }
        assert_eq!(rotations(sched::STARVE_THRESHOLD - 1, false), None);
        assert_eq!(
            lifecycle::ctx(2).unwrap().starve_skip,
            sched::STARVE_THRESHOLD - 1
        );
        // One more decision makes the still-eligible Ready guest run.
        assert_eq!(rotations(1, true), Some(1));
        assert_eq!(
            lifecycle::ctx(2).unwrap().state,
            GuestState::Running { hart: 0 }
        );
    }

    #[test]
    fn terminal_guest_cannot_inherit_wait_credit_or_be_revived() {
        for state in [GuestState::Dead, GuestState::Done] {
            lifecycle::reset();
            unsafe {
                let third = lifecycle::ctx_mut(2).unwrap();
                third.starve_skip = sched::STARVE_THRESHOLD - 1;
                third.state = state;
            }
            assert_eq!(rotations(2 * sched::STARVE_THRESHOLD, false), None);
            let third = lifecycle::ctx(2).unwrap();
            assert_eq!(third.state, state);
            assert_eq!(third.starve_skip, 0);
        }
    }
}
