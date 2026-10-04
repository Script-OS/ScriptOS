#![allow(dead_code, static_mut_refs)]
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use console::{halt, putdec, puthex, putstr};
use mmu::hgatp_value;

static NORMAL: AtomicBool = AtomicBool::new(false);
fn mode_normal() -> bool { NORMAL.load(Ordering::Relaxed) }
fn hs_note() -> bool { false }
const HVIP_VSTIP_BIT: usize = 1 << 6;
fn rdtime() -> u64 { 100 }

mod context {
    // ORIGINAL_GUEST_STATE
    pub const MAX_HARTS: usize = 1;
    pub fn this_hart() -> usize { 0 }
    #[derive(Clone, Copy)]
    pub struct GuestContext {
        pub handle: usize,
        pub state: GuestState,
        pub idle: bool,
        pub timer_deadline: u64,
        pub starve_skip: u32,
        pub hgatp_root: usize,
        pub saved_hvip: usize,
    }
    impl GuestContext {
        pub fn name_str(&self) -> &'static str {
            match self.handle { 0 => "A", 1 => "other", 2 => "WB", _ => "unused" }
        }
    }
}
mod lifecycle {
    use super::context::{GuestContext, GuestState};
    use std::cell::UnsafeCell;
    pub const MAX_GUESTS: usize = 8;
    const EMPTY: GuestContext = GuestContext { handle: 0, state: GuestState::Done, idle: false, timer_deadline: u64::MAX, starve_skip: 0, hgatp_root: 0, saved_hvip: 0 };
    struct Slots(UnsafeCell<([GuestContext; MAX_GUESTS], [bool; MAX_GUESTS])>);
    // Tests run one scenario per process; this models the retained single owner.
    unsafe impl Sync for Slots {}
    static SLOTS: Slots = Slots(UnsafeCell::new(([EMPTY; MAX_GUESTS], [false; MAX_GUESTS])));
    pub fn reset(other_live: bool) {
        unsafe {
            let (slots, used) = &mut *SLOTS.0.get();
            *slots = [EMPTY; MAX_GUESTS]; *used = [false; MAX_GUESTS];
            for h in 0..2 {
                used[h] = true; slots[h].handle = h;
                slots[h].state = if h == 0 || other_live { GuestState::Ready } else { GuestState::Dead };
            }
        }
    }
    pub fn ctx(h: usize) -> Option<GuestContext> {
        unsafe { let (s, u) = &*SLOTS.0.get(); if h < MAX_GUESTS && u[h] { Some(s[h]) } else { None } }
    }
    pub unsafe fn ctx_mut(h: usize) -> Option<&'static mut GuestContext> {
        let (s, u) = &mut *SLOTS.0.get(); if h < MAX_GUESTS && u[h] { Some(&mut s[h]) } else { None }
    }
    pub unsafe fn create_workspace_b_fixture(_: &'static str) -> Result<usize, ()> {
        let (s, u) = &mut *SLOTS.0.get(); assert!(!u[2]); u[2] = true;
        s[2] = GuestContext { handle: 2, state: GuestState::Ready, ..EMPTY }; Ok(2)
    }
}
mod workspace {
    use std::cell::UnsafeCell;
    use std::sync::atomic::{AtomicBool, Ordering};
    pub const WS_MAX: usize = 8;
    struct Map(UnsafeCell<[usize; WS_MAX]>); unsafe impl Sync for Map {}
    static MAP: Map = Map(UnsafeCell::new([usize::MAX; WS_MAX]));
    static B_READY: AtomicBool = AtomicBool::new(false);
    pub fn reset() { unsafe { *MAP.0.get() = [usize::MAX; WS_MAX]; (*MAP.0.get())[0] = 0; (*MAP.0.get())[1] = 1; } B_READY.store(false, Ordering::Relaxed); }
    pub fn snapshot() -> [usize; WS_MAX] { unsafe { *MAP.0.get() } }
    pub fn register(id: usize, handle: usize) { unsafe { (*MAP.0.get())[id] = handle; } }
    pub fn foreground_handle() -> Option<usize> { Some(0) }
    pub fn foreground() -> usize { 0 }
    pub fn set_foreground(_: usize) {}
    pub fn mark_interactive(_: usize) {}
    pub fn b_ready() -> bool { B_READY.load(Ordering::Relaxed) }
    pub fn set_b_ready() { B_READY.store(true, Ordering::Relaxed); }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop { Halted, InvalidGuestEntry, ObservationBoundary }
#[derive(Clone, Copy, Debug)]
enum Scenario { LastSrst, OtherReady, Terminate, NormalSrst, SingleTimer, SingleStip, BReadyWindow }
#[derive(Default, Debug)]
struct Trace { entries: Vec<(usize, context::GuestState)>, resets: usize, stops: usize, timers: Vec<u64> }
thread_local! { static TRACE: RefCell<Trace> = RefCell::new(Trace::default()); static SCENARIO: RefCell<Scenario> = const { RefCell::new(Scenario::LastSrst) }; }
mod console {
    pub fn putstr(_: &str) {} pub fn putdec(_: usize) {} pub fn puthex(_: usize) {}
    pub fn halt() -> ! { std::panic::panic_any(super::Stop::Halted) }
}
mod mmu { pub fn hgatp_value(root: usize) -> usize { root } }
mod csr { pub fn read_hvip() -> usize { 0 } pub fn write_hvip(_: usize) {} }
mod rpc { pub fn poll() {} }
mod mp { pub fn init_hart_id() -> usize { 0 } pub fn halt_secondaries_for_srst() { super::TRACE.with(|t| t.borrow_mut().stops += 1); } }
mod sbi_rt {
    pub struct Ret { pub error: isize }
    #[allow(non_upper_case_globals)] pub const Shutdown: usize = 0;
    #[allow(non_upper_case_globals)] pub const NoReason: usize = 0;
    pub fn system_reset(_: usize, _: usize) -> Ret { super::TRACE.with(|t| t.borrow_mut().resets += 1); Ret { error: -1 } }
    pub fn set_timer(tick: u64) { super::TRACE.with(|t| t.borrow_mut().timers.push(tick)); }
}
mod trap {
    use super::*;
    pub const TRAP_TERMINATE: usize = 1;
    pub const TRAP_ROT_SET_TIMER: usize = 2;
    pub const TRAP_ROT_STIP: usize = 3;
    pub const TRAP_ROT_SRST: usize = 4;
    // This records the actual original caller's requested guest entry, then
    // returns scripted trap events. No real CSR, guest or firmware executes.
    pub unsafe fn run_guest(ctx: &mut context::GuestContext) -> usize {
        let count = TRACE.with(|t| { let mut t = t.borrow_mut(); t.entries.push((ctx.handle, ctx.state)); t.entries.len() });
        if !ctx.state.is_live() || ctx.idle { std::panic::panic_any(Stop::InvalidGuestEntry); }
        let scenario = SCENARIO.with(|s| *s.borrow());
        match scenario {
            Scenario::LastSrst | Scenario::OtherReady => {
                if count <= 2 { assert_eq!(ctx.handle, if count == 1 { 0 } else { 2 }); TRAP_ROT_SRST }
                else { std::panic::panic_any(Stop::ObservationBoundary); }
            }
            Scenario::Terminate => { assert_eq!(count, 1); ctx.state = context::GuestState::Dead; TRAP_TERMINATE }
            Scenario::NormalSrst => { assert_eq!(count, 1); TRAP_ROT_SRST }
            Scenario::SingleTimer => {
                if count == 1 { ctx.timer_deadline = 100; TRAP_ROT_SET_TIMER }
                else { std::panic::panic_any(Stop::ObservationBoundary); }
            }
            Scenario::SingleStip => {
                if count == 1 { ctx.timer_deadline = 100; TRAP_ROT_STIP }
                else { std::panic::panic_any(Stop::ObservationBoundary); }
            }
            Scenario::BReadyWindow => {
                if count == 1 { TRAP_ROT_SRST }
                else { assert_eq!(ctx.handle, 2); workspace::set_b_ready(); ctx.timer_deadline = 100; TRAP_ROT_SET_TIMER }
            }
        }
    }
}
#[path = "SCHED_SOURCE_PATH"]
mod sched;

// ORIGINAL_ROTATION_FUNCTIONS

#[cfg(test)]
mod observations {
    use super::*;
    use context::GuestState;
    fn observe(scenario: Scenario, normal: bool, other_live: bool) -> Stop {
        NORMAL.store(normal, Ordering::Relaxed); lifecycle::reset(other_live); workspace::reset();
        SCENARIO.with(|s| *s.borrow_mut() = scenario); TRACE.with(|t| *t.borrow_mut() = Trace::default());
        let stopped = std::panic::catch_unwind(|| unsafe { run_rotation() }).expect_err("original loop must reach a recorded boundary");
        *stopped.downcast::<Stop>().expect("unexpected panic from original function")
    }
    #[test]
    fn verify_last_srst_closes_without_done_guest_entry() {
        assert_eq!(observe(Scenario::LastSrst, false, false), Stop::Halted);
        TRACE.with(|t| { let t = t.borrow(); assert_eq!(t.entries, vec![(0, GuestState::Running { hart: 0 }), (2, GuestState::Running { hart: 0 })]); assert_eq!((t.resets, t.stops), (1, 1)); println!("observed={t:?}"); });
        assert_eq!(lifecycle::ctx(0).unwrap().state, GuestState::Done);
        assert_eq!(lifecycle::ctx(2).unwrap().state, GuestState::Done);
    }
    #[test]
    fn verify_second_srst_selects_other_ready_guest() {
        assert_eq!(observe(Scenario::OtherReady, false, true), Stop::ObservationBoundary);
        TRACE.with(|t| { let t = t.borrow(); assert_eq!(t.entries[2], (1, GuestState::Running { hart: 0 })); assert_eq!(t.resets, 0); println!("observed={t:?}"); });
        assert_eq!(lifecycle::ctx(2).unwrap().state, GuestState::Done);
    }
    #[test]
    fn verify_last_termination_closes_without_reentry() {
        assert_eq!(observe(Scenario::Terminate, false, false), Stop::Halted);
        TRACE.with(|t| { let t = t.borrow(); assert_eq!(t.entries.len(), 1); assert_eq!((t.resets, t.stops), (1, 1)); println!("observed={t:?}"); });
    }
    #[test]
    fn normal_srst_closes_all_without_reentry() {
        assert_eq!(observe(Scenario::NormalSrst, true, true), Stop::Halted);
        TRACE.with(|t| { let t = t.borrow(); assert_eq!(t.entries.len(), 1); assert_eq!(t.resets, 1); println!("observed={t:?}"); });
        assert_eq!(lifecycle::ctx(0).unwrap().state, GuestState::Done);
        assert_eq!(lifecycle::ctx(1).unwrap().state, GuestState::Done);
    }
    #[test]
    fn single_ready_timer_none_legitimately_resumes_current() {
        assert_eq!(observe(Scenario::SingleTimer, false, false), Stop::ObservationBoundary);
        TRACE.with(|t| { let t = t.borrow(); assert_eq!(t.entries, vec![(0, GuestState::Running { hart: 0 }); 2]); assert_eq!(t.timers, vec![100]); println!("observed={t:?}"); });
    }
    #[test]
    fn single_ready_stip_none_legitimately_resumes_current() {
        assert_eq!(observe(Scenario::SingleStip, false, false), Stop::ObservationBoundary);
        TRACE.with(|t| { let t = t.borrow(); assert_eq!(t.entries, vec![(0, GuestState::Running { hart: 0 }); 2]); assert_eq!(t.timers, vec![u64::MAX]); println!("observed={t:?}"); });
    }
    #[test]
    fn verify_b_ready_window_closes_before_extra_entry() {
        assert_eq!(observe(Scenario::BReadyWindow, false, false), Stop::Halted);
        TRACE.with(|t| { let t = t.borrow(); assert_eq!(t.entries.len(), 6); assert_eq!(t.resets, 1); assert!(t.entries.iter().all(|(_, s)| s.is_live())); println!("observed={t:?}"); });
    }
}
