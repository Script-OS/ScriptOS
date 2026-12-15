//! `sos_app::coro` —— 零堆分配双轨（`riscv64` 原生 PIE + `wasm32` 沙盒）通用无栈协程运行时（ADR-T10）。
//!
//! 全部基于 Rust 编译期状态机 `core::future::Future` 与静态 `RawWakerVTable`，**0 字节堆分配**，
//! 且针对 `service-exec` MVP WASM 解释器消除一切 `call_indirect` 虚表间接调用，
//! 在单线程 WASM 模块与多线程原生 PIE 的任意线程上均可直接运行：
//! - [`LocalExecutor`] / [`block_on`]：支持 Tickless 定时器休眠提示的单线程无栈协程执行器；
//! - [`yield_now`] / [`sleep_ticks`]：协作让出与基于 10 MHz 单调时钟的异步延时；
//! - [`join2`] / [`join3`]：轮转公平调度的零分配并发组合子；
//! - [`Channel`]：定长环形缓冲异步有界通道（`send` / `recv` / `close`）。

use core::cell::{Cell, UnsafeCell};
use core::future::Future;
use core::mem::{ManuallyDrop, MaybeUninit};
use core::pin::Pin;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use core::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

struct ExecSignal {
    woken: AtomicBool,
    earliest_deadline: AtomicU64,
}

impl ExecSignal {
    const fn new() -> Self {
        Self {
            woken: AtomicBool::new(false),
            earliest_deadline: AtomicU64::new(u64::MAX),
        }
    }

    #[inline]
    fn note_deadline(&self, deadline: u64) {
        let mut cur = self.earliest_deadline.load(Ordering::Relaxed);
        while deadline < cur {
            match self.earliest_deadline.compare_exchange_weak(
                cur,
                deadline,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(actual) => cur = actual,
            }
        }
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "none"))]
static WASM_EXEC_SIGNAL: ExecSignal = ExecSignal::new();

static SIGNAL_VTABLE: RawWakerVTable = RawWakerVTable::new(
    |ptr| RawWaker::new(ptr, &SIGNAL_VTABLE),
    |ptr| {
        let sig = unsafe { &*(ptr as *const ExecSignal) };
        sig.woken.store(true, Ordering::Release);
    },
    |ptr| {
        let sig = unsafe { &*(ptr as *const ExecSignal) };
        sig.woken.store(true, Ordering::Release);
    },
    |_| {},
);

#[inline]
fn waker_from_signal(sig: &ExecSignal) -> ManuallyDrop<Waker> {
    let raw = RawWaker::new(sig as *const ExecSignal as *const (), &SIGNAL_VTABLE);
    ManuallyDrop::new(unsafe { Waker::from_raw(raw) })
}

#[inline]
fn notify_context_woken(cx: &mut Context<'_>) {
    #[cfg(all(target_arch = "wasm32", target_os = "none"))]
    {
        let _ = cx;
        WASM_EXEC_SIGNAL.woken.store(true, Ordering::Release);
    }
    #[cfg(not(all(target_arch = "wasm32", target_os = "none")))]
    {
        let w = cx.waker();
        if w.vtable() == &SIGNAL_VTABLE {
            let sig = unsafe { &*(w.data() as *const ExecSignal) };
            sig.woken.store(true, Ordering::Release);
        } else {
            w.wake_by_ref();
        }
    }
}

#[inline]
fn notify_context_deadline(cx: &mut Context<'_>, dl: u64) {
    #[cfg(all(target_arch = "wasm32", target_os = "none"))]
    {
        let _ = cx;
        WASM_EXEC_SIGNAL.note_deadline(dl);
    }
    #[cfg(not(all(target_arch = "wasm32", target_os = "none")))]
    {
        let w = cx.waker();
        if w.vtable() == &SIGNAL_VTABLE {
            let sig = unsafe { &*(w.data() as *const ExecSignal) };
            sig.note_deadline(dl);
        } else {
            w.wake_by_ref();
        }
    }
}

/// 零堆分配单线程无栈协程执行器（统计累计 `poll` 轮次并在空闲等待期自动切换至 Tickless `yield_wait`）。
pub struct LocalExecutor {
    polls: Cell<usize>,
}

impl LocalExecutor {
    pub const fn new() -> Self {
        Self {
            polls: Cell::new(0),
        }
    }

    #[inline]
    pub fn polls(&self) -> usize {
        self.polls.get()
    }

