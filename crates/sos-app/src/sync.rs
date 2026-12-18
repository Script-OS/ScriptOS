//! `sos_app::sync` —— 基于 `SYSCALL_FUTEX(28)` 的零堆分配用户态同步原语（ADR-T10）。
//!
//! 包含：
//! - [`FutexMutex`] / [`FutexMutexGuard`]：三态零系统调用快路径互斥锁；
//! - [`FutexCondvar`]：序列号条件变量（`notify_all` 在 `riscv64` 上经 `FUTEX_OP_REQUEUE` 消除广播惊群）；
//! - [`Parker`]：单线程阻塞/跨线程唤醒门闩（支持 Tickless 超时等待）。

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicU32, Ordering};

const UNLOCKED: u32 = 0;
const LOCKED_UNCONTENDED: u32 = 1;
const LOCKED_CONTENDED: u32 = 2;

const PARK_EMPTY: u32 = 0;
const PARK_PARKED: u32 = 1;
const PARK_NOTIFIED: u32 = 2;

#[cfg(not(target_os = "none"))]
mod host_futex {
    use core::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Condvar, Mutex, OnceLock};
    use std::time::{Duration, Instant};

    static HUB: OnceLock<(Mutex<u64>, Condvar)> = OnceLock::new();

    fn hub() -> &'static (Mutex<u64>, Condvar) {
        HUB.get_or_init(|| (Mutex::new(0), Condvar::new()))
    }

    pub fn wait(word: &AtomicU32, expected: u32, timeout_ticks: u64) -> (shared::Error, usize) {
        let (mtx, cv) = hub();
        let guard = mtx.lock().unwrap();
        if word.load(Ordering::SeqCst) != expected {
            return (shared::Error::Success, shared::FUTEX_WAIT_MISMATCH);
        }
        if timeout_ticks == 0 {
            let _g = cv.wait(guard).unwrap();
            (shared::Error::Success, shared::FUTEX_WAIT_WOKEN)
        } else {
            let dur = Duration::from_nanos(timeout_ticks.saturating_mul(100));
            let start = Instant::now();
            let (_g, res) = cv.wait_timeout(guard, dur).unwrap();
            if res.timed_out() || start.elapsed() >= dur {
                (shared::Error::NoData, 0)
            } else {
                (shared::Error::Success, shared::FUTEX_WAIT_WOKEN)
            }
        }
    }

    pub fn wake(max_wake: usize) -> usize {
        let (mtx, cv) = hub();
        let mut g = mtx.lock().unwrap();
        *g = g.wrapping_add(1);
        cv.notify_all();
        max_wake
    }
}

#[inline]
fn raw_futex_wait(word: &AtomicU32, expected: u32, timeout_ticks: u64) -> (shared::Error, usize) {
    #[cfg(all(target_arch = "riscv64", target_os = "none"))]
    {
        sos_services::syscall::futex_wait(word.as_ptr() as *const u32, expected, timeout_ticks)
    }
    #[cfg(not(target_os = "none"))]
    {
        host_futex::wait(word, expected, timeout_ticks)
    }
    #[cfg(all(target_arch = "wasm32", target_os = "none"))]
    {
        let _ = timeout_ticks;
        if word.load(Ordering::Acquire) != expected {
            (shared::Error::Success, shared::FUTEX_WAIT_MISMATCH)
        } else {
            crate::yield_now();
            (shared::Error::NoData, 0)
        }
    }
}

#[inline]
fn raw_futex_wake(word: &AtomicU32, max_wake: usize) -> usize {
    #[cfg(all(target_arch = "riscv64", target_os = "none"))]
    {
        sos_services::syscall::futex_wake(word.as_ptr() as *const u32, max_wake).1
    }
    #[cfg(not(target_os = "none"))]
    {
        let _ = word;
        host_futex::wake(max_wake)
    }
    #[cfg(all(target_arch = "wasm32", target_os = "none"))]
    {
        let _ = (word, max_wake);
        0
    }
}

