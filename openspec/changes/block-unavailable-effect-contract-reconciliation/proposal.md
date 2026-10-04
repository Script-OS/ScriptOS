# Block Unavailable 的设备效果合同同步

## Why

[Device §6.1](../../../docs/architecture/system-services/device-and-resource.md)明确区分 Staged 的零效果撤回和 Dispatched 的不可撤回，却又要求 copy/bounce/completion 前的 Buffer 复核漂移一概返回 `Unavailable`。[RawStore §6](../../../docs/architecture/storage/persistent-raw-store.md)只允许第一笔 Write 在 provider 明确保证没有设备效果的 `Cancelled`/`Unavailable` 下恢复原 owner。两段对同一状态的效果含义没有闭合，后续 consumer 或 driver 改动可能将已经发布的 Write 解释成可恢复的普通失败。

当前 Block 源码确有完成后复核失败改成 `Unavailable` 的分支；但 Published Buffer binding 固定，过期/终止 Reply 还会被内核仲裁，因此**尚未证明该分支能向有效 Invocation 成功提交带写入效果的 `Unavailable`**。本项确认的是文档合同的歧义，不把该可达性疑点当作已证实的运行时缺陷。详见[执行器审计](../poc-to-target-cutover/reviews/20261004-raw-store-executor.md) RE16–RE18 及原 Block 审计 B20。

## What Changes

限定同步 Device 与 RawStore 既有合同：按 operation 和 Staged/Dispatched 区分复核失败、零效果拒绝与效果未知；明确 Write 的恢复依据不能仅是“没有收到 Success”。Read 的 caller copy 资格与磁盘 Write 效果分别说明。保留当前状态编码、双 Flush、原 deadline 和 fail-stop 规则。

本项已完成文档合同同步；不在本项修改 Rust，也不宣称消除了生产分支疑点。若后续证明真实有效调用可收到效果不明的 Write `Unavailable`，另立实现修复项目并取真实 transport/device 证据。

## Capabilities

`skip_specs: true`；澄清现有权威文档之间的效果语义，不另建状态、接口、计数、receipt 或服务。

## Impact

修改仅限 Device §6.1 的复核失败/状态措辞，以及 RawStore §6 必要的交叉引用。Rust、ABI/wire 编码、实际队列与 owner 生命周期、原 tasks 完成状态不在本项改动范围。宿主注入 `Unavailable` 只检查消费者分类，不证明 provider 能生成该状态或设备没有效果。[本项证据记录](evidence/20261005-effect-contract.md)区分这些层级。
