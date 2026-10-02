## Why

当前执行权威需要反映最新验收输入：capacity 分类修复后的 signed gate attempt 4、`qemu-capacity-new` 与 `qemu-capacity-restart` 已 RC=0；原 mount 的 Open gen19 → runtime RecoverOpen gen20 → preparation Head seq22 与 Identity verified empty recovery 已观察。重启后原 mount 的 raw 与 assembler 恢复观察均已完成，comparison确认持久 Head 幂等；四新 root 死亡、PM 丢失、D90/D130 与 Audit reserve 故障矩阵以及实际满盘 commit 仍未完成，故 C4 exit/C5 apply 仍未达。此 change 是用户已授权的同一 C4 ActiveBatch 状态修复；剩余未完成项仍包括故障矩阵和实际满盘 commit。

## What Changes

- 按已更新验收证据同步唯一当前状态、phase 游标、任务窗口和活跃 changes 索引。
- 将旧 checkpoint 明确标为历史，校正 Package/assembler heap 与十一根接线的当前实现描述。
- 校正任务完成记录的缩放授权交叉引用：§410 是 ×10，最终 ×100000 指向 §422/§438；不因此调整已有授权常量。
- 明确保留 C5 durable Audit/self-accounting、D130 首个长作用域 ReadBorrowed consumer、真实身份/认证和用户激活前置门。

同步状态权威并记录本次证据边界；不据此判定 C4 已达到出口。

## Capabilities

无系统需求变更，`skip_specs: true`；只校正状态和文档事实，不改变架构、不新增 ADR。

## Impact

`openspec/project.md`、`openspec/changes/README.md`、umbrella proposal/plan/tasks/phase cursor，以及相关接口当前实现段。依赖 [验收证据复核](../c4-runtime-acceptance-evidence/proposal.md)。
