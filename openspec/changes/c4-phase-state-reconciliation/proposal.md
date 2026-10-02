## Why

当前执行权威互相冲突（P2）：umbrella tasks §5 已勾选 5.1–5.9，plan §2:74–79 仍称完整 Ready 与联合运行未闭合，phase cursor:72 仍称下一项 5.1 且尚无新 root 运行证据。project.md 与 changes 索引仍指向唯一 C3 活跃窗口；部分接口的当前实现描述仍声称没有 heap、准备数据来自返回函数栈。这些不是带日期的历史 checkpoint，而是当前事实陈述，会误导后续 agent 重做已实现任务或提前开 C5。

## What Changes

- 在验收证据复核后，同步唯一当前状态、phase 游标、任务窗口和活跃 changes 索引。
- 将旧 checkpoint 明确标为历史，校正 Package/assembler heap 与十一根接线的当前实现描述。
- 校正任务完成记录的缩放授权交叉引用：§410 是 ×10，最终 ×100000 指向 §422/§438；不因此调整已有授权常量。
- 明确保留 C5 durable Audit/self-accounting、D130 首个长作用域 ReadBorrowed consumer、真实身份/认证和用户激活前置门。

仅立项，不在本轮修改状态权威或自动判定 C4 已达到出口。

## Capabilities

无系统需求变更，`skip_specs: true`；只校正状态和文档事实，不改变架构、不新增 ADR。

## Impact

`openspec/project.md`、`openspec/changes/README.md`、umbrella proposal/plan/tasks/phase cursor，以及相关接口当前实现段。依赖 [验收证据复核](../c4-runtime-acceptance-evidence/proposal.md)。
