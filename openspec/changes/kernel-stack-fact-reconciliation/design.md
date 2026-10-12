## Context

已有 2026-09-08/09-13 栈预算裁决与 plan 临时 §264 固定 C3/C4 分档；本轮没有新增阈值决策。`formal_runtime` 的 cfg 和正式 ELF ABS anchors 是当前实现证据，不能把非 C4 的 256KiB 分支写成当前 C4。

## Goals / Non-Goals

让当前执行入口与已批准 budget 相符；让普通 ELF geometry 文档只描述 GNU_STACK 的可接受形状和运行时策略归属。当前不修改代码、gate、memory policy、stack backing、Native VU stack 或 C5 预算。

## Decisions

拟按现有裁决写清当前 C4 kernel Thread/idle stack=512KiB、IPC live-token 上限=496KiB、non-IPC reserve=16KiB；D126 bootstrap 64KiB/HS 128KiB 仍独立。Native GNU_STACK 的 zero-size/non-executable profile 不给 kernel stack 分配额度，也不决定每个 Native VU 栈容量。

## Risks / Trade-offs

只同步现在时；不全局替换旧 256/240 数字。复用原 C4 门并只读查看 ELF anchors，无需重建、重签或重复 QEMU。当前 ordinary MM/launch 未完成，正确预算文字不授予执行权限。

调度正文当前 formal Thread/idle 与 dispatcher ceiling 的无条件数字也按同一规则核对；不能把该正文中的 legacy 16KiB 或带日期的 2026-09-08 checkpoint 改成 C4 budget。同步后 dispatcher 上限按对应profile表示：C4为512KiB，C3为256KiB；完整 runtime call-depth 仍以各自正式 ELF 门为证。本轮不运行 host publication 测试，也不以其代签 guest 完整 call-depth。

## 2026-10-12 P3 源码注释 follow-up

原阶段的 docs-only 范围保持为历史事实。新增范围仅是 `verify-formal-abi.sh` 当前 C4 的两条240KiB注释，按原 `524288:507904` / reserve16384 门值写为512/496/16KiB。以修前/修后所有非注释行逐字相等、两条精确替换、`sh -n`、OpenSpec strict 和限定 diff 验证；无需重建未变工件或重跑 Guest。源码中的其他 C3/Native/bootstrap/HS 数值和正式拒绝逻辑保持。
