//! `net` —— 网络渠道抽象（Task H，D16/D26）。
//!
//! 统一渠道接口：应用只见性能指标，渠道切换对应用透明（GO 语义两轮相同，
//! D26）。双驱动：
//! - [`virtio`]：virtio-mmio legacy（Version=1）网络设备驱动——MMIO 初始化
//!   （magic/version/DeviceFeatures 读、DriverFeatures 写、QueuePFN、
//!   status ACKNOWLEDGE|DRIVER|DRIVER_OK、config 0x100 读 MAC）、RX 队列 0 +
//!   TX 队列 1（描述符/avail/used 环在 DMA 块内，dma_hpa 换算 VA→HPA）、
//!   QueueNotify 踢、RX 预填 + used ring 轮询（无中断，poll 有界）。
//! - [`simulated`]：模拟低速渠道——固定容量待发队列 + rdtime 截止时间 +
//!   token bucket（时间源 = 注入 clock；真实延迟/限速/指标，禁止「返回成功」）。
//!
//! 本 crate 契约 = Task H/D26 接口层规范（后续变更需架构师确认）。no_std、
//! 零外部依赖；host 上 `cargo test -p net` 验证渠道语义/延迟/限速/指标/
//! 描述符环布局（Tier 2——真实设备 I/O 的 Tier 3 在 QEMU 全链验证）。
//!
//! 帧数据面纪律（与 blk 同款，禁止 IPC 消息流冒充）：帧字节经共享块搬运
//! （服务侧 NET_SCRATCH_VA 预映射直访——R7 裁决），驱动只处理块内缓冲。

#![no_std]

pub mod channel;
pub mod echo;
pub mod proto;
pub mod simulated;
pub mod virtio;

pub use channel::{ChannelError, ChannelMetrics, TICKS_PER_SEC};
