//! 模拟低速渠道驱动（Task H，D16/D26 双驱动之二）。
//!
//! 语义（Forbidden Simplification ③ 禁止「只返回成功」——必须真实延迟/限速
//! + 真实指标）：
//! - **固定容量待发队列**（8 帧 × 2048B 回环缓冲，位于调用方提供的块内）；
//! - **rdtime 截止时间**：每帧最小延迟（min_delay_ticks）——帧入队后至少
//!   延迟该时长才可接收；
//! - **token bucket 限速**（rate_bps）：相邻帧的可用时刻间隔 =
//!   帧长 × TICKS_PER_SEC / rate_bps（字节成比例限速，禁 burst 绕过）。
//! - **时间源 = 注入 clock closure**（`fn() -> u64`；服务侧用 syscall 10 /
//!   rdtime；host 测试注入假时钟——规格「时间源 = 注入 closure」）。
//!
//! 参数确定性余量（pm 指标断言 virtio 吞吐 > simulated 吞吐的机器验证）：
//! rate = 384 B/s、min_delay = 1s、8 帧 × 1024B → simulated 轮 ≈ 1s +
//! 7×2.667s ≈ 19.7s → 吞吐 ≈ 3.3Kbps（0.42KiB/s）；virtio 轮（helper 帧间
//! 60ms）期望 0.5–2s → ≥ 33Kbps（4KiB/s）——最坏宿主负载（virtio 5s）仍
//! ≥ 13Kbps，余量 ≥ 4×（违反 → pm PANIC 可见，禁止放宽为「打印两行即可」）。

use crate::channel::{Channel, ChannelError, ChannelMetrics, TICKS_PER_SEC};

/// 每帧最大字节（与 virtio FRAME_BUF_SIZE 对齐；POC 帧 1024B）。
pub const SIM_FRAME_MAX: usize = 2048;
/// 待发队列帧数（固定容量；满 → NotReady——结构化，禁止静默丢弃）。
pub const SIM_QUEUE_CAP: usize = 8;
/// 默认 token bucket 速率（B/s）。
pub const SIM_RATE_BPS: u64 = 384;
/// 默认每帧最小延迟（ticks；1s @ 10MHz）。
pub const SIM_MIN_DELAY_TICKS: u64 = TICKS_PER_SEC;

/// 模拟渠道驱动（回环：send 入队 → 截止时间后 recv 原样返回）。
pub struct SimulatedChannel {
    /// 帧缓冲基址（调用方块内；队列容量 × SIM_FRAME_MAX 字节）。
    bufs: usize,
    head: usize,
    count: usize,
    /// 每槽帧长。
    lens: [usize; SIM_QUEUE_CAP],
    /// 每槽入队时刻（ticks）。
    enqueued: [u64; SIM_QUEUE_CAP],
    /// bucket 允许的下一帧可用时刻（帧长成比例推进）。
    next_ready: u64,
    rate_bps: u64,
    min_delay_ticks: u64,
    /// 注入时间源（rdtime ticks；服务侧 syscall 10）。
    clock: fn() -> u64,
    metrics: ChannelMetrics,
}

impl SimulatedChannel {
    /// 构造（bufs = 帧缓冲块 VA；clock = 时间源）。
    pub fn new(bufs: usize, clock: fn() -> u64) -> Self {
        SimulatedChannel {
            bufs,
            head: 0,
            count: 0,
            lens: [0; SIM_QUEUE_CAP],
            enqueued: [0; SIM_QUEUE_CAP],
            next_ready: 0,
            rate_bps: SIM_RATE_BPS,
            min_delay_ticks: SIM_MIN_DELAY_TICKS,
            clock,
            metrics: ChannelMetrics::default(),
        }
    }

    /// 自定义限速/延迟参数（host 测试与服务参数校调用；须在首帧 send 前设定）。
    pub fn set_limits(&mut self, rate_bps: u64, min_delay_ticks: u64) {
        self.rate_bps = rate_bps;
        self.min_delay_ticks = min_delay_ticks;
    }

    /// 队首帧的可用时刻（延迟 + token bucket 合成；队空 → 0）。
    fn front_ready(&self) -> u64 {
        if self.count == 0 {
            return 0;
        }
        let head = self.head;
        let base = self.enqueued[head].saturating_add(self.min_delay_ticks);
        if base > self.next_ready {
            base
        } else {
            self.next_ready
        }
    }
}

impl Channel for SimulatedChannel {
    fn send(&mut self, data: &[u8]) -> Result<(), ChannelError> {
        if data.len() > SIM_FRAME_MAX {
            return Err(ChannelError::BufferTooSmall);
        }
        if self.count >= SIM_QUEUE_CAP {
            return Err(ChannelError::NotReady);
        }
        let now = (self.clock)();
        let slot = (self.head + self.count) % SIM_QUEUE_CAP;
        let base = self.bufs + slot * SIM_FRAME_MAX;
        // 帧拷贝（volatile 逐字节——调用方块内数据面纪律）
        for (i, b) in data.iter().enumerate() {
            // SAFETY：bufs 为调用方提供的已映射块内地址（容量 = 队列 × 帧长）。
            unsafe { core::ptr::write_volatile((base + i) as *mut u8, *b) };
        }
        self.lens[slot] = data.len();
        self.enqueued[slot] = now;
        self.count += 1;
        self.metrics.tx_frames += 1;
        self.metrics.tx_bytes += data.len() as u64;
        if self.metrics.start_ticks == 0 {
            self.metrics.start_ticks = now;
        }
        Ok(())
    }

