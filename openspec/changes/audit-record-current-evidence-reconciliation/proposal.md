# Audit record 当前接线与证据说明同步

## Why

[audit-record v1.1](../../../docs/interfaces/kernel-abi/audit-record-v1.1.md) 的无日期开头仍称 AuditStream handle/Drain/Wait 尚未激活，结尾仍把生产 Drain 证明全部指向后续 2.7 切片。现行 Native ABI v10.0 继承 v9.1 的 typed AuditStream，正式 dispatcher 已接入 Drain/Wait，tasks 2.7/2.8 与 C4 出口已有分层证据。当前入口会把历史 codec 阶段误读为当前生产状态。

## What Changes

仅立项同步 record 文档开头和交付验收末段：标明 v5 reserved-tag 说法的历史范围，引用当前 ABI 与既有验收，保留 codec/投影不能独自证明生产交付的边界。当前交付只含审计和提案，原正文未修改。

## Capabilities

`skip_specs: true`；既有接线和证据说明同步，不创建新能力、第二份规范或兼容 decoder。

## Impact

拟改范围限于 `docs/interfaces/kernel-abi/audit-record-v1.1.md` 的状态与证据说明；656-byte 布局、revision、字段校验、身份、copyout/source 提交规则均保持原规范。C5 durable sink、business/self-accounting、登录、shell 与普通 `/app`/`/deps` 仍归现有项目。

证据见[Audit collection 逐项审计](../poc-to-target-cutover/reviews/20261003-audit-collection.md)。[Native uaccess 同步项](../native-uaccess-contract-reconciliation/proposal.md)只持有通用 480-byte/专用 656-byte 范围与 helper 注释；本项不重复修改其范围，也不推进原 tasks 或 C5 apply。