#[inline]
fn raw_futex_requeue(src: &AtomicU32, dst: &AtomicU32, wake_n: usize, move_n: usize) -> usize {
    #[cfg(all(target_arch = "riscv64", target_os = "none"))]
    {
        sos_services::syscall::futex_requeue(
            src.as_ptr() as *const u32,
            dst.as_ptr() as *const u32,
            wake_n,
            move_n,
        )
        .1
    }
    #[cfg(not(all(target_arch = "riscv64", target_os = "none")))]
    {
        let _ = (dst, move_n);
        raw_futex_wake(src, wake_n.saturating_add(move_n))
    }
}

/// 4 字节头部三态零系统调用快路径用户态互斥锁。
pub struct FutexMutex<T> {
    state: AtomicU32,
    requeued: AtomicU32,
    data: UnsafeCell<T>,
}

unsafe impl<T: Send> Send for FutexMutex<T> {}
unsafe impl<T: Send> Sync for FutexMutex<T> {}

impl<T> FutexMutex<T> {
    pub const fn new(val: T) -> Self {
        Self {
            state: AtomicU32::new(UNLOCKED),
            requeued: AtomicU32::new(0),
            data: UnsafeCell::new(val),
        }
    }

    #[inline]
    pub fn try_lock(&self) -> Option<FutexMutexGuard<'_, T>> {
        self.state
            .compare_exchange(
                UNLOCKED,
                LOCKED_UNCONTENDED,
                Ordering::Acquire,
                Ordering::Relaxed,
            )
            .ok()
            .map(|_| FutexMutexGuard { mutex: self })
    }

    #[inline]
    pub fn lock(&self) -> FutexMutexGuard<'_, T> {
        if let Err(c) = self.state.compare_exchange(
            UNLOCKED,
            LOCKED_UNCONTENDED,
            Ordering::Acquire,
            Ordering::Relaxed,
        ) {
            self.lock_slow(c, false);
        }
        FutexMutexGuard { mutex: self }
    }

    #[cold]
    fn lock_slow(&self, mut c: u32, force_contended: bool) {
        if force_contended || c != LOCKED_CONTENDED {
            c = self.state.swap(LOCKED_CONTENDED, Ordering::Acquire);
        }
        while c != UNLOCKED {
            let _ = raw_futex_wait(&self.state, LOCKED_CONTENDED, 0);
            c = self.state.swap(LOCKED_CONTENDED, Ordering::Acquire);
        }
    }

    #[inline]
    fn unlock(&self) {
        let had_requeued = self.requeued.swap(0, Ordering::AcqRel) != 0;
        let prev = self.state.swap(UNLOCKED, Ordering::Release);
        if prev == LOCKED_CONTENDED || had_requeued {
            let _ = raw_futex_wake(&self.state, 1);
        }
    }
}

pub struct FutexMutexGuard<'a, T> {
    mutex: &'a FutexMutex<T>,
}

impl<T> Deref for FutexMutexGuard<'_, T> {
    type Target = T;
    #[inline]
    fn deref(&self) -> &T {
        unsafe { &*self.mutex.data.get() }
    }
}

impl<T> DerefMut for FutexMutexGuard<'_, T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut T {
        unsafe { &mut *self.mutex.data.get() }
    }
}

impl<T> Drop for FutexMutexGuard<'_, T> {
    #[inline]
    fn drop(&mut self) {
        self.mutex.unlock();
    }
}

/// 4 字节序列号条件变量，支持单唤醒、无惊群 `requeue` 广播与 Tickless 超时等待。
pub struct FutexCondvar {
    seq: AtomicU32,
}

impl FutexCondvar {
    pub const fn new() -> Self {
        Self {
            seq: AtomicU32::new(0),
        }
    }