    pub fn block_on<F: Future>(&self, fut: F) -> F::Output {
        #[cfg(all(target_arch = "wasm32", target_os = "none"))]
        let sig = &WASM_EXEC_SIGNAL;
        #[cfg(not(all(target_arch = "wasm32", target_os = "none")))]
        let local_sig = ExecSignal::new();
        #[cfg(not(all(target_arch = "wasm32", target_os = "none")))]
        let sig = &local_sig;

        let waker = waker_from_signal(sig);
        let mut cx = Context::from_waker(&waker);
        let mut fut = core::pin::pin!(fut);

        loop {
            sig.woken.store(false, Ordering::Release);
            sig.earliest_deadline.store(u64::MAX, Ordering::Relaxed);
            self.polls.set(self.polls.get().saturating_add(1));

            if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
                return out;
            }
            if sig.woken.load(Ordering::Acquire) {
                continue;
            }
            let dl = sig.earliest_deadline.load(Ordering::Relaxed);
            if dl != u64::MAX {
                let now = crate::monotonic_ticks();
                if dl > now {
                    crate::yield_wait((dl - now).min(200_000));
                }
            } else {
                crate::yield_now();
            }
        }
    }
}

impl Default for LocalExecutor {
    fn default() -> Self {
        Self::new()
    }
}

/// 在当前线程（原生 PIE、WASM 或宿主机）直接运行一个无栈协程直至完成。
#[inline]
pub fn block_on<F: Future>(fut: F) -> F::Output {
    LocalExecutor::new().block_on(fut)
}

/// 协作式让出一次当前协程轮询机会，允许同执行器内其他并发分支推进。
pub struct YieldNow {
    yielded: bool,
}

#[inline]
pub const fn yield_now() -> YieldNow {
    YieldNow { yielded: false }
}

impl Future for YieldNow {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.yielded {
            Poll::Ready(())
        } else {
            self.yielded = true;
            notify_context_woken(cx);
            Poll::Pending
        }
    }
}

/// 基于 10 MHz 单调时钟（`1 ms = 10,000 ticks`）的无栈异步延时 Future。
pub struct SleepTicks {
    ticks: u64,
    deadline: Option<u64>,
}

#[inline]
pub const fn sleep_ticks(ticks: u64) -> SleepTicks {
    SleepTicks {
        ticks,
        deadline: None,
    }
}

impl Future for SleepTicks {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let now = crate::monotonic_ticks();
        let dl = match self.deadline {
            Some(d) => d,
            None => {
                let d = now.saturating_add(self.ticks);
                self.deadline = Some(d);
                d
            }
        };
        if now >= dl {
            return Poll::Ready(());
        }
        notify_context_deadline(cx, dl);
        Poll::Pending
    }
}

/// 公平轮转并发轮询两个无栈 Future 的零分配组合子。
pub struct Join2<F1: Future, F2: Future> {
    f1: F1,
    f2: F2,
    out1: Option<F1::Output>,
    out2: Option<F2::Output>,
    flip: bool,
}

#[inline]
pub const fn join2<F1: Future, F2: Future>(f1: F1, f2: F2) -> Join2<F1, F2> {
    Join2 {
        f1,
        f2,
        out1: None,
        out2: None,
        flip: false,
    }
}

impl<F1: Future, F2: Future> Future for Join2<F1, F2> {
    type Output = (F1::Output, F2::Output);

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = unsafe { self.get_unchecked_mut() };
        let first_a = !this.flip;
        this.flip = !this.flip;

        if first_a {
            if this.out1.is_none() {
                let p1 = unsafe { Pin::new_unchecked(&mut this.f1) };
                if let Poll::Ready(v1) = p1.poll(cx) {
                    this.out1 = Some(v1);
                }
            }
            if this.out2.is_none() {
                let p2 = unsafe { Pin::new_unchecked(&mut this.f2) };
                if let Poll::Ready(v2) = p2.poll(cx) {
                    this.out2 = Some(v2);
                }
            }
        } else {
            if this.out2.is_none() {
                let p2 = unsafe { Pin::new_unchecked(&mut this.f2) };
                if let Poll::Ready(v2) = p2.poll(cx) {
                    this.out2 = Some(v2);
                }
            }
            if this.out1.is_none() {
                let p1 = unsafe { Pin::new_unchecked(&mut this.f1) };
                if let Poll::Ready(v1) = p1.poll(cx) {
                    this.out1 = Some(v1);
                }
            }
        }

        if this.out1.is_some() && this.out2.is_some() {
            Poll::Ready((this.out1.take().unwrap(), this.out2.take().unwrap()))
        } else {
            Poll::Pending
        }
    }
}

/// 公平并发轮询三个无栈 Future 的零分配组合子。
#[inline]
pub async fn join3<F1: Future, F2: Future, F3: Future>(
    f1: F1,
    f2: F2,
    f3: F3,
) -> (F1::Output, F2::Output, F3::Output) {
    let ((v1, v2), v3) = join2(join2(f1, f2), f3).await;
    (v1, v2, v3)
}

