//! 渠道抽象（Task H，D16/D26）：统一渠道接口 + 渠道指标 + 错误语义。
//!
//! D26 接口层规范：应用只见性能指标，渠道切换对应用透明（GO 语义两轮相同）。
//! 本模块只承载接口与指标定义——驱动实现（virtio / simulated）见
//! [`crate::virtio`] / [`crate::simulated`]。
//!
//! 错误语义（结构化，禁止空结果吞没）：
//! - [`ChannelError::NotReady`]：暂无数据/资源未就绪（非致命，调用方重试）；
//! - [`ChannelError::BufferTooSmall`]：调用方缓冲不足以容纳帧（帧未被消费，
//!   调用方可用更大缓冲重试——不静默截断）；
//! - [`ChannelError::DeviceError`]：设备初始化/硬件错误（致命，上层诊断可见）。

/// 渠道错误（结构化；语义见模块头）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelError {
    NotReady,
    BufferTooSmall,
    DeviceError,
}

/// 时钟频率（ticks/s）：QEMU virt 机 CLINT mtime = 10MHz（与 sos-services
/// G_TIME_SLICE_TICKS 的片长基准互指：500_000 ticks = 50ms）。
pub const TICKS_PER_SEC: u64 = 10_000_000;

/// 渠道指标（tx/rx 帧数 + 字节、elapsed、吞吐、平均时延）。
///
/// 度量纪律：latency = 每帧 send 完成时刻 → recv 收到时刻的 rdtime 差累计；
/// elapsed = 首帧 send 到末帧 recv；throughput_bps = rx_bytes × 8 × TICKS_PER_SEC
/// / elapsed（rx 方向吞吐——回显往返的净吞吐）。除零/空集 → 0（结构化的
/// 空集语义，不 panic）。
#[derive(Debug, Clone, Copy, Default)]
pub struct ChannelMetrics {
    pub tx_frames: u64,
    pub rx_frames: u64,
    pub tx_bytes: u64,
    pub rx_bytes: u64,
    /// 累计往返时延（ticks；每帧 send → recv 的差之和）。
    pub latency_ticks: u64,
    /// 首帧 send 时刻（ticks；0 = 未开始）。
    pub start_ticks: u64,
    /// 末帧 recv 时刻（ticks）。
    pub end_ticks: u64,
}

impl ChannelMetrics {
    /// 收发总耗时（ticks）；未开始/时序异常 → 0。
    pub fn elapsed_ticks(&self) -> u64 {
        if self.start_ticks == 0 || self.end_ticks < self.start_ticks {
            0
        } else {
            self.end_ticks - self.start_ticks
        }
    }

    /// 净吞吐（bits/s，rx 方向）。elapsed = 0 → 0。
    pub fn throughput_bps(&self) -> u64 {
        let elapsed = self.elapsed_ticks();
        if elapsed == 0 {
            0
        } else {
            self.rx_bytes * 8 * TICKS_PER_SEC / elapsed
        }
    }

    /// 平均往返时延（ticks）。rx_frames = 0 → 0。
    pub fn avg_latency_ticks(&self) -> u64 {
        if self.rx_frames == 0 {
            0
        } else {
            self.latency_ticks / self.rx_frames
        }
    }
}

/// 统一渠道接口（应用只见性能指标，D26；双驱动：virtio / simulated）。
///
/// 时间源：两驱动均**注入 clock closure**（`fn() -> u64`，rdtime ticks；
/// 服务侧用 syscall 10）——驱动内部取时（时延/限速/截止时间的唯一时间面，
/// host 测试注入假时钟，规格「时间源 = 注入 closure」）。
///
/// - `send`：发送一帧（L2 帧字节）。NotReady = 发送缓冲不可用（重试）；
///   BufferTooSmall = 帧超过驱动上限；DeviceError = 设备故障。
/// - `recv`：接收一帧到调用方缓冲，返回帧长。NotReady = 暂无帧（重试）；
///   BufferTooSmall = 缓冲不足（**帧未被消费**，可换大缓冲重试）。
/// - `poll`：有界维护轮询（RX 预填/回收；无中断驱动）。
/// - `metrics`：累计指标快照。
pub trait Channel {
    fn send(&mut self, data: &[u8]) -> Result<(), ChannelError>;
    fn recv(&mut self, buf: &mut [u8]) -> Result<usize, ChannelError>;
    fn poll(&mut self);
    fn metrics(&self) -> ChannelMetrics;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metrics_math_throughput_and_latency() {
        let m = ChannelMetrics {
            tx_frames: 10,
            rx_frames: 10,
            tx_bytes: 10240,
            rx_bytes: 10240,
            latency_ticks: 150_000_000,
            start_ticks: 1_000_000,
            end_ticks: 11_000_000,
        };
        // 10240 B × 8 = 81920 bits；10s（10^8 ticks @ 10MHz）→ 8192 bps
        assert_eq!(m.elapsed_ticks(), 10_000_000);
        assert_eq!(m.throughput_bps(), 81920);
        assert_eq!(m.avg_latency_ticks(), 15_000_000);
    }

    #[test]
    fn metrics_empty_and_zero_guards() {
        let m = ChannelMetrics::default();
        assert_eq!(m.elapsed_ticks(), 0);
        assert_eq!(m.throughput_bps(), 0);
        assert_eq!(m.avg_latency_ticks(), 0);
        // end < start（异常时序）→ elapsed 0、throughput 0（不 panic、不 wrap）
        let bad = ChannelMetrics {
            start_ticks: 100,
            end_ticks: 50,
            rx_bytes: 1000,
            ..Default::default()
        };
        assert_eq!(bad.elapsed_ticks(), 0);
        assert_eq!(bad.throughput_bps(), 0);
    }

    #[test]
    fn channel_error_is_structured_and_copied() {
        // 结构化错误语义：可比较、可拷贝（禁止空结果吞没——调用方必须显式分支）
        let e = ChannelError::NotReady;
        assert_eq!(e, ChannelError::NotReady);
        assert_ne!(e, ChannelError::BufferTooSmall);
        let c = e; // Copy
        assert_eq!(c, ChannelError::NotReady);
    }
}
