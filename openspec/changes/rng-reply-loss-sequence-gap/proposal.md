## Why

RNG driver 完成设备批次后先推进 sequence，再提交 ReplyCommit。回复丢失不能回滚已生成的数据，但 Entropy core 要求一个 epoch 首次观察必须是 sequence 1；首项未被观察、后来首次取得 sequence 2 时，该 epoch 会被 quarantine。原 RandomInterface 同时规定首项为 1 和 lost-reply forward gap 可以恢复，首项丢失的情形尚未闭合。

这是 reviewer v182 发现的独立协议债务。没有证据证明某次 Guest 重启发生了这个事件，不能据此指定重启根因。

## What Changes

明确首次 reply 未观察时的公开序列契约，沿原 provider/core 对齐最小状态转换。保留 source provenance、health screen、anti-replay、epoch 边界、两项连续新批次和 non-idempotent output；不回滚序号、不重放样本、不伪造 CryptoReady。

## Capabilities

`skip_specs: true`。唯一协议权威仍为 RandomInterface v1.1，不增加服务、wire 字段或 authority。

## Impact

预计涉及原 RNG driver 的 sequence/ReplyCommit、entropy-core 的首次观察和 quarantine 规则、原协议正文与定向测试。与 Entropy bootstrap deadline、无熵驻留内存和 C5/M1 分别验收。当前仅立项。
