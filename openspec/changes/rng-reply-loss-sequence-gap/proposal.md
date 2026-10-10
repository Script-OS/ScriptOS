## Why

RNG driver 完成设备批次后先推进 sequence，再提交 ReplyCommit。回复丢失不能回滚已生成的数据，但 Entropy core 要求一个 epoch 首次观察必须是 sequence 1；首项未被观察、后来首次取得 sequence 2 时，该 epoch 会被 quarantine。原 RandomInterface 同时规定首项为 1 和 lost-reply forward gap 可以恢复，首项丢失的情形尚未闭合。

这是 reviewer v182 发现的独立协议债务。没有证据证明某次 Guest 重启发生了这个事件，不能据此指定重启根因。

## What Changes

未初始化source或更高epoch首次观察接受通过health/digest screen的任意非零sequence；大于1只建立gap provisional baseline，必须再取得同epoch确切下一批才能完成seed pair。ProviderLost先于零元数据检查拒绝后续观察，保持实例终态。保留source provenance、anti-replay、真正quarantine、epoch边界和non-idempotent output；不回滚序号、不重放样本、不伪造CryptoReady。

## Capabilities

`skip_specs: true`。唯一协议权威仍为 RandomInterface v1.1，不增加服务、wire 字段或 authority。

## Impact

涉及entropy-core的首次观察与ProviderLost检查顺序、原协议正文及定向测试。driver原有sequence/ReplyCommit与transport reset规则无需改变。内核熵架构文档同步首见和gap规则。与Entropy bootstrap deadline、无熵驻留内存和C5/M1分别验收，验证结果见[evidence](evidence.md)。
