# Boot memory import 构建 profile 的格式契约同步

## Why

`memory-service.md` §2.19 仍称当前唯一格式为 SOSMMI5、header 24 words、root payload 16 words，并按 C3 的 1024 resident records 给出 37,448 words / 299,584 bytes。当前 C4 的 shared writer/parser、HS、kernel 和 MM 由同一 `c4-memory-import` 构建选择 SOSMMI6、header 38、root 19、2048 resident records，上限为 65,158 words / 521,264 bytes。当前架构索引和启动正文仍复述 v5，容易使实施者按错误 schema 或容量构建新工件。

## What Changes

同步现有 import 格式的构建上下文、字段扩展、domain 与公式：冻结的 C3 profile 为 v5，C4 为 v6；各自 decoder 只接受所选 revision。同步相关当前段落及链接，不改变 codec、预算、信任根或签名工件。

本项文档同步已实施，事实见 [MM handoff 逐项审计](../poc-to-target-cutover/reviews/20261003-mm-handoff.md)与[本次证据](evidence.md)。

## Capabilities

`skip_specs: true`；已有 storage contract 的文档副本同步，不增加 capability、wire 或 runtime 语义。

## Impact

限定修改 `docs/architecture/system-services/memory-service.md` 的 import schema/seal 与容量当前段、`execution/startup-and-exit.md` 的当前格式与容量段、`architecture/index.md` 的当前 import 摘要。保持真实 actual count admission、transport 与 semantic 共同计峰值、authority-free stream 和 MM 独占 registry。

整窗关闭及逐页 recycle 的另一契约冲突由 [独立项](../mm-import-window-retirement-contract/proposal.md)持有；BackingLive 清理沿 [既有 P1](../boot-precontent-backing-cleanup/proposal.md)。C5 apply、登录/shell、普通 `/app`/`/deps` 不由此打开。
