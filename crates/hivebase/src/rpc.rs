//! S2-4：跨 hart RPC（请求槽 + kick + 忙等）。
//!
//! 决策 hart = 全局 init hart（R11；QEMU 竞速下不一定是 0）。
//! 同 hart 调用 = 本地 dispatch。其它 hart 写本槽 → `kick_hart` → 忙等 DONE。
//! `-smp 1` 只有 init hart，路径 = 本地，VERIFY 零变化。
//! 副 hart 仍不进 `run_rotation`；本批验收 = boot 后 ping 往返。

use crate::console::putstr_record;
use crate::context::{this_hart, MAX_HARTS};
use crate::mp::{init_hart_id, kick_hart, secondary_started};
use core::sync::atomic::{AtomicUsize, Ordering};

const IDLE: usize = 0;
const REQ: usize = 1;
const DONE: usize = 2;

/// 副 hart ping（echo 调用方 hartid）。
pub const OP_PING: usize = 0x5324_0001;
/// WS12 转发（a0=op、a1=id、a2=reserved）。
pub const OP_WS: usize = 0x5753_3132;

struct Slot {
    state: AtomicUsize,
    op: AtomicUsize,
    a0: AtomicUsize,
    a1: AtomicUsize,
    a2: AtomicUsize,
    r0: AtomicUsize,
    r1: AtomicUsize,
}

impl Slot {
    const fn idle() -> Self {
        Self {
            state: AtomicUsize::new(IDLE),
            op: AtomicUsize::new(0),
            a0: AtomicUsize::new(0),
            a1: AtomicUsize::new(0),
            a2: AtomicUsize::new(0),
            r0: AtomicUsize::new(0),
            r1: AtomicUsize::new(0),
        }
    }
}

static SLOTS: [Slot; MAX_HARTS] = [Slot::idle(), Slot::idle(), Slot::idle(), Slot::idle()];

static PING_SEEN: AtomicUsize = AtomicUsize::new(0);

fn local_dispatch(op: usize, a0: usize, a1: usize, a2: usize) -> (usize, usize) {
    match op {
        OP_PING => {
            PING_SEEN.fetch_add(1, Ordering::Release);
            (OP_PING, a0)
        }
        OP_WS => crate::workspace::ws_dispatch(a0, a1, a2),
        _ => (usize::MAX, 0),
    }
}

/// 调用决策 hart。本 hart 即决策 hart → 本地。
pub fn call(op: usize, a0: usize, a1: usize, a2: usize) -> (usize, usize) {
    let me = this_hart();
    let dest = init_hart_id();
    if me == dest || dest == usize::MAX || me >= MAX_HARTS {
        return local_dispatch(op, a0, a1, a2);
    }
    let s = &SLOTS[me];
    s.op.store(op, Ordering::Relaxed);
    s.a0.store(a0, Ordering::Relaxed);
    s.a1.store(a1, Ordering::Relaxed);
    s.a2.store(a2, Ordering::Relaxed);
    s.state.store(REQ, Ordering::Release);
    kick_hart(dest);
    loop {
        if s.state.load(Ordering::Acquire) == DONE {
            let r0 = s.r0.load(Ordering::Relaxed);
            let r1 = s.r1.load(Ordering::Relaxed);
            s.state.store(IDLE, Ordering::Release);
            return (r0, r1);
        }
        core::hint::spin_loop();
    }
}

/// 决策 hart 排空请求槽。其它 hart 调用是 no-op。
pub fn poll() {
    if this_hart() != init_hart_id() {
        return;
    }
    for s in &SLOTS {
        if s.state.load(Ordering::Acquire) != REQ {
            continue;
        }
        let (r0, r1) = local_dispatch(
            s.op.load(Ordering::Relaxed),
            s.a0.load(Ordering::Relaxed),
            s.a1.load(Ordering::Relaxed),
            s.a2.load(Ordering::Relaxed),
        );
        s.r0.store(r0, Ordering::Relaxed);
        s.r1.store(r1, Ordering::Relaxed);
        s.state.store(DONE, Ordering::Release);
    }
}

/// init hart 在进 `run_rotation` 前给**全部**副 hart ping 一个窗口。
/// `-smp 2` 只需 1 发；`-smp 4` 三副 hart 齐 ping 才返回——过早返回
/// 会让未完成的 `call` 永久卡在 DONE（决策 hart 已离开 poll）。
pub fn serve_boot_ping() -> bool {
    let need = secondary_started();
    if need == 0 {
        return crate::mp::online_complete();
    }
    for _ in 0..16_000_000 {
        poll();
        if PING_SEEN.load(Ordering::Acquire) >= need {
            return crate::mp::online_complete();
        }
        core::hint::spin_loop();
    }
    false
}

/// 副 hart：对本决策 hart 发 ping，打印往返行。
pub fn prove_rpc(hartid: usize) {
    let (r0, r1) = call(OP_PING, hartid, 0, 0);
    if r0 == OP_PING && r1 == hartid {
        match hartid {
            0 => putstr_record("[hivebase] S2-4 rpc hart 0 ok\n"),
            1 => putstr_record("[hivebase] S2-4 rpc hart 1 ok\n"),
            2 => putstr_record("[hivebase] S2-4 rpc hart 2 ok\n"),
            3 => putstr_record("[hivebase] S2-4 rpc hart 3 ok\n"),
            _ => putstr_record("[hivebase] S2-4 rpc hart ? ok\n"),
        }
    } else {
        putstr_record("[hivebase] S2-4 rpc FAIL\n");
    }
}
