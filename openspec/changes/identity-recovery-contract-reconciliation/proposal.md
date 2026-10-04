# Identity 恢复协议与当前控制面证据同步

## Why

[Identity recovery v1](../../../docs/interfaces/service-protocols/identity-recovery-v1.0.md) 的当前 Buffer 说明仍要求 attachment `operation_budget_ceiling=0`，但既有 §310 已按 DescribeLocalWindow 的一次操作消费收紧为 1；共享编码器、InvocationPolicy 与现有测试均要求 1。协议还保留 ReadyContract 域 v1 和旧 receive/raw/call 窗口，现行分别为 v2、100,000,000,000 / 100,000,000,000 / 250,000,000,000 ticks；后者属于既有 §422/§438 的仿真缩放，并非本次提出的新预算。

同文的当前结语仍称 Native raw IPC、MM 页、Entry/Ready 和十一根整代未接线；[身份架构正文](../../../docs/architecture/system-services/identity-and-credentials.md) 的 Identity 当前证据段也保留完整创建历史/实际 Endpoint 待接线的旧说明。现有只读 Entry 和原 C4 出口已证明有限的控制面闭包，仍没有首用户 enrollment、认证、admission 或普通用户激活。

## What Changes

统一立项同步 Identity recovery 协议的现行 descriptor/Ready/窗口数值，以及该协议和架构正文中的 Identity 当前实现证据。保留 v1 wire、创建事务和授权语义；区分完整创建历史检查、受限 C4 无用户服务运行与 C5 登录门。

本 change 已完成限定文档同步；实现仍未修改。依据与范围见[逐项审计](../poc-to-target-cutover/reviews/20261003-identity-recovery.md)、[原 C4 出口](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)及[本项证据记录](evidence/20261005-current-contract.md)。

## Capabilities

`skip_specs: true`；同步已确认的定量合同与当前证据，不新增接口、身份对象、恢复索引、权限、预算或状态机。

## Impact

修改仅限 `docs/interfaces/service-protocols/identity-recovery-v1.0.md` 和 `docs/architecture/system-services/identity-and-credentials.md` 中的 Identity 当前证据段。保留有日期历史输入、C4/C5 边界及完整 IDENTITY-1 Required gates；不实施 Credential/KDF、membership 变更、session、admission、assembler 用户启动或 VFS。UserRecord/创建日志中的后续账户修改与当前创建许可要求仍有效，不因已完成只读恢复而一并删除。