    /// 原子释放 `guard` 并阻塞等待通知；被唤醒后重新获取互斥锁并返回（可能存在伪唤醒，调用方应在 `while !pred` 中使用）。
    pub fn wait<'a, T>(&self, guard: FutexMutexGuard<'a, T>) -> FutexMutexGuard<'a, T> {
        let mutex = guard.mutex;
        let cur_seq = self.seq.load(Ordering::Acquire);
        drop(guard);
        let _ = raw_futex_wait(&self.seq, cur_seq, 0);
        // 若由 `notify_all_on` 经 `FUTEX_OP_REQUEUE` 转移至 `mutex.state` 后被唤醒，保持 `LOCKED_CONTENDED` 以链式唤醒后续等待者。
        let force_contended = mutex.requeued.load(Ordering::Acquire) != 0;
        if force_contended {
            mutex.lock_slow(LOCKED_CONTENDED, true);
            FutexMutexGuard { mutex }
        } else {
            mutex.lock()
        }
    }

    /// 带 Tickless 超时（`timeout_ticks`，10 MHz 时钟下 1 ms = 10,000 ticks）的条件等待；返回 `(guard, timed_out)`。
    pub fn wait_timeout_ticks<'a, T>(
        &self,
        guard: FutexMutexGuard<'a, T>,
        timeout_ticks: u64,
    ) -> (FutexMutexGuard<'a, T>, bool) {
        if timeout_ticks == 0 {
            return (self.wait(guard), false);
        }
        let mutex = guard.mutex;
        let cur_seq = self.seq.load(Ordering::Acquire);
        drop(guard);
        let (err, _) = raw_futex_wait(&self.seq, cur_seq, timeout_ticks);
        let timed_out = err == shared::Error::NoData && self.seq.load(Ordering::Acquire) == cur_seq;
        let force_contended = mutex.requeued.load(Ordering::Acquire) != 0;
        let guard = if force_contended {
            mutex.lock_slow(LOCKED_CONTENDED, true);
            FutexMutexGuard { mutex }
        } else {
            mutex.lock()
        };
        (guard, timed_out)
    }

    #[inline]
    pub fn notify_one(&self) {
        self.seq.fetch_add(1, Ordering::Release);
        let _ = raw_futex_wake(&self.seq, 1);
    }

    /// 唤醒全部等待线程；当传入关联 `mutex` 时使用 `FUTEX_OP_REQUEUE` 唤醒 1 个线程并将其余等待者转移到互斥锁队列，消除惊群效应。
    #[inline]
    pub fn notify_all_on<T>(&self, mutex: &FutexMutex<T>) {
        self.seq.fetch_add(1, Ordering::Release);
        mutex.requeued.store(1, Ordering::Release);
        let _ = raw_futex_requeue(&self.seq, &mutex.state, 1, shared::MAX_THREADS);
    }

    #[inline]
    pub fn notify_all(&self) {
        self.seq.fetch_add(1, Ordering::Release);
        let _ = raw_futex_wake(&self.seq, shared::MAX_THREADS);
    }
}

impl Default for FutexCondvar {
    fn default() -> Self {
        Self::new()
    }
}

/// 轻量级单令牌线程阻塞/唤醒器（`unpark` 可先于 `park` 调用且不丢通知）。
pub struct Parker {
    state: AtomicU32,
}

impl Parker {
    pub const fn new() -> Self {
        Self {
            state: AtomicU32::new(PARK_EMPTY),
        }
    }

