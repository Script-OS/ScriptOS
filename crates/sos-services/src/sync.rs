//! `sync` —— 4 字节零系统调用快路径用户态 `FutexLock` 与进程级同步 IPC 门闩（ADR-T10）。
//!
//! 状态机（Drepper "Futexes Are Tricky" 三态算法）：
//! - `0`：未加锁（Unlocked）；
//! - `1`：已加锁且无竞争等待者（Locked, uncontended）—— 加解锁纯用户态原子指令，**0 次 `ecall`**；
//! - `2`：已加锁且可能存在阻塞等待线程（Locked, contended）—— 解锁时调用 `SYSCALL_FUTEX(WAKE, 1)`。

use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicU32, Ordering};

const UNLOCKED: u32 = 0;
const LOCKED_UNCONTENDED: u32 = 1;
const LOCKED_CONTENDED: u32 = 2;

/// 4 字节轻量级互斥原语，可直接嵌入静态全局区（零堆分配）。
pub struct FutexLock {
    state: AtomicU32,
}

impl FutexLock {
    pub const fn new() -> Self {
        Self {
            state: AtomicU32::new(UNLOCKED),
        }
    }

    #[inline]
    pub fn try_lock(&self) -> Option<FutexLockGuard<'_>> {
        self.state
            .compare_exchange(
                UNLOCKED,
                LOCKED_UNCONTENDED,
                Ordering::Acquire,
                Ordering::Relaxed,
            )
            .ok()
            .map(|_| FutexLockGuard { lock: self })
    }

    #[inline]
    pub fn lock(&self) -> FutexLockGuard<'_> {
        if let Err(c) = self.state.compare_exchange(
            UNLOCKED,
            LOCKED_UNCONTENDED,
            Ordering::Acquire,
            Ordering::Relaxed,
        ) {
            self.lock_slow(c);
        }
        FutexLockGuard { lock: self }
    }

    #[cold]
    fn lock_slow(&self, mut c: u32) {
        if c != LOCKED_CONTENDED {
            c = self.state.swap(LOCKED_CONTENDED, Ordering::Acquire);
        }
        while c != UNLOCKED {
            futex_wait_word(&self.state, LOCKED_CONTENDED);
            c = self.state.swap(LOCKED_CONTENDED, Ordering::Acquire);
        }
    }

    #[inline]
    fn unlock(&self) {
        if self.state.swap(UNLOCKED, Ordering::Release) == LOCKED_CONTENDED {
            futex_wake_one(&self.state);
        }
    }
}

pub struct FutexLockGuard<'a> {
    lock: &'a FutexLock,
}

impl Drop for FutexLockGuard<'_> {
    #[inline]
    fn drop(&mut self) {
        self.lock.unlock();
    }
}

/// 保护带数据的 4 字节头部互斥容器（供系统服务客户端与 `sos-app` 共享底层机制）。
pub struct FutexMutex<T> {
    raw: FutexLock,
    data: core::cell::UnsafeCell<T>,
}

unsafe impl<T: Send> Send for FutexMutex<T> {}
unsafe impl<T: Send> Sync for FutexMutex<T> {}

impl<T> FutexMutex<T> {
    pub const fn new(val: T) -> Self {
        Self {
            raw: FutexLock::new(),
            data: core::cell::UnsafeCell::new(val),
        }
    }

    #[inline]
    pub fn lock(&self) -> FutexMutexGuard<'_, T> {
        let guard = self.raw.lock();
        FutexMutexGuard {
            _guard: guard,
            data: self.data.get(),
        }
    }

    #[inline]
    pub fn try_lock(&self) -> Option<FutexMutexGuard<'_, T>> {
        self.raw.try_lock().map(|guard| FutexMutexGuard {
            _guard: guard,
            data: self.data.get(),
        })
    }
}

pub struct FutexMutexGuard<'a, T> {
    _guard: FutexLockGuard<'a>,
    data: *mut T,
}

impl<T> Deref for FutexMutexGuard<'_, T> {
    type Target = T;
    #[inline]
    fn deref(&self) -> &T {
        unsafe { &*self.data }
    }
}

impl<T> DerefMut for FutexMutexGuard<'_, T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut T {
        unsafe { &mut *self.data }
    }
}

/// 进程级客户端同步 RPC 互斥锁：串行化同进程多线程对共享 `app_fs::WORK_VA` 数据面与单进程 `MessageQueue` 回复流的并发访问。
static PROCESS_RPC_LOCK: FutexLock = FutexLock::new();

#[inline]
pub fn rpc_lock() -> FutexLockGuard<'static> {
    PROCESS_RPC_LOCK.lock()
}

#[inline]
fn futex_wait_word(word: &AtomicU32, expected: u32) {
    #[cfg(target_arch = "riscv64")]
    {
        let _ = crate::syscall::futex_wait(word.as_ptr() as *const u32, expected, 0);
    }
    #[cfg(not(target_arch = "riscv64"))]
    {
        let _ = (word, expected);
        core::hint::spin_loop();
    }
}

#[inline]
fn futex_wake_one(word: &AtomicU32) {
    #[cfg(target_arch = "riscv64")]
    {
        let _ = crate::syscall::futex_wake(word.as_ptr() as *const u32, 1);
    }
    #[cfg(not(target_arch = "riscv64"))]
    {
        let _ = word;
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    #[test]
    fn futex_lock_and_mutex_serialize_concurrent_host_threads() {
        static COUNTER: FutexMutex<u64> = FutexMutex::new(0);
        let mut handles = std::vec::Vec::new();
        for _ in 0..4 {
            handles.push(std::thread::spawn(|| {
                for _ in 0..1000 {
                    let mut g = COUNTER.lock();
                    *g += 1;
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(*COUNTER.lock(), 4000);
    }
}