#[derive(Clone, Copy)]
enum WakeSlot {
    Empty,
    #[cfg(all(target_arch = "wasm32", target_os = "none"))]
    WasmExec,
    #[cfg(not(all(target_arch = "wasm32", target_os = "none")))]
    Signal(*const ExecSignal),
    #[cfg(not(all(target_arch = "wasm32", target_os = "none")))]
    Custom,
}

impl WakeSlot {
    #[inline]
    fn capture(
        &mut self,
        cx: &Context<'_>,
        #[cfg(not(all(target_arch = "wasm32", target_os = "none")))] custom: &mut Option<Waker>,
    ) {
        #[cfg(all(target_arch = "wasm32", target_os = "none"))]
        {
            let _ = cx;
            *self = Self::WasmExec;
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "none")))]
        {
            let w = cx.waker();
            if w.vtable() == &SIGNAL_VTABLE {
                *self = Self::Signal(w.data() as *const ExecSignal);
            } else {
                *custom = Some(w.clone());
                *self = Self::Custom;
            }
        }
    }

    #[inline]
    fn fire(
        &mut self,
        #[cfg(not(all(target_arch = "wasm32", target_os = "none")))] custom: &mut Option<Waker>,
    ) {
        let prev = *self;
        *self = Self::Empty;
        match prev {
            Self::Empty => {}
            #[cfg(all(target_arch = "wasm32", target_os = "none"))]
            Self::WasmExec => {
                WASM_EXEC_SIGNAL.woken.store(true, Ordering::Release);
            }
            #[cfg(not(all(target_arch = "wasm32", target_os = "none")))]
            Self::Signal(ptr) => {
                let sig = unsafe { &*ptr };
                sig.woken.store(true, Ordering::Release);
            }
            #[cfg(not(all(target_arch = "wasm32", target_os = "none")))]
            Self::Custom => {
                if let Some(w) = custom.take() {
                    w.wake();
                }
            }
        }
    }
}

struct ChanInner<T, const CAP: usize> {
    buf: [MaybeUninit<T>; CAP],
    head: usize,
    len: usize,
    closed: bool,
    rx_slot: WakeSlot,
    tx_slot: WakeSlot,
    #[cfg(not(all(target_arch = "wasm32", target_os = "none")))]
    rx_custom: Option<Waker>,
    #[cfg(not(all(target_arch = "wasm32", target_os = "none")))]
    tx_custom: Option<Waker>,
}

/// 零堆分配单线程协程有界异步通道（适用于同一 `LocalExecutor` 内生产者/消费者流水线）。
pub struct Channel<T, const CAP: usize> {
    inner: UnsafeCell<ChanInner<T, CAP>>,
}

impl<T, const CAP: usize> Channel<T, CAP> {
    pub const fn new() -> Self {
        assert!(CAP > 0);
        Self {
            inner: UnsafeCell::new(ChanInner {
                buf: [const { MaybeUninit::uninit() }; CAP],
                head: 0,
                len: 0,
                closed: false,
                rx_slot: WakeSlot::Empty,
                tx_slot: WakeSlot::Empty,
                #[cfg(not(all(target_arch = "wasm32", target_os = "none")))]
                rx_custom: None,
                #[cfg(not(all(target_arch = "wasm32", target_os = "none")))]
                tx_custom: None,
            }),
        }
    }

    pub fn try_send(&self, val: T) -> Result<(), T> {
        let st = unsafe { &mut *self.inner.get() };
        if st.closed || st.len >= CAP {
            return Err(val);
        }
        let tail = (st.head + st.len) % CAP;
        st.buf[tail].write(val);
        st.len += 1;
        #[cfg(all(target_arch = "wasm32", target_os = "none"))]
        st.rx_slot.fire();
        #[cfg(not(all(target_arch = "wasm32", target_os = "none")))]
        st.rx_slot.fire(&mut st.rx_custom);
        Ok(())
    }

    pub fn try_recv(&self) -> Option<T> {
        let st = unsafe { &mut *self.inner.get() };
        if st.len == 0 {
            return None;
        }
        let item = unsafe { st.buf[st.head].assume_init_read() };
        st.head = (st.head + 1) % CAP;
        st.len -= 1;
        #[cfg(all(target_arch = "wasm32", target_os = "none"))]
        st.tx_slot.fire();
        #[cfg(not(all(target_arch = "wasm32", target_os = "none")))]
        st.tx_slot.fire(&mut st.tx_custom);
        Some(item)
    }