    pub fn park(&self) {
        if self
            .state
            .compare_exchange(
                PARK_NOTIFIED,
                PARK_EMPTY,
                Ordering::Acquire,
                Ordering::Relaxed,
            )
            .is_ok()
        {
            return;
        }
        loop {
            match self.state.compare_exchange(
                PARK_EMPTY,
                PARK_PARKED,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {}
                Err(PARK_NOTIFIED) => {
                    if self
                        .state
                        .compare_exchange(
                            PARK_NOTIFIED,
                            PARK_EMPTY,
                            Ordering::Acquire,
                            Ordering::Relaxed,
                        )
                        .is_ok()
                    {
                        return;
                    }
                    continue;
                }
                Err(_) => {}
            }
            let _ = raw_futex_wait(&self.state, PARK_PARKED, 0);
            if self
                .state
                .compare_exchange(
                    PARK_NOTIFIED,
                    PARK_EMPTY,
                    Ordering::Acquire,
                    Ordering::Relaxed,
                )
                .is_ok()
            {
                return;
            }
        }
    }

    /// 带 Tickless 超时的 `park`：被 `unpark` 唤醒返回 `true`，超时返回 `false`。
    pub fn park_timeout_ticks(&self, timeout_ticks: u64) -> bool {
        if timeout_ticks == 0 {
            self.park();
            return true;
        }
        if self
            .state
            .compare_exchange(
                PARK_NOTIFIED,
                PARK_EMPTY,
                Ordering::Acquire,
                Ordering::Relaxed,
            )
            .is_ok()
        {
            return true;
        }
        if self
            .state
            .compare_exchange(
                PARK_EMPTY,
                PARK_PARKED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
        {
            return self
                .state
                .compare_exchange(
                    PARK_NOTIFIED,
                    PARK_EMPTY,
                    Ordering::Acquire,
                    Ordering::Relaxed,
                )
                .is_ok();
        }
        let _ = raw_futex_wait(&self.state, PARK_PARKED, timeout_ticks);
        match self.state.swap(PARK_EMPTY, Ordering::Acquire) {
            PARK_NOTIFIED => true,
            _ => false,
        }
    }

    #[inline]
    pub fn unpark(&self) {
        if self.state.swap(PARK_NOTIFIED, Ordering::Release) == PARK_PARKED {
            let _ = raw_futex_wake(&self.state, 1);
        }
    }
}

impl Default for Parker {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn futex_mutex_and_condvar_coordinate_producer_consumer_across_threads() {
        static QUEUE: FutexMutex<(u32, bool)> = FutexMutex::new((0, false));
        static CV: FutexCondvar = FutexCondvar::new();

        let consumers: std::vec::Vec<_> = (0..3)
            .map(|_| {
                std::thread::spawn(|| {
                    let mut g = QUEUE.lock();
                    while !g.1 {
                        g = CV.wait(g);
                    }
                    g.0
                })
            })
            .collect();

        {
            let mut g = QUEUE.lock();
            g.0 = 777;
            g.1 = true;
        }
        CV.notify_all_on(&QUEUE);

        for c in consumers {
            assert_eq!(c.join().unwrap(), 777);
        }
    }

    #[test]
    fn parker_preserves_early_unpark_and_handles_timeout() {
        let p = Parker::new();
        // Pre-notified park returns immediately without blocking!
        p.unpark();
        p.park();
        // Timeout returns false when no unpark arrives.
        assert!(!p.park_timeout_ticks(20_000)); // 2 ms
    }

    #[test]
    fn condvar_wait_timeout_ticks_chains_requeued_waiters_cleanly() {
        static TIMED_Q: FutexMutex<(u32, bool)> = FutexMutex::new((0, false));
        static TIMED_CV: FutexCondvar = FutexCondvar::new();

        let waiters: std::vec::Vec<_> = (0..4)
            .map(|_| {
                std::thread::spawn(|| {
                    let mut g = TIMED_Q.lock();
                    while !g.1 {
                        let (ng, _) = TIMED_CV.wait_timeout_ticks(g, 500_000); // 50 ms
                        g = ng;
                    }
                    g.0
                })
            })
            .collect();

        {
            let mut g = TIMED_Q.lock();
            g.0 = 4242;
            g.1 = true;
        }
        TIMED_CV.notify_all_on(&TIMED_Q);

        for w in waiters {
            assert_eq!(w.join().unwrap(), 4242);
        }
    }
}
