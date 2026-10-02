## Context

当前 Native ABI v10.0 明确继承 v9.1 §6.1/§6.2 的 boot-key 和 fault wire 契约。`formal_runtime.rs` 已有 capture、FaultReceive、FaultReply、匿名安装及 D90 terminal 消费者；SYSTEM MM 使用双 interest、独立 fault Receive 和 typed reply。`fault.rs` 仍是唯一固定 FaultWait/view authority，不因接入 consumer 变成第二套 dispatcher。

## Goals / Non-Goals

使当前接线说明与已有规格、源码及原验收范围一致；保留历史证据可追溯性。不开新实现窗口，不修改 ABI 或核心状态机，不扩大 C4 支持集，不以文字同步勾选 PAGER-1 或宣称登录、shell、`/app`/`/deps` 已运行。

## Decisions

1. 临时 §246 旧状态只承载其日期与输入下的 checkpoint。当前说明引用唯一 ABI10 与受限正式消费者，不以源代码改写架构目标。
2. 分开列出 wire 规格、production 接线、host 状态机验证、既有 C4 验收和本轮未执行的真实 fault/访存/硬件 gate。测试名或函数存在性均不单独构成执行证明。
3. 顶部注释说明实际消费者边界，同时保留 `FaultInstallCommit` 联合 resident/PTE/fence/terminal/wake 的要求。测试 convenience reply 不变成生产入口。

## Risks / Trade-offs

主要风险是把“已接线”改写为“已全面验证”，或删除旧输入使历史结论无法解释。修正文案须明确 boot-root 支持集、未完成门和原证据日期，不重建一份当前状态总表。