    fn recv(&mut self, buf: &mut [u8]) -> Result<usize, ChannelError> {
        if self.count == 0 {
            return Err(ChannelError::NotReady);
        }
        let now = (self.clock)();
        // 延迟 + token bucket：未到可用时刻 → NotReady（真实延迟语义，
        // 禁止「立即成功」）。
        let ready = self.front_ready();
        if now < ready {
            return Err(ChannelError::NotReady);
        }
        let len = self.lens[self.head];
        if len > buf.len() {
            return Err(ChannelError::BufferTooSmall);
        }
        let base = self.bufs + self.head * SIM_FRAME_MAX;
        for i in 0..len {
            // SAFETY：bufs 为调用方块内地址。
            buf[i] = unsafe { core::ptr::read_volatile((base + i) as *const u8) };
        }
        // 消费 + bucket 推进（帧长成比例——token bucket 限速语义）
        let enq = self.enqueued[self.head];
        self.head = (self.head + 1) % SIM_QUEUE_CAP;
        self.count -= 1;
        self.next_ready = ready.saturating_add(
            (len as u64).saturating_mul(TICKS_PER_SEC) / self.rate_bps.max(1),
        );
        self.metrics.rx_frames += 1;
        self.metrics.rx_bytes += len as u64;
        self.metrics.latency_ticks += now.saturating_sub(enq);
        self.metrics.end_ticks = now;
        Ok(len)
    }

    fn poll(&mut self) {
        // 无设备面：延迟/限速在 recv 的截止时间检查中表达，无额外维护面。
    }

