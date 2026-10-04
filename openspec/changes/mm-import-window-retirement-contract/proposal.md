# MM import window 关闭与 resident 回收提交点对账

## Why

D113 的 D115 补充、`startup-and-exit.md`、`memory-service.md` 仍要求全部 scrub receipts 预检后统一推进 resident generation。当前 Ready/terminal 路径先整窗 effect-free preflight，再关闭全部 PTE/fence并 detach，随后逐页取得 exact scrub receipt、回收该页，剩余页保持 Closing；全部 Recycled 才 Closed，之后才能移交 registry 与发布 Ready。正文还使用不存在的 `WindowClosedAwaitingScrub` 名称。

这两种提交点不能同时作为实现契约。逐页回收没有在可读 PTE 下擦页，也没有提前发布 Ready；本轮未确认由该分歧导致的隔离绕过，但后续修复可能误加整窗 receipt 数组或重开窗口。

## What Changes

区分整窗不可分的 PTE close gate、Closing 中单页 exact recycle gate、Closed 后不可失败的 ownership/Ready gate。以既有 journal 的单向逐页进度表达恢复，不新增状态、receipt 数组或 owner；本项只同步规范，不改实现。

文档对账已完成；审计与证据见 [逐项报告](../poc-to-target-cutover/reviews/20261003-mm-handoff.md)和[本次记录](evidence.md)。

## Capabilities

`skip_specs: true`；现有内部状态/提交点的限定文档对账，不增加 Native ABI 或能力。

## Impact

同步 D113 的 D115 补充及 startup/memory-service 中的 scrub/recycle 条款。保留 whole-window preflight、PTE clear/fence 在前、相同请求重试、每页两份 proof 共同消费、全部回收前 NotReady，以及最终 registry→materializer retirement→handoff/control→ledger Ready 顺序。

格式数值由 [另一项](../boot-memory-import-profile-contract/proposal.md)持有。内容前 cleanup 沿 [已有 P1](../boot-precontent-backing-cleanup/proposal.md)，不混入本项。C4 正常出口及 C5 设计/apply 门不变。