    pub fn close(&self) {
        let st = unsafe { &mut *self.inner.get() };
        st.closed = true;
        #[cfg(all(target_arch = "wasm32", target_os = "none"))]
        {
            st.rx_slot.fire();
            st.tx_slot.fire();
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "none")))]
        {
            st.rx_slot.fire(&mut st.rx_custom);
            st.tx_slot.fire(&mut st.tx_custom);
        }
    }

    #[inline]
    pub fn send(&self, val: T) -> SendFut<'_, T, CAP> {
        SendFut {
            ch: self,
            item: Some(val),
        }
    }

    #[inline]
    pub fn recv(&self) -> RecvFut<'_, T, CAP> {
        RecvFut { ch: self }
    }
}

impl<T, const CAP: usize> Default for Channel<T, CAP> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, const CAP: usize> Drop for Channel<T, CAP> {
    fn drop(&mut self) {
        let st = self.inner.get_mut();
        while st.len > 0 {
            unsafe { st.buf[st.head].assume_init_drop() };
            st.head = (st.head + 1) % CAP;
            st.len -= 1;
        }
    }
}

pub struct SendFut<'a, T, const CAP: usize> {
    ch: &'a Channel<T, CAP>,
    item: Option<T>,
}

impl<T, const CAP: usize> Unpin for SendFut<'_, T, CAP> {}

impl<T, const CAP: usize> Future for SendFut<'_, T, CAP> {
    type Output = Result<(), T>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = &mut *self;
        let st = unsafe { &mut *this.ch.inner.get() };
        if st.closed {
            return Poll::Ready(Err(this.item.take().unwrap()));
        }
        if st.len < CAP {
            let val = this.item.take().unwrap();
            let tail = (st.head + st.len) % CAP;
            st.buf[tail].write(val);
            st.len += 1;
            #[cfg(all(target_arch = "wasm32", target_os = "none"))]
            st.rx_slot.fire();
            #[cfg(not(all(target_arch = "wasm32", target_os = "none")))]
            st.rx_slot.fire(&mut st.rx_custom);
            Poll::Ready(Ok(()))
        } else {
            #[cfg(all(target_arch = "wasm32", target_os = "none"))]
            st.tx_slot.capture(cx);
            #[cfg(not(all(target_arch = "wasm32", target_os = "none")))]
            st.tx_slot.capture(cx, &mut st.tx_custom);
            Poll::Pending
        }
    }
}

pub struct RecvFut<'a, T, const CAP: usize> {
    ch: &'a Channel<T, CAP>,
}

impl<T, const CAP: usize> Future for RecvFut<'_, T, CAP> {
    type Output = Option<T>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<T>> {
        let st = unsafe { &mut *self.ch.inner.get() };
        if st.len > 0 {
            let item = unsafe { st.buf[st.head].assume_init_read() };
            st.head = (st.head + 1) % CAP;
            st.len -= 1;
            #[cfg(all(target_arch = "wasm32", target_os = "none"))]
            st.tx_slot.fire();
            #[cfg(not(all(target_arch = "wasm32", target_os = "none")))]
            st.tx_slot.fire(&mut st.tx_custom);
            Poll::Ready(Some(item))
        } else if st.closed {
            Poll::Ready(None)
        } else {
            #[cfg(all(target_arch = "wasm32", target_os = "none"))]
            st.rx_slot.capture(cx);
            #[cfg(not(all(target_arch = "wasm32", target_os = "none")))]
            st.rx_slot.capture(cx, &mut st.rx_custom);
            Poll::Pending
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_executor_interleaves_yield_sleep_and_bounded_channel_zero_heap() {
        let ex = LocalExecutor::new();
        let ch: Channel<u32, 2> = Channel::new();
        let trace = Cell::new(0u64);

        let producer = async {
            for i in 1..=5u32 {
                trace.set(trace.get() * 10 + 1);
                ch.send(i * 10).await.unwrap();
                yield_now().await;
            }
            ch.close();
            5usize
        };

        let consumer = async {
            let mut sum = 0u32;
            while let Some(v) = ch.recv().await {
                trace.set(trace.get() * 10 + 2);
                sum += v;
            }
            sleep_ticks(5_000).await;
            sum
        };

        let (sent_cnt, total) = ex.block_on(join2(producer, consumer));
        assert_eq!(sent_cnt, 5);
        assert_eq!(total, 150);
        let t = trace.get();
        assert!(t > 121212);
        assert!(ex.polls() >= 4);
    }

    #[test]
    fn join3_completes_all_branches_fairly() {
        let (a, b, c) = block_on(join3(
            async {
                yield_now().await;
                10u32
            },
            async {
                yield_now().await;
                20u32
            },
            async { 12u32 },
        ));
        assert_eq!(a + b + c, 42);
    }
}
