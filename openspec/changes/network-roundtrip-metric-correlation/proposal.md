# 网络往返时延指标使用真实帧关联

## Why

网络逐项审计 N17 确认 P2：VirtioChannel::rx_reap 用 RX descriptor id 索引 tx_times。RX/TX 属于独立队列，RX槽号不代表原发送帧；回收后TX槽也会复用。相同payload、TX id0在t=100提交、t=200回收时，RX id0产生latency100，RX id3产生200。原host test甚至把未发送槽的now-0当作正确时延。

原始证据见[网络逐项审计](../poc-to-target-cutover/reviews/20261003-network-channel.md)。

## What Changes

停止用RX槽号推断往返帧关联。原L2 Channel保留可验证收发计数与吞吐；往返测量由已有echo app/benchmark对实际帧身份和样本时刻关联后输出。没有关联的普通RX不生成RTT样本，样本可用性和计数明确，不把0 timestamp/空样本伪装为测得0。该 change 已在保留的网络 POC 路径实施，验证层级见[结果记录](evidence.md)。

## Capabilities

`skip_specs: true`。消费现有Channel/设备完成和有界数据面不变量；不建立第二份公共规格权威。

## Impact

修改 crates/net/src/{channel,virtio,simulated,echo}.rs 与既有 net_test/PM benchmark/metrics 消费说明和定向回归；不为普通 L2 帧追加 OS 私有头，不新增 wire 协议或测量服务，也不保留错误槽号算法以兼容旧输出。原 NET-1 的正式性能接口仍须定义准确可用性语义。