    fn metrics(&self) -> ChannelMetrics {
        self.metrics
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use core::cell::Cell;

    /// 假时钟（host 测试注入；服务侧用 syscall 10）。
    /// thread_local：测试线程并行执行时各线程独立时钟（隔离，禁共享静态）。
    std::thread_local! {
        static NOW: Cell<u64> = const { Cell::new(0) };
    }
    fn fake_now() -> u64 {
        NOW.with(|c| c.get())
    }
    fn advance(ticks: u64) {
        NOW.with(|c| c.set(c.get() + ticks));
    }
    fn reset_clock() {
        // 基准 = 非零（真实 rdtime 上电即非零；0 是驱动「未开始」哨兵）
        NOW.with(|c| c.set(1_000_000));
    }

    /// 测试用回环缓冲（队列容量 + 裕量）。
    fn fake_bufs() -> (std::vec::Vec<u8>, usize) {
        let v = std::vec![0u8; SIM_QUEUE_CAP * SIM_FRAME_MAX];
        let va = v.as_ptr() as usize;
        (v, va)
    }

    fn test_frame(seed: u8) -> std::vec::Vec<u8> {
        let mut f = std::vec![0u8; 1024];
        for (i, b) in f.iter_mut().enumerate() {
            *b = seed.wrapping_add(i as u8).wrapping_mul(17);
        }
        f
    }

    #[test]
    fn send_then_recv_roundtrip_byte_exact_after_delay() {
        reset_clock();
        let (_buf, va) = fake_bufs();
        let mut ch = SimulatedChannel::new(va, fake_now);
        let f0 = test_frame(1);
        ch.send(&f0).unwrap();
        advance(100);
        // 未到 min_delay（1s）→ NotReady（真实延迟，非「立即成功」）
        let mut out = [0u8; SIM_FRAME_MAX];
        assert_eq!(ch.recv(&mut out), Err(ChannelError::NotReady));
        // 到 min_delay → 原样返回（逐字节）
        advance(SIM_MIN_DELAY_TICKS);
        let n = ch.recv(&mut out).unwrap();
        assert_eq!(n, 1024);
        assert_eq!(&out[..n], &f0[..]);
    }

    #[test]
    fn token_bucket_limits_subsequent_frames() {
        reset_clock();
        let (_buf, va) = fake_bufs();
        let mut ch = SimulatedChannel::new(va, fake_now);
        ch.set_limits(512, TICKS_PER_SEC);
        let f0 = test_frame(2);
        let f1 = test_frame(3);
        ch.send(&f0).unwrap();
        ch.send(&f1).unwrap();
        advance(SIM_MIN_DELAY_TICKS); // t = 1s：帧 0 可用
        let mut out = [0u8; SIM_FRAME_MAX];
        assert_eq!(ch.recv(&mut out).unwrap(), 1024);
        // 帧 1：bucket 推进 = 1024B / 512B/s = 2s → 需 t ≥ 3s
        assert_eq!(ch.recv(&mut out), Err(ChannelError::NotReady));
        advance(TICKS_PER_SEC); // t = 2s
        assert_eq!(ch.recv(&mut out), Err(ChannelError::NotReady));
        advance(TICKS_PER_SEC); // t = 3s
        let n = ch.recv(&mut out).unwrap();
        assert_eq!(n, 1024);
        assert_eq!(&out[..n], &f1[..]);
    }

    #[test]
    fn queue_full_is_structured_not_ready() {
        reset_clock();
        let (_buf, va) = fake_bufs();
        let mut ch = SimulatedChannel::new(va, fake_now);
        for i in 0..SIM_QUEUE_CAP {
            ch.send(&test_frame(i as u8)).unwrap();
        }
        // 满 → NotReady（结构化；禁止静默丢弃第 9 帧）
        assert_eq!(ch.send(&test_frame(9)), Err(ChannelError::NotReady));
        // 消费一帧后可用
        advance(SIM_MIN_DELAY_TICKS);
        let mut out = [0u8; SIM_FRAME_MAX];
        ch.recv(&mut out).unwrap();
        assert!(ch.send(&test_frame(9)).is_ok());
    }

    #[test]
    fn oversized_frame_is_buffer_too_small() {
        reset_clock();
        let (_buf, va) = fake_bufs();
        let mut ch = SimulatedChannel::new(va, fake_now);
        let big = [0u8; SIM_FRAME_MAX + 1];
        assert_eq!(ch.send(&big), Err(ChannelError::BufferTooSmall));
        assert_eq!(ch.metrics.tx_frames, 0);
    }

    #[test]
    fn recv_buffer_too_small_does_not_consume() {
        reset_clock();
        let (_buf, va) = fake_bufs();
        let mut ch = SimulatedChannel::new(va, fake_now);
        ch.send(&test_frame(5)).unwrap();
        advance(SIM_MIN_DELAY_TICKS);
        let mut tiny = [0u8; 64];
        assert_eq!(ch.recv(&mut tiny), Err(ChannelError::BufferTooSmall));
        // 帧未消费：换大缓冲可重试成功
        assert_eq!(ch.count, 1);
        let mut big = [0u8; SIM_FRAME_MAX];
        assert_eq!(ch.recv(&mut big).unwrap(), 1024);
    }

    #[test]
    fn metrics_accumulate_and_throughput_reflects_rate() {
        reset_clock();
        let (_buf, va) = fake_bufs();
        let mut ch = SimulatedChannel::new(va, fake_now);
        ch.set_limits(512, TICKS_PER_SEC);
        // 8 帧 × 1024B（队列满），入队于 t=0
        for i in 0..SIM_QUEUE_CAP {
            ch.send(&test_frame(i as u8)).unwrap();
        }
        // 帧 i 可用时刻 = max(t0+1s, prev+2s)：帧 0 @1s、帧 7 @15s
        let mut out = [0u8; SIM_FRAME_MAX];
        for _ in 0..SIM_QUEUE_CAP {
            loop {
                match ch.recv(&mut out) {
                    Ok(_) => break,
                    Err(ChannelError::NotReady) => advance(100_000), // 10ms 步进
                    Err(e) => panic!("unexpected {:?}", e),
                }
            }
        }
        let m = ch.metrics();
        assert_eq!(m.tx_frames, SIM_QUEUE_CAP as u64);
        assert_eq!(m.rx_frames, SIM_QUEUE_CAP as u64);
        assert_eq!(m.tx_bytes, 8192);
        assert_eq!(m.rx_bytes, 8192);
        // elapsed ≈ 15s → 吞吐 ≈ 8192×8/15 ≈ 4369 bps（限速语义：min_delay
        // 与 bucket 合成后低于 512B/s 名义速率的帧率上限）
        let tp = m.throughput_bps();
        assert!(tp > 3500 && tp < 9000, "throughput_bps = {}", tp);
        // 平均时延 ≥ min_delay（每帧至少 1s 延迟）
        assert!(m.avg_latency_ticks() >= SIM_MIN_DELAY_TICKS);
        // 指标单调：latency 累计 = 各帧 (recv - enqueue) 之和
        assert!(m.latency_ticks >= SIM_QUEUE_CAP as u64 * SIM_MIN_DELAY_TICKS);
    }

    #[test]
    fn latency_measures_send_to_recv() {
        reset_clock();
        let (_buf, va) = fake_bufs();
        let mut ch = SimulatedChannel::new(va, fake_now);
        let f = test_frame(7);
        ch.send(&f).unwrap();
        advance(SIM_MIN_DELAY_TICKS + 250_000);
        let mut out = [0u8; SIM_FRAME_MAX];
        ch.recv(&mut out).unwrap();
        let m = ch.metrics();
        assert_eq!(m.latency_ticks, SIM_MIN_DELAY_TICKS + 250_000);
        // end_ticks = 基准 1_000_000 + 延迟推进
        assert_eq!(m.end_ticks, 1_000_000 + SIM_MIN_DELAY_TICKS + 250_000);
    }
}
