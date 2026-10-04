# Credential 恢复合同与当前证据同步

## Why

[Credential security profile](../../../docs/interfaces/service-protocols/credential-security-v1.0.md):75 的 Ready 摘要域仍为 v1，同文:98 已写 v2，现行 shared 合同为 v2。:90–92 将业务 call 和 cleanup grace 都写成 1,000,000 ticks；现行两者沿同一 `CREDENTIAL_CALL_DEADLINE_TICKS=100,000,000,000`，属于既有 §422/§438 仿真缩放。idle sleep 仍为 1,000,000，不能一起放大。

协议末尾、[CredentialRecord](../../../docs/interfaces/storage-formats/credential-record-v1.0.md) 的当前说明和[架构 §2.25.3](../../../docs/architecture/system-services/identity-and-credentials.md)仍把 raw 恢复、Credential→raw Secret 联合门和十一根接线写成待办。实际 Entry、双窗口与专用 boot/MM 准入已接，原 C4 出口也已达；非空秘密路径和 C5 KDF/认证等证据仍需分别判断。

## What Changes

同步已裁定的 Credential Ready/调用窗口和限定的当前恢复证据段，区分 host 内在检查、源码分类/准入与原 C4 guest 出口。依据见[24项审计](../poc-to-target-cutover/reviews/20261003-credential-recovery.md)和[本项证据记录](evidence/20261005-current-contract.md)。本 change 已完成限定文档同步。

## Capabilities

`skip_specs: true`；不引入新 operation、秘密载体、窗口、索引、状态机或权限。

## Impact

修改只限上述三份文档的 Credential 当前合同/证据段。保留 record/journal/Entry/grant revision 1、64事件上限、双窗口与原 secret lifecycle；不修改实现、预算、KDF参数、attempt/rotation/session/admission、原 task/phase 或 C5 apply。

Identity §2.25.2/7 当前证据由[既有项目](../identity-recovery-contract-reconciliation/proposal.md)处理，本项只处理 §2.25.3 Credential 段，避免重复范围。
