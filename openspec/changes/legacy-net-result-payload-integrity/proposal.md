# 旧网络 H 结果保持在 Message 的实际载荷内

## Why

`network-roundtrip-metric-correlation` 在 `fc16f68b` 增加 echo 样本数和均值后，`net_test.rs:171` 将 8 字节写入 `result.payload[32..40]`。`shared::Message` 总长40字节，其中sender/recver占8字节，实际payload只有32字节。结果编码在发送IPC之前必然触发bounds panic。PM的`h_app_round`也在offset32经两个volatile u32读取均值，越过同一Message边界；不能只修发送端。

peer保留的QEMU日志在8帧byte-exact、8192字节、8个echo样本后紧接着报告上述行panic。本次独立审计另执行原Message和七条原赋值摘录，四种输入均捕获相同bounds panic；三种局部紧凑模型证明所需字段可放进32字节。本轮未执行PM的越界读取或新QEMU。见[逐项复审](../poc-to-target-cutover/reviews/20261004-net-result-payload.md)。

## What Changes

在已有`net_protocol`及原app/PM消费者内固定一份不超过32字节的H结果布局，同步编码、解码和说明。优先消除当前固定帧长下`rx_bytes`与`frames`的重复表达；保持frame数、样本数、完整u64吞吐/均值和空样本语义。增加实际结果codec的host边界回归及受影响H guest复验。

## Capabilities

`skip_specs: true`。仅修保留POC的应用结果表达，不改变formal Native ABI或typed IPC。保持原40-byte Message，不新增消息类型、第二条报告通道或公共结果对象，不维持错误布局的兼容decoder。

## Impact

限定`crates/sos-services/src/lib.rs::net_protocol`、`net_test.rs`和PM的H结果消费及专属回归。Channel帧关联算法、DMA状态保留、HPA镜像布局和B virtio-blk/FAT读盘问题各归原独立范围。原RTT项目5/5保留其host/cross证据，不被本项改写成完整guest完成；本次H结果修复及独立guest证据见[本 change 证据](evidence.md)。登录、shell及普通`/app`/`/deps`仍按C5/M1验收。
