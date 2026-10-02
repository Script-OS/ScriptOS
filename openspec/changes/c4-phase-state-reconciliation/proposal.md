## Why

当前执行权威已同步到 2026-10-03 C4 phase exit 与 C5 设计门；完整依据见 [C4 出口复核](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)。最初的状态修复与随后故障/容量补验收属于同一已完成 C4 batch，C5 apply 未开。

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
